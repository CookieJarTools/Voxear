using System;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// A sprite sheet of the project, a .sprites file, as a field holds it: a picture cut into sprites, each with its own
/// rectangle, pivot and borders. Pick one of its sprites with <see cref="Sprite.In"/>.
/// <code>
/// public SpriteSheetAsset Hero;
/// ...
/// obj.AddSpriteRenderer().Sprite = Sprite.In(Hero, 3);
/// </code>
/// </summary>
public readonly struct SpriteSheetAsset : IEquatable<SpriteSheetAsset>, IAsset<SpriteSheetAsset>
{
	public static readonly SpriteSheetAsset None = default;

	private readonly string? reference;

	private SpriteSheetAsset(string reference)
	{
		this.reference = reference;
	}

	/// <summary>Whether it names a sprite sheet.</summary>
	public bool IsSet => !string.IsNullOrEmpty(reference);

	/// <summary>The asset's GUID or project path, as the scene or code gave it.</summary>
	public string Reference => reference ?? string.Empty;

	string? IAsset<SpriteSheetAsset>.AssetGuid => Guid;

	/// <summary>Its GUID, as the engine keeps it; null when it names none, or away from the engine.</summary>
	internal string? Guid => IsSet ? NativeSaves.Key(NativeSaves.KeyReference, 0, Reference) : null;

	/// <summary>The asset at a project path or GUID, as "Art/Hero.sprites". Nothing is read here, so this never fails.</summary>
	public static SpriteSheetAsset Load(string path)
	{
		return new SpriteSheetAsset(path);
	}

	public static bool operator ==(SpriteSheetAsset left, SpriteSheetAsset right)
	{
		return left.Equals(right);
	}

	public static bool operator !=(SpriteSheetAsset left, SpriteSheetAsset right)
	{
		return !left.Equals(right);
	}

	public bool Equals(SpriteSheetAsset other)
	{
		return Reference == other.Reference;
	}

	public override bool Equals(object? other)
	{
		return other is SpriteSheetAsset asset && Equals(asset);
	}

	public override int GetHashCode()
	{
		return Reference.GetHashCode();
	}

	public override string ToString()
	{
		return IsSet ? Reference : "no sprite sheet";
	}
}
