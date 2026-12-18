---
order: 4
---

A **2D Light** lights the sprites and tiles that are **Lit**. Add it with **Add Component ▸ 2D ▸ 2D Light**. While a level has none, everything shows its own colours.

| Light Type | What it lights |
| --- | --- |
| Global | Everything alike: a night, a cave's gloom, a day |
| Point | Round its Obj, full out to its **Inner Radius**, fading to nothing at its **Outer Radius** |
| Spot | A cone along its Obj's X, full within its **Inner Angle**, fading to nothing at its **Outer Angle** |
| Freeform | A shape of its own, fading in from its edge over **Falloff** |

A dark level is a dim blue Global light with torches over it. Lights add up.

## Normal maps

Give a sprite sheet a **Normal Map** and its sprites are shaded by which way each pixel faces: a crate's edges catch a torch on the side it stands. A light's **Height** is how far in front of the sprites it stands: low lights rake across them, high ones light them flat.

## Shadows

Give a light some **Shadow Strength**, from 0 for none to 1 for black, and **Shadow Caster 2D**s block it. A caster's outline is its own **Shape**, or with none its sprite's rectangle. **Self Shadows** shades its own sprite where its outline is turned from the light.

## From scripts

```csharp
// The easy way: a torch.
var torch = sconce.AddLight2D();
torch.Color = new Color(1f, 0.7f, 0.4f);
torch.OuterRadius = 5f;

// The full way: a night over everything, and a lamp's cone that casts shadows.
level.AddLight2D().Kind = Light2DKind.Global;
var lamp = post.AddLight2D();
lamp.Kind = Light2DKind.Spot;
lamp.OuterAngle = 70f;
lamp.Shadows = 0.8f;
crate.AddShadowCaster2D();
```
