//! Far shading: past the reach of the sun's real-time shadows, far hills
//! keep their shape, with the shadows they cast and the darker valleys
//! between them, from a map kept round the camera and drawn again only
//! when the sun turns or the camera moves well across it.
//!
//! - **The map**: the far geometry that stands still (terrain, worlds of
//!   blocks, far meshes and anything else that casts the sun's shadow and is
//!   at least two of its texels across) is drawn from straight above into a
//!   depth image `distance` metres either way of the camera,
//!   `resolution` texels a side, through the sun's shadow pipelines as one
//!   more page of its virtual shadow maps (`VSM_FAR_PAGE`), and kept. One
//!   pass then
//!   works out, for each texel, how high a point of its column must stand
//!   for the sun to reach it over the ground towards the sun, and how open
//!   the ground there is to the sky, into a two-channel picture the view
//!   keeps (`farShadingBakeFragment` in `shaders/ambient_occlusion.slang`).
//! - **Shading** (`shaders/far_shading.slang`): where the real shadows give
//!   out, the sun on a point is how far it stands above the height its
//!   column needs, softened over a few taps; it blends in across the last
//!   part of their reach, so no seam shows. Its ambient occlusion darkens
//!   the sky's light past a few hundred metres, where the screen's own has
//!   nothing left to find.
//! - **Drawn again** when the camera moves more than [`MOVE_SHARE`] of the
//!   map from its middle, the settings or the world's middle change, or, at
//!   most every [`SETTLE_FRAMES`], what the far geometry holds changes; when
//!   the sun alone turns by more than [`TURN_DEGREES`], only the one pass is
//!   run again, from the depth kept. Never every frame.
//!
//! [`FarShading`] turns it off or sets how far and how fine it is.

use voxear_core::math::{I64Vec3, Vec3};
use voxear_rhi::vk;

use crate::gpu::{GpuFarShading, Mat4Cols};

/// The map's picture: the height a column needs to see the sun, less the
/// map's base, and how open it is to the sky.
pub const FORMAT: vk::Format = vk::Format::R16G16_SFLOAT;

/// How the far shading is drawn, for the whole project: a world resource
/// that Project Settings' `[far_shading]` puts in place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarShading {
    /// Whether far ground is shaded from the map at all.
    pub enabled: bool,
    /// How far the map reaches from the camera each way, in metres.
    pub distance: f32,
    /// How many texels a side the map has.
    pub resolution: u32,
}

impl Default for FarShading {
    fn default() -> Self {
        Self { enabled: true, distance: 8000.0, resolution: 2048 }
    }
}

impl FarShading {
    /// The settings within sensible bounds: 1 to 32 km each way, 256 to 4096
    /// texels a side in whole steps of 64.
    pub fn bounded(self) -> Self {
        let resolution = (self.resolution.clamp(256, 4096) / 64) * 64;
        Self { enabled: self.enabled, distance: self.distance.clamp(1000.0, 32000.0), resolution }
    }

    /// How many metres a texel of the map is across.
    pub fn texel(&self) -> f32 {
        2.0 * self.distance / self.resolution as f32
    }
}

/// How far the sun turns before the map is drawn again, in degrees.
pub const TURN_DEGREES: f32 = 1.0;
/// How far the camera moves from the map's middle before it is drawn again,
/// as a share of how wide the map is.
pub const MOVE_SHARE: f32 = 0.125;
/// The fewest frames between two drawings for a change to the far geometry
/// alone, as while a world streams in.
pub const SETTLE_FRAMES: u32 = 300;
/// How deep the map's depth reaches, in metres, half above its base and
/// half below.
pub const DEPTH_RANGE: f32 = 8000.0;
/// How strong its ambient occlusion is, as a power of how open the ground is.
pub const AO_STRENGTH: f32 = 1.5;

/// What a view keeps of its map from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct FarMap {
    drawn: Option<Drawn>,
    /// What the far geometry held when it was last drawn.
    stamp: u64,
    /// Frames since it was last drawn.
    since: u32,
}

/// The map as it was last drawn.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    settings: FarShading,
    /// The camera's place across the ground the map is round.
    middle: [f32; 2],
    /// The way towards the sun.
    sun: Vec3,
    /// The world's middle (see `voxear_scene::WorldOrigin`).
    origin: I64Vec3,
    gpu: GpuFarShading,
}

/// What a view's frame does with its map: draws the far geometry's depth
/// again, works out the map from it again (always when the depth is), or
/// neither; and what the shaders read of it, with its texture still to fill
/// in.
#[derive(Clone, Copy, Debug)]
pub struct FarFrame {
    pub heights: bool,
    pub redraw: bool,
    pub gpu: GpuFarShading,
}

/// What the view sees this frame that its map is made from.
#[derive(Clone, Copy, Debug)]
pub struct FarInput {
    pub settings: FarShading,
    pub camera: Vec3,
    /// The way the sun's light travels, where there is a sun.
    pub sun: Option<Vec3>,
    pub origin: I64Vec3,
    /// What the far geometry holds, as a number that changes when it does.
    pub stamp: u64,
    /// Where the real shadows give way to the map, from the camera, in metres.
    pub fade: [f32; 2],
    /// The map's picture or its depth was just made, and holds nothing yet.
    pub fresh: bool,
}

impl FarMap {
    /// This frame's map: `None` with it off or no sun; else whether it is
    /// drawn again, and what the shaders read.
    pub fn plan(&mut self, input: FarInput) -> Option<FarFrame> {
        let settings = input.settings.bounded();
        let Some(sun) = input.sun.filter(|_| settings.enabled).map(|way| -way.normalize_or(Vec3::NEG_Y)) else {
            self.drawn = None;
            return None;
        };
        self.since = self.since.saturating_add(1);
        let size = 2.0 * settings.distance;
        let (heights, redraw) = match &self.drawn {
            None => (true, true),
            Some(drawn) => {
                let moved =
                    ((input.camera.x - drawn.middle[0]).powi(2) + (input.camera.z - drawn.middle[1]).powi(2)).sqrt();
                let turned = drawn.sun.dot(sun).clamp(-1.0, 1.0).acos().to_degrees();
                let heights = input.fresh
                    || drawn.settings != settings
                    || drawn.origin != input.origin
                    || moved > MOVE_SHARE * size
                    || (input.stamp != self.stamp && self.since >= SETTLE_FRAMES);
                (heights, heights || turned > TURN_DEGREES)
            }
        };
        if heights {
            let gpu = layout(&settings, input.camera);
            let middle = [input.camera.x, input.camera.z];
            self.drawn = Some(Drawn { settings, middle, sun, origin: input.origin, gpu });
            self.stamp = input.stamp;
            self.since = 0;
        }
        let drawn = self.drawn.as_mut().expect("drawn above");
        if redraw {
            drawn.sun = sun;
        }
        let texel = settings.texel();
        let gpu = GpuFarShading {
            fade: input.fade,
            // Past a few hundred metres, where the screen's own occlusion has little left to find.
            ao_fade: [32.0 * texel, 64.0 * texel],
            ..drawn.gpu
        };
        Some(FarFrame { heights, redraw, gpu })
    }

    /// Forgets the map, for it to be drawn afresh when next asked for.
    pub fn forget(&mut self) {
        self.drawn = None;
    }
}

/// A number that changes when the far geometry the map is drawn from
/// does: a terrain's tiles or dug ground, a world of blocks' chunks, or the
/// level's far meshes.
pub(crate) fn stamp(
    terrains: &[crate::terrain::Drawn],
    blocks: &[crate::blocks::DrawnBlocks],
    far_meshes: &std::sync::Arc<[Vec<crate::MeshHandle>]>,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for terrain in terrains {
        terrain.entity.hash(&mut hasher);
        terrain.corner.to_array().map(f32::to_bits).hash(&mut hasher);
        (std::sync::Arc::as_ptr(&terrain.tree) as *const u8 as usize).hash(&mut hasher);
        terrain.dug.as_ref().map(|(_, draws, _)| std::sync::Arc::as_ptr(draws) as *const u8 as usize).hash(&mut hasher);
    }
    for world in blocks {
        world.entity.hash(&mut hasher);
        (std::sync::Arc::as_ptr(&world.chunks) as *const u8 as usize, world.chunks.len()).hash(&mut hasher);
    }
    (std::sync::Arc::as_ptr(far_meshes) as *const u8 as usize, far_meshes.len()).hash(&mut hasher);
    hasher.finish()
}

/// The map round `camera` as `settings` lay it out: its middle on whole
/// texels across the ground and its base on whole 16 m, so drawn again from
/// a little further on it lines up with itself.
fn layout(settings: &FarShading, camera: Vec3) -> GpuFarShading {
    let texel = settings.texel();
    let size = 2.0 * settings.distance;
    let snap = |at: f32| (at / texel).round() * texel;
    let low = [snap(camera.x) - settings.distance, snap(camera.z) - settings.distance];
    let base = (camera.y / 16.0).round() * 16.0;
    let top = base + DEPTH_RANGE * 0.5;
    GpuFarShading {
        view_proj: view_proj(low, size, top),
        planes: [
            [1.0, 0.0, 0.0, -low[0]],
            [-1.0, 0.0, 0.0, low[0] + size],
            [0.0, 0.0, 1.0, -low[1]],
            [0.0, 0.0, -1.0, low[1] + size],
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        origin: low,
        size,
        texture: 0,
        base,
        top,
        range: DEPTH_RANGE,
        on: 1,
        fade: [0.0; 2],
        ao_fade: [0.0; 2],
        texel,
        soft: texel,
        ao_strength: AO_STRENGTH,
        _pad: 0.0,
    }
}

/// The projection that draws the map from straight above, as a virtual
/// shadow page is drawn by light travelling straight down: across along x,
/// up the picture along z, from `low`, `size` metres across; its depth 0 at
/// `top`, 1 at `DEPTH_RANGE` below it.
fn view_proj(low: [f32; 2], size: f32, top: f32) -> Mat4Cols {
    let scale = 2.0 / size;
    [
        [scale, 0.0, 0.0, 0.0],
        [0.0, 0.0, -1.0 / DEPTH_RANGE, 0.0],
        [0.0, scale, 0.0, 0.0],
        [-low[0] * scale - 1.0, -low[1] * scale - 1.0, top / DEPTH_RANGE, 1.0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(camera: Vec3, sun: Vec3) -> FarInput {
        FarInput {
            settings: FarShading::default(),
            camera,
            sun: Some(sun),
            origin: I64Vec3::ZERO,
            stamp: 1,
            fade: [3000.0, 3600.0],
            fresh: false,
        }
    }

    fn project(m: &Mat4Cols, p: Vec3) -> [f32; 3] {
        let row = |r: usize| m[0][r] * p.x + m[1][r] * p.y + m[2][r] * p.z + m[3][r];
        [row(0), row(1), row(2)]
    }

    #[test]
    fn the_map_is_drawn_first_then_kept_until_the_sun_turns_or_the_camera_moves_well_across_it() {
        let mut map = FarMap::default();
        let sun = Vec3::new(0.3, -1.0, 0.2).normalize();
        let first = map.plan(input(Vec3::ZERO, sun)).unwrap();
        assert!(first.heights && first.redraw, "drawn the first time");
        assert!(!map.plan(input(Vec3::new(500.0, 40.0, 0.0), sun)).unwrap().redraw, "kept a short way on");
        // The sun turned by half a degree, then by two: the map is worked out again from the heights kept.
        let turned = |degrees: f32| voxear_core::math::Quat::from_rotation_x(degrees.to_radians()) * sun;
        assert!(!map.plan(input(Vec3::ZERO, turned(0.5))).unwrap().redraw);
        let after_turn = map.plan(input(Vec3::ZERO, turned(2.0))).unwrap();
        assert!(after_turn.redraw && !after_turn.heights);
        assert_eq!(after_turn.gpu.origin, first.gpu.origin, "laid out as its heights were drawn");
        assert!(!map.plan(input(Vec3::ZERO, turned(2.5))).unwrap().redraw, "from where it was last worked out");
        // An eighth of 16 km is 2 km.
        assert!(!map.plan(input(Vec3::new(1900.0, 0.0, 0.0), turned(2.0))).unwrap().redraw);
        let moved = map.plan(input(Vec3::new(2100.0, 0.0, 0.0), turned(2.0))).unwrap();
        assert!(moved.heights && moved.redraw);
    }

    #[test]
    fn a_change_to_the_far_geometry_draws_it_again_only_after_it_settles() {
        let mut map = FarMap::default();
        let sun = Vec3::NEG_Y;
        map.plan(input(Vec3::ZERO, sun));
        let changed = FarInput { stamp: 2, ..input(Vec3::ZERO, sun) };
        let redrawn: Vec<bool> = (0..SETTLE_FRAMES + 1).map(|_| map.plan(changed).unwrap().heights).collect();
        assert_eq!(redrawn.iter().filter(|&&r| r).count(), 1, "once, not every frame");
        assert!(redrawn[SETTLE_FRAMES as usize - 1]);
    }

    #[test]
    fn off_or_without_a_sun_there_is_no_map() {
        let mut map = FarMap::default();
        let off = FarInput {
            settings: FarShading { enabled: false, ..FarShading::default() },
            ..input(Vec3::ZERO, Vec3::NEG_Y)
        };
        assert!(map.plan(off).is_none());
        assert!(map.plan(FarInput { sun: None, ..input(Vec3::ZERO, Vec3::NEG_Y) }).is_none());
    }

    #[test]
    fn its_projection_takes_the_map_onto_the_picture_highest_nearest() {
        let mut map = FarMap::default();
        let gpu = map.plan(input(Vec3::new(100.0, 37.0, -50.0), Vec3::NEG_Y)).unwrap().gpu;
        let [low_x, low_z] = gpu.origin;
        let corner = project(&gpu.view_proj, Vec3::new(low_x, gpu.base, low_z));
        assert!((corner[0] + 1.0).abs() < 1e-4 && (corner[1] + 1.0).abs() < 1e-4, "{corner:?}");
        let far = project(&gpu.view_proj, Vec3::new(low_x + gpu.size, gpu.base, low_z + gpu.size));
        assert!((far[0] - 1.0).abs() < 1e-3 && (far[1] - 1.0).abs() < 1e-3, "{far:?}");
        let high = project(&gpu.view_proj, Vec3::new(0.0, gpu.top, 0.0))[2];
        let ground = project(&gpu.view_proj, Vec3::new(0.0, gpu.base, 0.0))[2];
        assert!(high.abs() < 1e-5 && (ground - 0.5).abs() < 1e-5, "{high} {ground}");
        assert_eq!(gpu.base, 32.0, "on whole 16 m");
        assert!((gpu.texel - 16000.0 / 2048.0).abs() < 1e-4);
        // The planes keep what is over the map.
        let inside = |p: Vec3| gpu.planes[..4].iter().all(|q| q[0] * p.x + q[1] * p.y + q[2] * p.z + q[3] >= 0.0);
        assert!(inside(Vec3::new(100.0, 0.0, -50.0)));
        assert!(!inside(Vec3::new(100.0 + 9000.0, 0.0, -50.0)));
    }
}
