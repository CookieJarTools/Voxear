namespace Voxear;

/// <summary>
/// One emitter of an effect sending out another of the same effect: Count of the other's particles where each of
/// its own has On happen to it, from that particle's place, set out as the other's shape and speed say, taking on
/// Inherit of that particle's speed. The other emitter, by its place in the effect from 0, sends out nothing of
/// its own. Only an effect's emitters have sub-emitters.
/// <code>
/// // A firework: forty sparks where each rocket dies, thrown on at half its speed.
/// rocket.SubEmitter = new ParticleSubEmitter(ParticleEvent.Death, emitter: 1, count: 40, inherit: 0.5f);
/// </code>
/// </summary>
public readonly record struct ParticleSubEmitter(ParticleEvent On, int Emitter, int Count = 8, float Inherit = 0f)
{
	/// <summary>None: it sends nothing out.</summary>
	public static readonly ParticleSubEmitter None = new(ParticleEvent.Off, 0);

	/// <summary>The most particles a sub-emitter sends out for each event.</summary>
	public const int MostCount = 64;
}
