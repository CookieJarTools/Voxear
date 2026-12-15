using System;
using System.Numerics;
using Voxear;

namespace {{Namespace}};

/// <summary>
/// Runs its Obj's Character Controller left and right with the Move action and jumps with Jump: letting go of Jump
/// early makes a short hop. The controller's frozen Z keeps the player on the course's plane, and the camera's rig
/// follows them. Falling off the course puts the player back where they started.
/// </summary>
public sealed class PlayerController : Behaviour
{
	// A push down while it stands keeps it on the ground down steps.
	private const float StandingFall = -2f;
	// Letting go of Jump while rising keeps this share of the rise.
	private const float ShortHop = 0.4f;

	[SerializeField, Suffix("m/s")] private float runSpeed = 7f;
	[SerializeField, Suffix("m")] private float jumpHeight = 1.8f;
	[SerializeField, Suffix("m/s²")] private float acceleration = 50f;
	[SerializeField, Suffix("°/s")] private float turnSpeed = 900f;
	[SerializeField, Suffix("m"), Tooltip("Falling under this height puts the player back at the start")]
	private float fallHeight = -10f;

	private InputAction move = null!;
	private InputAction jump = null!;
	private Vector3 start;
	private float across;
	private float falling;

	protected override void Start()
	{
		move = Actions.Player.Move;
		jump = Actions.Player.Jump;
		start = Obj.Position;
	}

	protected override void Update()
	{
		if (Obj.Position.Y < fallHeight)
		{
			BackToStart();
			return;
		}

		var controller = Obj.CharacterController;
		across = Mathf.MoveTowards(across, move.Value * runSpeed, acceleration * Time.Delta);
		falling = FallSpeed(controller);
		controller.Move(new Vector3(across, falling, 0f) * Time.Delta);
		if (falling > 0f && controller.Velocity.Y <= 0f)
		{
			falling = 0f;
		}
		FaceTravel();
	}

	private float FallSpeed(CharacterController controller)
	{
		var gravity = Physics.Gravity.Y;
		if (controller.IsGrounded && falling <= 0f)
		{
			return jump.Pressed ? MathF.Sqrt(-2f * gravity * jumpHeight) : StandingFall;
		}
		if (jump.Released && falling > 0f)
		{
			return falling * ShortHop;
		}
		return falling + gravity * Time.Delta;
	}

	private void FaceTravel()
	{
		if (MathF.Abs(across) < 0.1f)
		{
			return;
		}

		var facing = Quaternion.LookRotation(new Vector3(MathF.Sign(across), 0f, 0f));
		Obj.Rotation = Quaternion.RotateTowards(Obj.Rotation, facing, turnSpeed * Time.Delta);
	}

	private void BackToStart()
	{
		Obj.Position = start;
		across = 0f;
		falling = 0f;
	}
}
