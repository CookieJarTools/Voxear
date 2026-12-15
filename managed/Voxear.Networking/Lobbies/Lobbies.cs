using System.Collections.Generic;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// Lobbies the full way: made with every choice, found by tests of their data, and joined by id. Lobby is the lobby
/// this game is in, once it is in one.
/// <code>
/// var made = await Lobbies.Create(new LobbyOptions { Kind = LobbyKind.Public, MaxMembers = 8 }.With(Keys.Mode, GameMode.Versus));
///
/// // On another machine:
/// var found = await Lobbies.Find(new LobbyQuery().Where(Keys.Mode, GameMode.Versus).WithFree(2));
/// if (found.Count > 0)
/// {
///     await found[0].Join();
/// }
/// </code>
/// </summary>
public static class Lobbies
{
	/// <summary>Makes a lobby this game owns; true once made. The game starts when the owner calls Lobby.StartGame.</summary>
	public static Task<bool> Create(LobbyOptions options)
	{
		return Lobby.Enter(NativeLobby.Create, options.ToJson());
	}

	/// <summary>Looks for lobbies of this game that fit the query, fullest first.</summary>
	public static Task<IReadOnlyList<LobbyListing>> Find(LobbyQuery query)
	{
		return Lobby.Find(query);
	}

	/// <summary>Joins a lobby found, or named by its code; true once in it. If its game started, this game joins it too.</summary>
	public static Task<bool> Join(LobbyId id)
	{
		return Lobby.Enter(NativeLobby.Join, new JsonObject { ["lobby"] = id.Value.ToString() });
	}
}
