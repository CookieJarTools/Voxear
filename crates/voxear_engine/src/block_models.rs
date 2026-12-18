//! Blocks drawn as models: a block with a **Model** (`BlockDef::model`) is
//! drawn as that model, a box model with its own pictures, in place of its
//! own faces. Each such block in a world's chunks gets an Obj of its own,
//! made for it and never saved (`EditorOnly`), standing on the middle of
//! the block's floor and turned the way the block faces: a model's front,
//! +Z, towards whoever put the block down. The block's boxes collide, or a
//! whole block where it has none of its own. A block with an **Open clip**
//! (`BlockDef::open_clip`, one of the model's own clips) plays it, held at
//! its end, while it is open or on, and goes back to rest when shut: a
//! chest's lid, a lantern's flame.
//!
//! The Objs follow the blocks: a chunk is looked through again only once
//! it changed, so a world of thousands of chunks costs nothing until a
//! block in one is put, broken, opened or shut.

use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_render::Renderer;
use voxear_scene::{Destroying, EditorOnly, Name, Transform, WorldTransform};
use voxear_terrain::blocks::{
    BlockWorld,
    chunk::{BlockId, CHUNK, Chunk},
    shape::{BlockFacing, BlockState},
};

use crate::{animation::Animator, content::Content};

/// The Obj drawing a block as its model: the world of blocks it is in, the
/// block, and the block's number as it was last drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockModel {
    pub world: Entity,
    pub at: [i32; 3],
    pub block: BlockId,
}

impl Component for BlockModel {}

/// What a world of blocks keeps of the models drawn for it: each chunk as
/// it was last looked through, and the Obj drawn at each block.
#[derive(Default)]
struct ModelBlocks {
    seen: HashMap<[i32; 3], Weak<Chunk>>,
    objs: HashMap<[i32; 3], Entity>,
    /// Each block number's model and open clip, as its `.block` says.
    looks: HashMap<BlockId, Option<(String, Option<String>)>>,
}

impl Component for ModelBlocks {}

/// The model the block at `at` of the world of blocks on `blocks` is drawn
/// as, its Obj: none where it is drawn as its own faces.
pub fn model_at(world: &World, blocks: Entity, at: [i32; 3]) -> Option<Entity> {
    world.get::<ModelBlocks>(blocks)?.objs.get(&at).copied().filter(|obj| world.is_alive(*obj))
}

/// The turn that stands a model, which looks along +Z, the way a block
/// facing `facing` faces: north is as its own boxes are written.
pub fn facing_turn(facing: BlockFacing) -> Quat {
    let quarters = if facing.is_around() { facing.index() } else { 0 };
    Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2 * f32::from(quarters))
        * Quat::from_rotation_y(std::f32::consts::PI)
}

/// Makes, moves and takes away the Objs drawing blocks as their models,
/// for each world of blocks, as their chunks changed since the last call.
pub fn update(world: &mut World, content: &mut Content, mut renderer: Option<&mut Renderer>) {
    let worlds: Vec<Entity> =
        world.query_ref::<(Entity, &BlockWorld)>().into_iter().map(|(entity, _)| entity).collect();
    for blocks in worlds {
        let has_models = world.get::<BlockWorld>(blocks).is_some_and(|found| found.faces.iter().any(|kind| kind.model));
        if !has_models && !world.has::<ModelBlocks>(blocks) {
            continue;
        }
        if !world.has::<ModelBlocks>(blocks) {
            world.insert(blocks, ModelBlocks::default());
        }
        update_world(world, content, renderer.as_deref_mut(), blocks);
    }
    // Those whose world is gone go with it.
    let orphans: Vec<Entity> = world
        .query_ref::<(Entity, &BlockModel)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, model)| !world.has::<BlockWorld>(model.world))
        .map(|(entity, _)| entity)
        .collect();
    for obj in orphans {
        world.insert(obj, Destroying);
    }
}

/// One world's chunks that changed, looked through again.
fn update_world(world: &mut World, content: &mut Content, mut renderer: Option<&mut Renderer>, blocks: Entity) {
    let Some(found) = world.get::<BlockWorld>(blocks) else { return };
    let map = found.blocks.clone();
    let faces = found.faces.clone();
    let Some(kept) = world.get_mut::<ModelBlocks>(blocks) else { return };
    let mut changed = Vec::new();
    for (key, chunk) in map.chunks() {
        let same = kept.seen.get(key).and_then(Weak::upgrade).is_some_and(|was| Arc::ptr_eq(&was, chunk));
        if !same {
            kept.seen.insert(*key, Arc::downgrade(chunk));
            changed.push(*key);
        }
    }
    // Chunks let go of, as a world without end moves on.
    let gone: Vec<[i32; 3]> = kept.seen.keys().filter(|key| map.chunk(**key).is_none()).copied().collect();
    for key in &gone {
        kept.seen.remove(key);
    }
    changed.extend(gone);
    if changed.is_empty() {
        return;
    }
    let side = CHUNK as i32;
    let in_chunk = |at: &[i32; 3], key: &[i32; 3]| (0..3).all(|i| at[i].div_euclid(side) == key[i]);
    for key in changed {
        let mut wanted = Vec::new();
        if let Some(chunk) = map.chunk(key).filter(|chunk| chunk.may_hold(|id| is_model(&faces, id))) {
            for (x, y, z) in (0..CHUNK).flat_map(|x| (0..CHUNK).flat_map(move |y| (0..CHUNK).map(move |z| (x, y, z)))) {
                let id = chunk.get(x, y, z);
                if is_model(&faces, id) {
                    let at = [key[0] * side + x as i32, key[1] * side + y as i32, key[2] * side + z as i32];
                    wanted.push((at, id));
                }
            }
        }
        let Some(kept) = world.get::<ModelBlocks>(blocks) else { return };
        let stale: Vec<([i32; 3], Entity)> = kept
            .objs
            .iter()
            .filter(|(at, _)| in_chunk(at, &key) && !wanted.iter().any(|(want, _)| want == *at))
            .map(|(at, obj)| (*at, *obj))
            .collect();
        for (at, obj) in stale {
            if world.is_alive(obj) {
                world.insert(obj, Destroying);
            }
            if let Some(kept) = world.get_mut::<ModelBlocks>(blocks) {
                kept.objs.remove(&at);
            }
        }
        for (at, id) in wanted {
            draw(world, content, renderer.as_deref_mut(), blocks, at, id);
        }
    }
}

fn is_model(faces: &[voxear_terrain::blocks::BlockFaces], id: BlockId) -> bool {
    faces.get(usize::from(id)).is_some_and(|kind| kind.model)
}

/// The model and open clip block number `id` of the world on `blocks` is
/// drawn with, read once.
fn look_of(world: &mut World, content: &mut Content, blocks: Entity, id: BlockId) -> Option<(String, Option<String>)> {
    if let Some(known) = world.get::<ModelBlocks>(blocks).and_then(|kept| kept.looks.get(&id)) {
        return known.clone();
    }
    let guid = crate::blocks::block_guid(world, blocks, id);
    let look = guid.and_then(|guid| content.block(&guid)).and_then(|(_, def)| {
        let model = def.model.clone()?;
        Some((model, def.open_clip.clone()))
    });
    if let Some(kept) = world.get_mut::<ModelBlocks>(blocks) {
        kept.looks.insert(id, look.clone());
    }
    look
}

/// Draws the block numbered `id` at `at` as its model: a new Obj, or the
/// one there already turned and opened as the block now is.
fn draw(
    world: &mut World,
    content: &mut Content,
    renderer: Option<&mut Renderer>,
    blocks: Entity,
    at: [i32; 3],
    id: BlockId,
) {
    let Some((model, open_clip)) = look_of(world, content, blocks, id) else { return };
    let Some(found) = world.get::<BlockWorld>(blocks) else { return };
    let state = BlockState::from_byte(found.faces.get(usize::from(id)).map_or(0, |kind| kind.state));
    let size = found.block_size;
    let corner = voxear_terrain::corner(
        world.get::<Transform>(blocks).unwrap_or(&Transform::default()),
        world.get::<WorldTransform>(blocks),
    );
    let place = corner + Vec3::new(at[0] as f32 + 0.5, at[1] as f32, at[2] as f32 + 0.5) * size;
    let transform = Transform::new(place, facing_turn(state.facing), Vec3::splat(size));
    let clip = if state.is_moved() { open_clip.clone().unwrap_or_default() } else { String::new() };
    let was = world.get::<ModelBlocks>(blocks).and_then(|kept| kept.objs.get(&at).copied());
    let obj = match was.filter(|obj| world.is_alive(*obj) && !world.has::<Destroying>(*obj)) {
        Some(obj) if world.get::<BlockModel>(obj).is_some_and(|drawn| same_model(world, blocks, drawn.block, id)) => {
            obj
        }
        other => {
            if let Some(old) = other {
                world.insert(old, Destroying);
            }
            let obj = world.spawn((Transform::default(), Name("Block Model".into()), EditorOnly));
            voxear_scene::set_dimension(world, obj, voxear_scene::dimension_of(world, blocks));
            if let Err(error) = crate::model_renderers::set_model(world, content, renderer, obj, &model) {
                tracing::warn!("a block's model {model}: {error:#}");
            }
            world.insert(obj, Animator { clip: String::new(), looping: false, ..Animator::default() });
            if let Some(kept) = world.get_mut::<ModelBlocks>(blocks) {
                kept.objs.insert(at, obj);
            }
            obj
        }
    };
    world.insert(obj, transform);
    world.insert(obj, BlockModel { world: blocks, at, block: id });
    if open_clip.is_some()
        && let Some(animator) = world.get_mut::<Animator>(obj)
        && animator.clip != clip
    {
        animator.clip = clip;
    }
}

/// Whether block numbers `a` and `b` are one block, in two states.
fn same_model(world: &World, blocks: Entity, a: BlockId, b: BlockId) -> bool {
    a == b || crate::blocks::block_guid(world, blocks, a) == crate::blocks::block_guid(world, blocks, b)
}
