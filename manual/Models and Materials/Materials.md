---
order: 2
---

A material says what a surface looks like. Every Mesh Renderer draws its shape with one.

## Making a material

Right-click in the Project panel and choose **Look ▸ Material**, then type its name. Select it, and the Inspector shows what it holds:

| Setting | What it does |
| --- | --- |
| Colour | The surface's own colour |
| Emission | Light the surface gives off, so it glows. Black for none |
| Metallic | 0 for plastic, wood or stone; 1 for bare metal |
| Roughness | 0 for a smooth, mirror-like shine; 1 for a dull, matt surface |
| Colour Map | A picture of the surface's colour, tinted by **Colour** |
| Metallic Map | A picture of where it is metal, in blue, and how rough, in green, as glTF has them |
| Normal Map | A picture of the surface's bumps and dents |
| Emission Map | A picture of where it glows, tinted by **Emission** |
| Height Map | A picture of how high each point of the surface stands, which **Displacement** raises it by. See [[Displacement]] |
| Sharp pixels | Draws the colour map's pixels sharp however near, each a square of one colour, as pixel art is |
| Connected tiles | Its maps are five tiles side by side, and a block's faces drawn with it join those of its kind beside them. See [Pictures for blocks](#pictures-for-blocks) |
| Ground blend | How many metres up from where a model meets a terrain it takes on the ground's own look, so rocks and walls sit in the ground. 0 for not at all. See [[Blending Models into Terrain]] |
| Alpha clip | Cuts the surface out where the Colour Map's alpha is below **Threshold**, as leaves on a card |
| Two sided | Draws the surface from behind too, lit as its front is |

Every change is saved straight away, and shows at once on everything that uses the material.

To give a map a picture, click the arrow on its field and pick one, or drag a picture from the Project panel onto the field. Pick **None** to take it away. Click the field to find the picture in the Project panel.

Click a colour's swatch to open the colour picker: drag in the square and the bar, or type a hex code such as `#FF8800`, or red, green and blue from 0 to 1.

## Using a material

Select an Obj with a Mesh Renderer, and click its **Material** field in the Inspector. Pick the material from the list, or drag it there from the Project panel. **Default** is the plain grey every new shape starts with.

You can also drag a material from the Project panel straight onto an Obj in the Scene view. While you hold it over an Obj, the Obj shows the material, so you can try it on a few before choosing; move away and the Obj looks as it did. Let go to keep it. Dropping a material on an Obj's row in the Hierarchy works too. **Ctrl+Z** undoes either.

## Making a material glow

Give a material an **Emission** colour to make it glow. Emission's colour picker has an extra **Intensity** slider: each step up doubles the brightness. Bright emission spills a soft glow around it on screen, called **bloom**.

**Glow** makes the emission move: **Pulse** rises and falls evenly, as a beacon; **Breathe** swells slowly and rests dim between, as a glowing mushroom; **Flicker** wavers unsteadily, as a flame or a firefly. **Glow speed** is how many times a second it goes round. Each Obj, and each plant of a Foliage, glows at its own moment, so a field of them never pulses as one, and the light they bounce onto what is round them rises and falls with them. In a material file, `glow = "breathe"` and `glow_speed = 0.3`.

A glowing surface does not light up what is around it. To make a lamp that lights the room, put a Point Light beside its bulb. See [[Lights]].

An **Emission** map can be an HDR picture, a `.exr` or `.hdr` file, whose light goes past white in its own right: a neon sign's tubes far brighter than its frame, or embers brighter than the ash round them, from one picture. HDR pictures are read as light, never as sRGB colours, and a build compresses them as BC6H (see [[HDR Displays]]).

## Leaves and grass

Turn on **Foliage** for leaves, grass and anything else thin that light shines through. Foliage takes the sun differently:

- Light wraps a little way round to the side turned from the sun, so leaves never go flat and dark.
- Seen against the sun, the leaf glows in its own colour, as sunlight through a leaf does.
- Edges facing away from the camera catch a rim of the sun's colour.

Only the sun lights foliage this way. A leaf's shaded side takes the light of its sunlit side, so a leaf in a canopy's shade stays in shade, but a leaf on its own lights up from behind.

In a level with [[Seasons]], **Leaves** says what foliage does through the year: **Turn** takes each season's colour, and **Stay** stays as made, as a pine does. In a material file, `leaves = "stay"`.

## Cutting out leaves

Leaves and grass are often drawn as flat cards with a picture of the leaves on them, see-through around each leaf. Turn on **Alpha clip** to cut the card away there: where the alpha of the **Colour Map** is below **Threshold**, nothing is drawn, and nothing casts a shadow. A threshold of 0.5 suits most pictures; lower keeps more of a leaf's soft edge. In a material file, `cutout = 0.5`.

## Seen from both sides

Each face of a mesh is drawn from the side its normal points to only, so the back of a flat card, or the inside of a mesh with a hole in it, shows nothing. Turn on **Two sided** for anything that is seen from behind but has no back of its own:

- leaves and grass on flat cards, seen from both sides as they sway;
- scans of only the front of something, such as a stretch of wall, whose back was never scanned.

The back is lit as if it faced the other way, so a leaf with the sun behind the camera is as bright from behind as from the front. A two-sided surface casts the same shadow either way. A one-sided one casts only from the side its faces point to: a flat card with the light behind it lets the light through. It costs more to draw than a one-sided one, as nothing of it is skipped for facing away, so keep it for what needs it. A two-sided material is not raised by its height map: see [[Displacement]]. In a material file, `two_sided = true`.

A model's own material is two-sided when its glTF file marks it double-sided, and stays so when you extract it with **Extract Materials**.

## Glass

Turn on **Glass** for windows, bottles, lenses and anything else you see through. What lies behind glass shows through it:

- The **Colour** tints it: white is clear, green is bottle glass.
- **Roughness** frosts it: near 0 is clear, 0.5 and up blurs what lies behind to soft shapes, as frosted glass does.
- Its surroundings and the lights reflect in it, faintly head on and strongly at a grazing angle, as real glass does.
- A normal map ripples what you see through it, as old window glass does.

Light passes through glass, taking its colour: sunlight through green glass falls green on the floor behind it, and through frosted glass it spreads into a soft patch, wider the farther behind the glass it falls. Glass casts no dark shadow, so a room behind a window is lit almost as if the window were open. You see glass through other glass, as a bottle behind a window.

Every project has a clear glass material built in: pick **Glass** in a Mesh Renderer's Material menu, or write `material = "builtin:glass"` in a scene.

**IOR** (index of refraction) sets how strongly glass bends what lies behind it and how much it reflects: 1.5 suits window glass, 1.33 water and 2.4 diamond.

> [!NOTE]
> Glass in front of other glass does not show the glass behind it. Make each mesh's glass face outwards: you see glass only from the side its faces point to.

## Pictures for blocks

A [[Blocks|block]]'s faces are drawn with materials, its picture once on each face. Two settings are for them:

- **Sharp pixels** keeps a small picture crisp: a block sixteen pixels a side is sixteen squares a side from any distance, where a smoothed picture would blur up close. Far off, its pixels are still averaged, so the ground does not shimmer. It works on models too.
- **Connected tiles** reads the material's maps as five tiles side by side, and the block's faces join those of its kind beside them, as panes of glass do. See [[Blocks#Faces that join]]. Only a Block World reads the tiles so: on a model, the picture is drawn whole.

Whoever plays the game can swap a material's pictures with a [[Texture Packs|texture pack]]. The material's other settings stay.

## Custom shaders

Click the arrow on a material's **Shader** field to draw it with another shader in place of **Standard**: one built in, such as Water, Lava or Toon, or a short file of your own that changes its colour, how light falls on it, or moves its vertices. Its properties show as fields under the material's settings. See [[Custom Shaders]].

## Material variants

A variant is a material that takes its values from another, its parent, and changes only some: a mossy stone that is the stone with a greener colour, or a wet road that is the road with less roughness. Change the parent and every variant changes with it, except in what the variant sets for itself.

- Right-click a material in the Project panel and choose **Create Material Variant**. The variant appears beside it with all its parent's values.
- Change any field of the variant: only that is kept as its own.
- The **Parent** field at the top of a material's Inspector shows what it is a variant of. Pick or drop another material there to make it a variant of that one; it keeps how it looks, and keeps as its own only what differs. Clear it to make the material whole again.
- A variant can have variants of its own, up to eight deep. A material cannot be a variant of itself, or of its own variants.

From a terminal, `material.variant` makes a variant, `material.get` lists what a material comes to with what it sets itself, and `material.set` changes its values or its parent:

```bash
vox editor call material.set '{"asset": "Materials/Mossy Stone.material", "values": {"color": [0.3, 0.5, 0.2]}}'
```

## The material file

A material is a small text file:

```toml
color = [1.0, 1.0, 1.0]
metallic = 0.0
roughness = 0.8
emissive = [0.0, 0.0, 0.0]
color_map = "5b0e2a7c41d94f3c8a1f0e6b2d9c7a13"
normal_map = "c81f3e0a9b2d4c6e8f1a3b5d7e9f0a2c"
```

- `color` is red, green and blue from 0 to 1, as a colour picker shows them.
- `emissive` can go above 1 for a brighter glow.
- `foliage = true` lights it as leaves are, as above.
- `cutout = 0.5` cuts the surface out where its colour map's alpha is under 0.5, as leaves and grass cards are cut from their pictures. Leave it out for solid surfaces, which draw faster.
- `pixels = true` draws its colour map's pixels sharp, and `connected = true` reads its maps as the five tiles of a block's face that joins.
- `ground_blend = 0.4` blends a model into the terrain it stands on, 0.4 m up from the ground.
- `two_sided = true` draws it from both sides, as above.
- `glass = true` makes it glass, as above, and `ior` sets its index of refraction, 1.5 unless written.
- `color_map`, `metallic_map`, `normal_map` and `emissive_map` name pictures by their IDs, from their `.meta` files, so the link survives a picture being renamed.
- `tint_mask` names a picture that says where an Obj's tints fall on the material: red the first, green the second, blue the third, black none (see [[Tints and Parts]]).
- `shader` names a custom shader by its ID, and `[properties]` holds the values the material gives it. See [[Custom Shaders]].
- `parent` names the material a variant takes its values from, by its ID. Its file then holds only what it changes, and `cleared` lists what it puts back to the default where its parent sets something, such as a map taken away.

A model's own materials, with their pictures, can be written out as material files to edit. See [[Models]].

## Materials written into a scene

A scene file can also give a Mesh Renderer its own material, written right there, with the same settings:

```toml
[obj.renderer]
mesh = "builtin:sphere"
material = { color = [0.55, 0.36, 0.96], roughness = 0.35 }
```

The Inspector shows these as **Custom**. They cannot be changed in the Inspector yet: pick a material file in their place to change them in the editor.
