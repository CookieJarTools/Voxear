using System.Numerics;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Blocks
{
	/// <summary>
	/// Whether the block at <paramref name="position"/> is water: a block of water, or a block of parts with water
	/// inside it, as a slab or a fence put into still water keeps it.
	/// </summary>
	public static bool IsWet(Vector3 position)
	{
		return Native.IsConnected && Native.Api->BlockWet(0, &position) != 0;
	}

	/// <summary>
	/// Puts water inside the block of parts at <paramref name="position"/>, a slab, a stair or a fence, or takes it
	/// out: it is drawn, swum in and flows from as still water, in a Block World of cubes. A block of parts put
	/// into still water keeps it of itself. Whether it changed.
	/// <code>
	/// if (Blocks.IsWet(hit.Middle) &amp;&amp; Blocks.SetWet(hit.Middle, false))
	/// {
	///     inventory.TurnHeldInto(waterBucket);
	/// }
	/// </code>
	/// </summary>
	public static bool SetWet(Vector3 position, bool wet)
	{
		return Native.IsConnected && Native.Api->BlockWet(wet ? 1 : 2, &position) != 0;
	}
}
