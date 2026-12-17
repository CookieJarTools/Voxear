//! Making endless Voxel Volumes' columns beside the frames, on a queue of
//! the GPU's for compute alone ([`Gpu::beside_queue`]), so a frame no
//! longer waits while columns are made.
//!
//! A frame's columns are made in a batch in two parts. The making (the
//! stages before [`endless::PLACING`]) writes only what the jobs keep while
//! being made, which the walk never reads: it runs on the compute queue while
//! the frame it was asked for draws. The placing (the stages from
//! [`endless::PLACING`] on) gives back the slots' pages, takes new ones and
//! writes the slots' entries and bricks: it runs on the frames' queue in a
//! submission of its own, before the next frame. So the walk reads a slot
//! only between placings, never while one is written; and the frames' queue
//! keeps the placings in order with the frames, so a slot is made over only
//! once the frames before have read it. The columns of a batch are drawn
//! from the frame after the one that asked for them
//! ([`endless::Endless::follow`]).
//!
//! Two timeline semaphores order them: `made` is signalled by each batch's
//! making, `placed` by its placing. A placing waits for its making; the next
//! batch's making waits for the last placing, as both use the jobs' room.
//! A making not done by the time its frame is waits the next frame's walk:
//! [`Beside::kept_up`] tells, and how long each making took.
//!
//! Measured on the Realm flying at 10 m/s (RTX 3070): beside the frames a
//! batch takes about a frame to make where it takes a quarter of one in the
//! frames, as the frames' passes come first, yet the frames are 2 ms
//! shorter. Batches twice as large kept the finest ring up but came in late
//! now and then, and the walk waited for them: frames over 25 ms were three
//! to five times as many. Placing a batch only once the CPU saw it made
//! left out those waits, but the CPU records a frame or two ahead of the
//! GPU, so it saw each made two frames on: half as many batches, and the
//! rings fell behind. The queues' priorities changed nothing.

use anyhow::Result;
use voxear_rhi::{Bindless, FRAMES_IN_FLIGHT, Gpu, vk};

use super::endless::{self, PLACING, Recording, STAGES};
use crate::pipelines::Pipelines;

/// How many batches' command buffers and records are kept: one is recorded
/// while the others may still run.
const BATCHES: usize = endless::BATCH_RECORDS;

/// The compute queue's batches and their semaphores.
pub(crate) struct Beside {
    queue: vk::Queue,
    made: vk::Semaphore,
    placed: vk::Semaphore,
    making: Vec<(vk::CommandPool, vk::CommandBuffer)>,
    placing: Vec<(vk::CommandPool, vk::CommandBuffer)>,
    /// When each batch's making started and ended on the GPU, two to a batch.
    stamps: vk::QueryPool,
    period_ns: f32,
    /// The last batch asked for, and the last whose time was read.
    batch: u64,
    timed: u64,
    /// The batch made beside the frames and not placed yet, with its rings;
    /// and the batches not judged yet, with the frame each was asked for in.
    pending: Option<(u64, Vec<(Recording, u64)>)>,
    asked: std::collections::VecDeque<(u64, u64)>,
    /// How long the batches' making took on the GPU, in milliseconds, as
    /// read since it was last taken.
    times: Vec<f32>,
}

impl Beside {
    /// The batches on `gpu`'s compute queue: none where it has none.
    pub fn new(gpu: &Gpu) -> Result<Option<Self>> {
        let Some(queue) = gpu.beside_queue else { return Ok(None) };
        let timeline = || -> Result<vk::Semaphore> {
            let mut kind = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
            let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
            Ok(unsafe { gpu.device.create_semaphore(&info, None)? })
        };
        let commands = |family: u32| -> Result<Vec<(vk::CommandPool, vk::CommandBuffer)>> {
            (0..BATCHES)
                .map(|_| unsafe {
                    let info = vk::CommandPoolCreateInfo::default()
                        .queue_family_index(family)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT);
                    let pool = gpu.device.create_command_pool(&info, None)?;
                    let alloc = vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1);
                    Ok((pool, gpu.device.allocate_command_buffers(&alloc)?[0]))
                })
                .collect()
        };
        let info =
            vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(BATCHES as u32 * 2);
        let stamps = unsafe { gpu.device.create_query_pool(&info, None)? };
        unsafe { gpu.device.reset_query_pool(stamps, 0, BATCHES as u32 * 2) };
        Ok(Some(Self {
            queue,
            made: timeline()?,
            placed: timeline()?,
            making: commands(gpu.beside_family)?,
            placing: commands(gpu.queue_family)?,
            stamps,
            period_ns: gpu.info.timestamp_period,
            batch: 0,
            timed: 0,
            pending: None,
            asked: std::collections::VecDeque::new(),
            times: Vec::new(),
        }))
    }

    /// For each batch asked for in frame `frame` less [`FRAMES_IN_FLIGHT`]
    /// or before, not judged yet, oldest first: whether it was made by now,
    /// and how long its making took on the GPU, in milliseconds. The frames
    /// up to that one are done on the GPU, as this frame's slot came round:
    /// a batch made by then was made beside its frame, and its placing
    /// waited for nothing. One not made held up the next frame's walk.
    pub fn kept_up(&mut self, gpu: &Gpu, frame: u64) -> Result<Vec<(bool, Option<f32>)>> {
        let done = unsafe { gpu.device.get_semaphore_counter_value(self.made)? };
        let mut judged = Vec::new();
        while let Some(&(_, batch)) = self.asked.front().filter(|(asked, _)| asked + FRAMES_IN_FLIGHT as u64 <= frame) {
            self.asked.pop_front();
            // Its queries are made over by the batch BATCHES after it, not asked for yet.
            let first = (batch as usize % BATCHES) as u32 * 2;
            let mut stamps = [0u64; 2];
            let read = unsafe {
                gpu.device.get_query_pool_results(self.stamps, first, &mut stamps, vk::QueryResultFlags::TYPE_64)
            };
            let took = read.is_ok().then(|| stamps[1].saturating_sub(stamps[0]) as f32 * self.period_ns / 1_000_000.0);
            judged.push((done >= batch, took.filter(|_| done >= batch)));
        }
        Ok(judged)
    }

    /// Whether a batch is made or being made beside the frames and not
    /// placed yet.
    pub fn unplaced(&self) -> bool {
        self.pending.is_some()
    }

    /// Which of the volumes' records the next batch is made from
    /// ([`endless::Endless::write`]), once the batch made from it before is
    /// placed.
    pub fn next_record(&self, gpu: &Gpu) -> Result<usize> {
        let next = self.batch + 1;
        wait(gpu, self.placed, next.saturating_sub(BATCHES as u64))?;
        Ok(endless::FIRST_BATCH_RECORD + next as usize % BATCHES)
    }

    /// Places the batch made beside the last frame, before this frame: a
    /// submission to the frames' queue that waits for its making.
    pub fn place(&mut self, gpu: &Gpu, made: (&Pipelines, &Bindless)) -> Result<()> {
        let Some((batch, rings)) = self.pending.take() else { return Ok(()) };
        let (pool, cmd) = self.placing[batch as usize % BATCHES];
        // The command buffer was last used BATCHES batches ago.
        wait(gpu, self.placed, batch.saturating_sub(BATCHES as u64))?;
        unsafe {
            gpu.device.reset_command_pool(pool, vk::CommandPoolResetFlags::empty())?;
            let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            gpu.device.begin_command_buffer(cmd, &begin)?;
            gpu.begin_label(cmd, "Voxel world placing", [0.55, 0.36, 0.96, 1.0]);
            endless::record_stages(gpu, cmd, made, &rings, PLACING..STAGES);
            gpu.end_label(cmd);
            gpu.device.end_command_buffer(cmd)?;
            let made = vk::SemaphoreSubmitInfo::default()
                .semaphore(self.made)
                .value(batch)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS);
            let waits: Vec<_> = std::iter::once(made).chain(gpu.sparse_waits()).collect();
            let signals = [vk::SemaphoreSubmitInfo::default()
                .semaphore(self.placed)
                .value(batch)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
            let submit = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&waits)
                .command_buffer_infos(&commands)
                .signal_semaphore_infos(&signals);
            gpu.check(gpu.device.queue_submit2(gpu.queue, &[submit], vk::Fence::null()))?;
        }
        Ok(())
    }

    /// Makes `rings`' columns on the compute queue beside frame `frame`, once
    /// the last batch is placed; they are placed before the next frame
    /// ([`Beside::place`]).
    pub fn make(
        &mut self,
        gpu: &Gpu,
        made: (&Pipelines, &Bindless),
        rings: Vec<(Recording, u64)>,
        frame: u64,
    ) -> Result<()> {
        if rings.is_empty() {
            return Ok(());
        }
        // A batch not placed yet is placed first: the next one's making takes over the room it was made in.
        self.place(gpu, made)?;
        self.batch += 1;
        let batch = self.batch;
        let at = batch as usize % BATCHES;
        let (pool, cmd) = self.making[at];
        let reused = batch.saturating_sub(BATCHES as u64);
        wait(gpu, self.made, reused)?;
        self.read_times(gpu)?;
        let first = at as u32 * 2;
        unsafe {
            gpu.device.reset_command_pool(pool, vk::CommandPoolResetFlags::empty())?;
            let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            gpu.device.begin_command_buffer(cmd, &begin)?;
            // Reset on the queue, after the batch that last used them.
            gpu.device.cmd_reset_query_pool(cmd, self.stamps, first, 2);
            gpu.begin_label(cmd, "Voxel world making", [0.55, 0.36, 0.96, 1.0]);
            gpu.device.cmd_write_timestamp2(cmd, vk::PipelineStageFlags2::TOP_OF_PIPE, self.stamps, first);
            endless::record_stages(gpu, cmd, made, &rings, 0..PLACING);
            gpu.device.cmd_write_timestamp2(cmd, vk::PipelineStageFlags2::BOTTOM_OF_PIPE, self.stamps, first + 1);
            gpu.end_label(cmd);
            gpu.device.end_command_buffer(cmd)?;
            // The last batch's placing read the jobs' room this one's making writes.
            let waits = [vk::SemaphoreSubmitInfo::default()
                .semaphore(self.placed)
                .value(batch - 1)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            let signals = [vk::SemaphoreSubmitInfo::default()
                .semaphore(self.made)
                .value(batch)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
            let submit = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&waits[..usize::from(batch > 1)])
                .command_buffer_infos(&commands)
                .signal_semaphore_infos(&signals);
            gpu.check(gpu.device.queue_submit2(self.queue, &[submit], vk::Fence::null()))?;
        }
        self.pending = Some((batch, rings));
        self.asked.push_back((frame, batch));
        Ok(())
    }

    /// Places the batch not placed yet and waits until it is, so what
    /// follows on the frames' queue, or on the CPU, finds every column
    /// asked for made.
    pub fn finish(&mut self, gpu: &Gpu, made: (&Pipelines, &Bindless)) -> Result<()> {
        self.place(gpu, made)?;
        wait(gpu, self.placed, self.batch)
    }

    /// Waits until every batch placed so far is, where none waits to be.
    pub fn placed_all(&self, gpu: &Gpu) -> Result<()> {
        wait(gpu, self.placed, self.batch - u64::from(self.pending.is_some()))
    }

    /// Waits until no making runs on the compute queue, so what it reads may
    /// be written: the edits, their prints and the palette.
    pub fn idle(&self, gpu: &Gpu) -> Result<()> {
        wait(gpu, self.made, self.batch)
    }

    /// How long each batch's making took on the GPU since this was last
    /// asked, in milliseconds, oldest first.
    pub fn take_times(&mut self, gpu: &Gpu) -> Result<Vec<f32>> {
        self.read_times(gpu)?;
        Ok(std::mem::take(&mut self.times))
    }

    /// Reads the times of the batches made since they were last read.
    fn read_times(&mut self, gpu: &Gpu) -> Result<()> {
        let done = unsafe { gpu.device.get_semaphore_counter_value(self.made)? };
        // Older batches' queries have been made over by newer ones.
        self.timed = self.timed.max(self.batch.saturating_sub(BATCHES as u64));
        while self.timed < done.min(self.batch) {
            self.timed += 1;
            let first = (self.timed as usize % BATCHES) as u32 * 2;
            let mut stamps = [0u64; 2];
            let read = unsafe {
                gpu.device.get_query_pool_results(self.stamps, first, &mut stamps, vk::QueryResultFlags::TYPE_64)
            };
            if read.is_ok() {
                self.times.push(stamps[1].saturating_sub(stamps[0]) as f32 * self.period_ns / 1_000_000.0);
            }
        }
        Ok(())
    }

    /// Lets go of its semaphores and command buffers once the GPU is done.
    pub fn destroy(self, gpu: &Gpu) {
        let _ = wait(gpu, self.made, self.batch);
        let _ = wait(gpu, self.placed, self.batch.saturating_sub(u64::from(self.pending.is_some())));
        unsafe {
            for (pool, _) in self.making.into_iter().chain(self.placing) {
                gpu.device.destroy_command_pool(pool, None);
            }
            gpu.device.destroy_query_pool(self.stamps, None);
            gpu.device.destroy_semaphore(self.made, None);
            gpu.device.destroy_semaphore(self.placed, None);
        }
    }
}

/// Waits on the CPU until `semaphore` reaches `value`.
fn wait(gpu: &Gpu, semaphore: vk::Semaphore, value: u64) -> Result<()> {
    if value == 0 {
        return Ok(());
    }
    let (semaphores, values) = ([semaphore], [value]);
    let info = vk::SemaphoreWaitInfo::default().semaphores(&semaphores).values(&values);
    gpu.check(unsafe { gpu.device.wait_semaphores(&info, u64::MAX) })?;
    Ok(())
}
