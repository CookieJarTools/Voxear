using System;
using System.Globalization;

namespace Voxear;

/// <summary>Values of a lobby's data as the text lobbies keep: numbers as written invariantly, enums by name, true as 1.</summary>
internal static class LobbyText
{
	public static string Write<T>(T value)
	{
		return value switch
		{
			null => "",
			string text => text,
			bool on => on ? "1" : "0",
			Enum named => named.ToString(),
			IFormattable number => number.ToString(null, CultureInfo.InvariantCulture),
			_ => value.ToString() ?? "",
		};
	}

	public static bool TryRead<T>(string? text, out T value)
	{
		value = default!;
		if (string.IsNullOrEmpty(text))
		{
			return false;
		}
		if (Read(typeof(T), text) is not T read)
		{
			return false;
		}
		value = read;
		return true;
	}

	private static object? Read(Type type, string text)
	{
		var invariant = CultureInfo.InvariantCulture;
		if (type.IsEnum)
		{
			return Enum.TryParse(type, text, false, out var named) ? named : null;
		}
		return type switch
		{
			_ when type == typeof(string) => text,
			_ when type == typeof(bool) => text is "1" or "true",
			_ when type == typeof(int) => int.TryParse(text, NumberStyles.Integer, invariant, out var n) ? n : null,
			_ when type == typeof(long) => long.TryParse(text, NumberStyles.Integer, invariant, out var n) ? n : null,
			_ when type == typeof(float) => float.TryParse(text, NumberStyles.Float, invariant, out var n) ? n : null,
			_ when type == typeof(double) => double.TryParse(text, NumberStyles.Float, invariant, out var n) ? n : null,
			_ => null,
		};
	}
}
