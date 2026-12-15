---
order: 3
---

A **Camera Rig** moves a camera so a group of Objs stays in view: the players of a co-op game, a ball and the two teams after it, a boss and whoever is fighting it. As they spread apart it pulls back to keep them all on screen, and as they gather it comes in again. It also shakes the camera, when a script asks or when a player lands hard.

## Keeping two players in view

1. Select the camera.
2. Choose **Add Component ▸ Rendering ▸ Camera Rig**.
3. Drag each player from the Hierarchy onto **Add Target**.

Play, and the camera frames both players wherever they go. The rig moves its Obj only while playing; in the editor the camera stays where you put it.

Select the camera and the Scene view shows what the rig frames, for the Game view's usual shape: the frame it keeps in view in blue, the players' box with the margin round it in grey, with a cross on each player, and the dead zone in orange in the middle of the frame. While editing it is where the rig would look with the players where they stand; while playing, where it looks now, easing after them.

## A side-on game

Turn on **Side View** for a game played from the side, as a platformer. The camera then looks along +Z, square to the X–Y plane, and the players move left, right, up and down on the screen. Lay the level out along X and Y.

Off, the rig keeps the way its camera faces, so a camera tilted down over a level frames the players from above as it follows them. Turn the camera in the editor to choose the angle.

## How much it sees

Zoom is measured as an orthographic camera's **Size** is: half the height kept in view, in metres. **Min Size** is the nearest it comes in, when the players stand together; **Max Size** the farthest it pulls back, when they are far apart. A perspective camera gets its size by its distance from the players, an orthographic one by its Size.

**Margin** is the room kept round the players, sideways and up and down, so no one stands at the edge of the screen. The picture's shape counts: a wide screen fits players further apart side by side than one above the other.

## Smoothing and the dead zone

**Follow Damping** is about how long, in seconds, the camera takes to catch up with the players, and **Zoom Damping** how long it takes to zoom in or out. 0 keeps up at once. A little damping hides a jump or a sudden turn; too much and a running player reaches the edge.

**Dead Zone** is how far, sideways and up and down, the players' middle may wander before the camera follows. A player hopping on the spot then leaves the camera still.

## Shakes

A shake jolts the camera by an amount in metres and fades out over a time in seconds. Shakes at once add up.

```csharp
// A heavy door slams: this camera shakes a fifth of a metre for half a second.
rig.Shake(0.2f, 0.5f);

// An explosion: every player's camera shakes.
CameraRig.ShakeAll(0.6f, 1.2f);
```

**Shake Frequency** is how fast the jolts come, and **Shake Turn** how far the camera turns as it jolts, in degrees for each metre. Turn on **Shake On Impacts** and a player stopping suddenly, as from a long fall or running into a wall, shakes the camera by how much faster than **Impact Speed** they were going. Walking and jumping never do.

A rig with no targets keeps its camera where it is, and still shakes it.

## Settings

| Setting | What it does |
| --- | --- |
| Targets | The Objs kept in view. Drop an Obj on **Add Target** to add it; pick None in a target's row to take it out |
| Side View | Looks along +Z, square to the X–Y plane, for a side-on game. Off, it keeps the camera's own turn |
| Margin | Room kept round the targets, sideways and up and down, in metres. Default 2 by 1.5 |
| Min Size | The nearest it zooms in, as half the height kept in view, in metres. Default 4 |
| Max Size | The farthest it zooms out, in metres. Default 30 |
| Dead Zone | How far the targets' middle moves, sideways and up and down, before the camera follows, in metres. Default 0.5 |
| Follow Damping | About how long the camera takes to catch up, in seconds. Default 0.3 |
| Zoom Damping | About how long zooming takes, in seconds. Default 0.6 |
| Shake Frequency | How fast shakes jolt, in jolts a second. Default 12 |
| Shake Turn | How far shakes turn the camera, in degrees for each metre. Default 3 |
| Shake On Impacts | Whether a target stopping suddenly shakes the camera |
| Impact Speed | How fast a target must have been going, in metres a second, for stopping to shake the camera. Default 8 |

## From a script

```csharp
var rig = Camera.Obj.AddCameraRig();
foreach (var player in players)
{
	rig.AddTarget(player);
}
rig.SideView = true;
rig.Margin = new Vector2(3f, 2f);
rig.MinSize = 5f;
rig.MaxSize = 20f;
rig.FollowDamping = 0.2f;
rig.ShakeOnImpacts = true;
```

`Obj.CameraRig` gives an Obj's rig. `Targets` reads or sets the whole list, and `AddTarget`, `RemoveTarget` and `ClearTargets` change it. `Size` is how much it keeps in view now, and `Shaking` how far its shakes jolt it. `Snap()` puts it straight where its targets have it on the next frame, with no easing, as when a level starts or the players are moved somewhere else.

## In scene files and from tools

A scene keeps a rig beside its camera, its targets by their place in the same file:

```toml
[obj.camera_rig]
targets = [4, 5]
side_view = true
margin = [2.0, 1.5]
min_size = 4.0
max_size = 30.0
```

`field.set` sets each row on the `camera_rig` component by these names: `side_view`, `margin`, `min_size`, `max_size`, `dead_zone`, `follow_damping`, `zoom_damping`, `shake_frequency`, `shake_turn`, `shake_on_impacts` and `impact_speed`. The targets are `targets`, `targets#2` and on, one for each, and the next one after them adds another: `vox editor call field.set obj="Main Camera" component=camera_rig field=targets value="Player One"`. While playing, `vox editor call camera_rig.shake obj="Main Camera" amount=0.5 duration=1` shakes a rig, or every rig with no `obj`. `vox mcp` gives the same to an AI (see [[Driving the Editor from a Terminal]]).
