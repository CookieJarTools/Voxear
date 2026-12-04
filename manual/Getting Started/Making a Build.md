---
order: 5
---

A build is your game on its own, as a program anyone can run without Voxear.

## Building the game

1. Click **Build**, at the end of the bar along the top of the editor.
2. If the project has no build profiles yet, click **Add the default profiles**.
3. Pick a profile from **Profiles**, and click **Build**.

The Build panel shows each stage as it goes (**Scripts**, **Content**, then **Player**) and ends with how long it took and how big the game is. **Run** starts the built game, and its messages go to the Console. **Show in Files** opens the folder it is in.

The build runs in a program of its own, so the editor stays usable while it works, and **Cancel** stops it.

## Build profiles

A profile is a set of choices for one kind of build. New projects come with six, kept in `Settings/BuildProfiles/`:

| Profile | What it is for |
| --- | --- |
| Linux Release | The game as players get it |
| Linux Development | Testing: adds a stats overlay on F1, debug views and a free camera |
| Windows Release | The game as players get it |
| Windows Development | Testing, as above |
| Linux Server | A dedicated server: no window or sound (see [[Server Builds]]) |
| Windows Server | A dedicated server, as above |

Select a profile to change it: the platform, which levels go in and which one starts, the product name, company and version, whether the game starts in a window or full screen, and where the build goes.

- **Start level** and **Levels** are level fields: click one to pick from your project's levels, or drag a level onto it from the Project panel. **Add a level** adds another, and the × beside a level takes it out. With no levels listed, every level ships.
- **Defines** are words your scripts can test with `#if`, as `DEMO`. **Add a define** adds one. See [[How Scripts Run]] for the ones Voxear defines itself.
- **Scripts** is how a Release build ships your scripts. **Native code where it can**, the default, compiles them to machine code, which no .NET decompiler can turn back into your C#, wherever this computer has the tools for it, and ships them as .NET assemblies, with a warning, where it does not. **Native code** fails the build instead of falling back, and **Assemblies** always ships assemblies. A Development build ships assemblies whatever this says, so a debugger can attach. See [[What Goes into a Build]].
- **New**, under the profiles, makes a profile based on the one picked, so it starts with its settings and you change only what differs. Type its name in the title at the top, and press Enter. **Remove** takes the picked profile out, unless another is based on it.

The window size and full screen are how the game starts. Your scripts can change them while it runs, as a settings menu does: see [[The Window and the Mouse]].

**Stats panel** puts the engine's stats in a Release build too, for testers or players to see how the game runs: its frame rate, CPU and GPU time, draws and particles. **On F1** has F1 show and hide it, and **Shown** starts with it showing. A Development build has it on F1 whatever this says. In the editor, the Scene view's and the Game view's **Stats** show the same numbers, smaller, over the view.

For now, a build is made on the platform it is for: build the Windows profiles on Windows, and the Linux ones on Linux.

## What a build makes

Each build goes in `Builds/` in your project, in a folder named after its profile:

| File | What it is |
| --- | --- |
| The game | The program to run, named after the product |
| `Data/` | Your levels, models and other content, and your scripts |
| `build-report.json` | What went into the build, how its scripts shipped, and how long each stage took |

A Release build whose scripts were compiled to native code runs on its own. One whose scripts ship as assemblies, as a Development build's do, needs .NET installed on the player's computer.

## Building from the command line

`vox` builds the same way the editor does, which suits build servers:

```bash
vox build MyGame
vox build MyGame --profile "Linux Development"
vox build MyGame --scripts assemblies
vox build MyGame --list
```

With no `--profile`, it builds the Release profile for the platform you are on. `--scripts` ships the scripts as `native` code, as `assemblies`, or `auto`, native where it can, for this build only, whatever the profile says. `--list` shows the project's profiles.

Tools change a profile through the editor's `build_profile.get` and `build_profile.set` calls, as `vox editor call build_profile.set '{"profile": "Linux Release", "key": "scripting.compile", "value": "native"}'`.
