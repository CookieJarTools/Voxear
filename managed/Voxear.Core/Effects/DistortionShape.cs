namespace Voxear;

/// <summary>The shape a Distortion bends the picture in.</summary>
public enum DistortionShape
{
	/// <summary>A ring that bends what is under it: a shockwave.</summary>
	Ring,

	/// <summary>A disc that swells what is behind it out from its middle: a blast.</summary>
	Disk,

	/// <summary>Rings within rings, moving out: a ripple.</summary>
	Ripple,

	/// <summary>What is behind it turned about its middle: a portal, a vortex.</summary>
	Twist,

	/// <summary>What is behind it drawn in and enlarged, as through a lens.</summary>
	Zoom,

	/// <summary>A shimmer rising through it, as over a fire or hot ground.</summary>
	Haze,
}
