//! Debris flying where what was built in endless Voxel Volumes breaks.
//!
//! A blast, what crumbles as a collapse comes loose, pieces too small to
//! be worth a body of their own, a body crushing what it hit and a falling
//! piece chipped each throw a handful of small chunks, coloured as the
//! voxels they came from were. Each chunk is a small box body that bounces
//! and settles, then shrinks away once its time is up (the volume's
//! Debris Lasts).
//!
//! The chunks of a volume are kept in a pool as large as its Most Debris:
//! a chunk that has shrunk away waits, hidden and without a body, to be
//! thrown again, and once the pool is full the oldest chunk is taken from
//! where it lies and thrown anew. However large a collapse, no more bodies
//! are made than that. Throws wait in a queue, as many as [`EACH_STEP`]
//! thrown a step, and those that waited longer than [`STALE`] are let go,
//! so a house falling in at once never stalls a frame. A volume holding
//! its pieces to the play plane holds its debris there too.
//!
//! Debris is the moment's: a save keeps none of it, and on a networked
//! game it is thrown only where what was built broke.

use std::collections::{HashMap, HashSet, VecDeque};

use voxear_core::math::{IVec3, Quat, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_physics::Axes;
use voxear_render::{
    MaterialHandle, MeshData, MeshHandle, MeshRenderer, Renderer, VoxelDebris, VoxelPiece, VoxelVolume,
};
use voxear_scene::{Destroying, EditorOnly, Hidden, Name, Parent, Transform};

use crate::{
    Content, MaterialSource,
    physics::{Acoustic, Collider, PhysicsScene, Rigidbody},
};

/// The most chunks thrown in one step; the rest wait their turn.
pub const EACH_STEP: usize = 24;
/// How long a throw may wait its turn, in seconds, before it is let go.
pub const STALE: f32 = 0.3;
/// How large chunks are against their volume's voxels, least and most,
/// and in metres, least and most.
const SIZES: (f32, f32) = (1.5, 3.0);
const SMALLEST: f32 = 0.04;
const LARGEST: f32 = 0.4;
/// How heavy chunks are, in kilograms a cubic metre.
const DENSITY: f32 = 2000.0;
/// How long a chunk takes to shrink away at the end of its time, at most,
/// in seconds.
const SHRINK: f32 = 1.0;
/// The most throws waiting at once.
const MOST_WAITING: usize = 4096;

/// A chunk of debris: the volume whose pool holds it (none for one a script
/// threw with no endless volume about), its colour and size, how long it
/// has flown and how long it lasts, whether it is flying now, the Obj that
/// draws it, and the speed and spin it is still to be given.
#[derive(Clone, Debug, PartialEq)]
pub struct VoxelDebrisBit {
    pub volume: Option<Entity>,
    pub colour: [u8; 4],
    pub size: f32,
    pub age: f32,
    pub lasts: f32,
    pub live: bool,
    pub look: Entity,
    throw: Option<(Vec3, Vec3)>,
}

impl Component for VoxelDebrisBit {}

/// A chunk waiting its turn to be thrown: from which volume's pool, from
/// where, how fast, in what colour and how large, and how long it has
/// waited.
#[derive(Clone, Copy, Debug)]
struct Throw {
    volume: Option<Entity>,
    at: Vec3,
    velocity: Vec3,
    colour: [u8; 4],
    size: f32,
    waited: f32,
}

/// The throws waiting their turn, and a count mixed into each chunk's
/// numbers so no two fly alike.
#[derive(Default)]
struct Waiting {
    throws: VecDeque<Throw>,
    count: u32,
}

/// A number from 0 to 1 from `a`, `b` and the count, well mixed.
fn roll(waiting: &mut Waiting, a: u32) -> f32 {
    waiting.count = waiting.count.wrapping_add(1);
    (crate::item_drops::mix(a, waiting.count, 0x5EED) >> 8) as f32 / (1u32 << 24) as f32
}

/// How many chunks fly where `voxels` broke, as `debris` says: more for
/// more, but far fewer than one each.
pub fn how_many(voxels: usize, debris: &VoxelDebris) -> usize {
    if voxels == 0 || !debris.on || debris.amount <= 0.0 {
        return 0;
    }
    let made = (debris.amount * (voxels as f32).sqrt() * 0.8).round() as usize;
    made.clamp(1, debris.most as usize)
}

/// What a volume's debris is like, and its voxel's size, if it has any.
fn debris_of(world: &World, volume: Entity) -> Option<(VoxelDebris, f32, bool)> {
    let volume = world.get::<VoxelVolume>(volume)?;
    Some((volume.debris, volume.voxel_metres(), volume.felling.in_plane))
}

/// Queues the chunks thrown from `places` (each where it starts, in the
/// world, and its colour), going `velocity` give or take `spread`, for
/// `volume`'s pool, `voxel` metres to each of its voxels.
fn queue(
    world: &mut World,
    volume: Option<Entity>,
    voxel: f32,
    places: Vec<(Vec3, [u8; 4])>,
    velocity: impl Fn(Vec3) -> Vec3,
    spread: f32,
) {
    if places.is_empty() {
        return;
    }
    let mut waiting = world.remove_resource::<Waiting>().unwrap_or_default();
    for (at, colour) in places {
        let seed = at.to_array().iter().fold(0u32, |key, a| key.rotate_left(9) ^ a.to_bits());
        let mut r = || roll(&mut waiting, seed) * 2.0 - 1.0;
        let wobble = Vec3::new(r(), r().abs() * 0.5 + 0.5, r()) * spread;
        let size = (voxel * (SIZES.0 + (SIZES.1 - SIZES.0) * (r() * 0.5 + 0.5))).clamp(SMALLEST, LARGEST);
        waiting.throws.push_back(Throw { volume, at, velocity: velocity(at) + wobble, colour, size, waited: 0.0 });
    }
    while waiting.throws.len() > MOST_WAITING {
        waiting.throws.pop_front();
    }
    world.insert_resource(waiting);
}

/// Every `every`th of `n` things, `how_many` in all, spread evenly.
fn spread_evenly(n: usize, how_many: usize) -> impl Iterator<Item = usize> {
    let step = n as f32 / how_many.max(1) as f32;
    (0..how_many.min(n)).map(move |k| ((k as f32 + 0.5) * step) as usize)
}

/// Throws debris from `cells` of `volume`'s voxels (in voxels from its
/// corner, at `corner` in the world) as they were in `before`, flying away
/// from `from` at about `speed` metres a second: for a blast, a crush, or
/// what crumbled.
pub(crate) fn from_cells(
    world: &mut World,
    volume: Entity,
    before: &VoxelVolume,
    corner: Vec3,
    cells: &[IVec3],
    from: Vec3,
    speed: f32,
) {
    let Some((debris, voxel, _)) = debris_of(world, volume) else { return };
    let n = how_many(cells.len(), &debris);
    if n == 0 {
        return;
    }
    let picked: Vec<IVec3> = spread_evenly(cells.len(), n).map(|k| cells[k]).collect();
    let colours = voxear_render::voxel_built_colours(before, &picked);
    let places = picked.iter().zip(colours).map(|(c, colour)| (corner + (c.as_vec3() + 0.5) * voxel, colour)).collect();
    let away = move |at: Vec3| (at - from).normalize_or(Vec3::Y) * speed;
    queue(world, Some(volume), voxel, places, away, 1.0 + speed * 0.3);
}

/// Throws debris from those of `cells` of `volume` that are in the bricks
/// of `crumbs` (places in metres from its corner, each a brick's middle),
/// as it is now: what crumbled as it came loose, falling. Called before
/// the cells are dug out.
pub(crate) fn from_crumbs(world: &mut World, volume: Entity, corner: Vec3, cells: &[IVec3], crumbs: &[Vec3]) {
    if crumbs.is_empty() || cells.is_empty() {
        return;
    }
    let Some(now) = world.get::<VoxelVolume>(volume).cloned() else { return };
    let voxel = now.voxel_metres();
    let brick = voxear_render::VOXEL_BRICK;
    let bricks: HashSet<IVec3> = crumbs.iter().map(|p| (*p / (voxel * brick as f32)).floor().as_ivec3()).collect();
    // Looked over sparsely where a great deal came loose: a few hundred are enough to pick from.
    let every = (cells.len() / 4096).max(1);
    let crumbled: Vec<IVec3> =
        cells.iter().step_by(every).copied().filter(|c| bricks.contains(&c.div_euclid(IVec3::splat(brick)))).collect();
    from_cells(world, volume, &now, corner, &crumbled, corner, 0.0);
}

/// Throws debris from the voxels of `piece`, whose box's least corner is
/// at `corner` in the world turned by `rotation` about it, going at
/// `velocity`: a piece too small for a body, chipped, or past its volume's
/// Most Pieces, falling to bits.
pub(crate) fn from_piece(
    world: &mut World,
    volume: Entity,
    piece: &VoxelPiece,
    corner: Vec3,
    rotation: Quat,
    velocity: Vec3,
) {
    from_voxels(world, volume, piece, piece.voxels.clone(), corner, rotation, velocity);
}

/// As [`from_piece`], from `voxels` of `piece` alone.
pub(crate) fn from_voxels(
    world: &mut World,
    volume: Entity,
    piece: &VoxelPiece,
    voxels: Vec<([u16; 3], u8)>,
    corner: Vec3,
    rotation: Quat,
    velocity: Vec3,
) {
    let Some((debris, _, _)) = debris_of(world, volume) else { return };
    let n = how_many(voxels.len(), &debris);
    if n == 0 {
        return;
    }
    let places = spread_evenly(voxels.len(), n)
        .map(|k| {
            let (c, place) = voxels[k];
            let local = (Vec3::new(f32::from(c[0]), f32::from(c[1]), f32::from(c[2])) + 0.5) * piece.voxel;
            let colour = piece.palette.get(usize::from(place).wrapping_sub(1)).copied().unwrap_or([160, 150, 140, 255]);
            (corner + rotation * local, colour)
        })
        .collect();
    queue(world, Some(volume), piece.voxel, places, move |_| velocity, 1.5);
}

/// Throws `count` chunks from `at` in the world going `velocity`, give or
/// take a little, as a script asks: in `colour`, or the colour of what was
/// built at `at`, in the pool of the endless volume `at` is in (or the
/// first), and as large as its voxels make them. Thrown even where its
/// debris is off. How many it threw.
pub fn throw(world: &mut World, at: Vec3, velocity: Vec3, count: usize, colour: Option<[u8; 4]>) -> usize {
    let volumes = crate::voxel_collapse::volumes(world, None);
    let inside = volumes.iter().find(|(entity, corner)| {
        world.get::<VoxelVolume>(*entity).is_some_and(|v| {
            let local = at - *corner;
            local.cmpge(Vec3::ZERO).all() && local.cmplt(v.size).all()
        })
    });
    let found = inside.or(volumes.first()).copied();
    let found = found.and_then(|(entity, corner)| Some((entity, corner, world.get::<VoxelVolume>(entity)?.clone())));
    let (volume, voxel, count, colour) = match found {
        Some((entity, corner, v)) => {
            let colour = colour.unwrap_or_else(|| {
                let cell = ((at - corner) / v.voxel_metres()).floor().as_ivec3();
                voxear_render::voxel_built_colours(&v, &[cell])[0]
            });
            (Some(entity), v.voxel_metres(), count.min(v.debris.most as usize), colour)
        }
        None => {
            let most = VoxelDebris::default().most as usize;
            (None, 1.0 / 16.0, count.min(most), colour.unwrap_or([160, 150, 140, 255]))
        }
    };
    queue(world, volume, voxel, vec![(at, colour); count], move |_| velocity, 1.0 + velocity.length() * 0.2);
    count
}

/// How many chunks are flying or lying now, in every pool.
pub fn live(world: &World) -> usize {
    world.query_ref::<&VoxelDebrisBit>().into_iter().filter(|bit| bit.live).count()
}

/// How many chunks every pool holds, flying or waiting to be thrown again.
pub fn pooled(world: &World) -> usize {
    world.query_ref::<&VoxelDebrisBit>().into_iter().count()
}

/// How many throws wait their turn.
pub fn waiting(world: &World) -> usize {
    world.resource::<Waiting>().map_or(0, |waiting| waiting.throws.len())
}

/// Takes every chunk away, and every throw waiting.
pub fn clear(world: &mut World) {
    let all: Vec<(Entity, Entity)> =
        world.query_ref::<(Entity, &VoxelDebrisBit)>().into_iter().map(|(e, bit)| (e, bit.look)).collect();
    for (entity, look) in all {
        world.despawn(look);
        world.despawn(entity);
    }
    world.remove_resource::<Waiting>();
}

/// After each physics step: throws as many waiting chunks as a step may,
/// ages those flying, shrinks those near their end, and lets those whose
/// time is up wait, hidden, to be thrown again.
pub fn step(world: &mut World, dt: f32) {
    // Pools of volumes taken away go with them.
    let orphans: Vec<(Entity, Entity)> = world
        .query_ref::<(Entity, &VoxelDebrisBit)>()
        .into_iter()
        .filter(|(_, bit)| bit.volume.is_some_and(|v| !world.is_alive(v) || world.has::<Destroying>(v)))
        .map(|(e, bit)| (e, bit.look))
        .collect();
    for (entity, look) in orphans {
        world.despawn(look);
        world.despawn(entity);
    }
    throw_waiting(world, dt);
    age(world, dt);
    give_speeds(world);
}

/// Throws the waiting chunks whose turn it is.
fn throw_waiting(world: &mut World, dt: f32) {
    let Some(mut waiting) = world.remove_resource::<Waiting>() else { return };
    for throw in &mut waiting.throws {
        throw.waited += dt;
    }
    waiting.throws.retain(|throw| throw.waited <= STALE);
    let now: Vec<Throw> = (0..EACH_STEP.min(waiting.throws.len())).filter_map(|_| waiting.throws.pop_front()).collect();
    world.insert_resource(waiting);
    if now.is_empty() {
        return;
    }
    // Each pool's chunks: those waiting to be thrown again, and those flying, the oldest first.
    let mut pools: HashMap<Option<Entity>, (Vec<Entity>, Vec<(f32, Entity)>, usize)> = HashMap::new();
    for (entity, bit) in world.query_ref::<(Entity, &VoxelDebrisBit)>().into_iter() {
        let pool = pools.entry(bit.volume).or_default();
        pool.2 += 1;
        match bit.live {
            false => pool.0.push(entity),
            true => pool.1.push((bit.age / bit.lasts.max(0.01), entity)),
        }
    }
    // The oldest last, to be taken first.
    for pool in pools.values_mut() {
        pool.1.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    for throw in now {
        let (settings, in_plane) = match throw.volume.and_then(|v| debris_of(world, v)) {
            Some((debris, _, in_plane)) => (debris, in_plane),
            None if throw.volume.is_some() => continue,
            None => (VoxelDebris::default(), false),
        };
        let most = settings.most as usize;
        if most == 0 {
            continue;
        }
        let pool = pools.entry(throw.volume).or_default();
        // A chunk waiting, a new one while the pool has room, else the oldest flying.
        let entity = match pool.0.pop() {
            Some(entity) => entity,
            None if pool.2 < most => {
                pool.2 += 1;
                make(world, throw.volume)
            }
            None => match pool.1.pop() {
                Some((_, entity)) => entity,
                None => continue,
            },
        };
        let mixed = crate::item_drops::mix(throw.at.x.to_bits(), throw.at.y.to_bits(), throw.at.z.to_bits());
        let rolled = |shift: u32| f32::from((mixed >> shift) as u8) / 255.0;
        let lasts = settings.lasts * (0.75 + rolled(0) * 0.5);
        let mut velocity = throw.velocity;
        if in_plane {
            velocity.z = 0.0;
        }
        let spin = Vec3::new(rolled(8) - 0.5, rolled(16) - 0.5, rolled(24) - 0.5) * 16.0;
        set_off(world, entity, &throw, lasts, in_plane, (velocity, spin));
        pool.1.insert(0, (0.0, entity));
    }
}

/// A new chunk for `volume`'s pool, waiting to be thrown.
fn make(world: &mut World, volume: Option<Entity>) -> Entity {
    let entity = world.spawn((Transform::default(), Name("Debris".into()), EditorOnly, Hidden));
    let look = world.spawn((Transform::default(), Name("Debris look".into()), EditorOnly, Parent(entity)));
    let bit =
        VoxelDebrisBit { volume, colour: [0; 4], size: 0.0, age: 0.0, lasts: 0.0, live: false, look, throw: None };
    world.insert(entity, bit);
    entity
}

/// Sets chunk `entity` off as `throw` says, lasting `lasts` seconds, held
/// to the play plane where `in_plane`, its speed and spin given once its
/// body is made.
fn set_off(world: &mut World, entity: Entity, throw: &Throw, lasts: f32, in_plane: bool, speeds: (Vec3, Vec3)) {
    let size = throw.size;
    if let Some(transform) = world.get_mut::<Transform>(entity) {
        *transform = Transform::from_position(throw.at);
    }
    world.remove::<Hidden>(entity);
    world.insert(
        entity,
        Collider { size: [size; 3], friction: 0.7, bounciness: 0.2, acoustic: Acoustic::Gravel, ..Collider::default() },
    );
    let mut rigidbody =
        Rigidbody { mass: (DENSITY * size * size * size).max(0.05), angular_drag: 0.5, ..Rigidbody::default() };
    if in_plane {
        rigidbody.freeze_position = Axes::Z;
        rigidbody.freeze_rotation = Axes::new(true, true, false);
    }
    world.insert(entity, rigidbody);
    let look = match world.get_mut::<VoxelDebrisBit>(entity) {
        Some(bit) => {
            (bit.colour, bit.size, bit.age, bit.lasts, bit.live, bit.throw) =
                (throw.colour, size, 0.0, lasts, true, Some(speeds));
            bit.look
        }
        None => return,
    };
    if let Some(transform) = world.get_mut::<Transform>(look) {
        transform.scale = Vec3::splat(size);
    }
}

/// Ages every flying chunk: those near their end shrink, and those whose
/// time is up are hidden, their bodies taken away, to wait to be thrown
/// again.
fn age(world: &mut World, dt: f32) {
    let flying: Vec<(Entity, Entity, f32, f32, f32)> = world
        .query_ref::<(Entity, &VoxelDebrisBit)>()
        .into_iter()
        .filter(|(_, bit)| bit.live)
        .map(|(e, bit)| (e, bit.look, bit.age + dt, bit.lasts, bit.size))
        .collect();
    for (entity, look, age, lasts, size) in flying {
        if let Some(bit) = world.get_mut::<VoxelDebrisBit>(entity) {
            bit.age = age;
        }
        if age >= lasts {
            if let Some(bit) = world.get_mut::<VoxelDebrisBit>(entity) {
                (bit.live, bit.throw) = (false, None);
            }
            world.remove::<Rigidbody>(entity);
            world.remove::<Collider>(entity);
            world.insert(entity, Hidden);
            continue;
        }
        let shrink = SHRINK.min(lasts * 0.25);
        let left = ((lasts - age) / shrink.max(1.0e-3)).clamp(0.0, 1.0);
        if let Some(transform) = world.get_mut::<Transform>(look) {
            transform.scale = Vec3::splat(size * left);
        }
    }
}

/// Gives the chunks just thrown their speed and spin, their bodies made now.
fn give_speeds(world: &mut World) {
    let thrown: Vec<(Entity, (Vec3, Vec3))> = world
        .query_ref::<(Entity, &VoxelDebrisBit)>()
        .into_iter()
        .filter_map(|(e, bit)| Some((e, bit.throw?)))
        .collect();
    if thrown.is_empty() {
        return;
    }
    let Some(mut physics) = world.remove_resource::<PhysicsScene>() else { return };
    for (entity, (linear, angular)) in thrown {
        let Some(id) = physics.body_now(world, entity) else { continue };
        physics.teleported(world, entity, Quat::IDENTITY);
        physics.world_mut().set_active(id, true);
        physics.world_mut().set_velocity(id, linear, angular);
        if let Some(bit) = world.get_mut::<VoxelDebrisBit>(entity) {
            bit.throw = None;
        }
    }
    world.insert_resource(physics);
}

/// What chunks are drawn with: one cube, and a material for each colour.
#[derive(Default)]
struct DebrisLooks {
    cube: Option<MeshHandle>,
    materials: HashMap<[u8; 3], MaterialHandle>,
}

/// Gives every chunk the look of its colour: a cube.
pub fn give_looks(world: &mut World, content: &mut Content, renderer: &mut Renderer) {
    let wanted: Vec<(Entity, [u8; 3])> = world
        .query_ref::<&VoxelDebrisBit>()
        .into_iter()
        .filter(|bit| bit.live)
        .map(|bit| (bit.look, [bit.colour[0], bit.colour[1], bit.colour[2]].map(|c| c & 0xF8)))
        .collect();
    if wanted.is_empty() {
        return;
    }
    let mut looks = world.remove_resource::<DebrisLooks>().unwrap_or_default();
    if looks.cube.is_none() {
        looks.cube =
            renderer.add_mesh(&MeshData::cube()).map_err(|error| tracing::warn!("debris's cube: {error:#}")).ok();
    }
    for (look, colour) in wanted {
        let Some(cube) = looks.cube else { break };
        let material = match looks.materials.get(&colour) {
            Some(material) => Some(*material),
            None => {
                let color = colour.map(|c| (f32::from(c) + 4.0) / 255.0);
                let data = crate::MaterialData { color, roughness: 0.95, ..crate::scene_file::default_material() };
                let made = content.material(renderer, &MaterialSource::Inline(data)).ok();
                if let Some(material) = made {
                    looks.materials.insert(colour, material);
                }
                made
            }
        };
        let Some(material) = material else { continue };
        if world.get::<MeshRenderer>(look).is_none_or(|drawn| drawn.material != material) {
            world.insert(look, MeshRenderer::new(cube, material));
        }
    }
    world.insert_resource(looks);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_breaks_throw_more_but_never_past_the_pool() {
        let debris = VoxelDebris::default();
        assert_eq!(how_many(0, &debris), 0);
        assert_eq!(how_many(1, &debris), 1);
        assert!(how_many(400, &debris) > how_many(40, &debris));
        assert_eq!(how_many(10_000_000, &debris), debris.most as usize);
        assert_eq!(how_many(400, &VoxelDebris { on: false, ..debris }), 0);
        assert_eq!(how_many(400, &VoxelDebris { amount: 0.0, ..debris }), 0);
        let twice = how_many(400, &VoxelDebris { amount: 2.0, ..debris });
        assert_eq!(twice, how_many(400, &debris) * 2);
    }

    #[test]
    fn spread_evenly_picks_across_the_whole() {
        let picked: Vec<usize> = spread_evenly(100, 4).collect();
        assert_eq!(picked, vec![12, 37, 62, 87]);
        assert_eq!(spread_evenly(3, 10).count(), 3);
    }
}
