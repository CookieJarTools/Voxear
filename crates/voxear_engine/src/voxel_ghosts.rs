//! A Voxel Print's ghost: where it would go, drawn see-through before it is
//! printed, tinted green where it fits and red where it would land in
//! something solid. `Voxels.Ghost` and `Voxels.PrintFits` in scripts,
//! `voxels.ghost` in the editor.
//!
//! The renderer draws the world's [`PrintGhosts`] (`voxear_render`'s
//! `print_ghost`): each print's skin in its own colours, tinted, with what
//! is in front of it showing it faintly and an outline round it. Each frame
//! they are the ghosts scripts asked for that frame and those the editor
//! showed for some seconds. Nothing of a ghost is saved or sent over the
//! network.
//!
//! Whether a print fits is asked of every Voxel Volume it reaches, endless
//! and fixed-size, or of one alone: each of the volume's voxels within the
//! print's box whose middle falls in one of the print's solid voxels
//! ([`overlap`]). What was found is kept while the print, its place and the
//! volumes stay as they were.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use voxear_core::math::{BVec3, EulerRot, IVec3, Mat4, Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_render::{PrintGhost, PrintGhostLook, PrintGhosts, VoxelPrint, VoxelVolume};

use crate::content::Content;

pub use voxear_render::{GHOST_GREEN, GHOST_RED};

/// The most voxels of one volume an overlap looks at: a print larger than
/// this in a volume's voxels is looked at in layers a few voxels apart.
const MOST_LOOKED_AT: usize = 4 << 20;

/// How a print placed at `at` and turned `rotation` degrees about X, Y and
/// Z is turned.
pub fn turn(rotation: [f32; 3]) -> Quat {
    let [x, y, z] = rotation.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

/// The look `Voxels.Ghost` gives as numbers (see
/// `voxear_scripting::GHOST_LOOK_NUMBERS`), for a ghost that `fits` or not:
/// its tint, or green or red as it fits where it gives none, how much of
/// the tint it takes, how see-through it is, how much shows behind what is
/// in front of it, and its outline, in its own colour or its tint's.
pub fn look_from_numbers(n: &[f32; voxear_scripting::GHOST_LOOK_NUMBERS], fits: bool) -> PrintGhostLook {
    let tint = match n[3] > 0.0 {
        true => [n[0], n[1], n[2]],
        false => PrintGhostLook::placing(fits).tint,
    };
    let outline = match n[12] > 0.0 {
        true => [n[8], n[9], n[10], n[11]],
        false => [tint[0], tint[1], tint[2], 1.0],
    };
    PrintGhostLook { tint, tint_amount: n[4], opacity: n[5], behind: n[6], outline_width: n[7], outline }
}

/// Whether `print` placed at `at` in the world, turned `rotation`, lands in
/// nothing solid in the Voxel Volumes it reaches, or in `only`'s alone.
pub fn fits(world: &World, print: &VoxelPrint, at: Vec3, rotation: Quat, only: Option<Entity>) -> bool {
    overlap(world, print, at, rotation, only) == 0
}

/// How many solid voxels of the Voxel Volumes, or of `only` alone, `print`
/// would overlap, its model's origin at `at` and turned by `rotation`: each
/// voxel of each volume within its box whose middle falls in a solid voxel
/// of the print. An endless volume's ground, edits and trees' logs, as
/// collision finds them; a fixed-size volume's ground, stamps and edits,
/// without their grass, its ground solid down to its floor.
pub fn overlap(world: &World, print: &VoxelPrint, at: Vec3, rotation: Quat, only: Option<Entity>) -> usize {
    let (low, high) = print.placed_bounds(at, rotation);
    let to_print = (Mat4::from_rotation_translation(rotation, at)
        * Mat4::from_scale(Vec3::splat(1.0 / print.voxels_per_metre.max(1) as f32))
        * Mat4::from_translation(-print.origin))
    .inverse();
    let mut overlapped = 0;
    let volumes = world
        .query_ref::<(
            Entity,
            &VoxelVolume,
            &voxear_scene::Transform,
            Option<&voxear_scene::WorldTransform>,
            Option<&crate::physics::VoxelCollider>,
        )>()
        .without::<voxear_scene::Destroying>();
    for (entity, volume, local, placed, collider) in volumes.into_iter() {
        if only.is_some_and(|only| only != entity) {
            continue;
        }
        // Where the volume's corner is and how it is turned, in the world.
        let placing = volume_placing(local, placed);
        let solids = Solids::of(volume, collider);
        let Some(voxel) = solids.voxel() else { continue };
        let (mut from, mut to) = (IVec3::MAX, IVec3::MIN);
        let to_volume = placing.inverse();
        for corner in 0..8 {
            let at = Vec3::select(BVec3::new(corner & 1 != 0, corner & 2 != 0, corner & 4 != 0), high, low);
            let at = to_volume.transform_point3(at) / voxel;
            (from, to) = (from.min(at.floor().as_ivec3()), to.max(at.ceil().as_ivec3()));
        }
        let into_print = to_print * placing * Mat4::from_scale(Vec3::splat(voxel));
        let (from, to) = solids.within(from, to);
        let size = (to - from).max(IVec3::ZERO);
        let count = size.x as usize * size.y as usize * size.z as usize;
        if count == 0 {
            continue;
        }
        // A print far larger than the volume's voxels is looked at in layers a few voxels apart.
        let step = count.div_ceil(MOST_LOOKED_AT).max(1) as i32;
        let looked = IVec3::new(size.x, size.y, (size.z + step - 1) / step);
        let mut solid = vec![false; looked.x as usize * looked.y as usize * looked.z as usize];
        solids.fill(from, looked, step, &mut solid);
        let mut at = 0;
        for z in 0..looked.z {
            for y in 0..looked.y {
                for x in 0..looked.x {
                    let cell = from + IVec3::new(x, y, z * step);
                    let is_solid = solid[at];
                    at += 1;
                    if !is_solid {
                        continue;
                    }
                    let inside = into_print.transform_point3(cell.as_vec3() + 0.5).floor().as_ivec3();
                    if print.get(inside.to_array()) != 0 {
                        overlapped += step as usize;
                    }
                }
            }
        }
    }
    overlapped
}

/// Where a volume's solid voxels are found: its collider's, or as one would
/// be made; a fixed-size volume's with the volume, as its own ground is kept
/// as a skin a voxel or two thick.
enum Solids<'a> {
    Collider(&'a dyn crate::physics::VoxelSolids, Option<&'a VoxelVolume>),
    Endless(voxear_render::VoxelSolids),
    Fixed(&'a VoxelVolume, voxear_render::VoxelFixedSolids),
    None,
}

impl<'a> Solids<'a> {
    fn of(volume: &'a VoxelVolume, collider: Option<&'a crate::physics::VoxelCollider>) -> Self {
        let fixed = (!volume.endless).then_some(volume);
        if let Some(collider) = collider {
            return Self::Collider(collider.0.as_ref(), fixed);
        }
        match volume.endless {
            true => voxear_render::VoxelSolids::of(volume).map_or(Self::None, Self::Endless),
            false => {
                voxear_render::VoxelFixedSolids::of(volume).map_or(Self::None, |solids| Self::Fixed(volume, solids))
            }
        }
    }

    /// How large a voxel is, in metres.
    fn voxel(&self) -> Option<f32> {
        match self {
            Self::Collider(solids, _) => Some(solids.voxel()),
            Self::Endless(solids) => Some(solids.voxel()),
            Self::Fixed(volume, _) => Some(fixed_voxel(volume)),
            Self::None => None,
        }
    }

    /// The fixed-size volume they are of, if they are.
    fn fixed(&self) -> Option<&VoxelVolume> {
        match self {
            Self::Collider(_, fixed) => *fixed,
            Self::Fixed(volume, _) => Some(volume),
            _ => None,
        }
    }

    /// The voxels from `from` to before `to` that may be solid: a fixed-size
    /// volume's within its box, any other's above its floor.
    fn within(&self, from: IVec3, to: IVec3) -> (IVec3, IVec3) {
        match self.fixed() {
            Some(volume) => {
                let size = IVec3::from(volume.voxel_size().map(|s| s as i32));
                (from.max(IVec3::ZERO), to.min(size))
            }
            None => (from, to),
        }
    }

    /// Whether the box from `low`, `size` voxels a side, is solid: X first,
    /// then Y, then Z.
    fn fill_box(&self, low: [i32; 3], size: [i32; 3], out: &mut [bool]) {
        match self {
            Self::Collider(solids, _) => solids.fill(low, size, out),
            Self::Endless(solids) => solids.fill(low, size, out),
            Self::Fixed(_, solids) => solids.fill(low, size, out),
            Self::None => out.fill(false),
        }
    }

    /// Whether each voxel of the layers from `from`, `looked` voxels a side
    /// and `step` apart along Z, is solid: X first, then Y, then Z.
    fn fill(&self, from: IVec3, looked: IVec3, step: i32, solid: &mut [bool]) {
        let layer = looked.x as usize * looked.y as usize;
        if step == 1 {
            self.fill_box(from.to_array(), looked.to_array(), solid);
        } else {
            for z in 0..looked.z {
                let low = [from.x, from.y, from.z + z * step];
                let out = &mut solid[z as usize * layer..(z as usize + 1) * layer];
                self.fill_box(low, [looked.x, looked.y, 1], out);
            }
        }
        // A fixed-size volume's own ground is a skin over nothing where nothing changed it: under it is solid
        // where its top is still there. Under what was dug the volume fills it in itself.
        let Some(ground) = self.fixed().and_then(|volume| volume.ground.as_ref()) else { return };
        let voxel = self.voxel().unwrap_or(1.0);
        let tallest = self.fixed().map_or(0, |volume| volume.voxel_size()[1] as i32 - 1);
        for z in 0..looked.z {
            let cz = from.z + z * step;
            for x in 0..looked.x {
                let cx = from.x + x;
                let (mx, mz) = ((cx as f32 + 0.5) * voxel, (cz as f32 + 0.5) * voxel);
                let top = ((ground.height_at(mx, mz) / voxel).floor() as i32).min(tallest);
                if top <= from.y {
                    continue;
                }
                let mut kept = [false];
                self.fill_box([cx, top, cz], [1; 3], &mut kept);
                if !kept[0] {
                    continue;
                }
                for y in 0..looked.y.min(top - from.y) {
                    solid[z as usize * layer + y as usize * looked.x as usize + x as usize] = true;
                }
            }
        }
    }
}

/// Where a volume's corner is in the world and how it is turned.
fn volume_placing(local: &voxear_scene::Transform, placed: Option<&voxear_scene::WorldTransform>) -> Mat4 {
    let (_, rotation, at) =
        placed.map_or((Vec3::ONE, local.rotation, local.position), |placed| placed.0.to_scale_rotation_translation());
    Mat4::from_rotation_translation(rotation, at)
}

/// How large a fixed-size volume's voxels are, in metres.
fn fixed_voxel(volume: &VoxelVolume) -> f32 {
    1.0 / volume.voxels_per_metre.clamp(1, voxear_render::MOST_VOXELS_A_METRE) as f32
}

/// What tells whether the volumes' voxels changed: each one's Obj, where it
/// is, and its edits' mark and where its changes, stamps and collider's
/// voxels are kept.
fn volume_keys(world: &World) -> Vec<(Entity, u64)> {
    world
        .query_ref::<(
            Entity,
            &VoxelVolume,
            &voxear_scene::Transform,
            Option<&voxear_scene::WorldTransform>,
            Option<&crate::physics::VoxelCollider>,
        )>()
        .into_iter()
        .map(|(entity, volume, local, placed, collider)| {
            let placing = volume_placing(local, placed).to_cols_array();
            let collider = collider.map_or(0, |collider| Arc::as_ptr(&collider.0) as *const () as usize as u64);
            let changes = Arc::as_ptr(&volume.changes) as usize as u64;
            let stamps = volume.stamps.as_ptr() as usize as u64 ^ volume.stamps.len() as u64;
            let corner = placing.iter().fold(0u64, |key, c| key.rotate_left(21) ^ u64::from(c.to_bits()));
            let key = volume.edits.mark()
                ^ changes.rotate_left(17)
                ^ stamps.rotate_left(29)
                ^ collider.rotate_left(41)
                ^ corner.rotate_left(53);
            (entity, key)
        })
        .collect()
}

/// A print's place, as overlaps found are kept by.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Placing {
    print: u64,
    at: [u32; 3],
    rotation: [u32; 4],
    only: Option<Entity>,
}

impl Placing {
    fn of(print: &VoxelPrint, at: Vec3, rotation: Quat, only: Option<Entity>) -> Self {
        Self {
            print: print.id,
            at: at.to_array().map(f32::to_bits),
            rotation: rotation.to_array().map(f32::to_bits),
            only,
        }
    }
}

/// The overlaps found this frame and the last, by where the print was and
/// how the volumes were: those not asked again are let go.
#[derive(Default)]
struct Overlaps {
    volumes: Vec<(Entity, u64)>,
    now: HashMap<Placing, usize>,
    before: HashMap<Placing, usize>,
}

impl Overlaps {
    /// `overlap`, found again only where it was not asked this frame or the
    /// last with the volumes as they are.
    fn of(world: &mut World, print: &VoxelPrint, at: Vec3, rotation: Quat, only: Option<Entity>) -> usize {
        let mut overlaps = world.remove_resource::<Overlaps>().unwrap_or_default();
        let volumes = volume_keys(world);
        if volumes != overlaps.volumes {
            overlaps.now.clear();
            overlaps.before.clear();
            overlaps.volumes = volumes;
        }
        let placing = Placing::of(print, at, rotation, only);
        let found = match overlaps.now.get(&placing).or_else(|| overlaps.before.get(&placing)) {
            Some(found) => *found,
            None => overlap(world, print, at, rotation, only),
        };
        overlaps.now.insert(placing, found);
        world.insert_resource(overlaps);
        found
    }

    /// Lets go of what was not asked this frame.
    fn next_frame(world: &mut World) {
        if let Some(overlaps) = world.resource_mut::<Overlaps>() {
            overlaps.before = std::mem::take(&mut overlaps.now);
        }
    }
}

/// The ghosts shown for some seconds (`voxels.ghost`), with when each goes
/// and whether it has been drawn yet: each is drawn once at least.
#[derive(Default)]
struct TimedGhosts(Vec<(PrintGhost, Instant, bool)>);

/// The prints scripts' ghosts and questions name, read once each: none for
/// a name that is not a Voxel Print. Kept for the game's run.
#[derive(Default)]
pub struct GhostPrints {
    prints: HashMap<String, Option<Arc<VoxelPrint>>>,
    /// Names asked for before they were read, read at the frame's end.
    wanted: Vec<String>,
}

impl GhostPrints {
    /// The print `reference` names, read already; `None` for one not yet
    /// read, which is read at the frame's end, and `Some(None)` for one that
    /// is not a print.
    fn get(&mut self, reference: &str) -> Option<Option<Arc<VoxelPrint>>> {
        let found = self.prints.get(reference).cloned();
        if found.is_none() && !self.wanted.iter().any(|wanted| wanted == reference) {
            self.wanted.push(reference.to_string());
        }
        found
    }

    /// Reads the prints asked for.
    fn read(&mut self, content: &mut Content) {
        for reference in std::mem::take(&mut self.wanted) {
            let print = content.voxel_print(&reference).map(|(_, print)| print);
            self.prints.insert(reference, print);
        }
    }
}

/// Shows `print`'s ghost at `at`, turned `rotation`, for `seconds` from the
/// next frame drawn, green or red as it fits in the volumes or `only`'s,
/// or in `look`: how many solid voxels it overlaps.
pub fn show(
    world: &mut World,
    print: Arc<VoxelPrint>,
    (at, rotation): (Vec3, Quat),
    only: Option<Entity>,
    look: Option<PrintGhostLook>,
    seconds: f32,
) -> usize {
    let overlapped = Overlaps::of(world, &print, at, rotation, only);
    let look = look.unwrap_or_else(|| PrintGhostLook::placing(overlapped == 0));
    let until = Instant::now() + Duration::from_secs_f32(seconds.clamp(0.0, 3600.0));
    let ghost = PrintGhost { print, at, rotation, look };
    let mut timed = world.remove_resource::<TimedGhosts>().unwrap_or_default();
    timed.0.push((ghost.clone(), until, false));
    world.insert_resource(timed);
    // Seen in the next frame drawn, before the frame's own ghosts are gathered again.
    let mut ghosts = world.remove_resource::<PrintGhosts>().unwrap_or_default();
    ghosts.0.push(ghost);
    world.insert_resource(ghosts);
    overlapped
}

/// `Voxels.PrintFits`: 1 where `print` placed at `at`, turned `rotation`,
/// lands in nothing solid, 0 where it would, -1 where it is not read yet
/// (it is, by the frame's end) or is not a print.
pub(crate) fn fits_for_script(world: &mut World, print: &str, at: [f32; 3], rotation: [f32; 3]) -> i32 {
    let mut prints = world.remove_resource::<GhostPrints>().unwrap_or_default();
    let found = prints.get(print);
    world.insert_resource(prints);
    let Some(Some(print)) = found else { return -1 };
    let (only, _) = voxear_scripting::voxel_aim();
    i32::from(Overlaps::of(world, &print, Vec3::from(at), turn(rotation), only) == 0)
}

/// Gives the renderer the ghosts scripts asked for this frame
/// (`Voxels.Ghost`) and those shown for some seconds still showing, and
/// reads the prints they and their questions named.
pub(crate) fn ghosts_from_scripts(content: &mut Content, world: &mut World) {
    let asked = voxear_scripting::take_voxel_ghosts();
    let mut prints = world.remove_resource::<GhostPrints>().unwrap_or_default();
    for ghost in &asked {
        prints.get(&ghost.print);
    }
    prints.read(content);
    let mut shown = Vec::new();
    for ghost in asked {
        let Some(Some(print)) = prints.get(&ghost.print) else {
            tracing::error!(target: "script", "Voxels.Ghost: {} is not a Voxel Print in the project", ghost.print);
            continue;
        };
        let (at, rotation) = (Vec3::from(ghost.at), turn(ghost.rotation));
        let fits = Overlaps::of(world, &print, at, rotation, ghost.volume) == 0;
        let look =
            ghost.look.map_or_else(|| PrintGhostLook::placing(fits), |numbers| look_from_numbers(&numbers, fits));
        shown.push(PrintGhost { print, at, rotation, look });
    }
    world.insert_resource(prints);
    give(world, shown);
}

/// Gives the renderer `shown` and the ghosts shown for some seconds still
/// showing, and lets go of the overlaps not asked for this frame.
fn give(world: &mut World, mut shown: Vec<PrintGhost>) {
    if let Some(timed) = world.resource_mut::<TimedGhosts>() {
        let now = Instant::now();
        timed.0.retain(|(_, until, drawn)| !*drawn || *until > now);
        for (ghost, _, drawn) in &mut timed.0 {
            *drawn = true;
            shown.push(ghost.clone());
        }
    }
    Overlaps::next_frame(world);
    match world.resource_mut::<PrintGhosts>() {
        Some(ghosts) => ghosts.0 = shown,
        None if !shown.is_empty() => world.insert_resource(PrintGhosts(shown)),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_render::{VoxelGround, VoxelPrintSettings};

    fn cube(voxels: u32) -> Arc<VoxelPrint> {
        let palette = vec![[180, 120, 60, 255]];
        Arc::new(VoxelPrint::from_voxels([voxels; 3], 16, Vec3::ZERO, palette, VoxelPrintSettings::default(), |_| 1))
    }

    fn world_with(volume: VoxelVolume) -> World {
        let mut world = World::new();
        voxear_scene::register_obj_components(&mut world);
        let obj = world.spawn((voxear_scene::Transform::default(),));
        world.insert(obj, volume);
        world
    }

    fn world_volume(world: &World) -> &VoxelVolume {
        world.query_ref::<&VoxelVolume>().into_iter().next().expect("a volume")
    }

    #[test]
    fn a_print_in_an_endless_volume_s_ground_overlaps_it_and_one_on_it_does_not() {
        // An endless volume of its own flat ground, its top at 8 m.
        let ground = VoxelGround { height: 8.0, hills: 0.0, ..VoxelGround::default() };
        let volume = VoxelVolume {
            endless: true,
            size: Vec3::new(16.0, 16.0, 16.0),
            ground: Some(ground),
            ..VoxelVolume::default()
        };
        let world = world_with(volume);
        let top =
            voxear_render::voxel_raycast(world_volume(&world), Vec3::ZERO, Vec3::new(4.0, 15.0, 4.0), -Vec3::Y, 20.0)
                .expect("the ground")
                .point
                .y;
        let print = cube(16);
        let overlap = |at: Vec3, rotation| overlap(&world, &print, at, rotation, None);
        assert_eq!(overlap(Vec3::new(4.0, top, 4.0), Quat::IDENTITY), 0, "standing on the ground");
        assert_eq!(overlap(Vec3::new(4.0, top - 0.5, 4.0), Quat::IDENTITY), 16 * 16 * 8, "half of it in the ground");
        assert_eq!(overlap(Vec3::new(4.0, top, 4.0), Quat::from_rotation_y(0.7)), 0, "turned, still on it");
    }

    #[test]
    fn a_fixed_volume_s_voxels_are_found_too() {
        // A fixed-size box of ground 4 m a side, its ground 2 m deep.
        let ground = VoxelGround { height: 2.0, hills: 0.0, ..VoxelGround::default() };
        let volume = VoxelVolume { size: Vec3::splat(4.0), ground: Some(ground), ..VoxelVolume::default() };
        let world = world_with(volume);
        let print = cube(8);
        assert!(overlap(&world, &print, Vec3::new(1.0, 1.0, 1.0), Quat::IDENTITY, None) > 0, "inside its ground");
        assert!(fits(&world, &print, Vec3::new(1.0, 3.0, 1.0), Quat::IDENTITY, None), "in the air over it");
        assert!(fits(&world, &print, Vec3::new(10.0, 1.0, 1.0), Quat::IDENTITY, None), "beside it");
    }

    #[test]
    fn a_pit_dug_in_a_fixed_volume_s_ground_is_open_and_solid_under_its_floor() {
        let ground = VoxelGround { height: 2.0, hills: 0.0, ..VoxelGround::default() };
        let volume = VoxelVolume { size: Vec3::splat(4.0), ground: Some(ground), ..VoxelVolume::default() };
        let mut world = world_with(volume);
        // As a scene makes it, so it takes changes.
        let obj = world.query_ref::<(Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
        let source = crate::voxel_volumes::VoxelVolumeSource(Default::default());
        world.insert(obj, source);
        let (print, at) = (cube(8), Vec3::new(1.75, 1.0, 1.75));
        assert!(!fits(&world, &print, at, Quat::IDENTITY, None), "in its ground");
        let pit = crate::voxel_volumes::VoxelEditData {
            shape: crate::voxel_volumes::VoxelEditShape::Box,
            at: [2.0, 1.0, 2.0],
            size: [2.0, 1.5, 2.0],
            ..Default::default()
        };
        assert_eq!(crate::voxel_volumes::shape_edit(&mut world, &pit, None), 1);
        assert!(fits(&world, &print, at, Quat::IDENTITY, None), "in the pit dug");
        // As collision finds it: ground under the pit's floor and round it.
        assert!(!fits(&world, &print, Vec3::new(1.75, 0.4, 1.75), Quat::IDENTITY, None), "under the pit");
        assert!(!fits(&world, &print, Vec3::new(0.25, 0.4, 0.25), Quat::IDENTITY, None), "under ground not dug");
    }

    #[test]
    fn a_turned_volume_s_voxels_are_found_where_it_is_turned_to() {
        let ground = VoxelGround { height: 2.0, hills: 0.0, ..VoxelGround::default() };
        let volume = VoxelVolume { size: Vec3::splat(4.0), ground: Some(ground), ..VoxelVolume::default() };
        let mut world = World::new();
        voxear_scene::register_obj_components(&mut world);
        // Turned a quarter about the up axis: its X along the world's -Z.
        let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let mut placed = voxear_scene::Transform::default();
        placed.rotation = turned;
        let obj = world.spawn((placed,));
        world.insert(obj, volume);
        let print = cube(8);
        assert!(!fits(&world, &print, Vec3::new(1.0, 1.0, -2.0), Quat::IDENTITY, None), "in its ground");
        assert!(
            fits(&world, &print, Vec3::new(1.0, 1.0, 2.0), Quat::IDENTITY, None),
            "where it was before it was turned"
        );
    }

    #[test]
    fn a_ghost_shown_is_green_where_it_fits_red_where_not_and_goes_after_its_seconds() {
        let ground = VoxelGround { height: 2.0, hills: 0.0, ..VoxelGround::default() };
        let volume = VoxelVolume { size: Vec3::splat(4.0), ground: Some(ground), ..VoxelVolume::default() };
        let mut world = world_with(volume);
        let place = |y: f32| (Vec3::new(1.0, y, 1.0), Quat::IDENTITY);
        assert_eq!(show(&mut world, cube(8), place(3.0), None, None, 0.0), 0);
        assert!(show(&mut world, cube(8), place(1.0), None, None, 0.0) > 0);
        let tints =
            |world: &World| world.resource::<PrintGhosts>().unwrap().0.iter().map(|g| g.look.tint).collect::<Vec<_>>();
        assert_eq!(tints(&world), [GHOST_GREEN, GHOST_RED]);
        // The game's own look goes over the fit.
        let blue = PrintGhostLook::placing(true).in_colour([0.2, 0.4, 1.0]);
        show(&mut world, cube(8), place(1.0), None, Some(blue), 0.0);
        assert_eq!(tints(&world)[2], [0.2, 0.4, 1.0]);
        // Each is drawn once at least, then goes once its seconds are up.
        give(&mut world, Vec::new());
        assert_eq!(tints(&world).len(), 3);
        give(&mut world, Vec::new());
        assert!(tints(&world).is_empty());
    }

    #[test]
    fn numbers_from_a_script_give_a_look_and_leave_its_colour_to_the_fit_where_it_gives_none() {
        let mut numbers = [0.0; voxear_scripting::GHOST_LOOK_NUMBERS];
        numbers[4..8].copy_from_slice(&[0.5, 0.7, 0.2, 3.0]);
        let look = look_from_numbers(&numbers, false);
        assert_eq!((look.tint, look.outline), (GHOST_RED, [GHOST_RED[0], GHOST_RED[1], GHOST_RED[2], 1.0]));
        assert_eq!((look.tint_amount, look.opacity, look.behind, look.outline_width), (0.5, 0.7, 0.2, 3.0));
        numbers[..4].copy_from_slice(&[0.1, 0.2, 0.3, 1.0]);
        numbers[8..].copy_from_slice(&[1.0, 1.0, 1.0, 0.5, 1.0]);
        let look = look_from_numbers(&numbers, true);
        assert_eq!((look.tint, look.outline), ([0.1, 0.2, 0.3], [1.0, 1.0, 1.0, 0.5]));
    }
}
