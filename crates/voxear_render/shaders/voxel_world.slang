// An endless Voxel Volume's ground made on the GPU (src/voxel_volume/endless.rs): its world is a window of sector
// columns round the camera, each column four metres a side at 16 voxels a metre and as tall as the volume, kept in
// a slot of the window by where it is, wrapping. As the camera moves, the columns coming into the window are made,
// the nearest first and a few each frame, over the columns that left.
//
// Each column made goes through seven passes, as the small-voxels research's generator did:
//
// 1. voxelWorldColumns: the ground's height in each of its voxel columns, with a border of four, and its climate.
// 2. voxelWorldTops: what the ground is at each column, with a border of two (grass, rock, sand, snow or gravel),
//    and its grass.
// 3. voxelWorldTrees: the trees that may reach the column, placed by hash where the ground grows grass; and
//    voxelWorldEdits: the edits made to the volume (balls carved out or filled, Voxel Prints printed) that reach the
//    column.
// 4. voxelWorldCandidates: each column of bricks lists the bricks the ground, grass, flowers and trees could reach.
// 5. voxelWorldCoarse: a thread a listed brick passes over those a Volume leaves solid or open through and through,
//    by the Volume at the brick's corners, which with caves are most of them, and those in a tree's box where its
//    plant has no brick.
// 6. voxelWorldBricks: one group a brick left, a thread a voxel, works out each voxel, and keeps the brick in its
//    job's own list if anything is in it, its materials in the column's slot in the order of its bits; or where the
//    brick is one tree's alone, the brick of the tree's plant it is.
// 7. voxelWorldSectors: one group a sector of the column puts its bricks in the slot's room for bricks in the order
//    of its bits, and writes the sector's entry: where it is in the world, its bits and where its bricks start, and
//    which of its bricks are trees' and where the plants' bricks they are are named.
//
// The ground is the one a Voxel Volume's own ground is (src/voxel_volume/ground.rs), to the voxel: the same hashes,
// noise and rules, worked out from the voxel's place in the world. Or, for a volume made by a world generator, the
// generator's height, climate and rock, its graph run a voxel column at a time (generator.slang): grass where the
// ground would grow it, rock on steep ground and where the generator says, sand along the shore and in hot dry
// places, snow where it is below freezing, as a world of blocks with no biomes of its own lays them.
//
// A generator's Volume (overhangs, tunnels, chambers) runs here too: its columns' program with the height's, what it
// carries up each column kept beside the heights, and its cells' program once a voxel in the bricks pass, over each
// brick and a border of one, so a brick keeps only the solid voxels with open air beside them.

#include "generator.slang"
#include "horizon.slang"

static const uint MAX_JOBS = 32;
static const uint ENTRY_WORDS = 53;
static const uint BRICK_WORDS = 20;
static const uint EMPTY = 0xFFFFFFFFu;
static const uint ROW = 1024;
// Each job's counters: bricks kept, material bytes taken, bricks placed, bricks that did not fit.
// After them: how many candidate bricks there are and the coarse pass's groups, then how many of them it leaves for
// the bricks pass and that pass's groups, then how many trees stand round each job's column, then how many bricks
// each job keeps in each of its sectors, then how many of its trees' bricks are in each, then how many edits reach
// each job's column.
static const uint COUNTERS = 4;
// The most sectors tall a column is (MOST_TALL in src/voxel_volume/endless.rs).
static const uint MOST_TALL = 256;
static const uint SECTOR_COUNTS = MAX_JOBS * COUNTERS + 8 + MAX_JOBS;
static const uint TREE_COUNTS = SECTOR_COUNTS + MAX_JOBS * MOST_TALL;
static const uint EDIT_COUNTS = TREE_COUNTS + MAX_JOBS * MOST_TALL;
// The most edits that reach a column and the trees round it, and a brick with its border: more are left out, the latest
// first.
static const uint MOST_COLUMN_EDITS = 4096;
static const uint MOST_BRICK_EDITS = 256;
// An edit (src/voxel_volume/endless.rs): where it is placed, in the world's voxels from the volume's floor at the world's
// middle, and the radius of a ball round there that holds it all; its kind, what fills it and its marks (EDIT_BALL and
// on); the box it reaches, least corner then most; then its shape in whole numbers (Fixed in src/voxel_volume/edit.rs),
// sixteenths of a voxel: how it is turned back, its rows in 4096ths (12 to 20); its colour table, where its places in
// the palette are among these words, none for an untinted fill (21); where it is placed (22 to 24); a ball's radius, a
// box's or a bank's half width, height and half length, an area's foot and top, or a print's number among the prints
// and how many of its voxels and of the world's make a metre (25 to 27); what a box, a bank or an area clears over its
// top (28); and an outline's points among these words and how many (29, 30), or a print's origin among its own voxels
// (29 to 31). A cover's depth and what it clears are whole voxels (18, 19). The outlines, colour tables and voxels set
// one at a time follow the edits.
static const uint EDIT_WORDS = 32;
// A volume's palette (src/voxel_volume/endless.rs): its first places shared by every brick, the rest in banks of
// BANK_COLOURS, a brick's materials in its own bank over the shared places; the bank kept over a brick's average colour.
static const uint SHARED_COLOURS = 128u;
static const uint BANK_COLOURS = 128u;
static const uint COLOUR_BANKS = 32u;
static const uint BANK_SHIFT = 27u;

// The bank palette place `place` (not a shared one) is in.
uint bankOf(uint place)
{
    return place < SHARED_COLOURS + BANK_COLOURS ? 0u : (place - SHARED_COLOURS - BANK_COLOURS) / BANK_COLOURS + 1u;
}
// The prints (src/voxel_volume/endless.rs): how many, then for each its bricks along X, Y and Z, where its grid, its
// bricks and its materials start among the words, its size in voxels, where its origin is in them, and where its
// footprint starts: a bit for each of its columns, X fastest, set where the column has any solid.
static const uint PRINTS_AT = 4;
static const uint PRINT_WORDS = 13;
static const uint PRINT_BRICK_WORDS = 17;
// A brick that is a tree's alone, in a job's list of its column's bricks: the plant's brick it is, marked.
static const uint TREE_BRICK = 0x80000000u;
// How many plants' bricks a word each a brick of room names: those of a slot's trees follow its own bricks.
static const uint NAMES_A_BRICK = BRICK_WORDS;
// A brick of leaves, marked over its average colour (VOXEL_LEAFY in voxels.slang).
static const uint LEAFY = 1u << 24;
// What moves a brick in the wind, two bits over that mark (VOXEL_SWAY_SHIFT in voxels.slang); and a voxel that keeps
// still.
static const uint SWAY_SHIFT = 25u;
// A brick with a voxel that glows, and one with a voxel that is see-through, marked in the lowest bits of its average
// red and green (VOXEL_GLOWS and VOXEL_SEE_THROUGH in voxels.slang).
static const uint GLOWS = 1u << 0;
static const uint SEE_THROUGH = 1u << 8;
// And one with water of voxels, in the lowest bit of its average blue (VOXEL_WET in voxels.slang).
static const uint WET = 1u << 16;
// Where a palette's kinds start after its colours, a byte a place (PALETTE_KINDS in src/voxel_volume.rs): how
// see-through, in its low four bits, and how bright it glows, in its high four.
static const uint PALETTE_KINDS = 4224u;

uint paletteKind(uint* palette, uint place)
{
    return (palette[PALETTE_KINDS + (place >> 2)] >> ((place & 3u) * 8u)) & 255u;
}
// Where an endless volume's palette's sway bytes are (VOXEL_PALETTE_SWAYS in voxels.slang), and the mark of one that
// is a print's foliage.
static const uint PALETTE_SWAYS = 6336u;
static const uint FOLIAGE_PLACE = 0x80u;

// Whether a palette place's colour is a print's foliage.
bool paletteSways(uint* palette, uint place)
{
    return ((palette[PALETTE_SWAYS + 1u + (place >> 2)] >> ((place & 3u) * 8u)) & FOLIAGE_PLACE) != 0u;
}

// The step of sway a palette place's colour moves at, 0 for one that keeps still.
uint paletteStep(uint* palette, uint place)
{
    uint sway = (palette[PALETTE_SWAYS + 1u + (place >> 2)] >> ((place & 3u) * 8u)) & 255u;
    return (sway & FOLIAGE_PLACE) != 0u ? sway & 0x7Fu : 0u;
}

// A brick of a print's foliage keeps after its materials two bytes more, a bit for each step of sway its voxels move
// at (voxelPrintSteps in voxels.slang), so a walk of it walks only those.
static const uint PRINT_STEP_BYTES = 2u;
static const uint SWAY_STILL = 0u;
static const uint SWAY_GRASS = 1u;
static const uint SWAY_LEAVES = 2u;
static const uint SWAY_PRINT = 3u;
// The shared room: a page of bricks, the most pages a slot has, a page of material bytes, and the most a slot has.
static const uint PAGE_BRICKS = 64;
static const uint SLOT_PAGES = 68;
static const uint MATERIAL_PAGE = 4096;
static const uint SLOT_MATERIAL_PAGES = 128;
static const uint UNPLACED = 0xFFFFFFFFu;
// A page of bricks in words, which the sectors' entries are kept among, a column's after its bricks.
static const uint PAGE_WORDS = PAGE_BRICKS * BRICK_WORDS;
// Where in the pool the columns that ran short of room are noted: how many ever, then the last MOST_SHORTS slots
// (POOL_SHORTS and MOST_SHORTS in src/voxel_volume/endless.rs).
static const uint POOL_SHORTS = 4;
static const uint MOST_SHORTS = 64;
// Where in the pool the sectors a column's caps left out are counted, then the last column that left one out (POOL_DROPPED
// in src/voxel_volume/endless.rs).
static const uint POOL_DROPPED = POOL_SHORTS + 1 + MOST_SHORTS;
// Where in the pool the times the room has grown are counted, as the GPU has put each growth's pages on the free ones
// (POOL_GROWN in src/voxel_volume/endless.rs).
static const uint POOL_GROWN = POOL_DROPPED + 6;
// What a slot holds placed before any column, and while the column it is given runs short: no column's place.
static const int HELD_NONE = int(0x80000000u);
// Where among a job's counters it is noted that its column ran short of the shared room.
static const uint JOB_SHORT = 2;

struct WorldJob
{
    // The column's place in the world, in sectors along X and Z, and its slot in the window.
    int2 column;
    uint slot;
    // Whether the column is kept once made (JOB_KEEP) or not (JOB_MADE), or else where among `unkept`'s words the
    // column it is put back as starts.
    uint from;
};

static const uint JOB_MADE = 0xFFFFFFFFu;
static const uint JOB_KEEP = 0xFFFFFFFEu;

struct WorldMake
{
    uint* table;
    uint* bricks;
    uint* materials;
    uint* palette;
    int* heights;
    uint* columns;
    uint* slots;
    uint* loose;
    uint* counters;
    uint* candidates;
    // The generator's program and what the columns pass found of each column's climate, where there is one.
    uint* program;
    uint* grounds;
    // The biome laid at each column where the generator's Biome nodes lay them (Generated::laid).
    int* laid;
    // The Volume's cells' program, and what each column of a job carries up to its cells, `carriedCount` numbers
    // a column in the order of the heights.
    uint* volume;
    uint* carried;
    // The trees' kinds and plants (src/voxel_volume/trees.rs), the trees placed round each job's column, and room
    // for what the column under each tree's foot carries up.
    uint* forest;
    int* trees;
    uint* treeCarried;
    // The shared room (src/voxel_volume/endless.rs): each slot's pages of bricks and of material bytes, how many of
    // each it has, the pages free (bricks', then materials'), how many are free and whether any were wanted when none
    // were, each job's materials before they are placed, and where each of a job's bricks' materials are placed.
    uint* pages;
    uint* materialPages;
    uint* slotCounts;
    uint* freePages;
    uint* pool;
    uint* staging;
    uint* placed;
    // The trees' plants as voxels, in each of their four turns (src/voxel_volume/trees.rs): how many and how many
    // voxels a block is, then for each its sectors a side, where its sectors start among these words, and the least
    // corner of its box from the least corner of its trunk's foot block; their bricks and materials are the first of
    // the shared room's.
    uint* models;
    // The volume's edits in the order they were made, the edits that reach each job's column, and the prints they
    // print.
    uint* edits;
    uint* jobEdits;
    uint* prints;
    // A world of blocks' biomes and the places of their blocks' colours, where the generator has any (biomeOf).
    uint* biomes;
    // What each column of a job is made of where it is a biome's ground (GROUND_BIOMES on), else 0, beside its word.
    uint* columnGrounds;
    // A generator's rivers, laid in from the CPU (src/voxel_volume/rivers.rs): for each slot of a window of columns
    // a little wider than the volume's, `riverWindow` a side, the column it holds and its points; none without rivers.
    uint* rivers;
    // What grows where (src/voxel_volume/growth.rs): the World Areas the trees and cover keep within or out of, by
    // their tags, and the kinds of cover.
    uint* growth;
    // What the generator's nodes found on the CPU, its spires and bridges, round the window (src/voxel_volume/finds.rs,
    // findAt): none where it has none.
    uint* finds;
    // The program that makes what a Volume's columns carry up that is read between columns four apart, and what it
    // made at every fourth column of each job's columns (voxelWorldSpread). Its words come just before `program`'s,
    // whose data it reads too (GpuSpread).
    uint* spread;
    uint* spreadGrid;
    // A ring's programs, which work the ground out at every second column each way and read between (GpuRing): the
    // height, climate and rock alone, what a Volume's columns carry up given the height, and what the first made at
    // every second column of each job's columns (voxelWorldRingGround).
    uint* ringGround;
    uint* ringCarried;
    uint* ringGrid;
    // Which column each slot of the window holds placed, in sectors along X and Z: a column's place is written as its
    // sectors are, so a ring round this one draws there until then (voxelRingHeld in voxels.slang).
    int2* held;
    // Where the columns made are kept for the CPU to keep on disk, and where those put back are read from
    // (voxelWorldKeep, voxelWorldUnkeep); null where the volume keeps none.
    uint* kept;
    uint* unkept;
    float height;
    float hills;
    float hillSpacing;
    float grass;
    float grassHeight;
    float flowers;
    uint seed;
    float voxel;
    // How many columns the window is a side, how many sectors tall a column is, and how many of them it keeps
    // entries for: a band round its ground (voxelWorldSectors).
    uint window;
    uint tall;
    uint layers;
    // How many of the jobs are made: those after them are put back as they were kept (voxelWorldUnkeep).
    uint madeCount;
    // How many bricks and material bytes a column's slot has room for.
    uint brickRoom;
    uint materialRoom;
    uint jobCount;
    uint candidateRoom;
    // How many words the program has (none for the volume's own ground), the slots of its height, warmth, wetness
    // and rock, the generator's height at the volume's floor, where the volume's corner is in its world, and its sea.
    uint programWords;
    uint4 outs;
    float floor;
    float atX;
    float atZ;
    float seaLevel;
    // How many words the Volume's cells' program has (none without one), the slot it leaves a voxel's number in,
    // how many numbers a column carries up and the columns' program's slots for them, how far over and under a
    // column's ground the Volume may be solid or hollow in voxels, and its spans: a foot and a top a word, as
    // places among the carried numbers.
    uint volumeWords;
    uint densitySlot;
    uint carriedCount;
    uint spanCount;
    uint4 carriedSlots[6];
    uint4 spans[3];
    float reach;
    float depth;
    // How many kinds of tree there are, and how far the furthest reaches across from its trunk, in metres.
    uint treeKinds;
    float treeReach;
    // How many pages of bricks the pool has: the free materials' pages are listed after theirs.
    uint brickPages;
    uint editCount;
    // The finest ring's voxel, in metres: `voxel` itself for the finest, larger for a ring round it
    // (src/voxel_volume/endless.rs).
    float fine;
    uint riverWindow;
    // Whether the rivers' and lakes' water is made of voxels (src/voxel_volume/rivers.rs).
    uint waterVoxels;
    // Where among the edits' words the trees felled and the grass cut are kept (felledCut, cutLeft): NO_TABLE for none.
    uint felledAt;
    uint cutsAt;
    // How many words the spread program has (none without one), how many numbers it makes and the slots it leaves
    // them in.
    uint spreadWords;
    uint spreadCount;
    uint4 spreadSlots[3];
    // How many words a ring's programs have (none where the ground is worked out at every column), the slots of the
    // height, warmth, wetness and rock, and for each carried number the slot the second leaves it in.
    uint ringWords;
    uint ringCarriedWords;
    uint4 ringOuts;
    uint4 ringCarriedSlots[6];
    // The pages of bricks and of materials the room last grew by, the first and how many of each, and how many times
    // it has grown: the free pass puts them on the free ones where the pool has counted fewer growths.
    uint growBricks;
    uint growBrickCount;
    uint growMaterials;
    uint growMaterialCount;
    uint grown;
    // How many words `kept` has room for.
    uint keepRoom;
    WorldJob jobs[MAX_JOBS];
};

// A table among the edits' words that is not there.
static const uint NO_TABLE = 0xFFFFFFFFu;

// The slot a foot's or a sector column's place hashes to in a table of `mask` and one slots (table_slot in
// src/voxel_volume/endless.rs).
uint tableSlot(int x, int z, uint mask)
{
    uint h = (uint(x) * 0x8DA6B343u) ^ (uint(z) * 0xD8163841u);
    return (h ^ (h >> 15)) & mask;
}

// How high the stump stands of the tree whose foot is on voxel column `foot` of the finest ring's voxels, in those
// voxels, where it was felled (src/voxel_volume/fell.rs): nothing of it is left from there up. -1 where it was not.
int felledCut(WorldMake* make, int2 foot)
{
    if (make->felledAt == NO_TABLE)
    {
        return -1;
    }
    uint* table = make->edits + make->felledAt;
    uint mask = table[0];
    uint at = tableSlot(foot.x, foot.y, mask);
    for (uint n = 0; n <= mask; n++)
    {
        uint* slot = table + 1 + at * 3;
        if (slot[2] == 0)
        {
            return -1;
        }
        if (int(slot[0]) == foot.x && int(slot[1]) == foot.y)
        {
            return int(slot[2]) - 1;
        }
        at = (at + 1) & mask;
    }
    return -1;
}

// How many voxels of the blades of voxel column (x, z) of the finest ring's voxels are left over its ground where they
// were cut: 255 where none was cut.
uint cutLeft(WorldMake* make, int x, int z)
{
    if (make->cutsAt == NO_TABLE)
    {
        return 255u;
    }
    uint* table = make->edits + make->cutsAt;
    uint mask = table[0];
    int2 sector = int2(x >> 6, z >> 6);
    uint at = tableSlot(sector.x, sector.y, mask);
    for (uint n = 0; n <= mask; n++)
    {
        uint* slot = table + 1 + at * 3;
        if (slot[2] == 0)
        {
            return 255u;
        }
        if (int(slot[0]) == sector.x && int(slot[1]) == sector.y)
        {
            uint index = uint((x & 63) + 64 * (z & 63));
            return (table[slot[2] - 1 + (index >> 2)] >> ((index & 3u) * 8u)) & 255u;
        }
        at = (at + 1) & mask;
    }
    return 255u;
}

// Whether the volume being made is a ring round a finer one, of larger voxels: its grass stands for the finer blades
// round each of its columns, and its trees are not kept to its bricks' grid, which is too coarse for them.
bool coarseRing(WorldMake* make)
{
    return make->fine > 0.0 && make->fine < make->voxel * 0.99;
}

// How much a height is moved before it is cut to whole voxels: a ring's lowered by half a voxel of its own, less half
// of the finest ring's. A column is solid up to the voxel its height is cut to, so its top is up to a voxel over the
// height, half of one on average: lowered so, a ring's ground lies as far over as under where the finest ring's does.
// Cut alone, every ring's ground stood half a voxel of its own over the ring's inside it, and their edges showed.
float ringRounding(WorldMake* make)
{
    return coarseRing(make) ? 0.5 * make->fine / make->voxel - 0.5 : 0.0;
}

struct WorldPush
{
    WorldMake* make;
    // For the horizon's passes alone: the horizon they make, and the level of its highest squares one makes.
    VoxelHorizon* horizon;
    uint level;
};

[[vk::push_constant]] ConstantBuffer<WorldPush> push;

uint hashOf(int x, int y, int z, uint seed)
{
    uint h = uint(x) * 0x8DA6B343u ^ uint(y) * 0xD8163841u ^ uint(z) * 0xCB1AB31Fu ^ seed * 0x9E3779B9u;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    h ^= h >> 16;
    return h;
}

float unit(uint h)
{
    return float(h >> 8) / 16777216.0;
}

float valueNoise(float x, float z, uint seed)
{
    int ix = int(floor(x));
    int iz = int(floor(z));
    float fx = x - floor(x);
    float fz = z - floor(z);
    float sx = fx * fx * (3.0 - 2.0 * fx);
    float sz = fz * fz * (3.0 - 2.0 * fz);
    float a = unit(hashOf(ix, 0, iz, seed));
    float b = unit(hashOf(ix + 1, 0, iz, seed));
    float c = unit(hashOf(ix, 0, iz + 1, seed));
    float d = unit(hashOf(ix + 1, 0, iz + 1, seed));
    float low = a + (b - a) * sx;
    float high = c + (d - c) * sx;
    return low + (high - low) * sz;
}

float fbm(float x, float z, uint seed)
{
    float sum = 0.0;
    float scale = 1.0;
    float weight = 0.5;
    for (uint octave = 0; octave < 4; octave++)
    {
        sum += valueNoise(x * scale, z * scale, seed + octave) * weight;
        scale *= 2.0;
        weight *= 0.5;
    }
    return sum / 0.9375;
}

// The ground's height at a voxel column, in voxels over the volume's floor.
int heightAt(WorldMake* make, int x, int z)
{
    float v = make->voxel;
    float spacing = max(make->hillSpacing, 0.5);
    float metres = make->height + make->hills * fbm((float(x) + 0.5) * v / spacing, (float(z) + 0.5) * v / spacing, make->seed);
    return int(floor(metres / v + ringRounding(make)));
}

// Whether the volume's bottom voxels are solid: unless it has neither a generator nor ground of its own over its floor
// anywhere, so that it is empty but for what edits put there (`has_floor` in voxel_volume/solid.rs).
bool hasFloor(WorldMake* make)
{
    return make->programWords != 0 || make->height + max(make->hills, 0.0) >= 0.0;
}

// Each column's height is kept with a border of four round the column made, so its slope and the flowers from the
// columns beside it are found; what it is, and its grass, with a border of two.
static const int BORDER = 4;
static const int SIDE = 64 + 2 * BORDER;
static const int TOP_BORDER = 2;
static const int TOPS = 64 + 2 * TOP_BORDER;

// What the ground is at a column, as tops pack it.
static const uint GROUND_GRASS = 0;
static const uint GROUND_ROCK = 1;
static const uint GROUND_SAND = 2;
static const uint GROUND_SNOW = 3;
static const uint GROUND_GRAVEL = 4;
static const uint GROUND_DIRT = 5;

// A column's word, as the tops pass packs it: how tall what grows on it is in voxels, its stem's material, what the
// ground is, whether it is bare, how many voxels at the top are its head, whether cover keeps flowers off it, and its
// head's material.
int columnBlade(uint column)
{
    return int(column & 255u);
}

uint columnTop(uint column)
{
    return (column >> 16) & 7u;
}

bool columnBare(uint column)
{
    return ((column >> 19) & 1u) != 0;
}

bool columnCovered(uint column)
{
    return ((column >> 23) & 1u) != 0;
}

// What the ground of column (x, z) of a job is made of, its word `column`: its biome's ground where it has one.
uint groundTop(WorldMake* make, uint job, int x, int z, uint column)
{
    if (make->biomes != nullptr)
    {
        uint ground = make->columnGrounds[job * TOPS * TOPS + uint((z + TOP_BORDER) * TOPS + x + TOP_BORDER)];
        if (ground != 0)
        {
            return ground;
        }
    }
    return columnTop(column);
}

// The voxel `y` up of what grows on a column whose ground's top is `base` voxels high: its head's material at the top,
// its stem's under it, or 0 over it.
uint growthVoxel(uint column, int y, int base, int tall)
{
    int blade = columnBlade(column);
    if (base < 0 || y <= base || y > min(base + blade, tall - 1))
    {
        return 0;
    }
    int head = int((column >> 20) & 7u);
    return y > base + blade - head ? column >> 24 : (column >> 8) & 255u;
}

// A generator's rivers (src/voxel_volume/rivers.rs): each column's points RIVER_STEP voxels apart, from one step back
// of its corner, RIVER_GRID a side; a column's entry holds where it is, whether the rivers change anything there, then
// how much they raise the ground at each point (cut it down where less than nothing), then how high their water
// stands there, in metres of the generator's world, then how many metres of a waterfall pour down there.
static const int RIVER_GRID = 11;
static const int RIVER_STEP = 8;
static const uint RIVER_WORDS = 4 + 3 * 11 * 11;
static const float NO_RIVER_WATER = -1.0e6;

// The point a voxel column `x` of a column lies after along an axis, and how far on to the next, as the CPU reads it.
int riverBetween(int x, out float f)
{
    float u = (float(x) + 0.5) * (1.0 / float(RIVER_STEP)) + 1.0;
    float i = clamp(floor(u), 0.0, float(RIVER_GRID - 2));
    f = u - i;
    return int(i);
}

// What the rivers make of voxel column (x, z) of the world: in x, how many metres they raise its ground, read between
// the four points round it as the CPU reads them; in y, how high the highest water among those points stands, or
// NO_RIVER_WATER where there is none.
float2 riverAt(WorldMake* make, int x, int z)
{
    uint w = make->riverWindow;
    if (w == 0)
    {
        return float2(0.0, NO_RIVER_WATER);
    }
    int2 c = int2(x >> 6, z >> 6);
    uint2 slot = uint2(uint(c.x + int(w) * 65536), uint(c.y + int(w) * 65536)) % w;
    uint* entry = make->rivers + (slot.y * w + slot.x) * RIVER_WORDS;
    if (int(entry[0]) != c.x || int(entry[1]) != c.y || entry[2] == 0)
    {
        return float2(0.0, NO_RIVER_WATER);
    }
    float fx;
    float fz;
    int i = riverBetween(x - c.x * 64, fx);
    int j = riverBetween(z - c.y * 64, fz);
    uint at = uint(j * RIVER_GRID + i);
    float* cut = (float*)(entry + 4);
    float* water = cut + RIVER_GRID * RIVER_GRID;
    float low = cut[at] + (cut[at + 1] - cut[at]) * fx;
    float high = cut[at + RIVER_GRID] + (cut[at + RIVER_GRID + 1] - cut[at + RIVER_GRID]) * fx;
    float wet = max(max(water[at], water[at + 1]), max(water[at + RIVER_GRID], water[at + RIVER_GRID + 1]));
    return float2(low + (high - low) * fz, wet);
}

int heightOf(WorldMake* make, uint job, int x, int z)
{
    return make->heights[job * SIDE * SIDE + uint((z + BORDER) * SIDE + x + BORDER)];
}

uint columnOf(WorldMake* make, uint job, int x, int z)
{
    return make->columns[job * TOPS * TOPS + uint((z + TOP_BORDER) * TOPS + x + TOP_BORDER)];
}

uint topOf(WorldMake* make, uint job, int x, int z)
{
    return columnTop(columnOf(make, job, x, z));
}

// The height of a column's surface, in voxels: with a Volume, its top solid voxel with open air over it near its
// ground's height, as the tops pass found it; else its ground's height.
int surfaceOf(WorldMake* make, uint job, int x, int z)
{
    int h = heightOf(make, job, x, z);
    if (!hasVolume(make))
    {
        return h;
    }
    uint climate = make->grounds[job * SIDE * SIDE + uint((z + BORDER) * SIDE + x + BORDER)];
    return h + int(climate >> 17) - 16384;
}

// Whether a column's top is bare, so nothing grows on it.
bool bareAt(WorldMake* make, uint job, int x, int z)
{
    return columnBare(columnOf(make, job, x, z));
}

// The ground's height and climate at a voxel column from the generator, at its middle in the generator's world.
Generated generatedAt(WorldMake* make, int x, int z)
{
    float v = make->voxel;
    float gx = (float(x) + 0.5) * v + make->atX;
    float gz = (float(z) + 0.5) * v + make->atZ;
    return runGenerator(make->program, make->programWords, make->outs, make->finds, gx, gz);
}

// What the generator's programs read beside their own numbers (painted maps, numbers named where they are read), shared
// by them all: after the program's words.
uint* programData(WorldMake* make)
{
    return make->program + make->programWords;
}

bool hasVolume(WorldMake* make)
{
    return make->volumeWords != 0;
}

uint* carriedOf(WorldMake* make, uint job, int x, int z)
{
    return make->carried + (job * SIDE * SIDE + uint((z + BORDER) * SIDE + x + BORDER)) * make->carriedCount;
}

// The programs runProgram runs: the ground's, what is read between columns apart, a ring's ground, what a ring's
// columns carry up, and the Volume's cells.
static const uint RUN_GROUND = 0;
static const uint RUN_SPREAD = 1;
static const uint RUN_RING = 2;
static const uint RUN_RING_CARRIED = 3;
static const uint RUN_VOLUME = 4;

// The middle of voxel column (x, z) of the world in the generator's world, `y` metres up.
float3 columnMiddle(WorldMake* make, int x, int z, float y)
{
    float v = make->voxel;
    return float3((float(x) + 0.5) * v + make->atX, y, (float(z) + 0.5) * v + make->atZ);
}

// Program `which` run at `at`, in metres of the generator's world, into `slots`, cleared first; the Volume's cells with
// what their column carries up, `carried`. The programs' steps are a large switch, and every place they are run from
// is a copy of it in the compiled pass, which the driver takes minutes to compile when a pass holds several: so each
// pass runs them from one place, in a loop over the runs it needs, through this.
void runProgram(WorldMake* make, uint which, float3 at, uint* carried, inout float slots[GENERATOR_SLOTS])
{
    uint* program = make->program;
    uint words = make->programWords;
    float size = 0.0;
    if (which == RUN_SPREAD)
    {
        program = make->spread;
        words = make->spreadWords;
    }
    else if (which == RUN_RING)
    {
        program = make->ringGround;
        words = make->ringWords;
    }
    else if (which == RUN_RING_CARRIED)
    {
        program = make->ringCarried;
        words = make->ringCarriedWords;
    }
    else if (which == RUN_VOLUME)
    {
        program = make->volume;
        words = make->volumeWords;
        size = make->voxel;
    }
    for (uint s = 0; s < GENERATOR_SLOTS; s++)
    {
        slots[s] = 0.0;
    }
    runSteps(program, words, programData(make), at.x, at.y, at.z, size, which == RUN_VOLUME ? carried : program, make->finds, slots);
}

// How far into the ground of the Volume voxel `p` is, as densityWith gives it, from how far its cells' program made it
// (in their slot densitySlotOf). An array goes to a function here by reference (inout), or as one number: as a value,
// each call copies all of it, and the passes that look at every voxel make millions of calls.
float densityMade(WorldMake* make, int3 p, float inside)
{
    // The rivers' cut moves the ground's surface down by as much, as how far into it a voxel is goes by metres.
    return inside + riverAt(make, p.x, p.z).x;
}

// Which of its slots the Volume's cells' program leaves how far into the ground a voxel is.
uint densitySlotOf(WorldMake* make)
{
    return min(make->densitySlot, GENERATOR_SLOTS - 1);
}

// Where in the generator's world the Volume's cells' program is run for voxel `p` of the world.
float3 voxelMiddle(WorldMake* make, int3 p)
{
    return columnMiddle(make, p.x, p.z, (float(p.y) + 0.5) * make->voxel + make->floor);
}

// How far into the ground of the Volume voxel `p` of the world is, in metres (out of it where negative), its column
// carrying up `carried`.
float densityWith(WorldMake* make, int3 p, uint* carried)
{
    float slots[GENERATOR_SLOTS];
    runProgram(make, RUN_VOLUME, voxelMiddle(make, p), carried, slots);
    return densityMade(make, p, slots[densitySlotOf(make)]);
}

// How far into the ground of the Volume a voxel is, in metres (out of it where negative): column (x, z) of a
// job's column, voxel `y` up.
float densityAt(WorldMake* make, uint job, int x, int y, int z)
{
    int2 corner = make->jobs[job].column * 64;
    return densityWith(make, int3(corner.x + x, y, corner.y + z), carriedOf(make, job, x, z));
}

// A carried number made by the spread program and read between columns (BETWEEN_ROW in generate/gpu.rs), its place
// among the numbers that program makes in the bits under it.
static const uint BETWEEN_ROW = 0x80000000u;
// How many voxel columns apart the spread program is run, each way, as a world of blocks does (Volume::carried_grid).
static const int SPREAD_APART = 4;
// How many columns of the spread program a job's columns and their border reach, each way: from the job's first
// column with its border to the first past its last.
static const int SPREAD_SIDE = (SIDE - 1) / SPREAD_APART + 2;

// What the generator's program made at a voxel column, `slots`: its height, climate and rock, and what the column
// carries up to its Volume's cells, kept in `carried`, but for what is read between columns apart (carriedBetween).
Generated columnMade(WorldMake* make, inout float slots[GENERATOR_SLOTS], uint* carried)
{
    uint4 outs = make->outs;
    Generated made;
    made.height = slots[min(outs.x, GENERATOR_SLOTS - 1)];
    made.warmth = slots[min(outs.y, GENERATOR_SLOTS - 1)];
    made.wetness = slots[min(outs.z, GENERATOR_SLOTS - 1)];
    rockAndLaid(laysBiomes(outs.w), rockRow(outs.w, slots), made);
    for (uint c = 0; c < make->carriedCount; c++)
    {
        uint slot = make->carriedSlots[c >> 2][c & 3u];
        if ((slot & BETWEEN_ROW) == 0u)
        {
            carried[c] = asuint(slots[min(slot, GENERATOR_SLOTS - 1)]);
        }
    }
    return made;
}

// How many numbers the spread program may make: as many as a column may carry up.
static const uint MOST_SPREAD = 12;

// The spread program run at voxel column (x, z) of the world: what it makes, `spreadCount` numbers.
void runSpread(WorldMake* make, int x, int z, out float made[MOST_SPREAD])
{
    float slots[GENERATOR_SLOTS];
    runProgram(make, RUN_SPREAD, columnMiddle(make, x, z, 0.0), make->carried, slots);
    for (uint k = 0; k < MOST_SPREAD; k++)
    {
        made[k] = spreadMade(make, slots, k);
    }
}

// Number `k` of those the spread program made, `slots`.
float spreadMade(WorldMake* make, inout float slots[GENERATOR_SLOTS], uint k)
{
    return k < make->spreadCount ? slots[min(make->spreadSlots[k >> 2][k & 3u], GENERATOR_SLOTS - 1)] : 0.0;
}

// The column at or before `v` of those SPREAD_APART apart, counted in them.
int spreadLine(int v)
{
    return v >= 0 ? v / SPREAD_APART : -((-v + SPREAD_APART - 1) / SPREAD_APART);
}

// Read between `low` and `high`, `part` of SPREAD_APART along, as Volume::carried_grid reads them: to the bit.
float spreadBetween(float low, float high, int part)
{
    if (part == 0)
    {
        return low;
    }
    precise float apart = high - low;
    precise float along = apart * (float(part) / float(SPREAD_APART));
    precise float read = low + along;
    return read;
}

// The numbers carried up that are read between columns apart, for voxel column (x, z) of the world, into `carried`:
// from what the spread program made at the four columns round it, each number's at the column at or before it each
// way, then the next along x, the next along z, and the one past both.
void carriedBetween(WorldMake* make, int x, int z, uint* carried, float4 corners[MOST_SPREAD])
{
    int partX = x - spreadLine(x) * SPREAD_APART;
    int partZ = z - spreadLine(z) * SPREAD_APART;
    for (uint c = 0; c < make->carriedCount; c++)
    {
        uint slot = make->carriedSlots[c >> 2][c & 3u];
        if ((slot & BETWEEN_ROW) == 0u)
        {
            continue;
        }
        float4 corner = corners[min(slot & ~BETWEEN_ROW, MOST_SPREAD - 1)];
        float a = spreadBetween(corner.x, corner.y, partX);
        float b = partZ == 0 ? a : spreadBetween(a, spreadBetween(corner.z, corner.w, partX), partZ);
        carried[c] = asuint(b);
    }
}

// What the spread program made at column (i, j) of a job's grid of them (voxelWorldSpread): number `k`.
float spreadOf(WorldMake* make, uint job, int i, int j, uint k)
{
    return asfloat(make->spreadGrid[(job * uint(SPREAD_SIDE * SPREAD_SIDE) + uint(j * SPREAD_SIDE + i)) * make->spreadCount + k]);
}

// The numbers carried up that are read between columns apart, for column (x, z) of a job's columns with their
// border (from 0), into `carried`: from what the spread pass made round it.
void carriedBetweenOfJob(WorldMake* make, uint job, int x, int z, int2 world, uint* carried)
{
    if (make->spreadWords == 0)
    {
        return;
    }
    int i = x / SPREAD_APART;
    int j = z / SPREAD_APART;
    float4 corners[MOST_SPREAD];
    for (uint k = 0; k < MOST_SPREAD; k++)
    {
        corners[k] = k < make->spreadCount ? float4(spreadOf(make, job, i, j, k), spreadOf(make, job, i + 1, j, k), spreadOf(make, job, i, j + 1, k), spreadOf(make, job, i + 1, j + 1, k)) : float4(0.0);
    }
    carriedBetween(make, world.x, world.y, carried, corners);
}

// How many voxel columns apart a ring works its ground out, each way, and how many of those a job's columns and their
// border reach, from the first to the first past the last.
static const int RING_APART = 2;
static const int RING_SIDE = SIDE / RING_APART + 1;

// A ring's ground program run at voxel column (x, z) of the world: its height, warmth, wetness and rock.
float4 runRingGround(WorldMake* make, int x, int z)
{
    float slots[GENERATOR_SLOTS];
    runProgram(make, RUN_RING, columnMiddle(make, x, z, 0.0), make->carried, slots);
    return ringGroundMade(make, slots);
}

// What a ring's ground program made, `slots`: its height, warmth, wetness and rock.
float4 ringGroundMade(WorldMake* make, inout float slots[GENERATOR_SLOTS])
{
    uint4 outs = make->ringOuts;
    return float4(slots[min(outs.x, GENERATOR_SLOTS - 1)], slots[min(outs.y, GENERATOR_SLOTS - 1)], slots[min(outs.z, GENERATOR_SLOTS - 1)],
        rockRow(outs.w, slots));
}

// Whether a ring's ground carries the biome laid in its rock (BIOMES_IN_ROCK).
bool ringLaysBiomes(WorldMake* make)
{
    return laysBiomes(make->ringOuts.w);
}

// A ring's ground at voxel column (x, z) of the world, read between what its ground program made at the four columns
// round it: at the column at or before it each way, the next along x, the next along z and the one past both.
float4 ringBetween(int x, int z, float4 low, float4 high, float4 lowFar, float4 highFar, bool laid)
{
    float alongX = float(x & 1) / float(RING_APART);
    float alongZ = float(z & 1) / float(RING_APART);
    float4 near = low + (high - low) * alongX;
    float4 far = lowFar + (highFar - lowFar) * alongX;
    float4 between = near + (far - near) * alongZ;
    // A biome laid is a number, never read between: the nearest column's.
    if (laid)
    {
        float4 nearest = alongZ < 0.5 ? (alongX < 0.5 ? low : high) : (alongX < 0.5 ? lowFar : highFar);
        between.w = nearest.w;
    }
    return between;
}

// A ring's voxel column, its ground read between (ringBetween), and what its Volume's columns carry up made at the
// column itself, given that height, by the ring's carried program, `slots`, into `carried`: all but what is read
// between columns four apart (carriedBetween).
Generated ringColumnMade(WorldMake* make, float4 ground, inout float slots[GENERATOR_SLOTS], uint* carried)
{
    Generated made;
    made.height = ground.x;
    made.warmth = ground.y;
    made.wetness = ground.z;
    rockAndLaid(ringLaysBiomes(make), ground.w, made);
    if (make->ringCarriedWords != 0)
    {
        for (uint c = 0; c < make->carriedCount; c++)
        {
            if ((make->carriedSlots[c >> 2][c & 3u] & BETWEEN_ROW) == 0u)
            {
                carried[c] = asuint(slots[min(make->ringCarriedSlots[c >> 2][c & 3u], GENERATOR_SLOTS - 1)]);
            }
        }
    }
    return made;
}

// What a ring's ground program made at column (i, j) of a job's grid of them (voxelWorldRingGround).
float4 ringGroundOf(WorldMake* make, uint job, int i, int j)
{
    uint at = (job * uint(RING_SIDE * RING_SIDE) + uint(j * RING_SIDE + i)) * 4u;
    return float4(asfloat(make->ringGrid[at]), asfloat(make->ringGrid[at + 1]), asfloat(make->ringGrid[at + 2]), asfloat(make->ringGrid[at + 3]));
}

// A height the generator made, in the volume's voxels from its floor.
int voxelsUp(WorldMake* make, float height)
{
    return int(floor((height - make->floor) / make->voxel + ringRounding(make)));
}

// The rivers' water over voxel column (x, z) of the world: in x, how high it stands, in metres of the generator's
// world, read between the four points round it where they all have water and else the highest of them, or
// NO_RIVER_WATER where none has; in y, how many metres of a waterfall pour down there, read between them; in z, the
// lowest water of those points that have any; in w, 1 where every one of them is a waterfall's.
float4 riverWaterAt(WorldMake* make, int x, int z)
{
    uint w = make->riverWindow;
    if (w == 0)
    {
        return float4(NO_RIVER_WATER, 0.0, NO_RIVER_WATER, 0.0);
    }
    int2 c = int2(x >> 6, z >> 6);
    uint2 slot = uint2(uint(c.x + int(w) * 65536), uint(c.y + int(w) * 65536)) % w;
    uint* entry = make->rivers + (slot.y * w + slot.x) * RIVER_WORDS;
    if (int(entry[0]) != c.x || int(entry[1]) != c.y || entry[2] == 0)
    {
        return float4(NO_RIVER_WATER, 0.0, NO_RIVER_WATER, 0.0);
    }
    float fx;
    float fz;
    int i = riverBetween(x - c.x * 64, fx);
    int j = riverBetween(z - c.y * 64, fz);
    uint at = uint(j * RIVER_GRID + i);
    float* water = (float*)(entry + 4) + RIVER_GRID * RIVER_GRID;
    float* falls = water + RIVER_GRID * RIVER_GRID;
    float4 four = float4(water[at], water[at + 1], water[at + RIVER_GRID], water[at + RIVER_GRID + 1]);
    float highest = max(max(four.x, four.y), max(four.z, four.w));
    float top = highest;
    if (min(min(four.x, four.y), min(four.z, four.w)) > NO_RIVER_WATER * 0.5)
    {
        top = lerp(lerp(four.x, four.y, fx), lerp(four.z, four.w, fx), fz);
    }
    float4 drops = float4(falls[at], falls[at + 1], falls[at + RIVER_GRID], falls[at + RIVER_GRID + 1]);
    float fell = lerp(lerp(drops.x, drops.y, fx), lerp(drops.z, drops.w, fx), fz);
    float lowest = highest;
    for (uint k = 0; k < 4; k++)
    {
        lowest = four[k] > NO_RIVER_WATER * 0.5 ? min(lowest, four[k]) : lowest;
    }
    float falling = min(min(drops.x, drops.y), min(drops.z, drops.w)) > 0.0 ? 1.0 : 0.0;
    return float4(top, fell, lowest, falling);
}

// The voxel the top of the rivers' water over voxel column (x, z) is in, counted up from the floor; -1 for none.
int waterTopAt(WorldMake* make, int x, int z)
{
    float4 river = riverWaterAt(make, x, z);
    if (river.x <= NO_RIVER_WATER * 0.5 || river.w > 0.5 || (river.y > 0.0 && river.z > river.x - 0.5))
    {
        return -1;
    }
    return voxelsUp(make, river.y > 0.0 ? river.z : river.x);
}

// What is water at voxel `p` of the world, where it is open, its ground's top `ground` voxels up (src/voxel_volume/
// rivers.rs): a layer at the top of the rivers' and lakes' water, as deep as its top is over the lowest beside it, so
// its steps show no gap. Where a waterfall pours, the voxels thrown over its lip are its water: none between its
// points, and beside them only where a point round has its pool's water, and only as high as that. Its shade goes by how deep the water is
// over the ground, from shallow, where the sand shows through, to deep; within a metre or so of where a fall lands it
// is churned white. As a material, or 0.
static const uint WATER_VOXEL = 43;
static const uint WATER_SHADES = 8;
// The two shades of churned water after the eight of depth.
static const uint CHURNED_VOXEL = WATER_VOXEL + WATER_SHADES;
// How many metres of water each shade is deeper than the one before.
static const float WATER_SHADE_DEPTH = 0.3;

uint waterVoxel(WorldMake* make, int3 p, int ground)
{
    float4 river = riverWaterAt(make, p.x, p.z);
    if (river.x <= NO_RIVER_WATER * 0.5 || river.w > 0.5)
    {
        return 0;
    }
    // Beside a waterfall only where a corner has its pool's water, well under the fall's top.
    bool byFall = river.y > 0.0;
    if (byFall && river.z > river.x - 0.5)
    {
        return 0;
    }
    int top = voxelsUp(make, byFall ? river.z : river.x);
    if (p.y > top)
    {
        return 0;
    }
    int lowest = top;
    for (uint k = 0; k < 4; k++)
    {
        int2 o = k == 0 ? int2(1, 0) : (k == 1 ? int2(-1, 0) : (k == 2 ? int2(0, 1) : int2(0, -1)));
        int beside = waterTopAt(make, p.x + o.x, p.z + o.y);
        lowest = beside >= 0 ? min(lowest, beside) : lowest;
    }
    if (p.y < lowest)
    {
        return 0;
    }
    // Churned where a fall lands near: a fall's point a grid step or two off, its water over this.
    int churned = 0;
    for (uint k = 0; k < 8 && !byFall; k++)
    {
        int reach = k < 4 ? 8 : 16;
        uint way = k & 3u;
        int2 o = way == 0 ? int2(reach, 0) : (way == 1 ? int2(-reach, 0) : (way == 2 ? int2(0, reach) : int2(0, -reach)));
        float4 there = riverWaterAt(make, p.x + o.x, p.z + o.y);
        if (there.y > 0.25 && there.x > river.x + 0.5)
        {
            churned = max(churned, k < 4 ? 2 : 1);
        }
    }
    if (byFall || churned == 2)
    {
        return CHURNED_VOXEL + (unit(hashOf(p.x, p.y, p.z, make->seed + 73)) < 0.5 ? 0u : 1u);
    }
    if (churned == 1 && unit(hashOf(p.x >> 1, p.y, p.z >> 1, make->seed + 74)) < 0.5)
    {
        return CHURNED_VOXEL + 1;
    }
    float deep = float(top - ground) * make->voxel;
    uint shade = uint(clamp(deep / WATER_SHADE_DEPTH + (unit(hashOf(p.x, p.y, p.z, make->seed + 71)) - 0.5) * 0.6, 0.0, float(WATER_SHADES - 1)));
    return WATER_VOXEL + shade;
}

// What the ground is where it is `h` voxels high and its height changes by `across` voxels over four, as warm, wet
// and rocky as the generator says, a river's or a lake's water `water` metres high over it (NO_RIVER_WATER for none):
// gravel under it, and sand along its edge.
uint groundKind(WorldMake* make, int h, int across, float warmth, float wetness, bool rock, float water)
{
    float slope = float(across) / 4.0;
    float top = float(h) * make->voxel + make->floor;
    float above = top - make->seaLevel;
    if (rock || slope > 1.0)
    {
        return GROUND_ROCK;
    }
    if (water > top - 0.1)
    {
        return water > top + 0.3 ? GROUND_GRAVEL : GROUND_SAND;
    }
    if (above < -0.5)
    {
        return GROUND_GRAVEL;
    }
    if (above < 1.0)
    {
        return GROUND_SAND;
    }
    if (warmth < 0.0)
    {
        return GROUND_SNOW;
    }
    if (wetness < 0.12 && warmth > 18.0)
    {
        return GROUND_SAND;
    }
    return GROUND_GRASS;
}

// A world of blocks' biomes (generate/biomes.rs, WorldBiomes::gpu): how many, the header's words, and each biome's
// record of BIOME_WORDS; a column's ground of a biome is GROUND_BIOMES and four times its biome, and which of its
// grounds it is: its own, its steep ground's, its shore's or bare rock.
static const uint BIOME_WORDS = 16;
static const uint GROUND_BIOMES = 8;
static const uint BIOME_OWN = 0;
static const uint BIOME_STEEP = 1;
static const uint BIOME_SHORE = 2;
static const uint BIOME_BARE = 3;

// How far a measure lies outside a biome's range, in shares of its spread (BiomeDef::outside).
float outsideOf(float low, float high, float value, float spread)
{
    float under = low - value;
    float over = value - high;
    return max(max(under, over), 0.0) / max(spread, 1e-6);
}

// Which biome the place at (x, z) of the generator's world is, in metres, with its climate there: the one painted
// nearest a place moved a little by noise, so painted biomes meet with ragged edges; else the one its climate is
// nearest, read a little off by noise, so borders wander (WorldBiomes::index_at, Biomes::at). -1 for none.
int biomeOf(WorldMake* make, float x, float z, float warmth, float wetness, float aboveSea, int laid)
{
    uint* b = make->biomes;
    uint count = b[0];
    if (count == 0u)
    {
        return -1;
    }
    if (b[9] != 0xFFFFFFFFu)
    {
        uint* map = b + b[9];
        float spacing = asfloat(map[0]);
        float size = spacing * 3.0;
        float wx = (fractalNoise(0, x / size, z / size, 2, 0x51u) * 2.0 - 1.0) * spacing * 1.5;
        float wz = (fractalNoise(0, x / size, z / size, 2, 0x7au) * 2.0 - 1.0) * spacing * 1.5;
        float value;
        if (map[3] != 0u && paintedPixel(map, int(floor((x + wx) / spacing)), int(floor((z + wz) / spacing)), value))
        {
            float index = round(value);
            if (index >= 0.0 && index < float(count))
            {
                return int(index);
            }
        }
    }
    // Where the generator's Biome nodes lay the biomes, the one they lay there (WorldBiomes::index_at).
    if (laid != LAID_BY_CLIMATE)
    {
        return laid < int(count) ? laid : -1;
    }
    float wander = asfloat(b[1]);
    float temperature = warmth;
    float humidity = wetness;
    if (wander > 0.0)
    {
        float u = x / asfloat(b[2]);
        float v = z / asfloat(b[2]);
        uint seed = b[3];
        float off1 = (gradientNoise(u, v, seed ^ 1u) + 0.4 * gradientNoise(u * 3.7, v * 3.7, seed ^ 1u ^ 0x9E3779B9u)) * wander;
        float off2 = (gradientNoise(u, v, seed ^ 2u) + 0.4 * gradientNoise(u * 3.7, v * 3.7, seed ^ 2u ^ 0x9E3779B9u)) * wander;
        temperature += off1 * asfloat(b[4]);
        humidity += off2 * asfloat(b[5]);
    }
    int best = -1;
    float least = 0.0;
    float narrowest = 0.0;
    for (uint i = 0; i < count; i++)
    {
        uint* r = b + b[8] + i * BIOME_WORDS;
        float t = outsideOf(asfloat(r[0]), asfloat(r[1]), temperature, asfloat(b[4]));
        float h = outsideOf(asfloat(r[2]), asfloat(r[3]), humidity, asfloat(b[5]));
        float y = outsideOf(asfloat(r[4]), asfloat(r[5]), aboveSea, asfloat(b[6]));
        float away = t * t + h * h + y * y;
        float reach = asfloat(r[6]);
        if (best < 0 || away < least || (away == least && reach < narrowest))
        {
            best = int(i);
            least = away;
            narrowest = reach;
        }
    }
    return best;
}

// What the ground is at voxel column `voxel` of the world, `h` voxels high where its height changes by `across`
// voxels over four, as warm, wet and rocky as the generator says, a river's or lake's water `water` metres high: of its biome's blocks where the generator is a world
// of blocks' (BiomeBlocks::at), else grass, rock, sand, snow or gravel.
uint groundAt(WorldMake* make, int2 voxel, int h, int across, float warmth, float wetness, bool rock, float water, int laid)
{
    // A river's or a lake's bed is its sand or gravel, whatever biome it runs through.
    if (make->biomes == nullptr || water > float(h) * make->voxel + make->floor - 0.1)
    {
        return groundKind(make, h, across, warmth, wetness, rock, water);
    }
    float v = make->voxel;
    float x = (float(voxel.x) + 0.5) * v + make->atX;
    float z = (float(voxel.y) + 0.5) * v + make->atZ;
    float above = float(h) * v + make->floor - make->seaLevel;
    int biome = biomeOf(make, x, z, warmth, wetness, above, laid);
    if (biome < 0)
    {
        return groundKind(make, h, across, warmth, wetness, rock, water);
    }
    uint* r = make->biomes + make->biomes[8] + uint(biome) * BIOME_WORDS;
    uint kind = BIOME_OWN;
    if (rock)
    {
        kind = BIOME_BARE;
    }
    else if (r[10] != 0xFFFFFFFFu && float(across) / 4.0 >= asfloat(r[11]))
    {
        kind = BIOME_STEEP;
    }
    else if (r[12] != 0xFFFFFFFFu && abs(above) <= asfloat(r[13]))
    {
        kind = BIOME_SHORE;
    }
    return GROUND_BIOMES + uint(biome) * 4u + kind;
}

// Whether grass, flowers and trees grow on ground `top`: grass, or a biome's own ground of a green block.
bool growsOn(WorldMake* make, uint top)
{
    if (top < GROUND_BIOMES)
    {
        return top == GROUND_GRASS;
    }
    uint biome = (top - GROUND_BIOMES) >> 2;
    if (((top - GROUND_BIOMES) & 3u) != BIOME_OWN)
    {
        return false;
    }
    uint block = make->biomes[make->biomes[8] + biome * BIOME_WORDS + 7];
    return block != 0xFFFFFFFFu && ((make->biomes[make->biomes[10] + block] >> 16) & 1u) != 0u;
}

// The colour of a block a biome names, by its place in its blocks, in one of its two shades, or none.
uint biomeBlock(WorldMake* make, uint block, float grain)
{
    if (block == 0xFFFFFFFFu)
    {
        return 0u;
    }
    uint places = make->biomes[make->biomes[10] + block];
    return (grain < 0.55 ? places & 255u : (places >> 8) & 255u) + 1u;
}

// What the ground is at a column of the generator's: its height and how steep it is round it, and its climate.
uint groundOf(WorldMake* make, uint job, int x, int z)
{
    int h = heightOf(make, job, x, z);
    int across = max(abs(heightOf(make, job, x + 2, z) - heightOf(make, job, x - 2, z)), abs(heightOf(make, job, x, z + 2) - heightOf(make, job, x, z - 2)));
    uint climate = make->grounds[job * SIDE * SIDE + uint((z + BORDER) * SIDE + x + BORDER)];
    float warmth = float(climate & 255u) - 128.0;
    float wetness = float((climate >> 8) & 255u) / 255.0;
    int2 voxel = make->jobs[job].column * 64 + int2(x, z);
    int laid = make->laid[job * SIDE * SIDE + uint((z + BORDER) * SIDE + x + BORDER)];
    return groundAt(make, voxel, h, across, warmth, wetness, ((climate >> 16) & 1u) != 0, riverAt(make, voxel.x, voxel.y).y, laid);
}

// A biome's rock layers at voxel `p` of the world (generate/strata.rs, Strata::block): the place among its blocks of
// the band at the voxel's height less the layers' lift at its column, by their lean and wander; 0xFFFFFFFF where the
// biome of record `r` has none, or its thinnest band is thinner than most of a voxel. Its words: how many bands, how
// tall a repeat is, the lean along x and z, the wander and its seed, the thinnest band, then each band's block and
// the height of its top within a repeat.
uint strataBlock(WorldMake* make, uint* r, int3 p)
{
    if (r[15] == 0xFFFFFFFFu)
    {
        return 0xFFFFFFFFu;
    }
    uint* s = make->biomes + r[15];
    uint count = s[0];
    float v = make->voxel;
    if (count == 0u || asfloat(s[6]) < v * 0.75)
    {
        return 0xFFFFFFFFu;
    }
    float x = (float(p.x) + 0.5) * v + make->atX;
    float z = (float(p.z) + 0.5) * v + make->atZ;
    float wander = asfloat(s[4]);
    float lift = x * asfloat(s[2]) + z * asfloat(s[3]) + (wander > 0.0 ? wander * gradientNoise(x / 450.0, z / 450.0, s[5]) : 0.0);
    float height = (float(p.y) + 0.5) * v + make->floor - lift;
    float period = asfloat(s[1]);
    float within = height - floor(height / period) * period;
    for (uint i = 0; i < count; i++)
    {
        if (within < asfloat(s[8 + i * 2]))
        {
            return s[7 + i * 2];
        }
    }
    return s[7];
}

uint groundVoxel(WorldMake* make, uint top, int under, int3 p)
{
    float grain = unit(hashOf(p.x >> 1, p.y >> 1, p.z >> 1, make->seed + 31));
    if (top >= GROUND_BIOMES && make->biomes != nullptr)
    {
        // A biome's blocks down from the top: its top block a block deep, its under block as deep as it says, then
        // its deep block (generate/blocks columns_at); steep ground its steep block, a shore its shore block, bare
        // rock its deep block all the way; its rock layers in place of its deep and steep blocks.
        uint* r = make->biomes + make->biomes[8] + ((top - GROUND_BIOMES) >> 2) * BIOME_WORDS;
        uint kind = (top - GROUND_BIOMES) & 3u;
        float block = max(asfloat(make->biomes[11]), make->voxel);
        float down = float(under) * make->voxel;
        uint upper = r[7];
        uint lower = r[8];
        if (kind == BIOME_STEEP)
        {
            upper = r[10];
            lower = r[10];
        }
        else if (kind == BIOME_SHORE)
        {
            upper = r[12];
            lower = r[8] == 0xFFFFFFFFu ? r[12] : r[8];
        }
        else if (kind == BIOME_BARE)
        {
            upper = r[9];
            lower = r[9];
        }
        uint chosen = down < block ? upper : (down < block + asfloat(r[14]) ? lower : r[9]);
        // Its rock in layers, where it has them: under its top layers, or all the way up where the ground is steep or
        // bare, in place of its deep or steep block (Column::block).
        if (kind == BIOME_STEEP || kind == BIOME_BARE || down >= block + asfloat(r[14]))
        {
            uint band = strataBlock(make, r, p);
            chosen = band == 0xFFFFFFFFu ? chosen : band;
        }
        uint made = biomeBlock(make, chosen, grain);
        if (made != 0u)
        {
            return made;
        }
        top = GROUND_ROCK;
    }
    switch (top)
    {
    case GROUND_ROCK:
        return grain < 0.5 ? 15u : (grain < 0.8 ? 14u : 16u);
    case GROUND_SAND:
        return grain < 0.65 ? 17u : 18u;
    case GROUND_SNOW:
        return under <= 2 ? (grain < 0.75 ? 19u : 20u) : 15u;
    case GROUND_GRAVEL:
        return grain < 0.5 ? 21u : 22u;
    case GROUND_DIRT:
        return 2u;
    default:
        return under == 0 ? 1u : 2u;
    }
}

// The voxel of a flower at `p` (in the world's voxels), or 0: each flower in a cell half a metre across, as
// VoxelGround::flowers_into places them; a voxel looks in its own cell and those round it.
uint flowerAt(WorldMake* make, uint job, int3 p)
{
    if (make->flowers <= 0.0)
    {
        return 0;
    }
    float v = make->voxel;
    float cell = 0.5;
    uint seed = make->seed + 13;
    int2 home = int2(floor(float2(p.xz) * v / cell));
    uint found = 0;
    for (int dz = -1; dz <= 1; dz++)
    {
        for (int dx = -1; dx <= 1; dx++)
        {
            int cx = home.x + dx;
            int cz = home.y + dz;
            float patch = fbm(float(cx) * cell / 6.0, float(cz) * cell / 6.0, seed);
            float chance = make->flowers * (0.3 + 1.4 * max(patch - 0.4, 0.0));
            // A ring's flowers are larger by its voxels: fewer of them, so they colour as much of the ground.
            if (coarseRing(make))
            {
                chance *= (make->fine / make->voxel) * (make->fine / make->voxel);
            }
            if (unit(hashOf(cx, 3, cz, seed)) > chance)
            {
                continue;
            }
            float ax = (float(cx) + unit(hashOf(cx, 1, cz, seed))) * cell;
            float az = (float(cz) + unit(hashOf(cx, 2, cz, seed))) * cell;
            int x = int(floor(ax / v));
            int z = int(floor(az / v));
            // No flower reaches further than two voxels from its stem, which stands on its column's grass.
            int2 foot = int2(x, z) - make->jobs[job].column * 64;
            // The foot's column is read only once it is near: one further may be out of the job's columns.
            if (abs(p.x - x) > 2 || abs(p.z - z) > 2)
            {
                continue;
            }
            uint footColumn = columnOf(make, job, foot.x, foot.y);
            if (columnTop(footColumn) != GROUND_GRASS || columnBare(footColumn) || columnCovered(footColumn))
            {
                continue;
            }
            int base = surfaceOf(make, job, foot.x, foot.y);
            int stem = int(max((0.3 + unit(hashOf(cx, 5, cz, seed)) * 0.4) / v, 2.0));
            int top = base + stem;
            int ox = p.x - x;
            int oz = p.z - z;
            int y = p.y;
            uint m = 0;
            if (ox == 0 && oz == 0 && y > base && y <= top)
            {
                m = 12;
            }
            uint kind = uint(unit(hashOf(cx, 4, cz, seed)) * 4.0);
            if (kind == 0)
            {
                int r2 = ox * ox + oz * oz;
                if ((y == top + 1 || y == top + 2) && r2 <= 8 && (r2 < 5 || unit(hashOf(p.x, top, p.z, seed)) < 0.6))
                {
                    m = 8;
                }
                if (ox == 0 && oz == 0 && y == top + 3)
                {
                    m = 13;
                }
            }
            else if (kind == 1)
            {
                if (ox >= 0 && ox <= 1 && oz >= 0 && oz <= 1 && y >= top - 4 && y <= top + 2 && unit(hashOf(p.x, y, p.z, seed)) < 0.85)
                {
                    m = 9;
                }
            }
            else if (kind == 2)
            {
                if (abs(ox) <= 1 && abs(oz) <= 1 && y > top && y <= top + 3)
                {
                    m = 10;
                }
            }
            else
            {
                if (abs(ox) + abs(oz) <= 1 && y == top + 1)
                {
                    m = 11;
                }
                if (ox == 0 && oz == 0 && y == top + 2)
                {
                    m = 13;
                }
            }
            // A later flower is set over an earlier one, as the CPU sets them in order.
            if (m != 0)
            {
                found = m;
            }
        }
    }
    return found;
}


// What grows where (src/voxel_volume/growth.rs): how many areas and kinds of cover there are and where their records
// start, then each kind of tree's rules, the tags it keeps within and out of, a bit each. An area: the box its outline
// lies in, the lowest and highest ground it holds, in voxels, its tags, and where its corners start and how many; the
// corners X and Z in voxels from the volume's corner. A kind of cover: its rules, the ground it grows on (a bit for
// each kind of ground), its shape and the ground it turns its own to, how much of the ground grows a stalk, how tall
// it grows and how far apart its rows are in voxels, and its first colour in the palette.
static const uint GROWTH_TREES_AT = 4;
static const uint AREA_WORDS = 9;
static const uint COVER_WORDS = 8;
static const uint COVER_MEADOW = 0;
static const uint COVER_WHEAT = 1;
static const uint COVER_BARLEY = 2;
static const uint COVER_FLAX = 3;
static const uint COVER_CABBAGE = 4;

// Whether `p` lies inside the outline of `count` corners from word `start`, as AreaLayer::holds finds it on the CPU.
bool insideOutline(WorldMake* make, uint start, uint count, float2 p)
{
    bool within = false;
    for (uint i = 0; i < count; i++)
    {
        uint j = i + 1 == count ? 0u : i + 1;
        float2 a = float2(asfloat(make->growth[start + i * 2]), asfloat(make->growth[start + i * 2 + 1]));
        float2 b = float2(asfloat(make->growth[start + j * 2]), asfloat(make->growth[start + j * 2 + 1]));
        if ((a.y > p.y) != (b.y > p.y))
        {
            float cross = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if (p.x < cross)
            {
                within = !within;
            }
        }
    }
    return within;
}

// The tags, a bit each, of the areas holding the middle of voxel column `column` of the world, its ground `h` voxels
// up.
uint areaTagsAt(WorldMake* make, int2 column, int h)
{
    uint* growth = make->growth;
    float2 p = float2(column) + 0.5;
    uint tags = 0;
    for (uint a = 0; a < growth[0]; a++)
    {
        uint* area = growth + growth[2] + a * AREA_WORDS;
        if ((tags & area[6]) == area[6] || h < int(area[4]) || h > int(area[5]))
        {
            continue;
        }
        if (p.x < asfloat(area[0]) || p.y < asfloat(area[1]) || p.x > asfloat(area[2]) || p.y > asfloat(area[3]))
        {
            continue;
        }
        if (insideOutline(make, area[7], area[8], p))
        {
            tags |= area[6];
        }
    }
    return tags;
}

// Whether what keeps within the areas of tags `within` (anywhere for none) and out of those of `never` grows where the
// areas' tags are `tags`.
bool rulesAllow(uint within, uint never, uint tags)
{
    return (within == 0 || (tags & within) != 0) && (tags & never) == 0;
}

// Whether kind `kind` of tree grows with its foot at voxel column `foot`, its ground `h` voxels up.
bool treeAllowed(WorldMake* make, uint kind, int2 foot, int h)
{
    uint within = make->growth[GROWTH_TREES_AT + kind * 2];
    uint never = make->growth[GROWTH_TREES_AT + kind * 2 + 1];
    return (within == 0 && never == 0) || rulesAllow(within, never, areaTagsAt(make, foot, h));
}

// What a kind of cover `cover` (its record), its `k`th, grows on voxel column `at` of the world: how tall it stands,
// its stem's and its head's materials and how long its head is, and whether flowers grow among it.
void growCover(WorldMake* make, uint* cover, uint k, int2 at, out uint blade, out uint stem, out uint head, out uint headLength, out bool flowers)
{
    uint shape = cover[3] & 255u;
    float density = asfloat(cover[4]);
    float tall = asfloat(cover[5]);
    int rows = int(cover[6]);
    uint first = cover[7] + 1;
    uint seed = make->seed + 61 + k * 17;
    uint r = hashOf(at.x, 40, at.y, seed);
    uint shade = hashOf(at.x, 41, at.y, seed);
    blade = 0;
    stem = first + (shade & 1u);
    head = first + 2 + ((shade >> 1) & 1u);
    headLength = 0;
    flowers = shape == COVER_MEADOW;
    if (shape == COVER_CABBAGE)
    {
        // A head in each cell of the rows, most of them, a little off its middle: a dome of pale leaves, ringed by
        // darker ones spread low.
        float side = float(max(rows, 2));
        int2 cell = int2(floor(float2(at) / side));
        if (unit(hashOf(cell.x, 42, cell.y, seed)) >= density)
        {
            return;
        }
        float2 off = float2(unit(hashOf(cell.x, 43, cell.y, seed)), unit(hashOf(cell.x, 44, cell.y, seed))) - 0.5;
        float2 middle = (float2(cell) + 0.5 + off * 0.2) * side;
        float radius = max(tall * 0.5 * (0.85 + 0.3 * unit(hashOf(cell.x, 45, cell.y, seed))), 1.0);
        float2 d = float2(at) + 0.5 - middle;
        float d2 = dot(d, d);
        if (d2 <= radius * radius)
        {
            blade = uint(max(sqrt(radius * radius - d2) * 0.85 + 1.0, 1.0));
            headLength = d2 < radius * radius * 0.4 ? min(blade, 7u) : 1u;
        }
        else if (d2 <= radius * radius * 2.6 && unit(r) < 0.55)
        {
            blade = 1 + ((r >> 8) & 1u);
        }
        return;
    }
    // Stalks, a voxel across, along their rows.
    bool inRow = rows <= 0 || ((at.y % rows) + rows) % rows == 0;
    if (!inRow || unit(r) >= density)
    {
        return;
    }
    float v = make->voxel;
    blade = uint(clamp(tall * (0.85 + 0.3 * unit(hashOf(at.x, 46, at.y, seed))), 1.0, 255.0));
    switch (shape)
    {
    case COVER_WHEAT:
        headLength = uint(clamp(0.1 / v, 1.0, 7.0));
        break;
    case COVER_BARLEY:
        headLength = uint(clamp(0.14 / v, 1.0, 7.0));
        break;
    case COVER_FLAX:
        headLength = unit(hashOf(at.x, 47, at.y, seed)) < 0.6 ? 1u : 0u;
        break;
    default:
        // A few of the tallest blades have gone to seed.
        headLength = float(blade) * v > 0.3 && unit(hashOf(at.x, 47, at.y, seed)) < 0.3 ? uint(clamp(0.06 / v, 1.0, 7.0)) : 0u;
        break;
    }
}

// The first kind of cover that grows on voxel column `at` of the world, its ground of kind `top` `h` voxels up, and
// what it grows there, its ground turned to the kind's soil: false where none does.
bool coverAt(WorldMake* make, int2 at, int h, inout uint top, inout uint blade, inout uint stem, inout uint head, inout uint headLength, inout bool flowers)
{
    uint* growth = make->growth;
    bool asked = false;
    uint tags = 0;
    for (uint k = 0; k < growth[1]; k++)
    {
        uint* cover = growth + growth[3] + k * COVER_WORDS;
        if ((cover[2] & (1u << top)) == 0)
        {
            continue;
        }
        if (cover[0] != 0 || cover[1] != 0)
        {
            if (!asked)
            {
                tags = areaTagsAt(make, at, h);
                asked = true;
            }
            if (!rulesAllow(cover[0], cover[1], tags))
            {
                continue;
            }
        }
        uint soil = (cover[3] >> 8) & 255u;
        top = soil != 0 ? soil - 1 : top;
        growCover(make, cover, k, at, blade, stem, head, headLength, flowers);
        return true;
    }
    return false;
}

int lowOf(WorldMake* make, uint job, int x, int z)
{
    int h = heightOf(make, job, x, z);
    int around = min(min(heightOf(make, job, x, z - 1), heightOf(make, job, x, z + 1)), min(heightOf(make, job, x - 1, z), heightOf(make, job, x + 1, z)));
    return min(around, h) - 1;
}

// The spread program run at every fourth column of each job's columns and their border, each way, from the first
// (whose place in the world is a whole number of SPREAD_APART), for the columns pass to read between.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldSpread(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount || id.x >= uint(SPREAD_SIDE * SPREAD_SIDE) || make->spreadWords == 0)
    {
        return;
    }
    int2 corner = make->jobs[job].column * 64;
    int x = corner.x - BORDER + int(id.x % SPREAD_SIDE) * SPREAD_APART;
    int z = corner.y - BORDER + int(id.x / SPREAD_SIDE) * SPREAD_APART;
    float made[MOST_SPREAD];
    runSpread(make, x, z, made);
    for (uint k = 0; k < make->spreadCount; k++)
    {
        make->spreadGrid[(job * uint(SPREAD_SIDE * SPREAD_SIDE) + id.x) * make->spreadCount + k] = asuint(made[k]);
    }
}

// A ring's ground program run at every second column of each job's columns and their border, each way, from the first
// (whose place in the world is a whole number of RING_APART), for the columns pass to read between.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldRingGround(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount || id.x >= uint(RING_SIDE * RING_SIDE) || make->ringWords == 0)
    {
        return;
    }
    int2 corner = make->jobs[job].column * 64;
    int x = corner.x - BORDER + int(id.x % RING_SIDE) * RING_APART;
    int z = corner.y - BORDER + int(id.x / RING_SIDE) * RING_APART;
    float4 ground = runRingGround(make, x, z);
    uint at = (job * uint(RING_SIDE * RING_SIDE) + id.x) * 4u;
    make->ringGrid[at] = asuint(ground.x);
    make->ringGrid[at + 1] = asuint(ground.y);
    make->ringGrid[at + 2] = asuint(ground.z);
    make->ringGrid[at + 3] = asuint(ground.w);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldColumns(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount || id.x >= uint(SIDE * SIDE))
    {
        return;
    }
    int2 corner = make->jobs[job].column * 64;
    int x = corner.x + int(id.x % SIDE) - BORDER;
    int z = corner.y + int(id.x / SIDE) - BORDER;
    if (make->programWords == 0)
    {
        make->heights[job * SIDE * SIDE + id.x] = heightAt(make, x, z);
        make->grounds[job * SIDE * SIDE + id.x] = 128u + (128u << 8);
        make->laid[job * SIDE * SIDE + id.x] = LAID_BY_CLIMATE;
        return;
    }
    uint* carried = make->carried + (job * SIDE * SIDE + id.x) * make->carriedCount;
    bool ring = make->ringWords != 0;
    float4 ground = float4(0.0);
    if (ring)
    {
        // A ring's ground read between what the ring ground pass made two columns apart.
        int i = int(id.x % SIDE) / RING_APART;
        int j = int(id.x / SIDE) / RING_APART;
        ground = ringBetween(x, z, ringGroundOf(make, job, i, j), ringGroundOf(make, job, i + 1, j), ringGroundOf(make, job, i, j + 1),
            ringGroundOf(make, job, i + 1, j + 1), ringLaysBiomes(make));
    }
    // The ground's program, or what a ring's columns carry up.
    Generated made;
    float slots[GENERATOR_SLOTS];
    if (!ring)
    {
        runProgram(make, RUN_GROUND, columnMiddle(make, x, z, 0.0), carried, slots);
        made = columnMade(make, slots, carried);
    }
    else
    {
        runProgram(make, RUN_RING_CARRIED, columnMiddle(make, x, z, ground.x), carried, slots);
        made = ringColumnMade(make, ground, slots, carried);
    }
    // The rivers' cut, laid in from the CPU, over the ground the program made without them.
    make->heights[job * SIDE * SIDE + id.x] = voxelsUp(make, made.height + riverAt(make, x, z).x);
    uint warmth = uint(clamp(round(made.warmth) + 128.0, 0.0, 255.0));
    uint wetness = uint(clamp(made.wetness * 255.0, 0.0, 255.0));
    uint rock = made.rock > 0.5 ? 1u : 0u;
    make->grounds[job * SIDE * SIDE + id.x] = warmth | (wetness << 8) | (rock << 16);
    make->laid[job * SIDE * SIDE + id.x] = made.laid;
}

// What the columns carry up that is read between what the spread pass made, at each column of each job's columns and
// their border: apart from the columns pass, so the finest ring's columns are made beside the spread pass.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldBetween(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount || id.x >= uint(SIDE * SIDE) || make->programWords == 0)
    {
        return;
    }
    int2 corner = make->jobs[job].column * 64;
    int x = corner.x + int(id.x % SIDE) - BORDER;
    int z = corner.y + int(id.x / SIDE) - BORDER;
    uint* carried = make->carried + (job * SIDE * SIDE + id.x) * make->carriedCount;
    carriedBetweenOfJob(make, job, int(id.x % SIDE), int(id.x / SIDE), int2(x, z), carried);
}

// What the tops pass looks into the Volume at a column for, as it finds the column's surface.
static const uint LOOK_AT_GROUND = 0;
static const uint LOOK_OVER_GROUND = 1;
static const uint LOOK_FROM_TOP = 2;
static const uint LOOK_STRIDING = 3;
static const uint LOOK_HALVING = 4;

[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldTops(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount || id.x >= uint(TOPS * TOPS))
    {
        return;
    }
    int lx = int(id.x % TOPS) - TOP_BORDER;
    int lz = int(id.x / TOPS) - TOP_BORDER;
    int2 corner = make->jobs[job].column * 64;
    int x = corner.x + lx;
    int z = corner.y + lz;
    uint top = make->programWords == 0 ? GROUND_GRASS : groundOf(make, job, lx, lz);
    // With a Volume, the column's surface is its top solid voxel with open air over it within four metres of its
    // ground's height, found going down through the air by half as far as the Volume says the ground is, two voxels
    // at least, and then halving the last step. Where there is ground over all of that, or none in it, the column is
    // bare: nothing grows on it, though what the ground is there still colours the Volume's ground open to the sky.
    bool bare = false;
    int surface = heightOf(make, job, lx, lz);
    if (hasVolume(make))
    {
        int h = surface;
        int reach = int(min(4.0 / make->voxel, 1024.0));
        int lowest = h - reach;
        int y = h;
        // Mostly the Volume leaves the ground's height where it was: two looks find that, at the ground and over it.
        // Else from `reach` over it down, by strides of half as far as the Volume says the ground is, to the first
        // voxel in the ground, then halving the last stride between that and the open voxel over it. Each look is a
        // round of one loop, the one place the Volume's program is run from (see runProgram): what the look is for in
        // `step`, and the voxel looked at `asked` up.
        uint step = LOOK_AT_GROUND;
        int asked = h;
        float d = 0.0;
        int stride = 0;
        int open = 0;
        int solid = 0;
        bool found = true;
        [loop]
        while (true)
        {
            float look = densityAt(make, job, lx, asked, lz);
            if (step == LOOK_AT_GROUND && look > 0.0)
            {
                step = LOOK_OVER_GROUND;
                asked = h + 1;
                continue;
            }
            if (step == LOOK_OVER_GROUND && look <= 0.0)
            {
                break;
            }
            if (step == LOOK_AT_GROUND || step == LOOK_OVER_GROUND)
            {
                found = false;
                y = h + reach;
                step = LOOK_FROM_TOP;
                asked = y;
                continue;
            }
            if (step == LOOK_FROM_TOP)
            {
                d = look;
                bare = d > 0.0;
                if (bare)
                {
                    break;
                }
            }
            else if (step == LOOK_STRIDING && look > 0.0)
            {
                open = y;
                solid = y - stride;
                step = LOOK_HALVING;
            }
            else if (step == LOOK_STRIDING)
            {
                y -= stride;
                d = look;
            }
            else if (look > 0.0)
            {
                solid = asked;
            }
            else
            {
                open = asked;
            }
            if (step == LOOK_HALVING && open - solid > 1)
            {
                asked = (open + solid) / 2;
                continue;
            }
            if (step == LOOK_HALVING)
            {
                y = solid;
                found = true;
                break;
            }
            if (y <= lowest)
            {
                break;
            }
            stride = clamp(int(-d * 0.5 / make->voxel), 2, y - lowest);
            asked = y - stride;
            step = LOOK_STRIDING;
        }
        bare = bare || !found;
        surface = y;
        uint at = job * SIDE * SIDE + uint((lz + BORDER) * SIDE + lx + BORDER);
        int offset = bare ? 0 : clamp(y - h, -16000, 16000);
        make->grounds[at] = (make->grounds[at] & 0x1FFFFu) | (uint(offset + 16384) << 17);
    }
    uint seed = make->seed + 21;
    uint r = hashOf(x, 0, z, seed);
    uint blade = 0;
    // A biome's ground: the kind its grass, cover and flowers go by is grass where its top block grows grass, else
    // rock; what it is made of is kept beside the column's word.
    uint biomeGround = 0;
    if (top >= GROUND_BIOMES)
    {
        biomeGround = top;
        top = growsOn(make, top) ? GROUND_GRASS : GROUND_ROCK;
    }
    uint stem = 3 + (r & 3u);
    uint head = 7;
    uint headLength = 0;
    bool flowers = true;
    // Cover takes the column where a kind grows on its ground, in place of the grass.
    bool covered = !bare && coverAt(make, int2(x, z), surface, top, blade, stem, head, headLength, flowers);
    if (!covered && top == GROUND_GRASS && !bare && coarseRing(make))
    {
        // A ring's blades grow with the finer ring's chance and as tall as its, in whole voxels of the ring's own, each
        // rounded up or down by chance as far as it is between them: a ring has as much grass as the finest, in
        // fewer blades the coarser, so a meadow thins out ring by ring rather than going bare at one ring's edge.
        float tallest = max(max(make->grassHeight, 0.0) / make->fine, 1.0);
        if (unit(r) < make->grass)
        {
            float tall = (1.0 + unit(hashOf(x, 1, z, seed)) * tallest) * make->fine / make->voxel;
            blade = uint(floor(tall + unit(hashOf(x, 2, z, seed))));
            headLength = float(blade) * make->voxel > 0.2 ? 1u : 0u;
        }
    }
    else if (!covered && top == GROUND_GRASS && !bare && unit(r) < make->grass)
    {
        float tallest = max(max(make->grassHeight, 0.0) / make->voxel, 1.0);
        blade = 1 + uint(unit(hashOf(x, 1, z, seed)) * tallest);
        headLength = float(blade) * make->voxel > 0.2 ? 1u : 0u;
    }
    // A biome's blades are its top block's colour, a shade each, their heads its own.
    if (biomeGround != 0 && !covered && make->biomes != nullptr)
    {
        uint block = make->biomes[make->biomes[8] + ((biomeGround - GROUND_BIOMES) >> 2) * BIOME_WORDS + 7];
        uint places = make->biomes[make->biomes[10] + block];
        stem = min((((r >> 4) & 1u) == 0u ? places & 255u : (places >> 8) & 255u) + 1u, 255u);
        head = min((places & 255u) + 1u, 255u);
    }
    // Grass, cover and crops cut: what was under the cut stays, the tips over it gone, their heads and flowers with
    // them. The cut is kept in the finest ring's voxels.
    int2 finest = int2(floor((float2(float(x), float(z)) + 0.5) * make->voxel / make->fine));
    uint left = cutLeft(make, finest.x, finest.y);
    if (left < 255u)
    {
        uint kept = uint(floor(float(left) * make->fine / make->voxel));
        if (kept < blade)
        {
            blade = kept;
            headLength = 0u;
            flowers = false;
        }
    }
    make->columnGrounds[job * TOPS * TOPS + id.x] = biomeGround;
    make->columns[job * TOPS * TOPS + id.x] = min(blade, 255u) | (stem << 8) | (top << 16) | (bare ? 1u << 19 : 0u)
        | (min(headLength, 7u) << 20) | (flowers ? 0u : 1u << 23) | (head << 24);
}

// Trees (src/voxel_volume/trees.rs): each kind grown as a few plants, each plant's voxels made once on the CPU in each
// of four turns. A trees pass places them round each job's column, at most one in each cell TREE_CELL metres square,
// by hash, where the ground grows grass, each with its plant's box on the bricks' grid, so the plant's bricks are the
// world's. A brick that is one tree's alone names its plant's brick; one that trees share, or a tree and the ground,
// is worked out of them all.
static const uint MAX_TREES = 256;
static const uint TREE_WORDS = 8;
static const uint TREE_VARIANTS = 4;
static const float TREE_CELL = 5.0;
static const uint TREE_KINDS_AT = 4;
static const uint TREE_PLANTS_AT = TREE_KINDS_AT + 8 * 4;
static const uint TREE_PLANT_WORDS = 8;
static const uint MOST_CARRIED_HERE = 24;
static const uint MODELS_AT = 4;
static const uint MODEL_WORDS = 8;
static const uint MODEL_SECTOR_WORDS = 25;

// How many trees stand round a job's column.
uint treeCount(WorldMake* make, uint job)
{
    return min(make->counters[MAX_JOBS * COUNTERS + 8 + job], MAX_TREES);
}

// A tree placed round a job's column: the least corner of its plant's box in the world's voxels, on the bricks' grid,
// which of the plants' turns it is, and the size of the box.
int* treeOf(WorldMake* make, uint job, uint t)
{
    return make->trees + (job * MAX_TREES + t) * TREE_WORDS;
}

// How many voxels a block of a tree is a side: a metre's.
int blockVoxels(WorldMake* make)
{
    return max(int(round(1.0 / make->voxel)), 1);
}

// Whether a tree's box reaches the box of voxels from `low` to `high` of the world.
bool treeReaches(WorldMake* make, int* tree, int3 low, int3 high)
{
    int3 least = int3(tree[0], tree[1], tree[2]);
    int3 most = least + int3(tree[5], tree[6], tree[7]) - 1;
    return all(high >= least) && all(low <= most);
}

// Whether a group of leaves with only a few of its voxels is kept: three in five, by hash (bricks::loosely_kept).
bool looselyKept(uint seed, uint group)
{
    uint h = seed * 0x9E3779B9u ^ group * 0x85EBCA6Bu;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    return (h >> 8) % 5u < 3u;
}

// The brick of a tree's plant at the brick of the world whose least voxel is `p`, among the shared room's: -1 for none.
int treeBrick(WorldMake* make, int* tree, int3 p)
{
    uint* r = make->models + MODELS_AT + uint(tree[3]) * MODEL_WORDS;
    int3 b = (p - int3(tree[0], tree[1], tree[2])) >> 3;
    int3 count = int3(int(r[0]), int(r[1]), int(r[2]));
    if (any(b < 0) || any(b >= count * 8))
    {
        return -1;
    }
    int3 s = b >> 3;
    uint* sector = make->models + r[3] + uint((s.y * count.z + s.z) * count.x + s.x) * MODEL_SECTOR_WORDS;
    if (sector[24] == EMPTY)
    {
        return -1;
    }
    int3 l = b & 7;
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    uint word = sector[index >> 5];
    if (((word >> (index & 31u)) & 1u) == 0u)
    {
        return -1;
    }
    uint before = (sector[16 + (index >> 6)] >> (((index >> 5) & 1u) * 16u)) & 0xFFFFu;
    return int(sector[24] + before + countbits(word & ((1u << (index & 31u)) - 1u)));
}

// What a plant's brick has at its voxel `l`: a palette place and one, or nothing.
uint treeVoxel(WorldMake* make, int brick, int3 l)
{
    uint* bits = make->bricks + uint(brick) * BRICK_WORDS;
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    if (((bits[index >> 5] >> (index & 31u)) & 1u) == 0u)
    {
        return 0;
    }
    uint before = countbits(bits[index >> 5] & ((1u << (index & 31u)) - 1u));
    for (uint k = 0; k < (index >> 5); k++)
    {
        before += countbits(bits[k]);
    }
    uint at = bits[18] + before;
    return ((make->materials[at >> 2] >> ((at & 3u) * 8u)) & 255u) + 1u;
}

// Whether the ground at voxel column `foot` of the world grows grass, and how high it is there: worked out afresh,
// as a tree's foot may be outside the job's columns. `carried` is room for what the column carries up.
bool grassAt(WorldMake* make, int2 foot, uint* carried, out int h)
{
    int tall = int(make->tall) * 64;
    if (make->programWords == 0)
    {
        h = heightAt(make, foot.x, foot.y);
        return h >= 0 && h < tall - 1;
    }
    // Every run of the generator's programs in one loop (see runProgram): for each of the ground two columns east, west,
    // north and south, then at the foot itself, the ground's program, or a ring's ground at the four columns round it and
    // what its columns carry up; then the spread program at the four columns round the foot, for what is read between
    // them; then, with a Volume, how far into its ground the foot is and the voxel over it.
    bool ring = make->ringWords != 0;
    uint perColumn = ring ? (make->ringCarriedWords != 0 ? 5u : 4u) : 1u;
    uint columnRuns = 5u * perColumn;
    uint spreadRuns = make->spreadWords != 0 ? 4u : 0u;
    uint runs = columnRuns + spreadRuns + (hasVolume(make) ? 2u : 0u);
    int lineX = spreadLine(foot.x) * SPREAD_APART;
    int lineZ = spreadLine(foot.y) * SPREAD_APART;
    // Each set before it is read: the loop's rounds go in order.
    int around[4] = { 0, 0, 0, 0 };
    float4 ground[4] = { float4(0.0), float4(0.0), float4(0.0), float4(0.0) };
    float4 spread[MOST_SPREAD];
    for (uint n = 0; n < MOST_SPREAD; n++)
    {
        spread[n] = float4(0.0);
    }
    Generated made;
    made.height = 0.0;
    made.warmth = 0.0;
    made.wetness = 0.0;
    made.rock = 0.0;
    made.laid = LAID_BY_CLIMATE;
    h = 0;
    [loop]
    for (uint r = 0; r < runs; r++)
    {
        uint side = r / perColumn;
        uint k = r % perColumn;
        int2 column = side >= 4u ? foot : foot + int2(side == 0u ? 2 : side == 1u ? -2 : 0, side == 2u ? 2 : side == 3u ? -2 : 0);
        int2 line = column - int2(column.x & 1, column.y & 1);
        uint corner = r - columnRuns;
        float4 between = ringBetween(column.x, column.y, ground[0], ground[1], ground[2], ground[3], ringLaysBiomes(make));
        uint which = RUN_VOLUME;
        float3 at = voxelMiddle(make, int3(foot.x, h + int(r - columnRuns - spreadRuns), foot.y));
        if (r < columnRuns && !ring)
        {
            which = RUN_GROUND;
            at = columnMiddle(make, column.x, column.y, 0.0);
        }
        else if (r < columnRuns && k < 4u)
        {
            which = RUN_RING;
            at = columnMiddle(make, line.x + int(k & 1u) * RING_APART, line.y + int(k >> 1) * RING_APART, 0.0);
        }
        else if (r < columnRuns)
        {
            which = RUN_RING_CARRIED;
            at = columnMiddle(make, column.x, column.y, between.x);
        }
        else if (r < columnRuns + spreadRuns)
        {
            which = RUN_SPREAD;
            at = columnMiddle(make, lineX + int(corner & 1u) * SPREAD_APART, lineZ + int(corner >> 1) * SPREAD_APART, 0.0);
        }
        float slots[GENERATOR_SLOTS];
        runProgram(make, which, at, carried, slots);
        if (which == RUN_RING)
        {
            ground[k] = ringGroundMade(make, slots);
        }
        if (which == RUN_SPREAD)
        {
            for (uint n = 0; n < MOST_SPREAD; n++)
            {
                spread[n][corner] = spreadMade(make, slots, n);
            }
        }
        // A column's ground, once its last run is made.
        if (r < columnRuns && k == perColumn - 1u)
        {
            made = ring ? ringColumnMade(make, ringBetween(column.x, column.y, ground[0], ground[1], ground[2], ground[3], ringLaysBiomes(make)), slots, carried) : columnMade(make, slots, carried);
            if (side < 4u)
            {
                around[side] = voxelsUp(make, made.height + riverAt(make, column.x, column.y).x);
            }
        }
        // Once the foot's own column is made, and what is read between columns round it: whether grass grows there.
        if (r + 1u == columnRuns + spreadRuns)
        {
            if (spreadRuns != 0u)
            {
                carriedBetween(make, foot.x, foot.y, carried, spread);
            }
            float2 river = riverAt(make, foot.x, foot.y);
            h = voxelsUp(make, made.height + river.x);
            if (h < 0 || h >= tall - 1)
            {
                return false;
            }
            int across = max(abs(around[0] - around[1]), abs(around[2] - around[3]));
            if (!growsOn(make, groundAt(make, foot, h, across, made.warmth, made.wetness, made.rock > 0.5, river.y, made.laid)))
            {
                return false;
            }
        }
        // Where the Volume moved the ground, or hollowed it under the foot, nothing is planted: the foot is in its
        // ground, and the voxel over it out of it.
        if (which == RUN_VOLUME)
        {
            int y = h + int(r - columnRuns - spreadRuns);
            float d = densityMade(make, int3(foot.x, y, foot.y), slots[densitySlotOf(make)]);
            if (y == h ? !(d > 0.0) : !(d <= 0.0))
            {
                return false;
            }
        }
    }
    return true;
}

// Places the trees that may reach each job's column: a thread a cell round it.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldTrees(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount || make->treeKinds == 0)
    {
        return;
    }
    float v = make->voxel;
    int2 corner = make->jobs[job].column * 64;
    // Leaves round over a block past the plant's own, and a tree stands up to a brick aside, to keep to their grid.
    float reach = make->treeReach + 1.5;
    int2 first = int2(floor((float2(corner) * v - reach) / TREE_CELL));
    int2 last = int2(floor((float2(corner + 64) * v + reach) / TREE_CELL));
    int2 cells = last - first + 1;
    uint seed = make->seed + 91;
    uint* carried = make->treeCarried + (job * 64 + id.x) * MOST_CARRIED_HERE;
    for (uint i = id.x; i < uint(cells.x * cells.y); i += 64)
    {
        int2 cell = first + int2(int(i % uint(cells.x)), int(i / uint(cells.x)));
        float chance = unit(hashOf(cell.x, 7, cell.y, seed));
        uint kind = 0;
        while (kind < make->treeKinds && chance >= asfloat(make->forest[TREE_KINDS_AT + kind * 4]))
        {
            kind++;
        }
        if (kind == make->treeKinds)
        {
            continue;
        }
        float2 within = float2(unit(hashOf(cell.x, 8, cell.y, seed)), unit(hashOf(cell.x, 9, cell.y, seed)));
        int2 foot = int2(floor((float2(cell) + 0.15 + 0.7 * within) * TREE_CELL / v));
        int h;
        if (!grassAt(make, foot, carried, h) || !treeAllowed(make, kind, foot, h) || !footKept(make, job, int3(foot.x, h, foot.y)))
        {
            continue;
        }
        uint pick = hashOf(cell.x, 10, cell.y, seed);
        uint* kindOf = make->forest + TREE_KINDS_AT + kind * 4;
        uint plantIndex = kindOf[1] + pick % max(kindOf[2], 1u);
        uint model = plantIndex * 4 + ((pick >> 8) & 3u);
        uint* r = make->models + MODELS_AT + model * MODEL_WORDS;
        int b = blockVoxels(make);
        uint t;
        InterlockedAdd(make->counters[MAX_JOBS * COUNTERS + 8 + job], 1u, t);
        if (t >= MAX_TREES)
        {
            continue;
        }
        int* tree = treeOf(make, job, t);
        // Its plant's box on the bricks' grid: the tree stands up to a brick less a voxel aside and lower, its foot in
        // the ground. A ring's bricks are too coarse for that: its trees stand on the finest ring's bricks' grid, where
        // the finest ring has them, as near as its own voxels go.
        int3 trunk = int3(foot.x - b / 2, h + 1, foot.y - b / 2);
        int3 least = trunk + int3(int(r[4]), int(r[5]), int(r[6]));
        int grid = coarseRing(make) ? max(int(round(8.0 * make->fine / v)), 1) : 8;
        least = int3(floor(float3(least) / float(grid))) * grid;
        tree[0] = least.x;
        tree[1] = least.y;
        tree[2] = least.z;
        tree[3] = int(model);
        // Felled, how high its stump stands and one, in this ring's voxels: 0 for a tree standing whole.
        int2 fineFoot = int2(floor((float2(cell) + 0.15 + 0.7 * within) * TREE_CELL / make->fine));
        int cut = felledCut(make, fineFoot);
        tree[4] = cut < 0 ? 0 : int(floor(float(cut) * make->fine / v)) + 1;
        tree[5] = int(r[0]) * 64;
        tree[6] = int(r[1]) * 64;
        tree[7] = int(r[2]) * 64;
    }
}

// What edit `e` is (EDIT_WORDS): a ball, a box, a bank, an area, a cover or a print, in its word's low bits; with what
// fills it over them, 0 for air or a ground or paving and one (VoxelMaterial in src/voxel_volume/edit.rs), and its
// marks: a print fitted to the ground, and one looked at round each voxel's middle too.
static const uint EDIT_BALL = 0u;
static const uint EDIT_BOX = 1u;
static const uint EDIT_RAMP = 2u;
static const uint EDIT_AREA = 3u;
static const uint EDIT_COVER = 4u;
static const uint EDIT_PRINT = 5u;
// Voxels set one at a time (src/voxel_volume/changes.rs), an edit a brick after all the others: its least corner, its
// voxels' bits and codes, 0 for air, else a kind's place among the kinds and one, each kind its fill and colour table.
static const uint EDIT_VOXELS = 6u;
static const uint EDIT_FIT = 1u << 16;
static const uint EDIT_WIDENED = 1u << 17;
// What an edit makes of a voxel: nothing (0), air, a fill with what fills it, or a print's voxel with its colour, a
// place in the print's palette.
static const uint HELD_AIR = 1u;
// Water set one at a time (VoxelKind::water): open, but filled with water, with how deep it lies as a shade, 0 to 7.
static const uint HELD_WATER = 1u << 29;
static const uint HELD_FILL = 1u << 30;
static const uint HELD_COLOUR = 1u << 31;
// The first paving's colours in the palette, a place and one, after the ground's and the generator's: four to a
// paving, three shades and its joints (PAVING_COLORS in src/voxel_volume/edit.rs).
static const uint PAVING_FIRST = 23u;
static const uint FIRST_PAVING_FILL = 7u;
// Water's fill, VoxelMaterial::Water and one: only voxels set one at a time are filled with it.
static const uint WATER_FILL = 12u;

uint editKind(WorldMake* make, uint e)
{
    return make->edits[e * EDIT_WORDS + 4] & 15u;
}

uint editFill(WorldMake* make, uint e)
{
    return (make->edits[e * EDIT_WORDS + 4] >> 8) & 255u;
}

// Whether edit `e` is a print.
bool editPrints(WorldMake* make, uint e)
{
    return editKind(make, e) == EDIT_PRINT;
}

bool heldSolid(uint held)
{
    return held >= HELD_FILL;
}

// `a` divided by `b`, rounded down.
int floorDivided(int a, int b)
{
    return a >= 0 ? a / b : -((b - 1 - a) / b);
}

// The voxel at `p` of a paving, `paving` counting from cobbles: its stones, bricks or boards in rows and courses, each
// a shade of its own by hash, with a voxel of joint between them.
uint pavedVoxel(WorldMake* make, uint paving, int3 p)
{
    // Each stone's size in metres, and how far each row along Z and each course up moves the stones along X.
    float3 metres;
    float rowShift;
    float courseShift;
    switch (paving)
    {
    case 0u: // cobbles
        metres = float3(0.2, 0.2, 0.2);
        rowShift = 0.1;
        courseShift = 0.1;
        break;
    case 1u: // flagstones
        metres = float3(0.6, 0.3, 0.45);
        rowShift = 0.3;
        courseShift = 0.0;
        break;
    case 2u: // bricks
        metres = float3(0.25, 0.125, 0.25);
        rowShift = 0.0;
        courseShift = 0.125;
        break;
    case 3u: // planks, along X
        metres = float3(2.0, 0.25, 0.2);
        rowShift = 0.7;
        courseShift = 0.0;
        break;
    default: // ashlar
        metres = float3(0.5, 0.25, 0.5);
        rowShift = 0.0;
        courseShift = 0.25;
        break;
    }
    float n = 1.0 / make->voxel;
    int3 size = max(int3(round(metres * n)), int3(2, 2, 2));
    int row = floorDivided(p.z, size.z);
    int course = floorDivided(p.y, size.y);
    int shift = int(round(rowShift * n)) * row + int(round(courseShift * n)) * course;
    int3 q = int3(p.x + shift, p.y, p.z + int(round(courseShift * n)) * course);
    int3 cell = int3(floorDivided(q.x, size.x), floorDivided(q.y, size.y), floorDivided(q.z, size.z));
    int3 local = q - cell * size;
    bool joint = local.x == 0 || local.z == 0 || (paving == 2u || paving == 4u ? local.y == 0 : false);
    uint first = PAVING_FIRST + paving * 4u;
    if (joint)
    {
        return first + 3u;
    }
    return first + hashOf(cell.x, cell.y, cell.z, make->seed + 57 + paving) % 3u;
}

// The voxel at `p` of ground or paving an edit filled with `fill` (VoxelMaterial and one), open to the sky over it or not.
uint fillVoxel(WorldMake* make, uint fill, bool open, int3 p)
{
    if (fill >= FIRST_PAVING_FILL)
    {
        return pavedVoxel(make, fill - FIRST_PAVING_FILL, p);
    }
    switch (fill)
    {
    case 1u:
        return 2u;
    case 2u:
        return open ? 1u : 2u;
    case 3u:
        return groundVoxel(make, GROUND_ROCK, 0, p);
    case 4u:
        return groundVoxel(make, GROUND_SAND, 0, p);
    case 5u:
        return groundVoxel(make, GROUND_SNOW, open ? 0 : 3, p);
    default:
        return groundVoxel(make, GROUND_GRAVEL, 0, p);
    }
}

// What edit `e` makes the palette place and one `m` of a voxel it filled, `held` (editHeld), in its tint: its colour
// table's place for it; for voxels set one at a time, the table of the voxel's kind.
uint editTinted(WorldMake* make, uint e, uint m, uint held)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    uint table = (edit[4] & 15u) == EDIT_VOXELS ? make->edits[edit[21] + (((held >> 8) & 255u) - 1u) * 2u + 1u] : edit[21];
    return table == 0u || m == 0u ? m : make->edits[table + m - 1u] + 1u;
}

// The palette place and one of print edit `e`'s colour `colour`, a place in its print's palette, in its tint.
uint editColour(WorldMake* make, uint e, uint colour)
{
    return make->edits[make->edits[e * EDIT_WORDS + 21] + colour] + 1u;
}

// How many voxels over an edit what grows on the ground it holds may reach: the grass, flowers and crops a carve takes
// with the ground under them are in the bricks over it too.
int editGrowth(WorldMake* make)
{
    return int(ceil(1.0 / make->voxel)) + 4;
}

// The rows of voxels edit `e` reaches, from its lowest to its highest, with a border of one and what grows over it; a
// cover's from under the lowest ground of the column `ground` gives to over the highest.
int2 editRows(WorldMake* make, uint e, int2 ground)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    if ((edit[4] & 15u) == EDIT_COVER)
    {
        return int2(ground.x - int(edit[18]) - 1, ground.y + int(edit[19]) + 1 + editGrowth(make));
    }
    return int2(int(floor(asfloat(edit[7]))) - 1, int(ceil(asfloat(edit[10]))) + 1 + editGrowth(make));
}

// Whether edit `e` reaches the box of voxels from `low` to `high` of the world: within the ball round its place that
// holds it all, and for all but a ball, its box.
bool editReaches(WorldMake* make, uint e, int3 low, int3 high)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    float3 at = float3(asfloat(edit[0]), asfloat(edit[1]), asfloat(edit[2]));
    float radius = asfloat(edit[3]);
    float3 nearest = clamp(at, float3(low), float3(high + 1));
    float3 off = nearest - at;
    if (dot(off, off) > radius * radius)
    {
        return false;
    }
    if ((edit[4] & 15u) == EDIT_BALL)
    {
        return true;
    }
    float3 least = float3(asfloat(edit[6]), asfloat(edit[7]), asfloat(edit[8]));
    float3 most = float3(asfloat(edit[9]), asfloat(edit[10]), asfloat(edit[11]));
    return all(float3(high + 1) >= least) && all(float3(low) <= most);
}

// How many parts of a voxel an edit's places are in, and of a turn's numbers (Fixed in src/voxel_volume/edit.rs): an
// edit's shape is worked out in whole numbers, as the CPU works it, so the two find the same to the voxel.
static const int64_t EDIT_UNIT = 16;
static const int64_t EDIT_TURN = 4096;

int64_t editWord(uint* edit, uint at)
{
    return int64_t(int(edit[at]));
}

// The middle of voxel `p`, moved by `by` sixteenths, from where edit `edit` is placed and turned back with it, in
// sixteenths times EDIT_TURN.
int64_t3 editLocal(uint* edit, int3 p, int3 by)
{
    int64_t3 off = int64_t3(p) * EDIT_UNIT + EDIT_UNIT / 2 + int64_t3(by) - int64_t3(editWord(edit, 22), editWord(edit, 23), editWord(edit, 24));
    int64_t3 local;
    local.x = editWord(edit, 12) * off.x + editWord(edit, 13) * off.y + editWord(edit, 14) * off.z;
    local.y = editWord(edit, 15) * off.x + editWord(edit, 16) * off.y + editWord(edit, 17) * off.z;
    local.z = editWord(edit, 18) * off.x + editWord(edit, 19) * off.y + editWord(edit, 20) * off.z;
    return local;
}

// `a` divided by `b` (more than nothing), rounded down. A power of two, as a print's divisor is in a volume of 1, 2,
// 4, 8, 16, 32 or 64 voxels a metre, divides as a shift, which rounds down too: the GPU has no 64-bit division, and
// what it runs in its place made a column of many prints take milliseconds to make.
int64_t floorDivided64(int64_t a, int64_t b)
{
    if (b < (int64_t(1) << 32) && (b & (b - 1)) == 0)
    {
        return a >> firstbitlow(uint(b));
    }
    int64_t q = a / b;
    return (a % b != 0 && a < 0) ? q - 1 : q;
}

// Whether the middle of voxel column (`x`, `z`) is inside edit `edit`'s outline, crossing its edges from it along X an
// odd number of times, as the CPU finds it (Fixed::inside in src/voxel_volume/edit.rs).
bool insideOutline(WorldMake* make, uint* edit, int x, int z)
{
    uint points = edit[29];
    uint count = edit[30];
    if (count < 3u)
    {
        return false;
    }
    int64_t px = int64_t(x) * EDIT_UNIT + EDIT_UNIT / 2;
    int64_t pz = int64_t(z) * EDIT_UNIT + EDIT_UNIT / 2;
    bool inside = false;
    uint j = count - 1u;
    for (uint i = 0; i < count; i++)
    {
        int64_t ax = int64_t(int(make->edits[points + i * 2u]));
        int64_t az = int64_t(int(make->edits[points + i * 2u + 1u]));
        int64_t bx = int64_t(int(make->edits[points + j * 2u]));
        int64_t bz = int64_t(int(make->edits[points + j * 2u + 1u]));
        if ((az > pz) != (bz > pz))
        {
            int64_t left = (px - ax) * (bz - az);
            int64_t right = (bx - ax) * (pz - az);
            if ((bz > az && left < right) || (bz < az && left > right))
            {
                inside = !inside;
            }
        }
        j = i;
    }
    return inside;
}

// The voxel of print `r` (its record among the prints) at `c`, in its own voxels: its colour, a place in its palette,
// and one, or 0.
uint printVoxel(WorldMake* make, uint* r, int3 c)
{
    if (any(c < 0) || any(c >= int3(int(r[6]), int(r[7]), int(r[8]))))
    {
        return 0;
    }
    int3 b = c >> 3;
    uint brick = make->prints[r[3] + uint(b.x + int(r[0]) * (b.y + int(r[1]) * b.z))];
    if (brick == EMPTY)
    {
        return 0;
    }
    uint* bits = make->prints + r[4] + brick * PRINT_BRICK_WORDS;
    int3 l = c & 7;
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    uint word = bits[index >> 5];
    if (((word >> (index & 31u)) & 1u) == 0u)
    {
        return 0;
    }
    uint before = countbits(word & ((1u << (index & 31u)) - 1u));
    for (uint k = 0; k < (index >> 5); k++)
    {
        before += countbits(bits[k]);
    }
    uint at = r[5] * 4u + bits[16] + before;
    return ((make->prints[at >> 2] >> ((at & 3u) * 8u)) & 255u) + 1u;
}

// Whether print `r` has a solid voxel at `c`, in its own voxels: printVoxel's answer without its colour.
bool printSolid(WorldMake* make, uint* r, int3 c)
{
    if (any(c < 0) || any(c >= int3(int(r[6]), int(r[7]), int(r[8]))))
    {
        return false;
    }
    int3 b = c >> 3;
    uint brick = make->prints[r[3] + uint(b.x + int(r[0]) * (b.y + int(r[1]) * b.z))];
    if (brick == EMPTY)
    {
        return false;
    }
    int3 l = c & 7;
    uint index = uint(l.x + 8 * (l.y + 8 * l.z));
    return ((make->prints[r[4] + brick * PRINT_BRICK_WORDS + (index >> 5)] >> (index & 31u)) & 1u) != 0u;
}

// Whether print `r` stands over column (`x`, `z`) of its own voxels: its footprint's bit for it.
bool printStands(WorldMake* make, uint* r, int x, int z)
{
    int3 size = int3(int(r[6]), int(r[7]), int(r[8]));
    if (x < 0 || z < 0 || x >= size.x || z >= size.z)
    {
        return false;
    }
    uint column = uint(x + size.x * z);
    return ((make->prints[r[12] + (column >> 5)] >> (column & 31u)) & 1u) != 0u;
}

// The voxel of print edit `edit`'s own that a place `local` from it is in, turned back with it as editLocal gives it.
int3 printCellAt(uint* edit, int64_t3 local)
{
    int64_t print = editWord(edit, 26);
    int64_t volume = editWord(edit, 27);
    int64_t whole = EDIT_UNIT * EDIT_TURN * volume;
    int64_t3 origin = int64_t3(editWord(edit, 29), editWord(edit, 30), editWord(edit, 31)) * EDIT_TURN * volume;
    return int3(int(floorDivided64(local.x * print + origin.x, whole)), int(floorDivided64(local.y * print + origin.y, whole)),
        int(floorDivided64(local.z * print + origin.z, whole)));
}

// The voxel of print edit `e`'s own that the middle of voxel `p` of the world, moved by `by` sixteenths, is in; and its
// record among the prints (Fixed::print_cell in src/voxel_volume/edit.rs).
int3 printCell(WorldMake* make, uint e, int3 p, int3 by, out uint* r)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    r = make->prints + PRINTS_AT + edit[25] * PRINT_WORDS;
    return printCellAt(edit, editLocal(edit, p, by));
}

// What edit `e` makes of voxel `p` of the world, its column's ground's top at `ground`: 0 for nothing, HELD_AIR, a
// fill (HELD_FILL and what fills it) or a print's voxel (HELD_COLOUR and its colour), as VoxelEdit::held works it out on
// the CPU, in the same whole numbers. A ball holds the voxels whose middles are within it; a box, a bank and an area
// theirs, and clear the air over their tops; a cover the ground's top within its outline, as deep as it says. A print
// holds its solid voxels: turned off the quarter turns, or of voxels smaller than the world's, it is looked at a quarter
// of a voxel each way from the middle too, toward the eight corners, so a wall a voxel thick leaves no gap between
// voxels that only meet at their edges and a thin pole is not missed. Fitted, it clears the ground inside it down to its
// foot, and fills under its foot down to the ground with its footing. With `asked`, `covers` says whether a print stands
// over the voxel (editCovers), from the same turn.
uint editHeldCovering(WorldMake* make, uint e, int3 p, int ground, bool asked, out bool covers)
{
    covers = false;
    uint* edit = make->edits + e * EDIT_WORDS;
    uint kind = edit[4] & 15u;
    uint fill = (edit[4] >> 8) & 255u;
    uint filled = fill == 0u ? HELD_AIR : (HELD_FILL | fill);
    if (kind == EDIT_VOXELS)
    {
        int3 l = p - int3(int(edit[22]), int(edit[23]), int(edit[24]));
        if (any(l < 0) || any(l >= 8))
        {
            return 0u;
        }
        uint index = uint(l.x + 8 * (l.y + 8 * l.z));
        uint* voxels = make->edits + edit[29];
        if (((voxels[index >> 5] >> (index & 31u)) & 1u) == 0u)
        {
            return 0u;
        }
        uint code = (voxels[16 + (index >> 2)] >> ((index & 3u) * 8u)) & 255u;
        if (code == 0u)
        {
            return HELD_AIR;
        }
        uint kindFill = make->edits[edit[21] + (code - 1u) * 2u];
        if ((kindFill & 255u) == WATER_FILL)
        {
            return HELD_WATER | (kindFill >> 8);
        }
        return HELD_FILL | kindFill | (code << 8);
    }
    if (kind == EDIT_BALL)
    {
        int64_t3 off = int64_t3(p) * EDIT_UNIT + EDIT_UNIT / 2 - int64_t3(editWord(edit, 22), editWord(edit, 23), editWord(edit, 24));
        int64_t radius = editWord(edit, 25);
        return off.x * off.x + off.y * off.y + off.z * off.z <= radius * radius ? filled : 0u;
    }
    if (kind == EDIT_BOX || kind == EDIT_RAMP)
    {
        int64_t3 local = editLocal(edit, p, int3(0, 0, 0));
        int64_t hx = editWord(edit, 25) * EDIT_TURN;
        int64_t hy = editWord(edit, 26) * EDIT_TURN;
        int64_t hz = editWord(edit, 27) * EDIT_TURN;
        if (abs(local.x) >= hx || abs(local.z) >= hz || local.y < 0)
        {
            return 0u;
        }
        int64_t clear = editWord(edit, 28) * EDIT_TURN;
        bool under = kind == EDIT_RAMP ? local.y * (2 * hz) < hy * (local.z + hz) : local.y < hy;
        bool cleared = kind == EDIT_RAMP ? (local.y - clear) * (2 * hz) < hy * (local.z + hz) : local.y - clear < hy;
        return under ? filled : (cleared ? HELD_AIR : 0u);
    }
    if (kind == EDIT_AREA || kind == EDIT_COVER)
    {
        if (!insideOutline(make, edit, p.x, p.z))
        {
            return 0u;
        }
        if (kind == EDIT_AREA)
        {
            int64_t y = int64_t(p.y) * EDIT_UNIT + EDIT_UNIT / 2;
            int64_t low = editWord(edit, 25);
            int64_t high = editWord(edit, 26);
            int64_t clear = editWord(edit, 28);
            return y >= low && y < high ? filled : (y >= high && y < high + clear ? HELD_AIR : 0u);
        }
        int depth = int(edit[18]);
        int over = int(edit[19]);
        return p.y <= ground && p.y > ground - depth ? filled : (p.y > ground && p.y <= ground + over ? HELD_AIR : 0u);
    }
    uint* r = make->prints + PRINTS_AT + edit[25] * PRINT_WORDS;
    int64_t3 middle = editLocal(edit, p, int3(0, 0, 0));
    int3 c = printCellAt(edit, middle);
    int tall = int(r[7]);
    bool stands = c.y < tall && c.y >= -tall && printStands(make, r, c.x, c.z);
    covers = asked && stands;
    uint held = printVoxel(make, r, c);
    if (held != 0u)
    {
        return HELD_COLOUR | (held - 1u);
    }
    // The corners are a quarter of a voxel from the middle, under half a voxel turned any way: as many of the print's
    // voxels as it has to the world's, halved, and one more for rounding. A middle further outside the print than that
    // has no corner in it, and is passed over without them.
    int3 size = int3(int(r[6]), int(r[7]), int(r[8]));
    int margin = 1 + int(edit[26] / (2u * max(edit[27], 1u)));
    bool near = all(c >= -margin) && all(c < size + margin);
    if ((edit[4] & EDIT_WIDENED) != 0u && near)
    {
        // The turn is the same at every corner: each is the middle's place and its own offset turned, as editLocal
        // works it out whole, without turning the voxel's place again.
        for (uint k = 0; k < 8 && held == 0u; k++)
        {
            int64_t3 by = int64_t3(int3(int(k & 1u), int((k >> 1) & 1u), int((k >> 2) & 1u)) * 8 - 4);
            int64_t3 turned;
            turned.x = editWord(edit, 12) * by.x + editWord(edit, 13) * by.y + editWord(edit, 14) * by.z;
            turned.y = editWord(edit, 15) * by.x + editWord(edit, 16) * by.y + editWord(edit, 17) * by.z;
            turned.z = editWord(edit, 18) * by.x + editWord(edit, 19) * by.y + editWord(edit, 20) * by.z;
            held = printVoxel(make, r, printCellAt(edit, middle + turned));
        }
        if (held != 0u)
        {
            return HELD_COLOUR | (held - 1u);
        }
    }
    if ((edit[4] & EDIT_FIT) == 0u || !stands)
    {
        return 0u;
    }
    if (c.y >= 0)
    {
        return HELD_AIR;
    }
    return fill != 0u && p.y >= ground - 1 ? (HELD_FILL | fill) : 0u;
}

// editHeld for any edit but a print, which holds nothing here: the bricks pass turns its prints once a brick
// (printPrepare), and leaves this the rest.
uint editHeldOther(WorldMake* make, uint e, int3 p, int ground)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    uint kind = edit[4] & 15u;
    uint fill = (edit[4] >> 8) & 255u;
    uint filled = fill == 0u ? HELD_AIR : (HELD_FILL | fill);
    if (kind == EDIT_VOXELS)
    {
        int3 l = p - int3(int(edit[22]), int(edit[23]), int(edit[24]));
        if (any(l < 0) || any(l >= 8))
        {
            return 0u;
        }
        uint index = uint(l.x + 8 * (l.y + 8 * l.z));
        uint* voxels = make->edits + edit[29];
        if (((voxels[index >> 5] >> (index & 31u)) & 1u) == 0u)
        {
            return 0u;
        }
        uint code = (voxels[16 + (index >> 2)] >> ((index & 3u) * 8u)) & 255u;
        if (code == 0u)
        {
            return HELD_AIR;
        }
        uint kindFill = make->edits[edit[21] + (code - 1u) * 2u];
        if ((kindFill & 255u) == WATER_FILL)
        {
            return HELD_WATER | (kindFill >> 8);
        }
        return HELD_FILL | kindFill | (code << 8);
    }
    if (kind == EDIT_BALL)
    {
        int64_t3 off = int64_t3(p) * EDIT_UNIT + EDIT_UNIT / 2 - int64_t3(editWord(edit, 22), editWord(edit, 23), editWord(edit, 24));
        int64_t radius = editWord(edit, 25);
        return off.x * off.x + off.y * off.y + off.z * off.z <= radius * radius ? filled : 0u;
    }
    if (kind == EDIT_BOX || kind == EDIT_RAMP)
    {
        int64_t3 local = editLocal(edit, p, int3(0, 0, 0));
        int64_t hx = editWord(edit, 25) * EDIT_TURN;
        int64_t hy = editWord(edit, 26) * EDIT_TURN;
        int64_t hz = editWord(edit, 27) * EDIT_TURN;
        if (abs(local.x) >= hx || abs(local.z) >= hz || local.y < 0)
        {
            return 0u;
        }
        int64_t clear = editWord(edit, 28) * EDIT_TURN;
        bool under = kind == EDIT_RAMP ? local.y * (2 * hz) < hy * (local.z + hz) : local.y < hy;
        bool cleared = kind == EDIT_RAMP ? (local.y - clear) * (2 * hz) < hy * (local.z + hz) : local.y - clear < hy;
        return under ? filled : (cleared ? HELD_AIR : 0u);
    }
    if (kind == EDIT_AREA || kind == EDIT_COVER)
    {
        if (!insideOutline(make, edit, p.x, p.z))
        {
            return 0u;
        }
        if (kind == EDIT_AREA)
        {
            int64_t y = int64_t(p.y) * EDIT_UNIT + EDIT_UNIT / 2;
            int64_t low = editWord(edit, 25);
            int64_t high = editWord(edit, 26);
            int64_t clear = editWord(edit, 28);
            return y >= low && y < high ? filled : (y >= high && y < high + clear ? HELD_AIR : 0u);
        }
        int depth = int(edit[18]);
        int over = int(edit[19]);
        return p.y <= ground && p.y > ground - depth ? filled : (p.y > ground && p.y <= ground + over ? HELD_AIR : 0u);
    }
    return 0u;
}

uint editHeld(WorldMake* make, uint e, int3 p, int ground)
{
    bool covers;
    return editHeldCovering(make, e, p, ground, false, covers);
}

// Whether print edit `e` stands over voxel `p` of the world: in a column of its own voxels that has any solid, under its
// top and no further below its foot than it is tall, as the ground under a print on a slope falls away. Grass and
// flowers grow under none, and a tree whose foot one stands over grows not.
bool editCovers(WorldMake* make, uint e, int3 p)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    if ((edit[4] & 15u) != EDIT_PRINT)
    {
        return false;
    }
    uint* r;
    int3 c = printCell(make, e, p, int3(0, 0, 0), r);
    int tall = int(r[7]);
    return c.y < tall && c.y >= -tall && printStands(make, r, c.x, c.z);
}

// How many of a print's bricks printNear looks through at most; past that it takes the print as near, and as maybe
// solid.
static const int MOST_NEAR_BRICKS = 64;

// Whether print edit `e` may hold or stand over any voxel from `low` to `high` of the world. The voxels' middles and
// the corners a quarter of a voxel round them, turned back with the print, are within a box of its own voxels: worked
// out at the box's corners in the same whole numbers editHeld uses, so it holds every voxel editHeld looks at. The
// print holds nothing where its bricks in that box are all empty, and stands over nothing where none of its bricks
// stand over the box's columns or the box is past its top and further below its foot than it is tall. NEAR_HOLDS
// where it may, and NEAR_SOLID too where it may hold a solid voxel there, not only stand over the voxels.
static const uint NEAR_HOLDS = 1u;
static const uint NEAR_SOLID = 2u;

uint printNear(WorldMake* make, uint e, int3 low, int3 high)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    uint* r = make->prints + PRINTS_AT + edit[25] * PRINT_WORDS;
    int64_t3 at = int64_t3(editWord(edit, 22), editWord(edit, 23), editWord(edit, 24));
    int64_t3 from = int64_t3(low) * EDIT_UNIT + EDIT_UNIT / 2 - 4 - at;
    int64_t3 to = int64_t3(high) * EDIT_UNIT + EDIT_UNIT / 2 + 4 - at;
    int64_t3 least = int64_t3(0, 0, 0);
    int64_t3 most = int64_t3(0, 0, 0);
    for (uint i = 0; i < 3; i++)
    {
        for (uint j = 0; j < 3; j++)
        {
            int64_t t = editWord(edit, 12 + i * 3 + j);
            int64_t a = t * from[j];
            int64_t b = t * to[j];
            least[i] += min(a, b);
            most[i] += max(a, b);
        }
    }
    int3 cl = printCellAt(edit, least);
    int3 cm = printCellAt(edit, most);
    int3 size = int3(int(r[6]), int(r[7]), int(r[8]));
    if (cm.x < 0 || cm.z < 0 || cl.x >= size.x || cl.z >= size.z)
    {
        return 0u;
    }
    bool standing = cm.y >= -size.y && cl.y < size.y;
    bool solid = cm.y >= 0 && cl.y < size.y;
    if (!standing && !solid)
    {
        return 0u;
    }
    int3 bl = max(cl, int3(0, 0, 0)) >> 3;
    int3 bh = min(cm, size - 1) >> 3;
    // The rows of bricks a solid voxel may be in, and those looked through: every row where it may stand over them.
    int2 solidRows = solid ? int2(bl.y, bh.y) : int2(1, 0);
    if (standing)
    {
        bl.y = 0;
        bh.y = int(r[1]) - 1;
    }
    int3 n = bh - bl + 1;
    if (n.x * n.y * n.z > MOST_NEAR_BRICKS)
    {
        return NEAR_HOLDS | NEAR_SOLID;
    }
    uint near = 0u;
    for (int z = bl.z; z <= bh.z; z++)
    {
        for (int y = bl.y; y <= bh.y; y++)
        {
            for (int x = bl.x; x <= bh.x; x++)
            {
                if (make->prints[r[3] + uint(x + int(r[0]) * (y + int(r[1]) * z))] != EMPTY)
                {
                    near |= NEAR_HOLDS | (y >= solidRows.x && y <= solidRows.y ? NEAR_SOLID : 0u);
                }
            }
        }
    }
    return near;
}

uint columnEdits(WorldMake* make, uint job)
{
    return min(make->counters[EDIT_COUNTS + job], MOST_COLUMN_EDITS);
}

// Whether a tree whose foot is on the ground's top voxel `top` grows, for the edits that reach job `job`'s column and
// the trees round it: not where a print stands over it, nor where the last edit to hold its top carved it out, nor where
// the last to hold the voxel over it filled that, as a street laid over the ground does.
bool footKept(WorldMake* make, uint job, int3 top)
{
    int groundBy = -1;
    int buriedBy = -1;
    bool ground = true;
    bool buried = false;
    for (uint k = 0; k < columnEdits(make, job); k++)
    {
        uint e = make->jobEdits[job * MOST_COLUMN_EDITS + k];
        if (editPrints(make, e))
        {
            if (editCovers(make, e, top + int3(0, 1, 0)))
            {
                return false;
            }
            continue;
        }
        uint held = editHeld(make, e, top, top.y);
        if (held != 0u && int(e) > groundBy)
        {
            groundBy = int(e);
            ground = heldSolid(held);
        }
        held = editHeld(make, e, top + int3(0, 1, 0), top.y);
        if (held != 0u && int(e) > buriedBy)
        {
            buriedBy = int(e);
            buried = heldSolid(held);
        }
    }
    return ground && !buried;
}

// Lists the edits that reach each job's column, and the feet of the trees that may reach it: a thread a share of them.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldEdits(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount)
    {
        return;
    }
    int2 corner = make->jobs[job].column * 64;
    int margin = make->treeKinds == 0 ? 1 : int(ceil((make->treeReach + 1.5 + TREE_CELL) / make->voxel)) + 2;
    int3 low = int3(corner.x - margin, -1, corner.y - margin);
    int3 high = int3(corner.x + 63 + margin, int(make->tall) * 64, corner.y + 63 + margin);
    for (uint e = id.x; e < make->editCount; e += 64)
    {
        if (editReaches(make, e, low, high))
        {
            uint at;
            InterlockedAdd(make->counters[EDIT_COUNTS + job], 1u, at);
            if (at < MOST_COLUMN_EDITS)
            {
                make->jobEdits[job * MOST_COLUMN_EDITS + at] = e;
            }
        }
    }
}

// A candidate brick's marks: where the ground, its grass or its flowers may be in it, which is kept whatever the
// coarse pass finds of a Volume; and where a tree's box reaches it.
static const uint GROWN = 1u << 31;
static const uint TREED = 1u << 30;
// Where an edit reaches it.
static const uint EDITED = 1u << 29;
static const uint MARKS = GROWN | TREED | EDITED;
// What the look pass found of a Volume through the brick and its border (voxelWorldLook): not all of it solid, and not
// all of it open.
static const uint SOME_OPEN = 1u << 28;
static const uint SOME_SOLID = 1u << 27;
static const uint FLAGS = MARKS | SOME_OPEN | SOME_SOLID;

uint packCandidate(uint job, uint bx, uint bz, uint row)
{
    return job | (bx << 5) | (bz << 8) | (row << 11);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldCandidates(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.y;
    if (job >= make->madeCount || id.x >= 64)
    {
        return;
    }
    int bx = int(id.x % 8);
    int bz = int(id.x / 8);
    int lowest = 0x7FFFFFFF;
    int highest = -0x7FFFFFFF;
    // With a Volume, from under its lowest surface to over the tallest grass on it: the bricks there are kept
    // whatever the coarse pass finds of the Volume, as the grass and flowers are not its.
    int lowSurface = 0x7FFFFFFF;
    int highGrowth = -0x7FFFFFFF;
    bool volume = hasVolume(make);
    for (int z = 0; z < 8; z++)
    {
        for (int x = 0; x < 8; x++)
        {
            int cx = bx * 8 + x;
            int cz = bz * 8 + z;
            int blade = int(columnOf(make, job, cx, cz) & 255u);
            lowest = min(lowest, lowOf(make, job, cx, cz));
            highest = max(highest, heightOf(make, job, cx, cz) + blade);
            // Water of voxels reaches up to its top, and its bricks are kept whatever the coarse pass finds.
            if (make->waterVoxels != 0)
            {
                int2 world = make->jobs[job].column * 64 + int2(cx, cz);
                int top = waterTopAt(make, world.x, world.y);
                highest = max(highest, top);
                highGrowth = max(highGrowth, top);
            }
            if (volume)
            {
                int surface = surfaceOf(make, job, cx, cz);
                lowSurface = min(lowSurface, surface);
                highGrowth = max(highGrowth, surface + blade);
            }
        }
    }
    // The ground's own rows, which a cover follows.
    int2 groundRows = int2(lowest, highest);
    // Flowers stand over the grass: their stems and heads, at most.
    if (make->flowers > 0.0)
    {
        highest += int(0.7 / make->voxel) + 4;
        highGrowth += int(0.7 / make->voxel) + 4;
    }
    int rows = int(make->tall) * 8;
    // Without a Volume, the ground, its grass and its flowers are in these rows alone.
    if (!volume)
    {
        lowSurface = lowest + 1;
        highGrowth = highest;
    }
    // The trees whose boxes reach this column of bricks.
    int2 corner = make->jobs[job].column * 64;
    int3 low = int3(corner.x + bx * 8, 0, corner.y + bz * 8);
    int3 high = int3(low.x + 7, rows * 8 - 1, low.z + 7);
    int treeLow = 0x7FFFFFFF;
    int treeHigh = -0x7FFFFFFF;
    for (uint t = 0; t < treeCount(make, job); t++)
    {
        int* tree = treeOf(make, job, t);
        if (treeReaches(make, tree, low, high))
        {
            treeLow = min(treeLow, tree[1]);
            treeHigh = max(treeHigh, tree[1] + tree[6] - 1);
        }
    }
    lowest = min(lowest, treeLow);
    highest = max(highest, treeHigh);
    // The edits whose balls reach this column of bricks, with a border of one: a ball filled stands up from the
    // ground, and a ball carved out opens walls under it.
    int editLow = 0x7FFFFFFF;
    int editHigh = -0x7FFFFFFF;
    for (uint k = 0; k < columnEdits(make, job); k++)
    {
        uint e = make->jobEdits[job * MOST_COLUMN_EDITS + k];
        if (editReaches(make, e, low - 1, high + 1))
        {
            int2 rows = editRows(make, e, groundRows);
            editLow = min(editLow, rows.x);
            editHigh = max(editHigh, rows.y);
        }
    }
    lowest = min(lowest, editLow);
    highest = max(highest, editHigh);
    // A Volume reaches over and under its ground as far as it says, and as far as each column's spans say.
    if (volume)
    {
        highest += int(min(make->reach, float(rows * 8))) + 1;
        lowest -= int(min(make->depth, float(rows * 8))) + 1;
        for (int z = 0; z < 8; z++)
        {
            for (int x = 0; x < 8; x++)
            {
                uint* carried = carriedOf(make, job, bx * 8 + x, bz * 8 + z);
                for (uint span = 0; span < make->spanCount; span++)
                {
                    uint places = make->spans[span >> 2][span & 3u];
                    float foot = asfloat(carried[places & 255u]);
                    float top = asfloat(carried[(places >> 8) & 255u]);
                    if (top > foot)
                    {
                        float from = clamp((foot - make->floor) / make->voxel, -1.0, float(rows * 8));
                        float to = clamp((top - make->floor) / make->voxel, -1.0, float(rows * 8));
                        lowest = min(lowest, int(floor(from)) - 1);
                        highest = max(highest, int(ceil(to)) + 1);
                    }
                }
            }
        }
    }
    // A column keeps the band of sectors under its highest (voxelWorldSectors): what is further down is never kept, so
    // never made. A Volume reaching down without end in a volume hundreds of metres tall asks about no more than that.
    lowest = max(lowest, highest - int(make->layers) * 64);
    // A ring is seen from afar, where nothing under its ground is: its Volume is made two bricks under its surface at
    // most, its caves' mouths and the feet of what stands on it, not the caves deep in its rock.
    if (volume && coarseRing(make))
    {
        lowest = max(lowest, lowSurface - 16);
    }
    for (int row = max(lowest >> 3, 0); row <= min(highest >> 3, rows - 1); row++)
    {
        uint at;
        InterlockedAdd(make->counters[MAX_JOBS * COUNTERS], 1u, at);
        bool grown = row * 8 + 8 >= lowSurface - 1 && row * 8 - 1 <= highGrowth;
        bool treed = row * 8 + 7 >= treeLow && row * 8 <= treeHigh;
        bool edited = row * 8 + 8 >= editLow && row * 8 - 1 <= editHigh;
        if (at < make->candidateRoom)
        {
            make->candidates[at] = packCandidate(job, uint(bx), uint(bz), uint(row)) | (grown ? GROWN : 0u) | (treed ? TREED : 0u)
                | (edited ? EDITED : 0u);
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void voxelWorldArguments(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint count = min(make->counters[MAX_JOBS * COUNTERS], make->candidateRoom);
    make->counters[MAX_JOBS * COUNTERS + 1] = (count * 8 + 63) / 64;
    make->counters[MAX_JOBS * COUNTERS + 2] = 1;
    make->counters[MAX_JOBS * COUNTERS + 3] = 1;
}

// How far into or out of the ground, in voxels, the corners of a brick and its border must all be for the brick to be
// taken as solid or open through and through. A voxel of the ten a side is at most seven voxels from a corner. The
// Volume's numbers read about as how far a place is from the ground's surface, but near caves they change up to three
// times as fast, and now and then faster: three times seven, and a little over.
static const float COARSE_EVEN = 24.0;

// How far into a Volume's ground corner `c` of a candidate brick's border of one is: under the volume's bottom voxels
// solid, and over its top open, as the bricks pass takes them.
float cornerDensity(WorldMake* make, uint packed, uint c)
{
    uint job = packed & 31u;
    int3 brick = int3(int((packed >> 5) & 7u), int((packed & ~FLAGS) >> 11), int((packed >> 8) & 7u)) * 8;
    int tall = int(make->tall) * 64;
    int3 q = brick + int3(int(c & 1u), int((c >> 1) & 1u), int(c >> 2)) * 9 - 1;
    return q.y <= 0 ? 1.0e9 : (q.y < tall ? densityAt(make, job, q.x, q.y, q.z) : -1.0e9);
}

// Whether any tree's plant has a brick at a candidate brick.
bool treesIn(WorldMake* make, uint packed)
{
    if ((packed & TREED) == 0)
    {
        return false;
    }
    uint job = packed & 31u;
    int2 corner = make->jobs[job].column * 64;
    int3 low = int3(corner.x, 0, corner.y) + int3(int((packed >> 5) & 7u), int((packed & ~FLAGS) >> 11), int((packed >> 8) & 7u)) * 8;
    int3 high = low + 7;
    for (uint t = 0; t < treeCount(make, job); t++)
    {
        int* tree = treeOf(make, job, t);
        bool under = tree[4] == 0 || tree[4] - 1 > low.y;
        if (under && treeReaches(make, tree, low, high) && (coarseRing(make) || treeBrick(make, tree, low) >= 0))
        {
            return true;
        }
    }
    return false;
}

// Which of the eight candidates of a group of the coarse pass are not solid at every corner (1) and not open at every
// corner (2).
groupshared uint sharedCorners[8];

// Passes over the candidate bricks a Volume leaves solid or open through and through, and those listed for a tree's
// box where its plant has no brick, before a group of 512 works out each one's voxels: the rest go on, in the second
// half of the candidates, to the bricks pass. Without a Volume, the ground's own bricks all go on. Eight threads a
// candidate, one at each corner of the brick and its border, so a brick's eight looks into the Volume are made side
// by side and not one after another.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldCoarse(uint3 id: SV_DispatchThreadID, uint index: SV_GroupIndex)
{
    WorldMake* make = push.make;
    uint count = min(make->counters[MAX_JOBS * COUNTERS], make->candidateRoom);
    uint candidate = id.x / 8;
    uint corner = id.x % 8;
    uint local = index / 8;
    if (index < 8)
    {
        sharedCorners[index] = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    uint packed = candidate < count ? make->candidates[candidate] : 0u;
    bool marked = (packed & (GROWN | EDITED)) != 0;
    bool look = candidate < count && hasVolume(make) && !marked;
    if (look)
    {
        // A brick whose corners are all this far into or out of the ground, in voxels, is taken as solid or open
        // through and through (COARSE_EVEN).
        float even = COARSE_EVEN * make->voxel;
        float d = cornerDensity(make, packed, corner);
        InterlockedOr(sharedCorners[local], (d > even ? 0u : 1u) | (d < -even ? 0u : 2u));
    }
    GroupMemoryBarrierWithGroupSync();
    if (candidate >= count || corner != 0)
    {
        return;
    }
    if (!marked && !(look && sharedCorners[local] == 3u) && !treesIn(make, packed))
    {
        return;
    }
    uint at;
    InterlockedAdd(make->counters[MAX_JOBS * COUNTERS + 4], 1u, at);
    make->candidates[make->candidateRoom + at] = packed;
}

// The look pass's groups, one a brick the coarse pass leaves, and the count of those it keeps begun again.
[shader("compute")]
[numthreads(1, 1, 1)]
void voxelWorldBrickArguments(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint count = make->counters[MAX_JOBS * COUNTERS + 4];
    make->counters[MAX_JOBS * COUNTERS + 5] = ROW;
    make->counters[MAX_JOBS * COUNTERS + 6] = (count + ROW - 1) / ROW;
    make->counters[MAX_JOBS * COUNTERS + 7] = 1;
    make->counters[MAX_JOBS * COUNTERS] = 0;
}

// How far into or out of the ground a brick's look must find every voxel it looks at to take the whole brick as
// solid or open, in metres.
static const float VOLUME_EVEN = 0.3;

groupshared uint sharedLook;

// A look at 64 voxels spread through each brick the coarse pass leaves and its border, three voxels apart, a group of
// 64 a brick: where every one is further into a Volume's ground than VOLUME_EVEN metres, the whole is taken as solid,
// and where every one is further out of it, as open, without working out the thousand. The Volume's numbers read about
// as how far a place is from the ground's surface, and a cave or an overhang is wider than the gap between the looks.
// A brick taken as solid or open with nothing grown, treed or edited in it keeps no voxel and goes no further; the
// rest go on to the bricks pass, in the first half of the candidates, with what the look found.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldLook(uint3 group: SV_GroupID, uint index: SV_GroupIndex)
{
    WorldMake* make = push.make;
    uint candidate = group.y * ROW + group.x;
    if (candidate >= make->counters[MAX_JOBS * COUNTERS + 4])
    {
        return;
    }
    uint packed = make->candidates[make->candidateRoom + candidate];
    bool volume = hasVolume(make);
    if (index == 0)
    {
        sharedLook = volume ? 0u : 3u;
    }
    GroupMemoryBarrierWithGroupSync();
    if (volume)
    {
        uint job = packed & 31u;
        int3 brick = int3(int((packed >> 5) & 7u), int((packed & ~FLAGS) >> 11), int((packed >> 8) & 7u)) * 8;
        int tall = int(make->tall) * 64;
        int3 q = brick + int3(index % 4, (index / 4) % 4, index / 16) * 3 - 1;
        float d = q.y <= 0 ? 1.0e9 : (q.y < tall ? densityAt(make, job, q.x, q.y, q.z) : -1.0e9);
        if (d <= VOLUME_EVEN)
        {
            InterlockedOr(sharedLook, 1u);
        }
        if (d >= -VOLUME_EVEN)
        {
            InterlockedOr(sharedLook, 2u);
        }
        GroupMemoryBarrierWithGroupSync();
    }
    uint look = sharedLook;
    if (index != 0 || (look != 3u && (packed & MARKS) == 0u))
    {
        return;
    }
    uint at;
    InterlockedAdd(make->counters[MAX_JOBS * COUNTERS], 1u, at);
    make->candidates[at] = packed | ((look & 1u) != 0u ? SOME_OPEN : 0u) | ((look & 2u) != 0u ? SOME_SOLID : 0u);
}

// The bricks pass's groups, one a brick the look pass keeps.
[shader("compute")]
[numthreads(1, 1, 1)]
void voxelWorldKeptArguments(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint count = make->counters[MAX_JOBS * COUNTERS];
    make->counters[MAX_JOBS * COUNTERS + 1] = ROW;
    make->counters[MAX_JOBS * COUNTERS + 2] = (count + ROW - 1) / ROW;
    make->counters[MAX_JOBS * COUNTERS + 3] = 1;
}

groupshared uint sharedMask[16];
groupshared uint sharedGroups[2];
// How many voxels each group has, and how many of the brick's voxels are trees': a brick mostly trees' is leaves, whose
// groups are loosely filled as its voxels are (VOXEL_LEAFY in voxels.slang).
groupshared uint sharedGroupCounts[64];
groupshared uint sharedTreeVoxels;
// Which of SWAY_STILL, SWAY_GRASS and SWAY_LEAVES its voxels are, a bit each.
groupshared uint sharedSway;
// How many of its voxels' colours are in each bank of the palette, and the bank it keeps (voxelColour in voxels.slang).
groupshared uint sharedBanks[COLOUR_BANKS];
groupshared uint sharedBank;
// The kinds of its voxels' colours, or'd together: whether any glows or is see-through; and whether any is water.
groupshared uint sharedKinds;
groupshared uint sharedWet;
// The edits that reach the brick and its border, in the order they were made.
groupshared uint sharedEdits[MOST_BRICK_EDITS];
groupshared uint sharedEditCount;
// Which of those may hold or stand over a voxel of the brick and its border (printNear), a bit each: the others are
// passed over voxel by voxel.
groupshared uint sharedNear[MOST_BRICK_EDITS / 32];
// And which of them may hold a solid voxel there: a print that only stands over the brick is not looked into.
groupshared uint sharedNearSolid[MOST_BRICK_EDITS / 32];
// For each voxel of the brick, the last edit that holds it (and one, or 0) and what it holds, as settleVoxel found
// them; which voxels a print stands over; and which of its 64 columns have an edit holding their ground's top.
groupshared uint sharedLastEdit[512];
groupshared uint sharedLastHeld[512];
groupshared uint sharedCovered[16];
groupshared uint sharedTopHeld[2];
// Whether a print near the brick could not be turned for it (printPrepare).
groupshared uint sharedUnturned;
// Each print among the brick's edits turned once for the brick (printPrepare): its voxel for the brick's first voxel,
// kept as a whole part and what is left over, and how many of its own each sixteenth along X, Y and Z moves; so a
// voxel of the brick, or one near it, finds its print's voxel in 32-bit whole numbers, to the same voxel.
static const uint PREP_WORDS = 16;
groupshared int sharedPrep[MOST_BRICK_EDITS * PREP_WORDS];
groupshared uint sharedSum[4];
// With a Volume: which voxels of the brick and a border of one round it are solid, ten a side.
groupshared uint sharedSolid[32];
// Which of them are see-through, glass of a print: solid, but hiding nothing behind them.
groupshared uint sharedClear[32];
// Which of them are water set one at a time: open, but hiding the water beside them.
groupshared uint sharedWater[32];
groupshared uint sharedSlot;
groupshared uint sharedOffset;
groupshared uint sharedCount;
groupshared uint sharedKept;
// The bricks of the trees' plants at the brick, or in a ring the trees whose boxes reach it, and whether the ground has
// anything in it.
groupshared uint sharedTrees[MAX_TREES];
// How high each one's stump stands where it was felled, and whether any was felled within the brick.
groupshared int sharedCuts[MAX_TREES];
groupshared uint sharedFelled;
groupshared uint sharedTreeCount;
groupshared uint sharedOwn;

// Whether the voxel `off` from voxel `l` of the brick is solid, from what the group worked out.
bool solidNear(int3 l, int3 off)
{
    int3 r = l + off + 1;
    uint at = uint(r.x + 10 * (r.y + 10 * r.z));
    return ((sharedSolid[at >> 5] >> (at & 31u)) & 1u) != 0;
}

// Whether the voxel `off` from voxel `l` hides what is beside it: solid and not see-through. A voxel is kept only where
// one beside it doesn't, so glass is kept whole, and so is what is seen through it.
bool hidesNear(int3 l, int3 off)
{
    int3 r = l + off + 1;
    uint at = uint(r.x + 10 * (r.y + 10 * r.z));
    return solidNear(l, off) && ((sharedClear[at >> 5] >> (at & 31u)) & 1u) == 0;
}

// Whether voxel `l` of the brick, water set one at a time, is seen: open air beside it, neither solid nor water.
bool waterSeen(int3 l)
{
    for (uint k = 0; k < 6; k++)
    {
        int3 off = k == 0 ? int3(1, 0, 0) : (k == 1 ? int3(-1, 0, 0) : (k == 2 ? int3(0, 1, 0) : (k == 3 ? int3(0, -1, 0)
            : (k == 4 ? int3(0, 0, 1) : int3(0, 0, -1)))));
        int3 r = l + off + 1;
        uint at = uint(r.x + 10 * (r.y + 10 * r.z));
        if (!solidNear(l, off) && ((sharedWater[at >> 5] >> (at & 31u)) & 1u) == 0u)
        {
            return true;
        }
    }
    return false;
}

// The voxel at `p` of water set one at a time, `shade` deep (VoxelKind::water), as waterVoxel shades the rivers'.
uint placedWater(WorldMake* make, uint shade, int3 p)
{
    float jitter = (unit(hashOf(p.x, p.y, p.z, make->seed + 71)) - 0.5) * 0.6;
    return WATER_VOXEL + uint(clamp(float(shade) + 0.5 + jitter, 0.0, float(WATER_SHADES - 1)));
}

// Whether `held`, what print edit `e` holds at a voxel, is see-through.
bool heldClear(WorldMake* make, uint e, uint held)
{
    return (held & HELD_COLOUR) != 0u && (paletteKind(make->palette, editColour(make, e, held & 0xFFFFu) - 1u) & 15u) != 0u;
}

// The voxel the Volume makes at voxel `l` of the brick, `p` in the world's voxels, whose column's ground is `h`
// high: nothing where it is open, or solid with no open air beside it, which is never seen. What the column's ground
// is where it is open to the sky, as a top; the layers under it near the column's ground, in the sides of overhangs
// and the mouths of caves; rock deeper, in the walls of caves.
uint volumeVoxel(WorldMake* make, uint job, uint column, int h, int3 l, int3 p)
{
    if (!solidNear(l, int3(0, 0, 0)))
    {
        return 0;
    }
    bool open = !solidNear(l, int3(0, 1, 0));
    bool seen = !hidesNear(l, int3(0, 1, 0)) || !hidesNear(l, int3(0, -1, 0)) || !hidesNear(l, int3(1, 0, 0))
        || !hidesNear(l, int3(-1, 0, 0)) || !hidesNear(l, int3(0, 0, 1)) || !hidesNear(l, int3(0, 0, -1));
    if (!seen)
    {
        return 0;
    }
    int2 local = int2(p.x, p.z) - make->jobs[job].column * 64;
    uint top = groundTop(make, job, local.x, local.y, column);
    int under = surfaceOf(make, job, local.x, local.y) - p.y;
    // A ledge in a cave's wall or under ground standing apart is rock, open to the sky or not: the column's biome's
    // bare rock where it has a biome, its rock layers where it has those, as a spire's sides are in a world of blocks.
    if (under > 8 || under < -2)
    {
        uint rock = top >= GROUND_BIOMES ? top - ((top - GROUND_BIOMES) & 3u) + BIOME_BARE : GROUND_ROCK;
        return groundVoxel(make, rock, under, p);
    }
    return groundVoxel(make, top, open ? 0 : max(under, 1), p);
}

// How near the surface, in voxels, a voxel read between the lattice of every second voxel each way must be for its
// Volume to be worked out exactly: further in or out of the ground than this, what the lattice says round it is taken.
static const float LATTICE_EVEN = 1.5;
// And by how much of the spread between the numbers round it, further: where those differ much, as across a cliff or
// a spire's side, the ground between them may be anything, and is worked out exactly.
static const float SPREAD_SHARE = 0.5;
// How far into the Volume's ground the brick and its border are at every second voxel each way, six a side from the
// border's first; and the voxels listed to work out exactly.
groupshared float sharedLattice[216];
groupshared uint sharedExact[1000];
groupshared uint sharedExactCount;

// Whether what the lattice says round voxel `r` of the brick (its border's first at -1) is far enough from the surface to
// take: with whether it is solid, from the lattice's numbers at the corners of the cell it is in read between.
bool latticeSure(int3 r, float margin, out bool solid)
{
    int3 s = r + 1;
    int3 c = s >> 1;
    int3 f = s & 1;
    float sum = 0.0;
    float count = 0.0;
    float low = 1.0e30;
    float high = -1.0e30;
    bool far = true;
    for (uint k = 0; k < 8; k++)
    {
        int3 o = int3(int(k & 1u), int((k >> 1) & 1u), int(k >> 2));
        if (any(o > f))
        {
            continue;
        }
        int3 p = c + o;
        float d = sharedLattice[p.x + 6 * (p.y + 6 * p.z)];
        // Under the volume's bottom and over its top are given as solid and open, not as how far.
        far = far && abs(d) < 1.0e8;
        sum += d;
        count += 1.0;
        low = min(low, d);
        high = max(high, d);
    }
    float between = sum / count;
    solid = between > 0.0;
    return far && abs(between) >= margin + (high - low) * SPREAD_SHARE;
}

// Turns print edit `e`, the brick's `k`th edit, once for the voxel `low` of the world (printPrepare's words). Its last
// word: the shift that divides, and how far from `low` in sixteenths the 32-bit sums stay whole and exact, or 0
// where a print cannot be worked out so and is left to editHeld.
void printPrepare(WorldMake* make, uint k, uint e, int3 low)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    uint at = k * PREP_WORDS;
    int64_t print = editWord(edit, 26);
    int64_t whole = EDIT_UNIT * EDIT_TURN * editWord(edit, 27);
    sharedPrep[at + 15] = 0;
    if (whole >= (int64_t(1) << 31) || (whole & (whole - 1)) != 0 || print > 1024)
    {
        return;
    }
    uint shift = firstbitlow(uint(whole));
    int64_t3 local = editLocal(edit, low, int3(0, 0, 0));
    int64_t3 origin = int64_t3(editWord(edit, 29), editWord(edit, 30), editWord(edit, 31)) * EDIT_TURN * editWord(edit, 27);
    int most = 1;
    for (uint i = 0; i < 3; i++)
    {
        int64_t a = local[i] * print + origin[i];
        int64_t high = a >> shift;
        sharedPrep[at + i] = int(high);
        sharedPrep[at + 3 + i] = int(a - (high << shift));
        int sum = 0;
        for (uint j = 0; j < 3; j++)
        {
            int g = int(editWord(edit, 12 + i * 3 + j) * print);
            sharedPrep[at + 6 + i * 3 + j] = g;
            sum += abs(g);
        }
        most = max(most, sum);
    }
    // |g·s| and what is left over stay under 2^31 while each of s is within `far`. A brick's voxels and its border are
    // within 8 voxels of its first, 132 sixteenths with a corner's: a print that cannot reach that far so is left to
    // editHeld.
    int far = min((1 << 30) / most, (1 << 25) - 1);
    sharedPrep[at + 15] = far < 256 ? 0 : int(shift) | (far << 5);
}

// The voxel of the brick's `k`th edit's print that the place `s` sixteenths from printPrepare's voxel is in.
int3 printCellNear(uint k, int3 s)
{
    uint at = k * PREP_WORDS;
    uint shift = uint(sharedPrep[at + 15]) & 31u;
    int3 c;
    for (uint i = 0; i < 3; i++)
    {
        int d = sharedPrep[at + 6 + i * 3] * s.x + sharedPrep[at + 7 + i * 3] * s.y + sharedPrep[at + 8 + i * 3] * s.z;
        c[i] = sharedPrep[at + i] + ((sharedPrep[at + 3 + i] + d) >> shift);
    }
    return c;
}

uint printHeldNear(WorldMake* make, uint k, uint e, int3 p, int3 r, int ground, bool asked, bool solid, out bool covers);

// editHeldCovering for the brick's `k`th edit, `e`, at voxel `p` of the world, `r` from printPrepare's voxel: a print
// from its turn kept for the brick where that holds, the rest as editHeldCovering works them out.
// Without `solid`, the print holds no solid voxel near the brick (printNear), and is not looked into.
uint editHeldNear(WorldMake* make, uint k, uint e, int3 p, int3 r, int ground, bool asked, bool solid, out bool covers)
{
    int word = sharedPrep[k * PREP_WORDS + 15];
    int3 far = abs(r) * 16 + 4;
    if (word == 0 || max(far.x, max(far.y, far.z)) >= (word >> 5))
    {
        return editHeldCovering(make, e, p, ground, asked, covers);
    }
    return printHeldNear(make, k, e, p, r, ground, asked, solid, covers);
}

// What print edit `e`, the brick's `k`th, holds at voxel `p`, `r` from printPrepare's voxel and near enough to it, from
// its turn kept for the brick, as editHeldCovering finds it.
uint printHeldNear(WorldMake* make, uint k, uint e, int3 p, int3 r, int ground, bool asked, bool solid, out bool covers)
{
    uint* edit = make->edits + e * EDIT_WORDS;
    uint* r0 = make->prints + PRINTS_AT + edit[25] * PRINT_WORDS;
    int3 middle = r * 16;
    int3 c = printCellNear(k, middle);
    int tall = int(r0[7]);
    bool stands = c.y < tall && c.y >= -tall && printStands(make, r0, c.x, c.z);
    covers = asked && stands;
    uint held = solid ? printVoxel(make, r0, c) : 0u;
    if (held != 0u)
    {
        return HELD_COLOUR | (held - 1u);
    }
    int3 size = int3(int(r0[6]), int(r0[7]), int(r0[8]));
    int margin = 1 + int(edit[26] / (2u * max(edit[27], 1u)));
    bool near = all(c >= -margin) && all(c < size + margin);
    if ((edit[4] & EDIT_WIDENED) != 0u && near && solid)
    {
        for (uint j = 0; j < 8 && held == 0u; j++)
        {
            int3 by = int3(int(j & 1u), int((j >> 1) & 1u), int((j >> 2) & 1u)) * 8 - 4;
            held = printVoxel(make, r0, printCellNear(k, middle + by));
        }
        if (held != 0u)
        {
            return HELD_COLOUR | (held - 1u);
        }
    }
    if ((edit[4] & EDIT_FIT) == 0u || !stands)
    {
        return 0u;
    }
    if (c.y >= 0)
    {
        return HELD_AIR;
    }
    uint fill = (edit[4] >> 8) & 255u;
    return fill != 0u && p.y >= ground - 1 ? (HELD_FILL | fill) : 0u;
}

// Voxel `at` of the brick at `base` and its border, solid or not as the ground leaves it, with the edits that reach it
// made over it in turn, kept in the group's bits. For a voxel of the brick itself, the last edit to hold it, what it
// holds and whether a print stands over it are kept for the voxel's own thread. With `turned`, every print near the
// brick was turned for it (printPrepare).
void settleVoxel(WorldMake* make, uint job, int2 corner, int3 base, uint at, bool solid, uint editCount, bool turned)
{
    int3 r = int3(at % 10, (at / 10) % 10, at / 100) - 1;
    int3 q = base + r;
    int3 w = int3(corner.x + q.x, q.y, corner.y + q.z);
    int under = heightOf(make, job, q.x, q.z);
    bool own = all(r >= 0) && all(r < 8);
    bool clear = false;
    bool wet = false;
    bool covered = false;
    uint lastEdit = 0u;
    uint lastHeld = 0u;
    for (uint k = 0; k < editCount; k++)
    {
        if ((sharedNear[k >> 5] & (1u << (k & 31u))) == 0u)
        {
            continue;
        }
        bool covers = false;
        bool solidNear = (sharedNearSolid[k >> 5] & (1u << (k & 31u))) != 0u;
        uint held;
        // Every print near the brick turned for it: each from its turn, and the other edits without the prints' work.
        if (turned)
        {
            held = sharedPrep[k * PREP_WORDS + 15] != 0 ? printHeldNear(make, k, sharedEdits[k], w, r, under, own, solidNear, covers)
                : editHeldOther(make, sharedEdits[k], w, under);
        }
        else
        {
            held = editHeldCovering(make, sharedEdits[k], w, under, own, covers);
        }
        covered = covered || covers;
        if (held != 0u)
        {
            solid = heldSolid(held);
            clear = heldClear(make, sharedEdits[k], held);
            wet = (held & HELD_WATER) != 0u;
            lastEdit = sharedEdits[k] + 1u;
            lastHeld = held;
        }
    }
    if (own)
    {
        uint i = uint(r.x + 8 * (r.y + 8 * r.z));
        sharedLastEdit[i] = lastEdit;
        sharedLastHeld[i] = lastHeld;
        if (covered)
        {
            InterlockedOr(sharedCovered[i >> 5], 1u << (i & 31u));
        }
    }
    if (wet)
    {
        InterlockedOr(sharedWater[at >> 5], 1u << (at & 31u));
    }
    if (solid)
    {
        InterlockedOr(sharedSolid[at >> 5], 1u << (at & 31u));
    }
    if (solid && clear)
    {
        InterlockedOr(sharedClear[at >> 5], 1u << (at & 31u));
    }
}

[shader("compute")]
[numthreads(512, 1, 1)]
void voxelWorldBricks(uint3 group: SV_GroupID, uint index: SV_GroupIndex)
{
    WorldMake* make = push.make;
    uint candidate = group.y * ROW + group.x;
    if (candidate >= make->counters[MAX_JOBS * COUNTERS])
    {
        return;
    }
    if (index < 16)
    {
        sharedMask[index] = 0;
    }
    if (index < 2)
    {
        sharedGroups[index] = 0;
    }
    if (index < 64)
    {
        sharedGroupCounts[index] = 0;
    }
    if (index < 4)
    {
        sharedSum[index] = 0;
    }
    if (index < 16)
    {
        sharedCovered[index] = 0;
    }
    if (index < MOST_BRICK_EDITS / 32)
    {
        sharedNear[index] = 0;
        sharedNearSolid[index] = 0;
    }
    if (index < 2)
    {
        sharedTopHeld[index] = 0;
    }
    if (index < 32)
    {
        sharedSolid[index] = 0;
        sharedClear[index] = 0;
        sharedWater[index] = 0;
        sharedBanks[index] = 0;
    }
    if (index == 0)
    {
        sharedTreeCount = 0;
        sharedFelled = 0;
        sharedOwn = 0;
        sharedTreeVoxels = 0;
        sharedSway = 0;
        sharedKinds = 0;
        sharedWet = 0;
        sharedEditCount = 0;
        sharedUnturned = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    uint packed = make->candidates[candidate];
    uint job = packed & 31u;
    int bx = int((packed >> 5) & 7u);
    int bz = int((packed >> 8) & 7u);
    int row = int((packed & ~FLAGS) >> 11);
    int3 l = int3(index & 7u, (index >> 3) & 7u, index >> 6);
    int px = bx * 8 + l.x;
    int pz = bz * 8 + l.z;
    int y = row * 8 + l.y;
    int2 corner = make->jobs[job].column * 64;
    int tall = int(make->tall) * 64;
    int h = min(heightOf(make, job, px, pz), tall - 1);
    uint column = columnOf(make, job, px, pz);
    int blade = int(column & 255u);
    uint m = 0;
    if ((packed & TREED) != 0)
    {
        int3 low = int3(corner.x + bx * 8, row * 8, corner.y + bz * 8);
        int brick = -1;
        int cut = 0x7FFFFFFF;
        if (index < treeCount(make, job) && treeReaches(make, treeOf(make, job, index), low, low + 7))
        {
            int* tree = treeOf(make, job, index);
            brick = coarseRing(make) ? int(index) : treeBrick(make, tree, low);
            cut = tree[4] == 0 ? cut : tree[4] - 1;
        }
        // A tree felled under the brick has nothing in it.
        if (brick >= 0 && cut > low.y)
        {
            uint at;
            InterlockedAdd(sharedTreeCount, 1u, at);
            sharedTrees[at] = uint(brick);
            sharedCuts[at] = cut;
            if (cut <= low.y + 7)
            {
                InterlockedOr(sharedFelled, 1u);
            }
        }
    }
    if ((packed & EDITED) != 0)
    {
        int3 low = int3(corner.x + bx * 8, row * 8, corner.y + bz * 8);
        for (uint k = index; k < columnEdits(make, job); k += 512)
        {
            uint e = make->jobEdits[job * MOST_COLUMN_EDITS + k];
            // Those under the brick as far as what grows over them reaches, for the grass on the ground they hold.
            if (editReaches(make, e, low - 1 - int3(0, editGrowth(make), 0), low + 8))
            {
                uint at;
                InterlockedAdd(sharedEditCount, 1u, at);
                if (at < MOST_BRICK_EDITS)
                {
                    sharedEdits[at] = e;
                }
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    // In the order they were made, a later one over an earlier: each thread finds where its edit goes, all at once,
    // after those made before it and after the same edit listed earlier.
    uint editCount = min(sharedEditCount, MOST_BRICK_EDITS);
    uint ranked = 0;
    uint rankedEdit = 0;
    if (index < editCount && editCount > 1)
    {
        rankedEdit = sharedEdits[index];
        for (uint a = 0; a < editCount; a++)
        {
            uint other = sharedEdits[a];
            ranked += other < rankedEdit || (other == rankedEdit && a < index) ? 1u : 0u;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (index < editCount && editCount > 1)
    {
        sharedEdits[ranked] = rankedEdit;
    }
    GroupMemoryBarrierWithGroupSync();
    // Edits listed for the brick, as far as what grows over them reaches; and whether any reaches a voxel of the brick
    // or its border. A brick none reaches is made as one no edit is listed for, but for its grass.
    bool listed = editCount > 0;
    bool volume = hasVolume(make);
    if (listed)
    {
        // Which edits may reach a voxel of the brick and its border, without what grows over them: the prints by
        // their bricks, the others by their boxes.
        int3 low = int3(corner.x + bx * 8, row * 8, corner.y + bz * 8);
        for (uint k = index; k < editCount; k += 512)
        {
            uint e = sharedEdits[k];
            bool prints = editPrints(make, e);
            sharedPrep[k * PREP_WORDS + 15] = 0;
            if (prints)
            {
                printPrepare(make, k, e, low);
            }
            uint near = prints ? printNear(make, e, low - 1, low + 8) : (editReaches(make, e, low - 1, low + 8) ? NEAR_HOLDS : 0u);
            if ((near & NEAR_HOLDS) != 0u && prints && sharedPrep[k * PREP_WORDS + 15] == 0)
            {
                sharedUnturned = 1u;
            }
            if ((near & NEAR_HOLDS) != 0u)
            {
                InterlockedOr(sharedNear[k >> 5], 1u << (k & 31u));
            }
            if ((near & NEAR_SOLID) != 0u)
            {
                InterlockedOr(sharedNearSolid[k >> 5], 1u << (k & 31u));
            }
        }
        GroupMemoryBarrierWithGroupSync();
        // Whether an edit holds each column's ground's top, for its grass: a column at a time, not a voxel.
        for (uint w = index; w < 64u * editCount; w += 512)
        {
            uint c = w & 63u;
            if ((sharedTopHeld[c >> 5] & (1u << (c & 31u))) != 0u)
            {
                continue;
            }
            int cx = bx * 8 + int(c & 7u);
            int cz = bz * 8 + int(c >> 3);
            int under = heightOf(make, job, cx, cz);
            int top = volume ? min(surfaceOf(make, job, cx, cz), tall - 1) : min(under, tall - 1);
            bool covers;
            int3 r = int3(cx - bx * 8, top - row * 8, cz - bz * 8);
            if (editHeldNear(make, w >> 6, sharedEdits[w >> 6], int3(corner.x + cx, top, corner.y + cz), r, under, false, true, covers) != 0u)
            {
                InterlockedOr(sharedTopHeld[c >> 5], 1u << (c & 31u));
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }
    bool edited = false;
    for (uint k = 0; k < MOST_BRICK_EDITS / 32; k++)
    {
        edited = edited || sharedNear[k] != 0u;
    }
    // 1: not all solid; 2: not all open, as the look pass found.
    uint even = edited ? 3u : ((packed & SOME_OPEN) != 0u ? 1u : 0u) | ((packed & SOME_SOLID) != 0u ? 2u : 0u);
    if (volume && (even & 1u) == 0)
    {
        if (index < 32)
        {
            sharedSolid[index] = 0xFFFFFFFFu;
        }
        GroupMemoryBarrierWithGroupSync();
    }
    else if ((volume && (even & 2u) != 0) || edited)
    {
        // The volume's bottom voxels are solid, so a cave that goes deeper has a floor there, and what is under them is
        // solid too, so the underside of the floor is never drawn; over the top is open. Without a Volume, solid is
        // under its column's ground. With one, how far into its ground each voxel is comes from a lattice of every
        // second voxel each way, worked out first, read between, and worked out again exactly only where that is near
        // the surface: the voxels left to work out are listed, so each thread runs the Volume for one of them and
        // none waits beside threads that do. The Volume is run from the one place in the loop below.
        // The edits are then made over each voxel in turn.
        int3 base = int3(bx * 8, row * 8, bz * 8);
        float margin = LATTICE_EVEN * make->voxel;
        if (index == 0)
        {
            sharedExactCount = 0;
        }
        [loop]
        for (uint phase = 0; phase < 2; phase++)
        {
            uint runs = phase == 0 ? (volume ? 216u : 0u) : min(sharedExactCount, 1000u);
            for (uint k = index; k < runs; k += 512)
            {
                uint listed = phase == 0 ? 0u : sharedExact[k];
                int3 r = phase == 0 ? int3(k % 6, (k / 6) % 6, k / 36) * 2 - 1 : int3(listed % 10, (listed / 10) % 10, listed / 100) - 1;
                int3 q = base + r;
                float d = q.y <= 0 ? 1.0e9 : (q.y < tall ? densityAt(make, job, q.x, q.y, q.z) : -1.0e9);
                if (phase == 0)
                {
                    sharedLattice[k] = d;
                }
                else
                {
                    settleVoxel(make, job, corner, base, listed, d > 0.0, editCount, sharedUnturned == 0u);
                }
            }
            GroupMemoryBarrierWithGroupSync();
            if (phase == 1)
            {
                break;
            }
            for (uint at = index; at < 1000; at += 512)
            {
                int3 r = int3(at % 10, (at / 10) % 10, at / 100) - 1;
                // Only the brick's voxels and those beside its faces are read (solidNear): not its border's edges.
                int3 outside = int3(r < 0) + int3(r > 7);
                if (outside.x + outside.y + outside.z > 1)
                {
                    continue;
                }
                int3 q = base + r;
                bool solid = q.y <= 0 && hasFloor(make);
                if (q.y > 0 && q.y < tall && volume)
                {
                    if (!latticeSure(r, margin, solid))
                    {
                        uint listed;
                        InterlockedAdd(sharedExactCount, 1u, listed);
                        sharedExact[listed] = at;
                        continue;
                    }
                }
                else if (q.y > 0 && q.y < tall)
                {
                    solid = q.y <= heightOf(make, job, q.x, q.z);
                }
                settleVoxel(make, job, corner, base, at, solid, editCount, sharedUnturned == 0u);
            }
            GroupMemoryBarrierWithGroupSync();
        }
    }
    // What the voxel is to the wind: ground, which keeps still; grass or a flower; or leaves.
    uint moves = SWAY_STILL;
    // The last edit that holds the voxel and what it holds there (none for -1), as settleVoxel found them, and whether an
    // edit holds the column's ground's top or a print stands over the voxel, for its grass.
    int3 here = int3(corner.x + px, y, corner.y + pz);
    int lastEdit = -1;
    uint lastHeld = 0;
    bool underEdit = false;
    if (edited)
    {
        lastEdit = int(sharedLastEdit[index]) - 1;
        lastHeld = sharedLastHeld[index];
    }
    if (listed)
    {
        uint c = uint(l.x + 8 * l.z);
        underEdit = (sharedCovered[index >> 5] & (1u << (index & 31u))) != 0u || (sharedTopHeld[c >> 5] & (1u << (c & 31u))) != 0u;
    }
    if (edited && !volume)
    {
        // Solid where the ground and the edits leave it, and seen: open air beside it.
        if (solidNear(l, int3(0, 0, 0)))
        {
            bool seen = !hidesNear(l, int3(0, 1, 0)) || !hidesNear(l, int3(0, -1, 0)) || !hidesNear(l, int3(1, 0, 0))
                || !hidesNear(l, int3(-1, 0, 0)) || !hidesNear(l, int3(0, 0, 1)) || !hidesNear(l, int3(0, 0, -1));
            if (seen)
            {
                m = groundVoxel(make, groundTop(make, job, px, pz, column), max(h - y, 0), here);
            }
        }
        else if (y > h && !underEdit)
        {
            moves = SWAY_GRASS;
            m = flowerAt(make, job, here);
            if (m == 0)
            {
                m = growthVoxel(column, y, h, tall);
            }
        }
    }
    else if (volume)
    {
        m = volumeVoxel(make, job, column, h, l, int3(corner.x + px, y, corner.y + pz));
        int surface = min(surfaceOf(make, job, px, pz), tall - 1);
        if (m == 0 && y > surface && !solidNear(l, int3(0, 0, 0)) && !underEdit)
        {
            moves = SWAY_GRASS;
            m = flowerAt(make, job, int3(corner.x + px, y, corner.y + pz));
            if (m == 0)
            {
                m = growthVoxel(column, y, surface, tall);
            }
        }
    }
    else if (h >= 0 && y <= h && y >= max(lowOf(make, job, px, pz), 0))
    {
        m = groundVoxel(make, groundTop(make, job, px, pz, column), h - y, int3(corner.x + px, y, corner.y + pz));
    }
    else if (y > h && !underEdit)
    {
        moves = SWAY_GRASS;
        // Flowers over the grass, as they are set after it.
        m = flowerAt(make, job, int3(corner.x + px, y, corner.y + pz));
        if (m == 0)
        {
            m = growthVoxel(column, y, h, tall);
        }
    }
    // What an edit filled is its fill, where it is seen, and what a print printed its own colour; what a ball carved out
    // is air, grass and flowers too.
    if (lastEdit >= 0)
    {
        if ((lastHeld & HELD_COLOUR) != 0u)
        {
            m = m != 0 ? editColour(make, uint(lastEdit), lastHeld & 0xFFFFu) : 0u;
            // A print's foliage moves as its colour says, the rest of it keeps still.
            moves = m != 0 && paletteSways(make->palette, m - 1u) ? SWAY_PRINT : SWAY_STILL;
        }
        else if ((lastHeld & HELD_FILL) != 0u)
        {
            uint filled = fillVoxel(make, lastHeld & 255u, !solidNear(l, int3(0, 1, 0)), here);
            m = m != 0 && moves == SWAY_STILL ? (editPrints(make, uint(lastEdit)) ? filled : editTinted(make, uint(lastEdit), filled, lastHeld)) : m;
        }
        else if ((lastHeld & HELD_WATER) != 0u)
        {
            // Water placed, drawn as the rivers' is where it is seen: its top, and its sides where it stands beside air.
            // Smooth water is drawn over it as squares instead (endless.rs).
            m = make->waterVoxels != 0 && waterSeen(l) ? placedWater(make, lastHeld & 255u, here) : 0u;
            if (m != 0)
            {
                moves = SWAY_STILL;
                sharedWet = 1u;
            }
        }
        else
        {
            m = 0u;
        }
    }
    // Water of voxels where nothing else is (waterVoxel), keeping still: the ground under it is solid where its column's
    // height says, or where the Volume or the edits leave it so.
    if (make->waterVoxels != 0 && m == 0 && (lastHeld & HELD_WATER) == 0u)
    {
        bool open = (volume || edited) ? !solidNear(l, int3(0, 0, 0)) : y > h;
        uint water = open ? waterVoxel(make, here, volume ? min(surfaceOf(make, job, px, pz), tall - 1) : h) : 0u;
        if (water != 0)
        {
            m = water;
            moves = SWAY_STILL;
            sharedWet = 1u;
        }
    }
    // A brick one tree's alone is its plant's brick: the job's list names it.
    bool loose = coarseRing(make);
    // One felled within the brick keeps only what is under its cut.
    bool whole = sharedFelled == 0;
    if (sharedTreeCount == 1 && !edited && !loose && whole)
    {
        if (m != 0)
        {
            sharedOwn = 1;
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (sharedTreeCount == 1 && !edited && !loose && whole && sharedOwn == 0)
    {
        if (index == 0)
        {
            uint rows = make->tall * 8;
            make->slots[job * 64 * rows + uint(row * 64 + bz * 8 + bx)] = TREE_BRICK | sharedTrees[0];
            InterlockedAdd(make->counters[TREE_COUNTS + job * MOST_TALL + uint(row) / 8], 1u);
        }
        return;
    }
    // Else a tree's voxel where the ground leaves none, and over its grass and flowers, in their order: the plants'
    // bricks are on the world's grid.
    int ground = volume ? min(surfaceOf(make, job, px, pz), tall - 1) : h;
    for (uint t = 0; t < sharedTreeCount && (m == 0 || y > ground) && lastEdit < 0; t++)
    {
        // In a ring, the plant's voxel where the tree stands, off its bricks' grid.
        int plantBrick = int(sharedTrees[t]);
        int3 within = l;
        if (loose)
        {
            int* tree = treeOf(make, job, sharedTrees[t]);
            plantBrick = treeBrick(make, tree, here);
            within = (here - int3(tree[0], tree[1], tree[2])) & 7;
        }
        uint filled = plantBrick >= 0 && y < sharedCuts[t] ? treeVoxel(make, plantBrick, within) : 0u;
        if (filled != 0)
        {
            m = filled;
            moves = ((make->bricks[uint(plantBrick) * BRICK_WORDS + 19] >> SWAY_SHIFT) & 3u) == SWAY_LEAVES ? SWAY_LEAVES : SWAY_STILL;
            InterlockedAdd(sharedTreeVoxels, 1u);
            break;
        }
    }
    if (m != 0)
    {
        InterlockedOr(sharedMask[index >> 5], 1u << (index & 31u));
        uint g = uint((l.x >> 1) + 4 * ((l.y >> 1) + 4 * (l.z >> 1)));
        InterlockedOr(sharedGroups[g >> 5], 1u << (g & 31u));
        InterlockedAdd(sharedGroupCounts[g], 1u);
        InterlockedOr(sharedSway, 1u << moves);
        uint colour = make->palette[m - 1];
        if (m - 1u >= SHARED_COLOURS)
        {
            InterlockedAdd(sharedBanks[bankOf(m - 1u)], 1u);
        }
        InterlockedAdd(sharedSum[0], colour & 255u);
        InterlockedAdd(sharedSum[1], (colour >> 8) & 255u);
        InterlockedAdd(sharedSum[2], (colour >> 16) & 255u);
        InterlockedAdd(sharedSum[3], 1u);
        InterlockedOr(sharedKinds, paletteKind(make->palette, m - 1u));
    }
    GroupMemoryBarrierWithGroupSync();
    if (index == 0)
    {
        uint count = 0;
        for (uint w = 0; w < 16; w++)
        {
            count += countbits(sharedMask[w]);
        }
        sharedCount = count;
        count += count > 0u && (sharedSway & (1u << SWAY_PRINT)) != 0u ? PRINT_STEP_BYTES : 0u;
        sharedKept = 0;
        // The bank most of its voxels' colours are in; those of another take the shared colour nearest theirs.
        sharedBank = 0;
        for (uint b = 1; b < COLOUR_BANKS; b++)
        {
            sharedBank = sharedBanks[b] > sharedBanks[sharedBank] ? b : sharedBank;
        }
        if (count > 0)
        {
            // Its materials are kept a word at a time, so they are placed a word at a time.
            uint* counters = make->counters + job * COUNTERS;
            InterlockedAdd(counters[0], 1u, sharedSlot);
            InterlockedAdd(counters[1], (count + 3u) & ~3u, sharedOffset);
            if (sharedSlot < make->brickRoom && sharedOffset + count <= make->materialRoom)
            {
                sharedKept = 1;
            }
            else
            {
                InterlockedAdd(counters[3], 1u);
                // A brick there is no room for is marked so the pack pass places nothing for it.
                if (sharedSlot < make->brickRoom)
                {
                    make->loose[(job * make->brickRoom + sharedSlot) * BRICK_WORDS + 18] = UNPLACED;
                }
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (sharedKept == 0)
    {
        return;
    }
    uint materialBase = job * make->materialRoom;
    if (m != 0)
    {
        uint rank = countbits(sharedMask[index >> 5] & ((1u << (index & 31u)) - 1u));
        for (uint w = 0; w < (index >> 5); w++)
        {
            rank += countbits(sharedMask[w]);
        }
        uint at = materialBase + sharedOffset + rank;
        uint place = m - 1u;
        uint byte = place < SHARED_COLOURS ? place : (bankOf(place) == sharedBank ? place - sharedBank * BANK_COLOURS : make->palette[place] >> 24);
        InterlockedOr(make->staging[at >> 2], byte << ((at & 3u) * 8u));
        if ((sharedSway & (1u << SWAY_PRINT)) != 0u)
        {
            // The step of the colour it is drawn in, which is another's where its bank is not the brick's.
            uint drawn = place < SHARED_COLOURS || bankOf(place) == sharedBank ? place : byte;
            uint step = paletteStep(make->palette, drawn);
            uint mark = materialBase + sharedOffset + sharedCount + step / 8u;
            InterlockedOr(make->staging[mark >> 2], (1u << (step & 7u)) << ((mark & 3u) * 8u));
        }
    }
    uint* record = make->loose + (job * make->brickRoom + sharedSlot) * BRICK_WORDS;
    if (index < 16)
    {
        record[index] = sharedMask[index];
    }
    else if (index < 18)
    {
        uint groups = sharedGroups[index - 16];
        if (sharedTreeVoxels * 2u >= sharedCount)
        {
            groups = 0;
            uint seed = hashOf(corner.x + bx * 8, row * 8, corner.y + bz * 8, make->seed + 53);
            for (uint g = 0; g < 32; g++)
            {
                uint count = sharedGroupCounts[(index - 16) * 32 + g];
                groups |= count >= 5u || (count > 0u && looselyKept(seed, (index - 16) * 32 + g)) ? 1u << g : 0u;
            }
        }
        record[index] = groups;
    }
    else if (index == 18)
    {
        // Where its materials are in the job's own, and how many: placed in the shared room by the pack pass.
        record[18] = sharedOffset | ((sharedCount + ((sharedSway & (1u << SWAY_PRINT)) != 0u ? PRINT_STEP_BYTES : 0u)) << 20);
    }
    else if (index == 19)
    {
        uint3 avg = uint3(sharedSum[0], sharedSum[1], sharedSum[2]) / max(sharedSum[3], 1u);
        if (sharedSum[3] == 0)
        {
            uint dirt = make->palette[1];
            avg = uint3(dirt & 255u, (dirt >> 8) & 255u, (dirt >> 16) & 255u);
        }
        // A brick with any ground or wood stays still in the wind; else its leaves sway, or its grass leans. One with a
        // print's foliage moves that alone, each voxel as its colour says, whatever else it holds.
        uint sway = (sharedSway & (1u << SWAY_STILL)) != 0 ? 0u : ((sharedSway & (1u << SWAY_LEAVES)) != 0 ? SWAY_LEAVES : SWAY_GRASS);
        sway = (sharedSway & (1u << SWAY_PRINT)) != 0 ? SWAY_PRINT : sway;
        record[19] = avg.x | (avg.y << 8) | (avg.z << 16) | (sharedTreeVoxels * 2u >= sharedCount && sharedCount > 0 ? LEAFY : 0u)
            | (sway << SWAY_SHIFT) | (sharedBank << BANK_SHIFT);
        // Marked in the lowest bits of its average red and green where any voxel of it glows or is see-through.
        record[19] = (record[19] & ~(GLOWS | SEE_THROUGH | WET)) | ((sharedKinds & 0xF0u) != 0u ? GLOWS : 0u)
            | ((sharedKinds & 0x0Fu) != 0u ? SEE_THROUGH : 0u) | (sharedWet != 0u ? WET : 0u);
    }
    else if (index == 20)
    {
        uint rows = make->tall * 8;
        make->slots[job * 64 * rows + uint(row * 64 + bz * 8 + bx)] = sharedSlot + 1;
        InterlockedAdd(make->counters[SECTOR_COUNTS + job * MOST_TALL + uint(row) / 8], 1u);
    }
}

// The first sector of the band a job's column keeps entries for: from the lowest that holds anything up, or down from
// the highest where it holds more; and the highest that holds anything, -1 for none.
int2 entryBand(WorldMake* make, uint job)
{
    int lowest = int(make->tall);
    int highest = -1;
    for (uint s = 0; s < make->tall; s++)
    {
        if (make->counters[SECTOR_COUNTS + job * MOST_TALL + s] + make->counters[TREE_COUNTS + job * MOST_TALL + s] > 0u)
        {
            lowest = min(lowest, int(s));
            highest = int(s);
        }
    }
    int layers = int(make->layers);
    int base = highest < 0 ? 0 : clamp(max(lowest, highest - layers + 1), 0, int(make->tall) - layers);
    return int2(base, highest);
}

// Where the entry of sector `sy` of a job's column is among its slot's words, EMPTY where it holds nothing; or with
// `sy` past the band, where the slot's words end. The entries come after the column's bricks and the names of its
// trees' bricks, one for each sector of the band that holds anything, in turn, none across the end of a page.
uint entryAt(WorldMake* make, uint job, uint base, uint sy)
{
    uint own = 0;
    uint named = 0;
    for (uint s = 0; s < make->tall; s++)
    {
        own += make->counters[SECTOR_COUNTS + job * MOST_TALL + s];
        named += make->counters[TREE_COUNTS + job * MOST_TALL + s];
    }
    uint at = own * BRICK_WORDS + named;
    for (uint s = base; s < min(base + make->layers, make->tall); s++)
    {
        if (make->counters[SECTOR_COUNTS + job * MOST_TALL + s] + make->counters[TREE_COUNTS + job * MOST_TALL + s] == 0u)
        {
            if (s == sy)
            {
                return EMPTY;
            }
            continue;
        }
        if (at % PAGE_WORDS + ENTRY_WORDS > PAGE_WORDS)
        {
            at = (at / PAGE_WORDS + 1u) * PAGE_WORDS;
        }
        if (s == sy)
        {
            return at;
        }
        at += ENTRY_WORDS;
    }
    return at;
}

// Gives back the pages each job's slot held for the column it held before: a thread a job. A page given back is taken
// again by the pack pass after it, for this frame's columns.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldFree(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.x;
    // Pages the room has grown by since the pass last ran are put on the free ones first, and its running short
    // forgotten: the pack pass after it counts the growth.
    if (make->grown != make->pool[POOL_GROWN])
    {
        for (uint i = id.x; i < make->growBrickCount; i += 64u)
        {
            uint at;
            InterlockedAdd(make->pool[0], 1u, at);
            make->freePages[at] = make->growBricks + i;
        }
        for (uint i = id.x; i < make->growMaterialCount; i += 64u)
        {
            uint at;
            InterlockedAdd(make->pool[1], 1u, at);
            make->freePages[make->brickPages + at] = make->growMaterials + i;
        }
        if (id.x == 0u)
        {
            make->pool[2] = 0u;
        }
    }
    if (job >= make->jobCount)
    {
        return;
    }
    uint slot = make->jobs[job].slot;
    uint held = make->slotCounts[slot];
    for (uint i = 0; i < (held & 0xFFFFu); i++)
    {
        uint at;
        InterlockedAdd(make->pool[0], 1u, at);
        make->freePages[at] = make->pages[slot * SLOT_PAGES + i];
    }
    for (uint i = 0; i < (held >> 16); i++)
    {
        uint at;
        InterlockedAdd(make->pool[1], 1u, at);
        make->freePages[make->brickPages + at] = make->materialPages[slot * SLOT_MATERIAL_PAGES + i];
    }
    make->slotCounts[slot] = 0;
}

// A free page of bricks (`which` 0) or of materials (1), or UNPLACED where none is left, which is noted. Where none
// is left, the count goes under nought for a moment as each column taking one takes it down and puts it back: a count
// under nought, however far, is none left, never a page.
uint takePage(WorldMake* make, uint which)
{
    uint was;
    InterlockedAdd(make->pool[which], 0xFFFFFFFFu, was);
    if (was == 0u || was >= 0x80000000u)
    {
        InterlockedAdd(make->pool[which], 1u);
        InterlockedOr(make->pool[2], 1u << which);
        return UNPLACED;
    }
    return make->freePages[(which == 0u ? 0u : make->brickPages) + was - 1u];
}

// Takes the pages each job's column needs from the free ones, and places each of its bricks' materials in them, a
// brick's never across the end of a page: a thread a job, going through its bricks in turn.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldPack(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    uint job = id.x;
    if (id.x == 0u && make->grown != make->pool[POOL_GROWN])
    {
        make->pool[POOL_GROWN] = make->grown;
    }
    if (job >= make->jobCount)
    {
        return;
    }
    uint slot = make->jobs[job].slot;
    // The column's own bricks, then the names of its trees' bricks and its sectors' entries, so many words to a brick
    // of room.
    uint words = entryAt(make, job, uint(entryBand(make, job).x), make->tall);
    uint total = (words + BRICK_WORDS - 1u) / BRICK_WORDS;
    uint wanted = min((total + PAGE_BRICKS - 1u) / PAGE_BRICKS, SLOT_PAGES);
    bool ranShort = false;
    uint got = 0;
    while (got < wanted)
    {
        uint page = takePage(make, 0u);
        if (page == UNPLACED)
        {
            ranShort = true;
            break;
        }
        make->pages[slot * SLOT_PAGES + got] = page;
        got++;
    }
    uint materialPages = 0;
    uint used = MATERIAL_PAGE;
    uint at = 0;
    uint bricks = min(make->counters[job * COUNTERS], make->brickRoom);
    for (uint k = 0; k < bricks; k++)
    {
        uint record = make->loose[(job * make->brickRoom + k) * BRICK_WORDS + 18];
        uint bytes = record == UNPLACED ? 0u : ((record >> 20) + 3u) & ~3u;
        uint where = UNPLACED;
        if (bytes > 0u)
        {
            if (used + bytes > MATERIAL_PAGE && materialPages < SLOT_MATERIAL_PAGES)
            {
                uint page = takePage(make, 1u);
                ranShort = ranShort || page == UNPLACED;
                if (page != UNPLACED)
                {
                    make->materialPages[slot * SLOT_MATERIAL_PAGES + materialPages] = page;
                    materialPages++;
                    at = page * MATERIAL_PAGE;
                    used = 0;
                }
            }
            if (used + bytes <= MATERIAL_PAGE)
            {
                where = at + used;
                used += bytes;
            }
        }
        make->placed[job * make->brickRoom + k] = where;
    }
    make->slotCounts[slot] = got | (materialPages << 16);
    // A column that found no free page is noted, so the CPU makes it again once the room has grown; the sectors pass
    // places nothing of it meanwhile, and the ring round it draws there.
    make->counters[job * COUNTERS + JOB_SHORT] = ranShort ? 1u : 0u;
    if (ranShort)
    {
        uint n;
        InterlockedAdd(make->pool[POOL_SHORTS], 1u, n);
        make->pool[POOL_SHORTS + 1u + n % MOST_SHORTS] = slot;
    }
}

groupshared uint sectorMask[16];
groupshared uint sectorTrees[16];
groupshared uint sectorFirst;
groupshared uint sectorNames;
groupshared uint sectorUnplaced;
groupshared uint sectorBase;
groupshared uint sectorEntry;

// Puts each sector's bricks in its slot's pages, in the order of its bits after the sectors under it, with their
// materials, and writes its entry among the slot's words after its bricks (entryAt): where it is in the world, its
// bits, its slot and first brick in the slot's pages, which of its bricks are trees' and where the names of the
// plants' bricks they are start among the slot's words, after all its own bricks; and the slot's word for its layer,
// where its entry is. The walk finds its bricks by them (voxels.slang). A sector any of whose bricks has no room is
// left empty.
//
// A column keeps entries for a band of `layers` sectors, from the lowest that holds anything up, or down from the
// highest where it holds more: each in the layer its height in sectors wraps to, so a slot's entries name the sectors
// round its own ground, however high that is. A group a layer.
[shader("compute")]
[numthreads(512, 1, 1)]
void voxelWorldSectors(uint3 group: SV_GroupID, uint index: SV_GroupIndex)
{
    WorldMake* make = push.make;
    uint job = group.y;
    if (job >= make->jobCount)
    {
        return;
    }
    if (index < 16)
    {
        sectorMask[index] = 0;
        sectorTrees[index] = 0;
    }
    if (index == 0)
    {
        sectorUnplaced = 0;
        int2 band = entryBand(make, job);
        int highest = band.y;
        sectorBase = uint(band.x);
        if (highest >= 0)
        {
            InterlockedMax(make->pool[3], uint(highest) + 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    uint sy = sectorBase + group.x;
    int3 l = int3(index & 7u, (index >> 3) & 7u, index >> 6);
    uint row = sy * 8 + uint(l.y);
    uint rows = make->tall * 8;
    uint kept = sy < make->tall ? make->slots[job * 64 * rows + row * 64 + uint(l.z * 8 + l.x)] : 0u;
    uint slot = make->jobs[job].slot;
    bool named = (kept & TREE_BRICK) != 0;
    if (kept != 0)
    {
        InterlockedOr(sectorMask[index >> 5], 1u << (index & 31u));
        if (named)
        {
            InterlockedOr(sectorTrees[index >> 5], 1u << (index & 31u));
        }
        else if (make->placed[job * make->brickRoom + kept - 1] == UNPLACED)
        {
            sectorUnplaced = 1;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (index == 0)
    {
        uint count = 0;
        uint trees = 0;
        for (uint w = 0; w < 16; w++)
        {
            count += countbits(sectorMask[w]);
            trees += countbits(sectorTrees[w]);
        }
        uint first = 0;
        uint firstName = 0;
        uint own = 0;
        for (uint s = 0; s < make->tall; s++)
        {
            uint here = make->counters[SECTOR_COUNTS + job * MOST_TALL + s];
            own += here;
            if (s < sy)
            {
                first += here;
                firstName += make->counters[TREE_COUNTS + job * MOST_TALL + s];
            }
        }
        uint room = (make->slotCounts[slot] & 0xFFFFu) * PAGE_BRICKS;
        uint names = own * NAMES_A_BRICK + firstName;
        // Its entry among the slot's words, in the page it is in.
        uint at = count > 0 ? entryAt(make, job, sectorBase, sy) : EMPTY;
        bool fits = first + count - trees <= room && (names + trees + NAMES_A_BRICK - 1u) / NAMES_A_BRICK <= room &&
            at != EMPTY && (at + ENTRY_WORDS + BRICK_WORDS - 1u) / BRICK_WORDS <= room;
        bool ranShort = make->counters[job * COUNTERS + JOB_SHORT] != 0u;
        sectorFirst = (count > 0 && sectorUnplaced == 0 && fits && !ranShort) ? (slot << 12) | first : EMPTY;
        // A sector left out for want of room within the column's caps, and those under the band of layers kept, are
        // counted: the CPU says how many, for want of a job's room for its bricks and materials, of the slot's pages,
        // and under the band.
        uint dropped = count > 0 && !ranShort && sectorFirst == EMPTY ? 1u : 0u;
        if (dropped > 0u)
        {
            InterlockedAdd(make->pool[POOL_DROPPED + (sectorUnplaced != 0u ? 3u : 4u)], 1u);
        }
        if (group.x == 0)
        {
            uint under = 0;
            for (uint s = 0; s < sectorBase; s++)
            {
                under += make->counters[SECTOR_COUNTS + job * MOST_TALL + s] + make->counters[TREE_COUNTS + job * MOST_TALL + s] > 0u ? 1u : 0u;
            }
            if (under > 0u)
            {
                InterlockedAdd(make->pool[POOL_DROPPED + 5u], under);
            }
            dropped += under;
            // Its place written as its sectors are; none while it runs short.
            make->held[slot] = ranShort ? int2(HELD_NONE) : make->jobs[job].column;
        }
        if (dropped > 0u)
        {
            InterlockedAdd(make->pool[POOL_DROPPED], dropped);
            make->pool[POOL_DROPPED + 1u] = uint(make->jobs[job].column.x);
            make->pool[POOL_DROPPED + 2u] = uint(make->jobs[job].column.y);
        }
        sectorNames = names;
        uint entry = EMPTY;
        if (sectorFirst != EMPTY)
        {
            entry = make->pages[slot * SLOT_PAGES + at / PAGE_WORDS] * PAGE_WORDS + at % PAGE_WORDS;
        }
        sectorEntry = entry;
        // The slot's word for the layer: where the sector's entry is, or nothing.
        uint w = make->window;
        make->table[(sy % make->layers) * w * w + slot] = entry;
    }
    GroupMemoryBarrierWithGroupSync();
    if (sectorEntry == EMPTY)
    {
        return;
    }
    uint* entry = make->bricks + sectorEntry;
    int2 column = make->jobs[job].column;
    bool empty = false;
    if (index == 0)
    {
        entry[0] = uint(column.x);
        entry[1] = sy;
        entry[2] = uint(column.y);
    }
    else if (index >= 3 && index < 19)
    {
        entry[index] = empty ? 0u : sectorMask[index - 3];
    }
    else if (index >= 19 && index < 27)
    {
        // Counts of the sector's own bricks before each pair of words.
        uint pair = index - 19;
        uint before = 0;
        for (uint k = 0; k < pair * 2; k++)
        {
            before += countbits(sectorMask[k] & ~sectorTrees[k]);
        }
        entry[index] = before | ((before + countbits(sectorMask[pair * 2] & ~sectorTrees[pair * 2])) << 16);
    }
    else if (index == 27)
    {
        entry[27] = sectorFirst;
    }
    else if (index >= 28 && index < 44)
    {
        entry[index] = empty ? 0u : sectorTrees[index - 28];
    }
    else if (index >= 44 && index < 52)
    {
        uint pair = index - 44;
        uint before = 0;
        for (uint k = 0; k < pair * 2; k++)
        {
            before += countbits(sectorTrees[k]);
        }
        entry[index] = before | ((before + countbits(sectorTrees[pair * 2])) << 16);
    }
    else if (index == 52)
    {
        entry[52] = sectorNames;
    }
    if (kept == 0 || empty)
    {
        return;
    }
    uint mask = named ? sectorTrees[index >> 5] : sectorMask[index >> 5] & ~sectorTrees[index >> 5];
    uint rank = countbits(mask & ((1u << (index & 31u)) - 1u));
    for (uint k = 0; k < (index >> 5); k++)
    {
        rank += countbits(named ? sectorTrees[k] : sectorMask[k] & ~sectorTrees[k]);
    }
    if (named)
    {
        // The plant's brick's name, a word among the slot's words after its own bricks.
        uint at = sectorNames + rank;
        uint logical = at / NAMES_A_BRICK;
        uint brick = make->pages[slot * SLOT_PAGES + logical / PAGE_BRICKS] * PAGE_BRICKS + logical % PAGE_BRICKS;
        make->bricks[brick * BRICK_WORDS + at % NAMES_A_BRICK] = kept & ~TREE_BRICK;
        return;
    }
    uint logical = (sectorFirst & 0xFFFu) + rank;
    uint brick = make->pages[slot * SLOT_PAGES + logical / PAGE_BRICKS] * PAGE_BRICKS + logical % PAGE_BRICKS;
    uint* from = make->loose + (job * make->brickRoom + kept - 1) * BRICK_WORDS;
    uint* to = make->bricks + brick * BRICK_WORDS;
    uint where = make->placed[job * make->brickRoom + kept - 1];
    for (uint k = 0; k < BRICK_WORDS; k++)
    {
        to[k] = k == 18 ? where : from[k];
    }
    uint materials = from[18];
    uint words = (((materials >> 20) + 3u) & ~3u) / 4u;
    uint source = (job * make->materialRoom + (materials & 0xFFFFFu)) / 4u;
    for (uint k = 0; k < words; k++)
    {
        make->materials[where / 4u + k] = make->staging[source + k];
    }
}

// ---------------------------------------------------------------- Columns kept on disk

// The words before each column's own among `kept`'s and `unkept`'s (KeptColumn in src/voxel_volume/kept.rs): how many
// in all, its place along X and Z, how many bricks, how many words of materials, its first sector, how many sectors
// and how many words of its map of bricks are set. Then its own bricks' and its trees' counts for each sector from
// the first, the set words of its map (where from the first sector's first row, and the word), its bricks and its
// materials. `kept` starts with how many of its words are used, then where each job's column starts, or EMPTY.
static const uint KEEP_HEADER = 8;
static const uint KEEP_FIRST = 1 + MAX_JOBS;

groupshared uint keepSet;
groupshared uint keepAt;
groupshared uint keepPairs;
groupshared int2 keepBand;

// Keeps each made column marked JOB_KEEP, as its job keeps it before it is placed, for the CPU to keep on disk: a group
// a job. A column with bricks left out for want of its job's room, or with no room left in `kept`, is not kept.
[shader("compute")]
[numthreads(256, 1, 1)]
void voxelWorldKeep(uint3 group: SV_GroupID, uint index: SV_GroupIndex)
{
    WorldMake* make = push.make;
    uint job = group.y;
    if (job >= make->madeCount || make->kept == nullptr)
    {
        return;
    }
    uint* counters = make->counters + job * COUNTERS;
    uint bricks = counters[0];
    bool keep = make->jobs[job].from == JOB_KEEP && counters[3] == 0u && bricks <= make->brickRoom;
    if (index == 0)
    {
        make->kept[1 + job] = EMPTY;
        keepSet = 0;
        int low = int(make->tall);
        int high = -1;
        for (uint s = 0; s < make->tall; s++)
        {
            if (make->counters[SECTOR_COUNTS + job * MOST_TALL + s] + make->counters[TREE_COUNTS + job * MOST_TALL + s] > 0u)
            {
                low = min(low, int(s));
                high = int(s);
            }
        }
        keepBand = high < 0 ? int2(0, 0) : int2(low, high - low + 1);
    }
    GroupMemoryBarrierWithGroupSync();
    if (!keep)
    {
        return;
    }
    uint rows = make->tall * 8;
    uint* slots = make->slots + job * 64 * rows;
    uint first = uint(keepBand.x) * 8 * 64;
    uint count = uint(keepBand.y) * 8 * 64;
    for (uint i = index; i < count; i += 256u)
    {
        if (slots[first + i] != 0u)
        {
            InterlockedAdd(keepSet, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    uint materials = counters[1] / 4u;
    uint sectors = uint(keepBand.y);
    uint total = KEEP_HEADER + 2 * sectors + 2 * keepSet + bricks * BRICK_WORDS + materials;
    if (index == 0)
    {
        uint at;
        InterlockedAdd(make->kept[0], total, at);
        keepAt = at + total <= make->keepRoom - KEEP_FIRST ? KEEP_FIRST + at : EMPTY;
        keepPairs = 0;
        if (keepAt != EMPTY)
        {
            uint* out = make->kept + keepAt;
            out[0] = total;
            out[1] = uint(make->jobs[job].column.x);
            out[2] = uint(make->jobs[job].column.y);
            out[3] = bricks;
            out[4] = materials;
            out[5] = uint(keepBand.x);
            out[6] = sectors;
            out[7] = keepSet;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (keepAt == EMPTY)
    {
        return;
    }
    uint* out = make->kept + keepAt + KEEP_HEADER;
    for (uint s = index; s < sectors; s += 256u)
    {
        out[s] = make->counters[SECTOR_COUNTS + job * MOST_TALL + uint(keepBand.x) + s];
        out[sectors + s] = make->counters[TREE_COUNTS + job * MOST_TALL + uint(keepBand.x) + s];
    }
    uint* pairs = out + 2 * sectors;
    for (uint i = index; i < count; i += 256u)
    {
        uint word = slots[first + i];
        if (word != 0u)
        {
            uint n;
            InterlockedAdd(keepPairs, 1u, n);
            pairs[n * 2] = i;
            pairs[n * 2 + 1] = word;
        }
    }
    uint* own = pairs + 2 * keepSet;
    uint* loose = make->loose + job * make->brickRoom * BRICK_WORDS;
    for (uint i = index; i < bricks * BRICK_WORDS; i += 256u)
    {
        own[i] = loose[i];
    }
    uint* bytes = own + bricks * BRICK_WORDS;
    uint* staging = make->staging + job * make->materialRoom / 4u;
    for (uint i = index; i < materials; i += 256u)
    {
        bytes[i] = staging[i];
    }
    GroupMemoryBarrierWithGroupSync();
    if (index == 0)
    {
        make->kept[1 + job] = keepAt;
    }
}

// How many groups put back each job's column (voxelWorldUnkeep).
static const uint UNKEEP_GROUPS = 8;

// Puts back each job after the made ones as it was kept, from `unkept` where its `from` says, in its job's room as the
// making passes would have left it, for the passes after them to place: UNKEEP_GROUPS groups a job.
[shader("compute")]
[numthreads(256, 1, 1)]
void voxelWorldUnkeep(uint3 group: SV_GroupID, uint index: SV_GroupIndex)
{
    WorldMake* make = push.make;
    uint job = group.y;
    if (job < make->madeCount || job >= make->jobCount || make->unkept == nullptr)
    {
        return;
    }
    if (make->jobs[job].from >= JOB_KEEP)
    {
        return;
    }
    uint* from = make->unkept + make->jobs[job].from;
    uint bricks = min(from[3], make->brickRoom);
    uint materials = min(from[4], make->materialRoom / 4u);
    uint low = from[5];
    uint sectors = from[6];
    uint set = from[7];
    uint* counters = make->counters + job * COUNTERS;
    uint first = group.x * 256u + index;
    uint stride = UNKEEP_GROUPS * 256u;
    if (first == 0)
    {
        counters[0] = bricks;
        counters[1] = materials * 4u;
        counters[3] = 0u;
    }
    uint* words = from + KEEP_HEADER;
    for (uint s = first; s < sectors; s += stride)
    {
        if (low + s < make->tall)
        {
            make->counters[SECTOR_COUNTS + job * MOST_TALL + low + s] = words[s];
            make->counters[TREE_COUNTS + job * MOST_TALL + low + s] = words[sectors + s];
        }
    }
    uint rows = make->tall * 8;
    uint* slots = make->slots + job * 64 * rows + low * 8 * 64;
    uint* pairs = words + 2 * sectors;
    uint room = (rows - min(low * 8, rows)) * 64;
    for (uint i = first; i < set; i += stride)
    {
        if (pairs[i * 2] < room)
        {
            slots[pairs[i * 2]] = pairs[i * 2 + 1];
        }
    }
    uint* own = pairs + 2 * set;
    uint* loose = make->loose + job * make->brickRoom * BRICK_WORDS;
    for (uint i = first; i < bricks * BRICK_WORDS; i += stride)
    {
        loose[i] = own[i];
    }
    uint* bytes = own + from[3] * BRICK_WORDS;
    uint* staging = make->staging + job * make->materialRoom / 4u;
    for (uint i = first; i < materials; i += stride)
    {
        staging[i] = bytes[i];
    }
}

// The generator run at places alone, for checking it against the CPU's: each of `candidateRoom` places, as the bits
// of its x, y and z in metres in the generator's world, read from `candidates`, and what is made there written to
// `loose`, twenty words a place: the bits of its height, warmth, wetness and rock, how far into its Volume's ground
// a cell `voxel` metres across is there (with a Volume), then what its column carries up, and last its biome.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelWorldPlaces(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    if (id.x >= make->candidateRoom)
    {
        return;
    }
    float x = asfloat(make->candidates[id.x * 3]);
    float y = asfloat(make->candidates[id.x * 3 + 1]);
    float z = asfloat(make->candidates[id.x * 3 + 2]);
    uint* out = make->loose + id.x * 20;
    // The ground's program, then with a Volume the spread program and the Volume's cells, each a round of one loop (see
    // runProgram).
    float ground[GENERATOR_SLOTS];
    for (uint s = 0; s < GENERATOR_SLOTS; s++)
    {
        ground[s] = 0.0;
    }
    uint runs = make->volumeWords == 0 ? 1u : 3u;
    [loop]
    for (uint r = 0; r < runs; r++)
    {
        uint which = r == 0u ? RUN_GROUND : r == 1u ? RUN_SPREAD : RUN_VOLUME;
        float slots[GENERATOR_SLOTS];
        runProgram(make, which, float3(x, which == RUN_VOLUME ? y : 0.0, z), out + 5, slots);
        if (which == RUN_GROUND)
        {
            ground = slots;
            uint4 outs = make->outs;
            out[0] = asuint(slots[min(outs.x, GENERATOR_SLOTS - 1)]);
            out[1] = asuint(slots[min(outs.y, GENERATOR_SLOTS - 1)]);
            out[2] = asuint(slots[min(outs.z, GENERATOR_SLOTS - 1)]);
            Generated laid;
            rockAndLaid(laysBiomes(outs.w), rockRow(outs.w, slots), laid);
            out[3] = asuint(laid.rock);
            out[4] = 0;
            // The biome the place is, where there are biomes: the one laid there, or by its climate (biomeOf).
            float height = slots[min(outs.x, GENERATOR_SLOTS - 1)];
            // Without any, their words are nowhere to be read.
            int biome = -1;
            if (make->biomes != nullptr)
            {
                biome = biomeOf(make, x, z, asfloat(out[1]), asfloat(out[2]), height - make->seaLevel, laid.laid);
            }
            out[19] = asuint(float(biome));
        }
        // What is read between columns apart is made at the place itself: exactly, as the CPU's Volume::carried makes
        // it. With no spread program, the run makes nothing and leaves its numbers 0.
        if (which == RUN_SPREAD)
        {
            for (uint c = 0; c < make->carriedCount; c++)
            {
                uint slot = make->carriedSlots[c >> 2][c & 3u];
                bool between = (slot & BETWEEN_ROW) != 0u;
                uint k = min(slot & ~BETWEEN_ROW, MOST_SPREAD - 1);
                float made = between ? slots[min(make->spreadSlots[k >> 2][k & 3u], GENERATOR_SLOTS - 1)] : ground[min(slot, GENERATOR_SLOTS - 1)];
                out[5 + c] = asuint(made);
            }
        }
        if (which == RUN_VOLUME)
        {
            out[4] = asuint(slots[min(make->densitySlot, GENERATOR_SLOTS - 1)]);
        }
    }
}

// ---------------------------------------------------------------- The horizon

// Its heights at the points of rows `firstRow` on, `rows` of them, from the generator of the last ring whose record
// `make` is, and what the colours read of the ground's climate there.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelHorizonHeights(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    VoxelHorizon* h = push.horizon;
    uint row = h->firstRow + id.y;
    if (id.x >= h->points || id.y >= h->rows || row >= h->points)
    {
        return;
    }
    float2 world = h->origin + float2(float(id.x), float(row)) * h->cell;
    float2 at = world + h->toGenerator;
    uint point = row * h->points + id.x;
    if (make->programWords == 0)
    {
        // The volume's own ground, its heights in voxels.
        int2 voxel = int2(floor((at - float2(make->atX, make->atZ)) / make->voxel));
        h->heights[point] = float(heightAt(make, voxel.x, voxel.y)) * make->voxel + make->floor + h->toWorldY;
        h->climates[point] = 128u | (128u << 8);
        h->depths[point] = 0.0;
        return;
    }
    Generated made = runGenerator(make->program, make->programWords, make->outs, make->finds, at.x, at.y);
    // Its water, where there is any: the ground cut down to the bed the CPU's rivers leave under it, which the GPU's
    // program passes through, and raised to the water's surface.
    float ground = made.height;
    float depth = 0.0;
    float2* waters = h->waters;
    if (waters != nullptr)
    {
        float2 water = waters[point];
        if (water.x > NO_RIVER_WATER * 0.5)
        {
            ground = min(ground, water.y);
            depth = max(water.x - ground, 0.0);
        }
    }
    h->heights[point] = ground + depth + h->toWorldY;
    h->depths[point] = depth;
    uint warmth = uint(clamp(made.warmth + 128.0, 0.0, 255.0));
    uint wetness = uint(clamp(made.wetness * 255.0, 0.0, 255.0));
    // The biome laid there over the rock's bit, counted from LAID_BY_CLIMATE.
    uint laid = uint(clamp(made.laid - LAID_BY_CLIMATE, 0, 0x7FFF));
    h->climates[point] = warmth | (wetness << 8) | (made.rock > 0.5 ? 1u << 16 : 0u) | (laid << 17);
}

// How many of a point's ground voxels its colour is the average of, as a brick's average colour mixes the shades a
// field of one ground has.
static const int HORIZON_SHADES = 8;

// The colour of the ground at each point, once all its heights are made: the kind of ground its height, slope and
// climate make, as a column's top is (groundAt), averaged over a few of its voxels.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelHorizonColours(uint3 id: SV_DispatchThreadID)
{
    WorldMake* make = push.make;
    VoxelHorizon* h = push.horizon;
    uint n = h->points;
    if (id.x >= n || id.y >= n)
    {
        return;
    }
    uint point = id.y * n + id.x;
    int2 p = int2(id.xy);
    float depth = h->depths[point];
    float height = h->heights[point] - depth;
    float2 slopes = float2(
        h->heights[id.y * n + uint(min(p.x + 1, int(n) - 1))] - h->heights[id.y * n + uint(max(p.x - 1, 0))],
        h->heights[uint(min(p.y + 1, int(n) - 1)) * n + id.x] - h->heights[uint(max(p.y - 1, 0)) * n + id.x]);
    // A column's slope is how many voxels its ground rises over four voxels across.
    float slope = max(abs(slopes.x), abs(slopes.y)) / (2.0 * h->cell);
    int across = int(slope * 4.0);
    float2 world = h->origin + float2(p) * h->cell;
    float2 at = world + h->toGenerator;
    int2 voxel = int2(floor((at - float2(make->atX, make->atZ)) / make->voxel));
    int up = voxelsUp(make, height - h->toWorldY);
    uint climate = h->climates[point];
    float warmth = float(climate & 255u) - 128.0;
    float wetness = float((climate >> 8) & 255u) / 255.0;
    bool rock = ((climate >> 16) & 1u) != 0;
    int laid = int(climate >> 17) + LAID_BY_CLIMATE;
    // Under water, the water's own colour by how deep it is, as its voxels' shades go.
    if (depth > HORIZON_WET)
    {
        uint shade = uint(clamp(depth / WATER_SHADE_DEPTH, 0.0, float(WATER_SHADES - 1)));
        h->colours[point] = make->palette[WATER_VOXEL + shade - 1u] & 0xffffffu;
        return;
    }
    uint top = GROUND_GRASS;
    if (make->programWords != 0)
    {
        top = groundAt(make, voxel, up, across, warmth, wetness, rock, NO_RIVER_WATER, laid);
    }
    float3 sum = 0.0;
    float count = 0.0;
    for (int k = 0; k < HORIZON_SHADES; k++)
    {
        uint m = groundVoxel(make, top, 0, int3(voxel.x + k * 3, up, voxel.y + k * 5));
        if (m != 0u)
        {
            uint c = make->palette[m - 1u];
            sum += float3(c & 255u, (c >> 8) & 255u, (c >> 16) & 255u);
            count += 1.0;
        }
    }
    uint3 c = uint3(sum / max(count, 1.0) + 0.5);
    h->colours[point] = count > 0.0 ? (c.x | (c.y << 8) | (c.z << 16)) : 0x808080u;
}

// The highest of each square of level `level` of its cells: of a cell's four points at the finest, of four squares of
// the level under it above that.
[shader("compute")]
[numthreads(64, 1, 1)]
void voxelHorizonMaxes(uint3 id: SV_DispatchThreadID)
{
    VoxelHorizon* h = push.horizon;
    uint level = push.level;
    uint tiles = (h->points - 1u) >> level;
    if (id.x >= tiles || id.y >= tiles)
    {
        return;
    }
    float highest;
    if (level == 0u)
    {
        uint n = h->points;
        uint a = id.y * n + id.x;
        highest = max(max(h->heights[a], h->heights[a + 1u]), max(h->heights[a + n], h->heights[a + n + 1u]));
    }
    else
    {
        uint under = tiles * 2u;
        float* m = h->maxes + horizonLevelAt(h, level - 1u);
        uint a = id.y * 2u * under + id.x * 2u;
        highest = max(max(m[a], m[a + 1u]), max(m[a + under], m[a + under + 1u]));
    }
    h->maxes[horizonLevelAt(h, level) + id.y * tiles + id.x] = highest;
}
