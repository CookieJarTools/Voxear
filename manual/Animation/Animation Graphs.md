---
order: 3
---

An **Animation Graph** is a `.animgraph` file of state machines an [[Animator]] plays in place of one clip: an idle that blends into a walk and a run by speed, a jump started by a trigger, a wave laid over the arms while the legs walk on. Every character that plays it shares the one file.

Make one with **Create ▸ Animation ▸ Animation Graph** in the Project panel, and give it to an Animator's **Graph** field. Selecting the file shows it in the Inspector; what is wrong with it, as a transition to a state it does not have, shows at the top.

For a character the game moves about, a [[Motion Matching|Motion Matcher]] plays its clips with no states to set up. A graph suits what is better told what to play: a door, a creature with a few moves, a character's upper body over its legs, a face.

## Parameters

Parameters are the values scripts set and transitions ask about:

- **Number**: any number, as a speed or an angle. Blend trees, state speeds and layer weights follow numbers.
- **Switch**: on or off, as being on the ground.
- **Trigger**: set once, as a jump, and unset again by the transition it starts. A trigger set while no transition takes it stays set until one does.

Each has the value it starts at. An Animator keeps the values set on it, so two guards playing one graph can walk at different speeds.

## Layers

A graph has one or more layers. Each plays one state at a time.

- **Body**: the part it poses: the full body, the upper body (the spine and all above it), the arms, one arm, or a bone and every bone under it. The first layer always poses the whole body.
- **Blending**: **Override** puts its pose in place of the layers before it; **Additive** adds how its pose differs from its state's first frame, as breathing or a flinch over any walk.
- **Weight**, from 0 to 1, or **Weight From** a number parameter, so a script can fade a layer in and out.
- **Entry**: the state it starts in.

## States

A state plays a **Clip**, or with **Blend Tree** on, a blend tree of clips:

- **1D** lays its clips along one parameter, **Parameter X**, each at its own **X**: the two either side of the parameter's value are blended, as an idle at 0, a walk at 1.5 and a run at 4 by speed.
- **2D** lays them across two, **Parameter X** and **Parameter Y**, as walks forward, back and to each side by sideways and forward speed: every clip counts by how near it is, one standing right on the value alone.

A tree's clips keep in step: each plays the same share of its length, so a walk and a run blended put their feet down together. Clips dropped from the Project panel onto a tree's state are added to it.

- **Speed**: 1 as made; **Speed From** multiplies it by a number parameter.
- **Loop**: going round, or holding the last frame.

## Transitions

A state's **Transitions**, and a layer's **From Any State**, move the layer to another state:

- **To**: the state it goes to.
- **Blend Time**: how long the old pose takes to settle into the new. Nothing pops: the pose and how it was moving ease into the new state's, as a change of clip does.
- **Exit Time**: how far through the state, from 0 to 1, it must be first; 0 for any time. A looping state is through again each time round. With an exit time and no conditions, the state goes on to the next at its end.
- **Conditions**, which must all hold: a switch or trigger **Is On** or **Is Off**, or a number **Above** or **Below** a value.

The first transition whose conditions hold is taken, those from any state first. Renaming a state or a parameter in the Inspector renames it wherever the graph names it.

## Root motion

With the Animator's **Root Motion** on, the first layer's clips move the Obj along the ground, a blend tree's by its weights.

## From scripts

```csharp
public sealed class Guard : Behaviour
{
	public AnimationGraph Moves;

	protected override void Start()
	{
		Obj.Animator!.Graph = Moves;
	}

	protected override void Update()
	{
		var animator = Obj.Animator!;
		var controller = Obj.CharacterController;
		animator.Set("Speed", controller.Velocity.Length());
		animator.Set("Grounded", controller.IsGrounded);
		if (Input.Pressed("Jump"))
		{
			animator.Trigger("Jump");
		}
		if (animator.IsIn("Landing"))
		{
			// …
		}
	}
}
```

- `Set(name, number)`, `Set(name, on)` and `Trigger(name)` set parameters; `Get(name)` and `IsOn(name)` read them.
- `State(layer)` gives the state a layer is in, the first by default: its `Name`, how far `Through` it, and how many `Seconds` in. `IsIn(state)` asks the same in short.
- `GoTo(state, layer)` sends a layer straight to a state, from its start.
- `Layers`, `States(layer)` and `Parameters` list the graph's names.

A field of type `AnimationGraph` takes a graph from the Inspector; `AnimationGraph.Load("Graphs/Guard.animgraph")` finds one by its path.

## From a terminal

`animation_graph.get` reads a graph whole as JSON, with what is wrong with it and the clips it plays, and `animation_graph.set` writes it whole. `animator.get` reads an Animator's parameters and each layer's state; `animator.set`, `animator.trigger` and `animator.go_to` set a parameter, set a trigger and send a layer to a state. In the Inspector's terms, `field.set` sets a parameter as `parameters.Speed`. See [[Driving the Editor from a Terminal]].

```
vox editor call animator.set obj=Guard parameter=Speed value=3
vox editor call animator.trigger obj=Guard parameter=Jump
```
