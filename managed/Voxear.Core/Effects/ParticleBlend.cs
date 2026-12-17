namespace Voxear;

/// <summary>How a Particle System's particles show over what is behind them.</summary>
public enum ParticleBlend
{
	/// <summary>Covering it as much as they are opaque: smoke, dust, spray.</summary>
	Alpha,

	/// <summary>Adding their light to it: sparks, fire, magic.</summary>
	Additive,

	/// <summary>
	/// Drawing no colour, but bending the picture behind them and splitting its colours, as the system's Distortion
	/// settings say: shockwaves, heat, warping magic.
	/// </summary>
	Distortion,
}
