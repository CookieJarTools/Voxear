using System.Numerics;
using System.Text.Json.Nodes;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Distortion: a shape that bends the picture behind it and splits its colours as it bends them, a
/// shockwave's ring, a blast's bulge, ripples, a portal's twist, a lens's pull or heat haze. With a Duration it plays
/// once, or again and again, growing from its middle and fading. Get it with Obj.Distortion, or give an Obj one with
/// Obj.AddDistortion. The quick way is a preset played at a place, or a pulse over the whole screen.
/// <code>
/// // The easy way: a preset where a shell lands, and a jolt as the player is hit.
/// Distortion.Play(DistortionPreset.Shockwave, shell.WorldPosition);
/// Distortion.Pulse(ScreenPulse.Hit);
///
/// // The full way: every setting of an Obj's own.
/// var portal = Obj.AddDistortion();
/// portal.Shape = DistortionShape.Twist;
/// portal.Radius = 2f;
/// portal.Twist = 180f;
/// portal.Split = 0.8f;
/// </code>
/// </summary>
public sealed class Distortion : WholeComponent
{
	internal Distortion(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.Distortion)
	{
	}

	/// <summary>The shape it bends the picture in.</summary>
	public DistortionShape Shape
	{
		get => Choice("shape", DistortionShape.Ring);
		set => Change("shape", PostJson.Of(value));
	}

	/// <summary>Square to the camera, or lying flat on its Obj.</summary>
	public DistortionFacing Facing
	{
		get => Choice("facing", DistortionFacing.Camera);
		set => Change("facing", PostJson.Of(value));
	}

	/// <summary>How far out it reaches from its Obj, in metres.</summary>
	public float Radius
	{
		get => Number("radius", 3f);
		set => Change("radius", value);
	}

	/// <summary>How far it moves the picture, as a share of its own size on screen: 0.05 is faint, 0.3 hard.</summary>
	public float Strength
	{
		get => Number("strength", 0.12f);
		set => Change("strength", value);
	}

	/// <summary>How far colours split apart as it bends them: 0 bends them together.</summary>
	public float Split
	{
		get => Number("split", 0.5f);
		set => Change("split", value);
	}

	/// <summary>How wide a Ring's band, or a Ripple's waves, are, as a share of its radius.</summary>
	public float Width
	{
		get => Number("width", 0.3f);
		set => Change("width", value);
	}

	/// <summary>Turns what it moves about its middle as well, in degrees, most at its middle.</summary>
	public float Twist
	{
		get => Number("twist", 0f);
		set => Change("twist", value);
	}

	/// <summary>How fast a Ripple's waves and a Haze's shimmer move.</summary>
	public float Speed
	{
		get => Number("speed", 1f);
		set => Change("speed", value);
	}

	/// <summary>Steps across its radius, for a blocky look, as of voxels: 0 for smooth.</summary>
	public int Blocks
	{
		get => (int)Number("blocks", 0f);
		set => Change("blocks", value);
	}

	/// <summary>Seconds it plays for, growing out from its middle and fading; 0 for always, as it is.</summary>
	public float Duration
	{
		get => Number("duration", 0f);
		set => Change("duration", value);
	}

	/// <summary>Plays again each time it ends.</summary>
	public bool Looping
	{
		get => Switch("looping", false);
		set => Change("looping", value);
	}

	/// <summary>While it plays, it grows from its middle and fades; off, it keeps its size and fades in and out.</summary>
	public bool Grow
	{
		get => Switch("grow", true);
		set => Change("grow", value);
	}

	/// <summary>Its Obj is destroyed once it has played, as a burst's is.</summary>
	public bool DestroyWhenDone
	{
		get => Switch("destroy_when_done", false);
		set => Change("destroy_when_done", value);
	}

	/// <summary>
	/// Plays a preset at a point in the world, `size` times as large as it is made, on an Obj of its own; one that plays
	/// once takes its Obj away when it is done. Keep what it returns to change or move it. Null away from the engine.
	/// </summary>
	public static Distortion? Play(DistortionPreset preset, Vector3 position, float size = 1f)
	{
		return PlayAsked(preset, position, size, Obj.None);
	}

	/// <summary>Plays a preset on an Obj of its own under `parent`, `offset` from it, going where it goes.</summary>
	public static Distortion? Play(DistortionPreset preset, Obj parent, Vector3 offset = default, float size = 1f)
	{
		return PlayAsked(preset, offset, size, parent);
	}

	/// <summary>
	/// Lays a quick distortion over the whole screen, `strength` times as strong as it is made, for a moment: a hit, a
	/// bad wound, a blast's ring, a glitch. Pulses add to Post's own distortion settings and to one another.
	/// </summary>
	public static void Pulse(ScreenPulse pulse, float strength = 1f)
	{
		var asked = new JsonObject { ["pulse"] = PostJson.Of(pulse), ["strength"] = strength };
		NativePost.Call(NativePost.DistortionPulse, asked.ToJsonString());
	}

	private static Distortion? PlayAsked(DistortionPreset preset, Vector3 at, float size, Obj parent)
	{
		var asked = new JsonObject
		{
			["preset"] = PostJson.Of(preset),
			["at"] = PostJson.Of(at),
			["size"] = size,
		};
		if (parent.IsValid)
		{
			asked["parent"] = parent.Id;
		}
		var answer = NativePost.Call(NativePost.DistortionPlay, asked.ToJsonString());
		return answer is not null && ulong.TryParse(answer, out var id) && id != 0 ? Of(new Obj(id)) : null;
	}

	internal static Distortion? Of(Obj obj)
	{
		var distortion = new Distortion(obj);
		return distortion.IsValid ? distortion : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Distortion";
	}
}
