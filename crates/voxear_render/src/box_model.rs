//! Box models: characters and things built of boxes, each box with pixels
//! on its faces, grouped under bones. A `.boxmodel` file is a model as a
//! `.glb` is one: [`prepare`] reads it into the same [`PreparedModel`], one
//! skinned mesh with every box bound whole to its bone, the bones as its
//! skeleton and its pixels as its one texture, so whatever draws, poses or
//! ships a model does a box model too.
//!
//! Everything is measured in the model's own pixels: `pixels_per_block` of
//! them make a metre, a block of a world of blocks at its usual size. A
//! bone's pivot is measured from its parent's, and a box from its bone's
//! pivot, each in the space of what it hangs from, so moving a bone moves
//! all under it. The model looks along +Z: its front faces are those at +Z,
//! its right is +X.
//!
//! The file is TOML: the sheet's size and pixels, then the bones, each with
//! its boxes.
//!
//! ```toml
//! pixels_per_block = 16
//! sheet = [64, 32]
//! pixels = "…"
//!
//! [[bones]]
//! name = "Body"
//! pivot = [0.0, 12.0, 0.0]
//!
//! [[bones.boxes]]
//! from = [-4.0, 0.0, -2.0]
//! size = [8, 12, 4]
//! uv = [16, 16]
//!
//! [[bones]]
//! name = "Head"
//! parent = "Body"
//! pivot = [0.0, 12.0, 0.0]
//! ```
//!
//! The pixels are kept small: the sheet's colours as a palette and a byte a
//! pixel where it has 256 or fewer, compressed, as text (see [`Sheet`]).

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use voxear_core::math::{EulerRot, Mat4, Quat, Vec3};

use crate::{
    TintSlot,
    assets::MaterialDesc,
    gltf_import::{PreparedMaterial, PreparedModel, PreparedNode, PreparedTexture, TextureFormat},
    lod::full_lod,
    mesh::{MeshData, Vertex},
    mesh_tools,
    skeleton::{Bone, BonePose, ModelAnimation, Skeleton, Skin, SkinVertex},
};

/// How many pixels across a plant's cubes may be drawn at a coarser LOD:
/// halving its cubes, each LOD takes over once its cubes would be this wide
/// or narrower on the screen (see `BoxModel::plant_lods`).
const PLANT_LOD_CUBE_PIXELS: f32 = 6.0;

/// The least share of triangles a plant's next LOD must save to be kept.
const PLANT_LOD_PROGRESS: f32 = 0.15;

mod apart;
mod bone_changes;
mod clips;
mod cube_bones;
mod edit;
mod eyes;
mod follow;
mod from_model;
mod glow;
mod layer;
mod paint;
mod plant_cubes;
mod plants;
mod rig;
mod shapes;
mod skins;
mod stretch;
mod voxels;

pub use bone_changes::{BoneChange, MeshOnBone};
pub use clips::{BoxClip, BoxKey, BoxTrack, Ease, GlowKey, KEY_STEP, LONGEST_CLIP, MOST_CLIP_GLOW, on_step};
pub use cube_bones::{PosedCubes, RigStroke};
pub use edit::BoxHit;
pub use eyes::ModelEye;
pub use from_model::{
    BoxModelSource, CubeMeasure, FitClip, FromModel, GivenPictures, MOST_CUBES, MOST_MADE_COLOURS, MOST_SKINS,
    MOST_WORN, MadeFrom, MadeFromModel, ModelContents, ModelMesh, ModelSkin, ShapeWorn, SourceBone, WornItem, WornOn,
    from_model as box_model_from_model, from_model_file as box_model_from_model_file, model_contents, role_of,
};
pub use glow::{BoxGlow, GlowLook, MOST_GLOW};

pub use plant_cubes::PlantCubes;
pub use plants::StarterPlant;
use shapes::MOST_SHAPES;
pub use stretch::Bend;
pub use voxels::{LARGEST_GRID, MOST_COLORS, Voxels};

/// A box model's file extension.
pub const EXTENSION: &str = "boxmodel";

/// How many of a model's pixels make a metre unless it says otherwise: a
/// block's side as blocks are usually drawn.
pub const PIXELS_PER_BLOCK: f32 = 16.0;

/// The most bones a model has, and the longest side of its sheet in pixels.
pub const MOST_BONES: usize = 256;
pub const LARGEST_SHEET: u32 = 1024;

/// How far inside its own pixels a face's corners sit, in pixels, so the
/// pixel just past its edge is never the one drawn.
const INSET: f32 = 1.0 / 64.0;

/// Whether `path` names a box model.
pub fn is_box_model(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

/// A box's six faces, by the way each looks out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// +X.
    Right,
    /// -X.
    Left,
    /// +Y.
    Top,
    /// -Y.
    Bottom,
    /// +Z.
    Front,
    /// -Z.
    Back,
}

impl Face {
    pub const ALL: [Face; 6] = [Face::Right, Face::Left, Face::Top, Face::Bottom, Face::Front, Face::Back];

    /// The way it looks out.
    pub fn normal(self) -> Vec3 {
        match self {
            Face::Right => Vec3::X,
            Face::Left => Vec3::NEG_X,
            Face::Top => Vec3::Y,
            Face::Bottom => Vec3::NEG_Y,
            Face::Front => Vec3::Z,
            Face::Back => Vec3::NEG_Z,
        }
    }

    /// Which way its pixels run across the sheet and down it, seen from
    /// outside the box: the sides upright and going round the box as they
    /// go along the sheet, the top's lower edge the front's, the bottom's
    /// upper edge the front's.
    pub fn across_and_down(self) -> (Vec3, Vec3) {
        match self {
            Face::Right => (Vec3::Z, Vec3::NEG_Y),
            Face::Left => (Vec3::NEG_Z, Vec3::NEG_Y),
            Face::Top => (Vec3::NEG_X, Vec3::Z),
            Face::Bottom => (Vec3::NEG_X, Vec3::NEG_Z),
            Face::Front => (Vec3::NEG_X, Vec3::NEG_Y),
            Face::Back => (Vec3::X, Vec3::NEG_Y),
        }
    }

    /// Its place among [`Face::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Where on the sheet a face's pixels are: its left, top, right and bottom
/// edges in pixels. Right before left, or bottom before top, draws them
/// turned over.
pub type FaceRect = [f32; 4];

/// Where a box's faces find their pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoxSkin {
    /// Laid out as the box unfolded, its upper left corner at `at`: the top
    /// and bottom side by side over the front, then the right, front, left
    /// and back in a row. `mirror` turns the layout over from left to
    /// right, for a limb sharing its pixels with the one across the body.
    Unfolded { at: [u32; 2], mirror: bool },
    /// Each face its own place, by [`Face::index`]; a face with none is
    /// not drawn.
    Faces([Option<FaceRect>; 6]),
}

/// One box of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelBox {
    /// Its least corner, in pixels from its bone's pivot.
    pub from: Vec3,
    /// How many pixels it measures along X, Y and Z. A side of none makes
    /// it a flat sheet, as hair and cloth are.
    pub size: [u32; 3],
    /// How it is turned about its middle, in degrees.
    pub rotation: Vec3,
    /// How far each face stands out past its size, in pixels, its pixels
    /// stretched to fit: for clothes over a body.
    pub inflate: f32,
    pub skin: BoxSkin,
    /// A second set of pixels over its own, standing out from its faces.
    pub layer: Option<BoxLayer>,
    /// The small cubes it is sculpted from, one to each pixel of its size,
    /// in place of its six faces.
    pub voxels: Option<Voxels>,
}

/// A second set of pixels over a box's own: what is solid of it stands out
/// from the box's faces as small blocks, a pixel each, as clothes, hair and
/// armour do over a body. Its faces are found on the sheet as a box's own
/// are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxLayer {
    pub skin: BoxSkin,
    /// How far its pixels stand out from the faces, in pixels; at 0 they
    /// lie flat on them.
    pub height: f32,
}

impl ModelBox {
    /// A box of `size` pixels from `from`, unfolded on the sheet at `uv`.
    pub fn new(from: Vec3, size: [u32; 3], uv: [u32; 2]) -> Self {
        let skin = BoxSkin::Unfolded { at: uv, mirror: false };
        Self { from, size, rotation: Vec3::ZERO, inflate: 0.0, skin, layer: None, voxels: None }
    }

    /// Where `face`'s pixels are on the sheet, or `None` for a face that is
    /// not drawn.
    pub fn face_rect(&self, face: Face) -> Option<FaceRect> {
        self.skin_rect(self.skin, face)
    }

    /// Where `face`'s pixels of its layer are on the sheet; `None` for a
    /// box with no layer, or a face its layer leaves out.
    pub fn layer_rect(&self, face: Face) -> Option<FaceRect> {
        self.skin_rect(self.layer?.skin, face)
    }

    /// Where a face's pixels are on the sheet for a box of this size
    /// skinned as `skin` says.
    pub fn skin_rect(&self, skin: BoxSkin, face: Face) -> Option<FaceRect> {
        let (at, mirror) = match skin {
            BoxSkin::Faces(faces) => return faces[face.index()],
            BoxSkin::Unfolded { at, mirror } => (at, mirror),
        };
        let [w, h, d] = self.size.map(|side| side as f32);
        let (u, v) = (at[0] as f32, at[1] as f32);
        // A mirrored box's sides change places, and each face runs the other way.
        let face = match (mirror, face) {
            (true, Face::Right) => Face::Left,
            (true, Face::Left) => Face::Right,
            (_, face) => face,
        };
        let [left, top, right, bottom] = match face {
            Face::Top => [u + d, v, u + d + w, v + d],
            Face::Bottom => [u + d + w, v, u + d + w + w, v + d],
            Face::Right => [u, v + d, u + d, v + d + h],
            Face::Front => [u + d, v + d, u + d + w, v + d + h],
            Face::Left => [u + d + w, v + d, u + d + w + d, v + d + h],
            Face::Back => [u + d + w + d, v + d, u + d + w + d + w, v + d + h],
        };
        Some(if mirror { [right, top, left, bottom] } else { [left, top, right, bottom] })
    }

    /// How many pixels of the sheet it takes unfolded, across and down.
    pub fn unfolded_size(&self) -> [u32; 2] {
        let [w, h, d] = self.size;
        [2 * (w + d), d + h]
    }
}

/// What part of a body a bone moves, for what animates the model to know
/// its legs from its arms without going by their names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoneRole {
    /// Nothing in particular.
    #[default]
    None,
    Body,
    Head,
    /// A leg, or under a leg its lower half.
    Leg,
    /// An arm, or under an arm its lower half.
    Arm,
    Tail,
    Wing,
}

impl BoneRole {
    pub const ALL: [BoneRole; 7] =
        [BoneRole::None, BoneRole::Body, BoneRole::Head, BoneRole::Leg, BoneRole::Arm, BoneRole::Tail, BoneRole::Wing];

    /// As a list offers it.
    pub fn label(self) -> &'static str {
        match self {
            BoneRole::None => "None",
            BoneRole::Body => "Body",
            BoneRole::Head => "Head",
            BoneRole::Leg => "Leg",
            BoneRole::Arm => "Arm",
            BoneRole::Tail => "Tail",
            BoneRole::Wing => "Wing",
        }
    }
}

/// A bone and the boxes it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxBone {
    pub name: String,
    /// The part of the body it moves.
    pub role: BoneRole,
    /// Its parent, always before it among the model's bones.
    pub parent: Option<usize>,
    /// The point it turns about, in pixels from its parent's pivot, or from
    /// the model's feet for a bone with no parent.
    pub pivot: Vec3,
    /// How it stands when nothing poses it, in degrees.
    pub rotation: Vec3,
    pub boxes: Vec<ModelBox>,
}

impl BoxBone {
    pub fn new(name: &str, parent: Option<usize>, pivot: Vec3) -> Self {
        Self { name: name.to_string(), role: BoneRole::None, parent, pivot, rotation: Vec3::ZERO, boxes: Vec::new() }
    }
}

/// A model's pixels, four bytes each, red, green, blue and how solid, row
/// by row from the top. A pixel less than half solid is a hole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Sheet {
    /// A sheet of `width` × `height` pixels, all `color`.
    pub fn filled(width: u32, height: u32, color: [u8; 4]) -> Self {
        Self { width, height, rgba: color.repeat((width * height) as usize) }
    }

    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        let at = ((y * self.width + x) * 4) as usize;
        self.rgba.get(at..at + 4).map_or([0; 4], |pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
    }

    /// Colours a pixel; one off the sheet is left.
    pub fn set(&mut self, x: u32, y: u32, color: [u8; 4]) {
        if x < self.width && y < self.height {
            let at = ((y * self.width + x) * 4) as usize;
            self.rgba[at..at + 4].copy_from_slice(&color);
        }
    }

    /// Colours every pixel of a rectangle that lies on the sheet.
    pub fn fill(&mut self, [left, top]: [u32; 2], [width, height]: [u32; 2], color: [u8; 4]) {
        for y in top..(top + height).min(self.height) {
            for x in left..(left + width).min(self.width) {
                self.set(x, y, color);
            }
        }
    }

    /// The pixels as the file keeps them: where the sheet has 256 colours
    /// or fewer, a 1, how many colours less one, the colours and then a
    /// byte a pixel; else a 0 and the pixels as they are. Compressed, and
    /// written as base64.
    pub fn to_text(&self) -> String {
        let mut colors: Vec<[u8; 4]> = Vec::new();
        let mut places: Vec<u8> = Vec::with_capacity(self.rgba.len() / 4);
        for pixel in self.rgba.chunks_exact(4) {
            let pixel = [pixel[0], pixel[1], pixel[2], pixel[3]];
            let place = colors.iter().position(|&color| color == pixel).unwrap_or_else(|| {
                colors.push(pixel);
                colors.len() - 1
            });
            if place > 255 {
                break;
            }
            places.push(place as u8);
        }
        let mut body = Vec::new();
        if colors.len() <= 256 && !colors.is_empty() {
            body.push(1);
            body.push((colors.len() - 1) as u8);
            body.extend(colors.iter().flatten());
            body.extend(places);
        } else {
            body.push(0);
            body.extend(&self.rgba);
        }
        base64::encode(lz4_flex::compress_prepend_size(&body))
    }

    /// The pixels as a PNG picture, to paint in another program.
    pub fn to_png(&self) -> Result<Vec<u8>> {
        let picture = image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .context("a sheet's pixels do not fill it")?;
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut bytes, image::ImageFormat::Png).context("writing the sheet as a picture")?;
        Ok(bytes.into_inner())
    }

    /// A sheet from a picture file, a PNG or any other the engine reads,
    /// pixel for pixel.
    pub fn from_picture(bytes: &[u8]) -> Result<Self> {
        let picture = image::load_from_memory(bytes).context("reading the picture")?.to_rgba8();
        let (width, height) = picture.dimensions();
        Self::from_rgba(width, height, picture.into_raw())
    }

    /// A sheet from pixels already read: four bytes a pixel, row by row.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        ensure!(
            (1..=LARGEST_SHEET).contains(&width) && (1..=LARGEST_SHEET).contains(&height),
            "a picture of {width} × {height} pixels; a sheet is {LARGEST_SHEET} a side at most"
        );
        ensure!(rgba.len() == (width * height * 4) as usize, "{} bytes for {width} × {height} pixels", rgba.len());
        Ok(Self { width, height, rgba })
    }

    /// A sheet of `width` × `height` pixels from [`to_text`](Self::to_text)'s text.
    pub fn from_text(width: u32, height: u32, text: &str) -> Result<Self> {
        let packed = base64::decode(text.trim()).context("the pixels are not base64")?;
        let body = lz4_flex::decompress_size_prepended(&packed).context("the pixels could not be unpacked")?;
        let count = (width * height) as usize;
        let rgba = match body.split_first() {
            Some((0, pixels)) => pixels.to_vec(),
            Some((1, rest)) => {
                let (&most, rest) = rest.split_first().context("the pixels have no colours")?;
                let colors = usize::from(most) + 1;
                ensure!(rest.len() >= colors * 4, "the pixels' colours are cut short");
                let (palette, places) = rest.split_at(colors * 4);
                let mut rgba = Vec::with_capacity(count * 4);
                for &place in places {
                    let at = usize::from(place) * 4;
                    rgba.extend(palette.get(at..at + 4).context("a pixel of a colour the sheet has not")?);
                }
                rgba
            }
            _ => bail!("the pixels are kept in a way not known"),
        };
        ensure!(rgba.len() == count * 4, "{} pixels for a sheet of {width} × {height}", rgba.len() / 4);
        Ok(Self { width, height, rgba })
    }
}

/// A model of boxes under bones, with its pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxModel {
    /// How many of its pixels make a metre.
    pub pixels_per_block: f32,
    pub sheet: Sheet,
    /// Its bones, every parent before its children.
    pub bones: Vec<BoxBone>,
    /// Its clips: its bones moved by keys.
    pub clips: Vec<BoxClip>,
    /// The colours its sculpted boxes' cubes have, red, green, blue and
    /// how solid: a cube keeps its colour's place among them, and one.
    pub palette: Vec<[u8; 4]>,
    /// How much it bends in the wind and away from what walks through it,
    /// from its foot up, as a plant does (see `shaders/wind.slang`): 1 for
    /// grass, less for a tree, 0 for anything that is not a plant.
    pub wind_bend: f32,
    /// Which of an Obj's tints each colour of its pixels and cubes takes,
    /// by its red, green and blue, where it is not the first: another, or
    /// none, keeping its own colour, as a belt's buckle does on a dyed coat.
    /// A glowing colour keeps its own unless it is given one here.
    pub tints: BTreeMap<[u8; 3], Option<TintSlot>>,
    /// The colours of its pixels and cubes that glow, by their red, green
    /// and blue, and how (see `glow`).
    pub glows: BTreeMap<[u8; 3], BoxGlow>,
    /// The names of the other shapes its stretching cubes can take, worn by
    /// an Obj as blend shapes are (see `shapes`).
    pub shapes: Vec<String>,
    /// What it was made from, where it was made from an animated model.
    pub made_from: Option<Box<MadeFrom>>,
}

impl Default for BoxModel {
    fn default() -> Self {
        Self {
            pixels_per_block: PIXELS_PER_BLOCK,
            sheet: Sheet::filled(64, 64, [0; 4]),
            bones: Vec::new(),
            clips: Vec::new(),
            palette: Vec::new(),
            wind_bend: 0.0,
            tints: BTreeMap::new(),
            glows: BTreeMap::new(),
            shapes: Vec::new(),
            made_from: None,
        }
    }
}

/// The most a model bends in the wind.
pub const MOST_WIND_BEND: f32 = 4.0;

/// The model as its file has it.
#[derive(Serialize, Deserialize)]
struct FileModel {
    #[serde(default = "pixels_per_block")]
    pixels_per_block: f32,
    #[serde(default, skip_serializing_if = "no_bend")]
    wind_bend: f32,
    sheet: [u32; 2],
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pixels: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    palette: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tints: BTreeMap<String, FileTint>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    glow: BTreeMap<String, glow::FileGlow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shapes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bones: Vec<FileBone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    clips: Vec<clips::FileClip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made_from: Option<Box<MadeFrom>>,
}

/// Which tint a colour takes, as the file names it.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FileTint {
    First,
    Second,
    Third,
    None,
}

impl FileTint {
    fn slot(self) -> Option<TintSlot> {
        match self {
            Self::First => Some(TintSlot::First),
            Self::Second => Some(TintSlot::Second),
            Self::Third => Some(TintSlot::Third),
            Self::None => None,
        }
    }

    fn of(slot: Option<TintSlot>) -> Self {
        match slot {
            Some(TintSlot::First) => Self::First,
            Some(TintSlot::Second) => Self::Second,
            Some(TintSlot::Third) => Self::Third,
            None => Self::None,
        }
    }
}

fn no_bend(value: &f32) -> bool {
    *value == 0.0
}

fn pixels_per_block() -> f32 {
    PIXELS_PER_BLOCK
}

#[derive(Serialize, Deserialize)]
struct FileBone {
    name: String,
    #[serde(default, skip_serializing_if = "is_no_role")]
    role: BoneRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pivot: [f32; 3],
    #[serde(default, skip_serializing_if = "is_zero")]
    rotation: [f32; 3],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    boxes: Vec<FileBox>,
}

#[derive(Serialize, Deserialize)]
struct FileBox {
    from: [f32; 3],
    size: [u32; 3],
    #[serde(default, skip_serializing_if = "is_zero")]
    rotation: [f32; 3],
    #[serde(default, skip_serializing_if = "is_none")]
    inflate: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uv: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "is_false")]
    mirror: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    faces: Option<FileFaces>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layer: Option<FileLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voxels: Option<String>,
    /// What moves each cube, where they stretch between bones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bends: Option<String>,
    /// How the model's shapes move each cube.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    moves: Option<String>,
}

/// A box's layer as the file has it: where its faces are, as a box's own
/// are said, and how far its pixels stand out.
#[derive(Serialize, Deserialize)]
struct FileLayer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uv: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    faces: Option<FileFaces>,
    #[serde(default = "one")]
    height: f32,
}

fn one() -> f32 {
    1.0
}

#[derive(Default, Serialize, Deserialize)]
struct FileFaces {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    right: Option<FaceRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left: Option<FaceRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    top: Option<FaceRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bottom: Option<FaceRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    front: Option<FaceRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    back: Option<FaceRect>,
}

fn is_zero(value: &[f32; 3]) -> bool {
    *value == [0.0; 3]
}

fn is_none(value: &f32) -> bool {
    *value == 0.0
}

fn is_no_role(role: &BoneRole) -> bool {
    *role == BoneRole::None
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl BoxModel {
    /// Reads a model from its file's text.
    pub fn parse(text: &str) -> Result<Self> {
        let file: FileModel = toml::from_str(text)?;
        let [width, height] = file.sheet;
        ensure!(
            (1..=LARGEST_SHEET).contains(&width) && (1..=LARGEST_SHEET).contains(&height),
            "a sheet of {width} × {height} pixels"
        );
        ensure!(file.pixels_per_block > 0.0, "{} pixels to a block", file.pixels_per_block);
        ensure!(file.bones.len() <= MOST_BONES, "{} bones, more than {MOST_BONES}", file.bones.len());
        let sheet = match file.pixels.is_empty() {
            true => Sheet::filled(width, height, [255; 4]),
            false => Sheet::from_text(width, height, &file.pixels)?,
        };
        ensure!(
            file.palette.len() <= MOST_COLORS,
            "a palette of {} colours, more than {MOST_COLORS}",
            file.palette.len()
        );
        let palette = file.palette.iter().map(|color| voxels::text_color(color)).collect::<Result<Vec<_>>>()?;
        ensure!(file.shapes.len() <= MOST_SHAPES, "{} shapes, more than {MOST_SHAPES}", file.shapes.len());
        let mut bones: Vec<BoxBone> = Vec::with_capacity(file.bones.len());
        for bone in file.bones {
            ensure!(!bone.name.is_empty(), "a bone with no name");
            ensure!(bones.iter().all(|other| other.name != bone.name), "two bones named {}", bone.name);
            let parent = match &bone.parent {
                Some(parent) => Some(
                    bones
                        .iter()
                        .position(|other| other.name == *parent)
                        .with_context(|| format!("{}'s parent {parent} is not a bone before it", bone.name))?,
                ),
                None => None,
            };
            let boxes = bone.boxes.into_iter();
            let boxes = boxes.map(|read| read_box(read, palette.len(), file.shapes.len())).collect::<Result<_>>();
            bones.push(BoxBone {
                parent,
                role: bone.role,
                pivot: bone.pivot.into(),
                rotation: bone.rotation.into(),
                boxes: boxes.with_context(|| format!("reading {}'s boxes", bone.name))?,
                name: bone.name,
            });
        }
        let wind_bend = if file.wind_bend.is_finite() { file.wind_bend.clamp(0.0, MOST_WIND_BEND) } else { 0.0 };
        let glows = glow::read(file.glow)?;
        let mut tints = BTreeMap::new();
        for (color, tint) in file.tints {
            let [r, g, b, _] = voxels::text_color(&color).with_context(|| format!("the tint of {color}"))?;
            // The first is said only of a glowing colour, which otherwise keeps its own.
            if tint.slot() != Some(TintSlot::First) || glows.contains_key(&[r, g, b]) {
                tints.insert([r, g, b], tint.slot());
            }
        }
        let clips = Vec::new();
        let mut model = Self {
            pixels_per_block: file.pixels_per_block,
            sheet,
            bones,
            clips,
            palette,
            wind_bend,
            tints,
            glows,
            shapes: file.shapes,
            made_from: file.made_from,
        };
        model.clips = clips::read(file.clips, &model).context("reading its clips")?;
        Ok(model)
    }

    /// The model as its file's text.
    pub fn to_text(&self) -> String {
        let file = FileModel {
            pixels_per_block: self.pixels_per_block,
            wind_bend: self.wind_bend,
            sheet: [self.sheet.width, self.sheet.height],
            pixels: self.sheet.to_text(),
            palette: self.palette.iter().map(|color| voxels::color_text(*color)).collect(),
            tints: self
                .tints
                .iter()
                .map(|(&[r, g, b], &tint)| (voxels::color_text([r, g, b, 255]), FileTint::of(tint)))
                .collect(),
            glow: glow::write(&self.glows),
            shapes: self.shapes.clone(),
            bones: self
                .bones
                .iter()
                .map(|bone| FileBone {
                    name: bone.name.clone(),
                    role: bone.role,
                    parent: bone.parent.and_then(|parent| Some(self.bones.get(parent)?.name.clone())),
                    pivot: bone.pivot.into(),
                    rotation: bone.rotation.into(),
                    boxes: bone.boxes.iter().map(write_box).collect(),
                })
                .collect(),
            clips: clips::write(self),
            made_from: self.made_from.clone(),
        };
        HEADING.to_string() + &toml::to_string(&file).expect("a box model is plain values")
    }

    /// Adds a bone and returns its place among the bones.
    pub fn add_bone(&mut self, name: &str, parent: Option<usize>, pivot: Vec3) -> usize {
        self.bones.push(BoxBone::new(name, parent, pivot));
        self.bones.len() - 1
    }

    /// Adds a box of `size` pixels to a bone, its least corner `from` the
    /// bone's pivot, unfolded on the sheet at `uv`.
    pub fn add_box(&mut self, bone: usize, from: Vec3, size: [u32; 3], uv: [u32; 2]) -> &mut ModelBox {
        let boxes = &mut self.bones[bone].boxes;
        boxes.push(ModelBox::new(from, size, uv));
        boxes.last_mut().expect("just added")
    }

    pub fn find_bone(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|bone| bone.name == name)
    }

    /// The colour it shows on average, linear: its sculpted cubes' colours
    /// and its other boxes' faces' pixels, each as much as it has of them,
    /// what is clear left out. None for a model that shows nothing.
    pub fn average_color(&self) -> Option<[f32; 3]> {
        let (mut sum, mut count) = ([0.0f64; 3], 0u64);
        let mut add = |rgba: [u8; 4]| {
            if rgba[3] >= 128 {
                for (part, total) in sum.iter_mut().enumerate() {
                    *total += f64::from(crate::texture_codec::srgb_to_linear(f32::from(rgba[part]) / 255.0));
                }
                count += 1;
            }
        };
        for model_box in self.bones.iter().flat_map(|bone| &bone.boxes) {
            if let Some(voxels) = &model_box.voxels {
                voxels.colors().for_each(|cell| add(self.voxel_color(cell)));
                continue;
            }
            for [left, top, right, bottom] in Face::ALL.into_iter().filter_map(|face| model_box.face_rect(face)) {
                let (x0, x1) = (left.min(right).max(0.0) as u32, (left.max(right) as u32).min(self.sheet.width));
                let (y0, y1) = (top.min(bottom).max(0.0) as u32, (top.max(bottom) as u32).min(self.sheet.height));
                for (x, y) in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))) {
                    add(self.sheet.get(x, y));
                }
            }
        }
        (count > 0).then(|| sum.map(|part| (part / count as f64) as f32))
    }

    /// How many metres one of its pixels is.
    pub fn pixel_size(&self) -> f32 {
        1.0 / self.pixels_per_block.max(f32::EPSILON)
    }

    /// Its bones as a skeleton, each at rest where its pivot and rotation
    /// put it, in metres.
    pub fn skeleton(&self) -> Skeleton {
        let size = self.pixel_size();
        let bones = self.bones.iter().map(|bone| Bone {
            name: bone.name.clone(),
            parent: bone.parent,
            rest: BonePose { translation: bone.pivot * size, rotation: turned(bone.rotation), scale: Vec3::ONE },
        });
        Skeleton { bones: bones.collect() }
    }

    /// Its boxes as one mesh in the model's space, in metres, as the bones
    /// stand at rest, each box's corners bound whole to its bone.
    pub fn mesh(&self) -> MeshData {
        self.mesh_posed(&self.rest_matrices())
    }

    /// Each bone's place in the model's space as it stands at rest, in
    /// metres.
    pub fn rest_matrices(&self) -> Vec<Mat4> {
        let skeleton = self.skeleton();
        skeleton.model_matrices(&skeleton.rest())
    }

    /// Where a box is in the model's space, in metres, with its bone at
    /// `bone`: its middle and how it is turned, and how far its faces
    /// stand from its middle along its own X, Y and Z.
    pub fn box_place(&self, bone: &Mat4, model_box: &ModelBox) -> (Mat4, Vec3) {
        let size = self.pixel_size();
        let half = Vec3::from(model_box.size.map(|side| side as f32)) * 0.5;
        let in_bone = Mat4::from_rotation_translation(turned(model_box.rotation), (model_box.from + half) * size);
        (*bone * in_bone, (half + Vec3::splat(model_box.inflate)) * size)
    }

    /// [`mesh`](Self::mesh) with each bone where `bones` puts it in the
    /// model's space, one for each bone: the model posed without skinning,
    /// as its boxes move whole.
    pub fn mesh_posed(&self, bones: &[Mat4]) -> MeshData {
        self.build(bones).0
    }

    /// The mesh, and the triangles to draw of it from far off, where boxes
    /// have layers: the layers lying flat over their faces in place of
    /// every pixel standing out. `None` where no box has a layer that
    /// stands out.
    pub(crate) fn build(&self, bones: &[Mat4]) -> (MeshData, Option<Vec<u32>>) {
        self.build_coarser(bones, 0)
    }

    /// As [`build`](Self::build), with every sculpted box's cubes halved
    /// `coarser` times over each way (see `voxels::halved`), as it is drawn
    /// from further off; layers are left out of a coarser one.
    fn build_coarser(&self, bones: &[Mat4], coarser: u32) -> (MeshData, Option<Vec<u32>>) {
        // The texture is the sheet with the palette's colours under it.
        let texture = self.texture();
        let sheet = Vec3::new(texture.width as f32, texture.height as f32, 1.0);
        let mut data = MeshData::default();
        let mut far: Vec<u32> = Vec::new();
        let mut raised = false;
        let rest = self.rest_matrices();
        for ((bone, joint), in_model) in self.bones.iter().zip(0u16..).zip(bones) {
            for model_box in &bone.boxes {
                if stretch::stretches(&rest[usize::from(joint)], model_box) {
                    continue;
                }
                let (place, reach) = self.box_place(in_model, model_box);
                let before = data.indices.len();
                // In a plant, a plain box is a part of its own for the wind, its foot its lowest corner.
                let wind = match self.wind_bend > 0.0 {
                    true => {
                        let lowest = (0..8)
                            .map(|corner| {
                                let sign = |bit: u32| if corner >> bit & 1 == 0 { -1.0 } else { 1.0 };
                                place.transform_point3(reach * Vec3::new(sign(0), sign(1), sign(2))).y
                            })
                            .fold(f32::INFINITY, f32::min);
                        let foot = (lowest.clamp(0.0, 255.0 / 16.0) * 16.0).round() as u8;
                        [foot, (data.indices.len() as u32).wrapping_mul(0x9E37_79B9).to_le_bytes()[3], 255, 0]
                    }
                    false => crate::mesh::NO_WIND_MASKS,
                };
                for face in Face::ALL {
                    let Some(rect) = model_box.face_rect(face) else { continue };
                    let (normal, (across, down)) = (face.normal(), face.across_and_down());
                    let (out, along, fall) = (normal * reach, across * reach, down * reach);
                    // A flat box's edges have no face to them.
                    if along.length_squared() == 0.0 || fall.length_squared() == 0.0 {
                        continue;
                    }
                    let [left, top, right, bottom] = inset(rect);
                    let corners = [
                        (out - along - fall, [left, top]),
                        (out + along - fall, [right, top]),
                        (out + along + fall, [right, bottom]),
                        (out - along + fall, [left, bottom]),
                    ];
                    let first = data.vertices.len() as u32;
                    let normal = place.transform_vector3(normal).normalize_or_zero();
                    for (corner, [u, v]) in corners {
                        data.vertices.push(Vertex {
                            position: place.transform_point3(corner).into(),
                            normal: normal.into(),
                            uv: [u / sheet.x, v / sheet.y],
                            wind,
                            ..Vertex::default()
                        });
                        data.skin.push(SkinVertex { joints: [joint, 0, 0, 0], weights: [u16::MAX, 0, 0, 0] });
                    }
                    data.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
                }
                // The box itself is drawn near and far alike; its layer stands out near, and lies flat far.
                if let Some(cubes) = &model_box.voxels {
                    let on = voxels::Onto { place, reach, joint, texture: [sheet.x, sheet.y] };
                    let mut fewer = (cubes.clone(), model_box.size);
                    for _ in 0..coarser {
                        fewer = voxels::halved(&fewer.0, fewer.1, &|cell| self.cell_glows(cell));
                    }
                    match coarser {
                        0 => voxels::build(&mut data, self, model_box, cubes, &on),
                        _ => {
                            let coarse = ModelBox { size: fewer.1, voxels: None, ..model_box.clone() };
                            voxels::build(&mut data, self, &coarse, &fewer.0, &on);
                        }
                    }
                    far.extend_from_slice(&data.indices[before..]);
                    continue;
                }
                far.extend_from_slice(&data.indices[before..]);
                if let Some(layer) = model_box.layer.filter(|_| coarser == 0) {
                    let on = layer::Onto { place, reach, joint, pixel: self.pixel_size() };
                    raised |= layer::raise(&mut data, &mut far, &texture, model_box, layer, &on);
                }
            }
        }
        let before = data.indices.len();
        stretch::build(&mut data, self, &rest, bones, [sheet.x, sheet.y]);
        far.extend_from_slice(&data.indices[before..]);
        mesh_tools::calculate_tangents(&mut data);
        (data, raised.then_some(far))
    }

    /// A model of one bone with sculpted boxes, a plant or a rock, as seen
    /// from further and further off: its cubes halved each way at each LOD
    /// (see `voxels::halved`), so it stays made of cubes, only larger ones,
    /// each LOD with its triangles and how far it is from the model, which
    /// is drawn from where its cubes are `PLANT_LOD_CUBE_PIXELS` across. It
    /// stops where a LOD would save too little, and has none for a model of
    /// more bones, whose boxes move apart. `indices` is how many the full
    /// mesh has.
    fn plant_lods(&self, rest: &[Mat4], indices: usize) -> Vec<(MeshData, f32)> {
        let sculpted = self.boxes().any(|(_, _, model_box)| model_box.voxels.is_some());
        if self.bones.len() != 1 || !sculpted {
            return Vec::new();
        }
        let mut lods: Vec<(MeshData, f32)> = Vec::new();
        let mut last = indices;
        for coarser in 1..crate::lod::MAX_LODS as u32 {
            let (mut mesh, _) = self.build_coarser(rest, coarser);
            if mesh.indices.is_empty() || mesh.indices.len() as f32 > last as f32 * (1.0 - PLANT_LOD_PROGRESS) {
                break;
            }
            mesh_tools::calculate_tangents(&mut mesh);
            last = mesh.indices.len();
            let cube = self.pixel_size() * (1u32 << coarser) as f32;
            lods.push((mesh, cube / PLANT_LOD_CUBE_PIXELS));
        }
        lods
    }

    /// The model ready to upload, as a model file read from `path` is: its
    /// boxes one skinned part, its sheet the part's material, its bones the
    /// skeleton. A model with no boxes has its bones alone.
    pub fn prepared(&self, path: &str) -> PreparedModel {
        let skeleton = self.skeleton();
        let inverse_binds = skeleton.model_matrices(&skeleton.rest()).iter().map(Mat4::inverse).collect();
        let skin = Skin {
            joints: (0..skeleton.bones.len()).collect(),
            inverse_binds,
            bounds: Vec::new(),
            shapes: self.shapes.clone(),
            place: None,
        };
        let mut model = PreparedModel {
            path: path.to_string(),
            meshes: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            nodes: Vec::new(),
            animation: Some(ModelAnimation {
                skeleton,
                skins: vec![skin],
                clips: self.clips.iter().map(|clip| self.baked(clip)).collect(),
            }),
            roles: self.bones.iter().map(|bone| bone.role).collect(),
            source: None,
            plant_cubes: None,
        };
        let rest = self.rest_matrices();
        let (mut data, far) = self.build(&rest);
        if data.indices.is_empty() {
            return model;
        }
        // A plant's coarser LODs, drawn from the vertices after its own.
        let mut coarser = Vec::new();
        if far.is_none() {
            for (mesh, error) in self.plant_lods(&rest, data.indices.len()) {
                let first = data.vertices.len() as u32;
                data.vertices.extend(mesh.vertices);
                data.skin.extend(mesh.skin);
                coarser.push((mesh.indices.iter().map(|index| index + first).collect::<Vec<_>>(), error));
            }
        }
        let mut lods = full_lod(&data);
        for (indices, error) in coarser {
            lods.push(crate::lod::Lod::new(&indices, error, &data.vertices));
        }
        // From far off, layers lie flat: as far out as the tallest stands, which is how wrong that looks.
        if let Some(far) = far {
            let tallest =
                self.boxes().filter_map(|(_, _, model_box)| Some(model_box.layer?.height)).fold(0.0, f32::max);
            lods.push(crate::lod::Lod::new(&far, tallest * self.pixel_size(), &data.vertices));
        }
        // One bone and nothing to play: nothing moves its boxes apart, so its part is drawn as it stands, with no skin,
        // as a still model's is. Its bone stays, for what is held at it, and its vertices keep their weights. One with
        // other shapes is skinned to take them.
        let still = self.bones.len() == 1 && self.clips.is_empty() && self.shapes.is_empty();
        model.meshes.push((data, lods));
        // A plant's cubes, for its voxel impostor far off.
        model.plant_cubes = self.plant_cubes();
        self.add_look(&mut model);
        let name = std::path::Path::new(path).file_stem().map(|stem| stem.to_string_lossy().into_owned());
        model.nodes.push(PreparedNode {
            name: name.unwrap_or_default(),
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            mesh: 0,
            material: Some(0),
            mesh_part: "mesh0.0".to_string(),
            material_part: Some("material0".to_string()),
            skin: (!still).then_some(0),
        });
        model
    }

    /// The model's look alone, ready to upload: its sheet, its tint mask and
    /// its material, which another sheet of the same layout draws it with,
    /// with none of its boxes.
    pub fn look(&self, path: &str) -> PreparedModel {
        let mut model = PreparedModel {
            path: path.to_string(),
            meshes: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            nodes: Vec::new(),
            animation: None,
            roles: Vec::new(),
            source: None,
            plant_cubes: None,
        };
        self.add_look(&mut model);
        model
    }

    /// Its texture, its tint mask where it has one, and the material drawn
    /// with them, as the model's first.
    fn add_look(&self, model: &mut PreparedModel) {
        let texture = self.texture();
        model.textures.push(PreparedTexture {
            name: SHEET.to_string(),
            width: texture.width,
            height: texture.height,
            srgb: true,
            format: TextureFormat::Rgba8,
            mips: vec![texture.rgba],
            compress: false,
            source: None,
        });
        // A plant bends whole: its cubes' faces would part if each fluttered along the way it faces.
        let mut desc = MaterialDesc {
            roughness: 1.0,
            alpha_cutoff: Some(0.5),
            pixels: true,
            wind_bend: self.wind_bend.max(0.0),
            ..MaterialDesc::default()
        };
        // Its glowing colours, each pixel and cube of them, as bright as the brightest's share says.
        let emissive = self.glow_look().map(|look| {
            desc.emissive = [look.brightest; 3];
            desc.glow_groups = true;
            desc.properties = look.properties;
            model.textures.push(PreparedTexture {
                name: GLOW.to_string(),
                width: look.texture.width,
                height: look.texture.height,
                srgb: true,
                format: TextureFormat::Rgba8,
                mips: vec![look.texture.rgba],
                compress: false,
                source: None,
            });
            model.textures.len() - 1
        });
        // Which of an Obj's tints each pixel takes, where any colour takes another than the first.
        let tint_mask = self.tint_mask().map(|mask| {
            model.textures.push(PreparedTexture {
                name: TINT_MASK.to_string(),
                width: mask.width,
                height: mask.height,
                srgb: false,
                format: TextureFormat::Rgba8,
                mips: vec![mask.rgba],
                compress: false,
                source: None,
            });
            model.textures.len() - 1
        });
        model.materials.push(PreparedMaterial {
            name: SHEET.to_string(),
            desc,
            base_color: Some(0),
            metallic_roughness: None,
            normal: None,
            emissive,
            tint_mask,
        });
    }

    /// Which of an Obj's tints a colour takes: the first unless the model
    /// says another, or none; a glowing colour none unless it says one.
    pub fn tint_of(&self, [r, g, b, _]: [u8; 4]) -> Option<TintSlot> {
        let otherwise = if self.glows.contains_key(&[r, g, b]) { None } else { Some(TintSlot::First) };
        self.tints.get(&[r, g, b]).copied().unwrap_or(otherwise)
    }

    /// Has a colour take a tint, or none.
    pub fn set_tint_of(&mut self, [r, g, b, _]: [u8; 4], tint: Option<TintSlot>) {
        let glowing = self.glows.contains_key(&[r, g, b]);
        match tint {
            Some(TintSlot::First) if !glowing => drop(self.tints.remove(&[r, g, b])),
            None if glowing => drop(self.tints.remove(&[r, g, b])),
            other => drop(self.tints.insert([r, g, b], other)),
        }
    }

    /// The texture's tint mask: red, green or blue where a pixel takes the
    /// first, second or third tint, black where it keeps its own colour;
    /// `None` where every colour takes the first, which needs no mask.
    pub fn tint_mask(&self) -> Option<Sheet> {
        let first = |tint: &Option<TintSlot>| *tint == Some(TintSlot::First);
        if self.tints.values().all(first) && self.glows.keys().all(|color| self.tints.get(color).is_some_and(first)) {
            return None;
        }
        let mut mask = self.texture();
        for pixel in mask.rgba.chunks_exact_mut(4) {
            let color = [pixel[0], pixel[1], pixel[2], pixel[3]];
            pixel.copy_from_slice(&TintSlot::mask_color(self.tint_of(color)));
        }
        Some(mask)
    }

    /// A model to start from: one bone holding a block-sized box standing
    /// on the ground, its faces in two greys with a darker rim, so each
    /// face and its pixels can be told apart.
    pub fn starter() -> Self {
        let mut model = Self { sheet: Sheet::filled(64, 32, [0; 4]), ..Self::default() };
        let body = model.add_bone("Body", None, Vec3::ZERO);
        let side = PIXELS_PER_BLOCK as u32;
        let added = model.add_box(body, Vec3::new(-8.0, 0.0, -8.0), [side; 3], [0, 0]).clone();
        for face in Face::ALL {
            let Some([left, top, _, _]) = added.face_rect(face) else { continue };
            let light = if matches!(face, Face::Top | Face::Front) { 214 } else { 188 };
            model.sheet.fill([left as u32, top as u32], [side, side], [light - 40, light - 40, light - 40, 255]);
            model.sheet.fill([left as u32 + 1, top as u32 + 1], [side - 2, side - 2], [light, light, light, 255]);
        }
        model
    }
}

/// What a box model's file starts with.
const HEADING: &str = "# Voxear box model: boxes under bones, measured in the pixels of its sheet.\n";

/// What the model's one texture and material are called.
const SHEET: &str = "Sheet";

/// The name of a box model's texture that says which pixels glow.
const GLOW: &str = "Glow";

/// The name of a box model's texture that says which tint each pixel takes.
const TINT_MASK: &str = "Tint Mask";

/// Degrees about X, Y and Z as a rotation, turned as an Obj's are.
pub(crate) fn turned(degrees: Vec3) -> Quat {
    Quat::from_euler(EulerRot::YXZ, degrees.y.to_radians(), degrees.x.to_radians(), degrees.z.to_radians())
}

/// A rotation as degrees about X, Y and Z, as [`turned`] reads them.
pub(crate) fn degrees(rotation: Quat) -> Vec3 {
    let (y, x, z) = rotation.to_euler(EulerRot::YXZ);
    let whole = |radians: f32| (radians.to_degrees() * 1000.0).round() / 1000.0 + 0.0;
    Vec3::new(whole(x), whole(y), whole(z))
}

/// A face's place on the sheet drawn in a little from each edge.
fn inset([left, top, right, bottom]: FaceRect) -> FaceRect {
    let toward = |from: f32, to: f32| from + (to - from).signum() * INSET.min((to - from).abs() * 0.5);
    [toward(left, right), toward(top, bottom), toward(right, left), toward(bottom, top)]
}

/// A skin as the file says it: unfolded from a corner, or a place a face.
fn read_skin(uv: Option<[u32; 2]>, faces: Option<FileFaces>, mirror: bool) -> Result<BoxSkin> {
    Ok(match (uv, faces) {
        (Some(_), Some(_)) => bail!("both uv and faces"),
        (None, Some(faces)) => {
            BoxSkin::Faces([faces.right, faces.left, faces.top, faces.bottom, faces.front, faces.back])
        }
        (uv, None) => BoxSkin::Unfolded { at: uv.unwrap_or_default(), mirror },
    })
}

fn write_skin(skin: BoxSkin) -> (Option<[u32; 2]>, bool, Option<FileFaces>) {
    match skin {
        BoxSkin::Unfolded { at, mirror } => (Some(at), mirror, None),
        BoxSkin::Faces([right, left, top, bottom, front, back]) => {
            (None, false, Some(FileFaces { right, left, top, bottom, front, back }))
        }
    }
}

fn read_box(file: FileBox, colors: usize, shapes: usize) -> Result<ModelBox> {
    let cubes = match &file.voxels {
        Some(text) => {
            let mut cubes = Voxels::from_text(file.size, text)?;
            cubes.set_bends(file.bends.as_deref().map(stretch::from_text).transpose()?);
            cubes.set_moves(file.moves.as_deref().map(|text| shapes::Moves::from_text(text, shapes)).transpose()?);
            ensure!(cubes.colors().all(|cell| usize::from(cell) <= colors), "a cube of a colour the palette has not");
            Some(cubes)
        }
        None => None,
    };
    let skin = read_skin(file.uv, file.faces, file.mirror).context("a box's own faces")?;
    // An unfolded layer is turned over as its box is.
    let layer = match file.layer {
        Some(layer) => Some(BoxLayer {
            skin: read_skin(layer.uv, layer.faces, file.mirror).context("a box's layer")?,
            height: layer.height.max(0.0),
        }),
        None => None,
    };
    Ok(ModelBox {
        from: file.from.into(),
        size: file.size,
        rotation: file.rotation.into(),
        inflate: file.inflate,
        // A sculpted box has no faces on the sheet.
        skin: if cubes.is_some() { BoxSkin::Faces([None; 6]) } else { skin },
        layer: layer.filter(|_| cubes.is_none()),
        voxels: cubes,
    })
}

fn write_box(model_box: &ModelBox) -> FileBox {
    let (uv, mirror, faces) = write_skin(model_box.skin);
    let layer = model_box.layer.map(|layer| {
        let (uv, _, faces) = write_skin(layer.skin);
        FileLayer { uv, faces, height: layer.height }
    });
    FileBox {
        from: model_box.from.into(),
        size: model_box.size,
        rotation: model_box.rotation.into(),
        inflate: model_box.inflate,
        uv: uv.filter(|_| model_box.voxels.is_none()),
        mirror,
        faces: faces.filter(|_| model_box.voxels.is_none()),
        layer,
        voxels: model_box.voxels.as_ref().map(Voxels::to_text),
        bends: model_box.voxels.as_ref().and_then(Voxels::bends).map(stretch::to_text),
        moves: model_box.voxels.as_ref().and_then(Voxels::moves).map(shapes::Moves::to_text),
    }
}

/// Reads a box model's file into a model ready to upload.
pub(crate) fn prepare(path: &str, read: &mut crate::gltf_import::ReadFile) -> Result<PreparedModel> {
    let bytes = read(path)?;
    let text = std::str::from_utf8(&bytes).context("the file is not text")?;
    let mut model = BoxModel::parse(text)?.prepared(path);
    // Kept, so a build can draw the model with another sheet as the editor does.
    model.source = Some(text.to_string());
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body with a head on it and an arm each side, the left arm's pixels
    /// the right's turned over.
    fn figure() -> BoxModel {
        let mut model = BoxModel::default();
        let body = model.add_bone("Body", None, Vec3::new(0.0, 12.0, 0.0));
        model.add_box(body, Vec3::new(-4.0, 0.0, -2.0), [8, 12, 4], [16, 16]);
        let head = model.add_bone("Head", Some(body), Vec3::new(0.0, 12.0, 0.0));
        model.add_box(head, Vec3::new(-4.0, 0.0, -4.0), [8, 8, 8], [0, 0]);
        let right = model.add_bone("RightArm", Some(body), Vec3::new(6.0, 10.0, 0.0));
        model.add_box(right, Vec3::new(-2.0, -10.0, -2.0), [4, 12, 4], [40, 16]);
        let left = model.add_bone("LeftArm", Some(body), Vec3::new(-6.0, 10.0, 0.0));
        model.add_box(left, Vec3::new(-2.0, -10.0, -2.0), [4, 12, 4], [40, 16]).skin =
            BoxSkin::Unfolded { at: [40, 16], mirror: true };
        model
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn a_models_colour_is_its_cubes_and_faces_as_much_as_it_shows_each() {
        // A sheet of plain red, and a box sculpted from cubes, three green and one blue.
        let mut model = figure();
        model.sheet = Sheet::filled(64, 64, [255, 0, 0, 255]);
        assert!(model.average_color().unwrap()[0] > 0.99, "faces' pixels alone");
        let body = model.find_bone("Body").unwrap();
        model.palette = vec![[0, 255, 0, 255], [0, 0, 255, 255]];
        model.bones = vec![model.bones[body].clone()];
        model.bones[0].boxes.truncate(1);
        model.bones[0].boxes[0].size = [2, 2, 1];
        model.bones[0].boxes[0].voxels = Some(Voxels::from_cells([2, 2, 1], &[1, 1, 1, 2]));
        let [r, g, b] = model.average_color().unwrap();
        assert!(r.abs() < 1e-4 && (g - 0.75).abs() < 1e-3 && (b - 0.25).abs() < 1e-3, "{:?}", [r, g, b]);
        // Nothing to show, no colour.
        assert_eq!(BoxModel::default().average_color(), None);
    }

    #[test]
    fn a_model_reads_back_as_it_was_written() {
        let mut model = figure();
        model.sheet.set(3, 5, [200, 40, 40, 255]);
        model.bones[1].rotation = Vec3::new(0.0, 15.0, 0.0);
        model.bones[2].boxes[0].inflate = 0.25;
        model.bones[2].boxes[0].rotation = Vec3::new(0.0, 0.0, 10.0);
        let mut faces = [None; 6];
        faces[Face::Front.index()] = Some([8.0, 8.0, 16.0, 16.0]);
        model.bones[1]
            .boxes
            .push(ModelBox { skin: BoxSkin::Faces(faces), ..ModelBox::new(Vec3::ZERO, [8, 8, 0], [0, 0]) });
        let text = model.to_text();
        assert_eq!(BoxModel::parse(&text).unwrap(), model, "{text}");
        assert!(text.contains("parent = \"Body\""), "a parent is named, not numbered: {text}");
    }

    #[test]
    fn a_colours_tint_is_kept_in_the_file_and_makes_the_models_tint_mask() {
        let mut model = figure();
        assert!(model.tint_mask().is_none(), "every colour takes the first: no mask");
        let (belt, trim) = ([120, 80, 40, 255], [90, 90, 90, 255]);
        model.sheet.fill([0, 0], [4, 4], belt);
        model.palette = vec![trim];
        model.set_tint_of(belt, None);
        model.set_tint_of(trim, Some(TintSlot::Second));
        let text = model.to_text();
        assert!(text.contains("[tints]") && text.contains("785028 = \"none\""), "{text}");
        let read = BoxModel::parse(&text).unwrap();
        assert_eq!(read.tints, model.tints);
        assert_eq!(
            (read.tint_of(belt), read.tint_of(trim), read.tint_of([255; 4])),
            (None, Some(TintSlot::Second), Some(TintSlot::First))
        );

        let mask = read.tint_mask().expect("colours take other tints");
        assert_eq!(mask.get(0, 0), [0, 0, 0, 255], "the belt keeps its colour");
        assert_eq!(mask.get(63, 63), [255, 0, 0, 255], "the rest takes the first");
        assert_eq!(mask.get(0, read.sheet.height), [0, 255, 0, 255], "the cubes' colour, under the sheet, the second");
        let prepared = read.prepared("Figure.boxmodel");
        assert_eq!(prepared.materials[0].tint_mask, Some(1), "drawn with its mask");

        model.set_tint_of(belt, Some(TintSlot::First));
        model.set_tint_of(trim, Some(TintSlot::First));
        assert!(model.tints.is_empty() && model.tint_mask().is_none(), "back to the first, as if never set");
    }

    #[test]
    fn a_sheet_goes_out_as_a_picture_and_comes_back_pixel_for_pixel() {
        let mut sheet = Sheet::filled(8, 4, [0; 4]);
        sheet.set(1, 2, [200, 40, 40, 255]);
        sheet.set(7, 3, [10, 20, 30, 128]);
        let png = sheet.to_png().unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert_eq!(Sheet::from_picture(&png).unwrap(), sheet, "holes and half-solid pixels kept");
        assert!(Sheet::from_rgba(2, 2, vec![0; 15]).is_err(), "too few bytes");
        assert!(Sheet::from_rgba(2048, 1, vec![0; 2048 * 4]).is_err(), "too wide");
    }

    #[test]
    fn a_models_look_alone_is_its_sheet_and_material_and_its_file_is_kept_cooked() {
        let model = figure();
        let look = model.look("Figure.boxmodel");
        assert!(look.meshes.is_empty() && look.nodes.is_empty());
        assert_eq!((look.textures.len(), look.materials.len()), (1, 1));
        let desc = look.materials[0].desc;
        assert!(desc.pixels && desc.alpha_cutoff == Some(0.5) && look.materials[0].base_color == Some(0), "as its own");

        let text = model.to_text();
        let prepared = prepare("Figure.boxmodel", &mut |_| Ok(text.clone().into_bytes())).unwrap();
        assert_eq!(prepared.box_source(), Some(text.as_str()), "kept for drawing it with another sheet");
        let cooked = crate::CookedModel::from_bytes("Figure.boxmodel", &prepared.cook().unwrap().to_bytes()).unwrap();
        assert_eq!(cooked.box_source(), Some(text.as_str()), "and in a build");
    }

    #[test]
    fn a_sheet_of_few_colours_is_kept_as_a_palette_and_one_of_many_as_it_is() {
        let mut few = Sheet::filled(64, 64, [0; 4]);
        few.fill([8, 8], [8, 8], [180, 120, 90, 255]);
        let text = few.to_text();
        assert!(text.len() < 200, "64 × 64 pixels of two colours in {} letters", text.len());
        assert_eq!(Sheet::from_text(64, 64, &text).unwrap(), few);

        let mut many = Sheet::filled(32, 32, [0, 0, 0, 255]);
        for at in 0..32 * 32 {
            many.set(at % 32, at / 32, [(at % 256) as u8, (at / 256) as u8, 7, 255]);
        }
        assert_eq!(Sheet::from_text(32, 32, &many.to_text()).unwrap(), many);
        assert!(Sheet::from_text(16, 16, &many.to_text()).is_err(), "pixels for another size of sheet");
    }

    #[test]
    fn a_file_with_a_parent_after_its_child_or_two_bones_of_a_name_is_refused() {
        let late = "sheet = [16, 16]\n[[bones]]\nname = \"Head\"\nparent = \"Body\"\n[[bones]]\nname = \"Body\"\n";
        assert!(BoxModel::parse(late).is_err());
        let twice = "sheet = [16, 16]\n[[bones]]\nname = \"Body\"\n[[bones]]\nname = \"Body\"\n";
        assert!(BoxModel::parse(twice).is_err());
        let both = "sheet = [16, 16]\n[[bones]]\nname = \"Body\"\n[[bones.boxes]]\nfrom = [0, 0, 0]\nsize = [1, 1, 1]\nuv = [0, 0]\nfaces = { top = [0, 0, 1, 1] }\n";
        assert!(BoxModel::parse(both).is_err());
        let plain =
            "sheet = [16, 16]\n[[bones]]\nname = \"Body\"\n[[bones.boxes]]\nfrom = [0, 0, 0]\nsize = [1, 1, 1]\n";
        let model = BoxModel::parse(plain).unwrap();
        assert_eq!(model.pixels_per_block, PIXELS_PER_BLOCK);
        assert_eq!(model.sheet.get(3, 3), [255; 4], "a file with no pixels is white");
    }

    #[test]
    fn an_unfolded_boxs_faces_go_round_it_on_the_sheet() {
        let body = ModelBox::new(Vec3::ZERO, [8, 12, 4], [16, 16]);
        assert_eq!(body.unfolded_size(), [24, 16]);
        assert_eq!(body.face_rect(Face::Top), Some([20.0, 16.0, 28.0, 20.0]));
        assert_eq!(body.face_rect(Face::Bottom), Some([28.0, 16.0, 36.0, 20.0]));
        assert_eq!(body.face_rect(Face::Right), Some([16.0, 20.0, 20.0, 32.0]));
        assert_eq!(body.face_rect(Face::Front), Some([20.0, 20.0, 28.0, 32.0]));
        assert_eq!(body.face_rect(Face::Left), Some([28.0, 20.0, 32.0, 32.0]));
        assert_eq!(body.face_rect(Face::Back), Some([32.0, 20.0, 40.0, 32.0]));

        let mirrored = ModelBox { skin: BoxSkin::Unfolded { at: [16, 16], mirror: true }, ..body };
        assert_eq!(mirrored.face_rect(Face::Left), Some([20.0, 20.0, 16.0, 32.0]), "the right's place, turned over");
        assert_eq!(mirrored.face_rect(Face::Front), Some([28.0, 20.0, 20.0, 32.0]));
    }

    #[test]
    fn every_face_looks_out_and_its_pixels_are_the_right_way_round() {
        for face in Face::ALL {
            let (across, down) = face.across_and_down();
            assert!(close(across.cross(down), face.normal()), "{face:?}");
        }
        // Round the sides, where one face's pixels end the next's begin.
        let round = [Face::Right, Face::Front, Face::Left, Face::Back, Face::Right];
        for pair in round.windows(2) {
            let end = pair[0].normal() + pair[0].across_and_down().0;
            let start = pair[1].normal() - pair[1].across_and_down().0;
            assert!(close(end, start), "{pair:?}");
        }
        let mesh = figure().mesh();
        for triangle in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(mesh.vertices[triangle[i] as usize].position));
            let normal = Vec3::from(mesh.vertices[triangle[0] as usize].normal);
            assert!((b - a).cross(c - a).normalize().dot(normal) > 0.99, "wound to face out");
        }
    }

    #[test]
    fn a_box_is_built_in_metres_where_its_bones_put_it_and_bound_to_its_bone() {
        let model = figure();
        let mesh = model.mesh();
        assert_eq!(mesh.vertices.len(), 4 * 6 * 4, "four boxes of six faces");
        assert_eq!(mesh.skin.len(), mesh.vertices.len());
        let of = |joint: u16| {
            let own = mesh.vertices.iter().zip(&mesh.skin).filter(move |(_, skin)| skin.joints[0] == joint);
            own.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(least, most), (vertex, _)| {
                (least.min(vertex.position.into()), most.max(vertex.position.into()))
            })
        };
        let (least, most) = of(1);
        assert!(
            close(least, Vec3::new(-0.25, 1.5, -0.25)) && close(most, Vec3::new(0.25, 2.0, 0.25)),
            "{least} {most}"
        );
        let (least, most) = of(2);
        assert!(
            close(least, Vec3::new(0.25, 0.75, -0.125)) && close(most, Vec3::new(0.5, 1.5, 0.125)),
            "{least} {most}"
        );
        assert!(mesh.skin.iter().all(|skin| skin.weights == [u16::MAX, 0, 0, 0]));

        // The front of the head: its upper left pixel is at the model's right, +X, and the top.
        let front = model.bones[1].boxes[0].face_rect(Face::Front).unwrap();
        let corner = mesh.vertices.iter().zip(&mesh.skin).find(|(vertex, skin)| {
            skin.joints[0] == 1
                && vertex.normal == [0.0, 0.0, 1.0]
                && vertex.position[0] > 0.0
                && vertex.position[1] > 1.9
        });
        let [u, v] = corner.unwrap().0.uv;
        assert!((u * 64.0 - front[0]).abs() < 0.1 && (v * 64.0 - front[1]).abs() < 0.1, "{u} {v}");
    }

    #[test]
    fn a_turned_bone_and_box_turn_what_they_hold_and_an_inflated_box_stands_out() {
        let mut model = BoxModel::default();
        let arm = model.add_bone("Arm", None, Vec3::new(0.0, 16.0, 0.0));
        model.bones[arm].rotation = Vec3::new(0.0, 0.0, 90.0);
        model.add_box(arm, Vec3::new(0.0, -1.0, -1.0), [16, 2, 2], [0, 0]);
        let mesh = model.mesh();
        let most = mesh.vertices.iter().fold(Vec3::NEG_INFINITY, |most, vertex| most.max(vertex.position.into()));
        assert!((most.y - 2.0).abs() < 1e-4, "turned a quarter about Z, it reaches a block up from its pivot: {most}");

        model.bones[arm].rotation = Vec3::ZERO;
        model.bones[arm].boxes[0].inflate = 2.0;
        let mesh = model.mesh();
        let most = mesh.vertices.iter().fold(Vec3::NEG_INFINITY, |most, vertex| most.max(vertex.position.into()));
        assert!(close(most, Vec3::new(18.0, 19.0, 3.0) / 16.0), "{most}");
    }

    #[test]
    fn a_flat_box_draws_its_two_sides_and_a_face_with_no_place_is_left_out() {
        let mut model = BoxModel::default();
        let bone = model.add_bone("Cloth", None, Vec3::ZERO);
        model.add_box(bone, Vec3::ZERO, [8, 8, 0], [0, 0]);
        assert_eq!(model.mesh().indices.len(), 2 * 6, "front and back");
        let mut faces = [None; 6];
        faces[Face::Top.index()] = Some([0.0, 0.0, 4.0, 4.0]);
        model.bones[bone].boxes[0] =
            ModelBox { skin: BoxSkin::Faces(faces), ..ModelBox::new(Vec3::ZERO, [4, 4, 4], [0, 0]) };
        let mesh = model.mesh();
        assert_eq!(mesh.indices.len(), 6);
        assert!(mesh.vertices.iter().all(|vertex| vertex.normal == [0.0, 1.0, 0.0]));
    }

    #[test]
    fn a_model_of_one_bone_and_no_clips_is_drawn_with_no_skin_and_keeps_its_bone() {
        let mut model = figure();
        let body = model.find_bone("Body").unwrap();
        model.bones = vec![BoxBone { parent: None, ..model.bones[body].clone() }];
        model.clips.clear();
        let prepared = model.prepared("Crate.boxmodel");
        assert_eq!(prepared.nodes[0].skin, None, "nothing moves its boxes apart");
        assert_eq!(prepared.animation().unwrap().skeleton.bones.len(), 1, "its bone kept, for what is held at it");
        // With more bones it stays skinned.
        assert_eq!(figure().prepared("Figure.boxmodel").nodes[0].skin, Some(0));
    }

    #[test]
    fn a_model_is_prepared_as_one_skinned_part_with_its_bones_and_its_sheet() {
        let model = figure();
        let prepared = model.prepared("Mobs/Figure.boxmodel");
        assert_eq!(prepared.parts().collect::<Vec<_>>(), [("mesh0.0", Some("material0"))]);
        assert_eq!((prepared.nodes[0].name.as_str(), prepared.nodes[0].skin), ("Figure", Some(0)));
        let animation = prepared.animation().unwrap();
        assert_eq!(animation.skeleton.bones.len(), 4);
        assert_eq!(animation.skeleton.find("LeftArm"), Some(3));
        assert_eq!(animation.skins[0].joints, [0, 1, 2, 3]);
        // A bound vertex stays where it was built while its bone is at rest.
        let rest = animation.skeleton.model_matrices(&animation.skeleton.rest());
        let (vertex, skin) = (prepared.meshes[0].0.vertices[30], prepared.meshes[0].0.skin[30]);
        let joint = usize::from(skin.joints[0]);
        let posed = (rest[joint] * animation.skins[0].inverse_binds[joint]).transform_point3(vertex.position.into());
        assert!(close(posed, vertex.position.into()));
        let (texture, material) = (&prepared.textures[0], &prepared.materials[0]);
        assert_eq!((texture.width, texture.height, texture.compress), (64, 64, false));
        assert!(material.desc.pixels && material.desc.alpha_cutoff.is_some() && material.base_color == Some(0));

        let bare = BoxModel { bones: vec![BoxBone::new("Root", None, Vec3::ZERO)], ..BoxModel::default() };
        let prepared = bare.prepared("Bare.boxmodel");
        assert!(prepared.nodes.is_empty() && prepared.animation().unwrap().skeleton.bones.len() == 1);
    }

    #[test]
    fn the_starter_is_a_block_on_the_ground_with_every_face_coloured() {
        let model = BoxModel::starter();
        let mesh = model.mesh();
        let (least, most) = mesh.vertices.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(least, most), vertex| {
            (least.min(vertex.position.into()), most.max(vertex.position.into()))
        });
        assert!(close(least, Vec3::new(-0.5, 0.0, -0.5)) && close(most, Vec3::new(0.5, 1.0, 0.5)));
        for face in Face::ALL {
            let [left, top, right, bottom] = model.bones[0].boxes[0].face_rect(face).unwrap();
            assert_eq!(model.sheet.get(left as u32, top as u32)[3], 255, "{face:?}");
            assert_eq!(model.sheet.get(right as u32 - 1, bottom as u32 - 1)[3], 255, "{face:?}");
        }
        assert_eq!(BoxModel::parse(&model.to_text()).unwrap(), model);
    }
}
