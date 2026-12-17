//! Motion matching's search for crowds, on the GPU: each Motion Set's
//! database of features is uploaded once, and one dispatch a frame searches
//! every query the crowd's Motion Matchers asked, each against every frame
//! of its own database's clips, for how near the best frame of each clip
//! comes (`shaders/crowd_search.slang`). The engine weighs the clips by
//! those costs as its own search's would be weighed.
//!
//! A search runs on the GPU's queue for compute alone where it has one
//! ([`Gpu::beside_queue`]), beside the frames rather than behind them, so it
//! is done long before the next frame: what it found is taken then, a frame
//! after it was asked. Where there is no such queue it runs on the frames'
//! queue, after the frames already sent, and comes back a frame or two
//! later. Each search has buffers of its own, [`SLOTS`] of them in turn; a
//! search asked while all are still out is refused, for the CPU to do.

use std::collections::HashMap;

use anyhow::Result;
use voxear_rhi::{Bindless, Buffer, Gpu, MemoryLocation, vk};

use crate::gpu::Push;

/// How many numbers describe a frame of a clip, as the engine's databases
/// have them.
pub const MOTION_FEATURES: usize = 10;
/// How many searches may be on the GPU at once.
const SLOTS: usize = 3;
/// The largest float: the cost of a clip that does not move.
pub const UNMATCHED: f32 = f32::MAX;

/// One clip's frames among its database's, and whether a Motion Matcher may
/// walk with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionRun {
    pub start: u32,
    pub frames: u32,
    pub moves: bool,
}

/// A character's query: the features it wants, against the database it was
/// given as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionQuery {
    pub database: u64,
    pub features: [f32; MOTION_FEATURES],
}

/// What a search found: for each query, in the order asked, how near each
/// run of its database comes, [`UNMATCHED`] for those that do not move.
#[derive(Clone, Debug, Default)]
pub struct MotionFound {
    /// The number the search was asked with.
    pub id: u64,
    stride: usize,
    runs: Vec<u32>,
    costs: Vec<f32>,
    /// How long the dispatch took on the GPU, in milliseconds.
    pub gpu_ms: Option<f32>,
}

impl MotionFound {
    /// How many queries it answers.
    pub fn len(&self) -> usize {
        self.runs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Query `query`'s cost for each run of its database; none where its
    /// database was not known.
    pub fn costs(&self, query: usize) -> Option<&[f32]> {
        let runs = *self.runs.get(query)? as usize;
        let start = query * self.stride;
        (runs > 0).then(|| &self.costs[start..start + runs])
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuRun {
    start: u32,
    frames: u32,
    moves: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuQuery {
    features: [f32; MOTION_FEATURES],
    first_run: u32,
    runs: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuJob {
    features: u64,
    runs: u64,
    queries: u64,
    count: u32,
    stride: u32,
}

/// A database as given.
struct Database {
    features: Vec<f32>,
    runs: Vec<MotionRun>,
}

/// Every database's features and runs in one buffer, and where each one's
/// runs begin in it.
struct Table {
    buffer: Buffer,
    features: u64,
    runs: u64,
    places: HashMap<u64, (u32, u32)>,
    stride: u32,
}

/// A search's command buffer and buffers, and what it carries while out.
struct Slot {
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    job: Option<Buffer>,
    costs: Option<Buffer>,
    carrying: Option<Carried>,
}

struct Carried {
    batch: u64,
    id: u64,
    runs: Vec<u32>,
    stride: usize,
}

/// The renderer's side of the crowd's search.
pub(crate) struct CrowdSearch {
    queue: vk::Queue,
    beside: bool,
    /// Signalled with each search's number as it is done.
    done: vk::Semaphore,
    batch: u64,
    slots: Vec<Slot>,
    stamps: vk::QueryPool,
    period_ns: f32,
    databases: HashMap<u64, Database>,
    table: Option<Table>,
    changed: bool,
    /// Tables replaced, each with the last search that may read it.
    retired: Vec<(Buffer, u64)>,
}

impl CrowdSearch {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let (queue, family) = match gpu.beside_queue {
            Some(queue) => (queue, gpu.beside_family),
            None => (gpu.queue, gpu.queue_family),
        };
        let done = unsafe {
            let mut kind = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
            gpu.device.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut kind), None)?
        };
        let slots = (0..SLOTS)
            .map(|_| unsafe {
                let info = vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::TRANSIENT);
                let pool = gpu.device.create_command_pool(&info, None)?;
                let alloc = vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1);
                let cmd = gpu.device.allocate_command_buffers(&alloc)?[0];
                Ok(Slot { pool, cmd, job: None, costs: None, carrying: None })
            })
            .collect::<Result<Vec<_>>>()?;
        let info =
            vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(SLOTS as u32 * 2);
        let stamps = unsafe { gpu.device.create_query_pool(&info, None)? };
        unsafe { gpu.device.reset_query_pool(stamps, 0, SLOTS as u32 * 2) };
        Ok(Self {
            queue,
            beside: gpu.beside_queue.is_some(),
            done,
            batch: 0,
            slots,
            stamps,
            period_ns: gpu.info.timestamp_period,
            databases: HashMap::new(),
            table: None,
            changed: false,
            retired: Vec::new(),
        })
    }

    pub fn knows(&self, key: u64) -> bool {
        self.databases.contains_key(&key)
    }

    /// Keeps a database's features, [`MOTION_FEATURES`] a frame, and its
    /// runs, uploaded with the next search.
    pub fn add(&mut self, key: u64, features: &[f32], runs: &[MotionRun]) {
        self.databases.insert(key, Database { features: features.to_vec(), runs: runs.to_vec() });
        self.changed = true;
    }

    pub fn forget(&mut self, key: u64) {
        self.changed |= self.databases.remove(&key).is_some();
    }

    /// How many databases it holds, and their bytes on the GPU.
    pub fn held(&self) -> (usize, u64) {
        (self.databases.len(), self.table.as_ref().map_or(0, |table| table.buffer.size))
    }

    /// Searches `queries` beside the frames: false where it cannot now, as
    /// every slot is still out, or there is nothing to search.
    pub fn search(
        &mut self,
        gpu: &Gpu,
        (pipeline, bindless): (vk::Pipeline, &Bindless),
        id: u64,
        queries: &[MotionQuery],
    ) -> Result<bool> {
        let at = (self.batch + 1) as usize % SLOTS;
        if queries.is_empty() || pipeline == vk::Pipeline::null() || self.slots[at].carrying.is_some() {
            return Ok(false);
        }
        self.let_go(gpu)?;
        if self.changed || self.table.is_none() {
            self.build_table(gpu)?;
        }
        let Some(table) = &self.table else { return Ok(false) };
        let stride = table.stride.max(1);
        let mut runs = Vec::with_capacity(queries.len());
        let gpu_queries: Vec<GpuQuery> = queries
            .iter()
            .map(|query| {
                let (first_run, count) = table.places.get(&query.database).copied().unwrap_or((0, 0));
                runs.push(count);
                GpuQuery { features: query.features, first_run, runs: count }
            })
            .collect();
        let job_size = (size_of::<GpuJob>() + size_of_val(gpu_queries.as_slice())) as u64;
        let costs_size = (queries.len() * stride as usize * 4) as u64;
        let slot = &mut self.slots[at];
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let job = grown(gpu, &mut slot.job, "crowd search job", job_size, storage, MemoryLocation::CpuToGpu)?;
        let header = GpuJob {
            features: table.buffer.address + table.features,
            runs: table.buffer.address + table.runs,
            queries: job.address + size_of::<GpuJob>() as u64,
            count: queries.len() as u32,
            stride,
        };
        job.write(0, &[header]);
        job.write(size_of::<GpuJob>() as u64, &gpu_queries);
        let job_address = job.address;
        let costs = grown(gpu, &mut slot.costs, "crowd search costs", costs_size, storage, MemoryLocation::GpuToCpu)?;
        let costs_address = costs.address;
        let groups = (queries.len() as u64 * u64::from(stride)).div_ceil(64) as u32;
        let split = |address: u64| [address as u32, (address >> 32) as u32];
        let [job_low, job_high] = split(job_address);
        let [costs_low, costs_high] = split(costs_address);
        let push = Push { textures: [job_low, job_high, costs_low, costs_high], size: [groups, 0], ..Push::default() };
        let first = at as u32 * 2;
        let batch = self.batch + 1;
        unsafe {
            let device = &gpu.device;
            device.reset_command_pool(slot.pool, vk::CommandPoolResetFlags::empty())?;
            let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            device.begin_command_buffer(slot.cmd, &begin)?;
            device.cmd_reset_query_pool(slot.cmd, self.stamps, first, 2);
            gpu.begin_label(slot.cmd, "Crowd search", [0.36, 0.78, 0.55, 1.0]);
            device.cmd_write_timestamp2(slot.cmd, vk::PipelineStageFlags2::TOP_OF_PIPE, self.stamps, first);
            device.cmd_bind_pipeline(slot.cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
            bindless.bind(gpu, slot.cmd, vk::PipelineBindPoint::COMPUTE);
            bindless.push(gpu, slot.cmd, &push);
            device.cmd_dispatch(slot.cmd, groups.min(65535), groups.div_ceil(65535), 1);
            device.cmd_write_timestamp2(slot.cmd, vk::PipelineStageFlags2::BOTTOM_OF_PIPE, self.stamps, first + 1);
            let barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            device.cmd_pipeline_barrier2(slot.cmd, &vk::DependencyInfo::default().memory_barriers(&barrier));
            gpu.end_label(slot.cmd);
            device.end_command_buffer(slot.cmd)?;
            let signals = [vk::SemaphoreSubmitInfo::default()
                .semaphore(self.done)
                .value(batch)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            // On the frames' queue, after the sparse binds the frames wait for.
            let waits: Vec<_> = if self.beside { Vec::new() } else { gpu.sparse_waits().into_iter().collect() };
            let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(slot.cmd)];
            let submit = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&waits)
                .command_buffer_infos(&commands)
                .signal_semaphore_infos(&signals);
            gpu.check(device.queue_submit2(self.queue, &[submit], vk::Fence::null()))?;
        }
        slot.carrying = Some(Carried { batch, id, runs, stride: stride as usize });
        self.batch = batch;
        Ok(true)
    }

    /// What the searches done since last asked found, oldest first.
    pub fn found(&mut self, gpu: &Gpu) -> Result<Vec<MotionFound>> {
        let done = unsafe { gpu.device.get_semaphore_counter_value(self.done)? };
        let mut found = Vec::new();
        for (at, slot) in self.slots.iter_mut().enumerate() {
            let Some(carried) = slot.carrying.take_if(|carried| carried.batch <= done) else { continue };
            let count = carried.runs.len() * carried.stride;
            let costs = slot
                .costs
                .as_ref()
                .map_or(Vec::new(), |costs| bytemuck::cast_slice::<u8, f32>(&costs.read()[..count * 4]).to_vec());
            let mut stamps = [0u64; 2];
            let read = unsafe {
                gpu.device.get_query_pool_results(
                    self.stamps,
                    at as u32 * 2,
                    &mut stamps,
                    vk::QueryResultFlags::TYPE_64,
                )
            };
            let gpu_ms = read.is_ok().then(|| stamps[1].saturating_sub(stamps[0]) as f32 * self.period_ns / 1e6);
            found.push((
                carried.batch,
                MotionFound { id: carried.id, stride: carried.stride, runs: carried.runs, costs, gpu_ms },
            ));
        }
        found.sort_by_key(|(batch, _)| *batch);
        Ok(found.into_iter().map(|(_, found)| found).collect())
    }

    /// Waits until every search asked is done.
    pub fn wait(&self, gpu: &Gpu) -> Result<()> {
        if self.batch == 0 {
            return Ok(());
        }
        let (semaphores, values) = ([self.done], [self.batch]);
        let info = vk::SemaphoreWaitInfo::default().semaphores(&semaphores).values(&values);
        gpu.check(unsafe { gpu.device.wait_semaphores(&info, u64::MAX) })?;
        Ok(())
    }

    /// Lets go of the tables no search out reads any longer.
    fn let_go(&mut self, gpu: &Gpu) -> Result<()> {
        if self.retired.is_empty() {
            return Ok(());
        }
        let done = unsafe { gpu.device.get_semaphore_counter_value(self.done)? };
        let (free, kept): (Vec<_>, Vec<_>) = self.retired.drain(..).partition(|(_, last)| *last <= done);
        self.retired = kept;
        free.into_iter().for_each(|(buffer, _)| gpu.destroy_buffer(buffer));
        Ok(())
    }

    /// Lays every database out in one buffer, the old one kept until the
    /// searches out that read it are done.
    fn build_table(&mut self, gpu: &Gpu) -> Result<()> {
        let mut features: Vec<f32> = Vec::new();
        let mut runs: Vec<GpuRun> = Vec::new();
        let mut places = HashMap::new();
        let mut stride = 0;
        let mut keys: Vec<u64> = self.databases.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let database = &self.databases[&key];
            let first_frame = (features.len() / MOTION_FEATURES) as u32;
            places.insert(key, (runs.len() as u32, database.runs.len() as u32));
            stride = stride.max(database.runs.len() as u32);
            runs.extend(database.runs.iter().map(|run| GpuRun {
                start: first_frame + run.start,
                frames: run.frames,
                moves: u32::from(run.moves),
                pad: 0,
            }));
            features.extend_from_slice(&database.features);
        }
        let runs_at = (features.len() * 4).next_multiple_of(16) as u64;
        let size = runs_at + (runs.len() * size_of::<GpuRun>()) as u64;
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let buffer = gpu.create_buffer("crowd search databases", size, storage, MemoryLocation::CpuToGpu)?;
        buffer.write(0, &features);
        buffer.write(runs_at, &runs);
        let table = Table { buffer, features: 0, runs: runs_at, places, stride };
        if let Some(old) = self.table.replace(table) {
            self.retired.push((old.buffer, self.batch));
        }
        self.changed = false;
        Ok(())
    }

    pub fn destroy(mut self, gpu: &Gpu) {
        let _ = self.wait(gpu);
        unsafe {
            for slot in self.slots.drain(..) {
                gpu.device.destroy_command_pool(slot.pool, None);
                slot.job.into_iter().chain(slot.costs).for_each(|buffer| gpu.destroy_buffer(buffer));
            }
            gpu.device.destroy_query_pool(self.stamps, None);
            gpu.device.destroy_semaphore(self.done, None);
        }
        let tables = self.table.take().map(|table| table.buffer).into_iter();
        tables.chain(self.retired.drain(..).map(|(buffer, _)| buffer)).for_each(|buffer| gpu.destroy_buffer(buffer));
    }
}

/// `held`, made at least `size` bytes, a little over to grow less often.
fn grown<'a>(
    gpu: &Gpu,
    held: &'a mut Option<Buffer>,
    name: &str,
    size: u64,
    usage: vk::BufferUsageFlags,
    location: MemoryLocation,
) -> Result<&'a Buffer> {
    if held.as_ref().is_none_or(|buffer| buffer.size < size) {
        if let Some(old) = held.take() {
            gpu.destroy_buffer(old);
        }
        *held = Some(gpu.create_buffer(name, (size + size / 4).max(4096), usage, location)?);
    }
    Ok(held.as_ref().expect("made above"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_shader() {
        assert_eq!(size_of::<GpuRun>(), 16);
        assert_eq!(size_of::<GpuQuery>(), 48);
        assert_eq!(size_of::<GpuJob>(), 32);
    }

    #[test]
    fn a_query_reads_its_own_runs_costs() {
        let found = MotionFound {
            id: 1,
            stride: 3,
            runs: vec![2, 0, 3],
            costs: (0..9).map(|n| n as f32).collect(),
            gpu_ms: None,
        };
        assert_eq!(found.costs(0), Some(&[0.0, 1.0][..]));
        assert_eq!(found.costs(1), None, "its database was not known");
        assert_eq!(found.costs(2), Some(&[6.0, 7.0, 8.0][..]));
        assert_eq!(found.costs(3), None);
    }
}
