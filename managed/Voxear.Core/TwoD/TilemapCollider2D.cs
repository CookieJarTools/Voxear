using Voxear.Interop;

namespace Voxear;

/// <summary>How a Tilemap Collider 2D makes its tilemap's cells solid.</summary>
public enum TileMerge
{
	/// <summary>Boxes, each as many cells as can be merged into one.</summary>
	Boxes,

	/// <summary>The outlines round the solid cells: smooth to slide along.</summary>
	Outline,
}

/// <summary>
/// An Obj's Tilemap Collider 2D: makes the cells of the Obj's Tilemap solid for 2D physics, those whose tiles are
/// solid, merged into as few shapes as it can. Get it with Obj.TilemapCollider2D, or give an Obj one with
/// Obj.AddTilemapCollider2D.
/// <code>
/// var solid = ground.Obj.AddTilemapCollider2D();
/// solid.Merge = TileMerge.Outline;
/// solid.Friction = 0.2f;
/// </code>
/// </summary>
public sealed class TilemapCollider2D : WholeComponent
{
	internal TilemapCollider2D(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.TilemapCollider2D)
	{
	}

	/// <summary>Whether the cells are merged into boxes or outlines.</summary>
	public TileMerge Merge
	{
		get => Choice("merge", TileMerge.Boxes);
		set => Change("merge", PostJson.Of(value));
	}

	/// <summary>How much what touches it grips, 0 for ice.</summary>
	public float Friction
	{
		get => Number("friction", 0.6f);
		set => Change("friction", System.Math.Max(value, 0f));
	}

	/// <summary>How much what hits it bounces back, 0 to 1.</summary>
	public float Bounciness
	{
		get => Number("bounciness", 0f);
		set => Change("bounciness", System.Math.Clamp(value, 0f, 1f));
	}

	/// <summary>Whether it only tells what enters its cells, stopping nothing.</summary>
	public bool IsTrigger
	{
		get => Switch("trigger", false);
		set => Change("trigger", value);
	}

	internal static TilemapCollider2D? Of(Obj obj)
	{
		var collider = new TilemapCollider2D(obj);
		return collider.IsValid ? collider : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Tilemap Collider 2D";
	}
}
