//! Trees that seed by themselves: a grown tree of a plant with saplings
//! lets one fall now and then near its crown, where it takes root if there
//! is room and light (see `saplings`), so a wood spreads and a felled one
//! grows back.
//!
//! Each second a few chunks of each world of blocks are picked at random.
//! A chunk holding the leaves of a plant that seeds stands for a tree, and
//! lets fall a sapling as often as its plant's **Seeds** says, scaled by
//! how many chunks the world has to the few looked at: so each tree seeds
//! about as often as its plant says, however large the world, for the cost
//! of a few chunks a second. A world growing [`MOST_GROWING`] saplings has
//! no more fall until some have grown.

use std::{collections::HashMap, sync::Arc};

use voxear_assets::AssetGuid;
use voxear_core::math::Vec3;
use voxear_ecs::{Entity, World};
use voxear_scene::{Transform, WorldTransform};
use voxear_terrain::blocks::{
    BlockWorld,
    chunk::{AIR, BlockId, CHUNK},
    plant::PlantDef,
    sapling::Saplings,
};

use crate::{Content, blocks::BlockWorldAsset};

/// How many chunks of a world are looked at each second.
const LOOKED_AT: usize = 4;

/// The most saplings growing in a world before its trees stop seeding.
pub const MOST_GROWING: usize = 48;

/// How far from the leaf it falls from a sapling lands, in blocks, least
/// and most, along the ground.
const FALLS: [f32; 2] = [2.0, 7.0];

/// What seeding keeps between ticks: of each block, by GUID, the plant whose
/// leaves it is and which seeds, and a count for its numbers.
#[derive(Default)]
pub struct Seeding {
    plants: HashMap<AssetGuid, Option<Arc<PlantDef>>>,
    turn: u32,
}

/// The plants that seed whose leaves are among the blocks of the world on
/// `entity`, by each leaf block's number.
fn seeding_leaves(
    world: &World,
    content: &mut Content,
    entity: Entity,
    plants: &mut HashMap<AssetGuid, Option<Arc<PlantDef>>>,
) -> HashMap<BlockId, Arc<PlantDef>> {
    let Some(asset) = world.get::<BlockWorldAsset>(entity) else { return HashMap::new() };
    let Some(count) = world.get::<BlockWorld>(entity).map(|blocks| blocks.faces.len()) else { return HashMap::new() };
    let mut found = HashMap::new();
    for id in 1..count as BlockId {
        let Some(guid) = asset.drawn.guid(id) else { continue };
        let plant = plants
            .entry(guid)
            .or_insert_with(|| crate::saplings::plant_by_leaves(content, guid).filter(|plant| plant.seeds > 0.0))
            .clone();
        if let Some(plant) = plant {
            found.insert(id, plant);
        }
    }
    found
}

/// Lets saplings fall from the trees of the world on `entity` for
/// `seconds`, as often as their plants seed: how many took root.
pub fn seed(world: &mut World, content: &mut Content, entity: Entity, seconds: f32, seeding: &mut Seeding) -> u32 {
    let growing = world.get::<Saplings>(entity).map_or(0, |saplings| saplings.list.len());
    if growing >= MOST_GROWING {
        return 0;
    }
    let leaves = seeding_leaves(world, content, entity, &mut seeding.plants);
    if leaves.is_empty() {
        return 0;
    }
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return 0 };
    let Some(local) = world.get::<Transform>(entity) else { return 0 };
    let corner = voxear_terrain::corner(local, world.get::<WorldTransform>(entity));
    let keys: Vec<[i32; 3]> = blocks.blocks.chunks().map(|(key, _)| *key).collect();
    if keys.is_empty() {
        return 0;
    }
    // Each chunk looked at stands for this many of the world's.
    let scale = keys.len() as f32 / LOOKED_AT.min(keys.len()) as f32;
    let mut falls: Vec<(Vec3, Arc<PlantDef>)> = Vec::new();
    for look in 0..LOOKED_AT.min(keys.len()) {
        seeding.turn = seeding.turn.wrapping_add(1);
        let roll = |salt: u32| crate::item_drops::mix(seeding.turn, look as u32, salt);
        let key = keys[roll(1) as usize % keys.len()];
        let Some((_, chunk)) = blocks.blocks.chunks().find(|(at, _)| **at == key) else { continue };
        if !chunk.may_hold(|id| leaves.contains_key(&id)) {
            continue;
        }
        // A leaf of it, the first found from a place picked at random.
        let side = CHUNK as u32;
        let start = roll(2) % (side * side * side);
        let found = (0..side * side * side).map(|n| (start + n) % (side * side * side)).find_map(|n| {
            let (x, y, z) = (n % side, n / (side * side), (n / side) % side);
            let id = chunk.get(x, y, z);
            let plant = leaves.get(&id).filter(|_| id != AIR)?;
            let at =
                [key[0] * side as i32 + x as i32, key[1] * side as i32 + y as i32, key[2] * side as i32 + z as i32];
            Some((at, plant.clone()))
        });
        let Some((leaf, plant)) = found else { continue };
        // As often as its plant seeds, an hour of play to so many saplings.
        let chance = plant.seeds / 3600.0 * seconds * scale;
        let whole = chance.floor() as u32 + u32::from((roll(3) % 10_000) as f32 / 10_000.0 < chance.fract());
        for fall in 0..whole {
            let turn = (roll(4 + fall) % 3600) as f32 / 3600.0 * std::f32::consts::TAU;
            let far = FALLS[0] + (FALLS[1] - FALLS[0]) * (roll(9 + fall) % 1000) as f32 / 1000.0;
            let at = Vec3::new(
                leaf[0] as f32 + 0.5 + turn.cos() * far,
                leaf[1] as f32,
                leaf[2] as f32 + 0.5 + turn.sin() * far,
            );
            falls.push((corner + at * blocks.block_size, plant.clone()));
        }
    }
    let mut rooted = 0;
    for (at, plant) in falls {
        let Some(sapling) = plant.sapling.clone() else { continue };
        // Down from the leaf it fell from, through leaves, to the ground under it.
        rooted += u32::from(crate::saplings::plant_in(world, content, entity, at, &sapling));
    }
    rooted
}
