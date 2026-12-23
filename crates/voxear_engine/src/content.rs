//! Turns asset references from scene files into GPU meshes and materials,
//! and sounds, importing each source asset once.
//!
//! In a project this reads source files directly, so pressing play never
//! needs a build. Built games read the bundles `vox content build` makes,
//! through the same calls (see [`Content::open_bundles`]).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use voxear_assets::{
    Access, AssetDb, AssetGuid, AssetKind, AssetReader, AssetRef, ClipSettings, FolderReader, MaterialRemap, Mounts,
    SoundImport, TextureImport,
    bundle::{BundleInfo, BundleReader, Catalog},
};
use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    CookedModel, CookedPicture, Glow, ImportedModel, Leaves, ImportedNode, MaterialDesc, MaterialHandle, MeshData, MeshHandle, MeshRenderer,
    IesProfile, MeshTriangles, ModelAnimation, Primitive, Renderer, TextureId, TextureSource,
};
use voxear_scene::Destroying;

use crate::{
    audio::{AudioSource, Sound, SoundCache, SoundId, load_sound},
    import_cache::Kept,
    loading::ReadyModel,
    physics::ColliderMesh,
    prefab::{self, PREFAB_FORMAT, PrefabCache, PrefabFile, PrefabId, PrefabInstance, Template},
};

/// A PBR material as written in `.material` files and inline in scenes.
/// Colours are sRGB, as picked in a colour picker. Each map is a picture
/// the material reads, by its GUID, which multiplies the value beside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialData {
    /// The material this one is a variant of: it takes that one's values,
    /// and its file writes only what it changes (see `material_variants`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<AssetGuid>,
    /// In a variant's file, the keys its parent sets that it puts back to
    /// their defaults. Empty once read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleared: Vec<String>,
    #[serde(default = "default_color")]
    pub color: [f32; 3],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default, skip_serializing_if = "is_black")]
    pub emissive: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_map: Option<AssetGuid>,
    /// Metallic in its blue, roughness in its green, as glTF has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_map: Option<AssetGuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<AssetGuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_map: Option<AssetGuid>,
    /// How high each point of the surface stands, 0 to 1, which
    /// `displacement` moves it out by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_map: Option<AssetGuid>,
    /// Which of an Obj's tints fall where on it: red, green and blue for
    /// the first, second and third, and black for none, where the surface
    /// keeps its own colour. Without one the first tint falls everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint_mask: Option<AssetGuid>,
    /// How far the height map moves the surface, in metres, from its lowest
    /// to its highest; 0 for none. The surface is diced finely enough to
    /// show it near the camera, and the mesh stays its middle.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub displacement: f32,
    /// How many pixels each diced edge spans on screen: less is finer, and
    /// costs more.
    #[serde(default = "default_detail", skip_serializing_if = "is_default_detail")]
    pub detail: f32,
    /// Lit as leaves are: light wrapped round, through the leaf against the
    /// sun, and a rim of the sun's colour.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub foliage: bool,
    /// Drawn from both sides, its back lit as a front is: for leaves on
    /// cards, and scans open behind. It is then not displaced.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub two_sided: bool,
    /// Glass: what lies behind shows through, tinted by the colour, bent a
    /// little and blurred as roughness rises, with the surroundings
    /// reflected in it. It casts no shadow, and light passes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub glass: bool,
    /// Cut out where the colour picture's alpha is under this, as grass
    /// cards and leaves are cut from their pictures; none for solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout: Option<f32>,
    /// Its colour picture's pixels drawn sharp however near, each a square
    /// of one colour, as pixel art is, rather than smoothed into the next.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pixels: bool,
    /// Its pictures are five tiles side by side, for a block's faces that
    /// join those of its kind beside them, as panes of glass do: the face
    /// alone, filled, joined left and right, joined up and down, and joined
    /// all round with its inner corners showing. A block drawn with it
    /// joins (see `voxear_terrain::blocks::mesh`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub connected: bool,
    /// How many metres up from where a model drawn with it meets a terrain
    /// it blends into the ground's own look, as earth creeps up a rock's
    /// foot; 0 for not at all.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ground_blend: f32,
    /// What sound hears it as, with ray-traced audio on: how much of each
    /// band of pitch it soaks up and lets through. Left out, it is guessed
    /// from the look: metal where metallic, glass for glass, else generic;
    /// a block world's chunks are rock unless their blocks' materials say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acoustic: Option<voxear_physics::scene::Acoustic>,
    /// Advanced: glass's index of refraction, 1.5 for window glass; higher
    /// bends and reflects more.
    #[serde(default = "default_ior", skip_serializing_if = "is_default_ior")]
    pub ior: f32,
    /// How much plants drawn with it bend in a Wind Zone's wind, from the
    /// ground up: 1 for foliage unless written, 0 for the rest. Give a
    /// tree's trunk the same as its leaves, so they stay on their branches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_bend: Option<f32>,
    /// How much its leaves flutter in the wind: 1 for foliage unless
    /// written, 0 for the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_flutter: Option<f32>,
    /// What foliage's leaves do through the year in a level with Seasons:
    /// turn each season's colour, or stay as made.
    #[serde(default, skip_serializing_if = "is_turning")]
    pub leaves: Leaves,
    /// How its emission moves: `steady`, or `pulse`, `breathe` or `flicker`
    /// `glow_speed` times a second.
    #[serde(default, skip_serializing_if = "is_steady")]
    pub glow: Glow,
    #[serde(default = "default_glow_speed", skip_serializing_if = "is_default_glow_speed")]
    pub glow_speed: f32,
    /// A custom shader it is drawn with, in place of the standard one: one
    /// built in, or one of the project's (see `shaders`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<crate::shaders::ShaderRef>,
    /// The values it gives its custom shader's properties, by name; the
    /// rest keep the shader's defaults.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub properties: std::collections::BTreeMap<String, PropertyValue>,
}

/// A value a material gives one of its custom shader's properties: a number
/// or a toggle, a vector or colour, or a picture asset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropertyValue {
    Toggle(bool),
    Number(f32),
    Vector(Vec<f32>),
    Picture(AssetGuid),
}

impl Default for MaterialData {
    fn default() -> Self {
        Self {
            parent: None,
            cleared: Vec::new(),
            color: default_color(),
            metallic: 0.0,
            roughness: default_roughness(),
            emissive: [0.0; 3],
            color_map: None,
            metallic_map: None,
            normal_map: None,
            emissive_map: None,
            height_map: None,
            tint_mask: None,
            displacement: 0.0,
            detail: default_detail(),
            foliage: false,
            two_sided: false,
            glass: false,
            cutout: None,
            pixels: false,
            connected: false,
            ground_blend: 0.0,
            acoustic: None,
            ior: default_ior(),
            wind_bend: None,
            wind_flutter: None,
            leaves: Leaves::Turn,
            glow: Glow::Steady,
            glow_speed: default_glow_speed(),
            shader: None,
            properties: std::collections::BTreeMap::new(),
        }
    }
}

/// One of a material's maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialMap {
    Color,
    Metallic,
    Normal,
    Emissive,
    Height,
    TintMask,
}

impl MaterialMap {
    pub const ALL: [Self; 6] =
        [Self::Color, Self::Metallic, Self::Normal, Self::Emissive, Self::Height, Self::TintMask];

    /// Whether its picture holds colours, read as sRGB, rather than values.
    pub fn srgb(self) -> bool {
        matches!(self, Self::Color | Self::Emissive)
    }

    /// The key a material's file names its picture under.
    pub fn key(self) -> &'static str {
        match self {
            Self::Color => "color_map",
            Self::Metallic => "metallic_map",
            Self::Normal => "normal_map",
            Self::Emissive => "emissive_map",
            Self::Height => "height_map",
            Self::TintMask => "tint_mask",
        }
    }
}

fn default_color() -> [f32; 3] {
    [0.8; 3]
}

fn default_roughness() -> f32 {
    0.5
}

fn default_ior() -> f32 {
    1.5
}

fn is_default_ior(ior: &f32) -> bool {
    *ior == default_ior()
}

fn is_steady(glow: &Glow) -> bool {
    *glow == Glow::Steady
}

fn default_glow_speed() -> f32 {
    1.0
}

fn is_default_glow_speed(speed: &f32) -> bool {
    *speed == default_glow_speed()
}

fn is_turning(leaves: &Leaves) -> bool {
    *leaves == Leaves::Turn
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn default_detail() -> f32 {
    6.0
}

fn is_default_detail(detail: &f32) -> bool {
    *detail == default_detail()
}

fn is_black(color: &[f32; 3]) -> bool {
    *color == [0.0; 3]
}

impl MaterialData {
    /// The picture a map reads, if it has one.
    pub fn map(&self, map: MaterialMap) -> Option<AssetGuid> {
        match map {
            MaterialMap::Color => self.color_map,
            MaterialMap::Metallic => self.metallic_map,
            MaterialMap::Normal => self.normal_map,
            MaterialMap::Emissive => self.emissive_map,
            MaterialMap::Height => self.height_map,
            MaterialMap::TintMask => self.tint_mask,
        }
    }

    pub fn set_map(&mut self, map: MaterialMap, picture: Option<AssetGuid>) {
        *match map {
            MaterialMap::Color => &mut self.color_map,
            MaterialMap::Metallic => &mut self.metallic_map,
            MaterialMap::Normal => &mut self.normal_map,
            MaterialMap::Emissive => &mut self.emissive_map,
            MaterialMap::Height => &mut self.height_map,
            MaterialMap::TintMask => &mut self.tint_mask,
        } = picture;
    }

    /// The GPU's material, its maps' textures in [`MaterialMap::ALL`]'s order.
    fn desc(&self, [color, metallic, normal, emissive, height, tint_mask]: [Option<TextureId>; 6]) -> MaterialDesc {
        let [r, g, b] = linear(self.color);
        MaterialDesc {
            base_color: [r, g, b, 1.0],
            metallic: self.metallic,
            roughness: self.roughness,
            emissive: self.emissive,
            base_color_texture: color,
            metallic_roughness_texture: metallic,
            normal_texture: normal,
            emissive_texture: emissive,
            foliage: self.foliage,
            two_sided: self.two_sided,
            glass: self.glass,
            ior: self.ior,
            wind_bend: self.wind_bend(),
            wind_flutter: self.wind_flutter(),
            leaves: self.leaves,
            glow: self.glow,
            glow_speed: self.glow_speed,
            // Without a height map, nothing to move it by.
            height_texture: height,
            displacement: if height.is_some() { self.displacement } else { 0.0 },
            detail: self.detail,
            alpha_cutoff: self.cutout.filter(|cutout| *cutout > 0.0),
            pixels: self.pixels,
            connected: self.connected,
            ground_blend: self.ground_blend.max(0.0),
            acoustic: self.acoustic.map_or(0, |acoustic| acoustic_code(acoustic)),
            tint_mask,
            ..MaterialDesc::default()
        }
    }

    /// Identical inline materials share one GPU material.
    fn key(&self) -> MaterialKey {
        let [r, g, b] = self.color.map(f32::to_bits);
        let [er, eg, eb] = self.emissive.map(f32::to_bits);
        let (metallic, roughness, ior) = (self.metallic.to_bits(), self.roughness.to_bits(), self.ior.to_bits());
        let flags = u32::from(self.foliage) | u32::from(self.glass) << 1 | (self.leaves as u32) << 2 | (self.glow as u32) << 3;
        let flags = flags | u32::from(self.pixels) << 8 | u32::from(self.connected) << 9;
        let flags = flags | u32::from(self.two_sided) << 10;
        let wind = [self.wind_bend().to_bits(), self.wind_flutter().to_bits(), self.glow_speed.to_bits()];
        let (displacement, detail) = (self.displacement.to_bits(), self.detail.to_bits());
        // Cut out or not is in the custom part, so the array keeps its size.
        let values =
            [r, g, b, metallic, roughness, er, eg, eb, flags, ior, wind[0], wind[1], wind[2], displacement, detail];
        // A custom shader and its properties, as written: two materials alike in them are alike.
        let mut custom = self.shader.map(|shader| format!("{shader}{:?}", self.properties)).unwrap_or_default();
        if let Some(cutout) = self.cutout {
            custom.push_str(&format!(" cutout {cutout}"));
        }
        if self.ground_blend > 0.0 {
            custom.push_str(&format!(" ground {}", self.ground_blend));
        }
        if let Some(acoustic) = self.acoustic {
            custom.push_str(&format!(" acoustic {}", acoustic_code(acoustic)));
        }
        (values, MaterialMap::ALL.map(|map| self.map(map)), custom)
    }

    /// How much plants drawn with it bend in the wind: as written, or 1 for
    /// foliage.
    pub fn wind_bend(&self) -> f32 {
        self.wind_bend.unwrap_or(if self.foliage { 1.0 } else { 0.0 })
    }

    /// How much its leaves flutter: as written, or 1 for foliage.
    pub fn wind_flutter(&self) -> f32 {
        self.wind_flutter.unwrap_or(if self.foliage { 1.0 } else { 0.0 })
    }

    /// Clear glass: the built-in material `builtin:glass`.
    pub fn glass() -> Self {
        Self { color: [1.0; 3], roughness: 0.05, glass: true, ..Self::default() }
    }

    /// The built-in material of a name, as `builtin:glass` names one.
    pub fn builtin(name: &str) -> Result<Self> {
        match name {
            "glass" => Ok(Self::glass()),
            _ => bail!("no built-in material named `{name}` (glass exists)"),
        }
    }
}

type MaterialKey = ([u32; 15], [Option<AssetGuid>; 6], String);

/// What [`Content::release_unused`] freed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Released {
    pub prefabs: usize,
    pub models: usize,
    pub meshes: usize,
    pub materials: usize,
    pub textures: usize,
    pub sounds: usize,
}

impl Released {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A world of blocks as read: its file, the ground it makes, and its
/// blocks, that ground with the editor's changes.
#[derive(Clone, Debug)]
pub struct LoadedBlockWorld {
    pub file: voxear_terrain::blocks::file::BlockFile,
    pub base: Arc<voxear_terrain::blocks::BlockMap>,
    /// For a world without end, its changes for chunks not made now: all
    /// of them as it loads, none made yet.
    pub pending: Arc<voxear_terrain::blocks::edits::BlockEdits>,
    pub world: voxear_terrain::blocks::BlockWorld,
    /// The blocks' version its world's faces were made at (see
    /// `Content::blocks_version`).
    pub derived: u64,
}

/// A terrain as its files have it: how large and how fine and its layers,
/// its heights as they made them, its surfaces' shares, and what its
/// brushes painted.
#[derive(Clone, Debug)]
pub struct LoadedTerrain {
    pub file: voxear_terrain::file::TerrainFile,
    pub heights: Arc<voxear_terrain::Heightmap>,
    pub weights: Option<Arc<voxear_terrain::surfaces::Weights>>,
    pub grass: Option<Arc<voxear_terrain::grass::GrassMap>>,
    pub rasters: Arc<voxear_terrain::raster::Rasters>,
    /// The ground its layers dig (see `voxear_terrain::dig`), its holes in
    /// `heights`; none where none dig.
    pub dug: Option<Arc<voxear_terrain::dig::Excavation>>,
}

/// What content has loaded, beside what the GPU holds (see
/// `Renderer::asset_usage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContentUsage {
    pub models: usize,
    pub prefabs: usize,
    pub kept_prefabs: usize,
    pub materials: usize,
}

/// What importing a model again changed (see [`Content::reimport_model`]).
#[derive(Clone, Debug, Default)]
pub struct Reimported {
    /// Its parts that sit elsewhere in it now, as after a change of size.
    pub moved: Vec<MovedPart>,
    /// When its parts changed and it was uploaded anew, the mesh and the
    /// material each old one became, for parts it still has.
    pub meshes: HashMap<MeshHandle, MeshHandle>,
    pub materials: HashMap<MaterialHandle, MaterialHandle>,
}

/// The parts of a model imported again whose place in it changed, from
/// each old part and the new one it became.
fn moved_parts<'a>(pairs: impl Iterator<Item = (&'a ImportedNode, &'a ImportedNode)>) -> Vec<MovedPart> {
    let place = |node: &ImportedNode| (node.position, node.rotation, node.scale);
    pairs
        .filter(|(was, now)| place(was) != place(now))
        .map(|(was, now)| MovedPart { mesh: now.mesh, before: place(was), after: place(now) })
        .collect()
}

/// A part of a model imported again that sits elsewhere in it now: its
/// mesh, and its position, rotation and scale in the model before and after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovedPart {
    pub mesh: MeshHandle,
    pub before: (Vec3, Quat, Vec3),
    pub after: (Vec3, Quat, Vec3),
}

/// Where a material came from, so scenes save it back the way it was written.
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialSource {
    Asset(AssetRef),
    Inline(MaterialData),
}

pub struct Content {
    db: Arc<AssetDb>,
    source: Source,
    /// Asset texts a background load read ahead, by GUID.
    texts: HashMap<AssetGuid, Arc<str>>,
    /// Models the content build cooked, which load without import work.
    cooked: Arc<HashSet<AssetGuid>>,
    /// Assets a server build left out, which the server goes without.
    stripped: Arc<HashSet<AssetGuid>>,
    models: HashMap<AssetGuid, ImportedModel>,
    /// Models replaced by an import with other parts, kept for the undo
    /// steps that may still draw them.
    stale_models: Vec<ImportedModel>,
    meshes: HashMap<AssetRef, MeshHandle>,
    mesh_refs: HashMap<MeshHandle, AssetRef>,
    /// Meshes' triangles as Mesh colliders take them, read from their
    /// models when first asked for; `None` for one that could not be.
    triangles: HashMap<AssetRef, Option<ColliderMesh>>,
    /// The key the next mesh's triangles get, each read anew a new one.
    next_triangles: u64,
    asset_materials: HashMap<AssetRef, MaterialHandle>,
    inline_materials: HashMap<MaterialKey, MaterialHandle>,
    material_sources: HashMap<MaterialHandle, MaterialSource>,
    /// Each loaded model's materials drawn with `.material` assets.
    remaps: HashMap<AssetGuid, MaterialRemap>,
    /// Model files' skeletons, skins and clips read without the GPU, for
    /// clips played from files not loaded to draw; `None` for one without.
    clip_files: HashMap<AssetGuid, Option<Arc<ModelAnimation>>>,
    /// What part of a body each bone moves, for the model files read that say: box models.
    file_roles: HashMap<AssetGuid, Arc<[voxear_render::BoneRole]>>,
    /// Clip files being read behind the game, for the clips scripts ask for.
    clip_reads: crate::clip_reads::ClipReads,
    /// Models read from their own files, kept cooked: none for built content.
    import_cache: crate::import_cache::ImportCache,
    /// Each clip file's clip settings, from its `.meta`.
    clip_settings: HashMap<AssetGuid, ClipSettings>,
    /// Goes up whenever a clip file or its settings change.
    clips_version: u64,
    /// Motion Sets read, by GUID; `None` for one that could not be.
    motion_sets: HashMap<AssetGuid, Option<Arc<crate::animation::MotionSet>>>,
    animation_graphs: HashMap<AssetGuid, Option<Arc<crate::animation::AnimationGraph>>>,
    /// Gun Handlings read, by GUID; `None` for one that could not be. And
    /// how many times one was saved, for what resolved them to ask again.
    gun_handlings: HashMap<AssetGuid, Option<Arc<crate::guns::handling::GunHandling>>>,
    /// The particle effects read so far, none for one that could not be.
    particle_effects: HashMap<AssetGuid, Option<Arc<voxear_render::ParticleEffect>>>,
    handlings_version: u64,
    /// Terrains read, by GUID; `None` for one that could not be. And those
    /// changed since they were last written, as the editor changes them.
    terrains: HashMap<AssetGuid, Option<Arc<LoadedTerrain>>>,
    unsaved_terrains: std::collections::BTreeSet<AssetGuid>,
    /// Each world of blocks' file and what it makes, read once.
    block_worlds: HashMap<AssetGuid, Option<Arc<LoadedBlockWorld>>>,
    unsaved_block_worlds: std::collections::BTreeSet<AssetGuid>,
    /// The worlds of blocks said to be full already (see `blocks::say_full`).
    full_block_worlds: std::collections::BTreeSet<AssetGuid>,
    /// Blocks the worlds of blocks list, by GUID, read once.
    blocks: HashMap<AssetGuid, Option<Arc<voxear_terrain::blocks::block::BlockDef>>>,
    blocks_version: u64,
    biomes: HashMap<AssetGuid, Option<Arc<voxear_terrain::generate::BiomeDef>>>,
    structures: HashMap<AssetGuid, Option<Arc<voxear_terrain::blocks::structure::StructureDef>>>,
    plants: HashMap<AssetGuid, Option<Arc<voxear_terrain::blocks::plant::PlantDef>>>,
    /// Voxel Prints read, each once, until it is saved again.
    voxel_prints: HashMap<AssetGuid, Option<Arc<voxear_render::VoxelPrint>>>,
    /// The blocks the project's plants grow as their wood, found once as a
    /// block is first read, and again once a plant is saved.
    plant_woods: Option<std::collections::HashSet<AssetGuid>>,
    /// Heightmap pictures terrains' layers read, by GUID.
    terrain_greys: HashMap<AssetGuid, Option<Arc<voxear_terrain::import::Greys>>>,
    /// Meshes' tops terrains' stamps lay, and how large each mesh is, by
    /// the mesh's reference.
    terrain_tops: HashMap<AssetRef, Option<(Arc<voxear_terrain::import::Greys>, [f32; 3])>>,
    /// World generators terrains' Generate layers read, by GUID.
    world_gens: HashMap<AssetGuid, Option<Arc<voxear_terrain::generate::WorldGen>>>,
    /// Pictures materials read, by GUID and whether they are read as sRGB.
    pictures: HashMap<(AssetGuid, bool), TextureId>,
    /// Each picture's size as uploaded, in pixels.
    picture_sizes: HashMap<(AssetGuid, bool), [u32; 2]>,
    /// Pictures for UI, their colours multiplied by their alpha, with their sizes.
    ui_pictures: HashMap<AssetGuid, (TextureId, [u32; 2])>,
    /// Motion vectors worked out from Particle Systems' flipbooks, by their
    /// pictures and how many pictures they hold across and down.
    particle_motions: HashMap<(AssetGuid, [u32; 2]), TextureId>,
    /// Box models' looks drawn with another picture for their sheet, by the
    /// model and the picture.
    box_sheets: HashMap<(AssetGuid, AssetGuid), MaterialHandle>,
    /// Box models read for stamping into Voxel Volumes, kept while unchanged.
    box_models: HashMap<AssetGuid, crate::voxel_volumes::SharedModel>,
    /// IES profiles uploaded for lights, by their assets.
    light_profiles: HashMap<AssetGuid, TextureId>,
    /// The project's custom shaders, read when the assets are scanned.
    shaders: crate::shaders::ShaderRegistry,
    /// Colour grading lookup tables uploaded, by their pictures.
    luts: HashMap<AssetGuid, TextureId>,
    /// Each world of blocks' painted maps, by its asset, as read from its
    /// `.maps` file or begun by painting, and the version last written.
    painted: HashMap<AssetGuid, (voxear_terrain::generate::painted::Painted, u64)>,
    /// The light of each picture a sky was drawn with: its sky, its horizon
    /// and its ground (see `voxear_render::picture_sky_light`).
    sky_lights: HashMap<AssetGuid, [voxear_core::math::Vec3; 3]>,
    prefabs: PrefabCache,
    sounds: SoundCache,
    /// What a world set aside still draws and plays, as the editor's edited
    /// level while the game plays, which `release_unused` keeps.
    aside: InUse,
    /// The texture pack worn, and what the renderer holds for it (see
    /// `texture_packs`).
    textures: crate::texture_packs::Worn,
}

/// The meshes, materials, prefab instances and sounds a world uses.
#[derive(Default)]
struct InUse {
    meshes: HashSet<MeshHandle>,
    materials: HashSet<MaterialHandle>,
    prefabs: HashSet<AssetGuid>,
    sounds: HashSet<SoundId>,
}

impl InUse {
    fn of(world: &World) -> Self {
        let mut used = Self::default();
        for renderer in world.query_ref::<&MeshRenderer>().without::<Destroying>() {
            used.meshes.insert(renderer.mesh);
            used.materials.insert(renderer.material);
        }
        for model in world.query_ref::<&voxear_render::ModelRenderer>().without::<Destroying>() {
            used.meshes.extend(model.parts.iter().map(|part| part.mesh));
            used.materials.extend(model.parts.iter().map(|part| part.material));
        }
        for foliage in world.query_ref::<&voxear_render::Foliage>().without::<Destroying>() {
            used.meshes.insert(foliage.mesh);
            used.materials.insert(foliage.material);
        }
        // Terrains' and worlds of blocks' looks: their materials, their surfaces' and their grass's.
        for look in world.query_ref::<&voxear_render::TerrainLook>().without::<Destroying>() {
            used.materials.insert(look.material);
            used.materials.extend(look.surfaces.iter().map(|surface| surface.material));
            for grass in look.grass.iter().flatten() {
                used.meshes.insert(grass.mesh);
                used.materials.insert(grass.material);
            }
        }
        for look in world.query_ref::<&voxear_render::BlockLook>().without::<Destroying>() {
            used.materials.insert(look.material);
            used.materials.extend(look.surfaces.iter().map(|surface| surface.material));
            for cover in look.ground_cover.iter() {
                used.meshes.insert(cover.mesh);
                used.materials.insert(cover.material);
            }
        }
        used.prefabs = world.query_ref::<&PrefabInstance>().without::<Destroying>().into_iter().map(|p| p.0).collect();
        let heard = world.query_ref::<&AudioSource>().without::<Destroying>().into_iter().filter_map(|s| s.sound);
        used.sounds = heard.collect();
        used
    }
}

/// Where asset files are read from.
enum Source {
    /// The project's folder, and its packages' beside it.
    Folder(FolderReader, Mounts),
    /// The reader, and every catalog layer with its folder, base first.
    Bundles(BundleReader, Vec<(PathBuf, Arc<Catalog>)>),
}

impl Content {
    /// Scans the project's assets and its packages', creating `.meta` files
    /// for new ones of its own, and reads them from their folders.
    pub fn open(root: &Path) -> Result<Self> {
        Self::open_mounted(crate::package_assets::mounts_or_project(root))
    }

    /// [`open`](Self::open), with the packages' assets mounted as `mounts`
    /// says rather than as the project's `packages.toml` resolves.
    pub fn open_mounted(mounts: Mounts) -> Result<Self> {
        let (db, report) = AssetDb::scan_mounted(mounts.clone())?;
        for path in &report.created {
            tracing::info!("new asset: {path}");
        }
        for path in &report.reassigned {
            tracing::warn!("{path} had the same GUID as another asset (copied with its .meta?); it has a new one");
        }
        let import_cache = crate::import_cache::ImportCache::open(mounts.root());
        let mut content = Self::with_source(db, Source::Folder(FolderReader::mounted(mounts.clone()), mounts));
        content.import_cache = import_cache;
        content.read_shaders();
        Ok(content)
    }

    /// Reads assets from built bundles in `content_dir` (see
    /// `vox content build`), as a player does. Only assets the build
    /// included can load.
    pub fn open_bundles(root: &Path, content_dir: &Path) -> Result<Self> {
        let catalog = Catalog::read(content_dir)?;
        let db = AssetDb::from_entries(root, catalog.entries()?);
        let reader = BundleReader::new(content_dir, &catalog);
        let cooked = catalog.assets.iter().filter(|a| a.cooked).map(|a| a.guid.parse()).collect::<Result<_>>()?;
        let stripped = catalog.stripped_guids()?.into_iter().collect();
        let layers = vec![(content_dir.to_path_buf(), Arc::new(catalog))];
        let mut content = Self::with_source(db, Source::Bundles(reader, layers));
        content.cooked = Arc::new(cooked);
        content.stripped = Arc::new(stripped);
        content.read_shaders();
        Ok(content)
    }

    /// Layers more built content on top, such as a mod, a patch or DLC. An
    /// asset with the GUID of one already here replaces it (give a
    /// replacement the original's `.meta`); one with a new GUID is added.
    /// Path lookups find the topmost layer's asset. Mount before loading:
    /// what is loaded already stays as it was.
    pub fn mount(&mut self, content_dir: &Path) -> Result<()> {
        let catalog = Catalog::read(content_dir)?;
        let Source::Bundles(reader, layers) = &mut self.source else {
            bail!("only built content can have layers; open it with Content::open_bundles");
        };
        reader.mount(content_dir, &catalog);
        let mut db = (*self.db).clone();
        let mut cooked = (*self.cooked).clone();
        let mut stripped = (*self.stripped).clone();
        let entries = catalog.entries()?;
        for (index, entry) in entries.into_iter().enumerate() {
            match catalog.assets.get(index) {
                Some(asset) if asset.cooked => drop(cooked.insert(entry.guid)),
                Some(_) => drop(cooked.remove(&entry.guid)),
                None => drop(stripped.insert(entry.guid)),
            }
            if index < catalog.assets.len() {
                stripped.remove(&entry.guid);
            }
            db.insert(entry);
        }
        self.db = Arc::new(db);
        self.cooked = Arc::new(cooked);
        self.stripped = Arc::new(stripped);
        layers.push((content_dir.to_path_buf(), Arc::new(catalog)));
        tracing::info!("mounted {} over the content", content_dir.display());
        Ok(())
    }

    fn with_source(db: AssetDb, source: Source) -> Self {
        Self {
            db: Arc::new(db),
            source,
            texts: HashMap::new(),
            cooked: Arc::default(),
            stripped: Arc::default(),
            models: HashMap::new(),
            stale_models: Vec::new(),
            meshes: HashMap::new(),
            mesh_refs: HashMap::new(),
            triangles: HashMap::new(),
            next_triangles: 1,
            asset_materials: HashMap::new(),
            inline_materials: HashMap::new(),
            material_sources: HashMap::new(),
            remaps: HashMap::new(),
            clip_files: HashMap::new(),
            file_roles: HashMap::new(),
            clip_reads: Default::default(),
            import_cache: Default::default(),
            clip_settings: HashMap::new(),
            clips_version: 0,
            motion_sets: HashMap::new(),
            animation_graphs: HashMap::new(),
            gun_handlings: HashMap::new(),
            particle_effects: HashMap::new(),
            terrains: HashMap::new(),
            unsaved_terrains: Default::default(),
            block_worlds: HashMap::new(),
            unsaved_block_worlds: Default::default(),
            full_block_worlds: Default::default(),
            blocks: HashMap::new(),
            blocks_version: 0,
            biomes: HashMap::new(),
            structures: HashMap::new(),
            plants: HashMap::new(),
            voxel_prints: HashMap::new(),
            plant_woods: None,
            terrain_greys: HashMap::new(),
            terrain_tops: HashMap::new(),
            world_gens: HashMap::new(),
            handlings_version: 0,
            pictures: HashMap::new(),
            picture_sizes: HashMap::new(),
            ui_pictures: HashMap::new(),
            particle_motions: HashMap::new(),
            box_sheets: HashMap::new(),
            box_models: HashMap::new(),
            light_profiles: HashMap::new(),
            shaders: crate::shaders::ShaderRegistry::default(),
            luts: HashMap::new(),
            painted: HashMap::new(),
            sky_lights: HashMap::new(),
            prefabs: PrefabCache::default(),
            sounds: SoundCache::default(),
            aside: InUse::default(),
            textures: Default::default(),
        }
    }

    /// The texture pack worn, and what the renderer holds for it.
    pub(crate) fn textures(&self) -> &crate::texture_packs::Worn {
        &self.textures
    }

    pub(crate) fn textures_mut(&mut self) -> &mut crate::texture_packs::Worn {
        &mut self.textures
    }

    /// Has every world of blocks take its blocks up again, as after the
    /// texture pack worn changed how they are drawn.
    pub(crate) fn blocks_changed(&mut self) {
        self.blocks_version += 1;
    }

    /// The painted maps of the world of blocks `guid`, where it has a `.maps`
    /// file beside it or painting began them; with `begin`, begun empty
    /// where it has none.
    pub fn painted(&mut self, guid: AssetGuid, begin: bool) -> Option<voxear_terrain::generate::painted::Painted> {
        use voxear_terrain::generate::painted::{Painted, PaintedMaps};
        if let Some((painted, _)) = self.painted.get(&guid) {
            return Some(painted.clone());
        }
        let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::BlockWorld).map(|e| e.path.clone())?;
        let id = voxear_terrain::layers::stable_hash(guid.to_string().as_bytes());
        let read = self.read(&maps_file(&path)).ok().and_then(|bytes| PaintedMaps::from_bytes(&bytes).ok());
        let maps = match read {
            Some(maps) => maps,
            None if begin => PaintedMaps::default(),
            None => return None,
        };
        let painted = Painted::new(id, maps);
        self.painted.insert(guid, (painted.clone(), painted.maps().version));
        Some(painted)
    }

    /// The painted maps changed since they were last written, each with its
    /// world's path; marked written.
    pub(crate) fn take_unsaved_painted(
        &mut self,
    ) -> Vec<(String, std::sync::Arc<voxear_terrain::generate::painted::PaintedMaps>)> {
        let mut unsaved = Vec::new();
        for (guid, (painted, saved)) in &mut self.painted {
            let maps = painted.maps();
            if maps.version == *saved {
                continue;
            }
            *saved = maps.version;
            if let Some(entry) = self.db.get(*guid) {
                unsaved.push((entry.path.clone(), maps));
            }
        }
        unsaved
    }

    /// Reads one of an asset's files by project path.
    pub fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        self.reader().read(path)
    }

    pub fn read_text(&mut self, path: &str) -> Result<String> {
        self.reader().read_text(path)
    }

    /// The bundles opened so far, when reading built content.
    pub fn opened_bundles(&self) -> Vec<&BundleInfo> {
        match &self.source {
            Source::Bundles(reader, _) => reader.opened().collect(),
            Source::Folder(..) => Vec::new(),
        }
    }

    fn reader(&mut self) -> &mut dyn AssetReader {
        match &mut self.source {
            Source::Folder(reader, _) => reader,
            Source::Bundles(reader, _) => reader,
        }
    }

    /// A second reader over the same content, for a loading thread.
    pub(crate) fn worker_reader(&self) -> Box<dyn AssetReader> {
        worker_reader(&self.source)
    }

    pub(crate) fn shared_db(&self) -> Arc<AssetDb> {
        self.db.clone()
    }

    pub(crate) fn cooked_models(&self) -> Arc<HashSet<AssetGuid>> {
        self.cooked.clone()
    }

    /// The text of an asset of the expected kind, with its project path. A
    /// background load may have read it already.
    pub fn asset_text(&mut self, guid: AssetGuid, kind: AssetKind) -> Result<(String, String)> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == kind, "{} is not a {kind:?} asset", entry.path);
        let path = entry.path.clone();
        if let Some(text) = self.texts.get(&guid) {
            return Ok((text.to_string(), path));
        }
        Ok((self.read_text(&path)?, path))
    }

    /// Whether a server build left this asset out.
    pub fn is_stripped(&self, guid: AssetGuid) -> bool {
        self.stripped.contains(&guid)
    }

    /// The assets a server build left out, for a background load to pass by.
    pub(crate) fn stripped_assets(&self) -> Arc<HashSet<AssetGuid>> {
        self.stripped.clone()
    }

    /// Assets that are loaded already, which a background load can skip.
    pub(crate) fn loaded(&self) -> HashSet<AssetGuid> {
        let files = self.texts.keys().chain(self.models.keys()).chain(self.prefabs.files.keys()).copied();
        files.chain(self.sounds.loaded_guids()).collect()
    }

    /// Keeps texts a background load read, so later loads need no IO.
    pub(crate) fn adopt_texts(&mut self, texts: HashMap<AssetGuid, Arc<str>>) {
        self.texts.extend(texts);
    }

    /// Keeps sounds a background load read and decoded, so the scenes that
    /// play them come in with no IO or decoding.
    pub(crate) fn adopt_sounds(&mut self, sounds: Vec<(AssetGuid, Sound)>) {
        for (guid, sound) in sounds {
            self.sounds.adopt(guid, sound);
        }
    }

    /// Where models made from their own files are kept cooked, for a
    /// background load to read them back from.
    pub(crate) fn import_cache(&self) -> crate::import_cache::ImportCache {
        self.import_cache.clone()
    }

    /// Uploads a model a background load prepared, unless it is loaded
    /// already, with the next frame's commands, so the game does not wait
    /// for the GPU to finish the frames it is drawing.
    pub(crate) fn adopt_model(&mut self, renderer: &mut Renderer, guid: AssetGuid, model: ReadyModel) -> Result<()> {
        if self.models.contains_key(&guid) {
            return Ok(());
        }
        // Registered within the same uploads, so a material it remaps is written after the model's own.
        renderer.upload_with_frame(|renderer| {
            let model = match model {
                ReadyModel::Cooked(model) => renderer.upload_cooked(&model)?,
                ReadyModel::Prepared(prepared, key) => {
                    let model = renderer.upload_model(&prepared)?;
                    self.import_cache.keep(key, Kept::Whole, prepared);
                    model
                }
            };
            self.register_model(renderer, guid, model);
            Ok(())
        })
    }

    /// The picture a game's build packed a sprite atlas's sheets into,
    /// shipped beside it (see `two_d::atlases`), uploaded once.
    pub fn atlas_picture(&mut self, renderer: &mut Renderer, atlas: AssetGuid) -> Result<TextureId> {
        if let Some(&texture) = self.pictures.get(&(atlas, true)) {
            return Ok(texture);
        }
        let entry = self.db.get(atlas).with_context(|| format!("no asset with GUID {atlas}"))?;
        ensure!(entry.kind == AssetKind::SpriteAtlas, "{} is not a sprite atlas", entry.path);
        let path = crate::two_d::atlases::packed_file(&entry.path);
        let bytes = self.read(&path)?;
        let picture = image::load_from_memory(&bytes).with_context(|| format!("reading {path}"))?.to_rgba8();
        let (width, height) = picture.dimensions();
        let texture = renderer.add_texture(&TextureSource { name: &path, width, height, rgba: picture.as_raw(), srgb: true })?;
        self.pictures.insert((atlas, true), texture);
        self.picture_sizes.insert((atlas, true), [width, height]);
        Ok(texture)
    }

    /// How many pixels across and up a picture loaded through
    /// [`picture`](Self::picture) is.
    pub fn picture_size(&self, guid: AssetGuid, srgb: bool) -> Option<[u32; 2]> {
        self.picture_sizes.get(&(guid, srgb)).copied()
    }

    /// A picture's colours as its file has them, read as its import
    /// settings say: sRGB bytes with alpha, rows from the top, and its size.
    pub fn picture_pixels(&mut self, guid: AssetGuid) -> Result<(Vec<u8>, [u32; 2])> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Texture, "{} is not a picture", entry.path);
        let path = entry.path.clone();
        let picture = self.source_picture(&path)?;
        let (width, height) = picture.dimensions();
        Ok((picture.into_raw(), [width, height]))
    }

    pub fn db(&self) -> &AssetDb {
        &self.db
    }

    /// Forgets what was read of an asset, so it is read from its file again
    /// when next used, as after a prefab opened on its own is saved: new
    /// instances, and the level reopened, show the change.
    pub fn forget(&mut self, path: &str) {
        let Some(guid) = self.db.guid_of(path) else { return };
        self.texts.remove(&guid);
        self.box_sheets.retain(|&(model, picture), _| model != guid && picture != guid);
        self.box_models.remove(&guid);
        self.voxel_prints.remove(&guid);
        self.prefabs.files.remove(&guid);
        if let Some(&id) = self.prefabs.ids.get(&guid)
            && let Some(template) = self.prefabs.templates.get_mut(id.0 as usize)
        {
            *template = None;
        }
    }

    /// Forgets what was read of every asset of a kind, as after files of it
    /// changed, so each is read again when next used.
    pub fn forget_kind(&mut self, kind: AssetKind) {
        let db = &self.db;
        self.texts.retain(|guid, _| db.get(*guid).is_none_or(|entry| entry.kind != kind));
    }

    /// Looks at the project's folder again after files came or went, as the
    /// editor's Project panel makes and removes them, giving new ones their
    /// GUIDs. Content read from bundles does not change.
    pub fn rescan(&mut self) -> Result<()> {
        let Source::Folder(_, mounts) = &self.source else { return Ok(()) };
        let (db, report) = AssetDb::scan_mounted(mounts.clone())?;
        for path in &report.created {
            tracing::info!("new asset: {path}");
        }
        self.db = Arc::new(db);
        self.read_shaders();
        Ok(())
    }

    /// Reads the project's custom shaders again, as after one was added or
    /// changed, numbering them afresh, and which built-in ones its materials
    /// pick.
    pub fn read_shaders(&mut self) {
        let found: Vec<(AssetGuid, String)> = self
            .db
            .entries()
            .filter(|entry| matches!(entry.kind, AssetKind::Shader | AssetKind::VoxShade))
            .map(|entry| (entry.guid, entry.path.clone()))
            .collect();
        let read = found.into_iter().filter_map(|(guid, path)| match self.read_text(&path) {
            Ok(source) => Some((guid, path, source)),
            Err(error) => {
                tracing::error!("reading the shader {path}: {error:#}");
                None
            }
        });
        let read: Vec<_> = read.collect();
        // The built-in shaders its material assets pick, which are compiled in with its own. A built game's were
        // compiled when it was built, and reading every material would open every bundle.
        let built = matches!(self.source, Source::Bundles(..));
        let materials: Vec<String> = self
            .db
            .entries()
            .filter(|entry| !built && entry.kind == AssetKind::Material)
            .map(|entry| entry.path.clone())
            .collect();
        let picked: Vec<_> = materials
            .iter()
            .filter_map(|path| self.read_text(path).ok())
            .map(|text| toml::from_str::<MaterialData>(&text).ok().and_then(|data| data.shader))
            .collect();
        self.shaders = crate::shaders::ShaderRegistry::new(read, &crate::shaders::builtins_used(picked));
    }

    /// The project's custom shaders, numbered as the renderer draws them.
    pub fn shaders(&self) -> &crate::shaders::ShaderRegistry {
        &self.shaders
    }

    /// The folders of built content its build baked endless Voxel Volumes'
    /// columns into, topmost first; none for content read from the project's
    /// folder.
    pub fn built_voxel_columns(&self) -> Vec<std::path::PathBuf> {
        let Source::Bundles(_, layers) = &self.source else { return Vec::new() };
        let folders = layers.iter().rev().map(|(dir, _)| dir.join(crate::content_build::VOXEL_COLUMNS_FOLDER));
        folders.filter(|dir| dir.is_dir()).collect()
    }

    /// The folders of built content its build copied streamed Block Worlds'
    /// baked far views into, topmost first; none for content read from the
    /// project's folder.
    pub fn built_far_views(&self) -> Vec<std::path::PathBuf> {
        let Source::Bundles(_, layers) = &self.source else { return Vec::new() };
        let folders = layers.iter().rev().map(|(dir, _)| dir.join(crate::content_build::FAR_VIEW_FOLDER));
        folders.filter(|dir| dir.is_dir()).collect()
    }

    /// Where streamed Block Worlds keep their far views, each in a folder by
    /// its GUID: a built game's beside its saves, reading what its build
    /// baked (see [`Content::built_far_views`]); else the project's own.
    pub fn far_view_folder(&self) -> Option<std::path::PathBuf> {
        match self.is_built() {
            true => voxear_scripting::saves_folder().map(|saves| saves.join(crate::content_build::FAR_VIEW_FOLDER)),
            false => Some(self.db().root().join(".voxear").join(crate::content_build::FAR_VIEW_FOLDER)),
        }
    }

    /// Whether the content is read from a build, not the project's folder.
    pub fn is_built(&self) -> bool {
        matches!(self.source, Source::Bundles(..))
    }

    /// The folders of built content its build compiled the game's shader
    /// packs into, topmost first; none for content read from the project's
    /// folder.
    pub fn built_shader_packs(&self) -> Vec<std::path::PathBuf> {
        let Source::Bundles(_, layers) = &self.source else { return Vec::new() };
        let folders = layers.iter().rev().map(|(dir, _)| dir.join(crate::content_build::SHADER_PACKS_FOLDER));
        folders.filter(|dir| dir.is_dir()).collect()
    }

    /// The modules the content build compiled the custom shaders into, by
    /// name, from the topmost layer of built content that has them; `None`
    /// for content read from the project's folder, or built without any.
    pub fn built_shaders(&self) -> Option<Result<Vec<(String, Vec<u8>)>>> {
        let Source::Bundles(_, layers) = &self.source else { return None };
        let folders = layers.iter().rev().map(|(dir, _)| dir.join(crate::content_build::SHADERS_FOLDER));
        let folder = folders.into_iter().find(|dir| dir.is_dir())?;
        let read = || {
            let mut modules = Vec::new();
            for entry in std::fs::read_dir(&folder)? {
                let path = entry?.path();
                if path.extension().is_some_and(|extension| extension == "spv") {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    modules.push((name, std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?));
                }
            }
            Ok(modules)
        };
        Some(read())
    }

    /// Uploads again every loaded material asset that names a custom
    /// shader, as after the project's shaders changed: their numbers,
    /// properties and defaults may have.
    pub fn refresh_shaded_materials(&mut self, renderer: &mut Renderer) -> Result<()> {
        let loaded: Vec<(AssetGuid, MaterialHandle)> = self
            .asset_materials
            .iter()
            .filter_map(|(reference, handle)| match reference {
                AssetRef::Asset { guid, part: None } => Some((*guid, *handle)),
                _ => None,
            })
            .collect();
        for (guid, handle) in loaded {
            if self.db.get(guid).map(|entry| entry.kind) != Some(AssetKind::Material) {
                continue;
            }
            let data = self.material_data(guid)?;
            if data.shader.is_some() {
                let look = self.material_look(renderer, guid, &data)?;
                renderer.update_material(handle, &look)?;
            }
        }
        Ok(())
    }

    /// Mounts the project's packages again, as they are after its
    /// `packages.toml` changed, and looks at every asset again. What is
    /// loaded already stays as it was.
    pub fn remount_packages(&mut self) -> Result<()> {
        let Source::Folder(reader, mounts) = &mut self.source else { return Ok(()) };
        *mounts = crate::package_assets::mounts(mounts.root())?;
        *reader = FolderReader::mounted(mounts.clone());
        self.rescan()
    }

    /// The project's folders and packages, where content is read from a
    /// project's folder: none for built content.
    pub fn mounts(&self) -> Option<&voxear_assets::Mounts> {
        match &self.source {
            Source::Folder(_, mounts) => Some(mounts),
            _ => None,
        }
    }

    /// Saves a `.material` asset, and shows the change at once wherever it is
    /// drawn.
    pub fn save_material(&mut self, renderer: &mut Renderer, path: &str, data: &MaterialData) -> Result<()> {
        let Source::Folder(_, mounts) = &self.source else { bail!("materials in built content cannot change") };
        let (mount, _) = mounts.locate(path);
        if mounts.access(&mount) == Access::ReadOnly {
            bail!("{path} is in a package from the package cache, which is not changed");
        }
        let file = mounts.file(path);
        let text = match data.parent {
            Some(parent) => crate::material_variants::variant_text(data, &self.material_data(parent)?)?,
            None => toml::to_string(data)?,
        };
        std::fs::write(&file, text).with_context(|| format!("writing {}", file.display()))?;
        let Some(guid) = self.db.guid_of(path) else { return Ok(()) };
        self.texts.remove(&guid);
        // Its variants change with it, where they do not set their own.
        for variant in self.material_variants(guid) {
            self.upload_material_again(renderer, variant)?;
        }
        // A block drawn with it may be seen through now, or no longer: worlds of blocks take their blocks up again.
        self.blocks_version += 1;
        let own = self.asset_materials.get(&AssetRef::asset(guid, None)).copied();
        let remapped = self.remapped_to(guid);
        if own.is_none() && remapped.is_empty() {
            return Ok(());
        }
        let look = self.material_look(renderer, guid, data)?;
        if let Some(handle) = own {
            renderer.update_material(handle, &look)?;
        }
        for (model, part) in remapped {
            self.show_remapped(renderer, model, &part, &look)?;
        }
        Ok(())
    }

    /// Uploads the `.material` asset at `guid` again wherever it is drawn,
    /// as its file and the texture pack worn have it now. One not loaded is
    /// left alone: it is read as they have it when it loads.
    pub(crate) fn upload_material_again(&mut self, renderer: &mut Renderer, guid: AssetGuid) -> Result<()> {
        let own = self.asset_materials.get(&AssetRef::asset(guid, None)).copied();
        let remapped = self.remapped_to(guid);
        if own.is_none() && remapped.is_empty() {
            return Ok(());
        }
        let data = self.material_data(guid)?;
        let look = self.material_look(renderer, guid, &data)?;
        if let Some(handle) = own {
            renderer.update_material(handle, &look)?;
        }
        for (model, part) in remapped {
            self.show_remapped(renderer, model, &part, &look)?;
        }
        Ok(())
    }

    pub fn parse(&self, reference: &str) -> Result<AssetRef> {
        AssetRef::parse(reference, &self.db)
    }

    /// The drawable parts of a model, imported on first use.
    pub fn model(&mut self, renderer: &mut Renderer, guid: AssetGuid) -> Result<&[ImportedNode]> {
        if !self.models.contains_key(&guid) {
            let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
            if entry.kind != AssetKind::Model {
                bail!("{} is not a model", entry.path);
            }
            let path = entry.path.clone();
            let model = if self.cooked.contains(&guid) {
                renderer.upload_cooked(&CookedModel::from_bytes(&path, &self.read(&path)?)?)?
            } else {
                // Made from its files, or read back as it was made from the same files before.
                let cache = self.import_cache.clone();
                let reader = self.reader();
                let key = cache.key(&path, Kept::Whole, &mut |file| reader.read(file));
                match key.as_deref().and_then(|key| cache.get(key, &path)) {
                    Some(cooked) => {
                        voxear_core::profile_scope!("Upload Model");
                        renderer.upload_cooked(&cooked)?
                    }
                    None => {
                        let prepared = {
                            voxear_core::profile_scope!("Prepare Model");
                            voxear_render::prepare_model(&path, &mut |file| reader.read(file))?
                        };
                        let model = {
                            voxear_core::profile_scope!("Upload Model");
                            renderer.upload_model(&prepared)?
                        };
                        cache.keep(key, Kept::Whole, prepared);
                        model
                    }
                }
            };
            self.register_model(renderer, guid, model);
        }
        Ok(&self.models[&guid].nodes)
    }

    /// A loaded model's skeleton, skins and clips, when it is made to
    /// animate (see [`model`](Self::model)).
    pub fn model_animation(&self, guid: AssetGuid) -> Option<std::sync::Arc<voxear_render::ModelAnimation>> {
        self.models.get(&guid)?.animation.clone()
    }

    /// A model file's skeleton, skins and clips: the loaded model's, or read
    /// without the GPU for one not loaded to draw. `None` for a file without
    /// any, or not a model.
    pub fn clip_file(&mut self, guid: AssetGuid) -> Option<Arc<ModelAnimation>> {
        if let Some(model) = self.models.get(&guid) {
            return model.animation.clone();
        }
        // One queued behind the game is read here; one a thread has begun is waited for.
        let unstarted = self.clip_reads.take_unstarted(guid);
        self.take_clip_reads(Some(guid));
        if let Some(found) = self.clip_files.get(&guid) {
            return found.clone();
        }
        let job = match unstarted {
            Some(job) => Ok(job),
            None => self.clip_job(guid),
        };
        let file = job.and_then(|job| crate::clip_reads::read(&job, self.reader()));
        self.keep_clip_file(guid, file)
    }

    /// A model file's skeleton, skins and clips, as [`clip_file`](Self::clip_file)
    /// gives them, without waiting: `None` while the file is read behind
    /// the game, a read begun here when it has not been.
    pub fn ask_clip_file(&mut self, guid: AssetGuid) -> Option<Option<Arc<ModelAnimation>>> {
        if let Some(model) = self.models.get(&guid) {
            return Some(model.animation.clone());
        }
        self.take_clip_reads(None);
        if let Some(found) = self.clip_files.get(&guid) {
            return Some(found.clone());
        }
        match self.clip_job(guid) {
            Ok(job) => {
                let source = &self.source;
                self.clip_reads.start(job, || worker_reader(source));
                None
            }
            Err(error) => Some(self.keep_clip_file(guid, Err(error))),
        }
    }

    /// Whether clip files are still being read behind the game.
    pub fn reading_clips(&self) -> bool {
        self.clip_reads.any()
    }

    /// Reads the clip files at `guids` not read yet, all at once on threads
    /// of their own, and waits for them.
    pub fn read_clip_files(&mut self, guids: &[AssetGuid]) {
        self.take_clip_reads(None);
        let mut jobs = Vec::new();
        for &guid in guids {
            let read = self.models.contains_key(&guid) || self.clip_files.contains_key(&guid);
            if read || jobs.iter().any(|job: &crate::clip_reads::ClipJob| job.guid == guid) {
                continue;
            }
            // One a thread behind the game has begun is waited for when asked for.
            if self.clip_reads.is_reading(guid) && self.clip_reads.take_unstarted(guid).is_none() {
                continue;
            }
            match self.clip_job(guid) {
                Ok(job) => jobs.push(job),
                Err(error) => {
                    self.keep_clip_file(guid, Err(error));
                }
            }
        }
        if jobs.is_empty() {
            return;
        }
        voxear_core::profile_scope!("Read Clip Files");
        let source = &self.source;
        let read = crate::clip_reads::read_all(jobs, || worker_reader(source));
        for (job, file) in read {
            self.keep_clip_file(job.guid, file);
        }
    }

    /// What reading the clip file at `guid` takes.
    fn clip_job(&self, guid: AssetGuid) -> Result<crate::clip_reads::ClipJob> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Model, "{} is not a model", entry.path);
        let (path, cooked, cache) = (entry.path.clone(), self.cooked.contains(&guid), self.import_cache.clone());
        Ok(crate::clip_reads::ClipJob { guid, path, cooked, cache })
    }

    /// Keeps what a clip file gave, or that it could not be read.
    fn keep_clip_file(
        &mut self,
        guid: AssetGuid,
        file: Result<crate::clip_reads::ClipFile>,
    ) -> Option<Arc<ModelAnimation>> {
        let found = match file {
            Ok(file) => {
                self.file_roles.insert(guid, file.roles);
                file.animation
            }
            Err(error) => {
                tracing::warn!("no clips from {guid}: {error:#}");
                None
            }
        };
        self.clip_files.insert(guid, found.clone());
        found
    }

    /// Keeps the clip files read behind the game since last asked, waiting
    /// for `wait`'s if it is being read.
    fn take_clip_reads(&mut self, wait: Option<AssetGuid>) {
        for (guid, file) in self.clip_reads.finished(wait) {
            self.keep_clip_file(guid, file);
        }
    }

    /// What part of a body each bone of a model moves, one for each bone of
    /// its skeleton, for a model that says, as a box model does; empty for
    /// any other. Read without the GPU for a model not loaded to draw.
    pub fn bone_roles(&mut self, guid: AssetGuid) -> Arc<[voxear_render::BoneRole]> {
        if let Some(model) = self.models.get(&guid) {
            return model.roles.as_slice().into();
        }
        if !self.file_roles.contains_key(&guid) {
            self.clip_file(guid);
        }
        self.file_roles.get(&guid).cloned().unwrap_or_default()
    }

    /// The clip a reference names, `Models/Walks.glb#clip:Walk_Loop`, with
    /// the settings its file's `.meta` gives it.
    pub fn clip(&mut self, reference: &AssetRef) -> Option<crate::animation::ClipSource> {
        reference.part()?.strip_prefix(crate::animation::CLIP_PART)?;
        let animation = self.clip_file(reference.guid()?)?;
        self.clip_in(reference, animation)
    }

    /// The clip a reference names, as [`clip`](Self::clip) gives it,
    /// without waiting: `None` while its file is read behind the game.
    pub fn ask_clip(&mut self, reference: &AssetRef) -> Option<Option<crate::animation::ClipSource>> {
        let Some(guid) = reference
            .guid()
            .filter(|_| reference.part().is_some_and(|part| part.starts_with(crate::animation::CLIP_PART)))
        else {
            return Some(None);
        };
        let animation = self.ask_clip_file(guid)?;
        Some(animation.and_then(|animation| self.clip_in(reference, animation)))
    }

    fn clip_in(
        &mut self,
        reference: &AssetRef,
        animation: Arc<ModelAnimation>,
    ) -> Option<crate::animation::ClipSource> {
        let name = reference.part()?.strip_prefix(crate::animation::CLIP_PART)?;
        let guid = reference.guid()?;
        let index = animation.clips.iter().position(|clip| clip.name == name)?;
        let settings = self.clip_settings_of(guid).get(name);
        Some(crate::animation::ClipSource { animation, index, settings })
    }

    /// A model file's skeleton, skins and clips, when they have been read:
    /// for one loaded, or one a clip was played from.
    pub fn known_clip_file(&self, guid: AssetGuid) -> Option<Arc<ModelAnimation>> {
        match self.models.get(&guid) {
            Some(model) => model.animation.clone(),
            None => self.clip_files.get(&guid)?.clone(),
        }
    }

    /// The names of a model file's clips, when they have been read: for one
    /// loaded, or one a clip was played from. `None` for a file not read yet.
    pub fn known_clips(&self, guid: AssetGuid) -> Option<Vec<String>> {
        let animation = match self.models.get(&guid) {
            Some(model) => model.animation.clone(),
            None => self.clip_files.get(&guid)?.clone(),
        };
        let names = |animation: Arc<ModelAnimation>| animation.clips.iter().map(|clip| clip.name.clone()).collect();
        Some(animation.map_or_else(Vec::new, names))
    }

    /// A clip file's clip settings, read from its `.meta` once.
    pub fn clip_settings_of(&mut self, guid: AssetGuid) -> ClipSettings {
        if let Some(settings) = self.clip_settings.get(&guid) {
            return settings.clone();
        }
        let Some(path) = self.db.get(guid).map(|entry| entry.path.clone()) else { return ClipSettings::default() };
        let meta = format!("{path}.{}", voxear_assets::META_EXTENSION);
        let settings = self.read_text(&meta).map(|text| ClipSettings::from_meta(&text)).unwrap_or_default();
        self.clip_settings.insert(guid, settings.clone());
        settings
    }

    /// Forgets a clip file's clips and settings, read again when next asked
    /// for, as after the file or its `.meta` changed.
    pub fn forget_clips(&mut self, guid: AssetGuid) {
        self.clip_files.remove(&guid);
        self.file_roles.remove(&guid);
        self.clip_reads.forget(guid);
        self.clip_settings.remove(&guid);
        self.clips_version += 1;
    }

    /// The Motion Set at `guid`, read once.
    pub fn motion_set(&mut self, guid: AssetGuid) -> Option<Arc<crate::animation::MotionSet>> {
        if let Some(found) = self.motion_sets.get(&guid) {
            return found.clone();
        }
        let found = self.read_motion_set(guid).map(Arc::new).map_err(|error| {
            tracing::warn!("could not read the Motion Set {guid}: {error:#}");
        });
        self.motion_sets.insert(guid, found.clone().ok());
        found.ok()
    }

    fn read_motion_set(&mut self, guid: AssetGuid) -> Result<crate::animation::MotionSet> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::MotionSet, "{} is not a Motion Set", entry.path);
        let path = entry.path.clone();
        Ok(toml::from_str(&self.read_text(&path)?).with_context(|| format!("reading {path}"))?)
    }

    /// The Motion Set at `guid`, as read already, or else as its file in the
    /// project's folder has it, without keeping it: for listing its states
    /// and actions.
    pub fn peek_motion_set(&self, guid: AssetGuid) -> Option<Arc<crate::animation::MotionSet>> {
        if let Some(found) = self.motion_sets.get(&guid) {
            return found.clone();
        }
        let Source::Folder(_, mounts) = &self.source else { return None };
        let entry = self.db.get(guid).filter(|entry| entry.kind == AssetKind::MotionSet)?;
        let text = std::fs::read_to_string(mounts.file(&entry.path)).ok()?;
        toml::from_str(&text).ok().map(Arc::new)
    }

    /// Forgets a Motion Set, read again when next asked for, as after it
    /// changed.
    pub fn forget_motion_set(&mut self, guid: AssetGuid) {
        self.motion_sets.remove(&guid);
        self.clips_version += 1;
    }

    /// The Animation Graph at `guid`, read once.
    pub fn animation_graph(&mut self, guid: AssetGuid) -> Option<Arc<crate::animation::AnimationGraph>> {
        if let Some(found) = self.animation_graphs.get(&guid) {
            return found.clone();
        }
        let found = self.read_animation_graph(guid).map(Arc::new).map_err(|error| {
            tracing::warn!("could not read the Animation Graph {guid}: {error:#}");
        });
        self.animation_graphs.insert(guid, found.clone().ok());
        found.ok()
    }

    fn read_animation_graph(&mut self, guid: AssetGuid) -> Result<crate::animation::AnimationGraph> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::AnimationGraph, "{} is not an Animation Graph", entry.path);
        let path = entry.path.clone();
        Ok(toml::from_str(&self.read_text(&path)?).with_context(|| format!("reading {path}"))?)
    }

    /// The Animation Graph at `guid`, as read already, or else as its file
    /// in the project's folder has it, without keeping it: for listing its
    /// parameters and states.
    pub fn peek_animation_graph(&self, guid: AssetGuid) -> Option<Arc<crate::animation::AnimationGraph>> {
        if let Some(found) = self.animation_graphs.get(&guid) {
            return found.clone();
        }
        let Source::Folder(_, mounts) = &self.source else { return None };
        let entry = self.db.get(guid).filter(|entry| entry.kind == AssetKind::AnimationGraph)?;
        let text = std::fs::read_to_string(mounts.file(&entry.path)).ok()?;
        toml::from_str(&text).ok().map(Arc::new)
    }

    /// Forgets an Animation Graph, read again when next asked for, as after
    /// it changed.
    pub fn forget_animation_graph(&mut self, guid: AssetGuid) {
        self.animation_graphs.remove(&guid);
        self.clips_version += 1;
    }

    /// The particle effect at `guid`, a `.particles` asset, read once.
    pub fn particle_effect(&mut self, guid: AssetGuid) -> Option<Arc<voxear_render::ParticleEffect>> {
        if let Some(found) = self.particle_effects.get(&guid) {
            return found.clone();
        }
        let found = self.read_particle_effect(guid).map(Arc::new).map_err(|error| {
            tracing::warn!("could not read the particle effect {guid}: {error:#}");
        });
        self.particle_effects.insert(guid, found.clone().ok());
        found.ok()
    }

    fn read_particle_effect(&mut self, guid: AssetGuid) -> Result<voxear_render::ParticleEffect> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Particles, "{} is not a particle effect", entry.path);
        let path = entry.path.clone();
        let text = self.read_text(&path)?;
        voxear_render::ParticleEffect::from_toml(&text).map_err(|error| anyhow::anyhow!("reading {path}: {error}"))
    }

    /// Forgets a particle effect, read again when next asked for, as after
    /// its file changed: Particle Systems playing it take it up at once.
    pub fn forget_particle_effect(&mut self, guid: AssetGuid) {
        self.particle_effects.remove(&guid);
    }

    /// A picture asset as particles are drawn with it, in its colours as
    /// they look, read and uploaded on first use.
    pub fn particle_picture(&mut self, renderer: &mut Renderer, guid: AssetGuid) -> Result<TextureId> {
        self.picture(renderer, guid, true)
    }

    /// The motion vectors of a Particle System's flipbook, uploaded once:
    /// a map of one's own, read in linear values, or worked out from the
    /// picture's own pictures (see `voxear_render::flipbook_motion`).
    pub fn particle_motion(&mut self, renderer: &mut Renderer, source: voxear_render::MotionSource) -> Result<TextureId> {
        let (guid, tiles) = match source {
            voxear_render::MotionSource::Map(map) => return self.picture(renderer, map, false),
            voxear_render::MotionSource::WorkedOut(guid, tiles) => (guid, tiles),
        };
        if let Some(&texture) = self.particle_motions.get(&(guid, tiles)) {
            return Ok(texture);
        }
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Texture, "{} is not a picture", entry.path);
        let path = entry.path.clone();
        let picture = self.source_picture(&path)?;
        let (width, height) = picture.dimensions();
        let (rgba, width, height) = voxear_render::flipbook_motion::motion_vectors(picture.as_raw(), width, height, tiles);
        let name = format!("{path} motion");
        let texture = renderer.add_texture(&TextureSource { name: &name, width, height, rgba: &rgba, srgb: false })?;
        self.particle_motions.insert((guid, tiles), texture);
        Ok(texture)
    }

    /// The Gun Handling at `guid`, read once.
    pub fn gun_handling(&mut self, guid: AssetGuid) -> Option<Arc<crate::guns::handling::GunHandling>> {
        if let Some(found) = self.gun_handlings.get(&guid) {
            return found.clone();
        }
        let found = self.read_gun_handling(guid).map(Arc::new).map_err(|error| {
            tracing::warn!("could not read the Gun Handling {guid}: {error:#}");
        });
        self.gun_handlings.insert(guid, found.clone().ok());
        found.ok()
    }

    fn read_gun_handling(&mut self, guid: AssetGuid) -> Result<crate::guns::handling::GunHandling> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::GunHandling, "{} is not a Gun Handling", entry.path);
        let path = entry.path.clone();
        Ok(toml::from_str(&self.read_text(&path)?).with_context(|| format!("reading {path}"))?)
    }

    /// The Gun Handling at `guid`, as read already, or else as its file in
    /// the project's folder has it, without keeping it: for the editor.
    pub fn peek_gun_handling(&self, guid: AssetGuid) -> Option<Arc<crate::guns::handling::GunHandling>> {
        if let Some(found) = self.gun_handlings.get(&guid) {
            return found.clone();
        }
        let Source::Folder(_, mounts) = &self.source else { return None };
        let entry = self.db.get(guid).filter(|entry| entry.kind == AssetKind::GunHandling)?;
        let text = std::fs::read_to_string(mounts.file(&entry.path)).ok()?;
        toml::from_str(&text).ok().map(Arc::new)
    }

    /// The terrain at `guid`, its file and its heights, read once. Heights
    /// that are missing are flat, and heights of another size are fitted to
    /// the file's.
    pub fn terrain(&mut self, guid: AssetGuid) -> Option<Arc<LoadedTerrain>> {
        if let Some(found) = self.terrains.get(&guid) {
            return found.clone();
        }
        let found = self.read_terrain(guid).map(Arc::new).map_err(|error| {
            tracing::warn!("could not read the terrain {guid}: {error:#}");
        });
        self.terrains.insert(guid, found.clone().ok());
        found.ok()
    }

    fn read_terrain(&mut self, guid: AssetGuid) -> Result<LoadedTerrain> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Terrain, "{} is not a terrain", entry.path);
        let path = entry.path.clone();
        let file = voxear_terrain::file::TerrainFile::parse(&self.read_text(&path)?)
            .with_context(|| format!("reading {path}"))?;
        // What its brushes painted is kept beside it in the project; builds leave it out, needing only its heights.
        let rasters = match self.read(&voxear_terrain::raster::layers_file(&path)) {
            Ok(bytes) => voxear_terrain::raster::read_rasters(&bytes).with_context(|| format!("reading {path}'s layers"))?,
            Err(_) => Default::default(),
        };
        // One without end has no heights kept: its ground is made round the camera as the game goes (see
        // `terrain::stream`).
        if let Some((heights, _)) = voxear_terrain::endless::unmade_window(&file) {
            let rasters = Arc::new(rasters);
            return Ok(LoadedTerrain {
                heights: Arc::new(heights),
                weights: None,
                grass: None,
                file,
                rasters,
                dug: None,
            });
        }
        let stored = match self.read(&voxear_terrain::file::heights_file(&path)) {
            Ok(bytes) => Some(voxear_terrain::file::read_ground(&bytes).with_context(|| format!("reading {path}'s heights"))?),
            Err(_) => None,
        };
        let built = matches!(self.source, Source::Bundles(..));
        let (stored, kept_weights, kept_grass) = match stored {
            Some(stored) => (Some((stored.heights, stored.made_from)), stored.weights, stored.grass),
            None => (None, None, None),
        };
        // Heights made from these layers are used as they are; any others are made again from the layers.
        let (heights, made_again) = match stored {
            Some((heights, made_from)) if made_from == 0 || built || made_from == self.terrain_shape(&file) => {
                let fits = |h: &voxear_terrain::Heightmap| h.tiles_x() == file.tiles() && h.spacing() == file.spacing();
                let same = fits(&heights);
                (file.fit(heights), !same)
            }
            stored => {
                let previous = stored.map(|(heights, _)| heights);
                let dirty = voxear_terrain::composite::Dirty::All;
                let compositor = voxear_terrain::composite::Compositor::default();
                (self.compose_terrain(&file, &rasters, previous.as_ref(), &compositor, &dirty), true)
            }
        };
        // So with the shares: kept when worked out from these surfaces over these heights, or else again.
        let surfaces = voxear_terrain::surfaces::hash_surfaces(&file.surfaces);
        let mut weighed_again = false;
        let weights = match kept_weights {
            _ if file.surfaces.is_empty() => None,
            Some((weights, weighed_from))
                if !made_again && (weighed_from == surfaces || built) && weights.fits(&heights) =>
            {
                Some(weights)
            }
            _ => {
                weighed_again = true;
                let (world, position) = self.terrain_climate(&file);
                let climate = voxear_terrain::surfaces::ClimateSource { world: world.as_deref(), position };
                let all = voxear_terrain::composite::Dirty::All;
                voxear_terrain::surfaces::weigh(&file, &heights, &rasters, climate, None, &all)
            }
        };
        // And the grass, which grows on the surfaces.
        let grown = voxear_terrain::grass::hash_grass(&file.grass, surfaces);
        let grass = match kept_grass {
            _ if file.grass.is_empty() => None,
            Some((grass, grown_from))
                if !made_again && !weighed_again && (grown_from == grown || built) && grass.fits(&heights) =>
            {
                Some(grass)
            }
            _ => {
                let all = voxear_terrain::composite::Dirty::All;
                voxear_terrain::grass::grow(&file, (&heights, weights.as_ref()), &rasters, None, &all)
            }
        };
        // Then what its layers dig, into the ground they all make, and no grass where they opened it.
        let (heights, dug) = voxear_terrain::dig::redig(&file.layers, heights, None);
        // Its triangles made as it loads, so the first frame it is in has them all.
        if let Some(dug) = &dug {
            dug.mesh_all(&heights);
        }
        let grass = match (grass, &dug) {
            (Some(grass), Some(dug)) => Some(voxear_terrain::dig::clear_grass(&grass, &heights, dug, None)),
            (grass, _) => grass,
        };
        Ok(LoadedTerrain {
            heights: Arc::new(heights),
            weights: weights.map(Arc::new),
            grass: grass.map(Arc::new),
            file,
            rasters: Arc::new(rasters),
            dug,
        })
    }

    /// The ground `file`'s layers make, with what its brushes painted: the
    /// `dirty` tiles of `previous` made again, or all of them, by
    /// `compositor`. Reads the pictures the layers name.
    pub fn compose_terrain(
        &mut self,
        file: &voxear_terrain::file::TerrainFile,
        rasters: &voxear_terrain::raster::Rasters,
        previous: Option<&voxear_terrain::Heightmap>,
        compositor: &voxear_terrain::composite::Compositor,
        dirty: &voxear_terrain::composite::Dirty,
    ) -> voxear_terrain::Heightmap {
        let pictures = self.terrain_pictures(file);
        let find = |reference: &str| pictures.get(reference).cloned();
        let worlds = self.terrain_worlds(file);
        let world = |reference: &str| worlds.get(reference).cloned();
        let sources = voxear_terrain::composite::Sources { pictures: &find, worlds: &world, rasters };
        compositor.composite(file, &sources, previous, dirty)
    }

    /// Every picture `file`'s layers name, read once, by the reference the
    /// layer has.
    pub fn terrain_pictures(
        &mut self,
        file: &voxear_terrain::file::TerrainFile,
    ) -> HashMap<String, Arc<voxear_terrain::import::Greys>> {
        let mut found = HashMap::new();
        use voxear_terrain::layers::LayerKind;
        for layer in &file.layers {
            // A stamp's mesh is found by its reference as a picture is, its top in place of the picture.
            if let LayerKind::Stamp { mesh: Some(reference), .. } = &layer.kind {
                if !found.contains_key(reference)
                    && let Some((top, _)) = self.terrain_mesh_top(reference)
                {
                    found.insert(reference.clone(), top);
                }
                continue;
            }
            let (LayerKind::Import { picture: Some(reference), .. }
            | LayerKind::Stamp { picture: Some(reference), .. }) = &layer.kind
            else {
                continue;
            };
            if found.contains_key(reference) {
                continue;
            }
            if let Some(greys) = self.terrain_picture(reference) {
                found.insert(reference.clone(), greys);
            }
        }
        found
    }

    /// A mesh's top as a stamp lays it, seen from above (see
    /// `Greys::from_triangles`), and how large the mesh is in metres, across,
    /// up and along; read once. `None` for a reference that is not a mesh,
    /// or one with nothing to see from above.
    pub fn terrain_mesh_top(&mut self, reference: &str) -> Option<(Arc<voxear_terrain::import::Greys>, [f32; 3])> {
        let parsed = self.parse(reference).ok()?;
        if let Some(kept) = self.terrain_tops.get(&parsed) {
            return kept.clone();
        }
        let top = self.triangles_of(&parsed).and_then(|triangles| {
            let points: Vec<[f32; 3]> = triangles.points.iter().map(|p| p.to_array()).collect();
            let side = voxear_terrain::import::MESH_TOP_SIDE;
            let top = voxear_terrain::import::Greys::from_triangles(&points, &triangles.indices, side)?;
            Some((Arc::new(top.greys), top.size))
        });
        self.terrain_tops.insert(parsed, top.clone());
        top
    }

    /// The key every machine knows a picture or a mesh by in a terrain's
    /// stamp edits (`voxear_terrain::runtime::StampKey`): a picture's GUID,
    /// a model's GUID and its mesh's name hashed, a built-in mesh's name
    /// hashed. `None` for a reference to anything else.
    pub fn stamp_key(&self, reference: &str) -> Option<voxear_terrain::runtime::StampKey> {
        use voxear_terrain::runtime::StampKey;
        match self.parse(reference).ok()? {
            AssetRef::Builtin(name) => {
                primitive(&name).ok().map(|_| StampKey { guid: 0, part: StampKey::part_of(&name) })
            }
            AssetRef::Asset { guid, part } => {
                let kind = self.db.get(guid)?.kind;
                let part = match (kind, part) {
                    (AssetKind::Texture, _) | (AssetKind::Model, None) => 0,
                    (AssetKind::Model, Some(part)) => StampKey::part_of(&part),
                    _ => return None,
                };
                Some(StampKey { guid: guid.to_u128(), part })
            }
        }
    }

    /// The picture or mesh's top a stamp edit's key names, as
    /// [`stamp_key`](Self::stamp_key) made it; read once.
    pub fn stamp_greys(
        &mut self,
        key: voxear_terrain::runtime::StampKey,
    ) -> Option<Arc<voxear_terrain::import::Greys>> {
        use voxear_terrain::runtime::StampKey;
        if key.guid == 0 {
            let name = ["cube", "sphere", "plane"].into_iter().find(|name| StampKey::part_of(name) == key.part)?;
            return self.terrain_mesh_top(&format!("builtin:{name}")).map(|(top, _)| top);
        }
        let guid = AssetGuid::from_u128(key.guid);
        match self.db.get(guid)?.kind {
            AssetKind::Texture => self.terrain_picture(&guid.to_string()),
            AssetKind::Model if key.part == 0 => self.terrain_mesh_top(&guid.to_string()).map(|(top, _)| top),
            AssetKind::Model => {
                // A model's meshes are named for where they are in it, `mesh0.0` on.
                let name = (0..256)
                    .flat_map(|mesh| (0..32).map(move |primitive| format!("mesh{mesh}.{primitive}")))
                    .find(|name| StampKey::part_of(name) == key.part)?;
                self.terrain_mesh_top(&format!("{guid}#{name}")).map(|(top, _)| top)
            }
            _ => None,
        }
    }

    /// A hash of what makes `file`'s ground: its own shape (see
    /// `TerrainFile::shape_hash`), and the ground each world generator its
    /// Generate layers name makes. Heights kept for a terrain are read as
    /// they are while this is what they were made from, so a generator
    /// changed while its terrain was closed makes them again.
    pub fn terrain_shape(&mut self, file: &voxear_terrain::file::TerrainFile) -> u64 {
        let mut hash = file.shape_hash();
        for layer in &file.layers {
            if let voxear_terrain::layers::LayerKind::Generate { world: Some(reference), .. } = &layer.kind
                && let Some(world) = self.world_gen(reference)
            {
                let bytes = [hash.to_le_bytes(), world.hash().to_le_bytes()].concat();
                hash = voxear_terrain::layers::stable_hash(&bytes);
            }
        }
        hash
    }

    /// The world generators `file`'s Generate layers name, by their
    /// references, read once each.
    pub fn terrain_worlds(
        &mut self,
        file: &voxear_terrain::file::TerrainFile,
    ) -> HashMap<String, Arc<voxear_terrain::generate::WorldGen>> {
        let mut found = HashMap::new();
        for layer in &file.layers {
            let voxear_terrain::layers::LayerKind::Generate { world: Some(reference), .. } = &layer.kind else {
                continue;
            };
            if !found.contains_key(reference)
                && let Some(world) = self.world_gen(reference)
            {
                found.insert(reference.clone(), world);
            }
        }
        found
    }

    /// The world generator a terrain's climate comes from: its topmost
    /// Generate layer's that is switched on, and where the terrain's corner
    /// is in that generator's world; none for a terrain generated by none.
    pub fn terrain_climate(
        &mut self,
        file: &voxear_terrain::file::TerrainFile,
    ) -> (Option<Arc<voxear_terrain::generate::WorldGen>>, [f32; 2]) {
        for layer in file.layers.iter().rev().filter(|layer| layer.enabled) {
            if let voxear_terrain::layers::LayerKind::Generate { world: Some(reference), position } = &layer.kind
                && let Some(world) = self.world_gen(reference)
            {
                return (Some(world), *position);
            }
        }
        (None, [0.0, 0.0])
    }

    /// The world generator `reference` names, read once.
    pub fn world_gen(&mut self, reference: &str) -> Option<Arc<voxear_terrain::generate::WorldGen>> {
        let guid = self.parse(reference).ok().and_then(|parsed| parsed.guid())?;
        if let Some(kept) = self.world_gens.get(&guid) {
            return kept.clone();
        }
        let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::WorldGen)?.path.clone();
        let read = self.read_text(&path).and_then(|text| voxear_terrain::generate::WorldGen::parse(&text));
        let kept = match read {
            Ok(world) => Some(Arc::new(world)),
            Err(error) => {
                tracing::warn!("{path} could not be read: {error:#}");
                None
            }
        };
        self.world_gens.insert(guid, kept.clone());
        kept
    }

    /// Reads a world generator again, as after it was changed: whether the
    /// ground it makes changed. One changed only in what makes no ground (a
    /// node moved on its graph's canvas, a row's label) stays the generator
    /// it was to everything that holds it, so nothing is made again; any
    /// other is forgotten, and read again when next asked for.
    pub fn forget_world_gen(&mut self, guid: AssetGuid) -> bool {
        let Some(Some(kept)) = self.world_gens.remove(&guid) else { return true };
        let Some(path) = self.db.get(guid).map(|entry| entry.path.clone()) else { return true };
        let read = self.read_text(&path).and_then(|text| voxear_terrain::generate::WorldGen::parse(&text));
        if read.is_ok_and(|world| world.hash() == kept.hash()) {
            self.world_gens.insert(guid, Some(kept));
            return false;
        }
        true
    }

    /// The greys of the picture `reference` names, as a terrain's layers
    /// and its Stamp brush read it; read once.
    pub fn terrain_greys(&mut self, reference: &str) -> Option<Arc<voxear_terrain::import::Greys>> {
        self.terrain_picture(reference)
    }

    /// The greys of the picture `reference` names, read once.
    fn terrain_picture(&mut self, reference: &str) -> Option<Arc<voxear_terrain::import::Greys>> {
        let guid = self.parse(reference).ok().and_then(|parsed| parsed.guid())?;
        if let Some(kept) = self.terrain_greys.get(&guid) {
            return kept.clone();
        }
        let read = self
            .db
            .get(guid)
            .map(|entry| entry.path.clone())
            .context("no such picture")
            .and_then(|path| self.read(&path))
            .and_then(|bytes| voxear_terrain::import::Greys::from_picture(&bytes))
            .map(Arc::new);
        let kept = read.map_err(|error| tracing::warn!("could not read the heightmap {reference}: {error:#}")).ok();
        self.terrain_greys.insert(guid, kept.clone());
        kept
    }

    /// The world of blocks at `guid`: its file and the blocks it makes, read
    /// and made once.
    pub fn block_world(&mut self, guid: AssetGuid) -> Option<Arc<LoadedBlockWorld>> {
        if let Some(found) = self.block_worlds.get(&guid).cloned() {
            // A block it holds or a biome it lists changed since: its faces as the blocks are now, and its ground
            // made again where its biomes are others, with what was built on it kept.
            let Some(stale) = found.as_ref().filter(|found| found.derived != self.blocks_version) else {
                return found;
            };
            let placed = crate::blocks::with_biomes(self, &stale.file);
            let regrown = crate::blocks::regrown(&stale.file, &placed);
            let file = crate::blocks::resolved(self, &placed);
            let (_, faces) = file.faces();
            let endless = placed.generate.as_ref().is_some_and(|generate| generate.endless.is_some());
            let (derived, mut loaded) = (self.blocks_version, (**stale).clone());
            use voxear_terrain::blocks::{BlockWorld, edits::BlockEdits, stream::all_changes};
            if regrown && endless {
                // One without end starts again with nothing made, every change kept for its chunks as they come.
                loaded.pending = Arc::new(all_changes(&stale.base, &stale.world.blocks, &stale.pending));
                loaded.base = Arc::default();
                loaded.world = BlockWorld::made(Default::default(), &faces, placed.block_size, placed.smooth);
                loaded.world.set_links(&stale.world.link_list());
            } else if regrown {
                let mut changes = BlockEdits::between(&stale.base, &stale.world.blocks);
                changes.links = stale.world.link_list();
                loaded.base = Arc::new(crate::blocks::ground(self, &placed));
                loaded.world = crate::blocks::make(&file, &loaded.base, Some(&changes));
            } else if *stale.world.faces != faces[..] {
                loaded.world = stale.world.restyled(&faces, file.smooth);
            }
            loaded.world.cast_shadows = stale.world.cast_shadows;
            loaded.world.floor = placed.generate.as_ref().and_then(|generate| generate.floor_top());
            let found = Some(Arc::new(LoadedBlockWorld { file: placed, derived, ..loaded }));
            self.block_worlds.insert(guid, found.clone());
            return found;
        }
        let derived = self.blocks_version;
        let read = self.db.get(guid).filter(|entry| entry.kind == AssetKind::BlockWorld).map(|e| e.path.clone());
        let found = read.context("no world of blocks with that GUID").and_then(|path| {
            let text = self.read_text(&path)?;
            let file = voxear_terrain::blocks::file::BlockFile::parse(&text).with_context(|| path.clone())?;
            // Its biomes read, and the blocks they name numbered.
            let file = crate::blocks::with_biomes(self, &file);
            // And its structures, their blocks numbered after.
            let file = crate::blocks::with_structures(self, &file);
            // The editor's changes from its ground, where it has any, beside it.
            let changes = voxear_terrain::blocks::edits::blocks_file(&path);
            let edits = match self.read(&changes) {
                Ok(bytes) => {
                    let mut edits =
                        voxear_terrain::blocks::edits::BlockEdits::from_bytes(&bytes).with_context(|| changes.clone())?;
                    // Written while dungeons were under the land: what was changed in one that is rock now goes.
                    if voxear_terrain::blocks::edits::version_of(&bytes).is_some_and(|version| version < 4) {
                        let gone = crate::dungeons::drop_old_dungeon_edits(self, &file, &mut edits);
                        if gone > 0 {
                            tracing::info!(
                                "{gone} blocks changed in {changes} lay in dungeons that are in dimensions of their own \
                                 now, rock where they were; their changes are left out"
                            );
                        }
                    }
                    Some(edits)
                }
                Err(_) => None,
            };
            // One without end starts with nothing made: its chunks are made round the camera as it goes.
            let drawn = crate::blocks::resolved(self, &file);
            if file.generate.as_ref().is_some_and(|g| g.endless.is_some()) {
                let (_, faces) = drawn.faces();
                let mut world =
                    voxear_terrain::blocks::BlockWorld::made(Default::default(), &faces, file.block_size, file.smooth);
                world.floor = file.generate.as_ref().and_then(|generate| generate.floor_top());
                let pending = Arc::new(edits.unwrap_or_default());
                world.set_links(&pending.links);
                return Ok(Arc::new(LoadedBlockWorld { world, base: Arc::default(), pending, file, derived }));
            }
            let (base, links) = crate::blocks::ground_linked(self, &file);
            let base = Arc::new(base);
            let mut world = crate::blocks::make(&drawn, &base, edits.as_ref());
            // The links of its structures, beside those saved.
            for (from, to) in links {
                world.link(from, to);
            }
            Ok(Arc::new(LoadedBlockWorld { world, base, pending: Arc::default(), file, derived }))
        });
        let found = found.map_err(|error| tracing::warn!("could not read the world of blocks {guid}: {error:#}")).ok();
        self.block_worlds.insert(guid, found.clone());
        found
    }

    /// Keeps `file` and `world`'s blocks as the world of blocks at `guid`'s,
    /// as after the editor changed them, and marks it to be written, unless
    /// that is how it is already. Its faces made again at `derived`, as
    /// after a block it holds changed, are kept too, and are nothing to
    /// write.
    pub fn keep_block_world(
        &mut self,
        guid: AssetGuid,
        (file, derived): (&voxear_terrain::blocks::file::BlockFile, u64),
        (base, pending): (&Arc<voxear_terrain::blocks::BlockMap>, &Arc<voxear_terrain::blocks::edits::BlockEdits>),
        world: &voxear_terrain::blocks::BlockWorld,
    ) {
        use voxear_terrain::blocks::stream::all_changes;
        let kept = self.block_worlds.get(&guid).and_then(Option::as_ref);
        // A world without end's blocks come and go as it is seen; only its file and its changes are its own.
        let endless = file.generate.as_ref().is_some_and(|g| g.endless.is_some());
        let same = |kept: &LoadedBlockWorld| {
            let shared = Arc::ptr_eq(&kept.world.blocks, &world.blocks) && Arc::ptr_eq(&kept.base, base);
            let changes = || {
                all_changes(&kept.base, &kept.world.blocks, &kept.pending) == all_changes(base, &world.blocks, pending)
            };
            kept.file == *file && (shared || (endless && changes()))
        };
        let unchanged = kept.is_some_and(|kept| same(kept));
        if unchanged && kept.is_some_and(|kept| kept.derived == derived) {
            return;
        }
        let loaded = LoadedBlockWorld {
            world: world.clone(),
            base: base.clone(),
            pending: pending.clone(),
            file: file.clone(),
            derived,
        };
        self.block_worlds.insert(guid, Some(Arc::new(loaded)));
        if !unchanged {
            self.unsaved_block_worlds.insert(guid);
        }
    }

    /// The worlds of blocks changed since they were last written, each with
    /// its path and file, and what it is now, which are no longer marked.
    pub fn take_unsaved_block_worlds(
        &mut self,
    ) -> Vec<(String, voxear_terrain::blocks::file::BlockFile, Arc<LoadedBlockWorld>)> {
        let guids = std::mem::take(&mut self.unsaved_block_worlds);
        guids
            .into_iter()
            .filter_map(|guid| {
                let path = self.db.get(guid)?.path.clone();
                let loaded = self.block_worlds.get(&guid)?.clone()?;
                Some((path, loaded.file.clone(), loaded))
            })
            .collect()
    }

    /// Forgets a world of blocks, read again when next asked for, as after
    /// it was changed outside the editor.
    pub fn forget_block_world(&mut self, guid: AssetGuid) {
        self.block_worlds.remove(&guid);
    }

    /// Takes the world of blocks at `guid` as written as it is now, as once
    /// its file was written apart from a save of everything changed.
    pub fn block_world_written(&mut self, guid: AssetGuid) {
        self.unsaved_block_worlds.remove(&guid);
    }

    /// Whether the world of blocks at `guid` is changed since it was last
    /// written.
    pub fn block_world_unsaved(&self, guid: AssetGuid) -> bool {
        self.unsaved_block_worlds.contains(&guid)
    }

    /// Notes that the world of blocks at `guid` can draw no more blocks:
    /// true the first time, for it to be said once.
    pub fn block_world_full(&mut self, guid: AssetGuid) -> bool {
        self.full_block_worlds.insert(guid)
    }

    /// The block `reference` names, read once, with its GUID.
    pub fn block(&mut self, reference: &str) -> Option<(AssetGuid, Arc<voxear_terrain::blocks::block::BlockDef>)> {
        let guid = self.parse(reference).ok().and_then(|parsed| parsed.guid())?;
        if let Some(kept) = self.blocks.get(&guid) {
            return kept.clone().map(|block| (guid, block));
        }
        let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::Block)?.path.clone();
        let read = self.read_text(&path).and_then(|text| voxear_terrain::blocks::block::BlockDef::parse(&text));
        let kept = match read {
            Ok(mut block) => {
                // A plain cube a plant grows as its wood is a log, made before blocks had that shape: its trees
                // thin as they rise and have branches of thin logs, and it is chopped and felled.
                use voxear_terrain::blocks::block::{BlockShape, Liquid};
                if block.shape == BlockShape::Cube && block.liquid == Liquid::None && self.plant_woods().contains(&guid) {
                    block.shape = BlockShape::Log;
                }
                Some(Arc::new(block))
            }
            Err(error) => {
                tracing::warn!("{path} could not be read: {error:#}");
                None
            }
        };
        self.blocks.insert(guid, kept.clone());
        kept.map(|block| (guid, block))
    }

    /// The blocks the project's plants grow as their wood, by GUID: read from
    /// every plant once, until a plant is saved.
    fn plant_woods(&mut self) -> &std::collections::HashSet<AssetGuid> {
        if self.plant_woods.is_none() {
            let plants: Vec<AssetGuid> =
                self.db.entries().filter(|entry| entry.kind == AssetKind::Plant).map(|entry| entry.guid).collect();
            let woods = plants
                .into_iter()
                .filter_map(|plant| {
                    let (_, plant) = self.plant(&plant.to_string())?;
                    self.parse(plant.wood.as_deref()?).ok()?.guid()
                })
                .collect();
            self.plant_woods = Some(woods);
        }
        self.plant_woods.as_ref().expect("found above")
    }

    /// The block at `guid`, where it was read already.
    pub fn loaded_block(&self, guid: AssetGuid) -> Option<Arc<voxear_terrain::blocks::block::BlockDef>> {
        self.blocks.get(&guid)?.clone()
    }

    /// What the block at `guid` is called: its file's name.
    pub fn block_name(&self, guid: AssetGuid) -> Option<String> {
        let path = &self.db.get(guid).filter(|entry| entry.kind == AssetKind::Block)?.path;
        Some(Path::new(path).file_stem()?.to_string_lossy().into_owned())
    }

    /// Forgets a block, read again when next asked for, as after it was
    /// saved: the worlds of blocks holding it take up its look at once (see
    /// `blocks::refresh`).
    pub fn forget_block(&mut self, guid: AssetGuid) {
        self.blocks.remove(&guid);
        self.blocks_version += 1;
    }

    /// The biome `reference` names, read once, with its GUID.
    pub fn biome(&mut self, reference: &str) -> Option<(AssetGuid, Arc<voxear_terrain::generate::BiomeDef>)> {
        let guid = self.parse(reference).ok().and_then(|parsed| parsed.guid())?;
        if let Some(kept) = self.biomes.get(&guid) {
            return kept.clone().map(|biome| (guid, biome));
        }
        let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::Biome)?.path.clone();
        let read = self.read_text(&path).and_then(|text| voxear_terrain::generate::BiomeDef::parse(&text));
        let kept = match read {
            Ok(biome) => Some(Arc::new(biome)),
            Err(error) => {
                tracing::warn!("{path} could not be read: {error:#}");
                None
            }
        };
        self.biomes.insert(guid, kept.clone());
        kept.map(|biome| (guid, biome))
    }

    /// The structure `reference` names, read once, with its GUID.
    pub fn structure(
        &mut self,
        reference: &str,
    ) -> Option<(AssetGuid, Arc<voxear_terrain::blocks::structure::StructureDef>)> {
        let guid = self.parse(reference).ok().and_then(|parsed| parsed.guid())?;
        if let Some(kept) = self.structures.get(&guid) {
            return kept.clone().map(|kept| (guid, kept));
        }
        let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::Structure)?.path.clone();
        let read =
            self.read_text(&path).and_then(|text| voxear_terrain::blocks::structure::StructureDef::parse(&text));
        let kept = read.map(Arc::new).map_err(|error| tracing::warn!("{path} could not be read: {error:#}")).ok();
        self.structures.insert(guid, kept.clone());
        kept.map(|kept| (guid, kept))
    }

    /// The plant `reference` names, read once, with its GUID.
    pub fn plant(&mut self, reference: &str) -> Option<(AssetGuid, Arc<voxear_terrain::blocks::plant::PlantDef>)> {
        let guid = self.parse(reference).ok().and_then(|parsed| parsed.guid())?;
        if let Some(kept) = self.plants.get(&guid) {
            return kept.clone().map(|kept| (guid, kept));
        }
        let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::Plant)?.path.clone();
        let read = self.read_text(&path).and_then(|text| voxear_terrain::blocks::plant::PlantDef::parse(&text));
        let kept = read.map(Arc::new).map_err(|error| tracing::warn!("{path} could not be read: {error:#}")).ok();
        self.plants.insert(guid, kept.clone());
        kept.map(|kept| (guid, kept))
    }

    /// The Voxel Print `reference` names, read once, with its GUID: none,
    /// with a warning, where it cannot be read.
    pub fn voxel_print(&mut self, reference: &str) -> Option<(AssetGuid, Arc<voxear_render::VoxelPrint>)> {
        let guid = self.parse(reference).ok().and_then(|parsed| parsed.guid())?;
        if let Some(kept) = self.voxel_prints.get(&guid) {
            return kept.clone().map(|kept| (guid, kept));
        }
        let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::VoxelPrint)?.path.clone();
        let read = self.read(&path).and_then(|bytes| voxear_render::VoxelPrint::from_bytes(&bytes));
        let kept = read.map(Arc::new).map_err(|error| tracing::warn!("{path} could not be read: {error:#}")).ok();
        self.voxel_prints.insert(guid, kept.clone());
        kept.map(|kept| (guid, kept))
    }

    /// The Voxel Print at `guid`, where it was read already.
    pub fn loaded_voxel_print(&self, guid: AssetGuid) -> Option<Arc<voxear_render::VoxelPrint>> {
        self.voxel_prints.get(&guid)?.clone()
    }

    /// Forgets a structure or a plant, read again when next asked for, as
    /// after it was saved; worlds made from it are made again as their
    /// blocks are when one of those is saved.
    pub fn forget_structure(&mut self, guid: AssetGuid) {
        self.structures.remove(&guid);
        self.plants.remove(&guid);
        // A plant's wood may be another block now: read the blocks again, as logs where they are its.
        if self.plants_wood_changed(guid) {
            self.blocks.clear();
        }
        self.blocks_version += 1;
    }

    /// Whether `guid` is a plant whose wood might no longer be what was
    /// found: the woods are found again when next asked for.
    fn plants_wood_changed(&mut self, guid: AssetGuid) -> bool {
        let plant = self.db.get(guid).is_some_and(|entry| entry.kind == AssetKind::Plant);
        if plant {
            self.plant_woods = None;
        }
        plant
    }

    /// The biome at `guid`, where it was read already.
    pub fn loaded_biome(&self, guid: AssetGuid) -> Option<Arc<voxear_terrain::generate::BiomeDef>> {
        self.biomes.get(&guid)?.clone()
    }

    /// What the biome at `guid` is called: its file's name.
    pub fn biome_name(&self, guid: AssetGuid) -> Option<String> {
        let path = &self.db.get(guid).filter(|entry| entry.kind == AssetKind::Biome)?.path;
        Some(Path::new(path).file_stem()?.to_string_lossy().into_owned())
    }

    /// Forgets a biome, read again when next asked for, as after it was
    /// saved. Worlds made from it are made again as their blocks are when
    /// one of those is saved.
    pub fn forget_biome(&mut self, guid: AssetGuid) {
        self.biomes.remove(&guid);
        self.blocks_version += 1;
    }

    /// Forgets every biome, as after their files changed outside the editor.
    pub fn forget_biomes(&mut self) {
        self.biomes.clear();
        self.blocks_version += 1;
    }

    /// Forgets every block, as after their files changed outside the editor.
    pub fn forget_blocks(&mut self) {
        self.blocks.clear();
        self.plant_woods = None;
        self.blocks_version += 1;
    }

    /// Goes up whenever a block is saved, so the worlds of blocks know to
    /// take up their blocks' looks again.
    pub fn blocks_version(&self) -> u64 {
        self.blocks_version
    }

    /// Forgets a terrain, read again when next asked for, as after it was
    /// changed outside the editor.
    pub fn forget_terrain(&mut self, guid: AssetGuid) {
        self.terrains.remove(&guid);
    }

    /// Keeps `file`, `terrain`'s heights and shares, and `rasters` as the
    /// terrain at `guid`'s, as after the editor changed them, so what asks
    /// for it next gets these, and marks it to be written, unless that is
    /// how it is already.
    pub fn keep_terrain(
        &mut self,
        guid: AssetGuid,
        file: &voxear_terrain::file::TerrainFile,
        terrain: &voxear_terrain::Terrain,
        rasters: &Arc<voxear_terrain::raster::Rasters>,
    ) {
        let (heights, weights, grass) = (&terrain.heights, &terrain.weights, &terrain.grass);
        let kept = self.terrains.get(&guid).and_then(Option::as_ref);
        let same_weights = |kept: &LoadedTerrain| match (&kept.weights, weights) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let same_grass = |kept: &LoadedTerrain| match (&kept.grass, grass) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let same_dug = |kept: &LoadedTerrain| match (&kept.dug, &terrain.dug) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        // A terrain without end's ground is made as it is seen, so only its file and what was painted are its own.
        let endless = file.endless.is_some();
        let same = |kept: &LoadedTerrain| {
            kept.file == *file
                && (endless
                    || same_dug(kept) && Arc::ptr_eq(&kept.heights, heights) && same_weights(kept) && same_grass(kept))
                && Arc::ptr_eq(&kept.rasters, rasters)
        };
        if kept.is_some_and(|kept| same(kept)) {
            return;
        }
        let loaded = LoadedTerrain {
            file: file.clone(),
            heights: heights.clone(),
            weights: weights.clone(),
            grass: grass.clone(),
            rasters: rasters.clone(),
            dug: terrain.dug.clone(),
        };
        self.terrains.insert(guid, Some(Arc::new(loaded)));
        self.unsaved_terrains.insert(guid);
    }

    /// The terrains changed since they were last written, each with its
    /// path, which are no longer marked.
    pub fn take_unsaved_terrains(&mut self) -> Vec<(String, Arc<LoadedTerrain>)> {
        let guids = std::mem::take(&mut self.unsaved_terrains);
        guids
            .into_iter()
            .filter_map(|guid| {
                let path = self.db.get(guid)?.path.clone();
                Some((path, self.terrains.get(&guid)?.clone()?))
            })
            .collect()
    }

    /// The `Definition` a data asset (an `.asset` file) holds, as its
    /// `type = "Hello.WeaponStats"` names it, read from its file under the
    /// project's folder; `None` for a file that names none.
    pub fn peek_data_type(&self, guid: AssetGuid) -> Option<String> {
        let Source::Folder(_, mounts) = &self.source else { return None };
        let entry = self.db.get(guid).filter(|entry| entry.kind == AssetKind::Data)?;
        let text = std::fs::read_to_string(mounts.file(&entry.path)).ok()?;
        let table: toml::Table = toml::from_str(&text).ok()?;
        table.get("type")?.as_str().filter(|name| !name.is_empty()).map(str::to_string)
    }

    /// A data asset by project path or GUID as scripts' `Definition.Load`
    /// reads it, as JSON: its GUID, its path, the type it names and its
    /// fields.
    pub fn data_asset_json(&mut self, reference: &str) -> Result<String> {
        let guid = self.parse(reference)?.guid().with_context(|| format!("`{reference}` is not a data asset"))?;
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        anyhow::ensure!(entry.kind == AssetKind::Data, "{} is not a data asset", entry.path);
        let path = entry.path.clone();
        let table: toml::Table = toml::from_str(&self.read_text(&path)?).with_context(|| format!("reading {path}"))?;
        let kind = table.get("type").and_then(toml::Value::as_str).unwrap_or_default();
        let fields = table.get("fields").cloned().unwrap_or_else(|| toml::Value::Table(toml::Table::new()));
        Ok(serde_json::json!({ "guid": guid.to_string(), "path": path, "type": kind, "fields": fields }).to_string())
    }

    /// Every data asset of the project as scripts' `Definition.All` lists
    /// them, as JSON, by path: each one's GUID, path and the type it names.
    /// A file that cannot be read is left out.
    pub fn data_assets_json(&mut self) -> String {
        let mut data: Vec<(String, AssetGuid)> =
            self.db.entries().filter(|entry| entry.kind == AssetKind::Data).map(|e| (e.path.clone(), e.guid)).collect();
        data.sort();
        let mut listed = Vec::new();
        for (path, guid) in data {
            let text = self.read_text(&path).ok();
            let Some(table) = text.and_then(|text| toml::from_str::<toml::Table>(&text).ok()) else { continue };
            let kind = table.get("type").and_then(toml::Value::as_str).unwrap_or_default();
            listed.push(serde_json::json!({ "guid": guid.to_string(), "path": path, "type": kind }));
        }
        serde_json::Value::Array(listed).to_string()
    }

    /// Forgets a Gun Handling, read again when next asked for, as after it
    /// was saved: a game playing takes it up at once.
    pub fn forget_gun_handling(&mut self, guid: AssetGuid) {
        self.gun_handlings.remove(&guid);
        self.handlings_version += 1;
    }

    /// Goes up whenever a Gun Handling is saved.
    pub fn handlings_version(&self) -> u64 {
        self.handlings_version
    }

    /// Goes up whenever a clip file or its settings change, so what holds
    /// clips knows to ask for them again.
    pub fn clips_version(&self) -> u64 {
        self.clips_version
    }

    /// Imports a loaded model again, as after its import settings or its
    /// file changed. With the same parts as before, it goes behind the
    /// handles its meshes and materials have, so whatever draws them shows
    /// the change from the next frame. With other parts, as after its file
    /// changed, it is uploaded anew, and [`Reimported`] says which handles
    /// became which; the old model stays loaded, since undo steps may still
    /// draw it. A model not loaded is left to import when next used.
    pub fn reimport_model(&mut self, renderer: &mut Renderer, guid: AssetGuid) -> Result<Reimported> {
        // Its clips are read again by whatever plays them, though it is not loaded to draw: a file of clips alone.
        self.forget_clips(guid);
        if !self.models.contains_key(&guid) {
            return Ok(Reimported::default());
        }
        ensure!(!self.cooked.contains(&guid), "a model in built content cannot be imported again");
        self.box_sheets.retain(|&(model, _), _| model != guid);
        let path = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?.path.clone();
        // Its colliders take the new triangles, under new keys, so their bodies are made again.
        self.triangles.retain(|reference, _| !matches!(reference, AssetRef::Asset { guid: of, .. } if *of == guid));
        self.terrain_tops.retain(|reference, _| !matches!(reference, AssetRef::Asset { guid: of, .. } if *of == guid));
        let reader = self.reader();
        let prepared = voxear_render::prepare_model(&path, &mut |file| reader.read(file))?;
        let old = &self.models[&guid];
        let parts = old.nodes.iter().map(|node| (node.mesh_part.as_str(), node.material_part.as_deref()));
        if prepared.parts().eq(parts) {
            let model = renderer.reupload_model(old, &prepared)?;
            let moved = moved_parts(old.nodes.iter().zip(&model.nodes));
            self.models.insert(guid, model);
            // The file's materials went back behind the handles; the remapped ones go on them again.
            self.remap_materials(renderer, guid);
            // Prefabs drawing it are read again, with its clips as they are now.
            self.prefabs.templates.iter_mut().for_each(|template| *template = None);
            return Ok(Reimported { moved, ..Reimported::default() });
        }

        let model = renderer.upload_model(&prepared)?;
        let old = self.models.remove(&guid).expect("loaded, as checked above");
        let mut reimported = Reimported::default();
        let mut pairs = Vec::new();
        for was in &old.nodes {
            if let Some(now) = model.nodes.iter().find(|now| now.mesh_part == was.mesh_part) {
                reimported.meshes.insert(was.mesh, now.mesh);
                pairs.push((was, now));
            }
            let material = model.nodes.iter().find(|now| now.material_part == was.material_part);
            if let Some(now) = material.filter(|_| was.material_part.is_some()) {
                reimported.materials.insert(was.material, now.material);
            }
        }
        reimported.moved = moved_parts(pairs.into_iter());
        // Prefabs drawing it are read again, with its new parts.
        self.prefabs.templates.iter_mut().for_each(|template| *template = None);
        self.stale_models.push(old);
        self.register_model(renderer, guid, model);
        Ok(reimported)
    }

    /// The project paths of the models imported from their source files.
    /// A model's parts when it is loaded, without loading it, as the
    /// editor lists meshes to pick from.
    pub fn loaded_model(&self, guid: AssetGuid) -> Option<&[ImportedNode]> {
        self.models.get(&guid).map(|model| model.nodes.as_slice())
    }

    /// How a loaded model's materials are remapped to `.material` assets.
    pub fn material_remap(&self, model: AssetGuid) -> Option<&MaterialRemap> {
        self.remaps.get(&model)
    }

    /// A loaded model's materials, each part with its name in the file, in
    /// the order its parts first draw, without loading it.
    pub fn loaded_model_materials(&self, guid: AssetGuid) -> Option<&[(String, String)]> {
        self.models.get(&guid).map(|model| model.materials.as_slice())
    }

    pub fn loaded_models(&self) -> Vec<String> {
        let source = self.models.keys().filter(|guid| !self.cooked.contains(guid));
        source.filter_map(|&guid| Some(self.db.get(guid)?.path.clone())).collect()
    }

    fn register_model(&mut self, renderer: &mut Renderer, guid: AssetGuid, model: ImportedModel) {
        for node in &model.nodes {
            let mesh = AssetRef::asset(guid, Some(&node.mesh_part));
            self.mesh_refs.insert(node.mesh, mesh.clone());
            self.meshes.insert(mesh, node.mesh);
            let material = AssetRef::asset(guid, node.material_part.as_deref());
            self.material_sources.insert(node.material, MaterialSource::Asset(material.clone()));
            self.asset_materials.insert(material, node.material);
        }
        self.models.insert(guid, model);
        self.remap_materials(renderer, guid);
    }

    /// Puts the look of each `.material` a loaded model's materials are
    /// remapped to (see [`MaterialRemap`]) on the model's own materials, so
    /// whatever draws a part shows it, and remembers the remapping, for
    /// [`Content::save_material`]. A material that cannot be read leaves the
    /// file's in place, saying so.
    fn remap_materials(&mut self, renderer: &mut Renderer, guid: AssetGuid) {
        let Some(path) = self.db.get(guid).map(|entry| entry.path.clone()) else { return };
        let meta = format!("{path}.{}", voxear_assets::META_EXTENSION);
        let remap = self.read_text(&meta).map(|text| MaterialRemap::from_meta(&text)).unwrap_or_default();
        for (part, &material) in &remap.0 {
            let look = self.material_data(material).and_then(|data| self.material_look(renderer, material, &data));
            let result = look.and_then(|look| self.show_remapped(renderer, guid, part, &look));
            if let Err(error) = result {
                tracing::warn!("{path}: {part} keeps the file's material: {error:#}");
            }
        }
        match remap.0.is_empty() {
            true => self.remaps.remove(&guid),
            false => self.remaps.insert(guid, remap),
        };
    }

    /// Shows `look` on a loaded model's material `part`.
    fn show_remapped(&self, renderer: &mut Renderer, model: AssetGuid, part: &str, look: &MaterialDesc) -> Result<()> {
        let nodes = self.models.get(&model).map_or(&[][..], |model| &model.nodes[..]);
        let handles: HashSet<MaterialHandle> =
            nodes.iter().filter(|node| node.material_part.as_deref() == Some(part)).map(|node| node.material).collect();
        ensure!(!handles.is_empty(), "the model has no material {part}");
        handles.into_iter().try_for_each(|handle| renderer.update_material(handle, look))
    }

    /// A `.material` asset's values: a variant's laid over its parent's.
    pub fn material_data(&mut self, guid: AssetGuid) -> Result<MaterialData> {
        let (text, path) = self.asset_text(guid, AssetKind::Material)?;
        let parent_text = |parent| Ok(self.asset_text(parent, AssetKind::Material)?.0);
        crate::material_variants::resolve(&text, parent_text).with_context(|| format!("reading {path}"))
    }

    /// The `.material` assets that are variants of the one at `guid`, and
    /// variants of those, which change as it does.
    pub fn material_variants(&mut self, guid: AssetGuid) -> Vec<AssetGuid> {
        let materials: Vec<AssetGuid> =
            self.db.entries().filter(|entry| entry.kind == AssetKind::Material).map(|entry| entry.guid).collect();
        let parents: Vec<(AssetGuid, AssetGuid)> = materials
            .into_iter()
            .filter_map(|material| {
                let text = self.asset_text(material, AssetKind::Material).ok()?.0;
                Some((material, crate::material_variants::parent_of(&text)?))
            })
            .collect();
        let mut found = vec![guid];
        let mut at = 0;
        while let Some(&parent) = found.get(at) {
            let children = parents.iter().filter(|(child, of)| *of == parent && !found.contains(child));
            let children: Vec<AssetGuid> = children.map(|(child, _)| *child).collect();
            found.extend(children);
            at += 1;
        }
        found.remove(0);
        found
    }

    /// What the GPU draws the `.material` asset at `guid` with: `data`, its
    /// file's values, with the pictures the texture pack worn draws it with
    /// in place of its own.
    fn material_look(&mut self, renderer: &mut Renderer, guid: AssetGuid, data: &MaterialData) -> Result<MaterialDesc> {
        let mut look = self.look(renderer, data)?;
        crate::texture_packs::dress_material(self, renderer, guid, &mut look)?;
        Ok(look)
    }

    /// What the GPU draws a material with, its maps' pictures loaded.
    pub(crate) fn look(&mut self, renderer: &mut Renderer, data: &MaterialData) -> Result<MaterialDesc> {
        let mut textures = [None; 6];
        for (texture, map) in textures.iter_mut().zip(MaterialMap::ALL) {
            if let Some(picture) = data.map(map) {
                *texture = Some(self.picture(renderer, picture, map.srgb())?);
            }
        }
        let mut desc = data.desc(textures);
        // A shader the project does not have, that does not compile, or that draws UI, draws as the standard one.
        let found = data.shader.and_then(|shader| self.shaders.get(shader));
        if let Some((_, info)) = found.filter(|(_, info)| info.ui || info.look || info.globals) {
            let draws = match (info.ui, info.look) {
                (true, _) => "UI",
                (_, true) => "the finished picture",
                _ => "nothing, holding global values,",
            };
            tracing::warn!("{} draws {draws}, not materials, so a material picking it draws as the standard shader", info.name);
        }
        let found = found.filter(|(_, info)| !info.ui && !info.look && !info.globals).map(|(number, info)| (number, info.clone()));
        let worked = data.shader.and_then(|shader| self.shaders.worked(shader));
        if let Some((number, info)) = found {
            desc.shader = number;
            desc.max_offset = info.max_offset;
            for (slot, property) in desc.properties.iter_mut().zip(&info.properties) {
                *slot = match data.properties.get(&property.name) {
                    Some(value) => self.property_values(renderer, value, property.kind)?,
                    None => default_on_gpu(property),
                };
            }
            if let Some(worked) = worked {
                crate::shaders::fill_worked(&mut desc.properties, info.properties.len(), &worked);
            }
        }
        Ok(desc)
    }

    /// A property's value as its `float4` on the GPU: a picture as its
    /// texture's index, in the first's bits.
    fn property_values(
        &mut self,
        renderer: &mut Renderer,
        value: &PropertyValue,
        kind: crate::shaders::PropertyKind,
    ) -> Result<[f32; 4]> {
        let mut values = [0.0; 4];
        match value {
            PropertyValue::Toggle(on) => values[0] = f32::from(u8::from(*on)),
            PropertyValue::Number(number) => values = [*number; 4],
            PropertyValue::Vector(numbers) => {
                for (slot, number) in values.iter_mut().zip(numbers) {
                    *slot = *number;
                }
            }
            PropertyValue::Picture(guid) => values[0] = f32::from_bits(self.picture(renderer, *guid, true)?.0),
        }
        Ok(colour_on_gpu(kind, values))
    }

    /// A picture asset for UI, in its colours as they look, with its size in
    /// pixels as uploaded, as a prompt's icon is drawn from a part of it.
    /// It is uploaded with its colours multiplied by its alpha, as the UI
    /// draws pictures, so what is see-through shows nothing of its colour;
    /// a build's, cooked for drawing on models, is uploaded as cooked.
    pub fn ui_picture(&mut self, renderer: &mut Renderer, guid: AssetGuid) -> Result<(TextureId, [u32; 2])> {
        if let Some(&found) = self.ui_pictures.get(&guid) {
            return Ok(found);
        }
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Texture, "{} is not a picture", entry.path);
        let path = entry.path.clone();
        if CookedPicture::is_cooked(&self.read(&path)?) {
            let texture = self.picture(renderer, guid, true)?;
            let size = self.picture_sizes.get(&(guid, true)).copied().unwrap_or([1, 1]);
            return Ok((texture, size));
        }
        let mut picture = self.source_picture(&path)?;
        crate::prompt_icons::premultiply(&mut picture);
        let (width, height) = picture.dimensions();
        let texture = renderer.add_texture(&TextureSource { name: &path, width, height, rgba: picture.as_raw(), srgb: true })?;
        self.ui_pictures.insert(guid, (texture, [width, height]));
        Ok((texture, [width, height]))
    }

    /// A box model as its file has it, read once and kept until it
    /// changes: for stamping into Voxel Volumes.
    pub fn box_model(&mut self, guid: AssetGuid) -> Result<crate::voxel_volumes::SharedModel> {
        if let Some(found) = self.box_models.get(&guid) {
            return Ok(found.clone());
        }
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        let path = entry.path.clone();
        ensure!(voxear_render::is_box_model(&path), "{path} is not a box model");
        let text = match self.cooked.contains(&guid) {
            true => {
                let cooked = CookedModel::from_bytes(&path, &self.read(&path)?)?;
                cooked.box_source().with_context(|| format!("{path} was built without its box model"))?.to_string()
            }
            false => self.read_text(&path)?,
        };
        let model = std::sync::Arc::new(voxear_render::BoxModel::parse(&text).with_context(|| format!("reading {path}"))?);
        self.box_models.insert(guid, model.clone());
        Ok(model)
    }

    /// A box model's material drawn with another picture for its sheet,
    /// made on first use: the picture is the size of the model's sheet and
    /// laid out as it is, its colours take the tints the model gives them,
    /// and the model's cubes keep their palette. One with the palette's
    /// colours under the sheet, as another skin of a model made from an
    /// animated one, colours the cubes too.
    pub fn box_sheet(
        &mut self,
        renderer: &mut Renderer,
        model: AssetGuid,
        picture: AssetGuid,
    ) -> Result<MaterialHandle> {
        if let Some(&found) = self.box_sheets.get(&(model, picture)) {
            return Ok(found);
        }
        let entry = self.db.get(model).with_context(|| format!("no asset with GUID {model}"))?;
        let path = entry.path.clone();
        ensure!(voxear_render::is_box_model(&path), "{path} is not a box model, so it has no sheet");
        let text = match self.cooked.contains(&model) {
            true => {
                let cooked = CookedModel::from_bytes(&path, &self.read(&path)?)?;
                cooked.box_source().with_context(|| format!("{path} was built without its box model"))?.to_string()
            }
            false => self.read_text(&path)?,
        };
        let mut boxes = voxear_render::BoxModel::parse(&text).with_context(|| format!("reading {path}"))?;
        let (sheet, named) = self.sheet_picture(picture)?;
        let [width, height] = [boxes.sheet.width, boxes.sheet.height];
        let theirs = [sheet.width, sheet.height];
        ensure!(
            boxes.wear(sheet),
            "{named} is {} × {} pixels, but {path}'s sheet is {width} × {height}",
            theirs[0],
            theirs[1]
        );
        let materials = renderer.upload_look(&boxes.look(&path))?;
        let material = *materials.first().with_context(|| format!("{path} has no material"))?;
        self.box_sheets.insert((model, picture), material);
        Ok(material)
    }

    /// A picture's pixels as they are, for a box model's sheet, and its
    /// path: as a build cooked it, which keeps them as they are where its
    /// compression is off.
    fn sheet_picture(&mut self, guid: AssetGuid) -> Result<(voxear_render::Sheet, String)> {
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Texture, "{} is not a picture", entry.path);
        let path = entry.path.clone();
        let bytes = self.read(&path)?;
        let sheet = match CookedPicture::is_cooked(&bytes) {
            true => {
                let cooked = CookedPicture::from_bytes(&bytes, &path)?;
                let rgba = cooked.rgba().with_context(|| {
                    format!("{path} was built compressed; turn Compress in builds off for a box model's sheet")
                })?;
                let (width, height) = cooked.size();
                voxear_render::Sheet::from_rgba(width, height, rgba.to_vec())?
            }
            false => voxear_render::Sheet::from_picture(&bytes).with_context(|| format!("reading {path}"))?,
        };
        Ok((sheet, path))
    }

    /// A picture asset as a light's cookie, in its colours as they look.
    pub fn cookie(&mut self, renderer: &mut Renderer, reference: &AssetRef) -> Result<TextureId> {
        let guid = reference.guid().with_context(|| format!("`{reference}` is not a picture"))?;
        self.picture(renderer, guid, true)
    }

    /// The picture asset a texture was uploaded from.
    pub fn picture_guid(&self, texture: TextureId) -> Option<AssetGuid> {
        self.pictures.iter().find(|(_, known)| **known == texture).map(|((guid, _), _)| *guid)
    }

    /// An IES profile asset as a light's profile, read and uploaded on first
    /// use.
    /// Lighting settings, worked out over their look: a `.lighting` asset,
    /// read each time so edits show, or built-in lighting such as
    /// `builtin:golden_hour`.
    pub fn lighting(&mut self, reference: &AssetRef) -> Result<crate::lighting::Lighting> {
        let file = match reference {
            AssetRef::Builtin(name) => crate::lighting::LightingFile::builtin(name)?,
            // A server build leaves lighting out: nothing is drawn, so the default does.
            AssetRef::Asset { guid, .. } if self.is_stripped(*guid) => crate::lighting::LightingFile::default(),
            AssetRef::Asset { guid, .. } => {
                let (text, path) = self.asset_text(*guid, AssetKind::Lighting)?;
                toml::from_str(&text).with_context(|| format!("reading {path}"))?
            }
        };
        file.resolve()
    }

    pub fn light_profile(&mut self, renderer: &mut Renderer, reference: &AssetRef) -> Result<TextureId> {
        let guid = reference.guid().with_context(|| format!("`{reference}` is not a light profile"))?;
        if let Some(&texture) = self.light_profiles.get(&guid) {
            return Ok(texture);
        }
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::LightProfile, "{} is not an IES light profile", entry.path);
        let path = entry.path.clone();
        let profile = IesProfile::parse(&self.read_text(&path)?).with_context(|| format!("reading {path}"))?;
        let texture = renderer.add_light_profile(&profile)?;
        self.light_profiles.insert(guid, texture);
        Ok(texture)
    }

    /// A picture as a colour grading lookup table, read and uploaded as it
    /// is, on first use: its import settings' size and compression would
    /// change its colours.
    pub fn lut(&mut self, renderer: &mut Renderer, reference: &AssetRef) -> Result<TextureId> {
        let guid = reference.guid().with_context(|| format!("`{reference}` is not a picture"))?;
        if let Some(&texture) = self.luts.get(&guid) {
            return Ok(texture);
        }
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Texture, "{} is not a picture", entry.path);
        let path = entry.path.clone();
        let bytes = self.read(&path)?;
        // A build cooks a picture shaped as a lookup table with its pixels as they were.
        let ((width, height), rgba) = match CookedPicture::is_cooked(&bytes) {
            true => {
                let cooked = CookedPicture::from_bytes(&bytes, &path)?;
                let rgba = cooked.rgba().with_context(|| format!("{path} is not shaped as a lookup table"))?;
                (cooked.size(), rgba.to_vec())
            }
            false => {
                let picture = image::load_from_memory(&bytes).with_context(|| format!("reading {path}"))?.to_rgba8();
                (picture.dimensions(), picture.into_raw())
            }
        };
        ensure!(
            width == height * height,
            "{path} is {width}×{height}: a lookup table is as many squares wide as it is high, as 256×16 or 1024×32"
        );
        let texture = renderer.add_lut(&rgba, height)?;
        self.luts.insert(guid, texture);
        Ok(texture)
    }

    /// A picture a sky is drawn with, uploaded on first use, and its light:
    /// its sky, its horizon and its ground, which light the scene.
    pub fn sky_picture(
        &mut self,
        renderer: &mut Renderer,
        guid: AssetGuid,
    ) -> Result<(TextureId, [voxear_core::math::Vec3; 3])> {
        let texture = self.picture(renderer, guid, false)?;
        if let Some(&light) = self.sky_lights.get(&guid) {
            return Ok((texture, light));
        }
        let path = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?.path.clone();
        let bytes = self.read(&path)?;
        // Light is averaged from a small copy: a panorama 64 wide is plenty.
        let (width, height, pixels) = if CookedPicture::is_cooked(&bytes) {
            let cooked = CookedPicture::from_bytes(&bytes, &path)?;
            cooked.small_pixels().with_context(|| format!("{path} cannot be read for its light"))?
        } else {
            let picture = match voxear_render::read_hdr(&bytes) {
                Some(read) => read.with_context(|| format!("reading {path}"))?,
                None => {
                    let picture = image::load_from_memory(&bytes).with_context(|| format!("reading {path}"))?.to_rgba8();
                    let linear = |c: u8| {
                        let c = f32::from(c) / 255.0;
                        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
                    };
                    image::Rgba32FImage::from_fn(picture.width(), picture.height(), |x, y| {
                        let [r, g, b, a] = picture.get_pixel(x, y).0;
                        image::Rgba([linear(r), linear(g), linear(b), f32::from(a) / 255.0])
                    })
                }
            };
            let small = image::imageops::resize(&picture, 64, 32, image::imageops::FilterType::Triangle);
            (64, 32, small.pixels().map(|pixel| pixel.0).collect())
        };
        let light = voxear_render::picture_sky_light(&pixels, width, height);
        self.sky_lights.insert(guid, light);
        Ok((texture, light))
    }

    /// The IES profile asset a light's profile was uploaded from.
    pub fn light_profile_guid(&self, texture: TextureId) -> Option<AssetGuid> {
        self.light_profiles.iter().find(|(_, known)| **known == texture).map(|(guid, _)| *guid)
    }

    /// A picture asset as a texture, read and uploaded on first use at the
    /// size its import settings allow.
    pub(crate) fn picture(&mut self, renderer: &mut Renderer, guid: AssetGuid, srgb: bool) -> Result<TextureId> {
        if let Some(&texture) = self.pictures.get(&(guid, srgb)) {
            return Ok(texture);
        }
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Texture, "{} is not a picture", entry.path);
        let path = entry.path.clone();
        let bytes = self.read(&path)?;
        // A build ships the picture cooked, as its import settings said.
        if CookedPicture::is_cooked(&bytes) {
            let cooked = CookedPicture::from_bytes(&bytes, &path)?;
            let texture = renderer.add_cooked_picture(&path, &cooked, srgb)?;
            self.pictures.insert((guid, srgb), texture);
            let (width, height) = cooked.size();
            self.picture_sizes.insert((guid, srgb), [width, height]);
            return Ok(texture);
        }
        // An HDR picture is light as it is, at the size its import settings allow, never sRGB.
        if let Some(read) = voxear_render::read_hdr(&bytes) {
            let meta = format!("{path}.{}", voxear_assets::META_EXTENSION);
            let settings = self.read_text(&meta).map(|text| TextureImport::from_meta(&text)).unwrap_or_default();
            let picture = voxear_render::sized_hdr(read.with_context(|| format!("reading {path}"))?, &settings);
            let size = picture.dimensions();
            let pixels: Vec<[f32; 4]> = picture.pixels().map(|pixel| pixel.0).collect();
            let texture = renderer.add_hdr_texture(&path, size, &pixels)?;
            self.pictures.insert((guid, srgb), texture);
            self.picture_sizes.insert((guid, srgb), [size.0, size.1]);
            return Ok(texture);
        }
        let picture = self.source_picture(&path)?;
        let (width, height) = picture.dimensions();
        let source = TextureSource { name: &path, width, height, rgba: picture.as_raw(), srgb };
        let texture = renderer.add_texture(&source)?;
        self.pictures.insert((guid, srgb), texture);
        self.picture_sizes.insert((guid, srgb), [width, height]);
        Ok(texture)
    }

    /// A picture file read as its import settings say: flipped, and at the
    /// size they allow.
    fn source_picture(&mut self, path: &str) -> Result<image::RgbaImage> {
        let bytes = self.read(path)?;
        let meta = format!("{path}.{}", voxear_assets::META_EXTENSION);
        let settings = self.read_text(&meta).map(|text| TextureImport::from_meta(&text)).unwrap_or_default();
        let mut picture = image::load_from_memory(&bytes).with_context(|| format!("reading {path}"))?.to_rgba8();
        settings.apply_flip(&mut picture);
        let (width, height) = settings.size(picture.width(), picture.height());
        Ok(match (width, height) == picture.dimensions() {
            true => picture,
            false => image::imageops::resize(&picture, width, height, image::imageops::FilterType::Triangle),
        })
    }

    /// The colour a material loaded here shows from far off, sRGB: its
    /// colour, times its colour map's pixels on average. None for one not
    /// loaded here or drawn by a model.
    pub fn material_colour(&mut self, material: MaterialHandle) -> Option<[u8; 3]> {
        let data = match self.material_sources.get(&material)?.clone() {
            MaterialSource::Inline(data) => data,
            MaterialSource::Asset(AssetRef::Builtin(name)) => MaterialData::builtin(&name).ok()?,
            MaterialSource::Asset(reference) => self.material_data(reference.guid()?).ok()?,
        };
        // A picture shipped cooked is left at white: only its colour shows.
        let average = data.color_map.and_then(|guid| {
            let path = self.db.get(guid).filter(|entry| entry.kind == AssetKind::Texture)?.path.clone();
            let picture = self.source_picture(&path).ok()?;
            let small = image::imageops::thumbnail(&picture, 8, 8);
            let add = |sum: [f32; 3], pixel: &image::Rgba<u8>| [0, 1, 2].map(|at| sum[at] + f32::from(pixel.0[at]));
            let sum = small.pixels().fold([0.0f32; 3], add);
            Some(sum.map(|channel| channel / (small.width() * small.height()).max(1) as f32 / 255.0))
        });
        // Both are sRGB: multiplied as light, and back.
        let shown = |at: usize| {
            let picture = average.map_or(1.0, |average| average[at].powf(2.2));
            let light = data.color[at].clamp(0.0, 1.0).powf(2.2) * picture;
            (light.powf(1.0 / 2.2) * 255.0).round() as u8
        };
        Some([shown(0), shown(1), shown(2)])
    }

    /// The models whose material is remapped to the `.material` asset `guid`,
    /// each with the part.
    fn remapped_to(&self, guid: AssetGuid) -> Vec<(AssetGuid, String)> {
        let parts = self.remaps.iter().flat_map(|(model, remap)| remap.0.iter().map(move |(part, m)| (model, part, m)));
        parts.filter(|(_, _, material)| **material == guid).map(|(model, part, _)| (*model, part.clone())).collect()
    }

    pub fn mesh(&mut self, renderer: &mut Renderer, reference: &AssetRef) -> Result<MeshHandle> {
        if let Some(&handle) = self.meshes.get(reference) {
            return Ok(handle);
        }
        let handle = match reference {
            AssetRef::Builtin(name) => renderer.primitive(primitive(name)?)?,
            AssetRef::Asset { guid, part } => {
                let nodes = self.model(renderer, *guid)?;
                let node = match part {
                    Some(part) => nodes.iter().find(|n| &n.mesh_part == part),
                    None => nodes.first(),
                };
                node.with_context(|| format!("no mesh `{reference}`"))?.mesh
            }
        };
        self.meshes.insert(reference.clone(), handle);
        self.mesh_refs.insert(handle, reference.clone());
        Ok(handle)
    }

    pub fn material(&mut self, renderer: &mut Renderer, source: &MaterialSource) -> Result<MaterialHandle> {
        let handle = match source {
            MaterialSource::Inline(data) => {
                if let Some(&handle) = self.inline_materials.get(&data.key()) {
                    return Ok(handle);
                }
                let look = self.look(renderer, data)?;
                let handle = renderer.add_material(&look)?;
                self.inline_materials.insert(data.key(), handle);
                handle
            }
            MaterialSource::Asset(reference) => self.asset_material(renderer, reference)?,
        };
        self.material_sources.entry(handle).or_insert_with(|| source.clone());
        Ok(handle)
    }

    fn asset_material(&mut self, renderer: &mut Renderer, reference: &AssetRef) -> Result<MaterialHandle> {
        if let Some(&handle) = self.asset_materials.get(reference) {
            return Ok(handle);
        }
        if let AssetRef::Builtin(name) = reference {
            let look = self.look(renderer, &MaterialData::builtin(name)?)?;
            let handle = renderer.add_material(&look)?;
            self.asset_materials.insert(reference.clone(), handle);
            return Ok(handle);
        }
        let guid = reference.guid().with_context(|| format!("`{reference}` is not a material"))?;
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        let handle = match entry.kind {
            AssetKind::Material => {
                let data = self.material_data(guid)?;
                let look = self.material_look(renderer, guid, &data)?;
                renderer.add_material(&look)?
            }
            AssetKind::Model => {
                self.model(renderer, guid)?;
                *self.asset_materials.get(reference).with_context(|| format!("no material `{reference}`"))?
            }
            _ => bail!("{} is not a material", entry.path),
        };
        self.asset_materials.insert(reference.clone(), handle);
        Ok(handle)
    }

    /// A `.prefab` file as written, read on first use.
    pub fn prefab_file(&mut self, guid: AssetGuid) -> Result<Arc<PrefabFile>> {
        if let Some(file) = self.prefabs.files.get(&guid) {
            return Ok(file.clone());
        }
        let (text, path) = self.asset_text(guid, AssetKind::Prefab)?;
        let file: PrefabFile = toml::from_str(&text).with_context(|| format!("reading {path}"))?;
        ensure!(file.format == PREFAB_FORMAT, "{path} uses prefab format {}, not {PREFAB_FORMAT}", file.format);
        let file = Arc::new(file);
        self.prefabs.files.insert(guid, file.clone());
        Ok(file)
    }

    /// Loads a prefab by GUID or project path, with its meshes and materials,
    /// so it can be instantiated any number of times. Loading it again
    /// returns the same id.
    pub fn prefab(&mut self, renderer: Option<&mut Renderer>, reference: &str) -> Result<PrefabId> {
        let guid = self.parse(reference)?.guid().with_context(|| format!("`{reference}` is not a prefab"))?;
        let id = match self.prefabs.ids.get(&guid) {
            Some(&id) => id,
            None => {
                let id = PrefabId(self.prefabs.templates.len() as u32);
                self.prefabs.templates.push(None);
                self.prefabs.guids.push(guid);
                self.prefabs.ids.insert(guid, id);
                id
            }
        };
        self.loaded_template(renderer, id).with_context(|| format!("loading {reference}"))?;
        Ok(id)
    }

    /// The asset a loaded prefab came from, by its id.
    pub fn prefab_guid(&self, prefab: PrefabId) -> Option<AssetGuid> {
        self.prefabs.guids.get(prefab.0 as usize).copied()
    }

    /// A loaded prefab's template, or `None` once it has been released.
    pub fn template(&self, prefab: PrefabId) -> Option<&Arc<Template>> {
        self.prefabs.templates.get(prefab.0 as usize)?.as_ref()
    }

    /// A prefab's template, loading it again if a sweep released it, so a
    /// prefab id never goes stale.
    pub fn loaded_template(&mut self, renderer: Option<&mut Renderer>, prefab: PrefabId) -> Result<Arc<Template>> {
        let index = prefab.0 as usize;
        let guid = *self.prefabs.guids.get(index).context("no prefab with that id was ever loaded")?;
        self.prefabs.used.insert(prefab);
        if let Some(template) = &self.prefabs.templates[index] {
            return Ok(template.clone());
        }
        let objs = prefab::expand_prefab(self, guid)?;
        crate::animation::read_ahead(self, &objs);
        let template = Arc::new(Template::resolve(self, renderer, &objs)?);
        self.prefabs.templates[index] = Some(template.clone());
        Ok(template)
    }

    /// Keeps a prefab loaded across sweeps until it is let go, as for a
    /// prefab a persistent manager spawns now and then.
    pub fn keep_prefab(&mut self, prefab: PrefabId, keep: bool) {
        if keep {
            self.prefabs.kept.insert(prefab);
        } else {
            self.prefabs.kept.remove(&prefab);
        }
    }

    /// Frees what nothing uses any more, as Unity's `UnloadUnusedAssets`
    /// does; the game calls it after every level change.
    ///
    /// In use are the meshes and materials live Objs draw with, and the
    /// prefabs that are kept, loaded or instantiated since the last sweep, or
    /// have a live instance, with everything they draw with. A model goes as
    /// a whole once none of its pieces is in use. Texts read ahead and parsed
    /// prefab files are dropped too, and bundles close: whatever is needed
    /// later is read again. A released prefab loads again the next time it
    /// is used.
    pub fn release_unused(
        &mut self,
        world: &World,
        renderer: Option<&mut Renderer>,
        keep_models: &HashSet<AssetGuid>,
    ) -> Released {
        let mut released = Released::default();
        // What the world uses, and what a world set aside does.
        let InUse { mut meshes, mut materials, prefabs: mut instances, sounds: mut heard } = InUse::of(world);
        meshes.extend(&self.aside.meshes);
        materials.extend(&self.aside.materials);
        instances.extend(&self.aside.prefabs);
        heard.extend(&self.aside.sounds);

        let cache = &mut self.prefabs;
        for (index, slot) in cache.templates.iter_mut().enumerate() {
            let id = PrefabId(index as u32);
            let in_use =
                cache.kept.contains(&id) || cache.used.contains(&id) || instances.contains(&cache.guids[index]);
            match slot {
                // Everything its Objs draw with: Mesh Renderers, whole models and foliage.
                Some(template) if in_use => {
                    for obj in &template.objs {
                        if let Some(r) = &obj.renderer {
                            meshes.insert(r.mesh);
                            materials.insert(r.material);
                        }
                        if let Some(model) = obj.model.as_ref().and_then(|model| model.0.as_ref()) {
                            meshes.extend(model.parts.iter().map(|part| part.mesh));
                            materials.extend(model.parts.iter().map(|part| part.material));
                        }
                        if let Some(foliage) = obj.foliage.as_ref().and_then(|foliage| foliage.0.as_ref()) {
                            meshes.insert(foliage.mesh);
                            materials.insert(foliage.material);
                        }
                    }
                }
                Some(_) => {
                    *slot = None;
                    released.prefabs += 1;
                }
                None => {}
            }
        }
        cache.used.clear();
        cache.files.clear();
        self.texts.clear();
        released.sounds = self.sounds.release(&heard);
        if let Source::Bundles(reader, _) = &mut self.source {
            reader.close_all();
        }

        let Some(renderer) = renderer else { return released };
        let unused: Vec<AssetGuid> = self
            .models
            .iter()
            .filter(|(guid, m)| {
                let drawn = m.nodes.iter().any(|n| meshes.contains(&n.mesh) || materials.contains(&n.material));
                !drawn && !keep_models.contains(guid)
            })
            .map(|(guid, _)| *guid)
            .collect();
        for guid in unused {
            let model = self.models.remove(&guid).expect("listed above");
            self.remaps.remove(&guid);
            let model_meshes: HashSet<MeshHandle> = model.nodes.iter().map(|n| n.mesh).collect();
            let model_materials: HashSet<MaterialHandle> = model.nodes.iter().map(|n| n.material).collect();
            model_meshes.iter().for_each(|&m| renderer.free_mesh(m));
            model_materials.iter().for_each(|&m| renderer.free_material(m));
            model.textures.iter().for_each(|&t| renderer.free_texture(t));
            self.meshes.retain(|_, m| !model_meshes.contains(m));
            self.mesh_refs.retain(|m, _| !model_meshes.contains(m));
            self.asset_materials.retain(|_, m| !model_materials.contains(m));
            released.models += 1;
            released.meshes += model_meshes.len();
            released.materials += model_materials.len();
            released.textures += model.textures.len();
        }

        // Materials of their own: `.material` files and inline ones. A model kept keeps its own, though nothing
        // draws them now: freed, its handles would name whatever material came next, and its pictures go there
        // when it is imported again.
        materials.extend(self.models.values().flat_map(|model| model.nodes.iter().map(|node| node.material)));
        let mut free_material = |handle: MaterialHandle| {
            let unused = !materials.contains(&handle);
            if unused {
                renderer.free_material(handle);
                released.materials += 1;
            }
            !unused
        };
        self.asset_materials.retain(|_, handle| free_material(*handle));
        self.inline_materials.retain(|_, handle| free_material(*handle));
        let known: HashSet<MaterialHandle> =
            self.asset_materials.values().chain(self.inline_materials.values()).copied().collect();
        self.material_sources.retain(|handle, _| known.contains(handle));
        released
    }

    /// Keeps what a world set aside uses from being released until
    /// [`bring_back`](Self::bring_back): the editor's edited level, while
    /// the game plays in a world of its own and changes levels.
    pub fn set_aside(&mut self, world: &World) {
        self.aside = InUse::of(world);
    }

    /// Lets go of the world [`set_aside`](Self::set_aside), once it is the
    /// world in use again.
    pub fn bring_back(&mut self) {
        self.aside = InUse::default();
    }

    /// What is loaded now, for the stats overlay and scripts.
    pub fn usage(&self) -> ContentUsage {
        ContentUsage {
            models: self.models.len(),
            prefabs: self.prefabs.templates.iter().flatten().count(),
            kept_prefabs: self.prefabs.kept.len(),
            materials: self.asset_materials.len() + self.inline_materials.len(),
        }
    }

    /// A mesh's triangles, as its Obj's Mesh collider takes its shape from
    /// them: read from its model the first time one asks, and kept until
    /// the model is imported again. `None` for a mesh not loaded from
    /// content, or a model that cannot be read, which is logged.
    pub fn triangles(&mut self, mesh: MeshHandle) -> Option<ColliderMesh> {
        let reference = self.mesh_refs.get(&mesh)?.clone();
        self.triangles_of(&reference)
    }

    /// The key of a mesh's triangles where they have been read already, and
    /// `Some(None)` for a mesh found to have none; `None` where they are not
    /// read yet. Nothing is copied, for a collider's check each frame.
    pub fn triangles_known(&self, mesh: Result<MeshHandle, &AssetRef>) -> Option<Option<u64>> {
        let reference = match mesh {
            Ok(mesh) => self.mesh_refs.get(&mesh)?,
            Err(reference) => reference,
        };
        self.triangles.get(reference).map(|found| found.as_ref().map(|triangles| triangles.key))
    }

    /// A mesh's triangles by its reference, for a collider whose mesh
    /// nothing draws, as on a server.
    pub fn triangles_of(&mut self, reference: &AssetRef) -> Option<ColliderMesh> {
        let reference = reference.clone();
        if let Some(found) = self.triangles.get(&reference) {
            return found.clone();
        }
        let read = self.read_triangles(&reference);
        let read = read.inspect_err(|error| tracing::warn!("{reference}'s triangles for a collider: {error:#}"));
        let found = read.ok().flatten().map(|triangles| {
            self.next_triangles += 1;
            ColliderMesh {
                key: self.next_triangles,
                points: triangles.points.into(),
                indices: triangles.indices.into(),
            }
        });
        self.triangles.insert(reference, found.clone());
        found
    }

    /// A mesh's triangles from its model's file, or the built-in mesh's.
    fn read_triangles(&mut self, reference: &AssetRef) -> Result<Option<MeshTriangles>> {
        let (guid, part) = match reference {
            AssetRef::Builtin(name) => return Ok(Some(MeshData::primitive(primitive(name)?).triangles())),
            AssetRef::Asset { guid, part } => (*guid, part.as_deref()),
        };
        let path = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?.path.clone();
        if self.cooked.contains(&guid) {
            return CookedModel::from_bytes(&path, &self.read(&path)?)?.triangles(part);
        }
        let reader = self.reader();
        Ok(voxear_render::prepare_model(&path, &mut |file| reader.read(file))?.triangles(part))
    }

    /// The reference a mesh was loaded from, for saving scenes.
    pub fn mesh_ref(&self, handle: MeshHandle) -> Option<&AssetRef> {
        self.mesh_refs.get(&handle)
    }

    pub fn material_source(&self, handle: MaterialHandle) -> Option<&MaterialSource> {
        self.material_sources.get(&handle)
    }

    /// The mesh `reference` names, if it is loaded already: for what has no
    /// renderer at hand to load it.
    pub fn loaded_mesh(&self, reference: &AssetRef) -> Option<MeshHandle> {
        self.meshes.get(reference).copied()
    }

    /// The material `source` names, if it is loaded already: for what has no
    /// renderer at hand to load it.
    pub fn loaded_material(&self, source: &MaterialSource) -> Option<MaterialHandle> {
        match source {
            MaterialSource::Inline(data) => self.inline_materials.get(&data.key()).copied(),
            MaterialSource::Asset(reference) => self.asset_materials.get(reference).copied(),
        }
    }

    /// A sound asset's id, loading it now if it is not loaded, as its
    /// import settings say: decoded whole, or kept to stream as it plays.
    pub fn sound(&mut self, reference: &AssetRef) -> Result<SoundId> {
        let guid = reference.guid().with_context(|| format!("`{reference}` is not a sound"))?;
        let entry = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?;
        ensure!(entry.kind == AssetKind::Sound, "{} is not a sound", entry.path);
        let id = self.sounds.id(guid);
        self.loaded_sound(id)?;
        Ok(id)
    }

    /// A sound by id, loaded again if it was freed since.
    pub fn loaded_sound(&mut self, id: SoundId) -> Result<Arc<Sound>> {
        if let Some(sound) = self.sounds.get(id) {
            return Ok(sound);
        }
        let guid = self.sounds.guid(id).with_context(|| format!("no sound has id {}", id.0))?;
        let path = self.db.get(guid).with_context(|| format!("no asset with GUID {guid}"))?.path.clone();
        let bytes = self.read(&path)?;
        let sound = Arc::new(load_sound(bytes, &path, sound_import(self.reader(), &path))?);
        self.sounds.put(id, sound.clone());
        Ok(sound)
    }

    pub fn sound_guid(&self, id: SoundId) -> Option<AssetGuid> {
        self.sounds.guid(id)
    }

    /// Forgets a loaded sound, so it loads again with new import settings
    /// the next time it plays. Voices playing it now play on as they were.
    pub fn forget_sound(&mut self, path: &str) {
        if let Some(guid) = self.db.guid_of(path) {
            let id = self.sounds.id(guid);
            self.sounds.release_one(id);
        }
    }

    /// How many sounds are loaded now.
    pub fn loaded_sounds(&self) -> usize {
        self.sounds.loaded()
    }
}

/// A sound's import settings, from its `.meta`, which built content ships
/// beside it for these.
pub(crate) fn sound_import(reader: &mut dyn AssetReader, path: &str) -> SoundImport {
    let settings = reader.read_text(&format!("{path}.{}", voxear_assets::META_EXTENSION)).ok();
    settings.map_or_else(SoundImport::default, |text| SoundImport::from_meta(&text))
}

fn primitive(name: &str) -> Result<Primitive> {
    Ok(match name {
        "cube" => Primitive::Cube,
        "sphere" => Primitive::Sphere,
        "plane" => Primitive::Plane,
        _ => bail!("no built-in mesh named `{name}` (cube, sphere and plane exist)"),
    })
}

/// Colours in project files are sRGB, as picked in any colour picker, like
/// Unity's inspector. Shading happens in linear space.
/// A shader property's value until a material sets it, as its `float4` on
/// the GPU: no picture, which samples as white, rather than whatever texture
/// came first, and a colour in linear light.
pub fn default_on_gpu(property: &crate::shaders::ShaderProperty) -> [f32; 4] {
    match property.kind {
        crate::shaders::PropertyKind::Picture => [f32::from_bits(voxear_render::NO_TEXTURE), 0.0, 0.0, 0.0],
        kind => colour_on_gpu(kind, property.default),
    }
}

/// Colours are written as they look, sRGB, and drawn in linear light.
fn colour_on_gpu(kind: crate::shaders::PropertyKind, mut values: [f32; 4]) -> [f32; 4] {
    if let crate::shaders::PropertyKind::Color { .. } = kind {
        let [r, g, b] = linear([values[0], values[1], values[2]]);
        values[..3].copy_from_slice(&[r, g, b]);
    }
    values
}

pub fn linear(srgb: [f32; 3]) -> [f32; 3] {
    srgb.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) })
}

pub fn srgb(linear: [f32; 3]) -> [f32; 3] {
    linear.map(|c| if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 })
}

/// An acoustic preset as the renderer's sound rays number it: its place in
/// `Acoustic::ALL`, plus one.
pub fn acoustic_code(acoustic: voxear_physics::scene::Acoustic) -> u32 {
    voxear_physics::scene::Acoustic::ALL.iter().position(|&a| a == acoustic).map_or(0, |at| at as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_materials_shader_and_property_values_read_and_write_back() {
        let text = "shader = \"0000000000000000000000000000000a\"\n\n[properties]\nfoam = true\nwaveSpeed = 2.5\n\
                    deep = [0.0, 0.2, 0.3]\nripples = \"0000000000000000000000000000000b\"\n";
        let data: MaterialData = toml::from_str(text).unwrap();
        assert!(matches!(data.shader, Some(crate::shaders::ShaderRef::Asset(_))));
        assert_eq!(data.properties["foam"], PropertyValue::Toggle(true));
        assert_eq!(data.properties["waveSpeed"], PropertyValue::Number(2.5));
        assert_eq!(data.properties["deep"], PropertyValue::Vector(vec![0.0, 0.2, 0.3]));
        assert!(matches!(data.properties["ripples"], PropertyValue::Picture(_)));
        assert_eq!(toml::from_str::<MaterialData>(&toml::to_string(&data).unwrap()).unwrap(), data);
        let plain = toml::to_string(&MaterialData::default()).unwrap();
        assert!(!plain.contains("shader") && !plain.contains("properties"), "left out when standard: {plain}");
        let toon: MaterialData = toml::from_str("shader = \"builtin:toon\"\n").unwrap();
        assert_eq!(toon.shader, Some(crate::shaders::ShaderRef::Builtin(crate::shaders::BuiltinShader::Toon)));
        assert!(toml::to_string(&toon).unwrap().contains("shader = \"builtin:toon\""));
    }

    #[test]
    fn a_displaced_materials_height_map_reads_and_writes_back_and_is_left_out_unused() {
        let text = "height_map = \"0000000000000000000000000000000c\"\ndisplacement = 0.4\ndetail = 3.0\n";
        let data: MaterialData = toml::from_str(text).unwrap();
        assert!(data.map(MaterialMap::Height).is_some());
        assert_eq!((data.displacement, data.detail), (0.4, 3.0));
        assert_eq!(toml::from_str::<MaterialData>(&toml::to_string(&data).unwrap()).unwrap(), data);
        let plain = toml::to_string(&MaterialData::default()).unwrap();
        assert!(!plain.contains("height") && !plain.contains("displacement") && !plain.contains("detail"), "{plain}");
        // Without a height map, nothing moves it.
        let unmapped = MaterialData { height_map: None, ..data };
        assert_eq!(unmapped.desc([None; 6]).displacement, 0.0);
    }

    #[test]
    fn a_two_sided_material_reads_and_writes_back_and_draws_apart_from_a_one_sided_one() {
        let data: MaterialData = toml::from_str("two_sided = true\n").unwrap();
        assert!(data.two_sided && data.desc([None; 6]).two_sided, "the GPU's material is drawn from both sides");
        assert_eq!(toml::from_str::<MaterialData>(&toml::to_string(&data).unwrap()).unwrap(), data);
        assert!(!toml::to_string(&MaterialData::default()).unwrap().contains("two_sided"), "left out when one-sided");
        let one_sided = MaterialData { two_sided: false, ..data.clone() };
        assert_ne!(one_sided.key(), data.key(), "a one-sided material is a GPU material of its own");
    }
}

/// The file a world of blocks' painted maps are kept in, beside it.
pub fn maps_file(world: &str) -> String {
    match world.strip_suffix(".blockworld") {
        Some(stem) => format!("{stem}.maps"),
        None => format!("{world}.maps"),
    }
}

/// A reader over the same content as `source`, for a thread of its own.
fn worker_reader(source: &Source) -> Box<dyn AssetReader> {
    match source {
        Source::Folder(_, mounts) => Box::new(FolderReader::mounted(mounts.clone())),
        Source::Bundles(_, layers) => {
            let (base_dir, base) = &layers[0];
            let mut reader = BundleReader::new(base_dir, base);
            layers[1..].iter().for_each(|(dir, catalog)| reader.mount(dir, catalog));
            Box::new(reader)
        }
    }
}
