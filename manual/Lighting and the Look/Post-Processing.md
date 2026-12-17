---
order: 4
---

Post-processing is what Voxear does to the picture after drawing it, the way a photo is finished: soft glow around bright lights, a gentle mist into the distance, smooth edges, and balanced colours.

Every level gets the **Voxear Look** unless a scene says otherwise. It is made to look good from the start: smooth edges, a little glow, exposure that adapts to the light, rich but natural colour, darker corners, and a light mist.

## Choosing a preset

Set post-processing in a scene file, in a `[post]` table. Start from one of three presets:

| Preset | What it gives |
| --- | --- |
| `voxear` | The Voxear Look, as above |
| `neutral` | Nothing added: no glow, mist or dark corners, and a fixed exposure. Useful for checking colours |
| `cinematic` | The Voxear Look, with more glow, film-like colour, darker corners, motion blur and colour fringes |

```toml
[post]
preset = "cinematic"
```

Then change only what you want different. This is the Lights sample's, which adds a little more glow around its lamps:

```toml
# The Voxear Look, with a little more glow around the lamps.
[post]
preset = "voxear"

[post.bloom]
intensity = 0.06
```

## Choosing a look

A **look** sets the sky, the sun and the post-processing together, for a mood. Pick one in `[post]`:

```toml
[post]
look = "storybook"
```

| Look | What it gives |
| --- | --- |
| `soft_overcast` | Hazy, bright and calm, like daylight through big windows on a cloudy day. The sky is the main light; the sun is weak and warm, with soft shadows and light shafts in a thin blue mist. Bounced light is on |
| `storybook` | A warm sun breaking through a canopy into a cool forest, as in It Takes Two or Ori. A teal sky and mist, shadows tinted a warm purple, golden glow and rich colour. The sun falls through a canopy of leaves in soft flecks, leaves and grass right in front of the camera soften, and bounced light is on |
| `golden_hour` | A low, warm sun in dusty air, as in Arc Raiders. The haze glows round the sun and swallows the distance, light shafts cut through it, a wide glare spreads from the sun, and shade stays deep but never black. Bounced light is on. Point the sun low, 5 to 20 degrees up |

Seven looks are after the places of Arc Raiders:

| Look | What it gives |
| --- | --- |
| `overgrown_dam` | Humid green-gold haze over lush ruins, a soft warm sun, light shafts through the greenery |
| `sand_buried_city` | A harsh sun in thick orange dust that swallows the distance, bleached highlights and warm shade |
| `rusted_spaceport` | Flat, cool industrial overcast: a weak sun, grey-teal mist, muted colour and firm contrast |
| `cold_mountain_pass` | A crisp, warm sun over blue haze in the valleys, with cool blue shadows |
| `snowbound_peak` | White, cold and bright: a pale sky as the main light, thick white mist, soft shadows |
| `night_raid` | A faint blue moon under stars, thin dark mist that lamps glow in. Light the level with lamps |
| `electrical_storm` | A dark green-grey sky, heavy air and hard contrast, as a storm closes in |

Five are after the places of Hogwarts Legacy:

| Look | What it gives |
| --- | --- |
| `candlelit_castle` | Warm window light and dust in dark halls, deep shadows, candlelight glowing. Light the halls with warm lamps |
| `dark_forest` | Teal gloom and thick mist, cut by light shafts where the sun breaks through |
| `snowy_village` | Soft, cold winter light, pale mist, and warm windows that glow against it |
| `highland_summer` | Bright, rich and painterly: a clear sky, saturated colour and soft distance |
| `enchanted_night` | A violet moonlit sky full of stars, with a dreamy glow round every light |

One is a world that is wrong:

| Look | What it gives |
| --- | --- |
| `abyss` | A sky of thick orange-brown smoke lit from behind by fire at the horizon, deep shadow overhead, a low warm sun hidden in it, haze that swallows the distance, and a picture that fringes, grains, breathes and wavers. See [[An Abyss]] |

A look sets how the sun looks, not where it is: turn the level's sun to suit, low for the dusty looks and high for the bright ones. The night looks make the sun a faint moon.

Every look but `candlelit_castle` has clouds to suit it: a few high ones for `sand_buried_city`, fair-weather clouds for `storybook` and `highland_summer`, a heavy ceiling for `electrical_storm` (see [[The Sky]]). For a clear sky under a look, set the clouds' `cover` to 0 in the lighting settings' `[sky.clouds]`, or on the Lighting page's Clouds tab.

Whatever the scene sets itself wins over the look's:

- The scene's own `[sky]` replaces the look's sky. Without one, the look's sky is used, and saving the scene leaves it out, so changing the look changes the sky too.
- The look changes the sun's colour and strength, and gives it the look's shadow softness and shadow tint unless the light has its own.
- Any `[post]` setting, such as `[post.bloom]`, replaces the look's.

A look stands in for a preset. If a scene names both, the preset's post-processing wins, and the look still brings its sky and sun.

The level uses the post-processing of its active scene (see [[Scenes and Levels]]).

## In the editor

Every post-processing setting is on the **Lighting** page, which the sun on the left-hand rail opens, in the tabs **Exposure**, **Colour**, **Bloom**, **Fog**, **Shading**, **Lens** and **Quality** (see [[Lighting Settings]]). A change lights the scene at once, and **Ctrl+Z** takes it back, a step for each change. The page changes lighting settings, not a scene's own `[post]`: for a scene lit by none, click **New Lighting Settings**, which carries its `[post]` over into a new set.

| Tab | Settings |
| --- | --- |
| Exposure | Auto exposure, compensation, its limits and speeds, how dark night stays, and the part of the picture it meters |
| Colour | The tonemapper, white balance, contrast and saturation, lift, gamma and gain, the lookup table and how much of it shows, the vignette and colour fringes |
| Bloom | Bloom, its intensity, scatter and tint |
| Fog | Fog, its density, height, colour and glow, and light shafts |
| Shading | Bounced light, ambient occlusion with its tint and quality, contact shadows, reflections and shimmer reduction |
| Lens | Depth of field, motion blur, grain, and the view's breathing and waver |
| Quality | Anti-aliasing, render scale, sharpening, and TAA's history and jitter |

A setting that does nothing as the others stand is hidden until it would: occlusion's while there is none, TAA's while anti-aliasing is FXAA or off.

## From scripts

`Post` changes the post-processing while the game runs, as a settings menu or a moment of the game does. What a script changes is laid over the level's own settings, a setting at a time, so a level's look still shows through what it leaves alone, and it stays through level changes until `Post.Reset()`. Post volumes still blend in over it.

The easy way is a preset, or a look's post-processing, to start from:

```csharp
Post.UsePreset(PostPreset.Cinematic);
Post.UsePreset(PostPreset.GoldenHour);
```

The full way reaches every setting, by its section, as the scene file has them:

```csharp
Post.Change(post =>
{
	post.AntiAliasing.RenderScale = 0.67f;
	post.AmbientOcclusion.Quality = AmbientOcclusionQuality.High;
	post.Bloom.Intensity = 0.1f;
	post.Grading.Lut = Texture.Load("Looks/Warm.png");
});
```

Only what the change sets differently is laid over the level, so `Post.Change` can be called from several places. A choice that does not exist, such as a quality of 9, is reported in the Console, and nothing changes. Numbers are taken as given, as in a scene file.

| Member | What it does |
| --- | --- |
| `Post.Current` | Every setting as a frame is drawn with it now, but for post volumes: a `PostSettings` with a section each, `AmbientOcclusion`, `ContactShadows`, `GlobalIllumination`, `Reflections`, `AntiAliasing`, `Bloom`, `Exposure`, `Tonemap`, `Grading`, `Vignette`, `Fog`, `DepthOfField` and `MotionBlur`, `ChromaticAberration`, `Grain`, `Warp` and `Distortion` |
| `Post.Change(change)` | Changes settings over the level's |
| `Post.Set(settings)` | Sets every setting as given |
| `Post.UsePreset(preset)` | Starts afresh from a preset or a look |
| `Post.Reset()` | Takes off what scripts changed |
| `Post.IsChanged`, `Post.ChangesToJson()` | Whether scripts changed anything, and what, as the scene file would write it |
| `settings.ToJson()`, `PostSettings.FromJson(json)` | A whole set of settings as text, for a game's own options file |

For HDR output, see [[HDR Displays]].

## Every post-processing setting

The values shown are the Voxear Look's.

**Smooth edges**, `[post.anti_aliasing]`

| Setting | What it does |
| --- | --- |
| `mode = "taa"` | How edges are smoothed: `"taa"` blends each frame with the ones before; `"fxaa"` is simpler, smoothing each frame on its own; `"off"` turns it off |
| `sharpness = 0.25` | Sharpens the picture again after smoothing |
| `taa_history = 0.97` | With `"taa"`, how much of the frames before each frame keeps, from 0.8 to 0.97. Lower reacts faster to what moves but lets fine detail shimmer |
| `render_scale = 1.0` | With `"taa"`, draws the scene smaller and builds the full picture from it, from 0.25 to 1. See below |

**Shade in corners**, `[post.ambient_occlusion]`

Ambient occlusion darkens the light from the sky where surfaces close in on each other: in corners, under furniture, and where an Obj meets the floor. It only takes away the sky's light, so sunlight and lamps are not changed.

| Setting | What it does |
| --- | --- |
| `enabled = true` | Corners and creases darken |
| `radius = 0.75` | How far, in metres, a surface looks for what shades it |
| `strength = 1.0` | 1 is as measured. Higher darkens more, and 0 changes nothing |
| `tint = [0, 0, 0]` | The colour that fully shaded light takes on. Black only darkens; a warm brown or a purple gives a stylised look |
| `quality = "medium"` | `"low"`, `"medium"`, `"high"` or `"ultra"`. Higher looks smoother and costs more |
| `full_resolution = false` | Works out every pixel each frame. Normally a quarter of the pixels are worked out each frame, and the frames before fill in the rest. Full resolution is sharper in fine detail, and costs about three times as much |

To see the occlusion on its own, press F7 in a game window, or use `vox render --debug-view ao`.

**Glow**, `[post.bloom]`

| Setting | What it does |
| --- | --- |
| `enabled = true` | Bright things glow |
| `intensity = 0.04` | How much glow |
| `scatter = 0.7` | How far it spreads |
| `tint = [1, 1, 1]` | The glow's colour, at the same brightness. White leaves it the colour of the light; a gold gives warm highlights |

**Exposure**, `[post.exposure]`

| Setting | What it does |
| --- | --- |
| `auto = true` | Adjusts the brightness to the scene, as eyes do. See [[Cameras]] |
| `compensation = 0.5` | Brighter or darker than auto exposure would choose, in stops: each 1 doubles the brightness |
| `min_ev = -3`, `max_ev = 1` | The darkest and brightest auto exposure may go. Raise `max_ev` to 6 or more for rooms lit through their windows; see [[Bounced Light]] |
| `speed_up = 3`, `speed_down = 1` | How fast it adjusts, in stops a second, to brighter and to darker scenes, easing in over the last stop and a half. Walking from a dark room into sunlight, the picture glares and settles within a second or two; walking back in, the room stays dark for a few seconds before it opens up, as eyes do |
| `low_percent = 70`, `high_percent = 95` | Which part of the picture's brightness exposure is set by: the brightest 30% bar the brightest 5%. Sunlit parts are exposed well and shadows stay dark, as cameras do. Lower both to lift shadows |
| `night = 1` | How dark a dark scene stays, as the eye sees it: the darker it is, the less exposure brightens it, and in moonlight colours fade to grey-blue. 0 brightens night as far as day, in full colour |

**Colour**, `[post.tonemap]` and `[post.grading]`

| Setting | What it does |
| --- | --- |
| `mapper = "agx"` | How bright colours are fitted to the screen: `"agx"`, `"aces"` (more like film), `"neutral"`, `"reinhard"` or `"none"` |
| `contrast = 1.1`, `saturation = 1.15` | Contrast and colour strength, in `[post.tonemap]` |
| `temperature = 0`, `tint = 0` | Warmer or cooler, greener or pinker, in `[post.grading]` |
| `lift`, `gamma`, `gain` | Adjust the dark, middle and bright parts of the picture, each as red, green and blue, in `[post.grading]` |
| `lut = "Looks/Warm.png"` | A colour lookup table, applied last, in `[post.grading]`. See below |
| `lut_contribution = 1.0` | How much of the lookup table's grade shows, from 0 to 1 |

**Dark corners**, `[post.vignette]`

| Setting | What it does |
| --- | --- |
| `intensity = 0.2` | How dark the corners get. 0 turns it off |
| `smoothness = 0.4` | How gently it fades in |
| `roundness = 1.0` | 1 for a circle, 0 to follow the screen's shape |

**Mist**, `[post.fog]`

| Setting | What it does |
| --- | --- |
| `enabled = true` | Distant things fade into mist |
| `density = 0.004` | How thick it is |
| `height_falloff = 0.12`, `base_height = 0` | It is thickest low down, thinning as it rises from this height |
| `color` | Its colour. Unset, it is the sky's horizon colour |
| `sun_glow = 0.5` | How much it glows looking toward the sun |
| `volumetric = false` | Lights the mist near the camera as the scene's lights reach it: shafts of sunlight between shadows, and lamps glowing in it |
| `volumetric_distance = 64` | How far from the camera, in metres, the mist is lit that way. Beyond it, the mist carries on as without |
| `anisotropy = 0.6` | How much the mist scatters light onward rather than back: higher makes it brighter looking toward a light, as haze is |

With `volumetric = true`, the mist takes its light from the sun, the sky and every point, spot and area light near it. Thicker mist (a higher `density`) shows the shafts more clearly. It costs about two tenths of a millisecond, whatever the screen's size.

**Focus**, `[post.depth_of_field]`, off unless you turn it on

| Setting | What it does |
| --- | --- |
| `enabled = false` | Blurs what is nearer or farther than the focus |
| `focus_distance = 10` | How far away is sharp, in metres |
| `aperture = 2.8` | As on a real camera: lower blurs more |
| `max_blur = 12` | The most blur, in pixels |
| `far = true` | Whether what lies beyond the focus blurs too. `false` blurs only the near foreground, such as leaves right in front of the camera, and keeps the distance sharp, as the `storybook` look does |

**Movement**, `[post.motion_blur]`: `enabled = false`, and `intensity = 0.5` for how strong it is.

**Colour fringes**: `chromatic_aberration = 0` sits directly in `[post]`, not in a table of its own. Small values, such as 0.15, split colours slightly at the edges of the screen, as a cheap lens does.

**Grain**, `[post.grain]`, off unless you turn it up

| Setting | What it does |
| --- | --- |
| `intensity = 0` | Fine noise over the picture, new each frame, strongest in the shadows and mid-tones, as on film. 0.1 is a hint, 0.4 a grainy film |
| `size = 1.5` | How large each speck is, in pixels, from 1 to 4 |
| `colour = 0.3` | How coloured the specks are: 0 grey, 1 each colour its own |

**Warp**, `[post.warp]`, off unless you turn it up

| Setting | What it does |
| --- | --- |
| `breathing = 0` | How much the picture slowly swells and sinks about its middle, as a share of its size, in an uneven breath that never settles into a beat. 0.01 is felt more than seen |
| `waver = 0` | How far the picture wavers, as though seen through heat, more towards its edges, as a share of its height. 0.003 is a faint shimmer |
| `speed = 0.12` | Breaths a second; it wavers four times as fast |

Both cost next to nothing. On the Lighting page they are on the **Lens** tab.

**Distortion**, `[post.distortion]`, off unless you turn it up: a lens, colour fringes, a ring round the middle, glitches and the bends of Distortions in the world. Its settings, and pulses for a hit or a blast, are in [[Distortion#The whole screen]].

A name Voxear does not know, such as a misspelt setting, is an error, and the Console says which.

## Reflections

Shiny surfaces reflect what is round them. A floor polished like glass shows the things standing on it, and a chrome ball the room it is in. How much a surface reflects comes from its material: smooth ones, with a low roughness, reflect sharply, and metals most of all.

Voxear reflects:

- **What is round it**, always: the [[Reflection Probes]] whose boxes a surface is in, or where there are none, the [[Bounced Light]]'s probes, or the sky, in the direction it faces, blurring as it roughens.
- **What its own ray finds**, with these reflections: each smooth surface looks along its reflection and shows what it finds, and where it finds nothing, what is round it. They are on in the Voxear Look, and need TAA.

```toml
[post.reflections]
enabled = true
max_distance = 30   # how far reflections reach, in metres
thickness = 0.3     # how thick things count as, in metres
max_roughness = 0.6 # surfaces rougher than this show none
steps = 32          # advanced: how far a screen-space search goes before longer strides
```

Where the graphics card has ray tracing, reflections trace real rays through the scene instead, from each surface's own normal: a chrome ball mirrors the whole room, behind the camera too, and the sides of things the camera cannot see. What it shows is lit as the [[Bounced Light]] lights it when that is on, and by the sun, the lamps and the sky when it is off. Without ray tracing, reflections are screen-space, and can only show what is on screen: look down at a puddle and the sky it would reflect is above the picture, so the puddle shows what the reflection probe round it saw, or the sky, instead, and things just come on screen, or just behind something, can show a moment late. The search steps through the depth of the picture a block of pixels at a time where nothing is near the ray, and pixel by pixel where something is, so it does not step over a thin post or a wall seen side on; where it runs out of `steps`, it finishes the way in a few long strides. Pixels rougher than `max_roughness` are passed over before any search, so a level of mostly rough ground costs about a twentieth of a millisecond at 1080p.

Reflections are traced for every pixel on screen, so a mirror stays sharp and steady whether the camera moves or stands still.

## Drawing at a lower resolution

Drawing every pixel of a large screen is costly. With TAA on, `render_scale` draws the scene at a share of the screen's width and height, and TAA builds the full-size picture from it: the camera is shifted by a different fraction of a pixel each frame, so over a few frames the small pictures between them cover every pixel of the big one. This is how Unreal's screen percentage and temporal upscaling work.

```toml
[post.anti_aliasing]
render_scale = 0.67
```

| `render_scale` | Pixels drawn | Looks |
| --- | --- | --- |
| 1.0 | All of them | As sharp as it gets |
| 0.75 | Just over half | Hard to tell apart |
| 0.67 | Under half | A little softer on fine detail |
| 0.5 | A quarter | Softer, for slower GPUs or very large screens |

Everything that works on the scene as drawn, such as lighting, shadows, ambient occlusion and fog, costs less as the scale drops. Bloom and the finishing passes still work at the screen's full size.

Things moving fast, and things just come into view, have no earlier frames to build from, so they show the smaller picture for a moment. Without TAA, `render_scale` is not used.

To compare, `vox render --render-scale 0.67` draws one picture at a given scale.

## Drawing in pixels

`[post.pixels]` draws the scene at a few pixels to the screen's many and enlarges the picture with every drawn pixel a square block of whole screen pixels, never smoothed: the hard-edged look of pixel art. Every pass draws at the small size, a shader pack's too, so lighting, outlines and grading all land on the big pixels; TAA, FXAA and sharpening are off while it is on, as they would blur it.

```toml
[post.pixels]
enabled = true
size = 4        # screen pixels each drawn pixel covers, across and down, 1 to 32
height = 0      # or about how many rows to draw, 270 say, in place of size: the nearest whole pixel size that gives them
snap = true     # keep an orthographic camera on the grid of its pixels; off unless set
```

Drawing in pixels, an orthographic camera and snapping are each off until switched on, and each switched on alone. Off, they add no pass and draw nothing more: the scene is drawn at the screen's size, and the shaders only read one number of the frame to know the camera is a perspective one.

`size` keeps the pixels the same on every screen, more of them on a bigger one; `height` keeps about as many rows of pixels on every screen, the pixels bigger on a bigger one. Either way a drawn pixel covers a whole number of screen pixels, so none is wider than another.

**Snapping** is for an [[Cameras#Orthographic cameras|orthographic camera]]. As a camera glides, the world slides under the grid of drawn pixels, and each pixel's colour flips as an edge crosses it: edges crawl and fine patterns shimmer. With `snap` on, the camera is moved onto the grid of its drawn pixels, so everything falls on the same pixels from frame to frame, and the enlarged picture is moved by what is left over, in whole screen pixels. The picture then glides smoothly, a screen pixel at a time, and each drawn pixel keeps its colour. A perspective camera is drawn as it is: its pixels cannot all keep their place as it moves.

In the editor, the Lighting window's **Pixels** rows set the same. From a script, the easy way in is one call, and the full one the settings themselves:

```csharp
Post.Change(post => post.Pixels.DrawAt(4));
Post.Change(post => { post.Pixels.Enabled = true; post.Pixels.Height = 240; post.Pixels.Snap = true; });
```

Tools set them with `vox editor call lighting.set path=post.pixels.size value=4`, and `vox mcp` gives the same to an AI. A shader pack can ask for it while it is worn (see [[Shader Packs]]), as the built-in **Pixel** pack does.

## Upscalers

Voxear's own upscaler is what `render_scale` uses. **AMD FSR 3** is a second choice, built in from AMD's own source, for any GPU that can run it, NVIDIA's and Intel's too. NVIDIA DLSS and Intel XeSS are on the list as well, greyed out, with the reasons below.

```toml
[post.anti_aliasing]
mode = "taa"
upscaler = "fsr"         # "voxear" (the default), "fsr", "dlss" or "xess"
quality = "performance"  # in place of render_scale
```

| `quality` | Share of each side drawn | Pixels drawn |
| --- | --- | --- |
| `native` | All of it: anti-aliasing alone | All of them |
| `quality` | Two thirds | Under half |
| `balanced` | About three fifths | About a third |
| `performance` | Half | A quarter |
| `ultra_performance` | A third | A ninth |

Leave `quality` out and `render_scale` says how small the scene is drawn, as before. On the Lighting page the **Quality** tab has **Upscaler** and **Upscale quality**. An upscaler this computer cannot run is greyed out there, and the pointer resting on it says why. One a scene names that cannot run here is Voxear's own in its place, so a game made with FSR still runs everywhere.

From a script, `Post.Change(post => { post.AntiAliasing.Upscaler = Upscaler.Fsr; post.AntiAliasing.Quality = UpscaleQuality.Performance; })`, as a settings menu might offer. Tools reach the same through `vox editor call lighting.get`, which also lists which upscalers run here, and `lighting.set`. To compare them, `vox render --upscaler fsr --quality performance` draws one picture and prints each pass's GPU time.

FSR takes TAA's place: it builds each picture from the scene as drawn, its depth, its motion, the camera's sub-pixel jitter and the exposure, and keeps its own history. Sharpening is still Voxear's, after it.

| Upscaler | What it needs | Why it may be greyed out |
| --- | --- | --- |
| Voxear | Any GPU | Never |
| AMD FSR 3 | A GPU that reads and writes storage images without a format: every recent NVIDIA, AMD and Intel GPU | An older GPU or driver |
| NVIDIA DLSS | An NVIDIA RTX GPU, and NVIDIA's own library | Not built in: NVIDIA's licence lets its SDK ship only inside a finished game, never in an engine's open source, and asks for NVIDIA's marks in the credits, notice to NVIDIA before the game is sold, and lets NVIDIA update it over the air |
| Intel XeSS | Intel's own library | Not built in: Intel makes it for Windows alone |

FSR's shaders and their licence are in the engine's `crates/voxear_render/fsr3` folder. They are AMD's, under the MIT licence, which asks only that AMD's copyright notice stays with them.

## Colour lookup tables

A lookup table grades the picture's colours as an image editor would: any curve, colour balance or film look you can make in one, the game can show. To make one:

1. Write a neutral table, one that changes nothing:

   ```
   vox lut neutral Looks/Neutral.png
   ```

2. Take a screenshot of your game, and grade it in an image editor such as Photoshop, Affinity Photo or GIMP, using only adjustments that change colours, not where they are: curves, levels, hue and saturation, colour balance.
3. Apply the same adjustments to the neutral table, and save it under a new name, as a PNG.
4. Name it in the scene:

   ```toml
   [post.grading]
   lut = "Looks/Warm.png"
   ```

A table is a strip of squares as many wide as it is high: 1024×32, as `vox lut neutral` writes, or 256×16, as Unreal's are. Blue picks the square, red runs across it, and green down it, with black at the top left. Keep tables out of compressed import settings: Voxear reads them as they are.

## Post volumes

A post volume changes the post-processing in part of a level, as Unity's Volumes and Unreal's Post Process Volumes do: a cave can be darker and bluer, a hall of mirrors bloom more, while the rest of the level keeps the scene's settings.

Add one with the Hierarchy's **+** button, **Post Volume**, then size it with its Obj's scale. In the Inspector:

| Setting | What it does |
| --- | --- |
| Shape | **Box**, the Obj's cube; **Sphere**, round it; or **Global**, everywhere |
| Blend distance | How far outside its shape, in metres, its settings start to blend in. 0 switches them on at its edge |
| Weight | How much of its settings show at most, from 0 to 1 |
| Priority | Where volumes overlap, the one with the highest priority wins |

What the volume changes goes in the scene file, under its Obj, written as `[post]` is:

```toml
[obj.post_volume]
shape = "box"
blend_distance = 2.0

[obj.post_volume.post]
exposure = { compensation = -0.5 }
grading = { temperature = -0.3, saturation = 0.8 }
fog = { density = 0.03 }
```

The Inspector shows them under **Settings**, in the same tabs as the Lighting page. Each row is empty where the volume leaves the setting to the level; fill it to change it there, and empty it, or pick the level's own from its menu, to leave it to the level again. Colours are typed as red, green and blue. **Ctrl+Z** takes back a change, as for any of the Obj's settings.

As the camera comes into the volume, numbers and colours blend smoothly from the scene's settings to the volume's. Switches, such as `enabled`, and choices, such as the tonemapper, change once the camera is more than halfway into the blend. A volume cannot change the lookup table.

### Post volumes from a script

`Obj.PostVolume` is an Obj's Post Volume, null when it has none, and `Obj.AddPostVolume` gives it one. Its `Shape`, `BlendDistance`, `Weight` and `Priority` are there to set, `Post` reads its settings over the Voxear Look, and `ChangePost` changes the settings it changes, as `Post.Change` does for the level:

```csharp
var cave = Obj.AddPostVolume();
cave.BlendDistance = 6f;
cave.ChangePost(post =>
{
	post.Exposure.Compensation = -1f;
	post.Fog.Density = 0.02f;
});
```

`ClearPost` takes off every setting it changes.

## The Scene view's shading

The menu at the top of the Scene view changes how you see the level while you work on it, without changing the game:

- **Lit**: as the game will look.
- **Unlit**: each surface's own colour, with no lights or shadows. Handy for checking materials in a dark level.
- **Wireframe**: the edges of every shape.

Unlit and Wireframe leave post-processing out. The Game view always shows the level as the game will.
