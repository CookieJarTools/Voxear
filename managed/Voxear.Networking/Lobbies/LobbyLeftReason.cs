namespace Voxear;

/// <summary>Why this game is no longer in its lobby.</summary>
public enum LobbyLeftReason
{
	/// <summary>This game left.</summary>
	Left,

	/// <summary>The owner put this game out.</summary>
	Kicked,

	/// <summary>The owner left, which on the local network ends the lobby.</summary>
	Closed,

	/// <summary>Nothing more came from the owner.</summary>
	Lost,
}
