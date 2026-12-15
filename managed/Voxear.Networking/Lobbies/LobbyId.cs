using System.Collections.Generic;

namespace Voxear;

/// <summary>
/// A lobby, by the number its provider gave it. Its <see cref="Code"/> is the short form to read out or type, such as
/// K7P2QX9M.
/// </summary>
public readonly record struct LobbyId(ulong Value)
{
	// No I, L, O or U, which read as other letters and numbers.
	private const string Letters = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

	/// <summary>The lobby as a short code to read out or type.</summary>
	public string Code
	{
		get
		{
			var letters = new List<char>();
			var rest = Value;
			do
			{
				letters.Add(Letters[(int)(rest % 32)]);
				rest /= 32;
			}
			while (rest != 0);
			letters.Reverse();
			return new string([.. letters]);
		}
	}

	/// <summary>
	/// The lobby a code names, as <see cref="Code"/> writes it, with small letters, spaces and dashes allowed, and I, L
	/// and O read as 1, 1 and 0.
	/// </summary>
	public static bool TryParse(string? code, out LobbyId id)
	{
		id = default;
		ulong number = 0;
		var any = false;
		foreach (var typed in code ?? "")
		{
			if (typed is ' ' or '-')
			{
				continue;
			}
			var value = Letters.IndexOf(Read(typed));
			if (value < 0 || number > (ulong.MaxValue - (ulong)value) / 32)
			{
				return false;
			}
			number = number * 32 + (ulong)value;
			any = true;
		}
		id = new LobbyId(number);
		return any;
	}

	public override string ToString()
	{
		return Code;
	}

	private static char Read(char typed)
	{
		return char.ToUpperInvariant(typed) switch
		{
			'I' or 'L' => '1',
			'O' => '0',
			var other => other,
		};
	}
}
