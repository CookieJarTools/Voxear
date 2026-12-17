using Voxear;

namespace Effects;

/// <summary>
/// Plays a distortion at its Obj every so often, as a game plays one where a shell lands: one preset, or the bursts one
/// after another, with a pulse over the screen if asked.
/// </summary>
public sealed class DistortionRepeater : Behaviour
{
	private static readonly DistortionPreset[] Bursts =
	[
		DistortionPreset.Shockwave,
		DistortionPreset.GroundShockwave,
		DistortionPreset.Blast,
		DistortionPreset.BlockShockwave,
		DistortionPreset.Ripple,
	];

	[SerializeField] private DistortionPreset preset = DistortionPreset.Shockwave;
	[SerializeField] private bool cycle = true;
	[SerializeField] private float every = 2f;
	[SerializeField] private float size = 1f;
	[SerializeField] private bool pulses;

	private float wait;
	private int played;

	protected override void Update()
	{
		wait -= Time.Delta;
		if (wait > 0f)
		{
			return;
		}

		wait = every;
		var start = System.Array.IndexOf(Bursts, preset);
		var now = cycle ? Bursts[(System.Math.Max(start, 0) + played) % Bursts.Length] : preset;
		Distortion.Play(now, Obj.WorldPosition, size);
		if (pulses)
		{
			Distortion.Pulse((ScreenPulse)(played % 4), 0.6f);
		}

		played++;
	}
}
