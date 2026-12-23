// Types and bindings shared by every shader. Each struct mirrors one in
// crates/voxear_render/src/gpu.rs under scalar layout; change both together.
// Matrices are stored as four columns and applied with `transform`, so there
// is never any doubt about row or column order.

#pragma once

#include "shader_pack_frame.slang"
#include "horizon.slang"

[[vk::binding(0, 0)]] Texture2D textures[];
[[vk::binding(1, 0)]] SamplerState samplers[];
[[vk::binding(2, 0)]] [[vk::image_format("r32f")]] RWTexture2D<float> storageImagesR32f[];
// The same storage images, for those of four half floats, as the GI probes'.
[[vk::binding(2, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> storageImagesRgba16f[];
[[vk::binding(3, 0)]] SamplerComparisonState comparisonSamplers[];
// The same textures, for those that are arrays of cube maps, as the reflection probes'.
[[vk::binding(0, 0)]] TextureCubeArray cubeArrays[];
// The same storage images, for one mip of an array of cube maps, its faces as layers.
[[vk::binding(2, 0)]] [[vk::image_format("rgba16f")]] RWTexture2DArray<float4> storageArraysRgba16f[];

static const uint SAMPLER_LINEAR_REPEAT = 0;
static const uint SAMPLER_LINEAR_CLAMP = 1;
static const uint SAMPLER_NEAREST_CLAMP = 2;
static const uint SAMPLER_MIN_REDUCTION = 3;
static const uint SAMPLER_ANISOTROPIC_CLAMP = 4;
static const uint COMPARISON_SAMPLER_SHADOW = 0;

static const uint NO_TEXTURE = 0xFFFFFFFF;
static const uint MAX_LODS = 6;
static const uint CASCADES = 4;

static const uint LIST_EARLY = 0;
static const uint LIST_LATE = 1;
static const uint LIST_SHADOW = 2;
// One list for each local light casting a shadow, drawn into each of its views.
static const uint LIST_LOCAL_SHADOW = LIST_SHADOW + CASCADES;
static const uint LOCAL_SHADOW_LIGHTS = 8;
// The shadows' two-sided casters, one list beside each sun and lamp list, as those lie: drawn without culling their
// backs, as the shadow lists cull theirs, and their meshlets without testing their cones.
static const uint LIST_TWO_SIDED_SHADOW = LIST_LOCAL_SHADOW + LOCAL_SHADOW_LIGHTS;
// The lists with meshlets: all but the main view's two-sided lists.
static const uint MESHLET_LIST_COUNT = LIST_TWO_SIDED_SHADOW + CASCADES + LOCAL_SHADOW_LIGHTS;
// The main view's two-sided draws, early then late: whole LODs, drawn
// without culling their backs.
static const uint LIST_TWO_SIDED = MESHLET_LIST_COUNT;
static const uint LIST_COUNT = LIST_TWO_SIDED + 2;

// The two-sided list beside a shadow list, and the shadow list a two-sided one lies beside.
uint twoSidedShadow(uint list)
{
    return LIST_TWO_SIDED_SHADOW + list - LIST_SHADOW;
}

uint shadowListOf(uint list)
{
    return list >= LIST_TWO_SIDED_SHADOW && list < MESHLET_LIST_COUNT ? LIST_SHADOW + list - LIST_TWO_SIDED_SHADOW : list;
}

// Each instance list's draw count heads a dispatch's arguments (count, 1, 1).
// With meshlet culling the list's draws are not written: its meshlets are
// queued instead, and the first word is how many workgroups the meshlet pass
// runs for them, without the CPU reading it back, and the fourth how many
// were queued. Each meshlet list's count follows them all.
static const uint DRAW_COUNT_STRIDE = 4;

uint drawCountIndex(uint list)
{
    return list * DRAW_COUNT_STRIDE;
}

uint queuedCountIndex(uint list)
{
    return list * DRAW_COUNT_STRIDE + 3;
}

uint meshletCountIndex(uint list)
{
    return LIST_COUNT * DRAW_COUNT_STRIDE + list;
}

// Meshlet lists, one after another: the main view's two hold two draws'
// meshlets for each instance, since a fading instance draws two LODs; each
// shadow cascade's and local light's holds one; then each two-sided shadow
// list holds the two-sided casters' once. `capacity` is the most meshlets every
// instance's draw could turn into together, worked out on the CPU, and
// `twoSided` the most the two-sided casters' could.
uint meshletListBase(uint list, uint capacity, uint twoSided)
{
    if (list >= LIST_TWO_SIDED_SHADOW)
    {
        return (4 + LIST_TWO_SIDED_SHADOW - LIST_SHADOW) * capacity + (list - LIST_TWO_SIDED_SHADOW) * twoSided;
    }
    return list < LIST_SHADOW ? list * 2 * capacity : (4 + list - LIST_SHADOW) * capacity;
}

uint meshletListCapacity(uint list, uint capacity, uint twoSided)
{
    return list >= LIST_TWO_SIDED_SHADOW ? twoSided : list < LIST_SHADOW ? 2 * capacity : capacity;
}

static const uint STAT_TESTED = 0;
static const uint STAT_FRUSTUM_CULLED = 1;
static const uint STAT_OCCLUSION_CULLED = 2;
static const uint STAT_DRAWN_EARLY = 3;
static const uint STAT_DRAWN_LATE = 4;
static const uint STAT_LOD = 5;
static const uint STAT_SHADOW_DRAWS = STAT_LOD + MAX_LODS;
static const uint STAT_FADE_DRAWS = STAT_SHADOW_DRAWS + 1;
static const uint STAT_CLUSTER_MAX_LIGHTS = STAT_FADE_DRAWS + 1;
static const uint STAT_CLUSTER_LIGHT_LINKS = STAT_CLUSTER_MAX_LIGHTS + 1;
static const uint STAT_MESHLETS_TESTED = STAT_CLUSTER_LIGHT_LINKS + 1;
static const uint STAT_MESHLETS_FRUSTUM_CULLED = STAT_MESHLETS_TESTED + 1;
static const uint STAT_MESHLETS_CONE_CULLED = STAT_MESHLETS_FRUSTUM_CULLED + 1;
static const uint STAT_MESHLETS_OCCLUSION_CULLED = STAT_MESHLETS_CONE_CULLED + 1;
static const uint STAT_MESHLETS_DRAWN = STAT_MESHLETS_OCCLUSION_CULLED + 1;
static const uint STAT_MESHLETS_SHADOW_DRAWN = STAT_MESHLETS_DRAWN + 1;
static const uint STAT_DICED_PATCHES = STAT_MESHLETS_SHADOW_DRAWN + 1;
static const uint STAT_DICE_OVERFLOW = STAT_DICED_PATCHES + 1;
// A Foliage's plants the main view drew, by LOD, those drawn as impostors, and their shadow draws.
static const uint STAT_PLANT_LOD = STAT_DICE_OVERFLOW + 1;
static const uint STAT_PLANT_IMPOSTORS = STAT_PLANT_LOD + MAX_LODS;
static const uint STAT_PLANT_SHADOW_DRAWS = STAT_PLANT_IMPOSTORS + 1;
// Worlds of blocks' late draws, and their triangles, found hidden (blockCullMain in cull.slang).
static const uint STAT_BLOCK_DRAWS_HIDDEN = STAT_PLANT_SHADOW_DRAWS + 1;
static const uint STAT_BLOCK_TRIANGLES_HIDDEN = STAT_BLOCK_DRAWS_HIDDEN + 1;

static const uint DEBUG_VIEW_NONE = 0;
static const uint DEBUG_VIEW_LOD = 1;
static const uint DEBUG_VIEW_CASCADES = 2;
static const uint DEBUG_VIEW_LIGHT_COMPLEXITY = 3;
static const uint DEBUG_VIEW_NORMALS = 4;
static const uint DEBUG_VIEW_UNLIT = 5;
static const uint DEBUG_VIEW_WIREFRAME = 6;
static const uint DEBUG_VIEW_LIT_WIREFRAME = 7;
static const uint DEBUG_VIEW_MESHLETS = 8;
static const uint DEBUG_VIEW_AMBIENT_OCCLUSION = 9;
static const uint DEBUG_VIEW_GLOBAL_ILLUMINATION = 10;
// Each lightmapped surface's lightmap texels, as a checker, tinted by its Obj's scale; grey where light probes light it.
static const uint DEBUG_VIEW_LIGHTMAP_DENSITY = 11;

// Frame.meshletFlags: back-facing meshlets are culled; surviving meshlets
// side by side are drawn together; draws are culled meshlet by meshlet.
static const uint MESHLET_CONES = 1;
static const uint MESHLET_RUNS = 2;
static const uint MESHLET_CULLING = 4;

// Meshlets the meshlet pass, and a task shader, take at a time.
static const uint MESHLET_ROUND = 32;
// The most vertices and triangles a meshlet has (see src/meshlets.rs).
static const uint MESHLET_VERTICES = 64;
static const uint MESHLET_TRIANGLES = 124;

// Push.source: which lists a draw pass reads. With mesh shaders, DRAWS_AGAIN
// draws the meshlet lists a second time, as the lit wireframe's edges or a
// shadow list's later pages, without counting them in the stats again, and
// DRAWS_MOVING draws a page of what moves round a virtual shadow, counting
// its list as the moving cull does.
static const uint DRAWS_INSTANCES = 0;
static const uint DRAWS_MESHLETS = 1;
static const uint DRAWS_AGAIN = 2;
static const uint DRAWS_MOVING = 3;

// A draw's instance index, with its LOD and fade role packed in the top byte.
static const uint DRAW_INSTANCE_MASK = 0xFFFFFF;
static const uint DRAW_LOD_SHIFT = 24;
static const uint DRAW_FADING_IN = 1u << 28;
static const uint DRAW_FADING_OUT = 1u << 29;

static const float PI = 3.14159265359;

struct Mat4
{
    float4 c0;
    float4 c1;
    float4 c2;
    float4 c3;
};

float4 transform(Mat4 m, float4 v)
{
    return m.c0 * v.x + m.c1 * v.y + m.c2 * v.z + m.c3 * v.w;
}

struct Vertex
{
    float3 position;
    float3 normal;
    float2 uv;
    float4 tangent;
    // How the wind moves it, a byte each: leaf flutter, its own phase, branch sway (wind.slang).
    uint wind;
};

struct MeshLod
{
    uint indexOffset;
    uint indexCount;
    float error;
    // Its meshlets in the meshlet table, which hold its indices in turn.
    uint meshletOffset;
    uint meshletCount;
    // How far, in mesh space, its UVs run over a whole picture, typically; 0 when not known.
    float uvSpan;
};

struct Mesh
{
    uint vertexOffset;
    uint lodCount;
    // Where its meshlets' vertices and triangles start.
    uint meshletVertexOffset;
    uint meshletTriangleOffset;
    float3 center;
    float radius;
    MeshLod lods[MAX_LODS];
};

// Up to 124 of a LOD's triangles, in mesh space. Its normals lie within the
// cone around coneAxis whose half-angle has the cosine coneCutoff (1 when no
// viewpoint sees only their backs).
struct Meshlet
{
    float3 center;
    float radius;
    float3 coneAxis;
    float coneCutoff;
    // From its LOD's first index.
    uint firstIndex;
    // From its mesh's meshlet vertices and triangles.
    uint vertexOffset;
    uint triangleOffset;
    // Vertex count in the low byte, triangle count above.
    uint counts;
};

static const uint MATERIAL_NORMAL_MAP = 1;
// Lit as leaves are: wrapped, through the leaf, and with a rim (shading.slang's foliageLight).
static const uint MATERIAL_FOLIAGE = 2;
// Glass, drawn after the opaque scene over what lies behind it (glass.slang).
static const uint MATERIAL_GLASS = 4;
// Leaves that stay as made through the seasons (seasons.slang).
static const uint MATERIAL_LEAVES_STAY = 16;
// Its emissive texture's alpha picks a group of colours that glow alike, each group's motion and speed in its
// properties (glow.slang's materialEmission), as a box model's glowing colours are.
static const uint MATERIAL_GLOW_GROUPS = 8;
// How its glow moves, in two bits: 0 steady, 1 pulse, 2 breathe, 3 flicker (glow.slang).
static const uint MATERIAL_GLOW_SHIFT = 5;
// A plant's impostor, its base colour and normal textures its atlas (impostor.slang).
static const uint MATERIAL_IMPOSTOR = 128;
static const uint MATERIAL_DISPLACED = 256;
// Its base colour's pixels drawn sharp, each a square of one colour (baseColorUv).
static const uint MATERIAL_PIXELS = 512;
// Its pictures are the five tiles of a block's face that joins those beside it (blocks.slang).
static const uint MATERIAL_CONNECTED = 1024;
// Drawn from both sides, its back lit as a front is, in the two-sided lists.
static const uint MATERIAL_TWO_SIDED = 2048;

struct Material
{
    float4 baseColor;
    float3 emissive;
    float metallic;
    float roughness;
    uint baseColorTexture;
    uint metallicRoughnessTexture;
    uint normalTexture;
    uint emissiveTexture;
    uint flags;
    float normalScale;
    float alphaCutoff;
    // Glass's index of refraction.
    float ior;
    // How much plants drawn with it bend in the wind, and their leaves flutter (wind.slang).
    float windBend;
    float windFlutter;
    // How many times a second its glow goes round, when it moves (glow.slang).
    float glowSpeed;
    // Its custom shader's number, or STANDARD_SHADER; its properties are
    // MATERIAL_PROPERTIES float4s of Buffers' materialProperties.
    uint shader;
    // How far its custom shader's vertex function may move a vertex, in
    // metres, which culling allows for.
    float maxOffset;
    // A displaced material's height map, how far in metres it moves the
    // surface from lowest to highest, and how many pixels a diced edge spans (dice.slang).
    uint heightTexture;
    float displacement;
    float detail;
    // How many metres up from where it meets a terrain a model drawn with it blends into the ground (shading.slang).
    float groundBlend;
    // The acoustic preset sound rays hear it as, plus one; 0 to guess from its look (sound_rays.slang).
    uint acoustic;
    // The picture saying which of an instance's tints fall where, plus one; 0 for none (instanceTint).
    uint tintMask;
};

static const uint STANDARD_SHADER = 0;
static const uint MATERIAL_PROPERTIES = 16;
// How many float4s of global values scripts can set for every custom shader to read (Buffers' shaderGlobals).
static const uint SHADER_GLOBALS = 64;

struct Instance
{
    Mat4 model;
    Mat4 prevModel;
    float4 normal0;
    float4 normal1;
    float4 normal2;
    uint mesh;
    uint material;
    uint flags;
    float lodBias;
    // With INSTANCE_LOD_SCREEN, the share of the screen's height each LOD shows down to.
    float4 lodScreen0;
    float4 lodScreen1;
    // From how far from the camera it fades out, by dithering, and how far it is gone; y 0 for never.
    // z: a plant's tint, RGBA8 in its bits, 0 for none. w: one less than how much its Obj turns its glow up, 0 as
    // made (glow.slang's instanceGlow).
    float4 fade;
    // A skinned instance's posed vertices, this frame's and last frame's starts plus one; 0 for a rigid one.
    uint posed;
    uint posedBefore;
    // How far its pose may reach past its mesh's bounds, in metres.
    float reach;
    // For a chunk of blocks, the acoustic preset sound rays hear it as, plus one; 0 for its material's.
    uint acoustic;
    // Its baked light in Buffers' bakedInstances, plus one; 0 for none (lightmaps.slang).
    uint baked;
    // The tints its Obj lays over its model, each sRGB RGBA8 in its bits, 0 for none (instanceTint).
    uint3 tints;
    // For an instance posed by its bones where it is drawn, where its bones' matrices start in Buffers'
    // skinMatrices this frame and in skinMatricesBefore last frame, each plus one, 0 for none; where its mesh's
    // skin starts in skins; and its flags: INSTANCE_BONES_WEIGHED where its vertices are weighed between up to four
    // bones rather than each bound whole to one, as a box model's are; INSTANCE_BONES_BAKED where its matrices this
    // frame are in bakedMatrices (src/baked_clips.rs), INSTANCE_BONES_BAKED_BEFORE where last frame's were;
    // INSTANCE_BONES_SHAPED where it wears blend shapes (wearShapes), INSTANCE_BONES_SHAPED_BEFORE where it did then.
    uint bones;
    uint bonesBefore;
    uint skin;
    uint bonesFlags;
    // Four numbers its Obj gives its material's custom shader (SurfaceInput.custom, VertexInput.custom).
    float4 custom;
};

// An instance whose place in the list another Obj held last frame.
static const uint INSTANCE_NEW = 1;
// Where an instance's forced LOD, plus one, sits in its flags.
static const uint INSTANCE_LOD_SHIFT = 8;
// An instance whose LODs switch by how much of the screen it covers, at its lodScreen.
static const uint INSTANCE_LOD_SCREEN = 2;
// An instance that casts no shadow, as grass far from the camera.
static const uint INSTANCE_NO_SHADOW = 4;
// A plant's impostor, its quad turned to the camera (impostor.slang).
static const uint INSTANCE_IMPOSTOR = 16;
// A plant's voxel impostor, its cubes walked per pixel (plant_voxels.slang); culling passes it over.
static const uint INSTANCE_VOXEL_IMPOSTOR = 8;
// Only rays see it: a terrain's coarse mesh for the GI (src/terrain.rs).
static const uint INSTANCE_RAYS_ONLY = 32;
// In a mesh for rays alone, a vertex's wind word with this bit is the material its triangles take (src/mesh.rs).
static const uint PROXY_MATERIAL = 0x80000000u;
// A mesh for rays alone, some of whose corners name a material cut out from its pictures (src/gpu.rs): rays pass
// through it where the picture is clear.
static const uint INSTANCE_CUT_PROXY = 131072;
// Stood still long enough for local lights to keep its shadow (src/shadow_cache.rs).
static const uint INSTANCE_STILL = 64;
// While a lightmap bake traces the scene, an instance that neither shades nor bounces light in it (src/lightmaps.rs).
static const uint INSTANCE_NO_BAKE_CAST = 128;
// Moves, as the sun's virtual shadow maps see it: drawn over the still part of the pages it is in, each frame.
static const uint INSTANCE_MOVING = 65536;

static const uint LIGHT_POINT = 0;
static const uint LIGHT_SPOT = 1;
static const uint LIGHT_RECTANGLE = 2;
static const uint LIGHT_DISC = 3;
static const uint LIGHT_TUBE = 4;

// A local light; mirrors GpuLight in src/gpu.rs. Area lights shine from one
// face along `direction`; a tube lies along `right`.
struct Light
{
    float3 position;
    float range;
    float3 color;
    uint kind;
    float3 direction;
    float cosOuter;
    float3 right;
    float cosInner;
    // Half width and height; a disc's radius twice; a tube's half length and radius.
    float2 size;
    uint cookie;
    uint profile;
    // Its first view in the local shadow atlas, or NO_SHADOW: a spot light's one, or a cube's six faces.
    uint shadow;
    // Where its shadow's views start and end, in metres from it.
    float shadowNear;
    float shadowFar;
    // How far its shape reaches round its middle, which softens its shadow's edge; 0 for a hard one.
    float shadowRadius;
};

static const uint NO_SHADOW = 0xFFFFFFFF;

// Local lights' shadows; mirrors GpuLocalShadows in src/gpu.rs. Views are
// LOCAL_SHADOW_TILE square, LOCAL_SHADOW_COLUMNS to a row of the atlas,
// which is LOCAL_SHADOW_ATLAS at the most: as many rows tall as its
// lights' views take, so it is read by its own size.
static const uint LOCAL_SHADOW_VIEWS = 48;
// Each light's slot: a cube's six views, a spot light's in the first.
static const uint LOCAL_SHADOW_SLOT_VIEWS = 6;
static const uint LOCAL_SHADOW_TILE = 512;
static const uint LOCAL_SHADOW_COLUMNS = 8;
static const uint2 LOCAL_SHADOW_ATLAS = uint2(4096, 3072);
// The glass shadow atlas (src/glass.rs): the sun's cascades in its top
// GLASS_SUN_SIZE square, laid out as the shadow atlas lays them, and the
// local lights' views under it, each GLASS_LOCAL_TILE square, as the local
// shadow atlas lays them.
static const uint2 GLASS_SHADOW_ATLAS = uint2(1024, 1792);
static const uint GLASS_SUN_SIZE = 1024;
static const uint GLASS_LOCAL_TILE = 128;
// The sea (src/ocean.rs, GpuOcean): its cascades' tiles in metres, their images (each point's movement and
// how it folds; its slopes and their squares; last frame's movement), its colours, linear, and how fast each
// colour is lost through it, a metre; its level, how sharp its crests are, how high its waves run (their
// significant height) and the time its waves are at, which repeats.
struct Ocean
{
    // Each cascade's tile, in metres, and its images (OCEAN_CASCADES of them, src/ocean.rs's CASCADES).
    float sizes[6];
    uint displacement[6];
    uint slopes[6];
    uint previous[6];
    float3 deep;
    float level;
    float3 scatter;
    float foam;
    float3 absorb;
    float choppiness;
    float waveHeight;
    uint enabled;
    float time;
    // How many Pools, then Dry Areas, Buffers::waterBodies holds; its Streams come between them.
    uint pools;
    uint dries;
    // The foam round the camera (water.slang's oceanFoamMain), and where its first texel's corner is.
    uint foamTexture;
    float2 foamOrigin;
    uint streams;
    // The sea floor round the camera (water.slang's floorVertex): its depth image, and each slice's corner, size and
    // whether it is drawn.
    uint floorTexture;
    // The tiling pattern foam is made of (water.slang's foamPatternMain).
    uint foamPattern;
    // Which way the wind blows, as an angle from +x towards +z, in radians.
    float wind;
    float4 floor[4];
    // How deep the sea is round each texel of the sea floor, blurred (water.slang's floorDepthMain), and which of its
    // costlier looks are on (src/ocean.rs's features).
    uint floorDepth;
    uint features;
    // Where the Dry Areas shaped as meshes start and end along each pixel's view (water.slang's dryMeshFragment), or
    // NO_TEXTURE.
    uint dryMask;
    // How much higher every wave is than its spectrum (src/ocean.rs's SeaState::scale).
    float waveScale;
    // The sunlight the waves focus and spread under them, round the camera (water.slang's causticsMain), and where
    // its first texel's corner is.
    uint caustics;
    float2 causticOrigin;
    // How wet the lens is, and where the waterline crosses each column of the screen (water.slang's
    // lensWetnessMain).
    uint waterline;
    // How far into its tile each cascade's waves start, along x and z, as shares of the tile: where the world's
    // middle is from the level's (src/gpu.rs's GpuOcean::phases), so the sea is the same when it moves.
    float2 phases[6];
    // The colour worlds of blocks' water is drawn in where a look pack sets one, with 1 after it; all 0 for each
    // block's own (src/looks.rs's WaterLook::block_water).
    float4 blockWater;
};

// A place along a Stream (src/gpu.rs, GpuStreamPoint): its surface in the middle, which way it runs, how wide it is,
// how fast it flows and how much it foams.
struct StreamPoint
{
    float3 position;
    float width;
    float3 tangent;
    float speed;
    float foam;
    // How long what flows there has taken to come from the Stream's start, in seconds.
    float age;
    // How far into its mouth it is, where it runs into the sea or a Pool, and how high that water stands
    // (src/water_bodies.rs's run_into).
    float mouth;
    float meets;
};

// A Pool or a Dry Area (src/water_bodies.rs, GpuWaterBody): where it is, a Pool's footprint (x, z) or a Dry
// Area's size, its kind (WATER_POOL, WATER_DRY, WATER_STREAM), a Pool's colours, waves and liquid, a Dry Area's
// shape. A Stream's points are world-space, so its matrices are the identity; its depth is size.y, and its first
// point in Buffers::streamPoints is in shape.
static const uint WATER_POOL = 1;
static const uint WATER_DRY = 2;
static const uint WATER_STREAM = 3;
// A Sphere or Box Wind Zone, kept among the Dry Areas: the sea's short waves inside it as rough as `waves` says,
// fading out over lava.x metres outside it (src/wind.rs).
static const uint WATER_WIND = 4;
// A world of blocks' water round the camera, among the Pools (src/water_bodies.rs): what is under it and its waterline
// are found as a Pool's, but it has no surface or walls of its own, and the sea runs on over it.
static const uint WATER_BLOCKS = 5;
// What fills a Pool or a Stream (Liquid in src/water_bodies.rs).
static const uint LIQUID_WATER = 0;
static const uint LIQUID_LAVA = 1;
static const uint DRY_BOX = 0;
static const uint DRY_SPHERE = 1;
static const uint DRY_CAPSULE = 2;
static const uint DRY_MESH = 3;
struct WaterBody
{
    Mat4 toWorld;
    Mat4 toLocal;
    float3 size;
    uint kind;
    float3 deep;
    uint shape;
    float3 scatter;
    float waves;
    float3 absorb;
    uint liquid;
    // Lava's: how many seconds it takes to crust over (x), and how brightly it glows (y).
    float4 lava;
};

struct LocalShadows
{
    Mat4 viewProj[LOCAL_SHADOW_VIEWS];
    // Each shadow list's light, and how far its shadow reaches.
    float4 casters[LOCAL_SHADOW_LIGHTS];
    uint texture;
    uint count;
    // The atlas of what stands still (src/shadow_cache.rs), or NO_TEXTURE.
    uint cache;
    // The slots whose still part is kept there, a bit each, and above KEPT_MOVING_SHIFT those with moving blocks.
    uint cached;
};

static const uint KEPT_MOVING_SHIFT = 8;

// Post-processing settings; mirrors GpuPost in src/gpu.rs.
// How many properties a look shader's values hold (src/looks.rs's LOOK_VALUES).
static const uint LOOK_VALUES = 8;

struct Post
{
    float bloomIntensity;
    float sharpness;
    float taaHistory;
    float chromaticAberration;
    float exposureCompensation;
    float exposureMin;
    float exposureMax;
    uint autoExposure;
    float exposureSpeedUp;
    float exposureSpeedDown;
    uint tonemapper;
    uint fxaa;
    float tonemapContrast;
    float tonemapSaturation;
    float temperature;
    float tint;
    float gradingContrast;
    float gradingSaturation;
    float vignette;
    float vignetteSmoothness;
    float3 lift;
    float vignetteRoundness;
    float3 gamma;
    float padGamma;
    float3 gain;
    float padGain;
    float3 fogColor;
    float fogDensity;
    float fogHeightFalloff;
    float fogBaseHeight;
    float fogSunGlow;
    float bloomScatter;
    float dofFocus;
    float dofAperture;
    float dofMaxBlur;
    float motionBlur;
    // Ambient occlusion: the tint (linear) and strength, the radius in
    // metres, and the slices and steps GTAO searches; the image the opaque
    // passes read, NO_TEXTURE while it is off; what turns a pixel and its
    // view depth back into view space; and whether last frame's is stale.
    float3 aoTint;
    float aoStrength;
    float aoRadius;
    uint aoSlices;
    uint aoSteps;
    uint aoTexture;
    float2 aoUnproject;
    uint aoReset;
    // How much specular anti-aliasing roughens shiny surfaces whose normals turn fast across a pixel, 0 for none.
    float specularSmoothing;
    // Volumetric fog: Henyey-Greenstein's g, how far the volume reaches, the
    // integrated volume (NO_TEXTURE without it), and 1 when its history is stale.
    float fogAnisotropy;
    float fogVolumeFar;
    uint fogVolume;
    uint fogVolumeReset;
    // Contact shadows: their image (NO_TEXTURE without them), how far each
    // pixel looks towards the sun, in metres, how thick a thing in the depth
    // buffer counts as, and how many steps it takes.
    uint contactTexture;
    float contactLength;
    float contactThickness;
    uint contactSteps;
    // The colour grading lookup table (NO_TEXTURE without one), and how much
    // of it shows. Its size comes from the table itself.
    uint lutTexture;
    // 1 when depth of field blurs what lies beyond its focus as well as what is nearer.
    uint dofFar;
    float lutContribution;
    // Each pixel's normal and roughness from the depth passes (NO_TEXTURE without them), for TAA to tell mirrors by.
    uint surfaceTexture;
    // Screen-space reflections: their image (NO_TEXTURE without them), how
    // far rays go, how thick things count as, in metres, the steps they take,
    // and the roughness past which surfaces show none.
    uint reflectionTexture;
    float reflectionDistance;
    float reflectionThickness;
    uint reflectionSteps;
    float reflectionMaxRoughness;
    // The part of auto exposure's histogram it averages, between these percentiles.
    float exposureLowPercent;
    float exposureHighPercent;
    // How far the camera moved since last frame: 0 still, 1 a few centimetres or a fraction of a degree or more.
    float cameraMotion;
    // Bloom's colour, multiplying its glow.
    float3 bloomTint;
    // How dark auto exposure leaves dark scenes, 0 as bright as day, 1 as the eye sees them.
    float exposureNight;
    // The look shader the finished picture is drawn with, by its number, 0 for none, and its properties' values
    // (src/looks.rs's LookShader; look_custom.slang).
    uint lookShader;
    // How many times brighter than paper white the display shows at most: 1 for SDR. Highlights roll off towards it.
    float displayPeak;
    // 1 when the picture goes to a display image the encode pass then fits to the window (HDR, or SDR beside it),
    // which dithers in its place.
    uint displayImage;
    // Film grain: how strong, how large its specks in pixels, how coloured; and the view's breathing and waver, as
    // shares of the picture, and breaths a second (src/post.rs's Grain and Warp).
    float grain;
    float grainSize;
    float grainColour;
    float warpBreathing;
    float warpWaver;
    float warpSpeed;
    float warpPad0;
    float warpPad1;
    float warpPad2;
    // Chromatic distortion (src/post.rs's ScreenDistortion): the fringe and its angle; the lens's bend; how far bends split colours, and whether into a spectrum; the glitch, its speed, size
    // and shape (1 for blocks); the steps bends move in, in pixels; how much the world's show; the ring pulse, its
    // radius and width; and the tint, linear, and how much of it.
    uint distortionPad0;
    float fringe;
    float fringeAngle;
    float lens;
    float split;
    uint spectrum;
    float glitch;
    float glitchSpeed;
    float glitchSize;
    uint glitchBlocks;
    float distortionBlocks;
    float localDistortion;
    float pulse;
    float pulseRadius;
    float pulseWidth;
    float distortionTintAmount;
    float3 distortionTint;
    float distortionPad;
    float4 lookValues[LOOK_VALUES];
};

static const uint SKY_GRADIENT = 0;
static const uint SKY_ATMOSPHERE = 1;

// The Earth's atmosphere in kilometres; mirrors GpuAtmosphere in src/gpu.rs.
struct Atmosphere
{
    float3 rayleighScattering;
    float rayleighHeight;
    float3 mieScattering;
    float mieHeight;
    float3 mieExtinction;
    float mieG;
    float3 ozoneAbsorption;
    float bottomRadius;
    float3 groundAlbedo;
    float topRadius;
    float sunCosRadius;
    float aerialScale;
    // How far off, in metres, the haze lets almost nothing through (0 for no
    // limit): the far view's edge, where the last of the land fades into the
    // sky.
    float visibility;
    float pad;
};

// The sky's clouds (clouds.slang); mirrors GpuClouds in src/gpu.rs. No cover, no clouds.
struct Clouds
{
    float cover;
    // Their undersides' height over the level's ground, how tall they are, and how far across one is, in metres.
    float base;
    float thickness;
    float size;
    float density;
    // How dark their shadows are, 0 to 1.
    float shadows;
    // How far they have drifted, in metres along x and z.
    float2 drift;
    // The picture of them the sky is drawn with, the sun let through them over the ground round the camera, and
    // the noise they are shaped from: textures, or NO_TEXTURE.
    uint view;
    uint shadowMap;
    uint noise;
    // How far the shadow map reaches from its middle, in metres, and its middle along x and z.
    float shadowReach;
    float2 shadowMiddle;
    // 1 when last frame's picture cannot be built on.
    uint reset;
    float speed;
    // CLOUDS_SOFT, or CLOUDS_BLOCKS for clouds built of cubes `block` metres wide.
    uint kind;
    float block;
    // How soft the cubes are: 0 solid, 1 mist.
    float softness;
    // How much light lightning adds to the sky's this moment.
    float flash;
    // The clouds all round the camera, as reflections take them (clouds.slang's cloudsToward), or NO_TEXTURE.
    uint panorama;
    // How far off the clouds each texel of `view` shows are, in metres, or 0 where it shows none; or NO_TEXTURE.
    uint distances;
    // How far they drifted since last frame, in metres along x and z.
    float2 step;
    // Their own colour, linear, which the light they give back is tinted by: white leaves it the sun's and the sky's.
    float3 color;
    // How grey and heavy the level's own weather makes every cloud this moment, from 0 to 1, turning as it turns.
    float gloom;
};

// Area lights' tables, the sun's cookie and the sky; mirrors GpuLighting.
struct Lighting
{
    uint ltcMatrix;
    uint ltcAmplitude;
    uint sunCookie;
    float sunCookieSize;
    float3 sunRight;
    uint sky;
    float3 sunUp;
    uint transmittance;
    uint multiScattering;
    uint skyView;
    uint aerialPerspective;
    // The tangent of half the sun's angle across, which softens its shadows; 0 for hard ones.
    float sunSoftness;
    Atmosphere atmosphere;
    // The colour the sun's shadows take, as a share of its light; black for none.
    float3 sunShadowTint;
    // 1 when the sky's light is the moon: its disc, and a night sky.
    uint moon;
    Clouds clouds;
    // A gradient sky's picture, a panorama drawn in place of its colours, as its texture's index and one, so 0 is
    // none; and how far it is turned round, in radians.
    uint skyPicture;
    float skyPictureTurn;
    uint2 skyPad;
};

// How rough a world of blocks' sea is, and where (src/sea.rs's GpuSea; blockSwell in water.slang).
static const uint SEA_FLAT = 0;
static const uint SEA_STEPS = 1;
static const uint SEA_SMALL_CUBES = 2;
static const uint SEA_SMOOTH = 3;
static const uint SEA_WAVES = 8;
static const uint SEA_STORMS = 8;
static const uint SEA_WHIRLPOOLS = 4;
struct Sea
{
    uint look;
    uint storms;
    uint whirlpools;
    // How rough it is everywhere, 0 to 1.
    float everywhere;
    // How deep the deepest trough is, in metres, and how wide a column is and how high a step, in blocks; a column
    // of 0 is smooth.
    float height;
    float column;
    float step;
    // How much the water glows where it breaks, as warm seas do at night.
    float glow;
    // How far round a whirlpool's arms have turned, in radians, and how far white water's patches have drifted.
    float spin;
    float2 drift;
    // How high the sea's top is, in the world; far below with no sea level.
    float level;
    // Each wave: radians a metre along x and z, how far on it is now, in radians, and its share of the swell.
    float4 waves[SEA_WAVES];
    // Each place of weather: its middle's x and z, its reach and its eye, a share of its reach.
    float4 places[SEA_STORMS];
    // What each adds to the sky: cloud, darkness, what falls from it, and blown sand.
    float4 skies[SEA_STORMS];
    // How rough each makes the sea.
    float roughs[SEA_STORMS];
    // Each whirlpool: its middle's x and z, its reach and its depth.
    float4 pools[SEA_WHIRLPOOLS];
};

// How much of the weather over place `index` reaches `xz`, from 0 to 1 (WeatherPlace::share in src/weather.rs):
// all of it to over half its reach, fading from there to its reach, and none in its eye.
float weatherShare(Frame* frame, uint index, float2 xz);

// The level's wind; mirrors GpuWind in src/gpu.rs. Strength 0 without a Wind Zone or a fair day's wind.
struct Wind
{
    float2 direction;
    float strength;
    float gusts;
    float gustSize;
    float gustSpeed;
    float turbulence;
    // How far plants bend, in the wind and pushed, as many times as their own bend says (FoliageMotion::bend).
    float bend;
};

// The level's seasons for its plants; mirrors GpuSeasons in src/gpu.rs (see seasons.slang).
struct Seasons
{
    // Each season's leaf colour, weighted by how far leaves turn to it, and that amount;
    // spring, summer, autumn and winter.
    float4 colors[4];
    // Each season's snow, in y.
    float4 looks[4];
    // The colour dry leaves turn, and how much of a field dries.
    float4 dry;
    float time;
    float variation;
    float patchSize;
    float wetness;
    uint enabled;
    // How much of the snow and wetness reach what is not a plant.
    float ground;
    // What the weather has left on every surface, 0 to 1: how wet the rain has made it, and how much snow has
    // settled (weatherSurface in shading.slang).
    float weatherWet;
    float weatherSnow;
};

// The sun's light where the camera is, after its way through the air, and
// the sky's light from all round, worked out once a frame (atmosphere.slang).
struct SkyLight
{
    float4 sun;
    float4 sky;
};

// What pushes through foliage this frame; mirrors GpuPushes in src/gpu.rs (see foliage.rs).
static const uint MAX_PUSHERS = 16;
static const uint PUSH_CELLS = 128;

struct Pushes
{
    // Each pusher's position and radius, and strength, four to a row.
    float4 pushers[MAX_PUSHERS];
    float4 strengths[MAX_PUSHERS / 4];
    // The grid's lowest cell, x and z.
    int2 origin;
    float cell;
    uint count;
    // How many seconds a push takes to fall to a third as plants spring back.
    float spring;
    float3 pad;
};

// Tracks in the ground round the camera (src/tracks.rs, tracks.slang): TRACK_TEXELS a side, each how deep the ground
// was pressed and when, holding the world's cells modulo its size; then a far map as large, of coarser texels.
static const uint TRACK_TEXELS = 1024;
static const uint MAX_TRACK_MAKERS = 64;

// What presses into the ground this frame: each Track Maker's path since last frame (from x, z, to x, z), its half
// width and depth and how high it was above the ground at each end; the map's corner now and last frame, in texels.
struct Tracks
{
    float4 paths[MAX_TRACK_MAKERS];
    float4 sizes[MAX_TRACK_MAKERS];
    int2 origin;
    int2 lastOrigin;
    uint count;
    float texel;
    // The map holds nothing to keep yet.
    uint fresh;
    uint pad;
    // The far map's corner now and last frame, in its texels, and how wide they are.
    int2 farOrigin;
    int2 farLastOrigin;
    float farTexel;
    uint3 farPad;
};

// Trails on water (src/water_trails.rs): the bodies that stir the water this frame, the water's flow round the
// viewer, and the square of ripples round the camera.
static const uint MAX_TRAIL_STIRS = 32;
static const uint TRAIL_FLOW_CELLS = 16;

// A body stirring the water: its two ends' x and z last frame and this, its radius, how hard it stirs, how much foam
// it leaves and how much it treads water; how much of it cut the surface last frame and this, how fast it rises and
// how fast it moves across the water.
struct TrailStir
{
    float4 from;
    float4 to;
    float4 size;
    float4 motion;
};

struct Trails
{
    TrailStir stirs[MAX_TRAIL_STIRS];
    // Two cells a row, x and z of each.
    float4 flow[TRAIL_FLOW_CELLS * TRAIL_FLOW_CELLS / 2];
    float2 flowCorner;
    float flowCell;
    uint count;
    // The square's corner now and last frame, in texels from the world's origin.
    int2 origin;
    int2 lastOrigin;
    float texel;
    uint texels;
    uint steps;
    float step;
    // The ripples for the water to read, NO_TEXTURE for none.
    uint texture;
    uint fresh;
    // TRAIL_MATCH, TRAIL_SMOOTH or TRAIL_BLOCKY (water_trails.slang).
    uint look;
    float clock;
    uint flowing;
    uint3 pad;
};

// Ray-traced GI's probes; mirrors GpuDdgi in src/gpu.rs.
static const uint DDGI_CASCADES = 3;
static const float DDGI_CASCADE_SCALE = 2.0;
static const int3 DDGI_PROBES = int3(32, 16, 32);
static const uint DDGI_RAYS = 256;
static const uint DDGI_TEXELS = 8;
// The probes' light is kept and blended raised to 1/DDGI_GAMMA, as RTXGI keeps it (Majercik et al. 2021): one
// frame's few rays that meet a bright sliver, a candle's flame or a neon tube's glass, then move a probe a little,
// where blended as light they moved it a lot, and lamp-lit walls shimmered with it.
static const float DDGI_GAMMA = 5.0;

float3 ddgiEncode(float3 light)
{
    return pow(max(light, 0.0), 1.0 / DDGI_GAMMA);
}

float3 ddgiDecode(float3 kept)
{
    return pow(max(kept, 0.0), DDGI_GAMMA);
}

struct Ddgi
{
    int4 origin[DDGI_CASCADES];
    int4 previousOrigin[DDGI_CASCADES];
    float spacing;
    uint irradiance;
    uint depth;
    uint probes;
    uint enabled;
    uint scene;
    uint warmUp;
    float strength;
    float4 rotation[3];
    // Where each cascade's probe 0 has its corner in the world (ddgi::grids).
    float4 grid[DDGI_CASCADES];
};

// Reflection probes (src/reflection_probes.rs, reflection_probes.slang): the
// mips each probe's cube has, from mirror-smooth to fully rough.
static const uint REFLECTION_PROBE_MIPS = 6;
static const uint REFLECTION_PROBE_BOX_PROJECTION = 1;

// One reflection probe as shading reads it: where its box is and which way
// it faces, its half size in metres, and its cube's place in the array.
struct ReflectionProbe
{
    float3 centre;
    // How far outside its box, in metres, it fades out.
    float blend;
    float3 axisX;
    float intensity;
    float3 axisY;
    uint slot;
    float3 axisZ;
    uint flags;
    float3 halfSize;
    // The texture of its resolution's array of cubes.
    uint cubes;
    // Where it took its picture from.
    float3 capture;
    uint pad;
};

// This frame's reflection probes: how many shading reads (in buffers()->reflectionProbes), and their cubes, as
// a texture.
struct ReflectionProbes
{
    uint count;
    uint3 pad;
};

// How the level's bake lights it (src/lightmaps.rs, lightmaps.slang). Its lights come in order of their mode:
// Baked, then Mixed, then Realtime, then what else lights (lava, particles).
struct Bake
{
    // GI_REALTIME, GI_BAKED or GI_BOTH: GI_REALTIME leaves the bake unread, and the counts below 0.
    uint source;
    // The lights before this are Baked: their direct light is in the lightmaps.
    uint bakedLights;
    // The lights before this are in the bake: their bounce is in the lightmaps and light probes.
    uint bakeLights;
    // What of the sun is baked: LIGHT_MODE_BAKED, LIGHT_MODE_MIXED or LIGHT_MODE_REALTIME.
    uint sunMode;
    // How bright the baked light is, as the GI's strength.
    float strength;
    // The level's lightmap texels a metre, for the density view.
    float texelsPerMetre;
    uint2 pad;
    // The light probes' light resampled on a grid (src/lightmaps.rs's ProbeVolume): each cell's L1 harmonics, a row
    // for red, green and blue; its cells across, 0 for none; how wide a cell is; where the first cell's middle is.
    float4* volume;
    uint3 volumeSize;
    float volumeCell;
    float3 volumeOrigin;
    float volumePad;
};

static const uint GI_REALTIME = 0;
static const uint GI_BAKED = 1;
static const uint GI_BOTH = 2;
static const uint LIGHT_MODE_BAKED = 0;
static const uint LIGHT_MODE_MIXED = 1;
static const uint LIGHT_MODE_REALTIME = 2;

// An instance's baked light: where its lightmap UVs fall in which lightmap, or the light probes' light round it as
// nine spherical harmonics a colour, already the light a surface facing each way takes (src/lightmaps.rs).
struct BakedInstance
{
    // Lightmap UVs to the lightmap's: xy scale, zw offset.
    float4 scaleOffset;
    // Its lightmap and which way its light comes from, or NO_TEXTURE.
    uint lightmap;
    uint directions;
    // BAKED_LIGHTMAP, BAKED_PROBES.
    uint flags;
    // Lightmap texels across its lightmap UVs' square, as a bake would give it: for the density view.
    float density;
    // 27 floats: nine harmonics' red, green and blue in turn.
    float4 sh[7];
};

static const uint BAKED_LIGHTMAP = 1;
static const uint BAKED_PROBES = 2;
// Its Obj has a Lightmap that receives, whether or not it has been baked yet.
static const uint BAKED_RECEIVES = 4;

// A lightmap texel a bake traces from: where it is, how wide a texel is there, and its surface's normals.
struct BakeTexel
{
    float4 position;
    // The normal shading has there, and the triangle's own.
    float4 normal;
    float4 face;
};

// A lightmap bake's work this dispatch (src/lightmapper.rs, light_bake.slang).
struct BakeJob
{
    BakeTexel* texels;
    // Each texel's light summed over its paths, and in alpha how many first met the back of something.
    float4* light;
    // Each texel's light's brightness times the way it came, summed, and in w the brightness summed.
    float4* directions;
    // The probes' places, and their nine harmonics' light summed, then backs in the first's alpha.
    float4* probes;
    float4* probeLight;
    // The sun's light and the sky's from all round as the bake takes them, worked out once a frame.
    float4* sky;
    uint texelCount;
    uint probeCount;
    // This dispatch's texels, from firstTexel, and paths, from firstSample, for each.
    uint firstTexel;
    uint firstSample;
    uint samples;
    uint bounces;
    uint pad0;
    uint pad1;
};
// The sun's virtual shadow maps (src/vsm.rs); mirrors GpuVirtualShadows in src/gpu.rs. Each level's window is
// VSM_WINDOW pages of VSM_PAGE texels a side, each level's texels twice the last's; a page is drawn into a slot of the
// pool VSM_SLOT texels a side, with VSM_BORDER texels of border all round, which a filter centred in the page reads.
// A pool is VSM_POOL_SLOTS slots across and as many rows tall as it needs, so it is read by its own size.
static const uint VSM_LEVELS = 10;
static const uint VSM_PAGE = 128;
static const uint VSM_BORDER = 8;
static const uint VSM_SLOT = VSM_PAGE + 2 * VSM_BORDER;
static const uint VSM_POOL_SLOTS = 32;
static const uint VSM_POOL = VSM_SLOT * VSM_POOL_SLOTS;
static const int VSM_WINDOW = 64;
static const uint VSM_PAGES_A_FRAME = 96;
static const uint VSM_MOVING_POOL_SLOTS = 16;
static const uint VSM_MOVING_POOL = VSM_SLOT * VSM_MOVING_POOL_SLOTS;
static const uint VSM_MOVING_SLOTS = VSM_MOVING_POOL_SLOTS * VSM_MOVING_POOL_SLOTS;
static const uint VSM_PAGE_VIEW = 0x10000;
static const uint VSM_CULL = 2;
static const uint VSM_CULL_MOVING = 3;
// The far shading's map (src/far_shading.rs) is drawn as one more page of a level past the last, VSM_LEVELS standing
// for a cascade's: its draw's page is VSM_FAR_PAGE, its level VSM_FAR_LEVEL, its projection and box the frame's
// farMaking, the map being made.
static const uint VSM_FAR_LEVEL = VSM_LEVELS + 1;
static const uint VSM_FAR_PAGE = 0xFFFF;

// Whether a sun list's level (vsmCullLevel) is drawn as pages are: a virtual shadow level's, or the far map's.
bool vsmPaged(uint level)
{
    return level < VSM_LEVELS || level == VSM_FAR_LEVEL;
}

struct VirtualShadows
{
    float3 right;
    float finestTexel;
    float3 up;
    float depthMin;
    float3 direction;
    float depthRange;
    // Each level's window of pages, row after row: a slot plus one, or 0 for none.
    uint* table;
    // A bit for each page of each level's window that the view asks for.
    uint* requests;
    // The pool, or NO_TEXTURE while the sun's shadows are cascades.
    uint pool;
    uint drawn;
    float bias;
    // The moving pool: copies of the pages what moves stands in this frame, it drawn over them; or NO_TEXTURE.
    uint movingPool;
    // Where across and up the sun's view pages are counted from, which moves with the world (vsm::Basis::anchor).
    float2 anchor;
    uint2 anchorPad;
    int4 origins[VSM_LEVELS];
    float4 planes[VSM_LEVELS * 6];
    float4 movingPlanes[VSM_LEVELS * 6];
    // Level, slot, column and row of each page drawn this frame, then of each page what moves stands in.
    int4 pages[VSM_PAGES_A_FRAME + VSM_MOVING_SLOTS];
};

// The lamps' virtual shadow maps (src/lamp_vsm.rs); mirrors GpuLampShadows in src/gpu.rs. Each view of a lamp is
// LAMP_VSM_FINEST texels a side at its finest, with LAMP_VSM_MIPS levels each half as fine, cut into pages of VSM_PAGE
// texels drawn into slots of the pool as the sun's are, with VSM_BORDER texels of border all round, the pool as tall
// as it needs.
static const uint LAMP_VSM_FINEST = 4096;
static const uint LAMP_VSM_MIPS = 6;
// The coarsest level a point asks for, as fine as the atlas's views: the coarser stand in until pages are drawn.
static const uint LAMP_VSM_ASKED = 3;
static const uint LAMP_VSM_VIEW_PAGES = 1365;
static const uint LAMP_VSM_POOL_SLOTS = 32;
static const uint LAMP_VSM_POOL = VSM_SLOT * LAMP_VSM_POOL_SLOTS;
static const uint LAMP_VSM_PAGES_A_FRAME = 64;
static const uint LAMP_PAGE_VIEW = 0x20000;

struct LampShadows
{
    // Each page of every level of every view of every slot: a slot of the pool plus one, or 0 for none.
    uint* table;
    // A bit for each page that the view asks for.
    uint* requests;
    // The pool, or NO_TEXTURE while lamps' shadows are drawn whole into the atlas.
    uint pool;
    uint drawn;
    float bias;
    uint pad;
    // Each slot's first view, how many it has, and the tangent of half the angle a view takes in.
    float4 lights[LOCAL_SHADOW_LIGHTS];
    // The pages drawn this frame: view, level, column and row.
    int4 pages[LAMP_VSM_PAGES_A_FRAME];
};

// Where level `mip`'s pages start among a view's: after every finer level's.
uint lampMipBase(uint mip)
{
    return LAMP_VSM_VIEW_PAGES - (LAMP_VSM_VIEW_PAGES >> (2 * mip));
}

// A page's word in the page table and bit in the requests: page `page` of level `mip` of view `face` of lamp `slot`.
uint lampPageIndex(uint slot, uint face, uint mip, int2 page)
{
    uint across = (LAMP_VSM_FINEST / VSM_PAGE) >> mip;
    return (slot * LOCAL_SHADOW_SLOT_VIEWS + face) * LAMP_VSM_VIEW_PAGES + lampMipBase(mip) + uint(page.y) * across + uint(page.x);
}

// The camera a view culls and picks its LODs from (src/gpu.rs's GpuCull): its own, or the game's, which a Scene
// view in play borrows to draw what the game draws. Culling reads it in place of the view's own camera.
struct CullCamera
{
    Mat4 viewProj;
    float4 planes[6];
    float3 position;
    float lodScale;
    float near;
    // tan(fov / 2) as the view's LODs by screen share measure it.
    float tanHalf;
    // 1 while the camera is another view's.
    uint borrowed;
    // For an orthographic camera, half the height it sees in metres, and lodScale the screen's pixels a metre and
    // tanHalf that half height at every distance (see cullDistance); 0 for a perspective one.
    float ortho;
};

// The far shading's map round the camera (src/far_shading.rs, far_shading.slang); mirrors GpuFarShading in
// src/gpu.rs. Drawn from above, its texels hold, for their column, how high a point must stand to see the sun, less
// `base`, and how open the ground there is to the sky.
struct FarShading
{
    // What draws the far geometry into its depth from above, and the planes round it.
    Mat4 viewProj;
    float4 planes[6];
    // Its low corner across the ground (x and z), how many metres it is across, and its texture.
    float2 origin;
    float size;
    uint texture;
    // The height its heights are kept from; the top of its depth and how many metres deep it reaches; 1 when drawn.
    float base;
    float top;
    float range;
    uint on;
    // Where the real shadows give way to it, from the camera, and where its ambient occlusion comes in.
    float2 fade;
    float2 aoFade;
    // A texel's metres; how many metres of height the sun's edge is softened over; its strength in the sky light.
    float texel;
    float soft;
    float aoStrength;
    float pad;
};

struct Frame
{
    Mat4 viewProj;
    Mat4 invViewProj;
    float4 planes[6];
    float3 cameraPosition;
    float time;
    float3 cameraForward;
    float near;
    float3 sunDirection;
    uint lightCount;
    float3 sunColor;
    float exposure;
    float3 skyZenith;
    float lodScale;
    float3 skyHorizon;
    float lodThreshold;
    float3 groundColor;
    uint debugView;
    uint2 viewport;
    uint instanceCount;
    uint hizTexture;
    uint2 hizSize;
    uint hizMips;
    uint shadowTexture;
    Mat4 cascadeViewProj[CASCADES];
    float4 cascadePlanes[CASCADES][6];
    float cascadeFar[CASCADES];
    float cascadeTexel[CASCADES];
    Mat4 view;
    uint3 clusterGrid;
    uint clusterMaxLights;
    float clusterScale;
    float clusterBias;
    float2 tileSize;
    float deltaTime;
    float lodFadeSpeed;
    float ambient;
    // How bright the stars are.
    float stars;
    Mat4 unjitteredViewProj;
    Mat4 prevViewProj;
    float2 jitter;
    uint taaReset;
    uint frameIndex;
    Post post;
    // How many meshlets each instance list's draws can turn into, at most;
    // the meshlet lists are laid out by it (meshletListBase).
    uint meshletCapacity;
    uint meshletFlags;
    // The glass shadow atlas's light and smoothness (glassLight), each its
    // texture's index plus one: 0, as frames from before it wrote, for none.
    uint2 glassShadow;
    // As meshletCapacity, for the two-sided shadow lists.
    uint meshletTwoSidedCapacity;
    // For an orthographic camera (src/lens.rs), half the height it sees in metres, and how far past its near plane
    // it sees, its depth falling evenly from 1 at the near plane to 0 there; orthoHalfHeight 0 for a perspective one.
    // Read them through isOrthographic, viewDepthOf, eyeRay, towardsEye and screenDistance.
    float orthoHalfHeight;
    float orthoDepth;
    uint meshletPad2;
    Lighting lighting;
    Ddgi ddgi;
    ReflectionProbes reflectionProbes;
    Wind wind;
    Pushes pushes;
    Seasons seasons;
    LocalShadows localShadows;
    Ocean ocean;
    Tracks tracks;
    // Where the world's middle is from the level's (src/gpu.rs's GpuFrame::origin): x, y and z wrapped every
    // ORIGIN_WRAP metres, exact, for levelPosition; and its height, whole, for the sky and fog.
    float4 origin;
    Sea sea;
    // A plane nothing behind is drawn: the far Portal's, for a view through a Portal (src/portals.rs); one that
    // cuts nothing otherwise.
    float4 cut;
    Bake bake;
    VirtualShadows vsm;
    LampShadows lampVsm;
    Trails trails;
    CullCamera cull;
    // A second plane as `cut`: the camera's far limit, where it has one (src/camera.rs far_plane).
    float4 clip;
    // As invViewProj, but to a place from the camera's: a ray's way worked out from two places in the world a few
    // centimetres apart is lost far from the world's middle.
    Mat4 eyeRays;
    FarShading far;
    // The far map being made in its place, which this frame draws a strip of the heights of or works out a strip of;
    // the same as `far` while none is.
    FarShading farMaking;
};

// How much of a gradient sky's colours is its light from all round.
static const float GRADIENT_AMBIENT = 0.35;

// A gradient sky's light from all round on a surface facing `up` of the way up, 0 straight down to 1 straight up: its
// colours' middle from above, and from below its ground colour lit by the sky and by the sun, the light a sunlit
// ground throws back up, as the atmosphere's sky light has it (atmosphereAmbient). A pale ground lights the shade
// from below more than a dark one. A sky drawn from a picture has its sunlit ground in the picture already.
float3 gradientAmbient(Frame* frame, float up)
{
    float3 above = lerp(frame->skyHorizon, frame->skyZenith, 0.5) * GRADIENT_AMBIENT;
    float3 sunlit = frame->lighting.skyPicture == 0 ? frame->sunColor * saturate(-frame->sunDirection.y) / PI : 0.0;
    float3 below = frame->groundColor * (GRADIENT_AMBIENT + sunlit);
    return lerp(below, above, up) * frame->ambient;
}

// A gradient sky's own light from all round, as its colours give it, without the sunlit ground's: what the GI's rays
// take from it, as they trace the ground and find its light themselves.
float3 gradientSkyLight(Frame* frame, float up)
{
    float3 above = lerp(frame->skyHorizon, frame->skyZenith, 0.5);
    return lerp(frame->groundColor, above, up) * GRADIENT_AMBIENT * frame->ambient;
}

// ---- The camera's lens: perspective or orthographic (src/lens.rs). Code that turns depth into distance, or makes the
// camera's rays, goes through these, so an orthographic camera is drawn right by every pass.

// Whether the frame's camera is orthographic: each of its rays runs along cameraForward from its own point of the near
// plane, and its depth falls evenly with distance rather than as near over it.
bool isOrthographic(Frame* frame)
{
    return frame->orthoHalfHeight > 0.0;
}

// How far in front of the camera, along cameraForward, what is drawn at `depth` lies: near / depth for a perspective
// camera, evenly from the near plane to orthoDepth past it for an orthographic one.
float viewDepthOf(Frame* frame, float depth)
{
    if (isOrthographic(frame))
    {
        return frame->near + (1.0 - saturate(depth)) * frame->orthoDepth;
    }
    return frame->near / max(depth, 1e-7);
}

// As viewDepthOf, but `sky` where nothing is drawn, at depth 0.
float viewDepthOr(Frame* frame, float depth, float sky)
{
    return depth > 0.0 ? viewDepthOf(frame, depth) : sky;
}

// The depth something `z` metres in front of the camera is drawn at, the other way round from viewDepthOf.
float depthOfView(Frame* frame, float z)
{
    if (isOrthographic(frame))
    {
        return saturate(1.0 - (z - frame->near) / frame->orthoDepth);
    }
    return frame->near / max(z, 1e-7);
}

// How far in front of the camera a point the frame's viewProj took to `clip` lies: its w for a perspective camera,
// read from its depth for an orthographic one, whose w is always 1.
float clipViewDepth(Frame* frame, float4 clip)
{
    if (isOrthographic(frame))
    {
        return frame->near + (1.0 - clip.z / clip.w) * frame->orthoDepth;
    }
    return clip.w;
}

// A ray the camera sees along: where it starts and which way it runs, unit length.
struct EyeRay
{
    float3 origin;
    float3 direction;
};

// The ray through `ndc`, from -1 to 1 across the drawn picture, as the frame's (jittered) matrices draw it: from the
// camera for a perspective camera, from its point of the near plane along cameraForward for an orthographic one.
EyeRay eyeRay(Frame* frame, float2 ndc)
{
    float4 near = transform(frame->eyeRays, float4(ndc, 1.0, 1.0));
    float3 fromEye = near.xyz / near.w;
    EyeRay ray;
    if (isOrthographic(frame))
    {
        ray.origin = frame->cameraPosition + fromEye;
        ray.direction = frame->cameraForward;
        return ray;
    }
    ray.origin = frame->cameraPosition;
    ray.direction = normalize(fromEye);
    return ray;
}

// The way from `world` back to the eye that sees it, unit length: to the camera for a perspective camera, against
// cameraForward for an orthographic one. Light reflected this way is what the camera sees.
float3 towardsEye(Frame* frame, float3 world)
{
    if (isOrthographic(frame))
    {
        return -frame->cameraForward;
    }
    return normalize(frame->cameraPosition - world);
}

// As towardsEye, but `fallback` for a point at a perspective camera itself.
float3 towardsEyeOr(Frame* frame, float3 world, float3 fallback)
{
    if (isOrthographic(frame))
    {
        return -frame->cameraForward;
    }
    return normalizeOr(frame->cameraPosition - world, fallback);
}

// How far the eye's ray runs to reach `world`: from the camera for a perspective camera, from the near plane's point
// for an orthographic one. What fades or fogs with distance from the viewer measures it so.
float eyeDistance(Frame* frame, float3 world)
{
    if (isOrthographic(frame))
    {
        return max(dot(world - frame->cameraPosition, frame->cameraForward), 0.0);
    }
    return length(world - frame->cameraPosition);
}

// Where the eye's ray that reaches `world` starts: the camera for a perspective camera, as far back along
// cameraForward as eyeDistance measures for an orthographic one.
float3 eyeFor(Frame* frame, float3 world)
{
    if (isOrthographic(frame))
    {
        return world - frame->cameraForward * eyeDistance(frame, world);
    }
    return frame->cameraPosition;
}

// The distance something's size on screen is measured at: `distance` for a perspective camera, where lodScale over it
// is the screen's pixels a metre there; 1 for an orthographic one, whose lodScale is its pixels a metre everywhere.
float screenDistance(Frame* frame, float distance)
{
    return isOrthographic(frame) ? 1.0 : distance;
}

// As screenDistance, for the camera culling and LODs are judged from.
float cullDistance(CullCamera cull, float distance)
{
    return cull.ortho > 0.0 ? 1.0 : distance;
}

// The way from the cull camera to `world` it looks along, not unit length: from the camera for a perspective camera,
// along its forward axis for an orthographic one, whose depth falls evenly that way.
float3 cullLook(CullCamera cull, float3 world)
{
    if (cull.ortho > 0.0)
    {
        return -normalize(float3(cull.viewProj.c0.z, cull.viewProj.c1.z, cull.viewProj.c2.z)) * 1.0e5;
    }
    return world - cull.position;
}

// How far in front of the frame's cut `world` is, for SV_ClipDistance: what is behind it is not drawn.
float cutAt(Frame* frame, float3 world)
{
    return dot(frame->cut.xyz, world) + frame->cut.w;
}

// As cutAt, for the frame's second plane, the camera's far limit.
float clipAt(Frame* frame, float3 world)
{
    return dot(frame->clip.xyz, world) + frame->clip.w;
}

float weatherShare(Frame* frame, uint index, float2 xz)
{
    float4 place = frame->sea.places[index];
    float far = length(xz - place.xy) / place.z;
    float share = 1.0 - smoothstep(0.55, 1.0, far);
    return place.w > 0.0 ? share * smoothstep(place.w * 0.75, place.w * 1.25, far) : share;
}

// Where `world` is from the level's real middle, wrapped every `period` metres, a power of two up to ORIGIN_WRAP
// (65536), into half a period either side of it. A pattern read from it (noise, hashed cells, tiling) keeps its place
// as the world's middle moves with the camera (voxear_scene::WorldOrigin), and is as exact far out as near the
// middle: to a quarter of a millimetre in a period of 4096 m, 4 mm in one of 65536. Within half a period of the
// level's middle it is the place itself. It repeats every `period`, so a pattern that does not tile meets itself
// along lines that far apart in the level.
float3 levelPosition(Frame* frame, float3 world, float period)
{
    float3 at = world + fmod(frame->origin.xyz, period);
    return at - floor(at / period + 0.5) * period;
}

// As levelPosition, across the ground.
float2 levelXZ(Frame* frame, float2 xz, float period)
{
    return levelPosition(frame, float3(xz.x, 0.0, xz.y), period).xz;
}

// What to add to positions across the ground near `anchor` for where they are from the level's middle, wrapped as
// levelPosition wraps `anchor`: whole metres, exact, the same for all of them, so a body's patterns read with it have
// no seam across the body however near a wrap it stands.
float2 levelShift(Frame* frame, float2 anchor, float period)
{
    return levelXZ(frame, anchor, period) - anchor;
}

// How high `world` is above the level's ground, for heights measured from it: the sky's, the fog's.
float levelHeight(Frame* frame, float3 world)
{
    return world.y + frame->origin.w;
}

// Where a meshlet list starts this frame, and how many it holds.
uint frameMeshletBase(Frame* frame, uint list)
{
    return meshletListBase(list, frame->meshletCapacity, frame->meshletTwoSidedCapacity);
}

uint frameMeshletCapacity(Frame* frame, uint list)
{
    return meshletListCapacity(list, frame->meshletCapacity, frame->meshletTwoSidedCapacity);
}

// The projection that draws virtual shadow page `page` of this frame's into its slot of the pool, with its texel of
// border: across and up the sun's view onto the slot, along its light into depth (src/vsm.rs).
Mat4 vsmPageViewProj(Frame* frame, uint page)
{
    if (page == VSM_FAR_PAGE)
    {
        return frame->farMaking.viewProj;
    }
    int4 drawn = frame->vsm.pages[page];
    float metres = frame->vsm.finestTexel * float(VSM_PAGE) * float(1u << uint(drawn.x));
    float border = metres / float(VSM_PAGE) * float(VSM_BORDER);
    float scale = 2.0 / (metres + 2.0 * border);
    float2 low = float2(drawn.zw) * metres + frame->vsm.anchor - border;
    float3 x = frame->vsm.right * scale;
    float3 y = frame->vsm.up * scale;
    float3 z = frame->vsm.direction / frame->vsm.depthRange;
    Mat4 m;
    m.c0 = float4(x.x, y.x, z.x, 0.0);
    m.c1 = float4(x.y, y.y, z.y, 0.0);
    m.c2 = float4(x.z, y.z, z.z, 0.0);
    m.c3 = float4(-low * scale - 1.0, -frame->vsm.depthMin / frame->vsm.depthRange, 1.0);
    return m;
}

// The projection that draws lamp page `page` of this frame's into its slot of the pool, with its border: its view's,
// narrowed to the page.
Mat4 lampPageViewProj(Frame* frame, uint page)
{
    int4 drawn = frame->lampVsm.pages[page];
    Mat4 m = frame->localShadows.viewProj[drawn.x];
    float side = float(LAMP_VSM_FINEST >> uint(drawn.y));
    // The slot's corner and size in the view's clip space, and what maps them onto the slot's.
    float2 low = (float2(drawn.zw) * float(VSM_PAGE) - float(VSM_BORDER)) / side * 2.0 - 1.0;
    float size = float(VSM_SLOT) / side * 2.0;
    float2 middle = low + size * 0.5;
    float scale = 2.0 / size;
    m.c0.xy = (m.c0.xy - middle * m.c0.w) * scale;
    m.c1.xy = (m.c1.xy - middle * m.c1.w) * scale;
    m.c2.xy = (m.c2.xy - middle * m.c2.w) * scale;
    m.c3.xy = (m.c3.xy - middle * m.c3.w) * scale;
    return m;
}

// Whether a sphere lies within the sides of a projection: a lamp page's, with its border.
bool insideProjection(Mat4 m, float3 center, float radius)
{
    float4 r0 = float4(m.c0.x, m.c1.x, m.c2.x, m.c3.x);
    float4 r1 = float4(m.c0.y, m.c1.y, m.c2.y, m.c3.y);
    float4 r3 = float4(m.c0.w, m.c1.w, m.c2.w, m.c3.w);
    float4 planes[4] = { r3 + r0, r3 - r0, r3 + r1, r3 - r1 };
    for (uint i = 0; i < 4; i++)
    {
        if (dot(planes[i].xyz, center) + planes[i].w < -radius * length(planes[i].xyz))
        {
            return false;
        }
    }
    return true;
}

// The projection a shadow draw puts its vertices through: a cascade's, or
// for a local light's list the view `level` names, or a virtual shadow
// page's for a view from VSM_PAGE_VIEW on, a lamp's from LAMP_PAGE_VIEW.
Mat4 shadowViewProj(Frame* frame, uint list, uint view)
{
    list = shadowListOf(list);
    if (view >= LAMP_PAGE_VIEW)
    {
        return lampPageViewProj(frame, view - LAMP_PAGE_VIEW);
    }
    if (view >= VSM_PAGE_VIEW)
    {
        return vsmPageViewProj(frame, view - VSM_PAGE_VIEW);
    }
    return list >= LIST_LOCAL_SHADOW ? frame->localShadows.viewProj[view] : frame->cascadeViewProj[list - LIST_SHADOW];
}

// The level of a page drawn this frame: the far map's for VSM_FAR_PAGE.
uint vsmPageLevel(Frame* frame, uint page)
{
    return page == VSM_FAR_PAGE ? VSM_FAR_LEVEL : uint(frame->vsm.pages[page].x);
}

// The virtual shadow level a sun list culls for: in a virtual shadow page's draw its page's, in a cull or meshlet
// pass for pages the level in the list's byte of `output`; VSM_LEVELS for a cascade's.
uint vsmCullLevel(Frame* frame, uint list, uint level, uint output)
{
    if (list < LIST_SHADOW || list >= LIST_LOCAL_SHADOW)
    {
        return VSM_LEVELS;
    }
    if (level >= VSM_PAGE_VIEW)
    {
        return vsmPageLevel(frame, level - VSM_PAGE_VIEW);
    }
    return level == VSM_CULL || level == VSM_CULL_MOVING ? (output >> (8 * (list - LIST_SHADOW))) & 0xFF : VSM_LEVELS;
}

// Whether a sphere lies within the planes round a level's pages drawn this frame, or with `moving` round its pages
// what moves stands in.
bool insideVsmLevel(Frame* frame, uint level, bool moving, float3 center, float radius)
{
    for (uint i = 0; i < 4; i++)
    {
        if (level == VSM_FAR_LEVEL)
        {
            float4 side = frame->farMaking.planes[i];
            if (dot(side.xyz, center) + side.w < -radius)
            {
                return false;
            }
            continue;
        }
        float4 plane = moving ? frame->vsm.movingPlanes[level * 6 + i] : frame->vsm.planes[level * 6 + i];
        if (dot(plane.xyz, center) + plane.w < -radius)
        {
            return false;
        }
    }
    return true;
}

// Whether a sphere lies across a virtual shadow page drawn this frame, with its border.
bool insideVsmPage(Frame* frame, uint page, float3 center, float radius)
{
    if (page == VSM_FAR_PAGE)
    {
        return insideVsmLevel(frame, VSM_FAR_LEVEL, false, center, radius);
    }
    int4 drawn = frame->vsm.pages[page];
    float metres = frame->vsm.finestTexel * float(VSM_PAGE) * float(1u << uint(drawn.x));
    float border = metres / float(VSM_PAGE) * float(VSM_BORDER);
    float2 across = float2(dot(center, frame->vsm.right), dot(center, frame->vsm.up)) - frame->vsm.anchor;
    float2 low = float2(drawn.zw) * metres - border - radius;
    float2 high = float2(drawn.zw) * metres + metres + border + radius;
    return all(across >= low) && all(across <= high);
}

struct DrawCommand
{
    uint indexCount;
    uint instanceCount;
    uint firstIndex;
    int vertexOffset;
    uint firstInstance;
};

// Device addresses of every buffer, written once per frame->
// A rectangle or glyph of the UI. Mirrors `Quad` in voxear_ui.
// A UI panel in the world: its top left corner, the edges from there to its
// top right and its bottom left, and the texture its UI was drawn into.
struct UiPanel
{
    float3 origin;
    uint texture;
    float3 across;
    uint pad0;
    float3 down;
    uint pad1;
};

struct UiQuad
{
    float4 rect;
    float4 uv;
    float4 color;
    float4 borderColor;
    float4 clip;
    float radius;
    float border;
    uint kind;
    uint flags;
};

// A line of debug draw. Mirrors `GpuDebugLine` in src/gpu.rs.
struct DebugLine
{
    float3 from;
    uint flags;
    float3 to;
    // Pixels wide, or 0 for the pass's usual width; or with DEBUG_IN_METRES
    // (debug.slang), metres wide.
    float width;
    float4 color;
};

// A triangle of debug draw's solid shapes. Mirrors `GpuDebugTriangle` in
// src/gpu.rs.
struct DebugTriangle
{
    float3 a;
    uint flags;
    float3 b;
    uint pad;
    float3 c;
    uint pad2;
    float4 color;
};

// A node of a hierarchy for tracing rays without ray tracing (src/bvh.rs):
// its box, and its first child (the second follows) or, with count above 0,
// its first primitive in the hierarchy's order.
struct BvhNode
{
    float3 min;
    uint leftOrFirst;
    float3 max;
    uint count;
};

// An instance as the scene's hierarchy names it: the inverse of its model
// matrix's rows, taking rays into its mesh's space, its instance and mesh.
struct TraceInstance
{
    float4 inverse[3];
    uint instance;
    uint mesh;
    uint2 pad;
};

// A smoke, as smoke.slang marches through it; mirrors GpuSmoke in
// src/gpu.rs.
struct Smoke
{
    float3 origin;
    float cell;
    float3 color;
    float density;
    float grown;
    float steps;
    float seed;
    float age;
    uint cells;
    // Where its holes start, two rows each, and how many shots, then blasts.
    uint holes;
    uint shots;
    uint blasts;
    // How far it has dispersed at the end of its life, from 0 to 1.
    float dispersed;
    // How it looks, each from 0 to 1: how far in from its edge it thins, how
    // much its edge frays into wisps, how much it rolls in round puffs rather
    // than lying as smooth fog, and how dark it shades itself.
    float softness;
    float wisps;
    float billows;
    float selfShadow;
    float3 pad;
};

// A mist's trail, as smoke.slang draws it; mirrors GpuMist in src/gpu.rs.
// A Distortion in the world (src/distortion.rs's GpuDistortion): its middle and radius now; for one lying flat,
// which ways its quad runs, zero for one facing the camera; how strong it is now, how wide its band, its shape
// (DISTORT_RING and on in post.slang), how far it splits colours, how far it twists in radians, its steps (0 for
// smooth), and how far its waves have moved.
struct Distortion
{
    float3 center;
    float radius;
    float3 across;
    float strength;
    float3 up;
    float width;
    uint shape;
    float split;
    float twist;
    float blocks;
    float phase;
    float pad0;
    float pad1;
    float pad2;
};

struct Mist
{
    float3 low;
    float width;
    float3 high;
    float density;
    float3 color;
    float linger;
    uint points;
    uint count;
    float seed;
    float pad;
};

// A Particle System, as particles.slang works out its particles; mirrors
// GpuParticleSystem in src/gpu.rs.
struct ParticleSystem
{
    Mat4 model;
    float4 color;
    float4 colorEnd;
    float2 lifetime;
    float2 speed;
    float2 size;
    float sizeEnd;
    float gravity;
    float drag;
    float rate;
    float duration;
    float time;
    uint shape;
    float radius;
    float angle;
    float spin;
    float3 boxSize;
    float softness;
    uint burst;
    uint slots;
    uint seed;
    uint flags;
    float stopped;
    float intensity;
    // How much of the wind it picks up, and how fast its turbulence stirs it, in metres a second.
    float wind;
    float turbulence;
    // Size, opacity and speed over life, two keys to a row; colour over life, a key to a row; how many keys each.
    float4 sizeCurve[4];
    float4 opacityCurve[4];
    float4 speedCurve[4];
    float4 gradient[8];
    uint4 curveCounts;
    // From here on, only a simulated system's (src/particle_sim.rs). The world to its Obj's own space.
    Mat4 toLocal;
    float turbulenceSize;
    // Its first particle in the pool, how many it has room for, and where in its room the next goes.
    uint poolFirst;
    uint capacity;
    uint head;
    // This frame's new particles: how many, the first emitBurst of them a burst burstAge seconds old, the rest a
    // stream from streamAges.x seconds old, the first, to streamAges.y, the last; and how many it has sent out in all.
    uint emitCount;
    uint emitBurst;
    float burstAge;
    uint emitted;
    float2 streamAges;
    // Meeting what stands in its way: how much of its speed into it a particle keeps, away from it; how much of its
    // speed along it it loses; and, after `moved`, how much of the life it has left it loses.
    float bounce;
    float friction;
    // How far its Obj has moved since last frame, and how far the world's origin moved.
    float3 moved;
    float lifeLost;
    float3 shift;
    // How much Force Fields, blasts and what passes by move its particles.
    float forces;
    // The texture its particles are drawn with, or NO_TEXTURE for the round Dot; how many pictures it holds across
    // and down; and how much longer each is drawn along its way, in metres for each metre a second.
    uint texture;
    uint2 tiles;
    float stretch;
    // Lit from six sides (PARTICLES_SIX_WAY), the second of its two maps: how bright each pixel is lit from the
    // left, from below and from in front, as its texture says for the right, the top and behind.
    uint lightMap;
    // Its trails (PARTICLES_TRAILS): the tick their points are kept by, one every trailInterval seconds; how many
    // ticks have gone by since the last step; and how far into the tick it is, from 0 to 1.
    uint trailTick;
    uint trailNew;
    float trailPart;
    // How wide a trail is, against its particle.
    float trailWidth;
    float trailInterval;
    // The mesh each particle is drawn as (PARTICLES_MESH), by its place among the meshes, and its material.
    uint mesh;
    uint meshMaterial;
    // The particle graph that moves and draws its particles (particle_custom.slang), or 0 for none, and the
    // pictures it reads, NO_TEXTURE for one it has none for.
    uint graph;
    uint3 graphPictures;
    // Drawn as Distortion (PARTICLES_DISTORTS): how far each particle moves the picture, as a share of its size; how
    // far it splits colours; its shape (DISTORT_RING and on); and the width of a ring's band or a ripple's waves.
    float4 distortion;
    // Six-way lighting's heat (PARTICLES_HEAT): how bright its temperature glows, how many keys its Emission ramp
    // has, and the ramp, a key to a row, from cold to hot.
    float heat;
    uint heatKeys;
    // Where its particles' order starts in the view's order list, for a sorted one (PARTICLES_SORTED).
    uint sortFirst;
    // Its texture's motion vectors, playing through its pictures (src/flipbook_motion.rs), or NO_TEXTURE; and how
    // far its pictures move along them.
    uint motion;
    float4 heatRamp[8];
    // Its sub-emitter: the frame's stepped system it sends out more of, how many for each event, the event
    // (PARTICLE_EVENT_*, 0 for none) and how much of its particle's speed each takes on.
    uint subSystem;
    uint subCount;
    uint subOn;
    float subInherit;
    // Its particles sent out at a place this frame, the last of those it sends out: where their places start in the
    // frame's list (ParticleSim::places), and how many.
    uint placeFirst;
    uint placeCount;
    float motionStrength;
    // Drawn flat, how dark a shadow its particles cast, as a share of how much they cover.
    float shadowDensity;
    // The values its particle graph reads for its first properties (PARTICLE_GRAPH_VALUES), as the system sets them
    // or the graph has them.
    float4 graphValues[8];
};

// A simulated particle, kept from frame to frame (GpuParticle in src/gpu.rs): where it is and how fast it goes, in
// the world or in its Obj's own space; how old it is and how long it lives, in seconds, none when it has no life;
// and the number its random numbers come from.
struct Particle
{
    float3 position;
    float age;
    float3 velocity;
    float life;
    uint seed;
};

// How many particles a chunk of the pool holds: the simulation steps whole chunks (particle_sim::CHUNK).
static const uint PARTICLE_CHUNK = 256;
// A particle striking what the main view sees (GpuParticleHit in src/gpu.rs): where, in the world; which of the
// frame's stepped systems; the way the surface faces; and how fast it was going into it.
struct ParticleHit
{
    float3 position;
    uint system;
    float3 normal;
    float speed;
};

// The most strikes a frame's step writes (particle_sim::MAX_HITS).
static const uint PARTICLE_MAX_HITS = 512;

// How many points of its way a particle with a trail keeps, and how many particles' room in the pool they take, three
// points to a particle's (particles::TRAIL_POINTS, TRAIL_ROOM).
static const uint PARTICLE_TRAIL_POINTS = 15;
static const uint PARTICLE_TRAIL_ROOM = 5;

// A force on simulated particles (GpuForce in src/forces.rs): a Force Field or a blast, where it is and how far it
// reaches, the axis it swirls round or blows along, how hard, in metres a second each second at its middle, and
// which kind.
static const uint FORCE_ATTRACT = 0;
static const uint FORCE_REPEL = 1;
static const uint FORCE_VORTEX = 2;
static const uint FORCE_BLOW = 3;
static const uint MAX_FORCES = 16;

struct Force
{
    float3 position;
    float radius;
    float3 axis;
    float strength;
    uint kind;
    uint3 pad;
};

// What a frame's simulation of particles reads besides its systems (GpuParticleSim in src/gpu.rs): the time and how
// long since last frame, how many chunks of the pool it steps, how many forces there are, the wind, where the
// world's middle is from the level's, as Frame::origin, and the forces.
// A collider particles that meet the ground bounce off (src/particle_ground.rs): its middle and its turn, in the
// world; and as big as its kind says: a box's half sizes, a ball's radius in x, a capsule's radius in x and half
// the length of its straight middle, along its y, in y.
static const uint PARTICLE_COLLIDER_BOX = 0;
static const uint PARTICLE_COLLIDER_SPHERE = 1;
static const uint PARTICLE_COLLIDER_CAPSULE = 2;
static const uint MAX_PARTICLE_COLLIDERS = 64;
struct ParticleCollider
{
    float3 centre;
    uint kind;
    float4 turn;
    float3 half;
    float pad;
};

// A particle of a system that meets the scene by rays, as its step leaves it for the rays' pass
// (particle_rays.slang): where it was in the world before the step, its place in the pool, and which of the step's
// systems it is of. Counted in particleCounters[2], at most PARTICLE_RAYS a frame.
// How many stepped systems have their particles alive counted, each in particleCounters[4 + its number]
// (COUNTED_SYSTEMS in src/particle_sim.rs).
static const uint PARTICLE_COUNTED_SYSTEMS = 1024;
static const uint PARTICLE_RAYS = 65536;
struct ParticleRay
{
    float3 from;
    uint particle;
    uint system;
    uint3 pad;
};

// The blocks round the camera particles that meet the ground land on: PARTICLE_BLOCKS a side, a bit a block,
// x first, then z, then y.
static const uint PARTICLE_BLOCKS = 64;

// What a sub-emitter asks for, as the step or the rays' pass writes it for the spawn pass (particle_sim.slang's
// spawnMain): where, in the world; which of the step's systems sends them out; the speed they take on, in the world;
// and how many. Counted in particleCounters[3], at most PARTICLE_SPAWNS a frame.
static const uint PARTICLE_SPAWNS = 4096;

// Where a particle sent out at a place sets out from, in the world, and the speed it takes on besides its own
// (GpuParticlePlace in src/gpu.rs).
struct ParticlePlace
{
    float3 position;
    uint pad;
    float3 velocity;
    uint pad2;
};
struct ParticleSpawn
{
    float3 position;
    uint system;
    float3 velocity;
    uint count;
};

struct ParticleSim
{
    float time;
    float deltaTime;
    uint chunks;
    uint forceCount;
    Wind wind;
    float4 origin;
    Force forces[MAX_FORCES];
    // The colliders particles that meet the ground bounce off, the nearest; how many of rays may be written this
    // frame; and 1 when the blocks round the camera are kept in blocks.
    uint colliderCount;
    uint rayRoom;
    uint hasBlocks;
    uint pad;
    uint* blocks;
    ParticleRay* rays;
    // The first block kept, counted from its world's corner, and where that corner is in the world, with how large
    // a block is in w.
    int4 blockCorner;
    float4 blockPlace;
    ParticleCollider colliders[MAX_PARTICLE_COLLIDERS];
    // Where the next particle of each system its sub-emitters feed goes, by its room's first chunk; what they ask
    // for this frame; and how many of those there is room for, none when no system has a sub-emitter.
    uint* heads;
    ParticleSpawn* spawns;
    uint spawnRoom;
    uint spawnPad;
    ParticlePlace* places;
};

// A terrain as its patches are drawn (src/terrain.rs, shaders/terrain.slang).
static const uint TERRAIN_TILE_QUADS = 256;
static const uint TERRAIN_TILE_SAMPLES = 257;
static const uint TERRAIN_TILE_LEN = 257 * 257;
static const uint TERRAIN_PATCH_QUADS = 32;
static const uint TERRAIN_MAX_LEVELS = 12;
// The most terrains a view has; the records after its last are empty (no tiles).
static const uint MAX_TERRAINS = 64;

struct Terrain
{
    float3 corner;
    float spacing;
    // Each tile's heights, TERRAIN_TILE_LEN a tile, row after row of tiles.
    float* heights;
    uint2 tiles;
    uint material;
    // An instance of its own, for what the fragment shaders read of one.
    uint anchor;
    float uvScale;
    uint levels;
    // Each level's [start, end] its vertices slide onto the next level's grid over.
    float2 morph[TERRAIN_MAX_LEVELS];
    // Each tile's shares (terrain.slang), two words a sample: four surfaces' numbers, then their shares out of 255.
    uint2* weights;
    // Each tile's holes, TERRAIN_HOLE_WORDS words a tile, a bit a sample.
    uint* holes;
    TerrainSurface* surfaces;
    uint surfaceCount;
    // TERRAIN_HOLES when any tile has holes, TERRAIN_TRACKS when a surface takes tracks.
    uint flags;
    // How thickly each kind of grass grows (terrain_ground.slang): grassWords words a sample, a byte a kind.
    uint* grass;
    uint grassWords;
    // For a terrain without end, how far its window's tiles are turned in their slots along x, and below along z
    // (terrain_ground.slang): each tile keeps its slot as the window moves. 0 for a terrain of a set size.
    uint ringX;
    // Its dug chunks' vertices, three a triangle (terrain.slang); null where it is not dug. Which of its columns of
    // chunks are dug, a bit each, row after row, dugColumnsX a row; none where that is 0.
    DugVertex* dug;
    uint* dugColumns;
    uint dugColumnsX;
    uint ringZ;
    // Its kinds of grass as the ground takes their look past where their blades reach (terrainFarGrass in
    // terrain.slang), and how many.
    FarGrass* farGrass;
    uint farGrassCount;
    // For a far ring, its terrain's number among the view's and 1: it is cut away where that terrain's ground is
    // made (terrainCut). 0 for others.
    uint inner;
};

// One kind of a terrain's grass as the ground takes its look past where its blades reach (src/terrain.rs,
// GpuFarGrass): its tint's colours and patches' size (0 for none), its reach, its material, how much of the ground
// it hides growing fully, and its number among the terrain's densities.
struct FarGrass
{
    float3 healthy;
    float spread;
    float3 dry;
    float reach;
    uint material;
    float cover;
    uint kind;
    uint _pad;
};

// One of a terrain's surfaces: its material, one over its pictures' size in metres, how sharply it meets the
// others by their height pictures, TERRAIN_SURFACE_TRIPLANAR to be drawn from the side on steep ground, and how it
// takes tracks.
struct TerrainSurface
{
    uint material;
    float uvScale;
    float sharpness;
    uint flags;
    // How far tracks press into it, as a share of their depth, and the seconds they take to fill in again (0 never).
    float tracks;
    float fillsIn;
    // Far off, one over the larger span its pictures are drawn again at and blended in (0 for none); how much its
    // colour wanders, 0 to 1; and past how many metres it is drawn as its pictures' average colour (0 never).
    float farScale;
    float variation;
    float basemap;
    // A world of blocks' surface: how many small cubes deep its deepest sink, below 0 for the world's Relief.
    float relief;
};

static const uint TERRAIN_HOLE_WORDS = (TERRAIN_TILE_LEN + 31) / 32;

// A world of blocks as a view draws it (src/blocks.rs, blocks.slang): where its corner is and how large a block is,
// its quads, two words each (voxear_terrain::blocks::mesh), each chunk's place in blocks by its number in the pool,
// its surfaces (as a terrain's), its material where a surface has none, and the instance its fragments read.
struct BlockWorld
{
    float3 corner;
    float blockSize;
    uint2* quads;
    int4* origins;
    TerrainSurface* surfaces;
    uint surfaceCount;
    uint material;
    uint anchor;
    // BLOCKS_SMOOTH where it is drawn smooth.
    uint flags;
    // How many small cubes its faces are cut into along a block's side, 0 for none, and how many deep they sink at
    // most (blockCubes in blocks.slang).
    float voxels;
    float relief;
    // How high its sea's top is over its corner, in metres: only water faces there are drawn rough (blockSwell in
    // water.slang). Far below for a world whose water is all its sea.
    float seaTop;
    // How many points its tints are a side, 0 for none (blockTint in blocks.slang).
    uint tintSize;
    // Its blocks of parts' motions, and those of its blocks moving now (src/blocks.rs, GpuBlockMotion and
    // GpuMovingBlock), with how many of each.
    BlockMotion* motions;
    MovingBlock* moving;
    uint motionCount;
    uint movingCount;
    // Its tints round where it is seen from (src/blocks.rs, BlockTints): a square of its tint lattice's points, a
    // point every BLOCK_TINT_STEP blocks, tintSize a side from point tintCorner, each point its grass tint and then
    // its foliage tint, red, green and blue a byte each, each out of 2.
    uint* tints;
    int2 tintCorner;
    // How it is turned about its corner, as a quaternion, where it is drawn turned (BLOCKS_TURNED): blocks come loose
    // from their world, as a tree that falls.
    float4 turn;
    // Its far tints' first point, as many points a side as its near ones, BLOCK_TINT_FAR times further apart, after
    // them; int.min for none.
    int2 farTintCorner;
    // Where a world without end's rings fade into each other (voxear_terrain::blocks::RingFades, blockRingHidden in
    // blocks.slang): the clock they fade by, its coarsest ring's level, each chunk slot's times its finer columns
    // came and it went, and where its rings are round, from its corner, how far its own blocks reach and over how
    // wide a band they fade; a reach of 0 for none.
    float ringClock;
    uint ringCoarsest;
    float2* fades;
    float2 ringAt;
    float ringReach;
    float ringBand;
    // How far from the camera its grass takes the colour of the plants on it, in metres: from where they begin to
    // fade, over how far (blockCover in blocks.slang).
    float2 cover;
    // Lit by the light kept for its blocks (BLOCKS_LIT, blockCornerLight in block_quads.slang): the colour of the
    // light its blocks give, linear and as bright as it is, and over it how much of the sky's light a face with no
    // sky light takes; and each quad's corners' light, a word a quad, a byte a corner, its sky light over its block
    // light (voxear_terrain::blocks::mesh::ChunkMesh::light).
    float4 glow;
    uint* light;
    uint2 lightPad;
};

// How long a coarse column takes to fade into the finer ones over it, in seconds (voxear_terrain::blocks::
// RING_FADE_SECONDS).
static const float RING_FADE_SECONDS = 0.6;

// How many blocks apart a world's tint points are (voxear_terrain::blocks::generate::tints::TINT_STEP).
static const float BLOCK_TINT_STEP = 4.0;

// How many times further apart its far tints' points are (tints::TINT_FAR), and how many points its near ones take
// at most, after which the far ones lie.
static const float BLOCK_TINT_FAR = 16.0;
static const uint BLOCK_TINT_MOST = 65536;

// The most side the plants covering a tint point show for each square metre of ground (voxear_terrain::blocks::
// generate::tints::MOST_COVER).
static const float BLOCK_MOST_COVER = 0.5;

// A key of a block's motion: when, how far its moving parts are turned about their hinge (in radians) and moved
// along it (in sixteenths of a block), and how the way on to the next key goes (0 linear, 1 smooth, 2 step).
struct BlockMotionKey
{
    float time;
    float turn;
    float shift;
    uint ease;
};

// A block's motion, from shut to open (voxear_terrain::blocks::shape::BlockMotion): how long it lasts, how many
// keys it has, and how far a block that hangs swings at most, in radians.
struct BlockMotion
{
    float length;
    uint count;
    float swing;
    uint pad;
    BlockMotionKey keys[8];
};

// A block moving now: where it is in the world's blocks, whether it is opening (1) or shutting (0), and how long
// since it started, in seconds.
struct MovingBlock
{
    int4 at;
    float4 timing;
};

// A world of blocks drawn smooth: its pool holds triangles' corners, two pairs of words each (src/blocks.rs).
// The light kept for the blocks round the camera (src/blocks.rs, GpuLightVolume): of the world of cubes lit by it that
// the camera is in, from its block `origin`, whose lowest corner is at `corner`, blocks `blockSize` a side,
// BLOCK_LIGHT_VOLUME blocks along x, y and z, a byte each in blockLightBytes, along x, then z, then up, its sky
// light over its block light, a block that stops light BLOCK_LIGHT_SOLID; `found` 0 for none. And the colour of its
// blocks' light, linear and as bright as it is, over how much of the sky's light a face with no sky light takes.
struct BlockLightVolume
{
    int3 origin;
    uint found;
    float3 corner;
    float blockSize;
    float4 glow;
};

static const int3 BLOCK_LIGHT_VOLUME = int3(96, 48, 96);
static const uint BLOCK_LIGHT_SOLID = 0x0F;

static const uint BLOCKS_SMOOTH = 1;
static const uint BLOCKS_TURNED = 2;
static const uint BLOCKS_LIT = 4;

// A vertex of a terrain's dug ground (src/dug.rs): where it is, in metres from the terrain's corner, then the way the
// ground faces there in two 12-bit numbers folded onto an octahedron, and the surface digging laid there (0 for the
// terrain's own) in its top byte.
struct DugVertex
{
    float3 local;
    uint packed;
};

// A dug vertex's `lod`, which the fragment shaders know it by, plus the surface digging laid there.
static const uint TERRAIN_DUG = 256;
// How many of the heights' samples a column of dug chunks spans a side.
static const uint TERRAIN_DUG_COLUMN = 16;

// One kind of grass on one terrain, as a view scatters and draws it (src/grass.rs): its terrain and its kind, the
// grid of cells round the camera it is scattered over (one blade a cell at most), how far it is drawn, its sizes,
// its mesh and material, and for each of its meshes' levels of detail how far it reaches, where its blades start in
// the view's grass instances and how many there is room for.
struct GrassJob
{
    uint terrain;
    uint kind;
    int2 firstCell;
    uint2 cells;
    float cellSize;
    float drawDistance;
    float2 scale;
    uint mesh;
    uint material;
    uint lodCount;
    uint draws;
    float springsBack;
    // Six of each, one a ring (src/grass.rs, MAX_LODS).
    float lodReach[6];
    uint offsets[6];
    uint capacities[6];
    // Where its first cell's corner is in the world, cells counted from the level's middle (src/grass.rs).
    float2 corner;
    // The linear colours its blades are tinted between, in patches `spread` metres across; a spread of 0 for blades
    // left as made.
    float3 healthy;
    float spread;
    float3 dry;
    // For a kind's cards past its blades: how far its blades reach, where the cards come in; 0 for blades.
    float cardFrom;
};

// A blade as a view keeps it: where it stands, and packed, its turn (10 bits), its size between its kind's
// smallest and largest (8 bits) and its lean's x and z (7 bits each).
struct GrassBlade
{
    float3 position;
    uint packed;
};

// Each of a view's grass draws, as its vertex shader reads it: where its blades start, its job.
struct GrassDraw
{
    uint offset;
    uint job;
};

static const uint GRASS_MAX_LODS = 4;
static const uint TERRAIN_HOLES = 1;
// A terrain with a surface that tracks press into.
static const uint TERRAIN_TRACKS = 2;
static const uint TERRAIN_SURFACE_TRIPLANAR = 1;
// A surface's liquid, one of these at most, and its sparkle (terrain.slang).
static const uint TERRAIN_SURFACE_WET = 2;
static const uint TERRAIN_SURFACE_PUDDLES = 4;
static const uint TERRAIN_SURFACE_LAVA = 8;
static const uint TERRAIN_SURFACE_GLITTER = 16;
// A world of blocks' surface of leaves or of a vine: with no picture, drawn as small leaves (blocks.slang).
static const uint TERRAIN_SURFACE_LEAFY = 32;
// A world of blocks' look's twin: each of its faces one block, with the look that creeps over its edge (blocks.slang).
static const uint TERRAIN_SURFACE_MIXED = 64;
// A world of blocks' surface's tint (src/terrain.rs, SurfaceLook::tint): two bits from the eighth, 1 its biome's grass
// tint and 2 its foliage tint (blockTint in blocks.slang).
static const uint TERRAIN_SURFACE_TINT_SHIFT = 7;
// A world of blocks' surface the plants on it colour far off, where they are not drawn (blockCovered in blocks.slang).
static const uint TERRAIN_SURFACE_COVERED = 512;
// A surface's pictures laid in hexagons, each moved and turned (terrainLaid in terrain_ground.slang).
static const uint TERRAIN_SURFACE_HEX = 1024;

// A patch: its corner in the terrain's space, how wide, and level | terrain << 8.
struct TerrainPatch
{
    float2 origin;
    float size;
    uint packed;
};

// A Portal's opening (src/portals.rs's GpuPortalQuad): its corners as the view sees them, and its mist's colour
// with how much of it covers the far side.
struct PortalQuad
{
    float4 corners[4];
    float4 mist;
};

// A skinned part's skinning this frame (src/skinning.rs): where its mesh's vertices and skin start, where its
// bones' matrices start among the frame's, where its posed vertices go, how many, and its first thread group.
struct SkinJob
{
    uint source;
    uint skin;
    uint matrices;
    uint output;
    uint count;
    uint firstGroup;
    // Where its mesh's blend shapes' block starts, plus one, 0 for none worn; where its weights start.
    uint shapes;
    uint weights;
};

// A view's Voxel Volumes, as voxels.slang walks them (src/voxel_volume.rs).
static const uint MAX_VOXEL_VOLUMES = 64;

struct VoxelVolume
{
    uint* sectors;
    uint* bricks;
    uint* materials;
    uint* palette;
    int3 sectorCount;
    float voxel;
    // Its least corner, in the world.
    float3 corner;
    // 1 where any of its colours has a finish of its own, kept in its palette (voxelFinishOf in voxels.slang); 0 for
    // all matte, which skips looking.
    float shines;
    // An endless volume's window (src/voxel_volume/endless.rs): its least sector in the world, which its corner is
    // the place of; whether it is one; and a sector with nothing in it, for one of the window's slots not yet made
    // for the sector the walk is in.
    int3 windowSector;
    uint windowed;
    uint* emptySector;
    // An endless volume's slots' pages of bricks in its shared room: each slot's sixty-eight, sixty-four bricks a page
    // (VOXEL_SLOT_PAGES in voxels.slang).
    uint* pages;
    // Where its palette's shades of water start, and one, none where it has no voxels of water, and how many shades
    // there are from shallow to deep (src/voxel_volume/rivers.rs).
    uint water;
    uint shades;
    // How many sectors of each of an endless volume's columns its window keeps entries for: a band round its ground,
    // each in the layer its height in sectors wraps to.
    uint layers;
    // For a ring, where the ring inside it is among the volumes, and one: none for 0.
    uint finer;
    // A ring's hole: the box the ring inside it has placed all of within its outer box, which the walk passes over, in
    // its voxels from its corner along X and Z, least then most; none where the most is not past the least.
    float4 hole;
    // A ring's outer box, a square round the camera past which it draws nothing; within it, it draws the columns it
    // has placed, and the ring round it the rest. In the same voxels; none where the most is not past the least.
    float4 outer;
    // How it is turned about its corner with its Obj, as a quaternion: all 0 for not turned, as an endless one never is.
    float4 turn;
    // Where its corner was and how it was turned the frame before, where it has moved since and was drawn then
    // (`moved` 1): a voxel's motion is its own as well as the camera's. 0 for one that hasn't, as an endless one.
    float3 wasCorner;
    uint moved;
    float4 wasTurn;
    // For a ring, which column each slot of its window holds placed, in its sectors along X and Z (voxelRingHeld);
    // and the ring inside it's, which the CPU finds `finer` by.
    int2* held;
    uint64_t finerHeld;
};

// `v` turned by the quaternion `q`; unturned by one of all 0.
float3 voxelTurned(float4 q, float3 v)
{
    float3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

// A way or a place from the corner of the world, in `volume`'s own frame: what its voxels' grid runs along.
float3 voxelInto(VoxelVolume volume, float3 v)
{
    return voxelTurned(float4(-volume.turn.xyz, volume.turn.w), v);
}

// A way in `volume`'s own frame, in the world's.
float3 voxelOutOf(VoxelVolume volume, float3 v)
{
    return voxelTurned(volume.turn, v);
}

struct VoxelVolumes
{
    uint count;
    // One coarse ray every `coarseStep` pixels, `coarseSize` of them, each the metres it went before meeting a brick.
    uint coarseStep;
    uint2 coarseSize;
    float* coarse;
    float lodScale;
    // Whether the depth pass keeps what each pixel's ray met in `seen`, `seenWidth` pixels a row, for the opaque pass
    // to shade without walking it again: the cell's x and y, its z with its level, side and volume, how far in
    // metres, and the frame's number and one.
    uint seenOn;
    uint4* seen;
    uint seenWidth;
    // Whether the sun reaches each pixel past the voxels (voxelShadowFragment in voxels.slang), for whatever the depth
    // passes drew there, 1 lit and 0 in a voxel's shadow: a texture, or NO_TEXTURE where no such pass is drawn.
    uint shadowMask;
    // The light kept round the camera for the voxels (voxelLightAround), a cell a brick: each cell's light, its sky's
    // in the low byte, its voxels' glow's over it and that glow's colour over those as 5, 6 and 5 bits; and what lets
    // light through each cell (voxelLightCells in voxels.slang). Where cell 0 is, how wide a cell is (0 with none kept)
    // and how many cells there are along each axis.
    uint* light;
    uint2* lightCells;
    float3 lightCorner;
    float lightCell;
    int3 lightSize;
    // Whether the depth pass keeps the first see-through voxel each pixel's ray passed through, in `glass`, as it
    // keeps what it met in `seen`: how far in metres, its side, volume and colour, and the frame's number and one.
    uint glassOn;
    uint4* glass;
    // Which of the first lamps of each pixel's cluster the voxels stand in the way of (voxelShadowFragment): a texture,
    // or NO_TEXTURE; and the sun's shadows of the voxels round the camera from above (voxelSunMap), where kept.
    uint lampMask;
    uint sunMapOn;
    float* sunMap;
    // Where `glass` was kept this frame, how far off in metres what is opaque behind it is (voxelShadowFragment).
    float* behind;
    // The ground past the last ring of the first endless volume, where it has one, else none.
    VoxelHorizon* horizon;
    VoxelVolume volumes[MAX_VOXEL_VOLUMES];
};

// A square of water over an endless Voxel Volume's rivers and lakes (src/voxel_volume/rivers.rs): its least corner
// along x and z and how wide it is; which of its corners, (0, 0), (1, 0), (0, 1) and (1, 1), have water, a bit each;
// how high its corners are; which way and how fast it flows, in metres a second; and how churned each corner is below
// a waterfall, a byte each. A square a waterfall pours over has in place of its heights the height of the fall's top,
// how far it falls and how fast it leaves the lip, and how far along the fall each corner is, a byte each.
struct VoxelWater
{
    float2 corner;
    float size;
    uint wet;
    float4 heights;
    float2 flow;
    uint churn;
    uint along;
};

// A print ghost (src/print_ghost.rs): from its print's voxels to the world, its tint (rgb, how much), its outline's
// colour, how see-through it is in front of the scene and behind it, its outline's width in pixels, and its faces.
struct PrintGhost
{
    Mat4 toWorld;
    float4 tint;
    float4 outline;
    float opacity;
    float behind;
    float outlineWidth;
    uint firstFace;
    uint faceCount;
    uint pad0;
    uint pad1;
    uint pad2;
};

// A face of a print ghost's skin (GpuGhostFace in src/gpu.rs).
struct GhostFace
{
    uint cornerXY;
    uint cornerZWay;
    uint size;
    uint colour;
};

// A plant of a Foliage as the GPU keeps it: where it stands in its Obj, its size, how it is turned (a quaternion of
// four signed 16-bit parts) and its tint (RGBA8, 0 for none).
struct Plant
{
    float3 position;
    float scale;
    uint2 rotation;
    uint tint;
    uint pad;
};

// What every plant of one Foliage shares this frame: where its Obj is, its mesh and material, from how far it fades
// out and is gone, and its impostor's quad, material and sphere, and from how far it takes over.
struct PlantKind
{
    Mat4 model;
    uint mesh;
    uint material;
    float2 fade;
    uint impostorMesh;
    uint impostorMaterial;
    float impostorFrom;
    uint pad;
    float4 impostorSphere;
};

// A chunk of plants sent this frame: where its plants start in the pool and how many, where their instances start
// after the first plant's, its Foliage's kind, and the flags its instances take.
struct PlantJob
{
    uint first;
    uint count;
    uint instance;
    uint kind;
    uint flags;
    uint pad0;
    uint pad1;
    uint pad2;
};

// This frame's plants: the view's camera, how many chunks, and where their instances start and how many.
struct PlantHeader
{
    float3 camera;
    uint jobs;
    uint first;
    uint count;
    uint2 pad;
};

// A decal (src/decals.rs's GpuDecal): its box from a cube a unit across and back, the colour it tints with and how
// much it shows, the colour it glows as bright as it glows and how much it fades on surfaces turned away, its
// picture or NO_TEXTURE and which built-in one, and how many square pixels across it is drawn in, 0 for smooth.
struct GpuDecal
{
    Mat4 model;
    Mat4 inverse;
    float4 color;
    float4 glow;
    uint picture;
    uint builtin;
    uint pixels;
    uint pad;
};

// A 2D quad (src/sprites.rs's GpuSprite): where its middle is and its two half sides in the world, its flags, the
// part of its picture it shows (corner and size, a size below 0 flipped), its tint, its picture and normal map, the
// terrains at its four corners for a blended tile (SPRITE_BLENDED), the shadow caster it belongs to, and for a
// blended tile its display cell and how many art pixels a cell is.
struct GpuSprite
{
    float3 center;
    uint flags;
    float2 axisX;
    float2 axisY;
    float4 uv;
    float4 color;
    uint texture;
    uint normal;
    uint corners;
    uint caster;
    float4 extra;
};

// A 2D light (src/sprites.rs's GpuLight2D): global, point, spot or freeform, and the edges of a freeform one's
// shape among the 2D edges.
struct GpuLight2D
{
    float2 position;
    float inner;
    float outer;
    float3 color;
    float intensity;
    float2 direction;
    float cosInner;
    float cosOuter;
    uint kind;
    float shadow;
    uint firstEdge;
    uint edgeCount;
    float height;
    float falloff;
    float2 pad;
};

// An edge in the 2D plane: of a freeform light's shape, or of a shadow caster, which it names.
struct GpuEdge2D
{
    float2 a;
    float2 b;
    uint caster;
    uint3 pad;
};

// A terrain a blended tilemap draws from (src/sprites.rs's GpuTerrain2D): its plain tile, how rough its edge is and
// over how many art pixels its noise changes, and the tile's place in its picture and size in pixels.
struct GpuTerrain2D
{
    uint texture;
    uint flags;
    float noise;
    float scale;
    float4 uv;
    float2 pixels;
    float2 pad;
};

// A light drawn as a glowing point far off (src/gpu.rs's GpuFarLight): where it is, how far it lights, its radiance
// faded for the view, whether it shines one way only, along direction, and how wide its point is, in pixels at 1080
// rows.
struct GpuFarLight
{
    float3 position;
    float range;
    float3 color;
    uint oneWay;
    float3 direction;
    float size;
};

struct Buffers
{
    Instance* instances;
    Mesh* meshes;
    Vertex* vertices;
    Material* materials;
    Light* lights;
    DrawCommand* draws;
    uint* drawCount;
    uint* drawInstances;
    uint* visibility;
    uint* stats;
    uint* clusters;
    uint* lodState;
    float* exposure;
    UiQuad* uiQuads;
    DebugLine* debugLines;
    Meshlet* meshlets;
    uint* meshletVertices;
    uint* meshletTriangles;
    DrawCommand* meshletDraws;
    uint* meshletDrawInstances;
    // The meshlets the cull queued for the meshlet pass, laid out as the
    // meshlet lists are: each as its draw (as drawInstances) and its place
    // in the draw's LOD.
    uint2* meshletWork;
    // Every LOD's indices, counting from its mesh's first vertex.
    uint* indices;
    // Without ray tracing: the meshes' hierarchies, the table of where each
    // mesh's start (nodes, order), and this frame's hierarchy of instances.
    BvhNode* bvhNodes;
    uint* bvhOrder;
    uint2* bvhTable;
    BvhNode* sceneNodes;
    TraceInstance* sceneInstances;
    // The grid of pushes through foliage, each cell's push along x and z, how high what made it stood and how far
    // up and down from there it reaches (foliage_push.slang).
    float4* foliagePushes;
    // Under the atmosphere, the sun's light and the sky's, once a frame (atmosphere.slang's SkyLight); else null.
    SkyLight* skyLight;
    // Each material's custom shader's properties, MATERIAL_PROPERTIES a material.
    float4* materialProperties;
    // The sea's spectrum, each wave's h0(k) and h0*(-k), N×N a cascade; and its FFT's rows, four fields each.
    float4* oceanSpectrum;
    float2* oceanFft;
    // This frame's Pools, Streams, then Dry Areas; and the points along its Streams.
    WaterBody* waterBodies;
    StreamPoint* streamPoints;
    DebugTriangle* debugTriangles;
    ParticleSystem* particleSystems;
    Smoke* smokes;
    uint* smokeCells;
    float4* smokeHoles;
    // This frame's mists, and their trails' points: where, and how old in seconds.
    Mist* mists;
    float4* mistPoints;
    // Dicing (dice.slang): the displaced instances in view, the counts and
    // dispatches, the split triangles, and each piece with its draw.
    uint* dicedInstances;
    uint* diceCounts;
    uint4* diceSplits;
    uint4* dicePatches;
    uint4* diceDraws;
    // Skinned meshes' vertices' bones, two joints or two weights to a word; and the frame's bones' matrices,
    // three rows each (skinning.slang).
    uint4* skins;
    float4* skinMatrices;
    // This frame's UI panels in this view (ui.slang).
    UiPanel* uiPanels;
    // This view's terrains: each draw list's first patch, then each list's count; the terrains; their patches.
    uint* terrainLists;
    Terrain* terrains;
    TerrainPatch* terrainPatches;
    // The values the UI's shaded backgrounds read (ui_effects.slang, ui_custom.slang).
    float4* uiValues;
    // This view's grass (grass.slang): its jobs, its draws' indirect commands, its blades, and its draws.
    GrassJob* grassJobs;
    DrawCommand* grassArgs;
    GrassBlade* grassBlades;
    GrassDraw* grassDraws;
    // This view's tracks in the ground round its camera (tracks.slang): how deep each texel was pressed, and when.
    float2* tracks;
    // This view's worlds of blocks (blocks.slang).
    BlockWorld* blockWorlds;
    // Simulated particles (particle_sim.slang): the pool of them; the chunks a frame steps, each its system and its
    // first particle among the system's; what the pass reads of the frame; and its counters, how many are alive.
    Particle* particles;
    uint2* particleChunks;
    ParticleSim* particleSim;
    uint* particleCounters;
    // The systems as the pass that steps them reads them, in its own order.
    ParticleSystem* particleSteps;
    // The pool again, read as the points of particles' trails.
    float3* particleTrails;
    // The strikes of systems that report them (PARTICLES_HITS), counted in particleCounters[1].
    ParticleHit* particleHits;
    // This view's Portals' openings (portal.slang).
    PortalQuad* portalQuads;
    // What the weather has left lying by place, how high what stops the rain is near the viewer, and how deep the
    // sea is (src/weather_maps.rs): a header, then each grid's cells.
    uint* weatherMaps;
    // This frame's reflection probes, in the order shading takes them (reflection_probes.slang).
    ReflectionProbe* reflectionProbes;
    // Each vertex's lightmap UVs, where its mesh has them, at the vertex's own place (src/assets.rs).
    float2* lightmapUvs;
    // This frame's instances' baked light (lightmaps.slang), and a lightmap bake's work (light_bake.slang).
    BakedInstance* bakedInstances;
    BakeJob* bakeJob;
    // The light kept for the blocks round the camera, and its blocks' light, a byte each (blockLightAround in
    // shading.slang).
    BlockLightVolume* blockLight;
    uint* blockLightBytes;
    // The frame a worn shader pack's surface programs read (shader_pack_surface.slang); null with none worn.
    PackFrame* packFrame;
    // Last frame's bones' matrices, laid out as skinMatrices, for the motion of what is posed by its bones.
    float4* skinMatricesBefore;
    // Posed vertices' own pool, which skinning writes and posed instances read; this frame's skinning jobs, and
    // each thread group's job (skinning.slang).
    Vertex* posedVertices;
    SkinJob* skinJobs;
    uint* skinGroups;
    // Every baked clip's matrices, laid out as skinMatrices (src/baked_clips.rs).
    float4* bakedMatrices;
    // This view's Voxel Volumes (voxels.slang).
    VoxelVolumes* voxelVolumes;
    // The water over endless Voxel Volumes' rivers and lakes, a square at a time (voxelWaterVertex in water.slang).
    VoxelWater* voxelWater;
    // This frame's print ghosts and their faces (print_ghost.slang).
    PrintGhost* printGhosts;
    GhostFace* ghostFaces;
    // Every mesh's blend shapes, a block of words each, and the weights this frame's skinning jobs wear
    // (src/blend_shapes.rs, skinning.slang).
    uint* shapes;
    float* shapeWeights;
    // This frame's Distortions in the world, the nearest first (post.slang's distortionFragment).
    Distortion* distortions;
    // This view's plants of every Foliage, made into instances by plants.slang (src/foliage.rs).
    PlantHeader* plantHeader;
    PlantJob* plantJobs;
    PlantKind* plantKinds;
    Plant* plantRecords;
    // Every plant's grid of cubes, and this view's voxel impostors by their places among the instances
    // (plant_voxels.slang).
    uint* plantVoxels;
    uint* plantVoxelList;
    // The order this view draws each sorted Particle System's particles in, the farthest first: a run of
    // PARTICLE_MOST_SORTED a system, from its sortFirst (particles.slang's sortMain).
    uint* particleOrder;
    // What fog particles added into each froxel of this view's fog volume, four words a froxel: how thick, then its
    // red, green and blue each times that (particles.slang's fogMain).
    uint* particleFog;
    // How fast flat particles crossed each tile of PARTICLE_MOTION_TILE pixels of this view since last frame, from 0
    // to 255, rows of the view's width in tiles (particles.slang's motionMain); TAA keeps less history there.
    uint* particleMotion;
    // The decals this view draws, push.maxDraws of them (src/decals.rs).
    GpuDecal* decals;
    // This view's 2D quads, push.maxDraws of them, its 2D lights and their edges, and the terrains its blended
    // tilemaps draw from (src/sprites.rs).
    GpuSprite* sprites;
    GpuLight2D* lights2d;
    GpuEdge2D* edges2d;
    GpuTerrain2D* terrains2d;
    // The lights this view draws as glowing points far off, push.maxDraws of them in their own pass
    // (src/far_lights.rs, far_lights.slang).
    GpuFarLight* farLights;
    // This frame's global shader values, SHADER_GLOBALS of them, which scripts set and every custom shader reads
    // (read through each [Globals] struct's now()); null where none are.
    float4* shaderGlobals;
};

static const uint PARTICLE_MOTION_TILE = 16;
static const uint PARTICLE_MOTION_TILES = 240 * 135;

// The tile of the particles' motion a pixel of the view is in, or PARTICLE_MOTION_TILES past the list.
uint particleMotionTile(Frame* frame, int2 pixel)
{
    uint wide = (frame->viewport.x + PARTICLE_MOTION_TILE - 1) / PARTICLE_MOTION_TILE;
    uint at = uint(pixel.y) / PARTICLE_MOTION_TILE * wide + uint(pixel.x) / PARTICLE_MOTION_TILE;
    return any(pixel < 0) || at >= PARTICLE_MOTION_TILES ? PARTICLE_MOTION_TILES : at;
}

static const uint INSTANCE_BONES_WEIGHED = 1;
static const uint INSTANCE_BONES_BAKED = 2;
static const uint INSTANCE_BONES_BAKED_BEFORE = 4;
// One that wears blend shapes as it is posed, and one that did last frame.
static const uint INSTANCE_BONES_SHAPED = 8;
static const uint INSTANCE_BONES_SHAPED_BEFORE = 16;

struct Push
{
    Frame* frame;
    Buffers* buffers;
    uint texture;
    uint maxDraws;
    uint list;
    uint output;
    uint2 size;
    uint level;
    // DRAWS_INSTANCES or DRAWS_MESHLETS.
    uint source;
    uint4 textures;
};

[[vk::push_constant]] ConstantBuffer<Push> push;

Buffers* buffers()
{
    return push.buffers;
}

// How much of the sky's light from all round something lit by the light kept for blocks takes, by its sky light `sky`
// from 0 to 1, the darkest `darkest` of it: little in the dark, all of it under open sky, each step less of it the
// deeper in it is.
float blockSkyShare(float sky, float darkest)
{
    return lerp(darkest, 1.0, sky * sky);
}

// How much of its blocks' light it takes, by its block light from 0 to 1: falling off as the light of a lamp does,
// block by block from where it is given.
float blockGlowShare(float glow)
{
    return glow * glow;
}

// How much of the sun it takes, by its sky light `sky` from 0 to 1, where `shadowed` says the sun's shadows reach it:
// within them, all where any of the sky reaches it, as they say the rest, so no sun leaks into a cave through what
// the shadows miss; past them, as much as it is open to the sky, in place of the shadows.
float blockSunShare(float sky, bool shadowed)
{
    float steps = sky * 15.0;
    return shadowed ? saturate((steps - 1.0) / 4.0) : smoothstep(9.0, 14.5, steps);
}

// The sky light and block light at `position`, each from 0 to 1, in the light kept for the blocks round the camera
// (BlockLightVolume): read between the eight blocks round it that let light in, so it runs smoothly from block to
// block and never takes the dark inside a wall; and the colour of its blocks' light. False where no light is kept
// there; open sky past the blocks kept, and none deep in a wall.
bool blockLightAround(float3 position, out float2 lit, out float4 glow)
{
    lit = float2(1.0, 0.0);
    glow = 0.0;
    BlockLightVolume* volume = buffers()->blockLight;
    if (volume == nullptr || volume->found == 0)
    {
        return false;
    }
    float3 at = (position - volume->corner) / volume->blockSize - 0.5;
    int3 low = int3(floor(at));
    if (any(low < int3(-1)) || any(low >= BLOCK_LIGHT_VOLUME))
    {
        return false;
    }
    float3 f = at - float3(low);
    float2 sum = 0.0;
    float weight = 0.0;
    for (uint corner = 0; corner < 8; corner++)
    {
        int3 step = int3(corner & 1, (corner >> 1) & 1, corner >> 2);
        int3 cell = low + step;
        uint light = 0xF0;
        if (all(cell >= int3(0)) && all(cell < BLOCK_LIGHT_VOLUME))
        {
            uint index = (uint(cell.y) * uint(BLOCK_LIGHT_VOLUME.z) + uint(cell.z)) * uint(BLOCK_LIGHT_VOLUME.x) + uint(cell.x);
            light = (buffers()->blockLightBytes[index >> 2] >> ((index & 3) * 8)) & 0xFF;
        }
        if (light == BLOCK_LIGHT_SOLID)
        {
            continue;
        }
        float3 share = lerp(1.0 - f, f, float3(step));
        float w = share.x * share.y * share.z;
        sum += w * float2(float(light >> 4), float(light & 15)) / 15.0;
        weight += w;
    }
    glow = volume->glow;
    lit = weight > 1e-4 ? sum / weight : float2(0.0, 0.0);
    return true;
}

// A cell of the voxels' light lets as many fifteenths of the light through to the next along x, y and z as the low
// three nibbles of its first word say (voxelLightCells in voxels.slang), is open by as many as the next, and is solid
// where that is 0.
static const uint VOXEL_CELL_OPEN_SHIFT = 12u;

// The sky light and glow at `position`, on a surface facing `normal`, each from 0 to 1, in the light kept round the
// camera for the voxels, and the glow's colour, as bright as its brightest channel: read between the cells round it
// that are not solid along the two axes the surface lies along, and from the cell in front of it along the third, so a
// wall's face takes the light of the air before it and never what is behind the wall. False where none is kept.
bool voxelLightAround(float3 position, float3 normal, out float2 lit, out float3 colour)
{
    lit = float2(1.0, 0.0);
    colour = 0.0;
    VoxelVolumes* voxels = buffers()->voxelVolumes;
    if (voxels == nullptr || voxels->count == 0 || voxels->lightCell <= 0.0)
    {
        return false;
    }
    float3 n = abs(normal);
    int axis = n.x >= n.y && n.x >= n.z ? 0 : (n.y >= n.z ? 1 : 2);
    float3 inCells = (position + normal * (0.25 * voxels->lightCell) - voxels->lightCorner) / voxels->lightCell;
    float3 at = inCells - 0.5;
    int3 low = int3(floor(at));
    low[axis] = int(floor(inCells[axis]));
    if (any(low < int3(-1)) || any(low >= voxels->lightSize))
    {
        return false;
    }
    float3 f = at - float3(low);
    float2 sum = 0.0;
    float3 tint = 0.0;
    float weight = 0.0;
    for (uint corner = 0; corner < 8; corner++)
    {
        int3 step = int3(corner & 1, (corner >> 1) & 1, corner >> 2);
        if (step[axis] != 0)
        {
            continue;
        }
        int3 cell = low + step;
        if (any(cell < int3(0)) || any(cell >= voxels->lightSize))
        {
            continue;
        }
        uint index = uint((cell.y * voxels->lightSize.z + cell.z) * voxels->lightSize.x + cell.x);
        float open = float((voxels->lightCells[index].x >> VOXEL_CELL_OPEN_SHIFT) & 15u) / 15.0;
        if (open <= 0.0)
        {
            continue;
        }
        float3 share = lerp(1.0 - f, f, float3(step));
        share[axis] = 1.0;
        // A cell mostly solid counts for less, as its air is the least of what is round the point.
        float w = share.x * share.y * share.z * (0.25 + 0.75 * open);
        uint light = voxels->light[index];
        float2 here = float2(float(light & 255u), float((light >> 8) & 255u)) / 255.0;
        float3 hue = float3(float((light >> 27) & 31u) / 31.0, float((light >> 21) & 63u) / 63.0, float((light >> 16) & 31u) / 31.0);
        sum += w * here;
        tint += w * here.y * hue;
        weight += w;
    }
    if (weight <= 1e-4)
    {
        return false;
    }
    lit = sum / weight;
    float most = max(max(tint.r, tint.g), max(tint.b, 1e-4));
    colour = tint / most;
    return true;
}

// How many lamps of a pixel's cluster the voxels' shadows pass looks for in the voxels' way, a bit each.
static const uint VOXEL_LAMP_BITS = 24;

// What of the `i`th lamp of its cluster's light reaches the pixel past the voxels, as the voxels' shadows pass found:
// none where they stand in its way, the colour of their glass where it came through it, all of it otherwise.
float3 voxelLampThrough(float2 pixel, uint i)
{
    VoxelVolumes* voxels = buffers()->voxelVolumes;
    if (voxels == nullptr || voxels->count == 0 || voxels->lampMask == NO_TEXTURE || i >= VOXEL_LAMP_BITS)
    {
        return 1.0;
    }
    // Kept at half the picture's size.
    float4 mask = textures[NonUniformResourceIndex(voxels->lampMask)].Load(int3(int2(pixel) / 2, 0));
    if (((uint(mask.r) >> i) & 1u) != 0u)
    {
        return 0.0;
    }
    if (((uint(mask.g) >> i) & 1u) == 0u)
    {
        return 1.0;
    }
    uint tint = uint(mask.b);
    return float3(tint & 255u, (tint >> 8) & 255u, (tint >> 16) & 255u) / 255.0;
}

// The colour of the glass of voxels the sun came through to the pixel, white where none.
float3 voxelSunTint(float2 pixel)
{
    VoxelVolumes* voxels = buffers()->voxelVolumes;
    if (voxels == nullptr || voxels->count == 0 || voxels->shadowMask == NO_TEXTURE)
    {
        return 1.0;
    }
    return textures[NonUniformResourceIndex(voxels->shadowMask)].Load(int3(int2(pixel), 0)).gba;
}

// The voxels' sun map (voxelSunMap in voxels.slang): VOXEL_SUN_MAP texels a side over a square VOXEL_SUN_MAP_SPAN
// metres across, facing the sun VOXEL_SUN_MAP_HEIGHT metres towards it from the camera, on whole texels so it keeps
// still as the camera moves: as high as the voxels' own shadow rays reach, so it holds the tallest trees' crowns.
// Its shadows fade out over its last VOXEL_SUN_MAP_FADE texels each way, so none ends in a line where it ends.
static const uint VOXEL_SUN_MAP = 256;
static const float VOXEL_SUN_MAP_SPAN = 64.0;
static const float VOXEL_SUN_MAP_HEIGHT = 128.0;
static const float VOXEL_SUN_MAP_FADE = 24.0;

void voxelSunMapBasis(Frame* frame, out float3 origin, out float3 right, out float3 up)
{
    float3 toSun = -frame->sunDirection;
    right = normalize(cross(abs(toSun.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0), toSun));
    up = cross(toSun, right);
    float texel = VOXEL_SUN_MAP_SPAN / float(VOXEL_SUN_MAP);
    float3 c = frame->cameraPosition;
    origin = right * (floor(dot(c, right) / texel) * texel) + up * (floor(dot(c, up) / texel) * texel)
        + toSun * (dot(c, toSun) + VOXEL_SUN_MAP_HEIGHT);
}

// Whether the sun reaches `position` past the voxels, by the sun map: 1 where it does, or past the map, 0 where not.
// For fog, particles and water; what the depth passes drew takes the voxels' shadows pass's, to the voxel.
float voxelSunLit(float3 position)
{
    VoxelVolumes* voxels = buffers()->voxelVolumes;
    if (voxels == nullptr || voxels->count == 0 || voxels->sunMapOn == 0u)
    {
        return 1.0;
    }
    Frame* frame = push.frame;
    float3 origin;
    float3 right;
    float3 up;
    voxelSunMapBasis(frame, origin, right, up);
    float3 off = position - origin;
    float2 at = (float2(dot(off, right), dot(off, up)) / VOXEL_SUN_MAP_SPAN + 0.5) * float(VOXEL_SUN_MAP);
    float edge = min(min(at.x, at.y), float(VOXEL_SUN_MAP) - max(at.x, at.y));
    if (edge <= 0.0)
    {
        return 1.0;
    }
    float along = dot(off, frame->sunDirection);
    // Each of the four texels round it lit or not, blended by how near it is to each, so the shadow's edge is as soft
    // as a texel rather than stepped; half a metre's grace, as the map is a texel of 25 cm and its walk a group's or
    // a brick's.
    float2 p = at - 0.5;
    int2 low = int2(floor(p));
    float2 f = p - float2(low);
    float lit = 0.0;
    for (uint corner = 0; corner < 4; corner++)
    {
        int2 step = int2(corner & 1u, corner >> 1);
        uint2 t = uint2(clamp(low + step, int2(0), int2(VOXEL_SUN_MAP - 1)));
        float share = (step.x != 0 ? f.x : 1.0 - f.x) * (step.y != 0 ? f.y : 1.0 - f.y);
        lit += voxels->sunMap[t.y * VOXEL_SUN_MAP + t.x] < along - 0.5 ? 0.0 : share;
    }
    return lerp(1.0, lit, saturate(edge / VOXEL_SUN_MAP_FADE));
}

// How far along a view ray the air's light from the sun is looked at for the voxels' shadows, in metres, and at how
// many places: past that, and past the sun map, the air is taken as lit.
static const float VOXEL_HAZE_REACH = 96.0;
static const uint VOXEL_HAZE_SAMPLES = 8;

// How much of the air along the view ray from `eye` along `direction`, `metres` long, the sun reaches past the voxels,
// by the sun map: 1 where all of it does. Looked at VOXEL_HAZE_SAMPLES places along the first VOXEL_HAZE_REACH
// metres, moved on by each pixel's own amount, `pixel`, and each frame, which the anti-aliasing evens out.
float voxelSunLitAlong(Frame* frame, float3 eye, float3 direction, float metres, float2 pixel)
{
    if (metres <= 0.0)
    {
        return 1.0;
    }
    float reach = min(metres, VOXEL_HAZE_REACH);
    float2 p = pixel + float(frame->frameIndex % 64u) * float2(5.588238, 5.588238);
    float jitter = frac(52.9829189 * frac(dot(p, float2(0.06711056, 0.00583715))));
    float lit = 0.0;
    for (uint i = 0; i < VOXEL_HAZE_SAMPLES; i++)
    {
        float t = reach * (float(i) + jitter) / float(VOXEL_HAZE_SAMPLES);
        lit += voxelSunLit(eye + direction * t);
    }
    return (lit / float(VOXEL_HAZE_SAMPLES) * reach + (metres - reach)) / metres;
}

// How bright the voxels' glow is at its brightest, and how dark it is where none of the sky's light reaches, as the
// light kept for blocks has them by default (BlockLight and DARKEST_SKY in src/blocks.rs).
static const float VOXEL_GLOW_BRIGHTNESS = 1.0;
static const float VOXEL_DARKEST_SKY = 0.012;

// voxelLightAround as blockLightAround gives it: the sky light and glow from 0 to 1, and the glow's colour as bright as
// it is with the darkest of the sky's light under it.
bool voxelLitAround(float3 position, float3 normal, out float2 lit, out float4 glow)
{
    float3 colour;
    // With the GI on, its probes, which the voxels' rays reach, light what is round the voxels in its place.
    if (push.frame->ddgi.enabled != 0u)
    {
        lit = float2(1.0, 0.0);
        glow = 0.0;
        return false;
    }
    bool found = voxelLightAround(position, normal, lit, colour);
    glow = float4(colour * VOXEL_GLOW_BRIGHTNESS, VOXEL_DARKEST_SKY);
    return found;
}

// Whether a lamp's shadow list, or the two-sided one beside it, holds anything this frame.
bool lampListDrawn(uint slot)
{
    uint list = LIST_LOCAL_SHADOW + slot;
    return buffers()->drawCount[drawCountIndex(list)] != 0 || buffers()->drawCount[drawCountIndex(twoSidedShadow(list))] != 0;
}

// ---------------------------------------------------------------- The weather's grids (src/weather_maps.rs)

// How much colder the air is a metre higher, in °C.
static const float WEATHER_LAPSE = 0.0065;
// A cell with nothing over it, and the deepest a sea floor's grid tells of.
static const float WEATHER_OPEN = -1.0e30;
static const float WEATHER_FLOOR_REACH = 16.0;

// The words before the grids' cells (weather_maps::HEADER).
static const uint WEATHER_HEADER = 20;

// Grid `slot`'s side (0 for none), how wide a cell is, its corner along x and z, and where its cells start: the lying
// grid 0, cover 1, the sea floor 2 and the far ice 3, whose four words follow where the others' cells start.
bool weatherGrid(uint slot, out uint side, out float cell, out float2 corner, out uint start)
{
    uint* maps = buffers()->weatherMaps;
    uint head = slot < 3 ? slot * 4 : 16;
    side = maps[head];
    cell = asfloat(maps[head + 1]);
    corner = float2(asfloat(maps[head + 2]), asfloat(maps[head + 3]));
    start = maps[12 + slot];
    return side > 0 && start >= WEATHER_HEADER;
}

// How much snow lies at `height` in a lying cell (Lying::snow_at): the cell's own, more of what fell where it is
// colder, none where it is warm, and snow that never melts where it is bitter.
float lyingSnow(uint bytes, float celsius, float cellHeight, float height)
{
    float t = celsius + WEATHER_LAPSE * (cellHeight - height);
    float snow = float((bytes >> 8) & 0xFF) / 255.0;
    float fallen = float((bytes >> 16) & 0xFF) / 255.0;
    float cold = 1.0 - smoothstep(0.0, 2.0, t);
    float kept = max(snow, fallen * cold) * (1.0 - smoothstep(1.5, 4.0, t));
    return saturate(max(kept, 0.9 * (1.0 - smoothstep(-9.0, -4.0, t))));
}

// How wet a surface at `height` is in a lying cell (Lying::wet_at).
float lyingWet(uint bytes, float celsius, float cellHeight, float height)
{
    float t = celsius + WEATHER_LAPSE * (cellHeight - height);
    return float(bytes & 0xFF) / 255.0 * smoothstep(-1.0, 1.0, t);
}

// What the weather has left lying at `world`, blended between the cells round it: wet, snow by its height, and how
// much of the sea is frozen; and in w, how far inside the grid it is, 1 well in and 0 at its edge and beyond.
float4 lyingAt(float3 world)
{
    uint side;
    float cell;
    float2 corner;
    uint start;
    if (!weatherGrid(0, side, cell, corner, start))
    {
        return 0.0;
    }
    float2 at = (world.xz - corner) / cell;
    float inside = saturate(min(min(at.x, at.y), min(float(side) - at.x, float(side) - at.y)) / 2.0);
    if (inside <= 0.0)
    {
        return 0.0;
    }
    float2 low = floor(at - 0.5);
    float2 part = at - 0.5 - low;
    uint* maps = buffers()->weatherMaps;
    float3 sum = 0.0;
    for (uint n = 0; n < 4; n++)
    {
        int2 c = clamp(int2(low) + int2(n & 1, n >> 1), 0, int(side) - 1);
        uint index = start + (uint(c.y) * side + uint(c.x)) * 3;
        uint bytes = maps[index];
        float celsius = asfloat(maps[index + 1]);
        float height = asfloat(maps[index + 2]);
        float weight = ((n & 1) != 0 ? part.x : 1.0 - part.x) * ((n >> 1) != 0 ? part.y : 1.0 - part.y);
        float3 here = float3(lyingWet(bytes, celsius, height, world.y), lyingSnow(bytes, celsius, height, world.y), float(bytes >> 24) / 255.0);
        sum += here * weight;
    }
    return float4(sum, inside);
}

// How high the highest thing over `xz` is that stops rain, in the world: WEATHER_OPEN where nothing is, or the grid
// does not reach.
float coverAt(float2 xz)
{
    uint side;
    float cell;
    float2 corner;
    uint start;
    if (!weatherGrid(1, side, cell, corner, start))
    {
        return WEATHER_OPEN;
    }
    int2 c = int2(floor((xz - corner) / cell));
    if (any(c < 0) || any(c >= int(side)))
    {
        return WEATHER_OPEN;
    }
    return asfloat(buffers()->weatherMaps[start + uint(c.y) * side + uint(c.x)]);
}

// Whether something keeps the rain off `world`: more than a little over it (WeatherMaps::covered).
bool underCover(float3 world)
{
    return coverAt(world.xz) > world.y + 0.2;
}

// How deep the sea is at `xz`, in metres, blended between cells: nothing on land, at most WEATHER_FLOOR_REACH, and
// as deep where the grid does not reach.
float seaFloorDepth(float2 xz)
{
    uint side;
    float cell;
    float2 corner;
    uint start;
    if (!weatherGrid(2, side, cell, corner, start))
    {
        return WEATHER_FLOOR_REACH;
    }
    float2 at = (xz - corner) / cell;
    if (any(at < 0.0) || any(at >= float(side)))
    {
        return WEATHER_FLOOR_REACH;
    }
    float2 low = floor(at - 0.5);
    float2 part = at - 0.5 - low;
    uint* maps = buffers()->weatherMaps;
    float depth[4];
    for (uint n = 0; n < 4; n++)
    {
        int2 c = clamp(int2(low) + int2(n & 1, n >> 1), 0, int(side) - 1);
        depth[n] = asfloat(maps[start + uint(c.y) * side + uint(c.x)]);
    }
    return lerp(lerp(depth[0], depth[1], part.x), lerp(depth[2], depth[3], part.x), part.y);
}

// What the composite multiplies the scene by to expose it, last frame's, so a
// pass can weigh things by how bright they show on screen.
float exposureScale(Frame* frame)
{
    Post post = frame->post;
    float ev = post.autoExposure != 0 ? buffers()->exposure[0] : post.exposureCompensation;
    return frame->exposure * exp2(ev);
}

// A draw's instance, from the instance list or the meshlet list the pass
// draws, with the LOD it draws and its role in a fade.
uint drawInstance(uint drawId, out uint lod, out uint fade)
{
    uint packed = push.source == DRAWS_MESHLETS
        ? buffers()->meshletDrawInstances[frameMeshletBase(push.frame, push.list) + drawId]
        : buffers()->drawInstances[push.list * push.maxDraws + drawId];
    lod = (packed >> DRAW_LOD_SHIFT) & 0xF;
    fade = packed & (DRAW_FADING_IN | DRAW_FADING_OUT);
    return packed & DRAW_INSTANCE_MASK;
}

// A draw's first index, which names a meshlet (or a whole LOD) for as long
// as its mesh is loaded: the meshlets debug view colours by it.
uint drawFirstIndex(uint drawId)
{
    return push.source == DRAWS_MESHLETS
        ? buffers()->meshletDraws[frameMeshletBase(push.frame, push.list) + drawId].firstIndex
        : buffers()->draws[push.list * push.maxDraws + drawId].firstIndex;
}

// A bright colour of its own for each key, for debug views.
float3 keyColor(uint key)
{
    uint h = key * 2654435761u;
    h ^= h >> 15;
    h *= 2246822519u;
    h ^= h >> 13;
    return float3(uint3(h, h >> 8, h >> 16) & 0xFF) / 255.0 * 0.75 + 0.25;
}


// `v` at length 1, or `otherwise` where it has none to speak of (or is not
// a number), which normalize would make NaN, and bloom then spread over
// the whole picture.
float3 normalizeOr(float3 v, float3 otherwise)
{
    float lengthSquared = dot(v, v);
    return lengthSquared > 1e-12 ? v * rsqrt(lengthSquared) : otherwise;
}

// A bone's matrix in a frame's bones' matrices: three rows of a 3×4, and a fourth whose x is 1 for a hidden bone.
float3x4 rowsMatrix(float4* rows, uint bone)
{
    return float3x4(rows[bone * 4], rows[bone * 4 + 1], rows[bone * 4 + 2]);
}

// A vertex's bones' matrix, its up to four bones' weighed, from a frame's matrices starting at `first`, and how
// much of it is bound to hidden bones. `skin`: four joints and four weights out of 65535, two to a word.
float3x4 skinnedMatrix(float4* rows, uint first, uint4 skin, out float hidden)
{
    uint joints[4] = { skin.x & 0xFFFF, skin.x >> 16, skin.y & 0xFFFF, skin.y >> 16 };
    float weights[4] = { float(skin.z & 0xFFFF), float(skin.z >> 16), float(skin.w & 0xFFFF), float(skin.w >> 16) };
    float3x4 moved = 0.0;
    hidden = 0.0;
    for (uint k = 0; k < 4; k++)
    {
        if (weights[k] > 0.0)
        {
            uint bone = first + joints[k];
            float weight = weights[k] / 65535.0;
            moved += rowsMatrix(rows, bone) * weight;
            hidden += rows[bone * 4 + 3].x > 0.5 ? weight : 0.0;
        }
    }
    return moved;
}

// A vertex's matrix as an instance posed by its bones has it, from a frame's matrices starting at `first`: its
// first bone's for one bound whole to it, or its bones' weighed.
float3x4 instanceBoneMatrix(Instance instance, float4* rows, uint first, uint index, out float hidden)
{
    uint4 skin = buffers()->skins[instance.skin + index];
    if ((instance.bonesFlags & INSTANCE_BONES_WEIGHED) != 0)
    {
        return skinnedMatrix(rows, first, skin, hidden);
    }
    uint bone = first + (skin.x & 0xFFFF);
    hidden = rows[bone * 4 + 3].x > 0.5 ? 1.0 : 0.0;
    return rowsMatrix(rows, bone);
}

// Moves vertex `index` of an instance posed by its bones as the blend shapes it wears move it, before its bones do.
// How much it wears of each is just before its bones' matrices, which start at `first`: the last matrix's room there
// says where its mesh's block of moves starts (src/blend_shapes.rs), and those before it hold sixteen weights each,
// the first shape's nearest.
void wearShapes(float4* rows, uint first, uint index, inout float3 position, inout float3 normal)
{
    float4 head = rows[(first - 1) * 4];
    uint block = uint(head.x) * 4096 + uint(head.y);
    uint* words = buffers()->shapes;
    uint end = block + words[block + index + 1];
    for (uint at = block + words[block + index]; at < end; at += 8)
    {
        uint shape = words[at];
        float weight = rows[(first - 2 - shape / 16) * 4 + (shape / 4) % 4][shape % 4];
        position += weight * asfloat(uint3(words[at + 1], words[at + 2], words[at + 3]));
        normal += weight * asfloat(uint3(words[at + 4], words[at + 5], words[at + 6]));
    }
}

// Vertex `index` of an instance's mesh as it is drawn this frame: its posed copy when skinned (skinning.slang),
// moved by its bones when posed where it is drawn, and its mesh's own otherwise.
Vertex instanceVertex(Instance instance, Mesh mesh, uint index)
{
    if (instance.posed != 0)
    {
        return buffers()->posedVertices[instance.posed - 1 + index];
    }
    Vertex v = buffers()->vertices[mesh.vertexOffset + index];
    if (instance.bones != 0)
    {
        float hidden;
        bool baked = (instance.bonesFlags & INSTANCE_BONES_BAKED) != 0;
        float4* rows = baked ? buffers()->bakedMatrices : buffers()->skinMatrices;
        if ((instance.bonesFlags & INSTANCE_BONES_SHAPED) != 0)
        {
            float3 own = v.normal;
            wearShapes(rows, instance.bones - 1, index, v.position, v.normal);
            v.normal = normalizeOr(v.normal, own);
        }
        float3x4 moved = instanceBoneMatrix(instance, rows, instance.bones - 1, index, hidden);
        float3x3 turn = float3x3(moved[0].xyz, moved[1].xyz, moved[2].xyz);
        v.position = mul(moved, float4(v.position, 1.0));
        v.normal = normalizeOr(mul(turn, v.normal), v.normal);
        v.tangent.xyz = normalizeOr(mul(turn, v.tangent.xyz), v.tangent.xyz);
        // How much of it is bound to hidden bones, as skinning writes it.
        v.wind = (v.wind & 0x00FFFFFF) | (uint(saturate(hidden) * 255.0 + 0.5) << 24);
    }
    return v;
}

// Where vertex `index` of an instance's mesh was last frame, in its model's space, for its motion; `now` where it
// is this frame.
float3 instancePositionBefore(Instance instance, Mesh mesh, uint index, float3 now)
{
    if (instance.posedBefore != 0)
    {
        return buffers()->posedVertices[instance.posedBefore - 1 + index].position;
    }
    if (instance.bones == 0 || instance.bonesBefore == 0)
    {
        return now;
    }
    float3 rest = buffers()->vertices[mesh.vertexOffset + index].position;
    float hidden;
    bool baked = (instance.bonesFlags & INSTANCE_BONES_BAKED_BEFORE) != 0;
    float4* rows = baked ? buffers()->bakedMatrices : buffers()->skinMatricesBefore;
    if ((instance.bonesFlags & INSTANCE_BONES_SHAPED_BEFORE) != 0)
    {
        float3 normal = 0.0;
        wearShapes(rows, instance.bonesBefore - 1, index, rest, normal);
    }
    float3x4 moved = instanceBoneMatrix(instance, rows, instance.bonesBefore - 1, index, hidden);
    return mul(moved, float4(rest, 1.0));
}

float4 sampleTexture(uint index, float2 uv)
{
    return textures[NonUniformResourceIndex(index)].Sample(samplers[SAMPLER_LINEAR_REPEAT], uv);
}

// Where a material's base colour is read for `uv`: the middle of the pixel `uv` falls in for one drawn with
// sharp pixels, so each of its pixels is a square of one colour however near; `uv` itself for any other.
float2 baseColorUv(Material material, float2 uv)
{
    if ((material.flags & MATERIAL_PIXELS) == 0)
    {
        return uv;
    }
    uint width, height;
    textures[NonUniformResourceIndex(material.baseColorTexture)].GetDimensions(width, height);
    float2 size = float2(width, height);
    return (floor(uv * size) + 0.5) / size;
}

// A material's base colour texture at `uv`. Sharp pixels are still averaged where many of them fall in one
// of the screen's, as `uv` itself slopes, so a far model does not shimmer.
// Set by a pass whose pixels each find their own surface, as a voxel impostor's walk does, and drop it where they
// find none: a pixel's neighbours are no guide to how fast its `uv` changes, so a base colour is read at its sharpest.
static bool sampleSharpest = false;
// Set by a pass whose surfaces each stand for many of their picture's, too far off to tell apart, as a kind of grass's
// cards do for its blades: a base colour is its picture's average, as the ground under them takes it
// (terrainFarGrass), and solid, as the many together hide what is behind them.
static bool sampleAverage = false;

float4 sampleBaseColor(Material material, float2 uv)
{
    Texture2D texture = textures[NonUniformResourceIndex(material.baseColorTexture)];
    if (sampleAverage)
    {
        return float4(texture.SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], float2(0.5), 16.0).rgb, 1.0);
    }
    float2 at = baseColorUv(material, uv);
    if (sampleSharpest)
    {
        return texture.SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], at, 0.0);
    }
    return texture.SampleGrad(samplers[SAMPLER_LINEAR_REPEAT], at, ddx(uv), ddy(uv));
}

// One of an Obj's tints, linear: white for none.
float3 unpackTint(uint packed)
{
    if (packed == 0)
    {
        return float3(1.0);
    }
    float3 srgb = float3(packed & 0xFF, (packed >> 8) & 0xFF, (packed >> 16) & 0xFF) / 255.0;
    return select(srgb <= 0.04045, srgb / 12.92, pow((srgb + 0.055) / 1.055, 2.4));
}

// What multiplies an instance's base colour for the tints its Obj lays over its model: the first tint over all of
// it, or with its material's tint mask, each tint as much as the mask's red, green and blue say, and black keeping
// its own colour. `mask` is the mask read where the base colour was.
float3 instanceTint(Instance instance, Material material, float4 mask)
{
    float3 first = unpackTint(instance.tints.x);
    if (material.tintMask == 0)
    {
        return first;
    }
    float3 shares = saturate(mask.rgb);
    float rest = saturate(1.0 - shares.r - shares.g - shares.b);
    return rest + first * shares.r + unpackTint(instance.tints.y) * shares.g + unpackTint(instance.tints.z) * shares.b;
}

// Whether an instance has any tint to lay over its model.
bool tinted(Instance instance)
{
    return any(instance.tints != 0);
}

// A material's tint mask at `uv`, read as its base colour is; black without one.
float4 sampleTintMask(Material material, float2 uv)
{
    if (material.tintMask == 0)
    {
        return float4(0.0);
    }
    return textures[NonUniformResourceIndex(material.tintMask - 1)].SampleGrad(
        samplers[SAMPLER_LINEAR_REPEAT], baseColorUv(material, uv), ddx(uv), ddy(uv));
}

// A triangle that covers the screen, from three vertex ids and no buffers.
float2 fullscreenNdc(uint vertexId)
{
    float2 uv = float2((vertexId << 1) & 2, vertexId & 2);
    return uv * 2.0 - 1.0;
}

// Physically based shading (glTF metal/rough), shared by the forward pass and
// previews.
float distributionGgx(float nh, float a)
{
    float a2 = a * a;
    float d = nh * nh * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

float visibilitySmithGgx(float nv, float nl, float a)
{
    float a2 = a * a;
    float gv = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    float gl = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

// A reflectance under 2% reflects less at a grazing angle too, none at 0: so a surface given none, as matte voxels
// are, takes no glint at all.
float3 fresnelSchlick(float3 f0, float vh)
{
    float f90 = saturate(50.0 * f0.g);
    return f0 + (f90 - f0) * pow(1.0 - vh, 5.0);
}

struct Surface
{
    float3 normal;
    float3 view;
    float3 diffuse;
    float3 f0;
    float roughness;
};

float3 shade(Surface s, float3 toLight, float3 radiance)
{
    float nl = dot(s.normal, toLight);
    if (nl <= 0.0)
    {
        return 0.0;
    }
    float3 h = normalize(s.view + toLight);
    float nv = max(dot(s.normal, s.view), 1e-4);
    float nh = saturate(dot(s.normal, h));
    float vh = saturate(dot(s.view, h));
    float a = s.roughness * s.roughness;
    float3 f = fresnelSchlick(s.f0, vh);
    float3 specular = distributionGgx(nh, a) * visibilitySmithGgx(nv, nl, a) * f;
    float3 diffuse = s.diffuse * (1.0 - f) / PI;
    return (diffuse + specular) * radiance * nl;
}
