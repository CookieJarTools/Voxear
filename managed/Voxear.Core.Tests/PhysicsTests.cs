using System.Numerics;
using Voxear.Scripting;

namespace Voxear.Tests;

/// <summary>The physics API with no engine behind it: nothing has physics, every question finds nothing, and nothing throws.</summary>
internal static class PhysicsTests
{
	[Test]
	private static void AnObjWithoutPhysicsReadsAsTheDefaults()
	{
		var collider = Obj.None.Collider;
		Check.True(!collider.IsValid && collider == Collider.None, "no Collider on None");
		Check.True(collider.Shape == ColliderShape.Box && !collider.IsTrigger, "a box, solid");
		Check.Near(0.6f, collider.Friction);
		var body = Obj.None.Rigidbody;
		Check.True(!body.IsValid && !body.IsKinematic && !body.IsSleeping, "no Rigidbody");
		Check.Near(1f, body.Mass);
		Check.True(body.Velocity == Vector3.Zero, "still");
		body.AddForce(Vector3.UnitY, ForceMode.Impulse);
		body.AddTorque(Vector3.UnitY, ForceMode.VelocityChange);
		var floating = Obj.None.Buoyancy;
		Check.True(!floating.IsValid && floating == Buoyancy.None, "no Buoyancy");
		Check.Near(0.5f, floating.Submerged);
		floating.Drag = 1f;
		floating.Submerged += 0.1f;
		var walker = Obj.None.CharacterController;
		Check.True(!walker.IsValid && !walker.IsGrounded && walker.GroundNormal == Vector3.UnitY, "no character");
		Check.True(walker.Up == Vector3.UnitY, "standing up");
		walker.Move(Vector3.UnitZ);
		Check.True(body.Freeze == Freeze.None && walker.Freeze == Freeze.None, "held on no axis");
		body.Freeze = Freeze.Plane;
		walker.Freeze = Freeze.PositionZ;
	}

	[Test]
	private static void FreezeFlagsAddUpToAPlane()
	{
		Check.True(Freeze.Plane == (Freeze.PositionZ | Freeze.RotationX | Freeze.RotationY), "a 2.5D game's plane");
		Check.True(Freeze.All == (Freeze.Position | Freeze.Rotation) && (int)Freeze.All == 63, "six axes, as the engine numbers them");
	}

	[Test]
	private static void QuestionsFindNothingWithoutTheEngine()
	{
		Check.True(Physics.Gravity == new Vector3(0f, -9.81f, 0f), "gravity starts down");
		Check.True(Physics.GravityAt(new Vector3(100f, 0f, 0f)) == Physics.Gravity, "the same everywhere");
		Check.True(!Physics.Raycast(Vector3.Zero, Vector3.UnitX, out var hit) && hit.Obj == Obj.None, "no ray meets anything");
		Check.True(Physics.OverlapSphere(Vector3.Zero, 10f).Length == 0 && !Physics.CheckSphere(Vector3.Zero, 1f), "nor any sphere");
	}

	[Test]
	private static void TwoDimensionalPhysicsReadsAsTheDefaultsToo()
	{
		var collider = Obj.None.Collider2D;
		Check.True(!collider.IsValid && collider.Shape == ColliderShape2D.Box && collider.Size == Vector2.One, "no Collider2D");
		var body = Obj.None.Rigidbody2D;
		Check.True(!body.IsValid && !body.FixedRotation && body.Velocity == Vector2.Zero, "no Rigidbody2D");
		Check.Near(1f, body.GravityScale);
		body.AddForce(Vector2.UnitX, ForceMode2D.Impulse);
		Check.True(Physics2D.Gravity == new Vector2(0f, -9.81f), "gravity starts down");
		Check.True(!Physics2D.Raycast(Vector2.Zero, Vector2.UnitX, out _) && Physics2D.OverlapCircle(Vector2.Zero, 1f).Length == 0, "nothing is found");
	}

	[Test]
	private static void AVehicleAndAWheelReadAsTheDefaultsWithoutTheEngine()
	{
		var car = Obj.None.Vehicle;
		Check.True(!car.IsValid && car.Kind == VehicleKind.Car && car.Speed == 0f && car.Gear == 0, "no Vehicle");
		Check.Near(500f, car.MaxTorque);
		car.Throttle = 1f;
		var wheel = Obj.None.Wheel;
		Check.True(!wheel.IsValid && !wheel.Powered && wheel.SteerAngle == 0f, "no Wheel");
		Check.Near(0.35f, wheel.Radius);
		Check.True(car.Gears == 5 && car.AntiRoll == 0f && wheel.Grip == 1f && wheel.SideGrip == 1f, "Jolt's own box and tyres");
		Check.Near(2.66f, car.FirstGear);
		Check.Near(0.74f, car.TopGear);
		Check.True(car.TorqueCurve == Vehicle.DefaultTorqueCurve && !car.ShowDebug && !Physics.DebugVehicles, "Jolt's own engine, no debug view");
		Check.True(wheel.Friction == Wheel.DefaultFriction && wheel.SideFriction == Wheel.DefaultSideFriction, "and tyres");
		Check.Near(1.2f, wheel.SideFriction.Evaluate(3f / 90f));
		Check.True(!wheel.IsGrounded && wheel.Slip == 0f && wheel.ContactNormal == Vector3.UnitY, "touching nothing");
		car.TorqueCurve = Curve.Flat(1f);
		car.DriveWithInput();
		Check.True(car.Throttle == 0f && car.Steering == 0f, "no input without the engine");
	}

	[Test]
	private static void ACurveGoesToTheEngineAsWordsAndBack()
	{
		var curve = new Curve((0f, 0.8f), (0.66f, 1f), (1f, 0.8f));
		Check.True(curve.ToWords() == "0 0.8\n0.66 1\n1 0.8", curve.ToWords());
		Check.True(Curve.FromWords(curve.ToWords()) == curve, "read back the same");
		Check.True(Curve.FromWords("0 1\nnot a key\n") == new Curve((0f, 1f)), "lines that are not keys are left out");
		Check.True(Curve.FromWords(null).IsEmpty, "nothing, no keys");
	}

	[Test]
	private static void AJointReadsAsHeldToTheWorldWithoutTheEngine()
	{
		var joint = Obj.None.Joint;
		Check.True(!joint.IsValid && joint.Type == JointType.Fixed && !joint.UseLimits, "no Joint");
		Check.True(!joint.ConnectedBody.IsValid && joint.Axis == Vector3.UnitY, "held to the world, about Y");
		joint.SetLimits(0f, 90f);
		joint.ConnectedBody = Rigidbody.None;
	}

	[Test]
	private static void LayerMasksHoldLayersByNumber()
	{
		Check.True(Obj.None.Layer == 0 && LayerMask.LayerToName(0) == "Default", "Default without the engine");
		Check.True(Obj.None.Visible, "drawn without the engine");
		Check.True(LayerMask.NameToLayer("Nobody") == -1 && LayerMask.GetMask("Default", "Nobody").Value == 1, "unknown names are left out");
		LayerMask mask = (1 << 3) | (1 << 5);
		Check.True(mask.Contains(5) && !mask.Contains(4) && !mask.Contains(40), "by bit");
		Check.True(LayerMask.Everything.Contains(31) && !LayerMask.Nothing.Contains(0), "every one, and none");
		Check.True(!Physics.Raycast(Vector3.Zero, Vector3.UnitX, out _, 10f, LayerMask.GetMask("Default")), "a ray takes a mask");
		Check.True(!Physics.GetIgnoreLayerCollision(0, 3) && !Physics2D.GetIgnoreLayerCollision(1, 2), "every layer collides without the engine");
	}

	[Test]
	private static void PhysicsComponentsAreFieldsOfOtherObjs()
	{
		Check.True(typeof(IObjComponent).IsAssignableFrom(typeof(Rigidbody)), "a Rigidbody field holds another Obj's");
		Check.True(typeof(IObjComponent).IsAssignableFrom(typeof(Collider)), "and a Collider field another's Collider");
		Check.True(typeof(IObjComponent).IsAssignableFrom(typeof(CharacterController)), "and so on");
	}
}
