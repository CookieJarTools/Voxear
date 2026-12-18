// Tracks in the ground (see src/tracks.rs): each texel of the maps round the camera, near and far, forgets what it
// held when it has only just come into its map, then each Track Maker that touched the ground since last frame
// presses its path into it, a groove as wide as it is, rounded at its edges. A texel keeps the deepest press and the
// time of the latest, from which the surfaces it is on fill it in again. A track narrower than the far map's texels
// presses them as wide as a texel and as much shallower, so it is not missed between their middles.

#include "common.slang"

// How far above the ground a Track Maker still presses, in metres, the press fading out to there.
static const float TRACK_TOUCH = 0.05;

// The far map's tracks at `world`, blended between its four nearest texels, from those it held last frame and still
// holds: nothing where it does not.
float2 farTrackKept(Frame* frame, float2 world)
{
    Tracks tracks = frame->tracks;
    float2 at = world / tracks.farTexel - 0.5;
    int2 low = int2(floor(at));
    float2 within = at - float2(low);
    float2* texels = buffers()->tracks;
    int n = int(TRACK_TEXELS);
    float depth = 0.0;
    float pressed = 0.0;
    for (uint corner = 0; corner < 4; corner++)
    {
        int2 cell = low + int2(corner & 1, corner >> 1);
        int2 was = cell - tracks.farLastOrigin;
        int2 now = cell - tracks.farOrigin;
        if (any(was < 0) || any(was >= n) || any(now < 0) || any(now >= n))
        {
            continue;
        }
        int2 slot = (cell % n + n) % n;
        float2 weights = lerp(1.0 - within, within, float2(corner & 1, corner >> 1));
        float2 kept = texels[TRACK_TEXELS * TRACK_TEXELS + slot.x + slot.y * TRACK_TEXELS];
        depth += kept.x * weights.x * weights.y;
        pressed = kept.x > 0.0 ? max(pressed, kept.y) : pressed;
    }
    return float2(depth, pressed);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void tracksMain(uint3 id : SV_DispatchThreadID)
{
    Frame* frame = push.frame;
    uint index = id.x;
    uint texelCount = TRACK_TEXELS * TRACK_TEXELS;
    if (index >= 2 * texelCount)
    {
        return;
    }
    bool isFar = index >= texelCount;
    int2 origin = isFar ? frame->tracks.farOrigin : frame->tracks.origin;
    int2 lastOrigin = isFar ? frame->tracks.farLastOrigin : frame->tracks.lastOrigin;
    float texel = isFar ? frame->tracks.farTexel : frame->tracks.texel;
    // The world cell this texel holds: the one in the map whose coordinates match it modulo the map.
    int n = int(TRACK_TEXELS);
    uint inMap = index - (isFar ? texelCount : 0);
    int2 slot = int2(inMap % TRACK_TEXELS, inMap / TRACK_TEXELS);
    int2 cell = origin + ((slot - origin) % n + n) % n;
    float2 centre = (float2(cell) + 0.5) * texel;

    float2* texels = buffers()->tracks;
    float2 held = texels[index];
    // One that was not in the map last frame held another cell: the near map's starts from what the far map kept
    // there, so a track it scrolled past and back over is still there.
    int2 before = cell - lastOrigin;
    if (frame->tracks.fresh != 0 || any(before < 0) || any(before >= n))
    {
        held = isFar || frame->tracks.fresh != 0 ? float2(0.0) : farTrackKept(frame, centre);
    }

    for (uint i = 0; i < frame->tracks.count; i++)
    {
        float4 path = frame->tracks.paths[i];
        float4 size = frame->tracks.sizes[i];
        // How far the texel is from the path, and how far along it.
        float2 along = path.zw - path.xy;
        float length2 = dot(along, along);
        float t = length2 > 1e-8 ? saturate(dot(centre - path.xy, along) / length2) : 0.0;
        float reach = max(size.x, texel * 0.75);
        float off = distance(centre, path.xy + along * t) / max(reach, 1e-3);
        if (off >= 1.0)
        {
            continue;
        }
        float above = lerp(size.z, size.w, t);
        float touch = 1.0 - saturate(above / TRACK_TOUCH);
        float press = size.y * (size.x / reach) * touch * (1.0 - smoothstep(0.55, 1.0, off));
        if (press > 1e-4)
        {
            held = float2(max(held.x, press), frame->time);
        }
    }
    texels[index] = held;
}
