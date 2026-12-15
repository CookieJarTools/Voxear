//! Bodies hitting what was built in endless Voxel Volumes hard crush and
//! break it, with no help from the game's scripts.
//!
//! Each step, every dynamic Rigidbody's speed is compared with the step
//! before's: only one that suddenly lost much of its moving is looked at
//! further, so a body resting or rolling costs nothing. Where it lost that
//! against what was built, the built voxels its collider touched are the
//! patch it hit. A hit losing less than the volume's Crush From raises
//! dust there and nothing more. A harder one crushes the patch a layer at
//! a time, as deep as what it had over Crush From allows, but never
//! through: a dent shaped like what hit, a few centimetres to a hand deep
//! for a car at 50 km/h. Once only a thin skin is left, what the hit still
//! has pushes on the joins round the patch through the volume's strain
//! solve, which breaks the weakest, ragged, and throws what comes loose
//! the way the body was going; what is left over the breach then stands
//! or gives way under its own weight, as after a blast. A body that broke
//! through goes on as fast as what it had left, less what the pieces it
//! threw took.
//!
//! The server alone decides in a networked game, its changes reaching
//! players as other changes do, and they are kept in region files with
//! the rest. Scripts are told what each hit did ([`impacts`]).

use std::sync::Arc;

use voxear_core::math::Vec3;
use voxear_ecs::{Component, Entity, World};
use voxear_render::{VoxelImpactShape, VoxelImpacts, VoxelStrainMemory, VoxelStrike, VoxelVolume};
use voxear_scene::Transform;

use crate::{
    physics::{Collider, ColliderBoxes, ColliderMesh, ColliderShape, NeedsNoVoxels, PhysicsScene, Rigidbody},
    voxel_collapse::{Job, keep_strain, later_rounds, loosen, raise_dust},
    voxel_felling::{CutPieces, VoxelPieceBody},
};

/// How much slower a body must suddenly go, in metres a second, for it to
/// have hit something.
const LEAST_SLOWED: f32 = 1.5;
/// What share of a volume's Crush From a hit must lose to raise dust.
const DUST_FROM: f32 = 0.2;
/// How soon after one hit a body's next counts, in seconds.
const GAP: f32 = 0.3;
/// How far from a body's collider, in metres, past three quarters of a
/// voxel, what it touched may be.
const MARGIN: f32 = 0.05;
/// Over how far a hit's push is taken to act, in metres: the force on what
/// is left is what the hit has left over this.
const STOP: f32 = 0.2;
/// How long a body that broke through waits at most for the volume's
/// collision round it to be made without what it broke, in seconds.
const MOST_WAIT: f32 = 0.5;
/// How long what a hit did is kept for scripts to be told of it, in
/// seconds.
const KEPT_FOR: f32 = 1.0;
/// What share of the patch must have come loose for a body to have broken
/// through.
const THROUGH: f32 = 0.33;
/// How long a hit is watched once a body first slows hard, in seconds: it
/// is worked out from all it lost over that time, so a body whose nose
/// rides up a dent's lip and then stops against its back is one hit along
/// the way it was going.
const HITTING: f32 = 0.05;

/// What a body hitting what was built in an endless volume did: the
/// volume and the body, where it hit, in the world, and the way it was
/// going; how fast it went into it and how fast it went on, in metres a
/// second, and how many joules it lost; how many voxels it crushed and
/// how many came loose, in how many pieces; and whether it broke through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelImpact {
    pub volume: Entity,
    pub body: Entity,
    pub point: Vec3,
    pub way: Vec3,
    pub speed: f32,
    pub kept: f32,
    pub energy: f32,
    pub crushed: usize,
    pub loosened: usize,
    pub pieces: usize,
    pub through: bool,
}

/// The hits of the last second, the newest last, each with how long ago.
#[derive(Default)]
pub struct VoxelImpactsDone(Vec<(VoxelImpact, f32)>);

/// The hits of the last second, the newest last.
pub fn impacts(world: &World) -> Vec<VoxelImpact> {
    world.resource::<VoxelImpactsDone>().map_or_else(Vec::new, |done| done.0.iter().map(|(hit, _)| *hit).collect())
}

/// Takes the hits kept for scripts: each is given once.
pub fn take_impacts(world: &mut World) -> Vec<VoxelImpact> {
    world
        .resource_mut::<VoxelImpactsDone>()
        .map_or_else(Vec::new, |done| std::mem::take(&mut done.0).into_iter().map(|(hit, _)| hit).collect())
}

/// How fast a body went the step before, and how long since it last hit;
/// while it is hitting, how fast it went before, for how long, and its
/// shape where it first touched, before the hit turned it.
#[derive(Clone, Copy, Debug, Default)]
struct Watched {
    speed: Vec3,
    since: f32,
    hitting: Option<(Vec3, f32, VoxelImpactShape)>,
}

impl Component for Watched {}

/// A body that broke through: how fast to send it on once the volume it
/// broke has its collision made again without what came loose, and how
/// long it has waited.
#[derive(Clone, Copy, Debug)]
struct Carried {
    volume: Entity,
    velocity: Vec3,
    waited: f32,
}

impl Component for Carried {}

/// A body that suddenly lost much of its moving.
struct Slowed {
    body: Entity,
    was: Vec3,
    now: Vec3,
    mass: f32,
    breaks: f32,
    shape: VoxelImpactShape,
}

/// Looks for bodies that hit what was built hard this step, after the
/// physics step, and makes what they did.
pub fn step(world: &mut World, dt: f32) {
    if let Some(done) = world.resource_mut::<VoxelImpactsDone>() {
        done.0.retain_mut(|(_, age)| {
            *age += dt;
            *age < KEPT_FOR
        });
    }
    carry(world, dt);
    // A player's machine shows what the server's bodies did.
    if crate::voxel_sync::asks(world) {
        return;
    }
    let volumes: Vec<(Entity, Vec3, VoxelImpacts)> = crate::voxel_collapse::volumes(world, None)
        .into_iter()
        .filter_map(|(entity, corner)| {
            let volume = world.get::<VoxelVolume>(entity)?;
            let built = volume.anchor != voxear_render::VoxelAnchor::Everything;
            (volume.impacts.on && built).then_some((entity, corner, volume.impacts))
        })
        .collect();
    if volumes.is_empty() {
        return;
    }
    let least = volumes.iter().map(|(.., impacts)| impacts.crush_from * DUST_FROM).fold(f32::MAX, f32::min);
    let Some(physics) = world.remove_resource::<PhysicsScene>() else { return };
    let bodies: Vec<(Entity, Rigidbody)> = world
        .query_ref::<(Entity, &Rigidbody)>()
        .without::<VoxelPieceBody>()
        .without::<NeedsNoVoxels>()
        .without::<crate::voxel_debris::VoxelDebrisBit>()
        .into_iter()
        .filter(|(_, body)| !body.kinematic && body.breaks > 0.0)
        .map(|(entity, body)| (entity, *body))
        .collect();
    let mut slowed = Vec::new();
    for (entity, body) in bodies {
        let Some(id) = physics.body(entity) else { continue };
        let (now, _) = physics.world().velocity(id);
        let Some(watched) = world.get_mut::<Watched>(entity) else {
            world.insert(entity, Watched { speed: now, since: GAP, hitting: None });
            continue;
        };
        let was = watched.speed;
        watched.speed = now;
        watched.since += dt;
        // A hit being watched ends once it is over, or once the body has all but stopped.
        if let Some((before, long, shape)) = watched.hitting {
            let long = long + dt;
            if long < HITTING && now.length() > before.length() * 0.2 {
                watched.hitting = Some((before, long, shape));
                continue;
            }
            watched.hitting = None;
            slowed.push(Slowed { body: entity, was: before, now, mass: body.mass, breaks: body.breaks, shape });
            continue;
        }
        let lost = 0.5 * body.mass * (was.length_squared() - now.length_squared()) * body.breaks;
        if watched.since >= GAP && (was - now).length() >= LEAST_SLOWED && lost >= least {
            // Where physics has it now: its Obj may be drawn smoothed between steps.
            let Some(shape) = shape_of(world, entity, physics.world().transform(id)) else { continue };
            let Some(watched) = world.get_mut::<Watched>(entity) else { continue };
            watched.hitting = Some((was, 0.0, shape));
        }
    }
    world.insert_resource(physics);
    for hit in slowed {
        for &(volume, corner, impacts) in &volumes {
            if struck(world, &hit, volume, corner, impacts) {
                if let Some(watched) = world.get_mut::<Watched>(hit.body) {
                    watched.since = 0.0;
                }
                break;
            }
        }
    }
}

/// The shape of `entity`'s collider in the world, its body at `pose`, as a
/// box round a mesh or many boxes: none where it has none.
fn shape_of(world: &World, entity: Entity, pose: (Vec3, voxear_core::math::Quat)) -> Option<VoxelImpactShape> {
    let collider = world.get::<Collider>(entity)?;
    if collider.trigger {
        return None;
    }
    let scale = match world.get::<voxear_scene::WorldTransform>(entity) {
        Some(placed) => placed.0.to_scale_rotation_translation().0,
        None => world.get::<Transform>(entity)?.scale,
    };
    let (place, turn) = pose;
    let at = |local: Vec3| place + turn * (local * scale);
    let center = Vec3::from(collider.center);
    // Many boxes, or a mesh: a box round them.
    let bounds = if let Some(boxes) = world.get::<ColliderBoxes>(entity) {
        boxes.boxes.iter().fold(None, |sum: Option<(Vec3, Vec3)>, (middle, half)| {
            let (low, high) = (*middle - *half, *middle + *half);
            Some(sum.map_or((low, high), |(l, h)| (l.min(low), h.max(high))))
        })
    } else if collider.shape == ColliderShape::Mesh {
        let mesh = world.get::<ColliderMesh>(entity)?;
        mesh.points
            .iter()
            .fold(None, |sum: Option<(Vec3, Vec3)>, p| Some(sum.map_or((*p, *p), |(l, h)| (l.min(*p), h.max(*p)))))
    } else {
        None
    };
    if let Some((low, high)) = bounds {
        let half = (high - low) * 0.5 * scale.abs();
        return Some(VoxelImpactShape::Box { middle: at((low + high) * 0.5), half, turn });
    }
    let most = scale.abs().max_element();
    Some(match collider.shape {
        ColliderShape::Sphere => VoxelImpactShape::Ball { middle: at(center), radius: collider.radius * most },
        ColliderShape::Capsule => {
            let radius = collider.radius * scale.x.abs().max(scale.z.abs());
            let reach = (collider.height * 0.5 * scale.y.abs() - radius).max(0.0);
            let middle = at(center);
            let up = turn * Vec3::Y;
            VoxelImpactShape::Capsule { a: middle - up * reach, b: middle + up * reach, radius }
        }
        _ => VoxelImpactShape::Box { middle: at(center), half: Vec3::from(collider.size) * 0.5 * scale.abs(), turn },
    })
}

/// The shape moved by `by`.
fn moved(shape: VoxelImpactShape, by: Vec3) -> VoxelImpactShape {
    match shape {
        VoxelImpactShape::Box { middle, half, turn } => VoxelImpactShape::Box { middle: middle + by, half, turn },
        VoxelImpactShape::Ball { middle, radius } => VoxelImpactShape::Ball { middle: middle + by, radius },
        VoxelImpactShape::Capsule { a, b, radius } => VoxelImpactShape::Capsule { a: a + by, b: b + by, radius },
    }
}

/// Makes what `hit` did to `entity`'s volume, its corner at `corner`, if
/// it hit what was built there: whether it did.
fn struck(world: &mut World, hit: &Slowed, entity: Entity, corner: Vec3, impacts: VoxelImpacts) -> bool {
    let Some(before) = world.get::<VoxelVolume>(entity).cloned() else { return false };
    let voxel = before.voxel_metres();
    let way = (hit.was - hit.now).normalize_or_zero();
    if way == Vec3::ZERO {
        return false;
    }
    let local = moved(hit.shape, -corner);
    let patch =
        voxear_render::voxel_impact_patch(&before, &local, way, voxel * 0.75 + MARGIN, voxear_render::IMPACT_REACH);
    if patch.is_empty() {
        return false;
    }
    // Where it touched: the face of what it hit nearest it.
    let nearest = patch.iter().map(|c| c.as_vec3().dot(way)).fold(f32::MAX, f32::min);
    let face: Vec<_> = patch.iter().filter(|c| c.as_vec3().dot(way) < nearest + 1.5).collect();
    let middle = face.iter().fold(Vec3::ZERO, |sum, c| sum + c.as_vec3()) / face.len().max(1) as f32;
    let point = corner + (middle + 0.5) * voxel;
    // All it had going into what it hit: physics stopped it as if nothing gave, and what does not give is given back.
    let speed = hit.was.dot(way).max(0.0);
    let energy = 0.5 * hit.mass * speed * speed * hit.breaks;
    let mut done = VoxelImpact {
        volume: entity,
        body: hit.body,
        point,
        way,
        speed,
        kept: hit.now.dot(way).max(0.0),
        energy: energy / hit.breaks,
        crushed: 0,
        loosened: 0,
        pieces: 0,
        through: false,
    };
    // Too soft to crush: dust where it hit.
    if energy < impacts.crush_from {
        raise_dust(world, std::iter::once(point));
        keep(world, done);
        return true;
    }
    let over = energy - impacts.crush_from;
    let crush = voxear_render::voxel_crush(&before, &patch, way, over, impacts.strength);
    done.crushed = crush.crushed.len();
    // What it crushed sprays back out of the dent.
    crate::voxel_debris::from_cells(world, entity, &before, corner, &crush.crushed, point + way, 1.0 + speed * 0.25);
    let mut after = before.clone();
    after.changes = Arc::new(crush.changes.clone());
    if let Some(volume) = world.get_mut::<VoxelVolume>(entity) {
        volume.changes = after.changes.clone();
    }
    // What the hit has left once only the skin is left pushes on it, and breaks joins while that lasts.
    let left = over - crush.spent;
    let strike = (crush.through && left > 0.0).then(|| VoxelStrike {
        cells: crush.faces.clone(),
        force: way * (left / STOP / impacts.strength.max(0.01)),
        budget: left / impacts.strength.max(0.01),
    });
    let mut memory = VoxelStrainMemory::of(&after.changes);
    let (_, settled) =
        voxear_render::voxel_settle_struck(&before, &after, &crush.crushed, strike.as_ref(), &mut memory);
    keep_strain(world, entity, &memory);
    // What it broke loose flies on the way it was going; what gives way after under its own weight, in its rounds.
    // What it broke loose is the rounds up to the last that frees any of where it hit, however the strain solve
    // finished breaking it.
    let faces: std::collections::HashSet<voxear_core::math::IVec3> = crush.faces.iter().copied().collect();
    let mut rounds = settled.strain.loose;
    let last_hit = rounds.iter().rposition(|round| round.dig.iter().any(|c| faces.contains(c))).map_or(0, |k| k + 1);
    let later = rounds.split_off(settled.strain.struck.max(last_hit).min(rounds.len()));
    let mut job = Job {
        before,
        dug: crush.crushed.clone(),
        from: point - way * 4.0,
        throw: speed * 0.3,
        pieces: CutPieces::Fall,
        rest: None,
    };
    let mut gone: std::collections::HashSet<voxear_core::math::IVec3> = settled.loosened.dig.iter().copied().collect();
    for round in &rounds {
        gone.extend(round.dig.iter().copied());
    }
    // Through once enough of where it hit is open: the columns it punched, and of the rest as many as came loose.
    let freed = crush.faces.iter().filter(|c| gone.contains(c)).count().min(crush.columns - crush.punched);
    done.through = crush.columns > 0 && (crush.punched + freed) as f32 >= crush.columns as f32 * THROUGH;
    // Gone through, it goes on as fast as what it had left gives it and the pieces it throws ahead of it.
    let thrown: f32 = settled.loosened.pieces.iter().chain(rounds.iter().flat_map(|r| &r.pieces)).map(|p| p.mass).sum();
    let broke = settled.strain.spent.min(strike.as_ref().map_or(0.0, |strike| strike.budget));
    let spent = (crush.spent + broke * impacts.strength) / hit.breaks;
    let moving = 0.5 * hit.mass * speed * speed;
    if done.through {
        let on = (2.0 * (moving - spent).max(0.0) / (hit.mass + thrown)).sqrt().min(speed);
        done.kept = on;
        job.throw = on.max(speed * 0.3);
        let velocity = hit.was - way * speed + way * on;
        world.insert(hit.body, Carried { volume: entity, velocity, waited: 0.0 });
    }
    let loose = settled.loosened;
    done.loosened = loose.dig.len() + rounds.iter().map(|r| r.dig.len()).sum::<usize>();
    let mut made = loosen(world, entity, &loose.dig, loose.pieces, &loose.crumbs, &[], &job, true);
    for round in rounds {
        made.extend(loosen(world, entity, &round.dig, round.pieces, &round.crumbs, &round.hinges, &job, true));
    }
    done.pieces = made.iter().filter(|piece| piece.obj.is_some()).count();
    later_rounds(world, entity, later, &job);
    raise_dust(world, std::iter::once(point));
    keep(world, done);
    true
}

/// Keeps what a hit did for scripts.
fn keep(world: &mut World, done: VoxelImpact) {
    if world.resource::<VoxelImpactsDone>().is_none() {
        world.insert_resource(VoxelImpactsDone::default());
    }
    if let Some(kept) = world.resource_mut::<VoxelImpactsDone>() {
        kept.0.push((done, 0.0));
    }
}

/// Sends the bodies that broke through on, once the volume they broke has
/// its collision made again round them without what came loose.
fn carry(world: &mut World, dt: f32) {
    let carried: Vec<(Entity, Carried, Vec3)> = world
        .query_ref::<(Entity, &Carried, &Transform)>()
        .into_iter()
        .map(|(entity, carried, place)| (entity, *carried, place.position))
        .collect();
    if carried.is_empty() {
        return;
    }
    let Some(mut physics) = world.remove_resource::<PhysicsScene>() else { return };
    for (entity, mut carried, place) in carried {
        carried.waited += dt;
        let reach = Vec3::splat(4.0);
        let ready = physics.voxels_ready(carried.volume, place - reach, place + reach);
        let Some(id) = physics.body(entity) else {
            world.remove::<Carried>(entity);
            continue;
        };
        if !ready && carried.waited < MOST_WAIT {
            if let Some(kept) = world.get_mut::<Carried>(entity) {
                kept.waited = carried.waited;
            }
            continue;
        }
        let (_, turning) = physics.world().velocity(id);
        physics.world_mut().set_active(id, true);
        physics.world_mut().set_velocity(id, carried.velocity, turning);
        if let Some(watched) = world.get_mut::<Watched>(entity) {
            watched.speed = carried.velocity;
        }
        world.remove::<Carried>(entity);
    }
    world.insert_resource(physics);
}
