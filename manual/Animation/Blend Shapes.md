---
order: 10
---

**Blend shapes** are other shapes a model's mesh can take, made with the model: a face's smile, a blink, a mouth shaped for a sound, a muscle bulging. An Obj wears each at a **weight**, 0 for none of it and 1 for all of it, and can wear several at once, added together. A weight a little past 0 or 1 exaggerates a shape.

## Making them

Blend shapes come in with the model. In glTF they are a mesh's morph targets, named by the mesh's `targetNames`, as most programs write them; in FBX they are its blend shape channels, by their names. A shape with no name comes in as `shape0`, `shape1` and so on.

Blend shapes move skinned meshes: a mesh bound to the model's bones, as a character's is. A mesh with shapes and no bones comes in with its shapes, but nothing moves it by them. A part wearing a shape is always skinned into posed vertices of its own, so wear shapes on the characters that need them: one wearing none costs what it did before.

A box model of cubes made from such a model can keep its shapes too: see [[Box Models#Longer horns, fatter bellies and blinks]].

## Setting them

Select the Obj: its **Model Renderer** lists each of its model's blend shapes by name, with its weight. The weights you set there are kept in the scene.

A clip can key blend shapes too, as a talking or blinking clip does. An [[Animator]] playing it has the Obj wear each shape the clip keys at the weight it keys now; a shape the clip does not key keeps the weight it has. Played by an [[Animation Graphs|Animation Graph]], a blend tree's clips' weights are mixed as their poses are, and a layer's over those under it by the layer's weight.

## In scripts

```csharp
public sealed class Blinker : Behaviour
{
	[SerializeField] private float every = 4f;
	private float left;

	protected override void Update()
	{
		left -= Time.Delta;
		if (left < -0.15f)
		{
			left = every;
		}
		Obj.Model.SetBlendShape("Blink", left < 0f ? 1f : 0f);
	}
}
```

- `Obj.Model.BlendShapes`: the names of the model's blend shapes.
- `GetBlendShape(name)` and `SetBlendShape(name, weight)`: the weight one is worn at, and a new one. Set from a script, a weight is kept in the scene too, as the Inspector's is; a clip an Animator plays that keys the same shape sets it again as it plays.

## From a terminal

`blend_shapes.get` lists an Obj's blend shapes and the weight it wears each at; `blend_shapes.set` sets one, as one step to undo (see [[Driving the Editor from a Terminal]]).
