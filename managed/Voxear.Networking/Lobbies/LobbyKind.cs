namespace Voxear;

/// <summary>Who may find and join a lobby.</summary>
public enum LobbyKind
{
	/// <summary>Found by anyone looking.</summary>
	Public,

	/// <summary>Found by the owner's friends; on the local network, by anyone.</summary>
	FriendsOnly,

	/// <summary>Joined only by invitation or its code.</summary>
	Private,
}
