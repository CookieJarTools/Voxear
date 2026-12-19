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
//! - **Spread over frames**: a new map is made while the one before stays
//!   shown, from a second picture: its heights a strip of rows a frame
//!   ([`HEIGHT_STRIPS`], split where each draws about as much of the worlds
//!   of blocks), then the map pass a strip a frame ([`MAP_STRIPS`]), and it
//!   is shown once its last strip is worked out. So no frame draws it all.
//!   Seen from straight above, a world of blocks' sides cover nothing, so
//!   only its faces turned up are drawn into it.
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

/// How many frames drawing the heights again is spread over, a strip of
/// the map's rows each, when the map shown can stay up meanwhile.
pub const HEIGHT_STRIPS: u32 = 8;
/// How many frames working the map out again is spread over, a strip of its
/// rows each, into the picture not shown.
pub const MAP_STRIPS: u32 = 4;

/// Whether the heights are drawn again each time the last drawing is done,
/// to time what drawing them costs: `VOXEAR_FAR_SHADING_REDRAW=1`.
pub fn redraw_forced() -> bool {
    static FORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORCED.get_or_init(|| std::env::var("VOXEAR_FAR_SHADING_REDRAW").is_ok_and(|v| v == "1"))
}

/// What a view keeps of its map from frame to frame: the map shown, and
/// the one being made in its place, a strip a frame. It has two pictures,
/// one shown while the other is worked out, and one depth, which the map
/// shown no longer needs once it is worked out.
#[derive(Clone, Debug, Default)]
pub struct FarMap {
    shown: Option<Shown>,
    making: Option<Making>,
    /// What the far geometry held when its heights were last drawn.
    stamp: u64,
    /// Frames since its heights were last begun.
    since: u32,
}

/// How a map is laid out round the camera.
#[derive(Clone, Copy, Debug)]
struct Layout {
    settings: FarShading,
    /// The camera's place across the ground the map is round.
    middle: [f32; 2],
    /// The world's middle (see `voxear_scene::WorldOrigin`).
    origin: I64Vec3,
    gpu: GpuFarShading,
}

/// The map shown: its layout, the way towards the sun it was worked out
/// for, and which of the two pictures it is.
#[derive(Clone, Copy, Debug)]
struct Shown {
    layout: Layout,
    sun: Vec3,
    picture: usize,
}

/// A map being made: its layout, the way towards the sun it is worked out
/// for, and its next step.
#[derive(Clone, Copy, Debug)]
struct Making {
    layout: Layout,
    sun: Vec3,
    step: Step,
    /// Where each strip of its heights starts, and the last ends.
    strips: [u32; HEIGHT_STRIPS as usize + 1],
}

/// The next strip a map being made draws: of its heights, or of the map
/// worked out from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Heights(u32),
    Map(u32),
}

/// A strip of the map's rows, from the first to before the last, as a
/// frame draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    pub rows: [u32; 2],
}

/// What a view's frame does with its map: which strip of the far geometry's
/// depth it draws again, cleared first where it is the first strip; which
/// strip of the map it works out from the depth, into which picture; which
/// picture the shaders read; and what they read of it, with its texture
/// still to fill in, and what the strips this frame are drawn by.
#[derive(Clone, Copy, Debug)]
pub struct FarFrame {
    pub heights: Option<(Strip, bool)>,
    pub map: Option<Strip>,
    pub target: usize,
    pub shown: usize,
    pub gpu: GpuFarShading,
    pub making: GpuFarShading,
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
    /// The picture shown or the depth was just made, and holds nothing yet.
    pub fresh: bool,
    /// Draw its heights again once the last drawing is done, whatever has
    /// changed, to time it (see [`redraw_forced`]).
    pub force: bool,
}

impl FarMap {
    /// This frame's map: `None` with it off or no sun; else what it draws
    /// again, and what the shaders read.
    ///
    /// With no map to show, or where the one shown is laid out for other
    /// settings or another middle of the world, it is all drawn at once.
    /// Otherwise the map shown stays up while the next is made over a few
    /// frames, a strip of its heights then a strip of the map a frame
    /// ([`HEIGHT_STRIPS`], [`MAP_STRIPS`]), and shown once it is done: so no
    /// frame draws it all. The heights' strips each take about as much of
    /// the drawing as `row_costs` says, a number for each row of the map
    /// laid out as given (none: as many rows each), asked for when a map
    /// begins to be made.
    pub fn plan(&mut self, input: FarInput, row_costs: impl FnOnce(&GpuFarShading) -> Vec<f32>) -> Option<FarFrame> {
        let settings = input.settings.bounded();
        let Some(sun) = input.sun.filter(|_| settings.enabled).map(|way| -way.normalize_or(Vec3::NEG_Y)) else {
            self.forget();
            return None;
        };
        self.since = self.since.saturating_add(1);
        let size = 2.0 * settings.distance;
        let at_once = input.fresh
            || self.shown.is_none_or(|shown| shown.layout.settings != settings || shown.layout.origin != input.origin);
        let latest = self.making.map(|making| making.layout).or(self.shown.map(|shown| shown.layout));
        let moved = latest.is_none_or(|layout| {
            let (x, z) = (input.camera.x - layout.middle[0], input.camera.z - layout.middle[1]);
            (x * x + z * z).sqrt() > MOVE_SHARE * size
        });
        let settled = input.stamp != self.stamp && self.since >= SETTLE_FRAMES;
        let forced = input.force && self.making.is_none();
        if at_once || moved || settled || forced {
            let layout = Layout {
                settings,
                middle: [input.camera.x, input.camera.z],
                origin: input.origin,
                gpu: layout(&settings, input.camera),
            };
            let strips = match at_once {
                true => [0; HEIGHT_STRIPS as usize + 1],
                false => balanced(&row_costs(&layout.gpu), settings.resolution),
            };
            self.making = Some(Making { layout, sun, step: Step::Heights(0), strips });
            self.stamp = input.stamp;
            self.since = 0;
        }
        // The sun turned: the map worked out again from the heights kept.
        if let (None, Some(shown)) = (self.making, self.shown) {
            let turned = shown.sun.dot(sun).clamp(-1.0, 1.0).acos().to_degrees();
            if turned > TURN_DEGREES {
                let strips = [0; HEIGHT_STRIPS as usize + 1];
                self.making = Some(Making { layout: shown.layout, sun, step: Step::Map(0), strips });
            }
        }
        let target = self.shown.map_or(0, |shown| 1 - shown.picture);
        let side = settings.resolution;
        let strip = |at: u32, of: u32| Strip { rows: [side * at / of, side * (at + 1) / of] };
        let whole = Strip { rows: [0, side] };
        let (mut heights, mut map) = (None, None);
        let mut making_gpu = self.shown.map(|shown| shown.layout.gpu);
        if let Some(making) = self.making.as_mut() {
            making_gpu = Some(making.layout.gpu);
            match (at_once, making.step) {
                (true, _) => {
                    (heights, map) = (Some((whole, true)), Some(whole));
                    making.step = Step::Map(MAP_STRIPS);
                }
                (false, Step::Heights(at)) => {
                    let drawn = Strip { rows: [making.strips[at as usize], making.strips[at as usize + 1]] };
                    heights = Some((drawn, at == 0));
                    making.step = match at + 1 {
                        HEIGHT_STRIPS => Step::Map(0),
                        next => Step::Heights(next),
                    };
                    making_gpu = Some(strip_gpu(&making.layout.gpu, drawn));
                }
                (false, Step::Map(at)) => {
                    // Worked out for the sun as it is when the first strip is.
                    if at == 0 {
                        making.sun = sun;
                    }
                    map = Some(strip(at, MAP_STRIPS));
                    making.step = Step::Map(at + 1);
                }
            }
            if making.step == Step::Map(MAP_STRIPS) {
                self.shown = Some(Shown { layout: making.layout, sun: making.sun, picture: target });
                self.making = None;
            }
        }
        let shown = self.shown.as_ref()?;
        let texel = settings.texel();
        let gpu = GpuFarShading {
            fade: input.fade,
            // Past a few hundred metres, where the screen's own occlusion has little left to find.
            ao_fade: [32.0 * texel, 64.0 * texel],
            ..shown.layout.gpu
        };
        let making = making_gpu.unwrap_or(gpu);
        Some(FarFrame { heights, map, target, shown: shown.picture, gpu, making })
    }

    /// Which of its two pictures is shown, where one is.
    pub fn shown_picture(&self) -> Option<usize> {
        self.shown.map(|shown| shown.picture)
    }

    /// Forgets the map, for it to be drawn afresh when next asked for.
    pub fn forget(&mut self) {
        self.shown = None;
        self.making = None;
    }
}

/// Where each of the heights' strips starts, and the last ends, for each to
/// cost about as much to draw as the next, by what `costs` says each row
/// costs: a share of the average added to every row, for the ground that is
/// not counted, and every strip at least a row. As many rows each without
/// costs.
fn balanced(costs: &[f32], side: u32) -> [u32; HEIGHT_STRIPS as usize + 1] {
    let strips = HEIGHT_STRIPS;
    let even = |at: u32| side * at / strips;
    let total: f32 = costs.iter().sum();
    if costs.len() != side as usize || total <= 0.0 {
        return std::array::from_fn(|at| even(at as u32));
    }
    let floor = 0.05 * total / side as f32;
    let share = (total + floor * side as f32) / strips as f32;
    let mut starts = [side; HEIGHT_STRIPS as usize + 1];
    starts[0] = 0;
    let (mut summed, mut strip) = (0.0, 1);
    for (row, cost) in costs.iter().enumerate() {
        summed += cost + floor;
        while strip < strips as usize && summed >= share * strip as f32 {
            starts[strip] = row as u32 + 1;
            strip += 1;
        }
    }
    // Each at least a row, the last ending at the map's edge.
    for at in 1..strips as usize {
        let most = side - (strips - at as u32);
        starts[at] = starts[at].max(starts[at - 1] + 1).min(most);
    }
    starts
}

/// How much drawing each row of the map laid out as `gpu` takes of the
/// worlds of blocks, `offset` from their corners: the faces turned up of
/// each chunk, shared among the rows its box lies across. Worlds that are
/// turned are left out, as small as they are.
pub(crate) fn block_row_costs(gpu: &GpuFarShading, blocks: &[crate::blocks::DrawnBlocks], offset: Vec3) -> Vec<f32> {
    let side = (gpu.size / gpu.texel).round() as usize;
    // Each row's cost as how much it changes by from the row before, summed up at the end.
    let mut steps = vec![0.0f32; side + 1];
    let row = |z: f32| ((z - gpu.origin[1]) / gpu.texel).floor().clamp(0.0, side as f32) as usize;
    for world in blocks.iter().filter(|world| world.turn.is_none()) {
        let corner = world.corner - offset;
        for chunk in world.chunks.iter() {
            let [low, high] = chunk.bounds.map(|at| at + corner);
            if high.x < gpu.origin[0] || low.x > gpu.origin[0] + gpu.size {
                continue;
            }
            let up = if chunk.cone.is_some() { chunk.facings[0][1] } else { chunk.facings[2][1] };
            let (from, to) = (row(low.z), row(high.z).max(row(low.z) + 1).min(side));
            if from >= to {
                continue;
            }
            let each = (up + chunk.parts[1]) as f32 / (to - from) as f32;
            steps[from] += each;
            steps[to] -= each;
        }
    }
    let mut cost = 0.0;
    steps[..side]
        .iter()
        .map(|step| {
            cost += step;
            cost.max(0.0)
        })
        .collect()
}

/// `gpu`'s layout with its planes round a strip of its rows alone, for the
/// far geometry within it to be drawn.
fn strip_gpu(gpu: &GpuFarShading, Strip { rows: [first, end] }: Strip) -> GpuFarShading {
    let mut strip = *gpu;
    let [low, high] = [first, end].map(|row| gpu.origin[1] + row as f32 * gpu.texel);
    strip.planes[2] = [0.0, 0.0, 1.0, -low];
    strip.planes[3] = [0.0, 0.0, -1.0, high];
    strip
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
            force: false,
        }
    }

    impl FarMap {
        /// As [`FarMap::plan`], the heights' strips as many rows each.
        fn plan_evenly(&mut self, input: FarInput) -> Option<FarFrame> {
            self.plan(input, |_| Vec::new())
        }
    }

    fn project(m: &Mat4Cols, p: Vec3) -> [f32; 3] {
        let row = |r: usize| m[0][r] * p.x + m[1][r] * p.y + m[2][r] * p.z + m[3][r];
        [row(0), row(1), row(2)]
    }

    /// Whether a frame draws anything of the map again.
    fn draws(frame: &FarFrame) -> bool {
        frame.heights.is_some() || frame.map.is_some()
    }

    /// The frames from `first` on until a map is shown that was not, as
    /// `next` plans each after the first.
    fn until_shown(first: FarFrame, mut next: impl FnMut() -> FarFrame) -> Vec<FarFrame> {
        let mut frames = vec![first];
        while frames.last().unwrap().shown == first.shown && frames.len() < 100 {
            frames.push(next());
        }
        frames
    }

    #[test]
    fn the_map_is_drawn_first_then_kept_until_the_sun_turns_or_the_camera_moves_well_across_it() {
        let mut map = FarMap::default();
        let sun = Vec3::new(0.3, -1.0, 0.2).normalize();
        let first = map.plan_evenly(input(Vec3::ZERO, sun)).unwrap();
        let whole = Strip { rows: [0, 2048] };
        assert_eq!((first.heights, first.map), (Some((whole, true)), Some(whole)), "drawn whole the first time");
        assert_eq!(first.shown, first.target, "and shown at once");
        assert!(!draws(&map.plan_evenly(input(Vec3::new(500.0, 40.0, 0.0), sun)).unwrap()), "kept a short way on");
        // The sun turned by half a degree, then by two: the map is worked out again from the heights kept.
        let turned = |degrees: f32| voxear_core::math::Quat::from_rotation_x(degrees.to_radians()) * sun;
        assert!(!draws(&map.plan_evenly(input(Vec3::ZERO, turned(0.5))).unwrap()));
        let after_turn = map.plan_evenly(input(Vec3::ZERO, turned(2.0))).unwrap();
        let worked_out = until_shown(after_turn, || map.plan_evenly(input(Vec3::ZERO, turned(2.0))).unwrap());
        assert_eq!(worked_out.len(), MAP_STRIPS as usize);
        assert!(worked_out.iter().all(|frame| frame.heights.is_none() && frame.map.is_some()));
        assert_eq!(worked_out.last().unwrap().gpu.origin, first.gpu.origin, "laid out as its heights were drawn");
        assert!(!draws(&map.plan_evenly(input(Vec3::ZERO, turned(2.5))).unwrap()), "from where it was last worked out");
        // An eighth of 16 km is 2 km.
        assert!(!draws(&map.plan_evenly(input(Vec3::new(1900.0, 0.0, 0.0), turned(2.0))).unwrap()));
        let moved = map.plan_evenly(input(Vec3::new(2100.0, 0.0, 0.0), turned(2.0))).unwrap();
        assert_eq!(moved.heights.map(|(_, first)| first), Some(true));
    }

    #[test]
    fn a_new_map_is_made_a_strip_a_frame_while_the_one_shown_stays_up() {
        let mut map = FarMap::default();
        let sun = Vec3::new(0.3, -1.0, 0.2).normalize();
        let first = map.plan_evenly(input(Vec3::ZERO, sun)).unwrap();
        let on = Vec3::new(2100.0, 0.0, 0.0);
        let begun = map.plan_evenly(input(on, sun)).unwrap();
        let frames = until_shown(begun, || map.plan_evenly(input(on, sun)).unwrap());
        assert_eq!(frames.len(), (HEIGHT_STRIPS + MAP_STRIPS) as usize, "a strip a frame");
        let (made, last) = frames.split_at(frames.len() - 1);
        // Until the last strip, the old map is shown as it was laid out; then the new one, from the other picture.
        assert!(made.iter().all(|frame| frame.shown == first.shown && frame.gpu.origin == first.gpu.origin));
        assert_eq!(last[0].shown, 1 - first.shown);
        assert!(frames.iter().all(|frame| frame.target == 1 - first.shown));
        assert!(last[0].gpu.origin[0] > first.gpu.origin[0] + 2000.0, "{:?}", last[0].gpu.origin);
        // The heights' strips, the first clearing, then the map's, each covering every row once, in order.
        let heights: Vec<_> = frames.iter().filter_map(|frame| frame.heights).collect();
        let maps: Vec<_> = frames.iter().filter_map(|frame| frame.map).collect();
        assert_eq!(heights.len(), HEIGHT_STRIPS as usize);
        assert!(frames[..HEIGHT_STRIPS as usize].iter().all(|frame| frame.map.is_none()));
        let cleared: Vec<bool> = heights.iter().map(|(_, cleared)| *cleared).collect();
        assert!(cleared[0] && !cleared[1..].contains(&true), "the first alone clears it: {cleared:?}");
        for strips in [heights.iter().map(|(strip, _)| *strip).collect::<Vec<_>>(), maps] {
            assert_eq!(strips.first().unwrap().rows[0], 0);
            assert_eq!(strips.last().unwrap().rows[1], 2048);
            assert!(strips.windows(2).all(|pair| pair[0].rows[1] == pair[1].rows[0]), "{strips:?}");
        }
        // Each heights strip is drawn within planes round its own rows, of the new layout.
        for frame in &frames[..HEIGHT_STRIPS as usize] {
            let (Strip { rows: [from, to] }, _) = frame.heights.unwrap();
            let gpu = frame.making;
            let row_at = |row: u32| Vec3::new(on.x, 0.0, gpu.origin[1] + (row as f32 + 0.5) * gpu.texel);
            let inside = |p: Vec3| gpu.planes[..4].iter().all(|q| q[0] * p.x + q[1] * p.y + q[2] * p.z + q[3] >= 0.0);
            assert!(inside(row_at(from)) && inside(row_at(to - 1)));
            assert!(!inside(row_at(to + 1)) && (from == 0 || !inside(row_at(from - 2))));
        }
    }

    #[test]
    fn the_heights_strips_each_take_about_as_much_drawing() {
        // Most of the drawing in a band round the middle, as round the camera in a world of blocks.
        let side = 2048;
        let costs: Vec<f32> = (0..side).map(|row| if (896..1152).contains(&row) { 100.0 } else { 1.0 }).collect();
        let starts = balanced(&costs, side);
        assert_eq!((starts[0], starts[HEIGHT_STRIPS as usize]), (0, side));
        assert!(starts.windows(2).all(|pair| pair[0] < pair[1]), "{starts:?}");
        let floor = 0.05 * costs.iter().sum::<f32>() / side as f32;
        let each: Vec<f32> = starts
            .windows(2)
            .map(|pair| costs[pair[0] as usize..pair[1] as usize].iter().map(|c| c + floor).sum())
            .collect();
        let most = each.iter().copied().fold(0.0, f32::max);
        let share = each.iter().sum::<f32>() / HEIGHT_STRIPS as f32;
        assert!(most < share * 1.1, "{each:?}");
        // Without costs, or with nothing to draw, as many rows each.
        let even: Vec<u32> = (0..=HEIGHT_STRIPS).map(|at| side * at / HEIGHT_STRIPS).collect();
        assert_eq!(balanced(&[], side).to_vec(), even);
        assert_eq!(balanced(&vec![0.0; side as usize], side).to_vec(), even);
        // All the cost in one row: the strips round it a row each, none empty.
        let mut one = vec![0.0; side as usize];
        one[side as usize - 1] = 5.0;
        let starts = balanced(&one, side);
        assert!(
            starts.windows(2).all(|pair| pair[0] < pair[1]) && starts[HEIGHT_STRIPS as usize] == side,
            "{starts:?}"
        );
    }

    #[test]
    fn new_settings_or_a_new_picture_draw_it_all_at_once() {
        let mut map = FarMap::default();
        let sun = Vec3::NEG_Y;
        map.plan_evenly(input(Vec3::ZERO, sun));
        let finer =
            FarInput { settings: FarShading { resolution: 1024, ..FarShading::default() }, ..input(Vec3::ZERO, sun) };
        let whole = Strip { rows: [0, 1024] };
        let changed = map.plan_evenly(finer).unwrap();
        assert_eq!((changed.heights, changed.map, changed.shown), (Some((whole, true)), Some(whole), changed.target));
        let fresh = map.plan_evenly(FarInput { fresh: true, ..finer }).unwrap();
        assert_eq!((fresh.heights, fresh.map), (Some((whole, true)), Some(whole)));
    }

    #[test]
    fn a_change_to_the_far_geometry_draws_it_again_only_after_it_settles() {
        let mut map = FarMap::default();
        let sun = Vec3::NEG_Y;
        map.plan_evenly(input(Vec3::ZERO, sun));
        let changed = FarInput { stamp: 2, ..input(Vec3::ZERO, sun) };
        let begun: Vec<bool> = (0..SETTLE_FRAMES + 1)
            .map(|_| map.plan_evenly(changed).unwrap().heights.is_some_and(|(_, first)| first))
            .collect();
        assert_eq!(begun.iter().filter(|&&b| b).count(), 1, "once, not every frame");
        assert!(begun[SETTLE_FRAMES as usize - 1]);
    }

    #[test]
    fn off_or_without_a_sun_there_is_no_map() {
        let mut map = FarMap::default();
        let off = FarInput {
            settings: FarShading { enabled: false, ..FarShading::default() },
            ..input(Vec3::ZERO, Vec3::NEG_Y)
        };
        assert!(map.plan_evenly(off).is_none());
        assert!(map.plan_evenly(FarInput { sun: None, ..input(Vec3::ZERO, Vec3::NEG_Y) }).is_none());
    }

    #[test]
    fn its_projection_takes_the_map_onto_the_picture_highest_nearest() {
        let mut map = FarMap::default();
        let gpu = map.plan_evenly(input(Vec3::new(100.0, 37.0, -50.0), Vec3::NEG_Y)).unwrap().gpu;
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
