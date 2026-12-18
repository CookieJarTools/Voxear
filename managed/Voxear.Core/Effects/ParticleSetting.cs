using System.Numerics;

namespace Voxear;

/// <summary>
/// One of the values an effect shows, set for one play of it: which emitter, by its place in the effect from 0,
/// which value, and what to, as ParticleSystem.SetValue takes it. Made with Of.
/// <code>
/// // The same fire, burning low and blue, where the torch is dropped.
/// Particles.Play(ParticleEffect.Load("Effects/Torch.particles"), torch.WorldPosition,
///     ParticleSetting.Of(0, ParticleValue.Rate, 10f),
///     ParticleSetting.Of(0, ParticleValue.Color, new Color(0.3f, 0.5f, 1f)));
/// </code>
/// </summary>
public readonly record struct ParticleSetting(int Emitter, ParticleValue Value, Vector4 Set)
{
	/// <summary>A number: Rate, Burst, Intensity, Gravity or Light.</summary>
	public static ParticleSetting Of(int emitter, ParticleValue value, float number)
	{
		return new ParticleSetting(emitter, value, new Vector4(number, 0f, 0f, 0f));
	}

	/// <summary>A range, least and most: Lifetime, Speed or Size.</summary>
	public static ParticleSetting Of(int emitter, ParticleValue value, Vector2 range)
	{
		return new ParticleSetting(emitter, value, new Vector4(range, 0f, 0f));
	}

	/// <summary>A colour, as it looks on screen: Color.</summary>
	public static ParticleSetting Of(int emitter, ParticleValue value, Color color)
	{
		return new ParticleSetting(emitter, value, new Vector4(color.R, color.G, color.B, color.A));
	}
}
