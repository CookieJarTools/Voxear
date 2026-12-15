// Print ghosts: a Voxel Print drawn see-through where it would go (see src/print_ghost.rs). Each face of a ghost's
// skin is six corners pulled from buffers().ghostFaces, its ghost's number in push.textures.w.
//
// ghostDepth: the faces into the ghosts' own depth, with which ghost is nearest in each pixel (its number and one,
// over 255).
// ghostFragment: the nearest faces again, each pixel once: shaded by the way the face looks, tinted, and fainter
// where the scene is in front of it. push.textures: the scene's depth, and the view's offset in the output (x, y).
// ghostOutline: a line round each ghost, over everything. push.textures: the ghost numbers' image, the size of the
// output, and the widest outline in whole pixels, which is as far as each pixel looks.

#include "common.slang"

// Corners of a face, along its plane's two sides.
static const float2 GHOST_CORNERS[6] = {
    float2(0, 0), float2(1, 0), float2(0, 1),
    float2(0, 1), float2(1, 0), float2(1, 1),
};

struct GhostOut
{
    float4 position : SV_Position;
    float3 colour : COLOR;
    nointerpolation float3 normal : NORMAL;
};

float3 ghostLinear(float3 c)
{
    return select(c <= 0.04045, c / 12.92, pow((c + 0.055) / 1.055, 2.4));
}

[shader("vertex")]
GhostOut ghostVertex(uint vertexId : SV_VertexID)
{
    PrintGhost ghost = buffers()->printGhosts[push.textures.w];
    GhostFace face = buffers()->ghostFaces[ghost.firstFace + vertexId / 6];
    float2 corner = GHOST_CORNERS[vertexId % 6];
    uint way = face.cornerZWay >> 16;
    uint axis = way >> 1;
    uint u = (axis + 1) % 3;
    uint v = (axis + 2) % 3;
    float3 p = float3(face.cornerXY & 0xFFFF, face.cornerXY >> 16, face.cornerZWay & 0xFFFF);
    float2 size = float2(face.size & 0xFFFF, face.size >> 16);
    p[u] += corner.x * size.x;
    p[v] += corner.y * size.y;
    float3 local = float3(0.0);
    local[axis] = (way & 1) != 0 ? 1.0 : -1.0;
    float3 world = transform(ghost.toWorld, float4(p, 1.0)).xyz;
    GhostOut o;
    o.position = transform(push.frame->unjitteredViewProj, float4(world, 1.0));
    o.normal = normalize(transform(ghost.toWorld, float4(local, 0.0)).xyz);
    float3 own = float3(face.colour & 0xFF, (face.colour >> 8) & 0xFF, (face.colour >> 16) & 0xFF) / 255.0;
    o.colour = lerp(own, ghost.tint.rgb, ghost.tint.a);
    return o;
}

[shader("fragment")]
float4 ghostDepth(GhostOut i) : SV_Target
{
    return float4(float(push.textures.w + 1) / 255.0, 0.0, 0.0, 0.0);
}

[shader("fragment")]
float4 ghostFragment(GhostOut i) : SV_Target
{
    PrintGhost ghost = buffers()->printGhosts[push.textures.w];
    // Lit from above and a little from the side, as a block game shades its cubes, so each face tells apart.
    float3 n = i.normal;
    float shade = 0.62 + 0.38 * saturate(n.y) - 0.12 * saturate(-n.y) + 0.08 * n.x;
    int2 pixel = int2(i.position.xy) - int2(push.textures.yz);
    float scene = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(pixel, 0)).r;
    // Reverse-Z: nearer is larger. A little slack keeps a face lying on the ground from flickering.
    float shown = i.position.z < scene * 0.9995 ? ghost.behind : 1.0;
    float alpha = ghost.opacity * shown;
    return float4(ghostLinear(i.colour * shade) * alpha, alpha);
}

[shader("vertex")]
float4 ghostOutlineVertex(uint vertexId : SV_VertexID) : SV_Position
{
    float2 uv = float2((vertexId << 1) & 2, vertexId & 2);
    return float4(uv * 2.0 - 1.0, 0.0, 1.0);
}

uint ghostAt(int2 pixel, int2 size)
{
    if (any(pixel < 0) || any(pixel >= size))
    {
        return 0;
    }
    float id = textures[NonUniformResourceIndex(push.textures.x)].Load(int3(pixel, 0)).r;
    return uint(round(id * 255.0));
}

// A pixel no ghost covers takes the outline of the nearest ghost within its width that does, softened at the
// outline's outer edge.
[shader("fragment")]
float4 ghostOutline(float4 position : SV_Position) : SV_Target
{
    int2 pixel = int2(position.xy);
    int2 size = int2(push.textures.yz);
    int reach = int(push.textures.w);
    if (ghostAt(pixel, size) != 0)
    {
        discard;
        return float4(0.0);
    }
    float nearest = 1e6;
    uint found = 0;
    int side = 2 * reach + 1;
    for (int at = 0; at < side * side; at++)
    {
        int2 offset = int2(at % side, at / side) - reach;
        float d = length(float2(offset));
        if (d < nearest && d <= float(reach) + 0.5)
        {
            uint id = ghostAt(pixel + offset, size);
            if (id != 0)
            {
                nearest = d;
                found = id;
            }
        }
    }
    // A discarded pixel may go on running as a helper, so it reads only what is there.
    if (found == 0)
    {
        discard;
        return float4(0.0);
    }
    PrintGhost ghost = buffers()->printGhosts[found - 1];
    // The nearest covered pixel's edge is half a pixel nearer than its middle; the outline's outer half pixel is soft.
    float coverage = saturate(ghost.outlineWidth + 1.0 - nearest) * ghost.outline.a;
    if (coverage <= 0.0)
    {
        discard;
        return float4(0.0);
    }
    return float4(ghostLinear(ghost.outline.rgb) * coverage, coverage);
}
