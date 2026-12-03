//! The ground past an endless Voxel Volume's last ring: its height and
//! colour at points a cell apart on a square round the camera, so the view
//! goes on kilometres past where the rings end for a few megabytes.
//!
//! The volume's generator works the heights out on the GPU from its last
//! ring's record (`voxelHorizonHeights` in `shaders/voxel_world.slang`),
//! a few rows a frame into the one of two buffers not drawn; then the
//! colours, as its columns' tops are worked out (`voxelHorizonColours`),
//! and the highest of each square of cells, level by level
//! (`voxelHorizonMaxes`). Then that buffer is drawn. It is made again
//! when the camera has gone an eighth of the way across it, or the volume
//! is made over.
//!
//! The voxel passes walk it where a view's ray leaves the rings without
//! meeting a voxel (`voxelHorizonTrace` in `shaders/voxels.slang`), from
//! where it leaves the rings' square, and light it as they light the
//! voxels, more simply.

use anyhow::Result;
use voxear_core::math::Vec3;
use voxear_rhi::{Bindless, Buffer, Gpu, MemoryLocation, vk};

use crate::pipelines::Pipelines;

/// How many points a side: a power of two and one, so its squares of cells
/// halve evenly to one.
const POINTS: u32 = 513;
/// How many levels of the highest of squares of cells it keeps: from a cell
/// to the whole of it.
const LEVELS: u32 = 10;
/// How many rows of points a frame makes in play, about 0.15 ms on an
/// RTX 3070; while a level loads, and the first time, all.
const ROWS_A_FRAME: u32 = 64;
/// Where in a buffer what follows its record starts.
const HEADER_BYTES: u64 = 256;

/// The fewest metres apart its points are, however near it ends.
const LEAST_CELL: f32 = 8.0;

/// A horizon as the shaders read it (`VoxelHorizon` in
/// `shaders/horizon.slang`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuHorizon {
    origin: [f32; 2],
    cell: f32,
    points: u32,
    middle: [f32; 2],
    inside: f32,
    levels: u32,
    to_generator: [f32; 2],
    to_world_y: f32,
    first_row: u32,
    rows: u32,
    spare: u32,
    heights: u64,
    maxes: u64,
    colours: u64,
    climates: u64,
}

/// How the horizon's passes are pushed (`WorldPush` in
/// `shaders/voxel_world.slang`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct HorizonPush {
    make: u64,
    horizon: u64,
    level: u32,
    spare: u32,
}

/// Where the horizon is laid this frame: the middle of the square the
/// rings draw and how far that reaches each way, how far the horizon
/// reaches from the camera, and how the world maps to its generator's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HorizonPlace {
    pub middle: [f32; 2],
    pub inside: f32,
    pub reach: f32,
    pub to_generator: [f32; 2],
    pub to_world_y: f32,
    /// What its ground is made by, as a hash: made again when it changes.
    pub ground: u64,
}

/// How many squares of cells each level holds, all levels together.
fn max_count() -> u64 {
    (0..LEVELS).map(|level| u64::from((POINTS - 1) >> level).pow(2)).sum()
}

fn point_count() -> u64 {
    u64::from(POINTS) * u64::from(POINTS)
}

/// The bytes of a buffer: its record, then its heights, highest squares,
/// colours and climates.
fn buffer_bytes() -> u64 {
    HEADER_BYTES + point_count() * 4 * 3 + max_count() * 4
}

/// The record of a horizon in `buffer`, laid at `place`.
fn record(buffer: &Buffer, place: &HorizonPlace, made: &Making) -> GpuHorizon {
    let points = point_count() * 4;
    let heights = buffer.address + HEADER_BYTES;
    GpuHorizon {
        origin: made.origin,
        cell: made.cell,
        points: POINTS,
        middle: place.middle,
        inside: place.inside,
        levels: LEVELS,
        to_generator: made.to_generator,
        to_world_y: made.to_world_y,
        first_row: 0,
        rows: 0,
        spare: 0,
        heights,
        maxes: heights + points,
        colours: heights + points + max_count() * 4,
        climates: heights + points * 2 + max_count() * 4,
    }
}

/// What a buffer was, or is being, made for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Making {
    origin: [f32; 2],
    cell: f32,
    reach: f32,
    to_generator: [f32; 2],
    to_world_y: f32,
    ground: u64,
}

/// An endless volume's horizon: two buffers, the one drawn and the one
/// being made.
pub(crate) struct Horizon {
    buffers: [Buffer; 2],
    /// Which buffer is drawn, and what it was made for, once one is made.
    front: Option<(usize, Making)>,
    /// What the other is being made for, and the next row it makes.
    back: Option<(Making, u32)>,
}

/// What a frame records of the horizon: its record drawn, and what of the
/// other it makes.
pub(crate) struct HorizonWork {
    /// The drawn buffer and its record, where one is made.
    pub front: Option<(vk::Buffer, GpuHorizon)>,
    /// The buffer being made, its record, the rows it makes, and whether
    /// they finish it.
    back: Option<(vk::Buffer, u64, GpuHorizon, bool)>,
}

impl Horizon {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let make = |name: &str| gpu.create_buffer(name, buffer_bytes(), usage, MemoryLocation::GpuOnly);
        Ok(Self { buffers: [make("voxel horizon")?, make("voxel horizon being made")?], front: None, back: None })
    }

    pub fn buffers(&self) -> &[Buffer; 2] {
        &self.buffers
    }

    pub fn into_buffers(self) -> [Buffer; 2] {
        self.buffers
    }

    /// The drawn buffer's address, once one is made.
    pub fn address(&self) -> Option<u64> {
        self.front.map(|(at, _)| self.buffers[at].address)
    }

    /// What this frame records, the rings drawn at `place`, the camera at
    /// `camera`; all of what is left to make at once while `loading`.
    pub fn plan(&mut self, place: &HorizonPlace, camera: Vec3, loading: bool) -> HorizonWork {
        let cell = (place.reach * 2.0 / (POINTS - 1) as f32).max(LEAST_CELL);
        let span = cell * (POINTS - 1) as f32;
        // Its points on whole cells of the world, so heights made again where it was stay where they were.
        let origin = [camera.x, camera.z].map(|at| ((at - span * 0.5) / cell).round() * cell);
        let wanted = Making {
            origin,
            cell,
            reach: place.reach,
            to_generator: place.to_generator,
            to_world_y: place.to_world_y,
            ground: place.ground,
        };
        let far = |made: &Making| {
            let middle = [made.origin[0] + span * 0.5, made.origin[1] + span * 0.5];
            let off = (camera.x - middle[0]).abs().max((camera.z - middle[1]).abs());
            off > span / 8.0
                || made.cell != wanted.cell
                || made.to_generator != wanted.to_generator
                || made.to_world_y != wanted.to_world_y
                || made.ground != wanted.ground
        };
        let stale = self.front.is_none_or(|(_, made)| far(&made));
        if stale && self.back.is_none_or(|(made, _)| far(&made)) {
            self.back = Some((wanted, 0));
        }
        let back_at = self.front.map_or(0, |(at, _)| 1 - at);
        let whole = loading || self.front.is_none();
        let back = self.back.as_mut().map(|(made, row)| {
            let rows = if whole { POINTS - *row } else { ROWS_A_FRAME.min(POINTS - *row) };
            let buffer = &self.buffers[back_at];
            let mut header = record(buffer, place, made);
            header.first_row = *row;
            header.rows = rows;
            *row += rows;
            (buffer.handle, buffer.address, header, *row >= POINTS)
        });
        // Made, it is drawn from this frame on.
        if let Some((_, _, _, true)) = back {
            let (made, _) = self.back.take().expect("made above");
            self.front = Some((back_at, made));
        }
        let front = self.front.map(|(at, made)| (self.buffers[at].handle, record(&self.buffers[at], place, &made)));
        HorizonWork { front, back }
    }
}

/// Records `work` into `cmd`: the rows it makes of the buffer being made,
/// from the generator of the ring whose record is at `make`, and all of
/// what follows where they finish it; then the drawn buffer's record, where
/// the rings are now.
pub(crate) fn record_horizon(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    (pipelines, bindless): (&Pipelines, &Bindless),
    make: u64,
    work: &HorizonWork,
) {
    let device = &gpu.device;
    let barrier = |from: vk::PipelineStageFlags2| {
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(from)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)];
        unsafe { device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&barrier)) };
    };
    let run = |pipeline: vk::Pipeline, push: HorizonPush, groups: [u32; 3]| unsafe {
        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
        bindless.push(gpu, cmd, &push);
        device.cmd_dispatch(cmd, groups[0], groups[1], groups[2]);
    };
    if let Some((buffer, address, header, finished)) = &work.back {
        unsafe { device.cmd_update_buffer(cmd, *buffer, 0, bytemuck::bytes_of(header)) };
        barrier(vk::PipelineStageFlags2::ALL_TRANSFER);
        let push = HorizonPush { make, horizon: *address, level: 0, spare: 0 };
        run(pipelines.voxel_horizon_heights, push, [POINTS.div_ceil(64), header.rows, 1]);
        if *finished {
            barrier(vk::PipelineStageFlags2::COMPUTE_SHADER);
            run(pipelines.voxel_horizon_colours, push, [POINTS.div_ceil(64), POINTS, 1]);
            for level in 0..LEVELS {
                barrier(vk::PipelineStageFlags2::COMPUTE_SHADER);
                let tiles = (POINTS - 1) >> level;
                run(pipelines.voxel_horizon_maxes, HorizonPush { level, ..push }, [tiles.div_ceil(64), tiles, 1]);
            }
        }
    }
    if let Some((buffer, header)) = &work.front {
        // The record alone: what it holds after is made, and stays.
        unsafe { device.cmd_update_buffer(cmd, *buffer, 0, bytemuck::bytes_of(header)) };
    }
    barrier(vk::PipelineStageFlags2::ALL_TRANSFER | vk::PipelineStageFlags2::COMPUTE_SHADER);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_horizon_record_is_laid_out_as_the_shaders_read_it() {
        assert_eq!(size_of::<GpuHorizon>(), 88);
        assert_eq!(size_of::<HorizonPush>(), 24);
        // Its highest squares, all levels: 512² + 256² + … + 1².
        assert_eq!(max_count(), (0..10).map(|k| 4u64.pow(9 - k)).sum::<u64>());
        assert!(buffer_bytes() < 5 << 20, "a few megabytes: {}", buffer_bytes());
    }
}
