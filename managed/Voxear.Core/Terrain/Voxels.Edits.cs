using System;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Voxels
{
	private const int CaptureAct = 0;
	private const int ApplyAct = 1;
	private const int ResetAct = 2;

	/// <summary>
	/// What was changed in every endless Voxel Volume since its scene made it, as few bytes as say it: the edits added,
	/// each in a few numbers and a print by its GUID, and the voxels dug and placed, the grass cut and the trees felled.
	/// Give them to <see cref="ApplyEdits(byte[])"/> to put them back: a round replayed, a course saved and built again, a step
	/// undone. A save of the scene keeps them anyway.
	/// <code>
	/// // Keep the course as it is built, and start each round from it.
	/// var built = Voxels.CaptureEdits(Course);
	/// // ...a round is played, and the course blown apart...
	/// Voxels.ApplyEdits(Course, built);
	/// </code>
	/// </summary>
	public static byte[] CaptureEdits()
	{
		return Capture(0);
	}

	/// <summary>What was changed in <paramref name="volume"/> alone, as <see cref="CaptureEdits()"/> gives every one's.</summary>
	public static byte[] CaptureEdits(VoxelVolume volume)
	{
		return Capture(volume.Obj.Id);
	}

	/// <summary>
	/// Puts each volume <paramref name="edits"/> (from <see cref="CaptureEdits()"/>) names back as its scene made it,
	/// then makes its changes again, and takes away the pieces of it still falling. An edit that prints is made once
	/// the frame is done, as <see cref="Print(VoxelPrint, System.Numerics.Vector3, float)"/> prints. Gives how many volumes it reached:
	/// volumes the level has not are left out.
	/// </summary>
	public static int ApplyEdits(byte[] edits)
	{
		return Act(ApplyAct, 0, edits);
	}

	/// <summary>
	/// Puts <paramref name="volume"/> back as its scene made it and makes the first volume's changes of
	/// <paramref name="edits"/> in it, whichever volume they were captured from.
	/// </summary>
	public static int ApplyEdits(VoxelVolume volume, byte[] edits)
	{
		return Act(ApplyAct, volume.Obj.Id, edits);
	}

	/// <summary>
	/// Puts every endless Voxel Volume back as its scene made it: what was built, dug, cut and felled since is gone,
	/// and so are its pieces still falling. Gives how many volumes it reached.
	/// </summary>
	public static int ResetEdits()
	{
		return Act(ResetAct, 0, []);
	}

	/// <summary>Puts <paramref name="volume"/> alone back as its scene made it.</summary>
	public static int ResetEdits(VoxelVolume volume)
	{
		return Act(ResetAct, volume.Obj.Id, []);
	}

	private static byte[] Capture(ulong volume)
	{
		if (!Native.IsConnected)
		{
			return [];
		}
		var length = Native.Api->VoxelEditsState(CaptureAct, volume, null, 0, null, 0);
		while (true)
		{
			var buffer = new byte[Math.Max(length, 0)];
			fixed (byte* into = buffer)
			{
				length = Native.Api->VoxelEditsState(CaptureAct, volume, null, 0, into, buffer.Length);
			}
			if (length <= buffer.Length)
			{
				return length == buffer.Length ? buffer : buffer[..Math.Max(length, 0)];
			}
		}
	}

	private static int Act(int act, ulong volume, byte[] edits)
	{
		if (!Native.IsConnected)
		{
			return 0;
		}
		fixed (byte* from = edits)
		{
			return Math.Max(Native.Api->VoxelEditsState(act, volume, from, edits.Length, null, 0), 0);
		}
	}
}
