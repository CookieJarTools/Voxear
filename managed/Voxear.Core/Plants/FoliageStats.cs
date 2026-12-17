using System.Collections.Generic;

namespace Voxear;

/// <summary>
/// What the renderer drew of every Foliage's plants in the last frame, for Foliage.Stats: the plants kept, those sent
/// to be culled, and what the GPU drew of them. All zero without the engine or before the first frame.
/// <code>
/// var plants = Foliage.Stats;
/// Log.Info($"{plants.Drawn} of {plants.Sent} plants drawn, {plants.Impostors} as impostors, in {plants.GatherMs:F2} ms");
/// </code>
/// </summary>
public readonly record struct FoliageStats
{
	/// <summary>The Foliages drawing plants.</summary>
	public int Foliages { get; init; }

	/// <summary>The plants in their lists, those cut down left out.</summary>
	public int Plants { get; init; }

	/// <summary>The plants within reach this frame, sent for the GPU to cull.</summary>
	public int Sent { get; init; }

	/// <summary>The plants the GPU drew.</summary>
	public int Drawn { get; init; }

	/// <summary>Of those drawn, how many at each LOD, the full one first.</summary>
	public IReadOnlyList<int> ByLod { get; init; }

	/// <summary>Of those drawn, how many as impostors, pictures of the plant far off.</summary>
	public int Impostors { get; init; }

	/// <summary>The plants drawn into shadows, once for each shadow they fall in.</summary>
	public int ShadowDraws { get; init; }

	/// <summary>The most plants a frame draws.</summary>
	public int Capacity { get; init; }

	/// <summary>The renderer's time on the CPU gathering them, in milliseconds.</summary>
	public float GatherMs { get; init; }
}
