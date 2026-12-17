namespace Voxear;

/// <summary>The common kinds of Distortion, ready made, for Distortion.Play.</summary>
public enum DistortionPreset
{
	/// <summary>A ring running out from a blast, splitting colours as it goes.</summary>
	Shockwave,

	/// <summary>A ring running out across the ground.</summary>
	GroundShockwave,

	/// <summary>A sudden swelling of the air, hard and short.</summary>
	Blast,

	/// <summary>Rings within rings, moving out and fading.</summary>
	Ripple,

	/// <summary>A shimmer rising, always: over a fire or a hot vent.</summary>
	HeatHaze,

	/// <summary>What is behind it turning about its middle, always.</summary>
	Portal,

	/// <summary>What is behind it drawn in and enlarged, always.</summary>
	Lens,

	/// <summary>A shockwave in hard steps, as of voxels.</summary>
	BlockShockwave,
}
