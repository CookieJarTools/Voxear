namespace Voxear;

/// <summary>Whose lobbies they are.</summary>
public enum LobbyProvider
{
	/// <summary>No lobbies are open yet, or there is no engine.</summary>
	None,

	/// <summary>The local network's, with no store.</summary>
	Local,

	Steam,
}
