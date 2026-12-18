---
order: 2
---

A **Sprite Animator** plays a sprite as a flipbook: a torch's flame, a flag, a tuft of grass in the wind, a coin turning. Add it beside a [[Sprites|Sprite Renderer]] with **Add Component ▸ 2D ▸ Sprite Animator** and set **Frames**.

Its frames are the Sprite Renderer's sprite and the sprites after it in their sheet, in the order the sheet was cut. A sheet cut by a grid numbers its sprites row by row, so draw each animation's frames in a row. A whole picture is cut into as many equal columns as it has frames, so a strip of four frames side by side needs no sheet.

## Many at once

Animated sprites cost almost nothing each: nothing is written to an Obj as it plays, and each frame is picked as the view is drawn. A meadow of thousands of swaying tufts plays as cheaply as one.

Played together, a field of the same thing sways in step and looks mechanical. Two settings break it up:

- **Random Start** starts each at a frame of its own.
- **Ripple** makes each a little later the further it stands along X, so a wave crosses the field, as wind through grass. 0.1 to 0.2 seconds a metre reads well.

**Wind** ties it to the level's wind: at 1, a wind of strength 1 plays it twice as fast, and gusts hurry it along. It plays at its own pace in still air.

## Settings

| Setting | What it does |
| --- | --- |
| Frames | How many frames it plays. 1 is still |
| FPS | Frames a second at speed 1. Default 8 |
| Speed | Multiplies the frames a second: 0 holds it, 2 plays twice as fast |
| Play Mode | Loop goes round; Once stops on its last frame; Ping-Pong goes to the last and back, as a tuft bends and straightens |
| Playing | Off, it holds the frame it is on. On again, it carries on from there |
| Random Start | Starts at a frame of its own |
| Ripple | Seconds later it plays for each metre along X |
| Wind | How much the level's wind hurries it |

Animations play in the editor too, so a scene shows how it moves as you build it.

## Animated tiles

A tile plays its sprites the same way: add an `[animation]` table to its `.tile` file. A plain or rule tile's cells each play from their own place, with Random Start and Ripple taken from the cell; a terrain plays as one, so a pond's ripples drift across all of its water together.

```toml
kind = "terrain"
sprite = "Art/Terrain.sprites#2"

[animation]
frames = 3
fps = 3.0
```

## From scripts

```csharp
// The easy way: a torch flickering through four frames.
torch.AddSpriteAnimator().Frames = 4;

// The full way: a tuft that sways out of step with its neighbours, faster in gusts.
var sway = tuft.AddSpriteAnimator();
sway.Frames = 6;
sway.Fps = 6f;
sway.Mode = FlipbookMode.PingPong;
sway.Ripple = 0.15f;
sway.Wind = 1f;

// A chest's lid opening once when it is opened, and again next time.
lid.SpriteAnimator!.Restart();
```
