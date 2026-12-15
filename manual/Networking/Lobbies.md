---
order: 7
---

A lobby is where players gather before they play: one player makes it, others find it or are given its code, and when the owner starts the game everyone in the lobby joins it. Players who join the lobby later drop straight into the game.

Lobbies are Steam's where the game has Steam, and else found on the local network, with nothing to install. Both answer the same calls.

## The easy way

```csharp
// The host: a lobby, and its game started at once.
await Lobby.Host(maxPlayers: 4);
codeLabel.Text = Lobby.Code;            // such as 28T5CY4T, for friends to type

// A friend: the lobby a code names, and its game.
await Lobby.JoinCode("28T5CY4T");

// Or any open lobby, and a new one where there is none.
await Lobby.QuickJoin();
```

From there it is networked play as ever (see [[Playing over the Network]]): `Net.PlayerJoined` hears of each player, and the level and everything changed in it reach each one as they join.

`Lobby` is the lobby this game is in:

| | |
|---|---|
| `IsIn`, `Code`, `Kind`, `MaxMembers` | the lobby |
| `Members`, `Owner`, `Me`, `IsOwner` | who is in it, the owner first |
| `StartGame()` | the owner hosts the game, and everyone in the lobby joins it |
| `IsGameStarted` | whether the owner started it |
| `Joinable` | whether more may join; the owner can close it |
| `Say(text)`, `MessageReceived` | chat |
| `Kick(member)` | the owner puts someone out |
| `Invite()` | Steam's overlay, to invite friends; false on the local network, where friends join by `Code` |
| `Leave()` | leaving; a game this player is in goes on |
| `PlayerName` | the name others see: on Steam, the player's Steam name; on the local network, the system's user name until set |
| `Provider` | `Steam` or `Local` |

Events: `Entered`, `JoinFailed`, `Changed`, `MemberJoined`, `MemberLeft`, `MessageReceived`, `GameStarting` and `Left`.

## Lobby data

A lobby keeps data the owner sets, which searches test and everyone sees, and each member keeps their own, such as being ready. Each piece has a key, declared once with the kind of value it holds:

```csharp
public enum GameMode { Coop, Versus }

public static class Keys
{
	public static readonly LobbyKey<GameMode> Mode = new("mode");
	public static readonly LobbyKey<int> Level = new("level");
	public static readonly LobbyKey<bool> Ready = new("ready");
}

Lobby.Set(Keys.Mode, GameMode.Coop);    // the owner's
Lobby.SetMine(Keys.Ready, true);        // each player's own

var everyoneReady = Lobby.Members.All(member => member.Get(Keys.Ready));
```

A key holds text, a whole number, a number, true or false, or an enum. Keys are up to 32 bytes and values up to 128; a lobby's data comes to 640 bytes at most and each member's to 256, so a search's answer fits one packet. Keys starting `voxear.` are the engine's.

## The full way

`Lobbies` makes, finds and joins lobbies with every choice open:

```csharp
var made = await Lobbies.Create(new LobbyOptions { Kind = LobbyKind.Public, MaxMembers = 8 }
	.With(Keys.Mode, GameMode.Versus));

// Elsewhere:
var found = await Lobbies.Find(new LobbyQuery()
	.Where(Keys.Mode, GameMode.Versus)
	.Above(Keys.Level, 3)
	.WithFree(2)
	.Take(10));
foreach (var lobby in found)
{
	Log.Info($"{lobby.OwnerName}: {lobby.Members}/{lobby.MaxMembers}");
}
await found[0].Join();
```

The game does not start until the owner calls `Lobby.StartGame()`, so a lobby screen can show who is there, let them choose, and wait until everyone is ready.

| Kind | Found by |
|---|---|
| `Public` | anyone looking |
| `FriendsOnly` | the owner's friends on Steam; on the local network, anyone |
| `Private` | no one: joined by its code alone |

## On the local network

A game looking for lobbies asks on the local network, and every lobby's owner answers. Games on one machine always find each other. To be found from other machines, a firewall must let in UDP on the lobby port, 47777 unless **Project Settings** ▸ Network ▸ **Lobby port** says another, and the game's own port.

On the local network the owner's game holds the lobby: when the owner leaves, the lobby ends.

## On Steam

Voxear ships no Steamworks: each developer has it from Valve under their own agreement. Put the SDK's library beside the game (`libsteam_api.so` on Linux, `steam_api64.dll` on Windows, `libsteam_api.dylib` on macOS, from its `redistributable_bin` folder), or name it with the `VOXEAR_STEAMWORKS` environment variable while developing. With Steam running, the game's lobbies are Steam's:

- **Finding** asks Steam's matchmaking, which finds lobbies of this game and version only. `LobbyQuery.Within(LobbyDistance.Near)`, `Far` or `Worldwide` says how far away they may be.
- **Inviting**: `Lobby.Invite()` opens Steam's overlay. A friend who accepts joins the lobby, and its game once started, with no code of the game's own, whether their game is running or Steam starts it for them (`+connect_lobby`). Joining a friend's lobby from their name in Steam does the same.
- **The game is played over Steam's relay**: players reach the host by Steam ID, through Steam's servers, with no port to open and no address shown. Voxear's own encrypted connections go over it as over UDP.
- **The owner leaving** passes the lobby to another member, rather than ending it.

Steam needs to know the game: **Project Settings** ▸ Network ▸ **Steam App ID**, 480 (Steam's shared test game) until the game has its own. Runs from the editor, `vox run` and development builds write it to `steam_appid.txt` in the working folder, where Steam reads it for a game it did not start; a released game is started by Steam and writes none. `vox new --steam-app-id` sets it for a new project.

**Project Settings** ▸ Network ▸ **Provider** chooses: Auto (Steam's where the library is there and Steam runs, else the local network's), Steam (Steam's alone), or Local Network.

```toml
[platform]
provider = "auto"
steam_app_id = 480
```

To try it on one machine, run two copies of the game under two Steam accounts, such as this machine and a Steam Deck.

## From the command line and tools

`vox run --lobby create` makes a lobby and hosts its game, and says its code; `vox run --lobby 28T5CY4T` joins it and its game. A built game takes the same `--lobby`, and Steam's `+connect_lobby`.

While the game plays in the editor, `vox editor call` and `vox mcp` reach its lobbies: `lobby.state`, `lobby.create`, `lobby.find`, `lobby.join`, `lobby.leave`, `lobby.set_data`, `lobby.set_member_data`, `lobby.set_joinable`, `lobby.say`, `lobby.kick`, `lobby.invite`, `lobby.start_game`, `lobby.set_name` and `lobby.events`.
