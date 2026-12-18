//! Items held by blocks: a book on a shelf, a sword on a stand, a flower in
//! a pot. A block whose **Holds** is on (`BlockFaces::holds`) holds one
//! item, as many of it as a game puts there, shown standing on its top as
//! a drop is shown (see `item_drops`): an [`ItemDrop`] Obj that stays where
//! it is put, never goes by itself, joins no other drop and is not taken
//! up by an Item Pickup. A game puts it there and takes it ([`hold`],
//! [`held_at`], `item_drops::take`); once its block no longer holds, as
//! when it is broken, it falls as any drop does. Held items are kept in a
//! save with what lies loose (see `loose_saves`).

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};
use voxear_terrain::blocks::BlockWorld;

use crate::item_drops::{ItemDrop, SIZE, drop_item};

/// An item a block holds: the world of blocks it is in, and the block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub world: Entity,
    pub at: [i32; 3],
}

impl Component for Held {}

/// Whether the block at `at` in the world of blocks on `blocks` holds
/// items.
pub fn holds(world: &World, blocks: Entity, at: [i32; 3]) -> bool {
    let Some(found) = world.get::<BlockWorld>(blocks) else { return false };
    found.faces.get(usize::from(found.blocks.get(at))).is_some_and(|kind| kind.holds)
}

/// The item the block at `at` holds, its Obj; none where it holds none.
pub fn held_at(world: &World, blocks: Entity, at: [i32; 3]) -> Option<Entity> {
    let held = world.query_ref::<(Entity, &Held)>().without::<Destroying>();
    held.into_iter().find(|(_, held)| held.world == blocks && held.at == at).map(|(entity, _)| entity)
}

/// Where an item held by the block at `at` stands, in the world: on the
/// middle of its top, on its parts' top where it is a block of parts.
pub fn place_of(world: &World, blocks: Entity, at: [i32; 3]) -> Option<Vec3> {
    let found = world.get::<BlockWorld>(blocks)?;
    let corner = voxear_terrain::corner(world.get::<Transform>(blocks)?, world.get::<WorldTransform>(blocks));
    let middle = (at[0] as f32 + 0.5, at[2] as f32 + 0.5);
    let top = voxear_terrain::blocks::ground_top(&found.blocks, &found.faces, at, middle).unwrap_or(at[1] as f32 + 1.0);
    let size = found.block_size;
    Some(corner + Vec3::new(middle.0 * size, top * size + SIZE * 0.5, middle.1 * size))
}

/// Puts `count` of `item`, a reference to its data asset, on the block at
/// `at` of the world of blocks on `blocks`: its Obj, or none where the
/// block holds no items or holds one already.
pub fn hold(world: &mut World, blocks: Entity, at: [i32; 3], item: &str, count: u32) -> Option<Entity> {
    if count == 0 || !holds(world, blocks, at) || held_at(world, blocks, at).is_some() {
        return None;
    }
    let place = place_of(world, blocks, at)?;
    let obj = drop_item(world, item, count, place, Vec3::ZERO);
    if let Some(drop) = world.get_mut::<ItemDrop>(obj) {
        drop.resting = true;
    }
    if let Some(transform) = world.get_mut::<Transform>(obj) {
        transform.rotation = Quat::IDENTITY;
    }
    voxear_scene::set_dimension(world, obj, voxear_scene::dimension_of(world, blocks));
    world.insert(obj, Held { world: blocks, at });
    Some(obj)
}

/// Lets each held item go whose block no longer holds, as when it is
/// broken or another put in its place: it falls from there as a drop.
pub fn update(world: &mut World) {
    let held: Vec<(Entity, Held)> =
        world.query_ref::<(Entity, &Held)>().without::<Destroying>().into_iter().map(|(e, h)| (e, *h)).collect();
    for (entity, place) in held {
        if world.is_alive(place.world) && holds(world, place.world, place.at) {
            continue;
        }
        world.remove::<Held>(entity);
        if let Some(drop) = world.get_mut::<ItemDrop>(entity) {
            drop.resting = false;
        }
    }
}
