#pragma once

// The ground past an endless Voxel Volume's last ring (src/voxel_volume/horizon.rs): its height at points a cell apart
// on a square round the camera, made by the volume's generator (voxelHorizonHeights in voxel_world.slang), and drawn
// where a view's ray leaves the rings without meeting a voxel (voxelHorizonTrace in voxels.slang).
//
// - `heights`: the ground's height in the world at each point, `points` a row;
// - `maxes`: the highest of each square of cells, for every level from a cell to the whole square, each level's squares
//   twice as wide as the last's, the finest first; a ray steps over a whole square it passes over;
// - `colours`: the colour of the ground at each point, sRGB in the low three bytes, as a palette's are;
// - `climates`: the warmth, wetness and rock at each point as a column keeps them, for the colours;
// - `depths`: how deep water stands over the ground at each point, in metres, its surface the height there; 0 where
//   there is none;
// - `waters`: while it is made, the water at each point as the CPU works it out (src/voxel_volume/horizon.rs): how high
//   it stands and the ground under it, in metres of the generator's world; none where its generator has no water.
struct VoxelHorizon
{
    // Where point (0, 0) is, along x and z, how far apart the points are, and how many a side.
    float2 origin;
    float cell;
    uint points;
    // The middle of the square the rings draw, and how far it reaches each way: the horizon starts at its edge.
    float2 middle;
    float inside;
    uint levels;
    // What a place in the world takes to be the generator's, along x and z, and a height of the generator's to be the
    // world's.
    float2 toGenerator;
    float toWorldY;
    // The rows made by one making pass: the first, and how many.
    uint firstRow;
    uint rows;
    uint spare;
    float* heights;
    float* maxes;
    uint* colours;
    uint* climates;
    float* depths;
    float2* waters;
};

// How deep water stands where the horizon takes it to be water, in metres: shallower, the ground shows.
static const float HORIZON_WET = 0.05;

// Where level `level` of a horizon's highest squares starts among its `maxes`: each level holds as many squares as
// the last a quarter of.
uint horizonLevelAt(VoxelHorizon* h, uint level)
{
    uint tiles = h->points - 1u;
    uint at = 0u;
    for (uint k = 0u; k < level; k++)
    {
        at += (tiles >> k) * (tiles >> k);
    }
    return at;
}
