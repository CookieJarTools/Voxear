using System;
using System.Numerics;
using Voxear;

namespace Effects;

/// <summary>
/// Explosions that bend the air: a vehicle's fireball, a grenade and a shell striking the ground, in turn, each with
/// a shockwave, heat shimmering round it as it burns and a pulse over the screen, parting the picture's colours a little.
/// One goes off every so often and on Space. 1, 2 and 3 keep to one of them and 0 takes them in turn again; C turns the
/// bending off and on, to compare, and Up and Down part the colours more and less.
/// </summary>
public sealed class Explosion : Behaviour
{
	[SerializeField] private float every = 5f;
	[SerializeField] private Blast[] blasts =
	[
		new() { Effect = ParticleEffect.Fireball, Size = 2f, Delay = 0.08f },
		new() { Effect = ParticleEffect.Grenade, Size = 1f },
		new() { Effect = ParticleEffect.GroundBlast, Size = 1.4f },
	];

	/// <summary>How far the shockwaves part colours: 1 parts them as far as they bend.</summary>
	[SerializeField] private float split = 0.3f;

	/// <summary>How hard the whole screen is pulsed: none at 0.</summary>
	[SerializeField] private float pulse = 0.12f;

	private float wait = 1f;
	private int next;
	private int kept = -1;
	private Blast? bending;
	private float bendsIn;
	private bool bends = true;

	protected override void Update()
	{
		if (Keyboard.WasPressed(Key.C))
		{
			bends = !bends;
		}

		Pick();
		if (Keyboard.WasPressed(Key.ArrowUp) || Keyboard.WasPressed(Key.ArrowDown))
		{
			split = Math.Clamp(split + (Keyboard.WasPressed(Key.ArrowUp) ? 0.25f : -0.25f), 0f, 4f);
			Log.Info($"Colour split {split:0.00}");
		}

		if (bending != null && (bendsIn -= Time.Delta) <= 0f)
		{
			Bend(bending);
			bending = null;
		}

		wait -= Time.Delta;
		if (wait > 0f && !Keyboard.WasPressed(Key.Space))
		{
			return;
		}

		wait = every;
		Explode(blasts[(kept >= 0 ? kept : next++) % blasts.Length]);
	}

	/// <summary>1, 2 and so on keep to that explosion, and 0 takes them in turn.</summary>
	private void Pick()
	{
		for (var i = 0; i <= blasts.Length; i++)
		{
			if (Keyboard.WasPressed(Key.Digit0 + i))
			{
				kept = i - 1;
				wait = 0f;
			}
		}
	}

	private void Explode(Blast blast)
	{
		Particles.Play(blast.Effect, Obj.WorldPosition);
		bending = blast;
		bendsIn = blast.Delay;
	}

	private void Bend(Blast blast)
	{
		var at = Obj.WorldPosition;
		var size = blast.Size;
		Particles.Push(at, 5f, 10f);
		if (!bends)
		{
			return;
		}

		var middle = at + Vector3.UnitY * (size * 0.75f);
		Part(Distortion.Play(DistortionPreset.Blast, middle, size));
		Part(Distortion.Play(DistortionPreset.Shockwave, middle, size));
		Shimmer(middle, size);
		Distortion.Pulse(ScreenPulse.Shockwave, pulse);
		Distortion.Pulse(ScreenPulse.Hit, pulse);
	}

	private void Part(Distortion? wave)
	{
		if (wave != null)
		{
			wave.Split = split;
		}
	}

	/// <summary>Heat round the fireball while it burns, fading as it cools.</summary>
	private void Shimmer(Vector3 middle, float size)
	{
		if (Distortion.Play(DistortionPreset.HeatHaze, middle, size * 1.2f) is not { } heat)
		{
			return;
		}

		heat.Strength = 0.25f;
		heat.Split = split;
		heat.Duration = 1.5f;
		heat.DestroyWhenDone = true;
	}

	/// <summary>
	/// An explosion, how far the air is bent round it, in metres, and how long after it starts, in seconds.
	/// </summary>
	[Serializable]
	private sealed class Blast
	{
		public ParticleEffect Effect;
		public float Size = 1f;
		public float Delay;
	}
}
