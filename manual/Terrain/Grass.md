---
order: 11
---

A terrain's **grass** is what grows thickly all over it: grass, weeds, flowers, pebbles, millions of them. There are far too many to place one by one or to keep a list of, so each kind of grass only says how thickly it grows where, and the GPU grows the blades round the camera each frame: the same blade in the same place every time you come back, sized and turned its own way, leaning with the ground. Grass far off thins out to nothing at its draw distance.

A world of blocks grows its grass the same way, from its blocks: see [[Blocks#Ground cover|Ground cover]].

Grass is for small things that nothing collides with. Trees, bushes and rocks that a character bumps into, or a script cuts down, are a [[Foliage]]'s plants instead (see [[Painting and Cutting Plants]]).

## Adding grass

Pick **Grass** along the top of the Terrain in the Inspector. Its kinds are listed with the last added first. **Add Grass** opens the picker of meshes, the built-in shapes and each part of the project's models; the one you pick grows everywhere at once.

| Setting | What it does |
| --- | --- |
| Mesh | What each blade or tuft is. A clump of blades in one mesh draws faster than many single blades |
| Material | What it is drawn with. A **Foliage** material sways in the wind and lets the sun through its blades; give cards cut from a picture `cutout = 0.5` in their material file |
| Density | How many grow to a square metre where it grows fully |
| Sizes | The smallest and largest, each blade somewhere between |
| Draw distance | How far from the camera it is drawn, in metres. It thins out over the last fifth |
| Card distance | How far past its blades it is drawn as cards, in metres: see **Cards far off** below. 0 for none |
| Grows | **Everywhere**, only where **Painted**, or **On Surfaces**: on the surface picked under **On surface**, as thickly as that surface covers (see [[Surfaces]]) |
| Steepest ground | The steepest slope it grows on, in degrees; it thins out over the last five |
| Springs back | How many seconds it takes to stand up again where it was trodden flat. 0 leaves it flat |
| Healthy colour, Dry colour | Two colours the blades are tinted between: each blade takes some of each, in patches, so a field is greener in places and drier in others. White for both, as a new kind starts, leaves the blades as made |
| Colour spread | How wide the patches of healthy and dry are, in metres |

Grass on a surface follows the surface: paint mud over a field and the grass on the field goes with it, and grass by height and slope rules grows wherever those rules say.

## Painting and digging up grass

With **Grass** picked, the brush in the Scene view grows the picked kind where it goes; hold **Shift** to dig it up. Size and strength are the terrain brush's (**[** and **]**, and with **Shift**). Each stroke is one step to undo. Painting is added to where a kind grows by its own rules, or taken from it, so a path dug through a field of grass stays dug when the field's rules change.

Scripts dig grass up and grow it too, every kind or one kind by its mesh, with `Terrain.ClearGrass` and `Terrain.GrowGrass`: see [[Changing Terrain from Scripts]].

## How grass is drawn

Each view scatters each kind on a grid fixed to the world round its camera, a cell for each blade it could have, and keeps a blade where the kind grows thickly enough there, on the ground's height, out of holes, and in view. Blades nearer the camera are drawn with their mesh's finest level of detail, and further off with coarser ones, each twice as far as the last. Grass is drawn after the terrain, sways in a [[Wind]] Zone's wind, and bends away from what has a **Foliage Interaction**, as a Foliage's plants do. It lies flat where a **Track Maker** has trodden, whether or not the ground there takes tracks, and stands up again over its **Springs back** time (see [[Tracks and Snow]]). It casts no shadows.

**Far off.** Past a kind's draw distance the ground itself takes the grass's look, so a field does not end in a ring of bare ground: the average colour of the kind's material, tinted between its Healthy and Dry colours in the same patches as its blades, over as much of the ground as its blades would hide, where it grows as thickly as its painted density says. It comes in over the last fifth of the draw distance as the blades thin out. How much of the ground a kind hides grows with its Density and Sizes: about a quarter of a square metre a blade at size 1, at most nine tenths, so a field of thick grass reads as grass far off and a few flowers barely tint it. Nothing needs setting: a kind's own colours and draw distance give it.

**Cards far off.** The ground's colour is flat; a field seen along the ground stands up. Give a kind a **Card distance** further than its draw distance and past its blades it is drawn as cards out to that distance: each a tuft of its blades, a comb of spikes as tall as they are, turned to face the camera, in the kind's average colour and tinted in the same patches, a few metres apart, over the ground that takes the same colour. They come in as the blades thin out, so the field reads as one from your feet to the card distance. Cards cost far less than blades: at most 65,536 for a kind however far they reach, spaced wider the further that is. A few hundred metres suits a meadow seen from the ground; leave it at 0 for grass only seen from above.

Blades are not Objs or instances of the scene's, so a field of half a million costs no more of the scene's 65,536 instances than none. What they cost is the GPU's time drawing them: a dense kind of a heavy mesh drawn far is the slow kind. Keep each mesh's triangles few, the draw distance as short as it looks right, and the density as low as covers the ground.

## What grass keeps

Each kind's painting is kept in the terrain's `.layers` file, and how thickly each kind grows at each point is kept in its `.heights` file, so a built game reads it as made.
