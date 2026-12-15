using System;
using System.Numerics;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Voxels
{
	/// <summary>
	/// The debris that flies where what was built in the endless Voxel Volumes breaks, as their Debris, Debris Amount,
	/// Most Debris and Debris Lasts in the Inspector. Setting it sets every one's; reading it gives the first one's, or
	/// as a volume comes.
	/// </summary>
	public static VoxelDebris Debris
	{
		get
		{
			var n = stackalloc float[5];
			if (!Native.IsConnected || Native.Api->VoxelDebris(0, n) != 1)
			{
				return new VoxelDebris();
			}
			return new VoxelDebris(n[0] != 0f, n[1], (int)n[2], n[3]);
		}
		set
		{
			if (!Native.IsConnected)
			{
				return;
			}
			var n = stackalloc float[5] { value.On ? 1f : 0f, value.Amount, Math.Max(value.Most, 0), value.Lasts, 0f };
			Native.Api->VoxelDebris(1, n);
		}
	}

	/// <summary>How many chunks of debris are flying or lying now, in every volume.</summary>
	public static int DebrisFlying
	{
		get
		{
			var n = stackalloc float[5];
			return Native.IsConnected && Native.Api->VoxelDebris(0, n) == 1 ? (int)n[4] : 0;
		}
	}

	/// <summary>
	/// Throws <paramref name="count"/> chunks of debris from <paramref name="position"/> going about
	/// <paramref name="velocity"/>, each a little differently, in <paramref name="color"/> or, without one, the colour
	/// of what is built there. They come from the pool of the endless volume the place is in, as large as its voxels
	/// make them, and are thrown even where its debris is off: for a game's own breaking, a pickaxe's swing or a
	/// bullet's hit. How many it threw, as many as the pool holds at most.
	/// <code>
	/// // Chips off the wall where the bullet hit, back toward the gun.
	/// Voxels.ThrowDebris(hit.Point, hit.Normal * 4f, 6);
	/// </code>
	/// </summary>
	public static int ThrowDebris(Vector3 position, Vector3 velocity, int count, Color? color = null)
	{
		if (!Native.IsConnected || count <= 0)
		{
			return 0;
		}
		var packed = 0u;
		if (color is { } c)
		{
			static uint Byte(float v) => (uint)Math.Clamp(MathF.Round(v * 255f), 0f, 255f);
			packed = Byte(c.R) | (Byte(c.G) << 8) | (Byte(c.B) << 16) | (Byte(c.A) << 24);
			packed = packed == 0u ? 1u << 24 : packed;
		}
		return Math.Max(Native.Api->VoxelThrowDebris(&position, &velocity, count, packed), 0);
	}
}
