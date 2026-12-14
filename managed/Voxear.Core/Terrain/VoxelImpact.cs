using System.Numerics;

namespace Voxear;

/// <summary>
/// What a body hitting what was built in an endless Voxel Volume did (<see cref="Voxels.Impacted"/>): the volume's Obj
/// and the body's; where it hit, in the world, and the way it was going; how fast it went into it and how fast it went
/// on, in metres a second, and how many joules it lost; how many voxels it crushed, how many came loose and in how many
/// pieces; and whether it broke through.
/// </summary>
public readonly record struct VoxelImpact(
	Obj Volume,
	Obj Body,
	Vector3 Point,
	Vector3 Way,
	float Speed,
	float SpeedAfter,
	float Energy,
	int Crushed,
	int Loosened,
	int Pieces,
	bool BrokeThrough);
