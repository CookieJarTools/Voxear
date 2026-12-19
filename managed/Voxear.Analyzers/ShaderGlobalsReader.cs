using System;
using System.Collections.Generic;
using System.Text;

namespace Voxear.Analyzers;

/// <summary>
/// Reads the global values of a .shader file, as far as ShaderGlobals needs: each struct marked [Globals], and each of
/// its fields marked [Property], by name and type. The engine reads the file in full, and says what is wrong with it.
/// </summary>
internal static class ShaderGlobalsReader
{
	public static List<ShaderGlobalEntry> Read(string source)
	{
		var found = new List<ShaderGlobalEntry>();
		var code = WithoutComments(source);
		var at = 0;
		while ((at = code.IndexOf("struct", at, StringComparison.Ordinal)) >= 0)
		{
			var start = at;
			at += "struct".Length;
			if (start > 0 && IsWord(code[start - 1]) || at >= code.Length || IsWord(code[at]))
			{
				continue;
			}
			var open = code.IndexOf('{', at);
			var close = open < 0 ? -1 : code.IndexOf('}', open);
			if (close < 0)
			{
				break;
			}
			var name = code.Substring(at, open - at).Trim();
			if (IsGlobals(code.Substring(0, start)))
			{
				ReadFields(code.Substring(open + 1, close - open - 1), name, found);
			}
			at = close;
		}
		return found;
	}

	private static void ReadFields(string body, string owner, List<ShaderGlobalEntry> found)
	{
		foreach (var field in body.Split(';'))
		{
			var text = field.Trim();
			if (!text.StartsWith("[", StringComparison.Ordinal))
			{
				continue;
			}
			var end = text.LastIndexOf(']');
			if (end < 0 || !HasAttribute(text.Substring(1, end - 1), "Property"))
			{
				continue;
			}
			var declaration = text.Substring(end + 1).Split('=')[0];
			var words = declaration.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
			if (words.Length == 2)
			{
				found.Add(new ShaderGlobalEntry(owner, words[1], words[0]));
			}
		}
	}

	/// <summary>Whether the attributes right before a struct, as "[Globals]", say it holds global values.</summary>
	private static bool IsGlobals(string before)
	{
		var rest = before.TrimEnd();
		while (rest.EndsWith("]", StringComparison.Ordinal))
		{
			var open = rest.LastIndexOf('[');
			if (open < 0)
			{
				return false;
			}
			if (HasAttribute(rest.Substring(open + 1, rest.Length - open - 2), "Globals"))
			{
				return true;
			}
			rest = rest.Substring(0, open).TrimEnd();
		}
		return false;
	}

	/// <summary>Whether an attribute list, as "Property, Range(0, 1)", has the attribute named.</summary>
	private static bool HasAttribute(string list, string name)
	{
		foreach (var item in list.Split(','))
		{
			var word = item.Trim();
			var paren = word.IndexOf('(');
			if ((paren < 0 ? word : word.Substring(0, paren).Trim()) == name)
			{
				return true;
			}
		}
		return false;
	}

	private static bool IsWord(char c)
	{
		return char.IsLetterOrDigit(c) || c == '_';
	}

	private static string WithoutComments(string source)
	{
		var code = new StringBuilder(source.Length);
		for (var at = 0; at < source.Length; at++)
		{
			if (source[at] == '/' && at + 1 < source.Length && source[at + 1] == '/')
			{
				var end = source.IndexOf('\n', at);
				at = end < 0 ? source.Length : end - 1;
				continue;
			}
			if (source[at] == '/' && at + 1 < source.Length && source[at + 1] == '*')
			{
				var end = source.IndexOf("*/", at + 2, StringComparison.Ordinal);
				at = end < 0 ? source.Length : end + 1;
				code.Append(' ');
				continue;
			}
			code.Append(source[at]);
		}
		return code.ToString();
	}
}
