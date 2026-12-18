using System;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// The picture a Decal lays down: one every project has, such as DecalPicture.Scorch, or one of the project's
/// pictures, with DecalPicture.Of. Its colour tints what it lies on and its alpha says where.
/// <code>
/// mark.Picture = DecalPicture.Hole;
/// poster.Picture = DecalPicture.Of(Texture.Load("Decals/Poster.png"));
/// </code>
/// </summary>
public readonly struct DecalPicture : IEquatable<DecalPicture>
{
	private const string Builtin = "builtin:";

	/// <summary>The picture's GUID, or a built-in decal's name after "builtin:".</summary>
	private readonly string? key;

	private DecalPicture(string key)
	{
		this.key = key;
	}

	/// <summary>A ragged dark blotch, darkest in the middle: burns and blasts.</summary>
	public static DecalPicture Scorch => new(Builtin + "scorch");

	/// <summary>A small dark hole in a ring of chipped surface: bullet strikes.</summary>
	public static DecalPicture Hole => new(Builtin + "hole");

	/// <summary>A blob with drops thrown out round it: mud, paint, blood.</summary>
	public static DecalPicture Splat => new(Builtin + "splat");

	/// <summary>Thin dark cracks out from a middle: a heavy blow on stone or glass.</summary>
	public static DecalPicture Crack => new(Builtin + "crack");

	/// <summary>Whether it is one every project has, rather than one of the project's pictures.</summary>
	public bool IsBuiltin => Key.StartsWith(Builtin, StringComparison.Ordinal);

	internal string Key => key ?? Builtin + "scorch";

	/// <summary>One of the project's pictures.</summary>
	public static DecalPicture Of(Texture picture)
	{
		var guid = picture.IsSet ? NativeSaves.Key(NativeSaves.KeyReference, 0, picture.Reference) : null;
		return new DecalPicture(guid ?? picture.Reference);
	}

	internal static DecalPicture FromKey(string? key)
	{
		return string.IsNullOrEmpty(key) ? Scorch : new DecalPicture(key);
	}

	public static bool operator ==(DecalPicture left, DecalPicture right)
	{
		return left.Equals(right);
	}

	public static bool operator !=(DecalPicture left, DecalPicture right)
	{
		return !left.Equals(right);
	}

	public bool Equals(DecalPicture other)
	{
		return Key == other.Key;
	}

	public override bool Equals(object? other)
	{
		return other is DecalPicture picture && Equals(picture);
	}

	public override int GetHashCode()
	{
		return Key.GetHashCode();
	}

	public override string ToString()
	{
		return Key;
	}
}
