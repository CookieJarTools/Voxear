// A Foliage's plants made into instances on the GPU (see src/foliage.rs). Each Foliage keeps its plants as compact
// records, 32 bytes each, in a pool written only when the Foliage changes; each frame the renderer lists the chunks
// of them within reach, and this pass writes their instances after the Objs', where the cull and every pass after
// it read them as any other instance. Included by foliage_push.slang, whose module it shares.

// A workgroup to each chunk of plants, its threads going over the chunk's plants in turn.
static const uint PLANTS_AT_ONCE = 64;

// A quaternion from its four signed 16-bit parts.
float4 plantRotation(uint2 packed)
{
    int4 parts = int4(int(packed.x << 16) >> 16, int(packed.x) >> 16, int(packed.y << 16) >> 16, int(packed.y) >> 16);
    return normalize(float4(parts) / 32767.0);
}

// The matrix of a plant standing in its Obj: its size, then its turn, then its place.
Mat4 plantMatrix(Plant plant)
{
    float4 q = plantRotation(plant.rotation);
    float x2 = q.x + q.x, y2 = q.y + q.y, z2 = q.z + q.z;
    float xx = q.x * x2, xy = q.x * y2, xz = q.x * z2;
    float yy = q.y * y2, yz = q.y * z2, zz = q.z * z2;
    float wx = q.w * x2, wy = q.w * y2, wz = q.w * z2;
    Mat4 local;
    local.c0 = float4(float3(1.0 - (yy + zz), xy + wz, xz - wy) * plant.scale, 0.0);
    local.c1 = float4(float3(xy - wz, 1.0 - (xx + zz), yz + wx) * plant.scale, 0.0);
    local.c2 = float4(float3(xz + wy, yz - wx, 1.0 - (xx + yy)) * plant.scale, 0.0);
    local.c3 = float4(plant.position, 1.0);
    return local;
}

Mat4 timesMatrix(Mat4 a, Mat4 b)
{
    Mat4 m;
    m.c0 = transform(a, b.c0);
    m.c1 = transform(a, b.c1);
    m.c2 = transform(a, b.c2);
    m.c3 = transform(a, b.c3);
    return m;
}

[shader("compute")]
[numthreads(PLANTS_AT_ONCE, 1, 1)]
void expandMain(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    PlantHeader header = *buffers()->plantHeader;
    if (group.x >= header.jobs)
    {
        return;
    }
    PlantJob job = buffers()->plantJobs[group.x];
    PlantKind kind = buffers()->plantKinds[job.kind];
    for (uint at = thread.x; at < job.count; at += PLANTS_AT_ONCE)
    {
        Plant plant = buffers()->plantRecords[job.first + at];
        Mat4 model = timesMatrix(kind.model, plantMatrix(plant));
        Instance instance = (Instance)0;
        instance.mesh = kind.mesh;
        instance.material = kind.material;
        instance.flags = job.flags;
        instance.fade = float4(kind.fade.x, kind.fade.y, asfloat(plant.tint), 0.0);
        // Far off, its impostor: the quad, sized to the sphere its picture was taken in, about the plant's middle
        // and turned as the plant is, so it shows the side that faces the camera (impostor.slang).
        if (distance(model.c3.xyz, header.camera) > kind.impostorFrom)
        {
            float3 scale = float3(length(model.c0.xyz), length(model.c1.xyz), length(model.c2.xyz));
            float size = kind.impostorSphere.w * max(scale.x, max(scale.y, scale.z));
            float3 centre = transform(model, float4(kind.impostorSphere.xyz, 1.0)).xyz;
            float3 across = size / max(scale, float3(1e-12));
            model.c0 = float4(model.c0.xyz * across.x, 0.0);
            model.c1 = float4(model.c1.xyz * across.y, 0.0);
            model.c2 = float4(model.c2.xyz * across.z, 0.0);
            model.c3 = float4(centre, 1.0);
            instance.mesh = kind.impostorMesh;
            instance.material = kind.impostorMaterial;
            instance.flags |= INSTANCE_NO_SHADOW | INSTANCE_IMPOSTOR;
        }
        instance.model = model;
        instance.prevModel = model;
        // The inverse transpose of its turn and size, from the cofactors, as the Obj may be scaled more one way.
        float3 a = model.c0.xyz, b = model.c1.xyz, c = model.c2.xyz;
        float3 ab = cross(b, c), bc = cross(c, a), ca = cross(a, b);
        float det = dot(a, ab);
        float inverse = abs(det) > 1e-30 ? 1.0 / det : 0.0;
        instance.normal0 = float4(ab * inverse, 0.0);
        instance.normal1 = float4(bc * inverse, 0.0);
        instance.normal2 = float4(ca * inverse, 0.0);
        buffers()->instances[header.first + job.instance + at] = instance;
    }
}
