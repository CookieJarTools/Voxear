# Voxear architecture

Voxear is a modern game engine with a data-oriented core: a Rust runtime, a Vulkan renderer, C# scripting on
CoreCLR, and a Unity-style editor whose look borrows from Unity's dark editor concept and from Linear. This document
records what the engine is, the decisions behind it, and how each system is meant to work. The plan for building it
is in [ROADMAP.md](ROADMAP.md).

## Principles

1. **Data-oriented core, friendly surface.** Everything is an entity in an archetype ECS (like DOTS). On top of that
   sits a familiar authoring model of Objs, Behaviours, scenes and Definitions, so nobody has to think in chunks
   unless they want to.
2. **Easy API and advanced API, for every system.** The easy path covers about 80% of needs in one or two lines and
   looks good with default settings. The advanced path exposes the real machinery. Both drive the same
   implementation, so moving from one to the other never means starting again.
3. **Nothing is a black box.** Core systems are Rust, open, and registered in the same schedule user code uses. Any
   system can be replaced, reordered, or extended from Rust or C#.
4. **Deterministic order.** Lifecycle callbacks, systems, and stage order are all defined. "Script execution order"
   bugs should not exist.
5. **GPU first.** Anything wide and parallel runs on the GPU: culling, skinning, particles, terrain, voxelisation,
   motion-matching search for crowds, and acoustic ray tracing.
6. **UX is a feature.** The editor has to be pleasant to use. Interactions are fast and keyboard-first, there are
   small 100–180 ms animations, it is built with the same UI system games use, and every feature works out of the
   box without reading documentation.
7. **Linux and Windows, every GPU vendor.** NVIDIA, AMD and Intel on both. The baseline is Vulkan 1.3; mesh
   shaders and ray tracing are optional tiers.

## Names

| Unity | Voxear | Notes |
|---|---|---|
| GameObject | **Obj** | A `readonly struct` handle to an entity, so it never allocates. `Object` collides with `System.Object` in every file that uses `System`, which is the confusion Unity lives with. |
| MonoBehaviour | **Behaviour** | Lifecycle order is guaranteed (see below). |
| ScriptableObject | **Definition** | A data asset described in C#. |
| DontDestroyOnLoad | **Scene Persistence** | The `ScenePersistence` component or `obj.Persist()`. |
| Singleton pattern | **IInstance** | Implement the interface to get `Instance<T>.Current`, with an editor badge. |
| Addressables / AssetBundles | **Content** and **Bundles** | Built automatically; you only hold a `Ref<T>`. |
| Scenes | **Scenes** and **Levels** | A Level is a set of Scenes. |
| Script Execution Order | `[ExecutionOrder(n)]` | |
| Prefab | **Prefab** | Nested prefabs and variants are planned. |
| UI Toolkit | **Voxear UI** | One system for the editor and for games, in screen space and world space. |
| Input System | **Input** | Schemes, rebinding and prompts are built in. |
| Localization package | **Localization** | String and asset tables, CSV import from a file or URL, live text binding. |
| Cinemachine | **Camera Rigs** | Simple by default. |
| Timeline | **Timeline** | |
| Shuriken / VFX Graph | **Particles** | One system with three levels of depth. |
| (none built in) | **Mods** | Content, sandboxed-script and full-trust tiers, with Steam Workshop built in. |
| Unity Hub | **Voxear Launcher** | Separate repository; installs engine versions and creates projects. |

## Layers

```
 ┌──────────────── Editor ─────────────────┐ ┌─── vox CLI ───┐ ┌─── Player ───┐
 │ panels · gizmos · undo · play mode      │ │ build · run   │ │ shipped game │
 │ C# extensions · debug tools             │ │ inspect · RPC │ │              │
 └─────────────────────────────────────────┘ └───────────────┘ └──────────────┘
 ┌──────────────────────── voxear_engine: frame loop ─────────────────────────┐
 │ Scenes/Levels · Content · Input · Audio · Animation · Physics · Navigation │
 │ Particles · Terrain · UI · Cameras · Timeline · Networking · Mods · Stores │
 │  Profiler · frame debugger · memory tools · debug draw · dev console       │
 ├─────────────────────── voxear_render: render graph ────────────────────────┤
 │  GPU culling · LOD · lighting · shadows · voxel GI · fog · post · text     │
 ├────────────┬──────────────┬───────────────┬──────────────────┬─────────────┤
 │ voxear_rhi │ voxear_ecs   │ voxear_scene  │ voxear_scripting │ voxear_core │
 │ Vulkan/ash │ archetypes   │ Obj+lifecycle │ CoreCLR host     │ math, time  │
 └────────────┴──────────────┴───────────────┴──────────────────┴─────────────┘
```

### Repository layout

```
crates/            Rust engine (one crate per system)
  voxear_core      math (glam), time, logging
  voxear_ecs       archetype ECS, queries, schedule
  voxear_scene     Obj components, behaviour lifecycle
  voxear_rhi       Vulkan device, swapchain, frame pacing
  voxear_assets    asset database, bundles and the content catalog
  voxear_render    renderer and passes, shaders/
  voxear_ui        Voxear UI: element tree, layout, text and the draw list
  voxear_scripting CoreCLR hosting and the interop tables
  voxear_nav       navigation: places in worlds of blocks, ways over them, their threads
  voxear_engine    frame loop, projects, windowed runner
  voxear_cli       the `vox` binary
managed/           C# side: Voxear.Core (the scripting API), more to come (Editor, Generators)
samples/           example projects (`vox run samples/Hello`)
docs/              this document and the roadmap
manual/            the Voxear Manual: Markdown pages VoxDocs shows in every project
```

## Technology decisions

| Area | Choice | Why |
|---|---|---|
| Core language | Rust (2024 edition) | Speed and memory safety without a GC; good SIMD and threading. |
| GPU API | Vulkan 1.3 on `ash` | Direct control with nothing hidden; one API for Linux and Windows. |
| Required Vulkan features | dynamic rendering, synchronization2, timeline semaphores, buffer device address, descriptor indexing | Bindless, GPU-driven rendering. Supported by NVIDIA Maxwell+, AMD GCN+ and Intel Gen9+ on current drivers. |
| Optional tiers | mesh shaders, ray query / acceleration structures | Detected at startup (`vox doctor` shows them). Compute fallbacks always exist. |
| Queues | one graphics queue for the frames; a compute-only queue beside it where the GPU has one | Endless Voxel Volumes can make their columns on the compute queue while the frames draw and place them before the next frame (`voxel_volume/beside.rs`): `VOXEAR_ASYNC_COMPUTE=always`, or `auto` where making them in the frames takes over 15% of a frame; buffers are shared by both queue families. By default they are made in the frames, which measured as fast with fewer hitches on an RTX 3070; `0` makes no compute queue. A second queue of the graphics family was slower still: the driver takes turns between them. |
| A GPU that stops | checkpoints and fault reports where the driver has them; robust image access | Each render-graph pass leaves a checkpoint as it starts (`VK_NV_device_diagnostic_checkpoints`; `VOXEAR_GPU_CHECKPOINTS=0` leaves them off), and every buffer's addresses are kept with its name. A device lost is logged once as an error naming the pass each queue last started and finished, and, where the driver reports faults (`VK_EXT_device_fault`), the address that faulted and the buffer it is in or just past (`voxear_rhi`'s `lost.rs`). Images are read and written with robust image access, so a shader past an image's edge reads zeros and writes nothing rather than stopping the GPU; buffers are reached by address, which no robustness covers. |
| GPU memory | gpu-allocator | Proven allocator. It can be replaced later without API churn. |
| Shading language | **Slang** | Khronos-hosted. Modules, generics and interfaces make node shaders' output and permutations clean. It compiles to SPIR-V today and other targets later. The bootstrap pass is GLSL until the material system lands. |
| Windowing | winit | Handles Wayland, X11 and Win32. |
| Scripting | C# on **CoreCLR**, .NET 10 LTS now, .NET 11 when it ships (November 2026) | The engine hosts `hostfxr` itself, with no `nethost` download. `Voxear.Core` is built with `RollForward=LatestMajor`, so newer runtimes work. |
| Shipping scripts | CoreCLR now; NativeAOT as an option later | NativeAOT gives faster startup and no JIT for players and consoles. Hot reload stays CoreCLR-only. |
| Physics | **Jolt** (C++, MIT) behind a Rust API | It is the fastest and most robust open option (Horizon Forbidden West, Godot 4). It is wrapped so that it is not a black box to users. |
| 2D physics | Box2D v3 (C, MIT) | The modern solver is fast and deterministic, and it pairs naturally with Jolt. |
| UI | **Our own retained UI** on taffy, parley, swash and cssparser, rendered by our Vulkan renderer | See [UI](#ui-voxear-ui). |
| Audio | Rust mixer on cpal, with spatial acoustics from **Steam Audio** (Apache-2.0) | Steam Audio provides HRTF, occlusion, transmission, reflections and pathing around corners. Ray-traced audio traces sound on the GPU against the GI's scene instead. |
| Mesh import | glTF 2.0, and FBX through **ufbx** (C, MIT) | Both become the same prepared model, so LODs, cooking and previews are shared. meshoptimizer handles meshlets, LOD and vertex cache optimisation. |

## Conventions

- **Coordinates match Unity:** left-handed, **Y up**, **Z forward**, X right, units in metres. Positive rotation
  follows the left-hand rule, so a positive yaw turns to the right. Scripts and scenes ported from Unity keep their
  numbers.
- Rotations are quaternions. Euler angles in the inspector are in degrees and applied in Z, X, Y order, as in Unity.
- Importers convert right-handed formats such as glTF and FBX so that assets face +Z, and nothing is flipped at
  runtime.
- FBX files (`voxear_render::fbx_import`) come in metres, scaled by ufbx, and their axes are turned into glTF's in
  the vertices, each node's transform conjugated to match, as Unity's Bake Axis Conversion does: a Z-up model made
  in centimetres stands up at its size, with no -90 degree turn left on its Objs. A mesh splits into a part per
  material (`#mesh<mesh>.<part>`, `#material<index>`, in the file's order). Textures are read from the file or found
  beside it by name, and one found nowhere is left out with a warning.
- The renderer uses left-handed projection with reverse-Z depth (1 near, 0 far) for precision, and handles Vulkan's
  Y-down clip space internally.

## ECS and the Obj model *(implemented)*

**Storage.** `voxear_ecs` is an archetype ECS with 16 KiB chunks, like DOTS. Each archetype stores its components
structure-of-arrays inside chunks, and rows stay densely packed: every chunk except the last is full. Queries hand
out whole slices per chunk (`for_each_chunk`), which is the shape SIMD code and jobs want. Each chunk keeps a change
version per column, so `changed::<T>(since)` filters work per chunk.

**C# components share the same memory.** Components can be Rust types or plain-old-data registered by name and
layout at runtime. That is how a C# `unmanaged` struct lives in the same chunk memory: C# systems get a
`Span<T>` over a column with zero copies.

**Obj.** An Obj is an entity with `Name` and `Transform`. Behaviours are managed C# objects that the `Behaviours`
component points at. `InstanceMarker` and `ScenePersistence` are ordinary tag components, so the editor badge and
level persistence are just queries.

```csharp
// Easy: a Behaviour, exactly like Unity.
public sealed class Spinner : Behaviour
{
	protected override void Update()
	{
		Obj.Rotation *= Quaternion.CreateFromAxisAngle(Vector3.UnitY, Speed * Time.Delta);
	}
}

// Advanced: a C# system over chunk spans, no per-object calls.
public struct Spin : IComponent { public float Speed; }

public sealed class SpinSystem : SystemBase
{
	protected override void Update()
	{
		foreach (var chunk in Query<Transform, Spin>())
		{
			var transforms = chunk.Write<Transform>();
			var spins = chunk.Read<Spin>();
			for (var i = 0; i < chunk.Count; i++) { /* ... */ }
		}
	}
}
```

### The ECS from C# *(implemented in M3)*

The advanced path beside behaviours, for things there are hundreds or thousands of. It is in `Voxear.Core`
(`Entities/`), and the engine side is `crates/voxear_scripting/src/ecs.rs`.

- **Components** are `unmanaged` structs marked `IComponent`. Each is registered by its full name, size and
  alignment the first time it is used, and lives in the chunks beside Rust's components. `Transform` is one too, as
  the engine lays it out, so systems move Objs. Scripts may read any component that is plain data, write their own
  and `Transform`, and add or remove only their own: the engine's other components keep rules scripts cannot see.
- **Entities.** `Entity.Create()` makes one at once, even inside a system. An entity has `Has`, `Get`, `TryGet`,
  `Set`, `Add` (which chains), `Remove` and `Destroy`. An Obj has the same, through `obj.Entity`, so a behaviour can
  hand an Obj to a system with `Obj.Add(new Spin { Speed = 90f })`. Destroying an entity that is an Obj destroys it
  as `Obj.Destroy` does. Plain entities do not belong to a scene, so a level change leaves them.
- **Systems** derive from `SystemBase`. The engine makes one of each class in the game's scripts and runs its
  `Update` once a frame in its stage (`[UpdateIn(Stage.FixedUpdate)]`; Update by default), ordered by
  `[ExecutionOrder]` and then by name. Each stage's C# systems run after the behaviours' callbacks there and before
  the engine's own systems, so a Transform written in `PostUpdate` shows the same frame. Each system is a sample in
  the Profiler. They are made again, with `OnCreate`, each time play mode starts (the world is new) and each time
  the scripts reload, after `OnDestroy`.
- **Queries.** `Query<Transform, Spin>()` in a system, or `World.Query<…>()` elsewhere, fetches up to eight
  components, with `With`, `Without` and `Changed` (per chunk, since the system last ran). Walking it hands out each
  chunk, with `Count`, `Entities`, `Read<T>()` (a `ReadOnlySpan`) and `Write<T>()` (a `Span`, which marks the chunk
  changed). The engine writes the chunks' places into a pooled buffer once per walk, so the walk itself makes no
  calls into the engine, and building a query allocates nothing. `ForEach((ref Transform t, ref Spin s) => …)` is
  the short way, for up to three components. Objs the editor makes for itself, and Objs being destroyed, are never
  matched.
- **Commands.** Adding, removing and destroying move rows between chunks, which would leave a span pointing at the
  wrong row, so while a system runs or a query is walked they wait, and apply in order once it is done. Reading and
  writing a value in place happens at once.
- **Worlds.** Component ids belong to one world, and play mode makes a new one each time. The engine shares the id
  of the world it lends with scripts, which they read in place, so each component type registers again in a new
  world for the cost of one comparison per use.

- **Scenes, prefabs and the Inspector.** A scene or prefab gives an Obj components by type name, beside its
  behaviours, with their values in the same `fields` tables: `components = ["Game.Spin"]` and
  `[obj.fields."Game.Spin"] speed = 90.0`. They are kept and edited as behaviours are (a spec with a `component`
  flag), so prefab overrides, locks and undo work for them too, and ScriptInfo describes `IComponent` structs as
  `components` beside the behaviours, so the Inspector shows their fields, and Add Component lists them with the
  behaviours. When the game runs, each Obj's components are made from their values before any of its behaviours
  wakes, Obj references in them included, and `SceneComponents` keeps what was given for the Inspector and saving.
- **Live values.** While playing, the Inspector shows a component's values as the game has them now, and edits
  write into the game, where a behaviour's show what it started with. ScriptInfo works out where each field lies in
  the struct's bytes, as the runtime lays out a sequential struct, and gives the layout (offset, size and sign)
  only when it comes to the struct's real size; the editor reads and writes those bytes in place (`live.rs`).

Still to come: parallel jobs over chunks.

### Lifecycle guarantees *(implemented)*

Unity interleaves Awake and OnEnable per object and gives no order between objects loaded together. Voxear
guarantees four things instead (`crates/voxear_scene/src/lifecycle.rs`):

1. Every behaviour gets **Awake → OnEnable → Start**, in that order, once each.
2. Behaviours that arrive together (a scene load, an instantiated hierarchy) form a **batch**. Awake runs on the
   whole batch before OnEnable runs on any of it.
3. **No Start runs while anything is still waiting for Awake or OnEnable**, so Start always sees a fully initialised
   world. Objs created inside Awake finish their own Awake and OnEnable before any Start in the frame.
4. Within a phase, order is `[ExecutionOrder]`, then creation order (hierarchy order for scenes).

**Instantiate behaves like Unity's.** `Instantiate` and `AddBehaviour` run Awake on the whole new batch, then
OnEnable on it, before they return, so the caller gets an initialised object to configure. Start waits for the next
flush, so guarantee 3 still holds. The native side invokes Awake and OnEnable on the new batch directly, then hands
the lifecycle the batch as already awake and enabled. That way the lifecycle is never re-entered in the middle of a
dispatch. *(Planned with prefabs in M2; today behaviours are only created by the engine at startup.)*

The engine also skips phases a type does not override, so empty callbacks cost nothing. Enable, disable and destroy
requests made by scripts are applied between phases. A destroyed behaviour gets no further updates, then OnDisable
and OnDestroy at the end of the frame.

The frame order is fixed: `First` systems → lifecycle flush → fixed steps (FixedUpdate, then `FixedUpdate` systems) →
Update → `Update` systems → LateUpdate → `PostUpdate` systems → deferred destroys → `Last` systems. A flush runs
after each step.

### Instances (IInstance) *(implemented)*

```csharp
[ExecutionOrder(-100)]
public sealed class GameManager : Behaviour, IInstance { public int Score; }

Instance<GameManager>.Current.Score++;   // anywhere; cached, costs a compare per access
```

The instance is registered when it is created, before any Awake runs, so every Awake can already use it. A
duplicate logs a warning naming both Objs. The Obj gets an `InstanceMarker`, which the hierarchy shows as a badge. A
source generator will add the `GameManager.Instance` shorthand. A planned `[Instance(AutoCreate = true, Persistent =
true)]` attribute covers the common "manager that always exists" case.

### Math helpers *(implemented)*

Scripts use .NET's `System.Numerics` types, `Vector2`, `Vector3`, `Quaternion` and `Matrix4x4`, so they work with
any .NET library. Voxear.Core adds Unity's helpers onto those same types with C# 14 extension members. They read as
if they were built in, with no second `Vector3` type to convert to and from:

```csharp
Obj.Position = Vector3.MoveTowards(Obj.Position, goal, speed * Time.Delta);
Obj.Rotation = Quaternion.RotateTowards(Obj.Rotation, Quaternion.LookRotation(goal - Obj.WorldPosition), 90f * Time.Delta);
var hit = Obj.Forward * range;                       // world-space +Z, like transform.forward
var spot = Obj.WorldPosition + Random.InsideUnitSphere * 2f;
if (Random.Chance(0.1f)) { /* ... */ }
```

- **Vector3:**
  - directions: `Forward`, `Back`, `Up`, `Down`, `Right`, `Left`
  - movement and smoothing: `MoveTowards`, `SmoothDamp`, `Damp`
  - angles: `Angle`, `SignedAngle`
  - projection: `Project`, `ProjectOnPlane`, `ClampMagnitude`
  - on a value: `.Magnitude`, `.SqrMagnitude`, `.Normalized` (zero for a zero vector, where `Normalize` gives NaN),
    `.WithX/Y/Z`
- **Vector2:** the same set where it applies, plus `Perpendicular`.
- **Quaternion:**
  - `rotation * vector`
  - `Euler(x, y, z)` in degrees, Z then X then Y like scene files
  - `AngleAxis`, `LookRotation`, `FromToRotation`, `RotateTowards`, `Angle`
  - on a value: `.EulerAngles` (0 to 360, as Unity), `.Forward`, `.Right`, `.Up`
- **Mathf:**
  - `Clamp`, `Clamp01`, `Lerp`, `LerpUnclamped`, `InverseLerp`, `Remap`, `SmoothStep`
  - `MoveTowards`, `Repeat`, `PingPong`
  - angles: `DeltaAngle`, `LerpAngle`, `MoveTowardsAngle`
  - smoothing: `SmoothDamp`, and `Damp`, which smooths the same at any frame rate with no velocity to keep
  - `Approximately`
- **Random:** extensions on `System.Random`, so there is no second `Random` to clash with.
  - `Random.Range` (float, or int with max excluded), `Value`, `Chance`
  - `InsideUnitSphere`, `OnUnitSphere`, `InsideUnitCircle`, `Rotation`
  - For repeatable results, a seeded generator has the same helpers as `Next…`: `new Random(42).NextFloat(0f, 10f)`.
- **Obj:**
  - `Position` and `Rotation` are local, like Unity's localPosition.
  - `WorldPosition`, `WorldRotation`, and `Forward`/`Right`/`Up` are in world space, through every parent, and up to
    date mid-frame.
  - `LookAt(target)`.

`LookRotation` is Voxear's own, because the look-at helpers in `Matrix4x4` are right-handed and would face the wrong
way. Their tests, in `managed/Voxear.Core.Tests`, check Unity's conventions: a positive yaw turns forward to the right,
and a positive pitch looks down.

### The floating origin *(implemented, networked too; a server exact for players far apart from each other planned)*

Positions stay f32 everywhere: the C# `Transform` is written in place, Jolt is built single-precision and the GPU
works in floats. Instead the world's middle follows the camera. `WorldOrigin` (a resource, whole metres as `I64Vec3`)
says where the world's middle is from the level's; a position in the world plus it is the position from the level's
middle, exactly, in f64. In a project that switches it on (`[floating_origin]`, Project Settings ▸ World: Off,
Endless Worlds or Every Level), once the viewer terrain streams round (`terrain::viewer`) is past its distance
(2048 m) from the middle on x or z, `origin::due` asks for a move of whole steps
(1024 m, a whole number of tiles, chunks and every world-anchored GPU grid), and `Game::move_origin` makes it at the
top of `Game::tick`, before anything that frame reads positions:

- `voxear_scene::move_objs` moves root Objs and every `WorldTransform`. A root not moved since the last move is put
  back from its place kept in f64, so a prop left 100 km behind returns bit-exact; scenes loaded after a move place
  their roots from the level's middle (`place_at_level`).
- `origin::shift` moves the rest of the world's state: tick smoothing's poses, `TerrainViewer`, physics
  (`PhysicsScene::shift`: one `vx_world_shift` moves every body without waking it and every character, then
  refreshes its contacts; kept places, terrain and block corners and plant models follow, rounding-sized differences
  absorbed; joints held to the world are held to a still anchor body with an empty shape), smokes, mists, motion
  matching, first-person eyes, gun holders and debug draw.
- `GameAudio::shift` moves where sources and the listener were and every 3D voice in the mixer at once
  (`Command::Shift`). The acoustics scene stays in the level's frame: walls, listener and voices get the origin
  added, so a move never rebuilds it and baked paths still fit.
- `Renderer::shift_origin` moves each view's last-frame view-projection (`· T(-by)`), model matrices (`T(by) ·`) and
  camera, so motion vectors and every reprojection see nothing move; the DDGI's grids are laid from the level's
  middle (`ddgi::grids`: each cascade's probe 0 a whole number of its grids from it, within one grid of the
  world's middle, `GpuDdgi::grid`), so a move of any whole metres leaves each probe where it was in the level and
  in its slot, the next frame counting last frame's origins from its own grids (`ddgi::carried`); the sun's virtual
  shadow pages are counted from an anchor in the sun's space (`vsm::Basis::anchor`, `GpuVirtualShadows::anchor`)
  that a move shifts with the world, with their depth, so every page is kept (`VirtualShadows::shift`; the anchor
  kept within a coarsest page, whole coarsest pages counted into every page's column and row); track memory,
  foam and sea-floor origins move when the move is a whole number of their grids, else start again; the foliage cache's
  instances move rather than rebuild. The sea's cascades share no period, so `GpuOcean::phases` and
  `OceanSampler::set_origin` phase each by the origin, worked out in f64.
- Scripts hear last (`ManagedApi::origin_moved`): `[WorldPosition]` fields of live behaviours move, then
  `Origin.Moved` is raised. `Origin.Position`, `ToLevel` and `FromLevel` convert with `LevelPosition` doubles.

Ground streamed round the viewer counts its tiles and chunks from its own Obj, which moves with the world, so a move
changes no window and makes nothing again. Saves (`SceneState` copies, `SavedTransform`) keep roots from the
level's middle; a level load moves the world back to its own middle first. Edit mode never moves; when play stops
the Scene camera and kept values come back measured from the level's middle. Moves are on all three axes; the
atmosphere and the height fog measure heights from the level's ground (`GpuFrame::origin.w`, `levelHeight`, the fog's
base taken down by the origin's height in `extract`).

Patterns read from where things are measured from the level's middle, so a move changes no look and far out they
stay exact. `GpuFrame::origin` carries the origin wrapped every 65 536 m, whole metres and so exact in a float, and
`levelPosition(frame, world, period)` gives a position from the level's middle wrapped every `period` into half a period
either side (so within that of the level's middle, a pattern is as it always was), `period` a power of two:
1024 m for hashes of fine cells, as sine hashes lose their quality on large inputs, 4096 m for smooth noise, 65 536 m
for broad patches. A pattern that does not tile meets itself along lines that far apart. Grass cells are counted from
the level's middle on the CPU in f64, each job carrying its first cell's corner in the world, and hashed by their place
in a square of 65 536 cells. Bodies use one shift each (`levelShift` at a Pool's middle) so their patterns have no
seam across them; smoke reads from its own corner. On the CPU, the foliage tint and the sun's cascade texels are
anchored the same way, and custom shaders get `levelPosition` in their inputs.

Networked, each client moves its own middle with its camera (`net::origin_may_move`); a server's and a host's
world is every player's, so theirs follows the middle of the box round their players in the dimension they see
(`net::players_middle`), by the same steps. A server's move shifts each shared Obj's last state, so none is sent
again for it, and its rewind history (`net::shift`). Positions go between them measured from the level's middle: `write_state` adds the
sender's origin to a root Obj's position and `read_state` takes the reader's away, exactly, in i64 steps of
1/1024 m, so no machine needs another's origin. Each position carries a root bit (a child's stays its parent's)
and a far bit: within 8 km of the level's middle 24 bits an axis as before, further 16 bits an axis more. A
client's move shifts its remote samples, spawns waiting and prediction history (`net::shift`). C#: a Vector3 on a
`[Replicated]` property or an RPC argument marked `[WorldPosition]` is written as `Origin.ToLevel` doubles and read
through `Origin.FromLevel` (`NetTypes.WorldPosition`), its backing field marked so moves shift it. A server's own
physics is f32 from its one middle, so players more than about 20 km apart, each 10 km or more from it, are less
exact; separate physics worlds for groups far apart would be the next step.

## Scenes, Levels and Scene Persistence *(implemented)*

- A **Scene** is a `.scene` TOML file (diff- and merge-friendly) holding Objs and their components. Each Obj has
  an `id` that is unique in the file, and `parent` refers to it. Rotations are Euler degrees, applied the way Unity
  applies them. Components are subtables:
  - `[obj.camera]`, `[obj.light]` and `[obj.renderer]`, the last with a mesh reference and a material reference or
    inline material
  - `behaviours = ["Game.Spinner"]`, and `components = ["Game.Spin"]` for C# components; `[obj.enabled]` lists
    behaviours unticked in the Inspector, as `"Game.Spinner" = false`, which start disabled
  - `persistent = true`
  - a scene-level `[sky]`
  See `crates/voxear_engine/src/scene_file.rs`. Builds will use a binary form made by the content build.
- A **Level** is a `.level` file listing the Scenes it needs, as CookieJarTools' **LayerCake** loads them
  *(implemented)*. Its source and guide are in `Dev/CookieJar` (`Assets/CookieJarTools/LayerCake`,
  `Docs/LayerCake.md`). Each scene may be marked:
  - `active = true`: where new Objs go, and whose sky and post-processing the level uses. Unmarked, a level's first
    own scene is active; only a level with none of its own takes its base's.
  - `required = false`: a scene that fails to load is passed over rather than stopping the change.
  - `weight = 3.0`: what it counts for in a background load's progress, against the others.
  - `reload = true`: reloaded even when the previous level had it too.

  A level can **stand on** another (`stands_on = "Levels/World.level"`) for the scenes that are always there:
  managers, audio, the persistent UI. The base's scenes come first and stay loaded while the levels standing on it
  give way to each other, so nothing in them is torn down and built again. Hello's Day and Night stand on World,
  which holds the Environment.
- `vox assets` lists a project's assets and gives new ones a GUID.
- `Levels::load(level)` diffs the scenes loaded now against the scenes the level needs:
  - Scenes shared between the two levels **stay loaded** unless marked `reload`.
  - Missing scenes load.
  - Scenes the new level does not need unload (unless `LevelOptions::unload_rest` is off), and their content
    refcounts release.
- Sync and async are a choice per call *(implemented)*:
  - `Level.Load(level)` changes level at the end of the frame, reading everything then.
  - `Level.LoadAsync(level, options)` loads in the background while the game runs, then changes over at the end of
    the frame it finishes in, as LayerCake's `SceneLoader.Load`. It returns a `LevelLoad`, the change as it happens:
    - `Progress`, from 0 to 1 across every scene, each counting for its weight and scenes already loaded counting as
      done; it reaches 0.9 when loaded and 1 when changed over, as in Unity
    - `IsReady`, `IsDone`, `Error`, and the `Scenes` it brought in
    - awaiting it carries on once the level is in, and throws `LevelLoadException` if the change failed
    - `LevelLoadOptions`: `Straight` or `Held` (wait at `IsReady` until `Activate()`), `LeastTime` (a change takes at
      least this long, so a loading screen is seen), `UnloadRest`, `SetActive`, `TidyUp` (free what nothing uses
      once it is over) and `ReloadShared` (the scenes both levels have load again, as if each were marked `reload`);
      `LoadAsync(level, activate: false)` is the same as `Held`
  - **No handle needed** *(implemented)*: the change going on is `Level.Current`, so `Level.Progress` (1 when none
    is going on), `Level.IsReady`, `Level.Activate()`, `Level.Next` (the level coming in) and `Level.Error` read and
    drive it from anywhere, and a loading screen binds to them. They cost no more than reading a field. The same
    shape is meant for other APIs with one obvious thing in flight: the easy form reads it, and the handle stays for
    those who want it. Where the easy form costs more, its documentation says so.
  - **Single scenes** *(implemented)*, for games that want more say than levels give: `Scene.LoadAsync(scene,
    options)` loads one in the background alongside those loaded (`LoadTarget::Scene`, then `Levels::add_scene`),
    waiting at ready as a level does; `SceneLoadOptions` has `SetActive`, `Reload` and `Hold`.
    `Scene.ReloadAsync`, `Scene.Unload` and `Scene.SetActive` (both at the end of the frame), `Scene.Loaded` and
    `Scene.IsLoaded` (which ask the engine and make a list each time), and, as for levels, `Scene.Current`,
    `Progress`, `IsLoading`, `IsReady` and `Activate()`. A scene loaded this way raises `Level.SceneLoaded` too.
    The level stays the level: its next change unloads the scenes it does not want, these with them, unless that
    change has `UnloadRest` off.

    ```csharp
    var switching = Level.LoadAsync("Levels/Night.level", LevelLoadOptions.Held);
    await switching.Ready;            // everything is read in and waiting
    await FadeOut();
    switching.Activate();             // let it in
    await switching;                  // and it's there
    ```

  - **Events**, static so anything can listen without being handed anything: `Level.SwitchStarted`,
    `SwitchProgressed` (every frame while reading), `SwitchReady` (for a held change), `SceneLoaded`,
    `SwitchFinished` and `SwitchFailed`. `Level.Active` is the level loaded now, including one opened in the editor,
    `Level.ActiveScene` its active scene, and `Level.Current` the change going on. Only one change happens at a
    time; asking for another while one goes on gives back the one going, with a warning. Static events outlive a
    play-mode run in the editor, so listeners should unsubscribe in OnDestroy. When the scripts reload, listeners
    from their old build are dropped; listeners that subscribe in OnEnable and unsubscribe in OnDisable carry on,
    since a reload runs both.

  - **How it works.** A worker thread with its own reader works from the project folder or from bundles. It reads and
    parses every level, scene, prefab and material file the level needs, and prepares its models: parsing glTF,
    decoding images and building LODs. The main thread uploads the prepared models within a 4 ms budget per frame,
    then changes level from the texts already read, with no IO left to do. Anything already loaded is skipped. In
    Rust it is `Game::load_level_async`, `Game::load_status` and `Loads::set_allow_activation`; the code is in
    `crates/voxear_engine/src/loading.rs`.
  - Assets that behaviour fields name (`Prefab` and `Ref<T>` fields) are not preloaded, since they load on their
    own.
  - The editor adds and takes out a level's own scenes, and sets `active` and `required`, from the Inspector (see
    the Inspector for assets); `stands_on` and `weight` are still written by hand.
- **Scenes opened alongside** a level, additively, as Unity's Open Scene Additive (`Levels::open_scene_alongside`,
  by `AssetGuid`): the scene loads with the open ones, nothing unloads, and the active scene keeps its sky and
  post-processing. `Levels` remembers the scenes the level (or the scene opened on its own) asks for, so
  `opened_alongside` tells the others apart; opening the same level again, as the editor does after changing it,
  keeps them, and any other level or lone scene closes them. `Levels::close_scene` unloads one open scene,
  persistent Objs included in edit mode, and moves the active scene to the last one open when it was that one.
- **Scene Persistence:** Objs marked `persistent` (the `ScenePersistence` component) survive every level change,
  along with their children, like `DontDestroyOnLoad`. `obj.Persist()` will be the easy form in code.
  - **No duplicates on reload, unlike Unity.** Reloading the scene a persistent Obj came from does not create a
    second copy. The engine remembers which scene and id the survivor came from and skips it, so there is no "destroy
    myself if a copy exists" boilerplate.
  - **Only a running game keeps them.** In edit mode (`Engine::set_edit_mode`) persistent Objs unload with their
    scene like any other, so the editor opening another level, scene or prefab does not carry them along.
  - In the editor, the Inspector's **Persistent** box marks an Obj, as a step to undo, and saving writes it.
- From C#, `Level.Load("Levels/Night.level")` changes level after the current frame. Unloaded Objs stop rendering
  at once, and their behaviours get OnDisable and OnDestroy at the end of the next frame.
- Loading a scene is one lifecycle batch, so ordering guarantee 2 holds across the whole scene.
- **Objs created at runtime**, such as instantiated prefabs, belong to the level's active scene and unload with
  it, unless they are persistent. Objs marked `EditorOnly`, such as the editor's Scene camera, belong to no scene
  and level changes leave them alone.
- **The Levels panel** in the editor is LayerCake's window: every level (with its scene count and the level it stands
  on) and every scene in no level, to find by name, listed again when the Project changes files. Stopped, clicking a
  level opens it to edit (a loose scene opens on its own) and its play button opens it and plays. Playing, clicking a
  level changes to it through the scripts' `Level.LoadAsync`, so every event fires and the game behaves as it would in
  a build; the bar at the bottom follows any level change, whoever started it.

### Dimensions *(in the engine and the editor, with Portals between them, dungeons in their own, networked play, scripts and saves)*

A **dimension** is a world of its own in the one game: its own Block Worlds, sky, sun, post-processing and weather,
at coordinates of its own that may be the same as another's. Nothing in one is drawn, lit, heard, collided with or
streamed round in another. It stays one ECS world, so references between Objs hold as a player goes from one
dimension to another.

- **Which dimension an Obj is in** (`voxear_scene::dimensions`): its root's `InDimension(DimensionId)`, or with none
  the level's own, `DimensionId::LEVEL`, so every Obj made before dimensions is in the level's and nothing is written
  for it. `dimension_of` walks up to the root; `Dimensioned::of` works every Obj's out once for a system that asks of
  many, and keeps nothing where every Obj is in the level's. `Switched::in_dimension` and `only_in` count the Objs of
  every other dimension as switched off, so whatever already skips what is off skips them too.
- **The `.dimension` asset** (`AssetKind::Dimension`, `voxear_engine::dimensions`): a scene's Objs, lighting, `[sky]`
  and `[post]`, under a `[dimension]` table of its settings (`DimensionSettings`): a `kind` (Overworld, Dungeon,
  Caves) that sets good values for the rest, `sky` (none is enclosed: dark all round, no sun, clear), `weather`,
  `clock` (the level's, its own first Climate's, or none), `keep_loaded` and `instances` (one, or one for each place
  that opens it). `Game::make_dimension(asset, key)` spawns its Objs (`scene_file::spawn_objs`, which leaves the
  world's sky alone), puts their roots in a new `DimensionId` and keeps its surroundings; the same asset and key give
  the same dimension. `Game::let_go_dimension` destroys every root in it but persistent ones, which go back to the
  level's. A change of level lets every dimension go.
- **The current dimension** is the one the game is seen from (`dimensions::seen_from`: the editor Scene view's
  `ViewerDimension`, else the first game camera's). The world's `Sky`, `SunLook`, lighting, post-processing and
  `Weather` resources are always the current dimension's: `dimensions::update`, at the top of `Game::tick`, keeps the
  others aside (`Surroundings`) and swaps them in as the camera moves between dimensions, and sets
  `voxear_scene::CurrentDimension` for what is worked out once a frame for every view.
- **Drawing.** `scene::extract` takes the view's dimension from its camera, or for a view through a Portal from the
  far Portal (`Through::dimension`), and counts every other dimension's Objs as switched off: instances, lights, the
  sun (the first Directional Light of the view's dimension), seas, post volumes, water bodies, particles, smoke and
  mist. `ExtractedFrame::dimension` and `sees` carry it on. Each drawn world of blocks and terrain notes its
  dimension (`DrawnBlocks::dimension`, `terrain::Drawn::dimension`), and each view keeps only its own
  (`blocks::in_dimension`, `terrain::in_dimension`), for drawing, shadows and the GI's rays; the other worlds' pools
  stay on the GPU. Foliage of another dimension is not drawn but keeps what it built. Reflection probes and world UI
  panels are the current dimension's. A view that comes to see another dimension starts its sun's and lamps'
  virtual shadow pages, its kept shadows, sky tables, clouds and bounced light again, where their pages would
  otherwise come back a few a frame showing the last dimension's shadows; its picture's history stays, so walking
  through a Portal is no cut.
- **Physics.** One Jolt world: a body's layer given to the shim is its dimension times 32 plus its own layer
  (`voxear_physics::DIMENSIONS`, 1024 of them in Jolt's 16-bit object layers), and two dimensions never collide
  (`LayerPairs`). Rays and overlaps ask in one dimension (`PhysicsWorld::ask_in`, the query flags' high 16 bits),
  which the game sets to the current one each tick. An Obj moved to another dimension has its body made again there.
- **Streaming.** Each world without end is made round the places in its own dimension: the viewer where it is in
  that dimension, and the far sides of Portals that lead into it (`PortalExit::dimension`); a world with neither is
  left as it is, its streamer kept. `blocks::streamed`, `terrain::streamed` and the far haze are the current
  dimension's, and `blocks::made_round` asks of one dimension's worlds. Grown plants, block tints and terrains follow.
- **Portals between dimensions.** A Portal leads into another dimension when its `to` is a Portal there; going
  through puts the Obj in the far Portal's dimension (`put_in_dimension`, which gives an Obj under another an
  `InDimension` of its own where its parent's differs), and physics moves its body or character to the new layer in
  place (`PhysicsWorld::set_body_layer`, `set_character_layer`), keeping its speed. Only a Portal of an Obj's own
  dimension takes it. A camera whose subject is across a Portal in the subject's dimension looks from the dimension
  that Portal leads into (`ViewCarry`'s second field, `ViewCarry::dimension`); one whose subject is in another
  dimension with no Portal between them goes into the subject's. A view through a Portal draws the far Portal's
  dimension, with that dimension's sky, sun, post-processing and weather (`DimensionLooks`, which the engine keeps of
  every dimension but the current one, from their `Surroundings`) and no storms; where it is another dimension than
  the view it is seen in, it works out sky tables and sky light of its own (`PortalPass::dimension`,
  `Frame::own_sky`) in place of reading that view's. In a file a Portal names one in a dimension's file with
  `into = { dimension, portal }` (`DimensionLink`, kept on the Obj as `PortalInto`). Of the Portals into a dimension
  loaded for them (a `PortalInto` or a dungeon's gate), only the nearest a camera or a camera's subject of its own
  dimension within `PortalQuality::dimension_distance` (24 m, `[portals] dimension_distance`) is open, a little longer
  once open (`DIMENSION_KEPT_PAST`); `find_exits` notes it (`active_into`) and makes far sides of no other such Portal.
  `Game::link_dimensions` first lets go every dimension made on demand but the open Portal's and the current one, so
  no more than one is ever loaded, then makes the open Portal's (`make_dimension`, or `make_dungeon_dimension`),
  links the two (the far one leading back where it led nowhere), and lets a dimension made so go once nothing has
  needed it for its `keep_loaded` seconds: not current, and no far side being made into it.
- **Dungeons in dimensions of their own.** A `[dungeon]`'s `place` is `own_dimension` (the default) or `in_the_land`.
  Own dimension, `plan` lays out its gate alone (a floor graph of the landing): the entrance sited from the land, a
  grand stair down and the landing, built into the land as before, its reach shrunk to the gate's
  (`Dungeon::reach`). `dungeons::stand_gates` stands an engine-made Portal (`DungeonGate`: the world, the structure,
  the site) in the middle of each gate's landing within 160 m of where the game is seen from, its sill half a block
  under the floor so whole and half floors cross it, and takes away those well past. Its dimension is made when it is
  the open Portal (`Game::make_dungeon_dimension`): `voxear_terrain::blocks::dungeon::in_rock` plans the dungeon on
  flat rock (`Ground::flat`, no sea, rivers or caves; `plan_in_rock`, a sinkhole at the top, `floors_at` the site's
  floors and up to `MOST_FLOORS`), fills whole chunks of rock round it, cuts a hall under a rock roof over the
  sinkhole, builds the dungeon into it a tile of columns at a time with the same builder, drops chunks carved all to
  air (the renderer's sight walk takes a kept chunk without faces for solid), and lights two fires by the Portal back
  out. The engine puts that map in a Block World of its own (the land's file and numbering, no generator, its look
  copied; `DungeonInside` keeps the layout) in a dimension of kind Dungeon, or one made from the dungeon's
  `dimension` file, keyed by the world, structure and site, with a Portal back out (`DungeonWayOut`). An enclosed
  dimension's post-processing has its height fog off: it thickens with depth under the level's ground and fills a
  deep dungeon. Edits read from a `.blocks` file of a version before 4 (`edits::VERSION`) lose the changes in the
  spaces and ways of a dungeon that was under the land (`dungeons::drop_old_dungeon_edits`, the dungeons planned in
  the land again to find them; `BlockEdits::retain_blocks`).
- **In the editor** (`voxear_editor::editor::dimensions`, `dimension_views`, `dimension_inspector`). A `.dimension`
  opens as a scene does: `Levels` loads it as a scene of its own kind (`OpenDimension`: its dimension and its
  settings), spawning its Objs with `spawn_objs` into a dimension made for it (`file_surroundings`, as
  `make_dimension` does), and saves it back as a `DimensionFile`, its settings over its Objs. Closing it lets its
  dimension go. Objs made at run time go into the scene of their dimension (`adopt_runtime_objs`): the active scene
  for the level's, a dimension's own file, or none for one made by code, which is not saved; each frame
  `keep_scene_dimensions` puts each scene's roots in its scene's dimension, so moving an Obj between headers in the
  Hierarchy moves it between dimensions. While another dimension is current, setting the level's lighting goes to
  the level's kept surroundings (`level_aside`, `level_back`). Each Scene view's camera is in the dimension it shows
  (its own `InDimension`), so each view draws one; the one in use sets `ViewerDimension` as soon as it changes, and
  keeps a camera place for each dimension. Gizmos, icons and clicks are of the view's dimension (`ViewCamera::dimension`,
  `Switched::in_dimension`). A Portal's Leads To may pick `Pick::Portal`, a Portal of a dimension's file read from it
  or, where open, from its Objs, which sets `PortalInto`; Go Through finds the far Portal (`dimension_views::far_portal`:
  its `to` in another dimension, its `into` in an open file, or the level's Portal whose `into` names it). Dungeon
  gates stand in edit mode too (`stand_gates`, which takes a gate away only once every place in its own dimension is
  well past it, so one seen from inside its dungeon stays); Open Dungeon calls
  `make_dungeon_dimension` and links the gate and the way out both ways. The calls are `dimension.*`,
  `obj.move_to_dimension` and `dungeon.open`; `dungeons::gate_at` finds a dungeon by its site without a gate standing.
- **Networked** (`net::dimensions`, the game's part in `game::net_dimensions`). A server or host has a place for
  each player, their first owned Obj in its dimension (`net::player_places`): every world of blocks without end
  streams round each player in its own dimension (near ground alone where no camera is, so a dedicated server needs
  none), dungeons' gates stand round each, and `find_exits` opens one Portal into a dimension loaded for it for each
  player (`PortalExits::for_players`, `portals::open_for`) beside the one for where the game is seen from, so the
  one-dimension limit is each player's; `link_dimensions` keeps what `net::dimensions_needed` says. Each player has
  the level's dimension, their own Obj's and the far dimension of the Portal open for them or of any other open
  Portal near them into one already made; the game describes each made dimension every frame (`net::describe`,
  `DimensionWhat`: a `.dimension` asset's GUID and key, or a dungeon's gate, from `DungeonFrom` on its rock world),
  and each one new to a player is named to them once (`Message::Dimension`) as a number on that connection, 0 being
  the level's, and let go when no longer theirs (`LetGo`). Shared Objs keep their dimension (`Tracked::dimension`):
  `Spawn` carries its number, an Obj goes to a player only in a dimension they have, its range within it, and one
  gone into another dimension is `Crossed` for the tick, put on as that tick is shown (`settle_client`); a player
  without that dimension gets `Despawn { gone: false }`, which leaves a placed Obj be, unbound. Players' machines
  carry through Portals only what they run or predict (`net::moves_here`); with shared authority they send
  `Crossed` for their own, which `check_crossings` takes where an open Portal into that dimension stands within 8 m
  of the Obj, and else answers with where it is. As a dimension is named, the game is asked for its edits
  (`take_edits_wanted`): every world of blocks of the dimension in an order both ends agree on (the level's by
  their scenes' places, a file's by its paths, a dungeon's rock last), its changes as saves keep them (`all_changes`
  for a world without end, else from `BuiltBlocks` or its base), cut into pieces of about 16 kB before packing,
  nearest the place the player comes in first, each `VXBLOCKS` with the blocks numbered at run time
  (`Message::Edits`), sent within half the connection's budget, then `EditsDone`. The machine finds or makes the
  dimension (`dimensions_to_make`, `make_named`), renumbers and makes each piece (`blocks::take_in`: columns made
  now take the blocks, the rest go with the world's pending changes), and answers `Ready`; until then its Portals
  into the dimension stay shut (`edits_in`) and the server takes none of that player's Objs through
  (`may_cross`). The level's edits go the same way once a player has an Obj of their own.
- **Scripts** (`voxear_engine::dimension_scripts`, `Dimension`, `DimensionInstance` and `Dimensions` in Voxear.Core)
  reach dimensions through `kind_value` and `kind_text` as `ComponentKind::Dimension`, a dimension travelling as its
  handle in the place of an Obj: its number, and above it its serial (`Made::serial`), so a handle kept past its
  dimension's going is never taken for a later one with the same number (`Dimensions::handle`, `from_handle`; 0 is
  the level's). Moving an Obj into a dimension made, its `KeepLoaded`, its sky, clock and weather are answered at
  once; making one from its file or a dungeon's site, and letting one go, are asked (`DimensionAsks`, an ask for the
  same thing still waiting being the same ask, as C# calls each text twice) and done by `Game::serve_dimension_asks`
  right after scripts run, a script polling how it went the next frame. `DimensionInstance.Use()` asks every call that
  takes a place of one dimension: it sets `CurrentDimension` and the physics' `ask_in` until disposed, and
  `dimensions::update` sets both again each tick anyway. `instantiate` in `voxear_scripting` and `Portal.Create` put
  a new root in the current dimension.
- **Saves** (`voxear_engine::dimension_saves`). A dimension's worlds, Foliage and saplings are captured in the bytes
  `Blocks.CaptureEdits` makes (`voxear_scripting::blocks::capture_edits`, `apply_edits`), with services lent for that
  dimension alone (`OneDimension`): each keyed by its path in the dimension's file, or `dungeon` for a dungeon's rock.
  `apply_edits` touches only Objs the lent services give a key, so one dimension's put back leaves the others' and the
  level's alone. `DimensionEdits` keeps them by `DimensionName` (asset and key) when a dimension is let go, and
  `make_dimension` and `make_dungeon_dimension` put them back; `capture_all` writes every dimension's, made and let
  go, as one `VXDM` entry for `SceneState` (a mark, a version, and per dimension its asset, key and bytes), and
  `apply_all` reads it back. `SceneState` also keeps, by save keys, the Objs at the top of the hierarchy in other
  dimensions (`ELSEWHERE`), each moved back after its dimension is made, and each dungeon's `DungeonStages` entry
  beside its site. A world without end's changes are all its changes from its ground
  (`blocks::endless_changes`, its streamer's base and `pending`), and are put back into the chunks made now and the
  rest into `pending` (`put_endless_changes`), through two services every host lends.
- **Dungeon stages.** `DungeonStages` holds each dungeon's stage and cleared flag by its site (`DungeonSite`: its
  world, structure and site); `make_dungeon_dimension` plans `floors_at_stage` floors. `dimension_scripts::grow`
  refuses while a camera or a character is in the dungeon's dimension, and otherwise lets the dimension go so it is
  made again grown. In rock, `plan::place_floor` lays each floor's way down where and as large as the boss's arena
  would be, and `as_way_down` makes it the shaft once the floor is laid, so a floor is laid the same whether it is
  the last or one is grown under it. `DungeonGate::key` is a fixed FNV-1a hash, as saves keep it.
- **Everything else.** Sound is heard only from the current dimension's sources, off its walls. Rain and snow fall
  in the dimension seen. The level's clock is its first Climate in the level's dimension; it turns the first sun of
  each dimension on the level's clock, and a dimension with its own turns its own. Water, trees, saplings, biomes
  and scripts' block calls ask the current dimension's worlds; a block mob walks its own dimension's, and a dropped
  item falls onto its own's.

### Prefabs *(implemented: nesting, variants, overrides, Instantiate; inspector editing planned)*

A **Prefab** is a `.prefab` file: Objs written exactly as in a scene, with one root.

**Easy.**

```csharp
private Prefab enemy;

protected override void Awake()
{
	enemy = Prefab.Load("Prefabs/Enemy.prefab");     // once; loading again is free
}

protected override void Update()
{
	var copy = enemy.Instantiate(spawnPoint, Quaternion.Identity);
	copy.GetBehaviour<Enemy>()!.Target = player;      // its Awake and OnEnable have already run
}
```

`Instantiate` works like Unity's:
- Every new behaviour gets Awake, then OnEnable, before it returns, in batch order: Awake on all of them first, by
  execution order and then creation order.
- Start comes at the end of the current phase, before the next Update.
- `Instantiate(position, rotation)` places the root in world space and keeps the prefab's scale.
- `Instantiate(parent)` keeps the root's local placement under the parent.

Also from C#:
- `obj.AddBehaviour<T>()` runs Awake and OnEnable before returning, like AddComponent.
- `obj.GetBehaviour<T>()` and `TryGetBehaviour<T>(out ...)`.
- `obj.Destroy()` destroys the Obj and its children at the end of the frame.

In Rust:
- `Game::instantiate(path, parent, placement)`, or `Content::prefab` and then `Engine::instantiate` with a loaded
  template.
- `Engine::add_behaviour`.

**In scenes.** An Obj with `prefab = "Prefabs/Lamp.prefab"` is an instance:
- The prefab's root takes the instance's id and parent.
- It also takes whatever else the instance writes: name, position, rotation, scale, camera, light, renderer and
  `persistent`. Behaviours listed on the instance are added to the root's.
- `[obj.overrides."<path>"]` changes Objs inside the prefab, layering only the fields written, the same way
  `[post]` layers onto a preset. A path is an Obj's id in the prefab, so `2`, or `3/2` inside a nested prefab.
- Overrides cannot change `id`, `parent` or `prefab`, and typos are errors.

```toml
[[obj]]
id = 5
name = "Cyan lamp"
prefab = "Prefabs/Lamp.prefab"
position = [2.5, 0.6, -0.5]
light = { type = "point", color = [0.25, 0.85, 1.0], intensity = 6.0 }
[obj.overrides.2.renderer.material]
emissive = [1.25, 4.25, 5.0]
```

**Nesting and variants** need nothing extra:
- A prefab can contain instances of other prefabs. Expansion is recursive, and a prefab that contains itself is an
  error that names it.
- A **variant** is a prefab whose root is an instance of another prefab, carrying its overrides and any children it
  adds. Changes to the base flow through to every variant.

**Saving.** A scene saves each instance as an instance: what differs from the prefab is written as instance fields
and overrides, and Objs inside instances are not written on their own.
- Every Obj from an instance carries `FromPrefab`, which names the outermost instance and the Obj's path inside it.
  The instance root also carries `PrefabInstance`.
- Not saved yet: Objs deleted inside an instance, and cameras, lights or renderers removed from one. Both come back
  from the prefab on reload, until the editor adds "removed" overrides.

**Loading.** `Prefab.Load` expands the prefab once and loads its meshes and materials into a template. Every
`Instantiate` after that only creates entities, so spawning bullets costs no file or GPU work. `Prefab.LoadAsync`
loads in the background the same way levels do, and awaiting it gives the prefab:
`var boss = await Prefab.LoadAsync("Prefabs/Boss.prefab");`.

**Awaiting in scripts.** Voxear.Core installs a main-thread `SynchronizationContext`, as Unity does. A continuation
after any await (a load, `Task.Delay`, a web request) runs on the main thread at the start of the next frame, before
the `First` stage, where it can touch Objs. `async void` lifecycle methods work too: `protected override async void
Start()`. An exception thrown after an await is logged against the frame, never lost.

**Null dereferences.** Every entry point Voxear.Core gives the engine catches what C# throws and logs it, including
the `NullReferenceException` of a null dereference. On Linux and macOS .NET raises that one from inside its `SIGSEGV`
handler, on the thread's alternate signal stack. Rust gives its threads an 8 KiB stack, which that handler overflows,
so `voxear_scripting` gives each thread a 64 KiB one before its first call into C# (`signals.rs`).

### Behaviour fields *(implemented)*

Scenes and prefabs set behaviour fields, as Unity's inspector does. Values are written per behaviour type, so an
instance or override changes one field at a time:

```toml
[[obj]]
id = 11
name = "Fireflies"
behaviours = ["Hello.FireflySpawner"]
[obj.fields."Hello.FireflySpawner"]
firefly = "Prefabs/Firefly.prefab"        # a Prefab field: loaded with the Obj
rare_firefly = "Prefabs/RareFirefly.prefab"  # a Ref<Prefab> field: loaded when asked
rare_chance = 0.1
```

```csharp
public sealed class FireflySpawner : Behaviour
{
	[SerializeField] private Prefab firefly;
	[SerializeField] private Ref<Prefab> rareFirefly;
	[SerializeField] private float rareChance = 0.1f;
	public float Interval = 0.25f;                   // public fields need no attribute
}
```

**Which fields.**
- A field can be set when it is public, or private with `[SerializeField]`, and is neither readonly nor
  `[NonSerialized]`.
- Names match ignoring case and underscores, so scenes use snake_case like every other key.

**When.** Values are set just before the behaviour's Awake, which is when Unity has finished deserialising too. A
behaviour with field values always gets Awake dispatched, even if its type does not override it.

**Types:**
- numbers, `bool`, `string` and enums (by name or number)
- `Vector2`, `Vector3` and `Vector4`
- `Quaternion`: Euler degrees like transforms, or four components
- `Color`: hex as a design tool writes it, `"#ff8800"` or `"#ff880080"` with alpha, or three or four numbers from 0 to
  1. The Inspector shows a swatch that opens the colour picker, then red, green and blue to type; alpha keeps what the
  script or scene gave it. A C# component's `Color` is edited the same way while playing.
- arrays and `List<T>` of any of these
- **`Prefab`** and **`Sound`:** a direct reference, loaded with the Obj, before Awake.
- **Component fields:** a field of an engine component reached through an Obj, as `AudioSource` is (the internal
  `IObjComponent`), takes an Obj that has one. The catalog describes it as `{ kind = "component", name }`, the
  Inspector's picker offers only Objs with that component, and a scene saves the Obj, as for an `Obj` field
  *(implemented)*.
- **`LevelAsset`** and **`SceneAsset`:** a level or scene of the project, picked in the Inspector from the project's
  levels or scenes or dropped there from the Project, and handed to `Level.LoadAsync` or `Scene.LoadAsync`. They
  hold the GUID or path and read nothing until the level or scene loads, so a field never needs a path typed in a
  string *(implemented)*.
- **`Ref<T>`:** a lazy reference, like an Addressables AssetReference. It holds the path or GUID, and
  `rareFirefly.Load()` loads it when the game first needs it. `T` is any `IAsset<T>`, which `Prefab` and `Sound` are
  today.
- **`Obj`:** another Obj in the same scene or prefab, like dragging a GameObject into a field. It is written as its
  id or path, and arrays of them work too:

  ```toml
  lamps = [{ obj = 3 }, { obj = 5 }]   # Objs 3 and 5 in this file
  bulb = { obj = "9/2" }               # Obj 2 inside the prefab instance 9
  ```

  - **Inside a prefab**, references point at each instance's own copies: the Lamp prefab's `Pulse` names its bulb as
    `{ obj = 2 }`, and every lamp pulses its own. This holds through nesting and variants.
  - **References stay inside their file**, because nothing else is sure to be loaded with it (Unity has the same
    rule across scenes). A reference to an Obj that is not in the file is an error that names both.
  - **Saving** writes each reference back as an id or path in the saved file, following any renumbering. A
    reference to an Obj that is not being saved becomes `{}`, which loads as `Obj.None`.
- **Behaviours and interfaces:** a field of a behaviour type (`Spinner leader`) or an interface (`IDamageable
  target`) is written as the Obj it is on, `{ obj = 2 }`, and gets that Obj's first matching behaviour. Every
  behaviour in a scene or prefab exists before any Awake, so the reference is always there to find. In Hello,
  Spinner B follows Spinner A this way.
- **Nested types:** a `[Serializable]` class or struct is written as a table of its own fields, by the same rules,
  so lists of settings read naturally. Warnings name the exact value that did not fit, such as
  `GameManager on Game Manager: cycle[1]: Seconds`.

  ```toml
  fields."Hello.GameManager" = { cycle = [
      { level = "Levels/Night.level", seconds = 5.0 },
      { level = "Levels/Day.level", seconds = 5.0 },
  ] }
  ```

  A table with only an `obj` key, or only an `entity` key, is always read as a reference, so those names are
  reserved inside nested types.

**Mistakes are reported, never silent:**
- Field values for a behaviour the Obj does not have are an error that names the Obj.
- A field name the type does not have, or a value that does not fit, is a warning naming the behaviour, the Obj and
  the field. The field keeps its default.

**Saving.** Scenes save field values as they were loaded. Instances save only the fields that differ from the
prefab. Values that scripts change at runtime are not written back. The editor's inspector will edit the saved values
directly.

**Not yet supported:**
- Dictionaries, and polymorphic values (a field of a base class holding a subclass), which Unity's
  `[SerializeReference]` covers.
- A Roslyn suppressor for warning CS0649, which fires on `[SerializeField]` fields because the compiler cannot see
  the engine set them. Until it exists, game projects turn that warning off, as Hello's `.csproj` does.

## Saves *(implemented; pictures planned)*

A game's saves, from `Voxear.Save` in C#. The work is split where it is cheapest: C# knows the values and their
types, so it takes them apart and puts them back; Rust knows files, so it keeps the slots and writes them safely.

- **Slots** (`voxear_scripting::saves`, `SaveFolder`): each slot is one file, `<slot>.save`, in the game's save
  folder. The host sets the folder with `ScriptRuntime::set_saves`: a build uses `Saves` beside its `player.log`,
  under the company and product names of its profile (`player::save_folder`); the editor and `vox run` use the
  project's name without a company, which is where a build whose profile names neither lands too. Names are file
  names on Linux and Windows alike (letters, digits, spaces, `-`, `_`, `.` and brackets, no device names, at most 64
  characters), matched ignoring case on both, as Windows matches files.
- **The file:** a 40-byte header (`VOXSAVE\0`, the file format, when it was written, the three parts' lengths and
  a CRC-32 of them), then three parts: *info*, JSON that C# writes about the save (its format, its top type, its
  version and summary); *picture*, a PNG for load menus, empty until the engine takes one; and *data*. Listing slots
  reads only each header and info. Reading the data checks the length and the CRC, so a cut-short or changed file is
  refused as damaged rather than read as nonsense.
- **Writing:** the bytes go to `<slot>.save.writing`, are synced to disk, and are renamed over the slot's file,
  which replaces it in one step on both systems; on Unix the folder is synced too, so the rename itself lasts. A
  crash or a full disk at any point leaves the save before. Writes queue on one `save writer` thread and run in
  order, each with a ticket that C# polls; every read, list and change waits for the writes queued before it, so a
  script always reads what it last wrote, and dropping the `ScriptRuntime` waits for them all, so quitting right
  after a save keeps it.
- **Native calls** (API 28): `save_write`, `save_wait`, `save_read` (a part, with the file kept between the call
  that asks its length and the one that copies it, so it is read once), `save_change` (delete, copy, rename,
  exists) and `save_info` (the slots, the folder, the default format, the last failure's message). Failures are
  numbers below 0, one per `SaveError` kind. `save_key` and `save_obj` turn Objs and assets into keys and back
  through `ScriptServices::obj_key`, `obj_by_key` and `asset_guid`.
- **Values** (`Voxear.Saving`): C# turns values into a `SaveNode` tree (null, bool, integer, float, text, bytes,
  list, table), and a `SaveFormat` turns the tree into bytes: binary (`VSB` and a version byte, then every name and text once in a table at
  the start, then tagged values, zigzag varints, floats in four bytes when that is exact), the default in builds,
  or indented JSON, the default in the editor and `vox run`. The info names the format, so a save always reads
  back with the one that wrote it, and a game's own formats, found by type like converters, read the same way.
  Migrations and converters see the tree, never bytes, so they work the same in every format.
- **The walk** (`SaveWriter`, `SaveReader`): a converter for the type comes first (added in code, then found in
  the game scripts, then the engine's own for vectors, quaternions, colours, matrices, dates, times and GUIDs);
  then plain values (enums by name); then the engine's things (an Obj as `<scene GUID>:<ObjPath>`, from
  `Levels::place_of`, so it is found in a later run while its scene is open; a behaviour that another value points
  to as its Obj; any asset as its GUID, which every `IAsset` type gives through its internal `AssetGuid` (a
  `save_key` kind each: prefabs 2, sounds 3), and reads back through its `Load`; `Ref<T>` as the GUID of what it
  names); then dictionaries (a table when keys read as text, else
  `[key, value]` pairs), collections and arrays; and then a type's members: public fields, `[SerializeField]`
  private ones (readonly too), and public settable properties, init-only ones included, less `[NonSerialized]`,
  `[DontSave]` and delegates. A behaviour at the top of a save is its fields, read back with `ReadInto`. A value
  whose type differs from its field's records `$type`; a class reached twice is written once with `$id` and then
  as `$ref`, so sharing and cycles survive. Classes are made with their constructor that takes nothing, or without
  one for records, so members a save lacks keep their initial values. A value that does not fit warns, naming
  where it is, and keeps its initial value, so one bad value never costs a player the rest of the save.
- **Versions:** a type marked `[SaveVersion(n)]` writes `$version` in its table, and its static `[MigrateFrom(k)]`
  methods (or `Save.AddMigration<T>`) change a table from version k to k+1 before it is read, one step at a time,
  top-down, so a nested type migrates by its own version after its holder's. A table from a newer version than its
  type's is refused with `SaveError.NewerVersion`.
- **Easy and advanced:** `Save.Write(slot, data)` and `Save.Read<T>(slot)` need nothing set up; `Read(slot,
  fallback)` and `TryRead` never throw. `Save.Write` waits for the disk; `WriteAsync` takes the values apart at
  once and leaves only the disk to another thread, as a `SaveWrite` to await. `SaveFile` keeps several named parts
  in one slot, with its own format, summary and version, and `Save.Slots` reads only the headers.
- **Saves of the scene** (`SceneState`, `Save.WriteScene`, `Save.LoadScene`): the open scenes as the player
  left them, gathered from marks rather than a class of the game's own. `Capture` asks the engine (`save_scene`,
  `ScriptServices::scene_state`, API 29) for the level's GUID, the Objs scenes loaded that are gone
  (`Levels::gone`: their entity is dead, being destroyed, or waiting in the script call's destroys, or under one
  that is), and the root of each copy scripts made from a prefab: `spawn_prefab` gives every Obj of a copy
  `Spawned { prefab, root, index }`, its index in the prefab's order. Then it walks every live behaviour and keeps
  the members `[Saved]` marks (`SceneMembers`: marked fields and properties of any visibility, or, on a marked
  class, what `SaveMembers` keeps), each by its Obj's key, its class, and which of that class on the Obj it is.
  A copy's Obj has the key `spawned:<root entity>/<index>`, good for one run only, so the state numbers its
  copies and writes `spawned:<number>/<index>` (`SpawnedKeys`), in its own records and in any value pointing at
  one. `LoadAsync` loads the level again with `ReloadShared`, so every scene is fresh, then `Apply` destroys the
  copies there are, destroys the gone Objs, makes each copy again under its parent (a copy's parent first),
  placed as it was, and fills the marked members, with the numbers pointing at the new copies. The continuation
  runs before the reloaded scene's Awake, so its behaviours start with what was put back, and
  `Save.IsLoadingScene` stays true until the end of that frame, for spawners to skip their first spawn.
  `SavedTransform` is a behaviour with one marked property, its Obj's transform.
- **Planned:** C# components kept in a save of the scene; a picture of the game with each save; a store interface
  for cloud saves (Steam's, with the platform API); and a Saves window in the editor.

## Content (assets, Bundles, loading)

This is the only way to load assets. It replaces Addressables and fixes the build pain by making bundling automatic.

**Authoring.**
- Every asset has a stable GUID in a sidecar `.meta` file, for example `Ship.glb.meta`. Moving a file together with
  its `.meta` keeps its GUID, and a copied file and `.meta` get a fresh one *(implemented in `voxear_assets`)*.
  The project's own `Docs` folder, VoxDocs' pages and their pictures, is documentation rather than content, so
  its files are not assets and never ship.
- The `.meta` also keeps the asset's import settings, as Unity's do, in a table named for its kind: a model's
  `[model]` holds its units and scale, where its normals and tangents come from (the file's, or calculated by a
  smoothing angle), whether it gets LODs and uses its own materials; a picture's `[texture]` its largest size and
  whether a build compresses it, used where a model reads it. Only settings that differ from the defaults are
  written, and a copy keeps them. The importers read them through the same callback as the model's other
  files, so the editor, a game run from the project and a content build import alike, and a build's cook key
  covers them. Applied in the Inspector, they import the model again behind the mesh and material handles it had
  (`Renderer::reupload_model`), so every Obj, undo step and preview drawing it shows the change, and a placed part
  still where the model put it follows it *(implemented)*.
- Files come in as Unity's do *(implemented)*. One dropped on the editor's window from outside is copied into
  the folder under the pointer in the Project panel, or the folder it shows, numbered if its name is taken, with
  a `.meta` dropped beside it following it. winit passes drops on X11, Windows and macOS but not on Wayland, so
  there the editor binds a data device for each seat on winit's own connection, in an event queue of its own, takes
  drags carrying `text/uri-list`, and hands the window the drag's position as the pointer moving and the files as
  dropped files (`wayland_drops.rs`, with smithay-client-toolkit, which winit already uses). When the window gets the
  focus back the editor compares the project's
  files with when it last looked: files that came or went show in the Project panel, and a model in use whose
  file, `.meta`, buffers or pictures changed is imported again. With the same parts it goes behind the handles it
  had; with others, as after a re-export that added a mesh, it is uploaded anew, the Objs drawing it move to the
  new parts by name, and the old model stays loaded for the undo steps that may still draw it.
- Files reference assets by GUID, optionally with a part inside the asset: `9f2c…#mesh0.0` is a mesh inside a model.
  Hand-written files may use project paths instead, which are resolved on load.
- In code, a field of type `Ref<Mesh>`, `Ref<Material>`, `Ref<Level>` and so on is all a developer writes. The
  editor's object picker fills it in.

```csharp
[SerializeField] private Ref<Prefab> enemy;             // set in the scene as a path or GUID

var copy = enemy.Load().Instantiate(spawnPoint, Quaternion.Identity);  // implemented: loads on first use
var mesh = await meshRef.LoadAsync();                     // planned: async
using var handle = Content.Load(meshRef, Priority.High);  // planned: explicit lifetime and priority
```

**Content build** *(implemented: steps 1–3, 5, and cooking models with compressed textures; step 4 planned)*. It runs alone
with `vox content build`, before `vox run --bundles` and `vox render --bundles`, and will run before every player
build. Its code is in `crates/voxear_engine/src/content_build.rs`, and the bundle format and reader are in
`crates/voxear_assets/src/bundle.rs`.

1. **Walk the dependency graph from every root.** Roots are what a game can ask for by name: every level, every
   prefab, every UI document (`.vui`), and every asset a behaviour field names.
   - A field's asset is a root of its own because `Ref<T>` loads it separately. A `Prefab` field is treated the same
     way, so its bundle opens at the Obj's Awake.
   - Dependencies come from the files: a level's scenes, the prefabs, meshes and materials that scenes and prefabs
     use (overrides included), and the textures a model names. Files a model reads that are not assets, such as its
     `.bin` buffers, are packed with it, and so are the `.vss` sheets a UI document names, which it reads by path in a
     built game as it does from the project.
   - `[content]` in `voxear.toml` adjusts the roots with path patterns (`*` within a folder, `**` across
     folders):

     ```toml
     [content]
     include = ["Textures/Icons/**"]   # loaded by paths the build cannot see
     exclude = ["Prefabs/Debug/**"]    # test and debug content stays out of builds
     ```

     Excluding stops an asset being a root of its own. One that a shipped scene still uses, or names in a behaviour
     field, ships anyway, so a build never loses what it needs.
   - **`[ContentRoot]`** *(implemented)* names what code loads by a path the build cannot see. It takes paths,
     GUIDs or the same patterns, and goes on a class, struct, method, field, property or the assembly:

     ```csharp
     [ContentRoot("Prefabs/Bosses/**")]
     public sealed class BossSpawner : Behaviour
     {
         private void Spawn(string boss) => Prefab.Load($"Prefabs/Bosses/{boss}.prefab").Instantiate();
     }
     ```

     Like a field naming an asset, a content root ships even when `exclude` matches it. The build loads the game's
     scripts to read the attributes, lists each root with the type or member that declares it, and warns about a
     pattern that matches no asset, which is usually a typo.
2. For each asset, compute its **usage set**: the roots that can reach it. Assets no root reaches are left out, and
   the build lists them.
3. **Group assets by identical usage set.** Each group is a bundle. Loading any root then loads exactly the bundles
   whose usage set contains it, and nothing it does not need. Shared assets between levels end up in their own
   bundles automatically. In Hello, the Day level opens its own bundle and the Environment bundle it shares with
   Night. Night opens its own, the shared one is already open, and the firefly bundle opens only when the spawner
   loads its prefab.
4. **Refine the sizes.**
   - A group over `split_above_mb` (64 MB by default) splits into several bundles with the same roots, so a patch or
     download touches less. Assets themselves never split.
   - A bundle under `merge_below_kb` (16 KB by default) merges into one whose roots include all of its own.
     Whenever any of its roots loads, that bundle opens anyway, so the merge saves a file at no cost. It picks the
     host with the fewest roots, then the smallest. Hello goes from 7 bundles to 3 this way.
   - Both limits are set under `[content]` in `voxear.toml`, and 0 turns merging off.
   - *Planned:* large streamable data such as texture mip tails and audio streams in bundles of their own, so they
     stream independently.
5. **Write bundles and a catalog.**
   - A bundle is a header followed by each file, compressed when that saves space: with LZ4, quick to load, by
     default, or Zstd, smaller, or not at all (`[content] compression`, which a build profile can change; the
     catalog notes each file's codec). Cooked models are stored as
     they are, since they compress their own GPU data (below). A bundle is named after a hash of
     its bytes, so a rebuild that changes nothing writes nothing, and bundles no longer listed are deleted.
   - The **catalog** (`catalog.bin`) maps each asset's GUID and path to its bundle, offsets and sizes. It also
     lists each bundle's usage set and the bundles it depends on. It is TOML inside Voxear's own wrapping
     (`crates/voxear_assets/src/packed.rs`): Zstd, then XORed with a SplitMix64 keystream salted by the bytes'
     own hash, so no path can be read from a build and an unchanged catalog wraps the same. `vox content build`
     prints what it holds. A `catalog.toml` from an older build still reads.
   - **Nothing ships in its source format**, as asset licences usually ask. Models and pictures are cooked
     (below), sounds keep their encoded stream inside the same wrapping (a WAV is LZ4- or Zstd-compressed
     first), and only development builds may store bundles uncompressed (`compression = "none"` becomes LZ4
     otherwise). This is obfuscation, not encryption.
   - **Models are cooked**: stored ready for the GPU in Voxear's own format (`crates/voxear_render/src/cooked.rs`).
     - A cooked model holds its meshes with their LOD chains, its textures, its materials and its node layout.
     - **Its GPU data is one payload**: every vertex, index and texture mip, 16-byte aligned, compressed with
       **GDeflate** in 64 KB tiles that each decompress on their own. The GPU decompresses all of a model's tiles
       at once where the driver offers `VK_NV_memory_decompression` (`vox doctor` lists it as GPU decompression),
       and the loading thread decompresses them otherwise. Data that does not compress ships raw. The encoder is
       Microsoft's GDeflate code from DirectStorage, through the `gdeflate` crate. The cross-vendor
       `VK_EXT_memory_decompression` takes the same data, and follows once ash has bindings for it.
     - **Textures are compressed**, to a quarter of RGBA8's GPU memory and bundle size: BC7 for colour, and BC5 for
       normal maps. Shaders rebuild a normal's Z from X and Y, so BC5's two channels are enough. Mips are built on
       the CPU before compression, averaged in linear space so they do not darken. Textures whose sides are not
       multiples of 4 stay RGBA8. The encoders (`crates/voxear_render/src/texture_codec.rs`) are Voxear's own and
       simple: BC7 uses mode 6 with endpoints fitted along each block's principal axis, then refined by least
       squares. Hello's textured pyramid renders within 13 levels of its source (71 dB).
     - Loading one is a read and an upload, with no glTF parsing, image decoding or LOD building at runtime, in
       `Content` and in background loads alike. The upload is **one submission**: decompress the tiles into a
       scratch buffer, then copy every mesh into the shared buffers and every mip into its texture. RGBA8 textures
       carry their mips too, made at cook time, so nothing is generated on load. GPU and CPU decompression give
       byte-identical frames.
     - The model's buffers and images are baked in, so they do not ship separately.
     - Cooks are cached in `.voxear/ContentCache`, keyed on a hash of every file the model reads plus the format
       version. An unchanged model is never cooked twice, and unused cooks are pruned.
     - Hello renders from cooked bundles within 13 levels of its source files, the difference being BC7.
     - *Planned:* the other BC7 modes for sharper colour, and BC6H for HDR textures.
   - **Pictures used on their own** (material maps, cookies, shader properties, lookup tables) are cooked too
     (`crates/voxear_render/src/cooked_picture.rs`): their import settings applied, then BC7 with CPU mips, or BC5
     for one the shipped content uses only as a normal map. The build learns each picture's use from the key that
     names it (`normal_map`, `metallic_map` and so on). One left uncompressed ships its RGBA8 pixels, and one
     shaped as a lookup table keeps them exactly. Their cooks are cached beside the models'.
   - Other assets (levels, scenes, prefabs, materials) ship as their source text, compressed as the build asks.

**Runtime** *(implemented: reading through a catalog, opening bundles on first use, batched async IO, GPU
decompression, background loading, unloading)*.
- Every read goes through an `AssetReader`: `FolderReader` in a project, and `BundleReader` for built content. Levels,
  scenes, prefabs, materials and models, with their buffers and textures, all load the same way from either.
  `Content::open_bundles` and `vox run --bundles` use bundles. Each bundle is logged when it opens, naming its
  roots.
- Loading a `Ref` resolves its bundle from the catalog, opens it, and returns the asset.
- **Async IO.** Readers take batches (`AssetReader::read_many`), and the IO layer (`voxear_assets::io`) works on a
  whole batch at once: **io_uring** on Linux, **IoRing** on Windows 11 (loaded at runtime, so Windows 10 still
  starts), and one read after another where neither is available. Background loads read in waves, one batch per
  step down the dependency graph: the level, then its scenes, then everything they use. On an SSD a wave then
  takes about as long as its slowest read.
- *Planned:* uploads on a queue of their own, so the main thread never waits for one.

**Unloading** *(implemented)*. It works like Unity's `UnloadUnusedAssets`, run for you after every level change.
- **What stays.** In use are:
  - the meshes and materials that live Objs draw with
  - prefabs that are kept, loaded or instantiated since the last sweep, or have a live instance, together with
    everything they draw with
  - models that an unfinished background load has uploaded
- **What goes.**
  - Everything else is freed. A model goes as a whole, with its meshes, materials and textures.
  - Texts read ahead and parsed prefab files are dropped, and bundles close.
  - Anything freed loads again by itself when used: a released prefab's id never goes stale.
- **GPU side.** The shared vertex and index buffers hand out ranges from a first-fit allocator whose freed ranges
  merge. Mesh and material table slots are reused, and textures are destroyed. Nothing is reclaimed until the
  frames still on the GPU are done with it.
- **Who holds the shared space.** Models (with built-in meshes and skinned parts' poses) and worlds of blocks'
  lighting, their chunks' meshes for the GI's and sound's rays, share the eight million vertices and sixteen million
  indices (`assets::MeshPoolUse`). Skinned vertices' bones have a pool beside them that starts at two million and
  doubles when a skin does not fit, up to 64 million (`Assets::grow_skins`): the pool keeps every skin on the CPU
  too, 16 bytes a vertex, gives the larger buffer all of it, and retires the old one once no frame in flight reads
  it; skinning reads the pool by its address each frame, so nothing else changes. A skinned part's poses take three
  times its vertices. With the meshlets' buffers sized from the indices they take about 660 MB of GPU memory, held
  from the start, 330 MB more than at four million. Lighting is registered apart (`Assets::add_lighting_mesh`, each mesh with how far
  its chunk is from the camera) and may take only what leaves the rest of its share free: 75% by default,
  `[quality] block_lighting` (`BlockLightingShare`, Project Settings ▸ Quality ▸ Block Worlds ▸ Lighting share).
  The quarter kept free is room for models spawned at any time. As models take it, `Assets::collect` has lighting
  give back its farthest chunks, the farthest first and never a nearer while a farther is held, freed as anything is
  once frames in flight are done, so the room is free again a frame or two later; the worlds let those chunks go
  (`Assets::take_given_back`) and make them again as room comes back and the camera moves. Heightmap terrains'
  tiles' meshes for rays are lighting too (`add_terrain_lighting_mesh`, each tile's middle's distance along the
  ground), given back among the chunks by distance alone but to a list of their own
  (`take_terrain_given_back`), which `terrain::Terrains::prepare` reads before the worlds read theirs. A model that does not
  fit even then, a burst larger than the room kept, has lighting give back at once: the renderer waits for the GPU
  to finish the frames in flight (`give_back_now`, about a frame's GPU time), frees the farthest chunks' room and
  puts the model in it; lighting made this frame is kept, as its upload may not have been done. Only a model larger
  than all lighting gives fails, and its error says how full the space is and who holds it
  (`MeshPoolUse::describe`). The Profiler's counts, `profiler.frames` and `mesh_pool.get` show the split. The space
  is not grown: its buffers' addresses are in every frame's tables and bottom levels' builds, and growing them
  would copy hundreds of megabytes and double their memory while it did; lighting giving back its far chunks costs
  only far GI.
- **The developer's controls** follow Unity's names:

  ```csharp
  enemyPrefab.Keep();           // survives level changes until Release, so it never loads again mid-game
  enemyPrefab.Release();        // freed at the next sweep once nothing uses it
  Content.UnloadUnused();       // sweep at the end of this frame, e.g. after a boss fight
  Log.Info(Content.Usage);      // models, prefabs and materials loaded; GPU meshes, materials, textures
  var load = Level.LoadAsync(next, activate: false);   // preload, change over when ready
  ```

  In Rust these are `Game::release_unused`, `Content::keep_prefab`, `Content::usage` and
  `Renderer::asset_usage`.
- In the editor the same API reads straight from the asset database, so no build is ever needed to press Play.
- Catalogs are **layered** *(implemented)*, so mods, patches and DLC add or override assets through the same path.
  See [Modding](#modding).
  - `Content::mount(dir)` puts built content on top. In the CLI, `vox run --bundles --overlay <dir or mod project>`
    does the same, and the flag can be repeated.
  - An overlay asset with the GUID of one below replaces it, so copying the original's `.meta` is how a mod
    overrides an asset. One with a new GUID is added, and path lookups find the topmost layer's asset.
  - Each layer reads from its own bundle folder. A content-only mod is just a project with `[content] include`
    patterns for what it replaces.
  - Mount before loading: what is already loaded stays as it was.

## Rendering

**Frame structure.**
- A **render graph** orders passes, places barriers automatically, aliases transient resources, and schedules async
  compute.
- **Several views in one frame** *(implemented)*: each view keeps what it needs from frame to frame (its camera's
  culling results, LOD fades, exposure and TAA history) and records its own passes into the same graph, its
  transient images named apart (`FrameGraph::set_prefix`). The first view clears around itself; the UI, previews
  and captures are drawn once, after every view.
- **Several outputs** *(implemented)*: besides the window or image it was made with (`OutputId::MAIN`), the
  renderer draws into windows added since (`add_window_output`), as the editor does for panels floated onto the
  desktop, or images for tests (`add_offscreen_output`, read back with `read_output_pixels`). Each output has its
  own UI (`set_output_ui`, and `set_output_game_ui` for the game's), and each view names the output it draws into
  (`set_view_output` for the first, `set_more_views_in` for the rest). All share the device, the graph and one
  submit, which presents every window drawn. The first view drawn into an output clears around itself, and an
  output no view drew into is cleared for its UI. The UI's quads live in a buffer of their own, every output's
  one after another, named by pointers of their own, so a UI draws whether or not any view did. Another window's
  swapchain takes the first's format, so the same pipelines draw into it (`Swapchain::new_matching`), and does
  not wait for the display: its image is acquired without waiting (`Frames::try_acquire`, with a semaphore of its
  own for each frame in flight), so a window the desktop is not showing never holds up the rest, and it presents
  with mailbox where it can.
- Resources are fully bindless through descriptor indexing and buffer device address.

**Pipelines at start** *(implemented)*.
- **Made at once.** `Pipelines::new` asks for every pipeline twice, through a `Maker`:
  - The first time it only notes each down (`PipelineJob`, which keeps its own names and formats).
  - `make_pipelines` then compiles them all at once, one job per thread on as many threads as the machine has
    (`VOXEAR_PIPELINE_THREADS`), those of the largest modules first, as they take longest, while FSR's are made on
    a thread of their own. It hears now and then whether to go on, and stops beginning more when told.
  - The second time hands each back in the order asked for, checking its name.
  - A thread makes pipelines through a `PipelineMaker`, the device and its pipeline cache, which borrows nothing.
- **A window's start off its thread.** The editor and the player open their window, then make the renderer on a
  thread of its own (`RendererStart`) and look at it a few times a second, so the window goes on answering the
  desktop. A desktop shows a window whose events go unanswered for a few seconds as not responding, which a first
  start did for minutes.
  - The splash is drawn from that thread, and fitted to the window again when it is resized.
  - Closing the window while it starts ends the program at once (`RendererStart::quit`).
  - Once the renderer is made, the editor opens the project and the player loads the game, as before.
- **One run of the generator a pass.** The generator's programs run on the GPU through `runSteps`
  (`shaders/generator.slang`), a large switch over their steps, and every place a pass runs it from is a copy of it
  once compiled. The endless Voxel Volumes' trees pass ran it from six places, tops from five, places from three,
  and the driver took minutes over each: 612 s for trees. Now `runProgram` (`shaders/voxel_world.slang`) runs any of
  the programs (the ground's, the spread, a ring's ground and what its columns carry up, the Volume's cells), and
  each pass calls it from one place in a loop over the runs it needs, carrying what each made to the next: the
  tops pass's search for a column's surface, one look into the Volume a round; the trees pass's ground round a
  foot, then the spread round it, then the foot's two looks into the Volume. The columns pass keeps two runs, each
  of a program known where it is run, as it runs for every column.
  - The programs' slots go to functions by reference (`inout`), or as the one number wanted: an array passed as a
    value is copied whole at each call, which slowed the passes that look into every voxel by half again.
  - On the RTX 3070, the 17 pipelines with nothing kept, each on a thread of its own: 612 s before, 41 s after
    (trees 612 → 38 s, tops 226 → 24 s, places 75 → 24 s, columns 44 → 41 s). The module went from 15.6 MB to
    7.7 MB, and `slangc` compiles it in 4–5 minutes, which took 20. What is made, and how long making it takes, are
    as they were: the same pictures to the pixel, and the CubeGame realm's Volumes made in 6.6 s either way.
  - `voxel_world_pipelines_timed`, an ignored test in `pipelines.rs`, times them.
- **What waits.** The endless Voxel Volumes' pipelines (`shaders/voxel_world.slang`) take the driver longest to
  compile. Few scenes have such a volume, so a window's renderer makes them only if the pipeline cache holds them,
  which the driver says at once (`PipelineJob::make_if_kept`, with
  `VK_PIPELINE_CREATE_FAIL_ON_PIPELINE_COMPILE_REQUIRED_BIT`).
  - Otherwise it starts without them (`Pipelines::voxel_world_made`), and makes every pipeline again on a thread of
    its own (`PipelinesBuild`), from the cache for all but those, while it draws. Once made, the frames are drawn
    with them, and the file is written again.
  - Until then the volumes' columns wait (`VoxelVolumes::held`): none is laid out, so none is left half made.
    `make_voxel_volumes`, as `vox render` uses, waits for the pipelines first.
  - A renderer that draws into images, for tests and tools, makes them all before it goes on.
- **Made again without a stall.** A window's renderer makes its pipelines again on a thread of its own when a
  project's custom shaders compile, or a worn shader pack's surface programs, drawing with those it has until then:
  the modules that changed are compiled afresh, which took the frame that waited for them seconds and more. Shaders
  reloaded while working on the engine, and the modules a built game reads, are made at once, without the
  volumes' pipelines where the cache lacks them.
- **Ending while they are made.** The driver's own clean-up, which the C library runs as the program ends, crashes
  under a thread still compiling, after a minute's wait. When pipelines are still being made as the window closes,
  the program ends without it (`exit_while_making`), once what it wrote is flushed.
- **Kept on disk.** Every pipeline is made through the renderer's pipeline file (`pipeline_cache`), one for each GPU
  and driver, which keeps each pipeline's compiled data on its own (`voxear_rhi::PipelineStore`).
  - A pipeline's key is a hash of its shaders' SPIR-V, entry points and state. Each is made through a driver cache of
    its own, holding only the data kept for that key, which is let go once the pipeline is made: neither the renderer
    nor the driver holds the whole file, only its index. The driver is asked to make it without compiling, and says
    whether it used the data (`VkPipelineCreationFeedback`).
  - Where it did not, the pipeline is compiled through an empty cache, and what that holds is kept. It must be empty:
    a driver leaves data it refused in the cache in place of what it compiled, and keeping that gave every run after
    the same data to refuse, and the pipeline to compile again.
  - The driver may refuse data though its header is right. NVIDIA's packs a program's pipelines with a dictionary of
    that program's own, which each pipeline's data holds (the 2 MB table below), and refuses data packed with another.
    Two programs that share a file, as two test programs do, each compile the pipelines the other kept and put theirs
    in their place; the same program run again finds them. With the driver's own cache turned off, two programs refuse
    each other's all the same.
  - The driver's data for one pipeline repeats much of another's, the stages they share and a 2 MB table in each.
    The file cuts the data into pieces where its content says (a rolling hash, about 32 KB each) and keeps each
    piece once: 238 pipelines kept one by one came to 1.1 GB, and the same in pieces to about 0.5 GB, as the
    driver's whole cache did.
  - The file is written again when pipelines were compiled. Pipelines unused for a fortnight are let go, and past 1 GB
    those used longest ago, so the file holds what is used. Each has a number in the order they were last used, marked
    in the file's index without writing the rest again: by the day alone, a full file chose among one day's pipelines
    by their keys, and let the same ones go on every run. Before the pipelines were kept one by one, the whole driver
    cache was saved and only ever grew, with every shader pack and custom shader any test made: one file reached 1.5
    GB, and a test program reading it held it two and three times over.
  - A changed shader compiles only the pipelines it is in, as the others' keys are the same.
  - An installed engine keeps the files in the user's cache folder (`~/.cache/voxear/pipelines`,
    `%LOCALAPPDATA%\Voxear\Pipelines`). A build from source keeps them in `target/pipelines`, shared by every
    build folder under the checkout's `target`, so engine builds made while working never push out an installed
    one's.
  - The first renderer that has to compile a pipeline as it starts holds a lock until it has written what it compiled.
    Others starting with the same shaders, in the same program or another, wait once they have to compile, and then
    read the file. Tests starting together compile them once, not once each, whether the file lacked them or the
    driver refused them.
  - A folder keeps the four files used last, and none unused for a month; files laid out as older builds wrote
    them go once unused for a day. `VOXEAR_PIPELINE_CACHE` turns it off (`0`) or names the folder.
  - Each version's shaders differ, so an installed nightly's first start makes its pipelines afresh, and every
    start after reads them: the launcher's log shows 378 s for the first start of one, then 1.7 s and 0.4 s.
  - The driver's own cache is kept for each program, so it is shared with no other build or version, and it is
    full at 10 GB, pushing out what it held. With this file read it is not asked; it matters only for a first
    start. When it was all there was, every start of an engine whose pipelines had been pushed out compiled them
    all again, one at a time, for a minute and more.
- **Measured** on the RTX 3070 and a Ryzen 9 5900X (24 threads; a development build, Vulkan validation off, the
  driver's cache off, the Hello sample), in seconds: for the game, from starting `vox run --frames 60` to its end;
  for the editor, from starting `vox editor` to the project open.

  | Start | Before | After |
  | --- | --- | --- |
  | Game, nothing kept | 429 | 42, and the Voxel world's pipelines in about 40 s more, behind the frames |
  | Game, from the file | 2.9 | 2.8 |
  | Editor, nothing kept | 375 | 52 |
  | Editor, from the file | 2.7 | 2.7 |

  Before, the window was shown as not responding 8–9 s into a start with nothing kept, until it opened; after, it
  never was, through a resize and a move of the window as it started. Closing it as it starts ends the program in
  a third of a second.
- **The splash.** Until its first frame, a window shows a splash drawn on the CPU and copied into the swapchain
  image (`splash`): the engine's name, what it is doing, and how many of the pipelines are made.
  - Its text comes from `voxear_ui::TextRaster`, the UI's fonts laid out and rasterised without a GPU.
  - The editor and the player add what they open (`Renderer::show_splash`).
  - `RendererSettings::splash`, or `VOXEAR_SPLASH=0`, leaves it out.

**Geometry.** GPU-driven, with occlusion culling and LOD built in. See
[Geometry: GPU culling and LOD](#geometry-gpu-culling-and-lod) below.

### Geometry: GPU culling and LOD

Culling and LOD run entirely on the GPU, and are on for every mesh by default with no setup.

**Easy.** Import a mesh and it already has LODs, and it is already occlusion culled. The inspector shows the LOD
chain with live triangle counts, and a slider sets how aggressive LOD is per mesh or per quality tier.

**Advanced.** Hand-authored LOD meshes, per-LOD materials, custom screen-size thresholds, forced LODs for
cinematics, and per-camera culling overrides.

**GPU occlusion culling** is two-phase, using a hierarchical depth pyramid (Hi-Z):
1. **Phase 1.** Test every instance against the frustum and against *last frame's* depth pyramid. Draw the
   survivors, which are the objects that were visible last frame.
2. **Build the pyramid.** Rebuild the depth pyramid from that depth in one pass (single-pass downsampler).
3. **Phase 2.** Retest only the instances that failed phase 1 against the *new* pyramid, and draw any that are now
   visible. This catches disocclusion with no popping and no CPU readback.

The same tests then run per meshlet: frustum, backface cone and Hi-Z. Mesh shaders do this where available, and a
compute pass with indirect draws does it elsewhere. Shadow passes reuse the culling for each of the sun's cascades or
virtual shadow levels and each lamp, normal cones included, seen from the light: a shadow draws only the faces turned
to its light. Casters whose material is two-sided go in a list of their own beside each sun and lamp list
(`LIST_TWO_SIDED_SHADOW`), whose meshlets are culled as its own are but for their cones, and drawn with pipelines that
cull no backs, so they cast from either side. The sun's virtual pages are drawn with up kept up, unlike the cascades
and lamps, so their pipelines take the other winding as the front. The CPU never touches visibility.

**LOD.**
- **Generated on import** with meshoptimizer. Simplification keeps UV seams, normals and silhouettes.
  Far LODs use more aggressive simplification. Every LOD is meshletised.
- **A model's own LODs** *(implemented)*: parts named `Rock_LOD0`, `Rock_LOD1` and on, as Unity names them,
  fold into one part, `Rock`, whose mesh takes the later LODs' vertices after its own, each LOD's triangles
  pointing into its share (`model_lods.rs`). Each is given the error a meshoptimizer simplification of the first
  to as many triangles would have, so the GPU picks it where it would pick a made LOD of that size. The import
  setting `own_lods` (on by default) chooses them over made ones; either way the later LODs are not parts.
- **Selected on the GPU by screen-space error**, not by distance. The same mesh picks the right LOD at any FOV or
  resolution.
- **Transitions are dithered cross-fades**, smoothed by TAA, so LOD changes do not pop. Each instance's LOD
  history is kept by its place in the frame's list of instances, so an Obj new to its place (`INSTANCE_NEW`, set
  when another Obj had the place last frame, as when a scene opens in place of another) starts afresh rather than
  fading in from the LOD another Obj was drawn at there.
- **The Inspector shows a mesh's chain** *(implemented)*: under its Mesh Renderer, a cell for each LOD with its
  triangles, the one the Scene view draws outlined, worked out on the CPU as the GPU picks (`lod::lod_at`, from
  the chain `Assets` keeps for each mesh). A click moves the Scene view to where that LOD is drawn.
- **Per-renderer LOD settings** *(implemented)*, as Unity 6's Mesh LOD: `MeshRenderer::lod_bias` scales the
  error the GPU allows it by two to that power, and `forced_lod` draws one LOD at every distance. With
  `lod_transitions`, the share of the screen's height each LOD shows down to, the GPU picks by how much of the
  screen the mesh covers from the main camera instead (`INSTANCE_LOD_SCREEN`, with the ends in
  `GpuInstance::lod_screen`), and the Inspector edits them on a bar as a LOD Group's, dragged from where the
  engine's own switching puts them for the Scene view. Each instance
  carries them to the cull shader (`GpuInstance::lod_bias`, and the forced LOD plus one in its flags above
  `INSTANCE_LOD_SHIFT`); shadows pick the same way. Scene files write `lod_bias` and `force_lod` on
  `[obj.renderer]`, and the Inspector edits them as LOD Bias and with Force on a LOD cell's menu.
- **LOD Groups** *(implemented)*: a `LodGroup` on an Obj shows one of its levels at a time, each a list of Objs
  as Unity's LOD lists renderers (`LodLevel::objs`), each Obj with its children, by the share of the screen's height its meshes cover or by its distance from the camera, as Unity's
  LOD Group does (`lod_group.rs`). Each view chooses for its own camera while extracting (`LodChoices`), and what a
  level not shown holds is neither drawn nor lit; its scripts run on. Files write it as `[obj.lod_group]`, levels
  naming Objs as other references do (`objs = [2, 5]`, with a lone `obj` read from older files), so prefabs map them into each instance (`lod_groups.rs` in the engine). Add
  Component makes levels of the children in Hierarchy order: those named as a model's LODs (`_LOD0`, read by
  `lod_of`, as model import does) by their number, the rest a level for each name, so a model's parts of one name
  share one. An Obj is in one level at a time (`LodGroup::put`), and Objs dragged from the Hierarchy onto a level
  of the bar, or the whole selection when the dragged one is in it, go in that level. The Inspector edits it as Unity's does, on the bar
  (`lod_inspector.rs`): a click selects a level, whose rows alone show, a drag on an edge moves where it ends, a
  right-click inserts or deletes one, and a camera mark shows where the Scene view sees the group.
- **Far meshes (HLOD)** *(implemented)*: a level's still models merged, cell by cell, into one cheap mesh for
  each material, so towns and ruins stay in sight to the horizon (`far_meshes.rs` in the renderer and the engine).
  - **Bake.** Bake Far Meshes (the palette, the level's Inspector, `far_meshes.bake`) puts each Obj with a Model
    Renderer whose `far_mesh` is on in the square cell of the level its box's middle stands over (`cell_size`, 128 m).
    Objs that move are left out: one with a Rigidbody, an Animator or a pose, or under one, one in a LOD Group's level,
    and skinned parts. Each part's mesh is read back from the GPU (`Assets::mesh_source`) and taken at the LOD of its
    own chain the GPU would draw at the cell's switch distance; a cell's parts are merged into one mesh for each
    material and tint, and simplified with meshoptimizer (pruning small pieces, sloppily where seams stall it) to the
    cell's `triangles`, shared between its materials by how many each has. Cells bake on all cores.
  - **Kept** beside the level as its `.farmeshes` file: LZ4-compressed vertices and triangles as the GPU takes them,
    each cell's box and its Objs, and for each mesh the material of a part it was made from, all by scene GUID and
    Obj path, as lightmaps name them. The level's `[far_meshes]` holds the settings (`enabled`, `cell_size`,
    `distance`, `triangles`). As the level opens the engine puts the bake on the world as a `FarMeshes` resource,
    with each cell's Objs and materials found again; a played copy maps them to its own Objs.
  - **Drawn** as ordinary instances, so they are culled, shadowed, lit and hazed as any model is. The renderer
    uploads a bake's meshes, with LODs of their own, the first frame it sees it. In each view, a cell whose box's
    nearest point is past `distance` from the camera draws its far mesh, owned by no Obj, and its Objs are left out
    of the view as a LOD Group's hidden level is (`far_meshes::choose`); nearer, its Objs draw and its far mesh does
    not. The switch is clean, with no cross-fade. The Objs stay in the world for physics and scripts.
  - **Out of date** (`far_meshes/stale.rs`): the file keeps where each Obj stood as baked, and as the level opens
    each member's Model Renderer is fingerprinted (`model_print`: its parts' meshes, materials and places, and its
    tints). Each frame the renderer's `StaleWatch` looks only at members in chunks whose Transform, World Transform
    or Model Renderer the change ticks say were written, and members under an Obj that was (a component added or
    taken moves an Obj into a chunk written whole, so `Inactive`, `Hidden`, `Destroying` and a Model Renderer taken
    away are seen too); a despawned member leaves no chunk, so 512 members a frame are also asked whether they live.
    A member that moved more than 1 cm, is gone, off, hidden or draws another print puts its cell out of date: the
    renderer drops that cell's meshes from what it draws (`Uploads::meshes`), so its Objs draw at any distance, and
    the flags are kept on the resource (`FarMeshes::stale`) for the Inspector and `far_meshes.status`. A member
    back as it was brings its cell back. A played copy is watched apart. Every member is looked at once as watching
    starts, 2,048 a frame. In a test build, 9,640 members with 600 other Objs moving cost 0.01 ms a frame, 0.04 ms
    with one member moved a frame. Rebuilding a cell's mesh from its live
    members on a thread was passed over: it needs each part's mesh read back from the GPU, as the bake does.
  - **Not yet:** a baked texture atlas (a far mesh keeps its parts' materials and UVs, so it needs no atlas but takes
    a draw for each material), Mesh Renderers, and a cell's far mesh made again at run time once out of date.
- **Impostors:** octahedral impostors for foliage and far props, generated automatically.

**Toward virtualised geometry (Nanite-style).** Meshlets, the visibility buffer and two-phase Hi-Z culling are the
foundations Nanite is built on, so this is a later step rather than a rewrite:
1. Build a **cluster DAG** at import: group meshlets, simplify each group with its boundary locked, re-split, and
   repeat. meshoptimizer provides the partitioning and simplification steps.
2. **Select continuous LOD per cluster** at runtime by projected error. This removes discrete LOD switches and
   cracks.
3. **Stream cluster pages** from disk on demand through Content, so geometry memory scales with screen pixels.
4. **Rasterise tiny triangles in software** in a compute shader, using 64-bit atomics into the visibility buffer
   where the GPU supports them, with a hardware fallback.

**Lights.** All light types are clustered:
- directional (sun and moon)
- point and spot
- rectangle and disc area lights, using LTC
- tube lights
- sky light and emissive surfaces: a gradient sky's from its colours, its ground colour lit by the sky and by the
  sun, the light a sunlit ground throws back up (`gradientAmbient` in `common.slang`), as the atmosphere's has
  (`atmosphereAmbient`); the GI's rays take the sky's own (`gradientSkyLight`), as they find the ground's themselves
- IES profiles and light cookies

**Far lights** *(implemented)*. A lamp past its range lights nothing round it, yet a real one still shows as a point
of light, so every local light with `far_glow` (on by default) keeps one (`src/far_lights.rs`,
`shaders/far_lights.slang`). Extraction lists them beside the clustered lights (`ExtractedFrame::far_lights`), and each
view keeps the nearest 16,384 it shows any of (`far_lights::for_view`): faded in from its range to twice it (none
within it, where a lamp lights a room or a fill light is hidden), out over the last fifth of `[far_lights] distance`, times the project's strength. After the fog and before the
smoke and particles, the **Far lights** pass draws each as six vertices added over the HDR colour:
- the vertex shader reads the depth at four places round the light's pixel and keeps the share where nothing nearer
  stands (less 0.5 m and 0.4% of the distance, for the lamp's own housing and coarse ground far off);
- the haze and the fog between dim it as they dim a particle that far off (`particleFog`: the aerial perspective
  table, the volumetric fog's volume or the height fog);
- its light is what the lamp gives at the eye, `I / d²`, spread over a Gaussian blur of `size` pixels at 1080 rows:
  a pixel there is `1 / lodScale²` of the sky across, so the point is as bright at every size of screen, and never
  brighter than a few-centimetre bulb's (100 × its intensity);
- spot lights show from in front, a tenth as bright from behind; rectangle and disc lights only from in front.
- a world of blocks' glowing blocks join them (`far_lights::block_glows`): the mesher lists each chunk's blocks with
  `light` by cubes of four a side (`ChunkMesh::glows`: the brightest's place and the light of all added), for the
  world's own chunks and its rings, a ring's chunk over the world's own columns left out; each is the world's glow
  colour times its light over 15, four times a block's area, reaching 15 blocks.
  A far column lists its glows before its blocks of parts are turned to cubes or air (`far_block`), so a hanging
  lantern dropped from the far ground keeps its glow.
Settings: `[far_lights]` in Project Settings (`FarLightSettings`, `ProjectSettings.ChangeFarLights` in C#, the
`far_lights` section of the editor's project settings calls) and each Light's `far_glow` (`Light.FarGlow`, the Far
glow row, `far_glow` through `vox editor call`).

**Far shading** *(implemented)*. Past the reach of the sun's real-time shadows (the virtual shadow maps' coarsest
square of pages, about 4 km each way, or the cascades' distance), far hills keep their shadows and their valleys stay
darker, from a map kept round the camera (`src/far_shading.rs`, `shaders/far_shading.slang`):
- **The map:** `[far_shading] distance` each way (8 km) at `resolution` texels a side (2048, about 8 m a texel). What
  stands still and casts the sun's shadow is drawn from straight above into a depth image through the sun's own
  shadow pipelines, as one more page of the virtual shadow maps (`VSM_FAR_PAGE`, level `VSM_FAR_LEVEL`): the meshes
  through the sun's first list, culled to the map's box and its texels (none under two across, coarse LODs), the
  terrains' patches (`terrain::draw_far`) and the worlds of blocks' faces turned up (`blocks::draw_far`), in lists of
  their own picked on the CPU. Seen from straight above, a world of blocks' sides cover nothing of the map, so only
  the faces turned up are drawn (`Facing::Along`), without the sheets of leaves and vines round the camera: a quarter
  of what the sun's shadows draw of it. The **Far shading map** pass then works out, for each texel, the height a point of its
  column needs to see the sun over the ground towards it (up to 96 steps, a texel each near and 8% further each one
  on, stopping once the ray is over the map's top) and how open it is to the sky (the ground's highest rise four ways
  across, out to 32 texels each side, less the ground's own slope, so a valley is closed in and a hillside is not),
  into an `R16G16_SFLOAT`
  picture the view keeps (`farShadingBakeFragment` in `ambient_occlusion.slang`).
- **When:** the depth is kept (a history image, 16 MB at 2048) and drawn again only when the camera moves an eighth of
  the map from its middle or the far geometry changes (`far_shading::stamp`), at most every 300 frames; the map pass
  alone runs again when the sun turns by more than a degree. Every other frame reads the map as it is.
- **Spread over frames:** the map has two pictures (`far shading`, `far shading next`), one shown while the other is
  made. A new map is drawn a strip of rows a frame: the depth in 8 strips (`HEIGHT_STRIPS`), the first clearing it,
  each drawn within planes round its own rows (`Frame::farMaking`, which the draw, the culls and the map pass read
  while `Frame::far` stays the map shown), then the map pass in 4 strips (`MAP_STRIPS`, a scissored rectangle each)
  into the picture not shown, which is shown from the frame its last strip is worked out in. The depth's strips are
  split where each draws about as many faces of the worlds of blocks (`block_row_costs`, from each chunk's faces
  turned up), so the dense ground round the camera is shared among several. A sun turn works out the map alone, in
  its 4 strips, from the depth kept. Only with nothing shown, new settings, a new middle of the world or a new image
  is it all drawn in one frame. `VOXEAR_FAR_SHADING_REDRAW=1` starts a new map each time the last is done, to time
  it.
- **Shading:** `engineSunShadow` blends the real shadow (`nearSunShadow`) towards the map's over the last part of
  their reach (70% to 90% of the virtual shadow maps' square, measured across the ground; 80% to 100% of the cascades'
  distance, along the view), and takes the map's alone wherever `sunShadowsReach` is false; five taps, each against
  the height the point's ray to the sun passes there and softened over a texel of height. Every surface reading the sun's shadow takes it: meshes, terrain, blocks and their rings,
  water and voxels' surfaces. Its ambient occlusion multiplies the sky's light (`farOcclusion`) from 32 to 64 texels
  off, past where the screen's own finds anything.
- **Not:** what moves, small things far off, and overhangs (one height a column); a Voxel Volume's horizon keeps its
  own traced shadow.
Settings: `[far_shading]` in Project Settings (`FarShadingSettings`, `ProjectSettings.ChangeFarShading` in C#, the
`far_shading` keys of `project.set` through `vox editor call`).

**Distance haze** *(implemented)*. Everything drawn far off is hazed through one function, `hazeOver` in
`shaders/atmosphere.slang` (and `hazed`, which lays it over a colour): lit and unlit meshes, worlds of blocks and
their rings, terrain, voxels, water, ice, glass and particles. Under the atmosphere it is the aerial perspective table
(`aerialPerspectiveAt`). Under a gradient sky it is the same air's extinction, the luminance of Rayleigh scattering
and the haze's Mie extinction per kilometre, over distances `distance_haze` times as long, fading towards the sky's
horizon colour; the far view's edge (`FarHaze`) closes it in under either. Weather thickens it through the sky's
`haze` and `distance_haze`; the height fog is a pass of its own over it (the Fog pass), a separate medium low down,
so neither counts the other's air. Its cost is an `exp` a pixel.

**Shadows.** The sun's shadows are virtual shadow maps (`src/vsm.rs`, `shaders/virtual_shadows.slang`), with four
cascades over a shadow distance kept as a setting (`[sun] shadows = "cascades"`, `SunShadows`). Soft shadows use
PCSS, and contact shadows cover small detail.

- **Virtual shadow maps.** A clipmap of ten levels round the camera, each a window of 64×64 pages of 128 texels, the
  finest 2 mm a texel and each level's twice the last's. Pages are placed in the sun's own space from the world's
  middle, so a page keeps its place as the camera moves. Each frame, once the depth pyramid is built, `markMain` asks,
  for each texel of the pyramid's third level, for the page of the level whose texels are no wider than a pixel there
  (or the first level whose window reaches it), and the two coarser,
  in a bit field the CPU reads when that frame in flight comes round. The CPU gives each page asked for a slot of a
  4608² pool (32×32 slots of 144 texels: a page and 8 texels of border), the coarsest first, keeps a few coarse pages
  round the camera always for what the view cannot ask for (the fog, the GI's rays), and draws at most 96 pages a
  frame: those new, then those gone stale. A page holds what stands still: it goes stale when something in it comes,
  goes, stops or starts moving (`ShadowCache::take_for_sun`), a chunk of blocks or a terrain changes, a material is
  written, or the sun turns by more than 0.05°. Each page what moves (`INSTANCE_MOVING`) stands in is copied each
  frame into a slot of a 16×16 moving pool and what moves drawn over the copy (`VSM_CULL_MOVING`); the page table's
  high half points shading there. Drawing goes four levels at a time through the cascades' lists: a cull against the planes round
  each level's pages (`VSM_CULL`, the level in a byte of `output`), the meshlet pass, then each page into its slot
  with its own projection (`vsmPageViewProj`, views from `VSM_PAGE_VIEW` on; task shaders cull meshlets per page);
  terrains and worlds of blocks pick their patches and faces per level on the CPU. Wind is left out of pages, as
  they are kept. A caster under two texels of a level neither is drawn into it nor makes its pages stale. Shading
  reads a page table (each level's window, a slot each) once for a filter's middle, walking to the next coarser level
  where no page is drawn, and every tap from that page's slot, whose border holds them: soft shadows search and
  filter at the level whose texels spread their reach over no more than 7; where a texel of the point's own level,
  about its pixel, is wider than the widest soft edge, one filtered tap (`vsmShadowTap`). Whether a point is in the
  pages at all (`sunShadowsReach`) is looked up once a pixel, and not where it is shaded.
- **Local lights** that ask for shadows share an atlas: each of the nearest eight a slot of six views it keeps from
  frame to frame (a spot light uses one), a cube's faces for any but a spot light. A second, kept atlas holds what
  stands still in each light's reach (`src/shadow_cache.rs`): Objs still for 16 frames (`INSTANCE_STILL`), worlds of
  blocks and terrains, drawn only when the light takes its slot, stops moving or what stands still in its reach
  changes. Each frame a cull lists what moves; a light with something moving has its kept views copied in
  (`keptCopyVertex`, which reads the list's count) and what moves drawn over; shading reads the copy or the kept
  views (`localShadowKept`). Rectangle, disc, tube, and point or spot lights with a radius soften their shadows by
  PCSS shaped as the light (`localLightAcross`): along a tube's length more than across it.
- **Lamps' virtual shadow maps** (`src/lamp_vsm.rs`, the default; `[lamps] shadows = "atlas"`, `LampShadows`, keeps the
  kept atlas instead). Each view of a slot is a virtual map 4096 texels across over the view's own projection, six
  levels each half as fine, cut into 128-texel pages: a page table of a word a page of every level of every view of
  every slot (8 × 6 × 1365). `markLampsMain` asks, for each texel of the pyramid's third level within a lamp's reach,
  for the page of the face it falls in, at the level whose texels are no wider than a pixel but no coarser than the
  atlas's (level 3, 512 across), and the two coarser. The CPU gives pages slots of a 4608² pool as for the sun, keeps
  every view's coarsest page, and draws at most 64 a frame. A slot whose views changed since last frame (a lamp that
  came, went or moved) forgets its pages; one standing still is read from its pages once its coarsest are drawn
  (`LampFrame::ready`, folded into `Lamps::cached`), and until then is drawn whole into the atlas. Pages hold what
  stands still (`LOCAL_CULL_STILL`, the redraw bits the slots drawing pages this frame, and the worlds of blocks' and
  terrains' lamp lists), drawn with the view's projection narrowed to the page and its border (`lampPageViewProj`,
  views from `LAMP_PAGE_VIEW` on; task shaders cull meshlets against it, `insideProjection`); a change under a page
  marks it stale by the box its sphere covers in each view. What moves is drawn each frame into the atlas's views as
  with the kept atlas, and shading takes the darker of the page and the atlas where anything moved there
  (`lampShadow`, `lampMoving`). Hard shadows filter 3×3 at the finest level drawn; soft ones search and filter at the
  level whose texels spread their reach over no more than 7, so every tap stays within the page's border.

**Atmosphere.** A physically based sky (Hillaire 2020) and **volumetric fog**. The fog is a froxel volume lit by
every light type and by GI, with temporal reprojection, local fog volumes and height fog.

**Clouds** *(implemented; weather planned)*. A sky's `clouds` (`voxear_render::Clouds`, `[sky.clouds]`) are a layer
between two heights over the level's ground (`src/clouds.rs`, `shaders/clouds.slang`, the passes in
`shaders/sky.slang`). `cloudDensityAt` shapes them from the smoke's baked noise atlas, so they need no texture of
their own: round puffs make the bodies, a noise over the plane hashed on whole numbers puts more cloud here and less
there, smaller puffs and swirls are bitten out of the edges, and below a quarter of the layer's height a cloud keeps
its outline, so all stand on one flat underside. With any cover, two passes run after the atmosphere's tables:

1. **Cloud shadows** draws a 256² map of how much sun the layer lets through, 6 km each way round the camera,
   snapped to its texels on a grid that drifts with the clouds (`shadow_middle`): each texel keeps its place in the
   clouds' pattern, so the shadows glide with the drift and never step from texel to texel. `cloudShadowAt` reads it where the way from a point to the sun crosses the layer's middle,
   and `sunShadow` and `sunShadowHard` multiply by it, so everything the sun lights is under the clouds' shadows
   without knowing of them: opaque shading, blocks, plants, water, particles, smoke and the fog's froxels.
2. **Clouds** marches the layer for each pixel at half the picture's size: the ray's stretch between the two
   heights round a curved Earth (worked out from the heights' difference, which stays exact in metres), 40 steps
   from a start jittered by pixel and moved on by the golden ratio each frame, 4 doubling steps towards the sun
   from each. It is blended nine parts in ten with last frame's picture, one of two history images, found where
   those clouds were then (`cloudsWere`): the march's distance along the ray, or the middle of the layer's stretch
   where it met none, a frame's drift back (`Clouds::step`), through last frame's view. The picture is drawn
   without TAA's jitter (`cloudsUv` reads it), and a second, `distances`, holds how far off each texel's clouds
   are; the sky pass moves its pixels by them for TAA. Clouds are a few kilometres off, not at the sky's distance:
   taken for still, walking past them and the wind both left the history behind and it let go every few frames, so
   the clouds shook while the player walked. The result is colour to add and, in alpha, how much of the sky shows
   through.

Clouds of the **Blocks** kind (`CloudKind::Blocks`, `[sky.clouds] kind = "blocks"`) are the same field built of
cubes `block` metres wide: `cloudDensityIn` snaps a place to its cube's middle, so a cube is cloud or not as a
whole, and the shadow map needs no path of its own. The Clouds pass walks the cubes along the ray instead of
marching (`cloudBlocksSeen`: up to 128 cubes, out to 16 km, in a flat layer), stops at the first cube that is cloud,
and lights the face it came in by all one colour, from the way it faces and four cubes' worth of the way to the sun.
The ray's place within its pixel moves each frame, which the history blend turns into smooth edges.

With any `softness`, cubes are mist: `cloudCubeAt` gives each cube a share of cloud, less near its cloud's edge,
the walk takes out light by that share and the length of the ray inside the cube and goes on, and each cube is lit
through, by the cubes between its middle and the sun, blended with the face's shade by the softness.

The sky pass lays that picture over the sky it draws, and shading lays it over what is drawn, as much of it as lies
in front (`cloudsBefore`): `cloudSpan` finds where the pixel's ray goes into and comes out of the layer, as the march
does, and the share of that stretch before the surface takes the same share of the picture's light and cover. Far
ground beyond the layer, a peak rising into it, and the ground round a camera inside it or above it are seen through
the clouds, with no depth read before shading. A third pass, **Cloud panorama**, marches them all round the camera
into a 128×64 picture, across once round the horizon, a quarter of it a frame with 12 steps; `reflectedSky` lays it over the
sky it gives reflections, reflection probes' captures and screen-space reflections' misses. The renderer adds up the drift along the Wind Zone's direction and takes the world's origin from it,
so the pattern is fixed in the level. The Sky light pass greys the sky's light by the cover. No cover skips both
passes.

**Weather** *(implemented)*. `voxear_render::weather::Weather`
is a resource: a kind, the `WeatherAmounts` it is turning from and to, and how far through the turn it is. It
changes no other state. `scene::extract` reads what it adds this moment and lays it over what it extracts:
`WeatherAmounts::sky` on the `Sky` (cloud cover, density, thickness and shadows, haze, a gradient's colours),
`sun` on the sun's radiance, which under the atmosphere dims the sky too, `fog` on the post-processing's fog after
post volumes are blended, and `wind` on the first Global Wind Zone, which the particle simulation and the engine's
sea read through the same call. So the editor, a saved scene and a script reading a component all see the level's
lighting as its maker left it, and weather needs no undoing.

The resource also keeps what has fallen (`WeatherGround`: wet and snow, each moving towards what the weather now
would leave, at its own speed up and down) and a clock of its own. `extract` writes the ground into the frame beside
the seasons, and `weatherSurface` in the shared fragment shader darkens and smooths every surface by the wet and
lays snow on what faces up, by a noise over the level hashed on whole numbers while there is little: meshes,
terrain and blocks all pass through it. Lightning is a pure function of the clock and the lightning amount
(`flash_at`): time is cut into three-second stretches, a hash of each stretch's number says whether it holds a
strike and when, and a strike is two or three decaying flickers. Its brightness goes into the frame's cloud data,
where the Sky light pass adds it to the sky's light, and onto a gradient sky's colours.

The engine's `weather::update`, early in each tick, advances the resource by the tick's time and keeps rain and
snow falling: for each, four Particle Systems made from the starter effect, widened to a 24 m box, in the world's
space, on `EditorOnly` Objs moved to stay over the viewer (`terrain::viewer`: the Scene view's camera in the
editor, else the game's). Layers are turned on and off whole, because a simulated system whose rate changes is
given new room and starts afresh; a layer stopped keeps its `PlayedEffect` mark, so the particles' own clean-up
takes its Obj away once its last drops have fallen.

Lighting settings carry `[weather]` (`lighting::WeatherData`), and `apply_environment` puts the level in it, or
in clear weather, whenever lighting settings are applied.

**A scene's own lighting** *(implemented)*. A scene that names no lighting settings holds every part they do:
`[sky]`, `[post]` (with its look), `[sun]`, `[lamps]` and `[weather]` (`SceneFile::own_sun`, `scene_file::OwnSun`).
`apply_environment` lays its own sun and lamps over its look's sun, or a plain one, never over the world's, so
applying it again changes nothing; `SceneSun` keeps them as written for a save. `Levels::own_lighting` and
`set_own_lighting` read and change them as lighting settings (`scene_file::own_lighting`, `split_own_lighting`) for
the scene that lights the level: the active scene where it sets any, else the last that does. The Lighting page,
the scene's Inspector and `lighting.set` change them through `LightingAction::Set` with `SettingsOf::Scene`, a step
to undo (`Edit::OwnLighting`).

**Shadows from scripts** *(implemented)*. `Lighting.Shadows`, `ChangeShadows` and `ResetShadows` in C# go through
`Post`'s call (`SHADOWS_IN_EFFECT`, `SHADOWS_SET`, `SHADOWS_RESET`) to `voxear_render::ScriptShadows`, a world
resource kept through level changes. A frame takes the shadow method, distance and split from the renderer's own
options, then the script's, then a worn shader pack's, then the level's sun look; `ShadowsInEffect::of` works out
the same for scripts to read. Scripts reach it as the seasons are reached: the engine
publishes the weather's state before scripts run, and takes the last `Weather.Set` after the frame. The C# side
raises `Weather.Changed` and `Weather.Struck` from its per-frame dispatch, by comparing what it reads with last
frame's.

**Storms** *(implemented)*. `voxear_engine::storms` keeps
the level's `Storms`, a resource: a clock in seconds that turns while the game plays, the storms and whirlpools
scripts made, and each frame every storm near the viewer. A `Storm` is a middle in metres from the level's middle
(so it keeps its place as the world's origin moves), a reach, a strength at its height, a drift or a path, an eye,
and when it began and how long it comes on, lasts and dies away. Natural storms are not kept at all:
`storms::natural::natural_storms(seed, rules, clock, around, reach)` hashes each 4096 m square and each 900 s
stretch of the clock into at most one storm, with where and when it began and how it drifts, so finding the storms
near a place is looking through the squares one could have come from. Hashing whole numbers, sums and products
only: the same bits on every machine. The level's first `StormRules` component says whether there are any, how
often and how large, and how the sea is drawn.

`storms::update` runs each tick before the weather's. It moves the made storms, finds those within 9 km of the
viewer, and gives the renderer three things. `WeatherPlaces` is each storm as a `WeatherPlace`: its middle in the
world, its reach and eye, how rough it makes the sea, and the `WeatherAmounts` it adds at its middle, which
`storms::amounts(kind, strength, celsius, humidity)` makes from the open air's temperature there
(`heat::open_air`: the climate and the time of day, with no shelter or sources). Over the last 3 km before 9 km
past its reach a place is drawn fainter, to nothing where it is no longer looked for: its cloud spreads kilometres
past its reach, and one that came into the list whole filled in a patch of sky as the viewer walked the last few
metres. `Weather::set_here` is what the storms add where the viewer stands, by the temperature there;
`Weather::now` is then the more of the level's own weather and that, so rain, snow, fog, wind, wet ground,
lightning and the light follow the viewer into and out of a storm. The clouds' cover, thickness and density are
the level's own weather (`Weather::everywhere`) alone: the storm's cloud is drawn where it lies, and taking what it
adds where the viewer stands reshaped every cloud in the sky as the player walked. `RoughSea` is the sea: its look, swell height, heading, the storms' clock as its time,
and the nearest whirlpools.

The frame carries all of it as one `GpuSea` (`Sea` in the shaders): up to eight places with their skies and
roughness, eight waves, four whirlpools. `cloudWeather` in `clouds.slang` fills the cloud layer in and makes it
heavier over each place, in the clouds' own march and in their shadow map, so a storm far off is a dark mass of
cloud with its shadow under it. Its cloud spreads past its reach, twice as far again and 2.5 km more: overcast at its
edge, thinning out by a ragged edge drawn from two octaves of patch noise into a few scattered clouds, and
lighter as it goes, so a storm stands in a spread of cloud rather than alone in a clear sky. `weatherCurtain` in
`atmosphere.slang` integrates what falls along a view ray through each place's cylinder, under the clouds'
undersides for rain and snow and a few hundred metres up for sand. Rain and snow are lit as the cloud over them
is (`cloudUndersideLight`: the march's own steps towards the sun from just inside the underside, the same sun,
sky and darkening) and hazed by their distance as the clouds are (`cloudsHazed`), so the cloud and what falls from
it are one grey. The sky pass lays it over the sky, in front of the clouds from under them and behind them from
above, and the fog pass over the scene, in front of the fog, which lies low and near, so a curtain reads the same
over the ground as over the sky; the fog is switched on at no density where any place has a fall.

The sea's swell is drawn without moving a vertex. A world of blocks' water is merged quads, flat at the sea's
height, which is the height of a crest. `blockSwell` in `water.slang` walks each top face's view ray across
columns of the world's own grid, each sunk a whole number of steps under the face by `seaSunk` at its middle
(eight waves in pairs a little apart in length and way, so the swell runs in groups whose crests rise and die as
they pass through, each a whole number of times round in 4096 m, their phases worked out on the CPU from the storms'
clock; a whirlpool's funnel added), to the first column's top or the side of the next, as the block shader's small
cubes are walked; smooth, it marches to the swell's own surface. The water is then shaded there: its depth for
what stands in front of it, its normal, white water on crests by a drifting pattern of patches, bent about and
gathered in wide clusters so it lies in no rows. Only faces at the world's `SeaLevel`, a component the engine gives a
world with a generated sea, are walked.

From under those faces, in a trough or a whirlpool's funnel, the faces are no help: the water may lie below the
camera, where no face is. The camera's own stretch of blocks' water (`water_bodies::block_water`) carries its world's
grid and whether it is the sea, and while the camera is under the sea's top the faces' undersides are not drawn;
`blockSeaInsideFragment` draws the swell over the whole view instead, `seaCrossing` walking each pixel's view from the
near plane to where it first crosses the swell, into the water from a trough or out of it from under the water, and
writing that depth. `wavySurface` gives the sea's height there as drawn, so the waterline, the view under the water
and the wet lens start where the swell's water does, not at the faces. `sea::SeaSampler` is
the same function on the CPU with a sine made of sums and products, and `water::sample` takes its `sunk`, slope
and flow for a point in the sea, so Buoyancy and scripts follow what is drawn.

**What the weather leaves, by place.** `weather_maps::update`, after the weather's, keeps four grids round the
viewer, each held to whole cells of the level so a cell keeps what it holds as the viewer moves, and works out a
share of their cells each frame, those not yet known first (`Rolling`). The lying grid's 32 m cells each run `lie`
on the weather `weather_at` gives at the cell's ground height and the open air over the sea: wet, snow, what has
fallen lately, sea ice, and the temperature at that height. The cover grid's half-metre cells hold the highest of
every world of blocks' ground there, read a chunk at a time from each chunk's column tops (kept while the chunk's
`Arc` is the same), and what a ray down meets of colliders that do not move. The sea floor's 4 m cells hold how deep
a block sea is, from its top to its highest ground block. The far ice's 512 m cells, 16 km across, hold how much of
the sea is frozen out to the far view, by `freeze` on the open air over the sea as each lying cell's ice is. The
renderer's `WeatherMaps` takes them, corners in the world's space, and writes them each frame into one buffer the
shaders read through `Buffers::weatherMaps` (`lyingAt`, `coverAt`, `seaFloorDepth`, `seaIceAmount` in `common.slang`
and `water.slang`): `weatherSurface` blends the lying cells' wet and snow at the surface's own height over the
level's own, and skips a surface under cover read a little out along its normal; a particle of a system with
`PARTICLES_SHELTERED` is not drawn under cover; `seaSunk` stills the swell by the ice, calms it by depth and adds
`seaBreakers`, lines of white water whose phase is the distance from the shore (depth over the floor's slope) plus
the longest wave's beat; and `blockWaterFragment` draws a frozen block of sea as ice (`blockIceLit`), floes by a
noise against the ice amount. `seaIceAmount` (and `WeatherMaps::ice_at`) reads the lying grid's ice, blended into
the far ice's over its last two cells, and the far ice's past it, so a frozen sea shows no line where the lying grid
ends. `SeaSampler::with_maps` gives the CPU sea the same depth and ice. Frozen cells near the viewer and every
character get a slab of ice, an Obj of the engine's own with a box collider, so physics bears what stands on them.

**Storms over the network.** `net::storms` sends `Message::Storms`, the `StormsSaved` bytes, reliably: to each
player owed them since joining, and to all when the bytes but the clock differ from what was last sent or five
seconds have passed. A client restores them in `frame_begin`, its clock moved on by half the round trip.

**Weather's sounds.** `storm_sounds::StormSounds`, kept by `GameAudio` and run at the end of its update, makes its
sounds once from filtered noise (`Maker`: rain, wind, surf, near and far thunder), a loop's end laid over its start,
and keeps three looping voices eased to `heard_at` the listener: the weather's rain and wind, the sea's roughness
near its top, all by the Storms component's `sounds`, muffled under cover. A rise of `Weather::flash` from nothing
queues a peal a few seconds on, nearer the sooner it comes.
`fall_sounds::FallSounds`, run after it, makes a waterfall's roar the same way and keeps a 3D voice at the foot of
each of the four falls nearest the listener (`voxear_render::fall_feet`, the splash's own list), matched to the
last frame's by place so a voice stays with its fall, eased in and out.

Scripts reach storms through one native call, `storm_call(what, id, numbers)`, and `storm_state` for the bytes
of `StormsSaved`; a save of the scene keeps those bytes beside the blocks' edits.

**Look packs** (`voxear_engine::look_packs`) are the other thing laid over a level's lighting, and the player's to
choose. A `.lookpack` is the `[sky]`, `[sun]` and `[post]` of lighting settings, partly written, with `[blocks]`. The
pack worn is the world's `Wearing`; the level's own `Sky`, `SunLook` and `PostProcess` are never changed by it. Each
tick `look_packs::update` merges the pack's tables over those three as they are (the same `merge` lighting settings
use over a look) and leaves the result in the world as `voxear_render::WornLook`, and `extract` draws the frame with
that in their place and passes its small cubes on to every world of blocks (`ExtractedFrame::block_voxels`). It is
worked out again only when the level's lighting or the pack has changed, so wearing one costs a comparison a tick.
Weather goes over the worn look as it goes over the level's own. Packs are the engine's (`BUILTIN`), the project's
assets, or files in the player's `Looks` folder beside the saves; the reference of the one chosen is kept in
`look.txt` there, and `Game::wear_remembered_look` wears it as a game starts. A pack's `[water]` is laid over the sea
and each Pool of water as they are extracted (`WaterLook`), and over the water of worlds of blocks as one colour in
the ocean's record. A pack's `[shader]` names a look shader, a `.shader` with a `look` function: the engine writes
every such shader into `project_look_shaders.slang` behind `customLook` (as it writes UI shaders behind `customUi`),
the `post` module is compiled with it, and Composite calls it last with the pixel's colour, by the number and the
values the frame's post settings carry.

**Texture packs** (`voxear_engine::texture_packs`) are the player's choice of pictures, as look packs are of
light. A `.texturepack` names blocks and materials by their assets and gives each pictures. The pack worn is kept by
the game's `Content` (`Worn`), not by a world, so it outlives levels and the editor's swap of worlds. Nothing of a
level changes: `blocks::resolved`, which already gives each of a world's entries its block's look, then has the pack
put a face reference (`texturepack:` and the block's GUID and face) where the block's material was, and
`blocks::look` asks `face_material` for that face's material: the block's own material, or a matt white one, with the
pack's pictures laid over it. A material the pack names is uploaded with the pack's pictures wherever it is loaded
(`Content::material_look`), so whatever draws with it changes in place. Wearing a pack bumps the blocks' version, so
every world resolves and looks again through the path a saved block already takes; `sync` frees what the last pack
left on the GPU first. A game's pack names pictures that are assets; a player's reads files from its own folder only.

**Shader packs** (`voxear_render::shader_packs`, `voxear_engine::shader_packs`) are programs of a pack's own run
over the frame, the player's to choose as the other packs are; the plan and its stages are in
[SHADER_PACKS.md](SHADER_PACKS.md), of which all five are built but for the surface id image. A pack is a `Name.shaderpack` folder: its
`pack.toml` (an asset of kind `ShaderPack`; its `.slang` programs ship beside it as companions) lists options and
`[[pass]]`es, each at one of five points of a view's frame (after the opaque surfaces and the sky are lit, after the
fog, after TAA, in the composite's place, over the finished picture) reading the frame's images it lists and writing the colour or a target of
its own. `PackManifest::parse` checks it; `compile` wraps each program in a file that defines what its pass reads
(`#define PACK_READS_…`, so a function it does not list is not there), the pack's `Options` and targets, and the
fragment shader that calls its `run`, against `shaders/shader_pack.slang`, which has nothing of the engine's own
shaders; `slangc` compiles the passes on threads, and what was compiled before is kept by a hash of its sources. The
engine's `Wearing` resource holds the pack worn, its options and its compile on a thread; `update` puts a compiled
pack in the world as `WornShaderPack`, gives it the level's clock, and while its files are watched compiles it again
as one is saved, a failure leaving the pack drawn before. The renderer makes a pipeline a pass when the pack's
generation changes, and each camera's view (not one through a Portal) has a `PackRecorder` make every image the pack
uses up front, write its `PackFrame` (camera, sun, clock, weather, last frame's exposure, options, image indices and
the block light window's addresses) and add its passes to the frame graph at each point: in place in the scene's HDR
image before TAA (copied first for the pass to read), into images of its own after TAA and over the finished
picture, which the Finish pass then dithers. A pass that reads normals has the depth passes run; one that reads
history has the colour after TAA copied each frame; a kept target is a pair of history images. With no pack worn
none of this is recorded. A pack's `[surface]` programs (`blocks`, `leaves`) light block faces: `compile` builds the
engine's `blocks.slang` again with `VOXEAR_PACK_BLOCKS` and a `project_pack_blocks.slang` it writes (the options, each
program in a namespace, `packBlockColor`), and `CompiledPack::modules` carries it; the renderer makes every pipeline
again from its shaders with that module in place (`pack_modules`), and back without it when the pack goes.
`shading.slang`'s fragment shader keeps the engine's terms apart under that define and hands them, with the face
(`terrainKind` from `terrainShading` says what it is), to the pack, which reads its `PackFrame` through
`Buffers::packFrame`, written for every view. A `water` program is compiled the same way into `water.slang` with
`VOXEAR_PACK_WATER` (`project_pack_water.slang`, `packWaterColor`), handed the water by `waterFragment` and
`blockWaterLit` before the air's haze; a `models` program into `forward`, `meshlets` and `dice` with
`VOXEAR_PACK_MODELS` (`packModelColor`, the engine's terms kept apart as for blocks); a `sky` program into `sky.slang` with `VOXEAR_PACK_SKY` (`packSkyColor`),
handed the sky by `skyFragment` by its parts, the disc and the stars apart, before its colour is written
(`SURFACE_MODULES` lists the modules). A pack's `[shadows]` settings take the look's place in `scene.rs`'s
extraction (the sun's width and tint, the cascades' reach, count and split through `shadows::cascades_in`, virtual
maps or cascades), and its `filter` is compiled
into every module in `SHADOW_MODULES` with `VOXEAR_PACK_SHADOWS`: `shading.slang`'s `sunShadow` then hands the
engine's shadow (`engineSunShadow`), its hard one and the clouds' to `packSunShadow`, and `sunShadowMap`,
`shadowLit` and `shadowCaster` read the virtual pages or the cascades for it. With `[shadows] leaves`
(`ExtractedFrame::leaf_light`) `shader_packs::record_leaf_light` draws the blocks' cascade lists, picked for it
whatever draws the sun's shadows, into a leaf light of their own with `block_leaf_light` (leaves' colour; other faces
dropped in its vertex shader), which the shading passes read beside the shadow maps; the filter reads it, and glass,
as `light.through`, and `sunShadow` leaves `packSunTint` for the shading to tint the light let through. `module_files` writes what each module
includes (the options once, in `project_pack_options.slang`) and `compile` runs its jobs on a few threads. A pass at
the `tonemap` point that writes the colour is recorded by
`post_passes::record` in the Composite pass's place, into the same image, reading the light after TAA and, if it
lists `bloom`, the bloom chain's top level (`bloomScale` in `PackFrame` normalises its sum); the Finish pass then
runs to dither, as for a final pass. Players reach packs from C# (`ShaderPacks`, `ShaderPackScreen`) through the scripting table's
`shader_pack_wear`, `shader_pack_set_option` and `shader_packs_info`; `Game` acts on the requests after the frame,
keeps the choice and options in `ShaderPack.toml` beside the saves and wears them at start. Compiled programs are
kept on disk by a hash of the sources' names and texts (`keep_compiles_in`: beside the saves, or the project's
`.voxear/ShaderPacks`), and a content build compiles the game's packs into `ShaderPacks` beside `Shaders`, which the
game reads first (`read_compiles_from`); a pack is read and hashed as the programs it names and the files of its own
they include (`program_files`). A pass that reads `surface_id` has the renderer make its pipelines again with
`ShaderSet::surface_ids`: the depth pipelines then have a second target, `SURFACE_ID_FORMAT`, which
`depthFragment` (occlusion.slang) fills with each pixel's surface id, and the depth passes draw into it through
`passes::DepthTargets`.

**Faces that join** are a material's matter, as being cut out is: `MaterialData::connected` says its pictures are
five tiles, `resolved` works out from a block's materials (or the pack worn) which of its faces join, the mesher keeps
each such face apart with the faces round it that it joins, and the block shader picks each quarter of the face from
the tile those make it.

**Blocks that meet** mix by an order, not by pairs: each block has an `overlap`, and the higher creeps over the
lower. A quad has no room to say this beside its size, so a face that takes a fringe is drawn with its look's twin, a
second entry of the same material 128 looks on, whose surface flag tells the vertex shader to read the quad's size
and swaying bits as the look that creeps over it and from where. Twins are a fixed distance from their looks so that
a world numbering a new block appends looks and changes none. A second block over the same face is a second quad
in the same place, later in the pool and discarded but for its fringe.

**Grass under a block** is a look worked out from the block over it, never an edit. A `.block`'s `covered` names
the block it shows as while covered; `resolved` turns that into the number of that block in the world, in the same
state (a slab's slab), and `with_covered` numbers it after the world's blocks where it has none, as biomes' blocks are.
`BlockFaces::covered` carries the number. `mesh_made` swaps each such block in its padded copy of the chunk for that
block where `covers_below` says the block over it covers it (a whole block, water, a part whose underside is covered
whole), bottom up so each reads the block over it as it is, and everything after (faces, looks, overlap, tints,
collision) follows. The far rings and far tiles go through the same mesher; the map does the same along its runs. A
change re-meshes the chunks round the block under it too. `BlockWorld::shown` gives the block as drawn, which a
script's ray and `Blocks.DefinitionAt` report, so a covered grass block is mined as its earth. Saves and the network
carry the grass as it is, so they are no larger.

**Portals** *(implemented; light, shadows and sound through them, other levels and the server's checks planned)*.
A `voxear_render::Portal` on an Obj is an opening `size` wide about the Obj and high from it, facing its +Z, that
leads to another Portal. `Carry::between` is what going through does: turned about the near Portal, half a turn about
its up, and set down at the far one, worked from the near Portal's place so small numbers stay small far out.

*Drawing* (`portals.rs`, `shaders/portal.slang`, `draw_portals` in `lib.rs`). A camera's view draws its own world,
then every Portal in sight (`portals::in_sight`) into its depth as a quad (`Portal surfaces`, depth clamped so a
camera standing in the opening is not cut by the near plane), so nothing behind an opening is shaded. For each of the
nearest `PortalQuality::views` whose far side is ready, a child `View` kept per Portal draws the far side into the
same colour and motion targets, after the camera's opaque passes and before its sky and water: `Portal mask` opens a
depth of its own only where the opening is the nearest thing (the furthest depth there, the nearest elsewhere, so
nothing else passes), and the child records the usual passes with a `PortalPass` — no clears, its depth drawn first,
no AO, contact shadows, reflections, GI, glass, particles, smoke, Terrains or sea, the parent's sky tables and cloud
drift, clouds marched only in the opening's rectangle, and the sun's cascades out to 48 m, or none past
`shadow_distance`. Its camera (`portals::Through`) is where going through takes the parent's, in a space of its own
whose middle is the far Portal's place rounded to whole metres: every instance, light, block world corner, plant and
storm is moved into it while extracting (`scene::rebase`), so a far side 30 km off draws to the millimetre. Its
frustum is the opening's rectangle on screen (`rect_in_view`) and the far Portal's plane, which `GpuFrame::cut`
also gives every vertex shader as `SV_ClipDistance0` (`cutAt`), so nothing between the far Portal and its camera is
drawn. `Portal depth over` lays its depth over a copy of the parent's, which the parent's fog and post read; the copy
is taken before the parent's sky, water and glass, so once they are drawn `Depth before the water's` lays theirs
over it wherever they came nearer (kept in `own depth before water`), or the fog went by the sea floor under the
water whenever a Portal was in view. A Portal
seen through a Portal is drawn the same way to `depth` levels deep (at most 2); every opening that does not draw
its far side gets `Portal mist`, which also fades a far side in. Worlds of blocks seen from more than one place
(`BlockWorld::places`) show each view the chunks kept round the place nearest its camera, so the detail kept round a
far side never lies over another place's coarser rings, and a far side is picked without the camera's sight map.

*Going through* (`voxear_engine::portals`). `look` notes where every Obj with a Character Controller, a Rigidbody or
a `PortalTraveller` is before each tick and before Update; `carry_objs`, after each physics step, after Update and
after animation, finds the open, ready Portal whose opening the way since crossed (`crossing`, with a 25 cm margin),
sets the Obj down where `Carry` takes it, a millimetre clear of the far plane, and tells physics
(`PhysicsScene::teleported`: the body or character placed at once, its speed and spin turned) and tick smoothing
(`tick_smoothing::carried`: its kept poses go through too). Each crossing is a `PortalPassed` in `PortalEvents`,
which scripts hear as `Portal.Passed`. A remote Obj whose snapshots lie further apart than anything moves in their
ticks is shown at one or the other, never between (`Replication::sample`).

*Cameras.* After LateUpdate, `carry_views` gives each camera whose subject (its `CameraFollows`, else the body it is
under) is on the other side of an opening from it a `ViewCarry`: extraction, the viewer worlds stream round, and the
renderer look from where that takes the camera. When where a camera looks from goes through a Portal, its subject's
crossing, or its carry changes, the renderer is told (`Renderer::carry_view`) and moves last frame's camera and
view-projection by the same move, so motion vectors and TAA see nothing jump; Objs that went through move their last
model matrices (`carry_objs`). `mark_straddlers` gives each Obj within 1.5 m of an opening a `Straddles`, and
extraction draws its instances a second time on the far side.

*The far side's world.* `find_exits` lists the far Portal of every open Portal within its view distance and 24 m
(56 m once listed) of the viewer or a camera's subject. `blocks::stream` passes each to `BlockStreamer::update_from`
as a `StreamFrom` beside the camera's: each place gets windows of its own, as many levels as the camera's and its
near ones out to `far_side_distance`, a level's windows together (`Area`), work nearest any place first, and coarse
columns shown from each place by its own windows (`show_coarse`). Collision and grown plants follow from the chunks.
`update_far` gives each Portal a `PortalFar`: ready once the ground 40 m round where it leads has stood three ticks,
its mist then clearing over 0.4 s. Rays for the GI are made only of chunks round the camera.

**Post-processing.** Built in and on by default as the Voxear Look. See
[Post-processing and the Voxear Look](#post-processing-and-the-voxear-look) below.

**Reflection probes** *(implemented)*. A Reflection Probe (`voxear_render::reflection_probes`) is a box, the Obj's
unit cube, whose surfaces reflect a cube map taken from its middle or from its capture offset. A capture traces a ray
through each texel of the six faces against the scene the GI's rays see, by ray queries or the software tracer, and
lights each hit as the GI's rays do, with the shine of metals added from the probes, the GI and the sky as last
captured (`ddgiShadeHit`). On the frame a probe is captured, the plants of any Foliage within 64 m of it are added
to the traced instances, and the ray is checked against the flat tops of the sea and Pools (`probeCaptureWater`).
Terrain's and a world of blocks' meshes for rays carry each point's surface's material (the surface with the largest
share there, or the face's; `mesh::PROXY_MATERIAL`). The faces are averaged into mips, then each of six mips is
filtered with GGX for its roughness. Each resolution (64 to 512) is one array of cubes; shading reads each probe's
own, in order of importance and size, box-projected from its capture point, and takes what they leave from the GI's
probes and then the sky. One probe is captured or loaded a frame; a probe captured once can be baked into a `.probes`
file beside its level, which builds ship. A gradient sky's picture is what reflections and captures see of the sky,
from a mip as blurred as the surface is rough, and what the GI's rays that miss take (`ddgiSky`).

**Global illumination** comes in two forms:

- **Baked** *(implemented)*: `voxear_render::lightmapper`, `lightmaps`, `lightmap_uvs`; `shaders/light_bake.slang`
  and `shaders/lightmaps.slang`; `voxear_engine::light_bakes` for the file.
  - **Lightmap UVs** are a second set of UVs per vertex, kept in a buffer of their own beside the vertex buffer at
    the vertex's own place (`Assets::lightmap_uvs`), in cooked models too. A model's own (glTF's `TEXCOORD_1`) are
    used, or made at import (`lightmap_uvs::generate`): charts grown over triangles facing within 60° of their
    average, laid flat, turned into their smallest box (over each convex hull edge), packed in rows with margins
    sized in texels, vertices split where charts meet; before LODs, so LODs keep the splits.
  - **What is baked:** an Obj with a `Lightmap` (scale, cast, receive) gets lightmaps for its Mesh Renderer or
    Model Renderer parts; a `LightProbeGroup` places probes, by hand or filling its box. Each `Light` has a mode:
    Realtime, Mixed (bounce baked) or Baked (bounce and direct on lightmapped surfaces).
  - **The bake** runs in the renderer a few dispatches a frame (`Renderer::start_light_bake`, `light_bake_progress`,
    `take_light_bake`, `cancel_light_bake`): parts are given squares in atlases by area and texels a metre, their
    triangles drawn into them on the CPU (texel centres, then the texels only touched, at the nearest point), and
    each texel traces cosine-spread paths through the frame's top level or software hierarchy (`traceScene`, as the
    GI's rays), each bounce lit by the sun and the bake's lights through shadow rays to points on their shapes;
    probes trace over the sphere into L2 SH. Instances without a casting Lightmap are marked
    `INSTANCE_NO_BAKE_CAST` and passed through. The work is cut the same way whatever the frame rate, and every
    path's randomness comes from its texel and number, so bakes are deterministic. Read back, the sums are finished
    on a thread: an edge-stopping à-trous filter, dilation round charts, BC6H light and BC7 directions.
  - **Storage:** `Level.lightmaps` beside the level, LZ4 over the GPU blocks, part places by scene GUID and Obj path,
    probes as half floats; loaded with the level (`light_bakes::put_on_level`) into a `BakedLighting` resource and a
    `LightmapBake` on each Obj, from bundles too, and shipped by content builds.
  - **Shading:** each instance gets a `BakedInstance` (its lightmap's place, or SH blended from the eight nearest
    probes at its middle with modified Shepard weights, kept while it stands still). The probes are also resampled
    as the bake loads onto a grid of L1 harmonics (`ProbeVolume`, at most 48 cells along its longest side, in a
    buffer), which fog, water, terrain, particles, glass and the rays' hits read where they have no bake of their
    own (`probeVolumeLight`). Directional lightmaps bend the
    light by the shading normal against the bake's. `[post.global_illumination] source` picks Realtime, Baked (the
    DDGI probes are not traced) or Both: lights are ordered Baked, Mixed, Realtime, and beside a bake the DDGI rays
    take only Realtime lights and no sky, so nothing is counted twice; reflection rays read the bake at their hits.
  - Reflection probes are baked on their own (`reflection_bakes`).
- **Real-time voxel GI**, all in Rust and Slang on the GPU:
  1. **Voxelise** the scene into camera-centred **clipmap cascades**, for example 4–6 levels of sparse 64³ bricks.
     Brick storage is sparse, so only surface bricks exist. Cascades scroll toroidally, so moving the camera only
     re-voxelises the newly exposed slabs. Dynamic objects re-voxelise within a per-frame budget. Each voxel stores
     albedo, normal, emission and opacity.
  2. **Inject** light: direct light from the shadow maps and clustered lights, plus emissive surfaces. Last frame's
     GI is fed back in for infinite bounces at no extra cost.
  3. **Gather.**
     - Screen-space probes are placed sparsely (one per 16×16 pixels) and adaptively.
     - Each probe traces short screen rays first, then continues through the voxel field with cone or ray marching.
     - A world-space radiance cache handles distant lighting.
     - Results are denoised temporally and spatially at half resolution, then upsampled with a bilateral filter.
     - Hardware ray tracing replaces voxel marching when present.
  4. **Specular:** voxel cone tracing for rough surfaces, and screen-space reflections with a voxel fallback for
     glossy ones.
  5. Quality tiers scale cascade count, brick resolution and probe density, from integrated GPUs up to high end.

**Lighting looks** *(planned, M5)*. A scene picks a look, a preset for its sky, sun, shadows, fog, reflections and
post-processing together, as `[post]` picks one for post-processing today, and changes any part of it.
**Soft Overcast** is the default: the sky as the main light, a weaker warm sun with soft shadows, haze and sun
shafts, exposure set for interiors, and a soft filmic finish. **Storybook** is stylised: a warm sun through a
canopy into a cool teal forest, tinted shadows, glowing foliage and rich colour. The roadmap's M5 has each one's
settings and what it needs.

### Previews *(implemented)*

A preview is an object drawn on its own into a small image: the editor's Project panel, reference fields, object
picker and Inspector show them, and games ask for them for inventory icons, shop items and the like.

- **What shows** (`voxear_engine::preview_parts`): a material on a sphere; a prefab as all its Objs' meshes where
  they sit in it; a model as all its nodes; a mesh such as `builtin:cube` on its own. A scene or a sound has none.
- **How it looks** (`PreviewOptions`): its size (up to 512 pixels), the background (any sRGB colour, or clear),
  the object's rotation, an offset across the frame, zoom, the field of view (small looks flat, like an icon), the
  key light's direction, colour and strength, the sky's ambient, and exposure. The defaults suit an icon: a
  three-quarter view from a little above, framed to fit its bounding sphere, on a clear background.
- **Drawing** (`voxear_render::previews`, `shaders/preview.slang`): previews are drawn a few a frame, in the frame's
  own graph before the UI, each into its own image at two to four times its size with its own depth, lit as in a
  studio (the key light, a fill from the camera's side, the sky's ambient), then averaged down, tonemapped and laid
  over its background into a cell of one atlas texture, sRGB and premultiplied. The atlas starts at 1024 pixels
  square, splits into power-of-two cells as a quadtree, grows once to 2048 when it fills, and after that gives the
  cell of the preview looked at longest ago to a new one; a preview that lost its cell is drawn again when next
  looked at. Its meshes and materials need only live until it is drawn.
- **Using one**: `Renderer::add_preview(parts, options)` asks for one, `preview(id)` says where it is once drawn
  (the atlas's texture and the preview's rectangle in it, for a UI `Image`), `set_preview` draws it again turned or
  changed, and `free_preview` lets it go. `read_preview` copies its pixels back from the GPU, which
  `preview_pixels` hands over a few frames later, straight alpha, and `PreviewPixels::save_png` writes them.
- **Easy and advanced**: `AssetPreviews::image(content, renderer, "Prefabs/Lamp.prefab", 64)` keeps one per asset
  and size, as the editor uses them; `preview_parts` and `add_preview` take any options.
- **From C#**: `Preview.Of(prefab)`, `Preview.Of("Materials/Gold.material")` or `Preview.Of(someRef)`, with an
  optional `PreviewOptions { Size, Background, Rotation, Offset, Zoom, FieldOfView, LightFrom, LightColor,
  LightIntensity, Ambient, Exposure }`. `IsReady` says when it is drawn, `Save("icon.png")` writes it a few frames
  later, `Texture` and `Region` are for the C# UI to come, and `Release` lets it go (`ScriptPreviews` in the
  engine).

### Post-processing and the Voxear Look *(implemented; DLSS and XeSS planned)*

Every project starts with a finished look, so nothing has to be set up for a scene to look good. Each effect is a
plain setting, nothing is hidden behind a profile asset, and the shaders are short and commented.

**Easy.** Pick a preset and change what you like:

```toml
# In any .scene file
[post]
preset = "voxear"          # or "neutral", "cinematic"

[post.bloom]
intensity = 0.06
```

| Preset | What it is for |
| --- | --- |
| `voxear` (default) | TAA with light sharpening, soft bloom, eye adaptation that keeps nights dark (+0.5 EV compensation), AgX with a little contrast and saturation, a soft vignette and a touch of height fog. |
| `neutral` | Only what keeps the image correct: TAA, AgX with no look, fixed exposure. A clean base to build a look on. |
| `cinematic` | ACES, stronger bloom and vignette, motion blur, a little grain and lens fringing. |

A section only lists what differs from its preset, and unknown keys are errors, so typos do not pass silently. Like
the sky, the last scene loaded with a `[post]` section sets post-processing for the level. Saving a scene writes
the section back as it was written, preset and overrides, not every resolved value.

**Advanced.** Every setting, with its Voxear Look default:

| Group | Settings |
| --- | --- |
| `anti_aliasing` | `mode` (`taa`, `fxaa`, `off`), `sharpness` 0.25, `taa_history` 0.97, `taa_jitter` 1.0, `specular_smoothing` 0.5 (specular anti-aliasing, 0 off) |
| `bloom` | `enabled`, `intensity` 0.04, `scatter` 0.7 |
| `exposure` | `auto`, `compensation` +0.5, `min_ev` −3, `max_ev` +1, `speed_up` 2, `speed_down` 1 (EV per second) |
| `tonemap` | `mapper` (`agx`, `aces`, `neutral` for Khronos PBR Neutral, `reinhard`, `none`), `contrast` 1.1, `saturation` 1.15 |
| `grading` | `temperature`, `tint`, `contrast`, `saturation`, and per-channel `lift`, `gamma` and `gain` |
| `vignette` | `intensity` 0.2, `smoothness`, `roundness` |
| `fog` | `enabled`, `density` 0.004, `height_falloff`, `base_height`, `color` (the sky's horizon when unset), `sun_glow` |
| `depth_of_field` | off; `focus_distance`, `aperture` (f-stop), `max_blur` (pixels at 1080p), `far` (true; false blurs only what is nearer than the focus) |
| `motion_blur` | off; `intensity` (fraction of a frame's motion) |
| `chromatic_aberration`, `grain` | off; `grain.size` |
| `distortion` | off; `fringe`, `angle`, `lens`, `split`, `colours` (`rgb`, `spectrum`), `glitch`, `glitch_speed`, `glitch_size`, `glitch_shape` (`bands`, `blocks`), `pulse`, `pulse_radius`, `pulse_width`, `blocks`, `local`, `tint`, `tint_amount` |

In Rust the same settings are `PostProcess`, a world resource. `ViewOptions::post_override` replaces it for one
view, and `vox render --post <preset>` uses that to compare looks. `Renderer::reset_history` drops TAA and motion
history on camera cuts.

**The passes,** each skipped when its effect is off:
1. **Velocity.** Opaque and sky passes also write screen motion. Each instance keeps last frame's model matrix, so
   moving and spinning objects get correct vectors, and new ones count as still.
2. **Fog:** exponential height fog integrated along each view ray, glowing towards the sun. The froxel volumetric
   fog in [Atmosphere](#rendering) replaces it in M5.
3. **TAA.** The camera is jittered along an eight-frame Halton sequence. Each pixel reprojects last frame's result
   with a nine-tap Catmull-Rom filter, using the nearest surface's motion at edges. History is clipped to the
   neighbourhood's colour box in YCoCg, and blended in a tonemapped space so highlights do not flicker. Fast
   motion keeps less history, and so does what moves on its own, its motion less the camera's at its depth
   (`ownMotionKeep`): swaying leaves keep their detail rather than blurring. History resets on the first frame, on resize and when TAA is switched on.
4. **Depth of field:** a 48-tap golden-angle gather whose weights keep sharp foreground edges from bleeding.
5. **Motion blur:** 12 taps along each pixel's motion, capped at 40 pixels.
6. **Bloom:** six levels down with the 13-tap filter from Call of Duty: Advanced Warfare (Karis-averaged on the
   first level, so single bright pixels cannot flicker), then back up with a tent filter.
7. **Exposure:** a compute pass meters the bloom level an eighth of the screen across (centre-weighted log
   average). It adapts at the configured speeds and keeps its state on the GPU between frames. `vox render` prints
   the adapted EV and the metered luminance.
8. **Distortion,** only while something bends the picture: see [Distortion](#distortion-implemented).
9. **Composite:** the screen's bends, chromatic aberration, bloom, exposure, white balance, contrast and saturation, the tonemapper,
   lift/gamma/gain, vignette and grain.
10. **Finish:** FXAA or contrast-adaptive sharpening (AMD CAS), then a one-code-value dither in sRGB space against
   banding. Without either, the composite writes straight to the output and dithers there.

**Cost** at 1280×720, measured with the GPU timers:
- The Voxear Look adds about 0.25 ms. TAA takes 0.06 ms, composite 0.04 ms and finish 0.03 ms.
- Depth of field, when on, takes about 0.28 ms.

**Since:** colour lookup tables, local post volumes, the settings on the Lighting page and in the Inspector with
undo, `Post` in C#, HDR display output (an encode pass after the UI, see `display`), and the looks' sun canopy
(`SunLook::canopy`, the `canopy` cookie) and near-only depth of field.

**Lenses.** A Camera is perspective or orthographic (`lens::Projection`, its `size` half the height an orthographic
one sees). `lens::Lens` makes either's projection, both reverse-Z: perspective infinite, depth `near / distance`;
orthographic `ORTHO_DEPTH` (4096 m) past the near plane, depth falling evenly from 1 to 0, w 1, TAA's jitter in the
last column. It also gives the frustum's planes (an orthographic box with a far plane), `lod_scale` (pixels a metre at
a metre, or everywhere) and a grown lens for a margin. `GpuFrame::ortho`/`ortho_depth` and `GpuCull::ortho` (half
heights, 0 for perspective) tell the shaders, which turn depth into distance, make the camera's rays and measure
screen sizes through `common.slang`'s `viewDepthOf`, `depthOfView`, `eyeRay`, `towardsEye`, `eyeDistance`,
`clipViewDepth`, `screenDistance` and `cullDistance`, never `near / depth` or `cameraPosition` directly; the
screen-space passes rebuild view-space positions without dividing by depth. Cascades take a box's corners, LOD Groups
and skinning a constant screen share. `PackFrame` carries the same two numbers (`isOrthographic`,
`distanceOfDepth`, `viewRayStart` in `shader_pack.slang`).

**A camera's settings** (`voxear_render::camera`) live on the Camera component, each as a plain camera has it by
default. The lens reads `fov_y_for` (axis, physical lens and gate fit); a lens shift moves the projection with
`Lens::shifted`, and a shifted or custom projection's frustum is read from the matrix (`lens::planes_of`). The far
limit is the frustum's sixth plane and `GpuFrame::clip`, a second plane beside `cut` that `clipAt` writes as
`SV_ClipDistance1`; an oblique clip plane takes `cut` where no Portal does. Layers filter Objs in `extract`'s
`shown`. A background colour and HDR off are post passes (`backgroundFragment`, `clampFragment` with a min blend).
`camera_views` lists the views by target and priority, cameras stacked over one (`CameraOver`) right after it;
`Renderer::look_through_cameras` and `camera_view_list` give each its output and rectangle, a picture camera an
output of its own (`add_picture_output`, registered in bindless and left sampled after its view, drawn first each
frame), and `ViewOptions::over` has a view's picture laid where its depth shows it drew (`post_passes::enlarge` with
`covered_by`). `voxear_engine::cameras::look_through` also gives Camera Screens a glowing material of the picture.

**Camera Rigs** (`voxear_engine::camera_rigs`) move a camera's Obj while playing, after the scripts' LateUpdate and
before `propagate_transforms`, reading targets' places with `world_matrix` so nothing waits a frame. Each rig frames
its targets' box along its turn (+Z with Side View), zoom kept as a half height (`Camera::size`, or a distance by
`fov_y_for`) for the picture's shape in `ViewAspect`, which the window, `vox render` and the Game view set. What it
keeps between frames is a `RigMotion` beside it: its aim, size, the turn it was given and where it put the Obj, so a
script moving or turning the camera is taken as its new place; shakes are hashed noise laid on last. Scripts reach it
as `ComponentKind::CameraRig`; scene files keep `CameraRigData`, its targets as `FileRef`s.

**Drawing in pixels.** `[post.pixels]` (or a worn pack's `[pixels]`, `PackPixels`) makes `extract` draw the view at
`pixels::PixelGrid::drawn`: the shown size over a whole pixel size, rounded up, plus a margin of one each side when an
orthographic camera snaps. The lens grows to cover what is drawn; TAA, FXAA and sharpening are off. Snapping moves
the camera onto the grid of drawn pixels in its own plane, measured from the world's middle (`PixelGrid::snap`), and
keeps the rest, ±½ a drawn pixel. Every pass, post-processing and a pack's included, then runs at the drawn size,
the composite or finish writing a small image of the output's format, and the Enlarge pass (`post_passes::enlarge`,
`enlargeFragment`) fills the view, each drawn pixel a block of screen pixels, read nearest from where the view's
first pixel falls, the rest moving it in whole screen pixels. UI panels and debug draw go on at the view's size after.

**Upscalers.** AMD FSR 3.1 is built in (`fsr3`): AMD's MIT shaders, vendored in `voxear_render/fsr3/amd`,
compiled to SPIR-V by `build.rs` with slangc for the one set of options Voxear uses, their bindings read from
slangc's reflection into a table, and run by a host of Voxear's in one frame-graph pass, FSR's images the view's
own, kept in the general layout. DLSS and XeSS are choices that say why they cannot run.

**Planned: DLSS and XeSS.** NVIDIA DLSS and Intel XeSS, each a choice beside Voxear's own
temporal upscaler, taking TAA's place in the chain: the scene at render size, its depth (reverse-Z), its motion in
pixels, the frame's jitter in pixels, exposure as a 1×1 image, and a reactive mask for what is drawn over the
opaque scene. Each is loaded at run time from its vendor's own library where present, and greyed out where it is
not or the GPU cannot run it. What the vendors' own sources allowed, read 2026-11-15:

| | Licence | Linux | In the repo |
| --- | --- | --- | --- |
| FSR (SDK 2.4: FSR 3.1.6, FSR 4.1.2) | MIT | none official: Windows DLLs; FSR 3.1's HLSL is there without its compiled permutations | may be |
| DLSS (SDK 310.9.16) | NVIDIA RTX SDKs License, accepted by use: attribution and marks, notice before a commercial release, NVIDIA GPUs only | yes, `libnvidia-ngx-dlss.so`, Vulkan | no: downloaded by the user or the launcher |
| XeSS (SDK 3.0.2) | Intel Simplified Software License for the binaries, MIT headers | no: Windows only | headers may be; binaries unmodified with the notice |
- An inspector with live previews.

### Distortion *(implemented)*

Bends in the picture, each parting its colours as it bends: shockwaves, heat haze, portals, lenses, hits and
glitches. Three things bend it, all read by the composite:

- **`Distortion`**, a component (`voxear_render::distortion`): a Shape (Ring, Disk, Ripple, Twist, Zoom, Haze), a
  Facing (Camera, or Flat in the Obj's XZ plane), radius, strength, colour split, width, twist, speed, `blocks`
  for a stepped voxel look, and a duration with looping, growth and destroying its Obj when done.
  `DistortionPlayback` keeps when it started; the engine's `distortion::start` adds it and despawns finished
  bursts. `DistortionPreset` (Shockwave, GroundShockwave, Blast, Ripple, HeatHaze, Portal, Lens, BlockShockwave)
  is the easy way in, `Distortion.Play` in C# and `distortion.play` from the command line.
- **Particle Systems** with `ParticleBlend::Distortion` and a `ParticleDistortion` (shape, strength, split,
  width), drawn by `particleDistortionFragment` with the system's own quads, pictures and fades, never at half
  size.
- **`[post.distortion]`**, `ScreenDistortion`: a lens, a fringe along an angle, a ring about the middle, glitch
  bands or blocks, steps, a tint, and `local` scaling the two above. `ScreenPulses`, a world resource, lays short
  presets over it (`ScreenPulse` Hit, Damage, Shockwave, Glitch) in `scene::extract`; `Distortion.Pulse` and
  `distortion.pulse` start them. Volumes blend it as every other post setting.

**The pass.** `distortion::gather` takes the 64 nearest sources the camera sees into a `GpuDistortion` buffer.
When there are any, or distorting particles, `post_passes` makes a drawn-size RGBA16F image: the **Distortion**
pass draws a quad per source (`distortionVertex`, `distortionFragment` in `post.slang`), then **Particles
(distortion)** draws the particles, both adding into it. Red and green are how far to move the read in UV, blue
and alpha how far colours part. Each is tested against the depth, so what is in front is not bent, and the shapes
are in `distortion_shapes.slang`. The composite's `screenBend` sums the image with the screen-wide bends, and
`splitRead` reads the scene three times, or seven for a spectrum; a frame with nothing bent keeps its one read.

**Cost** at 1280×720 on an RTX 3070, the least of 64 frames (`tests/distortion.rs`): the Distortion pass takes 0.008 ms
for three shockwaves, and the composite 0.062 ms with a lens, a fringe and their bends against 0.065 ms with nothing
bent: its extra reads are lost in the noise, a spectrum's seven included.

### Decals *(implemented)*

Pictures laid onto whatever stands in a box (`voxear_render::decals`). A **`Decal`** component makes one of its Obj:
the Transform's scale is the box, laid along the Obj's Z, with a picture (`DecalPicture`: built in, `Scorch`,
`Hole`, `Splat`, `Crack`, drawn by the shader from integer-hashed noise; or a project picture's GUID), a tint
colour, opacity, glow and its colour, how much it fades on surfaces turned away, and `pixels` for a blocky picture
on block worlds. A Particle System's **`hit_decal`** (`HitDecal`) leaves one where each particle strikes: the engine
reads the strikes back as it does for Hit Events (`ParticleHit`, a frame or two late), finds the system that made
each (its Obj's own or its effect's emitter), and keeps a mark (`HitMark`) in the world's `HitMarks`, sized and
turned by numbers hashed from where it struck, which fades over the last fifth of its life and cools its glow over
the first. The newest 512 are kept.

Drawing is deferred onto the lit picture, as the renderer shades forward: after the opaque passes and before the
sky (`decals::record`), each decal's box is drawn as a cube of 36 corners, only its faces turned from the camera, so
each pixel is drawn once whether the camera is inside the box or out; which faces those are is worked out in the box,
not by winding. Each pixel finds the surface behind it from the depth, places it in the box, and if inside, reads the
picture there with gradients taken before any pixel leaves; the surface's facing comes from how its place changes
pixel to pixel. The picture multiplies the lit colour (`Blend::Filter`), so a surface keeps its own light and shade
and black darkens it; a second pipeline adds the glow of those that glow. Chose multiplying the lit picture over
writing into the surfaces' material before lighting: the opaque passes light as they draw, with no buffer of
materials between, and a mark that darkens and tints is what decals are mostly for. What it costs: a decal cannot
make a surface shinier or rougher, nor change its normal. The 1,024 nearest are drawn each frame, placed and left
together (`MAX_DECALS`).

## Materials and VoxShade

**Shaders.** Shaders are Slang modules. A material is a Definition: a shader plus parameter values. Material
variants inherit from a parent and override only what differs.

**Material variants** *(implemented)*. A `.material` with `parent` (a GUID) writes only the keys it changes, and
`cleared` the keys its parent sets that it puts back to their defaults, `properties.<name>` for one of a custom
shader's properties (`material_variants`). Reading one (`Content::material_data`) lays each file's keys over its
parent's, from the top of the chain down, a custom shader's properties merged one by one, and only then reads
the result as a material, so everything downstream sees plain values. Writing one (`save_material`) compares its
values with its parent's as they come to and keeps what differs. Saving a material uploads its variants again,
found by the `parent` their files name (`material_variants`). Chose writing the differences into the file over
keeping a flag a value: a variant reads as what it is, a parent's change reaches it with nothing to update, and
the content build already ships a parent, as it ships every GUID a file names. A loop is refused, as are chains
more than eight deep. Variants are of material files; a material written into a scene is whole.

**Easy.**
- A material browser with live-rendered presets: PBR lit, unlit, foliage, glass, water, skin, hair, decal, UI, and
  particle lit/unlit.
- Drag a texture onto an Obj and a material is made for it.

**Advanced.**
- **VoxShade:** shaders made of nodes, compiled to Slang.
- Every node has an inline preview, and sub-graphs and custom Slang nodes are supported.
- Hand-written Slang shaders can implement the same surface interface, so graph and code materials mix freely.

**The graph compiler** *(the compiler, the `.voxshade` asset and its panel, previews, work moved to the CPU,
sub-graphs, Slang nodes and work moved to the vertex stage implemented)*. One graph tool serves materials and particle effects, on the canvas generator
graphs use (`graph_canvas`), and what it makes must cost what a hand-written shader costs. Graph tools lose that
in five places, and each has its answer here:

- **Everything worked out once a pixel.** The graph compiles to a typed intermediate form first, where every value
  is given the lowest rate that is still right: once when a material changes, on the CPU, into the material's
  properties; once a particle or a vertex; or once a pixel. Work is moved to the vertex stage only where it varies
  in a straight line across a triangle.
- **Text pasted together a node at a time.** Constants are folded, two nodes doing the same work become one, as
  the generator's compiler already does, and what a pass does not read is left out of it, so a depth or shadow
  pass keeps only opacity and where a vertex goes. Only then is Slang written, as the same `surface`, `vertex`
  and `light` functions a hand-written shader has.
- **Branches that run both sides.** A branch with a picture read or heavy work behind it is a real branch; the
  rest are selects.
- **A shader for every combination of switches.** A graph is one case of the switch project shaders are already
  compiled into, and its own switches are folded when it is compiled, so there are none.
- **Costs nobody sees.** Each node shows what it costs after all of that, each stage how many pictures it reads,
  a particle effect how many bytes a particle takes, and the preview its GPU time. An edit that moves an effect
  off the stateless path says so.

Values being dragged are kept as properties, so dragging never compiles; they are folded in when the graph is
saved. A custom node is a call of its own Slang, which the compiler merges as any step but cannot see into, so it only stands in the way of work moved to the CPU after it. The test:
the built-in shaders made again as graphs draw the same picture in the same GPU time as the hand-written ones.

How it is built so far. Lowering asks each output node for its inputs back through the wires (`lower`), so a node
no output reaches is never lowered. Steps are made through one builder (`ir::Builder`) that does at once what a
later pass would: a step whose inputs are all known is the number it comes to, one that changes nothing (adding
nothing, times one, a vector taken apart and put back together) is its input, and one asked for again with the
same inputs, either way round for those that commute, is the step already made, keyed by its numbers to the bit.
What no output reads is dropped when the program is finished. Each step's rate is the highest of its inputs',
properties and the time counting as once a draw. Writing Slang (`emit`) places every step in the innermost block
all its readers are in, so the steps only one side of a real branch reads go inside it; a Branch is real when a
side holds a picture read or work enough to skip (two instructions behind a condition the same all over a draw,
sixteen behind one that changes from pixel to pixel), settled by placing again until nothing changes. Known
values, what the function is given and properties are written where they are read; every other step is a local
of its own, and the Slang compiler after it does the rest. Hologram and Sway made again as graphs draw the same
pictures as the built-in ones at the same cost on the GPU, which is the test this compiler is held to.

Rates are four: constant, once a material (properties), once a frame (the time) and from place to place. Work
once a material that something changing more often reads is worked out on the CPU (`hoist`): the roots picked,
costliest first, in the room a material has left after its own properties (16 values in all, shared by a
shader's stages), become plain fields `worked0` on after the properties in the struct, the steps only they need
are not written, and the shader registry keeps the steps (`Derived`) beside the shader. Whenever a material's
values are made for the GPU (`content.look`), `shaders::fill_worked` runs those steps on its property values with
the same evaluator the previews use (`eval`) and writes the answers in the slots after them, which the
properties reader reads into the struct. A `.shader` copied from the Slang gets no such values filled.

A surface's work that changes across a triangle in a straight line is moved to the vertex stage (`moved`): a
step is straight when it is a UV, a place or the time, or adds, takes away, puts together or picks from straight
steps, or scales one by what is the same all over a draw. The straight steps the rest of the surface reads, the
costliest first, are packed into four numbers that the shader's `varying(props, VertexInput)` function works
out and `surface` reads from `SurfaceInput.varying`; the steps only they need are not written in `surface`, and
their cost is counted as `vertex`, apart from the pixel's. Every pass's vertex output carries the four numbers
(`VertexOut.varying`): the mesh vertex function, which the mesh shaders share, calls `customVarying` beside
`customVertex`, and the passes that build their vertices their own way, blocks, terrain, grass, dice, impostors
and plant voxels, call `varyingAt` on what they built, so a custom material reads the same numbers whatever
draws it. A hand-written `.shader` may declare `varying` too. `Options::vertex_stage` turns the move off.

Previews are worked out on the CPU, not drawn on the GPU: a node's value at each pixel of a 72-pixel ball,
from the same steps lowered with every node's value kept (`lower_all`), so a preview is what the shader works
out, and an edit needs no shader compiled to show it.

A sub-graph is worked into each graph that uses it while that graph is lowered, not compiled on its own and
called: its nodes are lowered through the same builder, with its Input nodes reading the values wired into the
Sub-graph node, so every fold, merge and cut reaches across it, and two uses with the same inputs are one. Its
steps count against the Sub-graph node, and its errors are said there. The shader registry keeps the project's
sub-graphs apart from its shaders (`Library`, by GUID), so a reference is typed and survives a rename; the node
keeps the sub-graph's ports as last read, for the canvas, and the editor brings them up to date. A Slang node is
the one thing the compiler cannot see into: it is a call (`Op::Call`, its other outputs `Op::CallOut`) of a
function declared once, its name made from everything about it, so it is merged as any step is, but never folded,
run on the CPU, or hoisted out of the GPU's work; its cost is a guess from its code. Reading Slang into the
compiler's own steps, as planned at first, would let it see into a custom node too, at the cost of a Slang reader
of its own; the opaque call costs nothing a hand-written shader would not.

A `.voxshade` file is the graph, not its Slang. The shader registry compiles a graph's file wherever a
`.shader`'s source is read (`shaders::graph_source`), in the editor and in a build alike, so nothing downstream
knows the difference, and a graph that does not compile is a shader with an error, named by node. The panel
compiles the graph itself at every change, in well under a millisecond, for the costs and errors it draws; the
renderer's compile follows each save on its own thread, as any shader's does. Chose a side column of the
panel's own for a node's values over the Inspector the generator graphs use: a VoxShade shader's nodes have few
values, mostly the numbers an unwired input takes, and the properties belong beside the graph they are read in.

A tool builds a graph through the editor's calls (`editor/voxshade_calls.rs`): `voxshade.read` gives the file's
graph as JSON with each node's ports and what the compiler says of it, `voxshade.kinds` the nodes it can hold, and
`voxshade.node.add`, `.set`, `.remove`, `voxshade.wire`, `voxshade.unwire` and `voxshade.property.set`, `.remove`
change it a step at a time, or `voxshade.write` whole. A port is named by its number or its label; a wire is
refused where the panel refuses the drag (`voxshade_panel::allows`). A graph open in its panel is changed there,
as a step to undo, and one that is not is written to its file; either way the save compiles it, as an edit in the
panel does. Chose the same JSON the file holds over a language of its own for nodes: what `read` gives,
`write` takes back.

**Compilation.** Permutations are tracked and compiled in parallel in the background. A pipeline cache persists
across runs, and the build pipeline pre-compiles the permutations used by shipped content.

## UI (Voxear UI) *(implemented: tree, layout incl. grid, text, drawing, markup, style sheets, transitions, pointer and keyboard, scroll/list/tree views, input controls, split views, tabs, dropdowns, docking, default theme, the game's UI in C#, UI panels in the world; data binding planned)*

**Recommendation from research.** Build our own retained-mode UI on the Linebender and Servo crates, rendered by our
own Vulkan code.

Nothing off the shelf meets all of these requirements together:
- one system for the editor and games
- screen space and world space
- rendering through our ash renderer
- markup with stylesheets
- C# binding
- shipping licence

In particular:
- Slint, iced, Xilem, Vello and Bevy UI are tied to wgpu, Skia or GL. Slint's royalty-free licence also forbids
  exposing its APIs, which an engine does.
- RmlUi has no shaping or BiDi.
- Noesis is paid per project.
- A web-based editor cannot provide the in-game UI.

The building blocks are already the Rust standard, and all are MIT, Apache or MPL:
- **taffy** for flexbox, grid and block layout
- **parley + fontique + harfrust + ICU4X** for shaping, BiDi, line breaking and font fallback (CJK included)
- **swash** for rasterising hinted glyphs. It sits on the same font data as parley, and skrifa (Chrome's font
  backend on Linux) remains the option if its hinting ever falls short.
- **cssparser + selectors** for the stylesheet engine

What we write is the cascade, tokens, transitions, widgets, the renderer, and the C# binding layer.

**What exists now** (`voxear_ui`, and the UI pass in `voxear_render`):
- A retained tree of elements, laid out by **taffy**, a layout engine implementing CSS flexbox, grid and block
  layout (Bevy's UI and Dioxus use it too). Flexbox and grid are both exposed: `display: grid` with
  `grid-template-columns: 120px 1fr`, `repeat()`, `minmax()`, `grid-column: 1 / span 2` and the rest, which taffy
  parses itself, so the syntax is exactly CSS's. The inspector's label and field rows are a two-column grid. Text joins the layout through a measure callback: parley shapes it at the width offered, so
  wrapping text gets the right height. taffy caches layouts, so only what changed is laid out again.
- Layout is in logical pixels; text is shaped at the display scale, so hinting and line breaks match the pixels
  it lands on. Every element is positioned (`position: relative`), so `position: absolute` places a child in its
  parent, as in Unity's UI Toolkit, not in the nearest positioned ancestor as CSS's `static` default would.
- Text is shaped by parley from the system's fonts (fontique), Inter first for the UI and JetBrains Mono for
  numbers, with fallbacks. swash rasterises each glyph hinted at its physical size into a 1024² coverage atlas,
  packed in shelves, and glyphs are placed on whole pixels.
- `Ui::frame` lays out what changed and returns quads: SDF rounded rectangles with borders, and glyphs. Nothing in
  `voxear_ui` touches the GPU, so it is tested without one.
- The renderer draws every quad in one draw call after post-processing, from a per-frame buffer. Colours are linear
  and premultiplied and the output is sRGB, so blending happens in linear light. Text coverage is leaned back
  towards how the face looks in a design tool, since linear blending makes light text on dark look heavier.
- The atlas uploads only when new glyphs appear: every frame carries it shared and versioned, so the renderer
  uploads a new version even if frames were skipped. When it fills it starts again and redraws.

```rust
let mut ui = Ui::new();
let panel = ui.panel(ui.root(), Style::column().at(12.0, 12.0).padding(12.0).radius(10.0).background(Color::hex(0x111216)));
let row = ui.panel(panel, Style::row().spread());
ui.label(row, "GPU", TextStyle::default().color(Color::hex(0x8b8c96)));
let gpu = ui.label(row, "–", TextStyle::default().mono());
ui.set_text(gpu, "0.43 ms"); // costs nothing when unchanged, so call it every frame
renderer.set_ui(&ui.frame(width, height, scale))?;
```

The first thing built with it is the stats overlay (see [Debugging and profiling tools](#debugging-and-profiling-tools)).

**Markup and style sheets** *(implemented)*. A `.vui` document says what the elements are, and `.vss` sheets say
how they look, as UXML and USS do in Unity:

```xml
<vui>
    <Style src="StatsOverlay.vss" />
    <Panel name="stats" class="stats">
        <Panel name="header" class="header">
            <Label class="title">Stats</Label>
        </Panel>
        <Panel class="row"><Label>GPU</Label><Label name="gpu" class="value">–</Label></Panel>
    </Panel>
</vui>
```

```css
:root { --surface: #111216eb; --accent: oklch(70% 0.14 275); }
.stats { position: absolute; left: 12px; top: 12px; padding: 12px; gap: 6px; border-radius: 10px;
         background-color: var(--surface); border: 1px solid #2a2b30; font-size: 12px; }
.header:hover .title { color: var(--accent); }
.collapsed .body { display: none; }
```

- **Elements:** `Panel`, `Label` and `Button`, each with `name`, `class` and `style` (declarations that win over
  sheets). Text is the element's content. `<Style src>` attaches a sheet to the element it is in.
- **Selectors:** USS's set, which is types, `.class`, `#name`, `*`, the states `:hover`, `:active`, `:focus`,
  `:focus-visible`, `:disabled` and `:checked`, and descendant and `>` combinators. `:root` is the element a sheet is attached to,
  so each document keeps its theme tokens at its own top.
- **The cascade:** the style given in code first, then matching rules from least to most specific (a nearer
  sheet, then a later rule, wins a tie), then inline declarations. Text styles and custom properties
  (`--name`, read with `var()`) are inherited, as in CSS. Only what changed is styled again: a class, state or
  style changed on an element restyles that element, and what is inside it only when a selector asks that of an
  ancestor (`.dark .label`) or what it inherits changed. Each sheet files its rules by the name, class or type
  they style, so an element is checked against those that could match it, not every rule. With the editor's
  1,300 elements and 437 rules, an idle frame went from 8 ms of styling to none *(implemented)*.
- **Properties:** CSS's names for flexbox layout, sizes, margins, padding, gaps and positions, plus
  `background-color`, `border`, `border-radius`, `opacity`, `pointer-events`, `color`, `font-size`,
  `font-weight` and `font-family`. Lengths are `px` or `%`. Colours are hex, `rgb()`, `rgba()`, `oklch()` or a
  few names.
- **Mistakes** are reported once each, with the file, line and what was wrong, such as
  `Stats.vss:12: unknown property 'colour'` or `Test.vui:2:3: unknown element <Lable>`. A broken rule is
  skipped, as browsers do, and the rest of the sheet still applies.
- **The pointer** sets `:hover` on the element under it and everything it is in, and `:active` while pressed.
  A press and release on the same element is a click, which code reads with `ui.clicked(node)`, as the overlay
  does to fold itself away. When what was pressed is built again before the release, as a panel rebuilt by a
  value typed a moment before, the release clicks what is under the pointer then, if the pointer has hardly
  moved (5 pixels). A double click is two clicks within 0.4 seconds and 5 pixels, as desktops tell them, so it
  holds when the first click rebuilt what it landed on. Disabled elements cannot be clicked, and
  `pointer-events: none` lets the pointer through. A document's container lets it through too, so UI over a game
  takes only the clicks it is under.
- **Overflow.** `overflow: hidden` cuts off what an element holds at its edge, its own text included, so a
  label in a table's cell keeps a long line within its column instead of running over the next.
- Code finds elements by name with `ui.find(document, "gpu")`, and changes them with `set_text`, `add_class`,
  `set_enabled` and the like.

**Controls** *(implemented: scroll, list and tree views)*:
- **ScrollView**, or any element with `overflow: scroll`: children are clipped to its padding box and moved by
  its scroll offset. The wheel scrolls the innermost one under the pointer that can still move that way, and
  a thin scrollbar floats over the right edge, as in Linear, to drag or click. Children of a scrolling element
  keep their size rather than shrinking to fit, as in Unity's ScrollView. Clipping happens in the vertex
  shader, which trims each quad to its clip rectangle, and whatever lies wholly outside is never drawn.
- **ListView** keeps elements only for the rows on screen, so 100,000 items cost what 20 do. As in Unity, rows
  are built once by `make` and filled by `bind` whenever they show a different item, and are reused as the list
  scrolls. Rows match `:selected`; a click selects, Ctrl adds or removes, and Shift extends. A click on a row also
  gives the list focus, and then the arrow keys move the selection, Shift extending it, with Home, End and the page
  keys; in a tree, Right opens an item or goes into it, and Left closes it or goes to its parent, as desktops'
  trees do.

  ```rust
  let log = ui.list_view(panel, 18.0, lines.len(), ItemFns {
      make: |ui, row| { ui.label(row, "", TextStyle::default()); },
      bind: move |ui, row, index| ui.set_text(ui.children(row)[0], &lines[index]),
  });
  ```

  Markup can declare one (`<ListView name="log" item-height="18" />`), and code then gives it items with
  `bind_list`, as Unity does with `itemsSource`.
- **TreeView** is a list of the open items of a tree, by `u64` id: rows indent by depth, a chevron opens and
  closes them, and selection follows items rather than rows. The Hierarchy and the Project's folders are tree
  views. Every row ends in a `row-bar`, which the default theme shows as an accent bar down a selected row.
- **The editor is built from these.** Every long list in the editor (Hierarchy, Project, Console, inspector
  arrays) is a virtualized list or tree view, never one element per item.
- **In a game's scripts** *(implemented)*, `ListView<T>` and `TreeView<T>` are these views, made in code as the
  other elements are, with Unity's `makeItem` and `bindItem` as `MakeRow` and `BindRow` (a label of the item's
  text without them). A list sends its count, and a tree its items as ids with their parents' (`ui_items`, API
  31); the engine's `GameUi` queues what the views make and bind, and after the scripts' updates it lays the UI
  out (`Ui::prepare`) and has the scripts make and fill those rows in one JSON call (`fill_rows`), so a row shows
  its item in the very frame it scrolls on. The selection is the element's value: a list's index, or a tree's
  item id, which the scripts give each item and keep across a `Refresh`.

**Input controls** *(implemented)*. Each is made of ordinary elements with classes, so a sheet can restyle
every part:
- **TextField**: one line, or several with `multiline`. Editing is parley's own: the caret and word movement,
  selection by drag, double click (a word) and triple click (a line), Ctrl+A/C/X/V, Ctrl+Backspace and Delete
  by word, a placeholder while empty, and input-method composition with `ime_area` for the candidate list. A
  long line scrolls to keep the caret in view, and the text is clipped to the field. A multiline field scrolls
  down to keep the caret in view too, and with the wheel, showing a thumb as a scroll view does; Page Up and Page
  Down move by a field's height, and Ctrl+Home and Ctrl+End go to the start and end. **Undo**: Ctrl+Z undoes a
  word typed at a time, or each other change, and Ctrl+Shift+Z or Ctrl+Y redoes; text set from code starts the
  history again.
- **Toggle** (a switch: a 28 by 16 pill with a sliding knob, or a ticked box with the `checkbox` class),
  **Slider** (dragged, or moved by the arrow keys, with an optional step, and its value shown in mono to as many
  decimals as the step has) and **Foldout** (a header with a chevron that opens and closes its content; markup
  children go inside it).
- **Segmented**: a row of segments, each text, an icon or both, exactly one on, for modes such as the transform
  tool or the pivot (`<Segmented value="1"><Segment icon="move" />...</Segmented>`).
- **Focus and the keyboard:** clicking a control focuses it, Tab and Shift+Tab walk the controls in tree order
  (skipping hidden and disabled ones), and the focused one matches `:focus`. It matches `:focus-visible` too when
  Tab reached it, or when it is a text field, as in browsers; the default theme draws focus rings on that, so a
  button pressed with the pointer keeps no ring as if marking what was pressed last. Enter and Space press a focused
  button or toggle, and Escape lets go. While a text field has focus, keys belong to it (`wants_keyboard`),
  so typing a W never moves the camera, and in the editor Ctrl+Z, Ctrl+Y and Ctrl+D are the field's, not the
  scene's.
- **Events**, read during the frame like clicks: `ui.changed(node)` when the user changed a value,
  `ui.submitted(field)` for Enter, and `ui.double_clicked(node)` for a second click in quick succession. Setting
  a value from code is not a change.
- **The clipboard** is a trait the window provides (`voxear_engine::ui_input::SystemClipboard` wraps the
  system's, through arboard), so `voxear_ui` holds no platform code and tests use an in-memory one.
- `voxear_engine::ui_input::handle` turns every winit event into the UI's calls, and returns whether the UI used
  it, so the game leaves it alone.

**Split views, tabs and dropdowns** *(implemented)*, which docking and the editor's panels are made from:
- **SplitView**: two panes either side of a divider the pointer drags. The first pane keeps its size and the
  second takes the rest, each kept above a minimum, as in Unity's TwoPaneSplitView. A negative size keeps the
  second pane's size instead (a panel on the right, such as the Inspector), and `split_view_fraction` (or a
  percentage `size` in markup) keeps the first pane's share as the window resizes. While a divider is hovered or
  dragged, the default theme lights a short handle across its middle (`split-handle`), drawn over everything so
  no panel's edge hides it.
- **Tabs**: a row of tab buttons over pages, showing the selected one (`:checked` on its tab).
- **Dropdown**: opens its options in a **popup layer** that is always drawn above everything and takes the
  dropdown's text style. The list is at least as wide as the field and as wide as its longest option needs, unless
  `set_dropdown_popup_width` fixes it, and opens below the field, or above it when there is no room below, kept
  inside the window either way (as context menus are). A choice, Escape or a press anywhere else closes it, and
  that press goes no further. The arrow keys change the choice while it is focused.

**Docking** *(implemented)*, the editor's layout: a `DockSpace` is a tree of split panes whose leaves are
tabbed areas of panels.
- Dragging a panel's tab onto another area's middle adds it there as a tab; onto an edge (the outer quarter),
  it splits that area. A ghost of the tab follows the pointer and a preview shows where it will land. Areas
  left empty fold away, and a press that never moves stays a click on the tab.
- A panel keeps its own elements wherever it goes, so a half-typed field or a scrolled list survives a move.
- The layout reads and writes as text, for the editor's layouts and saving between sessions:
  `row(240, [hierarchy, project], column(420, [scene, game*], [console]))`, where `row` and `column` give the
  first part's size in pixels (or the second's, negative, or the first's share, as `57%`) and `*` marks the
  showing tab. Divider moves and tab choices are part of it. Panels a layout leaves out join its first area, or,
  with `set_dock_layout_closing_rest`, are closed.
- **Closing and opening panels.** `close_dock_panel` takes a panel's tab away, folding an area left empty, and its
  elements stay alive out of sight; any panel can close, the last one too. `open_dock_panel` brings it back as a
  tab beside a panel it shared an area with, or in the first area, and `open_dock_panel_beside` beside another.
  Each area and floating window has an options button at its tab bar's right end, which `dock_menu_clicked`
  reports with the panel showing there, for the window's menu. `dock_panels` lists every panel with whether it is open, and
  `dock_tab_context_clicked` says whose tab was context-clicked, for a menu; a context click on a tab bar's empty
  part is one on its tab showing.
- **Where a dragged tab lands.** Over a tab bar it joins that area or floating window as a tab; near an area's
  edge (its outer quarter) it splits the area; in the middle of another area or window there is nowhere to dock,
  so it goes out on the desktop in a window of its own, as Unity's floating windows do. In the middle of where it
  came from, it stays.
- **Floating windows** *(implemented)*. A panel floats in a window of its own over the dock with
  `float_dock_panel`, which the editor no longer offers (its Float goes out on the desktop), though layouts that
  hold such windows still open them, with Float to take them out and Dock to put them back. Dragging the
  window's bar moves it, the grip in its corner resizes it, and both stay inside the dock. Its tabs dock again as
  any tab does (or with Dock on the menu, `dock_floating_panel`); other tabs dropped on its tab bar join it. A
  window is the dock's last child, so it is drawn over the areas yet under menus opened from it. Floating windows
  follow the tree in the layout's text, each with its place and size:
  `row(240, [hierarchy], [scene]) float(600, 80, 420, 320, [inspector])`, so they are kept between sessions too.
- **Desktop windows** *(implemented)*. A floating window can be a window of the desktop's own instead, out of the
  main window altogether: `float_dock_panel_in_window` (Float on a tab's menu in the editor), which takes a
  floating window out whole or else the panel alone at its area's size; a tab let go outside every area or past
  the window's edge it was dragged in, or a floating window's bar let go past the main window's edge; or a tab dragged out of a desktop
  window that holds others. `dock_windows` lists them (`DockWindow`: its `DesktopWindow` id, panels, the title
  showing, its size and, where the desktop says, its place), for whoever owns the windows to open one for each,
  and `set_dock_window_size` and `set_dock_window_place` tell the dock what the desktop did to it. The desktop
  moves and resizes it, so it has no grip, and a press on its bar is handed over (`take_window_move`) for the
  desktop to move it while the button is down. Its tabs dragged onto the main window dock there, and tabs dragged
  onto its bar join it, as any floating window's do. In the layout's text it has its size, and its place when
  the desktop said: `window(420, 320, [inspector])` or `window(420, 320, 1600, 90, [inspector])`.

  Underneath, an element shown in a desktop window stays in the one tree, styled and laid out with everything
  else, so nothing in it is rebuilt as it moves out and back. It is placed at the screen's top left at its
  window's size (moved there after a layout, as only a layout says where its parent is), so its coordinates are
  its window's own: `rect` of anything in it, and the pointer in that window, need no converting. `frame` leaves
  it out and `window_frame` draws it, with its own glyph atlas upload. `set_pointer_window` says which window the
  pointer is in before its moves and presses there; it then finds only what that window shows. Menus and
  dropdowns opened there open in a layer of that window's (`window_of` says which window an element is in), a
  dragged tab's ghost and preview follow the pointer from window to window, and `show_over_window` moves the
  caller's own overlays, such as the editor's object picker, over the window of the field that opened them, and
  back. Everything in the UI is drawn at the main window's display scale, so a desktop window on a screen of
  another scale shows it at the first screen's size.

  ```xml
  <DockSpace layout="row(240, [hierarchy], [scene, inspector])">
      <DockPanel id="hierarchy" title="Hierarchy">...</DockPanel>
      <DockPanel id="scene" title="Scene" />
      <DockPanel id="inspector" title="Inspector">...</DockPanel>
  </DockSpace>
  ```

**Transitions** *(implemented)*: `transition: background-color 120ms ease-out, opacity 0.2s` eases colours and
opacity when the cascade changes them, as hover, focus and selection do. Easing follows CSS's curves (`linear`,
`ease`, `ease-in`, `ease-out`, `ease-in-out`), colours blend in linear premultiplied space, and nothing animates
the first time an element is styled. Transitions run on the UI's clock, which `ui.advance(seconds)` moves each
frame; until it is first called, styles change at once, so a caller without a clock never sees a colour stuck
mid-fade.

**Keyframe animations** *(implemented)*: a sheet names keyframes as CSS does, and `animation` plays them:

```css
@keyframes busy-pulse { from { opacity: 1; } to { opacity: 0.25; } }
.status-dot.busy { animation: busy-pulse 700ms ease-in-out infinite alternate; }
```

- Stops are `from`, `to` or percentages, and several may share a block (`0%, 100% { ... }`). Colours and opacity
  animate, as they transition, and a stop's values are read as the element's own are, `var()` included. A stop
  left out at either end shows the element's own value.
- `animation: <name> <time> [easing] [delay] [<count> | infinite] [alternate]`: the easing applies between each two
  stops, as CSS's does; a count plays it that many times and then the element shows its own value again.
- An animation goes on from when it began while the element is styled again, and starts over only when the
  animation itself changes. `ui.is_animating()` is true while one plays. The editor's status dot breathes this way
  while the scripts build.

**Backdrop blur** *(implemented)*: `backdrop-filter: blur(16px)` shows the 3D view under an element blurred, with its
background over it, as frosted glass, inside its rounded corners. When a frame's UI has such an element, the
renderer keeps the finished view as an image of its own (the path FXAA takes anyway), halves it three times with the
13-tap filter bloom goes down with, which blurs as it shrinks, and the UI pass samples the smallest, four times
around each point so its texels never show (`post_passes::blur_for_backdrop`, `ui.slang`). It blurs the view, not
other UI, which is what overlays over the view sit on; a frame with none pays nothing.

**Icons and shapes** *(implemented)*:
- **Icons** are Voxear's own line icons (`voxear_ui::ICONS`: chevrons, play controls, tools, object and asset
  kinds, the Voxear mark), drawn on a 24-unit grid as SVG path data. Each is rasterised by swash's zeno into the
  glyph atlas at its exact pixel size, its lines 1.5 physical pixels wide at any size, so it is as crisp as text,
  and drawn in its element's text colour. `<Icon icon="move" />`, `ui.icon(parent, "move")` or
  `ui.icon_button(parent, "plus")`; a Button in markup may hold an icon and a label.
- **Images** show part of a texture the renderer holds, such as a preview: `<Image />` or `ui.image(parent)`,
  then `ui.set_image(node, Some(ImageRef { texture, uv }))`. The UI holds no textures itself; `texture` is the
  renderer's bindless index, `uv` the part of it, and `Renderer::add_texture` uploads a picture for one. An image
  fills its box, its corners round with `border-radius`, and the pointer passes through it; drawn smaller than
  its texture, it samples the mip that suits its size. `aspect-ratio` (`16 / 9`) keeps an image's shape as its
  width changes. Text that does not wrap still takes its `text-align`.
- **`box-shadow`** (`0 16px 40px rgba(0,0,0,.4)`, with an optional spread) draws a Gaussian-blurred copy of the
  box under it, cut out of the box as CSS's is. A spread with no blur makes a crisp ring, and a 1px offset a
  hairline under a header.
- **`border-style: dashed`** (or `dashed` in `border`) dashes a border, for drop targets such as Add Component.
- **`line-height`** sets the height of each line of text, so 12px text sits on a 16px line as in the design.
- **`z-index`** above 0 draws an element and its children after everything else, higher ones last, as for the
  split handles. The pointer still finds elements in tree order.
- **Shapes** (`ui.set_shapes`): lines with round ends and circles drawn on any element, for gizmos and graphs.
- **See-through elements** (`ui.set_see_through`): an element that is a window onto what the renderer drew under
  the UI, such as a 3D view. What the UI drew before it is cut away inside it, a quad partly inside drawn as the
  parts around it, so what lies under a floating window does not show through the view in it.
- **Gradients** (`ui.set_gradient`): an element filled from one colour at the left to another at the right, and,
  if asked, down to a third at the bottom, rounded as its corners are. The colours blend in sRGB, as people see
  them, so a hue bar or a colour picker's square looks even.

**The colour picker** *(implemented)*: `ColorPicker`, a group of ordinary elements built in code and asked each
frame, as design tools and Unity have it.
- A square of saturation (across) and brightness (down) for the hue picked on the bar under it, each with a mark
  that follows a drag, which holds at the edges when the pointer goes past them.
- The colour before and now side by side, its hex code, and its red, green and blue from 0 to 1 to type. A field
  being typed in is left alone while the rest follow.
- **HDR colours** add an Intensity in stops, a slider and a field from -10 to 10, which brightens the colour past
  white in linear light. `PickedColor::from_linear` splits an HDR colour into a colour and its intensity (the
  brightest channel above 1 becomes the stops), and `to_linear` puts them back, as Unity's HDR picker does.
- `update` returns the colour when it changed that frame; the default theme styles it (`color-picker`).

**Menus and dragging** *(implemented)*:
- **Context clicks**: the secondary button's press and release on one element (`ui.pointer_secondary`,
  `ui.context_clicked`). On a list or tree row that is not selected, it selects the row first, as file managers do.
- **Menus** (`ui.open_menu(owner, at, &[MenuItem])`): a `menu-popup` of items at a point, in the popup layer, moved
  back inside the screen once laid out. Items can be checked (with a tick), disabled, carry a shortcut shown at the
  right, or be separators. A choice comes back through `ui.menu_choice(owner)`; Escape or a press elsewhere closes it.
- **Dragging** (`drag`): a press that moves four pixels picks up what was pressed, the innermost of a row of a list
  whose rows drag (`ui.set_rows_draggable`) and an element made draggable (`ui.set_draggable`), and a `drag-ghost`
  with its text follows the pointer. An element that takes drops (`ui.accept_drops`) is marked `drop-hover` while
  it is under the pointer, and letting go on it is a drop onto it (`ui.dropped_onto`, with a `DragSource` saying
  what was dragged). Letting go elsewhere in a row's own list is a drop in the list, the row under the pointer
  marked `drop-target` (`ui.dropped`, or `ui.dropped_item` for a tree). A list whose rows take drops
  (`ui.accept_row_drops`) also takes what is dragged from elsewhere onto its rows, marked the same way before, onto
  or after the row under the pointer (`ui.dropped_on_item`), while its own rows still land in it as rows. Either way
  the release is no click.
- **Rich text** (`RichText`, `ui.rich_label`): a label whose words are bold, italic, code, struck out or
  highlighted, with links that `ui.clicked_link` reports. Each span shapes as its own run, so its colour, ground
  and lines are drawn with it; `link-color`, `code-background` and `mark-color` come from the text style, and
  italics and bold are slanted and thickened when a font has no such face. `white-space: nowrap` keeps a line
  whole, as list rows do, and `text-align` still places it in its box (at the start when it does not fit), so a
  list's columns of numbers line up on the right.
- **Icons in tabs and foldouts:** a `DockPanel`'s `icon` (or `add_tab_with_icon`) shows before its title, and
  `set_foldout_icon` before a foldout's; `foldout_header` takes buttons or a switch after the title, which work
  without opening or closing it.

**The default theme** (`crates/voxear_ui/theme/Default.vss`) is on every `Ui`'s root: the editor's design
(see the editor's design below), with its tokens as `--vx-*` variables, for buttons, fields, switches and
checkboxes, sliders, segmented controls, foldouts, list rows, split dividers, tabs, dropdowns and docking, with
120 ms ease-out transitions on what the pointer touches. Text is 12px Inter on a 16px line. A sheet of your own
overrides any of it, and redefining the `--vx-*` variables is the quickest way to retheme. `Ui::bare()` starts
without it.

**Themes** *(implemented)*: a `Theme` makes every `--vx-*` colour from three choices, as Linear makes its themes: the
base, the ground under every panel; the accent; and the contrast, from 0 to 1. The colours are worked out in OKLCH,
where equal steps of lightness look equal whatever the hue, so any base and accent give a theme that holds together.
- A dark base makes a dark theme and a light base a light one. Panels sit a little lighter than the base, text runs
  from them towards white or black, and each surface and line lies a set distance along the way, so a field is
  always a little further from its panel than a hover, and a line further still.
- Surfaces take a faint tint from the base and the accent, as the default theme's do. The base's share is capped,
  so a strongly coloured base does not colour every word.
- Contrast moves text further from the panels and spreads the surfaces and lines apart. A light theme takes bigger
  steps than a dark one, because small steps in lightness are harder to see near white.
- Colours that mean something keep their hue: success, warning, prefabs and the axes. A light theme makes them
  darker, so they read on white.
- `Theme::DARK` gives the default theme's own colours, close enough that nobody could tell, and `Theme::LIGHT` is a
  pale grey base with a deeper accent that reads on white. `ui.set_theme(&theme)` puts a theme on a UI, after the
  default theme and before your own sheets, so they still win.

```rust
ui.set_theme(&Theme { base: Color::hex(0x1a1612), accent: Color::hex(0xe2a04a), contrast: 0.6 });
```

**The game's UI in C#** *(implemented)*. A script loads a `.vui` document from the project, and its `<Style src>`
sheets from beside it, finds elements by name, and changes them:

```csharp
var hud = UiDocument.Load("UI/Hud.vui");      // null if it cannot be read, with the reason in the Console
var score = hud.Find("score");                // null if there is no such element
score.Text = "0";
hud.Find("bar").AddClass("full");             // RemoveClass, ToggleClass and HasClass too
hud.Find("pause").Clicked += () => Paused = true;
hud.Find("volume").Value = 0.8f;              // a Slider's value; Checked for a Toggle
hud.Find("hint").Visible = false;
hud.Close();
```

- The game's documents live in a Voxear UI of their own, with its own glyph atlas, so a game's sheets never touch
  the editor's and the editor's never touch the game's. The default theme is on its root as on any other.
- It is laid out for the game's area and drawn there, under the window's own UI and over the game's view: the
  whole window in a player, the Game view in the editor while it plays. The renderer draws both in one pass, each
  with its atlas and moved to its area (`Renderer::set_game_ui`).
- The pointer and keyboard reach it in the Game view while playing, and in a player when the fly camera is not
  looking around.
- `Clicked` and `Changed` handlers run at the start of each frame, before the systems update, and a handler that
  throws is logged without stopping the others. `WasClicked` and `WasChanged` ask the same without a handler.
- **Built in code** *(implemented)*, as Unity's UI Toolkit builds it: `UiDocument.Create()` shows an empty
  document, and `new Panel()`, `Label`, `Button`, `Toggle`, `Slider`, `TextField`, `ScrollView`, `Foldout`,
  `Dropdown` and `Icon` are added with `Add`, which gives the element back to keep. An element made with `new` lives
  in C# until it is added to one on screen; what was set on it meanwhile (text, classes, style, visibility, value)
  is sent then, and its children follow (`Ui::create`, `voxear_ui::ElementKind`, the `ui_create` call). `Remove`
  takes one off with what is in it, keeping its text and value so it can be added again. The kinds have their own
  events with the new value (`Toggled`, `Moved`, `Typed`, `Picked`), raised from `Changed`.
- Stopping play takes the game's UI away; reloading scripts forgets the elements they held.
- A built game packs every `.vui` document with the sheets it names (see the content build), since scripts load
  documents by a path the build cannot see. A sheet that is not there stops the build, naming both files.

**Still to come.**
- Editor extensions written in C# with the same API.
- Data binding to C#, using source generators instead of reflection.
- A live-reloading UI builder in the editor.

**Crisp text** uses two paths, the same split Chrome uses:
- **Screen-space and editor text** is rasterised at the exact physical pixel size with hinting. It goes into an
  atlas keyed by font, size and glyph, with the baseline snapped to whole pixels, and a coverage curve tuned for
  light-on-dark text is applied. This is what makes small editor text sharp. *(Implemented, with glyphs on whole
  pixels; 4 sub-pixel x positions come with light hinting.)*
- **World-space text** is drawn from distance fields, so it stays sharp at any distance and angle. *(Implemented
  for UI panels:)* each glyph is made once, at 48 texels to the em, as a single-channel distance field: drawn twice
  as fine, its overlapping outlines filled as one, and measured with an exact distance transform
  (`crates/voxear_ui/src/fields.rs`). A scalable `Ui` draws its text as `Quad::FIELD_GLYPH`s. Each view draws a
  panel's glyphs straight onto it, after the panel's texture (`uiPanelTextVertex` and `uiPanelTextFragment`),
  reading the fields for each pixel on screen: once, its edge soft across a pixel from how fast the distance
  changes on screen, where the text shows at least as large as its fields; otherwise up to four times each way
  across the pixel, averaging how much each covers, so small and slanted text keeps its strokes. Text that
  something later in the panel overlaps, as an open menu, stays in the texture under it. A glyph magnified far
  past its field's size rounds its sharpest corners; fields of three channels would keep them.

**Rendering.** Shapes are instanced SDF quads, so rounded rectangles, borders, shadows and gradients stay crisp at
any DPI. World-space panels render to a mipmapped texture sized to their on-screen pixel density, then draw as
surfaces in 3D. *(Implemented as the UI Panel component:)*
- Each panel's document is a `Ui` of its own (`crates/voxear_engine/src/ui_panels.rs`), sharing the screen UI's
  fonts, its script numbers in a range of its own. Its layout is its size in metres times its pixels per metre,
  and the same at whatever size it is drawn: its `Ui` is scalable (`Ui::set_scalable`), so text wraps alike near
  and far, and nothing moves when the size it is drawn at changes. Its text's lines are not rounded to whole
  pixels, its glyphs are distance fields where its layout puts them (see **Crisp text**), and its edges and
  borders are where its layout puts them, not rounded to whole pixels.
- It is drawn at the size it showed in the last frame's views, which the renderer reports back, in steps of √2:
  it grows at once and shrinks two steps late, so it is not drawn again at every step as the camera moves. Its texture
  is as wide as that step makes whole and as high as its layout then needs, rounded up; its UI is laid out at
  the panel's own size (`Ui::set_layout_size`), and the renderer draws the texture as far past the panel as it
  reaches (`UiPanelFrame::drawn`), so the UI keeps its shape rather than stretching to fill it.
- The renderer (`crates/voxear_render/src/ui_panels.rs`) draws each panel whose quads changed into an RGBA16F
  history image, with the UI shader, before the views, then makes its mips in a compute pass that averages
  premultiplied colour.
- Each view draws its panels after post-processing and before debug draw, so their colours are as designed and TAA
  does not soften their text. It projects them unjittered, samples them anisotropically with a clamping sampler
  (`samplers::ANISOTROPIC_CLAMP`), so a panel seen at a slant stays sharp across the way it is squeezed, and
  discards where the scene's depth is in front.
- The pointer works the nearest clickable panel that a camera ray meets before any collider: through the cursor,
  or through the view's middle while the cursor is locked. Clicks a panel takes do not reach the game's input.
- A panel's document loads the first time a script asks for it (`ScriptServices::ui_panel_document`), so it is
  there in Awake and Start, before the panel is first drawn. A panel on an Obj switched off keeps its `Ui`, and
  so its elements' numbers, but is neither drawn nor pointed at.
- A saved document is loaded again in place (`UiNumbers::replace`): each element scripts hold keeps its number,
  which now stands for the new element of the same name, and elements made in code move across, so handlers
  scripts added keep running.
- `OnUiBuilt(UiDocument)` is a lifecycle phase: after each batch's Starts, and at each frame's start after the
  flush, where the behaviour looks whether its panel's or Screen UI's document is one it has not been given yet.
  A new document, or a behaviour made again by a reload of the scripts, gets it once.

**Screen UI** *(implemented)*: a component (`crates/voxear_engine/src/screen_ui.rs`) that shows a `.vui` document
over the game's view while the game plays, as a document of the screen's own `Ui`, so scripts reach it as one
they loaded.
- `GameUi::sync_screens` runs after each frame's scripts: it loads a new Screen UI's document, closes those
  whose Objs went, hides a switched-off Obj's document and keeps its numbers, and raises the documents by
  `order`. A script asking for `ScreenUi.Document` loads it first (`ScriptServices::ui_screen_document`).
- The screen's `Surface` keeps each document's file, so `GameUi::reload_documents` loads every one again in
  place when its file changes, keeping its numbers and its place among the others.

**Styles from scripts**: `element.Style` sets one inline property at a time (`ui_style_property`, native API 65,
`Ui::set_inline_property`), in place of that property and keeping the rest, the markup's `style` attribute's
too. Voxear.Core writes each typed value as CSS (`StyleCss`), and keeps what was set to send again when an
element made in code comes on screen. `SetStyle` still takes CSS text, replacing the whole inline style.

**LocalizedLabel**: a key's text with `{0}`, `{1}`… filled from code, as a row of labels and prompts. An action's
place is written into the formatted text as a private-use mark, so plurals and currencies format as ever, and the
text is split at the marks. The row is made again only when its shape changes; otherwise its labels' texts
change. Prompts follow the device and rebinding as every prompt does.

**UI shaders** *(implemented)*: `shader: shimmer` or `shader: url("Shaders/Glow.shader")` draws an element's
background with a shader, on the screen, on panels and in the editor alike, since all of them draw through
`uiFragment`.
- `voxear_ui` knows shaders only as a table, `UiShaders`: each one's number and its properties' names, kinds and
  defaults. The engine fills it from the `ShaderRegistry` and the built-in effects (`shaders::ui_shaders`), for the
  screen's UI, every panel's and the editor's own. A name not in it draws the plain background and warns once.
- `Draw::node` marks the background's SHAPE quad `Quad::SHADED`, with the shader's number in flag bits 8–23. A
  SHAPE quad's `uv` is otherwise unused, so it carries where the element's values start, the display scale and the
  opacity, and `Quad` stays 96 bytes. The values, one `[f32; 4]` per property, come from the element's custom
  properties of the same names, or the defaults, and go in `UiFrame::values`.
- The renderer writes each layer's and each panel's values into a per-frame buffer (`Buffers.uiValues`), giving the
  shader where they start in `push.maxDraws` and the time in `push.output`. A panel with a shaded quad is drawn
  again every frame, so its effect moves.
- The built-in effects (numbers from `0x8000`) are in `ui_effects.slang`, always compiled in. A project's UI shaders
  are `.shader` assets with a `ui` function: `ui_dispatch_code` writes them, their property loaders and
  `customUi` into `project_ui_shaders.slang`, compiled into the `ui` module with the material shaders
  (`CustomCode`), hot-reloaded in the editor and shipped as `Shaders/ui.spv` in builds. Until then the stub in
  `ui_custom.slang` draws the plain background. Material dispatch leaves UI shaders out, and a material that picks
  one draws Standard.

**The editor is built with Voxear UI**, so every editor improvement also improves game UI.

## Editor

**What exists now** *(first slice, in `crates/voxear_editor`)*: `vox editor <project>` opens the project's start
level in **edit mode**, in the editor's design (below), built in Voxear UI:
- **Edit mode:** Objs load with their behaviours kept as data (`EditBehaviours`), so no script runs and a project
  opens without its scripts built, as in Unity.
- **Play mode**, as in Unity. Play copies the open level, edits included, into a fresh engine whose behaviours
  run (`Levels::play_copy`: each loaded scene is captured from the edit world with its Objs' own ids, so persistent
  Objs are still recognised across level changes, and spawned again), and brings the Game view to the front. Stop
  destroys the played world, so behaviours get OnDisable and OnDestroy (`Engine::shutdown`), and swaps the edited
  level back exactly as it was. The selection follows between the two (`Levels::counterpart`), and the Scene view
  keeps where its camera was. Pause holds the game still and Step moves it on one frame. The status bar says
  whether the editor is building scripts, playing or paused.
  - The scripts build (`voxear_engine::scripts`) off the main thread the first time Play is pressed, then .NET
    starts with them. .NET starts only once per process, so the scripts are kept from run to run, and their static
    state carries over, as in Unity with domain reload turned off, until they change.
  - **C# hot reload.** When a script changes, the editor builds the scripts again in the background (as it does to
    show their fields), and they reload: while editing at once, and while playing into the running game, which keeps
    going, unless the settings say to wait for play to stop. Play also builds and reloads scripts changed since the
    last build. The scripts are read into memory rather than mapped from their files, so a build can write the next
    version while one runs. A reload (`Engine::reload_scripts`, then `GameScripts.Reload` in Voxear.Core) loads the
    new build into a new collectible load context, gives every enabled behaviour OnDisable, makes each behaviour
    again from its class in the new build under the same handle, and gives the enabled ones OnEnable; Awake and
    Start do not run again, and the lifecycle takes each class's new callbacks and execution order. Every field
    carries over by name (`StateTransfer`), private ones and those behind auto-properties too, as Unity's reload
    keeps them: values of the scripts' own types are made again as the new build's types of the same names (classes
    and structs field by field, enums by name, arrays, lists and dictionaries item by item, references to
    behaviours as their replacements), shared and circular references stay so, and a number or text whose field
    changed type is converted. What cannot be carried, such as a delegate into the old code, starts as the new class
    sets it, and the Console names it. A behaviour whose class is gone is dropped from its Obj, with a warning.
    Static fields start afresh, listeners the old build added to `Level`'s events are dropped, and awaits it was in
    the middle of never resume. The old context is then unloaded, and a couple of seconds later the editor checks
    that it left memory, warning when something (a thread or timer of the old code, say) still holds it. A build
    that fails to compile leaves the old scripts running, and the compiler's errors in the Console. `vox run`'s
    window reloads changed scripts the same way (`Game::watch_scripts`, which builds them off the main thread as
    they change). A build of the scripts that runs past ten minutes, or describing one past two, is taken as stuck
    and stopped, so it cannot hold Play up for good.
- **The top bar** has the Voxear mark, the **Layout** menu, the command bar (Ctrl+K), play, pause and step in a
  pill, the **Window** button and the Build button. Window lists every panel, ticked while open, to open or close,
  and resets the layout.
- **Layouts** (`editor::windows`), as Unity's: arrangements of the same panels, picked from the Layout menu, which
  names the one showing. Default is for building levels; Profiling has the Game view over the Profiler, the
  Entities panel, the Frame Debugger, the Memory panel and the Console. Save Layout As keeps the arrangement
  showing under a name typed in a box under the menu's button, and Delete Layout forgets a saved one. Each layout
  keeps the arrangement it was left in, as Blender's workspaces do, and Reset Layout puts it back as it started.
  `Editor::use_layout` and `layout_name` pick and name them from code.
- **The rail** down the left opens a **drawer** over the left third of the dock: Levels from the top, Settings
  from the bottom. Its button again, or the drawer's close button, closes it. The palette's commands that show the
  Levels or Settings open it there.
- **The command palette** (`palette`) opens under the command bar when it has focus (Ctrl+K). It holds the editor's
  commands with their shortcuts (play, save, undo, duplicate, the Scene view's tools, new Objs, showing each panel),
  commands added by code, the settings, every Obj (selecting it), the levels (opening them), the project's assets
  (showing them in the Project) and the VoxDocs pages. Matching is fuzzy: the letters typed need only come in
  order, and a result ranks higher the more of them start words or follow one another, then the shorter it is. What
  was run is remembered per project, by a key that stays the same from run to run (an Obj by its scene and its place
  there): with nothing typed the recent come first, then the commands, and typed for they rank higher. Up and Down
  move the highlight, Enter or a click runs it, and Escape closes the palette and empties the bar.
- **Adding to the palette.** Game scripts mark a static method that takes and returns nothing with
  `[Command("Swap Spinners", Keys = "Ctrl+Shift+X")]`, as Unity's `[MenuItem]`; the scripts' description lists it
  (`script_types`), so it is in the palette, and its keys run it from anywhere in the editor. It runs in edit mode,
  against the level being edited: .NET starts for it the first time (building the scripts if need be), the method is
  called with the edited world lent (`ScriptRuntime::run_command`), and what it changed, renamed, moved or destroyed is
  one step to undo. Scripts find Objs with `Obj.Find` and `Obj.FindAll`. Behaviours do not run in edit mode, so a
  command finds none; while playing, a command runs against the game. Rust code built on the editor adds commands
  with `Editor::add_command(PaletteCommand { id, title, keys, icon, run })`, `run` getting the editor.
- **Settings** (`settings`): the Scene view's snap distance, handle position (pivot or center) and space (global or
  local), fly speed and whether flying speeds up, and whether the stats chip and axis gizmo show; whether Play
  starts paused, saves first, clears
  the Console, pauses on an error, and reloads changed scripts while playing; the Scene view's shading and gizmos;
  and the Console's Collapse and trace toggles, and which code editor opens files. They are kept per project in
  `.voxear/Editor.toml` with the palette's recent items and the layouts, the saved ones, each one's arrangement
  and which one showed, so the editor opens as it was closed. They are shown in the rail's Settings drawer, with a tab for
  each group down its left and a search over all of them that matches as the palette does. The tool strip's
  Pivot, Global and snap buttons, the Scene view's header and the wheel's fly speed are the same settings. From the
  palette, a toggle flips, a choice moves to the next, and a number opens the Settings drawer at it, focused to
  type. Tests and screenshots open
  the editor without memory (`Editor::open_without_memory`), so nothing carries from one run to the next.
- **Docked panels:** the Hierarchy (each open scene under its own header, its Objs by parent in the scene's order,
  with type icons, child counts, a badge on Objs with an `IInstance` behaviour, prefab instances tinted, and a
  filter), the Scene view and
  the Game view (through the level's first camera switched on, as the game picks its own; both draw at once when both show, as in Unity), the Project and
  the Console under them, and the Inspector on the right at 300px. Each panel has a
  32px header of tabs (the Scene's and Game's with icons) and its own controls on the right: the Scene's are its
  shading menu, Gizmos and full screen. They can all be dragged around, as docking allows. Every window's options
  button, at its header's right end (the Game and Scene views' too), and a context click on a tab or its bar,
  offer Maximize (or Restore), Close, Close Other Tabs, Float or Dock, Float in Its Own Window, Add Hierarchy, Add
  Inspector, Add Scene View and Add Project (another of the windows there can be more than one of, as Unity's Add
  Tab), and Reset Layout; a closed panel keeps its state, and opens again from the Window button, beside a panel it
  shared an area with.
- **Windows of the desktop's own** *(implemented)*. Float in Its Own Window, or a tab or floating window let go
  past the main window's edge, takes a panel out of the editor's window into a desktop window of its own (see
  the UI's desktop windows). The editor asks for the windows the dock wants (`Editor::wanted_windows`), and its
  window code opens a winit window for each, with an output of the renderer, and hands it over
  (`open_desktop_window`); a test does the same with offscreen outputs. Each frame the editor gives each window its
  UI, draws each Scene or Game view into the window it is in, and the game's own UI over the Game view wherever it
  is. Events come in with the window they came from (`handle_in`), and the right button flies a Scene view in any
  window. Closing one from its frame closes its panels, as Close does, and a panel dragged out of it or docked
  again with Dock takes it away once it is empty. The layout keeps it, with its size, so it opens again next time.
  Its title is the tab showing and the project's name, and its app id is `voxear-editor-panel`, for desktops'
  rules about which windows float.
  - While the left button is held, the window it went down in keeps the pointer's moves wherever it goes. On X11
    and Windows, which say where windows are, a move over another of the editor's windows is handed to that
    window, from its own top left, so a tab drags from one window to another with the dock's preview showing where
    it lands; a window torn off opens under the pointer, and opens where it was left next time.
  - Wayland never says where windows are, so there a tab dragged out past its window's edge becomes the desktop's
    own drag and drop (`wayland_drops`), of a type of the editor's own (`application/x-voxear-panel`). The window
    it passes over hears it from its own top left, so its preview shows, and a drop there docks it; let go
    anywhere else, it gets a desktop window of its own. The desktop places new windows itself, and a press on a
    desktop window's bar asks the desktop to move it (`xdg_toplevel.move`), as its own title bar would.
- **The Project** is laid out as Unity's two-column Project window: the folders as a tree on the left, and the open
  folder's folders, assets and C# scripts on the right, with a breadcrumb and an item count. With room for three
  or more, they show as tiles; narrower, as rows with each file's size. Selecting a folder in the tree opens it,
  as does double-clicking one on the right. The Project sits under the Scene by default, because its two columns
  need the width; dragged under the Hierarchy, it turns to rows. A model has an arrow that opens it out, as Unity's
  does, to its meshes (named as the model names them) and then its materials, after it as tiles or rows of their
  own; the editor reads them from the model the first time (`ProjectEvent::WantsParts`, `objs::model_parts`). A
  part drags onto a field that takes it, a mesh onto a Mesh Renderer's Mesh and a material onto its Material, as
  `Models/Crate.gltf#mesh0.0`. With the Project panel setting on, a prefab opens out to its Objs too.
- **Working with the project's files** (`project_files`). A context click on an item offers Open, Show in Files,
  Copy Path, Rename, Duplicate and Delete, and on the empty space or a folder, a new folder, scene, level, material
  or C# script, named so as not to clash ("New Scene 1"). Renaming takes the item's `.meta` along, so its GUID and
  every reference to it hold, and renaming a script renames the class it declares; renaming is typed into a bar
  over the files. Duplicating copies a file without its `.meta`, so the copy gets a GUID of its own, and deleting
  moves a file and its `.meta` into the project's `.voxear/Trash` rather than destroying it. The panel looks at
  the folder again after each (`Content::rescan`).
- **The Inspector for assets** (`asset_inspector`). Selecting an item in the Project shows it in the Inspector, in
  place of the Obj selected, as in Unity: its icon, name and kind, where it is (path, GUID and size), and what its
  kind holds. A material's colour, metallic, roughness and emission are edited in place and saved to its file,
  showing at once wherever it is drawn (`Content::save_material`, `Renderer::update_material`); its colour and
  emission have swatches that open the colour picker, the emission's with its HDR intensity; a script shows its
  behaviour's fields with their starting values; a prefab or scene lists its Objs. A scene also shows its lighting
  as the Lighting page shows the open scene's (`LightingPanel::show_scene`): an open scene's change goes through
  `Levels::set_lighting_of` and is saved with it, and one not open has its `lighting` written into its file. Levels,
  scenes, prefabs, scripts and input actions have an Open button.
- **A level's scenes in the Inspector** (`level_files`). A level shows the level it stands on and its own scenes,
  each a reference to a scene, with an Active box (one is always active: the one marked, or the first), a Required
  box and a button to take it out, and **Add Scene**. As an Obj's references do, a scene's field pings the scene in
  the Project on a click, opens the object picker from its arrow to put another scene in its place, and takes a
  scene dragged onto it from the Project; Add Scene opens the picker on the project's scenes the level does not
  list, and takes a dragged scene too. A scene the level has already, or anything that is not a scene, is turned
  away with a note saying why. Each change is written to the
  `.level` at once, as a material's are, through `toml_edit`, so its comments and layout stay; a scene added is
  written by its GUID with its path in a comment. The Levels panel lists again, and a level open is opened again
  (`Game::load_level_with`), so a change to it or to a level it stands on shows in the Hierarchy at once: the scenes
  it keeps stay as they are, unsaved edits included, and only those added load and those taken out unload. Taking
  out a scene with edits not saved asks for a second click first, and clears undo, whose steps may name its Objs.
  Not while playing.
- **Scenes alongside the level in the editor** (`editor::scenes`): a scene's menu in the Project has Open
  Additively, and a scene dragged onto the Hierarchy or the Scene view opens the same way. Its header in the
  Hierarchy is marked "Not in level" while a level is open that does not list it, and its menu offers Add to the …
  Level, which writes it into the level's file as Add Scene does; any header's menu, while more than one scene is
  open, offers Close Scene, which asks for a second click when edits are not saved and clears undo. Saving writes
  every open scene that changed. Not while playing, nor in prefab mode.
- **The Scene view** renders into its panel through the editor's own camera, flown with the right mouse button
  as in Unity. The renderer draws the 3D view into a rectangle of the window (`Renderer::set_view_rect`), clears
  around it to the window's background (`Renderer::set_clear_color`), and looks through a chosen camera
  (`ViewOptions::camera`). More views draw in the same frame, each into its own rectangle through its own camera
  (`Renderer::set_more_views`), so the Game view draws beside the Scene view, or over it from a floating window:
  the editor draws the views in floating windows last, and makes each view's element see-through
  (`ui.set_see_through`), so the Scene view's gizmos under a floating Game view do not show through it. A frame
  drawn over its edge rounds its corners to the panel's. Over it float a tool
  strip (select, move, rotate and scale, Pivot, Global and grid snap), a stats chip, and an axis gizmo that turns
  with the camera. The header's **shading** menu draws it Lit, Unlit (base colours only), as a Wireframe, or as Lit
  Wireframe, the lit scene with its meshes' edges drawn faintly over it (the renderer's debug views; the Game view
  is always lit). **Gizmos** (`gizmos`) draws a sun for each light and a
  camera body for each camera, which a click selects, and for the one selected, a light's reach (its range, or its
  spot's cone) and a camera's frustum; the button shows or hides them, and the menu beside it lights', cameras' and each
  behaviour type's (settings `light_gizmos`, `camera_gizmos` and `hidden_gizmos`, for every Scene view). **Full screen**
  gives the dock to the Scene view alone until it is pressed again.
- **Several Scene views** (`editor::scene_views`), as Unity's: Add Scene View on a window's menu opens another
  beside it, looking from where the Scene view in use looks. Each is built from `SceneView.vui`, looks through a
  camera of its own, which the Hierarchy leaves out and which flies on its own, and has its own shading menu and
  Gizmos button, so one can show Wireframe while another shows Lit; the first one's shading and Gizmos are the
  settings, and the tool strip's settings are shared. They draw at once, in the order they were opened, so each
  keeps its own history in the renderer. The tools act in the one the pointer is over: that one is swapped in as
  the editor's `scene`, so flying, handles, a click to select and a prefab dropped all go to it, and the others
  draw their gizmos and the selection's handles as they are. Prefab mode's bar shows over every Scene view. While
  playing, each flies a camera of its own in the world playing, and its camera in the edited level takes where it
  flew to when play stops. One opened from the menu goes for good when it closes, its camera with it. Layouts keep
  the ones they show: the dock names each by its panel (`scene-2`), and the editor's memory keeps where each one's
  camera was and how it was shaded (`Memory::scene_views`), so after a restart, or on going back to a layout that
  names one, it opens again in its place and as it was left. A layout that leaves one out, Reset Layout included,
  takes it away for good, as closing it does (`windows::arrange`).
- **Several Objs selected** *(implemented)* (`editor/selection.rs`): Ctrl and a click in the Scene view or the
  Hierarchy adds an Obj or takes it out, Shift adds (or in the Hierarchy selects the rows between), and a box
  dragged over the Scene view from a press on nothing selects what its bounds on screen touch. The first selected
  is the active Obj, which the Inspector shows and the handles sit on; the others follow what a drag does to it,
  its change in the world applied to each about where the active Obj stands, and the drag is one `Edit::Group`
  to undo. Delete and Duplicate act on the outermost of them, and each one's bounds are drawn while there are
  several. An Inspector not locked edits them all (`Inspector::set_also`): it shows only the sections every one
  has, "—" in a field (or an axis of one) they hold differently, with `.mixed` on its row, and a value changed
  goes to each, a vector's or a Transform's only on the parts edited, as one step to undo.
- **Scene view tools** (`scene_tools`), as Unity's. A click selects the nearest Obj under the pointer: a ray
  against each mesh's bounds in the Obj's own space (`Renderer::mesh_bounds`; cooked meshes keep only a sphere,
  so they use the box around it), or a light or camera close to where it shows; a click on nothing clears the
  selection. Around the selected Obj, move has an arrow per axis, a square between each two axes that moves along
  both, and a middle that moves in the view's plane; rotate a ring per axis, an outer ring that turns around the
  direction the view looks, and a faint ball inside the rings that turns freely, its near side following the
  pointer; and scale a block per axis, a square between each two that scales both together, and a middle that
  scales evenly. The squares sit on the side of each axis that faces the camera, as Unity's do, and hide when seen
  nearly edge on. Handles are Voxear UI shapes
  projected through the same matrices the renderer uses (`ViewCamera`), stay the same size on screen, and light
  up under the pointer, which takes a press on one before the UI sees it. The strip picks the tool (or Q, W, E and
  R), Pivot or Center, Global or Local axes, and the snap distance (0.1, 0.25, 0.5 or 1 m); Ctrl while dragging
  snaps to it, to 15 degrees, or to tenths of the scale. A drag is one step to undo.
- **Making, duplicating, deleting and reparenting Objs** (`objs`), from the Hierarchy. Its + button makes an Empty,
  a Cube, Sphere or Plane, a directional, point or spot light, or a camera, in front of the Scene camera on the snap
  grid. A context click on an Obj offers Duplicate *(Ctrl+D)*, Delete *(Delete)* and the same new Objs made inside
  it, and Open Prefab first on a prefab instance or an Obj in one; on a scene's header or the space below the rows, new Objs at the top of that scene. Dragging an Obj keeps
  where it is in the world, and lands by where the pointer is on the row under it: on the middle, inside it, last;
  near its top or bottom edge, beside it, before or after (a line shows which); on a scene's header, at the top of
  that scene; and below the rows, at the top of its own scene. Copies are named as Unity names them ("Cube (1)")
  and go just after the original. Objs are copied, and brought back by undo, through scene files of them
  (`scene_file::capture_scene` and `spawn`), so everything a scene holds comes back, prefab instances included.
- **Sibling order is the scene's order.** A scene keeps its Objs in a list (`Levels::scene_order`), which its file
  writes in that order and the Hierarchy shows in that order, so reordering needs nothing more in the format and
  saves as shown. Each Obj's place there is kept with it (`Tracked::index`): Objs moved (`Levels::move_objs`) go
  to their new place as a block with what is under them, and Objs untracked and tracked again, as when a delete or
  a move is undone, go back to the places they had. New Objs go to the end of the active scene, or their parent's,
  with ids after the highest there; Objs moved into another scene move into its list with new ids; deleted Objs
  come back with the ids they had. While playing, these change only the played world.
- **The Inspector** has a short header, as Unity's: the Obj's icon, its name and an active switch, then Tag and
  Layer side by side, then Static and Persistent as checkboxes on one row (Tag, Layer and Static shown, not yet
  stored: Objs have no tags or layers yet). Persistent marks the Obj to stay through
  level changes (`ScenePersistence`, saved as `persistent = true`) as a step to undo. The Transform and each component
  are sections divided by lines, each headed by its icon and title with an enabled switch (or, for the Transform, a
  menu) on the right, and with an 80px label column; position, rotation (in degrees) and scale are mono fields with
  coloured axis letters, applied as they are typed, and changes made elsewhere show in fields not being edited. While
  playing it shows the running Obj, its behaviours included.
- **Several Inspectors** (`editor::inspectors`), as Unity's: Add Inspector on a window's menu opens another beside
  it, and each has a padlock that keeps it on what it shows while the selection moves on, as to compare two Objs.
  The selection is the editor's own, which every Inspector not locked shows. Each runs the same Inspector's frame in
  turn, swapped in as the editor's `inspector`, so editing, menus, the object picker, buttons, callbacks and drawers
  act on the Obj it shows; each keeps its drawers apart by an owner number the scripts know. One opened from the
  menu goes for good when it closes, and locked ones follow their Objs into the played world and back. A layout that
  names one (`inspector-2`) opens it again in its place, after a restart or on going back to that layout, showing
  the selection; a layout that leaves it out takes it away for good, as Scene views opened from the menu are.
- **Several Hierarchies and Project panels** (`editor::hierarchies`, `editor::projects`), as Unity's: Add Hierarchy
  and Add Project on a window's menu open another beside it, each built from the same markup as the first
  (Hierarchy.vui, Project.vui). Hierarchies list the same Objs with their own filter and folds, and share the
  selection: a click in one selects in all, and a ping lights the Obj in each. A click on the space below the rows
  selects nothing. Project panels each show a folder of their own, so two can be open side by side to drag between;
  files that came, went or were renamed show in every one, and their previews are drawn for each. Each runs the
  same frame in turn, swapped in as the editor's `hierarchy` or `project`, so its menus, drags and drops act as the
  first's do, and what is dragged from any of them, or dropped on any, is heard. One opened from the menu goes for
  good when it closes, and a layout naming one (`hierarchy-2`, `project-2`) opens it again.
- **Components in the Inspector** (`props`): each component is a part, and each value in it a prop, read from the
  world and written back as it is typed or picked. A Mesh Renderer picks its mesh (cube, sphere, plane, or the model
  mesh it has) and its material (the default, or a `.material` in the project, which can also be dragged onto it from
  the Project) in the object picker; a Light its type, colour (a swatch, which opens the colour picker under it,
  and sRGB channels), intensity, and the range and spot angles its type uses; a Camera its field of view, near plane
  and exposure. **Scripts** show the fields their build has (`voxear_engine::script_types`): when a script changes,
  the editor builds the scripts off its main thread and runs `Voxear.ScriptInfo` on the build, a small .NET tool
  beside Voxear.Core that reads the assembly with reflection, under the same rules that set fields when the game
  runs (`BehaviourFields`), and makes each behaviour to read the values its fields start with. Its description,
  `.voxear/Scripts/Behaviours.json`, is kept, so a project opens showing its fields at once. Build errors go to the
  Console, and the fields stay as they last built. Fields are labelled as Unity labels them ("Degrees Per Second"):
  numbers, whole numbers, text, toggles, enums (a dropdown) and vectors are edited in place; an Obj or behaviour
  reference is picked in the object picker from the Objs in the same scene (with that behaviour, for a behaviour),
  and an asset (a `Prefab` or `Ref<Prefab>`) from the project's assets of its kind, or either is dragged onto the
  field from the Hierarchy or the Project, which takes it if the picker would offer it and otherwise says why in the
  status bar; a list shows its items, each with a button
  to take it out and the list's to add one; and a `[Serializable]` table shows its fields indented under it. A field
  the scene does not set shows the script's value, and setting anything in it writes the whole field for the scene.
  While playing, a running behaviour's fields are read from its instance each frame and show as they are now, a
  value changed in the Inspector is given to the instance (and goes with the played world when play stops, unless
  kept), and its `[Button]`s and `[OnValueChanged]` callbacks run on it (`LiveFields` in Voxear.Core, through the
  Inspector's JSON calls). **Add Component** is a search in the object picker, in folders as Unity's: the
  built-in components the Obj lacks in Rendering and Audio, and the project's scripts under Scripts, a folder for
  each part of their namespace past the one all share, or where `[AddComponentMenu]` puts them (the catalog's
  `menu`; empty leaves one out). Picker rows say what picking does (`Chosen`: a value, a component, or a folder to
  open), and with nothing typed the open folder lists its folders, then what is in it; typing searches every
  folder. A context click on a component's header removes it, or moves a
  script up or down among the Obj's scripts, which is the order they run and save in, and on a script field's row
  resets it to the script's value. Every change is a step to undo.
- **Reference fields**, as Unity's object fields: a click pings what one points at, lighting an Obj's row in the
  Hierarchy (its scene and parents opened) or an asset's tile in the Project panel (its folder opened); a double
  click selects an Obj it points at; and its arrow, a button of its own, opens the object picker.
- **The object picker** (`object_picker`), as Unity's: a reference field's arrow opens it under the field, titled
  for what the field takes ("Select Material", "Select Spinner"), with a search box to type in at once over None and
  everything the field can take, each with its icon and where it is (an asset's folder, an Obj's scene). Typing
  narrows it as the command palette does, letters in order and the best match first, by name or by place. Up and
  Down move the highlight, which starts on what the field points at now; Enter or a click picks, as a step to undo,
  and Escape or a click elsewhere closes it. A Mesh offers the built-in shapes, then each mesh of every model
  Content has loaded (`Content::loaded_model`), named `Gate #mesh0.3` beside its model's file, and each model not
  loaded yet whole, which picked loads and gives its first mesh; listing loads nothing, so it opens at once.
- **Previews in the editor** (`editor::previews`): materials, prefabs and models show previews of themselves in
  place of their icons in the Project panel's tiles and rows (only the tiles on screen are asked for) and in the
  object picker's rows; an asset field shows a thumbnail of what it points at before its name, and a Mesh
  Renderer's Mesh and Material fields show its own mesh and material. Selecting a material, prefab or model in
  the Project shows a large preview in the Inspector, which a drag turns. New previews start four a frame, so a
  folder of models opens without a hitch; saving a material draws its previews again, and files moving makes
  them anew.
- **Picking colours** (`editor::color_popup`): a click on a colour's swatch opens the colour picker under it, for
  a Light's colour or a material's Colour and Emission (HDR, with its intensity). What is picked shows at once; an
  Obj's changes over the whole visit are one step to undo, and a material is saved as it changes. A press outside
  it, or Escape, closes it.
- **Keeping values after play.** A context click on the name, a Transform row or a component's value opens its menu:
  Reset where there is one, and while playing, **Keep value after play**, whose row is then marked in the accent.
  When play stops, each kept value of an Obj from the edited level (`Levels::counterpart`) is copied into the edited
  Obj, as one step to undo, and the status bar says how many were kept.
- **Saving** *(Ctrl+S)* writes the open level's scenes back to their files (`Levels::save`). Only scenes that changed
  are written, so untouched ones keep their comments; each keeps its own sky, prefab instances keep their paths and
  write only what differs from the prefab, and Objs made since the level opened go into its active scene. Hello's
  levels save back unchanged. Edits while playing are not saved, as in Unity. Opening another level with unsaved
  changes asks for a second click first.
- **Making prefabs.** Dragging an Obj from the Hierarchy onto the Project panel writes it, with what is under it,
  to a `.prefab` (`objs::make_prefab`) in the folder let go on: a folder's tile or a folder in the tree, which light
  up while an Obj is over them (`ProjectView::take_drops`), or else the folder shown. An instance of the new prefab
  takes its place, as one step to undo. An instance shows as one: in the Hierarchy a prefab cube in the prefab tint,
  and in the Inspector a Prefab row (In prefab, for an Obj inside one) naming the prefab, whose Open opens it in
  prefab mode and Select shows it in the Project and the Inspector, as Unity's prefab bar does.
- **Placing prefabs and models** (`editor::placing`, `objs::place_prefab` and `place_model`). A prefab dragged from
  the Project places an instance of it, and a model an Obj drawing it, with a Mesh Renderer on its mesh and its own
  material (`<model>#mesh0.0`, `#material0`); a model of several parts places an Obj with one inside for each part,
  where the model puts it. Either, dragged onto the Hierarchy, lands where an Obj moved there would: inside the Obj
  under the pointer, beside it near its edge, at the top of a scene on its header, and below the rows at the top of
  the active scene. On the Scene view it lands where the pointer's ray first enters a mesh's box, or else meets the
  ground plane (y = 0, within 200 m), snapped to the grid across; failing both, 8 m along the ray on the grid. Inside
  an Obj, what is placed keeps the position its prefab or model gives it; elsewhere that position is an offset from
  where it lands, so a prefab made to stand on the ground at the origin stands on it. What is placed is named for the
  prefab or model, numbered as copies are when the name is taken, selected, and one step to undo. Only while a prefab
  or model is dragged do the two take drops, so nothing else lights them up; the Scene view is tinted in the accent
  under it. In prefab mode, what would land at the top goes inside the prefab's root, keeping its place in the world,
  as a prefab has one root; and the prefab open, or one that holds it, is not placed.
- **Materials dropped on Objs** (`editor::material_drops`), as in Unity. A material from the Project (or a model's,
  from the opened-out model) held over a Scene view shows on the Obj with a Mesh Renderer under the pointer, picked
  as a click picks; moving off, or the drag ending elsewhere, puts the Obj's own back. Let go of there, or on an
  Obj's row in the Hierarchy, the Obj takes it through the same row action as the Inspector's object picker, so it
  is one step to undo; an Obj that draws nothing says so in the status bar.
- **Prefab mode** (`editor::prefab_mode`), as in Unity: a prefab opens on its own to edit from the Project (a double
  click, or the Inspector's Open), or from the Hierarchy's Open Prefab on an instance. Its Objs load as a scene's
  would, in place of the level (`Levels::open_scene` takes prefabs), a bar over the Scene view names it, and Back,
  or Close Prefab at the bar's other end, opens again the level or scene it was opened from. Save writes the prefab, and what was read of it is then
  forgotten (`Content::forget`), so the level's instances show the change when it opens again. A prefab does not
  play on its own: Play asks to go Back first.
- **Locking components for designers.** In prefab mode, a component's menu has Lock for Designers. A locked
  component shows a padlock, and in the prefab every value of it still shows, those designers do not see dimmed;
  a value's menu has Show to Designers. On the prefab's instances, outside prefab mode, a locked component shows
  only the values chosen and cannot be removed, so a programmer can fix how a component is set up and leave
  designers the values meant for them. Locks are saved in the prefab's file, by component (a behaviour's type, or
  `renderer`, `light` or `camera`) with the fields still shown (`[obj.locks]`, the `Locks` component); they are the
  prefab's alone, never an instance's overrides, and changing them is a step to undo.
- **Undo and redo** *(Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y)* take back and make again edits to an Obj's name, Transform
  and components, from the Inspector or the Scene view's handles, values kept from play, and Objs made, duplicated,
  deleted or reparented; typing into one field is one step, and so is a drag. Objs brought back are new entities,
  so every step naming them is pointed at the new ones.
- **The status bar** shows a light, what the editor is doing (ready, building scripts, playing or paused, or that
  there are unsaved changes) and how long the project took to open, then the renderer, frame rate, memory and git
  branch. The numbers are in figures of one width and change at most once a second; the frame rate follows the trend
  and holds still within 3% of what it shows, so it can be read.
- **The Console** (`console`), after Sifter. Each line is a row in columns: when (minutes and seconds since the
  editor started), the message's first line, how many it stands for when collapsed, and where it came from, in mono.
  Each log line carries its level, target, Rust file and line, the frame it was logged in, whether it came from a
  worker thread, and for scripts, the stack .NET wrote and the Obj it is about (`LogLine`; scripts' `Log` sends both
  through `log` in the native API). A line is in categories nobody declared (`console::entry`): a message starting
  `[Combat]` is in Combat, a script's line in its code's root namespace (from its first frame of the project's own),
  an engine line in its crate (Engine, Render, RHI, UI), and the C# compiler's lines in Compiler. The toolbar's
  Categories button lists each category with its count, ticked while shown, to hide or show it, with Show All; the
  menu stays open while categories are picked. The toolbar wraps, so in a narrow Console every control stays on
  screen. The search (`console::query`) takes words, `tag:name` and `-tag:name`, and a regular
  expression between slashes; a bad one says why under the toolbar. Log, Warning and Error toggles count what the
  search and categories pass. Collapse, Clear and Error Pause (which pauses play on an error) are settings, as are
  the trace's toggles. Below the list, the selected line shows when, in which frame and on which thread it was
  logged, its message in its level's colour, and its stack (`console::frame`), each frame parsed from the end, as
  Sifter learned to (the place, then the parameters by counting brackets back, then the method and type; async
  state machines read as the method they are), and coloured by part: namespace, class, method, parameters, file
  and line. My code only folds runs of frames not in the project's folder into a line that unfolds them;
  Namespaces and Parameters can be hidden. A frame's file and line, or a double click on a line, open the file at
  its line in the code editor the settings name (VS Code, Rider, Zed or the system's default;
  `Editor::set_source_opener` replaces it). A script says what a line is about after its message, `Log.Info("Opened", door)`,
  with an Obj, a behaviour, a `Prefab` or a `Ref<Prefab>` (`LogContext`, native API 24, which names a prefab by
  its file); picking the line pings it as Unity does, lighting its row in the Hierarchy or its file in the Project
  panel for a moment, its folders opened and scrolled to, without changing the selection. Copy puts the line and its
  stack on the clipboard, and a context click copies a line or mutes its message until Muted brings them back.
  - **Category colours**: each row shows its first category, in the colour the project gave it. A context click on
    a line colours its category from a palette; the colours are kept in the project's `Settings/Console.toml`, since
    a team should agree on them.
  - **Filters** saves the search, the levels hidden and the categories hidden under a name, ticked while in use, to
    pick again or forget; they are kept per user with the settings.
  - **Hide libraries…** over the trace lists the assemblies in the selected line's stack (a frame's root namespace, such as
    `Voxear` or `System`, or an engine crate), ticked while hidden; their frames fold into a line that unfolds them,
    as My code only does, for the one library that fills every trace.
  - **The player's log**: Run in the Build window starts the built game with its output piped back, and each line
    comes into the Console at its level, in the Player category, ending with how the game closed. A game run on its
    own keeps its log in a file (see "The player"), and **Logs** in the toolbar lists each build that has
    run, its last run and the one before, to read into the Console the same way.
  - **The editor's own log**: the windowed editor writes every line to `.voxear/Editor.log` in the project, the run
    before kept as `Editor-prev.log`; a panic is logged as an error with its thread, place and stack (the player
    and server log theirs the same way), and an error the editor stops with is logged too. **Logs** lists the run
    before first and reads it in, in the Editor Log category, a panic's stack kept with its line.
- **The Profiler** (`profiler`), in the Profiling layout, after Unity's. It keeps the last 300 frames as a chart of
  their CPU and GPU
  milliseconds, under lines at 60 and 30 frames a second, and breaks one frame down. Its **Hierarchy** is the
  frame's samples as a tree, each row with its share of the frame with and without what is in it (Total and Self),
  how many times it ran, and its milliseconds, the slowest first: the editor's stages (Game, Editor with a sample
  per panel, UI with its Styles, Layout, Lists and Draw, and Render, which includes waiting for the GPU and the
  display), the engine's steps inside
  the game's tick (FixedUpdate, Update, LateUpdate, Lifecycle), each system by name, and **each behaviour's
  callbacks by class and method** ("Hello.Spinner.Update()", one row for every Spinner, with its calls), with the
  samples scripts take themselves. Beside it are the renderer's passes as the GPU timed them (`Renderer::timings`)
  and what the frame drew and culled, by LOD, with memory and what is loaded. A click on the chart picks a frame,
  and dragging along it goes through the frames; Live goes back to the newest, and Record stops and starts taking
  frames. The Timeline scrolls when its lanes are more than fit; the wheel zooms it around the pointer (it takes
  the wheel with `Ui::take_wheel` and reads `Ui::wheeled`), a drag moves along the frame, and a double click shows
  it whole. Samples are taken only while the panel
  shows and records.
- **Profiling samples** (`voxear_core::profiling`): named spans of a frame's work, nested as they ran, merged by name
  under the same parent as Unity's Hierarchy merges them. Sampling is per thread and off until the Profiler turns
  it on for the main thread, where scripts run too; a sample then costs a clock read and a short search among its
  siblings. The easy form in Rust is `profile_scope!("Pathfinding")`, which samples the rest of its block; the
  advanced one a `Marker` made once and begun and ended by hand (`profile_marker!` makes one per call site). The ECS
  schedule times each system through a hook (`Schedule::set_system_timer`), since `voxear_ecs` depends on nothing.
  In C#, `using (Profiler.Sample("Pathfinding")) { ... }`, `Profiler.BeginSample` and `EndSample` as in Unity, or
  a `ProfilerMarker` kept in a static field and `using (marker.Auto())`; each behaviour callback is sampled by
  `BehaviourTable.Invoke` while the Profiler takes samples, under a marker made once per class and method.
- `vox editor --screenshot editor.png` renders it offscreen instead, with an Obj selected.

The Odin-style inspector attributes come next.

**Look.** Unity's modern dark concept crossed with Linear:
- Surfaces are separated by elevation rather than heavy borders.
- Themes are generated in OKLCH from three inputs (base, accent, contrast), as Linear does, so light, dark and
  custom themes all stay consistent (see Themes under Voxear UI). The Settings drawer's Appearance group picks Dark,
  Light, or Custom, which is whatever base, accent and contrast were last chosen; a colour opens the colour picker
  from its swatch.
- Inter and Inter Display fonts.
- Subtle 1 px separators.
- Animations take 100–180 ms with ease-out curves and never block input.

**Layout.**
- Dockable tabbed panels: Hierarchy (with instance badges), Inspector, Project, Scene, Game, Console, Profiler and
  Lighting.
- Built-in layouts for Animation and Lighting, when those systems are built.
- Floating tool overlays in the viewport, like the Paint Texture panel in the concept.

**Console.** Modelled on CookieJarTools' [Sifter](https://github.com/CookieJarTools/Sifter), a Unity console
whose source is in `Dev/CookieJar` (design notes in `Docs/Sifter-Design.md`):
- Every part of a stack trace is coloured for what it is, and any frame can be clicked.
- Categories come from the messages themselves, with nothing to declare.
- The list survives a script recompile, which here means C# hot reload.

What is built is described under the editor above. Its lines are kept across hot reload, since the Console is the
editor's own and nothing of it reloads. **Its settings** have a screen of their own, opened from the toolbar's gear,
in the Console's place: a sample of three lines and a stack, drawn by the Console's own row and stack code, then row
height, colour by kind, alternating rows, a category shown as its name, a dot or not at all, the stack's namespaces,
parameters and My code only, a colour for errors, warnings and each part of a frame, how many lines are held, Clear
on play, and the project's category colours. A change shows in the sample and the Console at once.

### VoxDocs

A project's own documentation, in the editor and part of the engine, in its own crate (`crates/voxear_docs`). It
began as the CookieJarTools Cookbook for Unity, rebuilt here and renamed for Voxear; that tool's source and design
are in `Dev/CookieJar` (`Assets/CookieJarTools/Cookbook`, and the guide in `Docs/Cookbook Guide`).

**What exists now** *(first slice)*: a **VoxDocs** tab beside the Scene and Game.
- **Pages are plain Markdown files** in the project's `Docs` folder, so they can be written in any editor and
  shared with git. A folder's own words are in its `_folder.md`. A page's header holds its id, title, tags, when
  it was updated and where it sorts; lines VoxDocs does not know are kept.
- **The Markdown** is CommonMark's everyday parts plus tables, checklists, bare links, `~~strikethrough~~`,
  `==highlights==`, GitHub-style callouts (`> [!NOTE]`, `[!TIP]`, `[!WARNING]` and the rest), heading anchors,
  and `[[Page]]` and `[[Page|words]]` links. It is read by hand, not by a library, into blocks of rich text.
- **Links** go to pages (by id, path or a title only one page has), to headings (`#checklists`, or
  `Page.md#hits` on another page), to paths relative to the page, to files in the project (shown in the Project
  panel), and to the web. A link to a page not written yet is drawn faded and underlined; clicking it makes the
  page beside the one it is in and opens it to write.
- **The panel:** the pages down the side as a tree, a box that finds pages by every word typed, back and
  forward, the page with its title, tags and date, and for a folder what is in it. Ticking a checklist box saves
  the page. Code blocks have a Copy button, and are coloured as a code editor colours them (`highlight`, a small
  reader for each of C#, Rust, TOML, JSON, `.vui` markup and XML, `.vss` and CSS, and shell, for a dark theme or a
  light one, which the editor tells it); their tabs show as spaces to the next of every four columns. The editor's
  Inspector shows a selected script's code, and a UI document's markup, coloured the same way.
- **Tags and headings**, as the Cookbook has them: the tags over the tree, the eight most used and any picked
  (Show all … tags for the rest), each with how many pages have it; picking tags shows only the pages with every one, as
  the find box does with words, and a tag on a page picks it too; past eight tags, a box finds those with the words
  typed in them. **On this page** lists a page's headings down to
  the third level beside it, when it has three or more and the reading area is 640 pixels wide; the one being read
  is picked out as the page scrolls, and a click goes to one.
- **Home**: the top page, under its own words and what is in it, lists the six pages updated most lately with their
  dates, and a line saying how many things need looking after, which opens Docs Health. Any page also opens from the
  command bar (Ctrl+K), which lists every page by its title.
- **Docs Health** *(`health`)*: Health in the toolbar shows, in the page's place, what needs looking after: pages out
  of date (a project file they link to changed on a later day than the page did, by git's last commit of each, or for
  a file with changes not committed, its own time; a page git does not know goes by the date in its header,
  `history`), links that go nowhere (a page not written yet among them), pictures that are not there, and pictures in
  the pages' `images` folders that no page shows. Each entry links to its page or file. Once there is a Code Reference
  it also finds notes written for code that is gone, renamed, moved or taken out, and lists the project's own types
  that no page is about (nothing marked `[Documentation]`) and how many parts of each have no `///` comment, which are
  worth knowing but not counted as things wrong. Git is asked once for every page and file in one look through the
  history, kept until the pages change, and asked again whenever Health is opened.
- **A page's menu** in the tree (a right click) copies a link to it, and for a page of the project's own a
  `[Documentation]` attribute naming it by its id, ready to paste on code.
- **Pictures**: `![what it shows](images/Day.png)`, from the page's folder (pictures kept with a page sit in an
  `images` folder beside it) or the project's. A page shows its PNG, JPEG and GIF pictures at their own size, or
  narrower to fit, keeping their shape; the editor reads them a couple a frame, shrinks any over 2048 pixels, and
  keeps them for the session. Until then, and for one that is not there, its name shows instead. A picture in a
  list or quote shows as its name for now. **Live assets**: a picture naming a prefab, model or material
  (`![The lamp](Prefabs/Lamp.prefab)`) shows its preview, as the Project panel draws it, changing when the asset
  does. A material shows its fields under it too, as the Inspector has them, colour picker and all, to change right
  there; the material is saved and its preview drawn again. A picture file dropped on the editor while a page is
  being written is copied into the `images` folder beside the page (a number added to its name if another is there)
  and put in at the cursor; a file of the project dropped is shown from where it is, a picture or a live asset, or
  linked.
- **Writing a page**, as the Cookbook does: **Edit** shows its title and tags over its Markdown, with the page
  as it will read beside it, drawn again a moment after each change, and the cursor at the end of the text. The
  status says whether it is saved. The page's tags are chips, each with an × to take it off; what is typed becomes
  one at a comma or Enter, and the project's tags that fit what is typed, the most used first, are suggested under
  it, to add with a click. **Save** or Ctrl+S writes it with today's date, and so do **Done** and opening
  another page, so nothing written is lost. A new title renames its file, or its folder, keeping its id, so links
  by id and Back and Forward still find it; tags are kept once each. Under the title, **Image…** lists the project's
  pictures and live assets, **Link…** its pages, and **Action…** the commands and the kinds of check and asset step,
  each putting its Markdown in at the cursor. **Capture Scene** puts in a PNG of the Scene view, and **Record Scene**
  and **Record Game** three seconds of the Scene or Game view as a GIF, fifteen frames a second and no wider than 640
  pixels, made off the main thread. The renderer copies the view before the UI draws over it, so the editor's
  overlays are not in them; when VoxDocs shares its place with the view, the view shows while it is taken and the
  page comes back with the picture. They are kept in the `images` folder beside the page. GIFs play on a page: each
  frame is uploaded once, and the one due swapped in where the picture shows, without drawing the page again.
- **The Code Reference** *(`code`)*: a page for every public type in the game's scripts and in Voxear.Core, in a
  folder after the project's pages, with a folder for each namespace, the game's first. Inside each, the pages sit in
  the folders their sources are in, as `Inspector/Help` for Voxear.Core's `managed/Voxear.Core/Inspector/Help`, read
  from the assembly's debug symbols; a folder the namespace already names is left out. Each time the editor describes
  the scripts, `Voxear.ScriptInfo` writes it beside their build as `Code.json`, from reflection and the XML the
  compiler makes of the `///` comments. A type's page shows how it is declared and what its comment says, then its
  constructors, values, fields, properties, methods and events, each with its declaration, comment, parameters and
  what it returns. An override with no comment shows the comment of what it overrides, so a behaviour's `Update` says
  when it runs. Equals, GetHashCode, ToString and constructors without parameters show only when they have a comment.
  A `<see cref>` to a type with a page links to it. The find box finds the pages, after the project's own (the command
  bar leaves them out, as they would crowd it). A page is made again from the code each time, so what is written on a
  type's page is its **note**: Edit writes it, with tags, and the page shows it under Notes. Notes are kept in
  `Docs/.code-notes`, a Markdown file for each type named by its full name, which the tree does not show; one emptied
  goes, file and all. Any page links to a type as `[[code:Voxear.Prefab]]` or `[[code:Voxear.Prefab|Prefab]]`, and a
  link to a type that is gone shows in Docs Health.
- **Code that points at pages**: `[Documentation("Combat/Damage")]` on a behaviour, component, field, property or
  method names a page by its path or id, with a heading after a hash if wanted. The Inspector shows a book button on
  a documented behaviour's section and beside a documented field, which opens VoxDocs at the page.
  `[Excerpt("Combat/Damage#falloff")]` on a field shows that section of the page above it instead, in a fold that
  starts closed: the section runs to the next heading as big or bigger, and is drawn with the page's own look, again
  whenever the pages change, so writing the page shows in the Inspector at once. A link in it opens VoxDocs. A page
  lists the code pointing at it under **In the code**, each a link to its Code Reference page, and the Code Reference
  says which page documents a type or member, so an attribute naming a page that is not there shows in Docs Health.
  Hello's GameManager has both.
- **Step-by-step guides**: a link to an action or a check on a line of its own is a step. `[Add a light](<action:New
  Point Light>)` is a button that runs the command with that title, as the command bar lists it: the editor's own, or
  a script's `[Command]`, run on the edited level and undone as one step (a title with spaces goes in angle brackets,
  as any address with spaces does). `action:create/Material` makes an asset as the Project panel's New menu does (a
  Folder, Scene, Level, Material or Script), and `<action:create/Material?at=Materials/Brass.material>` makes it just
  there, or finds it there already, showing it in the Project panel. A check ticks itself while what it looks for is
  there, and says under it what is still to do: `check:obj/Sun` for an Obj by name, `check:component/Light` for an Obj
  with a component or a behaviour, `check:file/Prefabs/Lamp.prefab` for a file, and
  `check:code/Hello.Tools.SpinnerAOnTheRight` for a check written in C#: a static method marked `[DocsCheck("…")]`,
  returning `bool`, or `string` with what is still to do. It runs through the scripts (`ScriptRuntime::run_check`)
  against the edited level, once a second; the first starts the scripts, without playing, if nothing has; while
  playing it runs against the game. The editor runs the actions and looks at the checks for the page being read. A
  page with steps says how many are done, with Start again to clear the ticks; the actions each person has run are kept on their
  machine in `.voxear/VoxDocs.toml`. Hello's VoxDocs Guide has one, with a check in Hello's `Tools.cs`.
- `samples/Hello/Docs` shows it: how the sample works, and the guide to writing pages.

- **The Voxear Manual**: the engine's own pages, Markdown in the checkout's `manual/` folder, which
  `voxear-dist` packs as an archive of its own, for the launcher to offer as an optional part of an install, which
  then has them in its `manual/` (`voxear_engine::manual_folder`); an install without it has no manual in VoxDocs.
  The editor shows them in every
  project as a folder after the project's pages and before the Code Reference (`Library::set_manual`). They are read
  like the project's but not written, ticked or looked after: Edit is hidden, Docs Health passes them over, and
  their pictures come from the manual's own folders. Their paths start `manual:`, as `manual:Scripting/Commands.md`;
  a project's page links to one as `[[manual:Commands]]`, by title or path, and `[[Commands]]` in the manual finds
  the manual's own page, as the manual cannot know a project's. They come after the project's pages in a search,
  and are in the command bar and Link…. A guide's steps work in them, so the manual can show a step by running it.
  A test reads the checkout's manual and fails on any link that goes nowhere or picture that is not there.
  The pages are written for people to read: plain words and short sentences, each term explained where it first
  appears, an example before the details, and nothing that sounds generated. They cover getting started, Objs
  and levels, scripting in C# (components and systems among it), models and materials, lighting and the look,
  the game's UI, content and builds, finding problems (the Console, the Profiler, the Frame Debugger, the
  Entities panel and a running game's own tools), and VoxDocs. Where the editor
  cannot do something yet, such as placing a model or setting a scene's sky, a page says so and shows the file to
  write instead.

**Still to come**: the manual's pages on each part of Voxear as it is built: input, audio, physics, animation and
the rest.

**Speed.**
- A **command palette** on Ctrl+K reaches every action, asset and setting *(implemented; see "What exists now")*.
- Keyboard shortcuts appear everywhere, with fuzzy search in every list.
- Selection-aware context actions.
- Every long list (Hierarchy, Project, Console, inspector arrays) is a virtualized list or tree view, so a scene of
  100,000 Objs scrolls as smoothly as one of 10.

**Core.**
- Undo and redo for every edit, as commands *(Inspector and handle edits implemented; see "What exists now")*.
- Play mode with state restore *(implemented; see "What exists now")*.
- **C# hot reload:** game scripts live in a collectible load context. On change, the new build loads, behaviour state
  is carried over, and the old context unloads *(implemented in the editor; see "What exists now")*.

**Extending.** Custom inspectors, windows, gizmos and tools are written in C#, using the same Voxear UI.

### The Inspector and its attributes *(first part implemented in M3)*

**Easy.** Every serialized field shows with a fitting control and no code: numbers, vectors, colours, enums,
`Ref<T>` and Obj pickers, nested `[Serializable]` types as foldouts, and arrays and lists as reorderable,
virtualized list views.

**Attributes, as Odin Inspector has them,** so designers get a tailored inspector from attributes on the field.
They live in `Voxear.Core` beside `[SerializeField]`, so game code needs no editor reference, and cost nothing
at runtime.

```csharp
[FoldoutGroup("Movement")] [Range(0, 20)] [Suffix("m/s")]
[SerializeField] private float speed = 6;

[FoldoutGroup("Movement")] [ShowIf(nameof(canFly))]
[SerializeField] private float liftForce;

[Required] [AssetsOnly] [InfoBox("Plays when the enemy is hit.")]
[SerializeField] private Ref<Prefab> hitEffect;

[Button("Bake path")] private void BakePath() { ... }
```

- **Grouping and layout:** `[FoldoutGroup]`, `[BoxGroup]`, `[TabGroup]`, `[HorizontalGroup]`, `[Title]`,
  `[PropertyOrder]`, `[Indent]`, `[LabelText]`, `[HideLabel]`.
- **Conditions:** `[ShowIf]`, `[HideIf]`, `[EnableIf]`, `[DisableIf]`, `[ReadOnly]`, `[HideInInspector]`, and
  `[ShowInInspector]` for properties and runtime state.
- **Values:** `[Range]`, `[MinValue]`, `[MaxValue]`, `[Suffix]`, `[Multiline]`, `[ProgressBar]`,
  `[ValueDropdown]`, `[EnumToggleButtons]`, `[ColorPalette]`, `[PreviewField]`.
- **Validation:** `[Required]`, `[ValidateInput]`, `[AssetsOnly]`, `[SceneObjectsOnly]`. Problems show on the
  field, and the build checks every scene and prefab, listing failures in the Build window.
- **Help:** `[InfoBox]` (optionally conditional), `[Tooltip]`.
- **Collections:** `[ListDrawerSettings]` (paging, index labels, drag to reorder) and `[TableList]`, which shows a
  list of structs as a table.
- **Actions:** `[Button]` on methods, `[OnValueChanged]`.

Conditions and callbacks name members with `nameof`, so renames carry through and the compiler catches typos.
Voxear.ScriptInfo describes each build of the scripts in a process of its own, so the editor reads no reflection,
and an analyzer makes a wrong name or shape a compile error where the attribute is written (see below).

**What exists now.** The attributes are in `Voxear.Core` (`Inspector/`: Layout, Conditions, Values, Help).
`Voxear.ScriptInfo`, which already describes each build of the scripts in a process of its own, writes what each
field's attributes ask for into the description as an `inspector` object (`InspectorMetadata`), so the editor
still reads no assembly; a source generator can take its place later without the editor noticing
(`script_types::FieldInspector`). The Inspector (`attributes`) applies:
- **Grouping and layout:** `[FoldoutGroup]`, `[BoxGroup]`, `[HorizontalGroup]` and `[TabGroup]`, with "A/B"
  for a group in a group, and the tab picked and the foldouts closed kept while the Inspector builds again;
  `[Title]`, `[PropertyOrder]` (a field's list items and table fields move with it), `[Indent]`, `[LabelText]`
  and `[HideLabel]`.
- **Conditions:** `[ShowIf]`, `[HideIf]`, `[EnableIf]` and `[DisableIf]`, on another field of the same behaviour
  or table, true, non-zero, not empty or set, or equal to a value given (an enum's by its name), read as the
  scene sets them, so they work without the game running; the Inspector builds again when one changes.
  `[ReadOnly]` and `[HideInInspector]`.
- **Values:** `[Range]` (a slider beside the value), `[MinValue]` and `[MaxValue]`, which hold what is typed
  within them, `[Suffix]`, `[Multiline]`, `[ProgressBar]` (a bar a drag sets), `[EnumToggleButtons]` and
  `[PreviewField]` (a larger preview of the asset, under the field).
- **Help and validation:** `[InfoBox]` (a note, warning or error, shown while a field holds if given),
  `[Tooltip]` (under the label once the pointer rests on it for half a second), and `[Required]`, an error above
  an empty reference. `[Documentation]` and `[Excerpt]` link a behaviour or field to VoxDocs (see "VoxDocs").
- **The behaviour's own code, while editing:** `[Button]` on a method that takes nothing puts a button under the
  behaviour's fields; `[OnValueChanged(nameof(Method))]` calls a method each time the field is changed;
  `[ValidateInput(nameof(Method), "message")]` asks a method that takes the value whether it is right (it answers
  `bool`, or `string`, empty when it is) and shows an error above the field while it is not; and
  `[ValueDropdown(nameof(Member))]` offers the values a method, property or field gives, by name when they are
  `ValueDropdownItem`s.
  - In edit mode a behaviour has no instance, so each call runs on a copy made for it: the scene's values set on a
    new instance, bound to its Obj so `Obj` works, with no Awake or other callback, and let go after
    (`InspectorCalls` in Voxear.Core, `ScriptRuntime::inspector`). The scripts start for it without playing, as a
    guide's check starts them.
  - The fields a method changes go back into the scene: a button's as a step of its own to undo, a callback's with
    the change that called it. References a method sets are not carried back yet.
  - Checks and dropdowns are asked again only when the selection or the Obj's scene values change, so a method that
    throws is not asked over and over. An error shows in place, so a field being typed in keeps its focus. A value
    the scene set that a dropdown does not offer stays first in its menu.
  - While playing, buttons and callbacks run on the running behaviour.

- **Collections and colours:** `[TableList]` shows a list of `[Serializable]` values as a table, a column for each
  of their fields and a row for each item, with a button on each row to take it out. `[ListDrawerSettings]` shows a
  list a page at a time (`NumberOfItemsPerPage`), with buttons to turn the page, and labels each item by its index
  (`ShowIndexLabels`) or not at all. `[ColorPalette("#e63946", "#457b9d")]` puts swatches under a `Color` field,
  and a click picks one. `[ColorUsage(hdr: true)]` lets one go past white: the picker adds an Intensity in stops,
  kept as the sRGB colour times 2^stops, and the swatch shows its hue. A list's item is dragged by its label onto another of the same list, which moves it to that
  place, as a step to undo; an item with no label, and a table's rows, are not dragged yet.
- **The build's check:** before its content, a build checks every scene and prefab for a `[Required]` field left
  empty and a value a `[ValidateInput]` method says is wrong, asking the method through the scripts it has just
  started (`field_checks.rs`). Each problem is a warning in the build's log, which the Build window shows, naming
  the file, the Obj and what is wrong, and the report keeps them; the build goes on. A prefab's instances in a
  scene are left to the prefab's own file.

Still to come: `[ShowInInspector]`, `[AssetsOnly]` and `[SceneObjectsOnly]` (a Voxear field takes one or the
other already). A source generator, as
first planned, is not needed: ScriptInfo already gives the editor every attribute without the editor reading the
assembly.

**The analyzer** *(implemented)*, `Voxear.Analyzers`, comes with every game's scripts through
`Voxear.Scripts.props`, so a mistake shows where it is written, in the build and in a code editor:
- `VOX0001`: a condition, or `[InfoBox]`'s `visibleIf`, names no field of its type.
- `VOX0002`: `[OnValueChanged]` names no method of its type that takes nothing.
- `VOX0003`: `[ValidateInput]` names no method that takes the field's value and returns `bool` or `string`.
- `VOX0004`: `[ValueDropdown]` names no method taking nothing, property or field that gives a list.
- `VOX0005`: `[Button]` is on a method that takes parameters.
- `VOX0006` (a warning): `[Range]`, `[MinValue]`, `[MaxValue]` or `[ProgressBar]` is on a field that is not a number.
- `VOX0007`: a `[ColorPalette]` colour is not `#rrggbb`.

Names given with `nameof` are checked by the compiler already; these catch names in quotes and members of the wrong
kind. It is built against Roslyn 4.8, which newer compilers load, and tested by compiling snippets of game code in
memory (`Voxear.Analyzers.Tests`).

**Gizmos** *(implemented)*: a behaviour overrides `DrawGizmos(Gizmo gizmo)`, one callback in place of Unity's two,
and draws with `Draw`, told `gizmo.IsSelected` and `IsHovered`. The editor asks each frame, after debug draw counts
down, for the Scene views that show gizmos (`editor/scene_gizmos.rs`). While editing, a behaviour is only its
scene's values, so Voxear.Core's `SceneGizmos` keeps a copy of each type that draws gizmos (ScriptInfo says which,
`gizmos` on the behaviour), bound to its Obj and filled again only when its values change, and asks it through the
Inspector's JSON calls; while playing, the running behaviours draw theirs. Their lines are marked as gizmos (a bit
in the line call's flags, `Line::gizmo`), and a view draws them only when its `ViewOptions::gizmos` is on: a Scene
view with its Gizmos button on, never the Game view. A gizmo that throws is logged once, not every frame. Voxear.Core
counts the gizmo lines each behaviour draws (`Draw.GizmoLines`) and answers with them by Obj, so the editor keeps each
line with its Obj until the next frame's (`GizmoLines`) and a click within 5 pixels of one selects that Obj ahead of
picking meshes. `[GizmoIcon]` names one of Voxear UI's icons through the `IconName` enum; ScriptInfo writes it as the
type's `icon`, and the Scene views draw it where each Obj with the behaviour is, in a disc a click selects
(`Shape::Icon`, an icon drawn as a shape).

**Handles on fields** *(implemented)*, so a value is dragged where it belongs with no editor code:
`[PositionHandle]` (a `Vector3`, or every point of a list joined as a path), `[RadiusHandle]`, `[DirectionHandle]`,
`[BoundsHandle]`, `[ArcHandle]` and `[SliderHandle]`, each with a `Color`, and points and directions in the Obj's
space unless `Space = HandleSpace.World`. ScriptInfo writes each as a `handle` in the field's inspector settings
(`FieldHandle`), and the editor's `field_handles` draws them for the selected Obj while editing, as dots under the
move, rotate and scale handles: a press on one is taken before the UI, as theirs is, the drag writes the field
through the same path the Inspector uses (`fields::set_raw_at`), and the Obj before the drag and after is one step
to undo. Ctrl snaps points to the snap distance, lengths to tenths, and angles to 5°.

**Handles in code** *(implemented)*, for tools of a game's own: `Handles.Position`, `Radius`, `Slider` and `Button`
in `DrawGizmos`, each taking a value and giving it back as the drag left it. Voxear.Core lists the handles shown
each frame, named by the behaviour's Obj and type and the order it showed them in, and gives the gizmo call's answer
that list; the editor's `script_handles` draws their dots, takes a press on one before the UI, and sends the next
gizmo call which handle is held and where to, or which button was clicked. Only while one of its handles is held
are a behaviour's fields compared before and after its gizmos run, so `DrawGizmos` changing a field on its own never
reaches the scene; the changed fields' `[OnValueChanged]` methods run, and while editing the fields come back to be
written into the scene through `fields::set_raw`, with the Obj before the drag and after as one step to undo. While
playing, the running behaviour simply keeps its new value.

**Custom drawers** *(implemented)* are C#, built with Voxear UI, the UI games draw theirs with: `ValueDrawer<T>`
draws every field of a type, and `AttributeDrawer<TAttribute, T>` (or `AttributeDrawer<TAttribute>` for any type)
the fields marked with an attribute of the game's own. A drawer builds its elements in code in `Build(root)`, once,
or gives its `Markup`, a `.vui` document; and a `Draw(value, ui)` writes the value into the elements and gives it
back as what was clicked leaves it, reading clicks with `WasClicked`. A drawer built in code draws the value alone,
as the Inspector's own control goes only in a markup's `next` element; its elements' events are raised just before
`Draw`. A list's drawers draw each item; a value a drawer draws has no rows of its own.
- **The chain:** ScriptInfo writes each field's drawers by name, outermost first: one for each of its attributes,
  in the order written, then its type's (`drawers`, or `item_drawers` for a list). Each is built in the `next`
  element of the one around it, and the Inspector's own control goes in the innermost one's, or nowhere. The label,
  groups, conditions and decorations stay the Inspector's, so `[InfoBox]` above a drawn field still shows.
- **Running them** (`field_drawers.rs`): a drawn field shows its own control until the edit-mode scripts start.
  Then the editor opens its drawers, which live in `Voxear.Core`'s `InspectorDrawers` until the Inspector is built
  again, and builds their markup, with the project's sheets it names. A field is drawn, innermost drawer first, when
  it is built, when its value changes elsewhere (undo, a callback), and when something in it is clicked or changed;
  all of a frame's fields go in one call through the Inspector's JSON calls, so no interop version changed. While
  they draw, the editor lends the scripts its UI as `ScriptServices` (`DrawerUi`), answering `UiDocument.Find` and
  the element calls through the same `UiNumbers` the game's UI keeps, with numbers of its own from 2²⁴ up. A value
  that comes back changed goes into the scene, typed as the field is, as part of the frame's step to undo, and
  calls the field's `[OnValueChanged]`. A drawer that throws stops drawing until the Inspector is built again.
- While playing, a drawn field shows its own control.
- **The game's own windows** *(implemented)*: an `EditorWindow` in the game's C#, as Unity's, is a dock panel
  opened from any window's menu (Add Level Tools) as many times as wanted, each its own instance, numbered by the
  editor (`window-1`). ScriptInfo lists them (`windows`, with `[Window]`'s title and icon). The editor opens each
  in the scripts, which give its markup, builds that in the panel, and every frame the panel shows has the window
  raise its elements' events and `Update`, through the same JSON calls and `DrawerUi` the drawers use, with
  numbers of its own from 2²⁶ up. It runs in the edit-mode scripts while editing and the game's while playing,
  which are the same runtime, so a window keeps its state across play. One the scripts let go of, as on a
  reload, answers that it is gone and opens again. The editor's memory keeps which window each panel was, so a
  layout opens its windows again.
- **The game's side bar** *(implemented)*, the easy way and the open way: `[SideBarButton(IconName.Grid, "Snap")]`
  on a static method is an icon button on the editor's rail, under Levels, that runs it as a `[Command]` runs
  (`Commands.Run` takes either attribute), its title the button's tooltip; methods sharing a `Menu` share one
  button, which opens a menu of them beside it. A `SideBarItem` is an `EditorWindow` built in a panel of the
  rail rather than of the dock, through the same calls (`open_rail_item`), for custom elements. ScriptInfo lists
  both (`side_bar`: `buttons` and `items`, the items left out of `windows`), and `editor/side_bar.rs` builds them
  again whenever the scripts' description changes.
- **Behaviour inspectors** *(implemented)*: a `BehaviourInspector<T>` draws a whole behaviour, of type `T` or
  derived from it, in place of its fields, as Unity's custom `Editor` does. ScriptInfo names it on the behaviour
  (`inspector`), and it runs as a drawer of a field with no path: the editor opens it with the shown Obj, its value
  is the table of fields the scene sets, and its `Draw(behaviour, ui)` gets a copy of the behaviour made from them
  on its Obj, as `[Button]`s do. The fields the copy ends with changed come back as a table, each set in the scene
  as part of the frame's one step to undo. The behaviour's usual rows are built in a panel after the inspector,
  which moves into its markup's `next` element (`Ui::move_into`), or out of sight without one.

### The Inspector's Debug mode *(implemented)*

Each Inspector's `⋯` button, beside its padlock, switches it between Normal and Debug, as Unity's Inspector menu
does; each Inspector keeps its own (`Inspector::debug`). In Debug mode `Inspector::show` builds nothing of its
own: it leaves a `debug_inspector::DebugView` in its root, and the editor fills it each second, four times a
second while playing, from rows `debug_inspector::obj_rows` and `asset_rows` make:

- **The engine's own state**: the entity, Name, scene path, Parent, children, layer, the world transform from
  `world_matrix`, `PrefabInstance` and `FromPrefab`, and each behaviour's handle while it runs.
- **Every component as the scene file writes it**: `scene_file::capture` of the Obj alone, as TOML, a section for
  each table, inner tables as dotted keys; a string that reads as a GUID shows the asset's path beside it.
- **Every field of each C# behaviour**: `ScriptRuntime::debug_fields` asks Voxear.Core's `DebugFields` (through
  `InspectorCalls`, `debug-read`), which reflects every instance field from the behaviour's class down to
  `object`, public or not, saved by scenes or not, a backing field by its property's name, with its value in words.
  Playing, it reads the running instance by its handle; editing, a copy made from the scene's values, as `[Button]`s
  are run. No attribute groups, hides or draws them.
- **Live state while playing**: a body's velocity, spin and sleep from the `PhysicsScene`, an Audio Source's voice
  from `GameAudio::source_voice`, and the LOD drawn for the Game or Scene view's camera (`lod_inspector::drawn_lod`).
- **An asset's**: its GUID, kind, mount and size, its `.meta` flattened, what it names
  (`content_build::asset_needs`, as a build finds them) and what of the project names it, read once.

Rows are read-only; a row's menu copies its value or its path in the scene file (`Ui::copy_text`). Tools reach it
with `inspector.mode` and `inspector.debug`. C# has no API to the editor's panels, so neither is reached from it.

### Finding a setting by what it does *(implemented)*

`setting_search` holds one list of every setting the editor has (`everything`): Project Settings' and Preferences'
`Setting`s, the Lighting panel's (`lighting_panel::described`, with what must be set for one to show), import
settings (`import_fields::DESCRIBED`), and the fields of the components on the open level's Objs, each component's
once, with the tooltip the Inspector shows (`inspector::field_tooltip`). `search` matches each word typed against a
setting's label, where it is and its tooltip, a word's start or a word it starts (`shadows` and `shadow`), and the
words of its group in `SAME` (shimmer, flicker, aliasing…); every word must match something. A label match counts
most, then where it is, then the tooltip, and a word that means the same less than the word itself; a label that
reads as the query letter by letter gets the palette's score on top. Each result carries the words it matched and
the line of its tooltip that did.

The palette gathers the list as it opens and ranks results beside its own, marking the matched words in the title
(rich text) and showing the tooltip's line; a setting it already lists by name keeps its entry. Each settings
window's search uses the same match, with the line that matched under a row found by its tooltip. A result is
found again by `Place::key`: a Project Settings or Preferences key, or `lighting:`, `component:` and `import:` keys,
which `Editor::show_found` opens: its window, the Lighting panel's tab, or the Obj selected in the Inspector, and once
laid out, the row scrolled to (`Ui::scroll_into_view`) and marked for a moment (`setting_search::Flash`). Tools use
`settings.find`, and `settings.show` takes any of these keys.

### The design

The editor's visual specification, which the default theme and the editor's sheet implement. It began as the
Graphite + Abyss spec and now takes its colours and density from the editor concept: compact, with narrow gaps.

| Token | Value | Token | Value |
|---|---|---|---|
| bg (window) | `#0C0E10` | text | `#ECEDED` |
| panel | `#191A1C` | text-2 | `#C8CCD1` |
| overlay | `rgba(28,29,33,.92)` | muted | `#9EA4AE` |
| line | `#25272B` | accent | `#7988FF` |
| line-2 | `#2E3036` | accent-soft | `rgba(121,136,255,.2)` |
| field | `#212227` | on-accent | `#FFFFFF` |
| field-line | `#2E3036` | success | `#4CB782` |
| hover | `#232428` | axis X / Y / Z | `#EB5757` / `#4CB782` / `#5E8BF0` |
| selected | `#2D3039` | seg-on | `#393C45` |

- **Type:** Inter 400, 500 and 600 at 12px on a 16px line; titles 12px 600; numbers in JetBrains Mono 11px; small
  labels 11px muted.
- **Shape and density:** panels are rounded 8 with 6px gaps between them; controls are 24px tall and rounded 5;
  rows are 24px, panel headers 32px with 22px tabs, the top bar 40px and the status bar 22px. Icons are 13 to
  14px with a 1.5px round stroke, 16px in the rail; trees indent 14px.
- **The top bar's play controls** sit in a field-coloured pill, play in the accent and pause and step muted, as
  icons rather than filled buttons.
- **Principles:** one accent; thin borders and narrow gaps rather than heavy chrome; shadows only on what floats
  over the viewport; mono for numbers.
- The overlays over the 3D view are frosted glass: `backdrop-filter: blur(16px)` under a lighter wash of the
  overlay colour (see "Backdrop blur" under the UI).
- **Not yet:** the concept's Voxel Brush panel, which is example content.

### The editor concept

The design target for M3's **look and layout**, whose style the design above now defines. The concept's content is only an example scene: its voxel
terrain, brush tools and asset names are placeholders, not planned features.

- **Top bar:**
  - the Voxear mark
  - workspace tabs (World, Animation, Profiling), which became the Layout menu, after Unity's
  - a command bar ("Search or run a command", Ctrl+K)
  - play, pause and step in the centre
  - an accent **Build** button that opens the Build window; the concept's avatar is left out
- **Left rail.** In the concept, icons for the main areas (World, Layers, Code, Audio, Animation), with source
  control at the bottom. The editor's rail opens the Levels and Settings drawers for now; the other areas join it
  as they are built.
- **Hierarchy:**
  - a filter box
  - folders that group Objs
  - a per-type icon on each Obj
  - an accent outline on the selected row
- **Project, with a Packages tab:**
  - a breadcrumb
  - folders with item counts
  - files with their sizes
- **Viewport:**
  - Scene, Game and VoxShade tabs
  - a shading mode menu, a Gizmos toggle and full screen
  - a floating tool strip: select, move, rotate, scale, tool modes, Pivot/Global and grid snap
  - Unity's axis colours on the gizmo, and a view gizmo bottom right
  - a live stats chip bottom left
  - tools as floating overlay panels with segmented mode buttons, icon grids, swatches, sliders and toggles
- **Inspector, with Lighting and Navigation tabs:**
  - a header with the Obj's icon, name and enabled toggle, then Tag, Layer and Static
  - Transform rows with coloured X/Y/Z fields
  - components as collapsible sections with enable toggles
  - a dashed **Add Component** button at the end
- **Status bar:**
  - on the left, status and script compile time
  - on the right, the graphics API, FPS, memory and the git branch
- **Style:**
  - near-black panels with rounded corners, separated by gaps
  - one accent for selection, toggles and primary buttons (indigo, in the design above)
  - Inter for text, and a monospaced face for numbers
  - compact rows, as in Linear

## Input

Unity's Input System concepts, with the pain points removed and the hard parts built in.

```csharp
// Easy
if (Input.Pressed("Jump")) Jump();
var move = Input.Vector2("Move");

// Advanced
var actions = Input.Map("Gameplay");
actions["Fire"].Performed += OnFire;              // interactions: Tap, Hold, MultiTap, Charge
Input.Players[1].Pair(gamepad);                     // local multiplayer device pairing
await Input.Rebind(actions["Jump"], scheme: ControlScheme.Gamepad);
```

- **Actions, maps and control schemes** are assets. The active scheme switches automatically on the last device
  used.
- **Rebinding is built in:**
  - A ready-made, themeable rebinding screen (`KeyBindingScreen`, built): the keyboard and mouse or a gamepad drawn
    as a key map (`voxear_input::layouts`, `voxear_ui`'s key map, `voxear_engine::keymaps`), each bound control lit
    with its actions labelled round the device, coloured by category, and Rebind beside each action of the key
    clicked. Each label names its actions with a chip of the key and has a line of its own that crosses nothing:
    edge keys lead straight out, inner keys drop into the gap under their row, and lines bend once outside the
    device, in columns that keep them apart (`keymap::arrange`, checked by `Ui::keymap_crossings`). The pad and the
    mouse are drawn from SVG paths (`Shape::Path`, rasterised into the glyph atlas in pieces, only the edge's
    taking room). The editor's Input Actions window draws the same map.
  - Conflict detection.
  - Per-player persistence.
  - Composites such as WASD into a Vector2.
- **Prompts are native.** A `<prompt action="Jump"/>` UI element, or `Input.Glyph("Jump")`, shows the correct icon
  for the current scheme, device family and layout (Xbox, PlayStation, Switch, Steam Deck, keyboard). Key names are
  localised and follow the user's keyboard layout, so `KeyQ` shows as "A" on AZERTY. The icon updates instantly
  when the scheme changes. *(Built: a game's own pictures, as Prompt Icons (`crates/voxear_engine/src/prompt_icons.rs`):
  a `.prompticons` file maps each control of each kind of device (keyboard, mouse, Xbox, PlayStation, Switch,
  Steam) to a texture or a part of one. The input actions name the set (`prompt_icons`); the game uploads its
  pictures through `Content::ui_picture` once a renderer is there, and `keymaps::prompt_glyphs_with` gives a glyph
  the picture for its control in place of the drawn one, which `voxear_ui` draws as an image. Under it is Voxear's
  own set, one sheet of a CC0 pack's icons built into the engine (`crates/voxear_engine/prompt_icons/`, credited
  in its `CREDITS.md`), which prompts use when the actions name no set; `builtin:drawn` draws them instead. A key
  the player's keyboard types differently from a US one keeps its drawn keycap, so no picture shows the wrong
  letter.)*
- **Actions are named by id.** Each action in an `.inputactions` file has an `id`, given when the editor makes it
  and to each it finds without one, and kept through a rename; Voxear's own actions have fixed ids. `Actions::find`
  takes an id or a name. An `InputActionRef` field (field kind `action`) stores the id and the Inspector picks it
  from the project's actions; Voxear.Analyzers makes `Actions.Map.Action` from the project's file, or from Voxear's
  own, embedded, when it has none.
- Processors (deadzones, curves, invert), action phases, and polling and event APIs both work. Input is read on the
  main thread and sampled once per frame, plus per fixed step for physics.

## Localization

Every piece of text can be bound to a key. When the language changes, everything bound to it updates at once, with
no reload. This works like Unity's Localization package, but with the setup done for you. *(Built so far: string
tables as `.strings` files, `voxear_localization` finding a key's text through ICU's fallback chains, the system
language on Linux, `Localization.Get`, `Format` with plurals, selects and numbers (dates and currencies to come),
`Language` and `Changed` in C#, UI text
bound with `@key`, `LocalizedString` fields, CSV export and import through `vox loc`, pseudo-localisation from the
palette, and string tables edited in the Inspector.)*

```csharp
// Easy: bind once, and the text follows the language
label.Text = Localized("menu.play");                         // UI
[SerializeField] LocalizedString title = "quest.intro.title"; // fields on Behaviours and Definitions

// Advanced: smart strings, explicit locales, change events
var text = Localization.Format("loot.found", ("player", name), ("count", coins));
// "loot.found" = "{player} found {count, plural, one {# coin} other {# coins}}"
Localization.Language = Locale.Get("pt-BR");
Localization.Changed += OnLanguageChanged;
```

**Tables.**
- **String tables** map keys to text for each locale. Entries can carry a translator comment, a character limit and
  a screenshot of where the text appears.
- **Asset tables** map keys to per-locale assets: voice lines, textures with text in them, and fonts.
- Asset tables go through Content's layered catalogs, so a build only loads the current language's assets, and each
  language gets its own bundles.

**Smart strings.** Messages use ICU MessageFormat:
- variables
- plurals using each language's real plural rules
- gender and select
- per-locale number, date and currency formatting

The formatting runs on ICU4X, the same library behind the UI's text shaping.

**Binding.**
- **UI:** a markup attribute, `<label text="@menu.play"/>`, binds an element to a key.
- **Fields:** a `LocalizedString` field on any Behaviour or Definition.
- **World text:** a `LocalizedText` component.
- **Code:** `Localized(key)` returns an observable value.
- **Prompts:** input prompts and key names are localised through the same system.

**Import and export.**
- **CSV import** from a local file or a **URL**. A Google Sheet published as CSV works directly, so translators can
  keep using a spreadsheet.
- Each import shows a diff (added, changed and removed entries) before applying.
- A URL source can re-sync on demand from the editor or `vox loc pull`.
- **CSV export** for translators, with comments and character limits included. XLIFF and PO follow later.
- **Live remote text** in shipped builds is off by default, and the developer opts in per project.

**Editor window (Localization Tables).**
- A grid with keys as rows and languages as columns, with search and filters.
- Missing or outdated translations are highlighted.
- Every cell is editable inline, with a preview of the plural forms.
- Character-limit warnings.
- Find usages, and renaming a key updates every reference to it.
- A one-click **pseudo-localisation** language, which turns text into accented, expanded text (`[Ƥļåý ŧĥé ĝåɱé !!!]`)
  so layout problems show up before translation starts.

**Language detection.**
- **Order:**
  1. the player's saved choice
  2. the store's language (Steam's game language, when the Steam provider is active)
  3. the OS language: `LANG`/`LC_MESSAGES` on Linux, the user's preferred UI languages on Windows
  4. the project default
- **Fallback chains** handle regional variants, for example `pt-BR`, then `pt`, then `en`.
- The ready-made settings screen includes a language picker.

**Script and layout support.**
- Right-to-left languages mirror UI layout automatically, and BiDi text shapes correctly (parley).
- CJK, Arabic and other scripts get per-locale font fallback chains.
- Missing keys show as `⟦menu.play⟧` in development builds and log a warning. Release builds fall back silently
  along the fallback chain.

## Audio

```csharp
Audio.Play(Sounds.Explosion, at: obj.Position);   // easy: 3D one-shot with sensible falloff
```

**Mixer.** A Rust mixer on cpal (`voxear_audio`), on a thread of its own, with buses, effects, snapshots and ducking.
2D and 3D sources, Doppler, and streaming for music. *(Built so far: music and effects buses under a master volume, and
the editor's own preview voices outside them; 2D voices, and 3D ones that fade by the inverse of distance down to
silence at a max distance and pan with equal power from the listener; voices that loop, pause, and change volume and
pitch without clicks, resampled to the device's rate; and long sounds decoded a block ahead on a streaming thread.
The output follows the system's default device: when that device goes away or another becomes the default, as when
headphones are unplugged, the output thread opens the default again, and with none it mixes quietly until one turns
up; Doppler on 3D voices, from each source's and the listener's speed frame to frame, with a level per source; and
HRTF for headphones from Steam Audio; each bus mixed on its own, with a Butterworth low-pass and high-pass, the music
ducked under the effects by an envelope follower, and the volumes and cutoffs sliding to a snapshot's over the time
`Audio::set_transition` asks for.)*

**Sounds** are assets: WAV, OGG Vorbis, FLAC and MP3, decoded by Symphonia. Their `.meta` says whether one loads whole
or streams (by default by its length) and its volume. An **Audio Source** component plays one from its Obj, and the
listener is the first Obj with an **Audio Listener**, or else the game's camera. Each frame, after the game's update,
`GameAudio` brings every source's voice in line with its component and position. Scripts get `Audio.Play(sound)` and
`Audio.Play(sound, at:)` for one-shots, `Obj.AudioSource`, and the bus volumes. A build packs the sounds that scenes and
script fields use, each with its `.meta`, and compressed files as they are. A background load reads and decodes the
sounds its scenes and prefabs use on the loading thread, so they come in with no IO. In the editor, a sound dragged
from the Project into a Scene view or the Hierarchy makes an Obj named for it with an Audio Source playing it.

**Spatial acoustics** come from Steam Audio:
- HRTF binaural rendering. *(Built: Steam Audio 4.8.1 is loaded with `libloading` when first wanted, from
  `VOXEAR_STEAM_AUDIO`, beside the program, or `crates/voxear_audio/steam-audio/lib`, which `fetch.sh` fills from
  Valve's release, so Voxear builds and plays without it. With `Audio::set_headphones`, the mixer makes the HRTF at the
  output's rate on a thread of its own, then gives each 3D voice a binaural effect: the voice's mono samples, at its
  distance's volume, go in blocks of 256, and its stereo plays a block behind, playing out when the voice ends. Without
  the library, or before the HRTF is ready, 3D voices pan. Player builds copy the library beside the player with its
  licence, unless `[audio] steam_audio = false`.)*
- **Occlusion and transmission:** sound is muffled through walls, and materials set absorption. *(Built: from the
  first Audio Source with occlusion on, `GameAudio` keeps Steam Audio's scene of the level's still colliders, those
  without a Rigidbody and not triggers, each as triangles of its `Collider.acoustic` material, built again when one
  changes; each frame Steam Audio's direct simulation, raycast or volumetric, gives each such source a `Muffle`, a
  volume in each of three bands, and the mixer splits the voice there with two one-pole filters. Moving colliders,
  as Steam Audio's instanced meshes, come later.)*
- **Reflections and reverb:** real-time or baked reverb probes, with echo from real geometry. *(Built so far:
  listener-centric reverb. With `Audio.Reverb`, a `RoomReverb` thread keeps its own Steam Audio scene of the same
  walls and runs parametric reflections from the listener every 100 ms at most, 4096 rays of 16 bounces; the RT60 in
  each band it gives drives the mixer's own Freeverb-style stereo reverb, eight combs and four all-passes a side,
  which the 3D voices on the effects bus are sent to in mono. With `Audio.ReverbMode` or `[audio] reverb_mode` set to
  convolution, the thread runs convolution reflections instead, at the mixer's rate (`Audio::sample_rate`, restarted
  when the device's changes), and hands the mixer once a `steam_audio::Convolution`: its own HRTF, a reflection
  effect and an Ambisonics decode effect, made off the audio thread, and a retained reference to the room's source.
  Each block of 256 the mixer reads the source's latest impulse response with `iplSourceGetOutputs`, which Steam
  Audio triple-buffers between the simulating thread and the one reading, so only the audio thread reads it; plays
  the send through it into first-order Ambisonics, two seconds long; and decodes that to stereo, or binaurally with
  headphones on, as the listener faces. The convolution takes Freeverb's place, which fades as it comes in, and
  fades itself out when reverb goes off. Echoes that will not start fall back to reverb times. Baked reverb probes
  are below, with ray-traced audio.)*
- **Pathing:** sound bends around corners and through doorways.

**Ray-traced audio (optional setting).** `[audio] ray_traced`, a level's own `[audio]` over it, or
`Audio.RayTraced` traces sound on the GPU, against the scene the GI traces, rather than Steam Audio's CPU tracer
against the colliders. *(Built.)*
- **Why not Steam Audio's custom scene:** its custom-scene callbacks are called a batch of rays at a time and block
  until answered, a bounce at a time; answered by a GPU a frame or two away, a room's 16 bounces would take a quarter
  of a second each time. Its impulse responses (`IPLReflectionEffectIR`) are its own triple-buffered FIR objects,
  which nothing outside can fill. So the GPU traces the rays and adds up the energy field itself, in Steam Audio's
  own layout and by its own formulas (10 ms bins, three bands, first order; its diffuse and specular terms,
  `irradianceMinDistance` of 1 m, its listener radius and surface offset), and the CPU fits the reverb times the way
  Steam Audio's reverb estimator does (the energy decay curve weighted by air absorption, a line through -5 to
  -25 dB).
- **Renderer side** (`voxear_render::sound_rays`, `shaders/sound_rays.slang`, included by `ddgi.slang` so both its
  builds, ray queries and `SOFTWARE_RAYS`, get it): `Renderer::trace_sound(Some(SoundRays))` before a frame;
  the first camera's own view records "Sound rays" after the scene's BVH, building the scene for it when neither GI
  nor reflections did. The request (listener, up to 64 sources, up to 9 spots, rays, bounces, 16 acoustic presets) is
  written into a host-visible buffer per frame slot; results go to a `GpuToCpu` buffer, cleared by
  `vkCmdFillBuffer` and read in `render()` once the slot's fence has passed (`Renderer::sound_heard`), two frames on.
  Their addresses travel in `Push::textures`, cast to pointers in the shader, so `Buffers` and `GpuFrame` are
  untouched. `soundOcclusionMain` is a workgroup a source, a thread a ray across a disc facing the listener, walking
  up to six surfaces and multiplying the transmission of every other one (a wall's two faces are one wall);
  `soundReverbMain` is 64 rays a workgroup, a row of workgroups a spot, its field added up in group-shared memory in
  whole numbers (2^24 a unit) and flushed with one atomic per non-zero bin.
- **Acoustic materials:** `MaterialDesc::acoustic` (from a material's `acoustic = "concrete"`) fills a spare word of
  `GpuMaterial`; a block world's chunk proxies fill `GpuInstance::acoustic` (its former padding) with the material of
  the surface most of the chunk's quads use, else Rock. A hit reads the instance's, then the material's, then guesses
  Metal for metallic, Glass for glass, Generic otherwise. Cut-out and foliage hits are passed through.
- **Engine side** (`voxear_engine::sound_tracing::SoundTracer`, kept in `GameAudio`): `update` notes the listener and
  each 3D source with occlusion on (those following baked paths stay with Steam Audio) and gives back what the last
  answer said; `Game::tick` then calls `GameAudio::trace_sound(renderer)`, which takes the answer and asks again. The
  listener's fields are blended over frames (keeping 60 to 90%, by quality; started again after a 2 m move), and
  every fourth frame the mixer gets `ReverbTimes` and up to six `EarlyReflection`s, the loudest arrivals of the first
  80 ms with their side, which `reverb::EarlyEchoes` plays as panned, low-passed taps of the reverb send.
  `VoiceParams::reverb_send` (Audio Source **Reverb send**) scales a voice's send.
- **Budget:** the pass's GPU time is read from the frame graph's timings each frame; while the least of the last 60
  is over `ray_budget` (0.3 ms by default) the listener's rays shrink by a fifth, and while under half of it they
  grow by a tenth, up to the quality's 256, 1,024 or 4,096.
- **Fallback, baked reverb probes** (`voxear_engine::reverb_probes`): a Reverb Probe component is an axis-aligned box
  of probes `spacing` apart. The editor's bake hands every probe to the tracer as spots, nine a frame, 8,192 rays of
  16 bounces each, and writes `Level.reverb` (`VXRV` v1: each box's lowest probe, spacing and counts, then three
  `u16` milliseconds a probe, 0 for one inside something). With rays off, `GameAudio` rings the room by the probes
  round the listener, trilinear over those that heard, and by Steam Audio's room outside every box.

**Tools.** An audio debugger shows active voices, occlusion rays and paths in the viewport. *(Built so far: Audio
Sources as speakers in the Scene view, lit while they play, and the Audio panel, which lists every voice the mixer
plays, named by `GameAudio::heard_voices`, from a list the mixer writes after each block only while the panel watches,
and never waits for.)*

## Physics (Jolt)

Rigid bodies, colliders (including convex and mesh), joints and a character controller. Queries cover raycasts,
shape casts and overlaps, and are callable from jobs. Bodies of two dimensions never collide, and queries ask in one
(see [Dimensions](#dimensions)). Collision and trigger events arrive as ECS events and as
`OnCollision`/`OnTrigger` behaviour callbacks. Jolt runs on the engine's job system. The physics step runs in the
`FixedUpdate` stage and is replaceable like any system.

## Animation

**Skinning.** Skinned meshes are skinned in compute shaders, so the GPU does it once per frame for every consumer.
Blend shapes (`voxear_render::blend_shapes`) are added before the bones move a vertex: a mesh's shapes are one block
of words in a pool of `Assets`, for each vertex where its moves start and then the moves themselves (the shape, the
move and the turn of the normal), only for the vertices a shape moves; the cooked file keeps the same block, so it is
copied up as it is. glTF morph targets (named by `targetNames`) and FBX blend shape channels come in as shapes, and
their weight curves as a clip's `ShapeCurve`s. An Obj's `BlendShapes` component holds the weights it wears by name;
its Model Renderer's saved data keeps those the Inspector or a script set, and an Animator sets those its clips key
(a graph's blended as its poses are). A skinning job carries where its mesh's block is and where its weights start
among the frame's, so a part wearing shapes is always skinned into posed vertices of its own and never shares
another Obj's. A mesh whose every vertex is bound whole to one bone, as most box models' are, is not
skinned at all: its bones' matrices are all it needs, and each pass that draws it moves each vertex by its bone as it
reads it (`instanceVertex` in `common.slang`), so it keeps no posed vertices and every Obj drawing the model shares
one mesh. The frame's bone matrices grow to what it needs (`voxear_render::skinning`). Skinning is held to a budget:
posed vertices have a pool of their own, sized in Project Settings, and a part with no room in it is posed by up to
four bones where it is drawn; every part is skinned in one dispatch; a part no camera may see is not skinned again
until one may; and Objs whose poses are one `Arc` are skinned once and share their posed vertices, as Animators far
off in a crowd share poses by their clip and the nearest fifteenth of a second. Furthest off, an Animator is not
posed at all: its Obj's `PlayedClip` names the clip and how far in, and the passes that draw it read the bones'
matrices from the clip's frames, baked once for each model it plays on (`voxear_render::baked_clips`).

**Meshes with no skin** in an animated model, as antlers beside a skinned body or a wheel a clip turns, are hung from
a bone at import, glTF and FBX alike (`voxear_render::hung_meshes`): each is given a skin of one bone, so it is posed,
shadowed, baked for crowds and cooked as any part bound whole to a bone. The bone is the nearest at or above the
mesh's own node in the file, where the file calls it a bone, a skin uses it or a clip moves it, or any of these is so
of one above it. A mesh the file joins to nothing that moves takes the bone of the skin nearest it, but only where it
lies within a twentieth of the skin's longest side of it and is at most three quarters as long: the ground or a wall
a character was modelled beside stays put. The skin keeps where the mesh is at rest (`Skin::place`) and the part keeps
that place too, so it stands right with no pose, and one moved in the Inspector follows its bone from there.

**State machines.** An Animation Graph (`.animgraph`, `voxear_engine::animation::graph`) is what an Animator plays in
place of one clip: parameters (numbers, switches and triggers), and layers, each a state machine over the whole body
or a part of it (the same `BodyPart` masks actions use), laid over the layers before it or added to them, by a weight
or a number parameter. A state plays a clip or a blend tree: 1D, the two children either side of its parameter, or 2D,
every child by gradient band interpolation. A layer's time is how far through its state it is, not seconds, so a
tree's clips of different lengths keep in step and its root travel is theirs by weight. Transitions, a state's own
and a layer's from any state, are taken when their conditions all hold and their exit time has passed; a trigger they
use is taken off the Animator, which keeps parameters set by name over the graph's starting values. A change of state
settles from the old pose into the new as a change of clip does, by inertialization (`Settling`), so there is no
crossfade of two machines. Graphs are read as `Clips` reads Motion Sets, with every clip they name, and played by
`graph_play` on the CPU. Scripts reach them through `ComponentKind::Animator`'s texts (`graph_scripts`), as tools do
through `animator.*`. Sub-state machines, direct trees and clip events are not built: actions with marks, on a
Motion Matcher, are the path for events.

**Motion matching**, the "better system":
- An offline **feature database** stores, per pose, foot positions and velocities, hip velocity, and the future
  trajectory at three sample times.
- Features are normalised per channel, with designer-tunable weights.
- At runtime, the search runs every N frames. It uses a SIMD brute-force or KD search on the CPU for a few
  characters, and moves to the **GPU for crowds**.
- **The GPU search for crowds** (`voxear_engine::animation::crowd_search`, `voxear_render::crowd_search`,
  `shaders/crowd_search.slang`). A Motion Matcher whose search goes to the GPU asks it in `step_searching` rather
  than calling `MotionDatabase::search`: the query's features go into the `CrowdSearch` resource, and the velocity
  asked for is kept in its state (`pending`). After the engine's frame, `crowd_search::send` hands every query to
  `Renderer::search_motion` in one dispatch, uploading each database the first time it is searched (its features
  and runs laid out as `laid_out` gives them, all databases in one buffer, rebuilt when one comes or goes, the old
  kept until the searches reading it are done). One thread takes one query and one run, a clip's frames, and
  writes the least squared distance to them, as the CPU's search does. The dispatch is submitted on the GPU's
  queue for compute alone (`Gpu::beside_queue`), its own command buffer and a timeline semaphore, so it runs
  beside the frames and is done by the next one; with no such queue it goes on the frames' queue after them. Three
  searches may be out at once, each with buffers of its own; one asked while all three are out is answered on the
  CPU. Before the next frame's matching `crowd_search::take` reads what is done, ranks each query's costs as
  `MotionDatabase::search` ranks them (`ranked`), and keeps each answer for its Motion Matcher, which weighs its
  clips by it in `aim_with`, as `aim` does with the CPU's. An answer for a database it no longer plays is dropped,
  and one waited for too long is given up and asked again.
- **Where each searches** is `MotionMatcher::search_on` (`SearchOn`: Auto, Cpu, Gpu). Auto goes to the GPU out of
  the near tier, and near too once 64 or more Motion Matchers play; headless, with no renderer, every search is on
  the CPU. A first search, and one as the legs change way, are always on the CPU, so nothing waits a frame with
  nothing to play.
- **Inertialisation** blends between poses with no pose buffers.
- Trajectory prediction uses critically damped springs.
- Tags (crouch, combat) filter the database.
- The easy path: drop in a locomotion clip set, pick a preset, and it works.

**IK and procedural.** Two-bone IK, FABRIK, look-at, foot placement on terrain, and procedural layers.

**Box models.** A `.boxmodel` is a model built of boxes under bones, with pixels on every face, for the blocky
characters of block worlds (`voxear_render::box_model`). It is not a second kind of model: `prepare_model` reads
it into the same `PreparedModel` a `.glb` becomes, so it is `AssetKind::Model` and everything that places, draws,
poses, previews, reimports or cooks a model does a box model with no path of its own.
- **The file** is TOML, measured in the model's own pixels (`pixels_per_block` of them a metre): the sheet's size
  and pixels, then the bones, each with a pivot from its parent's, a rest rotation and its boxes. A box has a least
  corner from its bone's pivot, a size in whole pixels, and its faces' places on the sheet, either unfolded from
  one corner (`uv`, with `mirror`) or a rectangle a face (`faces`, a face left out not drawn), with `inflate` and a
  rotation about its middle. A side of no pixels makes a flat two-sided sheet.
- **The pixels** are kept in the file: a palette and a byte a pixel where the sheet has 256 colours or fewer, raw
  otherwise, lz4-compressed, as base64 (`Sheet::to_text`).
- **What it is built as:** one skinned mesh, each box's corners bound whole to its bone's joint, but for boxes whose
  cubes stretch; the bones as the
  skeleton, at rest where their pivots put them; one skin of every bone; one RGBA8 texture, never compressed; one
  cut-out material. Face corners sit a sixty-fourth of a pixel inside their rectangles.
- **Cubes that stretch** (`box_model/stretch.rs`): a sculpted box may keep up to four bones and their shares for each
  cube that shows (`Voxels::bend`, `bends` in the file). All such boxes are laid on one grid and meshed as one skin,
  whichever bones they hang from, so no face is made between two of them, and each corner is moved by the average of
  the cubes that touch it: neighbours agree on every corner, so nothing opens as bones turn. Faces are merged only
  where all their corners move alike, which leaves no seam between a large face and small ones that bend beside it.
  Box models made from rigged models are made of them, in the pose the model's skins were bound in, so the renderer's
  own skinning puts the cubes where it would put the model's skin. Skins that only touch are parted
  (`box_model/apart.rs`): where two cubes side by side hold skins that are not joined there and that move apart in
  some pose of the clips, the side between them is marked (`Bend::apart`), so each is closed on it and no corner is
  shared across it. A model's bones can be made otherwise first (`box_model/bone_changes.rs`): skin of a bone merged
  goes to the other before the cubes are made, and names, parents and pivots change between that and baking the clips,
  which are worked out from the source's bones and so move the cubes the same. The Model window's Rig mode changes the
  bends by hand (`box_model/cube_bones.rs`), its rays meeting the cubes where a clip's pose puts them
  (`PosedCubes`). The file keeps what it was made from (`MadeFrom`), and whether it was changed by hand since.
  Their parts are skinned as a file's are, where
  boxes bound whole to a bone are not.
- **Sharp pixels** are a material flag, `MaterialDesc::pixels` (`MATERIAL_PIXELS`): the shaders read the base
  colour at the middle of the pixel a UV falls in, with the UV's own slopes picking the mip
  (`baseColorUv`, `sampleBaseColor` in `common.slang`), in the forward, depth and preview passes and for traced
  cut-outs. Cooked models carry the flag (`COOKED_VERSION` 11).
- **The Model window** (`voxear_editor::model_panel`, `model_view`, `box_part_inspector`, `editor/models.rs`) edits
  one as the Generator panel edits a graph: the panel owns the model and a history of whole models, the editor
  saves it when nothing is held and has the level's Objs follow, and the Inspector shows the bone or box picked.
  Its view is not a second world: the model's mesh and a floor are drawn as a preview with a camera of its own
  (`PreviewCamera`, up to `MAX_VIEW_SIZE` pixels, square, shown cut to the view), so what is under the pointer is
  a ray from that camera against the boxes (`BoxModel::pick`, which also gives the face and the sheet's pixel),
  and outlines and handles are UI shapes projected with it. What changes a model (`box_model/edit.rs`: removing,
  hanging, copying and mirroring bones, moving pivots, moving boxes between bones, free room on the sheet) is
  kept with the model, so scripts and tools change one the same way.
- **Painting** is the same ray: `BoxHit::pixel` is the sheet's pixel under the pointer, so a stroke changes the
  model's `Sheet` and nothing else, and the views upload the sheet again behind the material they have. The flat
  sheet beside the model (`model_sheet`) paints the same pixels directly. `box_model/paint.rs` holds what a sheet
  can do to itself: fill, list its colours, and lay its boxes out again with their pixels.
- **Bones from shape** (`box_model/rig.rs`): `make_bones` reads the boxes as a body with parts round it and gives
  each a bone with a `BoneRole` (body, head, leg, arm, tail, wing). Roles, not names, are what animation goes
  by, so a renamed bone still walks. `add_joint` splits a limb's box for a knee or an elbow.
- **Mob Motion** (`voxear_engine::animation::mob_motion`) is the easy path to animation for these: a component
  that poses a model from how its Obj moved, by its bones' roles, writing the same `Pose` an Animator does. The
  motion is a pure `MobPoser`, so the Model window shows it on a model that stands nowhere. Roles travel with the
  model through import and cooking, since a build has no `.boxmodel` to read them from.
- **A raised layer** (`box_model/layer.rs`) is a second skin on a box whose solid pixels become geometry: small
  blocks over the faces, built with the mesh, bound to the box's bone like everything else, so they bend where
  the limb is cut for a joint. The cost is vertices, so tops are shared along rows, walls exist only at edges,
  and the mesh has a flat version of every layer as a coarser LOD for the engine to pick by distance.
- **Block Mob** (`voxear_engine::block_mob`) is how one gets about a block world: a component that finds a way
  over the world's places (`voxear_nav`, see Navigation: made from the blocks chunk by chunk, so blocks placed and
  dug are seen the frame after) in the background, and walks it corner to corner with the Obj's Character
  Controller, which is what collides. It only moves the Obj; Mob Motion sees the movement and animates. What a
  creature decides to do is left to games and packages.
- **Cubes** (`box_model/voxels.rs`) are a box's other way of being drawn: a grid of small cubes the size of
  the box in pixels, each a place in the model's palette, for shapes six faces do not make. They are a
  property of a box, not a second kind of part, so picking, moving, sizing, mirroring, joints and the tree all
  treat a sculpted box as a box. Colour needs no second material: the palette's colours are pixels of the
  model's texture, in rows under the sheet (`BoxModel::texture`), and every face of a cube points at the middle
  of its colour's pixel, which sharp sampling reads exactly. Faces of one colour are merged, so a part of a
  few hundred cubes is a few dozen quads. Plants and trees are meant to be made this way and grown by a
  Foliage, whose rays for the ground meet a Block World's blocks. A model of one bone sculpted so gets coarser
  LODs of its own cubes halved each way (`BoxModel::plant_lods`, `voxels::halved`), so it stays cubes from afar.
  One that bends in the wind leans as a sheared solid and each of its parts, a run of cubes joined face to face,
  sways sheared about its own foot (`voxels::parts`, which the vertices' wind word names; `wholeOffset` in
  `shaders/wind.slang`): every move is linear in place, so faces are merged at any height and nothing parts.
- **Voxel impostors** (`box_model/plant_cubes.rs`, `plant_voxels.rs`, `shaders/plant_voxels.slang`) draw a plant
  of cubes in the middle distance as its cubes walked by a ray. Cooking keeps a one-bone model's cubes as one grid
  in model space (`PlantCubes`: a cell a byte, naming its palette pixel; `COOKED_VERSION` 22), and uploading puts
  it in one storage buffer with a header, a bit for each 4³ block that holds a cube, and the uvs. A Foliage whose
  mesh has a grid, past where its impostors start (Auto: 30 m, or a quarter of the draw distance), adds each plant
  as the same instance marked `INSTANCE_VOXEL_IMPOSTOR`, its grid's place in `lod_screen[0][0]`: culling passes it
  over, and a list of them by place, casters first, is written for the view. Where the GPU makes the plants'
  instances, a chunk reaching between where voxel impostors start and pictures take over is made on the CPU plant by
  plant instead (`PlantCounts::made_on_cpu`), and its Foliage's kind takes pictures only from there. Each is drawn as the faces of its box
  that look at the eye (18 vertices, three hidden), and the fragment walks the grid by blocks, then cubes, from
  where the ray enters the box, leant by the wind as the mesh is (`wholeOffset`, the ray unleant into the rest
  pose), and writes the depth of the cube it meets with conservative depth, so early depth testing still holds.
  The ray is the pixel's middle through the frame's matrices (`eyeRays`), never the box face as drawn, so the
  depth and opaque passes meet the same cube at every pixel; they read the base colour at its sharpest
  (`sampleSharpest`), as a pixel beside one that met nothing gives no gradient.
  The hit becomes a `VertexOut` for the depth pass's and the opaque pass's own surface functions (`depthSurface`,
  `shadeSurface`), so it is lit, tinted and faded as the mesh; its motion is from the last frame's model and
  lean. Shadows walk the same grid toward the sun into the cascades and, at rest, into the sun's virtual pages.
  Picture impostors take over only where a cube is smaller than a pixel (`cube × lod_scale`). The instances stay
  meshes to rays, so bounced light and reflections see the plant. `RenderStats::voxel_impostors` counts them.
- **Clips** (`box_model/clips.rs`) are the made path to animation, for what Mob Motion does not do. They are
  kept sparse, as they are made: keys only for bones that move, only at the moments that matter, each saying how
  far the bone is from rest. What plays clips wants every bone at every frame, so `prepared` bakes each one
  (`BoxModel::baked`) into the same `Clip` an imported model brings, and nothing above knows the difference: an
  Animator plays one by name, and a build cooks the baked frames. Keys name their bone, not its place, so
  hanging a bone elsewhere keeps them. The Model window keys them on a timeline (`model_timeline`) with the
  model drawn posed on the CPU (`clip_matrices`, `mesh_posed`), as its Motion mode draws it.

## Particles *(the stateless and simulated paths, particle graphs, depth, ground and ray collision, forces, effects, lit smoke, lights, trails, meshes and half-size drawing implemented; the rest planned)*

A Particle System runs one of three ways, whichever its settings need. The engine chooses, the Inspector says
which and why, and all three are drawn by the same code, so an effect looks the same as it moves from one to the
next.

1. **Stateless** *(implemented)*. While where a particle is depends on nothing but its age, every particle is
   worked out where it is drawn (`shaders/particles.slang`) from its system's settings, its slot and the system's
   time. Nothing is kept between frames and every machine draws the same particles.
2. **Simulated** *(implemented)*. Once a setting needs more (the wind, turbulence, particles left behind in the
   world, collision, forces; later trails), the system's particles are kept on the GPU and stepped each frame
   by one compute pass for every system and every view (`voxear_render::particle_sim`,
   `shaders/particle_sim.slang`). The modules are fixed, so there is no shader to compile for an effect.
3. **With a particle graph** *(implemented)*. A system can pick a VoxShade particle graph, which has its say
   where the settings leave off: its Update in the step, after the settings' forces and before drag and
   collision, its Look where the particle is drawn, after the settings' colour and size. The project's particle
   graphs are compiled into the step and the drawing once, as its material shaders are into the material
   passes, and a system calls its own by number, so there is still one pass for every system. A graph with an
   Update has its system simulated; one with only a Look leaves it on the first path.

**The simulated path.** Every simulated system shares one pool of particles, 36 bytes each (position, velocity,
age, life and a seed; size, colour and spin are worked out from the seed and age where it is drawn, as on the
stateless path). A system has a run of the pool to itself, as many particles as it can have out at once, and fills
it in a ring: each new particle takes the place of its oldest, which has died by then. Chose this over lists of
alive and dead particles: nothing is counted, appended or sorted on the GPU, no count comes back to the CPU for
drawing, and a system's particles are drawn in the order they were sent out, the same every frame, so blended
particles do not flicker. Lists come with what needs them (particles sent out on the GPU by other particles, and
sorting).

- The pool is handed out in chunks of 256 particles (`particle_sim::Spans`, first fit, runs joined when given
  back). The pass steps a list of chunks, each naming its system, so only systems with particles out cost
  anything: one whose last particle has died is neither stepped nor drawn until it plays again.
- The CPU's part each frame is small and per system: how many particles it sends out and how old they already
  are (`particle_sim::sent`). A new particle starts where its age alone has it, by the stateless path's own
  formula, and is stepped from there. So a stream is spread evenly through the frame it was sent out in, along
  the way its Obj moved, and a system first seen with its stream already running starts full rather than empty.
- The pool starts at 16,384 particles and doubles as systems need room, up to the project's budget
  (`ParticleBudget`, `[quality] particles` in `voxear.toml`, a million by default). A system there is no room
  for is left out and counted.
- Forces in the step: gravity and drag; the wind, toward whose speed a particle is pulled, read from the same
  gusts plants lean by (`windPush` in `shaders/wind.slang`); and turbulence, the curl of three smooth noises
  read from one hash of each lattice cell, which stirs particles without gathering or thinning them.
- A system simulates in its Obj's space or in the world. The world's particles are moved with the floating
  origin at their system's next step.
- The main view records the step among its own passes, once its depth is drawn and before the particles are,
  with its frame and buffers; the other views draw what it stepped. Chose that over a step before every view:
  colliding particles read this frame's depth with this frame's camera, nothing kept or reprojected, and the
  step can read whatever else the view has (its pushers now; its lights and its traced scene later). A frame
  that does not draw the main view steps nothing.
- **Depth collision** *(implemented)*: a particle within its own radius of the surface under it, by the view's
  depth, is put back on the plane through that surface and reflected off it, keeping its Bounce into it and
  losing its Friction along it. The surface's facing is the cross of the steps to the pixel beside it and the
  one above or below, whichever of each pair is nearer, so an edge does not tilt it. A particle far behind the
  surface is behind a wall, not in it, and is left alone; what is out of view or hidden stops nothing.
- **Ground collision** *(implemented)*: the ground and the colliders on it, in view or not
  (`voxear_render::particle_ground`). Three sources, each the deepest it has come into winning: heightmap Terrains,
  read in the step from the heights the view already draws (`terrainHeight`), facing as their slopes say; the
  blocks of the first world of cubes round the camera, 64 a side, a bit a block, read on the CPU from its chunks and
  sent up again only when the camera has gone eight blocks from their middle or a chunk they came from has changed
  (compared by its `Arc`), a particle crossing a block's face along each way it is going put back before it; and
  up to 64 Box, Sphere and Capsule colliders, which the engine lists each frame as a resource of the world
  (`ParticleColliders`, `voxear_engine::particles::list_colliders`), the nearest the reach of any system that meets
  the ground first, as the renderer knows nothing of physics. Chose the ground's own data over physics queries: the
  GPU already has the terrain's heights, a block is a bit, and an analytic shape is a few instructions, where Jolt
  is on the CPU and the particles are not. A mesh's collider is not among them; rays meet meshes. A particle well
  inside any of them, by more than it moves in a step, is in a cave or behind a wall and is left alone.
- **Ray collision** *(implemented)*: the scene's triangles, by the GI's own tracing (`shaders/particle_rays.slang`,
  included in `ddgi.slang` so it is built for the GPU's ray queries and in software, as the sound rays are). The
  step moves a particle of such a system as any, then writes where it set out from into a list of at most 65,536
  a frame among every system (`PARTICLE_RAYS`, counted in the third counter), and a second dispatch in the same
  pass traces each from there to where the step left it, and on by its radius: one that met a triangle is put back
  on its near side and sent off it, its hit told as a depth strike is. The view traces its scene for it if nothing
  else did that frame (`traced_by`). Chose a pass of its own over tracing in the step: the step is compiled with
  the project's particle graphs, and tracing in it would mean a hardware and a software build of each.
- **Forces** *(implemented)*: up to 16 a frame, in the step's own header: the world's Force Fields
  (`voxear_render::forces`), each an acceleration at its middle falling to nothing at its radius, toward it,
  away from it, round its axis (with half as much inward, so particles circle rather than fly off) or along
  it; blasts, which are Repel fields lasting 0.3 s and strong enough to reach their speed in it, kept in a
  resource of the world that whoever set them off prunes; and the view's pushers, the ones that part plants.
- Alive particles are counted on the GPU, a subgroup at a time, into the GPU's own memory and copied out for
  the stats: adding to host-visible memory cost nine times the whole step.
- On an RTX 3070, 1,048,576 particles blown and stirred are stepped in 0.19 ms and drawn as 2 cm sparks in
  0.9 ms.

**Particle graphs** *(implemented)*. Chose graphs that add to the fixed modules over graphs that replace them:
the settings stay the easy way in and still do the sending out, the shape, gravity, wind, collision and
trails; a graph is the full way, for what they cannot say. Chose one program a frame over a program per
effect: the project's graphs go into `project_particle_graphs.slang`, a switch on the system's graph number
(`GpuParticleSystem::graph`, 0 for none), compiled into the `particles` and `particle_sim` modules with the
project's custom shaders, so stepping and drawing stay one dispatch and one pipeline for every system, and a
system without a graph pays one branch on a number the same for its whole chunk. The registry keeps particle
graphs apart from shaders and numbers them by path (`shaders::ParticleGraph`); the engine hands the numbers to
the renderer as the `ParticleGraphs` resource, which also says which graphs have an Update or a Spawn, so a system knows
whether to keep its particles (`ParticleSystem::simulated_by`). A graph's Update reads the particle in the
world, whatever its system's space, and its Seed is made from the same number in the step and in drawing, so
the two stages see one particle. A particle graph's first eight properties that are not pictures are read from
the system (`input.values[n]`, `GpuParticleSystem::graph_values`), each the system's own
(`ParticleSystem::graph_values`, kept by the property's number in the graph so a rename keeps it) or the graph's
default, which the engine hands over with the graph's number (`ParticleGraphInfo::values`); any after them are
folded in as constants. Chose a fixed eight float4s on each system over a buffer of the graph's own: the system's
record is read anyway, a graph rarely has more, and a system's values copy with it as plain data. A **Spawn
Output** is a third stage, `particleSpawn`, which the step calls for each particle born, after the shape and speed
place it and before it is flown to its age, in the world; a graph with one has its system simulated, as with an
Update. Its picture properties name their pictures in
the graph; the engine loads them with the system's own pictures, and the system hands its graph up to three by
their textures in the room left beside its graph's number, which `particleGraphPicture` reads at full size, as
the step and the vertices have no pixels to choose a smaller one by.

**Pictures on wires.** A picture is not a value the compiler's steps carry: a wire carrying one is followed back
when a Sample is lowered, through the sub-graphs it is handed into, to the property it starts at
(`ir::Picture`), so a sample inside a sub-graph is the shader's own sample of its own property, merged with any
other read of the same picture at the same place. A sub-graph compiled on its own to be shown reads its picture
inputs by name. On an RTX 3070, 300,000 particles stepped and
drawn take 0.85 ms a frame with the starter's graph, against 0.77 ms without.

**Effects** *(implemented)*. An effect is a list of emitters, each a name and a Particle System's settings, and a
Particle System's Effect plays one in place of its own (`voxear_render::effects`). To the renderer and the
simulation each emitter is a system of its own, keyed by its Obj and its place in the effect, in the effect's
order, started its Delay after its Obj's playback; nothing else knows effects exist. Chose that over a new
component or an Obj an emitter: one Obj plays an explosion's six emitters with no entities made or destroyed,
and everything a system can do an emitter can. An effect is named as a material names its shader, `builtin:fire`
or an asset's GUID (`EffectRef`), and so is a texture (`ParticleTexture`): both are plain values in the
component, so scenes, prefabs, undo and copy and paste carry them as they carry a number. The renderer cannot
read assets, so the engine lists what the world's systems name each frame, effects read and pictures loaded,
as two resources of the world (`particles::resolve`, `ParticleEffects`, `ParticlePictures`); `Content` keeps each
once read, so that is a few lookups a system. The starters are made in code from the built-in textures, which
are made on the CPU when the renderer starts: white shapes in alpha, most of them four to a picture so particles
differ, their outermost pixels clear so one never shows in the next.

**Editing an effect** *(implemented)*. A `.particles` file opens as a scene opens, through the same door a prefab
uses (`Levels::open_scene`): read as an effect, it is handed on as a scene of an Obj an emitter
(`particles::effect_scene`), and on Save the scene's Objs go back as an effect, each one's Particle System an
emitter in the Hierarchy's order (`scene_effect`). Chose that over a panel with an emitter list and a module
stack of its own: the Hierarchy, the Inspector with its curves and gradients, undo, copy and paste and the Scene
view already edit Particle Systems, and an effect is nothing but Particle Systems. What an effect cannot keep,
where an emitter's Obj stands and its other components, is dropped when it is saved.

**Playback.** Particles run on a time of their own, the engine's unless something holds it back
(`voxear_engine::particles::ParticleClock`, published to the renderer as `ParticleTime`): every playback is in it,
and the renderer draws and steps particles by it, taking the step's length from how far it moved. The editor's
strip over the Scene view sets how fast it runs (`ParticlePreview`: paused, or a share of full speed) and restarts
the systems being watched; scrubbing pauses it and starts them as long ago as the scrubber says, which the
simulation answers as it answers any system first seen running, each particle where its age has it.

**Lit from six sides** *(implemented)*. A lit particle with two maps is not lit all over alike but as a puff of
smoke is. Where its quad is placed, the light reaching it is gathered from six sides of it, its picture's right,
left, top and bottom as it is turned, its front and its back: the sky's and GI's from all alike, the sun's through
its shadow and each of its cluster's lamps on the sides that face them (`particleLightSix`). Each pixel then takes
its share of each from the maps: the first map's red, green and blue are how bright it is lit from the right, from
above and from behind, the second's from the left, from below and from in front. That is two texture reads a
pixel and no light worked out there, so smoke that fills the screen costs what unlit smoke does. The built-in
Puff's maps are made with it, as a ball of smoke: a side lights the half that faces it and the folds that catch
it, less the further the light has come through the ball, and light from behind comes through where it is thin.
A puff has no shadow from the puffs beside it, drawn or put into the fog volume: the volume is lit through the scene's
shadows, not its own thickness.

**Six-way lighting, flipbooks and fire** *(implemented)*. The light from each side is worked out at each corner of
the quad and blended across it, not once at its middle: a corner's own sun shadow and cluster (its pixel held on
the screen), so a lamp beside a puff ten metres across lights its near half more, for no more work than before,
as every corner ran the same sum. **Six-Way Lighting** (`ParticleSystem::six_way`) turns the maps off, lit as a
ball, to compare. The second map's alpha is a temperature: with **Emission** above 0 (`PARTICLES_HEAT`) each
pixel adds its **Emission Ramp** at that temperature times the Emission, read from the system in the fragment
shader by `push.source` (`particleHeat`); an empty ramp is `six_way::fire_ramp`, filled in on the CPU so the shader
has one path. The glow goes past the particle's colour, which tints only the light it takes, and is dimmed by the
air as the rest is; it lights nothing round it, which is what a system's Light is for.

The format is the one smoke tools write for six-way lighting, so baked flipbooks import as they are: the first
picture right, top, back and opacity, the second left, bottom, front and temperature, the light values sRGB as
every particle picture is read, the temperature linear in alpha. Chose sRGB over linear for the light values: the
engine reads every particle picture as sRGB already, and 8 bits spent on how the eye sees keep the steps out of
dark folds.

The flipbooks are baked by the engine (`six_way::SixWayBake`), from a small simulation rather than a fluid solver:
balls of gas set out from a point (an explosion, a puff) or a bed (fire), flung out against drag, rising, swelling
and cooling, each with a heat that falls off by its own rate. A frame lays the balls into a grid, reads each cell
through a swirl of noise and eats into the edges with smaller noise, so one ball's falloff turns into rolling,
folded billows; the hotter the middle of a ball, the hotter the cell. An explosion is nearly full size in its first
few frames, and does not dim evenly: a cell burns bright or not at all, by broad and fine noise against a
threshold that rises, so soot opens in the fire as holes, then leaves curls and at last cracks between black
billows. That contrast is what makes it read as an explosion; a heat that fell off smoothly read as an orange
cloud. Each of the six lights is then swept along
its axis through the grid, the light left at each cell with a softer share kept for light scattered round, and
each pixel marched front to back through it, adding each light as the smoke takes it, weighted forward from
behind, and the temperature seen. Fire is not made of balls: rolling billows read as glowing smoke, so a frame of
fire is a column of flame from a bed, narrowing to its tip, its sides pushed about by noise flowing up, more the
higher, and torn by noise drawn out upward, deeper the higher, so the base burns whole and the top licks apart
in tongues; it is hottest low in its heart, and only gas hot enough to glow shows. It loops by reading its noise
a loop apart and blending the two. Flames are drawn **Upright** (`PARTICLES_UPRIGHT`: no turn of their own at the
start, as every other flat particle has), added to what is behind and black but for their glow. Chose this over baking the volumetric smoke: the smoke's grid is a cloud that spreads to fill a room,
with no fireball or billows, and a bake needs no GPU, so it runs in a test, a build or a thread. The renderer
bakes its three built-in flipbooks (Fireball, 8 by 8 frames of 128 pixels on a 72-cell grid; Billow and Blaze, of
64 pixels on a 48-cell grid) on a
thread as it starts and uploads them when done (`Assets::take_flipbooks`); a frame that draws one before then
waits for the bake once rather than drawing it plain. `particles.bake_flipbook` bakes a project's own, 128
pixels a frame on a 96-cell grid unless told, and writes the two pictures.

What it costs, on an RTX 3070 at 1280 by 720, the least of 60 frames of the half-size particle pass: about 1,200
Billow particles two to three metres across over the middle of the screen took 0.30 ms lit as a ball, 0.55 ms
lit from six sides and 0.63 ms glowing too; the sample's Six-Way Lighting level, 0.034 ms. The lights' sums are
per corner, as a ball's were, so the extra is all in the pixels: the second map's read and, played through, both
maps' reads of the next frame, and the weighted sum. A bake of a built-in flipbook takes 0.6 to 1.4 s on four
threads in a development build, behind the first frames.

**Flipbooks moved by motion vectors** *(implemented)*. A particle playing through its pictures fades each into the
next; with **Motion Vectors** on it also moves each picture's pixels along their way as it fades, so eight by eight
frames play as smoothly as many more. A motion map is laid out as its flipbook is, a picture for each, red how far
a pixel moves across before the next picture and green how far down, as a share of the picture, 128 none and the
ends a quarter of it each way (`flipbook_motion`), in linear values. Between picture A and B, a fraction `t` of the
way, the pixel shader reads A's map once where it draws and samples A that far back along it and B the rest of
the way on (`uv - m·t` and `uv + m·(1 - t)`), each kept inside its picture, so the two meet where the shape is
rather than showing it twice half faded; the light maps of a six-way flipbook move with it. **Motion Strength**
scales the vectors. The built-in flipbooks' maps are worked out on the bake thread after their pictures;
a project's picture has one worked out from its pictures the first time a system plays it so
(`Content::particle_motion`), or takes a **Motion Map** of its own. Working one out: each picture is made at most
32 pixels a side, each pixel's 5×5 patch looked for within 4 pixels in the next picture (least summed
difference of opacity, lighter for brighter), the best place refined to a share of a pixel by a parabola through
its neighbours, and the moves averaged with their neighbours twice; a patch with nothing in it stays put. Chose
working them out on the CPU at load over asking for maps: a picture with no map of its own plays smoothly with
one tick, the work is done once (68 ms for 8 by 8 pictures of 64 pixels in a release build, on the bake thread for
the built-in ones and as a project's picture loads), and a map of one's own still wins. The last picture
has no next and stays still.

**Lights from effects** *(implemented)*. An emitter's Light is a point light at its Obj, worked out on the CPU
from when it started (`particles::lights`): steady with a flicker while a stream runs, full as a burst goes off
and fading with the square of how far through its particles' lives it is. They join the frame's lamps before
clustering, the 16 nearest the camera, with no shadows.

**Trails** *(implemented)*. Two kinds, because they want different things kept. A **tail** behind each particle
needs where that particle has been, which nothing else keeps: the step writes it, 15 points a particle, after the
system's particles in its own run of the pool, three points to a particle's 36 bytes, so the budget, the pool's
growth and the origin's shifts cover them with no second pool. Chose points kept by time over points kept by
frame: the CPU gives each system a tick, the particles' time over the tail's time divided among the points, and
says how many ticks went by since the last step; the step writes a point for each, where the particle was when
it came, between where the step found it and where it left it. So a tail is as long in seconds as it is set to
at any frame rate, and paused particles keep theirs. The points are a ring by tick, the newest taking the
oldest's place; the drawing reads them back from the tick, starts at the particle itself and slides the last
point toward the one after it as the tick goes by, so neither end jumps. A new particle's points are all where
it starts. A **ribbon** needs nothing kept: a system's particles are already in the pool in the order they were
sent out, so it is a strip from each to the next, and on to the Obj while it is sending them. Both are drawn by
the particles' own pixel shader as strips turned to the camera along their length, each corner coloured and lit
as its particle is; how much shows is the one thing that varies along a piece, so it alone is interpolated. A
strip thinner on screen than a couple of pixels is drawn that wide and as much fainter, since a line thinner
than that breaks into dots as it moves. A ribbon may lay its system's texture along it (`RibbonPicture`, flags
`PARTICLES_RIBBON_STRETCH` and `_TILE`): each corner then carries how far along it is, in pictures, in its
quad's `corner.y`, interpolated, and `along` tells the pixel shader to read the picture's left to right along
that, wrapped, and its top to bottom across. **Stretch** counts a point's age through its life, so the picture
runs once from the Obj to the oldest end and rides with the particles; **Tile** lays a whole picture over each
piece, from each particle to the next, its own quad, so no picture wraps round inside one: a running count
wrapped in the pixel shader seamed where it wrapped, the picture's smallest level read across the jump.

**Mesh particles** *(implemented)*. A system with a Mesh draws an instance a particle, the vertex shader reading
the particle as the flat ones do (`particleNow`, from the pool or from its age), scaling the mesh so its bounding
sphere is the particle's size across and turning it about an axis of the particle's own. They are drawn in a pass
of their own before the flat particles, forward, lit a pixel at a time as a surface is with the mesh's own
material under the system's colour, and into the depth: so they hide one another whatever order they are drawn
in, flat particles fade before them, and one fading out thins by a dither rather than blending. Chose that over
putting them among the scene's instances: those are listed on the CPU and culled by the GPU, and a simulated
particle's place is only on the GPU. What that costs them is what the opaque passes give: they take no ambient
occlusion, and their shadows are drawn apart (below). Their motion they write themselves, into the scene's velocity beside their
colour, each corner against where it was a frame ago by its particle's speed and turn, so anti-aliasing and
motion blur follow them. A simulated one's turn is kept, not worked out from its age: in the low half of the
particle's number, the high half left to pick its random numbers, and added to each step as fast as the particle
is going, so rubble that has landed lies still rather than spinning where it lies. A mesh is named as a texture is,
built in or a model's GUID (`ParticleMesh`), and the engine lists the models' meshes and materials for the
renderer with the pictures (`ParticleMeshes`).

**Mesh particles' LODs and shadows** *(implemented)*. A system drawn as a mesh draws the coarsest of the mesh's
LODs that strays no more than a pixel from it, times its **Mesh LOD Bias**, at its distance: each LOD's error in
mesh space, scaled as the vertex shader sizes the mesh to the particle's largest size, over the distance, times
the pixels a metre spans a metre from the camera (`MeshDraw::lod`). One LOD for a whole system, picked on the CPU
as the systems are gathered: a system's particles lie close together, and one draw a system stays one draw.
With **Cast Shadows** (on unless turned off) its particles cast the sun's shadow: a depth-only pipeline
(`particleMeshShadowVertex`, placing each corner as the drawn one does through `meshParticleTurn`) draws them into
each cascade, or, with virtual shadow maps, over the copies of the pages they stand in, as whatever moves is: each
casting system's Obj and how far its particles reach is a moving sphere for the pages (`particles::shadow_spheres`)
and its particles are drawn in the moving pages' pass (`particles::draw_shadows`). Chose the moving pages over
the kept ones: particles move every frame, and a kept page would hold where they were. They cast in the sun's
shadows only, not lamps'.

**Flat particles' shadows** *(implemented)*. A flat system with a **Shadow Density** above 0 (Distortion aside)
casts too, through the same casters, spheres and passes: `particleShadowVertex` turns each quad square to the sun,
as big and as turned as it is drawn, and `particleShadowFragment` keeps or drops each texel by a 4×4 dither
against how much the particle covers there (its picture's alpha, or the soft round shape) times its colour's alpha
and the density. Depth holds no share of light, so the dither stands for one: the shadow filter softens it, and its
pattern moved by each particle's number and the frame lets puffs over each other add up and TAA even it into a
shade. Chose this over a separate map of light let through: no new image per cascade and page, and the lighting
reads shadows as it did. Thin smoke a single puff deep casts a lighter, grainier shade than a lit volume would.

**Half size** *(implemented)*. Thick smoke costs by the pixel: dozens of puffs each covering a good part of the
screen. A system of soft flat particles whose widest is more than 0.06 of its distance from the camera is drawn
into a target half the size each way (`Drawn::half`, decided where the frame's systems are gathered), with the
same shaders: each of its pixels tests itself against the scene's depth at the middle of the four pixels it
stands for. A pass then lays the target over the scene, each pixel from the four half-size ones round it,
weighted most to those that tested against a depth like its own, so smoke behind a post neither bleeds over it
nor leaves a rim. One composite means the frame's flat particles are drawn in three goes rather than one: the
systems further off than every half-size one first, at full size, so the smoke covers them; the half-size ones;
then the rest over them. A spark deep in near smoke therefore shows through it, which is the price. Chose a
rule over a setting: soft particles that size show no difference, and a hard-edged one (Softness 0) is never
halved. `ParticleHalfSize(false)` as a resource of the world turns it off, for comparing.

**Sorting** *(implemented)*. Alpha particles cover what is drawn before them, so a system's are drawn the farthest
first; added light and distortion add up the same in any order, meshes hide one another by depth and a ribbon is
one strip, so those are not sorted (`particles::sorts`). Where the frame's systems are gathered, up to 32 of them,
the nearest first, each of no more than 2,048 particles, get a run of the view's order list and the flag
`PARTICLES_SORTED`; its start rides in the system's `sortFirst`. A compute pass (`particles.slang`'s `sortMain`),
after the step and before drawing, gives each one workgroup: every place's distance along the view beside it in
the workgroup's memory, a bitonic sort, and the places written out in order. The vertex shader reads a particle's
place through the list. Chose one workgroup a system over sorting the whole frame's particles together: systems
are already drawn the farthest first, a sort the size of one system fits in a workgroup's memory with no passes
between, and what costs is only what needs it. Particles of two systems that overlap still draw a system at a
time. `ParticleSorting(false)` turns it off, for comparing.

**Blending in any order** *(implemented)*. Sorting is right within a system of up to 2,048 particles, but not
across systems that overlap, nor for bigger ones. A flat Alpha system with **Any Order** is neither sorted nor
halved: after the half-size particles and before the rest, its particles are drawn into two targets of their own,
with the same vertex shaders and `particleAnyOrderFragment`. The first (RGBA32F, so many bright puffs cannot
overflow it) adds up each one's premultiplied colour and alpha times a weight; the second (R16F, cleared to 1)
is multiplied by one less each alpha, the light let through. `Blend::WeightedSum` sets the two attachments'
blending. A pass then lays them over the scene: the weighted colour, sum over its alpha, as much as all but the
light let through. The weight falls with the fourth power of the view's depth over 50 m, within 0.01 to 3,000, so
a near puff counts for more than many far ones. Chose the weighted sum over per-pixel lists or depth peeling: one
pass and fixed memory, and for soft smoke the softer look where a near puff stands over a far one hardly shows.
Puffs metres apart in a crowd show that softening most. `ParticleAnyOrder(true)` puts every Alpha system in any
order, `false` none, for comparing.

**Fast particles and TAA** *(implemented)*. Flat particles write no motion and no depth, so TAA reprojects the
history behind a spark from where the scene was, without it: a fast spark fades to a faint dot, or with the camera
moving leaves a smear along its way. After the step, when TAA is on, a compute pass (`particles.slang`'s `motionMain`,
`particles::record_motion`) gives each particle of the flat systems drawn over the scene a thread, which works out
how many pixels it moved on screen since last frame (where it is now, through this frame's camera, against where
its speed puts it a frame back, through last frame's) and marks the 16×16 tiles along its way and round its edge,
at least one, in `particleMotion` with how fast, the most of any (`InterlockedMax`, read first, as most tiles are
marked already): nothing under 1.5 pixels, in full from 8. TAA reads its pixel's tile and keeps as little as 15% of
the history it would there, clipped nearer its neighbours' colour. Chose tiles in a buffer over a second colour attachment in the particle passes: the particles' blending, the
half-size pass and every pipeline stay as they are, a pass over the particles costs what one thread each does,
and a tile a little wider than the spark is what the fault covers anyway. Mesh particles write their own motion,
distortion is drawn apart and fog particles are not drawn, so none of those are marked. FSR builds its own
reactive mask and is left alone. `ParticleMotionHints(false)` turns it off, for comparing.

**Particles in the fog volume** *(implemented)*. A flat Alpha system with `fog_volume` set is not drawn: its
particles thicken the fog volume where it is drawn as one, so the sun's shadows cut shafts through them and lamps
glow in them, as through the fog itself. A compute pass, "Particles into the fog" (`particles.slang`'s `fogMain`),
runs before the fog volume is worked out: it empties the view's `particleFog` words, four a froxel, then gives
each particle a workgroup that adds into the froxels its ball covers how thick it makes each one, softly to its
edge, and its colour times that, as whole numbers 4,096 times the value so they add with atomics. The fog
volume's scattering pass (`volumeScatterFragment`) reads them where `textures.y` says there were any, adds the
thickness to the fog's and lights the mixed colour as it lights the fog. It reads the pool as last frame's step
left it, as the step comes later in the frame. Where the fog is not drawn as a volume the particles draw as
pictures. Chose adding into the volume over drawing each puff with the volume's light: puffs then take the
scene's shadows and lamps froxel by froxel, mix in any order with no sort, hide what lies behind them as the fog
does, and cost by how many froxels they cover, not by the pixels they fill.

**Played at a place** *(implemented)*. A game's effects mostly happen where something lands or fires, so
`Particles.Play(effect, position)` asks for no Obj beforehand. The engine makes one
(`voxear_engine::particles::play`): a Particle System that plays the effect, started now, marked `PlayedEffect`,
under a parent when it is to follow one. Each tick the marked ones that are over are despawned: an effect that
ends, once as long has gone by as its last emitter's delay, round and longest life; one that loops, once it is
stopped and its longest lived has died; one whose asset cannot be read, after ten seconds. Chose an Obj a play
over a pool of emitters the renderer keeps apart: everything already works on it, the Hierarchy shows it while it
lasts, a script can stop or move it, and a play costs one spawn. What a play returns is that Obj's Particle
System, not a handle of another kind. An emitter's seed is its own mixed with the seed of the system that plays
its effect (`particles::seed_of`), and `play` gives each play the next of a run of seeds unless told one; so plays
differ, and the same seed gives the same particles on every machine. Scripts reach `play` and a system's Effect
through the text call components share (`ComponentKind::Particles`), the play as four lines: effect, place,
rotation, seed.

**Hits** *(implemented)*. Gameplay hears of strikes, it does not decide by them. A system with Hit Events has its
flag (`PARTICLES_HITS`) in the step, which, where a particle strikes the depth, adds to a second counter and
writes the strike (where, which of the frame's stepped systems, the surface's facing, the speed into it) to a
GPU-only list of 512. When any stepped system reports hits, the list is copied out with the counters to the frame
slot's host-visible copy, with the slot remembering which Obj and emitter each stepped system was; when the slot
comes round, its strikes are read and kept until the engine takes them. So a hit arrives as many frames late as
there are frames in flight, and costs nothing when no system asks. The engine hands them to scripts through a
managed callback of their own, as physics contacts are, before LateUpdate: `OnParticleHit` on the behaviours of
the system's Obj, then `Particles.Hit`. A strike knows where, not what: the depth has no Objs in it.

**Smoke in the wind and round changing walls** *(implemented)*. A smoke's cells are filled once, on the CPU,
nearest first round walls (`voxear_engine::smoke`), and the shader draws them from the grid's corner,
`GpuSmoke.origin`. Wind costs nothing on the GPU: the corner moves by `SmokeFill::drift`, the level's air
(`wind::level_air`) times the smoke's Wind, so the whole cloud slides, swirls and all. Sliding alone would carry it
through a wall, so in play each smoke keeps a `SmokeWatch`: once it has been carried half a cell it fills again,
started from the filled cell nearest where the wind took it, never from past a wall, and the drift that was not
made good in whole cells carries over, at most half a cell. Where the fill could not follow, as against a wall, the
drift stops being drawn (held) and it fills again less often, once a second. The watch also holds the cells at the
cloud's edge and the walls that stopped it, and 192 of them a tick, across all smokes, are tested against the
colliders again; one that changed, as a door opening, fills it again. As it fills, a step along the wind costs less
(`Filling::lean`), so it leans downwind. Chose filling again over moving the smoke through the grid each frame: a
fill is the one place walls are known, it costs at most a few milliseconds and is spread over frames, and between
fills sliding is free. A cloud that has filled again jumps by whatever the new fill differs, which its soft edges
and swirls hide.

**Sub-emitters** *(implemented)*. An emitter of an effect may name another of the same effect (`SubEmitter`: an
event, the emitter by its place, a count, how much speed it inherits). `effects::emitters` gives every emitter with
`fed` set to the room `fed_rooms` works out for one that another feeds: as many as its feeders have out (their own
room, or theirs when fed in turn) times the count, twice for Hit, times how much longer it lives. A fed emitter
sends out nothing of its own and is stepped while a feeder has particles out. The step writes a `ParticleSpawn` (a
place, the fed system among the frame's, a speed, a count) when a particle is born, dies (alive before the step and
not after) or strikes something, by the depth, the ground or the rays' pass; at most `PARTICLE_SPAWNS` (4,096) a
frame in `particleCounters[3]`. A pass after the step and the rays (`particle_sim.slang`'s `spawnMain`) sends each
out: it takes as many places from the fed system's head on the GPU (`ParticleSim::heads`, by its room's first
chunk, so needs no slot of its own) and writes new particles from the fed system's shape and speed round the
place. Chose heads on the GPU over counting on the CPU: the CPU never knows how many were sent, and the ring needs
no more than where the next goes. An effect open on its own is a scene of Objs, so the editor lists them in the
file's order (`ParticleEffectOpen`), and their sub-emitters feed one another by those places as they do once
played.

**Values an effect shows** *(implemented)*. Each emitter has a set of `EffectValue`s it shows (`ShownValues`,
written as a list of names), and a Particle System that plays an effect keeps at most eight `EffectSetting`s of
an emitter, a value and what to (`EffectValues`, in place so the system stays a plain value). `effects::emitters`
writes them over the emitters' own; one set back to the effect's own is dropped, so it follows the effect again.
Scripts reach them by number (`EFFECT_VALUE` plus sixteen an emitter plus the value), the Inspector by rows of
its own under each emitter's name (`particle_fx_props`).

**Particles sent out at a place** *(implemented)*. `particles::emit` (C# `ParticleSystem.Emit`, `vox` `particles.emit`)
lists a `ParticleEmit` (the system and emitter, how many, where in the world, a speed) in the `ParticleEmits`
resource, numbered by frame: the engine clears it as each frame starts, and the simulation takes a frame's list once,
however many views it draws. For each, it adds that many born slots after the system's own, and a place each to the
frame's list of `ParticlePlace`s (at most `MAX_PLACED`, 4,096); the step reads a born slot past
`emitCount - placeCount` from its place, as a new particle of age nothing from the shape round the place, plus the
place's speed. So the CPU still knows every particle it sends out and the ring needs nothing new. The room comes
from **Emit Room**, added to the system's capacity; `emit` gives one with none room for twice as many, at least 64.
Chose the CPU's ring over the spawn pass's GPU heads: the count is known here, the oldest particles are taken in
order, and a system already playing keeps its place in the pool. A play with values (`particles::play_with`, C#
`Particles.Play` with `ParticleSetting`s, `vox` `particles.play`) sets the player's `values` before its first frame.

**Curves from scripts.** C# has `Curve` and `Gradient` of its own, up to eight keys, joined in straight lines as
the engine's are. They cross as words through the text call components share, a key a line, a gradient's colours
in sRGB both ways, as colours do.

**Off screen, far off and the debugger** *(implemented)*. Each system says how far its particles may get from
its Obj (`ParticleSystem::reach`: its shape, the fastest speed over the longest life, a fall or rise under its
gravity, a margin for wind and turbulence, and its largest size). Where drawn, a Local system whose ball of that
reach is outside the view's planes, or any system past its **Max Distance** plus its reach, is left out of the
view's list (`particles::gather`). The simulation reads each view's planes from the frame before
(`View::prev_planes`): a simulated system that sleeps (`OffScreen`, Auto sleeping a looping one) and that no view
sees, or is past its Max Distance, is not stepped; its time stands still (`Kept::slept`, taken off its time since
it started), so its stream owes nothing for the time slept and it carries on from where it was. Chose standing
still over catching up: what a camera turns back to is as it left it, and waking costs nothing. World systems are
not told unseen by their Obj, as their particles stay where they were sent out. Past its **LOD Distance**, a
simulated system's rate and bursts are scaled by the square of its distance's share, no less than a quarter
(`ParticleSystem::lod_share`); one worked out from its age is not, as a changed rate moves every particle's birth.
The step counts each stepped system's particles alive, a wave's count added at once to the system's own counter
after the frame's total (`COUNTED_SYSTEMS`, 1,024, a chunk's particles being one system's), copied back with the
total; a system asleep keeps its last count. `ParticleSim::report` lists each simulated system, its room, alive,
state (`SystemState`) and distance, which the Profiler's side list shows with a bar of alive against room, and
`particles.report` gives to tools.

**Planned, in the order it is built.**

- **Physics.** Particles stay visual only: gameplay gets hit events a frame or two late for sounds and
  marks, effects start on every machine by RPC with a seed, and a server simulates none.
- **Drawing.** Lighting worked out once a particle rather than once a corner.
- **Scripts.** An event when an effect has finished.
- **Scaling.** Far systems stepping every other frame, the least significant thinned first when over budget,
  and GPU time for each effect in the debugger.
- **Later.** Shadows cast by particles, blending in any
  order through the fog volume, and a grid of air speed round the camera that gameplay pushes and particles,
  smoke and fog read.

## Water

The roadmap's Water section lists what the sea, Pools and Streams do. This is how lava is put together, as its parts
are split three ways and the reasons are not in the code.

### Lava *(implemented)*

Everything lava does is a function of place and time, with nothing kept between frames: the same lava on every machine,
no simulation to run, and nothing to save. `shaders/lava.slang` holds what Pools, Streams and terrain surfaces of lava
share (Planck's light, the plates, the skin, the bubbles); `lavaFragment` in `shaders/water.slang` is the surface.

- **In the surface's shader:** the crust and what shows between it. The plates are found once a pixel: the plate the
  pixel is on and the six round it (`lavaCrust`), their middles scattered on a lattice of three ways, so their edges
  meet three at a corner. From those seven middles the distance to the nearest edge anywhere near the pixel is plain
  arithmetic, with no further lookup, so a view going down into a gap is followed across the plates as they are
  (`lavaInto`): over the gap as far at a time as stays clear of its sides, then in short steps, then halved onto a
  plate's side. A gap is the same gap from whichever side it is seen, round a corner and where three gaps join; an
  earlier version followed only the nearest edge, which left flat patches at joins and gaps that ended at a line.
  The edges wander by three waves (`lavaWander`) worked out again at every step, so the view follows them too. Only
  the two broad bends of the plates are taken as straight along the view, from their slopes (`lavaNoiseSloped`), and
  a gap's width as what it is at the pixel, which is why width changes slowly from place to place. That gives crust
  that stands above the molten rock, hides it from a low view and shows its lit side, at the cost of a loop of
  arithmetic for the pixels in or beside a gap and nothing for those on a plate's top. The same lookup says where
  the molten rock is, so its skin (a finer scatter of cells) is worked out only there and the crust's ropes and lumps
  only on the crust. The crust's edge is softened to a pixel, and its drift is given as motion, so the edges settle
  from frame to frame.
- **Its cells' numbers:** hashed in whole numbers (`lavaCell`). A cell's numbers taken from a sine go by the last
  bits of the sum under the sine, and a GPU's compiler reckons that sum differently from one use to the next, so the
  corner two cells share got different numbers in each: the noise was broken along its lattice, which showed as
  plates cut off at straight lines and molten rock ending at a hard edge. Whole numbers come out the same wherever
  they are worked out, in the fragment shader and in the vertex shaders that place a bubble's dome and its spatter
  alike.
- **Its colour:** temperature through Planck's law, and the tonemapper does the rest, so what matters is how far
  apart the temperatures are. Red at 1300 K is some six times dimmer than at 1440 K and four times brighter than at
  1200 K. The skin is set near 1250 K, the rock in its torn seams between 1330 and 1400 K, the rock against the
  crust 175 K under that, so the bulk lands where the tonemapper keeps it saturated and only the seams, a burst and
  what it throws reach the pale end of its curve.
- **As geometry:** what has an outline, and what is broad. Molten rock heaves in swells a couple of metres across
  (`lavaHeave`), which the surface's points can follow: they are raised by it and the fragment adds the same
  height to what it shades. A Stream's strip is fine enough (16 quads across, four rows a point) for lava
  to stand as high as it is deep with rounded sides and ends. A bubble's dome is a small mesh of its own
  (`lavaDomeVertex`), since the surface's points are a quarter of a metre apart and would make a tent of it; it has
  the shape the surface's shader gives the lava there, so the same shader shades both and no seam shows. The lava's
  own surface is not raised at all: the ring a burst leaves is narrower than its points are apart, and is only
  shaded.
- **As particles:** what leaves the surface. The blobs a bursting bubble throws up are quads placed in the vertex
  shader along the arc each flies (`lavaSpatterVertex`), drawn in the water's pass with depth, so rock hides them and
  they hide the lava behind. Up to 144 a bubble, most of them a fine spray drawn out into streaks, some drops, a few
  clots; never drawn smaller than about a pixel, so a burst far off still shows. They are not Particle Systems, which are Objs: the bubbles are found where they are
  drawn, and the CPU never knows of them.

Bubbles rise one at a time in each square of a grid laid over the lava's plates, so they ride with a flow; a bubble
keeps to the middle of its square, so only the four squares nearest a place are looked in. Whether one rises is asked
of how long the lava at its middle had cooled when it began (`lavaCooledAt`), so it lasts its whole life.

Lava lights what is round it with rectangle lights the renderer adds of itself (`water_bodies::lava_lights`): one on a
lake, one along each stretch of a flow, as bright as about how much of it is molten. A terrain's lava surfaces light
alike (`water_bodies::terrain_lava_lights`): the ground round the camera in squares of 12 m out to 60 m, each looked
at in 36 samples of its shares, and over each square lava covers some of a light lying at the ground's height there,
in the middle of what it covers and as large, a third as bright as molten lava; these and the bodies' lights go in
one list, the nearest 16 kept. They cast no shadows, as a shadowed one takes six views of the local shadow atlas.
Blocks of lava light their worlds by block light instead, which floods out from them through the blocks.

What goes into lava splashes as into water (`voxear_engine::water::splash`), with blobs of molten rock: those are
Particle Systems, since the engine knows where the body went in.

### Streams *(implemented)*

A Stream's look is a function of how fast it runs at each place (`streamQuick`) and how far its rapids have it
towards white water (the foam its points carry downstream), so calm, fast and rapid water are one shader that
changes smoothly along it, with nothing for the user to place.

- **The surface** is the sea's finest cascades carried down it in two phases, scaled by its speed and squeezed along
  the current. Standing waves and churn are one function (`streamSwell`) that the strip's vertices are raised by
  and the fragment takes its slopes from, so white water has a shape and its shading agrees with it.
- **Rocks and shallows** are not captured or simulated. The fragment looks a few places upstream of itself on the
  water's surface and reads the picture's depth behind the water there (`streamWake`): something in front of the
  surface is standing in the water, and a bed just under it is a riffle. Straight upstream gives the trail of white
  below a rock; out along two lines a little over twenty degrees either side gives the arms of its V; just
  downstream gives the bow wave against it. It costs thirteen depth reads where the water runs fast and none where
  it is calm, works for whatever is drawn, moving or not, and sees nothing that is off screen or hidden. Where the
  sea's ripples are read is never squeezed along the current: dividing a place along the Stream by a number that
  changes with its speed bends them into rings. A capture from above, as the sea
  has of its floor, would see those, but the sea's is kept about the sea's own level and a Stream runs at any height.
- **The bed's dappled light** is laid over what shows through the water, where the sun reaches the bed: the opaque
  passes do not know a Stream is over them (they look only for the sea and Pools, as finding a Stream means walking
  its points), so the bed is lit as dry ground and the Stream adds the web.
- **Spray** is a particle system the renderer adds for each of the nearest Streams with rapids, its drops finding
  white water along the Stream's points in the vertex shader, as the sea's finds fresh foam.

### Trails *(implemented)*

What moves on water leaves a wake (`water_trails.rs`, `shaders/water_trails.slang`): ripples, a V of waves behind
what moves faster than they run, rings where something goes in or out, and foam.

- **A wave simulation, not shapes laid on the water.** A wake drawn as a shape (a V of quads behind each body, or
  rings placed where it went in) has to be told what to look like in every case and never meets what else is on the
  water. A height field that runs by the wave equation makes all of them from one rule: each step a body pushes the
  water out of where it now is and lets it back where it was, as much as it displaces, so moving it is a hollow ahead
  of a hump, going in a hollow that opens and coming out one that closes. What spreads from there is a ring from a
  still swimmer, a V behind a boat faster than the waves (its half angle the arcsine of the waves' speed over the
  boat's, so narrower the faster it goes, as wakes are past a certain speed), and the two wakes of two boats crossing
  each other. A body pressing the water down for as long as it moves, the first way tried, left a smooth trench behind
  it whose sides were too gentle to see beside the water's own ripples: displacement makes ridges. A swimmer's
  strokes, and anything fast's pitching, lift and drop what it displaces, which puts chevrons of waves inside its V. The
  equation is the simplest that runs: no dispersion, so a ring is one ring and a V has sharp arms, which reads well
  at the size of a voxel game's swimmers and boats. A dispersive kernel would give the true wake angle at any speed
  at the cost of a convolution a texel; not needed for the look.
- **Round the camera, scrolling with nothing moved.** Each view keeps a square of `TrailQuality` texels a side over
  `WaterTrails::area` metres, its texels holding the world's cells modulo its size as the track map's do, in two
  images it steps from one to the other: x the water's height, y how fast it rises, z its foam, w the foam's
  freshness. A first pass a frame clears what came into the square and carries the rest along the current; then a
  step or a few, each at most half a texel's crossing for the waves, so it stays steady. The waves die away over two
  seconds, and within an eighth of the square of its edges in a few frames, so what reaches the edge does not come
  back round from the far side. The shaders sample it with a repeating sampler, which the modulo layout makes exact.
- **Stirred by bodies the engine finds.** `voxear_engine::water_trails` notes each frame every Character
  Controller, every body with a Collider and every Obj with a Water Wake near the viewer whose height reaches across
  the water's surface, with the water's height and flow there; the renderer takes where each is when it draws, so a
  stir follows what is shown, and how fast it moved since its last frame. Only what moves against the water stirs it:
  where it was is taken where the water under it has flowed to since, so a swimmer carried down a river at its own
  speed leaves no wake. The share of a body that cuts the surface goes
  from 0 to 1 within a few centimetres of its ends, so going in and coming out stir the water as they cross it, with
  nothing to tell apart. A long body is a capsule along its longest side, so a hull makes a bow wave and a stern wave.
- **The current, by a grid the engine keeps.** Trails drift down rivers with the water, so a swimmer's rings go with
  it. The renderer cannot find a block's flow from a compute pass, and the shaders find a Stream's only by walking its
  points, so the engine works out the current (`water::current`: blocks' and Streams' water, never the sea's waves,
  which only carry it round and back) on a 16 cells a side grid round the viewer, a few cells a frame, the new ones
  first. Carried along by a spline over the sixteen texels round where it came from, not linearly, which would blur
  the ripples away over a few seconds of a river.
- **Read by every water.** `trailAt` gives slopes, which the sea's, Pools', Streams' and blocks' shaders add to their
  own before working out their normal, the share finer than a pixel as roughness, and foam, which each lays with its
  own foam (the sea's froth, a Stream's streaks, the blocks' lapping lines), so a trail's foam looks as that water's
  does. Blocky (by default on worlds of blocks) it reads the square in squares a quarter of a block across, each flat
  and a whole number of steps high, with a lit lip or a shadow where one stands over another, and lays foam square by
  square, from a hashed number each.
- **Not the same on every machine, and only drawn.** Nothing floats on trails, physics never sees them, and they are
  not sent over the network: each machine stirs its own from the bodies it shows.

## Terrain

Three kinds of terrain, each a component of its own under the Terrain module: **Terrain** (heights), **Block
World** (blocky voxels, from big blocks down to small coloured ones) and **Voxel Terrain** (smooth). They share generation (`.worldgen`), ground surfaces (materials laid by rules and paint) and plants where
those fit.

**Where the work runs.** Gameplay data is worked out on the CPU, the same on every machine: heights, voxels,
generation, collision, saves and the edits sent over the network. A dedicated server has no GPU, and physics reads
the same data the game shows. Drawing, culling, erosion simulation, grass and tracks run on the GPU.

**Heights.** `voxear_terrain` holds them in tiles of 256 quads, 257 heights a side, each sharing its edge with the
next, held as `Arc`s: a change makes new tiles and keeps the rest, and the renderer and physics see which changed by
pointer. Between heights the ground is two triangles a quad, split from a quad's low corner to its high one, as Jolt
splits height fields, so what is drawn, what collides and what a ray hits agree. A `.terrain` file says how large
and how fine the ground is; its heights are kept beside it in a `.heights` file (each tile's samples split into byte
planes, then LZ4), with its holes, a bit a sample, and its surfaces' shares, so a game reads them as made. A hole
cuts away every triangle with a corner on its sample, in drawing, in rays and in Jolt (whose no-collision height
cuts the same triangles).

**Layer stack.** A terrain is a stack of layers, each a *command* rather than a raster: base, import, stamp
(picture or mesh), noise, sculpt raster, spline (roads, rivers, trenches), terrace, smooth, erosion and generate,
each with a blend op (add, subtract, max, min, set, blend, multiply), opacity, a mask by height and slope, and
sizes in metres. Compositing runs on the CPU across worker threads, over the dirty tiles alone: each layer's
contribution is cached by a hash of what changes it, with checkpoints every few layers, so editing layer *k*
replays only *k* to *n*. Derived per tile: normals, slope, curvature, flow, lowest and highest heights for culling
and rays, and a basemap of average colour.
A mesh stamp reads the mesh's top as greys from above (`Greys::from_triangles`: each triangle rasterised at
256 pixels along the mesh's longer side, the highest kept), with a cover a pixel so that only the ground under the
mesh changes; the engine finds meshes as it finds pictures, by the reference the layer holds, and keeps their tops
until the model is imported again. A picture or mesh dropped on the editor's list of layers becomes a Stamp layer
sized from it; the Stamp brush lays the same into a Sculpt layer's raster once a click. The **ceiling**
(`heights::CEILING`, 15,625 m) is where a float stops holding heights in whole 1/1024 m steps, which runtime edits and
their saves rely on; layers may make ground past it, and the editor warns under the list when they do.

**Erosion.** A world generator's gullies, per point (stripes down the slope octave by octave, each following the
last), suit endless chunked worlds. The Erosion layer wears finished ground on the GPU once, in the editor
(`shaders/erosion.slang`): pipe-model water with sediment passed on with each pipe's share of the water (mass
kept), then slumping past an angle gathered from eight neighbours; read back and kept as the layer's raster, so
games read it as made. Its Uplift kind (`erosion::uplift`) is stream-power erosion on the CPU, on a grid of at most
512 a side: each step raises every cell by its first height above the sea, finds drainage again (`rivers::flow`'s
priority flood, then each cell out of a hollow draining to a lower neighbour picked by a hash weighted by slope,
since always the steepest lays rivers along the grid), and solves each cell towards its receiver implicitly from the
outlets up (`h = (h + F h_r) / (1 + F)`, `F` from the square root of the drained area, eased in over the Valley
size so hillsides are left to creep), then creeps soil a little. The result is scaled back to the heights it
spanned and settled past the slump angle. To come: flow, sediment and debris masks for texturing and scattering.

**Generation.** A `.worldgen` asset (`voxear_terrain::generate::WorldGen`) makes ground at any point from a seed.
It is a graph of nodes (`generate::Graph`): each makes a number at every place on the ground (a height, or a mask)
from its values and from what is wired into it, and one Output node takes the ground's height and its climate. The
generator itself holds the three values every node and every consumer reads: seed, scale and sea level. Kinds of
node live a file each under `generate/nodes/` and describe their ports and values, so the editor draws any of them
without knowing what it is; a graph can show any node's value as a row of the generator's own (its exposed
values), which is how a generator stays a preset and a few numbers for whoever never opens its graph. The Landmass
node is what a generator was before it was a graph, in one node (`generate::Landmass`): three fields read through
one warp (continents, ruggedness, and ridged noise from valleys to crests), shaped by four curves a designer
draws, smoothed through their keys (coast and inland over continents, relief over ruggedness, peaks over ridges:
height = coast + inland × relief × peaks), with crags, gullies and bumps, from presets. A file written before
graphs reads as that node wired to the Output and makes the same ground to the bit. A generator is compiled when
it is made (`generate::compile`): from the Output back along the wires, into steps that each fill one row of
numbers from earlier rows, two steps doing the same work made one, in an order the wires alone set. The steps run
over up to 512 places at a time (`generate::eval`), each place worked out by itself, so a tile asked for at once
gets the bits each point gets alone. Places are rows too, so a node that reads its input elsewhere compiles what is
behind it again at the rows it made. A generator is never changed, only replaced, and carries a hash of everything
that decides its ground: one saved with only a node moved keeps its place in `Content`, and nothing is made again.
Each step remembers the node it was compiled for (`Program::owners`, the first that asked for a step two share), and
the program its graph's fingerprint (`profile::fingerprint`: nodes' numbers and kinds and the wires, not values or
places). While `generate::profile` is on, `make` times each kernel run and adds it to the node on the thread, put
into a shared table at the end of each `run`; `profile::times` reads a graph's nodes, the slowest first. Off, a run
checks one flag. The Generator panel's Profile writes each node's time and share as its detail; `generator.profile`.
Only sums, products, divisions, square roots and `floor`, so the same seed makes the same bits on every machine.
The node library beside the Landmass: sources (Noise, Cells, Falloff, Constant), shape (Curve, Terrace, Clamp, Math,
Blend, Warp, Smooth), masks (height, slope, curvature, climate) and Gullies. A node that needs the ground round a
place (`nodes/around.rs`) makes rows of places a step off along x and z and asks for its input at them. A mask's angles are kept as rise over run
(`ValueKind::Angle`, which a row shows in degrees) and a feathered edge is the tangent of a sum or a difference of
angles, worked out from the two tangents, so slopes need no trigonometry either. The Gullies node and the Landmass
share one piece of maths (`landmass::Gullied`); the node's octaves follow a slope eased to nothing on the floors of
the octave before, where a landmass's turns about, which is what left steps along its gully floors, so a
landmass keeps its bits and a graph's gullies join without them. Chose reading the input again at moved rows over
giving nodes neighbours: a place still depends on its own inputs alone, any batch gets the same bits, and the
cost is plain to see, five reads behind a slope or gullies and nine behind a smooth. `generate::starters()` gives
five graphs built from the library under the presets' names (plains, hills, alpine, archipelago, canyons), each
with its height and a few values exposed, their ground pinned by hash; the landmass presets and files made from
them are untouched. The editor makes a new generator from the Rolling Hills starter, and a generator's Preset row
picks among whichever presets its shape is still one of: the starters for a starter's graph, a landmass's for a
single landmass, and none for a graph of its own.
The Output's **Volume** is the ground in three dimensions, for worlds of blocks: how many metres into the ground
each place in space is. It compiles into two programs (`compile::Voxels`). One runs once a column and makes what
the Volume's nodes read of the ground, a height or a mask, the same for every cell up the column; the other runs
once a cell, given its middle, its size and those rows carried up to it (`Compiler::column`). A Field is worked
out a cell at a time only where a node moved the cells it asks about. The Volume is compiled twice into the cells'
program, whole and as the ground under its caves, with what a Combine node subtracts left in: the second is what
far levels are made from, what tells open air from a cave's, and what layers are counted in. Volume nodes
(Solid, Noise 3D, Overhangs, Tunnels, Chambers, Combine) take their sizes in metres whatever the generator's scale.
`WorldGen::volume` hands this to whatever makes blocks: `carried` for columns, `densities` for cells; masks, which are slow to make, are made at every fourth column of a grid and read between
(`carried_grid`), the same for a column whichever chunk asks.
A terrain's Generate layer lays it from an offset in its world; compositing finds generators by reference as it
finds pictures. Rivers and lakes on finished maps are a Rivers layer (`voxear_terrain::rivers`): priority-flood filling
gives every cell the way it drains and the ground draining through it; rivers are cut where that is enough, lakes
stand in the filled hollows, and the editor makes Streams and Pools for them. A generator's climate (temperature
and humidity fields, cooling with height) feeds surfaces' rules, so biomes choose surfaces and the grass on them.
A terrain without end (`voxear_terrain::endless`) keeps a window of tiles round the camera, each made alone on
background threads from the layers worked out from where each sample is, with its shares and grass from its padded
ground; renderer and physics keep each tile in a slot by where it is in the world, so a moving window copies in
only the tiles that came into it. Past its window, a Far distance gives it a far ring (`endless::far_file`): the
same file with samples four times as far apart out to that distance, streamed by a streamer of its own into a
hidden Obj under the terrain (`FarGround`, engine `terrain::stream`), which `terrains` leaves out so physics,
ground queries and navigation never see it; `terrains_drawn` gives it to the renderer, which skips its grass
blades and ray meshes and leaves out its patches inside the window, and its record names its terrain
(`GpuTerrain::inner`) so `terrainCut` discards it wherever that terrain's own ground is made, holes and tiles
not yet made showing the ring in their place. The near streamer is handed its file without the far distance,
so changing that remakes none of the near ground. A terrain whose topmost Generate layer's generator has a
Rivers node has its rivers' valleys in its heights already, the node working them out from points alone; engine
`terrain_rivers` fills them, for terrains of a set size and endless ones alike: `WorldGen::river_courses` finds
the Rivers kernels making the program's Water (`Kernel::rivers`), and each node's points (`Finder::courses`) give
its rivers from head to end, straight or round each turn as `Finder::at` lays them, their water falling as
`water_along` says and every place unbent from the points' space, with its spring pools, ponds and lakes. Each
river becomes a Stream along a Path and each still water a Pool, on hidden EditorOnly Objs under the terrain
(`TerrainRiverWater`), all made again when the made area, the generator or the terrain's place changes, so the
water, buoyancy and scripts see them as any. The editor's Generator panel (`voxear_editor::generator_panel`) edits a
generator's graph on a canvas that knows nothing of generators (`graph_canvas`): its owner describes the graph
each frame as nodes, ports and wires, and carries out the events it hears back (nodes moved, a wire drawn or
pulled off, a search asked for), deciding itself which wires may be. Voxear UI cannot scale a subtree, so the
canvas is drawn: each node an element from a pool whose box and ports are shapes, its labels at a font size that
follows the zoom, and wires as runs of short lines. Since a generator is never changed, every edit makes another
and the panel keeps the ones before as its own undo history, apart from the level's; the file is written once
nothing is held, which is when the level's ground is made again, while the previews (a picture for each node and
the ground in 3D, worked out on a thread of their own and refined while nothing changes) follow every step. The
Inspector's rows for a node and for a generator's exposed values are built from the kinds' own descriptions of
their values (`world_gen_inspector::ValueRow`), so a new kind of node needs nothing in the editor.

**Tall columns and ground apart from the ground.** A Volume is read no further than 64 m over a column's ground, and
everything under the ground would be asked about, unless nodes say more. Each Volume row has a *depth*
(`Compiler::set_depth`): how far under the ground it may be anything but solid. Solid's is 0, Overhangs adds its
amount, and noise through space leaves it without end. A node whose ground stands, or is hollowed, far from the
column's own says between which heights (`Compiler::note_span`), as two rows made once a column: a Cave Network
its rooms' and tunnels' reach, Arches and Raised Land their undersides and tops. `column_chunks` then asks only the
cells near the surface and within the spans, takes the rest as plain rock or air, and keeps whole chunks of rock
under everything as one block. Spans where ground stands (`Volume::standing`) are added to far tiles as runs.
Arches and Raised Land find what they make a region at a time from the generator's own ground program, kept per
thread, so a chunk made alone holds the same bridge or island as its neighbours. Spires and Fins do the same a cell
at a time, and note two spans a column: all they may reach, read, and where they are whole across the column, which
the far view shows. A Roof reads its Top and the column's ground once a column, so a cavern's lid is a span and its
floor is the generator's height, with its own layers. Chasms are a height node: their floors are the ground, and
what grows there follows from the Output's Sunk, which `WorldGen::sunk` lessens by however much higher the height
asked about stands (a roof's top over a floor is sunk not at all).

Rivers (`generate/nodes/rivers.rs`) need the ground somewhere other than where they are asked, so the node compiles
its input as a program of its own (`Compiler::input_program`) and reads it over a grid of points, in blocks of points
kept and shared by every thread. A tile of points works out drainage from a margin of points round it wide enough
that every tile decides each point alike: the steepest way down, a hollow's spill (the lowest point within two whose
own way down does not lead back into it), and catchment counted only from points within a fixed reach up each way.
Tiles are kept and shared too. A place far from any river or lake point leaves its ground as it was without looking
further. The Output's Water and Falls are compiled together, and `WorldGen::current` is the flow down the water's
slope. A world of cubes keeps a river's current in its source blocks' fills, in the range a smooth world uses for
its sea's surface, so the flow step treats them as any source, while the mesher, the water shader and
`BlockWorld::water_flow` read the current back.

Caves of rooms (`generate::caves`) are the one part of a generator made somewhere other than in its graph: a room
is a prefab of Cave Shape and Cave Exit Objs, and `voxear_terrain` reads no prefabs. So the Cave Network node keeps
each room as numbers beside its prefab's reference, and the editor reads them from the prefab
(`voxear_engine::caves::room_of`) when one is picked and whenever a prefab changes, writing the generator's file
from the open graph or from the file. They are part of the kernel's key, so a room changed is other ground, as any
value changed is. The kernel finds what is near a cell from the cell's own region of a grid: the rooms and tunnels
of that region and the two rings round it are worked out from the regions' numbers and the seed, with the ground's
height asked at each room's middle through the generator's own height program, held by the kernel. That gathering
is kept for a while on each thread, by network and region; it is the same numbers made again or kept, so a
cell alone still gets the bits it gets in a batch. A level's rooms are laid out when the graph is compiled and
held by the kernel whole. A room can also be made by rules (`caves::made`): the node keeps the rules, and a
region's room is worked out from them and the region's own seed each time the region is planned, so it is in no
file and every machine makes the same one. Its shapes are joined smoothly, which is safe because one room's
shapes are always asked together; rooms and tunnels are still joined to each other by the greater alone. Which
rooms a tunnel joins is decided sixteen regions at a time (`caves::joins`), a tree with loops, and across each
side by a number the two sixteens work out alike from which of their facing regions keep a room: a region asks
what it is joined to from its own sixteen and the four round it, with nothing made first. Chose a tree over a
chance for each pair, so every room is reached; the cost is that an endless network made before this has other
tunnels. To come: biomes as nodes, bringing their surfaces and blocks; a room's props and spawn
points placed with it; rivers along valleys in endless worlds.

**Rendering.** CDLOD: a quadtree of patches, each a grid of 32 quads drawn from one index buffer, picked on the CPU
for the camera and each sun cascade, each vertex sliding onto the next level's grid near its level's far distance.
Heights live on the GPU in a buffer of tile slots that only changed tiles are copied into. The ground is shaded by
the forward passes' own fragment shaders, drawn early so hills hide what is behind them; a coarse mesh a tile,
which only rays see, gives the GI and the sea floor the ground. Surfaces: up to 32 materials, each read through the
bindless table, so no texture arrays; each surface covers those below it by rules of height, slope, curvature (a
sample against the mean of eight round it a set size off) and flow (rain handed from each sample to all those below
it round it by their drop, highest first, gathered over a tile and 64 samples past it, so a tile weighed alone
matches it weighed whole, `surfaces::FlowTile`) with wandering edges, and by what was painted (a raster a surface),
and each sample keeps its four largest shares (four surface numbers and four shares out of 255, two words) in the
terrain's GPU buffer beside its heights and holes. The fragment shader blends the four samples round a pixel, then
by the surfaces' height pictures, sampling each with gradients worked out before any branch; triplanar where a
surface asks. Repeats (`surfaces::Repeats`): hex tiling reads a picture three times, at the corners of the skewed
triangle round the pixel, each moved and turned by a whole-number hash of its hexagon and its normal map's bend
turned back, weighted to the sixth power; a far span blends a second reading at a larger size in with distance;
variation is value noise over 7, 23 and 61 m hashed by whole numbers; past the terrain's basemap distance each surface
is its pictures' smallest mip alone. Worlds of blocks share the surfaces but leave these off, a picture a face. GPU
culling of patches against last frame's depth, and horizon culling over the heights, come with the chunk
culling below.

**Plants.** Placed plants (trees, rocks) are a Foliage's `Plants` (`voxear_scene`), numbered by their place, kept
with or without a renderer, so trunks collide on servers too, as capsules, or as boxes for plants solid all through
such as rocks (`Trunk::solid`, a Foliage's Collider row); one cut down is only marked gone, so nothing is built
again and saves name it by its number. Grass and details are densities a byte a kind a sample, scattered on the GPU
each frame round each view's camera on a grid fixed to the world, into runs of blades per kind and ring of
distance, drawn by indirect draws outside the scene's instances (`grass.rs`, `shaders/grass.slang`). A kind's
healthy and dry colours tint each blade on the GPU by smooth noise over the level (`grassTint`), carried in the
vertex's own `tint`, which the surface reads in place of its instance's. Past a kind's reach the terrain's own
fragments take its look (`terrainFarGrass`): each terrain's record points at its kinds (`GpuFarGrass`: tint, reach,
material, cover), and the ground blends to the material's smallest mip tinted by the same noise (`grassDryness` in
terrain_ground.slang) by density times cover, so no picture of it is kept and painting grass changes it at once.
Over that, a kind with a card distance is scattered once more, a job of its own after every kind's blades, in cells
at least three blades' across and as large as keep the ring from where its blades thin out within 65,536 cards
(`card_job`); its one draw is without indices, the indexed command's first four words (`grassReset`), and each card
makes its own comb of six spikes facing the camera (`grassCardVertex`), shaded by `grassCardFragment` with
`sampleAverage` set, so its base colour is its picture's average and solid, as the ground under it is. A
world of blocks' ground cover goes the same way: a `.block`'s `[[ground_cover]]` rows become kinds on its world's look, each
with the surfaces of the tops that grow it, and each view's **Ground cover scatter** walks its own chunks' faces
looking up, and its blocks of parts' (slabs' tops), growing plants hashed from each block on those faces, so they
follow every edit and nothing of them is kept, saved or sent.

**Counting plants.** Each view's Foliage gather counts what it kept and sent (`foliage::PlantCounts`: Foliages,
plants, chunks, plants sent, as impostors, casting shadows, the gather's own time), and the cull counts what the GPU
drew of them, by LOD, as impostors and in shadows, among the frame's stats (`stat::PLANT_LOD`; a plant is an
instance with a fade, which only a Foliage gives). `RenderStats::plants` joins the two for the main view, the game
puts them in the world each tick for scripts (`Foliage.Stats`), and the editor gives them as Profiler rows, with
each `profiler.frames` frame and by `foliage.stats`; `foliage.set` changes every Foliage's distances at once.
`samples/Stress`'s Vegetation level (a meadow, a field of 60,000 crops in rows and a forest with undergrowth, each
500 m from the next, a camera over each and one that flies) is what plants are timed in: `tools/vegetation-perf.py`
renders each view at 1080p and takes each pass's least over 60 frames, with the renderer's CPU.

**Plants on the GPU.** A Foliage's plants are not the scene's instances (288 bytes each, 65,536 a view): each view
keeps every Foliage's plants as 32-byte records (`GpuPlant`: place in its Obj, size, a turn of four 16-bit parts and
its tint), chunk by chunk, in one pool written only when a Foliage is built again or plants are taken away; a block
let go is reused, and a pool grown is let go, only once no frame in flight reads it. Each frame the gather lists only
chunks: a job for each chunk sent (at most 1,024 plants a job), each Foliage's kind (its Obj's matrix, mesh,
material, fades and impostor), and a header. The **Plants** pass (`shaders/plants.slang`, a workgroup a job) writes
each plant's instance after the frame's own, an impostor's where the plant is past its impostors' distance, and the
cull takes them after the opaque Objs (`frame.instanceCount` and on, by the header), up to `MAX_PLANTS` (131,072),
so visibility, LOD fades and draw lists cover both. A chunk whose plants' place in the list changed is marked new
for the LOD history. Plants never reach the CPU's per-instance work (glass sort, baked light, motion, shadow
tracking, meshlet sums by chunk), but a frame that traces them on the CPU (a reflection probe's capture, a bake)
gathers them as instances, as before, and `ViewOptions::plants_on_gpu` off does so always. A chunk outside the view
is left out unless it casts shadows and the shadow it throws along the sun, as long as twice its radius over the
sun's height (200 m at most), reaches into the view. The sun's kept pages keep plants, so where a chunk's shadow
falls is noted as a change to them (`Foliage::shadows_changed`) when it starts casting and when it stops: past its
shadow distance, cut by the shadow budget, out of reach, its plants taken away, or its Foliage built again or gone.

**Tracks.** Only drawn, so on the GPU: each view keeps a map of the ground round its camera (1024 texels of 6 cm a
side), holding the world's cells modulo its size so it scrolls without copying; a compute pass clears what came
into it and presses each Track Maker's path since last frame where it touches the ground (`tracks.rs`,
`shaders/tracks.slang`). Each texel keeps its deepest press and when; surfaces say how far they give and how soon
they fill in. A far map beside it in the same buffer, as many texels of 25 cm (256 m), is pressed by the same
pass, a track narrower than its texels pressed a texel wide and as much shallower, so tracks the near map scrolls
past stay, coarser; a texel coming into the near map starts from what the far map kept there, so a track scrolled
past and back over is still drawn; `trackAt` reads the near map and eases into the far one over its last 4 m. The
ground's pixels march the eye's ray to the tracks' floor and bend their normal by its slope; then march from the
floor toward the sun through the map to the ground's height, so a track's wall shades its floor at the map's
detail, which no shadow map has (`terrainTrackShade`, taken into the sun's shadow by `terrainTrackSun`). The
terrain's depth pass writes the floor's depth (`terrainDepthFragment`, conservative so early depth tests stay),
so ambient occlusion, contact shadows, fog and water find the ground where it is drawn; the shadow maps hold the
ground as it is, the vertices are not moved, as a terrain's are a metre or more apart and tracks a few centimetres.
Voxel worlds: the same maps would press into a block world's top faces as they do the terrain's; for now blocks
take none.
A surface's liquid (wet, puddles, lava) and glitter are flags it carries to the shaders, so they go where it covers:
puddles stand where the ground lies below the lowest of a ring of heights round it, and lava's crust rides down the
ground's fall. A model's material can blend its foot into the ground: the forward shader finds the terrain under
the pixel and samples its surfaces there, as the terrain does.

**Voxels.** Chunks of 32³, in one GPU geometry pool filled through an asynchronous upload ring, culled on the GPU
against the frustum and last frame's depth and drawn by multi-draw-indirect, with compact vertices of their own.
Block worlds (`voxear_terrain::blocks`): chunks of 32³ blocks kept sparse by where they are, each a palette of the
blocks in it and indices in as few bits as it needs; faces where a block meets air, shaded at their corners by the
blocks closing them in and merged into quads by surface and shading (greedy meshing), two words a quad, kept by the
way they face. The corners' shade dims the light from all round, the less of it and the ambient occlusion pass's,
and leaves the sun to its shadow. A world of cubes keeps light for each block (`blocks::light`): sky light from open
sky and block light from blocks that give it, 0 to 15 each, flooded a step less a block, worked out exactly for a
box from the blocks within 15 of it and the columns' tops, never saved. The streamer lights a column from the nine
round it as its faces are made; an edit solves a box round itself again and draws again the chunks whose light
changed. Each quad has a third word beside its two, its corners' light (the mean of the open blocks touching each
corner), kept in its own region of the pool, and greedy merging keys on it. With `BlockLighting::Blocks`, the
default, `blocks.slang` and `shading.slang` light a face by it in place of the GI's probes: the sky's light by sky
light, the world's glow colour by block light, the sun past its shadows by sky light. A world's quads live in a pool of its own and are drawn six vertices a quad with no vertex buffer
(`blocks.rs`, `shaders/blocks.slang`), each view drawing only the chunks in view and their faces turned towards it,
and each sun cascade only their faces turned towards the sun. Past the chunks within two of the camera, each chunk in
view is tested against the depth pyramid each frame (`blocks::record_late_cull`, `blockCullMain` in
`shaders/cull.slang`), by the cube round its box: those the last test of the same frame in flight found seen are drawn
early with the near ones, the rest after the pyramid is built from them, each of their indirect draws given no
instance where its chunk is hidden; what every test found is read back from the draws' buffer (`BlockSight`) to say
next time which are drawn early. A chunk that comes into sight is drawn the frame it does, late. A world's faces can be drawn as made of small cubes
(`BlockVoxels` on its `BlockLook`, `voxels` and `relief` in its file): `blockCubes` walks the camera's ray across a
grid of small cubes over the whole world from where it meets the face, each small cube standing a whole number of
them below the face by how dark its part of the picture is, or by a hash of its place on a face with no picture,
until the ray meets a top or a side; the face's pictures are then read at that small cube's middle, one small cube
wide, and its normal is the small cube's own face. A surface's own relief (`SurfaceLook::relief`, from its block's
`relief` through `FaceLook::relief`) stands in for the world's (`TerrainSurface::relief`, below 0 for the world's).
From where the ray stops, `blockCubeSun` walks towards the sun over the same grid, eight small cubes at most, and a
small cube standing higher shades it (`terrainTrackSun`, as a track's floor). Where the walk leaves the quad across an
edge that meets open air all along (`ChunkMesh::edges`, four bits a quad beside its light word in the pool, the quad's
blocks along U and V in the face's `lod` word over its surface), the pixel is discarded: the outline is cut there.
No depth is written, so the shadows the world casts, the depth pass and collision are the plain world's, and the
pixel takes less of it as the small cubes shrink on screen. A smooth world runs the same walk where its normal lies
within about 37 degrees of an axis (`BLOCK_SMOOTH_CUBES`), its face that axis's. A block of parts' faces are walked
the same way: their planes lie on sixteenths, so on the same grid, and the walk uses the way a face faces as it rests
(they carry no open edges, so their outline stays whole). A block that sways (`BlockFaces::sways`: its `.block`'s **Sways in wind**, or a material that bends
in the wind) keeps a quad to each of its faces, and four spare bits of the quad's first word say which of its corners
no still block touches (`mesh::swaying_corners`). `blockSway` moves those corners with the gust over them, each at a
phase hashed from its whole-number place among the world's corners, so every face meeting at a corner moves it alike
and held corners keep leaves on their wood: nothing parts. The depth and shadow passes move them too, last frame's
place gives their motion, and a face's picture and bounced light are read where it stands (`VertexOut::moved`). A face
drawn with its block's colour alone is matt (roughness 1). A block has a shape (`block::BlockShape`, **Shape** in its
Inspector, `BlockFaces::shape`): a cube, a cube with tufts of leaves (bushy), or a vine. The mesher keeps a chunk's
**loose quads** after its faces and before its water (`ChunkMesh::loose`, `buckets[FACINGS]`): for each bushy block
that meets open air three sheets crossed through its middle (`mesh::TUFT_SHEETS`, two upright and one of four that
lean, picked by a hash of the block's place), and for a vine a sheet against each wall beside it or two crossed
sheets where it hangs free. A wall is ground that is not leaves (`mesh::climbed`); a block of parts, as a log
thinner than a block, is climbed where its parts' side is most of a block high, and the sheet keeps how far in that
side lies (sheet bits 4 to 7) and how far in its edges are (second word bits 10 to 13), so it lies on the bark. A
vine whose first block over it that is no vine is leaves (`hangs_from_leaves`) clings to nothing and hangs crossed
its whole length. A loose quad is two words as a face is, its facing 6 or 7 (`TUFT`, `VINE`), its
sheet where a face has its size, and its four sway bits say which of its corners move: a tuft's with the cube corner
nearest each, a hanging vine's but where ground holds its head or foot. They are no triangles, so physics and the
GI's rays never meet them, and a vine is no ground at all (`is_ground`): it hides no face, shades no corner, and
water shows its face towards it. `loosePoint` in `shaders/block_quads.slang` places a sheet's corners, turned the
other way round where the camera is behind it, so one quad is seen from both sides with back faces culled, and
shrinks a tuft away over the last quarter of `LOOSE_REACH` (160 blocks), past which a view leaves a chunk's loose
quads out (`blocks::pick`). `blockSheetLook` in `shaders/blocks.slang` cuts a sheet into cells, as many to a block
as its picture has pixels or 16: a tuft thins out from whole in its middle to nothing at its edge by a hash of each
cell, a vine with no cut-out picture is strands by a hash of each column of cells with leaves beside them, and a
cut-out picture cuts its own clear parts away; the shaded pass, the depth pass and the sun's shadows all ask it. A
face of leaves with no picture (`SurfaceLook::leafy`, `TERRAIN_SURFACE_LEAFY`) is drawn as small leaves in three
shades with dark gaps (`blockLeafShade`), the squares taken two, four and eight together as they shrink on screen.
Vines are hung by the generator (`generate::columns::hang_vines`, a biome's `[vines]`, `BiomeBlocks::vine`): after a
chunk column's ground is made and before its structures, a block of open air with ground over it starts one by a
hash of its place, likelier beside a wall of its own column, and it hangs down through the air; a column made alone
has the vines it has among its neighbours. A `.voxplant` with `vines` grows them up its trunk and under its crown
(`PlantPart::Vine`, from a stream of numbers of their own, so the tree is the same tree without them). Further,
each chunk's faces merged by surface are its collision mesh and its mesh for the GI's rays, each point keeping its
surface (`ChunkMesh::surfaces`), so the rays' hits take the colour of the face they meet (`mesh::PROXY_MATERIAL`; a
smooth chunk's mesh for rays is its first coarser level, half a block off at most and half as many triangles,
`RAYS_LEVEL`, each point its top's, sides' or bottom's surface by the way it faces; a chunk of cubes 3 chunks and more
off is laid to cells of 2 blocks, and 6 and more to cells of 4, `RAYS_CELLS`, its corners moved to the nearest cell's
and the faces left flat dropped, so it stays closed, and its cells change a chunk past where they change, `rays_cell`).
A mesh for rays is solid ground:
a crown of leaf blocks is no cut-out sheet to them, though it bounces its leaves' colour. The ray meshes are kept in
the meshes' shared pool of eight million vertices, as the world's lighting, within its share of it beside models
(see "Who holds the shared space"), room for a world of cubes 900 blocks across and more beside the models; the shapes made on
every core and kept while a chunk's triangles stay the same (a world without end's new chunks' on the terrain's
threads, their bodies added at a later step, but for those within a chunk of a character or a body and chunks
changed, `BlockBodies::making`), the ray meshes made a few a frame, the nearest the camera first, and uploaded and
built in one GPU batch (`Gpu::batch`); made again where its surfaces' looks change. A world too large for its share of the pool
goes without its farthest chunks' ray meshes, and with lighting's share full it makes none to find out: as the camera moves, a nearer chunk takes the room of the farthest
made, if that one is more than two chunks farther off (`PROXY_SWAP_MARGIN`). A world whose faces did not change costs
physics and the renderer no walk over its chunks. The frame's chunks go up within
`WorldBudget::upload` megabytes, shared by every world (16 on High), each pool grown once for all that are coming: each
chunk shows as it was until its frame comes, and those the world no longer has go once all have come; a world whose
blocks change size gets a new pool, and its old one is drawn until the new one has every chunk. In the editor, a
world too large to make again within a frame is made on other threads and shown as it was until then
(`block_props::Making`). A change remakes
the chunks it reaches and those beside it it shades, on every core; changes are kept as what differs from what a
world was made as (`blocks::edits`), in a `.blocks` file for the editor's and in a scene's save for scripts', and sent
so to players who join. Since version 5 a chunk's blocks one by one are kept as runs along the chunk's order (x, then
z, then up), each its start after the last, its length and its block as varints (and its fill, for smooth ground),
and the whole compressed with zstd: Fantasy City's 2.56 M changed blocks went from 10.3 MB (lz4, four bytes a block)
to 42 KB, read in 3.7 ms. Version 6 keeps counts as varints and each chunk's place and each link's start as how far
from the last (zigzag varints), and a byte after the version says whether the rest is compressed: zstd only where
that is smaller, so a few changes, as a game sends while it plays, go raw. One block dug is 25 bytes where version 5
took 48, ten scattered 101 against 146; large edits are as before (a 6,924-block file 418 → 407 bytes). Versions
1–5 are still read; `BlockEdits::to_bytes_as` writes them for tests.
Generated block ground (`blocks::generate`) takes a world generator's heights a column at a time, and from its
Volume how far into the ground each block is, which pushes cliffs in and out and hollows caves; a generator with no
Volume has the world's own overhangs and caves wired into a copy of its graph as the nodes that make them, so both
are made one way and a world with no overhangs keeps its blocks to the bit. Where the ground is the height alone a
block's depth is how far under its column's height it is; where it is pushed, layers are counted down each column
from the open air, and a world drawn smooth keeps each block's distance from the surface (the number over how fast
it changes from block to block), lays its top layer along slopes as a skin and leaves walls bare. Its top is covered
by kinds of block by climate and height. Generated ground without
end streams chunk columns round the camera (`blocks::stream`), the world's own near, and beyond them rings of
coarser chunks, each twice the last's block size, kept by level in the renderer's pool; near columns' blocks are made
a column past those drawn, and each column's faces on the same background threads once the columns round it have
blocks, so none is meshed twice and the frame waits for none. How many columns are made at once, how many threads
make terrain, how far it reaches and how much goes up a frame is the project's `WorldBudget` (`voxear_terrain::budget`),
a resource the streamer and renderer read each frame and scripts set, so a change takes hold with nothing made
again. A preset's threads are a share of the machine's cores (`WorldQuality::budget_for`: Low a quarter, Medium half,
High all but two, Ultra all but one, two at the least) and its columns at once a multiple of them, so how far a preset
draws is the same everywhere and a machine of more cores makes it sooner; the terrain's threads and a bake's lower
their own priority (`workers::lower_priority`, nice 5 on Unix) so the game's threads come first. From the third ring out (`stream::FAR_FROM`) a ring's columns come from the far view (`blocks::generate::far`):
columns of runs made from the generator's heights, climate and sea, of the Volume only a band of blocks from
`FAR_UNDER` under each column's surface to as high as the Volume reaches over it asked about (caves left in, a block
taken out only where its middle is a quarter of a block into the open, `FAR_OPEN`), kept
compressed under `.voxear/FarView/<world>/<hash>`, the hash of what makes its ground (`BlockMaking::far_tiles`: its
file without its lighting, glow, voxels, relief or distances, its generator, `far::MADE_AS`), so changing how it looks
or how far it reaches keeps the tiles; when a world is made anew, folders made another way are removed but the two last
used (`prune_far_tiles`, `FAR_FOLDERS_KEPT`), and filled into chunks for the same meshing and drawing as the nearer rings.
The folder's hash also folds in what its biomes and structures are (their tables' `Debug`), which the file names but
does not hold. **Kept levels** (`blocks::kept`): every column a streamed world makes, at every level, is kept in that
folder as it was made, before changes are raised into it: its own blocks (level 0, near and drawn-only alike, as
chunks), rings 1–2 (chunks, with what is built into them) and the far tiles (runs, built on, `Kind::Built`), beside the
far tiles' bare ground (`Kind::Ground`). Each column is a record in a region file of 8×8 columns of one level
(`b<level>_<rx>_<rz>.kept`, `f` for `FINE`), with its place, a stamp (`BlockMaking::kept_stamp`: what is built into its
ring, the layers' hash where any layer reaches it, the paint over it) and its bytes in zstd. Files are only appended to;
the last record of a column is the one read; a file mostly of replaced records is written afresh. An index of each file
is kept in memory and read on from where it was. Hand edits are raised in after a column is read, so they are never
kept stale in it, and go over the network as they did; nothing kept is sent. On a copy of CubeGame at Medium, a column
read back costs 0.5 ms for the world's own blocks and 10–21 ms for the rest, its faces; made, 60–870 ms. The Realm's
whole Medium view came back in 12 s (2 minutes cold reached its first ring) and took 8.4 MB.
**Baked far view** (`stream::bake`, `bake_area`, `Baking`; `kept::has`, `mark_baked`, `baked_levels`;
`voxear_engine::blocks::start_far_bake`, `FarBake`; editor `far_bakes`). A bake walks every tile of each level from
the coarsest down to `from` (1 at least) over a world of a set size and a tile round it, or `reach` metres round where
a world without end is seen from, on threads of its own, passing over tiles kept already from the same stamp; each
tile is made as streaming makes it (`far_tile_kept`, `build_into`; rings 1–2 as their columns' chunks, `column_built`,
the same function streaming calls) and kept as `Kind::Built`. A game build copies each world's last baked folder,
only its `b<level>` region files of levels baked whole and its `baked` note, into the build's `FarView`
(`content_build::copy_far_view_bakes`); a built game keeps its far view beside its saves
(`Content::far_view_folder`) and `kept::read_shipped_from` has `read`, `has` and `baked_levels` look in the shipped
folder of the same relative path where the game's own keeps nothing. Nothing is ever written there. The engine makes the
`BlockMaking` for it as streaming does (`streamed_making`: the file and generator, the woods of the plants it grows,
the layers of its scene), so the stamps match and streaming reads what was baked. A level finished is written to a
`baked` file in the folder of kept columns, read again only when its time changes; `ask` puts every column of a
baked level before all else, coarsest first, those under finer rings too (they are the ground shown until the finer
rings come), outside the far tiles' share and outside `at_once`, up to twice `at_once` of them at a time, and hands
them to `workers::spawn_quick`: a queue of their own taken before the rest, run past the pool's limit, so a read of
12 ms never waits behind columns made in 400. A bake keeps the built tiles alone, not their bare ground. The editor starts one from the palette (Bake Far View, Stop Far View Bake) or `blocks.bake_far`
(`blocks.bake_far_status`, `blocks.bake_far_stop`), shows it in the status bar, and notes how it ended.
Changes kept for ground not near are raised into every ring's chunks (`stream::raise`) where they fill an eighth of a
ring's block, and ground taken out (`BlockEdits::taken`, from changes block by block) makes a ring's block air where
half of it was dug (`TAKEN_SHOWS`). Whether a world is made from what it was last frame is asked once a frame (`BlockMaking::same`), the
biomes', structures' and slabs' tables compared by pointer first (`same_file`): compared whole, three times a frame,
they took 8.5 ms of the Realm's frame. Rings fade into each other round where the world is looked at from (`blocks::RingFades`): each ring is
drawn whole out to as far as its window always reaches and fades out over its last column, the next ring kept
showing under that band; and a coarse column whose finer columns all come after it fades out over
`RING_FADE_SECONDS` as they fade in, the finer columns waiting unseen till then. The streamer says which coarse
columns show and since when; the renderer gives each chunk slot its two times and drops a face on the dither TAA
blends, the two rings on its two halves (`blockRingHidden`), or without TAA cuts halfway. A world drawn smooth does
the same, its chunk's slot carried to the pixel where a lightmap's place would be (it is never lit by its blocks), and
its coarse columns are meshed without skirts (`smooth::mesh_made`). A view through a Portal draws its rings as
before. With a Far block size (`WorldBudget::far_pushed_for`), the first coarser ring is pushed
out `pushed` times as far round where the world is looked at from (`StreamFrom::pushed`), each ring after it twice as
far as the one before, and the world's own
blocks are drawn on past its made columns out to the first ring: columns of them asked for and made at `FINE`, from
`column_chunks` as a coarse column's are and meshed alone, kept in `BlockWorld::far` at level -1 so their keys never
meet the near chunks', and given level 0 in the renderer's slots. The streamer asks for what is nearest first in
metres (`BlockStreamer::ask`), from each place and from where the first is heading a second on (`lead`), each coarser
ring two near columns further off and a coarse column whose four finer columns lie in the finer windows after all
else (`COVERED`); a twelfth of the columns at once, rounded (one of eight), is kept for the rings whatever is nearer (`RINGS_ALWAYS`) and no
more than a quarter are far tiles, which take long each. A far tile asks the generator's Volume only for the spans of
ground that stands (`Voxels::spanned`), never for hollows such as caves, whose network a coarse column would reach
over far and wide. Block tints' tiles are worked out on the terrain's threads and taken in as they are done. Leaves past the sun's shadows, where no
virtual shadow page or cascade holds them, take the share of sun a crown's leaves take within them
(`BLOCK_CROWN_SUN`), so far crowns are not flat sunlit boxes; within them their shadow says it. Models of small coloured
blocks come from `.vox` files (`blocks::vox`), each colour built as a kind of the world's own. A block is an asset
(`.block`, `blocks::block`): its look and liquid are read natively, by meshing, flow, physics and servers, and its
rules (hardness, tool kind, tier, drops, sounds) are kept with them for scripts to apply. Every `.block` of the
project is a block any world can hold: there is no list to keep by hand, and a build ships them all. A world numbers
a block the first time it holds one (`voxear_engine::blocks::block_number`; in the editor
`block_props::number_block`, as a brush first builds with it or its ground is first made of it), and its file keeps
that numbering, `[[blocks]]`, by reference: its palette, which nothing shows. A block's number is its place there
and never changes, entries only ever added at the end, a place once taken out left empty; a colour a `.vox` model
brought is an entry of the world's own. A world's ground is made from its file cut after the last entry the ground
can name (`BlockFile::for_ground`), so a world that comes to hold more blocks makes no ground again. The engine keeps
the file as written and draws from a copy with each entry given its block's look
(`voxear_engine::blocks::resolved`), made again for every world holding a block once the block is saved
(`blocks::refresh`, by a version `Content` counts). The editor's world keeps its numbering in its asset, written with
the level. A game's world numbers the same way and writes no file, so its saved changes carry which block each
number given since its file was read is (`blocks_numbered_since`). A world draws 256 looks at most, a look being a
colour or material a face is drawn with: a quad names its look in eight bits, and each world has 256 places in the
renderer's buffer of surfaces. Past that a block gets no number, and the Console is told once (`say_full`). A world
written while worlds kept all their kinds themselves still reads and draws as it did; in the editor its kinds made
by hand become blocks beside it as it opens (`block_props::make_kinds_blocks`). The editor's Blocks panel
(`block_database`) is the project's blocks as a grid of tiles made a row at a time. Generated ground takes its
blocks from biomes: `.biome` assets (`generate::biomes`), each the climate and heights it lies in and its ground's
blocks by reference, which a world lists in its `[generate]`. The engine reads them with the world
(`blocks::with_biomes`), numbering the blocks they name in its palette, and gives generation the result
(`BlockGenerate::placed`), which is no part of the file. Each column is the biome its climate and height are within
or nearest (`Biomes::at`) and takes that biome's top, under, deep, steep and shore blocks, the world's own where the
biome names none. A biome saved counts as a block saved does: `blocks::refresh` places every stale world's biomes
again and, where they are others, makes its ground again with its changes kept, the same in the editor and in play;
the editor's `change_file` places them again before anything else, so a list of biomes changed is ground made again
as one edit. A generator can lay the biomes itself: Biome nodes (`generate::nodes::BiomeLayer`), each a biome by
reference and a mask of where it lies, stacked through their Under and wired into the Output's Biomes, compile into
a program of their own (`Compiled::biomes`) whose row at each place is the number of the topmost node whose mask is
over a half there (built of Math and Blend steps, so it runs on the GPU too). A world whose generator has one reads
its biomes from those nodes in the order of their numbers (`blocks::biome_list`), and `Biomes::laid_by` makes
`WorldBiomes::index_at` and `laid_at` (a batch, for columns and tints) read that row before regions or climate; their
land is blended in by each node's Where (`land::add_layered_land`). On the GPU the number rides in the rock's row
(`BIOMES_IN_ROCK`: the mask plus twice the number, a ring's columns taking the nearest, never read between) and is
kept a column at a time beside the climates (`WorldMake::laid`). `generate::written_biomes` writes a world's list and
its blocks' covers into a generator as such nodes, with masks of their ranges. Items, tool kinds, stations and recipes
are C# Definitions of Voxear.Core's own, so games derive from them; `Blocks.Mine`, `Place`, `Scoop` and
`Recipes.Match` apply the rules, and what holds items is a package's. A world drawn smooth (a Voxel
Terrain) keeps how full each block is near its surface and is meshed by surface nets (`blocks::smooth`), drawn from
the same pool as triangles' corners; each chunk's triangles merged where the surface is flat (a tenth of a block),
and twice more, coarser, for far away, the points beside another kind and those chunks share kept, so kinds blend
where they did and any level meets any other; a view picks a chunk's level by its distance as models' are, and passes over a chunk whose
triangles all face away (`ChunkMesh::cone`). A corner of the surface is the kind of the ground it passes beside:
of the eight blocks round it, the least deep with a block that is not ground next to it, so a block deeper down
that lies near another surface, a cave's roof under a hillside, does not show on the hill.
Characters stand against gravity, their First-Person Views and Motion Matchers turning about that up
(`PhysicsScene::gravity_at`, shared by all). Each chunk of cubes
notes which of its sides see each other through its air, and each view draws only the chunks a walk from the
camera's chunk through those reaches (`blocks::sight`). Kinds of block can be water (`BlockFaces::water`): the ground
shows its faces where it meets water as where it meets air, and water's own faces, where it meets air, follow the
ground's quads in a chunk's mesh and are no part of its triangles, so physics and the GI's rays pass through it. In a
world without end none faces a chunk column not made (`BlockWorld::columns`; drawn smooth, the water's surface reads
one as the made column beside it), and every coarse ring's sea stands as high as the finest's, so the rings meet
without walls or steps. Water's faces are drawn with the Pools (`water::record`): first the farthest face turned from
the camera at each pixel, which is where the view leaves the water, then the faces turned towards it shaded as still
water over a copy of the picture. A side of falling water keeps in its quad how many blocks it has fallen
(`mesh::water_fall`), so `blockWaterFragment` runs white threads down it, more the further down, and a still top the
sides a fall lands beside (`mesh::water_foam`), for foam there; a chunk keeps where its falls land (`ChunkMesh::falls`),
and the particles' `gather` throws mist and spray up from the nearest (`blocks::fall_feet`), worked out from their age
alone, none kept. A top standing lower than its block is lowered an even number of sixteenths, so one beside where a
fall lands keeps that in the last bit of how far it is lowered (`water_foam` gives `CHURNED`), which the vertex shader
masks off. Drawn smooth, water has one surface all round, so each corner of its surface keeps in its sides' and
bottom's bytes how far the water falling among the eight blocks round it has fallen, and one, and how churned it is by
a fall landing beside it (`smooth::fall_at`): the same threads and foam, read per corner. A smooth chunk keeps its
falls' feet as a chunk of cubes does.
Buoyancy pushes against the pull where a body is, as strongly as it pulls, reading how deep it is under the water's
top (`BlockWorld::water_depth`). Water flows (`blocks::flow`) from
sources, down and then out over ground, a level lower each block, its level and way up kept
in its fill: a step looks only at the blocks near the last step's changes, each from the blocks as they were, so every
machine flows alike, five steps a second in the game's tick. In a world drawn smooth, water has a smooth surface of its
own, by surface nets over how deep into water or ground each block's middle is, a generated sea's top blocks keeping
where its surface lies in their fill; the water round the camera is one more body among the Pools for the view under it,
found only where a view starts (`waterSurface`'s `seen`) and flat as its faces are drawn: it is no water to light or wet
the ground under it, which would change where that body ends.
Blocks of parts in a world drawn smooth are left out of its surface, as water is, and their boxes are added to the
chunk as flat-faced triangles of their own (`smooth::part_triangles`), so the smooth pipeline draws them and its
triangles collide; their motions are not drawn there.
A world's blocks can change size with the world staying as it is in metres: its ground is counted again and what was
built read again in the new blocks (`blocks::edits::resized`). Far out, the world's middle follows the camera (see the
floating origin, under the Obj model), and chunk keys count from the world's Obj, so none is made again.
Digging into a
heightmap terrain turns its columns into smooth-voxel chunks that start from its heights (`voxear_terrain::dig`,
two voxels a sample), holes the heights in them, and meshes them by marching tetrahedra, which meet the heights
exactly along the columns' edges. Dug chunks' triangles are made on the CPU when they change and drawn from a pool
of the terrain's own by its pipelines (`dug.rs`); physics has a mesh body a chunk. A chunk keeps its triangles once
made, at three levels of detail (its points gathered into cells of two and four voxels, those on its faces kept so
levels meet), made on the terrain's background threads (`voxear_terrain::workers`): drawing and physics keep the chunk
as it was, and a tile holed for new dug columns as it was, until they are done. Rays see dug ground through the
tiles' meshes for rays, which carry their dug chunks at their coarsest. In the layer stack, dig strokes
and trenches (a cross-section swept along a spline) are layers that lay no heights: they are dug after compositing,
in order, as a terrain loads and again in the editor only when they or the heights under their columns change, so
saved heights keep none of their holes (`dig::redig`).

**Blocks of parts.** A slab, a stair, a fence, a door is no new kind of storage: a placed block's state, a byte
(`shape::BlockState`), is part of its number, as a world numbers each block and state it holds, so chunks, saved
edits and network bytes stay as they were and using a door is one block changed. What joins (a fence's rails, a
stair's corner) is read from the neighbours as the chunk is meshed, never kept. A part face is two quads' words
in a bucket of its own, so it can say sixteenths, a hinge and a motion; the renderer's pool and draws are
unchanged, and the second word of each pair draws a degenerate quad. Motion is the renderer's alone: the world
keeps when each moving block started, by its own clock, and the shader poses its moving boxes by the motion's keys,
so collision and saves hold only the state it ends in. Hanging blocks swing in the vertex shader from the wind
and the foliage push, never in physics.

**Signals.** A block's `signals::Signal` (plate, wire, delay, and, or, not, xor) rides in its faces as levers' use
does, and whether a part is on is its state's open or on bit, so a circuit saves and travels as ordinary block
changes. `BlockWorld::set_cells` keeps the places that changed in `signalling` where the world holds any part;
`voxear_engine::signals::update` runs after the blocks' clock each frame: it finds the plates under characters,
bodies and items (kept in `BlockWorld::plates`), takes the delays whose time is up (`BlockWorld::waiting`), and
hands all of it to `signals::settle`, which floods out from those places over parts touching or linked either way
(at most 4096), works the wires' networks and the gates out until they rest (at most 64 rounds), and gives back
state changes and new waits. Gates and delays point: in at the back and sides, out of the front, the side their
placed state does not face. A door is driven by a circuit only where a part past a lever reaches it, so doors only
levers are linked to keep their old toggling. Waits are the moment's, not saved: a world loaded mid-delay settles
again from the next change.

**Water inside parts.** A cell keeps one block, so a block of parts with water in it is the part with the fill
`blocks::WET` (fills mean nothing else to parts in a world of cubes, and `Chunk::set` resets them). Flowing,
meshing and the water queries read such a cell as a source of the world's first water block, so no other system
needs to know; saves carry it as any fill.

**Items blocks hold.** A held item is an ordinary `ItemDrop` Obj with a `Held` component naming its world of blocks
and block (`voxear_engine::held_items`), so it is drawn, read and taken as any drop; the drops' update and `near`
skip it, and `held_items::update` takes `Held` off once its block no longer holds, after which it falls. Saves keep
the place with the drop (`loose_saves`, version 2).

**Models as blocks.** A `.block` with a `model` is drawn by a Model Renderer, not the mesher: `BlockDef::drawn_shape`
makes its cube `Boxes` (a whole-block box where it lists none), so collision, use and placing work as for any block
of its own boxes, and `BlockFaces::model` has the mesher leave its boxes out and cover nothing beside it.
`voxear_engine::block_models` keeps, on each world, a `Weak<Chunk>` per chunk it has looked through: `Arc::make_mut`
moves a chunk that has weak pointers to a new place, so a changed chunk no longer matches and is looked through again
(only those whose palette may hold a model block), and Objs (`BlockModel`, `EditorOnly`) are made, turned, opened or
taken away to match. The open clip is the Obj's Animator clip while the block's state is open or on.

**Near blocks across a column's edge.** `grow::Tops` keeps the highest block of each place from `NEAR_EDGE`
(8) blocks before a column's corner to as far past its far side, read from the eight columns round it where they
hold chunks, so `near_block` looks across the edge. `grown_plants` keys its kept `Tops` by the highest chunks of the
column and those round it, and a column whose rule keeps near blocks remembers each column beside it (`Beside`): its
highest chunk then and whether it was made; one made since, or made again, grows its plants again.

**Blocks seen through, drawn smooth.** A smooth chunk takes a block seen through (`is_see_through`) out of its ground
as it does a block of parts (`smooth::boxed`): the surface runs round it as round air, and `part_triangles` draws it as
a whole cube, without the faces a block that `hides` them stands against, solid to stand on. Its corners go last in
each level, and `ChunkMesh::see_through` says how many words that is; `blocks::arranged` counts them as each level's
cut quads, so `cut_runs` gives the sun's cascades them apart, as a chunk of cubes' cut faces. In the shaders a smooth
fragment takes the surface its face shows (top, sides or bottom by its normal) and drops it under that material's
cutoff, in `terrainShading` and in `blockShadowFragment`.

**Rays through blocks seen through.** A chunk's mesh for rays names its corners' materials (`PROXY_MATERIAL`). Where
any of them is cut out (a smooth chunk with `see_through` words, a chunk of cubes with a face of a cut-out surface),
`blocks::add_proxies` marks its instance `INSTANCE_CUT_PROXY`, and `build_scene` leaves it not opaque. `passesThrough`
in `ddgi.slang`, which the software rays share, reads the material its triangle's first corner names and its
picture at the triangle's uv, so a ray goes on through a leaf's holes; `hitSurface` takes such a triangle as a
sheet. Leaf faces with a foliage material set `terrainLeafDepth` in `terrainShading`, and `shading.slang` lights them
with `foliageLight`, as a mesh of foliage is, the shadow of their sunlit side taken past their own block
(`BLOCK_LEAF_DEPTH`).

**The structures list.** A generated Block World's Inspector draws its structures as it does its biomes, a
collection among its rows (`block_panel::add_structures`, where `BlockField::Structures` would be a row), read by
reference from `generate.structures` (`block_props::structures`). Add Structure and a drop are the
`BlockField::NewStructure` field, which `block_props::list_structures` takes, so `field.set` reaches it too; a move
or a cross (`move_structure`, `remove_structure`) changes the file and makes the ground again, one step to undo.

**Links in structures.** A structure's `[[model.links]]` are numbered with it (`WorldStructures::links`, centred
like its pieces). Generation runs on worker threads and gives back only chunks, so `build_site` hands each link, turned
with its site, to a thread-local collector (`structure::collecting_links`) where its driving block lies in the column
being built; whoever makes columns of a world's own blocks wraps the call and adds what it collects with
`BlockWorld::link`: `generate_linked` for a bounded world at load, the streamer's level-0 jobs for an endless one
(a column read from the far cache is generated again for its links alone, only where the world's structures have any).

**Climbing.** Physics knows nothing of blocks, so before each step `voxear_engine::climbing::hold` looks at the
blocks round each Character Controller but those Nav Agents and Block Mobs walk, which climb by their ways (its
feet, its middle, and a little past each side) and says through
`PhysicsScene::hold_character` whether it holds one that is climbed: `climbable`, or a vine, rope or chain, as
navigation reads them. `move_character` then turns the move into a climb (`CharacterController::climbing`) before
carrying and shoves are added, and scripts read a climbing character as grounded, so their own falling speed does
not gather while it holds on.

**Logs, falling trees and saplings.** A log's thickness and the way it lies are its placed state too, set over
its facing with the state byte's top bit (which no other shape sets), so a tree of thin logs, a log chopped thinner
and what a player joining is sent cost no more than whole blocks; a trunk thins and a branch steps aside by
numbering states, never by new storage. What a cut log held up is found in the world as it is
(`terrain::blocks::fell::loose_tree`: logs of the cut log's family, the leaves nearer them than another tree's,
the vines on them) and taken out as ordinary block changes. While it falls it is a second world of blocks on an Obj
of its own (`fell::LooseBlocks`): its blocks stay at their own places, so its tufts and pictures match, and the
renderer draws it turned about its Obj (`BLOCKS_TURNED`, a quaternion on `GpuBlockWorld`), picking its chunks in its
own space and reading its pictures where they rest, as a moving part's are. Only the renderer sees a `LooseBlocks`:
no physics, rays or maps. Its fall is the engine's alone (`engine::trees`), stepped as a pole falls and
stopped by the first of its blocks to meet ground; its drops are `engine::item_drops::ItemDrop` Objs. What lies
loose on a world, its items and its trees still falling, is captured with its script changes as `VXLO`
(`engine::loose_saves`, through `ScriptServices::loose_bytes`): an item by the world it lies on, a tree by the
world it came from, as its turn, its speed and its blocks from the cut by their numbers in that world; so a save
and a player joining get the fall going on where it was, and putting the bytes back replaces what lies loose on
each world named. A sapling is a block; growing it is a short list on its world (`sapling::Saplings`, nineteen
bytes each, captured as `VXSW`). Each stage is the plant at a share of its size grown from its place's seed, so a
stage can be grown again at any time from three numbers and the block changes it makes are those a player's would
be. Grown trees seed by sampling (`engine::tree_seeding`): four chunks of a world a second, each holding a
seeding plant's leaves standing for a tree, scaled by the world's chunks to the few looked at, so a large world
costs no more than a small one; a world growing 48 saplings stops. Leaves wither (`terrain::blocks::wither`,
`engine::withering`) by comparing each chunk with how it was half a second before (chunks are shared, so holding
the last one costs a pointer): only where a log went are leaves looked at, a leaf held while a log is within five
leaf to leaf, so no player-built leaves are ever walked over. Thin logs keep their thickness away from the cube
mesher too: a far ring counts a thin log as the share of a block it fills (`map::far_cells`), and a smooth world
caps a thin log's depth so its surface passes as far from its middle as it is thick (`smooth::thin_log_depth`).

**See-through blocks.** Whether a block is seen through is not a setting of its own: it follows from its
materials. `engine::blocks::resolved` marks an entry `cutout` where any of its faces' materials has a cutoff, and
`BlockFile::faces` hands that to the mesher as `BlockFaces::see_through`. The mesher asks two things of a block
where it asked one: whether it is ground (`is_ground`: it closes corners, is stood on, is triangles) and whether it
hides what is behind it (`hides`: ground not seen through). A face is made wherever ground meets a block that
does not hide it, so leaves keep their faces against leaves and a trunk keeps its faces under them; `buried` and
the sights between a chunk's sides use `hides` too. Drawing needs no second pass or pipeline: `blocks.slang` reads
the face's surface's material and discards under its cutoff inside `terrainShading`, which the depth pass and the
shaded pass both call, so the two agree. The shadow pass has a fragment stage of its own for it
(`blockShadowFragment`), which returns at once for a face that is not cut out and else samples the same picture. A far ring's
faces are made with such blocks hiding what is behind them (`blocks::ring_faces`; their light still passes them), so a
crown there is its outside alone: so far off a leaf picture's clear parts are under a pixel, and the faces within
were never seen but were drawn, about 1.5 ms of the depth pass over a wood. Blocks whose faces join keep theirs.

**Cubes lit once a pixel.** A GPU shades in squares of two by two pixels, so faces a few pixels wide, lit as they are
drawn, light most of their pixels more than once. A world of cubes is lit in one go instead. Its depth pass
(`blockFaceVertex`, `blockFaceFragment`) writes the depth and, in the "block faces" image, two words a pixel: the
quad it shows, and its world with the top 22 bits of its depth. All it asks of a face is whether it is there at that
pixel (`blockThere`: the rings' fade, a cut-out picture, a sheet, small cubes' outline). Two passes over the whole
picture then read that image (`shaders/blocks_once.slang`): **Block surfaces** writes each pixel's normal and roughness
for the passes that read them, and **Opaque (block faces)** lights it. `onceFace` makes from the quad's words the
`VertexOut` the rasteriser would have given there, from where the pixel's ray meets the face, and `depthSurface` and
`shadeSurface` take it from there, so a look is written once for both ways. A pixel whose depth is no longer the
face's is left alone: something drawn since is in front of it.

- **Neighbouring pixels** may show other faces, so nothing there may take `ddx` or `ddy` of a face's values: how a
  place and a sheet's picture change across the screen is worked out from the face (`onceDx`, `onceUvDx`).
- **Two programs** for each pass: one for faces at rest, swayed ones and sheets among them, which is nearly all, and
  `blocks_once_moving.slang` for the parts that move or hang and worlds drawn turned. More of them cost more, as a
  pixel a program passes over still takes its turn.
- **Lit as they are drawn, as before:** smooth worlds, a view through a Portal, the wireframe view, and a worn shader
  pack with surface programs or that reads surface ids. `ViewOptions::block_faces_once` off draws every world so, to
  compare; a test in `tests/blocks.rs` does.

**Dungeons.** A structure with a `[dungeon]` section (`voxear_terrain::blocks::dungeon`) is planned once for each
site and kept, by a key of its settings, the generator, the world's corner and lowest block and the site
(`plan::cached_layout`, a cell per key so threads asking at once plan it once); every chunk column it reaches then
builds only its own part. Planning (`plan`) reads the land a tile of 4-block readings at a time as it asks (`Land`),
sites the entrance from it (a rise of 12 blocks within 8 for a cliff gate, a 20 to 40 degree slope for a temple
door, level ground for a sinkhole), lays each floor's graph (a fixed grammar per size: threshold, two ways round
to a hall, two on to the end, loot off the side rooms, a shortcut home) turned the way the land is highest, pushes
spaces apart where their heights meet, then solves one number: the first floor's level, the highest that leaves
`cover` blocks of land over and round every space, every floor's levels fixed below it. Spaces that may be left out
and would need the floor far deeper are dropped. Passages are routed on a 2-block grid round the spaces their
heights meet, under-covered cells dearer, and stair along their middle lines in half blocks. Building (`build`)
fills a grid of the columns and a margin of two: carving first (each space's air by its kind, its wall wandering
by whole-number noise, vaulted or domed roofs), the walls dressed from the carved rock alone, then each space's
built stone (`rooms`, from `pieces`: columns, pointed arches, balustrades, statues, monoliths, obelisks, thrones,
reliefs), the ways' floors and ribs, the entrance, then wear (ruin, cracked, mossy, vines) read off the grid before
any of it changes, and lights. Every step reads only a block's neighbours, so a column built alone is what it is
among its neighbours. Scripts read the layouts as JSON (`engine::dungeons`, `Dungeons` in C#), as does
`vox editor call dungeon.layouts`. Towns are read the same way (`engine::towns`, `Towns` in C#, `towns.near`):
`structure::towns_near` finds the sites near a place, kept out as `dungeons_near` keeps them, and lays each out
with `Town::layout`, whose parts now keep their kind of house and the block outside their door; each building's
floor is the generator's ground at its middle. `WorldStructures::sources` keeps the files each structure and its
town's pieces were read from, so a building names its `.structure` by GUID. World layers are not looked at. A dungeon placed in a dimension of its own (`DungeonPlace::OwnDimension`, the
default) is only its gate in the land, and the rest is built in a world of rock of its own (see
[Dimensions](#dimensions)).

**Plants a Block World grows.** A Foliage under a Block World with a `grow` section has its plants worked out from
the world's ground rather than placed. Where they stand is pure data, in `voxear_terrain::blocks::grow`: a rule
(blocks, climate and height ranges, steepest slope, spacing, separation, chance, patches, seed) asks the shared
placement grid (`generate::structures::Placement`, one try a cell, whole-number hashes) for the tries in one chunk
column, and keeps those whose highest block under the open sky is ground the rule likes. A column is read alone,
its slope from its own blocks, so it grows what it grows among its neighbours, and the plants are the same on every
machine. They are grown from the ground as made (`BlockWorldAsset::base`), never from what was built. The engine
(`grown_plants`) keeps each column's plants on an Obj of its own under the world, unnamed and in no scene
(`GrownColumn`), carrying the Foliage's mesh, distances, trunks and layer: the renderer and physics build a Foliage's
plants whole whenever its list changes, so a list a column keeps them from building anything again as columns come
and go. Only columns within the Foliage's draw distance of the viewer have plants, eight made a tick, nearest
first, a column's highest blocks read once for every Foliage that grows on it. Where the draw distance passes the
world's own blocks, a column under a coarser ring that shows (`BlockWorld::far`) is grown from the generator's
heights instead (`grow_far`, `generate::surfaces`): the same tries, the same tests on the tops its blocks would
have, so the same plants wherever the ground is a plain height, each stood no higher than the ground of the ring
showing and the next out, and grown again from its blocks once they are made. Each plant remembers its block; when the faces of that block's chunk are made again, the column's
plants are checked against the blocks and those whose ground changed are marked gone, a bit each, and unmarked when
it is put back. So nothing of them is saved or sent: whoever has the blocks has the plants. A plant a script takes
away shows as a bit the engine did not set; it is kept on the Foliage's Obj by column and number (`CutPlants`), put
on again whenever that column's plants are made, and written after the blocks' changes (`VXCP`) that saves and
joining players carry. A Foliage on a heightmap Terrain grows by the same rule (`voxear_terrain::scatter`,
engine `terrain_plants`): the same placement grid over each terrain tile, kept where the ground's height over the
sea, its slope over a spacing each way, the climate and a hash against the named surfaces' share all allow; each
tile's plants on a hidden Obj under the terrain (`TerrainPlantTile`), scattered again only when the `Arc`s of its
heights' and shares' tiles change, so an endless window keeps what stays in it. The starter plants
(`voxear_render::StarterPlant`) are box models of cubes made by code, written into a project as it picks them.
Past where plants are drawn they show as blocks. The streamer has one hook for anything a generator builds
beyond the near chunks (`stream::FarBuilt`, a list on `BlockMaking`): each says a stamp, the first ring it is
built into, and builds into a far tile with `FarTile::add`. Tiles are cached on disk bare and built into as they
are read, so the cache never depends on what is built; rings below the far view's first are real chunks, so
there the bare tile and the built one are made from heights and their difference is put into the chunks. The
list is no part of `BlockMaking::same`: when its stamps change, every coarse column from the first ring built
into is marked stale and made again while the old shows, and a column that comes back made under an older stamp
stays stale. A Foliage's wood (`grow::Woods`) is one such: per far column, the rule's tests on the tile's own
top block, height and slope, its climate asked in one batch, kept with the chance a column of that size holds a
plant. It starts at `Woods::first_past(draw distance, view distance)`, and the engine grows the Foliage's own
plants only on rings inside that, so the two meet with no gap and no overlap however the rings are snapped.

Plants too small for a wood colour the ground instead where they are too far off to be drawn (`grow::Cover`): the
engine takes each growing Foliage's colour from its box model and how much side it shows per square metre from its
mesh's box and rule (`grown_plants::covers`), and each tint point keeps, in the fourth bytes of its two tints, the
plants' colour and that amount where its rule grows them, the share of the point in their patches far off
(`tints::cover_of`). The renderer flags the tops of the blocks they grow on (`TERRAIN_SURFACE_COVERED`) and lays the
colour over them as the plants fade out, as much as they would hide seen from the camera: their footprint from above
and their side along the ground (`blockCovered`), a little lighter than their model (`BLOCK_GRASS_LIT`) as they are
seen lit. A world's ground cover counts as well, everywhere its blocks grow it: each kind's colour is its model's
(`GroundCoverLook::color`), its amount its density by its mesh's side to a block, and it thins over the last two
fifths of its draw distance (`groundCoverGrow`). The ground takes the colour over one fade for them all, each cover's
counting as much as it covers (`cover_fade`), so a few bushes drawn far off do not hold back the grass's. Under any of
them the top is shaded by how thick they grow (`BLOCK_COVER_SHADE`), near and far. Past where they fade, while the top
is cut into small cubes (`blockCubes`), that share of its small cubes (`BLOCK_GRASS_CUBES` by thickness by how far
faded) stand at the face in the plants' colour and the rest sink a small cube at least, so the clumps give way to a
field of cubes. Where the small cubes shrink under a pixel, or the world has none, cells an eighth of a block across
stand in the same share (`blockGrassCell`), and the field gives way to the flat colour as those shrink too, in patches
half a block across a little lighter or darker (`blockGrassPatch`) till they shrink as well. The foot of a side face
over covered ground, as far as its corners are closed in (`BLOCK_RISER_COVER`), takes the colour as the plants on the
step in front would hide it, so a stepped slope past the grass is not striped with bare sides.

Plants' shadows go by tier. Mesh plants cast through their LODs, a simpler one for a plant (`cull.slang`); voxel
impostors walk their grid toward the sun; pictures cast none. Each Foliage's shadow distance says which may, and
`FoliageMotion::shadow_budget` (`[foliage] shadow_budget`, 4096) how many do: after gathering, the plants past it
farthest from the camera lose their shadow (`keep_nearest_casters`), the frame's own one by one and those the GPU
makes a job at a time, by its chunk's middle.

A rule may keep its plants near something (`grow::Near`). Near another Foliage's plants: the engine finds the
world's other growing Foliages by the model each draws (`GrowData::near_plants` names models) and puts their rules in
(`Near::plants`, what those keep near to themselves left out); `near_sites` asks each for its tries round the column,
by its grid, chance and patches and, on generated ground, the climate and height over the sea it likes, in one call
to the generator, and a try is kept within `within` metres of one. That needs no blocks, so near ground and far
ground agree; it does not ask what block a tree would stand on or how steep, so a few plants keep near a tree that
never grew. Near a block: `Tops`, a column's highest blocks, keeps beside the ground to grow on the highest block of
all, leaves and vines too, and a try is kept within reach of one of the rule's blocks among them, the column's own
alone. The ground to grow on looks through leaves and vines (`is_canopy`: a vine, or a block that is bushy, seen
through or swaying), so plants stand under a tree of blocks and never on its crown.

**Runtime editing.** A script's edit (raise, crater, flatten, paint, holes, grass, stamp: `voxear_terrain::runtime`) is a
small command applied straight to the tiles it reaches, the layer stack left alone, with nothing but sums, products,
square roots and smoothsteps, and heights set to whole steps of 1/1024 m: the same edits make the same ground on
every machine, so a networked game sends the edit rather than the ground. Physics and drawing follow the new tiles
by pointer, as they follow the editor's. Each edited terrain keeps the ground as built and its edits since
(`TerrainEdits`); a save of the scene, or a player joining, is given the smallest of three forms: the edits one by
one (about 20 bytes each), each changed tile as how it differs from the one built (heights as steps from what their
neighbours foretell, shares and grass XORed, split into byte planes, then zstd), or the two mixed a tile at a time
(`write_mixed`): a tile goes as its changes where they take fewer bytes than its share of the edits reaching it, and
the edits that reach any other tile are kept. Reading it replays the kept edits, then puts each listed tile back as
built and changes it as it says, so a kept edit spilling onto a listed tile leaves nothing behind. The game sends
each edited heightmap terrain's bytes to a joining player in the level's (or dimension's) edits, before its blocks'
`EditsDone`, as pieces of 16 KB whose world number has its top bit set (`game/net_dimensions.rs`); the player's
machine gathers them, gives the terrain the stamps they name, and loads them. Still to come: voxels dug in the same
record, LZ4 for streaming from disk, and joiners sent the nearest first.
A stamp edit names its picture or mesh by a `StampKey` (the asset's GUID, and a mesh's name within its model
hashed), which every machine's content resolves alike; the engine gives the terrain the key's greys before it applies
the edit, and before loading saved edits it lists the keys they name (`runtime::stamps_in`). Its turn travels as a
cosine and sine made from a facing with one square root, so no machine works out a sine of its own.

```csharp
Terrain.HeightAt(position);                                   // asking
Terrain.Crater(hit.Point, radius: 3f, depth: 1.2f, Dirt);     // easy
Terrain.Apply(TerrainEdit.Flatten(at, 4f, floor));            // advanced
var edits = Terrain.CaptureEdits();                           // for a save, or a player joining
```

## World building

*Implemented: world layers, Ground Fit, Streams With Ground, Roads and Area Fills, placing prefabs, walkable models,
painted maps, World Areas and Routes.* The plan is in [research/world-building.md](research/world-building.md). A world of blocks without end is generated
first and crafted on top, without storing blocks for what is placed.

**World layers** (`voxear_terrain::blocks::world_layers`). A `WorldLayers` holds every layer of a world in the world's
own blocks, sorted by priority then id, and indexed by the 32-block chunk column each reaches (`FitLayer::bounds`:
footprint, margin, slope out and a block). It rides on `BlockGenerate::layers`, a runtime-only `Arc` that compares
as always alike, so a world differing only in layers counts as the same world and nothing is made anew. Per column,
`WorldLayers::shape` gives the ground's new top from the generator's, each fit in turn taking the last one's ground:
levelled inside footprint and margin, then clamped to within `d` blocks of the level `d` blocks out, so the slope out
is walkable by construction. `shape_column` writes it into a column's chunks after the ground, water and clearing
of loose rock and before structures; `far::shape_tile` writes it into a far tile's runs as it is taken
(`far_tile_kept`), so tiles stay on disk without layers. Structure sites that meet a layer's reach are left out
(`keeps_out`), and grown plants within a fit that clears plants (`clears_plants`). Hand edits stay differences from
the ground with its layers.

**Making again only what a change touches** (`BlockStreamer::update_from`, `relay`, `remake`). When the layers'
hash changes and nothing else does, `WorldLayers::changed_columns` (fits added, gone or changed, by id, at their old
and new bounds) marks those columns stale at every level. A near column is made again in the background; when it
comes back its hand edits are taken as a difference from its old base and put on the new one, and it and the
columns round it are meshed again while their old faces stay drawn (`redrawing`). Jobs carry the layers' stamp
(`made_stamp`), and one made under older layers is made again. The map takes the layers and the columns they
changed. Navigation follows the replaced chunks by pointer.

**Ground Fit** (`voxear_engine::ground_fit`). The component's footprint (boxes and an outline in the Obj's own
space), mode (the structure's `GroundFit`: Leave, Foundation, Flatten, Cut), level (the Obj's height or a point in
its space, plus Sink), margin, slope out, Fill and Top (`.block` GUIDs, numbered by the world's palette) and priority
become a `FitLayer` per world each frame (`layers_of`), the `WorldLayers` made again only when the fits' bytes
change (`KeptLayers`). A fit's id is the hash of what it is, so a moved fit touches where it was and where it is.
`HiddenLayers` leaves them out (the Scene view's Bare Ground). `landing` sets an Obj down on the ground made without
its own fit, for placing and `ground_fit.land`.

**Roads and Area Fills** (`voxear_terrain::blocks::road_layer`, `voxear_engine::roads`). A `RoadLayer` is a line of
points in the world's blocks with a width each, a `Palette` (a weighted mix picked by a stable hash of the column,
or a pattern of mix entries by along and across), an edge and kerb, and either no grade (laid on the ground) or a
grade: its top a straight line between its points' heights, climbing at the grade from the lower point where they
are steeper. `RoadLayer::shape` finds the nearest point of its line (past the ends it stops square) and gives the
column's top, block and whether it is road, edge or eased out. `WorldLayers::of` keeps fits and roads, fits first;
`road_column` turns a road column into a `Shaped` with what a road adds: a tunnel (`open_to`, `roof`, the ground
over it kept as the layers before made it, `over`), a bridge deck and piers (`hollow`, `pier`), a kerb (`raise`),
canal water (`water`) and slab steps (`half`, from `BlockGenerate::halves`). Far off only the road's top shows, and
over a tunnel the ground. An Area Fill is a `FitLayer` with a palette, levelling or following the ground
(`FitLayer::follow`). The Road component keeps points in its Obj's space and blocks as `.block` GUIDs; `nearest`
answers `Roads.Nearest` through the scripts' `WORLD_ASK` call and `roads.nearest`. In the editor `RoadHandles`
drag points onto the ground without the road (`ground_fit::ground_under`), set widths, add and take away points, and
snap an end onto another road's middle.

**Placing prefabs** (`voxear_engine::prefab_placing`). A prefab's root `Placement` gives its footprint (size across
and along its front, centre), its front's turn and its door. `line_up` walks a road's line by arc length, a side at a
time, picking candidates by weight from a stable hash of the seed, side and count (not the one just placed where
another can be had), standing each its half depth plus a jittered setback past the edge, turned so its front faces
back across the road's normal, and steps a metre on where its footprint meets one taken (oriented rectangles apart
by their sides). `scatter` tries one place a cell of a grid sized by density, inside the outline and clear of the
rest. `taken` gathers the footprints of Placements and Ground Fits. The editor's `place.*` calls make each as a prefab
instance landed on the ground without its own fit (`ground_fit::landing`, else `ground_under`), each an `Exists` step
folded into one (`History::group_since`). The `PrefabBrush` component drives the Scene view brush
(`editor::prefab_brushes`): dabs every three quarters of a radius scatter into a circle, skip ground steeper than its
limit (from the bare ground a metre either way), scale and lean each; Shift takes away the brush Obj's children
within the radius; Single places one, turned by R. Scripts reach a prefab's Placement through the services
(`ScriptServices::prefab_placement`), and `Placing.LineUp` and `Placing.Scatter` ask `WORLD_ASK` where and make the
prefabs themselves on the ground under a block ray.

**Walkable models** (`voxear_engine::walkable_models`). The still colliders of Objs marked Walkable (not doors) are
sampled half a block apart over each triangle (`acoustics::shape`), and each cell a sample falls in is stamped as
`MODEL_BLOCK` (a number no world uses, which the walk table takes as whole ground) into a copy of the world's chunk,
for navigation alone (`for_navigation`, used by `navigation::update` and `nav_of`). Stamped chunks are kept by the
world chunk's pointer and a hash of their cells, so a block change elsewhere or a model unmoved keeps them, and
navigation, which rebuilds chunks whose `Arc` changed, rebuilds only those a model came to, left or moved in.

**Box models without skin.** A box model of one bone and no clips is prepared with its part unskinned
(`BoxModel::prepared`): its vertices are built at rest in model space, so it is drawn as a still model is, its bone
kept for attachments and its vertices' weights kept for what reads them.

**Painted maps** (`voxear_terrain::generate::painted`, `voxear_engine::map_painting`). A `PaintedMap` keeps 64×64
tiles of `f32` only where painted (`NaN` unpainted), 8 m a pixel for land and height and 4 m for biomes, in the
generator's own metres; `PaintedMaps` holds the three, a version counted at each change and the boxes the last 256
changes reached. A world's maps sit behind a `Painted` handle (`RwLock<Arc<PaintedMaps>>`, known by an id from the
world's GUID), kept by Content and written to `<world>.maps`. The engine puts the handle on `BlockGenerate::painted`
(compared alike, as layers are) and on a copy of the world's `WorldBiomes`. `cells::source` gives it to every
Landmass and Painted Map node of the world's own wrapped generator, keyed by the handle's id, so a stroke compiles
nothing again: `Landmass::shaped` adds painted land to `across` before the coast curve and to the coast's height,
and painted height to the share and the relief before the crags, erosion and gullies read it; `WorldBiomes::index_at`
takes the painted biome first, at the nearest pixel of a place moved by noise. The streamer compares the handle's
version, marks the chunk columns the changed boxes reach (a column round them besides) stale at every level, and
folds the version into each job's stamp; far tiles are named by the hash of the paint over them, so a painted tile is
another and the unpainted one stays. Ground Fits, roads and brushes land on the world's own wrapped generator, so
they see the paint, the rivers and the biomes' land. A stroke is one `Edit::Painted` step (the maps before and after).

**Streams With Ground** (`voxear_engine::ground_streaming`). The streamer keeps the near columns made and let go
since it was last asked (`take_moves`); `blocks::stream` puts each world's into `GroundMoves` every frame. While
playing, `Game::stream_with_ground` takes away the Objs standing on a column no longer made that had stood on made
ground, and those to keep for later that never did but stand more than four columns past the near window round every
place the world is made from (`WorldMoves::far_off`, from `near_from`), as a town of the scene far off: Keep For Later captures the Obj and its children as a scene (`scene_file::capture`) with their Ground Fits
and places, which go on shaping the ground (`kept_fits`), and spawns it again when the column is made; Destroy
destroys it. Behaviours are told through the `GroundEvents` entry (`OnGroundUnloading`, `OnGroundLoaded`; native
API 96). Records are not yet kept in a game's save. Each world's columns made and let go are also noted in
`UntoldColumns` as they come (`note_columns`), so those made behind a loading screen are kept too, and told to
scripts once a frame while playing through the `ColumnEvents` entry (`Blocks.ColumnMade`, `Blocks.ColumnLetGo`;
native API 97); in the editor they are dropped. `Blocks.IsMade` asks `blocks::made_round` in the dimension
scripts ask of.

**Worlds of a set size, streamed** (`BlockEndless::size`, `edge`; `generate::nodes::WorldEdge`). An endless world
can be given a size in blocks from its corner and an edge kind. Sea and Cliffs are the generator's own ground:
`cells::source` wires a World Edge node between whatever feeds the Output's Height and the Output, before the
rivers (so they run off into the sea), its box in the generator's metres from the world's position; its Inside
output multiplies every biome's land mask, so pillars, arches and overhangs stop at the coast. Sea eases the ground
down to a bed under the sea level over the edge width with a smoothstep (keeping the land's coast where it is low
enough), Cliffs raises it in three sheer faces with ledges, both with the edge wandering by integer-hashed value
noise. Because it is the generator, columns, far tiles, structures, the map, `bare_ground` and sea routes all agree,
and the source is cached by a key that folds the edge in. Nothing is a limit instead: `BlockEndless::limit` clips
`column_chunks_within` on both sides (it clipped only the high side for worlds of a set size before), and far tiles
are cut with `FarTile::keep_within` as made, after anything is built into them, and in the map; a tile wholly past
the edge asks nothing of the generator. Far tiles' `MADE_AS` went to 6. A set size has no upper bound but 2^30
blocks; only what is near is made or kept, so its cost does not grow with its size. Flat ground past
`MOST_ACROSS`, or with Streamed ticked, is turned into this by the Inspector (`block_props::stream_flat`): a
`<world> Flat.worldgen` of one Constant node at the ground's height is written beside the world and the world
becomes generated by it, streamed, its size its Ground Size, Nothing past the edge, its lowest block 0; generated
ground with no biomes takes the file's Top, Under and Base blocks, so the ground is the same.

**World Areas** (`voxear_engine::world_areas`, `voxear_terrain::blocks::area_layer`). A `WorldArea` is an outline in
its Obj's space or a number painted on the world's Area map (a fourth `PaintedMap`, 4 m a pixel, in `.maps` version
2, which still reads version 1), an optional height range, a priority, No Structures, and tags: each an Area Tag data
asset (the built-in `Voxear.AreaTag` Definition) with a data asset of any Definition. Tags and route kinds are data
assets, as Tool Kinds are, so no asset kind was added and pickers list them by Definition. `world_areas::at` and
`value` answer scripts (through the `ask_world` script service, which lends the content) and the editor; `value`
falls back on `AreaDefaults` (a flat list of tag, data and optional biome, the biome's entry first). For the
generator, areas that say anything of structures become `AreaLayer`s in the world's blocks, carried in
`WorldLayers` as `WorldAreas` beside the fits and roads (with the world's `Painted` handle, origin and block size)
and folded into the layers' hash, so `changed_columns` remakes the areas' bounds, grown by two chunks, and painting
the Area map remakes the stroke's columns as any paint does. Structure placement gains `within` and `never_within`
(Area Tag references in the file, resolved to GUID numbers in `Placement::tags` as the world is resolved); a site
is tried against `WorldAreas::allows` after `keeps_out`, the ground asked only when an area has heights. The far
rings' structures go through the same build, so they agree.

**Routes** (`voxear_engine::world_routes`). A `Route` is points in its Obj's space, a kind (Road, Sea, Air, or
Custom with a `Voxear.CustomRouteKind` data asset), a width, one way, a sea route's draught and shore distance, and
On Map; a `RouteStop` holds a data asset. `graph` builds a `Graph` per kind, cached by a hash of the routes and stops
in the dimension seen from: each route's points as nodes joined in turn (one way where it says), points of two
routes within half their widths plus 2 m joined, an end near another route's line joined onto it by a node put on
that segment (nodes put on one segment are joined among themselves in order), and each stop joined onto the nearest
route within 24 m. Every Road is a route of kind road, its widths in metres. `find` joins its two places onto the
nearest routes and searches with A*; the stops passed are those joined at a point of the way. `along` gives a place
by distance, as C#'s `RouteWay.At`. `lay_sea` searches the generator's own ground (`ground_generator`, with painted
maps) on a grid of 16 m or coarser, at most 384 cells a side round the two places: water at least the draught deep,
distance from land by an eight-way distance transform, A* over clear cells, the path pulled straight where it sees
over clear water, its ends joined to the places. `aground` samples a laid sea route every 8 m between its ends,
cached by its points, place, draught and the painted maps' version. The Scene view draws areas tinted by their
first tag and routes by kind, red where aground (Gizmos ▸ Areas and Routes); the map overlay draws routes with On
Map. The road handles also edit a Route's points and a World Area's or an Area Fill's outline, as a loop.

## Heat *(implemented: the temperature field, the clock, Heat Sources, Zones and Bodies, hot and cold blocks)*

Every place has a temperature, in °C, and things there warm and cool towards it: food cooks and freezes, and
characters feel the cold. All of it is sums and products, so every machine in a networked game agrees.

- **The field** (`voxear_engine::heat::sample`, `heat/field.rs`): a `HeatSample` is the climate, from the first
  world of blocks' generator that reaches the point (`WorldGen::climate`, given each frame by `heat::prepare`) or
  the level's `Climate` lapsed with height; what the time of day adds (`day_curve`, coldest at five and warmest at
  three, smoothsteps, scaled by the Climate's swing and by dryness); shelter, five upward rays through the block
  worlds, the share that meet ground times how much rock is straight overhead, drawing it to the deep ground's
  temperature (water's in water); Heat Zones in the order they were made, each setting or adding by how far inside
  it the point is; and what is near: the hottest and the coldest of Heat Sources, short-lived `Burst`s, lava under
  or below (`water::sample`) and hot and cold blocks, each faded by `1 - smoothstep(d / reach)`.
- **Hot and cold blocks:** a `.block`'s `heat` (`BlockDef::heat`, `BlockHeat { celsius, reach }`, reach at most 16
  m) is kept by each world as `Resolved::heat` by block number. `HeatWorld` keeps each chunk's hot and cold
  blocks as a list beside the `Arc<Chunk>` it was read from; holding the `Arc` makes a change copy the chunk, so a
  pointer that differs is a chunk read again. A chunk whose palette holds no hot block is never scanned.
- **The clock:** the level's first `Climate` has the time of day, which `turn_clock` moves while playing and which
  turns the first Directional Light where it says (`sun_rotation`, drawn only, so it may use the sine).
- **Heat Bodies** (`heat::update`, on each fixed step after physics while playing): a `HeatState` beside each
  `HeatBody` keeps its temperature, the place's (looked at every 0.2 s), each change's held seconds and whether
  it happened, and how it feels. Temperature moves by `delta / (warms_in + delta)` of the way each step. What is
  due goes in a `HeatDue` resource; the game (`Game::make_heat_changes`, after the engine's tick, since only it has
  prefabs) makes each change's prefab in its Obj's place under its parent, starting it as warm, destroys the Obj,
  and tells scripts.
- **Scripts:** natives `heat_sample`, `heat_add` and `clock_value` answered through `HeatHooks`; Heat Body, Heat
  Source and Heat Zone through `ComponentKind` 22 to 24; changes and feelings as `HeatEventData` through the
  managed `heat_events`, raised as `HeatBody.Changed` and `HeatBody.FeelsChanged`. Native API 82.
- **Editor:** `heat_props` shows the four components, a Heat Body's changes as a list whose length is a number;
  the block Inspector's Heat section; and the Scene view's Heat shading (`editor/heat_view.rs`), a grid round the
  camera looked at a few hundred places a frame and drawn as tinted squares with the gizmos.

## Maps *(implemented for block worlds: tiles, drawing, the Map and Map Marker components, UI elements, knowledge; other terrains planned)*

A map is a small model of a world of blocks: a slab of the ground cut out round a point, seen turned and tilted,
as a minimap on the HUD or a map opened over the game.

- **Tiles** (`voxear_terrain::blocks::map`): a `MapTile` is 32 by 32 `MapColumn`s of one level, as the far view's
  levels are (level L's cells are 2^L blocks). A column is its ground's top, its top block and the two layers under
  it with their depths, the water over it, and up to two `MapPiece`s standing free of the ground. `map_tile(ground,
  level, at)` makes one on any thread from a `MapGround`: `Made`, a world without end, whose tile is the far view's
  (`far_tile_kept`, so levels 3 and up share `.voxear/FarView`) with every change put in, exact at level 0 and by
  shares coarser (built from an eighth, dug past a half); or `Held`, a world whose chunks are all held, read from
  its blocks; or `Heights`, a heightmap Terrain where the scene has no world of blocks, a column a cell at its
  middle (`heights_tile`: its top the height's cell, its blocks the surface with the largest share counted from 1,
  none past the edge or over a hole), its palette made by the engine from each surface's material
  (`Content::material_colour`: the colour times the colour picture's 8×8 average, as light). `MapColumn::of_runs`
  is the one place runs become a column. Before the changes go in, a `Made`
  tile takes what stands on its ground: the generator's structures, built over the tile's chunk columns at once
  into a list of blocks (`structure::build_over`, the builder the chunks use, so a map and the world agree), out to
  level 3. Past level 0 they are stood as they look from above (`stand_built`): a cell is built up where three
  eighths of its columns of blocks are built on, to their mean height, their top block as deep as it lies on
  them and their walls' block under it, and such a column is `layered`, which the shader reads from bit 16 of
  its depths to draw its sides as its layers are rather than in its top block's colour. And the plants the world grows (`MapGround::growing`, a `Woods` a kind), each stood where `grow_far`
  puts it while it is a cell across, as the far view's woods past that.
- **Structures' sites** (`structure::looks`): building a chunk column, or a map tile, looks for each structure's
  sites only as far as they can matter there: its own reach, and for each structure listed after it, as far as
  that one is looked for and then as near as the two may stand. Trees, listed last, are looked for a crown's
  width off rather than as far as a dungeon reaches under the ground, which is most of what a column with
  structures costs to make. The sites are worked out a region of 8×8 chunk columns at a time (`REGION`,
  `region_sites`, `sites_within`) over the region grown by those distances, as a column inside it would have, and
  kept (`REGIONS`, each worked out by one thread while others asking wait, all let go past `REGIONS_KEPT`) by every
  structure's key, how far each looks, the world's layers and where the region is; a column, a far tile's area or a
  map tile then builds only the kept sites reaching it (`build_in_regions`, `build_site`), each once though it lies
  in two regions' lists. Before, each column asked whether the ground fits about every site in its own window: a
  quarter of a million sites a column in a world of 64 structures, to build fifteen, 455 ms of a 474 ms column.
  Now a region takes about 3 s once, and a column 2–20 ms. The key the fits are kept by hashes a world's biomes by
  their definitions and blocks, the regions by their id and the painted maps by id and version (`biomes_key`): it
  wrote them out whole, the generator and every painted pixel with them, a sixth of a second a column. A test
  builds every column across a region's corner both ways, one column at a time and from regions, and finds them
  the same block for block.
- **Drawing** (`voxear_render::map`, `shaders/map.slang`): a map keeps a window of columns, a power of two cells a
  side, each at its place modulo the side, in a buffer on the GPU alone, written through a staging buffer as tiles
  come (`write_map_tile`); beside them, the highest block of each 8 by 8 cells and of each tile. The fragment shader
  walks each pixel's ray through the cells, stepping over a group none of whose columns reaches up to it, and shades
  what it meets: tops with the corner shade blocks have, sides by their layer, water by its depth, a short walk
  towards the lamp for shadows. It reads no textures and none of the frame's buffers; its push constants point at
  its own. A map is drawn into a kept image of its own before the UI pass, which samples it as any picture, and
  only on frames where its `MapDraw` or its columns changed. `MapCamera` is the one camera both the shader and the
  CPU use, so a marker stands where the ground under it is drawn.
- **The game's maps** (`voxear_engine::map`, `Maps`): each frame, for every map view in the screen's UI
  (`voxear_ui::map_view`, the `Minimap` and `Map` elements), it keeps what the world's tiles are made from, marks
  the tiles a change lies in to be made again, asks for the tiles the view's window needs on the terrain's threads,
  nearest first, writes those that came, and asks the renderer to draw. A tile that comes made from older ground
  is kept as it is unless a change lies in it (`KeptGround::changed_since`): a world streaming round the camera is
  another ground every frame, and none of that changes a map. When the game's UI starts afresh, as it does when
  play stops in the editor (`Game::reset_ui`), the maps let go of everything they had on the one before
  (`Maps::leave_ui`): each Map's document, the input maps and the pointer an open map held, and its views' windows
  in the renderer. A Map whose minimap is no longer on the UI it is asked to show on is given a new one. A map opened large hears the pointer: a
  drag moves it over the ground, as the middle button does, a drag with the secondary button turns and tilts, the
  wheel zooms, a level at a time past a factor of two. While a Map's map is open, `sync_huds` reads the gamepads
  (`hud::PadSteer`: sticks past a dead zone, triggers) and `show` steers that view by them (`steer_by_pad`) where
  its settings let the pointer. Where the maps show **Explored, As Last Seen**, `Maps::remember` keeps each tile's
  columns as they were when last within the explore radius, column by column, and the tile is written from that,
  counted into what says it must be written again. A view
  looks at the ground under what it follows (`ShownMap::ground`), not at how high that is, so the ground is where
  the arrow is though the camera flies. A view its ground covers (`cover`, a minimap) draws all its window's
  ground, 110 cells to each side, and shows the middle 46 of it at its fill: the rest is there for the corners of
  the view, which look further off the lower the ground lies. Where even that does not reach, `covers()` brings
  the camera nearer.
- **Components** (`map::parts`): `Map` puts a minimap and a map on the screen in a document of its own and opens
  the map by an input action, freeing the mouse and leaving on only that action's input map; `MapMarker` marks its
  Obj. Both are saved in scenes and prefabs as `[obj.map]` and `[obj.map_marker]`, and shown in the Inspector.
- **Knowledge** (`voxear_terrain::blocks::map_known`, `map::known`): a `MapKnowledge` is ground seen, a bit for each
  8 m square, and layers of news, a value and when it was heard for each 32 m square, by regions of 512 m. It is
  never read from the world: scripts write it. The world's `MapKnown` holds any number by number, the one the maps
  show, and each layer's colours; as a tile is written to a view, ground not known becomes paper, which the shader
  stands at the slab's lowest ground, and news tints its column. Bytes are runs, compressed; `merge` keeps the
  newer news; `changes_since` writes only the regions changed since a stamp.
- **The look** (`voxear_ui::map_view`, `map::hud`): a map view is built with its parts, each of a class the default
  sheet colours, and each part's sizes kept as a style whose design pixels (for a screen 1080 high) are scaled by
  the screen's height (`Ui::size_map_view`). The engine writes what the parts say each frame and draws what a sheet
  cannot: markers, the mark of what the maps follow, and the compass, a disc lying on the ground as the map's
  camera sees it.
- **Steering** (`map::scripts`, `MapViewWish`, `MapViewSeen`): scripts hold a map view by its element's number, a
  Map's own two among them (`Map.views`). What a script asks of one (turn, tilt, zoom, where it looks, settings by
  name) waits in the world's `MapScript` and is done the next time the view is shown; how it was seen, with the
  tiles its window held, is left there for scripts to read, so `MapViewSeen::place` finds the ground under a point
  of the view by walking the same columns the shader does.
- **Scripts**: no native entries of their own. `Map` and `MapMarker` answer through `kind_value` and `kind_text`
  (`ComponentKind::Map` = 20, `MapMarker` = 21), every map's settings, placed markers and knowledge among them
  (`map::scripts`, `MapScript`); a map view's settings go through `ui_set_string`.

```csharp
Map.AddMarker(town, MapIcon.Town, "Oakrest");                 // easy
Map.Follow = player;
var pin = Map.AddMarker(place, MapIcon.Camp, "Old camp");     // a place, to move or remove
MapKnowledge.Shown.Paint(Threat, dungeon, 150f, 0.8f, today); // what this player's map was told
var news = theirs.ChangesSince(stamp);                        // advanced: a map for each player, sent what is new
```

## Navigation

`voxear_nav` holds what is not the ECS: places, searches, and later agents' steering and the baked mesh. It
depends on `voxear_core` and `voxear_terrain` and has no GPU, so its tests build and run on their own. The
engine's glue is `voxear_engine::navigation`.

### Worlds of blocks *(implemented: places, regions, searches, builds; used by Block Mob)*

- **Places** (`blocks::places`). A place is a block whose feet are in it: the block under it can be stood on (not
  a fence or a wall), nothing of ground is in it, and the block over it is not water. A place keeps five bytes:
  its height in its chunk, the clear blocks over its floor (up to 31), its floor's top in sixteenths (a slab lying
  low is 8), its area and its kind: standing, wading, swimming (the top of water too deep to stand in) or in a
  shut door (its room counting the door open). A chunk keeps its places column by column, about 5 KB
  for a chunk of surface. Places are made from a chunk's blocks, the top layer of the chunk under it and the chunk
  over it, through a world's **walking table** (`blocks::walking`: what each block number is to something
  walking, made once from the world's `BlockFaces`), its palette read once a chunk.
- **Steps are not stored.** A step from a place to the column beside it is worked out as it is walked, by the
  walker's own rules (`Walker`: height, step and drop in sixteenths of a block, and whether it swims, opens
  doors and jumps): the highest place there whose feet are within a step up and a drop down, with room for the
  walker over the higher floor in both columns, of a kind it may be in. Cornerwise steps are on the level only,
  with both columns beside on the level too. A jump (`jump_step`) crosses a gap of a block or two to a place near
  the walker's height. So one set of places serves every walker, whatever its size and whatever it does.
- **Regions are kept for the walker of each height that does everything** (`Walker::class`): a coarse way
  never misses one it could take. A walker that does less and finds no way inside the regions a coarse way went
  through looks again over every place, as far as it may.
- **Regions and the coarse graph** (`blocks::regions`). Each chunk's places are gathered, for each walker kept
  (one, two and three blocks tall), into regions joined by steps that go both ways inside the chunk. A step one
  way only (a drop) makes an edge between regions of a chunk; a step out of a chunk makes one to a region of the
  chunk beside it. Each edge keeps where it is crossed.
- **Searches** (`blocks::search`). A way in one region is an A* over places, eight ways. A longer one is first an
  A* over regions, each entered at its edge's crossing, then an A* over places kept to the regions that way went
  through. A way longer than `refine` chunks is found place by place only for its first part (`Continues`). A
  goal with no way to it, or past the ground that is made, gives the way to the nearest place (`Partial`). Search
  state is kept per thread and reused. The places are then pulled tight (`blocks::tight`): of the places at the
  way's turns, only those a straight walkable line from the corner before cannot reach past are kept.
- **Kept up with the blocks** (`blocks::build`). `BlockNavBuilder::update` compares two pointers a frame. When
  the world's blocks changed it hands them to navigation's threads (`threads`: a few of its own, apart from the
  terrain's, so searches never wait behind ground being made), which compare each chunk's `Arc` with the one its
  places were made from, make the changed chunks' places (and the chunks over and under them) and regions again,
  and the edges round them, and hand back a whole new `BlockNav` sharing the rest. A search always holds one
  whole `BlockNav`, so it never sees half an edit. A small change is waited for the frame after it is made; ground
  streaming in is taken whenever it is done; a small world's first places are made at once.
- **In the engine** (`voxear_engine::navigation`). `NavWorlds` keeps a builder for each world something has asked
  for (`nav_of`), updated just before Block Mobs walk. A Block Mob's search is a `threads::Job` started one frame
  and taken the next: done by then on a thread, or done there and then by the mob if no thread had begun it, so a
  way asked for is always there a frame later.

### Nav Agents *(implemented)*

- **The component** (`voxear_engine::nav_agent::NavAgent`): its settings (speed, acceleration, turn speed,
  stopping distance, auto brake, radius, height, avoidance, priority, how it moves, swimming) are saved; its
  destination is a game's to set and is not. What it is doing is `NavAgentState`: its corners, the next of them,
  its status and cost, its velocity and the one it wants, the way asked for.
- **A step** (`step_agents`, in the fixed step after FixedUpdate, before physics, only where the Obj has
  authority): each agent takes the way it asked for last step, asks again where its destination is another
  place, a chunk on its way changed (`FoundPath::is_stale`), or a way found part of the way nears its end, and
  steers (`voxear_nav::steer`). Then every agent's velocity is chosen at once by avoidance (`voxear_nav::avoid`:
  reciprocal velocity obstacles, neighbours from a grid of cells, the agents shared over the terrain's threads,
  each working from where every agent was at the start of the step). Other Character Controllers, the player
  among them, are gone round but do not go round. Then each moves: by its Character Controller, along the nav
  (`blocks::moving::slide`, sliding along what it cannot step into), or not at all.
- **Block Mob** sets a destination by its goal (`block_mob::set_destinations`, just before the agents step) and
  walks as an agent made of its own settings (`BlockMob::as_agent`: its speed, swimming, **Opens Doors** and
  **Climbs**), or by the Obj's own Nav Agent where it has one.
- **Scripts** reach agents through `ComponentKind::NavAgent` and ways through `ComponentKind::Navigation`, four
  numbers at a time: a way's corners are read one by one after it is found, so nothing crosses as text.
- **Nav Obstacles** (`nav_obstacle`) are followed in the fixed step just before the agents. `NavCuts` keeps each
  one's box as it last stood still, how long it has, and the box it carves; a set of boxes carved or let go bumps
  a version and keeps what changed, so an agent asks again only when what is left of its way crosses a changed
  box (or it missed a version). In a world of blocks the carved boxes join the Nav Areas' as Not Walkable
  `AreaBox`es, widened half a block and lowered by each walker's height as a search is asked. On a mesh,
  `NavMesh::cut` takes each box's footprint, widened by the bake's radius to whole cells, out of the rectangles
  under it whose floors it stands in the way of: the rest of each is up to four rectangles, on its floor, and the
  edges of the pieces are found again against each other and the rectangles beside, clipped to the baked edge;
  untouched rectangles and edges are copied. The cut is always made from the mesh as baked (kept in `NavCuts`,
  taken for a fresh bake when `LevelNav` is no longer the mesh last put there), on a nav thread, and replaces
  `LevelNav` whole; mesh agents search again when the mesh they found their way on is gone. Obstacles not carved
  join avoidance as movers that do not avoid.

### Crowds *(tiers, records and networked crowds implemented, see `docs/research/crowds.md`)*

- **Tiers** (`voxear_engine::crowds`). Once a frame, before its fixed steps, every Obj with a Nav Agent, Block Mob,
  Mob Motion or Motion Matcher is put in a tier by its distance to the nearest viewpoint: the game's camera (or
  the terrain's viewer), and on a server each player's Obj (`net::player_viewpoints`). No viewpoint, or tiers
  switched off, puts every one Near. `CrowdTiers` keeps each one's tier and counts the frames and steps; work
  done every few of them is spread by Obj index (`crowds::turn`), so a quarter of a far crowd plans on each step.
- **What tiers change.** A Nav Agent off its turn goes on as it last planned when it has a way and nothing new is
  asked (`step_agents`); a far one moves every few steps, the time it missed kept in its state (`owed`). Mob Motion
  and the Motion Matcher keep their pose between turns and pose for the whole time since; beyond Near the matcher
  searches less often and leaves foot locking off, and one with root motion or an action is posed every frame.
  Mob Motion's posing is pure, so it is gathered, posed over threads, and written back.
- **The full way**: a `CrowdMember` component gives an Obj a tier of its own or an importance that scales its
  distances; `CrowdSettings` (`[crowds]`, Project Settings ▸ Crowds) holds the distances and rates.
- **Records** (`voxear_engine::crowd_records`). Beyond the streamed world a Crowd Member kept as a record is not an
  Obj but a `CrowdRecord` in the `CrowdRecords` resource: its prefab, its place from the level's real middle (so it
  stays put as the world's middle moves), its yaw, destination, the rest of its way and its speed. The game makes
  records of those gone beyond Records beyond, and Objs again of those come within it less a margin, a few a frame,
  from their prefabs (`Game::keep_crowd_records`), so it can reach the content; records walk on once a second with
  no ground. Saves of the scene keep them as small bytes beside the storms' and blocks' edits. Records within drawing
  distance are drawn as ghosts: their prefab's models under one Obj marked `RecordGhost`, with no behaviours, playing
  baked clips. On a server each player is sent the records near them (`net::crowd_sync`), which their machine walks
  and draws but never makes Objs of. Beside the records, `FarFigures` holds figures a script set
  (`FarFigures.Set` in C#: an id, a loaded prefab, a place from the level's real middle, a yaw and a speed),
  drawn the same way: `to_draw` takes the nearest of both, keyed apart (figures above `1 << 32`), and a figure
  set again eases there as a record's step does. They are forgotten when another level opens and never sent.

### Planned

- **Moving in block worlds**: none planned. (Walkers wider than a block are done: `blocks::fits` checks a
  walker's footprint from its corner column in every step, the engine turning an agent's middle into that corner
  and back. Climbing is done: places of kind Climb on vines, ropes, chains and
  Climbable blocks, `blocks::climb_step` up and down them in searches and regions, a climb given back as Climb
  links.) (Nav Links are done: `navigation::NavLink`,
  given to each search as `voxear_nav::Link`, one step each in both the coarse and the place-by-place search,
  crossed by agents along their line or arc. Jumps, swimming and doors are done, and areas:
  a place's area comes from the block it stands on (`BlockFaces::nav_area`) or a Nav Area's box (`AreaBox`, given
  to each search), what each costs from Project Settings ▸ Navigation (`navigation::NavCosts`).)
- **Mesh levels**: none planned. (Each agent type has a mesh of its own, `navigation::TypeNavs` beside `LevelNav`,
  baked into one `.nav`. Terrain is baked from its heights directly,
  `mesh::bake_ground`; polygons are found through a grid of squares made as a mesh is read, `mesh::Buckets`, so a
  `.nav` keeps polygons and edges alone. Run-time cutting for Nav Obstacles is done, above. The baked nav mesh is done: `voxear_nav::mesh::bake` lays still colliders' triangles into a grid
  of spans, keeps the walkable tops with room over them, shrinks them by the walker's radius and gathers them
  into rectangles joined by shared edges; searches are an A* over rectangles and the funnel; `.nav` beside the
  level, `navigation::LevelNav`, used by agents with no world of blocks under them.)
- **Project Settings ▸ Navigation**: agent types, areas and their costs, budgets. (The Navigation gizmo and the
  `navigation.*` calls are done: `editor/nav_view.rs`, `nav_agent::{find_way, nearest_place}`.)
- **Worlds of blocks that touch** are done: the places on one's rim with a place a column across in the other
  are ways across, kept while neither changes (`nav_agent::seams`). (Chains of Portals into far
  dimensions, a Portal's layers, and links from one world of blocks into another are done: an agent's `Hop` is the
  first Portal of the shortest chain, or a link between worlds, taken at the end of its way. Co-op requests and
  Portals are done: `net::ask_nav` sends a client's word on a server's agent as `Message::NavGo`;
  `portals::nav_portals` gives each open Portal's way in, a link of kind `navigation::PORTAL_LINK` within a
  dimension, in block searches and in `NavMesh::find_path_linked`, which takes links on meshes; an agent sent into
  another dimension heads for the Portal into it with the shortest straight way, and its way is given the far
  side as one link more. A crossing ends early where the agent is far from where it had it: the Portal took it.)

## Cameras and Timeline

Cinemachine's capability with an API people can actually read.

```csharp
// Easy: one line per common camera
Cameras.Follow(player).Orbit(distance: 6f).AvoidWalls();
Cameras.Cut(to: cutsceneShot);  Cameras.Blend(to: aimShot, seconds: 0.3f);

// Advanced: compose behaviours on a rig
rig.Position = new Orbit(target, distance: 6f) { Damping = 0.15f };
rig.Aim = new Composer(target) { DeadZone = new(0.1f, 0.1f) };
rig.Add(new Shake(Shakes.Handheld), new Collision { Radius = 0.3f });
```

**Rig presets.**
- One **Camera Rig** component with presets: Follow, Orbit, Third Person, First Person, Top Down, Rail/Dolly,
  Look At, Group Framing and Fixed.
- Each preset shows only the handful of properties that matter, with live gizmos in the viewport.
- Priorities, blending, impulses (shake) and collision are built in.

**Timeline.**
- Tracks and clips: animation, activation, audio, camera shots, particles, signals and custom C# tracks.
- Scrubbing works in edit mode, and timelines can nest.

## Networking

The model is server-authoritative and ECS-native.

**Easy API.**
- `[Replicated]` on component fields.
- `[ServerRpc]` and `[ClientRpc]` methods.
- Spawning a networked prefab replicates it.

**Advanced API.**
- Relevancy and interest management.
- Prediction with rollback for owned entities, and interpolation for the rest.
- Lag compensation.
- Custom serialisers, with bit-packed delta compression against acknowledged snapshots.

**Crowds.** Each player's snapshot is anchored at their place, so what is near them goes as short steps from it and
upright turns as a yaw; Objs of a crowd go to each player more often the nearer they are, and not past the records'
ring (`replication::CrowdRates`, from `crowds::CrowdSettings`). Poses never go: each machine animates from movement.
What movement cannot show goes as the engine's own events, sent as RPCs are with keys of their own and held on a
player's machine until their tick is shown: a Mob Motion's attacks and flinches (`net::MOB_ACTS`).

**Dimensions.** Players may be in different dimensions at once; the server makes ground round each, sends each
only the Objs of the dimensions they have, decides crossings and sends a dimension's edits as a player comes into
it. See *Dimensions*, "Networked".

**Transport and testing.**
- Transport is UDP plus QUIC (quinn), with relay and session/lobby interfaces.
- A network simulator (latency, loss, jitter) is built into play mode.
- Play mode can start multiple instances.

## Modding

Modding is part of Content and scripting rather than a separate loader. A game turns it on with one setting, and
the developer decides exactly what mods may do.

### What a mod is

A mod is a `.voxmod` package: an archive holding built content, optional script assemblies, and a `mod.toml`
manifest.

```toml
[mod]
id = "ana.better-swords"        # globally unique
name = "Better Swords"
version = "1.4.2"               # semver
game = ">=1.2, <2.0"            # game versions it supports
api = 1                         # Mod API major version it was built against

[dependencies]
"ana.weapon-lib" = ">=2.1"

[load]
after = ["sam.balance-tweaks"]

[permissions]                   # shown to the player before enabling
scripts = "sandboxed"           # "none", "sandboxed" or "full"
```

### Three tiers of trust

| Tier | What it can do | How it is kept safe | Default |
|---|---|---|---|
| **Content** | Add or override textures, models, audio, levels, UI, localisation and Definitions; patch Definition fields | There is no code. Everything is parsed by memory-safe Rust decoders with size limits. | On whenever modding is on |
| **Sandboxed scripts** | Add Behaviours, systems and event handlers in C# | Every referenced type and member is checked against an allowlist at load. Each mod gets its own load context, and faults are isolated. | Developer opts in |
| **Full trust** | Anything, including Harmony-style method patching | Nothing: the player sees a clear warning and approves each such mod. | Off |

### Content mods

**Layered catalogs.** Content catalogs stack: the base game first, then each mod in load order.
- A mod can **add** assets (new GUIDs).
- A mod can **override** existing assets by GUID, but only those the game marks as overridable (by folder, type
  or asset).
- `Ref<T>` does not change, so game code never knows whether a texture came from a mod.

**Definition patches.** Mods can change individual Definition fields without replacing the asset, for example
"swords deal 10% more damage". Two mods patching the same field show up as a conflict in the mod manager.

**Building.** Mods are built by the same content build, so they are bundled and optimised the same way.

### Script mods

**The Mod API.**
- Mods compile against the game's **Mod API**: the types and members the game marks `[ModApi]`.
- They also see Voxear's own mod-safe API and an allowlisted part of the .NET base library (collections, maths,
  strings, LINQ, engine-scheduled tasks).

**The access check.** At load, each mod assembly is scanned for every type and member it references, the approach
s&box uses.
- Anything outside the allowlist rejects the mod with a readable reason, such as "uses `System.IO.File.Delete`,
  which mods may not use".
- File, network and process access are blocked, as are reflection, P/Invoke, `unsafe` code and raw threads.
- The same scan catches **mods broken by a game update** before they run, such as "uses `Weapon.Damage`, which was
  removed in 1.4", instead of crashing mid-game.

**Isolation and storage.**
- Each mod loads into its own collectible context. It can be unloaded and hot-reloaded during mod development, and
  it only sees other mods it declares as dependencies.
- Exceptions are caught per mod. A mod that keeps throwing, or overruns its frame budget, is disabled with a message
  to the player instead of taking the game down.
- In-process .NET cannot safely interrupt an infinite loop. The watchdog therefore flags the mod and starts the next
  launch with it disabled.
- Mods get `ModStorage` (a private folder) and a settings API instead of raw file access.

**Later, a WebAssembly tier** for hard isolation:
- Mods compile to WebAssembly components and run under wasmtime with memory limits and epoch interruption, so even
  an infinite loop is stopped.
- Rust and C mods work today. C# would come through componentize-dotnet, which is still in preview.

### Versions, dependencies and load order

- A mod declares the game versions it supports and the Mod API major version it was built against. The Mod API
  follows semver.
- **The developer chooses the policy for outdated mods:** `allow`, `warn` (the player decides), or `block`. A
  separate choice covers whether mods built for an older Mod API major version may load at all.
- Dependencies resolve with version ranges. Load order comes from dependencies plus `before`/`after` hints, sorted
  topologically.
- Cycles, missing dependencies and conflicts are listed in the mod manager with a fix where one exists.
- Saves record which mods and versions were active. Loading a save without them warns first.

### Security features

- **Hardened parsing.** Content is decoded only by memory-safe Rust code, with limits on texture size, triangle
  counts, audio length and archive size. Path traversal ("zip slip") is rejected, and no executable content exists
  outside the script tiers.
- **Signing.** Mods can be signed with Ed25519. A game can require signatures from keys it trusts, for example in
  curated or competitive modes, and show verified authors.
- **Consent.** The player sees the tiers a mod asks for before enabling it. An update that asks for more re-prompts.
- **Multiplayer.** The server publishes its mod set (IDs, versions, content hashes) and clients must match it.
  Missing mods can download automatically from the configured source. The server can forbid client-only mods.
- **Safe mode.** `--no-mods`, and an automatic offer to start without mods after a crash during mod loading.

### Developer control

**Easy.** In Project Settings, open **Modding**, tick **Enable modding**, and pick sources (local folder, Steam
Workshop, mod.io). The game gets a ready-made, themeable mod manager screen with `Mods.ShowManager()`.

**Advanced.**
- The allowed tiers.
- Which assets are overridable and which Definitions are patchable.
- The `[ModApi]` surface.
- The outdated-mod policy and signature requirements.
- Per-mode rules, such as no script mods in ranked play.
- `Mods.Loaded` and `Mods.OnLoaded`.
- `[ModEvent]` hooks.
- Custom mod sources, and control of load order from code.

```csharp
// Game: expose data and an extension point to mods
[ModApi] public sealed class WeaponDefinition : Definition { public float Damage; public Ref<Mesh> Model; }
[ModApi, ModEvent] public static event Action<Obj> EnemySpawned;

// Mod: plain Voxear code, checked against the allowlist when it loads
public sealed class GoldenEnemies : ModEntry
{
	protected override void OnLoad() => Game.EnemySpawned += enemy => enemy.Get<Tint>().Colour = Colours.Gold;
}
```

### Tools for modders

- `vox mod sdk` exports a **Mod SDK** from the game: reference assemblies for the Mod API, Definition schemas and
  templates.
- Modders use the Voxear editor in **mod mode**: base game content is visible but read-only, and only their mod is
  editable.
- The CLI covers the same work: `vox mod new`, `vox mod build`, `vox mod test`.
- `vox mod publish --workshop` uploads to Steam Workshop with a preview image, tags and change notes. The editor has
  the same button.

## Platform services (Steam and other stores)

Store features go through one `Platform` API. Steam is built in, and other stores are providers behind the same
interface.

**Services.**
- Identity: user ID, name and avatar.
- Achievements, stats and leaderboards.
- Cloud saves.
- User-generated content (Workshop).
- Rich presence, friends and invites.
- Lobbies and matchmaking, and networking relay.
- Entitlements and DLC.
- The overlay, screenshots and timeline markers.

**Capability checks.** Each provider reports what it supports, through `Platform.Supports(Feature.Workshop)`.
Missing features degrade cleanly; for example, achievements are tracked locally when offline.

**Defined once.** Achievements, stats and leaderboards are Definitions, with a localised name, an icon and an ID
mapping per store. The same call works on every store:

```csharp
Platform.Achievements.Unlock(Achievements.FirstBlood);
```

**Providers.**
- **Steam**, built in.
- **Offline**, for development and DRM-free builds.
- Planned: Epic Online Services, GOG Galaxy, mod.io (mods across stores), and itch.io (uploads through butler).
- A custom provider implements the provider interface, in Rust or C#.

**Steam out of the box.**
- **Setup.** Steamworks is loaded at runtime through its flat C API. If Steam is not running, the game falls back to
  the offline provider, unless the developer requires Steam. The App ID lives in project settings, and
  `steam_appid.txt` is handled automatically during development. Callbacks are pumped in the `First` stage and
  arrive as C# events or awaitable tasks.
- **Workshop.**
  - Subscribed items appear in the mod manager as a mod source.
  - Updates are detected and installed.
  - Publishing works from the editor and the CLI.
- **Steam Input.**
  - Input actions map to Steam Input action sets automatically.
  - Prompts use Steam's glyphs for any controller.
  - Steam Deck is detected, for UI scale, the on-screen keyboard and suspend/resume.
- **Networking.** Steam Networking Sockets and Steam Datagram Relay serve as a transport for the multiplayer layer.
  Lobbies and invites work through the overlay.
- **Other services.** Steam Cloud saves, rich presence, the overlay, screenshots and Steam Timeline markers.
- **Shipping.** `vox steam upload` pushes a build through SteamPipe, generating the depot configuration from the
  project.

## 2D

- Sprites and automatic atlases.
- 2D animation and sprite skinning.
- Tilemaps with rule tiles and auto-tiling, plus isometric and hex grids.
- Box2D v3 physics.
- 2D lights and shadows.
- A pixel-perfect camera.
- 2D shares the renderer, ECS and content pipeline with 3D, so mixing the two is natural.

## CLI (`vox`)

Every operation the editor can do should be scriptable.

**Now.**
- `vox doctor` checks the GPU and .NET, and in a source checkout the shader compiler, which an install does not
  need.
- `vox run <project> [--headless] [--frames N]` runs a project.
- `vox render <project> [--post <preset>] [--debug-view <view>]` renders a frame offscreen to a PNG and prints GPU
  timings, culling stats and the adapted exposure. `--profile` times the CPU too, and `--profile-out <json>` saves
  every frame's samples and passes as tools read them (`voxear_engine::profile_frames`). Before its frames it waits
  for the ground round the camera, as a game's loading does (`Game::make_world`): terrains and worlds of blocks
  without end are made on background threads, and a short render is otherwise over before any of it comes.
  `--wait <seconds>` sets how long it waits at most (120 by default); `--wait 0` starts the frames at once.
- `vox editor <project> [--screenshot <png>]` opens the editor, or renders it offscreen.
- `vox scripts build <project>` builds the C# scripts alone, as `vox run` does before it starts, so a debugger can
  then start `vox run --no-build`, whose .NET starts at once.
- `vox content build <project>` packs the content into bundles and prints each bundle, its usage set and its assets,
  then what was left out.
- `--bundles` on `run` and `render` reads assets from those bundles, as a player will, and builds them first unless
  `--no-build`.
- `--stats` on `run` and `render` shows the stats overlay (F1 toggles it in a window).

**Planned.**
- Project: `vox open`.
- Building: `vox build [--profile <name>] [--progress json]`.
- Testing: `vox test`.
- Scenes: `vox scene list/inspect`.
- `vox import`, `vox profile`.

### The editor link *(implemented)*

A running editor answers calls from other programs on the same computer, so a script, a test or an AI assistant
can change an open project and see the result, each change a step on the editor's own undo.

- **Transport** (`voxear_engine::local_link`). The editor listens on the loopback address, on a port the system
  picks, and writes the address and a fresh secret to `<project>/.voxear/Editor` (mode 0600 on Unix; removed on
  close). A connection sends the secret on its first line, then JSON-RPC 2.0 requests, a line each, answered in
  order. Each connection has a thread of its own; calls go over a channel to the editor's thread, which runs them
  in its frame, beside the shortcuts (`Editor::update_link`), so they meet the editor's state as a click does.
  `link.hello` is answered by the connection's thread, to tell a live link from a file left by an editor that
  crashed (which the client then removes). A second editor on the project waits for the link: it looks every two seconds whether the editor holding it
  is still running (`local_link::holder_running`, without asking it) and takes the link once it has gone. Errors carry a
  kind (`ErrorKind`: `no_such_obj`, `wrong_value`, `unsaved_conflict`, `refused_while_playing`, `not_allowed`…).
- **Calls** (`voxear_editor::link`, run in `editor/link_calls.rs`). The calls are not written per feature:
  - Components and fields go through the Inspector's own `Part`/`Prop` layer (`props::parts`, `props`, `get`,
    `set`, `pick`, `choices`), so every built-in component and every script field the Inspector shows is
    reachable. A component whose Inspector has tabs (a Block World's Build and Settings, a Terrain's and a
    Foliage's tools) lists every tab's fields (`link::every_prop`); a field with no name of its own is named
    from its label. A reference reads back from a script field's target, and is set by what its menu offers,
    so one set by a key, as a Map's input action, is set as listed.
  - Blocks are set at points in the world (`blocks.set`, `blocks.fill`), numbered into the world as a script's
    `Blocks.Set` numbers them, one step to undo; the Scene view's camera is moved and turned with `view.set`.
  - Commands are the command palette's (`palette::command_list`), scripts' `[Command]`s included.
  - The game's own calls are its scripts' static `[Call]` methods, listed by `ScriptCatalog` into
    `ScriptTypes::calls` with each argument's kind, and made through the `GameCall` entry (native API 98):
    arguments read by name with the save reader, what they return written with the save writer, both as JSON.
    `game.calls` lists them, `game.call` makes one, and a call's own name is taken as `game.call` where no call of
    the editor's has it. While editing a call runs on the edited level as a command does (`run_on_edits`), what it
    changes one step to undo; before the scripts have started it waits for them (`Waiting::GameCall`). `vox mcp`
    lists them as tools from `game.calls` whenever tools are listed.
  - Files are the Project panel's (`project_files`).
  - `link::every_part` and `link::asset_kind_id` match their enums whole, so a new component or asset kind does
    not build until it says how a tool reaches it. A test adds every offered component to an Obj and sets each of
    its fields back as it is.
  - Objs are named by scene GUID and `ObjPath`, which survive undo, Play and saving.
  - A change records an `Edit` as the panels do; `batch` folds its steps into one (`History::group_since`).
  - Calls that take frames (`play`, `capture`, `scripts.build`, `editor.wait`) answer when done.
  - `profiler.frames` gives the Profiler's latest frames, each one's samples in the order of their tree with how
    deep each ran, and the GPU's passes (`voxear_engine::profile_frames`). A read keeps frames sampled for three
    seconds, even with the Profiler hidden, so a tool watching reads again within that.
  - The editor setting `tools_may_change` refuses every changing call, and a tool cannot turn it back on.
  - Each change logs a `[Tools]` line to the Console.
- **Files changed on disk.** The open scenes, the open level and `voxear.toml` are looked at twice a second. A
  scene whose file no longer holds what the scene has (`Levels::scene_matches_disk`, so the editor's own saves do
  not count) is read again with `Levels::reload_scenes` when no edits wait. Undo starts afresh and the selection
  is kept by Obj path. With edits waiting, the file is left and the status bar says so; `scene.reload` with
  `discard` reads it anyway. `voxear.toml` is read again into the project and Project Settings. A Block World's
  `.blockworld` or `.blocks` written on disk is read again into every Block World drawing it
  (`block_props::read_again`), unless it has changes not saved; the editor's own saves mark the files seen.
- **Script commands on the edited level** run with the game's services lent, as while playing
  (`Game::with_services`), so `Blocks`, `Block.Load` and prefabs work from a `[Command]`.
- **`vox editor call <call> [name=value…]`** prints the answer as JSON. Exit codes: 0 done, 1 failed, 2 usage,
  3 no editor open, 4 refused. `--headless` opens an offscreen editor for the call when none is open
  (`voxear_editor::call_headless`); `batch` with no arguments reads its calls from stdin. `--describe [--json]`
  lists every call with its arguments, and the open project's components, commands and kinds.
- **`vox editor serve`** keeps a headless editor answering (`voxear_editor::serve`). A windowed editor opening on
  the project asks it to save and close, and takes the link (`take_over_from_headless`).
- **`vox mcp`** serves the calls as Model Context Protocol tools over stdio, hand-written on `serde_json`. Each
  call is a tool, `.` written `_`, its arguments as the input schema; one `vox` tool runs the other commands.
  `capture` returns the PNG inline. It uses the open editor, or starts `vox editor serve` and closes it on exit.
- **Not yet.** Brush tools (terrain sculpt and paint, plant painting), the generator
  graph and the Model window are reached only through their files and `files.look`; no pointer or key input;
  nothing is pushed to a tool (it polls, as `console.read` with `after` does); undo steps carry no tool's name.

## Debugging and profiling tools

The debugging and profiling tools are built in and on in the editor and development builds. `vox` can also reach
them in a running game.

**Easy.**
- One key toggles a **stats overlay**: FPS, a frame-time graph, the CPU/GPU split, draw and triangle counts, and
  memory. *(First version implemented, in markup: F1 in a game window, or `--stats` on `vox run` and `vox render`; clicking its header folds it. It shows
  frame rate, frame time, GPU time, draws, shadow draws, culled instances, lights per cluster and exposure. The
  graph, triangles and memory come with the profiler.)*
- The **capture button** in the toolbar grabs the next frame in RenderDoc.
- Every panel below opens from the command palette.

**Advanced.**

- **GPU frame capture.**
  - RenderDoc is integrated through its in-app API. When it is installed, the engine loads it at startup (or use
    `vox run --renderdoc`), and a hotkey or toolbar button captures a frame and opens it.
  - The render graph names every pass, resource and draw through `VK_EXT_debug_utils`, so a capture reads like the
    engine's own structure.
  - The same labels make Nsight Graphics, Radeon GPU Profiler and Intel GPA useful.
- **Frame debugger**, like Unity's, lighter than RenderDoc and always available. *(Implemented: the Frame Debugger
  panel, in the Profiling layout.)*
  - It lists the passes of the frame the editor just drew, in order, each with its GPU time, and the images the
    picked pass used and how: drawn into, sampled, depth tested, copied.
  - The picked image shows as it stood right after its pass, at any of its mips, in all its colour channels or one
    of them as grey, and brighter or darker by an exposure in stops. Depth starts six stops brighter, since it is
    held as small numbers.
  - Above them, how many objects the frame drew and how many were left out as outside the view or hidden behind
    others.
  - Unity's steps through draws; this steps through the render graph's passes, which is how a Voxear frame is
    described. The renderer notes the passes only while the panel shows (`Renderer::set_frame_debugger`). Looking
    at an image costs one copy and one small pass a frame: after its pass, the graph copies the mip being looked
    at, and a pass draws it into a view image with the channels and exposure asked for, which the panel shows as a
    UI image (`FrameGraph::insert_pass`, `frame_debugger.rs`). The view is a frame behind for passes after the UI.
  - Every image the graph owns can be copied from, and so can the window's own where the system allows it.
  - Still to come: buffers, the meshlets culled and the LOD chosen, and pipeline state.
- **Captures** *(implemented)*: `renderer.request_capture(Capture { area, before_ui })` asks for an area of a coming
  frame, as the view is before the UI draws over it or as the window shows it, and `take_capture()` hands it back as
  RGBA8 sRGB a frame or two later, once the GPU is done with it (`capture.rs`). Several come in the order asked for,
  so asking each frame makes a run of them, as for a GIF. It works in a window as well as offscreen, where the system
  lets the window's image be copied. VoxDocs captures the Scene view into its pages this way.
- **CPU and GPU profiler.** *(The editor's Profiler has the hierarchy and timeline views, cost per system and per
  behaviour callback, scripts' own samples, managed allocations, and GPU time per pass; see the editor above.)*
  - Timeline and hierarchy views. The recorder keeps each run of a sample as a span, with when it started and ended
    in the frame and how deep it ran (`profiling::Span`), beside the merged tree; the Timeline draws them as bars,
    coloured as the engine's work, scripts, rendering or waiting, names the widest, and describes the one under the
    pointer.
  - Cost per system, per job and per behaviour.
  - GPU time per render graph pass, from timestamp queries.
  - Managed allocations: each sample a script begins notes the bytes its thread had allocated, and ends with what it
    allocated since (`profiling::end_with_alloc`), so the Hierarchy has a GC Alloc column, as Unity's does, and the
    summary the frame's total.
  - The stats overlay (F1) graphs the last few seconds of frame times under a line at 60 frames a second, so a hitch
    shows as a spike.
  - Worker threads: a thread that names itself with `profiling::register_thread`, as the one a level loads on does,
    has its samples kept while the Profiler records. Each frame takes those that ended in it and those still running,
    cut to the frame, so a load lasting seconds shows in every frame it runs through. The Timeline draws each worker in
    a lane of its own under the main thread's, titled with its name, and pointing at a bar says which thread it ran on.
  - **Tools watching a game** *(implemented)*. A game from `vox run`, or a development build, answers tools over
    the editor link's transport, writing `Game` beside `Console` in its `.voxear` (or Data) folder
    (`voxear_engine::game_link`). Its calls: `profiler.frames` (as the editor's, sampled only while a tool reads),
    `console.read` (the log, as the editor's Console call gives it), `game.console` (a line in its console) and
    `gpu.capture` (the next frame in RenderDoc, answered with the file's whole path once written, for the tool to
    open, when the game was started with RenderDoc). `link.hello` names its process, for a debugger to attach to. A code editor uses these to show a game
    it started live, with nothing to set up; `vox render --profile-out` saves frames in the same shape, so one
    reader shows both.
  - **Tracy** *(implemented: zones, threads and frames)*, for deep sessions: built with `cargo build --features tracy`,
    every sample is also a zone in [Tracy](https://github.com/wolfpld/tracy), on every thread and whether or not the
    Profiler records: the engine's systems, scripts' callbacks and their own `Profiler.Sample`s, and the workers',
    with each thread's name and a frame mark at each frame's end. It needs Tracy's viewer at version 0.14. The client
    collects only while the viewer is connected, and only from this machine, without announcing itself on the
    network. Locks, plots and frame images are still to come.
- **Memory profiler** *(first part implemented: the Memory panel, `memory_panel.rs`)*.
  - A snapshot (`voxear_engine::memory::snapshot`) lists what each part of the engine holds, by name: the process as
    the system counts it; Rust's heap, which `vox` and the player count with `CountingAllocator` as their global
    allocator, two atomic sums an allocation; the ECS's chunks by archetype; every GPU allocation by name, and the
    room its blocks have unused (the allocator's report); and the managed heap, in use and committed, from .NET.
  - The Memory panel, in the Profiling layout, keeps a line of the parts' totals up to date while it shows, and
    takes snapshots by hand, each labelled with the level open. A snapshot picked shows its amounts, the largest
    first; compared with another, only what changed, the largest change first, as before and after a level change
    to find what was not let go (`voxear_core::memory::diff`). The amounts are a table under a header whose column
    edges drag (`editor::columns`), each column starting as a share of the width, and a name too long for its
    column is cut off at its edge.
  - Still to come: Rust's heap by subsystem (Content, render, audio, physics, scripts), which needs allocations
    tagged where they are made; "who holds this asset", the reference chain behind Content's refcounts; and a
    bundle view of what is resident and why.
- **ECS inspector** *(first part implemented: the Entities panel, `entities_panel.rs`)*.
  - Live archetypes, with how many entities and chunks each has, the busiest first; the picked one's entities; and
    the picked entity's components with their values (the Transform, a Name, and C# components by their layout).
    Picking an entity that is an Obj selects it, so the Inspector shows and edits it.
  - The system schedule: each stage's C# systems (which ScriptInfo lists, with their stage and order) and then the
    engine's, with their milliseconds when the Profiler is recording.
  - A filter of component names, as "Transform, Spin", keeps the archetypes that have them all: what a query over
    them would walk.
  - It reads the world a few times a second while it shows, in the Profiling layout beside the Profiler. Its four
    lists sit side by side in panes whose lines drag to share the room out.
  - A plain entity, one that is not an Obj, is changed in the panel, in the running world: its Transform, its Name, and
    its C# components' fields, typed as numbers, or a vector's or colour's numbers between commas. An Obj is changed
    in the Inspector instead, where it can be undone and saved. Values are left alone while one is being typed in.
  - The picked archetype's chunks show as a strip of bars, each filled as far as its chunk is, with how many there
    are, how many entities each holds, and how full they are together.
- **Debug draw** *(implemented)*.
  - `Debug.Line`, `Arrow`, `Box`, `Sphere` and `Text` from C#, each with a duration and a `Color` (sRGB, with
    `Color.Hex("#ff8800")`), and the same from Rust in `voxear_core::debug_draw`, which keeps one list for the process
    so code needs no world or renderer to hand.
  - A shape lasts its duration in game time, counted down at the start of each game frame, so a paused game keeps
    showing what was drawn; with none, it shows for the frame it was drawn in. The editor counts down itself while not
    playing, and clears it all when play stops.
  - **`Draw`** *(implemented)*, the full drawing API, callable from anywhere: lines, rays, arrows, polylines,
    crosses, circles, arcs, wire boxes, spheres, capsules, cylinders and cones, frustums, beziers, grids and labels,
    each with an optional colour. Nestable `using` scopes set the colour, a matrix (`InLocalSpace(obj)`), the width
    in pixels, a duration, on top, and `InGame()`, whose lines are kept in release builds, where debug draw is
    otherwise off (`LineStyle::in_game`). The scopes are per thread. Shapes are made of lines in C#, each sent
    through the same native call as `Debug.Line`, whose flags carry the width in sixteenths of a pixel (bits 8 to
    23), so the native API did not change.
  - The renderer draws the lines after post-processing, so their colours are exactly as asked, as quads with soft
    edges, each as wide as it asks or a pixel and a half (`debug_pass.rs`, `debug.slang`). It reads the scene's depth
    to dim them to 30% where the scene is in front, unless drawn on top. Texts are labels at their points over the 3D view, as the camera sees them: over the
    editor's Scene and Game views, and over a player's window, under its stats and console (`debug_texts.rs` in
    voxear_engine, which both share).
  - Calls are `[Conditional("DEBUG")]`, so scripts built for a release leave them out, and a release build of the
    player turns debug draw off.
- **Debug views.**
  - Unlit, wireframe, and lit wireframe: the lit scene, then each mesh's edges drawn over it as faint lines, a
    little in front of its own faces so they are not lost in them (the Edges pass) *(implemented)*.
  - Albedo, normals, roughness and overdraw.
  - LOD and meshlet colouring, light complexity, GI voxels and shadow cascades.
  - Physics colliders, nav graphs, audio occlusion rays and AI paths.
- **Dev console** *(implemented)*.
  - In a game window with its tools (`vox run`, and development builds), the key left of 1 opens a console over the
    top of the game, as games have had since Quake: the log as it comes, warnings and errors in their colours, and a
    line to type into, with Up and Down for what was typed and Tab to complete a name (`dev_console.rs`).
  - A line runs a `[Command]` method by its name with its arguments, as `SpawnWave 3 Wolves` (text, toggles,
    numbers, enums by name, vectors as "x,y,z", and defaults for what is left out), printing what it returns; or
    reads or sets a `[ConsoleVariable]` static field or property, as `God` and `God true`. `help` lists them with
    their help, `clear` empties what shows, and `quit` closes the game. Names match ignoring case.
  - Scripts parse and run the line (`DevConsole` in Voxear.Core), and what it did is logged, so the console shows it
    as it shows everything else; the latest log lines are kept for it in `voxear_core::logging::recent`.
  - `vox console "God true"` runs a line in a game running with its tools, from `vox run` (`--project`) or a
    development build (`--player`, its Data folder), and prints what it logged, warnings and errors marked. The game
    listens on the loopback address only, on a port the system picks, and keeps the address and a secret in a
    `Console` file only its user can read, in the project's `.voxear` folder or the build's Data folder; it removes the
    file when it closes. A connection without the secret runs nothing (`remote_console.rs`).
- **Debuggers.**
  - Rider, Visual Studio or VS Code attach to the running engine to debug C#, since CoreCLR supports debugging a
    hosted runtime. The editor writes the launch configurations.
  - Rust debugs normally with gdb, lldb or Visual Studio.
- **Validation and GPU crashes.**
  - Vulkan validation, including synchronisation validation, toggles from settings.
  - On a lost device, `VK_EXT_device_fault` (and NVIDIA Aftermath when present) reports which pass crashed the GPU.
- **Crash reports.** A crash handler writes a minidump, the log, breadcrumbs and system info (GPU, driver, OS).
- **Remote attach.** Every panel can attach to a development build running on another machine, like Unity's "attach
  to player".

## Build pipeline

`vox build` *(implemented)* turns a project into a game players can run, in three stages
(`voxear_engine::player_build`):
1. **Scripts**: the game's C# in Release, or in Debug for a development build, with the profile's defines and
   the built-in ones (`scripts::built_in_defines`): `VOXEAR`, the engine's version (`VOXEAR_0_1`, and
   `VOXEAR_0_1_OR_NEWER` for it and each minor version before it in its major, with `VOXEAR_1_OR_NEWER` and the like
   from major 1), the platform (`VOXEAR_LINUX`, `VOXEAR_WINDOWS`), and `VOXEAR_DEVELOPMENT` for a development build.
   The editor's own build, which `vox run` shares, has `VOXEAR_EDITOR` in place of that. A build's scripts are
   built into `.voxear/Scripts/Build/<configuration>` with their own intermediate folder, so a build never replaces
   the editor's copy with one built without `VOXEAR_EDITOR`.
2. **Content**: the bundles the profile's levels need (see the content build), with the `[ContentRoot]`s of the
   scripts just built. Cooked models come from the content cache, so an unchanged model is not cooked again.
3. **Player**: the player program, named after the game, with `Voxear.Core` and the scripts beside it.

It ends by writing `build-report.json`. Later stages: shader permutations once there are quality tiers, and
NativeAOT players.

### Build profiles

What to build is a **build profile**, like Unity 6's Build Profiles: a `.buildprofile` TOML file under
`Settings/BuildProfiles/`, named by its file. A project can have as many as it likes, such as `Windows Release`,
`Linux Demo` and `Steam Playtest` (`voxear_engine::build_profile`).

**Easy.** A new project comes with a Release profile and a Development profile for each platform, and `vox build`
gives a project without any the same four. Pick one and press Build, or run `vox build --profile "Linux Release"`.
Without `--profile`, `vox build` builds this platform's Release profile.

**Advanced.** A profile only lists what differs from its base, the same way post-processing presets layer. Tables
merge key by key, so a profile can change one player setting and keep the rest of its base's:

```toml
format = 1
base = "Linux Release"       # optional: change another profile
platform = "linux-x64"       # or "windows-x64"; the machine building when not set

[levels]
start = "Levels/Menu.level"         # default: voxear.toml's start_level
include = ["Levels/Demo/*.level"]   # default: every level

[development]
enabled = true               # scripts in Debug with their symbols, and vox run's tools
validation_layers = false    # Vulkan's validation layers, when installed

[scripting]
defines = ["DEMO"]           # for C#'s #if

[player]
product_name = "Orbit Demo"  # the program's name and window title; the project's by default
company_name = "Orbit Games"
window = "windowed"          # or "fullscreen", borderless
width = 1600
height = 900
stats = "key"                # the stats panel for players: "off" (default), "key" on F1, or "shown"

[version]
version = "1.2.0"

[content]
compression = "zstd"         # or "lz4", quick to load, or "none"; the project's own when not set

[output]
folder = "Builds/Demo"       # default: Builds/<profile>
```

A level left out of `include` stops being a root of the content build, so what only it uses does not ship. The
start level always ships. A base that names itself through others, an unknown platform or window mode, and keys a
profile does not have are reported with the profile's name.

The full set of options a profile is meant to carry, with what is still to come:

| Group | Options |
| --- | --- |
| Platform | Target OS and architecture. Linux and Windows x64 now; arm64 later. |
| Levels | Start level and which levels ship. Later: by default, what the start level can reach. |
| Development | Debug scripts and the tools, and Vulkan validation. Later: assertions, the debug panels and console, profiler autoconnect, remote attach, script debugging and deep profiling. |
| Scripting | Extra C# defines. Later: the backend, CoreCLR (fast builds, allows script mods) or NativeAOT (fast start-up, smaller, harder to reverse, no script mods), IL trimming, and shader defines. |
| Content | Bundle compression: LZ4 for load speed, Zstd for size, or none. Later: texture quality caps, which quality tiers' shader variants ship, and asset stripping rules. |
| Player | Product and company name, window mode and size. Later: icon, splash, vsync, run in background, and the crash reporter. |
| Version | The version string, and the git commit stamped into the player and the report. Later: an auto-incremented build number. |
| Graphics | Later: defaults per quality tier, including the post-processing preset. |
| Mods | Later: whether mods load at all, which trust tiers are allowed, and whether to export the mod SDK alongside. |
| Store | Later: Steam app and depot IDs, the branch to upload to, and whether to upload when the build succeeds. |
| Output | The folder. Later: a file naming pattern, clean or incremental, and Build and Run. |
| Hooks | Later: steps before and after each stage, a C# `IBuildStep` or a shell command, with the build's context as JSON. |

Switching the active profile is instant. Content is cached per platform, and Linux and Windows share desktop
texture formats, so there is no Unity-style reimport when changing platform.

**Builds for other platforms.** For now a build runs on the platform it is for. Player runtimes will ship prebuilt
in each engine install, per platform, as installable modules that the launcher manages. Building a Windows player on
Linux will then compile no Rust: it builds content and scripts, then packages the Windows runtime. Script builds for
CoreCLR are platform-neutral IL. NativeAOT can only compile on the target OS, so the profile says so up front and
offers a remote build agent once those exist.

### The player *(implemented)*

A build's folder holds the program and its `Data` folder:

```
Builds/Linux Release/
  Hello                  the player, voxear-player under the game's name
  Data/player.toml       what it runs: the start level, the scripts, the window, and what built it
  Data/Bundles/          the built content
  Data/Managed/          Voxear.Core and the game's scripts (with their symbols in a development build)
  build-report.json
```

The player (`voxear_engine::player`) opens the bundles, starts .NET with the game's scripts, and runs the start
level in a window of the profile's size, or full screen. A development build has the tools `vox run` has: the stats
overlay on F1, the debug views and the fly camera; a release build has none of them. `--headless --frames <n>` runs
it without a window, to check a build. It keeps its log as Unity's `Player.log` is kept, without the terminal's
colours, in the user's data folder under the company's name and the game's (`$XDG_DATA_HOME` or `~/.local/share`
on Linux, `%LOCALAPPDATA%` on Windows), with the run before's as `player-prev.log`, so the log outlives the game
and the editor's Console can read it. The player uses the .NET installed on the machine for now; shipping the
runtime with it, or NativeAOT, comes with M12.

The profile's window is how the game starts. Scripts read the window and ask of it through `Screen` (`Width`,
`Height`, `Fullscreen`, `SetResolution`) and `Cursor` (`Visible`, and `Lock`: `None`, `Locked` or `Confined`), in
`managed/Voxear.Core/Display`, native API 25. The game keeps them in `Game::display`: whatever shows the game sets
the window's size before each frame, and after it makes what the scripts asked for, a new size or full screen, and
the pointer shown, hidden and held (`windowed::App::apply_display`; the fly camera's own hold comes first, and the
game's comes back after it). In the editor, they read the Game view's size, and the window and the pointer are left
as they are, so the editor can still be worked in.

### Builds run in their own process

The editor never builds inside itself. Pressing Build starts `vox build --profile <name> --progress json`, the same
command CI runs, and the Build window follows it. This means:
- The editor stays responsive, and you can keep working while it builds.
- A build that crashes cannot take the editor with it.
- A build behaves the same from the editor, the terminal and CI.
- Later, several profiles can build at once, one process each, sharing the content cache under a lock.

The process reports progress as one JSON object per line on stdout, its log lines among them, and nothing else:

```json
{"event":"stage","stage":"content","index":2,"of":3}
{"event":"progress","stage":"content","done":120,"total":800,"item":"Textures/Rock.png"}
{"event":"log","level":"warn","message":"[ContentRoot(\"Icons/*\")] on Hud matches no asset"}
{"event":"finished","result":"succeeded","seconds":42.7,"output":"…/Builds/Linux Release","program":"…/Builds/Linux Release/Hello","size":31457280,"report":"…/build-report.json"}
```

A failed or cancelled build finishes with `"result":"failed"` or `"cancelled"` and a `message`, and exits with 1. A
line `cancel` on stdin stops the build at its next step, between stages or assets, which leaves every cache
consistent.

**The Build window** *(implemented)* opens from the top bar's Build button, by the Scene view. It lists the
profiles on the left and the picked one's settings on the right, like Unity 6, and offers the default profiles to a
project without any. A running build shows its stages with their times, a progress bar for the content stage, and
the log, warnings and errors in their colours. Cancel asks the process to stop, and stops it if it has not within
ten seconds. A finished build says how long it took and how big it is, in the window, the status bar and the
Console, and offers Run and Show in Files. The picked profile's settings are edited in place: words, lists and
numbers once Enter is pressed or the field is left, toggles and choices at once, each written to the profile's own
file (`build_profile::set_setting`, keeping its comments). A value its base already has is taken out again, so a
profile lists only what differs. The start level and the levels that ship are level fields, as the Inspector's
object fields are: a click offers the project's levels, a level dragged from the Project panel lands, and they are
written by GUID, which the build matches as it matches a path or pattern, so a renamed level stays named. The levels
and the defines are lists of fields, each with a button to take it out, and one to add one. New makes a profile
based on the picked one (`build_profile::add_profile`), its name typed in the title, which renames it and every
profile based on it (`rename_profile`); Remove moves it into `.voxear/Trash`, unless another is based on it
(`remove_profile`). Buttons over the log show or hide its info, warnings and errors, with their counts,
and a build that finishes while the editor is not the window in front says so on the desktop (`notify-send` on
Linux). Picking a log line that names a file in the project, as `cooking Models/Rock.gltf` does, shows it in the
Project panel.

**The build report** comes with every build: the project, profile, platform, engine version and git commit, the
levels shipped, each bundle's size and roots, the build's size, and each stage's time. Later it gains:
- Size by asset and type.
- Why each asset was included: the chain of references from a level.
- Warnings and shader variant counts.
- A diff against the previous build of the same profile, so a size jump points straight at its cause.

## Versions, installs and the launcher

The **Voxear Launcher** is the equivalent of Unity Hub. It lives in its own repository and works with the engine
through a small contract.

**Engine versions.**
- Each engine release is a self-contained, versioned install: editor, `vox`, `Voxear.Core`, templates and docs.
- Releases are published with a **release manifest**: version, channel (stable, beta or nightly), downloads per
  platform, sizes, SHA-256 hashes and a signature.
- Several versions install side by side. `vox` finds its own files through its install folder (`VOXEAR_HOME`).
- The launcher lists the official releases, and beside them any **custom engine releases** a user adds, such as a
  fork's: a manifest of the same shape, published the same way, signed with the fork's own key. An install and a
  project's pin are a version, so a fork's builds are best given versions of their own with build metadata
  (`0.2.0+lumen`); a project pinned to one installs from the list that publishes it.

**Projects pin a version.**
- `voxear.toml` records the engine version a project uses.
- The launcher opens a project with that version, and offers to install it if it is missing.
- Upgrades make a backup first and summarise what changed.

**New project flow.**
- Templates ship with each engine version and are applied through `vox new`, so the launcher, the CLI and the editor
  create identical projects.
- The flow asks for:
  - name and location
  - template: Empty, 3D, 2D, First-person, Third-person or Top-down
  - engine version
  - a **default setup**: lighting and sky, camera, input actions, a sample scene and quality presets
- Optional extras: C# IDE setup (Rider, Visual Studio, VS Code), git with a `.gitignore`, modding switched on, and a
  Steam App ID.

**Launcher self-update.** The launcher updates itself from its own signed manifest, separately from engine versions.

**What exists now.**
- **Installs find themselves.** `engine_root()` is `VOXEAR_HOME` when it is set, as the launcher sets it; otherwise
  the folder above the running program's `bin/` when that holds an `engine.toml`; otherwise the source checkout.
  An install keeps `Voxear.Core` and `Voxear.ScriptInfo` in `managed/` (`core_assembly()`); a checkout keeps
  them in `target/managed/<configuration>/`.
- **Scripts build against the engine running them.** `managed/Voxear.Scripts.props` holds what a game's scripts
  project needs: the framework and language settings, and Voxear.Core (the built library in an install, the
  project in a checkout). The editor and `vox` pass the engine's folder to every scripts build as `VoxearHome`,
  and a scripts project imports the props from there, so a project builds wherever it lives. Hello falls back to
  the checkout it sits in.
- **Projects can be pinned.** `engine` in `[project]` is the version the launcher pins; a different version warns
  when the project opens.
- **`vox new`** makes projects for the launcher's New Project form (`voxear_engine::new_project`): `--describe
  --json` says what this version offers, and `vox new <folder> --name … --template … [--setup …] [--ide …]
  [--git] --json` makes the project, reporting each step as a line of JSON. The templates are Empty and 3D, with
  the setup items lighting and sky, camera, and a sample scene (a ground and a cube turned by a script); the
  first-person, third-person, top-down and 2D templates wait for an input API and 2D rendering. A project gets
  `voxear.toml` pinned to this version, a level and its scene, a scripts project and a solution, and its assets'
  `.meta` files; the IDE choice adds VS Code's settings, and `--git` a repository that leaves `.voxear/` out.
  Modding and a Steam App ID are reported as not there yet. Every scripts build writes the project's
  `.voxear/Engine.props`, naming the engine it built with, which a scripts project imports when nothing else
  names one, so an IDE builds it too.
- **`vox upgrade <folder> [--from <version>] [--json]`** moves a project onto this version, as the launcher asks
  once it has backed the project up (`voxear_engine::upgrade`; `[supports] upgrade = 1`). It stops before changing
  anything if a level, scene or prefab was saved by a newer Voxear; then it pins `voxear.toml` to this version,
  keeping the rest of the file, writes `.voxear/Engine.props`, adds the default build profiles to a project without
  any, and gives new assets their `.meta` files. Each change is said in plain words (`{"event":"change"}` lines
  with `--json`, ending in `done`, or `error` and a failing exit), and logs go to stderr. Later versions add their
  conversions there.
- **`voxear-editor`** opens a project as the launcher asks (`--project <folder>`), handing over to `vox editor`
  beside it, so an install carries the engine once. `vox --version` gives the release's version.
- **Packaging** (`voxear-dist`, `cargo run -p voxear_dist -- --channel nightly`): builds `vox`, `voxear-editor`
  and `voxear-player` in release (naming the version through `VOXEAR_VERSION`), and Voxear.Core and ScriptInfo in
  release; lays out the install in `target/dist/voxear-<version>-<platform>/` with `engine.toml`, `bin/`,
  `managed/` (with the scripts props), `docs/`, `manual/` and the licence; and packs it as a `.tar.zst` with every
  entry at the root, in name order and without owners or times, all but the manual, which goes in an archive of its
  own, `voxear-<version>-manual.tar.zst`, the same on every platform, for the launcher to offer as an optional part
  of an install. A nightly is named for the day (`0.1.0-nightly.20261031`);
  a beta names its version. The folder is an install too, which `voxup locate` can point the launcher at. Run on
  Windows it packages for Windows (`voxear-<version>-windows-x86_64.tar.zst`), with the C runtime linked into the
  programs so an install needs nothing else of Microsoft's; it builds wherever `CARGO_TARGET_DIR` points.
- **Publishing** is by hand, with the launcher repository's `voxear-release`: `engine add` signs the archive with
  the engine key and lists it in the site's `engine/releases.toml`, then the archive and its `.minisig` go up as
  assets of the `engine-v<version>` release in VoxearReleases, and the site goes to its `gh-pages` branch.
- **The release workflow** (`.github/workflows/release.yml`, run by hand from the Actions tab, and by itself every
  night) packages both platforms with one version, on Ubuntu 22.04 for an older glibc and on Windows, and keeps the
  archives as the run's artifacts. With Publish ticked it also does what is otherwise done by hand: `voxear-release
  engine add` signs both and lists them (pruning old nightlies), the archives and their signatures go up as the
  `engine-v<version>` release of VoxearReleases, and the manifest is pushed to its `gh-pages` branch, archives first.
  Publishing needs three secrets on the repository: the engine key's file, its password, and a token that can read
  the launcher repository and write to VoxearReleases.
- **Nightlies** are built and published at 03:00 UTC each night, but only when master has a commit the last scheduled
  nightly was not built from: a scheduled run looks up the commit of the last scheduled run that succeeded and stops
  after working out the version when it is the same. Master reaches GitHub once a day, before that, from a task on
  the main machine that first brings the roadmap, its pictures and the README up to date.

## Platforms and GPU support

**Targets.** Linux (Wayland and X11) and Windows 10/11 on x86-64. These are the only platforms for now.

**GPU support.** Any GPU with Vulkan 1.3 and the features listed above: NVIDIA (proprietary and NVK), AMD (RADV and
AMDVLK), and Intel (ANV and Windows drivers). `vox doctor` explains exactly what a GPU lacks.

**Optional tiers.** Mesh shaders, hardware ray tracing and DLSS/XeSS. Every feature has a fallback.

Other platforms (macOS, mobile, consoles, XR) are out of scope for now. The RHI still keeps platform code
contained, so adding one later does not mean reworking the engine.
