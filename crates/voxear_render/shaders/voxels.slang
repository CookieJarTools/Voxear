// Voxel Volumes (src/voxel_volume.rs): voxels a few centimetres across, kept as sparse bricks and drawn by walking
// each pixel's ray through them, with no meshes. A volume keeps three levels (src/voxel_volume/bricks.rs):
//
// - a sector is 8x8x8 bricks, 64 voxels a side: 512 bits for its bricks, 16-bit counts of the bits before each pair
//   of words, and where its bricks start, which follow one another in the order of its bits;
// - a brick is 8x8x8 voxels: 512 bits for its voxels, 64 for its 2x2x2 groups, where its materials start, and its
//   average colour;
// - a material is a byte a solid voxel, in the order of its brick's bits: a place in the volume's palette.
//
// The walk steps over a whole empty sector, a whole empty brick, an empty group or an empty voxel at a time. Where
// a voxel is under half a pixel it stops at the groups, and under an eighth at whole bricks in their average
// colour; a ray that has taken many steps goes coarser the same way. A brick of leaves or grass that sways in the
// wind is walked whole with the ray moved back by its sway (voxelSwayedBrick); one with a print's foliage in it once
// for each step of sway its voxels move at (voxelPrintSwayedBrick).
//
// The passes, as blocks have them: a coarse pass first walks one ray every COARSE_STEP pixels against whole
// bricks, so every pixel's ray starts near what it meets (voxelCoarse); the depth pass writes the frame's depth and
// each pixel's normal and roughness (voxelDepth); the opaque pass lights each pixel as the engine lights any surface,
// with the sun's shadows of everything else, the voxels' own shadow traced through them, the lamps, the sky's light
// and the GI, then hazes it (voxelOpaque). Both draw a triangle over the screen and write their own depth.

#include "shading.slang"
#include "wind.slang"

static const uint VOXEL_SECTOR_WORDS = 25;
static const uint VOXEL_ENTRY_WORDS = 53;
static const uint VOXEL_BRICK_WORDS = 20;
static const uint VOXEL_EMPTY = 0xFFFFFFFFu;
// How many pages of 64 bricks each slot of an endless volume's window may have (SLOT_PAGES in voxel_world.slang).
static const uint VOXEL_SLOT_PAGES = 68;
static const int VOXEL_MOST_STEPS = 1024;
// How much coarser a walk's footprint grows each step it has taken, as a share of the pixel's own: a long walk far off
// stops at groups and bricks sooner, while voxels near the camera, whose pixels are a small part of one, are met whole
// however many steps it took to reach them. Grown by a set amount a step, a ray over a heap a few metres off took the
// heap's far top in groups.
static const float VOXEL_STEP_COARSENING = 0.01;
// How much sooner a brick of leaves is walked as groups than other bricks: as soon as the rest were before groups
// waited until they were under 3/4 of a pixel (LOD_SCALE in src/voxel_volume.rs, 2 then, 0.75 now).
static const float VOXEL_LEAVES_COARSER = 2.0 / 0.75;
// A brick of leaves, marked over its average colour (src/voxel_volume/bricks.rs): its groups are loosely filled as its
// voxels are, and a group of it takes the colour of a voxel of its own.
static const uint VOXEL_LEAFY = 1u << 24;
// What moves a brick in the wind, in two bits over that: nothing; its grass and flowers, leant from the brick's foot;
// its leaves, the whole brick swaying; or a print's foliage, each voxel as far as its place's step of sway says, the
// rest of the brick still.
static const uint VOXEL_SWAY_SHIFT = 25u;
static const uint VOXEL_SWAY_GRASS = 1u;
static const uint VOXEL_SWAY_LEAVES = 2u;
static const uint VOXEL_SWAY_PRINT = 3u;
// A print's foliage: how many steps of sway it moves at to a sway of 1, which moves it as far as leaves; and how far a
// push of 1 moves it there, in voxels (voxel_volume::print::SWAY_LEVELS and MOST_SWAY).
static const float VOXEL_SWAY_STEPS = 4.0;
static const float VOXEL_PRINT_PUSH = 2.5;
// How far leaves sway at strength 1, and how far the tip of a brick of grass leans for each voxel up, in voxels; and
// the most either moves.
static const float VOXEL_LEAF_SWAY = 1.2;
static const float VOXEL_GRASS_LEAN = 0.2;
static const float VOXEL_SWAY_MOST = 2.0;
// How far a voxel's shadow is traced towards the sun, in metres: from the ground past the top of a tree 90 m tall
// with the sun a third of the way up the sky, so a tall tree's crown isn't cut off where the walk ends.
static const float VOXEL_SHADOW_REACH = 160.0;
// How far out from its surface a voxel's shadow ray is walked voxel by voxel before it goes by the pixel's size, in
// metres, and the furthest along the ray that takes. Taken in groups or bricks from the start, a low sun's ray leaving
// a wall or the ground at a shallow angle meets the surface's own relief, its sills and balconies, grown to groups, and
// a lit face far off is shaded where it is lit near by.
static const float VOXEL_SHADOW_FINE = 1.5;
static const float VOXEL_SHADOW_FINE_MOST = 12.0;
// Light through foliage, as it is scattered on through leaves and grass: how much of it a voxel of foliage lets on,
// and how many such voxels a walk passes before it takes the light as gone.
static const float VOXEL_FOLIAGE_PASSES = 0.6;
static const float VOXEL_FOLIAGE_MOST = 10.0;
// Foliage takes it near the camera only, all of it to the first distance and none past the second, grass and flowers
// nearer than leaves: far off, coarser rings hold grass in bricks with the ground, as nothing to tell it by, and
// their leaves, voxels as large as a few of full detail's together, fill a crown more densely than its loose leaves;
// so a meadow and a wood keep one tone out to the rings and over their edges.
static const float VOXEL_GRASS_THROUGH_NEAR = 12.0;
static const float VOXEL_GRASS_THROUGH_FAR = 24.0;
static const float VOXEL_LEAVES_THROUGH_NEAR = 32.0;
static const float VOXEL_LEAVES_THROUGH_FAR = 64.0;

// Where one ring of an endless volume meets the next, each pixel takes the one or the other across a band, the
// further out the more of them the coarser ring, a pixel's own share moved on each frame: so the two blend into each
// other over the band, as the anti-aliasing evens it out, with no line where they meet. How wide the band is, in the
// finer ring's voxels: just under a column of the coarser ring, the most of it that ring makes inside its hole.
static const float VOXEL_RING_BAND = 112.0;

// How far out from a ring's voxel its sun shadow ray starts, in its voxels: past one step of its ground (voxelShadowStart).
static const float VOXEL_RING_SHADOW_LIFT = 1.02;

// A walk's footprint, in voxels, that takes every brick as solid, glass and all: the coarse rays'.
static const float VOXEL_BRICKS_SOLID = 1e6;

// How much coarser a lamp's shadow ray walks for each metre it goes, in metres of footprint.
static const float VOXEL_LAMP_COARSENING = 0.06;
// How brightly a voxel glowing at its brightest shines, times its colour.
static const float VOXEL_GLOW_SHINE = 4.0;

struct VoxelHit
{
    // How far along the ray, in metres, and in which volume.
    float metres;
    uint volume;
    float t;
    int axis;
    int3 cell;
    int brick;
    uint level;
    int steps;
    // The first see-through voxel the ray passed through on its way, as glass is: how far along it, as `t` is (-1 for
    // none) and in metres, its side, its volume and its colour's palette word.
    float glassT;
    float glassMetres;
    int glassAxis;
    uint glassVolume;
    uint glassColour;
    // How many voxels of foliage a walk through foliage passed (voxelTrace's `throughFoliage`).
    float foliage;
    // Where a walk started inside glass left it, as `t` is, and in metres from voxelsTrace (-1 where it didn't).
    float glassOut;
};

// A brick with a voxel that glows, and one with a voxel that is see-through, marked in the lowest bits of its average
// red and green (src/voxel_volume/bricks.rs, voxel_world.slang).
static const uint VOXEL_GLOWS = 1u << 0;
static const uint VOXEL_SEE_THROUGH = 1u << 8;
// And one with water of voxels, in its average blue's (voxel_world.slang).
static const uint VOXEL_WET = 1u << 16;
// Where a palette's kinds start after its colours, a byte a place (PALETTE_KINDS in src/voxel_volume.rs).
static const uint VOXEL_PALETTE_KINDS = 4224u;
// And after the kinds, each colour's finish, a byte each (src/voxel_volume/finish.rs).
static const uint VOXEL_PALETTE_FINISHES = 5280u;
// And after the finishes, where any colour sways, the most steps of sway any moves at, then each colour's sway byte:
// VOXEL_FOLIAGE_PLACE over the step it moves at for a print's foliage, else 0 (PALETTE_SWAYS in
// src/voxel_volume/endless.rs). Read only in a brick of a print's foliage.
static const uint VOXEL_PALETTE_SWAYS = 6336u;
static const uint VOXEL_FOLIAGE_PLACE = 0x80u;

// How a voxel's kind, in the top byte of a colour as the glass pass keeps it, says it is see-through, from 0 for
// solid to 15, and how bright it glows, 0 to 15 (voxel_volume::kind_byte).
uint2 voxelKind(uint packed)
{
    return uint2((packed >> 24) & 15u, packed >> 28);
}

bool voxelBit(uint* words, uint index)
{
    return ((words[index >> 5] >> (index & 31u)) & 1u) != 0u;
}

uint* voxelSector(VoxelVolume volume, int3 s)
{
    if (volume.windowed == 0u)
    {
        return volume.sectors + uint((s.y * volume.sectorCount.z + s.z) * volume.sectorCount.x + s.x) * VOXEL_SECTOR_WORDS;
    }
    // An endless volume's sectors are kept by where they are in the world, wrapping round its window and, up its
    // columns, round the band of layers each keeps. Each slot keeps a word a layer: where among the bricks' words the
    // entry of the sector it holds is, kept in its column's own pages, or VOXEL_EMPTY where that sector holds nothing.
    // The entry says which sector it is, then holds it as a volume's sector is held.
    int3 world = volume.windowSector + s;
    int w = volume.sectorCount.x;
    // Wrapped as the CPU wraps it (rem_euclid), from whole numbers made positive first: a remainder of a negative
    // number is not taken the same way everywhere.
    uint2 slot = uint2(uint(world.x + w * 65536), uint(world.z + w * 65536)) % uint(w);
    uint layer = uint(world.y) % volume.layers;
    uint at = volume.sectors[(layer * uint(w) + slot.y) * uint(w) + slot.x];
    if (at == VOXEL_EMPTY)
    {
        return volume.emptySector;
    }
    uint* entry = volume.bricks + at;
    if (int(entry[0]) != world.x || int(entry[1]) != world.y || int(entry[2]) != world.z)
    {
        return volume.emptySector;
    }
    return entry + 3;
}

int voxelBrickIn(VoxelVolume volume, uint* sector, int3 b);

// Whether the two bricks each way round brick cell `l` of a sector (from 0 to 7 each way), `sector` its words, are
// all empty: a 2x2x2 block of its bricks, which the walk passes over whole.
bool voxelBricksOpen(uint* sector, int3 l)
{
    int3 k = l >> 1;
    uint mask = 0x0303u << uint(2 * k.x + 16 * (k.y & 1));
    uint word = uint((k.y >> 1) + 4 * k.z);
    return ((sector[word] | sector[word + 2u]) & mask) == 0u;
}

// Whether the 4x4x4 voxels round voxel `l` of a brick, `bits` its words, are all empty: an eighth of the brick, its
// groups' bits read at once.
bool voxelOctantOpen(uint* bits, int3 l)
{
    int3 o = l >> 2;
    return (bits[16 + o.z] & (0x330033u << uint(2 * o.x + 8 * o.y))) == 0u;
}

// The brick at brick cell `b`: its number, -1 for none, -2 outside the volume.
int voxelBrickAt(VoxelVolume volume, int3 b)
{
    int3 s = b >> 3;
    if (any(s < 0) || any(s >= volume.sectorCount))
    {
        return -2;
    }
    return voxelBrickIn(volume, voxelSector(volume, s), b);
}

// The brick at brick cell `b` of `sector`, the volume's sector it is in: its number, -1 for none.
int voxelBrickIn(VoxelVolume volume, uint* sector, int3 b)
{
    if (sector[24] == VOXEL_EMPTY)
    {
        return -1;
    }
    int3 l = b & 7;
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    uint word = sector[index >> 5];
    uint bit = index & 31u;
    if (((word >> bit) & 1u) == 0u)
    {
        return -1;
    }
    uint below = (1u << bit) - 1u;
    uint pair = (index >> 5) & 1u;
    if (volume.windowed == 0u)
    {
        uint before = (sector[16 + (index >> 6)] >> (pair * 16u)) & 0xFFFFu;
        return int(sector[24] + before + countbits(word & below));
    }
    // An endless volume's sector names its slot and where its bricks start among the slot's, which are kept in pages
    // of the shared room (src/voxel_volume/endless.rs). A brick that is a tree's alone is its plant's, at the start
    // of the room: the slot names it, a word a brick, after its own bricks.
    uint slot = sector[24] >> 12;
    uint trees = sector[25 + (index >> 5)];
    uint at;
    if (((trees >> bit) & 1u) != 0u)
    {
        uint name = sector[49] + ((sector[41 + (index >> 6)] >> (pair * 16u)) & 0xFFFFu) + countbits(trees & below);
        at = name / VOXEL_BRICK_WORDS;
        uint brick = volume.pages[slot * VOXEL_SLOT_PAGES + (at >> 6)] * 64u + (at & 63u);
        return int(volume.bricks[brick * VOXEL_BRICK_WORDS + name % VOXEL_BRICK_WORDS]);
    }
    at = (sector[24] & 0xFFFu) + ((sector[16 + (index >> 6)] >> (pair * 16u)) & 0xFFFFu) + countbits(word & ~trees & below);
    return int(volume.pages[slot * VOXEL_SLOT_PAGES + (at >> 6)] * 64u + (at & 63u));
}

// The palette place of a brick's voxel's material: below 128 a place every brick shares, above it a place in the bank
// the brick keeps over its average colour (src/voxel_volume/endless.rs), the first bank the palette's places 128 to 255.
uint voxelPlace(uint* bits, uint material)
{
    return material < 128u ? material : material + (bits[19] >> 27) * 128u;
}

// The palette place of the voxel at `l` in a brick, `bits` its words.
uint voxelPlaceAt(VoxelVolume volume, uint* bits, int3 l)
{
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    uint before = countbits(bits[index >> 5] & ((1u << (index & 31u)) - 1u));
    for (uint k = 0; k < (index >> 5); k++)
    {
        before += countbits(bits[k]);
    }
    uint at = bits[18] + before;
    return voxelPlace(bits, (volume.materials[at >> 2] >> ((at & 3u) * 8u)) & 255u);
}

// The colour of the voxel at `l` in a brick, `bits` its words, as sRGB in its low three bytes.
uint voxelPaletteAt(VoxelVolume volume, uint* bits, int3 l)
{
    return volume.palette[voxelPlaceAt(volume, bits, l)];
}

// How a palette place's colour shines (src/voxel_volume/finish.rs): 0 for matte; else how smooth in its high four bits
// and how much it reflects in its low four.
uint voxelPlaceFinish(VoxelVolume volume, uint place)
{
    return (volume.palette[VOXEL_PALETTE_FINISHES + (place >> 2)] >> ((place & 3u) * 8u)) & 255u;
}

// The finish of what `hit` met: its voxel's, or at a coarser level the first voxel's of the group of two each way it
// met, matte where that has none.
uint voxelFinishOf(VoxelVolume volume, VoxelHit hit)
{
    if (volume.shines == 0.0 || hit.brick < 0)
    {
        return 0u;
    }
    uint* bits = volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS;
    int3 l = hit.cell & 7;
    if (hit.level != 0u)
    {
        int3 g = l & ~1;
        for (uint k = 0; k < 8; k++)
        {
            l = g + int3(int(k & 1u), int((k >> 1) & 1u), int(k >> 2));
            if (voxelBit(bits, uint(l.x + 8 * (l.y + 8 * l.z))))
            {
                return voxelPlaceFinish(volume, voxelPlaceAt(volume, bits, l));
            }
        }
        return 0u;
    }
    return voxelPlaceFinish(volume, voxelPlaceAt(volume, bits, l));
}

// A finish's roughness and how much it reflects, from 0 to 1: rough and reflecting nothing for matte.
float2 voxelFinishLook(uint finish)
{
    return float2(1.0 - float(finish >> 4) / 15.0, float(finish & 15u) / 15.0);
}

// The kind of a palette place's colour: how see-through in its low four bits, how bright it glows in its high four.
uint voxelPlaceKind(VoxelVolume volume, uint place)
{
    return (volume.palette[VOXEL_PALETTE_KINDS + (place >> 2)] >> ((place & 3u) * 8u)) & 255u;
}

// A palette place's sway byte (VOXEL_PALETTE_SWAYS): for a print's foliage, VOXEL_FOLIAGE_PLACE over the step it
// moves at; else 0.
uint voxelPlaceSway(VoxelVolume volume, uint place)
{
    return (volume.palette[VOXEL_PALETTE_SWAYS + 1u + (place >> 2)] >> ((place & 3u) * 8u)) & 255u;
}

// Whether the voxel at `l` in a brick, `bits` its words, is foliage, swaying or not: in a brick of leaves or grass,
// any; in one with a print's foliage, one whose colour is that foliage. Taken as foliage where the voxel is not set,
// as at a group's corner.
bool voxelFoliageVoxel(VoxelVolume volume, uint* bits, int3 l)
{
    if (((bits[19] >> VOXEL_SWAY_SHIFT) & 3u) != VOXEL_SWAY_PRINT || !voxelBit(bits, uint(l.x + 8 * (l.y + 8 * l.z))))
    {
        return true;
    }
    return (voxelPlaceSway(volume, voxelPlaceAt(volume, bits, l)) & VOXEL_FOLIAGE_PLACE) != 0u;
}

bool voxelSolid(VoxelVolume volume, int3 cell)
{
    int brick = voxelBrickAt(volume, cell >> 3);
    if (brick < 0)
    {
        return false;
    }
    int3 l = cell & 7;
    return voxelBit(volume.bricks + uint(brick) * VOXEL_BRICK_WORDS, uint(l.x + 8 * (l.y + 8 * l.z)));
}

// How the wind moves the brick at brick cell `b` of a volume at `time`, whose voxels sway as `kind` says: how far its
// leaves are moved, and how far its grass leans across for each voxel up from the brick's foot, in voxels. Downwind as
// hard as the wind and the gust over it blow, to and fro and across at a pace that drifts slowly over the ground, so a
// crown stirs while a gust still crosses it whole, as block leaves sway (blockSway), and neighbouring bricks move
// nearly alike. As far as the game's foliage bends (Wind.bend). A print's foliage is moved as leaves are, as far as
// its voxels moving at a sway of 1 go, and parts round what pushes through it too.
void voxelSwayOf(VoxelVolume volume, int3 b, uint kind, float time, out float3 moved, out float2 lean)
{
    moved = 0.0;
    lean = 0.0;
    Frame* frame = push.frame;
    Wind wind = frame->wind;
    if (kind == 0u || wind.bend <= 0.0 || (wind.strength <= 0.0 && kind != VOXEL_SWAY_PRINT))
    {
        return;
    }
    float3 at = volume.corner + voxelOutOf(volume, (float3(b * 8) + 4.0) * volume.voxel);
    float3 world = levelPosition(frame, at, 4096.0);
    float3 swayed = 0.0;
    float stir = 0.4 + 0.6 * saturate(wind.turbulence);
    float phase = windNoise(world.xz * 0.3 + world.y * 0.2) * 6.2831853;
    float blow = 0.0;
    if (wind.strength > 0.0)
    {
        // The gust over it drifting downwind, as windPush's, in one noise; and its pace, drifting slowly over the ground.
        float2 drift = world.xz / wind.gustSize - wind.direction * (time * wind.gustSpeed / wind.gustSize);
        blow = clamp(wind.strength * (1.0 + wind.gusts * (windNoise(drift) * 2.0 - 0.6)), 0.0, 2.0);
        float to = sin(time * 2.1 + phase) * 0.6 + sin(time * 3.7 + phase * 1.7) * 0.4;
        float side = sin(time * 2.9 + phase * 2.3);
        float3 along = float3(wind.direction.x, 0.0, wind.direction.y);
        float3 across = float3(-wind.direction.y, 0.0, wind.direction.x);
        swayed = (along * (0.5 + 0.5 * to * stir) + across * (side * 0.45 * stir)) * (blow * wind.bend);
    }
    if (kind == VOXEL_SWAY_GRASS)
    {
        lean = swayed.xz * VOXEL_GRASS_LEAN;
        float far = length(lean) * 8.0;
        lean *= far > VOXEL_SWAY_MOST ? VOXEL_SWAY_MOST / far : 1.0;
        return;
    }
    swayed.y += sin(time * 3.3 + phase * 1.3) * 0.3 * stir * blow * wind.bend;
    moved = swayed * VOXEL_LEAF_SWAY;
    if (kind == VOXEL_SWAY_PRINT)
    {
        // Away from what passes through it at its height, in the world's voxels.
        float2 pushed = foliagePush(frame, at) * (VOXEL_PRINT_PUSH * wind.bend);
        moved += voxelInto(volume, float3(pushed.x, 0.0, pushed.y));
    }
    float far = length(moved);
    moved *= far > VOXEL_SWAY_MOST ? VOXEL_SWAY_MOST / far : 1.0;
}

// The first voxel (or 2x2x2 group, `level` 1) the ray from `o` along `d` meets from `t` on in the brick at brick cell
// `b`, whose voxels the wind has moved by `moved` and leant by `lean` (voxelSwayOf): walked in the brick's voxels as
// they stand, the ray moved back and its lean undone, which keeps it straight, so `t` is the ray's own. Voxels moved
// out of the brick are found as far as the ray goes in it (a print's from where the ray meets them); a voxel moved
// into it from a brick beside it is not. With
// `onlyStep` 0 or more, of a brick of a print's foliage, it meets only the voxels moving at that step of sway, 0 for those
// that keep still; and none from `until` on. `print` for a brick of a print's foliage, walked whole.
bool voxelSwayedBrick(VoxelVolume volume, uint* bits, int3 b, float3 o, float3 d, float t, int axisIn, float3 moved, float2 lean, uint level, inout VoxelHit hit, int onlyStep = -1, float until = 1e30, bool print = false)
{
    float3 so = o - moved - float3(b * 8);
    so.xz -= lean * so.y;
    float3 sd = d;
    sd.xz -= lean * d.y;
    sd = select(abs(sd) < 1e-7, select(sd < 0.0, -1e-7, 1e-7), sd);
    float3 inv = 1.0 / sd;
    float3 a0 = -so * inv;
    float3 a1 = (8.0 - so) * inv;
    float3 tn = min(a0, a1);
    float3 tf = max(a0, a1);
    float enter = max(max(tn.x, tn.y), tn.z);
    float exit = min(min(tf.x, tf.y), tf.z);
    // A ray through the brick that misses its voxels where they have moved to runs along one of its sides, in the gap
    // they moved away from, which a brick beside fills: it meets the voxels on that side, as if drawn out over the gap.
    // Else a ray along a brick's side, as from a camera on it, goes through every crown it passes.
    if (enter >= exit)
    {
        float3 b0 = (-moved - so) * inv;
        float3 b1 = (8.0 - moved - so) * inv;
        tn = min(b0, b1);
        tf = max(b0, b1);
        enter = max(max(tn.x, tn.y), tn.z);
        exit = min(min(tf.x, tf.y), tf.z);
    }
    // A print's foliage is solid: a voxel of it moved out towards the ray is met where the ray meets it, before the
    // brick, not taken from inside it with the brick's side as its face. Moved at most VOXEL_SWAY_MOST, it is never
    // met more than a few voxels before.
    bool early = (onlyStep >= 0 || print) && enter < t && enter > max(t - 4.0, 0.0);
    int axis = enter > t || early ? (tn.x >= tn.y && tn.x >= tn.z ? 0 : (tn.y >= tn.z ? 1 : 2)) : axisIn;
    float at = early ? enter : max(enter, t);
    int size = level == 1u ? 2 : 1;
    int3 up = int3(sd > 0.0);
    exit = min(exit, until);
    for (int k = 0; k < 26 && at < exit; k++)
    {
        // Going back along an axis it lies exactly on a side of, it is in the voxel below the side, as in voxelTrace:
        // else a ray along a brick's side, from a camera on it, stays where it is and passes the brick.
        float3 p = so + sd * min(at + 0.001, exit);
        int3 q = clamp(int3(select(sd < 0.0, ceil(p) - 1.0, floor(p))), int3(0), int3(7));
        bool solid = level == 1u ? voxelBit(bits + 16, uint((q.x >> 1) + 4 * ((q.y >> 1) + 4 * (q.z >> 1))))
                                 : voxelBit(bits, uint(q.x + 8 * (q.y + 8 * q.z)));
        if (solid && onlyStep >= 0)
        {
            uint sway = voxelPlaceSway(volume, voxelPlaceAt(volume, bits, q));
            solid = int((sway & VOXEL_FOLIAGE_PLACE) != 0u ? sway & 0x7Fu : 0u) == onlyStep;
        }
        if (solid)
        {
            hit.t = at;
            hit.axis = axis;
            hit.cell = b * 8 + q;
            hit.level = level;
            return true;
        }
        float3 edge = float3((q & ~(size - 1)) + up * size);
        // An edge behind the ray, outside the voxels in the gap beside them, is never crossed.
        float3 te = select((edge - so) * inv > at, (edge - so) * inv, 1e30);
        axis = te.x < te.y && te.x < te.z ? 0 : (te.y < te.z ? 1 : 2);
        at = max(te[axis], at);
    }
    return false;
}

// The steps of sway the voxels of a brick of a print's foliage move at, a bit each, 0 for those that keep still: kept
// in the two bytes after its materials (PRINT_STEP_BYTES in voxel_world.slang).
uint voxelPrintSteps(VoxelVolume volume, uint* bits)
{
    uint count = 0;
    for (uint w = 0; w < 16; w++)
    {
        count += countbits(bits[w]);
    }
    uint at = bits[18] + count;
    uint low = (volume.materials[at >> 2] >> ((at & 3u) * 8u)) & 255u;
    uint high = (volume.materials[(at + 1u) >> 2] >> (((at + 1u) & 3u) * 8u)) & 255u;
    return low | (high << 8);
}

// The first voxel (or 2x2x2 group, `level` 1) the ray from `o` along `d` meets from `t` on in the brick at brick cell
// `b` that holds a print's foliage, the wind moving its voxels at a sway of 1 by `moved` (voxelSwayOf): walked once
// for each step of sway its voxels move at, meeting the voxels moving at it where they have moved to, and the nearest
// kept. A brick all of one step is walked once, as a volume's leaves are. Its groups, which hold its still voxels and
// its foliage alike, are walked once, moved as far as its furthest step, where most of a print's foliage is.
bool voxelPrintSwayedBrick(VoxelVolume volume, uint* bits, int3 b, float3 o, float3 d, float t, int axisIn, float3 moved, uint level, inout VoxelHit hit)
{
    uint steps = voxelPrintSteps(volume, bits);
    if (level == 1u || countbits(steps) == 1u)
    {
        float furthest = float(firstbithigh(max(steps, 1u)));
        return voxelSwayedBrick(volume, bits, b, o, d, t, axisIn, moved * (furthest / VOXEL_SWAY_STEPS), 0.0, level, hit, -1, 1e30, true);
    }
    bool found = false;
    VoxelHit nearest = hit;
    for (uint rest = steps; rest != 0u; rest &= rest - 1u)
    {
        uint k = firstbitlow(rest);
        VoxelHit at = hit;
        if (voxelSwayedBrick(volume, bits, b, o, d, t, axisIn, moved * (float(k) / VOXEL_SWAY_STEPS), 0.0, 0u, at, int(k), found ? nearest.t : 1e30))
        {
            nearest = at;
            found = true;
        }
    }
    if (found)
    {
        hit = nearest;
    }
    return found;
}

// The parts of a ray from `o` along `d` (in a ring's voxels) the ring walks, short of `far`: within its outer box, a
// square round the camera, and out of its hole, the box the ring inside it has placed all of, which it passes over.
// `band`, from 0 to 1, is how far into the band where two rings blend the pixel takes the coarser (VOXEL_RING_BAND):
// its outer box and its hole are drawn in by as many metres. As many as two parts, the first from `spans.x` to
// `spans.y` and the second from `spans.z` to `spans.w`, none where the end is not past the start; and for each, the
// axis of the edge it starts on (0 for X, 2 for Z, -1 for none) and where that edge is. A ray from the camera leaves
// the hole once and never comes back; a shadow ray may cross it, walked to it and on from where it leaves it.
struct VoxelSpans
{
    float4 spans;
    int2 axes;
    float2 edges;
};

VoxelSpans voxelRingSpans(float4 outer, float4 hole, float3 o, float3 d, float far, float band)
{
    VoxelSpans s;
    s.spans = float4(0.0, far, 0.0, 0.0);
    s.axes = int2(-1);
    s.edges = float2(0.0);
    if (outer.z <= outer.x && hole.z <= hole.x)
    {
        return s;
    }
    // Drawn as far as the pixel's place across the band: its outer box and its hole drawn in alike, the hole by as
    // many metres in its own voxels, which are twice as large.
    outer += float4(band, band, -band, -band) * VOXEL_RING_BAND * step(outer.x, outer.z);
    hole += float4(band, band, -band, -band) * (0.5 * VOXEL_RING_BAND) * step(hole.x, hole.z);
    float2 inv = 1.0 / select(abs(d.xz) < 1e-7, select(d.xz < 0.0, -1e-7, 1e-7), d.xz);
    if (outer.z > outer.x)
    {
        float2 b0 = (outer.xy - o.xz) * inv;
        float2 b1 = (outer.zw - o.xz) * inv;
        float2 bn = min(b0, b1);
        float2 bf = max(b0, b1);
        s.spans.y = min(far, min(bf.x, bf.y));
        s.spans.x = max(max(bn.x, bn.y), 0.0);
        int across = bn.x > bn.y ? 0 : 1;
        s.axes.x = s.spans.x > 0.0 ? across * 2 : -1;
        s.edges.x = inv[across] > 0.0 ? outer[across] : outer[across + 2];
    }
    if (hole.z > hole.x)
    {
        float2 h0 = (hole.xy - o.xz) * inv;
        float2 h1 = (hole.zw - o.xz) * inv;
        float2 hn = min(h0, h1);
        float2 hf = max(h0, h1);
        float enter = max(hn.x, hn.y);
        float leave = min(hf.x, hf.y);
        if (enter < leave && leave > s.spans.x && enter < s.spans.y)
        {
            s.spans.z = leave;
            s.spans.w = s.spans.y;
            int across = hf.x < hf.y ? 0 : 1;
            s.axes.y = across * 2;
            s.edges.y = inv[across] > 0.0 ? hole[across + 2] : hole[across];
            s.spans.y = min(s.spans.y, enter);
        }
    }
    return s;
}

// The box, in ring `v`'s voxels from where it is drawn from, inside which the rings inside it may draw: the outer box
// of the ring just inside it, drawn in by the pixel's place across the band, `band`; none for a volume that is not a
// ring round another.
float4 voxelRingCover(VoxelVolumes* volumes, uint v, float band, float4 hole)
{
    uint finer = volumes->volumes[v].finer;
    if (finer == 0u)
    {
        return float4(0.0);
    }
    float4 outer = volumes->volumes[finer - 1u].outer;
    if (outer.z <= outer.x)
    {
        return float4(0.0);
    }
    outer += float4(band, band, -band, -band) * VOXEL_RING_BAND;
    // Its voxels are half the size; its window's least sector counted in the ring's voxels from the ring's.
    float scale = volumes->volumes[finer - 1u].voxel / volumes->volumes[v].voxel;
    int2 least = volumes->volumes[finer - 1u].windowSector.xz * 64;
    float2 from = float2(least) * scale - float2(volumes->volumes[v].windowSector.xz * 64);
    float4 cover = outer * scale + from.xyxy;
    hole += float4(band, band, -band, -band) * (0.5 * VOXEL_RING_BAND);
    bool held = hole.z > hole.x && all(hole.xy <= cover.xy + 0.01) && all(hole.zw >= cover.zw - 0.01);
    return held ? float4(0.0) : cover;
}

// Whether a ring inside ring `v` draws at `p` (in ring `v`'s voxels from where it is drawn from): where `p` is in
// that ring's outer box, drawn in by the pixel's place across the band `band`, and that ring has placed the column it is
// in; where it has not, the ring inside that one may have.
bool voxelRingHeld(VoxelVolumes* volumes, uint v, float2 p, float band)
{
    int2 ring = volumes->volumes[v].windowSector.xz * 64;
    int2 cell = ring + int2(floor(p));
    float voxel = volumes->volumes[v].voxel;
    uint finer = volumes->volumes[v].finer;
    for (uint k = 0; k < MAX_VOXEL_VOLUMES && finer != 0u; k++)
    {
        uint f = finer - 1u;
        float4 outer = volumes->volumes[f].outer;
        if (outer.z <= outer.x)
        {
            return false;
        }
        // How many times smaller its voxels are, as a power of two, and its outer box in ring `v`'s voxels.
        int shift = int(round(log2(voxel / volumes->volumes[f].voxel)));
        float scale = 1.0 / float(1 << shift);
        int2 least = volumes->volumes[f].windowSector.xz * 64;
        float4 box = (outer + float4(band, band, -band, -band) * VOXEL_RING_BAND) * scale
            + (float2(least - (ring << shift)) * scale).xyxy;
        // The rings inside go round the camera each within the one round it: out of this one's box, out of theirs.
        if (any(p <= box.xy) || any(p >= box.zw))
        {
            return false;
        }
        int2 column = (cell << shift) >> 6;
        uint w = uint(volumes->volumes[f].sectorCount.x);
        uint2 slot = uint2(column + int(w) * 65536) % w;
        if (all(volumes->volumes[f].held[slot.y * w + slot.x] == column))
        {
            return true;
        }
        finer = volumes->volumes[f].finer;
    }
    return false;
}

// A part of a ray a ring walks, in its voxels along the ray: from `start` to `stop`, and the axis of the edge it starts
// on (0 for X, 2 for Z, -1 for none) and where that edge is.
struct VoxelRun
{
    float start;
    float stop;
    int axis;
    float edge;
    // The edge it stops on, which the next part looks on from.
    int stopAxis;
    float stopEdge;
};

// How far, in ring `v`'s voxels, the walk takes a step through `cover` (voxelRingCover) to look for the columns the
// rings inside it have placed: the columns of the ring two inside it, 16 of its voxels a side.
static const float VOXEL_COVER_STEP = 16.0;

// The first part of the ray from `o` along `d` (in ring `v`'s voxels), between `a` and `end`, that no ring inside it
// draws: passing over each column the rings inside have placed within `cover`, and stopping at the next. `axis` and
// `edge` are the edge `a` is on. None (start at `end`) where it is all theirs. Out of `cover`, which is none once the
// ring inside has placed all its columns, it is all the ring's own.
VoxelRun voxelRingOpen(VoxelVolumes* volumes, uint v, float3 o, float3 d, float a, float end, float band, float4 cover, int axis, float edge)
{
    VoxelRun run;
    run.start = a;
    run.stop = end;
    run.axis = axis;
    run.edge = edge;
    run.stopAxis = -1;
    run.stopEdge = 0.0;
    if (cover.z <= cover.x)
    {
        return run;
    }
    float2 inv = 1.0 / select(abs(d.xz) < 1e-7, select(d.xz < 0.0, -1e-7, 1e-7), d.xz);
    float2 b0 = (cover.xy - o.xz) * inv;
    float2 b1 = (cover.zw - o.xz) * inv;
    float2 bn = min(b0, b1);
    float2 bf = max(b0, b1);
    float into = max(bn.x, bn.y);
    float outOf = min(bf.x, bf.y);
    if (outOf <= into || outOf <= a || into >= end)
    {
        return run;
    }
    int intoAxis = bn.x > bn.y ? 0 : 2;
    int outAxis = bf.x < bf.y ? 0 : 2;
    float t = a;
    run.start = end;
    // Up to the box, all its own.
    if (t < into)
    {
        run.start = t;
        t = into;
        axis = intoAxis;
        edge = inv[intoAxis >> 1] > 0.0 ? cover[intoAxis >> 1] : cover[(intoAxis >> 1) + 2];
    }
    float g = VOXEL_COVER_STEP;
    for (int i = 0; i < 1024 && t < min(end, outOf); i++)
    {
        float2 p = o.xz + d.xz * t;
        // The step it is in, the one ahead where it is on an edge.
        float2 cell = floor(p / g);
        if (axis >= 0)
        {
            float on = edge / g;
            cell[axis >> 1] = d[axis] > 0.0 ? floor(on) : ceil(on) - 1.0;
        }
        float2 past = ((cell + select(d.xz > 0.0, 1.0, 0.0)) * g - o.xz) * inv;
        int nextAxis = past.x < past.y ? 0 : 2;
        float next = min(past.x, past.y);
        float nextEdge = (cell[nextAxis >> 1] + (d[nextAxis] > 0.0 ? 1.0 : 0.0)) * g;
        if (outOf < next)
        {
            next = outOf;
            nextAxis = outAxis;
            nextEdge = inv[outAxis >> 1] > 0.0 ? cover[(outAxis >> 1) + 2] : cover[outAxis >> 1];
        }
        float2 middle = o.xz + d.xz * (0.5 * (t + next));
        bool held = voxelRingHeld(volumes, v, middle, band);
        if (held && run.start < end)
        {
            run.stop = t;
            run.stopAxis = axis;
            run.stopEdge = edge;
            return run;
        }
        if (!held && run.start >= end)
        {
            run.start = t;
            run.axis = axis;
            run.edge = edge;
        }
        t = next;
        axis = nextAxis;
        edge = nextEdge;
    }
    // Past the box, all its own again.
    if (run.start >= end && t < end)
    {
        run.start = t;
        run.axis = axis;
        run.edge = edge;
    }
    run.stop = end;
    return run;
}

// Walks the ray from `o` along `d` (both in the volume's voxels, `o` from its corner) to `tMax` voxels. A voxel is
// `foot0 + t * footScale` voxels to a pixel at distance `t`, which picks the level it stops at. The glass kept is the
// first entered from what isn't glass: a walk `fromGlass`, started inside glass, keeps the next glass past it. A walk
// `throughFoliage` passes through the voxels of bricks of leaves and of grass and flowers, voxel by voxel and as they
// stand unmoved, counting them in `foliage`, and stops past VOXEL_FOLIAGE_MOST of them.
bool voxelTrace(VoxelVolume volume, float3 o, float3 d, float tMax, float foot0, float footScale, out VoxelHit hit, bool fromGlass = false, bool throughFoliage = false, bool leavesAsGroups = false)
{
    hit = (VoxelHit)0;
    hit.axis = -1;
    hit.glassT = -1.0;
    hit.glassOut = -1.0;
    d = select(abs(d) < 1e-7, select(d < 0.0, -1e-7, 1e-7), d);
    float3 inv = 1.0 / d;
    int3 dims = volume.sectorCount * 64;
    float3 t0 = -o * inv;
    float3 t1 = (float3(dims) - o) * inv;
    float3 tn = min(t0, t1);
    float3 tf = max(t0, t1);
    float tEnter = max(max(tn.x, tn.y), max(tn.z, 0.0));
    float tExit = min(min(tf.x, tf.y), min(tf.z, tMax));
    if (tEnter >= tExit)
    {
        return false;
    }
    int3 up = int3(d > 0.0);
    int axis = -1;
    int boundary = 0;
    if (tEnter > 0.0)
    {
        axis = tn.x >= tn.y && tn.x >= tn.z ? 0 : (tn.y >= tn.z ? 1 : 2);
        boundary = d[axis] > 0.0 ? 0 : dims[axis];
    }
    float t = tEnter;
    float time = push.frame->time;
    int lastBrick = -1;
    uint sway = 0;
    float3 printMoved = 0.0;
    bool printAllFoliage = false;
    bool printNear = false;
    bool inGlass = fromGlass;
    // The sector the walk is in, kept while it stays in it.
    int3 inSector = int3(-1);
    uint* sector = volume.emptySector;
    for (int i = 0; i < VOXEL_MOST_STEPS; i++)
    {
        if (t >= tExit)
        {
            hit.steps = i;
            return false;
        }
        bool wasInGlass = inGlass;
        inGlass = false;
        // A ray going back along an axis is in the cell below a boundary it lies exactly on: else one starting on the
        // corner of two sectors goes back and forth between them without moving on.
        float3 p = o + d * t;
        int3 c = int3(select(d < 0.0, ceil(p) - 1.0, floor(p)));
        if (axis >= 0)
        {
            c[axis] = d[axis] > 0.0 ? boundary : boundary - 1;
        }
        c = clamp(c, int3(0), dims - 1);
        int size = 64;
        if (any((c >> 6) != inSector))
        {
            inSector = c >> 6;
            sector = voxelSector(volume, inSector);
        }
        int brick = voxelBrickIn(volume, sector, c >> 3);
        if (brick >= 0)
        {
            size = 8;
            uint* bits = volume.bricks + uint(brick) * VOXEL_BRICK_WORDS;
            float foot = (foot0 + t * footScale) * (1.0 + float(i) * VOXEL_STEP_COARSENING);
            // Leaves are a loose shell over a hollow crown: walked voxel by voxel smaller than a pixel, a crown is seen
            // into, dark, so their groups are taken as soon as they were before.
            foot *= (bits[19] & VOXEL_LEAFY) != 0u ? VOXEL_LEAVES_COARSER : 1.0;
            // A shadow ray takes leaves by their groups at least, however near the pixel it shades: walked voxel by
            // voxel the sun comes through a crown's loose shell, taken in groups or bricks it doesn't, and a crown's
            // shadow would end in a line on the ground where the pixels' size crosses from one to the other.
            if (leavesAsGroups && voxelLeafBrick(bits))
            {
                foot = max(foot, 2.0);
            }
            int3 l = c & 7;
            hit.t = t;
            hit.axis = axis;
            hit.cell = c;
            hit.brick = brick;
            hit.steps = i;
            // A brick holding glass is walked voxel by voxel however coarse the walk, so light passes its glass; but
            // not by the coarse rays, which take every brick as solid.
            bool glassy = (bits[19] & VOXEL_SEE_THROUGH) != 0u && foot < VOXEL_BRICKS_SOLID;
            bool leafy = throughFoliage && voxelFoliageBrick(bits);
            glassy = glassy || leafy;
            if (foot >= 8.0 && !glassy)
            {
                hit.level = 2;
                return true;
            }
            // A brick the wind moves is walked whole, as its voxels stand moved, then passed.
            if (brick != lastBrick)
            {
                lastBrick = brick;
                sway = (bits[19] >> VOXEL_SWAY_SHIFT) & 3u;
                // Walked through, a print's foliage is taken where it has moved to, all of it as far as its furthest
                // step, where most of it is: near where the walk starts, on foliage that has moved, so it does not
                // count its own voxels where they stood. Past that, moved at most a voxel or two, as they stand.
                printNear = leafy && sway == VOXEL_SWAY_PRINT && t < tEnter + VOXEL_SWAY_MOST * 2.0 && foot < VOXEL_SWAY_MOST * 2.0;
                if (printNear)
                {
                    float2 lean;
                    voxelSwayOf(volume, c >> 3, sway, time, printMoved, lean);
                    uint steps = voxelPrintSteps(volume, bits);
                    printMoved *= float(firstbithigh(max(steps, 1u))) / VOXEL_SWAY_STEPS;
                    // With none of step 0, every voxel of it is foliage.
                    printAllFoliage = (steps & 1u) == 0u;
                }
            }
            // A print's foliage moves at most VOXEL_SWAY_MOST: where a pixel is twice that, under half a pixel, it is
            // walked as it stands.
            if (sway != 0u && !leafy && !(sway == VOXEL_SWAY_PRINT && foot >= VOXEL_SWAY_MOST * 2.0))
            {
                float3 moved;
                float2 lean;
                voxelSwayOf(volume, c >> 3, sway, time, moved, lean);
                uint walkLevel = foot >= 2.0 ? 1u : 0u;
                if (sway == VOXEL_SWAY_PRINT ? voxelPrintSwayedBrick(volume, bits, c >> 3, o, d, t, axis, moved, walkLevel, hit)
                                             : voxelSwayedBrick(volume, bits, c >> 3, o, d, t, axis, moved, lean, walkLevel, hit))
                {
                    return true;
                }
                size = 8;
            }
            else if (foot >= 2.0 && !glassy)
            {
                int3 g = l >> 1;
                if (voxelBit(bits + 16, uint(g.x + 4 * (g.y + 4 * g.z))))
                {
                    hit.level = 1;
                    return true;
                }
                size = voxelOctantOpen(bits, l) ? 4 : 2;
            }
            else
            {
                bool set = voxelBit(bits, uint(l.x + 8 * (l.y + 8 * l.z)));
                // Of a print's foliage, only its foliage lets light through: its wood, which keeps still, stops it.
                bool printLeafy = printNear && t < tEnter + VOXEL_SWAY_MOST * 2.0;
                if (leafy && set && !(printNear && printAllFoliage) && !voxelFoliageVoxel(volume, bits, l))
                {
                    hit.level = 0;
                    return true;
                }
                if (printLeafy)
                {
                    int3 m = int3(floor(o + d * (t + 0.001) - printMoved)) - (c & ~7);
                    set = all(m >= 0) && all(m < 8) && voxelBit(bits, uint(m.x + 8 * (m.y + 8 * m.z)))
                        && (printAllFoliage || voxelFoliageVoxel(volume, bits, m));
                }
                if (leafy && set)
                {
                    hit.foliage += 1.0;
                    if (hit.foliage > VOXEL_FOLIAGE_MOST)
                    {
                        hit.level = 0;
                        return true;
                    }
                }
                else if (set)
                {
                    // A see-through voxel is passed through, the first kept; else the ray stops.
                    uint place = (bits[19] & VOXEL_SEE_THROUGH) != 0u ? voxelPlaceAt(volume, bits, l) : 0u;
                    uint kind = (bits[19] & VOXEL_SEE_THROUGH) != 0u ? voxelPlaceKind(volume, place) : 0u;
                    if ((kind & 15u) == 0u)
                    {
                        hit.level = 0;
                        return true;
                    }
                    if (hit.glassT < 0.0 && !wasInGlass)
                    {
                        hit.glassT = t;
                        hit.glassAxis = axis;
                        hit.glassColour = (volume.palette[place] & 0xFFFFFFu) | (kind << 24);
                    }
                    inGlass = true;
                }
                // An empty voxel in an empty group, or an empty eighth of the brick, is passed over whole.
                int3 g = l >> 1;
                size = set || printLeafy || voxelBit(bits + 16, uint(g.x + 4 * (g.y + 4 * g.z))) ? 1 : (voxelOctantOpen(bits, l) ? 4 : 2);
            }
        }
        else if (brick == -1)
        {
            size = sector[24] == VOXEL_EMPTY ? 64 : (voxelBricksOpen(sector, (c >> 3) & 7) ? 16 : 8);
        }
        if (wasInGlass && !inGlass && hit.glassOut < 0.0)
        {
            hit.glassOut = t;
        }
        int3 low = c & ~(size - 1);
        float3 edge = float3(low + up * size);
        float3 te = (edge - o) * inv;
        axis = te.x < te.y && te.x < te.z ? 0 : (te.y < te.z ? 1 : 2);
        t = max(te[axis], t);
        boundary = int(edge[axis]);
    }
    hit.steps = VOXEL_MOST_STEPS;
    return false;
}

// The nearest voxel of any volume along the ray from `from` along `d` (in the world), starting `start` metres out
// and going no further than `reach`. `foot0`, `footScale` and `fromGlass` are as voxelTrace's, in metres; `band` is the
// pixel's place across the bands where rings blend, as voxelRingSpans's.
bool voxelsTrace(VoxelVolumes* volumes, float3 from, float3 d, float start, float reach, float foot0, float footScale, out VoxelHit nearest, bool fromGlass = false, float band = 0.0)
{
    nearest = (VoxelHit)0;
    nearest.metres = reach;
    bool found = false;
    // Where a walk from inside glass left it: as far as it went where it never did.
    float leftAt = reach;
    // The nearest see-through voxel passed through, of any volume.
    VoxelHit glass = (VoxelHit)0;
    glass.glassT = -1.0;
    glass.glassMetres = reach;
    // Finest first, as the volumes are put coarsest first: a near hit then cuts short each coarser ring's walk.
    for (uint k = 0; k < volumes->count; k++)
    {
        uint v = volumes->count - 1u - k;
        VoxelVolume volume = volumes->volumes[v];
        // The corner taken from the camera first: far from the world's middle a place along the ray is a few millimetres
        // out, each pixel's its own way.
        // In its own frame, along its grid: a volume of a set size turns with its Obj.
        float3 dv = voxelInto(volume, d);
        float3 o = voxelInto(volume, from - volume.corner + d * start) / volume.voxel;
        // A ring's walk starts on the edge it passes over, so its first cell is the one past it.
        VoxelSpans spans = voxelRingSpans(volume.outer, volume.hole, o, dv, (nearest.metres - start) / volume.voxel, band);
        float4 cover = voxelRingCover(volumes, v, band, volume.hole);
        float limit = (nearest.metres - start) / volume.voxel;
        // Each part of each span the rings inside it leave it, walked in turn.
        uint span = 0;
        float from = spans.spans.x;
        float to = min(spans.spans.y, limit);
        int fromAxis = spans.axes.x;
        float fromEdge = spans.edges.x;
        [loop]
        for (uint part = 0; part < 64; part++)
        {
            if (from >= to)
            {
                if (span == 1u)
                {
                    break;
                }
                span = 1u;
                from = spans.spans.z;
                to = min(spans.spans.w, limit);
                fromAxis = spans.axes.y;
                fromEdge = spans.edges.y;
                if (from >= to)
                {
                    break;
                }
            }
            VoxelRun run = voxelRingOpen(volumes, v, o, dv, from, to, band, cover, fromAxis, fromEdge);
            from = run.stop;
            fromAxis = run.stopAxis;
            fromEdge = run.stopEdge;
            float skip = run.start;
            float far = run.stop;
            if (far <= skip)
            {
                continue;
            }
            int axis = run.axis;
            float3 at = o + dv * skip;
            if (axis >= 0)
            {
                at[axis] = run.edge;
            }
            VoxelHit hit;
            bool met = voxelTrace(volume, at, dv, far - skip, (foot0 + (start + skip * volume.voxel) * footScale) / volume.voxel, footScale, hit, fromGlass);
            nearest.steps += hit.steps;
            // Left at the voxel that stopped it, where nothing else came between.
            float left = hit.glassOut >= 0.0 ? hit.glassOut : (fromGlass && met ? hit.t : -1.0);
            if (left >= 0.0)
            {
                leftAt = min(leftAt, start + (skip + left) * volume.voxel);
            }
            if (hit.glassT >= 0.0 && start + (skip + hit.glassT) * volume.voxel < glass.glassMetres)
            {
                glass.glassT = skip + hit.glassT;
                glass.glassMetres = start + (skip + hit.glassT) * volume.voxel;
                glass.glassAxis = hit.glassAxis;
                glass.glassVolume = v;
                glass.glassColour = hit.glassColour;
            }
            if (met)
            {
                // A voxel met first past an edge was cut by it: it is lit as its top, never as a side the edge made.
                if (axis >= 0 && hit.t <= 0.0 && dv.y < 0.0)
                {
                    hit.axis = 1;
                }
                hit.t += skip;
                hit.metres = start + hit.t * volume.voxel;
                hit.volume = v;
                hit.steps = nearest.steps;
                nearest = hit;
                found = true;
                break;
            }
        }
    }
    bool before = glass.glassT >= 0.0 && glass.glassMetres < nearest.metres;
    nearest.glassT = before ? glass.glassT : -1.0;
    nearest.glassMetres = glass.glassMetres;
    nearest.glassAxis = glass.glassAxis;
    nearest.glassVolume = glass.glassVolume;
    nearest.glassColour = glass.glassColour;
    nearest.glassOut = fromGlass ? min(leftAt, nearest.metres) : -1.0;
    return found;
}

// The nearest voxel of any volume along the ray, as voxelsTrace, but with no band where rings blend: each ring walked
// within its outer box and out of its hole, passing the columns a ring inside it has placed, as the depth pass walks
// them, so it meets no coarse copy of what a finer ring draws. For the lit pass, which carries much else: its fallback
// walk where no depth pass kept what a pixel met, and its shadow rays. A shadow ray from a voxel `nearVoxel`
// metres across (none for others) walks an endless volume of another size from three of the larger of their voxels
// out, and a ring whose hole it starts in from where it comes out of it: a ring's ground lies under the finer ring's
// near its edges, up to a voxel of its own over or under it, which the ray has climbed clear of by then; nearer than
// that, the ring met is the one walked.
bool voxelsPlainTrace(VoxelVolumes* volumes, float3 from, float3 d, float start, float reach, float foot0, float footScale, float nearVoxel, out VoxelHit nearest, bool throughFoliage = false, bool leavesAsGroups = false)
{
    nearest = (VoxelHit)0;
    nearest.metres = reach;
    bool found = false;
    float foliage = 0.0;
    // The nearest see-through voxel passed through, of any volume.
    VoxelHit glass = (VoxelHit)0;
    glass.glassT = -1.0;
    glass.glassMetres = reach;
    // Finest first, as the volumes are put coarsest first: a near hit then cuts short each coarser ring's walk.
    for (uint k = 0; k < volumes->count; k++)
    {
        uint v = volumes->count - 1u - k;
        VoxelVolume volume = volumes->volumes[v];
        float begin = start;
        if (volume.windowed != 0u && nearVoxel > 0.0 && volume.voxel != nearVoxel)
        {
            begin += 3.0 * max(volume.voxel, nearVoxel);
            // A shadow ray starting in a ring's hole is walked in it from where it comes out: what is in the hole is
            // drawn by the finer ring, which the ray is walked through too.
            float2 at = (from.xz - volume.corner.xz) / volume.voxel;
            if (all(at > volume.hole.xy) && all(at < volume.hole.zw))
            {
                float2 leave = (select(d.xz > 0.0, volume.hole.zw, volume.hole.xy) - at) / d.xz;
                begin = max(begin, min(leave.x, leave.y) * volume.voxel);
            }
            // And one from a coarser ring's ground where it blends with this finer ring, in this ring's outer box, from
            // where it leaves it: the finer ring's grass over the same ground would shade it twice.
            else if (volume.voxel < nearVoxel && volume.outer.z > volume.outer.x && all(at > volume.outer.xy)
                && all(at < volume.outer.zw))
            {
                float2 leave = (select(d.xz > 0.0, volume.outer.zw, volume.outer.xy) - at) / d.xz;
                begin = max(begin, min(leave.x, leave.y) * volume.voxel);
            }
        }
        float3 o = voxelInto(volume, from + d * begin - volume.corner) / volume.voxel;
        float3 dv = voxelInto(volume, d);
        if (nearest.metres <= begin)
        {
            continue;
        }
        VoxelSpans spans = voxelRingSpans(volume.outer, volume.hole, o, dv, (nearest.metres - begin) / volume.voxel, 0.0);
        float4 cover = voxelRingCover(volumes, v, 0.0, volume.hole);
        float limit = (nearest.metres - begin) / volume.voxel;
        uint span = 0;
        float from = spans.spans.x;
        float to = min(spans.spans.y, limit);
        int fromAxis = spans.axes.x;
        float fromEdge = spans.edges.x;
        [loop]
        for (uint part = 0; part < 64; part++)
        {
            if (from >= to)
            {
                if (span == 1u)
                {
                    break;
                }
                span = 1u;
                from = spans.spans.z;
                to = min(spans.spans.w, limit);
                fromAxis = spans.axes.y;
                fromEdge = spans.edges.y;
                if (from >= to)
                {
                    break;
                }
            }
            VoxelRun run = voxelRingOpen(volumes, v, o, dv, from, to, 0.0, cover, fromAxis, fromEdge);
            from = run.stop;
            fromAxis = run.stopAxis;
            fromEdge = run.stopEdge;
            float skip = run.start;
            float far = run.stop;
            if (far <= skip)
            {
                continue;
            }
            int axis = run.axis;
            float3 at = o + dv * skip;
            if (axis >= 0)
            {
                at[axis] = run.edge;
            }
            VoxelHit hit;
            bool met = voxelTrace(volume, at, dv, far - skip, (foot0 + (begin + skip * volume.voxel) * footScale) / volume.voxel, footScale, hit, false, throughFoliage, leavesAsGroups);
            nearest.steps += hit.steps;
            foliage += hit.foliage;
            if (hit.glassT >= 0.0 && begin + (skip + hit.glassT) * volume.voxel < glass.glassMetres)
            {
                glass.glassT = skip + hit.glassT;
                glass.glassMetres = begin + (skip + hit.glassT) * volume.voxel;
                glass.glassAxis = hit.glassAxis;
                glass.glassVolume = v;
                glass.glassColour = hit.glassColour;
            }
            if (met)
            {
                hit.t += skip;
                hit.metres = begin + hit.t * volume.voxel;
                hit.volume = v;
                hit.steps = nearest.steps;
                nearest = hit;
                found = true;
                break;
            }
        }
    }
    bool before = glass.glassT >= 0.0 && glass.glassMetres < nearest.metres;
    nearest.glassT = before ? glass.glassT : -1.0;
    nearest.glassMetres = glass.glassMetres;
    nearest.glassAxis = glass.glassAxis;
    nearest.glassVolume = glass.glassVolume;
    nearest.glassColour = glass.glassColour;
    nearest.foliage = foliage;
    return found;
}

float3 voxelColour(VoxelVolume volume, VoxelHit hit)
{
    uint* bits = volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS;
    uint packed;
    bool leafGroup = hit.level == 1 && (bits[19] & VOXEL_LEAFY) != 0u;
    if (hit.level > 1 || (hit.level == 1 && !leafGroup))
    {
        packed = bits[19];
    }
    else
    {
        // A voxel's own colour; a group of leaves takes its first voxel's, the upper four first, so leaves keep their
        // shades far off.
        int3 l = hit.cell & 7;
        if (hit.level == 1)
        {
            int3 g = l & ~1;
            for (uint k = 0; k < 8; k++)
            {
                l = g + int3(int(k & 1u), 1 - int(k >> 2), int((k >> 1) & 1u));
                if (voxelBit(bits, uint(l.x + 8 * (l.y + 8 * l.z))))
                {
                    break;
                }
            }
        }
        packed = voxelPaletteAt(volume, bits, l);
    }
    float3 srgb = float3(packed & 255u, (packed >> 8) & 255u, (packed >> 16) & 255u) / 255.0;
    // Each voxel a shade of its own, so a field of one colour still reads as small cubes: by its place in the world, so
    // an endless volume's window moving leaves it be, and a ring's voxel takes the shade of the finer ring's group of
    // its size where it stands.
    uint3 c = uint3((hit.cell + volume.windowSector * 64) >> hit.level);
    uint h = c.x * 0x8DA6B343u ^ c.y * 0xD8163841u ^ c.z * 0xCB1AB31Fu;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    float grain = float(h >> 8) / 16777216.0;
    return pow(srgb, 2.2) * (0.9 + 0.2 * grain);
}

// ---------------------------------------------------------------- Water of voxels

// The place in its volume's palette of the voxel at `cell` of brick `brick`, its material read through its brick's
// bank (voxelPlace).
uint voxelMaterialOf(VoxelVolume volume, int brick, int3 cell)
{
    uint* bits = volume.bricks + uint(brick) * VOXEL_BRICK_WORDS;
    int3 l = cell & 7;
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    uint before = countbits(bits[index >> 5] & ((1u << (index & 31u)) - 1u));
    for (uint k = 0; k < (index >> 5); k++)
    {
        before += countbits(bits[k]);
    }
    uint at = bits[18] + before;
    return voxelPlace(bits, (volume.materials[at >> 2] >> ((at & 3u) * 8u)) & 255u);
}

// Whether material `material` of a volume is water of voxels, one of its shades.
bool voxelIsWater(VoxelVolume volume, uint material)
{
    return volume.water != 0u && material + 1u >= volume.water && material + 1u < volume.water + volume.shades;
}

// Whether a hit met a voxel of water. Far off, where the walk met a group or a brick, it is drawn in its brick's
// average colour as ground is: the water's own there.
bool voxelWaterOf(VoxelVolume volume, VoxelHit hit)
{
    if (volume.water == 0u || hit.brick < 0 || hit.level != 0)
    {
        return false;
    }
    return voxelIsWater(volume, voxelMaterialOf(volume, hit.brick, hit.cell));
}

// What the voxel at `cell` of a volume is: 0 open, 1 water, 2 anything else solid.
uint voxelKindAt(VoxelVolume volume, int3 cell)
{
    int brick = voxelBrickAt(volume, cell >> 3);
    if (brick < 0)
    {
        return 0u;
    }
    int3 l = cell & 7;
    if (!voxelBit(volume.bricks + uint(brick) * VOXEL_BRICK_WORDS, uint(l.x + 8 * (l.y + 8 * l.z))))
    {
        return 0u;
    }
    return voxelIsWater(volume, voxelMaterialOf(volume, brick, cell)) ? 1u : 2u;
}

// How far along the ray from `from` along `d` it leaves voxel `cell` of `volume`, in metres.
float voxelLeaves(VoxelVolume volume, int3 cell, float3 from, float3 d)
{
    float3 o = voxelInto(volume, from - volume.corner) / volume.voxel;
    float3 dv = voxelInto(volume, d);
    float3 dd = select(abs(dv) < 1e-7, select(dv < 0.0, -1e-7, 1e-7), dv);
    float3 far = (float3(cell) + select(dd > 0.0, 1.0, 0.0) - o) / dd;
    return min(min(far.x, far.y), far.z) * volume.voxel;
}

// The nearest voxel along the ray that is not water, as voxelsPlainTrace finds the nearest of any (from a voxel
// `nearVoxel` metres across, none for others), walking on through at most `most` voxels of water; how far the ray went
// from the first water it met to it, in metres (0 where it met none); and the first water met. Where the ray goes on
// through water past those, it meets nothing.
bool voxelsTraceDry(VoxelVolumes* volumes, float3 from, float3 d, float start, float reach, float foot0, float footScale, uint most, float nearVoxel, out VoxelHit nearest, out float wet, out VoxelHit water, bool throughFoliage = false, bool leavesAsGroups = false)
{
    wet = 0.0;
    water = (VoxelHit)0;
    water.metres = -1.0;
    float foliage = 0.0;
    for (uint k = 0; k <= most; k++)
    {
        bool met = voxelsPlainTrace(volumes, from, d, start, reach, foot0, footScale, nearVoxel, nearest, throughFoliage, leavesAsGroups);
        foliage += nearest.foliage;
        nearest.foliage = foliage;
        if (!met)
        {
            wet = water.metres >= 0.0 ? reach - water.metres : 0.0;
            return false;
        }
        VoxelVolume volume = volumes->volumes[nearest.volume];
        if (!voxelWaterOf(volume, nearest))
        {
            wet = water.metres >= 0.0 ? nearest.metres - water.metres : 0.0;
            return true;
        }
        if (water.metres < 0.0)
        {
            water = nearest;
        }
        if (nearest.level != 0)
        {
            break;
        }
        start = max(voxelLeaves(volume, nearest.cell, from, d), nearest.metres) + volume.voxel * 0.01;
    }
    wet = water.metres >= 0.0 ? reach - water.metres : 0.0;
    return false;
}

// A smooth number from 0 to 1 over the plane, a cell a unit wide, the same anywhere it is asked.
float voxelWaterNoise(float2 p)
{
    float2 i = floor(p);
    float2 f = p - i;
    f = f * f * (3.0 - 2.0 * f);
    float4 corners;
    for (uint k = 0; k < 4; k++)
    {
        int2 c = int2(i) + int2(int(k & 1u), int(k >> 1));
        uint h = uint(c.x) * 0x8DA6B343u ^ uint(c.y) * 0xD8163841u;
        h ^= h >> 16;
        h *= 0x7FEB352Du;
        h ^= h >> 15;
        corners[k] = float(h >> 8) / 16777216.0;
    }
    return lerp(lerp(corners.x, corners.y, f.x), lerp(corners.z, corners.w, f.x), f.y);
}

// The face of a voxel of `volume` met on side `axis` (none for -1, facing back along the ray) by a ray along `d`, in
// the world: the side is the volume's own, which turns with it.
float3 voxelFace(VoxelVolume volume, int axis, float3 d)
{
    if (axis < 0)
    {
        return -d;
    }
    float3 dv = voxelInto(volume, d);
    float3 n = float3(0.0);
    n[axis] = dv[axis] > 0.0 ? -1.0 : 1.0;
    return voxelOutOf(volume, n);
}

// Whether group `g` (in groups of two voxels each way) of a brick, `bits` its words, holds anything.
bool voxelGroupHas(uint* bits, int3 g)
{
    g &= 3;
    return voxelBit(bits + 16, uint(g.x + 4 * (g.y + 4 * g.z)));
}

// Whether cell `c` of the level a hit was met at, a group or a brick, holds anything, as the walk at that level takes
// it: read in the hit's own brick where it is there. Outside the volume it is taken as full.
bool voxelCoarseFilled(VoxelVolume volume, VoxelHit hit, int3 c)
{
    bool groups = hit.level == 1u;
    int3 b = groups ? c >> 2 : c;
    if (groups && all(b == hit.cell >> 3))
    {
        return voxelGroupHas(volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS, c);
    }
    int brick = voxelBrickAt(volume, b);
    if (brick < 0)
    {
        return brick == -2;
    }
    return !groups || voxelGroupHas(volume.bricks + uint(brick) * VOXEL_BRICK_WORDS, c);
}

// How far up the side of a group or a brick met far off is turned, where open air is over it: nearly as its top.
static const float VOXEL_FAR_SIDE_UP = 3.0;

// The way a surface faces where the ray met it: its face's. But a group or a brick met far off is a pixel or two
// across, and a pixel's jitter moves between its top and its side from frame to frame: a side with open air over it,
// or over the cell in front of it (a step's), is turned up nearly as its top, so the two take nearly the same light,
// as the finer voxels of a nearer ring do on average.
float3 voxelNormal(VoxelVolume volume, VoxelHit hit, float3 d)
{
    float3 face = voxelFace(volume, hit.axis, d);
    if (hit.level == 0u || hit.axis < 0 || hit.axis == 1 || hit.brick < 0)
    {
        return face;
    }
    float3 side = voxelInto(volume, face);
    int3 c = hit.cell >> (hit.level == 1u ? 1 : 3);
    int3 above = c + int3(0, 1, 0);
    if (voxelCoarseFilled(volume, hit, above) && voxelCoarseFilled(volume, hit, above + int3(round(side))))
    {
        return face;
    }
    return voxelOutOf(volume, normalize(side + float3(0.0, VOXEL_FAR_SIDE_UP, 0.0)));
}

// Where a hit's sun shadow ray starts, `world` where the view's ray met it, lifted out `lift` metres along `normal`:
// a voxel met near by, or the face of a group or a brick met far off, half a voxel out along that face. Walked voxel by
// voxel from there (voxelSunBlocked), the ray clears the wall's own sills and pilasters; started from the group's
// middle, lifted out along a far side's upturned normal, it began barely outside the wall, a low sun's ray met them, and
// a lit face far off was shaded. Foliage, which the ray passes through counting its voxels, starts from the middle of
// its group or brick, so its top and its side are lit alike and its own voxels are not counted. In a ring, the ground
// is stepped a ring's voxel at a time where the finest is smooth, and a low sun drew each step's shadow as a dark line
// along the slope: a ring's ray starts a voxel out (VOXEL_RING_SHADOW_LIFT), clear of one step, still shaded by
// anything taller.
void voxelShadowStart(VoxelVolume volume, VoxelHit hit, float3 d, inout float3 world, inout float3 normal, out float lift)
{
    lift = voxelLift(hit.level) * volume.voxel;
    if (hit.level == 0u || hit.axis < 0)
    {
        if (volume.finer != 0u)
        {
            lift = max(lift, VOXEL_RING_SHADOW_LIFT * volume.voxel);
        }
        return;
    }
    if (hit.brick >= 0 && voxelFoliageBrick(volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS))
    {
        int shift = hit.level == 1u ? 1 : 3;
        float3 middle = float3((hit.cell >> shift) << shift) + 0.5 * float(1 << shift);
        world = volume.corner + voxelOutOf(volume, middle * volume.voxel);
        return;
    }
    normal = voxelFace(volume, hit.axis, d);
    lift = 0.52 * volume.voxel;
}

// The world-space ray through pixel `pixel` (in the drawn image's pixels), as the frame's jittered camera sees it.
float3 voxelRay(Frame* frame, float2 pixel)
{
    float2 ndc = pixel / float2(frame->viewport) * 2.0 - 1.0;
    float4 nearPoint = transform(frame->eyeRays, float4(ndc, 1.0, 1.0));
    float4 farther = transform(frame->eyeRays, float4(ndc, 0.5, 1.0));
    return normalize(farther.xyz / farther.w - nearPoint.xyz / nearPoint.w);
}

// Where the ray through `pixel` starts: the camera, or for an orthographic camera its point of the near plane.
float3 voxelOrigin(Frame* frame, float2 pixel)
{
    return eyeRay(frame, pixel / float2(frame->viewport) * 2.0 - 1.0).origin;
}

VoxelVolumes* voxelVolumes()
{
    return buffers()->voxelVolumes;
}

// How many metres across a pixel is at a metre out: the footprint the levels of detail go by.
float voxelPixelAngle(Frame* frame, float2 pixel)
{
    return length(voxelRay(frame, pixel + float2(0.0, 1.0)) - voxelRay(frame, pixel));
}

// Where the ray through `pixel` from the camera starts, as the coarse pass says it may, and how large a pixel is along
// it: false where the coarse rays round it met nothing.
bool voxelPixelStart(Frame* frame, float2 pixel, out float3 d, out float start, out float footScale)
{
    VoxelVolumes* volumes = voxelVolumes();
    d = voxelRay(frame, pixel);
    footScale = voxelPixelAngle(frame, pixel) * volumes->lodScale;
    start = 0.0;
    if (volumes->coarseStep != 0)
    {
        uint2 c = min(uint2(pixel) / volumes->coarseStep, volumes->coarseSize - 2);
        uint w = volumes->coarseSize.x;
        float* t = volumes->coarse;
        start = min(min(t[c.y * w + c.x], t[c.y * w + c.x + 1]), min(t[(c.y + 1) * w + c.x], t[(c.y + 1) * w + c.x + 1]));
    }
    return start < 1e9;
}

// A pixel's place across the bands where rings blend, from 0 to 1: interleaved through the pixels so a few side by
// side hold every share, and moved on each frame.
float voxelRingBand(Frame* frame, float2 pixel)
{
    float2 p = floor(pixel) + 5.588238 * float(frame->frameIndex % 64u);
    return frac(52.9829189 * frac(dot(p, float2(0.06711056, 0.00583715))));
}

// The ray from the camera through `pixel` to the nearest voxel, starting where the coarse pass says it may.
bool voxelPixel(Frame* frame, float2 pixel, out float3 d, out VoxelHit hit)
{
    hit = (VoxelHit)0;
    hit.glassT = -1.0;
    float start;
    float footScale;
    return voxelPixelStart(frame, pixel, d, start, footScale)
        && voxelsTrace(voxelVolumes(), voxelOrigin(frame, pixel), d, start, 1e9, 0.0, footScale, hit, false, voxelRingBand(frame, pixel));
}

// The same ray walked by the plain walk, as the lit pass walks it where no depth pass kept what a pixel met: the view
// then has no rings (src/passes.rs).
bool voxelPlainPixel(Frame* frame, float2 pixel, out float3 d, out VoxelHit hit)
{
    hit = (VoxelHit)0;
    hit.glassT = -1.0;
    float start;
    float footScale;
    return voxelPixelStart(frame, pixel, d, start, footScale)
        && voxelsPlainTrace(voxelVolumes(), voxelOrigin(frame, pixel), d, start, 1e9, 0.0, footScale, 0.0, hit);
}

// What the probe reads (Renderer::voxels_on_gpu), at push.buffers: a volume, and `count` cells of it, x, y and z a
// word each, from its window's least sector for an endless one; and where it writes what each holds: its palette
// place and one, or 0 for nothing.
struct VoxelProbe
{
    VoxelVolume volume;
    int* cells;
    uint* found;
    uint count;
    uint pad;
};

// The voxels a volume holds at cells, for checking the GPU's voxels against the CPU's: a thread a cell.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelProbe(uint3 id: SV_DispatchThreadID)
{
    VoxelProbe* probe = (VoxelProbe*)push.buffers;
    if (id.x >= probe->count)
    {
        return;
    }
    VoxelVolume volume = probe->volume;
    int3 cell = int3(probe->cells[id.x * 3], probe->cells[id.x * 3 + 1], probe->cells[id.x * 3 + 2]);
    int brick = voxelBrickAt(volume, cell >> 3);
    uint found = 0;
    int3 l = cell & 7;
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    uint* bits = volume.bricks + uint(max(brick, 0)) * VOXEL_BRICK_WORDS;
    if (brick >= 0 && voxelBit(bits, index))
    {
        uint before = countbits(bits[index >> 5] & ((1u << (index & 31u)) - 1u));
        for (uint k = 0; k < (index >> 5); k++)
        {
            before += countbits(bits[k]);
        }
        uint at = bits[18] + before;
        found = voxelPlace(bits, (volume.materials[at >> 2] >> ((at & 3u) * 8u)) & 255u) + 1u;
    }
    probe->found[id.x] = found;
}

// The coarse rays: each walks against whole bricks, as if each brick were solid, and keeps how far it went.
[shader("compute")]
[numthreads(8, 8, 1)]
void voxelCoarse(uint3 id: SV_DispatchThreadID)
{
    Frame* frame = push.frame;
    VoxelVolumes* volumes = voxelVolumes();
    // From the first ray asked for: a view through a Portal walks only those over its opening (push.size).
    id.xy += push.size;
    if (id.x >= volumes->coarseSize.x || id.y >= volumes->coarseSize.y)
    {
        return;
    }
    float2 pixel = float2(id.xy * volumes->coarseStep);
    float3 d = voxelRay(frame, pixel);
    VoxelHit hit;
    // A footprint of eight voxels or more stops each walk at the first brick with anything in it. Each pixel's ray starts
    // a brick and a half short of it, in the bricks of the volume met, as a ring's bricks are larger.
    bool found = voxelsTrace(volumes, voxelOrigin(frame, pixel), d, 0.0, 1e9, VOXEL_BRICKS_SOLID, 0.0, hit);
    float voxel = found ? volumes->volumes[hit.volume].voxel : 0.0;
    volumes->coarse[id.y * volumes->coarseSize.x + id.x] = found ? max(hit.metres - 12.0 * voxel, 0.0) : 1e10;
}

// How far out from a voxel its shadow ray starts, in its voxels, by the level it was met at: a coarser level's ray
// starts a group or a brick out, in the cell the view's ray came through, so it does not shadow itself.
float voxelLift(uint level)
{
    return level == 0 ? 0.02 : (level == 1 ? 2.02 : 8.02);
}

// Whether a voxel stands between `world`, `metres` from the camera through `pixel`, and the sun, its ray started
// `lift` metres out along `normal` and walked at the level the view's ray is; from a voxel `nearVoxel` metres across,
// 0 for anything else (voxelsPlainTrace).
bool voxelSunBlocked(Frame* frame, VoxelVolumes* volumes, float2 pixel, float3 world, float3 normal, float metres, float lift, float nearVoxel, out float3 tint)
{
    float foot = metres * voxelPixelAngle(frame, pixel) * volumes->lodScale;
    // Water of voxels lets the sun through to what is under it.
    VoxelHit blocked;
    VoxelHit wetHit;
    float wetThrough;
    float3 from = world + normal * lift;
    float3 toSun = -frame->sunDirection;
    // Walked by the pixel's size from the start where that is the finest level anyway; else voxel by voxel until it is
    // clear of the surface's relief.
    float finest = volumes->volumes[volumes->count - 1].voxel;
    float fine = foot >= 2.0 * finest ? min(VOXEL_SHADOW_FINE / max(dot(toSun, normal), 1e-3), VOXEL_SHADOW_FINE_MOST) : 0.0;
    tint = 1.0;
    if (fine > 0.0)
    {
        if (voxelsTraceDry(volumes, from, toSun, 0.0, fine, 0.0, 0.0, 3, nearVoxel, blocked, wetThrough, wetHit, false, true))
        {
            return true;
        }
        tint = voxelGlassTint(blocked);
    }
    bool met = voxelsTraceDry(volumes, from, toSun, fine, VOXEL_SHADOW_REACH, foot, 0.0, 3, nearVoxel, blocked, wetThrough, wetHit, false, true);
    tint = met ? 1.0 : tint * voxelGlassTint(blocked);
    return met;
}

// The colour light takes through the glass a walk passed, as much as the glass is solid; white where it passed none.
float3 voxelGlassTint(VoxelHit walked)
{
    if (walked.glassT < 0.0)
    {
        return 1.0;
    }
    uint packed = walked.glassColour;
    float solid = 1.0 - float(voxelKind(packed).x) / 16.0;
    float3 colour = pow(float3(packed & 255u, (packed >> 8) & 255u, (packed >> 16) & 255u) / 255.0, 2.2);
    colour /= max(max(colour.r, colour.g), max(colour.b, 1e-3));
    return lerp(1.0, colour, saturate(solid * 2.0)) * (1.0 - 0.5 * solid);
}

// Whether a voxel stands between `world` and lamp `light`, its ray started `lift` metres out along `normal`, walked
// at the level the view's ray is, from a voxel `nearVoxel` metres across (0 for anything else). `blocked` is the walk,
// with the glass it passed.
bool voxelLampBlocked(Frame* frame, VoxelVolumes* volumes, float2 pixel, float3 world, float3 normal, float metres, float lift, float nearVoxel, Light light, out VoxelHit blocked)
{
    blocked = (VoxelHit)0;
    blocked.glassT = -1.0;
    float3 from = world + normal * lift;
    float3 toLamp = light.position - from;
    float far = length(toLamp);
    // Past four fifths of its range a lamp's light is faint, and its shadow is not looked for. A surface turned from
    // it takes none of its light anyway: it is marked in its way, so the pixels beside it on another surface, which
    // read the same texel of the half-size mask, are not lit through a wall's edge.
    if (dot(toLamp, normal) <= 0.0)
    {
        return true;
    }
    if (far > 0.8 * light.range || far < 0.05)
    {
        return false;
    }
    float foot = metres * voxelPixelAngle(frame, pixel) * volumes->lodScale;
    VoxelHit wetHit;
    float wetThrough;
    // Stopped a little short of the lamp, so the voxels of a lantern round it are not in its way; walked coarser the
    // further it goes, as a lamp's shadow is softer than the sun's: two by two a few metres out, bricks further.
    float reach = max(far - 0.15, 0.0);
    return voxelsTraceDry(volumes, from, toLamp / far, 0.0, reach, foot, VOXEL_LAMP_COARSENING, 3, nearVoxel, blocked, wetThrough, wetHit);
}

struct VoxelVertex
{
    float4 position : SV_Position;
};

[shader("vertex")]
VoxelVertex voxelVertex(uint vertexId: SV_VertexID)
{
    VoxelVertex o;
    o.position = float4(fullscreenNdc(vertexId), 0.0, 1.0);
    return o;
}

float voxelDepthOf(Frame* frame, float3 world)
{
    float4 clip = transform(frame->viewProj, float4(world, 1.0));
    return clip.z / clip.w;
}

// The depth the lit pass writes for a voxel the depth pass met at `world`: a few steps of the float nearer, as the two
// shaders, compiled apart, can work the same depth out a step or two apart, and the lit pass, tested nearer or equal,
// would then leave lone pixels of a flat wall undrawn.
float voxelLitDepth(Frame* frame, float3 world)
{
    return asfloat(asuint(voxelDepthOf(frame, world)) + 16u);
}

struct VoxelDepthOut
{
    float4 surface : SV_Target0;
    float id : SV_Target1;
    float depth : SV_Depth;
};

[shader("fragment")]
VoxelDepthOut voxelDepth(VoxelVertex input)
{
    Frame* frame = push.frame;
    float3 d;
    VoxelHit hit;
    bool met = voxelPixel(frame, input.position.xy, d, hit);
    VoxelVolumes* volumes = voxelVolumes();
    // The glass the ray passed through, kept for the glass pass, even over the sky.
    if (volumes->glassOn != 0u && hit.glassT >= 0.0)
    {
        uint2 at = uint2(input.position.xy);
        uint side = uint(hit.glassAxis + 1) | (hit.glassVolume << 4);
        volumes->glass[at.y * volumes->seenWidth + at.x] =
            uint4(asuint(hit.glassMetres), side, hit.glassColour, frame->frameIndex + 1);
    }
    if (!met)
    {
        // Past the rings, the horizon, where there is one; it keeps nothing in `seen`, so the passes after it take it
        // as no voxel.
        float far = 0.0;
        float3 from = voxelOrigin(frame, input.position.xy);
        VoxelHorizon* horizon = volumes->horizon;
        bool seesHorizon = false;
        if (horizon != nullptr)
        {
            seesHorizon = voxelHorizonTrace(horizon, from, d, far);
        }
        // A discarded pixel goes on as a helper, so it reads nothing more: there may be no horizon to read.
        if (!seesHorizon)
        {
            discard;
            return (VoxelDepthOut)0;
        }
        float2 met = (from + d * far).xz;
        bool wet = voxelHorizonDepth(horizon, met) > HORIZON_WET;
        float3 up = wet ? float3(0.0, 1.0, 0.0) : voxelHorizonNormal(horizon, met);
        VoxelDepthOut o;
        o.surface = float4(octEncode(up) * 0.5 + 0.5, saturate(smoothedRoughness(frame, up, wet ? 0.06 : 1.0)), 1.0);
        o.id = asfloat(packSurfaceId(PACK_SURFACE_MODEL, 0));
        o.depth = voxelDepthOf(frame, from + d * far);
        return o;
    }
    VoxelVolume volume = volumes->volumes[hit.volume];
    // Its face, kept out of this pass's walk: the lit and shadow passes turn a far side up (voxelNormal).
    float3 normal = voxelFace(volume, hit.axis, d);
    float roughness = smoothedRoughness(frame, normal, voxelFinishLook(voxelFinishOf(volume, hit)).x);
    if (volumes->seenOn != 0u)
    {
        uint2 at = uint2(input.position.xy);
        uint packed = uint(hit.cell.z) | (hit.level << 16) | (uint(hit.axis + 1) << 18) | (hit.volume << 20);
        volumes->seen[at.y * volumes->seenWidth + at.x] =
            uint4(uint(hit.cell.x) | (uint(hit.cell.y) << 16), packed, asuint(hit.metres), frame->frameIndex + 1);
    }
    VoxelDepthOut o;
    o.surface = float4(octEncode(normal) * 0.5 + 0.5, saturate(roughness), 1.0);
    o.id = asfloat(packSurfaceId(PACK_SURFACE_MODEL, 0));
    o.depth = voxelDepthOf(frame, voxelOrigin(frame, input.position.xy) + d * hit.metres);
    return o;
}

// Where the voxel of `volume` at `world` was the frame before, the volume moved with its Obj or drifting since:
// how far it went on the screen is its own motion as well as the camera's, so the anti-aliasing doesn't smear it.
float3 voxelWasAt(VoxelVolume volume, float3 world)
{
    if (volume.moved == 0u)
    {
        return world;
    }
    return volume.wasCorner + voxelTurned(volume.wasTurn, voxelInto(volume, world - volume.corner));
}

// ---------------------------------------------------------------- The horizon

// The most squares a ray past the rings steps through on the horizon, and how many times it halves the step it met the
// ground in.
static const uint HORIZON_MOST_STEPS = 192;
static const uint HORIZON_HALVINGS = 6;

// The horizon's height at `xz`, between its points.
float voxelHorizonHeight(VoxelHorizon* h, float2 xz)
{
    float2 g = (xz - h->origin) / h->cell;
    float last = float(h->points - 2u);
    float2 i = clamp(floor(g), 0.0, last);
    float2 f = saturate(g - i);
    uint n = h->points;
    uint a = uint(i.y) * n + uint(i.x);
    float low = lerp(h->heights[a], h->heights[a + 1u], f.x);
    float high = lerp(h->heights[a + n], h->heights[a + n + 1u], f.x);
    return lerp(low, high, f.y);
}

// Which way the horizon faces at `xz`.
float3 voxelHorizonNormal(VoxelHorizon* h, float2 xz)
{
    float e = h->cell * 0.5;
    float dx = voxelHorizonHeight(h, xz + float2(e, 0.0)) - voxelHorizonHeight(h, xz - float2(e, 0.0));
    float dz = voxelHorizonHeight(h, xz + float2(0.0, e)) - voxelHorizonHeight(h, xz - float2(0.0, e));
    return normalize(float3(-dx, 2.0 * e, -dz));
}

// How deep the horizon's water stands at `xz`, between its points.
float voxelHorizonDepth(VoxelHorizon* h, float2 xz)
{
    float2 g = (xz - h->origin) / h->cell;
    float2 i = clamp(floor(g), 0.0, float(h->points - 2u));
    float2 f = saturate(g - i);
    uint n = h->points;
    uint a = uint(i.y) * n + uint(i.x);
    float low = lerp(h->depths[a], h->depths[a + 1u], f.x);
    float high = lerp(h->depths[a + n], h->depths[a + n + 1u], f.x);
    return lerp(low, high, f.y);
}

// The horizon's colour at `xz`, linear, between its points.
float3 voxelHorizonColour(VoxelHorizon* h, float2 xz)
{
    float2 g = (xz - h->origin) / h->cell;
    float2 i = clamp(floor(g), 0.0, float(h->points - 2u));
    float2 f = saturate(g - i);
    uint n = h->points;
    uint a = uint(i.y) * n + uint(i.x);
    uint4 c = uint4(h->colours[a], h->colours[a + 1u], h->colours[a + n], h->colours[a + n + 1u]);
    float3 c00 = float3(c.x & 255u, (c.x >> 8) & 255u, (c.x >> 16) & 255u);
    float3 c10 = float3(c.y & 255u, (c.y >> 8) & 255u, (c.y >> 16) & 255u);
    float3 c01 = float3(c.z & 255u, (c.z >> 8) & 255u, (c.z >> 16) & 255u);
    float3 c11 = float3(c.w & 255u, (c.w >> 8) & 255u, (c.w >> 16) & 255u);
    float3 srgb = lerp(lerp(c00, c10, f.x), lerp(c01, c11, f.x), f.y) / 255.0;
    return pow(srgb, 2.2);
}

// How far along `d` from `o` a ray meets the horizon, in metres: from where it leaves the square the rings draw, where
// it starts inside it, stepping over each square of cells it passes over whole, a level coarser after each and finer
// where it may meet the ground, then halving the step it met it in. False where it meets none.
bool voxelHorizonTrace(VoxelHorizon* h, float3 o, float3 d, out float t)
{
    t = 0.0;
    float span = float(h->points - 1u) * h->cell;
    float2 inv = 1.0 / select(abs(d.xz) < 1e-8, float2(1e-8), d.xz);
    // Within the whole square of points.
    float2 a = (h->origin - o.xz) * inv;
    float2 b = (h->origin + span - o.xz) * inv;
    float t0 = max(max(min(a.x, b.x), min(a.y, b.y)), 0.0);
    float t1 = min(max(a.x, b.x), max(a.y, b.y));
    // From where it leaves the rings' square, where it starts in it.
    float2 lo = h->middle - h->inside;
    float2 hi = h->middle + h->inside;
    if (all(o.xz > lo) && all(o.xz < hi))
    {
        float2 ea = (lo - o.xz) * inv;
        float2 eb = (hi - o.xz) * inv;
        t0 = max(t0, min(max(ea.x, eb.x), max(ea.y, eb.y)));
    }
    // Under the highest of it, all the way.
    float top = h->maxes[horizonLevelAt(h, h->levels - 1u)];
    if (d.y >= 0.0 && o.y + d.y * t0 > top)
    {
        return false;
    }
    if (d.y < 0.0 && o.y > top)
    {
        t0 = max(t0, (top - o.y) / d.y);
    }
    if (t0 >= t1)
    {
        return false;
    }
    uint level = 0u;
    float s = t0;
    for (uint taken = 0u; taken < HORIZON_MOST_STEPS && s < t1; taken++)
    {
        float3 p = o + d * s;
        float size = h->cell * float(1u << level);
        uint tiles = (h->points - 1u) >> level;
        // Just over a border it has crossed, rounding can put it back in the square it left, and it would go on there
        // by a hair a step until its steps ran out: on a border, the square it goes on into.
        float2 tile = clamp(floor((p.xz - h->origin) / size + sign(d.xz) * 1e-3), 0.0, float(tiles - 1u));
        float2 low = h->origin + tile * size;
        float2 ta = (low - o.xz) * inv;
        float2 tb = (low + size - o.xz) * inv;
        float leave = min(min(max(ta.x, tb.x), max(ta.y, tb.y)), t1);
        float highest = h->maxes[horizonLevelAt(h, level) + uint(tile.y) * tiles + uint(tile.x)];
        float lowest = min(p.y, o.y + d.y * leave);
        if (lowest > highest)
        {
            s = leave + 1e-4 * leave + 0.01;
            level = min(level + 1u, h->levels - 1u);
            continue;
        }
        if (level > 0u)
        {
            level--;
            continue;
        }
        // A cell it may meet the ground in: looked at a few times across it, then halved to where it meets it.
        float before = s;
        for (uint k = 1u; k <= 4u; k++)
        {
            float at = lerp(s, leave, float(k) / 4.0);
            float3 q = o + d * at;
            if (q.y <= voxelHorizonHeight(h, q.xz))
            {
                float near = before;
                float far = at;
                for (uint halving = 0u; halving < HORIZON_HALVINGS; halving++)
                {
                    float mid = 0.5 * (near + far);
                    float3 m = o + d * mid;
                    if (m.y <= voxelHorizonHeight(h, m.xz))
                    {
                        far = mid;
                    }
                    else
                    {
                        near = mid;
                    }
                }
                t = far;
                return true;
            }
            before = at;
        }
        s = leave + 1e-4 * leave + 0.01;
    }
    return false;
}

struct VoxelOut
{
    float4 color : SV_Target0;
    float2 velocity : SV_Target1;
    float depth : SV_Depth;
};

// How many times coarser than its pixel the walk towards the sun from water of voxels goes, and grows coarser for
// each metre it goes: the water's own shadow, cheaply.
static const float VOXEL_WATER_SHADOW_COARSER = 3.0;

// A voxel of water the view meets at `hit`, seen through pixel `pixel` along `d`. Its colour is its shade, as deep as
// the water is over the ground there (src/voxel_volume/rivers.rs), lit by the sky and the sun as the body of the water
// scatters it; over that it reflects the sky and what stands round it, glints, and ripples drifting across it. The
// sides of its steps, where its top drops a voxel, are lit as its top, so a sloping river reads as one surface. Foam
// where it meets the bank, coming and going.
VoxelOut voxelWaterLit(Frame* frame, float2 pixel, float3 d, VoxelHit hit)
{
    VoxelVolumes* volumes = voxelVolumes();
    VoxelVolume volume = volumes->volumes[hit.volume];
    float3 from = voxelOrigin(frame, pixel);
    float3 world = from + d * hit.metres;
    float3 face = voxelNormal(volume, hit, d);
    float3 l = -frame->sunDirection;
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float footScale = voxelPixelAngle(frame, pixel) * volumes->lodScale;
    // A step's side: open in front of it, and water under what is in front.
    bool top = face.y > 0.5;
    if (!top && hit.level == 0 && abs(face.y) < 0.5)
    {
        int3 ahead = hit.cell + int3(face);
        top = voxelKindAt(volume, ahead) == 0u && voxelKindAt(volume, ahead - int3(0, 1, 0)) == 1u;
    }
    float3 lightFace = top ? float3(0.0, 1.0, 0.0) : face;
    float shadow = sunShadow(frame, world, lightFace);
    // The voxels' shadows pass walked to the sun from this pixel, as below, where it is drawn.
    if (shadow > 0.0 && volumes->shadowMask != NO_TEXTURE)
    {
        shadow *= textures[NonUniformResourceIndex(volumes->shadowMask)].Load(int3(int2(pixel), 0)).r;
    }
    else if (shadow > 0.0)
    {
        VoxelHit blocked;
        VoxelHit wetHit;
        float wetThrough;
        // Started a cell of the level it walks at out from its face, as the ground's shadow rays are (voxelLift): the
        // view walks water voxel by voxel however far off, but a walk of groups or bricks started on the water would
        // meet the water's own brick, the bed and bank in it, and shadow the water from where its pixels cross a
        // brick's size, in a straight line with steps. A level early, from half its size, as the walk grows coarser
        // as it goes and would reach it in the water's own brick.
        float foot = hit.metres * footScale * VOXEL_WATER_SHADOW_COARSER;
        float walk = foot / volume.voxel;
        uint level = max(hit.level, walk >= 4.0 ? 2u : (walk >= 1.0 ? 1u : 0u));
        float3 off = world + face * voxelLift(level) * volume.voxel;
        if (voxelsTraceDry(volumes, off, l, 0.0, VOXEL_SHADOW_REACH, foot, footScale * VOXEL_WATER_SHADOW_COARSER, 2, volume.voxel, blocked, wetThrough, wetHit, false, true))
        {
            shadow = 0.0;
        }
    }
    float t = frame->time;
    float3 normal = lightFace;
    if (top)
    {
        // Ripples drifting across it smoothly, whatever voxels they cross.
        float2 slope = float2(0.0);
        for (uint k = 0; k < 3; k++)
        {
            float size = 0.9 / float(1u << k);
            float2 p = world.xz / size + float2(t * 0.35, t * 0.22) * float(k + 1) + float(k) * 17.0;
            float e = 0.05;
            float c = voxelWaterNoise(p);
            slope += float2(voxelWaterNoise(p + float2(e, 0.0)) - c, voxelWaterNoise(p + float2(0.0, e)) - c) / e * (0.05 / float(k + 1));
        }
        normal = normalize(float3(-slope.x, 1.0, -slope.y));
    }
    float3 body = voxelColour(volume, hit);
    Surface s;
    s.normal = normal;
    s.view = -d;
    s.roughness = 0.06;
    s.diffuse = float3(0.0);
    s.f0 = float3(0.02);
    float3 ambient = ambientLight(frame, world, s, sunLight, atmosphere);
    float nv = saturate(dot(normal, -d));
    float fresnel = 0.02 + 0.98 * pow(1.0 - nv, 5.0);
    float found;
    float3 reflected = environmentReflection(frame, pixel, world, normal, reflect(d, normal), s.roughness, ambient, atmosphere, found);
    float3 under = body * (ambient * 0.8 + sunLight * shadow * saturate(l.y) * 0.5 / PI);
    float3 color = under * (1.0 - fresnel) + reflected * fresnel;
    Surface glint = s;
    glint.roughness = 0.12;
    color += shade(glint, l, sunLight) * shadow;
    // Churned where a waterfall lands: its last two shades, white foam coming and going over it.
    if (hit.level == 0)
    {
        uint material = voxelMaterialOf(volume, hit.brick, hit.cell);
        if (material + 3u >= volume.water + volume.shades)
        {
            float boil = voxelWaterNoise(float2(hit.cell.xz) * 0.6 + float2(t * 1.7, -t * 1.3) + float(hit.cell.y) * 0.3);
            float3 foamLit = 0.9 * (ambient + sunLight * shadow * saturate(l.y + 0.3) / PI);
            color = lerp(color, foamLit, smoothstep(0.2, 0.55, boil) * (material + 2u == volume.water + volume.shades ? 1.0 : 0.6));
        }
    }
    if (hit.level == 0 && top)
    {
        float edges = 0.0;
        for (uint k = 0; k < 4; k++)
        {
            int3 o = k == 0 ? int3(1, 0, 0) : (k == 1 ? int3(-1, 0, 0) : (k == 2 ? int3(0, 0, 1) : int3(0, 0, -1)));
            edges += voxelKindAt(volume, hit.cell + o) == 2u ? 1.0 : 0.0;
        }
        float churn = voxelWaterNoise(float2(hit.cell.xz) * 0.45 + float2(t * 0.6, -t * 0.45));
        float foam = saturate(edges * 0.5) * step(0.4, churn);
        float3 foamLit = 0.85 * (ambient + sunLight * shadow * saturate(l.y + 0.3) / PI);
        color = lerp(color, foamLit, foam);
    }
    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), hit.metres);
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), world, color);
    VoxelOut o;
    o.color = float4(color, 1.0);
    float4 was = float4(voxelWasAt(volumes->volumes[hit.volume], world), 1.0);
    o.velocity = motion(transform(frame->unjitteredViewProj, float4(world, 1.0)), transform(frame->prevViewProj, was));
    o.depth = voxelLitDepth(frame, world);
    return o;
}

[shader("fragment")]
VoxelOut voxelOpaque(VoxelVertex input)
{
    Frame* frame = push.frame;
    float2 pixel = input.position.xy;
    float3 d;
    VoxelHit hit;
    VoxelVolumes* volumes = voxelVolumes();
    // What the depth pass met here this frame, where it kept it; else the ray walked again.
    uint4 seen = uint4(0);
    if (volumes->seenOn != 0u)
    {
        uint2 at = uint2(pixel);
        seen = volumes->seen[at.y * volumes->seenWidth + at.x];
    }
    if (seen.w == frame->frameIndex + 1)
    {
        d = voxelRay(frame, pixel);
        hit = (VoxelHit)0;
        hit.cell = int3(seen.x & 0xFFFFu, seen.x >> 16, seen.y & 0xFFFFu);
        hit.level = (seen.y >> 16) & 3u;
        hit.axis = int((seen.y >> 18) & 3u) - 1;
        hit.volume = seen.y >> 20;
        hit.metres = asfloat(seen.z);
        hit.brick = voxelBrickAt(volumes->volumes[hit.volume], hit.cell >> 3);
    }
    else if (!voxelPlainPixel(frame, pixel, d, hit))
    {
        float far = 0.0;
        VoxelHorizon* horizon = volumes->horizon;
        bool seesHorizon = false;
        if (horizon != nullptr)
        {
            seesHorizon = voxelHorizonTrace(horizon, voxelOrigin(frame, pixel), d, far);
        }
        if (!seesHorizon)
        {
            discard;
            return (VoxelOut)0;
        }
        return voxelHorizonLit(frame, pixel, d, far);
    }
    VoxelVolume volume = volumes->volumes[hit.volume];
    if (voxelWaterOf(volume, hit))
    {
        return voxelWaterLit(frame, pixel, d, hit);
    }
    float3 world = voxelOrigin(frame, pixel) + d * hit.metres;
    float3 normal = voxelNormal(volume, hit, d);
    float3 albedo = voxelColour(volume, hit);
    // A voxel that glows, as a lantern's flame does, shines with its own light.
    float glows = 0.0;
    if (hit.level == 0u && hit.brick >= 0)
    {
        uint* bits = volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS;
        if ((bits[19] & VOXEL_GLOWS) != 0u)
        {
            glows = float(voxelPlaceKind(volume, voxelPlaceAt(volume, bits, hit.cell & 7)) >> 4) / 15.0;
        }
    }

    // Matte unless its kind of ground or paving is given a finish: then as polished stone at most.
    float2 finish = voxelFinishLook(voxelFinishOf(volume, hit));
    bool reflects = finish.y > 0.0;
    Surface s;
    s.normal = normal;
    s.view = -d;
    s.roughness = clamp(smoothedRoughness(frame, normal, finish.x), 0.045, 1.0);
    s.diffuse = albedo;
    s.f0 = float3(0.04 * finish.y);

    bool facingSun = dot(normal, -frame->sunDirection) > 0.0;
    // The occlusion worked out on the screen from the depths round a pixel goes as a voxel shrinks to a pixel:
    // smaller, the depths round it are a voxel's here and another's there, which it takes for creases, darkest where
    // the voxels are least; and where two rings blend, their ground lies up to half a voxel apart. Its share by how
    // many pixels a voxel is across, from all at three to none at one. (The contact shadows carry the voxels' traced
    // shadows, and stay.)
    float voxelPixels = volume.voxel / max(hit.metres * voxelPixelAngle(frame, pixel), 1e-6);
    float onScreen = saturate((voxelPixels - 1.0) * 0.5);
    float shadow = facingSun ? min(sunShadow(frame, world, normal), contactShadow(frame, pixel)) : 0.0;
    // The voxels are in no shadow map: their shadow on themselves, and on each other, is traced through them, by the
    // voxels' shadows pass where it is drawn (read with the contact shadows), else here.
    float3 voxelTint = 1.0;
    if (shadow > 0.0 && volumes->shadowMask == NO_TEXTURE)
    {
        float3 from = world;
        float3 away = normal;
        float lift;
        voxelShadowStart(volume, hit, d, from, away, lift);
        if (voxelSunBlocked(frame, volumes, pixel, from, away, hit.metres, lift, volume.voxel, voxelTint))
        {
            shadow = 0.0;
        }
    }
    // Foliage's mask holds the share of the sun that comes through the foliage between: its own face takes the sun
    // straight only where none was in the way, the rest it scatters (voxelFoliageScatter).
    if (shadow > 0.0 && volumes->shadowMask != NO_TEXTURE && hit.brick >= 0
        && voxelFoliageBrick(volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS))
    {
        shadow *= step(0.99, textures[NonUniformResourceIndex(volumes->shadowMask)].Load(int3(int2(pixel), 0)).r);
    }
    float2 blockLit = float2(1.0, 0.0);
    float4 blockGlow = 0.0;
    bool blockLitHere = blockLightAround(world + normal * 0.3, blockLit, blockGlow);
    if (blockLitHere)
    {
        shadow *= blockSunShare(blockLit.x, sunShadowsReach(frame, world));
    }
    // Else by the light kept round the camera for the voxels: their traced shadows keep the sun out.
    else
    {
        blockLitHere = voxelLitAround(world, normal, blockLit, blockGlow);
    }
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float3 sunThrough = sunLight * sunCookieAt(frame, world);
    sunThrough *= glassSun(frame, world, normal);
    // Through glass of voxels, its colour.
    sunThrough *= volumes->shadowMask == NO_TEXTURE ? voxelTint : voxelSunTint(pixel);
    float3 skyUnder;
    WaterOver water = waterOverAt(frame, world);
    sunThrough *= underwaterSunUnder(frame, world, water, skyUnder);
    float3 color = shade(s, -frame->sunDirection, sunThrough) * shadow;
    color += shadowTint(frame, s, -frame->sunDirection, sunThrough, shadow);
    color += voxelFoliageScatter(frame, volume, hit, pixel, d, normal, albedo) * sunThrough;

    float viewDepth = dot(world - frame->cameraPosition, frame->cameraForward);
    uint cluster = clusterAt(frame, pixel, viewDepth);
    uint clusterBase = cluster * (frame->clusterMaxLights + 1);
    uint clusterLights = buffers()->clusters[clusterBase];
    for (uint i = 0; i < clusterLights; i++)
    {
        uint light = buffers()->clusters[clusterBase + 1 + i];
        // Not through the voxels, but through their glass, taking its colour.
        float3 through = voxelLampThrough(pixel, i);
        if (all(through <= 0.0))
        {
            continue;
        }
        float3 wet = lampThroughWater(frame, buffers()->lights[light].position, world, water) * through;
        color += shadeLocalLight(s, buffers()->lights[light], world) * wet;
    }

    float3 ambient = ambientLight(frame, world, s, sunLight, atmosphere);
    if (blockLitHere)
    {
        ambient = ambient * blockSkyShare(blockLit.x, blockGlow.w) + blockGlow.rgb * blockGlowShare(blockLit.y);
    }
    ambient *= skyUnder;
    float nv = saturate(dot(s.normal, s.view));
    Occlusion occlusion = ambientOcclusion(frame, pixel, nv, s.roughness);
    occlusion.diffuse = lerp(1.0, occlusion.diffuse, onScreen);
    occlusion.specular = lerp(1.0, occlusion.specular, onScreen);
    color += ambient * s.diffuse * occlusion.diffuse;
    // What it reflects of its surroundings, where it reflects at all.
    if (reflects)
    {
        float3 ambientFresnel = s.f0 + (max(float3(1.0 - s.roughness), s.f0) * finish.y - s.f0) * pow(1.0 - nv, 5.0);
        float found;
        float3 reflected = environmentReflection(frame, pixel, world, s.normal, reflect(-s.view, s.normal), s.roughness, ambient, atmosphere, found);
        float specularOcclusion = lerp(occlusion.specular, 1.0, found);
        // As dark as the light kept round it leaves it, as a block's face is.
        if (blockLitHere)
        {
            float3 round = reflected * blockSkyShare(blockLit.x, blockGlow.w) + blockGlow.rgb * blockGlowShare(blockLit.y);
            reflected = lerp(round, reflected, found);
        }
        color += reflected * ambientFresnel * (1.0 - s.roughness * 0.7) * specularOcclusion;
    }
    color += albedo * glows * glows * VOXEL_GLOW_SHINE;

    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), hit.metres);
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), world, color);
    if (frame->debugView == DEBUG_VIEW_NORMALS)
    {
        color = s.normal * 0.5 + 0.5;
    }
    else if (frame->debugView == DEBUG_VIEW_UNLIT)
    {
        color = albedo;
    }
    else if (frame->debugView == DEBUG_VIEW_AMBIENT_OCCLUSION)
    {
        color = occlusion.diffuse;
    }
    else if (frame->debugView == DEBUG_VIEW_LOD)
    {
        color = debugColor(hit.level) * (0.35 + 0.65 * shadow * saturate(dot(s.normal, -frame->sunDirection)));
    }

    // A voxel the wind moves goes under a tenth of a voxel a frame, too little for the anti-aliasing to smear: its
    // motion is its volume's and the camera's alone, which keeps the pass light.
    VoxelOut o;
    o.color = float4(color, 1.0);
    float4 was = float4(voxelWasAt(volumes->volumes[hit.volume], world), 1.0);
    o.velocity = motion(transform(frame->unjitteredViewProj, float4(world, 1.0)), transform(frame->prevViewProj, was));
    o.depth = voxelLitDepth(frame, world);
    return o;
}

// The horizon met `far` metres along `d` through `pixel`, lit as the voxels are, more simply: by the sun where the
// horizon does not shade itself, the sky's light and the GI, then hazed.
VoxelOut voxelHorizonLit(Frame* frame, float2 pixel, float3 d, float far)
{
    VoxelHorizon* h = voxelVolumes()->horizon;
    float3 world = voxelOrigin(frame, pixel) + d * far;
    // Its water lies level, the sky in it.
    bool wet = voxelHorizonDepth(h, world.xz) > HORIZON_WET;
    float3 normal = wet ? float3(0.0, 1.0, 0.0) : voxelHorizonNormal(h, world.xz);
    float3 albedo = voxelHorizonColour(h, world.xz);
    Surface s;
    s.normal = normal;
    s.view = -d;
    s.roughness = clamp(smoothedRoughness(frame, normal, 1.0), 0.045, 1.0);
    s.diffuse = albedo;
    s.f0 = float3(0.0);
    float3 l = -frame->sunDirection;
    float shadow = dot(normal, l) > 0.0 ? sunShadow(frame, world, normal) : 0.0;
    float blocked;
    if (shadow > 0.0 && voxelHorizonTrace(h, world + normal * h->cell * 0.25 + l * h->cell * 0.5, l, blocked))
    {
        shadow = 0.0;
    }
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float3 sunThrough = sunLight * sunCookieAt(frame, world);
    float3 color;
    if (wet)
    {
        // As the rings' water of voxels is lit: its body by the sky's light and the sun, the sky reflected over it
        // as much more as it is seen edge on, and the sun's glint.
        s.roughness = 0.06;
        s.diffuse = float3(0.0);
        s.f0 = float3(0.02);
        float3 ambient = ambientLight(frame, world, s, sunLight, atmosphere);
        float nv = saturate(dot(normal, -d));
        float fresnel = 0.02 + 0.98 * pow(1.0 - nv, 5.0);
        float3 reflected = reflectedSky(frame, reflect(d, normal), atmosphere, s.roughness);
        float3 under = albedo * (ambient * 0.8 + sunThrough * shadow * saturate(l.y) * 0.5 / PI);
        color = under * (1.0 - fresnel) + reflected * fresnel;
        Surface glint = s;
        glint.roughness = 0.12;
        color += shade(glint, l, sunThrough) * shadow;
    }
    else
    {
        color = shade(s, l, sunThrough) * shadow;
        color += shadowTint(frame, s, l, sunThrough, shadow);
        color += ambientLight(frame, world, s, sunLight, atmosphere) * s.diffuse;
    }
    if (atmosphere)
    {
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), far);
        color = color * haze.a + haze.rgb * skyLook(frame);
    }
    color = cloudsBefore(frame, pixel / float2(frame->viewport), world, color);
    if (frame->debugView == DEBUG_VIEW_NORMALS)
    {
        color = normal * 0.5 + 0.5;
    }
    else if (frame->debugView == DEBUG_VIEW_UNLIT)
    {
        color = albedo;
    }
    VoxelOut o;
    o.color = float4(color, 1.0);
    float4 at = float4(world, 1.0);
    o.velocity = motion(transform(frame->unjitteredViewProj, at), transform(frame->prevViewProj, at));
    o.depth = voxelLitDepth(frame, world);
    return o;
}

// ---------------------------------------------------------------- See-through voxels

// How rough glass is.
static const float VOXEL_GLASS_ROUGHNESS = 0.06;

struct VoxelGlassOut
{
    float4 color : SV_Target0;
    float depth : SV_Depth;
};

// How many panes of glass of voxels one behind another a pixel draws, nearest first.
static const uint VOXEL_GLASS_LAYERS = 4;

// How many places inside a pane of glass of voxels its light is gathered from, at most, one for each two voxels of it
// the ray passes through; and how much of the sun's light the glass scatters on towards the eye, every way and more
// seen looking towards the sun.
static const uint VOXEL_GLASS_SAMPLES = 4;
static const float VOXEL_GLASS_SCATTER = 1.0;
static const float VOXEL_GLASS_FORWARD = 2.0;

// A pane of glass of voxels the ray through `pixel` along `d` passed into `metres` out, across `axis` of `volume`, and
// left `leave` metres out, of colour and kind `packed`: lit as a body of glass, crystal or ice is. Its face reflects
// what is round it and glints in the sun; inside, as the light goes in deeper, the glass takes more of it, scattering
// it in its own colour, the sun's light most where the sun comes into it through the least glass, so it glows on its
// sunlit side and dims away from it. A quarter of a metre of it hides as much as its colour is solid, and lets light
// of its own colour through more than the rest, the more the thicker it is. Gathered from a few places along the ray
// inside, moved on a little each pixel and frame, which the anti-aliasing smooths. What it sends to the eye, worked
// out only where `lit`, and what of the light behind it gets through, each colour.
struct VoxelGlassLight
{
    float3 color;
    float3 through;
};

VoxelGlassLight voxelGlassLit(Frame* frame, VoxelVolumes* volumes, float2 pixel, float3 d, float metres, float leave, int axis, VoxelVolume volume, uint packed, bool lit)
{
    float3 eye = voxelOrigin(frame, pixel);
    float3 world = eye + d * metres;
    float3 normal = voxelFace(volume, axis, d);
    float3 albedo = pow(float3(packed & 255u, (packed >> 8) & 255u, (packed >> 16) & 255u) / 255.0, 2.2);
    float see = max(float(voxelKind(packed).x), 1.0);
    float density = -4.0 * log(see / 16.0);
    float thick = max(leave - metres, volume.voxel);
    float through = exp(-density * thick);
    float3 hue = albedo / max(max(albedo.r, albedo.g), max(albedo.b, 1e-3));
    float3 normalAt = voxelFace(volume, axis, d);
    float fresnel = 0.04 + 0.96 * pow(1.0 - saturate(dot(normalAt, -d)), 5.0);
    VoxelGlassLight light;
    light.through = (1.0 - fresnel) * pow(through, 1.0 + 1.5 * (1.0 - hue));
    light.color = 0.0;
    if (!lit)
    {
        return light;
    }

    Surface s;
    s.normal = normal;
    s.view = -d;
    s.roughness = VOXEL_GLASS_ROUGHNESS;
    s.diffuse = albedo;
    s.f0 = float3(0.04);
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float3 toSun = -frame->sunDirection;
    float shadow = dot(normal, toSun) > 0.0 ? sunShadow(frame, world, normal) : 0.0;
    float3 tint = 1.0;
    if (shadow > 0.0 && voxelSunBlocked(frame, volumes, pixel, world, normal, metres, 0.02 * volume.voxel, volume.voxel, tint))
    {
        shadow = 0.0;
    }
    float2 around = float2(1.0, 0.0);
    float4 glow = 0.0;
    bool litHere = voxelLitAround(world, normal, around, glow);
    float3 ambient = ambientLight(frame, world, s, sunLight, atmosphere);
    if (litHere)
    {
        ambient = ambient * blockSkyShare(around.x, glow.w) + glow.rgb * blockGlowShare(around.y);
    }
    // Its face: the sun's glint and what it reflects of its surroundings.
    Surface shine = s;
    shine.diffuse = 0.0;
    float3 color = shade(shine, toSun, sunLight * tint) * shadow;
    float found;
    float3 reflected = environmentReflection(frame, pixel, world, normal, reflect(d, normal), s.roughness, ambient, atmosphere, found);
    if (litHere)
    {
        float3 round = reflected * blockSkyShare(around.x, glow.w) + glow.rgb * blockGlowShare(around.y);
        reflected = lerp(round, reflected, found);
    }
    color += reflected * fresnel;
    // Inside: each stretch of the ray takes what the glass scatters there of the sun's light that reaches it through
    // the glass towards the sun, and of the light round it, as much as the glass before it lets it out.
    uint places = clamp(uint(ceil(thick / (2.0 * volume.voxel))), 1u, VOXEL_GLASS_SAMPLES);
    float jitter = frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715))) + 0.61803399 * float(frame->frameIndex & 63u));
    float phase = (VOXEL_GLASS_SCATTER + VOXEL_GLASS_FORWARD * pow(saturate(dot(d, toSun)), 4.0)) / PI;
    float3 inside = 0.0;
    for (uint k = 0; k < places; k++)
    {
        float a = thick * float(k) / float(places);
        float b = thick * float(k + 1) / float(places);
        float share = exp(-density * a) - exp(-density * b);
        float3 at = eye + d * (metres + lerp(a, b, jitter));
        VoxelHit up;
        bool met = voxelsTrace(volumes, at, toSun, 0.0, VOXEL_SHADOW_REACH, 0.0, 0.0, up, true);
        float sunIn = met ? 0.0 : exp(-density * max(up.glassOut, 0.0)) * sunShadow(frame, at, toSun);
        inside += share * (sunLight * sunIn * phase + ambient);
    }
    color += (1.0 - fresnel) * albedo * inside;
    if (atmosphere)
    {
        // The haze before it, over as much as it hides of what is behind it.
        float hides = 1.0 - dot(light.through, 1.0 / 3.0);
        float4 haze = aerialPerspectiveAt(frame, pixel / float2(frame->viewport), metres);
        color = color * haze.a + haze.rgb * skyLook(frame) * hides;
    }
    light.color = color;
    return light;
}

// The see-through voxels in view, over everything opaque drawn behind them: the first each pixel's ray passed
// through, as the depth pass found it, then those behind it, up to VOXEL_GLASS_LAYERS, found by walking on from each
// to the next glass in front of what is opaque there (`behind`, kept by voxelShadowFragment). What they send to the eye,
// each over those behind it, where `lit`, and what of the light behind them all gets through, each colour; and the
// nearest's depth. False where the pixel's ray passed no glass.
bool voxelGlassLayers(Frame* frame, float2 pixel, bool lit, out float3 color, out float3 through, out float depth)
{
    color = 0.0;
    through = 1.0;
    depth = 0.0;
    VoxelVolumes* volumes = voxelVolumes();
    uint2 at = uint2(pixel);
    uint4 glass = volumes->glassOn != 0u ? volumes->glass[at.y * volumes->seenWidth + at.x] : uint4(0);
    if (glass.w != frame->frameIndex + 1)
    {
        return false;
    }
    float nearest = asfloat(glass.x);
    float metres = nearest;
    int axis = int(glass.y & 3u) - 1;
    uint index = min(glass.y >> 4, volumes->count - 1);
    uint packed = glass.z;
    float3 d = voxelRay(frame, pixel);
    float3 eye = voxelOrigin(frame, pixel);
    // Kept by the voxels' shadows pass; without it, the nearest glass alone.
    float behind = volumes->shadowMask != NO_TEXTURE ? volumes->behind[at.y * volumes->seenWidth + at.x] : 0.0;
    float footScale = voxelPixelAngle(frame, pixel) * volumes->lodScale;
    for (uint layer = 0; layer < VOXEL_GLASS_LAYERS; layer++)
    {
        VoxelVolume volume = volumes->volumes[index];
        // On from a quarter of a voxel inside this pane: where the ray leaves it, and the next glass it enters.
        VoxelHit next;
        float start = metres + 0.25 * volume.voxel;
        voxelsTrace(volumes, eye, d, start, behind, 0.0, footScale, next, true, voxelRingBand(frame, pixel));
        float leave = next.glassOut >= 0.0 ? next.glassOut : max(behind, start);
        VoxelGlassLight light = voxelGlassLit(frame, volumes, pixel, d, metres, leave, axis, volume, packed, lit);
        color += through * light.color;
        through *= light.through;
        if (max(through.r, max(through.g, through.b)) < 0.02 || layer + 1 == VOXEL_GLASS_LAYERS || next.glassT < 0.0)
        {
            break;
        }
        metres = next.glassMetres;
        axis = next.glassAxis;
        index = next.glassVolume;
        packed = next.glassColour;
    }
    depth = voxelDepthOf(frame, eye + d * nearest);
    return true;
}

// The glass of voxels, drawn in two passes over what is behind it: this one multiplies it by what of each colour gets
// through the glass, as a red pane makes what is seen through it red; voxelGlass then adds what the glass sends to the
// eye.
[shader("fragment")]
VoxelGlassOut voxelGlassThrough(VoxelVertex input)
{
    float3 color;
    float3 through;
    float depth;
    if (!voxelGlassLayers(push.frame, input.position.xy, false, color, through, depth))
    {
        discard;
    }
    VoxelGlassOut o;
    o.color = float4(through, 1.0);
    o.depth = depth;
    return o;
}

[shader("fragment")]
VoxelGlassOut voxelGlass(VoxelVertex input)
{
    float3 color;
    float3 through;
    float depth;
    if (!voxelGlassLayers(push.frame, input.position.xy, true, color, through, depth))
    {
        discard;
    }
    VoxelGlassOut o;
    o.color = float4(color, 0.0);
    o.depth = depth;
    return o;
}

// ---------------------------------------------------------------- The voxels' shadows on everything

// Whether the sun reaches each pixel past the voxels, for whatever the depth passes drew there: voxels, models,
// blocks, terrain and grass alike, 1 lit and 0 in a voxel's shadow, which their lighting reads with the contact
// shadows (contactShadow). The voxels are in no shadow map, so their shadow is traced from each pixel instead, through
// them towards the sun: from a voxel as its own lighting did, from anything else a voxel and a half out from its
// surface, or more where a pixel is wider. push.textures holds the depth and the depth passes' surfaces.
// Where the depth passes drew at `pixel`, for the voxels' shadows: false over the sky. From a voxel the depth pass
// met there, where nothing drawn after it is nearer, where its ray met it and its side, `near` its voxel's size, and
// its shadow rays `lift` out as its own lighting started them, and whether it is `water`; from anything else, its
// surface, a voxel and a half out, or more where a pixel is wider.
bool voxelShadowPixel(Frame* frame, VoxelVolumes* volumes, float2 pixel, out float3 world, out float3 normal, out float metres, out float lift, out float near, out bool water)
{
    water = false;
    int2 at = int2(pixel);
    world = 0.0;
    normal = float3(0.0, 1.0, 0.0);
    metres = 0.0;
    lift = 0.0;
    near = 0.0;
    float depth = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(at, 0)).r;
    if (depth <= 0.0)
    {
        return false;
    }
    float3 eye = voxelOrigin(frame, pixel);
    float3 d = voxelRay(frame, pixel);
    float2 ndc = pixel / float2(frame->viewport) * 2.0 - 1.0;
    float4 placed = transform(frame->invViewProj, float4(ndc, depth, 1.0));
    world = placed.xyz / placed.w;
    metres = length(world - eye);
    float2 folded = textures[NonUniformResourceIndex(push.textures.y)].Load(int3(at, 0)).rg;
    normal = octDecode(folded * 2.0 - 1.0);
    float finest = volumes->volumes[volumes->count - 1].voxel;
    lift = max(1.5 * finest, 2.0 * metres * voxelPixelAngle(frame, pixel));
    if (volumes->seenOn != 0u)
    {
        uint4 seen = volumes->seen[uint(at.y) * volumes->seenWidth + uint(at.x)];
        float met = asfloat(seen.z);
        uint volume = seen.y >> 20;
        float voxel = volumes->volumes[min(volume, volumes->count - 1)].voxel;
        if (seen.w == frame->frameIndex + 1 && abs(met - metres) < 0.01 * metres + 2.0 * voxel)
        {
            VoxelHit hit = (VoxelHit)0;
            hit.cell = int3(seen.x & 0xFFFFu, seen.x >> 16, seen.y & 0xFFFFu);
            hit.level = (seen.y >> 16) & 3u;
            hit.axis = int((seen.y >> 18) & 3u) - 1;
            VoxelVolume of = volumes->volumes[min(volume, volumes->count - 1)];
            hit.brick = hit.level == 0u ? -1 : voxelBrickAt(of, hit.cell >> 3);
            normal = hit.axis >= 0 ? voxelNormal(of, hit, d) : float3(0.0);
            world = eye + d * met;
            metres = met;
            near = voxel;
            // Water's ray starts a cell of the level its walk goes by out, a level early, as voxelWaterLit's own did,
            // from the middle of the group or brick met: started on the water, a walk of groups or bricks meets the
            // water's own brick, its bed in it, and the water shadows itself.
            VoxelHit wet = hit;
            wet.brick = voxelBrickAt(of, hit.cell >> 3);
            water = voxelWaterOf(of, wet);
            if (water)
            {
                if (hit.level != 0u && hit.axis >= 0)
                {
                    int shift = hit.level == 1u ? 1 : 3;
                    float3 middle = float3((hit.cell >> shift) << shift) + 0.5 * float(1 << shift);
                    world = of.corner + voxelOutOf(of, middle * voxel);
                }
                float walk = metres * voxelPixelAngle(frame, pixel) * volumes->lodScale / voxel;
                lift = voxelLift(walk >= 4.0 ? 2u : (walk >= 1.0 ? 1u : 0u)) * voxel;
            }
            else
            {
                voxelShadowStart(of, hit, d, world, normal, lift);
            }
        }
    }
    return true;
}

// Whether the sun reaches each pixel past the voxels, and the colour of the glass of voxels it came through, for
// whatever the depth passes drew there: voxels, models, blocks, terrain and grass alike, 1 lit and 0 in a voxel's
// shadow, which their lighting reads with the contact shadows (contactShadow). The voxels are in no shadow map, so
// their shadow is traced from each pixel instead, through them towards the sun. push.textures holds the depth and the
// depth passes' surfaces.
[shader("fragment")]
float4 voxelShadowFragment(VoxelVertex input) : SV_Target
{
    Frame* frame = push.frame;
    VoxelVolumes* volumes = voxelVolumes();
    float3 world;
    float3 normal;
    float metres;
    float lift;
    float near;
    bool water;
    float2 pixel = input.position.xy;
    bool drawn = voxelShadowPixel(frame, volumes, pixel, world, normal, metres, lift, near, water);
    // Where the pixel's ray passed glass of voxels, how far off what is opaque behind it is, for the glass pass.
    uint2 at = uint2(pixel);
    if (volumes->glassOn != 0u && volumes->glass[at.y * volumes->seenWidth + at.x].w == frame->frameIndex + 1)
    {
        volumes->behind[at.y * volumes->seenWidth + at.x] = drawn ? metres : 1e9;
    }
    if (!drawn || dot(frame->sunColor, frame->sunColor) <= 0.0)
    {
        return 1.0;
    }
    // Foliage the depth pass met here takes the sun through the foliage between, on every side, as light scattered on
    // through leaves and grass: red holds how much of it gets there, VOXEL_FOLIAGE_PASSES for each voxel passed.
    uint foliage = near > 0.0 && !water ? voxelFoliageSeen(frame, volumes, pixel) : 0u;
    if ((foliage == 2u && metres < VOXEL_LEAVES_THROUGH_FAR) || (foliage == 1u && metres < VOXEL_GRASS_THROUGH_FAR))
    {
        VoxelHit walked;
        VoxelHit wetHit;
        float wetThrough;
        float foot = metres * voxelPixelAngle(frame, pixel) * volumes->lodScale;
        bool met = voxelsTraceDry(volumes, world + normal * lift, -frame->sunDirection, 0.0, VOXEL_SHADOW_REACH, foot, 0.0, 3, near, walked, wetThrough, wetHit, true, true);
        float through = met ? 0.0 : pow(VOXEL_FOLIAGE_PASSES, walked.foliage);
        return float4(through, met ? 1.0 : voxelGlassTint(walked));
    }
    // Water's step sides are lit as its top (voxelWaterLit), whichever way they face.
    if (!water && dot(normal, -frame->sunDirection) <= 0.0)
    {
        return 1.0;
    }
    float3 tint;
    bool blocked = voxelSunBlocked(frame, volumes, pixel, world, normal, metres, lift, near, tint);
    return blocked ? float4(0.0, 1.0, 1.0, 1.0) : float4(1.0, tint);
}

// Whether the voxel the depth pass met at `pixel` this frame is foliage: 2 in a brick of leaves, 1 of grass and flowers,
// 0 for anything else.
uint voxelFoliageSeen(Frame* frame, VoxelVolumes* volumes, float2 pixel)
{
    uint2 at = uint2(pixel);
    uint4 seen = volumes->seen[at.y * volumes->seenWidth + at.x];
    if (volumes->seenOn == 0u || seen.w != frame->frameIndex + 1)
    {
        return 0u;
    }
    VoxelVolume volume = volumes->volumes[min(seen.y >> 20, volumes->count - 1)];
    int3 cell = int3(seen.x & 0xFFFFu, seen.x >> 16, seen.y & 0xFFFFu);
    int brick = voxelBrickAt(volume, cell >> 3);
    if (brick < 0)
    {
        return 0u;
    }
    uint* bits = volume.bricks + uint(brick) * VOXEL_BRICK_WORDS;
    return voxelFoliageBrick(bits) && voxelFoliageVoxel(volume, bits, cell & 7) ? (voxelLeafBrick(bits) ? 2u : 1u) : 0u;
}

// Whether a brick of foliage is of leaves, rather than grass and flowers: a print's foliage is taken as leaves.
bool voxelLeafBrick(uint* bits)
{
    return (bits[19] & VOXEL_LEAFY) != 0u || ((bits[19] >> VOXEL_SWAY_SHIFT) & 3u) >= VOXEL_SWAY_LEAVES;
}

// Of the sun's light, what a voxel of foliage the view meets at `hit` along `d` sends on to the eye of what came into
// the foliage and was scattered on through it, on whichever side it is seen: as much as the voxels' shadows pass
// found came through the foliage towards the sun: on the sides the sun doesn't light, a share every way, and more
// seen looking towards the sun, taking the voxel's colour once more for each voxel of foliage it came through. None
// for anything else.
static const float VOXEL_FOLIAGE_SCATTER = 0.2;
static const float VOXEL_FOLIAGE_FORWARD = 0.6;

float3 voxelFoliageScatter(Frame* frame, VoxelVolume volume, VoxelHit hit, float2 pixel, float3 d, float3 normal, float3 albedo)
{
    VoxelVolumes* volumes = voxelVolumes();
    if (volumes->shadowMask == NO_TEXTURE || hit.brick < 0
        || !voxelFoliageBrick(volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS)
        || !voxelFoliageVoxel(volume, volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS, hit.cell & 7))
    {
        return 0.0;
    }
    float near = voxelLeafBrick(volume.bricks + uint(hit.brick) * VOXEL_BRICK_WORDS)
        ? 1.0 - smoothstep(VOXEL_LEAVES_THROUGH_NEAR, VOXEL_LEAVES_THROUGH_FAR, hit.metres)
        : 1.0 - smoothstep(VOXEL_GRASS_THROUGH_NEAR, VOXEL_GRASS_THROUGH_FAR, hit.metres);
    if (near <= 0.0)
    {
        return 0.0;
    }
    float through = textures[NonUniformResourceIndex(volumes->shadowMask)].Load(int3(int2(pixel), 0)).r;
    if (through <= 0.0)
    {
        return 0.0;
    }
    float passed = log(through) / log(VOXEL_FOLIAGE_PASSES);
    float3 hue = albedo / max(max(albedo.r, albedo.g), max(albedo.b, 1e-3));
    float toward = pow(saturate(dot(d, -frame->sunDirection)), 2.0);
    float nl = dot(normal, -frame->sunDirection);
    // A face the sun lights straight, through no foliage, is lit as any other: nothing came through to it.
    float came = nl > 0.0 ? saturate(passed) : 1.0;
    float unlit = 1.0 - saturate(nl);
    return albedo * pow(hue, passed) * through * came * near * (VOXEL_FOLIAGE_SCATTER * unlit + VOXEL_FOLIAGE_FORWARD * toward);
}

// Whether a brick, by its marks, is foliage: leaves, or grass and flowers.
bool voxelFoliageBrick(uint* bits)
{
    return (bits[19] & VOXEL_LEAFY) != 0u || ((bits[19] >> VOXEL_SWAY_SHIFT) & 3u) != 0u;
}

// Which of the first VOXEL_LAMP_BITS lamps of each pixel's cluster a voxel stands in the way of, a bit each, as a whole
// number in red, for whatever the depth passes drew there: each lamp whose light reaches it traced to through the
// voxels. Green holds which came through glass of voxels, and blue the colour of the first of those's glass, eight
// bits a channel, which all of them take. At half the picture's size, each texel for the pixel at its corner, as a
// lamp's shadow is softer than the sun's.
[shader("fragment")]
float4 voxelLampShadowFragment(VoxelVertex input) : SV_Target
{
    Frame* frame = push.frame;
    VoxelVolumes* volumes = voxelVolumes();
    float2 pixel = floor(input.position.xy) * 2.0 + 0.5;
    float depth = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(int2(pixel), 0)).r;
    if (depth <= 0.0)
    {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    uint cluster = clusterAt(frame, pixel, viewDepthOf(frame, depth));
    uint clusterBase = cluster * (frame->clusterMaxLights + 1);
    uint count = min(buffers()->clusters[clusterBase], VOXEL_LAMP_BITS);
    float3 world;
    float3 normal;
    float metres;
    float lift;
    float near;
    bool water;
    if (count == 0u || !voxelShadowPixel(frame, volumes, pixel, world, normal, metres, lift, near, water))
    {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    uint bits = 0;
    uint glassBits = 0;
    float3 tint = 1.0;
    for (uint i = 0; i < count; i++)
    {
        Light light = buffers()->lights[buffers()->clusters[clusterBase + 1 + i]];
        VoxelHit walked;
        if (voxelLampBlocked(frame, volumes, pixel, world, normal, metres, lift, near, light, walked))
        {
            bits |= 1u << i;
        }
        else if (walked.glassT >= 0.0)
        {
            if (glassBits == 0u)
            {
                tint = voxelGlassTint(walked);
            }
            glassBits |= 1u << i;
        }
    }
    uint3 packed = uint3(round(saturate(tint) * 255.0));
    return float4(float(bits), float(glassBits), float(packed.r | (packed.g << 8) | (packed.b << 16)), 0.0);
}

// ---------------------------------------------------------------- The sun's shadows of the voxels, from above

// Whether the sun reaches each place round the camera past the voxels, for what has no pixel of the depth passes of
// its own: fog, particles and water. A ray from each texel of a square VOXEL_SUN_MAP_SPAN metres a side, facing the
// sun VOXEL_SUN_MAP_HEIGHT metres towards it from the camera, walked towards the ground through the voxels at a
// group's or a brick's level, keeping how far it went (voxelSunLit in common.slang reads it).
[shader("compute")]
[numthreads(8, 8, 1)]
void voxelSunMap(uint3 id: SV_DispatchThreadID)
{
    Frame* frame = push.frame;
    VoxelVolumes* volumes = voxelVolumes();
    if (any(id.xy >= VOXEL_SUN_MAP) || volumes->sunMapOn == 0u)
    {
        return;
    }
    float3 origin;
    float3 right;
    float3 up;
    voxelSunMapBasis(frame, origin, right, up);
    float texel = VOXEL_SUN_MAP_SPAN / float(VOXEL_SUN_MAP);
    float2 at = (float2(id.xy) + 0.5) * texel - 0.5 * VOXEL_SUN_MAP_SPAN;
    float3 from = origin + right * at.x + up * at.y;
    VoxelHit hit;
    VoxelHit wetHit;
    float wetThrough;
    float reach = 2.0 * VOXEL_SUN_MAP_HEIGHT;
    bool met = voxelsTraceDry(volumes, from, frame->sunDirection, 0.0, reach, texel, 0.0, 2, 0.0, hit, wetThrough, wetHit, false, true);
    volumes->sunMap[id.y * VOXEL_SUN_MAP + id.x] = met ? hit.metres : 1e9;
}

// ---------------------------------------------------------------- The light kept round the camera

// Light from the sky and from glowing voxels, kept round the camera a cell a brick (src/voxel_volume/light.rs), as the
// light kept for blocks is a byte a block: the sky's falls straight down through open air, and both spread a step less
// a cell sideways, up, and through what lets only some through, so a cellar and a room under a roof are dark but for
// what comes in at their doors and windows and their lanterns. What lets light through a cell is worked out from its
// brick's voxels each frame (voxelLightCells), then the light is spread a few steps a frame (voxelLightSpread), from
// last frame's moved as the camera moved.

// The glow of a level, a fifteenth of the most for a level as blocks' light, falls a level a metre: a thirtieth a cell.
static const float VOXEL_LIGHT_STEP = 1.0 / 30.0;
// Its second word, over its glow's colour: how brightly it glows, and whether the sky is open over it, for the top row.
// And whether the sky reaches it straight down, open all the way (voxelLightSky).
static const uint VOXEL_CELL_GLOW_SHIFT = 16u;
static const uint VOXEL_CELL_SKY = 1u << 20;
static const uint VOXEL_CELL_OPEN_SKY = 1u << 21;

struct VoxelLightGrid
{
    // The volumes, at their own places.
    VoxelVolumes* volumes;
    uint* lightA;
    uint* lightB;
    uint2* cells;
    float3 corner;
    float cell;
    int3 size;
    uint pad;
    // Where cell 0 was last frame, less where it is now, in cells; and whether last frame's light is to be read.
    int3 moved;
    uint kept;
};

VoxelLightGrid* voxelLightGrid()
{
    return (VoxelLightGrid*)(uint64_t(push.textures.x) | (uint64_t(push.textures.y) << 32));
}

// Whether a ring of an endless volume leaves the column at `middle` to another: in its hole, which the finer ring
// draws, or past its outer box. Near the camera, where the light is kept, the finest ring has placed all its columns
// but straight after a jump, so the columns the finer ring has placed past its hole are not looked for.
bool voxelRingLeaves(VoxelVolume volume, float3 middle)
{
    float2 at = (middle.xz - volume.corner.xz) / volume.voxel;
    bool inHole = volume.hole.z > volume.hole.x && all(at > volume.hole.xy) && all(at < volume.hole.zw);
    bool inside = volume.outer.z <= volume.outer.x || (all(at > volume.outer.xy) && all(at < volume.outer.zw));
    return inHole || !inside;
}

// The voxels of the cell round `middle`, of all the volumes, as one brick's bits, see-through voxels left out: none
// where no volume has a brick there. A volume keeps only the voxels of its ground that open air is beside, so what is
// past the sides of a volume's window or under its floor, with no volume there, is taken as solid, all its bits set;
// over the volumes is open sky. With `glows`, the brightest glow of its voxels and that voxel's colour.
void voxelCellBits(VoxelVolumes* volumes, float3 middle, bool glows, out uint bits[16], out uint glow, out uint3 colour)
{
    for (uint w = 0; w < 16; w++)
    {
        bits[w] = 0u;
    }
    glow = 0;
    colour = 0;
    bool inside = false;
    bool under = false;
    for (uint v = 0; v < volumes->count; v++)
    {
        VoxelVolume volume = volumes->volumes[v];
        if (voxelRingLeaves(volume, middle))
        {
            continue;
        }
        int3 b = int3(floor(voxelInto(volume, middle - volume.corner) / (volume.voxel * 8.0)));
        int brick = voxelBrickAt(volume, b);
        if (brick == -2)
        {
            // Past an endless volume's window and under its top is ground it does not keep; past the box of one of a
            // set size, as a felled tree's piece, is open air.
            under = under || (volume.windowed != 0u && b.y < volume.sectorCount.y * 8);
            continue;
        }
        inside = true;
        if (brick < 0)
        {
            continue;
        }
        uint* words = volume.bricks + uint(brick) * VOXEL_BRICK_WORDS;
        uint marks = words[19];
        if ((marks & (VOXEL_GLOWS | VOXEL_SEE_THROUGH | VOXEL_WET)) == 0u)
        {
            for (uint w = 0; w < 16; w++)
            {
                bits[w] |= words[w];
            }
            continue;
        }
        // Glass and water let light through, and a glowing voxel gives it out and lets it through, as a block of light
        // does: their voxels looked at one by one.
        uint at = words[18];
        for (uint w = 0; w < 16; w++)
        {
            uint left = words[w];
            uint kept = left;
            while (left != 0u)
            {
                uint bit = firstbitlow(left);
                left &= left - 1u;
                uint place = voxelPlace(words, (volume.materials[at >> 2] >> ((at & 3u) * 8u)) & 255u);
                at++;
                uint packed = volume.palette[place];
                uint2 kind = voxelKind((packed & 0xFFFFFFu) | (voxelPlaceKind(volume, place) << 24));
                if (kind.x != 0u || kind.y != 0u || voxelIsWater(volume, place))
                {
                    kept &= ~(1u << bit);
                }
                if (glows && kind.y > glow)
                {
                    glow = kind.y;
                    colour = uint3(packed & 255u, (packed >> 8) & 255u, (packed >> 16) & 255u);
                }
            }
            bits[w] |= kept;
        }
    }
    if (!inside && under)
    {
        for (uint w = 0; w < 16; w++)
        {
            bits[w] = 0xFFFFFFFFu;
        }
    }
}

// Which of the 64 lines from side `side` of a brick to its middle, half its width, meet none of its voxels `bits`, a
// bit a line, the sides in the order +x, -x, +y, -y, +z, -z: lines along x by their y and z, along y by their x and z,
// along z by their x and y, each first plus eight times the second.
uint2 voxelOpenHalf(uint bits[16], uint side)
{
    uint2 open = 0u;
    if (side < 2u)
    {
        // A row of eight along x is a byte, its low four the -x half.
        uint half = side == 0u ? 0xF0u : 0x0Fu;
        for (uint w = 0; w < 16; w++)
        {
            for (uint b = 0; b < 4; b++)
            {
                uint line = w * 4u + b;
                bool clear = ((bits[w] >> (b * 8u)) & half) == 0u;
                open[line >> 5] |= clear ? 1u << (line & 31u) : 0u;
            }
        }
    }
    else if (side < 4u)
    {
        // The four rows of a word are the lower or upper half of one z.
        for (uint z = 0; z < 8; z++)
        {
            uint v = bits[z * 2u + (side == 2u ? 1u : 0u)];
            uint rows = (v | (v >> 8) | (v >> 16) | (v >> 24)) & 0xFFu;
            uint line = z * 8u;
            open[line >> 5] |= (~rows & 0xFFu) << (line & 31u);
        }
    }
    else
    {
        // The words of the lower four z, or of the upper four, or'd together: the even ones the lower rows of y.
        uint from = side == 4u ? 8u : 0u;
        uint2 any = 0u;
        for (uint w = 0; w < 8; w++)
        {
            any[w & 1u] |= bits[from + w];
        }
        open = ~any;
    }
    return open;
}

// Each cell of the light kept round the camera: how much light passes between it and the cell after it along x, y and
// z, by the lines open from the middle of one to the middle of the other; how much of it is open; how brightly and in
// what colour its voxels glow; and for the top row, whether the sky is open over it.
[shader("compute")]
[numthreads(4, 4, 4)]
void voxelLightCells(uint3 id: SV_DispatchThreadID)
{
    VoxelLightGrid* grid = voxelLightGrid();
    if (any(int3(id) >= grid->size))
    {
        return;
    }
    VoxelVolumes* volumes = grid->volumes;
    float3 middle = grid->corner + (float3(id) + 0.5) * grid->cell;
    uint own[16];
    uint glow;
    uint3 glowColour;
    voxelCellBits(volumes, middle, true, own, glow, glowColour);
    uint solid = 0;
    for (uint w = 0; w < 16; w++)
    {
        solid += countbits(own[w]);
    }
    uint first = 0;
    bool closed = true;
    for (uint axis = 0; axis < 3; axis++)
    {
        float3 step = 0.0;
        step[axis] = grid->cell;
        uint next[16];
        uint nGlow;
        uint3 nColour;
        voxelCellBits(volumes, middle + step, false, next, nGlow, nColour);
        uint2 through = voxelOpenHalf(own, axis * 2u) & voxelOpenHalf(next, axis * 2u + 1u);
        uint lines = countbits(through.x) + countbits(through.y);
        first |= ((lines * 15u + 63u) / 64u) << (axis * 4u);
        // Open from its middle to any side, by its own halves: else it is solid.
        closed = closed && all(voxelOpenHalf(own, axis * 2u) == 0u) && all(voxelOpenHalf(own, axis * 2u + 1u) == 0u);
    }
    uint open = closed ? 0u : max((15u * (512u - solid) + 511u) / 512u, 1u);
    first |= open << VOXEL_CELL_OPEN_SHIFT;
    uint second = glow << VOXEL_CELL_GLOW_SHIFT;
    // The top row: open to the sky where no brick stands over the cell above it, up to the volumes' tops.
    if (int(id.y) == grid->size.y - 1)
    {
        bool sky = true;
        for (uint v = 0; v < volumes->count && sky; v++)
        {
            VoxelVolume volume = volumes->volumes[v];
            if (voxelRingLeaves(volume, middle))
            {
                continue;
            }
            int3 b = int3(floor(voxelInto(volume, middle - volume.corner) / (volume.voxel * 8.0)));
            // A sector with nothing in it, as all over a column's band of them, passed at a step.
            for (int y = max(b.y + 2, 0); y < volume.sectorCount.y * 8 && sky;)
            {
                int3 s = int3(b.x, y, b.z) >> 3;
                if (any(s < int3(0)) || any(s >= volume.sectorCount))
                {
                    break;
                }
                if (voxelSector(volume, s)[24] == VOXEL_EMPTY)
                {
                    y = (s.y + 1) * 8;
                    continue;
                }
                sky = voxelBrickAt(volume, int3(b.x, y, b.z)) == -1;
                y++;
            }
        }
        second |= sky ? VOXEL_CELL_SKY : 0u;
    }
    // Its glow's colour as light, bright as its brightest channel, in 5, 6 and 5 bits.
    float3 linear = pow(float3(glowColour) / 255.0, 2.2);
    linear /= max(max(linear.r, linear.g), max(linear.b, 1e-4));
    uint hue = (uint(linear.r * 31.0 + 0.5) << 11) | (uint(linear.g * 63.0 + 0.5) << 5) | uint(linear.b * 31.0 + 0.5);
    uint index = uint((int(id.y) * grid->size.z + int(id.z)) * grid->size.x + int(id.x));
    grid->cells[index] = uint2(first, second | hue);
}

// Whether the sky reaches each cell straight down, from over the top row where it is open, through every side between
// two cells open all the way: a thread a column, from the top down, afresh each frame.
[shader("compute")]
[numthreads(8, 1, 8)]
void voxelLightSky(uint3 id: SV_DispatchThreadID)
{
    VoxelLightGrid* grid = voxelLightGrid();
    int3 size = grid->size;
    if (int(id.x) >= size.x || int(id.z) >= size.z)
    {
        return;
    }
    uint layer = uint(size.x * size.z);
    uint index = uint(size.y - 1) * layer + uint(int(id.z) * size.x + int(id.x));
    bool open = (grid->cells[index].y & VOXEL_CELL_SKY) != 0u;
    for (int y = size.y - 1; y >= 0; y--)
    {
        uint2 cell = grid->cells[index];
        // Into it from the one over it.
        open = open && ((cell.x >> 4) & 15u) == 15u;
        if (open)
        {
            grid->cells[index].y = cell.y | VOXEL_CELL_OPEN_SKY;
        }
        index -= layer;
    }
}

// One step of spreading the light kept round the camera: each cell the most of its neighbours' less a step, all the
// sky's where it reaches it straight down, and each cell's own glow. Read from push.level's light, written to the
// other; with push.list, read from where last frame's cells were.
[shader("compute")]
[numthreads(4, 4, 4)]
void voxelLightSpread(uint3 id: SV_DispatchThreadID)
{
    VoxelLightGrid* grid = voxelLightGrid();
    int3 size = grid->size;
    if (any(int3(id) >= size))
    {
        return;
    }
    uint* from = push.level == 0 ? grid->lightA : grid->lightB;
    uint* to = push.level == 0 ? grid->lightB : grid->lightA;
    int3 c = int3(id);
    uint index = uint((c.y * size.z + c.z) * size.x + c.x);
    uint2 own = grid->cells[index];
    if (((own.x >> VOXEL_CELL_OPEN_SHIFT) & 15u) == 0u)
    {
        to[index] = 0u;
        return;
    }
    int3 moved = push.list != 0 ? grid->moved : int3(0);
    bool kept = push.list == 0 || grid->kept != 0u;
    float sky = (own.y & VOXEL_CELL_OPEN_SKY) != 0u ? 1.0 : 0.0;
    float glow = float((own.y >> VOXEL_CELL_GLOW_SHIFT) & 15u) / 15.0;
    uint hue = own.y & 0xFFFFu;
    for (uint k = 0; k < 6; k++)
    {
        // Each side, +x, -x, +y, -y, +z, -z: how much passes to the cell after is kept with the cell before.
        uint axis = k / 2u;
        int3 n = c;
        n[axis] += (k & 1u) == 0u ? 1 : -1;
        if (any(n < int3(0)) || any(n >= size))
        {
            continue;
        }
        uint nIndex = uint((n.y * size.z + n.z) * size.x + n.x);
        uint before = (k & 1u) == 0u ? own.x : grid->cells[nIndex].x;
        float pass = float((before >> (axis * 4u)) & 15u) / 15.0;
        if (pass <= 0.0)
        {
            continue;
        }
        float nSky = 0.0;
        float nGlow = 0.0;
        uint nHue = 0;
        int3 o = n + moved;
        if (kept && all(o >= int3(0)) && all(o < size))
        {
            uint light = from[uint((o.y * size.z + o.z) * size.x + o.x)];
            nSky = float(light & 255u) / 255.0;
            nGlow = float((light >> 8) & 255u) / 255.0;
            nHue = light >> 16;
        }
        // Light through what lets only some of it through loses more on the way.
        float lost = VOXEL_LIGHT_STEP * (1.0 + 2.0 * (1.0 - pass));
        sky = max(sky, nSky - lost);
        float g = nGlow - lost;
        if (g > glow)
        {
            glow = g;
            hue = nHue;
        }
    }
    uint s = uint(saturate(sky) * 255.0 + 0.5);
    uint g = uint(saturate(glow) * 255.0 + 0.5);
    to[index] = s | (g << 8) | ((g > 0u ? hue : 0u) << 16);
}

// ---------------------------------------------------------------- The sea floor

// The sea floor round the camera as water.slang keeps it (floorDepth): slices FLOOR_TEXELS a side in one depth image,
// two to a row, their tops in its left half and their undersides in its right, each texel as deep as its ground is
// high, from FLOOR_REACH under the sea's level to FLOOR_CEILING over it.
static const float VOXEL_FLOOR_REACH = 256.0;
static const float VOXEL_FLOOR_CEILING = 4.0;
static const float VOXEL_FLOOR_TEXELS = 256.0;

// The voxels under each texel of slice push.level of the sea floor, seen from straight above, as the meshes there are
// drawn (water.slang's floorVertex): with push.list 0, how high the highest voxel is, walked down from the floor's
// ceiling, as high as the ceiling where the walk starts in the ground; with push.list 1, how high the lowest is,
// walked up from the floor's reach. Nothing where the walk meets none.
[shader("fragment")]
float voxelFloorFragment(VoxelVertex input) : SV_Depth
{
    Frame* frame = push.frame;
    uint slice = push.level;
    bool under = push.list != 0;
    float2 tile = float2(float(slice % 2 + (under ? 2 : 0)), float(slice / 2)) * VOXEL_FLOOR_TEXELS;
    float4 placed = frame->ocean.floor[slice];
    float2 uv = (input.position.xy - tile) / VOXEL_FLOOR_TEXELS;
    float2 xz = placed.xy + uv * placed.z;
    float level = frame->ocean.level;
    float top = level + VOXEL_FLOOR_CEILING;
    float bottom = level - VOXEL_FLOOR_REACH;
    // Read to the voxels' groups at most, finer than a texel.
    float foot = placed.z / VOXEL_FLOOR_TEXELS * 0.25;
    // A hair off straight down, as the walk takes no ray wholly along an axis.
    float3 d = normalize(float3(1e-5, under ? 1.0 : -1.0, 1e-5));
    float3 from = float3(xz.x, under ? bottom : top, xz.y);
    // Water of voxels is no ground: the floor is walked on through it.
    VoxelHit hit;
    VoxelHit wetHit;
    float wetThrough;
    if (!voxelsTraceDry(voxelVolumes(), from, d, 0.0, top - bottom, foot, 0.0, 4, 0.0, hit, wetThrough, wetHit))
    {
        discard;
    }
    float y = under ? bottom + hit.metres : top - hit.metres;
    return saturate((y - level + VOXEL_FLOOR_REACH) / (VOXEL_FLOOR_REACH + VOXEL_FLOOR_CEILING));
}
