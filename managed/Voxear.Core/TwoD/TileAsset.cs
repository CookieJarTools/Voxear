using System;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// A tile of the project, a .tile file, as a field holds it: what a tilemap's cell draws. A plain tile is one
/// sprite; a rule tile picks its sprite by the cells round it; a terrain tile is drawn on the grid's corners, blended
/// into the terrains beside it or drawn by its sixteen edge tiles.
/// <code>
/// public TileAsset Grass;
/// ...
/// ground.Tilemap!.Fill(0, 0, 15, 3, Grass);
/// </code>
/// </summary>
public readonly struct TileAsset : IEquatable<TileAsset>, IAsset<TileAsset>
{
	public static readonly TileAsset None = default;

	private readonly string? reference;

	private TileAsset(string reference)
	{
		this.reference = reference;
	}

	/// <summary>Whether it names a tile.</summary>
	public bool IsSet => !string.IsNullOrEmpty(reference);

	/// <summary>The asset's GUID or project path, as the scene or code gave it.</summary>
	public string Reference => reference ?? string.Empty;

	string? IAsset<TileAsset>.AssetGuid => Guid;

	/// <summary>Its GUID, as the engine keeps it; null when it names none, or away from the engine.</summary>
	internal string? Guid => IsSet ? NativeSaves.Key(NativeSaves.KeyReference, 0, Reference) : null;

	/// <summary>The asset at a project path or GUID, as "Tiles/Grass.tile". Nothing is read here, so this never fails.</summary>
	public static TileAsset Load(string path)
	{
		return new TileAsset(path);
	}

	public static bool operator ==(TileAsset left, TileAsset right)
	{
		return left.Equals(right);
	}

	public static bool operator !=(TileAsset left, TileAsset right)
	{
		return !left.Equals(right);
	}

	public bool Equals(TileAsset other)
	{
		return Reference == other.Reference;
	}

	public override bool Equals(object? other)
	{
		return other is TileAsset asset && Equals(asset);
	}

	public override int GetHashCode()
	{
		return Reference.GetHashCode();
	}

	public override string ToString()
	{
		return IsSet ? Reference : "no tile";
	}
}
