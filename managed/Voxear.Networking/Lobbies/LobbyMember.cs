using System.Collections.Generic;

namespace Voxear;

/// <summary>Someone in the lobby, as everyone in it sees them.</summary>
public sealed class LobbyMember
{
	private readonly IReadOnlyDictionary<string, string> data;

	internal LobbyMember(ulong id, string name, bool isOwner, bool isMe, IReadOnlyDictionary<string, string> data)
	{
		Id = id;
		Name = name;
		IsOwner = isOwner;
		IsMe = isMe;
		this.data = data;
	}

	/// <summary>Their store account's number, or on the local network the number their game picked.</summary>
	public ulong Id { get; }

	public string Name { get; }

	public bool IsOwner { get; }

	/// <summary>Whether this is this game's player.</summary>
	public bool IsMe { get; }

	/// <summary>What they said of themselves under a key, or the type's default where they said nothing.</summary>
	public T? Get<T>(LobbyKey<T> key)
	{
		return TryGet(key, out var value) ? value : default;
	}

	public bool TryGet<T>(LobbyKey<T> key, out T value)
	{
		return LobbyText.TryRead(data.GetValueOrDefault(key.Name), out value);
	}

	/// <summary>Puts them out of the lobby: the owner's alone.</summary>
	public void Kick()
	{
		Lobby.Kick(this);
	}

	public override string ToString()
	{
		return Name;
	}
}
