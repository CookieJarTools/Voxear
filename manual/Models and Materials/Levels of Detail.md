---
order: 3
---

Something far away covers only a few pixels on screen, so drawing it in full detail is wasted work. Voxear has three ways to draw less of it: the simpler copies every model gets by itself, **LOD Groups**, which swap one Obj for another as you set, and **far meshes**, which merge a level's still models far off.

## A mesh's own levels of detail

Every model gets simpler copies of its meshes when it is imported, or uses the ones it comes with (see [[Models]]). The engine picks one for each Obj every frame, by how much detail would show at that size on screen, and fades between them so the change does not pop. There is nothing to set up.

Each copy has about half the triangles of the one before, down to six levels. Where a mesh's seams, such as where its texture wraps round it, stop it simplifying neatly, its last levels are simplified more roughly, ignoring the seams: they are only ever drawn small, where the seams cannot be seen, and they keep a meadow of a thousand plants from drawing each one at hundreds of triangles.

A [[Box Models|box model]] of one bone sculpted from cubes, such as a plant, a rock or a mushroom, gets its simpler copies another way, so it stays made of cubes: each level has its cubes twice as large each way, a larger cube standing wherever enough of the small ones it covers did, in their commonest colour. Thin blades and stalks become thicker ones rather than going. A level takes over from where its cubes would be about six pixels across on screen. A grass tuft goes from 180 triangles to 86, 26 and 10.

Select an Obj with a **Mesh Renderer** to see its mesh's levels in the Inspector, as a bar like a LOD Group's: a part for each level, the most detailed on the left, with its triangles and where it ends as a share of the screen. The level the Scene view draws now is outlined, and the camera mark above shows how much of the screen the mesh covers from there; while the game plays, it is the game's camera.

- **Click** a level to move the Scene view to where that level is drawn, looking at the Obj.
- **Drag** the edge between two levels to choose where one ends, as in a LOD Group. The renderer then switches its levels where you say, by how much of the screen it covers. While you drag, the Scene view moves to just past the edge, so you see the next level take over. **Reset Transitions**, on a level's right-click, lets the engine switch them again.
- **Right-click** a level to **Force** it, so it is drawn at every distance, as Unity's Forced LOD. **Stop Forcing** goes back.
- **LOD Bias** changes when the engine switches levels, as Unity's LOD Selection Bias does. At 1, simpler levels come sooner; at -1, later. It shows only while the engine switches them.

A scene file writes these on the Obj's `[obj.renderer]`: `lod_transitions = [0.5, 0.25, 0.1]`, `lod_bias = 1.0` and `force_lod = 2`.

## LOD Groups

A **LOD Group** shows one of several Objs at a time, chosen by how big the group is on screen or by how far away it is. Use one when the far version should be something other than a simpler copy: a flat picture of a tree in place of the tree, a building without its inside, or a different object altogether at a distance.

To make one:

1. Make an Obj to hold the group, and put the Obj for each level inside it, the most detailed first. Each Obj a level shows is shown with everything inside it.
2. Select the holding Obj, click **Add Component** and choose **LOD Group**. The Objs inside it become its levels, in the order the Hierarchy shows them. Objs named as a model's LODs, such as `Rock_LOD0` and `Rock_LOD1`, go in the level of their number, and Objs of the same name share a level, as a model's parts often do.

The Inspector shows the group's levels as a bar, as Unity does, the most detailed on the left. The camera mark above it shows where the Scene view sees the group now: how much of the screen it covers, or how far away it is.

- **Click** a level on the bar to select it. Its settings show under the bar.
- **Drag** the edge between two levels to move where one ends. As in Unity, the Scene view follows, standing just past the edge, so you see how the group looks where the next level takes over.
- **Right-click** a level to **Insert Before** or **Delete** it, or the **Culled** part to **Insert** a level at the end. A new level shows the first Obj inside the group that no level shows yet.
- **Drag** Objs from the Hierarchy onto a level to put them in it, as in Unity. With several Objs selected, dragging one of them puts them all there.

| Setting | What it does |
| --- | --- |
| **Switch by** | **Screen size** switches by how much of the screen's height the group covers, as Unity does. **Distance** switches by how far the camera is from the group's Obj. |
| **Objs** | The Objs the selected level shows, as Unity's LOD lists its renderers. Pick one into **Add Obj** to add it, from the Objs inside the group, and pick **None** on one to take it out. An Obj in another level says which, and moves here when picked: an Obj shows in one level at a time. |
| **Transition** | Where the selected level ends: a share of the screen in percent, or a distance in metres. Past it, the next level shows. |
| **Culled** | Whether nothing shows past the last level. Turned off, the last level stays. |

Each view chooses for itself, so a Scene view close up and the Game view far away can show different levels of the same group at once. Only drawing changes: the Objs of a level not shown are not drawn and their lights do not shine, but their scripts keep running.

A LOD Group can be part of a prefab. Each copy of the prefab switches between its own Objs.

A script reads and sets an Obj's group as `Obj.LodGroup`: its `Measure`, `Cull` and `Levels`, each level its Objs and where it ends, set whole:

```csharp
// A slow machine: each level ends sooner.
if (Obj.LodGroup is { } lods)
{
	lods.Levels = [.. lods.Levels.Select(level => level with { Until = level.Until * 1.5f })];
}
```

## In a scene file

A scene or prefab file writes a LOD Group under its Obj as `[obj.lod_group]`, each level naming its Obj by id:

```toml
[[obj]]
id = 1
name = "Tree"
[obj.lod_group]
measure = "distance"   # or "screen_size", as when left out
cull = false           # the last level stays past its end
levels = [{ objs = [2, 5], until = 30.0 }, { objs = [3], until = 120.0 }]
```

Measured by screen size, `until` is a share of the screen from 0 to 1, so `0.25` is a quarter of it.

## Far meshes

A town or a ruin seen from across the valley is hundreds of models, each drawn on its own even when it covers a few pixels. **Far meshes** merge them: the level is cut into square cells, and the still models in each cell are baked into one simplified mesh for each material they use. Past a distance, a cell draws its far mesh in place of its Objs; nearer, its Objs are drawn and its far mesh is not. Nothing is drawn twice, and the far mesh is shadowed, lit and hazed as any model is, so towns stay in sight to the horizon for a few thousand triangles each.

To use them, open the level and run **Bake Far Meshes**, from the command palette or the level's Inspector (select the `.level` in the Project). Bake again after you move, add or take away models: the bake is a picture of the level as it was. It is saved beside the level as its `.farmeshes` file, as `Levels/Main.level`'s in `Levels/Main.farmeshes`, and the game loads it with the level.

What is merged:

- Objs with a **Model Renderer** whose **In far mesh** is on, as it is unless you turn it off. A model that will move, open, break or be carried off can stay in: its cell draws its Objs once it does (see below). Turn it off for one that moves often far off, so its cell keeps its far mesh.
- Only Objs that keep still. An Obj with a **Rigidbody**, an **Animator** or a pose, or under one that has, is left out, and so is an animated model's skinned part.
- Not what is in a **LOD Group**'s levels, which show one at a time, nor Objs switched off or hidden.

### When a model moves after the bake

A far mesh never shows a model where it no longer is. If one of a cell's Objs moves off where the bake found it, is destroyed, switched off or hidden, loses its Model Renderer, or draws another model, material or tint (a chest carried off, loot picked up, a door blown away), that cell is **out of date**: it draws its Objs as themselves at any distance, as if it had no far mesh, until you bake again. If the Obj comes back as it was, the cell draws its far mesh again. Nothing needs setting up, and only Objs that changed that frame are looked at, so the check costs next to nothing.

The level's Inspector shows how many cells are out of date under **Far Meshes**, as **Out of Date**, while any are, and `far_meshes.status` answers with `stale_cells` and `stale_objs`. In the editor, moving a model in the level puts its cell out of date at once; bake again to bring it back in.

Each part is taken at the simpler copy of its mesh that would be drawn at the cell's distance, then the cell's parts are merged and simplified to the cell's triangle budget, shared between its materials by how much each has. A far mesh keeps its models' materials and tints, so it looks as they do from far off. The Objs it stands for stay in the level: their colliders, scripts and sounds go on as before, only they are not drawn while their cell's far mesh is.

The level's Inspector shows its **Far Meshes**:

| Setting | What it does |
| --- | --- |
| **Enabled** | Draws each cell's far mesh in place of its Objs past the distance. Off, every Obj is drawn as itself at any distance. |
| **Cell Size** | How wide each square cell is, in metres; 128 by default. A smaller cell switches closer to the camera, a larger one makes fewer meshes. |
| **Distance** | How far from the camera the nearest point of a cell is before its far mesh shows, in metres; 300 by default. |
| **Triangles** | The most triangles a cell's far mesh has, all its materials together; 20,000 by default. |

Changing the distance or turning them off takes effect at once; the cell size and the triangle budget at the next bake. The level's file keeps the settings that differ from the defaults:

```toml
[far_meshes]
distance = 450.0
triangles = 8000
```

A script takes a model out of them, or puts it back, with `ModelRenderer.InFarMesh`, which the next bake follows. A tool bakes them with `vox editor call far_meshes.bake`, changes the settings with `far_meshes.set` and reads them with `far_meshes.status`.
