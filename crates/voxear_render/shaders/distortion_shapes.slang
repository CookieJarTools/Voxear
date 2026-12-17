// The shapes chromatic distortion bends the picture in (src/distortion.rs), shared by the world's Distortions
// (post.slang's distortionFragment) and particles drawn as Distortion (particles.slang).

#pragma once
#include "common.slang"

// DistortionShape's numbers.
static const uint DISTORT_RING = 0;
static const uint DISTORT_DISK = 1;
static const uint DISTORT_RIPPLE = 2;
static const uint DISTORT_TWIST = 3;
static const uint DISTORT_ZOOM = 4;
static const uint DISTORT_HAZE = 5;

// A smooth hump from 0 at -1 and 1 to 1 at 0.
float hump(float x)
{
    float t = saturate(1.0 - abs(x));
    return t * t * (3.0 - 2.0 * t);
}

// The way v points, or nothing when it is too short to have one.
float2 wayOf(float2 v)
{
    float length2 = dot(v, v);
    return length2 > 1e-12 ? v * rsqrt(length2) : float2(0.0, 0.0);
}

// A number from 0 to 1 for a whole-numbered place.
float shimmerHash(uint2 p)
{
    uint h = p.x * 1664525u + p.y * 22695477u + 1013904223u;
    h ^= h >> 16;
    h *= 0x7feb352du;
    h ^= h >> 15;
    h *= 0x846ca68bu;
    h ^= h >> 16;
    return float(h) / 4294967295.0;
}

// Value noise, smooth, for heat's shimmer.
float shimmerNoise(float2 p)
{
    float2 i = floor(p);
    float2 f = p - i;
    float2 u = f * f * (3.0 - 2.0 * f);
    uint2 c = uint2(int2(i) + 4096);
    float a = shimmerHash(c);
    float b = shimmerHash(c + uint2(1, 0));
    float e = shimmerHash(c + uint2(0, 1));
    float g = shimmerHash(c + uint2(1, 1));
    return lerp(lerp(a, b, u.x), lerp(e, g, u.x), u.y);
}

// How far a Distortion moves the picture at `corner`, where the pixel is from its middle on screen, `out` from its
// middle, both in shares of its radius, the way out being `way`: the shapes' profiles, then `twist` turning the
// move about the middle.
float2 distortionMove(uint shape, float width, float twist, float phase, float2 corner, float out, float2 way)
{
    float2 move = 0.0;
    float2 round = float2(-way.y, way.x);
    switch (shape)
    {
    case DISTORT_RING:
        // A band at its rim, half its width wide, pulling the picture in from outside it.
        move = -way * hump((out - (1.0 - width * 0.5)) / max(width * 0.5, 0.01));
        break;
    case DISTORT_DISK:
        // Swelling out from the middle, most halfway.
        move = -way * sin(out * PI) * (1.0 - out * 0.3);
        break;
    case DISTORT_RIPPLE:
        move = -way * sin((out / max(width, 0.02) - phase) * 2.0 * PI) * (1.0 - out) * 0.7;
        break;
    case DISTORT_TWIST:
        move = round * (1.0 - out) * (1.0 - out) * 2.0 * sin(out * PI * 0.5 + 0.5);
        break;
    case DISTORT_ZOOM:
        // Read nearer the middle: what is behind is enlarged.
        move = -corner * (1.0 - out * out);
        break;
    default:
    {
        // Heat: a shimmer rising through it, faded toward its rim.
        float2 p = corner * 3.0 + float2(0.0, phase * 1.5);
        float2 wobble = float2(shimmerNoise(p), shimmerNoise(p + 17.3)) * 2.0 - 1.0;
        move = wobble * (1.0 - out) * (1.0 - out) * 0.5;
        break;
    }
    }
    if (twist != 0.0)
    {
        float turn = twist * (1.0 - out) * (1.0 - out);
        float s = sin(turn);
        float c = cos(turn);
        // The point it would be read from, turned about the middle, less where it is.
        float2 from = float2(corner.x * c - corner.y * s, corner.x * s + corner.y * c);
        move += (from - corner) * (shape == DISTORT_TWIST ? 1.0 : 0.5);
    }
    return move;
}

