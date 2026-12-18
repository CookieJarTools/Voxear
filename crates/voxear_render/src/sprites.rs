//! 2D: sprites, the tiles of tilemaps, 2D lights and their shadows, drawn
//! as flat quads in the XY plane in one go (`shaders/sprites.slang`).
//!
//! A [`SpriteRenderer`] draws a sprite: a picture, or a part of a sheet of
//! them, which the engine looks up and lists in [`SpritePictures`]. A
//! sliced one is drawn as nine quads, its corners kept their size and its
//! sides and middle stretched. A tilemap's quads come ready made from the
//! engine in its [`TileQuads`], a list for each chunk of cells, which are
//! drawn where the chunk can be seen.
//!
//! Every quad is drawn in the order of its sorting layer, then its order in
//! the layer, then the farthest first, after the opaque passes and the
//! sky, tested against the depth so a 3D wall hides a sprite behind it.
//!
//! With a [`Light2D`] in the level, lit quads show only the light the 2D
//! lights cast on them, through their normal maps, and a light with
//! shadows is cut off by the edges of every [`ShadowCaster2D`] between it
//! and the pixel. With none, every quad shows its own colours.

use std::{collections::HashMap, fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use voxear_assets::AssetGuid;
use voxear_core::math::{Mat4, Vec2, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};

use crate::{
    TextureId,
    gpu::{NO_TEXTURE, Push},
    graph::{FrameGraph, ImageAccess, ImageId},
    passes::{attachment, begin_rendering, bind},
    pipelines::Pipelines,
};

/// The most 2D quads a view draws in a frame; past it the last sorted are
/// left out.
pub const MAX_SPRITES: usize = 65_536;
/// The most 2D lights a view is lit by.
pub const MAX_LIGHTS_2D: usize = 64;
/// The most edges of freeform lights and shadow casters together.
pub const MAX_EDGES_2D: usize = 4096;
/// The most terrains the blended tilemaps of a view draw from, together.
pub const MAX_TERRAINS_2D: usize = 254;

/// A quad lit by 2D lights.
pub const QUAD_LIT: u32 = 1;
/// A quad read pixel by pixel, never smoothed: pixel art.
pub const QUAD_NEAREST: u32 = 2;
/// A tile of the dual grid whose four corners' terrains are blended by
/// noise.
pub const QUAD_BLENDED: u32 = 4;
pub const QUAD_FLIP_X: u32 = 8;
pub const QUAD_FLIP_Y: u32 = 16;

/// No terrain at a blended tile's corner.
pub const NO_TERRAIN: u8 = 255;

/// A sprite as a file or a field names it: a whole picture, or one sprite
/// of a sheet, by the sheet's GUID and the sprite's number in it, which
/// stays the same as others are added, taken out or moved. Written
/// `"<guid>"` or `"<guid>#<number>"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SpriteRef {
    #[default]
    None,
    Picture(AssetGuid),
    Sheet {
        sheet: AssetGuid,
        id: u32,
    },
}

impl SpriteRef {
    pub fn is_none(&self) -> bool {
        *self == Self::None
    }

    /// The asset it names: the picture, or the sheet.
    pub fn asset(self) -> Option<AssetGuid> {
        match self {
            Self::None => None,
            Self::Picture(guid) | Self::Sheet { sheet: guid, .. } => Some(guid),
        }
    }
}

impl fmt::Display for SpriteRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => Ok(()),
            Self::Picture(guid) => write!(f, "{guid}"),
            Self::Sheet { sheet, id } => write!(f, "{sheet}#{id}"),
        }
    }
}

impl FromStr for SpriteRef {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(Self::None);
        }
        let bad = |_| format!("{text} is not a sprite: a picture's GUID, or a sheet's and #number");
        match text.split_once('#') {
            None => text.parse().map(Self::Picture).map_err(bad),
            Some((sheet, id)) => Ok(Self::Sheet {
                sheet: sheet.parse().map_err(bad)?,
                id: id.parse().map_err(|_| format!("{id} is not a sprite's number"))?,
            }),
        }
    }
}

impl TryFrom<String> for SpriteRef {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<SpriteRef> for String {
    fn from(sprite: SpriteRef) -> Self {
        sprite.to_string()
    }
}

/// A sprite as the renderer draws it, looked up by the engine: its picture
/// and normal map, the part of the picture it is, in pixels from the
/// picture's top left, the picture's size, how many pixels make a metre,
/// where its pivot is as a share of its size from its bottom left, its
/// slicing borders in pixels (left, bottom, right, top), and whether it is
/// read pixel by pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteLook {
    pub texture: TextureId,
    pub normal: Option<TextureId>,
    pub rect: [f32; 4],
    pub picture: [f32; 2],
    pub pixels_per_unit: f32,
    pub pivot: [f32; 2],
    pub border: [f32; 4],
    pub nearest: bool,
}

impl SpriteLook {
    /// How large it is drawn, in metres.
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.rect[2], self.rect[3]) / self.pixels_per_unit.max(1e-4)
    }

    /// Its part of the picture as the shader reads it: the corner at its
    /// bottom left and the size, upwards; flipped, from the other side.
    pub fn uv(&self, flip_x: bool, flip_y: bool) -> [f32; 4] {
        let [x, y, w, h] = self.rect;
        let [pw, ph] = [self.picture[0].max(1.0), self.picture[1].max(1.0)];
        let (u0, u1) = (x / pw, (x + w) / pw);
        // Rows count down from the top; the quad's up is the picture's up.
        let (v_bottom, v_top) = ((y + h) / ph, y / ph);
        let (u, du) = if flip_x { (u1, u0 - u1) } else { (u0, u1 - u0) };
        let (v, dv) = if flip_y { (v_top, v_bottom - v_top) } else { (v_bottom, v_top - v_bottom) };
        [u, v, du, dv]
    }
}

/// The sprites the level's renderers and tilemaps draw, as the engine has
/// loaded them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpritePictures(pub HashMap<SpriteRef, SpriteLook>);

/// How a Sprite Renderer draws its sprite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpriteDrawMode {
    /// At its own size, scaled by the Obj.
    #[default]
    Simple,
    /// At `size`, its corners kept as they are and its sides and middle
    /// stretched, by its borders: a panel, a platform of any width.
    Sliced,
    /// At `size`, its middle repeated: a fence, a ladder.
    Tiled,
}

impl SpriteDrawMode {
    pub const ALL: [Self; 3] = [Self::Simple, Self::Sliced, Self::Tiled];

    pub fn label(self) -> &'static str {
        match self {
            Self::Simple => "Simple",
            Self::Sliced => "Sliced",
            Self::Tiled => "Tiled",
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

fn white() -> [f32; 4] {
    [1.0; 4]
}

fn is_white(value: &[f32; 4]) -> bool {
    *value == [1.0; 4]
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

/// Draws a sprite in the XY plane at its Obj, facing -Z.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteRenderer {
    #[serde(skip_serializing_if = "SpriteRef::is_none")]
    pub sprite: SpriteRef,
    /// Multiplies the sprite's colours and alpha.
    #[serde(skip_serializing_if = "is_white")]
    pub color: [f32; 4],
    #[serde(skip_serializing_if = "is_false")]
    pub flip_x: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub flip_y: bool,
    /// The sorting layer it is drawn in, by its place in the project's list
    /// (see [`SortingLayers`]): later layers are drawn over earlier ones.
    #[serde(skip_serializing_if = "is_zero")]
    pub sorting_layer: i32,
    /// Its order in its layer: higher over lower.
    #[serde(skip_serializing_if = "is_zero")]
    pub order: i32,
    pub draw_mode: SpriteDrawMode,
    /// With Sliced or Tiled, how large it is drawn, in metres.
    pub size: [f32; 2],
    /// Takes the light of 2D lights; off, it shows its colours as they are.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub lit: bool,
}

impl Default for SpriteRenderer {
    fn default() -> Self {
        Self {
            sprite: SpriteRef::None,
            color: white(),
            flip_x: false,
            flip_y: false,
            sorting_layer: 0,
            order: 0,
            draw_mode: SpriteDrawMode::Simple,
            size: [1.0, 1.0],
            lit: true,
        }
    }
}

impl Component for SpriteRenderer {}

/// The project's sorting layers' names, the first drawn first; a resource
/// of the world, `["Default"]` unless the project lists its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SortingLayers(pub Vec<String>);

impl Default for SortingLayers {
    fn default() -> Self {
        Self(vec!["Default".into()])
    }
}

/// What kind of 2D light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Light2DKind {
    /// Lights everything alike: the level's ambient light.
    Global,
    /// Round, fading from its inner radius out to its outer.
    #[default]
    Point,
    /// A point light within a cone about its Obj's +X, fading from its
    /// inner angle out to its outer.
    Spot,
    /// Fills a shape of its own, fading in from its edge.
    Freeform,
}

impl Light2DKind {
    pub const ALL: [Self; 4] = [Self::Global, Self::Point, Self::Spot, Self::Freeform];

    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Point => "Point",
            Self::Spot => "Spot",
            Self::Freeform => "Freeform",
        }
    }

    fn index(self) -> u32 {
        match self {
            Self::Global => 0,
            Self::Point => 1,
            Self::Spot => 2,
            Self::Freeform => 3,
        }
    }
}

/// A light for 2D, lighting the lit sprites and tiles of the XY plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Light2D {
    pub kind: Light2DKind,
    /// Its colour, linear from 0 to 1.
    pub color: [f32; 3],
    pub intensity: f32,
    /// Point and spot: full brightness out to the inner radius, none past
    /// the outer, in metres.
    pub inner_radius: f32,
    pub outer_radius: f32,
    /// Spot: full brightness within the inner angle, none past the outer,
    /// both across the whole cone, in degrees.
    pub inner_angle: f32,
    pub outer_angle: f32,
    /// Freeform: its shape's corners about the Obj, in metres, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f32; 2]>,
    /// Freeform: how far in from its edge it fades up to full, in metres.
    pub falloff: f32,
    /// How far in front of the sprites it stands, in metres, for how
    /// normal maps take it: low lights rake across them.
    pub height: f32,
    /// How dark the shadows of shadow casters are, 0 for none to 1 for
    /// black. A global light casts none.
    pub shadows: f32,
}

impl Default for Light2D {
    fn default() -> Self {
        Self {
            kind: Light2DKind::Point,
            color: [1.0, 1.0, 1.0],
            intensity: 1.0,
            inner_radius: 0.5,
            outer_radius: 4.0,
            inner_angle: 30.0,
            outer_angle: 60.0,
            points: Vec::new(),
            falloff: 0.5,
            height: 1.0,
            shadows: 0.0,
        }
    }
}

impl Component for Light2D {}

impl Light2D {
    /// A freeform light's shape when it lists no points: a 2 m square.
    pub const SQUARE: [[f32; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];

    pub fn shape(&self) -> &[[f32; 2]] {
        match self.points.len() {
            0..3 => &Self::SQUARE,
            _ => &self.points,
        }
    }
}

/// Casts shadows from 2D lights: its outline, about its Obj, blocks their
/// light. With no points, the outline is its Obj's sprite's, or a 1 m
/// square.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShadowCaster2D {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f32; 2]>,
    /// Shades its own sprite where its outline is turned from a light.
    #[serde(skip_serializing_if = "is_false")]
    pub self_shadows: bool,
}

impl Component for ShadowCaster2D {}

/// A quad of a tilemap, in the tilemap Obj's own space: its middle and its
/// half sides (turned or mirrored, a rule's tile is drawn by them), its part of its picture (as [`SpriteLook::uv`] gives it), its
/// picture and normal map, its flags (`QUAD_*`), and for a blended tile its
/// corners' terrains (top left, top right, bottom left, bottom right, a
/// byte each, numbered in the tilemap's [`TileQuads::terrains`]) and its
/// display cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileQuad {
    pub center: [f32; 2],
    pub axis_x: [f32; 2],
    pub axis_y: [f32; 2],
    pub uv: [f32; 4],
    pub texture: TextureId,
    pub normal: Option<TextureId>,
    pub flags: u32,
    pub corners: [u8; 4],
    pub cell: [i32; 2],
    /// 0 still, else one more than its flipbook's place in the tilemap's
    /// [`TileQuads::animations`].
    pub animation: u16,
}

/// A terrain a blended tilemap draws from: its plain tile, how rough the
/// edges it makes with others are, 0 smooth to 1 ragged, how many art
/// pixels across its noise's bumps are, and the tile's part of its picture
/// and size in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileTerrain {
    pub texture: TextureId,
    pub uv: [f32; 4],
    pub pixels: [f32; 2],
    pub roughness: f32,
    pub scale: f32,
    /// 0 still, else as a [`TileQuad`]'s: the whole terrain plays at once.
    pub animation: u16,
}

/// A tile's flipbook: how it plays, and each frame's part of its picture.
#[derive(Clone, Debug, PartialEq)]
pub struct TileAnimation {
    pub flipbook: crate::sprite_frames::Flipbook,
    pub uvs: Vec<[f32; 4]>,
}

/// The quads of one chunk of a tilemap's cells, and the box round them in
/// the tilemap's space, low corner then high.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileChunk {
    pub bounds: [[f32; 2]; 2],
    pub quads: Vec<TileQuad>,
}

/// A tilemap ready to draw, made by the engine from its cells and tiles:
/// its chunks' quads, the terrains its blended tiles draw from, lowest
/// priority first, how many art pixels across a cell is, and how it sorts
/// and is tinted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileQuads {
    pub chunks: Vec<TileChunk>,
    pub terrains: Vec<TileTerrain>,
    pub animations: Vec<TileAnimation>,
    pub art_pixels: f32,
    pub color: [f32; 4],
    pub sorting_layer: i32,
    pub order: i32,
    pub lit: bool,
}

impl Component for TileQuads {}

/// A 2D quad as the GPU draws it (`shaders/common.slang`'s `GpuSprite`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuSprite {
    pub center: [f32; 3],
    pub flags: u32,
    pub axis_x: [f32; 2],
    pub axis_y: [f32; 2],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub texture: u32,
    pub normal: u32,
    pub corners: u32,
    pub caster: u32,
    pub extra: [f32; 4],
}

/// A 2D light as the GPU reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuLight2D {
    pub position: [f32; 2],
    pub inner: f32,
    pub outer: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    pub direction: [f32; 2],
    pub cos_inner: f32,
    pub cos_outer: f32,
    pub kind: u32,
    pub shadow: f32,
    pub first_edge: u32,
    pub edge_count: u32,
    pub height: f32,
    pub falloff: f32,
    pub _pad: [f32; 2],
}

/// An edge of a freeform light's shape or a shadow caster's outline.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuEdge2D {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub caster: u32,
    pub _pad: [u32; 3],
}

/// A terrain a blended tile draws from, as the GPU reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuTerrain2D {
    pub texture: u32,
    pub flags: u32,
    pub noise: f32,
    pub scale: f32,
    pub uv: [f32; 4],
    pub pixels: [f32; 2],
    pub _pad: [f32; 2],
}

/// What a view draws in 2D this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gathered2D {
    pub sprites: Vec<GpuSprite>,
    pub lights: Vec<GpuLight2D>,
    pub edges: Vec<GpuEdge2D>,
    /// Where the shadow casters' edges begin among `edges`: those before
    /// are freeform lights' shapes.
    pub first_caster_edge: u32,
    pub terrains: Vec<GpuTerrain2D>,
}

impl Gathered2D {
    /// The pass's numbers: light count, edge count, where casters' edges
    /// begin, and whether 2D lighting is on.
    pub fn push_numbers(&self) -> [u32; 4] {
        let lighting = u32::from(!self.lights.is_empty());
        [self.lights.len() as u32, self.edges.len() as u32, self.first_caster_edge, lighting]
    }
}

fn texture_index(texture: Option<TextureId>) -> u32 {
    texture.map_or(NO_TEXTURE, |texture| texture.0)
}

fn matrix_of(transform: &Transform, at: Option<&WorldTransform>) -> Mat4 {
    at.map_or_else(|| transform.matrix(), |world| world.0)
}

/// A quad in the world from one in `model`'s space, its middle and half
/// sides.
fn placed(model: Mat4, center: Vec2, (across, up): (Vec2, Vec2)) -> ([f32; 3], [f32; 2], [f32; 2]) {
    let middle = model.transform_point3(center.extend(0.0));
    let across = model.transform_vector3(across.extend(0.0));
    let up = model.transform_vector3(up.extend(0.0));
    (middle.into(), across.truncate().into(), up.truncate().into())
}

/// The quads a sprite is drawn as, in its Obj's space: one, or for Sliced
/// nine, or for Tiled as many as its middle repeats; each its middle, half
/// size and part of the picture in pixels (x, y from the top left, w, h).
pub fn sprite_parts(look: &SpriteLook, mode: SpriteDrawMode, size: [f32; 2]) -> Vec<(Vec2, Vec2, [f32; 4])> {
    let natural = look.size();
    let pivot = Vec2::from(look.pivot);
    let [x, y, w, h] = look.rect;
    match mode {
        SpriteDrawMode::Simple => vec![((Vec2::splat(0.5) - pivot) * natural, natural * 0.5, look.rect)],
        SpriteDrawMode::Sliced => {
            let size = Vec2::from(size).max(Vec2::splat(1e-4));
            let ppu = look.pixels_per_unit.max(1e-4);
            let [left, bottom, right, top] = look.border.map(|b| b.max(0.0));
            // Borders in metres, shrunk evenly where the size is smaller than both together.
            let fit = |a: f32, b: f32, room: f32| {
                let both = (a + b) / ppu;
                let scale = if both > room { room / both } else { 1.0 };
                (a / ppu * scale, b / ppu * scale)
            };
            let (l, r) = fit(left, right, size.x);
            let (b, t) = fit(bottom, top, size.y);
            let columns = [
                (0.0, l, x, left),
                (l, size.x - r, x + left, w - left - right),
                (size.x - r, size.x, x + w - right, right),
            ];
            // Rows from the bottom; the picture's rows count down from the top.
            let rows = [
                (0.0, b, y + h - bottom, bottom),
                (b, size.y - t, y + top, h - top - bottom),
                (size.y - t, size.y, y, top),
            ];
            let origin = -pivot * size;
            let mut parts = Vec::with_capacity(9);
            for &(y0, y1, py, ph) in &rows {
                for &(x0, x1, px, pw) in &columns {
                    if x1 - x0 <= 1e-6 || y1 - y0 <= 1e-6 || pw <= 0.0 || ph <= 0.0 {
                        continue;
                    }
                    let middle = origin + Vec2::new((x0 + x1) * 0.5, (y0 + y1) * 0.5);
                    parts.push((middle, Vec2::new(x1 - x0, y1 - y0) * 0.5, [px, py, pw, ph]));
                }
            }
            parts
        }
        SpriteDrawMode::Tiled => {
            let size = Vec2::from(size).max(Vec2::splat(1e-4));
            let origin = -pivot * size;
            let (across, up) = ((size.x / natural.x).ceil() as usize, (size.y / natural.y).ceil() as usize);
            let mut parts = Vec::new();
            for row in 0..up.min(256) {
                for column in 0..across.min(256) {
                    let low = Vec2::new(column as f32, row as f32) * natural;
                    let high = (low + natural).min(size);
                    let share = (high - low) / natural;
                    // A part tile at the far edges shows the part of the picture it covers, from the bottom left.
                    let rect = [x, y + h * (1.0 - share.y), w * share.x, h * share.y];
                    parts.push((origin + (low + high) * 0.5, (high - low) * 0.5, rect));
                }
            }
            parts
        }
    }
}

/// A picture's part `rect` (pixels from the top left) as the shader reads
/// it, flipped as asked.
fn rect_uv(look: &SpriteLook, rect: [f32; 4], flip_x: bool, flip_y: bool) -> [f32; 4] {
    SpriteLook { rect, ..*look }.uv(flip_x, flip_y)
}

/// A quad waiting to be sorted: its sorting layer, order and depth, then
/// the order it was found in.
struct Sorted {
    key: (i32, i32, f32, usize),
    quad: GpuSprite,
}

/// Everything 2D a view sees: the quads of the sprite renderers and the
/// tilemap chunks within `planes` that `sees` lets it see, sorted; the 2D
/// lights; the freeform lights' shapes and the casters' outlines; and the
/// terrains the blended tiles draw from.
pub fn gather(world: &World, planes: &[[f32; 4]; 6], sees: &dyn Fn(Entity) -> bool) -> Gathered2D {
    let mut gathered = Gathered2D::default();
    let in_view =
        |middle: Vec3, reach: f32| planes.iter().all(|p| Vec3::new(p[0], p[1], p[2]).dot(middle) + p[3] >= -reach);
    // Shadow casters, numbered from 1, so their own sprites are not shaded by them.
    let mut caster_of: HashMap<Entity, u32> = HashMap::new();
    let mut caster_edges: Vec<GpuEdge2D> = Vec::new();
    let pictures = world.resource::<SpritePictures>();
    let look_of = |sprite: SpriteRef| pictures.and_then(|pictures| pictures.0.get(&sprite));
    let clock = world.resource::<crate::sprite_frames::SpriteClock>().copied().unwrap_or_default();
    let casters = world.query_ref::<(Entity, &ShadowCaster2D, &Transform, Option<&WorldTransform>)>();
    for (entity, caster, transform, at) in casters.without::<Destroying>() {
        let model = matrix_of(transform, at);
        let outline: Vec<Vec2> = match caster.points.len() {
            3.. => caster.points.iter().map(|&p| Vec2::from(p)).collect(),
            _ => {
                let renderer = world.get::<SpriteRenderer>(entity);
                let look = renderer.and_then(|renderer| look_of(renderer.sprite));
                let (low, high) = match (renderer, look) {
                    (Some(renderer), Some(look)) => {
                        let parts = sprite_parts(look, renderer.draw_mode, renderer.size);
                        let low = parts.iter().map(|(c, h, _)| *c - *h).fold(Vec2::splat(f32::MAX), Vec2::min);
                        let high = parts.iter().map(|(c, h, _)| *c + *h).fold(Vec2::splat(f32::MIN), Vec2::max);
                        (low, high)
                    }
                    _ => (Vec2::splat(-0.5), Vec2::splat(0.5)),
                };
                vec![low, Vec2::new(high.x, low.y), high, Vec2::new(low.x, high.y)]
            }
        };
        let id = caster_of.len() as u32 + 1;
        caster_of.insert(entity, if caster.self_shadows { u32::MAX } else { id });
        for (i, &a) in outline.iter().enumerate() {
            let b = outline[(i + 1) % outline.len()];
            let (a, b) = (model.transform_point3(a.extend(0.0)), model.transform_point3(b.extend(0.0)));
            caster_edges.push(GpuEdge2D { a: a.truncate().into(), b: b.truncate().into(), caster: id, _pad: [0; 3] });
        }
    }
    // The lights, and the freeform ones' shapes first among the edges.
    let lights = world.query_ref::<(Entity, &Light2D, &Transform, Option<&WorldTransform>)>();
    for (entity, light, transform, at) in lights.without::<Destroying>() {
        if gathered.lights.len() >= MAX_LIGHTS_2D || !sees(entity) || light.intensity <= 0.0 {
            continue;
        }
        let model = matrix_of(transform, at);
        let position = model.transform_point3(Vec3::ZERO).truncate();
        let direction = model.transform_vector3(Vec3::X).truncate().normalize_or(Vec2::X);
        let half_cos = |degrees: f32| (degrees.clamp(0.0, 360.0) * 0.5).to_radians().cos();
        let (first_edge, edge_count) = match light.kind {
            Light2DKind::Freeform => {
                let shape = light.shape();
                let first = gathered.edges.len() as u32;
                for (i, &a) in shape.iter().enumerate() {
                    let b = shape[(i + 1) % shape.len()];
                    let a = model.transform_point3(Vec2::from(a).extend(0.0)).truncate();
                    let b = model.transform_point3(Vec2::from(b).extend(0.0)).truncate();
                    gathered.edges.push(GpuEdge2D { a: a.into(), b: b.into(), caster: 0, _pad: [0; 3] });
                }
                (first, shape.len() as u32)
            }
            _ => (0, 0),
        };
        gathered.lights.push(GpuLight2D {
            position: position.into(),
            inner: light.inner_radius.max(0.0),
            outer: light.outer_radius.max(light.inner_radius.max(0.0)),
            color: light.color,
            intensity: light.intensity.max(0.0),
            direction: direction.into(),
            cos_inner: half_cos(light.inner_angle.min(light.outer_angle)),
            cos_outer: half_cos(light.outer_angle),
            kind: light.kind.index(),
            shadow: if light.kind == Light2DKind::Global { 0.0 } else { light.shadows.clamp(0.0, 1.0) },
            first_edge,
            edge_count,
            height: light.height,
            falloff: light.falloff.max(0.0),
            _pad: [0.0; 2],
        });
    }
    gathered.first_caster_edge = gathered.edges.len() as u32;
    let room = MAX_EDGES_2D.saturating_sub(gathered.edges.len());
    gathered.edges.extend(caster_edges.into_iter().take(room));

    let mut sorted: Vec<Sorted> = Vec::new();
    use crate::sprite_frames::{SpriteAnimator, SpriteAnimatorState, frame_look};
    let renderers = world.query_ref::<(
        Entity,
        &SpriteRenderer,
        &Transform,
        Option<&WorldTransform>,
        Option<&SpriteAnimator>,
        Option<&SpriteAnimatorState>,
    )>();
    for (entity, renderer, transform, at, animator, state) in renderers.without::<Destroying>() {
        if !sees(entity) || renderer.color[3] <= 0.0 {
            continue;
        }
        let model = matrix_of(transform, at);
        // An animated sprite's frame, picked from the clock: nothing is written as it plays.
        let framed = match (animator.filter(|animator| !animator.flipbook.is_still()), pictures) {
            (Some(animator), Some(pictures)) => {
                let x = model.w_axis.x;
                let frame = state.copied().unwrap_or_default().frame(animator, clock, x, u64::from(entity.index()));
                frame_look(&pictures.0, renderer.sprite, frame, animator.flipbook.frames)
            }
            _ => look_of(renderer.sprite).copied(),
        };
        let Some(look) = framed.as_ref() else { continue };
        let parts = sprite_parts(look, renderer.draw_mode, renderer.size);
        let reach = parts.iter().map(|(c, h, _)| (c.abs() + h.abs()).length()).fold(0.0, f32::max)
            * model.to_scale_rotation_translation().0.abs().max_element();
        let middle = model.transform_point3(Vec3::ZERO);
        if !in_view(middle, reach) {
            continue;
        }
        let mut flags = QUAD_FLIP_X * u32::from(renderer.flip_x) | QUAD_FLIP_Y * u32::from(renderer.flip_y);
        flags |= QUAD_LIT * u32::from(renderer.lit) | QUAD_NEAREST * u32::from(look.nearest);
        let caster = caster_of.get(&entity).copied().unwrap_or(0);
        for (center, half, rect) in parts {
            // A flipped sprite mirrors about its Obj.
            let center = Vec2::new(
                if renderer.flip_x { -center.x } else { center.x },
                if renderer.flip_y { -center.y } else { center.y },
            );
            let (center, axis_x, axis_y) = placed(model, center, (Vec2::new(half.x, 0.0), Vec2::new(0.0, half.y)));
            let quad = GpuSprite {
                center,
                flags,
                axis_x,
                axis_y,
                uv: rect_uv(look, rect, renderer.flip_x, renderer.flip_y),
                color: renderer.color,
                texture: look.texture.0,
                normal: texture_index(look.normal),
                corners: u32::MAX,
                caster,
                extra: [0.0; 4],
            };
            let key = (renderer.sorting_layer, renderer.order, -middle.z, sorted.len());
            sorted.push(Sorted { key, quad });
        }
    }
    let tilemaps = world.query_ref::<(Entity, &TileQuads, &Transform, Option<&WorldTransform>)>();
    for (entity, tiles, transform, at) in tilemaps.without::<Destroying>() {
        if !sees(entity) || tiles.color[3] <= 0.0 {
            continue;
        }
        let model = matrix_of(transform, at);
        let scale = model.to_scale_rotation_translation().0.abs().max_element();
        // This tilemap's terrains, numbered after those of the tilemaps before it.
        let first_terrain = gathered.terrains.len();
        if first_terrain + tiles.terrains.len() > MAX_TERRAINS_2D {
            continue;
        }
        // A tile's frame now, at a place and for a cell.
        let frame_uv = |animation: u16, x: f32, cell: [i32; 2], uv: [f32; 4]| {
            let Some(played) = usize::from(animation).checked_sub(1).and_then(|at| tiles.animations.get(at)) else {
                return uv;
            };
            let seed = crate::sprite_frames::cell_seed(cell);
            let frame = played.flipbook.frame(clock.time, clock.windy_time, x, seed) as usize;
            played.uvs.get(frame).copied().unwrap_or(uv)
        };
        gathered.terrains.extend(tiles.terrains.iter().map(|terrain| GpuTerrain2D {
            texture: terrain.texture.0,
            flags: QUAD_NEAREST,
            noise: terrain.roughness.clamp(0.0, 1.0),
            scale: terrain.scale.max(1.0),
            uv: frame_uv(terrain.animation, 0.0, [0, 0], terrain.uv),
            pixels: terrain.pixels,
            _pad: [0.0; 2],
        }));
        let caster = caster_of.get(&entity).copied().unwrap_or(0);
        let depth = -model.transform_point3(Vec3::ZERO).z;
        for chunk in &tiles.chunks {
            let [low, high] = chunk.bounds.map(Vec2::from);
            let middle = model.transform_point3(((low + high) * 0.5).extend(0.0));
            if !in_view(middle, (high - low).length() * 0.5 * scale) {
                continue;
            }
            for quad in &chunk.quads {
                let axes = (Vec2::from(quad.axis_x), Vec2::from(quad.axis_y));
                let (center, axis_x, axis_y) = placed(model, Vec2::from(quad.center), axes);
                let lit = if tiles.lit { QUAD_LIT } else { 0 };
                let corners = quad.corners.map(|corner| match corner {
                    NO_TERRAIN => NO_TERRAIN,
                    id => (usize::from(id) + first_terrain).min(254) as u8,
                });
                let gpu = GpuSprite {
                    center,
                    flags: quad.flags | lit,
                    axis_x,
                    axis_y,
                    uv: frame_uv(quad.animation, center[0], quad.cell, quad.uv),
                    color: tiles.color,
                    texture: quad.texture.0,
                    normal: texture_index(quad.normal),
                    corners: u32::from_le_bytes(corners),
                    caster,
                    extra: [quad.cell[0] as f32, quad.cell[1] as f32, tiles.art_pixels, 0.0],
                };
                let key = (tiles.sorting_layer, tiles.order, depth, sorted.len());
                sorted.push(Sorted { key, quad: gpu });
            }
        }
    }
    sorted.sort_by(|a, b| {
        let (a, b) = (a.key, b.key);
        a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)).then(a.3.cmp(&b.3))
    });
    gathered.sprites = sorted.into_iter().take(MAX_SPRITES).map(|sorted| sorted.quad).collect();
    gathered
}

/// **2D**: every quad of `gathered` over `hdr`, after the sky, tested
/// against the depth, in the order they were sorted.
pub(crate) fn record(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    numbers: (u32, [u32; 4]),
    (hdr, depth): (ImageId, ImageId),
    extent: voxear_rhi::vk::Extent2D,
) {
    use voxear_rhi::vk;
    let (count, textures) = numbers;
    if count == 0 {
        return;
    }
    let images = [(hdr, ImageAccess::ColorAttachment), (depth, ImageAccess::DepthRead)];
    let push = Push { textures, max_draws: count, ..push };
    fg.add_pass("2D", &images, &[], move |ctx| {
        let color = [attachment(ctx.view(hdr), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        let depth = attachment(ctx.view(depth), vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL, None);
        begin_rendering(ctx, extent, &color, Some(&depth));
        bind(ctx, pipelines.sprites, vk::PipelineBindPoint::GRAPHICS, &push);
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 6, count, 0, 0) };
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> SpriteLook {
        SpriteLook {
            texture: TextureId(3),
            normal: None,
            rect: [16.0, 0.0, 16.0, 32.0],
            picture: [64.0, 32.0],
            pixels_per_unit: 16.0,
            pivot: [0.5, 0.0],
            border: [4.0, 4.0, 4.0, 4.0],
            nearest: true,
        }
    }

    #[test]
    fn layouts_match_the_shader() {
        assert_eq!(size_of::<GpuSprite>(), 96);
        assert_eq!(size_of::<GpuLight2D>(), 80);
        assert_eq!(size_of::<GpuEdge2D>(), 32);
        assert_eq!(size_of::<GpuTerrain2D>(), 48);
    }

    #[test]
    fn a_sprite_reference_reads_back_as_written() {
        let guid: AssetGuid = "0123456789abcdef0123456789abcdef".parse().unwrap();
        for sprite in [SpriteRef::None, SpriteRef::Picture(guid), SpriteRef::Sheet { sheet: guid, id: 7 }] {
            assert_eq!(sprite.to_string().parse::<SpriteRef>(), Ok(sprite));
        }
        assert!("nonsense".parse::<SpriteRef>().is_err());
    }

    #[test]
    fn a_sprite_is_its_rect_over_its_pixels_per_unit_standing_on_its_pivot() {
        let parts = sprite_parts(&look(), SpriteDrawMode::Simple, [1.0, 1.0]);
        assert_eq!(parts.len(), 1);
        let (center, half, _) = parts[0];
        assert_eq!(half, Vec2::new(0.5, 1.0));
        assert_eq!(center, Vec2::new(0.0, 1.0), "standing on its pivot at its bottom middle");
        // Upward: the bottom of the rect is row 32, the top row 0; flipped across, read from the right.
        assert_eq!(look().uv(false, false), [0.25, 1.0, 0.25, -1.0]);
        assert_eq!(look().uv(true, false), [0.5, 1.0, -0.25, -1.0]);
    }

    #[test]
    fn a_sliced_sprite_keeps_its_corners_and_stretches_the_rest() {
        let parts = sprite_parts(&look(), SpriteDrawMode::Sliced, [4.0, 3.0]);
        assert_eq!(parts.len(), 9);
        // The bottom left corner: 4 pixels, a quarter of a metre, each way.
        let (center, half, rect) = parts[0];
        assert_eq!(half, Vec2::splat(0.125));
        assert_eq!(center, Vec2::new(-2.0 + 0.125, 0.125));
        assert_eq!(rect, [16.0, 28.0, 4.0, 4.0]);
        // The middle stretches to fill what is left.
        let (_, half, rect) = parts[4];
        assert_eq!(half, Vec2::new(1.75, 1.25));
        assert_eq!(rect, [20.0, 4.0, 8.0, 24.0]);
        // Smaller than its borders, they shrink and the middle goes.
        assert_eq!(sprite_parts(&look(), SpriteDrawMode::Sliced, [0.25, 0.25]).len(), 4);
    }

    #[test]
    fn a_tiled_sprite_repeats_and_cuts_the_last() {
        let parts = sprite_parts(&look(), SpriteDrawMode::Tiled, [2.5, 2.0]);
        assert_eq!(parts.len(), 3);
        let (_, half, rect) = parts[2];
        assert_eq!(half, Vec2::new(0.25, 1.0));
        assert_eq!(rect, [16.0, 0.0, 8.0, 32.0]);
    }

    #[test]
    fn quads_sort_by_layer_then_order_then_depth() {
        let mut world = World::new();
        let mut pictures = SpritePictures::default();
        let guid: AssetGuid = "0123456789abcdef0123456789abcdef".parse().unwrap();
        pictures.0.insert(SpriteRef::Picture(guid), look());
        world.insert_resource(pictures);
        let sprite = |layer, order, color| SpriteRenderer {
            sprite: SpriteRef::Picture(guid),
            sorting_layer: layer,
            order,
            color: [color, 1.0, 1.0, 1.0],
            ..SpriteRenderer::default()
        };
        world.spawn((sprite(1, 0, 0.1), Transform::from_position(Vec3::new(0.0, 0.0, 5.0))));
        world.spawn((sprite(0, 2, 0.2), Transform::default()));
        world.spawn((sprite(0, 0, 0.3), Transform::from_position(Vec3::new(0.0, 0.0, -1.0))));
        world.spawn((sprite(0, 0, 0.4), Transform::from_position(Vec3::new(0.0, 0.0, 1.0))));
        let planes = [[0.0, 0.0, 0.0, 1.0]; 6];
        let gathered = gather(&world, &planes, &|_| true);
        let order: Vec<f32> = gathered.sprites.iter().map(|s| s.color[0]).collect();
        assert_eq!(order, [0.4, 0.3, 0.2, 0.1], "the farther of the same order first, then higher orders, then layers");
        assert_eq!(gathered.push_numbers()[3], 0, "no 2D lights, no 2D lighting");
    }

    #[test]
    fn casters_and_freeform_lights_become_edges() {
        let mut world = World::new();
        world.spawn((ShadowCaster2D::default(), Transform::from_position(Vec3::new(2.0, 0.0, 0.0))));
        let freeform = Light2D { kind: Light2DKind::Freeform, ..Light2D::default() };
        world.spawn((freeform, Transform::default()));
        world.spawn((Light2D { kind: Light2DKind::Global, shadows: 1.0, ..Light2D::default() }, Transform::default()));
        let gathered = gather(&world, &[[0.0, 0.0, 0.0, 1.0]; 6], &|_| true);
        assert_eq!(gathered.lights.len(), 2);
        assert_eq!(gathered.first_caster_edge, 4, "the freeform square first");
        assert_eq!(gathered.edges.len(), 8);
        assert_eq!(gathered.edges[4].a, [1.5, -0.5]);
        assert!(gathered.lights.iter().any(|l| l.kind == 0 && l.shadow == 0.0), "a global light casts none");
        assert_eq!(gathered.push_numbers(), [2, 8, 4, 1]);
    }
}
