// The sea (src/ocean.rs, src/water.rs). Its waves are an FFT of an ocean
// spectrum: six cascades, each moved on in time and summed by an inverse
// FFT along its rows then its columns (oceanRowsMain, oceanColumnsMain),
// into how far the water at each point is moved, how much it folds at a
// crest, and its slopes, with mips (oceanMipMain). The surface is a grid of
// rings round the camera, each twice as coarse as the one inside it
// (waterVertex), lit in waterFragment.

#include "glass.slang"
#include "particle_shared.slang"
#include "lava.slang"
#include "block_quads.slang"
#include "water_trails.slang"

#ifdef VOXEAR_PACK_WATER
// A worn shader pack's water program, as src/shader_packs.rs's `surface_wrapper` writes it: it defines packWaterColor,
// which lights the water in place of the engine.
#include "project_pack_water.slang"
#endif

// The cascades' resolution and how many there are (OCEAN_CASCADES in src/ocean.rs).
static const uint OCEAN_N = 256;
static const uint OCEAN_CASCADES = 6;

// The costlier parts of the sea's look, as bits (src/ocean.rs's features).
static const uint OCEAN_SHORES = 1;
static const uint OCEAN_FOAM_TRAILS = 2;
static const uint OCEAN_FOAM_3D = 4;
static const uint OCEAN_LIGHT_BENDING = 8;
static const uint OCEAN_LIGHT_SHAFTS = 16;
static const uint OCEAN_WET_LENS = 32;
static const uint OCEAN_FINE_RIPPLES = 64;
static const uint OCEAN_SPECKS = 128;
static const uint OCEAN_WET_EDGES = 256;

// Whether the sea has `feature` on.
bool oceanHas(Frame* frame, uint feature)
{
    return (frame->ocean.features & feature) != 0;
}

// How many of the cascades are worked out: all but the finest two without Fine Ripples.
uint oceanCascades(Frame* frame)
{
    return oceanHas(frame, OCEAN_FINE_RIPPLES) ? OCEAN_CASCADES : OCEAN_CASCADES - 2;
}
// The cascades whose folding breaks into foam: the ripples' never does.
static const uint OCEAN_BREAKING_CASCADES = 4;
// The sea floor round the camera, seen from straight above (src/water.rs): this many slices, each this many texels a
// side, two a side in one depth image, its heights kept from this many metres under the sea's level up to the
// ceiling over it (ocean::FLOOR_CEILING), as its depth. What stands higher, a roof or an arch, is left out, so the
// sea carries on under it to the ground it covers.
static const uint FLOOR_SLICES = 4;
static const uint FLOOR_TEXELS = 256;
static const float FLOOR_REACH = 256.0;
static const float FLOOR_CEILING = 4.0;
// Water deeper than this, in metres, is deep to every wave (ocean::SHALLOWS_DEPTH).
static const float SHALLOWS_DEPTH = 40.0;
// How the waves reach shallow water (ocean::SHALLOWS_*): all of them where it is this deep; and less where no water
// the blur of its depth reaches is deeper than the ground's rising this much a metre towards it would make it.
static const float SHALLOWS_REACHED = 2.0;
static const float SHALLOWS_SLOPE = 0.03;
// The sea's grid: rings of this many quads across, the first this many metres apart, each twice the last.
static const uint WATER_QUADS = 64;
static const uint WATER_RINGS = 12;
static const float WATER_SPACING = 0.25;
// A Pool's grid: this many quads along each side. A Pool larger than that
// many of the sea's finest quads a side is drawn with the sea's rings round
// the camera instead (src/water.rs's RINGED_POOL).
static const uint POOL_QUADS = 64;
static const float RINGED_POOL = float(POOL_QUADS) * WATER_SPACING;
// A Stream's strip: this many quads across it, and this many rows of them from each of its points to the next.
static const uint STREAM_ACROSS = 16;
static const uint STREAM_ALONG = 4;
// How many points from either end a Stream of lava rounds off over, into a lobe.
static const float LAVA_TOE = 3.0;
// How long a Stream's ripples drift with it before they start again (two-phase flow).
static const float FLOW_PERIOD = 1.5;
// What a WaterOut is the sea's rather than a Pool's.
static const uint SEA = 0xFFFFFFFF;
static const float GRAVITY = 9.81;
// How much of every colour a metre of water scatters, beside what it
// absorbs and what its colour scatters: its specks of sediment and plankton,
// which no water is without, so what is far off fades into the water's own
// light however clear it is.
static const float UNDERWATER_SCATTERING = 0.02;
// How a water's Deep colour, linear, sets how much of the light it stops it
// scatters rather than absorbs.
static const float DEEP_ALBEDO = 4.0;
// How much water's specks scatter light onwards rather than aside
// (Henyey–Greenstein's g), so the water glows towards the sun.
static const float WATER_FORWARD = 0.85;
// How many columns across the screen the film of water on the lens is kept
// for (src/water.rs's LENS_FILM_COLUMNS), and how fast it drains down the
// lens once the water drops away, in screen heights a second.
static const uint LENS_FILM_COLUMNS = 256;
static const float LENS_FILM_DRAIN = 1.2;
// How far the shafts of sunlight under the water reach, in metres; the sun's
// light the water scatters past them is worked out whole (waterGlow).
static const float SHAFT_REACH = 30.0;

// The sea repeats after this many seconds (REPEAT_SECONDS in src/ocean.rs).
static const float OCEAN_REPEAT = 1000.0;

// ---------------------------------------------------------------- The FFT

// A row or a column of four fields at once, each two real fields packed as
// one complex one: x + i y, z + i ∂y/∂x, ∂y/∂z + i ∂x/∂x, ∂z/∂z + i ∂x/∂z.
groupshared float2 oceanRow[4][OCEAN_N];

float2 complexMul(float2 a, float2 b)
{
    return float2(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

// The inverse FFT of the four fields in oceanRow, in place, its values
// stored in bit-reversed order to begin with: 128 threads, each a butterfly
// of each field a stage.
void inverseFft(uint thread)
{
    for (uint half = 1; half < OCEAN_N; half <<= 1)
    {
        GroupMemoryBarrierWithGroupSync();
        uint j = thread % half;
        uint first = (thread / half) * half * 2 + j;
        float angle = 3.14159265 * float(j) / float(half);
        float2 w = float2(cos(angle), sin(angle));
        for (uint f = 0; f < 4; f++)
        {
            float2 a = oceanRow[f][first];
            float2 b = complexMul(oceanRow[f][first + half], w);
            oceanRow[f][first] = a + b;
            oceanRow[f][first + half] = a - b;
        }
    }
    GroupMemoryBarrierWithGroupSync();
}

uint reversed(uint i)
{
    return reversebits(i) >> 24;
}

// A frequency's place, -N/2 to N/2, from its index.
int frequencyOf(uint i)
{
    return i < OCEAN_N / 2 ? int(i) : int(i) - int(OCEAN_N);
}

// A wave number's frequency in deep water, by gravity and, for ripples,
// surface tension, rounded to a whole number of turns in OCEAN_REPEAT, as
// the CPU's (ocean::frequency).
float waveFrequency(float k)
{
    float step = 6.2831853 / OCEAN_REPEAT;
    return floor(sqrt(GRAVITY * k + 7.4e-5 * k * k * k) / step) * step;
}

// Row push.list of cascade push.level: each wave moved on to now, as its
// four fields, summed along the row. Its spectrum at buffers()->oceanSpectrum,
// h0(k) and h0*(-k) for each wave; the sums to buffers()->oceanFft.
[shader("compute")]
[numthreads(128, 1, 1)]
void oceanRowsMain(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID)
{
    Frame* frame = push.frame;
    uint cascade = push.level;
    uint row = group.x;
    float size = frame->ocean.sizes[cascade];
    float dk = 6.2831853 / size;
    float time = frame->ocean.time;
    for (uint e = 0; e < 2; e++)
    {
        uint column = local.x + e * 128;
        float4 waves = buffers()->oceanSpectrum[(cascade * OCEAN_N + row) * OCEAN_N + column];
        float2 k = float2(frequencyOf(column), frequencyOf(row)) * dk;
        float length = sqrt(dot(k, k));
        float4 fields[2] = { float4(0.0), float4(0.0) };
        if (length > 1e-6)
        {
            float phase = waveFrequency(length) * time;
            float2 turn = float2(cos(phase), sin(phase));
            float2 h = complexMul(waves.xy, turn) + complexMul(waves.zw, float2(turn.x, -turn.y));
            float2 ih = float2(-h.y, h.x);
            // Water moved towards each crest, i k/|k| h; the slopes, i k h; and how the sideways movement changes.
            float2 dx = ih * (k.x / length);
            float2 dz = ih * (k.y / length);
            float2 dydx = ih * k.x;
            float2 dydz = ih * k.y;
            float2 dxdx = -h * (k.x * k.x / length);
            float2 dzdz = -h * (k.y * k.y / length);
            float2 dxdz = -h * (k.x * k.y / length);
            // a + i b, both real fields: a's spectrum plus i times b's.
            let pack = (float2 a, float2 b) => float2(a.x - b.y, a.y + b.x);
            fields[0] = float4(pack(dx, h), pack(dz, dydx));
            fields[1] = float4(pack(dydz, dxdx), pack(dzdz, dxdz));
        }
        uint at = reversed(column);
        oceanRow[0][at] = fields[0].xy;
        oceanRow[1][at] = fields[0].zw;
        oceanRow[2][at] = fields[1].xy;
        oceanRow[3][at] = fields[1].zw;
    }
    inverseFft(local.x);
    for (uint e = 0; e < 2; e++)
    {
        uint x = local.x + e * 128;
        for (uint f = 0; f < 4; f++)
        {
            buffers()->oceanFft[((cascade * 4 + f) * OCEAN_N + row) * OCEAN_N + x] = oceanRow[f][x];
        }
    }
}

// Column push.list of cascade push.level: the rows' sums summed down the
// column, then each point's movement, how much the water folds there (the
// Jacobian, under 1 where a crest breaks), and its slopes and their
// squares, for roughness from the mips: into storage images push.output
// and push.textures.x.
[shader("compute")]
[numthreads(128, 1, 1)]
void oceanColumnsMain(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID)
{
    Frame* frame = push.frame;
    uint cascade = push.level;
    uint column = group.x;
    for (uint e = 0; e < 2; e++)
    {
        uint row = local.x + e * 128;
        for (uint f = 0; f < 4; f++)
        {
            oceanRow[f][reversed(row)] = buffers()->oceanFft[((cascade * 4 + f) * OCEAN_N + row) * OCEAN_N + column];
        }
    }
    inverseFft(local.x);
    float chop = frame->ocean.choppiness;
    // The spectrum is the waves at the height their winds raise them; how much higher they are is applied here.
    float scale = frame->ocean.waveScale;
    for (uint e = 0; e < 2; e++)
    {
        uint z = local.x + e * 128;
        float2 a = oceanRow[0][z] * scale;
        float2 b = oceanRow[1][z] * scale;
        float2 c = oceanRow[2][z] * scale;
        float2 d = oceanRow[3][z] * scale;
        float3 moved = float3(a.x * chop, a.y, b.x * chop);
        float dxdx = c.y * chop;
        float dzdz = d.x * chop;
        float dxdz = d.y * chop;
        float folded = (1.0 + dxdx) * (1.0 + dzdz) - dxdz * dxdz;
        float2 slope = float2(b.y / max(1.0 + dxdx, 0.1), c.x / max(1.0 + dzdz, 0.1));
        storageImagesRgba16f[push.output][uint2(column, z)] = float4(moved, folded);
        storageImagesRgba16f[push.textures.x][uint2(column, z)] = float4(slope, slope * slope);
    }
}

// Mip push.level + 1 of a cascade's image, push.texture, from mip
// push.level: each texel the average of the four under it.
[shader("compute")]
[numthreads(8, 8, 1)]
void oceanMipMain(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= push.size))
    {
        return;
    }
    Texture2D source = textures[NonUniformResourceIndex(push.texture)];
    int2 at = int2(id.xy) * 2;
    float4 sum = source.Load(int3(at, push.level)) + source.Load(int3(at + int2(1, 0), push.level))
        + source.Load(int3(at + int2(0, 1), push.level)) + source.Load(int3(at + int2(1, 1), push.level));
    storageImagesRgba16f[push.output][id.xy] = sum * 0.25;
}

// Four mips at once, each texel the average of the four under it: from mip
// push.level of push.texture into the storage images push.output (the
// first, push.size across) and push.textures.xyz (the next three), each
// group of 8×8 threads reading 16×16 texels and handing its sums on to the
// next mip through shared memory.
groupshared float4 mipTile[8][8];

[shader("compute")]
[numthreads(8, 8, 1)]
void oceanMipsMain(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID)
{
    Texture2D source = textures[NonUniformResourceIndex(push.texture)];
    int2 at = int2(id.xy) * 2;
    float4 sum = (source.Load(int3(at, push.level)) + source.Load(int3(at + int2(1, 0), push.level))
        + source.Load(int3(at + int2(0, 1), push.level)) + source.Load(int3(at + int2(1, 1), push.level))) * 0.25;
    if (all(id.xy < push.size))
    {
        storageImagesRgba16f[push.output][id.xy] = sum;
    }
    mipTile[local.y][local.x] = sum;
    uint outputs[3] = { push.textures.x, push.textures.y, push.textures.z };
    uint wide = 4;
    for (uint step = 0; step < 3; step++)
    {
        GroupMemoryBarrierWithGroupSync();
        float4 next = 0.0;
        if (all(local.xy < wide))
        {
            uint2 from = local.xy * 2;
            next = (mipTile[from.y][from.x] + mipTile[from.y][from.x + 1] + mipTile[from.y + 1][from.x] + mipTile[from.y + 1][from.x + 1]) * 0.25;
        }
        GroupMemoryBarrierWithGroupSync();
        if (all(local.xy < wide))
        {
            mipTile[local.y][local.x] = next;
            uint2 texel = group.xy * wide + local.xy;
            if (all(texel < max(push.size >> (step + 1), 1)))
            {
                storageImagesRgba16f[outputs[step]][texel] = next;
            }
        }
        wide /= 2;
    }
}

// The foam round the camera: a square of FOAM_TEXELS a side, FOAM_TEXEL
// metres each, kept from frame to frame.
static const uint FOAM_TEXELS = 512;
static const float FOAM_TEXEL = 0.5;

// ---------------------------------------------------------------- The sea floor

// How deep in the sea floor's depth image ground `y` high is drawn: the
// higher, the deeper, so the highest ground over a place stays. Ground past
// the floor's reach or over its ceiling falls outside 0 to 1, and is clipped.
float floorDepth(Frame* frame, float y)
{
    return (y - frame->ocean.level + FLOOR_REACH) / (FLOOR_REACH + FLOOR_CEILING);
}

// How high ground drawn at `depth` in the sea floor's depth image is.
float floorDepthHeight(Frame* frame, float depth)
{
    return frame->ocean.level - FLOOR_REACH + depth * (FLOOR_REACH + FLOOR_CEILING);
}

// A vertex of instance push.source seen from straight above, across slice
// push.level of the sea floor.
[shader("vertex")]
float4 floorVertex(uint vertexId : SV_VertexID) : SV_Position
{
    Frame* frame = push.frame;
    Instance instance = buffers()->instances[push.source];
    Mesh mesh = buffers()->meshes[instance.mesh];
    Vertex v = buffers()->vertices[mesh.vertexOffset + vertexId];
    float3 world = transform(instance.model, float4(v.position, 1.0)).xyz;
    float4 slice = frame->ocean.floor[push.level];
    return float4((world.xz - slice.xy) / slice.z * 2.0 - 1.0, floorDepth(frame, world.y), 1.0);
}

// A wall standing out of the sea, which from straight above shows only edge
// on, so its face draws nothing: its triangle's edges, drawn as lines over
// the floor (water::record), mark it as ground as high as the floor's
// ceiling. Triangles facing up or down are the floor's and the roofs'; and
// a wall wholly over the water or under it stands out of nothing.
[shader("fragment")]
float floorWallFragment(float4 position : SV_Position, uint primitive : SV_PrimitiveID) : SV_Depth
{
    Frame* frame = push.frame;
    Instance instance = buffers()->instances[push.source];
    Mesh mesh = buffers()->meshes[instance.mesh];
    float3 corners[3];
    for (uint k = 0; k < 3; k++)
    {
        uint index = buffers()->indices[push.output + primitive * 3 + k];
        corners[k] = transform(instance.model, float4(buffers()->vertices[mesh.vertexOffset + index].position, 1.0)).xyz;
    }
    float3 facing = cross(corners[1] - corners[0], corners[2] - corners[0]);
    float low = min(min(corners[0].y, corners[1].y), corners[2].y);
    float high = max(max(corners[0].y, corners[1].y), corners[2].y);
    float level = frame->ocean.level;
    if (abs(facing.y) > 0.5 * length(facing) || low > level || high < level)
    {
        discard;
    }
    return saturate(floorDepth(frame, min(high, level + FLOOR_CEILING)));
}

// How high the ground is at `uv` across slice `slice` of the sea floor,
// read smoothly with `smooth`, so its outline does not step from texel to
// texel where foam follows it; as deep as the floor reaches where nothing
// stands. With `under`, how high its underside is, as high as the floor
// reaches where nothing stands.
float floorSliceHeight(Frame* frame, uint slice, float2 uv, bool smooth, bool under = false)
{
    float2 tile = float2(float(slice % 2 + (under ? 2 : 0)), float(slice / 2));
    Texture2D floor = textures[NonUniformResourceIndex(frame->ocean.floorTexture)];
    float2 at = (tile + uv) * 0.25;
    float d = smooth ? smoothSample(floor, at, float(FLOOR_TEXELS * 4)).r : floor.SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], at, 0.0).r;
    return floorDepthHeight(frame, d);
}

// The ground under the water at `xz`, `y` high: how high its top is, where
// it reaches down into the water there; very far down where it does not, as
// under an overhang, where the water carries on beneath it.
float groundUnder(Frame* frame, float2 xz, float y, bool smooth = true)
{
    float top = floorHeight(frame, xz, smooth);
    return top > y && floorHeight(frame, xz, false, true) > y ? -1e9 : top;
}

// How high the ground is under `xz`, from the finest slice of the sea floor
// that reaches it, fading into the next one out towards its edge so no
// seam shows where they meet; very far down beyond them all. Read smoothly
// unless told not to, where nothing shows its outline. With `under`, how
// high its underside is instead, very far up beyond them all.
float floorHeight(Frame* frame, float2 xz, bool smooth = true, bool under = false)
{
    for (uint i = 0; i < FLOOR_SLICES; i++)
    {
        float4 slice = frame->ocean.floor[i];
        float2 uv = (xz - slice.xy) / slice.z;
        if (slice.w <= 0.0 || any(uv < 0.02) || any(uv > 0.98))
        {
            continue;
        }
        float height = floorSliceHeight(frame, i, uv, smooth, under);
        float edge = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
        float fade = saturate((0.15 - edge) / 0.12);
        if (fade > 0.0 && i + 1 < FLOOR_SLICES && frame->ocean.floor[i + 1].w > 0.0)
        {
            float4 next = frame->ocean.floor[i + 1];
            height = lerp(height, floorSliceHeight(frame, i + 1, (xz - next.xy) / next.z, smooth, under), fade);
        }
        return height;
    }
    return under ? 1e9 : -1e9;
}

// A corner of the mesh of Dry Area push.source, placed by its Obj.
[shader("vertex")]
float4 dryMeshVertex(uint vertexId : SV_VertexID) : SV_Position
{
    Frame* frame = push.frame;
    WaterBody body = buffers()->waterBodies[push.source];
    Mesh mesh = buffers()->meshes[body.liquid];
    Vertex v = buffers()->vertices[mesh.vertexOffset + vertexId];
    return transform(frame->viewProj, transform(body.toWorld, float4(v.position, 1.0)));
}

// Where a mesh Dry Area starts and ends along this pixel's view, kept by the
// greater of each (water::record_dry_mask): a face towards the camera as its
// depth in red, a face away from it as one less its depth in green.
[shader("fragment")]
float2 dryMeshFragment(float4 position : SV_Position, bool front : SV_IsFrontFace) : SV_Target0
{
    return front ? float2(position.z, 0.0) : float2(0.0, 1.0 - position.z);
}

// The cascades a Sphere or Box Wind Zone changes: all but the two longest,
// the swell, which no wind over a small patch of sea can raise or calm.
static const uint GUSTED_CASCADES = 2;

// How rough the sea's short waves are at `xz` for the Sphere and Box Wind
// Zones over it, kept among the Dry Areas: 1 as the sea is, and inside each
// zone as its strength says, fading back to the sea's over its falloff.
float seaGusts(Frame* frame, float2 xz)
{
    float gusts = 1.0;
    uint first = frame->ocean.pools + frame->ocean.streams;
    for (uint i = first; i < first + frame->ocean.dries; i++)
    {
        WaterBody zone = buffers()->waterBodies[i];
        if (zone.kind != WATER_WIND)
        {
            continue;
        }
        float3 local = transform(zone.toLocal, float4(xz.x, frame->ocean.level, xz.y, 1.0)).xyz;
        float3 half = zone.size * 0.5;
        float3 q = abs(local) - half;
        float outside = zone.shape == 1 ? length(local) - half.x : length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0);
        gusts = lerp(gusts, zone.waves, saturate(1.0 - max(outside, 0.0) / zone.lava.x));
    }
    return gusts;
}

// How deep the sea is round `xz` for how much its waves die away there: its
// depth averaged over a few metres (floorDepthMain), so the waves calm
// gradually where the ground drops away rather than in a step, and a rock or
// post in deep water barely calms them; and how much of the waves reach it
// (wavesReach). From the finest slice that reaches it, fading into the next
// towards its edge. Deep and reached beyond them all, and everywhere without
// Shores.
float2 seaFloorAt(Frame* frame, float2 xz)
{
    Texture2D depths = textures[NonUniformResourceIndex(frame->ocean.floorDepth)];
    SamplerState linear = samplers[SAMPLER_LINEAR_CLAMP];
    for (uint i = 0; i < FLOOR_SLICES; i++)
    {
        float4 slice = frame->ocean.floor[i];
        float2 uv = (xz - slice.xy) / slice.z;
        if (slice.w <= 0.0 || any(uv < 0.02) || any(uv > 0.98))
        {
            continue;
        }
        float2 here = depths.SampleLevel(linear, (float2(float(i % 2), float(i / 2)) + uv) * 0.5, 0.0).rg;
        float edge = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
        float fade = saturate((0.15 - edge) / 0.12);
        float4 next = i + 1 < FLOOR_SLICES ? frame->ocean.floor[i + 1] : 0.0;
        if (fade > 0.0 && next.w > 0.0)
        {
            float2 nextUv = (xz - next.xy) / next.z;
            float2 further = depths.SampleLevel(linear, (float2(float((i + 1) % 2), float((i + 1) / 2)) + nextUv) * 0.5, 0.0).rg;
            here = lerp(here, further, fade);
        }
        return here;
    }
    return float2(SHALLOWS_DEPTH, 1.0);
}

float seaDepth(Frame* frame, float2 xz)
{
    return seaFloorAt(frame, xz).x;
}

// The blur floorDepthMain spreads the sea's depth over, in metres, as a
// Gaussian's width; its taps reach twice as far.
static const float FLOOR_DEPTH_BLUR = 4.0;

// Whether texel `at` of slice `slice` of the sea floor (push.textures.y) is
// land standing out of the sea, which waves stop at: ground over the sea's
// level, not an overhang over it.
bool floorLand(Frame* frame, Texture2D floor, uint slice, int2 at)
{
    int2 corner = int2(int(slice % 2), int(slice / 2)) * int(FLOOR_TEXELS);
    at = clamp(at, 0, int(FLOOR_TEXELS) - 1);
    float top = floorDepthHeight(frame, floor.Load(int3(corner + at, 0)).r);
    float under = floorDepthHeight(frame, floor.Load(int3(corner + at + int2(2 * FLOOR_TEXELS, 0), 0)).r);
    return top > frame->ocean.level && under <= frame->ocean.level;
}

// One texel of slice push.level of the sea floor's depth, blurred over a few
// metres for how much the waves calm (seaDepth): across, from the floor
// itself (push.texture) when push.textures.x is 0, then along, from what was
// blurred across. Depths are kept within SHALLOWS_DEPTH, past which waves
// do not calm, so a deep trench does not count for more than open sea. The
// blur stops at land standing out of the sea (the floor, push.textures.y),
// as waves do: the open sea past a wall does not make the water inside it
// deep. Along, how much of the waves reach each place (wavesReach) goes
// beside its depth, from the deepest water the blur reaches.
[shader("compute")]
[numthreads(8, 8, 1)]
void floorDepthMain(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= FLOOR_TEXELS))
    {
        return;
    }
    Frame* frame = push.frame;
    uint slice = push.level;
    bool across = push.textures.x == 0;
    float texel = frame->ocean.floor[slice].z / float(FLOOR_TEXELS);
    float2 corner = float2(float(slice % 2), float(slice / 2)) * float(FLOOR_TEXELS);
    Texture2D from = textures[NonUniformResourceIndex(push.texture)];
    Texture2D floor = textures[NonUniformResourceIndex(push.textures.y)];
    SamplerState linear = samplers[SAMPLER_LINEAR_CLAMP];
    int2 way = across ? int2(1, 0) : int2(0, 1);
    // A tap every quarter of the blur's width; between taps, every texel is looked at for land.
    float spacing = FLOOR_DEPTH_BLUR * 0.25 / texel;
    float total = 0.0;
    float weights = 0.0;
    float deepest = 0.0;
    for (int side = -1; side <= 1; side += 2)
    {
        int walked = 0;
        for (int k = side < 0 ? 0 : 1; k <= 8; k++)
        {
            float offset = float(k) * spacing;
            bool blocked = false;
            for (; walked < int(ceil(offset)); walked++)
            {
                if (floorLand(frame, floor, slice, int2(id.xy) + way * (walked + 1) * side))
                {
                    blocked = true;
                    break;
                }
            }
            if (blocked)
            {
                break;
            }
            float2 at = clamp(float2(id.xy) + 0.5 + float2(way) * offset * float(side), 0.5, float(FLOOR_TEXELS) - 0.5);
            float depth;
            if (across)
            {
                float top = floorDepthHeight(frame, floor.SampleLevel(linear, (corner + at) / float(FLOOR_TEXELS * 4), 0.0).r);
                // Under an overhang, whose underside is over the sea, the water is as deep as if it were not there.
                float under = floorDepthHeight(frame, floor.SampleLevel(linear, (corner + at + float2(2 * FLOOR_TEXELS, 0.0)) / float(FLOOR_TEXELS * 4), 0.0).r);
                depth = under > frame->ocean.level ? SHALLOWS_DEPTH : clamp(frame->ocean.level - top, 0.0, SHALLOWS_DEPTH);
            }
            else
            {
                depth = from.SampleLevel(linear, (corner + at) / float(FLOOR_TEXELS * 2), 0.0).r;
            }
            deepest = max(deepest, depth);
            float weight = exp(-0.5 * pow(float(k) * 0.25, 2.0));
            total += depth * weight;
            weights += weight;
        }
    }
    float blurred = total / weights;
    if (across)
    {
        storageImagesR32f[push.output][uint2(corner) + id.xy] = blurred;
        return;
    }
    float reach = blurred >= SHALLOWS_REACHED ? 1.0 : saturate((deepest - blurred) / (FLOOR_DEPTH_BLUR * 2.0 * SHALLOWS_SLOPE));
    storageImagesRgba16f[push.output][uint2(corner) + id.xy] = float4(blurred, reach, 0.0, 0.0);
}

// How much the open sea's waves reach shallow water at `xz`, from 0 to 1:
// all of them where deeper water lies a few metres off, as up a beach or at
// the foot of a cliff; none over flat shallows, as a flooded floor, which
// the waves crossing them broke long before they got to; nor past a wall
// (floorDepthMain). Water `depth` deep or deeper is reached everywhere
// (ocean::waves_reach).
float wavesReach(Frame* frame, float2 xz, float depth)
{
    return depth >= SHALLOWS_REACHED ? 1.0 : seaFloorAt(frame, xz).y;
}

// How much of cascade `cascade`'s waves water `depth` metres deep keeps: a
// wave feels the bottom once the water is shallower than half its length,
// and dies away towards the shore, the long swell first, to a tenth at the
// water's edge where the waves reach (wavesReach), less over flat shallows
// (ocean::shallow_weight).
float shallowWeight(Frame* frame, uint cascade, float depth, float reach = 1.0)
{
    float felt = min(2.0 * max(depth, 0.0) / (frame->ocean.sizes[cascade] * 0.1), 1.0);
    felt += (1.0 - felt) * saturate(depth / SHALLOWS_DEPTH);
    float edge = 0.1 * max(reach, saturate(depth / SHALLOWS_REACHED));
    return edge + (1.0 - edge) * felt;
}

// How much the waves move water sideways where it is `depth` metres deep:
// not at all at the very edge, so they cannot draw it up the shore
// (ocean::sideways_weight).
float sidewaysWeight(float depth)
{
    return saturate(depth);
}

// The thin line of foam where water `depth` metres deep meets the ground,
// worked out where it is drawn so it follows the ground finely. The surf
// beyond it is kept with the rest of the foam (oceanFoamMain), so it
// lingers and drains back.
float shoreEdge(float depth)
{
    return pow(saturate(1.0 - depth / 0.3), 2.0);
}

// How fast foam drifts downwind, in metres a second.
static const float FOAM_DRIFT = 0.25;

// Which way the wind blows over the sea, across the ground.
float2 windDirection(Frame* frame)
{
    return float2(cos(frame->ocean.wind), sin(frame->ocean.wind));
}

// ---------------------------------------------------------------- Foam's pattern

// The tiling pattern foam is made of: this many texels a side, covering
// this many metres of water.
static const uint FOAM_PATTERN = 1024;
static const float FOAM_PATTERN_SIZE = 6.0;

// The nearest and second nearest of a scatter of points a unit apart round
// `p`, repeating every `period` units: how far the nearest is, and how much
// further the second is (small along the edges between cells).
float2 tiledCells(float2 p, float period)
{
    float2 n = floor(p);
    float2 f = frac(p);
    float first = 8.0;
    float second = 8.0;
    for (int j = -1; j <= 1; j++)
    {
        for (int i = -1; i <= 1; i++)
        {
            float2 g = float2(i, j);
            float2 cell = n + g;
            float2 r = g + cellPoint(cell - floor(cell / period) * period) - f;
            float d = dot(r, r);
            if (d < first)
            {
                second = first;
                first = d;
            }
            else if (d < second)
            {
                second = d;
            }
        }
    }
    return float2(sqrt(first), sqrt(second) - sqrt(first));
}

// Smooth noise from 0 to 1 over `p`, repeating every `period` units: a
// slope at each whole point rather than a value, so its shapes do not line
// up along them where foam is cut from it.
float tiledNoise(float2 p, float period)
{
    float2 n = floor(p);
    float2 f = frac(p);
    float2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    float corner[4];
    for (uint i = 0; i < 4; i++)
    {
        float2 offset = float2(float(i & 1), float(i >> 1));
        float2 at = n + offset;
        corner[i] = dot(cellPoint(at - floor(at / period) * period) * 2.0 - 1.0, f - offset);
    }
    return saturate(0.5 + 1.2 * lerp(lerp(corner[0], corner[1], u.x), lerp(corner[2], corner[3], u.x), u.y));
}

// Smooth noise from 0 to 1 over the sea at `p`, a unit across, for foam.
float foamNoise(float2 p)
{
    return tiledNoise(p, 4096.0);
}

// Noise in three octaves over `p`, repeating every `period` units.
float tiledBillows(float2 p, float period)
{
    return tiledNoise(p, period) * 0.5 + tiledNoise(p * 2.0, period * 2.0) * 0.3 + tiledNoise(p * 4.0, period * 4.0) * 0.2;
}

// One texel of foam's pattern (storage image push.output): in red, fresh
// froth, highest where its bubbles clump, lowest in the holes between; in
// green, small bubbles, for under the surface; in blue, the rounded tops of
// the bubbles the froth is made of, 1 at a bubble's top; in alpha, the
// streaks old foam thins to.
[shader("compute")]
[numthreads(8, 8, 1)]
void foamPatternMain(uint3 id : SV_DispatchThreadID)
{
    float2 uv = (float2(id.xy) + 0.5) / float(FOAM_PATTERN);
    // Bent, so nothing in it lines up.
    float2 warp = float2(tiledBillows(uv * 4.0, 4.0), tiledBillows(uv * 4.0 + 0.37, 4.0)) - 0.5;
    float2 bent = uv + warp * 0.12;
    float body = tiledBillows(bent * 5.0, 5.0);
    float fine = tiledBillows(bent * 19.0, 19.0);
    float2 tiny = tiledCells(bent * 160.0, 160.0);
    float domes = sqrt(saturate(1.0 - pow(tiny.x / 0.5, 2.0)));
    // Fresh foam: clumps of small bubbles, with holes between.
    float froth = saturate((body * 0.75 + fine * 0.35 - 0.32) * 2.2) * (0.88 + 0.12 * domes);
    // Old foam: thin bubbly streaks drawn out by the water, and a few patches yet to burst.
    float2 drawn = uv + warp * 0.25;
    float streaks = max((1.0 - smoothstep(0.0, 0.03, abs(tiledBillows(drawn * 4.0, 4.0) - 0.5))) * 0.95,
        (1.0 - smoothstep(0.0, 0.025, abs(tiledBillows(drawn * 9.0 + 0.5, 9.0) - 0.5))) * 0.4);
    // Broken along their length, so they do not run on as unbroken threads.
    streaks *= smoothstep(0.38, 0.62, tiledBillows(drawn * 14.0 + 0.2, 14.0));
    float patches = smoothstep(0.62, 0.72, body);
    float lace = saturate(streaks * (0.5 + 0.5 * fine) * (0.8 + 0.2 * domes) + patches * (0.9 + 0.1 * domes) * 0.8);
    // Bubbles under the surface, small and scattered.
    float2 round = tiledCells(bent * 30.0 + 0.37, 30.0);
    float bubbles = (1.0 - smoothstep(0.05, 0.35, round.x)) * smoothstep(0.4, 0.7, tiledNoise(uv * 9.0, 9.0));
    storageImagesRgba16f[push.output][id.xy] = float4(froth, bubbles, domes, lace);
}

// Foam's pattern over the water resting at `rest`: two sizes of it laid
// over each other, so it does not visibly repeat, filtered by distance; at
// least `blur` mips softer. With `drifting`, the smaller drifts downwind
// with the foam the sea keeps, and the larger, turned, more slowly and a
// little across it, so the two never lie the same way over each other twice.
float4 foamPatternAt(Frame* frame, float2 rest, float blur = 0.0, bool drifting = true)
{
    Texture2D pattern = textures[NonUniformResourceIndex(frame->ocean.foamPattern)];
    SamplerState repeat = samplers[SAMPLER_LINEAR_REPEAT];
    float2 wind = drifting ? windDirection(frame) * FOAM_DRIFT * frame->time : 0.0;
    float2 a = (rest - wind) / FOAM_PATTERN_SIZE;
    float2 turned = float2(dot(rest, float2(0.8, -0.6)), dot(rest, float2(0.6, 0.8)));
    float2 b = (turned - float2(wind.y, wind.x) * 0.6) / (FOAM_PATTERN_SIZE * 2.7) + 0.31;
    float4 near = blur > 0.0 ? pattern.SampleLevel(repeat, a, blur) : pattern.Sample(repeat, a);
    float4 far = blur > 0.0 ? pattern.SampleLevel(repeat, b, blur) : pattern.Sample(repeat, b);
    return near * 0.65 + far * 0.35;
}

// Where on foam's pattern a pixel of the sea reads, and how old its foam
// is. The pattern rides the waves but is not carried along by the surf:
// that runs out from a rock on every side and back, and would stretch it
// round the rock.
struct FoamSpot
{
    float2 shift;
    float age;
};

// Foam's pattern at `at` for `spot`: dense froth while it is fresh, lace as
// it ages; `domes`, how its bubbles round up, flatter on old foam.
float frothPattern(Frame* frame, float2 at, FoamSpot spot, out float domes)
{
    float4 pattern = foamPatternAt(frame, at + spot.shift);
    float aged = smoothstep(0.25, 0.75, spot.age);
    domes = lerp(pattern.z, 0.3, aged);
    return lerp(pattern.x, pattern.w, aged);
}

// Foam seen as a layer of froth standing on the water: where the view
// meets it, how it leans there, how much sun reaches it past the clumps
// between, and how far down between them it is.
struct Froth
{
    float amount;
    float3 tilt;
    float sun;
    float crevice;
    float glint;
};

// How much froth stands at `at` on the pattern, from 0 to 1 of its layer:
// where there is foam, the rounded tops of its bubbles, sloping gently down
// to the water at its edges.
float frothHeight(Frame* frame, float2 at, float from, float edge, float coverage, FoamSpot spot)
{
    float domes;
    float pattern = frothPattern(frame, at, spot, domes);
    float there = smoothstep(from, from + edge * 2.0, pattern) * saturate(coverage * 4.0);
    return there * (0.85 + 0.15 * domes);
}

// The froth over the water at `rest` (on the foam's pattern), seen along
// `v`, lit from `l`: a layer up to a few centimetres thick, thicker the more
// foam there is and thinning out with distance by `near`, its height the
// pattern revealed as `from` and `edge` reveal it. The view is marched down
// through the layer to where it first meets froth, then towards the sun to
// see what clumps shade it.
Froth frothAt(Frame* frame, float2 rest, float3 v, float3 l, float coverage, float from, float edge, float near, FoamSpot spot)
{
    static const uint SHADOW_STEPS = 4;
    // More steps the more the view slants across the layer, so its sides do not break into slices.
    uint steps = uint(lerp(8.0, 24.0, saturate(1.0 - v.y * 1.5)));
    Froth froth;
    froth.amount = 0.0;
    froth.tilt = 0.0;
    froth.sun = 1.0;
    froth.crevice = 1.0;
    froth.glint = 0.0;
    // Old foam lies flat on the water.
    float thick = 0.03 * (0.5 + coverage) * (1.0 - 0.9 * spot.age) * near;
    // Where the view crosses the layer's top, over the water this pixel shows.
    float2 across = v.xz / max(v.y, 0.2) * thick;
    float before = 1.0;
    float beforeGap = frothHeight(frame, rest + across, from, edge, coverage, spot) - 1.0;
    float hit = -1.0;
    for (uint i = 1; i <= steps; i++)
    {
        float height = 1.0 - float(i) / float(steps);
        float gap = frothHeight(frame, rest + across * height, from, edge, coverage, spot) - height;
        if (gap >= 0.0)
        {
            hit = lerp(before, height, beforeGap / min(beforeGap - gap, -1e-4));
            break;
        }
        before = height;
        beforeGap = gap;
    }
    if (hit < 0.0)
    {
        return froth;
    }
    float2 at = rest + across * hit;
    // Thin where it barely stands off the water, the water showing through.
    froth.amount = smoothstep(0.0, 0.3, hit);
    // How it leans, from how its height changes either side.
    float e = 0.012;
    float dx = frothHeight(frame, at + float2(e, 0.0), from, edge, coverage, spot) - frothHeight(frame, at - float2(e, 0.0), from, edge, coverage, spot);
    float dz = frothHeight(frame, at + float2(0.0, e), from, edge, coverage, spot) - frothHeight(frame, at - float2(0.0, e), from, edge, coverage, spot);
    froth.tilt = float3(-dx, 0.0, -dz) * thick / (2.0 * e);
    // Clumps between it and the sun shade it, softly.
    float2 sunward = l.xz / max(l.y, 0.2) * thick;
    float shade = 0.0;
    for (uint j = 1; j <= SHADOW_STEPS; j++)
    {
        float height = hit + (1.0 - hit) * float(j) / float(SHADOW_STEPS);
        shade += saturate((frothHeight(frame, at + sunward * (height - hit), from, edge, coverage, spot) - height) * 4.0);
    }
    froth.sun = 1.0 - 0.75 * saturate(shade / float(SHADOW_STEPS) * 2.0);
    froth.crevice = 0.55 + 0.45 * hit;
    // A wet glint off each bubble's top.
    float3 bubbleNormal = normalize(float3(0.0, 1.0, 0.0) + froth.tilt);
    froth.glint = pow(saturate(dot(reflect(-v, bubbleNormal), l)), 80.0) * froth.sun * (1.0 - spot.age);
    return froth;
}

// How much foam a crest breaking at `rest` leaves behind: only where the
// water folds well past where crest foam begins, so the big breakers trail
// foam and the small ones' white is gone as they pass.
float breakingAt(Frame* frame, float2 rest, float depth)
{
    float folded = 1.0;
    float gusts = seaGusts(frame, rest);
    float reach = wavesReach(frame, rest, depth);
    for (uint c = 0; c < OCEAN_BREAKING_CASCADES; c++)
    {
        float4 d = textures[NonUniformResourceIndex(frame->ocean.displacement[c])].SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], cascadeUv(frame, c, rest), 1.0);
        folded += (d.w - 1.0) * shallowWeight(frame, c, depth, reach) * (c >= GUSTED_CASCADES ? gusts : 1.0);
    }
    float threshold = 0.1 + 0.45 * frame->ocean.foam;
    return frame->ocean.foam > 0.0 ? saturate((threshold - folded) / 0.3) : 0.0;
}

// How hard the Streams running into the sea churn it at `xz`: white where
// each pours in, the point a Stream's water body's size.z names, carried on
// out in a jet as wide as it, reaching further the faster it runs.
float pouredIn(Frame* frame, float2 xz)
{
    float churned = 0.0;
    for (uint i = frame->ocean.pools; i < frame->ocean.pools + frame->ocean.streams; i++)
    {
        WaterBody body = buffers()->waterBodies[i];
        if (body.liquid != LIQUID_WATER || body.size.z < 0.0)
        {
            continue;
        }
        StreamPoint end = buffers()->streamPoints[body.shape + uint(body.size.z)];
        if (abs(end.meets - frame->ocean.level) > 1e-3)
        {
            continue;
        }
        float2 along = normalize(end.tangent.xz + float2(0.0, 1e-5));
        float2 off = xz - end.position.xz;
        float ahead = dot(off, along);
        float aside = abs(dot(off, float2(-along.y, along.x)));
        float reach = 1.0 + end.speed * 2.5;
        float jet = saturate(1.0 - aside / (end.width * 0.5 + max(ahead, 0.0) * 0.3)) * saturate(1.0 + ahead) * saturate(1.0 - ahead / reach);
        churned += jet * saturate(end.speed / 3.0);
    }
    return churned;
}

// One texel of the foam round the camera (storage image push.output), kept
// by where the water rests, as the surface is drawn, so it rides the waves'
// orbits as the water does and stays behind as a breaking crest runs on: a
// streak down the wave's back. In red, how much foam there is; in green,
// how much of it is fresh, the rest ageing towards lace. It is made where
// crests break and where the water surges against the ground, drifts
// downwind, runs up the shore and drains back with each wave, spreads and
// fades. Last
// frame's foam in push.textures.x, its first texel's corner in the bits of
// push.textures.yz, NaN on the first frame.
[shader("compute")]
[numthreads(8, 8, 1)]
void oceanFoamMain(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= FOAM_TEXELS))
    {
        return;
    }
    Frame* frame = push.frame;
    float2 here = frame->ocean.foamOrigin + (float2(id.xy) + 0.5) * FOAM_TEXEL;
    float dt = clamp(frame->deltaTime, 1e-4, 0.1);
    // Where the waves have carried the water resting here, and how fast it is rising.
    float restingDepth = seaDepth(frame, here);
    float3 moved = oceanMoved(frame, here, FOAM_TEXEL, false, 1.0, restingDepth);
    float rising = (moved.y - oceanMoved(frame, here, FOAM_TEXEL, true, 1.0, restingDepth).y) / dt;
    float2 at = here + moved.xz;
    float waterY = frame->ocean.level + moved.y;
    float ground = groundUnder(frame, at, waterY, false);
    float depth = waterY - ground;
    // Ground standing out of the water a stride or so round, as round a rock or up a beach, and which way it rises.
    float land = 0.0;
    float2 uphill = 0.0;
    for (uint k = 0; k < 8; k++)
    {
        float2 around = float2(cos(float(k) * PI / 4.0), sin(float(k) * PI / 4.0));
        float there = groundUnder(frame, at + around, waterY, false);
        land += saturate((there - waterY + 0.3) / 0.6);
        uphill += around * clamp(there - ground, -2.0, 2.0);
    }
    // Fading out where the ground stands out of the water, rather than stopping on the edge of a texel.
    float wet = smoothstep(-0.5, -0.1, depth);
    float contact = wet * max(saturate(1.0 - depth / 0.5), saturate(land / 8.0 * 2.5));
    // Carried downwind, and near land up towards it as a wave comes in, and back more slowly as it drains.
    float2 towards = length(uphill) > 1e-3 ? normalize(uphill) : 0.0;
    float2 flow = windDirection(frame) * FOAM_DRIFT + towards * clamp(rising * (rising > 0.0 ? 1.2 : 0.4), -1.5, 1.5) * contact;

    float4 kept = 0.0;
    float2 previousOrigin = float2(asfloat(push.textures.y), asfloat(push.textures.z));
    float2 uv = (here - flow * dt - previousOrigin) / (float(FOAM_TEXELS) * FOAM_TEXEL);
    if (!isnan(previousOrigin.x) && all(uv > 0.0) && all(uv < 1.0))
    {
        Texture2D before = textures[NonUniformResourceIndex(push.textures.x)];
        SamplerState clamped = samplers[SAMPLER_LINEAR_CLAMP];
        float nudge = 0.5 / float(FOAM_TEXELS);
        float4 round = before.SampleLevel(clamped, uv + float2(nudge, nudge), 0.0) + before.SampleLevel(clamped, uv - float2(nudge, nudge), 0.0)
            + before.SampleLevel(clamped, uv + float2(nudge, -nudge), 0.0) + before.SampleLevel(clamped, uv + float2(-nudge, nudge), 0.0);
        // Spreading out a little as it goes.
        kept = lerp(before.SampleLevel(clamped, uv, 0.0), round * 0.25, 1.0 - exp(-dt * 4.0));
    }
    // Crests make it as they break; water churning against the ground, each place a little differently, fresh as
    // it surges up, the more the faster it comes. Fresh foam ages into lace in a second or so; all of it is gone in
    // several.
    float breaking = breakingAt(frame, here, restingDepth);
    // Waves break as they reach water not much deeper than they are high: the crests the open sea would bring here,
    // before the shallows calm them, tumble into surf down their rising fronts, in stretches along the shore. Only
    // where they reach: over flat shallows, as a flooded floor, they broke before getting there.
    if (restingDepth > 0.0 && restingDepth < 6.0)
    {
        float crest = oceanMoved(frame, here, FOAM_TEXEL, false).y;
        float front = saturate((crest - oceanMoved(frame, here, FOAM_TEXEL, true).y) / dt * 2.0);
        float tall = saturate((crest - 0.45 * restingDepth) / (0.3 * restingDepth + 0.1));
        float reach = wavesReach(frame, here, restingDepth);
        float2 place = levelXZ(frame, here, 4096.0);
        breaking = max(breaking, tall * front * reach * smoothstep(0.3, 0.7, foamNoise(place * 0.25 + frame->time * 0.05)));
    }
    // Only as the waves move the water against the ground: shallow water lying still, as over a flooded floor, stays
    // clear, however long it lies there.
    float surging = saturate(rising * 3.0);
    float moving = 0.02 + saturate(abs(rising) * 3.0);
    float churn = contact * moving * (0.2 + 1.4 * foamNoise(levelXZ(frame, here, 4096.0) * 0.4 + frame->time * 0.1)) * 3.0 * dt;
    float poured = pouredIn(frame, here) * 2.0 * dt;
    float amount = saturate(max(kept.r * exp(-dt / 6.0), breaking) + churn + poured);
    float fresh = min(saturate(max(kept.g * exp(-dt / 1.0), breaking) + churn * surging + poured), amount);
    storageImagesRgba16f[push.output][id.xy] = float4(amount * wet, fresh * wet, 0.0, 0.0);
}

// The foam round the camera at `rest` (oceanFoamMain): how much, and how
// much of it fresh; none outside the square it keeps.
float4 keptFoam(Frame* frame, float2 rest)
{
    float2 uv = (rest - frame->ocean.foamOrigin) / (float(FOAM_TEXELS) * FOAM_TEXEL);
    if (!oceanHas(frame, OCEAN_FOAM_TRAILS) || any(uv <= 0.0) || any(uv >= 1.0))
    {
        return 0.0;
    }
    // Smoothly, so its texels' edges do not show where foam is revealed from it.
    return smoothSample(textures[NonUniformResourceIndex(frame->ocean.foamTexture)], uv, float(FOAM_TEXELS));
}

// The scene's depth before the sea is drawn into it, push.texture, into the
// R32F storage image push.output: for how deep the water is to what lies
// under it.
[shader("compute")]
[numthreads(8, 8, 1)]
void waterDepthCopyMain(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= push.size))
    {
        return;
    }
    storageImagesR32f[push.output][id.xy] = textures[NonUniformResourceIndex(push.texture)].Load(int3(id.xy, 0)).r;
}

// ---------------------------------------------------------------- The surface

struct WaterOut
{
    float4 position : SV_Position;
    float3 world : POSITION;
    // Where the water drawn there rests, before the waves move it.
    float2 rest : REST;
    float4 currentClip : CURRENT_CLIP;
    float4 previousClip : PREVIOUS_CLIP;
    // SEA, or the Pool or Stream it is of.
    nointerpolation uint body : BODY;
    // A Stream's: how it flows across the ground, in metres a second; how much it foams; and how far it is from
    // either end, in points.
    float4 stream : STREAM;
    // Which way is up from the water's surface before its ripples: a Stream's as its bed slopes.
    float3 up : UP;
    // A Stream's: how long what flows there has taken to come from its start, in seconds; and how far across it,
    // from -1 at one bank to 1 at the other.
    float2 lava : LAVA;
    // A Stream's: half how wide it is, in metres, and how fast it flows in its middle, in metres a second.
    float2 reach : REACH;
    // A Stream's: how far into its mouth it is, where it runs into the sea, a Pool or another Stream, from 0 upstream
    // to 1; negative unless into the sea, whose waves take over there.
    float mouth : MOUTH;
};

float2 cascadeUv(Frame* frame, uint cascade, float2 rest)
{
    return rest / frame->ocean.sizes[cascade] + frame->ocean.phases[cascade] + 0.5 / float(OCEAN_N);
}

// How much of cascade `cascade` water has whose `swell` says how much of
// the sea's long waves it takes: a Pool has the short waves and ripples
// always, so raised or lowered it moves as the sea round it does.
float cascadeShare(uint cascade, float swell)
{
    return cascade >= 2 ? 1.0 : swell;
}

// How far the waves move the water resting at `rest`, sampled as coarsely
// as the grid there is `spacing` metres apart, so waves shorter than it do
// not alias; last frame's with `previous`; with as much of the long swell
// as `swell` says; in water `depth` metres deep, the waves dying away in
// the shallows.
float3 oceanMoved(Frame* frame, float2 rest, float spacing, bool previous, float swell = 1.0, float depth = 1e4)
{
    float3 moved = 0.0;
    float gusts = seaGusts(frame, rest);
    float reach = wavesReach(frame, rest, depth);
    for (uint c = 0; c < oceanCascades(frame); c++)
    {
        uint image = previous ? frame->ocean.previous[c] : frame->ocean.displacement[c];
        float mip = max(log2(spacing / (frame->ocean.sizes[c] / float(OCEAN_N))), 0.0);
        float3 d = textures[NonUniformResourceIndex(image)].SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], cascadeUv(frame, c, rest), mip).xyz;
        moved += d * cascadeShare(c, swell) * shallowWeight(frame, c, depth, reach) * (c >= GUSTED_CASCADES ? gusts : 1.0);
    }
    moved.xz *= sidewaysWeight(depth);
    return moved;
}

// How far apart ring `ring` round the camera has its points, in metres:
// the first WATER_SPACING, each twice the last.
float ringSpacing(uint ring)
{
    return WATER_SPACING * exp2(float(ring));
}

// The middle of the ring round `camera` whose points are `spacing` apart: on
// a whole number of twice its spacing, so its points stay put as the camera
// moves, and the finer ring inside it ends on its points.
float2 ringCentre(float2 camera, float spacing)
{
    return floor(camera / (2.0 * spacing)) * 2.0 * spacing;
}

// Where ring `ring` round `camera` starts: its corner with the lowest x and z.
float2 ringCorner(float2 camera, uint ring)
{
    float spacing = ringSpacing(ring);
    return ringCentre(camera, spacing) - float(WATER_QUADS) * 0.5 * spacing;
}

// Whether ring `ring` round `camera` reaches over `at`.
bool ringHolds(float2 camera, uint ring, float2 at)
{
    float spacing = ringSpacing(ring);
    return all(abs(at - ringCentre(camera, spacing)) < float(WATER_QUADS) * 0.5 * spacing);
}

// Whether quad `cell` of ring `ring` round `camera` is left out, as the finer
// ring inside it covers it. Rings meet at multiples of the coarser one's
// spacing, so a quad is wholly in or out.
bool ringCovered(float2 camera, uint ring, uint2 cell)
{
    float2 middle = ringCorner(camera, ring) + (float2(cell) + 0.5) * ringSpacing(ring);
    return ring > 0 && ringHolds(camera, ring - 1, middle);
}

// Where point `grid` of ring `ring` round `camera` rests. Near the ring's
// outer edge its odd points slide onto the coarser ring's, so the two meet
// without cracks; `sampled` is how coarsely to read the waves there, as
// coarsely as the coarser ring where they meet, so both put a shared point
// at one height.
float2 ringRest(float2 camera, uint ring, uint2 grid, out float sampled)
{
    float spacing = ringSpacing(ring);
    float2 rest = ringCorner(camera, ring) + float2(grid) * spacing;
    float edge = float(min(min(grid.x, grid.y), min(WATER_QUADS - grid.x, WATER_QUADS - grid.y)));
    float morph = ring + 1 < WATER_RINGS ? saturate(1.0 - edge / 8.0) : 0.0;
    sampled = spacing * exp2(morph);
    return rest - float2(grid % 2) * spacing * morph;
}

// Where the sea's water resting at `rest` is drawn, its waves read as
// coarsely as `sampled` metres, in water `depth` metres deep; last frame's
// with `previous`.
float3 seaPoint(Frame* frame, float2 rest, float sampled, bool previous, float depth)
{
    return float3(rest.x, frame->ocean.level, rest.y) + oceanMoved(frame, rest, sampled, previous, 1.0, depth);
}

// A corner of a quad of ring `ring` round the camera, each ring leaving out
// what the finer ring inside it covers (ringCovered, ringRest).
[shader("vertex")]
WaterOut waterVertex(uint vertexId : SV_VertexID, uint ring : SV_InstanceID)
{
    Frame* frame = push.frame;
    static const uint2 corners[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(1, 0), uint2(0, 1), uint2(1, 1) };
    uint quad = vertexId / 6;
    uint2 cell = uint2(quad % WATER_QUADS, quad / WATER_QUADS);
    float2 camera = frame->cameraPosition.xz;
    if (ringCovered(camera, ring, cell))
    {
        return nothing();
    }
    WaterOut o;
    float sampled;
    float2 rest = ringRest(camera, ring, cell + corners[vertexId % 6], sampled);
    float depth = seaDepth(frame, rest);
    float3 world = seaPoint(frame, rest, sampled, false, depth);
    float3 before = seaPoint(frame, rest, sampled, true, depth);
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.rest = rest;
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(before, 1.0));
    o.body = SEA;
    o.stream = 0.0;
    o.lava = 0.0;
    o.reach = 0.0;
    o.mouth = 0.0;
    o.up = float3(0.0, 1.0, 0.0);
    return o;
}

// A vertex drawn nowhere: all of a quad's corners at one point outside the
// view.
WaterOut nothing()
{
    WaterOut o;
    o.position = float4(2.0, 2.0, 0.5, 1.0);
    o.world = 0.0;
    o.rest = 0.0;
    o.currentClip = o.position;
    o.previousClip = o.position;
    o.body = SEA;
    o.stream = 0.0;
    o.lava = 0.0;
    o.reach = 0.0;
    o.mouth = 0.0;
    o.up = float3(0.0, 1.0, 0.0);
    return o;
}

// Whether Pool `pool` is drawn with rings round the camera rather than its
// own grid: when its grid would be coarser than the rings' finest.
bool poolRinged(WaterBody pool)
{
    return max(pool.size.x, pool.size.z) > RINGED_POOL;
}

// How many quads a side the grid or a ring of Pool `pool` has.
uint poolQuads(WaterBody pool)
{
    return poolRinged(pool) ? WATER_QUADS : POOL_QUADS;
}

// The camera across Pool `pool`'s footprint: what its rings are round, laid
// along its sides and turned with it.
float2 poolCamera(Frame* frame, WaterBody pool)
{
    return transform(pool.toLocal, float4(frame->cameraPosition, 1.0)).xz;
}

// Whether Pool `pool` draws quad `cell` of ring `ring` (of its grid, which
// is ring 0, when it has no rings): only where it covers some of its
// footprint that no finer ring does. A ring's corners slide back up to a
// quad's width (ringRest), so a quad reaches one further back than it lies.
bool poolDraws(Frame* frame, WaterBody pool, uint ring, uint2 cell)
{
    if (!poolRinged(pool))
    {
        return ring == 0;
    }
    float2 camera = poolCamera(frame, pool);
    float spacing = ringSpacing(ring);
    float2 low = ringCorner(camera, ring) + float2(cell) * spacing;
    float2 half = pool.size.xz * 0.5;
    return !ringCovered(camera, ring, cell) && all(low - spacing < half) && all(low + spacing > -half);
}

// Where point `grid` of Pool `pool`'s ring `ring` (or its grid) rests across
// its footprint, kept inside its sides; `sampled` is how coarsely the waves
// are read there, as far apart as the points are.
float2 poolRest(Frame* frame, WaterBody pool, uint ring, uint2 grid, out float sampled)
{
    if (!poolRinged(pool))
    {
        sampled = max(pool.size.x, pool.size.z) / float(POOL_QUADS);
        return (float2(grid) / float(POOL_QUADS) - 0.5) * pool.size.xz;
    }
    float2 half = pool.size.xz * 0.5;
    return clamp(ringRest(poolCamera(frame, pool), ring, grid, sampled), -half, half);
}

// Where the water of Pool `pool` resting `across` its footprint is drawn,
// across it and how high, its waves read as coarsely as `sampled` metres:
// moved up and down in full, but sideways less and less towards its sides
// and never past them, so its surface stays inside its walls however high
// the waves. Last frame's with `previous`.
float3 poolPoint(Frame* frame, WaterBody pool, float2 across, float sampled, bool previous)
{
    float3 flat = transform(pool.toWorld, float4(across.x, 0.0, across.y, 1.0)).xyz;
    float3 moved;
    if (pool.liquid == LIQUID_LAVA)
    {
        // Lava is too thick for waves: where it is molten it heaves, slowly (lavaFragment's, at the same places),
        // where its points are near enough each other to show it. Its bubbles' domes are meshes of their own.
        float t = frame->time;
        float2 lake = flat.xz + levelShift(frame, pool.toWorld.c3.xz, 4096.0);
        float cooled = LAKE_TURNOVER * lakeAge(lake, t) / pool.lava.x;
        moved = float3(0.0, lavaHeave(lake + lakeDrift(t), t, cooled) * saturate(2.0 - sampled / 0.6), 0.0);
    }
    else if (pool.shape != 0)
    {
        // A Dry Area's bilge lies in a hold as shallow as it is: its ripples die away over the floor as the sea's
        // waves do over shallows, and its troughs never reach the floor, however little water there is.
        float depth = pool.size.y;
        moved = transform(pool.toLocal, float4(oceanMoved(frame, flat.xz, sampled, previous, pool.waves, depth), 0.0)).xyz;
        moved.y = max(moved.y, -0.5 * depth);
    }
    else
    {
        moved = transform(pool.toLocal, float4(oceanMoved(frame, flat.xz, sampled, previous, pool.waves), 0.0)).xyz;
    }
    float2 half = pool.size.xz * 0.5;
    float2 room = half - abs(across);
    float2 held = across + moved.xz * saturate(min(room.x, room.y) / max(0.15 * min(pool.size.x, pool.size.z), 0.01));
    held = clamp(held, -half, half);
    return float3(held.x, moved.y, held.y);
}

// A corner of a quad of Pool push.list's surface, at its height, with the
// sea's smallest waves on it as much as it says. A large Pool is drawn
// with ring `ring` round the camera as the sea is (waterVertex), along its
// sides and turned with it, cut off at its sides; a small one with a grid
// over its footprint.
[shader("vertex")]
WaterOut poolVertex(uint vertexId : SV_VertexID, uint ring : SV_InstanceID)
{
    Frame* frame = push.frame;
    static const uint2 corners[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(1, 0), uint2(0, 1), uint2(1, 1) };
    WaterBody body = buffers()->waterBodies[push.list];
    uint quad = vertexId / 6;
    uint quads = poolQuads(body);
    uint2 cell = uint2(quad % quads, quad / quads);
    if (!poolDraws(frame, body, ring, cell))
    {
        return nothing();
    }
    float sampled;
    float2 across = poolRest(frame, body, ring, cell + corners[vertexId % 6], sampled);
    float3 world = transform(body.toWorld, float4(poolPoint(frame, body, across, sampled, false), 1.0)).xyz;
    float3 before = transform(body.toWorld, float4(poolPoint(frame, body, across, sampled, true), 1.0)).xyz;
    if (body.liquid == LIQUID_LAVA)
    {
        // What a lake of lava shows here was a little way off last frame, as its plates drift.
        float2 drifted = lakeDrift(frame->time) - lakeDrift(frame->time - frame->deltaTime);
        before += float3(drifted.x, 0.0, drifted.y);
    }
    WaterOut o;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.rest = transform(body.toWorld, float4(across.x, 0.0, across.y, 1.0)).xz;
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(before, 1.0));
    o.body = push.list;
    o.stream = 0.0;
    o.lava = 0.0;
    o.reach = 0.0;
    o.mouth = 0.0;
    o.up = float3(0.0, 1.0, 0.0);
    return o;
}

// A quad's corners as drawnWeights takes them.
static const uint2 QUAD_CORNERS[4] = { uint2(0, 0), uint2(1, 0), uint2(0, 1), uint2(1, 1) };

// Which of a quad's two triangles is drawn over `at` and how much each of
// its corners counts there, the quad's corners resting at `rest` (in
// QUAD_CORNERS' order) and `f` how far across the quad `at` is had they not
// moved; its points `spacing` apart. Each quad is two triangles split from
// its (0, 1) corner to its (1, 0) one, as waterVertex and poolVertex draw
// it: the triangle's first corner is `first`, (0, 0) or (1, 1), and the
// weights are for it, (1, 0) and (0, 1).
float3 drawnWeights(float2 rest[4], float2 at, float2 f, float spacing, out uint first)
{
    // Which side of the split `at` is on: the (1, 1) corner's, or the (0, 0) one's.
    float2 split = rest[2] - rest[1];
    float2 toPoint = at - rest[1];
    float2 toFar = rest[3] - rest[1];
    first = (split.x * toPoint.y - split.y * toPoint.x) * (split.x * toFar.y - split.y * toFar.x) > 0.0 ? 3 : 0;
    float2 e1 = rest[1] - rest[first];
    float2 e2 = rest[2] - rest[first];
    float2 p = at - rest[first];
    float area = e1.x * e2.y - e1.y * e2.x;
    if (abs(area) > 1e-4 * spacing * spacing)
    {
        float2 w = float2(p.x * e2.y - p.y * e2.x, e1.x * p.y - e1.y * p.x) / area;
        // Kept on the triangle where a ring's corners slid past `at`.
        float3 weights = max(float3(1.0 - w.x - w.y, w), 0.0);
        return weights / (weights.x + weights.y + weights.z);
    }
    // Squashed flat where the corners slid together: weighed as if they had not.
    float2 g = saturate(f);
    first = g.x + g.y > 1.0 ? 3 : 0;
    return first == 3 ? float3(g.x + g.y - 1.0, 1.0 - g.y, 1.0 - g.x) : float3(1.0 - g.x - g.y, g);
}

// The point of Pool `pool`'s surface as poolVertex draws it whose water rests
// `across` its footprint, across it and how high: on the triangle drawn
// there, between its corners as they are moved (drawnWeights). Its corners
// can slide near a ring's edge or stop at the Pool's sides, so `across` is
// weighed between where they rest.
float3 poolDrawnAt(Frame* frame, WaterBody pool, float2 across)
{
    uint ring = 0;
    float2 at;
    float spacing;
    if (poolRinged(pool))
    {
        float2 camera = poolCamera(frame, pool);
        while (ring + 1 < WATER_RINGS && !ringHolds(camera, ring, across))
        {
            ring++;
        }
        spacing = ringSpacing(ring);
        at = (across - ringCorner(camera, ring)) / spacing;
    }
    else
    {
        spacing = min(pool.size.x, pool.size.z) / float(POOL_QUADS);
        at = (across / pool.size.xz + 0.5) * float(POOL_QUADS);
    }
    uint2 cell = uint2(clamp(floor(at), 0.0, float(poolQuads(pool) - 1)));
    float sampled[4];
    float2 rest[4];
    for (uint i = 0; i < 4; i++)
    {
        rest[i] = poolRest(frame, pool, ring, cell + QUAD_CORNERS[i], sampled[i]);
    }
    uint first;
    float3 weights = drawnWeights(rest, across, at - float2(cell), spacing, first);
    float3 drawn = poolPoint(frame, pool, rest[first], sampled[first], false) * weights.x;
    drawn += poolPoint(frame, pool, rest[1], sampled[1], false) * weights.y;
    drawn += poolPoint(frame, pool, rest[2], sampled[2], false) * weights.z;
    return drawn;
}

// How high Pool `pool`'s surface is drawn over `world`, as poolDrawnAt finds
// it, so a waterline meets the surface as drawn however coarse its quads
// there: found by undoing its waves' sideways pinch `steps` times, so the
// height is that of the water the waves moved over `world`.
float poolDrawnHeight(Frame* frame, WaterBody pool, float3 world, uint steps)
{
    float2 target = transform(pool.toLocal, float4(world, 1.0)).xz;
    float2 half = pool.size.xz * 0.5;
    float2 across = clamp(target, -half, half);
    float3 drawn = poolDrawnAt(frame, pool, across);
    for (uint i = 0; i < steps; i++)
    {
        across = clamp(across + target - drawn.xz, -half, half);
        drawn = poolDrawnAt(frame, pool, across);
    }
    return transform(pool.toWorld, float4(drawn, 1.0)).y;
}

// The point of the sea's surface as waterVertex draws it whose water rests
// at `rest`: on the triangle drawn there, between its corners as the waves
// move them (drawnWeights). Near a ring's edge its corners slide onto the
// coarser ring's (ringRest), so `rest` is weighed between where they rest.
float3 seaDrawnAt(Frame* frame, float2 rest)
{
    float2 camera = frame->cameraPosition.xz;
    uint ring = 0;
    while (ring + 1 < WATER_RINGS && !ringHolds(camera, ring, rest))
    {
        ring++;
    }
    float spacing = ringSpacing(ring);
    float2 at = (rest - ringCorner(camera, ring)) / spacing;
    uint2 cell = uint2(clamp(floor(at), 0.0, float(WATER_QUADS - 1)));
    float sampled[4];
    float2 corners[4];
    for (uint i = 0; i < 4; i++)
    {
        corners[i] = ringRest(camera, ring, cell + QUAD_CORNERS[i], sampled[i]);
    }
    uint first;
    float3 weights = drawnWeights(corners, rest, at - float2(cell), spacing, first);
    float3 drawn = seaPoint(frame, corners[first], sampled[first], false, seaDepth(frame, corners[first])) * weights.x;
    drawn += seaPoint(frame, corners[1], sampled[1], false, seaDepth(frame, corners[1])) * weights.y;
    drawn += seaPoint(frame, corners[2], sampled[2], false, seaDepth(frame, corners[2])) * weights.z;
    return drawn;
}

// How high the sea's surface is drawn over `world`, as seaDrawnAt finds it,
// so a waterline meets the surface as drawn: found by undoing the waves'
// sideways pinch `steps` times, so the height is that of the water the
// waves moved over `world`.
float seaDrawnHeight(Frame* frame, float3 world, uint steps)
{
    float2 rest = world.xz;
    float3 drawn = seaDrawnAt(frame, rest);
    for (uint i = 0; i < steps; i++)
    {
        rest += world.xz - drawn.xz;
        drawn = seaDrawnAt(frame, rest);
    }
    return drawn.y;
}

// ---------------------------------------------------------------- Streams

// How fast a Stream runs, from 0 where it idles along to 1 where it races: what its ripples, its standing waves and
// its foam go by.
float streamQuick(float speed)
{
    return saturate((speed - 1.0) / 2.5);
}

// Smooth noise from 0 to 1, a unit across, for a Stream's waves, churn and streaks. Its cells' numbers are taken
// from a sine (cellPoint), which do not come out the same from one use to the next, so it can break along its
// lattice (lava.slang's lavaCell says why, and lava no longer uses it). Streams were tuned with it as it is.
float streamNoise(float2 p)
{
    float2 n = floor(p);
    float2 f = frac(p);
    f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    float a = cellPoint(n).x;
    float b = cellPoint(n + float2(1, 0)).x;
    float c = cellPoint(n + float2(0, 1)).x;
    float d = cellPoint(n + float2(1, 1)).x;
    return lerp(lerp(a, b, f.x), lerp(c, d, f.x), f.y);
}

// How high a Stream's water stands over its surface at `xz`, in metres, flowing `flow` metres a second across the
// ground, `rapids` of the way to white water (0 to 1). Rapids ride over their bed in standing waves, which stay
// where they are, their crests across the flow, longer the faster it runs, in trains here and there, and churn as
// they go. Water short of rapids stands in none: what it meets shapes it (streamWake).
float streamSwell(float2 xz, float2 flow, float rapids, float time)
{
    float speed = length(flow);
    float standing = 0.13 * rapids;
    if (standing <= 0.0)
    {
        return 0.0;
    }
    float2 along = flow / max(speed, 1e-4);
    float s = dot(xz, along);
    float t = dot(xz, float2(-along.y, along.x));
    float trains = streamNoise(float2(s * 0.11, t * 0.6) + 3.0);
    float wave = sin(6.2832 * s / clamp(0.5 * speed * speed, 0.6, 2.8) + 2.5 * streamNoise(float2(s * 0.45, t * 0.16))) * smoothstep(0.3, 0.75, trains);
    float churn = streamNoise(xz * 1.4 - flow * time * 0.6) + 0.5 * streamNoise(xz * 3.1 + 7.0 - flow * time * 0.9) - 0.75;
    return standing * wave + 0.14 * rapids * churn;
}

// How much stands in a Stream's way at `there`, a place on its surface, from 0 for open water to 1: a rock standing
// out of it, or its bed so near under it that the water breaks over it, water `clear` metres deep running over
// what is under it without breaking. Read from the picture's depth behind the water (push.textures.y), so what is
// out of sight is not found.
float streamBlocked(Frame* frame, float3 there, float clear)
{
    float4 clip = transform(frame->viewProj, float4(there, 1.0));
    float2 uv = clip.xy / max(clip.w, 1e-4) * 0.5 + 0.5;
    float ahead = clipViewDepth(frame, clip);
    if (ahead <= frame->near || any(uv <= 0.0) || any(uv >= 1.0))
    {
        return 0.0;
    }
    float behind = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(uv * float2(frame->viewport)), 0)).r;
    float gap = viewDepthOr(frame, behind, 1e4) - ahead;
    // Something in front of the water there, near enough to be standing in it; or the bed just under it.
    float3 toCamera = towardsEye(frame, there);
    return gap < 0.0 ? step(-2.5, gap) : saturate(1.0 - gap * saturate(toCamera.y + 0.15) / clear) * 0.7;
}

// How what stands in a Stream disturbs the water at `world`, on its surface, each from 0 to 1.
struct StreamWake
{
    // Straight downstream of it: the trail of white water it leaves.
    float trail;
    // Out along either arm of the V its wake spreads into, to the left and the right looking downstream.
    float2 arms;
    // Just upstream of it: the wave the water piles into against it.
    float bow;
};

// What stands in the Stream round `world`, running `speed` metres a second along `way` with `beside` to its left:
// looked for a few places straight upstream, a few out along each arm of a V upstream, and just downstream. Each
// place a little nearer or further from pixel to pixel and frame to frame, so no step shows where one ends.
StreamWake streamWake(Frame* frame, float3 world, float3 way, float3 beside, float speed, float2 pixel, bool spreading)
{
    // As deep as this, water this fast runs over what is under it without breaking.
    float clear = min(0.04 + 0.08 * speed * speed, 0.35);
    float reach = 0.5 + 0.25 * speed;
    float jitter = frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715)) + float(frame->frameIndex % 64) * 0.61803));
    StreamWake wake;
    wake.trail = 0.0;
    wake.arms = 0.0;
    wake.bow = 0.0;
    for (uint i = 0; i < 5; i++)
    {
        float far = (float(i) + jitter) / 5.0;
        wake.trail = max(wake.trail, streamBlocked(frame, world - way * (0.15 + 3.2 * far * far) * reach, clear) * (1.0 - far));
    }
    // The arms lie a little over twenty degrees either side of the flow; not looked for without `spreading`.
    for (uint i = 0; i < (spreading ? 3 : 0); i++)
    {
        float far = (float(i) + jitter) / 3.0;
        float off = (0.3 + 3.4 * far) * reach;
        float fades = 1.0 - far;
        wake.arms.x = max(wake.arms.x, streamBlocked(frame, world - (way * 0.92 + beside * 0.39) * off, clear) * fades);
        wake.arms.y = max(wake.arms.y, streamBlocked(frame, world - (way * 0.92 - beside * 0.39) * off, clear) * fades);
    }
    for (uint i = 0; i < 2; i++)
    {
        float far = (float(i) + jitter) / 2.0;
        wake.bow = max(wake.bow, step(0.99, streamBlocked(frame, world + way * (0.12 + 0.55 * far) * reach, clear)) * (1.0 - far));
    }
    return wake;
}

// Stream `body` `along` points down it, between two of its `points` points.
StreamPoint streamPointAt(WaterBody body, float along, uint points)
{
    uint first = min(uint(max(along, 0.0)), points - 1);
    uint next = min(first + 1, points - 1);
    float f = saturate(along - float(first));
    StreamPoint a = buffers()->streamPoints[body.shape + first];
    StreamPoint b = buffers()->streamPoints[body.shape + next];
    StreamPoint p;
    p.position = lerp(a.position, b.position, f);
    p.width = lerp(a.width, b.width, f);
    p.tangent = normalize(lerp(a.tangent, b.tangent, f));
    p.speed = lerp(a.speed, b.speed, f);
    p.foam = lerp(a.foam, b.foam, f);
    p.age = lerp(a.age, b.age, f);
    p.mouth = lerp(a.mouth, b.mouth, f);
    p.meets = b.mouth > 0.0 ? b.meets : a.meets;
    return p;
}

// A corner of a quad of Stream push.list's strip: STREAM_ACROSS quads across
// it, STREAM_ALONG rows of them from each of its push.level points to the
// next, as wide as each point says, sloping along with its bed; flowing as
// fast as each point says in the middle and a third of that at its banks.
// Water lies flat across. Lava is thick: it stands as high as it is deep,
// its top level and its sides rounding down to its bed, and each end of it
// rounds off into a lobe.
[shader("vertex")]
WaterOut streamVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    static const uint2 corners[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(1, 0), uint2(0, 1), uint2(1, 1) };
    WaterBody body = buffers()->waterBodies[push.list];
    uint quad = vertexId / 6;
    uint2 grid = uint2(quad % STREAM_ACROSS, quad / STREAM_ACROSS) + corners[vertexId % 6];
    // How far down it, and from either end, in points.
    float last = float(push.level - 1);
    float down = float(grid.y) / float(STREAM_ALONG);
    float ends = min(down, last - down);
    bool lava = body.liquid == LIQUID_LAVA;
    // Each end of lava rounds off into a lobe: its rows there lie round a quarter turn, the last where it ends.
    float swing = saturate(ends / LAVA_TOE) * PI * 0.5;
    if (lava && ends < LAVA_TOE)
    {
        ends = LAVA_TOE * (1.0 - cos(swing));
        down = down * 2.0 < last ? ends : last - ends;
    }
    StreamPoint p = streamPointAt(body, down, push.level);
    float across = float(grid.x) / float(STREAM_ACROSS) * 2.0 - 1.0;
    float2 level = normalize(p.tangent.xz + float2(0.0, 1e-5));
    float3 right = float3(level.y, 0.0, -level.x);
    float3 up = normalize(cross(p.tangent, right));
    float half = p.width * 0.5;
    float sunk = 0.0;
    if (lava)
    {
        // More of its points towards its sides, where it rounds down.
        across = sign(across) * (1.0 - pow(1.0 - abs(across), 1.6));
        float lobe = sin(swing);
        half *= lobe;
        float out = saturate((abs(across) - 0.6) / 0.4);
        float toe = cos(swing);
        sunk = body.size.y * (1.0 - sqrt(max(1.0 - out * out - toe * toe, 0.0)));
        // Facing out over its sides, and on past each end.
        float lean = min(out / sqrt(max(1.0 - out * out, 1e-4)), 3.0) * body.size.y / max(0.4 * half, 0.05);
        float tip = min(cos(swing) / max(lobe, 0.05), 3.0) * body.size.y / LAVA_TOE;
        float3 onward = normalize(float3(level.x, 0.0, level.y)) * (down * 2.0 > last ? 1.0 : -1.0);
        up = normalize(up + right * sign(across) * min(lean, 3.0) + onward * tip);
        // Where it is molten it heaves, slowly (lavaFragment's, at the same places), carried down with it.
        float pace = max(body.lava.z, 0.02);
        float2 plate = float2((frame->time - p.age) * pace, across * half);
        sunk -= lavaHeave(plate, frame->time, p.age * streamCooling(across) / body.lava.x) * lobe;
    }
    else
    {
        // Fast water stands in waves over its bed and rapids churn (waterFragment's, at the same places): less at
        // its banks, and none at its ends or where it becomes the water it runs into.
        float2 flow = level * p.speed * (0.3 + 0.7 * (1.0 - across * across));
        float raised = saturate(ends / 2.0) * (1.0 - p.mouth) * min(body.size.y, 1.0);
        float2 bed = (p.position + right * across * half).xz;
        sunk = -streamSwell(bed + levelShift(frame, bed, 4096.0), flow, p.foam, frame->time) * raised;
    }
    float3 world = p.position + right * across * half - float3(0.0, sunk, 0.0);
    // At its mouth it eases to the height of the water it runs into, rising and falling with the sea's waves there.
    bool intoSea = p.mouth > 0.0 && frame->ocean.enabled != 0 && abs(p.meets - frame->ocean.level) < 1e-3;
    if (p.mouth > 0.0)
    {
        float waves = intoSea ? oceanMoved(frame, world.xz, 0.5, false, 1.0, seaDepth(frame, world.xz)).y : 0.0;
        world.y = lerp(world.y, p.meets + waves, p.mouth);
    }
    float2 flow = level * p.speed * (0.3 + 0.7 * (1.0 - across * across));
    WaterOut o;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.rest = world.xz;
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    // What a flow of lava shows here was upstream last frame, carried with its plates.
    float3 carried = lava ? p.tangent * p.speed * frame->deltaTime : 0.0;
    o.previousClip = transform(frame->prevViewProj, float4(world - carried, 1.0));
    o.body = push.list;
    o.stream = float4(flow, p.foam, ends);
    o.up = up;
    o.lava = float2(p.age, across);
    o.reach = float2(half, p.speed);
    o.mouth = intoSea ? p.mouth : -p.mouth;
    return o;
}

// An image `texels` across (a cascade's, unless told) at `uv` through a
// cubic B-spline over its 4×4 nearest texels, made of four bilinear reads:
// smooth in value and slope, so a texel's edges do not show however near
// it is.
float4 smoothSample(Texture2D image, float2 uv, float texels = float(OCEAN_N))
{
    float2 texel = uv * texels - 0.5;
    float2 f = frac(texel);
    float2 i = floor(texel);
    float2 f2 = f * f;
    float2 f3 = f2 * f;
    float2 w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    float2 w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    float2 w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    float2 w3 = f3 / 6.0;
    float2 s0 = w0 + w1;
    float2 s1 = w2 + w3;
    // Each pair of texels as one bilinear read between them, at their centres' weighted middle.
    float2 p0 = (i - 1.0 + w1 / s0 + 0.5) / texels;
    float2 p1 = (i + 1.0 + w3 / s1 + 0.5) / texels;
    SamplerState linear = samplers[SAMPLER_LINEAR_REPEAT];
    return s0.y * (s0.x * image.SampleLevel(linear, float2(p0.x, p0.y), 0.0) + s1.x * image.SampleLevel(linear, float2(p1.x, p0.y), 0.0))
         + s1.y * (s0.x * image.SampleLevel(linear, float2(p0.x, p1.y), 0.0) + s1.x * image.SampleLevel(linear, float2(p1.x, p1.y), 0.0));
}

// The waves at `rest`, with as much of the sea's long swell as `swell`
// says, added in by `weight`: their slopes, the slopes too small to see
// there as variance, how much they fold and how far they move the water.
// Only those of cascade `from` on, the finer ones.
void addWaves(Frame* frame, float2 rest, float swell, float weight, inout float2 slope, inout float variance, inout float folded, inout float3 moved, float depth = 1e4, uint from = 0)
{
    float gusts = seaGusts(frame, rest);
    float reach = wavesReach(frame, rest, depth);
    for (uint c = from; c < oceanCascades(frame); c++)
    {
        float2 uv = cascadeUv(frame, c, rest);
        // How many of the cascade's texels a pixel spans: under one, they are seen magnified.
        float2 texels = uv * float(OCEAN_N);
        float footprint = max(length(ddx(texels)), length(ddy(texels)));
        Texture2D slopes = textures[NonUniformResourceIndex(frame->ocean.slopes[c])];
        Texture2D moves = textures[NonUniformResourceIndex(frame->ocean.displacement[c])];
        float4 s = 0.0;
        float4 d = 0.0;
        // Magnified, a bilinear texel's kinks at its edges show in sharp reflections as a grid of squares, so a
        // smooth cubic takes over, blended in so no line shows where it starts.
        float smooth = 1.0 - saturate((footprint - 0.5) * 2.0);
        if (smooth > 0.0)
        {
            s = smoothSample(slopes, uv) * smooth;
            d = smoothSample(moves, uv) * smooth;
        }
        if (smooth < 1.0)
        {
            s += slopes.Sample(samplers[SAMPLER_LINEAR_REPEAT], uv) * (1.0 - smooth);
            d += moves.Sample(samplers[SAMPLER_LINEAR_REPEAT], uv) * (1.0 - smooth);
        }
        float share = cascadeShare(c, swell) * weight * shallowWeight(frame, c, depth, reach) * (c >= GUSTED_CASCADES ? gusts : 1.0);
        slope += s.xy * share;
        // The slopes the mips averaged away, too small to see here, as roughness. Magnified, filtering
        // the squares apart from the slopes would make roughness of nothing, so it starts only as texels shrink
        // under a pixel.
        float2 squares = lerp(s.xy * s.xy, s.zw, saturate(0.25 * log2(max(footprint, 1.0))));
        variance += (max(squares.x - s.x * s.x, 0.0) + max(squares.y - s.y * s.y, 0.0)) * share * share;
        folded += c < OCEAN_BREAKING_CASCADES ? (d.w - 1.0) * share : 0.0;
        moved += d.xyz * share * float3(sidewaysWeight(depth), 1.0, sidewaysWeight(depth));
    }
}

// How far a view from `world` away from the camera (along -`v`) goes
// through Pool `pool`'s water before it leaves its box: out of its sides or
// its bottom.
float poolExit(WaterBody pool, float3 world, float3 v)
{
    float3 origin = transform(pool.toLocal, float4(world, 1.0)).xyz;
    float3 way = transform(pool.toLocal, float4(-v, 0.0)).xyz;
    float3 low = float3(-pool.size.x * 0.5, -pool.size.y, -pool.size.z * 0.5);
    float3 high = float3(pool.size.x * 0.5, 1e4, pool.size.z * 0.5);
    float3 inverse = 1.0 / (abs(way) > 1e-6 ? way : 1e-6);
    float3 far = max((low - origin) * inverse, (high - origin) * inverse);
    return max(min(far.x, min(far.y, far.z)), 0.0);
}

// Whether water drawn at `world` is kept out: inside a Dry Area, whatever
// its shape; for the sea, over a Pool lower than it, which is dry to the
// sea; and for a bilge, outside its Dry Area.
bool keptDry(Frame* frame, float3 world, uint body)
{
    if (body < frame->ocean.pools && buffers()->waterBodies[body].shape != 0)
    {
        return !inBilge(frame, buffers()->waterBodies[body], world);
    }
    if (inDryMesh(frame, world))
    {
        return true;
    }
    uint pools = frame->ocean.pools;
    uint dries = pools + frame->ocean.streams;
    for (uint i = dries; i < dries + frame->ocean.dries; i++)
    {
        if (dryDistance(buffers()->waterBodies[i], world) < 0.0)
        {
            return true;
        }
    }
    if (body != SEA)
    {
        return false;
    }
    for (uint i = 0; i < pools; i++)
    {
        WaterBody pool = buffers()->waterBodies[i];
        float3 local = transform(pool.toLocal, float4(world, 1.0)).xyz;
        bool lower = pool.kind == WATER_POOL && pool.shape == 0 && pool.toWorld.c3.y < frame->ocean.level;
        if (lower && all(abs(local.xz) <= pool.size.xz * 0.5) && local.y > -0.5)
        {
            return true;
        }
    }
    return false;
}

// How high the water whose resting surface waterSurface found at `surface`
// stands over `world` with its waves: the sea's, or a Pool's share of them,
// as its surface is drawn (seaDrawnHeight, poolDrawnHeight), so a
// waterline rises and falls as each wave does and meets the water as drawn.
// A world of blocks' water stands where it rests, its faces drawn flat; its
// sea as far under them as its swell and whirlpools have sunk it there.
float wavySurface(Frame* frame, float3 world, float surface)
{
    bool sea = frame->ocean.enabled != 0 && surface == frame->ocean.level;
    for (uint i = 0; i < frame->ocean.pools && !sea; i++)
    {
        WaterBody body = buffers()->waterBodies[i];
        if (body.liquid == LIQUID_WATER && body.shape == 0 && body.toWorld.c3.y == surface && overPool(body, world))
        {
            if (body.kind != WATER_BLOCKS)
            {
                return poolDrawnHeight(frame, body, world, 3);
            }
            bool rough = body.lava.w > 0.5 && blockSeaMoves(frame);
            return surface - (rough ? blockSeaSunk(frame, world.xz, body.lava.xy, body.lava.z) : 0.0);
        }
    }
    return sea ? seaDrawnHeight(frame, world, 3) : surface;
}

// Whether the camera is under the water's surface over it, waves and all:
// the sea's or a Pool's.
bool cameraUnderwater(Frame* frame)
{
    float3 camera = frame->cameraPosition;
    float surface;
    float3 absorb;
    if (!waterSurface(frame, camera, surface, absorb, true))
    {
        return false;
    }
    return camera.y < wavySurface(frame, camera, surface);
}

// As cameraUnderwater, as the Waterline pass found it this frame
// (lensWetnessMain), so a pass over every pixel need not find it again.
bool cameraUnder(Frame* frame)
{
    if (frame->ocean.waterline == NO_TEXTURE)
    {
        return cameraUnderwater(frame);
    }
    return textures[NonUniformResourceIndex(frame->ocean.waterline)].Load(int3(0, 1, 0)).r > 0.5;
}

// The water light passes through, a metre of it: how much of each colour
// its specks scatter, and how much it takes altogether, absorbed or
// scattered; and how fast the sun's and the sky's light fade going down
// through it, little more than it absorbs, as most of what it scatters goes
// on down.
struct WaterMedium
{
    float3 scattering;
    float3 extinction;
    float3 fade;
};

// A water's medium from how fast it absorbs each colour and its Deep
// colour, linear: the share of what it stops that it scatters rather than
// absorbs, so deep down, looking far off, it shows that colour lit by the
// light that reaches there.
WaterMedium waterMedium(float3 absorb, float3 deep)
{
    float3 albedo = clamp(deep * DEEP_ALBEDO, 0.0, 0.9);
    WaterMedium m;
    m.scattering = absorb * albedo / (1.0 - albedo) + UNDERWATER_SCATTERING;
    m.extinction = absorb + m.scattering;
    m.fade = absorb + m.scattering * 0.3;
    return m;
}

// How much light, summed along a view through water from `from` to `to`
// metres along it, comes down from the surface to each point and then back
// along the view to its start, through water that takes `extinction` of it
// a metre along the view and `fade` a metre down: the view starts `depth`
// deep and rises `rise` a metre along it. The sum of e^-(extinction t) e^-(fade
// (depth - rise t)), in closed form; the view must stay under the surface
// as far as `to`.
float3 alongView(float3 extinction, float3 fade, float depth, float rise, float from, float to)
{
    float3 a = extinction - fade * rise;
    float3 start = exp(-fade * depth - a * from);
    float3 end = exp(-fade * depth - a * to);
    return select(abs(a) > 1e-4, (start - end) / a, start * (to - from));
}

// How much of the sun's light the water's specks scatter `cosine` from the
// way it is going (Henyey–Greenstein), a steradian.
float waterPhase(float cosine)
{
    float g = WATER_FORWARD;
    return (1.0 - g * g) / (4.0 * PI * pow(max(1.0 + g * g - 2.0 * g * cosine, 1e-4), 1.5));
}

// The sunlight's way down through the water, bent at the surface.
float3 sunUnderwater(Frame* frame)
{
    return refract(frame->sunDirection, float3(0.0, 1.0, 0.0), 1.0 / 1.33);
}

// The water's own light along a view through it that starts `depth` deep
// and goes `view`, from `from` to `to` metres along it: what its specks
// scatter towards the eye of the sky's light from above, `sky`, more
// looking up into it, as water scatters forwards; and of the sun's,
// `sunLight` through `sunLit` of its shadow, glowing towards it, counted
// from `sunFrom` on (lightShafts draws it nearer). Darker the deeper the
// view goes, as less light reaches down there.
float3 waterGlow(Frame* frame, WaterMedium m, float depth, float3 view, float from, float to, float sunFrom, float sunLit, float3 sky, float3 sunLight)
{
    float3 sunDown = sunUnderwater(frame);
    float slant = max(-sunDown.y, 0.2);
    float upward = 0.5 + 0.5 * view.y;
    float skyward = 0.25 + 1.5 * upward * sqrt(upward);
    float3 glow = sky * skyward * alongView(m.extinction, m.fade, depth, view.y, from, to);
    float start = max(from, sunFrom);
    if (start < to && sunLit > 0.0)
    {
        float3 reaching = alongView(m.extinction, m.fade / slant, depth, view.y, start, to);
        glow += sunLight * sunLit * waterPhase(dot(sunDown, -view)) * reaching;
    }
    return m.scattering * glow;
}

// The surface seen from under the water: inside Snell's window, what lies
// above bent through it, the sky and what stands over the water where the
// picture shows it, and the sun spread by the waves; outside it, past the
// critical angle of 48.6°, the water below mirrored, as total internal
// reflection does: what is under the water where the picture shows it,
// dimmed by the water between, and the water's own light along the way.
// The under-water pass fogs it by how far it is.
FragmentOut fromBelow(Frame* frame, WaterOut input, float3 n, float3 v, float3 deep, float3 absorb, float roughness, float slopes)
{
    float3 down = -n;
    float cosine = saturate(dot(down, v));
    float sine = 1.33 * sqrt(1.0 - cosine * cosine);
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    Surface s;
    s.normal = float3(0.0, 1.0, 0.0);
    s.view = v;
    s.roughness = 1.0;
    s.diffuse = 0.0;
    s.f0 = 0.02;
    float3 ambient = ambientLight(frame, input.world, s, sunLight, atmosphere);
    WaterMedium medium = waterMedium(absorb, deep);
    // Mirrored: down into the water again, never along the surface.
    float3 mirrored = reflect(-v, down);
    mirrored = normalize(float3(mirrored.x, min(mirrored.y, -0.02), mirrored.z));
    float far;
    float4 under = waterScreenReflection(frame, input.world, mirrored, roughness, input.position.xy, far);
    float3 open = waterGlow(frame, medium, 0.0, mirrored, 0.0, 1e4, 0.0, 1.0, ambient, sunLight);
    float3 met = waterGlow(frame, medium, 0.0, mirrored, 0.0, far, 0.0, 1.0, ambient, sunLight) + under.rgb * exp(-medium.extinction * far);
    float3 water = lerp(open, met, under.a);
    float3 color = water;
    if (sine < 1.0)
    {
        float3 bent = refract(-v, down, 1.33);
        float3 sky = surroundingsReflection(frame, input.world, n, bent, 0.05, ambient, atmosphere);
        float above;
        float4 standing = waterScreenReflection(frame, input.world, bent, roughness, input.position.xy, above);
        sky = lerp(sky, standing.rgb, standing.a);
        // The sun through the window, its disc spread into a glare as wide as the waves are rough: all its light,
        // over as much of the sky as the glare covers.
        float spread = max(slopes * slopes, 0.0005);
        float toward = saturate(dot(bent, -frame->sunDirection));
        sky += sunLight * exp(-(1.0 - toward) / spread) / (2.0 * PI * spread);
        // Reflecting more towards the window's edge, wholly past it.
        float edge = pow(saturate(sine), 6.0);
        float fresnel = lerp(0.02 + 0.98 * pow(1.0 - cosine, 5.0), 1.0, edge);
        color = lerp(sky, water, fresnel);
    }
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// ---------------------------------------------------------------- Caustics

// How far sideways the sunlight goes for each metre it goes down, bent at
// `rest` on the surface by the slope of the waves there, read no finer than
// `spacing` metres.
float2 causticSlant(Frame* frame, float2 rest, float spacing)
{
    float2 slope = 0.0;
    for (uint c = 2; c < oceanCascades(frame); c++)
    {
        float level = max(log2(spacing / (frame->ocean.sizes[c] / float(OCEAN_N))), 0.0);
        Texture2D slopes = textures[NonUniformResourceIndex(frame->ocean.slopes[c])];
        slope += slopes.SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], cascadeUv(frame, c, rest), level).xy;
    }
    float3 n = normalize(float3(-slope.x, 1.0, -slope.y));
    float3 bent = refract(frame->sunDirection, n, 1.0 / 1.33);
    return bent.xz / max(-bent.y, 0.2);
}

// How far `p` is, in metres, from the nearest edge between the cells of a
// scatter of points about `size` metres apart, each wandering round its
// place as `time` goes on: the second-nearest point's distance less the
// nearest's.
float driftingEdge(float2 p, float size, float time)
{
    float2 q = p / size;
    float2 cell = floor(q);
    float first = 1e9;
    float second = 1e9;
    for (int y = -1; y <= 1; y++)
    {
        for (int x = -1; x <= 1; x++)
        {
            float2 c = cell + float2(x, y);
            float2 r = cellPoint(c);
            float2 at = c + 0.5 + 0.4 * sin(time * (0.6 + 0.5 * r) + r * 6.2831853);
            float d = length(q - at);
            second = d < first ? first : min(second, d);
            first = min(first, d);
        }
    }
    return (second - first) * size;
}

// The caustics round the camera (push.output), at each texel where the
// sunlight's way down through flat water crosses the surface: how bright
// the sunlight is CAUSTIC_NEAR (x) and CAUSTIC_FAR (y) metres down, against
// flat water, 1 on average. The waves gather it into a web of bright lines
// round darker cells, two sizes laid over each other, the cells drifting
// and the web swaying as the waves over it bend the light; sharp a metre or
// two down, wider and fainter deeper.
//
// And in z, the broad bundles of light the longer waves gather, which keep
// their shape far down and show as shafts in the water: the light reaching
// a point SHAFT_FOCUS metres down came through the surface a little aside,
// found by going back up its bent way; the light through a little square of
// the surface there falls on a patch smaller or larger than the square, so
// it is that much brighter or dimmer.
[shader("compute")]
[numthreads(8, 8, 1)]
void causticsMain(uint3 id : SV_DispatchThreadID)
{
    // Each depth's line width in metres, how much of the light gathers into the lines, and the lines' average,
    // so the web is as bright as flat water's light on average.
    static const float2 WIDTH = float2(0.025, 0.06);
    static const float2 GATHERED = float2(0.9, 0.6);
    static const float2 AVERAGE = float2(0.283, 0.5);
    Frame* frame = push.frame;
    float texel = CAUSTIC_SPAN / float(CAUSTIC_TEXELS);
    float2 crossed = frame->ocean.causticOrigin + (float2(id.xy) + 0.5) * texel;
    float3 down = sunUnderwater(frame);
    float2 flat = down.xz / max(-down.y, 0.2);
    float2 swayed = crossed + (causticSlant(frame, crossed, 0.15) - flat) * 1.5;
    float time = frame->ocean.time;
    // Read from the level's middle, so the web stays where it is as the world's middle moves.
    float2 webbed = levelXZ(frame, swayed, 1024.0);
    float large = driftingEdge(webbed, 0.5, time * 0.8);
    float small = driftingEdge(webbed + 7.3, 0.27, time * 1.1);
    float2 bright;
    for (uint i = 0; i < 2; i++)
    {
        float lines = max(exp(-large / WIDTH[i]), exp(-small / WIDTH[i]));
        bright[i] = (1.0 - GATHERED[i]) + GATHERED[i] * lines / AVERAGE[i];
    }
    // The shafts: the waves read no finer than a few centimetres, the finest ripples' light spread out by then.
    static const float SHAFT_FOCUS = 2.5;
    static const float BROAD = 0.06;
    float2 ground = crossed + flat * SHAFT_FOCUS;
    float2 from = crossed;
    for (uint k = 0; k < 2; k++)
    {
        from = ground - causticSlant(frame, from, BROAD) * SHAFT_FOCUS;
    }
    float h = BROAD * 0.5;
    float2 across = (causticSlant(frame, from + float2(h, 0.0), BROAD) - causticSlant(frame, from - float2(h, 0.0), BROAD)) * SHAFT_FOCUS / (2.0 * h);
    float2 along = (causticSlant(frame, from + float2(0.0, h), BROAD) - causticSlant(frame, from - float2(0.0, h), BROAD)) * SHAFT_FOCUS / (2.0 * h);
    float area = abs((1.0 + across.x) * (1.0 + along.y) - across.y * along.x);
    float rays = clamp(1.0 / max(area, 0.08), 0.1, 8.0);
    storageImagesRgba16f[push.output][id.xy] = float4(bright, rays, 1.0);
}

// How much of a lamp's light the water scatters towards the eye, for each
// metre of view past it (lampsInWater).
static const float LAMP_SCATTER = 0.004;

// One lamp's part of lampsInWater, over the view from `a` to `b` metres along
// it: 1/r² added up along the view, as it passes the lamp `h` away at its
// nearest; within the lamp's range and its cone where the view passes
// nearest.
float3 lampInWater(Light lamp, float3 from, float3 way, float a, float b, float3 absorb)
{
    float3 toLamp = lamp.position - from;
    float closest = dot(toLamp, way);
    float h = max(length(toLamp - way * closest), 0.1);
    float seen = (atan((b - closest) / h) - atan((a - closest) / h)) / h;
    float along = clamp(closest, a, b);
    float3 out = from + way * along - lamp.position;
    float distanceSquared = max(dot(out, out), 1e-4);
    float reach = rangeWindow(distanceSquared, lamp.range);
    if (lamp.kind == LIGHT_SPOT)
    {
        reach *= smoothstep(lamp.cosOuter, lamp.cosInner, dot(out * rsqrt(distanceSquared), lamp.direction));
    }
    return lamp.color * seen * reach * exp(-absorb * (sqrt(distanceSquared) + along));
}

// The light lamps send towards the eye along a view through water, from
// `from` along `way` for `span` metres, in the water's `scatter` colour: each
// lamp's light scattered all along the view, its falloff with distance
// added up exactly for a point of light in clear water, then dimmed by the
// water it crosses, out from the lamp to the view and along it to `from`.
// Lamps are found in the clusters along the view, a part of it for each.
float3 lampsInWater(Frame* frame, float3 from, float3 way, float span, float2 pixel, float3 absorb, float3 scatter)
{
    static const uint PARTS = 6;
    float3 total = 0.0;
    for (uint part = 0; part < PARTS; part++)
    {
        float a = span * float(part) / float(PARTS);
        float b = span * float(part + 1) / float(PARTS);
        float viewDepth = dot(from + way * (a + b) * 0.5 - frame->cameraPosition, frame->cameraForward);
        uint base = clusterAt(frame, pixel, max(viewDepth, frame->near)) * (frame->clusterMaxLights + 1);
        for (uint i = 0; i < buffers()->clusters[base]; i++)
        {
            total += lampInWater(buffers()->lights[buffers()->clusters[base + 1 + i]], from, way, a, b, absorb);
        }
    }
    return total * scatter * LAMP_SCATTER;
}

// What the water mirrors of the picture drawn before it, found by walking
// the reflected ray `r` from `world` across the screen until it passes behind
// what is there (the depth behind the water, push.textures.y): its colour,
// blurred as the water roughens, from the copy the water is drawn over
// (push.texture), and in alpha how sure the walk is of it, fading out
// towards the screen's edges and the walk's end and where it found nothing,
// where the probes' and the sky's light shows instead; in `distance`, how
// far along the ray it found it, in metres. Without it, water under a roof
// mirrored the light from all round, a pale sheet, rather than the pillars
// and curtains over it.
float4 waterScreenReflection(Frame* frame, float3 world, float3 r, float roughness, float2 pixel, out float distance)
{
    static const uint STEPS = 32;
    distance = 0.0;
    float3 forward = frame->cameraForward;
    float start = dot(world - frame->cameraPosition, forward);
    float toward = dot(r, forward);
    // Not past the camera: a ray coming back towards it ends just in front of it.
    float reach = toward < 0.0 ? min(40.0, (start - frame->near * 4.0) / -toward) : 40.0;
    if (reach <= 0.1)
    {
        return 0.0;
    }
    float4 from = transform(frame->viewProj, float4(world + r * 0.05, 1.0));
    float4 to = transform(frame->viewProj, float4(world + r * reach, 1.0));
    Texture2D depths = textures[NonUniformResourceIndex(push.textures.y)];
    float2 size = float2(frame->viewport);
    float jitter = frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715)) + float(frame->frameIndex % 64) * 0.61803));
    float before = 0.0;
    bool inFront = true;
    for (uint i = 0; i < STEPS; i++)
    {
        float t = (float(i) + jitter) / float(STEPS);
        float4 clip = lerp(from, to, t * t);
        float2 uv = clip.xy / clip.w * 0.5 + 0.5;
        if (clip.w <= 0.0 || any(uv <= 0.0) || any(uv >= 1.0))
        {
            return 0.0;
        }
        float behind = depths.Load(int3(int2(uv * size), 0)).r;
        bool past = clipViewDepth(frame, clip) > viewDepthOr(frame, behind, 1e4);
        if (past && inFront)
        {
            // Where between the last step and this one the ray went behind the picture.
            float low = before;
            float high = t;
            for (uint k = 0; k < 5; k++)
            {
                float mid = (low + high) * 0.5;
                float4 c = lerp(from, to, mid * mid);
                float b = depths.Load(int3(int2(saturate(c.xy / c.w * 0.5 + 0.5) * size), 0)).r;
                bool further = clipViewDepth(frame, c) > viewDepthOr(frame, b, 1e4);
                low = further ? low : mid;
                high = further ? mid : high;
            }
            float4 c = lerp(from, to, high * high);
            uv = saturate(c.xy / c.w * 0.5 + 0.5);
            float b = depths.Load(int3(int2(uv * size), 0)).r;
            // Met there, rather than gone behind something much nearer, out of sight.
            float ahead = clipViewDepth(frame, c);
            if (ahead - viewDepthOr(frame, b, 1e4) < max(0.3, ahead * 0.04))
            {
                float2 edge = min(uv, 1.0 - uv);
                float sure = saturate(min(edge.x, edge.y) / 0.08) * (1.0 - high * high);
                distance = 0.05 + (reach - 0.05) * high * high;
                return float4(glassBehind(push.texture, uv, sqrt(roughness) * 3.0), sure);
            }
        }
        inFront = !past;
        before = t;
    }
    return 0.0;
}

// Where on the screen to look for what lies under the water at `seenAt`, bent by `shift` as light is going into
// it: all of the bend well inside the screen, less and less of it nearer the edge it bends towards, and none at the
// edge itself. Each axis keeps its bend while it has twice the room, and gives it up smoothly over that, so
// neighbouring pixels still look at neighbouring places: pushed just inside the edge instead, a whole strip of them
// looked at its last row, and showed the water stretched towards the edge.
float2 bentOnScreen(float2 seenAt, float2 shift)
{
    float2 room = select(shift > 0.0, 1.0 - seenAt, seenAt);
    float2 kept = smoothstep(0.0, 2.0 * abs(shift) + 1e-5, room);
    return seenAt + shift * kept;
}

// The sea's surface: what lies under it, seen through it, bent by its
// waves and lost a colour at a time with depth (push.texture the picture
// behind it with mips, push.textures.y the depth behind it); the water's
// own colour, deep blue lit by the sky, and teal where light comes through
// the thin top of a wave; the
// sky and the sun reflected, sharp as water's 2%, the sun's glints as rough
// as the waves too small to see make it; and foam where the crests fold.
[shader("fragment")]
FragmentOut waterFragment(WaterOut input)
{
    Frame* frame = push.frame;
    if (keptDry(frame, input.world, input.body))
    {
        discard;
    }
    bool sea = input.body == SEA;
    // The sea stops at the shore: none where the ground stands above it, but on under an overhang. The ground is
    // known only a texel or two of the sea floor at a time, so beside a wall, a post or a rock it seems to rise before
    // the wall does; there, where the ground rises steeply, what the picture shows just behind the water, the wall,
    // is where the water meets it. A beach rises gently, and the sea stops at it.
    float ground = sea ? groundUnder(frame, input.world.xz, input.world.y) : -1e9;
    if (ground > input.world.y)
    {
        float behind = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(input.position.xy), 0)).r;
        float gap = behind > 0.0 ? viewDepthOf(frame, behind) - viewDepthOf(frame, input.position.z) : 1e4;
        float2 xz = input.world.xz;
        float steep = max(max(floorHeight(frame, xz + float2(0.25, 0.0)), floorHeight(frame, xz - float2(0.25, 0.0))),
                          max(floorHeight(frame, xz + float2(0.0, 0.25)), floorHeight(frame, xz - float2(0.0, 0.25))))
            - min(min(floorHeight(frame, xz + float2(0.25, 0.0)), floorHeight(frame, xz - float2(0.25, 0.0))),
                  min(floorHeight(frame, xz + float2(0.0, 0.25)), floorHeight(frame, xz - float2(0.0, 0.25))));
        if (!oceanHas(frame, OCEAN_WET_EDGES) || gap > 0.3 || steep < 1.0)
        {
            discard;
        }
        // Deep, as far as the shore's foam is concerned: the wall's own line of foam is the Wet Edges'.
        ground = input.world.y - 10.0;
    }
    WaterBody pool = buffers()->waterBodies[sea ? 0 : input.body];
    bool stream = !sea && pool.kind == WATER_STREAM;
    if (!sea && pool.liquid == LIQUID_LAVA)
    {
        return lavaFragment(frame, input, pool, stream);
    }
    // A Pool has the sea's waves as much as it says, and its own colours.
    float waves = sea ? 1.0 : pool.waves;
    float3 deep = sea ? frame->ocean.deep : pool.deep;
    float3 scatter = sea ? frame->ocean.scatter : pool.scatter;
    float3 absorb = sea ? frame->ocean.absorb : pool.absorb;
    float2 rest = input.rest;
    float2 slope = 0.0;
    float variance = 0.0;
    float folded = 1.0;
    float3 moved = 0.0;
    // A Stream's ripples drift down it in two phases: two sets, each carried along for a period
    // and then started again, half a period apart, each faded out as it starts again.
    float2 flow = input.stream.xy;
    float phase = frac(frame->ocean.time / FLOW_PERIOD);
    float2 restA = rest - flow * phase * FLOW_PERIOD;
    float2 restB = rest - flow * frac(phase + 0.5) * FLOW_PERIOD;
    float blend = abs(1.0 - 2.0 * phase);
    // How fast a Stream runs here, which way, and how much of the way to white water its rapids have it.
    float speed = length(flow);
    float2 downstream = flow / max(speed, 1e-4);
    float2 beside = float2(-downstream.y, downstream.x);
    float quick = streamQuick(speed);
    float rapid = input.stream.z;
    float swell = 0.0;
    float wake = 0.0;
    float arms = 0.0;
    float bow = 0.0;
    // How far up a standing wave or a churn, from its trough to its top.
    float thrown = 0.5;
    if (stream)
    {
        // Its own ripples, only the sea's finest, carried along, giving way at its mouth to the waves of the water
        // it runs into. The faster it runs the less they lean along the current, so what they catch of the light
        // is drawn out along it. (Where they are read is not drawn out: that would bend them into rings wherever
        // the water changes speed.)
        float own = 1.0 - abs(input.mouth);
        addWaves(frame, restA, 0.0, (1.0 - blend) * own, slope, variance, folded, moved, 1e4, 3);
        addWaves(frame, restB, 0.0, blend * own, slope, variance, folded, moved, 1e4, 3);
        slope = downstream * (dot(slope, downstream) / (1.0 + 1.5 * quick)) + beside * dot(slope, beside);
        // What stands in it upstream leaves disturbed water behind it.
        float3 way = float3(downstream.x, 0.0, downstream.y);
        way = normalize(way - input.up * dot(way, input.up));
        float moving = saturate((speed - 0.8) / 1.5);
        // Nothing disturbs calm water enough to look for.
        StreamWake met;
        met.trail = 0.0;
        met.arms = 0.0;
        met.bow = 0.0;
        if (moving > 0.0)
        {
            // In rapids a wake's arms are lost in the churn.
            met = streamWake(frame, input.world, way, normalize(cross(way, input.up)), speed, input.position.xy, rapid < 0.7);
        }
        wake = met.trail * moving;
        arms = max(met.arms.x, met.arms.y) * (1.0 - met.trail) * moving;
        bow = met.bow * moving;
        // Calm water lies near flat, a glass for what stands over it; the faster it runs the rougher, rapids rougher
        // still, and so the water below a rock, out to the arms of its wake.
        float rough = lerp(0.1, 1.5, quick) + 0.6 * rapid + 0.6 * wake + 0.5 * arms;
        slope *= rough;
        variance *= rough * rough;
        // Fast water is drawn out into streaks along the current, carried down it.
        float2 placed = levelXZ(frame, rest, 4096.0);
        float2 streaked = float2((dot(placed, downstream) - speed * frame->time) * 0.11, dot(placed, beside) * 2.3);
        slope += beside * (streamNoise(streaked + float2(0.0, 0.2)) - streamNoise(streaked)) * 0.35 * quick * own;
        // The water piles up against what stands in it, and each arm of its wake is a low ridge leaning away
        // from the trough between them.
        slope -= downstream * bow * 0.3;
        slope += beside * (met.arms.x - met.arms.y) * (1.0 - met.trail) * moving * 0.18;
        // The standing waves and the churn its strip is raised by (streamVertex), and their slopes.
        float raised = saturate(input.stream.w / 2.0) * own * min(pool.size.y, 1.0);
        static const float STEP = 0.1;
        float2 swelling = rest + levelShift(frame, rest, 4096.0);
        float standing = streamSwell(swelling, flow, rapid, frame->time);
        swell = standing * raised;
        float2 lean = float2(streamSwell(swelling + float2(STEP, 0.0), flow, rapid, frame->time), streamSwell(swelling + float2(0.0, STEP), flow, rapid, frame->time)) - standing;
        slope += lean * raised / STEP;
        if (input.mouth > 0.0)
        {
            addWaves(frame, rest, 1.0, input.mouth, slope, variance, folded, moved);
        }
    }
    else
    {
        addWaves(frame, rest, waves, 1.0, slope, variance, folded, moved, sea ? seaDepth(frame, input.world.xz) : 1e4);
    }
    // What has moved across the water lately: its trails' ripples, and their foam below (water_trails.slang).
    Trail stirred = trailAt(frame, input.world.xz, trailFootprint(input.world.xz), 0.0);
    slope += stirred.slope;
    variance += stirred.variance;
    float3 n = normalize(float3(-slope.x, 0.0, -slope.y) + input.up);
    float3 v = towardsEye(frame, input.world);
    // From under the water the surface shows its underside; from the air, a wave above the camera its front. Which
    // it is goes by where this pixel's view starts, so with the camera half in, each half sees its own side.
    float3 near;
    float level;
    float3 absorbed;
    if (waterlineAt(frame, input.position.xy, near, level, absorbed) < 0.0)
    {
        float slopes = sqrt(0.02 * 0.02 + 2.0 * variance);
        return fromBelow(frame, input, n, v, deep, absorb, clamp(sqrt(slopes), 0.03, 1.0), slopes);
    }
    float3 l = -frame->sunDirection;
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float shadow = (sunShadow(frame, input.world, float3(0.0, 1.0, 0.0)) * voxelSunLit(input.world));
    // Rougher where the surface's normal turns fast across a pixel, so glints there spread rather than sparkle a
    // pixel at a time.
    float3 nx = ddx(n);
    float3 ny = ddy(n);
    float turning = min(2.0 * 0.159 * (dot(nx, nx) + dot(ny, ny)), 0.18);
    float alpha = sqrt(0.02 * 0.02 + 2.0 * variance + turning);

    Surface s;
    s.normal = n;
    s.view = v;
    s.roughness = clamp(sqrt(alpha), 0.03, 1.0);
    s.diffuse = 0.0;
    s.f0 = 0.02;
    // Fresnel over the roughness's spread of slopes, so a rough sea's horizon is not over-bright.
    float nv = saturate(dot(n, v));
    float fresnel = 0.02 + 0.98 * pow(1.0 - nv, 5.0 * exp(-2.69 * alpha)) / (1.0 + 22.7 * pow(alpha, 1.5));
    float3 ambient = ambientLight(frame, input.world, s, sunLight, atmosphere);
    float3 reflected = surroundingsReflection(frame, input.world, n, reflect(-v, n), s.roughness, ambient, atmosphere);
    float mirroredAt;
    float4 mirrored = waterScreenReflection(frame, input.world, reflect(-v, n), s.roughness, input.position.xy, mirroredAt);
    reflected = lerp(reflected, mirrored.rgb, mirrored.a);
    // The sun, a little rougher than the water so its disc shows as a streak of glints rather than a point.
    Surface sunSurface = s;
    sunSurface.roughness = max(s.roughness, 0.08);
    float3 glints = shade(sunSurface, l, sunLight) * shadow;
    // Lamps over the water: their glints on it, and their light, which the water gives back in its own colour as it
    // does the sun's, and which lights its foam. Those under it light the water round them instead (lampsInWater).
    float3 lamps = 0.0;
    uint lampBase = clusterAt(frame, input.position.xy, dot(input.world - frame->cameraPosition, frame->cameraForward)) * (frame->clusterMaxLights + 1);
    for (uint i = 0; i < buffers()->clusters[lampBase]; i++)
    {
        Light lamp = buffers()->lights[buffers()->clusters[lampBase + 1 + i]];
        if (lamp.position.y < input.world.y)
        {
            continue;
        }
        glints += shadeLocalLight(sunSurface, lamp, input.world);
        LightInput reaching = localLightInput(lamp, input.world, n);
        lamps += reaching.color * saturate((dot(reaching.direction, n) + 0.5) / 1.5);
    }

    // The scatter colour where the sun shines through the thin top of a wave towards the eye.
    float height = max(frame->ocean.waveHeight * max(waves, 0.2), 0.05);
    // Where the waves pinch the water most sideways, the crests are thinnest and
    // let most light through; a little on every high wave too. A Stream's ripples have no crests to glow.
    float pinched = saturate(length(moved.xz) / (height * 0.35));
    float crest = stream ? 0.0 : max(pinched * pinched, saturate(moved.y / (height * 0.5)) * 0.5);
    float towards = pow(saturate(dot(l, -v)), 4.0) * pow(saturate(0.5 - 0.5 * dot(l, n)), 3.0);
    // Crests glow through: strongly towards the sun, and a little from every side on a wave's top.
    float3 throughWave = (3.0 * crest * towards + 0.12 * crest * pow(saturate(dot(v, n)), 2.0) + 0.04 * saturate(dot(l, n))) * scatter * sunLight * shadow;
    float3 body = throughWave + scatter * lamps * 0.05;

    // What lies under it: how far through the water, bent by the waves, and dimmed a colour at a time.
    float2 pixel = input.position.xy;
    float behindDepth = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(pixel), 0)).r;
    float surfaceDepth = viewDepthOf(frame, input.position.z);
    float sceneDepth = viewDepthOr(frame, behindDepth, 1e4);
    float along = max(dot(-v, frame->cameraForward), 0.05);
    float thickness = max(sceneDepth - surfaceDepth, 0.0) / along;
    // A Pool's water ends at its sides and bottom, whatever lies past them; a Stream's at its bed.
    thickness = sea || stream ? thickness : min(thickness, poolExit(pool, input.world, v));
    WaterMedium medium = waterMedium(absorb, deep);
    float3 through = exp(-medium.extinction * thickness);
    // Light bends as it goes into the water, by Snell's law with water's index of 1.33: what shows under a pixel
    // lies along the bent ray, as far into the water as the view goes there. Only what is really behind the water
    // shows from where the ray bends to, not something standing in front of it.
    float2 seenAt = pixel / float2(frame->viewport);
    if (oceanHas(frame, OCEAN_LIGHT_BENDING) && thickness < 1e3)
    {
        float3 under = input.world + refract(-v, n, 1.0 / 1.33) * min(thickness, 10.0);
        float4 clip = transform(frame->viewProj, float4(under, 1.0));
        if (clip.w > 0.0)
        {
            float2 bent = bentOnScreen(seenAt, clip.xy / clip.w * 0.5 + 0.5 - seenAt);
            float there = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(bent * float2(frame->viewport)), 0)).r;
            seenAt = viewDepthOr(frame, there, 1e4) > surfaceDepth ? bent : seenAt;
        }
    }
    // As sharp as clear water shows what is under it, blurring only where it is deep or rough.
    float blur = sqrt(s.roughness) * 1.2 + log2(1.0 + thickness * 0.12);
    float3 behind = thickness < 1e3 ? glassBehind(push.texture, seenAt, blur) : 0.0;
    if (stream && thickness < 1e3 && rapid < 0.7)
    {
        // The sun comes down to a Stream's bed in a web of light its ripples focus, carried along with them (not
        // looked for under rapids, whose white water hides their bed): the
        // ground under a Stream is lit as dry ground is, so the web is laid over what shows of it here, where the
        // sun reaches the bed.
        float3 bed = input.world + refract(-v, n, 1.0 / 1.33) * min(thickness, 10.0);
        float under = max(input.world.y - bed.y, 0.0);
        float2 webA = bed.xz - flow * phase * FLOW_PERIOD;
        float2 webB = bed.xz - flow * frac(phase + 0.5) * FLOW_PERIOD;
        float web = lerp(causticsAt(frame, webA, under, ddx(bed.xz), ddy(bed.xz)), causticsAt(frame, webB, under, ddx(bed.xz), ddy(bed.xz)), blend);
        behind *= lerp(1.0, web, (0.5 + 0.5 * quick) * (sunShadow(frame, bed, float3(0.0, 1.0, 0.0)) * voxelSunLit(bed)) * saturate(under / 0.1));
    }
    // How much foam there is: where a crest folds over, and where the water thins at a shore. Only where the water
    // folds hard does a crest break: a calm sea's gentle folding stays clear.
    float threshold = 0.4 + 0.45 * frame->ocean.foam;
    float breaking = frame->ocean.foam > 0.0 ? saturate((threshold - folded) / 0.3) : 0.0;
    // A line of foam where the water meets the ground, by its true depth under the moving surface, worked out from
    // the waves here, not the mesh's, whose rings each carry the ripples a little differently; by how far the view
    // goes through the water where the ground is not known. A Dry Area's bilge has no shore: the water standing on a
    // hold's floor, however shallow, lies clear, and foams only against what stands in it.
    float waterY = frame->ocean.level + moved.y;
    bool bilge = !sea && !stream && pool.shape != 0;
    float shore = ground > -1e8 ? shoreEdge(waterY - ground) : (bilge ? 0.0 : saturate(1.0 - thickness / 0.6));
    // And a thin line where it meets whatever stands in it, a post or a wall, moving or not, by how little water
    // the view goes through there, swelling and thinning as the water laps against it.
    // Patterns are read from the level's middle, so they stay where they are as the world's middle moves.
    float2 toLevel = levelShift(frame, rest, 4096.0);
    float lapping = 0.18 + 0.08 * sin(frame->time * 2.1 + dot(rest + toLevel, float2(1.3, 0.7)));
    float contact = oceanHas(frame, OCEAN_WET_EDGES) ? saturate(1.0 - thickness / lapping) : 0.0;
    shore = max(shore, 0.65 * contact * contact);
    if (stream)
    {
        // A Stream breaks white over its shallows only as it runs fast over them: still shallows lie clear, the
        // bed showing through. And a collar where it runs against what stands in it, the faster the whiter.
        float under = thickness * saturate(v.y + 0.1);
        float moving = saturate((speed - 0.8) / 1.5);
        float clear = min(0.04 + 0.08 * speed * speed, 0.35);
        shore = max(max(0.6 * saturate(1.0 - under / clear) * moving, contact * contact * (0.12 + 0.6 * moving)), 0.45 * bow * bow);
    }
    // What breaking crests and the surf left, carried with the water (the sea's only). Some stretches of sea hold
    // their foam longer than others, the patches shifting slowly.
    float4 trail = sea ? keptFoam(frame, rest) : 0.0;
    float patchy = 0.6 + 0.8 * foamNoise((rest + toLevel) / 40.0 + frame->time * 0.02);
    // And what the trails churned up, as fresh foam ageing to lace; in the blocky look, laid square by square below.
    float churnedUp = stirred.square > 0.0 ? 0.0 : stirred.foam;
    float fresh = max(max(max(breaking, shore), trail.g * 1.2 * patchy), stirred.square > 0.0 ? 0.0 : stirred.fresh);
    // Where on the foam's pattern: riding the waves; down a Stream, drawn out along it and carried with it.
    FoamSpot spot;
    spot.shift = moved.xz * 0.3;
    spot.age = 0.0;
    float2 bubbleAt = rest + toLevel - v.xz / max(v.y, 0.2) * 0.25;
    float streamPattern = 0.0;
    if (stream)
    {
        // Drawn out along the current, less where rapids churn it.
        float drawnOut = lerp(0.35, 0.75, rapid);
        float2 a = float2(dot(restA + toLevel, downstream) * drawnOut, dot(restA + toLevel, beside));
        float2 b = float2(dot(restB + toLevel, downstream) * drawnOut, dot(restB + toLevel, beside));
        // Streaks of foam down fast water; white water where its rapids throw it up, most on the crests of its
        // standing waves and where it churns; and what a rock or its own shallows upstream leave behind them.
        // Its troughs run clear and green, its crests and its churn white.
        thrown = saturate(swell / 0.12 + 0.5);
        breaking = max(max(0.08 * quick, rapid * (0.22 + 0.68 * thrown * sqrt(thrown))), max(0.8 * wake * (1.0 - 0.4 * rapid), 0.3 * arms));
        streamPattern = lerp(foamPatternAt(frame, a, 0.0, false).x, foamPatternAt(frame, b, 0.0, false).x, blend);
        // White water's froth is finer than the streaks calmer water carries.
        if (rapid > 0.01)
        {
            float fine = lerp(foamPatternAt(frame, a * 2.7 + 0.37, 0.0, false).x, foamPatternAt(frame, b * 2.7 + 0.37, 0.0, false).x, blend);
            streamPattern = lerp(streamPattern, 0.55 * streamPattern + 0.6 * fine, saturate(rapid * 1.5));
            // And its edges are broken into froth, bubble by bubble.
            float4 froth = lerp(foamPatternAt(frame, a * 6.3 + 0.11, 0.0, false), foamPatternAt(frame, b * 6.3 + 0.11, 0.0, false), blend);
            streamPattern += (froth.x * 0.6 + froth.z * 0.4 - 0.45) * 0.45 * saturate(rapid * 1.5);
        }
        fresh = 1.0;
    }
    float coverage = saturate(max(max(max(breaking, shore), trail.r * 1.2 * patchy), churnedUp * 0.9));
    // Old foam breaks up into islands as its bubbles burst, rather than thinning evenly.
    spot.age = coverage > 0.0 ? 1.0 - saturate(fresh / coverage) : 0.0;
    coverage *= 1.0 - spot.age * 0.6 * smoothstep(0.35, 0.65, foamNoise((rest + toLevel) * 0.6 + frame->time * 0.05));
    float domes = 0.0;
    float pattern = stream ? streamPattern : frothPattern(frame, rest + toLevel, spot, domes);
    // Bubbles a hand's breadth under the foam, seen through the water, a pale turquoise, more as it ages.
    float bubbles = coverage > 0.1 ? smoothstep(0.1, 0.5, coverage) * foamPatternAt(frame, bubbleAt, 4.0).y * (0.3 + 0.4 * spot.age) : 0.0;
    float3 bubbleLit = (scatter * 0.6 + 0.2) * (ambient + sunLight * shadow * 0.25);
    // The water's own light along the view down into it, the sky's and the sun's, its shadow on the water too.
    float3 glow = waterGlow(frame, medium, 0.0, refract(-v, n, 1.0 / 1.33), 0.0, thickness, 0.0, shadow, ambient, sunLight);
    float3 under = behind * through + glow + body * (1.0 - through) + bubbleLit * bubbles * 0.25;
    // White water is full of air, and stays pale as it runs on.
    under = lerp(under, bubbleLit * 0.55, stream ? saturate(0.6 * rapid * thrown + 0.35 * wake) * 0.5 : 0.0);
    // Lamps under the water, glowing in it along the bent view down through it.
    under += lampsInWater(frame, input.world, refract(-v, n, 1.0 / 1.33), min(thickness, 30.0), pixel, absorb, scatter);
    float3 color = (1.0 - fresnel) * under + fresnel * reflected + glints;
    // Thinning to nothing where it meets the ground, rather than ending in a hard bright edge.
    color = lerp(glassBehind(push.texture, pixel / float2(frame->viewport), 0.0), color, saturate(thickness / 0.1));
    // The foam itself: as much of the pattern as there is foam, its thickest froth first, so a little foam is a
    // lace of its densest threads and the most, white water, is all of it. Its edge never sharper than a pixel or two.
    float edge = max((stream ? lerp(0.3, 0.1, saturate(rapid * 1.5)) : 0.3) + 0.3 * spot.age, fwidth(pattern) * 1.5);
    // Even white water keeps its froth's deepest hollows; a Stream's foam stays streaks and patches until it is all
    // white water.
    float from = max(1.0 - coverage * (stream ? 1.35 : 1.8), 0.03);
    float foam = smoothstep(from, from + edge, pattern) * saturate(coverage * 4.0);
    float3 foamNormal = bumped(input.world, n, pattern * (stream ? 0.03 + 0.12 * rapid : 0.03));
    float foamSun = 1.0;
    // A Stream's white water darker down between its clumps, as thick as it is.
    float crevice = stream ? lerp(1.0, 0.55 + 0.45 * saturate(pattern * 1.5), rapid) : 1.0;
    float glint = 0.0;
    // Near the camera it stands up off the water as a layer of froth, its clumps hiding what is behind them and
    // shading each other; further off, where a clump is smaller than a pixel, it lies flat.
    float closeness = saturate(1.0 - length(input.world - frame->cameraPosition) / 40.0);
    if (sea && coverage > 0.01 && closeness > 0.0 && oceanHas(frame, OCEAN_FOAM_3D))
    {
        Froth froth = frothAt(frame, rest, v, l, coverage, from, edge, closeness, spot);
        // Settling flat over its last few metres, so no line shows where it stops standing up.
        float standing = smoothstep(0.0, 0.25, closeness);
        foam = lerp(foam, froth.amount, standing);
        foamNormal = normalize(lerp(foamNormal, normalize(n + froth.tilt), standing));
        foamSun = lerp(1.0, froth.sun, standing);
        crevice = lerp(1.0, froth.crevice, standing);
        glint = froth.glint * standing;
    }
    // Lit as a rough white surface, light wrapping round its bubbles, darker down between its clumps.
    float wrapped = saturate((dot(foamNormal, l) + 0.4) / 1.4);
    // Thick fresh foam is near white; thin old lace is greyer, the water's own colour coming through it.
    float density = stream ? 1.0 : saturate(coverage * 1.5) * (1.0 - 0.5 * spot.age);
    float3 tint = lerp(1.0, scatter / max(max(max(scatter.r, scatter.g), scatter.b), 1e-3), 0.25);
    // Brighter on its densest froth and speckled by its bubbles, each brighter at its rim; a Stream's, drawn out
    // along it, is too fine to show either.
    float speckle = stream ? 1.0 : (0.8 + 0.25 * saturate(pattern)) * (0.93 + 0.07 * domes);
    float3 foamColor = 0.9 * lerp(tint * 0.7, 1.0, density) * speckle;
    float3 foamLit = foamColor * crevice * (ambient + sunLight * shadow * foamSun * wrapped / PI + lamps / PI) + sunLight * shadow * glint * 0.6;
    if (stream)
    {
        // White water is wet: the sun glints off its froth.
        float sparkle = pow(saturate(dot(foamNormal, normalize(l + v))), 70.0) * saturate(pattern * 1.5);
        foamLit += sunLight * shadow * sparkle * 3.0 * saturate(rapid * 1.5 + wake);
    }
    float sparse = stream ? 1.0 : lerp(0.75, 1.0, saturate(pattern * 1.4));
    // Its colour without the foam, and how much foam there is, for a shader pack's water program.
    float3 packClear = color;
    float packFoam = foam * (1.0 - 0.35 * spot.age) * sparse;
    color = lerp(color, foamLit, packFoam);
    // The blocky look's trails: raised squares lighter and lowered ones darker, the steps between them, and their
    // foam a square at a time.
    color *= (1.0 + 0.18 * stirred.raised) * (1.0 + 0.3 * stirred.lip);
    float squares = trailSquares(stirred, input.world.xz);
    color = lerp(color, foamLit, squares);
    packFoam = max(packFoam, squares);
    // A Stream fades in over its first two points and out over its last two, and across its mouth into the water it
    // runs into, drawn under it, so it becomes that water rather than lying on it.
    if (stream)
    {
        // Its banks first, so no edge of it shows on the water.
        float mouth = abs(input.mouth);
        float into = mouth > 0.0 ? saturate(mouth * (1.0 + 3.0 * input.lava.y * input.lava.y) + 0.05) : 0.0;
        float shown = saturate(input.stream.w / 2.0) * (1.0 - into);
        color = lerp(glassBehind(push.texture, pixel / float2(frame->viewport), 0.0), color, shown);
    }

#ifdef VOXEAR_PACK_WATER
    {
        WaterSurface packed;
        packed.position = input.world;
        packed.normal = n;
        packed.view = v;
        packed.depth = thickness;
        packed.foam = packFoam;
        packed.skyLight = 1.0;
        packed.blockLight = 0.0;
        packed.kind = sea ? PACK_WATER_SEA : stream ? PACK_WATER_STREAM : PACK_WATER_POOL;
        packed.pixel = pixel;
        WaterLighting packLight;
        packLight.sunDirection = l;
        packLight.sunLight = sunLight;
        packLight.shadow = shadow;
        packLight.sky = ambient;
        packLight.fresnel = fresnel;
        packLight.reflection = reflected;
        packLight.behind = behind;
        packLight.through = through;
        packLight.scatter = under - behind * through;
        packLight.glints = glints;
        packLight.clear = packClear;
        packLight.engine = color;
        color = packWaterColor(packed, packLight);
    }
#endif
    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), eyeDistance(frame, input.world));
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), input.world, color);
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// ---------------------------------------------------------------- Lava

// `up` tilted by how `height` changes across the pixel at `world` (a
// surface gradient), for bumps no mesh has.
float3 bumped(float3 world, float3 up, float height)
{
    float3 dx = ddx(world);
    float3 dy = ddy(world);
    float3 r1 = cross(dy, up);
    float3 r2 = cross(up, dx);
    float det = dot(dx, r1);
    float3 gradient = (det < 0.0 ? -1.0 : 1.0) * (ddx(height) * r1 + ddy(height) * r2);
    return normalize(max(abs(det), 1e-10) * up - gradient);
}

// How much sooner than its middle a flow of lava cools `across` it, from -1
// at one bank to 1 at the other: its middle far later than its Cooling says,
// its banks far sooner.
float streamCooling(float across)
{
    return 0.4 + 1.9 * across * across;
}

// How far a gap between two plates of lava's crust reaches into a plate, in
// plates: all of it while the lava is fresh, as it has no crust yet; then
// each plate sets from its middle out, so islands of crust stand in molten
// rock before they close up; then what is left between them, a lead of
// molten rock in some stretches and a crack in most (`wide`, 0 to 1),
// narrowing as it cools. `set` is how far the lava has set: 0 as it wells
// up, 1 as it crusts over.
float lavaGap(float set, float wide)
{
    float open = 1.0 - smoothstep(0.1, 1.0, set);
    float left = (0.016 + 0.19 * wide * wide * wide) * (1.0 - 0.7 * saturate((set - 1.0) / 2.5));
    return lerp(left, 0.8, open * open);
}

// Lava's surface (`body` a Pool or, with `stream`, a Stream of it). Molten
// where it is fresh, glowing by its temperature: yellow-white only where it
// wells up, orange in the middle of a lead, deep red against the crust,
// under a skin that sets in small cells with bright seams between them. As
// it cools it crusts over in plates, each from its middle out, that stand
// above the molten rock in the gaps between them: the gaps are seen down
// into, past the near plate's edge, with the far plate's side lit from
// below. The gaps narrow as it cools, to leads in some stretches and cracks
// in most, and the crust thickens. Crust is thick and ropey: folded into
// ropes while it was soft, each plate its own way, its rim pushed up where
// it met the next, leaning a little. Along a Stream the plates ride with
// the flow and crowd together where it slows, and the ropes lie across it,
// bowed downstream as the middle runs faster than the banks. A Pool is a
// lake of it, its plates jostling as it turns over. Bubbles swell up
// through it and burst (lavaBubbles). Under the sea it crusts over at once.
// Nothing shows through it.
FragmentOut lavaFragment(Frame* frame, WaterOut input, WaterBody body, bool stream)
{
    float cooling = body.lava.x;
    float glow = body.lava.y;
    float t = frame->time;
    float2 p = input.rest;
    float3 up = normalize(input.up);
    float3 v = towardsEye(frame, input.world);
    float age;
    // Where on its plates, in metres, and how wide a plate is.
    float2 plate;
    float plateSize;
    // Downstream across the ground, and how many metres of plates a metre along it is: more where it runs slowly.
    float2 along = float2(0.0, 1.0);
    float crowded = 1.0;
    // How far behind the middle the ropes are at the banks, in metres.
    float bow = 0.0;
    float churn = 0.0;
    float pace = 1.0;
    if (stream)
    {
        float across = input.lava.y;
        // Its banks crust over first, as they are thinner and slower, into levees that close in on a channel of
        // molten rock down its middle, which runs on long after.
        age = input.lava.x * streamCooling(across);
        along = input.stream.xy / max(length(input.stream.xy), 1e-4);
        // Its crust rides along as one plug with its middle, so its plates are where they are by when the lava
        // there set out: as long as it runs on level ground, pushed together where it slows.
        pace = max(body.lava.z, 0.02);
        plate = float2((t - input.lava.x) * pace, across * input.reach.x);
        crowded = pace / max(input.reach.y, 0.02);
        plateSize = 1.4;
        bow = 0.9 * across * across;
    }
    else
    {
        // A lake: its plates drifting and jostling, its surface turning over in places every quarter of a minute or
        // so, so a shorter Cooling crusts more of it over.
        float2 lake = p + levelShift(frame, body.toWorld.c3.xz, 4096.0);
        plate = lake + lakeDrift(t);
        age = LAKE_TURNOVER * lakeAge(lake, t);
        plateSize = 2.6;
        churn = t * 0.11;
    }
    if (frame->ocean.enabled != 0 && input.world.y < frame->ocean.level)
    {
        age = cooling * 4.0;
    }
    float cooled = age / cooling;
    // Bubbles swelling up through it and bursting.
    LavaField field = { stream, t, pace, cooling };
    float3 bubbles = lavaBubbles(field, plate, crowded, 0.55 * input.reach.x);

    // Plates as irregular as torn crust is: their shapes bent by noise, large and small. How many plates a metre
    // is each way once they are bent is kept, for following the view across them.
    float2 scaled = plate / plateSize;
    float3 bendX = lavaNoiseSloped(scaled * 0.45);
    float3 bendY = lavaNoiseSloped(scaled * 0.45 + 17.0);
    float2x2 bent = float2x2(1.0 + 0.585 * bendX.y, 0.585 * bendX.z, 0.585 * bendY.y, 1.0 + 0.585 * bendY.z);
    scaled += (float2(bendX.x, bendY.x) - 0.5) * 1.3;
    bendX = lavaNoiseSloped(scaled * 1.9 + 4.0);
    bendY = lavaNoiseSloped(scaled * 1.9 + 23.0);
    bent = mul(float2x2(1.0 + 0.57 * bendX.y, 0.57 * bendX.z, 0.57 * bendY.y, 1.0 + 0.57 * bendY.z), bent) / plateSize;
    scaled += (float2(bendX.x, bendY.x) - 0.5) * 0.3;
    LavaCrust crust = lavaCrust(scaled, churn);
    // Sooner set in some stretches than others, a few plates across: plate by plate, one still molten among set
    // ones would show as a flat patch with straight sides.
    float set = cooled + (lavaNoise(scaled * 0.45 + 31.0) - 0.5) * 0.5;
    // Its gaps wider in places. A bubble breaks the crust over it open.
    float gap = lavaGap(set, lavaNoise(scaled * 1.3 + 5.0)) * plateSize + bubbles.z * 2.0;
    // The crust thickens as it cools, its edge sloping down into the gap.
    float depth = (0.03 + 0.19 * smoothstep(0.2, 2.2, cooled)) * (1.0 - bubbles.z);
    float bevel = 0.015 + 0.4 * depth;

    // The view on from where it crossed the crust's top, down into the gap: along the surface away from the
    // camera, and how fast it sinks.
    float facing = dot(v, up);
    float3 level = v - up * facing;
    float levelLength = max(length(level), 1e-4);
    float3 away = -level / levelLength;
    float slant = max(facing, 0.03) / levelLength;
    // The same way across the plates.
    float2 right = float2(along.y, -along.x);
    float2 awayPlate = stream ? float2(-dot(away.xz, along) * crowded, dot(away.xz, right)) : away.xz;
    LavaRay viewed = lavaRay(scaled, mul(bent, awayPlate));
    // The plate it meets, or the gap beside it: how far out of the gap, less than nothing on the molten rock.
    // On the crust's top it has met it already.
    LavaPlace met = lavaPlace(crust, lavaRayAt(viewed, 0.0));
    float side = met.edge * plateSize - gap;
    float gone = 0.0;
    if (side < bevel)
    {
        gone = lavaInto(crust, viewed, side, slant, plateSize, gap, bevel, depth);
        met = lavaPlace(crust, lavaRayAt(viewed, gone));
        side = met.edge * plateSize - gap;
    }
    float2 seen = plate + awayPlate * gone;
    float2 toGap = met.way;
    float2 own = lavaPlateNumbers(crust, met.plate);
    // No sharper than a pixel, so its edge does not step from one to the next.
    float2 grain = fwidth(plate);
    float footprint = max(grain.x, grain.y);
    float soften = max(0.004, 0.75 * footprint);
    float rock = smoothstep(-soften, soften, side);
    float top = smoothstep(0.0, bevel, side);
    // How wide the gap is: a crack shows the rock under the crust; a lead has had time to skin over.
    float lead = saturate(gap / 0.3);
    // The rock under the skin, in the middle of a gap: hottest where it has only now welled up, dull in the cracks
    // of crust long set.
    float fresh = 1.0 - smoothstep(0.05, 0.7, cooled);
    float dulled = 300.0 * smoothstep(1.3, 3.6, cooled);
    float welling = lerp(1300.0, 1350.0, fresh) - dulled;

    // How much of the skin's cells a pixel shows: none of them once they are smaller than it, where they would only
    // glitter. And of the crust's ropes.
    float shown = saturate(1.5 - footprint / 0.13 * 3.0);
    float roped = saturate(1.6 - footprint / 0.1);
    float3 emitted;
    // Molten rock heaves, slowly, as its points are raised (poolPoint, streamVertex).
    float heave = lavaHeave(plate, t, cooled);
    float height = bubbles.x + heave;
    float basalt = 0.0;
    float roughness = 0.35;
    // How much of the molten rock's light the crust beside a gap catches, on a side turned to it.
    float lit = 0.0;
    if (rock < 0.999)
    {
        // The molten rock: its skin set in small cells, drawn out along a flow, their seams still bright; hottest
        // in the middle of a gap, deep red against the crust either side.
        float2 fine = (stream ? float2(seen.x * 0.4, seen.y) : seen) / 0.13;
        fine += (float2(lavaNoise(fine * 0.23), lavaNoise(fine * 0.23 + 9.0)) - 0.5) * 2.4;
        float2 skin = lavaSkin(fine);
        // Skinned over more in some stretches than others, which wander; a flow's drawn out into streaks.
        float drift = lavaClouds((stream ? float2(seen.x * 0.12, seen.y * 0.9) : seen * 0.4) + float2(t * 0.02, -t * 0.013));
        float seam = lerp(0.3, 1.0 - smoothstep(0.0, 0.1 + 0.25 * drift, skin.x), shown);
        skin.y = lerp(0.5, skin.y, shown);
        float skinned = saturate((0.3 + 0.7 * smoothstep(0.02, 0.5, cooled)) * smoothstep(0.15, 0.75, drift) * 1.4 * lead) * (1.0 - 0.85 * bubbles.y);
        // Against the crust its skin is pushed into folds that run along the crust's edge, their tops cooler.
        float folds = sin(side * 6.2832 / 0.1 + 7.0 * drift + 5.0 * lavaNoise(fine * 0.37 + 2.0)) * exp(side / 0.4) * skinned;
        // How far in from the crust, against how far the gap's middle is, or half a metre.
        float inward = saturate(-side / clamp(gap, 0.03, 0.5));
        // Its skin is orange, redder the thicker it has set; where the skin has torn the rock under it shows,
        // yellow where that has only now welled up. A crack is too narrow for a skin.
        float under = lerp(1325.0, 1405.0, fresh) + 50.0 * (0.5 - drift) - dulled;
        float over = lerp(1230.0, 1272.0, fresh) - 105.0 * skinned + 70.0 * (skin.y - 0.5) - dulled;
        float molten = lerp(lerp(under - 45.0, over, lead), under, seam);
        molten -= 175.0 * (1.0 - inward) * (1.0 - inward) + 70.0 * max(folds, 0.0);
        // A bubble's skin thins as it swells, and what it leaves as it bursts is fresh.
        molten = lerp(molten, LAVA_MOLTEN, bubbles.y);
        emitted = lavaLight(molten);
        float bulge = saturate(skin.x / 0.45);
        height += (bulge * (2.0 - bulge) * 0.006 * skinned * shown + folds * 0.012 * saturate(2.0 - footprint / 0.02)) * (1.0 - rock);
    }
    if (rock > 0.001)
    {
        // How far onto the crust: never less than none, where a pixel at its edge is part molten rock.
        float out = max(side, 0.0);
        float2 place = stream ? plate : seen;
        float mottled = lavaClouds(place * 1.1);
        // Pahoehoe's ropes: the skin folded while it was soft, in patches, hotter in their troughs while they
        // cool. A flow's lie across it, bowed downstream, and it is drawn out into strings along it. A lake's
        // plates are folded round their rims, where each was pushed against the next, less towards its middle.
        float ropes;
        float strings = 0.0;
        if (stream)
        {
            float patches = smoothstep(0.3, 0.6, lavaNoise(plate * 0.45 + 3.0));
            float rope = 6.2832 * (plate.x + bow) / lerp(0.22, 0.32, own.x) + 7.0 * mottled + 6.2832 * own.y;
            ropes = (sin(rope) + 0.25 * sin(2.0 * rope + 1.3)) * patches;
            strings = lavaClouds(float2(plate.x * 0.7, plate.y * 11.0) + own.y * 9.0) - 0.5;
        }
        else
        {
            float within = max(met.rounded * plateSize - gap, 0.0);
            float patches = 0.25 + 0.75 * smoothstep(0.25, 0.6, lavaNoise(seen * 0.6 + own.x * 40.0));
            float rope = 6.2832 * within / lerp(0.15, 0.21, own.x) + 11.0 * mottled;
            ropes = (sin(rope) + 0.25 * sin(2.0 * rope + 1.3)) * patches * (0.3 + 0.7 * exp(-within / 0.6));
        }
        float soft = smoothstep(0.1, 0.4, set);
        ropes *= soft * roped;
        // The crust: cooling fast once it forms, the tops of its ropes first, in patches; its edge by a gap still
        // hot, and its side down into the gap lit by the molten rock it stands in.
        float cold = lerp(1130.0, 480.0, saturate((set - 0.15) * 1.1)) - 60.0 * max(ropes, 0.0) + 110.0 * max(-ropes, 0.0) - 150.0 * mottled;
        // Its side hotter the further down it.
        cold = lerp(cold, max(cold, welling - 175.0), exp(-out / (0.02 + 0.35 * bevel)));
        cold = lerp(cold, max(cold, welling - 110.0), (1.0 - top) * (1.0 - top));
        cold = lerp(cold, max(cold, LAVA_SKIN), bubbles.y);
        // Basalt nearly black, darker and lighter from plate to plate; duller the longer it has been set.
        basalt = lerp(0.022, 0.05, own.x) * (0.55 + 0.9 * mottled) * lerp(0.6, 1.0, saturate(set - 0.5)) * (0.35 + 0.65 * top);
        lit = exp(-out / 0.35) * saturate(gap / 0.12);
        float3 solid = lavaLight(cold);
        // Its top lumpy, its rim pushed up where it met the next plate.
        float lumps = mottled * 0.07 + lavaNoise(seen * 6.0 + 1.7) * 0.015 + lavaNoise(seen * 23.0) * 0.004 * saturate(2.0 - footprint / 0.02);
        float rim = 0.035 * exp(-out / 0.25) * smoothstep(0.5, 1.2, set);
        height += (ropes * (stream ? 0.013 : 0.012) + strings * 0.02 * soft * roped + lumps + rim) * top;
        // Broken up in places, most along its edges, while it is not long set: into smaller pieces, each leaning
        // its own way, a little higher or lower than the next, the rock under them glowing in the cracks between.
        float broken = saturate(smoothstep(0.45, 0.75, lavaNoise(scaled * 0.8 + 3.0)) + 0.6 * exp(-out / 0.3)) * (1.0 - smoothstep(2.0, 3.5, set));
        if (broken > 0.01)
        {
            float2 pieces = lavaSkin(scaled * 3.3 + 7.3 + lavaWander(lavaWanderAt(scaled * 1.3)) * 2.5);
            float between = pieces.x * plateSize / 6.6;
            float crackle = (1.0 - smoothstep(0.003, 0.012 + 0.6 * footprint, between)) * broken * top;
            solid = lerp(solid, lavaLight(welling - 130.0 - 250.0 * saturate(set - 0.6)), crackle);
            basalt *= 1.0 - 0.6 * crackle;
            // Each piece sloping down to its cracks, so it reads as a piece and not a line drawn on a slab.
            height += ((pieces.y - 0.5) * 0.04 + 0.02 * smoothstep(0.0, 0.08, between)) * broken * top;
        }
        emitted = rock < 0.999 ? lerp(emitted, solid, rock) : solid;
        // Never glossier at its edge, where a pixel is part crust and part molten rock: the sun's glint there
        // would outshine the lava.
        roughness = lerp(0.7, 0.93, saturate(set - 0.5));
    }

    // Where the lava lies under a bubble's dome (a mesh of its own, which says so in place of its foam), which the
    // bumps are measured from.
    float3 n = bumped(input.world - float3(0.0, bubbles.x * input.stream.z + heave, 0.0), up, height);
    // The gap's side slopes down to the molten rock, and each plate leans a little its own way.
    float2 lean = toGap * (depth / bevel * 6.0 * saturate(side / bevel) * (1.0 - saturate(side / bevel))) + (own.yx - 0.5) * 0.07 * top;
    float3 leanWay = stream ? float3(along.x * -lean.x + right.x * lean.y, 0.0, along.y * -lean.x + right.y * lean.y) : float3(lean.x, 0.0, lean.y);
    n = normalize(n + leanWay * rock);
    // What of the crust is turned to the gap beside it catches the molten rock's light.
    float3 gapWay = stream ? float3(along.x * -toGap.x + right.x * toGap.y, 0.0, along.y * -toGap.x + right.y * toGap.y) : float3(toGap.x, 0.0, toGap.y);
    emitted += lavaLight(welling - 40.0) * (basalt * lit * rock * saturate(0.15 + 2.5 * dot(n, gapWay)));
    emitted *= glow;

    float3 l = -frame->sunDirection;
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float shadow = (sunShadow(frame, input.world, n) * voxelSunLit(input.world));
    Surface s;
    s.normal = n;
    s.view = v;
    s.diffuse = basalt * rock;
    s.f0 = 0.04;
    s.roughness = roughness;
    float3 ambient = ambientLight(frame, input.world, s, sunLight, atmosphere);
    float gloss = (1.0 - roughness) * (1.0 - roughness) * (1.0 - roughness);
    float fresnel = 0.04 + 0.96 * pow(1.0 - saturate(dot(n, v)), 5.0) * gloss;
    float3 reflected = surroundingsReflection(frame, input.world, n, reflect(-v, n), s.roughness, ambient, atmosphere);
    // Molten rock shows only its own light: the sun's and the sky's glints on it would read as froth.
    // Nor does a plate's side glint: it is rough broken rock, facing the gap.
    float3 color = s.diffuse * ambient + (min(shade(s, l, sunLight), 2.0) * shadow + fresnel * reflected) * (rock * (0.2 + 0.8 * top)) + emitted;

    float2 pixel = input.position.xy;
    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), eyeDistance(frame, input.world));
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), input.world, color);
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// ---------------------------------------------------------------- Lava's spatter

// How many blobs of molten rock a bursting bubble throws up at most
// (src/water.rs's SPATTER_BLOBS).
static const uint SPATTER_BLOBS = 144;

struct SpatterOut
{
    float4 position : SV_Position;
    // Where in its quad, from -1 to 1 each way.
    float2 corner : CORNER;
    nointerpolation float3 color : COLOR;
    // How its outline wanders from round: how far, and where round it.
    nointerpolation float2 lumpy : LUMPY;
    float4 currentClip : CURRENT_CLIP;
    float4 previousClip : PREVIOUS_CLIP;
};

// A blob drawn nowhere.
SpatterOut noSpatter()
{
    SpatterOut o;
    o.position = float4(2.0, 2.0, 0.5, 1.0);
    o.corner = 0.0;
    o.color = 0.0;
    o.lumpy = 0.0;
    o.currentClip = o.position;
    o.previousClip = o.position;
    return o;
}

// Which square of lava `body`'s plates is the `square`th of the push.size
// looked in for bubbles at time `t`: a flow's, running `pace` metres a
// second on level ground, back down it from where it sets out now and
// either side of its middle; a lake's over its footprint, or round the
// camera when that is more squares than are looked in.
float2 spatterSquare(Frame* frame, WaterBody body, uint square, float t, float pace)
{
    float2 at = float2(float(square % push.size.x), float(square / push.size.x));
    if (body.kind == WATER_STREAM)
    {
        return float2(floor(t * pace / BUBBLE_CELL) - at.x, at.y - float(push.size.y / 2));
    }
    bool whole = length(body.size.xz) <= float(push.size.x) * BUBBLE_CELL;
    float2 middle = whole ? body.toWorld.c3.xz : frame->cameraPosition.xz;
    float2 lake = middle + levelShift(frame, body.toWorld.c3.xz, 4096.0);
    return floor((lake + lakeDrift(t)) / BUBBLE_CELL) - floor(float2(push.size) * 0.5) + at;
}

// Where along Stream `body`, of `points` points, what has run for `age`
// seconds is, between two of its points: false before it sets out or past
// its end.
bool streamAtAge(WaterBody body, uint points, float age, out StreamPoint at)
{
    uint low = 0;
    uint high = points - 1;
    at = buffers()->streamPoints[body.shape];
    if (age < 0.0 || age > buffers()->streamPoints[body.shape + high].age)
    {
        return false;
    }
    for (uint i = 0; i < 12 && high - low > 1; i++)
    {
        uint middle = (low + high) / 2;
        bool before = buffers()->streamPoints[body.shape + middle].age <= age;
        low = before ? middle : low;
        high = before ? high : middle;
    }
    StreamPoint a = buffers()->streamPoints[body.shape + low];
    StreamPoint b = buffers()->streamPoints[body.shape + high];
    float f = saturate((age - a.age) / max(b.age - a.age, 1e-4));
    at.position = lerp(a.position, b.position, f);
    at.width = lerp(a.width, b.width, f);
    at.tangent = normalize(lerp(a.tangent, b.tangent, f));
    at.speed = lerp(a.speed, b.speed, f);
    return true;
}

// A corner of a blob of molten rock thrown up by one of lava's bubbles as
// it bursts (lavaBubble), over Pool or Stream push.list: SPATTER_BLOBS to
// each of the push.size squares of its plates looked in, a Stream's back
// from where it sets out along its push.level points. A burst is a small
// explosion: most of what it throws is a spray of fine drops, fast and
// wide; then drops, and a few heavy clots that barely clear the lava; and
// it spits a little more for a moment after. Each flies up and out from
// the bubble, falls back, and cools from yellow-white to red as it goes,
// the smaller the sooner; drawn as a lump facing the camera, drawn out
// along the way it flies.
[shader("vertex")]
SpatterOut lavaSpatterVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    WaterBody body = buffers()->waterBodies[push.list];
    uint blob = vertexId / 6;
    float2 corner = PARTICLE_CORNERS[vertexId % 6];
    uint square = blob / SPATTER_BLOBS;
    uint which = blob % SPATTER_BLOBS;
    bool stream = body.kind == WATER_STREAM;
    float t = frame->time;
    float pace = stream ? max(body.lava.z, 0.02) : 1.0;
    LavaField field = { stream, t, pace, body.lava.x };
    LavaBubble bubble = lavaBubble(field, spatterSquare(frame, body, square, t, pace));
    // A small bubble throws less, and a vent a little at a time.
    float big = saturate((bubble.radius - 0.2) / 0.35);
    float share = bubble.vent ? 0.3 : 0.35 + 0.65 * big;
    if (float(which) >= float(SPATTER_BLOBS) * share || !lavaBubbleRises(field, bubble))
    {
        return noSpatter();
    }
    uint h = particleHash(uint(bubble.own.x * 65521.0) ^ particleHash(uint(bubble.own.z * 65521.0) + which * 7919u));
    // How heavy: from the finest spray, most of them, to a clot.
    float heavy = pow(particleRandom(h), 2.2);
    // A vent spits for a while. A bubble throws nearly all it has as it bursts, and the rest just after.
    float late = particleRandom(h);
    float after = particleRandom(h);
    float waited = bubble.vent ? late * 0.45 : (after < 0.8 ? late * (0.03 + 0.12 * heavy) : 0.15 + 0.4 * late);
    float flown = bubble.begun - bubble.swells - waited;
    float turned = particleRandom(h) * 2.0 * PI;
    // Out as a crown more than straight up, the spray widest.
    float tilt = bubble.vent ? particleRandom(h) * 0.3 : (0.15 + particleRandom(h) * lerp(1.5, 0.8, heavy)) * (after < 0.8 ? 1.0 : 0.5);
    float3 way = normalize(float3(cos(turned) * tilt, 1.0, sin(turned) * tilt));
    float quick = particleRandom(h);
    float speed = bubble.vent
        ? lerp(3.0, 5.6, quick)
        : lerp(lerp(2.8, 7.6, quick * quick), lerp(1.4, 3.4, quick), heavy) * (0.55 + 0.45 * big) * (after < 0.8 ? 1.0 : 0.6);
    float3 velocity = way * speed;
    float lands = 2.0 * velocity.y / PARTICLE_GRAVITY;
    if (flown < 0.0 || flown > lands)
    {
        return noSpatter();
    }
    // Where it left the lava, as the bubble burst: off the dome's skin.
    float burst = t - flown;
    float2 from = bubble.middle + way.xz * bubble.radius * (0.3 + 0.6 * particleRandom(h));
    float3 start;
    if (stream)
    {
        StreamPoint p;
        if (!streamAtAge(body, push.level, burst - from.x / pace, p) || abs(bubble.middle.y) + bubble.radius > 0.55 * 0.5 * p.width)
        {
            return noSpatter();
        }
        float2 level = normalize(p.tangent.xz + float2(0.0, 1e-5));
        start = p.position + float3(level.y, 0.0, -level.x) * from.y;
    }
    else
    {
        float2 xz = from - lakeDrift(burst) - levelShift(frame, body.toWorld.c3.xz, 4096.0);
        start = float3(xz.x, body.toWorld.c3.y, xz.y);
        float3 local = transform(body.toLocal, float4(start, 1.0)).xyz;
        if (any(abs(local.xz) > body.size.xz * 0.5 - bubble.radius))
        {
            return noSpatter();
        }
    }
    start.y += bubble.radius * 0.3;
    float3 world = start + velocity * flown - float3(0.0, 0.5 * PARTICLE_GRAVITY * flown * flown, 0.0);
    float before = max(flown - frame->deltaTime, 0.0);
    float3 worldBefore = start + velocity * before - float3(0.0, 0.5 * PARTICLE_GRAVITY * before * before, 0.0);
    // From a centimetre to a clot a hand across, larger from a larger bubble; never smaller than shows, far off.
    float far = length(frame->cameraPosition - world);
    float size = 0.011 * exp(2.3 * heavy) * (0.75 + 0.5 * big) * (1.0 - 0.3 * flown / lands);
    size = max(size, 0.001 * far);
    // Facing the camera, drawn out along the way it flies across the view, the spray into streaks.
    float3 moving = velocity - float3(0.0, PARTICLE_GRAVITY * flown, 0.0);
    float3 toCamera = isOrthographic(frame) ? -frame->cameraForward : (frame->cameraPosition - world) / max(far, 1e-4);
    float3 across = moving - toCamera * dot(moving, toCamera);
    float seen = length(across);
    float3 flying = seen > 1e-3 ? across / seen : float3(0.0, 1.0, 0.0);
    float3 beside = normalize(cross(toCamera, flying));
    float3 offset = flying * corner.x * size * (1.0 + min(seen * lerp(0.6, 0.12, heavy), 5.0)) + beside * corner.y * size;
    SpatterOut o;
    o.position = transform(frame->viewProj, float4(world + offset, 1.0));
    o.corner = corner;
    // The smaller, the sooner it cools.
    float kelvin = LAVA_MOLTEN + 40.0 - (170.0 + 100.0 * (1.0 - heavy)) * flown / lands;
    o.color = lavaLight(kelvin) * body.lava.y;
    o.lumpy = float2(0.1 + 0.3 * heavy + 0.2 * particleRandom(h), particleRandom(h) * 2.0 * PI);
    o.currentClip = transform(frame->unjitteredViewProj, float4(world + offset, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(worldBefore + offset, 1.0));
    return o;
}

// A blob's pixel: a lump, not quite round, brightest in its middle.
[shader("fragment")]
FragmentOut lavaSpatterFragment(SpatterOut input)
{
    float round = atan2(input.corner.y, input.corner.x);
    float reach = 1.0 - input.lumpy.x * (0.5 + 0.5 * sin(2.0 * round + input.lumpy.y) * sin(3.0 * round - input.lumpy.y));
    float edge = dot(input.corner, input.corner) / (reach * reach);
    if (edge > 1.0)
    {
        discard;
    }
    FragmentOut o;
    o.color = float4(input.color * (0.45 + 0.55 * (1.0 - edge)), 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// ---------------------------------------------------------------- Lava's bubbles

// A bubble's dome, drawn as a mesh of its own over the lava, whose own
// points are too far apart to round it: this many rings of this many quads,
// from its top down to its rim (src/water.rs's DOME_QUADS).
static const uint DOME_RINGS = 6;
static const uint DOME_SEGMENTS = 16;

// A corner of a quad of the dome of the bubble swelling in one of the
// squares of Pool or Stream push.list's plates (lavaSpatterVertex's
// squares, push.size of them): the shape lavaBubbleShape gives the lava
// there, so lavaFragment shades it as it shades the lava round it.
[shader("vertex")]
WaterOut lavaDomeVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    static const uint2 corners[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(1, 0), uint2(0, 1), uint2(1, 1) };
    WaterBody body = buffers()->waterBodies[push.list];
    uint quad = vertexId / 6;
    uint square = quad / (DOME_RINGS * DOME_SEGMENTS);
    uint within = quad % (DOME_RINGS * DOME_SEGMENTS);
    uint2 grid = uint2(within % DOME_SEGMENTS, within / DOME_SEGMENTS) + corners[vertexId % 6];
    bool stream = body.kind == WATER_STREAM;
    float t = frame->time;
    float pace = stream ? max(body.lava.z, 0.02) : 1.0;
    LavaField field = { stream, t, pace, body.lava.x };
    LavaBubble bubble = lavaBubble(field, spatterSquare(frame, body, square, t, pace));
    if (bubble.begun >= bubble.swells || !lavaBubbleRises(field, bubble))
    {
        return nothing();
    }
    // Its rings closer together towards its rim, where it is steepest.
    float2 dome = lavaDome(bubble);
    float off = dome.x * sin(float(grid.y) / float(DOME_RINGS) * PI * 0.5);
    float turned = float(grid.x) / float(DOME_SEGMENTS) * 2.0 * PI;
    float2 out = float2(cos(turned), sin(turned)) * off;
    float high = dome.y * pow(saturate(1.0 - off * off / (dome.x * dome.x)), 0.65);
    WaterOut o;
    // In place of the foam lava has none of: that this is a dome, raised as lavaFragment's bubbles say.
    o.stream = float4(0.0, 0.0, 1.0, 0.0);
    o.lava = 0.0;
    o.reach = 0.0;
    o.up = float3(0.0, 1.0, 0.0);
    float3 world;
    if (stream)
    {
        StreamPoint p;
        if (!streamAtAge(body, push.level, t - bubble.middle.x / pace, p) || abs(bubble.middle.y) + bubble.radius > 0.55 * 0.5 * p.width)
        {
            return nothing();
        }
        float2 level = normalize(p.tangent.xz + float2(0.0, 1e-5));
        float3 right = float3(level.y, 0.0, -level.x);
        float half = p.width * 0.5;
        float across = (bubble.middle.y + out.y) / half;
        world = p.position + p.tangent * -out.x + right * (bubble.middle.y + out.y);
        // As streamVertex has the lava there: where on its plates, and how it flows.
        float crowded = pace / max(p.speed, 0.02);
        o.stream = float4(level * p.speed * (0.3 + 0.7 * (1.0 - across * across)), 1.0, 2.0 * LAVA_TOE);
        o.lava = float2(t - (bubble.middle.x + out.x * crowded) / pace, across);
        o.reach = float2(half, p.speed);
        o.up = normalize(cross(p.tangent, right));
    }
    else
    {
        // All of it or none: a bubble at the lake's edge has no dome.
        float2 middle = bubble.middle - lakeDrift(t) - levelShift(frame, body.toWorld.c3.xz, 4096.0);
        float3 local = transform(body.toLocal, float4(middle.x, body.toWorld.c3.y, middle.y, 1.0)).xyz;
        if (any(abs(local.xz) > body.size.xz * 0.5 - bubble.radius))
        {
            return nothing();
        }
        world = float3(middle.x + out.x, body.toWorld.c3.y, middle.y + out.y);
    }
    o.rest = world.xz;
    float2 lakeShift = levelShift(frame, body.toWorld.c3.xz, 4096.0);
    // On the lava as it heaves there.
    float heaved = stream ? lavaHeave(float2((t - o.lava.x) * pace, o.lava.y * o.reach.x), t, o.lava.x * streamCooling(o.lava.y) / body.lava.x)
                          : lavaHeave(world.xz + lakeShift + lakeDrift(t), t, LAKE_TURNOVER * lakeAge(world.xz + lakeShift, t) / body.lava.x);
    world.y += high + heaved;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(world, 1.0));
    o.body = push.list;
    o.mouth = 0.0;
    return o;
}

// ---------------------------------------------------------------- Walls of water

struct WallOut
{
    float4 position : SV_Position;
    float3 world : POSITION;
    // The face's normal, out of the body's box.
    float3 normal : NORMAL;
    float4 currentClip : CURRENT_CLIP;
    float4 previousClip : PREVIOUS_CLIP;
    nointerpolation uint body : BODY;
};

WallOut nothingWall()
{
    WallOut o;
    o.position = float4(2.0, 2.0, 0.5, 1.0);
    o.world = 0.0;
    o.normal = float3(0.0, 1.0, 0.0);
    o.currentClip = o.position;
    o.previousClip = o.position;
    o.body = 0;
    return o;
}

// A corner of a face of body `body`'s box: a Dry Area's box, whose inside
// faces show the water round it, as a parted sea's walls; or a Pool's,
// from just over its surface down as deep as it is, whose outside faces
// and bottom show the water in it from the side and from below.
[shader("vertex")]
WallOut wallVertex(uint vertexId : SV_VertexID, uint instance : SV_InstanceID)
{
    Frame* frame = push.frame;
    // The bodies drawn start at push.list: the Dry Areas with the sea, the Pools after it.
    uint body = push.list + instance;
    // Each face's normal and two edges, then its two triangles' corners.
    static const float3 normals[6] = { float3(1, 0, 0), float3(-1, 0, 0), float3(0, 1, 0), float3(0, -1, 0), float3(0, 0, 1), float3(0, 0, -1) };
    static const float3 us[6] = { float3(0, 0, 1), float3(0, 0, -1), float3(1, 0, 0), float3(1, 0, 0), float3(-1, 0, 0), float3(1, 0, 0) };
    static const float2 corners[6] = { float2(-1, -1), float2(1, -1), float2(-1, 1), float2(-1, 1), float2(1, -1), float2(1, 1) };
    WaterBody water = buffers()->waterBodies[body];
    uint face = vertexId / 6;
    float3 n = normals[face];
    float3 u = us[face];
    float3 v = cross(n, u);
    float2 c = corners[vertexId % 6];
    float3 local = n + u * c.x + v * c.y;
    float3 half;
    float3 centre;
    if (water.kind == WATER_POOL)
    {
        // From over its surface as high as its waves can rise, down as deep as it is; no lid. A bilge's hull is its
        // walls.
        if (face == 2 || water.shape != 0)
        {
            return nothingWall();
        }
        float depth = water.size.y;
        float reach = 0.5 + frame->ocean.waveHeight * max(water.waves, 0.0);
        half = float3(water.size.x * 0.5, (depth + reach) * 0.5, water.size.z * 0.5);
        centre = float3(0.0, (reach - depth) * 0.5, 0.0);
    }
    else
    {
        // A mesh's walls would be the mesh itself, which the Obj draws if it is to be seen; a Wind Zone has none.
        if (water.kind != WATER_DRY || water.shape == DRY_MESH)
        {
            return nothingWall();
        }
        half = water.size * 0.5;
        centre = 0.0;
    }
    float3 world = transform(water.toWorld, float4(centre + local * half, 1.0)).xyz;
    WallOut o;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.normal = normalize(transform(water.toWorld, float4(n, 0.0)).xyz);
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(world, 1.0));
    o.body = body;
    return o;
}

// How high the water a wall holds stands above `world`: a Pool's surface
// as drawn, with its share of the sea's small waves, which do not move it
// sideways at its sides; or the sea's round a Dry Area.
float wallSurface(Frame* frame, WaterBody water, float3 world)
{
    if (water.kind == WATER_POOL)
    {
        return poolDrawnHeight(frame, water, world, 0);
    }
    return frame->ocean.level + oceanMoved(frame, world.xz, 0.25, false, 1.0, seaDepth(frame, world.xz)).y;
}

// A lava Pool's side: dark rock in plates, cracked, the cracks glowing the
// hotter the deeper they are, as its outside has cooled and its inside has not.
FragmentOut lavaWall(Frame* frame, WallOut input, WaterBody lava, float below)
{
    // Measured from the Pool's middle, so its cracks stay with it.
    float3 own = input.world - lava.toWorld.c3.xyz;
    float2 across = float2(dot(own.xz, float2(input.normal.z, -input.normal.x)), own.y);
    float2 cell = cellEdge(across / 0.9);
    float crack = 1.0 - smoothstep(0.02, 0.05, cell.x);
    float kelvin = lerp(600.0, 1350.0, saturate(below / max(lava.size.y, 0.1) + 0.3));
    float3 emitted = blackbody(kelvin) * crack * lava.lava.y * 4.0;
    float3 v = towardsEye(frame, input.world);
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    Surface s;
    s.normal = bumped(input.world, input.normal, cell.x * 0.15);
    s.view = v;
    s.diffuse = lerp(0.03, 0.06, cell.y);
    s.f0 = 0.04;
    s.roughness = 0.7;
    float3 ambient = ambientLight(frame, input.world, s, sunLight, atmosphere);
    float3 color = s.diffuse * ambient + shade(s, -frame->sunDirection, sunLight) * (sunShadow(frame, input.world, s.normal) * voxelSunLit(input.world)) + emitted;
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// The water a wall holds, seen from the side: what lies in it and behind
// it, through as much water as lies between, lost a colour at a time, and
// the water's own colour, lit by the sky and darker the deeper it is; a
// bright line where it meets its surface.
[shader("fragment")]
FragmentOut wallFragment(WallOut input)
{
    Frame* frame = push.frame;
    WaterBody water = buffers()->waterBodies[input.body];
    float3 v = towardsEye(frame, input.world);
    bool facing = dot(input.normal, v) > 0.0;
    // A Dry Area shows its far walls from inside it; a Pool its near walls from outside it.
    bool pool = water.kind == WATER_POOL;
    if (pool != facing)
    {
        discard;
    }
    return wallWater(frame, input, water);
}

// A corner of the mesh of Dry Area push.source, placed by its Obj, as a wall of water.
[shader("vertex")]
WallOut dryMeshWallVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    WaterBody body = buffers()->waterBodies[push.source];
    Mesh mesh = buffers()->meshes[body.liquid];
    Vertex vertex = buffers()->vertices[mesh.vertexOffset + vertexId];
    float3 world = transform(body.toWorld, float4(vertex.position, 1.0)).xyz;
    WallOut o;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.normal = float3(0.0, 1.0, 0.0);
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(world, 1.0));
    o.body = push.source;
    return o;
}

// A Dry Area shaped as a mesh holds the sea back at its faces turned away from the camera, as a box's far walls
// do, but only where what lies behind is past the mesh: the hull drawn round the mesh hides the wall, or stands
// in it, everywhere but where a hole in the hull opens onto the sea. Faces are told apart as the mask's are
// (dryMeshFragment), and the farthest of them is the mask's.
[shader("fragment")]
FragmentOut dryMeshWallFragment(WallOut input, bool front : SV_IsFrontFace)
{
    Frame* frame = push.frame;
    if (front || frame->ocean.dryMask == NO_TEXTURE)
    {
        discard;
    }
    float2 pixel = input.position.xy;
    float behindDepth = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(pixel), 0)).r;
    float sceneDepth = viewDepthOr(frame, behindDepth, 1e4);
    float2 mask = textures[NonUniformResourceIndex(frame->ocean.dryMask)].Load(int3(int2(pixel), 0)).rg;
    float back = viewDepthOf(frame, 1.0 - mask.y);
    if (sceneDepth < back + 0.05)
    {
        discard;
    }
    return wallWater(frame, input, buffers()->waterBodies[input.body]);
}

// The water body `water`'s wall at the fragment, seen from the side; nothing over the water's surface.
FragmentOut wallWater(Frame* frame, WallOut input, WaterBody water)
{
    float3 v = towardsEye(frame, input.world);
    bool pool = water.kind == WATER_POOL;
    float surface = wallSurface(frame, water, input.world);
    if (input.world.y > surface || (!pool && frame->ocean.enabled == 0))
    {
        discard;
    }
    if (pool && water.liquid == LIQUID_LAVA)
    {
        return lavaWall(frame, input, water, surface - input.world.y);
    }
    float3 deep = pool ? water.deep : frame->ocean.deep;
    float3 scatter = pool ? water.scatter : frame->ocean.scatter;
    float3 absorb = pool ? water.absorb : frame->ocean.absorb;

    float2 pixel = input.position.xy;
    float behindDepth = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(pixel), 0)).r;
    float wallDepth = viewDepthOf(frame, input.position.z);
    float sceneDepth = viewDepthOr(frame, behindDepth, 1e4);
    float along = max(dot(-v, frame->cameraForward), 0.05);
    float thickness = max(sceneDepth - wallDepth, 0.0) / along;
    thickness = pool ? min(thickness, poolExit(water, input.world, v)) : thickness;
    WaterMedium medium = waterMedium(absorb, deep);
    float3 through = exp(-medium.extinction * thickness);
    float3 behind = thickness < 1e3 ? glassBehind(push.texture, pixel / float2(frame->viewport), log2(1.0 + thickness * 0.3)) : 0.0;

    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    Surface s;
    s.normal = float3(0.0, 1.0, 0.0);
    s.view = v;
    s.roughness = 1.0;
    s.diffuse = 0.0;
    s.f0 = 0.02;
    float3 ambient = ambientLight(frame, input.world, s, sunLight, atmosphere);
    // The water's own light along the view into it, from as deep as it goes in, as far as it shows; looking up,
    // only as far as the surface.
    float below = max(surface - input.world.y, 0.0);
    float rise = -v.y;
    float reach = rise > 1e-4 ? min(thickness, below / rise) : thickness;
    float shadow = (sunShadow(frame, input.world, float3(0.0, 1.0, 0.0)) * voxelSunLit(input.world));
    float3 glow = waterGlow(frame, medium, below, -v, 0.0, reach, 0.0, shadow, ambient, sunLight);
    float3 color = behind * through + glow;
    // The water's edge against its surface, bright and frothy.
    float rim = saturate(1.0 - below / 0.06);
    color = lerp(color, ambient * 0.9 + sunLight * 0.1, rim * 0.7);
    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), eyeDistance(frame, input.world));
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), input.world, color);
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// ---------------------------------------------------------------- Rough block seas

// A number from 0 to 1 for a column of the sea, from whole numbers alone.
float seaGrain(int2 cell)
{
    uint h = uint(cell.x) * 0x8DA6B343u ^ uint(cell.y) * 0xD8163841u;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    h ^= h >> 16;
    return float(h >> 8) / 16777216.0;
}

// Smooth noise from 0 to 1 over `p`, a lattice of seaGrain's numbers a unit apart, blended.
float seaNoise(float2 p)
{
    int2 cell = int2(floor(p));
    float2 within = p - floor(p);
    within = within * within * (3.0 - 2.0 * within);
    return lerp(
        lerp(seaGrain(cell + 4001), seaGrain(cell + int2(4002, 4001)), within.x),
        lerp(seaGrain(cell + int2(4001, 4002)), seaGrain(cell + 4002), within.x),
        within.y);
}

// How rough a world of blocks' sea is at `xz`, from 0 for calm to 1: the level's own, or the strongest storm's that
// reaches there, each fading from its middle out to its reach.
float seaRough(Frame* frame, float2 xz)
{
    float rough = frame->sea.everywhere;
    for (uint i = 0; i < frame->sea.storms; i++)
    {
        rough = max(rough, frame->sea.roughs[i] * weatherShare(frame, i, xz));
    }
    return rough;
}

// Over how many of its last cells the lying grid's ice is blended into the far ice's (weather_maps::ICE_BLEND_CELLS).
static const float SEA_ICE_BLEND_CELLS = 2.0;

// How much of a world of blocks' sea is frozen over at `xz`, from 0 to 1 (WeatherMaps::ice_at): the lying grid's,
// blended between its cells, and past it the far ice's, past whose own edge as at its edge. The lying grid's is blended
// into the far ice's over its last cells, so a frozen sea goes on frozen with no line where the lying grid ends.
float seaIceAmount(float2 xz)
{
    uint side;
    float cell;
    float2 corner;
    uint start;
    uint* maps = buffers()->weatherMaps;
    float far = -1.0;
    if (weatherGrid(3, side, cell, corner, start))
    {
        float2 at = (xz - corner) / cell;
        float2 low = floor(at - 0.5);
        float2 part = at - 0.5 - low;
        float ice[4];
        for (uint n = 0; n < 4; n++)
        {
            // Kept within the grid, so past its edge it is as at its edge.
            int2 c = clamp(int2(low) + int2(n & 1, n >> 1), 0, int(side) - 1);
            ice[n] = asfloat(maps[start + uint(c.y) * side + uint(c.x)]);
        }
        far = saturate(lerp(lerp(ice[0], ice[1], part.x), lerp(ice[2], ice[3], part.x), part.y));
    }
    if (!weatherGrid(0, side, cell, corner, start))
    {
        return max(far, 0.0);
    }
    float2 at = (xz - corner) / cell;
    if (any(at < 0.0) || any(at >= float(side)))
    {
        return max(far, 0.0);
    }
    float2 low = floor(at - 0.5);
    float2 part = at - 0.5 - low;
    float ice[4];
    for (uint n = 0; n < 4; n++)
    {
        int2 c = clamp(int2(low) + int2(n & 1, n >> 1), 0, int(side) - 1);
        ice[n] = float(maps[start + (uint(c.y) * side + uint(c.x)) * 3] >> 24) / 255.0;
    }
    float near = lerp(lerp(ice[0], ice[1], part.x), lerp(ice[2], ice[3], part.x), part.y);
    if (far < 0.0)
    {
        return near;
    }
    float inside = saturate(min(min(at.x, at.y), min(float(side) - at.x, float(side) - at.y)) / SEA_ICE_BLEND_CELLS);
    return lerp(far, near, inside);
}

// Whether the block of sea at `xz` is frozen over: where the sea is part frozen, floes a block or a few across, more
// of them the more of it is ice, and all of it frozen where it all is. `corner` is its world's corner along x and z.
bool seaFrozen(Frame* frame, float2 xz, float2 corner, float blockSize)
{
    float ice = seaIceAmount(xz);
    if (ice <= 0.0)
    {
        return false;
    }
    int2 block = int2(floor((xz - corner) / blockSize));
    float2 level = levelXZ(frame, xz, 4096.0);
    float noise = 0.6 * seaNoise(level / 6.0 + 311.0) + 0.4 * seaGrain(block + 911);
    return ice > noise * 0.85 + 0.1;
}

// Breakers on a shore: where a rough sea is a few metres deep or less, lines of white water that run in to the shore
// a swell's beat apart, the water drawn down before each as it rises and foam left behind it, and the shore's edge
// washed white as each comes in. One breaker to every BREAKER_DEPTH metres of depth, so a gentle beach has them far
// apart and a steep shore close together; the depth is smoothed over a few cells, as a floor of blocks rises in
// steps. A breaker's face is white whatever the sea's patches: `crest` is more than 1 there.
static const float BREAKER_DEPTH = 2.0;

void seaBreakers(Frame* frame, float2 xz, float depth, float rough, inout float crest, inout float sunk)
{
    float reach = 1.6 * max(1.0, 0.8 * frame->sea.height * rough + 0.6);
    if (rough <= 0.0 || depth >= reach)
    {
        return;
    }
    float e = 4.0;
    float smoothed = (4.0 * depth + seaFloorDepth(xz + float2(e, 0.0)) + seaFloorDepth(xz - float2(e, 0.0))
        + seaFloorDepth(xz + float2(0.0, e)) + seaFloorDepth(xz - float2(0.0, e))) / 8.0;
    // They come in at the pace of the swell's longest wave, bent about along the shore.
    float beat = frame->sea.waves[0].z / (2.0 * PI);
    float bend = seaNoise(levelXZ(frame, xz, 4096.0) / 23.0) * 0.6;
    float b = frac(smoothed / BREAKER_DEPTH + beat + bend);
    float zone = rough * smoothstep(reach, reach * 0.5, depth);
    float face = smoothstep(0.78, 0.92, b) * (1.0 - smoothstep(0.95, 1.0, b));
    float left = 1.0 - smoothstep(0.0, 0.25, b);
    crest = max(crest, zone * max(face * 2.0, left * 1.1));
    sunk += zone * smoothstep(0.45, 0.8, b) * (1.0 - smoothstep(0.8, 0.92, b)) * min(depth, frame->sea.height) * 0.5;
    float wash = rough * (1.0 - smoothstep(0.1, 0.6, depth)) * (0.5 + 0.5 * cos((beat + bend) * 2.0 * PI));
    crest = max(crest, wash * 1.2);
}

// How far under its faces the sea stands at `xz`, in metres (src/sea.rs): nothing at a swell's crest, and in a
// trough as much as the sea is rough there; drawn down into a whirlpool's funnel besides. `crest` is how near a
// crest it is, from 0 to 1, and `rough` how rough the sea is there.
float seaSunk(Frame* frame, float2 xz, out float crest, out float rough)
{
    // Ice holds the sea still under it (src/weather_maps.rs).
    rough = seaRough(frame, xz) * (1.0 - seaIceAmount(xz));
    float2 at = levelXZ(frame, xz, 4096.0);
    float swell = 0.0;
    for (uint i = 0; i < SEA_WAVES; i++)
    {
        float4 wave = frame->sea.waves[i];
        float phase = dot(at, wave.xy) - wave.z;
        // Peaked at its crest and round in its trough, as a wave near breaking is.
        swell += wave.w * lerp(0.5 + 0.5 * cos(phase), 1.0 - abs(sin(phase * 0.5)), 0.6);
    }
    // The swell of paired waves seldom stands at its highest: its crests are where it is higher than all but a
    // few hundredths of the sea (SeaSampler::sunk).
    crest = saturate((swell - 0.12) / 0.65);
    float sunk = frame->sea.height * rough * (1.0 - crest);
    // In the shallows the swell calms, never drawing the water down to the floor, and breaks on the shore.
    float depth = seaFloorDepth(xz);
    if (depth < WEATHER_FLOOR_REACH)
    {
        sunk *= smoothstep(0.0, 2.0 * frame->sea.height + 0.5, depth);
        seaBreakers(frame, xz, depth, rough, crest, sunk);
        sunk = min(sunk, depth * 0.6);
    }
    for (uint j = 0; j < frame->sea.whirlpools; j++)
    {
        float4 pool = frame->sea.pools[j];
        float2 from = xz - pool.xy;
        float far = length(from) / pool.z;
        if (far < 1.0)
        {
            float into = 1.0 - far;
            // Arms that wind in to its middle, turning.
            float arms = sin(atan2(from.y, from.x) * 3.0 + 7.0 * log(max(far, 0.02)) + frame->sea.spin);
            float funnel = pool.w * into * into * (0.4 + 0.6 * into);
            sunk = lerp(sunk, 0.0, smoothstep(0.0, 0.5, into)) + funnel + 0.1 * pool.w * into * (0.5 + 0.5 * arms) * smoothstep(0.0, 0.2, far);
            // Its arms are white water.
            crest = lerp(crest, smoothstep(0.2, 0.9, arms) * smoothstep(0.02, 0.15, far), smoothstep(0.0, 0.3, into));
            rough = max(rough, smoothstep(0.0, 0.35, into));
        }
    }
    return sunk;
}

// The most columns of a rough sea a ray is walked across, and the most steps of a smooth one.
static const int SEA_COLUMNS = 40;
static const int SEA_STEPS_SMOOTH = 28;

// Where a ray going down into a world of blocks' sea from `from` on its faces, along `ray`, meets the water: the
// sea is columns `sea.column` wide, in the world's own grid, each standing a whole number of `sea.step`s under the
// faces, as sunk as its middle is; the ray is walked across them to the first one's top, or the side of the next.
// Smooth, with no columns, it is marched down to the swell's own surface. Gives the place, the way the water faces
// there, and how near a crest and how rough the sea is; false where the sea is calm and nothing moved.
bool blockSwell(Frame* frame, BlockWorld world, float3 from, float3 ray, out float3 at, out float3 facing, out float crest, out float rough)
{
    at = from;
    facing = float3(0.0, 1.0, 0.0);
    float down = max(-ray.y, 1e-4);
    float column = frame->sea.column * world.blockSize;
    float stepHigh = frame->sea.step * world.blockSize;
    if (column <= 0.0)
    {
        // Smooth: down along the ray until it is under the swell, then back to where it crossed.
        float deepest = frame->sea.height;
        for (uint j = 0; j < frame->sea.whirlpools; j++)
        {
            deepest = max(deepest, frame->sea.height + frame->sea.pools[j].w * 1.2);
        }
        float reach = min(deepest / down, 60.0);
        float before = 0.0;
        float t = 0.0;
        bool under = false;
        for (int i = 1; i <= SEA_STEPS_SMOOTH; i++)
        {
            t = reach * float(i) / float(SEA_STEPS_SMOOTH);
            float3 p = from + ray * t;
            if (down * t >= seaSunk(frame, p.xz, crest, rough))
            {
                under = true;
                break;
            }
            before = t;
        }
        if (!under)
        {
            before = t;
        }
        for (int i = 0; i < 5 && under; i++)
        {
            float middle = 0.5 * (before + t);
            float3 p = from + ray * middle;
            if (down * middle >= seaSunk(frame, p.xz, crest, rough))
            {
                t = middle;
            }
            else
            {
                before = middle;
            }
        }
        at = from + ray * t;
        float e = 0.35;
        float c, r;
        float here = seaSunk(frame, at.xz, crest, rough);
        float dx = seaSunk(frame, at.xz + float2(e, 0.0), c, r) - here;
        float dz = seaSunk(frame, at.xz + float2(0.0, e), c, r) - here;
        facing = normalize(float3(dx, e, dz));
        return rough > 0.0 || here > 0.0;
    }
    float2 grid = (from.xz - world.corner.xz) / column;
    int2 cell = int2(floor(grid));
    int2 way = int2(ray.x > 0.0 ? 1 : -1, ray.z > 0.0 ? 1 : -1);
    float2 along = float2(abs(ray.x) > 1e-6 ? ray.x : 1e-6, abs(ray.z) > 1e-6 ? ray.z : 1e-6);
    float2 each = abs(column / along);
    float2 next = (float2(cell + max(way, 0)) - grid) * column / along;
    float entered = 0.0;
    float3 side = facing;
    for (int i = 0; i < SEA_COLUMNS; i++)
    {
        float2 middle = world.corner.xz + (float2(cell) + 0.5) * column;
        float sunk = seaSunk(frame, middle, crest, rough);
        sunk = round(sunk / stepHigh) * stepHigh;
        if (down * entered > sunk + 1e-4)
        {
            // It came in under this column's top: it meets its side.
            at = from + ray * entered;
            facing = side;
            return true;
        }
        float leaves = min(next.x, next.y);
        if (down * leaves >= sunk || i == SEA_COLUMNS - 1)
        {
            at = from + ray * (sunk / down);
            return sunk > 0.0 || rough > 0.0;
        }
        entered = leaves;
        if (next.x < next.y)
        {
            cell.x += way.x;
            next.x += each.x;
            side = float3(-float(way.x), 0.0, 0.0);
        }
        else
        {
            cell.y += way.y;
            next.y += each.y;
            side = float3(0.0, 0.0, -float(way.y));
        }
    }
    return false;
}

// Whether a world of blocks' sea is drawn rough anywhere this frame: as blockWaterFragment asks before it walks into
// the swell.
bool blockSeaMoves(Frame* frame)
{
    bool weather = frame->sea.storms + frame->sea.whirlpools > 0 || frame->sea.everywhere > 0.0;
    return frame->sea.look != SEA_FLAT && weather;
}

// How far under its faces a world of blocks' sea stands at `xz`, as drawn: its column's, in whole steps, where it is
// columns (blockSwell). `corner` is its world's corner along x and z.
float blockSeaSunk(Frame* frame, float2 xz, float2 corner, float blockSize)
{
    float column = frame->sea.column * blockSize;
    float2 middle = column > 0.0 ? corner + (floor((xz - corner) / column) + 0.5) * column : xz;
    float crest, rough;
    float sunk = seaSunk(frame, middle, crest, rough);
    float stepHigh = frame->sea.step * blockSize;
    return column > 0.0 && stepHigh > 0.0 ? round(sunk / stepHigh) * stepHigh : sunk;
}

// The most columns a view from in a sea of blocks is walked across, and the most steps of a smooth one.
static const int SEA_INSIDE_COLUMNS = 160;
static const int SEA_INSIDE_STEPS = 64;

// Where a view starting at `from`, `below` metres under a world of blocks' sea's faces, first crosses its swell, no
// farther along `ray` than `reach`: from the air into the water where it starts over the water there, as in a trough
// or a whirlpool's funnel, or out of the water into the air where it starts in it (`under`). It goes up no higher than
// the faces, where a view from the water meets them. Columns and steps as blockSwell's, walked across from `from`;
// smooth, marched along. Gives the place, the way the water faces there, out of it, and how near a crest and how rough
// the sea is; false where the view crosses nothing.
bool seaCrossing(
    Frame* frame,
    float2 corner,
    float blockSize,
    float3 from,
    float below,
    float3 ray,
    float reach,
    out float3 at,
    out float3 facing,
    out float crest,
    out float rough,
    out bool under)
{
    at = from;
    facing = float3(0.0, 1.0, 0.0);
    crest = 0.0;
    rough = 0.0;
    under = below >= blockSeaSunk(frame, from.xz, corner, blockSize);
    // Up as far as the faces at most; and from the water, nowhere the swell can reach until it is that high.
    float toFaces = ray.y > 1e-5 ? below / ray.y : 1e9;
    reach = min(reach, toFaces);
    float deepest = frame->sea.height;
    for (uint j = 0; j < frame->sea.whirlpools; j++)
    {
        deepest = max(deepest, frame->sea.height + frame->sea.pools[j].w * 1.2);
    }
    float start = under && ray.y > 1e-5 ? max((below - deepest) / ray.y, 0.0) : 0.0;
    if (start >= reach)
    {
        start = reach;
    }
    float column = frame->sea.column * blockSize;
    float stepHigh = frame->sea.step * blockSize;
    if (column <= 0.0)
    {
        float before = start;
        float t = start;
        bool crossed = false;
        for (int i = 1; i <= SEA_INSIDE_STEPS; i++)
        {
            // The last step on the view's end itself, so a view from the water up to the faces meets them however
            // the steps round.
            t = i == SEA_INSIDE_STEPS ? reach : start + (reach - start) * float(i) / float(SEA_INSIDE_STEPS);
            float3 p = from + ray * t;
            if ((below - ray.y * t > seaSunk(frame, p.xz, crest, rough)) != under || (under && t >= toFaces))
            {
                crossed = true;
                break;
            }
            before = t;
        }
        if (!crossed)
        {
            return false;
        }
        for (int i = 0; i < 6; i++)
        {
            float middle = 0.5 * (before + t);
            float3 p = from + ray * middle;
            bool here = below - ray.y * middle > seaSunk(frame, p.xz, crest, rough);
            if (here != under)
            {
                t = middle;
            }
            else
            {
                before = middle;
            }
        }
        at = from + ray * t;
        float e = 0.35;
        float c, r;
        float level = seaSunk(frame, at.xz, crest, rough);
        float dx = seaSunk(frame, at.xz + float2(e, 0.0), c, r) - level;
        float dz = seaSunk(frame, at.xz + float2(0.0, e), c, r) - level;
        facing = normalize(float3(dx, e, dz));
        return true;
    }
    float3 begin = from + ray * start;
    float2 grid = (begin.xz - corner) / column;
    int2 cell = int2(floor(grid));
    int2 way = int2(ray.x > 0.0 ? 1 : -1, ray.z > 0.0 ? 1 : -1);
    float2 along = float2(abs(ray.x) > 1e-6 ? ray.x : 1e-6, abs(ray.z) > 1e-6 ? ray.z : 1e-6);
    float2 each = abs(column / along);
    float2 next = start + (float2(cell + max(way, 0)) - grid) * column / along;
    float entered = start;
    float3 side = facing;
    for (int i = 0; i < SEA_INSIDE_COLUMNS; i++)
    {
        float2 middle = corner + (float2(cell) + 0.5) * column;
        float sunk = seaSunk(frame, middle, crest, rough);
        sunk = round(sunk / stepHigh) * stepHigh;
        float leaves = min(min(next.x, next.y), reach);
        float deepIn = below - ray.y * entered;
        float deepOut = below - ray.y * leaves;
        if (i > 0 && (deepIn > sunk) != under)
        {
            // Into this column through its side: into its water from over the last one's, or out of the last one's
            // water past its top.
            at = from + ray * entered;
            facing = under ? -side : side;
            return true;
        }
        if (under ? (ray.y > 0.0 && deepOut <= sunk) : (ray.y < 0.0 && deepOut > sunk))
        {
            // Through this column's top.
            at = from + ray * ((below - sunk) / ray.y);
            facing = float3(0.0, 1.0, 0.0);
            return true;
        }
        if (leaves >= reach)
        {
            // As far as the view goes. A view from the water that ends at the faces meets them: rounding can leave
            // it a hair under them, and tested as above, those views missed them and showed the sky through the
            // water, in rings round the point overhead.
            break;
        }
        entered = leaves;
        if (next.x < next.y)
        {
            cell.x += way.x;
            next.x += each.x;
            side = float3(-float(way.x), 0.0, 0.0);
        }
        else
        {
            cell.y += way.y;
            next.y += each.y;
            side = float3(0.0, 0.0, -float(way.y));
        }
    }
    // Up to the faces, or too far to walk: from the water, its faces as they stand.
    if (under && toFaces < 1e8 && toFaces <= reach)
    {
        at = from + ray * toFaces;
        facing = float3(0.0, 1.0, 0.0);
        return true;
    }
    return false;
}

// ---------------------------------------------------------------- Water blocks

// What water drawn from a world of blocks is to keptDry: no body of its own, kept out of Dry Areas as the sea is.
static const uint BLOCK_WATER = 0xFFFFFFFE;

// A face of a world of blocks' water (src/blocks.rs, voxear_terrain::blocks::mesh): where it is, the way it faces out
// of the water, and the world's number in the view and the surface its water is drawn with.
struct BlockWaterOut
{
    float4 position : SV_Position;
    float3 world : POSITION;
    float3 normal : NORMAL;
    float4 currentClip : CURRENT_CLIP;
    float4 previousClip : PREVIOUS_CLIP;
    nointerpolation uint2 water : WATER;
    // How it flows along x and z, in metres a second, its ripples carried with it.
    nointerpolation float2 flow : FLOW;
    // Whether it is a side of falling water, and the sides of it, a still top, that a fall lands beside: a bit
    // each, +x, -x, +z and -z.
    nointerpolation float2 fall : FALL;
    // How many blocks its water has fallen here, a side of falling water.
    float fallen : FALLEN;
    // Its block's sky light and block light, each from 0 to 1, in a world lit by the light kept for its blocks
    // (blockCornerLight in block_quads.slang).
    nointerpolation float2 lit : BLOCK_LIGHT;
    // How churned it is below a Voxel Volume's waterfall, from 0 to 1.
    float churn : CHURN;
};

// How fast water running out sideways from what feeds it flows, and a river's current, in metres a second
// (voxear_terrain::blocks::RUNNING_SPEED, flow::RIVER_SPEED).
static const float BLOCK_RUNNING = 1.2;
static const float BLOCK_RIVER = 1.5;

// How long its ripples drift before they start over, in seconds: so they are never read far from where they began.
static const float BLOCK_DRIFT_PERIOD = 900.0;

// How the water of a quad flows (voxear_terrain::blocks::mesh::water_current): along its current, of a river's top,
// which keeps which of eight ways round from +x towards +z it flows, one more than its number, where a shape keeps how
// far its lower corners are raised; away from what feeds water running out sideways.
float2 blockWaterFlow(uint2 quad, uint up)
{
    uint facing = (quad.x >> 25) & 7;
    uint way = (quad.y >> 12) & 15;
    if (facing == 2 && way > 0 && (up == 7 || up == 2))
    {
        float turn = float(way - 1) * (3.14159265 / 4.0);
        return float2(cos(turn), sin(turn)) * BLOCK_RIVER;
    }
    if (up < 6)
    {
        uint axis = up / 2;
        float away = (up & 1) == 0 ? -BLOCK_RUNNING : BLOCK_RUNNING;
        return axis == 0 ? float2(away, 0.0) : (axis == 2 ? float2(0.0, away) : float2(0.0, 0.0));
    }
    return float2(0.0, 0.0);
}

// A corner of a face of the water of the world push.level names (its number and one): six to a quad, its quads one
// after another in the world's pool from push.output on. Flowing water stands lower than its block: a quad of it keeps
// the way up from it (a facing, 7 for none) in the top bits of its first word, and in place of its corners' shading how
// far its corners on its block's lower side along that way are raised and those on its upper side lowered, in
// sixteenths of a block (voxear_terrain::blocks::mesh::water_shape). A world drawn smooth keeps its water's surface as
// triangles' corners, as it keeps its ground (voxear_terrain::blocks::smooth).
[shader("vertex")]
BlockWaterOut blockWaterVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    BlockWorld world = buffers()->blockWorlds[push.level - 1];
    // Drawn smooth, its water is triangles' corners, as its ground is.
    bool smooth = (world.flags & BLOCKS_SMOOTH) != 0;
    BlockPoint b = smooth ? smoothPoint(world, vertexId) : cubePoint(world, vertexId);
    uint2 quad = world.quads[push.output + vertexId / 6];
    uint up = smooth ? 7 : (quad.x >> 28) & 7;
    if (up < 6)
    {
        uint axis = up / 2;
        float toward = (up & 1) == 0 ? 1.0 : -1.0;
        int4 chunk = world.origins[quad.y >> 16];
        float blockSize = world.blockSize * float(1u << uint(chunk.w));
        float3 local = (b.world - world.corner) / blockSize - float3(chunk.xyz * 32);
        uint3 block = uint3(quad.x & 31, (quad.x >> 5) & 31, (quad.x >> 10) & 31);
        float lower = float(block[axis]) + (toward > 0.0 ? 0.0 : 1.0);
        float raised = float((quad.y >> 12) & 15) / 16.0;
        // A top's last bit says whether a fall churns it (voxear_terrain::blocks::mesh::water_foam); it is lowered an
        // even number of sixteenths.
        uint keeps = ((quad.x >> 25) & 7) == 2 ? 14u : 15u;
        float lowered = float((quad.y >> 8) & keeps) / 16.0;
        local[axis] += abs(local[axis] - lower) < 0.5 ? toward * raised : -toward * lowered;
        b.world = world.corner + (float3(chunk.xyz * 32) + local) * blockSize;
    }
    float4 at = float4(b.world, 1.0);
    BlockWaterOut o;
    o.position = transform(frame->viewProj, at);
    o.world = b.world;
    o.normal = b.normal;
    o.currentClip = transform(frame->unjitteredViewProj, at);
    o.previousClip = transform(frame->prevViewProj, at);
    o.water = uint2(push.level - 1, b.surface & 0xFF);
    o.flow = smooth ? float2(0.0, 0.0) : blockWaterFlow(quad, up);
    // A full block's quad has no shape to keep, so a side of falling water keeps there how far it has fallen at its
    // top, and one, and a still top the sides a fall lands beside (voxear_terrain::blocks::mesh::water_fall,
    // water_foam).
    uint facing = (quad.x >> 25) & 7;
    bool whole = !smooth && up == 7;
    uint kept = (quad.y >> 12) & 15;
    bool falling = whole && facing != 2 && facing != 3 && kept > 0;
    // A top standing lower than its block that a fall lands beside keeps no sides, only that it is churned: 16.
    bool churned = !smooth && up < 6 && facing == 2 && ((quad.y >> 8) & 1) != 0;
    o.fall = float2(falling ? 1.0 : 0.0, whole && facing == 2 ? float((quad.y >> 8) & 15) : (churned ? 16.0 : 0.0));
    o.fallen = 0.0;
    o.lit = b.lit;
    o.churn = 0.0;
    if (smooth)
    {
        // Drawn smooth, a corner keeps, where water has no sides or bottom of its own to name, how far its water has
        // fallen and one, and how churned it is by a fall landing (voxear_terrain::blocks::smooth::fall_at). A fall's
        // side is steep; its streaks run down it a block further at each block down, as a block's do.
        uint2 second = world.quads[blockRun() + vertexId * 2 + 1];
        uint fallen = (second.y >> 8) & 0xFF;
        o.fall.x = fallen > 0 && abs(b.normal.y) < 0.8 ? 1.0 : 0.0;
        o.fallen = max(float(fallen) - 1.0, 0.0);
        o.churn = float(second.x >> 24) / 15.0 * 0.9;
    }
    if (falling)
    {
        // A block further at each block down the quad from its top.
        float top = b.world.y;
        for (uint corner = 0; corner < 6; corner++)
        {
            top = max(top, cubePoint(world, (vertexId / 6) * 6 + corner).world.y);
        }
        int4 chunk = world.origins[quad.y >> 16];
        float blockSize = world.blockSize * float(1u << uint(chunk.w));
        o.fallen = float(kept) - 1.0 + (top - b.world.y) / blockSize;
    }
    return o;
}

// How fast the streaks of falling water run down its side, in metres a second, and how many blocks down it is as
// broken up as it gets.
static const float BLOCK_FALL_SPEED = 5.5;
static const float BLOCK_FALL_BROKEN = 7.0;

// Falling water at `at` on a side facing `face`, having fallen `fallen` blocks. In x, how white it is, from 0, clear
// water, to 1: threads of white long down the fall and thin across it, running down it, few and fine at its top,
// where it is still a sheet, and most of it lower down, where it has broken up, with flecks torn off it falling
// faster. In y, how pale its body is with the air in it, more the further it has fallen.
float2 blockFallWhite(Frame* frame, float3 at, float3 face, float fallen)
{
    // Across the fall: along the side, whichever way it faces. Read from the level's middle, so the streaks stay
    // where they are as the world's middle moves.
    float3 level = levelPosition(frame, at, 4096.0);
    float across = abs(face.x) > 0.5 ? level.z : level.x;
    float run = fmod(frame->time, BLOCK_DRIFT_PERIOD) * BLOCK_FALL_SPEED;
    float broken = saturate(fallen / BLOCK_FALL_BROKEN);
    broken = broken * broken * (3.0 - 2.0 * broken);
    // Broad sheets that tear, threads within them, and a ragged edge to both.
    float sheets = lavaNoise(float2(across * 2.3, (level.y + run) * 0.16));
    float threads = lavaNoise(float2(across * 9.0 + 31.0, (level.y + run * 1.35) * 0.3));
    float ragged = lavaNoise(float2(across * 4.5 + 7.0, (level.y + run * 0.8) * 1.1 + 13.0));
    float streaks = sheets * 0.45 + threads * 0.4 + ragged * 0.15;
    float cover = lerp(0.3, 0.68, broken);
    float white = smoothstep(1.0 - cover, 1.0 - cover + 0.2, streaks);
    // Flecks torn off where it has broken up, falling faster than the sheet.
    float flecks = lavaNoise(float2(across * 17.0 + 3.0, (level.y + run * 2.2) * 1.6));
    white = max(white, smoothstep(0.78, 0.9, flecks) * broken * 0.9);
    return float2(white * lerp(0.7, 1.0, broken), 0.12 + 0.3 * broken);
}

// How far from the camera the view leaves a world of blocks' water: at each pixel, of its faces turned away from the
// camera and in front of what stands behind them, the farthest (the pass keeps the greatest), none drawn where there
// is none.
[shader("fragment")]
float blockWaterExitFragment(BlockWaterOut input) : SV_Target0
{
    float3 camera = eyeFor(push.frame, input.world);
    if (dot(camera - input.world, input.normal) > 0.0)
    {
        discard;
    }
    return length(input.world - camera);
}

// A world of blocks' water's colours, from its kind's, the base colour of the material its surface is drawn with,
// linear: that colour as its Deep; the light through its ripples a paler one; and what a metre of it takes, more of
// the colours it has least of, as clear water takes red first.
struct BlockWaterLook
{
    float3 deep;
    float3 scatter;
    float3 absorb;
};

BlockWaterLook blockWaterLook(BlockWorld world, uint surface)
{
    uint material = world.surfaceCount > 0 ? world.surfaces[min(surface, world.surfaceCount - 1)].material : world.material;
    float3 color = max(buffers()->materials[material].baseColor.rgb, 0.0);
    // A look pack's colour for all such water takes the place of the block's own.
    float4 worn = push.frame->ocean.blockWater;
    color = lerp(color, worn.rgb, worn.a);
    float3 own = color / max(max(max(color.r, color.g), color.b), 1e-3);
    BlockWaterLook look;
    look.deep = color;
    look.scatter = 0.75 * sqrt(color);
    look.absorb = -log(lerp(1.0, own, 0.55)) + 0.05;
    return look;
}

// A frozen sea's top where the view meets it, at `input`'s face: ice a block at a time, pale and a little different
// block to block, cracked along some blocks' edges, and white where snow lies on it; from `below`, its underside, dim
// with the little light that comes through.
FragmentOut blockIceLit(Frame* frame, BlockWaterOut input, float2 corner, float blockSize, bool below)
{
    float3 at = input.world;
    float3 v = towardsEye(frame, at);
    int2 block = int2(floor((at.xz - corner) / blockSize));
    float2 level = levelXZ(frame, at.xz, 4096.0);
    float3 albedo = lerp(float3(0.58, 0.72, 0.83), float3(0.85, 0.9, 0.95), seaNoise(level / 9.0 + 77.0));
    albedo *= 0.9 + 0.1 * seaGrain(block + 4111);
    float2 within = frac((at.xz - corner) / blockSize);
    float edge = min(min(within.x, 1.0 - within.x), min(within.y, 1.0 - within.y));
    float crack = (1.0 - smoothstep(0.0, 0.05, edge)) * step(0.55, seaGrain(block * 3 + 5));
    albedo *= 1.0 - 0.3 * crack;
    float4 lying = lyingAt(at);
    float snow = below ? 0.0 : saturate(lying.y * 1.4) * lying.w;
    albedo = lerp(albedo, float3(0.86, 0.88, 0.91), snow);
    float3 n = float3(0.0, below ? -1.0 : 1.0, 0.0);
    float3 l = -frame->sunDirection;
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float shadow = (sunShadow(frame, at, float3(0.0, 1.0, 0.0)) * voxelSunLit(at));
    Surface s;
    s.normal = n;
    s.view = v;
    s.roughness = lerp(0.22, 0.6, snow);
    s.diffuse = 0.0;
    s.f0 = 0.02;
    float3 ambient = ambientLight(frame, at, s, sunLight, atmosphere);
    float3 color = below ? albedo * (ambient * 0.3 + sunLight * shadow * saturate(l.y) * 0.08 / PI)
                         : albedo * (ambient + sunLight * shadow * saturate(dot(n, l)) / PI) + shade(s, l, sunLight) * shadow * (1.0 - snow);
    float2 pixel = input.position.xy;
    if (atmosphere && !below)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), eyeDistance(frame, at));
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), at, color);
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// A world of blocks' water seen through one of its faces. From the air: its top as a Pool's still water, its ripples
// showing the sky and what stands round it, what lies under it bent and dimmed by as much water as the view goes
// through, as far as the ground behind it or where the view leaves the water, and a line of foam where it meets the
// ground; its sides and bottom the same, flat. From in it, its top's underside as from under the sea; its other faces
// show what is past them.
[shader("fragment")]
FragmentOut blockWaterFragment(BlockWaterOut input)
{
    Frame* frame = push.frame;
    if (keptDry(frame, input.world, BLOCK_WATER))
    {
        discard;
    }
    BlockWorld world = buffers()->blockWorlds[input.water.x];
    BlockWaterLook look = blockWaterLook(world, input.water.y);
    float3 v = towardsEye(frame, input.world);
    float3 face = normalize(input.normal);
    // A rough sea stands under its top faces by as much as its swell has sunk it: where the view meets it.
    float3 at = input.world;
    float crest = 0.0;
    float rough = 0.0;
    bool swollen = false;
    bool sea = abs(input.world.y - world.corner.y - world.seaTop) < 0.02 * world.blockSize || world.seaTop < -1.0e8;
    if (face.y > 0.5 && sea && seaFrozen(frame, input.world.xz, world.corner.xz, world.blockSize))
    {
        return blockIceLit(frame, input, world.corner.xz, world.blockSize, v.y < 0.0);
    }
    if (face.y > 0.5 && sea && blockSeaMoves(frame))
    {
        if (v.y < 0.0 && blockSeaAround(frame) >= 0)
        {
            // From under them, the view from the camera is blockSeaInsideFragment's.
            discard;
        }
        if (v.y > 0.0)
        {
            swollen = blockSwell(frame, world, input.world, -v, at, face, crest, rough);
        }
    }
    bool below = dot(v, face) < 0.0;
    return blockWaterLit(frame, input, world.corner.xz, world.blockSize, look, sea, at, face, swollen, below);
}

// What a face of water drawn from no world of blocks has for its world: the water over a Voxel Volume's rivers.
static const uint NOT_BLOCK_WATER = 0xFFFFFFFFu;

// Byte `k` of `word` as a number from 0 to 1.
float voxelWaterByte(uint word, uint k)
{
    return float((word >> (8u * k)) & 255u) / 255.0;
}

// Four numbers at a square's corners, (0, 0), (1, 0), (0, 1) and (1, 1), read `at` across it.
float voxelWaterAcross(float4 v, float2 at)
{
    return lerp(lerp(v.x, v.y, at.x), lerp(v.z, v.w, at.x), at.y);
}

// A corner of a square of water over an endless Voxel Volume's rivers and lakes (buffers()->voxelWater, six corners a
// square), drawn as a world of blocks' water is: a still or flowing top, facing straight up so the squares' small
// slopes show no seams in what it reflects, churned below a waterfall.
[shader("vertex")]
BlockWaterOut voxelWaterVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    static const uint2 corners[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(1, 0), uint2(0, 1), uint2(1, 1) };
    VoxelWater square = buffers()->voxelWater[vertexId / 6];
    uint2 c = corners[vertexId % 6];
    uint k = c.y * 2 + c.x;
    float3 world = float3(square.corner.x + float(c.x) * square.size, square.heights[k], square.corner.y + float(c.y) * square.size);
    float4 at = float4(world, 1.0);
    BlockWaterOut o;
    o.position = transform(frame->viewProj, at);
    o.world = world;
    o.normal = float3(0.0, 1.0, 0.0);
    o.currentClip = transform(frame->unjitteredViewProj, at);
    o.previousClip = transform(frame->prevViewProj, at);
    o.water = uint2(NOT_BLOCK_WATER, 0);
    o.flow = square.flow;
    o.fall = 0.0;
    o.fallen = 0.0;
    o.lit = float2(1.0, 0.0);
    o.churn = voxelWaterByte(square.churn, k);
    return o;
}

// How many quads a side a square a Voxel Volume's waterfall pours over is drawn with, and how many sheets deep
// (FALL_QUADS and FALL_SHEETS in src/water.rs).
static const uint FALL_QUADS = 8;
static const uint FALL_SHEETS = 2;
// How far under its pool's top a waterfall plunges, in metres.
static const float FALL_PLUNGE = 0.4;

// A point of a Voxel Volume's waterfall: as a world of blocks' water's, with how much of it has water (dry where it
// is under half), how far along the fall it is from its lip, where it is across the fall, and which sheet it is.
struct VoxelFallOut
{
    float4 position : SV_Position;
    float3 world : POSITION;
    float3 normal : NORMAL;
    float4 currentClip : CURRENT_CLIP;
    float4 previousClip : PREVIOUS_CLIP;
    nointerpolation float2 flow : FLOW;
    float fallen : FALLEN;
    float wet : WET;
    float along : ALONG;
    float across : ACROSS;
    nointerpolation uint sheet : SHEET;
};

// Where the water of a Voxel Volume's waterfall is at `at` across square `square`, in sheet `sheet`, at time `time`:
// leaving the lip level and falling ever more steeply, as thrown water does, from the fall's top to its foot as the
// square's corners are along it; its front sheet with its back sheet behind it, nearer the cliff and further from it
// the lower it is; both swaying in and out, the more the lower. Its place, the way out from the cliff, how far along
// the fall it is, and how steeply it falls there (metres down a metre out).
float3 voxelFallPoint(VoxelWater square, float2 at, uint sheet, float time, out float2 out, out float along, out float steep)
{
    float4 alongs = float4(voxelWaterByte(square.along, 0), voxelWaterByte(square.along, 1), voxelWaterByte(square.along, 2), voxelWaterByte(square.along, 3));
    along = voxelWaterAcross(alongs, at);
    float2 change = float2(lerp(alongs.y - alongs.x, alongs.w - alongs.z, at.y), lerp(alongs.z - alongs.x, alongs.w - alongs.y, at.x)) / square.size;
    float rate = length(change);
    // The way out from the cliff, as its corners look, so neighbouring squares bend as one.
    uint looks = asuint(square.heights.w);
    float2 ways[4];
    for (uint k = 0; k < 4; k++)
    {
        float turn = voxelWaterByte(looks, k) * (255.0 / 256.0) * 6.2831853;
        ways[k] = float2(cos(turn), sin(turn));
    }
    float2 way = lerp(lerp(ways[0], ways[1], at.x), lerp(ways[2], ways[3], at.x), at.y);
    out = length(way) > 1e-3 ? normalize(way) : (rate > 1e-4 ? change / rate : float2(1.0, 0.0));
    float top = square.heights.x;
    // It plunges a little under its pool's top, so the pool meets it where it lands.
    float drop = square.heights.y + FALL_PLUNGE;
    float y = top - drop * along * along;
    steep = 2.0 * drop * along * rate;
    float2 xz = square.corner + at * square.size;
    float across = dot(xz, float2(-out.y, out.x));
    if (sheet == 1)
    {
        xz -= out * (0.2 + 0.35 * along);
    }
    float sway = (seaNoise(float2(across * 0.9 + float(sheet) * 7.3, y * 0.35 + time * 1.7)) - 0.5) * (0.06 + 0.5 * along * along);
    xz += out * sway;
    return float3(xz.x, y, xz.y);
}

// A corner of a quad of a Voxel Volume's waterfall: each square it pours over (buffers()->voxelWater from push.list
// on) FALL_QUADS quads a side, in each of its sheets.
[shader("vertex")]
VoxelFallOut voxelFallVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    static const uint2 corners[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(1, 0), uint2(0, 1), uint2(1, 1) };
    uint each = FALL_QUADS * FALL_QUADS * 6;
    VoxelWater square = buffers()->voxelWater[push.list + vertexId / (each * FALL_SHEETS)];
    uint rest = vertexId % (each * FALL_SHEETS);
    uint sheet = rest / each;
    uint quad = (rest % each) / 6;
    float2 at = (float2(quad % FALL_QUADS, quad / FALL_QUADS) + float2(corners[rest % 6])) / float(FALL_QUADS);
    float2 out;
    float along;
    float steep;
    float3 world = voxelFallPoint(square, at, sheet, frame->time, out, along, steep);
    float2 outBefore;
    float alongBefore;
    float steepBefore;
    float3 before = voxelFallPoint(square, at, sheet, frame->time - frame->deltaTime, outBefore, alongBefore, steepBefore);
    float4 wets = float4(square.wet & 1u, (square.wet >> 1) & 1u, (square.wet >> 2) & 1u, (square.wet >> 3) & 1u);
    VoxelFallOut o;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.normal = normalize(float3(out.x * steep, 1.0, out.y * steep));
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(before, 1.0));
    o.flow = out * square.heights.z;
    o.fallen = square.heights.x - world.y;
    o.wet = voxelWaterAcross(wets, at);
    o.along = along;
    o.across = dot(world.xz, float2(-out.y, out.x));
    o.sheet = sheet;
    return o;
}

// A Voxel Volume's waterfall where the view meets it: lit as a world of blocks' falling water is where it falls
// steeply, as its flowing top where it leaves the lip. Its sides ragged where the river's water ends; its front sheet
// torn into strands lower down, so its back sheet shows between them.
[shader("fragment")]
FragmentOut voxelFallFragment(VoxelFallOut input)
{
    Frame* frame = push.frame;
    float ragged = seaNoise(float2(input.across * 3.1, input.world.y * 1.7 + frame->time * 5.0));
    if (input.wet < 0.35 + 0.3 * ragged)
    {
        discard;
    }
    if (input.sheet == 0 && input.along > 0.35)
    {
        float strands = seaNoise(float2(input.across * 2.3, input.world.y * 0.45 + frame->time * 4.5));
        if (strands < 0.45 * smoothstep(0.35, 1.0, input.along))
        {
            discard;
        }
    }
    if (keptDry(frame, input.world, BLOCK_WATER))
    {
        discard;
    }
    float3 face = normalize(input.normal);
    BlockWaterOut w;
    w.position = input.position;
    w.world = input.world;
    w.normal = face;
    w.currentClip = input.currentClip;
    w.previousClip = input.previousClip;
    w.water = uint2(NOT_BLOCK_WATER, 0);
    w.flow = input.flow;
    w.fall = float2(face.y < 0.7 ? 1.0 : 0.0, 0.0);
    w.fallen = input.fallen;
    w.lit = float2(1.0, 0.0);
    w.churn = 0.0;
    float3 v = towardsEye(frame, input.world);
    bool below = dot(v, face) < 0.0;
    return blockWaterLit(frame, w, float2(0.0, 0.0), 1.0, voxelWaterLook(), false, input.world, below ? -face : face, false, false);
}

// ---------------------------------------------------------------- Voxels thrown over a waterfall's lip

// A piece of a Voxel Volume's waterfall's lip (src/voxel_volume/rivers.rs, GpuVoxelLip): where it runs along X and Z,
// how high the fall's top is, how far it falls, how fast its water leaves the lip, how large a voxel is, and which way
// out from the cliff it falls.
struct VoxelLip
{
    float2 a;
    float2 b;
    float top;
    float drop;
    float speed;
    float voxel;
    float2 out;
    float2 pad;
};

// How many voxels of water each piece of lip throws (LIP_DROPS in src/water.rs); how long one splashes about at the
// foot after it lands, in seconds; and how far under its pool's top a voxel falls before it is gone.
static const uint LIP_DROPS = 1536;
static const float DROP_SPLASH = 0.7;
static const float DROP_UNDER = 0.4;
static const float DROP_GRAVITY = 9.81;

// A number from 0 to 1 for drop `i`, its `k`th.
float dropRandom(uint i, uint k)
{
    uint h = i * 747796405u + k * 2891336453u + 1013904223u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return float(h & 0xFFFFFFu) / 16777216.0;
}

// Where voxel `i` thrown over lip `lip` is at time `time`, and how fast it moves, in metres a second: none where it
// is in no air to be seen. Each leaves the lip at its own moment, at its own place along it and a little back from its
// front, as fast as the lip says give or take a fifth, drifting a little sideways; it falls as thrown water does, so
// the faster ones fly further out and the sheet spreads and breaks up as it falls. Where it lands, about half bounce
// back up a little as spray; the rest are gone into the pool. Then it leaves the lip again.
float3 dropAt(VoxelLip lip, uint i, float time, out float speed, out bool shown)
{
    float fall = sqrt(2.0 * (lip.drop + DROP_UNDER) / DROP_GRAVITY);
    float period = fall + DROP_SPLASH;
    float t = frac(time / period + dropRandom(i, 0)) * period;
    float2 across = float2(-lip.out.y, lip.out.x);
    float2 start = lerp(lip.a, lip.b, dropRandom(i, 1) * 1.2 - 0.1) - lip.out * dropRandom(i, 2) * 0.15;
    float out = lip.speed * (0.8 + 0.4 * dropRandom(i, 3));
    float aside = (dropRandom(i, 4) - 0.5) * 0.5;
    shown = true;
    if (t < fall)
    {
        speed = length(float2(out, DROP_GRAVITY * t));
        float2 xz = start + lip.out * out * t + across * aside * t;
        return float3(xz.x, lip.top - 0.5 * DROP_GRAVITY * t * t, xz.y);
    }
    // Spray off the pool where it landed.
    float after = t - fall;
    float2 landed = start + lip.out * out * fall + across * aside * fall;
    float up = 1.0 + 2.5 * dropRandom(i, 5);
    float y = 0.5 * up * after - 0.5 * DROP_GRAVITY * after * after;
    shown = dropRandom(i, 6) < 0.5 && y > -0.05;
    speed = 8.0;
    float2 xz = landed + lip.out * (0.4 + 1.2 * dropRandom(i, 7)) * after + across * (dropRandom(i, 8) - 0.5) * 1.5 * after;
    return float3(xz.x, lip.top - lip.drop + y, xz.y);
}

struct VoxelDropOut
{
    float4 position : SV_Position;
    float3 world : POSITION;
    nointerpolation float3 normal : NORMAL;
    float4 currentClip : CURRENT_CLIP;
    float4 previousClip : PREVIOUS_CLIP;
    nointerpolation float white : WHITE;
};

// A corner of the cube of voxel of water `vertexId / 36` thrown over a piece of lip (buffers()->voxelWater from
// push.list on, read as VoxelLip): as large as the volume's voxels, half as large again as it breaks up into spray.
[shader("vertex")]
VoxelDropOut voxelDropVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    VoxelLip lip = ((VoxelLip*)buffers()->voxelWater)[push.list + vertexId / (36u * LIP_DROPS)];
    uint drop = vertexId / 36u;
    uint corner = vertexId % 36u;
    float speed;
    bool shown;
    float3 middle = dropAt(lip, drop, frame->time, speed, shown);
    float speedBefore;
    bool shownBefore;
    float3 before = dropAt(lip, drop, frame->time - frame->deltaTime, speedBefore, shownBefore);
    VoxelDropOut o;
    if (!shown)
    {
        o.position = float4(2.0, 2.0, 0.5, 1.0);
        o.world = 0.0;
        o.normal = float3(0.0, 1.0, 0.0);
        o.currentClip = o.position;
        o.previousClip = o.position;
        o.white = 0.0;
        return o;
    }
    // A cube's six faces, two triangles each: the face's axis and side, then the corner across it.
    uint face = corner / 6u;
    static const uint2 corners[6] = { uint2(0, 0), uint2(1, 0), uint2(0, 1), uint2(1, 0), uint2(1, 1), uint2(0, 1) };
    uint2 c = corners[corner % 6u];
    uint axis = face >> 1;
    float side = (face & 1u) == 0 ? 0.5 : -0.5;
    float3 normal = 0.0;
    normal[axis] = side * 2.0;
    float3 local = 0.0;
    local[axis] = side;
    local[(axis + 1) % 3] = float(c.x) - 0.5;
    local[(axis + 2) % 3] = float(c.y) - 0.5;
    // Whiter the faster it falls, each its own, some staying clear water longer.
    float white = smoothstep(2.0, 7.0, speed) * (0.55 + 0.45 * dropRandom(drop, 9));
    float size = lip.voxel * (1.0 + 0.5 * white);
    float3 world = middle + local * size;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.world = world;
    o.normal = normal;
    o.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    float3 last = (shownBefore && distance(before, middle) < 1.0) ? before + local * size : world;
    o.previousClip = transform(frame->prevViewProj, float4(last, 1.0));
    o.white = white;
    return o;
}

// A voxel of water thrown over a waterfall's lip, its colour by how fast it falls: the water's own green-blue as it
// leaves the lip, white as it speeds up and breaks into spray; lit by the sky and the sun, and the sun through it from
// behind.
[shader("fragment")]
FragmentOut voxelDropFragment(VoxelDropOut input)
{
    Frame* frame = push.frame;
    float3 n = normalize(input.normal);
    float3 l = -frame->sunDirection;
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float shadow = (sunShadow(frame, input.world, n) * voxelSunLit(input.world));
    float3 albedo = lerp(float3(0.1, 0.32, 0.32), float3(0.82, 0.88, 0.9), input.white);
    Surface s;
    s.normal = n;
    s.view = towardsEye(frame, input.world);
    s.roughness = 0.5;
    s.diffuse = albedo;
    s.f0 = float3(0.02);
    float3 ambient = ambientLight(frame, input.world, s, sunLight, atmosphere);
    float wrapped = saturate((dot(n, l) + 0.5) / 1.5) + 0.35 * saturate(-dot(n, l));
    float3 color = albedo * (ambient + sunLight * shadow * wrapped / PI);
    float2 pixel = input.position.xy;
    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), eyeDistance(frame, input.world));
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), input.world, color);
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    return o;
}

// The colours of the water over a Voxel Volume's rivers and lakes: a world of blocks' water block's own colour, a lake's
// green, as its look is made from it (blockWaterLook).
BlockWaterLook voxelWaterLook()
{
    float4 worn = push.frame->ocean.blockWater;
    float3 color = lerp(float3(0.04, 0.46, 0.33), worn.rgb, worn.a);
    float3 own = color / max(max(max(color.r, color.g), color.b), 1e-3);
    BlockWaterLook look;
    look.deep = color;
    look.scatter = 0.75 * sqrt(color);
    look.absorb = -log(lerp(1.0, own, 0.55)) + 0.05;
    return look;
}

// The water over a Voxel Volume's rivers and lakes where the view meets it, lit as a world of blocks' water is, the
// squares' grid starting at the square's own corner.
[shader("fragment")]
FragmentOut voxelWaterFragment(BlockWaterOut input, uint primitive : SV_PrimitiveID)
{
    Frame* frame = push.frame;
    if (keptDry(frame, input.world, BLOCK_WATER))
    {
        discard;
    }
    VoxelWater square = buffers()->voxelWater[primitive / 2];
    float3 v = towardsEye(frame, input.world);
    float3 face = normalize(input.normal);
    bool below = dot(v, face) < 0.0;
    return blockWaterLit(frame, input, square.corner, square.size, voxelWaterLook(), false, input.world, face, false, below);
}

// The camera's own world of blocks' water (waterSurface, water_bodies::block_water) where it is a rough sea and the
// camera is under the top of it: its place among the Pools; -1 where there is none.
int blockSeaAround(Frame* frame)
{
    if (!blockSeaMoves(frame))
    {
        return -1;
    }
    for (uint i = 0; i < frame->ocean.pools; i++)
    {
        WaterBody body = buffers()->waterBodies[i];
        if (body.kind == WATER_BLOCKS && body.shape == 0 && body.lava.w > 0.5)
        {
            return frame->cameraPosition.y < body.toWorld.c3.y ? int(i) : -1;
        }
    }
    return -1;
}

// A world of blocks' water where the view meets it at `at`, facing `face`, its world's corner along x and z at
// `corner` and its blocks `blockSize` across: from over it, its surface over what lies under it; from `below`, its
// underside. Where it is `swollen`, `at` is on its sea's swell under its faces, not on the face drawn.
FragmentOut blockWaterLit(
    Frame* frame,
    BlockWaterOut input,
    float2 corner,
    float blockSize,
    BlockWaterLook look,
    bool sea,
    float3 at,
    float3 face,
    bool swollen,
    bool below)
{
    float3 v = towardsEye(frame, input.world);
    bool level = abs(face.y) > 0.5;
    // Ripples on its top and its underside, as a Pool's with none of the sea's swell, carried along as it flows;
    // its sides stand still.
    float2 slope = 0.0;
    float variance = 0.0;
    float folded = 1.0;
    float3 moved = 0.0;
    // What has moved across it lately: its trails, in squares of a quarter of a block unless the project has them
    // smooth (water_trails.slang); only on its top.
    float footprint = trailFootprint(at.xz);
    Trail stirred = trailAt(frame, at.xz, footprint, blockSize);
    if (level)
    {
        float2 drifted = at.xz - input.flow * fmod(frame->time, BLOCK_DRIFT_PERIOD);
        addWaves(frame, drifted, 0.0, 1.0, slope, variance, folded, moved);
        slope += stirred.slope;
        variance += stirred.variance;
    }
    float3 n = normalize(float3(-slope.x, 0.0, -slope.y) * face.y + face);
    float slopes = sqrt(0.02 * 0.02 + 2.0 * variance);
    if (below)
    {
        if (face.y < 0.5)
        {
            discard;
        }
        WaterOut surface = nothing();
        surface.position = input.position;
        surface.world = input.world;
        surface.rest = input.world.xz;
        surface.currentClip = input.currentClip;
        surface.previousClip = input.previousClip;
        return fromBelow(frame, surface, n, v, look.deep, look.absorb, clamp(sqrt(slopes), 0.03, 1.0), slopes);
    }
    float3 l = -frame->sunDirection;
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float shadow = (sunShadow(frame, at, face) * voxelSunLit(at));
    // Lit by the light kept for its world's blocks (blockAmbient in shading.slang): the sky's light and what it
    // reflects of its surroundings as much as its sky light lets in, its blocks' light over them, and the sun as its
    // sky light lets it in, past its shadows in their place.
    // Water over a Voxel Volume's rivers is no world of blocks' and keeps no light of its own.
    bool kept = false;
    float4 worldGlow = 0.0;
    if (input.water.x != NOT_BLOCK_WATER)
    {
        BlockWorld world = buffers()->blockWorlds[input.water.x];
        kept = (world.flags & BLOCKS_LIT) != 0;
        worldGlow = world.glow;
    }
    float skyShare = kept ? blockSkyShare(input.lit.x, worldGlow.w) : 1.0;
    float3 glowLight = kept ? worldGlow.rgb * blockGlowShare(input.lit.y) : 0.0;
    if (kept)
    {
        shadow *= blockSunShare(input.lit.x, sunShadowsReach(frame, at));
    }
    float3 nx = ddx(n);
    float3 ny = ddy(n);
    float turning = min(2.0 * 0.159 * (dot(nx, nx) + dot(ny, ny)), 0.18);
    float alpha = sqrt(0.02 * 0.02 + 2.0 * variance + turning);
    Surface s;
    s.normal = n;
    s.view = v;
    s.roughness = clamp(sqrt(alpha), 0.03, 1.0);
    s.diffuse = 0.0;
    s.f0 = 0.02;
    float nv = saturate(dot(n, v));
    float fresnel = 0.02 + 0.98 * pow(1.0 - nv, 5.0 * exp(-2.69 * alpha)) / (1.0 + 22.7 * pow(alpha, 1.5));
    float3 ambient = ambientLight(frame, at, s, sunLight, atmosphere);
    float3 reflected = surroundingsReflection(frame, at, n, reflect(-v, n), s.roughness, ambient, atmosphere);
    if (kept)
    {
        ambient = ambient * skyShare + glowLight;
        reflected = reflected * skyShare + glowLight;
    }
    float2 pixel = input.position.xy;
    float mirroredAt;
    float4 mirrored = waterScreenReflection(frame, at, reflect(-v, n), s.roughness, pixel, mirroredAt);
    reflected = lerp(reflected, mirrored.rgb, mirrored.a);
    Surface sunSurface = s;
    sunSurface.roughness = max(s.roughness, 0.08);
    float3 glints = shade(sunSurface, l, sunLight) * shadow;

    // How far through the water the view goes: to what lies behind it, or where it leaves the water, if sooner.
    float behindDepth = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(pixel), 0)).r;
    float surfaceDepth = swollen ? dot(at - frame->cameraPosition, frame->cameraForward) : viewDepthOf(frame, input.position.z);
    float sceneDepth = viewDepthOr(frame, behindDepth, 1e4);
    if (swollen && sceneDepth < surfaceDepth - 0.01)
    {
        // What stands in a trough, in front of the water.
        discard;
    }
    float along = max(dot(-v, frame->cameraForward), 0.05);
    float thickness = max(sceneDepth - surfaceDepth, 0.0) / along;
    float here = length(at - eyeFor(frame, at));
    float leaves = textures[NonUniformResourceIndex(push.textures.z)].Load(int3(int2(pixel), 0)).r;
    if (leaves > here)
    {
        thickness = min(thickness, leaves - here);
    }
    WaterMedium medium = waterMedium(look.absorb, look.deep);
    float3 through = exp(-medium.extinction * thickness);
    float3 bentView = refract(-v, n, 1.0 / 1.33);
    float2 seenAt = pixel / float2(frame->viewport);
    if (oceanHas(frame, OCEAN_LIGHT_BENDING) && thickness < 1e3)
    {
        float3 under = at + bentView * min(thickness, 10.0);
        float4 clip = transform(frame->viewProj, float4(under, 1.0));
        if (clip.w > 0.0)
        {
            float2 bent = bentOnScreen(seenAt, clip.xy / clip.w * 0.5 + 0.5 - seenAt);
            float there = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(bent * float2(frame->viewport)), 0)).r;
            seenAt = viewDepthOr(frame, there, 1e4) > surfaceDepth ? bent : seenAt;
        }
    }
    float blur = sqrt(s.roughness) * 1.2 + log2(1.0 + thickness * 0.12);
    float3 behind = thickness < 1e3 ? glassBehind(push.texture, seenAt, blur) : 0.0;
    float3 glow = waterGlow(frame, medium, 0.0, bentView, 0.0, thickness, 0.0, shadow, ambient, sunLight);
    float3 under = behind * through + glow;
    float3 color = (1.0 - fresnel) * under + fresnel * reflected + glints;
    // Its colour without foam or white water, and how much of those there is, for a shader pack's water program.
    float3 packClear = color;
    float packFoam = 0.0;
    // A thin line of foam on its top where it meets the ground, swelling and thinning as the water laps against it;
    // and foam churned up beside where a fall lands, drifting and thinning out from it.
    if (face.y > 0.5 && (oceanHas(frame, OCEAN_WET_EDGES) || input.fall.y > 0.0 || input.churn > 0.0 || stirred.foam > 0.0))
    {
        float2 level = levelXZ(frame, at.xz, 4096.0);
        float lapping = 0.18 + 0.08 * sin(frame->time * 2.1 + dot(level, float2(1.3, 0.7)));
        float contact = oceanHas(frame, OCEAN_WET_EDGES) ? saturate(1.0 - thickness / lapping) : 0.0;
        // How near the fall's foot this is, across the block from each side it lands beside.
        float churned = 0.0;
        if (input.fall.y > 0.0)
        {
            uint sides = uint(input.fall.y + 0.5);
            float2 within = frac((at.xz - corner) / blockSize);
            float near = max(max((sides & 1) != 0 ? within.x : 0.0, (sides & 2) != 0 ? 1.0 - within.x : 0.0),
                max((sides & 4) != 0 ? within.y : 0.0, (sides & 8) != 0 ? 1.0 - within.y : 0.0));
            // Lower water beside a fall's foot keeps no sides: churned all over, as near the middle of a block.
            near = sides >= 16 ? 0.8 : near;
            float surge = 0.85 + 0.15 * sin(frame->time * 3.3 + dot(level, float2(2.1, 1.7)));
            churned = 0.6 * near * near * surge;
        }
        if (input.churn > 0.0)
        {
            // Below a Voxel Volume's waterfall, white where it lands and thinning out over a few metres, in patches
            // that come and go.
            float surge = 0.75 + 0.25 * sin(frame->time * 2.7 + dot(level, float2(1.9, 2.3)));
            float patches = foamNoise(level * 0.9 + float2(frame->time * 0.35, -frame->time * 0.27));
            churned = max(churned, saturate(input.churn * input.churn * (0.55 + 0.6 * patches)) * surge);
        }
        float coverage = max(max(0.65 * contact * contact, churned), stirred.square > 0.0 ? 0.0 : stirred.foam * 0.9);
        // Churned foam is pushed out from the foot and turned over as it goes.
        float2 churning = float2(sin(frame->time * 0.9), cos(frame->time * 0.7)) * (churned > 0.0 ? 0.3 : 0.0);
        float pattern = foamPatternAt(frame, level + churning).x;
        float from = max(1.0 - coverage * 1.8, 0.03);
        float foam = smoothstep(from, from + max(0.3, fwidth(pattern) * 1.5), pattern) * saturate(coverage * 4.0);
        float wrapped = saturate((dot(n, l) + 0.4) / 1.4);
        float3 foamLit = 0.9 * (ambient + sunLight * shadow * wrapped / PI);
        color = lerp(color, foamLit, foam);
        packFoam = max(packFoam, foam);
        // The blocky look's trails: raised squares lighter and lowered ones darker, a lit lip where a square stands
        // a step over the one beside it and a shadow where it stands under, and their foam a square at a time.
        color *= (1.0 + 0.18 * stirred.raised) * (1.0 + 0.3 * stirred.lip);
        float squares = trailSquares(stirred, at.xz);
        color = lerp(color, foamLit, squares);
        packFoam = max(packFoam, squares);
    }
    else if (face.y > 0.5 && stirred.square > 0.0)
    {
        color *= (1.0 + 0.18 * stirred.raised) * (1.0 + 0.3 * stirred.lip);
    }
    // Falling water: its body paler with the air in it, and white threads running down its side, more of them the
    // further it has fallen.
    float streaked = 0.0;
    if (input.fall.x > 0.5)
    {
        float2 white = blockFallWhite(frame, at, face, input.fallen);
        float wrapped = saturate((dot(face, l) + 0.6) / 1.6);
        float3 whiteLit = ambient + sunLight * shadow * wrapped / PI;
        if (input.water.x == NOT_BLOCK_WATER)
        {
            // A Voxel Volume's river falls metres at a time, a curtain mostly of air and foam: pale through, hiding
            // what is behind it, and glowing with the sun behind it, as spray does.
            float broken = saturate(input.fallen / BLOCK_FALL_BROKEN);
            white.y = max(white.y, 0.6 + 0.3 * broken);
            whiteLit += sunLight * shadow * saturate(-dot(face, l)) * 0.5 / PI;
        }
        streaked = white.x;
        float3 pale = lerp(whiteLit, whiteLit * look.scatter / max(max(look.scatter.r, look.scatter.g), max(look.scatter.b, 1e-3)), 0.55);
        color = lerp(color, pale, white.y);
        color = lerp(color, whiteLit, white.x);
        packFoam = max(packFoam, max(white.x, white.y));
    }
    // A column's side is the water's own body, lit as a block's face is, so the columns read as blocks of water.
    if (swollen && !level)
    {
        float3 body = look.deep * (ambient + sunLight * shadow * (0.25 + 0.75 * saturate(dot(face, l))) / PI);
        color = lerp(color, body, 0.7);
    }
    // White water: a crest's top breaks where the sea is rough, a column at a time where it is columns.
    float broken = 0.0;
    if (swollen && level)
    {
        float column = max(frame->sea.column, 0.25) * blockSize;
        int2 cell = int2(floor((at.xz - corner) / column));
        float2 middle = frame->sea.column > 0.0 ? corner + (float2(cell) + 0.5) * column : at.xz;
        float c, r;
        float sunk = seaSunk(frame, middle, c, r);
        float stepHigh = frame->sea.step * blockSize;
        sunk = stepHigh > 0.0 ? round(sunk / stepHigh) * stepHigh : sunk;
        // White water comes in streaks along the crests, long across the swell's way and thin along it, that drift
        // with them; bent about, so they lie in no rows, and gathered in wide patches that break while the sea
        // between lies dark.
        float2 way = normalize(frame->sea.waves[0].xy + float2(1e-6, 0.0));
        float2 placed = levelXZ(frame, middle, 4096.0);
        float2 swelled = float2(dot(placed, way), dot(placed, float2(-way.y, way.x)));
        float2 bent = float2(seaNoise(swelled / 13.0 + 517.0), seaNoise(swelled / 13.0 + 1931.0)) - 0.5;
        swelled += bent * 4.0;
        float patches = seaNoise(float2(swelled.x / 1.7, swelled.y / 6.0) + frame->sea.drift);
        float wide = seaNoise(float2(swelled.x / 29.0, swelled.y / 47.0) + frame->sea.drift * 0.06 + 2711.0);
        // About half the sea can break at all, so even a wide crest is streaked, not white all over.
        float patchy = smoothstep(0.38, 0.62, patches) + 0.5 * smoothstep(0.35, 0.75, wide);
        float breaks = 0.77 + 0.4 * (1.0 - r) + 0.45 * patchy + 0.14 * (seaGrain(cell) - 0.5);
        // Its troughs darker than its crests, so the swell reads from its tops alone.
        color *= lerp(1.0, lerp(1.15, 0.6, saturate(sunk / max(frame->sea.height * r, 0.01))), saturate(r * 2.0));
        float white = frame->sea.column > 0.0 ? step(breaks, c) : smoothstep(breaks - 0.03, breaks + 0.03, c);
        broken = white;
        float wrapped = saturate((dot(n, l) + 0.4) / 1.4);
        float3 foamLit = 0.85 * (ambient + sunLight * shadow * wrapped / PI);
        color = lerp(color, foamLit, white * (0.82 + 0.18 * seaGrain(cell + 77)));
        packFoam = max(packFoam, white);
    }
    // A warm sea glows at night where its water breaks, and in specks that come and go all over it.
    if (frame->sea.glow > 0.0 && sea && level)
    {
        int2 speck = int2(floor(levelXZ(frame, at.xz, 4096.0) * 4.0));
        int beat = int(floor(frame->sea.drift.x * 9.0));
        float lit = step(0.992, seaGrain(speck + beat * int2(17, 31))) * 0.7 + broken * 1.6;
        color += float3(0.06, 0.5, 0.8) * frame->sea.glow * lit;
    }
    // Thinning to nothing where it meets the ground, rather than ending in a hard bright edge.
    color = lerp(glassBehind(push.texture, pixel / float2(frame->viewport), 0.0), color, saturate(thickness / 0.1));
#ifdef VOXEAR_PACK_WATER
    {
        WaterSurface packed;
        packed.position = at;
        packed.normal = n;
        packed.view = v;
        packed.depth = thickness;
        packed.foam = packFoam;
        packed.skyLight = kept ? input.lit.x : 1.0;
        packed.blockLight = kept ? input.lit.y : 0.0;
        packed.kind = PACK_WATER_BLOCKS | (sea ? PACK_WATER_SEA : 0) | (below ? PACK_WATER_FROM_BELOW : 0);
        packed.pixel = pixel;
        WaterLighting packLight;
        packLight.sunDirection = l;
        packLight.sunLight = sunLight;
        packLight.shadow = shadow;
        packLight.sky = ambient;
        packLight.fresnel = fresnel;
        packLight.reflection = reflected;
        packLight.behind = behind;
        packLight.through = through;
        packLight.scatter = glow;
        packLight.glints = glints;
        packLight.clear = packClear;
        packLight.engine = color;
        color = packWaterColor(packed, packLight);
    }
#endif
    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), here);
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    FragmentOut o;
    o.color = float4(color, 1.0);
    o.velocity = motion(input.currentClip, input.previousClip);
    if (streaked > 0.35)
    {
        // Where it is mostly white, what the pixel shows is the streak, which was higher up the fall last frame: so
        // the frames before are read from there, and its streaks stay sharp as they run.
        float3 before = at + float3(0.0, BLOCK_FALL_SPEED * frame->deltaTime, 0.0);
        o.velocity = motion(input.currentClip, transform(frame->prevViewProj, float4(before, 1.0)));
    }
    return o;
}

// ---------------------------------------------------------------- Under water

struct UnderOut
{
    float4 position : SV_Position;
};

// A triangle over the whole view.
[shader("vertex")]
UnderOut underwaterVertex(uint id : SV_VertexID)
{
    float2 corner = float2((id << 1) & 2, id & 2);
    UnderOut o;
    o.position = float4(corner * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

struct InsideOut
{
    float4 color : SV_Target0;
    float2 velocity : SV_Target1;
    float depth : SV_Depth;
};

// A world of blocks' sea from under its top, where the camera is (blockSeaAround), over the whole view: where each
// pixel's view first crosses its swell, from the near plane on. From a trough or a whirlpool's funnel, the water down
// in it and its walls as from over it; from in the water, its surface's underside where the swell has sunk it under
// the faces, the faces' own undersides not drawn. Nothing where the view crosses nothing before what stands there.
[shader("fragment")]
InsideOut blockSeaInsideFragment(UnderOut input)
{
    Frame* frame = push.frame;
    int found = blockSeaAround(frame);
    if (found < 0)
    {
        discard;
    }
    WaterBody body = buffers()->waterBodies[found];
    float2 pixel = input.position.xy;
    float2 ndc = pixel / float2(frame->viewport) * 2.0 - 1.0;
    float4 nearH = transform(frame->invViewProj, float4(ndc, 1.0, 1.0));
    float3 from = nearH.xyz / nearH.w;
    bool ortho = isOrthographic(frame);
    float3 ray = ortho ? frame->cameraForward : normalize(from - frame->cameraPosition);
    float below = body.toWorld.c3.y - from.y;
    if (below <= 0.0)
    {
        discard;
    }
    float behind = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(int2(pixel), 0)).r;
    float along = max(dot(ray, frame->cameraForward), 0.05);
    float reach = behind > 0.0 ? viewDepthOf(frame, behind) / along : 1e4;
    reach = min(reach - (ortho ? frame->near : length(from - frame->cameraPosition)), 600.0);
    float3 at, facing;
    float crest, rough;
    bool under;
    if (!seaCrossing(frame, body.lava.xy, body.lava.z, from, below, ray, reach, at, facing, crest, rough, under))
    {
        discard;
    }
    float4 place = float4(at, 1.0);
    float4 clip = transform(frame->viewProj, place);
    BlockWaterOut w;
    w.position = float4(pixel, clip.z / clip.w, 1.0);
    w.world = at;
    w.normal = facing;
    w.currentClip = transform(frame->unjitteredViewProj, place);
    w.previousClip = transform(frame->prevViewProj, place);
    w.water = uint2(0, 0);
    w.flow = 0.0;
    w.fall = 0.0;
    w.fallen = 0.0;
    w.churn = 0.0;
    BlockWaterLook look;
    look.deep = body.deep;
    look.scatter = body.scatter;
    look.absorb = body.absorb;
    // Its underside lit as the faces' would be, facing up.
    float3 face = under ? float3(0.0, 1.0, 0.0) : facing;
    FragmentOut lit = blockWaterLit(frame, w, body.lava.xy, body.lava.z, look, true, at, face, true, under);
    InsideOut o;
    o.color = lit.color;
    o.velocity = lit.velocity;
    o.depth = clip.z / clip.w;
    return o;
}

// The water a pixel's view starts in: whether the camera's near plane there
// is under it, as the camera half in the sea is under it below the
// waterline; how far above the waterline the near plane there is, in
// metres; how much of what the pixel shows comes through the water as far
// as it, and the water's own light over that far.
struct Under
{
    bool under;
    float line;
    float3 through;
    float3 glow;
    // Where the pixel's view starts, which way it looks, how far it sees, and the water's surface over the near plane
    // and its colours.
    float3 from;
    float3 view;
    float distance;
    float surface;
    float3 absorb;
    float3 scatter;
    // The water's light, and how deep the view starts.
    WaterMedium medium;
    float depth;
};

// How far above the water's surface the near plane is at `pixel`, in
// metres, negative under it; `near` is that point of the near plane, and
// `surface` and `absorb` the water's height over it, waves and all
// (wavySurface), and how it absorbs. Very large where there is no water.
float waterlineExact(Frame* frame, float2 pixel, out float3 near, out float surface, out float3 absorb)
{
    float2 ndc = pixel / float2(frame->viewport) * 2.0 - 1.0;
    float4 nearH = transform(frame->invViewProj, float4(ndc, 1.0, 1.0));
    near = nearH.xyz / nearH.w;
    if (!waterSurface(frame, near, surface, absorb, true))
    {
        return 1e3;
    }
    surface = wavySurface(frame, near, surface);
    return near.y - surface;
}

// As waterlineExact, with the waves' height over the near plane read from
// where lensWetnessMain found the waterline crosses the pixel's column of
// the screen: the near plane is a few centimetres across, so the waves are
// as good as the same height all over it, and every pixel finding them
// itself cost much more.
float waterlineAt(Frame* frame, float2 pixel, out float3 near, out float surface, out float3 absorb)
{
    if (frame->ocean.waterline == NO_TEXTURE)
    {
        return waterlineExact(frame, pixel, near, surface, absorb);
    }
    float2 ndc = pixel / float2(frame->viewport) * 2.0 - 1.0;
    float4 nearH = transform(frame->invViewProj, float4(ndc, 1.0, 1.0));
    near = nearH.xyz / nearH.w;
    if (!waterSurface(frame, near, surface, absorb, true))
    {
        return 1e3;
    }
    float column = clamp(pixel.x / float(frame->viewport.x) * float(LENS_FILM_COLUMNS) + 0.5, 1.0, float(LENS_FILM_COLUMNS));
    Texture2D columns = textures[NonUniformResourceIndex(frame->ocean.waterline)];
    float left = columns.Load(int3(int(floor(column)), 1, 0)).r;
    float right = columns.Load(int3(min(int(floor(column)) + 1, int(LENS_FILM_COLUMNS)), 1, 0)).r;
    surface += lerp(left, right, frac(column));
    return near.y - surface;
}

// The light from all round falling on the water's top over `world`, the
// light that comes down into it: taken at the surface, not at `world` under
// it, as the GI's probes under the water hold only what little reaches them,
// and the water's own light already fades it with the depth.
float3 ambientIntoWater(Frame* frame, float3 world, float surface, Surface s, float3 sunLight, bool atmosphere)
{
    return ambientLight(frame, float3(world.x, max(world.y, surface + 0.1), world.z), s, sunLight, atmosphere);
}

// The view under water at `pixel`; with `wedge`, as if under water just
// above the waterline too, as the water clinging to the lens there is.
Under underwaterAt(Frame* frame, float2 pixel, bool wedge = false)
{
    Under u;
    u.under = false;
    u.line = 1e3;
    u.through = 1.0;
    u.glow = 0.0;
    u.distance = 1e4;
    u.surface = -1e9;
    u.absorb = 0.0;
    u.scatter = 0.0;
    u.depth = 0.0;
    u.medium = waterMedium(0.0, 0.0);
    float2 ndc = pixel / float2(frame->viewport) * 2.0 - 1.0;
    float3 near;
    float surface;
    float3 absorb;
    u.line = waterlineAt(frame, pixel, near, surface, absorb);
    // An orthographic camera's view starts at the near plane and runs straight ahead.
    bool ortho = isOrthographic(frame);
    u.from = ortho ? near : frame->cameraPosition;
    u.view = ortho ? frame->cameraForward : normalize(near - frame->cameraPosition);
    if (u.line >= 1e3)
    {
        return u;
    }
    u.surface = surface;
    u.absorb = absorb;
    if (u.line >= 0.0 && !wedge)
    {
        return u;
    }
    u.under = true;
    float depth = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(int2(pixel), 0)).r;
    if (depth > 0.0)
    {
        float4 farH = transform(frame->invViewProj, float4(ndc, depth, 1.0));
        u.distance = length(farH.xyz / farH.w - u.from);
    }
    // The water's own colours: a Pool's, or the sea's.
    float3 deep = frame->ocean.deep;
    float3 scatter = frame->ocean.scatter;
    for (uint i = 0; i < frame->ocean.pools; i++)
    {
        WaterBody pool = buffers()->waterBodies[i];
        float3 local = transform(pool.toLocal, float4(near, 1.0)).xyz;
        bool held = pool.shape == 0 || inBilge(frame, pool, near);
        if (pool.liquid == LIQUID_WATER && held && all(abs(local.xz) <= pool.size.xz * 0.5) && local.y < 0.0 && local.y > -pool.size.y)
        {
            deep = pool.deep;
            scatter = pool.scatter;
        }
    }
    u.scatter = scatter;
    u.medium = waterMedium(absorb, deep);
    u.depth = max(surface - near.y, 0.0);
    // Lost to the water as it takes each colour and as its specks scatter them, so what is far off fades into the
    // water's own light rather than showing through it, however clear.
    u.through = exp(-u.medium.extinction * u.distance);
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    Surface s;
    s.normal = float3(0.0, 1.0, 0.0);
    s.view = float3(0.0, 1.0, 0.0);
    s.roughness = 1.0;
    s.diffuse = 0.0;
    s.f0 = 0.02;
    float3 ambient = ambientIntoWater(frame, near, surface, s, sunLight, atmosphere);
    // The water's own light along the view, as far as it goes or, looking up, to the surface: darker the deeper it
    // goes, brighter looking up and towards the sun. The sun's nearer than the shafts reach is theirs.
    float reach = u.view.y > 1e-4 ? min(u.distance, u.depth / u.view.y) : u.distance;
    float shafts = oceanHas(frame, OCEAN_LIGHT_SHAFTS) ? shaftReach(u) : 0.0;
    u.glow = waterGlow(frame, u.medium, u.depth, u.view, 0.0, reach, shafts, 1.0, ambient, sunLight);
    u.glow += lampsInWater(frame, near, u.view, min(u.distance, 40.0), pixel, absorb, scatter);
    return u;
}

// How far along a pixel's view under the water lightShafts reaches: as far
// as it sees, up to SHAFT_REACH, and in murky water only as far as most of
// the light it scatters comes from.
float shaftReach(Under u)
{
    float clearest = min(min(u.medium.extinction.r, u.medium.extinction.g), u.medium.extinction.b);
    return min(min(u.distance, SHAFT_REACH), 4.0 / max(clearest, 1e-3));
}

// How bright the sunlight is in the broad bundles the longer waves gather
// (causticsMain's z), `depth` metres down where its way down crossed the
// surface at `crossed`, against flat water: 1 on average, softened to a
// pixel `footprint` metres wide, fading to 1 off the edge of the caustics
// round the camera and far down.
float shaftsAt(Frame* frame, float2 crossed, float depth, float footprint)
{
    if (frame->ocean.caustics == NO_TEXTURE)
    {
        return 1.0;
    }
    float2 uv = (crossed - frame->ocean.causticOrigin) / CAUSTIC_SPAN;
    float2 edge = min(uv, 1.0 - uv);
    float inside = saturate(min(edge.x, edge.y) / 0.12);
    float level = log2(max(footprint * float(CAUSTIC_TEXELS) / CAUSTIC_SPAN, 1.0));
    float rays = textures[NonUniformResourceIndex(frame->ocean.caustics)].SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], uv, level).z;
    // From nothing at the surface, the bundles gather on the way down, then slowly blur out; softened as a step
    // spans, they keep their light, drawn out again as much as they were blurred.
    static const float DRAWN_OUT = 2.5;
    float gathered = saturate(depth / 1.5) * exp(-max(depth - 6.0, 0.0) / 15.0);
    return max(1.0 + (rays - 1.0) * DRAWN_OUT * gathered * inside, 0.05);
}

// Sunlight through the water along the pixel's view, as rays: the sun's
// light the water scatters towards the eye (waterGlow) as far as
// shaftReach, marched in a dozen steps through the sun's shadow, each
// step's light focused and spread by the waves over it into streaks, the
// caustics there.
float3 lightShafts(Frame* frame, Under u, float2 pixel)
{
    static const uint STEPS = 12;
    float reach = shaftReach(u);
    float tall = length(float3(frame->viewProj.c0.y, frame->viewProj.c1.y, frame->viewProj.c2.y));
    // A different start each pixel, moved on by the golden ratio each frame for the TAA to smooth.
    float jitter = frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715))) + float(frame->frameIndex % 1024u) * 0.618034);
    float3 down = sunUnderwater(frame);
    float slant = max(-down.y, 0.2);
    float3 total = 0.0;
    for (uint i = 0; i < STEPS; i++)
    {
        float t = (float(i) + jitter) / float(STEPS) * reach;
        float3 p = u.from + u.view * t;
        float below = u.surface - p.y;
        if (below <= 0.0)
        {
            continue;
        }
        float2 surfaced = p.xz - down.xz / slant * below;
        // As blurred as a step spans, a pixel wide and a step long, so the streaks do not sparkle.
        float footprint = max(2.0 * screenDistance(frame, t) / (max(tall, 1e-3) * float(frame->viewport.y)), reach / float(STEPS) * 0.25);
        float focused = shaftsAt(frame, surfaced, below, footprint);
        float lit = (sunShadow(frame, p, float3(0.0, 1.0, 0.0)) * voxelSunLit(p));
        total += lit * focused * exp(-u.medium.extinction * t - u.medium.fade * below / slant);
    }
    total *= reach / float(STEPS);
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    return total * waterPhase(dot(down, -u.view)) * u.medium.scattering * sunLight;
}

// Drops on the lens: a scatter of them, more and larger the wetter it is
// (`wet`), sliding slowly down. A drop on the lens is far nearer than what
// the lens focuses on, so it shows as a soft blob that bends and blurs the
// view through it, its edge a little darker. How far to look aside through
// them, in uv; in `covered`, how much of the pixel a drop covers, and in
// `rim`, how near the pixel is to a drop's edge.
float2 lensDrops(Frame* frame, float2 uv, float wet, out float covered, out float rim)
{
    covered = 0.0;
    rim = 0.0;
    float2 offset = 0.0;
    float aspect = float(frame->viewport.x) / float(frame->viewport.y);
    for (uint layer = 0; layer < 2; layer++)
    {
        float across = layer == 0 ? 11.0 : 24.0;
        float2 p = uv * float2(aspect, 1.0) * across;
        float2 cell = floor(p);
        float2 r = cellPoint(cell + float(layer) * 31.7);
        // Only some cells have a drop, fewer as the lens dries.
        if (r.y > wet * 0.5)
        {
            continue;
        }
        float slid = frac(r.x * 3.7 + frame->time * (0.03 + 0.06 * r.y));
        float2 centre = float2(0.25 + 0.5 * r.x, 0.2 + 0.6 * slid);
        float radius = (0.05 + 0.14 * pow(frac(r.x * 13.1), 2.0)) * saturate(wet * 1.5);
        float2 d = frac(p) - centre;
        // A drop is a little taller than wide, as it sags.
        float distance = length(d * float2(1.0, 0.85));
        float inside = 1.0 - smoothstep(radius * 0.7, radius, distance);
        offset -= d / float2(aspect, 1.0) / across * 0.6 * inside;
        covered = max(covered, inside);
        rim = max(rim, inside * smoothstep(radius * 0.45, radius * 0.9, distance));
    }
    return offset;
}

// Three numbers from 0 to 1 for cell `cell` of a grid, the same each frame.
float3 cellNoise(float3 cell)
{
    return frac(sin(float3(dot(cell, float3(127.1, 311.7, 74.7)), dot(cell, float3(269.5, 183.3, 246.1)), dot(cell, float3(113.5, 271.9, 124.6)))) * 43758.5453);
}

// The specks in the water along the pixel's view, as far as `reach`: flecks
// of silt and plankton, one in some of the cells of a grid round the camera,
// each wandering slowly round its place; bubbles rising in thin streams; and
// those right by the lens, too near to be in focus, as soft wide motes.
// Each lit by the light down there, glowing towards the sun as the water
// does, and dimmed by the water between it and the eye. More in water that
// scatters more.
float3 waterSpecks(Frame* frame, Under u, float reach, float3 sunLight, float3 sky)
{
    static const float CELL = 0.5;
    static const uint CELLS = 16;
    // The grid is walked from the level's middle, so the specks stay where they are as the world's middle moves.
    float3 shift = levelPosition(frame, u.from, 1024.0) - u.from;
    float3 origin = u.from + shift;
    float3 way = u.view;
    float tall = length(float3(frame->viewProj.c0.y, frame->viewProj.c1.y, frame->viewProj.c2.y));
    // How many metres a pixel spans a metre away.
    float spans = 2.0 / (max(tall, 1e-3) * float(frame->viewport.y));
    float many = saturate(u.medium.scattering.g / 0.08);
    float3 sunDown = sunUnderwater(frame);
    float slant = max(-sunDown.y, 0.2);
    float glow = waterPhase(dot(sunDown, -way)) * 4.0 * PI;
    float time = frame->time;
    // Walking the grid's cells along the view, nearest first.
    float3 cell = floor(origin / CELL);
    float3 stepping = select(way >= 0.0, 1.0, -1.0);
    float3 safe = select(abs(way) > 1e-5, way, 1e-5);
    float3 across = abs(CELL / safe);
    float3 next = ((cell + max(stepping, 0.0)) * CELL - origin) / safe;
    float3 total = 0.0;
    for (uint i = 0; i < CELLS; i++)
    {
        float3 r = cellNoise(cell);
        float3 corner = cell * CELL;
        // A fleck in some cells, wandering round its place; and in a few columns of cells, a stream of bubbles
        // rising up them, three to a cell, wobbling.
        float3 stream = cellNoise(float3(cell.x, -7.0, cell.z));
        bool fleck = r.x < 0.35 * many;
        bool bubbles = stream.x > 0.93;
        for (uint k = 0; k < 4; k++)
        {
            float3 at;
            float size;
            float bright;
            if (k == 0)
            {
                if (!fleck)
                {
                    continue;
                }
                at = corner + CELL * (0.5 + 0.3 * sin(time * (0.15 + 0.2 * r) + r * 6.2831853));
                size = 0.002 + 0.003 * r.y;
                bright = 1.0;
            }
            else
            {
                if (!bubbles)
                {
                    break;
                }
                float rise = frac(stream.y + time * 0.6 / CELL + float(k) / 3.0);
                float wobble = 0.04 * sin(time * 7.0 + (cell.y + rise) * 9.0);
                at = corner + CELL * float3(0.5 + 0.3 * (stream.z - 0.5) + wobble, rise, 0.5 + 0.3 * (r.z - 0.5));
                size = 0.004;
                bright = 5.0;
            }
            float along = dot(at - origin, way);
            float below = u.surface - (at.y - shift.y);
            if (along <= 0.08 || along >= reach || below <= 0.0)
            {
                continue;
            }
            float miss = length(at - (origin + way * along));
            // How many metres a pixel spans there, and nearer than the lens focuses, how far it is spread, as a soft
            // brighter mote.
            float pixel = spans * screenDistance(frame, along);
            float spread = along < 0.45 ? (0.45 - along) * 0.008 : 0.0;
            float radius = max(size + spread, pixel * 0.8);
            float covered = exp(-(miss * miss) / (radius * radius)) * (size * size) / (radius * radius) * min(size / pixel, 4.0);
            covered *= 1.0 + 6.0 * spread / (spread + size);
            float3 reaching = sunLight * glow * exp(-u.medium.fade * below / slant) + sky * exp(-u.medium.fade * below);
            total += covered * bright * reaching * exp(-u.medium.extinction * along);
        }
        // On to the next cell the view enters.
        float nearest = min(next.x, min(next.y, next.z));
        if (nearest > reach)
        {
            break;
        }
        float3 crossing = select(next <= nearest, 1.0, 0.0);
        cell += stepping * crossing;
        next += across * crossing;
    }
    return total;
}

// How far down the screen the film of water on the lens reaches up to at
// `uv` (lensWetnessMain), from 0 at the top; 1 where there is none.
float lensFilmAt(float2 uv)
{
    float column = clamp(uv.x * float(LENS_FILM_COLUMNS) + 0.5, 1.0, float(LENS_FILM_COLUMNS));
    Texture2D lens = textures[NonUniformResourceIndex(push.textures.y)];
    float left = lens.Load(int3(int(floor(column)), 0, 0)).r;
    float right = lens.Load(int3(min(int(floor(column)) + 1, int(LENS_FILM_COLUMNS)), 0, 0)).r;
    return lerp(left, right, frac(column));
}

// Where the sun is on the screen, from 0 to 1 across and down, and whether
// it is in front of the camera.
float2 sunOnScreen(Frame* frame, out bool ahead)
{
    float4 clip = transform(frame->viewProj, float4(frame->cameraPosition - frame->sunDirection * 1000.0, 1.0));
    ahead = clip.w > 0.0;
    return clip.xy / max(clip.w, 1e-4) * 0.5 + 0.5;
}

// The view under water and across the waterline, over a copy of the
// picture (push.texture, with mips): under the surface, what the view shows
// dimmed by the water it comes through colour by colour, red first, the
// water's own light over it and the sun's rays through it; at the
// waterline, a band a few pixels wide that bends and blurs what is behind
// it as the water's edge on the lens does, its colours parting a little, a
// dark line along the meniscus and a bright rim over it that glints where
// it crosses the sun; above it, the film of water a falling wave leaves on
// the lens, draining down; and out of the water, drops on the lens
// (push.textures.y, how wet it is, and the film). Pixels with none of these
// keep what they had. push.textures.x is the depth.
[shader("fragment")]
float4 underwaterFragment(UnderOut input) : SV_Target0
{
    Frame* frame = push.frame;
    float2 pixel = input.position.xy;
    float2 uv = pixel / float2(frame->viewport);
    Under u = underwaterAt(frame, pixel);
    // How many pixels above the waterline this one is, negative under it.
    float above = u.line / max(fwidth(u.line), 1e-7);
    float band = 1.0 - saturate(abs(above) / 10.0);
    bool wetLens = oceanHas(frame, OCEAN_WET_LENS);
    float wet = wetLens ? textures[NonUniformResourceIndex(push.textures.y)].Load(int3(0, 0, 0)).r : 0.0;
    float lens = cameraUnder(frame) ? 0.0 : wet;
    // The film on the lens: from its top down to the waterline, how far into it this pixel is, in screen heights.
    float film = wetLens && !u.under ? max(uv.y - lensFilmAt(uv), 0.0) : 0.0;
    float inFilm = film > 0.0 ? 1.0 : 0.0;
    if (!u.under && band <= 0.0 && lens <= 0.01 && inFilm <= 0.0)
    {
        discard;
    }
    // Drops wherever the lens is wet: out of the water, and in the film, thicker towards the waterline.
    float drops = max(lens, inFilm * (0.1 + 0.25 * saturate(film / 0.06)));
    float covered = 0.0;
    float rim = 0.0;
    float2 offset = drops > 0.01 ? lensDrops(frame, uv, drops, covered, rim) : 0.0;
    float2 texel = 1.0 / float2(frame->viewport);
    // The water's edge on the lens: what is behind pulled towards the line, swaying along it.
    float ripple = sin(pixel.x * 0.045 + frame->time * 2.3) * 3.0 + sin(pixel.x * 0.13 - frame->time * 3.7) * 1.5;
    offset += float2(sin(pixel.x * 0.06 + frame->time * 3.0) * 1.5, -sign(above) * 5.0 + ripple) * band * texel;
    // Through the film, what is behind is drawn a little down towards the water, more where it is thicker, wavering
    // as the film runs.
    float thick = saturate(film / 0.05);
    offset += float2(sin(uv.y * 60.0 + frame->time * 4.0) * 0.6, 4.0 + 6.0 * thick) * thick * texel;
    float blur = band * 1.5 + covered * 3.5 + inFilm * (0.3 + 1.0 * thick) + (u.under ? 0.5 : 0.0);
    float3 color = glassBehind(push.texture, uv + offset, blur);
    if (band > 0.0)
    {
        // Across the band its colours part a little, as through the edge of a lens.
        float2 split = float2(0.0, 1.5 * band) * texel;
        color.r = glassBehind(push.texture, uv + offset - split, blur).r;
        color.b = glassBehind(push.texture, uv + offset + split, blur).b;
    }
    if (u.under)
    {
        color = color * u.through + u.glow + (oceanHas(frame, OCEAN_LIGHT_SHAFTS) ? lightShafts(frame, u, pixel) : 0.0);
        if (oceanHas(frame, OCEAN_SPECKS))
        {
            bool lit = frame->lighting.sky == SKY_ATMOSPHERE;
            Surface up;
            up.normal = float3(0.0, 1.0, 0.0);
            up.view = up.normal;
            up.roughness = 1.0;
            up.diffuse = 0.0;
            up.f0 = 0.02;
            float3 sun = lit ? sunThroughAtmosphere(frame) : frame->sunColor;
            color += waterSpecks(frame, u, min(u.distance, 8.0), sun, ambientIntoWater(frame, frame->cameraPosition, u.surface, up, sun, lit));
        }
    }
    else if (above < 6.0)
    {
        // Just above the waterline, the view goes through the wedge of water clinging to the lens, which also hides
        // where the water's surface meets the near plane, a few pixels off the line.
        Under clinging = underwaterAt(frame, pixel, true);
        float3 through = color * clinging.through + clinging.glow;
        color = lerp(through, color, smoothstep(0.0, 6.0, above));
    }
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    if (inFilm > 0.0)
    {
        // The film's water, faintly, and its leading edge catching the light as it slides down.
        color = lerp(color, color * (0.85 + 0.3 * u.scatter), 0.3 * thick);
        float edge = exp(-film * float(frame->viewport.y) / 1.5);
        color += edge * (color * 0.5 + sunLight * 0.01);
    }
    // A drop's edge, where it bends the light most, a little darker.
    color *= 1.0 - 0.25 * rim;
    // The meniscus: a dark line where the water meets the lens, and the bright rim of its curve over it, glinting
    // where it crosses the sun.
    float line = 1.0 - smoothstep(0.5, 2.0, abs(above));
    float crest = smoothstep(1.0, 2.5, above) * (1.0 - smoothstep(2.5, 6.0, above));
    bool ahead;
    float2 sun = sunOnScreen(frame, ahead);
    float aspect = float(frame->viewport.x) / float(frame->viewport.y);
    float glint = ahead ? exp(-pow((uv.x - sun.x) * aspect / 0.04, 2.0)) : 0.0;
    color = color * (1.0 - 0.6 * line) + crest * (color * 0.3 + 0.02 + sunLight * 0.25 * glint);
    return float4(color, 1.0);
}

// Where the waterline crosses column `x` of the screen, from 0 to 1 across:
// how far down the screen it is, from 0 at the top to 1 at the bottom; 0
// where the whole column is under water, 1 where none of it is. Found by
// halving: the near plane rises up the screen out of the water.
// In `waves`, how high the waves raise the water there over its resting
// level, where the waterline crosses, or the middle of the column where it
// does not.
float waterlineDown(Frame* frame, float x, out float waves)
{
    float2 size = float2(frame->viewport);
    float3 near;
    float surface;
    float3 absorb;
    float top = waterlineExact(frame, float2(x * size.x, 0.5), near, surface, absorb);
    float bottom = waterlineExact(frame, float2(x * size.x, size.y - 0.5), near, surface, absorb);
    float down = top < 0.0 ? 0.0 : 1.0;
    if (top >= 0.0 && bottom < 0.0)
    {
        float low = 0.0;
        float high = 1.0;
        for (uint i = 0; i < 14; i++)
        {
            float mid = (low + high) * 0.5;
            bool above = waterlineExact(frame, float2(x * size.x, mid * size.y), near, surface, absorb) >= 0.0;
            low = above ? mid : low;
            high = above ? high : mid;
        }
        down = (low + high) * 0.5;
    }
    float at = top < 0.0 || bottom >= 0.0 ? 0.5 : down;
    waterlineExact(frame, float2(x * size.x, at * size.y), near, surface, absorb);
    float resting;
    waves = waterSurface(frame, near, resting, absorb, true) ? surface - resting : 0.0;
    return down;
}

// How wet the camera's lens is, into texel 0 of the storage image
// push.output's first row: 1 under water, then drying over a couple of
// seconds once out; and into texel 0 of its second row, 1 while the camera
// is under water, which the passes after read (cameraUnder).
// And in texels 1 to LENS_FILM_COLUMNS, each a column of the screen, how
// far down the screen the film of water on the lens reaches up to, from 0
// at the top: up with the waterline at once, and when the water drops away,
// draining down after it, so a wave falling past the lens leaves a sheet of
// water sliding down it. Each from last frame's (push.textures.x;
// push.textures.y is 1 on the first frame, when there is none).
[shader("compute")]
[numthreads(64, 1, 1)]
void lensWetnessMain(uint3 id : SV_DispatchThreadID)
{
    Frame* frame = push.frame;
    if (id.x > LENS_FILM_COLUMNS)
    {
        return;
    }
    bool first = push.textures.y != 0;
    float before = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(id.x, 0, 0)).r;
    if (id.x == 0)
    {
        bool under = cameraUnderwater(frame);
        float now = under ? 1.0 : (first ? 0.0 : before) * exp(-frame->deltaTime / 1.2);
        storageImagesR32f[push.output][uint2(0, id.y)] = id.y == 0 ? saturate(now) : (under ? 1.0 : 0.0);
        return;
    }
    float waves;
    float line = waterlineDown(frame, (float(id.x) - 0.5) / float(LENS_FILM_COLUMNS), waves);
    // In the second row, how high the waves raise the water over this column of the near plane (waterlineAt).
    float film = first ? line : min(line, before + LENS_FILM_DRAIN * frame->deltaTime);
    storageImagesR32f[push.output][uint2(id.x, id.y)] = id.y == 0 ? film : waves;
}

// ---------------------------------------------------------------- Spray

// How far round the camera spray flies, in metres; it fades out over the
// last third of it.
static const float SPRAY_REACH = 30.0;
// How many places a drop tries for fresh foam to fly from.
static const uint SPRAY_TRIES = 4;

// A vertex of the spray over a Stream's rapids (particles::gather adds it as
// a system of its own for each Stream of water with rapids near the camera):
// drops thrown up where it runs white, carried on downstream and falling
// back. Each tries a few places along Stream push.list, of push.level
// points, for white water, the whiter the likelier.
[shader("vertex")]
ParticleOut streamSprayVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    WaterBody body = buffers()->waterBodies[push.list];
    uint slot = vertexId / 6;
    float2 corner = PARTICLE_CORNERS[vertexId % 6];
    ParticleOut none = particleNone(system, corner);
    float spawn;
    uint turn;
    if (!particleSpawn(system, slot, spawn, turn))
    {
        return none;
    }
    uint h = particleHash(system.seed ^ particleHash(slot ^ particleHash(turn * 7919u + 17u)));
    float life = lerp(system.lifetime.x, system.lifetime.y, particleRandom(h));
    float age = system.time - spawn;
    if (age > life)
    {
        return none;
    }
    StreamPoint p = buffers()->streamPoints[body.shape];
    bool found = false;
    for (uint attempt = 0; attempt < SPRAY_TRIES && !found; attempt++)
    {
        p = streamPointAt(body, particleRandom(h) * float(push.level - 1), push.level);
        found = particleRandom(h) < p.foam * p.foam;
    }
    if (!found)
    {
        return none;
    }
    float2 level = normalize(p.tangent.xz + float2(0.0, 1e-5));
    float3 from = p.position + float3(level.y, 0.0, -level.x) * (particleRandom(h) * 1.7 - 0.85) * p.width * 0.5;
    float3 way = normalize(float3(0.0, 1.0, 0.0) + p.tangent * 0.5 + anyWay(h) * 0.4);
    float3 velocity = way * lerp(system.speed.x, system.speed.y, particleRandom(h)) + p.tangent * p.speed * 0.4;
    float3 world = particleFlight(system, from, velocity, age, life);
    float fade = saturate((SPRAY_REACH * 2.0 - distance(from, frame->cameraPosition)) / SPRAY_REACH);
    return particlePlace(frame, system, world, age, age / life, corner, h, fade);
}

// A vertex of the sea's spray (particles::gather adds it as a system of its
// own): drops thrown up where foam is freshly made, by breaking crests and
// the surf, blown downwind and falling back. Each drop's place is in a
// square tiled over the sea, the copy of it nearest the camera, so a drop
// stays where it is as the camera moves; it flies only where the foam there
// is fresh now, the fresher the likelier, trying a few places.
[shader("vertex")]
ParticleOut sprayVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    uint slot = vertexId / 6;
    float2 corner = PARTICLE_CORNERS[vertexId % 6];
    ParticleOut none = particleNone(system, corner);
    float spawn;
    uint turn;
    if (!particleSpawn(system, slot, spawn, turn))
    {
        return none;
    }
    uint h = particleHash(system.seed ^ particleHash(slot ^ particleHash(turn * 7919u + 17u)));
    float life = lerp(system.lifetime.x, system.lifetime.y, particleRandom(h));
    float age = system.time - spawn;
    if (age > life)
    {
        return none;
    }
    // A few tries at a place with fresh foam, so the drops gather where the crests break rather than mostly
    // finding none.
    float tile = SPRAY_REACH * 2.0;
    float2 rest = 0.0;
    bool found = false;
    // Tiled from the level's middle, so a drop in flight stays where it is as the world's middle moves.
    float2 shift = levelShift(frame, frame->cameraPosition.xz, 4096.0);
    for (uint attempt = 0; attempt < SPRAY_TRIES && !found; attempt++)
    {
        float2 cell = float2(particleRandom(h), particleRandom(h)) * tile;
        rest = cell + tile * round((frame->cameraPosition.xz + shift - cell) / tile) - shift;
        float fresh = saturate(keptFoam(frame, rest).g * 1.5);
        found = particleRandom(h) < fresh;
    }
    if (!found)
    {
        return none;
    }
    float3 surface = float3(rest.x, frame->ocean.level, rest.y) + oceanMoved(frame, rest, 0.5, false, 1.0, seaDepth(frame, rest));
    float2 wind = windDirection(frame);
    float3 way = normalize(float3(wind.x * 0.6, 1.0, wind.y * 0.6) + anyWay(h) * 0.35);
    float3 world = particleFlight(system, surface, way * lerp(system.speed.x, system.speed.y, particleRandom(h)), age, life);
    float fade = saturate((SPRAY_REACH - distance(surface.xz, frame->cameraPosition.xz)) / (SPRAY_REACH / 3.0));
    return particlePlace(frame, system, world, age, age / life, corner, h, fade);
}
