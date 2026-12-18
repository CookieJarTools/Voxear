using System;
using System.Numerics;
using Voxear.Interop;

namespace Voxear;

/// <summary>What kind of 2D light.</summary>
public enum Light2DKind
{
	/// <summary>Lights everything alike: the level's ambient light.</summary>
	Global,

	/// <summary>Round, fading from its inner radius out to its outer.</summary>
	Point,

	/// <summary>A point light within a cone about its Obj's X, fading from its inner angle out to its outer.</summary>
	Spot,

	/// <summary>Fills a shape of its own, fading in from its edge.</summary>
	Freeform,
}

/// <summary>
/// An Obj's 2D Light: lights the lit sprites and tiles of the XY plane, raking across their normal maps, and casts the
/// shadows of Shadow Caster 2Ds. Get it with Obj.Light2D, or give an Obj one with Obj.AddLight2D.
/// <code>
/// // The easy way: a torch.
/// var torch = sconce.AddLight2D();
/// torch.Color = new Color(1f, 0.7f, 0.4f);
/// torch.OuterRadius = 5f;
///
/// // The full way: a dim blue night over everything, and a lamp's cone that casts shadows.
/// level.AddLight2D().Kind = Light2DKind.Global;
/// var lamp = post.AddLight2D();
/// lamp.Kind = Light2DKind.Spot;
/// lamp.OuterAngle = 70f;
/// lamp.Shadows = 0.8f;
/// </code>
/// </summary>
public sealed class Light2D : WholeComponent
{
	internal Light2D(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.Light2D)
	{
	}

	public Light2DKind Kind
	{
		get => Choice("kind", Light2DKind.Point);
		set => Change("kind", PostJson.Of(value));
	}

	/// <summary>Its colour, linear from 0 to 1.</summary>
	public Color Color
	{
		get => Colour("color", Color.White);
		set => Change("color", PostJson.Of(value));
	}

	public float Intensity
	{
		get => Number("intensity", 1f);
		set => Change("intensity", Math.Max(value, 0f));
	}

	/// <summary>Point and spot: full brightness out to here, in metres.</summary>
	public float InnerRadius
	{
		get => Number("inner_radius", 0.5f);
		set => Change("inner_radius", Math.Max(value, 0f));
	}

	/// <summary>Point and spot: no light past here, in metres.</summary>
	public float OuterRadius
	{
		get => Number("outer_radius", 4f);
		set => Change("outer_radius", Math.Max(value, 0f));
	}

	/// <summary>Spot: full brightness within this angle across the cone, in degrees.</summary>
	public float InnerAngle
	{
		get => Number("inner_angle", 30f);
		set => Change("inner_angle", Math.Clamp(value, 0f, 360f));
	}

	/// <summary>Spot: no light past this angle across the cone, in degrees.</summary>
	public float OuterAngle
	{
		get => Number("outer_angle", 60f);
		set => Change("outer_angle", Math.Clamp(value, 0f, 360f));
	}

	/// <summary>Freeform: its shape's corners about the Obj, in metres, in order; fewer than three for a 2 m square.</summary>
	public Vector2[] Points
	{
		get => TwoDJson.Points(Settings()["points"]);
		set => Change("points", TwoDJson.Of(value));
	}

	/// <summary>Freeform: how far in from its edge it fades up to full, in metres.</summary>
	public float Falloff
	{
		get => Number("falloff", 0.5f);
		set => Change("falloff", Math.Max(value, 0f));
	}

	/// <summary>How far in front of the sprites it stands, in metres, for how normal maps take it: low lights rake across them.</summary>
	public float Height
	{
		get => Number("height", 1f);
		set => Change("height", Math.Max(value, 0f));
	}

	/// <summary>How dark the shadows of shadow casters are, 0 for none to 1 for black.</summary>
	public float Shadows
	{
		get => Number("shadows", 0f);
		set => Change("shadows", Math.Clamp(value, 0f, 1f));
	}

	internal static Light2D? Of(Obj obj)
	{
		var light = new Light2D(obj);
		return light.IsValid ? light : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s 2D Light";
	}
}
