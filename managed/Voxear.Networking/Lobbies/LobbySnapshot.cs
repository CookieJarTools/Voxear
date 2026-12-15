using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;

namespace Voxear;

/// <summary>The lobbies as the engine last told them: this game's lobby, if any, and what the last search found.</summary>
internal sealed class LobbySnapshot
{
	public static readonly LobbySnapshot None = new(null);

	public LobbySnapshot(JsonNode? state)
	{
		Provider = Text(state?["provider"]) switch
		{
			"local" => LobbyProvider.Local,
			"steam" => LobbyProvider.Steam,
			_ => LobbyProvider.None,
		};
		Name = Text(state?["name"]);
		IsBusy = state?["busy"]?.GetValue<bool>() ?? false;
		Found = (state?["found"] as JsonArray ?? []).Select(Listing).ToList();
		var lobby = state?["lobby"] as JsonObject;
		if (lobby is null)
		{
			return;
		}
		Id = new LobbyId(Number(lobby["id"]));
		Kind = Text(lobby["kind"]) switch
		{
			"public" => LobbyKind.Public,
			"private" => LobbyKind.Private,
			_ => LobbyKind.FriendsOnly,
		};
		MaxMembers = lobby["max_members"]?.GetValue<int>() ?? 0;
		Joinable = lobby["joinable"]?.GetValue<bool>() ?? false;
		GameStarted = lobby["game_started"]?.GetValue<bool>() ?? false;
		Data = Map(lobby["data"]);
		Members = (lobby["members"] as JsonArray ?? []).Select(Member).ToList();
	}

	public LobbyProvider Provider { get; }

	public string Name { get; }

	public bool IsBusy { get; }

	public LobbyId? Id { get; }

	public LobbyKind Kind { get; }

	public int MaxMembers { get; }

	public bool Joinable { get; }

	public bool GameStarted { get; }

	public IReadOnlyDictionary<string, string> Data { get; } = new Dictionary<string, string>();

	public IReadOnlyList<LobbyMember> Members { get; } = [];

	public IReadOnlyList<LobbyListing> Found { get; }

	public LobbyMember? Member(ulong id)
	{
		return Members.FirstOrDefault(member => member.Id == id);
	}

	internal static ulong Number(JsonNode? node)
	{
		return ulong.TryParse(Text(node), out var number) ? number : 0;
	}

	internal static string Text(JsonNode? node)
	{
		return node is JsonValue value && value.TryGetValue<string>(out var text) ? text : node?.ToJsonString() ?? "";
	}

	internal static IReadOnlyDictionary<string, string> Map(JsonNode? node)
	{
		var map = new Dictionary<string, string>();
		foreach (var (key, value) in node as JsonObject ?? [])
		{
			map[key] = Text(value);
		}
		return map;
	}

	internal static LobbyListing Listing(JsonNode? node)
	{
		var members = node?["members"]?.GetValue<int>() ?? 0;
		var most = node?["max_members"]?.GetValue<int>() ?? 0;
		return new LobbyListing(new LobbyId(Number(node?["id"])), Text(node?["owner_name"]), members, most, Map(node?["data"]));
	}

	private static LobbyMember Member(JsonNode? node)
	{
		var owner = node?["owner"]?.GetValue<bool>() ?? false;
		var me = node?["me"]?.GetValue<bool>() ?? false;
		return new LobbyMember(Number(node?["id"]), Text(node?["name"]), owner, me, Map(node?["data"]));
	}
}
