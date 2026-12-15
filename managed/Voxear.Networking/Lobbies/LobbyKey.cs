using System;

namespace Voxear;

/// <summary>
/// A piece of a lobby's data, or a member's, by its name and the kind of value it holds: text, a whole number, a
/// number, true or false, or an enum. Declare each once and use it everywhere, so no name is typed twice:
/// <code>
/// public static class Keys
/// {
///     public static readonly LobbyKey&lt;GameMode&gt; Mode = new("mode");
///     public static readonly LobbyKey&lt;bool&gt; Ready = new("ready");
/// }
///
/// Lobby.Set(Keys.Mode, GameMode.Coop);
/// Lobby.SetMine(Keys.Ready, true);
/// </code>
/// </summary>
public sealed class LobbyKey<T>
{
	/// <summary>The longest name, in bytes of UTF-8.</summary>
	public const int MaxName = 32;

	public LobbyKey(string name)
	{
		if (string.IsNullOrEmpty(name) || System.Text.Encoding.UTF8.GetByteCount(name) > MaxName)
		{
			throw new ArgumentException($"A lobby key's name is 1 to {MaxName} bytes long: {name}", nameof(name));
		}
		if (name.StartsWith("voxear.", StringComparison.Ordinal))
		{
			throw new ArgumentException($"Names starting voxear. are the engine's own: {name}", nameof(name));
		}
		Name = name;
	}

	public string Name { get; }

	public override string ToString()
	{
		return Name;
	}
}
