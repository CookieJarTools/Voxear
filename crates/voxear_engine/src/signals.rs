//! Circuits in worlds of blocks, worked out as a game goes on (see
//! `voxear_terrain::blocks::signals`).
//!
//! Each frame, a world whose blocks include pressure plates, wires, delays
//! or gates has the circuits round what changed in it worked out again:
//! blocks set by a player, a script or a lever used, plates something
//! stepped on or off, and delays whose time is up. What a circuit changes
//! moves by its motion, as using it would.

use std::{collections::BTreeSet, sync::Arc};

use voxear_core::math::Vec3;
use voxear_ecs::{Entity, World};
use voxear_physics::scene::{CharacterController, Rigidbody};
use voxear_scene::{Destroying, Transform, WorldTransform};
use voxear_terrain::blocks::{
    BlockWorld,
    signals::{self, Signal},
    usable,
};

use crate::{Content, item_drops::ItemDrop};

/// How far under an Obj's origin it presses a plate, in metres: a body or
/// an item stands on its middle, a character on its feet.
const UNDER: f32 = 0.55;

/// Where each Obj that presses a plate is: characters, bodies and items.
fn standing(world: &World) -> Vec<Vec3> {
    let at = |entity: Entity| {
        let placed = world.get::<WorldTransform>(entity).map(|placed| placed.0.w_axis.truncate());
        placed.or_else(|| world.get::<Transform>(entity).map(|local| local.position))
    };
    let mut all: Vec<Vec3> = Vec::new();
    let characters = world.query_ref::<(Entity, &CharacterController)>().without::<Destroying>();
    all.extend(characters.into_iter().filter_map(|(entity, _)| at(entity)));
    let bodies = world.query_ref::<(Entity, &Rigidbody)>().without::<Destroying>();
    all.extend(bodies.into_iter().filter_map(|(entity, _)| at(entity)));
    let items = world.query_ref::<(Entity, &ItemDrop)>().without::<Destroying>();
    all.extend(items.into_iter().filter_map(|(entity, _)| at(entity)));
    all
}

/// The plates of the world on `entity` that something in `standing` is on.
fn pressed(world: &World, entity: Entity, standing: &[Vec3]) -> BTreeSet<[i32; 3]> {
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return BTreeSet::new() };
    let Some(local) = world.get::<Transform>(entity) else { return BTreeSet::new() };
    let corner = voxear_terrain::corner(local, world.get::<WorldTransform>(entity));
    let is_plate = |at: [i32; 3]| {
        let id = usize::from(blocks.blocks.get(at));
        blocks.faces.get(id).is_some_and(|kind| kind.signal == Signal::Plate)
    };
    let mut found = BTreeSet::new();
    for &point in standing {
        for down in [0.0, UNDER] {
            let (at, _) = blocks.block_at((point - corner - Vec3::new(0.0, down, 0.0)).to_array());
            if is_plate(at) {
                found.insert(at);
            }
        }
    }
    found
}

/// Works out each world's circuits again round what changed in it since
/// the last frame.
pub fn update(world: &mut World, content: &mut Content) {
    let worlds: Vec<Entity> = world
        .query_ref::<(Entity, &BlockWorld)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, blocks)| signals::any(&blocks.faces))
        .map(|(entity, _)| entity)
        .collect();
    if worlds.is_empty() {
        return;
    }
    let standing = standing(world);
    for entity in worlds {
        let now = pressed(world, entity, &standing);
        let Some(blocks) = world.get_mut::<BlockWorld>(entity) else { continue };
        let mut from = blocks.take_signalling();
        if *blocks.plates != now {
            from.extend(now.symmetric_difference(&blocks.plates).copied());
            blocks.plates = Arc::new(now.clone());
        }
        // Delays whose time is up change, and what they send on is worked out from them.
        let mut changes = Vec::new();
        for due in blocks.waited() {
            changes.extend(usable::set_moved(&blocks.blocks, &blocks.faces, due.at, due.on));
            from.push(due.at);
        }
        if from.is_empty() {
            continue;
        }
        let settled = signals::settle(&blocks.blocks, &blocks.faces, &blocks.links, &from, &now, &blocks.waiting);
        for (at, seconds, on) in settled.waits {
            blocks.wait(at, seconds, on);
        }
        changes.extend(settled.changes);
        if !changes.is_empty() {
            crate::blocks::change_states(world, content, entity, &changes);
        }
    }
}

/// Whether a signal reaches the block at `at`, in blocks from the corner
/// of the world of blocks on `entity`: a part of a circuit on, or a block
/// it opens with a signal into it.
pub fn powered(world: &World, entity: Entity, at: [i32; 3]) -> bool {
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return false };
    signals::powered(&blocks.blocks, &blocks.faces, &blocks.links, at, &blocks.plates)
}
