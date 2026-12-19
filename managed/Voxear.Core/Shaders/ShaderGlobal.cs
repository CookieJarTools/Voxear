using System;
using System.Numerics;

namespace Voxear;

/// <summary>
/// One of the project's global shader values, which every custom shader reads: a property of a struct marked
/// <c>[Globals]</c> in one of its .shader files. Named in code by the ShaderGlobals class made from them,
/// <c>ShaderGlobals.Madness.Sanity</c>, so a value renamed or taken away is an error where it is set.
/// <code>
/// ShaderGlobals.Madness.Sanity.Set(sanity);
/// Shader.SetGlobal(ShaderGlobals.Madness.Tint, Color.Hex("#c0a0ff"));
/// </code>
/// </summary>
public readonly struct ShaderGlobal : IEquatable<ShaderGlobal>
{
	public static readonly ShaderGlobal None = default;

	private readonly string? name;

	/// <summary>The value its struct and property name, as "Madness.sanity".</summary>
	public ShaderGlobal(string name)
	{
		this.name = name;
	}

	/// <summary>Its struct's name and its own, as "Madness.sanity".</summary>
	public string Name => name ?? string.Empty;

	/// <summary>Whether the project's shaders declare it now.</summary>
	public bool Exists => Shader.Find(this) >= 0;

	/// <summary>What it is set to: a number in X, a colour as it looks, in sRGB.</summary>
	public Vector4 Value => Shader.GetGlobal(this);

	/// <summary>Sets a number.</summary>
	public void Set(float value)
	{
		Shader.SetGlobal(this, value);
	}

	/// <summary>Sets a float2, float3 or float4, as many of the numbers as it holds.</summary>
	public void Set(Vector4 value)
	{
		Shader.SetGlobal(this, value);
	}

	/// <summary>Sets a colour, as it looks.</summary>
	public void Set(Color value)
	{
		Shader.SetGlobal(this, value);
	}

	public static bool operator ==(ShaderGlobal left, ShaderGlobal right)
	{
		return left.Equals(right);
	}

	public static bool operator !=(ShaderGlobal left, ShaderGlobal right)
	{
		return !left.Equals(right);
	}

	public bool Equals(ShaderGlobal other)
	{
		return Name == other.Name;
	}

	public override bool Equals(object? other)
	{
		return other is ShaderGlobal global && Equals(global);
	}

	public override int GetHashCode()
	{
		return Name.GetHashCode();
	}

	public override string ToString()
	{
		return Name;
	}
}
