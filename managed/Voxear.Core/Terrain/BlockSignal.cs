namespace Voxear;

/// <summary>
/// What part of a circuit a block is: a pressure plate on while something stands on it, a wire carrying a signal to
/// what it touches, a delay sending on what comes in a while later, or a gate sending out of its front what its kind
/// makes of the signals into it. A lever and a button that are on give a signal too.
/// </summary>
public enum BlockSignal
{
	None,
	Plate,
	Wire,
	Delay,
	And,
	Or,
	Not,
	Xor,
}
