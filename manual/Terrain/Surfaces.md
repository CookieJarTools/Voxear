---
order: 8
---

A terrain's **surfaces** are what its ground is covered with: dirt, mud, grass, rock, snow. Each surface is a material laid on the ground, its pictures repeated every few metres. A terrain can have up to 32 surfaces. Without any, it is drawn with its **Material** (see [[Terrains]]).

## The surface list

Pick **Paint** along the top of the Terrain in the Inspector. Its surfaces are listed with the top one first, as layers are, and the ground's own surface at the bottom.

- **Add Surface** opens the picker of the project's materials; the one you pick is added on top and picked.
- A click picks a surface: its settings show below the list, and the brush paints it (see [[Painting]]).
- Drag a surface by its grip to move it up or down; its cross takes it out, with what was painted of it.
- Drop a material from the Project panel onto the list to add a surface of it on top.

Each change to the list is one step to undo.

## Where each surface covers

The surfaces stack from the bottom up. The first is the ground under the rest, wherever the others leave it bare. Each one above it covers those below as far as its **Cover** says:

| Cover | Where it covers |
| --- | --- |
| Painted | Only where it is painted |
| Everywhere | All the ground, but where painting takes it away |
| Rules | Where the ground's height, slope, curvature, flow, temperature and humidity are within the ranges its rules give, and where it is painted |

Rules follow the ground. A hill raised later is snowy at its top and rocky on its sides with no repainting, and a crater dug from a script turns its fresh walls to dirt.

A typical battlefield takes three: mud as the ground's surface, packed dirt **Everywhere** above it with a path painted away through it, and rock by **Rules** on everything steeper than 35°.

## Settings

| Setting | What it does |
| --- | --- |
| Material | The material it is drawn with. Its colour, normal, metal and roughness, and height pictures are used |
| Tile size | How many metres one picture of the material covers on the ground |
| Height blend | How it meets the surfaces beside it, from 0 to 1: blended evenly at 0; towards 1, the higher bumps of its height picture stand through the other's, so stones rise out of mud where they meet |
| Triplanar | Draws it from the side as well as from above, so its pictures do not stretch down cliffs. It costs more, so give it to the surfaces that cover steep ground |
| Tracks | How far feet and wheels press into it, from 0 to 1: 1 for fresh snow, about a half for mud, 0 for rock and road (see [[Tracks and Snow]]) |
| Fills in | With tracks, how many seconds they take to fill in again, as falling snow fills them. 0 keeps them |
| Liquid | None, **Wet**, **Puddles** or **Lava** (see [[Wet Ground, Puddles and Lava]]) |
| Glitter | Sparkles in the sun, as snow and sand do |
| Tiling | **Plain** repeats its pictures every tile; **Hex** lays them in hexagons about a tile across, each moved and turned and blended into its neighbours, so no repeat lines up with another. Hex reads each picture three times |
| Variation | How much its colour wanders over the ground, from 0 to 1: lighter and darker in patches some 20 m across, warmer and cooler in larger ones |
| Far size | Far off, its pictures drawn again this many metres across and blended in from as many metres from the camera, all of it four times as far, so a wide field shows no small repeats. 0 for none |
| Cover | Where it covers, as above. The ground's own surface has none |

With **Rules**, its rules:

| Setting | What it does |
| --- | --- |
| Height mask | Covers only between two heights |
| Heights | The lowest and highest, in metres |
| Slope mask | Covers only between two slopes |
| Slopes | The least and most steep, in degrees: 0 is level, 90 a wall |
| Feather | How far it eases in at each edge, in metres for heights and degrees for slopes |
| Biome | Sets its temperatures and humidities to a biome's at once (see below): **Any** for none |
| Temperature | Covers only between two temperatures |
| Temperatures | The coldest and warmest, in °C |
| Humidity | Covers only between two humidities |
| Humidities | The driest and wettest, from 0 for dry to 1 for wet |
| Curvature | Covers only where the ground stands so far above or below the ground round it |
| Curvatures | The least and most, in metres: above 0 on ridges and hilltops, below 0 in hollows and gullies |
| Curvature size | How far round, in metres, the ground it is measured against lies: a few metres for rocks and ruts, tens for ridges |
| Flow | Covers only where so much ground drains through |
| Flows | The least and most, in hectares of ground uphill whose rain runs through the point: a few tenths for a gully, tens for a stream's bed. Rain is followed 64 points uphill at most, so the same tile shows the same wherever it is made |
| Breakup | How far its edges wander, in metres or degrees, so they do not run straight along the hills' contours |
| Breakup size | How large the wanderings are, in metres |

## Biomes

How warm and wet the ground is comes from the [[Generating Terrain|world generator]] its ground was made by: its topmost **Generate** layer's generator, at the terrain's place in that world. It is warmer and wetter in places, over fields kilometres across, and colder the higher the ground stands. A terrain made by no generator is 15 °C at height 0, cooling 6.5 °C for every 1000 m up, and half wet.

So surfaces can cover by country. Pick a **Biome** for a surface covering by **Rules**, and its temperatures and humidities are set to that biome's; change either, and its biome shows **Custom**:

| Biome | Temperatures | Humidities |
| --- | --- | --- |
| Snow | Below -2 °C | Any |
| Tundra | Below 4 °C | 0 to 0.6 |
| Taiga | -2 to 10 °C | 0.45 and wetter |
| Grassland | 4 to 22 °C | 0.25 to 0.55 |
| Forest | 6 to 22 °C | 0.5 and wetter |
| Desert | 18 °C and warmer | 0.25 and drier |
| Savanna | 20 °C and warmer | 0.25 to 0.55 |
| Rainforest | 20 °C and warmer | 0.6 and wetter |

Each eases in over 3 °C and 0.08 at its edges, and wanders with the surface's **Breakup**. Surfaces still stack, so a biome lower in the list shows where those above it leave, and where no biome covers, the first surface shows: make it a fallback that suits anywhere. A surface can mix rules: rock only where it is steep **and** cold, sand only where it is low **and** dry.

[[Grass]] that grows **On Surfaces** follows them, so tufts grow over a Grassland surface and pebbles over a Desert one.

## How surfaces are drawn

Each point of the ground keeps its four largest surfaces and how much of each, worked out from the covers and what was painted, and kept beside its heights in the `.heights` file. A game reads them as they are; the editor works them out again where the ground or the surfaces change. Between points, the surfaces blend, and then by their height pictures as their **Height blend** asks.

A material with no height picture blends by its share alone. A surface drawn **Triplanar** blends the three directions by which way the ground faces.

Past the terrain's **Basemap distance** (in its Settings, see [[Terrains]]), each surface is drawn as its pictures' average colour alone, as a basemap would show it, with no normal, height or side pictures: one read of each picture in the place of a dozen, where its detail is too small to see anyway. It eases in over the last fifth of the distance. 0, as a new terrain has it, never.

### Worlds of blocks

A [[Block Worlds|world of blocks]] draws its faces with the same surfaces, a picture a face, so **Tiling**, **Far size** and the basemap leave them as they are: a block's face is one picture and shows no repeat across it. Faces already vary from block to block by their biome's tints.
