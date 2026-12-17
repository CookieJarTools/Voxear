---
order: 5
---

**Distortion** bends the picture behind it, and parts its colours as it bends: the ring that runs out from a blast, heat shimmering over a fire, a portal turning what is behind it, the air swelling as a spell goes off. It draws no colour of its own, so it fits any look.

There are three ways to make one:

- **A Distortion on an Obj**, for a bend in the world: **Add Component ▸ Effects ▸ Distortion**, or the Hierarchy's **+ ▸ Distortion**.
- **A Particle System** whose **Blend** is **Distortion**, for many small bends: each particle bends the picture in place of drawing.
- **Post-processing**, `[post.distortion]`, for the whole screen: a lens, colour fringes, a ring, glitches. A post volume can set it for a place, and scripts can pulse it for a moment.

## A Distortion on an Obj

| Setting | What it does |
| --- | --- |
| **Shape** | **Ring**: a band at its rim, as a shockwave. **Disk**: the middle swells. **Ripple**: rings within rings. **Twist**: what is behind it turns about its middle. **Zoom**: what is behind it is drawn in and enlarged. **Haze**: a shimmer that rises |
| **Facing** | **Camera**: a round bend that always faces the camera. **Flat**: lies in the Obj's own plane, across its X and Z, as a ring on the ground |
| **Radius** | How far it reaches, in metres |
| **Strength** | How far it bends the picture. Below 0 it bends the other way |
| **Colour Split** | How far its colours part as it bends. 0 bends them together |
| **Width** | How wide a Ring's band or a Ripple's waves are, as a share of the Radius |
| **Twist** | How far it turns what is behind it, in degrees, on top of its Shape |
| **Speed** | How fast a Ripple runs out or a Haze rises |
| **Blocks** | Above 0, it bends in this many hard steps across its Radius, as of voxels |
| **Duration** | Seconds it plays for. 0 is always on |
| **Looping**, **Grow**, **Destroy When Done** | Whether it starts over, whether its Radius grows from nothing as it plays, and whether its Obj goes once it has played |

A Distortion with a Duration fades as it plays. With **Grow**, it runs out from its middle as it fades, as a shockwave does.

Distortions are drawn after the world, so whatever is in front of one is not bent: a shockwave behind a wall bends no wall. The 64 nearest the camera are drawn.

## Presets

The quick way is to play a preset where it's needed. It makes an Obj with a Distortion that cleans itself up:

```csharp
public sealed class Grenade : Behaviour
{
	[SerializeField] private float blastSize = 2f;

	public void Explode()
	{
		Distortion.Play(DistortionPreset.Shockwave, Obj.Position, blastSize);
		Distortion.Play(DistortionPreset.GroundShockwave, Obj.Position, blastSize);
		Obj.Destroy();
	}
}
```

| Preset | What it is |
| --- | --- |
| `Shockwave` | A ring running out from a blast, splitting colours |
| `GroundShockwave` | A ring running out across the ground |
| `Blast` | A sudden, short swelling of the air |
| `Ripple` | Rings within rings, moving out and fading |
| `HeatHaze` | A shimmer rising, always on: over a fire or a hot vent |
| `Portal` | What is behind it turning about its middle, always on |
| `Lens` | What is behind it drawn in and enlarged, always on |
| `BlockShockwave` | A shockwave in hard steps, for a world of blocks |

`Distortion.Play(preset, obj, offset, size)` puts it under an Obj, so it follows: heat over a torch, a portal on a gate. Both answer the Distortion they made, to change further.

The full way is the component: `Obj.AddDistortion()` or `Obj.Distortion`, with every setting above as a property.

## Particles that bend

Set a Particle System's **Blend** to **Distortion**, and its particles bend the picture behind them in place of drawing colour. It shows **Distortion**, the Shape each particle bends with, **Strength**, **Colour Split** and, for a Ring or Ripple, **Ring Width**. Each particle's size, opacity and picture still count: a smaller, fainter particle bends less, and a picture's clear parts not at all. Heat off a fire, a trail of bent air behind a fast spell, rings off a splash.

From scripts: `system.Blend = ParticleBlend.Distortion`, then `DistortionShape`, `DistortionStrength`, `DistortionSplit` and `DistortionWidth`.

## The whole screen

`[post.distortion]` bends the whole picture. Each part is off until you turn it up. On the Lighting page they are in the **Distortion** group.

| Setting | What it does |
| --- | --- |
| `fringe = 0` | Colours parted across the whole picture, along `angle` |
| `angle = 0` | Which way `fringe` parts colours, in degrees |
| `lens = 0` | Bends the picture as a lens: above 0 it bulges out from the middle, below 0 it draws in |
| `split = 1` | How far colours part wherever the picture bends: the lens, the pulse, glitches and Distortions in the world |
| `colours = "rgb"` | `"rgb"` parts red, green and blue; `"spectrum"` spreads the colours of a rainbow, softer, for a few more reads |
| `glitch = 0` | How much the picture tears into shifted pieces, from 0 to 1 |
| `glitch_speed = 12`, `glitch_size = 0.04` | How many times a second the glitch changes, and how tall its pieces are, as a share of the screen |
| `glitch_shape = "bands"` | `"bands"` tears it across; `"blocks"` into squares |
| `pulse = 0`, `pulse_radius = 0.5`, `pulse_width = 0.15` | A ring round the middle of the screen: how hard it bends, how far out it is and how wide, as shares of the screen's height |
| `blocks = 0` | Above 0, every bend steps in blocks this many across the screen's height |
| `local = 1` | How much Distortions in the world and distorting particles bend. 0 leaves them out |
| `tint = [0.6, 0.85, 1.0]`, `tint_amount = 0` | A colour laid over where the picture bends, and how much |

### A pulse for a moment

`Distortion.Pulse(pulse, strength)` lays a screen-wide bend over the view for a moment, on top of the level's settings:

```csharp
public sealed class Health : Behaviour
{
	public void Hurt(float damage)
	{
		var pulse = damage > 30f ? ScreenPulse.Damage : ScreenPulse.Hit;
		Distortion.Pulse(pulse, damage / 30f);
	}
}
```

| Pulse | What it is |
| --- | --- |
| `Hit` | The picture jolts in from its edges, colours split |
| `Damage` | The edges split red and bend, slower |
| `Shockwave` | A ring runs out from the middle of the screen |
| `Glitch` | The picture tears into shifted bands |

For a bend that lasts, change the settings: `Post.Change(post => post.Distortion.Lens = 0.2f)`, and put them back with `Post.Reset()`. A post volume can set `[post.distortion]` for a place, blending in as the camera enters, as with any other post setting.

## From the command line

`vox editor call distortion.play preset=shockwave at=[0,1,0] size=2` plays a preset where you say, and `vox editor call distortion.pulse pulse=hit strength=0.5` pulses the screen. The settings of a Distortion and of `[post.distortion]` are set as any other component's and post-processing's are.

## What it costs

Nothing while there is no Distortion, distorting particle or screen-wide bend. A screen-wide bend makes the last step of drawing read the picture three times in place of once, or seven times with `"spectrum"`. Distortions in the world draw into a picture of their own the size of the screen, at about as much as drawing as many particles.
