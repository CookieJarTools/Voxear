using System;
using System.Numerics;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Voxels
{
	/// <summary>
	/// Digs out the one voxel at <paramref name="point"/> in every endless Voxel Volume it falls in, over everything its
	/// edits make: a pick's blow. Kept with the volume and saved in region files beside its scene. Gives how many
	/// voxels were dug, 0 without the engine.
	/// <code>
	/// // Dig the voxel the player looks at, and build one on the face beside it.
	/// if (Voxels.Raycast(camera.Position, camera.Forward, out var hit, 6f))
	/// {
	///     if (Input.Pressed(dig)) Voxels.Dig(hit.Point - hit.Normal * 0.01f);
	///     if (Input.Pressed(build)) Voxels.Place(hit.Point + hit.Normal * 0.01f, VoxelMaterial.Planks);
	/// }
	/// </code>
	/// </summary>
	public static int Dig(Vector3 point)
	{
		return SetVoxels([point], -1, null, 0, false);
	}

	/// <summary>Digs out the voxel at each of <paramref name="points"/>, as <see cref="Dig(Vector3)"/> does one.</summary>
	public static int Dig(ReadOnlySpan<Vector3> points)
	{
		return SetVoxels(points, -1, null, 0, false);
	}

	/// <summary>Digs out the voxel at each of <paramref name="points"/> in <paramref name="volume"/> alone.</summary>
	public static int Dig(VoxelVolume volume, ReadOnlySpan<Vector3> points)
	{
		return SetVoxels(points, -1, null, volume.Obj.Id, false);
	}

	/// <summary>
	/// Places one voxel of <paramref name="material"/> at <paramref name="point"/>, in <paramref name="tint"/> where
	/// given, in every endless Voxel Volume it falls in, over everything its edits make. A volume keeps up to 255
	/// kinds of placed voxel, a ground or paving and a tint each. Gives how many voxels were placed.
	/// <see cref="VoxelMaterial.Water"/> is poured there instead: it falls to what holds it and fills the hollow
	/// there as high as the hollow holds, never over ground already there, and gives how many voxels of water it
	/// filled, 0 on open ground, where it runs away.
	/// </summary>
	/// <example>
	/// <code>
	/// // Fill the pit the player dug with water.
	/// if (Voxels.Raycast(camera.Position, camera.Forward, out var hit, 8f))
	/// 	Voxels.Place(hit.Point + hit.Normal * 0.05f, VoxelMaterial.Water);
	/// </code>
	/// </example>
	public static int Place(Vector3 point, VoxelMaterial material, Color? tint = null, bool anchored = false)
	{
		return SetVoxels([point], (int)material, tint, 0, anchored);
	}

	/// <summary>
	/// Places a voxel at each of <paramref name="points"/>, as <see cref="Place(Vector3, VoxelMaterial, Color?, bool)"/>
	/// does one. <paramref name="anchored"/>, they hold up what is built as the ground does.
	/// </summary>
	public static int Place(ReadOnlySpan<Vector3> points, VoxelMaterial material, Color? tint = null, bool anchored = false)
	{
		return SetVoxels(points, (int)material, tint, 0, anchored);
	}

	/// <summary>Places a voxel at each of <paramref name="points"/> in <paramref name="volume"/> alone.</summary>
	public static int Place(VoxelVolume volume, ReadOnlySpan<Vector3> points, VoxelMaterial material, Color? tint = null, bool anchored = false)
	{
		return SetVoxels(points, (int)material, tint, volume.Obj.Id, anchored);
	}

	/// <summary>
	/// Lets the voxel at each of <paramref name="points"/> go back to what its volume's ground and edits make, undoing a
	/// dig or a placing.
	/// </summary>
	public static int Restore(ReadOnlySpan<Vector3> points)
	{
		return SetVoxels(points, -2, null, 0, false);
	}

	/// <summary>Lets the voxel at each of <paramref name="points"/> in <paramref name="volume"/> alone go back.</summary>
	public static int Restore(VoxelVolume volume, ReadOnlySpan<Vector3> points)
	{
		return SetVoxels(points, -2, null, volume.Obj.Id, false);
	}

	private static int SetVoxels(ReadOnlySpan<Vector3> points, int to, Color? tint, ulong volume, bool anchored)
	{
		if (!Native.IsConnected || points.IsEmpty)
		{
			return 0;
		}
		var aimed = Aim(volume, anchored);
		try
		{
			fixed (Vector3* sent = points)
			{
				return Math.Max(Native.Api->VoxelSet(sent, points.Length, to, Tint(tint)), 0);
			}
		}
		finally
		{
			Unaim(aimed);
		}
	}
}
