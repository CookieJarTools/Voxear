using System;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// A sprite a Sprite Renderer draws: a whole picture, or one cut from a sprite sheet by its number there.
/// <code>
/// // The easy way: a picture drawn whole, 16 pixels a metre.
/// renderer.Sprite = Sprite.Of(Texture.Load("Art/Coin.png"));
///
/// // The full way: the fourth sprite cut from a sheet.
/// renderer.Sprite = Sprite.In(SpriteSheetAsset.Load("Art/Hero.sprites"), 3);
/// </code>
/// </summary>
public readonly struct Sprite : IEquatable<Sprite>
{
	public static readonly Sprite None = default;

	private readonly string? key;

	private Sprite(string key)
	{
		this.key = key;
	}

	/// <summary>Whether it names a sprite.</summary>
	public bool IsSet => !string.IsNullOrEmpty(key);

	/// <summary>A picture drawn whole.</summary>
	public static Sprite Of(Texture picture)
	{
		var guid = picture.IsSet ? NativeSaves.Key(NativeSaves.KeyReference, 0, picture.Reference) : null;
		return guid is null ? None : new Sprite(guid);
	}

	/// <summary>The sprite numbered <paramref name="id"/> in a sheet, as its asset's Inspector lists them.</summary>
	public static Sprite In(SpriteSheetAsset sheet, int id)
	{
		return sheet.Guid is { } guid ? new Sprite($"{guid}#{id}") : None;
	}

	/// <summary>As scene files and the engine write it: a GUID, then # and the number for a sheet's.</summary>
	internal string Key => key ?? string.Empty;

	internal static Sprite FromKey(string? key)
	{
		return string.IsNullOrEmpty(key) ? None : new Sprite(key);
	}

	public static bool operator ==(Sprite left, Sprite right)
	{
		return left.Equals(right);
	}

	public static bool operator !=(Sprite left, Sprite right)
	{
		return !left.Equals(right);
	}

	public bool Equals(Sprite other)
	{
		return Key == other.Key;
	}

	public override bool Equals(object? other)
	{
		return other is Sprite sprite && Equals(sprite);
	}

	public override int GetHashCode()
	{
		return Key.GetHashCode();
	}

	public override string ToString()
	{
		return IsSet ? Key : "no sprite";
	}
}
