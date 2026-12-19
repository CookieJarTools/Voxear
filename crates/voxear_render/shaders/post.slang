// Post-processing, as fullscreen passes over the HDR image:
// fog, TAA, depth of field, motion blur, the bloom chain, the composite
// (exposure, grading, tonemapping, vignette, lens effects, dither) and
// the finish (FXAA or sharpening). Each pass reads textures named in
// push.textures; see src/post_passes.rs for the order.

#include "atmosphere.slang"
#include "common.slang"
#include "distortion_shapes.slang"
#include "ddgi_sample.slang"
#include "look_custom.slang"
#include "volume.slang"

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
static const uint BLOOM_LEVELS = 6;

struct PostOut
{
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

[shader("vertex")]
PostOut postVertex(uint vertexId : SV_VertexID)
{
    PostOut o;
    float2 ndc = fullscreenNdc(vertexId);
    o.position = float4(ndc, 0.0, 1.0);
    o.uv = ndc * 0.5 + 0.5;
    return o;
}

float4 sampleLinear(uint texture, float2 uv)
{
    return textures[NonUniformResourceIndex(texture)].SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], uv, 0.0);
}

// The size of an image, as passes after TAA upscales work at the output's
// size rather than the size the scene was drawn at.
int2 sizeOf(uint texture)
{
    uint width;
    uint height;
    textures[NonUniformResourceIndex(texture)].GetDimensions(width, height);
    return int2(width, height);
}

float4 load(uint texture, int2 pixel)
{
    int2 size = sizeOf(texture);
    return textures[NonUniformResourceIndex(texture)].Load(int3(clamp(pixel, int2(0), size - 1), 0));
}

float luminance(float3 color)
{
    return dot(color, LUMA);
}

// ---------------------------------------------------------------- Fog

// Exponential height fog, integrated along each view ray, glowing towards the
// sun. The sky is left alone: it already fades into the horizon.
[shader("fragment")]
float4 fogFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    float depth = load(push.textures.x, int2(input.position.xy)).r;
    if (depth <= 0.0)
    {
        discard;
    }
    float4 point = transform(frame->invViewProj, float4(input.uv * 2.0 - 1.0, depth, 1.0));
    float3 eye = eyeRay(frame, input.uv * 2.0 - 1.0).origin;
    float3 ray = point.xyz / point.w - eye;
    float distance = length(ray);
    float3 direction = ray / distance;

    float amount = 1.0 - heightFogThrough(frame, eye, ray);

    // The glow is the sun's light the fog scatters: shaded where the voxels stand in the sun's way along the ray.
    float glow = pow(saturate(dot(direction, -frame->sunDirection)), 8.0) * frame->post.fogSunGlow;
    if (glow > 0.0)
    {
        glow *= voxelSunLitAlong(frame, eye, direction, distance, input.position.xy);
    }
    float3 color = (fogColourToward(frame, direction) + frame->sunColor * glow * 0.15) * fogOpenness(frame, point.xyz / point.w);
    // What falls from weather far off, between here and there, as the sky pass draws it: in front of the fog, which
    // lies mostly low and near, so it is the same over the ground as over the sky; and seen from above the clouds,
    // behind those in front of it.
    float4 curtain = weatherCurtain(frame, direction, distance, input.uv);
    if (curtain.a < 1.0)
    {
        Clouds clouds = frame->lighting.clouds;
        if (levelHeight(frame, frame->cameraPosition) >= clouds.base && clouds.cover > 0.0 && clouds.view != NO_TEXTURE)
        {
            float clear = sampleLinear(clouds.view, cloudsUv(frame, input.uv)).a;
            curtain = float4(curtain.rgb * clear, 1.0 - (1.0 - curtain.a) * clear);
        }
        float kept = (1.0 - saturate(amount)) * curtain.a;
        color = (curtain.rgb + color * saturate(amount) * curtain.a) / max(1.0 - kept, 1e-5);
        amount = 1.0 - kept;
    }
    return float4(color, saturate(amount));
}

// Volumetric fog, as the volume passes (volumetric.slang) worked it out,
// laid over the scene: what the fog adds, and the scene through it as
// premultiplied alpha. Beyond the volume's reach, the height fog above
// carries on from where it ends; the sky gets the volume's whole depth.
// textures: x depth, y the integrated volume.
[shader("fragment")]
float4 volumetricFogFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    float far = frame->post.fogVolumeFar;
    float depth = load(push.textures.x, int2(input.position.xy)).r;
    if (depth <= 0.0)
    {
        // A camera's colour background, drawn already, stays unfogged.
        if (push.textures.z != 0)
        {
            discard;
        }
        float4 sky = volumeAt(push.textures.y, input.uv, far, far);
        return float4(sky.rgb, 1.0 - sky.a);
    }
    float viewDepth = viewDepthOf(frame, depth);
    float4 fog = volumeAt(push.textures.y, input.uv, min(viewDepth, far), far);
    if (viewDepth <= far)
    {
        return float4(fog.rgb, 1.0 - fog.a);
    }

    // The height fog from the volume's far side on: its share over the whole
    // ray, less its share over the part the volume covers.
    float4 point = transform(frame->invViewProj, float4(input.uv * 2.0 - 1.0, depth, 1.0));
    float3 eye = eyeRay(frame, input.uv * 2.0 - 1.0).origin;
    float3 ray = point.xyz / point.w - eye;
    // An orthographic camera's rays start at the near plane, a perspective camera's at the camera.
    float start = isOrthographic(frame) ? frame->near : 0.0;
    float throughAll = heightFogThrough(frame, eye, ray);
    float throughNear = heightFogThrough(frame, eye, ray * ((far - start) / (viewDepth - start)));
    float beyond = 1.0 - throughAll / max(throughNear, 1e-6);
    float glow = pow(saturate(dot(normalize(ray), -frame->sunDirection)), 8.0) * frame->post.fogSunGlow;
    float3 beyondColor = (fogColourToward(frame, normalize(ray)) + frame->sunColor * glow * 0.15) * beyond;
    return float4(fog.rgb + fog.a * beyondColor, 1.0 - fog.a * (1.0 - beyond));
}

// ---------------------------------------------------------------- TAA

// Clipping and blending happen in a tonemapped space, so one bright pixel
// cannot dominate its neighbourhood (less flicker on highlights).
float3 compress(float3 c)
{
    // Nothing that is not a number goes in: kept in the history, it would stay from frame to frame and spread
    // through the picture as the history is read from beside it.
    c = select(isnan(c) || isinf(c), float3(0.0), c);
    return c / (1.0 + max(c.r, max(c.g, c.b)));
}

float3 expand(float3 c)
{
    return c / max(1.0 - max(c.r, max(c.g, c.b)), 1e-4);
}

float3 toYCoCg(float3 c)
{
    return float3(dot(c, float3(0.25, 0.5, 0.25)), dot(c, float3(0.5, 0.0, -0.5)), dot(c, float3(-0.25, 0.5, -0.25)));
}

float3 fromYCoCg(float3 c)
{
    return float3(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

float3 clipToBox(float3 history, float3 low, float3 high)
{
    float3 centre = (low + high) * 0.5;
    float3 extent = (high - low) * 0.5 + 1e-5;
    float3 offset = history - centre;
    float3 units = abs(offset / extent);
    float largest = max(units.x, max(units.y, units.z));
    return largest > 1.0 ? centre + offset / largest : history;
}

// Catmull-Rom history lookup from nine bilinear taps: sharper than plain
// bilinear, so TAA does not soften the image over time.
float3 sampleHistory(uint texture, float2 uv, float2 size)
{
    float2 position = uv * size;
    float2 base = floor(position - 0.5) + 0.5;
    float2 f = position - base;
    float2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    float2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    float2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    float2 w3 = f * f * (-0.5 + 0.5 * f);
    float2 w12 = w1 + w2;
    float2 p0 = (base - 1.0) / size;
    float2 p3 = (base + 2.0) / size;
    float2 p12 = (base + w2 / w12) / size;
    float3 result = 0.0;
    result += sampleLinear(texture, float2(p0.x, p0.y)).rgb * w0.x * w0.y;
    result += sampleLinear(texture, float2(p12.x, p0.y)).rgb * w12.x * w0.y;
    result += sampleLinear(texture, float2(p3.x, p0.y)).rgb * w3.x * w0.y;
    result += sampleLinear(texture, float2(p0.x, p12.y)).rgb * w0.x * w12.y;
    result += sampleLinear(texture, float2(p12.x, p12.y)).rgb * w12.x * w12.y;
    result += sampleLinear(texture, float2(p3.x, p12.y)).rgb * w3.x * w12.y;
    result += sampleLinear(texture, float2(p0.x, p3.y)).rgb * w0.x * w3.y;
    result += sampleLinear(texture, float2(p12.x, p3.y)).rgb * w12.x * w3.y;
    result += sampleLinear(texture, float2(p3.x, p3.y)).rgb * w3.x * w3.y;
    return max(result, 0.0);
}

// textures: x current HDR, y last frame's result, z velocity, w depth.
// How much less history TAA keeps on a mirror while the camera moves. Its
// history follows where the surface moved, but a mirror's reflection moves
// as what it shows, so moving, the old reflection dragged across the new in
// streaks; still, the mirror keeps its whole history and stays steady.
// Smooth surfaces as reflections see them, by the depth passes' roughness.
static const float MIRROR_MOVING_KEEP = 0.4;

float mirrorKeep(Frame* frame, int2 pixel)
{
    if (frame->post.surfaceTexture == NO_TEXTURE || frame->post.cameraMotion <= 0.0)
    {
        return 1.0;
    }
    float roughness = textures[NonUniformResourceIndex(frame->post.surfaceTexture)].Load(int3(pixel, 0)).b;
    float mirror = saturate(1.0 - roughness / max(frame->post.reflectionMaxRoughness, 1e-3));
    return lerp(1.0, MIRROR_MOVING_KEEP, mirror * frame->post.cameraMotion);
}

// How much of its history TAA keeps on what moves on its own, beyond the camera's motion: leaves swaying, a crowd
// walking. Each frame the history is read a fraction of a pixel off where it lay, and a little of its detail goes
// with it; kept in full under a sway of a fraction of a pixel a frame, a crown of leaves blurred to a smear and the
// shadows on it trailed. A camera moving over still things keeps it all.
static const float OWN_MOTION_KEEP = 0.85;
// The motion of its own, in pixels a frame, at which a surface keeps OWN_MOTION_KEEP.
static const float OWN_MOTION_PIXELS = 0.25;

// How far, in pixels, the surface drawn at `pixel` (`size` of them across) moved on its own since last frame: its
// `velocity` less what the camera's motion alone does to a still point at its depth.
float ownMotion(Frame* frame, int2 pixel, float2 size, float2 velocity, float depth)
{
    float2 ndc = (float2(pixel) + 0.5) / size * 2.0 - 1.0;
    float4 world = transform(frame->invViewProj, float4(ndc, depth, 1.0));
    world /= world.w;
    float4 now = transform(frame->unjitteredViewProj, world);
    float4 before = transform(frame->prevViewProj, world);
    if (now.w <= 0.0 || before.w <= 0.0)
    {
        return 0.0;
    }
    float2 still = (now.xy / now.w - before.xy / before.w) * 0.5;
    return length((velocity - still) * size);
}

// How much of its history a pixel keeps for what moves on its own there, `own` pixels a frame (ownMotion).
float ownMotionKeep(float own)
{
    return lerp(1.0, OWN_MOTION_KEEP, saturate(own / OWN_MOTION_PIXELS));
}

// How far from its neighbours' mean colour a pixel's history may lie and be kept, in their deviations: a little
// while what it shows moves, more where it stands still on the screen. Far voxels a pixel or two across turn their lit
// tops and shaded sides to the jitter by turns, whole bricks at once, and a narrow box threw their history away each
// frame, so a still view of far ground shimmered; a wide one while moving would trail. The sky moves with its clouds
// and keeps the narrow box.
static const float HISTORY_CLIP_MOVING = 1.25;
static const float HISTORY_CLIP_STILL = 2.5;
// How fast, in pixels a frame, a surface moves across the screen by when it is clipped as moving.
static const float HISTORY_CLIP_SPEED = 4.0;

// How much of its history TAA keeps, and how near its neighbours' colour, where flat particles moved fast across a
// pixel's tile, from its mark in particleMotion (particles.slang's motionMain): they draw no motion of their own, so
// the history behind a spark would otherwise be read from where the scene was, without it, and fade it to a faint
// dot, or keep it smeared along its way.
// `push.level` is 1 when they were marked.
static const float PARTICLE_MOTION_KEEP = 0.15;
static const float PARTICLE_MOTION_CLIP = 0.75;

float particleMotionAt(Frame* frame, int2 pixel)
{
    uint at = push.level != 0 ? particleMotionTile(frame, pixel) : PARTICLE_MOTION_TILES;
    return at < PARTICLE_MOTION_TILES ? float(buffers()->particleMotion[at]) / 255.0 : 0.0;
}

// Where something moved on its own across a pixel, its history holds it; once it has moved off, the pixel shows what
// stands still behind it, and that still pixel's wide box kept the old colour as a ghost: a damage number rising left a
// grey copy of itself on the wall below it for half a second. TAA marks in its history's alpha how much a pixel moved
// on its own, fading over ten frames or so after; a pixel whose history is marked and which hardly moves on its own now
// is one just uncovered, and takes a narrow box and keeps less of its history until the mark has faded. Leaves swaying
// by a fraction of a pixel still move on their own, a little more one frame than the next, and are not taken for it.
static const float UNCOVERED_KEEP = 0.5;
static const float UNCOVERED_CLIP = 0.75;
// How much of its mark a pixel's history keeps each frame.
static const float MARK_FADE = 0.85;

// How much a pixel moves on its own, `own` pixels a frame, as TAA marks it in its history.
float movedMark(float own)
{
    return saturate(own / OWN_MOTION_PIXELS);
}

// How much a pixel was just uncovered, from its history's mark and how much it moves on its own now: in full for the
// first four frames or so after something moved off it, none after ten.
float uncoveredBy(float was, float moving)
{
    return saturate((was - 0.2) / 0.4) * saturate(1.0 - moving * 4.0);
}

// What a pixel marks in its history: how much it moves on its own now, or its history's mark, fading.
float markOf(float moving, float was)
{
    return max(moving, was * MARK_FADE);
}

float historyClip(float depth, float own, float speed)
{
    float still = (1.0 - saturate(own / OWN_MOTION_PIXELS)) * (1.0 - saturate(speed / HISTORY_CLIP_SPEED));
    return depth > 0.0 ? lerp(HISTORY_CLIP_MOVING, HISTORY_CLIP_STILL, still) : HISTORY_CLIP_MOVING;
}

// The drawn pixel under an output pixel's middle, when TAA upscales.
int2 mirrorPixel(Frame* frame, float2 uv)
{
    return int2(uv * float2(frame->viewport));
}

[shader("fragment")]
float4 taaFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    int2 pixel = int2(input.position.xy);
    float3 first = 0.0;
    float3 second = 0.0;
    float3 centre = 0.0;
    float nearest = 0.0;
    int2 nearestOffset = int2(0);
    for (int y = -1; y <= 1; y++)
    {
        for (int x = -1; x <= 1; x++)
        {
            float3 c = toYCoCg(compress(load(push.textures.x, pixel + int2(x, y)).rgb));
            first += c;
            second += c * c;
            centre = (x == 0 && y == 0) ? c : centre;
            // Reverse-Z: the largest depth is the nearest surface, whose motion wins at edges.
            float depth = load(push.textures.w, pixel + int2(x, y)).r;
            nearestOffset = depth > nearest ? int2(x, y) : nearestOffset;
            nearest = max(nearest, depth);
        }
    }
    float2 velocity = load(push.textures.z, pixel + nearestOffset).xy;
    float2 size = float2(frame->viewport);
    float own = ownMotion(frame, pixel + nearestOffset, size, velocity, nearest);
    float moving = movedMark(own);
    float2 historyUv = input.uv - velocity;
    if (frame->taaReset != 0 || any(historyUv < 0.0) || any(historyUv > 1.0))
    {
        return float4(expand(fromYCoCg(centre)), moving);
    }

    float3 mean = first / 9.0;
    float3 deviation = sqrt(max(second / 9.0 - mean * mean, 0.0));
    float3 history = toYCoCg(compress(sampleHistory(push.textures.y, historyUv, size)));
    float was = sampleLinear(push.textures.y, historyUv).a;
    float uncovered = uncoveredBy(was, moving);
    float speed = length(velocity * size);
    float sparks = particleMotionAt(frame, pixel);
    float clip = lerp(historyClip(nearest, own, speed), UNCOVERED_CLIP, uncovered);
    clip = lerp(clip, PARTICLE_MOTION_CLIP, sparks);
    history = clipToBox(history, mean - clip * deviation, mean + clip * deviation);

    // Keep less history when things move fast, so motion stays crisp, where they move on their own, and where they
    // just moved off.
    float keep = frame->post.taaHistory * lerp(1.0, 0.8, saturate(speed / 32.0)) * mirrorKeep(frame, pixel);
    keep *= ownMotionKeep(own) * lerp(1.0, PARTICLE_MOTION_KEEP, sparks) * lerp(1.0, UNCOVERED_KEEP, uncovered);
    return float4(expand(fromYCoCg(lerp(centre, history, keep))), markOf(moving, was));
}

// TAA that upscales: the scene drawn smaller than the output, each output
// pixel built from the drawn pixels round it, weighted by how near their
// samples fell this frame, jittered as they are, and from the history,
// which holds what earlier frames' jitter found. Where no sample fell near
// a pixel this frame, it keeps more of its history. textures: x the drawn
// scene, y last frame's output, z velocity and w depth, both as drawn.
[shader("fragment")]
float4 taaUpscaleFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    float2 drawnSize = float2(sizeOf(push.textures.x));
    // How many output pixels a drawn one spans: samples are weighed by how far they fell from this pixel in output
    // pixels, not drawn ones. Weighed by drawn pixels, each frame's colour here was a blur of its neighbours over
    // about one and a half output pixels at three fifths' size, and the history built from those frames could not be
    // sharper: a character close by, and the ivy on a wall, came out smeared.
    float2 across = float2(sizeOf(push.textures.y)) / drawnSize;
    // Where this output pixel's middle lies among the drawn pixels.
    float2 at = input.uv * drawnSize;
    int2 base = int2(floor(at));
    float3 sum = 0.0;
    float weights = 0.0;
    float nearestWeight = 0.0;
    float3 first = 0.0;
    float3 second = 0.0;
    float nearest = 0.0;
    int2 nearestPixel = base;
    for (int y = -1; y <= 1; y++)
    {
        for (int x = -1; x <= 1; x++)
        {
            int2 pixel = base + int2(x, y);
            float3 c = toYCoCg(compress(load(push.textures.x, pixel).rgb));
            // Where the drawn pixel's sample fell, its jitter taken out, in drawn pixels and in output ones. How
            // much of this frame a pixel takes still goes by drawn pixels, so it keeps as much history as before.
            float2 offset = float2(pixel) + 0.5 - frame->jitter - at;
            float2 spread = offset * across;
            float weight = exp(-2.29 * dot(spread, spread));
            sum += c * weight;
            weights += weight;
            nearestWeight = max(nearestWeight, exp(-2.29 * dot(offset, offset)));
            first += c;
            second += c * c;
            float depth = load(push.textures.w, pixel).r;
            nearestPixel = depth > nearest ? pixel : nearestPixel;
            nearest = max(nearest, depth);
        }
    }
    float3 current = sum / max(weights, 1e-5);
    float2 velocity = load(push.textures.z, nearestPixel).xy;
    float own = ownMotion(frame, nearestPixel, drawnSize, velocity, nearest);
    float moving = movedMark(own);
    float2 historyUv = input.uv - velocity;
    if (frame->taaReset != 0 || any(historyUv < 0.0) || any(historyUv > 1.0))
    {
        return float4(expand(fromYCoCg(current)), moving);
    }
    float3 mean = first / 9.0;
    float3 deviation = sqrt(max(second / 9.0 - mean * mean, 0.0));
    float2 outputSize = float2(sizeOf(push.textures.y));
    float3 history = toYCoCg(compress(sampleHistory(push.textures.y, historyUv, outputSize)));
    float was = sampleLinear(push.textures.y, historyUv).a;
    float uncovered = uncoveredBy(was, moving);
    float speed = length(velocity * outputSize);
    float sparks = particleMotionAt(frame, nearestPixel);
    float clip = lerp(historyClip(nearest, own, speed), UNCOVERED_CLIP, uncovered);
    clip = lerp(clip, PARTICLE_MOTION_CLIP, sparks);
    history = clipToBox(history, mean - clip * deviation, mean + clip * deviation);

    float keep = frame->post.taaHistory * lerp(1.0, 0.8, saturate(speed / 32.0)) * mirrorKeep(frame, mirrorPixel(frame, input.uv));
    keep *= ownMotionKeep(own) * lerp(1.0, PARTICLE_MOTION_KEEP, sparks) * lerp(1.0, UNCOVERED_KEEP, uncovered);
    // A sample right on the pixel counts in full; one a pixel away, hardly.
    float fresh = (1.0 - keep) * nearestWeight;
    return float4(expand(fromYCoCg(lerp(history, current, fresh))), markOf(moving, was));
}

// ---------------------------------------------------------------- Depth of field

float linearDepth(float depth)
{
    return viewDepthOf(push.frame, depth);
}

// Blur radius in pixels, scaled from 1080p to the current resolution.
float circleOfConfusion(float depth)
{
    Frame* frame = push.frame;
    float distance = linearDepth(depth);
    // With the far blur off, only what is nearer than the focus blurs.
    if (frame->post.dofFar == 0 && distance >= frame->post.dofFocus)
    {
        return 0.0;
    }
    float blur = abs(1.0 - frame->post.dofFocus / distance) * 24.0 / max(frame->post.dofAperture, 0.5);
    return min(blur, frame->post.dofMaxBlur) * float(frame->viewport.y) / 1080.0;
}

// A gather over a golden-angle spiral. Nearer samples blur over this pixel;
// farther ones only count as far as this pixel's own blur reaches, so sharp
// foreground edges do not smear into a blurry background.
[shader("fragment")]
float4 dofFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    int2 pixel = int2(input.position.xy);
    float centreDepth = load(push.textures.y, pixel).r;
    float centreBlur = circleOfConfusion(centreDepth);
    float radius = frame->post.dofMaxBlur * float(frame->viewport.y) / 1080.0;
    float3 sum = load(push.textures.x, pixel).rgb;
    float weight = 1.0;
    static const uint TAPS = 48;
    for (uint i = 1; i < TAPS; i++)
    {
        float r = sqrt(float(i) / float(TAPS)) * radius;
        float angle = float(i) * 2.39996323;
        int2 offset = int2(round(float2(cos(angle), sin(angle)) * r));
        float depth = load(push.textures.y, pixel + offset).r;
        float reach = depth >= centreDepth ? circleOfConfusion(depth) : min(circleOfConfusion(depth), centreBlur);
        float w = saturate(reach - r + 1.0);
        sum += load(push.textures.x, pixel + offset).rgb * w;
        weight += w;
    }
    return float4(sum / weight, 1.0);
}

// ---------------------------------------------------------------- Motion blur

// Samples along each pixel's motion, like a camera shutter.
[shader("fragment")]
float4 motionBlurFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    float2 velocity = load(push.textures.y, int2(input.position.xy)).xy * frame->post.motionBlur;
    float pixels = length(velocity * float2(frame->viewport));
    if (pixels < 0.5)
    {
        return load(push.textures.x, int2(input.position.xy));
    }
    velocity *= min(1.0, 40.0 / pixels);
    static const uint TAPS = 12;
    float3 sum = 0.0;
    for (uint i = 0; i < TAPS; i++)
    {
        sum += sampleLinear(push.textures.x, input.uv + velocity * ((float(i) + 0.5) / float(TAPS) - 0.5)).rgb;
    }
    return float4(sum / float(TAPS), 1.0);
}

// ---------------------------------------------------------------- Bloom

// The 13-tap downsample from Call of Duty: Advanced Warfare (Jimenez 2014).
// The first level weights each 2x2 group by brightness (Karis average) so a
// single very bright pixel cannot become a flickering blob.
// The frame debugger's view of an image: push.texture is a copy of one of its mips, push.textures.x
// which channels to show (0 for RGB, 1 to 4 for red, green, blue or alpha, as grey) and
// push.textures.y how much to scale them by, as float bits. Values show as they are held, so
// negative ones, as in motion vectors, show by their size.
[shader("fragment")]
float4 frameDebugFragment(PostOut input) : SV_Target
{
    float4 value = textures[NonUniformResourceIndex(push.texture)].SampleLevel(samplers[SAMPLER_NEAREST_CLAMP], input.uv, 0.0);
    value = abs(value) * asfloat(push.textures.y);
    float3 shown = push.textures.x == 0 ? value.rgb : float3(value[push.textures.x - 1]);
    return float4(saturate(shown), 1.0);
}

[shader("fragment")]
float4 bloomDownFragment(PostOut input) : SV_Target
{
    float2 texel = 1.0 / float2(push.size);
    float2 uv = input.uv;
    uint source = push.textures.x;
    float3 a = sampleLinear(source, uv + texel * float2(-2.0, -2.0)).rgb;
    float3 b = sampleLinear(source, uv + texel * float2(0.0, -2.0)).rgb;
    float3 c = sampleLinear(source, uv + texel * float2(2.0, -2.0)).rgb;
    float3 d = sampleLinear(source, uv + texel * float2(-1.0, -1.0)).rgb;
    float3 e = sampleLinear(source, uv + texel * float2(1.0, -1.0)).rgb;
    float3 f = sampleLinear(source, uv + texel * float2(-2.0, 0.0)).rgb;
    float3 g = sampleLinear(source, uv).rgb;
    float3 h = sampleLinear(source, uv + texel * float2(2.0, 0.0)).rgb;
    float3 i = sampleLinear(source, uv + texel * float2(-1.0, 1.0)).rgb;
    float3 j = sampleLinear(source, uv + texel * float2(1.0, 1.0)).rgb;
    float3 k = sampleLinear(source, uv + texel * float2(-2.0, 2.0)).rgb;
    float3 l = sampleLinear(source, uv + texel * float2(0.0, 2.0)).rgb;
    float3 m = sampleLinear(source, uv + texel * float2(2.0, 2.0)).rgb;

    float3 groups[5] = { (d + e + i + j) * 0.25, (a + b + f + g) * 0.25, (b + c + g + h) * 0.25, (f + g + k + l) * 0.25, (g + h + l + m) * 0.25 };
    float weights[5] = { 0.5, 0.125, 0.125, 0.125, 0.125 };
    float3 result = 0.0;
    float total = 0.0;
    for (uint n = 0; n < 5; n++)
    {
        float w = weights[n] * (push.level == 0 ? 1.0 / (1.0 + luminance(groups[n])) : 1.0);
        result += groups[n] * w;
        total += w;
    }
    return float4(result / total, 1.0);
}

// A 3x3 tent upsample of the smaller level, added onto the larger one.
[shader("fragment")]
float4 bloomUpFragment(PostOut input) : SV_Target
{
    float2 texel = 1.0 / float2(push.size);
    uint source = push.textures.x;
    float2 uv = input.uv;
    float3 sum = sampleLinear(source, uv).rgb * 4.0;
    sum += (sampleLinear(source, uv + float2(texel.x, 0.0)).rgb + sampleLinear(source, uv - float2(texel.x, 0.0)).rgb) * 2.0;
    sum += (sampleLinear(source, uv + float2(0.0, texel.y)).rgb + sampleLinear(source, uv - float2(0.0, texel.y)).rgb) * 2.0;
    sum += sampleLinear(source, uv + texel).rgb + sampleLinear(source, uv - texel).rgb;
    sum += sampleLinear(source, uv + float2(texel.x, -texel.y)).rgb + sampleLinear(source, uv + float2(-texel.x, texel.y)).rgb;
    return float4(sum / 16.0 * push.frame->post.bloomScatter, 1.0);
}

// ---------------------------------------------------------------- Tonemapping

// AgX by Troy Sobotka, in the widely used polynomial form. Matrices are
// written as their columns.
float3 agxCurve(float3 x)
{
    float3 x2 = x * x;
    float3 x4 = x2 * x2;
    return 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
}

float3 agx(float3 c, float contrast, float saturation)
{
    float3 v = float3(0.842479062253094, 0.0423282422610123, 0.0423756549057051) * c.r
        + float3(0.0784335999999992, 0.878468636469772, 0.0784336) * c.g
        + float3(0.0792237451477643, 0.0791661274605434, 0.879142973793104) * c.b;
    static const float MIN_EV = -12.47393;
    static const float MAX_EV = 4.026069;
    v = (clamp(log2(max(v, 1e-10)), MIN_EV, MAX_EV) - MIN_EV) / (MAX_EV - MIN_EV);
    v = agxCurve(v);
    // The "look": contrast and saturation in AgX's own space.
    v = pow(max(v, 0.0), contrast);
    float l = luminance(v);
    v = l + saturation * (v - l);
    float3 o = float3(1.19687900512017, -0.0528968517574562, -0.0529716355144438) * v.r
        + float3(-0.0980208811401368, 1.15190312990417, -0.0980434501171241) * v.g
        + float3(-0.0990297440797205, -0.0989611768448433, 1.15107367264116) * v.b;
    return pow(max(o, 0.0), 2.2);
}

// Narkowicz's fit of the ACES filmic curve.
float3 aces(float3 x)
{
    return saturate((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14));
}

// Khronos PBR Neutral: true material colours up to the highlights.
float3 pbrNeutral(float3 color)
{
    static const float START = 0.76;
    static const float DESATURATION = 0.15;
    float x = min(color.r, min(color.g, color.b));
    color -= x < 0.08 ? x - 6.25 * x * x : 0.04;
    float peak = max(color.r, max(color.g, color.b));
    if (peak < START)
    {
        return color;
    }
    float d = 1.0 - START;
    float newPeak = 1.0 - d * d / (peak + d - START);
    color *= newPeak / peak;
    float g = 1.0 - 1.0 / (DESATURATION * (peak - newPeak) + 1.0);
    return lerp(color, float3(newPeak), g);
}

float3 tonemap(float3 color, Post post)
{
    switch (post.tonemapper)
    {
    case 0: return agx(color, post.tonemapContrast, post.tonemapSaturation);
    case 1: return aces(color);
    case 2: return saturate(pbrNeutral(color));
    case 3: return saturate(color / (1.0 + luminance(color)));
    default: return saturate(color);
    }
}

// ---------------------------------------------------------------- Composite

// Small, even shifts along blue-orange (temperature) and green-magenta
// (tint), keeping brightness unchanged.
float3 whiteBalance(float3 color, float temperature, float tint)
{
    float3 balanced = color * float3(1.0 + 0.1 * temperature + 0.05 * tint, 1.0 - 0.1 * tint, 1.0 - 0.1 * temperature + 0.05 * tint);
    return balanced * (luminance(color) / max(luminance(balanced), 1e-5));
}

float hash(float2 p)
{
    return frac(sin(dot(p, float2(12.9898, 78.233))) * 43758.5453);
}

// Interleaved gradient noise: well distributed, so dithering looks like fine grain.
float gradientNoise(float2 pixel, uint frameIndex)
{
    pixel += float(frameIndex % 64) * 5.588238;
    return frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715))));
}

float3 toSrgb(float3 c)
{
    return select(c <= 0.0031308, c * 12.92, 1.055 * pow(max(c, 0.0), 1.0 / 2.4) - 0.055);
}

float3 fromSrgb(float3 c)
{
    return select(c <= 0.04045, c / 12.92, pow((max(c, 0.0) + 0.055) / 1.055, 2.4));
}

// A colour, in sRGB, through a lookup table laid out as squares as wide as
// it is high, side by side: blue picks the square, red runs across it and
// green down it, black at the top left, as Unreal lays its tables out.
// Between squares the two either side are blended.
float3 gradeByLut(uint table, float3 color)
{
    uint width;
    uint height;
    textures[NonUniformResourceIndex(table)].GetDimensions(width, height);
    float n = float(max(height, 2));
    float3 scaled = color * (n - 1.0);
    float first = floor(scaled.b);
    float second = min(first + 1.0, n - 1.0);
    float across = (scaled.r + 0.5) / (n * n);
    float down = (scaled.g + 0.5) / n;
    Texture2D lut = textures[NonUniformResourceIndex(table)];
    float3 a = lut.SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], float2(across + first / n, down), 0.0).rgb;
    float3 b = lut.SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], float2(across + second / n, down), 0.0).rgb;
    return lerp(a, b, scaled.b - first);
}

// Breaks up banding in 8-bit output: noise of one code value, added in sRGB
// where the steps are even.
float3 dither(float3 color, float2 pixel, uint frameIndex)
{
    float noise = gradientNoise(pixel, frameIndex) - 0.5;
    return fromSrgb(toSrgb(color) + noise / 255.0);
}

// A whole-number hash of three numbers (pcg3d), for grain that has no pattern on any GPU.
uint3 grainHash(uint3 v)
{
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> 16u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

// Where the picture is read from for `uv` while the view breathes and wavers: swelling and sinking about its middle
// in a slow, uneven breath that never settles into a beat, and wavering in slow waves across it, more towards its
// edges, as though seen through heat.
float2 warped(float2 uv, Post post, float time, float aspect)
{
    float2 d = uv - 0.5;
    float t = time * post.warpSpeed * 6.2831853;
    float breath = sin(t) * 0.7 + sin(t * 0.37 + 1.3) * 0.3;
    d *= 1.0 - post.warpBreathing * breath;
    float edge = saturate(length(d * float2(aspect, 1.0)) * 1.6);
    float w = t * 4.0;
    float2 wave = float2(sin(uv.y * 9.0 + w + sin(uv.x * 4.0 + w * 0.3)), sin(uv.x * 7.0 - w * 0.8 + cos(uv.y * 5.0 - w * 0.2)));
    d += wave * post.warpWaver * float2(1.0 / aspect, 1.0) * (0.35 + 0.65 * edge);
    return d + 0.5;
}

// Film grain over a finished colour: specks `post.grainSize` pixels across, new each frame, grey or coloured, added
// where the eye sees it, strongest in the shadows and mid-tones.
float3 filmGrain(float3 color, float2 pixel, uint frameIndex, Post post)
{
    uint2 speck = uint2(pixel / max(post.grainSize, 1.0));
    float3 noise = float3(grainHash(uint3(speck, frameIndex))) / 4294967295.0 - 0.5;
    noise = lerp(noise.xxx, noise, post.grainColour);
    float3 seen = toSrgb(saturate(color));
    float strength = post.grain * 0.22 * (1.0 - 0.7 * smoothstep(0.35, 1.0, luminance(seen)));
    return fromSrgb(saturate(seen + noise * strength));
}

// The composite and the finish may draw into part of the output (the
// editor's Scene panel), so push.size holds where that part starts, to turn
// output pixels back into pixels of the view's own images.
int2 viewPixel(PostOut input)
{
    return int2(input.position.xy) - int2(push.size);
}

// How the eye sees in the dark: where light is fainter than about a
// twenty-fifth of daylight's, it sees more and more with its rods, which see
// no colour and see blue best. A moonlit scene, adapted to the dark, looks
// grey-blue all over, sky and all, rather than a dim day; a torchlit one
// keeps its colour but for its darkest corners. `light` is how bright the
// pixel is before exposure, `average` the scene as auto exposure metered
// it, `color` the pixel exposed, and `night` the exposure's own setting,
// off at 0.
float3 nightVision(float3 color, float light, float average, float night)
{
    static const float RODS_FROM = 0.002;
    float dark = min(light, average);
    float rods = saturate(log2(RODS_FROM / max(dark, 1e-7)) / 3.0) * night;
    float3 seen = luminance(color) * float3(0.72, 0.85, 1.1);
    return lerp(color, seen, rods * 0.85);
}

// How much brighter than the tonemapper's picture a pixel is shown on a
// display `ratio` times as bright as paper white, from how bright it was
// exposed (1 at paper white): not at all up to paper white, then more and
// more, towards `ratio` for the brightest. As `highlight_gain` in
// src/display.rs.
float highlightGain(float exposed, float ratio)
{
    float over = max(exposed - 1.0, 0.0);
    return 1.0 + max(ratio - 1.0, 0.0) * over / (over + max(ratio, 1.0));
}

// Chromatic distortion (src/post.rs's ScreenDistortion, src/distortion.rs): how far a pixel's picture is moved and
// how far apart its colours are read, both in uv.
struct Bend
{
    float2 move;
    float2 split;
};

// A number from 0 to 1 for a piece of the screen at a tick of the glitch.
float glitchRandom(uint2 piece, uint tick, uint salt)
{
    return float(grainHash(uint3(piece.x + salt * 7919u, piece.y, tick)).x) / 4294967295.0;
}

// Everything that bends the picture at `uv`: the lens toward the edges, the ring pulse out from the middle, the
// world's Distortions as the frame's distortion image has them, the glitch's torn pieces and the fringe. In blocks,
// each is read at the middle of its block of pixels, so the bend moves in steps.
// `distortion` is the frame's distortion image, or NO_TEXTURE: its rg how far each pixel's picture moves, its ba how
// far its colours split, both in uv.
Bend screenBend(float2 uv, Post post, Frame* frame, float aspect, uint distortion)
{
    Bend bend;
    bend.move = 0.0;
    bend.split = 0.0;
    float2 at = uv;
    if (post.distortionBlocks > 0.0)
    {
        float2 step = post.distortionBlocks / float2(frame->viewport);
        at = (floor(uv / step) + 0.5) * step;
    }
    float2 fromMiddle = (at - 0.5) * float2(aspect, 1.0);
    if (post.lens != 0.0)
    {
        // Read nearer the middle the farther out, so the middle swells; below 0 it pinches. Its colours part by a
        // share of the bend, as a lens's do toward its edges.
        float2 lens = -(at - 0.5) * post.lens * dot(fromMiddle, fromMiddle);
        bend.move += lens;
        bend.split += lens * post.split * 0.1;
    }
    if (post.pulse != 0.0)
    {
        float halfDiagonal = 0.5 * length(float2(aspect, 1.0));
        float out = length(fromMiddle) / halfDiagonal;
        float x = saturate(1.0 - abs(out - post.pulseRadius) / max(post.pulseWidth, 1e-3));
        float ring = x * x * (3.0 - 2.0 * x);
        float2 way = wayOf(fromMiddle) * float2(1.0 / aspect, 1.0);
        float2 pulse = -way * post.pulse * ring * 0.06;
        bend.move += pulse;
        bend.split += pulse * post.split * 0.3;
    }
    if (distortion != NO_TEXTURE && post.localDistortion > 0.0)
    {
        float4 local = sampleLinear(distortion, at) * post.localDistortion;
        bend.move += local.xy;
        bend.split += local.zw * post.split;
    }
    if (post.glitch > 0.0)
    {
        float size = max(post.glitchSize, 0.002);
        uint tick = uint(max(frame->time, 0.0) * post.glitchSpeed);
        float2 cell = post.glitchBlocks != 0 ? floor(fromMiddle / size + 1000.0) : float2(0.0, floor(at.y / size));
        uint2 piece = uint2(cell);
        if (glitchRandom(piece, tick, 0) < post.glitch * 0.5)
        {
            float shove = glitchRandom(piece, tick, 1) * 2.0 - 1.0;
            float2 torn = float2(shove * 0.06 * post.glitch, 0.0);
            bend.move += torn;
            bend.split += float2(0.004 + abs(shove) * 0.012, 0.0) * post.split;
        }
    }
    if (post.fringe != 0.0)
    {
        // Red toward the angle, blue away from it.
        bend.split -= float2(cos(post.fringeAngle) / aspect, -sin(post.fringeAngle)) * post.fringe * 0.01;
    }
    return bend;
}

// The picture at `uv` with its colours read `split` apart: red one way, blue the other; or a spectrum of seven hues
// along it, each channel weighted back to white, so where nothing differs it is as it was.
float3 splitRead(uint texture, float2 uv, float2 split, bool spectrum)
{
    if (!spectrum)
    {
        return float3(sampleLinear(texture, uv - split).r, sampleLinear(texture, uv).g, sampleLinear(texture, uv + split).b);
    }
    float3 total = 0.0;
    float3 weights = 0.0;
    for (int i = 0; i < 7; i++)
    {
        float t = float(i) / 3.0 - 1.0;
        float3 hue = saturate(1.0 - abs(t - float3(-0.667, 0.0, 0.667)));
        total += sampleLinear(texture, uv + split * t).rgb * hue;
        weights += hue;
    }
    return total / weights;
}

// A world Distortion (src/distortion.rs), as the frame's distortion image takes it.
struct DistortionOut
{
    float4 position : SV_Position;
    // Where in its quad, from -1 to 1 each way.
    float2 corner : CORNER;
    // Where its middle is on screen, in uv, and how far from the camera along its view.
    nointerpolation float2 middle : MIDDLE;
    nointerpolation float depth : DEPTH;
    // How far its radius reaches on screen, in uv up the screen.
    nointerpolation float reach : REACH;
    nointerpolation uint index : INDEX;
};

static const float2 DISTORTION_CORNERS[6] = { float2(-1.0, -1.0), float2(1.0, -1.0), float2(1.0, 1.0), float2(-1.0, -1.0), float2(1.0, 1.0), float2(-1.0, 1.0) };

// A corner of Distortion `vertexId / 6`'s quad: square to the camera, or lying on its Obj's plane.
[shader("vertex")]
DistortionOut distortionVertex(uint vertexId : SV_VertexID)
{
    Frame* frame = push.frame;
    Distortion d = buffers()->distortions[vertexId / 6];
    float2 corner = DISTORTION_CORNERS[vertexId % 6];
    float3 across = d.across;
    float3 up = d.up;
    float3 toEye = isOrthographic(frame) ? -frame->cameraForward : normalizeOr(frame->cameraPosition - d.center, -frame->cameraForward);
    float3 right = normalizeOr(cross(float3(0.0, 1.0, 0.0), -toEye), float3(1.0, 0.0, 0.0));
    float3 eyeUp = cross(-toEye, right);
    if (dot(across, across) == 0.0)
    {
        across = right;
        up = eyeUp;
    }
    float3 world = d.center + (across * corner.x + up * corner.y) * d.radius;
    DistortionOut o;
    o.position = transform(frame->viewProj, float4(world, 1.0));
    o.corner = corner;
    float4 middle = transform(frame->viewProj, float4(d.center, 1.0));
    float4 top = transform(frame->viewProj, float4(d.center + eyeUp * d.radius, 1.0));
    float w = max(middle.w, 1e-4);
    o.middle = middle.xy / w * 0.5 + 0.5;
    o.reach = max(abs(top.y / max(top.w, 1e-4) - middle.y / w) * 0.5, 1e-5);
    o.depth = clipViewDepth(frame, middle);
    o.index = vertexId / 6;
    if (clipViewDepth(frame, middle) <= frame->near * 0.5)
    {
        o.position = float4(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

// A Distortion's pixel of the frame's distortion image (added to what is there): rg how far the picture is moved,
// ba how far its colours split, both in uv. Nothing where the scene stands in front of it. push.textures.x is the
// scene's depth.
[shader("fragment")]
float4 distortionFragment(DistortionOut input) : SV_Target0
{
    Frame* frame = push.frame;
    Distortion d = buffers()->distortions[input.index];
    float2 corner = input.corner;
    if (d.blocks > 0.0)
    {
        corner = (floor(corner * d.blocks) + 0.5) / d.blocks;
    }
    float out = length(corner);
    if (out >= 1.0)
    {
        discard;
    }
    float behind = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(int2(input.position.xy), 0)).r;
    float gap = viewDepthOr(frame, behind, 1e4) - (input.depth - d.radius * 0.5);
    if (gap <= 0.0)
    {
        discard;
    }
    float soft = saturate(gap / max(d.radius * 0.25, 0.05));
    // Where the pixel is from its middle on screen, in shares of its radius, y down the screen as uv's runs: from its
    // quad when it faces the camera, so its blocks stay square; from the screen when it lies flat.
    float aspect = float(frame->viewport.x) / float(frame->viewport.y);
    float2 uv = input.position.xy / float2(frame->viewport);
    float2 from = float2(corner.x, -corner.y);
    if (dot(d.across, d.across) > 0.0)
    {
        from = (uv - input.middle) * float2(aspect, 1.0) / max(input.reach, 1e-5);
    }
    float2 move = distortionMove(d.shape, d.width, d.twist, d.phase, from, out, wayOf(from));
    move *= d.strength * input.reach * soft;
    move.x /= aspect;
    return float4(move, move * d.split);
}

// textures: x HDR colour, y bloom (or NO_TEXTURE), z the frame's distortion image (or NO_TEXTURE). push.output is 1 when
// this is the last pass, which then dithers.
[shader("fragment")]
float4 compositeFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    Post post = frame->post;
    float2 uv = input.uv;
    float aspect = float(frame->viewport.x) / float(frame->viewport.y);
    bool warping = post.warpBreathing > 0.0 || post.warpWaver > 0.0;
    if (warping)
    {
        uv = warped(uv, post, frame->time, aspect);
    }

    // Chromatic distortion: how far the picture is moved here, and how far its colours split apart.
    Bend bend = screenBend(uv, post, frame, aspect, push.textures.z);
    if (post.chromaticAberration > 0.0)
    {
        bend.split += (uv - 0.5) * post.chromaticAberration * 0.02;
    }
    bool bent = any(bend.move != 0.0) || any(bend.split != 0.0);
    float3 color;
    if (bent)
    {
        uv += bend.move;
        color = splitRead(push.textures.x, uv, bend.split, post.spectrum != 0);
    }
    else if (warping)
    {
        color = sampleLinear(push.textures.x, uv).rgb;
    }
    else
    {
        color = load(push.textures.x, viewPixel(input)).rgb;
    }
    if (post.distortionTintAmount > 0.0)
    {
        // Recoloured as much as it is bent, as bright as it was and a little brighter.
        float bentBy = saturate(length(bend.move * float2(aspect, 1.0)) * 25.0) * min(post.distortionTintAmount, 1.0);
        float3 tinted = luminance(color) * post.distortionTint / max(luminance(post.distortionTint), 1e-3);
        color = lerp(color, tinted * (1.0 + 0.5 * post.distortionTintAmount), bentBy);
    }

    if (post.bloomIntensity > 0.0 && push.textures.y != NO_TEXTURE)
    {
        // The upsample chain sums the levels weighted 1, scatter, scatter^2, ...
        float s = clamp(post.bloomScatter, 0.0, 0.999);
        float normalise = (1.0 - s) / (1.0 - pow(s, float(BLOOM_LEVELS)));
        float3 glow = sampleLinear(push.textures.y, uv).rgb * normalise;
        // Tinted, the glow takes the tint's colour at the same brightness, so a tint changes its colour only.
        glow *= post.bloomTint / max(dot(post.bloomTint, LUMA), 1e-3);
        color = lerp(color, glow, post.bloomIntensity);
    }

    float ev = post.autoExposure != 0 ? buffers()->exposure[0] : post.exposureCompensation;
    float light = luminance(color) * frame->exposure;
    color *= frame->exposure * exp2(ev);
    if (post.autoExposure != 0)
    {
        color = nightVision(color, light, buffers()->exposure[2], post.exposureNight);
    }

    color = whiteBalance(color, post.temperature, post.tint);
    color = 0.18 * pow(max(color, 0.0) / 0.18, post.gradingContrast);
    float l = luminance(color);
    color = max(l + post.gradingSaturation * (color - l), 0.0);

    // How bright the pixel is exposed, before tonemapping fits it to paper white, for an HDR display's highlights.
    float exposed = luminance(color);
    color = tonemap(color, post);
    color = post.gain * (color + post.lift * (1.0 - color));
    color = pow(max(color, 0.0), 1.0 / max(post.gamma, 0.01));
    if (post.lutTexture != NO_TEXTURE)
    {
        float3 graded = fromSrgb(gradeByLut(post.lutTexture, toSrgb(saturate(color))));
        color = lerp(color, graded, post.lutContribution);
    }

    if (post.vignette > 0.0)
    {
        float2 d = (uv - 0.5) * float2(lerp(1.0, aspect, post.vignetteRoundness), 1.0);
        float corner = length(float2(lerp(0.5, 0.5 * aspect, post.vignetteRoundness), 0.5));
        float shade = pow(saturate(length(d) / corner), 1.0 + 4.0 * (1.0 - post.vignetteSmoothness));
        color *= 1.0 - post.vignette * shade;
    }

    if (post.grain > 0.0)
    {
        color = filmGrain(color, input.position.xy, frame->frameIndex, post);
    }

    color = saturate(color);
    // A look pack's own shader has the last word on the picture.
    if (post.lookShader != 0)
    {
        LookInput seen;
        seen.color = color;
        seen.uv = uv;
        seen.size = float2(frame->viewport);
        seen.pixel = uv * seen.size;
        seen.time = frame->time;
        color = saturate(customLook(post.lookShader, seen));
    }
    // An HDR display shows highlights brighter than paper white, up to its peak.
    if (post.displayPeak > 1.0)
    {
        color *= highlightGain(exposed, post.displayPeak);
    }
    // A display image is dithered as the encode pass fits it to the window.
    if (push.output != 0 && post.displayImage == 0)
    {
        color = dither(color, input.position.xy, frame->frameIndex);
    }
    return float4(color, 1.0);
}

// ---------------------------------------------------------------- Finish

float perceivedLuma(float3 color)
{
    return sqrt(luminance(color));
}

// FXAA in its classic compact form: finds the edge direction from the
// corners' brightness and blurs along it.
float3 fxaa(uint source, float2 uv, float2 texel)
{
    float3 m = sampleLinear(source, uv).rgb;
    float lumaM = perceivedLuma(m);
    float lumaNW = perceivedLuma(sampleLinear(source, uv + texel * float2(-1.0, -1.0)).rgb);
    float lumaNE = perceivedLuma(sampleLinear(source, uv + texel * float2(1.0, -1.0)).rgb);
    float lumaSW = perceivedLuma(sampleLinear(source, uv + texel * float2(-1.0, 1.0)).rgb);
    float lumaSE = perceivedLuma(sampleLinear(source, uv + texel * float2(1.0, 1.0)).rgb);
    float lumaMin = min(lumaM, min(min(lumaNW, lumaNE), min(lumaSW, lumaSE)));
    float lumaMax = max(lumaM, max(max(lumaNW, lumaNE), max(lumaSW, lumaSE)));
    if (lumaMax - lumaMin < max(0.0312, lumaMax * 0.125))
    {
        return m;
    }
    float2 direction = float2(-((lumaNW + lumaNE) - (lumaSW + lumaSE)), (lumaNW + lumaSW) - (lumaNE + lumaSE));
    float reduce = max((lumaNW + lumaNE + lumaSW + lumaSE) * 0.03125, 1.0 / 128.0);
    float scale = 1.0 / (min(abs(direction.x), abs(direction.y)) + reduce);
    direction = clamp(direction * scale, -8.0, 8.0) * texel;
    float3 a = 0.5 * (sampleLinear(source, uv + direction * (1.0 / 3.0 - 0.5)).rgb + sampleLinear(source, uv + direction * (2.0 / 3.0 - 0.5)).rgb);
    float3 b = a * 0.5 + 0.25 * (sampleLinear(source, uv - direction * 0.5).rgb + sampleLinear(source, uv + direction * 0.5).rgb);
    float lumaB = perceivedLuma(b);
    return (lumaB < lumaMin || lumaB > lumaMax) ? a : b;
}

// Contrast-adaptive sharpening (AMD FidelityFX CAS): sharpens flat areas
// more than edges, so it restores texture detail without halos.
float3 sharpen(uint source, int2 pixel, float sharpness, float peak)
{
    float3 a = load(source, pixel + int2(-1, -1)).rgb;
    float3 b = load(source, pixel + int2(0, -1)).rgb;
    float3 c = load(source, pixel + int2(1, -1)).rgb;
    float3 d = load(source, pixel + int2(-1, 0)).rgb;
    float3 e = load(source, pixel).rgb;
    float3 f = load(source, pixel + int2(1, 0)).rgb;
    float3 g = load(source, pixel + int2(-1, 1)).rgb;
    float3 h = load(source, pixel + int2(0, 1)).rgb;
    float3 i = load(source, pixel + int2(1, 1)).rgb;
    float3 low = min(min(min(d, e), min(f, b)), h);
    low += min(min(low, a), min(min(c, g), i));
    float3 high = max(max(max(d, e), max(f, b)), h);
    high += max(max(high, a), max(max(c, g), i));
    // Measured in the picture's own range, paper white to the display's peak.
    float3 amount = sqrt(saturate(min(low, 2.0 * peak - high) / max(high, 1e-5)));
    float3 weight = amount * (-1.0 / lerp(8.0, 5.0, saturate(sharpness)));
    return clamp((b * weight + d * weight + f * weight + h * weight + e) / (1.0 + 4.0 * weight), 0.0, peak);
}

[shader("fragment")]
float4 finishFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    // push.level 1: a shader pack's finished picture, with neither FXAA nor sharpening, only dithered.
    float3 color = push.level != 0 ? load(push.textures.x, viewPixel(input)).rgb
        : frame->post.fxaa != 0
        ? fxaa(push.textures.x, input.uv, 1.0 / float2(frame->viewport))
        : sharpen(push.textures.x, viewPixel(input), frame->post.sharpness, max(frame->post.displayPeak, 1.0));
    // A display image is dithered as the encode pass fits it to the window.
    if (frame->post.displayImage != 0)
    {
        return float4(color, 1.0);
    }
    return float4(dither(color, input.position.xy, frame->frameIndex), 1.0);
}

// ---------------------------------------------------------------- Enlarge

// The picture drawn at a few pixels to the screen's many (src/pixels.rs), enlarged to the view with each drawn
// pixel a square block of whole screen pixels, nearest, never blurred. push.textures: the small picture, then the
// size of a drawn pixel in screen pixels, and where the view's first pixel falls in the small picture, in its pixels,
// as float bits: the snapped camera's remainder moves it by part of a drawn pixel.
//
// A camera drawn over what is under it (src/camera.rs) is laid the same way, at a size of 1 where it is not drawn in
// pixels, push.level its depth's texture plus one: where it drew nothing, at depth 0, what is under it shows.
[shader("fragment")]
float4 enlargeFragment(PostOut input) : SV_Target
{
    float size = asfloat(push.textures.y);
    float2 start = float2(asfloat(push.textures.z), asfloat(push.textures.w));
    float2 at = (float2(viewPixel(input)) + 0.5) / size + start;
    if (push.level != 0)
    {
        uint depth = push.level - 1;
        float2 share = at / float2(sizeOf(push.textures.x));
        if (load(depth, int2(floor(share * float2(sizeOf(depth))))).r <= 0.0)
        {
            discard;
        }
    }
    return float4(load(push.textures.x, int2(floor(at))).rgb, 1.0);
}

// ---------------------------------------------------------------- A camera's own finish

// A camera's background of one colour (src/camera.rs Background::Color), where it sees nothing: push.textures.x the
// depth, y to w the colour as light, float bits.
[shader("fragment")]
float4 backgroundFragment(PostOut input) : SV_Target
{
    if (load(push.textures.x, int2(input.position.xy)).r > 0.0)
    {
        discard;
    }
    // As bright on screen as the colour says, before the tonemap, whatever the camera's exposure.
    float3 color = float3(asfloat(push.textures.y), asfloat(push.textures.z), asfloat(push.textures.w));
    return float4(color / max(push.frame->exposure, 1e-6), 1.0);
}

// A camera without HDR: the light cut at what shows as white, drawn with the least of it and what is there.
[shader("fragment")]
float4 clampFragment(PostOut input) : SV_Target
{
    float white = 1.0 / max(push.frame->exposure, 1e-6);
    return float4(white, white, white, 1.0);
}

// ---------------------------------------------------------------- FSR

// FSR's exposure, a 1×1 picture: what the composite multiplies the scene by,
// in red, so FSR's own tonemapping, for what it keeps of each pixel, sees the
// scene as the picture shows it.
[shader("fragment")]
float4 fsrExposureFragment(PostOut input) : SV_Target
{
    Frame* frame = push.frame;
    Post post = frame->post;
    float ev = post.autoExposure != 0 ? buffers()->exposure[0] : post.exposureCompensation;
    return float4(frame->exposure * exp2(ev), 0.0, 0.0, 1.0);
}

// The scene as it is, copied before smoke and particles are drawn over it,
// for FSR's reactive mask.
[shader("fragment")]
float4 fsrCopyFragment(PostOut input) : SV_Target
{
    return load(push.textures.x, int2(input.position.xy));
}

// ---------------------------------------------------------------- Encode

// ST 2084's PQ curve: light from 0 to 1 for 0 to 10,000 nits, as a signal
// from 0 to 1. As `pq` in src/display.rs.
float3 pq(float3 light)
{
    static const float M1 = 2610.0 / 16384.0;
    static const float M2 = 2523.0 / 4096.0 * 128.0;
    static const float C1 = 3424.0 / 4096.0;
    static const float C2 = 2413.0 / 4096.0 * 32.0;
    static const float C3 = 2392.0 / 4096.0 * 32.0;
    float3 y = pow(saturate(light), M1);
    return pow((C1 + C2 * y) / (1.0 + C3 * y), M2);
}

// Linear BT.709 colours as BT.2020's.
float3 bt709ToBt2020(float3 c)
{
    return float3(
        dot(float3(0.6274039, 0.32928304, 0.04331306), c),
        dot(float3(0.06909729, 0.9195404, 0.01136232), c),
        dot(float3(0.01639144, 0.08801331, 0.8955952), c));
}

// The display image, linear BT.709 with 1 at paper white, fitted to the
// window (see src/display.rs). push.output says how: 0 SDR, 1 HDR10, 2
// scRGB. push.size holds paper white and the display's peak in nits, as
// floats' bits; push.level the frame, for dithering.
[shader("fragment")]
float4 encodeFragment(PostOut input) : SV_Target
{
    float3 color = max(load(push.textures.x, int2(input.position.xy)).rgb, 0.0);
    float paper = asfloat(push.size.x);
    float peak = asfloat(push.size.y) / paper;
    if (push.output == 1)
    {
        float3 signal = pq(clamp(bt709ToBt2020(color), 0.0, peak) * paper / 10000.0);
        // Ten bits a channel: noise of one code value breaks up banding in dark gradients.
        signal += (gradientNoise(input.position.xy, push.level) - 0.5) / 1023.0;
        return float4(saturate(signal), 1.0);
    }
    if (push.output == 2)
    {
        return float4(min(color, peak) * paper / 80.0, 1.0);
    }
    return float4(dither(saturate(color), input.position.xy, push.level), 1.0);
}
