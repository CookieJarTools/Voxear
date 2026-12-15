using System;
using System.Text.Json.Nodes;

namespace Voxear;

/// <summary>
/// What a search for lobbies looks for: tests of their data, the room they must have, how far away and how many.
/// <code>
/// var found = await Lobbies.Find(new LobbyQuery().Where(Keys.Mode, GameMode.Coop).WithFree(2));
/// </code>
/// </summary>
public sealed class LobbyQuery
{
	private readonly JsonArray filters = [];

	/// <summary>The fewest free places a lobby must have.</summary>
	public int Free { get; set; } = 1;

	/// <summary>The most lobbies found.</summary>
	public int Most { get; set; } = 50;

	public LobbyDistance Distance { get; set; } = LobbyDistance.Default;

	/// <summary>Lobbies whose data under the key is this value.</summary>
	public LobbyQuery Where<T>(LobbyKey<T> key, T value)
	{
		return Add(key.Name, "equals", LobbyText.Write(value));
	}

	public LobbyQuery WhereNot<T>(LobbyKey<T> key, T value)
	{
		return Add(key.Name, "not_equals", LobbyText.Write(value));
	}

	public LobbyQuery Below(LobbyKey<int> key, int value)
	{
		return Add(key.Name, "below", LobbyText.Write(value));
	}

	public LobbyQuery Above(LobbyKey<int> key, int value)
	{
		return Add(key.Name, "above", LobbyText.Write(value));
	}

	public LobbyQuery WithFree(int free)
	{
		Free = free;
		return this;
	}

	public LobbyQuery Within(LobbyDistance distance)
	{
		Distance = distance;
		return this;
	}

	public LobbyQuery Take(int most)
	{
		Most = most;
		return this;
	}

	internal JsonObject ToJson()
	{
		var distance = Distance switch
		{
			LobbyDistance.Near => "near",
			LobbyDistance.Far => "far",
			LobbyDistance.Worldwide => "worldwide",
			_ => "default",
		};
		return new JsonObject
		{
			["filters"] = filters.DeepClone(),
			["free"] = Math.Max(0, Free),
			["most"] = Math.Max(1, Most),
			["distance"] = distance,
		};
	}

	private LobbyQuery Add(string key, string test, string value)
	{
		filters.Add(new JsonObject { ["key"] = key, ["is"] = test, ["value"] = value });
		return this;
	}
}
