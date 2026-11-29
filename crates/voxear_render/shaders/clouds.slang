// The sky's clouds (src/clouds.rs): a layer between two heights over the level's ground, shaped from the baked
// tiling noise the smoke is shaped from (smoke::noise_atlas), its round puffs their bodies and its swirls their
// wisps. Here is what everything reads of them: how thick the cloud is at a place, and how much of the sun gets
// through to a point under them, from the map the Cloud shadows pass draws. The passes that draw them are in
// sky.slang.

#pragma once

#include "common.slang"

// How much light a metre of the thickest cloud takes out, for a density of 1: a fair-weather cloud is opaque
// within a few tens of metres.
static const float CLOUD_THICK = 0.02;
// The baked noise's layout: 64 texels a side, each slice of depth a tile 66 wide of an atlas 528 across, with a
// period of 8.
static const float CLOUD_NOISE_SIDE = 64.0;
static const float CLOUD_NOISE_TILE = 66.0;
static const float CLOUD_NOISE_ATLAS = 528.0;
static const float CLOUD_NOISE_CELLS = 8.0;

// Clouds::kind.
static const uint CLOUDS_SOFT = 0;
static const uint CLOUDS_BLOCKS = 1;

// Whether the frame has clouds.
bool cloudsOn(Frame* frame)
{
    return frame->lighting.clouds.cover > 0.0 && frame->lighting.clouds.noise != NO_TEXTURE;
}

// The baked noise at `p`, period 8: swirls in red, green and blue, round puffs in alpha, each about a half.
float4 cloudNoise(Frame* frame, float3 p)
{
    Texture2D atlas = textures[NonUniformResourceIndex(frame->lighting.clouds.noise)];
    float3 t = frac(p / CLOUD_NOISE_CELLS) * CLOUD_NOISE_SIDE;
    float slice = floor(t.z);
    float next = fmod(slice + 1.0, CLOUD_NOISE_SIDE);
    let read = (float s) => atlas.SampleLevel(samplers[SAMPLER_LINEAR_CLAMP],
        (float2(fmod(s, 8.0), floor(s / 8.0)) * CLOUD_NOISE_TILE + 1.0 + t.xy + 0.5) / CLOUD_NOISE_ATLAS, 0.0);
    return lerp(read(slice), read(next), t.z - slice);
}

// A number from 0 to 1 for a cell of the plane, from whole numbers alone.
float cloudCell(int2 cell)
{
    uint h = uint(cell.x) * 0x8DA6B343u ^ uint(cell.y) * 0xD8163841u;
    h ^= h >> 16;
    h *= 0x7FEB352Du;
    h ^= h >> 15;
    h *= 0x846CA68Bu;
    h ^= h >> 16;
    return float(h >> 8) / 16777216.0;
}

// Smooth noise over the plane, from 0 to 1: where the sky has more cloud and where less.
float cloudPatches(float2 p)
{
    float2 base = floor(p);
    int2 cell = int2(base);
    float2 f = p - base;
    f = f * f * (3.0 - 2.0 * f);
    float a = cloudCell(cell);
    float b = cloudCell(cell + int2(1, 0));
    float c = cloudCell(cell + int2(0, 1));
    float d = cloudCell(cell + int2(1, 1));
    return lerp(lerp(a, b, f.x), lerp(c, d, f.x), f.y);
}

// How far the cloud of weather over a part of the level spreads past its reach: twice as far again, and this many
// metres more, so even a small storm sits in cloud several kilometres across. How wide the patches its ragged edge
// is drawn out and in by are, in metres.
static const float WEATHER_CLOUD_SPREAD = 2.0;
static const float WEATHER_CLOUD_METRES = 2500.0;
static const float WEATHER_CLOUD_PATCHES = 2200.0;

// What the weather over parts of the level adds to the clouds over `xz` in the world: how far it fills them in
// towards overcast, and how much heavier it makes them, each from 0 to 1. Over a storm the sky is overcast, as it
// adds; round it, the cloud thins out into the sky by its ragged edge and lightens as it goes, overcast at its edge,
// broken cloud and then a few scattered clouds, and none in a great storm's calm eye.
float2 cloudWeather(Frame* frame, float2 xz)
{
    float2 adds = 0.0;
    // Worked out for the first place near enough to need it: from -0.5 to 0.5, where the cloud reaches further out.
    float ragged = 2.0;
    for (uint i = 0; i < frame->sea.storms; i++)
    {
        float4 place = frame->sea.places[i];
        float distance = length(xz - place.xy);
        float spread = place.z * (1.0 + WEATHER_CLOUD_SPREAD) + WEATHER_CLOUD_METRES;
        if (distance >= spread * 1.25)
        {
            continue;
        }
        if (ragged > 1.0)
        {
            float2 at = levelXZ(frame, xz, 65536.0) / WEATHER_CLOUD_PATCHES;
            ragged = cloudPatches(at) * 0.65 + cloudPatches(at * 2.7 + 13.1) * 0.35 - 0.5;
        }
        // From where the place's own weather starts to fade (weatherShare) out to the spread's edge.
        float fades = place.z * 0.55;
        float beyond = (distance - fades) / (spread - fades) - ragged * 0.5;
        float around = 1.0 - smoothstep(0.0, 1.0, beyond);
        if (place.w > 0.0)
        {
            around *= smoothstep(place.w * 0.75, place.w * 1.25, distance / place.z);
        }
        float share = weatherShare(frame, i, xz);
        adds = max(adds, frame->sea.skies[i].xy * float2(max(share, around), max(share, around * around)));
    }
    return adds;
}

// Where the sky gathers its clouds over `at` in their own pattern, as wide fields that drift with them: in x, how far
// the clouds' cover is filled in or cleared there, from -1 to 1, over a dozen clouds' width and a few, so they come in
// fields and banks with clear sky between rather than spread evenly; in y, how big they grow there, from 0 for small
// clouds and wisps to 1 for great masses several times the size.
float2 cloudGathering(float2 at, float size)
{
    float wide = cloudPatches(at / (size * 13.0) + float2(7.3, 2.9)) * 0.62
        + cloudPatches(at / (size * 4.7) + float2(1.7, 8.1)) * 0.38;
    float big = cloudPatches(at / (size * 3.1) + float2(11.7, 4.3));
    return float2(clamp((wide - 0.5) * 2.6, -1.0, 1.0), smoothstep(0.3, 0.75, big));
}

// The wide fields that shape the clouds over `at` in their own pattern: cloudGathering's two, and in zw how far the
// noise is bent about there, over a couple of clouds' width, so no two are the same shape and its tiling never lines
// up. They change little over a cloud's height, so the steps towards the sun from one place can share them.
float4 cloudFields(float2 at, float size)
{
    float2 bend = at / (size * 1.9);
    return float4(cloudGathering(at, size), (float2(cloudPatches(bend + 3.7), cloudPatches(bend + 23.1)) - 0.5) * 1.2);
}

// How far inside a cloud `at` is in the clouds' own pattern, which drifts over the world, `height` of the way up the
// layer: 0 at a cloud's edge, 1 well inside, less than 0 outside. `q` is the place in the noise, and `weather` what
// the weather over this part of the level adds there (cloudWeather).
float cloudInside(Frame* frame, float2 at, float height, out float3 q, out float2 weather)
{
    return cloudInside(frame, at, height, cloudFields(at, frame->lighting.clouds.size), q, weather);
}

// As cloudInside, with the wide `fields` there (cloudFields) already worked out.
float cloudInside(Frame* frame, float2 at, float height, float4 fields, out float3 q, out float2 weather)
{
    Clouds clouds = frame->lighting.clouds;
    // Weather over this part of the level fills them in; a sky with no clouds of its own has them only there.
    weather = cloudWeather(frame, at + clouds.drift);
    float filled = weather.x;
    q = 0.0;
    if (clouds.cover <= 0.001 && filled <= 0.0)
    {
        return -1.0;
    }
    float2 gathering = fields.xy;
    // The sky's cover, more here and less there: as much either way as a fair sky has room for, and none of it under
    // an overcast one.
    float room = min(clouds.cover, 1.0 - clouds.cover);
    float cover = saturate(clouds.cover + gathering.x * (1.1 * room + 0.03));
    cover += (1.0 - cover) * filled;
    // Where the sky is clear, no noise need be read.
    if (cover < 0.04)
    {
        return -1.0;
    }
    // Below a quarter of the way up, a cloud keeps the outline it has there: the big ones all stand on the same flat
    // underside, as clouds that formed at one height do.
    q = float3(at.x, max(height, 0.25) * clouds.thickness, at.y) / clouds.size;
    q.xz += fields.zw;
    // Big round puffs with smaller ones on them.
    float body = cloudNoise(frame, q).a * 0.7 + cloudNoise(frame, q * 2.3 + 3.1).a * 0.3;
    // Where the clouds grow big, the puffs gather into masses over twice as wide, with the puffs on them.
    if (gathering.y > 0.0)
    {
        float masses = cloudNoise(frame, q * float3(0.43, 0.6, 0.43) + 5.7).a;
        body = lerp(body, masses * 0.75 + body * 0.25 + 0.05, gathering.y);
    }
    // Flat undersides and rounded tops: the higher, the less of each puff is cloud. Small clouds are low and flat,
    // great masses heap up to the layer's top.
    float threshold = lerp(0.82, 0.22, cover) + lerp(0.4, 0.12, gathering.y) * height * height;
    return (body - threshold) / 0.25;
}

// How much of a cube of a cloud built of them is cloud, from 0 for none to 1, for the cube `at` and `height` are in:
// every place in a cube is as the cube's middle is. A solid cube is all cloud or none; a soft one is the fainter the
// nearer its cloud's edge. `weather` is what the weather over this part of the level adds there.
float cloudCubeAt(Frame* frame, float2 at, float height, out float2 weather)
{
    Clouds clouds = frame->lighting.clouds;
    at = (floor(at / clouds.block) + 0.5) * clouds.block;
    height = (floor(height * clouds.thickness / clouds.block) + 0.5) * clouds.block / clouds.thickness;
    weather = 0.0;
    if (height <= 0.0 || height >= 1.0)
    {
        return 0.0;
    }
    float3 q;
    // Soft clouds lose their thin edges, so as much is left out here.
    float inside = cloudInside(frame, at, height, q, weather) - 0.2;
    if (inside <= 0.0)
    {
        return 0.0;
    }
    return clouds.softness > 0.0 ? saturate(0.15 + inside / (0.8 * clouds.softness)) : 1.0;
}

float cloudCubeAt(Frame* frame, float2 at, float height)
{
    float2 weather;
    return cloudCubeAt(frame, at, height, weather);
}

// How much light a metre of cloud takes out at `at` in the clouds' own pattern, `height` of the way up the layer
// from its undersides (0) to its tops (1): nothing outside clouds. `fine` adds the bites out of their edges, which
// their shadows and the light through them do without.
float cloudDensityIn(Frame* frame, float2 at, float height, bool fine)
{
    return cloudDensityIn(frame, at, height, fine, cloudFields(at, frame->lighting.clouds.size));
}

// As cloudDensityIn, with the wide `fields` (cloudFields) taken from near by: soft clouds alone.
float cloudDensityIn(Frame* frame, float2 at, float height, bool fine, float4 fields)
{
    Clouds clouds = frame->lighting.clouds;
    if (clouds.kind == CLOUDS_BLOCKS)
    {
        float2 weather;
        float cube = cloudCubeAt(frame, at, height, weather);
        return cube > 0.0 ? cube * clouds.density * CLOUD_THICK * (1.0 + weather.y) : 0.0;
    }
    if (height <= 0.0 || height >= 1.0)
    {
        return 0.0;
    }
    float3 q;
    float2 weather;
    // Drawn in a little the lower it goes under a quarter of the way up, so wisps too thin to reach the underside
    // hang above it.
    float inside = saturate(cloudInside(frame, at, height, fields, q, weather) - max(0.25 - height, 0.0) * 1.4);
    inside *= saturate(height / 0.06) * saturate((1.0 - height) / 0.15);
    if (inside <= 0.0)
    {
        return 0.0;
    }
    // Deeper in than the edge's bites reach, the cloud is whole.
    if (fine && inside < 0.65)
    {
        // Puffs a fifth the size and smaller ones again bitten out of the edge, which give it its cauliflower
        // outline.
        float puffs = cloudNoise(frame, q * 4.7 + 1.7).a;
        float small = cloudNoise(frame, q * 13.1 + 5.3).a;
        float bite = ((1.0 - puffs) * 0.6 + (1.0 - small) * 0.4) * 0.55;
        inside = saturate((inside - bite) / (1.0 - bite));
    }
    // Thick soon after the edge, and heavier under weather.
    return saturate(inside * 6.0) * clouds.density * CLOUD_THICK * (1.0 + weather.y);
}

// As cloudDensityIn, at `xz` in the world.
float cloudDensityAt(Frame* frame, float2 xz, float height, bool fine)
{
    return cloudDensityIn(frame, xz - frame->lighting.clouds.drift, height, fine);
}

// As cloudDensityAt, with the wide `fields` (cloudFields) taken from near by.
float cloudDensityAt(Frame* frame, float2 xz, float height, bool fine, float4 fields)
{
    return cloudDensityIn(frame, xz - frame->lighting.clouds.drift, height, fine, fields);
}

// ---------------------------------------------------------------- How they are lit

// How much light a bit of cloud scatters `toward` (the cosine of the angle between the way on and the way it is
// scattered), against an even spread's 1, for a forward lean `g` from -1 to 1.
float cloudLean(float g, float toward)
{
    float g2 = g * g;
    return (1.0 - g2) / pow(max(1.0 + g2 - 2.0 * g * toward, 1e-4), 1.5);
}

// How the clouds scatter the sun's light towards the eye looking `toward` the sun (the cosine of the angle between):
// mostly on forwards, so a thin edge in front of the sun shines silver, and some back towards it. `spread` from 1
// down evens it out, as light scattered again and again inside a cloud is.
float cloudPhase(float toward, float spread)
{
    return lerp(cloudLean(0.6 * spread, toward), cloudLean(-0.2 * spread, toward), 0.3);
}

// How much of the sun's light a bit of cloud gives back towards the eye, against the sun's own: `shade` is how much
// of the light the cloud between it and the sun takes out, `toward` how far the eye looks towards the sun, and
// `gloom` how heavy the weather makes the cloud. The light comes straight through, and scattered on inside the cloud,
// each time fainter, less taken out by the cloud in its way and less bent forwards: so a cloud's side away from the
// sun is dark but never black, its edge against the sun bright, and heavy cloud, which takes more, gives back less and
// spreads what it gives evenly, is a dull grey underneath with no bright edges.
float cloudSunlight(float shade, float toward, float gloom)
{
    return cloudSunlight(shade, cloudPhases(toward, gloom), gloom);
}

// How each of cloudSunlight's passes of light scatters towards the eye looking `toward` the sun, for clouds as heavy
// as `gloom`: the same all along a ray, so worked out once for it.
float3 cloudPhases(float toward, float gloom)
{
    float spread = 1.0 - 0.7 * gloom;
    return float3(cloudPhase(toward, spread), cloudPhase(toward, spread * 0.5), cloudPhase(toward, spread * 0.25));
}

// As cloudSunlight, with its passes' `phases` (cloudPhases).
float cloudSunlight(float shade, float3 phases, float gloom)
{
    float on = lerp(0.55, 0.32, gloom);
    float lit = exp(-shade) * phases.x + on * exp(-shade * 0.3) * phases.y + on * on * exp(-shade * 0.09) * phases.z;
    return min(lit, 4.5) * 0.8;
}

// The colour the clouds give back light in, linear: their own, greyed and darkened by the weather's `gloom`.
float3 cloudAlbedo(Frame* frame, float gloom)
{
    float3 own = frame->lighting.clouds.color;
    float grey = dot(own, float3(0.2126, 0.7152, 0.0722));
    return lerp(own, grey, 0.5 * gloom) * (1.0 - 0.3 * gloom);
}

// How heavy a cloud is, `heavy` being what the weather over its part of the level adds (cloudWeather's second): as
// heavy as the level's own weather makes every cloud, or more.
float cloudGloom(Frame* frame, float heavy)
{
    return max(frame->lighting.clouds.gloom, heavy);
}

// How much of the sun's light the clouds let through to `position`, from 0 to 1, read from the frame's map of it
// along the way to the sun; all of it without clouds, over them, or with the sun at the horizon, where their
// shadows would run on without end.
float cloudShadowAt(Frame* frame, float3 position)
{
    Clouds clouds = frame->lighting.clouds;
    if (clouds.cover <= 0.0 || clouds.shadows <= 0.0 || clouds.shadowMap == NO_TEXTURE)
    {
        return 1.0;
    }
    float3 toSun = -frame->sunDirection;
    float below = clouds.base + clouds.thickness * 0.5 - levelHeight(frame, position);
    if (below <= 0.0 || toSun.y <= 0.02)
    {
        return 1.0;
    }
    // Where the way to the sun crosses the middle of the layer.
    float2 through = position.xz + toSun.xz / max(toSun.y, 0.12) * below;
    float2 uv = (through - clouds.shadowMiddle) / (2.0 * clouds.shadowReach) + 0.5;
    float lit = textures[NonUniformResourceIndex(clouds.shadowMap)].SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], uv, 0.0).r;
    // Past the map's edge, as much as gets through on the whole.
    float2 out = abs(uv - 0.5) * 2.0;
    float inside = 1.0 - smoothstep(0.85, 1.0, max(out.x, out.y));
    lit = lerp(1.0 - 0.7 * clouds.cover, lit, inside);
    return lerp(1.0, lit, clouds.shadows * smoothstep(0.02, 0.12, toSun.y));
}

// How far the clouds are marched from the camera, in metres, fading out over the last third.
static const float CLOUD_REACH = 36000.0;
// How many steps through the clouds, and towards the sun from each.
static const uint CLOUD_STEPS = 40;
static const uint CLOUD_SUN_STEPS = 4;
// The Earth's radius, in metres.
static const float CLOUD_EARTH = 6360000.0;

// The two distances along a ray from a camera `camera` metres over the ground, climbing `climb` a metre, to
// `height` over the ground round the Earth; false where it never reaches it. Worked out from the heights' difference,
// which stays exact where the radii's squares would not.
bool cloudShell(float camera, float climb, float height, out float near, out float far)
{
    float b = (CLOUD_EARTH + camera) * climb;
    float c = (camera - height) * (2.0 * CLOUD_EARTH + camera + height);
    float discriminant = b * b - c;
    near = 0.0;
    far = 0.0;
    if (discriminant < 0.0)
    {
        return false;
    }
    float root = sqrt(discriminant);
    if (b >= 0.0)
    {
        near = -(b + root);
        far = near != 0.0 ? c / near : 0.0;
    }
    else
    {
        far = root - b;
        far = max(far, 1e-6);
        near = c / far;
    }
    return true;
}

// The stretch of a ray from a camera `camera` metres over the ground, climbing `climb` a metre, that lies in the
// clouds' layer, as the Clouds pass marches it (sky.slang's cloudsMarched): from where it goes in to where it comes
// out, no further than the march goes. False where it never goes in, or meets the ground first.
bool cloudSpan(Frame* frame, float camera, float climb, out float from, out float to)
{
    Clouds clouds = frame->lighting.clouds;
    float top = clouds.base + clouds.thickness;
    float topNear, topFar, baseNear, baseFar, groundNear, groundFar;
    from = 0.0;
    to = 0.0;
    if (!cloudShell(camera, climb, top, topNear, topFar) || topFar <= 0.0)
    {
        return false;
    }
    from = max(topNear, 0.0);
    to = topFar;
    if (cloudShell(camera, climb, clouds.base, baseNear, baseFar))
    {
        if (baseNear > from)
        {
            to = min(to, baseNear);
        }
        else
        {
            from = max(from, baseFar);
        }
    }
    if (cloudShell(camera, climb, 0.0, groundNear, groundFar) && groundNear > 0.0 && groundNear < from)
    {
        return false;
    }
    to = min(min(to, CLOUD_REACH), from + clouds.thickness * 12.0);
    return to > from;
}

// How far out along `direction` from `eye` the clouds it meets are, near enough for where they move on screen:
// the middle of the stretch of their layer the Clouds pass marches, or 0 where the ray misses the layer.
float cloudsAlong(Frame* frame, float3 eye, float3 direction)
{
    float camera = max(levelHeight(frame, eye), 1.0);
    float from, to;
    return cloudSpan(frame, camera, direction.y, from, to) ? (from + to) * 0.5 : 0.0;
}

// Where the cloud `along` metres out along `direction` from `eye` was on screen last frame, in `uv` from 0 to
// 1 as the view without TAA's jitter had it; false where it was behind the camera. The camera has turned and moved
// since, which moves the clouds against the sky as far off as they are, and the wind has carried them `step`
// metres. With `along` 0, the sky's own place, which only the turning moves.
bool cloudsWere(Frame* frame, float3 eye, float3 direction, float along, out float2 uv)
{
    float2 step = frame->lighting.clouds.step;
    float4 there = along > 0.0 ? float4(eye + direction * along - float3(step.x, 0.0, step.y), 1.0)
        : float4(direction, 0.0);
    float4 before = transform(frame->prevViewProj, there);
    uv = before.xy / max(abs(before.w), 1e-9) * 0.5 + 0.5;
    return before.w > 0.0;
}

// Where a pixel at `screenUv` of the frame, which TAA's jitter moves, is in the Clouds pass's picture: that is drawn
// without the jitter, so it lines up with last frame's (sky.slang's cloudsFragment).
float2 cloudsUv(Frame* frame, float2 screenUv)
{
    return screenUv - frame->jitter / float2(frame->viewport);
}

// `color`, of what lies at `world`, seen through the clouds in front of it: a far mountain beyond the clouds' layer,
// a peak that rises into them, or the ground round a camera inside them or looking down on them. The Clouds pass
// marches each pixel's ray through the whole layer, so the share of it before `world` is taken as the share of its
// length there; the sky pass lays the rest over the sky. `screenUv` is where `world` is on screen.
float3 cloudsBefore(Frame* frame, float2 screenUv, float3 world, float3 color)
{
    Clouds clouds = frame->lighting.clouds;
    if (clouds.cover <= 0.0 || clouds.view == NO_TEXTURE)
    {
        return color;
    }
    float3 eye = eyeFor(frame, world);
    float3 offset = world - eye;
    float distance = length(offset);
    float camera = max(levelHeight(frame, eye), 1.0);
    // Nearer than the layer is above or below the camera, it is in front of them all: most of what is drawn.
    float clear = max(clouds.base - camera, camera - clouds.base - clouds.thickness);
    if (distance <= clear)
    {
        return color;
    }
    float from, to;
    if (distance <= 0.0 || !cloudSpan(frame, camera, offset.y / distance, from, to) || distance <= from)
    {
        return color;
    }
    float4 seen = textures[NonUniformResourceIndex(clouds.view)].SampleLevel(samplers[SAMPLER_LINEAR_CLAMP], cloudsUv(frame, screenUv), 0.0);
    float share = saturate((distance - from) / max(to - from, 1.0));
    float covered = 1.0 - seen.a;
    if (covered <= 1e-4)
    {
        return color;
    }
    float through = pow(max(seen.a, 1e-4), share);
    return color * through + seen.rgb * ((1.0 - through) / covered);
}

// The clouds' panorama (src/clouds.rs's PANORAMA, 128 by 64) in a direction from the camera, as reflections take them: what they
// add, and in alpha how much of what is behind shows through.
float4 cloudsToward(Frame* frame, float3 direction)
{
    Clouds clouds = frame->lighting.clouds;
    if (clouds.cover <= 0.0 || clouds.panorama == NO_TEXTURE)
    {
        return float4(0.0, 0.0, 0.0, 1.0);
    }
    float2 uv = float2(frac(atan2(direction.x, direction.z) / (2.0 * PI) + 0.5), acos(clamp(direction.y, -1.0, 1.0)) / PI);
    // Its 64 rows (PANORAMA) kept apart at the top and bottom, which the sampler would wrap together.
    uv.y = clamp(uv.y, 0.5 / 64.0, 1.0 - 0.5 / 64.0);
    return textures[NonUniformResourceIndex(clouds.panorama)].SampleLevel(samplers[SAMPLER_LINEAR_REPEAT], uv, 0.0);
}

// The direction a texel of the clouds' panorama looks along, from where it is on it from 0 to 1.
float3 cloudPanoramaDirection(float2 uv)
{
    float around = (uv.x - 0.5) * 2.0 * PI;
    float down = uv.y * PI;
    return float3(sin(around) * sin(down), cos(down), cos(around) * sin(down));
}
