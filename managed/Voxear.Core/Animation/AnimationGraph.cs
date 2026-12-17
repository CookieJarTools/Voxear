using System;
using System.Collections.Generic;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Animation Graph: a .animgraph file of state machines an Animator plays in place of one clip, shared by every
/// character that plays it. Its parameters are numbers, switches and triggers scripts set; its layers each play one
/// state at a time, a clip or a blend tree of clips, over the whole body or a part of it, moving from state to state
/// as their transitions' conditions hold. Give one to an Animator with its Graph, or in the Inspector.
/// </summary>
public readonly struct AnimationGraph : IEquatable<AnimationGraph>, IAsset<AnimationGraph>
{
	public static readonly AnimationGraph None = default;

	private static readonly Dictionary<string, string> guids = new();

	/// <summary>The graph's GUID, or away from the engine its path.</summary>
	private readonly string? key;

	private AnimationGraph(string key)
	{
		this.key = key;
	}

	public bool IsValid => !string.IsNullOrEmpty(key);

	internal string Key => key ?? string.Empty;

	string? IAsset<AnimationGraph>.AssetGuid => IsValid ? key : null;

	/// <summary>
	/// An Animation Graph by project path or GUID, for example "Graphs/Guard.animgraph". Logs an error and returns
	/// None when the project has no such graph.
	/// </summary>
	public static AnimationGraph Load(string path)
	{
		if (string.IsNullOrEmpty(path))
		{
			return None;
		}

		var found = KeyOf(path);
		if (found == null)
		{
			Log.Error($"The project has no Animation Graph \"{path}\".");
			return None;
		}
		return new AnimationGraph(found);
	}

	internal static AnimationGraph FromKey(string key)
	{
		return string.IsNullOrEmpty(key) ? None : new AnimationGraph(key);
	}

	/// <summary>The graph's GUID: null when the project has none by that path. Away from the engine, the path.</summary>
	private static string? KeyOf(string path)
	{
		if (!Native.IsConnected)
		{
			return path;
		}

		if (guids.TryGetValue(path, out var known))
		{
			return known;
		}

		var guid = NativeSaves.Key(NativeSaves.KeyReference, 0, path);
		if (guid != null)
		{
			guids[path] = guid;
		}
		return guid;
	}

	public static bool operator ==(AnimationGraph left, AnimationGraph right)
	{
		return left.Equals(right);
	}

	public static bool operator !=(AnimationGraph left, AnimationGraph right)
	{
		return !left.Equals(right);
	}

	public bool Equals(AnimationGraph other)
	{
		return Key == other.Key;
	}

	public override bool Equals(object? other)
	{
		return other is AnimationGraph graph && Equals(graph);
	}

	public override int GetHashCode()
	{
		return Key.GetHashCode();
	}

	public override string ToString()
	{
		return IsValid ? $"AnimationGraph({Key})" : "AnimationGraph(none)";
	}
}
