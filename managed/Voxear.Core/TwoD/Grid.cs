using System.Numerics;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Grid: how large a cell is for the tilemaps on it and under it. Get it with Obj.Grid, or give an Obj one
/// with Obj.AddGrid.
/// <code>
/// level.AddGrid().CellSize = new Vector2(1f, 1f);
/// </code>
/// </summary>
public sealed class Grid : WholeComponent
{
	internal Grid(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.Grid)
	{
	}

	/// <summary>How large a cell is, in metres, across and up.</summary>
	public Vector2 CellSize
	{
		get => Two("cell_size", Vector2.One);
		set => Change("cell_size", PostJson.Of(Vector2.Max(value, new Vector2(0.001f))));
	}

	internal static Grid? Of(Obj obj)
	{
		var grid = new Grid(obj);
		return grid.IsValid ? grid : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Grid";
	}
}
