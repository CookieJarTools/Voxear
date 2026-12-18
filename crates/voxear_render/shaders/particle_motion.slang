// What the particles' drawing (particle_shared.slang) and their simulation
// (particle_sim.slang) share, none of it reading the frame: a system's
// flags and shapes, a particle's random numbers, curves and gradients, where
// a particle sets out from and where it has flown to.

#pragma once
#include "common.slang"

// A system's flags (particles::LOOPING and the rest).
static const uint PARTICLES_LOOPING = 1;
static const uint PARTICLES_ADDITIVE = 2;
static const uint PARTICLES_LIT = 4;
// Simulated (src/particle_sim.rs): its particles are kept in the pool, in the world rather than in its Obj's own
// space with PARTICLES_WORLD; and, for the pass that steps them, PARTICLES_FRESH when its room holds none of its
// own yet.
static const uint PARTICLES_SIMULATED = 8;
static const uint PARTICLES_WORLD = 16;
static const uint PARTICLES_FRESH = 32;
// Its particles meet what the main view sees, by its depth.
static const uint PARTICLES_COLLIDE = 64;
// Each particle plays through its texture's pictures over its life, rather than keeping one of them.
static const uint PARTICLES_ANIMATE = 128;
// Lit from six sides: its texture and its light map say how bright each pixel is lit from the right, the top and
// behind, and from the left, below and in front.
static const uint PARTICLES_SIX_WAY = 256;
// Each particle draws a tail along the way it has come, from the points the simulation keeps of it; or they are
// joined in one ribbon in the order they were sent out, which reaches on to its Obj while it is sending them
// (PARTICLES_RIBBON_FED).
static const uint PARTICLES_TRAILS = 512;
static const uint PARTICLES_RIBBON = 1024;
static const uint PARTICLES_RIBBON_FED = 2048;
// Each particle is drawn as a mesh, tumbling, rather than as a flat picture.
static const uint PARTICLES_MESH = 4096;
// Its particles' strikes on what they meet are written out for the CPU, for scripts to hear of.
static const uint PARTICLES_HITS = 8192;
// Its particles are not drawn under anything that stops rain (underCover): rain and snow end on a roof.
static const uint PARTICLES_SHELTERED = 16384;
// Its particles' pictures start upright, turned only by their Spin.
static const uint PARTICLES_UPRIGHT = 32768;
static const uint PARTICLES_DISTORTS = 65536;
// Six-way lighting's heat: its light map's alpha is a temperature, glowing through its system's Emission ramp.
static const uint PARTICLES_HEAT = 131072;
// Its particles drawn in the order the view's order list keeps for it, the farthest first.
static const uint PARTICLES_SORTED = 262144;
// Its particles meet the ground and the colliders round it, in view or not (meetGround in particle_sim.slang); or
// the scene's triangles, by a ray along each one's way (particle_rays.slang).
static const uint PARTICLES_COLLIDE_GROUND = 1u << 19;
static const uint PARTICLES_COLLIDE_RAYS = 1u << 20;
// What happens to a particle that its system's sub-emitter sends out more where it happens (ParticleEvent in
// src/particles.rs).
static const uint PARTICLE_EVENT_BIRTH = 1;
static const uint PARTICLE_EVENT_DEATH = 2;
static const uint PARTICLE_EVENT_HIT = 3;
// Its particles thicken the fog volume rather than being drawn (particles.slang's fogMain).
static const uint PARTICLES_FOG = 1u << 21;
// Its texture laid along its ribbon (particles.slang's ribbonVertex): once from its Obj to its oldest end, or once
// between each particle and the next.
static const uint PARTICLES_RIBBON_STRETCH = 1u << 22;
static const uint PARTICLES_RIBBON_TILE = 1u << 23;
// How fast a simulated mesh particle must be going, in metres a second, to tumble at its system's full Spin: slower,
// it turns less, and at rest not at all. How far it has turned is kept in the low half of its number
// (PARTICLE_TURNED), in 65536ths of a turn, which leaves the high half to pick its random numbers.
static const float PARTICLE_TUMBLE_SPEED = 1.0;
static const uint PARTICLE_TURNED = 0xFFFFu;

// How much of its system's Spin a mesh particle going at `velocity` turns with.
float particleTumbling(float3 velocity)
{
    return saturate(length(velocity) / PARTICLE_TUMBLE_SPEED);
}

// Its shapes, as particles::EmitShape.
static const uint EMIT_POINT = 0;
static const uint EMIT_SPHERE = 1;
static const uint EMIT_CONE = 2;
static const uint EMIT_BOX = 3;

// Gravity, in metres a second squared.
static const float PARTICLE_GRAVITY = 9.81;

// A well-mixed number from `v` (PCG).
uint particleHash(uint v)
{
    uint state = v * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// The next of a particle's random numbers, from 0 to 1.
// Asks for `system`'s sub-emitter to send out its particles at `at`, in the world, when `event` is the one it sends
// them out on: written for the spawn pass, as many as there is room for a frame; the rest are not sent out.
void particleSendSub(ParticleSystem* system, uint event, float3 at, float3 velocity)
{
    if (system->subOn != event || event == 0 || system->subCount == 0)
    {
        return;
    }
    ParticleSim* sim = buffers()->particleSim;
    uint written;
    InterlockedAdd(buffers()->particleCounters[3], 1u, written);
    if (written < sim->spawnRoom)
    {
        ParticleSpawn spawn = { at, system->subSystem, velocity * system->subInherit, system->subCount };
        sim->spawns[written] = spawn;
    }
}

float particleRandom(inout uint h)
{
    h = particleHash(h);
    return float(h) / 4294967296.0;
}

// A direction picked evenly from every way.
float3 anyWay(inout uint h)
{
    float z = particleRandom(h) * 2.0 - 1.0;
    float turn = particleRandom(h) * 2.0 * PI;
    float across = sqrt(max(1.0 - z * z, 0.0));
    return float3(across * cos(turn), z, across * sin(turn));
}

// Key `i` of a curve kept two keys to a row: where, then what.
float2 curveKey(float4 rows[4], uint i)
{
    float4 row = rows[i / 2];
    return i % 2 == 0 ? row.xy : row.zw;
}

// A curve's value at `t`, straight between its `count` keys and flat past
// them (voxear_core::curve::Curve::at).
float curveAt(float4 rows[4], uint count, float t)
{
    float2 last = curveKey(rows, 0);
    if (t <= last.x)
    {
        return last.y;
    }
    for (uint i = 1; i < count; i++)
    {
        float2 next = curveKey(rows, i);
        if (t <= next.x)
        {
            return lerp(last.y, next.y, next.x > last.x ? (t - last.x) / (next.x - last.x) : 1.0);
        }
        last = next;
    }
    return last.y;
}

// What a curve adds up to from 0 to `t`, the area under it
// (voxear_core::curve::Curve::sum_to).
float curveSum(float4 rows[4], uint count, float t)
{
    t = saturate(t);
    float2 first = curveKey(rows, 0);
    float total = first.y * min(first.x, t);
    float2 last = first;
    for (uint i = 1; i < count; i++)
    {
        float2 next = curveKey(rows, i);
        if (t <= last.x)
        {
            break;
        }
        float end = min(t, next.x);
        float atEnd = next.x > last.x ? lerp(last.y, next.y, (end - last.x) / (next.x - last.x)) : next.y;
        total += (last.y + atEnd) * 0.5 * (end - last.x);
        last = next;
    }
    return total + last.y * max(t - last.x, 0.0);
}

// A gradient's colour at `t` (voxear_core::curve::Gradient::at).
float3 gradientAt(float4 rows[8], uint count, float t)
{
    float4 last = rows[0];
    if (t <= last.x)
    {
        return last.yzw;
    }
    for (uint i = 1; i < count; i++)
    {
        float4 next = rows[i];
        if (t <= next.x)
        {
            return lerp(last.yzw, next.yzw, next.x > last.x ? (t - last.x) / (next.x - last.x) : 1.0);
        }
        last = next;
    }
    return last.yzw;
}

// Where a particle that set out from `start` at `velocity` is `age`
// seconds into a life of `life`, slowed by the air `drag` each second and
// pulled by `pull`: x = x0 + v0 (1 - e^-kt) / k + g (t / k - (1 - e^-kt) / k^2).
// Its speed over life, when it has keys, scales how far it has flown, added
// up along the way, and slowed by the air as much on average.
float3 particleFlown(float3 pull, float drag, float4 speedCurve[4], uint speedKeys, float3 start, float3 velocity, float age, float life)
{
    float k = drag;
    float slowed = k > 1e-4 ? (1.0 - exp(-k * age)) / k : age;
    float flown = slowed;
    if (speedKeys > 0)
    {
        flown = curveSum(speedCurve, speedKeys, age / life) * life * (age > 1e-5 ? slowed / age : 1.0);
    }
    float3 fallen = k > 1e-4 ? pull * (age - slowed) / k : pull * (0.5 * age * age);
    return start + velocity * flown + fallen;
}

// How fast such a particle goes by then, before its speed over life: v0 e^-kt + g (1 - e^-kt) / k.
float3 particleSpeedAfter(float3 pull, float drag, float3 velocity, float age)
{
    float kept = exp(-drag * age);
    return velocity * kept + (drag > 1e-4 ? pull * (1.0 - kept) / drag : pull * age);
}

// The same for a particle of `system`, pulled down as hard as its gravity says.
float3 particleFlight(ParticleSystem system, float3 start, float3 velocity, float age, float life)
{
    float3 pull = float3(0.0, -PARTICLE_GRAVITY * system.gravity, 0.0);
    return particleFlown(pull, system.drag, system.speedCurve, system.curveCounts.z, start, velocity, age, life);
}

// Where a particle sets out from in its Obj's own space, and which way,
// from a shape of `radius`, `angle` and `boxSize`, taking its random
// numbers from `h`.
void particleSetOut(uint shape, float radius, float angle, float3 boxSize, inout uint h, out float3 from, out float3 way)
{
    from = 0.0;
    way = float3(0.0, 1.0, 0.0);
    if (shape == EMIT_POINT)
    {
        way = anyWay(h);
    }
    else if (shape == EMIT_SPHERE)
    {
        way = anyWay(h);
        from = way * radius * pow(particleRandom(h), 1.0 / 3.0);
    }
    else if (shape == EMIT_CONE)
    {
        float tilt = acos(lerp(1.0, cos(angle), particleRandom(h)));
        float turn = particleRandom(h) * 2.0 * PI;
        way = float3(sin(tilt) * cos(turn), cos(tilt), sin(tilt) * sin(turn));
        float reach = radius * sqrt(particleRandom(h));
        float around = particleRandom(h) * 2.0 * PI;
        from = float3(cos(around), 0.0, sin(around)) * reach;
    }
    else
    {
        from = (float3(particleRandom(h), particleRandom(h), particleRandom(h)) - 0.5) * boxSize;
    }
}
