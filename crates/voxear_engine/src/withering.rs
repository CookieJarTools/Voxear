//! Leaves withering in a game once no log holds them (see
//! `voxear_terrain::blocks::wither`).
//!
//! Twice a second each world of blocks with logs is looked over: a chunk
//! changed since then is held against how it was, and each log gone from
//! it, by a player, a script or a tree coming down, has the leaves round it
//! looked at again. Those no log holds any longer wither one by one, each a
//! few seconds after the last log near it went, and drop what their block
//! drops; now and then one lets fall a sapling of its tree where it has
//! room and light.

use std::{collections::HashMap, sync::Arc};

use voxear_core::math::Vec3;
use voxear_ecs::{Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};
use voxear_terrain::blocks::{
    BlockWorld, BuiltBlocks,
    block::{BlockDef, BlockShape},
    chunk::{AIR, BlockId, CHUNK, Chunk},
    fell::TreePart,
    is_bushy, is_vine,
    wither::withering,
};

use crate::{Content, blocks::BlockWorldAsset};

/// How often worlds are looked over for logs taken out, in seconds.
const EVERY: f32 = 0.5;

/// The fewest and most seconds a leaf no log holds lasts before it withers.
pub const LASTS: [f32; 2] = [1.5, 9.0];

/// One in how many leaves that wither lets fall a sapling of its tree.
const SAPLING_ONE_IN: u32 = 24;

/// A leaf no log holds, waiting to wither.
#[derive(Clone, Debug, PartialEq)]
pub struct Wilting {
    pub at: [i32; 3],
    /// The block it is, so one put back or changed since is left.
    pub block: BlockId,
    /// Seconds left before it withers.
    pub left: f32,
}

/// The leaves withering in the world of blocks on this Obj.
#[derive(Clone, Debug, Default)]
pub struct WitheringLeaves(pub Vec<Wilting>);

impl voxear_ecs::Component for WitheringLeaves {}

/// What withering keeps between ticks: time since worlds were looked over,
/// and each world's chunks as they were then.
#[derive(Default)]
struct Watch {
    since: f32,
    seen: HashMap<Entity, HashMap<[i32; 3], Arc<Chunk>>>,
}

/// The `.block` the block numbered `block` in the world on `entity` is.
fn definition(world: &World, content: &Content, entity: Entity, block: BlockId) -> Option<Arc<BlockDef>> {
    let guid = world.get::<BlockWorldAsset>(entity)?.drawn.guid(block)?;
    content.loaded_block(guid)
}

/// Of each block of the world on `entity`, by number: whether it is a log,
/// and whether it is a leaf that withers.
fn kinds(world: &World, content: &Content, entity: Entity) -> (Vec<bool>, Vec<bool>) {
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return (Vec::new(), Vec::new()) };
    let faces = &blocks.faces;
    let defs: Vec<Option<Arc<BlockDef>>> =
        (0..faces.len()).map(|id| definition(world, content, entity, id as BlockId)).collect();
    let logs = defs.iter().map(|def| def.as_ref().is_some_and(|def| def.shape == BlockShape::Log)).collect();
    let leaves = (0..faces.len())
        .map(|id| {
            let block = id as BlockId;
            let leafy = block != AIR && !faces[id].water && !is_vine(faces, block);
            let leafy = leafy && (is_bushy(faces, block) || faces[id].sways);
            let def = defs[id].as_ref();
            leafy && def.is_none_or(|def| def.withers && def.shape != BlockShape::Log)
        })
        .collect();
    (logs, leaves)
}

/// The places in a chunk at `key` where a log was in `before` and is not
/// in `now`.
fn logs_gone(key: [i32; 3], before: &Chunk, now: &Chunk, logs: &[bool]) -> Vec<[i32; 3]> {
    let is_log = |id: BlockId| logs.get(usize::from(id)).copied().unwrap_or(false);
    if !before.may_hold(is_log) {
        return Vec::new();
    }
    let side = CHUNK as i32;
    let mut gone = Vec::new();
    for y in 0..CHUNK {
        for z in 0..CHUNK {
            for x in 0..CHUNK {
                if is_log(before.get(x, y, z)) && !is_log(now.get(x, y, z)) {
                    gone.push([key[0] * side + x as i32, key[1] * side + y as i32, key[2] * side + z as i32]);
                }
            }
        }
    }
    gone
}

/// A number from 0 up to 1 for the place `at`.
fn chance(at: [i32; 3], salt: u32) -> f32 {
    (crate::item_drops::mix(at[0] as u32, at[1] as u32 ^ salt, at[2] as u32) % 10_000) as f32 / 10_000.0
}

/// The leaves the logs taken out at `gone` in the world on `entity` held,
/// set to wither: each after a time of its own.
pub fn look_round(world: &mut World, content: &Content, entity: Entity, gone: &[[i32; 3]]) -> usize {
    if gone.is_empty() {
        return 0;
    }
    let (logs, leaves) = kinds(world, content, entity);
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return 0 };
    let map = &blocks.blocks;
    let part = |at: [i32; 3]| {
        let id = usize::from(map.get(at));
        match () {
            _ if logs.get(id).copied().unwrap_or(false) => TreePart::Log,
            _ if leaves.get(id).copied().unwrap_or(false) => TreePart::Leaf,
            _ => TreePart::Nothing,
        }
    };
    let found: Vec<Wilting> = withering(&part, gone)
        .into_iter()
        .map(|at| {
            let left = LASTS[0] + (LASTS[1] - LASTS[0]) * chance(at, 0x5717);
            Wilting { at, block: map.get(at), left }
        })
        .collect();
    let count = found.len();
    let mut wilting = world.get::<WitheringLeaves>(entity).cloned().unwrap_or_default();
    for leaf in found {
        if !wilting.0.iter().any(|kept| kept.at == leaf.at) {
            wilting.0.push(leaf);
        }
    }
    world.insert(entity, wilting);
    count
}

/// Withers the leaf at `at` in the world on `entity` now: gone, and what
/// it drops where it was. Whether there was one.
pub fn wither(world: &mut World, content: &mut Content, entity: Entity, at: [i32; 3]) -> bool {
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return false };
    let block = blocks.blocks.get(at);
    let (Some(local), size) = (world.get::<Transform>(entity), blocks.block_size) else { return false };
    let corner = voxear_terrain::corner(local, world.get::<WorldTransform>(entity));
    let middle = corner + (Vec3::from(at.map(|v| v as f32)) + Vec3::splat(0.5)) * size;
    let Some(def) = definition(world, content, entity, block).filter(|_| block != AIR) else { return false };
    let Some(mut blocks) = world.get::<BlockWorld>(entity).cloned() else { return false };
    if !world.has::<BuiltBlocks>(entity) {
        world.insert(entity, BuiltBlocks(blocks.blocks.clone()));
    }
    blocks.set_blocks(vec![(at, AIR)]);
    world.insert(entity, blocks);
    let seed = crate::item_drops::mix(at[0] as u32, at[1] as u32, at[2] as u32 ^ 0x1eaf);
    for (item, count) in crate::item_drops::rolled(&def.drops, 1.0, seed) {
        crate::item_drops::drop_item(world, &item, count, middle, Vec3::new(0.0, 0.5, 0.0));
    }
    // Now and then a sapling of its tree, on the ground under it.
    let guid = world.get::<BlockWorldAsset>(entity).and_then(|asset| asset.drawn.guid(block));
    if crate::item_drops::mix(seed, 3, 9) % SAPLING_ONE_IN == 0
        && let Some(plant) = guid.and_then(|leaves| crate::saplings::plant_by_leaves(content, leaves))
    {
        crate::saplings::scatter(world, content, &plant, &[middle], 1, seed);
    }
    true
}

/// Looks each world of blocks over for logs taken out, twice a second, and
/// withers each leaf whose time is up.
pub fn update(world: &mut World, content: &mut Content, delta: f32) {
    let mut watch = world.remove_resource::<Watch>().unwrap_or_default();
    watch.since += delta;
    if watch.since >= EVERY {
        let seconds = std::mem::take(&mut watch.since);
        let worlds: Vec<Entity> = world
            .query_ref::<(Entity, &BlockWorldAsset)>()
            .without::<Destroying>()
            .into_iter()
            .map(|(e, _)| e)
            .collect();
        watch.seen.retain(|entity, _| worlds.contains(entity));
        for entity in worlds {
            let seen = watch.seen.entry(entity).or_default();
            let gone = changed(world, content, entity, seen);
            look_round(world, content, entity, &gone);
            wither_due(world, content, entity, seconds);
        }
    }
    world.insert_resource(watch);
}

/// The logs gone from the world on `entity` since its chunks were `seen`,
/// which are then as they are now.
fn changed(
    world: &World,
    content: &Content,
    entity: Entity,
    seen: &mut HashMap<[i32; 3], Arc<Chunk>>,
) -> Vec<[i32; 3]> {
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return Vec::new() };
    let logs = kinds(world, content, entity).0;
    if !logs.contains(&true) {
        seen.clear();
        return Vec::new();
    }
    let mut gone = Vec::new();
    let mut now = HashMap::with_capacity(seen.len());
    for (key, chunk) in blocks.blocks.chunks() {
        if let Some(before) = seen.get(key).filter(|before| !Arc::ptr_eq(before, chunk)) {
            gone.extend(logs_gone(*key, before, chunk, &logs));
        }
        now.insert(*key, chunk.clone());
    }
    *seen = now;
    gone
}

/// Withers the leaves of the world on `entity` whose time is up after
/// `seconds` more.
fn wither_due(world: &mut World, content: &mut Content, entity: Entity, seconds: f32) {
    let Some(mut wilting) = world.get::<WitheringLeaves>(entity).cloned() else { return };
    let mut due = Vec::new();
    wilting.0.retain_mut(|leaf| {
        leaf.left -= seconds;
        if leaf.left > 0.0 {
            return true;
        }
        due.push(leaf.clone());
        false
    });
    world.insert(entity, wilting);
    for leaf in due {
        let still = world.get::<BlockWorld>(entity).is_some_and(|blocks| blocks.blocks.get(leaf.at) == leaf.block);
        if still {
            wither(world, content, entity, leaf.at);
        }
    }
}

/// Every leaf withering in every world of blocks: where it is, in metres,
/// and the seconds before it withers.
pub fn all(world: &World) -> Vec<(Vec3, f32)> {
    let mut found = Vec::new();
    for (wilting, blocks, local, placed) in world
        .query_ref::<(&WitheringLeaves, &BlockWorld, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
    {
        let corner = voxear_terrain::corner(local, placed);
        for leaf in &wilting.0 {
            found.push((
                corner + (Vec3::from(leaf.at.map(|v| v as f32)) + Vec3::splat(0.5)) * blocks.block_size,
                leaf.left,
            ));
        }
    }
    found
}
