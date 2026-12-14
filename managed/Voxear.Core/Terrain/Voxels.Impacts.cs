using System;
using Voxear.Interop;

namespace Voxear;

public static unsafe partial class Voxels
{
	/// <summary>
	/// Raised for each body that hit what was built in an endless Voxel Volume hard enough to raise dust, after the
	/// engine crushed and broke what it hit: a soft hit leaves dust, a harder one a dent shaped like what hit, and one
	/// with energy left once only a thin skin is left breaks through, pieces flying on the way it was going. How hard a
	/// volume is to crush and break is on its Inspector (Impacts, Crush From, Impact Strength), and how hard a body
	/// breaks things on its Rigidbody (<see cref="Rigidbody.Breaks"/>). On a networked game it is raised on the server.
	/// <code>
	/// Voxels.Impacted += hit =>
	/// {
	///     Audio.Play(hit.BrokeThrough ? wallFalls : thud, hit.Point);
	///     if (hit.Body == Obj) damage += hit.Energy / 10_000f;
	/// };
	/// </code>
	/// </summary>
	public static event Action<VoxelImpact>? Impacted;

	/// <summary>Raises Impacted for each hit since last frame.</summary>
	internal static void Dispatch()
	{
		if (!Native.IsConnected || Impacted == null)
		{
			return;
		}
		const int Room = 32;
		var hits = stackalloc VoxelImpactData[Room];
		var count = Native.Api->VoxelImpacts(hits, Room);
		for (var at = 0; at < Math.Min(count, Room); at++)
		{
			var hit = hits[at];
			Impacted?.Invoke(new VoxelImpact(
				new Obj(hit.Volume),
				new Obj(hit.Body),
				hit.Point,
				hit.Way,
				hit.Speed,
				hit.SpeedAfter,
				hit.Energy,
				hit.Crushed,
				hit.Loosened,
				hit.Pieces,
				hit.Through != 0));
		}
	}
}
