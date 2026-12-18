namespace Voxear;

/// <summary>What happens to a particle that its system's sub-emitter sends out more particles where it happens.</summary>
public enum ParticleEvent
{
	/// <summary>Nothing: the sub-emitter sends out nothing.</summary>
	Off,

	/// <summary>As it is sent out: a trail of smoke behind each spark.</summary>
	Birth,

	/// <summary>As its life ends, or it dies where it strikes something: a firework's burst where its rocket dies.</summary>
	Death,

	/// <summary>Each time it strikes what it meets, as its Collision says: sparks where a shell lands.</summary>
	Hit,
}
