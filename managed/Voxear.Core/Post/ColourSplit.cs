namespace Voxear;

/// <summary>How chromatic distortion splits the picture's colours where it bends it.</summary>
public enum ColourSplit
{
	/// <summary>Red, green and blue apart: three hard fringes.</summary>
	Rgb,

	/// <summary>A rainbow of hues spread along the split, soft and many-coloured.</summary>
	Spectrum,
}
