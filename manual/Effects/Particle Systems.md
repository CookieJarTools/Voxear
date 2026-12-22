---
order: 1
---

A **Particle System** sends out particles from its Obj: small soft dots that fly, fall, grow and fade. Many together make sparks, smoke, spray, dust or magic. Make one with the Hierarchy's **+ ▸ Particle System**, or add one to any Obj with **Add Component ▸ Effects ▸ Particle System**. It starts playing straight away, in the Scene view too, so you see each change as you make it.

## Effects

The quickest way to something good is the component's **Effect**: pick one and the Particle System plays it in place of its own settings. An effect is several emitters played together, so an explosion is its flash, its fireball, its smoke, its sparks and the debris it throws, all from one Obj.

Every project has these starters:

| Starter | What it is |
| --- | --- |
| Fire | Flames, the smoke they leave downwind, and embers |
| Smoke | A column of smoke that drifts with the wind |
| Sparks | A stream of sparks with tails, that bounce where they land |
| Dust | Dust hanging over a patch of ground |
| Rain, Snow | Falling from a box 14 metres across at the Obj, so put it overhead |
| Blood | A spurt that lands and stays a moment |
| Muzzle Flash | A flash, sparks and a wisp of smoke, once |
| Explosion | Flash, fireball, smoke, sparks, tumbling debris and a shockwave, once |
| Magic | Glowing motes that draw threads of light, round a pulsing light |
| Mud | Clods and spatter thrown up, once |
| Clippings | Bits of grass blades tossed up and fluttering down, once |
| Fireball | A vehicle or a fuel tank going up, [lit from six sides](#six-way-lighting): a first pop, then a white-hot fireball that breaks into curls of fire and is black smoke within a second, throwing sparks, torn panels and trails of smoke, once |
| Grenade | A hard flash, a small tight fireball gone in a second, sparks, chips and a puff of grey smoke, once |
| Ground Blast | A shell striking the ground: hardly any fire, but a fan of sparks, earth thrown up and dust that hangs and rolls out, once |
| Smoke Cloud | A column of billowing smoke lit from six sides |
| Bonfire | Upright tongues of flame that glow by their temperature, with smoke rising over them and embers |

In a game an effect that plays once plays once each time it starts: `Play()` starts it over. To play one where something happens, with no Obj set up for it, see [Playing an effect at a place](#playing-an-effect-at-a-place).

### Making your own effect

Choose **Look ▸ Particle Effect…** in the Project panel and pick the starter to begin from. That makes a `.particles` file, a copy that's yours to change, and it shows in every Particle System's Effect list.

Double-click the file to open the effect on its own, in place of the level, as a prefab opens:

- **Each emitter is an Obj** with a Particle System. Select one and the Inspector shows its settings, everything on this page.
- **Add an emitter** with the Hierarchy's **+ ▸ Particle System**, take one out by deleting its Obj, and rename an Obj to rename its emitter. Emitters draw in the Hierarchy's order, the last on top.
- **Save** (Ctrl+S) writes the effect, and every Particle System playing it takes up the change.
- **Back**, on the bar over the Scene view, returns to the level.

Only the Particle Systems are the effect: where an emitter's Obj stands isn't kept, nor anything else you put on it.

### Sub-emitters

An emitter of an effect can send out another of the same effect where its own particles are born, die or strike something: a firework's burst where each rocket dies, a puff of dust where each clod lands, a thread of smoke behind each spark. Open the effect and set the emitter's **Sub Emitter**:

| Setting | What it does |
| --- | --- |
| Sub Emitter | When: **Birth** as each particle is sent out, **Death** as it dies, or **Hit** each time it strikes something, as its Collision says. Off sends nothing |
| Sends Out | Which of the effect's other emitters, by its name |
| Count | How many it sends out each time, up to 64 |
| Inherit Speed | How much of the particle's speed they take on, from 0 to 1 |

The emitter it sends out sends out nothing of its own: its Rate and Burst don't count, only its shape, speed and the rest, from wherever the particle was. It may send out another in turn. The effect makes room for as many as its feeders could have out at once; past 4,096 events a frame among every effect, the rest send nothing. Sub-emitters are simulated (see [Simulated systems](#simulated-systems)) and only work in an effect.

### Values an effect shows

An effect can show some of its emitters' settings on the Particle System that plays it, to set there without making another effect: the same fire, burning low and blue. On an emitter, tick **Show Rate**, **Show Color** and the rest, from Rate, Burst, Lifetime, Speed, Size, Color, Intensity, Gravity and Light. A Particle System playing the effect then shows each under its emitter's name, as the effect has it until you change it. Setting one back to what the effect has makes it follow the effect again. A system sets at most eight.

## Watching particles play

While a Particle System is selected, or an effect is open, a strip at the foot of the Scene view plays it:

- **Pause** and **Play** hold the particles still and let them go.
- **Restart** plays from the start.
- The **speed** button goes round 1×, 0.5×, 0.25×, 0.1× and 2×, for watching a fast effect slowly.
- Drag the **scrubber** to hold the effect at a time. Particles the wind or a collision moved are shown where their age alone has them while you scrub.

An effect that plays once, as an explosion does, plays over again when it ends, until you pause it. Only the editor's view of the level is paused or slowed: a game plays particles at full speed.

With Effect set to None, the Particle System uses its own settings, the rest of this page.

## How particles are sent out

Each round lasts its **Duration**, and starts its **Delay** after the system does. While it runs, the system sends out **Rate** particles a second, and a **Burst** of them all at once as it starts. With **Looping** on it starts over when the round ends; with it off, it sends out no more after one round, and the last particles live out their lives.

Each particle sets out from the system's **Shape**:

| Shape | Where from, and which way |
| --- | --- |
| Point | The Obj's middle, every way |
| Sphere | Inside a ball of its **Radius**, outwards |
| Cone | A disc of its **Radius**, up the Obj's green arrow (Y), spreading out to its **Angle** |
| Box | Inside a box of its **Box Size**, up the Obj's Y |

Turn the Obj to aim a Cone or a Box. Particles move with their Obj, so a torch's flame stays on the torch as it's carried. Set **Space** to World to leave them behind instead (see below).

**Emit Room** is room for particles a script sends out at a place, on top of the system's own (see [Sending particles out at a place](#sending-particles-out-at-a-place)): as many as may be out at once.

## How each particle lives

Settings with two numbers are a range: each particle picks somewhere between them, so no two are quite alike.

- **Lifetime**: how many seconds it lives.
- **Speed**: how fast it sets out, in metres a second.
- **Size**, and **End Size**: how wide it is as it starts, in metres, and how much that grows or shrinks by the time it dies.
- **Colour** and **Opacity**, and **End Colour** and **End Opacity**: it fades from one to the other as it ages. An End Opacity of 0 fades it out.
- **Gravity**: 1 falls as anything does, 0 floats, and below 0 rises, as smoke and steam do.
- **Drag**: how quickly the air slows it. Sparks need little; smoke and dust need more.
- **Spin**: how fast it turns, in degrees a second.

## Changing over a particle's life

Four settings change a particle as it ages, from when it sets out (the left of the graph) to when it dies (the right):

- **Size Over Life**: how wide it is, times its Size.
- **Opacity Over Life**: how opaque it is, times its Opacity.
- **Speed Over Life**: how fast it flies, times the speed it set out at. Start high and fall to 0 for a puff that bursts out and hangs.
- **Colour Over Life**: its colour, from one colour to the next.

Each is empty to start with, and does nothing until you give it keys. Then it takes the place of the End Size, End Opacity or End Colour.

- **Curve:** press on the graph to add a key there. Drag a key to move it, and drag it off the graph and let go to take it out.
- **Gradient:** press on the strip to add a colour, drag its marker to move it, and type its red, green and blue under the strip.

## Wind, turbulence and space

These settings let the air and the world take hold of particles once they're out:

- **Space**: **Local** particles move and turn with their Obj. **World** particles stay where they are once sent out, so a moving Obj leaves a trail of them: the smoke behind a torch, the dust behind a wheel.
- **Wind**: how much of the level's wind they pick up. At 0 they ignore it, and at 1 they're carried along at its speed, as smoke is. Sparks and debris want a little, smoke and dust a lot. The wind is the level's Wind Zone (see [[Wind]]): the same gusts that bend the grass take the smoke over it.
- **Turbulence**: how fast swirls in the air stir them about, in metres a second. A little makes smoke curl and embers wander. **Turbulence Size** is how wide those swirls are, in metres: small for a candle, large for a bonfire.

## Collision

Set **Collision** and particles land on what they meet, rather than passing through it: sparks bounce down steps, rain stops at the ground, debris piles against a wall. There are three ways of meeting things, from the cheapest:

- **Depth**: what's in front of the camera, by what the main camera sees.
- **Ground**: the ground and the colliders on it, in view or not. That's heightmap Terrains, the blocks of a world of blocks within 32 blocks of the camera, and the 64 Box, Sphere and Capsule colliders nearest the systems that meet the ground. A shell case that falls behind the player still lands.
- **Rays**: everything drawn, in view or not, meshes and all, by a ray along each particle's way each frame. The dearest: 65,536 particles a frame among every system that uses it, and the rest meet nothing that frame.

- **Bounce**: how much of its speed into a surface a particle keeps, away from it. 0 stops dead, and 1 bounces as fast as it came.
- **Friction**: how much of its speed along the surface it loses each time it lands. 0 slides on, and 1 stops where it lands.
- **Life Lost**: how much of the life it has left it loses each time it strikes something. 1 and it dies there, as a raindrop does.
- **Hit Events**: scripts hear of each strike, for a hiss where a spark lands or a clink where a shell case does. See [Hearing of hits](#hearing-of-hits).

**Sheltered** keeps a system's particles out from under roofs, with or without Collision: a particle under anything that would keep rain off, a roof of blocks, a tree or a collider that does not move, is not drawn, so rain and snow end on the roof and never fall indoors. It goes by what is over the fifty metres round the camera, where that is known. The weather's own rain and snow are sheltered.

Depth collision reads what the main camera sees, which costs next to nothing. The price is that particles only meet what's in view: one that falls behind a wall, or off the edge of the screen, meets nothing there. That suits sparks, rain and debris in front of the player. Ground collision costs a little more for each particle and works out of view, but a mesh's collider isn't among what it meets, nor anything without a collider: for those, use Rays. Particles are for looks: nothing they hit feels it, so anything that must hurt or push is a physics body with a Particle System on it.

## Forces

**Forces** is how much [[Force Fields]], blasts and whoever passes through move a system's particles: 0 not at all, 1 in full. Dust and smoke want 1, so an explosion throws them and a runner parts them; heavy debris wants less.

## Trails

**Trails** is what a system's particles leave behind them.

| Trails | What is drawn |
| --- | --- |
| Off | Only the particles |
| Particles | Each particle with a tail along the way it has come, narrowing and fading to its end |
| Ribbon | One ribbon through all the particles, in the order they were sent out, and not the particles themselves |

A tail is for sparks, embers and shooting stars. Unlike **Stretch** it follows the path the particle really took, so it bends round a bounce and curls in turbulence. **Trail Time** is how long it is, in seconds of the particle's way: a spark going 6 metres a second with a Trail Time of 0.1 has a tail 60 centimetres long.

A ribbon is for the streak behind a spell, a blade or a rocket. Put the system on the Obj that moves, set its **Space** to **World** so its particles stay behind, its **Shape** to **Point** so they start in a line, and its **Speed** to 0. The ribbon then runs from the Obj back through every particle still alive, so its **Lifetime** is how long the streak lasts, and its colour and size over life are how it fades and narrows along its length. Raise the **Rate** if a fast turn shows corners: 30 to 60 a second suits most.

**Trail Width** is how wide a tail or the ribbon is, against the particles: 1 as wide as they are.

A ribbon can lay the system's **Texture** along itself with **Ribbon Picture**: **Stretch** draws the picture once along the whole ribbon, from the Obj to its oldest end, moving with the particles as they age, for a comet's tail or a sword's swing; **Tile** draws it once between each particle and the next, for a chain or a bolt's links. The picture's left to right runs along the ribbon and its top to bottom across, so draw it lying on its side. From a script, `system.RibbonPicture`.

Trails are coloured and lit as their particles are, and otherwise drawn soft-edged without the Texture. A particle with a tail takes the room of six in the [budget](#the-particle-budget). A ribbon takes no more than its particles.

## Particle graphs

When the settings can't do what you want, a **particle graph** can: a VoxShade graph (see [[VoxShade]]) that moves and draws the particles, where the settings leave off. Make one with **New Shader… > Particle Graph**, and pick it in the system's **Graph** row.

A particle graph has three outputs, each optional:

- **Update Output** runs for every particle at each step of the simulation. Its **Force** pushes the particle, in metres a second each second; its **Velocity** sets how fast and which way it goes after that. Wind, turbulence, Force Fields and gravity move it first, and Drag and collision still apply after.
- **Look Output** runs where each particle is drawn. Its **Color**, **Alpha** and **Size** take the place of what the system's colour and size over life give.
- **Spawn Output** runs once for each particle as it's sent out. Its **Position** says where the particle starts, in the world, and its **Velocity** how fast and which way it sets off. Its **Position** and **Velocity** inputs are where the system's shape starts it and how fast its speed sends it, so a graph can add to them, or start particles in a shape of its own: a spiral, a word, the points of a star.

An output's input left empty keeps what the settings give. The graph's nodes read the particle's **Age**, its **Life** lived from 0 to 1, a **Seed** of its own from 0 to 1, its **Velocity** and **Position**, the **Object Position** of the system's Obj, **Time**, and in the Update **Delta Time**, in the Look the **Particle Color** and **Particle Size** the settings give. As it's sent out a particle has no Age or Life yet.

A graph with an Update or a Spawn has its system simulated; one with only a Look leaves it worked out from its age.

### A graph's values on each system

A graph's numbers, vectors and colours are each system's to set: they're listed under the system's **Graph** row, named as the graph names them, each starting as the graph has it. One swirl graph can pull one fire hard and another gently. Set one back to the graph's value and it follows the graph again when you change it there. The first eight of a graph's properties, pictures aside, are set this way; any after them are worked in as the graph has them.

```csharp
// The graph's first value, the swirl, harder on this fire; its second, a colour, blue.
fire.SetGraphValue(0, 6f);
fire.SetGraphValue(1, new Color(0.3f, 0.5f, 1f));
fire.ResetGraphValue(0);
```

A value is named by its place among the graph's values, from 0, in the order the Inspector lists them. `vox editor call field.set` sets them by their rows, `graph_` and the property's name, such as `graph_swirl`.
 It can read up to three pictures, each named on its picture property's **Picture** row, for colours or patterns along a particle's life. The Look draws flat particles; meshes and trails are drawn as the settings say.

From a script, `system.Graph` takes a `ParticleGraph` field picked in the Inspector, and `ParticleGraph.None` takes it off. `system.Texture` takes a built-in texture such as `ParticleTexture.Puff`, or one of the project's pictures with `ParticleTexture.Of`, with its `Tiles`, `Animate`, `MotionVectors`, `MotionMap`, `MotionStrength` and `Upright`; `system.Mesh` a built-in mesh such as `ParticleMesh.Chunk`, or a model's with `ParticleMesh.Of`, with its `CastShadows` and `MeshLodBias`.

A graph's cost is small: 300,000 particles stepped with the starter's swirl and drawn take 0.85 ms a frame on a mid-range graphics card, against 0.77 ms moved by their settings alone.

## Simulated systems

A system using none of these settings works out where each particle is from its age alone. Nothing is kept from frame to frame, and it costs almost nothing.

Once a system uses any of them, its particles are **simulated**: kept on the graphics card and moved a step each frame. The **Simulated** row at the bottom of the component says which settings have made it so, or No. You don't choose between the two, and a simulated system looks the same as one that isn't until something moves it.

Simulated systems are still cheap. A million particles are stepped in about a fifth of a millisecond on a mid-range graphics card. A system whose last particle has died costs nothing until it plays again.

## The particle budget

Every simulated system has room for as many particles as it can have out at once: its Rate times its longest Lifetime, plus its Burst. Particles with tails take six times as much. **Project Settings ▸ Quality ▸ Most particles** is the most room all of them may have between them, a million particles to begin with. A system there's no room for isn't drawn, and the Console says so once. In `voxear.toml` the budget is `particles` under `[quality]`. Each particle takes 36 bytes of graphics memory, so the full million is 36 MB, taken only as systems need it.

The stats overlay (**F1** in a game) and the Profiler show **Particles**: how many are alive, of the budget. The Profiler's GPU list has **Particle simulation** and **Particles**, the time spent stepping and drawing them, with **Particle meshes** and **Particles (half size)** beside them when a level has those.

## Fast particles and TAA

TAA smooths edges by mixing each frame with the ones before it, following how things moved. Flat particles don't tell it how they moved, so on their own a fast spark would fade to a faint dot, or leave a smear of where it was. Voxear marks where flat particles cross the screen fast each frame, and TAA keeps less of the earlier frames there, so sparks and tracers stay sharp. There's nothing to set: it's on whenever TAA is.

## Off screen and far off

A system no camera can see isn't drawn, and a system past its **Max Distance** from the camera isn't drawn either. Each system works out how far its particles can get from its Obj, from its shape, speed, lifetime, gravity, wind and size, and counts as seen while any of that is in view. A World system's particles may be left anywhere its Obj has been, so only its Max Distance hides it.

What a simulated system does while it's unseen or too far is its **Off Screen** setting:

| Off Screen | While unseen |
| --- | --- |
| Auto | A looping system sleeps; one that plays once keeps going, so an explosion behind you has played out when you turn round |
| Sleep | Its particles stop still and it sends out none; seen again, it carries on from where it was |
| Keep Going | It keeps going as if seen |

A system that sleeps isn't stepped at all while it does. On a mid-range graphics card, forty unseen systems of 5,000 particles each take 0.06 ms a frame kept going, and nothing asleep.

**LOD Distance** thins a far simulated system: past it, the system sends out fewer, a quarter of them at four times as far and no fewer than that. Its particles look the same, just fewer, which is hard to tell at that distance. A system worked out from its age is drawn whole however far it is.

From a script, `system.OffScreen = ParticleOffScreen.Sleep`, `system.LodDistance` and `system.MaxDistance` set the same.

### The particle debugger

The **Profiler**'s details list each simulated system under the counts, the most particles first: its Obj, and its emitter's number in an effect; how many particles it has alive against its room in the pool, as a bar; whether it's **Stepped**, **Thinned** far off, **Still** with nothing out, **Asleep**, or has **No Room** in the budget; and how far it is from the camera. `vox editor call particles.report` gives the same list.

## How particles look

- **Blend**: **Alpha** particles cover what's behind them, as smoke and dust do. **Additive** particles add their light to it, as sparks, fire and magic do, and never darken anything. **Distortion** particles draw no colour: they bend the picture behind them, as heat and shockwaves do (see [[Distortion]]). Alpha particles are drawn the farthest first, so the nearest covers the rest, for systems of up to 2,048 particles.
- **Any Order**: for Alpha particles, blends them in any order rather than the farthest first: right however many there are, and where systems with Any Order cross. A near puff over far ones looks a little softer. Turn it on for big smoke, or for clouds of smoke from several systems that pass through each other.
- **Intensity**: how much brighter than their colour they glow. Sparks and fire want 2 or more, so they glow and bloom.
- **Lit**: lit by the sun, the sky and lamps, as smoke is. Turn it off for particles that make their own light, such as sparks. A lit **Puff** is lit from six sides: each puff is brighter toward the sun or a lamp and darker away from it, so smoke has shape, and lets light from behind through its thin edges.
- **Softness**: how far before the ground or a wall they fade out, in metres, rather than cutting a hard line where they meet it.
- **Texture**: what each particle is drawn with. **Dot** is a soft round dot. **Puff**, **Flame**, **Ring**, **Flare** and **Shard** are built in, most of them four different shapes so no two particles need look alike, and white, so they take the particle's colour. **Fireball**, **Billow** and **Blaze** are flipbooks lit from six sides (see [Six-way lighting](#six-way-lighting)). Or pick one of the project's pictures.
- **Tiles**: for a picture of your own that holds several, as a flipbook does: how many across and down. Each particle is drawn with one of them.
- **Animate**: each particle plays through its texture's pictures over its life, rather than keeping one. Each picture fades into the next, so a few play smoothly.
- **Motion Vectors**: playing through a flipbook, each picture's pixels also move along their way as it fades into the next, so a ball of fire swells rather than showing two sizes at once. The built-in flipbooks have their own. A picture of your own has them worked out from its pictures the first time it plays, or takes a **Motion Map** you made: a picture laid out as the flipbook is, red how far each pixel moves across before the next picture and green how far down, 128 for none and 0 and 255 a quarter of the picture each way, read as it is rather than as colours. **Motion Strength** moves them further or less: 1 as far as they say.
- **Upright**: each particle's picture starts the right way up and turns only by its **Spin**, rather than at a turn of its own. Turn it on for flames and anything else whose picture has an up.
- **Fog Volume**: the particles thicken the fog round them, in its colour mixed with theirs, rather than being drawn as pictures. They are lit as the fog is, so the sun's shafts cut through them and lamps glow in them. Use it for mist, dust and smoke that lingers. It needs the fog's **Volumetric** on (see [[Post-Processing]]); without it the particles are drawn as usual. Alpha particles with no trails only. From a script, `system.FogVolume`.
- **Light Map**: for a picture of your own, a second picture that lights it from six sides and holds its temperature. See [Six-way lighting](#six-way-lighting).
- **Shadow Density**: how dark a shadow its particles cast in the sun, as a share of how much they cover. 0, the default, casts none; 1 is as dark as they look. Give thick smoke and dust a little, so the ground darkens under them. Particles drawn as meshes have **Cast Shadows** instead.
- **Light**: how bright a light the system casts on what's round it, as a Point Light's Intensity, in the colour its particles start with. A stream's flickers, as a fire does. A burst's flashes and fades as its particles die, as an explosion's does. **Light Range** is how far it reaches, in metres. The 16 nearest the camera shine.
- **Stretch**: draws each particle longer along the way it's going, in metres for each metre a second: sparks and rain become streaks. A stretched particle doesn't spin.
- **Mesh**: draws each particle as a mesh in place of a flat picture. See [Mesh particles](#mesh-particles).
- Particles sit in the scene's fog and haze as far off as they are: near ones show clearly, far ones fade into the mist.
- Soft particles that are large on screen, such as smoke you stand next to, are drawn at half size and laid over the picture. They look the same and cost about a third as much, which is what keeps thick smoke cheap. There's nothing to set: a system with a **Softness** above 0 goes that way once its particles are wide enough for how far off it is.
- **Seed**: two systems that are alike but for their Seed send out different particles.

## Six-way lighting

A flat picture of smoke is lit the same all over, so it looks pasted on. A flipbook lit from six sides carries, for every pixel of every frame, how bright the smoke there shows lit from the right, the left, above, below, in front and behind. As it's drawn, each of the six is lit by the light that comes from that side: the sun, the sky, every lamp, spot and area light that reaches it, the light an effect casts, each with its shadows. So the side of an explosion toward the sun is bright and the far side dark, a lamp beside a smoke column lights the near side of each puff in its colour, and a light that moves round it lights each side in turn. Thin edges glow when the light is behind them. Each corner of a particle works out its own light, so a lamp lights the near side of a puff ten metres across more than its far side.

### The easy way

Pick **Fireball**, **Smoke Cloud** or **Bonfire** as a Particle System's **Effect**, or play one from a script with `Particles.Play(ParticleEffect.Fireball, at)`. Or give a system of your own one of the built-in flipbooks as its **Texture**, turn on **Animate** and **Lit**, and it's lit from six sides:

| Texture | What it is |
| --- | --- |
| Fireball | A fireball that bursts out all at once, goes to soot in patches with curls of fire between, and leaves smoke, glowing by its temperature: 64 frames, played once over each particle's life |
| Billow | A puff of smoke that swells, billows and thins away: 64 frames |
| Blaze | Tongues of flame licking up from a bed, glowing by their temperature, with no smoke of their own: 64 frames that loop. Draw it **Upright**, and for flames that are all glow, black, **Additive** and not **Lit**, as the Bonfire does |

The built-in flipbooks are baked by the engine as it starts, in the background, from the same simulation as [your own](#baking-your-own-flipbooks). They're 64 pixels a frame, which is plenty for effects seen from a few metres off. Bake your own at 128 or more for effects seen close up.

### Settings

- **Lit** turns lighting on, and with it six-way lighting for a texture that has maps.
- **Six-Way Lighting**: whether those maps light it. Off, each particle is lit as a ball is, the same all over. It shows for a lit texture with maps: the Puff, the flipbooks, or a picture with a Light Map.
- **Emission**: how bright the fire in a flipbook glows. The flipbook's second picture keeps a temperature for each pixel, from cold to the hottest it burns, and this is how bright the hottest is. 0 has no glow. Fire glows even with Lit off, and its glow isn't tinted by the particle's colour, so a dark-grey Color makes sooty smoke round bright fire.
- **Emission Ramp**: the colour each temperature glows, from cold on the left to hot on the right. With no keys it's the fire ramp: black, dark red embers, orange flame and a yellow-white core. A blue ramp makes gas burning; green, a magic fire.
- **Color** tints the light the smoke takes, so grey smoke stays grey under a white sun and takes on a lamp's colour beside it. **Softness** fades each particle out before the ground or a wall, as it does for any particle.

The fire's glow is light of its own: it doesn't light what's round it. Give the system a **Light** for that, which flashes with an explosion and flickers with a fire.

### Pictures of your own

A six-way flipbook is two pictures of the same frames, laid out alike: left to right, then top to bottom.

| Picture | Red | Green | Blue | Alpha |
| --- | --- | --- | --- | --- |
| **Texture** | lit from the right | lit from above | lit from behind | opacity |
| **Light Map** | lit from the left | lit from below | lit from in front | temperature |

Each light value is how bright the smoke there shows lit from that side alone, as a white wall facing the light shows full brightness. In front is the camera's side; behind is the far side, so its light shows through thin edges. The light values are written as colours are, in sRGB; the temperature is linear, from 0, cold, to 1, the hottest. This is the layout most smoke simulation tools write for six-way lighting, so a flipbook baked in one comes in as it is.

Pick the first as the system's **Texture** and the second as its **Light Map**, set **Tiles** to how many frames there are across and down, and turn on **Animate** to play through them over each particle's life. A flipbook with no fire leaves the Light Map's alpha at 0.

### Baking your own flipbooks

The engine bakes six-way flipbooks of its own from a small simulation: balls of hot gas flung out, slowed by the air, rising, swelling and cooling, their edges eaten into and folded by swirls. Then each frame is lit from each of the six sides through the smoke in front of it, with some light scattered round. Nothing is taken from anyone else's art, so what you bake is yours to ship.

From a terminal, with the editor open on the project:

```bash
vox editor call particles.bake_flipbook '{ "kind": "explosion", "path": "Effects/Blast.png", "obj": "<scene>:<id>" }'
```

That writes `Effects/Blast.png` and `Effects/Blast Light Map.png` and, with an `obj`, gives them to its Particle System as one step to undo. **kind** is `explosion`, played once over a particle's life; `smoke`, a puff that swells and thins away; or `fire`, a loop. The rest change the bake: **tiles** (8 by 8), **frame_size** (128 pixels), **grid** (how many cells a side the simulation has, 96: more is sharper and slower), **seed** (another of the kind), **density**, **detail** (how much the swirls fold it), **heat** (how hot it burns) and **billows** (how many balls of gas). An 8 by 8 explosion at 128 pixels takes a few seconds. An AI assistant reaches the same call through `vox mcp`.

### What it costs

The light from each side is worked out at each particle's corners, so the sun, lamps and shadows cost no more than lighting a particle as a ball. What costs more is the pixels: each reads a second picture, and blends both from frame to frame. So it costs by how much of the screen the particles cover, not how many there are.

On an RTX 3070 at 1280 by 720, about 1,200 smoke particles two to three metres across, covering the middle of the screen, took 0.30 ms to draw lit as a ball, 0.55 ms lit from six sides and 0.63 ms glowing as well. The whole **Six-Way Lighting** level's particles take under 0.04 ms. Where smoke fills the screen and the light from each side doesn't matter, turn **Six-Way Lighting** off.

## Mesh particles

**Mesh** draws each particle as a solid shape that tumbles through the air: rubble from an explosion, clods of earth, shell cases, splinters. Pick a built-in one or one of the project's models.

| Mesh | What it is |
| --- | --- |
| Cube | A box |
| Ball | A ball |
| Chunk | A lump with flat faces, no two sides alike |
| Rod | A short rod, three and a half times as long as it is wide |
| Plate | A torn sheet, bent, with ragged corners: a vehicle's panels, armour, roofing |

- **Size** is how wide each one is across its furthest corners, in metres, whatever size the model was made.
- **Spin** is how fast each tumbles, in degrees a second, round an axis of its own. At 0 each keeps the turn it started with. A [simulated](#simulated-systems) one tumbles as fast as it is going, at its full Spin above a metre a second, so one that has landed lies still.
- **Color** tints the mesh's own material. A built-in mesh is plain white, so it takes the colour as it is. A model keeps its own colours, roughness and metal under the tint.
- **Lit** particles are lit as any surface is, by the sun, the sky and lamps. Unlit ones show their colour as it is, for things that glow.
- As a mesh particle fades it thins out pixel by pixel rather than turning clear, so fade it only over the last tenth of its life or so.

- **Cast Shadows**: whether they cast the sun's shadows. On unless you turn it off; turn it off for many small bits nobody would see the shadows of.
- **Mesh LOD Bias**: far off, a system draws a simpler LOD of its mesh, as soon as the difference would be under a pixel. 2 takes the simpler ones twice as soon, 0 always draws the whole mesh.

A model's first mesh is used, so keep models for particles simple: a few dozen triangles each is plenty for debris. Mesh particles hide one another and the flat particles behind them, as solid things do, and anti-aliasing and motion blur follow them as they fly. They cast the sun's shadows, not lamps'.

Give them **Collision** with a little **Bounce** and plenty of **Friction** and they land and come to rest.

## Playing an effect at a place

Most effects in a game aren't standing in a level: they happen where something lands, hits or fires. `Particles.Play` plays one there.

```csharp
public ParticleEffect Impact;

// An explosion where the shell lands.
Particles.Play(ParticleEffect.Explosion, shell.WorldPosition);

// Dust and sparks thrown out from the surface a shot hit.
Particles.Play(Impact, hit.Point, hit.Normal);

// A flash that stays on the muzzle as the gun moves.
Particles.Play(ParticleEffect.MuzzleFlash, muzzle);
```

- **The effect** is a `ParticleEffect`: a starter, as `ParticleEffect.Explosion`, or one of the project's. A `ParticleEffect` field on a behaviour is picked in the Inspector from the same list a Particle System's Effect shows.
- **The place** is a point in the world, and with a third value either the way its up points or a full rotation. Give it an Obj instead and the effect plays on the Obj and goes where it goes.
- **Nothing to clear up.** Each play gets an Obj of its own, named for the effect, which is gone once the last of its particles has died. An effect that goes on for good, such as Fire, stays until you stop it, then goes the same way.
- **What comes back** is the new Obj's Particle System. Keep it to `Stop()` the effect early or to move its Obj. Most of the time there's no need to keep it.
- **Each play is different.** Two explosions side by side don't send out the same sparks. Give two plays the same `seed` and they do, which is how every player's machine shows the same explosion in a game on a network: send the seed with the message that says where it went off.

`samples/Effects` plays its explosions, muzzle flashes and mud this way, from `Scripts/EffectRepeater.cs`.

A play can also set the values its effect shows (see [Values an effect shows](#values-an-effect-shows)), from the first frame:

```csharp
// The same fire, burning low and blue, where the torch is dropped.
Particles.Play(Torch, torch.WorldPosition,
    ParticleSetting.Of(0, ParticleValue.Rate, 10f),
    ParticleSetting.Of(0, ParticleValue.Color, new Color(0.3f, 0.5f, 1f)));
```

### Sending particles out at a place

A system that's already playing can send out a burst anywhere, whenever something happens: one dust system for every footstep in a level, rather than an Obj each. `Emit` sends them out at once, on top of what the system sends out itself. Each sets out from the system's shape round the place, with its own speed, plus any speed you give.

```csharp
public ParticleSystem Dust;

void OnFootstep(Vector3 foot)
{
    Dust.Emit(12, foot);
}

// Sparks thrown off a grinding wheel, along its edge.
sparks.Emit(5, edge, edgeVelocity);

// From the second emitter of the effect a system plays.
blast.Emit(1, 30, point, Vector3.Zero);
```

- The system needs **Emit Room**, as many as may be out at once. A system with none is given room for twice as many the first time, which starts its particles over once: set Emit Room on it beforehand to keep them.
- A system with Emit Room is simulated, so it has World Space, collision and the rest.
- At most 4,096 particles a frame are sent out this way, among every system.

`vox editor call particles.emit` and `particles.play` do the same from a terminal.

## From scripts

`Obj.Particles` is the Obj's Particle System, and `Obj.AddParticles()` gives an Obj one. Every setting above can be read and changed but the Texture, Mesh and Graph, which are picked in the Inspector. `Effect` is the effect it plays in place of its own settings: setting it plays that effect from its start, and `ParticleEffect.None` goes back to its own. `Play()` starts it over from the start of a round, with its burst, and `Stop()` sends out no more particles while those already out live on. `IsSimulated` says whether its settings have it simulated. `Particles.Push` sets off a blast that throws the particles of every system that takes forces (see [[Force Fields]]).

```csharp
// A burst of sparks where the hammer lands.
var sparks = hit.Obj.AddParticles();
sparks.Looping = false;
sparks.Rate = 0f;
sparks.Burst = 40;
sparks.Speed = new Vector2(2f, 5f);
sparks.Gravity = 1f;
sparks.Blend = ParticleBlend.Additive;
sparks.Lit = false;
sparks.Intensity = 3f;
sparks.Play();

// Smoke that drifts off downwind, curling, and stays behind as its Obj moves.
var smoke = chimney.AddParticles();
smoke.Space = ParticleSpace.World;
smoke.Wind = 1f;
smoke.Turbulence = 0.6f;
smoke.TurbulenceSize = 2f;
```

A behaviour can also have a `ParticleSystem` field, picked in the Inspector, to reach another Obj's system.

A system playing an effect sets the values its effect shows with `SetValue`, by the emitter's place in the effect from 0, reads them with `GetValue`, and sets one back to the effect's own with `ResetValue`. `Shows` says whether the effect shows a value. An emitter's own `SubEmitter`, `IsShown` and `SetShown` are what the effect's Inspector sets.

```csharp
// The same fire, burning low and blue.
var fire = hearth.Particles;
fire.SetValue(0, ParticleValue.Rate, 10f);
fire.SetValue(0, ParticleValue.Color, new Color(0.3f, 0.5f, 1f));
fire.SetValue(0, ParticleValue.Lifetime, new Vector2(0.5f, 0.8f));
```

### Curves and gradients

`SizeCurve`, `OpacityCurve` and `SpeedCurve` are a `Curve` each, and `ColorGradient` is a `Gradient`, as the Inspector edits them. A curve is up to eight keys of where, from 0 at a particle's birth to 1 at its death, and what. A gradient's keys are where and which colour. Set one with no keys, `Curve.None`, to go back to the plain settings.

```csharp
var smoke = chimney.Particles;
// Puffs up fast, then thins out.
smoke.SizeCurve = new Curve((0f, 0.4f), (0.15f, 1f), (1f, 1.6f));
smoke.OpacityCurve = new Curve((0f, 0f), (0.1f, 1f), (1f, 0f));
// Soot that greys as it cools.
smoke.ColorGradient = new Gradient((0f, Color.Hex("#202020")), (1f, Color.Hex("#8a8a8a")));
```

`Evaluate` reads a curve or a gradient at a point, so a script can follow the same shape.

### Hearing of hits

With **Collision** and **Hit Events** on, each strike a system's particles make is told to scripts. Every enabled behaviour on the system's Obj has `OnParticleHit` called, and everything listening to `Particles.Hit` hears of it too, effects played with `Particles.Play` among them.

```csharp
public sealed class Clinks : Behaviour
{
	public Sound Clink;

	protected override void OnParticleHit(ParticleHit hit)
	{
		// Louder the harder it lands.
		Audio.Play(Clink, hit.Point, volume: Math.Min(hit.Speed / 6f, 1f));
	}
}
```

A `ParticleHit` has the `Point` struck, the `Normal` of the surface there, the `Speed` the particle went in at, its system's `Obj`, and which of its effect's emitters it came from as `Emitter`.

- A hit is told a few frames after it happens, about a twentieth of a second, as the graphics card works it out. That suits sounds and marks, not anything a game must decide.
- The first 512 hits a frame are told, among every system. Keep Hit Events for the systems that need them: a downpour of rain could use all 512 on its own.
- A hit says where, not what was struck. When that matters, cast a ray at the point.

## What's coming

Still to come: a picture along a ribbon, mesh particles that cast shadows, and mist and dust in the fog.
