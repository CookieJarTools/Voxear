using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Voxels
{
	/// <summary>
	/// Gives <paramref name="material"/> <paramref name="finish"/> in every Voxel Volume, as its Finish rows in the
	/// Inspector do: <see cref="VoxelFinish.Matte"/>, or any that reflects nothing, makes it matte again. Water keeps
	/// its own shine. Does nothing without the engine.
	/// <code>
	/// // The square's flagstones polished, its cobbles left matte.
	/// Voxels.SetFinish(VoxelMaterial.Flagstones, VoxelFinish.Polished);
	/// // Snow packed to ice, smooth and bright.
	/// Voxels.SetFinish(VoxelMaterial.Snow, new VoxelFinish(Roughness: 0.1f, Reflectivity: 0.8f));
	/// </code>
	/// </summary>
	public static void SetFinish(VoxelMaterial material, VoxelFinish finish)
	{
		if (!Native.IsConnected)
		{
			return;
		}
		var numbers = stackalloc float[2] { finish.Roughness, finish.Reflectivity };
		Native.Api->VoxelFinish((int)material, 1, numbers);
	}

	/// <summary>
	/// The finish the first Voxel Volume gives <paramref name="material"/>: <see cref="VoxelFinish.Matte"/> unless it
	/// was given another, and without a volume or the engine.
	/// </summary>
	public static VoxelFinish FinishOf(VoxelMaterial material)
	{
		if (!Native.IsConnected)
		{
			return VoxelFinish.Matte;
		}
		var numbers = stackalloc float[2];
		return Native.Api->VoxelFinish((int)material, 0, numbers) == 1 ? new VoxelFinish(numbers[0], numbers[1]) : VoxelFinish.Matte;
	}
}
