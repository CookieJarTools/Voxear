// Where a world of blocks' faces lie (src/blocks.rs, voxear_terrain::blocks::mesh and ::smooth), as the shaders that
// draw them read the world's pool: blocks.slang its ground, water.slang its water. Each quad is two words: where it
// starts in its chunk, how many blocks it spans across and up its face, which way it faces, its surface, how dark each
// corner is, and its chunk's number in the world's pool, which finds where the chunk is. A quad is split along the
// diagonal between its lighter corners, so its shading runs smoothly across it. A loose quad is no face of a cube:
// a sheet of a bushy block's leaves, or of a vine (loosePoint).

#pragma once

#include "common.slang"

// A quad's corners in the order its two triangles take them, six vertices to a quad, as its water is drawn. Its ground
// is drawn four vertices to a quad, which an index buffer takes in this order (src/blocks.rs, `quad_indices`).
static const uint BLOCK_CORNERS[6] = { 0, 1, 2, 0, 2, 3 };

// Where in the world's pool the run of quads a draw draws starts, past `push.output`: a list of runs drawn as one
// indirect draw gives each run's first quad as its first instance (src/blocks.rs, `ViewBlocks::write_draws`), which
// the vertex shader sets this to; a run drawn alone gives it in `push.output`.
static uint blockRunStart = 0;

// The first quad, or smooth corner's first word, of the run being drawn.
uint blockRun()
{
    return push.output + blockRunStart;
}

// The axis a face faces along, by the way it faces (+x, -x, +y, -y, +z, -z), and the two across it, the first crossed
// with the second facing out, as voxear_terrain::blocks::mesh has them.
uint3 blockAxes(uint facing)
{
    uint along = facing >> 1;
    uint next = along == 2 ? 0 : along + 1;
    uint after = along == 0 ? 2 : along - 1;
    return (facing & 1) == 0 ? uint3(along, next, after) : uint3(along, after, next);
}

float3 blockAxis(uint axis)
{
    return float3(axis == 0 ? 1.0 : 0.0, axis == 1 ? 1.0 : 0.0, axis == 2 ? 1.0 : 0.0);
}

struct BlockPoint
{
    float3 world;
    float3 normal;
    uint surface;
    // How light the corner is, 0 closed in to 1 open.
    float shade;
    // Whether the corner sways in the wind (voxear_terrain::blocks::mesh::swaying), and which corner of the world's
    // blocks it is, counted in blocks from the world's first: every face that meets there moves it alike.
    bool sways;
    int3 corner;
    // For a face that joins those of its block beside it (voxear_terrain::blocks::mesh::joins): which of the eight
    // round it, a bit each. For a face another block creeps over (mesh::mixing): that block's surface, then whether
    // it is a quad more over a face drawn already (the eighth bit), whether it creeps from corners rather than edges
    // (the ninth), and from which (four bits from the tenth). Over either, from the fourteenth bit, the level of
    // its chunk: how many times its blocks were doubled.
    uint joins;
    // For a loose quad, a sheet of bushy leaves or of a vine: which it is (BLOCK_TUFT or BLOCK_VINE, 0 for a face),
    // which of its kind's sheets with the vine's foot flag, how open its block is from 0 to 3, a number of its own
    // for its pattern, where the corner is across and up its sheet from 0 to 1, and how much further than a
    // block's corner it sways.
    uint loose;
    uint sheet;
    uint open;
    // For a face of a cube: which of its edges meet open air, toward -U, +U, -V and +V, U and V the axes after the
    // one it faces along (voxear_terrain::blocks::mesh::OPEN_EDGES); its small cubes may cut into its outline there.
    // And the blocks it spans along U and V in its chunk: the first along each, five bits each, then how many more.
    uint edges;
    uint extent;
    uint seed;
    float2 across;
    float reach;
    // For a face of a block of parts: 1 and, over it, the way the face looks as it rests unmoved, a facing; 0 for
    // any other. How far its motion has carried it from where it rests, and where it was a frame ago from here.
    uint part;
    float3 posedBy;
    float3 back;
    // Its chunk's slot in its world's pool: where its place is kept, and its fades (blockRingHidden in blocks.slang).
    uint slot;
    // Its corner's sky light and block light, each from 0 to 1, in a world lit by the light kept for its blocks
    // (blockCornerLight); open sky in any other.
    float2 lit;
};

// The light of corner `corner` of the quad at `index` in the world's pool, in a world lit by the light kept for its
// blocks (BLOCKS_LIT): its sky light and its block light, each from 0 to 1. Open sky in any other world. A loose
// quad, a block of parts' and water's are their block's light at every corner.
float2 blockCornerLight(BlockWorld world, uint index, uint corner)
{
    if ((world.flags & BLOCKS_LIT) == 0)
    {
        return float2(1.0, 0.0);
    }
    uint lit = (world.light[index * 2] >> (corner * 8)) & 0xFF;
    return float2(float(lit >> 4), float(lit & 15)) / 15.0;
}

// What a loose quad is, where a face says which way it faces (voxear_terrain::blocks::mesh::TUFT and VINE).
static const uint BLOCK_TUFT = 6;
static const uint BLOCK_VINE = 7;
// A vine's sheet at the foot of its vine (mesh::VINE_TIP).
static const uint BLOCK_VINE_TIP = 8;

// How far from the camera loose quads are drawn, in blocks (src/blocks.rs, LOOSE_REACH): they shrink away over the
// last quarter of it.
static const float BLOCK_LOOSE_REACH = 160.0;

// How far a sheet of leaves reaches from its block's middle along each axis, in blocks: nearly twice as far as the
// block's own faces, thinning out over its outer half (blockSheetLook).
static const float BLOCK_TUFT_REACH = 0.95;

// How far a vine's sheet stands off the block it clings to, in blocks.
static const float BLOCK_VINE_OFF = 0.06;

// The sheets of leaves of a bushy block, each by the way it runs across and the way it runs up from the block's
// middle (mesh::TUFT_SHEETS): two upright from corner to corner, four that lean.
static const float3 BLOCK_TUFT_ACROSS[6] = {
    float3(1, 0, 1), float3(1, 0, -1), float3(1, 0, 0), float3(1, 0, 0), float3(0, 0, 1), float3(0, 0, 1)
};
static const float3 BLOCK_TUFT_UP[6] = {
    float3(0, 1, 0), float3(0, 1, 0), float3(0, 1, 1), float3(0, 1, -1), float3(1, 1, 0), float3(-1, 1, 0)
};

// A number for a block of the world and `salt`, from whole numbers alone.
uint blockNumber(int3 block, uint salt)
{
    uint h = uint(block.x) * 0x9E3779B1u ^ uint(block.y) * 0x85EBCA77u ^ uint(block.z) * 0xC2B2AE3Du ^ salt * 0x27D4EB2Fu;
    h ^= h >> 15;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12;
    h *= 0x297A2D39u;
    h ^= h >> 15;
    return h;
}

// How many blocks a loose quad's sheet measures across and up: a sheet of leaves half as large again as its
// block, longer along a diagonal; a vine's as its block, or its diagonal where it hangs free.
float2 blockSheetSize(uint loose, uint sheet)
{
    if (loose == BLOCK_TUFT)
    {
        float reach = BLOCK_TUFT_REACH * 2.0;
        return sheet < 2 ? float2(reach * 1.41421356, reach) : float2(reach, reach * 1.41421356);
    }
    return float2((sheet & 7) < 4 ? 1.0 : 1.41421356, 1.0);
}

// Corner `corner` of a loose quad (voxear_terrain::blocks::mesh::ChunkMesh::loose) of the block at `at` in its
// chunk: a sheet of a bushy block's leaves, crossed through the block's middle and reaching out past it, or a
// sheet of a vine. Seen from both sides: its corners are taken the other way round where `eye` is behind it, so
// it is never turned away. It shrinks to nothing over the last quarter of the way to where loose quads end.
BlockPoint loosePoint(BlockWorld world, uint2 quad, uint taken, float3 eye)
{
    uint first = quad.x;
    uint3 at = uint3(first & 31, (first >> 5) & 31, (first >> 10) & 31);
    uint kind = (first >> 25) & 7;
    uint sheet = (first >> 15) & 1023;
    int4 chunk = world.origins[quad.y >> 16];
    int3 block = chunk.xyz * 32 + int3(at);
    float3 middle = float3(at) + 0.5;
    float3 across;
    float3 up;
    float3 from;
    float reach = 1.0;
    if (kind == BLOCK_TUFT)
    {
        // Each block's sheets a little off its middle and a size of their own, so a crown is no lattice.
        uint number = blockNumber(block, 11);
        float3 off = float3(number & 255, (number >> 8) & 255, (number >> 16) & 255) / 255.0 - 0.5;
        float size = BLOCK_TUFT_REACH * (0.88 + 0.24 * float(number >> 24) / 255.0);
        from = middle + off * 0.14;
        across = BLOCK_TUFT_ACROSS[min(sheet, 5u)] * size;
        up = BLOCK_TUFT_UP[min(sheet, 5u)] * size;
        reach = 1.6;
    }
    else
    {
        uint side = sheet & 7;
        up = float3(0.0, 0.5, 0.0);
        from = middle;
        if (side < 4)
        {
            // Against the block beside it along +x, -x, +z or -z: on its side, as far into its cube as that side
            // lies (a log thinner than a block), and drawn as wide as the side is (mesh::climbed).
            float3 toward = side < 2 ? float3(side == 0 ? 1.0 : -1.0, 0.0, 0.0) : float3(0.0, 0.0, side == 2 ? 1.0 : -1.0);
            float inset = float((sheet >> 4) & 15) / 16.0;
            float edges = float((quad.y >> 10) & 15) / 16.0;
            from += toward * (0.5 - BLOCK_VINE_OFF + inset);
            across = float3(-toward.z, 0.0, toward.x) * (0.5 - edges);
        }
        else
        {
            across = float3(0.5, 0.0, side == 4 ? 0.5 : -0.5);
        }
    }
    float3 facing = normalize(cross(across, up));
    float blockSize = world.blockSize;
    float3 centre = world.corner + (float3(chunk.xyz * 32) + from) * blockSize;
    // Shrunk away before the distance loose quads stop at.
    float away = length(centre - eye) / (BLOCK_LOOSE_REACH * blockSize);
    float shown = kind == BLOCK_TUFT ? 1.0 - smoothstep(0.75, 1.0, away) : 1.0;
    // Its corners as its triangles take them, or seen from behind mirrored across it, which takes each triangle's
    // corners the other way round.
    static const uint MIRRORED[4] = { 0, 3, 2, 1 };
    bool behind = dot(eye - centre, facing) < 0.0;
    uint corner = behind ? MIRRORED[taken] : taken;
    float2 sign = float2(corner == 1 || corner == 2 ? 1.0 : -1.0, corner >= 2 ? 1.0 : -1.0);
    float3 offset = (across * sign.x + up * sign.y) * shown;
    BlockPoint b;
    b.slot = quad.y >> 16;
    b.world = centre + offset * blockSize;
    // Lit as a soft mass: leaves from their block's middle outwards and up, a vine as it faces, and up.
    float3 toEye = behind ? -facing : facing;
    b.normal = kind == BLOCK_TUFT ? normalize(normalize(offset + float3(0.0, 1e-3, 0.0)) * 0.35 + float3(0.0, 1.0, 0.0))
                                  : normalize(toEye * 0.7 + float3(0.0, 0.6, 0.0));
    b.surface = quad.y & 0xFF;
    b.shade = 1.0;
    // The corner of its block's cube nearest it moves it, as that corner moves the block's own faces.
    int3 nearest = int3(offset.x > 0.0 ? 1 : 0, offset.y > 0.0 ? 1 : 0, offset.z > 0.0 ? 1 : 0);
    b.sways = chunk.w == 0 && ((first >> (28 + corner)) & 1) != 0;
    b.corner = block + nearest;
    b.joins = 0;
    b.loose = kind;
    b.edges = 0;
    b.extent = 0;
    b.sheet = sheet & 15;
    b.open = (quad.y >> 8) & 3;
    // A vine's pattern runs down its whole length: its number is its column's alone.
    b.seed = blockNumber(kind == BLOCK_TUFT ? block : int3(block.x, 0, block.z), 3 + (sheet & 7)) & 0xFFFF;
    b.across = sign * 0.5 + 0.5;
    b.reach = reach;
    b.part = 0;
    b.posedBy = 0.0;
    b.back = 0.0;
    b.lit = float2(1.0, 0.0);
    return b;
}

// Vertex `vertexId` of a world drawn smooth: its corners one after another in the world's pool from the run's start on,
// two pairs of words each. Its surface is its block's top, sides and bottom, a byte each.
BlockPoint smoothPoint(BlockWorld world, uint vertexId)
{
    uint at = blockRun() + vertexId * 2;
    uint2 first = world.quads[at];
    uint2 second = world.quads[at + 1];
    // In 1024ths of a block from two blocks before its chunk's corner.
    float3 local = float3(first.x & 0xFFFF, first.x >> 16, first.y & 0xFFFF) / 1024.0 - 2.0;
    int4 chunk = world.origins[first.y >> 16];
    float blockSize = world.blockSize * float(1u << uint(chunk.w));
    float2 folded = float2(second.x & 0xFFF, (second.x >> 12) & 0xFFF) / 4095.0 * 2.0 - 1.0;
    float3 n = float3(folded.x, 1.0 - abs(folded.x) - abs(folded.y), folded.y);
    if (n.y < 0.0)
    {
        n.xz = (1.0 - abs(folded.yx)) * select(folded >= 0.0, float2(1.0), float2(-1.0));
    }
    BlockPoint b;
    b.slot = first.y >> 16;
    b.world = world.corner + (float3(chunk.xyz * 32) + local) * blockSize;
    b.normal = normalize(n);
    b.surface = (second.y & 0xFFFF) | ((second.x >> 24) << 16);
    b.shade = 1.0;
    b.sways = false;
    b.corner = 0;
    b.joins = 0;
    b.loose = 0;
    b.edges = 0;
    b.extent = 0;
    b.sheet = 0;
    b.open = 3;
    b.seed = 0;
    b.across = 0.0;
    b.reach = 1.0;
    b.part = 0;
    b.posedBy = 0.0;
    b.back = 0.0;
    b.lit = float2(1.0, 0.0);
    return b;
}

// The surfaces of corner `corner` of a world drawn smooth, counted from the run's start on: its ground's top, sides and
// bottom, a byte each.
uint smoothSurfaces(BlockWorld world, uint corner)
{
    uint2 second = world.quads[blockRun() + corner * 2 + 1];
    return (second.y & 0xFFFF) | ((second.x >> 24) << 16);
}

// Vertex `vertexId` of a quad of `world`, six to a quad, its quads one after another in the world's pool from the
// run's start on, as its water is drawn.
BlockPoint cubePoint(BlockWorld world, uint vertexId, bool loose = false)
{
    return cubeCorner(world, vertexId / 6, BLOCK_CORNERS[vertexId % 6], loose);
}

// Corner `taken` of quad `index` of the run of `world`'s quads being drawn, as its triangles take them (0, 1, 2 and
// 0, 2, 3): split from its first corner to its third, or, where its shading runs the other way, from its second to
// its fourth.
BlockPoint cubeCorner(BlockWorld world, uint index, uint taken, bool loose)
{
    uint2 quad = world.quads[blockRun() + index];
    uint first = quad.x;
    uint3 at = uint3(first & 31, (first >> 5) & 31, (first >> 10) & 31);
    float2 size = float2(((first >> 15) & 31) + 1, ((first >> 20) & 31) + 1);
    // A face drawn with a material whose pictures are a joining face's five tiles is one block, and keeps the faces
    // round it that it joins where its size would be.
    // And so is a face drawn with a look's twin, which keeps what creeps over it there and where its swaying corners
    // would be: it sways at none.
    uint joins = 0;
    uint swaying = first >> 28;
    if (world.surfaceCount > 0)
    {
        TerrainSurface drawn = world.surfaces[min(quad.y & 0xFF, world.surfaceCount - 1)];
        if ((drawn.flags & TERRAIN_SURFACE_MIXED) != 0)
        {
            joins = ((first >> 15) & 0x3FF) | (swaying << 10);
            size = float2(1.0, 1.0);
            swaying = 0;
        }
        else if ((buffers()->materials[drawn.material].flags & MATERIAL_CONNECTED) != 0)
        {
            joins = (first >> 15) & 0xFF;
            size = float2(1.0, 1.0);
        }
    }
    uint facing = (first >> 25) & 7;
    // A face of a box of a block of parts, two quads' words, and the second of them, which draws nothing.
    if (facing == BLOCK_VINE && (first & BLOCK_PART_HEAD) != 0)
    {
        BlockPoint part = partPoint(world, quad, world.quads[blockRun() + index + 1], taken);
        part.lit = blockCornerLight(world, blockRun() + index, 0);
        return part;
    }
    if (facing == BLOCK_VINE && (first & BLOCK_PART_TAIL) != 0)
    {
        BlockPoint none = partPoint(world, world.quads[blockRun() + index - 1], quad, 0);
        return none;
    }
    if (facing >= BLOCK_TUFT && loose)
    {
        // A lamp's shadow is kept from frame to frame, so its sheets are as its lamp sees them, wherever the camera is.
        bool lamp = push.list >= LIST_LOCAL_SHADOW && push.list < LIST_LOCAL_SHADOW + LOCAL_SHADOW_LIGHTS;
        float3 eye = lamp ? push.frame->localShadows.casters[push.list - LIST_LOCAL_SHADOW].xyz : push.frame->cameraPosition;
        BlockPoint sheet = loosePoint(world, quad, taken, eye);
        sheet.lit = blockCornerLight(world, blockRun() + index, 0);
        return sheet;
    }
    uint4 shades = (uint4(quad.y) >> uint4(8, 10, 12, 14)) & 3;
    bool flip = shades.x + shades.z < shades.y + shades.w;
    float2 lights[4] = { float2(1.0, 0.0), float2(1.0, 0.0), float2(1.0, 0.0), float2(1.0, 0.0) };
    if ((world.flags & BLOCKS_LIT) != 0)
    {
        // Lit by its blocks' light, split along the diagonal between the corners lighter by their shading and light
        // together.
        float4 bright;
        for (uint c = 0; c < 4; c++)
        {
            lights[c] = blockCornerLight(world, blockRun() + index, c);
            bright[c] = (float(shades[c]) + 1.0) * (0.1 + max(lights[c].x, lights[c].y));
        }
        flip = bright.x + bright.z < bright.y + bright.w;
    }
    uint corner = flip ? (taken + 1) & 3 : taken;
    uint3 axes = blockAxes(facing);
    bool out = (facing & 1) == 0;
    // Its face is on the block's far side along a facing it faces along, on its near side against one.
    float3 p = float3(at) + blockAxis(axes.x) * (out ? 1.0 : 0.0);
    p += blockAxis(axes.y) * (corner == 1 || corner == 2 ? size.x : 0.0);
    p += blockAxis(axes.z) * (corner >= 2 ? size.y : 0.0);
    // Its chunk's place, in its level's chunks; a coarser level's blocks as many times larger.
    int4 chunk = world.origins[quad.y >> 16];
    float blockSize = world.blockSize * float(1u << uint(chunk.w));
    BlockPoint b;
    b.slot = quad.y >> 16;
    b.world = world.corner + (float3(chunk.xyz * 32) + p) * blockSize;
    b.normal = blockAxis(axes.x) * (out ? 1.0 : -1.0);
    b.surface = quad.y & 0xFF;
    b.shade = float(shades[corner]) / 3.0;
    b.lit = lights[corner];
    // Only the world's own blocks sway: a far ring's are too large to.
    b.sways = chunk.w == 0 && ((swaying >> corner) & 1) != 0;
    b.corner = chunk.xyz * 32 + int3(p);
    b.joins = joins | (uint(chunk.w) << 14);
    b.loose = 0;
    b.edges = world.light[(blockRun() + index) * 2 + 1] & 15;
    bool turned = axes.y != (axes.x + 1) % 3;
    uint2 low = turned ? uint2(at[axes.z], at[axes.y]) : uint2(at[axes.y], at[axes.z]);
    uint2 span = uint2(turned ? size.yx : size.xy) - 1;
    b.extent = low.x | (low.y << 5) | (span.x << 10) | (span.y << 15);
    b.sheet = 0;
    b.open = 3;
    b.seed = 0;
    b.across = 0.0;
    b.reach = 1.0;
    b.part = 0;
    b.posedBy = 0.0;
    b.back = 0.0;
    return b;
}

// The bits of a part quad's first and second quads' words (voxear_terrain::blocks::mesh::PART_HEAD and PART_TAIL).
static const uint BLOCK_PART_HEAD = 1u << 24;
static const uint BLOCK_PART_TAIL = 1u << 23;
// And the first's for a part that moves.
static const uint BLOCK_PART_MOVES = 1u << 23;

// The six ways a block can face (voxear_terrain::blocks::shape::BlockFacing): north, east, south, west, up, down.
float3 blockFacingWay(uint facing)
{
    static const float3 WAYS[6] = { float3(0, 0, -1), float3(1, 0, 0), float3(0, 0, 1), float3(-1, 0, 0), float3(0, 1, 0), float3(0, -1, 0) };
    return WAYS[min(facing, 5u)];
}

// `v` turned `angle` radians about the unit axis `axis`, as a right hand curls.
float3 turnAbout(float3 v, float3 axis, float angle)
{
    float s = sin(angle);
    float c = cos(angle);
    return v * c + cross(axis, v) * s + axis * dot(axis, v) * (1.0 - c);
}

// How far along its way from one key to the next a motion is, a share `t` of the time, as `ease` goes.
float motionEase(uint ease, float t)
{
    t = saturate(t);
    if (ease == 1)
    {
        return t * t * (3.0 - 2.0 * t);
    }
    if (ease == 2)
    {
        return t >= 1.0 ? 1.0 : 0.0;
    }
    return t;
}

// How far a motion has its parts turned (radians) and moved (sixteenths) `time` seconds in, as
// voxear_terrain::blocks::shape::BlockMotion::at has it.
float2 motionAt(BlockMotion motion, float time)
{
    if (motion.count == 0)
    {
        return 0.0;
    }
    BlockMotionKey first = motion.keys[0];
    if (time <= first.time || motion.count == 1)
    {
        return float2(first.turn, first.shift);
    }
    for (uint i = 0; i + 1 < min(motion.count, 8u); i++)
    {
        BlockMotionKey from = motion.keys[i];
        BlockMotionKey to = motion.keys[i + 1];
        if (time <= to.time)
        {
            float share = motionEase(from.ease, (time - from.time) / max(to.time - from.time, 1e-6));
            return float2(lerp(from.turn, to.turn, share), lerp(from.shift, to.shift, share));
        }
    }
    BlockMotionKey last = motion.keys[min(motion.count, 8u) - 1];
    return float2(last.turn, last.shift);
}

// How far into its motion the block at `block` is, `ago` seconds before now: at its end where it rests open (or
// on), at its start where it rests shut, and where it has got to while it moves.
float motionTime(BlockWorld world, BlockMotion motion, int3 block, bool open, float ago)
{
    for (uint i = 0; i < min(world.movingCount, 64u); i++)
    {
        MovingBlock moving = world.moving[i];
        if (all(moving.at.xyz == block))
        {
            float since = max(moving.timing.x - ago, 0.0);
            return open ? since : motion.length - since;
        }
    }
    return open ? motion.length : 0.0;
}

// How far a block that hangs is swung, at `time`, as a turn about an axis through what holds it up, a little:
// downwind as the wind blows over where it hangs from, to and fro at a pace of its own, and away from what brushes
// past it (foliagePush). `swing` is the most it swings, in radians.
float3 hangSwing(Frame* frame, float3 anchor, int3 holder, float swing, float time)
{
    Wind wind = frame->wind;
    float3 tilt = 0.0;
    if (wind.strength > 0.0)
    {
        float push = saturate(max(windPush(wind, levelPosition(frame, anchor, 4096.0).xz, time), 0.0) / 1.5);
        float phase = float(blockNumber(holder, 29) & 1023) / 1023.0 * 6.2831853;
        float to = 0.55 + 0.3 * sin(time * 1.3 + phase) + 0.15 * sin(time * 2.9 + phase * 1.7);
        float side = sin(time * 1.1 + phase * 2.3) * 0.25;
        float2 along = wind.direction * to + float2(-wind.direction.y, wind.direction.x) * side;
        tilt += float3(along.x, 0.0, along.y) * push;
    }
    float2 pushed = foliagePush(frame, anchor);
    tilt += float3(pushed.x, 0.0, pushed.y) * 0.6;
    float amount = length(tilt);
    if (amount < 1e-4)
    {
        return 0.0;
    }
    // Swung as a pendulum: the axis across the way it tips, as far as it tips, no further than its swing.
    float3 way = tilt / amount;
    return normalize(cross(float3(0.0, -1.0, 0.0), way)) * (min(amount, 1.0) * swing);
}

// Corner `vertex` (as its triangles take them) of a face of a box of a block of parts
// (voxear_terrain::blocks::mesh::PartQuad), from its two quads' words: posed by its block's motion where it moves,
// swung where its block hangs. Where it rests unmoved and how its motion has carried it are kept for its pictures,
// which stay on it as it moves.
BlockPoint partPoint(BlockWorld world, uint2 head, uint2 tail, uint vertex)
{
    Frame* frame = push.frame;
    uint3 at = uint3(head.x & 31, (head.x >> 5) & 31, (head.x >> 10) & 31);
    uint facing = (head.x >> 15) & 7;
    float plane = float((head.x >> 18) & 31);
    bool moves = ((head.x >> 23) & 1) != 0;
    float2 across = float2(head.x >> 28, tail.x & 31);
    float2 up = float2((head.y >> 8) & 15, (tail.x >> 5) & 31);
    uint hangs = (head.y >> 12) & 15;
    uint motion = (tail.x >> 10) & 63;
    bool open = ((tail.x >> 16) & 1) != 0;
    float3 axis = blockFacingWay((tail.x >> 17) & 7);
    float3 pivot = float3(tail.y & 31, (tail.y >> 5) & 31, (tail.y >> 10) & 31) * 0.5;
    uint corner = vertex;
    uint3 axes = blockAxes(facing);
    bool out = (facing & 1) == 0;
    // In sixteenths of its block, from its corner.
    float3 p = blockAxis(axes.x) * plane;
    p += blockAxis(axes.y) * (corner == 1 || corner == 2 ? across.y : across.x);
    p += blockAxis(axes.z) * (corner >= 2 ? up.y : up.x);
    float3 normal = blockAxis(axes.x) * (out ? 1.0 : -1.0);
    int4 chunk = world.origins[head.y >> 16];
    float blockSize = world.blockSize * float(1u << uint(chunk.w));
    int3 block = chunk.xyz * 32 + int3(at);
    float3 rest = world.corner + (float3(block) + p / 16.0) * blockSize;
    float3 posed = p;
    float3 before = p;
    float3 turned = normal;
    if (moves && motion > 0 && motion <= world.motionCount)
    {
        BlockMotion kept = world.motions[motion - 1];
        float2 now = motionAt(kept, motionTime(world, kept, block, open, 0.0));
        float2 then = motionAt(kept, motionTime(world, kept, block, open, frame->deltaTime));
        posed = pivot + turnAbout(p - pivot, axis, now.x) + axis * now.y;
        before = pivot + turnAbout(p - pivot, axis, then.x) + axis * then.y;
        turned = turnAbout(normal, axis, now.x);
    }
    float3 placed = world.corner + (float3(block) + posed / 16.0) * blockSize;
    float3 placedBefore = world.corner + (float3(block) + before / 16.0) * blockSize;
    if (hangs > 0 && motion > 0 && motion <= world.motionCount && chunk.w == 0)
    {
        // Swung about the bottom of what holds it up, the whole hanging run alike.
        float swing = world.motions[motion - 1].swing;
        int3 holder = block + int3(0, int(hangs), 0);
        float3 anchor = world.corner + (float3(holder) + float3(0.5, 0.0, 0.5)) * blockSize;
        float3 now = hangSwing(frame, anchor, holder, swing, frame->time);
        float3 then = hangSwing(frame, anchor, holder, swing, frame->time - frame->deltaTime);
        float nowAngle = length(now);
        float thenAngle = length(then);
        if (nowAngle > 0.0)
        {
            placed = anchor + turnAbout(placed - anchor, now / nowAngle, nowAngle);
            turned = turnAbout(turned, now / nowAngle, nowAngle);
        }
        if (thenAngle > 0.0)
        {
            placedBefore = anchor + turnAbout(placedBefore - anchor, then / thenAngle, thenAngle);
        }
    }
    BlockPoint b;
    b.slot = head.y >> 16;
    b.world = placed;
    b.normal = turned;
    b.surface = head.y & 0xFF;
    b.shade = 1.0;
    b.sways = false;
    b.corner = block;
    b.joins = uint(chunk.w) << 14;
    b.loose = 0;
    b.edges = 0;
    b.extent = 0;
    b.sheet = 0;
    b.open = 3;
    b.seed = 0;
    b.across = 0.0;
    b.reach = 1.0;
    // The way it rests facing, as a block can face: east, west, up, down, south, north from its facing's number.
    static const uint FACES[6] = { 1, 3, 4, 5, 2, 0 };
    b.part = 1 | (FACES[facing] << 1);
    b.posedBy = placed - rest;
    b.back = placedBefore - placed;
    b.lit = float2(1.0, 0.0);
    return b;
}

// `v` turned by the quaternion `q`.
float3 quaternionTurn(float4 q, float3 v)
{
    float3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

// `b`, a corner of a world drawn turned, turned about the world's corner. Its pictures are read where it rests, as a
// moving part's are, so they stay on it as it turns: a face of a cube says the way it faces as it rests, as a part's
// face does.
BlockPoint turnedPoint(BlockWorld world, BlockPoint b)
{
    float3 turned = world.corner + quaternionTurn(world.turn, b.world - world.corner);
    b.posedBy += turned - b.world;
    b.world = turned;
    b.back = quaternionTurn(world.turn, b.back);
    if (b.part == 0 && b.loose == 0)
    {
        // East, west, up, down, south, north, as partPoint numbers the ways a face of a block can face.
        float3 n = b.normal;
        float3 a = abs(n);
        uint facing = a.x >= a.y && a.x >= a.z ? (n.x > 0.0 ? 1u : 3u) : a.y >= a.z ? (n.y > 0.0 ? 4u : 5u) : (n.z > 0.0 ? 2u : 0u);
        b.part = 1 | (facing << 1);
    }
    b.normal = quaternionTurn(world.turn, b.normal);
    return b;
}

// Vertex `vertexId` of the world `push.level` names (its number and one): a quad's corner, or, drawn smooth, a
// triangle's; turned where the world is drawn turned.
BlockPoint blockPoint(uint vertexId)
{
    BlockWorld world = buffers()->blockWorlds[push.level - 1];
    if ((world.flags & BLOCKS_SMOOTH) != 0)
    {
        return smoothPoint(world, vertexId);
    }
    // Four vertices a quad, which the index buffer takes as its two triangles.
    BlockPoint b = cubeCorner(world, vertexId / 4, vertexId % 4, true);
    return (world.flags & BLOCKS_TURNED) != 0 ? turnedPoint(world, b) : b;
}
