// Motion matching's search for crowds (src/crowd_search.rs): every character's query of the frame against every
// frame of the clips its Motion Set's database moves with, in one dispatch. Each thread takes one query and one of
// its database's runs, a clip's frames, and writes the least distance from the query to any of them: how well that
// clip matches, as the CPU's search finds it (MotionDatabase::search). A run that does not move is left at the
// largest float, as the CPU leaves it out. push.textures: the job's address, then the costs'; push.size.x: how many
// thread groups there are, in rows of 65535.

#include "common.slang"

static const uint MOTION_FEATURES = 10;

struct MotionRun
{
    // Its first frame among all the databases' frames, and how many it has.
    uint start;
    uint frames;
    // Nonzero for a loop a Motion Matcher may walk with.
    uint moves;
    uint pad;
};

struct MotionQuery
{
    float features[MOTION_FEATURES];
    // Its database's first run among all the databases' runs, and how many it has.
    uint firstRun;
    uint runs;
};

struct MotionJob
{
    float* features;
    MotionRun* runs;
    MotionQuery* queries;
    uint count;
    // Costs a query has room for: the most runs of any database searched.
    uint stride;
};

MotionJob* motionJob()
{
    return (MotionJob*)(uint64_t(push.textures.x) | (uint64_t(push.textures.y) << 32));
}

float* motionCosts()
{
    return (float*)(uint64_t(push.textures.z) | (uint64_t(push.textures.w) << 32));
}

[shader("compute")]
[numthreads(64, 1, 1)]
void crowdSearchMain(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    MotionJob* job = motionJob();
    uint index = (group.y * 65535 + group.x) * 64 + thread.x;
    if (index >= job.count * job.stride)
    {
        return;
    }
    uint asked = index / job.stride;
    uint at = index - asked * job.stride;
    MotionQuery query = job.queries[asked];
    if (at >= query.runs)
    {
        return;
    }
    MotionRun run = job.runs[query.firstRun + at];
    float best = 3.402823466e+38;
    if (run.moves != 0)
    {
        for (uint frame = 0; frame < run.frames; frame++)
        {
            float* features = job.features + (run.start + frame) * MOTION_FEATURES;
            float distance = 0.0;
            for (uint d = 0; d < MOTION_FEATURES; d++)
            {
                float gap = features[d] - query.features[d];
                distance += gap * gap;
            }
            best = min(best, distance);
        }
    }
    motionCosts()[index] = best;
}
