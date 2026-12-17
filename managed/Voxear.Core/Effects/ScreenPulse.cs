namespace Voxear;

/// <summary>Quick screen-wide distortions, laid over the view for a moment and gone, for Distortion.Pulse.</summary>
public enum ScreenPulse
{
	/// <summary>The picture jolts in from its edges, colours split: being hit.</summary>
	Hit,

	/// <summary>The edges split red and bend, slower: being badly hurt.</summary>
	Damage,

	/// <summary>A ring runs out from the middle of the screen.</summary>
	Shockwave,

	/// <summary>The picture tears into shifted bands for a moment.</summary>
	Glitch,
}
