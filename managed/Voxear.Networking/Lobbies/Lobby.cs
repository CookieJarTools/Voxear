using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.Loader;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Voxear.Interop;
using Voxear.Scripting;

namespace Voxear;

/// <summary>
/// The lobby this game is in: where players gather before they play, and the easy way to play together. Host one, and
/// friends join it and its game; or join any open one that fits:
/// <code>
/// await Lobby.Host(maxPlayers: 4);           // others join by Lobby.Code, and drop straight into the game
///
/// // On another machine:
/// await Lobby.QuickJoin();                    // joins an open lobby and its game, or hosts one
/// Lobby.MemberJoined += member => Log.Info($"{member.Name} joined");
/// </code>
/// Lobbies are Steam's where the game has Steam, and else found on the local network. Once the owner starts the game,
/// everyone in the lobby joins it as a client joins a server, and Net takes over. Lobbies (the full way) makes, finds
/// and joins them with every choice open.
/// </summary>
public static class Lobby
{
	private static LobbySnapshot state = LobbySnapshot.None;
	private static TaskCompletionSource<bool>? entering;
	private static TaskCompletionSource<IReadOnlyList<LobbyListing>>? finding;

	/// <summary>This game made a lobby, or joined one: it is in it now.</summary>
	public static event Action? Entered;

	public static event Action<LobbyJoinFailure>? JoinFailed;

	public static event Action<LobbyLeftReason>? Left;

	/// <summary>Anything about the lobby changed: its data, a member's, who is in it.</summary>
	public static event Action? Changed;

	public static event Action<LobbyMember>? MemberJoined;

	public static event Action<LobbyMember>? MemberLeft;

	/// <summary>A line of chat, and who said it.</summary>
	public static event Action<LobbyMember, string>? MessageReceived;

	/// <summary>The lobby's game started: on the owner's machine it is hosted, on the others' it is being joined.</summary>
	public static event Action? GameStarting;

	public static bool IsIn => state.Id.HasValue;

	/// <summary>Whether it is making or joining a lobby.</summary>
	public static bool IsBusy => state.IsBusy || entering is not null;

	public static LobbyId? Id => state.Id;

	/// <summary>The lobby's code, for others to join it by: show it on the lobby screen.</summary>
	public static string Code => state.Id?.Code ?? "";

	public static LobbyKind Kind => state.Kind;

	public static int MaxMembers => state.MaxMembers;

	/// <summary>Everyone in the lobby, the owner first.</summary>
	public static IReadOnlyList<LobbyMember> Members => state.Members;

	public static LobbyMember? Owner => state.Members.FirstOrDefault(member => member.IsOwner);

	/// <summary>This game's player in the lobby.</summary>
	public static LobbyMember? Me => state.Members.FirstOrDefault(member => member.IsMe);

	public static bool IsOwner => Me?.IsOwner ?? false;

	public static bool IsGameStarted => state.GameStarted;

	public static LobbyProvider Provider => state.Provider;

	/// <summary>Whether more may join; set by the owner alone, for example to close the lobby once the game begins.</summary>
	public static bool Joinable
	{
		get => state.Joinable;
		set => Ask(NativeLobby.SetJoinable, new JsonObject { ["joinable"] = value });
	}

	/// <summary>
	/// This player's name in lobbies on the local network: the system's user name until the game names them. It can
	/// change only outside a lobby; a store names its players itself.
	/// </summary>
	public static string PlayerName
	{
		get => Refresh().Name;
		set => Ask(NativeLobby.SetName, new JsonObject { ["name"] = value });
	}

	/// <summary>
	/// Makes a lobby and hosts its game in it at once: everyone who joins the lobby, now or later, drops straight into
	/// the game. True once the lobby is made.
	/// </summary>
	public static async Task<bool> Host(int maxPlayers = 4, LobbyKind kind = LobbyKind.FriendsOnly)
	{
		if (!await Lobbies.Create(new LobbyOptions { MaxMembers = maxPlayers, Kind = kind }))
		{
			return false;
		}
		StartGame();
		return true;
	}

	/// <summary>Joins an open lobby that fits the query, and its game; where none does, hosts one.</summary>
	public static async Task<bool> QuickJoin(LobbyQuery? query = null, int maxPlayers = 4)
	{
		foreach (var lobby in await Lobbies.Find(query ?? new LobbyQuery()))
		{
			if (await lobby.Join())
			{
				return true;
			}
		}
		return await Host(maxPlayers);
	}

	/// <summary>Joins the lobby a code names, as a friend read it out, and its game once started.</summary>
	public static Task<bool> JoinCode(string code)
	{
		return LobbyId.TryParse(code, out var id) ? Lobbies.Join(id) : Task.FromResult(false);
	}

	/// <summary>
	/// Starts the lobby's game: the owner hosts it, and everyone in the lobby, and anyone joining later, joins it. The
	/// owner's alone.
	/// </summary>
	public static void StartGame()
	{
		Ask(NativeLobby.StartGame);
	}

	/// <summary>Leaves the lobby; an owner leaving a lobby on the local network ends it. A game it is in goes on.</summary>
	public static void Leave()
	{
		Ask(NativeLobby.Leave);
	}

	/// <summary>Sends a line of chat to everyone in the lobby.</summary>
	public static void Say(string text)
	{
		Ask(NativeLobby.Say, new JsonObject { ["text"] = text });
	}

	/// <summary>Sets the lobby's data under a key, which searches test and everyone sees: the owner's alone.</summary>
	public static void Set<T>(LobbyKey<T> key, T value)
	{
		Ask(NativeLobby.SetData, new JsonObject { ["key"] = key.Name, ["value"] = LobbyText.Write(value) });
	}

	/// <summary>Takes a key away from the lobby's data: the owner's alone.</summary>
	public static void Remove<T>(LobbyKey<T> key)
	{
		Ask(NativeLobby.SetData, new JsonObject { ["key"] = key.Name, ["value"] = "" });
	}

	/// <summary>The lobby's data under a key, or the type's default where there is none.</summary>
	public static T? Get<T>(LobbyKey<T> key)
	{
		return LobbyText.TryRead<T>(state.Data.GetValueOrDefault(key.Name), out var value) ? value : default;
	}

	/// <summary>Sets what this player says of themselves, such as being ready, which everyone in the lobby sees.</summary>
	public static void SetMine<T>(LobbyKey<T> key, T value)
	{
		Ask(NativeLobby.SetMemberData, new JsonObject { ["key"] = key.Name, ["value"] = LobbyText.Write(value) });
	}

	/// <summary>
	/// Opens Steam's overlay to invite friends to the lobby; a friend who accepts joins it, and its game, with no code
	/// of the game's own. False where there is no such overlay, as on the local network: friends join by Code there.
	/// </summary>
	public static bool Invite()
	{
		if (NativeLobby.Call(NativeLobby.Invite) is not { } answer)
		{
			return false;
		}
		state = new LobbySnapshot(answer);
		return answer["invited"]?.GetValue<bool>() ?? false;
	}

	/// <summary>Puts a member out of the lobby: the owner's alone.</summary>
	public static void Kick(LobbyMember member)
	{
		Ask(NativeLobby.Kick, new JsonObject { ["member"] = member.Id.ToString() });
	}

	internal static Task<bool> Enter(int call, JsonObject args)
	{
		if (entering is not null || IsIn)
		{
			return Task.FromResult(false);
		}
		if (NativeLobby.Call(call, args) is not { } answer)
		{
			return Task.FromResult(false);
		}
		state = new LobbySnapshot(answer);
		entering = new TaskCompletionSource<bool>();
		return entering.Task;
	}

	internal static Task<IReadOnlyList<LobbyListing>> Find(LobbyQuery query)
	{
		if (finding is not null)
		{
			return finding.Task;
		}
		if (NativeLobby.Call(NativeLobby.Find, query.ToJson()) is null)
		{
			return Task.FromResult<IReadOnlyList<LobbyListing>>([]);
		}
		finding = new TaskCompletionSource<IReadOnlyList<LobbyListing>>();
		return finding.Task;
	}

	/// <summary>Each frame: what happened in the lobby since the last, told in order.</summary>
	internal static void Dispatch()
	{
		if (NativeLobby.Call(NativeLobby.TakeEvents) is not JsonArray events || events.Count == 0)
		{
			return;
		}
		var before = state;
		Refresh();
		foreach (var happened in events)
		{
			Tell(happened, before);
		}
	}

	internal static void Forget(AssemblyLoadContext old)
	{
		Entered = GameCode.Without(Entered, old);
		JoinFailed = GameCode.Without(JoinFailed, old);
		Left = GameCode.Without(Left, old);
		Changed = GameCode.Without(Changed, old);
		MemberJoined = GameCode.Without(MemberJoined, old);
		MemberLeft = GameCode.Without(MemberLeft, old);
		MessageReceived = GameCode.Without(MessageReceived, old);
		GameStarting = GameCode.Without(GameStarting, old);
	}

	private static void Tell(JsonNode? happened, LobbySnapshot before)
	{
		var member = LobbySnapshot.Number(happened?["member"]);
		var who = state.Member(member) ?? before.Member(member) ?? new LobbyMember(member, "", false, false, new Dictionary<string, string>());
		switch (LobbySnapshot.Text(happened?["kind"]))
		{
			case "created" or "joined":
				Settle(true);
				Entered?.Invoke();
				break;
			case "join_failed":
				Settle(false);
				JoinFailed?.Invoke(Failure(LobbySnapshot.Text(happened?["reason"])));
				break;
			case "found":
				var found = (happened?["lobbies"] as JsonArray ?? []).Select(LobbySnapshot.Listing).ToList();
				var search = finding;
				finding = null;
				search?.TrySetResult(found);
				break;
			case "changed":
				Changed?.Invoke();
				break;
			case "member_joined":
				MemberJoined?.Invoke(who);
				break;
			case "member_left":
				MemberLeft?.Invoke(who);
				break;
			case "message":
				MessageReceived?.Invoke(who, LobbySnapshot.Text(happened?["text"]));
				break;
			case "left":
				Left?.Invoke(Reason(LobbySnapshot.Text(happened?["reason"])));
				break;
			case "game_started":
				GameStarting?.Invoke();
				break;
		}
	}

	private static void Settle(bool entered)
	{
		var waiting = entering;
		entering = null;
		waiting?.TrySetResult(entered);
	}

	private static LobbyJoinFailure Failure(string reason)
	{
		return reason switch
		{
			"full" => LobbyJoinFailure.Full,
			"closed" => LobbyJoinFailure.Closed,
			"other_game" => LobbyJoinFailure.OtherGame,
			_ => LobbyJoinFailure.NotFound,
		};
	}

	private static LobbyLeftReason Reason(string reason)
	{
		return reason switch
		{
			"kicked" => LobbyLeftReason.Kicked,
			"closed" => LobbyLeftReason.Closed,
			"lost" => LobbyLeftReason.Lost,
			_ => LobbyLeftReason.Left,
		};
	}

	private static LobbySnapshot Refresh()
	{
		state = new LobbySnapshot(NativeLobby.Call(NativeLobby.State));
		return state;
	}

	private static void Ask(int call, JsonObject? args = null)
	{
		if (NativeLobby.Call(call, args) is { } answer)
		{
			state = new LobbySnapshot(answer);
		}
	}
}
