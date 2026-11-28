//! Floating rocks that can be touched: each rock an endless Voxel Volume
//! hangs (see `voxear_render::VoxelRocks`) gets a body while anything that
//! collides comes near it, so characters stand on it and ride it as it
//! drifts and turns, things thrown land on it and rays meet it.
//!
//! The renderer draws the rocks round the camera; this finds the same rocks
//! round each character, Rigidbody and camera, from the same hash of their
//! places, and gives each one near enough a kinematic body of boxes, made on
//! a thread from the rock's shape. Every physics step moves each body to
//! where the rock's drift has it at the game's time, the time the renderer
//! draws it at, so the body is where the rock is seen. A body nothing has
//! come near for a while is let go.

use std::{collections::HashMap, sync::Arc, thread::JoinHandle};

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_render::{VoxelRock, VoxelRocks, VoxelVolume};
use voxear_scene::{DimensionId, Transform};

use crate::physics::{Acoustic, CharacterController, Collider, ColliderBoxes, NeedsNoVoxels, Rigidbody};

/// How far past a rock's own size something brings it a body, in metres
/// along the ground: a walker running at it, or a stone thrown, gets there
/// after its body is made.
const NEAR: f32 = 24.0;
/// How long a body is kept after nothing is near it, in seconds.
const KEPT: f64 = 5.0;
/// The most boxes a rock's body is made of.
const MOST_BOXES: usize = 4096;
/// The most rocks' bodies being made on threads at once.
const MAKING: usize = 2;

/// A rock's body, made or being made, by its volume and its place in the
/// volume's grid.
enum Held {
    Making(VoxelRock, f64, JoinHandle<(Vec<(Vec3, Vec3)>, f32)>),
    /// Its Obj, the rock, how high the ground under it stands over the
    /// volume's floor, how large its volume is, and when something was last
    /// near it.
    Made {
        body: Entity,
        rock: VoxelRock,
        ground: f32,
        extent: Vec3,
        near: f64,
    },
}

/// Every rock's body, a world resource.
#[derive(Default)]
pub struct RockBodies {
    held: HashMap<(Entity, [i32; 2]), Held>,
    /// The settings each volume's rocks were made by: others make other rocks.
    made_by: HashMap<Entity, VoxelRocks>,
}

/// The Objs of the rocks' bodies made now, for tests and tools.
pub fn bodies(world: &World) -> Vec<Entity> {
    let Some(rocks) = world.resource::<RockBodies>() else { return Vec::new() };
    rocks.held.values().filter_map(|held| if let Held::Made { body, .. } = held { Some(*body) } else { None }).collect()
}

/// Whether any rock's body is still being made.
pub fn making(world: &World) -> bool {
    world.resource::<RockBodies>().is_some_and(|rocks| rocks.held.values().any(|held| matches!(held, Held::Making(..))))
}

/// Gives the rocks near what collides their bodies, lets go of those nothing
/// is near, and moves each to where its rock has drifted at the game's time
/// (`time`, seconds: the time the renderer draws the rocks at). Before each
/// physics step.
pub fn step(world: &mut World, time: f64) {
    let volumes: Vec<(Entity, Arc<VoxelVolume>, Vec3, DimensionId)> = world
        .query_ref::<(Entity, &VoxelVolume)>()
        .without::<voxear_scene::Destroying>()
        .into_iter()
        .filter(|(_, volume)| {
            volume.endless && volume.rocks.is_some_and(|rocks| rocks.most > 0 && rocks.how_often > 0.0)
        })
        .map(|(entity, volume)| {
            let corner = voxear_scene::world_matrix(world, entity).w_axis.truncate();
            (entity, Arc::new(volume.clone()), corner, voxear_scene::dimension_of(world, entity))
        })
        .collect();
    if volumes.is_empty() && world.resource::<RockBodies>().is_none_or(|rocks| rocks.held.is_empty()) {
        return;
    }
    let near = near_places(world);
    let mut rocks = world.remove_resource::<RockBodies>().unwrap_or_default();
    // Volumes gone, or whose rocks changed, let go of their rocks' bodies.
    let kept: Vec<Entity> = volumes.iter().map(|(entity, ..)| *entity).collect();
    let changed = |entity: &Entity, rocks: &RockBodies| {
        let now = volumes.iter().find(|(owner, ..)| owner == entity).and_then(|(_, volume, ..)| volume.rocks);
        !kept.contains(entity) || rocks.made_by.get(entity).copied() != now
    };
    let stale: Vec<(Entity, [i32; 2])> =
        rocks.held.keys().filter(|(owner, _)| changed(owner, &rocks)).copied().collect();
    for key in stale {
        if let Some(Held::Made { body, .. }) = rocks.held.remove(&key) {
            world.despawn(body);
        }
    }
    for (entity, volume, corner, dimension) in &volumes {
        let settings = volume.rocks.expect("only volumes with rocks");
        rocks.made_by.insert(*entity, settings);
        // The rocks something of this dimension is near.
        let mut wanted: Vec<VoxelRock> = Vec::new();
        for (at, _) in near.iter().filter(|(_, place)| place == dimension) {
            let local = *at - *corner;
            let reach = settings.size[1].max(settings.size[0]) * 0.8 + NEAR;
            for rock in voxear_render::rocks_near(&settings, [local.x, local.z], reach) {
                let away = ((rock.at[0] - local.x).powi(2) + (rock.at[1] - local.z).powi(2)).sqrt();
                if away <= rock.size * 0.8 + NEAR && !wanted.iter().any(|kept| kept.cell == rock.cell) {
                    wanted.push(rock);
                }
            }
        }
        for rock in &wanted {
            match rocks.held.get_mut(&(*entity, rock.cell)) {
                Some(Held::Made { near, .. }) | Some(Held::Making(_, near, _)) => *near = time,
                None => {}
            }
        }
        // Those not yet made are made on threads, a few at a time.
        let mut making = rocks.held.values().filter(|held| matches!(held, Held::Making(..))).count();
        for rock in &wanted {
            if making >= MAKING || rocks.held.contains_key(&(*entity, rock.cell)) {
                continue;
            }
            let (rock, from) = (*rock, volume.clone());
            let job = std::thread::Builder::new().name("Floating rock body".into()).spawn(move || {
                let boxes = voxear_render::rock_collision_boxes(&rock, MOST_BOXES);
                let ground =
                    voxear_render::voxel_ground_at(&from, rock.at[0], rock.at[1]).map_or(0.0, |(height, _)| height);
                (boxes, ground)
            });
            let Ok(job) = job else { continue };
            rocks.held.insert((*entity, rock.cell), Held::Making(rock, time, job));
            making += 1;
        }
        // Those made are given their bodies.
        let finished: Vec<(Entity, [i32; 2])> = rocks
            .held
            .iter()
            .filter(|(key, held)| key.0 == *entity && matches!(held, Held::Making(_, _, job) if job.is_finished()))
            .map(|(key, _)| *key)
            .collect();
        for key in finished {
            let Some(Held::Making(rock, near, job)) = rocks.held.remove(&key) else { continue };
            let Ok((boxes, ground)) = job.join() else { continue };
            let extent = voxear_render::rock_extent(&rock);
            let (at, turn) = voxear_render::rock_pose(&settings, &rock, extent, ground, time as f32);
            let body = spawn_body(world, &rock, boxes, (*corner + at, turn), *dimension);
            tracing::debug!("floating rock {:?} given a body at {} at {time}", rock.cell, *corner + at);
            rocks.held.insert(key, Held::Made { body, rock, ground, extent, near });
        }
        // Each body where its rock has drifted.
        for held in rocks.held.iter().filter(|(key, _)| key.0 == *entity).map(|(_, held)| held) {
            let Held::Made { body, rock, ground, extent, .. } = held else { continue };
            let (at, turn) = voxear_render::rock_pose(&settings, rock, *extent, *ground, time as f32);
            if let Some(transform) = world.get_mut::<Transform>(*body) {
                transform.position = *corner + at;
                transform.rotation = turn;
            }
        }
    }
    // Bodies nothing has been near for a while are let go.
    let old: Vec<(Entity, [i32; 2])> = rocks
        .held
        .iter()
        .filter(|(_, held)| matches!(held, Held::Made { near, .. } if time - *near > KEPT))
        .map(|(key, _)| *key)
        .collect();
    for key in old {
        if let Some(Held::Made { body, .. }) = rocks.held.remove(&key) {
            tracing::debug!("floating rock {:?} let go at {time}", key.1);
            world.despawn(body);
        }
    }
    rocks.made_by.retain(|entity, _| kept.contains(entity));
    world.insert_resource(rocks);
}

/// Where everything that collides or looks is, and its dimension: Character
/// Controllers, Rigidbodies that move, and cameras, for the rays cast from
/// them.
fn near_places(world: &World) -> Vec<(Vec3, DimensionId)> {
    let mut places = Vec::new();
    let mut add = |entity: Entity| {
        let at = voxear_scene::world_matrix(world, entity).w_axis.truncate();
        places.push((at, voxear_scene::dimension_of(world, entity)));
    };
    for (entity, _) in world.query_ref::<(Entity, &CharacterController)>().without::<voxear_scene::Destroying>() {
        add(entity);
    }
    for (entity, body) in world.query_ref::<(Entity, &Rigidbody)>().without::<voxear_scene::Destroying>() {
        if !body.kinematic && !world.has::<RockBody>(entity) {
            add(entity);
        }
    }
    for (entity, _) in world.query_ref::<(Entity, &voxear_render::Camera)>().without::<voxear_scene::Destroying>() {
        add(entity);
    }
    places
}

/// On a rock's body: the rock it is, by its place in its volume's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RockBody(pub [i32; 2]);

impl voxear_ecs::Component for RockBody {}

fn spawn_body(
    world: &mut World,
    rock: &VoxelRock,
    boxes: Vec<(Vec3, Vec3)>,
    (at, turn): (Vec3, Quat),
    dimension: DimensionId,
) -> Entity {
    let mut placed = Transform::from_position(at);
    placed.rotation = turn;
    let key = u64::from(rock.seed) << 32 | boxes.len() as u64;
    let body = world.spawn((
        placed,
        voxear_scene::Name("Floating rock".into()),
        voxear_scene::EditorOnly,
        RockBody(rock.cell),
    ));
    world.insert(body, Collider { friction: 0.9, acoustic: Acoustic::Rock, ..Collider::default() });
    world.insert(body, ColliderBoxes { key, boxes: boxes.into() });
    world.insert(body, Rigidbody { mass: 1.0e6, kinematic: true, ..Rigidbody::default() });
    // It hangs in the air: the ground round it need not be made solid for it.
    world.insert(body, NeedsNoVoxels);
    voxear_scene::set_dimension(world, body, dimension);
    body
}
