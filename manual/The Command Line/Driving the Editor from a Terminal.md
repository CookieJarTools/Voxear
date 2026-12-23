---
order: 1
---

While the editor is open, `vox editor call` can do from a terminal what you do with the mouse: make Objs, change their components, run Play, read the Console and take a picture of the Scene view. Scripts, automated tests and AI assistants use it to work on a game and check the result without anyone clicking.

Every change goes through the editor's undo, the same as your own edits. Whatever a tool did, **Ctrl+Z** steps back through it.

## A first call

Open the project in the editor, then in a terminal:

```bash
vox editor call editor.state --project MyGame
```

The editor answers in JSON:

```json
{
  "project": "MyGame",
  "level": "Levels/Day.level",
  "scenes": [{ "guid": "713a4d989c654c6ca23b1d63201e0090", "path": "Scenes/Day.scene" }],
  "playing": false,
  "unsaved": false,
  "selection": [],
  "undo": 0,
  "redo": 0
}
```

Run from inside the project's folder, you can leave out `--project`.

Arguments come after the call's name as `name=value` pairs. A value that reads as JSON is taken as JSON, so `position=[0,2,0]` is three numbers and `active=false` is a toggle; anything else is text. You can give the arguments as one JSON object instead: `'{ "kind": "Cube" }'`.

## Naming Objs, components and fields

**An Obj** is named by the scene it is in and its id there, as `objs.list` gives it:

```json
{ "scene": "713a4d989c654c6ca23b1d63201e0090", "path": "3" }
```

The path is the `id` the scene file gives the Obj. An Obj inside a prefab instance has a longer path, as `3/2`. This name stays the same when you undo, save, or play and stop, which the Obj's place in the Hierarchy does not. On the command line you can also write it short, as `713a4d989c654c6ca23b1d63201e0090:3`.

**An asset** is named by its GUID or its path in the project: `{ "guid": "…" }`, `{ "path": "Materials/Stone.material" }`, or either one written plain.

**A component** is named as scene files name it: `light`, `renderer`, `collider`, or a script's full type name, as `Game.Spinner`. `vox editor call components` lists every one the project can add.

**A field** is named as `obj.get` lists it: `intensity` on a Light, or for a script's field, its name, with a dot before each step into a list or a group, as `waves.2.count`. A component whose Inspector has tabs, as a Block World's **Build** and **Settings**, lists every tab's fields, whichever tab the Inspector shows.

## A worked example: a lamp

Make a point light called Lamp, three metres up:

```bash
vox editor call obj.create kind="Point Light" name=Lamp position=[0,3,0]
```

```json
{ "obj": { "scene": "713a4d989c654c6ca23b1d63201e0090", "path": "7" } }
```

`on_ground=true` stands what is made on the ground under its position, on `obj.create` and `obj.set` alike: on a mesh, a terrain or a Block World's top, and on a slab half a block down. Portals and a Car, made with no position, go on the ground in the middle of the Scene view.

Look at what it has:

```bash
vox editor call obj.get obj=713a4d989c654c6ca23b1d63201e0090:7
```

The answer lists each component with every field the Inspector shows, its value, and what kind of value it is. Here it is cut short to three fields:

```json
{
  "name": "Lamp",
  "position": [0.0, 3.0, 0.0],
  "components": [{
    "component": "light",
    "title": "Light",
    "enabled": true,
    "fields": [
      { "field": "type", "label": "Type", "type": "choice", "value": "Point", "options": ["Directional", "Point", "Spot", "Rectangle", "Disc", "Tube"] },
      { "field": "color", "label": "Colour", "type": "color", "value": [1.0, 1.0, 1.0] },
      { "field": "intensity", "label": "Intensity", "type": "number", "value": 1.0 }
    ]
  }]
}
```

Make it brighter and warmer:

```bash
vox editor call field.set obj=713a4d989c654c6ca23b1d63201e0090:7 component=light field=intensity value=6
vox editor call field.set obj=713a4d989c654c6ca23b1d63201e0090:7 component=light field=color value='"#ffb060"'
```

See how it looks:

```bash
vox editor call capture view=scene path=lamp.png
```

Not what you wanted? Take the colour back:

```bash
vox editor call undo
```

The Lamp stays in the editor, not yet in the scene's file, until you save. Save from the editor, or with `vox editor call save`.

## Values

A field takes its value in the same form `obj.get` shows it:

| Kind | Written as |
| --- | --- |
| `number`, `whole` | `6`, `0.25` |
| `toggle` | `true`, `false` |
| `text` | `"Hello"` |
| `vector` | `[0, 2, 0]` |
| `pair` | `[120, -40]`: a place or a size on a graph's canvas |
| `wholes` | `[1, 4, 5]`: a graph's nodes, by the numbers its file gives them |
| `color` | `[1, 0.7, 0.4]`, from 0 to 1, or `"#ffb060"` |
| `choice` | one of its options, as `"Spot"` |
| `obj` | an Obj, as above, or `null` for none |
| `asset` | an asset, as above, or `null` for none |
| `curve` | `[[0, 1], [1, 0]]`: where along it, from 0 to 1, and the value there |
| `gradient` | `[[0, 1, 1, 1], [1, 0, 0, 0]]`: where along it, then red, green and blue |

A reference field takes only what its menu in the Inspector offers. `field.choices` lists those. A list changes by its items, with `list.add` and `list.remove`.

## Several changes as one step

`batch` makes several calls in order as one step to undo. Give it the calls on stdin, one JSON object a line:

```bash
vox editor call batch <<'EOF'
{ "call": "obj.create", "args": { "kind": "Cube", "name": "Crate" } }
{ "call": "obj.create", "args": { "kind": "Cube", "name": "Crate" } }
{ "call": "save" }
EOF
```

It stops at the first call that fails, and keeps what came before it.

## When no editor is open

With no editor open on the project, a call says so and ends with exit code 3. Give `--headless` to open the editor without a window for the call instead, working on the project's files:

```bash
vox editor call --headless batch < changes.jsonl
```

A headless editor saves nothing unless a call saves. So for more than one call, use `batch` with `save` last.

`vox editor serve --project MyGame` keeps a headless editor open, answering calls until one closes it with `editor.quit`. If you open the editor while one is serving, the editor you open takes over: the headless one saves and closes.

A headless editor draws at 1600×900, 30 frames a second. `--width` and `--height` draw it at your screen's size, and `--rate 0` draws each frame as soon as the last is done, so `profiler.frames` shows what a frame costs there.

Only one editor on a project answers calls. An editor opened while another is still open, or still closing, waits, and answers once the other has closed.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Done. The answer is on stdout. |
| 1 | The call failed, or its arguments were wrong. Its error is on stdout as JSON, and in words on stderr. |
| 2 | The command line was wrong. |
| 3 | No editor is open on the project. |
| 4 | Refused: the game is playing, the call would lose edits not saved, or the editor lets tools only read. |

An error has a `kind` a script can test for: `no_such_obj`, `no_such_component`, `no_such_field`, `wrong_value`, `unsaved_conflict`, `refused_while_playing`, `not_allowed`, and a few more.

## Every call

`vox editor call --describe` lists every call with its arguments. `--describe --json` gives the same as JSON, and with an editor open it adds the components, palette commands and kinds of Obj and file the project has. That way a tool can find out for itself what it may do.

| Calls | What they do |
| --- | --- |
| `editor.state`, `objs.list`, `obj.get`, `components`, `kinds` | Read what is open, the Objs and their components |
| `obj.create`, `obj.set`, `obj.duplicate`, `obj.delete`, `obj.move`, `obj.parent` | Make, change, copy, delete and move Objs, and put one inside another while the game plays |
| `component.add`, `component.remove`, `component.enable` | Add, take off, and switch components on or off |
| `field.set`, `field.reset`, `field.choices`, `list.add`, `list.remove` | Change fields, as the Inspector does |
| `undo`, `redo`, `batch` | Step back and forward, and make several changes one step |
| `select`, `frame` | Select Objs, and show them in the Scene view |
| `view.get`, `view.set` | Read and set where the Scene view's camera is and which way it looks |
| `blocks.get`, `blocks.set`, `blocks.fill`, `blocks.restore`, `paint.map` | Read and change a Block World's blocks, at points in the world, and put a box of them back as the ground was generated; paint land, height, biomes and World Areas into a world's generator (see [[Painting Land]]) |
| `blocks.link` | Link a lever, a button, a pressure plate, a wire, a delay or a gate to the block it drives, or take the link away (see [[Blocks#Signals]]) |
| `block_world.write_land` | Write the land a Block World lays into its generator into the generator's graph |
| `terrain.get`, `terrain.pick`, `terrain.layer.add`, `terrain.surface.add`, `terrain.brush` | Read a Terrain's layers, surfaces and grass and how high its ground stands; pick the one whose rows `field.set` reaches; add layers, stamps of pictures and meshes, and surfaces; paint with the tool's brush (see [[Layers]], [[Sculpting]]) |
| `block_world.write_biomes` | Write a Block World's biomes into its generator as Biome nodes |
| `biomes.at` | The biome laid at each of a list of points in the edited level |
| `dungeon.starter`, `dungeon.layouts`, `dungeon.open` | Make the starter temple dungeon for a Block World, read the dungeons its generator lays out near a point, and open a dungeon's own dimension to look round |
| `towns.near` | Read the towns a Block World's generator lays out near a point, with each building's structure, floor, facing and door, none of their ground made (see [[Structures]]) |
| `dimension.list`, `dimension.show`, `dimension.create`, `dimension.make`, `dimension.let_go`, `obj.move_to_dimension` | List the dimensions made, show one in the Scene view, make a `.dimension` file of a kind, open or let go of one, and move an Obj into another |
| `navigation.status`, `navigation.agents` | Read the navigation kept for each Block World, how many Nav Obstacles there are and carve, and what every Nav Agent and Block Mob is doing |
| `scene_view.projection` | Whether the Scene view in use sees orthographic or in perspective, and turn it either way, as its Ortho button does (see [[Cameras]]) |
| `scene_view.culling` | Whether the Scene views draw only what the game's camera draws, which camera they cull from, and turn it on or off (see [[Playing Your Game]]) |
| `ground_fit.land`, `world_layers.status`, `world_layers.hide` | Set an Obj with a Ground Fit down on the ground without its own cut, list each world's layers, and hide them to see the bare ground (see [[World Layers]]) |
| `blocks.bake_far`, `blocks.bake_far_status`, `blocks.bake_far_stop` | Bake a streamed Block World's far view in the background, over the whole world or round where it is seen from, ask how far it has got, and stop it (see [[Block Worlds#Baking the far view]]) |
| `blocks.columns` | Each world of blocks without end's columns made, and those made and let go last frame, and how many Objs are kept while their ground is away (see [[Streams With Ground]]) |
| `voxels.carve`, `voxels.fill`, `voxels.raycast` | Carve balls out of an endless Voxel Volume's ground or fill them, and find where a ray meets it (see [[Voxel Volumes#Carving and filling]]) |
| `voxels.box`, `voxels.ramp`, `voxels.area`, `voxels.cover`, `voxels.dig`, `voxels.place`, `voxels.restore`, `voxels.water_at` | Lay boxes, banks, areas and covers of ground or paving, dig, place and restore voxels one at a time, and find a river's or lake's water (see [[Voxel Volumes#Carving and filling]]) |
| `voxels.cut`, `voxels.blast`, `voxels.settled`, `voxels.debris`, `voxels.rope`, `voxels.cut_rope` | Cut grass and fell trees, blow out what was built and ask whether it has settled, throw debris, and tie and cut Voxel Ropes (see [[Voxel Volumes#Cutting grass and felling trees]] and [[Voxel Volumes#Debris]]) |
| `voxels.bake`, `voxels.bake_status`, `voxels.bake_stop` | Bake an endless Voxel Volume's columns into the project ahead of play, say how far the bake has got and whether it is out of date, and stop it (see [[Voxel Volumes#Kept on disk and baked]]) |
| `voxels.capture`, `voxels.apply`, `voxels.reset` | Keep what was changed in endless Voxel Volumes as text, put it back, or put them back as their scene made them (see [[Voxel Volumes#Kept and put back]]) |
| `voxel_prints.make`, `voxel_prints.info`, `voxel_prints.materials`, `voxels.print`, `voxels.ghost` | Make a model into a Voxel Print, or make one again, say how large it is and how it was made, make its colours glass or lights, print one into endless Voxel Volumes, and show where one would go and whether it fits (see [[Voxel Prints]]) |
| `lobby.state`, `lobby.create`, `lobby.find`, `lobby.join`, `lobby.leave`, `lobby.set_data`, `lobby.set_member_data`, `lobby.set_joinable`, `lobby.say`, `lobby.kick`, `lobby.invite`, `lobby.start_game`, `lobby.set_name`, `lobby.events` | While the game plays, its lobby: make, find, join and leave lobbies, set their data and each player's, chat, close them and put players out, invite friends through Steam's overlay, start the lobby's game, and what happened (see [[Lobbies]]) |
| `net.voxels` | While a networked game plays, what its endless Voxel Volumes cost each player in bytes and messages, the requests waiting for the game's check, the last refused and why, and the rules (see [[Voxel Volumes#Over the network]]) |
| `road.set_points`, `road.set_mix`, `area_fill.set_outline`, `roads.nearest` | Set a Road's points, set down on the ground with `land`, a Road's or an Area Fill's blocks and pattern, and an Area Fill's outline, and find the road nearest a place (see [[Roads]]) |
| `world_area.set_outline`, `areas.at`, `areas.value` | Set a World Area's outline, and ask which areas hold a place and the data a tag carries there (see [[World Areas]]) |
| `route.set_points`, `route.lay_sea`, `routes.find`, `routes.nearest` | Set a Route's points, lay a sea route between its ends over deep water, and find the way along routes of a kind or the nearest place on one (see [[Routes]]) |
| `place.prefab`, `place.line_up`, `place.scatter`, `place.brush` | Make prefabs on the ground: one, facing the road nearest with `face_road`; lined up along a Road; scattered over an outline or an Area Fill; or a stroke of the Prefab Brush, each call one step to undo (see [[Placing Prefabs]]) |
| `navigation.bake` | Bake the open level's nav mesh from its still colliders, for agents on levels of models |
| `far_meshes.bake`, `far_meshes.set`, `far_meshes.status` | Merge the open level's still models into far meshes beside it, change its `[far_meshes]` settings, or read them and what is baked |
| `navigation.path`, `navigation.nearest` | Find the way from one place to another as a Nav Agent would, and the nearest place to stand to a point |
| `nav_agent.set_destination` | Send an Obj's Nav Agent somewhere, or stop it |
| `camera_rig.shake` | Shake a Camera Rig, or every one, while playing |
| `tilemap.paint`, `tilemap.get` | Paint a tilemap's cells ([[Tilemaps]]) with a tile, a box of them or a joined patch, as a step to undo, and read a cell's tile, how many hold one and where |
| `sprite_sheet.slice` | Cut a sprite sheet into sprites by a grid or round islands of pixels, as its Inspector does |
| `foliage.stats` | Read what the renderer drew of every Foliage's plants last frame: plants kept, sent and drawn, by LOD, as impostors and in shadows, against the most a frame takes, whether the GPU made them, and the time it took |
| `foliage.set` | Change every Foliage's distances and impostors at once, or one Obj's, as a step to undo, and how plants move while the editor runs |
| `distortion.play`, `distortion.pulse` | Play a [[Distortion]] preset at a place, and lay a quick bend over the whole screen |
| `crowds.get` | Read the crowd's settings, how many are in each tier and kept as records far off, and how many are posed a frame |
| `graph.comments`, `graph.comment.add`, `graph.comment.set`, `graph.comment.remove` | Read and change the comments of a generator's graph or a VoxShade shader |
| `voxshade.read`, `voxshade.kinds`, `voxshade.write` | Read a [[VoxShade]] shader's graph with each node's ports and any errors, list the kinds of node and property there are, and write a whole graph at once |
| `voxshade.node.add`, `voxshade.node.set`, `voxshade.node.remove`, `voxshade.wire`, `voxshade.unwire` | Add, change and remove a VoxShade shader's nodes, and wire an output into an input or take the wire away, ports named by number or label |
| `voxshade.property.set`, `voxshade.property.remove` | Add or change a property of a VoxShade shader, with its kind, default, range and tooltip, or remove it with the nodes that read it (see [[VoxShade#From a terminal or an assistant]]) |
| `generator.profile` | Time a World Generator node by node as the world is made: `on=true` starts, `on=false` stops, and each call gives the nodes' times, the slowest first |
| `reflection_probe.capture`, `reflection_probes.bake` | Capture a Reflection Probe again, and bake the open level's probes beside it |
| `reverb_probes.bake` | Bake the open level's Reverb Probes beside it |
| `audio.rays` | Read ray-traced audio in the running game, or set it there: on, quality and budget |
| `audio.mix` | Read the running game's volumes, headphones and reverb, or set them there as a script's `Audio` does |
| `display` | Read the game's window and its HDR output, and ask for HDR while it plays as `Screen.SetHdr` does |
| `lighting.get`, `lighting.set` | Read the open scene's lighting as the Lighting page shows it, and change one of its settings |
| `lighting.scene`, `lighting.copy` | Name the lighting settings the open scene is lit by, or none, and make a copy of them, or of the scene's own, that it is then lit by |
| `lighting.bake`, `lighting.bake_status`, `lighting.bake_cancel`, `lighting.probe_light` | Bake the open level's lightmaps and light probes beside it, see how a bake goes or give it up, and read the baked probes' light at a point |
| `material.get`, `material.set`, `material.variant` | Read a material's values and which of them its own file sets, change them or its parent, and make a variant beside it (see [[Materials#Material variants]]) |
| `shader.globals`, `shader.global.set` | List the global values every custom shader reads, each with its kind, default, range and value now, and set one by its name, such as `Madness.sanity`; one set while playing lasts until play stops (see [[Custom Shaders#Global values]]) |
| `shader_pack.list`, `shader_pack.wear`, `shader_pack.options` | List the shader packs there are, wear one in the Scene view and the game, and read or set the worn pack's options |
| `look_pack.list`, `look_pack.wear`, `texture_pack.list`, `texture_pack.wear` | List the look packs and texture packs there are, and wear one, as the Lighting page's menus do |
| `look_pack.get`, `look_pack.set` | Read a look pack of the project's, and write one of its settings, its look shader and that shader's properties among them, as its Inspector page does |
| `commands`, `command.run` | Run anything the command palette runs, by its id |
| `game.calls`, `game.call` | List the game's own calls, its scripts' `[Call]` methods, and make one; each is also called by its own name (see [[Commands]]) |
| `menu.items`, `menu.run` | List the scripts' items in the Project panel's right-click menu on a file, or the Hierarchy's on an Obj, and run one, as picking it does (see [[Adding to Right-Click Menus]]) |
| `save`, `level.open`, `scene.open_alongside`, `scene.reload`, `files.look` | Save, open levels and scenes, and read files changed outside the editor |
| `assets.list`, `asset.get`, `asset.create`, `asset.rename`, `asset.move`, `asset.duplicate`, `asset.delete` | Work with the project's files, as the Project panel does |
| `animation_graph.get`, `animation_graph.set` | Read an [[Animation Graphs|Animation Graph]] whole as JSON, with what is wrong with it, and write it whole |
| `animator.get`, `animator.set`, `animator.trigger`, `animator.go_to` | Read an Animator's graph parameters and each layer's state; set a parameter or trigger, or send a layer to a state |
| `blend_shapes.get`, `blend_shapes.set` | Read the blend shapes of an Obj's model and the weight it wears each at; set one |
| `particles.report` | List each simulated Particle System with its particles alive, its room in the pool, and whether it's stepped, thinned, asleep or left out, as the Profiler's particle rows do |
| `particles.emit` | Send particles out at a place from an Obj's Particle System, as scripts' `Emit` does (see [[Particle Systems#Sending particles out at a place]]) |
| `particles.play` | Play a particle effect at a place with what it shows set, as scripts' `Particles.Play` does |
| `particles.bake_flipbook` | Bake a six-way flipbook of an explosion, smoke or fire from the engine's own simulation into two pictures of the project, and give them to a Particle System (see [[Particle Systems#Baking your own flipbooks]]) |
| `box_model.sheet_save`, `box_model.sheet_load` | Write a box model's sheet beside it as a picture, and paint its sheet from a picture, as the Model window's **Save Sheet** and a picture dropped on its sheet do |
| `box_model.glow` | Have one colour of a box model glow, steady or moving, or stop glowing, as the Model window's **Glow** does |
| `box_model.make_from_model` | Make a rigged, animated model into a box model of cubes that keeps its bones and plays its clips and those of the files beside it, as the **Box Maker** window does (see [[Box Models#Box models from animated models]]) |
| `box_model.bones`, `box_model.rig` | List a box model's bones, and give the cubes round a place to one of them, as the Model window's **Rig** does (see [[Box Models#Which bone moves each cube]]) |
| `box_model.model_contents` | List a model's meshes, hidden ones too, with its materials, bones and clips: the names `box_model.make_from_model` takes |
| `play`, `pause`, `step`, `stop`, `game.console` | Run the game, and type into its console |
| `console.read` | Read the Console's lines, from where the last read stopped |
| `profiler.frames` | Read the Profiler's latest frames, each sample's time and each drawing pass's, from where the last read stopped |
| `gpu_memory.get` | Read the GPU's memory: what the editor uses of what it may take, other programs or `VOXEAR_GPU_MEMORY` counted, the voxel world's share, what was cut when it ran out, what went to the computer's memory, and how many other Voxear windows share the card |
| `mesh_pool.get` | Read the room every mesh shares on the GPU: what models hold, what worlds of blocks' lighting holds and how far it reaches, and what is free |
| `capture` | Save a picture of the Scene view, the Game view or the whole editor |
| `scripts.build` | Build the C# scripts and get back each error with its file and line |
| `build_profile.get`, `build_profile.set` | Read a build profile's settings, its base's folded in, and change one by its key, such as `scripting.compile`, as the Build window does (see [[Making a Build]]) |
| `tests.list`, `tests.run` | Run the game's [[Testing Your Game|tests]], all of them, a category's or one, and read how each came out |
| `project_settings.get`, `project.set`, `settings.get`, `settings.set`, `settings.show` | Every setting of [[Project Settings]] and [[Preferences]]: each with its category, section, tooltip, type, range and default, set by its key, and shown in its window |
| `settings.find` | Find any setting the editor has by what it does, in rough words: Project Settings, Preferences, the Lighting panel, the open level's components and import settings, best first, with the line of its tooltip that matched; `settings.show` opens one where it is |
| `inspector.mode`, `inspector.debug` | Switch an Inspector between Normal and Debug, and read what Debug mode shows of an Obj or an asset, row by row |
| `project.get` | The project's `voxear.toml`, as JSON |
| `world_quality.get`, `world_quality.set` | What making block worlds spends: its preset or each number, and whether this machine keeps its own |
| `docs.search`, `docs.read` | Find and read pages of this manual and your own |
| `layout.use` | Show a layout of the panels, as the Layout menu does |
| `editor.wait`, `editor.quit` | Wait a few frames, and close the editor |

## Files changed outside the editor

A tool can also write files itself and let the editor pick them up:

- **A scene or level that is open**, written while you have no edits waiting, is read again, keeping the selection. Undo starts afresh, as it does when you open a level.
- **With edits waiting**, the editor leaves the file alone and says so in the status bar. Saving keeps your edits over the file's. `scene.reload` with `discard=true` reads the file and drops your edits.
- **While the game plays**, nothing is read until it stops.
- **`voxear.toml`** is read again, and Project Settings show what it now says.
- **A Block World's file**, its `.blockworld` or the `.blocks` file beside it, is read again into every Block World drawing it, unless that world has changes not saved.
- **Other assets**, such as materials and prefabs, are read again when you switch back to the editor, and C# scripts build again within a few seconds of changing.

The editor looks at the open scenes and `voxear.toml` twice a second. `files.look` tells it to look at every file at once, as a script should after writing some.

## Letting tools only read

In **Preferences**, under **Tools**, turn off **Let tools change the project**. Tools can still read anything, but every call that would change something is refused with exit code 4. A tool can turn the setting off for itself, but only you can turn it back on.

Each change a tool makes writes a line to the Console, starting `[Tools]`, so you can see what was done and when.

## An AI assistant

`vox mcp` serves the same calls as tools for an AI assistant, and the game's own `[Call]` methods beside them, over the Model Context Protocol, on stdin and stdout. Most assistants that speak it take the command that starts a server:

```bash
vox mcp --project /home/me/Games/MyGame
```

Each call is a tool, with `_` in its name in place of `.`: `obj_get`, `field_set`. One more tool, `vox`, runs the command line's other commands, such as `render` and `build`. `capture` hands the assistant the picture itself, so it sees what it changed.

With the editor open, the assistant works in it while you watch, and you can undo anything it did. With no editor open, `vox mcp` starts a headless one for it and closes it when the assistant goes. In that case, ask it to save what it should keep. `--no-headless` makes it work only with an editor you open.

## Writing your own client

`vox editor call` is one client of a simple protocol, and any program can speak it:

1. Read `.voxear/Editor` in the project's folder. Only you can read it, and it says, as JSON, the `address` the editor listens on and a `secret`. The editor writes it when it opens and removes it when it closes.
2. Connect to the address. It is always on this computer, so other machines cannot reach it.
3. Send the secret on the first line.
4. Send JSON-RPC 2.0 requests, one a line, as `{ "jsonrpc": "2.0", "id": 1, "method": "obj.get", "params": { "obj": "…" } }`, and read each answer's line.

A connection can stay open for as many calls as you like. Calls are answered in order. A call that waits on the editor, as `play` and `capture` do, answers once it is done.

## Blocks

`blocks.set` puts one block at a point in the world, in metres, and `blocks.fill` fills the box between two points. Give a `.block` asset, or `null` for air:

```bash
vox editor call blocks.fill obj=713a4d989c654c6ca23b1d63201e0090:12 from=[0,40,0] to=[4,40,4] block=Blocks/Stone.block
```

Without `obj`, every Block World there is changed, as a script's `Blocks.Set` does. A block the world does not hold yet is added to its blocks. Each call is one step to undo, and the blocks are kept when the scene is saved. `blocks.get` says which block is at a point, and in `shows` the block it is drawn as where that is another, as grass under a block shows as its Covered block; in a world of cubes, `sky_light` and `block_light` are the light kept for that block, each from 0 to 15 (see [[Block Light]]); `powered` says whether a signal reaches it (see [[Blocks#Signals]]).

`blocks.link from=[x,y,z] to=[x,y,z]` links the block at one point to the block at another in the same Block World, as a script's `Blocks.Link` does; with `unlink=true` it takes the link away, or every link from `from` where `to` is left out. It answers whether it changed and how many links `from` has now.

A `[Command]` your scripts add, run with `command.run`, can change blocks too: on the level being edited it has the same `Blocks` and `Block.Load` as a game playing.

## Comments in graphs

A generator's graph (`.worldgen`) and a VoxShade shader (`.voxshade`) can hold comments: frames behind their nodes with a title and a few lines saying what a part does (see [[Generator Graphs#Comments]]). `graph.comments` lists them, each with its number. Frame some nodes with a comment, by the numbers the file gives them:

```bash
vox editor call graph.comment.add asset=Worlds/Island.worldgen title="Coast" text="Where the land meets the sea" around=[3,4,7]
```

`graph.comment.set` changes a comment's title, text, place or size, and `graph.comment.remove` takes it out. Where the graph is open in its panel, each call is a step of the panel's undo and is saved as the panel saves; otherwise the file is written. Comments make no difference to the ground or the shader.

`block_world.write_land obj=…` writes the levels and biome land a Block World lays into its generator into the generator's graph, each part in a comment, as **Write Land into Generator** does (see [[Block Worlds#Writing the land into the generator]]).

## Terrains

`terrain.get obj=…` lists a Terrain's layers, surfaces and kinds of grass, which of them are picked, and how high its ground stands; `past_ceiling` gives the height when layers raised it past the ceiling (see [[Layers#The ceiling]]). `terrain.pick` shows a tool and picks a layer, surface or kind of grass, counted from 0 at the bottom, and `field.set` with `component=terrain` then sets the picked one's rows. A picture or a mesh is stamped as a new layer, as one dropped on the list is:

```bash
vox editor call terrain.layer.add obj=… mesh=Models/Pyramid.gltf
vox editor call terrain.pick obj=… tool=sculpt
vox editor call field.set obj=… component=terrain field=brush value=Stamp
vox editor call terrain.brush obj=… at=[120,80]
```

`terrain.brush` paints with the brush the Sculpt, Paint or Grass tool has, held for `seconds` (a quarter of a second unless given) at `at`, metres from the terrain's corner, and `shift=true` as Shift. Each call is one step to undo.

`block_world.write_biomes obj=…` writes a Block World's listed biomes into its generator as Biome nodes, each where the climate put it, as **Write Biomes into Generator** does (see [[Biomes#Biomes in the generator]]); `biomes.at points=[[x,y,z],…]` answers the biome at each point, its GUID and path, or null where none is.

## Dimensions

`dimension.create kind=caves` makes a `.dimension` file in Dimensions (see [[Dimensions]]), and `dimension.make dimension=Dimensions/New Dimension.dimension` opens it beside the level, as opening it in the Project does. Its Objs then edit and save as a scene's, and the Scene view shows it. `dimension.list` lists the dimensions made, each by a number, with its kind, its settings, its file, and its Objs at the top. The level's own is number 0:

```bash
vox editor call dimension.list
vox editor call dimension.show dimension=0
```

`dimension.show` shows one in the Scene view, by its number or its file. `obj.move_to_dimension obj=… dimension=1 at=[0,2,3]` moves an Obj there, into that dimension's file. `dimension.let_go` lets one go; a file with edits not saved needs `discard=true`.

A Portal leads into a dimension's Portal by `field.set` on its `to`, the far Portal named by its file and its Obj:

```bash
vox editor call field.set obj=… component=portal field=to value='{"dimension": "Dimensions/Caves.dimension", "obj": 1}'
```

`field.choices` on the same field lists each Portal it can lead to, those in dimensions' files among them.

A dungeon in a dimension of its own is opened by its site, as `dungeon.layouts` gives it or where it is, or by the Portal in its gate: `dungeon.open site=[-307.8,-820.7]`. It answers with the dimension's number and its way out. `dungeon.layouts` gives each dungeon's `site`, its `place`, its `dimension` once made (its number, as `dimension.list` gives it), its `stage` and whether it is `cleared`.

## What tools cannot do yet

Some of the editor's work is done with brushes and canvases rather than fields:

- sculpting and painting terrain
- painting plants
- editing a World Generator's graph's nodes and wires (its comments have calls)
- building a box model in the Model window

For these, a tool can write the files themselves, such as the `.terrain` or `.worldgen` file, and call `files.look`. Calls for them come later.
