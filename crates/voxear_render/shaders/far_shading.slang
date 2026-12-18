#pragma once

// The far shading's map round the camera (src/far_shading.rs), as shading reads it past the sun's real shadows: its
// texels hold how high a point of their column must stand for the sun to reach it over the ground towards the sun,
// and how open to the sky the ground there is (farShadingBakeFragment in ambient_occlusion.slang).

#include "common.slang"

// Where a point is on the far map, 0 to 1 across each way.
float2 farMapUv(Frame* frame, float3 position)
{
    return (position.xz - frame->far.origin) / frame->far.size;
}

// How much the far map says at a point: 1 well inside it, fading to 0 over its last twentieth to its edge.
float farMapInside(float2 uv)
{
    float edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    return saturate(edge * 20.0);
}

// How far past the camera a point is, as the real shadows measure their reach: across the ground round it for the
// virtual shadow maps' square of pages, along the view for the cascades.
float farShadowDistance(Frame* frame, float3 position)
{
    float3 from = position - frame->cameraPosition;
    return frame->vsm.pool != NO_TEXTURE ? length(from.xz) : dot(from, frame->cameraForward);
}

// How much of a point's sun shadow the far map gives, where the real shadows still reach it: none near the camera,
// all at the edge of their reach, blending across so no seam shows.
float farShadowShare(Frame* frame, float3 position)
{
    if (frame->far.on == 0)
    {
        return 0.0;
    }
    return smoothstep(frame->far.fade.x, frame->far.fade.y, farShadowDistance(frame, position));
}

// The sun on a point from the far map: 1 lit, 0 in the shadow of far ground towards the sun. Five taps a texel apart,
// each against the height the point's ray to the sun passes there, softened over `soft` metres of height, so its edge
// is as soft as its texels are coarse. Lifted off the surface two texels along its normal, as the map's coarse heights
// round off what stands under them.
float farSunLit(Frame* frame, float3 position, float3 normal)
{
    float2 uv = farMapUv(frame, position);
    float inside = farMapInside(uv);
    if (inside <= 0.0)
    {
        return 1.0;
    }
    Texture2D map = textures[NonUniformResourceIndex(frame->far.texture)];
    float3 lifted = position + normal * (2.0 * frame->far.texel);
    float height = lifted.y - frame->far.base;
    float step = 1.0 / (frame->far.size / frame->far.texel);
    // The ray to the sun climbs this much a texel towards it, and falls as much a texel away.
    float3 toSun = -frame->sunDirection;
    float across = max(length(toSun.xz), 1e-4);
    float2 climb = toSun.xz / across * (max(toSun.y, 0.0) / across * frame->far.texel);
    static const float2 TAPS[5] = { float2(0.0, 0.0), float2(0.8, 0.6), float2(-0.6, 0.8), float2(-0.8, -0.6), float2(0.6, -0.8) };
    float lit = 0.0;
    for (uint i = 0; i < 5; i++)
    {
        float needed = map.SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], uv + TAPS[i] * step, 0.0).r;
        lit += saturate((height + dot(TAPS[i], climb) - needed) / frame->far.soft + 0.5);
    }
    return lerp(1.0, lit / 5.0, inside);
}

// How open to the sky far ground is, from the far map: a share of its sky light, 1 where nothing round it stands
// higher. Comes in past where the screen's own ambient occlusion has anything left to find.
float farOcclusion(Frame* frame, float3 position)
{
    if (frame->far.on == 0)
    {
        return 1.0;
    }
    float3 from = position - frame->cameraPosition;
    float share = smoothstep(frame->far.aoFade.x, frame->far.aoFade.y, length(from.xz));
    if (share <= 0.0)
    {
        return 1.0;
    }
    float2 uv = farMapUv(frame, position);
    share *= farMapInside(uv);
    if (share <= 0.0)
    {
        return 1.0;
    }
    Texture2D map = textures[NonUniformResourceIndex(frame->far.texture)];
    float open = map.SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], uv, 0.0).g;
    open = pow(saturate(open), frame->far.aoStrength);
    return lerp(1.0, open, share);
}
