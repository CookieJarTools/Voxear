// Voxel impostors (src/plant_voxels.rs): a plant of cubes in the middle distance drawn as the faces of a box round it
// that look towards the camera, and in each of their pixels the ray walked through the plant's own cubes, kept as a
// grid of cells, a byte each, with a bit for each block of 4x4x4 cells that has any, so the walk steps over empty
// space a block at a time. The cube the ray meets is shaded as the plant's mesh would be at that place, with its
// colour read from the model's texture as the mesh reads it, and writes its own depth, no nearer than the box's face,
// so the depth test still throws away what lies behind the depth drawn before. Into the sun's shadows the same: the
// box's faces towards the sun, the ray walked along the sunlight.
//
// The wind leans a plant of cubes as one sheared solid (leantWhole in wind.slang): the box is leant the same way, and
// the ray walked back through the lean, which is linear, so it stays a straight line. Its parts' own sway is left out
// this far off.

#include "shading.slang"

static const uint PLANT_BLOCK = 4;
// The most cells and blocks a ray steps through: across the largest grid's diagonal and back out of its blocks.
static const int PLANT_MOST_STEPS = 320;

// A plant's grid as src/plant_voxels.rs lays it out at word `at` of the grids' buffer.
struct PlantGrid
{
    int3 size;
    float cube;
    float3 corner;
    uint blocks;
    uint cells;
    uint uvs;
    int3 blockCount;
};

PlantGrid plantGrid(uint at)
{
    uint* w = buffers()->plantVoxels + at;
    PlantGrid g;
    g.size = int3(w[0], w[1], w[2]);
    g.cube = asfloat(w[3]);
    g.corner = float3(asfloat(w[4]), asfloat(w[5]), asfloat(w[6]));
    g.blocks = w[7];
    g.cells = w[8];
    g.uvs = w[9];
    g.blockCount = int3(w[10], w[11], w[12]);
    return g;
}

bool plantBlockFull(PlantGrid g, int3 block)
{
    uint index = uint(block.x + g.blockCount.x * (block.y + g.blockCount.y * block.z));
    return ((buffers()->plantVoxels[g.blocks + index / 32] >> (index % 32)) & 1u) != 0;
}

uint plantCell(PlantGrid g, int3 cell)
{
    uint index = uint(cell.x + g.size.x * (cell.y + g.size.y * cell.z));
    return (buffers()->plantVoxels[g.cells + index / 4] >> (index % 4 * 8)) & 0xFFu;
}

// Where in the model's texture a cell's colour `color` (one more than its place) is read from.
float2 plantUv(PlantGrid g, uint color)
{
    uint packed = buffers()->plantVoxels[g.uvs + color - 1];
    return float2(packed & 0xFFFFu, packed >> 16) / 65535.0;
}

// How far the wind and pushes lean a plant of cubes whole for each metre up from its foot, at `time` (wholeOffset in
// wind.slang, with no part's own sway): none for a plant that does not bend, or in a virtual shadow page, which is
// kept with plants at rest.
float3 plantLean(Frame* frame, Instance instance, float time, bool atRest)
{
    Material material = buffers()->materials[instance.material];
    float windBend = material.windBend * frame->wind.bend;
    if (atRest || windBend <= 0.0 || (material.flags & MATERIAL_PIXELS) == 0)
    {
        return 0.0;
    }
    Mesh mesh = buffers()->meshes[instance.mesh];
    float height = plantHeight(instance, mesh);
    float3 foot = instance.model.c3.xyz;
    return wholeOffset(frame, windBend, foot, height, length(instance.model.c1.xyz), foot + float3(0.0, 1.0, 0.0), 0u, time);
}

float3 leant(float3 world, float3 foot, float3 lean)
{
    return world + lean * (world.y - foot.y);
}

float3 unleant(float3 world, float3 foot, float3 lean)
{
    return world - lean * ((world.y - foot.y) / (1.0 + lean.y));
}

float3 unleantWay(float3 way, float3 lean)
{
    return way - lean * (way.y / (1.0 + lean.y));
}

// The model's space from the world's: its 3x3's inverse is the transpose of its normal matrix.
float3 plantLocalWay(Instance instance, float3 way)
{
    return float3(dot(instance.normal0.xyz, way), dot(instance.normal1.xyz, way), dot(instance.normal2.xyz, way));
}

// The `index`th impostor of the view's list, and its grid.
Instance plantImpostor(uint index, out uint instanceIndex, out PlantGrid grid)
{
    instanceIndex = buffers()->plantVoxelList[index];
    Instance instance = buffers()->instances[instanceIndex];
    grid = plantGrid(asuint(instance.lodScreen0.x));
    return instance;
}

// Corner `vertexId` of the faces of a grid's box that look towards `toward` (in the grid's own cells), as six
// vertices a face for each of the three axes: a face whose axis `toward` lies within, or that looks away, is put
// out of view, so nothing of it is drawn.
float3 plantBoxCorner(PlantGrid grid, uint vertexId, float3 toward, out bool shown)
{
    uint axis = vertexId / 6;
    uint corner = vertexId % 6;
    // Two triangles: corners 0 1 2 and 0 2 3 of the face.
    static const uint QUAD[6] = { 0, 1, 2, 0, 2, 3 };
    uint q = QUAD[corner];
    uint u = (axis + 1) % 3;
    uint v = (axis + 2) % 3;
    float3 size = float3(grid.size);
    float3 cell = 0.0;
    shown = toward[axis] != 0.0;
    cell[axis] = toward[axis] > 0.0 ? size[axis] : 0.0;
    cell[u] = (q == 1 || q == 2) ? size[u] : 0.0;
    cell[v] = q >= 2 ? size[v] : 0.0;
    return grid.corner + cell * grid.cube;
}

// Which way each of a box's faces is seen from: +1 for its high face, -1 for its low one, 0 for neither, from a point
// `eye` in the model's space, or along a way `along` the light travels (`eye` then unused).
float3 plantSeenSides(PlantGrid grid, float3 eye, float3 along, bool directional)
{
    float3 low = grid.corner;
    float3 high = grid.corner + float3(grid.size) * grid.cube;
    float3 none = float3(0.0);
    if (directional)
    {
        return select(along < 0.0, float3(1.0), select(along > 0.0, float3(-1.0), none));
    }
    return select(eye > high, float3(1.0), select(eye < low, float3(-1.0), none));
}

struct PlantVoxelVertex
{
    float4 position : SV_Position;
    // Where on the box's face, in the world, leant as the plant is.
    float3 world : POSITION;
    nointerpolation uint instance : INSTANCE;
    float cuts[2] : SV_ClipDistance;
};

// What a ray meets in a grid.
struct PlantHit
{
    float t;
    uint color;
    int axis;
    int3 cell;
};

// The ray from `from` along `way`, both in the grid's cells, walked through the grid until it meets a cell with a
// cube: a block at a time where a block has none.
bool plantWalk(PlantGrid grid, float3 from, float3 way, out PlantHit hit)
{
    hit = (PlantHit)0;
    float3 size = float3(grid.size);
    float3 tiny = select(way < 0.0, float3(-1e-7), float3(1e-7));
    float3 safe = select(abs(way) < 1e-7, tiny, way);
    // Worked out without fused steps, as everything a ray's cells come from, so the depth pass and the shading pass
    // meet the same cube at every pixel, even where a ray grazes a cube's side.
    precise float3 inverse = 1.0 / safe;
    precise float3 a = (0.0 - from) * inverse;
    precise float3 b = (size - from) * inverse;
    float3 entering = min(a, b);
    float3 leaving = max(a, b);
    float enter = max(max(entering.x, entering.y), max(entering.z, 0.0));
    float leave = min(min(leaving.x, leaving.y), leaving.z);
    if (enter >= leave)
    {
        return false;
    }
    int axis = entering.x >= entering.y && entering.x >= entering.z ? 0 : (entering.y >= entering.z ? 1 : 2);
    float t = enter;
    float3 ahead = select(way > 0.0, float3(1.0), float3(0.0));
    for (int i = 0; i < PLANT_MOST_STEPS; i++)
    {
        precise float3 at = from + way * (t + 1e-4);
        int3 cell = clamp(int3(floor(at)), int3(0, 0, 0), grid.size - 1);
        int3 block = cell / int(PLANT_BLOCK);
        float3 low;
        float wide;
        if (!plantBlockFull(grid, block))
        {
            low = float3(block * int(PLANT_BLOCK));
            wide = float(PLANT_BLOCK);
        }
        else
        {
            uint color = plantCell(grid, cell);
            if (color != 0)
            {
                hit.t = t;
                hit.color = color;
                hit.axis = axis;
                hit.cell = cell;
                return true;
            }
            low = float3(cell);
            wide = 1.0;
        }
        precise float3 exits = (low + ahead * wide - from) * inverse;
        axis = exits.x <= exits.y && exits.x <= exits.z ? 0 : (exits.y <= exits.z ? 1 : 2);
        t = exits[axis];
        if (t >= leave)
        {
            return false;
        }
    }
    return false;
}

// The impostor `instanceId` of the view's list as the camera sees it.
[shader("vertex")]
PlantVoxelVertex plantVoxelVertex(uint vertexId : SV_VertexID, uint instanceId : SV_InstanceID)
{
    Frame* frame = push.frame;
    uint index;
    PlantGrid grid;
    Instance instance = plantImpostor(instanceId, index, grid);
    float3 foot = instance.model.c3.xyz;
    float3 lean = plantLean(frame, instance, frame->time, false);
    // The eye in the plant's own space, with the lean taken back out.
    float3 eye = unleant(eyeFor(frame, foot), foot, lean);
    float3 eyeLocal = plantLocalWay(instance, eye - foot);
    bool shown;
    float3 sides = plantSeenSides(grid, eyeLocal, 0.0, false);
    float3 local = plantBoxCorner(grid, vertexId, sides, shown);
    float3 world = leant(transform(instance.model, float4(local, 1.0)).xyz, foot, lean);
    PlantVoxelVertex o;
    o.position = shown ? transform(frame->viewProj, float4(world, 1.0)) : float4(2.0, 2.0, 2.0, 1.0);
    o.world = world;
    o.instance = index;
    o.cuts[0] = cutAt(frame, world);
    o.cuts[1] = clipAt(frame, world);
    return o;
}

// The cube the camera's ray through this pixel meets in an impostor, as the surface shading takes it; false where it
// meets none. `depth` is where it is in the frame's depth.
bool plantVoxelSurface(PlantVoxelVertex input, out VertexOut surface, out float depth)
{
    Frame* frame = push.frame;
    surface = (VertexOut)0;
    depth = 0.0;
    Instance instance = buffers()->instances[input.instance];
    PlantGrid grid = plantGrid(asuint(instance.lodScreen0.x));
    float3 foot = instance.model.c3.xyz;
    float3 lean = plantLean(frame, instance, frame->time, false);
    // The ray through the pixel's middle from the frame's matrices, not from the box's face as it was drawn: the depth
    // pass and the shading pass then walk the very same ray, and meet the same cube even where it grazes one's side.
    float2 ndc = input.position.xy / float2(frame->viewport) * 2.0 - 1.0;
    float4 near = transform(frame->eyeRays, float4(ndc, 1.0, 1.0));
    precise float3 fromEye = near.xyz / near.w;
    bool flat = isOrthographic(frame);
    precise float3 start = flat ? frame->cameraPosition + fromEye : frame->cameraPosition;
    precise float3 way = flat ? frame->cameraForward : fromEye;
    // Into the grid's cells: the lean taken out, then the model's turn and scale, then the cells' size and corner.
    precise float3 from = (plantLocalWay(instance, unleant(start, foot, lean) - foot) - grid.corner) / grid.cube;
    precise float3 along = plantLocalWay(instance, unleantWay(way, lean)) / grid.cube;
    PlantHit hit;
    if (!plantWalk(grid, from, along, hit))
    {
        return false;
    }
    float3 localHit = (from + along * hit.t) * grid.cube + grid.corner;
    float3 unleantHit = transform(instance.model, float4(localHit, 1.0)).xyz;
    float3 world = leant(unleantHit, foot, lean);
    float3 face = 0.0;
    face[hit.axis] = along[hit.axis] > 0.0 ? -1.0 : 1.0;
    float3 normal = normalizeOr(instance.normal0.xyz * face.x + instance.normal1.xyz * face.y + instance.normal2.xyz * face.z, float3(0.0, 1.0, 0.0));
    // Where the cube's place was a frame ago, the plant moved and leant as it was then.
    float3 leanBefore = plantLean(frame, instance, frame->time - frame->deltaTime, false);
    float3 before = transform(instance.prevModel, float4(localHit, 1.0)).xyz;
    before = leant(before, instance.prevModel.c3.xyz, leanBefore);

    surface.position = input.position;
    surface.worldPosition = world;
    surface.normal = normal;
    surface.tangent = float4(abs(normal.y) > 0.9 ? float3(1.0, 0.0, 0.0) : normalize(cross(float3(0.0, 1.0, 0.0), normal)), 1.0);
    surface.uv = plantUv(grid, hit.color);
    surface.material = instance.material;
    surface.lod = 0;
    surface.instance = input.instance;
    surface.fade = 0;
    surface.cluster = 0;
    surface.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    surface.previousClip = transform(frame->prevViewProj, float4(before, 1.0));
    surface.moved = world - unleantHit;
    surface.hidden = 0.0;
    surface.lightmapUv = 0.0;
    surface.varying = varyingAt(frame, surface, foot);
    float4 clip = transform(frame->viewProj, float4(world, 1.0));
    depth = clip.z / clip.w;
    return true;
}

struct PlantVoxelDepthOut
{
    float4 surface : SV_Target0;
    float id : SV_Target1;
    // No nearer than the box's face, which the depth test was made against first: the depth is reversed, near high.
    float depth : SV_DepthLessEqual;
};

[shader("fragment")]
PlantVoxelDepthOut plantVoxelDepth(PlantVoxelVertex input)
{
    // Cubes at least a pixel across, so the sharpest pictures are the right ones; nearer neighbours may have missed.
    sampleSharpest = true;
    VertexOut surface;
    float depth;
    if (!plantVoxelSurface(input, surface, depth))
    {
        discard;
    }
    DepthOut drawn = depthSurface(surface, true);
    PlantVoxelDepthOut o;
    o.surface = drawn.surface;
    o.id = drawn.id;
    o.depth = depth;
    return o;
}

struct PlantVoxelOut
{
    float4 color : SV_Target0;
    float2 velocity : SV_Target1;
    float depth : SV_DepthLessEqual;
};

[shader("fragment")]
PlantVoxelOut plantVoxelOpaque(PlantVoxelVertex input)
{
    // Cubes at least a pixel across, so the sharpest pictures are the right ones; nearer neighbours may have missed.
    sampleSharpest = true;
    VertexOut surface;
    float depth;
    if (!plantVoxelSurface(input, surface, depth))
    {
        discard;
    }
    FragmentOut shaded = shadeSurface(surface, true);
    PlantVoxelOut o;
    o.color = shaded.color;
    o.velocity = shaded.velocity;
    // A few steps of the float nearer, so the pass over the depth passes' depth, tested nearer or equal, keeps it
    // where the two shaders worked the same depth out a step apart (voxelLitDepth in voxels.slang).
    o.depth = asfloat(asuint(depth) + 16u);
    return o;
}

struct PlantVoxelShadowVertex
{
    float4 position : SV_Position;
    float3 world : POSITION;
    nointerpolation uint instance : INSTANCE;
};

// The faces of an impostor's box towards the sun, into a cascade (push.list) or a virtual shadow page (push.level).
// Those that cast no shadow are at the list's end, and are not drawn.
[shader("vertex")]
PlantVoxelShadowVertex plantVoxelShadowVertex(uint vertexId : SV_VertexID, uint instanceId : SV_InstanceID)
{
    Frame* frame = push.frame;
    uint index;
    PlantGrid grid;
    Instance instance = plantImpostor(instanceId, index, grid);
    float3 foot = instance.model.c3.xyz;
    float3 lean = plantLean(frame, instance, frame->time, push.level >= VSM_PAGE_VIEW);
    float3 sun = plantLocalWay(instance, unleantWay(frame->sunDirection, lean));
    bool shown;
    float3 sides = plantSeenSides(grid, 0.0, sun, true);
    float3 local = plantBoxCorner(grid, vertexId, sides, shown);
    float3 world = leant(transform(instance.model, float4(local, 1.0)).xyz, foot, lean);
    PlantVoxelShadowVertex o;
    Mat4 viewProj = shadowViewProj(frame, push.list, push.level);
    o.position = shown ? transform(viewProj, float4(world, 1.0)) : float4(2.0, 2.0, 2.0, 1.0);
    o.world = world;
    o.instance = index;
    return o;
}

// The cube sunlight meets first along this texel's ray through the box; its depth pushed a quarter of a cube on
// along the sunlight, as the shadow passes' depth bias pushes the rest, which a written depth does not take.
[shader("fragment")]
float plantVoxelShadowFragment(PlantVoxelShadowVertex input) : SV_DepthGreaterEqual
{
    Frame* frame = push.frame;
    Instance instance = buffers()->instances[input.instance];
    PlantGrid grid = plantGrid(asuint(instance.lodScreen0.x));
    float3 foot = instance.model.c3.xyz;
    float3 lean = plantLean(frame, instance, frame->time, push.level >= VSM_PAGE_VIEW);
    float3 sun = frame->sunDirection;
    float3 from = (plantLocalWay(instance, unleant(input.world, foot, lean) - foot) - grid.corner) / grid.cube;
    float3 along = plantLocalWay(instance, unleantWay(sun, lean)) / grid.cube;
    from -= along * (0.02 / max(length(along), 1e-6));
    PlantHit hit;
    if (!plantWalk(grid, from, along, hit))
    {
        discard;
    }
    float3 localHit = (from + along * hit.t) * grid.cube + grid.corner;
    float3 world = leant(transform(instance.model, float4(localHit, 1.0)).xyz, foot, lean);
    world += sun * (grid.cube * length(instance.model.c1.xyz) * 0.25);
    float4 clip = transform(shadowViewProj(frame, push.list, push.level), float4(world, 1.0));
    return clip.z / clip.w;
}
