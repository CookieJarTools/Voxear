//! What lies loose on a world of blocks, kept in a save with its changes:
//! the items lying on its ground and the trees falling from it.
//!
//! Each is kept with the world it belongs to, by that world's key, in the
//! bytes `Blocks.CaptureEdits` makes (see
//! `voxear_scripting::blocks::capture_edits`): an item with the world it
//! lies on, or the first of its dimension where it lies on none; a tree
//! with the world it came out of. So a save of the scene and a dimension
//! let go keep theirs, and a player who joins is sent them with the rest.
//!
//! The bytes, after a version: the items' names, each once; then each
//! item, as the place of its name among those, how many, where it is from
//! its world's corner in metres, how fast it moves, whether it rests and
//! how long it has lain, and whether a block holds it and which (version 2
//! on; see `held_items`); then each tree, as the way it falls, how far it
//! has turned and how fast, how high its middle stands, where it was cut,
//! how long it has lain, and its blocks, each from the cut and its number
//! in its world. A world with nothing loose keeps no bytes.

use anyhow::{Context, Result, ensure};
use voxear_core::math::{Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};
use voxear_terrain::blocks::{BlockWorld, chunk::BlockId};

use crate::{held_items::Held, item_drops::ItemDrop, trees::FallingTree};

const VERSION: u8 = 2;

/// How far under an item a world's ground is looked for, in blocks.
const LOOKED_UNDER: i32 = 64;

/// The corner of the world of blocks on `entity`, in metres.
fn corner_of(world: &World, entity: Entity) -> Option<Vec3> {
    Some(voxear_terrain::corner(world.get::<Transform>(entity)?, world.get::<WorldTransform>(entity)))
}

/// The world of blocks an item at `at` belongs to: the first of its
/// dimension with ground under it, or the first of its dimension.
fn home(world: &World, item: Entity, at: Vec3) -> Option<Entity> {
    let here = voxear_scene::dimension_of(world, item);
    let mut worlds: Vec<(Entity, Vec3, &BlockWorld)> = world
        .query_ref::<(Entity, &BlockWorld, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| voxear_scene::dimension_of(world, *entity) == here)
        .map(|(entity, blocks, local, placed)| (entity, voxear_terrain::corner(local, placed), blocks))
        .collect();
    worlds.sort_by_key(|(entity, ..)| entity.to_bits());
    let under = worlds.iter().find(|(_, corner, blocks)| {
        let place = ((at - *corner) / blocks.block_size).floor().as_ivec3().to_array();
        (0..LOOKED_UNDER).any(|down| blocks.blocks.get([place[0], place[1] - down, place[2]]) != 0)
    });
    under.or(worlds.first()).map(|(entity, ..)| *entity)
}

fn push_f32s(out: &mut Vec<u8>, values: &[f32]) {
    values.iter().for_each(|value| out.extend_from_slice(&value.to_le_bytes()));
}

/// What lies loose on the world of blocks on `entity`, as bytes: empty
/// where nothing does.
pub fn capture(world: &World, entity: Entity) -> Vec<u8> {
    let Some(corner) = corner_of(world, entity) else { return Vec::new() };
    // An item a block holds belongs to that block's world.
    let belongs = |item: Entity, at: Vec3| match world.get::<Held>(item) {
        Some(held) => held.world == entity,
        None => home(world, item, at) == Some(entity),
    };
    let mut items: Vec<(ItemDrop, Vec3, Option<[i32; 3]>)> = world
        .query_ref::<(Entity, &ItemDrop, &Transform)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(item, _, transform)| belongs(*item, transform.position))
        .map(|(item, drop, transform)| {
            (drop.clone(), transform.position - corner, world.get::<Held>(item).map(|held| held.at))
        })
        .collect();
    items.sort_by(|a, b| a.1.to_array().partial_cmp(&b.1.to_array()).unwrap_or(std::cmp::Ordering::Equal));
    let trees: Vec<FallingTree> = world
        .query_ref::<&FallingTree>()
        .without::<Destroying>()
        .into_iter()
        .filter(|tree| tree.from == entity)
        .cloned()
        .collect();
    if items.is_empty() && trees.is_empty() {
        return Vec::new();
    }
    let mut out = vec![VERSION];
    let mut names: Vec<&str> = Vec::new();
    for (drop, ..) in &items {
        if !names.contains(&drop.item.as_str()) {
            names.push(&drop.item);
        }
    }
    out.extend_from_slice(&(names.len() as u16).to_le_bytes());
    for name in &names {
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
    }
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for (drop, at, held) in &items {
        let name = names.iter().position(|name| *name == drop.item).unwrap_or(0) as u16;
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&drop.count.to_le_bytes());
        push_f32s(&mut out, &at.to_array());
        push_f32s(&mut out, &drop.velocity.to_array());
        out.push(u8::from(drop.resting));
        push_f32s(&mut out, &[drop.age]);
        out.push(u8::from(held.is_some()));
        if let Some(place) = held {
            place.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        }
    }
    out.extend_from_slice(&(trees.len() as u32).to_le_bytes());
    for tree in &trees {
        push_f32s(&mut out, &[tree.away.x, tree.away.z, tree.angle, tree.speed, tree.reach]);
        tree.cut.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        push_f32s(&mut out, &[tree.landed.unwrap_or(-1.0)]);
        out.extend_from_slice(&(tree.blocks.len() as u32).to_le_bytes());
        for (at, block) in &tree.blocks {
            for (axis, v) in at.iter().enumerate() {
                out.extend_from_slice(&((v - tree.cut[axis]) as i16).to_le_bytes());
            }
            out.extend_from_slice(&block.to_le_bytes());
        }
    }
    out
}

/// Reads `bytes` a piece at a time.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, len: usize) -> Result<&[u8]> {
        let piece = self.bytes.get(self.at..self.at + len).context("what lies loose ends early")?;
        self.at += len;
        Ok(piece)
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn vec3(&mut self) -> Result<Vec3> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
}

/// Puts what lies loose on the world of blocks on `entity` back as
/// `bytes` (from [`capture`]) say, in place of what lies on it now: how
/// many items and trees.
pub fn put_back(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<usize> {
    let corner = corner_of(world, entity).context("no world of blocks")?;
    let size = world.get::<BlockWorld>(entity).map_or(1.0, |blocks| blocks.block_size);
    // Those there now go: the bytes are the whole of what lies on it.
    let items: Vec<(Entity, Vec3)> = world
        .query_ref::<(Entity, &ItemDrop, &Transform)>()
        .without::<Destroying>()
        .into_iter()
        .map(|(item, _, transform)| (item, transform.position))
        .collect();
    for (item, at) in items {
        let held = world.get::<Held>(item).map(|held| held.world);
        if held.map_or_else(|| home(world, item, at) == Some(entity), |held| held == entity) {
            world.insert(item, Destroying);
        }
    }
    let trees: Vec<Entity> = world
        .query_ref::<(Entity, &FallingTree)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, tree)| tree.from == entity)
        .map(|(tree, _)| tree)
        .collect();
    for tree in trees {
        world.insert(tree, Destroying);
    }
    if bytes.is_empty() {
        return Ok(0);
    }
    let mut read = Reader { bytes, at: 0 };
    let version = read.take(1)?[0];
    ensure!(version <= VERSION, "what lies loose, from a newer Voxear (version {version})");
    let mut names = Vec::new();
    for _ in 0..read.u16()? {
        let len = usize::from(read.u16()?);
        names.push(std::str::from_utf8(read.take(len)?)?.to_string());
    }
    let dimension = voxear_scene::dimension_of(world, entity);
    let mut found = 0;
    for _ in 0..read.u32()? {
        let name = names.get(usize::from(read.u16()?)).context("an item not named")?.clone();
        let count = read.u32()?;
        let (at, velocity) = (read.vec3()?, read.vec3()?);
        let resting = read.take(1)?[0] != 0;
        let age = read.f32()?;
        let held = match version >= 2 && read.take(1)?[0] != 0 {
            true => Some([read.u32()? as i32, read.u32()? as i32, read.u32()? as i32]),
            false => None,
        };
        let obj = crate::item_drops::drop_item(world, &name, count, corner + at, velocity);
        if let Some(at) = held {
            world.insert(obj, Held { world: entity, at });
        }
        let turned = if held.is_some() { Quat::IDENTITY } else { Quat::from_rotation_y(age * 1.2) };
        if let Some(transform) = world.get_mut::<Transform>(obj) {
            transform.rotation = turned;
        }
        world.insert(obj, ItemDrop { item: name, count: count.max(1), velocity, resting, age });
        voxear_scene::set_dimension(world, obj, dimension);
        found += 1;
    }
    for _ in 0..read.u32()? {
        let [x, z, angle, speed, reach] = [read.f32()?, read.f32()?, read.f32()?, read.f32()?, read.f32()?];
        let cut = [read.u32()? as i32, read.u32()? as i32, read.u32()? as i32];
        let landed = read.f32()?;
        let count = read.u32()? as usize;
        ensure!(count <= bytes.len() / 8, "what lies loose ends early");
        let mut blocks: Vec<([i32; 3], BlockId)> = Vec::with_capacity(count);
        for _ in 0..count {
            let from = [read.u16()? as i16, read.u16()? as i16, read.u16()? as i16];
            let at = [cut[0] + i32::from(from[0]), cut[1] + i32::from(from[1]), cut[2] + i32::from(from[2])];
            blocks.push((at, read.u16()?));
        }
        let mut tree = FallingTree::new(entity, Vec3::new(x, 0.0, z), cut, blocks, corner, size, reach);
        (tree.angle, tree.speed) = (angle, speed);
        tree.landed = (landed >= 0.0).then_some(landed);
        crate::trees::show(world, tree);
        found += 1;
    }
    Ok(found)
}
