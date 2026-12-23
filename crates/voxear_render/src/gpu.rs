//! Structs shared with shaders. Each mirrors a struct in
//! `shaders/common.slang` under scalar layout; change both together.

use voxear_core::math::{Mat4, Vec3};

use crate::{lod::MAX_LODS, shadows::CASCADES};

pub type Mat4Cols = [[f32; 4]; 4];

pub fn cols(m: Mat4) -> Mat4Cols {
    m.to_cols_array_2d()
}

pub fn vec3(v: Vec3) -> [f32; 3] {
    v.to_array()
}

/// Marks a texture slot that is not in use.
pub const NO_TEXTURE: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMeshLod {
    pub index_offset: u32,
    pub index_count: u32,
    /// Mesh-space distance from the original surface.
    pub error: f32,
    /// Its meshlets' place in the meshlet table. They hold its indices in
    /// turn from `index_offset`.
    pub meshlet_offset: u32,
    pub meshlet_count: u32,
    /// How far, in mesh space, its UVs run over a whole picture, typically:
    /// how finely a displaced material's height map is read across it (see
    /// `dice`); 0 when not known.
    pub uv_span: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMesh {
    pub vertex_offset: u32,
    pub lod_count: u32,
    /// Where its meshlets' vertices and triangles start, which theirs count from.
    pub meshlet_vertex_offset: u32,
    pub meshlet_triangle_offset: u32,
    pub center: [f32; 3],
    pub radius: f32,
    pub lods: [GpuMeshLod; MAX_LODS],
}

/// A cluster of up to 124 of a LOD's triangles (see `meshlets`), with what
/// culling needs to know of it, in mesh space.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMeshlet {
    pub center: [f32; 3],
    pub radius: f32,
    /// Its triangles' normals lie within a cone around this axis, whose
    /// half-angle has the cosine `cone_cutoff`; that is 1 when they spread
    /// too wide for any viewpoint to see only their backs.
    pub cone_axis: [f32; 3],
    pub cone_cutoff: f32,
    /// Its first index, counted from its LOD's first.
    pub first_index: u32,
    /// Where its vertices and triangles start, counted from its mesh's.
    pub vertex_offset: u32,
    pub triangle_offset: u32,
    /// Its vertex count in the low byte, and its triangle count above.
    pub counts: u32,
}

pub const MATERIAL_NORMAL_MAP: u32 = 1;
/// Lit as leaves are: wrapped, through the leaf, and with a rim.
pub const MATERIAL_FOLIAGE: u32 = 2;
/// Glass: drawn after the opaque scene, over what lies behind it, which it
/// bends, tints and frosts, reflecting its surroundings.
pub const MATERIAL_GLASS: u32 = 4;
/// Leaves that stay as made through the seasons (see `seasons::Leaves`).
pub const MATERIAL_LEAVES_STAY: u32 = 16;
/// Its emissive texture's alpha picks a group of its colours that glow
/// alike, each group's motion among its properties (see `glow_groups`).
pub const MATERIAL_GLOW_GROUPS: u32 = 8;
/// How its glow moves: these bits hold a `Glow` (see `glow`).
pub const MATERIAL_GLOW_SHIFT: u32 = 5;
/// A plant's impostor, its emission the sphere its atlas was pictured in
/// and its normal scale that sphere's radius (see `impostors`).
pub const MATERIAL_IMPOSTOR: u32 = 128;
/// Displaced by its height map: diced finely enough to show it near the
/// camera (see `dice`).
pub const MATERIAL_DISPLACED: u32 = 256;
/// Its base colour's pixels drawn sharp, each a square of one colour.
pub const MATERIAL_PIXELS: u32 = 512;
/// Its pictures are the five tiles of a block's face that joins those beside it.
pub const MATERIAL_CONNECTED: u32 = 1024;
/// Drawn from both sides, its back lit as a front is: for leaves on cards
/// and scans open behind. Its instances are drawn whole, in lists of their
/// own (`LIST_TWO_SIDED`), as their backs are not culled.
pub const MATERIAL_TWO_SIDED: u32 = 2048;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMaterial {
    pub base_color: [f32; 4],
    pub emissive: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub base_color_texture: u32,
    pub metallic_roughness_texture: u32,
    pub normal_texture: u32,
    pub emissive_texture: u32,
    pub flags: u32,
    pub normal_scale: f32,
    /// Zero for opaque; otherwise pixels below this alpha are discarded.
    pub alpha_cutoff: f32,
    /// Glass's index of refraction: how strongly it bends and reflects.
    pub ior: f32,
    /// How much plants drawn with it bend in the wind from the ground up,
    /// and how much their leaves flutter; 0 for neither.
    pub wind_bend: f32,
    pub wind_flutter: f32,
    /// How many times a second its glow goes round, when it moves (see
    /// `MATERIAL_GLOW_*`).
    pub glow_speed: f32,
    /// The custom shader it is drawn with, by its number among the
    /// project's (`project_shaders.slang`), or `STANDARD_SHADER`; its
    /// properties are its `MATERIAL_PROPERTIES` in `material_properties`.
    pub shader: u32,
    /// How far its custom shader's vertex function may move a vertex, in
    /// metres, which culling allows for.
    pub max_offset: f32,
    /// What a displaced material is moved out by: its height map, how far
    /// in metres from lowest to highest, and how many pixels each diced
    /// edge spans.
    pub height_texture: u32,
    pub displacement: f32,
    pub detail: f32,
    /// How many metres up from where it meets a terrain a model drawn with
    /// it blends into the ground; 0 for not at all.
    pub ground_blend: f32,
    /// The acoustic preset sound rays hear it as, plus one; 0 to guess from
    /// its look (see `sound_rays`).
    pub acoustic: u32,
    /// The picture that says which of an instance's tints fall where, plus
    /// one; 0 for none, when its first tint falls everywhere. Its red, green
    /// and blue are how much of each tint a pixel takes; black takes none.
    pub tint_mask: u32,
}

/// A material drawn with the standard shader, not a custom one.
pub const STANDARD_SHADER: u32 = 0;
/// How many `float4`s of properties each material has for its custom
/// shader, each property one.
pub const MATERIAL_PROPERTIES: usize = 16;
/// How many `float4`s of global values scripts can set for every custom
/// shader to read (see `ShaderGlobalValues`).
pub const SHADER_GLOBALS: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuInstance {
    pub model: Mat4Cols,
    /// Last frame's model matrix, for motion vectors.
    pub prev_model: Mat4Cols,
    /// Inverse-transpose of the model's 3×3, as three padded columns.
    pub normal: [[f32; 4]; 3],
    pub mesh: u32,
    pub material: u32,
    /// `INSTANCE_NEW` when another Obj had this place in the list last frame,
    /// and above `INSTANCE_LOD_SHIFT`, the LOD it always draws, plus one.
    pub flags: u32,
    /// Scales the LOD error it allows by two to this power: above 0 it
    /// switches to simpler LODs sooner.
    pub lod_bias: f32,
    /// With `INSTANCE_LOD_SCREEN`, the share of the screen's height each LOD
    /// shows down to, the first five of eight; the next LOD shows below it.
    pub lod_screen: [[f32; 4]; 2],
    /// From how far from the camera it starts to fade out, by dithering,
    /// and how far it is gone; both 0 for never (see `foliage`). z holds a
    /// plant's tint, RGBA8 in its bits, 0 for none. w is one less than how
    /// much its Obj turns its glow up, 0 as made (`ModelRenderer::gpu_glow`).
    pub fade: [f32; 4],
    /// For a skinned instance, where its posed vertices start in the vertex
    /// buffer this frame and last, each plus one; 0 for a rigid one, whose
    /// mesh's own are drawn (see `skinning`).
    pub posed: u32,
    pub posed_before: u32,
    /// How far, in metres, its pose may reach past its mesh's bounds, which
    /// culling allows for.
    pub reach: f32,
    /// For a chunk of blocks, the acoustic preset sound rays hear it as,
    /// plus one; 0 for its material's.
    pub acoustic: u32,
    /// Its baked light in this frame's `GpuBakedInstance`s, plus one; 0 for
    /// none (see `lightmaps`).
    pub baked: u32,
    /// The tints its Obj lays over the model it draws, each sRGB RGBA8 in
    /// its bits, 0 for none: the first over everything, or with its
    /// material's `tint_mask`, each where the mask says (see
    /// `ModelRenderer::tints`).
    pub tints: [u32; 3],
    /// For an instance whose mesh is bound whole to bones (a box model),
    /// where its bones' matrices start in this frame's and last frame's
    /// bones' matrices, each plus one, 0 for none; and where its mesh's skin
    /// starts (see `skinning`).
    pub bones: u32,
    pub bones_before: u32,
    pub skin: u32,
    /// Its bit 1 where its vertices are weighed between up to four bones,
    /// clear where each is bound whole to one; 2 where its matrices this
    /// frame are baked clips' (see `baked_clips`), and 4 where last frame's
    /// were.
    pub bones_flags: u32,
    /// Four numbers its Obj gives its material's custom shader, as
    /// `SurfaceInput.custom` and `VertexInput.custom` (see
    /// `ModelRenderer::custom`).
    pub custom: [f32; 4],
}

impl GpuInstance {
    /// Whether a pose moves its vertices: skinned into posed vertices, or
    /// posed by its bones where it is drawn.
    pub fn is_posed(&self) -> bool {
        self.posed != 0 || self.bones != 0
    }
}

/// An instance whose place in the list another Obj held last frame, so the
/// LOD history kept for that place is not its own.
pub const INSTANCE_NEW: u32 = 1;

/// Where an instance's forced LOD, plus one, sits in its flags; 0 there
/// leaves the LOD to the distance.
pub const INSTANCE_LOD_SHIFT: u32 = 8;

/// An instance whose LODs switch where its `lod_screen` says, by how much
/// of the screen it covers, rather than by their error.
pub const INSTANCE_LOD_SCREEN: u32 = 2;

/// An instance that casts no shadow, as grass far from the camera.
pub const INSTANCE_NO_SHADOW: u32 = 4;

/// A plant's impostor: its quad turns to the camera and shows the picture
/// of the plant from nearest that side (impostor.slang). Rays pass through
/// it, as they would through a flat card.
pub const INSTANCE_IMPOSTOR: u32 = 16;

/// A plant's voxel impostor: its box drawn and its cubes walked per pixel
/// by the impostors' own passes (see `plant_voxels`), its grid's place in
/// `lod_screen[0][0]`; culling passes it over.
pub const INSTANCE_VOXEL_IMPOSTOR: u32 = 8;

/// An instance only rays see, the GI's and the sea floor's: a terrain's
/// coarse mesh for them (see `terrain`), which the raster passes leave out,
/// as they draw the ground itself.
pub const INSTANCE_RAYS_ONLY: u32 = 32;

/// A mesh for rays alone some of whose faces are cut out from their
/// pictures, as a world of blocks' leaves are: its corners name their
/// materials (`PROXY_MATERIAL`), and rays pass through it where the
/// picture there is clear, as through a cut-out instance.
pub const INSTANCE_CUT_PROXY: u32 = 1 << 17;

/// An instance that has stood still long enough for local lights to keep
/// its shadow from frame to frame (see `shadow_cache`).
pub const INSTANCE_STILL: u32 = 64;

/// An instance that moves, as the sun's virtual shadow maps see it: drawn
/// over a copy of the still part of each page it is in, every frame (see
/// `vsm`). A Foliage's plants never count as moving.
pub const INSTANCE_MOVING: u32 = 1 << 16;

pub const LIGHT_POINT: u32 = 0;
pub const LIGHT_SPOT: u32 = 1;
/// Area lights, shining from one face along their direction.
pub const LIGHT_RECTANGLE: u32 = 2;
pub const LIGHT_DISC: u32 = 3;
/// A capsule along its `right` axis.
pub const LIGHT_TUBE: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuLight {
    pub position: [f32; 3],
    /// How far it reaches, from its shape's surface.
    pub range: f32,
    /// Colour times intensity.
    pub color: [f32; 3],
    pub kind: u32,
    /// Its Obj's +Z, which spot and area lights shine along.
    pub direction: [f32; 3],
    pub cos_outer: f32,
    /// Its Obj's +X: a rectangle's width and a tube's length lie along it,
    /// and a cookie's or profile's horizontal axis.
    pub right: [f32; 3],
    pub cos_inner: f32,
    /// A rectangle's half width and half height; a disc's radius twice; a
    /// tube's half length and radius.
    pub size: [f32; 2],
    /// A texture projected along a spot light's cone, or `NO_TEXTURE`.
    pub cookie: u32,
    /// An IES profile baked over the sphere (see `ies`), or `NO_TEXTURE`.
    pub profile: u32,
    /// Its first view in the local shadow atlas, or `NO_SHADOW`: a spot
    /// light's one, or the six faces of a cube round any other kind, in
    /// `CUBE_FACES`' order.
    pub shadow: u32,
    /// Where its shadow's views start and end, in metres from it, which
    /// their depths are measured over.
    pub shadow_near: f32,
    pub shadow_far: f32,
    /// How far its shape reaches round its middle, which its shadow's edge
    /// softens by; 0 for a hard edge.
    pub shadow_radius: f32,
}

/// A light that casts no shadow, or none this frame.
pub const NO_SHADOW: u32 = u32::MAX;

/// Local lights' shadows: how many lights may cast them in a frame, how many
/// views of the atlas they share (a spot light takes one, any other six, a
/// face of a cube each), and how big each view is, laid out in rows of
/// `LOCAL_SHADOW_COLUMNS`.
pub const LOCAL_SHADOW_LIGHTS: usize = 8;
pub const LOCAL_SHADOW_VIEWS: usize = 48;
/// Each light's slot in the atlas: a cube's six views, a spot light using
/// the first, so a light keeps its place from frame to frame.
pub const LOCAL_SHADOW_SLOT_VIEWS: u32 = (LOCAL_SHADOW_VIEWS / LOCAL_SHADOW_LIGHTS) as u32;
pub const LOCAL_SHADOW_TILE: u32 = 512;
pub const LOCAL_SHADOW_COLUMNS: u32 = 8;
/// The atlas at its largest: it is made as many rows tall as the most
/// lights that have cast shadows at once take (`ShadowCache::atlas_slots`).
pub const LOCAL_SHADOW_ATLAS: [u32; 2] = [
    LOCAL_SHADOW_TILE * LOCAL_SHADOW_COLUMNS,
    LOCAL_SHADOW_TILE * (LOCAL_SHADOW_VIEWS as u32).div_ceil(LOCAL_SHADOW_COLUMNS),
];

/// The local lights casting shadows this frame, as shaders read them
/// (`LocalShadows` in `shaders/common.slang`; see `shadows::local_views`).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuLocalShadows {
    /// Each view's projection from world space, its depth 0 at the light.
    pub view_proj: [Mat4Cols; LOCAL_SHADOW_VIEWS],
    /// Each shadow list's light: where it is and how far its shadow reaches,
    /// which its casters are culled by.
    pub casters: [[f32; 4]; LOCAL_SHADOW_LIGHTS],
    /// The atlas, or `NO_TEXTURE` while no local light casts a shadow.
    pub texture: u32,
    pub count: u32,
    /// The view's atlas of what stands still (see `shadow_cache`), or
    /// `NO_TEXTURE`.
    pub cache: u32,
    /// The slots whose still part is kept there, a bit each; and above
    /// `KEPT_MOVING_SHIFT`, those of them with moving blocks drawn this
    /// frame, which read the atlas.
    pub cached: u32,
}

/// Where `GpuLocalShadows::cached` keeps which slots have moving blocks.
pub const KEPT_MOVING_SHIFT: u32 = 8;

impl Default for GpuLocalShadows {
    fn default() -> Self {
        Self { texture: NO_TEXTURE, cache: NO_TEXTURE, ..bytemuck::Zeroable::zeroed() }
    }
}

pub const DEBUG_VIEW_NONE: u32 = 0;
pub const DEBUG_VIEW_LOD: u32 = 1;
pub const DEBUG_VIEW_CASCADES: u32 = 2;
pub const DEBUG_VIEW_LIGHT_COMPLEXITY: u32 = 3;
pub const DEBUG_VIEW_NORMALS: u32 = 4;
/// Each surface's own colour, without light or shadow.
pub const DEBUG_VIEW_UNLIT: u32 = 5;
/// The meshes' edges, drawn as lines.
pub const DEBUG_VIEW_WIREFRAME: u32 = 6;
/// The scene lit as usual, with the meshes' edges drawn faintly over it.
pub const DEBUG_VIEW_LIT_WIREFRAME: u32 = 7;
/// Each meshlet in a colour of its own, lit by the sun.
pub const DEBUG_VIEW_MESHLETS: u32 = 8;
/// What ambient occlusion leaves of the sky's light, as the opaque passes
/// multiply it in, tint and all.
pub const DEBUG_VIEW_AMBIENT_OCCLUSION: u32 = 9;
/// The light falling on each surface from all round, as the GI's probes
/// find it: bounced light and the sky's, before the surface's colour.
pub const DEBUG_VIEW_GLOBAL_ILLUMINATION: u32 = 10;
/// Each lightmapped surface's lightmap texels, as a checker tinted by its
/// Obj's lightmap scale: green as the level has them, blue for fewer, red
/// for more. What light probes light is grey.
pub const DEBUG_VIEW_LIGHTMAP_DENSITY: u32 = 11;

/// `GpuFrame::meshlet_flags`: back-facing meshlets are culled; surviving
/// meshlets side by side are drawn together, as one range of indices; draws
/// are culled meshlet by meshlet.
pub const MESHLET_CONES: u32 = 1;
pub const MESHLET_RUNS: u32 = 2;
pub const MESHLET_CULLING: u32 = 4;

/// `Push::source`: which lists a draw pass reads. With mesh shaders,
/// `DRAWS_AGAIN` draws the meshlet lists a second time, as the lit
/// wireframe's edges or a shadow list's later pages, without counting them
/// in the stats again, and `DRAWS_MOVING` draws a page of what moves round
/// a virtual shadow, counting its list as the moving cull does.
pub const DRAWS_INSTANCES: u32 = 0;
pub const DRAWS_MESHLETS: u32 = 1;
pub const DRAWS_AGAIN: u32 = 2;
pub const DRAWS_MOVING: u32 = 3;

/// Froxel grid for clustered lighting: screen tiles by depth slices.
pub const CLUSTER_GRID: [u32; 3] = [16, 9, 24];
pub const CLUSTER_COUNT: u32 = CLUSTER_GRID[0] * CLUSTER_GRID[1] * CLUSTER_GRID[2];
/// Lights one cluster can hold; each cluster stores a count then the indices.
pub const MAX_CLUSTER_LIGHTS: u32 = 128;
/// Depth where the last cluster slice ends; lights beyond use that slice.
pub const CLUSTER_FAR: f32 = 500.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuFrame {
    pub view_proj: Mat4Cols,
    pub inv_view_proj: Mat4Cols,
    /// Left, right, bottom, top, near; inside when `dot(n, p) + d >= 0`.
    pub planes: [[f32; 4]; 6],
    pub camera_position: [f32; 3],
    pub time: f32,
    pub camera_forward: [f32; 3],
    pub near: f32,
    /// The direction sunlight travels.
    pub sun_direction: [f32; 3],
    pub light_count: u32,
    pub sun_color: [f32; 3],
    pub exposure: f32,
    pub sky_zenith: [f32; 3],
    /// Screen pixels per world unit at distance one, for LOD selection.
    pub lod_scale: f32,
    pub sky_horizon: [f32; 3],
    /// Largest LOD error allowed on screen, in pixels.
    pub lod_threshold: f32,
    pub ground_color: [f32; 3],
    pub debug_view: u32,
    pub viewport: [u32; 2],
    pub instance_count: u32,
    pub hiz_texture: u32,
    pub hiz_size: [u32; 2],
    pub hiz_mips: u32,
    pub shadow_texture: u32,
    pub cascade_view_proj: [Mat4Cols; CASCADES],
    pub cascade_planes: [[[f32; 4]; 6]; CASCADES],
    pub cascade_far: [f32; CASCADES],
    pub cascade_texel: [f32; CASCADES],
    pub view: Mat4Cols,
    pub cluster_grid: [u32; 3],
    pub cluster_max_lights: u32,
    /// `slice = log(depth) * cluster_scale - cluster_bias`.
    pub cluster_scale: f32,
    pub cluster_bias: f32,
    /// Pixels per cluster tile.
    pub tile_size: [f32; 2],
    pub delta_time: f32,
    /// LOD fades progress by this much per second.
    pub lod_fade_speed: f32,
    /// Scales the sky's ambient light.
    pub ambient: f32,
    /// How bright the stars are.
    pub stars: f32,
    /// The projection without TAA jitter, for motion vectors.
    pub unjittered_view_proj: Mat4Cols,
    pub prev_view_proj: Mat4Cols,
    /// TAA's sub-pixel offset this frame, in pixels.
    pub jitter: [f32; 2],
    /// History is invalid (first frame, resize, TAA just enabled).
    pub taa_reset: u32,
    pub frame_index: u32,
    pub post: GpuPost,
    /// How many meshlets every instance's draw can turn into together, at
    /// most, which lays out the meshlet lists (see [`meshlet_list`]).
    pub meshlet_capacity: u32,
    /// `MESHLET_CONES`, `MESHLET_RUNS` and `MESHLET_CULLING`.
    pub meshlet_flags: u32,
    /// The glass shadow atlas's light and smoothness (`glass::Shadows`),
    /// each its texture's index plus one: 0, as frames from before it wrote,
    /// for none.
    pub glass_shadow: [u32; 2],
    /// As `meshlet_capacity`, for the two-sided shadow lists.
    pub meshlet_two_sided_capacity: u32,
    /// For an orthographic camera, half the height it sees, in metres; 0
    /// for a perspective one (see `lens`).
    pub ortho: f32,
    /// For an orthographic camera, how far past its near plane it sees: its
    /// depth falls from 1 at the near plane to 0 there, evenly.
    pub ortho_depth: f32,
    pub _meshlet_pad: u32,
    pub lighting: GpuLighting,
    pub ddgi: GpuDdgi,
    pub reflection_probes: GpuReflectionProbes,
    pub wind: GpuWind,
    pub pushes: GpuPushes,
    pub seasons: GpuSeasons,
    pub local_shadows: GpuLocalShadows,
    pub ocean: GpuOcean,
    pub tracks: crate::tracks::GpuTracks,
    /// Where the world's middle is from the level's real middle (see
    /// `voxear_scene::WorldOrigin`): x, y and z wrapped every
    /// `ORIGIN_WRAP` metres, exact as whole metres in a float, for patterns
    /// that keep their place as the middle moves (`levelPosition` in the
    /// shaders); and its height, whole, for the sky and fog, which measure
    /// heights from the level's ground.
    pub origin: [f32; 4],
    /// How rough a world of blocks' sea is, and where (see `sea`).
    pub sea: crate::sea::GpuSea,
    /// A plane nothing behind is drawn, inside when `dot(n, p) + d >= 0`:
    /// the far Portal's, for a view through a Portal (see `portals`), and
    /// one that cuts nothing for every other view.
    pub cut: [f32; 4],
    pub bake: GpuBake,
    pub vsm: GpuVirtualShadows,
    pub lamp_vsm: GpuLampShadows,
    /// This view's trails on water (see `water_trails`).
    pub trails: crate::water_trails::GpuTrails,
    /// The camera culling and LODs are judged from: the view's own, or
    /// another view's it borrows (see [`GpuCull`]).
    pub cull: GpuCull,
    /// A second plane nothing behind is drawn, as `cut`: the camera's far
    /// limit, where it has one (see `camera::far_plane`).
    pub clip: [f32; 4],
    /// As `inv_view_proj`, but to the camera's position from its own place:
    /// rays worked out from it keep their way far from the world's middle,
    /// where two points of the world a few centimetres apart lose it.
    pub eye_rays: Mat4Cols,
    /// The far shading's map round the camera (see `far_shading`).
    pub far: GpuFarShading,
    /// The far shading's map being made in its place, as this frame draws
    /// a strip of its heights or works out a strip of it: the same as `far`
    /// while none is.
    pub far_making: GpuFarShading,
}

/// The far shading's map as the shaders read it (`FarShading` in
/// `shaders/common.slang`, see `far_shading`): what draws the far geometry
/// into its depth from above and the planes round it; its low corner across
/// the ground, how wide it is and its texture; the height its heights are
/// kept from, the top of its depth and how deep it reaches, and `on` once it
/// is drawn; where the real shadows give way to it and where its ambient
/// occlusion comes in, from the camera; a texel's metres, how soft the sun's
/// edge is, in metres of height, and how strong its occlusion is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuFarShading {
    pub view_proj: Mat4Cols,
    pub planes: [[f32; 4]; 6],
    pub origin: [f32; 2],
    pub size: f32,
    pub texture: u32,
    pub base: f32,
    pub top: f32,
    pub range: f32,
    pub on: u32,
    pub fade: [f32; 2],
    pub ao_fade: [f32; 2],
    pub texel: f32,
    pub soft: f32,
    pub ao_strength: f32,
    pub _pad: f32,
}

/// The camera a view culls and picks LODs from. Its own, as
/// [`GpuCull::own`] fills it in, but for a Scene view drawing what the
/// game's camera draws: then the game camera's frustum, place and LOD scale,
/// with the depth pyramid in the frame the game view's.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuCull {
    pub view_proj: Mat4Cols,
    pub planes: [[f32; 4]; 6],
    pub position: [f32; 3],
    pub lod_scale: f32,
    pub near: f32,
    /// tan(fov / 2) as LODs by screen share measure it.
    pub tan_half: f32,
    /// 1 while the camera is another view's.
    pub borrowed: u32,
    /// For an orthographic camera, half the height it sees, in metres; 0
    /// for a perspective one. Then `lod_scale` is the screen's pixels a
    /// metre and `tan_half` that half height, at every distance.
    pub ortho: f32,
}

impl GpuCull {
    /// A frame's own camera, as culling judged from before it could borrow one.
    pub fn own(frame: &GpuFrame) -> Self {
        Self {
            view_proj: frame.view_proj,
            planes: frame.planes,
            position: frame.camera_position,
            lod_scale: frame.lod_scale,
            near: frame.near,
            tan_half: match frame.ortho > 0.0 {
                true => frame.ortho,
                false => frame.viewport[1] as f32 / (2.0 * frame.lod_scale.max(1e-6)),
            },
            borrowed: 0,
            ortho: frame.ortho,
        }
    }
}

/// How the level's bake lights it, as `Bake` in the shaders: its lights come
/// in order of their mode, Baked, Mixed, Realtime, then lava's and
/// particles'.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuBake {
    /// `GI_REALTIME`, `GI_BAKED` or `GI_BOTH`.
    pub source: u32,
    /// The lights before this are Baked, and before `bake_lights` in the
    /// bake at all.
    pub baked_lights: u32,
    pub bake_lights: u32,
    /// The sun's `LightMode::order`.
    pub sun_mode: u32,
    pub strength: f32,
    pub texels_per_metre: f32,
    pub pad: [u32; 2],
    /// The probes' light resampled on a grid (see `lightmaps::ProbeVolume`):
    /// three rows a cell, its cells across, how wide one is, and where the
    /// first cell's middle is; 0 cells across for none.
    pub volume: u64,
    pub volume_size: [u32; 3],
    pub volume_cell: f32,
    pub volume_origin: [f32; 3],
    pub volume_pad: f32,
}

pub const GI_REALTIME: u32 = 0;
pub const GI_BAKED: u32 = 1;
pub const GI_BOTH: u32 = 2;

/// An instance's baked light, as `BakedInstance` in the shaders.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuBakedInstance {
    pub scale_offset: [f32; 4],
    pub lightmap: u32,
    pub directions: u32,
    pub flags: u32,
    pub density: f32,
    pub sh: [[f32; 4]; 7],
}

pub const BAKED_LIGHTMAP: u32 = 1;
pub const BAKED_PROBES: u32 = 2;
pub const BAKED_RECEIVES: u32 = 4;

/// While a lightmap bake traces the scene, an instance that neither shades
/// nor bounces light in it.
pub const INSTANCE_NO_BAKE_CAST: u32 = 128;

/// A texel a bake traces from, as `BakeTexel` in the shaders.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuBakeTexel {
    /// Where it is, and in w how wide a texel is there, in metres.
    pub position: [f32; 4],
    pub normal: [f32; 4],
    pub face: [f32; 4],
}

/// A bake's work for a dispatch, as `BakeJob` in the shaders.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuBakeJob {
    pub texels: u64,
    pub light: u64,
    pub directions: u64,
    pub probes: u64,
    pub probe_light: u64,
    pub sky: u64,
    pub texel_count: u32,
    pub probe_count: u32,
    pub first_texel: u32,
    pub first_sample: u32,
    pub samples: u32,
    pub bounces: u32,
    pub pad: [u32; 2],
}

/// The lamps' virtual shadow maps this frame, as shaders read them
/// (`LampShadows` in `shaders/common.slang`; see `lamp_vsm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuLampShadows {
    /// The page table: a word a page of every level of every view of every
    /// slot, its slot of the pool plus one, or 0 for none.
    pub table: u64,
    /// Where each frame's requests go: a bit a page.
    pub requests: u64,
    /// The pool, or `NO_TEXTURE` while lamps' shadows are drawn whole into
    /// the atlas.
    pub pool: u32,
    /// How many pages this frame draws.
    pub drawn: u32,
    /// Added to the level each pixel asks for: below 0 for sharper shadows,
    /// above for coarser and cheaper.
    pub bias: f32,
    pub pad: u32,
    /// Each slot's first view and how many it has, and the tangent of half
    /// the angle a view takes in, border and all.
    pub lights: [[f32; 4]; LOCAL_SHADOW_LIGHTS],
    /// The pages drawn this frame: view, level, column and row.
    pub pages: [[i32; 4]; crate::lamp_vsm::PAGES_A_FRAME],
}

impl Default for GpuLampShadows {
    fn default() -> Self {
        Self { pool: NO_TEXTURE, ..bytemuck::Zeroable::zeroed() }
    }
}

/// Where a lamp's virtual shadow page's draws are told apart from its
/// views': a view at this or past it is page `view - LAMP_PAGE_VIEW` of
/// this frame's (`GpuLampShadows::pages`).
pub const LAMP_PAGE_VIEW: u32 = 0x20000;

/// The sun's virtual shadow maps this frame, as shaders read them
/// (`VirtualShadows` in `shaders/common.slang`; see `vsm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuVirtualShadows {
    /// The sun's space: across, up and along its light; the finest level's
    /// texel, and where its depth starts and how far it reaches, in metres.
    pub right: [f32; 3],
    pub finest_texel: f32,
    pub up: [f32; 3],
    pub depth_min: f32,
    pub direction: [f32; 3],
    pub depth_range: f32,
    /// The page table: each level's window of pages, a slot plus one each,
    /// or 0 for none (`VsmFrame::table`).
    pub table: u64,
    /// Where each frame's requests go: a bit a page of each window.
    pub requests: u64,
    /// The pool, or `NO_TEXTURE` while the sun's shadows are cascades.
    pub pool: u32,
    /// How many pages this frame draws.
    pub drawn: u32,
    /// Added to the level each pixel asks for: below 0 for sharper shadows,
    /// above for coarser and cheaper.
    pub bias: f32,
    /// The moving pool, or `NO_TEXTURE` when nothing moves in any page.
    pub moving_pool: u32,
    /// Where across and up the sun's view pages are counted from, which
    /// moves with the world as its middle moves (`vsm::Basis::anchor`).
    pub anchor: [f32; 2],
    pub anchor_pad: [u32; 2],
    /// Each level's window's first page: column and row.
    pub origins: [[i32; 4]; crate::vsm::LEVELS],
    /// Inward planes round each level's pages drawn this frame, the sixth
    /// cutting nothing, which culling tests them against.
    pub planes: [[[f32; 4]; 6]; crate::vsm::LEVELS],
    /// The same round each level's pages what moves stands in this frame.
    pub moving_planes: [[[f32; 4]; 6]; crate::vsm::LEVELS],
    /// The pages drawn this frame, then those what moves stands in: level,
    /// slot (in the moving pool for the latter), column and row.
    pub pages: [[i32; 4]; crate::vsm::PAGES_A_FRAME + crate::vsm::MOVING_SLOTS],
}

impl Default for GpuVirtualShadows {
    fn default() -> Self {
        Self { pool: NO_TEXTURE, moving_pool: NO_TEXTURE, ..bytemuck::Zeroable::zeroed() }
    }
}

/// Where a virtual shadow page's draws are told apart from a cascade's: a
/// view at this or past it is page `view - VSM_PAGE_VIEW` of this frame's
/// (`GpuVirtualShadows::pages`).
pub const VSM_PAGE_VIEW: u32 = 0x10000;
/// The cull that lists casters for virtual shadow pages, in `Push::level`,
/// with each list's level in a byte of `Push::output`.
pub const VSM_CULL: u32 = 2;
/// The same for what moves, drawn over the copies of the pages it stands in.
pub const VSM_CULL_MOVING: u32 = 3;
/// The far shading's map is drawn as one more page of a level past the
/// last (see `far_shading`): its page, and its level, as a cull's byte of
/// `Push::output` names it.
pub const VSM_FAR_PAGE: u32 = 0xFFFF;
pub const VSM_FAR_LEVEL: u32 = crate::vsm::LEVELS as u32 + 1;

/// The plane in `GpuFrame::cut` that cuts nothing.
pub const NO_CUT: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// How often the origin's x, y and z wrap in `GpuFrame::origin`, in metres:
/// the longest a pattern can be before it repeats, exact to 4 mm out there.
pub const ORIGIN_WRAP: f64 = 65536.0;

/// `GpuFrame::origin` for a world whose middle is `origin` from the level's.
pub fn frame_origin(origin: voxear_core::math::I64Vec3) -> [f32; 4] {
    let wrapped = origin.as_dvec3().to_array().map(|metres| metres.rem_euclid(ORIGIN_WRAP) as f32);
    [wrapped[0], wrapped[1], wrapped[2], origin.y as f32]
}

/// The sea, as `Ocean` in `shaders/common.slang` (see `ocean`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuOcean {
    /// Each cascade's tile, in metres.
    pub sizes: [f32; crate::ocean::CASCADES],
    /// Each cascade's movement and folding, its slopes, and last frame's movement.
    pub displacement: [u32; crate::ocean::CASCADES],
    pub slopes: [u32; crate::ocean::CASCADES],
    pub previous: [u32; crate::ocean::CASCADES],
    /// Linear colours.
    pub deep: [f32; 3],
    pub level: f32,
    pub scatter: [f32; 3],
    pub foam: f32,
    /// How much of each colour is lost through a metre of water.
    pub absorb: [f32; 3],
    pub choppiness: f32,
    /// The waves' significant height, in metres.
    pub wave_height: f32,
    pub enabled: u32,
    /// The time the waves are at, in seconds, repeating every `ocean::REPEAT_SECONDS`.
    pub time: f32,
    /// How many Pools, then Dry Areas, `water_bodies` holds; the Streams
    /// come between them.
    pub pools: u32,
    pub dries: u32,
    /// The foam round the camera (see `water`): its image, and where its
    /// first texel's corner is, across the ground.
    pub foam_texture: u32,
    pub foam_origin: [f32; 2],
    pub streams: u32,
    /// The sea floor round the camera (see `water`): its depth image, and
    /// each slice's corner, size and whether it is drawn.
    pub floor_texture: u32,
    /// The tiling pattern foam is made of (see `water`).
    pub foam_pattern: u32,
    /// Which way the wind blows, as an angle from +X towards +Z, in radians.
    pub wind: f32,
    pub floor: [[f32; 4]; 4],
    /// How deep the sea is round each texel of the sea floor, blurred over
    /// a few metres, for how much its waves calm (see `water`).
    pub floor_depth: u32,
    /// Which of its costlier looks are on (`ocean::features`).
    pub features: u32,
    /// Where the Dry Areas shaped as meshes start and end along each
    /// pixel's view (`water::record_dry_mask`), or `u32::MAX` for none.
    pub dry_mask: u32,
    /// How much higher every wave is than its spectrum, applied as the waves
    /// move (`SeaState::scale`).
    pub wave_scale: f32,
    /// The caustics round the camera (see `water`): their image, and where
    /// its first texel's corner is, across the ground.
    pub caustics: u32,
    pub caustic_origin: [f32; 2],
    /// How wet the lens is, and where the waterline crosses each column of
    /// the screen (see `water`): its image.
    pub waterline: u32,
    /// How far into its tile each cascade's waves start, along x and z, as
    /// shares of the tile: where the world's middle is from the level's
    /// (see `voxear_scene::WorldOrigin`), so the sea is the same when it
    /// moves.
    pub phases: [[f32; 2]; crate::ocean::CASCADES],
    /// The colour worlds of blocks' water is drawn in, linear, with 1
    /// after it, where a look pack sets one; all 0 for each block's own.
    pub block_water: [f32; 4],
}

/// A Pool, a Stream or a Dry Area (see `water_bodies`), as `WaterBody` in
/// `shaders/common.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuWaterBody {
    pub to_world: Mat4Cols,
    pub to_local: Mat4Cols,
    /// A Pool's footprint (x, z) and depth (y), a Dry Area's size, or a
    /// Stream's depth (y), in metres.
    pub size: [f32; 3],
    /// `WATER_POOL`, `WATER_DRY` or `WATER_STREAM`.
    pub kind: u32,
    /// A Pool's or a Stream's colours, linear.
    pub deep: [f32; 3],
    /// A Dry Area's shape: box, sphere or capsule; a Stream's first point
    /// in `stream_points`; for a Pool that is a bilge, its Dry Area plus one.
    pub shape: u32,
    pub scatter: [f32; 3],
    /// How much of the sea's smallest waves a Pool has.
    pub waves: f32,
    pub absorb: [f32; 3],
    /// A Pool's liquid: water or lava.
    pub liquid: u32,
    /// Lava's: how many seconds it takes to crust over, and how brightly it glows.
    pub lava: [f32; 4],
}

/// A place along a Stream (see `water_bodies`), as `StreamPoint` in
/// `shaders/common.slang`: where its surface is in the middle, which way it
/// runs, how wide it is, how fast it flows and how much it foams.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuStreamPoint {
    pub position: [f32; 3],
    pub width: f32,
    pub tangent: [f32; 3],
    pub speed: f32,
    pub foam: f32,
    /// How long what flows there has taken to come from the Stream's start, in seconds.
    pub age: f32,
    /// How far into its mouth it is, and how high the water it runs into stands (`water_bodies::run_into`).
    pub mouth: f32,
    pub meets: f32,
}

/// Most pushers through foliage a frame takes, the nearest the camera.
pub const MAX_PUSHERS: usize = 16;
/// The grid of pushes through foliage round the camera: cells each way, and
/// how far apart, in metres.
pub const PUSH_CELLS: u32 = 128;
pub const PUSH_CELL: f32 = 0.5;

/// What pushes through foliage this frame, and where the grid of pushes
/// lies (`Pushes` in `shaders/common.slang`; see `foliage`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPushes {
    /// Each pusher's position and radius.
    pub pushers: [[f32; 4]; MAX_PUSHERS],
    /// Each pusher's strength, four to a row.
    pub strengths: [[f32; 4]; MAX_PUSHERS / 4],
    /// The grid's lowest cell, in cells from the world's origin, x and z.
    pub origin: [i32; 2],
    pub cell: f32,
    pub count: u32,
    /// How many seconds a push takes to fall to a third as plants spring
    /// back (`FoliageMotion::spring`), then three words unused.
    pub spring: f32,
    pub _pad: [f32; 3],
}

/// The level's seasons, as shaders read them (`Seasons` in
/// `shaders/common.slang`; see `seasons`). Not enabled without a Seasons.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuSeasons {
    /// Each season's leaf colour, weighted by how far leaves turn to it, and
    /// that amount; spring, summer, autumn and winter.
    pub colors: [[f32; 4]; 4],
    /// Each season's snow, in y.
    pub looks: [[f32; 4]; 4],
    /// The colour dry leaves turn, and how much of a field dries.
    pub dry: [f32; 4],
    pub time: f32,
    pub variation: f32,
    pub patch_size: f32,
    pub wetness: f32,
    pub enabled: u32,
    /// How much of the snow and wetness reach what is not a plant.
    pub ground: f32,
    /// What the weather has left on every surface, from 0 to 1: how wet the
    /// rain has made it, and how much snow has settled (see `weather`).
    pub weather_wet: f32,
    pub weather_snow: f32,
}

/// The level's wind, as shaders read it (`Wind` in `shaders/common.slang`;
/// see `wind`). Strength 0 without a Wind Zone or a fair day's wind.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuWind {
    /// Which way it blows, level: x and z.
    pub direction: [f32; 2],
    pub strength: f32,
    pub gusts: f32,
    pub gust_size: f32,
    pub gust_speed: f32,
    pub turbulence: f32,
    /// How far plants bend, in the wind and pushed, as many times as their
    /// own bend says (`FoliageMotion::bend`); plants read it from the
    /// frame's wind alone.
    pub bend: f32,
}

/// Ray-traced GI's probes, as shaders find them (`Ddgi` in
/// `shaders/common.slang`): a grid of probes round the camera in each of
/// `DDGI_CASCADES` cascades, each probe tracing rays against the scene and
/// keeping, in small octahedral maps, the light from each direction and how
/// far its rays went, which keeps light from passing walls.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuDdgi {
    /// Each cascade's lowest probe, in its probes from the world's origin,
    /// this frame and last; w unused.
    pub origin: [[i32; 4]; DDGI_CASCADES],
    pub previous_origin: [[i32; 4]; DDGI_CASCADES],
    /// The finest cascade's probe spacing, in metres.
    pub spacing: f32,
    /// The probes' irradiance and depth maps and their states, as textures.
    pub irradiance: u32,
    pub depth: u32,
    pub probes: u32,
    /// 1 while the probes light the scene, in place of the plain sky light.
    pub enabled: u32,
    /// The scene's slot in `scenes`, for ray queries.
    pub scene: u32,
    /// Frames left in which every probe traces, as the GI starts.
    pub warm_up: u32,
    /// How bright the bounced light is, 1 as measured.
    pub strength: f32,
    /// This frame's turn of the probes' rays, a rotation's rows, so the
    /// directions they sample change from frame to frame.
    pub rotation: [[f32; 4]; 3],
    /// Where each cascade's probe 0 has its corner in the world, so its grid
    /// is laid from the level's middle (see `ddgi::grids`); w unused.
    pub grid: [[f32; 4]; DDGI_CASCADES],
}

/// This frame's reflection probes, as `ReflectionProbes` in
/// `shaders/common.slang`: how many shading reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuReflectionProbes {
    pub count: u32,
    pub pad: [u32; 3],
}

/// One reflection probe, as `ReflectionProbe` in `shaders/common.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuReflectionProbe {
    pub centre: [f32; 3],
    pub blend: f32,
    pub axis_x: [f32; 3],
    pub intensity: f32,
    pub axis_y: [f32; 3],
    pub slot: u32,
    pub axis_z: [f32; 3],
    pub flags: u32,
    pub half_size: [f32; 3],
    /// The texture of its resolution's array of cubes.
    pub cubes: u32,
    /// Where it took its picture from.
    pub capture: [f32; 3],
    pub pad: u32,
}

/// The ray-traced GI's cascades, each `DDGI_CASCADE_SCALE` times as far apart
/// as the one before, and the probes in each, across, up and deep. Three,
/// each twice the last, rather than two four times apart: with probes four
/// metres apart past the nearest sixteen, the light of a lamp smeared down a
/// corridor and changed before the camera's eyes as the fine probes took
/// over; the three reach as far, to sixty-four metres.
pub const DDGI_CASCADES: usize = 3;
pub const DDGI_CASCADE_SCALE: f32 = 2.0;
pub const DDGI_PROBES: [u32; 3] = [32, 16, 32];
/// Rays each probe traces when it is due. 256 rather than 128: with half the
/// noise in each update, lamp-lit walls no longer shimmer as the probes'
/// light settles (see `DDGI_KEEP` in ddgi.slang), for 0.44 ms at 1080p.
pub const DDGI_RAYS: u32 = 256;
/// Each probe's maps, texels across.
pub const DDGI_TEXELS: u32 = 8;

/// `GpuLighting::sky`: the colours the scene gives, or the atmosphere.
pub const SKY_GRADIENT: u32 = 0;
pub const SKY_ATMOSPHERE: u32 = 1;

/// What area lights, cookies and the sky shade with beyond the frame's
/// basics. Mirrors `Lighting` in `shaders/common.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuLighting {
    /// The LTC tables (see `ltc`).
    pub ltc_matrix: u32,
    pub ltc_amplitude: u32,
    /// A texture the sun's light passes through, tiled over the world every
    /// `sun_cookie_size` metres, or `NO_TEXTURE`.
    pub sun_cookie: u32,
    pub sun_cookie_size: f32,
    /// The sun's Obj's +X and +Y, which lay its cookie out.
    pub sun_right: [f32; 3],
    /// `SKY_GRADIENT` or `SKY_ATMOSPHERE`.
    pub sky: u32,
    pub sun_up: [f32; 3],
    /// The atmosphere's lookup tables, drawn each frame (see `atmosphere`).
    pub transmittance: u32,
    pub multi_scattering: u32,
    pub sky_view: u32,
    pub aerial_perspective: u32,
    /// The tangent of half the sun's angle across, which softens its
    /// shadows (see `Light::softness`); 0 for hard ones.
    pub sun_softness: f32,
    pub atmosphere: GpuAtmosphere,
    /// The colour the sun's shadows take, as a share of its light; black
    /// for none.
    pub sun_shadow_tint: [f32; 3],
    /// 1 when the sky's light is the moon: its disc, and a night sky.
    pub moon: u32,
    pub clouds: GpuClouds,
    /// A gradient sky's picture, a panorama drawn in place of its colours,
    /// as its texture's index and one, so 0, as a frame starts, is none; and
    /// how far it is turned round, in radians.
    pub sky_picture: u32,
    pub sky_picture_turn: f32,
    pub _sky_pad: [u32; 2],
}

/// The sky's clouds as the shaders read them (see `clouds`). Mirrors
/// `Clouds` in `shaders/common.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuClouds {
    /// How much of the sky they cover; 0 for none, and nothing else read.
    pub cover: f32,
    /// Their undersides' height over the level's ground and how tall they
    /// are, in metres.
    pub base: f32,
    pub thickness: f32,
    /// How far across a cloud is, in metres.
    pub size: f32,
    pub density: f32,
    /// How dark their shadows are, 0 to 1.
    pub shadows: f32,
    /// How far they have drifted, in metres along x and z.
    pub drift: [f32; 2],
    /// The picture of them the sky is drawn with, the sun let through them
    /// over the ground round the camera, and the noise they are shaped
    /// from: textures, or `NO_TEXTURE`.
    pub view: u32,
    pub shadow_map: u32,
    pub noise: u32,
    /// How far the shadow map reaches from its middle, in metres.
    pub shadow_reach: f32,
    /// Its middle, in the world along x and z.
    pub shadow_middle: [f32; 2],
    /// 1 when last frame's picture cannot be built on.
    pub reset: u32,
    /// How fast they drift, in metres a second.
    pub speed: f32,
    /// 0 for soft clouds, 1 for clouds built of cubes, each `block` metres
    /// wide.
    pub kind: u32,
    pub block: f32,
    /// How soft the cubes are, 0 solid to 1 mist.
    pub softness: f32,
    /// How much light lightning adds to the sky's this moment, against a
    /// sun of 1.
    pub flash: f32,
    /// The clouds all round the camera, as reflections take them
    /// (`clouds::PANORAMA`): a texture, or `NO_TEXTURE`.
    pub panorama: u32,
    /// How far off the clouds each texel of `view` shows are, in metres,
    /// or 0 where it shows none: a texture, or `NO_TEXTURE`.
    pub distances: u32,
    /// How far they drifted since last frame, in metres along x and z, for
    /// what builds on last frame's picture of them to find them there.
    pub step: [f32; 2],
    /// Their own colour, linear: white leaves the light they give back the
    /// sun's and the sky's.
    pub color: [f32; 3],
    /// How grey and heavy the level's own weather makes every cloud this
    /// moment, 0 to 1 (`WeatherAmounts::gloom`).
    pub gloom: f32,
}

/// The Earth's atmosphere, in kilometres and per kilometre, as Hillaire's
/// "A Scalable and Production Ready Sky and Atmosphere Rendering
/// Technique" (2020) models it. Mirrors `Atmosphere` in the shaders.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuAtmosphere {
    pub rayleigh_scattering: [f32; 3],
    pub rayleigh_height: f32,
    pub mie_scattering: [f32; 3],
    pub mie_height: f32,
    pub mie_extinction: [f32; 3],
    /// Henyey-Greenstein's g for the aerosols: how much they scatter forward.
    pub mie_g: f32,
    pub ozone_absorption: [f32; 3],
    pub bottom_radius: f32,
    pub ground_albedo: [f32; 3],
    pub top_radius: f32,
    /// The cosine of the sun disc's angular radius.
    pub sun_cos_radius: f32,
    /// Distances in the scene count as this many times as far for the haze
    /// over them, as aerial perspective is too faint at a game's scale.
    pub aerial_scale: f32,
    /// How far off, in metres, the haze lets almost nothing through: 0 for
    /// no limit.
    pub visibility: f32,
    pub _pad: f32,
}

/// Post-processing settings as shaders read them. Mirrors `Post` in
/// `shaders/common.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPost {
    pub bloom_intensity: f32,
    pub sharpness: f32,
    pub taa_history: f32,
    pub chromatic_aberration: f32,
    pub exposure_compensation: f32,
    pub exposure_min: f32,
    pub exposure_max: f32,
    pub auto_exposure: u32,
    pub exposure_speed_up: f32,
    pub exposure_speed_down: f32,
    pub tonemapper: u32,
    pub fxaa: u32,
    pub tonemap_contrast: f32,
    pub tonemap_saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub grading_contrast: f32,
    pub grading_saturation: f32,
    pub vignette: f32,
    pub vignette_smoothness: f32,
    pub lift: [f32; 3],
    pub vignette_roundness: f32,
    pub gamma: [f32; 3],
    pub _pad_gamma: f32,
    pub gain: [f32; 3],
    pub _pad_gain: f32,
    pub fog_color: [f32; 3],
    pub fog_density: f32,
    pub fog_height_falloff: f32,
    pub fog_base_height: f32,
    pub fog_sun_glow: f32,
    pub bloom_scatter: f32,
    pub dof_focus: f32,
    pub dof_aperture: f32,
    pub dof_max_blur: f32,
    pub motion_blur: f32,
    /// Ambient occlusion's tint (linear) and strength, its radius in metres
    /// and the slices and steps GTAO searches.
    pub ao_tint: [f32; 3],
    pub ao_strength: f32,
    pub ao_radius: f32,
    pub ao_slices: u32,
    pub ao_steps: u32,
    /// The occlusion the opaque passes read, or `NO_TEXTURE` while it is off.
    pub ao_texture: u32,
    /// The reciprocals of the projection's x and y scales, which turn a
    /// pixel's NDC times its view depth back into view space.
    pub ao_unproject: [f32; 2],
    /// Last frame's occlusion is stale (first frame, resize, just turned on).
    pub ao_reset: u32,
    /// How much shiny surfaces whose normals turn fast across a pixel are
    /// roughened, against shimmer: `AntiAliasing::specular_smoothing`.
    pub specular_smoothing: f32,
    /// Volumetric fog: Henyey-Greenstein's g for how much light the fog
    /// scatters forward, and how far its volume reaches, in metres.
    pub fog_anisotropy: f32,
    pub fog_volume_far: f32,
    /// The integrated volume, or `NO_TEXTURE` without volumetric fog.
    pub fog_volume: u32,
    /// 1 when the volume's history is stale, as on its first frame.
    pub fog_volume_reset: u32,
    /// Contact shadows' image, or `NO_TEXTURE` without them, and how they
    /// march: how far, how thick things count as, and in how many steps.
    pub contact_texture: u32,
    pub contact_length: f32,
    pub contact_thickness: f32,
    pub contact_steps: u32,
    /// The colour grading lookup table, or `NO_TEXTURE`, and how much of it
    /// shows; the shader reads its size from the table.
    pub lut_texture: u32,
    /// 1 when depth of field blurs what lies beyond its focus as well as
    /// what is nearer.
    pub dof_far: u32,
    pub lut_contribution: f32,
    /// Each pixel's normal and roughness as the depth passes wrote them, or
    /// `NO_TEXTURE`, for TAA to tell mirrors by.
    pub surface_texture: u32,
    /// Screen-space reflections' image, or `NO_TEXTURE` without them; how
    /// far rays go and how thick things count as, in metres; the steps rays
    /// take; and the roughness past which surfaces show none.
    pub reflection_texture: u32,
    pub reflection_distance: f32,
    pub reflection_thickness: f32,
    pub reflection_steps: u32,
    pub reflection_max_roughness: f32,
    /// The part of auto exposure's histogram it averages, between these
    /// percentiles.
    pub exposure_low_percent: f32,
    pub exposure_high_percent: f32,
    /// How far the camera moved since last frame, from 0, still, to 1, a
    /// few centimetres or a fraction of a degree or more.
    pub camera_motion: f32,
    /// Bloom's colour, linear, multiplying its glow.
    pub bloom_tint: [f32; 3],
    /// How dark auto exposure leaves dark scenes, from 0 (as bright as day)
    /// to 1 (as the eye sees them).
    pub exposure_night: f32,
    /// The look shader the finished picture is drawn with, by its number,
    /// 0 for none, and its properties' values (`looks::LookShader`).
    pub look_shader: u32,
    /// How many times brighter than paper white the display shows at most: 1
    /// for SDR (see `display`).
    pub display_peak: f32,
    /// 1 when the picture goes to a display image the encode pass fits to
    /// the window.
    pub display_image: u32,
    /// Film grain: how strong, how large its specks in pixels, and how
    /// coloured.
    pub grain: f32,
    pub grain_size: f32,
    pub grain_colour: f32,
    /// The view's breathing and waver, as shares of the picture, and breaths
    /// a second.
    pub warp_breathing: f32,
    pub warp_waver: f32,
    pub warp_speed: f32,
    pub _warp_pad: [f32; 3],
    /// Chromatic distortion (`post::ScreenDistortion`): the fringe and its
    /// angle in radians, the lens's bend, how far bends split colours and
    /// whether into a spectrum; the glitch, its speed, size and shape; the
    /// steps bends move in, in pixels, and how much the world's show; the
    /// ring pulse, its radius and width; and the tint.
    pub _distortion_pad0: u32,
    pub fringe: f32,
    pub fringe_angle: f32,
    pub lens: f32,
    pub split: f32,
    pub spectrum: u32,
    pub glitch: f32,
    pub glitch_speed: f32,
    pub glitch_size: f32,
    pub glitch_blocks: u32,
    pub distortion_blocks: f32,
    pub local_distortion: f32,
    pub pulse: f32,
    pub pulse_radius: f32,
    pub pulse_width: f32,
    pub distortion_tint_amount: f32,
    pub distortion_tint: [f32; 3],
    pub _distortion_pad: f32,
    pub look_values: [[f32; 4]; crate::looks::LOOK_VALUES],
}

/// Device addresses of every buffer shaders use, written once per frame and
/// reached through one pointer in the push constants.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuBuffers {
    pub instances: u64,
    pub meshes: u64,
    pub vertices: u64,
    pub materials: u64,
    pub lights: u64,
    pub draws: u64,
    pub draw_count: u64,
    pub draw_instances: u64,
    pub visibility: u64,
    pub stats: u64,
    pub clusters: u64,
    pub lod_state: u64,
    /// Auto exposure's adapted EV, carried between frames.
    pub exposure: u64,
    pub ui_quads: u64,
    pub debug_lines: u64,
    pub meshlets: u64,
    pub meshlet_vertices: u64,
    pub meshlet_triangles: u64,
    /// The meshlet lists the meshlet pass fills.
    pub meshlet_draws: u64,
    pub meshlet_draw_instances: u64,
    /// The meshlets the cull queues for the meshlet pass, laid out as the
    /// meshlet lists: each as its draw's packed instance, and its place in
    /// the draw's LOD.
    pub meshlet_work: u64,
    /// Every LOD's indices, three a triangle, counting from its mesh's first
    /// vertex, for ray-traced GI to find what a ray hit.
    pub indices: u64,
    /// Without ray tracing: every mesh's hierarchy's nodes and triangle
    /// order, the table of where each mesh's start, and this frame's
    /// hierarchy over the scene's instances and those instances.
    pub bvh_nodes: u64,
    pub bvh_order: u64,
    pub bvh_table: u64,
    pub scene_nodes: u64,
    pub scene_instances: u64,
    /// The grid of pushes through foliage, kept from frame to frame.
    pub foliage_pushes: u64,
    /// Under the atmosphere, the sun's light and the sky's, worked out once
    /// a frame; 0 otherwise.
    pub sky_light: u64,
    /// Each material's custom shader's properties, `MATERIAL_PROPERTIES`
    /// `float4`s a material, by its slot.
    pub material_properties: u64,
    /// The sea's spectrum, and its FFT's rows (see `water`).
    pub ocean_spectrum: u64,
    pub ocean_fft: u64,
    /// This frame's Pools and Dry Areas.
    pub water_bodies: u64,
    /// This frame's points along its Streams.
    pub stream_points: u64,
    /// This frame's triangles of debug draw's solid shapes.
    pub debug_triangles: u64,
    /// This frame's Particle Systems (see `particles`).
    pub particle_systems: u64,
    /// This frame's smokes, and their cells, four to a word (see `smoke`).
    pub smokes: u64,
    pub smoke_cells: u64,
    /// This frame's smokes' holes, as `smoke::gather` lays them out.
    pub smoke_holes: u64,
    /// This frame's mists, and their trails' points (see `mist`).
    pub mists: u64,
    pub mist_points: u64,
    /// Dicing: the displaced instances in view, the counts and dispatches,
    /// the split triangles, and each piece with its draw (see `dice`).
    pub diced_instances: u64,
    pub dice_counts: u64,
    pub dice_splits: u64,
    pub dice_patches: u64,
    pub dice_draws: u64,
    /// Skinned meshes' vertices' bones, and this frame's bones' matrices
    /// (see `skinning`).
    pub skins: u64,
    pub skin_matrices: u64,
    /// This frame's UI panels in this view (see `ui_panels`).
    pub ui_panels: u64,
    /// This view's terrains: where each draw list's patches start and how
    /// many it has, each terrain's record, and the patches (see `terrain`).
    pub terrain_lists: u64,
    pub terrains: u64,
    pub terrain_patches: u64,
    /// The values the UI's shaded backgrounds read (see `voxear_ui::Quad::SHADED`).
    pub ui_values: u64,
    /// This view's grass: its jobs, its draws' indirect commands, its
    /// blades, and its draws (see `grass`).
    pub grass_jobs: u64,
    pub grass_args: u64,
    pub grass_blades: u64,
    pub grass_draws: u64,
    /// This view's tracks in the ground round its camera (see `tracks`).
    pub tracks: u64,
    /// This view's worlds of blocks (see `blocks`).
    pub block_worlds: u64,
    /// Simulated particles (see `particle_sim`): the pool of them, and for
    /// the pass that steps them, the chunks it steps, each its system and
    /// its first particle among the system's; what it reads of the frame;
    /// its counters; and the systems as it steps them, which are not in
    /// the order a view draws them in.
    pub particles: u64,
    pub particle_chunks: u64,
    pub particle_sim: u64,
    pub particle_counters: u64,
    pub particle_steps: u64,
    /// The pool again, read as the points of particles' trails, three to a
    /// particle's room.
    pub particle_trails: u64,
    /// Where the step writes the strikes of systems that report them, as
    /// many as `particle_sim::MAX_HITS`, counted in the counters' second.
    pub particle_hits: u64,
    /// This view's Portals' openings (see `portals`).
    pub portal_quads: u64,
    /// What the weather has left lying by place, what is over the ground
    /// near the viewer, and how deep the sea is (see `weather_maps`).
    pub weather_maps: u64,
    /// This frame's reflection probes, in the order shading takes them
    /// (see `reflection_probes`).
    pub reflection_probes: u64,
    /// Each vertex's lightmap UVs, at its own place (see `Assets`).
    pub lightmap_uvs: u64,
    /// This frame's instances' baked light, and a lightmap bake's work (see
    /// `lightmaps` and `lightmapper`).
    pub baked_instances: u64,
    pub bake_job: u64,
    /// The light kept for the blocks round the camera, and its blocks'
    /// light, a byte each (see `blocks::GpuLightVolume`).
    pub block_light: u64,
    pub block_light_bytes: u64,
    /// The frame a worn shader pack's surface programs read
    /// (`shader_packs::GpuPackFrame`); 0 with none worn.
    pub pack_frame: u64,
    /// Last frame's bones' matrices, for the motion of what is posed by its
    /// bones where it is drawn (see `skinning`).
    pub skin_matrices_before: u64,
    /// Posed vertices' own pool, and this frame's skinning jobs and each
    /// thread group's job (see `skinning`).
    pub posed_vertices: u64,
    pub skin_jobs: u64,
    pub skin_groups: u64,
    /// Every baked clip's matrices (see `baked_clips`).
    pub baked_matrices: u64,
    /// This view's Voxel Volumes (see `voxel_volume`).
    pub voxel_volumes: u64,
    /// The water over endless Voxel Volumes' rivers and lakes.
    pub voxel_water: u64,
    /// This frame's print ghosts, and their faces (see `print_ghost`).
    pub print_ghosts: u64,
    pub ghost_faces: u64,
    /// Every mesh's blend shapes, a block of words each, for skinning jobs
    /// and what is posed where it is drawn, and the weights this frame's
    /// jobs wear (see `blend_shapes` and `skinning`).
    pub shapes: u64,
    pub shape_weights: u64,
    /// This frame's Distortions in the world (see `distortion`).
    pub distortions: u64,
    /// This view's plants of every Foliage, made into instances on the GPU
    /// (see `foliage`): this frame's header, its chunks of plants and their
    /// Foliages, and the pool of plants they are kept in.
    pub plant_header: u64,
    pub plant_jobs: u64,
    pub plant_kinds: u64,
    pub plant_records: u64,
    /// Every plant's grid of cubes, and this view's voxel impostors, by
    /// their places among the instances (see `plant_voxels`).
    pub plant_voxels: u64,
    pub plant_voxel_list: u64,
    /// The order this view draws the particles of each sorted system in, a
    /// run of `particles::MOST_SORTED` a system (see `particles::sorts`).
    pub particle_order: u64,
    /// The fog particles added into each froxel of this view's fog volume:
    /// four words a froxel (see `particles::record_fog`).
    pub particle_fog: u64,
    /// How fast flat particles crossed each tile of this view since last
    /// frame, for TAA (see `particles::record_motion`).
    pub particle_motion: u64,
    /// The decals this view draws, `push.max_draws` of them (see `decals`).
    pub decals: u64,
    /// This view's 2D quads, `push.max_draws` of them, its 2D lights and
    /// their edges, and the terrains its blended tilemaps draw from (see
    /// `sprites`).
    pub sprites: u64,
    pub lights2d: u64,
    pub edges2d: u64,
    pub terrains2d: u64,
    /// The lights this view draws as glowing points far off (see
    /// `far_lights`), `push.max_draws` of them in their own pass.
    pub far_lights: u64,
    /// This frame's global shader values, `SHADER_GLOBALS` of them, which
    /// scripts set and every custom shader reads; 0 where none are (see
    /// `ShaderGlobalValues`).
    pub shader_globals: u64,
}

/// A decal as the GPU draws it: its box from a cube a unit across, and back;
/// the colour it tints what it lies on and how much it shows; the colour it
/// glows, as bright as it glows, and how much it fades on surfaces turned
/// away; its picture, a texture or `NO_TEXTURE`, and which built-in one;
/// and how many square pixels across it is drawn in, 0 for smooth
/// (`shaders/particles.slang`'s `decalFragment`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuDecal {
    pub model: [[f32; 4]; 4],
    pub inverse: [[f32; 4]; 4],
    pub color: [f32; 4],
    pub glow: [f32; 4],
    pub picture: u32,
    pub builtin: u32,
    pub pixels: u32,
    pub _pad: u32,
}

/// A light drawn as a glowing point far off (`shaders/far_lights.slang`):
/// where it is, how far it lights, its radiance, already faded for the
/// view, whether it shines one way only, along `direction`, as spot and
/// area lights do (`far_lights::ONE_WAY_SPOT` and `ONE_WAY_PANEL`), and how
/// wide its point is in pixels at 1080 rows.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuFarLight {
    pub position: [f32; 3],
    pub range: f32,
    pub color: [f32; 3],
    pub one_way: u32,
    pub direction: [f32; 3],
    pub size: f32,
}

/// A plant of a Foliage as the GPU keeps it, 32 bytes where its instance
/// takes 288: where it stands in its Obj, its size, how it is turned (a
/// quaternion of four signed 16-bit parts) and its tint (RGBA8, 0 for none).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPlant {
    pub position: [f32; 3],
    pub scale: f32,
    pub rotation: [u32; 2],
    pub tint: u32,
    pub _pad: u32,
}

/// What every plant of one Foliage shares, this frame: where its Obj is,
/// its mesh and material, from how far it fades out and is gone, and its
/// impostor's quad, material and sphere, and from how far it takes over
/// (`f32::MAX` for never).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPlantKind {
    pub model: Mat4Cols,
    pub mesh: u32,
    pub material: u32,
    pub fade: [f32; 2],
    pub impostor_mesh: u32,
    pub impostor_material: u32,
    pub impostor_from: f32,
    pub _pad: u32,
    pub impostor_sphere: [f32; 4],
}

/// A chunk of plants sent this frame: where its plants start in the pool
/// and how many, where their instances start after the first plant's, its
/// Foliage's place among the kinds, and the flags its instances take.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPlantJob {
    pub first: u32,
    pub count: u32,
    pub instance: u32,
    pub kind: u32,
    pub flags: u32,
    pub _pad: [u32; 3],
}

/// This frame's plants: where the view's camera is, for their impostors,
/// how many chunks there are, and where their instances start and how
/// many there are.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPlantHeader {
    pub camera: [f32; 3],
    pub jobs: u32,
    pub first: u32,
    pub count: u32,
    pub _pad: [u32; 2],
}

/// A print ghost as `shaders/print_ghost.slang` draws it: from its print's
/// voxels to the world, its tint and how much of it it takes, its outline's
/// colour, how see-through it is in front of the scene and behind it, how
/// wide its outline is, and where its faces start and how many.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPrintGhost {
    pub to_world: [[f32; 4]; 4],
    pub tint: [f32; 4],
    pub outline: [f32; 4],
    pub opacity: f32,
    pub behind: f32,
    pub outline_width: f32,
    pub first_face: u32,
    pub face_count: u32,
    pub _pad: [u32; 3],
}

/// A face of a print ghost's skin: its least corner in the print's voxels,
/// X and Y in the first word, Z and which way it looks in the second (its
/// axis twice, and one looking up the axis), how many voxels it covers
/// along the plane's two sides (the axis after its own, then the one after
/// that), and its colour as sRGB bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuGhostFace {
    pub corner_xy: u32,
    pub corner_z_way: u32,
    pub size: u32,
    pub colour: u32,
}

/// A UI panel as `uiPanelVertex` in `shaders/ui.slang` draws it: its top
/// left corner in the world, the edges from there to its top right and its
/// bottom left, and the texture its UI was drawn into.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuUiPanel {
    pub origin: [f32; 3],
    pub texture: u32,
    pub across: [f32; 3],
    pub _pad0: u32,
    pub down: [f32; 3],
    pub _pad1: u32,
}

/// A mist as `shaders/smoke.slang` draws it: the box its trail stays in, how
/// wide it leaves its Obj and how long each piece lasts, its colour and
/// thickness, and where its points start among this frame's and how many.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMist {
    pub low: [f32; 3],
    pub width: f32,
    pub high: [f32; 3],
    pub density: f32,
    pub color: [f32; 3],
    pub linger: f32,
    pub points: u32,
    pub count: u32,
    pub seed: f32,
    pub _pad: f32,
}

/// A Distortion as `shaders/post.slang` draws it into the frame's
/// distortion image: its middle and radius now; for one lying flat, which
/// ways its quad runs, zero for one facing the camera; its strength now,
/// band width, shape, colour split, twist in radians, steps, and how far
/// its waves have moved. Mirrors `Distortion` in `common.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuDistortion {
    pub center: [f32; 3],
    pub radius: f32,
    pub across: [f32; 3],
    pub strength: f32,
    pub up: [f32; 3],
    pub width: f32,
    pub shape: u32,
    pub split: f32,
    pub twist: f32,
    pub blocks: f32,
    pub phase: f32,
    pub _pad: [f32; 3],
}

/// A smoke as `shaders/smoke.slang` marches through it: its grid's first
/// corner and how big its cells are, its colour and thickness now, how far
/// it has spread from 0 to 1 and how many steps out its farthest cell is,
/// a number for its swirls, how old it is, and where its cells start among
/// this frame's.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuSmoke {
    pub origin: [f32; 3],
    pub cell: f32,
    pub color: [f32; 3],
    pub density: f32,
    pub grown: f32,
    pub steps: f32,
    pub seed: f32,
    pub age: f32,
    pub cells: u32,
    /// Where its holes start among this frame's, two rows each, and how
    /// many shots, then blasts.
    pub holes: u32,
    pub shots: u32,
    pub blasts: u32,
    /// How far it has dispersed at the end of its life, from 0 to 1.
    pub dispersed: f32,
    /// How it looks, each from 0 to 1 (see `Smoke`): how far in from its
    /// edge it thins, how much its edge frays, how much it rolls in round
    /// puffs, and how dark it shades itself.
    pub softness: f32,
    pub wisps: f32,
    pub billows: f32,
    pub self_shadow: f32,
    pub _pad: [f32; 3],
}

/// A Particle System as `shaders/particles.slang` works out its particles
/// from it: its Obj's matrix and its settings, ranges least and most, the
/// angle and spin in radians, how long it has been going and when it
/// stopped, both in seconds since it started.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticleSystem {
    pub model: Mat4Cols,
    pub color: [f32; 4],
    pub color_end: [f32; 4],
    pub lifetime: [f32; 2],
    pub speed: [f32; 2],
    pub size: [f32; 2],
    pub size_end: f32,
    pub gravity: f32,
    pub drag: f32,
    pub rate: f32,
    pub duration: f32,
    pub time: f32,
    pub shape: u32,
    pub radius: f32,
    pub angle: f32,
    pub spin: f32,
    pub box_size: [f32; 3],
    pub softness: f32,
    pub burst: u32,
    pub slots: u32,
    pub seed: u32,
    pub flags: u32,
    pub stopped: f32,
    pub intensity: f32,
    /// How much of the wind it picks up, and how fast its turbulence stirs
    /// it, in metres a second.
    pub wind: f32,
    pub turbulence: f32,
    /// Size, opacity and speed over life, two keys to a row; colour over
    /// life, a key to a row; and how many keys each has, none for no curve.
    pub size_curve: [[f32; 4]; 4],
    pub opacity_curve: [[f32; 4]; 4],
    pub speed_curve: [[f32; 4]; 4],
    pub gradient: [[f32; 4]; 8],
    pub curve_counts: [u32; 4],
    /// From here on, only a simulated system's (see `particle_sim`). The
    /// world to its Obj's own space, for one simulated there.
    pub to_local: Mat4Cols,
    /// How wide its turbulence's swirls are, in metres.
    pub turbulence_size: f32,
    /// Its first particle in the pool, and how many it has room for.
    pub pool_first: u32,
    pub capacity: u32,
    /// Where in its room the next particle goes: the oldest's place.
    pub head: u32,
    /// This frame's new particles: how many, the first of them a burst as
    /// old as `burst_age` seconds, the rest a stream as old as from
    /// `stream_ages[0]`, the first, to `stream_ages[1]`, the last.
    pub emit_count: u32,
    pub emit_burst: u32,
    pub burst_age: f32,
    /// How many it has sent out in all, which numbers its particles.
    pub emitted: u32,
    pub stream_ages: [f32; 2],
    /// Meeting what stands in its way: how much of its speed into it a
    /// particle keeps, away from it, and how much of its speed along it
    /// it loses, both from 0 to 1.
    pub bounce: f32,
    pub friction: f32,
    /// How far its Obj has moved since last frame, so a stream's particles
    /// set out along its way; and how far the world's origin moved.
    pub moved: [f32; 3],
    /// How much of the life it has left a particle loses each time it
    /// meets something: all of it at 1.
    pub life_lost: f32,
    pub shift: [f32; 3],
    /// How much Force Fields, blasts and what passes by move its particles.
    pub forces: f32,
    /// The texture its particles are drawn with, or `NO_TEXTURE` for the
    /// round Dot; how many pictures it holds across and down; and how much
    /// longer each particle is drawn along its way, in metres for each
    /// metre a second.
    pub texture: u32,
    pub tiles: [u32; 2],
    pub stretch: f32,
    /// Lit from six sides, the second of its two maps (its texture is the
    /// first), or `NO_TEXTURE`.
    pub light_map: u32,
    /// Its trails (see `particles::ParticleTrails`): the tick its trails'
    /// points are kept by, one every `trail_interval` seconds; how many
    /// ticks have gone by since the last step, each a point to keep; and
    /// how far into the tick it is, from 0 to 1.
    pub trail_tick: u32,
    pub trail_new: u32,
    pub trail_part: f32,
    /// How wide a trail is, against its particle.
    pub trail_width: f32,
    pub trail_interval: f32,
    /// The mesh each particle is drawn as, by its place in the mesh table,
    /// and the material it is drawn with, for a system that draws meshes.
    pub mesh: u32,
    pub mesh_material: u32,
    /// The particle graph that moves and draws its particles, by its
    /// number among the project's (`shaders/particle_custom.slang`), or 0;
    /// and the pictures it reads, by their textures, `NO_TEXTURE` for none.
    pub graph: u32,
    pub graph_pictures: [u32; 3],
    /// Drawn as Distortion: how far each particle moves the picture, as a
    /// share of its size, how far it splits colours, its shape's number and
    /// the width of a ring's band or a ripple's waves.
    pub distortion: [f32; 4],
    /// Six-way lighting's heat: how bright the temperature in its light
    /// map's alpha glows, how many keys its Emission ramp has, and the
    /// ramp, a key to a row, `[where, red, green, blue]`.
    pub heat: f32,
    pub heat_keys: u32,
    /// Where its particles' order starts in the view's order list, for a
    /// system whose particles are sorted.
    pub sort_first: u32,
    /// Its texture's motion vectors, playing through its pictures (see
    /// `flipbook_motion`), or `NO_TEXTURE`.
    pub motion: u32,
    pub heat_ramp: [[f32; 4]; 8],
    /// Its sub-emitter: the frame's stepped system it sends out more of,
    /// how many for each event, the event (`ParticleEvent` as a number, 0
    /// for none) and how much of its particle's speed each takes on.
    pub sub_system: u32,
    pub sub_count: u32,
    pub sub_on: u32,
    pub sub_inherit: f32,
    /// Its particles sent out at a place this frame, the last of those it
    /// sends out: where their places start in the frame's list, and how many.
    pub place_first: u32,
    pub place_count: u32,
    /// How far its pictures move along their motion vectors: 1 as far as
    /// the map says.
    pub motion_strength: f32,
    /// Drawn flat, how dark a shadow its particles cast, as a share of how
    /// much they cover.
    pub shadow_density: f32,
    /// The values its particle graph reads for its first properties, as
    /// the system sets them or the graph has them.
    pub graph_values: [[f32; 4]; 8],
}

/// A particle striking what the main view sees, as the step writes it for a
/// system that reports its hits: where, in the world; which of the frame's
/// stepped systems; the way the surface faces; and how fast it was going
/// into it, in metres a second.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticleHit {
    pub position: [f32; 3],
    pub system: u32,
    pub normal: [f32; 3],
    pub speed: f32,
}

/// A simulated particle, as `shaders/particle_sim.slang` keeps it from
/// frame to frame: where it is and how fast it goes, in the world or in its
/// Obj's own space, how old it is and how long it lives, in seconds, none
/// when it has no life; and the number its random numbers come from.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticle {
    pub position: [f32; 3],
    pub age: f32,
    pub velocity: [f32; 3],
    pub life: f32,
    pub seed: u32,
}

/// What a frame's simulation of particles reads besides its systems
/// (`ParticleSim` in `shaders/common.slang`): the time and how long since
/// last frame, how many chunks of the pool it steps, the wind, where the
/// world's middle is, as `GpuFrame::origin`, and the forces on particles.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticleSim {
    pub time: f32,
    pub delta_time: f32,
    pub chunks: u32,
    /// How many of `forces` there are: the frame's blasts and Force Fields.
    pub force_count: u32,
    pub wind: GpuWind,
    pub origin: [f32; 4],
    pub forces: [crate::forces::GpuForce; crate::forces::MAX_FORCES],
    /// The colliders particles that meet the ground bounce off, how many
    /// particles' rays may be written this frame, and 1 when the blocks
    /// round the camera are kept (see `particle_ground`).
    pub collider_count: u32,
    pub ray_room: u32,
    pub has_blocks: u32,
    pub _pad: u32,
    /// The blocks round the camera, a bit each, and where particles' rays
    /// are written for the rays' pass.
    pub blocks: u64,
    pub rays: u64,
    /// The first block kept, from its world's corner, and that corner in
    /// the world, with how large a block is last.
    pub block_corner: [i32; 4],
    pub block_place: [f32; 4],
    pub colliders: [GpuParticleCollider; crate::particle_ground::MAX_COLLIDERS],
    /// Where the next particle of each fed system goes, by its room's first
    /// chunk; what sub-emitters ask for this frame, and how many of those
    /// there is room for.
    pub heads: u64,
    pub spawns: u64,
    pub spawn_room: u32,
    pub _spawn_pad: u32,
    /// Where particles sent out at a place go, a place each (`GpuParticlePlace`).
    pub places: u64,
}

/// Where a particle sent out at a place sets out from, in the world, and
/// the speed it takes on besides its own (`ParticlePlace` in
/// `shaders/common.slang`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticlePlace {
    pub position: [f32; 3],
    pub _pad: u32,
    pub velocity: [f32; 3],
    pub _pad2: u32,
}

/// What a sub-emitter asks for, as the step writes it (`ParticleSpawn` in
/// `shaders/common.slang`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticleSpawn {
    pub position: [f32; 3],
    pub system: u32,
    pub velocity: [f32; 3],
    pub count: u32,
}

impl Default for GpuParticleSim {
    fn default() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}

/// A collider particles that meet the ground bounce off, as
/// `ParticleCollider` in `shaders/common.slang`: its middle, its kind, its
/// turn and how big it is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticleCollider {
    pub centre: [f32; 3],
    pub kind: u32,
    pub turn: [f32; 4],
    pub half: [f32; 3],
    pub _pad: f32,
}

/// A particle that meets the scene by rays, as its step writes it for the
/// rays' pass (`ParticleRay` in `shaders/common.slang`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticleRay {
    pub from: [f32; 3],
    pub particle: u32,
    pub system: u32,
    pub _pad: [u32; 3],
}

/// A line of debug draw (see `voxear_core::debug_draw`), its colour sRGB.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuDebugLine {
    pub from: [f32; 3],
    /// `DEBUG_ON_TOP` and `DEBUG_IN_METRES`.
    pub flags: u32,
    pub to: [f32; 3],
    /// Pixels wide, or 0 for the pass's usual width; or metres wide.
    pub width: f32,
    pub color: [f32; 4],
}

/// A triangle of debug draw's solid shapes, its colour sRGB, as
/// `DebugTriangle` in `shaders/common.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuDebugTriangle {
    pub a: [f32; 3],
    /// `DEBUG_ON_TOP`.
    pub flags: u32,
    pub b: [f32; 3],
    pub _pad: u32,
    pub c: [f32; 3],
    pub _pad2: u32,
    pub color: [f32; 4],
}

/// Drawn over the scene rather than hidden behind it.
pub const DEBUG_ON_TOP: u32 = 1;
/// Its width is in metres, narrowing with distance.
pub const DEBUG_IN_METRES: u32 = 2;

/// `VkDrawIndexedIndirectCommand`.
pub const DRAW_COMMAND_SIZE: u64 = 20;

/// Draw lists the culling pass fills, each as long as the view's draw
/// capacity (`Push::max_draws`), `MAX_INSTANCES` at the most.
pub const LIST_EARLY: u32 = 0;
pub const LIST_LATE: u32 = 1;
pub const LIST_SHADOW: u32 = 2;
/// One list for each local light casting a shadow, drawn into each of its views.
pub const LIST_LOCAL_SHADOW: u32 = LIST_SHADOW + CASCADES as u32;
/// The shadows' two-sided casters, one list beside each sun and lamp list,
/// as those lie: drawn without culling their backs, as the shadow lists cull
/// theirs, and their meshlets without testing their cones.
pub const LIST_TWO_SIDED_SHADOW: u32 = LIST_LOCAL_SHADOW + LOCAL_SHADOW_LIGHTS as u32;
/// The lists with meshlets, which meshlet culling queues for: all but the
/// main view's two-sided lists.
pub const MESHLET_LIST_COUNT: u32 = LIST_TWO_SIDED_SHADOW + CASCADES as u32 + LOCAL_SHADOW_LIGHTS as u32;
/// The main view's two-sided draws, early then late: whole LODs, without
/// meshlet culling, drawn without culling their backs.
pub const LIST_TWO_SIDED: u32 = MESHLET_LIST_COUNT;
pub const LIST_COUNT: u32 = LIST_TWO_SIDED + 2;

/// The two-sided list beside a sun or lamp shadow list.
pub fn two_sided_shadow(list: u32) -> u32 {
    LIST_TWO_SIDED_SHADOW + list - LIST_SHADOW
}

/// The draw count buffer holds each instance list's count at the head of a
/// dispatch's arguments, (count, 1, 1), and a fourth word. With meshlet
/// culling, a list's draws are not written but their meshlets queued: the
/// first word is then how many workgroups the meshlet pass runs for them,
/// which the CPU never reads, and the fourth how many were queued. Each
/// meshlet list's count follows them all.
pub const DRAW_COUNT_STRIDE: u64 = 16;
pub const DRAW_COUNT_SIZE: u64 = LIST_COUNT as u64 * (DRAW_COUNT_STRIDE + 4);

/// Where an instance list's draw count sits in the draw count buffer, in bytes.
pub fn draw_count_offset(list: u32) -> u64 {
    u64::from(list) * DRAW_COUNT_STRIDE
}

/// Where a meshlet list's draw count sits in the draw count buffer, in bytes.
pub fn meshlet_count_offset(list: u32) -> u64 {
    u64::from(LIST_COUNT) * DRAW_COUNT_STRIDE + u64::from(list) * 4
}

/// The draw count buffer as the frame starts: no draws, and the dispatches'
/// other sizes one.
pub fn cleared_draw_counts() -> Vec<u32> {
    let mut words = vec![0; (DRAW_COUNT_SIZE / 4) as usize];
    for list in 0..LIST_COUNT as usize {
        words[list * 4 + 1..list * 4 + 3].fill(1);
    }
    words
}

/// How many meshlets every instance list's draws can turn into, at most,
/// and how many the two-sided casters' can, which lay out the meshlet lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshletCapacity {
    pub all: u32,
    pub two_sided: u32,
}

/// A meshlet list's first entry and how many it holds: the main view's lists
/// hold twice `all`, as a fading instance draws two LODs, each shadow
/// cascade's and local light's holds it once, and each two-sided shadow list
/// `two_sided`. Mirrors `meshletListBase` in the shaders.
pub fn meshlet_list(list: u32, capacity: MeshletCapacity) -> (u64, u32) {
    let (all, two_sided) = (u64::from(capacity.all), u64::from(capacity.two_sided));
    let shadow_lists_end = (4 + u64::from(LIST_TWO_SIDED_SHADOW - LIST_SHADOW)) * all;
    let (base, held) = if list >= LIST_TWO_SIDED_SHADOW {
        (shadow_lists_end + u64::from(list - LIST_TWO_SIDED_SHADOW) * two_sided, two_sided)
    } else if list < LIST_SHADOW {
        (u64::from(list) * 2 * all, 2 * all)
    } else {
        ((4 + u64::from(list - LIST_SHADOW)) * all, all)
    };
    (base, held as u32)
}

/// Entries in all the meshlet lists together.
pub fn meshlet_lists_len(capacity: MeshletCapacity) -> u64 {
    let (all, two_sided) = (u64::from(capacity.all), u64::from(capacity.two_sided));
    (4 + u64::from(LIST_TWO_SIDED_SHADOW - LIST_SHADOW)) * all
        + u64::from(MESHLET_LIST_COUNT - LIST_TWO_SIDED_SHADOW) * two_sided
}

/// Counters the culling pass writes, read back a few frames later.
pub mod stat {
    pub const TESTED: usize = 0;
    pub const FRUSTUM_CULLED: usize = 1;
    pub const OCCLUSION_CULLED: usize = 2;
    pub const DRAWN_EARLY: usize = 3;
    pub const DRAWN_LATE: usize = 4;
    /// One counter per LOD, for the main view.
    pub const LOD: usize = 5;
    pub const SHADOW_DRAWS: usize = LOD + crate::lod::MAX_LODS;
    /// Draws made for the outgoing LOD of an instance that is fading.
    pub const FADE_DRAWS: usize = SHADOW_DRAWS + 1;
    pub const CLUSTER_MAX_LIGHTS: usize = FADE_DRAWS + 1;
    pub const CLUSTER_LIGHT_LINKS: usize = CLUSTER_MAX_LIGHTS + 1;
    /// Meshlets of the main view's draws, as the meshlet pass culled them,
    /// and those drawn into the shadows.
    pub const MESHLETS_TESTED: usize = CLUSTER_LIGHT_LINKS + 1;
    pub const MESHLETS_FRUSTUM_CULLED: usize = MESHLETS_TESTED + 1;
    pub const MESHLETS_CONE_CULLED: usize = MESHLETS_FRUSTUM_CULLED + 1;
    pub const MESHLETS_OCCLUSION_CULLED: usize = MESHLETS_CONE_CULLED + 1;
    pub const MESHLETS_DRAWN: usize = MESHLETS_OCCLUSION_CULLED + 1;
    pub const MESHLETS_SHADOW_DRAWN: usize = MESHLETS_DRAWN + 1;
    /// Pieces of displaced surfaces drawn, and those that did not fit.
    pub const DICED_PATCHES: usize = MESHLETS_SHADOW_DRAWN + 1;
    pub const DICE_OVERFLOW: usize = DICED_PATCHES + 1;
    /// A Foliage's plants the main view drew, one counter per LOD, those
    /// drawn as impostors, and their shadow draws.
    pub const PLANT_LOD: usize = DICE_OVERFLOW + 1;
    pub const PLANT_IMPOSTORS: usize = PLANT_LOD + crate::lod::MAX_LODS;
    pub const PLANT_SHADOW_DRAWS: usize = PLANT_IMPOSTORS + 1;
    /// Worlds of blocks' draws of chunks past those near the camera, and
    /// their triangles, that the late cull found hidden.
    pub const BLOCK_DRAWS_HIDDEN: usize = PLANT_SHADOW_DRAWS + 1;
    pub const BLOCK_TRIANGLES_HIDDEN: usize = BLOCK_DRAWS_HIDDEN + 1;
    pub const COUNT: usize = BLOCK_TRIANGLES_HIDDEN + 1;
}

/// The frame and buffer pointers every shader reads, plus per-pass parameters.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Push {
    pub frame: u64,
    pub buffers: u64,
    pub texture: u32,
    pub max_draws: u32,
    /// Which draw list to fill or draw.
    pub list: u32,
    /// A storage image to write.
    pub output: u32,
    pub size: [u32; 2],
    /// A mip level to read.
    pub level: u32,
    /// `DRAWS_INSTANCES` or `DRAWS_MESHLETS`, for a draw pass.
    pub source: u32,
    /// Textures a post pass reads.
    pub textures: [u32; 4],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_shaders() {
        assert_eq!(size_of::<GpuMesh>(), 32 + 24 * MAX_LODS);
        assert_eq!(size_of::<GpuDistortion>(), 80);
        assert_eq!(size_of::<GpuMeshlet>(), 48);
        assert_eq!(size_of::<GpuMaterial>(), 112);
        // Three matrices, ids and flags, then where its LODs end.
        assert_eq!(size_of::<GpuInstance>(), 192 + 32 + 16 + 16 + 16 + 16 + 16);
        assert_eq!(size_of::<GpuLight>(), 96);
        // Two matrices, six planes, nine 16-byte rows, the cascades, then the
        // view matrix and three rows of clustering and timing.
        let cascades = CASCADES * (64 + 96 + 8);
        let motion = 64 * 2 + 16;
        let post = 16 * 28 + 16 * crate::looks::LOOK_VALUES;
        // The meshlet capacities and flags, the glass shadow's two words, and the two-sided capacity padded out.
        let meshlets = 16 + 16;
        let lighting = 16 * 4 + 16 * 6 + 16 + size_of::<GpuClouds>() + 16;
        assert_eq!(size_of::<GpuClouds>(), 112);
        let ddgi = size_of::<GpuDdgi>();
        // Four seasons' colours and looks, then the dry colour and two rows of settings.
        let seasons = 16 * 4 * 2 + 16 + 32;
        // Each view's matrix, each list's light, then the atlases, count and kept slots.
        let local_shadows = 64 * LOCAL_SHADOW_VIEWS + 16 * LOCAL_SHADOW_LIGHTS + 16;
        // Each Track Maker's path and size, then the map's corners and four words, then the far map's.
        let tracks = 32 * crate::tracks::MAX_TRACK_MAKERS + 32 + 32;
        assert_eq!(size_of::<crate::tracks::GpuTracks>(), tracks);
        assert_eq!(size_of::<GpuLocalShadows>(), local_shadows);
        // The sun's space and the pool's words, then each level's origin and planes, then each page drawn.
        let vsm =
            48 + 32 + 16 + 16 * crate::vsm::LEVELS * 13 + 16 * (crate::vsm::PAGES_A_FRAME + crate::vsm::MOVING_SLOTS);
        assert_eq!(size_of::<GpuVirtualShadows>(), vsm);
        let lamp_vsm = 32 + 16 * LOCAL_SHADOW_LIGHTS + 16 * crate::lamp_vsm::PAGES_A_FRAME;
        assert_eq!(size_of::<GpuLampShadows>(), lamp_vsm);
        // Each body that stirs the water, the flow two cells a row, then five rows of words.
        let trails = 64 * crate::water_trails::MAX_STIRS + 8 * crate::water_trails::FLOW_CELLS.pow(2) + 16 * 5;
        assert_eq!(size_of::<crate::water_trails::GpuTrails>(), trails);
        assert_eq!(LOCAL_SHADOW_ATLAS, [4096, 3072], "as LOCAL_SHADOW_ATLAS in the shaders");
        assert_eq!(
            size_of::<GpuFrame>(),
            64 * 2 + 96 + 16 * 9 + cascades + 64 + 16 * 3 + motion + post + meshlets + lighting + ddgi + 16 + 32 + 16 * MAX_PUSHERS + 4 * MAX_PUSHERS + 32 + seasons + local_shadows + 352 + tracks + 16 + size_of::<crate::sea::GpuSea>() + 16 + size_of::<GpuBake>()
                + vsm
                + lamp_vsm
                + trails
                + 192
                + 16
                + 64
                + size_of::<GpuFarShading>() * 2
        );
        assert_eq!(size_of::<GpuFarShading>(), 64 + 96 + 16 * 4);
        assert_eq!(size_of::<GpuCull>(), 192);
        assert_eq!(size_of::<GpuBake>(), 32 + 8 + 16 + 16);
        assert_eq!(size_of::<GpuOcean>(), 352);
        assert_eq!(size_of::<GpuStreamPoint>(), 48);
        assert_eq!(size_of::<GpuWaterBody>(), 208);
        assert_eq!(size_of::<GpuDdgi>(), 48 * DDGI_CASCADES + 32 + 48);
        assert_eq!(size_of::<GpuLighting>(), lighting);
        assert_eq!(size_of::<GpuPost>(), post);
        assert_eq!(size_of::<GpuBuffers>(), 103 * 8);
        assert_eq!(size_of::<GpuDecal>(), 176);
        assert_eq!(size_of::<GpuFarLight>(), 48);
        assert_eq!(size_of::<GpuPlant>(), 32);
        assert_eq!(size_of::<GpuPlantKind>(), 64 + 32 + 16);
        assert_eq!(size_of::<GpuPlantJob>(), 32);
        assert_eq!(size_of::<GpuPlantHeader>(), 32);
        assert_eq!(size_of::<GpuBakedInstance>(), 32 + 16 * 7);
        assert_eq!(size_of::<GpuBakeJob>(), 6 * 8 + 32);
        assert_eq!(size_of::<GpuReflectionProbe>(), 96);
        assert_eq!(size_of::<GpuParticleHit>(), 32);
        // Its corner and block size, three addresses, four words, its small cubes' count and depth, its sea's top,
        // then its motions' and moving blocks' addresses and how many of each, how it is turned, its far tints'
        // corner, and where its rings fade into each other: their clock and coarsest level, its fades' address, and
        // their place, reach and band; then its blocks' light's colour and its quads' light's address, and two words.
        assert_eq!(size_of::<crate::blocks::GpuBlockWorld>(), 16 + 24 + 16 + 8 + 8 + 16 + 8 + 16 + 16 + 16 + 32 + 32);
        // The light round the camera: its first block and whether it has one, its corner and block size, its colour.
        assert_eq!(size_of::<crate::blocks::GpuLightVolume>(), 16 + 16 + 16);
        assert_eq!(size_of::<GpuUiPanel>(), 48);
        assert_eq!(size_of::<GpuSmoke>(), 96);
        assert_eq!(size_of::<GpuMist>(), 64);
        assert_eq!(
            size_of::<GpuParticleSystem>(),
            64 + 16 * 9 + 64 * 3 + 128 + 16 + 64 + 16 * 10 + 16 + 128 + 16 + 16 + 128
        );
        assert_eq!(size_of::<GpuParticle>(), 36);
        assert_eq!(
            size_of::<GpuParticleSim>(),
            16 + 32 + 16 + 48 * crate::forces::MAX_FORCES + 16 + 16 + 32 + 48 * crate::particle_ground::MAX_COLLIDERS + 32
        );
        assert_eq!(size_of::<GpuParticleRay>(), 32);
        assert_eq!(size_of::<GpuParticleSpawn>(), 32);
        assert_eq!(size_of::<GpuParticlePlace>(), 32);
        assert_eq!(size_of::<GpuDebugLine>(), 48);
        assert_eq!(size_of::<GpuDebugTriangle>(), 64);
        assert_eq!(size_of::<GpuPrintGhost>(), 128);
        assert_eq!(size_of::<GpuGhostFace>(), 16);
        assert!(size_of::<Push>() as u32 <= voxear_rhi::PUSH_CONSTANT_SIZE);
    }

    #[test]
    fn meshlet_lists_lie_end_to_end() {
        let capacity = MeshletCapacity { all: 100, two_sided: 7 };
        let mut next = 0;
        for list in 0..MESHLET_LIST_COUNT {
            let (base, held) = meshlet_list(list, capacity);
            assert_eq!(base, next, "list {list} starts where the one before ends");
            let expected = match list {
                _ if list < LIST_SHADOW => 200,
                _ if list < LIST_TWO_SIDED_SHADOW => 100,
                _ => 7,
            };
            assert_eq!(held, expected);
            next += u64::from(held);
        }
        assert_eq!(next, meshlet_lists_len(capacity));
        let counts = cleared_draw_counts();
        assert_eq!(counts.len() as u64 * 4, DRAW_COUNT_SIZE);
        assert_eq!(&counts[4..8], [0, 1, 1, 0], "each list's dispatch is (count, 1, 1)");
        assert_eq!(meshlet_count_offset(0), LIST_COUNT as u64 * 16);
        assert!(counts[(meshlet_count_offset(0) / 4) as usize..].iter().all(|&count| count == 0));
    }
}
