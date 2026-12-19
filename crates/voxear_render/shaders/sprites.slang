// 2D quads (src/sprites.rs): sprites, the nine parts of a sliced one, a tilemap's tiles and its blended terrain
// tiles, all drawn in one go in the order the CPU sorted them, over what is opaque and tested against its depth.
//
// A blended tile is a cell of the dual grid, half a cell off the tilemap's own: its four corners are four cells of the
// map, each a terrain. Each art pixel picks one terrain, never a mix of colours: the share of the tile each terrain's
// corners claim at that pixel, roughened by noise in whole art pixels, decides, the highest priority that claims
// more than half winning.
//
// With 2D lights in the level, a lit quad is the light falling on it from each, through its normal map, and darkened
// where a shadow caster's edge stands between it and the light; with none, every quad shows as its colours are.

#include "common.slang"

static const uint SPRITE_LIT = 1u;
static const uint SPRITE_NEAREST = 2u;
static const uint SPRITE_BLENDED = 4u;
static const uint SPRITE_FLIP_X = 8u;
static const uint SPRITE_FLIP_Y = 16u;

static const uint LIGHT2D_GLOBAL = 0u;
static const uint LIGHT2D_POINT = 1u;
static const uint LIGHT2D_SPOT = 2u;
static const uint LIGHT2D_FREEFORM = 3u;

static const uint NO_TERRAIN = 255u;

struct SpriteOut
{
    float4 position : SV_Position;
    float2 local : LOCAL;
    float2 world : WORLD;
    nointerpolation uint sprite : SPRITE;
};

[shader("vertex")]
SpriteOut spriteVertex(uint vertexId : SV_VertexID, uint instance : SV_InstanceID)
{
    // Two triangles: the corners as (x, y) from -1 to 1.
    static const float2 CORNERS[6] = { float2(-1, -1), float2(1, -1), float2(-1, 1), float2(-1, 1), float2(1, -1), float2(1, 1) };
    GpuSprite sprite = buffers()->sprites[instance];
    float2 corner = CORNERS[vertexId];
    float3 world = sprite.center + float3(sprite.axisX * corner.x + sprite.axisY * corner.y, 0.0);
    SpriteOut output;
    output.position = transform(push.frame->viewProj, float4(world, 1.0));
    output.local = corner * 0.5 + 0.5;
    output.world = world.xy;
    output.sprite = instance;
    return output;
}

// Two numbers from 0 to 1 for a whole-numbered cell, hashed in whole numbers so every tile agrees on them.
float spriteHash(int2 cell, uint salt)
{
    uint mixed = uint(cell.x) * 1597334677u ^ uint(cell.y) * 3812015801u ^ salt * 2654435761u;
    mixed = (mixed ^ (mixed >> 15u)) * 2246822519u;
    mixed = (mixed ^ (mixed >> 13u)) * 3266489917u;
    mixed ^= mixed >> 16u;
    return float(mixed >> 8u) * (1.0 / 16777216.0);
}

// Noise from -0.5 to 0.5 at whole art pixel `pixel`, changing over cells `scale` art pixels across, with a little of
// each pixel's own: smooth at large, ragged at small.
float spriteNoise(int2 pixel, float scale, uint salt)
{
    float2 p = (float2(pixel) + 0.5) / max(scale, 1.0);
    float2 cell = floor(p);
    float2 f = p - cell;
    f = f * f * (3.0 - 2.0 * f);
    int2 c = int2(cell);
    float a = spriteHash(c, salt);
    float b = spriteHash(c + int2(1, 0), salt);
    float d = spriteHash(c + int2(0, 1), salt);
    float e = spriteHash(c + int2(1, 1), salt);
    float smooth = lerp(lerp(a, b, f.x), lerp(d, e, f.x), f.y);
    return smooth * 0.8 + spriteHash(pixel, salt + 101u) * 0.2 - 0.5;
}

// Which terrain a blended tile shows at art pixel `px` of `art` across: each terrain from the lowest priority up
// claims the pixel when the corners of its priority or higher, weighed by how near they are, and its noise come to
// more than half. NO_TERRAIN where none does. The lowest is weighed against the whole tile, so the map's ground ends
// halfway to an empty cell; those above it against the corners with ground, so an edge between two terrains runs
// as straight beside an empty cell as anywhere.
uint blendedTerrain(GpuSprite sprite, int2 px, float art, int2 global)
{
    float2 f = (float2(px) + 0.5) / art;
    // Top left, top right, bottom left, bottom right.
    uint ids[4] = { sprite.corners & 0xffu, (sprite.corners >> 8u) & 0xffu, (sprite.corners >> 16u) & 0xffu, sprite.corners >> 24u };
    float weights[4] = { (1.0 - f.x) * f.y, f.x * f.y, (1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y) };
    float ground = 0.0;
    for (uint i = 0u; i < 4u; i++)
    {
        ground += ids[i] != NO_TERRAIN ? weights[i] : 0.0;
    }
    uint chosen = NO_TERRAIN;
    uint last = NO_TERRAIN;
    for (uint step = 0u; step < 4u; step++)
    {
        // The next terrain up among the corners.
        uint next = NO_TERRAIN;
        for (uint i = 0u; i < 4u; i++)
        {
            bool above = last == NO_TERRAIN || ids[i] > last;
            if (ids[i] != NO_TERRAIN && above && (next == NO_TERRAIN || ids[i] < next))
            {
                next = ids[i];
            }
        }
        if (next == NO_TERRAIN)
        {
            break;
        }
        last = next;
        float claim = 0.0;
        for (uint i = 0u; i < 4u; i++)
        {
            claim += ids[i] != NO_TERRAIN && ids[i] >= next ? weights[i] : 0.0;
        }
        if (chosen != NO_TERRAIN)
        {
            claim /= max(ground, 1e-6);
        }
        GpuTerrain2D terrain = buffers()->terrains2d[next];
        float noise = claim >= 0.999 ? 0.0 : spriteNoise(global, terrain.scale, next) * terrain.noise;
        if (claim + noise > 0.5)
        {
            chosen = next;
        }
    }
    return chosen;
}

// Whether the segment from `p` to `q` crosses the one from `a` to `b`.
bool crosses(float2 p, float2 q, float2 a, float2 b)
{
    float2 r = q - p;
    float2 s = b - a;
    float denominator = r.x * s.y - r.y * s.x;
    if (abs(denominator) < 1e-8)
    {
        return false;
    }
    float2 ap = a - p;
    float t = (ap.x * s.y - ap.y * s.x) / denominator;
    float u = (ap.x * r.y - ap.y * r.x) / denominator;
    return t > 1e-4 && t < 0.9999 && u >= 0.0 && u <= 1.0;
}

// How far `p` is from the segment from `a` to `b`.
float segmentDistance(float2 p, float2 a, float2 b)
{
    float2 ab = b - a;
    float t = saturate(dot(p - a, ab) / max(dot(ab, ab), 1e-8));
    return length(p - (a + ab * t));
}

// How much of a light reaches `p`, before its colour: its shape and falloff, and the shadows of every caster but
// `own`'s.
float lightReach(GpuLight2D light, float2 p, uint own)
{
    float reach = 1.0;
    if (light.kind == LIGHT2D_FREEFORM)
    {
        bool inside = false;
        float nearest = 1e30;
        for (uint i = 0u; i < light.edgeCount; i++)
        {
            GpuEdge2D edge = buffers()->edges2d[light.firstEdge + i];
            if ((edge.a.y > p.y) != (edge.b.y > p.y) && p.x < edge.a.x + (p.y - edge.a.y) / (edge.b.y - edge.a.y) * (edge.b.x - edge.a.x))
            {
                inside = !inside;
            }
            nearest = min(nearest, segmentDistance(p, edge.a, edge.b));
        }
        return inside ? (light.falloff > 0.0 ? saturate(nearest / light.falloff) : 1.0) : 0.0;
    }
    float2 toward = p - light.position;
    float distance = length(toward);
    reach = 1.0 - smoothstep(light.inner, max(light.outer, light.inner + 1e-4), distance);
    if (light.kind == LIGHT2D_SPOT && distance > 1e-5)
    {
        float along = dot(toward / distance, light.direction);
        reach *= smoothstep(light.cosOuter, max(light.cosInner, light.cosOuter + 1e-4), along);
    }
    if (reach <= 0.0 || light.shadow <= 0.0)
    {
        return reach;
    }
    uint first = push.textures.z;
    uint count = push.textures.y;
    for (uint i = first; i < count; i++)
    {
        GpuEdge2D edge = buffers()->edges2d[i];
        if (edge.caster != own && crosses(p, light.position, edge.a, edge.b))
        {
            return reach * (1.0 - light.shadow);
        }
    }
    return reach;
}

// The light falling on a lit quad's pixel at `p`, facing `normal` (towards the viewer is -Z) when it has a normal
// map; without one, a flat quad takes each light whole.
float3 lightAt(float2 p, float3 normal, bool mapped, uint own)
{
    float3 light = float3(0.0);
    for (uint i = 0u; i < push.textures.x; i++)
    {
        GpuLight2D l = buffers()->lights2d[i];
        float3 colour = l.color * l.intensity;
        if (l.kind == LIGHT2D_GLOBAL)
        {
            light += colour;
            continue;
        }
        float reach = lightReach(l, p, own);
        if (reach <= 0.0)
        {
            continue;
        }
        float facing = 1.0;
        if (mapped && l.kind != LIGHT2D_FREEFORM)
        {
            float3 toward = normalize(float3(l.position - p, -max(l.height, 0.0)));
            facing = saturate(dot(normal, toward));
        }
        light += colour * reach * facing;
    }
    return light;
}

float4 spriteSample(uint texture, float2 uv, bool nearest)
{
    if (texture == NO_TEXTURE)
    {
        return float4(1.0);
    }
    Texture2D picture = textures[NonUniformResourceIndex(texture)];
    if (nearest)
    {
        return picture.SampleLevel(samplers[SAMPLER_NEAREST_CLAMP], uv, 0.0);
    }
    return picture.Sample(samplers[SAMPLER_LINEAR_CLAMP], uv);
}

[shader("fragment")]
float4 spriteFragment(SpriteOut input) : SV_Target0
{
    GpuSprite sprite = buffers()->sprites[input.sprite];
    bool nearest = (sprite.flags & SPRITE_NEAREST) != 0u;
    float4 albedo;
    float2 uv = sprite.uv.xy + input.local * sprite.uv.zw;
    if ((sprite.flags & SPRITE_BLENDED) != 0u)
    {
        float art = max(sprite.extra.z, 1.0);
        int2 px = int2(min(floor(input.local * art), art - 1.0));
        int2 global = int2(sprite.extra.xy) * int(art) + px;
        uint chosen = blendedTerrain(sprite, px, art, global);
        if (chosen == NO_TERRAIN)
        {
            discard;
        }
        GpuTerrain2D terrain = buffers()->terrains2d[chosen];
        // The terrain's plain tile repeats over the map, one tile a cell, read at the art pixel's middle.
        float2 pixels = max(terrain.pixels, float2(1.0));
        int2 whole = int2(pixels);
        float2 within = (float2((global % whole + whole) % whole) + 0.5) / pixels;
        uv = terrain.uv.xy + within * terrain.uv.zw;
        albedo = spriteSample(terrain.texture, uv, true);
    }
    else
    {
        albedo = spriteSample(sprite.texture, uv, nearest);
    }
    albedo *= sprite.color;
    if (albedo.a <= 0.002)
    {
        discard;
    }
    float3 colour = albedo.rgb;
    bool lighting = (push.textures.w & 1u) != 0u && (sprite.flags & SPRITE_LIT) != 0u;
    if (lighting)
    {
        float3 normal = float3(0.0, 0.0, -1.0);
        if (sprite.normal != NO_TEXTURE)
        {
            float3 n = spriteSample(sprite.normal, uv, nearest).xyz * 2.0 - 1.0;
            n.x *= (sprite.flags & SPRITE_FLIP_X) != 0u ? -1.0 : 1.0;
            n.y *= (sprite.flags & SPRITE_FLIP_Y) != 0u ? -1.0 : 1.0;
            normal = normalize(float3(n.x, n.y, -abs(n.z)));
        }
        colour *= lightAt(input.world, normal, sprite.normal != NO_TEXTURE, sprite.caster);
    }
    // As bright on screen as its colours say, whatever the camera's exposure; premultiplied.
    colour /= max(push.frame->exposure, 1e-6);
    return float4(colour * albedo.a, albedo.a);
}
