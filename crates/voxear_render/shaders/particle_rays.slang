// Particles that meet the scene by rays (src/particle_sim.rs, ParticleCollision::Rays): traced against the scene
// the GI traces, by the GPU's ray queries or the compute fallback, as ddgi.slang's traceScene does, which includes
// this after it.
//
// The step (particle_sim.slang) moves each particle of such a system as it moves any, then writes where it was
// before into the frame's list of rays, as many as there is room for. Here, each is traced from there to where the
// step left it, and on by the particle's radius: one whose way meets a triangle is put back on its near side, its
// own radius off it, and sent off it as the depth's collision sends one, keeping its Bounce into it and losing its
// Friction along it. What is drawn meets it whether in view or not, meshes and all, which the depth and the ground
// cannot give.

#pragma once
#include "particle_motion.slang"

// Which way the triangle a ray met faces, toward where the ray came from: its normals, turned as its instance is.
float3 particleRayFacing(uint id, uint primitive, float2 barycentrics, float3 direction)
{
    Instance instance = buffers()->instances[id];
    Mesh mesh = buffers()->meshes[instance.mesh];
    uint first = mesh.lods[0].indexOffset + primitive * 3;
    Vertex a = buffers()->vertices[mesh.vertexOffset + buffers()->indices[first]];
    Vertex b = buffers()->vertices[mesh.vertexOffset + buffers()->indices[first + 1]];
    Vertex c = buffers()->vertices[mesh.vertexOffset + buffers()->indices[first + 2]];
    float3 weights = float3(1.0 - barycentrics.x - barycentrics.y, barycentrics.x, barycentrics.y);
    float3 local = a.normal * weights.x + b.normal * weights.y + c.normal * weights.z;
    float3 normal = instance.normal0.xyz * local.x + instance.normal1.xyz * local.y + instance.normal2.xyz * local.z;
    normal = normalizeOr(normal, -direction);
    return dot(normal, direction) > 0.0 ? -normal : normal;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void particleRaysMain(uint3 id : SV_DispatchThreadID)
{
    ParticleSim* sim = buffers()->particleSim;
    uint count = min(buffers()->particleCounters[2], sim->rayRoom);
    if (id.x >= count)
    {
        return;
    }
    ParticleRay ray = sim->rays[id.x];
    ParticleSystem* system = &buffers()->particleSteps[ray.system];
    Particle* kept = &buffers()->particles[ray.particle];
    Particle particle = *kept;
    bool inWorld = (system->flags & PARTICLES_WORLD) != 0;
    float3 to = inWorld ? particle.position : transform(system->model, float4(particle.position, 1.0)).xyz;
    float3 velocity = inWorld ? particle.velocity : transform(system->model, float4(particle.velocity, 0.0)).xyz;
    float3 way = to - ray.from;
    float far = length(way);
    if (far < 1e-5)
    {
        return;
    }
    float3 direction = way / far;
    float radius = (system->size.x + system->size.y) * 0.25;
    Hit hit = traceScene(push.frame, ray.from, direction, far + radius, false);
    if (!hit.found)
    {
        return;
    }
    float3 facing = particleRayFacing(hit.instance, hit.primitive, hit.barycentrics, direction);
    // Back on the near side, its radius off the surface.
    float3 at = ray.from + direction * hit.t + facing * radius;
    float into = dot(velocity, facing);
    float struck = 0.0;
    if (into < 0.0)
    {
        velocity -= facing * into * (1.0 + system->bounce);
        float3 sliding = velocity - facing * dot(velocity, facing);
        velocity -= sliding * system->friction;
        struck = -into;
    }
    // Falling onto it for a frame, as one resting on it does, is no strike.
    if (struck > PARTICLE_GRAVITY * buffers()->particleSim->deltaTime * 2.0 + 0.1)
    {
        particle.life = particle.age + (particle.life - particle.age) * (1.0 - system->lifeLost);
        particleSendSub(system, PARTICLE_EVENT_HIT, at, velocity);
        if (particle.age >= particle.life)
        {
            particleSendSub(system, PARTICLE_EVENT_DEATH, at, velocity);
        }
        if ((system->flags & PARTICLES_HITS) != 0)
        {
            uint written;
            InterlockedAdd(buffers()->particleCounters[1], 1u, written);
            if (written < PARTICLE_MAX_HITS)
            {
                ParticleHit told = { at, ray.system, facing, struck };
                buffers()->particleHits[written] = told;
            }
        }
    }
    particle.position = inWorld ? at : transform(system->toLocal, float4(at, 1.0)).xyz;
    particle.velocity = inWorld ? velocity : transform(system->toLocal, float4(velocity, 0.0)).xyz;
    *kept = particle;
}
