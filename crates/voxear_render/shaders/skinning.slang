// Skinning (src/skinning.rs): every skinned part's vertices moved by their bones, each by up to four, weighed,
// into its posed vertices, in one dispatch. Each thread group poses 64 vertices of one part, its job among the
// frame's (skinGroups); groups past 65535 across go in rows. push.size.x: how many groups there are.
//
// Blend shapes a part wears move its vertices, and turn their normals, before its bones do: each vertex's moves are
// in its mesh's block of words (src/blend_shapes.rs), eight words each, the shape and its move and turn at full weight.
//
// Each vertex also says how much of it is bound to hidden bones, in the top byte of its wind masks, which only
// plants' own vertices use; the passes that draw what a camera sees leave out what is mostly hidden (shading.slang).

#include "common.slang"

[shader("compute")]
[numthreads(64, 1, 1)]
void skinMain(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    uint at = group.y * 65535 + group.x;
    if (at >= push.size.x)
    {
        return;
    }
    SkinJob job = buffers()->skinJobs[buffers()->skinGroups[at]];
    uint index = (at - job.firstGroup) * 64 + thread.x;
    if (index >= job.count)
    {
        return;
    }
    Vertex v = buffers()->vertices[job.source + index];
    if (job.shapes != 0)
    {
        uint block = job.shapes - 1;
        uint* words = buffers()->shapes;
        uint end = block + words[block + index + 1];
        for (uint at = block + words[block + index]; at < end; at += 8)
        {
            float weight = buffers()->shapeWeights[job.weights + words[at]];
            v.position += weight * asfloat(uint3(words[at + 1], words[at + 2], words[at + 3]));
            v.normal += weight * asfloat(uint3(words[at + 4], words[at + 5], words[at + 6]));
        }
        v.normal = normalizeOr(v.normal, buffers()->vertices[job.source + index].normal);
    }
    float hidden;
    float3x4 moved = skinnedMatrix(buffers()->skinMatrices, job.matrices, buffers()->skins[job.skin + index], hidden);
    v.wind = (v.wind & 0x00FFFFFF) | (uint(saturate(hidden) * 255.0 + 0.5) << 24);
    float3x3 turn = float3x3(moved[0].xyz, moved[1].xyz, moved[2].xyz);
    v.position = mul(moved, float4(v.position, 1.0));
    v.normal = normalizeOr(mul(turn, v.normal), v.normal);
    v.tangent.xyz = normalizeOr(mul(turn, v.tangent.xyz), v.tangent.xyz);
    buffers()->posedVertices[job.output + index] = v;
}
