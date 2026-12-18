---
order: 6
---

A **Decal** lays a picture onto whatever stands inside a box: a scorch mark on a wall, a bullet hole, a splash of mud, a poster on a crate. It follows the surfaces it falls on, bumps and corners and all, and it darkens or tints them rather than covering them up, so they keep their own light and shade.

There are two ways to make one:

- **A Decal on an Obj**, for a mark that stays: **Add Component ▸ Effects ▸ Decal**. The Obj's scale is the box: its width and height are how big the picture is, and its depth how far in front of and behind the Obj it reaches. The picture is laid along the Obj's Z, so point the Obj's Z into the surface.
- **Hit Decals on a Particle System**, for marks where its particles land: sparks that leave scorches, shot that leaves holes, mud that leaves splats. Each lasts its **Decal Life** and fades over the last fifth of it.

## A Decal on an Obj

| Setting | What it does |
| --- | --- |
| **Picture** | **Scorch**: a ragged dark blotch, darkest in the middle. **Hole**: a small dark hole in a ring of chipped surface. **Splat**: a blob with drops thrown out round it. **Crack**: thin dark cracks out from a middle. Or one of the project's pictures: its colour tints, its alpha says where |
| **Color** | What it tints the surface. Black darkens it, white leaves it as it is, red reddens it |
| **Opacity** | How much it shows |
| **Glow** | How brightly it glows over the surface, as a fresh scorch or molten metal does. 0 for none |
| **Glow Color** | The colour it glows, shown once it has a Glow |
| **Angle Fade** | How much it fades on surfaces turned away from its Z. At 0 it lies on the side of a step as darkly as on the top; at 1 it is gone where a surface is side-on |
| **Pixels** | Above 0, the picture is drawn as that many squares across, as block textures are, so a mark on a block world matches the blocks. 0 is smooth |

The decals nearest the camera are drawn, up to 1,024 at once, placed and left by strikes together.

## Hit Decals

A Particle System whose **Collision** is on shows **Hit Decals** with its collision settings. Turn it on, and each strike leaves a decal laid along the surface it struck:

| Setting | What it does |
| --- | --- |
| **Picture**, **Color**, **Opacity**, **Glow**, **Glow Color**, **Pixels** | As a Decal's. A Hit Decal's glow cools over the first fifth of its life |
| **Decal Size** | How wide each is, in metres, somewhere between the two |
| **Decal Life** | How long each lasts, in seconds |
| **Decal Chance** | The share of strikes that leave one: 0.2 for one strike in five |
| **Least Speed** | The least speed a particle must strike at to leave one, so one rolling to rest leaves no trail |

The newest 512 are kept; past that the oldest goes first. Strikes are read back from the graphics card a frame or two after they happen, so a decal appears a moment after its particle lands. The particles must still meet what they land on: Depth collision meets only what is in view.

## From scripts

```csharp
// The easy way: sparks that leave scorch marks where they land.
sparks.Collision = ParticleCollision.Depth;
sparks.HitDecal = new HitDecal { Picture = DecalPicture.Scorch, Size = new Vector2(0.2f, 0.4f), Glow = 4f };

// The full way: one placed on a wall, glowing as it cools.
var burn = wall.AddDecal();
burn.Picture = DecalPicture.Of(Texture.Load("Decals/Burn.png"));
burn.Glow = 3f;
burn.GlowColor = new Color(1f, 0.4f, 0.1f);
```

`Obj.Decal` is an Obj's Decal, or null; `DecalPicture.Scorch`, `Hole`, `Splat` and `Crack` are the built-in pictures.

## From the command line

A Decal is the component `decal`, and its settings are set as any other component's are; a Particle System's Hit Decals are its fields `hit_decal` and `hit_decal.size` and the rest:

```bash
vox editor call component.add obj=… component=decal
vox editor call field.set obj=… component=decal field=glow value=2
vox editor call field.set obj=… component=particles field=hit_decal value=true
```

## What it costs

Nothing while there are no decals. Each decal draws its box once, over the pixels it covers, after the world is drawn; a glowing one draws it twice. A screenful of large decals costs about as much as a screenful of particles; a hundred bullet holes across a wall, very little.
