using System.Numerics;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Blocks
{
	/// <summary>
	/// The Obj drawing the block at <paramref name="position"/> as its model, where its block has a Model: one that
	/// is not valid where the block is drawn as its own faces, or its chunk is not made yet. The Obj is made for the
	/// block and goes with it; tint it, play its clips or make it glow as any Obj drawing a model.
	/// <code>
	/// if (Blocks.ModelAt(hit.Middle) is { IsValid: true } chest)
	/// {
	///     chest.GetComponent&lt;ModelRenderer&gt;().Glow = 2f;
	/// }
	/// </code>
	/// </summary>
	public static Obj ModelAt(Vector3 position)
	{
		return Native.IsConnected ? new Obj(Native.Api->BlockHold(3, &position, null, 0, 0)) : Obj.None;
	}
}
