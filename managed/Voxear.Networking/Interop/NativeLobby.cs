using System.Text;
using System.Text.Json.Nodes;

namespace Voxear.Interop;

/// <summary>
/// The engine's lobbies, for Lobby and Lobbies: what each call's number is, as the engine's lobby.rs has them, given
/// and answered in JSON. Without the engine, as in tests, every call answers null.
/// </summary>
internal static unsafe class NativeLobby
{
	public const int State = 0;
	public const int Create = 1;
	public const int Find = 2;
	public const int Join = 3;
	public const int Leave = 4;
	public const int SetData = 5;
	public const int SetMemberData = 6;
	public const int SetJoinable = 7;
	public const int Say = 8;
	public const int Kick = 9;
	public const int StartGame = 10;
	public const int TakeEvents = 11;
	public const int SetName = 12;
	public const int Events = 13;
	public const int Invite = 14;

	/// <summary>What the engine answers; null away from it, or where it refused, as the Console then says.</summary>
	public static JsonNode? Call(int what, JsonObject? args = null)
	{
		if (!Native.IsConnected)
		{
			return null;
		}
		var given = Encoding.UTF8.GetBytes(args?.ToJsonString() ?? "{}");
		var buffer = new byte[8192];
		var length = Ask(what, given, buffer);
		if (length > buffer.Length)
		{
			buffer = new byte[length];
			length = Ask(what, given, buffer);
		}
		return length < 0 ? null : JsonNode.Parse(Encoding.UTF8.GetString(buffer, 0, length));
	}

	private static int Ask(int what, byte[] given, byte[] buffer)
	{
		fixed (byte* text = given)
		fixed (byte* answer = buffer)
		{
			return Native.Api->LobbyCall(what, text, given.Length, answer, buffer.Length);
		}
	}
}
