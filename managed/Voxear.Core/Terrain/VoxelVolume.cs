using System;
using System.Numerics;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Voxel Volume, a box of small voxels. Get it with Obj.VoxelVolume, null when the Obj has none, or take one
/// as a script's field, which the Inspector picks from the Objs that have one. Give it to the <see cref="Voxels"/>
/// calls that take one to change that volume alone, and to <see cref="Voxels.CaptureEdits(VoxelVolume)"/> to keep
/// what was built in it.
/// <code>
/// public VoxelVolume Course;
///
/// // A frame pinned in the air that holds up what is built on it, and a scaffold that gives way with it.
/// Voxels.Box(Course, frameFoot, new Vector3(6f, 0.5f, 2f), VoxelMaterial.Ashlar, anchored: true);
/// Voxels.Box(Course, frameFoot + new Vector3(0f, 0.5f, 0f), new Vector3(1f, 3f, 1f), VoxelMaterial.Planks);
/// </code>
/// </summary>
public sealed class VoxelVolume : IEquatable<VoxelVolume>, IObjComponent
{
	private const int SizeValue = 3;
	private const int EndlessValue = 4;
	private const int VoxelValue = 5;

	internal VoxelVolume(Obj obj)
	{
		Obj = obj;
	}

	/// <summary>The Obj whose Voxel Volume it is.</summary>
	public Obj Obj { get; }

	/// <summary>False once its Obj has no Voxel Volume, or is gone.</summary>
	public bool IsValid => Obj.IsValid && Number(NativeComponent.Has) != 0f;

	/// <summary>How large it is, in metres along X, Y and Z from its Obj's place; an endless one's X and Z go on.</summary>
	public Vector3 Size
	{
		get
		{
			NativeComponent.Get(NativeComponent.VoxelVolume, Obj, SizeValue, out var size);
			return new Vector3(size.X, size.Y, size.Z);
		}
	}

	/// <summary>Whether its ground goes on without end, made round the camera: an endless one, or one of a set size, can be changed.</summary>
	public bool IsEndless => Number(EndlessValue) != 0f;

	/// <summary>How large each of its voxels is a side, in metres.</summary>
	public float VoxelSize => Number(VoxelValue);

	public static bool operator ==(VoxelVolume? left, VoxelVolume? right)
	{
		return left is null ? right is null : left.Equals(right);
	}

	public static bool operator !=(VoxelVolume? left, VoxelVolume? right)
	{
		return !(left == right);
	}

	public bool Equals(VoxelVolume? other)
	{
		return other is not null && Obj == other.Obj;
	}

	public override bool Equals(object? other)
	{
		return other is VoxelVolume volume && Equals(volume);
	}

	public override int GetHashCode()
	{
		return Obj.GetHashCode();
	}

	internal static VoxelVolume? Of(Obj obj)
	{
		var volume = new VoxelVolume(obj);
		return volume.IsValid ? volume : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Voxel Volume";
	}

	private float Number(int what)
	{
		return NativeComponent.Number(NativeComponent.VoxelVolume, Obj, what, 0f);
	}
}
