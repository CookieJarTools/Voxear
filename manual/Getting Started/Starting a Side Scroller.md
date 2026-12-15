---
order: 8
---

The **Side Scroller** template starts a 2.5D game: a course of voxels seen from the side, and a player who runs and jumps along it. Pick it under **Template** when you make a project in the launcher, or from a terminal:

```bash
vox new "Ledge Run" --template side-scroller
vox editor "Ledge Run"
```

Press Play and you stand at the start of the course.

## What is in it

| What | Where |
| --- | --- |
| The course: a grassy start, a pit, rock steps, ledges over a drop, a plank bridge and a cobbled finish, built in a [[Voxel Volumes|Voxel Volume]] with [[Voxel Volumes#No ground: building from nothing|no ground of its own]] | the **Course** Obj |
| A player of blocks with a [[Colliders and Rigidbodies|Character Controller]] whose Z position is frozen, so it stays on the course's plane | the **Player** Obj, `Scripts/PlayerController.cs` |
| A camera that looks at the course from the side and follows the player, with a [[Camera Rigs|Camera Rig]] | the **Main Camera** Obj |
| A sun and sky | the scene's **Sun** and its sky |

The level is `Levels/Side Scroller.level`. The template switches on no [[Modules|modules]].

## Playing it

| Do | Keys | Gamepad |
| --- | --- | --- |
| Run left and right | A and D, or the arrow keys | Left stick, D-pad |
| Jump, higher the longer it is held | Space, W or Up | South button |

The keys are the project's [[Reading Input|input actions]], in `Input.inputactions`, so you change them there. Fall off the course and you are put back at its start.

## Making it your own

- **The course** is the Course Obj's list of edits: boxes of dirt, grass, rock, planks, cobbles and bricks, in metres from the volume's corner, along the play plane at Z = 8. Select the Course Obj and build with the [[Voxel Volumes#The brush|brush]], or add edits from a script with `Voxels.Box` and the other shapes. Its **Anchor** is Everything, so nothing built in it comes loose.
- **The player**'s speed, jump height, how quickly they reach full speed and how far they may fall are fields of `PlayerController` in the Inspector. The script is yours to change.
- **The camera**'s rig keeps the player framed: its **Margin**, **Min Size** and **Max Size** say how much of the course is in view, and its **Dead Zone** how far the player moves before it follows. Add more players to its **Targets** and it keeps them all in view.
- **The plane** is the Character Controller's frozen Z. Bodies you add stay on it too when their Rigidbody's Z position is frozen (see [[Colliders and Rigidbodies]]).
