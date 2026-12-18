namespace Voxear;

/// <summary>What a Particle System does while no camera sees it, and past its MaxDistance.</summary>
public enum ParticleOffScreen
{
	/// <summary>A looping system sleeps; one that plays once keeps going, so it plays out where no one looks.</summary>
	Auto,

	/// <summary>Its particles stop still and it sends out none until it is seen again, then it carries on from there.</summary>
	Sleep,

	/// <summary>It keeps going, seen or not.</summary>
	KeepGoing,
}
