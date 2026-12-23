//! GPU storage for meshes, materials and textures.
//!
//! Every mesh lives in one shared vertex buffer and one shared index buffer,
//! described by a mesh table, so a single indirect draw call can draw any
//! mix of meshes. Its meshlets live in a shared meshlet table the same way,
//! with their vertices and triangles beside it. Content frees what nothing uses; the space and slots go
//! back to their allocators once no frame in flight can still read them.

use std::sync::Arc;

use std::collections::HashMap;
use voxear_core::math::Vec3;

use anyhow::{Context, Result, ensure};
use ash::nv;
use voxear_rhi::{
    AccelerationStructure, BUILD_INPUT, Bindless, Buffer, FRAMES_IN_FLIGHT, Gpu, Image, ImageDesc, MemoryLocation,
    TextureId, Transition, Triangles, mip_barrier, vk,
};

use crate::{
    alloc::{RangeAllocator, SlotAllocator},
    bvh::MeshHierarchies,
    cooked::{CookedModel, CookedTexture},
    gpu::{
        GpuMaterial, GpuMesh, GpuMeshLod, GpuMeshlet, MATERIAL_FOLIAGE, MATERIAL_GLASS, MATERIAL_NORMAL_MAP,
        MATERIAL_PROPERTIES, SHADER_GLOBALS, STANDARD_SHADER,
    },
    lod::{Lod, LodInfo, MAX_LODS, build_lods},
    mesh::{MeshData, MeshTriangles, Primitive, Vertex},
    meshlets::MeshMeshlets,
    payload::{Payload, tile_len},
    seasons::Leaves,
    skeleton::SkinVertex,
};

/// How a material's emission moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Glow {
    /// As it is set.
    #[default]
    Steady,
    /// Up and down evenly, as a beacon.
    Pulse,
    /// Slowly in and out, resting dim between, as a glowing mushroom.
    Breathe,
    /// Unsteadily, as a flame or a firefly.
    Flicker,
}

impl Glow {
    pub const ALL: [Glow; 4] = [Glow::Steady, Glow::Pulse, Glow::Breathe, Glow::Flicker];

    pub fn name(self) -> &'static str {
        match self {
            Glow::Steady => "Steady",
            Glow::Pulse => "Pulse",
            Glow::Breathe => "Breathe",
            Glow::Flicker => "Flicker",
        }
    }
}

/// How many vertices all meshes may keep, 60 bytes each with their lightmap
/// UVs: models and worlds of blocks' lighting share it (see
/// [`MeshPoolUse`]). A world of cubes 900 blocks across takes nearly three
/// million for its chunks' meshes for rays, each block's face keeping its
/// corners to itself. Posed vertices have a pool of their own (see
/// `skinning`).
const MAX_VERTICES: u64 = 8 * 1024 * 1024;
/// How much of the shared vertex and index space worlds of blocks' lighting
/// may hold, in percent, unless the project says otherwise: the rest is kept
/// free for models to arrive into (see [`Assets::set_lighting_share`]).
pub const DEFAULT_LIGHTING_SHARE: u32 = 75;
/// The least and most share of the space lighting may be given, in percent.
pub const MIN_LIGHTING_SHARE: u32 = 10;
pub const MAX_LIGHTING_SHARE: u32 = 95;
/// How many skinned vertices' bones the meshes' pool holds at first (see
/// `skeleton::SkinVertex`): a few characters' worth; a fleet of ships
/// takes over half a million. It doubles as more are needed, up to the most
/// it holds, 16 bytes a vertex: 4 MB at first, 1 GB at the most.
const FIRST_SKIN_VERTICES: u64 = 256 * 1024;
const MOST_SKIN_VERTICES: u64 = 64 * 1024 * 1024;
/// Words the blend shapes' pool holds at first, and the most it grows to.
const FIRST_SHAPE_WORDS: u64 = 64 * 1024;
const MOST_SHAPE_WORDS: u64 = 64 * 1024 * 1024;
const MAX_INDICES: u64 = 16 * 1024 * 1024;
const MAX_MESHES: u64 = 16 * 1024;
/// Enough for every index in meshlets of 32 triangles, as cubes fill them: a
/// cube's faces share no vertices, so sixteen of them are the most a meshlet
/// has room for.
const MAX_MESHLETS: u64 = MAX_INDICES / (3 * 32);
/// A meshlet has about half as many vertices as triangles; this allows three
/// for every two.
const MAX_MESHLET_VERTICES: u64 = MAX_INDICES / 2;
const MAX_MESHLET_TRIANGLES: u64 = MAX_INDICES / 3;
const MAX_MATERIALS: u64 = 4096;
/// The shared space's memory grows by at least this share of its most at
/// a time, and by at least half of what it holds, so it is bound a few
/// times as a world loads rather than once a mesh.
const SPACE_STEP: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeshHandle(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterialHandle(pub u32);

/// A PBR metal/rough material, as in glTF.
#[derive(Clone, Copy, Debug)]
pub struct MaterialDesc {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub base_color_texture: Option<TextureId>,
    /// Green is roughness, blue is metallic.
    pub metallic_roughness_texture: Option<TextureId>,
    pub normal_texture: Option<TextureId>,
    pub normal_scale: f32,
    pub emissive_texture: Option<TextureId>,
    pub alpha_cutoff: Option<f32>,
    /// Its base colour's pixels drawn sharp however near, each a square of
    /// one colour, as a box model's are, rather than smoothed into the next.
    pub pixels: bool,
    /// Its pictures are five tiles side by side, for a block's face that
    /// joins those of its kind beside it: the face alone, with its border
    /// all round; filled, with none; joined left and right; joined up and
    /// down; and joined all round, its inner corners showing. Each corner
    /// of a face is drawn from the tile the faces round it make it (see
    /// `shaders/blocks.slang`). Only a world of blocks draws it so.
    pub connected: bool,
    /// How many metres up from where it meets a terrain a model drawn with
    /// it blends into the ground's own look; 0 for not at all.
    pub ground_blend: f32,
    /// Drawn from both sides, its back lit as a front is, for leaves on
    /// cards and scans open behind. Not displaced.
    pub two_sided: bool,
    /// Lit as leaves are: light wrapped round, through the leaf against the
    /// sun, and a rim of the sun's colour.
    pub foliage: bool,
    /// Glass: what lies behind shows through it, tinted by the base colour,
    /// bent a little, and blurred as roughness rises, with the surroundings
    /// reflected in it, more at grazing angles. Glass casts no shadow, and
    /// light passes it.
    pub glass: bool,
    /// Glass's index of refraction: 1.5 for window glass, higher bends and
    /// reflects more (1.33 water, 2.4 diamond).
    pub ior: f32,
    /// How much a plant drawn with it bends in a Wind Zone's wind from the
    /// ground up: 1 as a sapling does, 0 not at all. Give a tree's trunk and
    /// leaves the same, so the leaves stay on their branches.
    pub wind_bend: f32,
    /// How much its leaves flutter in the wind, along their faces.
    pub wind_flutter: f32,
    /// What its leaves do through the year, where it is foliage and the
    /// level has Seasons.
    pub leaves: Leaves,
    /// How its emission moves: steady, or pulsing, breathing or flickering,
    /// `glow_speed` times a second, each Obj or plant at its own moment.
    pub glow: Glow,
    pub glow_speed: f32,
    /// Its emissive texture's alpha picks which of its colours move alike,
    /// each group's motion and speed the first two of its `properties` at
    /// that place, the first group steady, as a box model's glowing colours
    /// are (see `box_model::glow`).
    pub glow_groups: bool,
    /// A plant's impostor, whose base colour and normal textures are its
    /// atlas, its normals in the plant's own space (see `impostors`).
    pub impostor: bool,
    /// The custom shader it is drawn with, by its number among the
    /// project's, or `STANDARD_SHADER`, and the shader's properties, each a
    /// `float4`, in the order the shader declares them.
    pub shader: u32,
    pub properties: [[f32; 4]; MATERIAL_PROPERTIES],
    /// How far its custom shader's vertex function may move a vertex, in
    /// metres, which culling allows for.
    pub max_offset: f32,
    /// A height map moving the surface out along its normal, `displacement`
    /// metres from its lowest to its highest, the mesh its middle; diced on
    /// the GPU so each diced edge spans `detail` pixels (see `dice`).
    pub height_texture: Option<TextureId>,
    pub displacement: f32,
    pub detail: f32,
    /// The acoustic preset sound rays hear it as, plus one, in the order of
    /// `voxear_physics::scene::Acoustic`; 0 to guess from its look: metal
    /// where it is metallic, glass for glass, and otherwise generic.
    pub acoustic: u32,
    /// Which of an Obj's tints fall where on it, read as its base colour is:
    /// its red, green and blue how much of the first, second and third tint
    /// a pixel takes, and black none, so that pixel keeps its own colour.
    /// `None` lays the first tint over all of it (see `ModelRenderer::tints`).
    pub tint_mask: Option<TextureId>,
}

impl Default for MaterialDesc {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            base_color_texture: None,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            emissive_texture: None,
            alpha_cutoff: None,
            pixels: false,
            connected: false,
            ground_blend: 0.0,
            two_sided: false,
            foliage: false,
            glass: false,
            ior: 1.5,
            wind_bend: 0.0,
            wind_flutter: 0.0,
            leaves: Leaves::Turn,
            glow: Glow::Steady,
            glow_speed: 1.0,
            glow_groups: false,
            impostor: false,
            shader: STANDARD_SHADER,
            properties: [[0.0; 4]; MATERIAL_PROPERTIES],
            max_offset: 0.0,
            height_texture: None,
            displacement: 0.0,
            detail: 6.0,
            acoustic: 0,
            tint_mask: None,
        }
    }
}

/// RGBA8 pixels for [`Assets::add_texture`]. Colour textures are `srgb`;
/// data textures (normals, roughness) must not be.
pub struct TextureSource<'a> {
    pub name: &'a str,
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
    pub srgb: bool,
}

/// How much of the GPU asset storage is in use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssetUsage {
    pub meshes: u32,
    pub materials: u32,
    pub textures: u32,
    pub vertices: u64,
    pub indices: u64,
    /// Freed, but waiting for frames in flight to finish with them.
    pub retiring: u32,
    /// Cooked model bytes the GPU has decompressed since startup.
    pub decompressed_on_gpu: u64,
    pub pool: MeshPoolUse,
}

/// What the shared vertex and index space holds, and who holds it: models
/// (and everything else drawn from it: built-in meshes, skinned parts'
/// poses), and worlds of blocks' lighting, their chunks' meshes for the
/// GI's and sound's rays. Lighting may take no more than leaves the share
/// of the space it is not given free, and gives back its farthest chunks
/// as models take that room (see [`Assets::set_lighting_share`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct MeshPoolUse {
    /// Room for this many vertices and indices in all.
    pub vertex_capacity: u64,
    pub index_capacity: u64,
    /// Held by models, built-in meshes and poses.
    pub model_vertices: u64,
    pub model_indices: u64,
    /// Held by worlds of blocks' lighting, in this many chunks' meshes, the
    /// farthest of them this many metres from the camera.
    pub lighting_vertices: u64,
    pub lighting_indices: u64,
    pub lighting_meshes: u32,
    pub lighting_reach: u32,
    /// Freed, and free again once frames in flight are done with it.
    pub freeing_vertices: u64,
    pub freeing_indices: u64,
    /// Free now.
    pub free_vertices: u64,
    pub free_indices: u64,
    /// The most of the space lighting may take, in percent.
    pub lighting_share: u32,
    /// Lighting chunks given back so far for models to fit, and of those,
    /// how many at once, waiting for the GPU, as a model did not fit even in
    /// the room kept free.
    pub given_back: u64,
    pub given_back_at_once: u64,
}

impl MeshPoolUse {
    /// One line, as an error or a log says it: how full the space is, and
    /// who holds it.
    pub fn describe(&self) -> String {
        let m = |count: u64| format!("{:.2}M", count as f64 / 1e6);
        format!(
            "vertices {} of {} used: models {}, block lighting {} in {} chunks, freeing {}, free {}; \
             indices {} of {}: models {}, block lighting {}, freeing {}, free {}",
            m(self.vertex_capacity - self.free_vertices),
            m(self.vertex_capacity),
            m(self.model_vertices),
            m(self.lighting_vertices),
            self.lighting_meshes,
            m(self.freeing_vertices),
            m(self.free_vertices),
            m(self.index_capacity - self.free_indices),
            m(self.index_capacity),
            m(self.model_indices),
            m(self.lighting_indices),
            m(self.freeing_indices),
            m(self.free_indices),
        )
    }
}

/// A world of blocks' lighting mesh: how many vertices and indices it holds,
/// how far it is from the camera, in metres, for the farthest to be given
/// back first, and the frame it was made in.
#[derive(Clone, Copy)]
struct Lit {
    room: [u64; 2],
    away: f32,
    made: u64,
    terrain: bool,
}

/// Where a mesh's data sits in the shared buffers, each as (offset, count).
#[derive(Clone, Copy, Default)]
struct Space {
    vertices: (u64, u64),
    indices: (u64, u64),
    meshlets: (u64, u64),
    meshlet_vertices: (u64, u64),
    meshlet_triangles: (u64, u64),
}

impl Space {
    fn ranges(&self) -> [(u64, u64); 5] {
        [self.vertices, self.indices, self.meshlets, self.meshlet_vertices, self.meshlet_triangles]
    }
}

/// Where a mesh's data sits in the shared buffers, how many indices its
/// most detailed LOD, which comes first, has, and its bounding sphere.
#[derive(Clone, Copy)]
struct MeshRanges {
    space: Space,
    first_lod: u32,
    sphere: (Vec3, f32),
    /// Each LOD's triangles and error, for the editor to show.
    lods: [LodInfo; MAX_LODS],
    lod_count: u8,
}

impl MeshRanges {
    fn new(space: Space) -> Self {
        let lods = [LodInfo::default(); MAX_LODS];
        Self { space, first_lod: 0, sphere: (Vec3::ZERO, 0.0), lods, lod_count: 0 }
    }

    /// Keeps what the editor shows of a mesh's LODs.
    fn keep_lods(&mut self, lods: impl Iterator<Item = LodInfo>) {
        self.lod_count = 0;
        for (slot, lod) in self.lods.iter_mut().zip(lods) {
            *slot = lod;
            self.lod_count += 1;
        }
    }
}

enum Retiring {
    Mesh(MeshHandle),
    /// A replaced or freed mesh's bottom level, for ray queries.
    BottomLevel(AccelerationStructure),
    /// A replaced mesh's old space.
    Space(Space),
    /// A pool's buffer, replaced by a larger one.
    Buffer(Buffer),
    Material(MaterialHandle),
    Texture(TextureId),
}

pub struct Assets {
    pub vertices: Buffer,
    pub indices: Buffer,
    pub meshes: Buffer,
    pub meshlets: Buffer,
    /// Each meshlet's vertices, as indices into its mesh's.
    pub meshlet_vertices: Buffer,
    /// Each meshlet's triangles, three bytes into its vertices a word.
    pub meshlet_triangles: Buffer,
    pub materials: Buffer,
    /// Each material's custom shader's properties, by its slot.
    pub material_properties: Buffer,
    /// The global shader values, `SHADER_GLOBALS` for each frame in flight
    /// (see `shader_globals_at`).
    pub shader_globals: Buffer,
    /// Each skinned mesh's vertices' bones, one for each of its vertices,
    /// where its skin starts (see `skin_of`).
    pub skins: Buffer,
    skin_space: RangeAllocator,
    /// Every skin kept in the pool, where it is there, for a larger pool to
    /// be given.
    skins_kept: Vec<SkinVertex>,
    skin_ranges: HashMap<MeshHandle, (u64, u64)>,
    /// Skinned meshes whose every vertex is bound whole to one bone, as a
    /// box model's are: posed by their bones where they are drawn, with no
    /// posed vertices of their own (see `skinning`).
    rigid_skins: std::collections::HashSet<MeshHandle>,
    /// Each mesh's blend shapes, a block of words each as `blend_shapes`
    /// packs them, where its block starts (see `shapes_of`); kept here too,
    /// for a larger pool to be given; and each mesh's block and its shapes'
    /// names.
    pub shapes: Buffer,
    shape_space: RangeAllocator,
    shapes_kept: Vec<u32>,
    shape_blocks: HashMap<MeshHandle, (u64, u64, Arc<[String]>)>,
    /// Each vertex's lightmap UVs, at the same place as the vertex is in
    /// `vertices`, for meshes that have them (see `lightmap_uvs`).
    pub lightmap_uvs: Buffer,
    /// The meshes that have lightmap UVs, with how much of the 0-to-1
    /// square their lightmap UVs cover and their surfaces' area.
    lightmapped: HashMap<MeshHandle, (f32, f32)>,
    /// Vertex, index, meshlet, meshlet vertex and meshlet triangle space.
    space: [RangeAllocator; 5],
    mesh_slots: SlotAllocator,
    material_slots: SlotAllocator,
    /// The glass materials, which are drawn apart from the rest.
    glass: Vec<MaterialHandle>,
    /// The cut-out materials, whose instances rays test for holes.
    cut_out: Vec<MaterialHandle>,
    /// Each material's acoustic preset, plus one, where it gives one.
    acoustics: HashMap<MaterialHandle, u32>,
    mesh_ranges: HashMap<MeshHandle, MeshRanges>,
    /// The most meshlets any LOD of each mesh has, by its slot: the most one
    /// draw of it can turn into.
    most_meshlets: Vec<u32>,
    /// Each mesh's box in its own space, for picking: exact for meshes
    /// uploaded from their vertices, the bounding sphere's box for cooked ones.
    mesh_bounds: HashMap<MeshHandle, (Vec3, Vec3)>,
    /// How many times `mesh_bounds` has changed, for copies of it to know
    /// when they are out of date.
    bounds_changes: u64,
    /// Meshes' finest triangles read back for picking, kept once read.
    triangles: std::sync::Mutex<HashMap<MeshHandle, Arc<MeshTriangles>>>,
    textures: HashMap<TextureId, Image>,
    /// Freed resources and the frame from which nothing in flight uses them.
    retiring: Vec<(u64, Retiring)>,
    /// Each mesh's bottom level, where ray tracing is on, and those replaced
    /// since the last frame, waiting to be retired.
    bottom_levels: HashMap<MeshHandle, AccelerationStructure>,
    /// Counts each bottom level built or freed, so a top level built from
    /// the same instances knows whether what they point at changed.
    pub bottom_level_changes: u64,
    /// Each mesh's hierarchy of triangles, where the GI's rays are traced in a
    /// compute shader.
    pub hierarchies: Option<MeshHierarchies>,
    retired_levels: Vec<AccelerationStructure>,
    white: TextureId,
    primitives: HashMap<Primitive, MeshHandle>,
    pub default_material: MaterialHandle,
    /// Payload bytes the GPU has decompressed, so far.
    pub decompressed_on_gpu: u64,
    /// The LTC tables area lights shade with, matrices then amplitudes (see
    /// `ltc`).
    pub ltc: [TextureId; 2],
    /// The smoke's and mist's noise, baked once (see `smoke::noise_atlas`).
    pub smoke_noise: TextureId,
    /// The dappled light under leaves, a cookie for the sun (see `canopy`).
    pub canopy: TextureId,
    /// The built-in textures particles are drawn with, made once, as
    /// `effects::BuiltinTexture::PICTURES` lists them.
    pub particle_textures: [TextureId; 5],
    /// The Puff's two maps for being lit from six sides (see
    /// `effects::BuiltinTexture::light_maps`).
    pub puff_light_maps: [TextureId; 2],
    /// The six-way flipbooks' textures once baked, in
    /// `effects::BuiltinTexture::FLIPBOOKS`' order: a picture to draw
    /// without its maps, then its two maps.
    pub particle_flipbooks: [Option<[TextureId; 4]>; 3],
    /// Their bake, on a thread of its own while the renderer starts and runs.
    flipbook_bake: Option<std::thread::JoinHandle<()>>,
    /// The built-in meshes particles can be drawn as, in
    /// `BuiltinMesh::ALL`'s order.
    pub particle_meshes: [MeshHandle; crate::particle_meshes::BuiltinMesh::ALL.len()],
    /// Plants' impostors, baked and asked for (see `impostors`).
    pub impostors: crate::impostors::ImpostorTable,
    /// Plants' grids of cubes, for their voxel impostors (see
    /// `plant_voxels`).
    pub plant_voxels: crate::plant_voxels::PlantVoxels,
    /// Materials drawn as leaves are, so an impostor of a plant is too.
    foliage_materials: std::collections::HashSet<MaterialHandle>,
    /// Materials whose vertices move as they are drawn, in the wind or by a
    /// custom shader, so what they are on never stands still.
    moving_materials: std::collections::HashSet<MaterialHandle>,
    /// Two-sided materials, whose casters shadows draw from lists of their own.
    two_sided_materials: std::collections::HashSet<MaterialHandle>,
    /// Materials with a tint mask.
    tint_masked: std::collections::HashSet<MaterialHandle>,
    /// How many times a material has been written again, so what keeps
    /// shadows drawn with them knows when to draw them again.
    material_writes: u64,
    /// Worlds of blocks' lighting meshes (see [`MeshPoolUse`]), and the room
    /// they hold between them.
    lighting: HashMap<MeshHandle, Lit>,
    lighting_room: [u64; 2],
    /// The meshes freed and waiting for frames in flight, so none is freed
    /// twice.
    retiring_meshes: std::collections::HashSet<MeshHandle>,
    /// The vertices and indices retiring holds, free once frames in flight
    /// are done with them.
    freeing_room: [u64; 2],
    /// How much of the space lighting may take, in percent.
    lighting_share: u32,
    /// Lighting meshes given back for models to fit, for their worlds to
    /// let go of (see [`take_given_back`](Self::take_given_back)).
    given_back: Vec<MeshHandle>,
    /// The same for terrains' tiles' meshes for rays (see
    /// [`take_terrain_given_back`](Self::take_terrain_given_back)).
    terrain_given_back: Vec<MeshHandle>,
    given_back_count: [u64; 2],
    /// The frame `collect` was last called for.
    frame: u64,
    /// Whether the shared space's buffers are sparse, their memory bound
    /// as meshes fill them ([`fit_space`](Self::fit_space)).
    sparse: bool,
}

/// What share of its most the shared space is made at where it cannot grow:
/// whole where the GPU has four times its bytes free, and else halved until
/// it does, to an eighth at the least.
fn space_share(free: u64) -> u64 {
    let whole = MAX_VERTICES * (size_of::<Vertex>() as u64 + 8)
        + MAX_INDICES * 4
        + MAX_MESHLETS * size_of::<GpuMeshlet>() as u64
        + (MAX_MESHLET_VERTICES + MAX_MESHLET_TRIANGLES) * 4;
    let mut share = 1;
    while share < 8 && whole / share * 4 > free {
        share *= 2;
    }
    share
}

impl Assets {
    /// Where frame in flight `slot`'s global shader values start.
    pub fn shader_globals_at(&self, slot: usize) -> u64 {
        self.shader_globals.address + (slot % FRAMES_IN_FLIGHT * SHADER_GLOBALS * 16) as u64
    }

    /// Writes frame in flight `slot`'s global shader values, the first
    /// `SHADER_GLOBALS` of `values`, the rest 0.
    pub fn write_shader_globals(&self, slot: usize, values: &[[f32; 4]]) {
        let mut all = [[0.0f32; 4]; SHADER_GLOBALS];
        for (slot, value) in all.iter_mut().zip(values) {
            *slot = *value;
        }
        self.shader_globals.write((slot % FRAMES_IN_FLIGHT * SHADER_GLOBALS * 16) as u64, &all);
    }

    /// `software_rays` keeps a hierarchy of each mesh's triangles, for the
    /// GI's rays to walk in a compute shader.
    pub fn new(gpu: &Gpu, bindless: &mut Bindless, software_rays: bool) -> Result<Self> {
        let device_local = MemoryLocation::GpuOnly;
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        // Ray tracing builds each mesh's bottom level straight from the shared buffers.
        let traced = if gpu.acceleration_structure.is_some() { BUILD_INPUT } else { vk::BufferUsageFlags::empty() };
        // Read back for the editor's picking (`mesh_triangles`).
        let read = vk::BufferUsageFlags::TRANSFER_SRC;
        // The space every mesh shares takes memory as meshes fill it, where the GPU binds memory to a buffer a
        // piece at a time; elsewhere it is made whole at the start, smaller where the GPU has little free.
        let sparse = gpu.sparse;
        let share = match sparse {
            true => 1,
            false => space_share(gpu.memory_budget().left()),
        };
        let shared = |name: &str, bytes: u64, usage: vk::BufferUsageFlags| match sparse {
            true => gpu.create_sparse_buffer(name, bytes, usage),
            false => gpu.create_buffer(name, bytes / share, usage, device_local),
        };
        let vertices = shared("vertices", MAX_VERTICES * size_of::<Vertex>() as u64, storage | traced | read)?;
        let index_usage = vk::BufferUsageFlags::INDEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST | traced | read;
        let indices = shared("indices", MAX_INDICES * 4, index_usage)?;
        let meshes = gpu.create_buffer("meshes", MAX_MESHES * size_of::<GpuMesh>() as u64, storage, device_local)?;
        let skins =
            gpu.create_buffer("skins", FIRST_SKIN_VERTICES * size_of::<SkinVertex>() as u64, storage, device_local)?;
        let shapes = gpu.create_buffer("blend shapes", FIRST_SHAPE_WORDS * 4, storage, device_local)?;
        // Read back for a lightmap bake.
        let lightmap_uvs = shared("lightmap uvs", MAX_VERTICES * 8, storage | read)?;
        let meshlets = shared("meshlets", MAX_MESHLETS * size_of::<GpuMeshlet>() as u64, storage)?;
        let meshlet_vertices = shared("meshlet vertices", MAX_MESHLET_VERTICES * 4, storage)?;
        let meshlet_triangles = shared("meshlet triangles", MAX_MESHLET_TRIANGLES * 4, storage)?;
        if share > 1 {
            tracing::info!("the meshes' shared space is made a {share}th of its most, to fit the GPU's free memory");
        }
        let materials =
            gpu.create_buffer("materials", MAX_MATERIALS * size_of::<GpuMaterial>() as u64, storage, device_local)?;
        let property_bytes = MAX_MATERIALS * (MATERIAL_PROPERTIES * 16) as u64;
        let material_properties = gpu.create_buffer("material properties", property_bytes, storage, device_local)?;
        let global_bytes = (FRAMES_IN_FLIGHT * SHADER_GLOBALS * 16) as u64;
        let shader_globals = gpu.create_buffer("shader globals", global_bytes, storage, MemoryLocation::CpuToGpu)?;

        let mut assets = Self {
            vertices,
            indices,
            meshes,
            meshlets,
            meshlet_vertices,
            meshlet_triangles,
            materials,
            material_properties,
            shader_globals,
            skins,
            skin_space: RangeAllocator::new(FIRST_SKIN_VERTICES),
            skins_kept: Vec::new(),
            skin_ranges: HashMap::new(),
            rigid_skins: std::collections::HashSet::new(),
            shapes,
            shape_space: RangeAllocator::new(FIRST_SHAPE_WORDS),
            shapes_kept: Vec::new(),
            shape_blocks: HashMap::new(),
            lightmap_uvs,
            lightmapped: Default::default(),
            space: [MAX_VERTICES, MAX_INDICES, MAX_MESHLETS, MAX_MESHLET_VERTICES, MAX_MESHLET_TRIANGLES]
                .map(|most| RangeAllocator::new(most / share)),
            sparse,
            mesh_slots: SlotAllocator::new(MAX_MESHES as u32),
            mesh_bounds: HashMap::new(),
            bounds_changes: 0,
            triangles: std::sync::Mutex::new(HashMap::new()),
            material_slots: SlotAllocator::new(MAX_MATERIALS as u32),
            glass: Vec::new(),
            cut_out: Vec::new(),
            acoustics: HashMap::new(),
            mesh_ranges: HashMap::new(),
            most_meshlets: vec![0; MAX_MESHES as usize],
            textures: HashMap::new(),
            retiring: Vec::new(),
            bottom_levels: HashMap::new(),
            bottom_level_changes: 0,
            hierarchies: software_rays.then(|| MeshHierarchies::new(gpu, MAX_MESHES)).transpose()?,
            retired_levels: Vec::new(),
            white: TextureId(0),
            primitives: HashMap::new(),
            default_material: MaterialHandle(0),
            decompressed_on_gpu: 0,
            impostors: Default::default(),
            plant_voxels: Default::default(),
            foliage_materials: Default::default(),
            moving_materials: Default::default(),
            two_sided_materials: Default::default(),
            tint_masked: Default::default(),
            material_writes: 0,
            ltc: [TextureId(0); 2],
            smoke_noise: TextureId(0),
            canopy: TextureId(0),
            particle_textures: [TextureId(0); 5],
            puff_light_maps: [TextureId(0); 2],
            particle_flipbooks: [None; 3],
            flipbook_bake: std::thread::Builder::new()
                .name("flipbook bake".into())
                .spawn(|| {
                    for book in crate::effects::BuiltinTexture::FLIPBOOKS {
                        let _ = book.flipbook().map(|baked| baked.motion());
                    }
                })
                .ok(),
            particle_meshes: [MeshHandle(0); crate::particle_meshes::BuiltinMesh::ALL.len()],
            lighting: HashMap::new(),
            lighting_room: [0; 2],
            retiring_meshes: Default::default(),
            freeing_room: [0; 2],
            lighting_share: DEFAULT_LIGHTING_SHARE,
            given_back: Vec::new(),
            terrain_given_back: Vec::new(),
            given_back_count: [0; 2],
            frame: 0,
        };
        let white = TextureSource { name: "white", width: 1, height: 1, rgba: &[255; 4], srgb: false };
        assets.white = assets.add_texture(gpu, bindless, &white)?;
        assets.default_material = assets.add_material(gpu, &MaterialDesc::default())?;
        let (matrix, amplitude) = crate::ltc::encode();
        let size = (crate::ltc::LTC_SIZE as u32, crate::ltc::LTC_SIZE as u32);
        let format = vk::Format::R16G16B16A16_SFLOAT;
        for (slot, (name, texels)) in [("LTC matrices", matrix), ("LTC amplitudes", amplitude)].into_iter().enumerate() {
            let bytes = bytemuck::cast_slice(&texels).to_vec();
            assets.ltc[slot] = assets.add_texture_mips(gpu, bindless, name, size, format, &[bytes])?;
        }
        let (side, noise) = crate::smoke::noise_atlas();
        let format = vk::Format::R8G8B8A8_UNORM;
        assets.smoke_noise = assets.add_texture_mips(gpu, bindless, "smoke noise", (side, side), format, &[noise])?;
        let side = crate::canopy::CANOPY_SIZE;
        let canopy = crate::canopy::canopy_cookie();
        assets.canopy = assets.add_texture(gpu, bindless, &TextureSource { name: "canopy", width: side, height: side, rgba: &canopy, srgb: true })?;
        for (slot, texture) in crate::effects::BuiltinTexture::PICTURES.into_iter().enumerate() {
            let Some((side, rgba)) = texture.picture() else { continue };
            let name = format!("particle {}", texture.name().to_lowercase());
            let source = TextureSource { name: &name, width: side, height: side, rgba: &rgba, srgb: false };
            assets.particle_textures[slot] = assets.add_texture(gpu, bindless, &source)?;
        }
        for (slot, mesh) in crate::particle_meshes::BuiltinMesh::ALL.into_iter().enumerate() {
            assets.particle_meshes[slot] = assets.add_mesh(gpu, &mesh.mesh())?;
        }
        if let Some((side, maps)) = crate::effects::BuiltinTexture::Puff.light_maps() {
            for (slot, (name, rgba)) in ["particle puff lit a", "particle puff lit b"].into_iter().zip(&maps).enumerate() {
                let source = TextureSource { name, width: side, height: side, rgba, srgb: false };
                assets.puff_light_maps[slot] = assets.add_texture(gpu, bindless, &source)?;
            }
        }
        Ok(assets)
    }

    /// Uploads a mesh with an automatically generated LOD chain.
    pub fn add_mesh(&mut self, gpu: &Gpu, mesh: &MeshData) -> Result<MeshHandle> {
        self.add_mesh_with_lods(gpu, mesh, &build_lods(mesh))
    }

    /// Uploads a mesh whose LOD chain was built already, such as on a
    /// loading thread.
    pub fn add_mesh_with_lods(&mut self, gpu: &Gpu, mesh: &MeshData, lods: &[Lod]) -> Result<MeshHandle> {
        let meshlets = MeshMeshlets::gather(lods.iter().map(|lod| &lod.meshlets));
        let (handle, ranges) = self.reserve_mesh(gpu, sizes(mesh, lods, &meshlets))?;
        self.write_mesh(gpu, handle, ranges, mesh, lods, &meshlets)?;
        Ok(handle)
    }

    /// Uploads a world of blocks' lighting mesh, one of its chunks' meshes for
    /// rays, `away` metres from the camera, where lighting's share of the
    /// space has room for it beside what is kept free for models; it fails
    /// otherwise, and nothing is given back for it.
    pub(crate) fn add_lighting_mesh(
        &mut self,
        gpu: &Gpu,
        mesh: &MeshData,
        lods: &[Lod],
        away: f32,
    ) -> Result<MeshHandle> {
        self.add_lit(gpu, mesh, lods, away, false)
    }

    /// The same for a terrain's tile's mesh for rays, which takes lighting's
    /// share of the space as a chunk's does and is given back the same way,
    /// farthest first (see [`take_terrain_given_back`](Self::take_terrain_given_back)).
    pub(crate) fn add_terrain_lighting_mesh(
        &mut self,
        gpu: &Gpu,
        mesh: &MeshData,
        lods: &[Lod],
        away: f32,
    ) -> Result<MeshHandle> {
        self.add_lit(gpu, mesh, lods, away, true)
    }

    fn add_lit(&mut self, gpu: &Gpu, mesh: &MeshData, lods: &[Lod], away: f32, terrain: bool) -> Result<MeshHandle> {
        let meshlets = MeshMeshlets::gather(lods.iter().map(|lod| &lod.meshlets));
        let sizes = sizes(mesh, lods, &meshlets);
        let [vertices, indices] = self.lighting_room_left();
        if sizes[0] > vertices || sizes[1] > indices {
            anyhow::bail!(
                "block lighting's share of the mesh space is full ({}%): {}",
                self.lighting_share,
                self.pool_use().describe()
            );
        }
        let space = self.reserve_space(gpu, false, sizes)?;
        let Some(slot) = self.mesh_slots.alloc() else {
            self.free_space(space);
            anyhow::bail!("too many meshes");
        };
        let (handle, ranges) = (MeshHandle(slot), MeshRanges::new(space));
        self.mesh_ranges.insert(handle, ranges);
        let room = [sizes[0], sizes[1]];
        self.lighting.insert(handle, Lit { room, away, made: self.frame, terrain });
        self.lighting_room = [self.lighting_room[0] + room[0], self.lighting_room[1] + room[1]];
        self.write_mesh(gpu, handle, ranges, mesh, lods, &meshlets)?;
        Ok(handle)
    }

    /// How many more vertices and indices lighting may take now: as many as
    /// leave the share of the space it is not given free.
    fn lighting_room_left(&self) -> [u64; 2] {
        [0, 1].map(|pool| {
            let capacity = self.space[pool].capacity();
            let kept = capacity * u64::from(100 - self.lighting_share) / 100;
            (capacity - self.space[pool].used()).saturating_sub(kept)
        })
    }

    /// Whether lighting has no room left at all, so a world of blocks need not
    /// make a mesh to find out.
    pub(crate) fn lighting_full(&self) -> bool {
        self.lighting_room_left().contains(&0)
    }

    /// Says how far a lighting mesh is from the camera now, in metres.
    pub(crate) fn set_lighting_away(&mut self, mesh: MeshHandle, away: f32) {
        if let Some(lit) = self.lighting.get_mut(&mesh) {
            lit.away = away;
        }
    }

    /// How much of the shared vertex and index space worlds of blocks'
    /// lighting may take, in percent: the rest is kept free for models to
    /// arrive into, and as models take it, lighting gives back its farthest
    /// chunks until it is free again.
    pub fn set_lighting_share(&mut self, percent: u32) {
        self.lighting_share = percent.clamp(MIN_LIGHTING_SHARE, MAX_LIGHTING_SHARE);
    }

    /// The lighting meshes given back for models since this was last called:
    /// freed already, their worlds must let them go without freeing them.
    pub(crate) fn take_given_back(&mut self) -> Vec<MeshHandle> {
        std::mem::take(&mut self.given_back)
    }

    /// The terrains' meshes for rays given back for models since this was
    /// last called: freed already, their terrains must let them go without
    /// freeing them.
    pub(crate) fn take_terrain_given_back(&mut self) -> Vec<MeshHandle> {
        std::mem::take(&mut self.terrain_given_back)
    }

    /// Where a lighting mesh given back goes: to its terrain's list or its
    /// world of blocks'.
    fn hand_back(&mut self, mesh: MeshHandle, terrain: bool) {
        match terrain {
            true => self.terrain_given_back.push(mesh),
            false => self.given_back.push(mesh),
        }
    }

    /// Lowers how many vertices and indices the shared space has room for,
    /// as a GPU with less memory would have, where none is used past that
    /// yet: for tests to fill it quickly.
    pub fn limit_space(&mut self, vertices: u64, indices: u64) -> [u64; 2] {
        [self.space[0].limit(vertices), self.space[1].limit(indices)]
    }

    /// What the shared vertex and index space holds, and who holds it.
    pub fn pool_use(&self) -> MeshPoolUse {
        let [vertex_capacity, index_capacity] = [0, 1].map(|pool| self.space[pool].capacity());
        let [used_vertices, used_indices] = [0, 1].map(|pool| self.space[pool].used());
        let [freeing_vertices, freeing_indices] = self.freeing_room;
        let [lighting_vertices, lighting_indices] = self.lighting_room;
        MeshPoolUse {
            vertex_capacity,
            index_capacity,
            model_vertices: used_vertices.saturating_sub(lighting_vertices + freeing_vertices),
            model_indices: used_indices.saturating_sub(lighting_indices + freeing_indices),
            lighting_vertices,
            lighting_indices,
            lighting_meshes: self.lighting.len() as u32,
            lighting_reach: self.lighting.values().map(|lit| lit.away).fold(0.0, f32::max) as u32,
            freeing_vertices,
            freeing_indices,
            free_vertices: vertex_capacity - used_vertices,
            free_indices: index_capacity - used_indices,
            lighting_share: self.lighting_share,
            given_back: self.given_back_count[0],
            given_back_at_once: self.given_back_count[1],
        }
    }

    /// Lets a lighting mesh go, as it is freed.
    fn forget_lighting(&mut self, mesh: MeshHandle) {
        if let Some(lit) = self.lighting.remove(&mesh) {
            self.lighting_room = [0, 1].map(|pool| self.lighting_room[pool] - lit.room[pool]);
        }
    }

    /// The lighting meshes to give back for `needed` more vertices and
    /// indices, the farthest from the camera first, of those made before
    /// `before`.
    fn farthest_lighting(&self, needed: [u64; 2], before: u64) -> Vec<MeshHandle> {
        let lit = self.lighting.iter().filter(|(_, lit)| lit.made < before);
        farthest(lit.map(|(mesh, lit)| (*mesh, lit.room, lit.away)).collect(), needed)
    }

    /// Lighting gives back its farthest chunks while models hold some of the
    /// room kept free for them, so the next model has it: freed once frames
    /// in flight are done with them, a frame or two from now.
    fn keep_room_for_models(&mut self, frame: u64) {
        let needed = [0, 1].map(|pool| {
            let capacity = self.space[pool].capacity();
            let kept = capacity * u64::from(100 - self.lighting_share) / 100;
            let free = capacity - self.space[pool].used() + self.freeing_room[pool];
            kept.saturating_sub(free)
        });
        if needed == [0, 0] || self.lighting.is_empty() {
            return;
        }
        for mesh in self.farthest_lighting(needed, u64::MAX) {
            let terrain = self.lighting.get(&mesh).is_some_and(|lit| lit.terrain);
            self.free_mesh(mesh, frame);
            self.hand_back(mesh, terrain);
            self.given_back_count[0] += 1;
        }
    }

    /// Gives back lighting's farthest chunks for a model's `sizes` that did
    /// not fit, `short` of vertices (0) or indices (1), their room free at once: it waits for the GPU to finish the
    /// frames in flight, which may still read them. Lighting made this frame
    /// is kept, as its upload may not have been done yet. Whether any was
    /// given back.
    fn give_back_now(&mut self, gpu: &Gpu, sizes: [u64; 5], short: usize) -> bool {
        let mut needed = [0, 1].map(|pool| {
            let free = self.space[pool].capacity() - self.space[pool].used();
            sizes[pool].saturating_sub(free)
        });
        // Free enough, but in pieces: as much again, from wherever it comes.
        if needed[short] == 0 {
            needed[short] = sizes[short];
        }
        // None is given back where all of it would not make room enough.
        let free = self.space[short].capacity() - self.space[short].used();
        let held: u64 = self.lighting.values().filter(|lit| lit.made < self.frame).map(|lit| lit.room[short]).sum();
        if free + held < sizes[short] {
            return false;
        }
        let given = self.farthest_lighting(needed, self.frame);
        if given.is_empty() {
            return false;
        }
        voxear_core::profile_scope!("Give Back Block Lighting");
        let waiting = std::time::Instant::now();
        gpu.wait_idle();
        tracing::info!(
            "{} chunks of block lighting gave back their room at once for a model, the frame waiting {:.1} ms for the GPU",
            given.len(),
            waiting.elapsed().as_secs_f32() * 1000.0
        );
        for mesh in given {
            // Its slot and bottom level go as any freed mesh's do; only its room is free at once.
            if let Some(ranges) = self.mesh_ranges.get_mut(&mesh) {
                let space = std::mem::take(&mut ranges.space);
                self.free_space(space);
            }
            let terrain = self.lighting.get(&mesh).is_some_and(|lit| lit.terrain);
            self.forget_lighting(mesh);
            self.retire(self.frame, Retiring::Mesh(mesh));
            self.hand_back(mesh, terrain);
            self.given_back_count[0] += 1;
            self.given_back_count[1] += 1;
        }
        true
    }

    /// Puts new data behind a mesh's handle, as when its model is imported
    /// again with other settings: whatever draws the mesh draws the new data
    /// from the next frame. The old data's space is given back once frames
    /// in flight are done with it.
    pub fn replace_mesh(
        &mut self,
        gpu: &Gpu,
        mesh: MeshHandle,
        data: &MeshData,
        lods: &[Lod],
        frame: u64,
    ) -> Result<()> {
        let old = *self.mesh_ranges.get(&mesh).context("the mesh to replace is not loaded")?;
        let meshlets = MeshMeshlets::gather(lods.iter().map(|lod| &lod.meshlets));
        let ranges = MeshRanges::new(self.reserve_space(gpu, true, sizes(data, lods, &meshlets))?);
        self.mesh_ranges.insert(mesh, ranges);
        self.mesh_bounds.remove(&mesh);
        self.bounds_changes += 1;
        self.forget_triangles(mesh);
        self.write_mesh(gpu, mesh, ranges, data, lods, &meshlets)?;
        self.retire(frame, Retiring::Space(old.space));
        Ok(())
    }

    /// Writes a mesh's vertices, its LODs' indices and meshlets and its
    /// entry, into the space and slot reserved for it.
    fn write_mesh(
        &mut self,
        gpu: &Gpu,
        handle: MeshHandle,
        ranges: MeshRanges,
        mesh: &MeshData,
        lods: &[Lod],
        meshlets: &MeshMeshlets,
    ) -> Result<()> {
        let index_count: u64 = lods.iter().map(|lod| lod.indices.len() as u64).sum();
        let space = ranges.space;
        let (vertex_offset, index_start, slot) = (space.vertices.0, space.indices.0, handle.0);
        self.most_meshlets[slot as usize] = meshlets.most();
        if let (Some(ranges), Some(lod)) = (self.mesh_ranges.get_mut(&handle), lods.first()) {
            ranges.first_lod = lod.indices.len() as u32;
            ranges.sphere = mesh.bounds();
            ranges.keep_lods(lods.iter().map(|lod| LodInfo { triangles: lod.indices.len() as u32 / 3, error: lod.error }));
        }

        gpu.upload_buffer(
            &self.vertices,
            vertex_offset * size_of::<Vertex>() as u64,
            bytemuck::cast_slice(&mesh.vertices),
        )?;

        self.keep_skin(gpu, handle, &mesh.skin)?;
        let names: Vec<String> = mesh.shapes.iter().map(|shape| shape.name.clone()).collect();
        self.keep_shapes(gpu, handle, &crate::blend_shapes::pack(&mesh.shapes, mesh.vertices.len()), names)?;
        let has_lightmap_uvs = mesh.lightmap_uvs.len() == mesh.vertices.len() && !mesh.vertices.is_empty();
        if has_lightmap_uvs {
            gpu.upload_buffer(&self.lightmap_uvs, vertex_offset * 8, bytemuck::cast_slice(&mesh.lightmap_uvs))?;
            self.lightmapped.insert(handle, crate::lightmap_uvs::areas(mesh));
        } else {
            self.lightmapped.remove(&handle);
        }
        let (center, radius) = mesh.bounds();
        let lods_drawn =
            lods.iter().zip(&meshlets.counts).map(|(lod, &count)| (lod.error, lod.indices.len() as u32, count));
        let span = lods.first().map_or(0.0, |lod| uv_span(&mesh.vertices, &lod.indices));
        let entry = mesh_entry(space, lods_drawn, (center, radius), span);
        let indices: Vec<u32> = lods.iter().flat_map(|lod| lod.indices.iter().copied()).collect();
        debug_assert_eq!(indices.len() as u64, index_count);
        gpu.upload_buffer(&self.indices, index_start * 4, bytemuck::cast_slice(&indices))?;
        let meshlet_data: [(&Buffer, u64, &[u8]); 3] = [
            (
                &self.meshlets,
                space.meshlets.0 * size_of::<GpuMeshlet>() as u64,
                bytemuck::cast_slice(&meshlets.meshlets),
            ),
            (&self.meshlet_vertices, space.meshlet_vertices.0 * 4, bytemuck::cast_slice(&meshlets.vertices)),
            (&self.meshlet_triangles, space.meshlet_triangles.0 * 4, bytemuck::cast_slice(&meshlets.triangles)),
        ];
        for (buffer, offset, bytes) in meshlet_data.into_iter().filter(|(_, _, bytes)| !bytes.is_empty()) {
            gpu.upload_buffer(buffer, offset, bytes)?;
        }

        gpu.upload_buffer(&self.meshes, u64::from(slot) * size_of::<GpuMesh>() as u64, bytemuck::bytes_of(&entry))?;
        let (min, max) = mesh.vertices.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(min, max), v| {
            let p = Vec3::from(v.position);
            (min.min(p), max.max(p))
        });
        if !mesh.vertices.is_empty() {
            self.mesh_bounds.insert(handle, (min, max));
            self.bounds_changes += 1;
        }
        if let (Some(hierarchies), Some(lod)) = (&mut self.hierarchies, lods.first()) {
            let points: Vec<Vec3> = mesh.vertices.iter().map(|v| Vec3::from(v.position)).collect();
            hierarchies.add(gpu, handle.0, &points, &lod.indices)?;
        }
        self.build_bottom_level(gpu, handle)
    }

    /// Builds a mesh's bottom level from its most detailed LOD, where ray
    /// tracing is on, replacing any it had.
    fn build_bottom_level(&mut self, gpu: &Gpu, handle: MeshHandle) -> Result<()> {
        let Some(&ranges) = self.mesh_ranges.get(&handle) else {
            return Ok(());
        };
        if gpu.acceleration_structure.is_none() || ranges.first_lod < 3 {
            return Ok(());
        }
        let stride = size_of::<Vertex>() as u64;
        let triangles = Triangles {
            vertices: self.vertices.address + ranges.space.vertices.0 * stride,
            stride,
            vertex_count: ranges.space.vertices.1 as u32,
            indices: self.indices.address + ranges.space.indices.0 * 4,
            triangle_count: ranges.first_lod / 3,
        };
        let built = gpu.build_bottom_level(&format!("mesh {}", handle.0), triangles)?;
        self.bottom_level_changes += 1;
        if let Some(old) = self.bottom_levels.insert(handle, built) {
            self.retired_levels.push(old);
        }
        Ok(())
    }

    /// Where a mesh's bottom level is, for an instance of it in a top level;
    /// none without ray tracing.
    pub fn bottom_level(&self, mesh: MeshHandle) -> Option<vk::DeviceAddress> {
        self.bottom_levels.get(&mesh).map(|level| level.address)
    }

    /// Whether a mesh has lightmap UVs, so it can be baked into a lightmap.
    pub fn has_lightmap_uvs(&self, mesh: MeshHandle) -> bool {
        self.lightmapped.contains_key(&mesh)
    }

    /// How much of the 0-to-1 square a mesh's lightmap UVs cover, and its
    /// surface's area in its own space; none for a mesh without.
    pub fn lightmap_areas(&self, mesh: MeshHandle) -> Option<(f32, f32)> {
        self.lightmapped.get(&mesh).copied()
    }

    /// A mesh's finest triangles with their normals and lightmap UVs, read
    /// back from the GPU, for a lightmap bake: the points, normals and
    /// lightmap UVs of its vertices, and three indices a triangle. None for
    /// a mesh not loaded or without lightmap UVs.
    pub fn lightmap_triangles(&self, gpu: &Gpu, mesh: MeshHandle) -> Result<Option<crate::lightmapper::BakeMesh>> {
        let Some(ranges) = self.mesh_ranges.get(&mesh).filter(|_| self.lightmapped.contains_key(&mesh)) else {
            return Ok(None);
        };
        let stride = size_of::<Vertex>() as u64;
        let (start, count) = ranges.space.vertices;
        let bytes = gpu.read_buffer(&self.vertices, start * stride, count * stride)?;
        let vertices: Vec<Vertex> = bytemuck::pod_collect_to_vec(&bytes);
        let uvs = gpu.read_buffer(&self.lightmap_uvs, start * 8, count * 8)?;
        let indices = gpu.read_buffer(&self.indices, ranges.space.indices.0 * 4, u64::from(ranges.first_lod) * 4)?;
        Ok(Some(crate::lightmapper::BakeMesh {
            points: vertices.iter().map(|v| Vec3::from(v.position)).collect(),
            normals: vertices.iter().map(|v| Vec3::from(v.normal)).collect(),
            uvs: bytemuck::pod_collect_to_vec(&uvs),
            indices: bytemuck::pod_collect_to_vec(&indices),
        }))
    }

    /// A mesh's box in its own space, min and max corners.
    pub fn mesh_bounds(&self, mesh: MeshHandle) -> Option<(Vec3, Vec3)> {
        self.mesh_bounds.get(&mesh).copied()
    }

    /// Every mesh's box, with how many times they have changed.
    pub fn mesh_boxes(&self) -> (u64, &HashMap<MeshHandle, (Vec3, Vec3)>) {
        (self.bounds_changes, &self.mesh_bounds)
    }

    /// A mesh's finest triangles in its own space, read back from the GPU
    /// the first time they are asked for, as a cooked mesh's never pass
    /// through the CPU whole. For the editor's picking.
    pub fn mesh_triangles(&self, gpu: &Gpu, mesh: MeshHandle) -> Result<Option<Arc<MeshTriangles>>> {
        if let Some(kept) = self.triangles.lock().unwrap_or_else(|p| p.into_inner()).get(&mesh) {
            return Ok(Some(kept.clone()));
        }
        let Some(ranges) = self.mesh_ranges.get(&mesh) else { return Ok(None) };
        let stride = size_of::<Vertex>() as u64;
        let (start, count) = ranges.space.vertices;
        let bytes = gpu.read_buffer(&self.vertices, start * stride, count * stride)?;
        let vertices: Vec<Vertex> = bytemuck::pod_collect_to_vec(&bytes);
        let bytes = gpu.read_buffer(&self.indices, ranges.space.indices.0 * 4, u64::from(ranges.first_lod) * 4)?;
        let triangles = Arc::new(MeshTriangles {
            points: vertices.iter().map(|v| Vec3::from(v.position)).collect(),
            indices: bytemuck::pod_collect_to_vec(&bytes),
        });
        self.triangles.lock().unwrap_or_else(|p| p.into_inner()).insert(mesh, triangles.clone());
        Ok(Some(triangles))
    }

    /// A mesh's vertices and each of its LODs' triangles with its error, the
    /// most detailed first, read back from the GPU: for merging it into a
    /// level's far meshes. None for a mesh not loaded.
    pub fn mesh_source(&self, gpu: &Gpu, mesh: MeshHandle) -> Result<Option<crate::far_meshes::SourceMesh>> {
        let Some(ranges) = self.mesh_ranges.get(&mesh) else { return Ok(None) };
        let Some((lods, count, _)) = self.lods(mesh) else { return Ok(None) };
        let stride = size_of::<Vertex>() as u64;
        let (start, vertex_count) = ranges.space.vertices;
        let bytes = gpu.read_buffer(&self.vertices, start * stride, vertex_count * stride)?;
        let vertices: Vec<Vertex> = bytemuck::pod_collect_to_vec(&bytes);
        let first = ranges.space.indices.0 as u32;
        let total: u32 = lods[..count].iter().map(|(_, indices, _)| indices).sum();
        let bytes = gpu.read_buffer(&self.indices, u64::from(first) * 4, u64::from(total) * 4)?;
        let indices: Vec<u32> = bytemuck::pod_collect_to_vec(&bytes);
        let lods = lods[..count]
            .iter()
            .map(|&(at, length, error)| {
                let from = (at - first) as usize;
                (indices[from..from + length as usize].to_vec(), error)
            })
            .collect();
        Ok(Some(crate::far_meshes::SourceMesh { vertices, lods }))
    }

    fn forget_triangles(&self, mesh: MeshHandle) {
        self.triangles.lock().unwrap_or_else(|p| p.into_inner()).remove(&mesh);
    }

    /// Each of a mesh's LODs' first index, index count and error, the most
    /// detailed first, as many as it has, and its bounding radius: for
    /// drawing it directly, as particles, at the LOD they need.
    pub(crate) fn lods(&self, mesh: MeshHandle) -> Option<([(u32, u32, f32); MAX_LODS], usize, f32)> {
        let ranges = self.mesh_ranges.get(&mesh)?;
        let mut lods = [(0, 0, 0.0); MAX_LODS];
        let mut first = ranges.space.indices.0 as u32;
        for (slot, lod) in lods.iter_mut().zip(&ranges.lods[..usize::from(ranges.lod_count)]) {
            *slot = (first, lod.triangles * 3, lod.error);
            first += lod.triangles * 3;
        }
        let count = usize::from(ranges.lod_count);
        // A mesh made before its LODs were kept: its most detailed only.
        if count == 0 {
            lods[0] = (ranges.space.indices.0 as u32, ranges.first_lod, 0.0);
        }
        Some((lods, count.max(1), ranges.sphere.1))
    }

    /// The first index and index count of a mesh's most detailed LOD, for
    /// drawing it directly rather than through culling.
    pub fn first_lod(&self, mesh: MeshHandle) -> Option<(u32, u32)> {
        let ranges = self.mesh_ranges.get(&mesh)?;
        Some((ranges.space.indices.0 as u32, ranges.first_lod))
    }

    /// The most meshlets one draw of the mesh in table slot `mesh` can turn
    /// into: those of its LOD with the most.
    pub fn most_meshlets(&self, mesh: u32) -> u32 {
        self.most_meshlets.get(mesh as usize).copied().unwrap_or(0)
    }

    /// A mesh's bounding sphere in its own space, centre and radius, for
    /// framing it in a preview.
    pub fn mesh_sphere(&self, mesh: MeshHandle) -> Option<(Vec3, f32)> {
        Some(self.mesh_ranges.get(&mesh)?.sphere)
    }

    /// A mesh's LODs, the most detailed first.
    pub fn mesh_lods(&self, mesh: MeshHandle) -> Option<Vec<LodInfo>> {
        let ranges = self.mesh_ranges.get(&mesh)?;
        Some(ranges.lods[..usize::from(ranges.lod_count)].to_vec())
    }

    /// Takes space in every shared buffer and a mesh table slot, all or
    /// nothing. `sizes` counts vertices, indices, meshlets, meshlet vertices
    /// and meshlet triangles.
    fn reserve_mesh(&mut self, gpu: &Gpu, sizes: [u64; 5]) -> Result<(MeshHandle, MeshRanges)> {
        let space = self.reserve_space(gpu, true, sizes)?;
        let Some(slot) = self.mesh_slots.alloc() else {
            self.free_space(space);
            anyhow::bail!("too many meshes");
        };
        let ranges = MeshRanges::new(space);
        self.mesh_ranges.insert(MeshHandle(slot), ranges);
        Ok((MeshHandle(slot), ranges))
    }

    /// Room in each shared buffer for as many as `sizes` says, all or nothing,
    /// with memory to hold it. For a model (`give_back`), worlds of blocks'
    /// lighting gives back its farthest chunks, at once, where there is not
    /// room enough otherwise.
    fn reserve_space(&mut self, gpu: &Gpu, give_back: bool, sizes: [u64; 5]) -> Result<Space> {
        loop {
            match self.try_reserve_space(sizes) {
                Ok(space) => {
                    if let Err(error) = self.fit_space(gpu, &space) {
                        self.free_space(space);
                        return Err(error);
                    }
                    return Ok(space);
                }
                // Lighting holds only vertices and indices.
                Err(index @ 0..2) if give_back && self.give_back_now(gpu, sizes, index) => {}
                Err(index) => {
                    const WHAT: [&str; 5] = ["vertex", "index", "meshlet", "meshlet vertex", "meshlet triangle"];
                    let largest = self.space[index].largest();
                    anyhow::bail!(
                        "out of {what} space: {} {what} wanted, {largest} free in one piece; {}",
                        sizes[index],
                        self.pool_use().describe(),
                        what = WHAT[index],
                    );
                }
            }
        }
    }

    /// Room in each shared buffer for as many as `sizes` says, all or
    /// nothing, or which buffer had none.
    fn try_reserve_space(&mut self, sizes: [u64; 5]) -> Result<Space, usize> {
        let mut ranges = [(0, 0); 5];
        for (index, &count) in sizes.iter().enumerate() {
            let Some(offset) = self.space[index].alloc(count) else {
                for (allocator, &(offset, count)) in self.space.iter_mut().zip(&ranges[..index]) {
                    allocator.free(offset, count);
                }
                return Err(index);
            };
            ranges[index] = (offset, count);
        }
        let [vertices, indices, meshlets, meshlet_vertices, meshlet_triangles] = ranges;
        Ok(Space { vertices, indices, meshlets, meshlet_vertices, meshlet_triangles })
    }

    /// Binds memory to the shared space's buffers as far as `space` reaches,
    /// where they are sparse: in steps of a [`SPACE_STEP`]th of each one's
    /// most, or half what it holds where that is more.
    fn fit_space(&mut self, gpu: &Gpu, space: &Space) -> Result<()> {
        if !self.sparse {
            return Ok(());
        }
        let vertex = size_of::<Vertex>() as u64;
        let ends = |(offset, count): (u64, u64)| offset + count;
        let reach = [
            (&mut self.vertices, "vertices", ends(space.vertices) * vertex),
            (&mut self.lightmap_uvs, "lightmap uvs", ends(space.vertices) * 8),
            (&mut self.indices, "indices", ends(space.indices) * 4),
            (&mut self.meshlets, "meshlets", ends(space.meshlets) * size_of::<GpuMeshlet>() as u64),
            (&mut self.meshlet_vertices, "meshlet vertices", ends(space.meshlet_vertices) * 4),
            (&mut self.meshlet_triangles, "meshlet triangles", ends(space.meshlet_triangles) * 4),
        ];
        for (buffer, name, end) in reach {
            if end <= buffer.bound() {
                continue;
            }
            let step = (buffer.size / SPACE_STEP).max(buffer.bound() / 2);
            gpu.bind_sparse(buffer, name, end.max(buffer.bound() + step))?;
        }
        Ok(())
    }

    /// The bytes of memory the shared space's buffers hold.
    pub fn mesh_memory(&self) -> u64 {
        [
            &self.vertices,
            &self.lightmap_uvs,
            &self.indices,
            &self.meshlets,
            &self.meshlet_vertices,
            &self.meshlet_triangles,
        ]
        .iter()
        .map(|buffer| buffer.held())
        .sum()
    }

    fn free_space(&mut self, space: Space) {
        for (allocator, (offset, count)) in self.space.iter_mut().zip(space.ranges()) {
            allocator.free(offset, count);
        }
    }

    /// Uploads a cooked model's meshes and textures with one submission. A
    /// compressed payload is decompressed by the GPU when `decompress` is
    /// given, and otherwise on this thread.
    pub fn add_cooked(
        &mut self,
        gpu: &Gpu,
        bindless: &mut Bindless,
        model: &CookedModel,
        decompress: Option<&nv::memory_decompression::Device>,
    ) -> Result<(Vec<MeshHandle>, Vec<TextureId>)> {
        let mut meshes = Vec::with_capacity(model.meshes.len());
        for mesh in &model.meshes {
            let index_count = mesh.lods.iter().map(|&(_, count, _)| u64::from(count)).sum();
            let sizes =
                [mesh.vertices.1, mesh.meshlets.1, mesh.meshlet_vertices.1, mesh.meshlet_triangles.1].map(u64::from);
            match self.reserve_mesh(gpu, [sizes[0], index_count, sizes[1], sizes[2], sizes[3]]) {
                Ok(reserved) => meshes.push(reserved),
                Err(error) => {
                    meshes.into_iter().for_each(|(handle, _)| self.release_mesh(handle));
                    return Err(error);
                }
            }
        }
        let mut images = Vec::with_capacity(model.textures.len());
        for texture in &model.textures {
            let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
            let format = texture.format.vulkan(texture.srgb);
            let desc = ImageDesc {
                mip_levels: texture.mips.len() as u32,
                ..ImageDesc::new(texture.width, texture.height, format, usage)
            };
            images.push(gpu.create_image(&texture.name, desc)?);
        }

        let tiled = match (&model.payload, decompress) {
            (Payload::Tiled { size, tiles, data }, Some(device)) => Some((*size, tiles.as_slice(), data, device)),
            _ => None,
        };
        let unpacked = if tiled.is_some() { None } else { Some(model.payload.unpack()?) };
        let source: &[u8] = match (&tiled, &unpacked) {
            (Some((_, _, data, _)), _) => data,
            (None, Some(bytes)) => bytes,
            (None, None) => unreachable!("one or the other is set"),
        };
        let entries: Vec<GpuMesh> = model
            .meshes
            .iter()
            .zip(&meshes)
            .map(|(mesh, (_, ranges))| {
                mesh_entry(ranges.space, mesh.lods.iter().copied(), (mesh.center, mesh.radius), 0.0)
            })
            .collect();
        for (mesh, (handle, _)) in model.meshes.iter().zip(&meshes) {
            let reach = Vec3::splat(mesh.radius);
            self.most_meshlets[handle.0 as usize] = mesh.lods.iter().map(|&(_, _, count)| count).max().unwrap_or(0);
            self.mesh_bounds.insert(*handle, (mesh.center - reach, mesh.center + reach));
            self.bounds_changes += 1;
            if let (Some(ranges), Some(&(_, count, _))) = (self.mesh_ranges.get_mut(handle), mesh.lods.first()) {
                (ranges.first_lod, ranges.sphere) = (count, (mesh.center, mesh.radius));
                ranges.keep_lods(mesh.lods.iter().map(|&(error, count, _)| LodInfo { triangles: count / 3, error }));
            }
        }
        let table = source.len().next_multiple_of(16) as u64;
        let staging_size = table + (entries.len() * size_of::<GpuMesh>()) as u64;
        let staging = gpu.create_buffer(
            "model staging",
            staging_size,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
        )?;
        staging.write(0, source);
        staging.write(table, &entries);
        let scratch = match &tiled {
            Some((size, ..)) => {
                let usage = vk::BufferUsageFlags::TRANSFER_SRC;
                Some(gpu.create_buffer("decompressed model", *size, usage, MemoryLocation::GpuOnly)?)
            }
            None => None,
        };

        // What goes where, worked out here so the commands can be recorded later, with a frame's own.
        let tiles = tiled.map(|(size, tiles, _, _)| decompressed_regions(&staging, scratch.as_ref(), size, tiles));
        let from = scratch.as_ref().map_or(staging.handle, |scratch| scratch.handle);
        let mut copies: Vec<(vk::Buffer, vk::Buffer, vk::BufferCopy)> = Vec::new();
        for ((mesh, (handle, ranges)), entry) in model.meshes.iter().zip(&meshes).zip(0u64..) {
            let (space, vertex, meshlet) = (ranges.space, size_of::<Vertex>() as u64, size_of::<GpuMeshlet>() as u64);
            let runs = [
                (from, self.vertices.handle, mesh.vertices.0, space.vertices.0 * vertex, space.vertices.1 * vertex),
                (from, self.indices.handle, mesh.indices, space.indices.0 * 4, space.indices.1 * 4),
                (from, self.meshlets.handle, mesh.meshlets.0, space.meshlets.0 * meshlet, space.meshlets.1 * meshlet),
                (
                    from,
                    self.meshlet_vertices.handle,
                    mesh.meshlet_vertices.0,
                    space.meshlet_vertices.0 * 4,
                    space.meshlet_vertices.1 * 4,
                ),
                (
                    from,
                    self.meshlet_triangles.handle,
                    mesh.meshlet_triangles.0,
                    space.meshlet_triangles.0 * 4,
                    space.meshlet_triangles.1 * 4,
                ),
                (
                    from,
                    self.lightmap_uvs.handle,
                    mesh.lightmap_uvs.0,
                    space.vertices.0 * 8,
                    u64::from(mesh.lightmap_uvs.1) * 8,
                ),
            ];
            let table_entry = table + entry * size_of::<GpuMesh>() as u64;
            let slot = u64::from(handle.0) * size_of::<GpuMesh>() as u64;
            let table_copy = (staging.handle, self.meshes.handle, table_entry, slot, size_of::<GpuMesh>() as u64);
            let runs = runs.into_iter().chain([table_copy]).filter(|run| run.4 > 0);
            copies.extend(runs.map(|(src, dst, src_offset, dst_offset, size)| {
                (src, dst, vk::BufferCopy { src_offset, dst_offset, size })
            }));
        }
        let pictures: Vec<(vk::Image, Vec<vk::BufferImageCopy>)> =
            model.textures.iter().zip(&images).map(|(texture, image)| (image.handle, mip_regions(texture))).collect();
        let buffers = std::iter::once(staging).chain(scratch).collect();
        gpu.record(buffers, move |gpu, cmd| {
            if let (Some(regions), Some(device)) = (&tiles, gpu.decompression.as_ref()) {
                decompress_tiles(gpu, cmd, device, regions);
            }
            for (src, dst, region) in &copies {
                unsafe { gpu.device.cmd_copy_buffer(cmd, *src, *dst, std::slice::from_ref(region)) };
            }
            for (image, regions) in &pictures {
                copy_mips(gpu, cmd, from, *image, regions);
            }
            // Everything later frames read was written by transfers here.
            let barrier = vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_READ);
            unsafe {
                gpu.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&[barrier]))
            };
        })?;
        for (mesh, (handle, _)) in model.meshes.iter().zip(&meshes) {
            if mesh.lightmap_uvs.1 > 0 {
                self.lightmapped.insert(*handle, mesh.lightmap_areas);
            } else {
                self.lightmapped.remove(handle);
            }
        }
        {
            voxear_core::profile_scope!("Bottom Levels");
            for (handle, _) in &meshes {
                self.build_bottom_level(gpu, *handle)?;
            }
        }
        // Skinned meshes' bones, blend shapes and the meshes' hierarchies are read out of the model's data, unpacked
        // once for all, as the GPU may have decompressed it itself.
        let skinned = model.meshes.iter().any(|mesh| mesh.skin.1 > 0);
        let shaped = model.meshes.iter().any(|mesh| mesh.shapes.1 > 0);
        let bytes = match &unpacked {
            Some(bytes) => Some(std::borrow::Cow::Borrowed(bytes.as_ref())),
            None if skinned || shaped || self.hierarchies.is_some() => {
                voxear_core::profile_scope!("Unpack Again");
                Some(std::borrow::Cow::Owned(model.payload.unpack()?.into_owned()))
            }
            None => None,
        };
        if let Some(bytes) = bytes.as_deref().filter(|_| skinned) {
            voxear_core::profile_scope!("Skins");
            for (mesh, (handle, _)) in model.meshes.iter().zip(&meshes) {
                let (offset, count) = (mesh.skin.0 as usize, mesh.skin.1 as usize);
                let slice = bytes.get(offset..offset + count * size_of::<SkinVertex>()).context("a mesh's skin")?;
                self.keep_skin(gpu, *handle, bytemuck::cast_slice(slice))?;
            }
        }
        // And their blend shapes.
        if let Some(bytes) = bytes.as_deref().filter(|_| shaped) {
            voxear_core::profile_scope!("Blend Shapes");
            for (mesh, (handle, _)) in model.meshes.iter().zip(&meshes) {
                let (offset, count) = (mesh.shapes.0 as usize, mesh.shapes.1 as usize);
                let slice = bytes.get(offset..offset + count * 4).context("a mesh's blend shapes")?;
                let block: Vec<u32> =
                    slice.chunks_exact(4).map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect();
                self.keep_shapes(gpu, *handle, &block, mesh.shape_names.clone())?;
            }
        }
        if let (Some(hierarchies), Some(bytes)) = (self.hierarchies.as_mut(), bytes.as_deref()) {
            voxear_core::profile_scope!("Hierarchies");
            for (mesh, (handle, _)) in model.meshes.iter().zip(&meshes) {
                let (points, indices) = crate::cooked::finest_triangles(bytes, mesh)?;
                hierarchies.add(gpu, handle.0, &points, &indices)?;
            }
        }
        if tiled.is_some() {
            self.decompressed_on_gpu += model.payload.size();
        }
        let how = if tiled.is_some() { "decompressed on the GPU" } else { "uncompressed" };
        tracing::debug!("uploaded {} in one submission: {} bytes, {how}", model.path(), model.payload.size());

        let textures = images
            .into_iter()
            .map(|image| {
                let id = bindless.add_texture(gpu, image.view);
                self.textures.insert(id, image);
                id
            })
            .collect();
        Ok((meshes.into_iter().map(|(handle, _)| handle).collect(), textures))
    }

    /// Gives back what [`reserve_mesh`](Self::reserve_mesh) took, for a mesh
    /// no frame has drawn yet.
    fn release_mesh(&mut self, handle: MeshHandle) {
        self.plant_voxels.forget(handle);
        self.lightmapped.remove(&handle);
        self.mesh_bounds.remove(&handle);
        self.bounds_changes += 1;
        self.forget_triangles(handle);
        if let Some(ranges) = self.mesh_ranges.remove(&handle) {
            self.free_space(ranges.space);
            self.mesh_slots.free(handle.0);
        }
    }

    /// Built-in meshes, created once on first use.
    pub fn primitive(&mut self, gpu: &Gpu, primitive: Primitive) -> Result<MeshHandle> {
        if let Some(&handle) = self.primitives.get(&primitive) {
            return Ok(handle);
        }
        // With lightmap UVs, as an imported model has, so a level of primitives can be baked.
        let mut data = MeshData::primitive(primitive);
        crate::lightmap_uvs::generate(&mut data);
        let handle = self.add_mesh(gpu, &data)?;
        self.primitives.insert(primitive, handle);
        Ok(handle)
    }

    /// Uploads a texture with a full mip chain.
    pub fn add_texture(&mut self, gpu: &Gpu, bindless: &mut Bindless, source: &TextureSource) -> Result<TextureId> {
        let TextureSource { name, width, height, rgba, srgb } = *source;
        ensure!(rgba.len() == (width * height * 4) as usize, "{name}: pixel data does not match {width}×{height}");
        let format = if srgb { vk::Format::R8G8B8A8_SRGB } else { vk::Format::R8G8B8A8_UNORM };
        let usage =
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
        let image = gpu.create_image(name, ImageDesc::new(width, height, format, usage).with_mips())?;
        gpu.upload_image(&image, rgba)?;
        let id = bindless.add_texture(gpu, image.view);
        self.textures.insert(id, image);
        Ok(id)
    }

    /// Uploads an HDR picture's half floats (eight bytes a pixel), with mips
    /// the GPU makes, in linear light.
    pub fn add_hdr_texture(
        &mut self,
        gpu: &Gpu,
        bindless: &mut Bindless,
        name: &str,
        (width, height): (u32, u32),
        halves: &[u8],
    ) -> Result<TextureId> {
        ensure!(halves.len() == (width * height * 8) as usize, "{name}: pixel data does not match {width}×{height}");
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
        let format = vk::Format::R16G16B16A16_SFLOAT;
        let image = gpu.create_image(name, ImageDesc::new(width, height, format, usage).with_mips())?;
        gpu.upload_image(&image, halves)?;
        let id = bindless.add_texture(gpu, image.view);
        self.textures.insert(id, image);
        Ok(id)
    }

    /// Uploads a texture whose mips were made ahead of time, such as a
    /// block-compressed one from a cooked model. `mips` holds level 0 first.
    pub fn add_texture_mips(
        &mut self,
        gpu: &Gpu,
        bindless: &mut Bindless,
        name: &str,
        (width, height): (u32, u32),
        format: vk::Format,
        mips: &[Vec<u8>],
    ) -> Result<TextureId> {
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let desc = ImageDesc { mip_levels: mips.len() as u32, ..ImageDesc::new(width, height, format, usage) };
        let image = gpu.create_image(name, desc)?;
        gpu.upload_mips(&image, mips)?;
        let id = bindless.add_texture(gpu, image.view);
        self.textures.insert(id, image);
        Ok(id)
    }

    /// Keeps an image a texture was made of, to free with the rest.
    pub(crate) fn keep_texture(&mut self, id: TextureId, image: Image) {
        self.textures.insert(id, image);
    }

    /// Whether a material is drawn as leaves are.
    pub fn is_foliage(&self, material: MaterialHandle) -> bool {
        self.foliage_materials.contains(&material)
    }

    /// Whether a material moves the vertices it is drawn on, in the wind or
    /// by a custom shader's vertex function.
    pub fn moves_vertices(&self, material: MaterialHandle) -> bool {
        self.moving_materials.contains(&material)
    }

    /// Whether a material is two-sided, drawn from both sides.
    pub fn is_two_sided(&self, material: MaterialHandle) -> bool {
        self.two_sided_materials.contains(&material)
    }

    /// Whether a material has a tint mask.
    pub fn tint_masked(&self, material: MaterialHandle) -> bool {
        self.tint_masked.contains(&material)
    }

    /// How many times a material has been written again so far: one added
    /// is drawn with nothing yet, so it changes nothing drawn.
    pub fn material_writes(&self) -> u64 {
        self.material_writes
    }

    pub fn add_material(&mut self, gpu: &Gpu, desc: &MaterialDesc) -> Result<MaterialHandle> {
        let slot = self.material_slots.alloc().context("too many materials")?;
        let handle = MaterialHandle(slot);
        self.write_material(gpu, handle, desc)?;
        Ok(handle)
    }

    /// Writes a material's values over what its slot held, so what it is
    /// drawn on changes from the next frame.
    pub fn set_material(&mut self, gpu: &Gpu, handle: MaterialHandle, desc: &MaterialDesc) -> Result<()> {
        self.material_writes += 1;
        self.write_material(gpu, handle, desc)
    }

    fn write_material(&mut self, gpu: &Gpu, handle: MaterialHandle, desc: &MaterialDesc) -> Result<()> {
        let slot = handle.0;
        if desc.foliage {
            self.foliage_materials.insert(handle);
        } else {
            self.foliage_materials.remove(&handle);
        }
        if desc.wind_bend > 0.0 || desc.wind_flutter > 0.0 || desc.shader != STANDARD_SHADER {
            self.moving_materials.insert(handle);
        } else {
            self.moving_materials.remove(&handle);
        }
        if desc.two_sided {
            self.two_sided_materials.insert(handle);
        } else {
            self.two_sided_materials.remove(&handle);
        }
        if desc.tint_mask.is_some() {
            self.tint_masked.insert(handle);
        } else {
            self.tint_masked.remove(&handle);
        }
        let texture = |t: Option<TextureId>| t.unwrap_or(self.white).0;
        // Diced only as the standard shader, opaque, one-sided and not glass, foliage or an impostor, draws it.
        let displaced = desc.height_texture.is_some()
            && desc.displacement != 0.0
            && desc.shader == STANDARD_SHADER
            && !(desc.glass || desc.foliage || desc.impostor || desc.two_sided || desc.alpha_cutoff.is_some());
        let material = GpuMaterial {
            base_color: desc.base_color,
            emissive: desc.emissive,
            metallic: desc.metallic,
            roughness: desc.roughness,
            base_color_texture: texture(desc.base_color_texture),
            metallic_roughness_texture: texture(desc.metallic_roughness_texture),
            normal_texture: texture(desc.normal_texture),
            emissive_texture: texture(desc.emissive_texture),
            flags: if desc.normal_texture.is_some() { MATERIAL_NORMAL_MAP } else { 0 }
                | if desc.foliage { MATERIAL_FOLIAGE } else { 0 }
                | if desc.glass { MATERIAL_GLASS } else { 0 }
                | if desc.pixels { crate::gpu::MATERIAL_PIXELS } else { 0 }
                | if desc.connected { crate::gpu::MATERIAL_CONNECTED } else { 0 }
                | desc.leaves.flags()
                | if desc.impostor { crate::gpu::MATERIAL_IMPOSTOR } else { 0 }
                | if displaced { crate::gpu::MATERIAL_DISPLACED } else { 0 }
                | if desc.two_sided { crate::gpu::MATERIAL_TWO_SIDED } else { 0 }
                | if desc.glow_groups { crate::gpu::MATERIAL_GLOW_GROUPS } else { 0 }
                | (desc.glow as u32) << crate::gpu::MATERIAL_GLOW_SHIFT,
            normal_scale: desc.normal_scale,
            alpha_cutoff: desc.alpha_cutoff.unwrap_or(0.0),
            ior: desc.ior.max(1.0),
            wind_bend: desc.wind_bend.max(0.0),
            wind_flutter: desc.wind_flutter.max(0.0),
            glow_speed: desc.glow_speed.max(0.0),
            shader: desc.shader,
            // Displaced, it moves as far as half its displacement either way, which culling allows for.
            max_offset: desc.max_offset.max(0.0) + if displaced { desc.displacement.abs() * 0.5 } else { 0.0 },
            height_texture: texture(desc.height_texture),
            displacement: if displaced { desc.displacement } else { 0.0 },
            detail: desc.detail.clamp(1.0, 64.0),
            ground_blend: desc.ground_blend.clamp(0.0, 10.0),
            acoustic: desc.acoustic,
            tint_mask: desc.tint_mask.map_or(0, |mask| mask.0 + 1),
        };
        self.glass.retain(|&glass| glass != handle);
        if desc.glass {
            self.glass.push(handle);
        }
        if desc.acoustic == 0 {
            self.acoustics.remove(&handle);
        } else {
            self.acoustics.insert(handle, desc.acoustic);
        }
        self.cut_out.retain(|&cut_out| cut_out != handle);
        if material.alpha_cutoff > 0.0 {
            self.cut_out.push(handle);
        }
        let offset = u64::from(slot) * size_of::<GpuMaterial>() as u64;
        gpu.upload_buffer(&self.materials, offset, bytemuck::bytes_of(&material))?;
        let offset = u64::from(slot) * size_of::<[[f32; 4]; MATERIAL_PROPERTIES]>() as u64;
        gpu.upload_buffer(&self.material_properties, offset, bytemuck::bytes_of(&desc.properties))?;
        Ok(())
    }

    /// Whether a material is glass, drawn after the opaque scene.
    pub fn is_glass(&self, material: MaterialHandle) -> bool {
        self.glass.contains(&material)
    }

    /// Whether a material is cut out: drawn only where its picture's alpha
    /// reaches its cutoff.
    pub fn is_cut_out(&self, material: MaterialHandle) -> bool {
        self.cut_out.contains(&material)
    }

    /// The acoustic preset a material gives, plus one; 0 where it gives none.
    pub fn acoustic(&self, material: MaterialHandle) -> u32 {
        self.acoustics.get(&material).copied().unwrap_or(0)
    }

    /// Keeps a mesh's skin, one for each of its vertices, in place of any it
    /// had; none for a rigid mesh.
    fn keep_skin(&mut self, gpu: &Gpu, mesh: MeshHandle, skin: &[SkinVertex]) -> Result<()> {
        if let Some((offset, count)) = self.skin_ranges.remove(&mesh) {
            self.skin_space.free(offset, count);
        }
        self.rigid_skins.remove(&mesh);
        if skin.is_empty() {
            return Ok(());
        }
        if skin.iter().all(SkinVertex::is_rigid) {
            self.rigid_skins.insert(mesh);
        }
        let count = skin.len() as u64;
        let offset = match self.skin_space.alloc(count) {
            Some(offset) => offset,
            None => {
                self.grow_skins(gpu, count)?;
                self.skin_space.alloc(count).context("out of skin space")?
            }
        };
        // Kept here too, so a larger pool can be given all of it.
        let end = (offset + count) as usize;
        if self.skins_kept.len() < end {
            self.skins_kept.resize(end, SkinVertex::default());
        }
        self.skins_kept[offset as usize..end].copy_from_slice(skin);
        gpu.upload_buffer(&self.skins, offset * size_of::<SkinVertex>() as u64, bytemuck::cast_slice(skin))?;
        self.skin_ranges.insert(mesh, (offset, count));
        Ok(())
    }

    /// Keeps a mesh's blend shapes' block, in place of any it had; none for a
    /// mesh without shapes.
    fn keep_shapes(&mut self, gpu: &Gpu, mesh: MeshHandle, block: &[u32], names: Vec<String>) -> Result<()> {
        if let Some((offset, count, _)) = self.shape_blocks.remove(&mesh) {
            self.shape_space.free(offset, count);
        }
        if block.is_empty() || names.is_empty() {
            return Ok(());
        }
        let count = block.len() as u64;
        let offset = match self.shape_space.alloc(count) {
            Some(offset) => offset,
            None => {
                self.grow_shapes(gpu, count)?;
                self.shape_space.alloc(count).context("out of blend shape space")?
            }
        };
        let end = (offset + count) as usize;
        if self.shapes_kept.len() < end {
            self.shapes_kept.resize(end, 0);
        }
        self.shapes_kept[offset as usize..end].copy_from_slice(block);
        gpu.upload_buffer(&self.shapes, offset * 4, bytemuck::cast_slice(block))?;
        self.shape_blocks.insert(mesh, (offset, count, names.into()));
        Ok(())
    }

    /// Gives the blend shapes' pool room for `count` more words in one run,
    /// as `grow_skins` gives the skins'.
    fn grow_shapes(&mut self, gpu: &Gpu, count: u64) -> Result<()> {
        let before = self.shape_space.capacity();
        let mut capacity = before;
        while capacity < MOST_SHAPE_WORDS {
            capacity = (capacity * 2).min(MOST_SHAPE_WORDS);
            let mut trial = self.shape_space.clone();
            trial.grow(capacity);
            if trial.largest() >= count {
                break;
            }
        }
        anyhow::ensure!(capacity > before, "out of blend shape space: {count} more words than {before} were asked for");
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let shapes = gpu.create_buffer("blend shapes", capacity * 4, storage, MemoryLocation::GpuOnly)?;
        gpu.upload_buffer(&shapes, 0, bytemuck::cast_slice(&self.shapes_kept))?;
        let old = std::mem::replace(&mut self.shapes, shapes);
        self.retire(self.frame, Retiring::Buffer(old));
        self.shape_space.grow(capacity);
        Ok(())
    }

    /// Where a mesh's blend shapes' block starts in `shapes`, and its
    /// shapes' names; `None` for a mesh without shapes.
    pub(crate) fn shapes_of(&self, mesh: MeshHandle) -> Option<(u32, &Arc<[String]>)> {
        self.shape_blocks.get(&mesh).map(|(offset, _, names)| (*offset as u32, names))
    }

    /// Gives the skinned vertices' pool room for `count` more in one run: a
    /// buffer twice as large, or more, given every skin there is, the old
    /// one kept until no frame in flight reads it. Skinning reads the pool
    /// by its address each frame, so nothing else needs telling.
    fn grow_skins(&mut self, gpu: &Gpu, count: u64) -> Result<()> {
        let before = self.skin_space.capacity();
        let mut capacity = before;
        while capacity < MOST_SKIN_VERTICES {
            capacity = (capacity * 2).min(MOST_SKIN_VERTICES);
            let mut trial = self.skin_space.clone();
            trial.grow(capacity);
            if trial.largest() >= count {
                break;
            }
        }
        anyhow::ensure!(
            capacity > before,
            "out of skin space: {before} skinned vertices are the most there can be, and {count} more were asked for"
        );
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let bytes = capacity * size_of::<SkinVertex>() as u64;
        let skins = gpu.create_buffer("skins", bytes, storage, MemoryLocation::GpuOnly)?;
        gpu.upload_buffer(&skins, 0, bytemuck::cast_slice(&self.skins_kept))?;
        let old = std::mem::replace(&mut self.skins, skins);
        self.retire(self.frame, Retiring::Buffer(old));
        self.skin_space.grow(capacity);
        tracing::info!("the skinned vertices' pool grew from {before} to {capacity}");
        Ok(())
    }

    /// How many skinned vertices the pool holds now, and how many are used.
    pub fn skin_space(&self) -> (u64, u64) {
        (self.skin_space.capacity(), self.skin_space.used())
    }

    /// Whether a skinned mesh's every vertex is bound whole to one bone.
    pub(crate) fn is_rigid_skin(&self, mesh: MeshHandle) -> bool {
        self.rigid_skins.contains(&mesh)
    }

    /// Where a skinned mesh's skin starts in `skins` and how many vertices
    /// it has; `None` for a rigid mesh.
    pub(crate) fn skin_of(&self, mesh: MeshHandle) -> Option<(u32, u32)> {
        self.skin_ranges.get(&mesh).map(|&(offset, count)| (offset as u32, count as u32))
    }

    /// Where a mesh's vertices start in `vertices`.
    pub(crate) fn vertices_of(&self, mesh: MeshHandle) -> Option<u32> {
        self.mesh_ranges.get(&mesh).map(|ranges| ranges.space.vertices.0 as u32)
    }

    /// Frees a mesh once frames in flight are done with it. Built-in meshes
    /// stay.
    pub fn free_mesh(&mut self, mesh: MeshHandle, frame: u64) {
        let builtin = self.primitives.values().any(|&p| p == mesh);
        // Lighting given back for a model is freed already.
        if !builtin && self.mesh_ranges.contains_key(&mesh) && !self.retiring_meshes.contains(&mesh) {
            self.forget_lighting(mesh);
            self.retire(frame, Retiring::Mesh(mesh));
        }
    }

    /// Frees a material once frames in flight are done with it. The default
    /// material stays.
    pub fn free_material(&mut self, material: MaterialHandle, frame: u64) {
        if material != self.default_material {
            self.retire(frame, Retiring::Material(material));
        }
    }

    pub fn free_texture(&mut self, texture: TextureId, frame: u64) {
        if texture != self.white && self.textures.contains_key(&texture) {
            self.retire(frame, Retiring::Texture(texture));
        }
    }

    fn retire(&mut self, frame: u64, what: Retiring) {
        let room = self.retiring_room(&what);
        self.freeing_room = [0, 1].map(|pool| self.freeing_room[pool] + room[pool]);
        if let Retiring::Mesh(mesh) = what {
            self.retiring_meshes.insert(mesh);
        }
        self.retiring.push((frame + FRAMES_IN_FLIGHT as u64, what));
    }

    /// The vertices and indices what is retiring holds.
    fn retiring_room(&self, what: &Retiring) -> [u64; 2] {
        let space = match what {
            Retiring::Mesh(mesh) => self.mesh_ranges.get(mesh).map(|ranges| ranges.space),
            Retiring::Space(space) => Some(*space),
            _ => None,
        };
        space.map_or([0; 2], |space| [space.vertices.1, space.indices.1])
    }

    /// Retires the bottom levels replaced since the last frame, as of `frame`.
    fn retire_levels(&mut self, frame: u64) {
        for level in std::mem::take(&mut self.retired_levels) {
            self.retire(frame, Retiring::BottomLevel(level));
        }
    }

    /// Gives back everything whose frames in flight have finished. Call at
    /// the start of a frame, once its slot's fence has been waited on.
    /// Whether the six-way flipbooks are still being baked.
    pub fn flipbooks_baking(&self) -> bool {
        self.flipbook_bake.is_some()
    }

    /// Uploads the six-way flipbooks once their bake is done, or with
    /// `wait`, once it is, waiting for it.
    pub fn take_flipbooks(&mut self, gpu: &Gpu, bindless: &mut Bindless, wait: bool) -> Result<()> {
        if !self.flipbook_bake.as_ref().is_some_and(|bake| wait || bake.is_finished()) {
            return Ok(());
        }
        if let Some(bake) = self.flipbook_bake.take() {
            let _ = bake.join();
        }
        for (slot, texture) in crate::effects::BuiltinTexture::FLIPBOOKS.into_iter().enumerate() {
            let Some(book) = texture.flipbook() else { continue };
            let name = texture.name().to_lowercase();
            let picture = book.picture();
            let layers = [(format!("particle {name}"), &picture), (format!("particle {name} lit a"), &book.maps[0]), (format!("particle {name} lit b"), &book.maps[1])];
            let mut made = [TextureId(0); 4];
            for (into, (name, rgba)) in made.iter_mut().zip(layers) {
                // Light from each side is kept as colours are, in sRGB (see `six_way`).
                let source = TextureSource { name: &name, width: book.width, height: book.height, rgba, srgb: true };
                *into = self.add_texture(gpu, bindless, &source)?;
            }
            // Its motion vectors, in linear values.
            let (rgba, width, height) = book.motion();
            let name = format!("particle {name} motion");
            let source = TextureSource { name: &name, width: *width, height: *height, rgba, srgb: false };
            made[3] = self.add_texture(gpu, bindless, &source)?;
            self.particle_flipbooks[slot] = Some(made);
        }
        Ok(())
    }

    pub fn collect(&mut self, gpu: &Gpu, bindless: &mut Bindless, frame: u64) {
        if let Err(error) = self.take_flipbooks(gpu, bindless, false) {
            tracing::warn!("the built-in particle flipbooks could not be uploaded: {error:#}");
        }
        self.frame = frame;
        self.retire_levels(frame);
        let (ready, waiting): (Vec<_>, Vec<_>) = self.retiring.drain(..).partition(|(at, _)| *at <= frame);
        self.retiring = waiting;
        for (_, what) in ready {
            self.reclaim(gpu, bindless, what);
        }
        self.keep_room_for_models(frame);
    }

    fn reclaim(&mut self, gpu: &Gpu, bindless: &mut Bindless, what: Retiring) {
        let room = self.retiring_room(&what);
        self.freeing_room = [0, 1].map(|pool| self.freeing_room[pool].saturating_sub(room[pool]));
        match what {
            Retiring::BottomLevel(level) => gpu.destroy_acceleration_structure(level),
            Retiring::Mesh(mesh) => {
                self.mesh_bounds.remove(&mesh);
                self.bounds_changes += 1;
                self.forget_triangles(mesh);
                if let Some(hierarchies) = &mut self.hierarchies {
                    hierarchies.remove(mesh.0);
                }
                if let Some(level) = self.bottom_levels.remove(&mesh) {
                    self.bottom_level_changes += 1;
                    gpu.destroy_acceleration_structure(level);
                }
                self.lightmapped.remove(&mesh);
                self.rigid_skins.remove(&mesh);
                if let Some((offset, count)) = self.skin_ranges.remove(&mesh) {
                    self.skin_space.free(offset, count);
                }
                if let Some((offset, count, _)) = self.shape_blocks.remove(&mesh) {
                    self.shape_space.free(offset, count);
                }
                if let Some(ranges) = self.mesh_ranges.remove(&mesh) {
                    self.free_space(ranges.space);
                    self.mesh_slots.free(mesh.0);
                }
                self.retiring_meshes.remove(&mesh);
            }
            Retiring::Space(space) => self.free_space(space),
            Retiring::Buffer(buffer) => gpu.destroy_buffer(buffer),
            Retiring::Material(material) => {
                self.glass.retain(|&glass| glass != material);
                self.two_sided_materials.remove(&material);
                self.tint_masked.remove(&material);
                self.material_slots.free(material.0);
            }
            Retiring::Texture(texture) => {
                if let Some(image) = self.textures.remove(&texture) {
                    bindless.remove_texture(texture);
                    gpu.destroy_image(image);
                }
            }
        }
    }

    pub fn usage(&self) -> AssetUsage {
        AssetUsage {
            meshes: self.mesh_slots.used(),
            materials: self.material_slots.used(),
            textures: self.textures.len() as u32,
            vertices: self.space[0].used(),
            indices: self.space[1].used(),
            retiring: self.retiring.len() as u32,
            decompressed_on_gpu: self.decompressed_on_gpu,
            pool: self.pool_use(),
        }
    }

    pub fn destroy(mut self, gpu: &Gpu, bindless: &mut Bindless) {
        self.plant_voxels.destroy(gpu);
        let mut buffers = Vec::new();
        let retired = self.retiring.into_iter().filter_map(|(_, what)| match what {
            Retiring::BottomLevel(level) => Some(level),
            Retiring::Buffer(buffer) => {
                buffers.push(buffer);
                None
            }
            _ => None,
        });
        for level in self.bottom_levels.into_values().chain(self.retired_levels).chain(retired) {
            gpu.destroy_acceleration_structure(level);
        }
        if let Some(hierarchies) = self.hierarchies {
            hierarchies.destroy(gpu);
        }
        for (id, image) in self.textures {
            bindless.remove_texture(id);
            gpu.destroy_image(image);
        }
        let meshlets = [self.meshlets, self.meshlet_vertices, self.meshlet_triangles];
        let materials = [self.materials, self.material_properties, self.shader_globals];
        let shared = [self.vertices, self.indices, self.meshes, self.skins, self.lightmap_uvs];
        for buffer in shared.into_iter().chain(materials).chain(meshlets).chain(buffers) {
            gpu.destroy_buffer(buffer);
        }
    }
}

/// Of lighting meshes, each with the vertices and indices it holds and how
/// far it is from the camera, those to give back for `needed` more, the
/// farthest first: a nearer one only once every farther one is given.
fn farthest(mut lit: Vec<(MeshHandle, [u64; 2], f32)>, needed: [u64; 2]) -> Vec<MeshHandle> {
    lit.sort_unstable_by(|a, b| b.2.total_cmp(&a.2));
    let mut freed = [0; 2];
    lit.into_iter()
        .take_while(|(_, room, _)| {
            let more = freed[0] < needed[0] || freed[1] < needed[1];
            freed = [freed[0] + room[0], freed[1] + room[1]];
            more
        })
        .map(|(mesh, ..)| mesh)
        .collect()
}

/// How much of each shared buffer a mesh takes, as [`Assets::reserve_space`] counts.
fn sizes(mesh: &MeshData, lods: &[Lod], meshlets: &MeshMeshlets) -> [u64; 5] {
    let index_count = lods.iter().map(|lod| lod.indices.len()).sum::<usize>();
    [mesh.vertices.len(), index_count, meshlets.meshlets.len(), meshlets.vertices.len(), meshlets.triangles.len()]
        .map(|count| count as u64)
}

/// How far, in mesh space, a mesh's UVs run over a whole picture: the
/// middling of its triangles', each the square root of its area over its
/// UVs' area. 0 for a mesh without UVs.
fn uv_span(vertices: &[Vertex], indices: &[u32]) -> f32 {
    let mut spans: Vec<f32> = indices
        .chunks_exact(3)
        .filter_map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| vertices.get(i as usize).copied().unwrap_or_default());
            let (pa, pb, pc) = (Vec3::from(a.position), Vec3::from(b.position), Vec3::from(c.position));
            let area = (pb - pa).cross(pc - pa).length();
            let (ub, uc) = ([b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]], [c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]]);
            let uv_area = (ub[0] * uc[1] - ub[1] * uc[0]).abs();
            (uv_area > 1e-12 && area > 0.0).then(|| (area / uv_area).sqrt())
        })
        .collect();
    if spans.is_empty() {
        return 0.0;
    }
    let middle = spans.len() / 2;
    *spans.select_nth_unstable_by(middle, f32::total_cmp).1
}

/// A mesh's table entry, once its space is known, from its LODs' errors,
/// index counts and meshlet counts, finest first, and its bounding sphere.
fn mesh_entry(
    space: Space,
    lods: impl Iterator<Item = (f32, u32, u32)>,
    (center, radius): (Vec3, f32),
    uv_span: f32,
) -> GpuMesh {
    let mut entry = GpuMesh {
        vertex_offset: space.vertices.0 as u32,
        meshlet_vertex_offset: space.meshlet_vertices.0 as u32,
        meshlet_triangle_offset: space.meshlet_triangles.0 as u32,
        center: center.into(),
        radius,
        ..Default::default()
    };
    let (mut index_offset, mut meshlet_offset) = (space.indices.0 as u32, space.meshlets.0 as u32);
    for (slot, (error, index_count, meshlet_count)) in entry.lods.iter_mut().zip(lods) {
        *slot = GpuMeshLod { index_offset, index_count, error, meshlet_offset, meshlet_count, uv_span };
        index_offset += index_count;
        meshlet_offset += meshlet_count;
        entry.lod_count += 1;
    }
    entry
}

/// Where each tile of a payload in `staging` unpacks to in `scratch`.
fn decompressed_regions(
    staging: &Buffer,
    scratch: Option<&Buffer>,
    size: u64,
    tiles: &[(u32, u32)],
) -> Vec<vk::DecompressMemoryRegionNV> {
    let scratch = scratch.map_or(0, |scratch| scratch.address);
    tiles
        .iter()
        .enumerate()
        .map(|(index, &(offset, len))| vk::DecompressMemoryRegionNV {
            src_address: staging.address + u64::from(offset),
            dst_address: scratch + (index * crate::payload::TILE) as u64,
            compressed_size: u64::from(len),
            decompressed_size: tile_len(size, index),
            decompression_method: vk::MemoryDecompressionMethodFlagsNV::GDEFLATE_1_0,
        })
        .collect()
}

/// Unpacks every tile of a payload, one region per tile, all at once, then
/// makes the result readable by copies.
fn decompress_tiles(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    device: &nv::memory_decompression::Device,
    regions: &[vk::DecompressMemoryRegionNV],
) {
    // The NV extension names no stage of its own, so the barrier covers all.
    let barrier = vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
        .dst_access_mask(vk::AccessFlags2::TRANSFER_READ);
    unsafe {
        device.cmd_decompress_memory(cmd, regions);
        gpu.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&[barrier]));
    }
}

/// Where each of a texture's mips is in the payload, and which mip it fills.
fn mip_regions(texture: &CookedTexture) -> Vec<vk::BufferImageCopy> {
    texture
        .mips
        .iter()
        .enumerate()
        .map(|(level, &(offset, _))| {
            let (width, height) = ((texture.width >> level).max(1), (texture.height >> level).max(1));
            let layers = vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .mip_level(level as u32)
                .layer_count(1);
            vk::BufferImageCopy::default().buffer_offset(offset).image_subresource(layers).image_extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
        })
        .collect()
}

/// Copies a texture's mips out of the payload into its image, leaving it
/// ready to sample.
fn copy_mips(gpu: &Gpu, cmd: vk::CommandBuffer, from: vk::Buffer, image: vk::Image, regions: &[vk::BufferImageCopy]) {
    let count = regions.len() as u32;
    mip_barrier(gpu, cmd, image, 0, count, Transition::UndefinedToTransferDst);
    unsafe {
        gpu.device.cmd_copy_buffer_to_image(cmd, from, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, regions);
    }
    mip_barrier(gpu, cmd, image, 0, count, Transition::DstToShaderRead);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_is_given_back_from_the_farthest_chunk_in_and_no_nearer_than_is_needed() {
        let lit = [(0, 10.0), (1, 50.0), (2, 30.0), (3, 90.0), (4, 70.0)]
            .map(|(mesh, away)| (MeshHandle(mesh), [100, 300], away))
            .to_vec();
        assert_eq!(farthest(lit.clone(), [150, 0]), [MeshHandle(3), MeshHandle(4)]);
        assert_eq!(farthest(lit.clone(), [0, 301]), [MeshHandle(3), MeshHandle(4)], "indices count too");
        assert!(farthest(lit.clone(), [0, 0]).is_empty());
        let all = farthest(lit, [10_000, 0]);
        assert_eq!(all, [3, 4, 1, 2, 0].map(MeshHandle), "the nearest last, once all the farther are given");
    }

    #[test]
    fn a_meshs_uv_span_is_how_far_its_uvs_run_over_a_whole_picture() {
        let plane = MeshData::primitive(Primitive::Plane);
        let first = uv_span(&plane.vertices, &plane.indices);
        assert!((first - 1.0).abs() < 1e-5, "a unit plane spans one picture: {first}");
        let wide: Vec<Vertex> = plane.vertices.iter().map(|v| Vertex { position: v.position.map(|p| p * 40.0), ..*v }).collect();
        assert!((uv_span(&wide, &plane.indices) - 40.0).abs() < 1e-3);
        let flat: Vec<Vertex> = plane.vertices.iter().map(|v| Vertex { uv: [0.0; 2], ..*v }).collect();
        assert_eq!(uv_span(&flat, &plane.indices), 0.0, "without UVs, not known");
    }
}
