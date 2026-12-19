//! Which far mesh cells are out of date: a cell one of whose Objs has moved
//! off where the bake found it, is gone, switched off or hidden, or draws
//! another model, material or tint than it did. Such a cell draws its Objs
//! as themselves at any distance, as a cell with no far mesh does, until
//! the level is baked again; one whose Objs all come back as they were
//! draws its far mesh again.
//!
//! Each member is looked at once as watching starts, a few thousand a
//! frame. Then each frame only the Objs the world's change ticks say may
//! have changed are looked at: those in chunks whose Transform, World
//! Transform or Model Renderer was written, and those under an Obj that was
//! (so one switched off above them is seen). An Obj despawned outright
//! leaves no chunk to find it by, so a few hundred members a frame are also
//! asked whether they still live, all of them over a few frames.

use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use voxear_core::math::{Mat4, Vec3};
use voxear_ecs::{Entity, EntityMap, World};
use voxear_scene::{Destroying, Hidden, Inactive, Parent, Switch, Transform, WorldTransform};

use super::FarMeshes;
use crate::ModelRenderer;

/// How far an Obj may stand from where the bake found it, in metres, and
/// how much its axes may turn or stretch, before its cell is out of date.
const MOVED: f32 = 0.01;
const TURNED: f32 = 0.001;

/// How many members a frame are asked whether they still live.
const SWEEP: usize = 512;

/// How many members a frame are looked at as they are first watched.
const FIRST: usize = 2048;

/// A number that changes when what a Model Renderer draws does: its parts'
/// meshes, materials and places, its tints and its custom values.
pub fn model_print(model: &ModelRenderer) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for part in model.parts.iter() {
        (part.mesh.0, part.material.0, part.skin.is_some()).hash(&mut hasher);
        part.transform.to_cols_array().map(f32::to_bits).hash(&mut hasher);
    }
    model.gpu_tints().hash(&mut hasher);
    model.gpu_custom().map(f32::to_bits).hash(&mut hasher);
    hasher.finish()
}

/// Which of a world's far mesh cells are out of date, as the renderer last
/// looked: kept on its [`FarMeshes`], for the editor to show.
#[derive(Debug, Default)]
pub struct StaleCells {
    cells: Box<[AtomicBool]>,
    count: AtomicUsize,
    objs: AtomicUsize,
}

impl StaleCells {
    pub(super) fn new(cells: usize) -> Self {
        Self { cells: (0..cells).map(|_| AtomicBool::new(false)).collect(), ..Self::default() }
    }

    pub fn is_stale(&self, cell: usize) -> bool {
        self.cells.get(cell).is_some_and(|stale| stale.load(Ordering::Relaxed))
    }

    /// How many cells are out of date.
    pub fn cells(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }

    /// How many Objs put them out of date.
    pub fn objs(&self) -> usize {
        self.objs.load(Ordering::Relaxed)
    }
}

/// One Obj a far mesh cell stands for, as the watch keeps it.
struct Watched {
    entity: Entity,
    cell: u32,
    /// Where it stood and what it drew as the bake took it: what the cell
    /// says, or as first seen where it says nothing.
    placed: Option<Mat4>,
    print: Option<u64>,
    /// Whether it no longer stands as it did.
    off: bool,
}

/// Watches a world's far mesh cells' Objs for changes that put their cells
/// out of date.
#[derive(Default)]
pub struct StaleWatch {
    /// The world and far meshes it watches.
    key: Option<(u64, usize)>,
    since: Option<u32>,
    members: Vec<Watched>,
    index: EntityMap<u32>,
    /// The members under each Obj above any member.
    above: EntityMap<Vec<u32>>,
    /// How many of each cell's members are off.
    off: Vec<u32>,
    off_objs: usize,
    sweep: usize,
    /// The members up to which the first look has come.
    first: usize,
    looked: Vec<u32>,
}

impl StaleWatch {
    /// Looks at what may have changed in `world` since the last call, and
    /// notes on its far meshes which cells are out of date. Returns whether
    /// that changed: always, for a world or far meshes it was not watching.
    pub fn update(&mut self, world: &World) -> bool {
        let Some(far) = world.resource::<FarMeshes>() else { return self.key.take().is_some() };
        let key = (world.id(), Arc::as_ptr(&far.stale) as *const u8 as usize);
        let fresh = self.key != Some(key);
        if fresh {
            self.watch(world, far);
            self.key = Some(key);
        }
        let tick = world.change_tick();
        let since = self.since.filter(|&since| !fresh && since <= tick);
        self.since = Some(tick.saturating_sub(1));
        self.looked.clear();
        match since {
            None => self.first = 0,
            Some(since) => self.written(world, since),
        }
        // Every member is looked at once from the start, a few thousand a frame, so a large level costs no hitch.
        let end = (self.first + FIRST).min(self.members.len());
        self.looked.extend(self.first as u32..end as u32);
        self.first = end;
        self.looked.sort_unstable();
        self.looked.dedup();
        let offset = voxear_scene::WorldOrigin::of(world).0.as_vec3();
        let mut changed = fresh;
        let looked = std::mem::take(&mut self.looked);
        for &at in &looked {
            let member = &mut self.members[at as usize];
            let off = !stands(world, member, offset);
            if off == member.off {
                continue;
            }
            member.off = off;
            let cell = member.cell as usize;
            let was = self.off[cell] > 0;
            self.off[cell] = if off { self.off[cell] + 1 } else { self.off[cell] - 1 };
            changed |= was != (self.off[cell] > 0);
            self.off_objs = if off { self.off_objs + 1 } else { self.off_objs - 1 };
        }
        self.looked = looked;
        far.stale.objs.store(self.off_objs, Ordering::Relaxed);
        if changed {
            for (cell, flag) in self.off.iter().zip(far.stale.cells.iter()) {
                flag.store(*cell > 0, Ordering::Relaxed);
            }
            far.stale.count.store(self.off.iter().filter(|&&off| off > 0).count(), Ordering::Relaxed);
        }
        changed
    }

    /// How many members the last update looked at.
    pub fn looked(&self) -> usize {
        self.looked.len()
    }

    /// Whether cell `cell` was out of date at the last update.
    pub fn is_stale(&self, cell: usize) -> bool {
        self.off.get(cell).is_some_and(|&off| off > 0)
    }

    /// Starts watching `far`'s members afresh.
    fn watch(&mut self, world: &World, far: &FarMeshes) {
        (self.members.clear(), self.index.clear(), self.above.clear());
        self.off = vec![0; far.cells.len()];
        (self.off_objs, self.since, self.sweep, self.first) = (0, None, 0, 0);
        for (cell, members) in far.cells.iter().map(|cell| &cell.members).enumerate() {
            for member in members {
                self.index.insert(member.entity, self.members.len() as u32);
                self.members.push(Watched {
                    entity: member.entity,
                    cell: cell as u32,
                    placed: member.placed,
                    print: member.print,
                    off: false,
                });
            }
        }
        // Which Objs stand above the members, so one switched off or moved is seen to change them.
        for (at, member) in self.members.iter().enumerate() {
            let mut up = world.get::<Parent>(member.entity).map(|parent| parent.0);
            for _ in 0..64 {
                let Some(obj) = up else { break };
                self.above.entry(obj).or_default().push(at as u32);
                up = world.get::<Parent>(obj).map(|parent| parent.0);
            }
        }
        for cell in far.stale.cells.iter() {
            cell.store(false, Ordering::Relaxed);
        }
        far.stale.count.store(0, Ordering::Relaxed);
        far.stale.objs.store(0, Ordering::Relaxed);
    }

    /// The members the world says may have changed since `since`, and a few
    /// more to ask whether they still live, into `looked`.
    fn written(&mut self, world: &World, since: u32) {
        let (index, above, looked) = (&self.index, &self.above, &mut self.looked);
        let mut note = |entity: Entity| {
            if let Some(&at) = index.get(&entity) {
                looked.push(at);
            }
            if let Some(under) = above.get(&entity) {
                looked.extend_from_slice(under);
            }
        };
        // Taking or giving an Obj a component moves it to a chunk written whole, so this finds those too.
        world.query_ref::<Entity>().changed::<Transform>(since).into_iter().for_each(&mut note);
        world.query_ref::<Entity>().changed::<WorldTransform>(since).into_iter().for_each(&mut note);
        world.query_ref::<Entity>().changed::<ModelRenderer>(since).into_iter().for_each(&mut note);
        let count = self.members.len();
        for _ in 0..SWEEP.min(count) {
            self.sweep = (self.sweep + 1) % count;
            if !world.is_alive(self.members[self.sweep].entity) {
                self.looked.push(self.sweep as u32);
            }
        }
    }
}

/// Whether a member still stands as the bake found it: alive, on and shown,
/// where it was, drawing what it did.
fn stands(world: &World, member: &mut Watched, offset: Vec3) -> bool {
    let entity = member.entity;
    if !world.is_alive(entity) || world.has::<Destroying>(entity) {
        return false;
    }
    let Some(model) = world.get::<ModelRenderer>(entity) else { return false };
    if !voxear_scene::is_component_on(world, entity, Switch::Model) {
        return false;
    }
    let mut at = Some(entity);
    for _ in 0..64 {
        let Some(obj) = at else { break };
        if world.has::<Inactive>(obj) || world.has::<Hidden>(obj) {
            return false;
        }
        at = world.get::<Parent>(obj).map(|parent| parent.0);
    }
    let placed = match world.get::<WorldTransform>(entity) {
        Some(placed) => placed.0,
        None => world
            .get::<Transform>(entity)
            .map_or(Mat4::IDENTITY, |t| Mat4::from_scale_rotation_translation(t.scale, t.rotation, t.position)),
    };
    let placed = Mat4::from_translation(offset) * placed;
    let print = model_print(model);
    near(*member.placed.get_or_insert(placed), placed) && *member.print.get_or_insert(print) == print
}

/// Whether two places are the same but for rounding.
fn near(a: Mat4, b: Mat4) -> bool {
    let axes = [(a.x_axis, b.x_axis), (a.y_axis, b.y_axis), (a.z_axis, b.z_axis)];
    axes.iter().all(|(a, b)| (*a - *b).abs().max_element() <= TURNED)
        && (a.w_axis - b.w_axis).abs().max_element() <= MOVED
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::far_meshes::{FarCell, FarMember, FarMeshSettings};
    use crate::{MaterialHandle, MeshHandle, ModelPart};

    fn model() -> ModelRenderer {
        let part = ModelPart {
            mesh: MeshHandle(1),
            material: MaterialHandle(2),
            transform: Mat4::IDENTITY,
            node: 0,
            skin: None,
        };
        ModelRenderer::new(vec![part])
    }

    /// Two cells of `each` Objs, the first cell's in a row along x, under
    /// `parent`, the second's further on; and the watch's first look.
    fn level(each: usize) -> (World, Vec<Entity>, Entity, StaleWatch) {
        let mut world = World::new();
        let parent = world.spawn(Transform::IDENTITY);
        let mut objs = Vec::new();
        let mut cells = Vec::new();
        for cell in 0..2 {
            let mut members = Vec::new();
            for at in 0..each {
                let place = Transform::from_position(Vec3::new(at as f32, 0.0, cell as f32 * 200.0));
                let obj = match cell {
                    0 => world.spawn((model(), place, Parent(parent))),
                    _ => world.spawn((model(), place)),
                };
                let placed = Mat4::from_translation(place.position);
                members.push(FarMember { entity: obj, placed: Some(placed), print: Some(model_print(&model())) });
                objs.push(obj);
            }
            cells.push(FarCell { low: Vec3::ZERO, high: Vec3::ONE, origin: Vec3::ZERO, members, sections: Vec::new() });
        }
        world.insert_resource(FarMeshes::new(FarMeshSettings::default(), cells));
        let mut watch = StaleWatch::default();
        assert!(watch.update(&world), "a first look is a change");
        world.advance_tick();
        (world, objs, parent, watch)
    }

    fn stale(world: &World) -> (bool, bool, usize) {
        let far = world.resource::<FarMeshes>().unwrap();
        (far.stale.is_stale(0), far.stale.is_stale(1), far.stale.objs())
    }

    /// The watch's look at a frame, and the world's next tick.
    fn frame(world: &mut World, watch: &mut StaleWatch) -> bool {
        let changed = watch.update(world);
        world.advance_tick();
        changed
    }

    #[test]
    fn still_objs_leave_their_cells_in_date() {
        let (mut world, objs, _, mut watch) = level(4);
        assert_eq!(stale(&world), (false, false, 0));
        assert!(!frame(&mut world, &mut watch), "nothing changed");
        // What was written in the tick of the last look is looked at once more; then nothing is.
        assert!(!frame(&mut world, &mut watch));
        assert_eq!(watch.looked(), 0, "nothing was looked at");
        world.get_mut::<Transform>(objs[2]).unwrap().position.y += 0.001;
        assert!(!frame(&mut world, &mut watch));
        assert!(watch.looked() > 0 && watch.looked() <= 8, "only the written chunk's: {}", watch.looked());
    }

    #[test]
    fn a_moved_obj_puts_its_cell_out_of_date_till_it_is_back() {
        let (mut world, objs, _, mut watch) = level(4);
        world.get_mut::<Transform>(objs[1]).unwrap().position.y += 0.005;
        assert!(!frame(&mut world, &mut watch), "within rounding");
        world.get_mut::<Transform>(objs[1]).unwrap().position.y += 2.0;
        assert!(frame(&mut world, &mut watch));
        assert_eq!(stale(&world), (true, false, 1), "only its own cell");
        world.get_mut::<Transform>(objs[1]).unwrap().position.y = 0.0;
        assert!(frame(&mut world, &mut watch));
        assert_eq!(stale(&world), (false, false, 0), "back where it stood");
    }

    #[test]
    fn a_despawned_obj_is_found_without_a_chunk_to_find_it_by() {
        let (mut world, objs, _, mut watch) = level(4);
        world.despawn(objs[6]);
        assert!(frame(&mut world, &mut watch));
        assert_eq!(stale(&world), (false, true, 1));
    }

    #[test]
    fn an_obj_destroyed_switched_off_hidden_or_drawing_another_model_is_out_of_date() {
        let (mut world, objs, parent, mut watch) = level(4);
        world.insert(objs[0], Destroying);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (true, false, 1), "destroyed");
        world.remove::<Destroying>(objs[0]);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (false, false, 0));

        world.insert(parent, Inactive);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (true, false, 4), "every Obj under one switched off");
        world.remove::<Inactive>(parent);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (false, false, 0));

        voxear_scene::set_component_on(&mut world, objs[5], Switch::Model, false);
        world.insert(objs[6], Hidden);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (false, true, 2), "its Model Renderer off, and hidden");
        voxear_scene::set_component_on(&mut world, objs[5], Switch::Model, true);
        world.remove::<Hidden>(objs[6]);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (false, false, 0));

        world.get_mut::<ModelRenderer>(objs[7]).unwrap().tints[0] = [1.0, 0.0, 0.0];
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (false, true, 1), "tinted another colour");
        world.remove::<ModelRenderer>(objs[7]);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (false, true, 1), "its Model Renderer taken away");
    }

    #[test]
    fn a_moved_parent_carries_its_objs_out_of_date() {
        let (mut world, _, parent, mut watch) = level(3);
        voxear_scene::propagate_transforms(&mut world);
        world.advance_tick();
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (false, false, 0), "World Transforms as the Objs stood");
        world.get_mut::<Transform>(parent).unwrap().position.x = 5.0;
        voxear_scene::propagate_transforms(&mut world);
        frame(&mut world, &mut watch);
        assert_eq!(stale(&world), (true, false, 3));
    }

    #[test]
    fn a_play_copy_is_watched_apart() {
        let (world, objs, _, mut watch) = level(2);
        let mut copy = World::new();
        let far = world.resource::<FarMeshes>().unwrap();
        let mapped =
            far.mapped(|e| (e == objs[0]).then(|| copy.spawn((model(), Transform::from_position(Vec3::X * 9.0)))));
        copy.insert_resource(mapped);
        assert!(watch.update(&copy), "another world");
        let copied = copy.resource::<FarMeshes>().unwrap();
        assert_eq!(copied.cells[0].members.len(), 1);
        assert!(copied.stale.is_stale(0), "standing where its Obj did not");
        assert!(!far.stale.is_stale(0), "the edited world's are its own");
    }
}
