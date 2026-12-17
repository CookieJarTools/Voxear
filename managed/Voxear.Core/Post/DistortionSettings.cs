using System.Text.Json.Nodes;

namespace Voxear;

/// <summary>
/// Chromatic distortion over the whole picture: colours split one way across it, a lens's bend toward its edges,
/// glitches, a ring pulse from its middle, and how much the world's Distortions show. Every bend splits the colours it
/// moves by Split. Scripts animate it through Post.Change, or play a ready-made pulse with Distortion.Pulse.
/// <code>
/// Post.Change(post =&gt;
/// {
/// 	post.Distortion.Fringe = 0.8f;
/// 	post.Distortion.Colours = ColourSplit.Spectrum;
/// });
/// </code>
/// </summary>
public sealed class DistortionSettings
{
	/// <summary>Colours split one way across the whole picture, in hundredths of its height: 1 is a clear fringe.</summary>
	public float Fringe;

	/// <summary>Which way the fringe splits, in degrees: 0 is red to the right.</summary>
	public float Angle;

	/// <summary>Bends the picture toward its edges, as a wide lens: above 0 swells the middle, below 0 pinches it.</summary>
	public float Lens;

	/// <summary>How far colours split as anything bends them: 0 bends them together.</summary>
	public float Split = 1f;

	/// <summary>Red, green and blue apart, or a soft spectrum of hues.</summary>
	public ColourSplit Colours = ColourSplit.Rgb;

	/// <summary>How much the picture tears into shifted pieces, from 0 to 1.</summary>
	public float Glitch;

	/// <summary>How many times a second the glitch changes.</summary>
	public float GlitchSpeed = 12f;

	/// <summary>How tall each glitch piece is, as a share of the screen's height.</summary>
	public float GlitchSize = 0.04f;

	/// <summary>Bands across the screen, or square blocks.</summary>
	public GlitchShape GlitchShape = GlitchShape.Bands;

	/// <summary>A ring that bends the picture out from its middle: how strong.</summary>
	public float Pulse;

	/// <summary>How far out the ring is, as a share of half the screen's diagonal.</summary>
	public float PulseRadius = 0.5f;

	/// <summary>How wide the ring is, as the same share.</summary>
	public float PulseWidth = 0.15f;

	/// <summary>Moves the bend in steps of this many pixels, for a blocky look, as of voxels: 0 for smooth.</summary>
	public int Blocks;

	/// <summary>How much the world's Distortions and distortion particles show: 1 as they are, 0 not at all.</summary>
	public float Local = 1f;

	/// <summary>A colour laid over what is bent, as much as it is bent.</summary>
	public Color Tint = new(0.6f, 0.85f, 1f);

	/// <summary>How much of the tint shows where the picture bends most.</summary>
	public float TintAmount;

	internal void Read(JsonObject from)
	{
		PostJson.Read(from, "fringe", ref Fringe);
		PostJson.Read(from, "angle", ref Angle);
		PostJson.Read(from, "lens", ref Lens);
		PostJson.Read(from, "split", ref Split);
		PostJson.ReadChoice(from, "colours", ref Colours);
		PostJson.Read(from, "glitch", ref Glitch);
		PostJson.Read(from, "glitch_speed", ref GlitchSpeed);
		PostJson.Read(from, "glitch_size", ref GlitchSize);
		PostJson.ReadChoice(from, "glitch_shape", ref GlitchShape);
		PostJson.Read(from, "pulse", ref Pulse);
		PostJson.Read(from, "pulse_radius", ref PulseRadius);
		PostJson.Read(from, "pulse_width", ref PulseWidth);
		PostJson.Read(from, "blocks", ref Blocks);
		PostJson.Read(from, "local", ref Local);
		PostJson.Read(from, "tint", ref Tint);
		PostJson.Read(from, "tint_amount", ref TintAmount);
	}

	internal void Write(JsonObject to)
	{
		to["fringe"] = Fringe;
		to["angle"] = Angle;
		to["lens"] = Lens;
		to["split"] = Split;
		to["colours"] = PostJson.Of(Colours);
		to["glitch"] = Glitch;
		to["glitch_speed"] = GlitchSpeed;
		to["glitch_size"] = GlitchSize;
		to["glitch_shape"] = PostJson.Of(GlitchShape);
		to["pulse"] = Pulse;
		to["pulse_radius"] = PulseRadius;
		to["pulse_width"] = PulseWidth;
		to["blocks"] = Blocks;
		to["local"] = Local;
		to["tint"] = PostJson.Of(Tint);
		to["tint_amount"] = TintAmount;
	}
}
