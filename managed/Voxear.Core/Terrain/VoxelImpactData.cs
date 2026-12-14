using System.Numerics;
using System.Runtime.InteropServices;

namespace Voxear.Interop;

/// <summary>A body's hit on what was built, as the engine writes it: VoxelImpactData in crates/voxear_scripting/src/voxels.rs.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct VoxelImpactData
{
	public ulong Volume;
	public ulong Body;
	public Vector3 Point;
	public Vector3 Way;
	public float Speed;
	public float SpeedAfter;
	public float Energy;
	public int Crushed;
	public int Loosened;
	public int Pieces;
	public int Through;
	private int pad;
}
