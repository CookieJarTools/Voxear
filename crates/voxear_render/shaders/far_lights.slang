// Far lights (src/far_lights.rs): each light too far off to light anything round it drawn as a small glowing point,
// added over the scene after the fog. Its light is what the light gives at the camera, spread over the point, so a
// lamp a kilometre off is as bright as it would be; the air between dims it as the haze and the fog dim what is that
// far off, and what stands in front of it hides it. push.textures.x is the scene's depth, push.textures.y the fog's
// volume or NO_TEXTURE, push.maxDraws how many lights there are.

// How bright a point may be at most, times its light's intensity: as a bulb a few centimetres across would be, so a
// light just past its range is not drawn brighter than its own bulb.
static const float FAR_LIGHT_BRIGHTEST = 100.0;

struct FarLightOut
{
    float4 position : SV_Position;
    // Where in the point, in its blur's widths from its middle.
    float2 at : TEXCOORD0;
    nointerpolation float3 color : COLOR0;
};

// How much of a light at `world`, `clip` on screen, the scene leaves seen: four looks at the depth round its point,
// each seeing it where nothing drawn there is nearer than it, less a little for the lamp round it and the ground's
// steps far off.
float farLightSeen(Frame* frame, float4 clip, float spread)
{
    Texture2D depths = textures[NonUniformResourceIndex(push.textures.x)];
    uint width, height;
    depths.GetDimensions(width, height);
    float2 pixel = (clip.xy / clip.w * 0.5 + 0.5) * float2(width, height);
    float behind = clipViewDepth(frame, clip);
    float allowed = behind - (0.5 + behind * 0.004);
    static const float2 LOOKS[4] = { float2(-0.5, -0.5), float2(0.5, -0.5), float2(-0.5, 0.5), float2(0.5, 0.5) };
    float seen = 0.0;
    for (uint i = 0; i < 4; i++)
    {
        int2 at = int2(clamp(pixel + LOOKS[i] * spread, 0.0, float2(width, height) - 1.0));
        float scene = viewDepthOr(frame, depths.Load(int3(at, 0)).r, 1.0e30);
        seen += scene >= allowed ? 0.25 : 0.0;
    }
    return seen;
}

[shader("vertex")]
FarLightOut farLightVertex(uint vertexId : SV_VertexID, uint instance : SV_InstanceID)
{
    Frame* frame = push.frame;
    FarLightOut output;
    output.at = 0.0;
    output.color = 0.0;
    // Off the screen, drawing nothing, until it is known to show.
    output.position = float4(0.0, 0.0, -1.0, 1.0);
    GpuFarLight light = buffers()->farLights[instance];
    float4 clip = transform(frame->viewProj, float4(light.position, 1.0));
    if (clip.w <= frame->near || any(abs(clip.xy) > clip.w * 1.05))
    {
        return output;
    }
    float3 eye = eyeFor(frame, light.position);
    float3 ray = light.position - eye;
    float distance = max(length(ray), 1e-3);
    // A spot light seen from behind shows little of its lamp, a rectangle or a disc nothing (oneWay 1 and 2).
    float behind = light.oneWay == 1u ? 0.1 : 0.0;
    float facing = light.oneWay != 0u ? lerp(behind, 1.0, saturate(dot(light.direction, -ray / distance))) : 1.0;
    // Its blur's width in pixels, as wide at every size of screen.
    // No narrower than a pixel or so, so the pixels it falls on add up to all its light.
    float sigma = max(light.size * 0.5 * float(frame->viewport.y) / 1080.0, 0.6);
    float seen = farLightSeen(frame, clip, sigma);
    if (seen <= 0.0)
    {
        return output;
    }
    float through = particleFog(frame, light.position, clip).a;
    // What it gives at the eye, spread over the point's blur: a pixel there is 1 / lodScale² of the sky across.
    float pixelsPerRadian = frame->lodScale / screenDistance(frame, 1.0);
    float3 given = light.color * (facing * seen * through) / (distance * distance);
    float3 color = given * pixelsPerRadian * pixelsPerRadian / (2.0 * PI * sigma * sigma);
    output.color = min(color, light.color * FAR_LIGHT_BRIGHTEST);
    float2 corner = PARTICLE_CORNERS[vertexId % 6];
    output.at = corner * 3.0;
    float2 pixels = corner * 3.0 * sigma;
    float2 ndc = clip.xy / clip.w + pixels * 2.0 / float2(frame->viewport);
    output.position = float4(ndc * clip.w, clip.z, clip.w);
    return output;
}

[shader("fragment")]
float4 farLightFragment(FarLightOut input) : SV_Target0
{
    float fall = exp(-0.5 * dot(input.at, input.at));
    return float4(input.color * fall, 0.0);
}
