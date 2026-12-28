---
order: 9
---

A **Box Model** is a model built of boxes, with pixels on every face, made for the blocky look of [[Block Worlds]]: animals, monsters, villagers, tools. Its boxes hang from **bones**, so a leg or a head can turn, and it keeps its own pixels, so one `.boxmodel` file is the whole model.

To the rest of the engine a box model is a model like any other. You place it, draw it with a Model Renderer, attach things to its bones and build it into your game the same way as a `.glb`; see [[Models]].

## Making a box model

Right-click in the Project panel and choose **Models ▸ Box Model**. You get a grey block one block across, standing on the ground, with one bone called `Body`.

Select it to see it in the Inspector. Drag the preview to turn it. The **Box Model** section shows how it is measured and what it is made of:

| Row | What it shows |
| --- | --- |
| Scale | How many of the model's pixels make one metre, the side of a block at its usual size |
| Sheet | The size of the picture its faces are cut from, in pixels |
| Bones | How many bones it has |
| Boxes | How many boxes it has |

Drag the file into the Scene view or the Hierarchy to place it, as you would any model.

## The Model window

Double-click a box model in the Project panel to open it in the **Model** window. You can also show the window from the command palette with **Show Model**.

On the left is a tree of the model's **bones**. Each bone holds its **boxes** and the bones that hang from it. On the right the model stands on a floor marked off in blocks, with each block's pixels showing faintly, so you can see how big a box is.

### Looking around

| Do this | To |
| --- | --- |
| Drag in the view | Turn the camera round the model |
| Drag with the middle button | Move the camera sideways and up |
| Turn the wheel | Move the camera nearer or further |
| Press **F**, or click **Frame** | Look at the whole model |

### Picking

Click a box in the view to pick it, or click a bone or a box in the tree. What is picked is outlined, its row is lit in the tree, and the Inspector shows its numbers. Click the floor to pick nothing; the Inspector then shows the model itself.

### Building

The bar along the top changes the model:

| Button | What it does |
| --- | --- |
| Add Bone | Adds a bone under the bone that is picked, or at the top when nothing is picked |
| Add Box | Adds a small box to the bone that is picked, and gives it room of its own on the sheet |
| Duplicate | Copies what is picked: a box, or a bone with everything under it. **Ctrl+D** does the same |
| Mirror | Copies what is picked to the other side of the body. A bone called `LeftArm` gives one called `RightArm`, and a copied box uses the same pixels turned over |
| Delete | Takes out what is picked. A bone goes with everything under it. The **Delete** key does the same |
| Pivot Only | While this is on, moving a bone moves only the point it turns about, and its boxes stay where they are |

### Bones made for you

You can build a whole model on one bone and let the editor work out its bones afterwards. Click **Make Bones**, and the editor looks at where the boxes are:

- the box that most others touch is the **Body**
- boxes standing on the ground under or beside the body are **legs**
- tall boxes at the body's sides are **arms**, and flat ones are **wings**
- the largest box on top of the body, or in front of it, is the **Head**
- a box behind the body is the **Tail**
- every other box goes to the part it is nearest, so a snout goes with the head

Each part gets a bone that turns where it meets the body: a leg at its hip, an arm at its shoulder, a head at its neck. The bones are named for what they are and where they are, such as `Head`, `LeftArm` or `BackRightLeg`, and nothing moves in the view.

Make Bones replaces the bones the model had. If it guesses a part wrong, undo it, or pick the bone and change its **Role** in the Inspector.

**Add Joint** cuts the picked box in two across its longest side and hangs the far half from a new bone at the cut. Use it on a leg to give it a knee, or on an arm for an elbow. Each half keeps the pixels it showed.

In the tree, drag a bone onto another bone to hang it from that bone, or drag a box onto a bone to give it to that bone. Nothing moves in the view when you do: only what it hangs from changes.

### Moving and sizing

What is picked has three arrows, red for X, green for Y and blue for Z. Drag the end of an arrow to move it along that line. A box also has a small knob on each face. Drag a knob to move that face in or out, which makes the box bigger or smaller.

Everything moves a whole pixel at a time, so boxes always line up with each other's pixels.

### In the Inspector

A picked **bone** shows:

| Row | What it is |
| --- | --- |
| Name | What the bone is called. Press Enter to rename it |
| Role | The part of the body it moves: None, Body, Head, Leg, Arm, Tail or Wing. What animates the model goes by this, not by the bone's name |
| Pivot | The point it turns about, in pixels from its parent's pivot |
| Rotation | How it stands when nothing poses it, in degrees |

A picked **box** shows:

| Row | What it is |
| --- | --- |
| Position | Its lowest corner, in pixels from its bone's pivot |
| Size | How many pixels it measures each way |
| Rotation | How it is turned about its own middle, in degrees |
| Sheet | Where its unfolded faces start on the sheet |
| Mirror | Turns its unfolded faces over from left to right |
| Inflate | How far its faces stand out past its size, in pixels |
| Layer | Whether the box has a layer of raised pixels |
| Height | How far the layer's pixels stand out, in pixels |

Under either, **Model** has what belongs to the whole model:

| Row | What it is |
| --- | --- |
| Wind bend | How far the model bends in the wind and away from what walks through it, as a plant: 1 to 2 for grass, less for a tree, 0 for anything that is not a plant (see [[Wind#Plants of cubes]]) |

### Sculpting with cubes

A plain box is six flat faces. For rounded and stepped shapes, such as hair, ears, hands, leaves or the crown of a tree, make a box of small **cubes** instead and shape it one cube at a time. Each cube is one pixel across and one colour.

Click **Sculpt** in the bar, then press on the model.

| Tool | What it does |
| --- | --- |
| Add | Puts a cube against the face under the pointer, in the colour you have picked |
| Remove | Takes out the cube under the pointer |
| Paint | Colours the cube under the pointer |
| Pick | Takes the colour of the cube under the pointer to sculpt with |

The first time you sculpt on a plain box it becomes a box of cubes that looks the same: as many cubes as it had pixels each way, each taking the colour painted on the nearest face. From then on its shape is its cubes.

Drag to work along a surface. One stroke adds one layer of cubes or takes one layer away, however long you hold it, so you never dig a hole by mistake. A cube added past the edge of the box makes the box bigger to hold it, up to 256 cubes a side. The face you are over is marked with a white square.

A sculpted box can be up to 256 cubes each way, for finely detailed models. Detail costs what it draws: a box shows only its outside faces, those side by side of one colour joined into one, but a rounded shape 256 cubes across still has hundreds of thousands of corners, and an animated model's corners are shared with every other animated model in view. Keep the finest detail for things there are few of, such as a ship or a boss, and smaller boxes for crowds.

The large square in the bar is the colour you sculpt with, and the small squares are the colours the model's cubes already use. **Symmetry** does the same to the other side of the body.

In **Shape** mode a box of cubes is moved, turned and sized like any box. Making it smaller cuts cubes off. **Voxels** in the Inspector turns a box into cubes, or back into a plain box of the same size, which loses its cubes.

A box of cubes has no faces on the sheet and no raised layer. **Mirror**, **Duplicate** and **Add Joint** work on it as on any box, and everything that animates the model moves it with its bone.

A good way to build a creature in this style is one box of cubes for each part that moves: head, body, each arm and leg. Then **Make Bones** hangs each from its own bone.

Characters read best with small cubes and a tone for each part: `samples/Wasteland` has two chibi soldiers 128 cubes and 1.9 m tall, 67 cubes to a block, about 128,000 cubes each. Each plate, pouch and strap is a shape of its own that takes one shade of its colour, with a few cubes picking another, so the figure reads as panels rather than as speckled cubes. Their bones are named as a humanoid rig names them (Hips, Spine, Chest, Neck, Head, LeftUpperArm, LeftForearm, LeftHand, LeftThigh and so on), and their hands have four fingers and a thumb closed round the grips of their guns. They are made by `Characters/make_soldiers.py`, a script that adds cubes in shapes (straight-sided blocks with their corners cut and edges a shade lighter, domes stepped in blocks, raised plates, and rods for straps and barrels; straight sides rather than curves, which cubes turn into staircases), poses the arms so each hand lands on its grip, and writes the `.boxmodel` files, so they can be made again with changes. They can still be changed by hand in the Model window afterwards, though running the script again replaces those changes. See [[Mob Motion#Characters that hold something]] for how they hold and aim their guns.

### Plants and trees

Flowers, bushes, mushrooms and trees are box models too. Sculpt one, usually on a single bone, and use it like any model:

- Drag it into the Scene view to stand one in your level. On a [[Block Worlds|Block World]] it lands on the blocks.
- Give it to a [[Foliage]] to grow many of it, and paint them onto the ground or onto a Block World's blocks (see [[Painting and Cutting Plants]]). A box model's mesh is `Plants/Oak.boxmodel#mesh0.0` and its material `Plants/Oak.boxmodel#material0`.
- Pick it on a Block World's **Add plant** row, and the world grows it by itself wherever its ground suits (see [[Block Worlds#Plants a world grows]]). That row also has six plants to start from, a grass tuft, a flower, a bush, a rock, a tree and a pine, each a box model you can open and reshape.

Small plants read well at 8 pixels per block and trees at 4: larger cubes, and far fewer of them to draw.

Give a plant a **Wind bend** and it sways in the wind and bends away from whoever walks through it (see [[Wind#Plants of cubes]]). A plant bends from its foot, so stand it at height 0 on its bone.

### Painting

Click **Paint** in the bar to paint the model's pixels. The bar changes to the painting tools, and the model's **sheet** shows flat beside the model, with the part each box's faces take outlined.

Press on the model to paint the pixel under the pointer, and drag to paint along a line. The pixel you are over is marked with a white square. You can paint on the flat sheet the same way, which is the easy way to reach faces that are hidden on the model. Dragging from the floor, off the model, still turns the camera.

| Tool | What it does |
| --- | --- |
| Pencil | Paints pixels in the colour you have picked |
| Eraser | Makes pixels into holes you can see through |
| Fill | Paints the whole area of one colour under the pointer, no further than the face you pressed |
| Pick | Takes the colour under the pointer to paint with |

The large square beside the tools is the colour you paint with. Click it to open the colour picker, and click it again to put the picker away. The small squares after it are the colours the sheet already uses, most used first. Click one to paint with it again.

**Tint**, **Tint 2**, **Tint 3** and **Own** say which of an Obj's tints the colour painted with takes, for every pixel and cube of that colour. Every colour takes the first until told otherwise; **Own** keeps it as painted, as a buckle on a coat dyed any colour. See [[Tints and Parts]]. Sculpting has the same choice for the cubes' colours.

**Glow** makes the colour painted with glow, every pixel and cube of it, with no material to make: a gun's magazine, its muzzle, a lantern's flame or a creature's eyes. Type how bright: 1 is as bright as the colour itself, 4 four times as bright, 0 not at all. Bright glow spills **bloom** round it, as a glowing material's does. Beside it, **Steady**, **Pulse**, **Breathe** or **Flicker** makes the glow move, and the number after it is how many times a second it goes round (see [[Materials#Making a material glow]]). A glowing colour keeps its own colour under an Obj's tints, as **Own** does, unless you pick a tint for it, and then its glow takes the tint too. Sculpting has the same choice for the cubes' colours.

A glowing colour lights nothing round it. For a muzzle flash that lights the walls, put a **Point Light** on a bone such as `Muzzle` (see [[Bone Attachments]] and [[Lights]]). From far off the glow stays: where cubes are drawn larger, a larger cube with any glowing cube in it glows.

**Symmetry** makes a stroke on the model paint the other side of the body as well, so a face or a pattern stays even.

**Lay Out** gives every box room of its own on the sheet and moves its pixels with it. Use it after you have made boxes bigger or added boxes where the sheet was full, when two boxes show the same pixels by mistake. Boxes that share their pixels on purpose, such as a mirrored arm, still share them. The sheet doubles in size when it is too small.

One stroke is one step to undo.

### A raised layer

A box can carry a **layer**: a second set of pixels over its own. Every pixel you paint on the layer stands out from the box as a small block, so hair, a hat brim, a collar or armour has real depth and catches the light, and you still only paint pixels.

1. Pick the box and turn on **Layer** in the Inspector. The layer gets room of its own on the sheet.
2. Click **Paint**, then turn on **Layer** in the bar.
3. Paint on the model. Your strokes now go to the layer of the box under the pointer, and each pixel rises as you paint it. Use the **Eraser** to take pixels off again.

Turn **Layer** off in the bar to paint the box's own pixels again. You can also paint a layer directly on the flat sheet, where its faces are outlined like any others.

**Height** in the Inspector is how far the layer's pixels stand out, in pixels. 1 is a good start. At 0 the layer lies flat on the box, like a sticker.

A layer costs nothing where it has no pixels, and pixels next to each other share their faces. From far away, where single pixels cannot be seen, the engine draws each layer as a flat picture instead, so a crowd of creatures stays cheap.

### Clips made with keys

A box model can carry **clips**: short animations you make yourself, for what [[Mob Motion]] does not do. A wave, a bite, a lid opening.

Click **Animate** in the bar. A timeline opens under the model.

1. Click **New Clip**. A clip starts one second long and loops. Give it a **Name** and a **Length** in the timeline's bar.
2. Click a part of the model to pick its bone. Three rings appear round the bone's pivot, one for each of its axes.
3. Click on the timeline to choose a moment.
4. Drag a ring to turn the bone. That makes a **key**: how the bone stands at that moment. Between two keys the bone goes from one to the other.
5. Click **Play** to watch the clip.

Each bone with keys has a row on the timeline, and each key is a dot on it. Drag a dot to move the key to another moment. Keys stand on steps of 0.05 seconds.

| Button | What it does |
| --- | --- |
| Key | Keys the picked bone as it stands at the moment shown. Use it to hold a pose until a later key |
| Remove Key | Takes away the picked bone's key at the moment shown. The Delete key does the same |
| Loop | The clip goes on from its last key round to its first, so a walk needs no key at its end to match its start |
| Delete Clip | Takes the clip shown out of the model |
| Glow | How brightly the model glows at the moment shown: 1 as made, 0 dark, 3 three times as bright. Typing a number keys it there; the glow keys are orange dots along the strip of times |
| Remove Glow Key | Takes away the glow key at the moment shown |

A clip's glow keys turn the whole model's glow up and down, its glowing colours and any glowing material alike: a muzzle that flashes as the gun fires, eyes that open and close. Between two glow keys it goes from one to the other. A clip with no glow keys leaves the glow be.

With a bone picked, the Inspector has a **Key** section. It shows the bone at the moment shown, and typing in a row keys the bone there:

| Row | What it does |
| --- | --- |
| Rotation | How far the bone is turned from rest, in degrees about X, Y and Z |
| Position | How far its pivot is moved from rest, in pixels |
| Scale | How large the bone and everything under it is. 1 is as built |
| Ease | How the bone goes on to the next key: **Linear** straight there, **Smooth** in a curve through the keys either side, **Step** held until the next key |

Only the bones that move need keys. A bone with none stays at rest.

A box model's clips are clips like any model's (see [[Animation Clips]]). Open the model out in the Project panel to see them, and give one to an [[Animator]] to play it in your level.

Going back to **Shape** puts the model at rest. Renaming a bone keeps its keys.

### Which bone moves each cube

Click **Rig** in the bar to see which bone moves each cube, and to put right cubes that follow the wrong one: an ear that stays behind as the head turns, or a lip stuck to a tooth. Every cube is shown in the colour of the bone that moves it most, and the same colour marks the bone in the tree.

Mistakes show when the model moves, so the timeline is there too. Pick a clip and a moment where something looks wrong, and brush on the model as it stands then.

1. Pick the bone the cubes should follow, in the tree, or with **Pick** on a cube that already follows it.
2. Choose **Give** and brush over the cubes that are wrong. The ring round the pointer shows how far the brush reaches.

| Tool | What it does |
| --- | --- |
| Give | Gives the cubes you brush to the bone picked |
| Smooth | Evens out what moves the cubes you brush, so a hard fold becomes a soft bend |
| Part | Cubes of different bones come apart as they move, as lips and teeth should, in place of stretching between them |
| Join | Has them stretch between each other again |
| Pick | Picks the bone that moves the cube you press |

**Size** is how far the brush reaches, in cubes. **Strength** is how much of the way **Give** goes: 1 gives a cube to the bone alone, 0.5 half way. **One Bone** keeps a stroke to the cubes of the bone it began on, so you can do one lip without touching the other. **Symmetry** does the other side of the body too, with the bone on that side. **Weights** shows how much the picked bone moves each cube, from dark for not at all to orange for all of it.

Cubes that stretch keep their place and only change bones. A cube of a box that moves whole goes to a box on the other bone, standing where it stood. A plain box goes whole.

### The sheet as a picture

To paint a sheet in another program, click **Save Sheet** in the Paint bar. The sheet is written beside the model as a picture, `Fox Sheet.png` for `Fox.boxmodel`, in place of one saved before, and shows in the Project panel. It has the sheet's own pixels, holes see-through, laid out as the faces are.

To bring a picture back, drag it from the Project panel onto the flat sheet. The sheet takes its pixels, one step to undo. A picture of another size makes the sheet that size, every face where it was on it, so a picture twice as large leaves the faces in its upper left quarter.

Tools reach both through `vox editor call box_model.sheet_save` and `box_model.sheet_load` (see [[Driving the Editor from a Terminal]]).

A picture of the sheet's layout can also stand in for the sheet on one Obj, so one model wears many faces or patterns. See [[Tints and Parts#Another sheet or material]].

### Undo and saving

**Ctrl+Z** and **Ctrl+Y** undo and redo changes to the model while the Model window is the one you last clicked in. One drag is one step.

There is nothing to save by hand. The file is written each time you let go, and every Obj drawing the model in your level shows the change straight away.

You can still edit the file as text if you like. Save it, come back to the editor, and the Model window and everything drawing the model show it as the file now has it.

## How a box model is measured

Everything in a box model is measured in its own **pixels**. With 16 pixels per block, a box 8 pixels wide is half a block wide, and each pixel on its faces is a square one sixteenth of a block across. Keeping every model at the same pixels per block makes them all look as if they belong to the same world.

The model looks along +Z. Its **front** faces are the ones at +Z, its **right** is +X, and its feet stand at height 0.

Pixels are drawn sharp: each one is a square of a single colour however close the camera is. A pixel less than half solid is a hole you can see through.

## The file

A `.boxmodel` file is text:

```toml
pixels_per_block = 16
wind_bend = 0.5        # a plant's: left out for anything else
sheet = [64, 32]
pixels = "…"

[[bones]]
name = "Body"
pivot = [0.0, 12.0, 0.0]

[[bones.boxes]]
from = [-4.0, 0.0, -2.0]
size = [8, 12, 4]
uv = [16, 16]

[[bones]]
name = "Head"
parent = "Body"
pivot = [0.0, 12.0, 0.0]

[[bones.boxes]]
from = [-4.0, 0.0, -4.0]
size = [8, 8, 8]
uv = [0, 0]
```

### The sheet

| Setting | What it does |
| --- | --- |
| `pixels_per_block` | How many pixels make a metre. 16 when left out |
| `sheet` | The sheet's width and height in pixels, up to 1024 each |
| `pixels` | The sheet's pixels, packed small. Left out, the sheet is white |

The pixels are written by the engine, not by hand. A sheet with 256 colours or fewer is kept as a list of its colours and one byte for each pixel, then compressed, so a whole character's pixels are a line or two of text.

### Bones

Each `[[bones]]` table is one bone. A bone has to come after its parent in the file.

| Setting | What it does |
| --- | --- |
| `name` | What the bone is called. No two bones share a name |
| `role` | The part of the body it moves: `body`, `head`, `leg`, `arm`, `tail` or `wing`. Left out for a bone that is none of them |
| `parent` | The bone it hangs from, by name. Left out, the bone hangs from the model itself |
| `pivot` | The point the bone turns about, in pixels from its parent's pivot, or from the model's feet when it has no parent |
| `rotation` | How the bone stands when nothing poses it, in degrees about X, Y and Z |

Put a pivot where the joint is: a leg's at the hip, a head's where the neck meets the body. Moving a bone moves its boxes and every bone under it.

### Boxes

Each `[[bones.boxes]]` table under a bone is one box carried by that bone.

| Setting | What it does |
| --- | --- |
| `from` | The box's lowest corner, in pixels from its bone's pivot |
| `size` | How many pixels it measures along X, Y and Z |
| `uv` | Where its faces are on the sheet, laid out as the box unfolded (see below) |
| `mirror` | Turns the unfolded layout over from left to right, so a left arm can share the right arm's pixels |
| `faces` | A place on the sheet for each face, in place of `uv` |
| `inflate` | How many pixels each face stands out past the box's size. Its pixels stretch to fit. For clothes over a body |
| `rotation` | How the box is turned about its own middle, in degrees |

| `layer` | A raised layer over the box: where its faces are on the sheet, as `uv` or `faces`, and its `height` in pixels, 1 when left out |

A box with a size of 0 along one axis is a flat sheet with two sides, good for hair, ears and cloth.

A layer is written under its box:

```toml
[[bones.boxes]]
from = [-4.0, 0.0, -4.0]
size = [8, 8, 8]
uv = [0, 0]

[bones.boxes.layer]
uv = [32, 0]
height = 1.0
```

### A box unfolded on the sheet

With `uv`, a box's six faces sit together on the sheet as if the box were cut open and laid flat. `uv` is the upper left corner of the whole layout. For a box `w` wide, `h` high and `d` deep:

```text
        ┌───────┬────────┐
        │  top  │ bottom │   d pixels high
┌───────┼───────┼────────┼───────┐
│ right │ front │  left  │ back  │   h pixels high
└───────┴───────┴────────┴───────┘
    d       w        d       w
```

The layout is `2 × (w + d)` pixels wide and `d + h` high. The four sides run round the box in order, so pixels next to each other on the sheet are next to each other on the model.

### A place for each face

With `faces`, each face has its own rectangle on the sheet: its left, top, right and bottom edges in pixels. A face you leave out is not drawn.

```toml
[[bones.boxes]]
from = [-4.0, 0.0, 0.0]
size = [8, 8, 0]
faces = { front = [0, 0, 8, 8], back = [8, 0, 16, 8] }
```

Writing the right edge before the left, or the bottom before the top, draws the face turned over.

### Cubes

A box sculpted from cubes has `voxels` in place of `uv` or `faces`, and the model has a `palette` its cubes take their colours from:

```toml
palette = ["e25454", "f0c8a0"]

[[bones.boxes]]
from = [-5.0, 0.0, -5.0]
size = [10, 10, 10]
voxels = "…"
```

| Setting | What it does |
| --- | --- |
| `palette` | The colours of the model's cubes, each as `rrggbb`, up to 255. Change one here and every cube of that colour changes |
| `tints` | Which tint each colour of the model's pixels and cubes takes, where it is not the first: `"second"`, `"third"`, or `"none"` to keep its own colour (see [[Tints and Parts]]) |
| `voxels` | The box's cubes, one for each pixel of its `size`, packed as text. Each side is from 1 to 256 |
| `bends` | What moves each cube of a box that stretches between bones: up to four bones and how much each does, packed as text. Left out for a box that moves whole with its bone |

### Glowing colours

The `[glow]` table names the colours that glow, as `[tints]` does. A number alone is a steady glow of that strength, 1 as bright as the colour itself, up to 64. A table says how it moves too:

```toml
[glow]
ff8c1a = 4.0
ffb347 = { strength = 6.0, glow = "breathe", speed = 0.5 }
```

| Setting | What it does |
| --- | --- |
| `strength` | How brightly the colour glows. 1 is as bright as the colour itself |
| `glow` | How it moves: `steady`, `pulse`, `breathe` or `flicker`. Left out, steady |
| `speed` | How many times a second it goes round, when it moves. Left out, 1 |

A glowing colour keeps its own colour under an Obj's tints. Name it in `[tints]` as `"first"`, `"second"` or `"third"` to have it take one.

### Clips

Each `[[clips]]` table is one clip, and each `[[clips.bones]]` table under it holds one bone's keys:

```toml
[[clips]]
name = "Wave"
length = 1.0
looping = true

[[clips.bones]]
bone = "RightArm"
times = [0.0, 0.5]
rotation = [[0.0, 0.0, 0.0], [0.0, 0.0, -120.0]]
```

| Setting | What it does |
| --- | --- |
| `name` | What the clip is called. No two clips share a name |
| `length` | How long it lasts, in seconds, up to 60 |
| `looping` | `true` for a clip that goes round from its last key to its first. Left out, it holds at its ends |
| `bone` | The bone these keys move, by name |
| `times` | When each key is, in seconds from the clip's start |
| `rotation` | For each key, how far the bone is turned from rest, in degrees. Left out when no key turns it |
| `move` | For each key, how far the bone's pivot is moved, in pixels. Left out when no key moves it |
| `scale` | For each key, how large the bone is. Left out when every key leaves it at 1 |
| `ease` | For each key, how the bone goes on to the next: `linear`, `smooth` or `step`. Left out when every key is `linear` |

A clip's glow keys are a `[clips.glow]` table under it, with `times`, a `glow` for each, and an `ease` for each where any is not `linear`:

```toml
[clips.glow]
times = [0.0, 0.05, 0.3]
glow = [1.0, 4.0, 1.0]
```

### What it was made from

A box model made from an animated model ends with a `made_from` table: the model, the files its clips came from, the settings it was made with, and `changed = true` once you have changed it by hand. **Make Again…** reads it. The game does not use it, so you can delete the table.

## Colours for each Obj

Every Obj drawing a box model can tint it a colour of its own, which multiplies its pixels and its cubes alike and keeps them sharp, near and far. Build a part grey, and one model does for every skin, hair or dye colour. See [[Tints and Parts]].

## Glow from scripts

An Obj's Model Renderer has a **Glow**, 1 as made, which multiplies everything its model gives off: a box model's glowing colours and any glowing material. Set it in the Inspector, or from a script, so a gun dims when it runs dry or flashes when it fires:

```csharp
var gun = Obj.Model;
gun.Glow = rounds == 0 ? 0.2f : 1f;
```

A clip the Obj plays may key the glow too, which multiplies this. The same Glow is the `glow` field of the Model Renderer for `vox editor call obj.set` and `vox mcp`, and `box_model.glow` has a colour of a box model glow, so a tool can do everything the window does.

## Bones and animation

A box model's bones are a skeleton like any animated model's, and every box moves whole with its bone. So what works on a model's bones works here: [[Bone Attachments]] for things held or worn, scripts that read and turn bones (see [[Bones in Scripts]]), and an [[Animator]] playing the model's own clips.

To make one walk, add a [[Mob Motion]] to the Obj that draws it, and a [[Block Mobs|Block Mob]] to have it find its own way through a Block World. It animates the model from how the Obj moves, using the roles of its bones. The Model window's **Motion** mode shows the same motion on the model while you build it.

## Box models from animated models

An animal or character you bought or downloaded with its animations can become a box model of cubes that still plays its own clips. Right-click a rigged model (`.gltf`, `.glb` or `.fbx`) in the Project panel and choose **Make Box Model…**. The **Box Maker** window opens on it, already filled in, so **Make** alone gives a good one. The box model is made on a thread of its own while you go on working, and saved beside the model with the model's name: `Fox.fbx` gives `Fox.boxmodel`. It is selected once it is made.

What you get:

- **Cubes.** The model is filled with cubes, 32 across its longest side, in the pose its skeleton was fitted to it in, which is how it was modelled: wings open, legs apart. It stands that way while no clip plays. It is solid all through, unless you give it [[#Hollow models|walls]], and coloured from its pictures, as a [[Voxel Prints|Voxel Print]] is. Its colours are cut down to the 32 that stand for it best.
- **Its skeleton.** Every bone of the model becomes a bone of the box model, with the same name and parent, and turning about the point where the model's bone stood. Each bone carries its cubes as one sculpted box (see [[#Sculpting with cubes]]).
- **Cubes that stretch.** Each cube on the outside keeps the bones that move the model's skin there, up to four, and how much each does. Cubes side by side share their corners, so where a joint bends or a wing opens the cubes between stretch, as the triangles of the model do, and no gap opens. Where one bone moves everything, as in a head or a claw, the cubes keep their shape. Parts that only touch, such as the lips of a shut mouth or a folded wing lying on the body, come apart as they move. A part with no skin, such as antlers that are a mesh of their own, goes with the bone of the skin nearest it.
- **Its clips.** Every clip of the model comes across as a clip of the box model, keyed every twentieth of a second where it changes. They play on an [[Animator]] by name, and you can change them in the Model window like any clip. A clip that ends as it starts loops.
- **Clips from the files beside it.** Packs often keep each animation in a file of its own, such as `Fox_Run.fbx` and `Fox_Idle.fbx` next to `Fox.fbx`. Model files in the same folder named as the model and then a `_`, `-` or space bring their clips too, so `Fox_Run.fbx` does but `FoxCorgi.fbx` does not. So do files in a folder next to it, such as `Fox/Animations` beside `Fox/Models`. Their bones are matched by name, and a file holding one clip names it: `Fox_Run`. They play on the box model as an [[Animator]] plays them on the model itself, down to the feathers drawn in under a folded wing (see [[Animation Clips]]). A clip that moves the bones just as one already brought is left out, so another model beside it, such as the same character in other colours, brings nothing. Where the model's own file holds one of the pack's moves under a name like `Take 001` or `Scene`, that clip takes the name of the move's file.
- **Roles.** Bones get roles from their names, so [[Mob Motion]] and [[Block Mobs|Block Mob]] can walk the box model without clips. Names with leg, thigh, foot or paw become legs; arm, hand or shoulder arms; and so on for the head, tail, wings and body. A front limb named as an arm that reaches the ground becomes a leg, as on a four-legged animal, and one that reaches out further than the body stands tall a wing.

32 cubes across suits a stocky animal seen from afar. A slim one keeps its legs and face better at 64 to 96, and a large creature with wings, horns and claws keeps its detail at 256 to 512: its size is measured across its wings, so its head has far fewer cubes than the number says. A character that carries effects such as sword trails in its file is measured across them too: give it so many cubes a metre instead. Try a few sizes side by side and keep the one that reads best at the distance it is seen from. Making one takes a few seconds even at 512.

### The Box Maker window

| Section | What it sets |
| --- | --- |
| Model | The model, and where its box model is kept |
| Cubes | How many cubes and colours, how thick the walls are, whether cubes stretch, and whether bones take roles |
| Eyes | Whether eyes are found, and where they are if you place them yourself |
| Meshes | What becomes of each mesh of the model: **Body**, **Item** or **Left Out** |
| Items from Other Files | Models of their own to make into items, and the bone each goes on |
| Bones | Bones to merge, hang elsewhere, rename or move, and meshes that follow the wrong one |
| Shapes | How much of each of the model's other shapes it is made in, and which stay live |
| Clips | The files whose clips come too |
| Pictures | A picture for each part, for a pack that keeps them beside the model, and whether it has gaps |
| Skins | Other sets of pictures, for an Obj to change into |

Once the box model is made, the button reads **Make Again**. Change a setting and press it to make the box model anew over the last one. A box model keeps what it was made from, so you can come back to it another day: right-click it in the Project panel and choose **Make Again…**, or press **Make Again…** in the Model window's Rig bar.

Making it again replaces what you changed by hand in the Model window. The window says so first, and the button reads **Replace** until you press it again. So settle the bones here first, and put single cubes right after.

### Eyes

An animal's eyes are often painted on its skin and only a cube or two wide. Averaged with the fur round them they would wash out, so the Box Maker looks for them: a small dark patch, the same on both sides of the head. It colours their cubes from a closer look, and shows a very small eye up to twice its size so its pupil is still there.

It needs a bone with the **Head** role, and it leaves the model alone where it is not sure, as on a striped face or one with dark nostrils. After you make the model, **Found** under **Eyes** says how many it used. To move them, press **Change Those Found**. Where it found none, press **Add an Eye** and type where the eye is, in metres with the model at rest, and how wide. The second one starts opposite the first.

Turn **Find Eyes** off for a model whose markings are taken for eyes.

### Feathers, hair and torn edges

Packs draw feathers, hair and ragged cloth on flat pieces whose picture is see-through between the strands. Turn on **Gaps** under that picture, and no cubes are made where it is see-through. A tuft that hangs by a few thin hairs stays joined, and crumbs of a few loose cubes at a feather's edge are left out. Leave it off for a picture that keeps something else in its alpha, such as how much it shines, or parts of the model will be missing. A part with gaps has them in every skin.

### Hollow models

A model is solid all through, which is what you want for an animal. For an egg, a vase or a helmet, set **Walls** to how many cubes thick it should be. Two or three make a shell that breaks into curved pieces when a clip opens it. 0 is solid.

### Changing the bones

A box model has the bones its model came with, which are not always the ones you want. Under **Bones**, press **Change a Bone**, pick it, and set what should be different:

| Row | What it does |
| --- | --- |
| Merge Into | Gives its cubes to another bone and leaves it out. Use it for twist bones, and for fingers or toes you will never move on their own |
| Name | What it is called in the box model |
| Under | The bone it hangs from |
| Role | The part of the body it moves, in place of what its name says |
| Pivot Moved | How far the point it turns about is moved, in metres |

The clips are baked afterwards, so they still move the cubes as they moved the model.

When a whole mesh follows the wrong bone, as antlers that stay behind when the head turns, press **Put a Mesh on a Bone** and pick the mesh and the bone it should follow. When only some cubes are wrong, use [[#Which bone moves each cube|Rig]] in the Model window.

### Saddles, armour and other things to wear

A model's file often holds what it wears as meshes of their own: a horse with its saddle and reins, a moose with its antlers. The window's **Meshes** section lists them all. Set one to **Item** and it becomes a box model of its own, on the same skeleton and in cubes of the same size, for a game to put on and take off. Two meshes given the same item name make one item. A saddle and reins set to **Item** on `Horse.fbx` give `Horse.boxmodel` with a bare back, and `Horse Saddle.boxmodel` and `Horse Reins.boxmodel` beside it. **Left Out** makes the box model without the mesh.

Packs often hide spare parts in an FBX file: armour, a second mane, other antlers. They are not drawn on the model, but the window lists them as hidden, and they start as **Left Out**. Set one to **Item** or **Body** to use it.

Two other kinds of mesh start as **Left Out**, as they would cover the model in extra cubes: collision meshes, whose names start with `UCX_`, `UBX_`, `USP_` or `UCP_`, and lower-detail copies, named `_LOD1` and on beside a `_LOD0`.

A part kept in a file of its own goes under **Items from Other Files**. If its bones have the names of the model's, it follows them. If not, pick the bone it goes on under **On** and set its position, rotation and scale from that bone.

To dress the horse, give it an Obj under it for each item, with a Model Renderer that draws the item and has **Follow parent** ticked. The item then moves with every clip the horse plays, bone by bone, and bends as its back does. Turn the Obj's **Active** off and on to take it off and put it on, from a script too:

```csharp
public sealed class Tack : Behaviour
{
	public Obj Saddle;

	public void SaddleUp(bool on)
	{
		Saddle.Active = on;
	}
}
```

To swap one saddle for another, set the model its Model Renderer draws, as in [[Tints and Parts#A character made of parts]].

### Longer horns, fatter bellies and blinks

Many models come with other shapes they can take: longer horns, spikes down the back, a fat belly, a blink. The window lists them under **Shapes**, each with a slider and a **Live** box.

- **The slider** makes the box model in that shape. The cubes are filled in after the skin has moved, so they stay square and even. Use it to make several animals from one file, each saved under a name of its own.
- **Live** keeps the shape for later. The Obj that draws the box model then has a slider for it in its **Model Renderer**, and scripts and clips set it as any [[Blend Shapes|blend shape]]. The cubes stretch to it, so a shape that grows far, such as long horns from short ones, shows long cubes. **All Live** keeps every shape.

```csharp
Obj.Model.SetBlendShape("Horns Long", 0.5f);
```

A live shape makes the file larger, and each Obj wearing one costs more to draw than one wearing none, so keep the ones the game changes. Live shapes need **Stretch** on.

### Other skins

A pack often has several sets of pictures for one animal: a black horse, a brown one, a green dragon. Under **Skins**, press **Add a Skin**, name it, and give the parts that change their pictures. One you leave empty stays as the model has it.

Each skin is saved beside the box model as a small picture, `Horse Black.png` beside `Horse.boxmodel`. To change an Obj into it, pick that picture as its Model Renderer's **Sheet**, or set it from a script while the game runs:

```csharp
public sealed class Coat : Behaviour
{
	public Texture[] Coats;

	public void Wear(int coat)
	{
		Obj.Model.Sheet = Coats[coat];
	}
}
```

`Texture.None` puts the model's own colours back. Every skin draws the same cubes, so ten horses in ten coats share one model. An item whose parts change too, such as a mane, gets a picture of its own: `Horse Mane Black.png`.

An item can have skins of its own instead, picked apart from the model's, as horns in several colours. Set the skin's **For** to the item. It then comes in those skins alone: `Dragon Horns Gold.png` beside `Dragon Horns.boxmodel`.

The cubes' colours are shared between the skins, so a model in several keeps more detail with more **Colours**: 128 for a few plain coats, and up to 255 for several realistic ones. A picture belongs to the box model it was made with. Make the model again and its pictures are made again with it.

### Cubes that keep their shape

Turn **Stretch** off for cubes that never change shape, each going whole with one bone. Joints then show gaps where they bend far, which **Overlap** and **In-Between Bones** make smaller.

A box model made this way stands alone: it no longer needs the model it came from, and a build ships only the `.boxmodel`.

Many packs keep their pictures beside the model instead of inside it. Those parts come out grey. Give each part its picture under **Pictures**; the part names are the ones the model's Inspector lists.

`vox editor call` and `vox mcp` make one with every setting:

```
vox editor call box_model.make_from_model '{ "model": "Animals/Fox/Models/Fox.fbx" }'
vox editor call box_model.make_from_model '{ "model": "Animals/Fox/Models/Fox.fbx", "cubes": 48, "colours": 48, "pictures": [{ "part": "material0", "picture": "Animals/Fox/Textures/Fox Orange.png" }] }'
vox editor call box_model.make_from_model '{ "model": "Animals/Wolf.glb", "cubes": 16, "measure": "per_metre", "overlap": 0, "clips": [] }'
```

| Setting | What it does |
| --- | --- |
| `cubes` | How many cubes: across the model's longest side, or in a metre with `"measure": "per_metre"`. 32 unless given, at most 512 |
| `colours` | The most colours its cubes are in, up to 255. 32 unless given |
| `walls` | How many cubes thick the model is, hollow inside. 0 unless given, for solid |
| `find_eyes` | Whether eyes are found where you give none. True unless given |
| `eyes` | Where the eyes are, one for each side: `[{ "at": [0.06, 1.2, 0.5], "size": 0.03 }]`, in metres with the model at rest |
| `items` | Meshes made box models of their own to be worn: `["Saddle", { "name": "Reins", "meshes": ["Reins", "Reins Head"] }]`. One from another file has `file`, and `on` with a `bone`, `position`, `rotation` and `scale` where its bones are not the model's. `pictures` gives an item its own, and `skins`, listed as below, skins of its own in place of the model's. None unless given |
| `bring_in` | The names of hidden meshes to make part of the body. None unless given |
| `leave_out` | The names of the model's meshes to make it without: `["Saddle", "Armour"]`. None unless given |
| `stretch` | Whether cubes stretch between the bones that move them. True unless given |
| `overlap` | Without `stretch`, how many cubes each bone takes in of the bones it joins, so joints show smaller gaps. 1 unless given, 0 for none |
| `in_between` | Without `stretch`, whether skin two bones share goes to bones of its own part of the way between them. True unless given |
| `roles` | Whether bones take roles from their names. True unless given |
| `shapes` | The model's other shapes it is made in, and how much of each: `[{ "name": "Belly Fat", "weight": 0.5 }]`. None unless given |
| `live_shapes` | The names of the shapes that stay sliders on the Obj drawing it: `["Blink", "Horns Long"]`. None unless given. Needs `stretch` |
| `bones` | Bones to change: `[{ "bone": "Arm Twist", "into": "Arm" }, { "bone": "Bip01 Tail", "name": "Tail", "under": "Hips", "role": "Tail", "moved": [0, 0.1, 0] }]` |
| `on_bones` | Meshes that go whole with one bone: `[{ "mesh": "Antlers", "bone": "Head" }]` |
| `again` | True to start from how the box model was made, so you give only what should be different |
| `replace` | True to replace a box model you have changed by hand. Without it that is refused |
| `clips` | Model files whose clips come too. Left out, the files beside the model as above; `[]` for none |
| `pictures` | A picture for each part in place of its own: `[{ "part": "material0", "picture": <asset>, "gaps": true }]`. With `gaps`, no cubes where it is see-through |
| `skins` | Other skins, up to 7: `[{ "name": "Black", "pictures": [{ "part": "material0", "picture": <asset> }] }]`. None unless given |
| `path` | Where it is kept, beside the model unless given |
| `background` | True to make it on a thread of its own, as the Project panel does |

`box_model.bones` lists a box model's bones and where each turns. `box_model.rig` does what a stroke in **Rig** does, on the cubes round a place:

```
vox editor call box_model.rig '{ "asset": "Animals/Moose.boxmodel", "at": [0.2, 1.9, 0.8], "reach": 0.1, "bone": "Head" }'
```

The answer to `box_model.make_from_model` lists the bones that took roles, every clip with its length and whether it loops, and the eyes it used. One part can be at most 256 cubes along any side. A larger one is refused with a message saying so: ask for fewer cubes.

## Still box models: crates, walls and buildings

A box model with one bone and no clips is drawn as it stands, with no skin, as a model from a file is: nothing could move its boxes apart, so nothing is posed each frame. A building, a crate or a wall made in the Model window costs no more to draw than any still model, however many of them a city has.

To make one that things stand on and walk through, add a **Collider** with **Shape** set to **Mesh** to its Obj, and, in a world of blocks, a **Walkable** so its floors and doorways join the navigation (see [[Walkable Models]]).

## Not done yet

- A brush wider than one pixel.
- Sculpting: bringing in a `.vox` file as a box of cubes, filling or carving more than one cube at a time, and making a character from parts picked at random.
- Plants and trees placed by a Block World's generator, by surface and climate. They are placed by hand or painted for now.
- On the timeline: zooming in on a long clip, copying keys, and moving several keys at once.
- Rings that move or size a bone. Position and Scale are typed in the Inspector.
- A cut-out face casts the shadow of the whole face, holes included.
- A clip that moves a model's blend shapes, as a talking one does, comes across to a box model without them. Set live shapes from a script.
- An item takes none of the model's shapes, so a saddle does not widen with a fat belly.
- A take that a pack's own settings cut into several clips, as a run, a jump and a turn in one take, comes across as one clip.
- Stretched cubes keep their colour and grid but not their shape: at a joint bent far they lean and squash.
