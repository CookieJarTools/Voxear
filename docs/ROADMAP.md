# Voxear roadmap

This is a multi-year engine. The order below gets to a usable editor early, then deepens each system. Each
milestone ends with something you can run. Design details for every system are in
[ARCHITECTURE.md](ARCHITECTURE.md).

The README's picture of it is drawn by `docs/images/draw_roadmap.py`; when a milestone changes here, change its
list too and run it again.

The engine's version follows it: 0.<N>, where M<N> is the last milestone done with every one before it done (the
continuous M3 aside), then 1.0 once M12 is. When a milestone is ticked
done, run `tools/milestone-version.py --write`; the release workflow takes its version from the same tool.

## M0 — Foundation ✅ (done)

- **Cargo workspace.** Eight crates and a `vox` CLI.
- **Archetype ECS.** 16 KiB chunks, typed and runtime (C#) components, queries with `with`/`without`/`changed`
  filters, per-chunk slices, resources and an ordered schedule. 14 tests.
- **Ordered lifecycle.** Awake → OnEnable → Start batches, execution order, deferred enable/disable/destroy, and
  skipping of overrides a type does not have. 6 tests.
- **CoreCLR hosting.** Hosted through `hostfxr` directly.
  - `Voxear.Core` is the C# API: `Obj`, `Behaviour`, `Definition`, `IInstance`/`Instance<T>`, `[ExecutionOrder]`,
    `Time` and `Log`.
  - Game scripts load into a collectible context, ready for hot reload.
- **Vulkan 1.3 device.** GPU selection and capability report, swapchain with resize handling, frame pacing with two
  frames in flight, and a first pipeline using dynamic rendering.
- **`vox` CLI.** `vox doctor`, `vox run` (windowed or `--headless`), and the `samples/Hello` project.

## M1 — Rendering core ✅ (done)

Done so far:
- **Render graph** with automatic barriers, debug labels and per-pass GPU timers.
- **Bindless resources:** textures and samplers by index, and buffers by device address.
- **Slang shaders** compiled at build time.
- **GPU-driven drawing:** GPU frustum culling writes indirect draws, and all meshes share one vertex and index
  buffer.
- **Lighting:** a camera with reverse-Z depth, a PBR forward pass, a sun plus point and spot lights, an analytic sky,
  and ACES tonemapping.
- **glTF import:** mirrored to Unity's coordinates, with textures and mips.
- **FBX import** through ufbx, into the same prepared model as glTF: units and axes baked into the vertices, Phong
  materials read as PBR, and textures found beside the file when the path it names does not hold.
- **Hierarchy:** parent/child transforms.
- **Rendering modes:** headless offscreen rendering (`vox render`), and RenderDoc capture (F12 or `--renderdoc`).
- **Two-phase Hi-Z occlusion culling.**
  - The early pass draws what was visible last frame.
  - A depth pyramid is built from that depth.
  - The late pass draws whatever newly became visible, and records visibility for the next frame.
  - GPU counters report what was culled, and why.
- **Automatic LODs:** generated on import with meshoptimizer, and chosen per instance on the GPU by screen-space
  error.
- **Sun shadows:** four cascades fitted to stable spheres and snapped to texels, rendered from GPU-culled draw
  lists, with 3×3 hardware PCF.
- **Debug views:** LOD colours, shadow cascades, light complexity and normals (`--debug-view`, or F2 to F5 in the
  window).
- **Samples:** `samples/Stress` (1,600 spheres and a wall) for culling and LOD, and its Vegetation level for plants, `samples/Lights` (256 point lights
  at night) for clustered lighting, and `samples/Effects` (Particle Systems in a wind, a million sparks among
  them), and `samples/Wasteland` (two chibi soldiers of cubes, walking, running, aiming and firing).
- **Clustered lighting:** a 16×9×24 froxel grid whose light lists are built on the GPU each frame. 256 lights shade a
  1280×720 frame in about 0.3 ms on an RTX 3070.
- **Dithered LOD cross-fades:** when an instance changes LOD, both LODs draw for a quarter of a second with
  complementary dither patterns.
- **Shader hot reload:** in a source checkout, saving a `.slang` file recompiles it and swaps pipelines while running.
  Errors are logged and the previous shaders keep running.
- **Scene-view fly camera** in the window, with Unity's controls.
- **GPU integration tests** for occlusion, clustering and LOD fading, rendering offscreen. They skip on machines
  without a GPU.
- **Still Objs cost the view next to nothing (2026-12-06).** In CubeGame's Greywater Basin, about 8,950 still
  instances of furniture and loot, a view's Extract built every instance again each frame into a new list, so the
  list grew and touched new memory every frame, and looked up each instance's last model matrix by its Obj in a map
  of them all. A view now keeps what each Obj drew and copies it while the chunks its renderer, Transform and World
  Transform are in have not been written since (the world's change ticks), keeps its lists from frame to frame, and
  finds last frame's matrix by the instance's place in last frame's list, by its Obj only where that differs.
  Measured with `vox render --profile` back to back on the same machine: Extract 4.2 → 1.1–1.2 ms a frame, Model
  Parts by itself 0.6 ms; on a busy machine 25 → 2 ms. The pictures match. The profiler shows Extract's parts: Scene
  (View, LODs, Lights, Surroundings, Renderers, Model Parts, Straddles), Portal Glows, Proxies, Glass Sort, Baked
  Light, Motion, Mark Still and Sun Pages.
- **CubeGame's levels played in the editor at three times the speed (2026-12-17).** Playing CubeGame's Zombie Ruins
  Test and Greywater Basin in the editor took 22–26 ms of CPU a frame against 7–8 ms on the GPU. Most of it was the
  endless voxel rings comparing the played world's biome map word by word each frame, because play brings copies of
  the same ground: a ring now keeps the ground it was found equal to. Smaller costs went too: voxel navigation
  measures each column once before sorting, the lifecycle keeps each phase's list of behaviours until those running
  change, gizmos and gizmo icons find their types once, and the shadow cache, voxel rays, the edit index, switches and
  dimensions use quick hashers for their keys. A loaded prefab starts reading its clips behind the game, and clips are
  looked for once per clip rather than per Obj. Median CPU a frame, editor playing: Zombie Ruins 26.0 → 6.8 ms,
  Greywater Basin 22.0 → 8.1 ms; `vox render`: 7.6 → 4.9 ms and 8.5 → 6.1 ms. `tools/cubegame-perf.py` measures
  both levels both ways on a copy of the project.
- **No second-long stall when CubeGame's first zombies come (2026-12-17).** The horde's first spawn stopped the game
  for 1.1 s while about 35 FBX clip files were read, about 50 ms each. Clips the game plays are now read behind it, an
  Obj whose clips are not read yet standing at rest until they are, and a Motion Set is given once all its clips are.
  Models made from their own files, box models' meshes and meshlets and clip files alike, are kept cooked in
  `.voxear/ImportCache`, keyed by their files, settings and the engine's build, and read back next time; entries
  unused for a month go. The spawn's worst frame, `vox render`: 1113 ms → 107 ms the first time, 71 ms after; what
  remained was the game loading its zombie prefab with the blocking `Prefab.Load` (uploading its models, 30 ms): it
  loads them with `Prefab.LoadAsync` now, and a background load's models are uploaded with the next frame's commands
  rather than each upload waiting for the GPU and the frames it is drawing, textures too, and read back from the
  import cache. The spawn's worst frame 67 → 31 ms, the zombies walking from the same frame as before. As the game
  plays, a Motion Matcher's state is made on a thread of its own, its clips fitted and its search data built, the Obj
  playing the state it was in, or standing at rest, meanwhile; as a level loads, at once. Motion matching in the
  spawn's frames: 17.2 ms at worst, 64 ms in all → 0.5 ms, 3.8 ms in all. The shadow cache keeps its Objs in draw
  order and finds each by its place, by a map only where the order differs: Greywater Basin's Shadow Cache 1.66 → 0.37
  ms a frame (`vox render`), 2.00 → 0.38 ms (editor playing). Tracing the sun's voxel shadows at half size and filling
  in was tried and left out: it kept 0.75 ms only by losing the one-pixel shadows ribs cast on walls, and 0.2 ms
  keeping them. `tools/cubegame-perf.py` lists each run's longest frames and takes `--cold`.
- **Natural World's stalls and grass (2026-12-17).** The island demo stopped for a second twice as play began. A
  script's first ray made physics take the 4 km terrain's 256 height fields one after another (840 ms): they are now
  made on every core at once (64 ms). Then the weather's first rays down met the terrain's tiles and every plant's body
  unsorted, as no physics step had sorted them in yet (1,000 ms): many bodies added before a step are now sorted in at
  once (1 ms). The two frames: 1,180–1,320 ms → 400–420 ms and 1,110–1,190 ms → 120–130 ms. A tool reading the
  Profiler's frames stalled the editor 80–220 ms a read, writing out all 300 frames kept: it now writes those asked
  for. Grass is drawn in six rings, each √2 times as far as the last, in place of four twice as far: far blades take
  coarser LODs sooner. Opaque (grass) at 1080p 17.4–18.7 → 15.4 ms, Depth (grass) 2.5 → 1.9 ms. The rest of the grass's
  cost is shading blades of tiny triangles: a scanned clump of 11,800 triangles at 1.6 a square metre is 7 ms of it,
  its 1,900-triangle LOD1 half that. `tools/natural-world-perf.py` measures the demo in `vox render` and in the editor
  with the explorer walking.
- **No stall as an endless volume's rings move on (2026-12-19).** Flying 10 m/s over CubeGame's Greywater Basin in
  the editor, the frame stopped for 150–470 ms four times in 40 s. A ring had to make its prints again each time a
  column it made left the area it held prints for: it halved them for its coarser voxels anew, packed 190 MB of words
  and uploaded them, waiting for the GPU. Now, once a ring's window comes within a quarter window of that area's
  edge, the prints round where it is going are found, halved, packed and written to memory the GPU copies from on a
  thread of their own, and the frame only copies them in with its own commands (about 2 ms). A ring keeps the halves
  it made. The flight's longest frame: 380–470 ms → 110–230 ms, and what is left of those is the test's carried
  player, not the world. The median frame and the pictures are unchanged. The profiler's Voxel Volumes shows Columns,
  Read Kept, Edits and Prints. The user's editor was a nightly from before CubeGame's levels were made three times
  faster (2026-12-17): 22–25 ms a frame there, 8–9 ms on master. `tools/cubegame-perf.py --baked` measures with the
  project's kept columns.

Moved to M5 (Lighting), where they belong with the rest of the shadow and geometry work:
- Shadows for point and spot lights.
- Meshlet-level culling.

The original M1 scope:

- Render graph (barriers, transient aliasing, async compute) and bindless descriptors.
- Slang toolchain, with shader hot reload.
- glTF import, then meshlets and LOD generation.
- Rendering basics:
  - camera, depth and a PBR forward pass
  - directional, point and spot lights in clusters
  - cascaded shadow maps
- **GPU culling:** frustum culling plus two-phase Hi-Z occlusion culling per instance, with no CPU readback.
- **Built-in LOD:** LODs generated on import, selected on the GPU by screen-space error, with dithered
  cross-fades. A model's own LODs (`Rock_LOD0`, `Rock_LOD1`…) are used in their place, unless its import
  settings turn off Use its own LODs.
- Debug views (wireframe, normals, overdraw), GPU timestamps, and Vulkan debug names on every pass and resource.
- One-button RenderDoc capture through its in-app API.

**Exit:** a glTF scene renders lit and shadowed at a solid frame rate, on Linux and Windows.

## M2 — Content, scenes and levels ✅ (done)

Done so far:
- **Asset database** (`voxear_assets`): GUIDs in `.meta` sidecars, moves and copies handled, asset references with
  parts (`guid#mesh0.0`), and `vox assets`.
- **Scenes:** the `.scene` TOML format, with loading and saving. A round trip is tested.
- **Content:** source assets turned into GPU meshes and materials, one import each. Supports `.material` files and
  inline materials, and remembers sources for saving.
- **Levels:** `.level` files, scene diffing (shared scenes stay loaded), `reload`, and Scene Persistence with no
  duplicates on reload.
- **Destroying Objs:** deferred destruction (OnDisable, then OnDestroy, then removal at the end of the frame;
  hidden from rendering at once).
- **From C#:** `Level.Load`.
- **Samples:** `start_level` in `voxear.toml`, replacing the old `[[objs]]` list. Hello is now a two-level day and
  night sample sharing its environment scene, which meets the exit criterion's scene-sharing half.
- **Post-processing, the Voxear Look** (pulled forward from M5):
  - motion vectors
  - TAA, FXAA and contrast-adaptive sharpening
  - bloom and auto exposure
  - AgX, ACES, Khronos PBR Neutral and Reinhard tonemapping, with white balance and lift/gamma/gain grading
  - vignette, height fog, depth of field, motion blur, chromatic aberration, grain and dithering
  - `voxear`, `neutral` and `cinematic` presets, set per scene in `[post]`, and `vox render --post`

- **Prefabs:** `.prefab` files, instances in scenes with per-field overrides, nesting and variants, and instances
  saved back as instances.
- **Instantiate from Rust and C#:** `Prefab.Load` and `Instantiate`, `AddBehaviour`, `GetBehaviour` and
  `Obj.Destroy`. Awake and OnEnable run before Instantiate and AddBehaviour return. Runtime Objs unload with the
  active scene. Hello's night lamps are prefab instances and a variant, and its fireflies are instantiated at
  runtime.

- **Behaviour fields** set from scenes and prefabs before Awake (`[obj.fields."Type"]`, `[SerializeField]`),
  layering through instances and overrides. Covers numbers, vectors, rotations, enums, lists, `Prefab` and the lazy
  `Ref<T>`, with warnings that name the field when a value does not fit. `Obj` fields reference Objs in the same
  file as `{ obj = 3 }`, follow each prefab instance to its own copies, and save back as ids or paths.

- **Math helpers** for scripts: Unity's Vector3, Vector2, Quaternion, Mathf and Random helpers on the
  System.Numerics types, through C# 14 extension members. Also Obj world position and rotation, the
  Forward/Right/Up directions and `LookAt`, all tested in `managed/Voxear.Core.Tests`.

- **Today's C# in what a game's author reads:** the new-script and new-project templates, Hello's scripts and the
  manual's examples have a namespace for the whole file on one line (`namespace MyGame;`) and collection
  expressions (`private Obj[] lamps = [];`), as a game written now would.

- **Content build:**
  - `vox content build` walks the dependency graph from levels, prefabs and field-named assets, and groups assets by
    usage set into LZ4 bundles.
  - The bundles are named by content hash, with a readable catalog.
  - Every read goes through an `AssetReader`, so `vox run --bundles` plays from built content. Hello shows each level
    opening only the bundles it needs, which meets the exit criterion.

- **Async loading:**
  - `Level.LoadAsync` with progress, `IsReady` and `AllowActivation`, and `Prefab.LoadAsync`, both awaitable.
  - A worker thread reads files and prepares models: glTF parsing, image decoding and LOD building. The main thread
    uploads them within a per-frame budget.
  - A main-thread `SynchronizationContext` brings every await back to the frame. Hello switches levels with
    `await Level.LoadAsync`.

- **Unloading:** after every level change, everything no live Obj or prefab in use needs is freed: models, meshes,
  materials, textures, prefab data and open bundles. The GPU buffers use a range allocator, with frees deferred past
  frames in flight. Developer controls are `Content.UnloadUnused()`, `Content.Usage` and `prefab.Keep()` /
  `Release()`.

- **Fields and content roots:** nested `[Serializable]` types and behaviour or interface references in fields, and
  `[content]` include and exclude patterns for the build.

- **Cooked models:** the content build stores models ready for the GPU, with meshes, LODs, decoded textures and
  materials, so loading needs no import work. A cache keyed on input hashes means unchanged models are never cooked
  twice.

- **Compressed textures:** cooking compresses colour textures to BC7 and normal maps to BC5, with mips built on the
  CPU in linear space. The encoders are Voxear's own, and the GPU checks BC support at startup.

- **Bundle sizing and layered catalogs:**
  - Large groups split, and tiny bundles merge into one their roots open anyway (Hello goes from 7 bundles to 3).
  - `Content::mount` and `--overlay` layer built content over the game, replacing assets by GUID and adding new
    ones. This is the base mods build on in M11.

- **`[ContentRoot]`:** code that loads by path names what it loads, so the build ships it even past `exclude`,
  and warns about patterns that match nothing.

- **Async IO:** batched reads through io_uring on Linux and IoRing on Windows 11, with a plain fallback.
  Background loads read in waves, one batch per step down the dependency graph.

- **GPU decompression:** cooked models carry their GPU data as one GDeflate payload in 64 KB tiles. The GPU
  decompresses it (`VK_NV_memory_decompression`) and uploads the whole model in one submission; without that
  extension the loading thread decompresses it.

**Exit:** a two-level sample shares scenes between levels and loads only what each level needs.

## M3 — Editor shell and Voxear UI (continuous)

The editor is never finished, as Unity's is not: M3 stays open beside every other milestone, each of which brings
windows and tools of its own, and it takes what users find missing or falling short as they go. The lists below
say what is done and what comes next.

Done so far:
- **Voxear UI foundation** (`voxear_ui`):
  - a retained tree of panels and labels with taffy flexbox layout
  - parley text from system fonts, rasterised hinted by swash at the physical size into a glyph atlas
  - SDF rounded, bordered quads and glyphs, drawn in one pass after post-processing with linear blending
  - tests without a GPU, and one that checks the drawn pixels
- **Markup and style sheets:** `.vui` documents and `.vss` sheets in the spirit of UXML and USS: USS's
  selectors, the CSS cascade with inherited text and `var()` theme tokens, `oklch()` colours, and warnings that
  name the file and line. The cascade styles again only what changed, and finds rules by name, class and type,
  so the editor's idle frame spends nothing on styles where it spent 8 ms.
- **Pointer:** `:hover`, `:active`, clicks and the wheel.
- **Controls:** ScrollView with clipping and a floating scrollbar, and virtualized ListView and TreeView, which
  keep elements only for the rows on screen. A list of 100,000 items makes 11 rows.
- **Input controls and the keyboard:** TextField (on parley's editor: selection, word movement, clipboard, input
  methods), Toggle, Slider and Foldout, keyboard focus with Tab order, `text-align`, and a default theme in the
  editor concept's look. Window events reach the UI first through `ui_input`, which wraps the system clipboard.
- **Layout and motion:** CSS grid through taffy's own parser, transitions with CSS's easing curves, and
  SplitView, Tabs and Dropdown (with a popup layer above everything).
- **Docking:** areas of tabbed panels in split panes, rearranged by dragging tabs into an area or onto its edge,
  with a drop preview; layouts read and write as text for workspace presets.
- **Stats overlay**, the first thing built with it: F1 in a game window, `--stats` on `vox run` and `vox render`,
  written as `StatsOverlay.vui` and `.vss`. Clicking its header folds it. A compact stats panel sits over the
  Scene and Game views (their **Stats**), and a build profile's **Stats panel** gives it to a Release build's
  players, on F1 or shown from the start.

- **The editor, first slice** (`vox editor`): edit mode without scripts, the concept's layout with the top bar,
  docked Hierarchy, Project, Scene, Console and Inspector, and the status bar. The Scene view renders into its
  panel through the editor's own fly camera, and the Inspector edits the selected Obj's name and Transform.
- **The editor's design:** the default theme and the editor follow the design's tokens, type and shapes (the
  Graphite + Abyss spec, then the concept's colours and a more compact density):
  the top bar with the mark, workspaces, command bar and play pill, an icon rail, 40px panel headers with their
  own buttons, 28px rows with an accent bar on the selected one, viewport overlays (tool strip, stats chip and an
  axis gizmo that turns with the camera), the Inspector's header, sections and coloured axis fields, and the
  status bar. Voxear UI gained line icons, `box-shadow`, dashed borders, `line-height`, shapes, a switch and
  checkbox, segmented controls, slider values, double clicks, and splits that keep the second pane's size or the
  first's share.
- **A Unity-style Project panel:** folders as a tree on the left, and the open folder's contents on the right as
  tiles or, when narrow, as rows with sizes, with a breadcrumb; double-clicking a folder opens it. Folders take a
  colour, and Favourites sit at the top of the tree, both kept for the project.
- **Play mode with state restore:** Play copies the edited level into a fresh engine with the scripts (built and
  started on the first Play, then kept, since .NET starts once per process) and shows the Game view; Stop
  destroys the played world and brings the edited level back as it was. Pause and Step, and the selection
  follows between the two.
- **VoxDocs, first slice** (`crates/voxear_docs`, after the CookieJarTools Cookbook, and called the Cookbook at
  first): Markdown pages in the project's `Docs` folder, read and written in a VoxDocs tab, with the page tree, search, back and forward,
  links to pages, headings, files and the web, missing pages written from their links, checklists that save,
  callouts, tables and code. Voxear UI gained rich text with clickable links, and `white-space: nowrap`.
- **LayerCake as level loading** (after the CookieJarTools scene switcher): scenes in a level marked `active`,
  `required = false` or with a `weight`, levels that stand on a base level, background changes with weighted
  progress, held activation, a least time and options to keep the rest or the active scene, `Level.LoadAsync` with
  `LevelLoadOptions`, `Ready`, `Activate`, a throwing await and static switch events, and a Levels panel in the
  editor that opens, plays and switches levels.
- **Saving and undo:** Ctrl+S writes the open level's changed scenes back to their files, round-tripping Hello's
  unchanged; undo and redo for Inspector edits; an unsaved marker, and a second click before a level change
  discards edits. A Save button beside the top bar's search is lit while there are unsaved changes.
- **Scene view tools:** click an Obj to select it; move, rotate and scale handles driven by the tool strip (and Q,
  W, E, R), Pivot or Center, Global or Local, snapping with Ctrl, and each drag one step to undo.
- **Editing Objs:** context menus and dragging rows in Voxear UI; the Hierarchy makes, duplicates, deletes and
  reparents Objs, with undo, keeping each in its scene with its id; values marked "Keep value after play" in the
  Inspector come back into the edited level when play stops.
- **A Hierarchy that costs the same however many Objs (2026-12-06).** With CubeGame's Greywater Basin open, about
  9,000 Objs across seven scenes, the Hierarchy listed every row again each frame: 18.8–24.3 ms of the editor's
  frame, its largest cost. It now lists them again only when what a row shows changes, by the world's change ticks:
  an Obj made, renamed, given another parent, switched or deleted. 0.11–0.12 ms a frame there. Test: the Hierarchy
  lists its rows again only when what they show changes.
- **Components in the Inspector:** Mesh Renderer, Light and Camera values edited in place; script fields described
  from the scripts' build by a .NET tool (`Voxear.ScriptInfo`), rebuilt in the background when a script changes,
  with their starting values; references picked in a searchable object picker or dragged from the Hierarchy and
  the Project, colours in a colour picker (HDR, with intensity in stops, for emission), lists
  with items added and taken out, and nested
  `[Serializable]` tables; Add Component and Remove Component; all of it undoable, and component values keepable
  after play.
- **Switching Objs and components off**, as Unity's `SetActive` and `enabled`: the Inspector's tick by an Obj's
  name switches it and everything under it off (its behaviours get OnDisable and OnEnable, and the Hierarchy dims
  it), and each component's tick switches that one off, its values kept and still editable. Rendering skips what is
  off (lights, meshes, models, foliage, wind, seasons, post volumes, cameras, LOD Groups), and so do physics (3D
  and 2D colliders, characters, vehicles, wheels), sound (sources, listeners, acoustic walls) and the Seasons
  clock. A behaviour's own tick gives it OnDisable and stops its updates, its C# `Enabled` following it. Undoable;
  saved in scenes and prefabs as `active = false` and `enabled = { light = false, "Game.Flicker" = false }`, left
  out when on; `Obj.Active`, `ActiveInHierarchy`, `IsEnabled`/`SetEnabled(EngineComponent)` and `Enabled` on the
  component handles in C# (native API 61).
  - [ ] Objs that are off left out of Scene view picking, and their gizmos hidden, as in Unity
- **Command palette** (Ctrl+K): commands with their shortcuts, Objs, levels, assets, settings and VoxDocs pages,
  matched fuzzily, run from the keyboard or with a click, with what ran recently first. Scripts add commands with
  `[Command]` (run in edit mode against the edited level, undoable, with their own keys), and Rust code with
  `Editor::add_command`.
- **Tests** (`Voxear.Testing`): `[Test]` on a static method, with a title, `Category` and `Order`, and `Assert`
  (`True`, `Equal`, `Near`, `Null`, `Throws<T>`, `Fail`). The Tests window lists them by category with Run All, a
  run button per category and per test, each one's outcome, time and what a failure said, and a filter. While
  editing a test runs against the edited level and one Undo takes back what it changed; while playing, against
  the running game. `vox editor call tests.run` and `tests.list`; the manual's Testing Your Game page.
- **Windows and rows, tidied:** one options menu per window with its own options first; stronger button hovers;
  Building beside Play, and the Game view's full screen and Gizmos; guide lines in trees and coloured Hierarchy
  icons; Input Actions folds; a palette result for a setting opens it; Ctrl shortcuts no longer type into
  fields; a tile's long name scrolls on hover. The Light's Inspector picks its type with icon buttons, shows a
  live picture of the light and sets its rows under headings with sliders and units; the Mesh Renderer shows
  previews; the terrain tools have icons, headings and a picture of the brush.
- **Voxel Volume Inspector:** an endless volume's brush tools in a strip with icons (Off, Carve, Fill, Box, Area,
  Cover, Dig, Build, Cut, Print), a picture of the picked tool cut through the ground with its sizes, a line of
  how it is used and only its settings; the rest in folded sections with icons (Size and Voxels, Seen Far Off,
  Ground, Water and Sea, Trees, Crops and Cover, Floating Rocks, Building, Mobs, Stamps), each showing only what
  applies. `field.set` names every brush field whichever tool is picked.
- **Right-click menus:** a menu opens its submenus beside it; the Project panel's New items sit in submenus by
  kind, Folder Colour is a submenu of the folder's icon in each colour (a `MenuItem` may show an icon, and a submenu
  `swatches` of them in a row), and a folder's colour shows on its tile. The Hierarchy's New items sit in submenus by
  group (3D Object, Light, Effects, Audio, World, UI, Gameplay), Empty and Camera at the top. Scripts add items of their own with
  `[ProjectMenuItem]` and `[ObjMenuItem]`, to the Project panel's menu by asset type and to the Hierarchy's by
  script; `menu.items` and `menu.run` in `vox editor call`. Trees draw one guide line per open item down to its
  last child, with a tick at each row.
- **Preferences:** the editor's own settings (Scene view, Play mode, Console, appearance, external tools, keys,
  tools) in the rail's drawer, laid out as Project Settings is, and in the palette, kept per project with the palette's
  recent items.
- **Hierarchy order:** scene headers, Objs in their scene's order (saved as shown), dragging before, after or into a
  row or onto a scene, undo putting Objs back at their places, `IInstance` badges and tinted prefab instances.
- **The Console, after Sifter:** one line per row in columns, categories nobody declared (a `[Tag]`, the scripts'
  namespace, the engine's crate, the compiler) in a Categories menu, a search with words, `tag:`, `-tag:` and `/regex/`, level
  toggles with counts, Collapse, Clear, Error Pause and muting; the selected line's stack coloured part by part, the
  engine's frames folded under My code only, each frame opening its file at its line in the code editor the
  settings name, and a line about an Obj selecting it. Scripts' lines carry their .NET stack and Obj.
- **Scripts build when Voxear is started from a packaged app (2026-12-03).** Started from an app that carries its own
  libraries, Voxear starts itself again without that app's library paths, which had .NET load the app's older
  OpenSSL and fail to build the scripts. The compiler's output reaches the Console as one entry for each error, a
  crash's stack trace with it, not one entry for each line.
- **Scripts open in Whisk:** the Code editor setting, a typed choice with Whisk first, opens a script with its whole
  project at the line asked for; with Whisk not installed, the script opens as the desktop opens text files and the
  editor says how to get Whisk. Open Project in Code Editor, in the palette, opens the project folder.
- **Engine installs for the launcher:** an install finds its own files (`VOXEAR_HOME`, or `engine.toml` above
  `bin/`), game scripts build against the engine running them (`managed/Voxear.Scripts.props`), projects accept the
  launcher's version pin, `voxear-editor --project` opens one, `vox new` makes one (Empty or 3D) for the launcher's
  form, and `voxear-dist` packages a checkout as a release archive with its `engine.toml`. Signed nightly releases
  are published with the manifest the launcher reads (CookieJarTools/VoxearReleases). A nightly is built and
  published each night at 03:00 UTC when master has moved since the last one. Scripts' interop reads and
  writes C#'s values unaligned, which a Release `Voxear.Core` needs.
- **C# hot reload:** changed scripts build in the background and reload, into the running game while playing: every
  behaviour is made again from its new class under the same handle with its fields carried over (private ones,
  script types, references to behaviours), OnDisable and OnEnable but no Awake or Start, and the old build unloads,
  checked to have left memory. `vox run`'s window reloads them too. A build that hangs is stopped.
- **Windows, drawers and workspaces:** a context menu on panel tabs (Close, Close Other Tabs, Reset Layout), a
  Window button listing every panel, the rail opening Levels, Lighting, Project Settings and Preferences as a
  drawer, the World and Profiling
  workspaces each keeping its layout, and dropdowns as wide as their options and kept on screen.
- **The Scene view's header:** Lit, Unlit and Wireframe shading, gizmos for lights and cameras with the selected
  one's reach or frustum, and full screen.
- **The Project's files:** context menus to open, show, copy the path, rename (with the `.meta`, and a script's
  class), duplicate, delete into `.voxear/Trash`, and make folders, scenes, levels, materials and scripts; and the
  Inspector for what is selected there, editing materials in place.
- **Prefabs in the editor:** made by dragging an Obj onto the Project, opened on their own in prefab mode with a
  way back, saved, and reloaded by their instances; components locked for designers with the values they still
  see, and scripts moved up and down.
- **The Profiler:** the last 300 frames' CPU and GPU times as a chart, and one frame broken down as Unity's
  Hierarchy does: samples with their total and self time and calls, from the editor's stages and panels, the
  engine's steps and systems, each behaviour's callbacks by class and method, and scripts' own
  (`Profiler.Sample`, `ProfilerMarker`); the GPU's passes, and what was drawn, culled and loaded.
- **The object picker:** reference fields, the Mesh Renderer's mesh and material among them, open a search of what
  they can take, with icons and where each is, narrowed as it is typed and picked from the keyboard.
- **Previews:** materials, prefabs, models and meshes drawn on their own into a shared atlas, a few a frame, and
  shown in the Project panel, reference fields, the object picker and a large Inspector preview a drag turns. Any
  size, background, rotation, offset, zoom, field of view and light, from Rust (`Renderer::add_preview`,
  `AssetPreviews`) and C# (`Preview.Of`), read back and saved as PNG. Voxear UI gained images.
- **Build profiles and the Build window:** `.buildprofile` files that change a base profile key by key, with a
  Release and a Development profile per platform in new projects; levels, development options, C# defines, player
  settings and the version. `vox build --profile` builds the scripts, the content the profile's levels need, and a
  player (`voxear-player` under the game's name) with what it runs in `Data/`, and writes `build-report.json`. With
  `--progress json` it reports in JSON lines and stops on `cancel`, which the editor's Build window follows in its
  own process: the profiles and their settings, each stage with its time, the content's progress, the log, Cancel,
  Run and Show in Files.
- **The layout kept:** the editor opens with the panels and workspace it was closed with, each workspace's layout
  kept in `.voxear/Editor.toml`.
- **VoxDocs editing:** a page's title, tags and Markdown with the page as it will read beside it, saved by Save,
  Ctrl+S, Done or opening another page, and renamed by its title. Multiline text fields scroll to the caret and
  with the wheel, and every text field undoes and redoes.
- **Pictures in VoxDocs:** PNG and JPEG pictures beside a page or in the project, shown at their size or fitted to
  the page; the project's `Docs` are no longer scanned as assets. Voxear UI gained `aspect-ratio` and mip-mapped
  images.
- **VoxDocs tags and headings:** tags over the page tree filter the pages, and "On this page" lists a long page's
  headings beside it, following the reading.
- **More of Sifter in the Console:** category colours kept with the project, saved filters, hiding chosen
  assemblies in traces, and the player's log from Run in the Build window.
- **VoxDocs Docs Health and home:** pages out of date, links that go nowhere, missing pictures, and pictures no page
  shows, each a link to its page or file; and home lists the pages updated lately and how healthy the docs are.
- **Live assets in VoxDocs:** a page's picture naming a prefab, model or material shows its preview, kept up to date.
- **`vox upgrade`** for the launcher: a project moved onto this version, pinned and given what this version's
  projects have, each change said in plain words, refused before any change for files from a newer Voxear.
- **The player's log kept:** a built game writes its log to the user's data folder, the run before's beside it, and
  the Console's Logs menu reads either in.
- **The editor's log kept (2026-12-16):** the windowed editor writes its log to `.voxear/Editor.log` in the project
  and keeps the run before's as `Editor-prev.log`, so a crash leaves a record when the launcher started it; panics
  are logged with their stack, in the editor, the player and the server, as is the error the editor stops with.
  The Console's **Logs** menu (once Player Log) reads the editor's run before back in.
- **A GPU that stops says why (2026-12-17):** each render-graph pass leaves a checkpoint as it starts, and every
  buffer's addresses are kept with its name; a device lost is logged once as an error naming the pass each queue
  last started and finished and, where the driver reports faults, the address that faulted and the buffer it is in
  or just past. Images are read and written with robust image access, so a shader past an image's edge reads zeros
  and writes nothing rather than stopping the GPU. Two ways a buffer the GPU still used could be freed under it are fixed: what is
  let go between frames (a Scene view or camera closed, the splash's uploads) waited only for the frame before the
  one just submitted, and now waits for that one; and endless Voxel Volumes' rings cut after the GPU's memory ran
  out were freed while a batch made beside the frames was still to be placed into them, which is now placed first.
- **Bundle compression:** LZ4, quick to load, Zstd, smaller, or none, from the project's `[content]` or a build
  profile, chosen in the Build window too, and recorded in the build report. A build log line naming a file shows it
  in the Project panel when picked.
- **Editing build profiles:** the Build window edits the picked profile in place, writing only what differs from
  its base; its log filters by level, and a build finishing behind other windows says so on the desktop.
- **The Voxear Manual in VoxDocs:** the engine's own pages, in `manual/`, shown after the project's in every
  project, shipped in each install and read but not written there. First pages: getting started (installing, a
  first project, the editor, playing, building), Objs and levels, scripting in C#, and VoxDocs itself; a test keeps
  every link and picture in it working. `vox doctor` no longer asks an install for the shader compiler.
- **The manual's models, lighting and debugging pages:** models and materials, lights, the sky, cameras and
  post-processing, and finding problems with the Console, the Profiler, the Frame Debugger, the Entities panel and
  a running game's own tools. The command bar now tries a query's first letter wherever it is, so "tool" finds
  "Rotate tool" before titles whose letters are only scattered.
- **The manual's game UI, ECS and content pages:** a first menu, UI markup, style sheets and UI from scripts;
  components, systems and queries from C#; and what goes into a build, bundles, and loading and memory.
- **VoxDocs' Code Reference:** a page for every public type of the game's scripts and of Voxear.Core, made from its
  `///` comments each time the scripts build, and linked to from any page as `[[code:Voxear.Prefab]]`.
- **Guide checks written in C#:** `[DocsCheck]` static methods, listed by ScriptInfo and in Action…, that a page's
  `check:code/` step runs through the scripts against the edited level, starting them without playing. That finishes
  the VoxDocs parts the Cookbook has.
- **VoxDocs' tags while writing and among many:** a page's tags as chips with the project's tags suggested, and a
  box that finds a tag when there are more than show at first.
- **Scene captures and GIF recordings in VoxDocs:** Capture Scene, Record Scene and Record Game put a PNG or a
  three-second GIF in the page being written, from the renderer's new captures; GIFs play on a page.
- **Image…, Link… and Action… while writing a VoxDocs page**, and a guide's step that makes an asset where it says.
- **Pictures dropped on a VoxDocs page** while writing it: copied beside the page and put in at the cursor.
- **A live material's fields on a VoxDocs page**, under its preview, changed and saved there as in the Inspector.
- **Docs Health by git:** a page is out of date by git's last change of it and of the files it links to, not the
  date in its header, and Health counts the comments the project's types still need.
- **Notes, code checks and Copy [Documentation] in VoxDocs:** Edit on a Code Reference page writes its note,
  kept in `Docs/.code-notes`; Docs Health finds notes for code that is gone and lists the project's types with no
  page; and a page's menu in the tree copies its link or a `[Documentation]` attribute.
- **Windows archives and the release workflow:** `voxear-dist` packages for Windows when run there, and a
  workflow builds both platforms under one version and, when asked and given the signing secrets, signs and
  publishes them for the launcher. Neither has run yet: that needs GitHub's runners.
- **The Console's settings screen**, as Sifter has it: a live sample drawn by the Console's own code over row
  height, colour by kind, alternating rows, how a category shows, the stack's parts, colours, and how many lines are
  held. That finishes what the Console takes from Sifter.
- **Step-by-step guides in VoxDocs:** steps that run a command by its title and checks that tick themselves for an
  Obj, a component or a file, with how far each guide has got kept for each person.
- **The Code Reference by folder:** inside each namespace, a type's page sits in the folders its source is in, read
  from the debug symbols, so the engine's 90-odd types are found by area rather than in one long list.
- **`[Documentation]` and `[Excerpt]`:** a book button in the Inspector that opens a behaviour's or field's VoxDocs
  page, a page's section shown above a field and kept up to date with the page, and each page's In the code. Voxear
  UI now breaks a padded label's words to its content width, so wrapped text in a narrow table cell no longer loses
  its last line.
- **Themes in OKLCH:** every colour of the default theme made from a base, an accent and a contrast, as Linear makes
  its themes, so dark, light and custom themes hold together. Dark gives the default theme's own colours; Light and
  Custom are picked in Preferences ▸ Appearance, a colour from its swatch.
- **Starting in seconds, with a splash:**
  - **What changed:** the renderer's 175 pipelines are compiled all at once on every thread. They are kept on disk
    for each build and GPU, so a start no longer depends on the driver's shared cache, which other builds push out.
  - **The splash:** until the first frame, the window shows the engine's name, what it is doing, and how many
    pipelines are made.
  - **Measured** on the RTX 3070 while other builds ran:
    - one at a time with nothing kept, as before: 248 s;
    - all at once: 51 s. The water pipelines, at 38 s each, are what it waits for;
    - from what the first start kept: 2.8 s. The editor opened 8 s after starting.
  - **Kept small:** each pipeline is kept on its own, made from its own data, and the pieces pipelines share are
    kept once, so a file holds what is used, about 0.5 GB, and is never read whole. Before, the whole driver cache
    was saved and only grew, to 1.5 GB, and the renderer's 24 shadow tests climbed from 8 GB to 15.6 GB reading it;
    they now stay near 4 GB, and run in 168 s where they took 447 s. All 193 of its GPU tests run in one program
    at under 7 GB.
- **A first start that answers:** the renderer is made on a thread of its own while the window goes on answering
  the desktop, which no longer calls it not responding; the splash follows the window as it is resized, and closing
  it ends the start at once. The endless Voxel Volumes' pipelines, which took the driver six of a first start's
  seven minutes, are made behind the first frames unless already kept, and a project's custom shaders and a pack's
  surface programs are made again without holding up a frame. The Hello sample's first start went from 429 s to
  42 s for a game and from 375 s to 52 s for the editor; later starts stay under 3 s.
- **The Voxel world's pipelines in 40 s:** each of the endless Voxel Volumes' passes runs the generator's programs
  from one place, in a loop over the runs it needs, where the trees pass ran them from six: the driver compiles
  their 17 pipelines in 40 s, which took 10 minutes, and `slangc` the shader in 4–5 minutes, which took 20. What
  they make, and how fast, is as it was.

Next in M3:
- UI core:
  - [x] keyframe animations
  - [x] floating windows: Float on a tab's menu, or a tab dropped outside every area; moved by the bar, resized by
    the corner, docked again by a tab, and kept with the layout
  - [x] backdrop blur behind the viewport overlays (`backdrop-filter: blur()`)
  - [x] the C# UI API: `UiDocument.Load` and `Find`, text, classes, visibility, values and styles, and `Clicked`;
    the game's UI drawn over the Game view while playing, and over a player's window
  - [x] pack `.vui` and `.vss` files into built games: every document is a root, and its sheets ship with it
  - [x] UI built in code, as Unity's UI Toolkit: `UiDocument.Create()`, `new Panel()`, `Label`, `Button`,
    `Toggle`, `Slider`, `TextField`, `ScrollView`, `Foldout`, `Dropdown` and `Icon`, `Add`, `Remove` and `Clear`,
    and `Changed` with each kind's own event
  - [x] list and tree views at runtime from C#, filled from code: `ListView<T>` and `TreeView<T>`, with `MakeRow`
    and `BindRow`, rows filled in the frame they show in, and the selection
  - [x] **Project Settings**: a pass that exposes as much of the engine as Unity's Project Settings do, well
    organised, so a game can be tuned without touching code:
    - [x] Project Settings and Preferences in the side bar's drawer, laid out alike: the categories down the side,
      titled sections with rarely wanted settings folded under Advanced, a search across every category that matches
      names, sections and the words of tooltips, a tooltip on every setting with its default, values changed from
      the default marked, reset per value or per category, a manual page per category, and changes shown live;
      every setting listed with its category, tooltip, type and range, and set by key, through `vox editor call`
      (`project_settings.get`, `project.set`, `settings.get`, `settings.set`, `settings.show`)
    - [x] exposed there: audio, network, content, Portals, languages, the product name, start level and C#
      project, Tags and Layers and the collision matrix, and new engine settings: gravity in 3D and 2D, the
      fixed step, the longest frame and fixed steps a frame (`[time]`), and which input actions the game plays
      with (`[input]`); Preferences gains the Console's rows, gizmos, networked Play's test players and network,
      and a list of every shortcut
    - [x] Unity's sections set against the engine, and what the engine had only in code or the environment
      brought in: the time scale (`[time]`, `Time.TimeScale` settable), vsync, HDR output and the GPU's mesh
      shaders, decompression and ray tracing (`[graphics]`, the environment still winning), the press point and
      the sticks' deadzone (`[input]`, `ProjectSettings.ChangeInput`), and the most voices and the speed of
      sound (`[audio]`); each read from C# (`ProjectSettings.Graphics`, `.Input`), set by `project.set`, carried
      into builds, and in Play mode `ProjectSettings` now reads as in a build; what the engine has no setting
      for yet is listed on the manual's page, and below
  - [ ] **Project Settings, the rest**: what Unity's Project Settings have that the engine has no setting for yet,
    so a game can be tuned for each platform and quality level:
    - one `.toml` file per category in `ProjectSettings/`, written only where it differs from the default, so they
      read well in version control; build profiles change them key by key, as they do now
    - per-platform overrides (Linux and Windows now, more as platforms come), as Unity's platform tabs, and
      per-quality-level values for anything a quality level should change
    - **Quality**: named levels (Low, Medium, High, Ultra, and the project's own), a default per platform, chosen
      by players at runtime; each level sets render scale and upscaler, shadows (resolution, distance,
      cascades, softness), the LOD bias and lowest LOD shown, texture mip limit and anisotropic filtering,
      anti-aliasing, ambient occlusion, GI, reflections and volumetrics, particle and decal budgets, and vsync
      and the frame cap
    - **Player**: company and product name, version, icon and splash, the window (resolution, full screen or
      windowed, resizable, running in the background), the cursor and the display scale
    - **Graphics**: the default lighting look, the default tonemapper, and shader variants kept or stripped
    - **Physics and Physics 2D**: solver iterations, sleep, default friction and bounciness, and body limits
    - **Audio**: sample rate, buffer size, default bus volumes, and Steam Audio's quality (HRTF, reflection rays,
      baking)
    - **Input**: default sensitivities, and input while unfocused
    - **Scripting and compilation**: the C# language version, nullable, warnings as errors, defines per platform,
      optimisation, trimming, and the script execution order
    - **Content and loading**: streaming and memory budgets, and default import settings per asset kind
    - **Saving** and **UI** (the default theme, font and scaling), brought in from where they are kept now
    - C#: every setting read as a typed value (`Physics.Gravity`, `Time.FixedDelta`, `Quality.Current`), the ones
      that may change while the game runs set from code, and quality levels picked by reference, never by name
    - a game's own settings: a class marked `[ProjectSettings]` gets its own category in the window, saved with
      the project and readable from code, as Unity's SettingsProvider
    - **Build settings**, in build profiles and edited in the Build window, so each platform and release ships as
      it needs, on top of the levels, defines, version and compression profiles have now:
      - the target: platform and CPU architecture, the output folder and the names of the executable and its
        data, and a clean build or one that reuses what has not changed
      - scripts: CoreCLR or Native AOT (M12), trimming, optimisation, debug symbols kept beside the build or left
        out, and C# defines per platform and per profile
      - development builds: the Console and dev tools in the game, the profiler able to connect, script debugging
        and waiting for a debugger at start, deep profiling, and extra checks, each its own switch
      - content per platform: texture compression and the largest texture size, audio compression and sample rate,
        mesh compression, the quality levels shipped and the shader variants they need, and what is stripped
      - identity: the icon at each size, the splash screen and its logos, the company and product names, and the
        version with its build number counted up by itself or taken from the git commit
      - packaging: a plain folder, a zip, an AppImage or Flatpak on Linux and an installer on Windows, code signing
        where the platform has it, and Steam depots ready to upload
      - the command-line arguments a build accepts, and the ones it starts with by default
      - every setting the same from `vox build` as from the Build window, so builds on a server match the editor's
  - [ ] **Incremental builds, kept builds, and running them from the editor:**
    - incremental builds: scripts, content bundles and the player each rebuilt only when what they are made from
      changed, so a build after a small change takes seconds; a clean build still on offer, and the report saying
      what was reused
    - builds kept, as an option per profile: each new build goes into its own versioned folder (the version and
      build number, the profile and the date) rather than over the last, with how many to keep before the oldest
      go
    - a Builds list in the Build window: every kept build with its version, profile, date, size and whether it
      succeeded, to run, show in files, compare with another, or delete
    - running any kept build from the editor, with its log in the Console, and arguments to pass it
  - [ ] **Debug tools that connect to builds**, so the Profiler and the other panels look into a running build as
    they do into Play mode:
    - **Connect**: the editor finds development builds running on this machine (and on the local network, later)
      and lists them with their name, version and platform; picking one connects the Profiler, Console, Frame
      Debugger, Entities panel and Audio panel to it
    - **Launch and Connect**: runs the picked profile's latest build, or a kept one, and connects as it starts, so
      the first frames are caught; with "wait for the editor" the build holds at startup until it is connected
    - a connection chip in each panel's bar saying what it is looking at (the editor, Play mode or a build), to
      switch between them, and a build that closes or drops leaving its last capture readable
  - [x] **The Inspector's Debug mode**, as Unity's, switched from the Inspector's `⋯` menu, each Inspector its own,
    and from `vox editor call` (`inspector.mode`, `inspector.debug`); its rows read-only:
    - every value of a script, private and `[NonSerialized]` ones too, each saying whether scenes save it, with the
      attributes that group, hide or draw them set aside, so what is really there shows
    - every component on the Obj, the engine's own as well (its entity, Name, Parent, World Transform, prefab
      links and behaviour handles), and a C# component's raw fields
    - references shown as what they hold (an asset's GUID and path, an Obj's entity and scene path)
    - while playing, the live state behind the components: a body's velocity and whether it sleeps, a voice's
      position and volume, the LOD shown, and a played clip's time
    - for an asset, its GUID, its `.meta` and import data, and what it depends on and what uses it
    - copy a value, or its path in the scene file, from a row's menu
  - [x] **Finding a setting by what it does**, for when its name is not known: one search over every setting the
    editor has (Project Settings, the Lighting panel, Preferences, the components of the open level's Objs and
    import settings) that matches rough words against each setting's name, group and tooltip, and words that mean
    the same (shimmer, sparkle, flicker), not only the name, and `vox editor call settings.find`:
    - in the palette (Ctrl+K), ranked by how well each matched, with the words it matched marked and the line of
      the tooltip that matched beside it; in each settings window's own search the same match, the line that
      matched under the name, its words marked
    - picking one opens its page or panel, scrolls to it and flashes its row, and selects what it belongs to
      where it is on an Obj or asset
    - settings hidden for now, as those of a feature turned off, still found, saying what turns them on
  - [ ] **UI navigation**, for gamepads and keyboards, as Unity's and Unreal's, so a complicated menu works with a
    controller without the game writing any code for it:
    - automatic: up, down, left and right move to the nearest focusable element that way, by distance and by how
      well it lines up, across nested panels, into and out of scroll views (scrolled to as it is reached), lists,
      grids and tabs, and past hidden and disabled elements
    - per-element modes, as Unity's Selectable: automatic, horizontal or vertical only, none, or explicit, with
      wrapping at a container's edges, and focus kept inside a popup or dialog while it is open
    - explicit links in markup and from C# by element reference, never by name: `button.Navigation.Down = quit`
    - Submit and Cancel from the input actions; sliders, dropdowns and toggles changed with the stick or arrows
    - the first focused element per document and per screen, each container remembering where its focus was, and
      the focus ring shown for the controller and the keyboard, hidden once the mouse moves
    - events for focus in and out, and a navigation move a script can redirect or cancel
    - an editor overlay that draws each element's navigation arrows, as Unity's Visualize button does
- **Inspector with Odin-style attributes** (see "The Inspector and its attributes" in the architecture):
  grouping, conditions, value controls, validation, buttons and table lists, from source-generated metadata, plus
  custom drawers in C#.
  - [x] the first part: groups (foldout, box, horizontal, tabs), titles, order, indent and labels; show, hide,
    enable and disable on another field's value; read-only and hidden; range sliders, min and max, suffixes,
    multiline text, progress bars, enum buttons and larger previews; info boxes, required references and
    tooltips; described by ScriptInfo
  - [x] buttons, value-changed callbacks, input validation and value dropdowns, which run the behaviour's code in
    edit mode, on a copy of it made from the scene's values
  - [x] list and table drawers, and colour palettes: `[TableList]`, `[ListDrawerSettings]` with pages and index
    labels, and `[ColorPalette]`
  - [x] the build's check of every scene and prefab: `[Required]` and `[ValidateInput]` problems listed as the
    build's warnings, and kept in its report
  - [x] one collection field for every list, as Unity 6's: each item on a ground of its own, dragged by its grip
    into a new place while the others slide out of its way and ease into place; scripts' lists and arrays, a
    level's scenes and the Build window's lists all use it
  - [x] the analyzer: a wrong name or shape in an Inspector attribute is a compile error where it is written
    (`VOX0001` to `VOX0007`); the source generator is not needed, as ScriptInfo describes the scripts already
  - [x] custom drawers in C#: `ValueDrawer<T>` and `AttributeDrawer<TAttribute, T>`, built from `.vui` markup and
    drawn through the C# UI API, chained through a `next` element around the Inspector's own control
  - [x] drawers built in code, in `Build(root)`, with markup optional
  - [x] custom inspectors that draw a whole behaviour, as Unity's `Editor`: `BehaviourInspector<T>`, with the
    behaviour's usual fields in its `next` element
  - [x] drawers and inspectors written only in `Build`: handlers given as elements are made (`new Button("Fill",
    Fill)`, `.OnClicked`, `.OnToggled` and the rest) that set `Value` or change `Target`, saved as one step to
    undo; `Refresh` and `Bind` to keep elements in step; `NextField` for markup's `next`; `Draw` optional
- A build option to compile the scripts ahead of time (Native AOT) as well as run them on CoreCLR, which needs the
  player and Voxear.Core built that way too, and an option to ship the .NET runtime with the game (M12).
- A jobs API for fast parallel C#, Voxear's answer to Unity's job system without Burst: work split over the
  engine's worker threads on `Span`s of plain structs, with dependencies between jobs, `System.Runtime.Intrinsics`
  for SIMD, and an easy `Jobs.For(count, i => ...)` beside the advanced form. Heavy engine work stays in Rust.
- For the launcher: the first-person, third-person, top-down and 2D templates (after an input API and 2D
  rendering).
- ~~**A Side Scroller template:**~~ done (2026-12-15): `vox new --template side-scroller`, and the launcher's
  template picker, start a 2.5D project: a course of voxels (a grassy start, a pit, rock steps, ledges over a drop,
  a plank bridge and a cobbled finish) built as edits in an endless Voxel Volume with no ground of its own, a
  player of blocks on a Character Controller with its Z frozen to the play plane, run and jumped by a short
  `PlayerController` script with Move and Jump actions of its own, and a side-view Camera Rig that follows them.
  The template is a folder of the engine's (`templates/side-scroller`), copied as Infinite World's is. Manual:
  Starting a Side Scroller. Tests: a project made from it has its course, its held player, its rig and its
  scripts in its namespace; a `vox render` of one shows the player on the course.
- **More of the Voxear Manual**: each part as it is built (input, audio, physics, animation and the rest),
  written the same way: clear and short, plain words, each term explained where it first appears, an example
  before the details, and nothing that sounds generated.
- Debug tools:
  - [x] the stats overlay's frame-time graph; the Profiler's timeline view and managed allocations (GC Alloc)
  - [x] worker threads' samples in the Profiler, a lane each in the Timeline, and Tracy behind it
    (`--features tracy`: every sample a zone, each thread named, a mark at each frame)
  - [x] the frame debugger: each pass of the frame with its GPU time and images, and an image as it stood after
    its pass, at any mip, in one channel or all, with an exposure
  - [x] the ECS inspector: archetypes, entities and their components, the system schedule with timings, and a filter
    by components
  - [x] the ECS inspector's editing of plain entities' values, and chunk occupancy
  - [x] the memory profiler with snapshots and diffs: the process, Rust's heap, ECS chunks, each GPU allocation and
    the managed heap, in the Memory panel
  - [x] debug draw: lines, arrows, boxes, spheres and text, from C# and Rust, hidden behind the scene or on top
  - [x] the dev console: commands with arguments and console variables, in the game window's development tools
  - [x] the dev console through `vox`, into a running game: `vox console "line"`
  - [x] tools watching a game from `vox run` through its link (`.voxear/Game`): its profiled frames, log, console
    and RenderDoc captures; the editor's frames for tools (`profiler.frames`); `vox render --profile-out` saving a
    render's frames as JSON, in the same shape; `vox scripts build`, so a debugger can start `vox run --no-build`
  - [x] debug draw's texts in the player, as in the editor, from one shared piece
  - [x] a C# `Color` field in the Inspector: a swatch for the colour picker, set from hex or numbers in scenes
- **Saving**, built into the engine (see "Saves" in the architecture):
  - [x] `Save.Write("slot1", data)` and `Save.Read<T>("slot1")` with nothing to set up, `Save.Slots` with each
    save's time, version and summary, and slots deleted, copied and renamed
  - [x] any value: numbers, text, enums, the math types, dates, arrays, lists, sets and dictionaries, and classes,
    structs and records by their fields and properties, with shared and circular references and derived types
  - [x] Objs by their scene and place, behaviours that values point to by their Obj, assets (prefabs, sounds, and
    every asset type to come, through `IAsset`) and `Ref<T>` by GUID, and a behaviour's own fields, read back into
    it with `Save.ReadInto`
  - [x] `SaveConverter<T>` for a type saved its own way, found in the scripts by itself
  - [x] binary and JSON behind one `SaveFormat`, JSON in the editor and binary in builds, and formats of a game's
    own, found by themselves
  - [x] versions with `[SaveVersion]` and `[MigrateFrom]`, and saves from a newer version refused
  - [x] slots in the game's own save folder, each written whole and renamed into place, and checked when read
  - [x] `WriteAsync`, writing on a thread of its own while the game carries on
  - [x] `SaveFile`, for several parts in one save
  - [x] saves of the scene: `[Saved]` on a behaviour's fields, properties or whole class, Objs scenes loaded that
    were destroyed, and Objs scripts made from prefabs, made again with their parents, places and values, in
    `Save.WriteScene` and `await Save.LoadScene`, or `SceneState` as a part of a `SaveFile`
  - [x] `SavedTransform` for where a scene's Obj stands, and `Save.IsLoadingScene` for spawners
  - [x] C# components (`IComponent`) marked `[Saved]`, kept whole in a save of the scene for each Obj it can find
    again
  - [ ] a picture of the game with each save, for load menus (the file already has room for one)
  - [ ] a Saves window in the editor, to look into, change and delete the project's saves
  - Later: a store for cloud saves, with Steam's in M11.
- **C# ECS API**, the advanced path beside Behaviours (see "ECS and the Obj model" in the architecture):
  - [x] C# components as `unmanaged` structs, registered by name and layout, living in the same chunk memory as Rust
    components
  - [x] `SystemBase` systems placed in schedule stages, with queries over chunks that hand out `Span<T>` reads and
    writes with no copies, plus `With`, `Without` and `Changed` filters, and `ForEach` for the short way
  - [x] entity commands from C#: create, destroy, and add or remove components, applied at sync points
  - [x] a bridge to Objs (`obj.Add<Spin>()`, `obj.Get<Spin>()`), so Behaviours and systems can mix
  - [x] components written in scenes and prefabs, and shown in the inspector
  - [x] live component values in the Inspector while playing
  - Later: parallel jobs over chunks.
- The Animation layout, once there is animation.
- **From the first full try of the editor** (2026-11-01), the editor's own part:
  - [x] clicks and double clicks that land even when what was pressed is built again before the release
  - [x] text cut off at the edge of what hides its overflow, and resizable columns: the Entities panel's lists,
    and the Memory panel's lists and amounts table
  - [x] the Profiler: dragging along the chart goes through the frames, and the Timeline scrolls
  - [x] reference fields as Unity's: a click pings, a double click selects, and the arrow opens the picker
  - [x] Close Prefab on prefab mode's bar
  - [x] a Layout menu in place of the World and Profiling tabs, with layouts saved under names
  - [x] windows: an options button on every window with its menu (Maximize, Close, Float, panels to open, Reset
    Layout), the same on a tab's or its bar's context click, any panel can close, and a tab dropped in the middle
    of a panel floats rather than joining it
  - [x] script fields edited while playing, on the running behaviour, with its buttons and callbacks
  - [x] references rather than strings for levels and scenes: `LevelAsset` and `SceneAsset` fields, picked and
    dropped as prefabs are, and taken by `Level.LoadAsync` and `Scene.LoadAsync`; Hello's level cycle uses them
  - [x] a component field that takes an Obj with the component: an `AudioSource` field offers the Objs with an
    Audio Source
  - [x] several Inspectors, each with a padlock, opened from a window's menu (Add Inspector)
  - [x] the Scene and Game views drawn at once, each through its own camera, a floating one over the docked one
  - [x] Lit Wireframe shading in the Scene view: the lit scene with its meshes' edges over it
  - [x] several Scene views, each with its own camera, shading and Gizmos, opened from a window's menu (Add Scene
    View)
  - [x] the Scene view draws only what the game's camera draws while playing, to judge culling from outside
    (Gizmos ▸ Game Camera's Culling, on by default; a selected camera's while editing): it culls by that camera's
    frustum, draw distances, LODs, block chunks' sight and the Game view's depth pyramid (the Game view now draws
    first in the frame), with its frustum drawn in amber; `scene_view.culling` in `vox editor call`
  - [x] handles for two axes at once: move's and scale's squares between each two axes, rotate's ring around the
    view and turning freely inside the rings
  - [ ] **A gizmo API for game code** (agreed, being built). Unity splits this into Gizmos, Handles and Debug, each
    with its own shapes, and gizmos are editor-only and one pixel thin. Voxear has one set:
    - [x] one drawing API callable from anywhere (Update, systems, worker threads), `Draw`, beside today's
      `Debug.Line`, `Box`, `Sphere`, `Arrow` and `Text`: polyline, ray, cross, circle, arc, capsule, cylinder,
      cone, frustum, bezier, grid and labels; lines of any width in pixels, dimmed rather than hidden behind
      geometry, or on top when asked; durations; all lines in one draw
    - [x] `Draw.ScreenText`: lines of text down the view's top-right corner, over the Scene and Game views and a
      player's window
    - [x] `Draw.WidthInMetres`: lines as wide as something that size in the world, narrowing with distance
    - [x] solid shapes: `Draw.SolidBox`, `SolidSphere` and `Triangle`, their sides shaded apart, only their near
      side drawn, fainter than lines behind the scene
    - [ ] still to come for drawing: wire meshes
    - [x] nestable scopes instead of global state: `using (Draw.Color(Color.Red))`, `Draw.InLocalSpace(obj)`,
      `Draw.Width(3)`, `Draw.Duration(2)`, `Draw.OnTop()` and `Draw.InGame()`
    - [x] `DrawGizmos(Gizmo gizmo)` on a behaviour, one callback in place of Unity's two, with `gizmo.IsSelected`
      and `IsHovered`, while editing and while playing, in the Scene views only
    - [x] gizmos that are clickable and select their Obj; a type's gizmos hidden from the Gizmos menu; and
      `[GizmoIcon(IconName.Audio)]` giving it an icon by typed reference
    - [x] attribute handles that edit fields in the Scene view with no code, undoable: `[PositionHandle]` (local or
      world, every item of a list joined as a path), `[RadiusHandle]`, `[BoundsHandle]`, `[ArcHandle]`,
      `[DirectionHandle]` and `[SliderHandle]`
    - [ ] the same with several Objs selected, and the move, rotate and scale handles on points inside an Obj,
      such as a path's points, picked by clicking them
    - [x] for custom tools, handles that return the new value, with undo and `[OnValueChanged]` built in:
      `Target = Handles.Position(Target)` (dragged across the view, so it is also Unity's `FreeMove`),
      `Handles.Radius`, `Handles.Slider` and `Handles.Button`, in `DrawGizmos`, while editing and while playing
    - [x] `Handles.Disc` for turning, a dot dragged round a ring (15° steps with Ctrl), and
      `Handles.Position(p, arrows: true)` with a move arrow along each axis
    - [x] in development builds, drawing shows in the game; release builds leave it out unless asked to keep it
    - [ ] later: physics queries drawn with their hits, and a recorder to scrub back through what was drawn
  - [x] several Hierarchies and Project panels, opened from a window's menu (Add Hierarchy, Add Project), and a click
    on the space below the Hierarchy's rows selects nothing
  - [x] windows a game's code can open more than once: `EditorWindow`, built with Voxear UI, opened from any
    window's menu as often as wanted, each its own instance, updated while editing and while playing, and kept
    with the layout
  - [x] windows dragged out of the editor into windows of the desktop's own: Float in Its Own Window on a window's
    menu, or a tab or floating window let go past the main window's edge; its UI and a Scene or Game view's 3D
    drawn there, input routed to it, closed from its own frame, docked again by dragging its tab onto the main
    window (through the desktop's drag and drop on Wayland), and kept with the layout

**Exit:** you can build and play the Hello scene in the editor, and it looks like the concept.

## Packages: sharing code, tools and content ✅ (done)

Voxear is meant to be open: a project's own code already adds editor windows, side bar buttons, commands, drawers
and Inspector attributes. Packages carry that from one project to another, as Unity's packages do, so people can
share tools, systems, shaders, art and samples and add them to a project in a click.

Done:
- **What a package is:** a folder with a `package.toml` (name, version, description, authors, the engine versions
  it works with, and the packages it needs). It holds C# in `Scripts/`, VoxDocs pages in `Docs/`, samples in
  `Samples/<name>/`, and assets everywhere else. `vox package new` starts one.
- **Where packages come from**, written in the project's `packages.toml`, whose comments survive Voxear's edits:
  - a Git repository by URL and a tag, branch or commit, with `path` for a package inside a larger repository.
    Git does the fetching, so a developer's own credentials and SSH keys work.
  - a folder on disk, for packages being written alongside a game
  - a registry: a plain Git repository of `packages/<name>.toml` listings, for finding packages by name and
    searching. The default registry is [CookieJarTools/VoxearPackages](https://github.com/CookieJarTools/VoxearPackages).
    Projects can name more under `[registries]`, and `VOXEAR_REGISTRY` sets a machine's default.
- **Resolving and locking:**
  - Versions are semantic. Ranges are resolved together with every package's own needs, and the project wins
    when it asks for a package from somewhere else. Errors name who asked for what.
  - `packages.lock` keeps the exact commit of each package.
  - Downloads go into a cache shared by every project on the machine. With the lock and the cache in step,
    nothing needs the network.
- **Scripts:** each package's C# builds into an assembly of its own, from a project Voxear writes in
  `.voxear/Packages`, against the packages it needs. The game's scripts use them all. The package assemblies load,
  hot-reload and ship with the game's, and their behaviours, windows, side bar items, drawers and commands are
  found as the game's are.
- **Assets:** a package's assets are mounted at `Packages/<name>/`, with IDs that do not depend on where the
  cache is. Import settings for cached packages are kept in the project's `Settings/Packages`. A build ships only
  the package assets the game uses. The Project panel has a Packages section, read-only for cached packages.
- **Docs and samples:** a package's pages show beside the manual in VoxDocs, and its samples copy into
  `Samples/<Package>/<Sample>`.
- **The Package Manager window** (Window > Package Manager):
  - what the project has, with updates
  - add by Git URL, by folder, or from a registry search
  - update, remove, read a package's README and pages, and import its samples
  - before code from somewhere new is added, a dialog shows what each package holds and asks
- **From the command line:** `vox package add`, `remove`, `update`, `list`, `search`, `new`, and `publish`, which
  lists a tagged release in a clone of a registry.

Next:
- Changes made outside the editor to a folder package's files, picked up and imported again as the project's are.
- Editing a package's string tables and input actions from the editor writes into a folder package, rather than
  failing.
- Cancelling a fetch in the Package Manager, and its update check working offline without an error.

Later:
- Native plugins (Rust or C libraries a package loads into the engine, behind the same consent).
- A place to browse packages with pictures and ratings, as Unity's Asset Store.

## M4 — Input, localization, audio and physics ✅ (done)

- Input:
  - [x] actions in maps, from the project's `.inputactions` file or Voxear's own: buttons, values and vectors;
    composites such as WASD; deadzone, invert and scale processors; hold and tap interactions
  - [x] the keyboard, the mouse and gamepads (gilrs), read raw too, through `Keyboard`, `Mouse` and `Gamepad`
  - [x] control schemes switching to the device used last, and `Started`, `Performed` and `Canceled` events
  - [x] rebinding: to a control named, or the next one pressed; conflicts found; bindings saved and read back
  - [x] prompts as text per scheme and pad family, with keys as this keyboard's layout types them
  - [x] the Game view hears the keyboard and mouse while it has the focus
  - [x] key maps: the keyboard and mouse, and a gamepad, drawn with each bound control lit and its actions labelled
    round the device, coloured as assigned, hidden and unused or by the actions' categories (`[[category]]` in
    `.inputactions`, and `hidden` actions), in the editor's Input Actions window and in games as `KeymapView`
  - [x] key map labels each with a chip of the key and a line of their own that crosses no key, label or other
    line, conflicts in a box naming both actions; the mouse seen from above and the pad drawn as their shapes
  - [x] key maps zoomed with the wheel and moved by dragging in the Input Actions window
  - [x] a ready-made, themeable rebinding screen (`KeyBindingScreen`) with a Layout view, the device drawn, and a List
    view (`ControlsList`), a row an action with its keys and buttons, conflicts and Reset, as tabs or alone; built
    from `Input.Actions`, `InputAction.GetBindings`, `Input.ControlUses`, `ControlLabel`, `Conflicts`, `Categories`
    and `Rebind`, which games' own screens use too
  - [x] editing actions and bindings in the Input Actions window, with listening for a binding: an Actions view of
    maps, actions with their bindings, and properties, saved to the `.inputactions` file as it changes
  - [x] prompt glyphs per device family: keycaps, the mouse's buttons, and each pad's face buttons as Xbox,
    PlayStation and Switch pads mark and colour them, in `<Prompt>` and `PromptView`
  - [x] local multiplayer pairing: `Input.Joining`, a player for each device a button is pressed on, each reading the
    actions from their own device, `Input.Players` and `PlayerJoined`
  - [x] maps that exclude each other (`excludes`), never on together and so not conflicting; conflicts marked in key
    maps and the Actions list; a device's outline behind its keys; icons for actions; controls picked from a
    searchable list by device, as Unity's binding picker, and typed in C# as `InputControl`, `BindingPart` and
    `InputMap` rather than path strings
- Localization:
  - [x] string tables (`.strings` files) holding each key's text in every language `voxear.toml` lists, read when the
    game starts and again when one changes, and shipped with every build; in C#, `Localization.Get`, `Format` with
    `{name}` values, `Language`, `Languages` and `Changed`
  - [x] fallback chains as ICU makes them (`pt-BR`, then `pt`, then the project's own); the game starts in the system's
    language on Linux; missing keys marked `⟦key⟧` while the game is made
  - [x] asset tables: `.assettable` files naming a key's asset in each language, falling back as text does, shipped
    with every build, and `Localization.Asset`, `Sound` and `Prefab` in C#
  - [x] ICU smart strings: plurals by each language's rules (ICU4X), exact numbers, select (as for gender), and numbers
    written as the language writes them
  - [x] dates and currencies in smart strings (`{when, date}`, `{when, time}`, `{price, currency}`), with `Money` and
    `Currency` in C#
  - [x] binding through `@key` in UI markup and in an element's `Text` from a script, shown again when the language or
    the text changes
  - [x] `LocalizedString` fields, picked in the Inspector from the project's keys beside their text, saved as the key
  - [x] observable text, `Localized`, following the language, its table and its values, with `Changed`; from a
    `LocalizedString` by `Observe()`
  - [x] keys' text on elements made in code: a `LocalizedString` for a label's, button's, toggle's or foldout's
    text, `Localize(key, values)`, tooltips, placeholders and dropdown options from keys, and typed keys made
    from each table by a source generator (`Strings.Menu.Play`)
  - [x] a `LocalizedText` component: a key's text, with its values, shown in an element of its Obj's UI Panel in
    the world or Screen UI, following the language; its key picked from the tables, its element from the
    document's, in the Inspector, scene files (`[obj.localized_text]`) and C#
  - [x] CSV export, and import from a file with what it adds, changes and takes away shown first (`vox loc export` and
    `vox loc import`)
  - [x] CSV export and import from the editor: Export CSV and Import CSV under a string table in the Inspector, with
    what it adds, changes and takes away shown before Apply
  - [x] CSV import from a URL, a Google Sheet's link read as its CSV and kept with the table (`sheet`), in the
    Inspector and `vox loc import`
  - [x] pseudo-localisation from the palette, accented, a third longer and in brackets, while editing and playing
  - [x] string tables edited in the Inspector: each entry's key, its text in each language and its comment, missing
    text and text past its limit marked, entries dragged into a new order
  - [x] a Localization Tables window: every table's keys against the languages, with search, find usages, and
    renaming a key everywhere it is used
  - [x] the saved choice and Windows' languages in language detection: the language a script picks kept beside the
    saves and started in next time, and Windows' preferred UI languages
  - [x] the store's language (Steam's) in language detection, through the developer's own Steamworks library beside
    the game, loaded when it is there; Voxear ships none
  - [x] RTL mirroring: a game in a language written right to left lays its UI out that way, rows from the right,
    sides swapped and text from the right; `direction: ltr` keeps a part as it is, as key maps do
  - [x] fonts as assets (`.ttf`, `.otf`), shipped with every build, named in style sheets as
    `font-family: url("Fonts/Title.ttf")` and shown in the Inspector; per-language fonts picked on Project
    Settings' Localization tab (`[localization.fonts]`), falling back from the element's own font to the
    language's, then the languages it falls back to, Voxear's faces and the system's
- Audio:
  - [x] a Rust mixer on cpal: music and effects buses under a master volume, and voices that play, loop, pause and
    stop, with long music streamed
  - [x] 2D and 3D sources, with distance falloff and panning from the listener (the camera, or an Audio Listener)
  - [x] sound assets (WAV, OGG Vorbis, FLAC and MP3) with import settings, previewed in the Inspector, and the Audio
    Source component; a sound dragged into the scene makes an Obj playing it, and background loads decode sounds
  - [x] sound moves to the new default output device when the old one goes away
  - [x] C#: `Audio.Play(sound)` and `Audio.Play(sound, at:)`, `Sound`, `AudioSource` and the bus volumes; builds pack
    the sounds they use
  - [x] Doppler on 3D sources, from their and the listener's speed, with a Doppler Level per Audio Source
  - [x] effects, snapshots and ducking on the buses: a low-pass and a high-pass on each, `AudioSnapshot` with
    `Audio.TransitionTo`, and the music ducked under loud effects
  - [x] Steam Audio 4.8.1, loaded when it is there: HRTF for headphones on 3D sources, `Audio.Headphones` and
    `[audio] headphones`, and player builds that take the library and its licence with them
  - [x] Steam Audio occlusion and transmission: raycast or volumetric per Audio Source, through the level's still
    colliders, each with an acoustic material, in the Inspector, scene files and C#
  - [x] reverb as the listener's room rings, from Steam Audio's reflections off the same walls, with `Audio.Reverb`
    and `[audio] reverb`
  - [x] Steam Audio pathing: Bake Sound Paths in the editor stands probes on the level's floors and bakes the paths
    between them into a `.paths` file beside the level, which builds pack with it; an Audio Source with Pathing on
    is heard round the walls along them, from the doorway's side, in the Inspector, scene files and C#
  - [x] Steam Audio convolution reflections: the room's own echoes, worked out from the listener and played through
    the HRTF with headphones on, with `Audio.ReverbMode` and `[audio] reverb_mode`; parametric stays the default and
    the fallback. Ray-traced audio is done, in M5.
  - [x] the audio debugger: each Audio Source a speaker in the Scene view, lit while it plays, and the selected one's
    min and max distances as rings
  - [x] a list of the voices playing, with their buses and volumes: the editor's Audio panel
- Physics:
  - [x] Jolt 5.6 vendored and built behind Voxear's own C shim: shapes, static, kinematic and dynamic bodies,
    raycasts and overlaps, contacts, joints and a character controller
  - [x] Collider (box, sphere, capsule, trigger), Rigidbody and Character Controller components, in scene files and
    prefabs, in the Inspector under Add Component's Physics folder, and outlined in the Scene view
  - [x] bodies kept in step with their Objs as the game plays, stepped after `FixedUpdate`; contacts and trigger
    crossings that last through sleep, and characters that triggers notice
  - [x] C#: `Collider`, `Rigidbody` (velocities, forces, torques, explosions, sleep) and `CharacterController`
    (`Move`, `SimpleMove`, grounded), `Physics.Raycast`, `Linecast`, `OverlapSphere` and gravity, and
    `OnCollisionEnter`/`Exit` and `OnTriggerEnter`/`Exit` straight after each step
  - [x] joints as components: fixed, hinge, ball and distance, held to another Rigidbody or the world, with limits,
    in scene files, the Inspector, the Scene view and C#
  - [x] layers: 32, named in the Inspector as Unity's Tags and Layers, with a Collision Matrix that keeps 3D and 2D
    bodies and characters apart; rays and overlaps take a layer mask; `LayerMask` and `IgnoreLayerCollision` in C#
  - [x] mesh and convex colliders from models: a Mesh collider takes its Obj's mesh's triangles, or their convex
    hull, read once from the model (or the built content) when first needed, outlined in the Scene view
  - [x] 2D physics on Box2D v3 (through `boxdd-sys`): Collider 2D (box, circle, capsule, trigger) and Rigidbody 2D
    in scenes, prefabs, the Inspector and the Scene view, and `Collider2D`, `Rigidbody2D`, `Physics2D` and the
    `On…2D` messages in C#
  - [x] Objs put inside others while the game runs (`voxear_engine::set_parent`): setting `Obj.Parent`, or
    `Obj.SetParent(parent, keepWorldPlace)`, keeps the Obj where it is in the world or in its own place, and is
    refused inside itself, into another dimension, or for an Obj a scene loaded, into another scene. Physics, the
    smoothing between ticks, dimensions, saves of the scene, the play-mode Hierarchy and networked parents follow;
    `vox editor call obj.parent`. A Character Controller inside a moving deck stands on it where it is that step.
    A kinematic Rigidbody moves at its Obj's speed each step and stops with it; a teleport gives it none
  - [x] held axes for a 2.5D game (2026-12-15): Freeze position and Freeze rotation, X, Y and Z ticked each on its
    own, on Rigidbody and Character Controller, in the Inspector, scene files, `field.set` and C# (`Freeze` flags,
    `Freeze.Plane`). A body's held axes are Jolt's allowed degrees of freedom, so the solver itself keeps its speed and
    steps along them at nothing and nothing jitters; a character's held position is kept through each move, and a
    script's turn of its Obj about a held axis taken back. An endless Voxel Volume's Pieces In Plane
    (`VoxelFelling.InPlane`) holds its felled trees and fallen pieces to the plane through where each came loose.
    Tested with a crate hit slantwise and spun about every axis, a character shoved toward the camera along a
    slanted wall, and a tree felled in the plane
- **Built-in vehicle physics**, on Jolt's vehicle constraints:
  - [x] wheeled vehicles (cars, trucks, motorbikes) with suspension, engine and gearbox, and differentials: a
    `Vehicle` beside a Rigidbody, driven on the `Wheel`s of its child Objs, whose Objs physics turns and drops
  - [x] tracked vehicles (tanks), turning on the spot
  - [x] the easy path: a ready-to-drive Car from the Hierarchy's + and the palette, and `Throttle`, `Steering`,
    `Brake`, `Handbrake`, `Speed`, `Rpm` and `Gear` in C#; in the Inspector, scene files and the Scene view
  - [x] the advanced path, first part: a gearbox of so many gears from first's ratio to top's, anti-roll bars across
    each axle, and each tyre's grip forwards and sideways, in the Inspector, scene files and C#
  - [x] tyre friction curves, forwards by slip ratio and sideways by slip angle, and the engine's torque curve by
    its revs, starting as Jolt's own, in the Inspector's curve fields, scene files and C#
  - [x] input bindings for driving: a Driving map in Voxear's own actions (Throttle, Brake, Steer, Handbrake,
    Look, Exit) that turns Player off, and `Vehicle.DriveWithInput()`
  - [x] a debug view of wheel contacts, slip and suspension, drawn while playing for a Vehicle's Debug view, the
    Gizmos menu's Vehicle Debug, `ShowDebug` and `Physics.DebugVehicles`; each Wheel's contact point and normal,
    compression, slip, slip angle and spin read by scripts
- **A step that looks only at colliders that changed (2026-12-06).** In a level of about 8,700 still colliders
  (CubeGame's Greywater Basin: furniture and loot), each fixed step read every collider's place, layer and shape,
  walking up its parents, before the solver ran: 7.6 ms of the step's 8.1, and five steps a frame once frames were
  slow, about 50 ms. The world marks each chunk of Objs with the tick it was last written at, so a step now looks
  again only at colliders whose own components were written, those under an Obj that moved, was switched or was
  given another parent, those with a Rigidbody, and those still without a body; the first step looks at all.
  Measured headless over 900 frames there: the sync 7.6 → 0.45 ms, the step 8.1 → 0.84 ms, half the frames under
  31 ms against 47. The profiler shows the step's parts: Sync (Colliders, Terrains, Plants, Characters, Voxel Bodies,
  Block Bodies), Solver and Write Back, and Floating and Splashes for water. Tests: a collider under a moved
  grandparent, one given another parent, one whose Obj above is switched off and on, and colliders added, taken away
  and being destroyed between steps.

## M5 — Lighting ✅ (done)

Done:
- **Per-meshlet culling**, with mesh shaders where the GPU has them and a compute path everywhere else. Both draw
  the same image as whole LODs, to the pixel.
  - Each LOD is cut into meshlets of 64 vertices and 124 triangles, with a bounding sphere and a normal cone. They
    are stored in the cooked format.
  - Meshlets are tested against the frustum in every list (each shadow cascade, virtual shadow level and lamp
    against its own) and against their normal cones, seen from the camera or the light. The late list also tests
    the depth pyramid.
  - Neighbouring surviving meshlets draw as one range. The work list is flattened, so no GPU threads sit idle on
    small LODs, and stats are counted in GPU memory.
  - Counters for meshlets tested, culled and drawn appear in `vox render` and the stats overlay. A Meshlets debug
    view (F6) colours them.
  - `--no-mesh-shaders` and `--no-meshlet-culling` are there to compare.
  - On an RTX 3070, mesh shaders take Stress at 1440p from 1.57 to 1.46 ms. With every sphere at full detail, 30% of
    the view's meshlets face away and are culled.
- Two-sided materials skip cone culling and draw from lists of their own (Two-sided materials, in M7).
- Shadows cull back faces, meshlets by cone and triangles by facing, for the sun's cascades and virtual shadow pages
  and the lamps' atlas and pages. Two-sided casters go in lists of their own beside each, their meshlets culled but
  for their cones and drawn without culling backs, so they cast from either side. Sponza at 1440p, shadows drawn
  each frame: the sun's cascades 0.26 → 0.15 ms, the lamps' atlas 0.27 → 0.23 ms; lamp pages unchanged.
- **Ambient occlusion (GTAO)**, as Jimenez et al. and Intel's XeGTAO work it out, from depth drawn before shading.
  - The two-phase culling's passes draw depth first, then shade each pixel once.
  - Ambient occlusion takes only the sky's light away, with specular occlusion for reflections; the sun and lamps
    are untouched. Specular occlusion darkens only the part of a reflection that comes from the probes: a traced
    or screen-space reflection already stops at what is in its way.
  - At half resolution by default: each frame searches one pixel of each 2x2, and the temporal pass, at full
    resolution, fills in the rest from what lies on the same surface.
  - Settings in `[post.ambient_occlusion]`: radius, strength, a tint for stylised looks, quality, and
    `full_resolution`.
  - An AO debug view (F7, or `--debug-view ao`).
  - On an RTX 3070 at 1440p it costs about 0.35 ms (Stress), and full resolution about three times that.
- **Specular anti-aliasing** (Kaplanyan and Tokuyoshi): a shiny surface is drawn rougher where its normal turns a
  lot from one pixel to the next, as over a normal map's fine bumps, so its highlights and reflections do not
  sparkle as the camera moves. `specular_smoothing` in `[post.anti_aliasing]`, 0.5 by default, is Shimmer
  reduction in the Lighting panel. The depth passes write the same roughness, so reflections fade there too.
- **Post-processing settings in the editor and in C#:**
  - **The Lighting page** has every `[post]` setting: Exposure gains night, Meter from and Meter to; Colour gains
    lift, gamma and gain (three numbers a row), the lookup table (a picker of the project's pictures) and how
    much of it shows, and the vignette's softness and roundness; Fog its colour, unset to the horizon's; Shading
    ambient occlusion's tint, quality and full resolution, contact shadows' length, thickness and steps, and
    reflections' distance, thickness, roughness and steps; Lens the largest blur; and a **Quality** tab for
    anti-aliasing, render scale, sharpening and TAA's history and jitter. 84 settings in all.
  - **Undo:** every change from the page, a lighting asset's Inspector or a look pack's is a step
    (`history::Edit::File`, the file's text before and after), which Ctrl+Z writes back and lights again.
  - **Post Volumes:** their settings in the Inspector under **Settings**, the page's tabs and rows in a volume's
    mode (`LightingFields::for_volume`, `volume_panel`): each row empty where the volume leaves the setting to
    the level, colours typed as numbers. A Post Volume is part of an Obj's undo state, as other components are.
  - **C#:** `Post`, laid over the level's settings as a world resource (`ScriptPost`), before post volumes,
    kept through level changes until `Post.Reset()`. The easy way, `Post.UsePreset(PostPreset)`, the three
    presets and every look's post-processing; the full way, `Post.Change(post => ...)` over `PostSettings`'
    typed sections (`BloomSettings`, `AntiAliasingSettings` and the rest, with `AmbientOcclusionQuality`,
    `AntiAliasingMode` and `Tonemapper`, and the lookup table as a `Texture`), laying only what the change sets
    differently; `Post.Current`, `Set`, `IsChanged`, and `PostSettings.ToJson`/`FromJson` for an options file.
    One native call (`post_call`), JSON both ways; the script API is version 87.
  - Tests: script settings over the level's, presets and looks over them, and typos refused; the engine's
    answers to `Post`; volume overrides written and pruned; managed tests of JSON both ways and of changes
    made only of what changed; a C# system changing settings, checked against the engine, whose
    `new PostSettings()` is checked against the Voxear Look setting by setting; an editor test typing render
    scale and lift on their tabs, undoing and redoing them, and setting a Post Volume's bloom in the Inspector
    and undoing it.
- **HDR display output:** HDR10 (`HDR10_ST2084`, 10 bits) and scRGB (`EXTENDED_SRGB_LINEAR`, half floats)
  swapchains where the display and its driver offer them (`VK_EXT_swapchain_colorspace`), the mastering
  display's brightness told through `VK_EXT_hdr_metadata`, and SDR where neither is offered
  (`voxear_rhi::choose_format`, `HdrChoice`, `Encoding`).
  - With any output in HDR, the views and the UI draw into a display image of half floats (linear BT.709, 1
    at paper white) and an **Encode** pass fits it to each window: PQ over BT.2020 with a code value of noise,
    scRGB's 80 nits, or sRGB with dithering for an SDR window beside it. The pipelines are made again when
    that changes. Without HDR nothing changes and nothing is added.
  - Tonemapping that targets the display: the tonemapper and grade are as in SDR up to paper white, then each
    pixel is lifted by how much brighter than paper white it was exposed, towards the display's peak
    (`display::highlight_gain`, `highlightGain` in Composite); Finish sharpens within the same range.
  - **Settings:** paper white (200 nits) and peak (1000 nits), `Renderer::set_display` and `display`; for
    games, `Screen.Hdr` (`HdrMode` Off, On, Hdr10, ScRgb), `HdrOutput`, `HdrAvailable`, `PaperWhite`,
    `PeakBrightness` and `SetHdr` (native call `screen_hdr`), which the player's window makes so after the
    frame; `VOXEAR_HDR=on` to try a display.
  - Tests: the format choice and fallback; PQ against ST 2084's table, the BT.2020 matrix, the roll-off and each
    encoding's paper white; on the GPU, offscreen images as an HDR10 and an scRGB window's would be: midtones at
    paper white's brightness as SDR shows them, a bright glow at 905 nits against the roll-off's 901 under a
    1000-nit peak, and an SDR image beside an HDR one as SDR alone. Not tried on an HDR display: this machine's
    display offers none.
- **HDR pictures:** `.exr` and `.hdr` files are pictures (`image`'s OpenEXR and Radiance readers), read as light,
  never sRGB (`read_hdr`): uploaded as half floats with mips the GPU makes, and cooked to BC6H (unsigned,
  `TextureFormat::Bc6h`) with mips averaged in linear light, or to half floats (`Rgba16f`) when not compressed.
  Voxear's own BC6H encoder: mode 11, one colour line per block along its principal axis in half floats'
  bits, endpoints refined by least squares. Any material map takes one; a glow map shines past white, and a sky can be one. Tests:
  half floats both ways, BC6H blocks within a few percent over nine stops, float mips, both files cooked, and on
  the GPU a BC6H glow map shown as the same picture in half floats is.
  - **Skies from pictures:** a gradient sky's `picture` (by ID) and `picture_turn`: an equirectangular panorama
    drawn in place of its colours (`pictureSky` in `sky.slang`, `GpuLighting::sky_picture`), its light, averaged
    over its sky, horizon and ground by solid angle (`picture_sky_light`, from a small copy, decoded from BC6H
    in a build), lighting the scene in the colours' place. Picture and Picture turn on the Lighting page's Sky
    tab. Tests: a picture's light; the file written and read; on the GPU, the sky drawn from its picture as it
    is turned, past white.
  - Reflections of the picture itself (`skyPictureSeen` in `reflection_probes.slang`): traced and screen-space
    reflections' misses and reflection probes' captures read it from the mip whose texels are as wide as the
    surface's spread, its rows kept from wrapping at the top and bottom. The GI's rays that miss take it too
    (`ddgiSky`), a radian blurred, so a bright side of the sky lights the sides that face it. GPU test: a probe under
    a picture red above the horizon and blue below captures red above and blue below.
- **Upscalers beside Voxear's own:** `[post.anti_aliasing] upscaler` (`Upscaler`: `voxear`, `fsr`, `dlss`, `xess`)
  and `quality` (`UpscaleQuality`: native 1, quality 1/1.5, balanced 1/1.7, performance 1/2, ultra performance 1/3
  of each side) in place of `render_scale`. One that cannot run here is Voxear's in its place
  (`Renderer::upscalers` says which and why), greyed out on the Lighting page's Quality tab with why (dropdowns
  can grey out options now, `set_unavailable_options`), in C# (`AntiAliasingSettings.Upscaler`, `.Quality`), and
  for tools through `lighting.get` and `lighting.set` (also new: any setting of the open scene's lighting, as a
  step to undo), and `vox render --upscaler --quality`.
  - **AMD FSR 3.1**, from AMD's FidelityFX SDK 2.4 (upscaler 3.1.6), MIT: the shaders vendored in
    `voxear_render/fsr3/amd` with AMD's licence, every file on its MIT list. AMD ships the host library and its
    compiled shaders for Windows alone, so `build.rs` compiles the eight passes Voxear uses to SPIR-V with slangc
    (HDR colour, motion at the drawn size, reverse-Z), each resource kind given bindings of its own, and turns
    slangc's reflection into the table the host binds by name (`FSR3_PASSES`): Voxear's permutation table, one
    entry a pass. Two loop variables renamed for slangc's older HLSL scoping; nothing else changed.
  - The host is Voxear's (`fsr3`): the passes recorded in one frame-graph pass with descriptor sets of their own,
    FSR's images the view's, kept in the general layout, constants as AMD's host code works them out. Motion
    (`-1` scale: Voxear's is now less then), jitter in drawn pixels, exposure as a 1×1 picture, and a reactive
    mask from AMD's auto-reactive pass over the scene before and after smoke, particles and the view under water.
    The result is copied into TAA's history for reflections. Needs storage images read and written without a
    format, which the device turns on where it can.
  - **NVIDIA DLSS and Intel XeSS** are choices, greyed out: DLSS's licence lets its SDK ship only inside a finished
    application, never an open engine repo, asks for NVIDIA's marks in the credits and notice to NVIDIA before a
    commercial release, and lets NVIDIA update it over the air; the user chose not to take it up for now. XeSS has
    no Linux build.
  - On an RTX 3070 at 1440p in Sponza, Performance mode, the least of 70 frames: Voxear's upscale 0.31 ms, FSR 0.93
    ms and its copy into the history 0.11 ms. Close up, FSR keeps brick courses, thin rods and ivy outlines much
    crisper than Voxear's from the same half-size scene, near the full-size picture; sparks stay distinct where
    Voxear's smear, though each is a coarser square.
  - Tests: every pass compiled, its bindings in their ranges, SPD's setup and the Lanczos table as AMD's host has
    them; on the GPU, FSR from half size 0.23 a channel from the full picture on average and holding still, sparks
    shown neither lost nor smeared, and which upscalers say they run.
  - Later: FSR's own sharpening (RCAS) and transparency-and-composition mask, DLSS from a library the user
    supplies, XeSS on Windows.
- **Area and tube lights:** rectangle and disc lights shaded by linearly transformed cosines (Heitz et al. 2016,
  tables fitted to GGX ahead of time), and tube lights by Karis's representative point. In scenes, the
  Hierarchy's + menu, the Inspector and the Scene view, which shows each one's shape and reach.
- **IES profiles and light cookies:** `.ies` files (LM-63, 1986 to 2002) as assets a point or spot light takes,
  baked over the sphere; and pictures as cookies, over a spot light's cone or tiled over the world from the sun.
  Both are fields on the Light in the Inspector, and scenes save them.
- **The atmosphere:** `[sky] mode = "atmosphere"`, a physically based sky as Hillaire models it (2020), with
  transmittance, multiple scattering, the sky view and aerial perspective drawn as tables, so the sky reddens at
  sunset, lights the scene from its own colours and hazes what lies far off. About 0.06 ms a frame.
- **Shadows from point, spot, area and tube lights:** a light's `shadows` (Shadows in the Inspector, on by
  default; `shadows = false` turns them off) draws what is in its reach into views of a 4096×3072 atlas of its own, 512 texels each: a spot light one
  along its cone, any other six, a cube's faces, each a little wider so the filter stays inside it at the rim. The
  eight nearest the camera cast shadows in a frame, each in a slot of six views it keeps from frame to frame; each has a list of its own that the
  culling fills by its reach and draws into each of its views, on every culling path. Without depth clamping, so
  a flame or bulb round a light, nearer than its near plane, is clipped rather than shutting it in. Shading, glass,
  the fog's light shafts, reflections and the GI's rays all read them, with nine taps of 2×2 PCF and a normal
  offset. In Sponza's demo, its five candles, the Cold Lamp and the Neon Tube cost about 0.16 ms on an RTX 3070.
  GPU test: a point, spot, rectangle and tube light each shade the floor behind a box with a flame round it, on
  every culling path.
- **The C# `Light` API:** `Obj.Light` and `Obj.AddLight(kind)`, with its kind, colour (sRGB, kept linear),
  temperature, intensity, range, spot angles, shadows, shape and softness.
- **Kept local shadows** (`shadow_cache`): each view keeps a second atlas, laid out as the first, of what stands
  still in each shadowed light's reach: Objs that have stood just so for 16 frames (`INSTANCE_STILL`; not a Foliage's
  plants, skinned instances, materials that move their vertices, or LODs that follow the camera), and worlds of
  blocks' chunks, which now cast lamps' shadows too, their faces turned towards the lamp, leaves at rest. A light
  draws its kept views only when it takes its slot, stops after moving, or what stands still in its reach changes: an
  Obj stops, starts, comes or goes, a chunk's blocks change, a material is written. A cull lists only what stands
  still for those lights, then only what moves for every kept light; a light with something moving in reach has its
  kept views copied into the atlas and what moves drawn over them, and shading reads the copy or the kept views by
  the list's count (`localShadowKept`). A light that moves draws its whole shadow each frame. On by default
  (`ViewOptions::local_shadow_cache`; `vox render --no-shadow-cache` to compare). On an RTX 3070, the least of 60
  frames: eight lamps over 64 block pillars 0.165 to 0.014 ms; eight lamps in a hall of 400 Objs, one ball moving
  by a lamp, 0.132 to 0.058 ms; Sponza's demo at 1440p 0.258 to 0.138 ms, the same picture, its trees' leaves and
  meadow, which sway in the wind, still drawn each frame. The frame graph now waits on every way a pass uses a buffer. Unit tests for the
  slots; GPU tests: the same picture kept or not, on every culling path, with nothing drawn once all stands still;
  a box moved, gone and the light moved, as drawn whole; a torch's shadow of a pillar gone when the pillar is dug.
- **Soft shadows from area lights:** a rectangle, disc or tube light's shadow softens as wide as the light,
  percentage-closer as the sun's: a blocker search within the light's sight of the point, then a filter as wide as
  the light seen past the blockers (the average of a shape's half sizes), 12 and 16 taps turned each frame, up to 24
  texels. Soft shadows on the light, on by default: the Inspector, `soft_shadows` in scenes, `Light.SoftShadows`.
  The GI's rays, the fog, particles and smoke read the hard shadow. Eight overlapping 1 m panels over a hall of 400
  Objs at 640×360 take the opaque pass from 0.21 to 0.31 ms. GPU test: a wall's shadow from a 1 m panel is
  wider far from the wall than by its foot, wider than a 10 cm panel's, and than with Soft shadows off.
- **Lamps' shadows of terrains:** a lamp takes the terrain's patches within its reach, as fine as its distance from
  them says and slid onto coarser grids by it, so the shadow it keeps is the same wherever the camera is; drawn into
  its kept views, or each frame for a lamp that keeps none. A terrain sculpted, dug or moved draws every lamp's kept
  views again. GPU test: a lamp by a ridge leaves the ground behind it dark, kept or not, until the ridge is
  flattened.
- **A light's own size in its shadow:** a point or spot light's Radius (0 by default) softens its shadow as a small
  ball of light's; and the soft edge takes a light's shape (`localLightAcross`): a tube's along its length and its
  radius across it, a rectangle's width and height, laid over the shadow view at the point, so a tube's shadow
  softens along it and stays sharp across. The Inspector, `radius` in scenes and `Light.Radius`. GPU tests: a bulb
  half a metre round softens a wall's shadow, most far from the wall; a 2 m tube's edge is twice as soft where its
  length runs across it as along it.
- **Virtual shadow maps for the sun** (`vsm`, `shaders/virtual_shadows.slang`): the default, cascades kept as a
  setting (`[sun] shadows = "cascades"`, Shadow maps on the Lighting page's Sun tab, `vox render --sun-shadows`).
  Ten clipmap levels round the camera, 64×64 pages of 128 texels each, 2 mm a texel at the finest and about 4 km
  either way at the coarsest. The pyramid's third level asks each frame for the page of the level whose texels are
  no wider than a pixel, and two coarser; the CPU reads that when the frame in flight comes round, gives pages slots
  of a 4608² pool (8 texels of border each, which every tap of a filter reads), keeps a few coarse pages round the
  camera for the fog and the GI, and draws up to 96 a frame, new ones first. A page keeps what stands still until
  something in it comes, goes, stops or starts moving, a chunk or terrain changes, a material is written or the sun
  turns 0.05°; what moves is drawn each frame over a copy of each page it stands in, in a moving pool of 256 slots. A
  caster under two texels of a level changes nothing there. Drawn four levels at a time through the cascades' lists, each page with
  its own projection, task shaders culling meshlets per page; terrains and worlds of blocks picked per level. Wind is
  left out of pages. Shading reads the page table once a filter and every tap from that page's slot. RTX 3070,
  1440p, the least of 3 runs of 120 frames each, sun shadows then the opaque passes: Hello 0.053 and 0.96 ms with
  cascades, 0.043 and 1.05 virtual; Sponza 0.302 and 5.53, 0.019 and 5.59. A GrownPlants copy, loaded, its character
  idling: the whole frame 10.35 ms with cascades (3.0 of it the sun's shadows, blocks mostly), 7.85 virtual, the
  character drawn over its pages' copies for 0.07 ms; a frame that draws pages again, as a chunk's blocks change,
  about 3 ms more. A coarser ring's chunks changing as the world brings in detail leave the sun's pages as they are. GPU tests: the cascades'
  shadow as sharp or sharper; a box 600 m off shadowed through a long lens, where cascades reach nothing; pages kept
  while nothing moves, drawn again where a box moves and the picture then as a fresh view's. Unit tests for pages,
  slots, turning and the camera moving.
- **Virtual shadow maps for lamps** (`lamp_vsm`): the default, the atlas kept as a setting (`[lamps] shadows =
  "atlas"`, Shadow maps on the Lighting page's Lamps tab, `vox render --lamp-shadows`). Each view of a lamp is 4096
  texels across, eight times the atlas's tile, in six levels of 128-texel pages. The pyramid's third level asks for
  the page of the level whose texels are no wider than a pixel, but no coarser than the atlas's, and two coarser; the
  CPU gives pages slots of a 4608² pool, keeps every view's coarsest page, and draws up to 64 a frame. Pages keep what
  stands still while the lamp does, going stale under a change by the box it covers in each view; what moves is drawn
  each frame into the atlas, and shading takes the darker of the two. A lamp that came on or moves is drawn whole into
  the atlas until it stands still and its coarsest pages are drawn. Page tables, the sun's too, are copied into GPU
  memory each frame for shading to read. RTX 3070, Sponza's seven lamps at 1440p, the least of 3 runs of 120 frames:
  the lamps' shadow passes 0.128 ms with the atlas, 0.101 with pages (0.05 a frame once all is kept, 0.055 more on a
  frame drawing pages), but shading 0.73 ms more in the opaque pass and 0.27 in reflections: 0.2 ms of it the finer
  pages, the rest the page table's lookups and projections per lamp and pixel. GPU tests: a wall's edge from a lamp
  takes 2 pixels from its pages near the camera against 14 from the atlas, in all three culling paths; pages kept
  while nothing moves, the box drawn over them the frame it moves, and both pictures as the atlas drawn whole. Unit
  tests for the page table, the coarsest pages, pages asked for, a change under a page and a lamp moving.
- **Volumetric fog:** `[post.fog] volumetric = true` lights the height fog near the camera as a 128×72×64 froxel
  volume: the sun through its shadow cascades, so shafts show between shadows, every clustered light, and the
  sky, with Henyey-Greenstein scattering. Each froxel is sampled at a jittered depth and blended with last frame's
  volume, then integrated from the camera out; beyond `volumetric_distance` the plain height fog carries on. About
  0.17 ms on an RTX 3070, whatever the screen's size. A GPU test checks the fog is dark in shadow and glows round
  a lamp in its colour. The height fog's density at either end of a ray is worked out as a power of e, so a camera
  high over a fog that thins fast, about 1.5 km up in a dusty look, no longer sees the whole picture turn one flat
  dark colour (its density there was too small for a float, the rise to the ground too large, and nothing times
  infinity is not a number); TAA keeps nothing that is not a number. GPU test: a camera climbing through cube clouds
  in dusty fog.
- **Soft shadows and contact shadows:** the sun's shadows are percentage-closer soft shadows (PCSS), with a
  Shadow softness on the light, the sun's width in degrees (0.5 by default, 0 for hard edges): a blocker search,
  then a filter as wide as the blocker is far above, so shadows stay sharp where things touch. Screen-space contact
  shadows march a short way towards the sun from each pixel, for the small shadows the shadow map cannot hold,
  even beyond its 80 metres. On Stress at 1440p, PCSS adds about 0.11 ms and contact shadows 0.23 ms.
- **Colour grading lookup tables:** `[post.grading] lut` names a strip of N×N squares (1024×32 or 256×16, as
  Unreal lays them out), uploaded as it is and applied last, in sRGB, by `lut_contribution`. `vox lut neutral`
  writes the table to grade in an image editor.
- **Local post volumes:** a Post Volume component (global, box or sphere) with its own `[post]` overrides, a blend
  distance, a weight and a priority. Where the camera is, each volume's settings blend in, lowest priority first:
  numbers and colours smoothly, switches and choices past half. In scenes, the Inspector, the Hierarchy's +
  menu and the Scene view, which draws its shape and how far it blends.
- **Voxear's temporal upscaler:** `[post.anti_aliasing] render_scale`, as Unreal's screen percentage. The scene
  is drawn smaller, then TAA builds each output pixel from the drawn pixels round it, weighted by where their
  jittered samples fell, and from its clamped history; the jitter sequence lengthens as the scale drops, so the
  samples cover every output pixel. Depth of field and motion blur now run before TAA, as in Unreal, at the drawn
  size. On Hello at 1440p a frame takes 1.42 ms at 0.67 and 1.20 ms at 0.5, against 2.29 ms at full size.
  `vox render --render-scale` compares them.
  - **Sharper below full size (2026-12-19).** The upscale's weights spread over drawn pixels, so at three fifths
    each output pixel blurred over more than one and a half of its own: the zombie ruins at `balanced` looked soft
    beside FSR at the same size. Now they spread over output pixels, while how much of the new frame is taken still
    goes by the nearest drawn sample. A fine chequered wall at three fifths: sharpness 32.8 → 34.9 against 37.2 at
    full size, and 8.1 → 5.1 apart from it on average. GPU test in `upscalers.rs`.
  - **No ghost where something moved off (2026-12-19).** Something moving on its own, as a damage number rising
    over a wall, left a grey copy of itself behind for half a second: the wall it uncovered kept the number's history
    within the wide box a still picture gets. TAA now marks in its history's alpha where a pixel moved on its own,
    fading over ten frames or so; a marked pixel that has stopped moving takes a narrow box and keeps less history
    until the mark fades. Leaves swaying on their own still move, and are not taken for it. A cube rising over a
    chequered wall: what it leaves behind 11.2 → 0.8 at full size (0.3 elsewhere). GPU test in `upscalers.rs`.
- **Real-time voxel GI, first version:** `[post.global_illumination]`. A clipmap of three nested 64³ voxel grids
  round the camera, each with twice the last's voxel size, in two images used in turn. Each frame, after the
  opaque passes, compute passes shift last frame's voxels to the new origins and fade them, mark voxels where the
  sun's shadow cascades see surfaces, and write the lit colour of every other pixel into its voxel. Shading traces
  five 60° cones through last frame's voxels for bounced light and the sky's light where it is open, in place of
  the flat sky ambient. Light bounces again frame to frame. About 0.75 ms at 1440p on an RTX 3070; off by
  default. GPU test: a sunlit red wall reddens the floor before it, and the floor behind it is darker.
- **GI's radiance cache:** a 48³ grid of probes, two voxels apart, each holding the light reaching it as an
  average colour, how open its voxel is, and the direction the light grows brighter in (L1). A compute pass traces
  twelve cones from an eighth of the probes each frame, and from any the grid has just moved over, blending with
  their last value. Shading reads the eight probes round each pixel, weighted towards those it faces and away from
  those inside walls, falling back to the plain sky beyond the grid. GI went from about 0.95 ms to 0.28 ms at 1440p.
- **Reflections:** every surface reflects the sky (or the atmosphere) in its mirror direction, blurring into the
  ambient light as it roughens, rather than the ambient light alone. Screen-space reflections, at half
  resolution: each pixel's mirror ray marched through the depth buffer, crossings refined by halving, the colour
  taken from last frame's TAA picture where that point was. On in the Voxear Look; needs TAA. About 0.16 ms at
  1440p. GPU test: a polished floor mirrors the cube on it.
  - A rough surface's reflection of the sky and the clouds is gathered over its spread (`reflectedSky`: sixteen
    directions in a spiral, weighted as a bell curve, past a spread of half a texel of the clouds' panorama), so wet
    ground shows the clouds as a soft sheen, not their sharp outlines; mirrors and water still read one direction.
- **Stylised shading:** a sun's shadow tint, a colour added where the sun does not reach (in shadow and on sides
  turned from it), lit by the sun's own colour; and foliage materials, lit with wrap lighting, light through the
  leaf against the sun (its shadow read from the leaf's sunlit side), and a rim of the sun's colour. Bloom takes a
  tint. GPU tests: a tinted shadow, a leaf lit from behind, a gold glow.
- **Lighting looks, as presets:** `[post] look = "soft_overcast"` or `"storybook"` sets the sky, the sun's colour,
  strength, softness and shadow tint, and the post-processing together; the scene's own `[sky]`, its light's own
  settings and any `[post]` setting win over the look's, and a sky from the look is left out of saves.
  - **Soft Overcast:** the sky the main light, a weak warm sun with soft shadows, light shafts in thin blue mist,
    bounced light, auto exposure in a narrow range, AgX with saturation 0.9, a teal-and-warm grade, low wide bloom.
  - **Storybook:** a warm, strong sun pushed toward yellow-green against a teal sky, shadows tinted warm purple,
    teal fog in layers, tinted ambient occlusion, gold-tinted bloom, saturation 1.15, shadows lifted toward teal
    and highlights toward gold.
  - **Their leftovers:** a dappled **canopy** cookie, made once on the CPU as a tiling picture from whole-number
    hashes (`canopy`): green light through the leaves, clusters of gaps the sun falls through as soft round
    flecks. A look's or lighting file's `[sun] canopy`, the metres it repeats over, gives it to the sun where the
    light has no cookie of its own (`SunLook::canopy`); Storybook and Dark Forest have one, and the Lighting
    page's Sun tab a row. **Depth of field on the near foreground:** `[post.depth_of_field] far = false` blurs only
    what is nearer than the focus (`dofFar`), which Storybook uses at 2 m. **Probes:** both looks light with the
    ray-traced GI probes, on since they came. Tests: the canopy tiles and is the same each time; the looks' settings;
    GPU pictures of a floor dappled under a canopy against an even one in the open, and of a far edge kept sharp
    while a near block blurs.
- **GI v2:** the meshes near the camera drawn into the voxels each frame, flat along each axis, as colour,
  normal and glow, and each voxel lit as its surface is (the sun through its shadow map, lamps, its glow, and last
  frame's bounce), so walls behind the camera bounce their own colour. Coarser grids are made from finer ones,
  keeping how much they block along each axis, so floors do not swallow light passing above them. Probes are ambient
  cubes traced with 32 cones, skipping those behind walls; reflections trace a cone through the voxels; mist is lit
  by the probes, and under the atmosphere takes its horizon's light. About 0.75 ms at 1440p. GPU tests: a wall the
  camera cannot see reddens the floor; torchlight bounces.
- **GI without pops:** probes refreshed in a scrambled order, so light changes evenly rather than in waves; every
  probe traced for the first frames, and exposure snapped meanwhile, so a level opens settled; a coarse cascade of
  probes four times as far apart past the fine one, so far walls and mist do not change over as the camera walks;
  voxels keep which way their light faces, so thin walls do not glow on their shaded side; exposure eases towards
  its target. About 1.1 ms at 1440p.
- **Auto exposure as cameras do it:** a 64-bin histogram of the picture's brightness, centre-weighted, averaged
  between its 70th and 95th percentiles, so sunlit parts are exposed well and shadows stay dark; moving steadily
  towards its target and easing in over the last stop and a half, at 3 stops a second towards light and 1 towards
  dark, as Unreal's does. Tested on a closed room with a doorway onto a sunlit yard.
- **Ray-traced GI probes (DDGI), as RTXGI in Arc Raiders and The Finals:** where the GPU has ray tracing (Vulkan
  ray queries: NVIDIA RTX 20 on, AMD RX 6000 on, Intel Arc), a bottom-level acceleration structure for each mesh
  and a top level per view and frame. Two cascades (three since the fix below) of 32×16×32 probes trace 256 rays each when due (128 until the flicker fix below), shading hits
  with the sun through a shadow ray, lamps, glow and last frame's probes; each keeps 8×8 octahedral irradiance and
  depth maps, and shading weighs probes by Chebyshev visibility, so no light passes walls. Probes inside geometry
  are set aside and probes near surfaces moved off them. GPU tests: a sealed box in sunlight stays black; a
  hidden red wall bounces. About 1.3 ms on an RTX 3070.
- **Ray-traced GI on every GPU:** without ray tracing, the probes' rays are traced in a compute shader, through a
  binned-SAH BVH over each mesh's finest LOD built when it loads and one over the frame's instances built each
  frame, nearer child first; each probe is traced half as often. `vox render --software-rays` forces it. GPU
  tests: the sealed box and the hidden wall, traced in software. About 3 ms in Sponza on an RTX 3070.
- **Voxel GI removed:** the ray-traced probes light every scene on every GPU, so the voxel clipmap, its radiance
  cache and their passes are gone. `[post.global_illumination] probe_spacing` (1 m) replaces `voxel_size`, and
  `ray_tracing` is gone. Fog, reflections and exposure's warm-up read the probes.
- **Glass:** a material setting, `glass = true`, with `ior`; `builtin:glass` is clear glass in every project.
  Glass instances are sorted after the opaque ones, past what culling, shadows and the GI's rays see, farthest
  first. After the sky, the picture is copied into an image with seven mips, each filtered down from the one before
  with Jimenez's thirteen-read tent, and each pane is drawn over it: what lies behind, moved by the normal's tilt in
  view, blurred through the mips by roughness with a ring of B-spline reads, so a lamp behind frosted glass is a
  soft glow rather than a square,
  tinted by the colour and dimmed by Fresnel, plus the surroundings, the sun and the lamps reflected. The editor's
  material inspector has Glass and IOR, and the Material menu lists the built-in Glass. GPU tests: clear glass
  shows what lies behind it, tinted glass colours it, rough glass blurs it.
- **Light through glass, and glass through glass:** every pane is drawn into a glass shadow atlas from the sun's
  cascades and the local lights' views (1024×1792: what it lets through, multiplied pane by pane, the nearest's
  depth, and its smoothness, with five mips that average the light and keep the nearest). Shading, the fog's light
  shafts and the GI's and reflections' rays filter the sun and the lamps by it: green glass throws green light, and
  rough glass's light is read from the mip as wide as it spreads, a soft patch growing with distance behind it.
  Panes are drawn in up to six layers, each over a copy made after the layers behind it, so glass shows through
  glass. Its two texture indices use the frame's spare fields, 0 for none. GPU tests: clear and green glass's
  light, frosted glass's spreading past its outline, and green glass seen through clear.
- **Colour temperature on lights:** `temperature` in kelvin on every light kind, which `color` then filters, as
  Unity's Filter and Temperature; a black body's colour from Kim et al.'s Planckian locus fit, at a luminance of 1
  so only the colour changes. The light inspector's Appearance picks Colour or Filter and Temperature.
- **Haze and a golden hour look, after Arc Raiders:** `[sky]` `haze`, `haze_tint`, `haze_glow`, `distance_haze`
  and `sun_size` set the atmosphere's aerosols, their forward scattering, the aerial perspective's scale and the
  sun's disc. `[post] look = "golden_hour"`: twice the haze, slightly warm, glowing tightly round the sun; thin
  volumetric dust with strong forward scattering; a wide warm bloom; AgX with more contrast and saturation, shade
  lifted a little to teal and highlights to cream; warm brown shadow tint. Film grain is removed: it never helped.
- **Lighting settings assets:** `.lighting` files (`AssetKind::Lighting`) hold a look to start from and `[sky]`,
  `[sun]` and `[post]` over it; `builtin:golden_hour` and the other looks are built-in lighting. A scene names one,
  `lighting = "..."`, which lights it alone as it loads (its own `[sky]` and `[post]` only while it names none), and
  written back on save. C#: `LightingSettings` asset fields and `Lighting.Apply`, which replaces the scenes' lighting until the
  level changes (native API 37). The Project panel's New Lighting Settings; the Inspector shows the file; an open
  scene re-lights when its lighting file changes.
- **The Lighting page:** a sun on the rail opens it in the drawer, as Unity's Lighting window: the open scene's
  lighting picked from None, the built-in sets and the project's, and a tab each for Sky, Sun, Exposure, Colour,
  Bloom, Fog, Shading and Lens, 57 settings showing their values in effect (the look's under the file's). A change
  is written into the asset with toml_edit, comments kept, and lights the scene at once; an emptied number goes
  back to the look's. Built-in sets are read-only with Make a Copy; a scene with none gets New Lighting Settings,
  carrying its own sky and post over. Colours open the colour picker. Editor test: pick an asset, change its
  haze, copy a built-in set, and save the scene naming it.
- **A scene's own lighting, and shadows from scripts:** a scene that names no lighting settings holds every part they
  do, `[sun]`, `[lamps]` and `[weather]` beside `[sky]` and `[post]`, and the Lighting page, the scene's Inspector and
  `lighting.set` change them as steps to undo, saved with the scene. C#: `Lighting.Shadows`, `ChangeShadows` and
  `ResetShadows` set the sun's shadow method, distance and split and the lamps' shadows over the level's, as a graphics
  options menu does. Tests: a scene's own sun and weather light it as lighting settings would; the page and
  `lighting.set` change Hello's own shadows, undo and save them; scripts read, change and reset the shadows.
- **Run-time settings in reach of scripts and tools:** C# `Lighting.Sky`/`ChangeSky`/`ResetSky` (every `[sky]` and
  `[sky.clouds]` setting but the picture) and `Lighting.SunLook`/`ChangeSun`/`ResetSun` (the `[sun]` look) are laid
  over the level's and a worn look pack's as `look_packs::ScriptLook`, kept through level changes. Post Volume, Wind
  Zone, Ocean, Pool and Stream (`WaterStream`) are C# classes over one engine path that reads and changes a
  component whole as its scene file writes it (`script_components`); `Seasons` gets each season's look and the rest,
  `Climate` its temperature, swing and humidity. Tools: `look_pack.list`/`wear`, `texture_pack.list`/`wear`,
  `audio.mix` and `display`. Tests: engine lib and a C# script on Hello changing each; editor calls; C# away from the
  engine.
- **Component fields in reach of scripts:** C# Light `Cookie` (a `Texture`), `Profile` (`LightProfile`), `CookieSize`,
  `ShadowTint` and `Body` (`SkyBody`); Particle System `Texture` (`ParticleTexture`), `Tiles`, `Animate`, `LightMap`,
  `Mesh` (`ParticleMesh`) and `Graph` (`ParticleGraph`); First-Person View `Twist`; Bone Attachment `Bone`; Gun
  `GripTurn`, `SupportTurn`, `Butt` and Gun Holder `HipTurn`, `Shoulder`; Dry Area `Mesh` (`MeshAsset`); `Storms.Seed`;
  `FoliageRenderer`, `LodGroup`, `NavArea` and `NavLink` classes. What only content and the renderer load goes
  through the services lent scripts (`ObjAsset`); the rest through `ComponentKind::Whole`. A Portal's Passes have
  an Inspector row per named layer. Tests: engine lib, a C# script on Hello with a renderer, the guns script,
  the Portal's rows by `field.set`, C# away from the engine.
- **Project Settings from scripts:** C# `ProjectSettings` reads Time, FloatingOrigin, Quality and Network, fixed once
  the game has started, and reads and changes Portals, WaterTrails and NavigationCosts, put where the game reads
  them from the next frame (`project_scripts::ProjectInEffect`). Tests: engine lib, a script on Hello, C#.
- **Editor actions for tools, and file-only settings:** `lighting.scene` names the scene's lighting settings, or
  none, and `lighting.copy` copies them, as the Lighting page does; `look_pack.get`/`set` read and write a pack's
  settings, its `[shader]` among them, as steps to undo, refused where the pack could not be worn. A look pack's
  Inspector page has a Look Shader part, a menu of look shaders and a row per property; a level's has an Audio
  part for its own ray-traced audio. Tests: the calls on Hello, the level's `[audio]` edit.
- **Seeing in the dark:** auto exposure leaves dark scenes darker the darker they are, at most three stops, and
  where the scene or a pixel is dark, colour fades to grey-blue (night vision), so moonlight reads as night. GPU
  tests: a courtyard from dawn to midnight and by torchlight.
- **A night sky:** a directional light's sky body, sun or moon. Under the moon the sky is drawn as dark as a
  night sky, however bright moonlight is made to see by, with the moon's disc and its seas; stars, scattered on a
  grid round the sky, each show where it outshines a few hundredths of the sky behind it, so none by day and the
  brightest first at dusk. The moon and the stars are drawn as the dark-adapted eye sees them, whatever the
  exposure. `[sky] stars` scales them. GPU test: stars and the moon under the moon, none in a day sky.
- **Clouds:** `[sky.clouds]` (`Sky::clouds`): cover, height, thickness, size, density, drift and shadows, with a
  Clouds tab on the Lighting page, and clouds to suit in every built-in look but Candlelit Castle. A layer between
  two heights over the level's ground, shaped from the smoke's baked tiling noise: round puffs for the bodies,
  smaller puffs and swirls bitten out of their edges, more cloud here and less there from a noise hashed on whole
  numbers, and one flat underside for them all.
  - **Clouds** pass: the layer marched along each pixel's ray at half size, 40 steps from a start jittered each
    frame and 4 towards the sun from each, blended with last frame's picture where that part of the sky was then.
    Lit by the sun through the air and by the sky, hazed with distance, laid over the sky by the sky pass with the
    sun, moon and stars behind.
  - **Cloud shadows** pass: a 256² map of the sun let through, 6 km each way round the camera, read wherever the
    sun's shadow is (`sunShadow`, `sunShadowHard`), so cloud shadows cross ground, blocks, plants, water, smoke and
    particles, and the fog's shafts fall between clouds. Under the atmosphere the sky's light greys with cover.
    The map's texels, 47 m wide, are on a grid that drifts with the clouds (`clouds::shadow_middle`), so a shadow
    glides over the ground; on a grid fixed to the ground it crossed it a texel at a time, in jumps.
  - **Clouds built of cubes:** `kind = "blocks"` (`CloudKind::Blocks`) with `block`, a cube's width. A cube is
    cloud or not as its middle is, so the shadow map's shadows are square too; the Clouds pass walks the cubes
    along each ray, 128 at most, out to 16 km, to the first one's face, and lights the face all one colour by
    where it faces and the cubes between it and the sun. The ray's place within its pixel moves each frame, so the
    blend with last frame's picture smooths the cubes' edges. `softness` turns the cubes to mist: each takes out
    only some of the light, less the nearer its cloud's edge, the walk goes on through them, and they are lit
    through rather than a face at a time.
  - The clouds drift along the Wind Zone's direction, and keep their place as the world's middle moves.
  - **Lit as the sun is, and less alike:** the sun's light is scattered in three passes (`cloudSunlight`), each
    fainter, less taken out by the cloud in its way and less bent forwards, so sides away from the sun are dark,
    thin edges against it silver, and undersides take the ground's light (`cloudAmbient`). Cubes are lit the same
    way a face at a time (`cloudCubeLight`). A gradient sky's sun is reddened by the air it comes through as it
    sinks (`cloudSunThroughAir`), and its sky's light on them dims and warms; the Earth shadows the layer a few
    degrees after sunset, where the atmosphere's light below the horizon had lit them red all night. The level's weather greys and darkens every
    cloud as it turns (`WeatherAmounts::gloom`, `Clouds::gloom`). Clouds gather in fields and banks over a dozen
    clouds' width with clear sky between, grow from wisps to masses twice as wide that heap up to the layer's top,
    and are bent about so the noise never lines up (`cloudGathering`); where the sky is clear no noise is read.
    `color` (sRGB) tints them: Lighting page, `CloudSettings.Color`, `lighting.set sky.clouds.color`.
    Each step's wide fields are shared by its steps towards the sun, and the light's lean is worked out once a ray.
    Cost at 1280×720 on an RTX 3070, all three cloud passes, least of 60 frames, CubeGame at noon: soft 0.46 to
    0.66 ms, cubes 0.42 to 0.68 ms. GPU test: a low sun warms a gradient sky's clouds, `color` tints them, overcast
    greys them and they are dark after sunset.
  - At 1080p on an RTX 3070, both passes together: 0.7 to 0.85 ms for soft clouds, 0.5 ms for solid cubes and
    0.7 ms for soft ones; nothing with no cover. GPU tests: cover fills the sky by its amount and is the same each run, clouds show in a gradient
    sky and under the moon, shadows put the ground in light and shade and move on as the clouds drift, cubes have
    flat faces and shade the ground, and the cost at 1080p. Editor and file tests: the Clouds tab's settings are
    written under `[sky.clouds]` one at a time over the look's.
  - **In front of what lies beyond them:** shading lays the Clouds picture over what is drawn, the share of the
    pixel's stretch through the layer (`cloudSpan`, as the march finds it) that lies before the surface taking that
    share of the picture's light and cover (`cloudsBefore`, in `shading.slang` and the water's passes). Far ground
    past the layer's edge, a peak rising into them and the ground round a camera inside them or above them are seen
    through them, with no depth read before shading.
  - **In reflections:** a **Cloud panorama** pass marches them all round the camera into a 128×64 picture, a
    quarter of it a frame in whole 8×4 blocks with 12 steps, and `reflectedSky` lays it over the sky that
    reflections, captures and screen-space misses take. Left out through a Portal. Marched whole at 256×128 with
    the screen's 40 steps it cost 1.4 ms in Hello; so few texels leave the GPU waiting on each step in turn, so the
    steps are what it costs, not the texels.
  - Cost at 1080p on an RTX 3070, least of 60 frames, three runs: the panorama 0.03 ms (GrownPlants as it is,
    Hello with clouds) to 0.05 ms (GrownPlants with low clouds); shading +0.015 ms with clouds, the rest within the
    runs' spread.
  - GPU tests: a probe's capture of the sky goes from blue to grey under overcast; the ground below a camera
    inside low clouds is seen through them.
- **Weather:** a `Weather` resource (`voxear_render::weather`) laid over the level's lighting as each frame is
  drawn, so the lighting is never changed and clear weather is the lighting as it is. Six amounts from 0 to 1:
  cloud fills the sky's clouds towards overcast; darkness thickens them, darkens their shadows and takes the sun's
  light; fog thickens the fog (turning it on) and the haze; wind strengthens the Wind Zone for plants, particles,
  the clouds' drift and a sea that follows it; rain and snow fall round the viewer; lightning strikes.
  - **Kinds:** Clear, Cloudy, Overcast, Rain, Storm, Snow, Fog, each a set of amounts, and Custom. Setting one
    with a time eases every amount from what it is now, by time passed.
  - **Rain and snow** (`voxear_engine::weather`): the starter effects over a box 24 m wide that stays over the
    viewer, in the world's space, as four Particle Systems each on Objs of the engine's own. As many are on as the
    amount reaches into; one stopped lets its drops finish and is taken away as a played effect is.
  - **What stays:** rain soaks every surface in 25 s and it dries over three minutes; snow settles on what
    faces up in 90 s, in patches first, and melts in four minutes, or in 40 s of heavy rain
    (`WeatherGround`, `weatherSurface` in `shading.slang`, for meshes, terrain and blocks alike). Weather a level
    starts in has already settled.
  - **Lightning:** strikes at times worked out from the weather's own clock, so the same weather has the same
    lightning; each two or three flickers that light the sky's light, the clouds and a gradient sky's colours.
  - **Lighting settings:** `[weather]` with a `kind`, or `custom` and amounts; applying lighting sets the weather
    to it, or to clear. A Weather tab on the Lighting page, the amounts shown for Custom.
  - **Scripts:** `Weather.Set(kind, seconds)`, `Weather.Set(amounts, seconds)`, `Weather.Kind`, `Weather.Amounts`,
    `Weather.IsTurning`, `Weather.Wetness`, `Weather.SnowCover`, `Weather.Flash`, and the events
    `Weather.Changed` and `Weather.Struck`; `WeatherKind` and `WeatherAmounts`. The script API is version 79.
  - Tests: easing and what each amount does; soaking, drying, settling and melting; lightning's times; lighting
    files; the page's rows; a C# system turning the weather, reading it back and hearing it change; GPU pictures
    of overcast, storm and fog against clear, of rain and snow falling, of wet soil, first snow and lying snow,
    and of a strike.
  - Later: rain and snow kept out from under roofs, bolts of lightning, sounds. Weather by climate, the same on
    every machine and in saves, is Storms, below.
- **Storms ✅:** weather with a place (`voxear_engine::storms`). A `Storm` lies over a round part of the level, with
  a reach, a strength, a drift, an eye and a life; it comes on, blows and dies away. What falls at a point is the
  storm's kind, which left to itself is what the open air's temperature there makes it (`heat::open_air`): rain
  above 2 °C, with thunder once it blows hard, sleet round freezing, snow and blizzards below it, blown sand where
  it is 28 °C or more and dry; a fog bank is a kind of its own.
  - **Natural storms** are worked out from the world's seed and the storms' clock alone (`storms::natural`): one
    try to a 4 km square every fifteen minutes, fewer where it is dry, fog banks where it is cool and wet, and great
    standing storms round a calm eye at seeded places. Nothing of them is kept or sent.
  - **Seen from afar:** each frame the nearest eight are the renderer's `WeatherPlaces`: the cloud layer filled in and
    made heavy over each (`cloudWeather`), a curtain of what falls hanging under it and a wall of sand
    (`weatherCurtain`, in the sky and with the fog), and what they add where the viewer stands laid over the
    level's own weather (`Weather::set_here`). Weather has an eighth amount, **dust**, and two more kinds,
    Blizzard and Sandstorm.
  - **Part of the sky:** a storm's cloud spreads past its reach, three times its radius and 2.5 km more: overcast
    at its edge and darker near it, thinning by a ragged edge into broken and then scattered cloud, so a storm no
    longer stands alone in a clear sky. Its rain and snow are lit as the cloud over them is
    (`cloudUndersideLight`) and hazed as clouds are (`cloudsHazed`), so cloud and rain are one grey; the curtain
    hangs behind the clouds seen from above them. At 1080p on an RTX 3070 a storm 2.5 km off costs the cloud, sky
    and fog passes 1.36 ms, against 0.86 ms for the lone cloud before, most of it the wider cloud. GPU test: cloud
    over a storm, round it and less further off, and its cost.
  - **Rough seas:** a world of blocks' sea sinks under its faces by a swell of eight long waves in pairs, which run
    in groups whose crests rise and die away, as rough as the weather over it (`voxear_render::sea`): drawn in the water's fragment shader by walking the view ray across
    columns (`blockSwell`), as small cubes, block steps or smooth, with white water on the crests; no block
    changes. White water gathers in drifting clusters, in no rows. `SeaSampler` is the same swell on the CPU, from
    sums and products alone, which `water::sample` and Buoyancy follow. Only water at the generator's sea level is
    sea (`SeaLevel`). From under the faces, in a trough or a whirlpool's funnel, the swell is drawn from the camera
    (`blockSeaInsideFragment`), and the view under water and the waterline start at the swell's water, not the
    faces.
  - **Whirlpools:** a stepped funnel with turning arms whose water runs round, in and down: under strong storms
    over deep water, standing at seeded places in a generated sea, and from scripts.
  - **What the weather leaves, by place** (`voxear_engine::weather_maps`, the renderer's `WeatherMaps`): three
    grids round the viewer, filled a share a frame. *Lying*, 32 m cells over a kilometre: how wet, how much snow
    lies and has fallen lately, how much of the sea is frozen, and the open air's temperature at the cell's height,
    from `weather_at` and `heat::open_air`; rain soaks and dries sooner where warm and dry, snow keeps below
    freezing and melts above it, lies always where it is bitter, and each surface keeps the snow its own height
    suits, so a storm leaves the peak white and the valley wet (`weatherSurface`). *Cover*, half-metre cells over
    48 m: the highest ground block of every world of blocks (each chunk's column tops kept while the chunk is the
    same) and what a ray down meets of colliders that do not move; nothing lies under it, and a Particle System
    that is **Sheltered**, as the weather's rain and snow are, is not drawn under it. *Sea floor*, 4 m cells over
    256 m: how deep a world of blocks' sea is.
  - **Shallows and shores:** the swell calms with depth and never sinks the water to the floor; where a rough sea
    is a few metres deep, breakers run in to the shore at the swell's pace, spaced by how the floor slopes, with
    the water drawn down before each, foam behind and the shore's edge washed (`seaBreakers`); `SeaSampler`
    follows the calmer swell.
  - **Frozen seas:** where the air over the sea is 2 °C below freezing the sea freezes over in minutes and thaws
    above 0.5 °C; frozen from the start where it is that cold as the level loads. Part frozen, floes a block or a
    few across; frozen hard, ice all over, cracked along some blocks' edges and white under snow
    (`blockIceLit`), still in any storm, and bearing weight: slabs of ice with box colliders under the cells
    round the viewer and every character. Out to the far view: past the lying grid, 1 km across, the far ice's
    512 m cells keep the sea frozen where the air over it says, the lying grid's ice blended into them over its
    last two cells, so a frozen sea no longer ends at a straight line half a kilometre out.
  - **Over the network:** the server sends its storms' bytes (`Message::Storms`) to each player as they join,
    whenever its made storms or whirlpools change and every five seconds for the clock; a client takes them in,
    its clock moved on by half the round trip.
  - **Sounds** (`voxear_engine::storm_sounds`): rain, wind and a rough sea's surf as loops as loud as the weather
    where the listener is, and thunder after each stroke of lightning, later and lower the further off; made from
    filtered noise as the game first needs them, nothing shipped. Under a roof the rain is muffled and the wind
    drops. **Sounds** on the Storms component sets how loud.
  - **Life on the sea's bed:** a growing rule may be **Under water** (`GrowRule::under_water`), its height then a
    depth; eight starter plants of small cubes, seagrass, kelp, branch, brain, table and fan coral, a tube sponge
    and a clam, each with the depth and sea temperature it grows in. Weed sways with the water, more under a
    storm. Warm seas glow at night where the water breaks.
  - **Scripts:** `Storms.Start`, `Storms.At` (`WeatherAt`, `StormWeather`), `Storms.All`, `Storms.Arrived`,
    `Storms.Left`, `Storm` (`Position`, `Radius`, `Strength`, `Kind`, `Velocity`, `MoveAlong`, `Eye`, `Lifetime`,
    `Stop`), `Sea.Look`, `Sea.SwellHeight`, `Sea.AddWhirlpool`, `Sea.WhirlpoolAt`, `Sea.Swallowed`, `Storms.Sounds`, and `WeatherAt.Ground` (a
    `WeatherGround`: `Wet`, `Snow`, `Frozen`, `Sheltered`); `ParticleSystem.Sheltered`. A save of the scene keeps
    the clock and the made storms; `Storms.CaptureState` and `ApplyState` give them as bytes. Editor: a **Storms**
    component with **Sounds**, **Sheltered** on a Particle System, and **Under water** on a Foliage's Grow tool.
  - Tests: a storm's kind by temperature, its life and its path; natural storms the same from the same seed and
    clock; the swell flat when calm, the same wherever the world's middle is, and a whirlpool's pull; plants of
    the bed by depth; an engine test of a storm crossing a sea without end, and of a reef and a kelp forest
    grown; a C# system starting, changing, keeping and putting back a storm; GPU pictures of the three sea
    looks, a whirlpool, a storm and a sandstorm far off, and the sea plants; the sky seen from a whirlpool's
    funnel and a trough, and the view under water from under the funnel's water. What lies: rain soaking and
    drying, snow settling, keeping in the cold, melting and lasting where bitter, the sea freezing and thawing;
    snow by height in a cell; a roof keeping the rain off what is under it and the yard beside it wet; a storm
    wetting only the ground under it, which dries after; a frozen sea still in a storm and bearing a crate, and a
    warm one open; the swell in two metres of water calmer than in deep water and never down to the floor; a
    rolling grid keeping its cells; the grids' layout for the shaders; a sea under freezing air frozen kilometres
    out, and the lying grid's ice blending into the far ice's with no step; a GPU picture of a frozen sea going on
    frozen past the lying grid; the server's storms reaching a player as
    they join, as they change and with its clock, and a player joining later; the weather's sounds made without a
    seam, as loud as the weather, muffled under a roof, thunder after lightning, and silent at **Sounds** 0; a C# system turning
    the sounds down and reading what a storm left on the ground; GPU pictures of breakers running in to a beach,
    a sea part frozen in floes, and a roof keeping the ground under it dry and sheltered rain off it.
  - Not done: lightning drawn as a bolt; drifting snow and puddles; ice made into blocks a player can cut; wet
    and snow sent between machines (each works them out from the same storms).
- **Look packs:** `.lookpack` files (`AssetKind::LookPack`, `voxear_engine::look_packs`): a `description` and the
  `[sky]`, `[sun]` and `[post]` of a `.lighting` file, with `[blocks]` for every Block World's small cubes, laid
  over whatever lighting a level has rather than in place of it. The level's own sky, sun look and
  post-processing stay in the world; each tick `look_packs::update` lays the pack worn (`Wearing`) over them as
  they are then and leaves the result as the renderer's `WornLook`, which a frame is drawn with, worked out again
  only when either changed. A pack that names a `look` starts from that built-in look instead. The weather is the
  level's: a pack cannot set it.
  - **Where packs come from:** six built in (`builtin:sunlit`, `cube_clouds`, `little_cubes`, `painted`,
    `old_film`, `plain`), the project's assets, all of which ship in a build, and a player's own files in `Looks`
    beside the game's saves (`file:` and a path). `look_packs::list` gives them all.
  - **The choice is kept** beside the saves (`look.txt`, as the language is) and worn as a game starts, in a build
    and when the editor plays.
  - **Scripts:** `LookPacks.All`, `Current`, `Use(pack, remember)`, `UseNone`, `Folder`, `Changed`; `LookPack`
    with its `Name`, `Description` and `Source`, the built-in ones by name, and as a field picked in the
    Inspector; `LookPackScreen.Open()`, a ready-made menu down the screen's left. The script API is version 81.
  - **Editor:** New Look Pack in the Project panel; the Inspector's description and what a pack changes over its
    text; **Look pack** on the Lighting page, which shows the scene under a pack and saves nothing; a pack saved
    from a text editor is worn again at once.
  - Tests: laying packs over looks (what changes, what stays, a level with no sun look, a pack's own look,
    settings there are not), every built-in pack, the worn look following the level's lighting, a player's
    folder; a C# system listing, wearing, trying and taking off packs, and the game starting in the one kept; a
    GPU picture of a Block World under each built-in pack with the level's own lighting unchanged.
  - **Water:** `[water]` (`WaterData`, the renderer's `WaterLook`): deep, scatter, clarity, murk and foam over
    the sea and every Pool of water as a frame is extracted; Block Worlds' water takes `deep` through
    `GpuOcean::block_water`, which `blockWaterLook` puts in the block's colour's place.
  - **A look shader:** a third kind of `.shader`, one with a `look` function (`ShaderInfo::look`), given each
    pixel of the finished picture at the end of Composite (`LookInput`, `shaders/look_custom.slang`,
    `look_dispatch_code`, the `post` module among those compiled with a project's shaders, in the editor and into
    a build). A pack names one with `[shader]` and its properties by name; `look_packs::wear` finds its number
    and values (`shaders::look_shader`) and they travel in `GpuPost::look_shader` and `look_values`, up to 8.
    New Shader offers Look. A renderer compiles its custom shaders in a folder of its own, so two in one
    process do not write over each other's.
  - **The Inspector:** a pack shows as lighting settings do (`LightingFields::for_pack`): the same tabs but
    for the weather, with Pack, Water and Blocks; a row empty, or its menu on Level's own, where the pack writes
    nothing; a toggle as a menu of three; a colour with a button to give it back; what the pack writes in bold.
    A table emptied of its last setting leaves the file (`prune`).
  - Tests added with these: the ready-made screen opened, its rows' layout and picking; the Inspector's rows
    typed in, emptied and written; a pack's water over a sea, a Pool and lava, and a GPU picture of a pond of
    blocks in a pack's colour; a look shader read, dispatched and given a pack's values, a GPU picture of one
    turning the sky to its negative, and a project's pack wearing its shader and refusing others.
  - Later: texture packs for a pack's own pictures; a look shader reading the pixels round it and the depth; a
    picker for a pack's shader in the Inspector.
  - Later: water in a pack, pictures of a pack's own (a colour lookup table, block pictures), a pack's own
    shader over the picture, a rows-and-tabs Inspector for a pack as lighting settings have.
- **Texture packs:** `.texturepack` files (`AssetKind::TexturePack`, `voxear_engine::texture_packs`): a
  `description`, whether its pictures are drawn sharp (`pixels`), and which picture stands in where, named by the
  asset it replaces: a `[[block]]`'s `all`, `sides`, `top` and `bottom` (a colour picture, or a table of a
  material's maps), a `[[material]]`'s maps, and a `[grain]` that makes a speckled picture of each colour-only
  block's colour. A block of a colour alone gets the picture as it is; one with a material keeps its material's
  other settings. The pack worn is kept by `Content`, so it outlives levels: `wear` reads it and bumps the blocks'
  version, `blocks::resolved` gives each block it names a face of the pack's in place of its material
  (`Pack::dress`), `blocks::look` makes that face's material (`face_material`), and `sync`, each tick before
  `blocks::refresh`, frees the last pack's pictures and faces and uploads again the loaded materials either pack
  names. A world whose looks a pack would take past `MAX_LOOKS` keeps its blocks' own.
  - **Where packs come from:** two built in (`builtin:pixel_grain`, `soft_grain`, grain alone), the project's
    assets, which ship with the pictures they name, and a player's own, a folder each in `Textures` beside the
    saves, whose pictures are files inside that folder and nowhere else (`file:` and the pack file's path).
    `write_starter` makes a player a pack listing every block, with a picture of each colour-only block.
  - **The choice is kept** beside the saves (`textures.txt`) and worn as a game starts, in a build and when the
    editor plays; the editor's preview comes back when play stops.
  - **Sharp pixels on block faces:** the terrain's colour sampling reads a material with `MATERIAL_PIXELS` at
    its pixels' middles, as meshes do. `MaterialData::pixels` sets it for any material.
  - **Scripts:** `TexturePacks.All`, `Current`, `Use(pack, remember)`, `UseNone`, `Folder`, `Changed`,
    `WriteStarter`; `TexturePack`, the built-in ones by name and as an Inspector field; `TexturePackScreen.Open()`
    with New Pack. Three native calls appended; the script API is version 84.
  - **Editor:** New Texture Pack; an Inspector part (description, pixels, how many named blocks and materials
    were found, grain) over its text; **Texture pack** on the Lighting page; a pack saved from a text editor is
    worn again at once.
  - Tests: the file read and written, built-in packs, the grain, a game's pack finding what it names, dressing
    faces, a player's folder and what a pack may read, a starter pack; a world taking a pack up and letting it go;
    GPU pictures of a Block World under the grain, a game's pack and a player's, looked at enlarged, with a check
    that squares of two colours stay sharp; a C# system and the ready-made screen clicked through.
  - Later: a `.zip` of a player's pack, sharp normal and other maps, a rows-and-pickers Inspector for a pack, a
    model's own pictures, a picture's average as a block's far colour.
- **Connected textures:** a material's pictures can be the five tiles of a face that joins
  (`MaterialData::connected`, `MATERIAL_CONNECTED`): alone, filled, joined left and right, joined up and down, and
  joined all round with its inner corners showing. `blocks::resolved` reads which of a block's faces join from its
  materials (`BlockKind::connected`, a bit for its sides, top and bottom), or from the texture pack worn
  (`connected = true` on a `[[block]]` or a `[[material]]`). The mesher keeps such a face a quad of its own,
  with which of the eight faces round it it joins where its size would be (`mesh::joins`, in the picture's own
  directions), and makes no face between two of the block, see-through or not. `blockJoined` in `blocks.slang`
  picks each quarter of a face from its tile, in the shaded, depth and shadow passes. `connected_tiles` makes
  the five tiles from a border and an inside, and **New Glass Block** a glass that joins: its picture, a cut-out
  material and the block. `BlockWorld::restyled` now makes a world's meshes again when a block starts or stops
  joining, being seen through or swaying.
  - Tests: the mesher (a wall of panes, a covered pane, another block in the wall, sides that join under a
    merged top), the five tiles, the glass block's files, a world's faces and quads with glass and with a pack
    that makes stone join, and a GPU picture of both looked at enlarged.
  - Later: joining across different blocks, tiles for a face's four turns, a world drawn smooth.
- **Blocks that meet:** a block's `overlap` (`BlockDef`, the Inspector's **Overlap**, or a texture pack's
  `overlap` on a `[[block]]`) is its place in the order of blocks that meet: where a face lies beside a face of a
  block with a higher one, in its plane, that block's picture creeps a ragged fringe over its edge. Where a world
  has a block that creeps, `BlockFile::faces` gives every look a twin `MIXED_LOOK` (128) after it, so a world mixes
  while it has 128 looks or fewer, and `looks()` counts them without their twins. The mesher makes a face that
  takes a fringe a quad of its own drawn with its look's twin, which keeps where its size and swaying corners
  would be the look that creeps over it and from which of its edges or its corners (`mesh::Mixing`). Each
  further block that creeps over the same face, or the same block from a corner its edges do not reach, is a quad
  more over that face, after it among its layer's quads, drawn only where its fringe is (the block passes test
  depth for no less, so the later of two faces in one place shows).
  `SurfaceLook::mixed` flags the twin (`TERRAIN_SURFACE_MIXED`); `blockFringe` in `blocks.slang` works out how
  much of the other look shows from whole-number hashes, teeth by the pixel along the edge, stepped for sharp
  pictures and colour-only blocks and soft for smoothed ones and far off, and the two looks are blended. Far rings
  and worlds drawn smooth do not mix. A joining face in a far ring now lays one tile over its whole block. On a
  side face, a block creeping from above or below is read mirrored across that edge, half a pixel in
  (`blockFringeSpot`): the rows of its picture next to the edge, not its far side wrapped round, which under grass
  was the green lip along its top.
  - Tests: the mesher (a block of grass in a floor of stone, two blocks over one face, an edge and a corner
    apart, a covered face, a step, sides, a block that takes none), a world's faces and twins, a pack that keeps blocks to themselves, and GPU pictures
    in colours and under a pixel pack looked at enlarged; grass creeping down a wall of dirt brings no green.
- **Grass under a block:** a block's **Covered** block (`covered` in its file, `Block.Covered` in C#) is the
  block it shows as while a block lies on it: Dirt, for grass, so ground is grass on top and earth down a cliff and
  under a wall. Worked out from the block over it as the world is drawn, near and far, with nothing written to the
  world, its saves or the network; mined, it breaks as what it shows, and `blocks.get` says what that is. The
  Infinite World template's grasses, moss and forest floors show as Dirt, and its grass, snow and moss creep over
  soils, soils over gravel and stone.
  - Later: a setting for how deep the fringe goes, a picture of a block's own for its fringe.
- **Cut-out materials in the rays:** the GI's and the reflections' rays pass through the holes of an alpha-tested
  material, as the depth pass discards them: a cut-out instance is in the top level as not opaque, and a ray query
  keeps each of its triangles only where the base colour's alpha reaches the cutoff; the software tracer tests
  them the same way. A ray finding the back of a sheet (cut-out or foliage) no longer marks a probe as inside a
  wall. GPU tests: a wall cut away all over bounces nothing, a solid one bounces its colour, both tracers.
- **Reflection probes:** a Reflection Probe component, a box (the Obj's unit cube) with a blend distance outside
  it, box projection, intensity and importance, captured once or live every so often.
  - **Capture on the GPU:** a ray from the probe's middle through each texel of a 128² cube, against the scene the
    GI's rays see, by ray queries or the software tracer, hits lit as the GI's are; the faces averaged into mips,
    then each of the probe's six mips filtered with GGX for its roughness (spaced quadratically, so near mirrors
    stay sharp), with lower mips read for wide samples. All probes are one array of cubes (cube arrays added to
    the RHI). One probe is captured or loaded a frame; one captured once stays as it was until asked again.
  - **Shading:** probes in order of importance, then size, each taking its share of what those before left; box
    projection bends each look-up to where the ray leaves the box. In scene files (`[obj.reflection_probe]`),
    prefabs, the Inspector (with Capture), the Hierarchy's + menu (8×4×8, captured once), the Scene view (box, blend
    box, capture point) and C# (`Obj.ReflectionProbe`, `AddReflectionProbe`, `Capture()`; script API 88).
  - **Baked:** Bake Reflection Probes (palette, a level's Inspector, `reflection_probes.bake` over `vox editor
    call` and `vox mcp`) captures every probe again and writes `Level.probes` beside the level: each probe's faces
    as RGB9E5, LZ4-compressed, about 50 KB a probe. Levels load it, also from bundles, and content builds ship it.
  - **Reflections fall back to them:** what a traced or screen-space ray does not find takes the reflection probes
    round the surface, then the GI's probes from where the ray stopped, then the sky; shading takes the same where
    a surface is too rough for the reflection pass.
  - **Screen-space reflections walk a nearest-depth pyramid** (after Uludag 2014), the depth for the finest level:
    whole cells where nothing is near the ray, pixel by pixel where something is, so thin posts and walls seen
    edge on are not stepped over; out of steps (32), the rest in twelve strides refined by halving.
  - Cost at 1080p on an RTX 3070 (Hello, least of 120 frames): shading with a probe in view +0.06 ms; a capture
    0.07 ms by ray queries, 0.19 ms in software; ray-traced reflections unchanged (0.157 ms); screen-space ones
    0.10 ms before, 0.21 ms now with the pyramid (0.02 ms of it).
  - GPU tests: a mirror floor in a closed room shows its walls with a probe, the sky without, both tracers; box
    projection lines the reflection up; a probe captured once keeps what it saw until captured again, and its bake
    loads as captured; thin far poles show in a mirror floor; a screen-space miss shows the probe's wall behind the
    camera. Editor test: bake a probe added with `obj.create`, and it loads with the level.
  - **Resolution and capture point:** each probe's own `resolution` (64, 128, 256 or 512 texels a face), one array
    of cubes for each in use, each probe's texture in its row of the list; and a `capture_offset` from the box's
    middle along its axes, from which it is captured and box-projected. In scene files, the Inspector (Resolution,
    Capture Offset, the gizmo's mark at the capture point), C# (`Resolution`, `CaptureOffset`) and `field.set`.
  - **What captures see:** metals their shine, from the probes as last captured, then the GI and the sky, with
    Fresnel, in captures and traced reflections alike (it was black); the plants of a Foliage within 64 m of the
    capture point, 8,192 at most, on the frame it is captured; the sea's and Pools' flat tops, with the water's own
    colour, what lies under it through its depth, and what it reflects (`probeCaptureWater`); and terrain with each
    point's largest surface's material and picture size (`mesh::PROXY_MATERIAL`, in the wind word of its mesh for
    rays, which the GI's rays read too).
  - Cost (as above): a capture 0.023 → 0.026 ms in Hello and 0.048 → 0.051 ms in GrownPlants; traced
    reflections +0.005 ms; nothing where there is no probe.
  - GPU tests: a probe captured at 256 then 64, and from a capture point past a red block, sees it on the other
    side; a metal block mirrors a green wall from the second capture; a pond under a probe is darker and bluer than
    the ground was, and a hedge of plants shows where the sky did. Unit tests: a painted terrain tile's mesh for rays
    carries each half's material and picture size.
  - Later: worlds of blocks in their surfaces' materials (their meshes for rays keep no surface a triangle); grass
    and water seen from under it in captures.
- **Ray-traced audio ✅:** sound traced on the GPU against the scene the GI traces, its models, worlds of blocks
  and terrain, by ray queries or the compute tracer (`voxear_render::sound_rays`, `shaders/sound_rays.slang`, a
  "Sound rays" pass the first view records; `voxear_engine::sound_tracing`).
  - **Occlusion and transmission** per 3D Audio Source with occlusion on: rays from the listener across its
    sphere (1, or 4/8/16 volumetric), each wall letting through what its acoustic material does, into the same
    three-band muffle as Steam Audio's. A model with no collider is a wall now.
  - **Reverb and early reflections:** rays from the listener bounced as Steam Audio's reflection simulation
    bounces them, into an energy field in its layout (10 ms bins, three bands, first order), added up in shared
    memory, blended over frames; a ray out of bounces goes on as a tail at its own mean free path and loss, so a
    hard hall is not cut short. The CPU fits reverb times as Steam Audio's estimator does, and the six loudest
    arrivals of the first 80 ms play as panned, dulled early echoes (`reverb::EarlyEchoes`). Steam Audio's custom
    scene was not used: its callbacks block a bounce at a time, and its impulse responses cannot be filled from
    outside. It needs no Steam Audio at all; headphones' HRTF and baked pathing still use it where it is.
  - **Acoustic materials:** `acoustic = "concrete"` on a material (the Inspector's **Acoustic**, "By look" guessing
    Metal, Glass or Generic); a block world's chunk as its most common surface's material, else Rock; cut-out and
    foliage pass sound.
  - **Settings:** `[audio] ray_traced`, `ray_quality` (low, medium, high: 256/1,024/4,096 rays, 6/10/16
    bounces) and `ray_budget` (0.3 ms) in `voxear.toml` and player settings; a level's own `[audio]` over them;
    per source **Reverb send**. The rays shrink while the least of 60 frames' pass times is over the budget, and
    grow back under half of it; if even 64 rays are over, it steps aside to the baked probes.
  - **Reverb Probes**, the fallback: a component (scene files, prefabs, Inspector, the + menu, gizmo, C#), baked
    from the editor on the GPU (palette, a level's Inspector, `reverb_probes.bake`), nine probes a frame at 8,192
    rays, into a `.reverb` file beside the level (six bytes a probe), loaded with it and shipped in builds. With
    rays off, the listener's room rings by the probes round it.
  - C# `Audio.RayTraced`, `RayQuality`, `RayBudget`, `RayTracing`, `RayCost`, `Rays`, `AudioSource.ReverbSend`,
    `Obj.ReverbProbe`/`AddReverbProbe` (script API 91); `audio.rays` over `vox editor call` and `vox mcp`; the
    Audio panel shows the rays and their cost.
  - Cost on an RTX 3070 (closed 20 m room, 200 boxes, 16 sources, least of 60 frames): ray queries 0.07, 0.14
    and 0.65 ms at low, medium and high; software 0.73, 1.63 and 3.08 ms. Heard through the mixer: a clap in a
    20 m concrete hall rings 3.8 s (middle band; 4.6 low, 1.6 high), and on open ground not at all; a hum behind
    20 cm of concrete plays at 1.6% of its level (its low band, as concrete lets through), muffled from its first
    20 ms.
  - Tests: GPU tests of a wall stopping a source and a closed room ringing where open ground does not, both
    tracers; engine tests of a drawn wall muffling a source by concrete, a hall's reverb rising, and a level's baked
    probes loading and ringing its room without rays; unit tests of the reverb fit, early reflections, the budget,
    bakes and the `.reverb` file.
  - Later: Steam Audio's convolution fed from the rays (it needs Steam Audio to take an impulse response from
    outside); per-block acoustics within a chunk; moving geometry heard as it moves in Steam Audio's CPU path;
    probes placed on floors rather than in a grid; a level settings panel in the editor (they are in the
    `.level` file now).
- **Baked lightmaps and light probes ✅:** an Obj with a **Lightmap** (scale, cast, receive) is still for lighting,
  and a **Light Probe Group** places probes, by hand or filling its box. **Bake Lighting** (palette, the Lighting
  page, `lighting.bake` over `vox editor call` and `vox mcp`, with `lighting.bake_status`, `lighting.bake_cancel`
  and `lighting.probe_light`) traces them on the GPU and writes `Level.lightmaps` beside the level.
  - **Lightmap UVs:** a second set of UVs per vertex, in a buffer beside the vertex buffer and in cooked models
    (cooked format 14). A model's own (glTF's second UVs) are kept, or made at import: charts grown over
    triangles facing within 60° of their average, laid flat, turned into the smallest box over their hull's edges,
    packed in rows with margins sized in texels; a model's Lightmap UVs setting picks Import, Generate or None.
    Built-in cubes, spheres and planes have them.
  - **The bake:** parts get squares in lightmaps by area and texels a metre, their triangles drawn into them on the
    CPU (texel middles, then texels only touched, at the nearest point). Each texel traces cosine-spread paths
    through the GI's scene (ray queries or the software tracer), each bounce lit by the sun and the bake's lights
    through shadow rays to points on their shapes, so baked shadows are as soft as the lights are wide; probes
    trace twice as many over the sphere into L2 harmonics. A few dispatches a frame, as many as take about 8 ms, cut
    the same way however many, every path's randomness from its texel and number, glow read at its average, the sun's and the sky's light worked
    out once a frame as at the level's middle rather than where the camera is, and lights, parts and probe groups in
    an order taken from the scene rather than from how the world keeps them (each lamp takes a path's random numbers
    in turn): the same scene bakes the same file, byte for byte, in every run. Sponza's demo, baked five times in
    separate editor runs, wrote the same file each time; GPU tests bake in two renderers with the camera elsewhere,
    the lamps spawned the other way round, a different pace and start, by ray queries and in software.
    Finished on a thread: texels mostly seeing backs dropped, an edge-stopping à-trous filter across like surfaces,
    dilation round charts, BC6H light and BC7 directions (directional lightmaps bend the light by the normal map).
  - **Real-time, baked or both** (`[post.global_illumination] source`): Baked lights the level by its bake alone and
    traces no probes round the camera; Both keeps the sky's and every Mixed and Baked light's bounce in the bake and
    only Realtime lights' in the probes, so nothing is counted twice. Lights have a mode (Realtime, Mixed, Baked:
    direct light on lightmapped surfaces baked too). Objs without a lightmap blend the eight nearest probes;
    fog, water, terrain, particles and the rays' hits read the probes resampled on a grid, so a baked interior's
    fog is not lit by the open sky.
  - **Storage:** LZ4 over the GPU's blocks, parts by scene and Obj path, probes as half floats; loaded with the
    level, from bundles too, and shipped by content builds. Sponza: 1.1 MB; Hello: 36 KB.
  - **Editor:** the Lighting page's Baked tab (texels a metre, bounces, samples, directional, denoise, lightmap
    size) and Bake Lighting / Cancel Bake with progress; Lightmap and Light Probe Group in the Inspector and the +
    menu (probes drawn as dots); a light's Mode; the Scene view's Lightmap Density shading
    (`vox render --debug-view lightmaps`). C#: `Obj.Lightmap`, `Obj.LightProbeGroup`, `Light.Mode`,
    `BakedLighting.ProbeLightAt`, bake state (script API 89).
  - Bake times on an RTX 3070 (engine crates at the development build's optimisation), as many dispatches a frame as
    take about 8 ms of it: Sponza, 890,000 texels at 512 paths and 725 probes at 1,024, about 6 s, 2.3 to 4 s of it
    tracing (the GPU shared with other work) and the rest the CPU's finish; Hello 0.25 s; a closed test room 0.1 s. Shading at 1280×720 (least of 240
    frames, GPU shared): Sponza's demo, opaque pass 2.53 → 1.65 ms and the probes' 1.26 ms gone; Hello, frame 2.87 →
    1.19 ms.
  - GPU tests: a closed room lit through a window bakes its bounced light (both tracers); probes light a ball moving
    through it; the same room bakes the same lightmaps twice, and the same in another renderer as said above (both
    tracers); an open floor bakes the sky's light as plain shading gives it; baked and real-time light compared in
    the closed room. Editor test: `lighting.bake` writes the file, and the level read again has the same bake.
  - Later: a probe placement tool in the Scene view, per-pixel probe lighting for large moving Objs, baked shadow
    masks for Mixed lights, terrain and worlds of blocks taking lightmaps.

Later, after M5:
- Plants' shadows on the ground swaying in the sun's virtual shadows (a plant's own shadow on itself moves with it
  now); what moves by a lamp drawn into its pages' copies at their size, rather than into the atlas; shading lamps'
  pages for less, nearer the atlas's cost.
- NVIDIA DLSS and Intel XeSS, which wait on their SDKs.
- The look: bounced light, exposure and contrast kept matched to the reference scenes as the worlds grow.
- The smaller "Later" notes under each part above.

## Vegetation ✅ (done)

Built in: foliage that is cheap to draw in great numbers, moves with
the wind and with what passes through it, and changes with the seasons, from one set of settings per level.
Foliage shading (wrap lighting, light through the leaves, a rim of the sun's colour) is done, in M5.

- ~~**Drawing a lot of it:**~~ done: a Foliage component (mesh, material, plants, draw, fade and shadow distances)
  with plants placed (`[x, y, z, turn, size]`) and scattered (`size`, `density`, `seed`, `scale`: jittered grid,
  SplitMix64). Each view builds a Foliage's instances once, in 16 m chunks, rebuilt only when its plants' list,
  Obj, mesh, material or distances change, and adds the chunks within draw distance to the frame's instances, so
  GPU culling, occlusion, LODs, meshlets, wind and pushes apply as to any mesh. Instances gain `fade` (dithered
  out by distance in every fragment pass) and `INSTANCE_NO_SHADOW` (chunks past the shadow distance). Instances
  are owned by (Obj, plant), so plants keep their LOD history and skip motion tracking. Scene files keep the
  scatter rather than its plants (`FoliageSource`), headless too. Editor: Add Component makes a starter Foliage;
  distances in the Inspector, undoable. GPU test: 12,800 plants drawn out to their draw distance and no further.
  About 12,000 plants in the valley test: 6 ms a frame at 720p on an RTX 3070. Plants are tinted between a Foliage's `healthy_color` and `dry_color` in patches
  `color_spread` metres across (packed RGBA8 in an instance's `fade.z`). Clicking a plant in the Scene view picks its Foliage
  (each plant's box); placing passes plants by. Scattering onto uneven ground moved to M8, with the scatter brush.
- **A speed pass, measured:** in the outdoor valley at 1080p on an RTX 3070, the passes added up from 8.0 to
  5.4 ms. `vox render` averages each pass over the last 60 frames and prints the frame's own GPU time, first pass
  to last (`GpuTimer::frame_ms`, `Renderer::gpu_frame_ms`), as single frames varied by a millisecond and
  passes overlap; the stats overlay's CPU line is the frame less its waits for the GPU and the display
  (`Renderer::waited_ms`), not the time between frames, which vsync pins at 16.7 ms. Then:
  - GI probes with nothing within a spacing **sleep** (DDGI's probe states, Majercik et al. 2021): traced eight
    times less often; the update fell from 0.86 to 0.29 ms. (Reading the rays through shared memory in the
    update made its loop five times slower on the RTX 3070, so only relocation does.)
  - Shading reads the coarse GI cascade only where the fine one does not wholly cover a point, each probe's
    state once, and no GI reflection on surfaces rough enough to reflect only the ambient: 2.7 to 1.8 ms.
  - Plants of a Foliage are left out of the GI's rays: rays 0.79 to 0.36 ms, the scene's build 0.21 to 0.10.
  - Shadows: casters under a metre across draw only into the cascades they stand in or border, as their
    shadows are short; casters under two texels of a cascade not at all. 0.94 to 0.30 ms.
  - Under the atmosphere, the sun's light through the air and the sky's ambient are worked out once a frame
    (**Sky light**, a one-thread pass) instead of five sky lookups a pixel: shading 1.64 to 1.44 ms.
  - Foliage's leaf shadow uses the hard shadow, and surfaces turned from the sun skip the shadow.
  - Fog's light from the probes finds each probe's visibility once for its looks up and down: 0.22 to 0.15 ms.
  - LODs past a mesh's seams: where meshoptimizer's attribute-aware simplification stalls (over 1.25 times its
    target) or its error jumps eightfold, the LOD is made by sloppy simplification instead (error scaled to
    absolute by `simplify_scale`), each LOD's error held at least the last's. The built-in sphere now goes 4,096
    down to 109 triangles rather than stopping at 512; the meadow's meshlets fell from 40,000 to 8,000, the depth
    prepass 0.35 to 0.11 ms, shading 1.44 to 1.06 ms. `COOKED_VERSION` 5. The valley's frame: 3.1 ms at 720p,
    4.2 ms at 1080p, 5.8 ms at 1440p.
  - Measured and left: GI sampling in shading is 0.46 ms at 1080p, near what eight probes a pixel cost; reading it
    at half resolution would lose normal maps' detail in shade. The depth prepass, which ambient occlusion,
    contact shadows and reflections bring, saves 0.75 ms of shading overdraw on its own.
  - The ray tracing scene's top level is built only when its instances or the meshes' bottom levels changed since
    that frame slot's last build (`Assets::bottom_level_changes`), so a still level skips its build and the
    barrier after it: the valley 4.2 to 3.8 ms at 1080p.
  - The coarse GI cascade refreshes every sixteenth frame rather than every fourth: it lights only the distance,
    where a change shows late anyway, and the fine cascade still lights what is near (a carried torch).
  - The depth prepass writes each pixel's roughness to an R8 target, so screen-space reflections skip pixels too
    rough to reflect without reading their material: 0.17 to 0.05 ms.
  - Fog integration is a compute pass, a thread a column of froxels walking its 64 slices once, rather than a
    pixel a froxel adding up every slice in front of it again: 0.11 to 0.02 ms. The valley: 3.6 ms at 1080p.
- **Ray-traced reflections:** where the GPU has ray tracing and the GI traces its scene, the reflections pass traces
  each smooth pixel's mirror ray through the GI's top level (`rayReflectionsFragment` in `shaders/ddgi.slang`, half
  resolution, built only with the hardware variant) and lights what it meets as the GI's rays do, textures at a mip
  by distance; misses take the sky. The depth passes' R8 roughness target became `SURFACE_FORMAT`
  (A2B10G10R10: an octahedral normal, normal map and all, and roughness), as depth-rebuilt normals faceted a chrome
  ball's reflection. 0.13 ms on the Sponza demo's chrome ball at 960×540. Screen-space reflections stay for GPUs
  without ray tracing.
- **Bounced light that goes out with its lamp:** a probe texel's blend keeps less of its last value the more its
  light changed (`DDGI_CHANGE`, RTXGI's irradiance threshold), and far less when it fell (`DDGI_FALL`, 12 to 30%):
  each ray's hit takes light from the probes' last values, so in a pale room the bounce fed itself and lingered for
  seconds after its lamp went out. A grey room's bounce is gone within a third of a second; a lit room's still
  light is within 0.1% of before, with no visible flicker. The blend follows each texel's running change
  (`DDGI_TREND`, kept in the light's alpha), not one frame's: in Sponza, lit by candles, a frame's rays swung past
  the thresholds and the walls flickered (each pixel's spread over 120 still frames 1.37 levels, against 0.83
  with a fixed blend). Only falls are taken quickly: a rise taken at once fed itself as a fall did, and the
  corridor round the demo's neon tube surged to twice as bright for eight frames at a time. Each ray's light is
  capped (`DDGI_RAY_MOST`, 16 by its brightest channel): the tube lit its own glass from 4 cm, and whether a
  probe's rays met that sliver changed as they turned and as probes moved. Over 900 editor frames of the corridor
  the metered brightness now stays within 3% (it swung fourfold), and still frames spread 0.83. Then the walls by
  the neon tube still shimmered: the noise left in each probe update. Measured as each pixel's spread over 60 still
  editor frames at one exposure: 0.37 without GI, 0.42 with the probes' light frozen, 0.52 at 128 rays and 0.95,
  0.45 at 256 rays and `DDGI_KEEP` 0.97 (chosen: 0.44 ms more at 1080p; 128 rays at 0.98 gave 0.46 for nothing but
  let new light in far slower). Probes held still, no visibility test, the smooth normal, and fog or reflections
  off each changed nothing; the few edge pixels that flicker hardest are there without GI too. Those went with TAA
  keeping more of last frame by default (`taa_history` 0.9 to 0.97, eased off as before where things move fast):
  pixels flickering hard 57 to 17, the spread 0.45 to 0.36, under what GI-less frames showed at 0.9. And the
  probes' light is kept and blended raised to 1/5 (`DDGI_GAMMA`, as RTXGI does, Majercik et al. 2021), so a few
  rays that meet a bright sliver move a probe little: the spread 0.36 to 0.35, the picture 1% darker.
- **Shadow distance in the lighting:** `[sun] shadow_distance` (80 m by default, 5 to 1000) and `shadow_split` (0.85,
  0 even to 1 logarithmic) in lighting files, on `SunLook`, and on the Lighting page's Sun tab as Shadow distance
  and Cascade split; the four cascades fit them (`shadows::cascades`). Unit tests for the cascades and the file.
- **Reflections at full resolution:** the reflections pass traced half resolution, each 2×2 from a different one of
  its pixels each frame, as GTAO does, but nothing blended them, so a curved mirror's reflection changed every frame by
  more than TAA's clamp lets through: the chrome ball showed dots cycling with the jitter when the camera stopped (108
  of its pixels, 2 without reflections). Blending them over frames at full resolution (reprojected by the surface,
  then by the reflected point, as far behind the mirror as the ray went) cut that to 3 but, moving, the reflection
  still broke into blocks and smears. Now every pixel traces its own ray (`level` 0): 5 such pixels still, crisp
  moving; 0.98 ms at 1080p in the Sponza demo, against 0.36 ms at half resolution. A reflection that meets the
  back of something shows it lit as its front, as the GI's rays already light it, rather than black: curtains and
  cards of ivy are sheets, and black there left dark patches over the chrome ball (thousands of pixels a frame, found
  by painting them magenta). One that meets the inside of the surface it left, within 5 cm (`REFLECTION_SELF`), as
  from a coarse LOD's facet just inside the full one the rays are traced against, carries on past it.
- **Mirrors that do not crawl or streak:** a reflection's textures are read at the mip its pixel's ray cone covers
  where it lands (Akenine-Möller et al. 2019): the pixel's width on the surface and how fast the reflection turns
  from pixel to pixel, from screen derivatives, times how far the ray went (`REFLECTION_TEXELS_PER_METRE` 512). Read
  near full detail, the floor's grout and stains broke into dark dots and lines over the chrome ball that crawled as
  the camera moved. And TAA keeps less history on mirrors while the camera moves (`mirrorKeep` in `post.slang`: down
  to 0.4 of it, by the depth passes' roughness and `post.camera_motion`): its history follows the surface, but a
  reflection moves as what it shows, so a quick move dragged the old reflection across the new in dark streaks.
  Still, mirrors keep it all. The surroundings a surface reflects, from the probes where no traced or screen-space
  reflection covers it and blended under one by roughness, are looked up a probe's spacing out from the surface
  rather than half a spacing towards the camera: from just off the chrome ball, the probes round it were inside it
  or had it in their way, and dark smudges spaced like the probe grid moved over it as the camera did. The same
  held where a traced reflection lands: its probe light is looked up straight out from the surface it met, not back
  along the ray towards the ball (`ddgiShadeHit`'s `fromProbe`; a probe's own rays still look back towards it).
  And up to half the roughness past which reflections stop, a surface shows the traced or screen-space reflection
  alone, fading to its surroundings only over the rest: a chrome ball (roughness 0.05 of 0.6) took 8% of the
  surroundings' blotchier probe light, enough for a dark smudge over its reflected curtain.
- **GI that does not change as the camera walks up:** three cascades of probes, each twice as far apart as the last
  (`DDGI_CASCADES` 3, `DDGI_CASCADE_SCALE` 2), rather than two four times apart. Past the fine grid's sixteen metres,
  probes four metres apart smeared the neon tube's light down Sponza's corridor, and it changed before the camera as
  the fine grid took over (a probe spacing of 2 moved the change out, which showed the cause). Shading blends from
  the nearest covering cascade outwards; the middle one refreshes an eighth of its probes a frame. Same reach, to
  64 m; 0.29 ms more at 1080p (rays 0.57 to 0.80 ms, update 0.38 to 0.43 ms); flicker unchanged.
- **A model as one Obj:** a model of several parts placed in a scene is one Obj with a Model Renderer (`ModelRenderer`
  in voxear_render: shared parts, each a mesh, material and place in the Obj's space), not an Obj per part. Each part
  is an instance of its own in extraction (`Owner::part`, motion tracked per part), so culling, LODs, shadows, the
  GI's rays and reflections take it as any mesh; picking tries each part's box. Scene files write `[obj.model]`
  (`ModelData`, kept as `ModelSource`); a reimport rebuilds the parts; in-use counting keeps its meshes, and Foliage's.
  Inspector: Model (picks another model), LOD bias, Parts, and **Unpack to Objs** in its menu, one undo step.
- **No NaN from a missing normal:** `normalizeOr` in `shading.slang`; a zero-length normal or tangent (some of
  Sponza's window frames, vases and plants) made NaN that bloom spread over the whole picture.
- ~~**Cheaper far away:**~~ done.
  - ~~LODs that fade into each other by dithering rather than popping, and grass and small plants that fade out
    by distance~~ done: `ditherLodFade` in `shading.slang`, and a Foliage's fade distance.
  - ~~Impostors for far trees~~ done: the first time a Foliage's plants are far enough, `impostors.rs` bakes the
    plant's LOD0 into a 1024² atlas of 8×8 hemi-octahedral pictures (colour, and normals in the plant's space),
    each an orthographic view of its bounding sphere, and makes a material of it (`MATERIAL_IMPOSTOR`). Past the
    distance a plant's instance becomes one on a two-sided quad (`INSTANCE_IMPOSTOR`, no shadow, left out of the
    GI's rays) that `shaders/impostor.slang` turns to the picture taken from nearest the camera's side, lit by its
    baked normals with the plant's tint and seasons. Foliage's `impostors`: `auto` (plants 2 m across or larger,
    from 40 m or a third of the draw distance), `off`, or `from` `impostor_distance`; Inspector, scene files. GPU
    test: a leaning spire and its impostor cover the same pixels, lit alike.
  - ~~Shadows for foliage drawn from cheaper LODs~~ done: plants (a Foliage's, or anything with a foliage material)
    pick their shadow's LOD at four times the error (`PLANT_SHADOW_COARSER`); a Foliage's shadow distance already
    leaves far grass without one. The valley's shadows 0.25 to 0.19 ms, their meshlets 6,700 to 3,000.
- ~~**Wind:**~~ done: a Wind Zone component (strength, gusts, gust size and speed, turbulence) blowing along its
  Obj's +Z over the level. `shaders/wind.slang` moves every vertex in the forward, depth, shadow and mesh-shader
  passes, and last frame's for motion vectors: plants bend from their pivot up by height (from the mesh's
  bounds) and lean downwind on an arc, sway at a phase of their own, and their leaves flutter along their
  normals; gusts are two octaves of value noise drifting downwind, so a field shows waves. Materials have
  `wind_bend` and `wind_flutter`, 1 for foliage unless written; culling widens a moving plant's sphere. Editor:
  Wind Zone component with arrows; material inspector Wind bend and Leaf flutter. Masks for branch sway apart
  from the trunk came with converting plants, below.
- ~~**Pushing through it:**~~ done: a Foliage Interaction component (radius, strength). The 16 pushers nearest the
  camera go to the frame; a persistent 128×128 grid of half-metre cells round the camera (toroidal, as the GI's
  probes) holds a push each, and **Foliage pushes** springs every cell back (to a third in 0.8 s) and stamps the
  strongest push outwards from each pusher. `wind.slang` reads it at each vertex, blended over four cells, and
  bends the plant away from the ground up, on an arc, with or without wind. GPU test: a pole leans from a pusher
  beside it and stands again once it has gone.
- ~~**Plants of cubes, leaves of blocks, and characters:**~~ done.
  - A box model has a `wind_bend` (the Model window's Inspector, under Model; `MaterialDesc::wind_bend` on its
    material): it bends in the wind and from pushes as any plant, with no flutter, which would part its cubes'
    faces, and masks of its own (`sway_masks`) that sway what reaches out from over its foot. The starter plants
    have theirs: a tuft 2, a flower 1.5, a bush 0.8, trees 0.25 to 0.35, a rock 0.
  - A block **sways** where its `.block` says so or one of its materials bends in the wind (`BlockKind::sways`,
    read where the world is resolved, as `cutout` is). The mesher keeps such a block's faces a block each and
    marks, in four spare bits of a quad's first word, which corners no still block touches
    (`mesh::swaying_corners`); `blockSway` in `shaders/blocks.slang` moves those, by the gust over them and at a
    phase hashed from the corner's own whole-number place, in the shaded, depth and shadow passes, with last
    frame's for motion. Every face at a corner moves it alike and held corners stay, so nothing parts. Only the
    world's first level sways. The face's picture and its bounced light are read where it stands.
  - A block has a **Shape** (`block::BlockShape`, a dropdown in its Inspector): Cube, Bushy or Vine.
    - **Bushy leaves:** a bushy block that meets open air has three sheets of leaves crossed through its middle,
      nearly twice the block's width, thinning out cell by cell to a ragged edge, so a crown of blocks is a soft
      mass. They are loose quads in the chunk's own pool (`ChunkMesh::loose`, facing 6), two words each, drawn
      from both sides by one quad whose corners `loosePoint` takes the other way round from behind; drawn with
      the block's cut-out picture, or as small square leaves from whole-number hashes (`blockSheetLook`), the
      cube's own faces alike (`blockLeafShade`). Their corners sway with the cube corner nearest each. Out to 160
      blocks from the camera.
    - **Vines:** a vine block is no ground (`is_ground`): a sheet against each block of ground beside it, or two
      crossed sheets where it hangs free (loose quads of facing 7), strands and leaves with no picture. A biome
      hangs them under ledges, overhangs and cave roofs (`[vines]` in a `.biome`, a Vines part in its Inspector,
      `hang_vines`), each column from its own blocks alone; a `.voxplant` with `vines` grows them up its trunk and
      under its crown. The wet starter biomes have them, of a Vine block made with their ground's.
    - Tests: the mesher (sheets a block, which corners sway, a vine clinging and hanging, water beside a vine),
      the block file, the generator (vines only in open air under ground, the same from any column, by amount and
      depth), a tree's vines, and GPU pictures of a tree of blocks with cube, bushy and pictured leaves and with
      vines, still and in the wind. Manual: Blocks (Bushy leaves, Vines), Biomes (Vines), Wind.
    - Not done: climbing a vine (the Character Controller has no ladders), a vine falling when what holds it is
      dug away, vines in a Voxel Terrain, tufts in the far rings, light through leaves.
  - Every Obj with a Character Controller pushes foliage with nothing set up (`voxear_engine::walkers` notes them
    in `voxear_render::Walkers` each tick; a Foliage Interaction of its own takes its place).
  - The weather's wind blows in a level with no Wind Zone (`WeatherAmounts::wind_alone`), along +X as clouds
    drift there, for plants and particles alike.
  - **Solid plants:** a Foliage's **Collider** is None, Trunk or Box (`Trunk::solid`, `box = [x, y, z]` in a
    scene's `[obj.foliage.trunk]`): a box standing on the ground, sized, turned and leaning with each plant, for
    rocks, stumps and crates. Picking Box fits it to the plant's model. The starter rock has one.
  - A cooked model keeps its materials' wind bend and flutter (`COOKED_VERSION` 13), so a built game's plants of
    cubes bend too.
  - A block's face drawn with its colour alone is matt (roughness 1, where it was the default 0.5 and shone).
  - Tests: the mesher's free and held corners; GPU pictures of a pine leaning in a wind, a tuft pushed over by a
    walker, a rock that does neither, and a tree of blocks whose leaves stir while its trunk and ground stay
    still; a ray meeting a rock's box, turned and sized; the Model window's Wind bend typed, saved and undone.
  - Later: a collider of a plant's own cubes rather than a box.
- ~~**Foliage moving in worlds of blocks:**~~ done: grass, flowers, bushes and leaves sway on a fair day and part
  round whoever walks through them, with nothing set up.
  - **How plants move, the game over** (`voxear_render::FoliageMotion`, `[foliage]` in `voxear.toml`, Project
    Settings ▸ Foliage with tooltips, `project.set key=foliage.*` for `vox editor call` and `vox mcp`): a fair day's
    `wind` (0.5, a light breeze, where a level has no Wind Zone; the weather blows harder on top, so a storm tosses
    them), `bend` (× every plant's own), `interaction`, and under Advanced `push` (×) and `spring` (seconds). C#:
    `Foliage.Wind`, `Foliage.Bend`, `Foliage.Interaction`, `Foliage.Motion` (a `FoliageMotion` at once) and
    `Foliage.Blowing`, the wind plants feel now (API 93). The editor's Play, builds and `vox render` take it.
    `wind::plants_wind` works out the frame's wind; the sea keeps the Wind Zone's or the weather's.
  - **Pushes keep their height:** each cell of the push grid holds the pusher's height and reach (16 bytes a cell).
    A plant takes a push where it is rooted within the pusher's radius and a metre and a half above or below it,
    bends as far up as the push reaches and is carried along above (`foliagePush`'s `reach`); a plant over 1.5 m
    reads it at its stem, not at each vertex, so a crown over a walker no longer parts round them, and a field
    under a bridge is left alone.
  - **Leaf blocks are pushed** (`blockSway`): a swaying corner moves away from what stands at its height, a third
    of a block at a push of 1, wind and push together at most under half a block, × the bend.
  - **Plants of cubes bend whole** (`MATERIAL_PIXELS`): every vertex as far as its height says, pushed by what is
    at the plant's foot, with no branch masks; a box model that bends is meshed with no face taller than a cube
    (`voxels::build`), so its layers slide over each other and nothing parts (`COOKED_VERSION` 16).
  - **Shadows:** a swaying plant reads the sun's virtual shadow pages, which hold it at rest, where it stands
    (`VertexOut::moved` now carries the sway, read for the GI's light too), so its shadow on itself moves with it;
    cascades draw it swayed. A float3 more to interpolate cost the block pass 0.3–0.4 ms, so none was added.
  - **Cost**, CubeGame's spawn meadow at 1920×1080 on the RTX 3070, least of 60 frames a pass: the passes add up
    to 10.38 ms on master, 10.43 with plants' motion off and 10.48 on: the meshes' pass +0.10 ms (0.04 of it a
    bending plant's faces a cube tall, 0.06 the wind and pushes), their depth +0.02, the blocks' passes no
    change, Foliage pushes 0.004 ms. Two runs of master's whole frame differ by 0.5 ms on the shared GPU.
  - The wind's hash is whole-number (`windHash`), not a sine's, which cut gusts along cell borders on some GPUs.
  - `vox upgrade` gives a starter plant written before plants bent its bend, where it is unchanged since.
  - Tests: the fair day's breeze rising through rain to a storm, a Wind Zone in its place, pushes off and harder,
    the bounds, scripts' numbers, `vox upgrade`'s bend, starter plants' faces no taller than a cube; GPU pictures of
    a tuft stirred by a fair day's wind, held by bend 0 and moving further at bend 2, a tuft left alone by someone
    on a bridge over it and by someone beside it with interaction off, and a bush of leaf blocks parting round
    someone standing in it while a crown over them stays still.
- ~~**Seasons and variation:**~~ done: a Seasons component (the level's first) with `time_of_year` from 0 to 4
  (spring, summer, autumn, winter, spring), each season's look (`color`, `color_amount`, `snow`), `variation`,
  `patch_size`, `dryness` and `dry_color`, and `wetness`; defaults leave plants as made at summer.
  `shaders/seasons.slang`: per plant, by noise at its origin, the year runs up to half a season early or late, and
  leaves turn redder or yellower and dry in patches; a season's colour replaces the material's, keeping its
  texture's light and dark. Plants (foliage, or anything with wind) take snow from above and darken and shine when
  wet, in the depth pass's roughness too. Materials' `leaves`: `turn` or `stay` (pines), `MATERIAL_LEAVES_STAY`.
  (Leaves first fell a triangle at a time towards winter; it read as broken meshes, so leaves stay on.) Editor: Add
  Component, the Inspector showing the look of the season the year is nearest under a Season choice, undo, copy
  and paste, prefabs; a Leaves choice in the material Inspector. C#: `Seasons.TimeOfYear`, `Seasons.Season`,
  `Seasons.Exists`. Seasons reach the GI's rays and ray-traced reflections (`ddgiShadeHit`), and `ground_cover` lays
  the snow and wetness on what is not a plant.
- ~~**Glow:**~~ done: materials' `glow` (`steady`, `pulse`, `breathe`, `flicker`) and `glow_speed` move their emission
  (`shaders/glow.slang`, two bits of the material's flags and its spare float), each Obj or plant at its own moment by
  where it stands; the GI's rays see the same, so the light glowing plants bounce moves with them. Fields that do
  nothing hide in the material Inspector (glow speed, leaves, IOR).
- **Placing it:** moved to M8, Terrain, to be built with terrain's scatter layers.
- ~~**Converting plants:**~~ done: `Vertex` gains `wind` (four bytes: leaf flutter, phase, branch sway, unused;
  `NO_WIND_MASKS` moves a plant as before), so 52 bytes, `COOKED_VERSION` 6. A model's Import Settings choose
  **Wind masks** (`ModelImport::wind_masks`): none, from vertex colours (glTF `COLOR_0`, FBX vertex colours;
  CryEngine and Unreal's red flutter, green phase, blue branch), or generated from the shape
  (`mesh_tools::generate_wind_masks`: pieces joined by triangles or shared positions; those under a fifth of the
  plant's size, not the widest, are leaves that flutter at a phase of their own and sway with the branch they hang
  from, by their centre's reach from the trunk; the rest sway by their own reach, eased in, without flutter).
  `wind.slang` scales flutter by the mask, offsets phases, and sways branches downwind and bobbing
  (`WIND_BRANCH`). Unit tests for generation and the settings; GPU test: a pole's masked top sways further
  downwind, its foot still. The foliage shading's needs (normals, foliage materials) were already met by import.
- **Dense plants of cubes**, in stages: the research, measured limits and plan are in
  [docs/research/vegetation.md](research/vegetation.md). Measured in a CubeGame meadow at 1920×1080 on the RTX 3070,
  least of 60 frames, the meshes' depth and shading passes less a run with no plants: three grass tufts a block to
  60 m (7,430 on screen) went from 3.67 to 2.10 ms with stages 1 and 2, their meshlets from 85,100 to 46,200; twelve
  a block to 90 m (42,900 on screen) from 18.8 to 8.9 ms, meshlets 434,000 to 182,000; those tufts' shadows from
  1.17 to 0.51 ms.
  - [x] **Blocky LODs for plants** (`BoxModel::plant_lods`, `voxels::halved`): a box model of one bone with
    sculpted boxes gets coarser LODs of its cubes halved each way, a larger cube where at least a quarter of the
    eight it stands for are, in their commonest colour, so thin blades become thicker ones; drawn from the
    vertices after the full mesh's, from where their cubes are six pixels across (`PLANT_LOD_CUBE_PIXELS`), until
    a LOD saves under 15%. A tuft is 180, 86, 26 and 10 triangles, a bush 752 to 10, the tree 4,064 to 10. The
    dithered LOD fade and plants' coarser shadow LOD (`PLANT_SHADOW_COARSER`) now work for them. Tried at ten
    pixels: 1.89 and 6.0 ms in the two meadows above, but the middle distance read visibly chunkier.
  - [x] **Parts that sway whole** (`wholeOffset` in `shaders/wind.slang`, `voxels::parts`): a plant of cubes leans
    from the ground as one sheared solid (`leantWhole`: across by height, down as keeps each upright line its
    length, at most about 37°), and each part, a run of cubes joined face to face such as a blade, sways sheared
    about its own foot at a phase of its own; its vertices' wind word holds the part's foot in sixteenths of a
    metre, its phase and its sway. Every move is linear in place, so faces are merged up their height again
    (the rule that a bending plant's faces stay one cube tall is gone), and a plant's bottoms on the ground are
    left out. A tuft went from about 140 faces in 10 meshlets to 90 in 6. `windOffset` takes the instance's scale.
    `COOKED_VERSION` 19.
  - [x] **Ground cover grown on the GPU** (`grass::ground_cover_jobs`, `groundCoverScatter` in `shaders/grass.slang`,
    `blocks::ground_cover_kinds`): a `.block` lists `[[ground_cover]]` rows (a model, `density` up to 8 a block,
    `scale`, `draw_distance`), the Block Inspector's **Ground Cover** section with a plant picker. A world's kinds
    are `BlockLook::ground_cover`, each with the surfaces of the tops that grow it, a top and its twin; blocks
    growing the same plant alike share a kind. Each view lists its own chunks' runs of faces looking up, and of
    blocks of parts, within reach and in the frustum; the scatter takes a workgroup to an eighth of a chunk's, and
    grows plants on every block of each face whose surface carries the kind (a face another block creeps over is
    one block, and a quad drawn over it none), and on slabs' tops at their height, hashed from the block, turned by
    quarter turns. Plants go through the terrain grass's runs, rings, LODs, wind, pushes and trodden ground
    (springing back over 3 s); ground cover draws cull backs (`cover_depth`, `cover_forward`). Nothing is kept,
    saved or sent; plants go the frame a block covers them. The infinite-world template's Grass and Wild Grass
    grow the Grass Tuft at 1.5 a block, in place of its scene's Grass Tuft Foliage. `blocks.get` and the block's
    JSON list `ground_cover`. Not in C#, which has no model type to name the plant by. Measured as above (the GPU
    held at 99% by an open editor, so frames are rough): three a block to 60 m 1.70 ms GPU (scatter 0.19, depth
    0.48, shading 1.04), slabs covered too, against 1.75 ms for Foliage's tufts with slabs bare and their
    instances; three to 90 m 1.86 ms; eight to 90 m 3.78 ms, past what Foliage's 64K instances hold; no renderer
    CPU per plant. Drawing both sides, as terrain grass does, cost 1.98 and 4.80 ms.
  - [x] Cheaper instances for placed plants. Each view keeps every Foliage's plants on the GPU as 32-byte records
    (place, size, a turn in four 16-bit parts, tint) in one pool, written only when a Foliage is built again or
    plants are cut down; each frame the gather sends only chunks, as jobs of at most 1,024 plants with each
    Foliage's matrix, mesh, material, fades and impostor, and the **Plants** pass writes their instances (and swaps
    in impostors past their distance) after the Objs', where the cull takes them. Plants have their own cap,
    131,072 a view besides the 65,536 Objs, and skip the CPU's per-instance work (glass sort, baked light, motion,
    shadow tracking, upload). A chunk out of view is left out unless its shadow, thrown along the sun, reaches into
    the view; one that starts casting is a change to the sun's kept pages. Frames that trace plants on the CPU (a
    reflection probe's capture, a light bake) still make them as instances; `vox render --plants-on-cpu` and
    `ViewOptions::plants_on_gpu` do so always, to compare, and `foliage.stats`, the Profiler and `vox render` say
    which. Measured in the stress scene with one build, plants made on the CPU against on the GPU (least of 60
    frames; median in brackets): the 60,000 crops, 54,665 plants sent, renderer CPU 4.29 ms (4.79) to 0.56 ms
    (1.02), the gather 1.68 to 0.23 ms; the meadow, 22,080 sent, 1.69 to 1.11 ms; the GPU frame the same (9.1 and
    5.1 ms; the Plants pass 0.24 ms for the crops). The pictures match but for a few dozen edge pixels in two
    million, with the same plants drawn at each LOD and as impostors. Tests: a plant's record read back as the
    shader reads it, the pool's blocks taken and joined, a chunk behind the camera kept only while its shadow falls
    into view; on the GPU, plants made on the GPU and the CPU look the same in a turned and stretched Foliage, a
    wall of 102,400 plants drawn past the Objs' cap, and the counts in both ways.
  - [x] Voxel impostors for bushes and trees. A plant of cubes keeps its cubes as one grid when cooked
    (`PlantCubes`, a byte a cell, a bit for each 4³ block); past where its impostors start (Auto: 30 m, any
    size) each plant is a box whose pixels walk the grid to the first cube and write its depth, in the depth,
    opaque, cascade and virtual-page passes, lit, swayed and tinted as the mesh. Pictures take over only where a
    cube is smaller than a pixel. Foliage's **Voxel impostors** (`voxel_impostors`, `VoxelImpostors` in C#).
    Tests: the grid holds every cube where its mesh has it (four starter plants), its words, the list's casters first,
    the Inspector row, and on the GPU an impostor covering the tree's pixels from five sides, with no pixel the
    shading leaves black, and shading itself from the sunlit sides. Measured in a grove of the stress scene's Bush and
    Tree, about 2,000 trees and 3,000 bushes within their 150 m (1920×1080, least of 60 frames): standing, the GPU
    frame 5.06 → 4.07 ms, the impostors' depth and opaque passes 0.99 ms for 2,370 of them, foliage CPU
    0.19 → 0.08 ms; flying through at 8 m/s, 3.46 → 3.54 ms, the impostors 0.62 ms (measured before plants were made
    on the GPU; with them, a chunk reaching where plants are voxel impostors is still made on the CPU).
  - [x] Plant shadows by tier. Mesh plants cast through a simpler LOD, voxel impostors by walking their grid toward
    the sun, pictures none; each Foliage's shadow distance says which may, and Project Settings' **Plant shadows**
    (`[foliage] shadow_budget`, 4096; `Foliage.ShadowBudget`; `foliage.set`'s `shadow_budget`) how many, the nearest
    kept: the frame's own plants one by one, those the GPU makes a chunk at a time by its middle. `foliage.set`
    turns Foliages' voxel impostors on and off and `foliage.stats` counts them. Ground cover casts none: the ground
    under it is shaded by how thickly it grows (`BLOCK_COVER_SHADE`). Contact shadows are on by default in every
    world, blocks too. Tests: the budget keeps the nearest plants and chunks, its setting, script number and link
    call, contact shadows on, and on the GPU the ground under ground cover shaded. Measured in the grove before plants
    were made on the GPU: all its plants' shadows, drawn into the sun's virtual pages, 0.12 ms a frame flying through
    (least 0.03), the same with no budget, as under 4,096 cast there. In the infinite-world template the swaying
    leaves' block shadows are traced in the blocks' shading, not drawn: still leaves (`bend = 0`) take 0.33 ms off the
    flight's block shading (6.79 → 6.46 ms) and nothing off its shadow passes. A chunk that stops casting, by any of
    those or its plants taken away or its Foliage gone, has its shadow drawn out of the sun's kept pages, as one that
    starts has it drawn in; before, the shadow stayed there until something else on those pages changed (tested on
    the GPU, made on the GPU and on the CPU).
  - [x] Far grass from the ground's small-cube relief. A world's ground cover colours its blocks' tops past its draw
    distance as a Foliage's grown plants do (its model's colour, density by its mesh's side); as the clumps fade, that
    share of a top's small cubes (0.55 at the thickest) stand at the face in the plant's colour and the rest sink, and
    where the small cubes are too small or the world has none, cells an eighth of a block across stand in the same
    share. The clump edge in the template's meadow came from its Flower, Bush and Rock growers: the ground took the
    covers' colour from the nearest fade's start to the furthest draw distance, 48 to 120 m, so where the tufts ended
    at 60 m it had a sixth of it. Each cover's fade now counts as much as it covers (`grown_plants::cover_fade`), so
    the tufts' sets it; the ground cover thins over the last two fifths of its draw distance, not the last fifth; the
    plants hide the ground from above as much as they show of their side; their colour far off is 1.3 times their
    model's, as they are seen lit; and patches half a block across are up to 30% lighter or darker till they shrink
    under a pixel. Just inside the edge the far colour, drawn alone, is (51, 83, 34) against the clumps' (50, 83, 28);
    it was (50, 75, 35). In enlarged crops of the meadow, still and flown over low, the clumps thin into the ground
    with no edge. The foot of each step's side takes the colour too, as the plants on the step in front would hide
    it, so a stepped slope past the grass is not striped with bare sides. Tested on the GPU in a meadow with and
    without small cubes, and on steps past the grass.
  - [x] A vegetation stress scene and `foliage.stats`/`foliage.set`. `samples/Stress`'s Vegetation level: a meadow
    (tufts 3 a square metre over 160 m, flowers, daisies, tall grass), a field of 60,000 crops in 150 rows, and a
    forest (trees, pines, bushes, ferns, undergrowth), each 500 m from the next, with a camera over each and one that
    flies over the meadow at 8 m/s. `tools/vegetation-perf.py --vox <a release vox>` renders each at 1080p and takes
    each pass's least over 60 frames (depth, shading, shadows) and the renderer's CPU (`Record Passes`, and
    `Foliage` within it), `--save` and `--compare` for before and after. The gather counts what it kept and sent,
    the cull what the GPU drew of plants by LOD, as impostors and in shadows (`RenderStats::plants`); the editor
    shows them as Profiler rows and gives them by `foliage.stats` and with each `profiler.frames` frame, `vox
    render` prints them, and C# reads `Foliage.Stats`. `foliage.set` changes one or every Foliage's distances and
    impostors as a step to undo, and how plants move. The meadow before cheaper instances: 9.53 ms GPU (depth 1.40,
    shading 4.27, shadows 2.00), the gather 0.98 ms of the CPU; 197,930 plants kept, 22,080 sent, 15,798 drawn.
    Tests: the gather's and the GPU's counts (kept, sent, cut down, out of reach), `foliage.stats` and
    `foliage.set` over the link, set and undone, the script numbers, C#'s `Foliage.Stats` with no engine.
  - Tests (ground cover): the `.block` rows written and read back and drawn otherwise; a world's kinds and their
    surfaces (shared, held to 8, never stone or sides); the Inspector's rows; a GPU picture of flowers on grass
    and on slabs of grass, none under stone laid over it, none where the block grows nothing.
  - Tests: unit tests of the parts (feet, phases, merged faces, no bottom on the ground), halving (thin blades
    kept, lone cubes gone, commonest colour, odd sides), and every starter plant's LODs (fewer triangles, further
    off, bound to the bone; none for a model of more bones); the GPU tests of plants of cubes in wind and pushes.

## Water ✅ (done)

The sea, lakes, rivers and lava, built in. Manual: `manual/Water`.

- **Ocean** (`voxear_render::ocean`, `water.rs`, `shaders/water.slang`): FFT over dual JONSWAP spectra
  (swell and wind sea), six cascades of 256² over tiles from 1031 m down to 1.13 m, each its own band of waves,
  summed by a groupshared radix-2 inverse FFT into movement, folding and slopes with mips. Weather presets (Calm,
  Normal, Stormy, Custom), Wave scale (taller without folding harder), choppiness, and a colour blend of deep water and
  light through the crests. A clipmap of 12 rings round the camera, morphing at their edges. Glints over slope-variance
  roughness, refraction and Beer–Lambert absorption over a copy of the scene and its depth, written to depth and
  velocity. Changing Wave scale or choppiness rebuilds nothing, as both are applied as the waves move; a new
  spectrum (weather, winds) takes a few milliseconds, its cascades built on threads.
- **Shores:** the ground under the sea captured round the camera from above and below, in four slices, its depth
  blurred over a few metres. Waves calm by that depth, the longest first, so they ease off over a drop-off rather than
  stepping into a wall, and a rock in deep water barely calms them. Water is cut away where the ground reaches down
  into it, and carries on under overhangs. Waves break into surf where they are about as tall as the water is deep.
  Refraction bends the view under the water by Snell's law.
- **Foam:** a simulation round the camera in rest space, made where crests break and where water surges against the
  ground, drifting downwind, running up the shore and draining back, spreading, and ageing from fresh froth to lace.
  Its look comes from a generated pattern of gradient noise: froth in clumps of fine bubbles, lace in thin streaks,
  bubble domes, standing up off the water near the camera with self-shadowing, flat further off.
- **Under the sea:** `underwaterSun` dims and tints lit surfaces with a caustic web, the under-water pass fogs the
  view by distance, absorbing a colour at a time and scattering all of them, with light shafts, a waterline that
  follows the waves, and drops on the lens after surfacing; it runs after the air's fog, so no haze shows under the
  water. The surface from below shows Snell's window and total internal reflection.
- **Quality:** the Ocean's costlier looks (Shores, Foam Trails, 3D Foam, Light Bending, Light Shafts, Wet Lens, Fine
  Ripples) each turn off in the Inspector or from C# as `Water.Features`, skipping their passes.
- **Pools and Dry Areas** (`water_bodies.rs`): a Pool is water (or lava) over a box at its Obj's height, its walls
  and bottom drawn as walls of water, below the sea dry to it, with as much of the sea's swell as it says. A Dry
  Area (box, ball or capsule) is cut out of every surface per pixel, its sides walls of water. A Dry Area shaped as a
  closed mesh, its own or its Obj's Mesh Renderer's, keeps a hull dry exactly: each frame the meshes are drawn into
  a mask of where they start and end along each pixel's view, which the water, the view under it and underwater
  lighting read. Its faces turned from the camera under the sea are walls of water where what lies behind is
  past the mesh: where a hole in the hull drawn round it opens onto the sea (`dryMeshWallFragment`). Test: a
  holed hull seen from inside, the hole a wall of water and the wall round it as it was.
- **Paths and Streams:** `voxear_scene::Path` (centripetal Catmull-Rom, widths per point), edited in the Scene view
  (`path_handles.rs`: drag, width, insert, extend, Shift-click to remove, one undo step each). A Stream samples its
  Path each frame into world points with Manning speed, rapids foam carried downstream and travel time; drawn as a
  strip, 16 quads across and four rows a point, with two-phase flow on the sea's finest cascades. Its look goes by
  how fast it runs: calm water near flat and glassy, its bed dappled with the caustics carried along with it and no
  foam on still shallows; faster water rougher and drawn out into streaks along the current; rapids raised into
  standing waves and churn (`streamSwell`, the strip and its shading alike), froth with broken edges and glints on
  their crests and clear green troughs, with fine spray the renderer adds as a particle system for each Stream with
  rapids (`streamSprayVertex`). What stands in fast water has a bow wave upstream, a white collar, and a wake that
  spreads downstream in a V with a trail of white down its middle, and water fast over a shallow bed breaks white:
  all found in the picture's depth behind the water, a few places straight upstream, out along each arm of the V,
  and just downstream (`streamWake`). Tests: rapids white and the level stretch not, calm smooth against fast rough, white
  water below a rock in fast water and none in calm, spray gathered only for rapids.
- **Lava:** Pools and Streams of lava glow by Planck's law: yellow-white only where it has just welled up, orange
  across a lead, deep red against the crust. A skin sets on molten rock in small cells with bright seams; crust forms
  in plates, each from its middle out, on a lattice of three ways so they meet three at a corner, their edges
  wandering. The plates stand above the molten rock between them, which is seen down into past the near plate's
  edge (`lavaInto`, followed across the plates as they are, round corners and where gaps join); gaps narrow as it
  cools to leads in some stretches and cracks in most, and crust breaks up in places into smaller pieces with dull
  red cracks between. Crust is thick and ropey: folded round each plate's rim, the rim proud, each plate leaning its
  own way. Molten rock heaves in slow swells (`lavaHeave`, the surface's points and its shading alike) and its skin
  folds against the crust. A flow stands as high as it is deep with rounded sides and ends, crusts from its banks in
  on a molten channel, its plates placed by when the lava set out, with pahoehoe ropes bowed at the banks. A lake
  turns over in wandering patches a few metres across. Bubbles swell into domes, break the crust, burst and leave a
  ring that heals; a burst is a small explosion, up to 144 drops and clots in a spread of sizes that cool as they
  fly; vents spit one burst after another. All of it is worked out from place and time, alike on every machine: its
  cells' numbers are hashed in whole numbers (`lavaCell`), since numbers taken from a sine differ from one use to the
  next and left the noise broken along its lattice. Lava lights what is
  round it with rectangle lights the renderer adds, without shadows. Crusted at once under the sea. Tests: molten
  channel and crusted banks, plates against cracks, bubbles and spatter over time and none on a crusted lake, a
  wall lit by a lake.
- **Queries and Buoyancy:** `voxear_engine::water` keeps a CPU copy of the two longest cascades (the same waves, on
  every machine) and the Streams' points, for `Water.HeightAt`, `NormalAt`, `FlowAt`, `IsUnderwater` and
  `TrySample` in C#. Buoyancy pushes nine columns across a body's Collider up by how far each is under, with drag
  against the water's own movement as its waves carry it round, so floating things ride a storm's waves. The CPU
  finds the sea floor by casting down onto Colliders, so ground needs Colliders for floating things to feel it.
- **Wind:** an Ocean's Wind Source can be the level's Wind Zone, whose arrow and strength raise its wind sea; a
  changed wind eases over the Ocean's Transition, a step every quarter second, alike on every machine, and each frame
  in flight has its own spectrum buffer, so a new one never waits for the GPU. A Sphere or Box Wind Zone makes the
  sea's short waves inside it as rough as its strength, a calm bay or a squall, fading out over its falloff.
- **Stream mouths:** from where a Stream of water reaches the sea or a Pool, it becomes that water over ten metres,
  its surface easing to the water's height and waves and fading in from its banks; into the sea, it pours out a jet
  of foam. `Obj.Buoyancy` gives scripts a floating Obj's settings.
- **Streams meeting:** a Stream of water ending in another that runs on past it eases into it as a tributary, the
  river churning white below the join; two ending in each other meet head on, fading into each other, both churning.
- **Bilges:** a Dry Area's Bilge is water standing in it, level as its hull rocks: a Pool over the box round it
  that keeps to the Dry Area's inside, with no walls. Scripts reach it through `Obj.DryArea`: its Bilge set as a
  depth or a share of the hold each frame, as a hold floods, and switched off and on; what floats in another Obj's
  Dry Area floats on its Bilge, a boat still on the sea round its own; a shallow Bilge lies clear on its floor, its
  ripples calming as it thins, with no surf.
- **Indoors:** the sea's floor counts ground only up to 4 m over its surface, so it runs on under roofs and arches;
  walls, drawn as lines from straight above as they show edge on, stop its waves and the blur of its depth; over flat
  shallows, which the waves broke before reaching, as a flooded floor, it lies near still; and it mirrors what is on
  screen round it, walked across the picture, before the probes' light.
- **Lamps:** their glints on the water and their light in its own colour; under it, their glow in the water along
  the view (each lamp's light added up exactly along it), and their light dimmed by the water on its way to what
  they light.
- **Spray and splashes:** an Ocean's Spray throws drops off where its foam is fresh, breaking crests and surf, as a
  particle system the renderer adds of itself (`sprayVertex`): each drop tries a few places in a square tiled over
  the sea round the camera, so drops stay put as it moves. A body that goes into the water fast enough, floating or
  not, throws up a burst of drops, as big as it is fast and wide, cleared once they have fallen (`water::splash`);
  one that ploughs through half in it throws up smaller ones as it goes; lava throws up blobs of molten rock.
  `Water.Splash` makes one from C#.
- **Trails** (`water_trails.rs`, `shaders/water_trails.slang`, `voxear_engine::water_trails`): what moves on water
  leaves a wake. A swimmer leaves ripples and a short trail of foam, and rings spread from it as it treads water; a
  boat, or anything moving across the water, a V of waves that spreads out and fades, narrower the faster it goes,
  with white water down its middle; rings where something goes in or comes out. A wave equation over a square round
  each view's camera, its texels holding the world's cells modulo its size so it scrolls with nothing moved, stirred
  by every body that cuts the surface pushing the water out of where it now is and letting it back where it was (so
  only what moves against the water stirs it), a swimmer's strokes and a boat's pitching putting chevrons in the V;
  carried down rivers by a grid of the current the engine keeps round the viewer. Every water surface reads it: the sea,
  Pools, Streams and worlds of blocks' water. Blocky on worlds of blocks: the water stands in squares a quarter of a
  block across, stepping with the ripples, its foam a square at a time. Characters and bodies with a Collider stir
  the water with nothing set up; a **Water Wake** tunes or stops an Obj's (Size, Strength, Foam; C# `Obj.WaterWake`),
  and gives an Obj with no body one. Project Settings ▸ Graphics ▸ Water Trails: Quality (Off, Low, Medium, High:
  256 to 1024 texels a side), Area, Look (Match the Water, Smooth, Blocky), through `project.set` too. Tests: a
  swimmer's ripples and foam that fade, a boat's V spreading behind it, rings and foam where something drops in,
  ripples carried down a river, trails on a Pool and none with Quality Off, squares on a world of blocks, and what the
  passes cost: 0.016 ms at Medium and 0.058 ms at High on an RTX 3070 (the least of 60 frames at 1920×1080), the
  water's own pass no slower than frame-to-frame noise.

## M6 — Animation ✅ (done)

- [x] GPU skinning, and an Animator playing clips from any model file whose skeleton names its bones as the model's
  does, with root motion; a change of clip never pops (inertialisation). C#: `Obj.Animator` and `Obj.AddAnimator()`,
  its clip, speed, looping, `BlendTime` and root motion, `Play` and `Stop`; a script's field can name an Animator
- [x] motion matching: Motion Sets of states and their clips, the feature database, and a Motion Matcher that
  searches it for how the character is wanted to move and blends the best matches
- [x] Actions: clips played once over a state's, on the whole body or a part of it
- [x] rigs found on any skeleton (arms, hands, fingers, spine, head), and IK that reaches a hand, aims it and turns
  the spine
- [x] Bone Attachments, and bones read and posed from scripts after animation
- [x] the First-Person View: the camera in a body that is seen, with kick, glance and framing
- [x] state machines, blend trees and layers: Animation Graphs (`.animgraph`) an Animator plays in place of a clip,
  with number, switch and trigger parameters; layers over the whole body or a part of it, overriding or added, by a
  weight or a parameter; states of a clip or a 1D or 2D blend tree whose clips keep in step, sped by a parameter;
  transitions from a state or from any, with exit times and conditions, a trigger used up by the one it starts, and a
  change of state settled into as a change of clip is; root motion by the first layer's clips. Editor: Create ▸
  Animation Graph, its Inspector (parameters, layers, states, trees and transitions, states and parameters picked
  from the graph's own, renamed wherever named, what is wrong shown at the top, clips picked or dropped), and an
  Animator's Graph field with its parameters. C#: `AnimationGraph`, `Animator.Graph`, `Set`, `Trigger`, `Get`,
  `State`, `IsIn`, `GoTo`. Tools: `animation_graph.get`/`set`, `animator.get`/`set`/`trigger`/`go_to`. Tests: the
  file read and written, its problems, tree weights, trees in step, triggers used once, exit times, layers by mask
  and weight, additive layers, root travel by weight; an Animator walking and stopping by its parameters without a
  jump; the Inspector's names and renames; a tool making a graph and driving an Animator.
- [x] blend shapes: glTF morph targets and FBX blend shape channels come in by name, with clips' weight curves,
  and are cooked as one block of words a mesh that is copied straight to the GPU; skinning adds the shapes an Obj
  wears before its bones move it. An Obj's weights are set in its Model Renderer's Inspector (kept in the scene), by
  `ModelRenderer.SetBlendShape` in C#, by the clips an Animator or an Animation Graph plays, and by the
  `blend_shapes.get`/`set` tools. Tests: the block packed and read back, shapes carried through normals and lightmap
  UVs made again, a morph target and its clip read and cooked the same, a clip keying the weights alone and as a
  graph's state, and a bar drawn leaning by its shape, half and whole, cooked the same.
- [x] GPU crowd search: a Motion Set's feature database is uploaded once, and every Motion Matcher searching that
  frame is searched in one compute dispatch beside the frames, its answer used the next frame and blended as the CPU
  search blends it. **Search On** (Auto, CPU, GPU) in the Inspector, `MotionMatcher.SearchOn` in C#; Auto searches
  on the GPU out of the near tier or with 64 or more matchers playing, and on the CPU for one character, with no GPU,
  for a first search and on a flipped leg. `crowds.get` reports the search's counts and times.
- **GPU crowd search measured (2026-12-17).** Characters searching every 0.1 s, all on one frame of every six; CPU time
  for matching a frame, mean and most of 60 frames, test build: 100 characters 0.59 / 1.53 ms on the CPU search,
  0.49 / 0.62 ms on the GPU; 1,000 5.2 / 13.2 ms against 3.6 / 4.9 ms; 5,000 24.7 / 66.9 ms against 17.1 / 21.1 ms.
  The dispatch takes under 0.1 ms on the GPU. A Motion Matcher with no Motion Set had a new state each frame and
  started its search over every frame; its own clips' state is now kept. Tests: the GPU finding the CPU's best
  clip for 4,000 queries, a crowd on the GPU playing what its twins on the CPU play, Auto and GPU on the CPU with no
  GPU, and Search On read and set from a script.
- [x] crowds of box characters posed by their bones where they are drawn, and characters animated less often
  further from the camera (see Crowds under M9)
- **Clips that threw a limb out (2026-12-02).** An FBX walk fitted to a box character swung a leg out for a frame,
  twice a loop: a thigh's angle keyed from 177° to -179° was read angle by angle, nearly a whole turn between two
  keys. Across such keys the importer now turns the short way between them (`fbx_import::wrapped_spans`), and
  `COOKED_VERSION` 21 cooks such clips again. A fitted clip keeps each bone's turn on one side from frame to frame
  (`retarget::keep_signs`), and sampling between frames already took the short way. Tests: a turn keyed across the
  half turn, a fitted walk whose frames flip sign, a pose between flipped frames.
- **No clip hitches after a level loads (2026-12-06).** Clip files were read on the main thread as characters asked
  for them, after the level was already shown: in CubeGame's Greywater Basin, 44 frames of 24.7 s in all, the worst
  5.9 s. A level's clips are now read on threads as it loads, all at once, and a clip a script asks for later is read
  behind the game and found once it is read. No frame after loading spends more than 0.6 ms on clips. Test: a clip
  scripts ask for is read behind the game and found once read.
- **Reading clips from scripts without hitches (2026-12-06).** A script measuring clips through `ClipFrame` took
  100–146 ms in some frames in CubeGame's Greywater Basin: each of its 3,000-odd reads a frame worked out the humanoid
  rig again from the bones' names, and posed the skeleton even to find a bone or say how many there are. A skeleton's
  rig is now worked out once and remembered, for every caller of `Rig::find`, and a read poses the skeleton only when
  the answer needs a pose. The worst such frame is 14 ms, and the level's 99th-percentile frame went from 28.8 ms to
  11.9 ms. Tests: the clip frame, rig and pose tests.
- **Box models**, for the blocky characters of block worlds, in parts: the asset; a window to build and paint one
  in; bones made from its shape; motion made from how it moves; a raised second layer; walking in a block world;
  clips keyed on a timeline.
  - ~~**The asset:**~~ done: `.boxmodel` files (`voxear_render::box_model`: `BoxModel`, its `Sheet` of pixels kept in
    the file as a palette, compressed, and `BoxBone`s each with `ModelBox`es whose faces are unfolded on the sheet or
    placed one by one, mirrored, inflated, turned, or flat). `prepare_model` reads one into a `PreparedModel` (one
    skinned mesh, each box bound whole to its bone; the bones its skeleton; the sheet its texture), so it is
    `AssetKind::Model` and is placed, drawn, posed, previewed, imported again when its file changes and cooked as any
    model. Sharp pixels: `MaterialDesc::pixels`, `MATERIAL_PIXELS`, `sampleBaseColor`; `COOKED_VERSION` 11. Editor: New
    Box Model (a grey block on one bone), its kind and a Box Model section in the Inspector (Scale, Sheet, Bones,
    Boxes), previews showing its face. A model imported again gives the Objs drawing it its bones as they now are
    (`Game::reimport_model`), and a menu with more items than its window has room for keeps to the window and scrolls
    (`Ui::place_menu`). Tests: files read back, palettes, refused files, the unfolded layout, faces wound and mapped the
    right way round, boxes placed by their bones, flat and inflated boxes, the prepared model; the GPU drawing one with
    each pixel one colour to its edge, from source and cooked, and a box following its posed bone; the engine reading
    its bones headless, a scene's Obj getting them, and builds cooking it; the editor making one, showing it and
    following its file to a new bone; a long menu scrolled to its last item. Manual: Box Models.
  - ~~**The Model window:**~~ done: a `model` dock panel (`model_panel::ModelPanel`), opened by a double click on a
    `.boxmodel`. A tree of bones with their boxes, to pick from and drag onto one another; the model on a floor of
    blocks (`model_view::ModelView`), drawn as a preview with a camera of its own (`PreviewCamera`,
    `PreviewOptions::camera`, up to `MAX_VIEW_SIZE` 1024 pixels) and cut to the view's shape, the camera turned by a
    drag, moved by the middle button and brought nearer by the wheel; a click picks the box under it by a ray
    (`BoxModel::pick`), and what is picked is outlined with an arrow an axis and, on a box, a knob a face, which
    move and size it a whole pixel at a time. The bar adds a bone or a box (given free room on the sheet,
    `free_place`), duplicates, mirrors across the body (`mirror_bone`, `mirrored_box`), deletes, and with Pivot
    Only moves a bone's pivot alone (`move_pivot`). The part picked shows in the Inspector
    (`box_part_inspector::BoxPartView`, `Inspector::show_box_part`). Its own undo and redo while it has the keys,
    one drag one step; saved on let go, and Objs drawing the model follow (`editor/models.rs`). Tests: rays to
    box, face and pixel; bones removed, hung elsewhere, copied and mirrored with nothing moving; pivots moved;
    free room on the sheet; a view preview drawn where its camera projects; the view's rays and handles; the
    editor opening, picking, dragging a handle, typing a size and a name, adding, mirroring, deleting and undoing,
    with the file saved once let go. Manual: Box Models.
  - ~~**Painting:**~~ done: the Model window's Paint mode. A press on the model paints the sheet's pixel the ray
    meets (`BoxHit::pixel`), a drag every pixel passed over, and Symmetry the pixel across the body too; the pixel
    under the pointer is outlined on its face (`BoxModel::pixel_corners`). The sheet shows flat beside the model
    (`model_sheet::SheetView`), each pixel a square over a chequered ground, the faces' places outlined, painted
    the same way. Pencil, Eraser, Fill (`Sheet::flood`, no further than the face) and Pick; the colour from a
    picker or from the sheet's own colours (`Sheet::colors`); Lay Out (`BoxModel::lay_out`: every unfolded box
    given room afresh with its pixels, shared pixels kept shared, placed faces left, the sheet doubling while too
    small). A stroke is one step to undo; pixels alone changed upload the sheet behind the same material. Tests:
    fills, a sheet's colours, faces' places, laying out; the editor painting on the model and the sheet, a drag
    filling a row however fast, symmetry, fill, pick, erase, laying out and undoing each. Manual: Box Models.
  - ~~**Bones from its shape:**~~ done: `BoxModel::make_bones` (`box_model/rig.rs`) takes the box most others
    touch for the body, what stands on the ground under or beside it for legs, what hangs tall at its sides for
    arms and flat for wings, the largest on or before it for the head, what trails it for the tail, and gives the
    rest to the part nearest; each gets a bone pivoted where it meets the body, named by part and side, with a
    `BoneRole` (kept in the file) for what animates it to go by. `add_joint` cuts a box across its longest side and
    hangs the far half from a bone at the cut, each half showing the pixels it showed. Editor: Make Bones and Add
    Joint in the bar, a bone's Role in the Inspector. Tests: a figure on two legs, a beast on four with head and
    tail, a blob, wings, a knee and an elbow; the editor making bones, showing a role, cutting a leg and undoing.
    Manual: Box Models.
  - ~~**Motion from how it moves:**~~ done: `animation::MobMotion` (`mob_motion.rs`, `[obj.mob_motion]`, Add
    Component ▸ Animation ▸ Mob Motion) poses a model each frame from how its Obj moved, with no clips. `MobPoser`
    is the motion alone, from a skeleton, its bones' roles and a `MotionInput`: legs by gait (two in turn, four as
    diagonal pairs, more as two sets) stepping by ground covered, lower halves bending as they come through, arms
    against the legs, the body bobbing, leaning and rolling, the head turned to a point within its limit and not
    at once, a tail sprung by turning, wings lifting, breathing at rest, an attack and a flinch over it all.
    Roles reach it through the model: `PreparedModel`/`CookedModel`/`ImportedModel::roles` (`COOKED_VERSION` 12),
    `Content::bone_roles`, `give_mob_bones`. The Model window's Motion mode shows it on the model, posed on the
    CPU (`BoxModel::mesh_posed`), standing, walking or running. Tests: gaits, knees, steps matching ground
    covered, look limit and lag, tail, attack and flinch; the engine walking a model from its file and from built
    content; the editor showing it walk and putting it back. Manual: Mob Motion. Still to come with the block
    world component: its C# side.
  - ~~**A raised second layer:**~~ done: `ModelBox::layer` (`BoxLayer { skin, height }`, `[bones.boxes.layer]` in
    the file), a second place on the sheet whose solid pixels are built standing out from the box's faces
    (`box_model/layer.rs`): on the box grown by the layer's height, so faces' layers meet at its edges; a row of
    pixels sharing one top; walls only where a solid pixel has nothing solid beside it, and none under. The mesh
    carries each layer flat as well, as a second LOD whose error is the layer's height, so far off it is drawn as
    a picture. Laying out, mirroring and cutting a joint take layers with them; `layer_pixel` gives the layer's
    pixel over a face's. Editor: Layer and Height on a box in the Inspector, Layer in the paint bar sending
    strokes to the layer of the box under the pointer, layers' places outlined on the sheet. Tests: a block's
    bounds, winding and pixels, shared tops and walls, a flat layer, the far level, the file; room for a layer
    and its pixels over the box's; the editor adding a layer, painting it raised, changing its height and
    undoing. Manual: Box Models.
  - ~~**In a block world:**~~ done: `block_mob::BlockMob` (`[obj.block_mob]`, Add Component ▸ Terrain ▸ Block Mob,
    which adds the Character Controller it walks with) walks its Obj through a world of blocks: to a point, after
    an Obj, or wandering near where it began (`MobGoal`). Ways are found on the blocks
    (`voxear_terrain::blocks::path::find_path`: a block at a time, up one, down three, as many clear over the
    ground as it is tall, water waded a block deep and gone round deeper, a search that gives up after so many
    places; since moved onto `voxear_nav`'s places, see M9), found afresh every three quarters of a second, and walked with `PhysicsScene::move_character`, its
    step a block high; it turns to face its way, falls, and swims up in deep water. It runs before animation, so
    a Mob Motion on the same Obj walks the model. C#: `Obj.BlockMob`/`AddBlockMob` (`MoveTo`, `Follow`, `Wander`,
    `Stop`, `Arrived`, `Goal`, `Speed`, `TurnSpeed`, `Swims`) and `Obj.MobMotion`/`AddMobMotion` (`LookAt`,
    `LookAhead`, `Attack`, `Hurt`, `MoveAs`, its amounts); native API 77. Tests: ways over a floor, round a wall,
    up a step, down a ledge, through a ford; a mob standing on a level's blocks, walking to a point with its legs
    swinging, climbing a block, going round a wall, wandering within its reach; a script adding and telling
    both. Manual: Block Mobs, Mob Motion.
  - ~~**Clips keyed on a timeline:**~~ done: a box model carries clips (`BoxClip`, `[[clips]]` in the file):
    for each bone that moves, keys saying how far it is turned, moved and sized from rest at a moment, with how
    it goes on to the next (`Ease`: linear, smooth through the keys either side, step). A looping clip goes from
    its last key round to its first. `BoxModel::baked` makes every frame of one, and `prepared` gives the
    model's clips as a model file's own, so an Animator plays one by its name and builds cook them. While an
    Obj's Animator has a clip, its Mob Motion waits. The Model window's **Animate** mode shows a timeline under
    the view (`model_timeline`): clips made, named, sized and looped, the moment shown, a row of keys a bone,
    keys dragged along their rows, Play. The bone picked has rings to turn it (`Handle::Turn`), and Key rows in
    the Inspector; either keys it at the moment shown. Tests: easing, loops, keys on steps, the file, baking;
    a clip played by an Animator from the file and from built content with Mob Motion waiting; a clip made,
    keyed by a ring and by a typed number, a key dragged, played, undone, in the editor. Manual: Box Models,
    Mob Motion. Not done: timeline zoom, copying keys, moving several at once. A changed file's clips are read
    again even where it only lends them to other skeletons, and the world set aside while playing and prefabs
    take them too; a model kept while only another picture draws it keeps its own material, so importing it again
    paints no other model's.
  - ~~**Boxes sculpted from cubes:**~~ done: a box can be made of small cubes, one to each pixel of its size,
    each a colour of the model's palette or left out (`ModelBox::voxels`, `BoxModel::palette`; `voxels` and
    `palette` in the file), for rounded and stepped shapes: hair, hands, leaves, a tree's crown. Only the faces
    that show are built, those of one colour side by side as one, into the model's one mesh, coloured from the
    palette's pixels under the sheet in its texture, so bones, Mob Motion, clips and cooking are unchanged. A
    ray meets the first cube in its way (`BoxHit::cell`). `to_voxels` makes a plain box one of cubes that looks
    the same; `set_voxel` grows the box to hold a cube put past its edge. The Model window's **Sculpt** mode
    adds, removes, paints and picks cubes, a stroke working one layer of the model as it found it, with
    Symmetry; the Inspector's Voxels toggle turns a box either way. Plants and trees are box models too: rays
    for dropping and for painting a Foliage's plants meet a Block World's ground (`scene_tools::mesh_hits`).
    Tests: cubes from a box's pixels, faces built and merged, growing, the ray, the file, mirroring; a head
    sculpted, coloured, mirrored and undone in the editor; the ground of a Block World found from above.
    Manual: Box Models, Painting and Cutting Plants. Since 2026-11-19 a box is up to 256 cubes a side (it was 64):
    cubes are kept in chunks of 16 shared until changed, so a step to undo copies only what a stroke touched,
    chunks with no cube are not kept, and building reads only chunks with cubes and skips full ones inside. A
    256-cube ball builds in about 0.26 s in a test build, with half a million corners. Not done: `.vox` files brought in as boxes of cubes,
    tools that fill or carve many cubes at once, characters made from parts picked at random, plants and trees
    placed by a Block World's generator.
  - ~~**Characters of parts:**~~ done, for a co-op game's character creation: grey parts tinted any colour, put
    on and swapped from scripts in place of a copy of each part in each colour.
    - A Model Renderer's **Tint** (`tint` under `[obj.model]`, `Obj.Model.Tint`) multiplies what one Obj draws,
      keeping a box model's sharp pixels and cut-out near and far, and in bounced light. **Tint 2** and **Tint 3**
      (`tint2`, `tint3`, `GetTint`/`SetTint` by `TintSlot`) fall where a box model's colours say (`[tints]`, the
      Model window's Tint, Tint 2, Tint 3 or Own for the colour painted with) or a material's **Tint Mask** does.
    - Scripts set an Obj's model (`Obj.Model.Model`, `Obj.AddModel`, by a `ModelAsset` field), keeping the pose
      on the same bones; a part's material (`SetMaterial`, `PartName`); and a box model's sheet (`Sheet`, `sheet`
      under `[obj.model]`, the Inspector's Sheet), a picture of its layout whose colours take the model's tints,
      the box model's own file kept in its cooked model so builds draw it too. The sheet goes out to a picture and
      back: the Model window's **Save Sheet**, a picture dropped on the sheet, `box_model.sheet_save` and
      `box_model.sheet_load`.
    - Bones are sized (`Bone.LocalScale`, `RestScale`) and hidden with their skin and its shadow (`Bone.Hidden`,
      until shown again), and a clip played on another body of the same rig keeps its scale keys.
    - A part's **Follow parent** (`follow_parent`, `ModelRenderer.Follows`) poses it by its parent's skeleton
      every frame, bone by bone by name, with no script, and hides what the body hides from the cameras.
    - `vox render --ui` draws the game's UI over the picture, so a menu is checked without a window.
    - Tests: the tint, its slots and a hidden head in GPU pictures near, flat and far, looked at enlarged; a box
      model drawn with a picture sheet; the tint file and mask, sheets as pictures, cooked sources, bone sizes,
      following and scale keys; scripts tinting, swapping models, materials and sheets, sizing and hiding bones
      and following; the sheet out and back through the editor. Manual: Tints and Parts, Box Models, Bones in
      Scripts, Bone Attachments, Materials, Your First Menu, Driving the Editor from a Terminal.
    - Not done: a sheet's tint mask painted pixel by pixel rather than by colour, glass tinted, and parts that
      follow another skeleton by a rig's parts rather than by name.
  - ~~**Glowing colours:**~~ done: a box model's `[glow]` table names colours that glow, every pixel and cube of
    them, with a strength and a Steady, Pulse, Breathe or Flicker motion as a glowing material's (`box_model/glow.rs`),
    spilling bloom and lighting nothing round them. A glowing colour keeps its own colour under an Obj's tints
    unless `[tints]` gives it one. Far off, a larger cube with any glowing cube in it glows. The Model window has
    Glow for the colour painted with; a clip's glow keys (`[clips.glow]`) turn the whole model's glow up and
    down; a Model Renderer's **Glow** (`glow` under `[obj.model]`, `Obj.Model.Glow`) multiplies it from scripts,
    and `box_model.glow` sets a colour's glow from `vox editor call`. GPU test: a glowing colour brighter than lit,
    near and at a far LOD, and dimmed by its Obj. Manual: Box Models, Tints and Parts.
  - ~~**Soldiers of cubes (a sample):**~~ done: `samples/Wasteland` has two chibi soldiers with gear from the world
    wars, worn down by an apocalypse, 128 cubes and 1.9 m tall: a helmeted head nearly a third of that and as wide as
    the shoulders, large eyes over a mask, a short body in a rig of straps and two rows of pouches, chunky arms with
    badges, knee pads and big boots. Each part is a straight-sided block with its corners cut and its edges a shade
    lighter, plates and slabs laid over it and helmets stepped in blocks, each taking a tone of its own, a few cubes
    picking another, so they read as panels rather than speckled cubes. The **Rifleman** has a dish helmet with
    netting and rags, a respirator with a round filter, an olive uniform, a pack and blanket roll and a bolt-action
    rifle. The **Scavenger**, a radioman in faded blue, has a steel helmet cut high with rails and a headset, a
    microphone, a radio with two aerials on his back, a bandolier, fingerless gloves and a drum-fed submachine gun.
    Each is one `.boxmodel` of about 128,000 cubes at 67 to a block, on bones named as a humanoid rig names them
    (Hips, Spine, Chest, Neck, Head, LeftUpperArm, LeftForearm, LeftHand, LeftThigh, LeftShin, LeftFoot and so on).
    `Characters/make_soldiers.py` (with `voxkit.py`) makes them from shapes. The hands have four fingers and a thumb
    closed round the grips they hold, and each pose puts them there exactly: each arm reaches its wrist to the place
    and turning its grip asks for, the elbow bending out and the forearm twisting to spare the wrist. At rest they
    hold the gun across the body, the stock at the right of the chest, the right hand on the grip under the chest
    pouches, the muzzle down towards the left knee and the left hand under the barrel, the left shoulder reaching
    forward. The script counts the cubes of the gun, forearms and hands inside the body for each pose, so a changed
    pose shows how it fares. Their arms have no role, so Mob Motion walks, runs and idles the body and legs while the
    hands stay on the gun. **Aim** (turned 60 degrees, a breath's sway) and **Fire** (a shot's kick) are clips in each
    model. `Scripts/Patrol.cs` walks them round their points, running every other leg, and stops to aim and fire on
    their Animators. Levels: Wasteland (the patrol) and Lineup (the two standing). Manual: Box Models, Mob Motion. Not
    done: walking while aiming, since a clip stops Mob Motion until it ends.
  - ~~**Clips saved with other axes:**~~ done (`retarget::rolled`): a clip from another file whose bones sit a square turn
    round from the character's own axes, as a pack's clips saved Z up beside its model saved Y up, is turned to them
    before it is fitted by name, where its limbs came out twisted (a horse's hind legs one behind the other). The bone
    the hips hang from travels as the clip has it whatever it is called, and a body of the clip's own size travels
    unscaled, whatever pose the file of clips stands in (one saved lying down sent a fighter getting up into the air).
    The same body is known by most bones and a leg being as long, as cameras and hand targets kept in a rig differ from
    file to file.
    Tests: a body with two legs whose clip rolls every bone, and one getting up from the ground.
  - ~~**Clips from files of their own move every bone:**~~ done (2026-12-24, `retarget::Body`): a clip kept in a file
    beside the model kept each bone the model's own length, so the feathers of a folded wing stood out as if spread and
    a bone that carries the whole body never sank or rose. A clip made for the very body it plays on now moves every
    bone as it has it. It is known by half of the shared bones being as long to a thousandth with the legs as long, and
    a person's arms too: files of one body agree in 62% or more, two bodies on one rig in 19% at most. Of 51 creatures'
    1,117 clip files, all but one now play just as made, that one made for a smaller rider. The Box Maker fits its clips
    the same way, in place of a search of its own for bones that slide. Tests: a bird whose file has its wing folded, on
    itself and on a smaller bird; the same hung from a bone a hundred times as large; and two people with the same hands
    and other arms.
  - ~~**Meshes with no skin follow their bones:**~~ done (`hung_meshes`): a mesh of an animated glTF or FBX with no skin
    of its own, as antlers beside a skinned body, was drawn where the file had it at rest while the body moved. It now
    hangs from the nearest bone above it in the file, or, joined to none, from the bone of the skin it lies on where it
    is small beside it; anything else stays put. Of 114 skinned FBX files of bought packs, only an antler and a boar's
    fang were joined to no bone, both of them the body's. Tests: a hat under a bone in an FBX, one lying on the skin, a
    wall and a mesh clear of the skin left alone, and a flag drawn unposed, posed, moved and from baked frames.
  - ~~**Box models from animated models:**~~ done: a rigged `.gltf`, `.glb` or `.fbx` becomes a `.boxmodel` of cubes
    that keeps its skeleton and plays its clips (`box_model/from_model.rs`). The model is voxelised whole as a Voxel
    Print is (32 cubes across its longest side, up to 512, or so many a metre; 32 colours), in the pose its
    skins were bound in, each bone keeping its scale at rest and each skin posed by its own binds (eyes and horns may be
    bound apart from the body). Its cubes stretch (`box_model/stretch.rs`): each cube that shows keeps up to four bones
    and their shares from the skin through it (`Voxels::bend`, `bends` in the file), all such boxes are meshed as one
    skin, and each corner is moved by the average of the cubes that touch it, so neighbours agree and nothing opens as a
    joint bends or a wing spreads. A mesh with no skin, as a moose's antlers, goes with the bone it hangs from.
    Meshes can be left out (`leave_out`) or made items to wear (`items`): box models beside it on the same skeleton, in
    cubes of the same size standing a little out, drawn by an Obj under it that follows its parent (`Horse
    Saddle.boxmodel`). An FBX's hidden meshes can be items or part of the body too, and so can a model in a file of
    its own, on the bones of its names or whole on one. Teeth and lips that only touch are parted where they move
    apart (`box_model/apart.rs`). With `stretch` off, each cube goes whole with the one bone that keeps it nearest the skin through
    the clips, skin two bones share to bones a quarter or half of the way between them (`in_between`), and each bone
    takes in a cube's depth of the bones it joins (`overlap`). Every source bone is a box
    bone of its name and parent, pivoted where it stands at rest and standing straight in the model's space, so Mob
    Motion turns it as it would a hand-made one; a bone's cubes are one sculpted box. Clips are baked into the box
    model's own (`BoxClip`) rather than played from the source by bone: a key every `KEY_STEP` where each box bone
    carries what its source bone moved, keys a straight line gives dropped and bones that never move left out, so the
    `.boxmodel` stands alone, ships without its source and its clips are edited in the Model window; a clip that ends as
    it starts loops. Clips kept in other files of the same skeleton come too, fitted as the model itself plays them
    (turning its bones, keeping their lengths): the model files named as it is and then a `_`, `-` or space, in its
    folder or one beside it (`Fox_Run.fbx` by `Fox.fbx`), a file of one clip naming it; a clip that moves the bones as
    one already brought (another model of the same character beside it) is left out, and names that one where it is a
    move the model's file holds as `Take 001` or `Scene` (2026-12-28). An FBX whose clips move nulls
    rather than bones (as one program writes them, calling only a head or nothing a bone) now has the nodes its clips
    move in its skeleton's tree as bones. Bones take roles from their names (leg, arm, head, tail, wing, body), an arm
    that reaches the ground a leg and one reaching out further than the body stands tall a wing, so Mob Motion and Block
    Mob walk it without clips. The Project panel's **Make Box Model…** opens the Box Maker window on it with every
    setting, which makes it on a thread of its own, and again as they are changed; `box_model.make_from_model` takes
    the same, and `box_model.model_contents` lists what a model has. Its bones can be merged, hung elsewhere, renamed,
    moved and given other roles, and a mesh put whole on one bone, before the clips are baked. A box model keeps what
    it was made from, so **Make Again…** opens the window as it was made, and asks before replacing changes made by
    hand. The Model window's **Rig** shows which bone moves each cube, in any moment of a clip, with a brush to give
    cubes to a bone, smooth, part or join them (`box_model.bones`, `box_model.rig`). Tried in private copies on a bought
    fox (35 bones, 15 clip files) at 32, 64 and
    96 cubes across, a winged dragon (103 bones, 21 clip files and four other models beside it) at 64 and 256, a wyvern
    whose arms are its wings (105 bones, 131 clip files in a shared folder) at 256 and 512, and a horse (136 clips), a
    moose, a bear whose eyes are bound a hundred times over and a sword fighter whose file carries slash effects at 128,
    a second to six each: both walk as their sources do, and 64 and up keep a slim animal's legs and face. Since
    (2026-12-23): an FBX's collision meshes (`UCX_` and the like) and lower-detail copies (`_LOD1` and up beside a
    `_LOD0`) start left out, an item bound apart from its skeleton goes where the model's bones are, and a model is made
    in up to 255 colours, 128 before. Since (2026-12-24): folded wings, tails and lips no longer pull their cubes into
    strings (what moves each cube is fitted to where its skin goes through the clips, `box_model/follow.rs`, gaps run
    in between parts that come apart, and bones that slide in clip files, as folding feathers do, keep their slide),
    pictures can have **Gaps** that make no cubes, as between feathers, a head's small painted eyes are found, or
    placed by hand, and stay dark (`box_model/eyes.rs`), and **Walls** make a model hollow. Tests: a bent
    bar with no open edge and no side inside it, bends kept in the file and following their bones as bones are moved, a
    mesh left out, made an item and hung from the skin nearest it, arms that are wings, bones between two, the bone
    split, the membrane going with the fingers that fold it, the parent
    keeping shared skin without clips, repeated clips left out, the overlap, the key thinning and the roles; an FBX
    whose legs are nulls; a skinned glTF made into cubes and its clip played by an Animator; the call in the editor, now
    and in the background, with a clip file beside it. Manual: Box Models, Driving the Editor from a Terminal. Not done:
    the clip ranges a pack's
    own settings cut a long take into (a take of many moves comes as one clip).
  - ~~**Shapes and skins of box models:**~~ done: a model's other shapes (longer horns, a fat belly, a blink) are sliders
    in the Box Maker window that make its cubes in that shape, or are kept **Live** (`box_model/shapes.rs`), so the Obj
    wears them as blend shapes from its Model Renderer or `SetBlendShape`, the cubes stretching to them. Up to 7 other
    **Skins** are saved as pictures beside the box model and worn as its Model Renderer's `Sheet`, changed as the game
    plays, all on one set of cubes. `box_model.make_from_model` takes `shapes`, `live_shapes` and `skins`. Blend shapes
    also work now on models posed by their bones where they are drawn. A skin can be **For** one item in place of the
    model, so horns, manes and armour change colour apart from the body. Resetting shapes no longer stops the GPU:
    bones' matrices go to three buffers in turn, as a frame reads the last frame's too. Tests: a shape made in the cubes and one kept
    live, skins that write over no other picture, a shape worn with no room for posed vertices. Manual: Box Models,
    Blend Shapes. Not done: clips that move shapes come across without them; items take none of the model's shapes.

## Gameplay kits: game-ready systems

Systems a game needs again and again, ready to add to an Obj and play, so a new project moves in minutes rather than
weeks. Each is a component with sensible defaults as the easy way in, and every part of it open as the advanced
one: settings to tune in the Inspector, events to hook, and the code itself to read and change, since a kit is
plain C# in a package (see Packages). They build on input and physics (M4) and, for characters, animation (M6).

- **Gun kit (in progress).** Built so far: guns held, aimed, fired, cycled and reloaded in a character's own hands,
  worked out as it happens from what the gun is; recoil through the First-Person View; guns held by arms clips; a
  Gun Handling asset and its Inspector; and guns over the network. They are moving out of the engine into a
  package of their own. Still to come:
  - hitscan and projectile weapons, fire modes (single, burst, automatic), ammo, magazines and reloads
  - procedural recoil: kick and climb from curves, recovery, and camera and weapon sway, so guns feel weighty
    with no animation authored
  - spread that grows with firing and moving and settles when still, aim down sights, and bloom
  - impacts by surface (decals, particles, sounds), muzzle flash and shell ejection
  - damage with falloff and hit zones, and an interface for anything that can be hit
- **Heat and cold ✅.** Every place has a temperature (`voxear_engine::heat`): the climate, from a world's
  generator or the level's **Climate**, warmer in the afternoon and colder before dawn and swinging wider where
  it is dry; drawn to the deep ground's mild temperature under blocks, or the water's in water; then **Heat
  Zones** (a box or sphere that sets or adds, with a soft edge) and the hottest and coldest of what is near:
  **Heat Sources**, blocks with a **Heat** (`BlockDef::heat`, a °C and a reach, each chunk's hot and cold blocks
  listed once until it changes), lava Pools and Streams, and heat scripts set off for a while. Sums and products
  only, the same on every machine. The level's Climate holds a clock: time of day, day length, and whether it
  turns the first Directional Light. A **Heat Body** follows its place's temperature on the fixed steps (Warms
  In); its **Changes** each count while it is above or below a °C and hold still while not, and once one has
  counted long enough scripts hear of it by name and the Obj becomes the change's prefab, starting as warm. A
  character **Feels** Freezing, Cold, Comfortable, Hot or Scorching by its Comfort widened by Cold and Heat
  Resistance, and `Beyond` gives how far past its band it is; what that does is the game's. An item's
  **Dropped** prefab is what it is when it lies in the world, so dropped food cooks. Scripts: `Heat.At`,
  `Heat.Sample` (`HeatSample`), `Heat.AddSource`, `Clock`, `Obj.HeatBody` (`Temperature`, `Feels`,
  `ColdResistance`, `HeatResistance`, `Progress`), `HeatBody.Changed`, `HeatBody.FeelsChanged`, `HeatSource`
  and `HeatZone`; native API 82. Editor: the four components in Add Component ▸ Heat, a block's Heat, and the
  Scene view's **Heat** shading, the ground round the camera tinted by temperature. Tests: a generated desert
  by day and night, magma blocks, a cave in a hot land and a cold one, raw meat seared on a hot stone and frozen
  in the snow, feelings by resistance. Manual: Heat. Not done: fire that spreads;
  a GPU tint over every surface in place of the Heat shading's squares.
- **Portals (in progress).** Built: a **Portal** on an Obj (`[obj.portal]`, Add Component ▸ Physics ▸ Portal,
  the Hierarchy's **+ ▸ Portals** for a framed pair marked on maps) shows the place the Portal it leads to stands
  in, live and in perspective, drawn into the frame only where its opening shows: a child view a Portal with its
  own camera in a space whose middle is the far Portal's, its depth first, a mask, the far plane as a clip
  distance, the parent's sky and post, clouds only in the opening, the sun's shadows to 48 m near the opening,
  and the far side's depth laid over the parent's for its fog. Portals seen through Portals, two deep; mist while
  closed, too far, or not ready. A view distance of each Portal's own or the project's (`[portals]
  view_distance`, Project Settings ▸ Quality, `Portal.DefaultViewDistance`, `project.set`): past it only the mist
  shows and nothing of the far side is drawn, its view and pictures let go after 600 frames unseen; coming back,
  the mist clears over 0.4 s, and a margin past the edge keeps a camera wandering over it from making it flicker.
  Characters, Rigidbodies and what is under them go through with their speed and
  spin turned, never shown between the places; a camera filming something on the other side of an opening looks
  through it (`Camera.Follows`), the renderer carrying its history, so a third-person camera never cuts; Objs
  part-way through drawn on both sides. In a world of blocks without end, chunks, collision and plants are made
  round each far side near the camera (`BlockStreamer::update_from`), each view drawing the chunks of the place
  nearest it, and a Portal opens once its far side stands. Remote Objs snap across. Scripts: `Portal.Create`,
  `CreatePair`, `Link`, `Between`, `Obj.Portal`/`AddPortal` (`To`, `Size`, `IsOpen`, `Mist`, `ViewDistance`,
  `Passes`, `IsReady`, `Shown`), `Portal.Passed` (`PortalPassage`); project `[portals]`. Tests: the crossing maths; a far
  side matching a camera standing there from three angles and with the far Portal turned three ways, a Portal two
  deep, blocks and water 20 km off, mist, only the opening changing; a character walking through to ground made
  for it 9 km off in a world without end and standing on it; a thrown body keeping speed and spin; nothing shown
  between the places; cameras carried; scene files; a script making a pair and hearing a ball go through; a far
  side clearing over a moment as a camera comes near and steady as it wanders over the edge; one walked away from
  drawing nothing and letting its view go. Manual:
  Portals. Cost at 1080p on an RTX 3070, the least of 60 frames: in the test scene +0.15 ms for one Portal over a
  third of the picture and +0.5 ms for two (the timing test holds +1.5 and +2.5); in an endless world of Ultra
  quality +2.2 ms and +3.0 ms, most of it the far side's blocks out to its horizon, which `[portals]
  draw_distance` cuts. A Portal in GrownPlants seen from 26 m and 60 m at 720p costs 3.6 ms and 1.8 ms; with
  its view distance short of the camera it shows its mist and the frame costs what it would without it. Far sides share the camera's waves, walk their sights from the far Portal, draw the sun's
  shadows to 48 m in a quarter-size atlas and their clouds at a quarter of the picture's size. Light through
  Portals (`portal_light`, `[portals] light`, each Portal's **Light**, `Portal.Light`, `Portal.Lighting`): an open
  Portal is a shadowed rectangle light over its opening, shining what its far side was last seen to show, read
  each frame its far side is drawn into a 16 by 16 picture where nothing stands before the opening; **Average**
  shines the picture's average, **Picture** the picture itself, each point weighing 4 by 4 parts of it by how
  much light each sends it, in the fog too; it fades as the Portal closes. Set under Project Settings ▸ Quality and
  from C# (`ProjectSettings.ChangePortals`, `PortalLighting`), so a game can offer it as a graphics option. Tests: shaded ground before a Portal
  onto glowing walls lit and dark again once it closes, red and blue walls leaning each side of the ground to its
  own colour. Still to come: bringing a far side in an endless world under +1.5 ms, the far side's own lamps and
  sun shining through, shadows and sound through Portals, bodies resting part-way through, Portals to other levels.
- **Smoother near a Portal into a dimension (2026-12-06).** Coming near CubeGame's Void rift made its dimension's
  world without end round the far side with the budget of a jump: no camera looks along it, so every column still to
  make counted as one showing nothing, and 5 to 15 ms of each frame went to making it for seconds. Each floating rock
  it hung (up to 32) was copied to the GPU in four submits that waited on the frames in flight, 20 to 27 ms each on the
  CPU. A world made round a far side now makes its columns at a walking camera's pace, and volumes and rocks are copied
  in by the frame's own commands. Walking from 6 m in front of the gate through it at 1.5 m/s, 1080p on an RTX 3070,
  two runs each: frames over 33 ms 23 and 37 before, 5 and 2 after; the slowest 5% from 31.8 and 40.2 ms to 26.4 and
  25.2 ms; the worst from 251 and 144 ms to 53 and 43 ms. The middle frame is 1 to 2 ms slower while the far side is
  being made, as rays through its opening cross more of it unmade.
  Later the same day (2026-12-07): the weather's sounds, made the first time a storm was heard, were made in a frame,
  a 40 to 59 ms hitch half a second after going through; they are now made on a thread of their own as the game
  starts. And every endless volume had the whole making budget of a frame to itself, with one cost guessed for the
  same ring of each: a column of the rift's finest ring, 110 m of carved rock, takes 8 to 10 ms, and was made one a
  frame for seconds once the level's own world was made. The volumes now share one budget, each ring of each has a
  cost of its own, and a frame that goes over is paid for by the frames after it. Standing near the gate facing away:
  the making pass from 3.6 to 1.4 ms a frame, frames over 5 ms of it from 235 to 64, the slowest 5% of frames from
  24.6 to 18.0 ms. Walking through, making frames over 9 ms after going through from 22 to 8. Left: the view through
  the opening costs 3 to 6 ms of voxel depth from close up, and 16 ms of physics taking up the far side's ground as a
  body crosses.
- **Dimensions (in progress).** Built, in the engine: worlds of their own in the one game, each with its own Block
  Worlds, sky, sun, post-processing and weather, at coordinates that may be another's. An Obj is in its root's
  dimension (`InDimension`), the level's with none; a `.dimension` asset is a scene's Objs and lighting under a
  `[dimension]` table (kind Overworld, Dungeon or Caves; sky, weather, clock, how long it stays made, one or one for
  each place that opens it), made with `Game::make_dimension` and let go with `let_go_dimension`, and a change of
  level lets them all go. The world's sky, sun, post and weather follow the camera from dimension to dimension. A
  view draws only its own dimension's Objs, lights, worlds of blocks, terrains, plants, water, particles, smoke and
  mist, and starts its shadow pages, sky tables and bounced light again when it comes to see another, the other
  worlds' chunks kept on the GPU. Physics keeps dimensions apart in Jolt's object layers and asks rays in the current
  one; each world without end is made round the places of its own dimension alone; sound, rain, the clock's sun,
  water, falling trees, saplings, biomes, block mobs, dropped items and scripts' block calls keep to theirs. Tests:
  two worlds without end at one place, each made round its own dimension, a walker moved into the other standing on
  its ground under its dark and rays meeting only its blocks; letting a dimension go; bodies of two dimensions at
  one place never meeting; a GPU picture from one place in each dimension showing only its own field and lamp, and
  the first again with nothing of the other's shadows. Portals between dimensions: a Portal's `into` names one in a
  `.dimension` file, which is made as a camera comes near and let go once unneeded for its Keep Loaded seconds; its
  far side is drawn with that dimension's ground, sky, sun and weather, working out sky tables of its own; going
  through puts the Obj and what is under it in the far dimension, its body or character still moving as it was; a
  camera following looks through the opening, then goes after its subject. Tests: a walker coming near makes the
  dimension and links the two Portals, walks through and stands on its rock under its dark, and walking away lets it
  go; a thrown body keeps its speed; a camera following looks through the Gate from the level, then goes into the
  caves; bodies and characters moved between dimensions keep moving; GPU pictures through a Portal into another
  dimension and back out, each matching a camera standing there. Manual: Dimensions. Dungeons in a dimension each
  (`place = "own_dimension"`, the default; `in_the_land` as before): the land holds only the gate, a grand stair and a
  landing with a Portal in it; inside, a world of rock with the dungeon planned on flat rock under a sinkhole, as
  deep as its floors go, a hall with two fires round the Portal back out, its own dimension for each site, dark but
  for its fires, or started from the dungeon's `dimension` file. Only the nearest Portal into such a dimension
  within the project's Dimension distance (24 m) is open, so one at most is loaded besides the level's. Changes saved
  in a dungeon that was under the land are left out as an old world loads. The template's dungeon moved to the
  current settings. Tests: the gate alone in the land; six floors in rock, every space reached, the Portal's place
  clear; a walker comes close, the dungeon's dimension loads and it walks through and stands by the way out in the
  dark; the nearest of two Portals open, never two dimensions loaded; old changes in a former dungeon dropped and
  others kept; GPU pictures of the gate showing the hall through it, the hall and a room two floors down lit by its
  fire. In the editor: a `.dimension` file opens beside the level as a scene does, its Objs under a header of their
  own in the Hierarchy, edited, undone and saved into its file with its `[dimension]` table; its settings in the
  Inspector with tooltips; Project ▸ + ▸ New Dimension of a kind. Each Scene view shows one dimension, picked from
  its Dimension menu, keeping a camera place in each, and selecting an Obj of another shows that one; gizmos and
  clicks keep to the view's dimension. A Portal's Leads To picks a Portal of any dimension's file (`into`), its gizmo
  names the far dimension, and Go Through shows the far Portal; a dungeon's gate stands in the editor, a click
  selects it, and Open Dungeon makes its dimension to look round, listed as not saved. `vox editor call` and `vox
  mcp`: `dimension.list`, `dimension.show`, `dimension.create`, `dimension.make`, `dimension.let_go`,
  `obj.move_to_dimension`, `dungeon.open`, and `dungeon.layouts` with each dungeon's site, dimension and stage.
  Tests: a dimension made, shown, given a new Obj and saved with its settings, a Portal in the level picked into
  its Way Back and gone through, an Obj moved into it, let go with `discard`; a dungeon opened from its gate and
  left again by its way out, nothing of it saved; GPU pictures of a Scene view showing a dark grotto alone under its
  header, the grotto taking a sky as its settings change, and the level's sky coming back.
  Networked: the server (or host) makes the ground of worlds of blocks round every player in their own
  dimension, with no camera of its own, stands dungeons' gates round each, and opens one Portal into a loaded
  dimension for each player, so a server with players in three dungeons has the three loaded; each player's machine
  makes only the dimensions the server names to it (a `.dimension` asset and key, or a dungeon's gate, then a number
  on that connection) and lets them go when told. Shared Objs carry their dimension, go to a player only while it
  is one they have, their range measured within it; crossings are the server's, sent for the tick they happen, and
  a player's machine that runs its own Objs has its crossings checked against a Portal by the Obj. As a dimension is
  named to a player, the server sends its edits in pieces, nearest first, as saves pack them (`VXBLOCKS`, LZ4, with
  the blocks numbered at run time), in half the connection's budget, and holds the player's Objs from crossing, and
  their machine its Portal shut, till they are in; the level's edits go the same way as a player joins. An Obj a
  scene placed that leaves a player's sight is let be on their machine and found again. Tests: two players in two
  dimensions at the same numbers, each sent only their own's Objs, an Obj and a player crossing; 400 single-block
  edits in 1.9 kB, nearest first, all in within 9 frames; a crossing by a Portal taken and one far from any put
  back; a dedicated server and two machines, one player walking through a Portal into caves the server dug a
  75-block pit in (359 bytes of edits), the pit dug on their machine and their walker and camera in, the other
  player in the level sent nothing of it; the server's ground made round two players 1.2 km apart and each standing
  on it. Manual: Dimensions, Playing over the Network, Sharing Objs.
  Scripts and saves: `Ref<Dimension>` fields picked in the Inspector, `Dimension.Current`, `obj.Dimension`,
  `obj.MoveTo(dimension, position)` (made first, awaited until its ground stands), `Dimension.Entered` and `Left`,
  `Portal.CreatePair` across two dimensions and `PortalPassage` saying both; Objs scripts make at the top of the
  hierarchy go into the current dimension; the full way `Dimensions.Make(dimension, key)`, `Dimensions.Made`, and a
  `DimensionInstance` with `KeepLoaded`, `LetGo()`, `WhenReady`, its own `Blocks`, `Physics`, `Weather`, `Sky` and
  `Clock`, and `Use()` to ask every call of it. Dungeons grow: `dungeon.Stage`, `Grow()` (only while nobody is in its
  dimension), `IsCleared`, `Dimension`, `Portal` and `MakeDimension()`; a stage adds a floor under the last, every
  space of the floors above where it stood (the last floor's end is laid as an arena would be, then made its way
  down). A dimension let go keeps its changes and gets them back when made again; a save of the scene keeps each
  dimension's apart (a `VXDM` entry, none for one never changed: 99 bytes for three blocks, put back in under a
  millisecond), which dimension each Obj is in, and the dungeons' stages beside their sites. Fixed in passing: an
  endless world's script save left out changes to chunks streamed away. Tests: a dimension's changes kept through
  streaming out, let go and made again, and a save; a dungeon grown with nobody in it, made a floor deeper with
  its first floor and a tower kept, refused while somebody is in it; a grown plan keeping its floors in three
  seeds; a C# script making a dimension, asking its blocks from the level, moving itself and the camera in,
  hearing it, making Portals across, and a save putting them back. To come: terrains of height round every player.
- **First-person controller:** walk, run, crouch, jump and slide, slopes and steps, head bob and camera sway, and
  the hands and camera the gun kit mounts on.
- **Third-person controller:** an orbit camera that keeps out of walls, movement relative to the camera, lock-on,
  and root-motion or in-place animation through the animation system.
- **Top-down controller:** for twin-stick, isometric and click-to-move games, with aim toward the pointer or the
  stick, and a camera that leads where the player is heading.
- **Vehicle controller:** cars, trucks and motorbikes on the vehicle physics (M4), with a chase camera, input
  for keyboard and gamepad, and presets to drive at once.
- **Destruction kit,** for buildings and props that break apart:
  - fracturing in the editor: a mesh split into pieces (Voronoi, slices, or glass shards), its inside faces given
    a material of their own, and the pieces kept with the model so breaking costs nothing to work out at runtime
  - structural integrity: the pieces of a building joined in a graph of what holds up what, so knocking out a
    wall brings down what rested on it, floor by floor, rather than everything at once or nothing
  - damage from the gun kit's hits, explosions and impacts, with a strength for each material (wood, brick,
    concrete, glass) and pieces that crack before they fall
  - [x] debris that settles, sleeps and fades, pooled and capped so a collapse never stalls the frame (2026-12-15):
    in endless Voxel Volumes, a blast, what crumbles as a collapse comes loose, pieces too small for a body or past
    Most Pieces, a falling piece chipped and a body crushing a wall throw small chunks in the colours of the voxels
    they came from (`voxear_engine::voxel_debris`), about √voxels of them. Each is a box body that bounces, settles
    and shrinks away; a volume's chunks are a pool as large as its Most Debris (96), the oldest thrown again once it
    is full, and those shrunk away wait hidden without bodies. Throws queue, 24 a step, let go after 0.3 s. Debris,
    Debris Amount, Most Debris and Debris Lasts in the Inspector, scene files and `field.set`; held to the play plane
    with Pieces In Plane; C# `Voxels.Debris`, `Voxels.DebrisFlying` and `Voxels.ThrowDebris`, and `vox editor call
    voxels.debris`. Tested with a hole blown in a brick wall (its colours, settling, shrinking, the pool's cap and
    reuse), debris off, the play plane, a script's throw and a volume taken away
  - dust, sparks and sounds by material, and a whole building drawn as one mesh until it first breaks
- **For all of them:** input actions bound by default for keyboard, mouse and gamepad; a sample scene each to try
  it in; a VoxDocs page each; and saving and loading their state with the game.

## M7 — Materials and particles ✅ (done)

- **Custom shaders ✅.** A `.shader` asset (`AssetKind::Shader`) in Slang: a struct of `[Property]`
  fields (numbers, vectors, `[Color]` colours, toggles, `Picture`s), each with a default, and any of:
  - `surface(props, input, inout output)`: colour, normal, metallic, roughness, emission, alpha (clip);
  - `vertex(props, input)`: an offset for each vertex, with `[MaxOffset]` widening culling bounds;
  - `light(props, light, surface)`: the light a surface takes from the sun and each lamp, in place of the
    standard BRDF;
  - `[Unlit]` on the struct: only the surface's colour and emission, as they are.

  A material picks its **Shader** (Standard, or a project shader) and keeps its properties in the `.material` file;
  the material Inspector shows them as fields. On the GPU a material has a shader number and an offset into a
  buffer of property `float4`s; the project's shaders are compiled into the main shaders as one generated `switch`
  on the shader number (`project_shaders.slang`), so the GPU-driven culling and draw lists are unchanged and only
  materials using a custom shader pay for it. The editor compiles with the Slang compiler shipped beside it
  (`SLANGC`, then `slang/bin/` next to the executable with its libraries in `slang/lib/`, then `PATH`), on a thread,
  recompiling when a shader is saved, against the engine's shader sources shipped in `bin/shaders/`. A game build
  ships every shader asset and compiles the modules that draw materials into its content's `Shaders/` folder,
  again only when a shader or the engine changed; the player draws with those, needing no compiler. The shader
  Inspector shows its properties, functions, and compile state or error; the material Inspector edits its
  properties; New Shader and New Unlit Shader start from templates; the manual's Custom Shaders page.
- **Built-in shaders ✅.** Toon, Storybook, Triplanar, Water, Hologram, Sway and Lava, embedded in the engine and
  picked as `builtin:toon` (`BuiltinShader`, `ShaderRef`), numbered before a project's own and compiled in only
  once a material uses one. New Shader… offers Lit, Unlit or a copy of a built-in one. Lava's colour is blackbody
  colour. For them the shader API gained `SurfaceInput.thickness` and `glass` (the glass pass reads the
  depth and tests itself against it), and `SurfaceOutput.reflectance`, `transmission` and `data`; the glass pass
  runs a custom shader's surface and light functions; bounced light is read where a moved vertex rests; and a
  material that moves its vertices always draws its full mesh, so its shadow matches it.
- **The VoxShade compiler ✅** (`voxear_voxshade`). A graph of typed nodes
  (inputs a stage is given, the surface as it stands, constants and colours, properties and picture reads, the
  usual maths, Compare and Branch, Split, Combine, Swizzle and a whole-number Random) is lowered from its output
  nodes into typed steps, which are folded, simplified and merged as they are made, with what no output reads
  left out; each step knows whether it changes never, once a draw or from place to place. A Branch with a side
  worth skipping becomes a real `if` holding only that side's work, the rest selects. It writes the same
  properties struct and `surface`, `vertex` and `light` functions as a hand-written `.shader`, and counts each
  node's instructions and picture reads once all that is done. Hologram and Sway made again as graphs
  (`starters`) draw the same picture as the built-in ones and take the same GPU time (0.226 against 0.228 ms,
  0.240 against 0.239 ms, least of sixty frames). Tests: folding, merging, leaving out, branches, errors at their
  nodes, files read back; on a GPU, the two graphs against the hand-written shaders.
- **VoxShade in the editor ✅.** `.voxshade` assets (`AssetKind::VoxShade`) are compiled as project
  shaders wherever `.shader` ones are (`shaders::graph_source` in `ShaderRegistry`, and in builds), so materials
  pick them as any shader, and a graph that does not compile keeps its errors by node. The **VoxShade**
  panel (`voxshade_panel`) puts one on the generator graphs' canvas: the search by folder, wires dragged,
  each node's instructions and picture reads once compiled under it and errors on it, each stage's sum on the
  bar; beside it the picked node's values and the numbers its unwired inputs take (an output's left empty keeps
  the material's), the properties (name, kind, default, range, tooltip) and the shader's settings. Undo, copy
  and paste, saved as it changes and compiled in the background. **New Shader…** offers VoxShade, Hologram (VoxShade)
  and Sway (VoxShade); the Inspector shows a graph's state and its Slang. The manual's VoxShade. Tests: the
  panel opened, a node added and wired, a value typed, saved, compiled and undone on a GPU; rows, wires and
  costs; a registry with a broken graph; a new graph from New Shader.
- **VoxShade previews and work done once a material ✅.** Each node shows what it makes on a 72-pixel ball,
  worked out on the CPU from the compiled steps (`voxear_voxshade::eval`, the panel's `voxshade_previews`), every
  picture a cell of one texture, made again when the graph's work changes and 15 times a second while it reads
  the time. Steps now run at one of four rates, constant, once a material, once a frame and from place to place;
  the costliest work on properties alone that a higher rate reads (`hoist`) is worked out on the CPU when a
  material's properties are set (`Derived`, `shaders::fill_worked`) and read by the shader as hidden values
  after its properties, in the room left of the 16, with what only it needs left out of the Slang. Each node
  and the bar say what is done once a material. Hologram and Sway now take 0.220 against 0.220 ms and 0.229
  against 0.230 ms by hand; a graph with 200 sines on its properties draws the same in 0.226 ms against
  0.239 ms with them at every pixel (least of sixty frames). Tests: previews, hoisting and its values, a full
  material, the panel's costs; on a GPU, the heavy graph both ways.
- **VoxShade sub-graphs and Slang nodes ✅.** A sub-graph is a `.voxshade` with `sub_graph`, inputs and outputs
  (`Pin`s) in place of properties, Input nodes and a Sub-graph Output; the shader registry keeps them apart as a
  `Library` by GUID, and a Sub-graph node (a typed reference, its ports kept up to date by the editor) is worked in
  where it is used, through the same builder, so folding, merging and leaving out reach across it and its cost is
  its nodes' (the same as the nodes put in by hand). A sub-graph on its own compiles to a Slang function to show.
  A Slang node is a function the shader declares once (named from its code), called as one step with its other
  outputs read from it, merged for the same inputs, never run on the CPU (previews striped, nothing after it
  hoisted), its cost guessed from its code. The panel: rows for a Slang node's name, ports and code, a sub-graph
  pick, a sub-graph's Inputs and Outputs; the search's Custom and Sub-graphs folders; New Shader's Sub-graph; the
  Inspector's sub-graph. Tests: inlining, sharing, costs equal to plain nodes, errors at the node (missing, inside
  itself, properties), Slang declared once and called once, ports added and taken away with their wires; on a GPU,
  a rim made with a sub-graph and a Slang node against the same in plain nodes.
- **Particle graphs ✅.** A `.voxshade` with `particles` ends in an **Update Output** (Force, Velocity) and a
  **Look Output** (Color, Alpha, Size), read from a particle's Age, Life, Seed, Velocity, Position, its Obj's
  place, Time, Delta Time, and the colour and size its settings give; each compiles to `particleUpdate` and
  `particleLook`, its properties folded in as numbers. The registry keeps particle graphs apart and numbers them;
  their code goes into `project_particle_graphs.slang`, and the particles' step and drawing (`particle_sim`,
  `particles`) are compiled with it as material shaders are, calling a system's graph by its number
  (`shaders/particle_custom.slang`). A Particle System's **Graph** row picks one (`ParticleSystem::graph`, the
  engine's `ParticleGraphs` resource); one with an Update has its system simulated, one with only a Look leaves it
  stateless. The panel offers particle inputs and outputs, previews a particle's life across the ball; New
  Shader's Particle Graph starts as a swirl round the Obj that grows and fades. Tests: compiling, inputs and
  outputs kept to their graphs; on a GPU, particles coloured by a Look and sent up by an Update (a Look alone
  moves nothing), and 300,000 particles in 0.854 ms with the graph against 0.772 ms without (least of sixty).
- **Pictures on wires ✅.** A picture property's node gives its picture (`PortTy::Picture`) and the **Sample** node
  reads whatever picture is wired in; a sub-graph's input can be a picture (`Pin::picture`), followed back through
  the sub-graphs it is handed into to the property it is (`ir::Picture`), so its reads are the shader's own. A
  particle graph's picture property names its picture (`Property::picture`); the engine loads it with the
  system's, and the system hands its graph up to three in the room the graph number left
  (`GpuParticleSystem::graph_pictures`), read at full size in the step and the vertices
  (`particleGraphPicture`). The panel: Picture as an input's type, a picture pick, Sample in the search, picture
  wires only between picture ports. Tests: wires, sub-graph pictures the same work as read in place, errors at the
  node; on a GPU, particles coloured by their graph's picture, white before it is loaded.
- **VoxShade from `vox` ✅.** A tool builds a shader node by node: `voxshade.read` (the graph as its file holds it,
  each node's ports by number and label, whether it compiles and each error at its node, its Slang on asking),
  `voxshade.kinds`, `voxshade.node.add`, `.set` and `.remove`, `voxshade.wire` and `voxshade.unwire` (refused
  where the panel refuses the drag), `voxshade.property.set` and `.remove`, and `voxshade.write` for a whole
  graph; through `vox mcp` alike. In its panel where it is open there, as a step to undo; saved and compiled
  either way. Manual: VoxShade's From a terminal. Tests: a pulsing glow built, wired and compiled through the
  calls, a loop and a missing port refused, a node's kind and numbers changed, a property taken out with its node,
  and a node added to a graph open in its panel.
- **Material variants ✅.** A material names its **Parent** and takes that one's values, keeping only what it
  changes; changing the parent changes its variants, except where they set their own. The Project panel's
  **Create Material Variant**, and the Inspector's Parent field, which keeps a material's look as it becomes a
  variant. `material.variant`, `material.get` and `material.set` from `vox editor call`; scripts name materials as
  before. Manual: Materials' Material variants. Tests: values laid over a parent's, written back as only what
  differs, a chain and a loop, a custom shader's properties one by one; through the calls, a variant made, changed,
  following its parent's change, refused as its own parent, and made whole.
- **VoxShade work moved to the vertex stage ✅.** A surface's work that changes across a triangle in a straight
  line, a UV tiled and scrolled by properties and the time, is worked out at the vertices and carried to the
  pixels in four numbers, the costliest first; its nodes say **Once a vertex** and the bar counts it apart. A
  shader's `varying` function, which hand-written shaders may declare too, and `SurfaceInput.varying`, carried by
  every pass that draws a custom material. Manual: Custom Shaders' The varying function, VoxShade's What a node
  costs. Tests: a tiled, moved UV moved and a sine left at the pixel, its cost counted apart, turned off; on a GPU,
  a UV moved two hundred times drawing the same squares as at every pixel, and no slower (0.343 ms against
  0.346 ms, least of 60 frames).
- **Particle Systems, the stateless path ✅.** A `ParticleSystem` component (`voxear_render::particles`): a round
  with a stream and a burst, looping or once; each particle's lifetime, speed and size ranges, its end size, colours
  and opacity as it starts and dies, intensity, gravity, drag and spin; Point, Sphere, Cone or Box shapes; Alpha or
  Additive blending, lit or glowing, soft before what they meet; a seed. Every particle is worked out where it is
  drawn (`shaders/particles.slang`) from its slot and the system's time, its slot coming round once its last
  particle died, so nothing is kept between frames and every machine draws the same; drawn after glass, the farthest
  systems first. The engine starts each as it appears (`ParticlePlayback`); scenes, prefabs, the Inspector, copy and
  paste, undo, the Hierarchy's + menu and Add Component ▸ Effects; C# `Obj.Particles`, `AddParticles`, `Play`,
  `Stop`; the manual's Effects ▸ Particle Systems.
- **Particle fog and curves ✅.** Particles are drawn after the fog, each fogged and hazed as far off as it is.
  `voxear_core::curve` has a `Curve` and a `Gradient` of up to eight keys, kept in place so they copy as plain
  values; a Particle System's size, opacity and speed over life and colour over life use them, the shaders reading
  their keys; the Inspector edits them on a graph and a strip in their rows (`curve_fields`), the field Vehicles'
  tyre curves were waiting for. Curves from C# came with Particle hits and curves from scripts.
- **Smoke, stage 1 ✅.** A `Smoke` component fills a grid of 32³ cells out from its Obj, nearest first in half
  cells across the 26 round each, as much as a ball of its size holds, against the colliders that stay put and past
  none in the way (`voxear_engine::smoke`; in the editor, colliders made for the fill), noting how far out each cell
  is so it spreads from its middle. The renderer marches the smokes at half size (`shaders/smoke.slang`): cells blended
  and read through drifting noise so its edge billows, the sun through the cloud and its shadow map, the light round
  it, fogged as far off as it starts; then lays them over the scene, each pixel from the half-size ones nearest it in
  depth. Lasts and thins away.
- **Smoke, holes ✅.** Each smoke keeps its last 32 shots and 5 blasts (`SmokeHoles`): a shot opens a tunnel half a
  metre wide along its line, filling back in over a second and a half; a blast clears a ball, all but 2%, filling
  back in over five seconds. The shader carves them out, their edges ragged by its swirls; `voxear_engine::smoke`
  makes them where a line or a blast meets a smoke's grid, and `see_through` adds up how thick the smoke is along a
  line, holes and all. C# `Smokes.Shoot`, `Blast` and `SeeThrough`.
- **Smoke, polish ✅.** Smoothed over frames: each half-size march blended with last frame's, found where its light
  came from then and kept within the colours round it; the sun's shadow looked up a little off each step, differently
  each frame, so shadows in it soften; lamps light it; swirls through and through, thinner by the eye, so it reads
  from inside; a fresh blast pushes it into a thicker shell. At the end of its life it disperses: breaking up from its thin
  swirls into wisps, rising and drifting apart in broad slow swirls, thinning to nothing. Drifting in the wind and filling again as walls change came with Smoke, wind and
  changing walls.
- **Smoke, fog look ✅.** By default smoke is a bright, dense white fog. It thins towards open air over the outer
  **Softness** share of each cell's depth from its edge (`SmokeFill::inside`, worked out with the fill), its thin edge
  frays into wisps (**Wisps**), and light scatters right through it over three orders, the last standing for all the
  rest (**Self Shadow**); **Billows** brings back round rolling puffs. Mist drifting through smoke keeps each its own
  look, blended by thickness at each step. The march goes on past a gun held up within a metre of the eye, so no rim
  shows round it as the view turns.
- **Smoke, wind and changing walls ✅.** A smoke's **Wind** (0 to 1) says how much the level's air carries it
  (`wind::level_air`, the Wind Zone's or the weather's). It leans downwind as it fills, each step's cost lowered
  along the wind, and in play drifts: the drawn cloud slides by its `SmokeFill::drift`, and once it has gone half a
  cell it fills again from the cell nearest where the wind took it, so it flows round walls and piles against them.
  Each smoke watches its edge (`SmokeWatch`): 192 cells a tick across all smokes are tested against the colliders
  again, and one that changed, as a door opening, fills it again. C# `Smoke.Wind`; the Inspector's **Wind**.
- **Simulated particles ✅.** A Particle System's **Space** (Local or World), **Wind** and **Turbulence** (with its
  size): any of them makes it a simulated system, its particles kept on the GPU and stepped each frame in one
  compute pass for every system and view (`voxear_render::particle_sim`, `shaders/particle_sim.slang`), and the
  Inspector's Simulated row says which. All share one pool, 36 bytes a particle, a run of it each, filled in a
  ring, so nothing is counted or sorted and they draw in the order sent out; only systems with particles out are
  stepped. A new particle starts where its age has it, so a system first seen running starts full. The wind is
  the Wind Zone's, gusts and all, as plants lean by it; turbulence is a curl of noise. **Project Settings ▸
  Quality ▸ Budget** (`[quality] particles`) is the most particles all may have room for, a million by default;
  the stats overlay, the Profiler and `vox render` count them. On an RTX 3070 a million are stepped in 0.19 ms
  and drawn in 0.9 ms. `samples/Effects` has a campfire, sparks, dust and a million sparks in a wind. C#
  `Space`, `Wind`, `Turbulence`, `TurbulenceSize`, `IsSimulated`. Tests: emission and the pool's room without a
  GPU; on one, a simulated system against one worked out from age, wind either way, turbulence, particles left
  behind, the budget, and a million timed.
- **Particle collision and forces ✅.** **Collision** set to Depth lands a system's particles on what the main
  view sees, by its depth: put back on the surface they have come to, whose facing is found from the pixels
  beside it, and sent off it by their **Bounce** and **Friction**, losing **Life Lost** of what life they have
  left; what is out of view stops nothing. The simulated particles' step moved in among the main view's passes,
  after its depth is drawn, for this. A **Force Field** component (`voxear_render::forces`: Attract, Repel,
  Vortex or Blow, a strength and a radius) moves the particles of systems whose **Forces** take it, as do
  blasts (`Particles.Push` from C#, `voxear_engine::particles::blast`), over in 0.3 s, and the pushers that part
  plants, which drive particles out of their way; 16 fields and blasts a frame. Scenes, prefabs, the Inspector,
  copy and paste, undo, the Hierarchy's + menu, Add Component ▸ Effects, and the field's reach drawn in the
  Scene view; C# `Obj.ForceField`, `AddForceField`, `ParticleSystem.Collision`, `Bounce`, `Friction`,
  `LifeLost`, `Forces`. `samples/Effects` has sparks bouncing down steps and a whirl in its dust. The manual's
  Force Fields. Tests: fields and blasts gathered without a GPU; on one, sparks landing, dying and bouncing on
  a floor, a field pulling either way, and a blast.
- **Particles off screen, far off, and the particle debugger ✅.** A system's reach (`ParticleSystem::reach`) decides
  whether a view sees it: unseen, or past its **Max Distance**, it is not drawn, and a simulated one that sleeps
  (**Off Screen**: Auto sleeps a looping one, Sleep, Keep Going) is not stepped, its time standing still until it
  is seen. Past its **LOD Distance**, a simulated system sends out fewer, down to a quarter. The step counts each
  system's particles alive; the Profiler lists each simulated system with its particles against its room, its
  state and distance, and `particles.report` gives the same. C# `OffScreen`, `LodDistance`, `MaxDistance`.
  Manual: Off screen and far off. Tests: reach, thinning and Auto; the script words and Inspector rows; on a GPU,
  systems unseen, kept going, thinned and too far told apart in the report, the one too far not drawn and the one
  behind waking when turned to; forty unseen systems of 5,000 particles, the whole frame 0.132 ms on the GPU
  asleep against 0.196 ms kept going (least of sixty).
- **Particle graphs' values on each system, and a Spawn Output ✅.** A particle graph's first eight numbers,
  vectors and colours are read from the system that runs it (`input.values[n]`,
  `GpuParticleSystem::graph_values`): each the system's own (`ParticleSystem::graph_values`, by the property's
  number) or the graph's, which the engine hands over (`ParticleGraphInfo::values`). Rows under the system's
  **Graph**, named as the graph names them; C# `SetGraphValue`, `GetGraphValue` and `ResetGraphValue` by place;
  `field.set` from `vox`. A **Spawn Output** (Position, Velocity) is a third stage, `particleSpawn`, run for
  each particle as it is born, from where the shape starts it; a graph with one has its system simulated. Manual:
  Particle graphs. Tests: values read where the graph reads its properties, the ninth worked in, Spawn compiled
  and its inputs kept to it, the script words, the Inspector's rows; on a GPU, one graph orange and in place on
  one system, green and lifted on another.
- **Particles sent out at a place ✅.** A playing Particle System sends out a burst anywhere: C#
  `ParticleSystem.Emit(count, position, velocity)`, or from one of its effect's emitters; `particles::emit` in
  Rust; `particles.emit` from `vox`. Each sets out from the system's shape round the place, on top of what it sends
  out itself, in room its **Emit Room** gives (a system with none is given some). At most 4,096 a frame, read by
  the step from a list of places. A play sets the values its effect shows from its first frame: C#
  `Particles.Play(effect, position, ParticleSetting.Of(…))`, `particles::play_with`, `particles.play`. Manual:
  Sending particles out at a place. Tests: the list kept a frame and room made, a play's values, the script
  words; on a GPU, bursts at two places sent out once each.
- **Sub-emitters and values an effect shows ✅.** An emitter of an effect sends out another of the same effect
  where its particles are born, die or strike something: **Sub Emitter** (Birth, Death, Hit), **Sends Out** by
  the emitter's name, **Count** and **Inherit Speed**. The emitter it feeds sends out nothing of its own and gets
  room for what its feeders send. The step writes each event, at most 4,096 a frame, and a pass after it sends
  them out from a head kept on the GPU. Works in an effect open on its own too. An emitter ticks which of its
  settings the effect **shows** (Rate, Burst, Lifetime, Speed, Size, Color, Intensity, Gravity, Light), and a
  Particle System playing it sets those under each emitter's name, up to eight. C# `SubEmitter`, `SetValue`,
  `GetValue`, `ResetValue`, `ParticleEvent`, `ParticleValue`; the rows reach `field.set`. Manual: Sub-emitters,
  Values an effect shows. Tests: the rooms fed and the values played without a GPU, the rows, the script numbers;
  on one, sparks sent out at the rockets' birth, death and strikes.
- **Particle collision out of view ✅.** **Collision** has two more kinds beside Depth. **Ground** lands particles
  on the ground and what stands on it, in view or not: heightmap Terrains by the heights the GPU already holds, the
  blocks of a world of cubes within 32 blocks of the camera (`particle_ground`, a bit a block, read again only as
  the camera goes on or a chunk changes), and the 64 Box, Sphere and Capsule colliders nearest the systems that
  use it, which the engine lists each frame (`ParticleColliders`, `particles::list_colliders`). **Rays** traces
  each particle's way each step through the scene the GI traces, by the GPU's rays or in software, meshes and
  all, for at most 65,536 particles a frame (`shaders/particle_rays.slang`). Both bounce, slide, lose life and
  tell hits as depth collision does. C# `ParticleCollision.Ground` and `Rays`; the Inspector's Collision; the
  manual's Collision. Tests: the blocks kept and read again, the colliders listed without a GPU; on one, sparks
  behind the camera striking a terrain, blocks and a collider by Ground and a terrain and a slab by Rays, and
  none by Depth.
- **Particle effects, textures and starters ✅.** A Particle System's **Effect** plays an effect in place of its
  own settings: several emitters, each a Particle System's settings with a name, played together, each a system
  of its own to the renderer and the simulation (`voxear_render::effects`). Eleven starters are built in (Fire,
  Smoke, Sparks, Dust, Rain, Snow, Blood, Muzzle Flash, Explosion, Magic, Mud), and a project's own are
  `.particles` assets (`AssetKind::Particles`): **New Particle Effect…** copies a starter, the file is an
  `[[emitter]]` table each, read by `Content::particle_effect` and taken up again when it changes, and its
  Inspector lists its emitters. **Texture** draws particles with a built-in texture (Puff, Flame, Ring, Flare,
  Shard, made on the CPU when the renderer starts, most of them four shapes to a picture) or a project's
  picture with its **Tiles**, one picture a particle or, with **Animate**, each in turn over its life;
  **Stretch** draws them along their way; **Delay** holds an emitter back. The engine lists the effects and
  pictures the world's systems name for the renderer each frame (`particles::resolve`). An effect that plays
  once plays again while selected in the editor. `samples/Effects` has a row of starters. C# `Stretch`,
  `Delay`. Tests: references, the built-in textures, an effect's file, and each starter drawn on a GPU.
- **Editing effects, and playback ✅.** A `.particles` asset opens on its own as a prefab does, in place of the
  level: an Obj an emitter, each with a Particle System (`particles::effect_scene`), so the Hierarchy adds,
  removes, renames and orders emitters and the Inspector edits them, with undo and copy and paste as anywhere.
  Save writes the Objs' Particle Systems back as the effect (`scene_effect`, in `Levels::save`), and systems
  playing it take it up. The bar over the Scene view names the effect, with Back and Close Effect. A playback
  strip over the Scene view, for a selected Particle System or every emitter of an open effect: pause, Restart,
  a speed (1×, 0.5×, 0.25×, 0.1×, 2×) and a scrubber; an effect that ends plays again. Particles run on a time
  of their own for it (`ParticleTime`, `ParticlePreview`), the engine's but for the preview. Tests: the
  particles' time, an effect to a scene and back, and in the editor an effect opened, played, edited and saved.
- **Lit smoke and lights from effects ✅.** A lit particle with two maps is lit from six sides: the light from
  its right, left, top, bottom, front and back is worked out where its quad is placed, the sun's through its
  shadow and each lamp's from its cluster, and each pixel takes its share of each from the maps
  (`particleLightSix`). The built-in Puff has maps of its own, made with it as a ball of smoke, so every lit
  Puff is; a project's picture names its second as its **Light Map**. Animated pictures fade one into the
  next. A system's **Light** casts a point light in its colour, a stream's flickering and a burst's flashing
  and fading as its particles die, to its **Light Range**; the 16 nearest shine (`particles::lights`, added
  beside the lamps). The Fire, Explosion, Muzzle Flash and Magic starters cast one. C# `Light`,
  `LightRange`. Tests: the maps, a flicker and a flash, and on a GPU a puff lit from either side by a lamp and
  a floor lit by a system.
- **Six-way lighting for flipbooks: explosions, fire and smoke ✅.** Flipbooks lit from six sides by the
  scene's sun, sky, GI and every clustered lamp with their shadows, the light worked out at each corner of a
  particle so a lamp lights the near side of a big puff more. The second map's alpha is a temperature: a
  system's **Emission** glows it through its **Emission Ramp** (the fire ramp of embers, flame and a white core
  when it has none), over Lit or not. **Six-Way Lighting** turns the maps off to compare. The format is the one
  smoke tools write (right, top, back and opacity; left, bottom, front and temperature), so baked flipbooks import
  as they are. The engine bakes its own from a small simulation of balls of gas flung out, rising, swelling,
  cooling and folded by billowed noise, lit through the smoke from each side (`six_way::SixWayBake`):
  explosion, smoke and a looping fire. Built-in **Fireball**, **Billow** and **Blaze** flipbooks baked on a
  thread as the renderer starts, and the **Fireball**, **Smoke Cloud** and **Bonfire** starters.
  `particles.bake_flipbook` bakes a project's own into two pictures and gives them to a Particle System.
  C# `SixWay`, `Emission`, `EmissionRamp`, `ParticleTexture.Fireball` and the rest. `samples/Effects`' **Six-Way
  Lighting** level: a low sun, a lamp and a light going round the smoke. Tests: the bake (lit sides, heat that
  cools, loops, threads alike), the Inspector's rows, the ramp from scripts, and on a GPU the maps on and off, a
  fireball glowing and cooling and a ramp's colour. Measured on an RTX 3070 at 720p: 1,200 two-metre smoke
  particles over the middle of the screen draw in 0.55 ms lit from six sides against 0.30 ms as a ball.
- **Flames that lick ✅.** The Blaze flipbook is no longer balls of gas: each frame is a column of flame from a
  bed, narrowing to its tip, its sides pushed about by noise flowing up and torn by noise drawn out upward, more the
  higher, so the base burns whole and the top licks apart in tongues, hottest in its heart, with no smoke of its
  own. A Particle System's **Upright** (`upright`, C# `Upright`) starts each picture the right way up rather than at
  a turn of its own. The Bonfire's flames are upright, black but for their glow, added to what is behind, with
  their smoke showing only once risen past them: they had been turned every way, and drawn grey and lit as smoke as
  their colour ran to white over their lives. Tests: a bake whole at its base and in tongues at its top with
  nothing cold showing; the Inspector's row; the C# field; on a GPU, one of the Bonfire's flames orange and taller
  than wide.
- **Explosions with fire and soot ✅.** The Fireball flipbook bursts out at once, burns white-hot, then goes to soot in
  patches with curls of fire between them rather than dimming evenly, at twice the detail. The **Fireball** starter
  is a vehicle or fuel tank going up: a first pop, the blast, torn panels, trails and black smoke within a second.
  New **Grenade** and **Ground Blast** starters (C# `ParticleEffect.Grenade`, `GroundBlast`), and a **Plate** particle
  mesh. Fire that glows by its temperature lights what is round it from its middle, not from the ground under it. A
  burst with a **Delay** goes off: it was passed over when its system was stepped while it waited, so no explosion had
  its smoke. `samples/Effects`' **Explosion** level plays the three with the air bent round them. Tests: soot beside
  fire in the bake, a delayed burst, dark smoke, each starter drawn on a GPU.
- **Particle sorting ✅.** Alpha particles are drawn the farthest first, so a near puff covers a far one whatever
  order they were sent out in. Only where blending needs it: Additive and Distortion particles, meshes and ribbons
  are not sorted. A compute pass sorts each system of up to 2,048 particles in one workgroup, 32 systems a view,
  the nearest first; the vertex shader reads its particles through the order. No setting: `ParticleSorting(false)`
  as a resource turns it off, for comparing. Tests: the rule; on a GPU, a stream rising at the camera shows its
  nearest particle in front, and its last sent out with sorting off.
- **Mesh particles' LODs and shadows ✅.** A Particle System drawn as a mesh draws a coarser LOD of it as far
  off as one would show no difference, sooner or later by its **Mesh LOD Bias**, and with **Cast Shadows** (on
  unless turned off) its particles cast the sun's shadows, with virtual shadow maps or cascades.
  `system.CastShadows` and `MeshLodBias` in C#; `cast_shadows` and `mesh_lod_bias` from `vox editor call`. Tests:
  which LOD each distance and bias picks; the Inspector's rows; the C# fields; on a GPU, a cube particle's shadow
  on the floor, in pages and in cascades.
- **Flipbooks moved by motion vectors ✅.** A Particle System playing through a flipbook with **Motion Vectors**
  on moves each picture's pixels along their way as it fades into the next, so a few pictures play smoothly. The
  built-in flipbooks have their own; a project's picture has them worked out from its pictures, or takes a
  **Motion Map** of its own; **Motion Strength** scales them. `system.MotionVectors`, `MotionMap` and
  `MotionStrength` in C#; `motion_vectors`, `motion_map` and `motion_strength` from `vox editor call`. Tests: the
  vectors worked out from a moving and a still blob; the Inspector's rows; the C# fields; on a GPU, a blob moving
  between two pictures drawn halfway shows once, halfway, rather than twice.
- **Fast particles and anti-aliasing ✅.** TAA is told where flat particles move fast across the screen: each
  marks the tiles it crossed since last frame, and TAA keeps less of its history there, so a spark stays bright
  and leaves no smear. Nothing to set; on whenever TAA is. Tests: on a GPU, fast sparks under TAA fade when it
  isn't told and keep far more of their light when it is.
- **A picture along a ribbon ✅.** A Particle System whose **Trails** are a **Ribbon** and that has a Texture
  lays it along the ribbon by its **Ribbon Picture**: **Stretch** once from the Obj to the oldest end, riding with
  the particles, or **Tile** once between each particle and the next. The picture's left to right runs along the
  ribbon, its top to bottom across. `system.RibbonPicture` in C#, `ribbon_picture` from `vox editor call`.
  Tests: the Inspector's row; the C# field; on a GPU, the Puff tiled along a carried ribbon breaks into puffs and
  stretched along it stays one.
- **Particles in the fog volume ✅.** A Particle System's **Fog Volume** puts its particles into the fog where it
  is drawn as a volume, in place of drawing them: mist, dust and lingering smoke lit as the fog is, with the
  sun's shafts through them and lamps glowing in them. A compute pass adds each particle into the froxels it
  covers before the fog volume is worked out. Flat Alpha particles only; without volumetric fog they draw as
  pictures. The Inspector's row, `system.FogVolume` in C#, `fog_volume` from `vox editor call`. Tests: on a GPU,
  a bank of mist thickens the fog in place of its pictures.
- **Trails and mesh particles ✅.** A Particle System's **Trails**: **Particles** draws each a tail along the way
  it has come, a strip through the last 15 points of it, which the step keeps after the system's particles in
  the pool, one a tick of the trail's clock, so a tail is as long in seconds as **Trail Time** says whatever the
  frame rate, bends round a bounce and curls in turbulence; **Ribbon** joins the particles in one strip in the
  order they were sent out, which the ring already has them in, reaching on to the Obj while it sends them.
  Both narrow or fade with their particles, are drawn with the particles' own pixels, and never thinner than a
  couple of pixels, fading instead. **Mesh** draws each particle as a mesh that tumbles as its Spin says, as wide
  as its Size across: a built-in Cube, Ball, Chunk or Rod (`voxear_render::particle_meshes`) or a model's first
  mesh with its own material under the system's colour, lit as a surface is, in a pass of its own that draws
  into the depth, so meshes hide one another and the flat particles behind them, and writes its own motion for
  anti-aliasing and motion blur; a simulated one tumbles as fast as it is going, so it lies still once landed.
  The Sparks, Explosion, Fire
  and Magic starters' sparks, embers and motes have tails, and the Explosion's debris and the Mud's clods are
  Chunks. `samples/Effects` has a ribbon, rubble and shell cases. C# `Trails`, `TrailTime`, `TrailWidth`. Tests:
  the meshes, a tail's room and its values without a GPU; on one, tails, a ribbon, and meshes lit, glowing,
  hiding sparks and lying still once landed.
- **Half-size particles ✅.** A system of soft flat particles wider than 0.06 of its distance from the camera is
  drawn into a half-size target, each pixel tested against the scene's depth, and laid over the scene from the
  four half-size pixels round each pixel, weighted to those tested against a depth like its own, so nothing
  bleeds over what stands in front. Systems further off than any of those are drawn before, the rest after.
  6,000 overlapping puffs draw in 0.70 ms against 2.26 ms at full size (640×360, RTX 3070). Tests: on a GPU, a
  column of smoke the same either way, a post in front of it kept clean, and the cost.
- **Playing effects from scripts ✅.** `Particles.Play(effect, position)` plays an effect at a place, upright,
  with its up along a direction, turned, or on an Obj to go where it goes; `voxear_engine::particles::play`
  gives it an Obj of its own (`PlayedEffect`) that the engine takes away once the last of its particles has
  died, or for one that loops, once stopped. Each play has a seed of its own, mixed into every emitter's
  (`particles::seed_of`), so two explosions differ; the same seed gives the same particles, for a networked
  game. C# `ParticleEffect` is an asset type with the starters as `ParticleEffect.Explosion` and the rest, a
  field of it picked in the Inspector from the starters and the project's effects, and `ParticleSystem.Effect`
  reads and sets a system's. `samples/Effects` plays its explosions, muzzle flashes and mud from a script.
  Tests: plays, seeds and clearing up without a GPU, and the C# API without the engine.
- **Particle hits and curves from scripts ✅.** A Particle System's **Hit Events** (with Collision on) has the
  step write each strike, where, the surface's facing and how hard, the first 512 a frame among every system,
  copied back with the counters and read once that frame is done (`particle_sim::ParticleHit`,
  `Renderer::take_particle_hits`); the engine tells scripts before LateUpdate, `OnParticleHit` on the behaviours
  of the system's Obj and `Particles.Hit` for every listener (managed callback `particle_hits`, API version
  78). C# `Curve` and `Gradient` types, and `ParticleSystem.SizeCurve`, `OpacityCurve`, `SpeedCurve`,
  `ColorGradient` and `HitEvents`. Tests: on a GPU, strikes on a floor from the system that tells and none from
  one that does not; curves in words and hits told only of systems still there; the C# types.
- **Two-sided materials ✅.** A material's **Two sided** draws it from both sides, from draw lists of their own
  that skip back-face and cone culling, the back lit as a front; glTF materials marked double-sided import
  two-sided and stay so once cooked and when extracted. Materials can also clip by alpha. Manual: Materials.
- **Megascans from Fab ✅.** A download's zip or folder dropped on the editor, picked with Import New Asset or
  found in a watched Downloads folder becomes a folder of its textures, a `.material` and its models, with a LOD
  Group prefab for one with a model for each LOD; plants and scans open behind import two-sided. **Open Fab**
  shows the store. Manual: Megascans from Fab.
- **UI shaders ✅.** A `shader` style property draws an element's background with a built-in effect (`shimmer`,
  `stripes`, `scanlines`, `static`) or a project's own `.shader` that writes a `ui` function, its parameters the
  element's custom properties; the same in games, UI Panels in the world and the editor's own UI. Manual: UI
  Shaders.
- **Distortion ✅.** Bends in the picture that part its colours as they bend. A **Distortion** component on an Obj
  (Ring, Disk, Ripple, Twist, Zoom or Haze; facing the camera or flat; stepped in blocks for a voxel look; played
  once, looping or always on), Particle Systems with the **Distortion** blend, and `[post.distortion]` for the
  whole screen: a lens, fringes, a ring, glitch bands or blocks, steps and a tint, set by post volumes. All draw
  into one image the composite reads, tested against depth. Presets from scripts, `Distortion.Play` (shockwave,
  ground shockwave, blast, ripple, heat haze, portal, lens, block shockwave) and `Distortion.Pulse` (hit, damage,
  shockwave, glitch); `distortion.play` and `distortion.pulse` from the command line; the Inspector and the
  Lighting page. Manual: Distortion. Tests: the shapes, presets and pulses, the settings, and on a GPU each kind
  bending a picture.
- **Decals ✅.** A **Decal** lays a picture onto whatever stands in its Obj's box: Scorch, Hole, Splat, Crack or a
  project's picture, tinting what it lies on and glowing, faded on surfaces turned away, and drawn in square pixels
  for block worlds. A Particle System's **Hit Decals** leave one where each particle strikes, sized, turned and
  chanced, fading over their life and cooling. `Obj.AddDecal`, `DecalPicture` and `ParticleSystem.HitDecal` in C#;
  `decal` and `hit_decal` from `vox editor call`. Manual: Decals. Tests: pictures read back, marks fading and the
  oldest going, the box along the surface; strikes leaving marks; the Inspector's rows; the C# fields; on a GPU,
  decals darkening and glowing on a floor, and a mark faded by its age.
- **Flat particles' shadows ✅.** A flat Particle System's **Shadow Density** darkens what lies under its
  particles in the sun, by how much each covers, with virtual shadow maps or cascades; puffs over each other add
  up. `system.ShadowDensity` in C#; `shadow_density` from `vox editor call`. Tests: the Inspector's rows; the C#
  field; on a GPU, smoke puffs shading the floor, darker the denser, in pages and in cascades.
- **Blending in any order ✅.** A Particle System's **Any Order** blends its Alpha particles in any order, into a
  weighted sum laid over the scene: right however many particles there are and where systems that use it cross.
  `system.AnyOrder` in C#; `any_order` from `vox editor call`; `ParticleAnyOrder` as a resource puts every Alpha
  system in any order or none. Tests: which systems are still sorted; the Inspector's rows; the C# field; on a GPU,
  a red and a blue puff showing whichever is nearer, as the sorted pair does, the sky round them untouched.
- **Values from scripts to custom shaders ✅.** Global values: a `.shader` file's struct marked `[Globals]`, of
  properties alone, which every custom shader reads as `Madness.now()`, from a buffer of 64 `float4`s written once a
  frame (`voxear_render::ShaderGlobalValues`, from `voxear_engine::shader_globals`). Scripts set them through the
  `ShaderGlobals` class a source generator makes from the project's `.shader` files, so a value taken away is an
  error where it is set: `Shader.SetGlobal(ShaderGlobals.Madness.Sanity, 0.3f)`, a number, a vector or a colour,
  held in its range; they start at their defaults with each play. `shader.globals` and `shader.global.set` from
  `vox editor call` and `vox mcp`. And each Model Renderer's and Mesh Renderer's **Custom**, four numbers of its
  own carried in its instances, which shaders read as `SurfaceInput.custom` and `VertexInput.custom`: through
  instancing, GPU skinning, shadows (a vertex function's wobble moves its shadow) and far meshes, whose looks keep
  it (far meshes file version 3) and whose cells draw their Objs once it changes. `ModelRenderer.Custom` in C#;
  the Inspector's Custom, scenes, prefabs and `field.set`. Manual: Custom Shaders' Values from scripts. Tests: the
  `[Globals]` struct read and its code; values held and kept as shaders change; the generator's names and a value
  taken away; a script setting both; on a GPU, one global value turning two shaders' materials red, and one model
  drawn by two Objs in their own colours, one moved by its Custom, its shadow with it. Not yet: a renderer setting
  any of its material's own properties for itself, a per-object property override, and a picker for a
  `ShaderGlobal` field in the Inspector; global values in UI, look and particle shaders.

## M8 — Terrain ✅ (done)

Heightmap terrain first, then digging, generation, block worlds and smooth voxels: each its own
component, sharing generation, surfaces and plants where they fit. Gameplay data (heights, voxels, collision, saves)
is worked out on the CPU, the same on every machine; drawing, culling and erosion run on the GPU. The design is in
[ARCHITECTURE.md](ARCHITECTURE.md#terrain).

- ~~**Terrain you can see and walk on:**~~ done: a `voxear_terrain` crate (heights in tiles of 256 quads that share
  their edges, held as `Arc`s so a change to one leaves the rest; the ground between heights two triangles a quad,
  split as Jolt splits height fields; rays over it; CDLOD patch picking; the `.terrain` file and its `.heights`
  beside it, byte planes then LZ4). A Terrain module and component: heights read from the asset with or without a
  renderer, flat where missing, made from a 16-bit heightmap picture where the file names one. Drawn by the GPU
  from a buffer of tile slots that only changed tiles are copied into (**Terrain uploads**), patches picked on the
  CPU for the camera and each sun cascade and drawn from one indexed grid, each vertex sliding onto the next level's
  grid (geomorph), shaded by the forward passes' own fragment shaders: early, so hills hide what is behind them,
  into the cascades and the depth passes; a coarse mesh a tile for the GI's rays and the sea floor, which only rays
  see (`INSTANCE_RAYS_ONLY`). Jolt height fields a tile, made again for a changed tile and moved with the Obj; rays
  and collision events give the terrain's Obj. Editor: Add Component makes one on its own asset; the Inspector sets
  Data, Size, Resolution, Heightmap and Height, Material, Texture size, Detail distance and Cast shadows, each
  undoable, kept as the asset's in memory and written when the level is saved; New Terrain in the Project panel;
  the Scene view picks and places on the ground. C#: `Terrain.HeightAt`, `NormalAt`, `TryGetGround`, `Raycast`,
  `Exists` (native API 60). Tests: crate, GPU (hills with no cracks between levels, a ridge's shadow), physics, scene
  files, the editor and scripts. Manual: Terrain.
- ~~**Layers, stamps and sculpting:**~~ done: the `.terrain` file's layers as the terrain's source (base height,
  then Import, Stamp, Noise, Sculpt, Spline, Terrace and Smooth, each with a blend of Add, Subtract, Max, Min, Set or
  Multiply, an opacity, height and slope masks with a feather, and sizes in metres; a Phase 1 heightmap read as an
  Import layer). Composed on the CPU, tile by tile on worker threads with a border of 16 samples for what looks at
  its neighbours, over the tiles a change reaches; while a layer is edited, the ground below it is kept, so a brush
  or a dragged stamp makes only that layer and those above it again (release: 4097² from four layers in 0.3 s, a
  brush-sized change in 14 ms). Noise from integer hashing, the same on every machine. Sculpt layers' rasters are
  shared tiles in a `.layers` file, left out of builds; `.heights` keeps a hash of the layers it was made from, and
  heights made from other layers are made again on load. Editor: Layers, Sculpt and Settings along the top of the
  Terrain section, as Unity has them; the layer list (top first, picked, switched, dragged, removed, Add Layer by
  kind) with the picked layer's settings under it; brushes Raise or Lower (Shift), Smooth, Flatten, Set Height
  (Ctrl+click takes the height), Terrace and Noise, painting in the Scene view under a ring on the ground, `[` `]`
  for size and with Shift strength; a picked stamp's outline and its dots to move, turn and size it, a spline's
  points to move; each stroke or drag one step to undo. The GI's meshes for rays wait until a tile stops changing.
  Tests: compositing, masks, brushes, rasters and files; GPU (a changed tile is drawn changed); the editor (layers
  from the menu, a stamp's dot dragged, a stroke in the Scene view, each undone); layers made on load. Manual:
  Layers, Sculpting. Later: a picture dropped onto the layer list adds a Stamp layer of it in the middle, sized from
  the picture; a mesh (a model or one of its meshes) stamps its top, rasterised from above at 256² and only under its
  triangles; the Stamp brush lays the brush's picture or mesh once a click, turned and raised by its rows, Shift
  lowering, and the same as `Terrain.Stamp` / `TerrainEdit.Stamp` from scripts (a picture or mesh named by a 20-byte
  key in the saved edit); ground past 15,625 m, where heights stop keeping whole 1/1024 m steps, shows a warning under
  the list. `vox editor call terrain.get`, `terrain.pick`, `terrain.layer.add`, `terrain.surface.add` and
  `terrain.brush`. Tests: a mesh's top, stamps and stamp edits; the editor (picture and mesh stamps, the brush and the
  warning from calls, each undone).
- ~~**Surfaces, painting and holes:**~~ done: up to 32 surfaces in the `.terrain` file, each a material (picked from
  the project's, read through the bindless table, so no texture arrays), its tile size, how sharply it meets the
  others by its height picture, and triplanar for cliffs. Surfaces stack from the ground's own up, each covering
  those below Everywhere, where Painted, or by Height and Slope (the layers' masks, with edges that wander by a
  noise of their own), what was painted added to or taken from that, so rules follow the ground as it changes. Each
  sample keeps its four largest shares, worked out on worker threads over the tiles a change reaches (4097² with
  three ruled surfaces in 0.3 s, a brush-sized change in 1.4 ms) and kept in `.heights` beside the heights, so a game
  reads them as made. The fragment shaders blend the four samples round each pixel, then by height, through a hook
  the forward and depth passes call for terrain. Holes: a Holes brush under Sculpt (Shift fills), a bit a sample,
  every triangle touching one cut away in drawing, shadows, rays, `TryGetGround` and physics (Jolt's no-collision
  height). Editor: the Paint tool, its surface list (Add Surface opens the material picker), the picked surface's
  settings and the brush; each stroke one step to undo. Tests: shares, painting, holes and files; GPU (32 surfaces
  each where its shares are and blended between; the ground below seen and sunlit through a hole); physics (a ball
  falls through a hole); the editor (surfaces added, painted, a hole cut and filled, each undone); shares read as
  written and worked out again when the surfaces change. Manual: Surfaces, Painting, Holes. Later: a material
  dropped onto the surface list adds it; against repeats, Hex tiling (three readings a picture, each hexagon moved
  and turned by a whole-number hash), a far span blended in with distance, colour variation over tens of metres, and
  a basemap distance past which each surface is its pictures' average colour, one read in the place of a dozen; rules
  by curvature (against the ground a set size round) and by flow (hectares draining through, gathered 64 samples
  uphill so a tile is weighed alone the same as whole). Worlds of blocks leave the repeats off, a picture a face.
  Tests: curvature and flow rules, a tile alone against whole; GPU (plain repeats every tile, hexagons do not, the far
  span repeats at its own size, the basemap one colour, variation wandering it).
- ~~**Plants on terrain:**~~ done. Placed plants: a plant's place, turn, size and lean are a `Plants` component of
  its own (in `voxear_scene`), so a server with no renderer has them; the Foliage's Paint tool paints its plant
  onto whatever is below the brush, terrain or mesh, to a density, between two sizes, leaning with the ground as
  far as asked, off ground too steep and no nearer than its spacing, Shift to erase, each stroke one step to undo.
  A plant taken away is only marked gone, so nothing is built again and the rest keep their numbers; trunks
  collide as a static capsule each, which a ray names the plant of; a Cut prefab is made where a plant cut down
  stood. C#: `RaycastHit.Plant`, `Plant.CutDown`, `Remove`, `Exists`, `Position`, `Size`, `Plants.Query`; a save of
  the scene keeps which plants are gone (native API 63). Manual: Painting and Cutting Plants. Grass: up to eight
  kinds a terrain in its `.terrain` file, each a mesh and material, a density, sizes and a draw distance, growing
  everywhere, where painted, or on a surface as thickly as it covers, off steep ground; a byte a kind a sample,
  worked out on worker threads over the tiles a change reaches and kept in `.heights` (version 4). Each view
  scatters every kind on the GPU round its camera on a grid fixed to the world (same blade, same place), out of
  holes and out of view, into a run of blades per kind and ring of distance with room for every cell the ring
  reaches, drawn by indirect draws with the GPU picking each ring's level of detail by its mesh's error; no
  instance of the scene's each, so past the 65,536 cap. Sways and bends as Foliage does; no shadows. Editor: the
  Terrain's Grass tool, its list (Add Grass opens the mesh picker), each kind's settings, the brush growing it or
  with Shift digging it up, each stroke one step to undo. Material files gained `cutout`. Tests: densities and
  painting; GPU (half a field of 85,000 blades drawn, half bare); the editor (grass added and dug up, undone); grass
  grown on load. Manual: Grass. Scripts dig grass up or grow it, every kind or one by its mesh
  (`Terrain.ClearGrass(point, radius, kind)`, `GrowGrass`, `TerrainEdit.Grass`; a terrain without that kind is
  left alone); test: flowers dug from a field of grass and flowers, the grass left. Each kind's Healthy and Dry
  colour and Colour spread tint its blades in patches over the level, worked out on the GPU from smooth noise on
  whole-number cells, two octaves turned against each other (`grassTint`, a blade's tint carried in
  `VertexOut.tint` in place of its instance's); tests: a white field drawn green and straw in patches, every blade
  tinted; the rows set from a terminal and drawn. Scatter layers by rule for placed plants: see More terrain
  generation. Far grass: past a kind's reach the ground takes its look (`terrainFarGrass` in terrain.slang, each
  terrain's kinds in `GpuFarGrass`), its material's average colour tinted between its healthy and dry colours in
  the blades' own patches (`grassDryness`, shared with the blades), over as much ground as its blades would hide
  (`GrassLook::cover`: density by size, at most 0.9) where its densities say, its bumps smoothed, coming in over
  the last fifth of its reach as the blades thin out; terrains with surfaces and without; nothing to set. Test: a
  field drawn 10 m out seen from 30 m up, green and straw in patches where it grows, bare ground where not. Blocks
  version: a Block World's ground cover already takes its plants' colour far off. Impostors for far grass done:
  each kind's Card distance (0 for none) draws it past its blades as cards, a tuft a card, out to that distance,
  in cells at least three blades' across, coming in over the last fifth of the blades' reach as they thin out (the
  reach the view's budget gives them, so a crowded view's cards start where its blades end), each a comb of six
  spikes facing the camera as tall as the blades, lit with its normal leaning up as the ground under is, in its
  material's average colour, solid, tinted in the blades' patches (`card_job`, `grassCardVertex`,
  `sampleAverage`); one draw without indices a kind, at most 65,536 cards. Terrain files, the Inspector's Card
  distance row, `field.set` after `terrain.pick`. Test: a field seen along the ground from a bare patch, nothing
  over the horizon without cards, tufts over it with them, fewer out to 30 m. Blocks version: a world of blocks'
  ground cover past its reach as cards of its plants' cubes. Still to come: the view's budget for blades
  (`near`) passed on so a crowded view's far colour starts as near as its blades end.
- ~~**Changing terrain from scripts:**~~ done: edits (raise, crater with its rim, flatten, paint a surface, cut or
  fill holes, grow or clear grass) as small commands applied straight to the tiles they reach, in nothing but sums,
  products, square roots and smoothsteps, heights to whole 1/1024 m steps, so the same edits make the same ground on
  every machine; physics and drawing follow by pointer, a crater takes away the plants in it. Each edited terrain
  keeps the ground as built and its edits (`TerrainEdits`), saved or sent as the smallest of three forms: the edits
  (about 20 bytes each), each changed tile as how it differs from the one built (heights as steps from their
  neighbours' foretelling, shares and grass XORed, byte planes, zstd), or the two chosen a tile at a time. C#: `Terrain.Raise`, `Lower`, `Flatten`,
  `Crater`, `Paint`, `CutHole`, `FillHole`, `ClearGrass`, `GrowGrass`, `TerrainEdit` and `Terrain.Apply`,
  `CaptureEdits` and `ApplyEdits`; `MaterialAsset` names a surface by its material, with a picker; a save of the
  scene keeps the edits; RPCs carry `byte[]` (native API 64). Tests: edits on a tile's edge, both forms read back
  exactly, sizes; a script's crater, physics following it, and edits put back from bytes and from a save. Manual:
  Changing Terrain from Scripts. Later: the form chosen a tile at a time (two thousand raises on one tile and three
  craters on others in 267 bytes, against 36 KB as edits and 4.5 KB as tiles), and a player who joins sent every
  edited heightmap terrain's edits with the level's other edits, by the engine, in pieces, the stamps they lay
  resolved on their machine; tests: the mixed form read back exactly and loaded onto a terrain as built, and a
  dedicated server's mound and crater reaching two players who join after. Grass is dug or grown by kind too, its
  mesh named (`Terrain.ClearGrass(point, radius, kind)`; see Grass).
- ~~**Tracks in snow and mud:**~~ done: a Track Maker component (width, depth) presses its path since last frame
  into a map of the ground round each view's camera (1024 texels a side, 6 cm each, scrolling by holding the world's
  cells modulo its size), where it touches the ground; each texel keeps its deepest press and the time of the latest.
  Surfaces gained Tracks (how far they give) and Fills in (seconds). The ground's pixels march the eye's ray down to
  the tracks' floor, bend the normal by its slope, pack it darker, and where deep show the first surface beneath;
  nothing collides with tracks. The pass is skipped when nothing presses and the map stays put. Editor: Track Maker
  under Add Component ▸ Terrain; a surface's Tracks and Fills in. Tests: map scrolling and makers' paths; GPU (a track
  pressed into snow showing the ground, staying when lifted, forgotten when scrolled past, filling in). Manual:
  Tracks and Snow. Grass lies flat where a Track Maker trod, on any surface, standing up again over its kind's
  Springs back time (0 keeps it flat); blades turn down about their foot and stop swaying (GPU test: trodden blades
  cover more ground from above, then stand again). Later: tracks in the depth and the sun's shade (the depth pass
  writes the floor's depth, conservatively; a march from the floor toward the sun through the map shades it under a
  track's wall at 6 cm, finer than shadow maps), and a far map of 25 cm texels, 256 m across, pressed alongside, so
  tracks stay four times as far off. Tests: both maps' scrolling and the world's origin moving them; GPU (a track
  kept after the near map scrolled past it, forgotten past the far one; a low sun across a track shading its floor,
  along it not). A block world's faces take no tracks yet.
- ~~**Wet ground, puddles, lava and glitter:**~~ done: a surface's Liquid (None, Wet, Puddles, Lava) and Glitter, so
  each goes where the surface covers, by rules, paint or a script's paint. Wet: darker and glossier. Puddles: water
  standing where the ground lies below the lowest of a ring round it (craters and ruts fill, slopes that dip drain),
  ruffled by the Wind Zone's wind, and rivulets down slopes that fade where thinner than a pixel. Lava: the
  surface's pictures as a crust cracked into plates carried down the ground's fall in two cross-faded sets, glowing
  by its heat (lava's functions now shared with lava Pools and Streams, `shaders/lava.slang`). Glitter: grains
  catching the sun, in shadow dark, fading out by 40 m. Tests: GPU (wet darker, water only in the puddled crater,
  lava glowing, sparkles only with Glitter). Manual: Wet Ground, Puddles and Lava. Later: a terrain's lava lights
  what is round it, as lava lakes do, with rectangle lights over the squares of ground it covers round the camera
  (12 m, out to 60 m, the nearest 16 with the lakes' and rivers'); blocks of lava light by block light. Test: GPU (a
  wall lit orange beside a terrain's lava, dark beside rock).
- ~~**Models blending into the ground:**~~ done: a material's Ground blend (`ground_blend` in its file, metres; the
  Inspector's row): the forward shader finds the terrain under the pixel (the view's terrain records, ended by an
  empty one), and up that far from the ground blends to the ground's own surfaces there, all ground and facing as it
  does where they meet, the edge wandering, further up what faces up; over holes and off terrain, nothing. The
  terrain's surface sampling moved into `shaders/terrain_ground.slang` for it. Tests: GPU (a red block's foot takes
  the green ground, its top stays red, red to the ground without). Manual: Blending Models into Terrain.
- ~~**Digging from scripts:**~~ done: dug ground as voxels where a terrain is dug, two a sample (a quarter metre on
  half-metre ground), in chunks of 32 a side and columns of them 16 samples a side; a column's chunks made from its
  heights (`height − y`) on its first dig, its inside samples (and those between dug columns) holes in the heights.
  Shapes (ball, capsule) dig or fill only corners within two voxels of their surface, clamped to that band and set
  to 1/1024 m steps; ground a dig opens takes its surface. Marching tetrahedra (six a voxel along its diagonal, so
  neighbours share faces) meet the heights on a column's outside faces exactly, with no crack. Drawn from a pool of
  vertices a terrain (chunks made again when they change, by pointer), by the terrain's own pipelines, triplanar,
  the dug surface blended over what was opened; grass grows over dug columns' holes; a mesh body a chunk; rays,
  `HeightAt` and physics find the floor. Edits Dig, Fill, Tunnel and Explode (a bowl with its lip thrown up), saved
  as commands or chunks (edits version 2). C#: `Terrain.Dig`, `Fill`, `Tunnel`, `Explode` (native API 66). Tests:
  no cracks or gaps along a column, rays and floors, save forms, GPU (a pit drawn whole, grass round it), physics
  (a ball in a pit, a character along a trench), a script's explosion. Manual: Digging.
- ~~**Digging in the editor:**~~ done: the Sculpt tool's Dig and Fill brushes (a ball a dab where the ground is
  now, following the pointer over the level the stroke began at, Strength how deep, Bares the surface laid) into a
  Dig layer of strokes; Spline layers with Dig on dug as a trench (Add Layer ▸ Trench): a cross-section of floor,
  leaning walls, a fire step on the front and a parapet heaped along it, swept along the line a couple of metres at
  a time over the ground. Digging layers lay no heights (left out of compositing and its hashes) and are dug after,
  in order: as a terrain loads, and in the editor again only when they or the heights under their columns change.
  `.heights` keeps none of the holes digging cuts. A spade icon. Tests: trench profile, strokes read back, holes
  left out of saves; the editor (a dig, a trench, each undone); a trench dug as a terrain loads. Manual: Digging,
  Sculpting, Layers.
- ~~**Dug ground finished:**~~ done: Smooth begun on dug ground evens it out into the Dig layer (each corner near the
  surface towards the six round it, a few passes a dab, never on a face shared with ground not dug). Dug chunks keep
  their triangles once made, shared by drawing and physics, made on background threads of the terrain's own
  (`voxear_terrain::workers`); drawing and physics keep a chunk as it was until its new triangles are done, and a
  tile holed for newly dug columns until theirs are, so nothing shows or falls through; a terrain loading or first
  seen makes all of them at once. Digging itself shares its chunks over every core (a 4 m crater: 36 ms to 5 ms).
  Each chunk is made at three levels of detail, its points gathered into cells of two and four voxels with those on
  its faces kept, so levels meet with no gap; a view draws the chunks it sees, each at the level the ground round it
  is, runs side by side in the pool as one draw. The tiles' meshes for rays leave out dug columns and carry their
  chunks at their coarsest, so bounced light sees what was dug. Tests: smoothing a trench's lip and leaving the face
  with ground not dug, background triangles and tiles waiting for them, coarser levels with the same edges on their
  faces, a view's picks, rays' meshes over a pit, GPU (the pit whole from far off), the editor (Smooth on dug
  ground, undone). Manual: Digging, Sculpting.
- ~~**World generators:**~~ done: `.worldgen` assets (`voxear_terrain::generate`): a seed, Scale, Sea level and
  Height, three fields read through one warp (Continents, Ruggedness, and Ridges as ridged noise whose crests run in
  long branching lines, their Sharpness set), and four curves drawn smooth through their keys without overshoot
  (Coast and Inland over continents, Relief over ruggedness, Peaks from valleys to crests): ground = Coast + Inland ×
  Relief × Peaks, then Crags on high peaks and Bumps everywhere. Presets: Battlefield Plains, Rolling Hills, Alpine,
  Archipelago, Canyons. Only sums, products, square roots and `floor`, so a seed makes the same bits everywhere.
  A Generate layer (Add Layer ▸ Generate, which picks the project's generator or makes one beside the terrain) lays
  it, Set, from an Offset in the generator's world. New ▸ World Generator; its Inspector: the five settings, and
  under Advanced the fields, warp, curves (graphs drawn as the generator reads them), crags and bumps; each change
  saved and the open level's terrains generated from it made again, as are those edited outside the editor. A
  sprout icon. Tests: the same bits for a seed (a hash), smooth curves through their keys, fields filling their
  range, presets found by shape, a layer across a tile's edge, the editor (a Generate layer, a preset picked).
  Manual: Generating Terrain. Chose four curves combined over nested ones: easier to edit, coasts into ranges alike.
- ~~**Gullies in generated ground:**~~ done: a generator's Erosion, Gully spacing and Gully octaves: in each octave,
  stripes laid round jittered points run down the slope the ground has after the octaves before (its slope from
  four nearby heights, each octave's own adding to it), V-shaped on their floors, cut deeper the steeper the ground
  up to about 30°, never raising it, so small gullies run down the walls of large ones and into them; ridges and
  valley floors left; shallower towards the sea and never below it. Polynomials only, still the same bits for a
  seed. Tests: only cutting, gullies across the slope, level ground left, the hash. Manual: Generating Terrain.
- **Generator graphs**, in parts: a world generator as a graph of nodes; a graph editor with a preview on every
  node; more kinds of node and the presets as graphs; biomes as nodes; overhangs, caves and cave rooms as nodes.
  - ~~**The graph and its evaluator:**~~ done: a `.worldgen` holds its seed, scale and sea level and a graph
    (`generate::Graph`: nodes with numbers of their own, wires from outputs to inputs, and the values it exposes as
    rows of the generator's own). Kinds of node a file each under `generate/nodes/`, saying their ports and values
    for the editor to draw: Landmass (all a generator was, in one node, the same bits), Climate, Noise, Constant,
    Math, Curve, Output. Compiled when made (`generate::compile`) from the Output back along the wires into steps
    that fill rows of numbers, shared where two do the same work, in an order the wires alone set; run 512 places
    at a time (`generate::eval`), each place by itself, so a batch gets the bits each point gets alone. A file from
    before graphs reads as a Landmass and a Climate wired to the Output and makes the same ground. A generator is
    never changed, only replaced, with a hash of all that decides its ground: saved with only a node moved it keeps
    its place in `Content` and nothing is made again, and a terrain's kept heights remember their generators'
    hashes. The Generate layer asks for a padded tile at once, block worlds for a chunk column.
    A graph with a loop or no Output still makes ground and says what is wrong (`WorldGen::faults`). Inspector:
    a landmass's settings as before; any other graph, its seed, scale, sea level and exposed rows. Tests: an old
    file's hash, a landmass in a graph against itself, batches against single places, text read
    back as written, the hash following the ground alone, broken graphs, block chunks by hash before and after.
  - ~~**The graph editor:**~~ done: the Generator panel, opened by a double click on a `.worldgen` or Open Graph in
    its Inspector. A canvas that knows nothing of generators (`graph_canvas`, for other graphs later): drawn, as
    the UI cannot scale a subtree, each node a pooled element of shapes with labels at a font size that follows
    the zoom, wires as short lines; the wheel zooms in steps about the pointer, the middle button or Alt moves
    the view (the UI's pointer now hears the middle button), a drag moves the picked nodes on a grid or boxes
    them, a drag from port to port wires them where the owner allows (`Graph::connect` on a copy decides), a wire
    let go on nothing asks for the search, and Delete, Ctrl+D, Ctrl+C and Ctrl+V, F and Space do as they say. The
    search is the object picker, with the kinds of node in their folders. The picked node shows in the Inspector
    as rows made from its kind's values (`world_gen_inspector::ValueRow`, one arm a kind of value), seldom-needed
    ones under Advanced, a value standing in for an input hidden while that input is wired; a context click on a
    row's label exposes it, and the generator's own Inspector is the same rows: Preset while its shape is a preset's,
    Seed, Scale, Sea level, what it exposes, and Open Graph. The graph has its own undo (whole generators kept,
    changes within 800 ms to one value or to where nodes are merged), which Ctrl+Z, Ctrl+Y and Delete reach while
    its panel or the Inspector showing it was the last pressed in. Saved once nothing is held, so the level's
    ground is made again when a drag ends; the previews follow every step, on a thread of their own
    (`generator_previews`): a picture of every node's first output from one texture, and the ground in 3D as a
    block coloured by height, coarse at once and refined to 257 by 257, turned by a drag. The square of the
    world they show is kept in the file (`generate::PreviewArea`), out of the hash. A graph's faults show on the
    nodes at fault. Tests: the canvas without a GPU (zoom, moving, picking, wiring, the search, what is drawn),
    the history and copies, the previews' image and mesh, and in the editor a graph opened, a node added from the
    search, wired, undone and redone, a value exposed, and the terrain following. Manual: Generator Graphs.
  - ~~**The node library and starter graphs:**~~ done: twelve more kinds of node, a file each. Sources: Cells
    (the ground nearest each of a scatter of points: how far the point, how far the cell's border, a number of the
    cell's own) and Falloff. Shape: Terrace, Clamp (its corners rounded), Blend by a mask, Warp, Smooth; Math
    divides too. Masks eased in over a feather as a layer's are: Height Mask, Slope Mask, Curvature (ridges and
    valleys apart), Climate Mask (the eight biomes' ranges as presets). Gullies as a node on any height, by a
    landmass's maths (`landmass::Gullied`, which both use), each octave joining the floors of the one before with
    no step. A node that reads round a place (a slope, a curvature, an average, gullies) makes rows of places and
    asks for its input there. Angles are rows in degrees kept as rise over run (`ValueKind::Angle`), their feathers turned
    by sums and products, so nothing that makes ground uses trigonometry. Five graphs to start from
    (`generate::starters()`), under the presets' names and tuned by eye against them: Battlefield Plains (streams
    cut into nearly level ground, shell holes from two scatters behind a Craters row), Rolling Hills (smooth hills
    with valleys that branch), Alpine, Archipelago (ragged coasts, shallows, islets) and Canyons (stepped high
    ground, canyons along ridged lines with floors at one level, ravines down their walls), each with its height
    and a few more values as rows. Files made from a landmass preset are untouched. Tests, for every node: its
    range, batches against single places, its text read back; a
    hash of each starter's ground, the same unoptimised and optimised; a tile of each timed against a
    landmass's. Manual: Generator Nodes. In the editor, New ▸ World Generator makes the Rolling Hills starter, and a
    generator's Preset row picks among the starters while its graph is one's still, whatever its rows are set to
    (`Starter::shapes`); a single landmass, as a file from before graphs is, keeps a landmass's presets, and a
    graph of its own has no Preset row, since a preset would take its place. A preset picked with the graph open
    is a step of the graph's to undo. Tests: the row's kinds and a starter picked without a GPU; in the editor a
    new generator's graph, another starter picked and undone, an angle typed in degrees.
  - ~~**Biomes as nodes:**~~ done: a **Biome** node (`nodes::BiomeLayer`) lays one `.biome`, picked from the
    project's in its Inspector, where the mask wired into its Where is over a half, its border wandering by its
    Ragged; Biome nodes stack through their Under into the Output's new **Biomes**, the topmost covering a place
    winning, so any mask places a biome (climate, height, slope, a painted map, noise). Compiled into a program of its
    own (`WorldGen::biomes`, out of nothing else's hash), built of steps the GPU runs, so Voxel Terrains lay them too:
    the number rides in the rock's row and is kept beside each column's climate. A world of blocks or a Voxel Terrain
    whose generator has them takes its biomes from the nodes (`blocks::biome_list`), and its blocks, tints, vines,
    structures' biomes, scripts' `Biomes.At` and the GPU's ground all read the laid one; each biome's land is blended
    in by its node's mask (`land::add_layered_land`). **Write Biomes into Generator** (and `block_world.write_biomes`)
    moves a world's list into its generator as Biome nodes with masks of their ranges, widest at the bottom, and each
    block's Cover into a biome of its own laid on top; the Biomes list then shows the laid ones. `biomes.at` gives the
    biome of points from `vox`. Tests: layers over a mask, batches against single places, read back, ragged borders,
    a list written and laid where the climate put it, covers on top. Manual: Generator Nodes (Biome), Biomes (Biomes in
    the generator). Not done: a heightmap Terrain's surfaces by the biome laid, in place of their climate ranges.
  - ~~**Voxels:**~~ done: the Output has a **Volume** beside its height, how far into the ground each place in
    space is. It compiles into two programs (`compile::Voxels`): one run once a column, making what its nodes read
    of the ground (a height, a mask), and one run once a cell, given its middle, its size and those rows carried
    up; a Field is only worked out a cell at a time where a node moved the cells it asks about. The ground under
    the caves is compiled beside the whole, for far levels, for telling open air from a cave's, and for layers.
    Nodes: Solid, Noise 3D, Overhangs (pushes through a mask, steep ground with none wired in, its octaves fading as
    blocks grow too large to hold them), Tunnels, Chambers, Combine (Union, Subtract, Smooth). `WorldGen::volume`
    gives `carried`, `carried_grid` (masks made at every fourth column and read between) and `densities`. Block
    worlds and Voxel Terrains make their ground from it (`blocks::generate`); a generator
    with none has the world's own Overhangs and Caves wired into a copy of its graph as the same nodes, seeded as
    they were, so a world with Overhangs at 0 keeps its blocks to the bit, and **Move to Generator** in the Block
    World's Inspector writes them into the generator with their amounts as its rows. Hillsides are no longer
    pocked: only steep ground is pushed. Layers are counted down each column from the open air, through chunks and
    past caves, so the under block no longer shows through; drawn smooth,
    fills are distances (the number over how fast it changes from block to block), the top block follows slopes as
    a skin and walls are bare, and a corner takes the kind of the ground its surface passes beside. Tests: cells in
    a batch against each alone, from every core; the hash following the Volume; each node; a Field carried and bent; grids agreeing where they overlap; layers on overhanging
    ground of cubes and smooth; the moved numbers making the same ground; the editor moving them. Manual: Block
    Worlds, Voxel Terrain.
  - ~~**Cave rooms:**~~ done: a room is a prefab of **Cave Shape** Objs (Ball, Half Ball or Box; Carve or Fill;
    Chance; Inner Margin) and **Cave Exit** Objs, outlined in the Scene view and built with the usual tools. A
    **Cave Network** node (`generate/nodes/cave_network.rs`, `generate/caves`) lists rooms by prefab and weight and
    keeps each one's shapes and exits as numbers in the generator's file, which the editor reads from the prefab
    when it is picked, saved or changed on disk (`voxear_engine::caves`), so making ground reads no prefab and a
    joining player needs the generator alone. Rooms lie in the regions of a grid, turned by quarter turns and
    mirrored so their exits face what they join, with tunnels from exit to exit: wound lines of sixteen pieces with
    a level floor. **Endless**: a room a region from a hash of the region, a tunnel between neighbours where a
    hash of the pair says so, each room Depth under the ground at its own middle, some with a way up to the
    surface; whatever reaches a region is gathered from it and the two rings round it, so a chunk made alone
    meets its neighbours.
    **Level**: a main path walked over the grid without crossing itself and side rooms off it, laid out when the
    generator is compiled. `WorldGen::caves` gives the rooms as they lie, and scripts read them as `Caves.Rooms`,
    `Caves.Start`, `room.Exits`, `room.SpawnPoint()`, with `Caves.Of(world)` and `RoomsNear` under them. A **Cave
    Level** preset beside the five. Tests: a cell alone against a batch; a chunk column alone
    against one made among its neighbours; hollows whole across region lines; every room of a level reached from
    the first through the blocks; a prefab read, changed and read again, in the engine and in the editor; a
    script finding rooms, exits and floors. Manual: Caves.
  - ~~**Caves made by rules:**~~ done: a Cave Network's list holds rooms made by rules beside prefabs, each kind
    with a weight (`generate/caves/made.rs`, `RoomRules`: Size from and to, Shapes, Height, Roughness, Floor,
    Pillars, Hanging Rock, Ledges, Exits, Exits Apart). A made room is round shapes that overlap (domes, balls,
    squashed balls) run together smoothly into one hollow, sized and placed from the room's own seed; a level
    floor through its lowest third; pillars, hanging rock and ledges put back, none in the way to an exit or
    between two shapes; exits set at its walls. Its walls come in no further than a margin it works out from its
    own shapes, and the noise is coarser the rougher the walls, so roughness closes nothing and opens no hollow
    apart. Tunnels: a width for each between **Tunnel Width** and **Widest**, **Wander**, a **Slope Limit** (one
    too steep is wound wider, so longer and gentler), **Branches** (dead ends off a tunnel) and **Loops**. An
    endless network's regions are taken sixteen at a time (`caves/joins.rs`): the largest group of rooms that
    touch are joined as a tree by numbers from the seed, with some of the joins left over made for loops, and two
    sixteens join through a pair of facing rooms both pick alike. A level takes made rooms and loops too. Places
    on a room's walls, floor and roof (`PlacedRoom::walls`, `floors`, `ceilings`; `room.WallPoints`,
    `FloorPoints`, `CeilingPoints` for scripts), for ore, crystals and plants to come. The Inspector lists a
    generated room's rules under it, and the Generator panel shows one such room by itself, its roof away, while
    its Cave Network is picked. A **Caves** preset: hills over halls and chambers without end. Tests: a made
    room one hollow whatever its seed, its exits open at the roughest; a cell alone against a batch and the
    same bytes from the file; a chunk alone against one among its neighbours; every room of sixteen regions
    reached from any other through the blocks, and the next sixteen through their side; a level of made rooms;
    places on rock. Manual: Caves.
  - ~~**Caves at several depths:**~~ done: an endless Cave Network has **Layers** of rooms, **Layer Depth**
    apart, for tall worlds. A region's middle number is its layer; each layer is joined as one network by its own
    numbers, and ramps join a room to the room beside it one layer down (`Joins::ramps`: one a district of sixteen
    regions, more with Loops), wound longer under the Slope Limit as any tunnel is. What reaches a region is
    gathered for every layer at once. Tests: a ramp in every district, both ends agreeing; rooms at each depth;
    two layers one cave through the blocks; a cell alone against a batch; one layer the bits it was.
  - ~~**Tall worlds, tablelands, arches and raised land:**~~ done: a chunk column leaves out what nothing is in.
    A Volume says how deep its ground may be anything but solid (`Compiler::set_depth`) and between which
    heights ground stands or is hollowed apart from a column's own (`Compiler::note_span`, `Volume::spans`); a
    column asks only the cells between, and whole chunks of rock are one block (`Chunk::tidied`). A column 1024
    blocks tall takes 4 ms plain and 39 ms over three layers of caves. Nodes: **Plateaus** (tablelands at uneven
    heights, walls, rubble, ramps of steps, a river and its canyon), **Arches** (bridges found a region at a
    time across low ground between two high places) and **Raised Land** (islands over the ground, floating or
    on a stalk). Both show in the far view (`Volume::standing`, `far_tile`). Presets **Mesas**, **Sky Islands**
    and **Highlands**. Tests: a tall column the blocks it is asked whole; levels and walls; a ramp walked up;
    an arch's opening and top; a window through a ridge with the ridge whole over it; islands clear of the
    ground; both in far tiles. Not built: shelves hanging off cliffs.
  - ~~**Spires, fins, chasms, roofs and great peaks:**~~ done: **Spires** (towers of rock, tapering, leaning and
    banded, in clusters), **Fins** (thin tilted blades in rows that run alike across the land), **Chasms** (rifts
    and sinkholes cut into the ground wired in, sheer or in ledges, with Floor, Walls, Sunk and Rim beside the
    height), **Roof** (ground laid back over a chasm at its Rim, with holes and pillars, so a chasm becomes a
    cavern under land like any other) and **Peaks** (ranges of sharp ridges with horns over level land). Spires,
    fins and roofs say where they stand a column at a time, as raised land does. The Output's **Sunk** lets a
    biome keep to ground sunk under the land round about (`BiomeDef::sunk`, `WorldGen::sunk`), so a chasm's
    floor and a cavern's grow their own. Presets **Karst**, **Shattered**, **Great Peaks** and **Rifts**. Tests:
    spires solid up their cores and open beside; fins thin and leaning their dip; chasms sheer, sunk as deep as
    cut, kept to a mask; a roof at the land's height with holes open to the floor and pillars to it; peaks with
    level land between and narrower tops the sharper; a chasm's floor taking the sunk biome under a roof taking
    the land's; each preset pinned; GPU renders of all four.
  - ~~**Rivers, lakes, waterfalls and currents in endless worlds:**~~ done: a **Rivers** node finds drainage over a
    jittered grid of points 64 m apart, each draining the steepest way down and a hollow spilling over the lowest
    point within two of it whose way does not lead back; catchment counted from the points within half a kilometre
    up each way, the same whichever tile works it out, so rivers run unbroken through an endless world. Rivers
    widen and deepen with their catchment, wind, cut their beds and valleys, raise banks where the ground is lower
    than their water, pour over waterfalls into pools where a stretch drops past Falls, and run into and out of
    lakes in hollows. The Output's **Water** and **Falls** fill a world of blocks' columns with its Sea block,
    waterfalls as falling water; a river's blocks keep its current in their fill (`flow::current_fill`), its
    ripples drift that way, and water pushes: Buoyancy drifts, sunk bodies are dragged along the bed, and a
    Character Controller is carried as its **Water Push** says (C# `WaterPush`, `AddPush`, `Pushed`). Every land
    preset runs rivers. Tests: banks hold their water in; water runs downhill; waterfalls over pools; river blocks
    flowing their way with no water against air; a crate, a boulder and characters in a river.
  - ~~**Great caves, mouths in hillsides and no loose rock:**~~ done: a Cave Network with no rooms of its own makes
    great halls (60 to 100 m, pillars, hanging rock, ledges) and chambers by rules, joined by tunnels 12 to 18 m
    wide; its new **Mouths** makes some ways up the hall itself where the ground falls steeply beside it, set level
    with the ground below and back into the hill, a wide smooth passage running out level from its floor to the
    hillside. A world's own Caves over 0 add such a network. Regions look at their diagonal neighbours' rooms too,
    as great halls reach over corners. Generated chunk columns clear every piece of ground of 256 blocks or fewer
    left loose in the air, followed into the columns beside where it reaches past the sides. A river's surface
    steps down in eighths of a block. Tests: halls, wide tunnels and mouths with a level way out; hollows whole
    where regions meet; no loose ground left; a GPU render from inside a mouth.
  - ~~**Dungeons break into caves:**~~ done: a dungeon's room nearest a cave room of the world's generator, within its
    new **Caves** reach (48 blocks by default), cuts a rough walkable tunnel through to that room's floor, so the
    caves and the dungeon are one. Its reach grows by as much, so every column the tunnel crosses builds it. Test:
    dungeons on the Caves preset break through to a cave room's floor, and with no reach none do.
  - ~~**Dungeons with design:**~~ done: dungeons are planned as a graph on each floor (a threshold, two ways round
    through a gorge or by a long stair to a pillared hall, a flooded hall and a chasm on to the end, loot off the
    side rooms, a shortcut home), at a third-person co-op camera's sizes (rooms 22 m across, halls 56 m long and
    28 m high, gorges 26 m deep, arenas 40 m), and carved into natural rock with soft edges, built stone laid crisp
    into them: columns and pointed arches, galleries, statues in alcoves, monoliths in water, an obelisk over a lava
    pit, a throne. Every space keeps `cover` blocks of land over and round it, escarpments, slopes and lake beds
    included; only the entrance comes up, sited from the land: a cliff gate, a temple door in a hillside, a sinkhole
    stair, a grand stair down from it. Ruin, wear, vines, braziers, crystal and daylight shafts are passes. The easy
    way in is a theme, a size and floors (Add Temple Dungeon makes the blocks and the structure); the full one sets
    entrances, cover, blocks by role, passes, sizes and your own pieces by role. C# `Dungeons`, `vox editor call
    dungeon.layouts` and `dungeon.starter`. Tests: every space under the land in rolling hills and on escarpments;
    floors down through set pieces to one boss, every space reached; a column built alone as among its neighbours;
    GPU renders of the entrances and every kind of space.
  - ~~**Few big caves, and trees off the shore:**~~ done: a world's own caves are a few wide ones by default:
    Tunnels at 72 m (lines some 6 m across), Chambers at 100 m, the Cave Network's rooms 192 m apart joined by
    tunnels 14 to 22 m wide; the ground beside river and lake water is kept whole where caves pass, so none opens
    onto the water. Trees, of structures and the starter Foliage, keep off the beach (2.5 m over the sea at least, or
    the biome's shore) and 6 m from rivers and lakes; a structure's new **By water** lets reeds and mangroves down.
    Tests: a cave cut open is a few large hollows (GPU render, and from inside); trees off the beach and river, and
    down to them by water.
  - ~~**Nothing over a cave's opening:**~~ done: trees stood where the generator's height put them, and caves,
    ravines and overhangs cut the ground away under them after, so trunks hung over the opening. Now a structure's
    place is read through the Volume as its chunk makes it: a tree needs ground three blocks down its trunk, a
    building and each town house under their middle and corners, else the place is left bare, near, far and on the
    map alike. Tests: no trunk over air on hills opened by caves and on cliffs cut by overhangs, before 41 of 413
    and 59 of 179; the map's and far view's trees are the chunks'.
  - ~~**Biomes, slabs and tints far off:**~~ done: an endless world's ground kept its block list only to its own
    top, under, base and sea blocks, so its biomes' blocks and slabs were lost; it keeps every block its ground is
    laid with now. Slabs are laid at every level, the far tiles too, and the far view takes a second, coarser
    lattice of tints, a point every 64 blocks over some 16 km. Tests: the far view's slabs match a coarse ring's; the
    ground's list keeps the biomes' and slabs' blocks; the engine keeps both tint lattices.
  - ~~**Rivers that start and end somewhere:**~~ done: a river reaching the sea widens over its last few metres
    of water into a mouth that cuts through the beach and meets the sea, and nothing is raised under the sea, so
    no banks run out over its floor; it runs on through the shallows past a last point standing on the beach. High
    ground counts for more of what drains into a point, flat lowland a quarter, so rivers start up on hills; every
    river rises from a spring's pool at its head, and one running into a hollow too shallow for a lake ends in a
    pond. No bank or rim is raised inside a lake. Tests: nothing raised under the sea and rivers meeting it; heads
    and inland ends that are pools; GPU renders of a mouth from above and from the sea, and of a spring.
  - ~~**Biomes that shape their land:**~~ done: a biome's new **Land** (`generate::land`) is the generator's own
    ground or its own Plains, Hills, Mountains (sharp peaks, bands of cliff, valleys), Tablelands or Pillars, with
    overhangs, pillars of rock and natural bridges. A world of blocks adds them to a copy of its generator's graph
    as Peaks, Plateaus, Noise, Spires, Arches and Overhangs nodes, each kept to its biome by a Climate Mask
    and blended from the widest biome to the narrowest, so the land matches the blocks; rivers run down the land so
    shaped, and the engine hands the shaped generator to everything that asks about the ground. Spires and Arches
    gain a Mask. A Block World's **Land from** keeps the generator's ground round its start. The starter and
    showcase biomes come with land of their own. Tests: mountains rise where their biome is and the ground
    elsewhere is left; pillars stand only in their biome; GPU renders of mountains, pillars and tablelands.
  - ~~**Biomes one region at a time:**~~ done: a Block World's **Biome size** (768 m for ground newly generated)
    shares the world out among regions round jittered sites, each place the nearest after a smooth warp that never
    folds, so borders wander and no region breaks in two; a region's biome is chosen once from its climate at the
    sea's height (`generate::regions`). Biomes that keep to a height or sunk ground lie over regions where a place
    is within them, as snow on cold mountains. Blocks, plants, structures and tints follow the regions, and each
    biome's land is blended over a 96 m border by its region's weight. Tests: no place alone among others, pieces
    at least a small region, snow over regions, weights whole inside and eased across, columns their region's
    biome, land following regions; maps of a real project's biomes by climate and by region.
  - ~~**Rim land:**~~ done: a biome's new Rim land is wide upland plains ending in a near-sheer wall over a valley,
    nearly half the land, with fallen rock at the foot, a lip that hides the drop until one stands at it, and a
    ramp here and there; the starter Grassland is a Rim. Tests: sheer walls and level ground either side; renders.
  - ~~**Rock layers:**~~ done: a biome's rock lies in bands of blocks, each its own thickness, leaning and
    wandering a little (`generate::strata`), shown along cliffs, walls and caves, near and in the far view; the
    starter and showcase biomes have their own. Tests: every block of rock in its layer, faces of both layers.
  - ~~**A world of levels:**~~ done: a Block World's **Levels** lays its land at a few set heights, an area a few
    kilometres across at a time, each level grass, with sheer walls of rock where two areas of unlike height meet,
    rubble at their feet and ramps here and there; a high area meets the sea in a cliff. A new **Levels** node
    (`generate::nodes::levels`) does it from areas shared with the biome regions (`generate::areas`), so each area
    is one biome through. Each area has a character, by weights: plains, rolling, steps, canyons (ravines with
    natural bridges), spires, a cluster of peaks, or a basin; now and then a lone peak stands at a high area's end.
    A biome's land rolls over its area's floor as much as its character says, and its mountains stand as lone
    massifs. Snow counts its height from the floor, the world's start is open plain at the lowest level, and the
    starter biomes stay green up to 60°. Tests: areas at every level and character, neighbours mostly alike; level
    land at set heights with sheer walls; bare walls, ravines and bridges; a block world's columns on its floors
    over flattened mountains; renders of a real project's endless world.
  - ~~**Comments in graphs, and a world's land written into its generator:**~~ done: a generator's graph and a
    VoxShade shader hold comments (`Graph::comments`: a frame's corner, size, title and text), saved with the graph,
    old files reading with none, out of the hash and the compiled shader. The canvas draws them behind the nodes:
    its right-click opens a menu (Add Node, Add Comment, Add Comment Round Picked, and on a comment Edit and Delete);
    a drag of a comment's title bar carries every node and comment inside it, its corner resizes it, a double click
    edits its title and text in place; each change is a step of the panel's undo. `graph.comments` and
    `graph.comment.add`, `.set` and `.remove` reach them from `vox editor call` and `vox mcp`. A Block World's
    **Write Land into Generator** (and `block_world.write_land`) writes the nodes it laid into its generator at load
    (Levels, each biome's land, massifs, climate from the floor, spires and arches, rivers, its own overhangs and
    caves) into the file as ordinary nodes, numbered as the world numbers them so the ground is the same, laid out a
    part at a time each in a comment; the world then lays none in (`land_written`). Climate Masks and Levels keep to
    the world's regions by saved markers (World's Biome, Areas), and regions read the climate at sea level, so the
    written land cannot move them. Tests: comments saved and read in both kinds of graph; the canvas's menu, a
    comment round picked nodes, edited, moved with its nodes, resized and deleted; the calls on a generator closed
    and open in its panel, with undo; a world with levels, biome land, rivers and caves written out and read back
    making the same heights, climate and blocks to the bit.
  - ~~**Escarpments, not shelves:**~~ done: a world of levels now climbs in escarpments, long gentle slopes rising
    one way and now and then ending in a sheer wall, winding for kilometres and all facing much the same way, most
    of each fading away into the slope, over a broad climb from the lowest level to the highest. No wall stands over
    55 m and no basin sinks over 70 m, however far apart the levels are. Walls are cut back by gullies between
    buttresses, round over at the brow and stand over long aprons of rubble and woods. Areas of peaks raise ridged
    ranges of mountains 550 to 1200 m tall with foothills, kept a kilometre or two from the start; lone round hills
    stand in nearly half the areas; canyons wind as long ravines; spires are fewer and smaller; a biome's own land
    keeps a quarter of its height past 45 m. Areas' and biomes' borders bend hard so they wind instead of looking
    many-sided. Rivers in a world of levels start only from 40 ha of ground, so fewer and larger.
  - ~~**Wide lowland:**~~ done: a world of levels lies mostly low, the uplands rising out of wide lowland here and
    there, and a biome's land rolls less over the lowland than over the uplands; its rivers start from 24 ha, as
    flat land gathers less water. In a real project's endless world, land under 100 m over the sea went from 7% to
    55% and nearly flat land from 14% to 31%. Generators' version raised, so kept far views are made again.
  - ~~**Rivers to swim across:**~~ done: a world of levels' rivers are 24 m wide and 3.5 m deep where a square
    kilometre drains into them, on the same courses: most are 12 to 50 m across, and deeper than a player stands
    over most of their width.
  - ~~**River banks level with the water:**~~ done: a river's bed is a bowl, dropping steeply from its edge to a
    broad middle, and its banks stand a quarter of a block over its water, so in a world laid in half blocks one
    walks straight out; in some stretches the land rises at once from the bank, as on the outside of a bend, in
    others along a low strip. Where the land is lower than the water a low sloping rim holds it in, for ponds and
    lakes too, in place of flat-topped walls. Running on to the sea across wide lowland came with Great rivers to
    the sea.
  - ~~**Water that sits in the ground:**~~ done: rivers, pools and lakes no longer stand on raised rims of their
    own. The Rivers node reads the ground a few metres either side of each stretch and round each pool and lake,
    and keeps the water a quarter of a block under the lowest of it, falling along the stretch as the river does,
    so a pond fills its hollow and a stream cuts down into a slope; banks cut deep reach further back, so they are
    grown over rather than bare rock. Near Rolling Hills' rivers, dry ground raised over half a metre: 612 of 8130
    places before, 4 of 6998 after. Test: no rim raised round water.
  - ~~**Great rivers to the sea:**~~ done: a world of levels runs a coarse Rivers network first, over points
    256 m apart, from where four square kilometres drain: each great river is carried on 12 km past where it starts
    (the node's new **Run On**), broad and deep, across the lowland to the sea; a hollow spills only towards lower
    ground, the river cutting through the rim, and each turn is drawn as a curve. The fine rivers take the great
    ones' water in a new **Standing** input and run into it as into the sea. A Rivers node's outputs share one pass
    over the places, and a great network's cells keep the points that reach them, so ground is made no slower. Near
    CubeGame's start, pieces of river over a hectare meeting the sea in a 33 km square: 1 of 95 before, 24 of 149
    after. Tests: great rivers meet the sea where none did, one at least 60 m across, and no water stands over dry
    lower ground beside it.
  - ~~**Continents and open oceans:**~~ done: a world of levels' new **Oceans** (0.9; Levels node, Inspector and
    `vox editor call`) stands its land in continents, one to a place on a loose grid some 72 km apart (in
    CubeGame), a few places empty: each shaped by a broad noise into a whole land 25 to 40 km across, an hour or
    so to run across, with capes, gulfs and bays, and open ocean tens of kilometres wide between any two, so the
    next is reached by boat. The wired-in ground's own seas are filled on a continent, it lies deep under the sea
    out in the ocean, and makes the coast over a shelf between. The world starts on a continent a few kilometres
    in from its coast, the ground round the start kept. Land is about a tenth of the world.
  - ~~**A floor under the world:**~~ done: a generated world's lowest blocks are a floor (`BlockFloor`: on, two
    deep of the base block unless its file says otherwise; Floor, Floor block and Floor depth in the Inspector and
    `vox editor call`; `Blocks.FloorHeight` in C#, script API 89) that no change reaches, laid last over the
    ground, its caves and its water, near and in the far view; nothing a generator builds goes into it. Far off,
    plants and houses stand on the ground the world lays in, out of its rivers and lakes. Tests: far plants in no
    lake a world lays in; the floor near and far, kept by edits, gone when off.
  - ~~**An Infinite World template:**~~ done: `vox new --template infinite-world`, and the launcher's template
    picker, start a project in an endless world of blocks: land in levels with rivers, lakes and a sea, eleven
    biomes, trees, villages and dungeons, weather, a map and minimap, and a player of blocks with a camera that
    follows them. The template is a folder of the engine's (`templates/infinite-world`, shipped in every install, a
    fifth of a megabyte: settings, biomes, blocks, plants and structures, never saved ground), copied with the
    project's namespace put into its scripts and scenes and its assets' GUIDs kept. Manual: Starting an Infinite
    World. Tests: a project made from it opens, builds its scripts, makes its world round the player, who stands
    on the ground, and plays, with a close-up from its camera.
  - ~~**Haze to the horizon:**~~ done: the haze goes on building past its table's last slice, and where a level
    has a world without end it closes in at the far view's edge, so the last land fades into the sky in layers
    (`FarHaze`). Tests: a ridge fading into the sky where the view ends and 24 km off.
  - ~~**Endless worlds that load fast:**~~ done: a project's endless world with biome land, continents, rivers,
    dungeons and trees took over a minute to show its own blocks round the start and several to fill its view;
    now the ground within 64 m shows in about 1.5 s and the 256 m view in about 9 s, the far view settled in about
    12 s, on a busy 24-core machine. A generator works out only what is asked for: a Blend's left-out side, where
    its mask leaves it out for a whole batch of places (`Kernel::passes`), so a biome's land costs where it lies; a
    blend gives A or B to the bit at its ends. Cave rooms, river tiles, and whether each structure's site fits are
    worked out once and kept for every thread, a structure's sites a batch at a time; spires and arches keep what
    they found by place; kept sites are looked up by a grid, not one by one; biome valleys are cut along noise in
    place of reading all the ground again. Tests: the terrain crate's own; timings and pictures in release from a
    standing start, before and after.
  - ~~**A far view that does not read as rings:**~~ done: each ring fades into the next over its last column round
    where the world is looked at from, on a dither TAA blends (a clean cut halfway without TAA), and a coarse column
    fades out over 0.6 s as the finer columns over it, all made at last, fade in, where one swapped for the other in
    a frame (`RingFades`). A coarse column's sea is left out only while the finer columns over it are drawn
    (`RingFades::drawn_over`), so a ring's sea stays as the finer columns behind a moving camera go. Leaves past the sun's cascades take the sun a crown's leaves take between them, so far
    crowns are not flat sunlit boxes, and the ground far off takes the colour of the plants that stop being drawn
    on it, from their box models, as much as they would hide seen from the camera (`grow::Cover`). Tests: the
    streamer's fades and band, the tints' cover and its patches, a model's colour; renders of the far view flying,
    master swapping a shore at once and the fades taking half a second.
  - ~~**Far blocks no larger than a few pixels:**~~ done: **Far block size** in the world's quality, in pixels of a
    screen 1080 tall (3 on Ultra, 4 on High, 6 on Medium, off on Low), pushes the first coarser ring out as far as it
    must, each after it twice as far, until a ring's blocks show no larger where it begins, and draws the world's
    own blocks on past where they are made out to the first ring: columns made from the generator as the rings'
    are, meshed alone, drawn and never stood on, kept in the far chunks at level -1 (`StreamFrom::pushed`,
    `WorldBudget::far_pushed_for`). On High with metre blocks and a 70° view, the world's own blocks are drawn out
    to 384 m where they stopped at 192 m. In Project Settings, C# (`World.FarBlockPixels`) and
    `vox editor call world_quality.set far_block_pixels=`. Tests: the windows pushed out, by a part as well; those
    columns showing where the near do not, and the first ring and its fades starting past them; each preset's push.
  - ~~**Worlds made as fast as a camera flies:**~~ done: an endless world makes what is nearest first in metres,
    from where it is seen and where it is heading a second on, each coarser ring a little further off and coarse
    ground under finer columns last; a twelfth of the columns at once is kept for the rings and no more than a
    quarter are far tiles, so the ground round a flying camera and the horizon both keep up. The far view asks the
    generator only for ground that stands, never for caves; a Levels node lays each place once for its six
    outputs and a biome's region mask looks round each place once for every biome; the woods in a far tile share
    its water and climate; tints are worked out in the background, the frame never waiting. On a copy of a block
    game's world at High: the 196 columns round the camera made in about 6 s where 22 were made in 25 s, a far
    tile's spans 166 → 36 ms, and flying at 30 m/s the camera stays over its own blocks, where it flew through
    coarse ones. `vox render --real-time` keeps a render to its frame rate, to measure it. Tests: what is asked
    for first; the terrain crate's own.
  - ~~**Frames as quick moving as standing:**~~ done: a world without end's new chunks have their shapes to stand
    on made in the background and their bodies added when done, but for those within a chunk of a character or a
    body, and chunks changed, which are made at once; the chunks' meshes for rays keep their most common surface,
    so how they sound is not worked out again for all of them as each comes. `vox render --profile` says how the
    frames spread (the half, 95 and 99 in 100, how many slower than 60 and 144 fps) and what the frames slower than
    60 fps spent their time on. Flying at 30 m/s over a copy of a block game's world, frames slower than 60 fps
    went from 285 and 337 in 1,800 to 47 and 156, the 95th in 100 from 28–42 ms to 13–20 ms, with other work on the
    machine. Tests: physics' own, the engine's endless world, mobs and blocks, the renderer's blocks.
  - ~~**Far rings made in half the work:**~~ done: the roads between towns are walked once and kept for every chunk
    column and far tile they cross, where each walked them again, reading the ground twice at every turn, and a
    road's cells are laid once each; whether a structure's site fits, the dungeons' layouts and the roads are kept
    as asked for lately, the older half let go when full rather than all of them, as the pushed-out rings ask about
    millions of sites and a few hundred dungeons; a ring that builds structures into the tile its ground would be
    makes that tile from what its chunks asked of the generator; and with nothing nearer to make, the far view's
    tiles take every thread. On a copy of a block game's world at High from a fresh start, all the far view shown
    in 106 s where it took 212 s (its third ring in 89 s where it took 190 s), settled in 122 s where it took
    245 s, with 922 CPU-seconds of work where it took 1,595; the settled picture the same. Flying, more of the
    world is made and drawn, so frames cost more while it comes in. Tests: a tile made from a column's answers is
    the tile made alone; what is kept lately.
  - ~~**Block light:**~~ done: a world of cubes keeps light for each block, sky light and block light from 0 to 15
    (`blocks::light`): the sky's straight down through air, water and glass and a step less a block from there,
    shaded by leaves and blocks of parts, and the light of blocks that give it (a block's new **Light**, `light` in
    its file, `Block.Light`), worked out exactly for a box from the blocks within 15 of it, never saved. The
    streamer lights each column from the nine round it as its faces are made, and an edit floods its light again
    round itself, drawing again the chunks whose light changed. Each quad has a third word, its corners' light, the
    mean of the open blocks at each corner, and greedy merging keys on it. A Block World's new **Lighting**, Block
    Light by default (Scene for the GI path), with **Light color** and **Light strength**, lights its faces by it in
    place of the GI's probes: the sky's light by sky light, the sun past its shadows by it, caves dark and lamps
    warm, the same under every look. A window of light round the camera lights the fog, models and plants among the
    blocks, and block water too. `blocks.get` gives a block's light. On a copy of a block game's world: about 8 ms
    to light a column against 35 ms to mesh it, 8 ms for an edit, 50 KB a column, under 0.1 ms a frame on the GPU.
    Tests: light down a shaft and round a torch, flooded again as worked out whole; corners' light and merging;
    a sealed room dark, lit by a lamp, sky-lit as the scene is; the same picture with GI on and off.
  - ~~**Faster frames over block worlds:**~~ done: a chunk's box is where its faces are; the sun's cascades draw
    solid block faces as depth alone and cut-out ones apart, leaves solid in the last cascade, and cull casters to
    each slice as the sun sees it, all four tested at once against a box holding them; off-screen plants that
    cast no shadow are left out on the CPU; glass is sorted alone; tints, streaming, grown plants and the far
    chunks are worked out again only when something changed. In GrownPlants on High: block shadows 3.9 → 3.3 ms
    on the GPU, scene extraction 8.3 → 1.2 ms and block picking 2.6 → 1.1 ms of CPU a frame. Then not yet 144
    fps: the GPU frame was about 10.5 ms at 1080p, most of it block shadows and the far rings' triangles. Measured again
    over GrownPlants' endless world of blocks at 1080p, the least of 600 frames, from a camera of its own 130 m up
    at (300, -100), turned 200 degrees and 10 down, over trees, a hill and the rings to the horizon (the level's own
    player stands with its head in the ground there, so its view is a wall, and every frame of it is cheap): 15.2 ms
    on High (7.3M block triangles; lit blocks 8.1 ms, depth first 4.7) and 18.3 ms on Ultra (12.3M; 9.7 and 5.9).
    The depth pass is the triangles, most of them near: the rings past 2 km are 1.4M of Ultra's and 1.1 ms. Of the
    lit pass, lighting the blocks past 160 m is 2.7 ms and the sun's soft shadow 1.9 ms. Now the sun's shadows'
    reach is looked up once, and not where a face is shaded, and where a pixel is wider than the soft edge the
    shadow is one filtered tap: lit blocks 8.1 → 7.2 ms on High and 9.7 → 9.0 on Ultra, the frame 15.2 → 14.1-14.6
    and 18.3 → 17.5. The faces between leaf blocks were most of the depth pass, and most of them in the far rings,
    where a leaf picture's clear parts are under a pixel: there a crown is now meshed as its outside alone, its light
    still through it. Depth first 4.7 → 3.2 ms on High and 5.9 → 4.3 on Ultra, the frame 14.4-14.9 → 12.2-13.1 and
    17.2-18.2 → 14.9-15.0, the picture the same close up. Crowns solid near too gained 0.2-0.7 ms
    more but would show sky through a near crown's gaps, so it is not done. Last, each pixel is lit once: small faces
    lit as they are drawn light most of their pixels more than once, so the depth pass now writes only which face
    each pixel shows, and one pass over the picture lights them, the picture the same close up. That reaches 144 fps
    on High: the frame 12.0-12.3 → 6.6-6.8 ms (its median 7.1; blocks lit 6.3-6.6 → 2.9, depth first 3.2 → 1.6), on
    Ultra 14.8-14.9 → 7.4 and on Low 8.8 → 5.0. Tests: walls of small cubes and slabs, swaying trees of cubes, sheets
    and vines, a falling tree and blocks of parts lit both ways, the pictures compared.
  - ~~**Biome tints:**~~ done: a block's new **Tint** (None, Grass, Grass Top, Foliage) has its colour take the
    biome it stands in, from each biome's new grass and foliage tints, fading from one biome's to the next: the
    generator's biomes on a lattice every 4 blocks, each point averaged with those 3 each way round it
    (`blocks::generate::tints`), kept by the engine in tiles round where the world is seen from (`block_tints`), and
    read between the points in the block shader. The starter biomes' Grassland, Forest, Savanna and Rainforest are
    one tinted grass, and their trees' leaves take the foliage tint; the showcase woods and grove are that grass too.
    Tests: tints fade across tiles and are the same every time; the engine keeps them round the world; a GPU render
    of grass fading from one biome's tint to the other's.
  - ~~**Ground in half steps:**~~ done: a generated world's new **Slabs** setting (on for ground newly generated)
    lays its top to the nearest half block: where the ground lies within a quarter of a block of a block's middle,
    that block is a slab of the top block there. Any cube the top can be is laid as one with no block of its own: a
    world's entry may be its block made a slab (`slab = true`), numbered as the world loads for its top and under
    blocks, its biomes' and its covers'. None under water, under ground that hangs over, or in the far view;
    structures stand in the slab's place. A character's step up now carries it on as far as its capsule is round,
    so it walks onto a slab at any pace rather than standing propped on the edge. Tests: slabs where the ground
    lies half a block over a whole one and nowhere else; numbered once as a world loads; a character walks up
    twenty half steps slowly, at a walk and at a run, and not up a whole block; a GPU render of a hillside both ways.
- ~~**Erosion layer:**~~ done: Add Layer ▸ Erosion wears the ground below it on the GPU (`shaders/erosion.slang`,
  `voxear_render::erosion`, `Renderer::erode`), once, in the editor: rain each step, water through pipes to its four
  neighbours sped by the drop and held to what each cell has, its depth and speed, carving where it can carry more
  (by tilt, speed and depth) and dropping where it can carry less, what it carries passed on as the same share of
  its water through each pipe (so none is lost), evaporation, then slumping past an angle worked out to eight
  neighbours and gathered. Grids over 2048 a side worn coarser, the change stretched back. What it changed kept as
  the layer's raster, added like a Sculpt layer's; `made_from` (the ground below and its weather) tells the panel's
  Erode / Erode Again button when to wear it again. Weather: Rain (mm), Steps, Wear, Slump angle. A drop icon.
  Tests: GPU (high ground worn into low, volume kept within 1%, a cliff slumped to 45°), the grid and its change
  sample by sample, the editor (worn as added, again after rain changed, undone). Manual: Erosion.
- ~~**Rivers and lakes:**~~ done: a Rivers layer (`voxear_terrain::rivers`): priority-flood filling from the edges
  and the sea (the topmost generator's below, where it reaches the ground) giving each cell the neighbour it drains
  to and the ground draining through it; rivers where that passes Source (hectares), wider (by the square root of
  the area) and deeper (by its fourth root) downstream; courses traced from each head to the edge, the sea, a lake
  or another river, eased and never rising; beds cut along the courses under the water, rounded floors and banks
  rising a metre a metre; lakes in filled hollows half a metre deep and 2000 m² or more, at their spill height,
  covered by boxes halved until hardly any holds lower ground that drains elsewhere. Kept as the layer's raster with
  its `made_from`; Carve / Carve Again and Add Water (an Obj of Streams on Paths, their water as wide as the banks
  at its height, and Pools) in the panel; Source, Width, Depth rows; new Rivers layers cut as added. Tests: all
  water drains away, filled ground falls along the flow, rivers never rise and run in their beds, a bowl's lake and
  its boxes, nothing cut under the sea, the editor (cut, again with less Source, water added and undone). Manual:
  Rivers and Lakes.
- ~~**Biomes:**~~ done: a generator's Climate (size, temperature and humidity on average and how far they stray,
  cooling with height above the sea; `WorldGen::climate`), with Temperature and Humidity among its first settings
  and the rest under Advanced, presets each with a climate to suit. Surfaces covering by Rules gain temperature and
  humidity ranges beside their height and slope ones (eased over 3 °C and 0.08, wandering with their breakup), set
  at once by a Biome (Snow, Tundra, Taiga, Grassland, Forest, Desert, Savanna, Rainforest; Custom once changed);
  weighing reads the climate from the topmost Generate layer's generator at the terrain's place in its world
  (`ClimateSource`), or from height alone without one; Cover's Rules renamed from Height and Slope. Grass on
  surfaces follows. Tests: climate fields and cooling, snow where cold and desert where hot and dry, the editor (a
  Snow surface nowhere in a mild world, everywhere once its temperatures widen). Manual: Surfaces, Generating
  Terrain. Trees scattered by rules on a heightmap terrain: see More terrain generation; a Block World grows its
  own (see Block worlds, Plants a world grows).
- ~~**Endless worlds:**~~ done: a terrain's Endless setting (`[endless]` in its file: view distance and spacing,
  0.25 to 4 m) keeps a window of tiles round the camera (`voxear_terrain::endless`), up to 33 a side, its heights
  starting at `Terrain::origin`. Each tile is made alone on the terrain's background threads from the layers that
  make ground without end (Generate, Noise, Stamp, Spline, Terrace, Smooth), with its shares and grass from its
  padded ground, so tiles meet exactly; nearest first, the 3 by 3 round the camera at once, holes until made. A
  change remakes only what it reaches: tiles under moved layers, or just shares and grass. The renderer and physics
  keep each tile in a slot by where it is in the world (`endless::slot_of`, `terrainTileSlot` in the shaders), so
  a moved window uploads and builds only the tiles that came in; physics builds four a step, middle first. The
  engine streams round the game's camera or the editor's Scene view (`terrain::stream`, `TerrainViewer`); no
  `.heights` is kept, builds carry what its layers name. Brushes, Import, Erosion, Rivers, holes, digging and
  script edits stay with terrains of a set size. Tests: tiles meet and match a set-size terrain, slots, the window
  following and keeping tiles, what a change remakes, physics as the window moves, the engine round a camera and
  saving, the editor's Endless setting, the GPU drawing the same ground after a move. Manual: Endless Worlds.
  Coarser far tiles done: a **Far distance** (`Endless::far`) streams a far ring of the same ground with samples
  four times as far apart out to it (`endless::far_file`, `FarGround`), on a hidden Obj under the terrain, drawn
  only where the terrain's own ground is not made (`GpuTerrain::inner`, `terrainCut`) with its surfaces and its
  grass's far colour; not in physics, ground queries or navigation, no blades, plants, shadows or ray meshes;
  patches inside the window skipped. Editor row Far distance (`far_distance` by `field.set`); changing it remakes
  none of the near ground. Tests: the ring's heights meet the ground's at shared samples; the engine (a ring of
  16 m samples out to 20 km, the generator's hills 12 km out, not stood on, gone with its distance, the near
  ground kept); the GPU (the ring in a hole and round the terrain, never over its ground). Blocks version: a
  Block World's far rings already do this. Rivers along valleys without end done: a generator's Rivers node
  already cuts its valleys from points alone, so an endless terrain's Generate layer has them without end; their
  water now fills them (`WorldGen::river_courses` reads each river's course, springs, ponds and lakes from the
  node's own points, unbent into the world; engine `terrain_rivers` keeps a Stream down each river and a Pool over
  each pond and lake on hidden Objs under the terrain, worked out again as the window moves). Editor row River
  water (`river_water`, on unless turned off). Tests: courses on the generator's water, never rising, the same
  from overlapping areas, with and without great rivers; the engine (water round the camera on the generator's
  water, the old gone 3 km on, none with River water off); the editor (the row, Streams round the Scene view,
  off and on). Blocks version: Block Worlds and Voxel Volumes fill the same rivers with block water. Not done:
  cracks where the ring meets the window's edge filled (the ring's coarser edge can leave thin gaps against
  hills); rivers drawn past the nearest 16 Streams the renderer keeps.
- **More terrain generation:** feeding the layer stack so it can be painted and stamped over afterwards:
  - ~~trees and other plants scattered by surface and biome~~ done, with the scatter layers by rule for placed
    plants: a Foliage on a heightmap Terrain's Obj or under it grows by the Block Worlds' rule
    (`voxear_terrain::scatter`, `terrain_plants`): `GrowData::surfaces` names the surfaces its plants stand on by
    material, and a try stands where they are as much of the ground as its chance, so a wood thins out at its edge;
    heights over the sea from the Obj and the topmost Generate layer's generator, its climate, slope, spacing,
    separation, chance, patches, sizes and seed as on blocks. Worked out a tile at a time round the camera within the
    draw distance, four tiles a tick, nearest first, on hidden Objs under the terrain (`TerrainPlantTile`), each tile
    scattered again only when its heights' or shares' tile does or the rule changes, so an endless terrain's window
    moving keeps the tiles still in it; plants scripts take away kept while their tile's ground is as it was.
    Editor: the Grow tool's **Grow on ground** (was Grow on Block World) and **On surface** in place of On block, the
    Block World's rows hidden; reached by `field.set`. Scripts find and cut them as any plants (`Plants.Query`).
    Clicking one selects its Foliage. Blocks version: a Foliage's own voxel impostors draw them far off. Tests: a
    rule's plants on its surfaces and heights, standing on the ground, the same every time, thinned by chance, none
    on steep ground, in a climate too cold or too high; the engine (trees on the grass round the camera, the same
    every run, following the camera, a tree taken away staying gone, more on every surface); the editor (On surface
    picked from a terminal, none on a surface painted nowhere, grown on the one covering the ground, undone).
    Manual: Foliage. Later: woods far off past the draw distance, as a Block World's far block.
  - ~~stream-power erosion for ranges~~ done: an Erosion layer's Kind, **Uplift** (`erosion::Wearing`,
    `erosion::uplift`): ground raised as ranges are while its rivers cut down by the square root of the ground
    draining into them, each cell draining to a lower neighbour picked by chance weighted by slope, so valleys wander
    and branch; Valley size eases cutting in on hillsides, soil creeps, and the ground is scaled back to its heights
    and settled past the slump angle; on the CPU, on at most 512 a side. Kind, Uplift and Valley size in the Erosion
    layer's rows (Rain hidden), reached by `field.set`. Tests: a noise range cut into many separate valleys, rougher
    and keeping its heights, the same every time, a flat ground left flat, ground under the sea kept; a fine grid
    worked coarser and the change spread back; the editor (Uplift picked, its rows, the ground worn and its height
    kept). Manual: Erosion.
  - far tiles of endless worlds made and kept coarser
- **Block worlds**, in parts: blocks you can see and stand on; generation from world generators, with caves;
  editing in the editor and from scripts; far views through levels of chunks; small coloured blocks.
  - ~~**Blocks you can see and stand on:**~~ done: `.blockworld` assets (`voxear_terrain::blocks::file`: block
    size, kinds of block each with a colour and materials for every face, its top and its bottom, and flat
    ground to start as), chunks of 32³ kept sparse with palettes in as few bits as they need (`blocks::chunk`),
    faces merged into quads by surface and corner shading, two words a quad, kept by facing (`blocks::mesh`), and
    a ray stepping block to block (`blocks::raycast`). The renderer keeps a world's quads in a pool of its own and
    draws them six vertices a quad with block pipelines of their own (`blocks.rs`, `shaders/blocks.slang`, the
    terrain's surface shading), each view only the chunks in view and their faces towards it, the cascades every
    face; each chunk's faces merged by surface alone give its collision mesh and its mesh for the GI. Engine:
    `AssetKind::BlockWorld`, `[obj.block_world]`, `blocks::{BlockWorldAsset, make, look, keep, save}`. Editor: Add
    Component ▸ Terrain ▸ Block World on a new `Blocks/<Obj>.blockworld`, its rows (Data, Block size, Ground size,
    Ground height, Cast shadows), undo. Tests: palettes, greedy quads covering exactly the faces a block at a time
    would, corner shading, files, rays, the GPU drawing a field and a pillar shaded at its foot and shadowing, a
    ball resting on blocks, the engine loading and saving, the editor adding one. Manual: Block Worlds.
  - ~~**Editing:**~~ done: `BlockWorld::set_blocks` remakes the chunks a change reaches, and those beside it whose
    faces it meets or shades, on every core; `blocks::edits::BlockEdits` keeps changes from what a world was made
    as, a chunk's blocks one by one while few or whole once smaller, compressed (`VXBLOCKS`); the editor keeps its
    changes from the ground in a `.blocks` file beside the `.blockworld` (builds ship it), and a ground changed
    keeps them. Editor: Build and Settings tools (`block_panel`), the list of kinds (add, move and take out, every
    block renumbered), each kind's Name, Color, Material, Top and Bottom, and the Scene view's brush
    (`block_tools`: Place, Break, Paint, a ball as many blocks across as its Size, Shift turning one into the
    other, a stroke a step to undo). C#: `Blocks.At`, `Raycast`, `Set`, `Fill`, `Ball`, `Break`, `Place`,
    `CaptureEdits` and `ApplyEdits`, saved with the scene (API 68). Tests: chunks remade beside a change, changes
    kept small and read back, a world loading with them, the editor placing, breaking, undoing, adding and taking
    out kinds and saving, scripts asking, building, blasting and putting back.
  - ~~**Generation:**~~ done: a `.blockworld`'s `[generate]` (`blocks::generate::BlockGenerate`: world generator,
    offset, lowest block, overhangs in metres, caves 0 to 1) makes its ground a column at a time from the
    generator's heights, pushed in and out by 3D noise (`noise::gradient3`), tunnels where two noises meet nothing
    and chambers where a third is high, three blocks under the surface kept whole; kinds of block cover it by
    climate and height (`file::BlockCover`, biomes), later kinds over earlier; every chunk column on every core.
    Each world's asset keeps the ground its file made (`BlockWorldAsset::base`, chunks shared with its blocks), so
    changes are kept across a changed ground or generator; worlds are made again when their generator changes.
    Editor: Ground (Flat or Generated) and its rows, the ground's blocks, each kind's Cover rows. Tests: 3D noise,
    columns at their generator's heights, snow where cold, caves hollowing, overhangs, a generated world loading
    with its changes, the editor picking a generator and a kind covering by its biome.
  - ~~**Without end, and far views:**~~ done: generated ground's `[generate.endless]` (view and far distances)
    streams chunk columns round the camera on the background threads, nearest first (`blocks::stream`): near
    columns into the world's own blocks, changes kept for them made as they come (`BlockWorldAsset::pending`) and
    kept as they go; beyond, rings of coarser columns (`generate::column_chunks` at a level, blocks twice as large
    each ring, out to six), each window's sides on its next level's columns, a coarse column left out where its
    four finer ones are made. The renderer keeps chunks by level (`origins.w`) and scales them; physics stands
    things on the near ones alone. Saving keeps every change, near or away (`stream::all_changes`). Editor:
    Endless, View distance, Far distance. Tests: windows, columns coming with their changes and going keeping
    them, coarse columns never over made fine ones, the engine streaming round a camera and saving a far change
    with a near one, the GPU drawing a coarse chunk twice as large, the editor making one round the Scene view.
  - ~~**Small coloured blocks:**~~ done: `.vox` models (`AssetKind::VoxModel`, Block Model; `blocks::vox`: models,
    the palette, and a scene's transforms and groups placing several, z up there and y up here) built by the
    editor's Model brush standing on the face clicked, each colour a kind of its colour, those the world has kept
    and the nearest once its list is full, a click a step to undo with its kinds. Moving a kind of block now
    renumbers every block and kept change even where the ground stays the same. Tests: reading a scene of two
    models, placing into a world's kinds, the editor building one and undoing it, and moving a kind the ground
    has none of.
  - ~~**Cave culling:**~~ done: each chunk's mesh notes which of its six sides see each other through its air
    (`blocks::sight::sights`, flooded at mesh time), and each view walks from the camera's chunk through those
    links, never back along an axis, within the frustum (`sight::seen`), drawing only the chunks it reaches; worlds
    drawn smooth, far rings and shadows are drawn without it. Tests: a wall's sides apart, a closed cave passed
    over and one down a shaft seen, a view drawing only the chunks it can see into.
  - ~~**Water blocks:**~~ done: a kind of block can be water (`BlockKind::water`; `BlockFaces`, each kind's surfaces
    and whether it is water, replace the meshers' `[u8; 3]`). The cube mesher draws the ground's faces where it
    meets air or water, closing no corners in with water, and water's faces only where it meets air, merged by
    surface, after the ground's quads (`ChunkMesh::water`), with no triangles, so physics and the GI's rays pass
    through; chunks see through water (`sight::sights`), and a whole chunk of water buries nothing. The renderer
    draws them with the Pools and Streams (`water::record`, `blocks::draw_water`): a pass finds where each pixel's
    view leaves the water (`blockWaterExitFragment`), then `blockWaterFragment` shades each face as a Pool's still
    water, the kind's colour its Deep, its top rippled, bent and dimmed by as much water as the view goes through,
    foam at the shore, its underside from below. `BlockWorld::water_over` gives Buoyancy the top of the water in
    a column. Generated ground fills the open air below its generator's sea level with its sea block
    (`BlockGenerate::sea`). A Voxel Terrain kept its water as cubes (smooth since, below),
    the smooth ground running under it, each block of water taken as a block further out than the ground beside it, its
    sides drawn against anything not water; balls add ground in place of water and never take it. Editor: each kind's
    Water (its materials' rows hidden), and Sea block under generated ground's settings. Tests: water's faces apart and
    the ground's under it, a chunk of ground beside one of water, sights through water, water over smooth ground, a
    generated sea up to its level, water's top in a column, a ball floating and one sinking to the floor, the GPU
    drawing a pond over its floor, the editor making a kind water, placing it and picking a sea block.
    Flowing (`blocks::flow`): water placed and a generated sea are sources, full for good; water runs from them
    down, then out over ground an eighth of a block lower each block, seven at most, falling as a column off an
    edge, never running out from falling water or over water, and dries a step at a time once nothing feeds it. A flowing
    block keeps its level and its way up in its fill (`flow::Water`), so saves and the network carry it; the mesher
    lowers its top and sides and draws the strip over lower water, each such quad keeping its shape where the
    corners' shading was and its way up in its first word's top bits (`mesh::water_shape`), which `blockWaterVertex`
    moves its corners by. A step looks only at blocks near the last step's changes (`BlockWorld::flowing`, set by
    every change), each from the blocks as they were, so every machine flows the same; `voxear_engine::blocks::flow`
    runs five a second in `Game::tick`, editing and playing, at most four a frame. Tests: levels, reach, falling off
    an edge, drying, a step a block from the blocks as they were,
    quads' shapes, the engine's steps the same however frames fall, the GPU drawing water lower the further it runs,
    the editor's water running out and undone with it. Buoyancy pushes against the pull where a body is, as strongly
    as it pulls, reading how deep it is under the water's top (`BlockWorld::water_depth`).
    Falls: a side of falling water keeps how many blocks it has fallen at its top, as far as fourteen, where a full
    block has no shape to keep (`mesh::water_fall`; a quad a block down to there, then one), and `blockWaterFragment`
    runs white threads down it by lattice noise read from the level's middle, thin at its top and most of it once broken
    up, its pixels' motion that of the threads so they stay sharp; a still top keeps the sides a fall lands beside
    (`mesh::water_foam`) for foam fading out across the block; a chunk keeps where its falls land (`ChunkMesh::falls`)
    and `particles::gather` gives the eight nearest feet (`blocks::fall_feet`, falls side by side one foot) mist and
    spray, neither simulated. A sound (`engine::fall_sounds`): a roar made from filtered noise, as the weather's,
    looped at the feet of the four falls nearest the listener within 48 m (`voxear_render::fall_feet`), louder the
    taller and wider the fall, eased in and out as they come and go, scaled by the Storms component's Sounds, listed
    as Waterfall in the Audio panel. Foam where a fall lands on water lower than its block: a lowered top is lowered
    an even number of sixteenths, so its last bit marks it churned (`mesh::water_foam`, `CHURNED`), foamed all over.
    A Voxel Terrain's falls: each corner of its water keeps how far its water has fallen and how churned it is
    (`smooth::fall_at`, in the bytes a smooth corner keeps for sides and bottom), so its falls stream white and foam
    where they land as a world of cubes' do, and its chunks keep their falls' feet for the splash and the roar.
    Not done: a smooth fall's foam has no sides, so it is even all round its foot. Tests: a fall's quads, its foot and the pool beside it; a long fall one quad from fourteen
    down; the splash's systems from a foot near the camera and none far off; the GPU drawing a fall whiter lower down,
    changed a tenth of a second on, with foam by its foot; the roar's loop and loudness, heard from a fall's foot and
    dying away out of reach; shallow water churned by a fall's foot, in the mesh and on the GPU; a smooth lake's fall
    keeping how far it has fallen and churning the lake, and the GPU drawing it whiter lower down with foam.
    After a first look: still water spreads over water (falling water only over ground), so a lake runs into a hole
    dug beside it, and a block between two sources becomes one; a Voxel Terrain's water is smooth, its surface made
    by surface nets over a field of water's and ground's depths, faces only where water meets air, a generated sea's
    top blocks keeping where its surface lies (`flow::surface_fill`, `smooth_surface`), so it lies flat at its sea
    level; block brushes work once a click, again only as the pointer moves half a brush on, and
    while playing; terrains' and block worlds' looks count as using their materials, so their colours survive play
    (they were freed as a level loaded). Tests: a lake running into a hole, a gap filling, smooth water at its top and
    at a sea's level, a block world's colours kept loaded.
    After a second look: drawn smooth, a generated sea takes the ground's top block where the ground lies under it with
    no block of sea over it (`generate::pushed`; the ground below stays, the sea's floor), and its surface runs a block
    into the shore (`smooth::water_surface`: ground beside the water's top with air over it takes the water's level and
    a face), so it meets the ground with no gaps; each smooth corner
    takes the kind of the ground nearest the surface among its eight blocks (`Padded::kind`) and a triangle's three
    kinds blend by how near each corner a fragment is (`blockVertex` packs them in `lod` and `cluster`), which also
    keeps dirt from showing through a thin top layer on slopes. Under water in blocks: the water round the camera is a
    body among the Pools (`water_bodies::block_water`, `WATER_BLOCKS`), level with the top of the camera's column and as
    far as that top runs along x and z, in the kind's colour (`BlockFaces::color`), so the under-water view, the
    waterline and the wet lens are a Pool's; it draws no surface or walls and leaves the sea alone. It is found only
    where a view starts (`waterSurface`'s `seen`), so the ground under it is lit and wetted as it is from far off, and
    its waterline lies flat (`wavySurface`), as its faces are drawn: before, the bed took a Pool's dappled light near
    the camera alone, and the waterline followed ripples the blocks' water does not have. Block size keeps the world's
    size: `BlockFile::set_block_size` counts its ground again in blocks of the new size, and what was built is read
    again in them (`edits::changed`, `edits::resized`: nearest for kinds, between the old blocks' middles for how full
    smooth ground is; a world without end's kept changes block by block). Tests: a sea's surface whole over a gentle
    shore, smooth sea generation, a pond's body of water, pillars and holes resized and back, a mound's surface kept,
    the editor halving Block size, the bed under a pond lit alike from near and far, a level waterline from just under a
    pond's top.
    In a world without end, water shows no face towards a chunk column not made (`BlockWorld::columns`,
    `blocks::mesh_made`): a coarse column is meshed with only itself made, near chunks with the near columns, and the
    water beside columns let go is meshed again; drawn smooth, the water's surface reads a column not made as the made
    one beside it, so it runs on flat. So a sea shows no walls where its rings meet. Every level's sea stands as high,
    so the rings meet without steps: of cubes where the finest level's does, a coarse column's top block of it only as
    full as that, in eighths (a flowing fill; coarse blocks never flow); drawn smooth at its sea level, a top block's
    surface standing up to a whole block over its middle (`surface_fill`). Tests: a streamed sea, cubes
    and smooth, with no water faces on its columns' sides towards columns not made and every level's top as high,
    water put in the air showing every side, a chunk of water showing its sides at a world's edge.
  - ~~**Blocks, items and recipes:**~~ done: a block is an asset of its own (`.block`, `blocks::block::BlockDef`): its
    look and liquid, which the engine reads, and its rules, hardness, the kind of tool, a tier, drops, sounds and a
    data asset of the game's, which scripts apply. A world's `[[blocks]]` list names its blocks by reference, keeps a
    colour alone as a kind of its own (as `.vox` models bring theirs), and leaves a place taken out empty
    (`BlockKind::block`, `removed`), so a block's number never changes and older worlds load untouched; ids are 16 bits,
    and a world draws 256 looks at most, refused past that rather than aliased. The engine keeps the file as written
    and draws from it resolved (`blocks::resolved`, kept on `BlockWorldAsset::drawn` with the blocks' version it was
    made at); a block saved is taken up by every world listing it in the next tick (`blocks::refresh`), remeshed only
    where its faces differ. A script may place a block a world does not list: the world numbers it in the game alone
    (`BlockWorldAsset::grown`), and the changes kept for saves and joining players say which block each such number
    is, after bytes that read as they always did. Rays pass through liquids unless asked, a block placed takes a
    liquid's place, and an item that leaves another holds a liquid (a bucket). C#: `Block`, `BlockHit.Definition`,
    `Blocks.Mine`, `Place` and `Scoop`, `BlockMiner`, events and `BlockRules`; `Item`, `ToolKind`, `Station`,
    `Recipe` and `Recipes.Match` as Definitions of the engine's own, described for the editor with a game's; every
    recipe ships (`[ContentRoot]` with no pattern on a Definition); a save keeps a data asset as which file it is; an
    `Image` shows a project picture in game UI. Editor: a Block's Inspector (Look, Breaking, Drops, Sounds, Data, Make
    Item), a Block World's list with Add Block, New Block, Add Color and Make Block Assets, brushes building through
    water. The inventory, its hotbar and screen, a crafting grid, a miner and a sample are a package of their own,
    `voxear-inventory`. Tests: an older world written back byte for byte, a place left empty, looks from blocks and a
    block saved taken up, shipping, captures old and new and renumbered, scripts mining by rules, placing unlisted
    blocks and reaching through water, recipes moved, mirrored and at a station, the Inspectors, and the package
    played in a game.
  - ~~**Blocks as the project's database:**~~ done: a world lists no blocks. Every `.block` of the project is one any
    Block World or Voxel Terrain can hold, and a world numbers a block the first time it holds one: in the editor as
    a brush first builds with it or its ground, its sea or a cover is first made of it (`block_props::number_block`),
    in a game as a script first puts it down (`blocks::block_number`). The numbering is the world's `[[blocks]]` as
    before, now its palette: kept in its file, shown nowhere, added to at its end and never renumbered, so older
    files and saves read as they did. What a game numbered since its file was read is what its saved changes name
    (`BlockWorldAsset::from_file`, `blocks_numbered_since`, in place of the list kept beside the file). A world's
    ground is made from its file cut after the last entry the ground can name (`BlockFile::for_ground`), so a block
    numbered later starts no world without end again. The 256 looks a world draws stay, as a quad names its look in
    eight bits; a world with no room says so once in the Console (`blocks::say_full`). Editor: the Block World's
    Inspector has no list, Add Block, New Block, Add Color or Make Block Assets; Block, Top block, Under block, Base
    block and Sea block pick from the project's blocks in the object picker, with thumbnails (a block's preview is
    a cube of it) and those built with last first (`Memory::recent_blocks`); Cover is the brush's block's. A
    **Blocks** panel (`block_database`, Window ▸ Blocks) shows every block as tiles made a row at a time, with
    search, New Block, Duplicate and Delete, which says which worlds hold a block and asks again. An older world's
    kinds made by hand become blocks in a Blocks folder beside it as it opens in the editor, its file written at
    once (`make_kinds_blocks`); a game still loads one as it is. Scripts: `Blocks.All` (native API 75). A build
    ships every block of the project. Tests: a file's ground unchanged by later numbers, a world numbering each
    block once and full at 256 looks said once, the brush numbering what it builds with as one step to undo, the
    picker's order, the Blocks panel's grid, search, copies and deletes, an older world made blocks and drawn as it
    was, every block in a build, `Blocks.All` in a game.
  - ~~**Biomes for worlds of blocks:**~~ done: a biome is an asset (`.biome`, `generate::biomes::BiomeDef`): its
    colour, the temperatures, humidities and, where it keeps to any, heights it lies in, and its ground's blocks by
    reference: top, under and how deep, deep, steep with its slope, shore with its height. A generated world lists
    its biomes in its `[generate]` (`BlockGenerate::biomes`). The engine reads them with the world
    (`blocks::with_biomes`), numbering the blocks they name in its palette, and gives generation the result
    (`BlockGenerate::placed`, no part of the file); `columns_at` gives each column the blocks of the biome its
    climate and height make it (`Biomes::at`: within its ranges or the nearest, one that keeps to a height first,
    then the narrowest, borders wandering by noise), for near chunks and the far view alike, the world's own
    blocks wherever a biome names none. A biome saved is read again, and every world listing it has its biomes
    placed again and its ground made again with its changes kept (`blocks::refresh`, and `Content::block_world`
    for one kept), in the editor and in play. Editor: a **Biomes** list under a generated world's generator rows
    (`block_panel`, `BlockField::Biomes`), with Add Biome from the picker or a drop, a grip and a cross, each one
    step to undo; a biome's Inspector (`biome_inspector`: Color; Preset of the eight climates, Temperature,
    Humidity, Height and Heights; the ground's blocks as pickers with a cross), saved as it is edited; New Biome in
    the Project panel's menu and the command palette; **Add Starter Biomes** (`starter_biomes`): Snow, Tundra,
    Taiga, Grassland, Forest, Desert, Savanna and Rainforest in a Biomes folder beside the world with fifteen
    colour blocks in its Blocks folder, a project's own blocks and biomes of those names used as they are; three
    showcase biomes, Autumn Woods, Blossom Grove and Volcanic Fields, each a third of the warmth of the world's land
    within a kilometre of its start so any climate has all three within a few hundred metres, with a red maple and a pink blossom tree and hot Magma Rock on the volcanic
    slopes, listed when a world is first given a generator and by **Add Showcase Biomes**. Tuned in
    renders of mountains and hills at 1 m and 8 m blocks: the Snow keeps to heights from 260 m in any but a warm
    place, since cooling 6.5 °C a kilometre alone leaves most peaks green, so mountains are white on top, rock on
    their steep faces, and low ground never snow. A block's Cover rows hide where a world lists biomes and work as
    they did where it lists none. Scripts: `Biome`, `Biomes.At(position)` (native API 78). Tests: generated ground
    by biome, biomes numbered as a world loads, a saved biome making worlds again, a place's biome, the list added
    to, moved, taken from and undone, the Inspector's fields saved, the starters made once and listed, snow by
    height through the editor, scripts asking a place's biome.
  - ~~**Blocks of parts, blocks you use, and hanging blocks:**~~ done: `block::BlockShape` grows slabs, stairs,
    fences, walls, panes, doors, trap doors, fence gates, levers, buttons, chains, ropes and a block's own boxes
    (`blocks::shape`: each drawn as boxes in sixteenths, `part_boxes`, from its placed state and what it takes from
    the blocks beside it, `Around`: which sides a fence, a wall or a pane joins, which corner a stair turns). A
    placed block's state is a byte (`BlockState`: facing of six, half, open, on, hinge), normalized to what its
    shape keeps, and is part of its number: a palette entry names a block and a state (`BlockKind::state`), so
    chunks, saved edits and what is sent to a player who joins are no larger. The mesher keeps a chunk's part
    quads between its loose quads and its water (`ChunkMesh::parts`, `buckets[FACINGS + 1]`), each face of a box
    two quads' words (`mesh::pack_part`: its rectangle and plane in sixteenths, its surface, whether it moves, its
    hinge, its motion's number, whether its block is open, and how many hanging blocks are over it); a whole
    block's face is hidden only against a side a block of parts covers whole (`BlockFaces::covers`). Solid
    parts are triangles posed as they rest, for physics and the GI; fences, walls and shut gates have colliders a
    block and a half high (`ChunkMesh::colliders`); levers, buttons, chains, ropes and open doors are walked
    through (`PART_PASSES`, `is_ground`); water keeps out (`keeps_water_out`); Block Mobs stand on slabs and stop
    at fences (`path::can_stand`); a Character Controller steps half a block on a world of blocks; the far rings
    draw solid parts as cubes and thin ones not at all (`far_faces`, `far_block`), and so do maps.
    - **Using blocks** (`blocks::usable`, `engine::blocks::{use_block, set_moved, change_state, tick}`): a door
      opens whole with its pair hung on the other side (`door_group`), a lever toggles, a button is on for its
      press time, and a lever or a button drives what it is linked to (`BlockWorld::links`, within 64 blocks,
      saved in `.blocks` version 3 and in script captures). A door put down takes its upper block
      (`with_door_halves`). Each state is numbered as it is first used (`state_number`).
    - **Motion:** a block's `[motion]` keys (time, turn, move, ease; a shape's own unless it has one) are uploaded
      per world (`GpuBlockMotion`) with the blocks moving now (`BlockWorld::moving`, by the world's own clock,
      `GpuMovingBlock`); `partPoint` in `block_quads.slang` poses a part's corners by them, the previous frame's
      too for motion vectors, and reads its pictures where it rests. Hanging blocks swing a few degrees about what
      holds them in the wind and by the foliage push (`hangSwing`).
    - **Structures** place a palette entry in a state (`[[model.states]]`) and turn it with the structure
      (`WorldStructures::turns`, eight numbers a block that faces).
    - **Scripts** (native API 85): `Blocks.Use`, `Using`, `Used`, `StateAt`, `SetState`, `Set(position, block,
      state)`, `Place(hit, block, looking)`, `Link`, `Unlink`, `LinksFrom`; `BlockState`, `BlockShape`,
      `BlockFacing`, `BlockHalf`, `DoorHinge`, `BlockUseKind`; `Block.Shape`, `IsUsable`; `BlockRules.CanUse`
      and `OnUsed`; the **Block User** behaviour. Script captures name each block numbered in a state once
      (`VXBT` version 2).
    - **Editor:** the block Inspector's Use, Motion and Boxes; the Build tool puts a block down as a player would
      (`shape::placed_state`), R turns it, its outline shows its boxes, and Use and Link brushes; Starter Blocks in
      the Blocks panel with pictures drawn in code; blocks move while editing.
    - Tests: shapes' boxes, states, turning and placing; meshing, collision and hanging of each; doors and levers;
      links saved; turned structure doors; a C# script; GPU pictures of the shapes and a door half way open; the
      Build tool and the Inspector in the editor.
    - **Signals:** done: a block's **Signal** (`signals::Signal`: Pressure Plate, Wire, Delay, And, Or, Not and
      Xor Gates) under Use. Plates are on while a character, a body or an item stands on them; wires carry a
      signal to what they touch; gates and delays take signals in at the back and sides and send out of the front;
      links carry a signal from any part. A door, trap door, fence gate or moving block of boxes a part reaches
      opens while a signal comes; doors only levers are linked to toggle as before. Worked out round what changed
      each frame (`signals::settle`, `voxear_engine::signals::update`), the state bits saved as block changes. C#
      `Blocks.Powered`, `Block.Signal`, `BlockSignal`; `vox`: `blocks.link`, `blocks.get`'s `powered`. Tests: plate,
      wire and trap door; gates' kinds and fronts; a delay's wait and a linked plate; in a game, an item on a
      plate opening a door down a wire and a lever behind a delay; a C# script.
      - Not done: a delay's wait is not saved (a world loaded mid-wait settles again at its next change); parts
        draw on or off only by their state's motion, with no light or colour of their own when on.
    - **Mobs opening doors:** done: a Block Mob's **Opens Doors** and **Climbs** (`BlockMob::opens_doors`,
      `climbs`, default off) are those of the agent it walks as, so it opens a shut door, trap door or gate on its
      way, and climbs vines, ropes and ladders. C# `BlockMob.OpensDoors`, `Climbs`; the Inspector; `vox` sets them
      as any field. Tests: a mob through a shut door and one that stops at the wall; one up a vine and one below.
    - **Climbing ropes and ladders:** done: before each physics step `voxear_engine::climbing::hold` tells physics
      which Character Controllers hold a climbed block (marked Climbable, or a vine, rope or chain) at their feet,
      middle or within reach of their side (`PhysicsScene::hold_character`). A controller that **Climbs** (default
      on, `climb_speed` 2 m/s) then climbs as it moves (`CharacterController::climbing`: moving goes up, still slips
      down, a jump lets go), and reads as grounded to scripts. C# `Climbs`, `ClimbSpeed`, `IsClimbing`; the
      Inspector. Tests: a character up a ladder face, slipping held still, onto the top; one that does not climb.
    - **Links in structures:** done: a model's `[[model.links]]` (`structure::ModelLink`, from the model's corner)
      are centred into `WorldStructures::links` and, as a structure is built into a chunk column, turned with it
      and handed to `structure::collecting_links` where their driving block lies in that column; a bounded world
      takes them at load (`generate_linked`, `make_ground_linked`, `engine::blocks::ground_linked`), an endless one
      with each column of its own blocks as it comes (`Finished::Made::links`; columns read back from the far
      cache are worked out again for theirs). Tests: links collected turned from the column they are built in;
      generated huts' levers linked to their doors and opening them.
      - Not done: a town's houses' own links; a built link taken away comes back at load while its lever has no
        other.
    - **Blocks holding things:** done: a block whose **Holds** is on (`BlockDef::holds`) holds one item, shown
      standing on its top as a drop is (`voxear_engine::held_items`: an `ItemDrop` with `Held`, which stays put,
      never goes by itself and is not picked up), until taken, or let fall once its block is broken. Kept with
      what lies loose in a save and in `Blocks.CaptureEdits` (that format's version 2). C# `Blocks.Hold`,
      `HeldAt`, `Holds`; the Blocks Inspector's Holds. Tests: a shelf holding a book through a save, then dropping
      it when broken; a C# script.
      - Not done: an item held is drawn as a drop is, a small turning-free block, not laid or hung as its block
        would show it (a sword on a rack, a picture on a wall).
    - **Water inside part blocks:** done: a block of parts whose fill is `WET` holds still water, in a world of
      cubes. `set_blocks` keeps the water of a still source it is put on; flowing reads it as a source of the
      world's first water (`water_block`); the chunk mesher draws water round its parts as a block of water;
      `BlockWorld::is_wet` makes `water_depth` and `water_flow` (swimming, floating) find it; saves and the network
      carry it with the cell's fill. `BlockWorld::set_wet`; C# `Blocks.IsWet`, `SetWet`; the Paint brush with water
      over parts. Tests: a slab put in water feeding the floor round it, drawn, swum, then dried; a C# script with
      the wet stair coming back from its edits.
      - Not done: smooth worlds; a wet part's water is a whole block's, even round a slab's empty half.
    - **Part shapes in Voxel Terrain:** done: a smooth world's surface passes its blocks of parts as air (each
      taken as far out as the ground beside it, so the ground under a slab stays flat), and each is drawn as its
      boxes at rest, triangles of their own at every level of its chunk (`smooth::part_triangles`), so the smooth
      pipeline, shadows, the GI's rays and collision (those that collide) take them with no change of their own.
      Tests: a slab and a lever on smooth ground, the ground unmoved, the slab alone collides.
      - Not done: parts in a smooth world do not swing as they are used: a door used shows open at once.
    - **Small-cube faces on parts:** done: a block of parts' faces are cut into the world's small cubes as its
      cubes' are, on the same grid (their planes lie on sixteenths), by the same walk in `blockCubes`. Test: a wall
      of brick slabs, plain and in small cubes.
      - Not done: a part swinging open keeps the small cubes it rests with, their shading read as it rests.
    - **A box model as a block:** done: a `.block`'s `model` (a typed asset field, the Inspector's **Model**)
      draws it as that model in place of its faces (`BlockFaces::model`; the mesher skips its boxes, which still
      collide, a whole block where it has none). `engine::block_models` makes an `EditorOnly` Obj per such block
      as its chunk changes (chunks are watched by a weak pointer, so nothing is looked at until one changes),
      turned as the block faces, and plays its `open_clip` (the Inspector's **Open clip**, a clip picker) while
      the block is open; a usable model block opens and shuts. C# `Blocks.ModelAt`; `vox editor call blocks.get`
      gives `model`. Tests: a chest on a world turned east, standing and colliding, opened and shut, broken; the
      mesh of a model block; the Inspector's fields; a script finding a chest's Obj.
      - Not done: the far rings draw a model block as a plain cube of its colour, and a model's shadow and bounced
        light are a model's, not the block world's light.
- **Smooth voxel terrain**, in parts: smooth ground you can see, stand on, generate and build on; a floating
  origin. Planets (ground all round a middle, with gravity towards it) were built here and taken out again.
  - ~~**Voxel Terrain:**~~ done: a Block World drawn smooth (`BlockFile::smooth`, `BlockWorld::smooth`). Each chunk
    keeps how full each block is where the surface passes (`chunk::Fill`, a byte a block, kept only for chunks that
    need it), generation writes it from the generator's depth (overhangs and caves too), and `blocks::smooth` meshes
    it by surface nets: a point a cube between eight blocks' middles where the surface crosses its edges on
    average, faces where ground meets air, the way the ground faces from the blocks round each point, points kept
    in 1024ths of a block so chunks meet exactly. The renderer draws a smooth world's triangles from the same pool
    (`BLOCKS_SMOOTH`, two pairs of words a corner), its kinds' top, sides and bottom blended by the way the ground
    faces. Brushes and `Blocks.Ball`/`Break` make balls whose surface lies between blocks (`smooth::ball`); saved
    changes carry fills (`VXBLOCKS` 2, 1 still read). Editor: Add Component ▸ Terrain ▸ Voxel Terrain on
    `Voxels/<Obj>.blockworld`, Smooth under Settings, its section titled Voxel Terrain. Tests: a surface where its
    fills say, a slope with no steps, chunks meeting at the same points, a closed blob, balls added, taken and
    painted, changes with fills read back and version 1 read, the GPU drawing a hill's top and sides with no gaps,
    a ball resting on it, a generated world on its generator's heights, the editor adding one and building a ball.
    An endless world's far rings meet too: a smooth world keeps its coarse columns' blocks, made a column further out
    than drawn, and makes a column's faces once the eight round it have theirs, so a ring's ground runs on across its
    columns; where a ring meets the finer one inside it, the coarser hangs skirts two blocks down its columns' sides
    (`smooth::mesh_skirted`), drawn and not stood on. Tests: skirts on the sides alone and facing out, coarse columns
    meeting point for point, the GPU drawing hills to the horizon with no sky through them. (Kinds blend within a triangle since the water blocks' second look, above.)
  - ~~**Standing against gravity:**~~ done: bodies and characters share gravity at a point (`scene::gravity_at`,
    `PhysicsScene::gravity_at`), the world's own everywhere. Each Character Controller stands against it, its
    capsule turned from its last up by the least turn (`vx_character_set_up`), its steps, slopes and floor measured
    along that up, and the move told that gravity. C#: `Physics.GravityAt(position)`, `CharacterController.Up`, and
    `SimpleMove` falling along it (native API 69). The First-Person View turns about the up where its Obj is: a
    level of its own (`FirstPersonView::level`, C# `Level`), carried by the least turn each frame, its Obj, camera,
    body twist and gun holder all following. The Motion Matcher measures its body's facing, the velocity wanted and
    seen and its clips' travel in a level of its own (`MotionMatcherState::level`), carried to its Character
    Controller's up or else against gravity; while gravity pulls straight down nothing is turned. Tests: a view
    under gravity turned sideways standing against it, and level again once it pulls down.
  - ~~**Floating origin:**~~ done, switched on in Project Settings ▸ World (`[floating_origin]`, off by default): once
    the viewer terrain streams round is past its distance (2048 m) from the world's middle any way, up and down too, the
    world moves back by whole steps (1024 m) between frames (`origin::due`, `Game::move_origin`); the sky and fog
    measure heights from the level's ground (`GpuFrame::origin.w`, `levelHeight`). `WorldOrigin` keeps where
    the middle is from the level's, in whole metres; root Objs move, those not moved since put back exactly from f64
    (`voxear_scene::move_objs`); with them tick smoothing, Jolt in one call (`vx_world_shift`: bodies without waking,
    characters with their contacts; joints held to the world held to a still anchor body), kept places and corners,
    sound (`Command::Shift`, acoustics measured from the level's middle), smokes, mists, motion matching, first-person
    eyes, gun holders and debug draw; the renderer's last-frame matrices, probes, tracks, foam, sea floor and foliage
    (`Renderer::shift_origin`); the sea's cascades phased by the origin in f64, drawn and for buoyancy. Streaming counts
    from its Obj, so nothing is made again. Mode Off, Endless Worlds (levels with ground without end) or
    Every Level. Networked: a server and a host keep the level's middle, each client moves its own; positions go between
    them measured from the level's middle, each machine adding its origin as it sends and taking it away as it reads, a
    root bit and a far bit each, 16 bits an axis more past 8 km (out to half a million km); clients' samples, spawns and
    prediction history move with them. Scripts (native API 70): `Origin.Moved`, `Origin.Position`, `ToLevel`,
    `FromLevel`, `LevelPosition`, and `[WorldPosition]` fields moved for them, and on `[Replicated]` properties and RPC
    arguments sent from the level's middle; saves and the editor's play keep positions from the level's middle; a level
    loads from its own. Tests: a ball 100 km out rolling within 0.02 mm of one at the middle (66 mm astray with the
    middle still), endless terrain and blocks carried on with nothing made again and physics on the drawn ground, the
    GPU's frame after a move matching the one before with motion blur on, scripts' fields and events, a prop back
    exactly after 100 km, players far out seeing, predicting and moving Objs 20–50 km out as the server has them, a
    player whose middle moved seeing and sending script positions from the level's. Patterns read from where things
    are measured from the level's middle (`GpuFrame::origin`, wrapped every 65 536 m; `levelPosition` wrapping each
    pattern every 1024, 4096 or 65 536 m): grass cells counted from it (`GpuGrassJob::corner`), wind, seasons,
    puddles, rivulets, lava and glitter, the ground blend and wet edges, foam, caustics, streams, lava lakes (one shift
    a Pool), underwater specks, spray, glows, the sun's cookie and its cascades' texels, smoke (from its corner) and
    mist, the foliage tint baked on the CPU, and custom shaders' new `levelPosition`. Tests: on the GPU, a patterned
    scene after a 3 km move matching the picture before it, and 131 km out matching it near; cascades' texels kept.
    A server's and a host's middle follows the middle of their players (`net::players_middle`), its shared Objs'
    last states and rewind history moving with it, so players far out together are simulated exactly: a ball 60 km
    out moving a millimetre a tick, which stood still, rolls 0.3 m in 300 ticks within a millimetre, seen without a
    jump by both players. The GI's grids are laid from the level's middle (`ddgi::grids`, `GpuDdgi::grid`), so with
    any probe spacing a move keeps every probe where it was and in its slot. The sun's virtual shadow pages, which
    had come in since and were left where things had been for the frame after a move (7662 pixels of a patterned
    scene changed), are counted from an anchor that moves with the world (`vsm::Basis::anchor`), so all are kept
    (2075, along shadows' edges drawn 3 km out). Tests: the far server; 3 m probes and the sun's pages kept across
    a kilometre's move, on the CPU and the GPU. Not done: a server exact for players more than about 20 km apart.
- ~~**Faces of small cubes:**~~ done: a Block World's **Voxels** (how many small cubes along a block's side) and
  **Relief** (how many deep the deepest sink), `voxels` and `relief` in its file, `BlockVoxels` on its look. The
  cubes' faces are shaded as a grid of small cubes over the whole world (`blockCubes` in `blocks.slang`): one
  colour each, the picture's there; sunk where the picture is darker than it is all over, or by a hash of their
  place where a face has only a colour; the ray walked across the grid to a top or a side, twelve small cubes at
  most. The mesh, shadows, depth and collision are unchanged, and the faces go plain where a small cube is under
  a pixel. About 0.1 ms a frame at 640×360 with faces near. GPU test: small cubes near, finer with more, flat
  without relief, the same each time, and plain from far above; file and editor tests of the two rows.
  - ~~Later:~~ done: a block's own relief (**Own Relief** and **Relief** on a `.block`, `relief` in its file,
    `SurfaceLook::relief`); small cubes' shadows on each other, walked towards the sun (`blockCubeSun`); small
    cubes sunk at an edge that meets open air cut the block's outline (`ChunkMesh::edges`: four bits a quad,
    beside its light, no more quads; the quad's span in its `lod` word); small cubes on a Voxel Terrain's flat
    ground and cliffs, plain on its slopes. GPU tests: a wall's own relief, notches along its top against the
    sky; a smooth world's terrace in small cubes. Not done: small cubes raised out of a face; an edge only part
    open stays whole; the shadows small cubes cast past their block are the whole block's.
- ~~**Speed of block worlds and Voxel Terrains:**~~ done, measured on a test project with a level of each kind
  (`vox render --level --profile --fly`; the stats overlay and the Profiler count block triangles in view and in
  shadows). Each chunk's mesh for the GI's rays waited on the GPU about seven times; a frame's are now uploaded and
  built in one batch (`Gpu::batch`), keep no meshlets, and share their corners; a full mesh pool leaves chunks out of
  the GI rather than failing the frame. Physics makes chunks' shapes on
  every core and keeps a body whose triangles did not change. An endless world makes its near blocks a column past those
  drawn and meshes each column once, in the background, when the columns round it have blocks, so a flight across it
  spends 53 ms streaming where it spent 861 ms, its ticks 0.3 ms where 1.9, its slowest frame 33 ms where 130, and the
  near window's edge shows no walls. Smooth surfaces are merged where flat (a tenth of a block), the points beside
  another kind and those chunks share kept, and twice more for far away, a view drawing the coarsest its distance allows
  (a Voxel Terrain level: 146k triangles where it drew 265k, its sea 21k where 62k), and passes over chunks facing away; smooth water is merged as the ground is; a
  chunk changed is made again at its first level alone. Cascades draw only cubes' faces turned towards the sun (about
  half). A world whose faces did not change costs physics and the renderer no walk over its chunks. Small blocks: a
  block is 0.1 m to 10 m a side (`file::SMALLEST_BLOCK`, `LARGEST_BLOCK`; at 0.01 m a 64 m world was 4096 blocks
  across), and in the editor a world too large to make within a frame is made again on other threads, shown as it was
  until then and put in as one edit (`block_props::Making`): Voxel Terrain set to 0.4 m blocks froze the editor for
  2.9 s, and now its frames go on and the new world comes over about 14 frames, the slowest 33 ms: a pool grows
  once for every chunk coming (it staged 474 MB for 220) and takes 16 MB of them a frame, the old pool drawn until
  the new one has them all. Costs: a smooth world loads slower (three levels a chunk, Voxel Terrain 34 ms
  to 67). Measured and set aside, as the frame is not held up by them (GrownPlants' endless world on Ultra, 1080p):
  the coarse rings made on the GPU would shorten its first load, the rings past 2 km taking 14 of its 22 s, but not
  its frames (0.2 ms a frame of streaming on the main thread); coarser levels past the chunks' fixed sides would
  draw fewer of the rings' triangles, all of those past 2 km 1.4M of 12.3M and 1.1 ms of the GPU's 18.3; a frame's
  draws merged across a chunk's levels would save at most the indirect draws' own cost, under 0.3 ms a pass for
  9,300 (a depth pass of them all over a wall took 0.29 ms). Not done: ground generated per metre rather than per
  block, as noise for caves and overhangs is worked out for every block under the surface.
- ~~**A coarser mesh for the GI's rays far off:**~~ done: a world of cubes' chunks 3 chunks and more from the camera
  are given to the GI's rays laid to cells of 2 blocks, and from 6 chunks to cells of 4, each corner of its faces
  moved to the nearest cell's and the faces left flat dropped, so the mesh stays closed and keeps its faces'
  surfaces. A chunk's cells change a chunk past where they change, so one about as far off is not made again back
  and forth. On a copy of an endless world of blocks: its lighting held 6.27M vertices in 974 chunks and left the
  farthest out of the rays, and now holds 1.05M in 1508, every chunk it streams, the frame's median 12.1 → 9.8 ms
  on the GPU. Tests: a rough chunk's 7520 triangles for rays are 2504 in cells of 2 and 868 in cells of 4, closed
  but along its sides, on the chunk, every corner a surface; the cells change past where they change.
- ~~**Room for models beside a world's lighting:**~~ done: a model loaded or spawned at any time fits beside a
  streamed world of blocks. Its chunks' meshes for the GI's and sound's rays take at most 75% of the space every
  mesh shares (`[quality] block_lighting`, Project Settings ▸ Quality ▸ Block Worlds ▸ Lighting share), the rest
  kept free; as models take it, the farthest chunks give theirs back, never a nearer while a farther is held, and
  a burst larger than the room kept has them give it back at once, the frame waiting for the GPU. The space is 8
  million vertices and 16 million indices (was 4 and 8) and 2 million skinned vertices (was 1), which since
  2026-11-20 grow as needed, doubling up to 64 million. A model too large
  for it all says how full the space is and who holds it; the Profiler, `profiler.frames` and `mesh_pool.get`
  show the split. GPU tests: models spawned over time and in a burst into a full world, a model too large; unit
  test of the order chunks give back in. Frames after a model loads into the room kept: no slower than the rest.
  The same for a heightmap terrain's tiles' meshes for rays done: they take lighting's share beside the chunks
  (`Assets::add_terrain_lighting_mesh`), each told how far its middle is from the camera every frame, none made
  while the share is full, and given back farthest first with the chunks, to the terrain's own list
  (`take_terrain_given_back`), which lets the tile go and makes it again when there is room; far rings make none.
  GPU test: a 2 km terrain stopping short of the share, the room kept free, models taking it and the farthest
  tiles giving theirs back, none at once. Manual: Block Worlds (Lighting share).
- ~~**Budgets for making chunks:**~~ done: what making worlds of blocks may spend is a setting
  (`voxear_terrain::WorldBudget`, `[world]` in `voxear.toml`, Project Settings ▸ World ▸ Block Worlds, `World.Quality`
  and the numbers under it for scripts): how many threads make terrain at once (a gate on the worker pool, so it
  changes as the game runs, heightmap tiles too), how many chunk columns a world makes at once
  (`BlockStreamer::at_once`), how many megabytes of chunks go up a frame, shared by every world, and the most view
  and far distance. Presets Low to Ultra, Low making two columns at a time on two threads; a number changed makes it
  Custom. Tests: Low never has more than two columns in flight, raising it as a world streams makes nothing again;
  a pool never works more jobs at once than its limit; the file, the editor's page and a script set it.
- ~~**The far view:**~~ done: from the third ring out, a world without end's ground is kept as columns of runs, each a
  block from one height to another, made from the generator's heights, climate and sea alone (`blocks::generate::far`,
  `FarTile`), the same blocks as a coarse ring's chunks wherever the ground is plain (tested chunk for chunk, cubes and
  smooth), made into chunks and meshed as the rings are, so the renderer draws them unchanged. Eight levels at most
  (`stream::MOST_LEVELS`), 16 km with metre blocks; each tile kept compressed in `.voxear/FarView/<world>/<what it
  was made from>/` (500 tiles for 16 km, 4 MB), so ground seen once comes back at once. What was built shows in every
  coarse ring where it fills an eighth of a ring's block, its rings made again once the camera leaves it
  (`stream::raise`); `FarTile::add` takes more blocks into a column, for structures and trees later. Measured on a copy
  of TerrainTypes' Endless Block World: to 4 km before and after alike (the same pictures, frame times within noise);
  16 km costs 118k triangles in view against 92k at 4 km, 636 MB against 556 MB, and is made by frame 192 against 148
  (a second), a second visit by frame 155. The presets reach 1 km on Low to 16 km on Ultra. Tests: a far tile's chunks
  against a coarse column's, its bytes and blocks added, tiles read back from disk, a tower built near kept in the
  rings, and mountains on the horizon 16 km off with no sky through the ground. ~~Not done:~~ done since: a Voxel
  Terrain's rings fade into each other on the dither a world of cubes' do, in place of skirts (its chunk's slot
  carried to the pixel); overhangs and caves far off, a band of blocks round each far column's surface asked of the
  Volume, a cave taking a block out only where its middle is a quarter of a block into the open; ground taken out
  showing far off where half a ring's block was dug (`BlockEdits::taken`, `stream::raise`). Tests: Highlands' crags
  and caves in its far tiles, nothing changed under the band; a pit dug showing in a coarse ring and a hole a block
  across not; the GPU drawing a smooth world's rings to the horizon with no sky through them.
  A far column of cubes takes water wherever its ground lies under the sea, its top block at least an eighth full or
  the ground's own top block the sea's, as 64 m blocks and more rounded a shallow sea away to its floor.
- ~~**Maps:**~~ done: a world of blocks drawn as a small model of itself, a minimap on the HUD and a map opened over
  the game. A map's tiles are the far view's (`blocks::map`, `map_tile`), 32 by 32 columns at any level, each cut
  down to its ground with two layers under its top, its water, and two pieces standing free of it, with what was
  built and dug put in: block for block at 1:1, coarser as the far view shows it; a world whose chunks are all held
  is read from its blocks. Nothing is meshed: one shader (`shaders/map.slang`, `voxear_render::map`) walks each
  pixel's ray through the columns, over groups of 8 and 32 cells none reaches up to, so hills, cliffs and the slab's
  cut sides with their layers are blocks, lit by one lamp with corner shade and short shadows. Each view keeps a
  window of tiles on the GPU, moved a tile at a time, and is drawn only when it changed. Measured on an RTX 3070,
  the least of sixty frames: a 256-pixel minimap 0.2 ms; a map of mountains 496 cells across at 2560x1440 1.7 ms,
  1.2 ms without shadows. A `Map` component puts both on the screen, opened by an input action; `Minimap` and `Map`
  elements go in a game's own UI; a `Map Marker` marks an Obj, `Map.AddMarker` a place. What a map knows is kept
  apart from the world (`blocks::map_known`, `MapKnowledge`): ground seen and layers of news with when each was
  heard, any number of them, joined newest first, 2.7 KB for a four-kilometre walk; ground not known is drawn as
  paper. Tests: tiles against the far view, a tower and a pit, the shader's pictures, the game's minimap and map
  drawn, markers, knowledge and its bytes, the C# API on a copy of Hello. Manual: Maps and Minimaps. Every view has
  seventeen settings by name (`MapViewSettings`: its size on the screen, pointer control, zoom limits, shadows, the
  parts shown), set in markup, from C# or on the Map; a `MapCamera` reads and steers how it is seen, and gives the
  place in the scene under a point of it; what the maps follow stays at the ground's edge once a map is moved off
  it; zooming keeps a map its size on the screen. ~~Not done:~~ done since: a heightmap Terrain as a map's ground
  where the scene has no world of blocks (`MapGround::Heights`), a cell a sample across at 1:1, each surface in its
  material's colour times its picture's average (`Content::material_colour`); trees and structures were already on
  the map once the far view carried them (tests of houses, woods and plants); an open map turned, tilted, moved and
  zoomed by a gamepad's sticks and triggers without a script (`hud::PadSteer`); **Explored, As Last Seen**, the map
  keeping each column as it was when last within sight (`Maps::remember`), kept while the game runs, not in saves.
  Tests: a Terrain's tiles and the game's minimap of one, a pad's steering, a column changing only once seen again.
- ~~**Plants a world grows:**~~ done: a Foliage under a Block World grows by itself on the world's ground
  (`[obj.foliage.grow]`, `scene_file::GrowData`): the blocks it stands on, temperature, humidity and height ranges
  (a Biome sets the climate at once), steepest ground, spacing, least apart, chance, patch size, sizes, aligned to
  blocks or free, and a seed. `voxear_terrain::blocks::grow` works a chunk column's plants out from that column's
  generated blocks alone, on the placement grid structures share, so a column made alone agrees with its neighbours
  and the same world grows the same plants on every machine. The engine (`grown_plants`) keeps each column's plants
  on a hidden Obj of its own under the world, drawn and collided as the Foliage's, made as the column's blocks are
  and dropped as it goes, within the Foliage's draw distance, eight columns a tick. A plant is gone while its block is
  dug, changed or built over, and back when the ground is: worked out from the blocks, so nothing is saved or sent.
  Past the world's own blocks, a column under a coarser ring that shows has the same plants from the generator's
  heights (`grow::grow_far`, tested plant for plant against the blocks), each kept clear of the ring's coarser
  ground, so trees drawn to 500 m stand on far hills and are the same trees once near. A plant a script takes away
  is kept on its Foliage by column and number (`voxear_scene::CutPlants`), stays gone as its column comes and goes,
  and travels with the blocks' changes in saves and to joining players.
  Six starter plants made of small cubes (`voxear_render::StarterPlant`: Grass Tuft, Flower, Bush, Rock, Tree,
  Pine), each a box model written into the project's Plants folder when picked. Editor: a Foliage's **Grow** tool,
  and **Add plant** on a Block World's Settings, which takes any model or a starter and makes the Foliage, one step
  to undo; a click on a grown plant picks its Foliage. Tests: the rule (same every time, a column alone, by block, climate, height and slope, separation,
  patches, gone and back), the engine on a world without end (two rules, the camera moved and back, digging and
  building, a second run the same), a GPU picture of all six starters, the editor (a starter picked, grown,
  changed, undone). Manual: Foliage, Block Worlds, Box Models. Woods in the far view: a Foliage's `far_block` shows
  its plants past where they are drawn as a wood of that block (`grow::Woods`), over the ground as high as they
  stand on as many of a ring's columns as would hold a plant, or as the top block's colour in rings of far taller
  blocks; from the first ring the plants do not reach (`Woods::first_past`), where the plants themselves stop.
  The streamer takes it through a hook any generated thing can use (`stream::FarBuilt`: a stamp, the first ring,
  and a tile to build into): far tiles are kept on disk without what is built into them, a nearer ring made in
  full takes it block for block from the tile its ground would be, and a change builds those rings again and no
  ground. Tests: a wood over grass and none over the sea, the hook (built in, changed, nearer rings, gone, the
  near chunks untouched), a GPU world whose far view has faces of leaves. The same rule on heightmap terrains: see
  Terrain, More terrain generation.
- ~~**Small details on a Block World:**~~ done: thirteen more starter plants of small cubes
  (`voxear_render::StarterPlant`: Tall Grass, Daisy, Bluebell, Fern, Dry Bush, Mushroom, Birch, Dead Tree, Stump,
  Log, Stick, Pebbles, Boulder), the Tree with limbs under its crown, each growing where it suits it by climate,
  slope and patches (`grown_plants::starter_growth`); stumps, logs and boulders solid. A rule keeps **near**
  something (`grow::Near`, `near_plants`, `near_blocks` and `within` in `[obj.foliage.grow]`; Near plant, Near
  block and Within in the Grow tool): within so many metres of the plants another Foliage of the world grows,
  taken as that rule tries them (grid, chance, patches, and on generated ground climate and height), or of a
  place whose highest block is a given block. Sticks, logs, stumps and mushrooms keep near the trees, pebbles
  near rocks and boulders and, as a second Foliage, along the shore. Plants grow under leaves: a column's highest
  block to grow on looks through leaves and vines (`grow::Tops`), so a tree of blocks has grass beneath it and no
  rock on its crown. Editor: **All Starter Plants** on a Block World's Add plant row adds every one the world
  does not grow yet, one step to undo; **Starter Trees of Blocks** makes an oak, a birch and a pine as
  `.voxplant`s with bushy leaves and vines, their blocks and a structure each, and lists the structures on the
  world (`starter_trees`, `block_props::list_structures`); each block has a picture drawn there from whole-number
  hashes, 16 squares a side, and a material for it: bark, or cut-out leaves. Tests: the rule (near another rule's plants, near and
  far alike, near a tree of blocks, grass under a crown), every starter's model, a GPU picture of each starter
  and of a world growing them all. Manual: Block Worlds, Foliage, Structures. Structures list: a generated Block World's
  Inspector lists its structures under its biomes (`block_panel::add_structures`, `block_props::structures`),
  added by **Add Structure** or a `.structure` dropped on it, moved by its grip, taken out by its cross, each one
  step to undo and reachable as the **Structure** field (`field.set`); editor test: added, not twice, undone, moved,
  saved by reference in its order, taken out. Near blocks across a column's edge: a column's
  highest blocks (`grow::Tops`) are read 8 blocks (`NEAR_EDGE`) into the columns round it where they are made, and
  a column whose plants keep near blocks grows them again once a column beside it is made or made again
  (`grown_plants::Beside`); test: mushrooms round a crown just across a column's edge. Far trees of blocks were
  done with the far view's structures: coarsened in its nearer rings, then woods of their own leaves (86f6a318,
  7ca2f6ef; engine test `grown_plants_trees`).
- ~~**See-through blocks:**~~ done: a block drawn with a material that is cut out (`cutout` in its `.material`)
  is seen through, as leaves are. The engine reads it from the block's materials as a world's blocks are resolved
  (`BlockKind::cutout`, never written; `BlockFaces::see_through`), and again when a material is saved. Meshing
  (`blocks::mesh`, `blocks::hides`): a face shows against a see-through block as against air, a see-through block
  keeps its faces against its own kind, corners are still closed in by it, its faces are triangles to stand on,
  and a chunk of it through and through still has faces and is seen through by the cave culling. The block shader
  drops a face's fragments under its material's cutoff, in the depth pass, the shaded one and the sun's shadow
  pass (`blockShadowFragment`), so a crown's shadow is dappled. Tests: the faces of a tree of leaves against the
  same tree of solid blocks, the engine (read from the material, stood on), a GPU picture with the sky through a
  crown and lit ground in its shadow. Manual: Blocks. Smooth worlds: a block seen through is drawn
  there as a whole cube, the smooth surface running round it as round a block of parts (`smooth::part_triangles`),
  its faces against blocks that hide them left out, last in each level (`ChunkMesh::see_through`), so the sun's
  shadows draw them apart cut from their pictures as a chunk of cubes' cut faces are; the smooth branch of
  `terrainShading` and `blockShadowFragment` drop what its picture leaves clear. Tests: the faces of leaves in the
  air and on smooth ground, the ground flat under them; a GPU picture of a crown seen through in a smooth world as
  in one of cubes. Rays for bounced light: a chunk with faces cut out has its mesh for rays marked
  (`INSTANCE_CUT_PROXY`), not opaque in the scene the rays trace, and a ray reads the material its triangle's
  corners name, passing through where that picture is clear, by hardware rays and the software ones alike. Light
  from behind: a block face whose material is a foliage one is lit as a leaf (`terrainLeafDepth`), the sun through it
  from behind, its sunlit side's shadow taken a block and a half towards the sun. Tests: GPU pictures of bounced light through a wall of blocks clear all over and one cut out but
  filled, and of a crown lit from behind, of cubes and smooth.
- ~~**Living trees: logs that thin, trees that come down, saplings that grow:**~~ done.
  - **Logs** (`BlockShape::Log`): a log's placed state keeps the way it lies (`BlockFacing::axis`: up, east, north)
    and how thick it is across (`BlockState::size`, sixteenths, `LOG_SIZES` 4 to 14, 0 whole), set over the
    facing with the top bit (`to_byte`), so no older byte reads otherwise. A thin log is a post with arms of its
    thickness to the logs of its block beside it across its way (`shape::log_boxes`, `Around::joins` in
    `BlockFacing::ALL`'s order, by family); a whole upright one is drawn as a cube (`BlockKind::drawn_shape`); a
    log's ends take its Top surface by the way it lies (`mesh::log_facing`). `.voxplant`s grow trunks of whole
    blocks at the foot that thin to logs as they rise and branches of thin logs lying along the way they reach,
    each face to face (`plant::blocks_along`, `lying`, `branch`); `PlantModel::blocks` keeps each block's state,
    and `StructureBlocks::Plant::logs` its numbers (`structure::log_number`, `engine::blocks::log_numbers`).
    The starter oak, birch and pine logs are logs with ring pictures, and Starter Blocks has an oak log. A plain
    cube a plant names as its wood is read as a log (`Content::plant_woods`), so worlds of plant files made before
    logs thin too; a trunk thins most low down (with the square root of its height); leaves cover every block of
    wood in a crown with nothing over it and each branch's end (`plant::cover_wood`). Each log lies along its own
    step, so a slanting limb is a staircase joined end to end, and a thin log reaches only to a thicker log or one
    lying towards it (`mesh::around_of`), so two limbs side by side do not join. A conifer's branches go one way
    each round its trunk, each at a height of its own, rising a block at most, two blocks over the next one its
    way. The starter trees stand on longer trunks for a third-person camera (oak 9 to 13, birch 9.5 to 13.5, pine
    14 to 19 with a crown of 8 to 11; the maple and blossom 10 to 14 and 8 to 11), and so do the starter Tree,
    Birch and Pine models (`StarterPlant::lift`). Far off, a world's structures go on: rings 1 to 3 take them
    coarsened, a cell showing the block most of its built blocks are where a sixteenth of it is built
    (`map::FarStructures`); past that each plant structure is a wood of its own leaves in its structure's biomes
    (`grown_plants::structure_woods`, `Woods::biomes`, each later structure taking only the ground those before
    leave), and a wood's plants are crowns as wide as theirs over a trunk rather than columns.
  - **Chopping and felling** (`engine::trees`, `terrain::blocks::fell`): a log that chops (`BlockDef::chops`,
    `slice`) stands a slice thinner each time it is mined (`trees::chop`), and its last cuts it through; one that
    fells (`BlockDef::fells`) brings down what it held up: `fell::loose_tree` takes the logs of its family over the
    cut, corner to corner, unless one goes lower or stands on ground, with leaves within five blocks nearer it than
    another tree's logs and the vines hanging from them, and only where it holds leaves. They come out of the world
    onto an Obj of their own (`FallingTree`, `fell::LooseBlocks`, `loose_map` keeping each block where it was),
    which turns about the cut away from whoever cut it as a pole falls until a block meets ground, and a moment
    later breaks: each block's drops roll where it lies (`item_drops::rolled`, a thin log a share as thin as it
    is), and `trees::Felled` is told to scripts. Rendering: a Block World can be drawn turned (`BLOCKS_TURNED`,
    `GpuBlockWorld::turn`, `turnedPoint` in `block_quads.slang`, its faces' pictures read where they rest as a
    moving part's are, chunks picked in its own space by `turned_planes`), lit by the bounced light of the world
    it came from, no rays for the GI.
  - **Items on the ground** (`engine::item_drops`): an `ItemDrop` falls onto any world's blocks and rests, turning;
    those of one item resting together join; drawn as a small cube of the material its item's block has, or its
    item's Dropped prefab (`DroppedAs`); taken up after half a second, gone after five minutes; not saved.
  - **Saplings** (`BlockShape::Sapling`, `BlockDef::grows`; `terrain::blocks::sapling`, `engine::saplings`): a
    sapling is crossed sheets, no ground. It takes root on a whole block of ground with light enough for its plant
    (`sapling::light_at`: open sky, a fifth less a leaf over it, none under ground). A world keeps its growing ones
    (`Saplings`, nineteen bytes each, `VXSW` in script captures); each stage is the same tree at a share of its
    size from its place's seed (`stage_model`, `young`), grown where it has room (`has_room`); one that waits a
    stage long dies, a young tree stops. Planted by hand, scattered by a felled tree (`PlantDef::sapling`,
    `saplings`), by a sapling item resting four seconds, or found as a world's chunks change. `.voxplant`:
    `grow_time`, `stages`, `light`.
  - **Editor:** Log and Sapling shapes, Chops and Fells under Breaking, a Sapling's Grows into; a `.voxplant` has
    an Inspector of its own (`plant_inspector`: Trunk, Crown, Blocks, Saplings). Starter trees have saplings, ring
    pictures, and items for their logs and saplings.
  - **Scripts** (native API 86): `Trees.Chop`, `Fell`, `SlicesLeft`, `Away`, `Felled`; `ItemDrops.Drop`, `Near`,
    `Take`, `Collect`; `ItemDrop`; the `ItemPickup` behaviour; `Saplings.Plant`, `Grow`, `All`; `Block.Chops`,
    `Fells`, `IsSapling`; `BlockState.Size`. `Blocks.Mine` and `BlockMiner` chop and fell by themselves, and
    `Blocks.Place` plants a sapling item. Console (`vox editor call game.console`): `ChopLog`, `FellTree`,
    `PlantSapling`, `GrowSapling`, `ListSaplings`, `ListDrops`.
  - Tests: log states and boxes, trees that thin with branches face to face, what a cut log held up, sapling
    stages, light and bytes; a game chopping, felling and taking up logs, and saplings rooting, growing, dying and
    scattered; a script doing it all; saplings in captures; GPU pictures of a tree of logs and of loose blocks
    turned. Manual: Blocks (Logs, Saplings, Breaking), Block Worlds (Trees that come down, Saplings), Structures,
    Blocks and Items from Scripts.
  - **Seeding, withering and keeping** (`engine::tree_seeding`, `terrain::blocks::wither`, `engine::withering`,
    `engine::loose_saves`): a grown tree lets saplings fall round its crown as often as its plant's `seeds` says
    (an hour of play, 1 by default; **Seeds** under Saplings), four chunks of a world looked at a second and scaled
    to its size, falling through leaves to the ground; a world stops at 48 growing. Leaves no log holds within five,
    leaf to leaf, wither one by one 1.5 to 9 seconds after a log near them goes, by player, script or felling, found
    by holding each chunk against how it was; they drop their drops and now and then a sapling. Leaves put down away
    from any tree never wither; a block's **Withers** (Breaking) turns it off. Items lying and trees still falling
    are kept with their world's changes (`VXLO` after `VXSW`), so a save keeps them and a player who joins sees a
    falling tree go on falling. Far off a thin log fills only its share of a cell (`map::far_cells`), so thin
    branches no longer stand as whole cells; drawn smooth, a thin log is a rod as thin as it is. Scripts:
    `Trees.Wither`, `Trees.Withering`, `Block.Withers`; console `WitherLeaf`, `CountWithering`. Tests: withering
    leaf to leaf and of a crown beside another, a crown withering in a game and a hedge staying, a falling tree and
    items put back mid-fall, a tree seeding, far cells of thin logs, a smooth thin log, a script withering. Manual:
    Block Worlds (Leaves that wither, Saplings), Blocks (Breaking), Structures, Blocks and Items from Scripts. Not
    done: in a networked game each machine withers and seeds for itself; withering goes by place and comes out alike,
    but seeding picks its chunks by a count of each machine's own, so saplings differ until a game sends its changes.
- **Baked far view and faster chunk loading** (researched; the measurements and staged plan are in
  [research/far-view-and-chunk-loading.md](research/far-view-and-chunk-loading.md)). Every level of the far view is
  made at run time; only rings 3 and up keep their bare ground on disk, and that cache is started afresh whenever a
  world's file changes. The Realm sees less far because its generator costs 3–5 times the Islands' (a near column
  465 ms, a ring column ~600 ms, 95% of it trees and structures): at Medium it makes no far tile in its first two
  minutes. A kept tile reads in 0.08 ms against 71 ms to make it. Stages to pick from: comparing a world's settings
  once a frame (−8 ms a frame on the Realm) and a cache keyed by its ground; far tiles kept with what is built on
  them, in region files with zstd; levels 5–7 baked for the whole world (12 MB for a 51 km world) with edits lowered
  into them, coarsest first, two more levels to see the whole world; rings 1–2 from runs; hand edits as runs of
  equal blocks with zstd (Fantasy City's 10.3 MB to 42 KB); generator profiling; threads by the machine.
  - ~~**Stage 0:**~~ done. A world's making compared once a frame, its tables by pointer: the Realm's frame median
    12.9 → 2.7 ms. Far tiles kept by what makes their ground (look and distances left out), older folders removed but
    the two last used. One in eight columns made at once kept for the rings at Medium. Tests: a making the same by
    its tables, tiles' folder kept across look changes, folders pruned, rings asked at eight at once. Next: stage 1,
    every level made kept on disk with what is built on it, for endless worlds and worlds of a set size alike.
  - ~~**Stage 1:**~~ done. Every column a streamed world makes, endless or of a set size, is kept as made at every
    level (its own blocks, rings 1–2 and the far tiles with trees and structures built in) in region files of 8×8
    columns with zstd, each stamped with what it was made from; hand edits are put in as it is read. A column read
    back costs 0.5–25 ms against 60–870 ms made; the Realm's whole Medium view came back in 12 s and the Islands' in
    14 s (cold: 2 minutes and more), in 8–11 MB. The cache folder also folds in the biomes' and structures' contents.
    Tests: records read by stamp, the last kept read, a region written afresh, a spoilt record not read, chunks kept
    whole; the rings kept on disk and read back, a tower kept in a tile, a tower built near shown in kept rings.
    Next: stage 4 (compact edits) or stage 2 (baked far levels for the whole world).
  - ~~**Stage 4:**~~ done. `.blocks` version 5: a chunk's blocks one by one kept as runs of one block along its
    rows, varints, the whole in zstd; versions 1–4 still read. Fantasy City's hand-built town, 2.56 M blocks: 10.3 MB
    → 42 KB, read in 3.7 ms. Saves of scenes and edits sent to players who join are as small. Tests: walls and floors
    as runs, every older version read the same, smooth cells' fills, lists out of order, runs past a chunk refused.
  - ~~**Stage 2:**~~ done. Bake Far View (palette; `blocks.bake_far`, `blocks.bake_far_status`, `blocks.bake_far_stop`):
    every built tile of levels 3 out over a world of a set size, or 16 km round one without end, coarsest first, on
    every core but two, stopped and started again where it was; the status bar shows it. Streaming reads baked
    levels before anything else, coarsest first, on a quick lane of the terrain's threads that never waits behind
    columns being made. The Realm (51 km) baked in 65 minutes into 232 MB (levels 7–4 in 3 minutes, 57 MB); from a
    spot never visited, the land shows to the horizon within seconds where unbaked it showed nothing past its own
    blocks after a minute. Tests: a bake whole, again finding all, stopped; streaming the coarsest first; the editor's
    calls baking, finding all and stopping; a quick job not waiting behind long ones. A bake now ships with a game
    build and takes in rings 1–2 (stage 5).
  - ~~**Stage 3, structure sites by region:**~~ done (measured first: rings from runs would have saved nothing, as
    the time went to structures). Each structure's kept sites are worked out once for 8×8 chunk columns and kept;
    every column, far tile and map tile builds only those reaching it; the site checks' key no longer writes out the
    whole generator. On the Realm a near column went from 474 to 38 ms and a ring-1 tile's structures from 561 to 13
    ms; its near ground is drawn in 10 s and rings 1–2 in about a minute, where they took over two. Test: every
    column across a region's corner built one column at a time and from regions, the same block for block.
  - ~~**Stage 5, generator profiling and a bake shipped:**~~ done. The Generator panel's **Profile** times each node
    as the world is made and writes its time and share on it, twice a second; `generator.profile` starts, stops and
    lists the nodes, the slowest first. Each compiled step remembers the node it was compiled for, and a run times
    its steps only while profiling is on, so a run costs nothing more otherwise. A game build copies each streamed
    world's last bake (its levels baked whole, not what was only kept as seen) into the build's `FarView`; a built
    game keeps its own far view beside its saves and reads the shipped bake where it keeps none, never writing into
    the build. `blocks.bake_far from=1` bakes rings 1 and 2 as their columns' blocks with what is built into them,
    as streaming keeps them; the palette's bake still starts at 3, as rings 1–2 of a 51 km world are about 2.7 GB.
    Tests: a graph's nodes timed and none after stopping; the call listing them slowest first; rings 1–2 baked
    the same as streaming makes them; a shipped bake read and never written; a build copying only the last bake's
    whole levels. Not measured: a large world's generator profiled node by node.
  - ~~**Stage 6, threads by machine:**~~ done. A preset's terrain threads are a share of the cores (Low a quarter,
    Medium half, High all but two, Ultra all but one, two at the least), columns at once following them; terrain and
    bake threads run at a lower priority than the game's. On a 24-thread machine Medium makes terrain on 12 threads
    where it used 4: the Realm's rings 1–2 come in 30 s where they took 60. Tests: shares on 1, 4 and 24 cores, the
    same distances on any; scripts reading the machine's numbers.
  - ~~**Still Objs cost little:**~~ done. The Realm's slow frame away from its city was the city's 7,900 Objs
    (2,700 colliders, 3,700 mesh renderers, 600 LOD Groups), all live though their ground is 9 km off. Transforms
    are worked out in arrays by entity rather than two hash maps, and a `WorldTransform` is written only where it
    changed; physics finds gone bodies and plants with a set rather than a search through every collider, walks an
    Obj's parents once for its place and dimension, and takes apart only a matrix that changed; collider meshes are
    checked without copying their asset's name; LOD Groups work out each parent's levels once for everything under
    it; components are looked up by type, and physics' bodies by entity, without hashing them again. On the main
    core at Medium, quiet machine: median 12.7 → 5.8 ms, 95th percentile 15.0 → 8.3 ms; back to back on a busy one,
    12.5 → 8.2 ms and 19.8 → 10.7 ms. Physics 2.6 → 0.8 ms, transforms 2.4 → 0.6, the render's extract 2.5 → 1.8,
    collider meshes 0.9 → 0.3. The GPU is unchanged (least of 60 frames 5–6.5 ms either way). Tests: still Objs not
    written again, a parent moved carrying its children, an entity's index used again; a still collider following
    its parent when it moves and is scaled. Objs to keep for later that never stood on made ground go once they
    stand more than four columns past the near ground round the camera and every player, so a scene's town far off
    is put away when play starts and comes back with its ground; one to destroy still waits for its ground. Test: a
    house 3 km off put away and back when the camera goes there, a wolf beside it and a barrel near kept waiting.
- ~~**Throughout:**~~ done: chunks culled against the frustum and last frame's depth, and the smallest save and
  network data (only changes from what a build or a seed makes, as commands while few and compacted deltas once many).
  - ~~**Smallest changes:**~~ done. Block changes version 6: places as how far from the last, counts as varints, and
    compressed only where that is smaller, so a few changes go raw, a handful of bytes each. One block dug 48 → 25
    bytes, ten scattered 146 → 101, a room hollowed 54 → 52; a 6,924-block file 418 → 407. Saves, joins and
    `Blocks.CaptureEdits` all take it. Tests: one block, a tunnel, scattered blocks and a room, each read back, and
    version 5 still read.
  - ~~**Chunks hidden behind nearer ground:**~~ done. Past the chunks within two of the camera, each block chunk in
    view is tested against the depth pyramid every frame: those seen last time are drawn early with the near ones, the
    rest after the pyramid, each draw given no instance where its chunk's box is hidden. What each test found is read
    back to say which go early next time, so far ground still asks for its shadow pages. The test costs 0.004 ms. In
    a GrownPlants copy at 1080p, least of the last 600 of 1,500 frames: 60 m over a lake, 1.86 of 5.73 million
    triangles found hidden, GPU frame median 13.3 → 11.9 ms (block depth 2.66 → 1.85, block shading 5.51 → 4.99);
    standing in a cut, 4.27 of 4.31 million hidden, 10.2 → 6.2 ms. Pictures the same. Profiler row **Blocks
    hidden**, and `vox render` prints it.

## World building (done)

Worlds of blocks without end generated first and crafted on top: buildings that level their plots, roads, kits of
prefabs placed and lined up, painted land, mountains and biomes, areas the game asks about, and routes. Everything
placed can be moved or deleted and the ground comes back. The plan, with answers to its open questions, is in
[research/world-building.md](research/world-building.md); the design in
[ARCHITECTURE.md](ARCHITECTURE.md#world-building).

- ~~**World layers and Ground Fit:**~~ done (stage 1). World layers between the generator's ground and the hand
  edits, worked out per column from where it is, indexed by chunk column, shown in the far view and on the map from
  the start, and made again only under what changed, in the background, hand edits kept, the old drawn till the new
  is ready. The Ground Fit component: boxes and an outline in the Obj's space, Foundation, Flatten or Cut, levelled
  at the Obj or a point (its door), Sink, Margin, a walkable Slope Out (0 for a wall), Fill and Top blocks, Clear
  Plants (generated trees, plants and structures left out), Priority. Placing in the Scene view lands it on the
  ground without its own cut; a gizmo draws the footprint, margin and slope out; Gizmos ▸ Bare Ground hides the
  layers. Structures' Ground gains Cut. **Streams With Ground:** Objs go with their ground as it streams out,
  kept for later (made again exactly, their fits still shaping the ground) or destroyed, scripts told with
  `OnGroundUnloading` and `OnGroundLoaded`; fitted Objs are kept for later. C#: `Obj.GroundFit`, `AddGroundFit`,
  `GroundFit`, `FitBox`, `FitMode`, `FitLevel`, `Obj.StreamsWithGround`, `AddStreamsWithGround`, `WhenUnloaded`
  (native API 96). `vox editor call`: `ground_fit.land`, `world_layers.status`, `world_layers.hide`,
  `blocks.columns`. Two `vox render` runs on one world no longer write a far tile through the same file name.
  Tests: layers' shapes, order, ids and changed columns; a streamed world remade under a fit, a hand edit kept, an
  untouched column not made again, alike with a world made with the fit from the start, and its far tile; a game
  levelling, moving a fit and the ground coming back, Objs kept and destroyed with their ground and coming back;
  scripts' whole component. Manual: World Building (World Layers, Ground Fit, Streams With Ground), Structures.
  Not done: slabs on the slope out, Fill and Top for blocks a world does not hold yet, more boxes in the Inspector,
  records kept in a game's save, smooth worlds and worlds of a set size. Ground cover grows on a plot's top as on
  any block of its kind: a Top without ground cover keeps the plot bare.
- ~~**Roads and Area Fill:**~~ done (stage 2). The Road component: points in its Obj's space with a width each,
  dragged in the Scene view onto the ground, added halfway or past the end, taken away with Shift, widths dragged at
  each side, an end let go of on another road snapped onto its middle; a mix of blocks by weight or a pattern of
  them, an edge and a kerb; Follow or Grade (a straight line between its points, climbing no more than its grade)
  with a slope out; whole-block or slab steps; bridges on piers over low ground and water, tunnels with roofs through
  high ground (the ground over them kept), canals; the higher priority laid where two cross; stops square at its
  ends. The Area Fill component: an outline paved with a mix or a pattern, following the ground or level. C#:
  `Road`, `RoadPoint`, `MixBlock`, `RoadGround`, `RoadSteps`, `AreaFill`, `AreaLevel`, `Roads.Nearest`, `RoadHit`.
  `vox editor call`: `road.set_points`, `road.set_mix`, `area_fill.set_outline`, `roads.nearest`. Tests: palettes,
  patterns, grades, edges, slope out, tunnels, bridges, kerbs and canals per column; a graded road laid in a streamed
  world with its blocks and found from a place; road calls set, found and undone in the editor; scripts' whole
  components. Manual: World Building ▸ Roads. Not done: stairs as steps, junctions blending two grades, a road
  asked of the generator's town roads, bridges kept over water of their own.
- ~~**Placing tools and nav for placed models:**~~ done (stage 3). The Placement component (footprint, front, door);
  lining up prefabs along a Road facing it, set back a little more or less each, no two alike side by side, skipping
  what Placements and Ground Fits take; scattering over an outline or an Area Fill by density; one prefab placed
  facing the road nearest; each made on the ground without its own fit, one step to undo, the same seed the same
  street. The Prefab Brush component and Scene view tool: up to six prefabs picked with their pictures, Paint
  strokes by radius and density, random or set turn, scale range, lean with ground, steepest slope, Shift to take
  away, Single clicks with R turning, facing the road. Walkable: a still collider stamped into block navigation by
  the cells its surfaces pass through, only the chunks it reaches rebuilt as it moves, a door left open;
  `navigation.status` counts them. A Block World's Build tool gains **Restore**, putting blocks under the brush back
  as the ground was generated with its layers (`blocks.restore` for a box). Box models of one bone and no clips drawn
  with no skin. C#: `Placement`,
  `Placing.LineUp`, `Placing.Scatter`, `PlacingChoice`, `LineUpSettings`, `RoadSide`, `PrefabBrush`, `BrushMode`,
  `Walkable`. `vox editor call`: `place.prefab`, `place.line_up`, `place.scatter`, `place.brush`. Tests: lining up
  and scattering; a walkable platform stood on and a door left open in a streamed world; a street lined up through
  the editor, facing the road, undone as one step; scripts' components; a one-bone box model unskinned. Manual:
  World Building ▸ Placing Prefabs, Navigation ▸ Walkable Models, Box Models. Not done: a grid panel of a folder's
  prefabs (the Prefab Brush's pickers show their pictures), kits baked once per prefab (each instance is stamped),
  doors that block when shut.
- ~~**Painted maps:**~~ done (stage 4). Land, Height and Biome maps kept in tiles only where painted (8 m a pixel,
  biomes 4 m), without end, in a `.maps` file beside the world. Read by the generator itself: land blended into the
  landmass before the coast curve and raising or sinking the coast, so painted land grows a coast of its own and sea
  painted sinks it; height under the ridges, erosion and gullies, so a painted mountain gets the generator's own
  peaks; a biome chosen before the climate rules with ragged edges; rivers, climate and structures following. Only
  the columns under a stroke made again, at every level, and far tiles kept by the paint over them; nothing compiled
  again. Build gains Land, Height, Biome and Erase brushes with Radius, Strength and Falloff, Shift to take away,
  Ctrl to smooth, each stroke a step to undo. The Painted Map node. C#: `Painting.Paint`, `PaintMap`, `PaintMode`.
  `vox editor call paint.map`. Fitted Objs, roads and brushes now land on the world's own generator. Tests: maps
  painted, erased, written and read; painted height and land raising and sinking the generator's ground with nothing
  compiled again; a stroke remaking only its columns and its far tile kept apart; the node; brushes' calls painting,
  undone and saved. Manual: World Building ▸ Painting Land, Generator Nodes. Not done: a quick coarse preview while a
  stroke is held (near columns are made as it goes), the maps sent to players who join.
- ~~**World Areas and Routes:**~~ done (stage 5). The World Area component: an outline dragged in the Scene view or a
  patch painted with the Block World's Area brush (the Area map in the world's `.maps`), Heights Any or Between,
  Priority, No Structures, and tags, each an Area Tag data asset carrying a data asset of the game's own; Area
  Defaults on the world for a tag, per biome or anywhere. Structures' placement gains `within` and `never_within`
  areas' tags, near and far alike, only the ground round a changed area made again. The Route component (Road, Sea,
  Air or a Route Kind data asset; width, one way, a sea route's draught and shore, On Map) and Route Stop with a data
  asset; routes of a kind joined where they meet, every Road among them, ways found with the stops they pass, the
  nearest place on one, a cursor by distance; sea routes laid over the generator's own ground however far off, drawn
  red when a repaint runs them aground. Areas tinted and routes drawn in the Scene view (Gizmos ▸ Areas and Routes),
  routes on the game's maps; the road handles also edit routes and the outlines of World Areas and Area Fills. C#:
  `WorldArea`, `AreaShape`, `AreaEntry`, `AreaTag`, `AreaDefaults`, `Areas.At`, `Areas.Value<T>`, `Areas.Has`,
  `Route`, `RouteKind`, `CustomRouteKind`, `RouteStop`, `Routes.Find`, `Routes.Nearest`, `Routes.LaySea`,
  `RouteWay.At`, `RouteHit`, `WorldArea.Paint`. `vox editor call`: `world_area.set_outline`, `areas.at`,
  `areas.value`, `route.set_points`, `route.lay_sea`, `routes.find`, `routes.nearest`, and `paint.map map=area`.
  Tests: areas holding places by outline, paint and height, structures kept out or within; trees built round a No
  Structures area and only within a tagged one; ways found along joined routes, one way, stops passed, the sea
  search round an island; in a game, areas found by outline, paint and defaults, a sea route laid over sunk land and
  aground on a raised shoal, laid again round it; the map drawing a route; editor calls making, asking and undoing;
  scripts' components; a C# cursor. Manual: World Building ▸ World Areas, Routes; Structures; Painting Land. Not
  done: generator town roads joined into the route graph, air routes kept over the ground, an area's outline drawn
  on the ground rather than at its Obj's height, a structure's own size checked against an area's edge.
- ~~**Streamed worlds of a set size:**~~ done. An endless world can be given a World Size of any number of blocks
  from its corner, streamed round the camera as without end, and an Edge past it: Sea (the land sinking into it
  over Edge Width with a coast of its own, the sea bed Sea Depth down, rivers running off into it), Cliffs (three
  sheer faces with ledges up to Cliff Height, high land past them) or Nothing (no ground, its rock showing in its
  sides). Sea and Cliffs are the generator's own ground through the new World Edge node, so the far view, the map,
  structures and rivers keep to them, the biomes' pillars stop at the coast, and the edge wanders. Inspector rows
  under Endless, reachable through `field.set`. Tests: the node's sea bed, ledges and inside; a world's ground past
  each edge, no chunk or far tile past a Nothing edge; editor calls setting and undoing them. Manual: Block Worlds ▸
  A set size, Generator Nodes ▸ World Edge. Flat ground streams too: **Streamed**, or a Ground Size past 4096, gives
  the world a flat generator of its own beside its file and streams it to its size, so a new world can be 20 km
  across and built on by hand anywhere (tested: made 20 km across, a block built 15 km out kept as the view leaves
  and comes back).

## Far view ✅ (done)

Worlds that read to the horizon with no setup: what lies kilometres off keeps its shape, its lights and its depth, and
the far detail levels do not show where they begin. The design is in [ARCHITECTURE.md](ARCHITECTURE.md) under Far
lights, Far shading and Distance haze.

- ~~**Far lights:**~~ done. Every lamp, lit window and torch past its range still shows as a small glowing point in
  its own colour and brightness, dimmed with distance, by the haze and fog between and behind anything nearer; spot
  lights mostly from in front, panel lights only from in front; none within its range, where it lights a room. A world
  of blocks' glowing blocks show the same way, gathered by cubes of four blocks, out over its far rings. On for every
  light; Far glow on each light (`far_glow`, `Light.FarGlow`) and Project Settings ▸ Graphics ▸ Far Lights
  (`[far_lights]`: enabled, strength, size, distance; `ProjectSettings.ChangeFarLights`) turn it off or tune it,
  through `vox editor call` too. The pass costs 0.005 ms (least of 60 frames, 1080p, Greywater Basin at night with 540
  lamps). Tests: a lamp 300 m off glows, not with its far glow off or the project's setting off, not behind a wall;
  dimmer four times as far, brighter stronger; a chunk's glowing blocks gathered by cube; scene files and Light fields
  keep the switch. Manual: Lights ▸ Lights far off. A block of parts too thin to draw far off, as a hanging lantern,
  is dropped from the far columns' blocks but keeps its glow there (test: lanterns hung near still glow from the
  column drawn on past the world's own blocks once the camera is four columns off).
- ~~**Distance haze under a gradient sky:**~~ done. The atmosphere's aerial perspective hazed far land, water, plants
  and particles, but a gradient sky, the default, hazed nothing. Now everything is hazed through one function under
  either sky: under a gradient one by the same air's extinction towards its horizon colour, set by the sky's Haze and
  Distance haze (now shown for both skies), closing in at an endless world's far view. Weather thickens it as before;
  the height fog stays a layer of its own. Test: a black block 4 km off under a gradient sky is half hazed towards
  the horizon's blue, none with Distance haze 0. Manual: The Sky ▸ Haze.
- ~~**Merged far meshes:**~~ done, under M13 below: a level's still models merged cell by cell into one mesh a
  material, drawn in their place past a distance. Not done: textures baked into one atlas a cell.
- ~~**Baked far shading:**~~ done. Past the reach of the sun's real-time shadows, far hills keep their shape: a map 8
  km each way round the camera, about 8 m a texel, is drawn from above out of the terrain, worlds of blocks and their
  rings and the meshes that stand still, through the sun's own shadow pipelines; one pass then works out from its
  heights where the sun is hidden by far ground and how closed in each place is. Far ground takes the sun from it,
  blended in over the last part of the real shadows' reach, and its sky light is darkened in valleys and between far
  trees past a few hundred metres. The heights are drawn again only when the camera moves 2 km or the far ground
  changes (at most every 300 frames); when the sun turns a degree, only the map pass runs. A new map is made over 12
  frames while the old one stays shown, from a second picture: the heights in 8 strips of rows, split where each draws
  about as many faces of the worlds of blocks, then the map pass in 4; worlds of blocks draw only their faces turned
  up into it, their sides being edge on from above. Project Settings ▸ Graphics ▸ Far Shading (`[far_shading]`:
  enabled, and distance and resolution as advanced settings; `ProjectSettings.ChangeFarShading`), through `vox editor
  call` too. Costs, least of the frames drawing it at 1080p: on an endless world of blocks 0.27 ms for each strip of
  heights (6.2 ms for all of them at once before) and 0.35 ms for each strip of the map pass (1.5 ms at once); on
  Natural World's terrain 0.03 ms for each strip of heights (0.1 ms at once) and 0.36 ms for each of the map's (1.6 ms
  at once); read every frame, within the noise of a frame (under 0.2 ms); 16 MB more for the second picture. Tests:
  ground 300 m off past the cascades lies in a 60 m wall's shadow, not with far shading off, and comes into it over
  the frames a new map takes; when the map is drawn again, a strip a frame and the strips balanced; only the faces
  turned up drawn from above; the settings written, read back and kept in bounds. Manual: Lights ▸ Shadows far off.
  Not done: a small voxels world's ground is not in the map (its own far shadow stays); one height a column, so no
  overhangs.
- ~~**Far-view defaults:**~~ done. A new endless world starts with its own blocks to 256 m, its rings to 16 km, the
  haze closing in there, far lights to 20 km, far meshes from 300 m and far shading on. The Infinite World template's
  villages hang lanterns in their houses' windows and under their wells' roofs, and its Lantern block, and the one
  Starter Blocks makes, give light, so a village shows at night as warm points from 80 m to over 600 m off, where none
  showed before. Test: every house and well of the template's villages holds a block that gives light. Manual: Block
  Worlds, Blocks.

## M9 — Navigation, cameras and Timeline (in progress)

- Navigation, for block worlds first, then mesh levels:
  - [x] **Places in worlds of blocks** (`voxear_nav`, a crate of its own): where something can stand, made from
    a world's blocks chunk by chunk through a walking table (five bytes a place: its height, the room over it,
    its floor's top in sixteenths so slabs are stood on half a block down, its area, standing or wading; about
    7 KB for a chunk of rolling land, 12 KB with caves), steps between them worked out as they are walked by the
    walker's own height, step and drop, eight ways with no corner of a wall cut; regions of places a few to a
    chunk for walkers one, two and three blocks tall, and a coarse graph of edges between them, each crossed
    where its steps are; ways found over regions and then over places kept to them, leaning a little towards the
    goal (`greed`, 1.25: some 2% dearer, a tenth of the places looked at), a long way found place by place only
    for its first chunks (`Continues`), the nearest way where the goal cannot be reached (`Partial`), and the way
    pulled tight into corners walked straight between; a world's places kept up with its blocks on navigation's
    own threads (`threads`), only the chunks whose `Arc` changed made again, the rest shared, a small change
    waited for the frame after it, ground streaming in taken when it is done. **Block Mob** walks on them:
    searches in the background, taken the next frame, staggered by the mob's number, a way found again when a
    chunk it goes through changes, straight corner to corner. Timings (test build, least of 20): a chunk's
    places 0.2 ms (0.5 ms with caves), a 100-block way 0.5 ms, a 500-block way 0.6 ms. Tests: places on slabs,
    in water and across chunks; regions, walls and drops; ways round walls, up steps, over fords, partial and
    continuing; ways reaching wherever a search a block at a time reaches, the coarse graph keeping them within
    5% of the cheapest; chunks edited, streaming out and back, a block numbered for the first time; the timings;
    the Block Mob tests as they were.
  - [x] **Nav Agents** (`voxear_engine::nav_agent`, `[obj.nav_agent]`, Add Component ▸ Navigation ▸ Nav Agent,
    every row with a tooltip): the easy way a destination, the full way its path, corners, status, cost,
    remaining distance, velocity and the velocity it wants. Agents step in the fixed step, before physics, and
    only where their Obj has authority: each takes the way it asked for the step before (a `threads::Job`, done
    there and then if no thread had begun it) and asks again when its destination moves to another place, a
    chunk on its way changes, or a way found part of the way nears its end; it steers corner to corner
    (`voxear_nav::steer`: past each corner as it is reached or overshot, slowing to stop by its end, its speed
    changing no faster than it may); then all of them choose their velocities together, each going round the
    others and every other Character Controller by reciprocal velocity obstacles on the terrain's threads
    (`voxear_nav::avoid`: neighbours from a grid, a half-plane for each, a small linear program on the ground
    plane, its share of the turning by priority). It moves by its **Character Controller** (falling, swimming
    up in deep water, stepping a block), **Along the Nav** (`blocks::moving::slide`: kept on the places,
    sliding along what is in its way, falling where they drop away; no physics, for crowds), or **Not at All**
    (a script or the motion matcher moves it by its desired velocity). **Block Mob** now sets where to go by
    its goal (`set_destinations`) and walks as an agent made of its settings, or by the Obj's own Nav Agent, so
    mobs go round each other too. C#: `Obj.NavAgent`/`AddNavAgent` (`Destination`, `Stop`, `Resume`, `Warp`,
    `Arrived`, `HasPath`, `PathPending`, `PathStatus`, `RemainingDistance`, `Velocity`, `DesiredVelocity`,
    `NextCorner`, `Path`, every setting), `NavPath`, `NavPathStatus`, `NavMoves`, `NavAvoidance`, and
    `Navigation.FindPath`, `IsReachable`, `Nearest`, `RandomPlace`, through `ComponentKind::NavAgent` and
    `Navigation` with no JSON. Timings (test build, least of 60 steps): 500 agents along the nav crossing a
    square both ways, a step in about 1 ms. Tests: an agent round a wall by its controller and along the nav; two
    passing in a corridor three blocks wide; twenty through a doorway two blocks wide, none left stuck; the 500;
    a C# script sending an agent and asking Navigation for ways; the Block Mob tests, as they were, on agents.
    Manual: Navigation (Nav Agents, Finding Ways from Scripts).
  - [x] **Doors, swimming and jumps in block worlds**: places of two more kinds, on the top of water too deep
    to stand in (swum, area Swim) and in a shut door (opened, area Door; a door is no floor, and its room counts
    the door open); a `Walker` that swims, opens doors and jumps gaps of up to two blocks (`jump_step`: every
    column between dropping away more than a step, with room for the arc, the far side no more than a block lower
    or half a block higher); regions kept for the walker of each height that does everything, so a coarse way
    never misses one, and a search kept to them looking again without them where a walker that does less finds
    no way; ways saying which corners are jumped to and which doors they go through; straight lines through a
    block's corner on sloping ground where both ways round it are walkable (a 500-block way 5 corners, not 45).
    Nav Agents (**Opens Doors**, **Jumps**, and **Swims** now crossing deep water) open each door on their way as
    they come within two blocks of it (`DoorsToOpen`, opened by the game with its content) and jump: up by their
    Character Controller at the edge, or along an arc along the nav. Block Mobs jump and swim, and open no doors.
    C#: `NavAgent.OpensDoors`, `Jumps`. Tests: door places and swim places; a door gone through only by what
    opens doors; deep water swum only by what swims; gaps jumped only as wide as a walker jumps; an agent opening
    a shut door in a wall and one that opens none stopping at it; agents jumping a trench by both ways of moving.
  - [x] **Areas and costs**: areas Walkable, Road (0.6), Water (3), Swim (4), Door (2), Not Walkable (never
    crossed) and four of a project's own, named and costed in **Project Settings ▸ Navigation** (`[navigation]`,
    carried into builds); a `.block` picks its **Nav Area** in a dropdown (`BlockNavArea`, saved as its word,
    through `BlockFaces::nav_area` into the walking table); a **Nav Area** component (Add Component ▸
    Navigation ▸ Nav Area: Size, Area) gives the places in its box an area, for searches (`AreaBox`); no corner
    of ground that may not be crossed is cut, cornerwise or in a straight line; searches guess plain ground's cost
    ahead, so roads cost no search more places where there are none. C#: `NavAreaType`, `Navigation.AreaAt`.
    Tests: a road walked at its cost, ground nothing walks on gone round through its gap, a box closing the gap;
    an agent going round a Nav Area nothing walks on; a script reading the area of plain ground and of a road box;
    every Project Settings row and every component's fields reached. Manual: Areas and Costs.
  - [x] **Nav Links** (`navigation::NavLink`, Add Component ▸ Navigation ▸ Nav Link: End in the Obj's own space,
    Kind Walk, Jump, Climb or Teleport, Both Ways, Cost): searches take each as one step, from the place nearest its
    Obj to the place nearest its end, costing as far as it goes and its cost more, the coarse graph too
    (`voxear_nav::Link`, `Joins`); its two ends are always corners of a way, marked by the link's kind
    (`FoundPath::links`); agents cross it along its line, or an arc for a jump, at once for a teleport, whatever
    way they move. Drawn as arrows by the Navigation gizmo. Tests: a way over a wall only by a link, one way only;
    an agent climbing a ladder link onto a platform four blocks high, by its controller and along the nav;
    every component's fields reached. Manual: Nav Links.
  - [x] **The Navigation gizmo and the calls**: Gizmos ▸ Navigation (Preferences ▸ Scene View ▸ Gizmos,
    `nav_gizmos`) draws a square on the floor of each place within 40 m of the Scene view's camera, coloured by
    its kind, the nearest 8000, and each agent's way corner to corner, while editing and playing
    (`editor/nav_view.rs`). `navigation.status`, `navigation.path`, `navigation.nearest`, `navigation.agents`
    and `nav_agent.set_destination`, through `nav_agent::{find_way, nearest_place}`, which scripts' `Navigation`
    uses too; `vox mcp` reaches them as it reaches every call. Tests: a tool finding a way over a Block World,
    reading what is kept and sending an agent, and a picture of the Scene view with the gizmo off and on (the
    ground under the camera tinted); every component's fields reached, the Nav Agent's among them.
  - [x] **Project Settings ▸ Navigation ▸ Budgets** (`navigation::NavBudgets`): Searches a step (64), Done in the
    step (8) and Places a search looks at (60,000), which agents spend from each step. Test: a crowd of twenty sent
    off at once beginning every search in the first step, or two of them with a budget of two, and all arriving.
  - [x] **Baked nav meshes for levels of models** (`voxear_nav::mesh`): every still collider's triangles
    (`navigation::bake_triangles`, from the level's real middle) laid into a grid of columns 0.3 m across, each
    triangle clipped to each column so walls count as well as floors; a span's top walkable where its triangles
    are no steeper than 45° and the span over it leaves 1.8 m; cells joined to those beside within a step of
    0.45 m, those nearer than 0.35 m to an edge let go; the rest gathered into rectangles following the floor's
    height at their corners, joined along the edges they share. Searches are an A* over the rectangles, each
    entered at the middle of its edge, then the funnel through the edges crossed. Kept beside the level as a
    `.nav` file (`VXNV`, LZ4), read as the level opens (`LevelNav`), shipped with it. Agents with no world of
    blocks under them walk it (searches at once: a 279 m way 0.04 ms), by their Character Controller or along the
    mesh; `navigation.path` and scripts' `Navigation` find ways over it. The editor bakes it on a thread from a
    level's Inspector (**Bake Navigation**), the palette and `navigation.bake`; the Navigation gizmo draws its
    rectangles. Timings (test build): a level 200 m square with 144 blocks on it bakes in 2.4 s. Tests: a box gone
    round off its sides; a ramp joining two floors and one too steep not; a floor over a floor kept apart; a
    corner turned on its inside; the file read back the same; the timings; agents walking round a wall on a baked
    mesh by both ways of moving; a tool baking a level and finding a way over it, and the gizmo's picture.
    Manual: Levels of Models.
  - [x] **Nav Obstacles** (`voxear_engine::nav_obstacle`, Add Component ▸ Navigation ▸ Nav Obstacle: Size in
    the Obj's own space, Carve, Move Threshold, Still Time): a box agents go round though it was not there when
    the nav was made. Standing still for Still Time (at once when first seen) it carves; moved further than Move
    Threshold its cut is let go, and agents go round it as they go round each other (`avoid`), as they go round
    one that never carves. In a world of blocks a carved box makes the places under it Not Walkable to every
    search (`AreaBox`, reaching down by the walker's height). On a level's nav mesh the rectangles under it are
    cut (`NavMesh::cut`: the footprint widened by the walker's radius to whole cells and taken out, a rectangle
    less a rectangle being up to four, their floors and shared edges found again), from the mesh as baked each
    time, on a nav thread, and put in `LevelNav`'s place whole. A carving obstacle's colliders are left out of
    the bake. Agents whose ways cross a box carved or let go find theirs again; on a mesh, every agent once the
    cut mesh is in. C#: `NavObstacle` (`Obj.NavObstacle`, `AddNavObstacle`, `IsCarving`), through
    `ComponentKind::NavObstacle`. `navigation.status` counts obstacles and those carving; the gizmo draws each
    box. Playing in the editor takes the level's nav mesh into the game as baked, even before it is saved.
    Timings (test build, least of 10): 40 boxes cut out of a level 200 m square in 2.3 ms. Tests: a box cut
    out of a floor gone round as one baked in is, and taken away leaving the floor as baked; a box across a
    corridor shutting it, one over heads or on another floor not; the timing; an agent walking to a wall's gap
    in a world of blocks and on a mesh stopped short by a crate put in it, and let on once it goes; an obstacle
    carving only once still; one that never carves gone round; a tool's crate shutting a gap once the game runs;
    the C# API with no engine. Manual: Nav Obstacles.
  - [x] **Agent types** (`navigation::NavAgentType`): a Default type and four of the project's own in Project
    Settings ▸ Navigation (`agent_height`, `agent_1_name`, `agent_1_height`, `_radius`, `_step`, `_slope`,
    `_road_cost`, `_water_cost`, `_swim_cost`; 0 for the project's cost), in slots a Nav Agent picks by its **Agent
    Type** dropdown (`agent_type`, saved as its slot; C# `NavAgentType`, `NavAgent.AgentType`). A type's costs are
    its agents' searches'. Tests: a horse type keeping off a ford the Default type wades; the C# type with no
    engine. Manual: Agent Types.
  - [x] **A baked nav mesh for each agent type**: Bake Navigation bakes the Default type and each named one with its
    own sizes (`NavAgentType::bake_settings`) into one `.nav` (`VXNV` 3, `mesh::meshes_to_bytes`; a file of one
    mesh reads as the Default type's); `LevelNav` is the Default type's, `TypeNavs` the rest; an agent walks its
    type's (`navigation::level_nav_for`), Nav Obstacles cut each, play takes them all, and `navigation.bake` says
    what each was baked to. Tests: an ogre too wide for a doorway going round by a wider gap where the Default type
    walks through, both meshes read back from a file, and a crate cutting the ogre's; a tool baking an ogre type;
    meshes kept and read by their numbers.
  - [x] **Walkers wider than a block** (`Walker::width`, `blocks::fits`): a place fits one where every column of
    its footprint, the place its corner, has a floor within half a block with room over the highest; steps,
    jumps' landings and finding where to stand all ask it; wide walkers do not climb. An agent's width is from its
    own Radius (the wider of its controller's and its Nav Agent's) over the block size; its corners are its
    middle (`Walked::anchor`, `centre`). Worlds gather regions for a walker three blocks tall and two wide too,
    and two wide of four and five blocks tall in blocks under 0.7 m (`navigation::walkers_for`). Timings (test
    build): a world of 93 chunks built in 27 ms with the wide class, 20 ms without. Tests: a walker two wide by
    the wide gap, with its own regions and without, and fitting nowhere against a wall; an agent 0.8 m round its
    middle by the wide gap and one 0.35 m by the narrow, by both ways of moving.
  - [x] **Co-op, Portals and dimensions.** Agents move only where their Obj has authority; a player's script
    setting `Destination`, `SetDestination`, `Stop` or `Resume` on one the server moves sends `Message::NavGo`
    (`net::ask_nav`), which the server takes for an Obj no player owns or the player's own (`net::take_nav_asked`,
    applied before agents step). Every open Portal is a way (`portals::nav_portals`: from 0.5 m in front of its
    opening to 0.3 m through, and where that comes out): within a dimension a link of its own kind, in worlds of
    blocks and now on nav meshes, whose search takes links (`NavMesh::find_path_linked`, so Nav Links work on
    levels of models too); an agent reaching one walks into its opening and the Portal takes it through, as it
    takes Nav Agents of every way of moving. An agent sent into another dimension (`NavAgent::go_to_in`; C#
    `SetDestination(point, dimension)`, `DestinationDimension`; `nav_agent.set_destination` with `dimension`)
    walks to the Portal into it making the shortest way in a straight line, through, and on; one into no
    dimension a Portal leads to stands. One that walked into a Portal that did not take it finds its way again.
    The gizmo draws each Portal's way in. Tests: a mob sent from a player's machine reaching the server, and
    stopped; Portal pairs past a wall with no way round, in a world of blocks and on a mesh, by both ways of
    moving; an agent sent into a dungeon's caves through its Gate, by both; a mesh link taken only where shorter;
    the message read back as sent. Manual: Portals and Dimensions; Nav Agents (Playing over the network).
  - [x] **Portals two dimensions away, layers, and links between worlds.** An agent sent into a dimension goes
    through Portals one after another (the shortest chain in straight lines, from each Portal's far side to the
    next); a Portal's `passes` layers are heeded by searches and by the choice of Portal, for the agent's own
    `Layer`; a Nav Link or Portal with one end in each of two worlds of blocks of one dimension is taken as a hop
    from one world's search into the other's (`nav_agent::link_between`), the agent keeping the world it set off
    from until it lands. Tests: an agent through two Portals into a dimension two away; a Portal for one layer
    only; an agent over a plank from one field of blocks into another, by both ways of moving.
  - [x] **Worlds of blocks that touch**: each place on a world's rim (`BlockNav::rim`, a chunk's side with no
    chunk beyond) with a place a column across in another world of the dimension, a block up or down at most, is
    a way across (`nav_agent::seams`, found when an agent needs one and kept while neither world changes), taken
    as a hop as a Nav Link between worlds is. Test: an agent walking from one field into another a block higher,
    edge to edge, by both ways of moving.
  - [x] **Terrain in the bake, and climbing.** A heightmap terrain of a set size is baked with the level's colliders
    (`navigation::bake_grounds`, `mesh::bake_ground`): a span a column from its heights, solid below, walkable where
    no steeper than the slope, its holes left out, with no triangles made. Nav meshes no longer keep every cell:
    polygons are found by a grid of 8 m squares made as a mesh is read, so a `.nav` is polygons and edges alone
    (`VXNV` 2; 1 reads as well): a kilometre of terrain bakes in 2 s to 839 KB, where its cells came to 49 MB.
    Vines, ropes, chains and any block marked **Climbable** (`BlockDef::climbable`, the block Inspector) are
    climbed: a place of kind Climb where feet hold on to one with nothing under them, steps up and down its column
    (`climb_step`, in searches and regions, a block climbed costing two), none across in the air, and a climb
    given back as one Climb link from foot to top and one over the ledge, which agents cross as Nav Links.
    Agents' **Climbs** (default on; C# `NavAgent.Climbs`); Block Mobs do not climb. Tests: ground walked up a hill
    and not a cliff, round its holes and what stands on it; a kilometre of terrain baked, and kept small; an old
    `.nav` read; agents round a wall and up a terrain hill, by both ways of moving; a vine and a ladder climbed up
    a cliff and down, and not by what does not climb; an agent climbing a vine by both ways of moving.
  - [x] **Ways over endless Voxel Volumes** (`voxear_engine::voxel_nav`, through `voxel_ways`): a volume's voxels
    gathered into quarter-metre cells, solid where collision finds anything within a quarter of a metre, walked as
    a world of blocks one cell wide; cells made in columns 8 m a side round each agent and along each way asked for,
    on threads of their own, again where the volume changes. A column takes 75 ms on a volume's own hills and
    0.28 s on a generator's rolling hills; a 25 m way 0.3 ms. Swimming, Nav Links, areas, obstacles and caves as on
    blocks (tests: through an L of tunnel underground, over a ladder across a wall, out to sea from an island's shore).
    Tests: ways round a wall and round its other end once that is shut, round a pit, a mob walking round a
    wall on a generator's hills.
    Searches over voxel ground are done on navigation's threads, as many begun a step as **Searches a Step**
    allows, the agent walking its last way meanwhile (`VoxelWays::search`); a search waits half a second for the
    threads before the main thread takes it. Each was done on the main thread when asked for, and a shot that set
    a horde after the player asked for them all in one step: CubeGame's Zombie Ruins, the editor playing with
    zombies shot every 3 s, Nav Agents worst 48.5 → 0.72 ms, 99th in 100 19.3 → 0.18 ms, frames over 10 ms
    152 → 0 (`tools/cubegame-perf.py --shoot --watch "Nav Agents"`). Test: a flock of 24 sent at once has its
    ways found off the game's thread and gets there.
- Crowds: hundreds of characters near and thousands in the world, in stages (the research, measured limits and
  the plan: `docs/research/crowds.md`):
  - [x] **Box characters posed by their bones where they are drawn.** A skinned mesh whose every vertex is bound
    whole to one bone, as a box model's are (`Assets::is_rigid_skin`, `SkinVertex::is_rigid`), is not skinned:
    its bones' matrices are all it needs, and every pass that draws it moves each vertex by its bone as it reads
    it (`instanceVertex` and `instancePositionBefore` in `common.slang`; `GpuInstance::bones`, `bones_before`,
    `skin`; last frame's matrices for motion as `GpuBuffers::skin_matrices_before`). No posed vertices, no
    skinning pass, one mesh for every Obj drawing the model. The frame's bone matrices grow to fit (16K at
    first, up to 1M) where they stopped at 16,384, past which characters were drawn at rest. Setting up the
    frame's poses reads each mesh once for all its Objs. The Profiler's **Posed parts** and **Posed at rest**
    (`RenderStats::posed`; `profiler.frames` `posed`). Timings (RTX 3070 shared, least of 60 frames, 1920×1080,
    a new pose each frame for every one, test build): 1,000 box characters 1.2 ms GPU frame and 1.4 ms renderer
    CPU (were 1.6 and 4.1 ms); 5,000, 2.0–2.5 ms and 4.1 ms (past 1,638 were drawn at rest); 10,000, 3.8 and
    9.0 ms. Tests: a box model posed by its bones drawn as the same pose made on the CPU, with no posed vertices;
    the skinned bar and hidden-bone tests as they were.
  - [x] **Skinning held to a budget** (`voxear_render::skinning`). Posed vertices have a pool of their own,
    Project Settings ▸ Quality ▸ Characters ▸ Posed vertices (`[quality] posed_vertices`, 1M by default, 52 bytes
    each, three runs a part; 0 for none), so skinned characters no longer take block lighting's room. A part
    there is no room for is posed where it is drawn, by up to four bones a vertex (`GpuInstance::bones_weighted`,
    `instanceBoneMatrix` in `common.slang`), never drawn at rest. Every part is skinned in one dispatch, a thread
    group a 64 vertices from a table of jobs (`skinJobs`, `skinGroups`), where each was a dispatch of its own. A
    part no view's camera may see, nor see its shadow near (12 m round it), keeps the pose it was last skinned in
    and is not skinned again until one may; anything, while a Portal is about. Objs whose poses are the same
    `Arc` share one skinning and one run of posed vertices; Animators beyond a crowd's near tier, looping, with no
    root motion, play their clip at the nearest fifteenth of a second and share that pose with every other on the
    same clip of the same model (`animation::SHARED_POSE_RATE`; Animators now have crowd tiers too). Profiler:
    **Posed elsewise** (where drawn, unseen, shared). Timings (66-bone humanoid of about 8,500 vertices, a new pose
    each frame for every one, least of 60 frames, test build): 1,000 posed where drawn, 2.0 ms GPU frame and 4.9 ms
    renderer CPU; 1,000 compute-skinned until the pool ran out, 3.3 and 5.1 ms; 1,000 sharing 30 poses, 1.95 and
    1.7 ms (60 parts skinned). Tests: a weighed bar posed where drawn as it is skinned; three Objs on one pose
    skinned once; a bar far behind the camera not skinned again; far Animators on one clip sharing a pose.
  - [x] **Tiers** (`voxear_engine::crowds`, Project Settings ▸ Crowds, `[crowds]`): every Obj with a Nav Agent,
    Block Mob, Mob Motion or Motion Matcher is Near (40 m), Middle (150 m) or Far each frame by its distance to
    the game's camera, and on a server to every player's Obj. Middle agents plan their way every 2nd step and are
    posed every 2nd frame; far ones plan every 4th step, move every 2nd (each move the time of those missed) and
    are posed every 4th frame. Beyond Near a Motion Matcher searches three times less often and lets its feet
    follow its clips; one with root motion or an action is posed every frame. **Crowd Member** (Add Component ▸
    Navigation ▸ Crowd Member, `[obj.crowd_member]`): a tier of its own, or an Importance that scales the
    distances. Mob Motion poses on up to eight threads where there are 128 or more. Timings (test build, least
    of 60 steps, 2,000 agents crossing a square both ways): along the nav 5.2 ms all near, 3.8 ms all far; by
    Character Controller 12.8 and 7.8 ms. Tests: tiers by distance, by a Crowd Member and switched off; a crowd
    of twenty seen from far off arriving as soon as one seen near, both ways of moving; 2,000 far agents in less
    of the step; Mob Motion posed over threads as each alone. Manual: Navigation ▸ Crowds. From C#:
    `Obj.CrowdMember`, `AddCrowdMember` (`Tier`, `Importance`, `KeepAsRecord`, `TierNow`), `Crowds` (`Near`,
    `Middle`, `RecordsBeyond`, `Enabled`, `Counts`); a Crowd Member alone puts its Obj in a tier; the editor link's
    `crowds.get`. Not done: between a far character's poses the GPU does not yet blend.
  - [x] **Far crowds on baked clips** (`voxear_render::baked_clips`). An Obj with a **PlayedClip** (`clip`, `time`,
    `looping`) in place of a Pose is posed on the GPU from its clip's baked frames: the first time a clip plays on
    a model it is baked, 30 frames a second, each frame every skin's joints' matrices, into a buffer of their own
    (`GpuBuffers::baked_matrices`, up to 64 MB), and each pass reads them where it draws (`INSTANCE_BONES_BAKED`;
    last frame's for motion too). No pose on the CPU and no matrices sent each frame. Animators in a crowd's far
    tier, looping, with no root motion, nothing settling and nothing hanging from their Obj, play this way: only
    their time moves on; coming nearer, they are posed again. Profiler: **Posed elsewise** counts them. Timings
    (66-bone humanoid, each its own place in its clip, least of 60 frames, test build): 5,000 posed on the CPU,
    10.6 ms animating, 29.3 ms renderer CPU, 10.1 ms GPU frame; played baked, 0.4, 6.1 and 4.6 ms; 1,000 baked, 0.1,
    1.7 and 2.0 ms. Tests: a bar playing its clip baked drawn as the clip sampled on the CPU, at its end and half
    way; a far Animator playing on the GPU and not posed, one held and one near posed, and one come near posed
    again. A far Motion Matcher plays on the GPU too (`play_far`): its state's clip nearest how fast its Obj goes,
    its phase moved on by the ground covered so its feet keep pace, its standing clip when still; each clip kept
    as one `Arc` so it is baked once. Test: a far jogger playing Jog in step with the ground, then Stand. Not done:
    pictures for the furthest humanoids.
  - [x] **Crowd records** (`voxear_engine::crowd_records`). A Crowd Member with **Keep as Record** on, a root made from a
    prefab (`Spawned` or `PrefabInstance`) in the level's dimension, with authority, becomes a `CrowdRecord` beyond
    Project Settings ▸ Crowds ▸ **Records beyond** (`records_beyond`, 250 m, kept 60 m past the middle tier; 0 for
    never) from every viewpoint: its prefab, where it is from the level's real middle, its yaw, its destination and
    the corners of its way it has not passed, and its speed; its Obj is destroyed. Records walk on once a second
    along their way, then straight to their destination, with no ground needed; within Records beyond less 30 m
    they are made again from their prefab (`Game::keep_crowd_records`, 16 a frame each way), marked as a script's
    copy and sent on. A new level starts without them. Saves of the scene keep them (`SceneState`'s `crowds`;
    `CrowdRecords.Capture` and `Apply` in C#; the `crowd_records` call, API 95), small: each prefab once, then each
    record's place to a centimetre, its yaw in a byte, its destination and way each from the point before, about
    18 bytes a record. Timings (test build): 10,000 records 0.1 ms a frame, 0.2 ms on the frame they walk, saved in
    180 KB. Tests: a walker set off, kept as a record when the camera goes, walking on, made again where it was
    sent when the camera comes back, and its save put back; a record's walk round a corner; records' bytes round
    trip to a centimetre and refuse what is not theirs. Not done: shared direction fields for many going to one
    place; ambient life made from seeds; records walking the regions where their ground is made.
  - [x] **Networked crowds** (`net::replication`). Each player's snapshot is anchored at their place in the level to a
    metre (`anchor_at`, written once a snapshot); a root within about 327 m of it goes as 16 bits an axis from the
    anchor, to a centimetre, and a rotation that only turns about up as a 10-bit yaw, each with a bit saying so,
    for every networked Obj: about 9 bytes an update where it took 16. An Obj of a crowd (`Tracked::crowd`:
    a Nav Agent, Block Mob or Crowd Member) goes to each player by its distance from them (`CrowdRates`, from
    Project Settings ▸ Crowds): every tick within Near, 20 a second out to Middle, 5 beyond, what changed meanwhile
    waiting for its turn (`Viewer::sent`); and with no range of its own, only within Records beyond. Animation is
    never sent: each machine animates from movement. Tests: a character near the anchor in 66 bits, one far from it
    and one turned over as before; four characters at 10, 100, 200 and 400 m sent every tick, 20 a second, 5 a
    second and never; a thousand near a player, 123 updates a tick within the 1,100-byte snapshot (about 65 before).
    A Mob Motion's `Attack` and `Hurt` on a server reach every player's machine as the engine's own reliable events
    (`net::MOB_ACTS`, keys from `ENGINE_KEYS` up), each with its tick, and play there once that tick is shown (or a
    fifth of a second at most), never twice on a host. Test: two strikes and a flinch reach a player, played once
    their tick is shown. Records reach players and are drawn: each record has a number the same on every machine
    (saved too: `VXCR` 2, 1 still read); the server sends each player the records within Project Settings ▸ Crowds ▸
    **Draw records within** (`draw_records_within`, 600 m) of them as they join, whenever records are made or made
    Objs again (`CrowdRecords::version`, at most once a second) and every 5 s (`net::crowd_sync`,
    `Message::CrowdRecords`, the nearest that fit 64 KB); a player's machine walks them on and never makes or takes
    one. Every machine draws the records within that distance of its camera, up to 2,000, as ghosts
    (`crowd_records::RecordGhost`, `Game::draw_crowd_records`): the prefab's models under one Obj moved smoothly to
    its record, playing on the GPU their Animator's clip, or one named for walking or idling as the record walks or
    stands. Tests: a player sent the two records within 600 m, nearest first with the server's numbers, and after
    walking over, the far one in place of the first; a record drawn 400 m off and not 2 km off; on the GPU, a record
    400 m off drawn as its prefab's box-model player through the haze, and from 6 m, facing the camera with its right
    arm held up by its baked clip. Records put back from a save or sent by the server are the open level's, not
    cleared as another level's on their first frame. Not done: far crowds made from seeds.
- A living society: residents with daily routines (home, work, shop, tavern, bed) who keep their day while their
  ground is unloaded and are where they should be when a player comes back. Researched in
  [research/society.md](research/society.md): a resident's place is worked out from its schedule and the time, not
  simulated (9 ns a resident in a prototype). The society itself is built by the game in C#; the engine gives the
  hooks a game cannot make itself:
  - [x] Column events in C#: `Blocks.ColumnMade` and `Blocks.ColumnLetGo` for each 32-block column of a world
    without end, with those made behind a loading screen told in the first frame (`ground_streaming::UntoldColumns`,
    native API 97), `Blocks.IsMade(position, radius)` in the dimension scripts ask of, and
    `Navigation.IsReady(position)`. Test: a script in the Infinite World template hears the columns round it, the one
    it stands in among them, the ground made there and not 5 km off, the nav ready, and the columns let go once the
    camera leaves.
  - [x] Far figures: `FarFigures.Set` draws a game's own characters far off from an id, a prefab, a place, a yaw and
    a speed, as crowd records are drawn and among the same 2,000 nearest (`crowd_records::FarFigures`); set again,
    a figure walks on to its new place; one left out goes; forgotten when another level opens, never sent. Tests: a
    figure set 400 m off drawn there, set 8 m on walking there over frames, gone when left out and past 600 m; one
    set from C# drawn with its model.
  - [x] Generated towns' plans in C#: `Towns.Near(position, reach)` and `Towns.Nearest` give each town's structure,
    seed, middle and buildings (the middle first), each with its `Structure` (a new typed asset reference, picked
    in the Inspector), floor, size, rotation, front and the place outside its door, and `PointOf` for places
    inside, worked out from the generator with none of the ground made (`structure::towns_near`, `engine::towns`,
    `vox editor call towns.near`, native API 98). Points named on a structure's model are left to the game. Tests:
    a town's plan the same every time and matching the blocks its chunks build, its middle's and houses' floors
    and doors; from C#, the towns within 3 km of the Infinite World template's camera, a well in the middle and
    houses with doors.
  - [x] A game's own calls: a static C# method marked `[Call("name", About, When, Changes)]` is listed by
    `game.calls` with its arguments' kinds and made by its name or `game.call`, its arguments read and its answer
    written as saves do; while editing it runs on the edited level, a change one step to undo; `vox mcp` offers
    each as a tool and `--describe` lists them. Tests: a call listed with its arguments and made with a default
    left out, and refused without one (engine); in the editor, listed, made through `game.call` and by its name,
    an Obj moved as one step to undo, a call for play refused while editing.
- [x] **Orthographic cameras.** A Camera's Projection, perspective or orthographic, and its Size, half the height
  it sees: every ray parallel, things the same size however far. Every pass draws it right (depth to distance, the
  camera's rays, view vectors, fog, screen-space passes, light clusters, LODs by screen share, shadow cascades as
  boxes) through a handful of lens functions in the shaders. Inspector, C# (`Camera.Projection`, `Camera.Size`,
  `MakeOrthographic`), scene files, `field.set` and `vox mcp`; the Scene view's **Ortho** button and
  `scene_view.projection`, Frame fitting its size. Tests: lens maths, cascades as boxes, two cubes the same size at
  2 m and 12 m on the GPU.
- [x] **Drawing in pixels.** `[post.pixels]`: the scene drawn at a whole pixel size (or about a number of rows) and
  enlarged nearest, every pass at the small size, TAA off; snapping keeps an orthographic camera on its pixels' grid
  and moves the picture by the rest in whole screen pixels, so nothing crawls as it glides. Lighting window,
  C# (`post.Pixels.DrawAt`), `lighting.set`, and a shader pack's `[pixels]`. Tests: every 4×4 block one colour; a
  snapped glide the same picture moved, an unsnapped one crawling.
- [x] **A camera's full settings.** Field of view measured up and down or across; a physical camera (focal
  length, sensor, gate fit, lens shift); a far limit (culling and a second clip plane); a viewport and a priority, so
  cameras split the screen and draw in order; the layers it sees; a display or a picture of its own, shown on a mesh
  by a Camera Screen; a background of sky, one colour or nothing; its own post-processing on or off, anti-aliasing,
  HDR (light cut at white without) and occlusion culling; cameras stacked over another (a hands camera over the
  world, laid where it drew); an oblique clip plane and a custom projection. The game, `vox render` and the editor's
  Game view draw every camera (`Renderer::look_through_cameras`). Inspector rows, C# (`DrawOver`, `ShowOn`,
  `FocalLength` and the full properties), scene files, `field.set` and `vox mcp`. Tests: split screen, stacking,
  background, layers and far, clip plane, HDR off and a screen showing a camera on the GPU; lens and viewport maths,
  draw order, scene files, C# and the Inspector's rows. Not yet: opening a window on another display (a camera there
  draws where the game gives that display an output), and C# reading a picture as a texture.
- Camera Rig presets, the composable rig API, blends and shakes:
  - [x] **A Camera Rig for a group** (`voxear_engine::camera_rigs`), the first piece: a component on a camera that
    keeps its targets framed with a margin, zooming out as they spread and in as they gather between a nearest and a
    farthest size (an orthographic camera's Size, or a perspective one's distance), following past a dead zone with
    damping for both; Side View looks along +Z for a side-on game, otherwise it keeps the camera's turn. Shakes of an
    amount and a duration fade out, with a frequency and a turn, from C# (`rig.Shake`, `CameraRig.ShakeAll`) or when
    a target stops suddenly. Targets picked and dropped in the Inspector as Obj references; C# (`CameraRig`), scene
    files and prefabs, `field.set`, `camera_rig.shake` and `vox mcp`; the selected rig's frame, targets' box and dead
    zone drawn in the Scene view. Tests: framing, zoom limits, damping, dead zone, a turned and an orthographic
    camera, shakes and impacts, script values and scene files (engine); a scene's rig while playing and editing, and
    saved; picking targets and the gizmo (editor).
  - [ ] Presets, the composable rig API and blends between rigs.
- Timeline.

## M10 — 2D and networking (in progress)

- [x] Sprites and atlases, tilemaps with rule tiles, 2D lights, and the pixel-perfect camera.
  - Sprite sheets (`.sprites`): a picture cut by a grid or round islands of pixels into sprites with a rect, pivot
    and 9-slice borders, kept by number when cut again, and a normal map beside it. A **Sprite Renderer** draws a
    sprite or a whole picture: colour, flip, Simple, Sliced or Tiled, sorting layer and order, lit or not. Sprites
    and tiles are drawn in one batched pass after the world, with the orthographic camera and `[post.pixels]`.
  - Sprite atlases (`.spriteatlas`): a build packs the listed sheets into one picture, its padding filled from each
    sprite's edge, and leaves out pictures all of whose sprites were packed.
  - **Grid** and **Tilemap**: cells kept in 16 × 16 chunks and drawn a chunk at a time, saved as one short line of
    the scene (runs of cells, squeezed: a 24 × 14 level in about 150 bytes). Tiles (`.tile`) are plain, rule
    (eight neighbours each must, must not or either, turned and mirrored) or terrain. Terrains are drawn on the dual
    grid, from the four cells round each corner, with a 16-sprite set when a terrain has one and edges blended pixel
    by pixel along a ragged line otherwise, the higher priority over the lower.
  - A tile brush in the Scene view on the selected Tilemap: Paint, Erase, Box, Fill and Pick, Shift to erase, a stroke
    one step to undo. **Tilemap Collider 2D** feeds 2D physics boxes or outlines of the solid cells, made again as
    they are painted, on its Obj's layer.
  - **2D Light**: global, point, spot and freeform, shading lit sprites by their normal maps, with soft shadows from
    **Shadow Caster 2D**s. **Pixel Perfect Camera**: a whole number of screen pixels to an art pixel at any window,
    or drawn at the art's size and enlarged, snapped to its pixels.
  - **Sprite Animator**: a sprite and those after it in its sheet, or a picture's columns, played as a flipbook at
    an FPS and speed, Loop, Once or Ping-Pong, played, held, carried on or restarted. Frames are picked from a clock
    as the view gathers its quads, never written to the Objs, so thousands cost a lookup each; Random Start, a
    Ripple a metre along X and the level's wind keep a field from swaying in step. Tiles take the same
    `[animation]`, each cell from its own place, a terrain as one.
  - All of it in scenes, prefabs and their overrides, the Inspector (sheets, tiles and atlases too, sheets cut from
    it), undo, copy and paste, C# (`SpriteRenderer`, `SpriteAnimator`, `Tilemap.Set`/`Fill`/`Flood`, `Light2D`,
    `Sprite.In`), and `vox editor call` / `vox mcp` (`tilemap.paint`, `tilemap.get`, `sprite_sheet.slice`).
    `samples/Pixels` is a night-time ruin by a pond, a flickering torch and a meadow swaying in a wave, its art drawn
    by `tools/make_2d_sample.py`. Manual: 2D. Tests: `two_d` (a crate falling onto painted ground, the build's atlas,
    pictures of sprites and tiles and of the sample), the renderer's `sprites`, the 2D units, and the flipbook's.
- [x] The transport (`voxear_net`): encrypted, authenticated connections over UDP, joined with a connect token,
  with reliable and unreliable channels, and a simulator of bad networks.
- [x] Networked play as a server, a host or a client, in ticks: Objs shared with every player, RPCs, movement
  predicted and corrected, lag compensation, and shared authority.
- [x] Players in different dimensions at once: ground made round every player on the server, Objs sent by
  dimension, crossings decided and checked by the server, a dimension's edits sent as a player comes into it and
  the level's as they join (see Dimensions under M8).
- [x] Endless Voxel Volumes shared: players' changes made by the server, edits, deltas and falling pieces sent to
  every player, and everything to a player joining late (see Small voxels).
- [ ] Multi-instance play mode.

## M11 — Modding and platform services (in progress)

- **Platform API.** A provider interface with capability checks, an offline provider, and Steam: achievements,
  stats, leaderboards, cloud saves, rich presence, the overlay, Steam Input, lobbies and Steam Networking Sockets.
  - [x] **Lobbies on the local network** (2026-12-15, `voxear_platform`): lobbies made, found, joined by search or
    by an eight-letter code, with data for the lobby and each member, chat, closing and kicking, through one
    `Lobbies` interface a store's lobbies will answer too. On the local network a game asks on a multicast group
    and each owner answers; the owner's game holds the lobby as a small `voxear_net` server, so members join it over
    the same encrypted connections a game is played over. Games on one machine always find each other. Handed over
    to networked play: the owner starts the game, which hosts it, and everyone in the lobby, and anyone joining it
    later, joins it as a client. C#: `Lobby.Host()`, `Lobby.QuickJoin()`, `Lobby.JoinCode()` the easy way,
    `Lobbies.Create/Find/Join` with `LobbyOptions`, `LobbyQuery` and typed `LobbyKey<T>` data the full way;
    `vox run --lobby create|CODE` and the player's `--lobby`; `lobby.*` in `vox editor call` and `vox mcp`;
    `[platform]` in `voxear.toml`. Manual: Lobbies.
  - [x] **Steam lobbies** (2026-12-15, `voxear_platform::steam`): the developer's own Steamworks library, loaded
    at run time through the flat API with callbacks taken by hand, as for the store's language. `SteamLobbies`
    answers the same `Lobbies` calls: made, found through Steam's matchmaking (data filters, free places,
    distance), joined, left, lobby and member data, chat, kicks (a chat line the member obeys), closing, and the
    lobby passing on when its owner leaves. Invites: `Lobby.Invite()` opens the overlay; an invitation accepted
    while the game runs, or by Steam starting it with `+connect_lobby`, joins. The game's traffic goes over Steam's
    relay (`ISteamNetworkingMessages`) as a `voxear_net` transport, Steam IDs standing in as private IPv6
    addresses. `[platform] provider` auto/steam/local; the App ID (480 for now) written to `steam_appid.txt` for
    development runs; `vox new --steam-app-id`; `lobby.invite`. Not yet tried against Steam itself: that needs
    two Steam accounts.
  - [ ] Per-member connect tokens from the lobby's owner, so the server knows each player's account and strangers
    can't join; kicks and bans in the game.
  - [ ] A lobby screen in the 2.5D platformer sample.
- **Content mods.** Layered catalogs, overridable-asset rules, Definition patches and conflict detection.
- **Script mods.** The `[ModApi]` surface, the allowlist scan, per-mod load contexts, fault isolation and the
  watchdog.
- **Mod packaging.** `mod.toml` manifests, dependency and version resolution, load order, signing, and the consent
  prompt.
- **Distribution and tools.**
  - The built-in mod manager screen.
  - Steam Workshop as a mod source and publish target.
  - Multiplayer mod-set matching.
  - Mod SDK export and editor mod mode.
  - `vox mod` and `vox steam upload`.

## M12 — Ship it (in progress)

- `vox build` end to end, ~~native code players~~ (scripts compiled to native code, below), and Windows CI.
- ~~**Scripts compiled to native code:**~~ done (2026-12-04). A Release build compiles the game's scripts, its
  packages', `Voxear.Core` and the modules it uses ahead of time into one library of machine code,
  `Data/Managed/NativeScripts.so` (`.dll` on Windows), in place of .NET assemblies: no IL ships for a decompiler to
  read back as C#, and the player needs no .NET install. The player loads it and calls its one export,
  `voxear_initialize`, in place of starting .NET; `Voxear.Core` finds the scripts in it by name. The editor,
  `vox run` and Development builds keep assemblies, hot reload and debugging. The build profile's
  `[scripting] compile`, **Scripts** in the Build window, is `auto` (native where the machine has the C tools, else
  assemblies with a warning), `native` (fail without them) or `assemblies`; `vox build --scripts` changes it for one
  build, and the editor's `build_profile.get` and `build_profile.set` calls (and `vox mcp`) read and change any
  profile setting. The build report says how the scripts shipped. Nothing makes code at run time any more where a
  player runs: `Voxear.Analyzers` writes, as the scripts compile, the methods each `IComponent` struct is saved and
  added through, and names each generic type the scripts' fields hold (lists, sets, dictionaries, `Ref<T>`, and
  what an interface-typed field reads back as) so reflection can make and fill it; the game's assemblies, Core and
  the modules are kept whole for the engine's lookups by name; hot reload refuses in native code. Measured on a copy
  of Hello and of CubeGame: the scripts start in 7 ms against 60 to 75 ms, Hello's first level in 40 ms against
  115; CubeGame's main thread spends 5 to 8% less CPU over 3000 headless frames; Hello's frames cost the same; the
  Scripts stage takes 7 to 13 s more; `Managed/` grows from 1.0 to 8.6 MB for Hello and 1.2 to 9.5 MB for
  CubeGame, with no .NET (about 70 MB) to install. Linux uses clang or gcc; Windows needs Visual Studio's C++
  tools; a build compiles only for the machine it runs on. Tests: no file holding IL in a native build, a scene's
  component, saved collections and a save of the scene coming back the same, and both generators. Manual: Making a
  Build, What Goes into a Build. Not done: names of types and members still ship, as the engine's lookups need
  them; Windows built and checked on Windows; the launcher installing the compiler package for offline builds.
- **Builds, advanced:**
  - other-platform builds from prebuilt player modules installed by the launcher
  - the build report with size breakdowns, inclusion chains and diffs against the last build
  - a build queue, with several profiles building at once
  - pre- and post-stage hooks (`IBuildStep` or shell commands)
  - store upload straight from a profile (Steam first)
  - remote build agents for NativeAOT on other operating systems
- Crash reporter, GPU crash diagnostics, remote attach for every debug panel, and documentation.
- **A documentation pass** before 1.0, so the manual and the Code Reference are correct and clear:
  - every page checked against the engine as it is: each code sample compiled, and run where it can be, by a test;
    each setting, attribute, window and API it names checked to exist; each picture taken again from the editor
  - every topic laid out as Unity's and Unreal's docs are: what it is and when to use it, a worked example from
    scratch, then the reference, with the easy path first and the full control after
  - pages read by someone new to Voxear following them step by step, and rewritten where they get stuck
  - Docs Health in the editor holding the line after: pages older than the code they describe, samples that no
    longer build, and APIs with no page
- ~~**Editor RPC for `vox`, and the hook for AI tooling:**~~ done: a running editor answers calls from programs on the
  same computer (`voxear_engine::local_link`): loopback only, a secret in `.voxear/Editor` only its user reads,
  JSON-RPC 2.0 a line each. 52 calls (`voxear_editor::link::CALLS`): read the open level, Objs, components and
  fields as JSON; make, change, copy, move and delete Objs; add, remove and switch components; set any field the
  Inspector shows by its typed reference; undo, redo and `batch` as one step; select and frame; every command
  palette command by id; save, open levels and scenes; the Project panel's files; Play, Pause, Step, Stop and the
  played game's console; the Console's lines; a PNG of the Scene view, Game view or whole editor; script builds
  with their errors by file and line; settings; the manual's pages. Each change is a step on the editor's undo
  and a `[Tools]` line in the Console; **Let tools change the project** in Settings makes tools read only. Open
  scenes and `voxear.toml` written on disk are read again, unless edits wait. `vox editor call` (JSON out, exit
  codes, `--headless`, `--describe --json`), `vox editor serve` (a headless editor a windowed one takes over
  from), and `vox mcp`, every call a tool for an AI assistant, with captures sent as pictures. Tests: the link
  (order, a wrong secret, loopback and 0600, a second editor, a stale file), an editor driven over the socket
  (make an Obj, set a field, undo, redo, save, capture, the Console), a batch as one step, refusals, scenes
  changed on disk, every component's fields reached, `vox editor call` and `vox mcp` from outside. Manual: The
  Command Line, Driving the Editor from a Terminal. Then, from using it on a real project: blocks set and filled
  at points (`blocks.set`, `blocks.fill`, `blocks.get`) and a script's `[Command]` given the game's services on
  the edited level, so blocks go into an open Block World from outside; Block Worlds written on disk read again;
  every Inspector tab's fields reached; script Obj fields read back; Camera and every engine component a field
  can name offered; the engine's own behaviours (Block User, Item Pickup, Saved Transform) in Add Component; a
  Map's input action set from its menu; the Scene view turned (`view.set`) and a Block World framed by its
  chunks; a second editor taking the link once the first has closed. Not done: terrain and plant brushes, the
  generator graph and the Model window by call rather than by file; pointer and key input; events pushed to
  tools.

## Shader packs (done)

Programs that replace how a game is lit and finished, chosen by whoever plays, as look and texture packs are: a
pack's own full-screen passes over the engine's buffers first, then its lighting of block faces, leaves and water
with their sky light and block light, its sky and its own tonemap, and its shadows. The plan, the stages, what every
program reads, how it fits the frame graph, live reload, builds and costs: [SHADER_PACKS.md](SHADER_PACKS.md).

Done:
- **A pack's own passes over the frame** (stage 1). A `Name.shaderpack` folder: `pack.toml` with options (numbers,
  toggles, choices, each with a tooltip) and passes, and `.slang` programs that define `run`. Passes run at four
  points: after the opaque surfaces and sky are lit, after the fog, after TAA, and over the finished picture. Each
  reads what it lists (colour, depth, normals, motion, last frame's colour, the block light window, earlier passes'
  targets) and writes the colour or a target of its own at full, half or quarter size, kept from frame to frame where
  it asks. Packs come from the engine (`builtin:`), the project (a `ShaderPack` asset, shipped with its programs) and
  a player's `ShaderPacks` folder (`file:`); compiled on threads with `slangc`, kept by a hash.
  - **Evening**, built in: shafts of sun through leaves marched at half size, a golden haze towards the sun that the
    sky light round the camera fades in caves, and a warm grade. About 0.8 ms at 1440p on an RTX 3070 looking into
    the sun, the rays 0.5 ms of it (least of 60 frames).
  - **Editor:** a Shader pack menu on the Lighting page, a pack's Inspector page (worn, compiled or Slang's message,
    passes, options that change the picture at once), drawn again in a moment when a file is saved, and carried
    into play. Calls `shader_pack.list`, `shader_pack.wear`, `shader_pack.options`; `vox render --shader-pack` and
    `--shader-pack-option`.
  - **Tests:** a GPU picture for a pass at each point, targets at half size, kept targets, normals, last frame's
    colour, taking a pack off, compiling again and what a mistake says; Evening over a world of blocks; wearing from
    each place, live reload and options carried over; the editor's menu, page and calls.
- **Block faces, leaves and water lit by a pack's programs** (stage 2). `[surface] blocks` and `leaves`, each
  `float3 run(BlockSurface surface, BlockLighting light)`: the face (colour, normals, corner shade, sky light and block
  light, look, what it is) and the light it sees (sun, shadow, sky, the blocks' glow, occlusion, reflections, lamps,
  and the engine's own terms and colour). Compiled into the engine's block shader, swapped in while worn. Evening's
  `faces.slang`: warm sun, cool shade, warm torchlight, leaves glowing against a low sun. `[surface] water`,
  `float3 run(WaterSurface surface, WaterLighting light)`, for the sea, Pools, Streams and block water, with the
  engine's colour with and without its foam; Evening's `water.slang` lays a golden path of sun on it.
- **Its own tonemap and sky** (stage 3). A fifth point, `tonemap`, in the composite's place: a pass there is given
  the light before exposure and the glow (`bloom`), the exposure and an HDR display's peak, and the engine's curves to
  call, and draws the picture as shown in place of the engine's grade, tonemap, vignette and look shader.
  `[surface] sky`, `float3 run(SkySurface surface, SkyLighting light)`, compiled into the sky shader: the engine's
  sky by its parts (sky, disc, stars, clouds, far weather) and `skyLayered` to lay clouds over a sky of its own.
  Evening tonemaps for itself (a choice of curve, glow, vignette) and turns a low sun's sky and clouds gold.
- **The sun's shadows set and read by a pack** (stage 4, first part). `[shadows]`: the sun's width, how far the
  cascades reach, the shade's tint, virtual maps or cascades. A `filter`, `float run(ShadowSurface surface,
  ShadowLighting light)`, compiled into every module that lights things in the sun: given the engine's soft and hard
  shadow and the clouds', and `sunShadowMap`, `shadowLit` and `shadowCaster` to read the map itself. Evening pales
  long shadows by how far above what casts them is.
- **Coloured light through leaves and glass** (stage 4, second part). `[shadows] leaves = true`: block leaves draw
  their colour into the glass shadow atlas, the filter is given what glass and leaves let through, and the sun it
  lets through leaves is tinted their colour. Evening lets a little green-gold light through crowns.
- **The cascades' layout set by a pack** (stage 4, last part): `[shadows] cascades` (1 to 4) and `split`. A pack's own
  warped map was tried: the warp bends merged block faces, so it was left out.
- **Players' packs** (stage 5). C# `ShaderPacks` and `ShaderPack`; `ShaderPackScreen`, a ready-made menu of packs and
  the worn one's options; the choice and options kept beside the saves and worn again at start; compiled programs
  kept on disk by a hash that is the same on any machine; a game's packs compiled when it is built.
- **Vivid**, a second built-in pack: bright, rich colour, a deeper blue sky, vibrance that lifts the dullest colours
  most, warm sunlit colours and dark corners, by its own tonemap and a sky program.
- **Radiant**, a third built-in pack: a low golden sun in a wide glow, pink clouds and warm haze, foliage glowing
  against the sun, cool shade and long soft shadows; caves darker the further from the sky, sunbeams through the air
  where the sun reaches in between blocks, marched through the light kept for the blocks round the camera, sunlit
  patches and pools where it lands, and torchlight that falls off quickly and is brightest on what faces the torch.
- **Models lit by a pack's program.** `[surface] models`, `float3 run(ModelSurface surface, ModelLighting light)`, in
  every shader that draws models, given the engine's light whole and by its terms; Evening warms them and lays a rim
  of light round what stands against a low sun.
- **What each pixel's surface is, and packs' own includes in a built game.** `reads = ["surface_id"]`: the depth
  passes write each pixel's surface id beside its normal (a model's material, a block face's look and what it is, a
  terrain's), only while a worn pack reads them, the depth pipelines made again with the target. A built game reads
  the files a pack's programs include of its own, as deep as they go.
- **The sun's shadow in a pass.** `reads = ["shadow"]` gives a pass `sunVisibility(position, reach)`, how much of the
  sun reaches any point, and `sunShadowsReach`; Radiant's sunbeams now come through tree crowns and past models and
  characters, in worlds with no block light too.
- **Wind-bent models in a pack's program.** `MODEL_PLANT`, `bend` and a `through` shadow looked up towards the sun on
  `ModelSurface`; Radiant lights grass made of boxes through as it does foliage.
- **Pixel**, a fourth built-in pack, and what it needed: the scene drawn in big square pixels (`[pixels]`, its size a
  player's option), sun, sky and lamp light stepped into flat bands of their colour over a shade colour, the sky
  stepped too, and one-pixel outlines from depth and normals. Packs' options may now be colours (`kind = "color"`).
    (5); models' programs; reflections still see the engine's sky; pictures of a pack's own (noise, a grade's table).

## Small voxels (in progress: stages 1, 2, 4 and 5 built, stage 3 mostly, stages 6 and 7 begun)

Worlds whose voxels are a few centimetres across: grass, flowers, crowns, ground and buildings of small cubes to the
horizon, editable a voxel at a time. Research, measurements and the plan:
[research/small-voxels.md](research/small-voxels.md).

- **Researched (2026-11-24).**
  - **Meshing is out.** Meshing at 1/16 m would be 372M quads for a 256 m scene.
  - **Tracing works.** A prototype traces sparse bricks of 1/16 m voxels in a compute pass
    (`voxear_rhi` example `small_voxels`). A 256 m meadow and forest takes 3.0 ms at 1080p for the picture,
    4.6 ms with traced shadows and occlusion, and 343 MB.
  - **Faster ways, measured against each other.**
    - Making the world on the GPU is 11–16× faster than on 24 CPU cores: 225 ms against 3.6 s for 256 m, the same
      world.
    - A coarse first pass takes 5–45% off drawing.
    - Drawing bricks as boxes was no faster.
- **The plan is a world of small voxels throughout, with no blocks under it.** Stages:
  1. a voxel pass and Voxel Volumes;
  2. a Voxel World made on the GPU by generator graphs;
  3. plants and trees of small voxels;
  4. editing a voxel at a time, saved and sent over the network;
  5. distance in rings;
  6. lighting at voxel scale;
  7. physics, navigation and debris at voxel scale.

  Drawing today's Block Worlds as small-voxel patterns stays an option.
- **Stage 1 built (2026-11-24): Voxel Volumes.**
  - What it is: a component holding a box of small voxels with its own ground (grass, flowers) and box models
    stamped in, made on a thread of its own.
  - How it is drawn: by three passes, coarse rays, depth and opaque. It is lit as the frame's other surfaces are,
    and its voxels' own shadow is traced.
  - Where it lives: kept with scenes, in the Inspector and the create menu, reachable by `vox editor call`. The
    manual page is Terrain ▸ Voxel Volumes.
  - Measured: an 80 × 120 m meadow at 1/16 m with sixty trees costs 2 ms depth and 3.8 ms lit at 1080p, and is made
    in 1.6 s.
  - Not yet: shadows onto meshes, turning with the Obj, stamps in the Inspector, C#.
- **Stage 2 built (2026-11-24): endless ground made on the GPU.**
  - A Voxel Volume with Endless on has ground without end. It is made on the GPU round the camera, as far as its
    Reach, in a wrapping window of 4 m columns, 16 a frame, the nearest first.
  - The ground is the Voxel Volume's own, to the voxel.
  - Measured at reach 64 m: 100 MB, made in 0.8 s; flying at 10 m/s, 0.8 ms on one frame in eight.
- **Stage 2, generator graphs on the GPU (2026-11-25).**
  - An endless Voxel Volume takes its ground from a project's world generator: **Generator** in the Inspector (a
    pick of `.worldgen` assets), `generator` in the scene, set by `vox editor call field.set`, with its Floor and
    Offset in the generator's world.
  - The graph's compiled steps become words a generic shader runs a voxel column at a time
    (`generate/gpu.rs`, `shaders/generator.slang`). Noise, Math, Curve, Warp, Gullies, Clamp, Blend, Terrace, Height
    Mask, Cells, Falloff, Landmass and Climate run there: the five flat starters and plain landmasses.
  - Each column's ground is laid as a world of blocks with no biomes lays it: grass where it grows, rock on steep
    ground, sand by the sea and in hot dry places, snow below freezing, each patterned.
  - Its heights are the CPU's to a millimetre at 98–100% of places (a test of six generators).
  - A ray starting on the corner of two sectors no longer loses a quarter of the view.
  - Measured at reach 64 m: the window made in 0.52 s; flying at 10 m/s, 0.083 ms a column against 0.045 ms for
    the volume's own ground.
- **Stage 2, overhangs and caves on the GPU (2026-11-25).**
  - A generator's Volume runs a voxel at a time: its columns' program with the height, its cells' program in the
    bricks pass, each brick keeping only solid voxels with open air beside them. Solid, Combine, Noise 3D, Overhangs,
    Tunnels and Chambers run there; a Cave Network's halls are left out.
  - Grass and flowers follow the surface the overhangs moved; cave walls are rock.
  - Its numbers are the CPU's: 27,647 of 27,648 cells on the same side of the ground.
  - Measured: 1.65 ms a column, two a frame, 204 MB at reach 64 m; bricks of rock and air are still asked about.
  - Not yet: rivers, water and Cave Network halls on the GPU; Plateaus, Peaks, Spires and the other tall nodes;
    stamps and trees in endless ground; coarser rings.
- **Stage 2, caves made faster (2026-11-25).**
  - A coarse pass drops the bricks a Volume leaves solid rock or open air at their corners before the bricks pass:
    270 bricks a column are worked out of 1,900. The surface search strides by how far the Volume says the ground is.
  - A cave column has room for 1,024 bricks, a third more, in less memory; the fullest kept 775 and lost some before.
  - Measured: 0.50 ms a column against 1.68, four a frame, 164 MB; the window made in 2.6 s against 5.6.
  - Changing an endless volume's generator or ground in the Inspector keeps its buffers: a drag no longer makes
    200 MB of them a frame.
  - Next: each graph compiled into a shader of its own, as the columns pass is now most of the cost.
- **Stage 3 begun (2026-11-25): trees in endless ground.**
  - An endless Voxel Volume grows trees of the project's `.voxplant` plants where its ground grows grass: **Trees**
    rows in the Inspector (a plant and how many a hectare), `[[obj.voxel_volume.trees]]` in the scene, set by
    `vox editor call field.set`.
  - Each kind is grown from four seeds on the CPU into a grid of bytes; the GPU places trees by hash, one in each
    5 m cell at most, turned four ways, and fills their voxels: round logs, leaves rounded into clumps of loose cubes.
  - Measured with 100 oaks and pines a hectare at reach 64 m: 0.33 ms a column, eight a frame, 426 MB, drawing
    +2.4 ms at 1080p.
  - Not yet: levels of detail for far crowns, swaying, felling, bushes and ground cover. (A tree's bricks shared
    between trees of one plant: done, below.)
- **Room shared by the columns (2026-11-25).** An endless volume keeps its bricks and materials in pages of one
  shared room, sized by what a column keeps on average, made again larger where it runs short. A wood of 100 trees a
  hectare at reach 64 m takes 185 MB against 426, caves 64 MB against 164; the pictures are the same to the pixel.
  Next: wind, the ray moved by it in leaves and grass (research/small-voxels.md).
- **Trees sharing their plants' bricks (2026-11-25).** Each plant's voxels are made once on the CPU, in four turns,
  and kept at the start of the shared room; each tree stands with its plant's box on the bricks' grid, so a brick
  that is one tree's alone is named by a word in its column, and only bricks where trees cross or stand in the grass
  are kept whole. A wood of 100 trees a hectare at reach 64 m takes 120 MB against 185, a column 0.26 to 0.35 ms to
  make against 0.44; drawing it 0.5 ms more, volumes without trees as before. Walking each tree through its own plant
  was tried first and drew a wood at half the speed.
- **Far crowns (2026-11-25).** Where the walk stops at 2×2×2 groups, leaves stay loose cubes in their own shades:
  a plant's bricks and a column's bricks mostly of leaves keep three in five of their sparse groups, by hash, and a
  group takes a voxel's colour, not the brick's average. Nearer an all-voxels picture, at the same cost. Going to
  groups sooner for leaves saved up to 3.6 ms a frame but made crowns 20 to 40 m off into lumps; left for the rings of
  stage 5.
- **Wind (2026-11-25).** An endless volume's leaves and grass move in the level's wind: a brick of leaves with no
  wood sways whole, a brick of grass with no ground leans from its foot, by the wind and its gusts, as block leaves
  sway. The walk walks such a brick whole with the ray moved back by its sway, so shadows move with it; a breeze
  changes 20,000 pixels of the trees' view in a fifth of a second, still air 217. The passes got faster, as a
  swaying brick is looked up once and not at each voxel: a wood's depth and lit voxels 4.0 + 3.7 ms against
  5.2 + 6.3. Blades in the brick with their soil keep still. Walking every brick whole was tried and left out: the depth pass
  got faster but its shadows' levels went out of step, and kept in step the lit pass got slower.
- **Stage 4 begun (2026-11-25): carving and filling.** An endless Voxel Volume keeps what was changed in it as balls
  carved out or filled with a ground (dirt, grass, rock, sand, snow, gravel), in order, and its columns are made on
  the GPU with them: pits open walls of the layers under the grass, fills in their ground's shades, a later edit over
  an earlier. `Voxels.Carve` and `Voxels.Fill` in C#, `voxels.carve` and `voxels.fill` in `vox editor call` (one
  step to undo each), saved with the scene as `[[obj.voxel_volume.edits]]`.
- **Voxel rays and a brush (2026-11-25).** `Voxels.Raycast` in C# and `voxels.raycast` in `vox editor call` find
  where a ray meets an endless volume's ground, worked out on the CPU as the GPU makes it, edits and all: 0.09 ms
  down the hills, 0.46 ms into mountains with caves. A brush in the Scene view carves or fills balls where the
  pointer meets the ground of a selected volume (its Inspector's Brush, Brush Size and Brush Ground), Shift for the
  other, one step to undo a stroke.
- **Voxel Prints (2026-11-25).** A model (`.gltf`, `.glb`, `.fbx`, `.boxmodel`) made into a `.voxprint`: each
  triangle fills the voxels its box test finds it in, coloured from its picture where it is nearest each voxel's
  middle; the inside filled (Solid, Sealed for open scans, or Shell), each voxel the colour of the skin nearest it;
  every colour the nearest of up to 64. Its file is a byte a brick where empty or of one colour, the rest bits and
  bytes, packed with zstd: scanned trench pieces of 100 MB files print at 16 voxels a metre in about 5 s each into
  files of 0.6–1.8 KB. A print is an edit like a ball, kept in order with them and saved with the scene; the GPU's
  bricks pass looks each voxel up in the print, turned any way, so a ball carved later finds it solid inside, and
  the CPU's ray meets it too. Making the window's columns with ten prints in view takes the 0.3 s it took without,
  and drawing costs what it did on master to the hundredth of a millisecond. Made with **Make Voxel Print** on a
  model, its Inspector's **Make Again**, `voxel_prints.make`; printed with the brush's Print mode, `Voxels.Print` in
  C# and `voxels.print`. Since (2026-11-26): made on a thread of their own while the editor goes on (and from
  `voxel_prints.make` with `"background": true`); no grass, flowers or trees grow where a print stands, by a
  footprint a bit a column of the print, nor trees whose foot a ball carved out; a print turned off the quarter
  turns, or finer than the volume, is looked at a quarter voxel toward each corner as well, so a wall a voxel thick
  stays whole. Changed voxels are saved in region files and shared over the network, both below.
- **A world of blocks' ground on the GPU (2026-11-26).** An endless volume's **Generator** can be a generated world
  of blocks: its ground generator as its chunks are made by it, its biomes' land and painted Land, Height and Biome
  maps included, the maps beside the program (9 MB for the Realm's 51 km). Peaks, Plateaus (its canyons and ramps),
  Smooth, World Edge and Painted Map now run on the GPU, each the CPU's to within millimetres (a plateau's stair
  tread 4 cm). Its ground is its biomes': the one painted, else the nearest by climate, borders ragged as the
  world's, each laying its own top, under, deep, steep and shore blocks in their blocks' colours, grass in its top
  block's colour where that is green; the GPU picks the CPU's biome at 8192 places of 8192, and collision places
  trees by the same. Since (2026-11-26): ground tens of kilometres from the volume's Obj is drawn as near it, each
  pixel's ray worked out from the camera's own place, not from two places of the world a few centimetres apart.
  Since: volumes up to 1,024 m tall (below).
- **Islands, fins, roofs and chasms on the GPU (2026-11-28).** A generator's Raised Land, Fins, Roof and Chasms
  run on the GPU, so a Volume holding any of them is drawn whole in an endless volume: islands and fins are found on
  the CPU a region or cell at a time as spires are, and shaped on the GPU as the CPU shapes them (48,000 of 48,000
  cells on the same side for each). A Volume may carry 24 numbers and 12 spans up a column, not 12 and 4: the
  Realm's carries 9 and 4, and 11 to 15 with one of these added. Collision, rays and navigation meet the rock
  drawn; a roof's edge on a chasm's wall may differ by a voxel column (1 voxel in 200). On the Realm, the window is
  made in as long as without them, and the frame costs 0.4–3.4 ms more where they fill the view.
- **The Realm's spires, bridges and rock (2026-11-27).** A generator's Spires and Arches run on the GPU: each node
  finds its spires and bridges on the CPU a cell at a time (72 m and 166 m in the Realm, 0.04 and 0.5 ms each),
  the renderer keeps them in a table round each ring's window, and the GPU shapes them from it as the CPU does
  (12,720 of 12,720 cells on the same side). Collision and rays reach up to their tops. Biomes' rock layers are laid
  as a world of blocks lays them, spires and cave walls in their biome's bands (400 of 400 voxels in the CPU's
  band). The Realm's whole Volume now runs on the GPU: its program is ordered depth first with numbers worked out
  where read (28 slots of 48), a Volume may carry 12 numbers, and a tall volume makes caves only in each column's
  band (a device lost before). Endless volumes are made round the camera looked through, not the first. The
  Realm's rivers were already cut in, and ground 64 km from the Obj is drawn as near it. Cost: frame 9.8 → 14.4 ms,
  a column about 5 ms of GPU time, the window 10 → 110 s. Since (2026-11-27): the overhangs' steepness is worked
  out four columns apart and read between, on the GPU and for collision alike, as a world of blocks does; a Volume
  is made sixteen columns a pass while loading (0.28 ms a column), so the Realm's window comes in 29–33 s, not
  100–110; the generator's program runs from one place in each pass, 260 MB less of the GPU for the compiled
  passes. The same picture, crop for crop. The frame's rise is the spires and their shadows in view: 1.2 ms of
  voxel passes, 11.7 → 12.5–13.6 ms measured side by side. Since (later): every number and place a step reads is
  named where it is read (the Volume's 35 steps a voxel are 8), every ring's passes go in one submission a stage at
  a time, a look pass keeps the bricks with voxels to work out, rings leave their caves out and make nothing under
  the ring inside them, and loading makes 32 columns a round: the window in 11.3–13.7 s, the frame as it was. Since
  (2026-11-28): rings work their ground out every second column and read between, their spires and bridges still
  at every column: the window in 10.2–11.9 s.
- **Rivers, lakes and the sea (2026-11-26).** A generator's rivers, found on the CPU, are laid into an endless
  volume's GPU-made ground: the CPU works out the rivers' cut, water and falls at points half a metre apart for each
  column on threads of its own (0.7 ms a column), and the GPU adds the cut, read between the points, to its height.
  Beds are gravel and sand; the water is drawn as a world of blocks' water is, flowing downstream, foaming at the bank,
  waterfalls pouring down their faces; `Voxels.Raycast` and edits meet the cut bed. Voxel ground is in the sea floor
  map, so waves calm over voxel shallows and foam on the shore. A column takes 0.104 ms with rivers as without.
  Since (2026-11-26): an endless volume with a generator has its sea, an Ocean at the generator's sea level where
  the level has none (`ocean::seas`; **Sea** in the Inspector, `Voxels.Sea`, field `sea`), an Ocean on the volume's
  Obj setting its look; and the game's water reads the rivers' and lakes' points, so crates and boats float and
  drift down a river's current, characters wade and swim in it (`Voxels.WaterAt` in C#, `voxels.water_at`).
  Not yet: water filling a pit carved beside a river; the sea calming what floats over voxel shallows beyond the
  collision chunks round it; the sea stops nowhere inland, so a cave dug below its level is wet (research/small-voxels.md).
- **Waterfalls that fall (2026-11-26).** A voxel river's waterfall leaves its lip and curves down the cliff into its
  pool, as thrown water falls, in two swaying sheets with ragged sides, the front one torn into strands lower down;
  pale, lit through by the sun behind; its pool churned white over 3 m. Before, it was a flat wall standing out from
  the cliff.
- **Water of voxels (2026-11-26).** A volume's **Water** set to **Voxels** (Inspector, `water = "voxels"`,
  `Voxels.WaterLook`, `field.set`) makes its rivers and lakes of voxels as small as the ground's. Each is shaded by how
  deep the water is, its steps lit as its top, ripples drifting over it. Its waterfalls are voxels thrown over their
  lips, falling as thrown water falls, whiter the faster they go, splashing off a churned pool. A whole frame costs
  less than with smooth water: 8.6 ms over a river against 10.5. A first try that walked through the water to the bed
  cost 4.4 ms more and striped sloping rivers. Voxels is the look a volume comes with; Smooth is the other.
- **Water placed by hand (2026-11-28).** Water is a fill (`VoxelMaterial.Water`, `"material": "water"`, Water in
  the brush's ground) kept as voxels set one at a time, so it is saved in region files and sent over the network
  with the other voxels set. It fills only what is open, never ground already there: it falls to what holds it and
  fills the hollow there a layer at a time, a shape's water up to the shape's top, a voxel's (Place, the brush's
  Build) to the hollow's rim; on open ground it runs away. A pit or trench dug beside a river, a lake or a pond fills
  from it to its level; a carve takes water away. It is drawn as the rivers' water is, voxels or smooth, and floats
  and swims things as they do; collision and rays pass through it. The level is worked out as the edit is made:
  flowing water while the game plays is written up in the small voxels research, not built.
- **Stage 7 begun (2026-11-26): collision.** Characters and bodies stand on an endless volume's ground, its prints and
  its fills, bump into its trees' logs, walk through leaves and grass, and fall into what is carved under them. The
  CPU places the trees as the GPU does (`voxel_volume/solid.rs`), so `Voxels.Raycast` meets logs and leaves too. A
  Voxel Collider's solid voxels are made into meshes of their faces in 2 m chunks, only round characters and
  Rigidbodies and where they will be in half a second, nearest first on workers of their own; a change makes again
  only the chunks it reaches. Walking at 6 m/s through a wood on a generator's hills costs about 0.2 ms a step.
  Not yet: volumes of a set size, navigation.
- **What grows where, and mobs (2026-11-26).** An endless Voxel Volume grows crops and ground cover of its own
  voxels on the ground it is told (meadow grass, wheat, barley, flax and cabbages, in rows on ploughed earth), keeps
  each kind of tree, crop and mob within or out of World Areas by their Area Tags, as structures in a world of blocks
  do, and spawns mobs from prefabs on its ground round the player. Block Mobs walk a volume's ground straight to
  where they are sent and wander it. Inspector rows, `vox editor call field.set`, and the scene's `cover`, `mobs`,
  `within` and `never_within`. The CPU keeps trees to the areas as the GPU does. Making a column costs what it did.
  Not yet: painted areas, harvesting.

- **Edits for building (2026-11-26).** Endless volumes' edits are typed shapes, kept in order: balls; boxes turned
  any way (a slab is one half a metre tall); banks, boxes whose top slopes; areas, outlines of points across the
  ground from one height to another; and covers, the ground's own top within an outline as deep as they say,
  wherever it is. Each fills with a ground or a paving (cobbles, flagstones, bricks, planks, ashlar), laid in a
  pattern of its own on the world's grid with joints and three shades, or carves out; and clears the air over its
  top as far as it says. One edit paves a whole street. Fills and prints can be tinted, their colours shaded from
  the tint as from their own average. Prints can be fitted to the ground: cleared inside down to their foot, on a
  footing that reaches down to the ground in the columns they stand over. A column takes 4,096 edits, a brick 256.
  The GPU works each out a voxel at a time (`editHeld`) and the CPU the same way (`VoxelEdit::held`): a probe that
  reads an endless volume's voxels back from the GPU finds them the CPU's to the voxel. `Voxels.Box`, `CarveBox`,
  `Slab`, `Ramp`, `Area`, `CarveArea`, `Cover` and `Print(…, fit, footing, tint)` in C#; `voxels.box`,
  `voxels.ramp`, `voxels.area`, `voxels.cover` in `vox editor call`; the brush's Box, Area and Cover modes, its
  Height, Clear, Snap and Tint, and Fit and Footing for prints. Every shape is worked out in whole numbers
  (sixteenths of a voxel, turns in 4096ths), the same on both, after a first try in floats left two voxels in
  131,328 at a turned box's edge differing.
- **Digging and building a voxel at a time, saved in region files (2026-11-26).** Voxels dug out or placed in a
  ground or paving (tinted or not) are kept brick by brick over everything the edits make, an edit a brick on the GPU
  after all the others, and found the same on the CPU for collision, rays and trees. `Voxels.Dig`, `Voxels.Place`,
  `Voxels.Restore` in C#, `voxels.dig`, `voxels.place`, `voxels.restore` in `vox editor call`, the brush's Dig and
  Build. Saved with the scene in region files beside it, 64 m a side, a bit a voxel and a byte a voxel set, packed
  with zstd: a 320-voxel tunnel over two regions is under 2 KB; a save writes only the regions that changed.
- **Colours for a city (2026-11-26).** A volume holds 4,224 colours: 128 shared by every brick and 32 banks of 128,
  each brick keeping the bank most of its voxels are in. A print's colours in each tint, and a tinted fill's, go
  together into one bank, so sixty kinds of building of thirty colours each keep every colour; a print takes up to
  128.
- **Stage 5 built (2026-11-26): distance in rings.** An endless Voxel Volume's **Distance** (`distance` in the scene
  and `field.set`) carries its ground on past its reach in rings, each an endless volume of its own with voxels
  twice the size and twice the reach of the ring inside it (1/8, 1/4, 1/2 m, then 1 m as far as the distance), made
  on the GPU by the same generator, grass, trees and edits. Each ring draws inside a square round the camera that
  moves on with it, and the next walks from that square's edge, so nothing pops where they meet: a 10 cm move over a
  sector's edge changes 5% more pixels than one within a sector, against 30% with edges a sector at a time. Each
  voxel's shade goes by its place in the world, so a window moving no longer changes it. Trees in rings stand where
  the finest ring has them, off the ring's coarse bricks, and far crowns stay loose cubes. A ring makes nothing the
  ring inside it has made, and fewer columns a frame; rivers' beds are cut in every ring, and water of voxels fills
  them. Measured with 100 trees a hectare at reach 64 m, 1080p: 122 MB and 4.7 ms for today's view, 500 MB and 12.7
  ms to 1 km, 618 MB and 12.9 ms to 2 km; without trees 433 MB to 2 km. The lit pass keeps a plain walk of its own,
  as carrying the rings' edges made it 0.5–1.3 ms slower for every volume.
- **Rings seamless and tens of kilometres long (2026-11-28).** Where two rings meet, each pixel takes the one or
  the other across a band a column of the coarser ring wide, more of them the coarser further out, and the
  anti-aliasing blends them: no line. A
  ring's ground lies at the nearest of its voxels to the finest ring's (it stood half a voxel over it); its blades
  are rounded up or down by chance, so a meadow thins out ring by ring; in the bands, screen-space occlusion and
  contact shadows are left out and a shadow ray skips the finer ring's grass over the same ground. Rings go on past a metre in voxels of 2, 4, 8 m
  and on (`VoxelVolume::larger`), each about a pixel where it begins; trees are left out past a metre. **Distance**
  is 3 km unless set; **Ring Size** (1–4) makes each ring reach further. Rings of 4 m voxels and larger are made in
  play, not while a level loads. A walk's footprint now grows by a share of the pixel's own each step, so near
  voxels reached after many steps stay whole. Measured (RTX 3070, 1080p, least of 60 frames): flat grass to 3 km
  1,859 MB and 5.3/12.2 ms (2 km before: 1,781 MB, 4.2/11.3 ms), to 24 km 2,119 MB and 8.1 ms; the Realm to 3 km
  3,214 MB, made in 15.5 s, 7.8/13.2 ms (2 km before: 3,069 MB, 14.5 s, 8.5/13.2 ms), to 24 km 3,864 MB and
  12.4 ms. Next: trees in rings past a metre; far rings kept on disk.
- **No ring a player can pick out (2026-11-29).** Measured from a player's eye, 1.7 m over Greywater Basin: the first
  ring began at the Reach, 64 m, where its 1/8 m voxels were 1.8 pixels, and the full detail drew 2×2 groups from
  2 pixels. Now the full detail reaches at least as far as the first ring's voxels are 3/4 of a pixel at 1080p
  (156 m at 16 voxels a metre, whatever the Reach), every ring begins at 3/4 of a pixel, and groups are drawn only
  under 3/4 of a pixel (`LOD_SCALE` 2 → 0.75; leaves, a loose shell over a hollow crown, keep their groups from
  two pixels, or crowns are seen into, dark). Screen-space occlusion fades as voxels shrink to a
  pixel, so sub-pixel rings, whose depths read as creases, are no darker than the rest. Basin, 1080p, least of 60
  frames: 2,074 → 2,923 MB, ground made 0.9 → 2.6–3.4 s, 10.6–12.1 ms from four eye cameras (master 12.3–14.8 ms,
  measured earlier on a busier GPU). Seen
  from 80 m up, the rings still differ in tone where the walk changes from voxels to groups (grass drawn as single
  sub-pixel voxels is about 0.7 as bright as drawn whole); darkening grassy groups to match was tried and made the
  eye's view worse.
- **Near trees no longer under far rings' blocks (2026-11-29).** In the editor, which makes the ground in play rather
  than in a load, a ring had no outer box until it had made all its window, so every ring round it drew all it held
  over it: near trees and ground were covered in the far rings' coarse, unlit-looking blocks, plainest against the sky,
  for as long as the full detail took to fill (longer since it reaches 156 m). Until it has made its window once, its
  outer box is now the window it will have, as while a level loads: what it has not made yet is empty for those
  seconds, nearest made first. (Its square made all of so far was tried: each coarser ring is still filling round
  the camera too, so the next ring out still drew over it.)
- **Moving through the world without hitches or shrinking rings (2026-11-30).** Measured flying at 10 m/s over
  Greywater Basin and the Realm, 1080p:
  - Columns of many Voxel Prints took 13–20 ms of GPU to make, every 4 m: a print's voxel was found with 64-bit
    divisions, nine times over for a turned one. They are shifts now (every divisor is a power of two), a turned
    print's corners come from its middle's turned place, and a frame makes columns up to its share of cost, a print
    counting as four plain columns. The worst frame went from 32 to 20 ms, the making pass's worst from 19.6 to 3 ms.
  - Each frame compared the world generator's biomes word by word for every ring: 0.5–1 ms of the main thread, now
    0.002.
  - Moving, a ring's full detail stayed where it had last made all its window, so on heavy ground (the Realm) the
    coarser ring took over in front of the player at the walking speed and jumped back out when they stopped. Its box
    now grows a row at a time as each row is made, the rows next to it first: 116 m of full detail ahead after 10 s
    of flying, where it was 60.
  - Far off, where the walk meets whole groups and bricks a pixel or two across, they flickered between their
    sunlit tops and their sides turned from the sun under the upscaler's jitter: a broken line about 600 m out from
    70 m up, gone at native resolution. A group's or a brick's side with open air over it, or over the cell in front
    of it, is now lit nearly as its top (its normal turned well up), and its shadow ray starts from its middle, so a
    pixel moving between the two keeps its light. The line's flicker went from twice the ground round it to 1.3 times,
    the dark band there blends into the nearer ring's tone, and the voxel passes cost under 0.1 ms more. (Normals
    filtered over all 26 cells round each group did as well for the flicker but cost 0.5 ms a frame.)
- **No marks of the voxel world after a level change (2026-11-30).** A view that drew no Voxel Volumes still pointed
  its shaders at its list of the last ones it drew, so a level opened after a voxel world, Firing Range after
  Greywater Basin, had that world's step lines and tree shadows on its ground. Such a view now has no list.
- **A Volume's columns cheaper to make (2026-11-30).** Timed stage by stage on the Realm in flight, most of the
  making was the bricks pass running the Volume's program at every voxel near the ground. It now runs it at every
  second voxel each way first, reads between, and runs it again only where that comes near the surface or the
  numbers round a voxel differ much (a cliff, a spire's side): about one voxel in eight. Spires, bridges and cliffs
  are drawn as before (stills at three cameras match to within 10 levels on all but two pixels). The finest ring's
  columns are made beside the steepness program instead of after it, and the coarse pass looks at a brick's eight
  corners side by side. Flying at 10 m/s, the making pass went from 3.2 ms least / 4.4 median to 2.6 / 3.4 for the
  same columns; the finest ring now makes four of the Realm's columns a frame (was two) for about what two cost
  before, and keeps its full 154 m ahead where it fell back to 122 m after 9 s.
- **The voxel world made beside the frames, tried (2026-11-30).** Where the GPU has a queue for compute alone, an
  endless Voxel Volume's columns can be made on it while the frame draws and placed in the world before the next
  frame, which draws them (`VOXEAR_ASYNC_COMPUTE=always`, or `auto` where making them in the frames takes over a
  seventh of a frame). Measured flying at 10 m/s on an RTX 3070, it no longer pays, so the columns are made in the
  frames by default: beside the frames a batch takes about a frame to make, as the frames' passes come first, and
  one not made by the next frame holds up that frame's walk. Before the Volume's columns were made cheaper, the
  Realm's median frame was 1–2 ms shorter beside the frames; since, it is the same (19.4 ms) with three times the
  frames over 25 ms. Greywater Basin's frames were 3.5 ms longer beside them. A second queue of the frames' own
  family was slower still.
- **The voxel world farther, faster and in less memory (2026-11-30).** Measured on an RTX 3070 at 1080p in Greywater
  Basin (25,000 edits, 23,000 of them Voxel Prints) and the Realm:
  - **Shared between rings.** Every ring kept its own copy of the prints' voxels, the biomes and the generator's
    programs: 909 MB of prints in the Basin, six times over. Rings now share one of each
    (`voxel_volume/shared.rs`): the Basin's GPU memory went from 3.9 GB to 3.0 GB, and it loads a second sooner.
  - **Room as measured.** Each ring's room for bricks and materials was sized for grass and flowers in a wood, and a
    Volume's rings for its finest's caves: 15–50% of it was used. A generator's plain ground and a Volume's rings
    are now sized by what they kept in four places of each world, with a quarter more and the spare as before. The
    Realm went from 3.9 GB to 3.1 GB.
  - **The walk passes over more air.** Inside a brick, an empty group of 2×2×2 voxels or an empty eighth of the
    brick is passed whole; outside, an empty block of 2×2×2 bricks; and a sector is looked up once while the walk
    stays in it. Standing in the Basin, the frame on the GPU went from 14.0 to 10.4 ms: depth 5.2 → 3.3 ms, voxel
    shadows 1.6 → 1.2, lit 1.7 → 1.3, coarse rays 0.9 → 0.6. The Realm 17 → 13–15 ms.
  - **Full detail farther.** A ring begins where its voxels are 0.6 of a pixel, not 3/4: full detail reaches 195 m
    (was 156) at 16 voxels a metre, and every ring a quarter farther, in less memory than before all this (Basin
    3.4 GB, Realm 3.75 GB) and faster frames. Still pictures flicker as much as before, closely compared where the
    rings meet.
  - **Left.** Flying at 10 m/s, making the world is the Basin's cost: 6 ms a frame, 12–15 ms in the worst tenth,
    nearly all of it working out the Voxel Prints for each voxel (0.3 ms without them). A ring's table of sectors is
    95% empty sectors (90–540 MB); rings twice as far still need more memory than a card of 8 GB has beside an
    editor.
- **The voxel world in less memory still (2026-12-01).** Each ring's table of sectors and its room for bricks and
  materials, measured on the RTX 3070 at 1080p:
  - **A word a sector.** A ring kept a 212-byte entry for every sector of every column's band, 90–95% of them empty.
    Now it keeps a word for each, saying where the sector's entry is, and the entries of sectors that hold anything
    are kept in their column's own brick pages, after its bricks. The walk reads one word more when it enters a
    sector.
  - **Room that grows.** A ring's bricks and materials are kept in buffers whose memory is bound a piece at a time
    (sparse binding): a ring starts with what its columns are likely to keep and binds more as it fills, keeping a
    few megabytes of pages free. A column that finds no free page is made again once there is room, not the whole
    ring. Where the GPU cannot bind memory so, a ring keeps its whole room as before.
  - **Measured.** The Realm went from 3.75 GB to 2.80 GB (its voxel world 2.47 → 1.52 GB), Greywater Basin from
    3.36 GB to 2.95 GB. Rings twice as far (ring size 2): the Realm 6.4 → 4.25 GB, the Basin 4.5 GB, which now fit on
    a card of 8 GB beside an open editor. Pictures are the same to the pixel, and the
    frame on the GPU is a little shorter (Realm 11.0 → 10.4 ms, the least of 100 frames; coarse rays 0.64 → 0.55).
  - **Full detail to 234 m.** Rings now begin where their voxels are half a pixel, not 0.6 of one: full detail
    reaches 234 m (was 195) and every ring a fifth farther. The Basin takes 3.3 GB and the Realm 3.2 GB, less than
    195 m took before, for 0.6 ms more on the Basin's frame. Ring size 2 with that takes 5.1–5.3 GB.
  - **A room running out no longer hangs the GPU.** Where a ring's free pages ran out, three columns taking one at
    once could read a page far past the free list's end and write bricks there, and the GPU stopped. Greywater Basin,
    grown to 27,000 edits, ran its finest ring out while loading and lost the device every time. Now a column that
    finds none is left empty until its ring has room, as was meant.
- **Far voxels shimmer less (2026-12-01).** Far bricks a pixel or two across turn their sunlit tops and shaded sides
  to the jitter by turns, and TAA threw their history away each frame. Now it keeps history within 2.5 deviations of
  the neighbours where the picture stands still, and within 1.25 as before where it moves on the screen or on its own,
  and over the sky. A still view's flicker (the spread of each pixel over 100 frames): Realm 0.96 → 0.79 and pixels
  flickering hard 2,201 → 1,352; Basin 1.43 → 1.39 and 2,031 → 1,636. No trails flying at 10 m/s, no cost.
  - Tried and measured, not taken: levels of detail judged by the output's pixel, not the drawn one (0.4–0.75 ms
    more, more flicker, no crisper to the eye); a step budget in place of coarsening by steps (the same cost, more
    flicker); coarse rays tighter by a smaller margin or against groups (no gain; groups cost 0.1–0.2 ms). Sun shadows
    past 100 m cost 0.4 ms on the Basin and 0.75 ms on the Realm: the most a far sun map could save.
- **Voxel Prints cheaper to make (2026-12-01).** Greywater Basin's 23,500 Voxel Prints are grass tufts, stones and
  rocks set down tilted all over its ground. Flying over it at 10 m/s, making the world was its biggest hitch. Each
  voxel of a brick a print reached ran every such print three times over, in 64-bit numbers. Now:
  - **Turned once a brick.** Each print is turned once for the brick, and each voxel finds its print's voxel from
    that in 32-bit whole numbers, to the same voxel.
  - **Once a voxel.** The voxel's own look also says whether the print stands over it, for its grass. Whether an
    edit holds a column's ground top is found once a column, not for each of its eight voxels.
  - **Passed over where they reach nothing.** A print whose bricks hold nothing near the brick is passed over. A
    brick that no edit reaches, only what grows over one, is made as a brick without edits, but for its grass.
  - **Measured** (three flights each, by turns with master, 600 frames at 1080p): making the world 3.3–3.4 →
    **2.3 ms** median and 9.7–10.1 → **7.1–7.3 ms** in the worst tenth of frames; the GPU frame's worst tenth 21 →
    18 ms. Pictures are the same, closely compared, and the GPU still makes the prints as the CPU does, to the voxel.
  - **Left.** Nearly every ground brick near the camera holds a tuft or a stone (97% of the finest ring's made
    bricks), each worked out a voxel at a time. Keeping a print's bricks in the group's memory and looking at its
    eight corners side by side made no measurable difference.
- **Rings never blank (2026-12-02).** After a jump, or with a ring made again, the ground went flat beige for 15–25 s
  where the sky showed below the horizon: a ring not yet made claimed its whole window as drawn, so the ring round it
  drew nothing there either.
  - **Each column placed is noted on the GPU.** Each ring keeps the column each slot of its window has placed, written
    as its sectors are. A ring draws the columns it has placed; the ring round it draws the rest, and passes over whole
    only the box the ring inside it has placed all of. A ring made again shows the ring round it until each of its
    columns is back, and a ring makes the columns under the ring inside it too, after all its others.
  - **Every walk keeps to the rings.** The depth pass, the lit pass's plain walk and shadow rays walk each ring only
    inside its outer box and out of what the rings inside it draw, so none meets a coarse copy of a finer ring's trees
    under its ground. The columns passed over are looked for along the ray before the walk, not in it: in the walk
    they cost 1.4 ms a frame.
  - **Measured** (Greywater Basin, 1080p, 220 m up straight after a jump, `--wait 0 --real-time`): ground missing
    98% → 40% of the view at 1 s, 73% → 8% at 4 s, none from 7 s, where master still missed 4% at 25 s. What is left
    in the first seconds is ground no ring has made yet. The GPU frame, least of 60 after 900 frames: 8.60 → 7.99 ms
    at eye height, 10.84 → 10.28 ms under a great tree, 4.66 → 4.87 ms from 220 m up; the lit pass is cheaper, its
    plain walk no longer going through coarse ground under the finer rings. The voxel world keeps 1,962 → 2,267 MB
    and a level's ground takes 1.1–1.5 s longer to make, for the columns under the finer rings, which master too
    makes once they come into a window in play.
  - **No sector left out.** The great Shield Trees' columns left 94 sectors out, a 4 m slice of a trunk missing: a
    slot had pages for 4,096 bricks, as many as a job keeps, but no room left for its sectors' entries. Slots have 68
    pages now. `vox render` says how many sectors a ring left out, and for want of which room.
  - Not reproduced on master: a coarse shell round a near tree, 15 m from a Young Tree, loaded or straight after a
    jump. The likely cause, the lit pass's plain walk meeting a coarse ring's copy, is gone.
- **One making scheduler for every ring (2026-12-02).** Each ring made a set count of columns a frame, two for
  the coarse rings, and a column of prints took a frame's whole share. After a jump the GPU made columns for about
  1 ms a frame while the ground stayed unfinished for 15–20 s.
  - **Weighed together.** Every ring's wanted columns go in one queue, weighed by the size of their voxels over
    their distance from the camera. A column that no ring shows yet comes far first, those in front of the camera
    first among them. Then the row round the box a ring has placed all of, so the box grows whole.
  - **A GPU-time budget.** A frame makes as many as fit 8 ms while anything in front of the camera shows nothing, 5
    ms while a ring is over two rows behind, else 2.5 ms. What a column and a Voxel Print reaching it take is fitted
    to the making pass's own times, each frame slot's columns against its time as the slot comes round again.
  - **Walked finest first.** Every walk takes the volumes finest first, so a near hit cuts short each coarser
    ring's walk through the finer rings' columns; after a jump that walk cost 16 ms a frame.
  - **A new ring is walked to its top.** Until the GPU has noted a ring's highest ground, a frame or two late, its
    walk goes all the way up: a ring made again had its first columns cut to one sector for those frames.
  - **Measured** (Greywater Basin, 1080p, against master with rings that never blank):
    - After a jump 220 m up (`--wait 0 --real-time`), the view is covered by frame 5, against frame 360, and the whole
      window is made within 14 s. The GPU frame by then is 8 ms, where master's is still 27 ms.
    - At eye height after a jump, the ground in front matches a loaded view by 1 s and exactly from 2 s.
    - Flying at 30 m/s at eye height, the GPU frame is 9.1 ms at the median, 13.6 in the worst hundredth, none over
      20 ms, against 12.7, 22.4 and 28.
    - A level's ground loads in 6.3 s as before, and a loaded view costs the same.
  - **Left.** In the first second after a jump the making pass reaches 13–19 ms now and then, as the cost is still
    being fitted. Making beside the frames on the compute queue was not tried again.
- **Voxel Volume editing that keeps up (2026-12-02).** On Greywater Basin, 27,000 edits, a pointer's ray over the
  ground took 58 ms and a brush's dab 120–240 ms of the editor's frame.
  - **Edits found by where they reach.** The CPU's questions about voxels (the pointer's ray, collision, water)
    went through every edit at every step. Each list of edits now has an index of 8 m cells, kept as long as the list
    is, and grown, not made again, when edits are only added after the last. A ray takes well under a millisecond.
  - **An edit added is written alone.** Each ring rewrote and uploaded all its edits' words, and counted every
    print again, for each edit added: about 14 ms a ring. Room is left after the edits, so an edit added takes the
    next place, and only its words go up.
  - **Water looked for only where it can be.** After each edit, every voxel of its box was looked through for water
    beside what it opened, about 50 ms for a brush's ball over ground with rivers. Where neither placed water nor
    the rivers' water is within its box and a voxel round it, nothing is looked through.
  - **A stroke kept to undo by what it changed.** A snapshot of the whole Obj copied and compared every edit the
    scene keeps, at the start and the end of a stroke and with each `voxels.carve` and `voxels.fill`. A stroke now
    keeps the volume before and after, which share their edits with it, and the edits it added.
  - **Made again first, at its cost.** A column made again after an edit is made before all others, the finest
    ring's first, and counts as showing meanwhile, as the GPU draws it as it was. What making takes is fitted for
    each ring apart: a column of the finest ring, with its grass and flowers, takes several times a coarse ring's.
  - **Measured** in the editor without a window, a ball of 1.5 m carved twelve times over the Basin: the pointer's
    ray 58 ms → under 0.5 ms; a carve's work 115 ms → under 1 ms at the median; the frames after, CPU 241 ms → 19
    ms at worst and 5 ms at the median. A ball carved near the camera is on the GPU two frames later.
  - **Left.** The making pass on the GPU still reaches 10–20 ms in a few frames after a dab, while its cost is
    fitted. The brush still finds the ground with the CPU's ray, now fast enough; picking it from the GPU's depth was
    not needed.
- **Haze shaded by the voxels (2026-12-02).** Looking towards the sun through a great tree's trunk under
  Sand-Buried City or Golden Hour, a soft orange disc round the sun lay over the trunk's dark face: the air's light
  between the camera and the trunk was taken as all in sunlight.
  - **The sun's share apart.** The aerial perspective table keeps, beside the light the air adds, the share of it
    scattered once straight from the sun. Along each pixel's own ray, eight places in the first 96 m are looked up
    in the voxels' sun map, moved on each frame for the anti-aliasing to even out, and only the sun's share is taken
    away where they are in shadow. The height fog's glow towards the sun is shaded the same way.
  - **Measured** (Greywater Basin, 1080p): the trunk dark under Sand-Buried City, Golden Hour and Overgrown Dam,
    the sky round the crown as before; the GPU frame 6.86 → 6.99 ms at eye height and 9.98 → 10.17 ms under a great
    tree, mostly the fog pass.
  - **Left.** Only voxels shade the haze, by their sun map: meshes and blocks do not. Past 96 m along a ray, and
    past the sun map, the air is taken as lit. The volumetric fog already took the voxels' shadows, and is as
    it was. The underside of a great tree's crown is still black near the camera: the light kept round the camera
    spreads the sky's light a few cells under an overhang, not under a crown 125 m wide, and a floor of light
    thrown up from the ground lit sealed rooms too.
- **Voxel Volumes load faster (2026-12-02).** Greywater Basin's "made the Voxel Volumes" took 8.1–8.2 s.
  - **Rivers kept.** The rivers' grids were kept for 8,192 columns, fewer than the finest ring's window of 13,924:
    grids were let go before they were laid in and worked out again, 1.1 s a load. The rivers now keep every column
    of the largest window following them, and a quarter more. Laying the water in costs 9 ms a load.
  - **Under the finer ring, later.** While loading, a ring leaves to play the columns wholly under the ring inside
    it, which draws there. Rings 1–3 make about 10,700 columns at load where they made 13,924, ring 4 5,889 where
    it made 9,025.
  - **Measured** (1080p, from above, other work on the GPU): 5.5 and 5.7 s; master 8.1–8.2 s and, three times
    while another program held 3.5 GB of the GPU, out of memory, where the new build was not.
  - **Left.** Making the columns on the GPU is now nearly all of the load: about 0.1 ms a column, 1.65 s for the
    finest ring and 0.5–1.2 s for each coarser one. The finest ring's rivers take 0.5 s to set up. Keeping made
    rings on disk, and a horizon of heights past the last ring, are not built.
- **Under the water of Voxel Volumes (2026-12-03).** The view under water, the waterline and the wet lens came only
  from the sea and Pools, so a Voxel Volume's rivers, lakes and placed water showed the air under them, in either
  water look. A camera in that water, or up to 2 m over it, now has a body of water round it level with the water's
  top, in the colour the water is drawn in, as a world of blocks' water has. In Greywater Basin's creek the view
  under it is green and murky with drifting specks. The body is a 32 m square, not cut at the banks.
  - **Deep down with the GI (2026-12-03).** With the GI on, the water's own light under it was taken from the GI's
    probes at the camera, which under the water hold little light, so a metre or two down the view went black, as if
    the water were gone. It is now taken at the water's top over the camera, the light that falls into it, and faded
    with the depth as before. In Greywater Basin's reservoir the view stays green to its bed, as with the GI off.
- **Voxel Volume rooms grow without a hitch (2026-12-03).** A ring whose memory ran low stopped the CPU until the
  GPU was idle to take more: 13–19 ms a time while a level loads, up to 54 ms after a jump.
  - **Bound on the queue.** The memory is now bound on the GPU's queue without waiting, and the frames after it wait
    for the bind there. The free pass puts the new pages on the free ones in the next frame that makes columns, so
    the CPU no longer writes the counts the GPU takes pages from.
  - **Measured** (Greywater Basin, 1080p): taking more memory costs the CPU 2–3 ms, for the allocator. Flying at
    30 m/s, frame p99 58 → 34 ms; the load's 32.5 → 17.2 ms. The pictures are the same.
  - **Ring sizes.** Ring size 1.5 takes 5.2–5.5 GB of the GPU on its own, too much beside the editor's 2.4 GB on 8 GB;
    ring size 2 runs out. Each ring's room for making columns (staging, loose bricks: about 145 MB in all) is not
    shared, since the rings make their columns side by side.
- **Ring sizes that do not fit step down (2026-12-03).** Rings larger than size 1 keep 512 MB of the GPU free, by the
  driver's memory budget. Where they would take more, or the GPU's memory runs out while they are made, they are made
  again half a size smaller, down to 1, with a warning, in place of failing. Greywater Basin at ring size 2 under its
  great tree failed with no memory for the GI's rays; it now steps to 1.5 and draws, 2.9 GB the voxel world's.
- **A horizon past the last ring (2026-12-03).** An endless Voxel Volume's **Horizon** (metres, 0 for none) carries its
  ground on past the last ring: the generator's heights and colours on 513 × 513 points round the camera, a few tens
  of metres apart, made on the GPU a few rows a frame, about 13 MB with its water however far it reaches.
  - **Drawn where the rings end.** Where a view's ray leaves the rings without meeting a voxel, the voxel passes walk
    it over the heights, a square of cells at a time from the highest of each, and light it with the sun, the shadows
    of its own hills, the sky's light and the haze.
  - **Greywater Basin at 12 km** (1080p, 300 m up, clear sky): the land runs on to a real horizon where the ground
    ended in a cliff against the sky 3 km out. 0.45 ms more a frame; making it up to 0.2 ms in the frames it is made.
  - **Its water (2026-12-03).** The generator's rivers' and lakes' water lies on it, level, the sky in it, shaded as
    the rings' water is by how deep it is. The CPU works the water out at its points on threads of its own before it
    is made, half a second for Greywater Basin; while a level loads it is waited for. Greywater Basin's reservoir
    now shows 5 km off, past the rings, where its bowl was bare ground; nothing more a frame on the GPU.
  - **Left.** It has no trees, prints, edits or caves of its own, rivers narrower than its points are apart are
    lost, and where it meets the last ring the voxels' grain gives way to smooth colour.
- **Ground made round the camera the player sees (2026-12-03).** Endless ground, Voxel Volumes, the world's middle,
  the dimension seen, maps and the editor's Game view all followed the level's first camera. Greywater Basin kept an
  old overview camera 1 km off, under the player's of a higher priority, so the full detail was made round it and the
  player stood in 1/8 m voxels. They now follow the camera the player sees: the one filling the screen, the highest
  priority where several do (`seen_camera`). A camera named to look through, and the editor's Scene view, are kept.
- **Columns kept on disk and baked (2026-12-03).** Every column an endless Voxel Volume makes, in the full detail
  and every ring, is kept on disk once made and put back the next time it comes into view, in place of being made
  again from the generator and every edit reaching it. Greywater Basin's 52,000 edits made each column cost the GPU
  that again every time.
  - **What is kept.** A column's job output just before it is placed: its bricks, their materials, each sector's
    counts and which of its bricks are where, about 16 KB, 3 KB packed. A GPU pass keeps it for the CPU after the
    column is made; another puts a kept one back in its job's room, and only the passes that place a column run on
    it. Kept in the project's `.voxear/VoxelColumns` (a built game's beside its saves), eight by eight columns to a
    file, by the ring's ground and the hash of the edits reaching each column: an edit makes only the columns it
    reaches again. The edits stay what is saved and sent to players.
  - **Bake (2026-12-04).** In the editor, the Inspector's Bake button, `voxels.bake` (and `vox mcp`), or saving,
    makes every column of every ring, the full detail too, over the volume's edits and 256 m round them. A game's
    build takes the bake with it: a game reads every column of the area off disk as it comes into view, a region of
    8 × 8 columns at a time, and makes none from the edits. Its saves and network carry only the edits made while it
    plays. A bake notes the edits it was made from, each one's hash and reach: edited since, the button reads
    **Bake (Out of Date)** and `voxels.bake_status` says `out_of_date`. An edit shows at once all the same, its
    columns made from the edits; three seconds after the edits stop changing, and on saving, only the columns round
    the edits added, taken away or moved are baked again in the background (a 3 m carve: 55 columns, 4 s after it).
  - **Greywater Basin baked whole** (6.4 × 6.8 km): 3,618,186 columns of five rings in 32 minutes on an RTX 3070,
    about 60 GB raw and 11 GB packed (zstd 9, 3.1 KB a column; the full detail 8.2 GB of it, ring 1 2.0 GB), in
    56,000 files.
  - **A game with only the bake** (1080p), against master:

    | | master | baked |
    |---|---|---|
    | a jump, `--wait 0`: making in all, worst frame, done by frame | 2.97 s, 22.4 ms, 775 | 0.30 s, 1.8 ms, 438 |
    | flying 10 m/s: making in all, worst frame | 0.70 s, 8.6 ms | 0.12 s, 1.7 ms |
    | flying 30 m/s: making in all, worst frame, GPU p99, frames over 20 ms | 1.67 s, 9.7 ms, 25.6 ms, 206 | 0.24 s, 1.8 ms, 22.8 ms, 66 |

    What is left of the making pass is placing the columns read. Before the full detail was baked, rings 1 and up
    alone cut flying at 30 m/s to 1.10 s only: the full detail's columns cost the GPU several times a coarse ring's.
  - **Edits and prints only where columns are made (2026-12-04).** A game reading a bake sends no edit and no print
    to the GPU as its level loads. Each ring takes in only the edits that reach the columns it makes from edits, as
    where a player digs or builds, or the bake has none, and the prints those edits print. The editor holds every edit
    as before, so an edit shows at once anywhere. Every edit's colours still go into the palette in the same order,
    so columns read from the bake keep theirs. A ring past the bake, making most of its columns, holds them all.
    Greywater Basin's town at 1080p, against master:
    | | master | only where made |
    |---|---|---|
    | GPU memory held after the load | 4403 MB (voxel world 2.85 GB) | 3696 MB (2.16 GB): 24 of 263,200 edits held |
    | voxel volumes made at load (median of five) | 4.7 s | 4.15 s |
    | a jump, `--wait 0`: making in all, worst frame | 0.30 s, 2.35 ms | 0.31 s, 2.75 ms |
    | flying 10 m/s: making in all, worst frame | 0.29 s, 11.7 ms | 0.27 s, 10.9 ms |
    | flying 30 m/s: making in all, worst frame | 0.41 s, 11.8 ms | 0.40 s, 10.7 ms |

    A 1 m carve through a printed pillar's foot in the town shows the same frame it is made, pixel for pixel as on
    master. The rings then hold 328 edits and 65 MB of prints.
  - **Left.** A level's load is bound by making its rings and placing their columns. Each ring keeps about 20 MB of
    the CPU's memory and 4 MB of the GPU's for columns on their way to and from disk.
  - **A bake that stood still (fixed 2026-12-04).** A bake judged what was left of a square of columns only by what
    was on disk, so a column it made and could not keep was made again every round: with nowhere to write (only read,
    `VOXEAR_VOXEL_COLUMNS=read`, or a folder it cannot write), the record's room full, or more bricks than a job has
    room for. Made again, it also looked like an edit's, which is never kept. Past 32 such columns in a square, `done`
    stopped moving with no error; with rings 3 and 4 kept by earlier runs, the first to show it was ring 2. A bake now
    makes each column once, kept or not, counts those it could not keep (`unkept` in `voxels.bake_status`; a game makes
    them from the edits), keeps every column it makes with room for the largest, and refuses to start where nothing
    can be written. Greywater Basin baked whole, every ring, in 27 minutes (32 before), 14 of 3,613,925 columns
    unkept, all too full for a job's room. A test bakes into a folder that cannot be written: on master it stood still
    at 32 of 320 columns; now it finishes in a second.
  - **An edit kept without copying the list (2026-12-04).** A Voxel Volume's edits are a list whose copies share
    what they hold: the renderer keeps the list it made its columns with while play adds to the volume's own, and an
    edit added to the copy at the end is written in place, where the whole list was copied before. Two copies are
    alike as far as the shorter reaches without looking at an edit, so the renderer, the stamps of kept columns and
    the CPU's voxels no longer compare the lists edit by edit. At 52,000 edits, keeping one took 375 µs and comparing
    the lists 134 µs; now 131 ns and 20 ns. A carve somewhere dry no longer works out the ground's heights where no
    water is: a 24 by 19 m carve went from 28 ms to under a microsecond.
- **Voxel Prints' leaves (2026-12-05).** A print's colour can be **Leaves**, beside glass and light: in its
  Inspector's **Glass and Lights**, by `voxel_prints.materials` (and `vox mcp`) with `"sway": 0-2`, or as `sway` in
  its file's `[[materials]]`. Its voxels sway in the level's wind and part round players and Objs with a Foliage
  Interaction, by the project's Bend, Push strength and Spring back, as a volume's own leaves do; the sun comes
  through them, and their shadows move with them.
  - **Held to their wood.** A voxel of leaves touching a still voxel of the print, or at its foot, keeps still; the
    further out from those, through the air, the more it moves, all of it from half a metre out. Worked out when the
    print loads (a shield tree of 29 million voxels in 1.7 s), as a step of sway from 0 to 8 for each voxel, kept as
    places of the volume's palette for each colour and step: nothing more is saved but the `sway`.
  - **Drawn.** A brick holding a print's leaves keeps two bytes after its materials, a bit for each step its voxels
    move at, so the walk walks it once for each of those, once for most; past where a pixel is larger than leaves
    move, it is drawn still. Light through leaves takes them where they have moved near where it starts.
  - **Measured** on a copy of CubeGame's Plant Study with every green of its plants made Leaves, at 1280 × 720 (the
    GPU was shared, so not at 1080p), the least of 90 frames: the whole shield tree from the front 4.39 → 4.59 ms,
    looking up into its crown 4.31 → 5.88 ms, among the young trees 4.88 → 6.48 ms. The voxel world's memory (0.42 GB)
    and its prints' (83 MB) are as they were; a bake's columns grow by two bytes a brick of leaves.
  - **Left.** A volume's own grass and leaves are not yet parted by pushers, as a print's leaves are.
- **Fitted to the GPU's memory (2026-12-03).** The editor crashed opening Greywater Basin while other programs held
  the GPU: making a ring's materials and prints ran out of memory, and at Ring Size 1 there was nothing left to try.
  - **Fewer rings before the memory runs out.** A ring is made only while the one before it would fit again with
    512 MB left over. Past that the volume stops at the rings it has, with one Console warning, and the horizon
    starts where they end.
  - **On running out, cuts in a fixed order.** First the rings get smaller, then fewer, down to one. Then shadows
    become cascades and the atlas, and the probe GI is turned off. Then the render scale goes down to 0.75 and 0.5. Past
    that, a clear error says what was cut. Each cut is said in the Console. A frame given up halfway hands its window
    images back, and what a failed attempt made is freed once the GPU is idle; before, it leaked.
  - **Shown.** GPU memory against the budget, and the voxel world's share, in the stats panel, Project Settings ▸
    Quality ▸ GPU Memory, `gpu_memory.get` (and `vox mcp`) and `vox render`'s printout.
  - **Capped for testing.** `VOXEAR_GPU_MEMORY=3G` makes allocations past 3 GB fail as if the GPU had run out.
    Under it, Basin opens with 1 of 5 rings (2.5 of 3.0 GB, the voxel world 1.09 GB, against 2.84 GB uncapped)
    and looks the same from the start.
  - **The last ring goes on (2026-12-06).** A ring's room that could not grow failed the frame where nothing
    smaller was left to make, and `vox render` with it. The last ring of Ring Size 1 now goes on in the room it has,
    the columns that ran short left short, with one Console warning, and grows once the memory is there. Under
    `VOXEAR_GPU_MEMORY=2G`, Basin renders with that one ring where before it failed.
  - **Prints held round each ring (2026-12-08).** Greywater Basin's 45,000 printed edits use 1,496 prints, 1.87 GB
    of voxels at a byte each, which every ring shared in one buffer: beside the open editor, `vox render` failed
    at load allocating it. Each ring now holds only the prints whose edits reach round its window (half a window
    more each way), taking in others as it moves, and a coarser ring holds them halved once for each doubling of its
    voxels, a voxel solid where any of those it covers is. From the start of the level: 119 MB in the full detail,
    169 MB over all six rings; it loads and renders with the editor open, no ring cut. A town seen from 460 m looks as before
    (14 pixels of 1.44 million apart). Where the full detail reaches every print, the halves cost an eighth more
    (407 MB against 359).
  - **Left.** A ring's size is guessed from the ring before it, and the first ring is the largest, so a cap stops
    one or two rings sooner than it needs to. The render-scale cut works only where TAA upscales.
  - **Full memory no longer ends the game (2026-12-15).** A game whose small scene took 3.5 GB ran out of memory at
    the start, and stopped.
    - **The computer's memory last.** After the render scale, what still does not fit goes in the computer's memory
      in place of the card's, slower to draw from, with one Console warning. Outside a frame, as while the renderer
      starts or a game loads its assets, nothing can be cut, so it goes there at once. Only with the computer's
      memory full too does the game stop. Under `VOXEAR_GPU_MEMORY=300M`, Hello's window used to exit at the start
      (`allocating 436207616 bytes for vertices`); it now runs, and at 100M too.
    - **Two windows on one card.** A program with a window keeps a file locked while it runs, named by the card. With
      another Voxear window open on the same card, each leaves the other half of what is free, so the editor going
      into play, or a game beside it, has room. The stats say so.
    - **Made as the scene needs it.** The space every mesh shares took 600 MB at the start whatever the scene. It is
      now sparse, its memory bound as meshes fill it; where the card cannot do that, it is made smaller when little
      is free. Each view's draw lists and ray-tracing scene start small and grow with the instances; the sea's waves
      and the grass are made the first frame either is drawn, the posed vertices once a model with bones is in the
      world, and the skins' pool starts at 4 MB, not 32.
    - **Shadow pages as they are asked for.** The sun's and the lamps' pools of shadow pages were made whole, 81 MB
      each. They start with a few rows of slots now, the sun's with room for 256 pages and the lamps' for 128, and grow
      a few rows at a time once a frame asks for three quarters of what they hold; what was drawn in them is copied
      over, so nothing is drawn again. The lamps' atlas is as tall as the most lamps that have cast shadows at once
      take, a row of eight views for one lamp's six, and the moving pages' pool as tall as the most it has held.
    - **Measured** on Hello, `vox render` at 1280 × 720: 1279 MB held before, 271 MB after; the driver counted
      1706 MiB and 740 MiB. The picture is the same. `vox render --gpu-memory` lists it pool by pool.

      | Pool | Before | After |
      |---|---|---|
      | vertices, indices, lightmap UVs, meshlets | 601 MB | 9.5 MB |
      | posed vertices | 52 MB | none |
      | each view's draws, instances and draw instances, two frames | 120 MB | 7.4 MB |
      | skins | 32 MB | 4 MB |
      | grass blades, two frames | 32 MB | none |
      | the sea's FFT and spectra | 24 MB | none |
      | the view's ray-tracing scene and its scratch | 40 MB | 2.4 MB |
      | the sun's pool of shadow pages | 81 MB | 50 MB |
      | the lamps' pool of shadow pages | 81 MB | 25 MB |
      | the lamps' atlas | 48 MB | 8 MB |
      | the moving pages' pool | 20 MB | 19 MB |

      The rest is what the scene asks for: pictures the size of the view. A window at a larger size, and the editor
      with its several views, take more for their pictures; a voxel world takes what its rings hold. The game's own
      3.5 GB scene was not measured here.
    - **Splash leaks.** A start that failed, as when the memory ran out or the window closed while pipelines were made,
      let the GPU go before the splash's buffers, frames and window: the allocator warned of leaks and the driver of 28
      objects left over. They are let go first now, and the bindless set, frame graph and assets with them.
- **Stage 6 begun (2026-11-26): shadows, light indoors and glass.**
  - **Voxels shadow everything.** After the depth passes, **Voxel shadows** traces a ray towards the sun from each
    pixel, through the voxels, whatever is drawn there. Models, blocks, terrain and grass take it with the contact
    shadows. The voxels' own shadow moved there from their lit pass.
  - **Light indoors and underground.** On the GPU, round the camera, a cell for each half-metre brick holds sky light
    and glow, as a world of blocks keeps a byte a block. It is 48 × 24 × 48 m.
    - A cell lets light through by the lines open through its voxels and its neighbour's, so a thin wall mid-brick
      keeps light out.
    - Each frame the sky is found straight down, then a few steps spread it, moved as the camera moved.
    - Ground under its kept skin, and what is past a volume's sides and under its floor, counts as solid.
    - Voxels, models and grass are lit by it as by block light: a room with its door shut is black, a lamp of
      voxels lights a room as a lamp block does.
  - **Glowing and see-through voxels.** A colour's kind is kept after the palette's colours, a byte a place. A print's
    colours are made glass or lights in its Inspector's **Glass and Lights**, by `voxel_prints.materials`, or in its
    settings. Water of voxels lets the light through as glass does.
    - Glowing voxels shine and light the cells round them in their own colour.
    - The walk passes through glass and keeps the first glass it met. **Glass (voxels)** draws it lit over what is
      behind, reflecting the sky, with the sun through it onto the floor.
  - Measured: a street of six houses with glass windows and a dozen figures at 1080p, the least of 60 frames, is
    7.0 ms against 6.6 ms before. Shadows are 2.3 ms, the light kept round the camera 0.3 ms, glass 0.1 ms.
  - Since: lamps are stopped by voxels, traced from each pixel to the first 24 lamps of its cluster at half size
    (0.95 ms with twelve lamps over a street); the sun takes the colour of glass it comes through; fog, particles and
    water take the voxels' shadows from a sun map 64 m across round the camera (0.12 ms).
  - The GI's probe rays walk the voxels: a voxel met is lit by the sun, lamps, the probes and its glow, and probes
    move out of walls. With the GI on, its probes light rooms in place of the light kept round the camera. On the street with the GI on, its rays' pass
    is 2.45 ms against 0.32 ms.
  - Lamps take the colour of glass of voxels they shine through; a brick holding glass is walked voxel by voxel at
    any distance, so lamps' and the GI's rays pass it (night street: lamps' pass 0.93 → 0.99 ms).
  - The GI's rays, and the sun's from what they meet, take the colour of glass of voxels they pass (2.70 → 2.80 ms).
  - Glass is drawn up to four panes deep, a pane kept whole and what is seen through it kept, and glass is drawn over
    the sky. The glass pass 0.165 → 0.30 ms on the street.
  - Light through foliage: leaves, grass and flowers of voxels take the sun through the foliage between, so crowns
    glow against the sun and are softly lit inside. Glass is a body: thicker is cloudier, and milky crystal glows on its
    sunlit side. Lone black pixels on flat walls, a depth rounding between two passes, are gone. On the street the
    glass pass 0.30 → 1.03 ms, voxel shadows 2.51 → 3.45 ms.
  - A camera on a sector's side no longer sees a line of sky through crowns down the middle and along the horizon;
    turned and drifting volumes have motion of their own, so the anti-aliasing doesn't smear them.
  - Voxels are matte: grass, earth, rock, leaves and every other natural voxel reflect nothing and take no glint;
    water and glass keep their shine. A ground or paving can be given a finish of its own, a roughness and a
    reflectivity, from the Inspector, the scene, `Voxels.SetFinish` or `vox editor call`. No cost on the street.
  - Shadows without lines (2026-12-01): water of voxels far off no longer lies in its own shadow from a straight
    line across it; a voxel's shadow is traced 160 m towards the sun, so the crown of a tall tree isn't cut off; a
    shadow ray takes leaves by their groups at least, so a crown's shadow doesn't end in a line on the ground; and
    the sun map's shadows are soft at their edges and fade out where the map ends. Water of voxels now reads the
    voxels' shadows pass in place of tracing its own ray to the sun, so it matches the ground's shadows beside it.
  - Sunlit walls lit from afar (2026-12-06): under a low sun, a wall met far off in groups of voxels was shaded
    by its own sills and pilasters, so in Greywater Basin a tower's sunlit face went dark from about 60 m and lit
    again as the camera came near, the change running across it in a jagged line. Its shadow ray now starts at the
    face the view met, and is walked voxel by voxel until it is a metre and a half clear of the wall.
  - 3D far rings past 10 km (2026-12-08): rings now begin where their voxels are a pixel across, not half a pixel,
    so each holds a quarter of the columns. Greywater Basin's 3 km of rings take 0.99 GB in place of 1.84 GB, and
    rings out to 12 km 1.35 GB, so the ground is drawn in voxels, cliffs and all, many kilometres further before
    the flat horizon takes over, and the rings are no longer cut on a card shared with an open editor and game.
    Pictures at the same distance are alike to about a level in 255. A ring's sun shadow ray now starts a voxel out,
    clear of one step of its ground, so a low sun no longer draws each step's shadow as a dark line along a slope.
- **Ground hundreds of metres tall (2026-11-26).** An endless Voxel Volume may be 256 sectors tall, 1,024 m at 16
  voxels a metre, in place of 64 m, so a world of mountains such as the Realm (54 m under its sea to 655 m) is shown
  whole. Each 4 m column keeps only a band of 24 sectors round its own ground, and the walk stops at the highest
  ground made: a volume 512 m tall keeps 127 MB against 120 MB for one 48 m tall on the same hills, and draws in the
  same time. The CPU's collision and rays leave out a generator's overhangs where the GPU does, so they meet the
  ground drawn.
- **Cutting grass and felling trees (2026-11-26).**
  - `Voxels.Cut` (a ball or points) and `Voxels.Slice` (an axe's thin cut) cut an endless volume's grass, cover and
    crops, which grow back over the volume's Regrow seconds, and cut through logs and leaves. A ray can meet
    cover. The brush has a Cut mode; `vox editor call voxels.cut` does the same.
  - Voxel Volumes of a set size turn with their Obj. What is no longer joined to the ground by logs comes loose and
    falls as a body (boxes of its logs, its voxels a turned volume of their own), then stays a body or is stamped
    back where it lies: the volume's Felled, or the game's choice per cut
    and per piece (`VoxelPieces`, `VoxelPieceRest`, `Voxels.StampPiece`).
  - A slight push the way it was cut, and gravity falls it over its stump; its leaves are pressed against the ground
    where it rests. Grass is cut where the blade meets it, stubble left, clippings flying.
  - A felled tree is kept as its foot and stump height; GPU, collision and rays agree to the voxel.
  - All of it from C#: `Voxels.Felled`, `Voxels.Regrow`, `Voxels.Felling` (push, rest, leaves pressed, wood density,
    clippings), `VoxelCutDone.MownAt`.
  - What comes loose of a tree is worked out on a thread of its own: the kerf at once, the tree falling a few frames
    later, the frame never held up; each player's machine works out the server's cut the same way (`wait: true`
    for a cut whose pieces are wanted at once).
  - Not yet: bodies kept by a save.
- **Buildings that come loose and give way (2026-11-26).**
  - What is built (filled, printed, placed) holds by touching the ground, or earth with the volume's Anchor. A dig,
    carve or `Voxels.Blast` lets what it cuts off fall: checked from the voxels dug, by half-metre bricks, then voxels.
  - Then a graph of the bricks round it bears its own weight: joins split into pull or push, shear and bending, each
    against what it bore at rest plus what its stuff bears. Solved by a direct sparse (envelope Cholesky) solve,
    factored again from the first brick a break touches, on a thread of its own; load paths as a cheaper setting
    (0.16 ms against 90 ms on 1,068 bricks). What gives way comes loose round by round, tipping in: a house with its
    corner blown out sags and falls in.
  - Pieces that hit hard dig what they hit, small ones and those past Most Pieces are dust, and each is stamped back
    where it rests. GPU and CPU agree to the voxel after a collapse. `vox editor call voxels.blast`, `voxels.settled`.
  - Cracks wander through the voxels round the bricks' faces, so broken edges are ragged.
  - Timber bends before it snaps: floors hang hinged from their walls until too much hangs. Voxel Ropes hold what
    was built, which hangs and swings once nothing else holds it, and snap when pulled too hard or cut. A piece
    hangs from every rope whose point is in it, each bearing its share of the weight, and an Obj may have more
    joints than one (`MoreJoints`).
  - What each join bore at rest, and which are cracked, is saved in the region files and sent with the deltas, so a
    house loaded again or reached by a late joiner gives way as it would have (2026-11-28). Pieces lying nearly
    square are stamped back square; turned ones are stamped whole, without holes or stepped faces.
  - Bodies that hit it dent and break it (2026-12-14). A hit's energy along the way it hit, times the body's
    Breaks, crushes the patch it touched as deep as it pays for, never through; repeated hits dent deeper. What is
    left at the wall's skin pushes on the joins round the patch in the strain solve, which pays to break each, and
    what it breaks loose is thrown on the way the body went. The body keeps what was not spent. Only bodies that lose
    much speed in a step are looked at, a hit judged over the few steps it takes. Volume settings
    Impacts, Crush From, Impact Strength; Rigidbody Breaks; C# `Voxels.Impacted`. Tested with a car rammed into an
    ashlar wall: four hits to break through at 14 m/s, one at 28 m/s with a heavier car.
  - Fast bodies no longer pass through thin walls between steps (2026-12-14): the voxels' collision chunks are made
    as far as each body's collider reaches, and at once along the way it goes in the next tenth of a second.
    A hit breaks through by pushing the skin out as a plug, and breaks joins further round the more energy it has.
- **For a side-on game of courses built and blown apart (2026-12-15).**
  - An endless volume with no ground and no generator is empty air, no floor either, on the GPU as on the CPU: a
    course is built in it from nothing (manual: No ground: building from nothing).
  - A volume of a set size is changed as an endless one is: carved, filled, printed into, dug and placed in, from
    scripts and `vox editor call`, its changes laid over its ground and stamps, saved, captured and put back. It
    collides and rays meet it, its solid voxels made again on a thread of their own after a change (about 50 ms for
    16 × 8 × 16 m at 16 voxels a metre). Nothing in it comes loose, it holds no water, one turned with its Obj is
    left as it is, and its changes aren't sent over the network yet.
  - Edits, prints and voxels placed **anchored** hold as the ground does, whatever the Anchor: a frame pinned in
    the air holds what hangs from it. Kept in scenes, region files and deltas (a bit of the material byte).
  - Every `Voxels` change, blast and print takes a `VoxelVolume` (a typed field, or `obj.VoxelVolume`) to change
    that volume alone; `vox editor call` takes `obj`. A player's request still reaches every volume on the server.
  - `Voxels.CaptureEdits`, `ApplyEdits` and `ResetEdits`: a volume's changes since its scene as bytes (21 edits
    and 65 voxels in 720), put back or cleared with its falling pieces; `voxels.capture`, `apply`, `reset`. Not yet
    sent to players already in a game.
  - A print's ghost before it is placed: `Voxels.Ghost` draws the print in its own colours, see-through, tinted
    green where it fits and red where not, outlined, and faint where the ground is in front of it, in a pass of its
    own; `VoxelGhostLook` sets its tint, opacity and outline, or green and red by the game's own rule.
    `Voxels.PrintFits` checks each voxel of endless volumes and those of a set size, kept while nothing moves;
    `vox editor call voxels.ghost`.
- **Ways over voxel ground (2026-11-26).** Nav Agents and Block Mobs on an endless Voxel Volume find their way round
  walls, trunks and pits, up banks and through shallow water, with nothing baked. The voxels are gathered into
  cells a quarter of a metre a side, solid where collision finds anything within a quarter of a metre, and walked
  by the navigation of worlds of blocks: places, regions, ways pulled tight. Cells are made on threads of their own
  in columns 8 m a side round each agent and along each way asked for, made again where the volume changes, and let
  go where nothing walks. `Navigation.FindPath` and `vox editor call navigation.path` find them too. Agents that swim
  cross deep water, Nav Links and Portals within the dimension are taken by the layers they let along, Nav Areas,
  Obstacles and agent types' costs count, and cells are made as deep as each agent stands and where it goes, so ways
  run through caves. Agents wider than half a metre are routed at their width (`Walker::uneven`: a wide walker's
  footprint may step as much as it steps up), and Gizmos ▸ Navigation shows the cells round the Scene view's camera.
- **Shared over the network (2026-11-27).** What a game changes in an endless volume reaches every player, the
  same to the voxel for drawing, collision, rays and ways (`voxel_sync`, `net/voxels.rs`).
  - The server's volume counts: a client's `Voxels` calls are requests the server checks and makes.
  - Each frame it sends the edits added, words for what every machine works out alike (a cut, a blast's dig, grass
    growing back, a stamp, leaves pressed), new pieces, and a delta of the voxels against what players have.
  - Falling pieces' poses go twenty times a second, each snapshot against the last one that player acknowledged;
    rests are stamped at the pose sent.
  - A player joining late gets the edits since the scene and the region files that differ, nearest first.
  - Measured: a voxel 17–19 bytes, a box 47, a print 65, a felled tree 134 bytes and 2.4 KB of snapshots, a
    house's corner blown in 2.4 KB and about 1.8 KB of snapshots.
  - Since (2026-11-27): a player's own digging, building and grass cutting shows at once and is let go of as the
    server's answer comes with what it made; Voxel Ropes are shared, tied and cut from any machine; requests are
    checked by rules or a typed C# check (`VoxelRequests`); `vox editor call net.voxels` shows what each player
    costs, what waits and what was refused. A script's rule refusing digs is checked in a running game.
  - Not yet: volumes in other dimensions, a player's own prints and blasts shown before the server's answer.
- **An abyss: a second dimension of small voxels (2026-11-27).** The first game's other world, entered through a
  Portal from the Realm: a dead plain of ash and broken ledges under a sky of smoke lit orange from behind, jagged
  rocks hanging in the air to the horizon, embers and ash drifting, a low drone. Manual: An Abyss.
  - **Voxel Volumes keep to their dimension.** A view draws only the volumes of the dimension it sees, and the light
    round the camera is that dimension's. An endless volume in another dimension is made round where the nearest
    Portal into it would take the camera, so its far side is there to see before anyone goes through.
  - **Portal views draw at the size their seer drew at.** A dimension whose own post-processing draws at another
    scale (native against balanced) lost the GPU through a Portal. The far side's voxels are walked only within
    its opening: 2.7 ms where it was 6 ms at 1080p.
  - **Floating rocks** (`[obj.voxel_volume.rocks]`, Inspector Floating Rocks): rocks of facets and tails, most
    small and a few huge, hung over an endless volume's ground as a hash of their place says, each its own set-size
    volume made on a thread, drifting and turning slowly, ash on top and seams that glow. The 32 that matter most
    are drawn.
  - **Floating rocks are solid (2026-11-28).** A rock within reach of a character, a moving Rigidbody or a camera gets a
    kinematic body of boxes: its inside on a grid from 0.25 m to 0.75 m, at most 4,096 boxes, their faces within a
    sixth of a cell of its voxels, made on a thread in 0.2–0.5 s for rocks 20–70 m across and taken into physics in
    a 5 ms frame. It is moved each physics step to where the rock is drawn. Characters stand on rocks and are
    carried as they drift and turn: a character now moves with the ground under its feet, any kinematic or moving
    body, and the speed it gives back leaves the ground's out. Physics rays meet the rocks. `NeedsNoVoxels` keeps
    physics from making the ground solid round a body that never meets it (it had made a 40 m rock's frames take
    half a second). Not yet: `Voxels.Raycast` and navigation onto them.
  - **Each dimension keeps its own middle (2026-11-28).** Under a floating origin the world's middle moved every
    dimension's Objs with the level's, so a dimension made 23 km out sat 23 km from its own coordinates and a
    script's `MoveTo` into it landed far from its file's places. Now `voxear_scene::move_dimension` moves the seen
    dimension's Objs alone, physics shifts that dimension's bodies and characters alone (by object layer in the
    shim), effects, poses, guns and Portal tracks of other dimensions stay; `DimensionOrigins` keeps each middle,
    `WorldOrigin` is the seen dimension's, swapped as the camera crosses; a dimension made or let go starts from its
    file. Endless Voxel Volumes now count as ground without end for the floating origin. Test
    `tests/dimension_origins.rs`.
  - **A Portal's far side walks only its opening (2026-11-28).** Its coarse rays are dispatched over the opening and
    a ray round it, and it makes no sun map (its fog is unlit, its water and particles lit as in the open): 1.25 ms to
    0.31 ms at 1080p, the least of 60 frames.
  - **Grain and Warp** in `[post]`: film grain strongest in the dark, and a view that slowly breathes and wavers.
    The **Abyss** look (`look = "abyss"`, `PostPreset.Abyss`, `LightingSettings.Abyss`) sets the sky, sun, haze,
    fringes, grain and warp together.
  - Measured on an RTX 3070 at 1920 × 1080, the least of 28 frames on a GPU other sessions shared: 15.2 ms on the
    abyss's plain with its rocks and the Portal back to the Realm in view; the Realm looking through the Portal 17.0
    ms, of which the far side is 2.7 ms.
  - Tests: a volume in another dimension drawn only where the camera sees it; rocks hung, drawn and taken away;
    rocks hashed alike, shells with ash and seams, drifting about their middles; the look's settings and the GPU
    record's layout; the Inspector's rows. Every Portal picture test passes with master's wait for shadow pages.

## M13 — Virtualised geometry (Nanite-style)

M1 and M5 already lay the groundwork: meshlets, the visibility buffer and two-phase Hi-Z culling. This milestone
can move earlier if it becomes a priority.

- ✅ **Far meshes (HLOD).** A level's still models merged, cell by cell, into one simplified mesh for each material,
  drawn in place of them past a distance, so towns and ruins stay in sight to the horizon.
  - **Easy:** on by default; Bake Far Meshes from the palette or the level's Inspector. **Full:** the level's
    `[far_meshes]` (Enabled, Cell Size 128 m, Distance 300 m, Triangles 20,000 a cell), In far mesh on each Model
    Renderer (`ModelRenderer.InFarMesh`), and `far_meshes.bake`, `far_meshes.set` and `far_meshes.status` over
    `vox editor call` and `vox mcp`.
  - Moving Objs are left out (a Rigidbody, an Animator or a pose, or under one), and so are LOD Groups' levels. Each
    part is taken at the LOD its chain would draw at the switch distance, merged, and simplified with meshoptimizer
    to the budget. Saved beside the level as its `.farmeshes` file; drawn as ordinary instances, shadowed and hazed,
    with a clean switch and nothing drawn twice.
  - Measured on an RTX 3070 at 1920 × 1080, the least of 64 frames on a shared GPU: 3,600 models of 2,000 triangles
    over 1.2 km, 1.564 ms off and 1.525 ms on (119 cells, 259,200 triangles in all), baked in 0.03 s on the CPU after
    the meshes were read back. GPU culling and LODs already keep far models cheap, so the gain on the GPU is small;
    the gain is in instances, 3,600 to 119 far off. CubeGame's Greywater Basin: 9,640 furniture and loot Objs in 501
    cells, 7.1 million triangles merged to 1.5 million (a 43 MB file) in 0.56 s; from the player's start, GPU 5.39 ms
    off against 5.27 to 5.34 ms on, the frame's Extract 1.45 ms against 1.08 to 1.15 ms, and the picture the same.
  - Tests: cells and merging, mirrored parts, the budget shared by materials, LODs by distance, the file read back;
    on the GPU, a far mesh shown past its distance and its models not, and the other way round nearer; in the editor,
    `far_meshes.set` and `far_meshes.bake` writing the level and its `.farmeshes`, read back as baked with the level.
  - **Out of date cells**, with no setup: a cell one of whose Objs moved off where the bake found it, was destroyed,
    switched off or hidden, or draws another model, material or tint (loot picked up, a door blown off) draws its
    Objs at any distance until baked again, and its far mesh again once they are back as they were. Only Objs in
    chunks the change ticks say were written are looked at, with 512 a frame asked whether they still live.
    `far_meshes.status` gives `stale_cells` and `stale_objs`, and the level's Inspector shows Out of Date.
    On the CPU, in a test build, with 9,640 merged Objs in 501 cells and 600 others moving every frame: 0.01 ms a
    frame (least of 64) while none merged moves, 0.04 ms with one moved a frame; the first look, 2,048 Objs a frame
    over the first five frames, 1.3 to 3.2 ms a frame. Tests: moved, despawned, destroyed, switched off, hidden,
    retinted and carried by a parent, each back again, and a played copy watched apart; on the GPU, a lifted model
    drawn where it went with no far mesh where it was, and in the editor an Obj moved after the bake in
    `far_meshes.status`.
  - Next: a baked texture atlas so a cell is one draw, Mesh Renderers, a short cross-fade at the switch, and an
    out-of-date cell's far mesh made again at run time.
- Automatic octahedral impostors for far props (Foliage has them).
- A cluster DAG built at import.
- Continuous per-cluster LOD selected on the GPU.
- Cluster page streaming through Content, with uploads on a queue of their own so the main thread never waits.
- Compute rasterisation for tiny triangles.

## Separate repository: Voxear Launcher

The launcher, the equivalent of Unity Hub, lives in its own repository. It covers:
- installing engine versions side by side
- **updating itself:** 0.2.0 checks its updates with the release key built in, so there is nothing to set up. The
  Launcher Release workflow here builds the AppImage, `.deb`, Windows setup and `voxup`, signs them with the
  engine release key and publishes them on VoxearReleases. A launcher from before 0.2.0 has no key and has to be
  replaced by hand once.
- the project list
- the new-project flow with templates and default setups
- **release lists:** the official engine releases with nothing to set up, nightlies when turned on, and custom engine
  releases, such as a fork's, listed beside them with their own key and their name on each version; a project
  pinned to a fork's version installs from the fork. The old single release setting moves over as custom releases.

It relies on the engine contract described under "Versions, installs and the launcher" in
[ARCHITECTURE.md](ARCHITECTURE.md).

## Decisions

Settled on 2026-10-30:

- **Prefab** keeps its name.
- **`Instantiate` works like Unity's:** Awake and OnEnable run on the new batch before it returns, and Start waits
  for the next flush.
- **Coordinates match Unity:** left-handed, Y up, Z forward, metres.
- **Licence:** PolyForm Shield 1.0.0.
- **Platforms:** Linux and Windows only for now.

## Open questions

1. **Scene file format.** A text format such as RON or TOML-like (diffable, mergeable), with a binary form generated
   for builds. *Recommendation: text in projects, binary in builds.*
