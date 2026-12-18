//! The 2D components' rows: a Sprite Renderer, a Grid, a Tilemap, a Tilemap
//! Collider 2D, a 2D Light, a Shadow Caster 2D and a Pixel Perfect Camera.
//! A Sprite Renderer's sprite is picked from the project's pictures and the
//! sprites cut from its sheets; a tilemap's cells are painted in the Scene
//! view (see `tile_brush`).

use voxear_assets::AssetKind;
use voxear_ecs::{Entity, World};
use voxear_engine::{
    Game,
    two_d::{
        pixel_camera::PixelPerfectCamera,
        sheets::SpriteSheet,
        tilemaps::{Grid, TileMerge, Tilemap, TilemapCollider2D},
    },
};
use voxear_render::{
    FlipbookMode, Light2D, Light2DKind, ShadowCaster2D, SpriteAnimator, SpriteDrawMode, SpriteRef, SpriteRenderer,
};

use crate::fields::Pick;
use crate::props::{Part, Prop, Value};

/// A value one of the 2D components shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TwoDField {
    Sprite,
    SpriteColor,
    SpriteAlpha,
    FlipX,
    FlipY,
    SortingLayer,
    Order,
    DrawMode,
    Size,
    Lit,
    Frames,
    Fps,
    Speed,
    PlayMode,
    Playing,
    RandomStart,
    Ripple,
    Wind,
    CellSize,
    MapColor,
    MapAlpha,
    MapSortingLayer,
    MapOrder,
    MapLit,
    MapCells,
    /// The Scene view's tile brush: what it does, and the tile it paints.
    BrushMode,
    BrushTile,
    Merge,
    Friction,
    Bounciness,
    Trigger,
    LightKind,
    LightColor,
    Intensity,
    InnerRadius,
    OuterRadius,
    InnerAngle,
    OuterAngle,
    LightPoints,
    Falloff,
    Height,
    Shadows,
    CasterPoints,
    SelfShadows,
    PixelsPerUnit,
    Reference,
    Upscale,
    Snap,
}

use TwoDField as F;

/// The component a row is of.
pub fn part(field: TwoDField) -> Part {
    match field {
        F::Sprite
        | F::SpriteColor
        | F::SpriteAlpha
        | F::FlipX
        | F::FlipY
        | F::SortingLayer
        | F::Order
        | F::DrawMode
        | F::Size
        | F::Lit => Part::SpriteRenderer,
        F::CellSize => Part::Grid,
        F::MapColor
        | F::MapAlpha
        | F::MapSortingLayer
        | F::MapOrder
        | F::MapLit
        | F::MapCells
        | F::BrushMode
        | F::BrushTile => Part::Tilemap,
        F::Merge | F::Friction | F::Bounciness | F::Trigger => Part::TilemapCollider2D,
        F::LightKind
        | F::LightColor
        | F::Intensity
        | F::InnerRadius
        | F::OuterRadius
        | F::InnerAngle
        | F::OuterAngle
        | F::LightPoints
        | F::Falloff
        | F::Height
        | F::Shadows => Part::Light2D,
        F::CasterPoints | F::SelfShadows => Part::ShadowCaster2D,
        F::Frames | F::Fps | F::Speed | F::PlayMode | F::Playing | F::RandomStart | F::Ripple | F::Wind => {
            Part::SpriteAnimator
        }
        F::PixelsPerUnit | F::Reference | F::Upscale | F::Snap => Part::PixelPerfectCamera,
    }
}

/// The rows of a 2D part, those a kind of light has none of left out.
pub fn props(world: &World, entity: Entity, part: &Part) -> Vec<Prop> {
    let rows: Vec<TwoDField> = match part {
        Part::SpriteRenderer => {
            let mode = world.get::<SpriteRenderer>(entity).map_or(SpriteDrawMode::Simple, |drawn| drawn.draw_mode);
            let mut rows = vec![F::Sprite, F::SpriteColor, F::SpriteAlpha, F::FlipX, F::FlipY, F::DrawMode];
            if mode != SpriteDrawMode::Simple {
                rows.push(F::Size);
            }
            rows.extend([F::SortingLayer, F::Order, F::Lit]);
            rows
        }
        Part::Grid => vec![F::CellSize],
        Part::Tilemap => vec![
            F::BrushMode,
            F::BrushTile,
            F::MapCells,
            F::MapColor,
            F::MapAlpha,
            F::MapSortingLayer,
            F::MapOrder,
            F::MapLit,
        ],
        Part::TilemapCollider2D => vec![F::Merge, F::Friction, F::Bounciness, F::Trigger],
        Part::Light2D => {
            let kind = world.get::<Light2D>(entity).map_or(Light2DKind::Point, |light| light.kind);
            let mut rows = vec![F::LightKind, F::LightColor, F::Intensity];
            match kind {
                Light2DKind::Global => {}
                Light2DKind::Point => rows.extend([F::InnerRadius, F::OuterRadius]),
                Light2DKind::Spot => rows.extend([F::InnerRadius, F::OuterRadius, F::InnerAngle, F::OuterAngle]),
                Light2DKind::Freeform => rows.extend([F::LightPoints, F::Falloff]),
            }
            if kind != Light2DKind::Global {
                rows.extend([F::Height, F::Shadows]);
            }
            rows
        }
        Part::ShadowCaster2D => vec![F::CasterPoints, F::SelfShadows],
        Part::SpriteAnimator => {
            vec![F::Frames, F::Fps, F::Speed, F::PlayMode, F::Playing, F::RandomStart, F::Ripple, F::Wind]
        }
        Part::PixelPerfectCamera => vec![F::PixelsPerUnit, F::Reference, F::Upscale, F::Snap],
        _ => Vec::new(),
    };
    rows.into_iter().map(Prop::TwoD).collect()
}

pub fn label(field: TwoDField) -> String {
    match field {
        F::Sprite => "Sprite",
        F::SpriteColor | F::MapColor | F::LightColor => "Color",
        F::SpriteAlpha | F::MapAlpha => "Alpha",
        F::FlipX => "Flip X",
        F::FlipY => "Flip Y",
        F::SortingLayer | F::MapSortingLayer => "Sorting Layer",
        F::Order | F::MapOrder => "Order in Layer",
        F::DrawMode => "Draw Mode",
        F::Size => "Size",
        F::Lit | F::MapLit => "Lit",
        F::CellSize => "Cell Size",
        F::MapCells => "Cells",
        F::BrushMode => "Brush",
        F::BrushTile => "Tile",
        F::Merge => "Merge",
        F::Friction => "Friction",
        F::Bounciness => "Bounciness",
        F::Trigger => "Is Trigger",
        F::LightKind => "Light Type",
        F::Intensity => "Intensity",
        F::InnerRadius => "Inner Radius",
        F::OuterRadius => "Outer Radius",
        F::InnerAngle => "Inner Angle",
        F::OuterAngle => "Outer Angle",
        F::LightPoints | F::CasterPoints => "Shape",
        F::Falloff => "Falloff",
        F::Height => "Height",
        F::Shadows => "Shadow Strength",
        F::SelfShadows => "Self Shadows",
        F::PixelsPerUnit => "Pixels Per Unit",
        F::Reference => "Reference Resolution",
        F::Upscale => "Upscale",
        F::Snap => "Pixel Snapping",
        F::Frames => "Frames",
        F::Fps => "FPS",
        F::Speed => "Speed",
        F::PlayMode => "Play Mode",
        F::Playing => "Playing",
        F::RandomStart => "Random Start",
        F::Ripple => "Ripple",
        F::Wind => "Wind",
    }
    .to_string()
}

pub fn tooltip(field: TwoDField) -> &'static str {
    match field {
        F::Sprite => "The picture drawn whole, or a sprite cut from a sprite sheet.",
        F::SpriteColor | F::MapColor => "Multiplies the colours drawn.",
        F::SpriteAlpha | F::MapAlpha => "How much shows: 0 clear, 1 solid.",
        F::FlipX => "Mirrors it left to right.",
        F::FlipY => "Mirrors it top to bottom.",
        F::SortingLayer | F::MapSortingLayer => "Later layers are drawn over earlier ones.",
        F::Order | F::MapOrder => "Within its layer, higher is drawn over lower.",
        F::DrawMode => {
            "Simple draws it at its own size; Sliced keeps its corners and stretches the rest; Tiled repeats it."
        }
        F::Size => "How large it is drawn, Sliced or Tiled.",
        F::Lit | F::MapLit => "Takes the light of 2D lights. Off, it shows its colours as they are.",
        F::CellSize => "How large a cell is, for the tilemaps on this Obj and under it.",
        F::MapCells => "How many cells hold a tile.",
        F::BrushMode => {
            "Paints the selected tilemap in the Scene view: Paint and Erase cell by cell, Box between two corners, Fill a joined patch, Pick takes a cell's tile. Shift erases."
        }
        F::BrushTile => "The tile the brush paints.",
        F::Merge => "Boxes merge cells into as few boxes as fit; Outline goes round them, smooth to slide along.",
        F::Friction => "How much what touches it grips: 0 for ice.",
        F::Bounciness => "How much what hits it bounces back.",
        F::Trigger => "Tells what enters its cells, stopping nothing.",
        F::LightKind => {
            "Global lights everything alike; Point is round; Spot is a cone along the Obj's X; Freeform fills a shape."
        }
        F::LightColor => "The light's colour.",
        F::Intensity => "How bright it is.",
        F::InnerRadius => "Full brightness out to here.",
        F::OuterRadius => "No light past here.",
        F::InnerAngle => "Full brightness within this angle across the cone.",
        F::OuterAngle => "No light past this angle across the cone.",
        F::LightPoints => "The shape's corners about the Obj. Edit them with the light's handles in the Scene view.",
        F::CasterPoints => {
            "The outline's corners about the Obj; none takes the sprite's. Edit them with its handles in the Scene view."
        }
        F::Falloff => "How far in from its edge it fades up to full.",
        F::Height => "How far in front of the sprites it stands, for normal maps: low lights rake across them.",
        F::Shadows => "How dark shadow casters' shadows are: 0 casts none.",
        F::SelfShadows => "Shades its own sprite where its outline is turned from a light.",
        F::PixelsPerUnit => "How many of the art's pixels make a metre.",
        F::Reference => "How many of the art's pixels the screen is made to show, across and up.",
        F::Upscale => "Draws the scene at the art's own pixels and enlarges it, so turned sprites keep square pixels.",
        F::Snap => "With Upscale, moves the camera by whole art pixels so nothing crawls as it glides.",
        F::Frames => {
            "How many frames: the Sprite Renderer's sprite and those after it in its sheet, or a picture's columns."
        }
        F::Fps => "Frames a second at speed 1.",
        F::Speed => "Multiplies the frames a second: 0 holds it, 2 plays twice as fast.",
        F::PlayMode => "Loop goes round; Once stops on the last frame; Ping-Pong goes to the last and back.",
        F::Playing => "Off, it holds the frame it is on.",
        F::RandomStart => "Starts at a frame of its own, so many of them never play in step.",
        F::Ripple => "Seconds later it plays for each metre along X, so a field of them shows a wave going across.",
        F::Wind => "How much the level's wind hurries it: at 1, a wind of strength 1 plays it twice as fast.",
    }
}

pub fn key(field: TwoDField) -> &'static str {
    match field {
        F::Sprite => "sprite",
        F::SpriteColor | F::SpriteAlpha | F::MapColor | F::MapAlpha | F::LightColor => "color",
        F::FlipX => "flip_x",
        F::FlipY => "flip_y",
        F::SortingLayer | F::MapSortingLayer => "sorting_layer",
        F::Order | F::MapOrder => "order",
        F::DrawMode => "draw_mode",
        F::Size => "size",
        F::Lit | F::MapLit => "lit",
        F::CellSize => "cell_size",
        F::MapCells => "cells",
        F::BrushMode => "brush",
        F::BrushTile => "brush_tile",
        F::Merge => "merge",
        F::Friction => "friction",
        F::Bounciness => "bounciness",
        F::Trigger => "trigger",
        F::LightKind => "kind",
        F::Intensity => "intensity",
        F::InnerRadius => "inner_radius",
        F::OuterRadius => "outer_radius",
        F::InnerAngle => "inner_angle",
        F::OuterAngle => "outer_angle",
        F::LightPoints | F::CasterPoints => "points",
        F::Falloff => "falloff",
        F::Height => "height",
        F::Shadows => "shadows",
        F::SelfShadows => "self_shadows",
        F::PixelsPerUnit => "pixels_per_unit",
        F::Reference => "reference",
        F::Upscale => "upscale",
        F::Snap => "snap",
        F::Frames => "frames",
        F::Fps => "fps",
        F::Speed => "speed",
        F::PlayMode => "mode",
        F::Playing => "playing",
        F::RandomStart => "random_start",
        F::Ripple => "ripple",
        F::Wind => "wind",
    }
}

pub fn unit(field: TwoDField) -> Option<&'static str> {
    match field {
        F::Size | F::CellSize | F::InnerRadius | F::OuterRadius | F::Falloff | F::Height => Some("m"),
        F::InnerAngle | F::OuterAngle => Some("°"),
        F::Reference => Some("px"),
        F::Ripple => Some("s/m"),
        _ => None,
    }
}

/// Whether a row picks an asset.
pub fn picks(field: TwoDField) -> bool {
    matches!(field, F::Sprite | F::BrushTile)
}

fn choice<T: Copy + PartialEq>(now: T, all: &[T], label: fn(T) -> &'static str) -> Value {
    let at = all.iter().position(|one| *one == now).unwrap_or(0);
    Value::Choice(at, all.iter().map(|one| label(*one).to_string()).collect())
}

/// A colour's red, green and blue as the Inspector picks them, in sRGB.
fn shown(linear: [f32; 4]) -> Value {
    Value::Color(voxear_engine::srgb([linear[0], linear[1], linear[2]]))
}

fn taken(srgb: [f32; 3], alpha: f32) -> [f32; 4] {
    let [r, g, b] = voxear_engine::linear(srgb.map(|channel| channel.clamp(0.0, 1.0)));
    [r, g, b, alpha]
}

/// What a sprite is called in its picker: its picture's path, or its
/// sheet's and its own name.
pub fn sprite_label(game: &Game, sprite: SpriteRef) -> String {
    match sprite {
        SpriteRef::None => "None".into(),
        SpriteRef::Picture(guid) => crate::props::guid_label(game, Some(guid)),
        SpriteRef::Sheet { sheet, id } => {
            let path = crate::props::guid_label(game, Some(sheet));
            let name = read_sheet(game, sheet)
                .and_then(|read| read.sprites.into_iter().find(|sprite| sprite.id == id).map(|sprite| sprite.name))
                .unwrap_or_else(|| id.to_string());
            format!("{path}#{name}")
        }
    }
}

fn read_sheet(game: &Game, sheet: voxear_assets::AssetGuid) -> Option<SpriteSheet> {
    let entry = game.content.db().get(sheet)?;
    let text = std::fs::read_to_string(game.content.db().file(&entry.path)).ok()?;
    SpriteSheet::from_toml(&text).ok()
}

/// The sprites a Sprite Renderer may draw: none, each of the project's
/// pictures whole, and each sprite cut from its sheets.
pub fn choices(game: &Game, field: TwoDField) -> Vec<(String, Pick)> {
    if field == F::BrushTile {
        return crate::fields::assets_of(game, Some(AssetKind::Tile));
    }
    let mut found = vec![("None".to_string(), Pick::Asset(None))];
    let mut sheets: Vec<_> =
        game.content.db().entries().filter(|e| e.kind == AssetKind::SpriteSheet).cloned().collect();
    sheets.sort_by(|a, b| a.path.cmp(&b.path));
    for entry in sheets {
        let Some(sheet) = read_sheet(game, entry.guid) else { continue };
        for sprite in sheet.sprites {
            let label = format!("{}#{}", entry.path, sprite.name);
            found.push((label, Pick::Asset(Some(format!("{}#{}", entry.guid, sprite.id)))));
        }
    }
    found.extend(crate::fields::assets_of(game, Some(AssetKind::Texture)).into_iter().skip(1));
    found
}

/// The sprite a picker's choice names: a picture by its path or GUID, or a
/// sheet's sprite as `sheet#id`.
pub fn picked_sprite(game: &Game, choice: Option<&String>) -> Option<SpriteRef> {
    let Some(choice) = choice else { return Some(SpriteRef::None) };
    let (asset, id) = match choice.split_once('#') {
        Some((asset, id)) => (asset, Some(id.parse::<u32>().ok()?)),
        None => (choice.as_str(), None),
    };
    let guid = game.content.parse(asset).ok()?.guid()?;
    Some(match id {
        Some(id) => SpriteRef::Sheet { sheet: guid, id },
        None => SpriteRef::Picture(guid),
    })
}

pub fn pick(game: &mut Game, entity: Entity, field: TwoDField, choice: &Pick) -> bool {
    if let (F::BrushTile, Pick::Asset(choice)) = (field, choice) {
        let tile = choice.as_ref().and_then(|path| game.content.parse(path).ok()?.guid());
        crate::tile_brush::ui_mut(&mut game.engine.world).tile = tile;
        return true;
    }
    let (F::Sprite, Pick::Asset(choice)) = (field, choice) else { return false };
    let Some(sprite) = picked_sprite(game, choice.as_ref()) else { return false };
    let Some(drawn) = game.engine.world.get_mut::<SpriteRenderer>(entity) else { return false };
    let changed = drawn.sprite != sprite;
    drawn.sprite = sprite;
    changed
}

pub fn get(game: &Game, entity: Entity, field: TwoDField) -> Option<Value> {
    let world = &game.engine.world;
    Some(match part(field) {
        Part::SpriteRenderer => {
            let d = world.get::<SpriteRenderer>(entity)?;
            match field {
                F::Sprite => Value::Asset(sprite_label(game, d.sprite)),
                F::SpriteColor => shown(d.color),
                F::SpriteAlpha => Value::Number(d.color[3]),
                F::FlipX => Value::Toggle(d.flip_x),
                F::FlipY => Value::Toggle(d.flip_y),
                F::SortingLayer => Value::Whole(i64::from(d.sorting_layer)),
                F::Order => Value::Whole(i64::from(d.order)),
                F::DrawMode => choice(d.draw_mode, &SpriteDrawMode::ALL, SpriteDrawMode::label),
                F::Size => Value::Vector(d.size.to_vec()),
                _ => Value::Toggle(d.lit),
            }
        }
        Part::Grid => Value::Vector(world.get::<Grid>(entity)?.cell_size.to_vec()),
        Part::Tilemap => {
            let map = world.get::<Tilemap>(entity)?;
            let brush = crate::tile_brush::ui(world);
            match field {
                F::BrushMode => {
                    choice(brush.mode, &crate::tile_brush::TileBrushMode::ALL, crate::tile_brush::TileBrushMode::label)
                }
                F::BrushTile => Value::Asset(crate::props::guid_label(game, brush.tile)),
                F::MapCells => Value::Fixed(map.cells.count().to_string()),
                F::MapColor => shown(map.color),
                F::MapAlpha => Value::Number(map.color[3]),
                F::MapSortingLayer => Value::Whole(i64::from(map.sorting_layer)),
                F::MapOrder => Value::Whole(i64::from(map.order)),
                _ => Value::Toggle(map.lit),
            }
        }
        Part::TilemapCollider2D => {
            let c = world.get::<TilemapCollider2D>(entity)?;
            match field {
                F::Merge => choice(c.merge, &TileMerge::ALL, TileMerge::label),
                F::Friction => Value::Number(c.friction),
                F::Bounciness => Value::Number(c.bounciness),
                _ => Value::Toggle(c.trigger),
            }
        }
        Part::Light2D => {
            let l = world.get::<Light2D>(entity)?;
            match field {
                F::LightKind => choice(l.kind, &Light2DKind::ALL, Light2DKind::label),
                F::LightColor => Value::Color(voxear_engine::srgb(l.color)),
                F::Intensity => Value::Number(l.intensity),
                F::InnerRadius => Value::Number(l.inner_radius),
                F::OuterRadius => Value::Number(l.outer_radius),
                F::InnerAngle => Value::Number(l.inner_angle),
                F::OuterAngle => Value::Number(l.outer_angle),
                F::LightPoints => Value::Fixed(corners(l.shape().len())),
                F::Falloff => Value::Number(l.falloff),
                F::Height => Value::Number(l.height),
                _ => Value::Number(l.shadows),
            }
        }
        Part::ShadowCaster2D => {
            let c = world.get::<ShadowCaster2D>(entity)?;
            match field {
                F::CasterPoints if c.points.is_empty() => Value::Fixed("Its sprite's".into()),
                F::CasterPoints => Value::Fixed(corners(c.points.len())),
                _ => Value::Toggle(c.self_shadows),
            }
        }
        Part::SpriteAnimator => {
            let a = world.get::<SpriteAnimator>(entity)?;
            let book = a.flipbook;
            match field {
                F::Frames => Value::Whole(i64::from(book.frames)),
                F::Fps => Value::Number(book.fps),
                F::Speed => Value::Number(book.speed),
                F::PlayMode => choice(book.mode, &FlipbookMode::ALL, FlipbookMode::label),
                F::Playing => Value::Toggle(a.playing),
                F::RandomStart => Value::Toggle(book.random_start),
                F::Ripple => Value::Number(book.ripple),
                _ => Value::Number(book.wind),
            }
        }
        Part::PixelPerfectCamera => {
            let p = world.get::<PixelPerfectCamera>(entity)?;
            match field {
                F::PixelsPerUnit => Value::Number(p.pixels_per_unit),
                F::Reference => Value::Vector(p.reference.map(|n| n as f32).to_vec()),
                F::Upscale => Value::Toggle(p.upscale),
                _ => Value::Toggle(p.snap),
            }
        }
        _ => return None,
    })
}

fn corners(count: usize) -> String {
    format!("{count} corners")
}

fn whole(value: &Value) -> Option<i32> {
    match value {
        Value::Whole(n) => Some((*n).clamp(-100_000, 100_000) as i32),
        Value::Number(n) if n.is_finite() => Some(n.round().clamp(-100_000.0, 100_000.0) as i32),
        _ => None,
    }
}

fn pair(value: &Value, low: f32, high: f32) -> Option<[f32; 2]> {
    match value {
        Value::Vector(numbers) if numbers.len() >= 2 && numbers.iter().all(|n| n.is_finite()) => {
            Some([numbers[0].clamp(low, high), numbers[1].clamp(low, high)])
        }
        _ => None,
    }
}

pub fn set(game: &mut Game, entity: Entity, field: TwoDField, value: Value) -> bool {
    let world = &mut game.engine.world;
    let number = |value: &Value, low: f32, high: f32| match value {
        Value::Number(n) if n.is_finite() => Some(n.clamp(low, high)),
        _ => None,
    };
    let done: Option<()> = (|| match part(field) {
        Part::SpriteRenderer => {
            let d = world.get_mut::<SpriteRenderer>(entity)?;
            match (field, &value) {
                (F::SpriteColor, Value::Color(c)) => d.color = taken(*c, d.color[3]),
                (F::SpriteAlpha, _) => d.color[3] = number(&value, 0.0, 1.0)?,
                (F::FlipX, Value::Toggle(on)) => d.flip_x = *on,
                (F::FlipY, Value::Toggle(on)) => d.flip_y = *on,
                (F::SortingLayer, _) => d.sorting_layer = whole(&value)?,
                (F::Order, _) => d.order = whole(&value)?,
                (F::DrawMode, Value::Choice(at, _)) => d.draw_mode = *SpriteDrawMode::ALL.get(*at)?,
                (F::Size, _) => d.size = pair(&value, 0.0, 10_000.0)?,
                (F::Lit, Value::Toggle(on)) => d.lit = *on,
                _ => return None,
            }
            Some(())
        }
        Part::Grid => {
            world.get_mut::<Grid>(entity)?.cell_size = pair(&value, 0.001, 10_000.0)?;
            Some(())
        }
        Part::Tilemap if field == F::BrushMode => {
            let Value::Choice(at, _) = value else { return None };
            let mode = *crate::tile_brush::TileBrushMode::ALL.get(at)?;
            crate::tile_brush::ui_mut(world).mode = mode;
            Some(())
        }
        Part::Tilemap => {
            let map = world.get_mut::<Tilemap>(entity)?;
            match (field, &value) {
                (F::MapColor, Value::Color(c)) => map.color = taken(*c, map.color[3]),
                (F::MapAlpha, _) => map.color[3] = number(&value, 0.0, 1.0)?,
                (F::MapSortingLayer, _) => map.sorting_layer = whole(&value)?,
                (F::MapOrder, _) => map.order = whole(&value)?,
                (F::MapLit, Value::Toggle(on)) => map.lit = *on,
                _ => return None,
            }
            map.revision = voxear_engine::two_d::tilemaps::fresh();
            Some(())
        }
        Part::TilemapCollider2D => {
            let c = world.get_mut::<TilemapCollider2D>(entity)?;
            match (field, &value) {
                (F::Merge, Value::Choice(at, _)) => c.merge = *TileMerge::ALL.get(*at)?,
                (F::Friction, _) => c.friction = number(&value, 0.0, 100.0)?,
                (F::Bounciness, _) => c.bounciness = number(&value, 0.0, 1.0)?,
                (F::Trigger, Value::Toggle(on)) => c.trigger = *on,
                _ => return None,
            }
            Some(())
        }
        Part::Light2D => {
            let l = world.get_mut::<Light2D>(entity)?;
            match (field, &value) {
                (F::LightKind, Value::Choice(at, _)) => l.kind = *Light2DKind::ALL.get(*at)?,
                (F::LightColor, Value::Color(c)) => l.color = voxear_engine::linear(c.map(|c| c.clamp(0.0, 1.0))),
                (F::Intensity, _) => l.intensity = number(&value, 0.0, 1000.0)?,
                (F::InnerRadius, _) => {
                    l.inner_radius = number(&value, 0.0, 10_000.0)?;
                    l.outer_radius = l.outer_radius.max(l.inner_radius);
                }
                (F::OuterRadius, _) => {
                    l.outer_radius = number(&value, 0.0, 10_000.0)?;
                    l.inner_radius = l.inner_radius.min(l.outer_radius);
                }
                (F::InnerAngle, _) => {
                    l.inner_angle = number(&value, 0.0, 360.0)?;
                    l.outer_angle = l.outer_angle.max(l.inner_angle);
                }
                (F::OuterAngle, _) => {
                    l.outer_angle = number(&value, 0.0, 360.0)?;
                    l.inner_angle = l.inner_angle.min(l.outer_angle);
                }
                (F::Falloff, _) => l.falloff = number(&value, 0.0, 10_000.0)?,
                (F::Height, _) => l.height = number(&value, 0.0, 10_000.0)?,
                (F::Shadows, _) => l.shadows = number(&value, 0.0, 1.0)?,
                _ => return None,
            }
            Some(())
        }
        Part::ShadowCaster2D => match (field, &value) {
            (F::SelfShadows, Value::Toggle(on)) => {
                world.get_mut::<ShadowCaster2D>(entity)?.self_shadows = *on;
                Some(())
            }
            _ => None,
        },
        Part::SpriteAnimator => {
            let a = world.get_mut::<SpriteAnimator>(entity)?;
            let book = &mut a.flipbook;
            match (field, &value) {
                (F::Frames, _) => book.frames = whole(&value)?.clamp(1, 1024) as u32,
                (F::Fps, _) => book.fps = number(&value, 0.0, 1000.0)?,
                (F::Speed, _) => book.speed = number(&value, 0.0, 100.0)?,
                (F::PlayMode, Value::Choice(at, _)) => book.mode = *FlipbookMode::ALL.get(*at)?,
                (F::Playing, Value::Toggle(on)) => a.playing = *on,
                (F::RandomStart, Value::Toggle(on)) => book.random_start = *on,
                (F::Ripple, _) => book.ripple = number(&value, -100.0, 100.0)?,
                (F::Wind, _) => book.wind = number(&value, 0.0, 100.0)?,
                _ => return None,
            }
            Some(())
        }
        Part::PixelPerfectCamera => {
            let p = world.get_mut::<PixelPerfectCamera>(entity)?;
            match (field, &value) {
                (F::PixelsPerUnit, _) => p.pixels_per_unit = number(&value, 0.01, 10_000.0)?,
                (F::Reference, _) => p.reference = pair(&value, 1.0, 16_384.0)?.map(|n| n.round() as u32),
                (F::Upscale, Value::Toggle(on)) => p.upscale = *on,
                (F::Snap, Value::Toggle(on)) => p.snap = *on,
                _ => return None,
            }
            Some(())
        }
        _ => None,
    })();
    done.is_some()
}

pub fn add(world: &mut World, entity: Entity, part: &Part) {
    match part {
        Part::SpriteRenderer => drop(world.insert(entity, SpriteRenderer::default())),
        Part::Grid => drop(world.insert(entity, Grid::default())),
        Part::Tilemap => drop(world.insert(entity, Tilemap::default())),
        Part::TilemapCollider2D => drop(world.insert(entity, TilemapCollider2D::default())),
        Part::Light2D => drop(world.insert(entity, Light2D::default())),
        Part::ShadowCaster2D => drop(world.insert(entity, ShadowCaster2D::default())),
        Part::SpriteAnimator => drop(world.insert(entity, SpriteAnimator::default())),
        Part::PixelPerfectCamera => drop(world.insert(entity, PixelPerfectCamera::default())),
        _ => {}
    }
}

pub fn remove(world: &mut World, entity: Entity, part: &Part) {
    match part {
        Part::SpriteRenderer => drop(world.remove::<SpriteRenderer>(entity)),
        Part::Grid => drop(world.remove::<Grid>(entity)),
        Part::Tilemap => drop(world.remove::<Tilemap>(entity)),
        Part::TilemapCollider2D => drop(world.remove::<TilemapCollider2D>(entity)),
        Part::Light2D => drop(world.remove::<Light2D>(entity)),
        Part::ShadowCaster2D => drop(world.remove::<ShadowCaster2D>(entity)),
        Part::SpriteAnimator => drop(world.remove::<SpriteAnimator>(entity)),
        Part::PixelPerfectCamera => drop(world.remove::<PixelPerfectCamera>(entity)),
        _ => {}
    }
}

/// Adds the 2D parts `entity` has.
pub fn parts(world: &World, entity: Entity, parts: &mut Vec<Part>) {
    let has = [
        (world.has::<SpriteRenderer>(entity), Part::SpriteRenderer),
        (world.has::<SpriteAnimator>(entity), Part::SpriteAnimator),
        (world.has::<Grid>(entity), Part::Grid),
        (world.has::<Tilemap>(entity), Part::Tilemap),
        (world.has::<TilemapCollider2D>(entity), Part::TilemapCollider2D),
        (world.has::<Light2D>(entity), Part::Light2D),
        (world.has::<ShadowCaster2D>(entity), Part::ShadowCaster2D),
        (world.has::<PixelPerfectCamera>(entity), Part::PixelPerfectCamera),
    ];
    parts.extend(has.into_iter().filter(|(has, _)| *has).map(|(_, part)| part));
}

#[cfg(test)]
mod tests {
    use voxear_scene::Transform;

    use super::*;

    #[test]
    fn a_light_shows_the_rows_its_kind_has() {
        let mut world = World::new();
        let lamp = world.spawn((Transform::default(), Light2D::default()));
        let rows = props(&world, lamp, &Part::Light2D);
        assert!(rows.contains(&Prop::TwoD(F::OuterRadius)) && !rows.contains(&Prop::TwoD(F::OuterAngle)));
        world.get_mut::<Light2D>(lamp).unwrap().kind = Light2DKind::Global;
        assert_eq!(props(&world, lamp, &Part::Light2D).len(), 3, "kind, colour and intensity");
        let mut found = Vec::new();
        parts(&world, lamp, &mut found);
        assert_eq!(found, [Part::Light2D]);
    }
}
