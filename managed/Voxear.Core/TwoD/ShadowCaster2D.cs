using System.Numerics;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Shadow Caster 2D: its outline blocks the light of 2D lights that cast shadows. With no points of its own,
/// its outline is its Obj's sprite's, or a 1 m square. Get it with Obj.ShadowCaster2D, or give an Obj one with
/// Obj.AddShadowCaster2D.
/// <code>
/// crate.AddShadowCaster2D();
/// pillar.AddShadowCaster2D().Points = [new(-0.3f, 0f), new(0.3f, 0f), new(0.3f, 3f), new(-0.3f, 3f)];
/// </code>
/// </summary>
public sealed class ShadowCaster2D : WholeComponent
{
	internal ShadowCaster2D(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.ShadowCaster2D)
	{
	}

	/// <summary>Its outline's corners about the Obj, in metres, in order; none for its sprite's.</summary>
	public Vector2[] Points
	{
		get => TwoDJson.Points(Settings()["points"]);
		set => Change("points", TwoDJson.Of(value));
	}

	/// <summary>Whether it shades its own sprite where its outline is turned from a light.</summary>
	public bool SelfShadows
	{
		get => Switch("self_shadows", false);
		set => Change("self_shadows", value);
	}

	internal static ShadowCaster2D? Of(Obj obj)
	{
		var caster = new ShadowCaster2D(obj);
		return caster.IsValid ? caster : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Shadow Caster 2D";
	}
}
