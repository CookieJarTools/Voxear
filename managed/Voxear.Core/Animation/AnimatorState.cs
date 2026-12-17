namespace Voxear;

/// <summary>
/// The state a layer of an Animator's graph is in: its name, how far through it the layer is (0 at its start, 1 at
/// its end, and on past 1 as a loop goes round), and how many seconds it has been in it.
/// </summary>
public readonly record struct AnimatorState(string Name, float Through, float Seconds)
{
	/// <summary>No state, as for an Animator without a graph.</summary>
	public static readonly AnimatorState None = new(string.Empty, 0f, 0f);

	/// <summary>False for no state.</summary>
	public bool IsValid => !string.IsNullOrEmpty(Name);
}
