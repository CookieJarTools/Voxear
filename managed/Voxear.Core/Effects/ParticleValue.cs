namespace Voxear;

/// <summary>
/// A setting of one of an effect's emitters that the effect shows on the Particle System that plays it, to set
/// there with ParticleSystem.SetValue. Which ones an effect shows is chosen on each of its emitters.
/// </summary>
public enum ParticleValue
{
	/// <summary>How many particles it sends out each second.</summary>
	Rate,

	/// <summary>How many it sends out at once as each round starts.</summary>
	Burst,

	/// <summary>How long each lives, in seconds, least and most.</summary>
	Lifetime,

	/// <summary>How fast each sets out, in metres a second, least and most.</summary>
	Speed,

	/// <summary>How wide each is as it starts, in metres, least and most.</summary>
	Size,

	/// <summary>Each particle's colour and opacity as it starts.</summary>
	Color,

	/// <summary>How much brighter than their colour they glow.</summary>
	Intensity,

	/// <summary>How much gravity pulls them, 1 for as much as anything falls.</summary>
	Gravity,

	/// <summary>How bright the light they cast is.</summary>
	Light,
}
