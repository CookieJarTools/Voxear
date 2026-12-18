// A world generator's graph run on the GPU, a place at a time: the steps its height, climate and rock compile to
// (voxear_terrain's generate/gpu.rs), read from a buffer of words and run in turn, each writing a slot.
//
// Each kernel here works as its CPU kernel does, from the same numbers in the same order, so a place gets the
// height the CPU gives it to within a rounding or two: the noise is the terrain's gradient noise and its fractal
// kinds (noise.rs), the curves its smooth curves, the gullies, cells, landmass and climate its own.
//
// A step's words: what it does, how many slots it reads and which, the slot it writes, how many numbers it has and
// the numbers. The operations are numbered as GpuOp numbers them.

static const uint GENERATOR_SLOTS = 48;

static const uint OP_X = 0;
static const uint OP_Z = 1;
static const uint OP_COPY = 2;
static const uint OP_CONSTANT = 3;
static const uint OP_MATH = 4;
static const uint OP_NOISE = 5;
static const uint OP_CURVE = 6;
static const uint OP_WARP = 7;
static const uint OP_SHIFT = 8;
static const uint OP_GULLIES = 9;
static const uint OP_CLAMP = 10;
static const uint OP_BLEND = 11;
static const uint OP_TERRACE = 12;
static const uint OP_HEIGHT_MASK = 13;
static const uint OP_CELLS = 14;
static const uint OP_WARMTH = 15;
static const uint OP_WETNESS = 16;
static const uint OP_MILD = 17;
static const uint OP_LANDMASS = 18;
static const uint OP_FALLOFF = 19;
static const uint OP_Y = 20;
static const uint OP_SIZE = 21;
static const uint OP_CARRIED = 22;
static const uint OP_UNDER = 23;
static const uint OP_JOIN = 24;
static const uint OP_NOISE3D = 25;
static const uint OP_STEEP = 26;
static const uint OP_PUSH = 27;
static const uint OP_TUNNELS = 28;
static const uint OP_CHAMBERS = 29;
static const uint OP_SMOOTH_RING = 30;
static const uint OP_SMOOTHED = 31;
static const uint OP_PEAKS = 32;
static const uint OP_WINDING = 33;
static const uint OP_PLATEAUS = 34;
static const uint OP_EDGE = 35;
static const uint OP_EDGE_INSIDE = 36;
static const uint OP_PAINTED = 37;
static const uint OP_SPIRE_OVER = 38;
static const uint OP_TOWERED = 39;
static const uint OP_ARCH_OVER = 40;
static const uint OP_BRIDGED = 41;
static const uint OP_ISLAND_OVER = 42;
static const uint OP_RAISED = 43;
static const uint OP_FIN_OVER = 44;
static const uint OP_BLADED = 45;
static const uint OP_ROOF_OVER = 46;
static const uint OP_ROOFED = 47;
static const uint OP_CHASM = 48;
static const uint OP_CHASM_PART = 49;

// noise.rs: a lattice point's hash, the gradient noise and its fractal kinds.

uint latticeHash(int x, int z, uint seed)
{
    uint h = seed * 0x9E3779B9u ^ uint(x) * 0x85EBCA6Bu ^ uint(z) * 0xC2B2AE35u;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    return h ^ (h >> 16);
}

float fadeOf(float t)
{
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

float2 gradientOf(uint h)
{
    const float d = 0.70710677;
    switch (h & 7u)
    {
    case 0: return float2(1.0, 0.0);
    case 1: return float2(d, d);
    case 2: return float2(0.0, 1.0);
    case 3: return float2(-d, d);
    case 4: return float2(-1.0, 0.0);
    case 5: return float2(-d, -d);
    case 6: return float2(0.0, -1.0);
    default: return float2(d, -d);
    }
}

float gradientNoise(float x, float z, uint seed)
{
    float fx = floor(x);
    float fz = floor(z);
    int ix = int(fx);
    int iz = int(fz);
    float tx = x - fx;
    float tz = z - fz;
    float2 g00 = gradientOf(latticeHash(ix, iz, seed));
    float2 g10 = gradientOf(latticeHash(ix + 1, iz, seed));
    float2 g01 = gradientOf(latticeHash(ix, iz + 1, seed));
    float2 g11 = gradientOf(latticeHash(ix + 1, iz + 1, seed));
    float c00 = g00.x * tx + g00.y * tz;
    float c10 = g10.x * (tx - 1.0) + g10.y * tz;
    float c01 = g01.x * tx + g01.y * (tz - 1.0);
    float c11 = g11.x * (tx - 1.0) + g11.y * (tz - 1.0);
    float u = fadeOf(tx);
    float v = fadeOf(tz);
    float top = c00 + (c10 - c00) * u;
    float bottom = c01 + (c11 - c01) * u;
    return (top + (bottom - top) * v) * 1.4142135;
}

// Style 0 fractal, 1 ridged, 2 billow; 0 to 1.
float fractalNoise(uint style, float x, float z, uint octaves, uint seed)
{
    float sum = 0.0;
    float total = 0.0;
    float amplitude = 1.0;
    float frequency = 1.0;
    float weight = 1.0;
    uint count = clamp(octaves, 1u, 12u);
    for (uint octave = 0; octave < count; octave++)
    {
        float n = gradientNoise(x * frequency, z * frequency, seed + octave * 0x632BE5ABu);
        float value;
        if (style == 0)
        {
            value = n * 0.5 + 0.5;
        }
        else if (style == 2)
        {
            value = abs(n);
        }
        else
        {
            float ridge = 1.0 - abs(n);
            ridge = ridge * ridge * weight;
            weight = clamp(ridge * 2.0, 0.0, 1.0);
            value = ridge;
        }
        sum += value * amplitude;
        total += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return clamp(sum / total, 0.0, 1.0);
}

// noise.rs in three dimensions: a lattice point's hash, gradient noise through space and its fractal kinds.

uint latticeHash3(int x, int y, int z, uint seed)
{
    return latticeHash(int(uint(x) ^ (uint(y) * 0x2C1B3C6Du)), z, seed + uint(y));
}

float3 gradient3Of(uint h)
{
    switch (h % 12u)
    {
    case 0: return float3(1.0, 1.0, 0.0);
    case 1: return float3(-1.0, 1.0, 0.0);
    case 2: return float3(1.0, -1.0, 0.0);
    case 3: return float3(-1.0, -1.0, 0.0);
    case 4: return float3(1.0, 0.0, 1.0);
    case 5: return float3(-1.0, 0.0, 1.0);
    case 6: return float3(1.0, 0.0, -1.0);
    case 7: return float3(-1.0, 0.0, -1.0);
    case 8: return float3(0.0, 1.0, 1.0);
    case 9: return float3(0.0, -1.0, 1.0);
    case 10: return float3(0.0, 1.0, -1.0);
    default: return float3(0.0, -1.0, -1.0);
    }
}

float corner3(int3 i, float3 t, int dx, int dy, int dz, uint seed)
{
    float3 g = gradient3Of(latticeHash3(i.x + dx, i.y + dy, i.z + dz, seed));
    return g.x * (t.x - float(dx)) + g.y * (t.y - float(dy)) + g.z * (t.z - float(dz));
}

float gradientNoise3(float x, float y, float z, uint seed)
{
    float3 f = floor(float3(x, y, z));
    int3 i = int3(f);
    float3 t = float3(x, y, z) - f;
    float u = fadeOf(t.x);
    float v = fadeOf(t.y);
    float w = fadeOf(t.z);
    float c000 = corner3(i, t, 0, 0, 0, seed);
    float c100 = corner3(i, t, 1, 0, 0, seed);
    float c010 = corner3(i, t, 0, 1, 0, seed);
    float c110 = corner3(i, t, 1, 1, 0, seed);
    float c001 = corner3(i, t, 0, 0, 1, seed);
    float c101 = corner3(i, t, 1, 0, 1, seed);
    float c011 = corner3(i, t, 0, 1, 1, seed);
    float c111 = corner3(i, t, 1, 1, 1, seed);
    float a = c000 + (c100 - c000) * u;
    float b = c010 + (c110 - c010) * u;
    float near = a + (b - a) * v;
    float c = c001 + (c101 - c001) * u;
    float d = c011 + (c111 - c011) * u;
    float far = c + (d - c) * v;
    return near + (far - near) * w;
}

float fractalNoise3(uint style, float3 at, uint octaves, uint seed)
{
    float sum = 0.0;
    float total = 0.0;
    float amplitude = 1.0;
    float frequency = 1.0;
    float weight = 1.0;
    uint count = clamp(octaves, 1u, 12u);
    for (uint octave = 0; octave < count; octave++)
    {
        float3 p = at * frequency;
        float n = gradientNoise3(p.x, p.y, p.z, seed + octave * 0x632BE5ABu);
        float value;
        if (style == 0)
        {
            value = n * 0.5 + 0.5;
        }
        else if (style == 2)
        {
            value = abs(n);
        }
        else
        {
            float ridge = 1.0 - abs(n);
            ridge = ridge * ridge * weight;
            weight = clamp(ridge * 2.0, 0.0, 1.0);
            value = ridge;
        }
        sum += value * amplitude;
        total += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return clamp(sum / total, 0.0, 1.0);
}

// landmass.rs: a part's seed, noise as -1 to 1, and its ridges with soft crests.

uint seedOf(uint seed, uint part)
{
    uint h = seed * 0x9E3779B9u ^ part * 0x85EBCA6Bu;
    h ^= h >> 15;
    h *= 0x2C1B3C6Du;
    return h ^ (h >> 12);
}

float signedOf(float value)
{
    return clamp((value - 0.5) * 2.0 * 2.6, -1.0, 1.0);
}

float easeBetween(float edge0, float edge1, float x)
{
    if (edge1 <= edge0)
    {
        return x >= edge0 ? 1.0 : 0.0;
    }
    float t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

float softRidged(float x, float z, uint octaves, uint seed, float soft)
{
    float sum = 0.0;
    float total = 0.0;
    float amplitude = 1.0;
    float frequency = 1.0;
    float weight = 1.0;
    uint count = clamp(octaves, 1u, 12u);
    for (uint octave = 0; octave < count; octave++)
    {
        float n = gradientNoise(x * frequency, z * frequency, seed + octave * 0x632BE5ABu);
        float crease = abs(n) < soft ? (n * n / soft + soft) * 0.5 : abs(n);
        float ridge = max(1.0 - crease, 0.0);
        ridge = ridge * ridge * weight;
        weight = clamp(ridge * 2.0, 0.0, 1.0);
        sum += ridge * amplitude;
        total += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return clamp(sum / total, 0.0, 1.0);
}

// A curve kept in the program at `at`: how many keys, then each key's place and value.

float2 keyOf(uint* program, uint at, uint i)
{
    return float2(asfloat(program[at + 1 + i * 2]), asfloat(program[at + 2 + i * 2]));
}

float secantOf(uint* program, uint at, uint i)
{
    float2 a = keyOf(program, at, i);
    float2 b = keyOf(program, at, i + 1);
    return b.x - a.x > 1e-6 ? (b.y - a.y) / (b.x - a.x) : 0.0;
}

float tangentOf(uint* program, uint at, uint i, uint count)
{
    if (i == 0)
    {
        return secantOf(program, at, 0);
    }
    if (i == count - 1)
    {
        return secantOf(program, at, i - 1);
    }
    float before = secantOf(program, at, i - 1);
    float after = secantOf(program, at, i);
    return before * after <= 0.0 ? 0.0 : (before + after) * 0.5;
}

// The curve at `t`, as landmass::smooth works it out: cubics between keys that never overshoot them.
float curveAt(uint* program, uint at, float t, float empty)
{
    uint count = program[at];
    if (count == 0)
    {
        return empty;
    }
    if (count == 1)
    {
        return keyOf(program, at, 0).y;
    }
    float2 first = keyOf(program, at, 0);
    float2 last = keyOf(program, at, count - 1);
    if (t <= first.x)
    {
        return first.y;
    }
    if (t >= last.x)
    {
        return last.y;
    }
    uint i = count - 2;
    for (uint k = 0; k + 1 < count; k++)
    {
        if (t <= keyOf(program, at, k + 1).x)
        {
            i = k;
            break;
        }
    }
    float slope = secantOf(program, at, i);
    float m0 = tangentOf(program, at, i, count);
    float m1 = tangentOf(program, at, i + 1, count);
    if (slope == 0.0)
    {
        m0 = 0.0;
        m1 = 0.0;
    }
    else
    {
        float alpha = m0 / slope;
        float beta = m1 / slope;
        float size = alpha * alpha + beta * beta;
        if (size > 9.0)
        {
            float shrink = 3.0 / sqrt(size);
            m0 = alpha * shrink * slope;
            m1 = beta * shrink * slope;
        }
    }
    float2 a = keyOf(program, at, i);
    float2 b = keyOf(program, at, i + 1);
    float span = b.x - a.x;
    if (span <= 1e-6)
    {
        return b.y;
    }
    float s = (t - a.x) / span;
    float s2 = s * s;
    float s3 = s * s * s;
    float h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
    float h10 = s3 - 2.0 * s2 + s;
    float h01 = -2.0 * s3 + 3.0 * s2;
    float h11 = s3 - s2;
    return h00 * a.y + h10 * span * m0 + h01 * b.y + h11 * span * m1;
}

// The words a curve kept at `at` takes.
uint curveWords(uint* program, uint at)
{
    return 1 + program[at] * 2;
}

// landmass.rs: gullies down a slope, and ground cut by them.

uint gullyHash(int x, int z, uint seed)
{
    uint h = seed ^ uint(x) * 0x8DA6B343u ^ uint(z) * 0xD8163841u;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    return h ^ (h >> 16);
}

float3 gulliesAt(float x, float z, float2 along, uint seed, bool joined)
{
    const float reach = 1.5;
    float2 across = float2(-along.y, along.x);
    float reach2 = reach * reach;
    float sum = 0.0;
    float weights = 0.0;
    float2 dsum = float2(0.0, 0.0);
    float2 dweights = float2(0.0, 0.0);
    int x0 = int(floor(x - reach));
    int x1 = int(floor(x + reach));
    int z0 = int(floor(z - reach));
    int z1 = int(floor(z + reach));
    for (int cz = z0; cz <= z1; cz++)
    {
        for (int cx = x0; cx <= x1; cx++)
        {
            uint h = gullyHash(cx, cz, seed);
            float px = float(cx) + float(h & 0xFFFFu) / 65536.0;
            float pz = float(cz) + float((h >> 16) & 0xFFFFu) / 65536.0;
            float dx = x - px;
            float dz = z - pz;
            float r2 = dx * dx + dz * dz;
            if (r2 >= reach2)
            {
                continue;
            }
            float t = 1.0 - r2 / reach2;
            float w = t * t * t;
            float2 dw = float2(-6.0 * t * t * dx / reach2, -6.0 * t * t * dz / reach2);
            float phase = float(gullyHash(cx, cz, seed ^ 0x5bd1e995u) & 0xFFFFu) / 65536.0;
            float s = dx * across.x + dz * across.y + phase;
            float u = s - floor(s);
            float wave = 8.0 * u * (1.0 - u) - 1.0;
            float slope = 8.0 - 16.0 * u;
            if (joined)
            {
                float up = u < 0.5 ? u : 1.0 - u;
                if (up < 0.125)
                {
                    slope *= up * 8.0;
                }
            }
            sum += w * wave;
            weights += w;
            dsum.x += dw.x * wave + w * slope * across.x;
            dweights.x += dw.x;
            dsum.y += dw.y * wave + w * slope * across.y;
            dweights.y += dw.y;
        }
    }
    if (weights <= 1e-6)
    {
        return float3(0.0, 0.0, 0.0);
    }
    float value = sum / weights;
    float ddx = (dsum.x * weights - sum * dweights.x) / (weights * weights);
    float ddz = (dsum.y * weights - sum * dweights.y) / (weights * weights);
    return float3(value, ddx, ddz);
}

struct Gullied
{
    float strength;
    float spacing;
    uint octaves;
    float scale;
    float seaLevel;
    uint seed;
    bool joined;
};

float gullySpacing(Gullied cut)
{
    return max(cut.spacing * max(cut.scale, 0.01), 1.0);
}

// `height` at (x, z) with gullies cut down it, `around` its height a step off further and back along x, then z.
float gulliesCut(Gullied cut, float x, float z, float height, float4 around)
{
    float scale = max(cut.scale, 0.01);
    float spacing = gullySpacing(cut);
    float step = spacing * 0.15;
    float gx = (around.x - around.y) / (2.0 * step);
    float gz = (around.z - around.w) / (2.0 * step);
    float sum = 0.0;
    uint octaves = min(cut.octaves, 8u);
    for (uint octave = 0; octave < octaves; octave++)
    {
        float slope = sqrt(gx * gx + gz * gz);
        if (slope > 1e-4)
        {
            float2 along = float2(gx / slope, gz / slope);
            float3 g = gulliesAt(x / spacing, z / spacing, along, seedOf(cut.seed, 20 + octave), cut.joined);
            float depth = cut.strength * spacing * 0.25 * easeBetween(0.0, 0.6, slope);
            float share = (g.x - 1.0) * 0.5;
            sum += depth * share;
            gx += depth * 0.5 * g.y / spacing;
            gz += depth * 0.5 * g.z / spacing;
        }
        spacing *= 0.5;
    }
    float deepest = cut.strength * cut.spacing * scale * 0.25;
    float above = easeBetween(cut.seaLevel, cut.seaLevel + max(deepest, 1.0), height);
    return max(height + sum * above, min(height, cut.seaLevel));
}

// cells.rs: a scatter of points, one a square of the grid, and the distance to the nearest, its value or how far
// its cell's border is.

uint cellsAgain(uint h)
{
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    return h ^ (h >> 16);
}

uint cellsMixed(int2 cell, uint seed)
{
    uint h = seed;
    h ^= uint(cell.x) * 0x8DA6B343u;
    h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
    h ^= uint(cell.y) * 0xD8163841u;
    h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
    return cellsAgain(h);
}

struct Found
{
    float2 from[25];
    uint cell[25];
    uint count;
};

void cellsGather(inout Found found, int2 cell, float2 inside, int reach, int within, float jitter, uint seed)
{
    int side = 2 * reach + 1;
    for (int index = 0; index < side * side; index++)
    {
        int2 off = int2(index % side - reach, (index / side) % side - reach);
        int furthest = max(abs(off.x), abs(off.y));
        if (furthest <= within && within > 0)
        {
            continue;
        }
        uint number = cellsMixed(cell + off, seed);
        float2 moved = (float2(float(number & 0xFFFFu), float(number >> 16)) / 65536.0 - 0.5) * jitter + 0.5;
        found.from[found.count] = float2(off) + moved - inside;
        found.cell[found.count] = number;
        found.count++;
    }
}

float2 cellsNearest(Found found)
{
    uint nearest = 0;
    float least = 3.402823e38;
    for (uint at = 0; at < found.count; at++)
    {
        float2 f = found.from[at];
        float far = f.x * f.x + f.y * f.y;
        if (far < least)
        {
            nearest = at;
            least = far;
        }
    }
    return float2(float(nearest), least);
}

float cellsBorder(Found found, uint nearest)
{
    float2 own = found.from[nearest];
    float least = 3.402823e38;
    for (uint at = 0; at < found.count; at++)
    {
        if (at == nearest)
        {
            continue;
        }
        float2 other = found.from[at];
        float2 apart = other - own;
        float along = (own.x + other.x) * 0.5 * apart.x + (own.y + other.y) * 0.5 * apart.y;
        float length = apart.x * apart.x + apart.y * apart.y;
        if (length > 1e-12)
        {
            least = min(least, along / sqrt(length));
        }
    }
    return least;
}

float cellsRead(uint what, float size, float jitter, uint seed, float2 place)
{
    int2 cell;
    float2 inside;
    float margin = 1.0;
    float2 scaled = place / size;
    float2 below = floor(scaled);
    cell = int2(below);
    inside = scaled - below;
    for (uint axis = 0; axis < 2; axis++)
    {
        float side = inside[axis] < 0.5 ? inside[axis] : 1.0 - inside[axis];
        if (side < margin)
        {
            margin = side;
        }
    }
    Found found;
    found.count = 0;
    cellsGather(found, cell, inside, 1, 0, jitter, seed);
    float2 near = cellsNearest(found);
    float reach = 1.0 + margin;
    // Distance 0, edges 1, value 2.
    if (what != 1)
    {
        if (near.y > reach * reach)
        {
            cellsGather(found, cell, inside, 2, 1, jitter, seed);
            near = cellsNearest(found);
        }
        if (what == 0)
        {
            return min(sqrt(near.y), 1.0);
        }
        return float(cellsAgain(found.cell[uint(near.x)] ^ 0x68E31DA4u) >> 8) / 16777216.0;
    }
    float border = cellsBorder(found, uint(near.x));
    if (near.y > reach * reach || border > (reach - sqrt(near.y)) * 0.5)
    {
        cellsGather(found, cell, inside, 2, 1, jitter, seed);
        near = cellsNearest(found);
        border = cellsBorder(found, uint(near.x));
    }
    return clamp(border * 2.0, 0.0, 1.0);
}

// landmass.rs: a landmass's ground. Its numbers from `at`: seed, scale, sea level, height; the continents',
// ruggedness' and ridges' sizes and octaves; sharpness, the warp's size and strength, crags; the erosion's
// strength, spacing and octaves; bumps; then the coast, inland, relief and peaks curves.

struct Landmass
{
    uint seed;
    float scale;
    float seaLevel;
    float height;
    float2 continents;
    float2 ruggedness;
    float2 ridges;
    float sharpness;
    float warpSize;
    float warpStrength;
    float crags;
    float erosionStrength;
    float erosionSpacing;
    uint erosionOctaves;
    float bumps;
    uint coast;
    uint inland;
    uint relief;
    uint peaks;
};

Landmass landmassOf(uint* program, uint at)
{
    Landmass land;
    land.seed = program[at];
    land.scale = asfloat(program[at + 1]);
    land.seaLevel = asfloat(program[at + 2]);
    land.height = asfloat(program[at + 3]);
    land.continents = float2(asfloat(program[at + 4]), float(program[at + 5]));
    land.ruggedness = float2(asfloat(program[at + 6]), float(program[at + 7]));
    land.ridges = float2(asfloat(program[at + 8]), float(program[at + 9]));
    land.sharpness = asfloat(program[at + 10]);
    land.warpSize = asfloat(program[at + 11]);
    land.warpStrength = asfloat(program[at + 12]);
    land.crags = asfloat(program[at + 13]);
    land.erosionStrength = asfloat(program[at + 14]);
    land.erosionSpacing = asfloat(program[at + 15]);
    land.erosionOctaves = program[at + 16];
    land.bumps = asfloat(program[at + 17]);
    land.coast = at + 18;
    land.inland = land.coast + curveWords(program, land.coast);
    land.relief = land.inland + curveWords(program, land.inland);
    land.peaks = land.relief + curveWords(program, land.relief);
    return land;
}

float landFractal(Landmass land, uint style, float size, uint octaves, uint part, float2 spot)
{
    float scaled = max(size * max(land.scale, 0.01), 1.0);
    return fractalNoise(style, spot.x / scaled, spot.y / scaled, octaves, seedOf(land.seed, part));
}

// Its height before gullies and bumps, and how much relief it has.
float2 landShaped(uint* program, Landmass land, float2 spot)
{
    float scale = max(land.scale, 0.01);
    float2 bent = spot;
    if (land.warpStrength > 0.0)
    {
        float reach = land.warpStrength * scale;
        float bx = signedOf(landFractal(land, 0, land.warpSize, 3, 1, spot)) * reach;
        float bz = signedOf(landFractal(land, 0, land.warpSize, 3, 2, spot)) * reach;
        bent = float2(spot.x + bx, spot.y + bz);
    }
    float continents = signedOf(landFractal(land, 0, land.continents.x, uint(land.continents.y), 3, bent));
    float ruggedness = signedOf(landFractal(land, 0, land.ruggedness.x, uint(land.ruggedness.y), 4, bent));
    float size = max(land.ridges.x * scale, 1.0);
    float soft = (1.0 - clamp(land.sharpness, 0.0, 1.0)) * 0.35;
    float ridged = softRidged(bent.x / size, bent.y / size, uint(land.ridges.y), seedOf(land.seed, 5), soft);
    float peaks = clamp((ridged - 0.45) * 2.4, -1.0, 1.0);
    float across = clamp((continents + 1.0) * 0.5, 0.0, 1.0);
    float ground = curveAt(program, land.coast, across, 0.0);
    float relief = clamp(curveAt(program, land.inland, across, 1.0) * curveAt(program, land.relief, (ruggedness + 1.0) * 0.5, 1.0), 0.0, 1.0);
    float shape = curveAt(program, land.peaks, (peaks + 1.0) * 0.5, 0.0);
    float share = ground + relief * shape;
    if (land.crags > 0.0 && peaks > 0.0)
    {
        float crag = landFractal(land, 1, land.ridges.x / 8.0, 3, 6, bent);
        share += land.crags * relief * peaks * peaks * crag;
    }
    return float2(land.seaLevel + share * land.height, relief);
}

float landHeight(uint* program, uint at, float x, float z)
{
    Landmass land = landmassOf(program, at);
    float2 shaped = landShaped(program, land, float2(x, z));
    float height = shaped.x;
    if (land.erosionStrength > 0.0 && land.erosionOctaves > 0)
    {
        Gullied cut;
        cut.strength = land.erosionStrength;
        cut.spacing = land.erosionSpacing;
        cut.octaves = land.erosionOctaves;
        cut.scale = land.scale;
        cut.seaLevel = land.seaLevel;
        cut.seed = land.seed;
        cut.joined = false;
        float step = gullySpacing(cut) * 0.15;
        float4 around = float4(
            landShaped(program, land, float2(x + step, z)).x,
            landShaped(program, land, float2(x - step, z)).x,
            landShaped(program, land, float2(x, z + step)).x,
            landShaped(program, land, float2(x, z - step)).x);
        height = gulliesCut(cut, x, z, height, around);
    }
    if (land.bumps != 0.0)
    {
        float size = 30.0 * max(land.scale, 0.01);
        float bump = signedOf(fractalNoise(0, x / size, z / size, 4, seedOf(land.seed, 7)));
        height += land.bumps * bump * (0.3 + 0.7 * shaped.y);
    }
    return height;
}

float heldBetween(float value, float lowest, float highest, float smooth)
{
    if (smooth <= 0.0)
    {
        return value < lowest ? lowest : (value > highest ? highest : value);
    }
    float raised;
    if (value <= lowest - smooth)
    {
        raised = lowest;
    }
    else if (value >= lowest + smooth)
    {
        raised = value;
    }
    else
    {
        float bend = value - lowest + smooth;
        raised = lowest + bend * bend / (4.0 * smooth);
    }
    if (raised >= highest + smooth)
    {
        return highest;
    }
    if (raised <= highest - smooth)
    {
        return raised;
    }
    float bend = highest + smooth - raised;
    return highest - bend * bend / (4.0 * smooth);
}

// What a generator makes at a place: the ground's height in metres, how warm it is in °C, how wet from 0 to 1, and
// its rock mask (0 with none).
// nodes/plateaus.rs and nodes/peaks.rs: a number from 0 to 1 from a whole number, and three whole numbers mixed into a
// seed.
float shareOf(uint h)
{
    return float(h >> 8) / 16777216.0;
}

uint mixOf(uint seed, int a, int b, int c)
{
    uint h = seed ^ 0x9E3779B9u;
    int values[3] = { a, b, c };
    for (uint i = 0; i < 3; i++)
    {
        h = (h ^ uint(values[i])) * 0x85EBCA6Bu;
        h ^= h >> 15;
        h *= 0xC2B2AE35u;
        h ^= h >> 13;
    }
    return h;
}

float smoothOf(float t)
{
    t = clamp(t, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// A Peaks node (nodes/peaks.rs, Mountains): its settings from `p` on, its height or where its crests are.
float peaksAt(uint* program, uint p, float x, float z)
{
    float size = asfloat(program[p]);
    float height = asfloat(program[p + 1]);
    float base = asfloat(program[p + 2]);
    float ranges = asfloat(program[p + 3]);
    float sharpness = asfloat(program[p + 4]);
    float ridges = asfloat(program[p + 5]);
    uint seed = program[p + 6];
    bool crests = program[p + 7] != 0u;
    // How much of a mountain the place is.
    float wide = size * 2.2;
    float broad = 0.5 + 0.5 * gradientNoise(x / wide, z / wide, seed + 1u);
    float range = smoothOf((broad - (1.0 - ranges)) / 0.22 + 0.5);
    // Sharp ridges across the ranges.
    float warp = size * 0.35;
    float wx = warp * gradientNoise(x / (size * 0.9), z / (size * 0.9), seed + 2u);
    float wz = warp * gradientNoise(x / (size * 0.9), z / (size * 0.9), seed + 3u);
    float scale = size * 0.45;
    float ridge = fractalNoise(1, (x + wx) / scale, (z + wz) / scale, 7, seed + 4u);
    float ridged = ridge * (1.0 - sharpness * 0.5) + ridge * ridge * sharpness * 0.5;
    if (crests)
    {
        return smoothOf((ridged - 0.62) / 0.15) * smoothOf(range * 2.0);
    }
    float rolling = 12.0 * fractalNoise(0, x / 400.0, z / 400.0, 4, seed + 5u);
    if (range <= 0.0)
    {
        return base + rolling;
    }
    // How near a great summit the place is.
    int2 cell = int2(int(floor(x / size)), int(floor(z / size)));
    float best = 0.0;
    for (int dz = -1; dz <= 1; dz++)
    {
        for (int dx = -1; dx <= 1; dx++)
        {
            int2 c = cell + int2(dx, dz);
            float2 at = float2((float(c.x) + 0.15 + 0.7 * shareOf(mixOf(seed, c.x, c.y, 0))) * size,
                (float(c.y) + 0.15 + 0.7 * shareOf(mixOf(seed, c.x, c.y, 1))) * size);
            float tall = 0.55 + 0.45 * shareOf(mixOf(seed, c.x, c.y, 2));
            float ox = x - at.x;
            float oz = z - at.y;
            float near = 1.0 - sqrt(ox * ox + oz * oz) / (size * 0.62);
            if (near <= 0.0)
            {
                continue;
            }
            float horn = near * near * near;
            float shape = near * (1.0 - sharpness) + horn * sharpness;
            best = max(best, shape * tall);
        }
    }
    float lift = 0.25 + 0.75 * best;
    float ridgesOf = ridged * (0.5 + 0.5 * ridges);
    float mass = best * (1.0 - 0.5 * ridges) + ridgesOf * lift;
    return base + rolling + height * range * mass * 0.75;
}

// How far from a Plateaus node's river line a place is, in metres (nodes/plateaus.rs, Winding).
float windingRead(float size, uint seed, float x, float z)
{
    float fine = size * 0.27;
    return gradientNoise(x / size, z / size, seed + 0x5Au) + 0.22 * gradientNoise(x / fine, z / fine, seed + 0x5Bu);
}

float windingAt(float size, uint seed, float x, float z)
{
    float noise = windingRead(size, seed, x, z);
    float along = (windingRead(size, seed, x + 4.0, z) - noise) / 4.0;
    float across = (windingRead(size, seed, x, z + 4.0) - noise) / 4.0;
    float climb = sqrt(along * along + across * across);
    float off = noise < 0.0 ? -noise : noise;
    return off / (climb > 0.2 / size ? climb : 0.2 / size);
}

// A Plateaus node's tableland whose place is in `cell`: where its place is, and its level.
struct Tableland
{
    int2 cell;
    float2 at;
    uint level;
};

Tableland tablelandOf(uint* program, uint p, int2 cell)
{
    float size = asfloat(program[p]);
    uint seed = program[p + 1];
    uint levels = program[p + 12];
    Tableland site;
    site.cell = cell;
    float m0 = shareOf(mixOf(seed, cell.x, cell.y, 0)) * 0.8 + 0.1;
    float m1 = shareOf(mixOf(seed, cell.x, cell.y, 1)) * 0.8 + 0.1;
    float m2 = shareOf(mixOf(seed, cell.x, cell.y, 2)) * 0.8 + 0.1;
    site.at = float2((float(cell.x) + m0) * size, (float(cell.y) + m1) * size);
    float wide = size * 3.2;
    float noise = fractalNoise(0, site.at.x / wide, site.at.y / wide, 2, seed + 0x56u);
    float number = 0.5 + (noise - 0.5) * 2.4 + (m2 - 0.5) * 0.3;
    site.level = 0;
    for (uint level = levels - 1; level >= 1; level--)
    {
        if (number >= asfloat(program[p + 14 + level * 2]))
        {
            site.level = level;
            break;
        }
    }
    return site;
}

bool cellBefore(int2 a, int2 b)
{
    return a.x < b.x || (a.x == b.x && a.y < b.y);
}

// A Plateaus node (nodes/plateaus.rs, Cut): the ground cut into tablelands at (x, z), where ramps may be and how far
// the river's line is; its height, where its walls are or its floor, as its output says.
float plateausAt(uint* program, uint p, float x, float z, float ramps, float off)
{
    const float RUBBLE = 0.7;
    const float BED = 14.0;
    float size = asfloat(program[p]);
    uint seed = program[p + 1];
    float wall = asfloat(program[p + 2]);
    float talus = asfloat(program[p + 3]);
    float rim = asfloat(program[p + 4]);
    float river = asfloat(program[p + 5]);
    float canyon = asfloat(program[p + 6]);
    float rampShare = asfloat(program[p + 7]);
    float rampSlope = asfloat(program[p + 8]);
    float step = asfloat(program[p + 9]);
    float wander = asfloat(program[p + 10]);
    uint port = program[p + 11];
    float raised = rim > 0.0 ? rim : 0.0;
    float rounded = rim < 0.0 ? -rim : 0.0;
    float wideRamp = size * 0.1 + 12.0;
    // The walls' lines are bent by reading the land a little way off.
    float px = x;
    float pz = z;
    float2 bends[3] = { float2(1.3, 0.26), float2(0.45, 0.1), float2(0.12, 0.018) };
    for (uint octave = 0; octave < 3; octave++)
    {
        float bend = size * bends[octave].x;
        float far = wander * size * bends[octave].y;
        uint s = seed + 0x51u + octave * 2u;
        px += far * gradientNoise(x / bend, z / bend, s);
        pz += far * gradientNoise(x / bend, z / bend, s + 1u);
    }
    int2 cell = int2(int(floor(px / size)), int(floor(pz / size)));
    // The nearest place of the twenty-five round here is the tableland this is on.
    Tableland near[25];
    float apart[25];
    uint own = 0;
    for (uint k = 0; k < 25; k++)
    {
        near[k] = tablelandOf(program, p, cell + int2(int(k % 5) - 2, int(k / 5) - 2));
        float dx = px - near[k].at.x;
        float dz = pz - near[k].at.y;
        apart[k] = dx * dx + dz * dz;
        if (apart[k] < apart[own])
        {
            own = k;
        }
    }
    Tableland mine = near[own];
    float least = apart[own];
    float level = asfloat(program[p + 13 + mine.level * 2]);
    float high = level;
    float walled = 0.0;
    float clear = 3.402823e38;
    float edge = 3.402823e38;
    for (uint k = 0; k < 25; k++)
    {
        Tableland other = near[k];
        if (all(other.cell == mine.cell))
        {
            continue;
        }
        float ax = other.at.x - mine.at.x;
        float az = other.at.y - mine.at.y;
        float between = sqrt(ax * ax + az * az);
        float away = (apart[k] - least) / (2.0 * between);
        if (other.level < mine.level)
        {
            edge = away < edge ? away : edge;
            continue;
        }
        if (other.level == mine.level)
        {
            continue;
        }
        float top = asfloat(program[p + 13 + other.level * 2]) - rounded;
        float rise = top - level;
        float rubble = talus < rise * 0.4 ? talus : rise * 0.4;
        float sheer = top - away * wall;
        float foot = (rise - rubble) / wall;
        float scree = level + rubble - (away - foot) * RUBBLE;
        float w = sheer > scree ? sheer : scree;
        float reached = away - foot - rubble / RUBBLE;
        clear = reached < clear ? reached : clear;
        if (w > high)
        {
            high = w;
            walled = 1.0;
        }
        // A ramp against this wall, for the pairs the seed picks.
        int2 low = cellBefore(mine.cell, other.cell) ? mine.cell : other.cell;
        int2 up = cellBefore(mine.cell, other.cell) ? other.cell : mine.cell;
        uint pair = mixOf(seed, low.x ^ (up.x * 0x51ED), low.y ^ (up.y * 0x2F0B), 3);
        if (shareOf(pair) >= rampShare || ramps < 0.5)
        {
            continue;
        }
        float ux = ax / between;
        float uz = az / between;
        float along = shareOf(mixOf(pair, 1, 2, 3)) - 0.5;
        float mx = (mine.at.x + other.at.x) * 0.5 - uz * along * 0.3 * between;
        float mz = (mine.at.y + other.at.y) * 0.5 + ux * along * 0.3 * between;
        float beside = (px - mx) * -uz + (pz - mz) * ux;
        beside = beside < 0.0 ? -beside : beside;
        if (beside > wideRamp * 0.5)
        {
            continue;
        }
        float outward = sqrt(away * away + 0.3 * beside * beside);
        float stair = top - ceil(outward * rampSlope / step) * step;
        if (stair > high)
        {
            high = stair;
            walled = 0.0;
        }
        float reach = outward - rise / rampSlope;
        clear = reach < clear ? reach : clear;
    }
    // The level's own edge over lower ground: a lip raised along it, or the edge rounded off.
    float lip = 0.0;
    if (walled == 0.0 && high == level && edge < 3.402823e38)
    {
        if (raised > 0.0)
        {
            float part = edge / (raised * 3.0 + 3.0);
            lip = part < 1.0 ? raised * 4.0 * part * (1.0 - part) : 0.0;
        }
        else if (rounded > 0.0)
        {
            float part = edge / (rounded * 4.0);
            lip = part < 1.0 ? -rounded * (1.0 - part) * (1.0 - part) : 0.0;
        }
    }
    float ground = high + lip;
    float floorOf = mine.level == 0 && high == level ? smoothOf(clear / 24.0) : 0.0;
    float half = canyon * 0.5;
    if (canyon > 0.0)
    {
        float cut = asfloat(program[p + 13]) + (off > half ? (off - half) * wall : 0.0);
        if (cut < ground)
        {
            ground = cut;
            walled = off > half ? 1.0 : 0.0;
            floorOf = off > half ? 0.0 : 1.0;
        }
    }
    if (river > 0.0 && floorOf > 0.0 && off < BED)
    {
        ground -= river * (1.0 - off * off / (BED * BED)) * floorOf;
    }
    return port == 1u ? walled : (port == 2u ? floorOf : ground);
}

// A World Edge's wandering (nodes/world_edge.rs, wander): smooth noise from -1 to 1 hashed from whole numbers.
float edgeOctave(float x, float z, float cell, uint salt)
{
    float fx = x / cell;
    float fz = z / cell;
    float ix = floor(fx);
    float iz = floor(fz);
    float tx = fx - ix;
    float tz = fz - iz;
    float sx = tx * tx * (3.0 - 2.0 * tx);
    float sz = tz * tz * (3.0 - 2.0 * tz);
    float v[4];
    for (uint k = 0; k < 4; k++)
    {
        int64_t cx = int64_t(ix) + int64_t(k & 1u);
        int64_t cz = int64_t(iz) + int64_t(k >> 1);
        uint64_t rz = uint64_t(cz);
        uint64_t h = uint64_t(cx) ^ ((rz << 32) | (rz >> 32)) ^ uint64_t(salt);
        h = (h ^ (h >> 33)) * 0xff51afd7ed558ccdull;
        h = (h ^ (h >> 33)) * 0xc4ceb9fe1a85ec53ull;
        v[k] = (float(uint(h >> 40)) / 16777216.0) * 2.0 - 1.0;
    }
    float nearRow = v[0] + (v[1] - v[0]) * sx;
    float farRow = v[2] + (v[3] - v[2]) * sx;
    return nearRow + (farRow - nearRow) * sz;
}

// How far past a World Edge's box (x, z) is, from 0 inside to 1 (Edged::past).
float edgePast(uint* program, uint p, float x, float z)
{
    float2 from = float2(asfloat(program[p + 1]), asfloat(program[p + 2]));
    float2 to = float2(asfloat(program[p + 3]), asfloat(program[p + 4]));
    float dx = max(from.x - x, x - to.x);
    float dz = max(from.y - z, z - to.y);
    float ox = max(dx, 0.0);
    float oz = max(dz, 0.0);
    float past = dx > 0.0 || dz > 0.0 ? sqrt(ox * ox + oz * oz) : max(dx, dz);
    float width = max(asfloat(program[p + 5]), 1e-3);
    float w = max(width, 1.0);
    float wander = (edgeOctave(x, z, w, 0x51edu) + edgeOctave(x, z, w * 0.4, 0x7a3cu) * 0.5) / 1.5;
    past = past + wander * width * 0.5;
    return clamp((past + width) / width, 0.0, 1.0);
}

float edgeAt(uint* program, uint p, float ground, float x, float z)
{
    float t = edgePast(program, p, x, z);
    float level = asfloat(program[p + 6]);
    if (program[p] == 0u)
    {
        return ground + (min(ground, level) - ground) * (t * t * (3.0 - 2.0 * t));
    }
    // Cliffs: sheer faces with level ledges between them.
    float ledged = 1.0;
    if (t < 1.0)
    {
        float stepAt = t * 3.0;
        float whole = floor(stepAt);
        float rise = clamp((stepAt - whole - 0.8) / 0.2, 0.0, 1.0);
        ledged = min((whole + rise * rise * (3.0 - 2.0 * rise)) / 3.0, 1.0);
    }
    return ground + (max(ground, level) - ground) * ledged;
}

// A painted map's pixel (generate/painted.rs, PaintedMap::gpu_words), where it is painted.
bool paintedPixel(uint* map, int px, int pz, out float value)
{
    value = 0.0;
    int2 tile = int2(px >> 6, pz >> 6) - int2(int(map[1]), int(map[2]));
    uint w = map[3];
    uint h = map[4];
    if (tile.x < 0 || tile.y < 0 || uint(tile.x) >= w || uint(tile.y) >= h)
    {
        return false;
    }
    uint place = map[5 + uint(tile.x) + w * uint(tile.y)];
    if (place == 0xFFFFFFFFu)
    {
        return false;
    }
    value = asfloat(map[5 + w * h + place * 4096u + uint((pz & 63) * 64 + (px & 63))]);
    return !isnan(value);
}

// A painted map read at (x, z): the pixel nearest, or blended between the four round it with unpainted ones counting
// as `none`; `none` where none is painted.
float paintedAt(uint* map, bool nearest, float none, float x, float z)
{
    if (map[3] == 0u)
    {
        return none;
    }
    float spacing = asfloat(map[0]);
    float value;
    if (nearest)
    {
        return paintedPixel(map, int(floor(x / spacing)), int(floor(z / spacing)), value) ? value : none;
    }
    float fx = x / spacing - 0.5;
    float fz = z / spacing - 0.5;
    int x0 = int(floor(fx));
    int z0 = int(floor(fz));
    float tx = fx - float(x0);
    float tz = fz - float(z0);
    bool painted = false;
    float c[4];
    for (uint k = 0; k < 4; k++)
    {
        bool here = paintedPixel(map, x0 + int(k & 1u), z0 + int(k >> 1), value);
        painted = painted || here;
        c[k] = here ? value : none;
    }
    float blended = (c[0] * (1.0 - tx) + c[1] * tx) * (1.0 - tz) + (c[2] * (1.0 - tx) + c[3] * tx) * tz;
    return painted ? blended : none;
}

// What a node of the program found on the CPU over cell `cell` of its world (generate/gpu.rs, GpuFinds), read from
// the table of what the program's nodes find (src/voxel_volume/finds.rs): how many nodes, then for each how many
// cells its table is a side, how many words a cell's record takes with the two of its place, and where its records
// start; then the records. The record, past its place, or nullptr where the table does not hold that cell.
uint* findAt(uint* finds, uint finder, int2 cell)
{
    if (finds == nullptr || finder >= finds[0])
    {
        return nullptr;
    }
    uint* head = finds + 1 + finder * 4;
    int side = int(head[0]);
    if (side <= 0)
    {
        return nullptr;
    }
    // Wrapped as rem_euclid does: `%` on a negative whole number does not give what it gives on the CPU.
    int sx = cell.x - int(floor(float(cell.x) / float(side))) * side;
    int sz = cell.y - int(floor(float(cell.y) / float(side))) * side;
    sx += sx < 0 ? side : (sx >= side ? -side : 0);
    sz += sz < 0 ? side : (sz >= side ? -side : 0);
    uint* record = finds + head[2] + uint(sz * side + sx) * head[1];
    if (int(record[0]) != cell.x || int(record[1]) != cell.y)
    {
        return nullptr;
    }
    return record + 2;
}

// nodes/spires.rs: a spire's record (whether there is one, its foot's middle, radius, foot, top, lean and seed), how
// far a spire's lobes reach past its radius, and the least number there is.
static const float SPIRE_WIDEST = 1.9;
static const float LEAST_NUMBER = -3.40282347e+38;

// How wide spire `s` is at height `y`, from its axis, before its lobes and bands (Spire::plain).
float spirePlain(uint* s, float y, float taper)
{
    float radius = asfloat(s[3]);
    float foot = asfloat(s[4]);
    float top = asfloat(s[5]);
    float tall = top - foot;
    if (y >= top || tall <= 0.0)
    {
        return 0.0;
    }
    float up = max((y - foot) / tall, 0.0);
    float width = radius * (1.0 - taper * up);
    float cap = min(width * 0.55, tall * 0.5);
    float underTop = top - y;
    if (underTop < cap)
    {
        float t = 1.0 - underTop / cap;
        width *= sqrt(max(1.0 - t * t, 0.0));
    }
    float flare = 1.0 - (y - foot) / (radius * 1.5);
    if (flare > 0.0)
    {
        width *= 1.0 + 0.45 * flare * flare;
    }
    return width;
}

// How far from spire `s`'s axis at height `y` the column at (x, z) is (Spire::axis).
float spireAway(uint* s, float x, float y, float z)
{
    float up = y - asfloat(s[4]);
    float dx = x - (asfloat(s[1]) + asfloat(s[6]) * up);
    float dz = z - (asfloat(s[2]) + asfloat(s[7]) * up);
    return sqrt(dx * dx + dz * dz);
}

// How far inside spire `s` the place (x, y, z) is, in metres, less than nothing outside it (Spire::inside).
float spireInside(uint* s, float x, float y, float z, float taper, float bands)
{
    float radius = asfloat(s[3]);
    float foot = asfloat(s[4]);
    float top = asfloat(s[5]);
    uint seed = s[8];
    float width = spirePlain(s, y, taper);
    float away = spireAway(s, x, y, z);
    if (width <= 0.0)
    {
        return min(top - y, -away);
    }
    float crownSize = radius * 0.7;
    float crown = radius * 0.9 * clamp(0.5 + 0.5 * gradientNoise(x / crownSize, z / crownSize, seed ^ 0xC0A1u), 0.0, 1.0);
    float underCrown = top - crown - y;
    float lobe = radius * 0.9;
    float rough = gradientNoise3(x / lobe, y / (lobe * 2.0), z / lobe, seed);
    float flute = radius * 0.4;
    float fluted = gradientNoise3(x / flute, y / (flute * 4.0), z / flute, seed ^ 0xF107u);
    width = width * (1.0 + 0.15 * rough + 0.17 * fluted);
    if (bands > 0.0)
    {
        float tilt = 0.25 * bands * gradientNoise(x / 40.0, z / 40.0, seed ^ 0xBA2Du);
        float q = (y - foot + tilt) / bands;
        float phase = q - floor(q);
        float groove = 1.0 - abs(phase - 0.5) * 2.0;
        groove = groove * groove * groove * groove;
        width *= 1.0 - 0.14 * groove * groove;
    }
    return min(width - away, underCrown);
}

// A Spires node's spires over the column at (x, z) (nodes/spires.rs, Over), its numbers from `p`: the finder, how far
// apart its cells are, how many either side it reads, its taper, lean and bands, and what it gives: the lowest foot
// of a spire reaching the column (0), the highest it may reach (1), how high it is surely solid (2), or whether any
// reaches it (4).
float spireOver(uint* program, uint p, uint* finds, float x, float z)
{
    uint finder = program[p];
    float spacing = asfloat(program[p + 1]);
    int reach = int(program[p + 2]);
    float taper = asfloat(program[p + 3]);
    float lean = asfloat(program[p + 4]);
    uint what = program[p + 6];
    int2 cell = int2(int(floor(x / spacing)), int(floor(z / spacing)));
    float foot = 0.0;
    float top = -1.0;
    float core = -1.0;
    for (int dz = -reach; dz <= reach; dz++)
    {
        for (int dx = -reach; dx <= reach; dx++)
        {
            uint* s = findAt(finds, finder, cell + int2(dx, dz));
            if (s == nullptr || s[0] == 0u)
            {
                continue;
            }
            float radius = asfloat(s[3]);
            float sFoot = asfloat(s[4]);
            float sTop = asfloat(s[5]);
            float far = radius * SPIRE_WIDEST + 2.0 + lean * 0.5 * (sTop - sFoot);
            if (abs(x - asfloat(s[1])) > far || abs(z - asfloat(s[2])) > far)
            {
                continue;
            }
            float reached = LEAST_NUMBER;
            float solid = LEAST_NUMBER;
            bool whole = true;
            float y = sFoot;
            while (y <= sTop)
            {
                float away = spireAway(s, x, y, z);
                float width = spirePlain(s, y, taper);
                if (away <= width * SPIRE_WIDEST + 1.0)
                {
                    reached = y;
                }
                if (whole && away <= width * 0.5 - 1.0 && y <= sTop - radius * 0.9)
                {
                    solid = y;
                }
                else
                {
                    whole = false;
                }
                y += 1.0;
            }
            if (reached == LEAST_NUMBER)
            {
                continue;
            }
            bool none = top < foot;
            foot = (none || sFoot < foot) ? sFoot : foot;
            top = (none || reached + 2.0 > top) ? reached + 2.0 : top;
            if (solid > core)
            {
                core = solid;
            }
        }
    }
    if (what == 0u)
    {
        return foot;
    }
    if (what == 1u)
    {
        return top;
    }
    if (what == 4u)
    {
        return top > foot ? 1.0 : 0.0;
    }
    return core > foot ? core : foot - 1.0;
}

// The ground with a Spires node's spires (nodes/spires.rs, Towered): `ground` how far into the ground the place
// (x, y, z) is, and the heights its column's spires reach between.
float spireTowered(uint* program, uint p, uint* finds, float ground, float x, float y, float z, float foot, float top)
{
    if (top <= foot || y < foot - 2.0 || y > top + 2.0)
    {
        return ground;
    }
    uint finder = program[p];
    float spacing = asfloat(program[p + 1]);
    int reach = int(program[p + 2]);
    float taper = asfloat(program[p + 3]);
    float bands = asfloat(program[p + 5]);
    int2 cell = int2(int(floor(x / spacing)), int(floor(z / spacing)));
    float value = ground;
    for (int dz = -reach; dz <= reach; dz++)
    {
        for (int dx = -reach; dx <= reach; dx++)
        {
            uint* s = findAt(finds, finder, cell + int2(dx, dz));
            if (s == nullptr || s[0] == 0u || y < asfloat(s[4]) - 2.0 || y > asfloat(s[5]) + 2.0)
            {
                continue;
            }
            float inside = spireInside(s, x, y, z, taper, bands);
            if (inside > value)
            {
                value = inside;
            }
        }
    }
    return value;
}

// nodes/arches.rs: a region's record, its bridge (whether it has one, where it starts, the way it runs, its span,
// its tops at each end, how thick and half how wide it is), then how many windows and each window's middle, way,
// half length and half width; and how far past each end a bridge runs into the ground.
static const uint BRIDGE_WORDS = 10;
static const uint ARCH_WINDOW_WORDS = 7;
static const float BRIDGE_PAST = 0.2;

// Where bridge `b` is over the column at (x, z) (Bridge::over): its underside, its top and how far inside its sides
// and ends the column is; false where it does not reach.
bool bridgeOver(uint* b, float x, float z, out float3 over)
{
    over = float3(0.0, 0.0, 0.0);
    float span = asfloat(b[5]);
    float rx = x - asfloat(b[1]);
    float rz = z - asfloat(b[2]);
    float wx = asfloat(b[3]);
    float wz = asfloat(b[4]);
    float along = (rx * wx + rz * wz) / span;
    if (!(along >= -BRIDGE_PAST && along <= 1.0 + BRIDGE_PAST))
    {
        return false;
    }
    float beside = rx * wz - rz * wx;
    beside = beside < 0.0 ? -beside : beside;
    float outward = clamp(along * 2.0 - 1.0, -1.0, 1.0);
    float wide = asfloat(b[9]) * (1.0 + 0.8 * outward * outward);
    if (beside > wide)
    {
        return false;
    }
    float top = asfloat(b[6]) + (asfloat(b[7]) - asfloat(b[6])) * clamp(along, 0.0, 1.0);
    top = top + span * 0.03 * (1.0 - outward * outward);
    float thick = asfloat(b[8]) + span * 0.17 * outward * outward;
    float across = beside / wide;
    thick = thick * (1.0 - 0.5 * across * across);
    float ends = (along < 0.5 ? along + BRIDGE_PAST : 1.0 + BRIDGE_PAST - along) * span;
    over = float3(top - thick, top, wide - beside < ends ? wide - beside : ends);
    return true;
}

// How far window `w` is off its middle line at the column (x, z), where it reaches over it (Window::over).
bool windowOver(uint* w, float x, float z, out float beside)
{
    float rx = x - asfloat(w[0]);
    float rz = z - asfloat(w[2]);
    float wx = asfloat(w[3]);
    float wz = asfloat(w[4]);
    float along = rx * wx + rz * wz;
    beside = rx * wz - rz * wx;
    float most = asfloat(w[5]) + asfloat(w[6]);
    float radius = asfloat(w[6]);
    return along <= most && along >= -most && beside <= radius && beside >= -radius;
}

// How far inside window `w`'s opening the place `y` up its column, `beside` its middle line, is (Window::inside).
float windowInside(uint* w, float beside, float y)
{
    float radius = asfloat(w[6]);
    float up = y - asfloat(w[1]);
    float rounded = radius - sqrt(beside * beside + up * up);
    float level = up + radius * 0.8;
    return rounded < level ? rounded : level;
}

// An Arches node's bridges and windows over the column at (x, z) (nodes/arches.rs, Over), its numbers from `p`: the
// finder, how wide a region is, and what it gives: a bridge's underside (0) or top (1), a window's foot (2) or top
// (3), the lowest and highest of those reaching the column; a top under its foot where none does.
float archOver(uint* program, uint p, uint* finds, float x, float z)
{
    uint finder = program[p];
    float size = asfloat(program[p + 1]);
    uint what = program[p + 2];
    int2 region = int2(int(floor(x / size)), int(floor(z / size)));
    float foot = 0.0;
    float top = -1.0;
    for (int at = 0; at < 9; at++)
    {
        uint* r = findAt(finds, finder, region + int2(at % 3 - 1, at / 3 - 1));
        if (r == nullptr)
        {
            continue;
        }
        if (what < 2u)
        {
            float3 over;
            if (r[0] != 0u && bridgeOver(r, x, z, over))
            {
                bool none = top < foot;
                foot = (none || over.x < foot) ? over.x : foot;
                top = (none || over.y > top) ? over.y : top;
            }
            continue;
        }
        uint count = min(r[BRIDGE_WORDS], 9u);
        for (uint i = 0; i < count; i++)
        {
            uint* w = r + BRIDGE_WORDS + 1 + i * ARCH_WINDOW_WORDS;
            float beside;
            if (windowOver(w, x, z, beside))
            {
                float under = asfloat(w[1]) - asfloat(w[6]) - 2.0;
                float over = asfloat(w[1]) + asfloat(w[6]) + 2.0;
                bool none = top < foot;
                foot = (none || under < foot) ? under : foot;
                top = (none || over > top) ? over : top;
            }
        }
    }
    return what % 2u == 1u ? top : foot;
}

// The ground with an Arches node's bridges and windows (nodes/arches.rs, Bridged): `ground` how far into the ground
// the place (x, y, z) is, its column's bridge's underside and top, and its column's window's foot and top.
float archBridged(uint* program, uint p, uint* finds, float ground, float x, float y, float z, float4 spans)
{
    bool bridged = spans.y > spans.x && y >= spans.x - 2.0 && y <= spans.y + 2.0;
    bool cut = spans.w > spans.z && y >= spans.z && y <= spans.w;
    if (!bridged && !cut)
    {
        return ground;
    }
    uint finder = program[p];
    float size = asfloat(program[p + 1]);
    int2 region = int2(int(floor(x / size)), int(floor(z / size)));
    float value = ground;
    for (int at = 0; at < 9; at++)
    {
        uint* r = findAt(finds, finder, region + int2(at % 3 - 1, at / 3 - 1));
        float3 over;
        if (r == nullptr || r[0] == 0u || !bridgeOver(r, x, z, over))
        {
            continue;
        }
        float down = over.y - y;
        float up = y - over.x;
        float inside = down < up ? down : up;
        inside = inside < over.z ? inside : over.z;
        if (bridged && inside > value)
        {
            value = inside;
        }
    }
    if (!cut)
    {
        return value;
    }
    for (int at = 0; at < 9; at++)
    {
        uint* r = findAt(finds, finder, region + int2(at % 3 - 1, at / 3 - 1));
        if (r == nullptr)
        {
            continue;
        }
        uint count = min(r[BRIDGE_WORDS], 9u);
        for (uint i = 0; i < count; i++)
        {
            uint* w = r + BRIDGE_WORDS + 1 + i * ARCH_WINDOW_WORDS;
            float beside;
            if (windowOver(w, x, z, beside))
            {
                float hollow = -windowInside(w, beside, y);
                if (hollow < value)
                {
                    value = hollow;
                }
            }
        }
    }
    return value;
}

// nodes/raised_land.rs: a region's record, its island (whether it has one, its middle, half how far across it is,
// its top, the ground under its middle, how deep it is, whether it stands on a stalk, and its seed). Where island `s`
// is over the column at (x, z) (Island::over): its underside and top there, how far inside its rim the column is and
// how far inside its stalk; false where none of it reaches.
bool islandAt(uint* s, float x, float z, out float4 over)
{
    over = float4(0.0, 0.0, 0.0, 0.0);
    float radius = asfloat(s[3]);
    float dx = x - asfloat(s[1]);
    float dz = z - asfloat(s[2]);
    float reach = radius * 1.05;
    if (dx > reach || dx < -reach || dz > reach || dz < -reach)
    {
        return false;
    }
    uint seed = s[8];
    float away = sqrt(dx * dx + dz * dz);
    float lobes = radius * 0.7;
    float rim = radius * (0.8 + 0.2 * gradientNoise(x / lobes, z / lobes, seed));
    if (away >= rim)
    {
        return false;
    }
    float outward = away / rim;
    float top = asfloat(s[4]) + 1.5 * gradientNoise(x / 40.0, z / 40.0, seed + 1u);
    float rough = 0.75 + 0.25 * gradientNoise(x / 22.0, z / 22.0, seed + 2u);
    float thick = asfloat(s[6]);
    float deep = 3.0 + (thick - 3.0) * (1.0 - outward * outward) * rough;
    float stalk = s[7] != 0u ? radius * 0.1 + 3.0 - away : LEAST_NUMBER;
    over = float4(top - deep, top, rim - away, stalk);
    return true;
}

// A Raised Land node's islands over the column at (x, z) (nodes/raised_land.rs, Over), its numbers from `p`: the
// finder, how wide its regions are and whether it gives the islands' top (1) or their underside (0).
float islandOver(uint* program, uint p, uint* finds, float x, float z)
{
    uint finder = program[p];
    float region = asfloat(program[p + 1]);
    bool wantTop = program[p + 2] != 0u;
    int2 cell = int2(int(floor(x / region)), int(floor(z / region)));
    float foot = 0.0;
    float top = -1.0;
    for (int dz = -1; dz <= 1; dz++)
    {
        for (int dx = -1; dx <= 1; dx++)
        {
            uint* s = findAt(finds, finder, cell + int2(dx, dz));
            float4 over;
            if (s == nullptr || s[0] == 0u || !islandAt(s, x, z, over))
            {
                continue;
            }
            // A stalk, and a little round it, is read from the ground it stands on.
            float under = over.w > -2.0 ? asfloat(s[5]) - asfloat(s[6]) : over.x;
            bool none = top < foot;
            foot = (none || under < foot) ? under : foot;
            top = (none || over.y > top) ? over.y : top;
        }
    }
    return wantTop ? top : foot;
}

// The ground with a Raised Land node's islands (nodes/raised_land.rs, Raised): `ground` how far into the ground the
// place (x, y, z) is, and its column's islands' underside and top.
float islandRaised(uint* program, uint p, uint* finds, float ground, float x, float y, float z, float foot, float top)
{
    if (top <= foot || y < foot - 2.0 || y > top + 2.0)
    {
        return ground;
    }
    uint finder = program[p];
    float region = asfloat(program[p + 1]);
    int2 cell = int2(int(floor(x / region)), int(floor(z / region)));
    float value = ground;
    for (int dz = -1; dz <= 1; dz++)
    {
        for (int dx = -1; dx <= 1; dx++)
        {
            uint* s = findAt(finds, finder, cell + int2(dx, dz));
            float4 over;
            if (s == nullptr || s[0] == 0u || !islandAt(s, x, z, over))
            {
                continue;
            }
            float down = over.y - y;
            float up = y - over.x;
            float inside = down < up ? down : up;
            inside = inside < over.z ? inside : over.z;
            // Its stalk runs from the ground up into it.
            if (y < over.x + 1.0 && over.w > inside)
            {
                inside = over.w;
            }
            if (inside > value)
            {
                value = inside;
            }
        }
    }
    return value;
}

// nodes/fins.rs: a cell's record, how many fins its group has, then each fin's words: its middle, the way it runs, half
// how long it is, its foot, how high it stands, half how thick it is, its lean and its seed.
static const uint FIN_WORDS = 10;

// Where the place (x, z) is from fin `f`'s middle: how far along it, and how far across it (Fin::local).
float2 finLocal(uint* f, float x, float z)
{
    float dx = x - asfloat(f[0]);
    float dz = z - asfloat(f[1]);
    float ax = asfloat(f[2]);
    float az = asfloat(f[3]);
    return float2(dx * ax + dz * az, dz * ax - dx * az);
}

// How high fin `f`'s top stands over its foot, `along` metres along it (Fin::crest).
float finCrest(uint* f, float along, float jagged)
{
    float halfWide = asfloat(f[4]);
    float end = 1.0 - abs(along / halfWide);
    if (end <= 0.0)
    {
        return 0.0;
    }
    uint seed = f[9];
    float tooth = halfWide * 0.18;
    float teeth = gradientNoise(along / tooth, 0.5, seed) * 0.6 + gradientNoise(along / (tooth * 0.4), 3.5, seed) * 0.4;
    return asfloat(f[6]) * sqrt(end) * max(1.0 + jagged * 0.35 * teeth, 0.1);
}

// How far inside fin `f` the place (x, y, z) is, in metres, less than nothing outside it (Fin::inside).
float finInside(uint* f, float x, float y, float z, float jagged)
{
    float2 local = finLocal(f, x, z);
    float up = y - asfloat(f[5]);
    float crest = finCrest(f, local.x, jagged);
    if (crest <= 0.0 || up >= crest)
    {
        return -max(abs(up - crest), 1.0);
    }
    float thick = asfloat(f[7]);
    float halfWide = 0.6 + (thick - 0.6) * sqrt(max(1.0 - up / crest, 0.0));
    float off = local.y - asfloat(f[8]) * up;
    float rough = 0.6 * gradientNoise3(x / 7.0, y / 7.0, z / 7.0, f[9] + 1u);
    float sides = halfWide - abs(off) + rough;
    float ends = (asfloat(f[4]) - abs(local.x)) * 2.0;
    return min(min(sides, crest - up), ends);
}

// How far from fin `f`'s middle any of it may reach along the ground (Fin::reach).
float finReach(uint* f)
{
    return asfloat(f[4]) + asfloat(f[7]) + abs(asfloat(f[8])) * asfloat(f[6]) + 2.0;
}

// A Fins node's fins over the column at (x, z) (nodes/fins.rs, Over), its numbers from `p`: the finder, how far apart
// its cells are, how many either side it reads, how jagged, and what it gives: the lowest foot of a fin reaching the
// column (0), the highest it may reach (1), the top (2) and foot (3) of where the column runs well inside one fin, or
// whether any reaches it (4).
float finOver(uint* program, uint p, uint* finds, float x, float z)
{
    uint finder = program[p];
    float spacing = asfloat(program[p + 1]);
    int reach = int(program[p + 2]);
    float jagged = asfloat(program[p + 3]);
    uint what = program[p + 4];
    int2 cell = int2(int(floor(x / spacing)), int(floor(z / spacing)));
    float foot = 0.0;
    float top = -1.0;
    float2 core = float2(0.0, -1.0);
    for (int dz = -reach; dz <= reach; dz++)
    {
        for (int dx = -reach; dx <= reach; dx++)
        {
            uint* s = findAt(finds, finder, cell + int2(dx, dz));
            if (s == nullptr)
            {
                continue;
            }
            for (uint k = 0; k < s[0]; k++)
            {
                uint* f = s + 1 + k * FIN_WORDS;
                float far = finReach(f);
                if (abs(x - asfloat(f[0])) > far || abs(z - asfloat(f[1])) > far)
                {
                    continue;
                }
                float2 local = finLocal(f, x, z);
                float crest = finCrest(f, local.x, jagged);
                if (crest <= 0.0)
                {
                    continue;
                }
                float fFoot = asfloat(f[5]);
                float thick = asfloat(f[7]);
                float lean = asfloat(f[8]);
                float reached = LEAST_NUMBER;
                float2 solid = float2(3.40282347e+38, LEAST_NUMBER);
                float up = 0.0;
                while (up <= crest * (1.0 + jagged * 0.35) + 1.0)
                {
                    float halfWide = 0.6 + (thick - 0.6) * sqrt(max(1.0 - up / crest, 0.0));
                    float off = abs(local.y - lean * up);
                    if (off <= halfWide + 1.5)
                    {
                        reached = fFoot + up;
                    }
                    bool within = up < crest - 1.0 && off <= halfWide - 1.0;
                    bool ended = solid.y > solid.x && solid.y < fFoot + up - 1.0;
                    if (within && !ended)
                    {
                        solid = float2(min(solid.x, fFoot + up), fFoot + up);
                    }
                    up += 1.0;
                }
                if (reached == LEAST_NUMBER)
                {
                    continue;
                }
                bool none = top < foot;
                foot = (none || fFoot < foot) ? fFoot : foot;
                top = (none || reached + 2.0 > top) ? reached + 2.0 : top;
                if (solid.y > solid.x && solid.y - solid.x > core.y - core.x)
                {
                    core = solid;
                }
            }
        }
    }
    if (what == 0u)
    {
        return foot;
    }
    if (what == 1u)
    {
        return top;
    }
    if (what == 2u)
    {
        return core.y;
    }
    if (what == 3u)
    {
        return core.x;
    }
    return top > foot ? 1.0 : 0.0;
}

// The ground with a Fins node's fins (nodes/fins.rs, Bladed): `ground` how far into the ground the place (x, y, z) is,
// and the heights its column's fins reach between.
float finBladed(uint* program, uint p, uint* finds, float ground, float x, float y, float z, float foot, float top)
{
    if (top <= foot || y < foot - 2.0 || y > top + 2.0)
    {
        return ground;
    }
    uint finder = program[p];
    float spacing = asfloat(program[p + 1]);
    int reach = int(program[p + 2]);
    float jagged = asfloat(program[p + 3]);
    int2 cell = int2(int(floor(x / spacing)), int(floor(z / spacing)));
    float value = ground;
    for (int dz = -reach; dz <= reach; dz++)
    {
        for (int dx = -reach; dx <= reach; dx++)
        {
            uint* s = findAt(finds, finder, cell + int2(dx, dz));
            if (s == nullptr)
            {
                continue;
            }
            for (uint k = 0; k < s[0]; k++)
            {
                uint* f = s + 1 + k * FIN_WORDS;
                float far = finReach(f);
                if (abs(x - asfloat(f[0])) > far || abs(z - asfloat(f[1])) > far || y < asfloat(f[5]) - 2.0)
                {
                    continue;
                }
                float inside = finInside(f, x, y, z, jagged);
                if (inside > value)
                {
                    value = inside;
                }
            }
        }
    }
    return value;
}

// nodes/roof.rs: a Roof node's numbers from `p`, its thickness, cover, openings, opening size, pillars and seed. How
// far inside the roof's edges the column at (x, z) is, where its top is `top` and the ground under it `floorAt`
// (Lid::within).
float roofWithin(uint* program, uint p, float x, float z, float top, float floorAt, float mask)
{
    if (mask < 0.5)
    {
        return -1.0;
    }
    float thickness = asfloat(program[p]);
    float cover = asfloat(program[p + 1]);
    float openings = asfloat(program[p + 2]);
    float size = asfloat(program[p + 3]);
    uint seed = program[p + 5];
    float under = top - floorAt - thickness - 4.0;
    float broad = size * 12.0;
    float stretch = 0.5 + 0.5 * gradientNoise(x / broad, z / broad, seed + 1u);
    float covered = (cover - stretch) * broad * 0.3;
    float hole = 0.5 + 0.5 * gradientNoise(x / size, z / size, seed + 2u);
    hole = hole + 0.06 * gradientNoise(x / 6.0, z / 6.0, seed + 3u);
    float solid = (1.0 - openings * 1.15 - hole) * size * 0.8;
    return min(min(under, covered), solid);
}

// How thick the roof is at the column at (x, z), before what hangs from its underside (Lid::thick).
float roofThick(uint* program, uint p, float x, float z)
{
    return asfloat(program[p]) * (0.8 + 0.2 * gradientNoise(x / 50.0, z / 50.0, program[p + 5] + 4u));
}

// How far inside the pillar near the column at (x, z) it is, `up` how high over the floor as a share of the way to the
// roof's underside (Lid::pillar).
float roofPillar(uint* program, uint p, float x, float z, float up)
{
    float pillars = asfloat(program[p + 4]);
    if (pillars <= 0.0)
    {
        return -1.0;
    }
    float spacing = asfloat(program[p + 3]) * 2.0;
    uint seed = program[p + 5];
    int2 cell = int2(int(floor(x / spacing)), int(floor(z / spacing)));
    float best = LEAST_NUMBER;
    for (int dz = -1; dz <= 1; dz++)
    {
        for (int dx = -1; dx <= 1; dx++)
        {
            int2 c = cell + int2(dx, dz);
            if (shareOf(mixOf(seed, c.x, c.y, 0)) >= pillars)
            {
                continue;
            }
            float ax = (float(c.x) + 0.2 + 0.6 * shareOf(mixOf(seed, c.x, c.y, 1))) * spacing;
            float az = (float(c.y) + 0.2 + 0.6 * shareOf(mixOf(seed, c.x, c.y, 2))) * spacing;
            float radius = 3.0 + 7.0 * shareOf(mixOf(seed, c.x, c.y, 3));
            float waist = (up - 0.5) * 2.0;
            float width = radius * (0.7 + 0.6 * waist * waist);
            float ox = x - ax;
            float oz = z - az;
            best = max(best, width - sqrt(ox * ox + oz * oz));
        }
    }
    return best;
}

// A Roof node's roof over the column at (x, z) (nodes/roof.rs, Over), from its top there, the ground under it and the
// mask: the lowest (0) and highest (1) any of it may reach, the foot (2) and top (3) of where it is surely solid, or
// how far inside its edges the column is (4).
float roofOver(uint* program, uint p, float x, float z, float top, float floorAt, float mask)
{
    uint what = program[p + 6];
    float within = roofWithin(program, p, x, z, top, floorAt, mask);
    if (what == 4u)
    {
        return within;
    }
    float thick = roofThick(program, p, x, z);
    bool pillar = within > -asfloat(program[p + 3]) && roofPillar(program, p, x, z, 0.0) > -1.0;
    float4 made = float4(0.0, -1.0, 0.0, -1.0);
    if (within > -2.0 && pillar)
    {
        made = float4(floorAt - 2.0, top + 1.0, floorAt - 1.0, top - 1.0);
    }
    else if (within > -2.0)
    {
        float2 core = within > 0.0 ? float2(top - thick + 1.0, top - 1.0) : float2(0.0, -1.0);
        made = float4(top - thick * 1.4 - 2.0, top + 1.0, core.x, core.y);
    }
    return what == 0u ? made.x : (what == 1u ? made.y : (what == 2u ? made.z : made.w));
}

// The ground with a Roof node's roof (nodes/roof.rs, Roofed): `ground` how far into the ground the place (x, y, z)
// is, the heights its column's roof reaches between, how far inside its edges the column is and the ground under it.
float roofed(uint* program, uint p, float ground, float x, float y, float z, float foot, float top, float within, float floorAt)
{
    if (top <= foot || y < foot - 1.0 || y > top + 1.0)
    {
        return ground;
    }
    float roofTop = top - 1.0;
    float thick = roofThick(program, p, x, z);
    float knob = gradientNoise3(x / 9.0, y / 14.0, z / 9.0, program[p + 5] + 5u);
    float underside = roofTop - thick - asfloat(program[p]) * 0.35 * max(knob, 0.0);
    float inside = min(min(roofTop - y, y - underside), within);
    if (floorAt < roofTop - thick && y < roofTop - thick * 0.5)
    {
        float up = clamp((y - floorAt) / (roofTop - thick - floorAt), 0.0, 1.0);
        inside = max(inside, roofPillar(program, p, x, z, up));
    }
    return inside > ground ? inside : ground;
}

// nodes/chasms.rs: a Chasms node's numbers from `p`, what it cuts (rifts 0, sinkholes 1, both 2), its size, its
// widths and depths from and to, how often, its wall, ledges, floor and seed. How far inside a rift's rim the place
// (x, z) is (Cut::rift).
float chasmRift(uint* program, uint p, float x, float z)
{
    float size = asfloat(program[p + 1]);
    float often = asfloat(program[p + 6]);
    uint seed = program[p + 10];
    float fine = size * 0.23;
    float here = gradientNoise(x / size, z / size, seed + 0x21u) + 0.25 * gradientNoise(x / fine, z / fine, seed + 0x22u);
    float east = gradientNoise((x + 2.0) / size, z / size, seed + 0x21u) + 0.25 * gradientNoise((x + 2.0) / fine, z / fine, seed + 0x22u);
    float south = gradientNoise(x / size, (z + 2.0) / size, seed + 0x21u) + 0.25 * gradientNoise(x / fine, (z + 2.0) / fine, seed + 0x22u);
    float dx = (east - here) / 2.0;
    float dz = (south - here) / 2.0;
    float climb = max(sqrt(dx * dx + dz * dz), 0.2 / size);
    float away = (here < 0.0 ? -here : here) / climb;
    float stretch = gradientNoise(x / (size * 1.9), z / (size * 1.9), seed + 0x23u);
    float open = (stretch + 1.0) * 0.5 - (1.0 - often);
    float taper = smoothOf(open / 0.12);
    if (taper <= 0.0)
    {
        return -away;
    }
    float wide = 0.5 + 0.5 * gradientNoise(x / (size * 0.45), z / (size * 0.45), seed + 0x24u);
    float w0 = asfloat(program[p + 2]);
    float w1 = asfloat(program[p + 3]);
    float halfWide = (w0 + (w1 - w0) * clamp(wide, 0.0, 1.0)) * 0.5 * taper;
    float ragged = halfWide * 0.12 * gradientNoise(x / 9.0, z / 9.0, seed + 0x25u);
    return halfWide + ragged - away;
}

// How far inside a sinkhole's rim the place (x, z) is (Cut::sinkhole).
float chasmSinkhole(uint* program, uint p, float x, float z)
{
    float w0 = asfloat(program[p + 2]);
    float w1 = asfloat(program[p + 3]);
    float often = asfloat(program[p + 6]);
    uint seed = program[p + 10];
    float size = max(asfloat(program[p + 1]) * 0.25, w1 * 2.5);
    int2 cell = int2(int(floor(x / size)), int(floor(z / size)));
    float best = LEAST_NUMBER;
    for (int dz = -1; dz <= 1; dz++)
    {
        for (int dx = -1; dx <= 1; dx++)
        {
            int2 c = cell + int2(dx, dz);
            if (shareOf(mixOf(seed, c.x, c.y, 0)) >= often)
            {
                continue;
            }
            float radius = (w0 + (w1 - w0) * shareOf(mixOf(seed, c.x, c.y, 1))) * 0.5;
            float free = max(size - radius * 2.2, 0.0);
            float ax = (float(c.x) + 0.5) * size + (shareOf(mixOf(seed, c.x, c.y, 2)) - 0.5) * free;
            float az = (float(c.y) + 0.5) * size + (shareOf(mixOf(seed, c.x, c.y, 3)) - 0.5) * free;
            float ox = x - ax;
            float oz = z - az;
            float away = sqrt(ox * ox + oz * oz);
            float lobe = radius * 0.6;
            float rim = radius * (1.0 + 0.18 * gradientNoise(x / lobe, z / lobe, mixOf(seed, c.x, c.y, 4)));
            best = max(best, rim - away);
        }
    }
    return best;
}

// How far down the wall has come `inside` metres in from the rim (Cut::wall_at).
float chasmWall(uint* program, uint p, float inside)
{
    if (inside <= 0.0)
    {
        return 0.0;
    }
    float wall = asfloat(program[p + 7]);
    float ledges = asfloat(program[p + 8]);
    if (ledges <= 0.0)
    {
        return inside * wall;
    }
    float drop = ledges / wall;
    float shelf = ledges * 0.4;
    float period = drop + shelf;
    float steps = floor(inside / period);
    float into = inside - steps * period;
    return steps * ledges + min(into * wall, ledges);
}

// A Chasms node at the place (x, z) (nodes/chasms.rs, Sunk), with its mask: how far down the ground is cut (what 0),
// or how far down its floor lies there (1).
float chasmSunk(uint* program, uint p, float x, float z, float mask)
{
    float often = asfloat(program[p + 6]);
    float kept = smoothOf((mask - 0.3) / 0.4);
    if (kept <= 0.0 || often <= 0.0)
    {
        return 0.0;
    }
    float size = asfloat(program[p + 1]);
    float d0 = asfloat(program[p + 4]);
    float d1 = asfloat(program[p + 5]);
    float floorHills = asfloat(program[p + 9]);
    uint seed = program[p + 10];
    float deep = 0.5 + 0.5 * gradientNoise(x / (size * 0.6), z / (size * 0.6), seed + 0x26u);
    float depth = d0 + (d1 - d0) * clamp(deep, 0.0, 1.0);
    float hills = floorHills * (0.5 + 0.5 * gradientNoise(x / 60.0, z / 60.0, seed + 0x27u));
    depth = max(depth - hills, 1.0) * kept;
    if (program[p + 11] == 1u)
    {
        return depth;
    }
    uint kind = program[p];
    float inside = kind == 0u ? chasmRift(program, p, x, z)
        : (kind == 1u ? chasmSinkhole(program, p, x, z) : max(chasmRift(program, p, x, z), chasmSinkhole(program, p, x, z)));
    return min(chasmWall(program, p, inside), depth);
}

struct Generated
{
    float height;
    float warmth;
    float wetness;
    float rock;
    // The biome the generator's Biome nodes lay there, by its place among them: -1 for none, LAID_BY_CLIMATE where
    // they lay none and the climate chooses.
    int laid;
};

// Set on the rock's slot where Biome nodes lay the biomes (BIOMES_IN_ROCK in generate/gpu.rs): the row holds the rock
// mask plus twice the number of the biome laid.
static const uint BIOMES_IN_ROCK = 0x40000000u;
static const int LAID_BY_CLIMATE = -2;

// Whether the rock's slot `rockOut` carries the biome laid.
bool laysBiomes(uint rockOut)
{
    return rockOut != 0xFFFFFFFFu && (rockOut & BIOMES_IN_ROCK) != 0u;
}

// The rock's row as the program left it in `slots`: none past them.
float rockRow(uint rockOut, float slots[GENERATOR_SLOTS])
{
    uint slot = rockOut & ~BIOMES_IN_ROCK;
    return slot < GENERATOR_SLOTS ? slots[slot] : 0.0;
}

// The rock mask and the biome laid from the rock's row `value`, as `packed` says it carries the biome or not.
void rockAndLaid(bool packed, float value, inout Generated made)
{
    if (!packed)
    {
        made.rock = value;
        made.laid = LAID_BY_CLIMATE;
        return;
    }
    float number = floor(value * 0.5);
    made.rock = value - number * 2.0;
    made.laid = int(number) - 1;
}

// An input that names a leaf where it is read, in place of a slot (LEAF_INPUT in generate/gpu.rs): its operation in
// bits 24 to 30, and in the bits under them the place of a carried number, or of a number among `data`, what the
// program's steps read beside their own numbers.
static const uint LEAF_INPUT = 0x80000000u;

float leafInput(uint from, float x, float y, float z, float size, uint* carried, uint* data)
{
    uint op = (from >> 24) & 0x7Fu;
    uint place = from & 0xFFFFFFu;
    if (op == OP_X)
    {
        return x;
    }
    if (op == OP_Z)
    {
        return z;
    }
    if (op == OP_Y)
    {
        return y;
    }
    if (op == OP_SIZE)
    {
        return size;
    }
    if (op == OP_CONSTANT)
    {
        return asfloat(data[place]);
    }
    return asfloat(carried[place]);
}

// Runs the `words` words of `program` at (x, y, z), in metres in the generator's world, into `slots`: for a cell, `y`
// is its middle's height, `size` how large it is and `carried` what its column carries up, as the bits of each.
// `finds` is the table of what the program's nodes found on the CPU (findAt), or nullptr.
void runSteps(uint* program, uint words, uint* data, float x, float y, float z, float size, uint* carried, uint* finds, inout float slots[GENERATOR_SLOTS])
{
    uint at = 0;
    while (at < words)
    {
        uint op = program[at];
        uint count = program[at + 1];
        float a[8];
        for (uint i = 0; i < 8; i++)
        {
            uint from = i < count ? program[at + 2 + i] : 0u;
            a[i] = i >= count ? 0.0 : (from < LEAF_INPUT ? slots[from] : leafInput(from, x, y, z, size, carried, data));
        }
        uint written = program[at + 2 + count];
        uint numbers = program[at + 3 + count];
        uint p = at + 4 + count;
        float value = 0.0;
        switch (op)
        {
        case OP_X:
            value = x;
            break;
        case OP_Z:
            value = z;
            break;
        case OP_COPY:
            value = a[min(program[p], 7u)];
            break;
        case OP_CONSTANT:
            value = asfloat(program[p]);
            break;
        case OP_MATH:
        {
            uint operation = program[p];
            if (operation == 0)
                value = a[0] + a[1];
            else if (operation == 1)
                value = a[0] - a[1];
            else if (operation == 2)
                value = a[0] * a[1];
            else if (operation == 3)
                value = a[0] < a[1] ? a[0] : a[1];
            else if (operation == 4)
                value = a[0] > a[1] ? a[0] : a[1];
            else
                value = a[1] == 0.0 ? 0.0 : a[0] / a[1];
            break;
        }
        case OP_NOISE:
        {
            float size = asfloat(program[p + 1]);
            float n = fractalNoise(program[p], a[0] / size, a[1] / size, program[p + 2], program[p + 3]);
            value = asfloat(program[p + 4]) + n * asfloat(program[p + 5]);
            break;
        }
        case OP_CURVE:
        {
            float low = asfloat(program[p]);
            float span = asfloat(program[p + 1]);
            float along = span == 0.0 ? 0.0 : (a[0] - low) / span;
            value = curveAt(program, p + 2, along, 0.0);
            break;
        }
        case OP_WARP:
        {
            uint axis = program[p];
            float size = asfloat(program[p + 1]);
            float n = fractalNoise(0, a[0] / size, a[1] / size, program[p + 3], program[p + 4]);
            value = a[min(axis, 1u)] + signedOf(n) * asfloat(program[p + 2]);
            break;
        }
        case OP_SHIFT:
            value = a[0] + asfloat(program[p]);
            break;
        case OP_GULLIES:
        {
            Gullied cut;
            cut.strength = asfloat(program[p]);
            cut.spacing = asfloat(program[p + 1]);
            cut.octaves = program[p + 2];
            cut.scale = asfloat(program[p + 3]);
            cut.seaLevel = asfloat(program[p + 4]);
            cut.seed = program[p + 5];
            cut.joined = program[p + 6] != 0;
            value = gulliesCut(cut, a[0], a[1], a[2], float4(a[3], a[4], a[5], a[6]));
            break;
        }
        case OP_CLAMP:
            value = heldBetween(a[0], asfloat(program[p]), asfloat(program[p + 1]), asfloat(program[p + 2]));
            break;
        case OP_BLEND:
            value = a[2] <= 0.0 ? a[0] : (a[2] >= 1.0 ? a[1] : a[0] + (a[1] - a[0]) * a[2]);
            break;
        case OP_TERRACE:
        {
            float step = asfloat(program[p]);
            float riser = asfloat(program[p + 1]);
            float tread = (1.0 - riser) * 0.5;
            float steps = a[0] / step;
            float whole = floor(steps);
            float past = steps - whole;
            float risen = past <= tread ? 0.0 : (past >= 1.0 - tread ? 1.0 : (past - tread) / riser);
            value = (whole + risen) * step;
            break;
        }
        case OP_HEIGHT_MASK:
        {
            float low = asfloat(program[p]);
            float high = asfloat(program[p + 1]);
            float feather = asfloat(program[p + 2]);
            value = easeBetween(low - feather, low, a[0]) * (1.0 - easeBetween(high, high + feather, a[0]));
            break;
        }
        case OP_CELLS:
            value = cellsRead(program[p], asfloat(program[p + 1]), asfloat(program[p + 2]), program[p + 3], float2(a[0], a[1]));
            break;
        case OP_WARMTH:
        {
            float size = asfloat(program[p]);
            float read = signedOf(fractalNoise(0, a[0] / size, a[1] / size, 3, program[p + 1]));
            float warmth = asfloat(program[p + 2]) + read * asfloat(program[p + 3]);
            float above = a[2] - asfloat(program[p + 5]);
            value = warmth - asfloat(program[p + 4]) * max(above, 0.0) / 1000.0;
            break;
        }
        case OP_WETNESS:
        {
            float size = asfloat(program[p]);
            float read = signedOf(fractalNoise(0, a[0] / size, a[1] / size, 3, program[p + 1]));
            value = clamp(asfloat(program[p + 2]) + read * asfloat(program[p + 3]), 0.0, 1.0);
            break;
        }
        case OP_MILD:
            value = 15.0 - 6.5 * a[0] / 1000.0;
            break;
        case OP_LANDMASS:
            value = landHeight(program, p, a[0], a[1]);
            break;
        case OP_FALLOFF:
        {
            float dx = a[0] - asfloat(program[p + 1]);
            float dz = a[1] - asfloat(program[p + 2]);
            float far = program[p] != 0 ? max(abs(dx), abs(dz)) : sqrt(dx * dx + dz * dz);
            float radius = asfloat(program[p + 3]);
            value = 1.0 - easeBetween(radius, radius + asfloat(program[p + 4]), far);
            break;
        }
        case OP_Y:
            value = y;
            break;
        case OP_SIZE:
            value = size;
            break;
        case OP_CARRIED:
            value = asfloat(carried[program[p]]);
            break;
        case OP_UNDER:
            value = a[0] - a[1];
            break;
        case OP_JOIN:
        {
            uint operation = program[p];
            float blend = asfloat(program[p + 1]);
            if (operation == 0)
            {
                value = a[0] > a[1] ? a[0] : a[1];
            }
            else if (operation == 1)
            {
                value = a[0] < -a[1] ? a[0] : -a[1];
            }
            else
            {
                float greater = a[0] > a[1] ? a[0] : a[1];
                float apart = a[0] > a[1] ? a[0] - a[1] : a[1] - a[0];
                float near = apart < blend ? (blend - apart) / blend : 0.0;
                value = greater + near * near * blend * 0.25;
            }
            break;
        }
        case OP_NOISE3D:
        {
            float size3 = asfloat(program[p + 1]);
            float n = fractalNoise3(program[p], float3(a[0], a[1], a[2]) / size3, program[p + 2], program[p + 3]);
            value = asfloat(program[p + 4]) + n * asfloat(program[p + 5]);
            break;
        }
        case OP_STEEP:
        {
            float reach = asfloat(program[p]);
            float along = (a[0] - a[1]) / (2.0 * reach);
            float across = (a[2] - a[3]) / (2.0 * reach);
            float climb = sqrt(along * along + across * across);
            float t = clamp((climb - 0.55) / (1.0 - 0.55), 0.0, 1.0);
            value = t * t * (3.0 - 2.0 * t);
            break;
        }
        case OP_PUSH:
        {
            float amount = asfloat(program[p]);
            float noiseSize = asfloat(program[p + 1]);
            uint octaves = program[p + 2];
            uint seed = program[p + 3];
            float ground = a[0];
            float mask = a[1];
            float cell = a[5];
            value = ground;
            float beyond = amount + 3.0 * cell;
            if (!(mask <= 0.0 || isnan(mask) || ground >= beyond || ground <= -beyond))
            {
                float sum = 0.0;
                float total = 0.0;
                float strength = 1.0;
                float size3 = noiseSize;
                for (uint octave = 0; octave < octaves; octave++)
                {
                    float held = cell > 0.0 ? clamp((size3 / cell - 2.0) * 0.5, 0.0, 1.0) : 1.0;
                    if (held > 0.0)
                    {
                        sum += gradientNoise3(a[2] / size3, a[3] / size3, a[4] / size3, seed + octave * 0x632BE5ABu) * strength * held;
                    }
                    total += strength;
                    strength *= 0.5;
                    size3 *= 0.5;
                }
                float n = clamp(sum / total, -1.0, 1.0);
                value = ground + n * amount * clamp(mask, 0.0, 1.0);
            }
            break;
        }
        case OP_TUNNELS:
        {
            float t = asfloat(program[p]);
            float width = asfloat(program[p + 1]);
            float under = a[0] - asfloat(program[p + 2]);
            if (under <= -a[4])
            {
                value = under;
                break;
            }
            float3 q = float3(a[1], a[2], a[3]) / t;
            float apart = abs(gradientNoise3(q.x, q.y, q.z, program[p + 3])) + abs(gradientNoise3(q.x, q.y, q.z, program[p + 4]));
            float inside = -((apart - width) * t * 0.5);
            value = inside < under ? inside : under;
            break;
        }
        case OP_CHAMBERS:
        {
            float c = asfloat(program[p]);
            float level = asfloat(program[p + 1]);
            float under = a[0] - asfloat(program[p + 2]);
            if (under <= -a[4])
            {
                value = under;
                break;
            }
            float high = gradientNoise3(a[1] / c, a[2] / (c * 0.6), a[3] / c, program[p + 3]);
            float inside = -((level - high) * c * 0.5);
            value = inside < under ? inside : under;
            break;
        }
        case OP_SMOOTH_RING:
            value = (a[0] + a[1] + a[2] + a[3]) * 2.0 + (a[4] + a[5] + a[6] + a[7]);
            break;
        case OP_SMOOTHED:
            value = (a[0] * 4.0 + a[1]) / 16.0;
            break;
        case OP_PEAKS:
            value = peaksAt(program, p, a[0], a[1]);
            break;
        case OP_WINDING:
            value = windingAt(asfloat(program[p]), program[p + 1], a[0], a[1]);
            break;
        case OP_PLATEAUS:
            value = plateausAt(program, p, a[0], a[1], a[2], a[3]);
            break;
        case OP_EDGE:
            value = edgeAt(program, p, a[0], a[1], a[2]);
            break;
        case OP_EDGE_INSIDE:
            value = 1.0 - edgePast(program, p, a[0], a[1]);
            break;
        case OP_PAINTED:
            value = paintedAt(data + program[p], program[p + 1] != 0u, asfloat(program[p + 2]), a[0], a[1]);
            break;
        case OP_SPIRE_OVER:
            value = spireOver(program, p, finds, a[0], a[1]);
            break;
        case OP_TOWERED:
            value = spireTowered(program, p, finds, a[0], a[1], a[2], a[3], a[4], a[5]);
            break;
        case OP_ARCH_OVER:
            value = archOver(program, p, finds, a[0], a[1]);
            break;
        case OP_BRIDGED:
            value = archBridged(program, p, finds, a[0], a[1], a[2], a[3], float4(a[4], a[5], a[6], a[7]));
            break;
        case OP_ISLAND_OVER:
            value = islandOver(program, p, finds, a[0], a[1]);
            break;
        case OP_RAISED:
            value = islandRaised(program, p, finds, a[0], a[1], a[2], a[3], a[4], a[5]);
            break;
        case OP_FIN_OVER:
            value = finOver(program, p, finds, a[0], a[1]);
            break;
        case OP_BLADED:
            value = finBladed(program, p, finds, a[0], a[1], a[2], a[3], a[4], a[5]);
            break;
        case OP_ROOF_OVER:
            value = roofOver(program, p, a[0], a[1], a[2], a[3], a[4]);
            break;
        case OP_ROOFED:
            value = roofed(program, p, a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]);
            break;
        case OP_CHASM:
            value = chasmSunk(program, p, a[0], a[1], a[2]);
            break;
        case OP_CHASM_PART:
        {
            bool onFloor = a[0] > 0.5 && a[0] >= a[1] - 0.5;
            bool wanted = program[p] != 0u ? onFloor : (a[0] > 0.5 && !onFloor);
            value = wanted ? 1.0 : 0.0;
            break;
        }
        default:
            break;
        }
        slots[min(written, GENERATOR_SLOTS - 1)] = value;
        at = p + numbers;
    }
}

// Runs the `words` words of `program` at (x, z), in metres in the generator's world; `outs` are the slots of its
// height, warmth, wetness and rock (rock past the slots for none), `finds` what its nodes found on the CPU.
Generated runGenerator(uint* program, uint words, uint4 outs, uint* finds, float x, float z)
{
    float slots[GENERATOR_SLOTS];
    for (uint s = 0; s < GENERATOR_SLOTS; s++)
    {
        slots[s] = 0.0;
    }
    runSteps(program, words, program + words, x, 0.0, z, 0.0, program, finds, slots);
    Generated made;
    made.height = slots[min(outs.x, GENERATOR_SLOTS - 1)];
    made.warmth = slots[min(outs.y, GENERATOR_SLOTS - 1)];
    made.wetness = slots[min(outs.z, GENERATOR_SLOTS - 1)];
    rockAndLaid(laysBiomes(outs.w), rockRow(outs.w, slots), made);
    return made;
}
