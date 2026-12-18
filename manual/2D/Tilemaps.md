---
order: 3
---

A **Tilemap** is a layer of tiles in a grid's cells: the ground of a level, its walls, its water. Tilemaps sit on or under an Obj with a **Grid**, which says how large a cell is.

## Painting a level

1. Make an Obj and choose **Add Component ▸ 2D ▸ Grid**.
2. Make a child of it and choose **Add Component ▸ 2D ▸ Tilemap**.
3. In the Tilemap's Inspector, pick a **Tile** and set **Brush** to **Paint**.
4. Paint in the Scene view.

| Brush | What a click or drag does |
| --- | --- |
| Paint | Puts the tile in each cell the pointer crosses |
| Erase | Empties them |
| Box | Fills the cells between where the drag starts and ends |
| Fill | Fills the cells joined to the one clicked that hold what it holds |
| Pick | Takes the tile in the cell clicked as the brush's |

Hold Shift to erase with any of them. Each stroke is one step to undo. The tile under the brush is outlined in blue, or red while erasing.

A level painted in several layers uses a tilemap each: the ground, then walls over it with a higher **Order in Layer**.

## Tiles

A **tile** is a `.tile` file. There are three kinds:

- A **plain** tile draws one sprite in its cell.
- A **rule** tile picks its sprite by the cells round it. Each rule says, for the eight cells round, whether it must hold this tile, must not, or either, and the first rule that fits draws its sprite. A rule may also fit turned or mirrored, so one corner sprite covers all four corners.
- A **terrain** tile is ground that joins up with itself and blends into other terrains, such as grass, dirt and water.

Any kind can play its sprites as a flipbook, as water or swaying grass: see [[Sprite Animation]].

### Terrains

Terrains are drawn on the grid's corners, not its cells: each place where four cells meet is drawn from the terrains of those four. A single painted cell is a soft blob; a row of them a strip with rounded ends. Where two terrains meet, the one with the higher **Priority** lies over the other.

Give a terrain only its plain sprite and its edges are blended: each pixel along the edge goes to one terrain or the other, along a ragged line, so the art keeps its own pixels and nothing is smeared. **Roughness** is how ragged the line is, from straight at 0 to 1, and **Noise Scale** how many pixels across its bumps are.

Give it sixteen edge sprites cut from a sheet, in **Dual Set**, and those are drawn in place of the blend, one for each way the four corners can fall. **Joined** lays the sixteen out as one blob of ground in a four by four block, which reads as a picture of the terrain while you draw it; **Mask** lays them out in order of their corners.

## Solid cells

Add **Tilemap Collider 2D** beside a Tilemap and its cells become solid to [[2D Physics]], those whose tiles have **Collider** on. It merges them into as few shapes as it can, and makes them again as you paint:

| Setting | What it does |
| --- | --- |
| Merge | Boxes merges cells into boxes. Outline goes round them, smooth to slide along, and is best for ground a character runs over |
| Friction | How much what touches it grips. 0 is ice |
| Bounciness | How much what hits it bounces back, from 0 to 1 |
| Is Trigger | It tells what enters its cells, and stops nothing |

### Walls and rooftops

In a top-down game, a wall's cells are solid and a player walks round them. For a rooftop a player climbs stairs onto, put the roof on a tilemap of its own, on an Obj of its own **Layer**, with its own Tilemap Collider 2D round its edge. The layers it collides with decide which floor's walls stop whom; stairs that move a player from one layer to the other move them between floors.

## Saving

A tilemap's cells are saved packed into one short line of its scene: a level of thousands of cells takes a few hundred bytes, small to send to players joining a game.

## From scripts

```csharp
// The easy way: a floor of grass.
var ground = level.AddTilemap();
ground.Fill(0, 0, 31, 2, Grass);

// The full way: dig a hole where a bomb lands, and fill a pond.
ground.Set(cell.X, cell.Y, TileAsset.None);
ground.Flood(4, 3, Water);
if (ground.Get(4, 2) == Grass) { ... }
```

A `TileAsset` field picks a tile in the Inspector. `vox editor call tilemap.paint` and `tilemap.get` paint and read a tilemap as the brush does.
