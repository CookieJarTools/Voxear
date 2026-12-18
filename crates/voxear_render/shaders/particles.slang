// Particles (src/particles.rs): each Particle System drawn as a quad a
// particle, facing the camera, every particle worked out where it is drawn
// from its system's settings, its slot and how long the system has been
// going. A slot's particle sets out again once its last has died, as many
// slots as the system ever has alive. Soft round dots, faded before what
// they meet, lit as smoke is or glowing as sparks do. A simulated system's
// particles are read from the pool instead (src/particle_sim.rs), and drawn
// the same.
//
// A system's particles may leave trails, drawn here too with the same
// pixels: a tail each, a strip along the points the simulation keeps of the
// way each has come (trailVertex); or one ribbon through them all in the
// order they were sent out (ribbonVertex). And a system may draw each
// particle as a mesh, tumbling, lit as any surface is and hiding what is
// behind it (particleMeshVertex, particleMeshFragment).

#include "particle_shared.slang"
#include "distortion_shapes.slang"
#include "far_lights.slang"

// A particle as it is now: where in the world and how fast it goes, how old
// it is in seconds and as a share of its life, and its random numbers.
struct ParticleNow
{
    float3 at;
    float3 going;
    float age;
    float aged;
    uint h;
    // For one drawn as a mesh, how far it has tumbled, in radians, and how fast it is tumbling, in radians a second.
    float turned;
    float turning;
};

// The simulated particle drawn `drawn`th of its system, the oldest first, as the pool has it (particle_sim.slang):
// false when its place holds none.
bool particleKept(ParticleSystem system, uint drawn, out ParticleNow now)
{
    Particle particle = buffers()->particles[system.poolFirst + (system.head + drawn) % system.capacity];
    bool inWorld = (system.flags & PARTICLES_WORLD) != 0;
    now.at = inWorld ? particle.position : transform(system.model, float4(particle.position, 1.0)).xyz;
    now.going = inWorld ? particle.velocity : transform(system.model, float4(particle.velocity, 0.0)).xyz;
    now.age = particle.age;
    now.aged = particle.age / max(particle.life, 1e-6);
    // A mesh particle's number keeps how far it has tumbled in its low half (particle_sim.slang).
    bool meshes = (system.flags & PARTICLES_MESH) != 0;
    now.h = particleHash(meshes ? particle.seed & ~PARTICLE_TURNED : particle.seed);
    now.turned = float(particle.seed & PARTICLE_TURNED) * (2.0 * PI / 65536.0);
    now.turning = abs(system.spin) * particleTumbling(particle.velocity);
    return particle.life > 0.0 && particle.age < particle.life;
}

// The particle in place `slot` of a system: read from the pool for a simulated one, in the order they were sent
// out, so the newest are drawn over the oldest; otherwise worked out from its age. False when the place has none.
bool particleNow(ParticleSystem system, uint slot, out ParticleNow now)
{
    if ((system.flags & PARTICLES_SIMULATED) != 0)
    {
        return particleKept(system, slot, now);
    }
    now.at = 0.0;
    now.going = 0.0;
    now.age = 0.0;
    now.aged = 0.0;
    now.h = 0;
    now.turned = 0.0;
    now.turning = 0.0;
    float spawn;
    uint round;
    if (!particleSpawn(system, slot, spawn, round))
    {
        return false;
    }
    uint h = particleHash(system.seed ^ particleHash(slot ^ particleHash(round * 7919u + 17u)));
    float life = lerp(system.lifetime.x, system.lifetime.y, particleRandom(h));
    float age = system.time - spawn;
    if (age > life)
    {
        return false;
    }
    // Where it set out from, and which way, in its Obj's own space.
    float3 from;
    float3 way;
    particleSetOut(system.shape, system.radius, system.angle, system.boxSize, h, from, way);
    float speed = lerp(system.speed.x, system.speed.y, particleRandom(h));
    float3 start = transform(system.model, float4(from, 1.0)).xyz;
    float3 velocity = transform(system.model, float4(way * speed, 0.0)).xyz;
    now.at = particleFlight(system, start, velocity, age, life);
    now.going = particleSpeedAfter(float3(0.0, -PARTICLE_GRAVITY * system.gravity, 0.0), system.drag, velocity, age);
    now.age = age;
    now.aged = age / life;
    now.h = h;
    // Worked out from its age alone, it tumbles all its life.
    now.turned = abs(system.spin) * age;
    now.turning = abs(system.spin);
    return true;
}

[shader("vertex")]
ParticleOut particleVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    float2 corner = PARTICLE_CORNERS[vertexId % 6];
    uint slot = vertexId / 6;
    slot = (system.flags & PARTICLES_SORTED) != 0 ? buffers()->particleOrder[system.sortFirst + slot] : slot;
    ParticleNow now;
    if (!particleNow(system, slot, now))
    {
        return particleNone(system, corner);
    }
    if ((system.flags & PARTICLES_SHELTERED) != 0 && underCover(now.at))
    {
        // Under a roof: it ended on it.
        return particleNone(system, corner);
    }
    return particlePlaceGoing(frame, system, now.at, now.going, now.age, now.aged, corner, now.h, 1.0);
}

// Sorting (src/particles.rs's sorts): a system whose blending needs it has its particles drawn the farthest
// first, in the order this works out each frame, a workgroup a system. Each particle's distance along the view is
// put beside its place, and the two sorted together in the workgroup's memory, nearest last; one with none out,
// or none in its place, goes first, as it draws nothing. `push.source` is the system, `push.level` how many places
// it has, no more than PARTICLE_MOST_SORTED.
static const uint PARTICLE_MOST_SORTED = 2048;
static const uint PARTICLE_SORTERS = 1024;
groupshared float sortKeys[PARTICLE_MOST_SORTED];
groupshared uint sortSlots[PARTICLE_MOST_SORTED];

[shader("compute")]
[numthreads(PARTICLE_SORTERS, 1, 1)]
void sortMain(uint3 id : SV_GroupThreadID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    uint count = min(push.level, PARTICLE_MOST_SORTED);
    uint n = 2;
    while (n < count)
    {
        n <<= 1;
    }
    for (uint i = id.x; i < n; i += PARTICLE_SORTERS)
    {
        ParticleNow now;
        float key = i < count ? -1e30 : 1e30;
        if (i < count && particleNow(system, i, now))
        {
            key = -dot(now.at - frame->cameraPosition, frame->cameraForward);
        }
        sortKeys[i] = key;
        sortSlots[i] = i;
    }
    // A bitonic sort: runs of k sorted each way, merged into runs of 2k, until one run of all n.
    for (uint k = 2; k <= n; k <<= 1)
    {
        for (uint j = k >> 1; j > 0; j >>= 1)
        {
            GroupMemoryBarrierWithGroupSync();
            for (uint i = id.x; i < n; i += PARTICLE_SORTERS)
            {
                uint other = i ^ j;
                bool rising = (i & k) == 0;
                if (other > i && (sortKeys[i] > sortKeys[other]) == rising)
                {
                    float key = sortKeys[i];
                    sortKeys[i] = sortKeys[other];
                    sortKeys[other] = key;
                    uint slot = sortSlots[i];
                    sortSlots[i] = sortSlots[other];
                    sortSlots[other] = slot;
                }
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    for (uint i = id.x; i < count; i += PARTICLE_SORTERS)
    {
        buffers()->particleOrder[system.sortFirst + i] = sortSlots[i];
    }
}

// Fog particles (src/particles.rs's record_fog): a system whose particles thicken the fog volume rather than being
// drawn, so they are lit as the fog is, the sun's shafts and lamps through them. Each particle is a ball of its
// width, thickest at its middle and thinning smoothly to its edge, as thick as its opacity, tinted by its colour.
// A workgroup a particle adds it, in whole numbers, to each froxel whose middle it reaches (particleFog's four
// words a froxel: thickness, then red, green and blue each times it); volumeScatterFragment reads them back.
// `push.source` is the system. A particle reaching more froxels than PARTICLE_FOG_MOST each way is stepped over
// that many, each standing for the ones round it.
static const int PARTICLE_FOG_MOST = 24;
static const int PARTICLE_FOG_SLICES = 12;
// How thick a particle of opacity 1 is at its middle, a metre in: about what lets a third of the light through.
static const float PARTICLE_FOG_THICK = 1.2;

[shader("compute")]
[numthreads(64, 1, 1)]
void fogMain(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    ParticleNow now;
    if (!particleNow(system, group.x, now))
    {
        return;
    }
    float4 color = particleColorAt(system, now.aged);
    float radius = particleWide(system, now.aged, now.h) * 0.5;
    float thick = color.a * system.intensity * PARTICLE_FOG_THICK;
    if (radius <= 0.0 || thick <= 0.0)
    {
        return;
    }
    // The froxels round it: its box's corners on screen, and the slices its depth spans.
    float far = frame->post.fogVolumeFar;
    float depth = dot(now.at - frame->cameraPosition, frame->cameraForward);
    if (depth + radius < frame->near || depth - radius > far)
    {
        return;
    }
    float2 low = 1.0;
    float2 high = 0.0;
    for (uint corner = 0; corner < 8; corner++)
    {
        float3 offset = float3((corner & 1) != 0 ? 1.0 : -1.0, (corner & 2) != 0 ? 1.0 : -1.0, (corner & 4) != 0 ? 1.0 : -1.0) * radius;
        float4 clip = transform(frame->viewProj, float4(now.at + offset, 1.0));
        // A corner behind the camera: it may reach anywhere on screen.
        float2 uv = clip.xy / max(clip.w, 1e-4) * 0.5 + 0.5;
        low = min(low, clip.w > 1e-4 ? uv : float2(0.0));
        high = max(high, clip.w > 1e-4 ? uv : float2(1.0));
    }
    int2 size = int2(VOLUME_WIDTH, VOLUME_HEIGHT);
    int2 first = clamp(int2(floor(saturate(low) * float2(size))), 0, size - 1);
    int2 last = clamp(int2(floor(saturate(high) * float2(size))), 0, size - 1);
    int nearSlice = clamp(int(floor(volumeSliceAt(max(depth - radius, frame->near), far))), 0, int(VOLUME_SLICES) - 1);
    int farSlice = clamp(int(floor(volumeSliceAt(depth + radius, far))), 0, int(VOLUME_SLICES) - 1);
    int3 count = int3(last - first + 1, farSlice - nearSlice + 1);
    int3 step = max(int3(1), (count + int3(PARTICLE_FOG_MOST, PARTICLE_FOG_MOST, PARTICLE_FOG_SLICES) - 1)
        / int3(PARTICLE_FOG_MOST, PARTICLE_FOG_MOST, PARTICLE_FOG_SLICES));
    int3 stepped = (count + step - 1) / step;
    uint all = uint(stepped.x * stepped.y * stepped.z);
    for (uint i = thread.x; i < all; i += 64)
    {
        int3 cell = int3(i % uint(stepped.x), (i / uint(stepped.x)) % uint(stepped.y), i / uint(stepped.x * stepped.y));
        int3 froxel = int3(first, nearSlice) + cell * step;
        float2 uv = (float2(froxel.xy) + 0.5) / float2(size);
        float3 middle = atViewDepth(frame, uv, max(volumeSliceDepth(float(froxel.z) + 0.5, far), frame->near));
        float reach = saturate(1.0 - length(middle - now.at) / radius);
        float added = thick * reach * reach * (3.0 - 2.0 * reach);
        if (added <= 1e-4)
        {
            continue;
        }
        // Stepped over: each stands for the froxels it was stepped over.
        for (int z = 0; z < step.z; z++)
        {
            for (int y = 0; y < step.y; y++)
            {
                for (int x = 0; x < step.x; x++)
                {
                    int3 at = froxel + int3(x, y, z);
                    if (any(at.xy > last) || at.z > farSlice)
                    {
                        continue;
                    }
                    uint index = ((uint(at.z) * uint(size.y) + uint(at.y)) * uint(size.x) + uint(at.x)) * 4;
                    InterlockedAdd(buffers()->particleFog[index], uint(added * PARTICLE_FOG_SCALE));
                    InterlockedAdd(buffers()->particleFog[index + 1], uint(added * color.r * PARTICLE_FOG_SCALE));
                    InterlockedAdd(buffers()->particleFog[index + 2], uint(added * color.g * PARTICLE_FOG_SCALE));
                    InterlockedAdd(buffers()->particleFog[index + 3], uint(added * color.b * PARTICLE_FOG_SCALE));
                }
            }
        }
    }
}

// Flat particles for TAA (src/particles.rs's record_motion): a thread for each of the `push.maxDraws` places of
// system `push.source`. One with a particle marks the tiles of the view it crossed since last frame, out to its edge
// and at least a tile round, as much as it moved: nothing under PARTICLE_MOTION_FROM pixels, all of 255 from
// PARTICLE_MOTION_FULL. The step has moved it already, so last frame it was where its speed puts it a frame back.
// Each mark keeps the most of any particle's.
static const float PARTICLE_MOTION_FROM = 1.5;
static const float PARTICLE_MOTION_FULL = 8.0;
// The most points along its way a particle marks, and tiles round each, each way.
static const uint PARTICLE_MOTION_STEPS = 24;
static const int PARTICLE_MOTION_REACH = 3;

[shader("compute")]
[numthreads(64, 1, 1)]
void motionMain(uint3 id : SV_DispatchThreadID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    ParticleNow now;
    if (id.x >= push.maxDraws || !particleNow(system, id.x, now))
    {
        return;
    }
    float2 size = float2(frame->viewport);
    float4 here = transform(frame->viewProj, float4(now.at, 1.0));
    float4 before = transform(frame->prevViewProj, float4(now.at - now.going * frame->deltaTime, 1.0));
    if (here.w <= frame->near || before.w <= frame->near)
    {
        return;
    }
    float2 to = (here.xy / here.w * 0.5 + 0.5) * size;
    float2 from = (before.xy / before.w * 0.5 + 0.5) * size;
    float moved = length(to - from);
    if (moved < PARTICLE_MOTION_FROM)
    {
        return;
    }
    uint mark = uint(saturate((moved - PARTICLE_MOTION_FROM) / (PARTICLE_MOTION_FULL - PARTICLE_MOTION_FROM)) * 255.0);
    // How far its edge reaches on screen, in tiles, past its middle.
    float3 right = normalizeOr(cross(float3(0.0, 1.0, 0.0), frame->cameraForward), float3(1.0, 0.0, 0.0));
    float radius = particleWide(system, now.aged, now.h) * 0.5 * max(system.trailWidth, 1.0);
    float4 edge = transform(frame->viewProj, float4(now.at + right * radius, 1.0));
    float pixels = length((edge.xy / max(edge.w, 1e-4) * 0.5 + 0.5) * size - to);
    // Points along its way a reach apart, so the tiles round each meet.
    int reach = clamp(int(ceil(pixels / float(PARTICLE_MOTION_TILE))), 1, PARTICLE_MOTION_REACH);
    uint steps = min(uint(ceil(moved / float(PARTICLE_MOTION_TILE * reach))), PARTICLE_MOTION_STEPS);
    for (uint n = 0; n <= steps; n++)
    {
        int2 tile = int2(lerp(from, to, float(n) / float(steps)) / float(PARTICLE_MOTION_TILE));
        for (int y = -reach; y <= reach; y++)
        {
            for (int x = -reach; x <= reach; x++)
            {
                uint at = particleMotionTile(frame, (tile + int2(x, y)) * int(PARTICLE_MOTION_TILE));
                // Read first: most tiles a spark crosses another has marked as much, and needs no atomic.
                if (at < PARTICLE_MOTION_TILES && buffers()->particleMotion[at] < mark)
                {
                    InterlockedMax(buffers()->particleMotion[at], mark);
                }
            }
        }
    }
}

// How narrow a trail is drawn at the least, in pixels from its middle to its edge: one thinner than this fades
// instead, as a line thinner than a pixel or two breaks up into dots as it moves.
static const float TRAIL_LEAST = 1.25;

// A corner of a trail: `here` on its way, which runs along `way` there, `wide` across, on the side `side` of it
// (-1 or 1), showing `fade` of the opacity of its particle, which is `point.age` old. Coloured and lit as the
// particle is, there; drawn without its picture, soft at its edges, turned to face the camera along its length; or,
// `along` 0 or more, with its picture laid along it, `along` pictures from its start here.
ParticleOut trailPlace(Frame* frame, ParticleSystem system, float3 here, float3 way, float wide, float side, float fade, ParticleNow point, float along = -1.0)
{
    ParticleSystem plain = system;
    if (along < 0.0)
    {
        plain.texture = NO_TEXTURE;
    }
    plain.stretch = 0.0;
    plain.flags &= ~(PARTICLES_SIX_WAY | PARTICLES_HEAT);
    uint h = point.h;
    ParticleOut output = particlePlaceGoing(frame, plain, here, 0.0, point.age, point.aged, float2(side, 0.0), h, 1.0);
    float3 across = normalizeOr(cross(way, isOrthographic(frame) ? -frame->cameraForward : frame->cameraPosition - here), 0.0);
    float4 middle = transform(frame->viewProj, float4(here, 1.0));
    float4 clip = transform(frame->viewProj, float4(here + across * (side * wide * 0.5), 1.0));
    // Where a metre out on that side is on screen: which way its edge lies, and how many pixels a metre is there.
    float4 metreOut = transform(frame->viewProj, float4(here + across * side, 1.0));
    if (clipViewDepth(frame, middle) > frame->near && clipViewDepth(frame, metreOut) > frame->near && dot(across, across) > 0.0)
    {
        float2 metre = (metreOut.xy / metreOut.w - middle.xy / middle.w) * 0.5 * float2(frame->viewport);
        float pixels = length(metre);
        float half = pixels * wide * 0.5;
        if (half < TRAIL_LEAST && pixels > 1e-4)
        {
            // Its edge moved out to the least, and as much less of it shown.
            float2 edge = middle.xy / middle.w + metre / pixels * (TRAIL_LEAST * 2.0) / float2(frame->viewport);
            clip = float4(edge * middle.w, middle.z, middle.w);
            fade *= half / TRAIL_LEAST;
        }
    }
    output.position = clip;
    output.depth = clipViewDepth(frame, clip);
    output.fade = output.color.a * fade;
    output.color.a = 1.0;
    if (along >= 0.0 && output.texture != NO_TEXTURE)
    {
        output.corner.y = along;
        output.along = 1;
    }
    return output;
}

// Point `n` of the tail of the particle in place `slot` of its system's room, from its head back: where the
// particle is, at `head`, then where each tick found it, the newest first, and last the oldest kept, drawn in
// toward the one after it as the tick goes by, so the tail's end slides rather than jumps. In the world.
float3 tailPoint(ParticleSystem system, uint slot, float3 head, uint n)
{
    if (n == 0)
    {
        return head;
    }
    uint first = (system.poolFirst + system.capacity) * 3 + slot * PARTICLE_TRAIL_POINTS;
    uint newest = system.trailTick + PARTICLE_TRAIL_POINTS * 2;
    uint back = min(n, PARTICLE_TRAIL_POINTS) - 1;
    float3 point = buffers()->particleTrails[first + (newest - back) % PARTICLE_TRAIL_POINTS];
    if (n >= PARTICLE_TRAIL_POINTS)
    {
        point = lerp(point, buffers()->particleTrails[first + (newest - back + 1) % PARTICLE_TRAIL_POINTS], system.trailPart);
    }
    return (system.flags & PARTICLES_WORLD) != 0 ? point : transform(system.model, float4(point, 1.0)).xyz;
}

// The tails of a system whose particles draw them (PARTICLES_TRAILS): for each particle a strip of
// PARTICLE_TRAIL_POINTS pieces from where it is back along the way it has come, narrowing and fading to nothing.
[shader("vertex")]
ParticleOut trailVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    uint each = PARTICLE_TRAIL_POINTS * 6;
    uint drawn = vertexId / each;
    uint within = vertexId % each;
    float2 corner = PARTICLE_CORNERS[within % 6];
    ParticleNow now;
    if (!particleKept(system, drawn, now))
    {
        return particleNone(system, corner);
    }
    uint slot = (system.head + drawn) % system.capacity;
    uint n = within / 6 + (corner.y > 0.0 ? 1 : 0);
    float3 here = tailPoint(system, slot, now.at, n);
    float3 ahead = tailPoint(system, slot, now.at, n == 0 ? 0 : n - 1);
    float3 behind = tailPoint(system, slot, now.at, min(n + 1, PARTICLE_TRAIL_POINTS));
    // How far along the tail, from its head to its end.
    float along = n == 0 ? 0.0 : n >= PARTICLE_TRAIL_POINTS ? 1.0 : (system.trailPart + float(n - 1)) / float(PARTICLE_TRAIL_POINTS - 1);
    float wide = particleWide(system, now.aged, now.h) * system.trailWidth * (1.0 - along);
    return trailPlace(frame, system, here, ahead - behind, wide, corner.x, 1.0 - along, now);
}

// Point `n` of a system's ribbon: the particle drawn `n`th, the oldest first; and after the newest, the system's
// Obj itself while it is still sending particles out, so the ribbon reaches all the way to it. False where there
// is none.
bool ribbonPoint(ParticleSystem system, uint n, out ParticleNow point)
{
    if (n < system.capacity)
    {
        return particleKept(system, n, point);
    }
    point.at = system.model.c3.xyz;
    point.going = 0.0;
    point.age = 0.0;
    point.aged = 0.0;
    point.turned = 0.0;
    point.turning = 0.0;
    point.h = particleHash(system.seed);
    return n == system.capacity && (system.flags & PARTICLES_RIBBON_FED) != 0;
}

// The ribbon of a system that joins its particles in one (PARTICLES_RIBBON): a piece between each particle and
// the next sent out, as wide and coloured at each as that particle is, so it fades and narrows as they age.
[shader("vertex")]
ParticleOut ribbonVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    uint piece = vertexId / 6;
    float2 corner = PARTICLE_CORNERS[vertexId % 6];
    ParticleNow from;
    ParticleNow to;
    bool whole = ribbonPoint(system, piece, from);
    whole = ribbonPoint(system, piece + 1, to) && whole;
    if (!whole)
    {
        return particleNone(system, corner);
    }
    bool later = corner.y > 0.0;
    ParticleNow here;
    if (later)
    {
        here = to;
    }
    else
    {
        here = from;
    }
    // Which way the ribbon runs here: from the point before to the point after, where there are any.
    float3 before = from.at;
    float3 after = to.at;
    ParticleNow beyond;
    if (later && ribbonPoint(system, piece + 2, beyond))
    {
        after = beyond.at;
    }
    if (!later && piece > 0 && ribbonPoint(system, piece - 1, beyond))
    {
        before = beyond.at;
    }
    float wide = particleWide(system, here.aged, here.h) * system.trailWidth;
    // Its picture: from the Obj, as young as it is, to the oldest end, just short of a second time round; or a
    // whole picture a piece, each piece its own quad, so none wraps round within one and seams.
    float along = -1.0;
    if ((system.flags & PARTICLES_RIBBON_STRETCH) != 0)
    {
        along = min(here.aged, 0.999);
    }
    else if ((system.flags & PARTICLES_RIBBON_TILE) != 0)
    {
        along = later ? 0.999 : 0.0;
    }
    return trailPlace(frame, system, here.at, after - before, wide, corner.x, 1.0, here, along);
}

// A corner of a particle drawn as a mesh.
struct MeshParticleOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float2 uv : UV;
    // Its colour, as bright as it glows, and how opaque it is.
    nointerpolation float4 color : COLOR;
    // The fog's light over it, and in alpha how much of it shows through the air.
    nointerpolation float4 air : AIR;
    nointerpolation uint material : MATERIAL;
    nointerpolation uint lit : LIT;
    // Where it is on screen without the frame's jitter, and where it was a frame ago, for its motion.
    float4 currentClip : CURRENT;
    float4 previousClip : PREVIOUS;
};

// `v` turned `angle` round `axis`.
float3 turnedAbout(float3 v, float3 axis, float angle)
{
    return v * cos(angle) + cross(axis, v) * sin(angle) + axis * (dot(axis, v) * (1.0 - cos(angle)));
}

// How a mesh particle's mesh is turned and sized: round an axis of its own, by a turn of its own and as far as it has
// tumbled since, tumbling so fast, and as wide as the particle across its furthest corners.
struct MeshParticleTurn
{
    float3 axis;
    float angle;
    float turning;
    float scale;
};

MeshParticleTurn meshParticleTurn(ParticleSystem system, ParticleNow now, Mesh mesh)
{
    MeshParticleTurn turn;
    uint own = particleHash(now.h ^ 0x9E3779B9u);
    turn.axis = anyWay(own);
    float started = particleRandom(own) * 2.0 * PI;
    float way = particleRandom(own) < 0.5 ? -1.0 : 1.0;
    turn.turning = now.turning * way;
    turn.angle = started + now.turned * way;
    turn.scale = particleWide(system, now.aged, now.h) / max(mesh.radius * 2.0, 1e-5);
    return turn;
}

// A system whose particles are meshes (PARTICLES_MESH): each instance a particle, its mesh as wide as the
// particle's size across its furthest corners, turned some way of its own and tumbling round an axis of its own
// as fast as the system's Spin says; a simulated one as fast as it is going, so it lies still once at rest.
[shader("vertex")]
MeshParticleOut particleMeshVertex(uint vertexId : SV_VertexID, uint slot : SV_InstanceID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    MeshParticleOut output;
    output.position = float4(0.0, 0.0, -1.0, 1.0);
    output.world = 0.0;
    output.normal = float3(0.0, 1.0, 0.0);
    output.uv = 0.0;
    output.color = 0.0;
    output.air = float4(0.0, 0.0, 0.0, 1.0);
    output.material = 0;
    output.lit = 0;
    output.currentClip = float4(0.0, 0.0, 0.0, 1.0);
    output.previousClip = float4(0.0, 0.0, 0.0, 1.0);
    ParticleNow now;
    if (!particleNow(system, slot, now))
    {
        return output;
    }
    Mesh mesh = buffers()->meshes[system.mesh];
    Vertex v = buffers()->vertices[mesh.vertexOffset + vertexId];
    MeshParticleTurn turn = meshParticleTurn(system, now, mesh);
    float3 axis = turn.axis;
    float angle = turn.angle;
    float turning = turn.turning;
    float3 local = (v.position - mesh.center) * turn.scale;
    float3 world = now.at + turnedAbout(local, axis, angle);
    float4 clip = transform(frame->viewProj, float4(world, 1.0));
    // Where this corner was a frame ago: its particle back along its way, turned as it was then.
    float ago = min(frame->deltaTime, now.age);
    float3 before = now.at - now.going * ago + turnedAbout(local, axis, angle - turning * ago);
    output.currentClip = transform(frame->unjitteredViewProj, float4(world, 1.0));
    output.previousClip = transform(frame->prevViewProj, float4(before, 1.0));

    float4 color = lerp(system.color, system.colorEnd, now.aged);
    if (system.curveCounts.w > 0)
    {
        color.rgb = gradientAt(system.gradient, system.curveCounts.w, now.aged);
    }
    if (system.curveCounts.y > 0)
    {
        color.a = system.color.a * curveAt(system.opacityCurve, system.curveCounts.y, now.aged);
    }
    output.position = clip;
    output.world = world;
    output.normal = turnedAbout(v.normal, axis, angle);
    output.uv = v.uv;
    output.color = float4(color.rgb * system.intensity, saturate(color.a));
    output.air = particleFog(frame, now.at, transform(frame->viewProj, float4(now.at, 1.0)));
    output.material = system.meshMaterial;
    output.lit = (system.flags & PARTICLES_LIT) != 0 ? 1 : 0;
    return output;
}

// A mesh particle's corner in the sun's shadow, for a system whose particles cast it: into a cascade (push.list) or a
// virtual shadow page (push.level). A place with no particle is put out of view.
[shader("vertex")]
float4 particleMeshShadowVertex(uint vertexId : SV_VertexID, uint slot : SV_InstanceID) : SV_Position
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    ParticleNow now;
    if (!particleNow(system, slot, now))
    {
        return float4(2.0, 2.0, 2.0, 1.0);
    }
    Mesh mesh = buffers()->meshes[system.mesh];
    Vertex v = buffers()->vertices[mesh.vertexOffset + vertexId];
    MeshParticleTurn turn = meshParticleTurn(system, now, mesh);
    float3 world = now.at + turnedAbout((v.position - mesh.center) * turn.scale, turn.axis, turn.angle);
    return transform(shadowViewProj(frame, push.list, push.level), float4(world, 1.0));
}

// A mesh particle's pixel: its mesh's own material, its colour, how rough and how much metal, under the system's
// colour; lit by the sun, the sky and the lamps as any surface is, or glowing as it is when the system is not lit.
// As it fades it thins out, pixel by pixel, rather than turning clear, so it still hides what is behind it.
[shader("fragment")]
FragmentOut particleMeshFragment(MeshParticleOut input)
{
    Frame* frame = push.frame;
    if (input.color.a < 1.0 && bayer4(uint2(input.position.xy)) >= input.color.a)
    {
        discard;
    }
    FragmentOut output;
    output.velocity = motion(input.currentClip, input.previousClip);
    Material material = buffers()->materials[input.material];
    float3 albedo = input.color.rgb * material.baseColor.rgb * sampleTexture(material.baseColorTexture, input.uv).rgb;
    if (input.lit == 0)
    {
        output.color = float4(albedo * input.air.a + input.air.rgb, 1.0);
        return output;
    }
    Surface s;
    s.normal = normalizeOr(input.normal, float3(0.0, 1.0, 0.0));
    s.view = towardsEyeOr(frame, input.world, float3(0.0, 1.0, 0.0));
    float4 metalRough = sampleTexture(material.metallicRoughnessTexture, input.uv);
    float metallic = saturate(material.metallic * metalRough.b);
    s.diffuse = albedo * (1.0 - metallic);
    s.f0 = lerp(float3(0.04), albedo, metallic);
    s.roughness = clamp(material.roughness * metalRough.g, 0.05, 1.0);
    bool atmosphere = frame->lighting.sky == SKY_ATMOSPHERE;
    float3 sunLight = atmosphere ? sunThroughAtmosphere(frame) : frame->sunColor;
    float3 lit = ambientLight(frame, input.world, s, sunLight, atmosphere) * s.diffuse;
    lit += shade(s, -frame->sunDirection, sunLight * sunCookieAt(frame, input.world)) * sunShadow(frame, input.world, s.normal);
    lit += localLights(frame, s, input.world, input.position.xy);
    output.color = float4(lit * input.air.a + input.air.rgb, 1.0);
    return output;
}

// The whole screen, for laying the particles drawn at half size over the scene.
struct ParticleScreenOut
{
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

[shader("vertex")]
ParticleScreenOut particleScreenVertex(uint vertexId : SV_VertexID)
{
    ParticleScreenOut output;
    float2 ndc = fullscreenNdc(vertexId);
    output.position = float4(ndc, 0.0, 1.0);
    output.uv = ndc * 0.5 + 0.5;
    return output;
}

// How far along the view what the scene has under `pixel` is, by its depth (push.textures.x); far off for the sky.
float particleSceneDepth(Frame* frame, int2 pixel)
{
    float depth = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(pixel, 0)).r;
    return viewDepthOr(frame, depth, 1e4);
}

// The particles drawn at half size (push.texture, push.size across) laid over the scene: each pixel from the four
// half-size ones round it, weighted most to those that tested themselves against a depth like this pixel's own,
// so particles behind an edge do not bleed over what stands in front of them, nor leave a rim round it.
[shader("fragment")]
float4 particleCompositeFragment(ParticleScreenOut input) : SV_Target0
{
    Frame* frame = push.frame;
    Texture2D drawn = textures[NonUniformResourceIndex(push.texture)];
    int2 half = int2(push.size);
    float own = particleSceneDepth(frame, int2(input.position.xy));
    float2 at = input.uv * float2(half) - 0.5;
    int2 base = int2(floor(at));
    float2 f = at - float2(base);
    float4 total = 0.0;
    float weights = 0.0;
    for (uint k = 0; k < 4; k++)
    {
        int2 o = int2(k & 1, k >> 1);
        int2 c = clamp(base + o, int2(0, 0), half - 1);
        // The depth that pixel tested itself against (particleFragment).
        float theirs = particleSceneDepth(frame, c * 2 + 1);
        float2 w = lerp(1.0 - f, f, float2(o));
        float weight = (w.x * w.y + 1e-4) / (1e-3 + abs(theirs - own) / max(own, 1e-3));
        total += drawn.Load(int3(c, 0)) * weight;
        weights += weight;
    }
    return total / max(weights, 1e-6);
}

// Alpha particles blended in any order (src/particles.rs's record, a system's Any Order): each adds its colour and
// alpha into the first target, weighted to count for more the nearer and more opaque it is, and multiplies the
// second by how much light it lets through. Weighted so a near puff is not drowned by many far ones, within what the
// first target holds; the depth is the view's, in metres.
struct AnyOrderOut
{
    float4 sum : SV_Target0;
    float4 through : SV_Target1;
};

[shader("fragment")]
AnyOrderOut particleAnyOrderFragment(ParticleOut input)
{
    float4 shade = particleShade(input);
    float near = input.depth / 50.0;
    float weight = clamp(0.03 / (1e-5 + near * near * near * near), 0.01, 3000.0) * max(shade.a, 0.0);
    AnyOrderOut output;
    output.sum = shade * weight;
    output.through = shade.a;
    return output;
}

// The particles blended in any order laid over the scene: their weighted colour, as much as they cover, which is
// all the light they did not let through (push.texture the sum, push.textures.y what gets through).
[shader("fragment")]
float4 particleAnyOrderCompositeFragment(ParticleScreenOut input) : SV_Target0
{
    int3 pixel = int3(int2(input.position.xy), 0);
    float through = textures[NonUniformResourceIndex(push.textures.y)].Load(pixel).r;
    if (through >= 1.0)
    {
        discard;
    }
    float4 sum = textures[NonUniformResourceIndex(push.texture)].Load(pixel);
    float covered = 1.0 - through;
    return float4(sum.rgb / max(sum.a, 1e-5) * covered, covered);
}

// A particle of a system drawn as Distortion (src/particles.rs's record_distortion): its pixel of the frame's
// distortion image, added to what is there, how far it moves the picture (rg) and splits its colours (ba), in uv, by
// its system's distortion settings, as much as it is opaque here: its colour's alpha over its life, its picture's
// and its softness before what it meets. Nothing where the scene stands in front of it (push.textures.x).
[shader("fragment")]
float4 particleDistortionFragment(ParticleOut input) : SV_Target0
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    float out = length(input.corner);
    float shape = 1.0;
    if (input.texture != NO_TEXTURE)
    {
        float2 within = float2(input.corner.x, -input.corner.y) * 0.5 + 0.5;
        shape = sampleTexture(input.texture, input.tile.xy + within * input.tile.zw).a;
    }
    if (out >= 1.0)
    {
        discard;
    }
    float behind = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(int2(input.position.xy), 0)).r;
    float gap = viewDepthOr(frame, behind, 1e4) - input.depth;
    if (gap <= 0.0)
    {
        discard;
    }
    float soft = input.softness > 0.0 ? saturate(gap / input.softness) : 1.0;
    float amount = input.color.a * input.fade * shape * soft;
    // Where this pixel is from the particle's middle on screen, in pixels: the quad's corner taken back through how
    // it changes from pixel to pixel, so a turned or stretched particle bends the picture the way it lies.
    float2 dx = ddx(input.corner);
    float2 dy = ddy(input.corner);
    float det = dx.x * dy.y - dy.x * dx.y;
    if (abs(det) < 1e-12)
    {
        discard;
    }
    float2 pixels = float2(dy.y * input.corner.x - dy.x * input.corner.y, -dx.y * input.corner.x + dx.x * input.corner.y) / det;
    float radius = length(pixels) / max(out, 1e-3);
    float2 from = pixels / max(radius, 1e-3);
    float4 d = system.distortion;
    float2 move = distortionMove(uint(d.z), d.w, 0.0, frame->time, from, out, wayOf(from));
    move *= d.x * amount * radius / float2(frame->viewport);
    return float4(move, move * d.y);
}

// ---------------------------------------------------------------------------------------------------------------------
// Decals (src/decals.rs): each decal's box drawn as its far faces after the opaque passes, so each pixel it covers is
// drawn once, the camera inside the box or out. A pixel finds the surface behind it from the depth, and where that
// lies inside the box the picture tints it (decalFragment, multiplying what is there) and may glow over it
// (decalGlowFragment, adding).

struct DecalOut
{
    float4 position : SV_Position;
    nointerpolation uint decal : DECAL;
};

// The corners of each face of a cube, two triangles a face, the faces across X, then Y, then Z, the low side first:
// a corner's bits are its X, Y and Z.
static const uint DECAL_CORNERS[36] = {
    0, 2, 4, 4, 2, 6,
    1, 3, 5, 5, 3, 7,
    0, 1, 4, 4, 1, 5,
    2, 3, 6, 6, 3, 7,
    0, 1, 2, 2, 1, 3,
    4, 5, 6, 6, 5, 7,
};

[shader("vertex")]
DecalOut decalVertex(uint vertexId : SV_VertexID, uint instance : SV_InstanceID)
{
    Frame* frame = push.frame;
    GpuDecal decal = buffers()->decals[instance];
    uint face = vertexId / 6u;
    uint bits = DECAL_CORNERS[vertexId];
    float3 corner = float3(float(bits & 1u), float((bits >> 1u) & 1u), float((bits >> 2u) & 1u)) - 0.5;
    // Only the faces turned away from the camera: which they are is worked out in the box, so it holds whichever way
    // round its corners are wound.
    float3 outward = float3(0.0);
    outward[face / 2u] = (face & 1u) != 0u ? 1.0 : -1.0;
    float3 camera = transform(decal.inverse, float4(frame->cameraPosition, 1.0)).xyz;
    DecalOut output;
    output.decal = instance;
    if (dot(outward, camera - outward * 0.5) > 0.0)
    {
        output.position = float4(2.0, 2.0, 2.0, 1.0);
        return output;
    }
    float4 world = transform(decal.model, float4(corner, 1.0));
    output.position = transform(frame->viewProj, world);
    return output;
}

// Two numbers from 0 to 1 that belong to whole-numbered `cell`, reckoned in whole numbers so they agree wherever
// they are worked out.
float2 decalCell(float2 cell, uint salt)
{
    uint2 whole = uint2(int2(floor(cell)));
    uint mixed = whole.x * 1597334677u ^ whole.y * 3812015801u ^ salt * 2654435761u;
    uint2 v;
    v.x = (mixed ^ (mixed >> 15u)) * 2246822519u;
    v.y = (v.x ^ (v.x >> 13u)) * 3266489917u;
    v ^= v >> 16u;
    return float2(v >> 8u) * (1.0 / 16777216.0);
}

// Smooth noise from -1 to 1 over cells a unit across.
float decalNoise(float2 p, uint salt)
{
    float2 cell = floor(p);
    float2 f = p - cell;
    float2 s = f * f * (3.0 - 2.0 * f);
    float a = decalCell(cell, salt).x;
    float b = decalCell(cell + float2(1.0, 0.0), salt).x;
    float c = decalCell(cell + float2(0.0, 1.0), salt).x;
    float d = decalCell(cell + float2(1.0, 1.0), salt).x;
    return lerp(lerp(a, b, s.x), lerp(c, d, s.x), s.y) * 2.0 - 1.0;
}

// How much of a built-in decal's picture covers `at`, from -0.5 to 0.5 across it; and how dark it is there, 1 its
// full colour and less for the lighter parts round it.
float2 decalBuiltin(uint builtin, float2 at)
{
    float r = length(at) * 2.0;
    float rough = decalNoise(at * 9.0, builtin) * 0.6 + decalNoise(at * 23.0, builtin + 7u) * 0.4;
    if (builtin == 0u)
    {
        // Scorch: ragged, darkest in the middle, thinning out to its edge.
        float broad = decalNoise(at * 4.0, 11u) * 0.7 + decalNoise(at * 11.0, 13u) * 0.3;
        float edge = r + broad * 0.25 + rough * 0.1;
        // Soot flecks thinning out past its edge.
        float flecks = smoothstep(0.35, 0.8, decalNoise(at * 31.0, 17u)) * (1.0 - smoothstep(0.6, 1.0, r));
        float cover = max(1.0 - smoothstep(0.2, 0.9, edge), flecks * 0.6);
        return float2(cover, 1.0 - smoothstep(0.0, 0.8, edge) * 0.5);
    }
    if (builtin == 1u)
    {
        // Hole: a dark core in a ring of chipped, lighter surface.
        float core = 1.0 - smoothstep(0.13, 0.17, r + rough * 0.03);
        float chips = 1.0 - smoothstep(0.2, 0.6, r + rough * 0.18);
        return float2(max(core, chips * 0.7), core > 0.5 ? 1.0 : 0.35);
    }
    if (builtin == 2u)
    {
        // Splat: a lumpy blob with drops thrown out round it.
        float blob = 1.0 - smoothstep(0.42, 0.5, r + rough * 0.2);
        float drops = 0.0;
        float2 cell = floor(at * 7.0);
        for (int y = -1; y <= 1; y++)
        {
            for (int x = -1; x <= 1; x++)
            {
                float2 c = cell + float2(x, y);
                float2 h = decalCell(c, 31u);
                float2 middle = (c + 0.25 + h * 0.5) / 7.0;
                float away = length(middle) * 2.0;
                float wide = (0.02 + 0.03 * h.y) * step(0.45, away) * step(away, 0.95) * step(0.6, h.x);
                drops = max(drops, 1.0 - smoothstep(wide * 0.7, wide, length(at - middle)));
            }
        }
        return float2(max(blob, drops), 1.0);
    }
    // Crack: thin dark lines out from the middle, wandering, thinning as they go.
    float angle = atan2(at.y, at.x);
    float lines = 0.0;
    for (uint k = 0u; k < 7u; k++)
    {
        float2 h = decalCell(float2(float(k), 3.0), 53u);
        float way = h.x * 6.2831853 + decalNoise(float2(r * 6.0, float(k) * 4.0), 61u) * 0.25;
        float apart = abs(sin(angle - way)) * r * 0.5;
        float reach = 0.55 + 0.45 * h.y;
        float wide = 0.012 * (1.0 - r / reach);
        float ahead = step(0.0, cos(angle - way));
        lines = max(lines, ahead * step(r, reach) * (1.0 - smoothstep(wide * 0.5, wide, apart)));
    }
    float pit = 1.0 - smoothstep(0.03, 0.06, r);
    return float2(max(lines, pit), 1.0);
}

// How a decal looks over the pixel `input` covers: the colour it tints with and how much, none where the surface
// behind the pixel lies outside its box.
float4 decalLook(DecalOut input)
{
    Frame* frame = push.frame;
    GpuDecal decal = buffers()->decals[input.decal];
    Texture2D depths = textures[NonUniformResourceIndex(push.textures.x)];
    uint width, height;
    depths.GetDimensions(width, height);
    int2 pixel = int2(input.position.xy);
    float depth = depths.Load(int3(pixel, 0)).r;
    float2 ndc = (float2(pixel) + 0.5) / float2(width, height) * 2.0 - 1.0;
    float4 world = transform(frame->invViewProj, float4(ndc, depth, 1.0));
    world /= world.w;
    float3 local = transform(decal.inverse, float4(world.xyz, 1.0)).xyz;
    // Drawn in square pixels, as block textures are, when it has a number of them across.
    float2 across = local.xy;
    if (decal.pixels > 0u)
    {
        float count = float(decal.pixels);
        across = (floor((across + 0.5) * count) + 0.5) / count - 0.5;
    }
    float2 uv = float2(across.x + 0.5, 0.5 - across.y);
    // The surface's facing from how its place changes from pixel to pixel, and the picture's slope, both before any
    // pixel leaves.
    float3 normal = normalize(cross(ddx(world.xyz), ddy(world.xyz)) + 1e-9);
    float2 uvX = ddx(uv);
    float2 uvY = ddy(uv);
    if (depth <= 0.0 || any(abs(local) > 0.5))
    {
        return float4(0.0);
    }
    float facing = abs(dot(normal, normalize(decal.model.c2.xyz)));
    float shown = lerp(1.0, smoothstep(0.05, 0.7, facing), decal.glow.a);
    // Softly at the ends of its depth, so a mark ends where its box does without a hard line.
    shown *= saturate((0.5 - abs(local.z)) * 10.0);
    float3 color = decal.color.rgb;
    float cover;
    if (decal.picture != NO_TEXTURE)
    {
        float4 picture = textures[NonUniformResourceIndex(decal.picture)].SampleGrad(
            samplers[SAMPLER_LINEAR_CLAMP], uv, uvX, uvY);
        color *= picture.rgb;
        cover = picture.a;
    }
    else
    {
        float2 builtin = decalBuiltin(decal.builtin, across);
        cover = builtin.x;
        color = lerp(float3(1.0), color, builtin.y);
    }
    return float4(color, saturate(cover * decal.color.a * shown));
}

// A decal tinting what it lies on: what is there times its colour, as much as it covers.
[shader("fragment")]
float4 decalFragment(DecalOut input) : SV_Target0
{
    float4 look = decalLook(input);
    if (look.a <= 0.0)
    {
        discard;
    }
    return float4(lerp(float3(1.0), look.rgb, look.a), 1.0);
}

// A glowing decal's glow, added over what it lies on: its Glow Color as bright as its Glow, as much as it covers.
[shader("fragment")]
float4 decalGlowFragment(DecalOut input) : SV_Target0
{
    GpuDecal decal = buffers()->decals[input.decal];
    float4 look = decalLook(input);
    if (look.a <= 0.0 || all(decal.glow.rgb <= 0.0))
    {
        discard;
    }
    return float4(decal.glow.rgb * look.a, 0.0);
}

// The sun's shadow of a flat particle (src/particles.rs's draw_shadows): its quad turned square to the sun, as big
// and as turned as it is drawn, into a cascade or a virtual shadow page. Depth holds no share of light, so each
// keeps or drops its pixels by a 4×4 dither against how much it covers there times its system's Shadow Density;
// the shadow's own filtering then softens the dither into a shade. Each particle's dither is moved on by its own
// number, so puffs lying over each other add up, and by the frame, so TAA evens it out.
struct ParticleShadowOut
{
    float4 position : SV_Position;
    float2 corner : CORNER;
    nointerpolation float cover : COVER;
    nointerpolation uint texture : TEXTURE;
    nointerpolation float4 tile : TILE;
    nointerpolation uint turn : TURN;
};

[shader("vertex")]
ParticleShadowOut particleShadowVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    ParticleSystem system = buffers()->particleSystems[push.source];
    float2 corner = PARTICLE_CORNERS[vertexId % 6];
    ParticleShadowOut output;
    output.corner = corner;
    output.cover = 0.0;
    output.texture = NO_TEXTURE;
    output.tile = float4(0.0, 0.0, 1.0, 1.0);
    output.turn = 0;
    output.position = float4(2.0, 2.0, 2.0, 1.0);
    ParticleNow now;
    if (!particleNow(system, vertexId / 6, now))
    {
        return output;
    }
    uint h = now.h;
    output.turn = (particleHash(now.h ^ 0x5bd1e995u) + frame->frameIndex) & 15u;
    float size = particleWide(system, now.aged, h);
    float4 color = particleColorAt(system, now.aged);
    particleRandom(h);
    float start = particleRandom(h) * 2.0 * PI;
    start = (system.flags & PARTICLES_UPRIGHT) != 0 ? 0.0 : start;
    float turned = start + system.spin * now.age * (particleRandom(h) < 0.5 ? -1.0 : 1.0);
    float2 spun = float2(corner.x * cos(turned) - corner.y * sin(turned),
                         corner.x * sin(turned) + corner.y * cos(turned));
    // Square to the sun's light.
    float3 towards = normalizeOr(frame->sunDirection, float3(0.0, -1.0, 0.0));
    float3 right = normalizeOr(cross(float3(0.0, 1.0, 0.0), towards), float3(1.0, 0.0, 0.0));
    float3 up = cross(towards, right);
    float3 at = now.at + (right * spun.x + up * spun.y) * size * 0.5;
    uint2 tiles = max(system.tiles, 1);
    uint pictures = tiles.x * tiles.y;
    bool playing = (system.flags & PARTICLES_ANIMATE) != 0;
    uint picture = playing ? min(uint(now.aged * float(pictures)), pictures - 1) : particleHash(h) % pictures;
    float2 share = 1.0 / float2(tiles);
    output.tile = float4(float2(picture % tiles.x, picture / tiles.x) * share, share);
    output.texture = system.texture;
    output.cover = saturate(color.a * system.shadowDensity);
    output.position = transform(shadowViewProj(frame, push.list, push.level), float4(at, 1.0));
    return output;
}

[shader("fragment")]
void particleShadowFragment(ParticleShadowOut input)
{
    float edge = dot(input.corner, input.corner);
    float cover = input.cover;
    if (input.texture != NO_TEXTURE)
    {
        float2 within = float2(input.corner.x, -input.corner.y) * 0.5 + 0.5;
        cover *= textures[NonUniformResourceIndex(input.texture)]
                     .SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], input.tile.xy + within * input.tile.zw, 0.0)
                     .a;
    }
    else
    {
        cover *= edge < 1.0 ? (1.0 - edge) * (1.0 - edge) : 0.0;
    }
    if (bayer4(uint2(input.position.xy), input.turn) >= cover)
    {
        discard;
    }
}
