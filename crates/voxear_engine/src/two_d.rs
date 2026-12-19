//! 2D: sprites and their sheets, tilemaps and their tiles, 2D lights, and
//! the Pixel Perfect Camera. The renderer draws what the components here
//! and in `voxear_render::sprites` say; this reads the assets they name and
//! keeps what is made from them up to date each frame:
//!
//! - the sprites every Sprite Renderer and tilemap draws, looked up in
//!   their sheets and pictures (`voxear_render::SpritePictures`);
//! - each tilemap's quads, made again when it or its tiles change;
//! - each Tilemap Collider 2D's body of merged cells;
//! - each Pixel Perfect Camera's camera, sized for the screen.

pub mod atlases;
pub mod pixel_camera;
pub mod scripts;
pub mod sheets;
pub mod tile_cells;
pub mod tilemaps;
pub mod tiles;

use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::Arc,
};

use anyhow::{Context, Result};
use voxear_assets::{AssetGuid, AssetKind};
use voxear_core::math::Vec2;
use voxear_ecs::{Component, Entity, World};
use voxear_physics2d::{ShapePart2D, scene::PartsCollider2D};
use voxear_render::{
    Renderer, SpriteAnimator, SpriteAnimatorState, SpriteClock, SpriteLook, SpritePictures, SpriteRef, SpriteRenderer,
    TileQuads,
};
use voxear_scene::Destroying;

use crate::content::Content;
use sheets::{SpriteFilter, SpriteSheet};
use tilemaps::{TileMerge, Tilemap, TilemapCollider2D};
use tiles::TileAsset;

/// How many pixels make a metre of a picture picked whole as a sprite.
pub const PICTURE_PIXELS_PER_UNIT: f32 = 16.0;

/// The sprite sheets and tiles read so far, kept until their files change:
/// a resource of the world.
#[derive(Default)]
pub struct TwoDAssets {
    sheets: HashMap<AssetGuid, Option<Arc<SpriteSheet>>>,
    tiles: HashMap<AssetGuid, Option<Arc<TileAsset>>>,
    /// Counts what was forgotten, so what is made from them is made again.
    pub generation: u64,
}

impl TwoDAssets {
    pub fn sheet(&mut self, content: &mut Content, guid: AssetGuid) -> Option<Arc<SpriteSheet>> {
        if let Some(found) = self.sheets.get(&guid) {
            return found.clone();
        }
        let read = content
            .asset_text(guid, AssetKind::SpriteSheet)
            .and_then(|(text, path)| SpriteSheet::from_toml(&text).with_context(|| format!("reading {path}")));
        let found = read.map(Arc::new).map_err(|error| tracing::warn!("{error:#}")).ok();
        self.sheets.insert(guid, found.clone());
        found
    }

    pub fn tile(&mut self, content: &mut Content, guid: AssetGuid) -> Option<Arc<TileAsset>> {
        if let Some(found) = self.tiles.get(&guid) {
            return found.clone();
        }
        let read = content
            .asset_text(guid, AssetKind::Tile)
            .and_then(|(text, path)| TileAsset::from_toml(&text).with_context(|| format!("reading {path}")));
        let found = read.map(Arc::new).map_err(|error| tracing::warn!("{error:#}")).ok();
        self.tiles.insert(guid, found.clone());
        found
    }

    /// Forgets an asset, read again when next asked for, as after its file
    /// changed.
    pub fn forget(&mut self, guid: AssetGuid) {
        if self.sheets.remove(&guid).is_some() | self.tiles.remove(&guid).is_some() {
            self.generation += 1;
        }
    }

    /// Takes a sheet or tile as it now is, without reading its file, as
    /// the editor does as it changes one.
    pub fn put_sheet(&mut self, guid: AssetGuid, sheet: SpriteSheet) {
        self.sheets.insert(guid, Some(Arc::new(sheet)));
        self.generation += 1;
    }

    pub fn put_tile(&mut self, guid: AssetGuid, tile: TileAsset) {
        self.tiles.insert(guid, Some(Arc::new(tile)));
        self.generation += 1;
    }
}

/// Forgets a 2D asset whose file changed, if the world keeps any.
pub fn forget(world: &mut World, guid: AssetGuid) {
    if let Some(assets) = world.resource_mut::<TwoDAssets>() {
        assets.forget(guid);
    }
}

/// What a tilemap's quads and collider were last made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuiltTilemap {
    quads: u64,
    collider: u64,
}

impl Component for BuiltTilemap {}

/// Brings everything 2D up to date for this frame: see the module.
/// Without a renderer, only what plays needs: the colliders.
pub fn update(world: &mut World, content: &mut Content, renderer: Option<&mut Renderer>, delta: f32) {
    animate(world, delta);
    // The view's size as the window or Game view set it; else what the renderer draws into.
    let drawn = renderer.as_deref().and_then(|renderer| renderer.output_size(voxear_render::OutputId::MAIN));
    let shown = match world.resource::<crate::camera_rigs::ViewPixels>() {
        Some(pixels) => pixels.0,
        None => drawn.map_or([1920, 1080], |(width, height)| [width, height]),
    };
    pixel_camera::update(world, shown);
    let has_any = world.query_ref::<&SpriteRenderer>().into_iter().next().is_some()
        || world.query_ref::<&Tilemap>().into_iter().next().is_some();
    if !has_any {
        if world.resource::<SpritePictures>().is_some_and(|pictures| !pictures.0.is_empty()) {
            world.insert_resource(SpritePictures::default());
        }
        return;
    }
    let mut assets = world.remove_resource::<TwoDAssets>().unwrap_or_default();
    // Every tilemap's tiles, read.
    let maps: Vec<(Entity, Vec<AssetGuid>)> = world
        .query_ref::<(Entity, &Tilemap)>()
        .without::<Destroying>()
        .into_iter()
        .map(|(entity, map)| (entity, map.tiles.clone()))
        .collect();
    let mut map_tiles: HashMap<Entity, Vec<Option<Arc<TileAsset>>>> = HashMap::new();
    for (entity, guids) in maps {
        let tiles = guids.iter().map(|&guid| assets.tile(content, guid)).collect();
        map_tiles.insert(entity, tiles);
    }
    let pictures = match renderer {
        Some(renderer) => {
            let mut wanted: HashSet<SpriteRef> = HashSet::new();
            for (renderer, animator) in world.query_ref::<(&SpriteRenderer, Option<&SpriteAnimator>)>() {
                match animator {
                    Some(animator) => wanted.extend(animator.flipbook.sprites(renderer.sprite)),
                    None => drop(wanted.insert(renderer.sprite)),
                }
            }
            wanted.extend(map_tiles.values().flatten().flatten().flat_map(|tile| tile.sprites()));
            wanted.remove(&SpriteRef::None);
            let mut pictures = SpritePictures::default();
            for sprite in wanted {
                match look(content, &mut assets, renderer, sprite) {
                    Ok(Some(look)) => drop(pictures.0.insert(sprite, look)),
                    Ok(None) => {}
                    Err(error) => tracing::debug!("the sprite {sprite} could not be read: {error:#}"),
                }
            }
            if world.resource::<SpritePictures>() != Some(&pictures) {
                world.insert_resource(pictures.clone());
            }
            Some(pictures)
        }
        None => None,
    };
    // Each tilemap's quads and collider, made again where what they come from changed.
    let looks_key = pictures.as_ref().map_or(0, |pictures| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let mut keys: Vec<String> = pictures.0.iter().map(|(sprite, look)| format!("{sprite}{look:?}")).collect();
        keys.sort();
        keys.hash(&mut hasher);
        hasher.finish()
    });
    for (entity, tiles) in map_tiles {
        let cell = tilemaps::cell_size(world, entity);
        let Some(map) = world.get::<Tilemap>(entity) else { continue };
        let built = world.get::<BuiltTilemap>(entity).copied().unwrap_or_default();
        let quads_key = tilemaps::key(map, cell, assets.generation ^ looks_key.rotate_left(17));
        let collider = world.get::<TilemapCollider2D>(entity).copied();
        let collider_key = collider.map_or(0, |collider| {
            let settings =
                (collider.merge, collider.friction.to_bits(), collider.bounciness.to_bits(), collider.trigger);
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            settings.hash(&mut hasher);
            tilemaps::key(map, cell, assets.generation ^ hasher.finish())
        });
        let mut now = built;
        if let Some(pictures) = pictures.as_ref().filter(|_| quads_key != built.quads) {
            let source = tilemaps::TileSource { tiles: tiles.clone(), looks: &pictures.0 };
            let quads = tilemaps::build(map, cell, &source);
            world.insert(entity, quads);
            now.quads = quads_key;
        }
        if collider_key != built.collider {
            match (collider, world.get::<Tilemap>(entity)) {
                (Some(collider), Some(map)) => {
                    let parts = collider_parts(map, &tiles, cell, collider.merge);
                    let revision = world.get::<PartsCollider2D>(entity).map_or(1, |parts| parts.revision + 1);
                    let parts = PartsCollider2D {
                        parts: Arc::new(parts),
                        friction: collider.friction,
                        bounciness: collider.bounciness,
                        trigger: collider.trigger,
                        revision,
                    };
                    world.insert(entity, parts);
                }
                _ => drop(world.remove::<PartsCollider2D>(entity)),
            }
            now.collider = collider_key;
        }
        if now != built {
            world.insert(entity, now);
        }
    }
    // What a tilemap left behind when it was taken off its Obj.
    let left: Vec<Entity> = world
        .query_ref::<(Entity, &BuiltTilemap)>()
        .into_iter()
        .map(|(entity, _)| entity)
        .filter(|&entity| !world.has::<Tilemap>(entity))
        .collect();
    for entity in left {
        world.remove::<BuiltTilemap>(entity);
        world.remove::<TileQuads>(entity);
        world.remove::<PartsCollider2D>(entity);
    }
    world.insert_resource(assets);
}

/// Moves the flipbooks' clock on by `delta` seconds, the level's wind
/// blowing, and starts, restarts, holds and lets go each Sprite Animator.
pub fn animate(world: &mut World, delta: f32) {
    let wind = voxear_render::level_air(world).length() / 5.0;
    let mut clock = world.resource::<SpriteClock>().copied().unwrap_or_default();
    clock.advance(delta.max(0.0), wind);
    world.insert_resource(clock);
    let animators: Vec<(Entity, SpriteAnimator, Option<SpriteAnimatorState>)> = world
        .query_ref::<(Entity, &SpriteAnimator, Option<&SpriteAnimatorState>)>()
        .without::<Destroying>()
        .into_iter()
        .map(|(entity, animator, state)| (entity, *animator, state.copied()))
        .collect();
    for (entity, mut animator, state) in animators {
        let begin = SpriteAnimatorState { started: clock.time, windy_started: clock.windy_time, held: None };
        let mut now = match state {
            Some(state) if !animator.restart => state,
            _ => begin,
        };
        if animator.restart {
            animator.restart = false;
            animator.playing = true;
            world.insert(entity, animator);
        }
        // Stopped, it holds the frame it is on; played again, it carries on from there.
        let x = world.get::<voxear_scene::WorldTransform>(entity).map_or(0.0, |at| at.0.w_axis.x);
        match (animator.playing, now.held) {
            (false, None) => now.held = Some(now.frame(&animator, clock, x, u64::from(entity.index()))),
            (true, Some(held)) => {
                let rate = (animator.flipbook.fps * animator.flipbook.speed).max(1e-4);
                now = SpriteAnimatorState { started: clock.time - held as f32 / rate, ..begin };
            }
            _ => {}
        }
        if Some(now) != state {
            world.insert(entity, now);
        }
    }
    let left: Vec<Entity> = world
        .query_ref::<(Entity, &SpriteAnimatorState)>()
        .into_iter()
        .map(|(entity, _)| entity)
        .filter(|&entity| !world.has::<SpriteAnimator>(entity))
        .collect();
    for entity in left {
        world.remove::<SpriteAnimatorState>(entity);
    }
}

/// The parts of a tilemap's collider: its solid cells merged as asked.
pub fn collider_parts(
    map: &Tilemap,
    tiles: &[Option<Arc<TileAsset>>],
    cell: Vec2,
    merge: TileMerge,
) -> Vec<ShapePart2D> {
    let solid = tilemaps::solid_cells(map, tiles);
    match merge {
        TileMerge::Boxes => tilemaps::boxes(&solid)
            .into_iter()
            .map(|(low, size)| {
                let (low, size) = (Vec2::new(low[0] as f32, low[1] as f32), Vec2::new(size[0] as f32, size[1] as f32));
                ShapePart2D::Box { half: size * cell * 0.5, center: (low + size * 0.5) * cell }
            })
            .collect(),
        TileMerge::Outline => tilemaps::outlines(&solid)
            .into_iter()
            .map(|corners| ShapePart2D::Chain {
                points: corners.into_iter().map(|[x, y]| Vec2::new(x as f32, y as f32) * cell).collect(),
            })
            .collect(),
    }
}

/// How a sprite is drawn: looked up in its sheet, or a whole picture.
/// None for none, or a sheet without that sprite.
pub fn look(
    content: &mut Content,
    assets: &mut TwoDAssets,
    renderer: &mut Renderer,
    sprite: SpriteRef,
) -> Result<Option<SpriteLook>> {
    match sprite {
        SpriteRef::None => Ok(None),
        SpriteRef::Picture(guid) => {
            let texture = content.picture(renderer, guid, true)?;
            let size = content.picture_size(guid, true).unwrap_or([1, 1]).map(|n| n as f32);
            Ok(Some(SpriteLook {
                texture,
                normal: None,
                rect: [0.0, 0.0, size[0], size[1]],
                picture: size,
                pixels_per_unit: PICTURE_PIXELS_PER_UNIT,
                pivot: [0.5, 0.5],
                border: [0.0; 4],
                nearest: true,
            }))
        }
        SpriteRef::Sheet { sheet: guid, id } => {
            let sheet = assets.sheet(content, guid).with_context(|| format!("no sprite sheet {guid}"))?;
            let Some(sprite) = sheet.sprite(id) else { return Ok(None) };
            // A game's build packed it into an atlas's picture, its rectangles there.
            let (texture, picture) = match sheet.packed {
                Some(atlas) => (content.atlas_picture(renderer, atlas)?, atlas),
                None => {
                    let picture = sheet.picture.context("the sheet names no picture")?;
                    (content.picture(renderer, picture, true)?, picture)
                }
            };
            let size = content.picture_size(picture, true).unwrap_or([1, 1]).map(|n| n as f32);
            let normal = sheet.normal_map.and_then(|normal| content.picture(renderer, normal, false).ok());
            Ok(Some(SpriteLook {
                texture,
                normal,
                rect: sprite.rect.map(|n| n as f32),
                picture: size,
                pixels_per_unit: sheet.pixels_per_unit.max(1e-3),
                pivot: sprite.pivot,
                border: sprite.border.map(|n| n as f32),
                nearest: sheet.filter == SpriteFilter::Point,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use voxear_render::{SpriteAnimator, SpriteAnimatorState, SpriteClock};

    use super::*;

    #[test]
    fn an_animator_starts_holds_its_frame_when_stopped_carries_on_and_restarts() {
        let mut world = World::new();
        let book = voxear_render::Flipbook { frames: 4, fps: 10.0, ..voxear_render::Flipbook::default() };
        let flag = world.spawn((SpriteAnimator { flipbook: book, ..SpriteAnimator::default() },));
        let frame = |world: &World| {
            let animator = world.get::<SpriteAnimator>(flag).unwrap();
            let state = world.get::<SpriteAnimatorState>(flag).unwrap();
            state.frame(animator, *world.resource::<SpriteClock>().unwrap(), 0.0, 0)
        };
        animate(&mut world, 1.0);
        assert_eq!(frame(&world), 0, "it starts on its first frame when it first plays");
        animate(&mut world, 0.21);
        assert_eq!(frame(&world), 2);
        world.get_mut::<SpriteAnimator>(flag).unwrap().playing = false;
        animate(&mut world, 0.05);
        animate(&mut world, 0.5);
        assert_eq!(frame(&world), 2, "stopped, it holds");
        world.get_mut::<SpriteAnimator>(flag).unwrap().playing = true;
        animate(&mut world, 0.0);
        animate(&mut world, 0.11);
        assert_eq!(frame(&world), 3, "played again, it carries on");
        world.get_mut::<SpriteAnimator>(flag).unwrap().restart = true;
        animate(&mut world, 0.01);
        assert_eq!(frame(&world), 0, "restarted");
        assert!(!world.get::<SpriteAnimator>(flag).unwrap().restart, "the request is cleared");
        world.remove::<SpriteAnimator>(flag);
        animate(&mut world, 0.01);
        assert!(!world.has::<SpriteAnimatorState>(flag));
    }
}
