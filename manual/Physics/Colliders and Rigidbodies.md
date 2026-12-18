---
order: 1
---

Physics in Voxear works the way it does in Unity. Three components decide what an Obj does:

- A **Collider** gives an Obj a shape that other things bump into. On its own, the Obj stays where you put it: a floor, a wall, a rock.
- A **Rigidbody** beside a Collider hands the Obj over to physics. It falls, tumbles, slides and gets knocked about.
- A **Character Controller** is for the player and other characters. It walks where your code tells it, climbs steps and slopes, and slides along walls rather than bouncing off them.

Add each one with **Add Component**, under **Physics**. Physics only runs while the game plays, so in the editor everything stays where you left it.

## Colliders

| Setting | What it does |
| --- | --- |
| Shape | Box, Sphere, Capsule or Mesh |
| Center | Where the middle of the shape is, from the Obj's origin |
| Size | A box's width, height and depth |
| Radius | A sphere's or a capsule's radius |
| Height | A capsule's height, from end to end, standing up |
| Convex | A mesh's convex hull rather than its triangles (see below) |
| Is trigger | Nothing bumps into it. Instead, it notices what passes through it (see below) |
| Friction | How much it grips what slides on it. 0 is ice, and the 0.6 it starts with suits most things |
| Bounciness | How much things bounce off it. 0 is a sack of sand, and 1 bounces back as high as it fell from |
| Acoustic material | What it is made of, to sound: Generic, Brick, Concrete, Ceramic, Gravel, Carpet, Glass, Plaster, Wood, Metal or Rock. Audio Sources with Occlusion on are heard through it as its material lets them (see [[Sounds and Audio Sources]]) |

The Inspector shows only the settings the chosen shape uses. When you select an Obj, the Scene view outlines its collider in green.

A collider grows and shrinks with its Obj's **Scale**. A box stretches along each axis. A sphere or a capsule can't stretch one way only, so it takes the largest of the scales across it.

Pick the simplest shape that fits. A box for a crate, a sphere for a ball, a capsule for anything tall and round, like a barrel or a person. Physics works these out far faster than anything shaped like the model itself, and players rarely notice the difference.

### Mesh colliders

A **Mesh** collider takes its shape from the Obj's own mesh, as Unity's Mesh Collider does. Use it for what has to fit exactly and never moves, such as the ground of a level, a ruined archway or a staircase. It follows the Obj's Mesh Renderer, so changing the mesh changes the collider, and the Scene view outlines its triangles.

Turn on **Convex** to wrap the mesh in its convex hull instead: the smallest shape round it with no hollows, as if shrink-wrapped. A hull is much quicker for physics, and it is the only kind a Rigidbody that physics moves can have. A Mesh collider on such a Rigidbody is always its hull, whether Convex is on or not, so a rock can tumble but a bowl won't hold anything.

## Rigidbodies

| Setting | What it does |
| --- | --- |
| Mass | How heavy it is, in kilograms. A heavy body pushes a light one aside |
| Is kinematic | Physics stops moving it. Your code or an animation moves it instead, and it pushes whatever is in its way. Use it for lifts, moving platforms and doors. Its speed is how far its Obj moved in the last physics step, so it is still the step its Obj stops, and a teleport gives it none |
| Use gravity | Whether it falls. Turn it off for things that float, like a balloon or a ship in space |
| Drag | How quickly it slows down as it moves through the air |
| Angular drag | How quickly it stops spinning |
| Continuous | Checks the whole path the body took in each step, so something fast, like a bullet, can't pass through a thin wall between one step and the next. It costs more, so only turn it on for fast, small things |
| Breaks | How much it breaks what was built in a Voxel Volume when it hits it hard: 1 as its weight and speed give, 0 never, 2 twice as much (see [[Voxel Volumes]]) |
| Freeze position | The axes, X, Y and Z, it never moves along, staying where it was put however it is hit or pushed (see [[#Holding to a plane]]) |
| Freeze rotation | The axes it never turns about |

A body that has come to rest goes to sleep and costs nothing until something hits it, or your code moves it. It still counts as touching what it rests on.

Physics moves bodies in fixed steps, 50 times a second, straight after each `FixedUpdate`, so physics code belongs in `FixedUpdate` as it does in Unity. Between steps, the Obj is shown part-way between where the last two steps put it, so it moves evenly on any display (see [[How Scripts Run]]).

## Character Controllers

| Setting | What it does |
| --- | --- |
| Height | How tall the character is, from its feet up |
| Radius | How wide it is |
| Slope limit | The steepest slope it can walk up, in degrees. Anything steeper, it slides down |
| Step offset | The highest step it climbs without jumping, in metres |
| Water push | How much flowing water carries it along, from 0 for not at all to 1 for as fast as the water flows once it is in up to its middle |
| Climbs | Whether it climbs ladders, vines, ropes and chains in a [[Block Worlds|Block World]]. On by default |
| Climb speed | How fast it climbs, in metres a second |
| Freeze position | The axes it never moves along, whatever it walks into, slides along or is shoved by |
| Freeze rotation | The axes its Obj is never turned about: a script's turn about them is taken back after each move, back to how it was turned when the game began moving it |

The character's capsule stands on the Obj's origin, so the Obj's position is where its feet are. Physics never pushes a character around on its own. It moves only when your code moves it, and gravity is up to your code too, so a jump is just a velocity upwards. Flowing water and shoves from scripts add to each move it makes (see [[Physics from Scripts#Pushing a character|Pushing a character]]).

A character standing on something that moves is carried with it: on a kinematic lift or platform, a floating rock drifting and turning, or a crate sliding along, each move it makes adds the speed of what is under its feet where it stands. The speed it gives back is its own, without its ground's, so code that keeps a character's speed from move to move, as for falling, never gathers it. A character put inside a deck's Obj rides it as part of it instead.

## Climbing ladders and ropes

In a [[Block Worlds|Block World]], a character whose **Climbs** is on holds any block it stands in or walks against that is a vine, a rope, a chain, or a block marked **Climbable** (see [[Climbing#Making a ladder|Making a ladder]]). While it holds on:

- Walking, whichever way, takes it up at its **Climb speed**. Walking into a ladder against a wall climbs the wall, and over the top it steps off onto the ground there.
- Standing still, it slips slowly down.
- A jump faster than it climbs lets go.
- `IsGrounded` is true, so code that adds gravity while in the air adds none, and the player can jump off.

Nothing in your code needs to change for this: `SimpleMove`, or `Move` with your own falling, climbs as it is. `IsClimbing` says whether it holds on now.

## Holding to a plane

A 2.5D game plays on a flat plane through a 3D world: everything moves left, right, up and down, and nothing toward or away from the camera. Tick **Freeze position Z** on the Rigidbodies and Character Controllers that should stay in it, and **Freeze rotation X** and **Y** on the bodies, so a crate knocked over spins only in the plane, never tipping toward the camera.

Physics holds the axes itself, in every step: a body's speed along a held axis, and its turning about one, are kept at nothing while it is pushed, hit and pulled, so nothing drifts and nothing has to be put back afterwards. A body stays on the plane through where it was put; set its Obj's position and the plane moves with it. A character holds its position the same way after each move, whatever it slides along. A body held on every axis can only be moved by your code, as a kinematic one, and a kinematic body is never held, as your code moves it where it likes.

Felled trees and pieces that break off what was built in a Voxel Volume tumble freely unless the volume's **Pieces In Plane** is ticked: then each is held to the plane through where it came loose, as the crate is (see [[Voxel Volumes]]).

## Joints

A **Joint** holds an Obj's Rigidbody to another Obj's, or to the spot it is in when it holds to nothing: a door on its hinges, a lamp on a chain, a trailer behind a car. Add one with **Add Component**, under **Physics**.

| Setting | What it does |
| --- | --- |
| Type | **Fixed** glues the two together where they are. **Hinge** turns about an axis, as a door does. **Ball** turns every way about a point, as a shoulder does. **Distance** keeps the Obj within a range of a point, as a weight on a rope |
| Connected | The Obj it holds to, which needs a Rigidbody. Leave it at None to hold the Obj to the world |
| Anchor | The hinge's or the ball's point, or the point a Distance joint hangs from, measured from the Obj's origin |
| Axis | The line a hinge turns about, in the Obj's own directions. Up, to start with |
| Use limits | Holds a hinge between two angles, in degrees, or a Distance joint between two lengths, in metres |

When the Obj is selected, the Scene view shows its joint in orange: a cross at the anchor, a hinge's axis through it, and a line to the Obj it holds to.

A joint is made where its Objs are when the game starts. A door whose hinge should be at its left edge, with the door's origin in its middle, has its anchor half the door's width to the left. A door that only opens one way has limits of 0 and 90.

## Triggers

A collider with **Is trigger** turned on is a zone rather than a solid thing. Nothing bumps into it, but physics notices when another collider enters it and when it leaves. Use triggers for checkpoints, doors that open as the player comes near, and pickups.

A trigger notices only colliders that physics moves: Objs with a Rigidbody, and characters. Two still colliders never touch each other.

## Layers that pass through each other

Every Obj is on a layer (see [[Objs and Components]]), and the project's **Collision Matrix** says which layers collide. Open it with **Edit Layers** from the command palette. It has a row for each layer you have named, and a tick for each pair: take a tick off and Objs on those two layers pass through each other. Hold the pointer over a tick to see which two layers it is for.

A ghost on a Ghost layer that does not collide with Walls walks through walls but still stands on the ground. A character collides as its Obj's layer does, so a Character Controller on Ghost walks through Walls too. Triggers follow the matrix as well.

The editor saves the pairs that don't collide in `voxear.toml`, by the layers' names:

```toml
[physics]
ignore = [["Ghost", "Walls"]]
```

A script can change the matrix while the game plays with `Physics.IgnoreLayerCollision`. The change lasts until the game stops.

## In scene files

Each component is a table on its Obj, and leaves out the settings you didn't change:

```toml
[[obj]]
id = 2
name = "Crate"
position = [0.0, 5.0, 0.0]
collider = {}
rigidbody = { mass = 20.0 }

[[obj]]
id = 3
name = "Checkpoint"
collider = { size = [4.0, 3.0, 1.0], trigger = true }

[[obj]]
id = 4
name = "Player"
character = { height = 1.7, radius = 0.35, freeze_position = { z = true } }

[[obj]]
id = 5
name = "Barrel"
collider = { shape = "capsule" }
rigidbody = { freeze_position = { z = true }, freeze_rotation = { x = true, y = true } }

[[obj]]
id = 6
name = "Archway"
collider = { shape = "mesh" }
[obj.renderer]
mesh = "Models/SM_Archway.fbx"
```

A joint names the Obj it holds to by its id in the same file:

```toml
[[obj]]
id = 5
name = "Door"
collider = { size = [1.0, 2.0, 0.1] }
rigidbody = {}
joint = { type = "hinge", anchor = [-0.5, 0.0, 0.0], limits = [0.0, 90.0] }
```

Prefabs keep their physics too. An instance that changes its prefab's collider saves the whole collider with the instance, as it does for lights and cameras.
