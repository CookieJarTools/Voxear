using System.Collections.Generic;
using System.Linq;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Animator, which plays one clip on its model, or an Animation Graph's state machines. Get it with
/// Obj.Animator, null when the Obj has none, or give an Obj one with Obj.AddAnimator. A change of clip, or of a
/// graph's state, eases from the old pose into the new.
/// <code>
/// // A guard who stops to look round, then walks on.
/// Obj.Animator?.Play(new AnimationClip("Models/Guard.glb#clip:LookAround"));
///
/// // With a graph: its blend tree follows the speed, and a trigger starts a jump.
/// animator.Graph = AnimationGraph.Load("Graphs/Guard.animgraph");
/// animator.Set("Speed", Obj.CharacterController.Velocity.Length());
/// animator.Set("Grounded", Obj.CharacterController.IsGrounded);
/// if (Input.Pressed("Jump")) animator.Trigger("Jump");
/// </code>
/// </summary>
public sealed class Animator : WholeComponent
{
	internal Animator(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.Animator)
	{
	}

	/// <summary>The clip it plays; no clip holds the model at rest.</summary>
	public AnimationClip Clip
	{
		get => new(Settings()["clip"]?.GetValue<string>() ?? string.Empty);
		set => Change("clip", value.Reference ?? string.Empty);
	}

	/// <summary>How fast it plays: 1 as the clip was made, 2 twice as fast.</summary>
	public float Speed
	{
		get => Number("speed", 1f);
		set => Change("speed", value);
	}

	/// <summary>Going round from the end to the start, or holding the last frame.</summary>
	public bool Looping
	{
		get => Switch("looping", true);
		set => Change("looping", value);
	}

	/// <summary>How long, in seconds, a change of clip takes to settle into the new one.</summary>
	public float BlendTime
	{
		get => Number("blend", 0.2f);
		set => Change("blend", value);
	}

	/// <summary>Moving the Obj along the ground as the clip's root bone travels, rather than the model away from it.</summary>
	public bool RootMotion
	{
		get => Switch("root_motion", false);
		set => Change("root_motion", value);
	}

	/// <summary>Plays <paramref name="clip"/>, looping or not, easing into it from what played before.</summary>
	public void Play(AnimationClip clip, bool looping = true)
	{
		Looping = looping;
		Clip = clip;
	}

	/// <summary>Holds the model at rest.</summary>
	public void Stop()
	{
		Clip = default;
	}

	/// <summary>The Animation Graph it plays in place of its clip; None plays the clip.</summary>
	public AnimationGraph Graph
	{
		get
		{
			var reference = Settings()["graph"]?.GetValue<string>();
			return string.IsNullOrEmpty(reference) ? AnimationGraph.None : AnimationGraph.Load(reference);
		}
		set => Change("graph", value.Key);
	}

	/// <summary>Sets a number parameter of its graph, as a speed or an angle.</summary>
	public void Set(string parameter, float value)
	{
		NativeComponent.Tell(NativeComponent.Animator, Obj, GraphSet, $"{parameter}\n{value.ToString(System.Globalization.CultureInfo.InvariantCulture)}");
	}

	/// <summary>Sets a switch parameter of its graph on or off, as being on the ground.</summary>
	public void Set(string parameter, bool on)
	{
		Set(parameter, on ? 1f : 0f);
	}

	/// <summary>Sets a trigger of its graph, unset again by the transition it starts, as a jump.</summary>
	public void Trigger(string parameter)
	{
		NativeComponent.Tell(NativeComponent.Animator, Obj, GraphTrigger, parameter);
	}

	/// <summary>A parameter of its graph: as set, or as the graph starts it; 0 for none.</summary>
	public float Get(string parameter)
	{
		var text = NativeComponent.Ask(NativeComponent.Animator, Obj, GraphParameter, parameter);
		return float.TryParse(text, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out var value) ? value : 0f;
	}

	/// <summary>Whether a switch parameter of its graph is on.</summary>
	public bool IsOn(string parameter)
	{
		return Get(parameter) != 0f;
	}

	/// <summary>
	/// The state a layer of its graph is in, by the layer's name, or its first layer's; None without a graph.
	/// </summary>
	public AnimatorState State(string layer = "")
	{
		var text = NativeComponent.Ask(NativeComponent.Animator, Obj, GraphState, layer);
		var lines = text?.Split('\n');
		if (lines is not { Length: 3 })
		{
			return AnimatorState.None;
		}
		var culture = System.Globalization.CultureInfo.InvariantCulture;
		float.TryParse(lines[1], System.Globalization.NumberStyles.Float, culture, out var through);
		float.TryParse(lines[2], System.Globalization.NumberStyles.Float, culture, out var seconds);
		return new AnimatorState(lines[0], through, seconds);
	}

	/// <summary>Whether a layer of its graph, its first by default, is in the state named <paramref name="state"/>.</summary>
	public bool IsIn(string state, string layer = "")
	{
		return State(layer).Name == state;
	}

	/// <summary>Sends a layer of its graph, its first by default, straight to a state, from its start: false when it has no such state.</summary>
	public bool GoTo(string state, string layer = "")
	{
		return NativeComponent.Tell(NativeComponent.Animator, Obj, GraphGoTo, $"{layer}\n{state}");
	}

	/// <summary>Its graph's layers' names, first to last.</summary>
	public IReadOnlyList<string> Layers => Lines(NativeComponent.Ask(NativeComponent.Animator, Obj, GraphLayers, string.Empty));

	/// <summary>The names of a layer's states, its first layer's by default.</summary>
	public IReadOnlyList<string> States(string layer = "")
	{
		return Lines(NativeComponent.Ask(NativeComponent.Animator, Obj, GraphStates, layer));
	}

	/// <summary>Its graph's parameters' names.</summary>
	public IReadOnlyList<string> Parameters
	{
		get
		{
			var lines = Lines(NativeComponent.Ask(NativeComponent.Animator, Obj, GraphParameters, string.Empty));
			return lines.Select(line => line.Split('\t')[0]).ToArray();
		}
	}

	private static string[] Lines(string? text)
	{
		return string.IsNullOrEmpty(text) ? [] : text.Split('\n');
	}

	// What the engine's graph_scripts.rs numbers its calls.
	private const int GraphSet = 1;
	private const int GraphTrigger = 2;
	private const int GraphParameter = 3;
	private const int GraphState = 4;
	private const int GraphGoTo = 5;
	private const int GraphParameters = 6;
	private const int GraphLayers = 7;
	private const int GraphStates = 8;

	internal static Animator? Of(Obj obj)
	{
		var animator = new Animator(obj);
		return animator.IsValid ? animator : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Animator";
	}
}
