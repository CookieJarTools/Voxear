namespace Voxear;

/// <summary>
/// How a kind of ground or paving of a Voxel Volume shines (<see cref="Voxels.SetFinish"/>): how rough it is, from 0
/// for a mirror to 1, and how much of the sky and the sun it reflects, from 0 for none to 1 for as much as polished
/// stone does. Every voxel is <see cref="Matte"/> unless its kind is given another; water and glass shine as
/// themselves.
/// </summary>
public readonly record struct VoxelFinish(float Roughness, float Reflectivity)
{
	/// <summary>No glint of the sun or a lamp, and nothing of the sky reflected: as grass, earth and rock are.</summary>
	public static VoxelFinish Matte => new(1f, 0f);

	/// <summary>Polished, as flagstones worn smooth or ice: a soft reflection of the sky and the sun's glint.</summary>
	public static VoxelFinish Polished => new(0.3f, 1f);
}
