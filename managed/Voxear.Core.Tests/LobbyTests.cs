using System.Linq;
using System.Text.Json.Nodes;

namespace Voxear.Tests;

/// <summary>Lobbies with no engine behind them: codes, typed data, searches and the engine's answers read back.</summary>
internal static class LobbyTests
{
	private enum Mode
	{
		Coop,
		Versus,
	}

	private static readonly LobbyKey<Mode> ModeKey = new("mode");
	private static readonly LobbyKey<int> LevelKey = new("level");
	private static readonly LobbyKey<bool> ReadyKey = new("ready");

	[Test]
	private static void CodesReadAsTheEngineWritesThem()
	{
		Check.True(new LobbyId(0x12_3456_789a).Code == "28T5CY4T", new LobbyId(0x12_3456_789a).Code);
		Check.True(new LobbyId(ulong.MaxValue).Code == "FZZZZZZZZZZZZ", "the largest");
		Check.True(LobbyId.TryParse("28t5-cy4t", out var typed) && typed.Value == 0x12_3456_789a, "typed loosely");
		Check.True(LobbyId.TryParse("OIL", out var lookalike) && lookalike.Code == "11", "letters read as numbers");
		Check.True(!LobbyId.TryParse("U", out _) && !LobbyId.TryParse("", out _), "no such code");
		Check.True(!LobbyId.TryParse("ZZZZZZZZZZZZZZ", out _), "too large");
	}

	[Test]
	private static void DataIsWrittenAndReadByItsKind()
	{
		Check.True(LobbyText.Write(Mode.Versus) == "Versus" && LobbyText.Write(true) == "1" && LobbyText.Write(1.5f) == "1.5", "written");
		Check.True(LobbyText.TryRead<Mode>("Versus", out var mode) && mode == Mode.Versus, "an enum");
		Check.True(LobbyText.TryRead<int>("42", out var level) && level == 42, "a whole number");
		Check.True(LobbyText.TryRead<bool>("1", out var ready) && ready, "true");
		Check.True(!LobbyText.TryRead<int>("many", out _) && !LobbyText.TryRead<Mode>("", out _), "nothing to read");
	}

	[Test]
	private static void KeysKeepToTheirRules()
	{
		Check.True(Throws(() => new LobbyKey<int>("")), "an empty name");
		Check.True(Throws(() => new LobbyKey<int>(new string('k', 33))), "too long");
		Check.True(Throws(() => new LobbyKey<int>("voxear.game")), "the engine's own");
	}

	[Test]
	private static void QueriesAndOptionsGoAsTheEngineReadsThem()
	{
		var query = new LobbyQuery().Where(ModeKey, Mode.Coop).Above(LevelKey, 3).WithFree(2).Within(LobbyDistance.Near).Take(5);
		var json = query.ToJson();
		var first = json["filters"]![0]!;
		Check.True((string?)first["key"] == "mode" && (string?)first["is"] == "equals" && (string?)first["value"] == "Coop", json.ToJsonString());
		Check.True((string?)json["filters"]![1]!["is"] == "above" && (int?)json["free"] == 2, json.ToJsonString());
		Check.True((string?)json["distance"] == "near" && (int?)json["most"] == 5, json.ToJsonString());
		var options = new LobbyOptions { Kind = LobbyKind.Private, MaxMembers = 999 }.With(ModeKey, Mode.Versus).ToJson();
		Check.True((string?)options["kind"] == "private" && (int?)options["max_members"] == 250, options.ToJsonString());
		Check.True((string?)options["data"]!["mode"] == "Versus", options.ToJsonString());
	}

	[Test]
	private static void TheEnginesAnswerReadsBack()
	{
		var state = JsonNode.Parse("""
			{
				"open": true, "provider": "local", "me": "18446744073709551615", "name": "Grace", "busy": false,
				"lobby": {
					"id": "78187493530", "code": "28T5CY4T", "kind": "public", "owner": "7", "max_members": 4,
					"joinable": true, "data": { "mode": "Versus", "level": "9", "voxear.game": "7777" }, "game_started": true,
					"members": [
						{ "id": "7", "name": "Ada", "data": {}, "owner": true, "me": false },
						{ "id": "18446744073709551615", "name": "Grace", "data": { "ready": "1" }, "owner": false, "me": true }
					]
				},
				"found": [{ "id": "5", "code": "5", "owner_name": "Alan", "members": 1, "max_members": 2, "data": { "mode": "Coop" } }]
			}
			""");
		var read = new LobbySnapshot(state);
		Check.True(read.Provider == LobbyProvider.Local && read.Name == "Grace", "who");
		Check.True(read.Id?.Code == "28T5CY4T" && read.Kind == LobbyKind.Public && read.GameStarted, "the lobby");
		Check.True(read.Members.Count == 2 && read.Members[0].IsOwner && read.Members[1].IsMe, "its members");
		Check.True(read.Members[1].Id == ulong.MaxValue && read.Members[1].Get(ReadyKey), "a member's data, and a 64-bit id");
		Check.True(read.Found.Single().OwnerName == "Alan" && read.Found[0].Get(ModeKey) == Mode.Coop && read.Found[0].Free == 1, "found");
		Check.True(LobbySnapshot.None.Id is null && LobbySnapshot.None.Members.Count == 0, "none");
	}

	[Test]
	private static void WithoutTheEngineNothingIsJoinedAndNothingThrows()
	{
		Check.True(!Lobby.Host().Result && !Lobby.JoinCode("28T5CY4T").Result && !Lobby.JoinCode("not a code").Result, "nothing");
		Check.True(Lobbies.Find(new LobbyQuery()).Result.Count == 0, "nothing found");
		Lobby.Say("hello");
		Lobby.Set(ModeKey, Mode.Coop);
		Lobby.StartGame();
		Check.True(!Lobby.Invite(), "no overlay");
		Lobby.Leave();
		Lobby.Joinable = false;
		Lobby.Dispatch();
		Check.True(!Lobby.IsIn && Lobby.Code == "" && Lobby.Members.Count == 0 && Lobby.Get(LevelKey) == 0, "no lobby");
	}

	private static bool Throws(System.Action action)
	{
		try
		{
			action();
			return false;
		}
		catch (System.ArgumentException)
		{
			return true;
		}
	}
}
