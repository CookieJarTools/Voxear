using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Tilemap: a layer of tiles in its Grid's cells, the nearest Grid on it or above it. Cells are numbered
/// across and up from the Obj, as the Scene view's tile brush paints them. Get it with Obj.Tilemap, or give an Obj one
/// with Obj.AddTilemap.
/// <code>
/// // The easy way: a floor of grass.
/// var ground = level.AddTilemap();
/// ground.Fill(0, 0, 31, 2, Grass);
///
/// // The full way: dig a hole where a bomb lands, and fill a pond.
/// ground.Set(cell.X, cell.Y, TileAsset.None);
/// ground.Flood(4, 3, Water);
/// if (ground.Get(4, 2) == Grass) { ... }
/// </code>
/// </summary>
public sealed class Tilemap : WholeComponent
{
	internal Tilemap(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.Tilemap)
	{
	}

	/// <summary>The tile in a cell; TileAsset.None for an empty one.</summary>
	public TileAsset Get(int x, int y)
	{
		var found = Cells($"get {x} {y}");
		return string.IsNullOrEmpty(found) ? TileAsset.None : TileAsset.Load(found);
	}

	/// <summary>Puts a tile in a cell, or with TileAsset.None empties it; whether that changed it.</summary>
	public bool Set(int x, int y, TileAsset tile)
	{
		return Cells($"set {x} {y} {Named(tile)}") == "1";
	}

	/// <summary>Fills the box of cells from one corner to the other, both kept; how many changed.</summary>
	public int Fill(int x0, int y0, int x1, int y1, TileAsset tile)
	{
		return Count(Cells($"fill {x0} {y0} {x1} {y1} {Named(tile)}"));
	}

	/// <summary>Fills the cells joined to one that hold what it holds, as a paint bucket does; how many changed.</summary>
	public int Flood(int x, int y, TileAsset tile)
	{
		return Count(Cells($"flood {x} {y} {Named(tile)}"));
	}

	/// <summary>Empties every cell.</summary>
	public void Clear()
	{
		Cells("clear");
	}

	/// <summary>How many cells hold a tile.</summary>
	public int Count()
	{
		return Count(Cells("count"));
	}

	/// <summary>Multiplies its tiles' colours and alpha.</summary>
	public Color Color
	{
		get => TwoDJson.Colour(Settings()["color"], Color.White);
		set => Change("color", TwoDJson.Of(value));
	}

	/// <summary>The sorting layer it is drawn in, by its place in the project's list.</summary>
	public int SortingLayer
	{
		get => (int)Number("sorting_layer", 0f);
		set => Change("sorting_layer", value);
	}

	/// <summary>Its order in its sorting layer: higher is drawn over lower.</summary>
	public int Order
	{
		get => (int)Number("order", 0f);
		set => Change("order", value);
	}

	/// <summary>Whether 2D lights light it.</summary>
	public bool Lit
	{
		get => Switch("lit", true);
		set => Change("lit", value);
	}

	internal static Tilemap? Of(Obj obj)
	{
		var map = new Tilemap(obj);
		return map.IsValid ? map : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Tilemap";
	}

	private string? Cells(string command)
	{
		var answer = NativeComponent.AskOnce(NativeWhole.Whole, Obj, NativeWhole.TilemapCells << 1, command);
		if (answer is null && Native.IsConnected)
		{
			Log.Error($"{this}: {(IsValid ? $"could not {command}" : $"{Obj} has none")}.");
		}
		return answer;
	}

	private static string Named(TileAsset tile)
	{
		return tile.IsSet ? tile.Guid ?? "-" : "-";
	}

	private static int Count(string? answer)
	{
		return int.TryParse(answer, out var count) ? count : 0;
	}
}
