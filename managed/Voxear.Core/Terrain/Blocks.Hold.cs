using System.Numerics;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Blocks
{
	/// <summary>
	/// Puts <paramref name="count"/> of <paramref name="item"/> on the block at <paramref name="position"/>, shown
	/// standing on its top: a book on a shelf, a sword on a stand. The block must hold items (its Holds setting) and
	/// hold none yet. The item stays there until taken with <see cref="ItemDrops.Take"/>, and falls once its block is
	/// broken. The item, or one that is not valid where nothing was put.
	/// <code>
	/// if (Blocks.HeldAt(hit.Middle) is { IsValid: true } held)
	/// {
	///     inventory.Add(ItemDrops.Take(held));
	/// }
	/// else if (Blocks.Holds(hit.Middle))
	/// {
	///     Blocks.Hold(hit.Middle, inventory.Selected.Item, 1);
	/// }
	/// </code>
	/// </summary>
	public static ItemDrop Hold(Vector3 position, Item item, int count = 1)
	{
		if (!Native.IsConnected || item == null || count <= 0 || string.IsNullOrEmpty(item.Guid))
		{
			return default;
		}
		var bytes = System.Text.Encoding.UTF8.GetBytes(item.Guid);
		fixed (byte* named = bytes)
		{
			return new ItemDrop(Native.Api->BlockHold(0, &position, named, bytes.Length, count));
		}
	}

	/// <summary>The item the block at <paramref name="position"/> holds; one that is not valid where it holds none.</summary>
	public static ItemDrop HeldAt(Vector3 position)
	{
		return Native.IsConnected ? new ItemDrop(Native.Api->BlockHold(1, &position, null, 0, 0)) : default;
	}

	/// <summary>Whether the block at <paramref name="position"/> holds items, as its Holds setting says.</summary>
	public static bool Holds(Vector3 position)
	{
		return Native.IsConnected && Native.Api->BlockHold(2, &position, null, 0, 0) != 0;
	}
}
