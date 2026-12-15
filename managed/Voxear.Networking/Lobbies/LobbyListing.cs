using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Voxear;

/// <summary>A lobby as a search finds it, before joining.</summary>
public sealed class LobbyListing
{
	private readonly IReadOnlyDictionary<string, string> data;

	internal LobbyListing(LobbyId id, string ownerName, int members, int maxMembers, IReadOnlyDictionary<string, string> data)
	{
		Id = id;
		OwnerName = ownerName;
		Members = members;
		MaxMembers = maxMembers;
		this.data = data;
	}

	public LobbyId Id { get; }

	public string OwnerName { get; }

	public int Members { get; }

	public int MaxMembers { get; }

	public int Free => Math.Max(0, MaxMembers - Members);

	public T? Get<T>(LobbyKey<T> key)
	{
		return LobbyText.TryRead<T>(data.GetValueOrDefault(key.Name), out var value) ? value : default;
	}

	/// <summary>Joins it; true once in it.</summary>
	public Task<bool> Join()
	{
		return Lobbies.Join(Id);
	}

	public override string ToString()
	{
		return $"{OwnerName}'s lobby ({Members}/{MaxMembers})";
	}
}
