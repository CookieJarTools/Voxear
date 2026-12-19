using System.Globalization;
using System.Numerics;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// The project's global shader values: numbers, vectors and colours a script sets once for every custom shader to
/// read this frame, as a sanity that warps and tints the whole world. A .shader file declares them as a struct marked
/// <c>[Globals]</c>; shaders read them as <c>Madness.now().sanity</c>, and scripts name them by the ShaderGlobals
/// class made from them.
/// <code>
/// // Shaders/Madness.shader
/// [Globals]
/// struct Madness
/// {
///     [Property, Range(0, 1)] float sanity = 1.0;
///     [Property, Color] float3 tint = float3(1.0, 1.0, 1.0);
/// }
///
/// // A script
/// Shader.SetGlobal(ShaderGlobals.Madness.Sanity, player.Sanity);
/// </code>
/// Values are held within their Range, and colours within 0 and 1. They go back to their defaults when play stops.
/// </summary>
public static class Shader
{
	private const int FindText = 0;

	/// <summary>Sets a number.</summary>
	public static void SetGlobal(ShaderGlobal global, float value)
	{
		SetGlobal(global, new Vector4(value, 0f, 0f, 0f));
	}

	/// <summary>Sets a colour, as it looks.</summary>
	public static void SetGlobal(ShaderGlobal global, Color value)
	{
		SetGlobal(global, new Vector4(value.R, value.G, value.B, value.A));
	}

	/// <summary>Sets a float2, float3 or float4, as many of the numbers as it holds. One not declared is passed over.</summary>
	public static void SetGlobal(ShaderGlobal global, Vector4 value)
	{
		var at = Find(global);
		if (at >= 0)
		{
			NativeComponent.Set(NativeComponent.ShaderGlobals, Obj.None, at, value);
		}
	}

	/// <summary>What a global is set to: a number in X, a colour as it looks; zero for one not declared.</summary>
	public static Vector4 GetGlobal(ShaderGlobal global)
	{
		var at = Find(global);
		return at >= 0 && NativeComponent.Get(NativeComponent.ShaderGlobals, Obj.None, at, out var value) ? value : Vector4.Zero;
	}

	/// <summary>Where the value is among the frame's global values; -1 for one the shaders do not declare.</summary>
	internal static int Find(ShaderGlobal global)
	{
		var at = NativeComponent.Ask(NativeComponent.ShaderGlobals, Obj.None, FindText, global.Name);
		return int.TryParse(at, NumberStyles.Integer, CultureInfo.InvariantCulture, out var place) ? place : -1;
	}
}
