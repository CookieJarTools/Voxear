using System.Numerics;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Voxels
{
	/// <summary>
	/// Draws <paramref name="print"/>'s ghost this frame, where <see cref="Print(VoxelPrint, Vector3, float)"/> would
	/// print it: see-through, green where it fits and red where it would land in something solid
	/// (<see cref="PrintFits(VoxelPrint, Vector3, float)"/>). Call it each frame while a player places it.
	/// <code>
	/// public VoxelPrint Wall;
	///
	/// // Show the wall where the player aims, and build it there on a click if it fits.
	/// if (Voxels.Raycast(camera.Position, camera.Forward, out var hit, 12f))
	/// {
	///     Voxels.Ghost(Wall, hit.Point, turn);
	///     if (Input.Pressed(build) &amp;&amp; Voxels.PrintFits(Wall, hit.Point, turn)) Voxels.Print(Wall, hit.Point, turn);
	/// }
	/// </code>
	/// </summary>
	public static void Ghost(VoxelPrint print, Vector3 at, float turn = 0f)
	{
		GhostIn(0, print, at, new Vector3(0f, turn, 0f), null);
	}

	/// <summary>
	/// Draws <paramref name="print"/>'s ghost turned <paramref name="rotation"/> degrees about X, Y and Z, in
	/// <paramref name="tint"/> (its alpha how much of it is seen), or green and red as it fits without one.
	/// </summary>
	public static void Ghost(VoxelPrint print, Vector3 at, Vector3 rotation, Color? tint = null)
	{
		GhostIn(0, print, at, rotation, tint);
	}

	/// <summary>Draws <paramref name="print"/>'s ghost, green and red as it fits in <paramref name="volume"/> alone.</summary>
	public static void Ghost(VoxelVolume volume, VoxelPrint print, Vector3 at, Vector3 rotation, Color? tint = null)
	{
		GhostIn(volume.Obj.Id, print, at, rotation, tint);
	}

	/// <summary>
	/// Whether <paramref name="print"/>, printed at <paramref name="at"/> turned <paramref name="turn"/> degrees about
	/// the up axis, would land in nothing solid in the endless Voxel Volumes it reaches: checked every quarter of a
	/// metre. The first frame a print is asked of it is read, and until then this is false.
	/// </summary>
	public static bool PrintFits(VoxelPrint print, Vector3 at, float turn = 0f)
	{
		return FitsIn(0, print, at, new Vector3(0f, turn, 0f));
	}

	/// <summary>Whether <paramref name="print"/> turned <paramref name="rotation"/> degrees about X, Y and Z fits.</summary>
	public static bool PrintFits(VoxelPrint print, Vector3 at, Vector3 rotation)
	{
		return FitsIn(0, print, at, rotation);
	}

	/// <summary>Whether <paramref name="print"/> fits in <paramref name="volume"/> alone.</summary>
	public static bool PrintFits(VoxelVolume volume, VoxelPrint print, Vector3 at, Vector3 rotation)
	{
		return FitsIn(volume.Obj.Id, print, at, rotation);
	}

	private static void GhostIn(ulong volume, VoxelPrint print, Vector3 at, Vector3 rotation, Color? tint)
	{
		if (!Native.IsConnected || !print.IsSet)
		{
			return;
		}
		var bytes = System.Text.Encoding.UTF8.GetBytes(print.Reference);
		var shade = tint ?? Color.Clear;
		var aimed = Aim(volume, false);
		try
		{
			fixed (byte* text = bytes)
			{
				Native.Api->VoxelPrintGhost(text, bytes.Length, &at, &rotation, tint is null ? null : &shade);
			}
		}
		finally
		{
			Unaim(aimed);
		}
	}

	private static bool FitsIn(ulong volume, VoxelPrint print, Vector3 at, Vector3 rotation)
	{
		if (!Native.IsConnected || !print.IsSet)
		{
			return false;
		}
		var bytes = System.Text.Encoding.UTF8.GetBytes(print.Reference);
		var aimed = Aim(volume, false);
		try
		{
			fixed (byte* text = bytes)
			{
				return Native.Api->VoxelPrintFits(text, bytes.Length, &at, &rotation) == 1;
			}
		}
		finally
		{
			Unaim(aimed);
		}
	}
}
