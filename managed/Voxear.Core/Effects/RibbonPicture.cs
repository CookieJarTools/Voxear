namespace Voxear;

/// <summary>How a Particle System's texture is laid along its ribbon: its left to right along it, its top to bottom across.</summary>
public enum RibbonPicture
{
	/// <summary>No picture: soft at its edges, coloured as its particles are.</summary>
	Off,

	/// <summary>Once along its whole length, from its Obj to its oldest end, riding with the particles as they age: a comet's tail, a sword's swing.</summary>
	Stretch,

	/// <summary>Once between each particle and the next, repeating along it: a chain, footprints, a lightning bolt's links.</summary>
	Tile,
}
