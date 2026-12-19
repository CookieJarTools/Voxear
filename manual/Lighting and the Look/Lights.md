---
order: 1
---

Add a light with the Hierarchy's **+** button. There are six kinds:

| Light | How it shines | Like |
| --- | --- | --- |
| Directional Light | In one direction, everywhere at once | The sun |
| Point Light | Out in every direction from one point | A light bulb |
| Spot Light | In a cone from one point | A torch |
| Rectangle Light | From one face of a rectangle | A window, a screen, or a panel in a ceiling |
| Disc Light | From one face of a disc | A round ceiling light |
| Tube Light | Out from a long, thin capsule | A fluorescent tube, or a neon strip |

Directional, spot, rectangle and disc lights shine the way their Obj faces. Turn the Obj to aim them: while one is selected, the Scene view shows which way it points. Where a directional light stands makes no difference. A tube lies along its Obj's red (X) axis.

Rectangle, disc and tube lights are **area lights**. They light from a shape rather than a point, so their highlights on shiny surfaces take that shape, and the light round them falls off softly.

## A light's settings

Select the light, and the Inspector shows:

| Setting | What it does |
| --- | --- |
| Type | Directional, Point, Spot, Rectangle, Disc or Tube. You can change it at any time |
| Appearance | **Colour**, to give the light a colour of its own, or **Filter and Temperature**, to light in the colour of a temperature, which Colour then tints |
| Colour | The light's colour, or with a temperature, a filter over it: white leaves the temperature's colour as it is |
| Temperature | With Filter and Temperature, the light's colour temperature in kelvin, as below |
| Intensity | How bright it is |
| Range | How far the light reaches, in metres, from the nearest point of its shape. It fades out smoothly by then |
| Far glow | Whether it glows as a small point of light once it is too far off to light anything round it, for any light but a directional one. On by default: see [Lights far off](#lights-far-off) |
| Shadows | Whether the light casts shadows, for any light but a directional one. On by default: see below |
| Inner angle, Outer angle | A spot light's cone, in degrees: full brightness inside the inner angle, fading to nothing at the outer |
| Width, Height | A rectangle's size, in metres |
| Radius | A disc's or a tube's radius, in metres; for a point or spot light, its bulb's or flame's, which softens its shadow, 0 by default |
| Length | A tube's length, end to end, in metres |
| Soft shadows | Whether its shadow softens as wide as the light is: a shape by its size, a point or spot light by its radius. On by default: see below |
| Cookie | A picture the light shines through, for a spot or directional light |
| Cookie size | How many metres a directional light's cookie covers before it repeats |
| IES profile | How bright a real light fitting is in each direction, for a point or spot light |

## Colour temperature

Real lights are coloured by how hot they burn: a candle flame is orange, a household bulb warm white, the noon sun white and the light from a clear sky blue. Give a light a **temperature** instead of picking its colour, and it lights in that colour. The temperature changes only the colour, never how bright the light is.

| Temperature | Looks like |
| --- | --- |
| 1900 K | A candle, or firelight |
| 2700 K | A household bulb |
| 3200 K | A halogen lamp, or the sun an hour before sunset |
| 4000 K | A cool white tube |
| 5500 K | The midday sun |
| 6500 K | Daylight under a light overcast |
| 10000 K | The blue light of a clear sky, or shade on a sunny day |

In a scene file:

```toml
[obj.light]
type = "point"
temperature = 1900
```

With a temperature, `color` filters it, as a gel over a lamp does: `color = [1.0, 0.8, 0.8]` with 6500 K gives a pinkish daylight.

An area light's intensity means the same as a point light's: from far away, straight ahead, it gives as much light as a point light of that intensity. Making the shape bigger spreads the same light over more of it, so the light softens rather than brightens.

Intensity is a plain number rather than a real-world unit. New lights start at 3 for a directional light and 10 for the others, and a sun between 2 and 4 suits a daytime scene. Hello's sun is 3.2 and its lamps 6.

When a light is selected, the Scene view shows its reach: the cone of a spot light, the range of a point light, or a directional light's direction. An area light shows its shape, which way it faces, and its range.

## Cookies

A cookie is a picture a light shines through, as light falls through a window frame or the leaves of a tree. Black in the picture blocks the light, white lets it through, and colours tint it.

- On a **spot light**, the picture is stretched over the light's cone, so the whole picture shows where the light lands.
- On a **directional light**, the picture is laid over the world from above and repeats every **Cookie size** metres. Use a soft, dappled picture for sunlight through a forest's canopy.

Pick any picture in your project as a cookie. Pictures with soft edges look best, since the light shows every hard edge.

## IES profiles

Real light fittings are not equally bright in every direction: a downlight throws most of its light down, and a wall washer lights the wall beside it. Lamp makers publish how bright each fitting is in each direction as an **IES file** (`.ies`). Put one in your project, then pick it as a point or spot light's **IES profile**, and the light shines as the real fitting does.

The profile's straight-ahead direction is the way the light faces, along its Obj's blue (Z) axis. The light's intensity still sets how bright it is overall: the profile only shapes it.

### Cookies and profiles from a script

`light.Cookie` takes any picture of the project, as a `Texture`, and `light.Profile` an IES file, as a `LightProfile` field picked in the Inspector; each is loaded as it is set, and `Texture.None` or `LightProfile.None` takes it off. `light.CookieSize`, `light.ShadowTint` and `light.Body`, `SkyBody.Sun` or `SkyBody.Moon`, set the rest of a directional light's look:

```csharp
public LightProfile StreetLamp;

lamp.Light.Profile = StreetLamp;
moon.Light.Body = SkyBody.Moon;
```

## Shadows from lamps

Lights cast shadows unless you turn their **Shadows** off: what stands in a light's way casts a shadow, so a candle behind a pillar lights the floor round the pillar but not behind it. With Shadows off, a light shines through walls, curtains and everything else, which costs nothing and often looks fine for small, soft lights.

Each light that casts shadows draws what is round it again, so they cost more than the light itself:

- A **spot light** draws its shadow once, along its cone.
- Any other light draws it six times, once for each side of a cube round it.

In each frame, the eight lights nearest the camera that ask for shadows cast them. Any more light without a shadow until the camera comes nearer.

A light keeps its shadow of what stands still from one frame to the next, and each frame draws only what moves over it. Walls, floors, terrains, worlds of blocks and Objs that have stood still for 16 frames are drawn into a light's shadow once; a character walking past is drawn each frame. A light draws what stands still again only when it moves, or when something in its reach changes: an Obj stops, starts moving, appears or goes, a block is placed or dug out, or a terrain is sculpted or dug. You do not have to mark anything: the engine sees what moves. A lamp carried around draws its whole shadow each frame while it moves, as it would without the cache.

`vox render --no-shadow-cache` draws every light's shadow whole each frame, to compare.

### Virtual shadow maps for lamps

A lamp's shadow is drawn into **virtual shadow maps**, as the sun's is: each view of the lamp, a spot light's one or each side of a point light's cube, is a shadow map 4096 texels across, eight times the size it has without them, in levels each half as fine as the last. Only the pages of it the view needs are drawn, each as fine as the pixels that show it, so a shadow by the camera is sharp to the millimetre while one across the room costs no more than it did. The pages keep what stands still while the lamp does, as above; what moves is drawn each frame over them at the size a lamp has without them.

- A page the view asks for is drawn within a frame or two. Until then a coarser one stands in, never coarser than a lamp's shadow without virtual shadow maps once its pages are drawn.
- A lamp that has just come on, or is moving, is drawn whole each frame as without them, and goes over to its pages once it has stood still for a frame.
- Each frame draws at most 64 pages for all its lamps; a lamp coming into view fills in over a few frames.
- Drawing shadows costs less than with the atlas, as so little is drawn again; shading each pixel a lamp lights costs a little more, about 0.1 ms a lamp at 1440p over a whole view.

Set **Shadow maps** on the Lighting page's Lamps tab to **Atlas**, or `shadows = "atlas"` in the lighting file's `[lamps]`, to draw lamps' shadows at a fixed size, as before. `vox render --lamp-shadows atlas` does it for one render, to compare.

Nothing within 10 centimetres of a light casts its shadow, or just past its own shape for an area or tube light, so a flame or bulb drawn round a light does not shut its light in. Glass casts no dark shadow, but colours the light through it, as the sun's. An opaque shade does, as a real one would: the light comes out of its open end.

```toml
[obj.light]
type = "point"
temperature = 1900
shadows = false
```

### Soft shadows from lamps

A rectangle, disc or tube light is as wide as its shape, so its shadows soften as a real panel or window light's do: sharp where things touch and softer the farther they fall from what casts them, and softer for a larger light. The soft edge takes the light's shape: a long tube softens shadows along its length and leaves them sharper across it, as a fluorescent tube does, and a long panel the same way.

A point or spot light is a point unless you give it a **Radius**: a bulb's few centimetres, or a candle flame's one. With a radius its shadows soften as a small ball of light's would; at 0, the default, their edges are hard.

Turn a light's **Soft shadows** off for hard edges. Its shadow then costs less to shade, which helps where many lights overlap.

```toml
[obj.light]
type = "rectangle"
width = 1.2
height = 0.6
soft_shadows = false
```

```toml
[obj.light]
type = "point"
temperature = 1900
radius = 0.02
```

## The sun

The first directional light in the level is its **sun**. It always casts shadows, and the sky draws the sun's disc in its direction and colour. A level only uses one: any other directional lights are left out.

At night, set its **Sky body** to Moon: the sky draws the moon instead, and darkens so the stars show. See [[The Sky]].

### Virtual shadow maps

The sun's shadows are drawn into **virtual shadow maps**: one very large shadow map round the camera, in levels from 2 millimetres a texel near the camera to about half a metre four kilometres off. Only the pieces of it the view needs are drawn, each as fine as the pixels that show it, so shadows are sharp at your feet and still there on a hillside a kilometre away, with no line where one map gives way to the next.

Each piece, a page, keeps what stands still from frame to frame and is drawn again only when that changes:

- Walls, ground, worlds of blocks, plants and Objs that stand still are drawn into a page once.
- A character, a door or a falling crate is drawn each frame over a copy of the pages it stands in, which stay as they are. When it stops, or starts moving, the pages where it stood are drawn again.
- Turning the camera or walking on only draws the pages coming into view; a page the view asks for is drawn within a frame or two, and until then the next coarser one stands in for it.
- The sun turning by more than a twentieth of a degree draws every page again, over a few frames. A sun that moves slowly across the sky costs a little each time it turns that far.

Plants of a Foliage, leaves on a wind-swayed material and swaying leaf blocks keep still in the sun's virtual shadows, as drawing their sway into kept pages would show where one page was drawn at another moment. A swaying plant reads its shadow from where it stands, so its own shadow on itself moves with it and does not swim; its shadow on the ground stays put. Switch to cascades for a scene where their shadows on the ground should sway.

The Debug view's **Shadow cascades** shows the level each pixel reads, coloured in turn, and red where no page reaches.

### Cascades

Set **Shadow maps** on the Lighting page's Sun tab to **Cascades**, or `shadows = "cascades"` in the lighting file's `[sun]`, for the shadow maps drawn before virtual shadow maps: four maps over a shadow distance, drawn whole every frame. They cost the same however much moves, and plants' shadows sway with them. Shadows then reach 80 metres from the camera, unless the scene's lighting says otherwise.

```toml
[sun]
shadows = "cascades"
```

`vox render --sun-shadows cascades` or `--sun-shadows virtual` draws a scene either way, whatever its lighting says, to compare.

### Shadow distance

With cascades, the sun's shadows are drawn into four shadow maps, each covering a stretch of the view from near the camera outwards. Two settings on the Lighting page's Sun tab, or in the lighting file's `[sun]`, decide how:

| Setting | What it does |
| --- | --- |
| Shadow distance | How far from the camera the sun casts shadows, in metres, 80 by default. The same four maps cover a shorter distance more finely, so a close, indoor scene can bring it in to 30 for sharper shadows; a wide landscape can push it out to 200 or more, each shadow a little softer |
| Cascade split | How the four maps share that distance, from 0 to 1, 0.85 by default. Near 1, the nearest map is small and very sharp and the farthest wide; near 0, they share it evenly, so shadows far off are sharper and those by the camera softer |

```toml
[sun]
shadow_distance = 40.0
shadow_split = 0.7
```

### Soft shadows

A real sun is a disc, not a point, so shadows are sharp where things touch the ground and soften the farther they fall from what casts them. The sun's **Shadow softness** sets how wide the sun looks, in degrees:

- **0.5**, the default, is about the real sun.
- Higher, up to a few degrees, gives the softer shadows of a hazy day.
- **0** gives hard edges everywhere, and costs least.

### Shadow tint

In real light, shade is whatever colour the sky and the bounced light make it. Art often paints it a colour of its own instead: warm brown under trees, purple at dusk. The sun's **Shadow tint** adds that colour where the sun does not reach, in its shadows and on the sides of things turned away from it. Black, the default, adds nothing.

Pick a dark, gentle colour: the tint is lit by the sun's colour and strength, so a bright one lights shade almost as much as sunlight. Some of it also shows on lit ground where the sun falls at a slant, as the light turns away.

```toml
[obj.light]
type = "directional"
shadow_tint = [0.42, 0.30, 0.38]
```

### Contact shadows

Where small things meet, such as a cup on a table or the feet of a chair, the shadow map is too coarse to show the shadow. **Contact shadows** fill these in, by looking a short way towards the sun from each pixel. They are on by default, and set in the scene file's post-processing:

```toml
[post.contact_shadows]
enabled = true
length = 0.3      # how far each pixel looks towards the sun, in metres
thickness = 0.15  # how thick things count as, in metres
```

Contact shadows work beyond the 80 metres shadows reach, so distant things still sit on the ground. They cost about a quarter of a millisecond at 1440p.

### Shadows far off

Past where the sun's shadows reach, about four kilometres with virtual shadow maps and the shadow distance with cascades, far hills still cast their shadows and valleys are darker than the open ground round them, so a far landscape keeps its shape rather than lying flat. This is **far shading**: a map of the far ground round the camera, drawn from above, from which each point far off finds whether higher ground stands between it and the sun, and how much of the sky the ground round it hides. It blends in over the last part of the real shadows' reach, so no line shows where one gives way to the other.

It is drawn from heightmap terrain, worlds of blocks and their far rings, far meshes and any other model that stands still and casts a shadow, if it is at least a couple of the map's texels across. The far ground is drawn into the map again only when the camera moves more than an eighth of the way across it or the far ground changes, at most every five seconds or so; when the sun turns by more than a degree, only its shadows are worked out again, from the heights kept. Never every frame. A new map is made a strip at a time over a dozen frames while the one before stays on screen, and takes its place once it is done, so no single frame pays for all of it. A world of blocks draws only the tops of its blocks into the map: from straight above, their sides cover nothing.

It is on by default. **Project Settings → Graphics → Far Shading** sets it for the whole project:

| Setting | What it does |
| --- | --- |
| Far shading | Whether far ground is shaded from the map. On by default |
| Distance | How far from the camera the map reaches each way, 8 km by default (advanced) |
| Resolution | How many texels a side the map has, 2048 by default (advanced). Twice the distance over this is a texel's size, about 8 metres by default: finer shadows cost more memory and more time each time it is drawn |

```toml
[far_shading]
distance = 12000.0
resolution = 4096
```

A script reads them from `ProjectSettings.FarShading` and changes them while the game runs, as a game's graphics options would: `ProjectSettings.ChangeFarShading(far => far.Enabled = false)`. Its cost is small: see the roadmap for timings.

Small things far off, such as single trees and houses, are too small for the map and cast no shadow there; neither do things that move. A world drawn from small voxels has a far shadow of its own.

## Lights from scripts

A script reaches an Obj's Light through `Obj.Light`, and gives an Obj one with `Obj.AddLight()`:

```csharp
// A lamp that flickers.
protected override void Update()
{
    var lamp = Obj.Light;
    var time = (float)Time.Elapsed;
    lamp.Intensity = 2f + 0.4f * MathF.Sin(time * 23f) * MathF.Sin(time * 7f);
}
```

| Member | What it is |
| --- | --- |
| `Kind` | Directional, Point, Spot, Rectangle, Disc or Tube. Another kind starts from its own settings, keeping the colour, temperature, intensity and shadows |
| `Color`, `Temperature` | Its colour, as it looks on screen, and its temperature in kelvin, or `null` for none |
| `Intensity`, `Range` | How bright it is, and how far it reaches in metres |
| `InnerSpotAngle`, `OuterSpotAngle` | A spot light's cone, in degrees |
| `Shadows` | Whether it casts shadows |
| `SoftShadows` | Whether its shadow softens as wide as it is |
| `FarGlow` | Whether it glows as a small point once it is too far off to light anything |
| `Size`, `Radius`, `Length` | A rectangle's size, a disc's, tube's, point or spot light's radius, and a tube's length, in metres |
| `Softness` | How wide the sun looks, in degrees, for soft shadows |
| `Remove()` | Takes the Light off its Obj |

## Lights far off

A lamp lights only what is within its **Range**. Past that, a real lamp still shows as a point of light: a town at night reads from kilometres away by its street lamps and windows. Every point, spot, rectangle, disc and tube light does the same, with nothing to set up.

- **As bright as the light:** each point carries the light that lamp gives at that distance, from its colour and intensity, so a bright lamp shows further than a candle.
- **Fades in past its range:** from its range, where what it lights stops showing it, to twice as far. A light lighting a room, or one hidden to light the shade, shows no point.
- **Through the air:** the haze and the fog dim it as they dim anything that far off, so lamps across a foggy valley fade first.
- **Hidden behind things:** a hill, a wall or the ground in front of a lamp hides its point.
- **One way:** a spot light shows its point brightest from in front and dimly from behind; a rectangle or a disc, as a lit window, only from in front.
- **By day** the points are still drawn, but against the daylight they barely show.

In a world of blocks, every block that gives light, such as a torch, a lantern or lava, glows the same way in the world's **Light color**: blocks within four of each other glow as one point, as bright as their light added up, so a lava field glows as widely as it is. A lantern, a torch or any block of parts too thin to draw far off still glows there, though the block itself is left out of the far ground.

Turn a light's **Far glow** off for a lamp that should vanish when far off, such as a light inside a closed room:

```toml
[obj.light]
type = "point"
far_glow = false
```

**Project Settings → Graphics → Far Lights** sets them for the whole project:

| Setting | What it does |
| --- | --- |
| Far lights | Whether lights glow far off at all. On by default |
| Strength | How bright the points are, times the light each lamp gives there. 1 by default; raise it to make far towns read more clearly than they would |
| Size | How wide each point is drawn, in pixels at 1080 rows, 2 by default. Wider points are softer and dimmer |
| Distance | How far off lights still glow, 20 km by default. They fade out over the last fifth |

```toml
[far_lights]
strength = 2.0
```

A script reads them from `ProjectSettings.FarLights` and changes them while the game runs, as a game's graphics options would: `ProjectSettings.ChangeFarLights(far => far.Strength = 2f)`. Up to 16,384 lights glow at once, the nearest first. Their cost is small: see the roadmap for timings.

## Using many lights

Point and spot lights are cheap, so a level can have hundreds. Area lights cost a little more each. Each part of the screen is lit by up to 128 lights at once.

> [!NOTE]
> Unless you turn on bounced light, light does not bounce from one surface to the next: a room lit through a window is lit only where the light falls, plus the soft light of the sky. See [[Bounced Light]].
