// Ambient occlusion as the opaque passes read it, and the depth passes that
// draw the frame's depth before them, so GTAO (ambient_occlusion.slang) has
// all of it to work from. Included by shading.slang.

#pragma once

#include "common.slang"
#include "custom.slang"

// How much of the sky's ambient light reaches a surface: the diffuse share,
// tinted toward post.aoTint where it is occluded, and the specular share for
// its reflections.
struct Occlusion
{
    float3 diffuse;
    float specular;
};

Occlusion ambientOcclusion(Frame* frame, float2 pixel, float nv, float roughness)
{
    Occlusion o;
    o.diffuse = 1.0;
    o.specular = 1.0;
    if (frame->post.aoTexture == NO_TEXTURE)
    {
        return o;
    }
    float visibility = textures[NonUniformResourceIndex(frame->post.aoTexture)].Load(int3(int2(pixel), 0)).r;
    visibility = pow(max(visibility, 1e-3), frame->post.aoStrength);
    // Written so a visibility of exactly 1 leaves the light exactly as it was.
    o.diffuse = 1.0 - (1.0 - frame->post.aoTint) * (1.0 - visibility);
    // Lagarde and de Rousiers' specular occlusion: smooth surfaces reflect
    // through a narrower cone, so occlusion hides less of their reflections.
    o.specular = saturate(pow(nv + visibility, exp2(-16.0 * roughness - 1.0)) - 1.0 + visibility);
    return o;
}

// The depth passes: the opaque lists as depth alone, discarding what the
// opaque passes discard (LOD fades and alpha cut-outs), so their depth is
// the same to the bit and those passes shade only what it kept; and each
// pixel's normal, folded flat, and roughness beside it, so reflections pass
// over what is too rough to show them and trace from the surface's own
// smooth normal, and in alpha 0 where two LODs crossfade, 1 elsewhere
// (SURFACE_FORMAT in src/pipelines.rs). Beside them, what the surface is, for a shader pack's passes that read it
// (packSurfaceId), held as a float's bits (SURFACE_ID_FORMAT): written only where the pipeline has that target.
struct DepthOut
{
    float4 surface : SV_Target0;
    float id : SV_Target1;
};

[shader("fragment")]
DepthOut depthFragment(VertexOut input, bool frontFacing : SV_IsFrontFace)
{
    return depthSurface(input, frontFacing);
}

// What the depth passes write of a surface, as a function others call with a surface of their own: a plant's voxel
// impostor with the cube its ray met (plant_voxels.slang).
DepthOut depthSurface(VertexOut input, bool frontFacing)
{
    ditherLodFade(input);
    Material material = buffers()->materials[input.material];
    turnToSeenSide(input, material, frontFacing);
#ifdef BLOCKS_LIT_ONCE
    // A block's face, as shadeSurface takes it: its own surface's pictures, but in a world with none, and no custom shader.
    bool pictures = buffers()->blockWorlds[input.cluster & 0xFF].surfaceCount == 0;
    static const bool custom = false;
#else
    static const bool pictures = true;
    bool custom = material.shader != STANDARD_SHADER;
#endif
    if (pictures && material.alphaCutoff > 0.0 && !custom)
    {
        float alpha = material.baseColor.a * sampleBaseColor(material, input.uv).a;
        if (alpha < material.alphaCutoff)
        {
            discard;
        }
    }
    float roughness = material.roughness * (pictures ? sampleTexture(material.metallicRoughnessTexture, input.uv).g : 1.0);
    // Wet or snowy plants are as rough as the opaque passes shade them.
    float3 albedo = material.baseColor.rgb;
#ifdef TERRAIN_SHADING
    // A terrain's holes cut away, and its own surfaces' roughness and normal (terrain.slang).
    float4 terrainBase = float4(albedo, 1.0);
    float terrainMetallic = 0.0;
    float3 terrainNormal;
    float3 terrainLight = float3(0.0);
    bool terrainSurfaced = terrainShading(input, terrainBase, terrainMetallic, roughness, terrainNormal, terrainLight);
    albedo = terrainBase.rgb;
#endif
    float3 origin = buffers()->instances[input.instance].model.c3.xyz;
    seasonalSurface(push.frame, material, origin, shapeNormal(input, material), albedo, roughness);
#ifdef BLOCKS_LIT_ONCE
    float3 normal = terrainSurfaced ? terrainNormal : surfaceNormal(input, material);
#else
    float3 normal = surfaceNormal(input, material);
#ifdef TERRAIN_SHADING
    normal = terrainSurfaced ? terrainNormal : normal;
#endif
#endif
    // A custom shader's surface, cut out and as rough as shading has it.
    if (custom)
    {
        float4 base = material.baseColor * sampleBaseColor(material, input.uv);
        float metallic = material.metallic * sampleTexture(material.metallicRoughnessTexture, input.uv).b;
        SurfaceOutput surface = materialSurface(albedo, base.a, normal, metallic, roughness, material.emissive);
        surface = customSurfaceAt(push.frame, input, surface, origin, SOLID_THICKNESS, false);
        if (material.alphaCutoff > 0.0 && surface.alpha < material.alphaCutoff)
        {
            discard;
        }
        normal = surface.normal;
        roughness = surface.roughness;
    }
    // As rough as shading draws it, so reflections fade from bumpy shiny detail just as its highlights do.
    roughness = smoothedRoughness(push.frame, normal, roughness);
    // Marked while its LODs crossfade, as the depth then is either one's, pixel by pixel (ambient_occlusion.slang).
    float settled = input.fade == 0 ? 1.0 : 0.0;
    DepthOut o;
    o.surface = float4(octEncode(normal) * 0.5 + 0.5, saturate(roughness), settled);
#if defined(BLOCK_FACES)
    // What the face is, and its look's number in its world.
    uint id = packSurfaceId(PACK_SURFACE_BLOCK, ((terrainKind & 0xFFF) << 16) | (input.lod & 0xFF));
#elif defined(TERRAIN_SHADING)
    uint id = packSurfaceId(PACK_SURFACE_TERRAIN, 0);
#else
    uint id = packSurfaceId(PACK_SURFACE_MODEL, input.material);
#endif
    o.id = asfloat(id);
    return o;
}

// Whether the contact shadows pass found something between a pixel and the
// sun, close by, or the voxels' shadows pass a voxel: 0 in such a shadow, 1
// out of it, and 1 without either pass.
float contactShadow(Frame* frame, float2 pixel)
{
    float lit = 1.0;
    if (frame->post.contactTexture != NO_TEXTURE)
    {
        lit = textures[NonUniformResourceIndex(frame->post.contactTexture)].Load(int3(int2(pixel), 0)).r;
    }
    // And the voxels' shadows, which no shadow map holds, traced from each pixel the depth passes drew.
    VoxelVolumes* voxels = buffers()->voxelVolumes;
    if (voxels != nullptr && voxels->count != 0 && voxels->shadowMask != NO_TEXTURE)
    {
        lit = min(lit, textures[NonUniformResourceIndex(voxels->shadowMask)].Load(int3(int2(pixel), 0)).r);
    }
    return lit;
}
