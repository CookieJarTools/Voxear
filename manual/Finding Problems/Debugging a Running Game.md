---
order: 5
---

A game running on its own, outside the editor, has tools of its own built in. They are there in two cases:

- **`vox run`**, which runs your project in a window of its own, straight from its files:

  ```bash
  vox run MyGame
  ```

- **A development build**, made with a Development profile. See [[Making a Build]].

Release builds have none of these tools, so players never see them.

## Keys for debugging

| Key | What it does |
| --- | --- |
| F1 | Shows or hides the stats |
| F2 | Colours everything by its level of detail |
| F3 | Colours the shadows by which part of the shadow map they come from |
| F4 | Shows how many lights reach each part of the screen, from blue for few to red for many |
| F5 | Shows which way each surface faces, as colours |
| F8 | Frees the camera to fly, or gives the mouse back to the game |
| The key left of 1 | Opens the console |
| F12 | Takes a RenderDoc capture (see below) |

Press F2 to F5 again to go back to the normal picture.

## The stats panel

F1 shows a panel with the frame rate, how long each frame takes on the processor and the graphics card, a graph of recent frames, how many things were drawn and skipped, the camera's exposure, and the GPU's memory: what the game uses of what it may take (**GPU memory**, as `4.3 / 6.1 GB`), and the voxel world's share (**Voxel world**). Click its title to fold it away. `vox run MyGame --stats` starts with it showing.

## When the GPU's memory runs out

The memory a game may take is what the graphics card has less what other programs hold, so it changes while the game runs. When it runs out, the game cuts what it draws, one thing at a time and always in the same order, and goes on:

1. **Voxel Volumes' rings**: half a ring size smaller at a time down to 1, then a ring fewer at a time down to the one. A ring that would leave less than 512 MB free is never made in the first place.
2. **Shadows and probes**: the sun's shadows as cascades, lamps' in the atlas, and no probe GI.
3. **The render scale**: a quarter smaller at a time, down to a half (with temporal anti-aliasing).
4. **The computer's memory**: what still does not fit goes in the computer's memory in place of the card's. The card reads it more slowly, so the game may run slower, but it goes on.

Each cut is a warning in the Console. While the game starts, and while it loads assets between frames, nothing can be cut, so what does not fit goes straight to the computer's memory. Only when the computer's memory runs out too does the game stop, with a message saying what it cut and how much memory it had.

**Two windows on one card.** An editor and a game, or two games, open on the same card each leave the other half of what is free, so a game started beside the editor, or the editor going into play, has room to grow. The stats show `shared with another Voxear window` when it does.

**What it uses.** The stats panel shows it, and so do **Project Settings ▸ Quality ▸ GPU Memory** in the editor and `vox editor call gpu_memory.get`, which also lists what was cut and what went to the computer's memory. `vox render` prints it after its picture, and `vox render --gpu-memory` lists it pool by pool, the largest first.

**What a small scene takes.** A scene takes memory for what is in it: the space meshes share, each view's lists of what it draws, the sea's waves, the grass and the posed vertices of models with bones are made as the scene needs them, not all at the start. The sun's and the lamps' shadow pages start with room for a few hundred and grow as more are asked for, keeping those drawn, and the lamps' atlas is as large as the most lamps that have cast shadows at once. The samples' Hello scene takes about 0.27 GB at 1280 × 720.

**Trying a smaller card.** `VOXEAR_GPU_MEMORY=3G` caps what the game or editor may take, as `3G`, `2500M` or a number of bytes: past it, the memory runs out as if the card were that small.

```bash
VOXEAR_GPU_MEMORY=3G vox run MyGame --stats
```

## Flying the camera

Hold the right mouse button to fly the game's camera, as in the editor's Scene view: W, A, S and D to move, Q and E to go down and up, Shift to go faster, and the mouse wheel to change speed. The camera flies faster the longer you keep flying, and starts from its own speed again once you let go.

In a game with scripts, the right mouse button is the game's at first, so a gun still aims with it. Press F8 to free the camera and fly it, and F8 again to give the mouse back. A project with no scripts starts with the camera free. While you fly, the game hears none of your keys or buttons, and lets go of any it had held.

## The game's console

Press the key to the left of 1 (the same key whatever your keyboard layout) to open the console. It shows the game's messages, and runs what you type.

| Type | What it does |
| --- | --- |
| `help` | Lists everything the console can run |
| `clear` | Empties the messages shown |
| `quit` | Closes the game |

Up and Down go back through what you typed, Tab finishes a name, and Escape closes the console.

Your own commands run here too, by their method name, with values after it:

```csharp
[Command("Spawn Wave")]
private static string SpawnWave(int count, string kind)
{
	// ...
	return $"Spawned {count} {kind}";
}
```

```
› SpawnWave 3 Wolves
Spawned 3 Wolves
```

Values can be text, numbers, `true` or `false`, the name of an enum value, or a vector written as `1,2,3`. Put text with spaces in quotes. Whatever the method returns is printed.

### Settings you can change while the game runs

Mark a static field or property with `[ConsoleVariable]` to read and change it from the console:

```csharp
[ConsoleVariable("Players take no damage")]
public static bool God;
```

```
› God
God = False
› God true
God = True
```

## Talking to a game from a terminal

`vox console` sends one line to a running game, as if you had typed it in its console, and prints what it says back. Name the project the game runs from, or for a development build, its `Data` folder:

```bash
vox console --project MyGame "SpawnWave 3 Wolves"
vox console --player "MyGame/Builds/Linux Development/Data" "God true"
```

This suits scripts and automated tests. The game only listens to programs on the same computer.

## Watching a game from your code editor

A game from `vox run`, or a development build, also lets tools on the same computer watch it while it runs: its frames as the Profiler times them, its log, its console, and RenderDoc captures. It writes how to reach it to a `Game` file in your project's `.voxear` folder (or the build's `Data` folder), which only you can read, and removes it when it closes. A code editor that knows Voxear finds it there, so its profiler and log work as soon as the game starts, with nothing to set up.

The game only times its frames while something is watching, so it runs just as fast when nothing is.

Debuggers attach to the game's process to step through your scripts, since the game runs them on .NET. A debugger can also start the game itself, so breakpoints in `Awake` and `Start` stop too. Build the scripts first, then have the debugger start the game without building them again, so .NET starts at once rather than after the build:

```bash
vox scripts build MyGame
vox run MyGame --no-build
```

The calls a tool can make, for those writing one, are in the [[Driving the Editor from a Terminal]] page's list: `profiler.frames`, `console.read`, `game.console` and `gpu.capture` work the same on a game, which answers those four.

## RenderDoc captures

[RenderDoc](https://renderdoc.org) is a free tool for looking inside a frame, every draw and every image, in more depth than the Frame Debugger. Install it, then run your game with it loaded:

```bash
vox run MyGame --renderdoc
```

Press F12 to capture the next frame. RenderDoc opens with the capture, which is also saved in your project's `.voxear/Captures` folder.
