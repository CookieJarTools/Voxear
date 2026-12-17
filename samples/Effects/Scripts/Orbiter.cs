using System;
using System.Numerics;
using Voxear;

namespace Effects;

/// <summary>
/// Carries its Obj round a circle about where it started, as a torch carried round a fire or a light on a drone:
/// a light that moves, so what it lights shows it moving.
/// </summary>
public sealed class Orbiter : Behaviour
{
	[SerializeField] private float radius = 2.5f;
	[SerializeField] private float degreesPerSecond = 45f;

	/// <summary>How far up and down it bobs as it goes round, in metres.</summary>
	[SerializeField] private float bob = 0.4f;

	private Vector3 middle;
	private float turned;

	protected override void Start()
	{
		middle = Obj.Position;
	}

	protected override void Update()
	{
		turned += degreesPerSecond * Time.Delta * MathF.PI / 180f;
		var round = new Vector3(MathF.Cos(turned) * radius, MathF.Sin(turned * 2f) * bob, MathF.Sin(turned) * radius);
		Obj.Position = middle + round;
	}
}
