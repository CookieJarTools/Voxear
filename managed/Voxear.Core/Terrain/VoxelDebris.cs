namespace Voxear;

/// <summary>
/// The debris that flies where what was built in an endless Voxel Volume breaks, crumbles or is crushed: small chunks
/// in its colours, each a body that bounces, settles and shrinks away (<see cref="Voxels.Debris"/>). They are kept in
/// a pool as large as <see cref="Most"/>: once it is full the oldest is thrown again, so a large collapse never makes
/// more bodies than that. Saved with the scene.
/// <code>
/// // A storm of grit that lingers.
/// Voxels.Debris = Voxels.Debris with { Amount = 2f, Most = 256, Lasts = 15f };
/// </code>
/// </summary>
/// <param name="On">Whether any flies.</param>
/// <param name="Amount">How much flies, against as it comes: 2 throws twice as many.</param>
/// <param name="Most">The most chunks there are at once, up to 1024.</param>
/// <param name="Lasts">How long each lasts, in seconds, the last of it shrinking away.</param>
public readonly record struct VoxelDebris(bool On = true, float Amount = 1f, int Most = 96, float Lasts = 6f)
{
	/// <summary>As a volume comes.</summary>
	public VoxelDebris() : this(true)
	{
	}
}
