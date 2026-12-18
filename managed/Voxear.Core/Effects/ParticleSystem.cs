using System;
using System.Globalization;
using System.Linq;
using System.Numerics;
using System.Text.Json.Nodes;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Particle System: sparks, smoke, spray or dust sent out from the Obj. Get it with Obj.Particles, or give
/// an Obj one with Obj.AddParticles. It starts playing as it appears; Stop sends out no more, and Play starts it
/// over. Ranges are least and most, each particle somewhere between.
/// <code>
/// // A burst of sparks where something lands.
/// var sparks = hit.Obj.AddParticles();
/// sparks.Looping = false;
/// sparks.Rate = 0f;
/// sparks.Burst = 40;
/// sparks.Blend = ParticleBlend.Additive;
/// sparks.Play();
/// </code>
/// </summary>
public readonly struct ParticleSystem : IEquatable<ParticleSystem>, IObjComponent
{
	public static readonly ParticleSystem None = default;

	internal ParticleSystem(Obj obj)
	{
		Obj = obj;
	}

	/// <summary>The Obj it sends particles out from.</summary>
	public Obj Obj { get; }

	/// <summary>False when its Obj has no Particle System, or is gone.</summary>
	public bool IsValid => Obj.IsValid && NativeParticles.Number(Obj, NativeParticles.Has, 0f) != 0f;

	/// <summary>Whether it is sending out particles: false once stopped, or once a round that does not loop is over.</summary>
	public bool IsPlaying => NativeParticles.Number(Obj, NativeParticles.Playing, 0f) != 0f;

	/// <summary>
	/// Whether its particles are kept on the graphics card and stepped each frame, as World Space, Wind and
	/// Turbulence need, rather than worked out from their age alone.
	/// </summary>
	public bool IsSimulated => NativeParticles.Number(Obj, NativeParticles.Simulated, 0f) != 0f;

	/// <summary>How long one round lasts, in seconds; it starts over after it when it loops.</summary>
	public float Duration
	{
		get { return Number(NativeParticles.Duration); }
		set { Set(NativeParticles.Duration, value); }
	}

	public bool Looping
	{
		get { return Number(NativeParticles.Looping) != 0f; }
		set { Set(NativeParticles.Looping, value ? 1f : 0f); }
	}

	/// <summary>How many particles it sends out each second.</summary>
	public float Rate
	{
		get { return Number(NativeParticles.Rate); }
		set { Set(NativeParticles.Rate, value); }
	}

	/// <summary>How many it sends out at once as each round starts.</summary>
	public int Burst
	{
		get { return (int)Number(NativeParticles.Burst); }
		set { Set(NativeParticles.Burst, value); }
	}

	/// <summary>How long each lives, in seconds.</summary>
	public Vector2 Lifetime
	{
		get { return Pair(NativeParticles.Lifetime); }
		set { Set(NativeParticles.Lifetime, new Vector4(value, 0f, 0f)); }
	}

	/// <summary>How fast each sets out, in metres a second.</summary>
	public Vector2 Speed
	{
		get { return Pair(NativeParticles.Speed); }
		set { Set(NativeParticles.Speed, new Vector4(value, 0f, 0f)); }
	}

	/// <summary>How wide each is as it starts, in metres.</summary>
	public Vector2 Size
	{
		get { return Pair(NativeParticles.Size); }
		set { Set(NativeParticles.Size, new Vector4(value, 0f, 0f)); }
	}

	/// <summary>How wide each is as it dies, against how wide it started.</summary>
	public float EndSize
	{
		get { return Number(NativeParticles.SizeEnd); }
		set { Set(NativeParticles.SizeEnd, value); }
	}

	/// <summary>Each particle's colour and opacity as it starts.</summary>
	public Color Color
	{
		get { return Colour(NativeParticles.Color); }
		set { Set(NativeParticles.Color, new Vector4(value.R, value.G, value.B, value.A)); }
	}

	/// <summary>Each particle's colour and opacity as it dies, fading from Color as it ages.</summary>
	public Color EndColor
	{
		get { return Colour(NativeParticles.ColorEnd); }
		set { Set(NativeParticles.ColorEnd, new Vector4(value.R, value.G, value.B, value.A)); }
	}

	/// <summary>How much brighter than their colour they glow, for sparks and fire.</summary>
	public float Intensity
	{
		get { return Number(NativeParticles.Intensity); }
		set { Set(NativeParticles.Intensity, value); }
	}

	public EmitShape Shape
	{
		get { return (EmitShape)(int)Number(NativeParticles.Shape); }
		set { Set(NativeParticles.Shape, (int)value); }
	}

	/// <summary>A Sphere's or a Cone's radius, in metres.</summary>
	public float Radius
	{
		get { return Number(NativeParticles.Radius); }
		set { Set(NativeParticles.Radius, value); }
	}

	/// <summary>How far out from straight up a Cone sends them, in degrees.</summary>
	public float Angle
	{
		get { return Number(NativeParticles.Angle); }
		set { Set(NativeParticles.Angle, value); }
	}

	/// <summary>A Box's size, in metres.</summary>
	public Vector3 BoxSize
	{
		get { return NativeParticles.Get(Obj, NativeParticles.BoxSize, out var value) ? new Vector3(value.X, value.Y, value.Z) : Vector3.Zero; }
		set { Set(NativeParticles.BoxSize, new Vector4(value, 0f)); }
	}

	/// <summary>How hard gravity pulls them down: 1 as hard as anything, less than 0 up, as smoke rises.</summary>
	public float Gravity
	{
		get { return Number(NativeParticles.Gravity); }
		set { Set(NativeParticles.Gravity, value); }
	}

	/// <summary>How quickly the air slows them, each second.</summary>
	public float Drag
	{
		get { return Number(NativeParticles.Drag); }
		set { Set(NativeParticles.Drag, value); }
	}

	/// <summary>How fast each turns, either way, in degrees a second.</summary>
	public float Spin
	{
		get { return Number(NativeParticles.Spin); }
		set { Set(NativeParticles.Spin, value); }
	}

	public ParticleBlend Blend
	{
		get { return (ParticleBlend)(int)Number(NativeParticles.Blend); }
		set { Set(NativeParticles.Blend, (int)value); }
	}

	/// <summary>Lit by the sun, the sky and lamps, as smoke is; or showing their colour as it is, as sparks do.</summary>
	public bool Lit
	{
		get { return Number(NativeParticles.Lit) != 0f; }
		set { Set(NativeParticles.Lit, value ? 1f : 0f); }
	}

	/// <summary>How far, in metres, they fade out before what they meet.</summary>
	public float Softness
	{
		get { return Number(NativeParticles.Softness); }
		set { Set(NativeParticles.Softness, value); }
	}

	/// <summary>What its particles move in: with their Obj, or left behind in the world as it moves on.</summary>
	public ParticleSpace Space
	{
		get { return (ParticleSpace)(int)Number(NativeParticles.Space); }
		set { Set(NativeParticles.Space, (int)value); }
	}

	/// <summary>How much of the wind they pick up: 0 none of it, 1 carried along at its speed, as smoke is.</summary>
	public float Wind
	{
		get { return Number(NativeParticles.Wind); }
		set { Set(NativeParticles.Wind, value); }
	}

	/// <summary>How fast swirls in the air stir them about, in metres a second.</summary>
	public float Turbulence
	{
		get { return Number(NativeParticles.Turbulence); }
		set { Set(NativeParticles.Turbulence, value); }
	}

	/// <summary>How wide those swirls are, in metres.</summary>
	public float TurbulenceSize
	{
		get { return Number(NativeParticles.TurbulenceSize); }
		set { Set(NativeParticles.TurbulenceSize, value); }
	}

	/// <summary>What its particles meet on their way, and bounce off or stop at.</summary>
	public ParticleCollision Collision
	{
		get { return (ParticleCollision)(int)Number(NativeParticles.Collision); }
		set { Set(NativeParticles.Collision, (int)value); }
	}

	/// <summary>How much of its speed into what it meets a particle keeps, away from it: 0 stops dead, 1 bounces as fast as it came.</summary>
	public float Bounce
	{
		get { return Number(NativeParticles.Bounce); }
		set { Set(NativeParticles.Bounce, value); }
	}

	/// <summary>How much of its speed along what it meets a particle loses each time: 0 slides on, 1 stops.</summary>
	public float Friction
	{
		get { return Number(NativeParticles.Friction); }
		set { Set(NativeParticles.Friction, value); }
	}

	/// <summary>How much of the life it has left a particle loses each time it strikes something: 1 and it dies there.</summary>
	public float LifeLost
	{
		get { return Number(NativeParticles.LifeLost); }
		set { Set(NativeParticles.LifeLost, value); }
	}

	/// <summary>How much Force Fields, blasts and what passes by move its particles: 0 not at all.</summary>
	public float Forces
	{
		get { return Number(NativeParticles.Forces); }
		set { Set(NativeParticles.Forces, value); }
	}

	/// <summary>How much longer each particle is drawn along the way it is going, in metres for each metre a second: sparks and rain as streaks.</summary>
	public float Stretch
	{
		get { return Number(NativeParticles.Stretch); }
		set { Set(NativeParticles.Stretch, value); }
	}

	/// <summary>How long after it starts before it sends anything out, in seconds.</summary>
	public float Delay
	{
		get { return Number(NativeParticles.Delay); }
		set { Set(NativeParticles.Delay, value); }
	}

	/// <summary>How bright a light it casts on what is round it, as a Point Light's Intensity: 0 none. A stream's flickers, and a burst's flashes and fades.</summary>
	public float Light
	{
		get { return Number(NativeParticles.Light); }
		set { Set(NativeParticles.Light, value); }
	}

	/// <summary>How far its light reaches, in metres.</summary>
	public float LightRange
	{
		get { return Number(NativeParticles.LightRange); }
		set { Set(NativeParticles.LightRange, value); }
	}

	/// <summary>What its particles leave behind them: a tail each, or one ribbon through them all. Either makes it simulated.</summary>
	public ParticleTrails Trails
	{
		get { return (ParticleTrails)(int)Number(NativeParticles.Trails); }
		set { Set(NativeParticles.Trails, (int)value); }
	}

	/// <summary>How long a particle's tail is, in seconds of the way it has come.</summary>
	public float TrailTime
	{
		get { return Number(NativeParticles.TrailTime); }
		set { Set(NativeParticles.TrailTime, value); }
	}

	/// <summary>How wide a tail or the ribbon is, against the particles.</summary>
	public float TrailWidth
	{
		get { return Number(NativeParticles.TrailWidth); }
		set { Set(NativeParticles.TrailWidth, value); }
	}

	/// <summary>Its texture laid along its ribbon, where its Trails are a Ribbon: once along it, or once a piece.</summary>
	public RibbonPicture RibbonPicture
	{
		get
		{
			return Whole()?["ribbon_picture"]?.GetValue<string>() switch
			{
				"stretch" => RibbonPicture.Stretch,
				"tile" => RibbonPicture.Tile,
				_ => RibbonPicture.Off,
			};
		}
		set { ChangeWhole("ribbon_picture", value.ToString().ToLowerInvariant()); }
	}

	/// <summary>What its particles are drawn with: a built-in texture, or one of the project's pictures.</summary>
	public ParticleTexture Texture
	{
		get { return ParticleTexture.FromKey(Whole()?["texture"]?.GetValue<string>()); }
		set { ChangeWhole("texture", value.Key); }
	}

	/// <summary>How many frames across and down a picture holds, as a sheet of them.</summary>
	public (int Across, int Down) Tiles
	{
		get
		{
			var tiles = Whole()?["tiles"] as JsonArray;
			return tiles is { Count: 2 } ? (tiles[0]!.GetValue<int>(), tiles[1]!.GetValue<int>()) : (1, 1);
		}
		set { ChangeWhole("tiles", new JsonArray(Math.Clamp(value.Across, 1, 64), Math.Clamp(value.Down, 1, 64))); }
	}

	/// <summary>Whether each particle plays through the sheet's frames over its life, rather than taking one.</summary>
	public bool Animate
	{
		get { return Whole()?["animate"]?.GetValue<bool>() ?? false; }
		set { ChangeWhole("animate", value); }
	}

	/// <summary>
	/// Playing through a flipbook's frames, whether each frame's pixels move along their motion vectors as it fades
	/// into the next, so a few frames play smoothly. A built-in flipbook has its own; a picture of the project's has
	/// them worked out from its frames, or takes its MotionMap.
	/// </summary>
	public bool MotionVectors
	{
		get { return Whole()?["motion_vectors"]?.GetValue<bool>() ?? false; }
		set { ChangeWhole("motion_vectors", value); }
	}

	/// <summary>
	/// The motion vectors of the project's picture, a map laid out as its frames are, red across and green down,
	/// in linear values; Dot to have them worked out from its frames.
	/// </summary>
	public ParticleTexture MotionMap
	{
		get { return ParticleTexture.FromKey(Whole()?["motion_map"]?.GetValue<string>()); }
		set { ChangeWhole("motion_map", value.Key); }
	}

	/// <summary>How far its frames move along their motion vectors: 1 as far as they say, at most 4.</summary>
	public float MotionStrength
	{
		get { return Whole()?["motion_strength"]?.GetValue<float>() ?? 1f; }
		set { ChangeWhole("motion_strength", Math.Clamp(value, 0f, 4f)); }
	}

	/// <summary>
	/// Whether each particle's picture starts upright, turned only by Spin, rather than at a turn of its own: for
	/// flames and anything else whose picture has an up.
	/// </summary>
	public bool Upright
	{
		get { return Whole()?["upright"]?.GetValue<bool>() ?? false; }
		set { ChangeWhole("upright", value); }
	}

	/// <summary>
	/// Whether its particles thicken the fog round them rather than being drawn as pictures, where the fog is drawn
	/// as a volume: lit as the fog is, so the sun's shafts and lamps' glow show in them. For mist, dust and smoke
	/// that lingers; Alpha flat particles only.
	/// </summary>
	public bool FogVolume
	{
		get { return Whole()?["fog_volume"]?.GetValue<bool>() ?? false; }
		set { ChangeWhole("fog_volume", value); }
	}

	/// <summary>
	/// A picture of how its texture is lit from six sides, for lit particles drawn with one of the project's
	/// pictures; Dot for none.
	/// </summary>
	public ParticleTexture LightMap
	{
		get { return ParticleTexture.FromKey(Whole()?["light_map"]?.GetValue<string>()); }
		set { ChangeWhole("light_map", value.Key); }
	}

	/// <summary>
	/// Six-way lighting: a texture with maps of how it is lit from six sides (the built-in Puff, Fireball, Billow and
	/// Blaze, or a picture with a LightMap) is lit by them, so the sun, the sky and every lamp light the side of the
	/// smoke that faces them. Off, it is lit as a ball is. On to begin with; only lit particles use it.
	/// </summary>
	public bool SixWay
	{
		get { return Whole()?["six_way"]?.GetValue<bool>() ?? true; }
		set { ChangeWhole("six_way", value); }
	}

	/// <summary>
	/// How bright a six-way flipbook's fire glows: the temperature its light map keeps in alpha, through EmissionRamp.
	/// 0 for none.
	/// </summary>
	public float Emission
	{
		get { return Whole()?["emission"]?.GetValue<float>() ?? 0f; }
		set { ChangeWhole("emission", Math.Max(value, 0f)); }
	}

	/// <summary>
	/// The colour each temperature glows, from cold at 0 to hot at 1: with keys, in place of the fire ramp's dark red
	/// embers, orange flame and yellow-white core. Emission says how bright.
	/// </summary>
	public Gradient EmissionRamp
	{
		get
		{
			var keys = Keys(NativeParticles.EmissionRamp, 4);
			return new Gradient([.. keys.Select(key => (key[0], new Color(key[1], key[2], key[3])))]);
		}
		set
		{
			var lines = value.Keys.ToArray().Select(key => Words(key.Time, key.Color.R, key.Color.G, key.Color.B));
			Tell(NativeParticles.EmissionRamp, string.Join('\n', lines));
		}
	}

	/// <summary>A mesh each particle is drawn as, in place of a flat picture; None draws them flat.</summary>
	public ParticleMesh Mesh
	{
		get { return ParticleMesh.FromKey(Whole()?["mesh"]?.GetValue<string>()); }
		set { ChangeWhole("mesh", value.IsSet ? JsonValue.Create(value.Key) : null); }
	}

	/// <summary>
	/// Alpha particles blended in any order rather than the farthest first: right however many there are and however
	/// they cross other systems blended so, a little softer where a near one stands over far ones.
	/// </summary>
	public bool AnyOrder
	{
		get { return Whole()?["any_order"]?.GetValue<bool>() ?? false; }
		set { ChangeWhole("any_order", value); }
	}

	/// <summary>Drawn as a mesh, whether its particles cast the sun's shadows. On unless turned off.</summary>
	public bool CastShadows
	{
		get { return Whole()?["cast_shadows"]?.GetValue<bool>() ?? true; }
		set { ChangeWhole("cast_shadows", value); }
	}

	/// <summary>
	/// Drawn flat, how dark a shadow its particles cast in the sun, as a share of how much they cover: 0 casts none,
	/// 1 as dark as they look. For smoke and dust that shade what is under them.
	/// </summary>
	public float ShadowDensity
	{
		get { return Whole()?["shadow_density"]?.GetValue<float>() ?? 0f; }
		set { ChangeWhole("shadow_density", Math.Clamp(value, 0f, 1f)); }
	}

	/// <summary>
	/// Drawn as a mesh, how soon a far particle takes a coarser LOD of it: 1 when it would stray a pixel from the
	/// whole mesh, 2 at two pixels, 0 never.
	/// </summary>
	public float MeshLodBias
	{
		get { return Whole()?["mesh_lod_bias"]?.GetValue<float>() ?? 1f; }
		set { ChangeWhole("mesh_lod_bias", Math.Clamp(value, 0f, 8f)); }
	}

	/// <summary>A particle graph that moves and colours its particles in place of its own settings; None for none.</summary>
	public ParticleGraph Graph
	{
		get
		{
			var guid = Whole()?["graph"]?.GetValue<string>();
			return string.IsNullOrEmpty(guid) ? ParticleGraph.None : ParticleGraph.Load(guid);
		}
		set
		{
			IAsset<ParticleGraph> graph = value;
			ChangeWhole("graph", value.IsSet ? JsonValue.Create(graph.AssetGuid ?? value.Reference) : null);
		}
	}

	/// <summary>
	/// The effect it plays in place of its own settings: a starter, or one of the project's. None for its own
	/// settings. Setting it plays it from its start.
	/// </summary>
	public ParticleEffect Effect
	{
		get { return ParticleEffect.FromKey(NativeComponent.Text(NativeComponent.Particles, Obj, NativeParticles.Effect)); }
		set
		{
			if (!NativeComponent.Tell(NativeComponent.Particles, Obj, NativeParticles.SetEffect, value.Key) && Native.IsConnected)
			{
				Log.Error($"{Obj} has no Particle System; give it one with AddParticles.");
			}
		}
	}

	/// <summary>
	/// Sets one of the values the effect it plays shows, of emitter <paramref name="emitter"/>, by its place in the
	/// effect from 0, in place of the effect's own. Set back to the effect's own, it follows the effect again.
	/// Nothing happens for a value the effect does not show.
	/// <code>
	/// // The same fire, burning low and blue.
	/// fire.SetValue(0, ParticleValue.Rate, 10f);
	/// fire.SetValue(0, ParticleValue.Color, new Color(0.3f, 0.5f, 1f));
	/// </code>
	/// </summary>
	public void SetValue(int emitter, ParticleValue value, float number)
	{
		SetEffectValue(emitter, value, new Vector4(number, 0f, 0f, 0f));
	}

	/// <summary>Sets one of the effect's shown ranges, Lifetime, Speed or Size, least and most.</summary>
	public void SetValue(int emitter, ParticleValue value, Vector2 range)
	{
		SetEffectValue(emitter, value, new Vector4(range, 0f, 0f));
	}

	/// <summary>Sets one of the effect's shown values as Get gives it: a number in X, a range in X and Y, a colour in all four.</summary>
	public void SetValue(int emitter, ParticleValue value, Vector4 set)
	{
		SetEffectValue(emitter, value, set);
	}

	/// <summary>Sets the effect's shown Color of an emitter.</summary>
	public void SetValue(int emitter, ParticleValue value, Color color)
	{
		SetEffectValue(emitter, value, new Vector4(color.R, color.G, color.B, color.A));
	}

	/// <summary>
	/// One of the values the effect it plays shows, as it is set here or as the effect has it: a number, or a
	/// range's least and most in X and Y, or a colour's red, green, blue and opacity. Zero for one it does not show.
	/// </summary>
	public Vector4 GetValue(int emitter, ParticleValue value)
	{
		return emitter >= 0 && NativeParticles.Get(Obj, EffectValueNumber(emitter, value), out var read) ? read : Vector4.Zero;
	}

	/// <summary>Whether the effect it plays shows <paramref name="value"/> of emitter <paramref name="emitter"/>.</summary>
	public bool Shows(int emitter, ParticleValue value)
	{
		return emitter >= 0 && NativeParticles.Get(Obj, EffectValueNumber(emitter, value), out _);
	}

	/// <summary>Sets one of the effect's shown values back to the effect's own.</summary>
	public void ResetValue(int emitter, ParticleValue value)
	{
		if (emitter >= 0)
		{
			NativeParticles.Set(Obj, NativeParticles.ResetEffectValue + emitter * 16 + (int)value, Vector4.Zero);
		}
	}

	/// <summary>
	/// Sets one of its particle graph's properties for this system alone, by the property's place among the graph's
	/// numbers, vectors and colours, from 0, as the Inspector lists them under Graph: the first eight. One graph,
	/// a swirl harder on each system.
	/// <code>
	/// whirl.SetGraphValue(0, 6f);
	/// </code>
	/// </summary>
	public void SetGraphValue(int place, float number)
	{
		SetGraphValue(place, new Vector4(number, 0f, 0f, 0f));
	}

	/// <summary>Sets one of its particle graph's vector properties, as many numbers as it has.</summary>
	public void SetGraphValue(int place, Vector4 value)
	{
		if (place >= 0)
		{
			NativeParticles.Set(Obj, NativeParticles.GraphValue + place, value);
		}
	}

	/// <summary>Sets one of its particle graph's colour properties, as it looks on screen.</summary>
	public void SetGraphValue(int place, Color color)
	{
		SetGraphValue(place, new Vector4(color.R, color.G, color.B, color.A));
	}

	/// <summary>
	/// One of its particle graph's properties as this system has it: its own, or the graph's. A number in X, a colour as
	/// it looks on screen; zero past the graph's.
	/// </summary>
	public Vector4 GetGraphValue(int place)
	{
		if (place < 0 || !NativeParticles.Get(Obj, NativeParticles.GraphValue + place, out var value))
		{
			return Vector4.Zero;
		}

		return value;
	}

	/// <summary>Sets one of its particle graph's properties back to the graph's own.</summary>
	public void ResetGraphValue(int place)
	{
		if (place >= 0)
		{
			NativeParticles.Set(Obj, NativeParticles.ResetGraphValue + place, Vector4.Zero);
		}
	}

	/// <summary>
	/// Sends out <paramref name="count"/> particles at once, at its Obj, on top of what it sends out itself, as the
	/// next frame steps it: a burst whenever something happens. Each sets out as its shape and speed say.
	/// </summary>
	public void Emit(int count)
	{
		Emit(0, count, null, Vector3.Zero);
	}

	/// <summary>
	/// Sends out particles at a point in the world, from a system already playing: a puff of dust wherever a foot
	/// lands, from one dust system. The first time, a system with no EmitRoom is given room for twice as many, which
	/// starts its particles over once; set EmitRoom first to keep them.
	/// <code>
	/// dust.Emit(12, foot.WorldPosition);
	/// </code>
	/// </summary>
	public void Emit(int count, Vector3 position)
	{
		Emit(0, count, position, Vector3.Zero);
	}

	/// <summary>Sends out particles at a point, each taking on <paramref name="velocity"/> besides its own speed.</summary>
	public void Emit(int count, Vector3 position, Vector3 velocity)
	{
		Emit(0, count, position, velocity);
	}

	/// <summary>
	/// Sends out particles of emitter <paramref name="emitter"/> of the effect it plays, by its place from 0, at a
	/// point, or at its Obj with none. At most 4,096 a frame among every system.
	/// </summary>
	public void Emit(int emitter, int count, Vector3? position, Vector3 velocity)
	{
		if (count <= 0 || emitter < 0)
		{
			return;
		}
		var at = position is { } place
			? string.Create(CultureInfo.InvariantCulture, $" {place.X:R} {place.Y:R} {place.Z:R} {velocity.X:R} {velocity.Y:R} {velocity.Z:R}")
			: string.Empty;
		var asked = string.Create(CultureInfo.InvariantCulture, $"{emitter} {count}{at}");
		if (!NativeComponent.Tell(NativeComponent.Particles, Obj, NativeParticles.Emit, asked) && Native.IsConnected)
		{
			Log.Error($"{Obj} has no Particle System; give it one with AddParticles.");
		}
	}

	/// <summary>
	/// Room for particles sent out by Emit, on top of its own: as many as may be out at once. A system with any is
	/// simulated.
	/// </summary>
	public int EmitRoom
	{
		get { return (int)Number(NativeParticles.EmitRoom); }
		set { Set(NativeParticles.EmitRoom, Math.Max(value, 0)); }
	}

	/// <summary>
	/// What it does while no camera sees it, and past its MaxDistance: a simulated system that sleeps stops still and
	/// carries on from there once seen. Auto sleeps a looping system and keeps one that plays once going.
	/// </summary>
	public ParticleOffScreen OffScreen
	{
		get { return (ParticleOffScreen)(int)Number(NativeParticles.OffScreen); }
		set { Set(NativeParticles.OffScreen, (int)value); }
	}

	/// <summary>
	/// How far from the camera, in metres, a simulated system starts to send out fewer, thinning to a quarter at four
	/// times as far: none at 0.
	/// </summary>
	public float LodDistance
	{
		get { return Number(NativeParticles.LodDistance); }
		set { Set(NativeParticles.LodDistance, Math.Max(value, 0f)); }
	}

	/// <summary>How far from the camera, in metres, it is drawn at all: as far as it is seen at 0.</summary>
	public float MaxDistance
	{
		get { return Number(NativeParticles.MaxDistance); }
		set { Set(NativeParticles.MaxDistance, Math.Max(value, 0f)); }
	}

	/// <summary>
	/// As an emitter of an effect: the effect's other emitter it sends out where its particles are born, die or
	/// strike something. None for one that sends nothing out.
	/// </summary>
	public ParticleSubEmitter SubEmitter
	{
		get
		{
			if (Whole()?["sub_emitter"] is not JsonObject sub)
			{
				return ParticleSubEmitter.None;
			}
			var on = sub["on"]?.GetValue<string>() switch
			{
				"birth" => ParticleEvent.Birth,
				"death" => ParticleEvent.Death,
				"hit" => ParticleEvent.Hit,
				_ => ParticleEvent.Off,
			};
			var emitter = sub["emitter"]?.GetValue<int>() ?? 0;
			return new ParticleSubEmitter(on, emitter, sub["count"]?.GetValue<int>() ?? 8, sub["inherit"]?.GetValue<float>() ?? 0f);
		}
		set
		{
			var sub = new JsonObject
			{
				["on"] = value.On.ToString().ToLowerInvariant(),
				["emitter"] = Math.Max(value.Emitter, 0),
				["count"] = Math.Clamp(value.Count, 0, ParticleSubEmitter.MostCount),
				["inherit"] = Math.Clamp(value.Inherit, 0f, 1f),
			};
			ChangeWhole("sub_emitter", sub);
		}
	}

	/// <summary>
	/// As an emitter of an effect: whether the effect shows its <paramref name="value"/> on the Particle System that
	/// plays it, to set there with SetValue.
	/// </summary>
	public bool IsShown(ParticleValue value)
	{
		var shown = Whole()?["shown"] as JsonArray;
		var word = ValueWord(value);
		return shown?.Any(node => node?.GetValue<string>() == word) ?? false;
	}

	/// <summary>As an emitter of an effect: shows its <paramref name="value"/> on what plays the effect, or not.</summary>
	public void SetShown(ParticleValue value, bool shown)
	{
		var words = (Whole()?["shown"] as JsonArray)?.Select(node => node?.GetValue<string>()).OfType<string>().ToList() ?? [];
		words.Remove(ValueWord(value));
		if (shown)
		{
			words.Add(ValueWord(value));
		}
		ChangeWhole("shown", new JsonArray([.. words.Select(word => JsonValue.Create(word))]));
	}

	/// <summary>
	/// Whether scripts hear of each strike its particles make, as OnParticleHit on its Obj's behaviours and
	/// Particles.Hit. Only with Collision on. The first 512 strikes a frame among every system are told.
	/// </summary>
	public bool HitEvents
	{
		get { return Number(NativeParticles.HitEvents) != 0f; }
		set { Set(NativeParticles.HitEvents, value ? 1f : 0f); }
	}

	/// <summary>
	/// The decal it leaves where each of its particles strikes something, with Collision on; null leaves none. Set a
	/// whole one: a change to one read from here is not seen until it is set again.
	/// </summary>
	public HitDecal? HitDecal
	{
		get { return Voxear.HitDecal.FromJson(Whole()?["hit_decal"] as JsonObject); }
		set { ChangeWhole("hit_decal", value?.ToJson()); }
	}

	/// <summary>
	/// Kept out from under roofs: a particle under anything that stops rain is not drawn, so rain and snow end on a
	/// roof and never fall indoors. Only near the viewer, where what is overhead is known.
	/// </summary>
	public bool Sheltered
	{
		get { return Number(NativeParticles.Sheltered) != 0f; }
		set { Set(NativeParticles.Sheltered, value ? 1f : 0f); }
	}

	/// <summary>Drawn as Distortion (Blend): the shape each particle bends the picture in.</summary>
	public DistortionShape DistortionShape
	{
		get { return (DistortionShape)(int)Number(NativeParticles.DistortionShape); }
		set { Set(NativeParticles.DistortionShape, (int)value); }
	}

	/// <summary>Drawn as Distortion: how far each moves the picture, as a share of its own size.</summary>
	public float DistortionStrength
	{
		get { return Number(NativeParticles.DistortionStrength); }
		set { Set(NativeParticles.DistortionStrength, value); }
	}

	/// <summary>Drawn as Distortion: how far colours split apart as each bends them.</summary>
	public float DistortionSplit
	{
		get { return Number(NativeParticles.DistortionSplit); }
		set { Set(NativeParticles.DistortionSplit, value); }
	}

	/// <summary>Drawn as Distortion: how wide a Ring's band, or a Ripple's waves, are, as a share of each's radius.</summary>
	public float DistortionWidth
	{
		get { return Number(NativeParticles.DistortionWidth); }
		set { Set(NativeParticles.DistortionWidth, value); }
	}

	/// <summary>How wide each is over its life, times how wide it started: with keys, in place of growing or shrinking to SizeEnd.</summary>
	public Curve SizeCurve
	{
		get { return ReadCurve(NativeParticles.SizeCurve); }
		set { WriteCurve(NativeParticles.SizeCurve, value); }
	}

	/// <summary>How opaque each is over its life, times how opaque it started: with keys, in place of fading to ColorEnd's alpha.</summary>
	public Curve OpacityCurve
	{
		get { return ReadCurve(NativeParticles.OpacityCurve); }
		set { WriteCurve(NativeParticles.OpacityCurve, value); }
	}

	/// <summary>How fast each flies over its life, times how fast it set out.</summary>
	public Curve SpeedCurve
	{
		get { return ReadCurve(NativeParticles.SpeedCurve); }
		set { WriteCurve(NativeParticles.SpeedCurve, value); }
	}

	/// <summary>Each one's colour over its life: with keys, in place of fading from Color to ColorEnd. Opacity is OpacityCurve's.</summary>
	public Gradient ColorGradient
	{
		get
		{
			var keys = Keys(NativeParticles.ColorGradient, 4);
			return new Gradient([.. keys.Select(key => (key[0], new Color(key[1], key[2], key[3])))]);
		}
		set
		{
			var lines = value.Keys.ToArray().Select(key => Words(key.Time, key.Color.R, key.Color.G, key.Color.B));
			Tell(NativeParticles.ColorGradient, string.Join('\n', lines));
		}
	}

	/// <summary>Which particles: two systems alike but for this send out different ones.</summary>
	public int Seed
	{
		get { return (int)Number(NativeParticles.Seed); }
		set { Set(NativeParticles.Seed, value); }
	}

	/// <summary>Starts it over from the start of a round, with its burst.</summary>
	public void Play()
	{
		Set(NativeParticles.Play, 0f);
	}

	/// <summary>Sends out no more particles. Those already out live on.</summary>
	public void Stop()
	{
		Set(NativeParticles.Stop, 0f);
	}

	/// <summary>Takes the Particle System off its Obj, and its particles with it.</summary>
	public void Remove()
	{
		NativeParticles.Set(Obj, NativeParticles.Remove, Vector4.Zero);
	}

	public static bool operator ==(ParticleSystem left, ParticleSystem right)
	{
		return left.Obj == right.Obj;
	}

	public static bool operator !=(ParticleSystem left, ParticleSystem right)
	{
		return left.Obj != right.Obj;
	}

	public bool Equals(ParticleSystem other)
	{
		return Obj == other.Obj;
	}

	public override bool Equals(object? other)
	{
		return other is ParticleSystem system && Equals(system);
	}

	public override int GetHashCode()
	{
		return Obj.GetHashCode();
	}

	public override string ToString()
	{
		return $"{Obj}'s Particle System";
	}

	private static string Words(params ReadOnlySpan<float> numbers)
	{
		return string.Join(' ', numbers.ToArray().Select(number => number.ToString("R", CultureInfo.InvariantCulture)));
	}

	private Curve ReadCurve(int which)
	{
		return new Curve([.. Keys(which, 2).Select(key => (key[0], key[1]))]);
	}

	private void WriteCurve(int which, Curve curve)
	{
		Tell(which, string.Join('\n', curve.Keys.ToArray().Select(key => Words(key.Time, key.Value))));
	}

	/// <summary>A curve's or the gradient's keys, each so many numbers; none away from the engine.</summary>
	private float[][] Keys(int which, int numbers)
	{
		var text = NativeComponent.Text(NativeComponent.Particles, Obj, which) ?? string.Empty;
		var lines = text.Split('\n', StringSplitOptions.RemoveEmptyEntries);
		var read = lines.Select(line => line.Split(' ').Select(word => float.Parse(word, CultureInfo.InvariantCulture)).ToArray());
		return [.. read.Where(key => key.Length == numbers)];
	}

	private void Tell(int which, string keys)
	{
		if (!NativeComponent.Tell(NativeComponent.Particles, Obj, which + NativeParticles.Change, keys) && Native.IsConnected)
		{
			Log.Error($"{Obj} has no Particle System; give it one with AddParticles.");
		}
	}

	private static int EffectValueNumber(int emitter, ParticleValue value)
	{
		return NativeParticles.EffectValue + emitter * 16 + (int)value;
	}

	private static string ValueWord(ParticleValue value)
	{
		return value.ToString().ToLowerInvariant();
	}

	private void SetEffectValue(int emitter, ParticleValue value, Vector4 set)
	{
		if (emitter >= 0)
		{
			NativeParticles.Set(Obj, EffectValueNumber(emitter, value), set);
		}
	}

	private float Number(int what)
	{
		return NativeParticles.Number(Obj, what, 0f);
	}

	private Vector2 Pair(int what)
	{
		return NativeParticles.Get(Obj, what, out var value) ? new Vector2(value.X, value.Y) : Vector2.Zero;
	}

	private Color Colour(int what)
	{
		return NativeParticles.Get(Obj, what, out var value) ? new Color(value.X, value.Y, value.Z, value.W) : Color.White;
	}

	private void Set(int what, float value)
	{
		Set(what, new Vector4(value, 0f, 0f, 0f));
	}

	private void Set(int what, Vector4 value)
	{
		if (!NativeParticles.Set(Obj, what, value) && Native.IsConnected)
		{
			Log.Error($"{Obj} has no Particle System; give it one with AddParticles.");
		}
	}

	private JsonObject? Whole()
	{
		return NativeWhole.ReadWhole(NativeWhole.ParticleSystem, Obj);
	}

	private void ChangeWhole(string key, JsonNode? value)
	{
		if (!NativeWhole.ChangeWhole(NativeWhole.ParticleSystem, Obj, new JsonObject { [key] = value }) && Native.IsConnected && !IsValid)
		{
			Log.Error($"{Obj} has no Particle System; give it one with AddParticles.");
		}
	}
}
