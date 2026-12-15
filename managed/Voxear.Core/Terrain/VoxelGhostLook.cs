namespace Voxear;

/// <summary>
/// How a print's ghost (<see cref="Voxels.Ghost(VoxelPrint, System.Numerics.Vector3, System.Numerics.Vector3, VoxelGhostLook?)"/>)
/// looks: the colour it is tinted, how much of that colour it takes over its own, how much it hides what is behind it,
/// how much of it shows where the ground or a wall is in front of it, and its outline.
/// <code>
/// // The game's own rule says where a piece goes: green or red as it says.
/// Voxels.Ghost(Wall, aim, new Vector3(0f, turn, 0f), VoxelGhostLook.Placing(canPlace));
///
/// // A faint blue ghost with a white outline three pixels wide.
/// var look = new VoxelGhostLook { Tint = new Color(0.3f, 0.6f, 1f), Opacity = 0.3f, Outline = Color.White, OutlineWidth = 3f };
/// Voxels.Ghost(Wall, aim, new Vector3(0f, turn, 0f), look);
/// </code>
/// </summary>
public readonly record struct VoxelGhostLook
{
	/// <summary>The green of a piece that can be placed.</summary>
	public static readonly Color Green = new(0.25f, 0.9f, 0.4f);

	/// <summary>The red of a piece that cannot.</summary>
	public static readonly Color Red = new(0.95f, 0.22f, 0.2f);

	public VoxelGhostLook()
	{
	}

	/// <summary>The look of a piece being placed, green where <paramref name="canPlace"/>, else red.</summary>
	public static VoxelGhostLook Placing(bool canPlace) => new() { Tint = canPlace ? Green : Red };

	/// <summary>The colour it is tinted: green where it fits and red where not unless given.</summary>
	public Color? Tint { get; init; }

	/// <summary>How much of its tint it takes over its own colours, from 0, its own, to 1, the tint alone.</summary>
	public float TintAmount { get; init; } = 0.6f;

	/// <summary>How much it hides what is behind it, from 0 to 1.</summary>
	public float Opacity { get; init; } = 0.5f;

	/// <summary>How much of it shows where the scene is in front of it, times its opacity: 0 hides that part.</summary>
	public float Behind { get; init; } = 0.35f;

	/// <summary>How wide its outline is, in pixels, up to 4; 0 for none.</summary>
	public float OutlineWidth { get; init; } = 2f;

	/// <summary>Its outline's colour, its alpha how much it covers: its tint's unless given.</summary>
	public Color? Outline { get; init; }

	/// <summary>The look as the engine takes it, 13 numbers.</summary>
	internal unsafe void Write(float* numbers)
	{
		var tint = Tint ?? Color.Clear;
		var outline = Outline ?? Color.Clear;
		(numbers[0], numbers[1], numbers[2], numbers[3]) = (tint.R, tint.G, tint.B, Tint is null ? 0f : 1f);
		(numbers[4], numbers[5], numbers[6], numbers[7]) = (TintAmount, Opacity, Behind, OutlineWidth);
		(numbers[8], numbers[9], numbers[10], numbers[11]) = (outline.R, outline.G, outline.B, outline.A);
		numbers[12] = Outline is null ? 0f : 1f;
	}
}
