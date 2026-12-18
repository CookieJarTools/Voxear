---
order: 23
---

For a game drawn flat, in pixel art or painted pictures, build it from these. Everything 2D lies in the XY plane, facing a camera that looks along +Z, and each Obj keeps its own Z.

1. [[Sprites]]: pictures drawn at an Obj, cut from sprite sheets and packed into atlases.
2. [[Sprite Animation]]: sprites and tiles played as flipbooks, thousands at once, swaying in the wind.
3. [[Tilemaps]]: levels painted cell by cell, with tiles that join up, terrains that blend into each other, and walls that are solid.
4. [[2D Lights]]: lamps, torches and a night over everything, with shadows and normal maps.
5. [[Pixel Perfect Camera]]: every pixel of the art a whole, square block of the screen's at any window size.

`samples/Pixels` has them all: a top-down night with a flickering torch, a lamp, crates that cast shadows, a ruin you cannot walk through, grass, dirt and a pond blended into each other, the pond's ripples drifting, and a meadow of tufts swaying with a wave crossing it. Its art is drawn by `tools/make_2d_sample.py`.

[[2D Physics]] gives these Objs shapes that bump into each other.
