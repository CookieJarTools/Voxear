---
order: 31
---

A **Voxel Print** (`.voxprint`) is a model made into voxels: a sandbag wall, a crate, a timber revetment or a dugout's entrance, solid all through, in the colours of its pictures. It is printed into an endless [[Voxel Volumes|Voxel Volume]]'s ground where it is placed, as a ball is carved or filled, so it is part of the ground: a ball carved into it later takes a bite out of it and finds more of it inside, not a hollow shell, and a ray meets it as it meets the ground.

## Making one

Right-click a model in the Project panel (a `.gltf`, `.glb`, `.fbx` or `.boxmodel`) and choose **Make Voxel Print**. The print is made beside the model, with the model's name, at 16 voxels a metre, and shown in the Inspector. It is made on a thread of its own while the editor goes on: a scanned piece whose file is 100 MB takes about five seconds, and a note says when it is done.

Each triangle of the model fills the voxels it passes through, in the colour its picture has where the triangle is nearest the voxel's middle; a voxel many triangles pass through takes their average. The voxels inside the skin are then filled, each the colour of the skin nearest it, and every colour is made the nearest of a few. A model's pixels under its material's alpha cut-off leave no voxels, so a torn cloth keeps its holes.

The Inspector shows its size in voxels and in metres, how many voxels are solid, how many colours it has, and how large its file is. **Made From** says how it is made:

- **Model**: the model it is made from.
- **Voxels a Metre**: how small its voxels are: as many as the volumes it goes in, for voxels of the same size as theirs. A print of another size is printed all the same, each of the volume's voxels taking the print's voxel at its middle, or near it, so a thin piece is not lost.
- **Scale**: multiplies the model's size.
- **Colours**: the most colours its voxels are in, up to 128. A volume keeps each print's colours, in each tint it is printed in, together in a bank of 128 of its own; with all 32 banks full, a print's colours are the nearest the volume has.
- **Fill**: what it leaves inside its skin. **Solid** fills wherever the outside can't reach, so a closed model is solid all through. **Sealed** fills too where the skin is round a place on five of its six sides, for a model whose skin is open, as a scan with no underside; an open crate's inside is filled with it, so leave such a model Solid. **Shell** keeps the skin alone, a voxel thick.
- **Pictures**: a picture for each of the model's parts, for a model whose file names none, as one exported without its pictures. A part with neither its own picture nor one here takes its material's colour.

The settings change nothing until **Make Again**, which makes the print from its model as they say. Every volume printing it shows it as it is now.

**Glass and Lights** lists the print's colours. Each can be made **Glass**, seen through as a window is, **Frosted Glass**, more of its own colour, **Light**, glowing as a lantern's flame and lighting what is round it for fifteen metres, a **Dim Light**, or **Leaves**; or left **Solid**. A change is kept in the print's file at once, and every volume printing it shows it so: its voxels are as they were. See [[Voxel Volumes]] for how glass and lights are drawn.

### Leaves

A colour made **Leaves** is foliage: its voxels sway in the level's wind and part round a player or anything with a Foliage Interaction walking into them, then spring back, as a Voxel Volume's own grass and leaves do (see [[Wind]]). The sun comes through them as it does through the volume's leaves, so a crown seen against the sun glows, and their shadows move with them.

Leaves hold on to what keeps still. A voxel of leaves touching a voxel of any other colour of the print, its wood, stays where it is, and so does one at the print's foot, which stands on the ground: so leaves never come away from their twigs. The further out from those a voxel is, the more it moves, as far as its sway says from half a metre out: a long spray swings from its twig, and a blade of a grass tuft leans from its foot. A print all of leaves, as a tuft, is held at its foot.

In the print's file, a colour of leaves has a `sway`: 1 moves it as far as a Voxel Volume's own leaves, times the project's **Bend**; up to 2, twice as far; 0 keeps it still. The Inspector's **Leaves** gives 1; `voxel_prints.materials` gives any.

```toml
[[materials]]
colour = [64, 112, 40]
sway = 1.0
```

Leaves cost little to keep. The print's file is as large as before but for its `sway`, and the volume's memory, its far rings and its region files are unchanged; a bake's columns hold two bytes more for each brick of leaves. Each colour of leaves takes a few places of the volume's palette, one for each step it sways at, out of the 255 a print may use; a print of very many colours of leaves sways in coarser steps. Working out which voxels hold on and how far each moves takes about 2 seconds for a shield tree of 29 million voxels when it is loaded, and moments for anything smaller. Leaves near the camera cost a little more to draw than still voxels, most where the view is full of them: looking up into an 80 m shield tree, a frame takes about 1.5 ms more; seen whole from 100 m, 0.2 ms. Where a pixel is larger than leaves move, they are drawn as if still.

A print's file is small: its palette and how it was made, then each brick of eight voxels a side as one byte where it is empty or all one colour, the rest packed with zstd. A sandbag barrier 3.5 m long at 16 voxels a metre is under 2 KB, a timber wall 2 m by 1.7 m about the same. Printing one adds only its name, place and turn to the scene, which is all that goes over the network to a player who joins.

## Printing one

With an endless volume selected, pick **Print** in its brush's tools, pick the print in **Print** and how far it is turned in **Turn**: its box shows where the ground under the pointer is, and a click prints it there, its model's origin on the ground. Each print is one step to undo.

From a script, a `VoxelPrint` field is picked in the Inspector like any asset, and printed into every endless volume its box reaches:

```csharp
public VoxelPrint SandbagWall;

// Sandbags along the trench's lip, turned to face the enemy.
Voxels.Print(SandbagWall, lip, turn: 90f);
// Leaning with the slope: degrees about X, Y and Z, as an Obj's rotation.
Voxels.Print(SandbagWall, lip, new Vector3(8f, 90f, 0f));
```

It is printed once the frame is done.

### Fitted to the ground

A print placed on a slope stands on the ground at its origin: on the low side its foot is over the ground, on the high side the ground comes up through its floor. Fitted, the ground inside it is cleared down to its foot, in every column it stands over, and where the ground falls away under it a **footing** reaches down to the ground, as deep as the print is tall at most, in the ground or paving it is given. Only the columns the print stands over are changed, so an L-shaped house gets an L-shaped footing, and the ground round it is left as it was.

```csharp
// A house on the hillside, on an ashlar footing.
Voxels.Print(House, plot, new Vector3(0f, 15f, 0f), fit: true, footing: VoxelMaterial.Ashlar);
```

In the brush, tick **Fit** and pick **Footing**; with `vox editor call voxels.print`, give `"fit": true` and `"footing": "ashlar"`.

### Tinted

A print's colours can be tinted: each is shaded from the tint as it was from the print's own average colour, so one house printed in many paints keeps its shading, its timbers darker than its plaster.

```csharp
// The same house in ochre.
Voxels.Print(House, plot, new Vector3(0f, 15f, 0f), tint: new Color(0.8f, 0.62f, 0.3f));
```

`vox editor call voxels.print` takes `"tint": [204, 158, 76]`.

No grass or flowers grow where a print stands, in its box over any column of it that has a voxel, so an open hut's floor and a crate's inside are bare; nor does a tree whose foot is there or under it, as far below its foot as it is tall, nor one whose foot a change carved out.

Turned other than by quarter turns, or made of voxels smaller than the volume's, a print is looked at round each of the volume's voxels' middles as well as at it, a quarter of a voxel toward its corners: a wall one voxel thick stays whole, its voxels meeting face to face, a little thicker than it was. `vox editor call` makes and prints them too, each print one step to undo:

```
vox editor call voxel_prints.make '{ "model": "Models/Crate.fbx", "voxels_per_metre": 16 }'
vox editor call voxel_prints.make '{ "print": "Models/Crate.voxprint", "fill": "sealed" }'
vox editor call voxel_prints.info '{ "print": "Models/Crate.voxprint" }'
vox editor call voxel_prints.materials '{ "print": "Models/House.voxprint", "materials": [{ "colour": [196, 222, 230], "glass": 14 }, { "colour": [255, 183, 108], "light": 14 }] }'
vox editor call voxel_prints.materials '{ "print": "Models/Oak.voxprint", "materials": [{ "colour": [64, 112, 40], "sway": 1 }] }'
vox editor call voxels.print '{ "print": "Models/Crate.voxprint", "at": [12, 24, 9], "turn": 30 }'
```

`voxel_prints.materials` makes colours of a print glass, lights or leaves, in place of those it had: `glass` says how see-through, from 0 to 15 (14 for a window), `light` how bright, from 0 to 15, as a block's Light, and `sway` how far it sways as leaves, from 0 to 2. A colour it leaves out is solid.

`voxel_prints.make` with a `model` makes a new print, beside the model unless `path` says where; with a `print`, it makes that one again as it was made, but for what the call gives. It also takes `scale`, `colours` and `pictures`: `[{ "part": "material0", "picture": "Models/Crate_BaseColor.png" }]`. It makes the print before it answers, so the answer can say what was made; with `"background": true` it answers at once and makes it on a thread of its own, as the Project panel's menu does, and `voxel_prints.info` finds it once it is made.

The scene keeps each print with the volume's other changes, in order:

```toml
[[obj.voxel_volume.edits]]
print = "Models/Crate.voxprint"
at = [12.0, 24.0, 9.0]
rotation = [0.0, 30.0, 0.0]

[[obj.voxel_volume.edits]]
print = "Models/House.voxprint"
at = [40.0, 23.0, 12.0]
fit = true
fill = "ashlar"
tint = [204, 158, 76]
```

### Its ghost before it is placed

Before a player places a print, a game shows where it would go: its ghost, see-through, tinted green where it fits and red where it would land in something solid, and outlined. The ghost is the print itself in its own colours, tinted, so a player sees the piece they are about to build. Where the ground or a wall is in front of it, it still shows, fainter, so a piece half sunk in a slope shows how far it goes in. It fits where none of its voxels would land in a solid voxel of any Voxel Volume it reaches, endless or fixed-size, each of the volume's voxels looked at:

```csharp
public VoxelPrint Wall;
public VoxelVolume Course;
float turn;

// Each frame while building: the wall where the player aims, built on a click if it fits.
if (Voxels.Raycast(camera.Position, camera.Forward, out var hit, 12f))
{
    var at = hit.Point + hit.Normal * 0.01f;
    Voxels.Ghost(Wall, at, turn);
    if (Input.Pressed(build) && Voxels.PrintFits(Wall, at, turn)) Voxels.Print(Wall, at, turn);

    // Fitted in one volume alone.
    Voxels.Ghost(Course, Wall, at, new Vector3(0f, turn, 0f));
}
```

A game with rules of its own for where a piece goes, such as only on its own land, says green or red itself, and a `VoxelGhostLook` sets the rest of how it looks:

```csharp
Voxels.Ghost(Wall, at, new Vector3(0f, turn, 0f), VoxelGhostLook.Placing(onOwnLand));

// A faint blue ghost with a white outline three pixels wide.
var look = new VoxelGhostLook { Tint = new Color(0.3f, 0.6f, 1f), Opacity = 0.3f, Outline = Color.White, OutlineWidth = 3f };
Voxels.Ghost(Wall, at, new Vector3(0f, turn, 0f), look);
```

| Setting | What it does | Unless given |
|---|---|---|
| `Tint` | The colour it is tinted | Green where it fits, red where not |
| `TintAmount` | How much of the tint it takes over its own colours, 0 to 1 | 0.6 |
| `Opacity` | How much it hides what is behind it, 0 to 1 | 0.5 |
| `Behind` | How much of it shows where the scene is in front of it, times its opacity | 0.35 |
| `OutlineWidth` | Its outline's width in pixels, up to 4; 0 for none | 2 |
| `Outline` | Its outline's colour | Its tint's |

A ghost lasts the frame it is drawn in, so a script draws it each frame; up to 16 are drawn at once, the nearest first. The first frame a print is asked of, it is read, and `PrintFits` says false until then. Whether it fits is found again only when the print is moved or turned, or a volume changes. A ghost is this machine's alone: nothing of it is saved or sent to other players. `vox editor call voxels.ghost` shows one for a few seconds, takes the same look, and says whether it fits and how many solid voxels it would land in:

```
vox editor call voxels.ghost '{ "print": "Models/Crate.voxprint", "at": [12, 24, 9], "turn": 30, "seconds": 5 }'
```

A print larger than 256 voxels a side is drawn from a copy of it halved until it fits, and all the ghosts drawn at once have up to 262,144 faces between them, a print with more drawn halved too. Whether it fits is still asked of its own voxels.

### Far off, and the GPU's memory

A print's voxels go to the GPU only where a ring of the volume makes columns near it. Each ring holds the voxels of the prints whose edits reach round its window, half a window further each way, and a record of nothing for the rest; moving on past that, it takes in those it has come to in place of those it left. A coarser ring holds each print at its own voxels: halved once for each time its voxels are twice the finest's, each voxel of the half solid where any of the eight it is made of is, in the colour most of them are, so a wall or a pole a voxel thick still shows from far off.

Greywater Basin prints 1,496 kinds of print, 1.87 GB of voxels at 16 a metre, which every ring held before. From the start of its level its six rings hold 169 MB of them, 119 MB of that in the full detail. Where every print is near, as in a town the full detail reaches all of, the halves the coarser rings hold come to an eighth more than the prints themselves.

## What it doesn't do yet

- In a volume of a set size nothing a print hangs over comes loose, and a ghost's fit is checked against endless volumes alone.
