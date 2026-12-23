// Worlds of blocks lit once a pixel: after the depth pass has said which face each pixel shows (blockFaceFragment), a
// pass over the whole picture finds each pixel's place on its face and shades it as blocks.slang does. Shaded as they
// are drawn, faces a few pixels wide light most of their pixels more than once, as a GPU shades two by two.
//
// Nearly every face is lit by a program that knows it rests: a face of a cube, whether or not the wind sways it, a box's
// of a block of parts, or a sheet of leaves. The few that move, hang or belong to a world drawn turned are lit by
// another of their own (blocks_once_moving.slang), which leaves the first small enough to keep all it works with at hand.

#define BLOCKS_LIT_ONCE
#ifndef BLOCKS_MOVING
#define BLOCKS_AT_REST
#endif
#include "blocks.slang"

struct OnceOut
{
    float4 position : SV_Position;
};

[shader("vertex")]
OnceOut blockOnceVertex(uint vertexId : SV_VertexID)
{
    OnceOut o;
    o.position = float4(fullscreenNdc(vertexId), 0.0, 1.0);
    return o;
}

// How much of a triangle's second and third corner the point `at` on it is, its first corner at the origin and the
// other two at `b` and `c`.
float2 onceShares(float3 b, float3 c, float3 at)
{
    float bb = dot(b, b);
    float bc = dot(b, c);
    float cc = dot(c, c);
    float ab = dot(at, b);
    float ac = dot(at, c);
    float across = bb * cc - bc * bc;
    return across > 0.0 ? float2(cc * ab - bc * ac, bb * ac - bc * ab) / across : float2(0.0);
}

// Where the ray through `pixel` meets the plane through `through` facing `facing`, from the camera.
float3 onceMeets(Frame* frame, float2 pixel, float3 through, float3 facing)
{
    EyeRay ray = eyeRay(frame, pixel / float2(frame->viewport) * 2.0 - 1.0);
    float3 from = ray.origin - frame->cameraPosition;
    float along = dot(ray.direction, facing);
    return from + ray.direction * (dot(through - from, facing) / (abs(along) > 1e-9 ? along : 1e-9));
}

// A value given at the corners of a face, at `f` across and up it from 0 to 1, as its two triangles have it in between:
// split from its first corner to its third, or, `flip`, from its second to its fourth.
float3 onceBetween(float3 corners[4], float2 f, bool flip)
{
    if (flip)
    {
        return f.x + f.y >= 1.0
            ? corners[2] + (corners[3] - corners[2]) * (1.0 - f.x) + (corners[1] - corners[2]) * (1.0 - f.y)
            : corners[0] + (corners[1] - corners[0]) * f.x + (corners[3] - corners[0]) * f.y;
    }
    return f.x >= f.y ? corners[0] + (corners[1] - corners[0]) * f.x + (corners[2] - corners[1]) * f.y
                      : corners[0] + (corners[2] - corners[3]) * f.x + (corners[3] - corners[0]) * f.y;
}

// Whether quad `quad` of `world` rests: no motion of its own moves it, nor is its world turned.
bool onceRests(BlockWorld world, uint2 quad)
{
    uint kind = (quad.x >> 25) & 7;
    bool part = kind == BLOCK_VINE && (quad.x & BLOCK_PART_HEAD) != 0;
    bool still = !part || ((quad.x & BLOCK_PART_MOVES) == 0 && ((quad.y >> 12) & 15) == 0);
    return still && (world.flags & BLOCKS_TURNED) == 0;
}

#ifdef BLOCKS_AT_REST
// What blockVertex and the rasteriser make at `pixel` of a face that rests, quad `index` of world `number`: read off its
// words where nothing sways it, as it lies along its chunk's axes, and from its four corners where the wind does or it is
// a sheet of leaves.
VertexOut onceFace(Frame* frame, BlockWorld world, uint number, uint index, uint2 quad, int4 chunk, float4 pixel)
{
    uint first = quad.x;
    uint3 at = uint3(first & 31, (first >> 5) & 31, (first >> 10) & 31);
    float2 size = float2(((first >> 15) & 31) + 1, ((first >> 20) & 31) + 1);
    uint joins = 0;
    uint swaying = chunk.w == 0 && frame->wind.bend > 0.0 ? first >> 28 : 0;
    uint kind = (first >> 25) & 7;
    bool part = kind == BLOCK_VINE && (first & BLOCK_PART_HEAD) != 0;
    bool sheet = kind >= BLOCK_TUFT && !part;
    swaying = part ? 0 : swaying;
    if (!part && !sheet && world.surfaceCount > 0)
    {
        TerrainSurface drawn = world.surfaces[min(quad.y & 0xFF, world.surfaceCount - 1)];
        if ((drawn.flags & TERRAIN_SURFACE_MIXED) != 0)
        {
            joins = ((first >> 15) & 0x3FF) | ((first >> 28) << 10);
            swaying = 0;
            size = float2(1.0);
        }
        else if ((buffers()->materials[drawn.material].flags & MATERIAL_CONNECTED) != 0)
        {
            joins = (first >> 15) & 0xFF;
            size = float2(1.0);
        }
    }
    uint facing = part ? (first >> 15) & 7 : (sheet ? 0 : kind);
    uint3 axes = blockAxes(facing);
    bool out = (facing & 1) == 0;
    float blockSize = world.blockSize * float(1u << uint(chunk.w));
    // Where the face's first corner is in its block.
    float3 inset = blockAxis(axes.x) * (out ? 1.0 : 0.0);
    if (part)
    {
        // Kept in sixteenths of its block over two quads' words (partPoint).
        uint tail = world.quads[index + 1].x;
        float2 from = float2(first >> 28, (quad.y >> 8) & 15) / 16.0;
        size = float2(tail & 31, (tail >> 5) & 31) / 16.0 - from;
        inset = blockAxis(axes.x) * (float((first >> 18) & 31) / 16.0) + blockAxis(axes.y) * from.x
            + blockAxis(axes.z) * from.y;
    }
    float3 low = world.corner - frame->cameraPosition + (float3(chunk.xyz * 32) + float3(at) + inset) * blockSize;
    float3 normal = blockAxis(axes.x) * (out ? 1.0 : -1.0);
    float3 met = onceMeets(frame, pixel.xy, low, normal);
    onceDx = onceMeets(frame, pixel.xy + float2(1.0, 0.0), low, normal) - met;
    onceDy = onceMeets(frame, pixel.xy + float2(0.0, 1.0), low, normal) - met;
    float3 along = (met - low) / blockSize;
    float2 f = saturate(float2(dot(along, blockAxis(axes.y)), dot(along, blockAxis(axes.z))) / size);

    // Each corner's shading and light, split along the diagonal cubeCorner splits it.
    float4 shades = part || sheet ? float4(3.0) : float4((uint4(quad.y) >> uint4(8, 10, 12, 14)) & 3);
    bool lit = (world.flags & BLOCKS_LIT) != 0;
    uint4 bytes = part || sheet ? uint4(0) : uint4(0, 8, 16, 24);
    uint4 light = lit ? (uint4(world.light[index * 2]) >> bytes) & 0xFF : uint4(0xF0);
    float4 sky = float4(light >> 4) / 15.0;
    float4 glow = float4(light & 15) / 15.0;
    float4 bright = lit ? (shades + 1.0) * (0.1 + max(sky, glow)) : shades;
    bool flip = bright.x + bright.z < bright.y + bright.w;
    float3 corners[4] = {
        float3(shades.x / 3.0, sky.x, glow.x), float3(shades.y / 3.0, sky.y, glow.y),
        float3(shades.z / 3.0, sky.z, glow.z), float3(shades.w / 3.0, sky.w, glow.w)
    };
    float3 movedBy = 0.0;
    float3 movedThen = 0.0;
    float2 across = 0.0;
    uint loose = 0;
    if (swaying != 0 || sheet)
    {
        // Its corners where the wind has them now, and where it had them a frame ago.
        float3 wide = blockAxis(axes.y) * size.x;
        float3 tall = blockAxis(axes.z) * size.y;
        float3 sides[4] = { float3(0.0), wide, wide + tall, tall };
        float3 foot = float3(at) + blockAxis(axes.x) * (out ? 1.0 : 0.0);
        float3 now[4];
        float3 then[4];
        float3 places[4];
        float3 normals[4];
        float2 acrosses[4];
        for (uint i = 0; i < 4; i++)
        {
            BlockPoint b;
            if (sheet)
            {
                b = loosePoint(world, quad, i, frame->cameraPosition);
                normals[i] = b.normal;
                acrosses[i] = b.across;
                loose = blockLooseWord(b);
            }
            else
            {
                b = (BlockPoint)0;
                b.sways = ((swaying >> i) & 1) != 0;
                b.world = low + frame->cameraPosition + sides[i] * blockSize;
                b.corner = chunk.xyz * 32 + int3(foot + sides[i]);
                b.reach = 1.0;
            }
            now[i] = blockSway(frame, world, b, frame->time);
            then[i] = blockSway(frame, world, b, frame->time - frame->deltaTime);
            places[i] = b.world - frame->cameraPosition + now[i];
        }
        // The triangle of the two the pixel is on, by which side of their shared edge its ray passes.
        uint a = flip ? 1 : 0;
        float3 edge = places[a + 2] - places[a];
        EyeRay ray = eyeRay(frame, pixel.xy / float2(frame->viewport) * 2.0 - 1.0);
        float3 from = ray.origin - frame->cameraPosition;
        // Square to both that edge and the ray, so every point of the ray is as far along it.
        float3 beside = cross(edge, ray.direction);
        uint other = (a + 1) & 3;
        if (dot(beside, from - places[a]) * dot(beside, places[other] - places[a]) < 0.0)
        {
            other = (a + 3) & 3;
        }
        uint far = a + 2;
        float3 facingNow = cross(places[other] - places[a], places[far] - places[a]);
        met = onceMeets(frame, pixel.xy, places[a], facingNow);
        onceDx = onceMeets(frame, pixel.xy + float2(1.0, 0.0), places[a], facingNow) - met;
        onceDy = onceMeets(frame, pixel.xy + float2(0.0, 1.0), places[a], facingNow) - met;
        float2 shares = saturate(onceShares(places[other] - places[a], places[far] - places[a], met - places[a]));
        float3 weights = float3(saturate(1.0 - shares.x - shares.y), shares);
        movedBy = now[a] * weights.x + now[other] * weights.y + now[far] * weights.z;
        movedThen = then[a] * weights.x + then[other] * weights.y + then[far] * weights.z;
        if (sheet)
        {
            float3 ab = places[other] - places[a];
            float3 ac = places[far] - places[a];
            float2 right = onceShares(ab, ac, onceDx);
            float2 below = onceShares(ab, ac, onceDy);
            float2 u = acrosses[other] - acrosses[a];
            float2 v = acrosses[far] - acrosses[a];
            normal = normals[a] * weights.x + normals[other] * weights.y + normals[far] * weights.z;
            across = acrosses[a] * weights.x + acrosses[other] * weights.y + acrosses[far] * weights.z;
            onceUvDx = u * right.x + v * right.y;
            onceUvDy = u * below.x + v * below.y;
        }
        along = (met - movedBy - low) / blockSize;
        f = saturate(float2(dot(along, blockAxis(axes.y)), dot(along, blockAxis(axes.z))) / size);
    }
    float3 here = onceBetween(corners, f, flip);

    bool turned = axes.y != (axes.x + 1) % 3;
    uint2 start = turned ? uint2(at[axes.z], at[axes.y]) : uint2(at[axes.y], at[axes.z]);
    uint2 span = uint2(turned ? size.yx : size.xy) - 1;
    uint edges = part || sheet ? 0 : world.light[index * 2 + 1] & 15;
    // The way a part's face faces as it rests, as partPoint numbers them: east, west, up, down, south, north.
    uint rests = part ? 1 | (((0x025431u >> (facing * 4)) & 7) << 1) : 0;
    VertexOut o;
    o.position = pixel;
    o.worldPosition = met + frame->cameraPosition;
    o.cuts[0] = 0.0;
    o.cuts[1] = 0.0;
    o.normal = normal;
    o.tangent = float4(normalizeOr(float3(normal.y, -normal.x, 0.0), float3(1.0, 0.0, 0.0)), 1.0);
    o.uv = sheet ? across : float2(here.x, float(joins | (uint(chunk.w) << 14) | (rests << 20)));
    o.material = world.material;
    // As blockLooseWord has it for a face of a cube.
    o.lod = sheet ? loose : (quad.y & 0xFF) | (part ? 0 : (start.x | (start.y << 5) | (span.x << 10) | (span.y << 15)) << 12);
    o.instance = world.anchor;
    o.fade = 0;
    o.cluster = number | ((quad.y >> 16) << 8) | (edges << 24);
    o.currentClip = transform(frame->unjitteredViewProj, float4(o.worldPosition, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(o.worldPosition - movedBy + movedThen, 1.0));
    o.moved = movedBy;
    o.hidden = 0.0;
    o.lightmapUv = lit ? here.yz : float2(0.0);
    o.tint = 0;
    o.varying = 0.0;
    return o;
}

#else
// What blockVertex and the rasteriser make at `pixel` of a face that moves, quad `index` of world `number`.
VertexOut onceFace(Frame* frame, BlockWorld world, uint number, uint index, uint2 quad, int4 chunk, float4 pixel)
{
    BlockPoint corners[4];
    float3 swayed[4];
    float3 at[4];
    for (uint i = 0; i < 4; i++)
    {
        BlockPoint b = cubeCorner(world, index, i, true);
        corners[i] = (world.flags & BLOCKS_TURNED) != 0 ? turnedPoint(world, b) : b;
        swayed[i] = blockSway(frame, world, corners[i], frame->time);
        at[i] = corners[i].world + swayed[i] - frame->cameraPosition;
    }
    // Its two triangles are its corners 0, 1, 2 and 0, 2, 3.
    uint second = 1;
    uint third = 2;
    float3 facing = cross(at[1] - at[0], at[2] - at[0]);
    float3 met = onceMeets(frame, pixel.xy, at[0], facing);
    float2 shares = onceShares(at[1] - at[0], at[2] - at[0], met - at[0]);
    if (shares.x < 0.0)
    {
        second = 2;
        third = 3;
        facing = cross(at[2] - at[0], at[3] - at[0]);
        met = onceMeets(frame, pixel.xy, at[0], facing);
        shares = onceShares(at[2] - at[0], at[3] - at[0], met - at[0]);
    }
    float3 toRight = onceMeets(frame, pixel.xy + float2(1.0, 0.0), at[0], facing);
    float3 toBelow = onceMeets(frame, pixel.xy + float2(0.0, 1.0), at[0], facing);
    onceDx = toRight - met;
    onceDy = toBelow - met;
    float3 weights = float3(saturate(1.0 - shares.x - shares.y), saturate(shares));
    BlockPoint first = corners[0];
    BlockPoint b = corners[second];
    BlockPoint c = corners[third];
    VertexOut o;
    o.position = pixel;
    o.worldPosition = met + frame->cameraPosition;
    o.cuts[0] = 0.0;
    o.cuts[1] = 0.0;
    o.normal = first.normal * weights.x + b.normal * weights.y + c.normal * weights.z;
    o.tangent = float4(normalizeOr(float3(o.normal.y, -o.normal.x, 0.0), float3(1.0, 0.0, 0.0)), 1.0);
    if (first.loose != 0)
    {
        o.uv = first.across * weights.x + b.across * weights.y + c.across * weights.z;
        float2 right = onceShares(at[second] - at[0], at[third] - at[0], toRight - at[0]) - shares;
        float2 below = onceShares(at[second] - at[0], at[third] - at[0], toBelow - at[0]) - shares;
        onceUvDx = (b.across - first.across) * right.x + (c.across - first.across) * right.y;
        onceUvDy = (b.across - first.across) * below.x + (c.across - first.across) * below.y;
    }
    else
    {
        o.uv = float2(dot(weights, float3(first.shade, b.shade, c.shade)), float(first.joins | (first.part << 20)));
    }
    o.material = world.material;
    o.lod = blockLooseWord(first);
    o.instance = world.anchor;
    o.fade = 0;
    o.cluster = number | (first.slot << 8) | (first.edges << 24);
    o.moved = (swayed[0] + first.posedBy) * weights.x + (swayed[second] + b.posedBy) * weights.y
        + (swayed[third] + c.posedBy) * weights.z;
    float3 before = o.worldPosition;
    if (first.sways || b.sways || c.sways || first.part != 0)
    {
        float then = frame->time - frame->deltaTime;
        before = (first.world + first.back + blockSway(frame, world, first, then)) * weights.x
            + (b.world + b.back + blockSway(frame, world, b, then)) * weights.y
            + (c.world + c.back + blockSway(frame, world, c, then)) * weights.z;
    }
    o.currentClip = transform(frame->unjitteredViewProj, float4(o.worldPosition, 1.0));
    o.previousClip = transform(frame->prevViewProj, float4(before, 1.0));
    o.hidden = 0.0;
    o.lightmapUv = (world.flags & BLOCKS_LIT) != 0 ? first.lit * weights.x + b.lit * weights.y + c.lit * weights.z : 0.0;
    o.tint = 0;
    o.varying = 0.0;
    return o;
}
#endif

// The face at a pixel, as the program lights it: one that rests, or one that moves. Nothing is drawn where the depth pass
// drew none, or something else is in front of it since, which lights itself. `push.textures`: the faces the depth pass
// wrote, and the depth as everything drawn into it left it. False where there is none to light: a pixel thrown away runs
// on for its neighbours' sake, and must not go on to read a chunk or a quad by numbers no face gave it.
bool onceShown(OnceOut input, out VertexOut shown)
{
    shown = (VertexOut)0;
    int3 at = int3(int2(input.position.xy), 0);
    uint2 face = asuint(textures[NonUniformResourceIndex(push.textures.x)].Load(at).xy);
    float depth = textures[NonUniformResourceIndex(push.textures.y)].Load(at).x;
    float beside = float(face.x & 0xFFFFFF);
    onceWhole = abs(ddx(beside)) + abs(ddy(beside)) == 0.0 ? 1.0 : 0.0;
    uint number = (face.y >> 22) & 0xFF;
    int apart = int(face.y & BLOCK_FACE_DEPTH) - int(blockFaceWord(number, depth) & BLOCK_FACE_DEPTH);
    if ((face.x & BLOCK_FACE_KNOWN) == 0 || abs(apart) > 1)
    {
        return false;
    }
    BlockWorld world = buffers()->blockWorlds[number];
    uint index = face.x & (BLOCK_FACE_KNOWN - 1);
    uint2 quad = world.quads[index];
#ifdef BLOCKS_AT_REST
    static const bool resting = true;
#else
    static const bool resting = false;
#endif
    if (onceRests(world, quad) != resting)
    {
        return false;
    }
    int4 chunk = world.origins[quad.y >> 16];
    shown = onceFace(push.frame, world, number, index, quad, chunk, float4(input.position.xy, depth, 1.0));
    return true;
}

// Each pixel's normal and roughness, as the depth passes write them of all else (depthSurface).
[shader("fragment")]
float4 blockOnceSurface(OnceOut input) : SV_Target0
{
    VertexOut shown;
    if (!onceShown(input, shown))
    {
        discard;
        return float4(0.0);
    }
    return depthSurface(shown, true).surface;
}

[shader("fragment")]
FragmentOut blockOnceFragment(OnceOut input)
{
    VertexOut shown;
    if (!onceShown(input, shown))
    {
        discard;
        return (FragmentOut)0;
    }
    return shadeSurface(shown, true);
}
