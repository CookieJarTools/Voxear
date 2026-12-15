using System;
using System.Text.Json.Nodes;

namespace Voxear;

/// <summary>What a lobby is made with.</summary>
public sealed class LobbyOptions
{
	private readonly JsonObject data = [];

	public LobbyKind Kind { get; set; } = LobbyKind.FriendsOnly;

	/// <summary>The most people in it, the owner among them.</summary>
	public int MaxMembers { get; set; } = 4;

	/// <summary>Its data from the start, as <see cref="Lobby.Set{T}"/> sets it.</summary>
	public LobbyOptions With<T>(LobbyKey<T> key, T value)
	{
		data[key.Name] = LobbyText.Write(value);
		return this;
	}

	internal JsonObject ToJson()
	{
		var kind = Kind switch
		{
			LobbyKind.Public => "public",
			LobbyKind.Private => "private",
			_ => "friends_only",
		};
		return new JsonObject { ["kind"] = kind, ["max_members"] = Math.Clamp(MaxMembers, 1, 250), ["data"] = data.DeepClone() };
	}
}
