using System;
using System.Text.Json.Nodes;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Decal: a picture laid onto whatever stands in the Obj's box, a scorch mark on a wall, a bullet hole, a
/// splash of mud. The box is the Obj's scale, and the picture is laid along its Z. Get it with Obj.Decal, or give an
/// Obj one with Obj.AddDecal. The quick way to leave marks where things strike is a Particle System's HitDecal.
/// <code>
/// // The easy way: sparks that leave scorch marks where they land.
/// sparks.HitDecal = new HitDecal { Picture = DecalPicture.Scorch, Size = new Vector2(0.2f, 0.4f) };
///
/// // The full way: one placed on a wall, glowing as it cools.
/// var burn = wall.AddDecal();
/// burn.Picture = DecalPicture.Scorch;
/// burn.Glow = 3f;
/// burn.GlowColor = new Color(1f, 0.4f, 0.1f);
/// </code>
/// </summary>
public sealed class Decal : WholeComponent
{
	internal Decal(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.Decal)
	{
	}

	/// <summary>The picture it lays down.</summary>
	public DecalPicture Picture
	{
		get => DecalPicture.FromKey(Settings()["picture"]?.GetValue<string>());
		set => Change("picture", value.Key);
	}

	/// <summary>What it tints what it lies on: black darkens, white leaves it be.</summary>
	public Color Color
	{
		get => Colour("color", new Color(0.05f, 0.04f, 0.035f));
		set => Change("color", PostJson.Of(value));
	}

	/// <summary>How much it shows, 0 to 1.</summary>
	public float Opacity
	{
		get => Number("opacity", 1f);
		set => Change("opacity", Math.Clamp(value, 0f, 1f));
	}

	/// <summary>How brightly it glows over what it lies on, as a hot scorch does: 0 for none.</summary>
	public float Glow
	{
		get => Number("glow", 0f);
		set => Change("glow", Math.Max(value, 0f));
	}

	/// <summary>The colour it glows.</summary>
	public Color GlowColor
	{
		get => Colour("glow_color", new Color(1f, 0.35f, 0.08f));
		set => Change("glow_color", PostJson.Of(value));
	}

	/// <summary>How much it fades on surfaces turned away from its Z: 0 lays it on all alike, 1 fades it out side-on.</summary>
	public float AngleFade
	{
		get => Number("angle_fade", 0.5f);
		set => Change("angle_fade", Math.Clamp(value, 0f, 1f));
	}

	/// <summary>Drawn in this many square pixels across, as block textures are, so it matches a block world; 0 for smooth.</summary>
	public int Pixels
	{
		get => (int)Number("pixels", 0f);
		set => Change("pixels", Math.Clamp(value, 0, 256));
	}

	internal static Decal? Of(Obj obj)
	{
		var decal = new Decal(obj);
		return decal.IsValid ? decal : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Decal";
	}
}
