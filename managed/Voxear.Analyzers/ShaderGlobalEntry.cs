namespace Voxear.Analyzers;

/// <summary>One global value a .shader file declares: its struct's name, its own, and its type, as "float3".</summary>
internal readonly struct ShaderGlobalEntry
{
	public ShaderGlobalEntry(string owner, string name, string type)
	{
		Owner = owner;
		Name = name;
		Type = type;
	}

	public string Owner { get; }

	public string Name { get; }

	public string Type { get; }
}
