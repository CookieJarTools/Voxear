namespace Voxear;

/// <summary>Why joining a lobby failed.</summary>
public enum LobbyJoinFailure
{
	/// <summary>Nothing answered for it: it is gone, or out of reach.</summary>
	NotFound,

	Full,

	/// <summary>Its owner lets no more in.</summary>
	Closed,

	/// <summary>It was made by another game, or another version of this one.</summary>
	OtherGame,

	/// <summary>The engine refused, as the Console says, or there is no engine.</summary>
	Refused,
}
