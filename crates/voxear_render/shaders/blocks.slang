// Worlds of blocks (src/blocks.rs): each quad of a chunk's faces two words (voxear_terrain::blocks::mesh), six
// vertices made of it here from their number, as no vertex buffer holds them: where it starts in its chunk, how many
// blocks it spans across and up its face, which way it faces, its surface, how dark each corner is, and its chunk's
// number in the world's pool, which finds where the chunk is. A quad is split along the diagonal between its lighter
// corners, so its shading runs smoothly across it.
//
// Its faces are shaded by shading.slang's fragment shaders, as the terrain's are: each face with its surface's
// material, its pictures repeated each block, darker at the corners blocks close in. A face whose material is cut
// out is drawn only where its picture is solid, in the depth pass as in the shaded one, and casts a shadow only there.
//
// A loose quad (block_quads.slang, loosePoint) is a sheet of a bushy block's leaves or of a vine, drawn with its
// block's picture where that is cut out and else as small square leaves from whole-number hashes (blockSheetLook),
// cut out alike in the depth pass, the shaded one and the sun's shadows.
//
// A world drawn smooth (voxear_terrain::blocks::smooth) holds triangles' corners in place of quads, two pairs of words
// each, a vertex each: where it is in its chunk and the chunk's number, then the way the ground faces there and the
// surfaces of the ground there for its top, sides and bottom, which its fragments blend by the way they face. A
// triangle's corners may be of three kinds of ground: its fragments blend them by how near each corner they are.

#define TERRAIN_SHADING
// Faces of worlds of blocks, which the depth pass tells from a terrain's in each pixel's surface id.
#define BLOCK_FACES
#include "shading.slang"
#include "block_quads.slang"

// How far a swaying corner moves at wind strength 1, as a share of a block, and the furthest it ever does.
static const float BLOCK_SWAY = 0.07;
static const float BLOCK_SWAY_MOST = 0.22;
// How far a swaying corner is pushed aside by what passes through it at a push of 1, as a share of a block, and the
// furthest the wind and a push together ever move it.
static const float BLOCK_PUSH = 0.35;
static const float BLOCK_MOVE_MOST = 0.45;
// How far towards the sun a leaf block's face lit as foliage takes the sunlit side's shadow, in blocks: past the far
// side of its own block, slanted sun and all.
static const float BLOCK_LEAF_DEPTH = 1.5;

// One of a world's tint points, its near ones' or after them `from` its far ones': its tint `kind` (1 grass, 2
// foliage), each part out of 2.
float3 blockTintPoint(BlockWorld world, uint from, int2 at, uint kind)
{
    uint packed = world.tints[from + (uint(at.y) * world.tintSize + uint(at.x)) * 2 + kind - 1];
    return float3(packed & 0xFF, (packed >> 8) & 0xFF, (packed >> 16) & 0xFF) * (2.0 / 255.0);
}

// Where `place`, in metres from the world's corner, falls among a world's tint points: its near ones', or past them
// its far ones' `from` on, where it has them, and past those the nearest at their edge; the point before it each
// way, and how far on to the next.
void blockTintLattice(BlockWorld world, float3 place, out uint from, out int2 low, out float2 f)
{
    float last = float(world.tintSize - 1);
    float2 at = place.xz / (BLOCK_TINT_STEP * world.blockSize) - float2(world.tintCorner);
    from = 0;
    bool past = any(at < 0.0) || any(at > last);
    if (past && world.farTintCorner.x != int(0x80000000))
    {
        at = place.xz / (BLOCK_TINT_STEP * BLOCK_TINT_FAR * world.blockSize) - float2(world.farTintCorner);
        from = BLOCK_TINT_MOST * 2;
    }
    at = clamp(at, 0.0, last);
    low = int2(min(floor(at), last - 1.0));
    f = at - float2(low);
}

// The colour a face of surface `flags` takes at `place`, in metres from the world's corner, from the biomes round it:
// its tint read between the four points round it, so it fades smoothly from biome to biome. White for a face that
// takes none, or a world without tints.
float3 blockTint(BlockWorld world, uint flags, float3 place)
{
    uint kind = (flags >> TERRAIN_SURFACE_TINT_SHIFT) & 3;
    if (kind == 0 || kind > 2 || world.tintSize < 2)
    {
        return float3(1.0);
    }
    uint from;
    int2 low;
    float2 f;
    blockTintLattice(world, place, from, low, f);
    float3 nearer = lerp(blockTintPoint(world, from, low, kind), blockTintPoint(world, from, low + int2(1, 0), kind), f.x);
    float3 further = lerp(blockTintPoint(world, from, low + int2(0, 1), kind), blockTintPoint(world, from, low + int2(1, 1), kind), f.x);
    return lerp(nearer, further, f.y);
}

// What covers the ground at one of a world's tint points (voxear_terrain::blocks::generate::tints::cover_of): the
// plants' colour, linear, times how much side they show for each square metre, and that.
float4 blockCoverPoint(BlockWorld world, uint from, int2 at)
{
    uint index = from + (uint(at.y) * world.tintSize + uint(at.x)) * 2;
    uint grass = world.tints[index] >> 24;
    uint foliage = world.tints[index + 1] >> 24;
    float4 kept = float4(grass & 15, grass >> 4, foliage & 15, foliage >> 4) / 15.0;
    kept *= kept;
    float amount = kept.a * BLOCK_MOST_COVER;
    return float4(kept.rgb * amount, amount);
}

// What covers the ground at `place`, in metres from the world's corner, between the tint points round it, as
// blockCoverPoint gives it; none in a world without tints.
float4 blockCoverAt(BlockWorld world, float3 place)
{
    if (world.tintSize < 2)
    {
        return float4(0.0);
    }
    uint from;
    int2 low;
    float2 f;
    blockTintLattice(world, place, from, low, f);
    float4 nearer = lerp(blockCoverPoint(world, from, low), blockCoverPoint(world, from, low + int2(1, 0)), f.x);
    float4 further =
        lerp(blockCoverPoint(world, from, low + int2(0, 1)), blockCoverPoint(world, from, low + int2(1, 1)), f.x);
    return lerp(nearer, further, f.y);
}

// How far the plants on the ground at `position` have faded out with distance, from 0 where they are drawn to 1
// where they are gone.
float blockCoverGone(BlockWorld world, float3 position)
{
    float away = length(position - push.frame->cameraPosition);
    return saturate((away - world.cover.x) / max(world.cover.y, 1e-3));
}

// How strongly the closed-in foot of a side face over a covered step takes the plants' colour far off: the plants on
// the step in front hide the foot of the face, as high as they stand, which the corners' closing-in roughly follows.
static const float BLOCK_RISER_COVER = 1.6;

// How much the ground under the thickest cover is shaded by the plants on it.
static const float BLOCK_COVER_SHADE = 0.35;

// The share of the small cubes of a top under the thickest cover that stand as grass, far off.
static const float BLOCK_GRASS_CUBES = 0.55;

// How much lighter grass far off is than its plants' colour on average: they are seen lit through and from above,
// as they were where they faded out.
static const float BLOCK_GRASS_LIT = 1.3;

// How wide a patch of grass far off is, as a share of a block, and how much lighter or darker one is than another.
static const float BLOCK_GRASS_PATCH = 0.5;
static const float BLOCK_GRASS_PATCHY = 0.3;

// How many cells of grass a block's top is split into along each side, far off, where there are no small cubes to
// stand as grass.
static const float BLOCK_GRASS_CELLS = 8.0;

// How light the patch of grass a plant's size under `place` on top `index` is, as much as `faded` of the plants
// there are no longer drawn: some lighter and some darker, as the plants were, till the patches are too small to see.
float blockGrassPatch(BlockWorld world, uint index, TerrainSpot spot, float faded)
{
    float patch = world.blockSize * BLOCK_GRASS_PATCH;
    float shown = 1.0 - smoothstep(0.4, 0.8, max(length(spot.dx), length(spot.dy)) / patch);
    int3 key = int3(int(floor(spot.place.x / patch)), 0, int(floor(spot.place.z / patch)));
    float grain = blockGrain(key + int3(int(index) * 7919, 4243, 0));
    return lerp(1.0, 1.0 + BLOCK_GRASS_PATCHY * (grain * 2.0 - 1.0), shown * faded);
}

// Whether the cell of grass under `place` on top `index` stands, where `grass` of them do, its own number, and how
// much the pixel takes of it, less as the cells shrink under a pixel: grass far off where the small cubes are too
// small to show or the world has none, in its colour alone.
bool blockGrassCell(BlockWorld world, uint index, TerrainSpot spot, float grass, out float grain, out float shown)
{
    float cell = world.blockSize / BLOCK_GRASS_CELLS;
    shown = 1.0 - smoothstep(0.4, 0.8, max(length(spot.dx), length(spot.dy)) / cell);
    int3 key = int3(int(floor(spot.place.x / cell)), 0, int(floor(spot.place.z / cell)));
    grain = blockGrain(key + int3(int(index) * 7919, 31, 0));
    return blockGrain(key + int3(int(index) * 7919, 977, 0)) < grass;
}

// The top of a block plants grow on, at `position` in the world, with `cover` on it (blockCoverAt), its colour
// `base`, as it looks once the plants on it are too far off to be drawn: as much their colour as they would hide of
// it seen from the camera, their footprint from above and most of it along the ground, from where they begin to fade.
float3 blockCovered(BlockWorld world, float4 cover, float3 position, float3 base)
{
    float3 view = position - push.frame->cameraPosition;
    float gone = blockCoverGone(world, position);
    if (gone <= 0.0 || cover.a <= 0.0)
    {
        return base;
    }
    // From above they still hide the ground under them, about as much as they show of their side.
    float steep = abs(view.y) / max(length(view.xz), 1e-3);
    float hidden = 1.0 - exp(-cover.a * (1.0 + 1.0 / max(steep, 0.03)));
    return lerp(base, cover.rgb / cover.a * BLOCK_GRASS_LIT, hidden * gone);
}

// A number from 0 to 1 for a corner of the world's blocks, from whole numbers alone.
float blockCornerPhase(int3 corner)
{
    uint h = uint(corner.x) * 0x9E3779B1u ^ uint(corner.y) * 0x85EBCA77u ^ uint(corner.z) * 0xC2B2AE3Du;
    h ^= h >> 15;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12;
    h *= 0x297A2D39u;
    h ^= h >> 15;
    return float(h >> 8) / 16777216.0;
}

// How far the wind moves a corner of a block that sways, as leaves do, at `time`: downwind as hard as the wind and
// the gust over it blow, to and fro, across and up and down at a pace of the corner's own, so a crown of leaves
// stirs all over while a gust still crosses it whole; and aside, away from what passes through it at its height, as
// a bush parts round someone walking into it. Every face that meets at the corner moves it alike, and a corner a
// still block touches does not move (voxear_terrain::blocks::mesh), so nothing parts. As far as the game's foliage
// bends (Wind.bend).
float3 blockSway(Frame* frame, BlockWorld world, BlockPoint b, float time)
{
    Wind wind = frame->wind;
    if (!b.sways || wind.bend <= 0.0)
    {
        return 0.0;
    }
    // A sheet of leaves reaches out past its block, and moves further.
    float2 pushed = foliagePush(frame, b.world);
    float3 moved = float3(pushed.x, 0.0, pushed.y) * (BLOCK_PUSH * world.blockSize * b.reach);
    if (wind.strength > 0.0)
    {
        float3 along = float3(wind.direction.x, 0.0, wind.direction.y);
        float3 across = float3(-wind.direction.y, 0.0, wind.direction.x);
        float push = max(windPush(wind, levelPosition(frame, b.world, 4096.0).xz, time), 0.0);
        float phase = blockCornerPhase(b.corner) * 6.2831853;
        float stir = 0.4 + 0.6 * saturate(wind.turbulence);
        float to = sin(time * 2.1 + phase) * 0.6 + sin(time * 3.7 + phase * 1.7) * 0.4;
        float side = sin(time * 2.9 + phase * 2.3);
        float bob = sin(time * 3.3 + phase * 1.3);
        float reach = min(BLOCK_SWAY * push, BLOCK_SWAY_MOST) * world.blockSize * b.reach;
        float3 swayed = along * (0.5 + 0.5 * to * stir) + across * (side * 0.45 * stir);
        swayed.y += bob * 0.3 * stir;
        moved += swayed * reach;
    }
    moved *= wind.bend;
    float most = BLOCK_MOVE_MOST * world.blockSize * b.reach;
    float far = length(moved);
    return far > most ? moved * (most / far) : moved;
}

// Set in both of a pixel's words that say which face it shows, so that as floats they are ordinary numbers, which every
// GPU writes and reads bit for bit.
static const uint BLOCK_FACE_KNOWN = 0x40000000;
static const uint BLOCK_FACE_DEPTH = 0x3FFFFF;

// The second of them: the face's world, and the upper bits of its depth, by which a pixel something else was drawn over
// since is known.
uint blockFaceWord(uint world, float depth)
{
    return BLOCK_FACE_KNOWN | (world << 22) | ((asuint(depth) >> 10) & BLOCK_FACE_DEPTH);
}

[shader("vertex")]
VertexOut blockVertex(uint vertexId : SV_VertexID, uint runStart : SV_StartInstanceLocation)
{
    blockRunStart = runStart;
    Frame* frame = push.frame;
    BlockPoint b = blockPoint(vertexId);
    BlockWorld world = buffers()->blockWorlds[push.level - 1];
    // Leaves sway, now and as they were a frame ago, for their motion.
    float3 swayed = blockSway(frame, world, b, frame->time);
    float3 before = b.world + b.back + blockSway(frame, world, b, frame->time - frame->deltaTime);
    b.world += swayed;
    float4 at = float4(b.world, 1.0);
    VertexOut o;
    o.position = transform(frame->viewProj, at);
    o.worldPosition = b.world;
    o.cuts[0] = cutAt(push.frame, o.worldPosition);
    o.cuts[1] = clipAt(push.frame, o.worldPosition);
    o.normal = b.normal;
    o.tangent = float4(normalizeOr(float3(b.normal.y, -b.normal.x, 0.0), float3(1.0, 0.0, 0.0)), 1.0);
    // The corner's shading, for blockShading to darken by, and what a face that joins or takes another block's edge
    // keeps of the faces round it; for a loose quad, where it is on its sheet.
    // A face of a block of parts says so over that, with the way it faces as it rests (partPoint).
    o.uv = b.loose != 0 ? b.across : float2(b.shade, float(b.joins | (b.part << 20)));
    o.material = world.material;
    o.lod = blockLooseWord(b);
    o.instance = world.anchor;
    o.fade = 0;
    // Which world, for terrainShading (and a colour of its own in the meshlets view), and for a world of cubes which
    // chunk over it, for where its rings fade (blockRingHidden).
    // Its world, its chunk's slot, and for a face of a cube its edges that meet open air.
    o.cluster = (push.level - 1) | (b.slot << 8) | (b.edges << 24);
    if ((world.flags & BLOCKS_SMOOTH) != 0)
    {
        // Every vertex of a triangle carries all three corners' surfaces: the first's top, sides and bottom and the
        // second's top beside them, the second's sides and the third's top and sides over the world's number; and,
        // in place of a corner's shading, how much of the first and of the second corner it is.
        uint first = vertexId - vertexId % 3;
        uint a = smoothSurfaces(world, first);
        uint second = smoothSurfaces(world, first + 1);
        uint third = smoothSurfaces(world, first + 2);
        o.lod = (a & 0xFFFFFF) | ((second & 0xFF) << 24);
        o.cluster = (push.level - 1) | (((second >> 8) & 0xFF) << 8) | ((third & 0xFFFF) << 16);
        o.uv = float2(vertexId % 3 == 0 ? 1.0 : 0.0, vertexId % 3 == 1 ? 1.0 : 0.0);
    }
    o.currentClip = transform(frame->unjitteredViewProj, at);
    o.previousClip = transform(frame->prevViewProj, float4(before, 1.0));
    // Bounced light is read where the block stands, and a moving part's pictures where it rests; the sun's kept
    // shadow pages hold it unswayed.
    o.moved = swayed + b.posedBy;
    o.hidden = 0.0;
    // A world lit by the light kept for its blocks carries each corner's sky light and block light in place of a
    // lightmap's place, for terrainShading.
    o.lightmapUv = (world.flags & BLOCKS_LIT) != 0 ? b.lit : 0.0;
    // A world drawn smooth is never lit so, and its corners' words fill the rest: its chunk's slot, for where its
    // rings fade (blockRingHidden), goes there.
    if ((world.flags & BLOCKS_SMOOTH) != 0)
    {
        o.lightmapUv = float2(float(b.slot), 0.0);
    }
    o.tint = 0;
    o.varying = varyingAt(push.frame, o, 0.0);
    return o;
}

// Whether the small cubes sunk into a face of a cube may be seen out through at this pixel, past an edge of the face that
// meets the air (`edges` and `blocks` as blockCubes takes them): never further in from the edge than the ray to it runs
// along the face on its way down to the deepest of them.
bool blockOutlineNear(BlockWorld world, TerrainSurface drawn, float3 stands, float3 normal, uint edges, uint slot, uint extent)
{
    uint axis = abs(normal.x) > 0.5 ? 0 : (abs(normal.y) > 0.5 ? 1 : 2);
    uint u = axis == 2 ? 0 : axis + 1;
    uint v = axis == 0 ? 2 : axis - 1;
    int3 chunk = world.origins[slot].xyz * 32;
    // How many small cubes in from its sides toward -U, +U, -V and +V.
    float3 place = (stands - world.corner) / world.blockSize;
    float2 low = float2(chunk[u], chunk[v]) + float2(extent & 31, (extent >> 5) & 31);
    float2 high = low + float2((extent >> 10) & 31, (extent >> 15) & 31) + 1.0;
    float2 at = float2(place[u], place[v]);
    float4 inside = float4(at.x - low.x, high.x - at.x, at.y - low.y, high.y - at.y) * world.voxels;
    // How many the ray runs along each way before it is as deep as any small cube is sunk: grass sinks what it does not
    // stand on by one.
    float3 ray = -towardsEye(push.frame, stands);
    float down = max(-dot(ray, normal), 0.05);
    float relief = drawn.relief >= 0.0 ? drawn.relief : world.relief;
    float deepest = clamp(round(relief), 1.0, float(BLOCK_RELIEF_DEEPEST));
    float2 run = float2(ray[u], ray[v]) * (deepest / down);
    float4 reached = float4(-run.x, run.x, -run.y, run.y) + 0.01;
    bool4 open = (uint4(edges) & uint4(1, 2, 4, 8)) != 0;
    return any(open & (reached >= inside));
}

// For a face that joins those of its block beside it, where on its surface's pictures the spot is read. The pictures
// are five tiles side by side: the face alone, its border all round; filled, with none; joined left and right;
// joined up and down; and joined all round with its inner corners showing. Each quarter of the face is that quarter
// of the tile its own three neighbours make it: the one beside it, the one above or below it, and the one between
// them. `joins` says which of the eight faces round it the face is joined to (voxear_terrain::blocks::mesh::JOINS),
// along its picture as terrainSide lays it. A far ring's block, `level` times doubled, is one face still: a tile
// lies over the whole of it. Any other face's spot comes back as it is.
TerrainSpot blockJoined(BlockWorld world, uint index, TerrainSpot spot, float3 normal, uint joins, uint level)
{
    TerrainSurface surface = world.surfaces[min(index, world.surfaceCount - 1)];
    Material material = buffers()->materials[surface.material];
    if ((material.flags & MATERIAL_CONNECTED) == 0)
    {
        return spot;
    }
    uint side = abs(normal.y) > 0.5 ? 0 : (abs(normal.x) > 0.5 ? 1 : 2);
    float blocks = float(1u << level);
    float2 within = frac(terrainSide(spot.place, side) * surface.uvScale / blocks);
    bool right = within.x >= 0.5;
    bool lower = within.y >= 0.5;
    bool beside = ((joins >> (right ? 1 : 0)) & 1) != 0;
    bool above = ((joins >> (lower ? 3 : 2)) & 1) != 0;
    bool between = ((joins >> (4 + (right ? 1 : 0) + (lower ? 2 : 0))) & 1) != 0;
    float tile = beside ? (above ? (between ? 1.0 : 4.0) : 2.0) : (above ? 3.0 : 0.0);
    // Half a pixel in from the tile's sides, so a smoothed picture takes nothing from the tile beside it.
    uint width, height;
    textures[NonUniformResourceIndex(material.baseColorTexture)].GetDimensions(width, height);
    float edge = 2.5 / float(max(width, 5));
    float2 read = float2((tile + clamp(within.x, edge, 1.0 - edge)) / 5.0, within.y) / surface.uvScale;
    // Back to a place terrainSide reads there, and a fifth as fast along the tiles.
    TerrainSpot joined = spot;
    joined.dx /= blocks;
    joined.dy /= blocks;
    if (side == 0)
    {
        joined.place.x = read.x;
        joined.place.z = -read.y;
        joined.dx.x *= 0.2;
        joined.dy.x *= 0.2;
    }
    else if (side == 1)
    {
        joined.place.z = read.x;
        joined.place.y = -read.y;
        joined.dx.z *= 0.2;
        joined.dy.z *= 0.2;
    }
    else
    {
        joined.place.x = read.x;
        joined.place.y = -read.y;
        joined.dx.x *= 0.2;
        joined.dy.x *= 0.2;
    }
    return joined;
}

// A number from 0 to 1 for a whole-number place and a number of its own, from whole numbers alone.
float blockFringeGrain(int2 place, uint salt)
{
    uint h = uint(place.x) * 0x9E3779B1u ^ uint(place.y) * 0x85EBCA77u ^ salt * 0xC2B2AE3Du;
    h ^= h >> 15;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12;
    h *= 0x297A2D39u;
    h ^= h >> 15;
    return float(h >> 8) / 16777216.0;
}

// How far in from an edge the block beside it creeps there, in pixels of a sixteen-pixel block: by the pixel `along`
// the edge, so its fringe has teeth of uneven length, longer and shorter over a few pixels at a time and each a
// little its own; for a smoothed picture, run smoothly from tooth to tooth.
float blockFringeReach(float along, int row, uint salt, bool sharp)
{
    // A picture of sharp pixels creeps a whole pixel at a time: read at the pixel's middle.
    float at = sharp ? floor(along) + 0.5 : along;
    float low = floor(at - 0.5);
    float t = at - 0.5 - low;
    float own = lerp(blockFringeGrain(int2(int(low), row), salt), blockFringeGrain(int2(int(low) + 1, row), salt), t);
    if (sharp)
    {
        own = blockFringeGrain(int2(int(floor(along)), row), salt);
    }
    // And over four pixels at a time.
    float wide = at / 4.0;
    float first = floor(wide - 0.5);
    float s = wide - 0.5 - first;
    s = s * s * (3.0 - 2.0 * s);
    float swell = lerp(blockFringeGrain(int2(int(first), row), salt + 16), blockFringeGrain(int2(int(first) + 1, row), salt + 16), s);
    // Spread out from the middle, where the two together would mostly lie: an edge that wanders, not a straight
    // one with nicks in it.
    float both = saturate((swell * 0.65 + own * 0.35 - 0.5) * 1.9 + 0.5);
    return lerp(0.6, 5.4, both);
}

// How much of surface `over`, a block beside this face in its plane that lies higher in the order of blocks, shows
// at the spot: its picture carried on a few ragged pixels over this face's edge, from each of the `edges` it lies
// beside (left, right, up and down, a bit each, along the picture as terrainSide lays it), or, with none, from
// each of the `corners` it touches (up left, up right, down left, down right). A picture drawn with sharp pixels, or a
// block of a colour alone, creeps in whole pixels; a smoothed one over a soft edge. Far off, where its pixels are
// smaller than the screen's, the stepped fringe gives way to the soft one, which does not shimmer.
float blockFringe(BlockWorld world, uint over, TerrainSpot spot, float3 normal, uint edges, uint corners)
{
    TerrainSurface surface = world.surfaces[min(over, world.surfaceCount - 1)];
    Material material = buffers()->materials[surface.material];
    uint width, height;
    textures[NonUniformResourceIndex(material.baseColorTexture)].GetDimensions(width, height);
    bool pictured = height > 2;
    bool sharp = !pictured || (material.flags & MATERIAL_PIXELS) != 0;
    float cells = sharp && pictured ? float(height) : 16.0;
    // A pixel of a sixteen-pixel block, in the picture's own.
    float unit = cells / 16.0;
    uint side = abs(normal.y) > 0.5 ? 0 : (abs(normal.x) > 0.5 ? 1 : 2);
    float2 uv = terrainSide(spot.place, side) * surface.uvScale;
    int2 block = int2(floor(uv));
    float2 flowing = frac(uv) * cells;
    float2 stepped = floor(flowing) + 0.5;
    // How many of the picture's pixels one of the screen's covers: past one, the steps cannot be told apart.
    float2 slope = max(abs(terrainSide(spot.dx, side)), abs(terrainSide(spot.dy, side))) * surface.uvScale * cells;
    float distant = sharp ? saturate(max(slope.x, slope.y) * 1.5 - 0.5) : 1.0;
    float cover = 0.0;
    for (uint turn = (distant >= 1.0 ? 1 : 0); turn < (distant <= 0.0 ? 1 : 2); turn++)
    {
        bool steps = turn == 0;
        float2 at = steps ? stepped : flowing;
        float soft = 0.75 * unit;
        float most = 0.0;
        if (edges == 0)
        {
            // From corners alone: a small rounded patch of each.
            for (uint corner = 0; corner < 4; corner++)
            {
                if (((corners >> corner) & 1) == 0)
                {
                    continue;
                }
                float2 origin = float2((corner & 1) != 0 ? cells : 0.0, (corner & 2) != 0 ? cells : 0.0);
                float reach = lerp(1.6, 3.6, blockFringeGrain(block, 5 + corner)) * unit;
                float away = length(at - origin);
                most = max(most, steps ? (away < reach ? 1.0 : 0.0) : smoothstep(reach + soft, reach - soft, away));
            }
        }
        else
        {
            // Left, right, up, down: how far it is from that edge, and which pixel along it.
            float4 away = float4(at.x, cells - at.x, at.y, cells - at.y);
            float4 along = float4(at.y, at.y, at.x, at.x) / unit;
            int4 row = int4(block.x, block.x + 1, block.y, block.y + 1);
            int4 column = int4(block.y, block.y, block.x, block.x);
            for (uint edge = 0; edge < 4; edge++)
            {
                if (((edges >> edge) & 1) == 0)
                {
                    continue;
                }
                // Each tooth by the pixel along the edge in the whole world, and by which edge of which block.
                float place = along[edge] + float(column[edge]) * 16.0;
                float reach = blockFringeReach(place, row[edge], edge / 2, steps) * unit;
                float shown = steps ? (away[edge] < reach ? 1.0 : 0.0) : smoothstep(reach + soft, reach - soft, away[edge]);
                most = max(most, shown);
            }
        }
        cover += most * (steps ? 1.0 - distant : distant);
    }
    return cover;
}

// Where the picture of surface `over` is read for its fringe over a face's side, from the `edges` or `corners`
// blockFringe takes: where it creeps from above or below, mirrored across that edge, so the fringe carries the rows
// of its picture next to the edge. Read on past the edge, a side's picture would start again from its far side: under
// grass, the green lip along its top. Along a side, and on tops and bottoms, a picture runs on from block to block.
TerrainSpot blockFringeSpot(BlockWorld world, uint over, TerrainSpot spot, float3 normal, uint edges, uint corners)
{
    if (abs(normal.y) > 0.5)
    {
        return spot;
    }
    // Down a side's picture (terrainSide): from its top at the whole number.
    float scale = world.surfaces[min(over, world.surfaceCount - 1)].uvScale;
    float down = -spot.place.y * scale;
    float top = floor(down);
    bool upper = down - top < 0.5;
    bool fromAbove = edges != 0 ? (edges & 4) != 0 : (corners & 3) != 0;
    bool fromBelow = edges != 0 ? (edges & 8) != 0 : (corners & 12) != 0;
    if (upper ? !fromAbove : !fromBelow)
    {
        return spot;
    }
    float edge = upper ? top : top + 1.0;
    // Half a pixel in from the edge, so a smoothed picture takes nothing from its far side there either.
    Material material = buffers()->materials[world.surfaces[min(over, world.surfaceCount - 1)].material];
    uint width, height;
    textures[NonUniformResourceIndex(material.baseColorTexture)].GetDimensions(width, height);
    float inset = 0.5 / float(max(height, 1u));
    float read = upper ? min(2.0 * edge - down, edge - inset) : max(2.0 * edge - down, edge + inset);
    TerrainSpot mirrored = spot;
    mirrored.place.y = -read / scale;
    mirrored.dx.y = -spot.dx.y;
    mirrored.dy.y = -spot.dy.y;
    return mirrored;
}

// A cube's face's surface, or a loose quad's with what its fragments need: which kind it is (1 a sheet of leaves,
// 2 a vine's), which sheet, how open its block is and its own number.
uint blockLooseWord(BlockPoint b)
{
    if (b.loose == 0)
    {
        // A cube's face: over its surface, the blocks it spans, for where its outline may be cut (blockCubes).
        return b.surface | (b.extent << 12);
    }
    return (b.surface & 0xFF) | ((b.loose - BLOCK_TUFT + 1) << 8) | (b.sheet << 10) | (b.open << 14) | (b.seed << 16);
}

// A number from 0 to 1 for a cell of a sheet, from whole numbers alone.
float sheetGrain(uint seed, int2 cell, uint salt)
{
    uint h = seed * 0x9E3779B1u ^ uint(cell.x) * 0x85EBCA77u ^ uint(cell.y) * 0xC2B2AE3Du ^ salt * 0x27D4EB2Fu;
    h ^= h >> 15;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12;
    h *= 0x297A2D39u;
    h ^= h >> 15;
    return float(h >> 8) / 16777216.0;
}

// How a loose quad looks at `uv` across and up its sheet: its colour, and in alpha whether it is there at all (1)
// or cut away (0). `word` is blockLooseWord's, `across` and `down` how `uv` changes to the next pixel, and `high`
// how many blocks up from the world's corner the spot is.
//
// A sheet is cut into square cells, as many to a block as its picture has pixels up to 16 (or the world's small
// cubes, or 16 for leaves and 8 for a vine). A sheet of leaves is whole in its middle and thins out to its edge, cell by cell, so its outline is ragged
// and the block's cube shows no straight edge. With a picture that is cut out, the picture's own clear parts are
// cut away too; with none, each cell is a leaf in one of four shades of the block's colour. A vine with no cut-out
// picture is strands running down its whole length, each with leaves to either side, ending at different heights
// at its foot. Far off, cells are taken two, four or eight together, so they never get smaller than a pixel.
float4 blockSheetLook(BlockWorld world, uint word, float2 uv, float2 across, float2 down, float high)
{
    uint kind = (word >> 8) & 3;
    uint sheet = (word >> 10) & 15;
    uint open = (word >> 14) & 3;
    uint seed = word >> 16;
    TerrainSurface surface = world.surfaces[min(word & 0xFF, world.surfaceCount - 1)];
    Material material = buffers()->materials[surface.material];
    uint width, tall;
    textures[NonUniformResourceIndex(material.baseColorTexture)].GetDimensions(width, tall);
    bool pictured = width > 2;
    bool cutOut = pictured && material.alphaCutoff > 0.0;
    float2 size = blockSheetSize(kind == 1 ? BLOCK_TUFT : BLOCK_VINE, sheet);
    // A vine's strands and leaves are twice as large as a tuft's leaves.
    float fine = kind == 1 ? 16.0 : 8.0;
    float perBlock = pictured ? clamp(float(width), 4.0, 16.0) : (world.voxels >= 1.0 ? clamp(world.voxels, 4.0, 32.0) : fine);
    // Where it is on its sheet in blocks: leaves from the sheet's middle, a vine from its side and the world's foot.
    float2 at = kind == 1 ? (uv - 0.5) * size : float2(uv.x * size.x, high);
    float2 perPixel = max(abs(across), abs(down)) * size * perBlock;
    // A sheet seen nearly edge on is squeezed one way alone: its cells are sized by both ways together.
    float coarse = exp2(clamp(floor(log2(max(sqrt(perPixel.x * perPixel.y) * 1.4, 1.0))), 0.0, 3.0));
    float cells = perBlock / coarse;
    int2 cell = int2(floor(at * cells));
    float4 look = material.baseColor;
    if (pictured)
    {
        float2 place = kind == 1 ? at + 0.5 : float2(at.x, uv.y);
        float2 scale = kind == 1 ? size : float2(size.x, 1.0);
        look *= textures[NonUniformResourceIndex(material.baseColorTexture)]
            .SampleGrad(samplers[SAMPLER_LINEAR_REPEAT], float2(place.x, -place.y), across * scale, down * scale);
        if (cutOut && look.a < material.alphaCutoff)
        {
            return float4(look.rgb, 0.0);
        }
    }
    if (kind == 1)
    {
        // How far out from the sheet's middle the cell is, 1 at the middle of an edge.
        float2 out2 = (float2(cell) + 0.5) / (size * cells * 0.5);
        float away = length(out2);
        // Leaves in twos and threes: half a cell's own number, half that of the four it is one of.
        float own = sheetGrain(seed, cell, 1) * 0.5 + sheetGrain(seed, cell >> 1, 2) * 0.5;
        // A sheet with no cut-out picture has gaps of its own all over, so it is no flat plate.
        if (own < max(smoothstep(0.4, 1.0, away), cutOut ? 0.0 : 0.32))
        {
            return float4(look.rgb, 0.0);
        }
        float shade = lerp(0.82, 1.06, saturate(away)) * (0.86 + 0.14 * float(open) / 3.0);
        if (!pictured)
        {
            // The gaps were cut away above: what is left is leaves, in three shades.
            static const float SHADES[3] = { 0.78, 1.0, 1.24 };
            shade *= SHADES[min(uint(sheetGrain(seed, cell, 3) * 3.0), 2u)];
        }
        return float4(look.rgb * shade, 1.0);
    }
    if (cutOut)
    {
        return float4(look.rgb, 1.0);
    }
    // A strand every few cells across, by its column's number alone, so it runs down the whole vine.
    int column = cell.x;
    bool strand = sheetGrain(seed, int2(column, 0), 4) < 0.4;
    bool left = sheetGrain(seed, int2(column - 1, 0), 4) < 0.4;
    bool right = sheetGrain(seed, int2(column + 1, 0), 4) < 0.4;
    bool leaf = !strand && (left || right) && sheetGrain(seed, cell, 5) < 0.5;
    if (!strand && !leaf)
    {
        return float4(look.rgb, 0.0);
    }
    // At the vine's foot each strand ends at a height of its own, its leaves with it.
    if ((sheet & BLOCK_VINE_TIP) != 0)
    {
        int of = strand ? column : (left ? column - 1 : column + 1);
        if (uv.y < sheetGrain(seed, int2(of, 0), 6) * 0.8)
        {
            return float4(look.rgb, 0.0);
        }
    }
    float shade = strand ? 0.7 : (sheetGrain(seed, cell, 7) < 0.5 ? 0.95 : 1.14);
    return float4(look.rgb * (pictured ? 1.0 : shade), 1.0);
}

// How light a cube's face of leaves with no picture is at a spot: each small square of it a leaf in one of three
// shades or a dark gap between leaves, in one grid over the whole world, and one shade all over where the squares
// are too small to see.
float blockLeafTone(int3 at, int3 salt)
{
    // Leaves in twos and threes, as a sheet's are; the darkest are the gaps between them, deep in shade.
    float own = blockGrain(at + salt) * 0.5 + blockGrain((at >> 1) + salt + int3(0, 977, 0)) * 0.5;
    return own < 0.32 ? 0.26 : (own < 0.5 ? 0.82 : (own < 0.7 ? 1.02 : 1.26));
}

float blockLeafShade(BlockWorld world, uint index, TerrainSpot spot, float3 normal)
{
    float perBlock = world.voxels >= 1.0 ? clamp(world.voxels, 4.0, 32.0) : 16.0;
    float cell = world.blockSize / perBlock;
    // Further off the squares are taken two, four and eight together, each size fading into the next, and past
    // that the face is one shade.
    float level = log2(max(sqrt(length(spot.dx) * length(spot.dy)) / cell * 2.0, 1.0));
    if (level >= 4.0)
    {
        return 0.84;
    }
    int3 at = int3(floor((spot.place - normal * cell * 0.5) / cell));
    int3 salt = int3(int(index) * 7919, 0, 0);
    int whole = int(floor(level));
    float tone = lerp(blockLeafTone(at >> whole, salt + whole), blockLeafTone(at >> (whole + 1), salt + whole + 1), level - float(whole));
    return lerp(tone, 0.84, saturate(level - 3.0));
}

// Surface `index` of a world, its pictures from the side the ground faces.
TerrainLayer blockLayer(BlockWorld world, uint index, TerrainSpot spot, float3 normal, float4 tangent)
{
    TerrainSurface surface = world.surfaces[min(index, world.surfaceCount - 1)];
    surface.flags |= TERRAIN_SURFACE_TRIPLANAR;
    return terrainLayerAt(surface, spot, normal, tangent);
}

// One layer blended into another, `share` of it.
void blendLayer(inout TerrainLayer layer, TerrainLayer other, float share)
{
    layer.base = lerp(layer.base, other.base, share);
    layer.metallic = lerp(layer.metallic, other.metallic, share);
    layer.roughness = lerp(layer.roughness, other.roughness, share);
    layer.normal = lerp(layer.normal, other.normal, share);
}

// Ground of a kind drawn smooth, by its surfaces (top, sides, bottom): its top where the ground faces up, its bottom
// where it faces down and its sides between, blended as the ground turns.
TerrainLayer smoothLayer(BlockWorld world, uint3 surfaces, TerrainSpot spot, float3 normal, float4 tangent)
{
    // Wholly its top on slopes up to about 25 degrees, wholly its sides past about 50.
    float up = smoothstep(0.65, 0.9, normal.y);
    float down = smoothstep(0.65, 0.9, -normal.y);
    // The top or bottom where the ground faces that way, and the sides as it turns from it.
    uint toward = normal.y >= 0.0 ? surfaces.x : surfaces.z;
    float flat = max(up, down);
    if (flat >= 1.0 || toward == surfaces.y)
    {
        return blockLayer(world, toward, spot, normal, tangent);
    }
    TerrainLayer layer = blockLayer(world, surfaces.y, spot, normal, tangent);
    if (flat > 0.0)
    {
        blendLayer(layer, blockLayer(world, toward, spot, normal, tangent), flat);
    }
    return layer;
}

// A number from 0 to 1 for a small cube, from whole numbers alone.
float blockGrain(int3 cube)
{
    uint h = uint(cube.x) * 0x8DA6B343u ^ uint(cube.y) * 0xD8163841u ^ uint(cube.z) * 0xCB1AB31Fu;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    h ^= h >> 16;
    return float(h >> 8) / 16777216.0;
}

// The most small cubes deep a face is cut, and the most of them a ray is walked across.
static const int BLOCK_RELIEF_DEEPEST = 4;
static const int BLOCK_CUBE_STEPS = 12;

// A cube's face drawn as made of small cubes (src/blocks.rs, BlockVoxels): `world.voxels` of them along a block's
// side, in a grid over the whole world, so faces side by side and round a corner agree. Each small cube is one
// colour, the face's picture's there, and stands a whole number of small cubes below the face: deeper the darker
// its part of the picture is than the picture is all over, or for a face with no picture, here and there. The ray
// from the camera is walked across the grid from where it meets the face until it meets a small cube's top or the
// side of the next, which gives the face's look its place to read the pictures at (`spot`, with a small cube's
// width for the pixel's, so the picture is read one colour a small cube), the way the small cube's own face looks
// (`facing`), how many small cubes down it is (`sunk`) and a number of its own (`grain`). Nothing is cut out and no
// depth is written: the small cubes are in the shading alone. `shown` is how much of this the pixel takes, less
// as the small cubes get too small on screen to tell apart, where the plain face takes over. On a top that grows
// grass, past where its clumps are drawn, `grass` of the small cubes stand as blades at the face and the rest sink a
// small cube at least, so the field keeps its grain in place of its clumps; `blade` says the ray met one.
// How much of the sun a face's small cube keeps where one standing higher between it and the sun shades it: a little
// light finds its way into so shallow a pit.
static const float BLOCK_CUBE_SHADE = 0.3;
// The most small cubes a small cube's shadow is looked for across.
static const int BLOCK_CUBE_SHADOW_STEPS = 8;

// A face's small cube shaded where it shows: its own face in place of the picture's bumps, turned only a little from
// the face it is cut into, lit as a wall would be (a side away from the sun is black beside the face, where light finds
// its way into so shallow a pit), darker the deeper a top lies, a side darker than the face, least towards the sun,
// and each small cube a shade of its own.
void blockCubeShade(inout TerrainLayer layer, float3 normal, float3 facing, float sunk, float grain, float shown)
{
    layer.normal = lerp(layer.normal, normalize(lerp(normal, facing, 0.25)), shown);
    bool side = dot(facing, normal) < 0.5;
    float lit = side ? lerp(0.55, 0.88, saturate(dot(facing, -push.frame->sunDirection) * 0.5 + 0.5)) : 1.0;
    layer.base.rgb *= lerp(1.0, (1.0 - 0.18 * sunk) * lit * (0.94 + 0.12 * grain), shown);
}

// How much of a smooth world's ground faces along one axis, from about 37 degrees off it, where it is drawn as small
// cubes, to wholly from about 26 degrees.
static const float2 BLOCK_SMOOTH_CUBES = float2(0.8, 0.9);

// What blockCubes reads of a face for each of its small cubes: its world and look, the layer under it, its axes
// (its own, then the two it lies along), a small cube's width, and how deep the deepest sink.
struct BlockCubeFace
{
    BlockWorld world;
    uint index;
    int layer;
    uint axis;
    uint u;
    uint v;
    uint side;
    float cube;
    bool pictured;
    float usual;
    int deepest;
    float grass;
    Material material;
    TerrainSurface surface;
};

// How far down the top of the small cube at `here` on `face` lies, in small cubes, its own number, and whether grass
// stands in it: sunk where its picture is darker than the face is all over, or by a hash of its place where the face
// has only a colour. `small` is read at its middle.
float blockCubeTop(BlockCubeFace face, int2 here, TerrainSpot small, out float own, out bool standing)
{
    int3 key = int3(0, 0, 0);
    key[face.u] = here.x;
    key[face.v] = here.y;
    key[face.axis] = face.layer;
    own = blockGrain(key + int3(int(face.index) * 7919, 0, 0));
    small.place[face.u] = (float(here.x) + 0.5) * face.cube;
    small.place[face.v] = (float(here.y) + 0.5) * face.cube;
    float low;
    if (face.pictured)
    {
        float3 weights = float3(0.2126, 0.7152, 0.0722);
        float bright = dot(terrainPicture(face.material.baseColorTexture, small, face.side, face.surface.uvScale).rgb, weights);
        low = saturate((face.usual - bright) / max(face.usual, 0.04) * 2.5);
    }
    else
    {
        // Without a picture, about a fifth of the small cubes are sunk, some deeper than others, more of them
        // together in some places than others: each small cube's own number and that of the three by three
        // it is one of.
        int3 patch = int3(floor(float3(key) / 3.0));
        float rough = own * 0.55 + blockGrain(patch + int3(int(face.index) * 7919, 31, 0)) * 0.45;
        low = saturate((rough - 0.62) * 4.0);
    }
    float top = floor(low * float(face.deepest) + 0.5);
    standing = face.grass > 0.0 && blockGrain(key + int3(int(face.index) * 7919, 977, 0)) < face.grass;
    if (face.grass > 0.0)
    {
        top = standing ? 0.0 : max(top, 1.0);
    }
    return top;
}

// How much of the sun reaches a face's small cube where the ray from the eye met it, `at` across the face in small
// cubes and `depth` of them down: walked from there towards the sun, small cube by small cube, until it is out over
// the face; one standing higher in the way shades it.
float blockCubeSun(BlockCubeFace face, float3 normal, float2 at, float depth, TerrainSpot small)
{
    float3 sun = -push.frame->sunDirection;
    float rise = dot(sun, normal);
    if (face.deepest <= 0 || depth <= 0.0 || rise <= 0.02)
    {
        return 1.0;
    }
    // Across the face for each small cube risen towards it.
    float2 across = float2(sun[face.u], sun[face.v]) / rise;
    int2 cell = int2(floor(at));
    int2 toward = int2(across.x >= 0.0 ? 1 : -1, across.y >= 0.0 ? 1 : -1);
    float2 span = 1.0 / max(abs(across), 1e-6);
    float2 next = (float2(cell + max(toward, int2(0, 0))) - at) * float2(toward) * span;
    for (int i = 0; i < BLOCK_CUBE_SHADOW_STEPS; i++)
    {
        float leaves = min(next.x, next.y);
        if (leaves >= depth)
        {
            // Out over the face before it leaves this small cube.
            return 1.0;
        }
        if (next.x < next.y)
        {
            cell.x += toward.x;
            next.x += span.x;
        }
        else
        {
            cell.y += toward.y;
            next.y += span.y;
        }
        float own;
        bool standing;
        // A small cube whose top is higher than the walk as it comes into it stands in the sun's way.
        if (blockCubeTop(face, cell, small, own, standing) < depth - leaves)
        {
            return BLOCK_CUBE_SHADE;
        }
    }
    return 1.0;
}

bool blockCubes(
    BlockWorld world,
    uint index,
    float3 at,
    float3 normal,
    float grass,
    uint edges,
    int4 blocks,
    inout TerrainSpot spot,
    out float3 facing,
    out float sunk,
    out float grain,
    out float shown,
    out bool blade,
    out float sunlit,
    out bool gone)
{
    facing = normal;
    sunk = 0.0;
    grain = 0.5;
    shown = 0.0;
    blade = false;
    sunlit = 1.0;
    gone = false;
    if (world.voxels < 1.0)
    {
        return false;
    }
    // A face that joins those beside it is drawn plain: its pictures are tiles, not one face's.
    if ((buffers()->materials[world.surfaces[min(index, world.surfaceCount - 1)].material].flags & MATERIAL_CONNECTED) != 0)
    {
        return false;
    }
    float cube = world.blockSize / world.voxels;
    shown = 1.0 - smoothstep(0.4, 0.8, max(length(spot.dx), length(spot.dy)) / cube);
    if (shown <= 0.0)
    {
        return false;
    }
    // The face's own axis, and the two it lies along.
    uint axis = abs(normal.x) > 0.5 ? 0 : (abs(normal.y) > 0.5 ? 1 : 2);
    uint u = (axis + 1) % 3;
    uint v = (axis + 2) % 3;
    uint side = axis == 1 ? 0 : (axis == 0 ? 1 : 2);
    float3 alongU = float3(0.0);
    float3 alongV = float3(0.0);
    alongU[u] = 1.0;
    alongV[v] = 1.0;
    float3 grid = spot.place / cube;
    // The layer of small cubes just under the face.
    int layer = int(round(grid[axis])) - (normal[axis] > 0.0 ? 1 : 0);
    float3 ray = -towardsEye(push.frame, at);
    float2 across = float2(ray[u], ray[v]);
    // How fast the ray goes down into the face: never so slowly that it runs along it for ever.
    float down = max(-dot(ray, normal), 0.05);

    TerrainSurface surface = world.surfaces[min(index, world.surfaceCount - 1)];
    Material material = buffers()->materials[surface.material];
    uint width, height;
    textures[NonUniformResourceIndex(material.baseColorTexture)].GetDimensions(width, height);
    bool pictured = width > 2;
    // Its block's own relief, or the world's.
    int deepest = clamp(int(round(surface.relief >= 0.0 ? surface.relief : world.relief)), 0, BLOCK_RELIEF_DEEPEST);
    // The picture's brightness over a whole block, which each small cube's is set against.
    TerrainSpot whole = spot;
    whole.dx = alongU * world.blockSize;
    whole.dy = alongV * world.blockSize;
    float3 weights = float3(0.2126, 0.7152, 0.0722);
    float3 all = pictured ? terrainPicture(material.baseColorTexture, whole, side, surface.uvScale).rgb : float3(0.0);
    float usual = dot(all, weights);

    TerrainSpot small;
    small.place = spot.place;
    small.dx = alongU * cube;
    small.dy = alongV * cube;
    small.distance = spot.distance;
    float2 from = float2(grid[u], grid[v]);
    int2 here = int2(floor(from));
    int2 toward = int2(across.x >= 0.0 ? 1 : -1, across.y >= 0.0 ? 1 : -1);
    float2 span = 1.0 / max(abs(across), 1e-6);
    float2 next = (float2(here + max(toward, int2(0, 0))) - from) * float2(toward) * span;
    float travelled = 0.0;
    BlockCubeFace face;
    face.world = world;
    face.index = index;
    face.layer = layer;
    face.axis = axis;
    face.u = u;
    face.v = v;
    face.side = side;
    face.cube = cube;
    face.pictured = pictured;
    face.usual = usual;
    face.deepest = deepest;
    face.grass = grass;
    face.material = material;
    face.surface = surface;
    // Where across the face, in small cubes, the ray met the small cube it stops at.
    float2 met = from;
    for (int i = 0; i < BLOCK_CUBE_STEPS; i++)
    {
        // How far down this small cube's top is.
        float own;
        bool standing;
        float top = blockCubeTop(face, here, small, own, standing);
        small.place[u] = (float(here.x) + 0.5) * cube;
        small.place[v] = (float(here.y) + 0.5) * cube;
        if (i > 0 && travelled * down > top)
        {
            // The ray came in below this small cube's top: it meets its side. `facing` was set as it stepped; the
            // sun is looked for from just outside it.
            sunk = travelled * down;
            grain = own;
            blade = standing;
            met = from + across * travelled + float2(facing[u], facing[v]) * 1e-3;
            break;
        }
        float leaves = min(next.x, next.y);
        if (top <= leaves * down || i == BLOCK_CUBE_STEPS - 1)
        {
            // It reaches this small cube's top before it leaves it.
            facing = normal;
            sunk = top;
            grain = own;
            blade = standing;
            met = from + across * min(top / down, leaves);
            break;
        }
        travelled = leaves;
        // Past the side of the face, where that side meets open air, the ray has gone through a small cube sunk at
        // its block's edge and out into the air: the outline is cut there.
        int count = int(world.voxels);
        bool acrossU = next.x < next.y;
        int stepping = acrossU ? toward.x : toward.y;
        int entering = (acrossU ? here.x : here.y) + stepping;
        int block = entering >= 0 ? entering / count : (entering + 1) / count - 1;
        uint edge = (acrossU ? 0u : 2u) + (stepping > 0 ? 1u : 0u);
        int2 spans = acrossU ? blocks.xy : blocks.zw;
        bool past = stepping > 0 ? block > spans.y : block < spans.x;
        if (past && ((edges >> edge) & 1) != 0 && shown >= 0.5)
        {
            gone = true;
            break;
        }
        if (acrossU)
        {
            here.x += toward.x;
            next.x += span.x;
            facing = -alongU * float(toward.x);
        }
        else
        {
            here.y += toward.y;
            next.y += span.y;
            facing = -alongV * float(toward.y);
        }
    }
    sunlit = blockCubeSun(face, normal, met, sunk, small);
    // The pictures are read at the small cube's middle, a small cube wide; the plain face's place and width as
    // the small cubes give way to it.
    spot.place = lerp(spot.place, small.place, shown);
    spot.dx = lerp(spot.dx, small.dx, shown);
    spot.dy = lerp(spot.dy, small.dy, shown);
    return true;
}

// How much of the sun a crown's leaves take between them, most shaded by the others: what a face of leaves takes
// past where the sun's shadows reach (terrainSunShare in shading.slang).
static const float BLOCK_CROWN_SUN = 0.5;

// Whether a face of chunk `slot` of a world without end is left out at `pixel` where its rings fade into each other
// (voxear_terrain::blocks::RingFades), `place` its spot in metres from the world's corner. A ring fades out over the
// last band of its reach and the ring outside it in under it, each over the other half of the same dither, so
// where one leaves a pixel the other takes it; and a coarse column fades out as the finer columns over it, all made
// at last, fade in. The dither turns every frame, as LOD crossfades' do, and TAA blends the two.
bool blockRingHidden(BlockWorld world, uint slot, float3 place, float2 pixel)
{
    if (world.ringReach <= 0.0)
    {
        return false;
    }
    float2 times = world.fades[slot];
    uint level = uint(world.origins[slot].w);
    float scale = float(1u << level);
    float away = max(abs(place.x - world.ringAt.x), abs(place.z - world.ringAt.y));
    // Out to its reach, then less and less of it over its band; and less where the finer ring inside it shows.
    float reach = world.ringReach * scale;
    float band = world.ringBand * scale;
    float outward = level >= world.ringCoarsest ? 1.0 : saturate((reach - away) / band);
    float inward = level == 0 ? 0.0 : saturate((reach * 0.5 - away) / (band * 0.5));
    float came = saturate((world.ringClock - times.x) / RING_FADE_SECONDS);
    float going = saturate((world.ringClock - times.y) / RING_FADE_SECONDS);
    float shown = came * outward * (1.0 - going * inward);
    if (shown >= 1.0)
    {
        return false;
    }
    // Without TAA to blend the dither, a cut halfway through the fade: where the two rings' ground differs in its
    // outline, a dither would leave pixels neither covers, the sky showing through.
    Frame* frame = push.frame;
    bool blended = any(frame->jitter != 0.0);
    float threshold = blended ? bayer4(uint2(pixel), reversebits(frame->frameIndex & 15u) >> 28u) : 0.5;
    return ((level & 1) == 0 ? threshold : 1.0 - threshold) >= shown;
}

// Nothing of the face is at this pixel. Lit once a pixel (blocks_once.slang), the depth pass has seen to that already.
void blockGone()
{
#ifndef BLOCKS_LIT_ONCE
    discard;
#endif
}

// A face's own surface in place of the world's material: its pictures from the side it faces, each block's own,
// darker where blocks close its corners in. Drawn smooth, each of its triangle's corners' kinds of ground as much as
// the fragment is that corner's, a little sharpened, so sand meets grass over a soft edge rather than along the
// triangles' own.
bool terrainShading(
    VertexOut input, inout float4 base, inout float metallic, inout float roughness, out float3 normal, inout float3 emission)
{
    normal = normalize(input.normal);
    terrainSunShare = 1.0;
    BlockWorld world = buffers()->blockWorlds[input.cluster & 0xFF];
#ifdef BLOCKS_LIT_ONCE
    static const bool smooth = false;
#else
    bool smooth = (world.flags & BLOCKS_SMOOTH) != 0;
#endif
    terrainKind = smooth ? PACK_BLOCK_SMOOTH : 0;
    uint slot = smooth ? uint(round(input.lightmapUv.x)) : (input.cluster >> 8) & 0xFFFF;
    if (blockRingHidden(world, slot, input.worldPosition - world.corner, input.position.xy))
    {
        blockGone();
    }
    // The blocks closing a face's corners in shade the light from all round, as ambient occlusion does; the sun is
    // its shadow's to dim, so a sunlit floor stays sunlit up to the wall beside it.
    bool loose = !smooth && ((input.lod >> 8) & 3) != 0;
    terrainOcclusion = smooth || loose ? 1.0 : lerp(0.35, 1.0, saturate(input.uv.x));
    // Lit by the light kept for its blocks: its sky light and block light, smooth across it from its corners.
    terrainBlockLit = !smooth && (world.flags & BLOCKS_LIT) != 0;
    terrainBlockLight = saturate(input.lightmapUv);
    // A moving part is drawn posed into the sun's shadow pages; what sways, unswayed.
    terrainPosed = !smooth && !loose && ((uint(input.uv.y + 0.5) >> 20) & 1) != 0;
    terrainGlow = world.glow;
    if (world.surfaceCount == 0)
    {
        return false;
    }
    // Where the face stands, not where the wind has swayed it to: its picture moves with it.
    float3 stands = input.worldPosition - input.moved;
    TerrainSpot spot;
    spot.place = stands - world.corner;
#ifdef BLOCKS_LIT_ONCE
    spot.dx = onceDx;
    spot.dy = onceDy;
#else
    spot.dx = ddx(spot.place);
    spot.dy = ddy(spot.place);
#endif
    spot.distance = 0.0;
    TerrainLayer layer;
    if (smooth)
    {
        // Each corner's top and sides (blockVertex); the first's bottom stands for all three.
        uint3 tops = uint3(input.lod & 0xFF, input.lod >> 24, (input.cluster >> 16) & 0xFF);
        uint3 sides = uint3((input.lod >> 8) & 0xFF, (input.cluster >> 8) & 0xFF, input.cluster >> 24);
        uint bottom = (input.lod >> 16) & 0xFF;
        // Small cubes where the ground faces nearly along an axis, as a cube's face would: its top on flat ground,
        // its side on a cliff. The ground turns from one to the next where they give way to it.
        float along = max(abs(normal.x), max(abs(normal.y), abs(normal.z)));
        float3 square = abs(normal.y) >= along ? float3(0.0, sign(normal.y), 0.0)
                      : (abs(normal.x) >= along ? float3(sign(normal.x), 0.0, 0.0) : float3(0.0, 0.0, sign(normal.z)));
        float squared = smoothstep(BLOCK_SMOOTH_CUBES.x, BLOCK_SMOOTH_CUBES.y, along);
        float3 facing;
        float sunk, grain, shown = 0.0, sunlit;
        bool blade, gone;
        bool cubes = false;
        if (world.voxels >= 1.0 && squared > 0.0)
        {
            uint drawn = square.y > 0.5 ? tops.x : (square.y < -0.5 ? bottom : sides.x);
            TerrainSpot flat = spot;
            cubes = blockCubes(world, drawn, stands, square, 0.0, 0, int4(0), spot, facing, sunk, grain, shown, blade, sunlit, gone);
            shown *= squared;
            spot.place = lerp(flat.place, spot.place, squared);
            spot.dx = lerp(flat.dx, spot.dx, squared);
            spot.dy = lerp(flat.dy, spot.dy, squared);
            terrainTrackSun = cubes ? lerp(1.0, sunlit, shown) : 1.0;
        }
        layer = smoothLayer(world, uint3(tops.x, sides.x, bottom), spot, normal, input.tangent);
        bool second = tops.y != tops.x || sides.y != sides.x;
        bool third = tops.z != tops.x || sides.z != sides.x;
        if (second || third)
        {
            float3 share = saturate(float3(input.uv.x, input.uv.y, 1.0 - input.uv.x - input.uv.y));
            share *= share;
            share /= max(share.x + share.y + share.z, 1e-5);
            TerrainLayer first = layer;
            TerrainLayer other = first;
            if (second)
            {
                other = smoothLayer(world, uint3(tops.y, sides.y, bottom), spot, normal, input.tangent);
            }
            TerrainLayer last = first;
            if (third && second && tops.z == tops.y && sides.z == sides.y)
            {
                last = other;
            }
            else if (third)
            {
                last = smoothLayer(world, uint3(tops.z, sides.z, bottom), spot, normal, input.tangent);
            }
            layer.base = first.base * share.x + other.base * share.y + last.base * share.z;
            layer.metallic = first.metallic * share.x + other.metallic * share.y + last.metallic * share.z;
            layer.roughness = first.roughness * share.x + other.roughness * share.y + last.roughness * share.z;
            layer.normal = first.normal * share.x + other.normal * share.y + last.normal * share.z;
        }
        if (cubes)
        {
            blockCubeShade(layer, square, facing, sunk, grain, shown);
            terrainKind |= PACK_BLOCK_CUBES;
        }
        // A block seen through, as leaves are, is a cube of its own here (voxear_terrain::blocks::smooth): not there
        // where its picture is clear.
        uint own = normal.y > 0.5 ? tops.x : (normal.y < -0.5 ? bottom : sides.x);
        Material ownMaterial = buffers()->materials[world.surfaces[min(own, world.surfaceCount - 1)].material];
        float cutoff = ownMaterial.alphaCutoff;
        terrainLeafDepth = (ownMaterial.flags & MATERIAL_FOLIAGE) != 0 ? world.blockSize * BLOCK_LEAF_DEPTH : 0.0;
        if (cutoff > 0.0 && layer.base.a < cutoff)
        {
            blockGone();
        }
        terrainKind |= cutoff > 0.0 ? PACK_BLOCK_CUT_OUT : 0;
    }
    else if (loose)
    {
        // A sheet of leaves or of a vine: there only where its cells are, lit as its vertex says, matt.
        float high = spot.place.y / world.blockSize;
#ifdef BLOCKS_LIT_ONCE
        float4 look = blockSheetLook(world, input.lod, input.uv, onceUvDx, onceUvDy, high);
#else
        float4 look = blockSheetLook(world, input.lod, input.uv, ddx(input.uv), ddy(input.uv), high);
#endif
        if (look.a < 0.5)
        {
            blockGone();
        }
        TerrainSurface sheet = world.surfaces[min(input.lod & 0xFF, world.surfaceCount - 1)];
        Material material = buffers()->materials[sheet.material];
        // Leaves take their biome's tint, as their block's faces do, and past the sun's shadows a crown's share of it.
        base = float4(look.rgb * blockTint(world, sheet.flags, spot.place), 1.0);
        terrainSunShare = BLOCK_CROWN_SUN;
        terrainKind |= PACK_BLOCK_LEAVES | PACK_BLOCK_SHEET | PACK_BLOCK_CUT_OUT;
        metallic = material.metallic;
        roughness = material.roughness;
        return true;
    }
    else
    {
        uint index = input.lod & 0xFF;
        float3 facing;
        float sunk, grain, shown, sunlit;
        bool blade = false;
        bool gone = false;
        // What the face keeps of the faces round it (cubePoint), and its chunk's level over that; a face of a block
        // of parts, over those, the way it faces as it rests, which its pictures are read by, so they stay on it as
        // it moves. Its planes lie on sixteenths of a block, so it is cut into small cubes on the world's grid as a
        // cube's face is.
        uint round = uint(input.uv.y + 0.5);
        uint level = (round >> 14) & 63;
        bool part = ((round >> 20) & 1) != 0;
        if (part)
        {
            normal = blockFacingWay((round >> 21) & 7);
        }
        // What grows on a top that plants cover, and how far it has faded out: its grass stands in the small cubes
        // as it goes.
        TerrainSurface drawn = world.surfaces[min(index, world.surfaceCount - 1)];
        bool grows = (drawn.flags & TERRAIN_SURFACE_COVERED) != 0 && normal.y > 0.5 && world.cover.y > 0.0;
        float4 cover = grows ? blockCoverAt(world, spot.place) : float4(0.0);
        float thick = saturate(cover.a / BLOCK_MOST_COVER);
        float grass = thick * BLOCK_GRASS_CUBES * (grows ? blockCoverGone(world, input.worldPosition) : 0.0);
        // A far ring's blocks are larger than those its small cubes are counted in: its outline is never cut, nor a
        // part's, which carries no edges. The blocks the face spans along U and V, in the world's blocks.
        uint edges = level == 0 ? (input.cluster >> 24) & 15 : 0;
        uint3 faced = abs(normal.x) > 0.5 ? uint3(0, 1, 2) : (abs(normal.y) > 0.5 ? uint3(1, 2, 0) : uint3(2, 0, 1));
        int3 chunkAt = world.origins[(input.cluster >> 8) & 0xFFFF].xyz * 32;
        uint extent = input.lod >> 12;
        int2 first = int2(chunkAt[faced.y], chunkAt[faced.z]) + int2(extent & 31, (extent >> 5) & 31);
        int4 spans = int4(first.x, first.x + int((extent >> 10) & 31), first.y, first.y + int((extent >> 15) & 31));
        bool cubes =
            blockCubes(world, index, stands, normal, grass, edges, spans, spot, facing, sunk, grain, shown, blade, sunlit, gone);
        // Seen through a small cube sunk at an edge that meets the air: nothing of the block is there.
        if (gone)
        {
            blockGone();
        }
        // A small cube in another's shadow takes less of the sun, as a track's floor does.
        terrainTrackSun = cubes ? lerp(1.0, sunlit, shown) : 1.0;
        bool mixed = (drawn.flags & TERRAIN_SURFACE_MIXED) != 0;
        // A face that joins those beside it reads its pictures' tile for where on it this is.
        if (!mixed)
        {
            spot = blockJoined(world, index, spot, normal, round & 0xFF, level);
        }
        layer = blockLayer(world, index, spot, normal, input.tangent);
        // A block beside it that lies higher in the order creeps over its edge: among the world's own blocks, where
        // a block is as large as its picture.
        if (mixed)
        {
            uint over = round & 0xFF;
            uint from = (round >> 10) & 15;
            bool corners = ((round >> 9) & 1) != 0;
            uint edges = corners ? 0 : from;
            uint touches = corners ? from : 0;
            float cover = level == 0 ? blockFringe(world, over, spot, normal, edges, touches) : 0.0;
            // A quad more over a face drawn already (voxear_terrain::blocks::mesh) is there only where its fringe is.
            if (((round >> 8) & 1) != 0 && cover <= 0.0)
            {
                blockGone();
            }
            if (cover > 0.0)
            {
                TerrainSpot fringe = blockFringeSpot(world, over, spot, normal, edges, touches);
                blendLayer(layer, blockLayer(world, over, fringe, normal, input.tangent), cover);
            }
        }
        // A face whose material is cut out, as leaves are, is not there where its picture is clear.
        TerrainSurface surface = world.surfaces[min(index, world.surfaceCount - 1)];
        Material material = buffers()->materials[surface.material];
        terrainLeafDepth = (material.flags & MATERIAL_FOLIAGE) != 0 ? world.blockSize * BLOCK_LEAF_DEPTH : 0.0;
        // Grass and leaves take their biome's tint; the top of what plants grow on, far off, their colour.
        layer.base.rgb *= blockTint(world, surface.flags, spot.place);
        if (grows)
        {
            // The ground under plants is in their shade, near or far; far off it takes their colour as they would
            // hide it, or, where the small cubes show, its standing cubes do.
            float3 under = layer.base.rgb * (1.0 - BLOCK_COVER_SHADE * thick);
            float3 far = blockCovered(world, cover, input.worldPosition, under) *
                         blockGrassPatch(world, index, spot, thick * blockCoverGone(world, input.worldPosition));
            // Where the small cubes are too small to show, or the world has none, cells of grass about their size
            // stand in their colour alone.
            float3 color = cover.rgb / max(cover.a, 1e-4) * BLOCK_GRASS_LIT;
            float cellGrain = 0.5;
            float cellShown = 0.0;
            bool cell = grass > 0.0 && blockGrassCell(world, index, spot, grass, cellGrain, cellShown);
            float3 cells = cell ? color * (0.85 + 0.3 * cellGrain) : under;
            float3 blades = blade ? color * (0.85 + 0.3 * grain) : under;
            float3 ground = lerp(far, cells, grass > 0.0 ? cellShown : 0.0);
            layer.base.rgb = lerp(ground, blades, cubes && grass > 0.0 ? shown : 0.0);
        }
        // The foot of a side face standing over ground that plants cover, past where they are drawn: hidden by them as
        // it was while they were drawn, rather than a bare stripe along each step.
        else if (!part && !loose && abs(normal.y) < 0.5 && world.cover.y > 0.0 && world.tintSize >= 2)
        {
            float gone = blockCoverGone(world, input.worldPosition);
            float closed = saturate((1.0 - saturate(input.uv.x)) * BLOCK_RISER_COVER);
            if (gone * closed > 0.0)
            {
                float4 front = blockCoverAt(world, spot.place);
                float share = saturate(front.a / BLOCK_MOST_COVER) * gone * closed;
                layer.base.rgb = lerp(layer.base.rgb, front.rgb / max(front.a, 1e-4), share);
            }
        }
        float cutoff = material.alphaCutoff;
        if (cutoff > 0.0 && layer.base.a < cutoff)
        {
            blockGone();
        }
        terrainKind |= (cutoff > 0.0 ? PACK_BLOCK_CUT_OUT : 0) | (part ? PACK_BLOCK_PART : 0) | (cubes ? PACK_BLOCK_CUBES : 0);
        // A face of leaves is lit as its sheets are, leaning up, so a crown is one soft mass; with no picture it is
        // small leaves in shades of its colour. Past the sun's shadows it takes the sun a crown's leaves take within
        // them, so a far crown is not a flat sunlit box beside the shaded ones near.
        if ((surface.flags & TERRAIN_SURFACE_LEAFY) != 0)
        {
            terrainKind |= PACK_BLOCK_LEAVES;
            terrainSunShare = BLOCK_CROWN_SUN;
            layer.normal = normalize(normal + float3(0.0, 0.6, 0.0));
            uint width, tall;
            textures[NonUniformResourceIndex(material.baseColorTexture)].GetDimensions(width, tall);
            if (width <= 2)
            {
                layer.base.rgb *= blockLeafShade(world, index, spot, normal);
            }
        }
        if (cubes)
        {
            blockCubeShade(layer, normal, facing, sunk, grain, shown);
        }
    }
    base = layer.base;
    metallic = layer.metallic;
    roughness = layer.roughness;
    normal = normalizeOr(layer.normal, normal);
#ifndef BLOCKS_AT_REST
    if (!smooth && ((uint(input.uv.y + 0.5) >> 20) & 1) != 0 && ((input.lod >> 8) & 3) == 0)
    {
        // A moving part's pictures were read as it rests: its bumps turned as it is turned now.
        float3 rested = blockFacingWay((uint(input.uv.y + 0.5) >> 21) & 7);
        float3 now = normalize(input.normal);
        float3 hinge = cross(rested, now);
        float turned = length(hinge);
        if (turned > 1e-4)
        {
            normal = normalize(turnAbout(normal, hinge / turned, atan2(turned, dot(rested, now))));
        }
    }
#endif
    return true;
}

// How much of surface `index` there is at the spot, 0 where its picture is clear: blockLayer's alpha alone.
float blockAlpha(BlockWorld world, uint index, TerrainSpot spot, float3 normal)
{
    TerrainSurface surface = world.surfaces[min(index, world.surfaceCount - 1)];
    Material material = buffers()->materials[surface.material];
    uint side = abs(normal.y) > 0.5 ? 0 : (abs(normal.x) > 0.5 ? 1 : 2);
    return material.baseColor.a * terrainColour(material, spot, side, surface.uvScale, surface.flags).a;
}

// A corner of a face for the depth pass of worlds of cubes: as blockVertex gives it, without what only its light takes.
struct BlockFaceVertex
{
    float4 position : SV_Position;
    float cuts[2] : SV_ClipDistance;
    // Where it is from its world's corner, and from there where it stands unmoved and unswayed.
    float3 place : TEXCOORD0;
    float3 stands : TEXCOORD1;
    float2 uv : TEXCOORD2;
    nointerpolation float3 normal : NORMAL;
    nointerpolation uint lod : TEXCOORD3;
    nointerpolation uint cluster : TEXCOORD4;
    // Which quad of its world's pool it is.
    nointerpolation uint quad : TEXCOORD5;
};

[shader("vertex")]
BlockFaceVertex blockFaceVertex(uint vertexId : SV_VertexID, uint runStart : SV_StartInstanceLocation)
{
    blockRunStart = runStart;
    Frame* frame = push.frame;
    BlockPoint b = blockPoint(vertexId);
    BlockWorld world = buffers()->blockWorlds[push.level - 1];
    float3 at = b.world + blockSway(frame, world, b, frame->time);
    BlockFaceVertex o;
    o.position = transform(frame->viewProj, float4(at, 1.0));
    o.cuts[0] = cutAt(frame, at);
    o.cuts[1] = clipAt(frame, at);
    o.place = at - world.corner;
    o.stands = b.world - b.posedBy - world.corner;
    o.uv = b.loose != 0 ? b.across : float2(b.shade, float(b.joins | (b.part << 20)));
    o.normal = b.normal;
    o.lod = blockLooseWord(b);
    o.cluster = (push.level - 1) | (b.slot << 8) | (b.edges << 24);
    o.quad = blockRun() + vertexId / 4;
    return o;
}

// Whether a face is there at a pixel, for the depth pass: what terrainShading finds of it, by the same steps in the
// same order, with nothing worked out of how it looks.
bool blockThere(BlockWorld world, BlockFaceVertex input)
{
    TerrainSpot spot;
    spot.place = input.stands;
    spot.dx = ddx(spot.place);
    spot.dy = ddy(spot.place);
    spot.distance = 0.0;
    float3 stands = input.stands + world.corner;
    float2 across = ddx(input.uv);
    float2 along = ddy(input.uv);
    uint slot = (input.cluster >> 8) & 0xFFFF;
    if (blockRingHidden(world, slot, input.place, input.position.xy))
    {
        return false;
    }
    Material own = buffers()->materials[world.material];
    if (own.alphaCutoff > 0.0 && own.baseColor.a * sampleBaseColor(own, input.uv).a < own.alphaCutoff)
    {
        return false;
    }
    if (world.surfaceCount == 0)
    {
        return true;
    }
    if (((input.lod >> 8) & 3) != 0)
    {
        return blockSheetLook(world, input.lod, input.uv, across, along, spot.place.y / world.blockSize).a >= 0.5;
    }
    uint index = input.lod & 0xFF;
    uint round = uint(input.uv.y + 0.5);
    uint level = (round >> 14) & 63;
    TerrainSurface drawn = world.surfaces[min(index, world.surfaceCount - 1)];
    Material material = buffers()->materials[drawn.material];
    bool mixed = (drawn.flags & TERRAIN_SURFACE_MIXED) != 0;
    bool fringe = mixed && ((round >> 8) & 1) != 0;
    bool cutOut = material.alphaCutoff > 0.0;
    float3 normal = ((round >> 20) & 1) != 0 ? blockFacingWay((round >> 21) & 7) : normalize(input.normal);
    uint edges = level == 0 ? (input.cluster >> 24) & 15 : 0;
    // Its small cubes matter where they may be seen out through past its edge, or move where a picture is read that may
    // be clear.
    float pixel = max(length(spot.dx), length(spot.dy)) * world.voxels;
    bool cubes = world.voxels >= 1.0 && pixel < 0.8 * world.blockSize;
    if (cubes && (cutOut || fringe || (edges != 0 && blockOutlineNear(world, drawn, stands, normal, edges, slot, input.lod >> 12))))
    {
        bool grows = (drawn.flags & TERRAIN_SURFACE_COVERED) != 0 && normal.y > 0.5 && world.cover.y > 0.0;
        float thick = grows ? saturate(blockCoverAt(world, spot.place).a / BLOCK_MOST_COVER) : 0.0;
        float grass = grows ? thick * BLOCK_GRASS_CUBES * blockCoverGone(world, input.place + world.corner) : 0.0;
        uint3 faced = abs(normal.x) > 0.5 ? uint3(0, 1, 2) : (abs(normal.y) > 0.5 ? uint3(1, 2, 0) : uint3(2, 0, 1));
        int3 chunkAt = world.origins[slot].xyz * 32;
        uint extent = input.lod >> 12;
        int2 first = int2(chunkAt[faced.y], chunkAt[faced.z]) + int2(extent & 31, (extent >> 5) & 31);
        int4 spans = int4(first.x, first.x + int((extent >> 10) & 31), first.y, first.y + int((extent >> 15) & 31));
        float3 facing;
        float sunk, grain, shown, sunlit;
        bool blade, gone;
        blockCubes(world, index, stands, normal, grass, edges, spans, spot, facing, sunk, grain, shown, blade, sunlit, gone);
        if (gone)
        {
            return false;
        }
    }
    if (!cutOut && !fringe)
    {
        return true;
    }
    if (!mixed)
    {
        spot = blockJoined(world, index, spot, normal, round & 0xFF, level);
    }
    float alpha = cutOut ? blockAlpha(world, index, spot, normal) : 1.0;
    if (mixed)
    {
        uint over = round & 0xFF;
        uint from = (round >> 10) & 15;
        bool corners = ((round >> 9) & 1) != 0;
        uint sides = corners ? 0 : from;
        uint touches = corners ? from : 0;
        float cover = level == 0 ? blockFringe(world, over, spot, normal, sides, touches) : 0.0;
        if (fringe && cover <= 0.0)
        {
            return false;
        }
        if (cutOut && cover > 0.0)
        {
            alpha = lerp(alpha, blockAlpha(world, over, blockFringeSpot(world, over, spot, normal, sides, touches), normal), cover);
        }
    }
    return !cutOut || alpha >= material.alphaCutoff;
}

// The depth pass of worlds of cubes: which face each pixel shows, as floats' bits: its quad, then its world and its
// depth's upper bits. What each pixel's surface and light are is worked out from it afterwards, once for each pixel
// however small its triangles are (blocks_once.slang); here only whether the face is there.
[shader("fragment")]
float2 blockFaceFragment(BlockFaceVertex input) : SV_Target0
{
    if (!blockThere(buffers()->blockWorlds[input.cluster & 0xFF], input))
    {
        discard;
    }
    return asfloat(uint2(BLOCK_FACE_KNOWN | input.quad, blockFaceWord(input.cluster & 0xFF, input.position.z)));
}

struct BlockShadowOut
{
    float4 position : SV_Position;
    // Where it is from its world's corner, and the way its face looks, for its surface's picture.
    float3 place : TEXCOORD0;
    float3 normal : NORMAL;
    // For a loose quad, where it is on its sheet.
    float2 across : TEXCOORD1;
    // Its surface, with a loose quad's kind, sheet and number (blockLooseWord).
    nointerpolation uint surface : SURFACE;
    nointerpolation uint world : WORLD;
};

// A vertex in a sun cascade's view (push.list), placed as the camera's view places it; or in the view of a local
// light's list that push.source names.
[shader("vertex")]
BlockShadowOut blockShadowVertex(uint vertexId : SV_VertexID, uint runStart : SV_StartInstanceLocation)
{
    blockRunStart = runStart;
    BlockPoint b = blockPoint(vertexId);
    BlockWorld world = buffers()->blockWorlds[push.level - 1];
    // Its picture stays on its face as the face sways, and on a moving part where it rests.
    float3 stands = b.world - b.posedBy;
    // A lamp keeps its shadow of what stands still from frame to frame (src/shadow_cache.rs), as a virtual shadow page
    // does: they leave out the sway.
    bool lamp = push.list >= LIST_LOCAL_SHADOW;
    if (!lamp)
    {
        b.world += blockSway(push.frame, world, b, push.frame->time);
    }
    BlockShadowOut o;
    // A lamp's list, or a virtual shadow page's past them, names its view in push.source.
    o.position = transform(shadowViewProj(push.frame, push.list, lamp ? push.source : 0), float4(b.world, 1.0));
    o.place = stands - world.corner;
    o.normal = b.normal;
    o.across = b.across;
    // Over a face's surface, which of the faces round it one that joins is joined to, and its chunk's level.
    uint round = b.loose == 0 ? ((b.joins & 0xFF) << 24) | ((b.joins >> 14) << 20) : 0;
    o.surface = blockLooseWord(b) | round;
    o.world = push.level - 1;
    return o;
}

// A vertex of a face in a sun cascade's view, as blockShadowVertex places it, for the leaf light: a face that is not
// leaves, nor a sheet of leaves or of a vine, is put out of view, so the GPU drops it before drawing anything of it.
[shader("vertex")]
BlockShadowOut blockLeafLightVertex(uint vertexId : SV_VertexID, uint runStart : SV_StartInstanceLocation)
{
    BlockShadowOut o = blockShadowVertex(vertexId, runStart);
    BlockWorld world = buffers()->blockWorlds[o.world];
    bool sheet = ((o.surface >> 8) & 3) != 0;
    uint surface = min(o.surface & 0xFF, max(world.surfaceCount, 1u) - 1);
    bool leafy = world.surfaceCount > 0 && (world.surfaces[surface].flags & TERRAIN_SURFACE_LEAFY) != 0;
    if (!sheet && !leafy)
    {
        o.position = float4(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

// A face of leaves, or a sheet of leaves or of a vine, drawn into the leaf light from the sun's cascades for a shader
// pack that lets the sun through leaves (`[shadows] leaves`): the colour light takes through it, at its full brightness,
// which blending multiplies by the leaves' before it, and its depth, of which the nearest is kept. How much of the sun
// comes through is the pack's shadow filter's to say; the shading then tints what comes through by this.
[shader("fragment")]
float4 blockLeafLightFragment(BlockShadowOut input) : SV_Target0
{
    BlockWorld world = buffers()->blockWorlds[input.world];
    if (world.surfaceCount == 0 || (world.flags & BLOCKS_SMOOTH) != 0)
    {
        discard;
    }
    float3 color;
    if (((input.surface >> 8) & 3) != 0)
    {
        float high = input.place.y / world.blockSize;
        float4 look = blockSheetLook(world, input.surface, input.across, ddx(input.across), ddy(input.across), high);
        if (look.a < 0.5)
        {
            discard;
        }
        color = look.rgb;
    }
    else
    {
        uint surface = input.surface & 0xFF;
        TerrainSurface leaf = world.surfaces[min(surface, world.surfaceCount - 1)];
        if ((leaf.flags & TERRAIN_SURFACE_LEAFY) == 0)
        {
            discard;
        }
        float cutoff = buffers()->materials[leaf.material].alphaCutoff;
        TerrainSpot spot;
        spot.place = input.place;
        spot.dx = ddx(spot.place);
        spot.dy = ddy(spot.place);
        spot.distance = 0.0;
        float3 normal = normalize(input.normal);
        float4 tangent = float4(normalizeOr(float3(normal.y, -normal.x, 0.0), float3(1.0, 0.0, 0.0)), 1.0);
        spot = blockJoined(world, surface, spot, normal, input.surface >> 24, (input.surface >> 20) & 7);
        float4 base = blockLayer(world, surface, spot, normal, tangent).base;
        if (cutoff > 0.0 && base.a < cutoff)
        {
            discard;
        }
        color = base.rgb;
    }
    float brightest = max(max(color.r, color.g), max(color.b, 1e-3));
    return float4(saturate(color / brightest), input.position.z);
}

// A face whose material is cut out, as leaves are, casts its picture's shadow: the sun passes where it is clear.
[shader("fragment")]
void blockShadowFragment(BlockShadowOut input)
{
    BlockWorld world = buffers()->blockWorlds[input.world];
    if (world.surfaceCount == 0)
    {
        return;
    }
    // Drawn smooth, a corner's top, sides and bottom, a byte each: a block seen through is a cube there, cast by the
    // surface its face shows.
    float3 normal = normalize(input.normal);
    if ((world.flags & BLOCKS_SMOOTH) != 0)
    {
        uint own = normal.y > 0.5 ? input.surface & 0xFF : (normal.y < -0.5 ? (input.surface >> 16) & 0xFF : (input.surface >> 8) & 0xFF);
        float cut = buffers()->materials[world.surfaces[min(own, world.surfaceCount - 1)].material].alphaCutoff;
        if (cut <= 0.0)
        {
            return;
        }
        TerrainSpot at;
        at.place = input.place;
        at.dx = ddx(at.place);
        at.dy = ddy(at.place);
        at.distance = 0.0;
        float4 along = float4(normalizeOr(float3(normal.y, -normal.x, 0.0), float3(1.0, 0.0, 0.0)), 1.0);
        if (blockLayer(world, own, at, normal, along).base.a < cut)
        {
            discard;
        }
        return;
    }
    // A sheet of leaves or of a vine casts the shadow of its cells.
    if (((input.surface >> 8) & 3) != 0)
    {
        float high = input.place.y / world.blockSize;
        if (blockSheetLook(world, input.surface, input.across, ddx(input.across), ddy(input.across), high).a < 0.5)
        {
            discard;
        }
        return;
    }
    uint surface = input.surface & 0xFF;
    float cutoff = buffers()->materials[world.surfaces[min(surface, world.surfaceCount - 1)].material].alphaCutoff;
    if (cutoff <= 0.0)
    {
        return;
    }
    TerrainSpot spot;
    spot.place = input.place;
    spot.dx = ddx(spot.place);
    spot.dy = ddy(spot.place);
    spot.distance = 0.0;
    float4 tangent = float4(normalizeOr(float3(normal.y, -normal.x, 0.0), float3(1.0, 0.0, 0.0)), 1.0);
    spot = blockJoined(world, surface, spot, normal, input.surface >> 24, (input.surface >> 20) & 7);
    if (blockLayer(world, surface, spot, normal, tangent).base.a < cutoff)
    {
        discard;
    }
}
