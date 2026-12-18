//! Tracks in the ground: feet, wheels and anything with a **Track Maker**
//! press into the terrain as they pass over it, deepest in surfaces that
//! give (snow, mud), and the tracks stay behind them until the surface
//! fills them in again.
//!
//! Tracks are only drawn: nothing collides with them and they are not the
//! same on every machine, so they live on the GPU. Each view keeps a map of
//! the ground round its camera (`TRACK_TEXELS` a side, `TRACK_TEXEL` metres
//! each), each texel how deep the ground there was pressed and when. Its
//! texels hold the world's cells modulo its size, so as the camera moves
//! the map scrolls without moving anything: a pass each frame clears the
//! texels that came into view, then presses each Track Maker's path since
//! last frame into it (`shaders/tracks.slang`). The terrain's shaders read
//! it to lower the ground and bend its light (`shaders/terrain.slang`).
//!
//! Beside it, in the same buffer, a far map of as many texels each
//! `FAR_TRACK_TEXEL` wide keeps tracks four times as far off, coarser: each
//! Track Maker presses into both, so a track the near map scrolls past is
//! still in the far one, and the ground reads the near map where it has it
//! and the far one past it.

use std::collections::HashMap;

use ash::vk;
use serde::{Deserialize, Serialize};
use voxear_core::math::Vec3;
use voxear_ecs::{Component, Entity};

use crate::{
    gpu::Push,
    graph::{BufferAccess, BufferId, FrameGraph},
    passes::bind,
    pipelines::Pipelines,
};

/// How many texels the track map has a side.
pub const TRACK_TEXELS: u32 = 1024;
/// How wide each texel is, in metres: the map spans 64 m round the camera.
pub const TRACK_TEXEL: f32 = 1.0 / 16.0;
/// How wide each of the far map's texels is: it spans 256 m.
pub const FAR_TRACK_TEXEL: f32 = 0.25;
/// The most Track Makers that press into the ground in a frame, the nearest
/// to the camera first.
pub const MAX_TRACK_MAKERS: usize = 64;
/// How far a Track Maker can move in a frame and still leave a track all
/// the way; one moved further (as it is put somewhere new) starts afresh.
const LONGEST_STEP: f32 = 2.0;

/// Something that leaves tracks in the ground where it touches it: a foot,
/// a wheel, a sled's runner. Put it where the thing meets the ground, as on
/// the sole of a foot or under a wheel's hub at the tyre.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrackMaker {
    /// How wide its track is, in metres.
    pub width: f32,
    /// How deep it presses into ground that gives all the way, as fresh
    /// snow does, in metres; less into firmer ground.
    pub depth: f32,
}

impl Component for TrackMaker {}

impl Default for TrackMaker {
    fn default() -> Self {
        Self { width: 0.25, depth: 0.12 }
    }
}

/// The track map's corner, in texels from the world's origin along x and
/// z, for a camera at `camera`: the camera in its middle.
pub fn window(camera: Vec3) -> [i32; 2] {
    window_of(camera, TRACK_TEXEL)
}

/// A map's corner for texels `texel` wide, the camera in its middle.
fn window_of(camera: Vec3, texel: f32) -> [i32; 2] {
    let half = (TRACK_TEXELS / 2) as i32;
    [(camera.x / texel).floor() as i32 - half, (camera.z / texel).floor() as i32 - half]
}

/// What presses into the ground this frame, as `shaders/tracks.slang` reads
/// it (`Tracks` in `shaders/common.slang`).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuTracks {
    /// Each Track Maker's path since last frame: from x and z, to x and z.
    pub paths: [[f32; 4]; MAX_TRACK_MAKERS],
    /// Each one's half width and depth, then how high it was above the
    /// ground at each end: it presses where it touches.
    pub sizes: [[f32; 4]; MAX_TRACK_MAKERS],
    /// The map's corner now and last frame, in texels.
    pub origin: [i32; 2],
    pub last_origin: [i32; 2],
    pub count: u32,
    pub texel: f32,
    /// Whether the map holds nothing to keep yet, as for a view's first
    /// frame, when every texel is cleared.
    pub fresh: u32,
    pub _pad: u32,
    /// The far map's corner now and last frame, in its texels.
    pub far_origin: [i32; 2],
    pub far_last_origin: [i32; 2],
    pub far_texel: f32,
    pub _far_pad: [u32; 3],
}

impl GpuTracks {
    /// Whether the map changes this frame: something presses into it, it
    /// scrolls, or it has nothing yet.
    pub fn changes(&self) -> bool {
        self.count > 0 || self.origin != self.last_origin || self.far_origin != self.far_last_origin || self.fresh != 0
    }
}

impl Default for GpuTracks {
    fn default() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}

/// A Track Maker this frame: its Obj, where it is, how high above the
/// ground under it, and its settings.
pub type Maker = (Entity, Vec3, f32, TrackMaker);

/// What each view remembers of its tracks between frames: where each Track
/// Maker was, and where the map was.
#[derive(Debug, Default)]
pub struct TrackMemory {
    last: HashMap<Entity, (Vec3, f32)>,
    origin: Option<[i32; 2]>,
    far_origin: [i32; 2],
}

impl TrackMemory {
    /// Moves where each Track Maker was by `by`, as the world's origin moves
    /// everything (see `voxear_scene::WorldOrigin`), and the map with them
    /// when that is a whole number of maps' widths, as the default step is:
    /// each texel keeps its place in the map. Moved by any other amount, the
    /// map starts again; the far map likewise, by its own widths.
    pub fn shift(&mut self, by: Vec3) {
        for (at, _) in self.last.values_mut() {
            *at += by;
        }
        let whole = |texel: f32| {
            let texels = [by.x, by.z].map(|metres| metres / texel);
            let whole = texels.iter().all(|t| t.fract() == 0.0 && (*t as i64).rem_euclid(TRACK_TEXELS as i64) == 0);
            whole.then_some(texels.map(|t| t as i32))
        };
        match (whole(TRACK_TEXEL), whole(FAR_TRACK_TEXEL), self.origin.as_mut()) {
            (Some(near), Some(far), Some(origin)) => {
                *origin = [origin[0] + near[0], origin[1] + near[1]];
                self.far_origin = [self.far_origin[0] + far[0], self.far_origin[1] + far[1]];
            }
            _ => self.origin = None,
        }
    }

    /// This frame's presses for a camera at `camera`, from `makers`, the
    /// nearest first, each from where it was last frame to where it is now:
    /// only those over the far map.
    pub fn frame(&mut self, camera: Vec3, mut makers: Vec<Maker>) -> GpuTracks {
        let origin = window(camera);
        let far_origin = window_of(camera, FAR_TRACK_TEXEL);
        let mut gpu = GpuTracks {
            origin,
            last_origin: self.origin.unwrap_or(origin),
            texel: TRACK_TEXEL,
            fresh: u32::from(self.origin.is_none()),
            far_origin,
            far_last_origin: self.origin.map_or(far_origin, |_| self.far_origin),
            far_texel: FAR_TRACK_TEXEL,
            ..GpuTracks::default()
        };
        self.origin = Some(origin);
        self.far_origin = far_origin;
        makers.sort_by(|a, b| a.1.distance_squared(camera).total_cmp(&b.1.distance_squared(camera)));
        let span = TRACK_TEXELS as f32 * FAR_TRACK_TEXEL;
        let corner = [far_origin[0] as f32 * FAR_TRACK_TEXEL, far_origin[1] as f32 * FAR_TRACK_TEXEL];
        let over = |at: Vec3, reach: f32| {
            (corner[0] - reach..corner[0] + span + reach).contains(&at.x)
                && (corner[1] - reach..corner[1] + span + reach).contains(&at.z)
        };
        let mut seen = HashMap::with_capacity(makers.len());
        for (entity, at, above, maker) in makers {
            let was = self.last.get(&entity).copied().filter(|(was, _)| was.distance(at) <= LONGEST_STEP);
            let (from, above_from) = was.unwrap_or((at, above));
            seen.insert(entity, (at, above));
            let slot = gpu.count as usize;
            if slot >= MAX_TRACK_MAKERS || !over(at, maker.width) || maker.depth <= 0.0 || maker.width <= 0.0 {
                continue;
            }
            gpu.paths[slot] = [from.x, from.z, at.x, at.z];
            gpu.sizes[slot] = [maker.width * 0.5, maker.depth, above_from, above];
            gpu.count += 1;
        }
        self.last = seen;
        gpu
    }
}

/// How many bytes the near and far maps take: two floats a texel.
pub const TRACK_BYTES: u64 = 2 * TRACK_TEXELS as u64 * TRACK_TEXELS as u64 * 8;

/// Records the pass that clears what came into the maps and presses this
/// frame's tracks into them.
pub(crate) fn record(fg: &mut FrameGraph<'_>, (pipelines, push): (Pipelines, Push), texels: BufferId) {
    fg.add_pass("Tracks", &[], &[(texels, BufferAccess::ComputeWrite)], move |ctx| {
        bind(ctx, pipelines.tracks, vk::PipelineBindPoint::COMPUTE, &push);
        unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, (2 * TRACK_TEXELS * TRACK_TEXELS).div_ceil(64), 1, 1) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_is_centred_on_the_camera_and_scrolls_a_texel_at_a_time() {
        assert_eq!(window(Vec3::ZERO), [-512, -512]);
        assert_eq!(window(Vec3::new(TRACK_TEXEL * 3.5, 0.0, -TRACK_TEXEL * 0.5)), [-509, -513]);
        let mut memory = TrackMemory::default();
        let first = memory.frame(Vec3::ZERO, Vec::new());
        assert_eq!((first.fresh, first.origin, first.last_origin), (1, [-512, -512], [-512, -512]));
        let next = memory.frame(Vec3::new(1.0, 0.0, 0.0), Vec::new());
        assert_eq!((next.fresh, next.origin, next.last_origin), (0, [-496, -512], [-512, -512]));
        // The far map moves a texel of its own for four of the near map's.
        assert_eq!((next.far_origin, next.far_last_origin, next.far_texel), ([-508, -512], [-512, -512], 0.25));
        // Moved with the world's origin by a whole number of both maps' widths, both keep their texels.
        memory.shift(Vec3::new(-512.0, 0.0, 0.0));
        let shifted = memory.frame(Vec3::new(-511.0, 0.0, 0.0), Vec::new());
        assert_eq!((shifted.fresh, shifted.origin, shifted.far_origin), (0, [-8688, -512], [-2556, -512]));
        assert_eq!((shifted.last_origin, shifted.far_last_origin), ([-8688, -512], [-2556, -512]));
        // By less, they start again.
        memory.shift(Vec3::new(-64.0, 0.0, 0.0));
        assert_eq!(memory.frame(Vec3::ZERO, Vec::new()).fresh, 1);
    }

    #[test]
    fn makers_press_into_the_far_map_past_the_near_one() {
        let mut memory = TrackMemory::default();
        let maker = TrackMaker::default();
        let far = (Entity::from_bits(8), Vec3::new(100.0, 0.0, 0.0), 0.0, maker);
        assert_eq!(memory.frame(Vec3::ZERO, vec![far]).count, 1, "100 m off: past the near map, in the far one");
        let past = (Entity::from_bits(8), Vec3::new(200.0, 0.0, 0.0), 0.0, maker);
        assert_eq!(memory.frame(Vec3::ZERO, vec![past]).count, 0, "200 m off: past both");
    }

    #[test]
    fn makers_press_from_where_they_were_unless_they_jumped() {
        let mut memory = TrackMemory::default();
        let foot = Entity::from_bits(7);
        let maker = TrackMaker::default();
        memory.frame(Vec3::ZERO, vec![(foot, Vec3::new(1.0, 0.0, 1.0), 0.0, maker)]);
        let walked = memory.frame(Vec3::ZERO, vec![(foot, Vec3::new(1.5, 0.1, 1.0), 0.1, maker)]);
        assert_eq!(walked.count, 1);
        assert_eq!(walked.paths[0], [1.0, 1.0, 1.5, 1.0]);
        assert_eq!(walked.sizes[0], [0.125, 0.12, 0.0, 0.1]);
        let jumped = memory.frame(Vec3::ZERO, vec![(foot, Vec3::new(9.0, 0.0, 1.0), 0.0, maker)]);
        assert_eq!(jumped.paths[0], [9.0, 1.0, 9.0, 1.0], "a dot where it landed");
        // One off the map presses nothing, nor does one with no depth.
        let far = (Entity::from_bits(8), Vec3::new(500.0, 0.0, 0.0), 0.0, maker);
        // (500 m off is past the far map too.)
        let flat = (Entity::from_bits(9), Vec3::ZERO, 0.0, TrackMaker { depth: 0.0, ..maker });
        assert_eq!(memory.frame(Vec3::ZERO, vec![far, flat]).count, 0);
    }
}
