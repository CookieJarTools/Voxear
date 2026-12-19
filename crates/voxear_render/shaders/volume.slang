// The volumetric fog's froxel volume as the passes that read it see it:
// 128×72 froxels across the screen and 64 slices deep, laid side by side in
// one image, slice after slice. Slices are spaced by the square of their
// number, so more lie close to the camera, where detail shows.

#pragma once

#include "atmosphere.slang"
#include "common.slang"
#include "ddgi_sample.slang"
#include "lightmaps.slang"

static const float VOLUME_WIDTH = 128.0;
static const float VOLUME_HEIGHT = 72.0;
static const float VOLUME_SLICES = 64.0;

// The fixed point fog particles are added into the froxels in (particles.slang's fogMain): a whole number this
// many times their thickness.
static const float PARTICLE_FOG_SCALE = 4096.0;

// The view depth, in metres, at a slice, which may be fractional.
float volumeSliceDepth(float slice, float far)
{
    float t = slice / VOLUME_SLICES;
    return far * t * t;
}

// The slice, fractional, at a view depth.
float volumeSliceAt(float depth, float far)
{
    return sqrt(saturate(depth / far)) * VOLUME_SLICES;
}

// The point a screen position shows at a view depth. An orthographic camera's ray starts at the near plane.
float3 atViewDepth(Frame* frame, float2 uv, float depth)
{
    EyeRay ray = eyeRay(frame, uv * 2.0 - 1.0);
    float from = isOrthographic(frame) ? frame->near : 0.0;
    return ray.origin + ray.direction * (depth - from) / max(dot(ray.direction, frame->cameraForward), 1e-3);
}

// One texel of the volume, by froxel.
float4 volumeLoad(uint volume, int2 cell, int slice)
{
    int2 size = int2(VOLUME_WIDTH, VOLUME_HEIGHT);
    int2 inside = clamp(cell, int2(0), size - 1);
    int at = clamp(slice, 0, int(VOLUME_SLICES) - 1);
    return textures[NonUniformResourceIndex(volume)].Load(int3(inside.x + at * int(VOLUME_WIDTH), inside.y, 0));
}

// The volume at a screen position and a fractional slice, blended across
// the froxels round it and the two slices either side.
float4 volumeSample(uint volume, float2 uv, float slice)
{
    float clamped = clamp(slice, 0.0, VOLUME_SLICES - 1.0);
    float first = floor(clamped);
    float second = min(first + 1.0, VOLUME_SLICES - 1.0);
    float2 inSlice = clamp(uv * float2(VOLUME_WIDTH, VOLUME_HEIGHT), 0.5, float2(VOLUME_WIDTH, VOLUME_HEIGHT) - 0.5);
    float width = VOLUME_WIDTH * VOLUME_SLICES;
    Texture2D table = textures[NonUniformResourceIndex(volume)];
    SamplerState clampedSampler = samplers[SAMPLER_LINEAR_CLAMP];
    float4 a = table.SampleLevel(clampedSampler, float2((first * VOLUME_WIDTH + inSlice.x) / width, inSlice.y / VOLUME_HEIGHT), 0);
    float4 b = table.SampleLevel(clampedSampler, float2((second * VOLUME_WIDTH + inSlice.x) / width, inSlice.y / VOLUME_HEIGHT), 0);
    return lerp(a, b, clamped - first);
}

// What the fog adds between the camera and a view depth, and how much light
// it lets through, in alpha, from the integrated volume. Each of its slices
// holds the fog up to that slice's far side.
float4 volumeAt(uint integrated, float2 uv, float depth, float far)
{
    float slice = volumeSliceAt(depth, far);
    float4 first = volumeSample(integrated, uv, 0.0);
    if (slice < 1.0)
    {
        return lerp(float4(0.0, 0.0, 0.0, 1.0), first, slice);
    }
    return volumeSample(integrated, uv, slice - 1.0);
}

// ---------------------------------------------------------------- Height fog

// Light's brightness as the eye sees it, by colour.
static const float3 FOG_LUMA = float3(0.2126, 0.7152, 0.0722);

// The highest power of e the fog's density is taken to, as many times its own as it is below its base: far past any
// fog seen through, and short of a float's limit.
static const float FOG_POWER_MOST = 80.0;

// How thick the level's fog is `height` metres up, by its falloff from its base, as a power of e of its density there:
// never past a float's limit, which the camera passes a few kilometres under the fog's base.
float heightFogPower(Frame* frame, float height)
{
    float falloff = max(frame->post.fogHeightFalloff, 1e-4);
    return min(-falloff * (height - frame->post.fogBaseHeight), FOG_POWER_MOST);
}

// The share of light exponential height fog lets through along `ray` from `eye`. The density at either end is a power
// of e worked out from that end's height: a camera high over the fog has a density too small for a float there and a
// ray down to the ground a rise too great, and the two taken apart came to nothing times infinity, which is not a
// number, and the whole picture went one flat colour.
float heightFogThrough(Frame* frame, float3 eye, float3 ray)
{
    float falloff = max(frame->post.fogHeightFalloff, 1e-4);
    float near = heightFogPower(frame, eye.y);
    float far = heightFogPower(frame, eye.y + ray.y);
    float rise = falloff * ray.y;
    // The density along the ray, on average, against the fog's own.
    float along = abs(rise) > 1e-4 ? (exp(near) - exp(far)) / rise : exp(near);
    return exp(-frame->post.fogDensity * length(ray) * along);
}

// How lit the fog is between the camera and a point: with GI, dim where
// walls keep out the sky, judged at both ends of the ray, by the probes round
// the camera or, under a bake, its light probes' grid; otherwise 1.
float fogOpenness(Frame* frame, float3 point)
{
    // Among blocks lit by the light kept for them, as much as their sky light lets in at the camera and at the point:
    // mist in a cave is dark.
    float3 eye = eyeFor(frame, point);
    float2 litCamera;
    float2 litPoint;
    float4 glow;
    bool keptAtCamera = blockLightAround(eye, litCamera, glow);
    bool keptAtPoint = blockLightAround(point, litPoint, glow);
    if (keptAtCamera || keptAtPoint)
    {
        float atCamera = keptAtCamera ? blockSkyShare(litCamera.x, glow.w) : 1.0;
        float atPoint = keptAtPoint ? blockSkyShare(litPoint.x, glow.w) : 1.0;
        return saturate((atCamera + atPoint) * 0.5);
    }
    // The open sky's light as the probes count it, from the atmosphere or the gradient.
    float3 sky = frame->lighting.sky == SKY_ATMOSPHERE ? atmosphereAmbient(frame, 0.5, sunThroughAtmosphere(frame))
        : gradientAmbient(frame, 0.5);
    float open = max(dot(sky, FOG_LUMA), 1e-5);
    float3 bakedAtCamera;
    float3 bakedAtPoint;
    bool camera = probeVolumeLight(frame, eye, float3(0.0), bakedAtCamera);
    bool far = probeVolumeLight(frame, point, float3(0.0), bakedAtPoint);
    if (camera || far)
    {
        // Past the grid's edge, the open sky's.
        float atCamera = camera ? dot(bakedAtCamera, FOG_LUMA) / open : 1.0;
        float atPoint = far ? dot(bakedAtPoint, FOG_LUMA) / open : 1.0;
        return saturate((atCamera + atPoint) * 0.5);
    }
    if (frame->ddgi.enabled == 0)
    {
        return 1.0;
    }
    float3 back = normalize(eye - point);
    float atCamera = dot(ddgiLightAround(frame, eye, back, sky), FOG_LUMA) / open;
    float atPoint = dot(ddgiLightAround(frame, point, back, sky), FOG_LUMA) / open;
    return saturate((atCamera + atPoint) * 0.5);
}

// The colour the mist takes looking along `direction`. Under the atmosphere,
// the sky's own light at the horizon that way, so the mist darkens with the
// night and reddens at dusk, tinted by the fog's colour; under a gradient
// sky, the fog's colour, which the scene's sky colours already set.
float3 fogColourToward(Frame* frame, float3 direction)
{
    if (frame->lighting.sky != SKY_ATMOSPHERE)
    {
        return frame->post.fogColor;
    }
    float3 level = normalize(float3(direction.x, 0.0, direction.z) + float3(0.0, 0.0, 1e-4));
    float3 tint = frame->post.fogColor / max(dot(frame->post.fogColor, FOG_LUMA), 1e-4);
    return skyToward(frame, level) * skyLook(frame) * frame->ambient * tint;
}
