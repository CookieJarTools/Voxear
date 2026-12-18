---
order: 1
---

A **Sprite Renderer** draws a sprite at its Obj: a picture, or a part of one. Add it with **Add Component ▸ 2D ▸ Sprite Renderer**, then pick its **Sprite**.

Any picture in the project can be a sprite whole. It is drawn sixteen pixels to a metre, with its middle at the Obj, its pixels kept sharp.

## Sprite sheets

A **sprite sheet** is a `.sprites` file: a picture cut into sprites, each with its own rectangle, pivot and borders, and how many of its pixels make a metre. Make one with **Create ▸ Sprite Sheet**, pick its picture, then cut it in its Inspector:

- **Grid** cuts it into cells of the size you give, leaving out cells with nothing in them.
- **Islands** cuts round each patch of pixels that are not see-through.

Cutting again keeps each sprite that is cut in the same place: its number, name, pivot and borders. Anything that draws it keeps drawing it.

| Setting | What it does |
| --- | --- |
| Picture | The picture its sprites are cut from |
| Normal Map | A picture the same size whose colours are the sprites' normals, for [[2D Lights]] to shade them by |
| Pixels Per Unit | How many of its pixels make a metre. Default 16 |
| Filter | Point keeps pixels sharp; Smooth blends between them |

Each sprite has a **Pivot**, where its Obj stands on it from its bottom left, as a share of its size, and **Borders**, the pixels kept unstretched at each side when it is drawn Sliced.

## Sprite Renderer

| Setting | What it does |
| --- | --- |
| Sprite | The picture drawn whole, or a sprite from a sheet |
| Color, Alpha | Multiply the sprite's colours and how much it shows |
| Flip X, Flip Y | Mirror it left to right, or top to bottom |
| Draw Mode | Simple draws it at its own size. Sliced keeps its corners and stretches its sides and middle by its borders, for a panel or a platform of any width. Tiled repeats it |
| Size | How large a Sliced or Tiled sprite is drawn, in metres |
| Sorting Layer | Later layers are drawn over earlier ones |
| Order in Layer | Within a layer, higher is drawn over lower |
| Lit | Takes the light of [[2D Lights]]. Off, it shows its colours as they are |

Sprites in the same layer and order are drawn far to near, by Z.

## Atlases

A **sprite atlas** is a `.spriteatlas` file listing sheets. In the editor each sheet draws from its own picture; a build packs every sprite of the listed sheets into one picture, with a few pixels between them filled with each sprite's own edge so none bleeds into the next, and the game draws them from it. A picture all of whose sprites were packed is left out of the build.

## From scripts

```csharp
// The easy way: a coin, drawn whole.
coin.AddSpriteRenderer().Sprite = Sprite.Of(Texture.Load("Art/Coin.png"));

// The full way: the hero's fourth sprite, facing left, over the scenery.
var drawn = hero.SpriteRenderer!;
drawn.Sprite = Sprite.In(SpriteSheetAsset.Load("Art/Hero.sprites"), 3);
drawn.FlipX = true;
drawn.SortingLayer = 2;
```

A `SpriteSheetAsset` field picks a sheet in the Inspector. `vox editor call sprite_sheet.slice` cuts a sheet as its Inspector does.
