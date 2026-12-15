using System;
using System.Numerics;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Camera Rig: it keeps a group of Objs in view, as a co-op game's players, moving its Obj's camera so every
/// target is framed, pulling back as they spread apart and coming in as they gather, and it shakes. Zoom is measured
/// as a Camera's orthographic Size is, half the height kept in view in metres: a perspective camera gets it by its
/// distance, an orthographic one by its Size. The rig moves its Obj only while playing. Get it with Obj.CameraRig, or
/// give an Obj one with Obj.AddCameraRig.
/// <code>
/// // A side-on camera for two players, that shakes when either lands hard.
/// var rig = Camera.Obj.AddCameraRig();
/// rig.AddTarget(playerOne);
/// rig.AddTarget(playerTwo);
/// rig.SideView = true;
/// rig.ShakeOnImpacts = true;
///
/// // An explosion: every player's camera shakes half a metre, fading out over a second.
/// CameraRig.ShakeAll(0.5f, 1f);
/// </code>
/// </summary>
public readonly struct CameraRig : IEquatable<CameraRig>, IObjComponent
{
	private const int SideViewValue = 3;
	private const int MarginValue = 4;
	private const int SizesValue = 5;
	private const int DeadZoneValue = 6;
	private const int DampingValue = 7;
	private const int ShakeFrequencyValue = 8;
	private const int ShakeTurnValue = 9;
	private const int ShakeOnImpactsValue = 10;
	private const int ImpactSpeedValue = 11;
	private const int TargetCountValue = 12;
	private const int AddTargetValue = 13;
	private const int RemoveTargetValue = 14;
	private const int ClearTargetsValue = 15;
	private const int ShakeValue = 16;
	private const int ShakeAllValue = 17;
	private const int SnapValue = 18;
	private const int SizeValue = 19;
	private const int ShakingValue = 20;
	private const int FirstTargetValue = 100;
	private const int MostTargets = 64;

	public static readonly CameraRig None = default;

	internal CameraRig(Obj obj)
	{
		Obj = obj;
	}

	/// <summary>The Obj it moves, with the camera on it.</summary>
	public Obj Obj { get; }

	/// <summary>False when its Obj has no Camera Rig, or is gone.</summary>
	public bool IsValid => Obj.IsValid && Number(NativeComponent.Has) != 0f;

	/// <summary>The Objs it keeps in view, at most 64.</summary>
	public Obj[] Targets
	{
		get
		{
			var count = Math.Min((int)Number(TargetCountValue), MostTargets);
			var targets = new Obj[count];
			for (var at = 0; at < count; at++)
			{
				var found = NativeComponent.Get(NativeComponent.CameraRig, Obj, FirstTargetValue + at, out var value);
				targets[at] = found ? NativeComponent.ObjOf(value) : Obj.None;
			}
			return targets;
		}
		set
		{
			ClearTargets();
			foreach (var target in value)
			{
				AddTarget(target);
			}
		}
	}

	/// <summary>Keeps another Obj in view, unless it is one already.</summary>
	public void AddTarget(Obj target)
	{
		Write(AddTargetValue, NativeComponent.ValueOf(target));
	}

	/// <summary>Stops keeping an Obj in view.</summary>
	public void RemoveTarget(Obj target)
	{
		Write(RemoveTargetValue, NativeComponent.ValueOf(target));
	}

	/// <summary>Stops keeping any Obj in view: the camera stays where it is, still shaking.</summary>
	public void ClearTargets()
	{
		Write(ClearTargetsValue, Vector4.Zero);
	}

	/// <summary>Looks along +Z, square to the world's X–Y plane, for a game played side on; off, it keeps the turn its Obj has.</summary>
	public bool SideView
	{
		get { return Number(SideViewValue) != 0f; }
		set { Write(SideViewValue, new Vector4(value ? 1f : 0f, 0f, 0f, 0f)); }
	}

	/// <summary>Room kept round the targets, sideways and up and down, in metres.</summary>
	public Vector2 Margin
	{
		get { return Pair(MarginValue); }
		set { Write(MarginValue, new Vector4(value, 0f, 0f)); }
	}

	/// <summary>The nearest it zooms in, as half the height kept in view, in metres.</summary>
	public float MinSize
	{
		get { return Pair(SizesValue).X; }
		set { Write(SizesValue, new Vector4(value, Math.Max(value, MaxSize), 0f, 0f)); }
	}

	/// <summary>The farthest it zooms out, as half the height kept in view, in metres.</summary>
	public float MaxSize
	{
		get { return Pair(SizesValue).Y; }
		set { Write(SizesValue, new Vector4(Math.Min(MinSize, value), value, 0f, 0f)); }
	}

	/// <summary>How far the targets' middle moves from where it looks, sideways and up and down in metres, before it follows.</summary>
	public Vector2 DeadZone
	{
		get { return Pair(DeadZoneValue); }
		set { Write(DeadZoneValue, new Vector4(value, 0f, 0f)); }
	}

	/// <summary>About how long it takes to catch up with its targets, in seconds; 0 keeps up at once.</summary>
	public float FollowDamping
	{
		get { return Pair(DampingValue).X; }
		set { Write(DampingValue, new Vector4(value, ZoomDamping, 0f, 0f)); }
	}

	/// <summary>About how long zooming in or out takes, in seconds; 0 zooms at once.</summary>
	public float ZoomDamping
	{
		get { return Pair(DampingValue).Y; }
		set { Write(DampingValue, new Vector4(FollowDamping, value, 0f, 0f)); }
	}

	/// <summary>How fast shakes jolt, in jolts a second.</summary>
	public float ShakeFrequency
	{
		get { return Number(ShakeFrequencyValue); }
		set { Write(ShakeFrequencyValue, new Vector4(value, 0f, 0f, 0f)); }
	}

	/// <summary>How far shakes turn the camera, in degrees for each metre they move it.</summary>
	public float ShakeTurn
	{
		get { return Number(ShakeTurnValue); }
		set { Write(ShakeTurnValue, new Vector4(value, 0f, 0f, 0f)); }
	}

	/// <summary>Whether a target stopping suddenly, as from a hard landing, shakes the camera.</summary>
	public bool ShakeOnImpacts
	{
		get { return Number(ShakeOnImpactsValue) != 0f; }
		set { Write(ShakeOnImpactsValue, new Vector4(value ? 1f : 0f, 0f, 0f, 0f)); }
	}

	/// <summary>How fast a target must have been going, in metres a second, for stopping to shake the camera.</summary>
	public float ImpactSpeed
	{
		get { return Number(ImpactSpeedValue); }
		set { Write(ImpactSpeedValue, new Vector4(value, 0f, 0f, 0f)); }
	}

	/// <summary>How much it keeps in view now, as half the height in metres; 0 before it has framed anything.</summary>
	public float Size => Number(SizeValue);

	/// <summary>How far its shakes jolt it now, in metres.</summary>
	public float Shaking => Number(ShakingValue);

	/// <summary>Shakes it: it jolts <paramref name="amount"/> metres at first, fading out over <paramref name="duration"/> seconds. Shakes at once add up.</summary>
	public void Shake(float amount, float duration)
	{
		Write(ShakeValue, new Vector4(amount, duration, 0f, 0f));
	}

	/// <summary>Shakes every Camera Rig, as for an explosion every player feels.</summary>
	public static void ShakeAll(float amount, float duration)
	{
		NativeComponent.Set(NativeComponent.CameraRig, Obj.None, ShakeAllValue, new Vector4(amount, duration, 0f, 0f));
	}

	/// <summary>Puts it straight where its targets have it on the next frame, with no easing, as when a level starts or players are moved.</summary>
	public void Snap()
	{
		Write(SnapValue, Vector4.Zero);
	}

	/// <summary>Takes the Camera Rig off its Obj; the camera stays where it was left.</summary>
	public void Remove()
	{
		NativeComponent.Set(NativeComponent.CameraRig, Obj, NativeComponent.Remove, Vector4.Zero);
	}

	public static bool operator ==(CameraRig left, CameraRig right)
	{
		return left.Obj == right.Obj;
	}

	public static bool operator !=(CameraRig left, CameraRig right)
	{
		return left.Obj != right.Obj;
	}

	public bool Equals(CameraRig other)
	{
		return Obj == other.Obj;
	}

	public override bool Equals(object? other)
	{
		return other is CameraRig rig && Equals(rig);
	}

	public override int GetHashCode()
	{
		return Obj.GetHashCode();
	}

	public override string ToString()
	{
		return $"{Obj}'s Camera Rig";
	}

	private float Number(int what)
	{
		return NativeComponent.Number(NativeComponent.CameraRig, Obj, what, 0f);
	}

	private Vector2 Pair(int what)
	{
		return NativeComponent.Get(NativeComponent.CameraRig, Obj, what, out var value) ? new Vector2(value.X, value.Y) : Vector2.Zero;
	}

	private void Write(int what, Vector4 value)
	{
		if (!NativeComponent.Set(NativeComponent.CameraRig, Obj, what, value) && Native.IsConnected)
		{
			Log.Error($"{Obj} has no Camera Rig; give it one with AddCameraRig.");
		}
	}
}
