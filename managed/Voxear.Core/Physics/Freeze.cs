using System;

namespace Voxear;

/// <summary>
/// The axes physics holds a Rigidbody or a Character Controller on: its position along each, where it was put, and its
/// turning about each. Physics holds them itself, step by step, so nothing jitters as a correction in a script would.
/// <code>
/// // A 2.5D game: everything moves and tumbles only in the play plane.
/// crate.Rigidbody.Freeze = Freeze.Plane;
/// player.CharacterController.Freeze = Freeze.PositionZ;
/// </code>
/// </summary>
[Flags]
public enum Freeze
{
	None = 0,
	PositionX = 1,
	PositionY = 2,
	PositionZ = 4,
	RotationX = 8,
	RotationY = 16,
	RotationZ = 32,

	/// <summary>Held where it is, moving along no axis.</summary>
	Position = PositionX | PositionY | PositionZ,

	/// <summary>Never turning.</summary>
	Rotation = RotationX | RotationY | RotationZ,

	/// <summary>Kept in the XY plane: no moving along Z, and turning only about it.</summary>
	Plane = PositionZ | RotationX | RotationY,

	All = Position | Rotation,
}
