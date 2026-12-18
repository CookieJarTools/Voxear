//! Camera Rig: a camera that keeps a group of Objs in view, as a co-op
//! game's players, and shakes.
//!
//! The easy way is the component: put a Camera Rig on an Obj with a Camera
//! and give it its targets. While playing it moves the Obj so every target
//! is framed with a margin round them, pulls back as they spread apart and
//! comes in as they gather, between a nearest and a farthest zoom. The
//! group's middle may wander inside a dead zone before the camera follows,
//! and both following and zooming ease in over their damping times. Side
//! View turns the camera square to the world's X–Y plane, looking along +Z,
//! for a game played side on; otherwise it keeps the turn it was given.
//!
//! Zoom is measured as the Camera's orthographic Size is: half the height
//! of what is kept in view, in metres. A perspective camera gets it by its
//! distance from the targets, an orthographic one by its Size.
//!
//! Shakes are asked for with an amount, how far the camera jolts in metres
//! at first, and how long they last, fading to nothing; it turns a little
//! as well, by `shake_turn` degrees a metre. With `shake_on_impacts` a
//! target that stops suddenly, as from a hard landing, shakes it by how
//! much faster than `impact_speed` it was going.
//!
//! The rig runs after the scripts' LateUpdate, before world transforms are
//! worked out, and only while playing: in the editor the camera stays where
//! it was put.

use serde::{Deserialize, Serialize};
use voxear_core::math::{Mat4, Quat, Vec2, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_render::{Camera, Projection};
use voxear_scene::{Destroying, Parent, Transform, world_matrix};

use crate::lod_groups::FileRef;
use crate::prefab::ObjPath;

/// Keeps its targets framed by the camera on its Obj (see the module).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraRig {
    /// The Objs kept in view.
    pub targets: Vec<Entity>,
    /// Looks along +Z, square to the world's X–Y plane, for a side-on game.
    pub side_view: bool,
    /// Room kept round the targets, sideways and up and down, in metres.
    pub margin: [f32; 2],
    /// The nearest and farthest it zooms, as half the height kept in view,
    /// in metres.
    pub min_size: f32,
    pub max_size: f32,
    /// How far the targets' middle moves from where the camera looks,
    /// sideways and up and down in metres, before the camera follows.
    pub dead_zone: [f32; 2],
    /// About how long the camera takes to catch up, in seconds: moving
    /// after the targets, and zooming. 0 keeps up at once.
    pub follow_damping: f32,
    pub zoom_damping: f32,
    /// How fast shakes jolt, in jolts a second.
    pub shake_frequency: f32,
    /// How far shakes turn the camera, in degrees for each metre of shake.
    pub shake_turn: f32,
    /// Whether a target stopping suddenly shakes the camera.
    pub shake_on_impacts: bool,
    /// How fast a target must have been going, in metres a second, for
    /// stopping to shake the camera.
    pub impact_speed: f32,
}

impl Component for CameraRig {}

impl Default for CameraRig {
    fn default() -> Self {
        Self {
            targets: Vec::new(),
            side_view: false,
            margin: [2.0, 1.5],
            min_size: 4.0,
            max_size: 30.0,
            dead_zone: [0.5, 0.5],
            follow_damping: 0.3,
            zoom_damping: 0.6,
            shake_frequency: 12.0,
            shake_turn: 3.0,
            shake_on_impacts: false,
            impact_speed: 8.0,
        }
    }
}

/// A shake under way: how far it jolts at first, how long it lasts, and
/// how long it has run.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shake {
    amount: f32,
    duration: f32,
    age: f32,
}

/// What a rig keeps between frames while playing: where it looks and how
/// much it sees, the turn it was given, where it put its Obj, its shakes,
/// and its targets' last places and speeds.
#[derive(Clone, Debug, Default)]
pub struct RigMotion {
    /// Where it looks: sideways and up along its turn, and how deep.
    aim: Option<Vec3>,
    size: f32,
    turn: Option<Quat>,
    /// Where it left its Obj, and where it was before the shake was added.
    placed: Option<(Vec3, Quat)>,
    steady: Option<Vec3>,
    shakes: Vec<Shake>,
    /// Whether it was shaken last frame, so it is put back steady after.
    shook: bool,
    clock: f32,
    seen: Vec<(Entity, Vec3, Vec3)>,
}

impl Component for RigMotion {}

/// The shape of the picture the game is drawn into, width over height,
/// which a rig frames for. Set by the window, `vox render` and the
/// editor's Game view as they draw; 16:9 until then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewAspect(pub f32);

/// How many pixels across and up the picture the game is drawn into is,
/// as the window, `vox render` and the editor's Game view set it with its
/// shape; 1920×1080 until then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewPixels(pub [u32; 2]);

/// Sets the shape of the picture the game is drawn into, and its size.
pub fn set_view_aspect(world: &mut World, width: f32, height: f32) {
    if width > 0.0 && height > 0.0 {
        world.insert_resource(ViewAspect(width / height));
        let pixels = ViewPixels([width.round() as u32, height.round() as u32]);
        if world.resource::<ViewPixels>() != Some(&pixels) {
            world.insert_resource(pixels);
        }
    }
}

/// Shakes the rig on `rig` by `amount` metres at first, fading out over
/// `duration` seconds. Returns false when it has no Camera Rig.
pub fn shake(world: &mut World, rig: Entity, amount: f32, duration: f32) -> bool {
    if !world.has::<CameraRig>(rig) || !amount.is_finite() || !duration.is_finite() {
        return false;
    }
    if amount <= 0.0 || duration <= 0.0 {
        return true;
    }
    if !world.has::<RigMotion>(rig) {
        world.insert(rig, RigMotion::default());
    }
    let motion = world.get_mut::<RigMotion>(rig).expect("given");
    motion.shakes.push(Shake { amount: amount.min(100.0), duration: duration.min(60.0), age: 0.0 });
    true
}

/// Shakes every Camera Rig, as an explosion felt by every player's camera.
pub fn shake_all(world: &mut World, amount: f32, duration: f32) -> usize {
    let rigs: Vec<Entity> =
        world.query_ref::<Entity>().with::<CameraRig>().without::<Destroying>().into_iter().collect();
    rigs.into_iter().filter(|&rig| shake(world, rig, amount, duration)).count()
}

/// Puts the rig on `rig` straight where its targets have it, with no
/// easing: on the next frame, as a level starts or a player comes back.
pub fn snap(world: &mut World, rig: Entity) {
    if let Some(motion) = world.get_mut::<RigMotion>(rig) {
        motion.aim = None;
    }
}

/// How much of the world a rig keeps in view now, as half its height in
/// metres; none before it has framed anything.
pub fn size_of(world: &World, rig: Entity) -> Option<f32> {
    world.get::<RigMotion>(rig).filter(|motion| motion.aim.is_some()).map(|motion| motion.size)
}

/// How far a rig's shakes jolt it now, in metres.
pub fn shaking(world: &World, rig: Entity) -> f32 {
    world.get::<RigMotion>(rig).map_or(0.0, |motion| strength(&motion.shakes))
}

fn strength(shakes: &[Shake]) -> f32 {
    shakes.iter().map(|shake| shake.amount * (1.0 - shake.age / shake.duration).max(0.0).powi(2)).sum()
}

/// Moves every Camera Rig's Obj for this frame (see the module).
pub fn update(world: &mut World, delta: f32) {
    let rigs: Vec<(Entity, CameraRig)> = world
        .query_ref::<(Entity, &CameraRig)>()
        .without::<Destroying>()
        .into_iter()
        .map(|(entity, rig)| (entity, rig.clone()))
        .collect();
    if rigs.is_empty() {
        return;
    }
    let aspect = world.resource::<ViewAspect>().map_or(16.0 / 9.0, |aspect| aspect.0);
    for (entity, rig) in rigs {
        update_rig(world, entity, &rig, delta.max(0.0), aspect);
    }
}

fn update_rig(world: &mut World, entity: Entity, rig: &CameraRig, delta: f32, aspect: f32) {
    let Some(&transform) = world.get::<Transform>(entity) else { return };
    let mut motion = world.remove::<RigMotion>(entity).unwrap_or_default();
    let (_, now_turn, now_place) = world_matrix(world, entity).to_scale_rotation_translation();
    // Moved or turned by something else since: that is where it stands, and the turn it keeps.
    let moved = motion
        .placed
        .is_none_or(|(place, turn)| place.distance(now_place) > 1e-4 || turn.dot(now_turn).abs() < 0.99999);
    if moved {
        motion.turn = Some(now_turn);
        motion.steady = Some(now_place);
    }
    let turn = if rig.side_view { Quat::IDENTITY } else { motion.turn.unwrap_or(now_turn) };
    let (right, up, ahead) = (turn * Vec3::X, turn * Vec3::Y, turn * Vec3::Z);

    let camera = world.get::<Camera>(entity).copied();
    let aspect = picture_aspect(camera.as_ref(), aspect);
    let fov = camera.map_or(60f32.to_radians(), |camera| camera.fov_y_for(aspect));
    let reach = (fov * 0.5).tan().max(1e-3);

    let places = live_targets(world, entity, rig);
    if rig.shake_on_impacts {
        impacts(&mut motion, rig, &places, delta);
    }
    motion.seen = places.iter().map(|&(target, at)| (target, at, seen_speed(&motion, target, at, delta))).collect();

    let mut steady = motion.steady.unwrap_or(now_place);
    if let Some((target, half)) = target_box(places.iter().map(|&(_, at)| at), turn, rig) {
        let wanted = wanted_size(rig, half, aspect);
        match motion.aim {
            // The first frame, or after a snap: straight there.
            None => {
                motion.aim = Some(target);
                motion.size = wanted;
            }
            Some(aim) => {
                // Inside the dead zone the camera stays; past it, it follows to the zone's edge.
                let edge = |aim: f32, to: f32, zone: f32| {
                    let zone = zone.max(0.0);
                    if to > aim + zone {
                        to - zone
                    } else if to < aim - zone {
                        to + zone
                    } else {
                        aim
                    }
                };
                let goal = Vec3::new(
                    edge(aim.x, target.x, rig.dead_zone[0]),
                    edge(aim.y, target.y, rig.dead_zone[1]),
                    target.z,
                );
                motion.aim = Some(aim.lerp(goal, ease(delta, rig.follow_damping)));
                motion.size += (wanted - motion.size) * ease(delta, rig.zoom_damping);
            }
        }
        let aim = motion.aim.expect("framed");
        let back = motion.size / reach;
        steady = right * aim.x + up * aim.y + ahead * (aim.z - back);
        if let Some(camera) = world.get_mut::<Camera>(entity)
            && camera.projection == Projection::Orthographic
        {
            camera.size = motion.size;
        }
    }
    motion.steady = Some(steady);

    // The shakes, fading, on top of where it stands.
    motion.clock += delta;
    for shake in &mut motion.shakes {
        shake.age += delta;
    }
    motion.shakes.retain(|shake| shake.age < shake.duration);
    let amount = strength(&motion.shakes);
    let (mut place, mut shown_turn) = (steady, turn);
    if amount > 0.0 {
        let t = motion.clock * rig.shake_frequency.max(0.0);
        let jolt = Vec3::new(noise(t, 1), noise(t, 2), noise(t, 3) * 0.3);
        place += (right * jolt.x + up * jolt.y + ahead * jolt.z) * amount;
        let degrees = amount * rig.shake_turn;
        let roll = Quat::from_rotation_z((noise(t, 4) * degrees).to_radians());
        let tip = Quat::from_euler(
            voxear_core::math::EulerRot::YXZ,
            (noise(t, 5) * degrees * 0.5).to_radians(),
            (noise(t, 6) * degrees * 0.5).to_radians(),
            0.0,
        );
        shown_turn = turn * tip * roll;
    }
    let unshaken = places.is_empty() && amount <= 0.0 && !motion.shook && !rig.side_view;
    motion.shook = amount > 0.0;
    if !unshaken {
        set_world_pose(world, entity, transform, place, shown_turn);
    }
    motion.placed = Some(if unshaken { (now_place, now_turn) } else { (place, shown_turn) });
    world.insert(entity, motion);
}

/// The shape of the picture a camera draws, width over height: the game's
/// picture's, `aspect`, as much of it as its viewport takes.
fn picture_aspect(camera: Option<&Camera>, aspect: f32) -> f32 {
    let window = camera.map_or([1.0, 1.0], |camera| [camera.viewport[2], camera.viewport[3]]);
    aspect * window[0].max(0.01) / window[1].max(0.01)
}

/// A rig's targets that are there, and where each is in the world.
fn live_targets(world: &World, entity: Entity, rig: &CameraRig) -> Vec<(Entity, Vec3)> {
    let live = |target: &&Entity| **target != entity && world.is_alive(**target) && !world.has::<Destroying>(**target);
    rig.targets.iter().filter(live).map(|&target| (target, world_matrix(world, target).w_axis.truncate())).collect()
}

/// The targets' box along `turn`, the margin round it: its middle, sideways
/// and up at the nearest one's depth, and half its width and height. None
/// for no targets.
fn target_box(places: impl Iterator<Item = Vec3>, turn: Quat, rig: &CameraRig) -> Option<(Vec3, Vec2)> {
    let (right, up, ahead) = (turn * Vec3::X, turn * Vec3::Y, turn * Vec3::Z);
    let along = |at: Vec3| Vec3::new(at.dot(right), at.dot(up), at.dot(ahead));
    let (low, high) = places.map(along).fold(None, |bounds: Option<(Vec3, Vec3)>, at| match bounds {
        Some((low, high)) => Some((low.min(at), high.max(at))),
        None => Some((at, at)),
    })?;
    let middle = (low + high) * 0.5;
    let margin = Vec2::new(rig.margin[0].max(0.0), rig.margin[1].max(0.0));
    let half = Vec2::new(high.x - low.x, high.y - low.y) * 0.5 + margin;
    Some((Vec3::new(middle.x, middle.y, low.z), half))
}

/// The size a rig zooms to for a box of `half` on a picture of `aspect`,
/// within its nearest and farthest.
fn wanted_size(rig: &CameraRig, half: Vec2, aspect: f32) -> f32 {
    let (low, high) = (rig.min_size.max(0.01), rig.max_size.max(rig.min_size.max(0.01)));
    half.y.max(half.x / aspect.max(0.01)).clamp(low, high)
}

/// What a rig frames, as the editor draws it, along its turn: the middle
/// of what it keeps in view and half its width and height; the box of its
/// targets with the margin round them; its dead zone, round the middle;
/// and where each target is. Middles lie at the nearest target's depth.
#[derive(Clone, Debug, PartialEq)]
pub struct Framing {
    pub turn: Quat,
    pub view: (Vec3, Vec2),
    pub targets_box: Option<(Vec3, Vec2)>,
    pub dead_zone: Vec2,
    pub targets: Vec<Vec3>,
}

/// What the rig on `entity` frames for a picture of `aspect`: while
/// playing, where it looks now; while editing, where it would look with
/// its targets where they stand. None with no rig, or nothing to frame.
pub fn framing(world: &World, entity: Entity, aspect: f32) -> Option<Framing> {
    let rig = world.get::<CameraRig>(entity)?;
    let motion = world.get::<RigMotion>(entity);
    let own_turn = || world_matrix(world, entity).to_scale_rotation_translation().1;
    let turn =
        if rig.side_view { Quat::IDENTITY } else { motion.and_then(|motion| motion.turn).unwrap_or_else(own_turn) };
    let aspect = picture_aspect(world.get::<Camera>(entity), aspect);
    let places: Vec<Vec3> = live_targets(world, entity, rig).into_iter().map(|(_, at)| at).collect();
    let targets_box = target_box(places.iter().copied(), turn, rig);
    let (aim, size) = match motion.and_then(|motion| Some((motion.aim?, motion.size))) {
        Some(now) => now,
        None => {
            let (middle, half) = targets_box?;
            (middle, wanted_size(rig, half, aspect))
        }
    };
    let world_of = |at: Vec3| turn * at;
    Some(Framing {
        turn,
        view: (world_of(aim), Vec2::new(size * aspect, size)),
        targets_box: targets_box.map(|(middle, half)| (world_of(middle), half)),
        dead_zone: Vec2::new(rig.dead_zone[0].max(0.0), rig.dead_zone[1].max(0.0)),
        targets: places,
    })
}

/// How fast a target was going between the last frame and this one.
fn seen_speed(motion: &RigMotion, target: Entity, at: Vec3, delta: f32) -> Vec3 {
    let before = motion.seen.iter().find(|(seen, ..)| *seen == target);
    match before {
        Some(&(_, was, _)) if delta > 0.0 => (at - was) / delta,
        _ => Vec3::ZERO,
    }
}

/// A shake for each target that lost more than the rig's impact speed
/// since the last frame, by how much more.
fn impacts(motion: &mut RigMotion, rig: &CameraRig, places: &[(Entity, Vec3)], delta: f32) {
    if delta <= 0.0 {
        return;
    }
    for &(target, at) in places {
        let Some(&(_, _, before)) = motion.seen.iter().find(|(seen, ..)| *seen == target) else { continue };
        let now = seen_speed(motion, target, at, delta);
        // Faster than anything moves: it was put somewhere, not stopped.
        if before.length() > 200.0 {
            continue;
        }
        let lost = before.length() - now.length();
        if lost > rig.impact_speed.max(0.0) && before.length() > 0.0 {
            let over = lost - rig.impact_speed.max(0.0);
            motion.shakes.push(Shake { amount: (0.1 + over * 0.04).min(1.0), duration: 0.35, age: 0.0 });
        }
    }
}

/// How far to go towards where it is headed this frame, for a catching up
/// that takes about `damping` seconds.
fn ease(delta: f32, damping: f32) -> f32 {
    if damping <= 1e-4 { 1.0 } else { 1.0 - (-delta * 4.0 / damping).exp() }
}

/// Smooth noise between -1 and 1 along `t`, a different line for each
/// `line`: whole numbers hashed, eased between.
fn noise(t: f32, line: u32) -> f32 {
    let hash = |cell: i64| {
        let mut x =
            (cell as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(line).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        x ^= x >> 31;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 29;
        (x >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    };
    let cell = t.floor();
    let f = t - cell;
    let f = f * f * (3.0 - 2.0 * f);
    let cell = cell as i64;
    hash(cell) + (hash(cell + 1) - hash(cell)) * f
}

/// Puts an Obj at a place and turn in the world, through its parent.
fn set_world_pose(world: &mut World, entity: Entity, transform: Transform, place: Vec3, turn: Quat) {
    let parent = world.get::<Parent>(entity).map(|parent| parent.0);
    let (position, rotation) = match parent {
        Some(parent) => {
            let above = world_matrix(world, parent);
            let local = above.inverse() * Mat4::from_rotation_translation(turn, place);
            let (_, rotation, position) = local.to_scale_rotation_translation();
            (position, rotation)
        }
        None => (place, turn),
    };
    if let Some(at) = world.get_mut::<Transform>(entity) {
        *at = Transform::new(position, rotation.normalize(), transform.scale);
    }
}

/// A Camera Rig as a scene file writes it: its targets by their place in
/// the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraRigData {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<FileRef>,
    pub side_view: bool,
    pub margin: [f32; 2],
    pub min_size: f32,
    pub max_size: f32,
    pub dead_zone: [f32; 2],
    pub follow_damping: f32,
    pub zoom_damping: f32,
    pub shake_frequency: f32,
    pub shake_turn: f32,
    pub shake_on_impacts: bool,
    pub impact_speed: f32,
}

impl Default for CameraRigData {
    fn default() -> Self {
        Self::of(&CameraRig::default(), &|_| None)
    }
}

impl CameraRigData {
    /// A rig as a file saves it, each target where `path` says it is in
    /// that file; a target not being saved is left out.
    pub fn of(rig: &CameraRig, path: &dyn Fn(Entity) -> Option<ObjPath>) -> Self {
        Self {
            targets: rig.targets.iter().filter_map(|&target| path(target)).map(|path| FileRef::new(&path)).collect(),
            side_view: rig.side_view,
            margin: rig.margin,
            min_size: rig.min_size,
            max_size: rig.max_size,
            dead_zone: rig.dead_zone,
            follow_damping: rig.follow_damping,
            zoom_damping: rig.zoom_damping,
            shake_frequency: rig.shake_frequency,
            shake_turn: rig.shake_turn,
            shake_on_impacts: rig.shake_on_impacts,
            impact_speed: rig.impact_speed,
        }
    }

    /// The component, each target found by `lookup`.
    pub fn bind(&self, lookup: &dyn Fn(&ObjPath) -> Option<Entity>) -> CameraRig {
        CameraRig {
            targets: self
                .targets
                .iter()
                .filter_map(|target| target.path().ok())
                .filter_map(|path| lookup(&path))
                .collect(),
            side_view: self.side_view,
            margin: self.margin,
            min_size: self.min_size,
            max_size: self.max_size,
            dead_zone: self.dead_zone,
            follow_damping: self.follow_damping,
            zoom_damping: self.zoom_damping,
            shake_frequency: self.shake_frequency,
            shake_turn: self.shake_turn,
            shake_on_impacts: self.shake_on_impacts,
            impact_speed: self.impact_speed,
        }
    }

    /// Every Obj it refers to.
    pub fn refs(&self) -> anyhow::Result<Vec<ObjPath>> {
        self.targets.iter().map(FileRef::path).collect()
    }

    /// Rewrites each target, as prefabs move paths into the file that holds
    /// an instance.
    pub fn map_refs(&mut self, f: &dyn Fn(&ObjPath) -> ObjPath) -> anyhow::Result<()> {
        for target in &mut self.targets {
            *target = FileRef::new(&f(&target.path()?));
        }
        Ok(())
    }

    /// The whole rig as an override writes it, every value written, since
    /// an override merges into the prefab's.
    pub fn whole(&self) -> anyhow::Result<toml::Value> {
        let mut table = toml::Table::try_from(self)?;
        table.insert("targets".into(), toml::Value::try_from(&self.targets)?);
        Ok(toml::Value::Table(table))
    }
}

pub(crate) fn register() {
    voxear_scripting::set_kind_values(voxear_scripting::ComponentKind::CameraRig, values);
}

// What `values` reads or writes, as `CameraRig` in Voxear.Core numbers them.
const HAS: i32 = 0;
const ADD: i32 = 1;
const REMOVE: i32 = 2;
const SIDE_VIEW: i32 = 3;
const MARGIN: i32 = 4;
const SIZES: i32 = 5;
const DEAD_ZONE: i32 = 6;
const DAMPING: i32 = 7;
const SHAKE_FREQUENCY: i32 = 8;
const SHAKE_TURN: i32 = 9;
const SHAKE_ON_IMPACTS: i32 = 10;
const IMPACT_SPEED: i32 = 11;
const TARGET_COUNT: i32 = 12;
const ADD_TARGET: i32 = 13;
const REMOVE_TARGET: i32 = 14;
const CLEAR_TARGETS: i32 = 15;
const SHAKE: i32 = 16;
const SHAKE_ALL: i32 = 17;
const SNAP: i32 = 18;
const SIZE_NOW: i32 = 19;
const SHAKING: i32 = 20;
// The first target; the next at 1 more each, up to 64.
const TARGET: i32 = 100;
const MOST_TARGETS: i32 = 64;

/// Reads value `what` of `entity`'s Camera Rig, or with `written`, writes
/// it: `None` when it has none, or is gone.
fn values(world: &mut World, entity: Entity, what: i32, written: Option<[f32; 4]>) -> Option<[f32; 4]> {
    if let (SHAKE_ALL, Some([amount, duration, ..])) = (what, written) {
        return Some([shake_all(world, amount, duration) as f32, 0.0, 0.0, 0.0]);
    }
    if !world.is_alive(entity) {
        return None;
    }
    let number = |n: f32| [n, 0.0, 0.0, 0.0];
    let toggle = |on: bool| number(f32::from(u8::from(on)));
    let finite =
        |n: f32, low: f32, high: f32, otherwise: f32| if n.is_finite() { n.clamp(low, high) } else { otherwise };
    match (what, written) {
        (HAS, None) => return Some(toggle(world.has::<CameraRig>(entity))),
        (ADD, Some(_)) => {
            if !world.has::<CameraRig>(entity) {
                world.insert(entity, CameraRig::default());
            }
            return Some([0.0; 4]);
        }
        (REMOVE, Some(_)) => {
            world.remove::<RigMotion>(entity);
            return world.remove::<CameraRig>(entity).map(|_| [0.0; 4]);
        }
        (SHAKE, Some([amount, duration, ..])) => return shake(world, entity, amount, duration).then_some([0.0; 4]),
        (SNAP, Some(_)) if world.has::<CameraRig>(entity) => {
            snap(world, entity);
            return Some([0.0; 4]);
        }
        (SIZE_NOW, None) if world.has::<CameraRig>(entity) => {
            return Some(number(size_of(world, entity).unwrap_or(0.0)));
        }
        (SHAKING, None) if world.has::<CameraRig>(entity) => return Some(number(shaking(world, entity))),
        (ADD_TARGET, Some(value)) => {
            let target = crate::cameras::value_obj(value).filter(|&target| target != entity && world.is_alive(target));
            let rig = world.get_mut::<CameraRig>(entity)?;
            if let Some(target) = target
                && !rig.targets.contains(&target)
            {
                rig.targets.push(target);
            }
            return Some([0.0; 4]);
        }
        _ => {}
    }
    let rig = world.get_mut::<CameraRig>(entity)?;
    match (what, written) {
        (SIDE_VIEW, None) => Some(toggle(rig.side_view)),
        (MARGIN, None) => Some([rig.margin[0], rig.margin[1], 0.0, 0.0]),
        (SIZES, None) => Some([rig.min_size, rig.max_size, 0.0, 0.0]),
        (DEAD_ZONE, None) => Some([rig.dead_zone[0], rig.dead_zone[1], 0.0, 0.0]),
        (DAMPING, None) => Some([rig.follow_damping, rig.zoom_damping, 0.0, 0.0]),
        (SHAKE_FREQUENCY, None) => Some(number(rig.shake_frequency)),
        (SHAKE_TURN, None) => Some(number(rig.shake_turn)),
        (SHAKE_ON_IMPACTS, None) => Some(toggle(rig.shake_on_impacts)),
        (IMPACT_SPEED, None) => Some(number(rig.impact_speed)),
        (TARGET_COUNT, None) => Some(number(rig.targets.len() as f32)),
        (at, None) if (TARGET..TARGET + MOST_TARGETS).contains(&at) => {
            rig.targets.get((at - TARGET) as usize).map(|&target| crate::cameras::obj_value(Some(target)))
        }
        (SIDE_VIEW, Some([on, ..])) => {
            rig.side_view = on != 0.0;
            Some([0.0; 4])
        }
        (MARGIN, Some([x, y, ..])) => {
            rig.margin = [finite(x, 0.0, 1000.0, 2.0), finite(y, 0.0, 1000.0, 1.5)];
            Some([0.0; 4])
        }
        (SIZES, Some([low, high, ..])) => {
            rig.min_size = finite(low, 0.01, 100_000.0, 4.0);
            rig.max_size = finite(high, rig.min_size, 100_000.0, rig.min_size.max(30.0));
            Some([0.0; 4])
        }
        (DEAD_ZONE, Some([x, y, ..])) => {
            rig.dead_zone = [finite(x, 0.0, 1000.0, 0.5), finite(y, 0.0, 1000.0, 0.5)];
            Some([0.0; 4])
        }
        (DAMPING, Some([follow, zoom, ..])) => {
            rig.follow_damping = finite(follow, 0.0, 60.0, 0.3);
            rig.zoom_damping = finite(zoom, 0.0, 60.0, 0.6);
            Some([0.0; 4])
        }
        (SHAKE_FREQUENCY, Some([hz, ..])) => {
            rig.shake_frequency = finite(hz, 0.0, 200.0, 12.0);
            Some([0.0; 4])
        }
        (SHAKE_TURN, Some([degrees, ..])) => {
            rig.shake_turn = finite(degrees, 0.0, 90.0, 3.0);
            Some([0.0; 4])
        }
        (SHAKE_ON_IMPACTS, Some([on, ..])) => {
            rig.shake_on_impacts = on != 0.0;
            Some([0.0; 4])
        }
        (IMPACT_SPEED, Some([speed, ..])) => {
            rig.impact_speed = finite(speed, 0.0, 1000.0, 8.0);
            Some([0.0; 4])
        }
        (REMOVE_TARGET, Some(value)) => {
            let target = crate::cameras::value_obj(value);
            rig.targets.retain(|&t| Some(t) != target);
            Some([0.0; 4])
        }
        (CLEAR_TARGETS, Some(_)) => {
            rig.targets.clear();
            Some([0.0; 4])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world_with_rig(rig: CameraRig, targets: &[Vec3]) -> (World, Entity, Vec<Entity>) {
        let mut world = World::new();
        let targets: Vec<Entity> = targets.iter().map(|&at| world.spawn((Transform::from_position(at),))).collect();
        let camera = Camera { fov_y_degrees: 60.0, ..Camera::default() };
        let entity = world.spawn((camera, Transform::default(), CameraRig { targets: targets.clone(), ..rig }));
        world.insert_resource(ViewAspect(1.0));
        (world, entity, targets)
    }

    fn pose(world: &World, entity: Entity) -> Transform {
        *world.get::<Transform>(entity).expect("a transform")
    }

    fn side() -> CameraRig {
        CameraRig { side_view: true, margin: [0.0, 0.0], dead_zone: [0.0, 0.0], ..CameraRig::default() }
    }

    #[test]
    fn a_side_view_frames_its_targets_square_on() {
        let (mut world, rig, _) = world_with_rig(side(), &[Vec3::new(-6.0, 0.0, 0.0), Vec3::new(6.0, 2.0, 0.0)]);
        update(&mut world, 1.0 / 60.0);
        let at = pose(&world, rig);
        assert_eq!(at.rotation, Quat::IDENTITY);
        // Half of 12 m across on a square picture, as far back as 60° sees 6 m up from the middle.
        assert_eq!(size_of(&world, rig), Some(6.0));
        assert!((at.position - Vec3::new(0.0, 1.0, -6.0 / 30f32.to_radians().tan())).length() < 1e-3, "{at:?}");
    }

    #[test]
    fn it_pulls_back_as_targets_spread_and_comes_in_as_they_gather() {
        let rig = CameraRig { follow_damping: 0.0, zoom_damping: 0.0, ..side() };
        let (mut world, entity, targets) = world_with_rig(rig, &[Vec3::new(-2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)]);
        update(&mut world, 1.0 / 60.0);
        // Closer than the nearest zoom: held at it.
        assert_eq!(size_of(&world, entity), Some(4.0));
        world.get_mut::<Transform>(targets[1]).unwrap().position.x = 20.0;
        update(&mut world, 1.0 / 60.0);
        assert_eq!(size_of(&world, entity), Some(11.0));
        world.get_mut::<Transform>(targets[1]).unwrap().position.x = 200.0;
        update(&mut world, 1.0 / 60.0);
        assert_eq!(size_of(&world, entity), Some(30.0), "held at the farthest zoom");
        world.get_mut::<Transform>(targets[1]).unwrap().position.x = -1.0;
        update(&mut world, 1.0 / 60.0);
        assert_eq!(size_of(&world, entity), Some(4.0));
    }

    #[test]
    fn zooming_eases_in_over_its_damping() {
        let rig = CameraRig { zoom_damping: 1.0, ..side() };
        let (mut world, entity, targets) = world_with_rig(rig, &[Vec3::ZERO, Vec3::new(8.0, 0.0, 0.0)]);
        update(&mut world, 1.0 / 60.0);
        assert_eq!(size_of(&world, entity), Some(4.0));
        world.get_mut::<Transform>(targets[1]).unwrap().position.x = 28.0;
        update(&mut world, 0.1);
        let size = size_of(&world, entity).unwrap();
        assert!(size > 4.5 && size < 10.0, "partway: {size}");
        for _ in 0..30 {
            update(&mut world, 0.1);
        }
        assert!((size_of(&world, entity).unwrap() - 14.0).abs() < 0.01);
    }

    #[test]
    fn inside_the_dead_zone_the_camera_stays() {
        let rig = CameraRig { dead_zone: [1.0, 1.0], follow_damping: 0.0, ..side() };
        let (mut world, entity, targets) = world_with_rig(rig, &[Vec3::ZERO]);
        update(&mut world, 1.0 / 60.0);
        let start = pose(&world, entity).position;
        world.get_mut::<Transform>(targets[0]).unwrap().position.x = 0.8;
        update(&mut world, 1.0 / 60.0);
        assert_eq!(pose(&world, entity).position, start);
        world.get_mut::<Transform>(targets[0]).unwrap().position.x = 3.0;
        update(&mut world, 1.0 / 60.0);
        assert!((pose(&world, entity).position.x - 2.0).abs() < 1e-4, "to the zone's edge");
    }

    #[test]
    fn a_turned_camera_keeps_its_turn_and_frames_along_it() {
        let turn = Quat::from_rotation_x(30f32.to_radians());
        let rig = CameraRig { margin: [0.0, 0.0], dead_zone: [0.0, 0.0], ..CameraRig::default() };
        let (mut world, entity, _) = world_with_rig(rig, &[Vec3::new(-5.0, 0.0, 10.0), Vec3::new(5.0, 0.0, 10.0)]);
        world.get_mut::<Transform>(entity).unwrap().rotation = turn;
        update(&mut world, 1.0 / 60.0);
        let at = pose(&world, entity);
        assert!(at.rotation.dot(turn).abs() > 0.9999);
        // The targets' middle is straight ahead of it.
        let ahead = (Vec3::new(0.0, 0.0, 10.0) - at.position).normalize();
        assert!(ahead.dot(turn * Vec3::Z) > 0.9999, "{ahead}");
    }

    #[test]
    fn an_orthographic_camera_zooms_by_its_size() {
        let (mut world, entity, _) = world_with_rig(side(), &[Vec3::new(-9.0, 0.0, 0.0), Vec3::new(9.0, 0.0, 0.0)]);
        world.get_mut::<Camera>(entity).unwrap().projection = Projection::Orthographic;
        update(&mut world, 1.0 / 60.0);
        assert_eq!(world.get::<Camera>(entity).unwrap().size, 9.0);
    }

    #[test]
    fn a_shake_jolts_and_fades_out_and_leaves_it_where_it_was() {
        let (mut world, entity, _) = world_with_rig(side(), &[Vec3::ZERO]);
        update(&mut world, 1.0 / 60.0);
        let still = pose(&world, entity);
        assert!(shake(&mut world, entity, 0.5, 1.0));
        let mut furthest = 0.0f32;
        for _ in 0..30 {
            update(&mut world, 1.0 / 60.0);
            furthest = furthest.max(pose(&world, entity).position.distance(still.position));
        }
        assert!(furthest > 0.05 && furthest < 1.0, "jolted {furthest}");
        assert!(shaking(&world, entity) < 0.5 * 0.3, "fading: {}", shaking(&world, entity));
        for _ in 0..40 {
            update(&mut world, 1.0 / 60.0);
        }
        assert_eq!(shaking(&world, entity), 0.0);
        let after = pose(&world, entity);
        assert!(after.position.distance(still.position) < 1e-4 && after.rotation.dot(still.rotation).abs() > 0.99999);
    }

    #[test]
    fn a_rig_with_no_targets_still_shakes_where_it_stands() {
        let mut world = World::new();
        let place = Vec3::new(3.0, 4.0, 5.0);
        let entity = world.spawn((Camera::default(), Transform::from_position(place), CameraRig::default()));
        update(&mut world, 1.0 / 60.0);
        assert_eq!(pose(&world, entity).position, place);
        assert_eq!(shake_all(&mut world, 1.0, 0.5), 1);
        update(&mut world, 1.0 / 60.0);
        assert!(pose(&world, entity).position != place);
        for _ in 0..60 {
            update(&mut world, 1.0 / 60.0);
        }
        assert!(pose(&world, entity).position.distance(place) < 1e-4);
    }

    #[test]
    fn a_target_stopping_hard_shakes_it_when_asked() {
        let rig = CameraRig { shake_on_impacts: true, impact_speed: 5.0, ..side() };
        let (mut world, entity, targets) = world_with_rig(rig, &[Vec3::new(0.0, 10.0, 0.0)]);
        let step = 1.0 / 60.0;
        // Falling at 12 m/s, then stopped dead.
        for frame in 0..10 {
            world.get_mut::<Transform>(targets[0]).unwrap().position.y = 10.0 - 12.0 * step * frame as f32;
            update(&mut world, step);
            assert_eq!(shaking(&world, entity), 0.0);
        }
        update(&mut world, step);
        assert!(shaking(&world, entity) > 0.1, "{}", shaking(&world, entity));
        // Walking off at a run does not.
        let calm = CameraRig { shake_on_impacts: true, impact_speed: 5.0, ..side() };
        let (mut world, entity, targets) = world_with_rig(calm, &[Vec3::ZERO]);
        for frame in 0..10 {
            world.get_mut::<Transform>(targets[0]).unwrap().position.x = 3.0 * step * frame as f32;
            update(&mut world, step);
        }
        update(&mut world, step);
        assert_eq!(shaking(&world, entity), 0.0);
    }

    #[test]
    fn its_framing_is_what_it_would_frame_while_editing_and_what_it_frames_while_playing() {
        let rig = CameraRig { margin: [1.0, 1.0], ..side() };
        let (mut world, entity, targets) = world_with_rig(rig, &[Vec3::new(-6.0, 0.0, 2.0), Vec3::new(6.0, 2.0, 4.0)]);
        let framed = framing(&world, entity, 1.0).unwrap();
        assert_eq!(framed.targets_box, Some((Vec3::new(0.0, 1.0, 2.0), Vec2::new(7.0, 2.0))));
        assert_eq!(framed.view, (Vec3::new(0.0, 1.0, 2.0), Vec2::new(7.0, 7.0)), "as wide as it is high");
        assert_eq!(framed.targets.len(), 2);
        update(&mut world, 1.0 / 60.0);
        world.get_mut::<Transform>(targets[1]).unwrap().position.x = 20.0;
        update(&mut world, 1.0 / 60.0);
        let framed = framing(&world, entity, 1.0).unwrap();
        // Easing over its damping, it lags behind the targets.
        assert!(framed.view.0.x > 0.0 && framed.view.0.x < 7.0, "{framed:?}");
        assert_eq!(framed.targets_box.unwrap().0.x, 7.0);
        world.get_mut::<CameraRig>(entity).unwrap().targets.clear();
        world.remove::<RigMotion>(entity);
        assert_eq!(framing(&world, entity, 1.0), None, "nothing to frame");
    }

    #[test]
    fn script_values_read_and_write_the_rig() {
        let (mut world, entity, targets) = world_with_rig(CameraRig::default(), &[Vec3::ZERO, Vec3::X]);
        let other = world.spawn((Transform::default(),));
        assert_eq!(values(&mut world, entity, TARGET_COUNT, None), Some([2.0, 0.0, 0.0, 0.0]));
        values(&mut world, entity, ADD_TARGET, Some(crate::cameras::obj_value(Some(other))));
        values(&mut world, entity, ADD_TARGET, Some(crate::cameras::obj_value(Some(other))));
        values(&mut world, entity, REMOVE_TARGET, Some(crate::cameras::obj_value(Some(targets[0]))));
        assert_eq!(world.get::<CameraRig>(entity).unwrap().targets, [targets[1], other]);
        assert_eq!(values(&mut world, entity, TARGET + 1, None), Some(crate::cameras::obj_value(Some(other))));
        values(&mut world, entity, SIZES, Some([10.0, 5.0, 0.0, 0.0]));
        assert_eq!(values(&mut world, entity, SIZES, None), Some([10.0, 10.0, 0.0, 0.0]), "the farthest no nearer");
        values(&mut world, entity, DAMPING, Some([f32::NAN, 2.0, 0.0, 0.0]));
        assert_eq!(values(&mut world, entity, DAMPING, None), Some([0.3, 2.0, 0.0, 0.0]));
        assert!(values(&mut world, other, SIDE_VIEW, None).is_none());
    }

    #[test]
    fn a_file_keeps_its_targets_by_place() {
        let mut world = World::new();
        let (a, b) = (world.spawn((Transform::default(),)), world.spawn((Transform::default(),)));
        let rig = CameraRig { targets: vec![a, b], side_view: true, ..CameraRig::default() };
        let data = CameraRigData::of(&rig, &|e| (e == b).then(|| ObjPath::new(7)));
        let text = toml::to_string(&data).unwrap();
        let read: CameraRigData = toml::from_str(&text).unwrap();
        assert_eq!(read.targets, [FileRef::Id(7)]);
        let bound = read.bind(&|path| (*path == ObjPath::new(7)).then_some(b));
        assert_eq!(bound, CameraRig { targets: vec![b], ..rig });
        let empty: CameraRigData = toml::from_str("").unwrap();
        assert_eq!(empty, CameraRigData::default());
    }
}
