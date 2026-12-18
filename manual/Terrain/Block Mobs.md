---
order: 20
---

A **Block Mob** walks an Obj through a [[Block Worlds|Block World]] by itself. Tell it where to go, or leave it to wander, and it finds its own way over the blocks: round walls, up steps one block high, and down drops. It is what makes an animal, a villager or a monster move about. It walks as a [[Nav Agents|Nav Agent]] walks; give the Obj a Nav Agent of its own to use that agent's settings, such as how it moves.

A Block Mob only moves the Obj. To see a creature walk, the Obj also needs a model and something to animate it: a [[Box Models|box model]] and a [[Mob Motion]] are made for this.

## Making a creature that wanders

1. Drag a box model into a level that has a Block World, and put it on the ground.
2. With the Obj selected, choose **Add Component ▸ Terrain ▸ Block Mob**. The Obj is given a **Character Controller** as well, which is what holds it on the blocks. Set the controller's **Height** and **Radius** to fit the model.
3. Choose **Add Component ▸ Animation ▸ Mob Motion**, so its legs step as it goes.
4. Set **Wander** on the Block Mob to how far it may stray, such as 8.

Press Play. The creature walks to somewhere nearby, stands a while, and goes somewhere else. Drag the Obj into the Project panel to make a prefab of it, and place or spawn as many as you like.

## Settings

| Setting | What it does |
| --- | --- |
| Speed | How fast it walks, in metres a second |
| Turn Speed | How fast it turns to face the way it goes, in degrees a second |
| Swims | On, it swims up in water too deep to stand in. Off, it sinks and walks the bottom |
| Opens Doors | On, it opens a shut door, trap door or fence gate as it comes to it and walks through. Off, it goes round |
| Climbs | On, it climbs vines, ropes, chains and ladders on its way. Off, it goes round |
| Wander | How far from where it starts it wanders by itself, in metres. 0 stands still until a script tells it where to go |

## How a Block Mob finds its way

- It walks straight from corner to corner of its way, across open ground at any angle, never through the corner of a wall or over the edge of a ledge it would fall from.
- It climbs a step **one block** high, and up slabs and stairs. Anything higher is a wall, and it goes round.
- It drops down up to **three blocks**.
- It needs as many clear blocks over the ground as its Character Controller is high.
- It wades water one block deep, but would rather not. With **Swims** on it swims across deeper water; off, it goes round. If it ends up in deep water anyway, it swims.
- It jumps a gap one or two blocks across rather than go the long way round.
- It stops at a shut door, unless **Opens Doors** is on: then it opens the door as it comes to it, leaves it open, and walks through. A villager opens doors; a pig does not.
- With **Climbs** on, it climbs vines, ropes, chains and blocks marked **Climbable**, up a cliff and over its top (see [[Climbing]]).
- It finds its way in the background, so a field full of mobs costs the frame little. A long way, across many chunks, is worked out a few chunks at a time as it walks.
- It goes round other mobs, [[Nav Agents]] and the player, and they go round it.
- It looks for a new way when blocks along its way are placed or dug, when what it follows moves, and about once a second.

A place it cannot reach is not an error. It goes as near as it can, and looks again. In a world without end, it cannot find a way through ground that has not been made yet: it goes as far as the made ground lets it.

## Telling a Block Mob where to go from a script

```csharp
using System.Numerics;
using Voxear;

namespace Game;

public sealed class Pet : Behaviour
{
	public Obj owner;

	protected override void Update()
	{
		var mob = Obj.BlockMob;
		var far = Vector3.Distance(owner.Position, Obj.Position) > 6f;
		if (far)
		{
			mob.Follow(owner, 2f);
		}
		else if (mob.Arrived)
		{
			mob.Wander(4f);
		}

		Obj.MobMotion.LookAt(owner.Position + Vector3.UnitY * 1.6f);
	}
}
```

| Call | What it does |
| --- | --- |
| `Obj.AddBlockMob()` | Gives the Obj a Block Mob, and a Character Controller when it has none |
| `MoveTo(point)` | Walks to a point in the world |
| `Follow(obj, near)` | Walks after an Obj wherever it goes, and stops within `near` metres of it |
| `Wander(radius)` | Goes here and there, no further than `radius` metres from where it is now |
| `Stop()` | Stands where it is |
| `Arrived` | True when it is where it was sent, or has nowhere to go |
| `Goal` | What it is doing: `Stand`, `MoveTo`, `Follow` or `Wander` |
| `Speed`, `TurnSpeed`, `Swims`, `OpensDoors`, `Climbs` | Its settings |

[[Mob Motion]] has its own calls for what a Block Mob cannot know: `LookAt(point)` and `LookAhead()`, `Attack()` and `Hurt()`.

## Not done yet

- Health, damage, drops, spawning and what a creature decides to do. A Block Mob walks where it is told; deciding is a game's own, or a package's.
- Flying and swimming creatures that find ways through air or water.
- Block Mobs over the network sent by the engine. Only the machine with authority over a mob moves it, the server for a server's mobs; a game sends where each one is and calls `MobMotion.MoveAs` so it walks as it moves.
