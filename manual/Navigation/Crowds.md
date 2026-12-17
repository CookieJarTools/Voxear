---
order: 13
---

A world can have hundreds of characters walking about, and most of them are far from the camera. **Crowds** gives each one a **tier** every frame by how near it is, and does less for those further out, so a town full of villagers costs little more than the few beside you.

| Tier | Where | What it gets |
| --- | --- | --- |
| Near | Within 40 m | Everything, every step and frame |
| Middle | Out to 150 m | Plans its way every 2nd step, posed every 2nd frame |
| Far | Beyond that | Plans every 4th step, moves every 2nd, posed every 4th frame |

Distances are measured from the game's camera, and on a server from every player too, so a character near any player is near. With no camera at all, as on a server with no players yet, every character is near.

Every Obj with a **Nav Agent**, a **Block Mob**, a **Mob Motion**, a **Motion Matcher** or an **Animator** is in a tier. Nothing needs adding.

## What each tier does less of

- **Planning:** between its plans, a Nav Agent goes on the way it last planned, at the velocity it last chose. It plans at once whenever it is sent somewhere new or a search it asked for is waiting.
- **Moving:** a far Nav Agent moves every few steps, each move covering the time of the steps it missed.
- **Posing:** a Mob Motion or Motion Matcher keeps its pose between poses, then poses for the whole time since. A Motion Matcher whose clips move its Obj (root motion), or that is playing an action, is posed every frame wherever it is.
- **Motion matching:** beyond the near tier a Motion Matcher searches less often (its **Search Every** times **Search time ×**), and lets its feet follow its clips rather than holding them where they came down. In the far tier it plays the clip of its state nearest how fast it goes, on the GPU, its feet in step with the ground it covers, and the clip it stands with when it stops. Out of the near tier its searches go to the GPU, all of the crowd's together, unless its **Search On** says otherwise (see [[Motion Matching]]).

Box models are cheap to pose and draw however many there are: each box follows its bone where it is drawn, with no skinning. Mob Motion poses them on several threads.

## Skinned characters

Characters made of skinned meshes, such as imported humans, are skinned on the GPU into **posed vertices**, which every pass then draws. What that costs is kept in bounds:

- **Room of their own.** Posed vertices have a pool set in **Project Settings ▸ Quality ▸ Characters ▸ Posed vertices**: a million by default, about forty characters of 8,000 vertices. A character there is no room for is posed where it is drawn instead, by its bones, which costs a little more in each pass but is never left standing at rest. At 0 every character is posed that way.
- **Only what is seen.** A character no camera can see, nor see its shadow, keeps the pose it was last skinned in until one can.
- **Shared poses.** Beyond the near tier, an **Animator** whose clip loops, with no root motion, plays it at the nearest fifteenth of a second, and every such character on the same clip of the same model shares that one pose: a hundred walkers far off are skinned a handful of times.
- **Played on the GPU.** In the far tier such an Animator is not posed at all. Its clip is baked the first time it plays on a model, and the GPU poses the character from the baked frames: five thousand walkers far off cost about what a thousand posed ones did. Anything hanging from the character, such as a held sword, keeps it posed as usual, so the sword follows its hand.

## Setting the tiers

Open **Project Settings ▸ Crowds**:

- **Tiers** turns tiers on or off and sets the **Near** and **Middle** distances.
- **Middle** and **Far** set how many steps between plans and moves, how many frames between poses, and how much longer a Motion Matcher waits between searches.

## One character's own tier

Choose **Add Component ▸ Navigation ▸ Crowd Member** on an Obj to put its tier in its own hands:

- **Tier:** **By Distance** as the rest, or always **Near**, **Middle** or **Far**. A boss that must never stutter is always Near; a flock of birds overhead can always be Far.
- **Importance:** scales the distances it is measured by. At 2 it stays near twice as far out; at 0.5, half as far.
- **Keep as Record:** far beyond the streamed world, its Obj goes and it is kept as a record (see below).

## From a script

```csharp
// The boss never stutters; villagers go as records when no one is near.
boss.AddCrowdMember().Tier = CrowdTier.Near;
villager.AddCrowdMember().KeepAsRecord = true;

// Fewer characters near on a slow machine, and how many there are.
Crowds.Near = 25f;
var counts = Crowds.Counts;
Log.Info($"{counts.Near} near, {counts.Middle} middle, {counts.Far} far, {counts.Records} kept as records");
```

| Member | What it does |
| --- | --- |
| `Obj.CrowdMember`, `Obj.AddCrowdMember()` | The Obj's Crowd Member, or a new one |
| `Tier`, `Importance`, `KeepAsRecord` | Its settings |
| `TierNow` | The tier it is in this frame |
| `Crowds.Near`, `Crowds.Middle`, `Crowds.RecordsBeyond`, `Crowds.Enabled` | The distances, set for the game as it plays |
| `Crowds.Counts` | How many are near, middle and far, and kept as records |
| `CrowdRecords.Capture()`, `CrowdRecords.Apply(bytes)` | The records, for a game's own saves |

The editor link's `crowds.get` (and `vox editor call crowds.get`) gives the same counts and distances, with how the renderer posed the frame's characters.

## Characters far away

A world can hold thousands of characters, most of them nowhere near anyone. A Crowd Member with **Keep as Record** on, made from a prefab, becomes a **record** once it is further than **Project Settings ▸ Crowds ▸ Records beyond** (250 m) from the camera and every player: a few numbers saying which prefab it is, where it is, where it was sent and the rest of its way there, and how fast it walks. Its Obj goes.

- **It walks on.** Once a second a record walks along its way, then straight on to where it was sent, and stops there. The ground round it need not be there.
- **It comes back.** Within Records beyond less 30 m, it is made again from its prefab where it got to, a few a frame, and sent on where it was going.
- **Saves keep it.** A save of the scene keeps every record, in about 18 bytes each; `CrowdRecords.Capture` and `CrowdRecords.Apply` keep them in a game's own saves.

- **It is drawn far off.** Records within **Draw records within** (600 m) of the camera are drawn as their prefab's models, nothing else of them there, walking smoothly where their record walks and playing their clips on the GPU: their Animator's clip, or else a clip named for walking while they walk and one named for idling or standing while they stand. Up to 2,000 are drawn, the nearest first.
- **Players see them too.** On a server each player is sent the records within Draw records within of them as they join, whenever records come and go, and every five seconds as they move about. Their machine walks them on between and draws them, but never makes Objs of them: that is the server's to do.

A record comes back as a new Obj, so a script that held the old one sees it gone: keep what a character is in its prefab, and find it again by what it is rather than holding on to it. Records are kept on the server, or by a game playing alone, and only in the level's own dimension.

## Far figures from a game's own numbers

A game that keeps its own characters while they are far off, as a town's residents with their day's routine, draws them far off with `FarFigures`. Each figure is a prefab's models at a place, standing or walking, drawn as records are: within Draw records within, the nearest 2,000 of records and figures together.

```csharp
var figures = residents
	.Where(resident => resident.IsFar)
	.Select(resident => new FarFigure(resident.Id, resident.Prefab, resident.Position, resident.Yaw, resident.Speed))
	.ToArray();
FarFigures.Set(figures);
```

- **Set the whole list again** every second or so. A figure keeps its **Id** from one set to the next, so it walks smoothly on to where it is set now, rather than jumping. One left out goes.
- **Speed** picks its clip: 0 plays its idle clip, more plays its walk.
- `FarFigures.Clear()` draws none. The list also goes when another level is opened.
- **In a session** each machine sets and draws its own figures from what it works out, so nothing is sent.

## Playing together

On a server the tiers are measured from every player, and each player is sent the crowd by how near it is to them: every tick near, 20 times a second in the middle distance, 5 times far, and nothing beyond Records beyond. See [[Sharing Objs]].

## Seeing it work

The Profiler's counts show **Posed parts**: how many skinned and how many posed by their bones; **Posed elsewise**: how many posed where drawn for want of room, left as they were out of sight, sharing another's pose, and playing a baked clip; and **Posed at rest**, which should be none.
