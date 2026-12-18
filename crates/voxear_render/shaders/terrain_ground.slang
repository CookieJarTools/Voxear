// A terrain's ground as shaders read it (src/terrain.rs): its heights,
// its holes, its surfaces' shares and pictures, and how thickly its grass
// grows, each sample in its tile's slot of the terrain's buffer. Included
// by terrain.slang, which draws the ground, grass.slang, which grows grass
// on it, and shading.slang, which blends models into it.

#pragma once

#include "common.slang"

// The slot of tile `tile` of the terrain's tiles: in its own place, but for a terrain without end, whose tiles each
// keep the slot they came into as its window moves.
uint terrainTileSlot(Terrain terrain, int2 tile)
{
    uint2 slot = (uint2(tile) + uint2(terrain.ringX, terrain.ringZ)) % terrain.tiles;
    return slot.y * terrain.tiles.x + slot.x;
}

// Which tile slot holds sample `sample` of the whole terrain, clamped to its edges, and where in it.
uint terrainSlot(Terrain terrain, int2 sample, out uint inside)
{
    int2 quads = int2(terrain.tiles * TERRAIN_TILE_QUADS);
    sample = clamp(sample, int2(0), quads);
    int2 tile = min(sample / int(TERRAIN_TILE_QUADS), int2(terrain.tiles) - 1);
    int2 at = sample - tile * int(TERRAIN_TILE_QUADS);
    inside = uint(at.y) * TERRAIN_TILE_SAMPLES + uint(at.x);
    return terrainTileSlot(terrain, tile);
}

bool terrainHoleAt(Terrain terrain, int2 sample)
{
    uint inside;
    uint slot = terrainSlot(terrain, sample, inside);
    uint word = terrain.holes[slot * TERRAIN_HOLE_WORDS + inside / 32];
    return ((word >> (inside % 32)) & 1) != 0;
}

// Whether the ground at `local`, metres from the terrain's corner, has a hole: the triangle there has a corner on a
// hole's sample.
bool terrainHoled(Terrain terrain, float2 local)
{
    if ((terrain.flags & TERRAIN_HOLES) == 0)
    {
        return false;
    }
    float2 quads = float2(terrain.tiles * TERRAIN_TILE_QUADS);
    float2 f = clamp(local / terrain.spacing, float2(0.0), quads);
    int2 i = min(int2(floor(f)), int2(quads) - 1);
    float2 t = f - float2(i);
    int2 third = t.y > t.x ? i + int2(0, 1) : i + int2(1, 0);
    return terrainHoleAt(terrain, i) || terrainHoleAt(terrain, i + int2(1, 1)) || terrainHoleAt(terrain, third);
}

// Whether the ground at `local`, metres from the terrain's corner, is cut away: where it has a hole, or for a far ring
// (src/terrain.rs, GpuTerrain::inner) where its terrain's own ground is made.
bool terrainCut(Terrain terrain, float2 local)
{
    if (terrain.inner != 0)
    {
        Terrain near = buffers()->terrains[terrain.inner - 1];
        float2 inside = local + terrain.corner.xz - near.corner.xz;
        float2 size = float2(near.tiles * TERRAIN_TILE_QUADS) * near.spacing;
        if (all(inside >= 0.0) && all(inside <= size) && !terrainHoled(near, inside))
        {
            return true;
        }
    }
    return terrainHoled(terrain, local);
}

// The height of sample `sample` of the whole terrain, clamped to its edges.
float terrainSample(Terrain terrain, int2 sample)
{
    int2 quads = int2(terrain.tiles * TERRAIN_TILE_QUADS);
    sample = clamp(sample, int2(0), quads);
    int2 tile = min(sample / int(TERRAIN_TILE_QUADS), int2(terrain.tiles) - 1);
    int2 inside = sample - tile * int(TERRAIN_TILE_QUADS);
    uint slot = terrainTileSlot(terrain, tile);
    return terrain.heights[slot * TERRAIN_TILE_LEN + uint(inside.y) * TERRAIN_TILE_SAMPLES + uint(inside.x)];
}

// The ground's height at `local`, metres from the terrain's corner, on the triangles between samples.
float terrainHeight(Terrain terrain, float2 local)
{
    float2 quads = float2(terrain.tiles * TERRAIN_TILE_QUADS);
    float2 f = clamp(local / terrain.spacing, float2(0.0), quads);
    int2 i = min(int2(floor(f)), int2(quads) - 1);
    float2 t = f - float2(i);
    float h00 = terrainSample(terrain, i);
    float h10 = terrainSample(terrain, i + int2(1, 0));
    float h01 = terrainSample(terrain, i + int2(0, 1));
    float h11 = terrainSample(terrain, i + int2(1, 1));
    return t.y > t.x ? h00 + t.y * (h01 - h00) + t.x * (h11 - h01) : h00 + t.x * (h10 - h00) + t.y * (h11 - h10);
}

// A whole-number cell's hash, 0 to 1.
float grassCellHash(int2 cell)
{
    uint h = uint(cell.x) * 0x8da6b343u ^ uint(cell.y) * 0xd8163841u;
    h = (h ^ (h >> 15)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12)) * 0x297a2d39u;
    return float(h ^ (h >> 15)) / 4294967295.0;
}

// Smooth value noise, 0 to 1, over cells a unit across, hashed from whole-number cells so no seam runs along their
// edges.
float grassNoise(float2 at)
{
    int2 cell = int2(floor(at));
    float2 f = at - floor(at);
    f = f * f * (3.0 - 2.0 * f);
    float low = lerp(grassCellHash(cell), grassCellHash(cell + int2(1, 0)), f.x);
    float high = lerp(grassCellHash(cell + int2(0, 1)), grassCellHash(cell + int2(1, 1)), f.x);
    return lerp(low, high, f.y);
}

// How dry grass standing at `foot` is, 0 to 1, between its healthy and dry colours: by noise over the level in patches
// `spread` metres across, read from the level's middle so its patches stay put as the world's middle moves. A finer
// octave turned against the first breaks up the cells' square grid.
float grassDryness(Frame* frame, float3 foot, float spread)
{
    float2 at = levelPosition(frame, foot, 4096.0).xz / spread;
    float2 turned = float2(at.x * 0.8 - at.y * 0.6, at.x * 0.6 + at.y * 0.8) * 2.3 + 17.0;
    return smoothstep(0.25, 0.75, grassNoise(at) * 0.65 + grassNoise(turned) * 0.35);
}

// How thickly grass kind `kind` grows at sample `sample`, 0 to 1.
float terrainGrassAt(Terrain terrain, int2 sample, uint kind)
{
    uint inside;
    uint slot = terrainSlot(terrain, sample, inside);
    uint word = terrain.grass[(slot * TERRAIN_TILE_LEN + inside) * terrain.grassWords + kind / 4];
    return float((word >> (8 * (kind % 4))) & 0xFF) / 255.0;
}

// How thickly grass kind `kind` grows at `local`, metres from the terrain's corner, between the samples round it.
float terrainGrass(Terrain terrain, float2 local, uint kind)
{
    float2 quads = float2(terrain.tiles * TERRAIN_TILE_QUADS);
    float2 f = clamp(local / terrain.spacing, float2(0.0), quads);
    int2 i = min(int2(floor(f)), int2(quads) - 1);
    float2 t = f - float2(i);
    float top = lerp(terrainGrassAt(terrain, i, kind), terrainGrassAt(terrain, i + int2(1, 0), kind), t.x);
    float bottom = lerp(terrainGrassAt(terrain, i + int2(0, 1), kind), terrainGrassAt(terrain, i + int2(1, 1), kind), t.x);
    return lerp(top, bottom, t.y);
}

// How far `world` is inside the map of texels `texel` wide with its corner at `origin`, in metres.
float trackEdge(int2 origin, float texel, float2 world)
{
    float2 low = float2(origin) * texel;
    float2 high = low + float(TRACK_TEXELS) * texel;
    float2 inside = min(world - low, high - world);
    return min(inside.x, inside.y) - texel;
}

// The tracks at `world` in one map, from texel `first` of the buffer: how deep, when last pressed, and 1 where the
// map holds all four texels round it, 0 where it holds none.
float3 trackIn(int2 origin, float texel, uint first, float2 world)
{
    float2 at = world / texel - 0.5;
    int2 low = int2(floor(at));
    float2 within = at - float2(low);
    float2* texels = buffers()->tracks;
    int n = int(TRACK_TEXELS);
    float depth = 0.0;
    float pressed = -1e9;
    float held = 0.0;
    for (uint corner = 0; corner < 4; corner++)
    {
        int2 cell = low + int2(corner & 1, corner >> 1);
        int2 inMap = cell - origin;
        if (any(inMap < 0) || any(inMap >= n))
        {
            continue;
        }
        int2 slot = (cell % n + n) % n;
        float2 weights = lerp(1.0 - within, within, float2(corner & 1, corner >> 1));
        float2 texelHeld = texels[first + slot.x + slot.y * TRACK_TEXELS];
        depth += texelHeld.x * weights.x * weights.y;
        pressed = max(pressed, texelHeld.y);
        held += 0.25;
    }
    return float3(depth, pressed, held == 1.0 ? 1.0 : 0.0);
}

// The tracks at `world` (x and z in the world) from the maps round the camera, blended between the four nearest
// texels: how deep the ground was pressed there, and when, the latest of the four. The near map where it holds the
// spot, the far one past it; nothing off both.
float2 trackAt(Frame* frame, float2 world)
{
    Tracks tracks = frame->tracks;
    // The near map where it has the spot, eased into the far one over its last few metres.
    float nearShare = smoothstep(0.0, 4.0, trackEdge(tracks.origin, tracks.texel, world));
    float3 nearMap = nearShare > 0.0 ? trackIn(tracks.origin, tracks.texel, 0, world) : float3(0.0, -1e9, 0.0);
    nearShare *= nearMap.z;
    if (nearShare >= 1.0)
    {
        return nearMap.xy;
    }
    float3 farMap = trackIn(tracks.farOrigin, tracks.farTexel, TRACK_TEXELS * TRACK_TEXELS, world);
    return float2(lerp(farMap.x, nearMap.x, nearShare), nearShare > 0.0 ? nearMap.y : farMap.y);
}

// Sample `sample`'s four surfaces' numbers, a byte each, and their shares out of 255.
uint2 terrainSharesAt(Terrain terrain, int2 sample)
{
    uint inside;
    uint slot = terrainSlot(terrain, sample, inside);
    return terrain.weights[slot * TERRAIN_TILE_LEN + inside];
}

// The surfaces at `local` and how much of each, the four largest, blended from the four samples round it.
void terrainShares(Terrain terrain, float2 local, out uint4 ids, out float4 shares)
{
    float2 quads = float2(terrain.tiles * TERRAIN_TILE_QUADS);
    float2 f = clamp(local / terrain.spacing, float2(0.0), quads);
    int2 i = min(int2(floor(f)), int2(quads) - 1);
    float2 t = f - float2(i);
    float4 corner = float4((1.0 - t.x) * (1.0 - t.y), t.x * (1.0 - t.y), (1.0 - t.x) * t.y, t.x * t.y);
    ids = uint4(0);
    shares = float4(0.0);
    for (uint c = 0; c < 4; c++)
    {
        uint2 packed = terrainSharesAt(terrain, i + int2(c & 1, c >> 1));
        for (uint k = 0; k < 4; k++)
        {
            float share = float((packed.y >> (8 * k)) & 0xFF) / 255.0 * corner[c];
            if (share <= 0.0)
            {
                continue;
            }
            uint id = (packed.x >> (8 * k)) & 0xFF;
            // Added to its own place, or put in the least's place if it is more.
            uint least = 0;
            bool placed = false;
            for (uint j = 0; j < 4; j++)
            {
                if (shares[j] > 0.0 && ids[j] == id)
                {
                    shares[j] += share;
                    placed = true;
                    break;
                }
                least = shares[j] < shares[least] ? j : least;
            }
            if (!placed && share > shares[least])
            {
                ids[least] = id;
                shares[least] = share;
            }
        }
    }
    float total = shares.x + shares.y + shares.z + shares.w;
    shares = total > 0.0 ? shares / total : float4(1.0, 0.0, 0.0, 0.0);
}

// A surface's pictures at a point of the ground.
struct TerrainLayer
{
    float4 base;
    float3 normal;
    float metallic;
    float roughness;
};

// Where a pixel is on the ground (x and z metres from the terrain's corner, y its height), and how that changes to
// the next pixel across and down. Its pictures are sampled with those changes, worked out once where every pixel
// of the quad is shading: in the branches over each surface the hardware's own would be undefined, and took the
// blurriest mip. And how far it is from the camera, for what a surface draws differently far off (0 for none).
struct TerrainSpot
{
    float3 place;
    float3 dx;
    float3 dy;
    float distance;
};

// The plane a surface's pictures lie in: from above (0), along x (1) or along z (2).
float2 terrainSide(float3 v, uint side)
{
    return side == 0 ? float2(v.x, -v.z) : (side == 1 ? float2(v.z, -v.y) : float2(v.x, -v.y));
}

float4 terrainPicture(uint texture, TerrainSpot spot, uint side, float scale)
{
    float2 uv = terrainSide(spot.place, side) * scale;
    float2 dx = terrainSide(spot.dx, side) * scale;
    float2 dy = terrainSide(spot.dy, side) * scale;
    return textures[NonUniformResourceIndex(texture)].SampleGrad(samplers[SAMPLER_LINEAR_REPEAT], uv, dx, dy);
}

// A whole-number hash of a cell, as two numbers 0 to 1: the same on every GPU, with no seams along cell borders.
float2 terrainCellHash(int2 cell)
{
    uint h = uint(cell.x) * 0x8DA6B343u ^ uint(cell.y) * 0xD8163841u;
    h ^= h >> 15;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12;
    h *= 0x297A2D39u;
    h ^= h >> 15;
    return float2(float(h & 0xFFFFu), float(h >> 16)) / 65535.0;
}

// A picture read at `uv` with its changes across and down; one drawn with sharp pixels (a box model's, a texture
// pack's) read at the middle of the pixel `uv` falls in, so each of its pixels is a square of one colour however near.
float4 terrainRead(uint texture, float2 uv, float2 dx, float2 dy, bool pixels)
{
    if (pixels)
    {
        uint width, height;
        textures[NonUniformResourceIndex(texture)].GetDimensions(width, height);
        float2 size = float2(width, height);
        uv = (floor(uv * size) + 0.5) / size;
    }
    return textures[NonUniformResourceIndex(texture)].SampleGrad(samplers[SAMPLER_LINEAR_REPEAT], uv, dx, dy);
}

// A surface's picture at the spot from one side, `scale` times a metre to its span: laid plainly, or with
// TERRAIN_SURFACE_HEX in hexagons about a span across, each moved and turned by a hash of its cell and blended into
// the two beside it, so no repeat lines up with another. A normal map's bend (`bend`) is turned back with its hexagon.
float4 terrainLaid(uint texture, TerrainSpot spot, uint side, float scale, uint flags, bool pixels, bool bend)
{
    float2 uv = terrainSide(spot.place, side) * scale;
    float2 dx = terrainSide(spot.dx, side) * scale;
    float2 dy = terrainSide(spot.dy, side) * scale;
    if ((flags & TERRAIN_SURFACE_HEX) == 0)
    {
        return terrainRead(texture, uv, dx, dy, pixels);
    }
    // The triangle of hexagon middles round the spot, on a lattice skewed so its triangles are whole-number cells.
    float2 skewed = float2(uv.x - uv.y * 0.57735027, uv.y * 1.15470054);
    float2 base = floor(skewed);
    float2 f = skewed - base;
    int2 corners[3];
    float3 weights;
    if (f.x + f.y < 1.0)
    {
        corners[0] = int2(base);
        corners[1] = int2(base) + int2(1, 0);
        corners[2] = int2(base) + int2(0, 1);
        weights = float3(1.0 - f.x - f.y, f.x, f.y);
    }
    else
    {
        corners[0] = int2(base) + int2(1, 1);
        corners[1] = int2(base) + int2(0, 1);
        corners[2] = int2(base) + int2(1, 0);
        weights = float3(f.x + f.y - 1.0, 1.0 - f.x, 1.0 - f.y);
    }
    // Each hexagon's own pretty much alone inside it, blended only near its edges.
    weights = pow(max(weights, 0.0), 6.0);
    weights /= max(weights.x + weights.y + weights.z, 1e-6);
    float4 sum = float4(0.0);
    for (uint k = 0; k < 3; k++)
    {
        if (weights[k] < 0.002)
        {
            continue;
        }
        float2 random = terrainCellHash(corners[k]);
        float angle = random.x * 6.2831853;
        float c = cos(angle);
        float s = sin(angle);
        float2x2 turn = float2x2(c, -s, s, c);
        float4 value = terrainRead(texture, mul(turn, uv) + random * 17.0, mul(turn, dx), mul(turn, dy), pixels);
        if (bend)
        {
            value.xy = mul(transpose(turn), value.xy * 2.0 - 1.0) * 0.5 + 0.5;
        }
        sum += value * weights[k];
    }
    return sum;
}

// How much a triplanar surface is seen from each side at `normal`: from above, along x, along z.
float3 terrainSides(float3 normal)
{
    float3 sides = pow(abs(normal.yxz), 4.0);
    return sides / max(sides.x + sides.y + sides.z, 1e-5);
}

// How far a surface's far span has taken over from its own at the spot: from its far span's size off, over three
// times as far again.
float terrainFarShare(TerrainSurface surface, TerrainSpot spot)
{
    if (surface.farScale <= 0.0 || spot.distance <= 0.0)
    {
        return 0.0;
    }
    float from = 1.0 / surface.farScale;
    return smoothstep(from, from * 4.0, spot.distance);
}

// How far a surface is drawn as its average colour alone at the spot: over the last fifth before its basemap
// distance, then all.
float terrainBasemapShare(TerrainSurface surface, TerrainSpot spot)
{
    if (surface.basemap <= 0.0 || spot.distance <= 0.0)
    {
        return 0.0;
    }
    return smoothstep(surface.basemap * 0.8, surface.basemap, spot.distance);
}

// How high a surface's height picture stands at the spot, 0 to 1; a half where it is drawn as its average colour.
float terrainLayerHeight(TerrainSurface surface, TerrainSpot spot, float3 normal)
{
    if (terrainBasemapShare(surface, spot) >= 1.0)
    {
        return 0.5;
    }
    Material material = buffers()->materials[surface.material];
    if ((surface.flags & TERRAIN_SURFACE_TRIPLANAR) == 0)
    {
        return terrainLaid(material.heightTexture, spot, 0, surface.uvScale, surface.flags, false, false).r;
    }
    float3 sides = terrainSides(normal);
    float height = 0.0;
    for (uint side = 0; side < 3; side++)
    {
        if (sides[side] > 0.01)
        {
            height += terrainLaid(material.heightTexture, spot, side, surface.uvScale, surface.flags, false, false).r * sides[side];
        }
    }
    return height;
}

// A normal map's bend at the spot in its own plane, x and y, as two-channel BC5 keeps them.
float2 terrainBend(Material material, TerrainSpot spot, uint side, float scale, uint flags)
{
    if ((material.flags & MATERIAL_NORMAL_MAP) == 0)
    {
        return float2(0.0);
    }
    return (terrainLaid(material.normalTexture, spot, side, scale, flags, false, true).xy * 2.0 - 1.0) * material.normalScale;
}

// A surface's colour picture at the spot. One drawn with sharp pixels is read a pixel at a time (terrainRead); many
// of them in one of the screen's are still averaged, as the spot itself slopes, so far ground does not shimmer.
float4 terrainColour(Material material, TerrainSpot spot, uint side, float scale, uint flags)
{
    bool pixels = (material.flags & MATERIAL_PIXELS) != 0;
    return terrainLaid(material.baseColorTexture, spot, side, scale, flags, pixels, false);
}

// One side of a surface's pictures, `weight` of it, added to `layer`.
void terrainAddSide(inout TerrainLayer layer, Material material, TerrainSpot spot, uint side, float scale, uint flags, float weight)
{
    float4 metalRough = terrainLaid(material.metallicRoughnessTexture, spot, side, scale, flags, false, false);
    layer.base += material.baseColor * terrainColour(material, spot, side, scale, flags) * weight;
    layer.metallic += material.metallic * metalRough.b * weight;
    layer.roughness += material.roughness * metalRough.g * weight;
}

// A surface's pictures at the spot spanning one over `scale` metres, on ground facing `normal` with `tangent`
// along +x.
TerrainLayer terrainLayerScaled(TerrainSurface surface, TerrainSpot spot, float3 normal, float4 tangent, float scale)
{
    Material material = buffers()->materials[surface.material];
    uint flags = surface.flags;
    TerrainLayer layer;
    layer.base = float4(0.0);
    layer.metallic = 0.0;
    layer.roughness = 0.0;
    // Seen from above, bent along the ground's own tangent.
    float3 t = normalizeOr(tangent.xyz - normal * dot(normal, tangent.xyz), float3(1.0, 0.0, 0.0));
    float3 b = cross(normal, t) * tangent.w;
    if ((flags & TERRAIN_SURFACE_TRIPLANAR) == 0)
    {
        terrainAddSide(layer, material, spot, 0, scale, flags, 1.0);
        float2 bend = terrainBend(material, spot, 0, scale, flags);
        layer.normal = normalizeOr(t * bend.x + b * bend.y + normal * sqrt(saturate(1.0 - dot(bend, bend))), normal);
        return layer;
    }
    // From each side as much as the ground faces it, each side's bend laid on the ground's normal there.
    float3 sides = terrainSides(normal);
    terrainAddSide(layer, material, spot, 0, scale, flags, sides.x);
    float2 above = terrainBend(material, spot, 0, scale, flags);
    float3 bent = (t * above.x + b * above.y + normal) * sides.x;
    if (sides.y > 0.01)
    {
        terrainAddSide(layer, material, spot, 1, scale, flags, sides.y);
        float2 bend = terrainBend(material, spot, 1, scale, flags);
        bent += float3(normal.x, bend.y + normal.y, bend.x + normal.z) * sides.y;
    }
    if (sides.z > 0.01)
    {
        terrainAddSide(layer, material, spot, 2, scale, flags, sides.z);
        float2 bend = terrainBend(material, spot, 2, scale, flags);
        bent += float3(bend.x + normal.x, bend.y + normal.y, normal.z) * sides.z;
    }
    layer.normal = normalizeOr(bent, normal);
    return layer;
}

// A value noise 0 to 1 over cells a metre across, hashed by whole numbers.
float terrainCellNoise(float2 at)
{
    float2 cell = floor(at);
    float2 f = at - cell;
    f = f * f * (3.0 - 2.0 * f);
    int2 c = int2(cell);
    float a = terrainCellHash(c).x;
    float b = terrainCellHash(c + int2(1, 0)).x;
    float d = terrainCellHash(c + int2(0, 1)).x;
    float e = terrainCellHash(c + int2(1, 1)).x;
    return lerp(lerp(a, b, f.x), lerp(d, e, f.x), f.y);
}

// A surface's colour wandered over the ground as its variation asks: lighter and darker in patches some 20 m across,
// warmer and cooler in larger ones, the same wherever it is drawn from.
float3 terrainVaried(TerrainSurface surface, TerrainSpot spot, float3 colour)
{
    if (surface.variation <= 0.0)
    {
        return colour;
    }
    float2 at = spot.place.xz;
    float light = terrainCellNoise(at / 23.0) * 0.65 + terrainCellNoise(at / 7.0 + 41.0) * 0.35;
    float warm = terrainCellNoise(at / 61.0 + 17.0);
    float amount = saturate(surface.variation);
    float brightness = 1.0 + (light - 0.5) * 0.7 * amount;
    float shift = (warm - 0.5) * 0.16 * amount;
    return colour * brightness * float3(1.0 + shift, 1.0, 1.0 - shift);
}

// A surface's pictures at the spot, on ground facing `normal` with `tangent` along +x: its own span, its far span
// blended in with distance, and past its basemap distance its pictures' average colour alone, as a basemap would
// show it, in one sample in the place of a dozen.
TerrainLayer terrainLayerAt(TerrainSurface surface, TerrainSpot spot, float3 normal, float4 tangent)
{
    float flat = terrainBasemapShare(surface, spot);
    TerrainLayer layer;
    if (flat < 1.0)
    {
        layer = terrainLayerScaled(surface, spot, normal, tangent, surface.uvScale);
        float far = terrainFarShare(surface, spot);
        if (far > 0.01)
        {
            TerrainLayer wide = terrainLayerScaled(surface, spot, normal, tangent, surface.farScale);
            layer.base = lerp(layer.base, wide.base, far);
            layer.metallic = lerp(layer.metallic, wide.metallic, far);
            layer.roughness = lerp(layer.roughness, wide.roughness, far);
            layer.normal = normalizeOr(lerp(layer.normal, wide.normal, far), normal);
        }
    }
    if (flat > 0.0)
    {
        // The pictures' smallest mip: their average.
        Material material = buffers()->materials[surface.material];
        float2 uv = spot.place.xz * surface.uvScale;
        uint colourPicture = material.baseColorTexture;
        uint metalPicture = material.metallicRoughnessTexture;
        float4 colour = textures[NonUniformResourceIndex(colourPicture)].SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], uv, 16.0);
        float4 metalRough = textures[NonUniformResourceIndex(metalPicture)].SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], uv, 16.0);
        TerrainLayer average;
        average.base = material.baseColor * colour;
        average.metallic = material.metallic * metalRough.b;
        average.roughness = material.roughness * metalRough.g;
        average.normal = normal;
        if (flat >= 1.0)
        {
            layer = average;
        }
        else
        {
            layer.base = lerp(layer.base, average.base, flat);
            layer.metallic = lerp(layer.metallic, average.metallic, flat);
            layer.roughness = lerp(layer.roughness, average.roughness, flat);
            layer.normal = normalizeOr(lerp(layer.normal, normal, flat), normal);
        }
    }
    layer.base.rgb = terrainVaried(surface, spot, layer.base.rgb);
    return layer;
}

// Whether `local`, metres from the terrain's corner, is in a dug column (src/dug.rs): where its heights are holes for
// its voxels to stand in, and grass still grows as the heights have it.
bool terrainDugColumn(Terrain terrain, float2 local)
{
    if (terrain.dugColumnsX == 0)
    {
        return false;
    }
    int2 column = int2(floor(local / (terrain.spacing * float(TERRAIN_DUG_COLUMN))));
    if (any(column < 0) || column.x >= int(terrain.dugColumnsX))
    {
        return false;
    }
    uint index = uint(column.y) * terrain.dugColumnsX + uint(column.x);
    return ((terrain.dugColumns[index / 32] >> (index % 32)) & 1) != 0;
}
