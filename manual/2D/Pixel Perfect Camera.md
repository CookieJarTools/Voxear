---
order: 5
---

Pixel art scaled by an odd amount turns uneven: some of its pixels two of the screen's wide, some three, and they shimmer as the camera moves. A **Pixel Perfect Camera** keeps every art pixel a whole, square block of the screen's, at any window size.

Add it to the camera with **Add Component ▸ 2D ▸ Pixel Perfect Camera**. It makes the camera orthographic and sizes it so the art fills the screen at the largest whole scale its reference fits: at 320 by 180, a 1920 by 1080 window shows each art pixel as six by six.

| Setting | What it does |
| --- | --- |
| Pixels Per Unit | How many of the art's pixels make a metre. Match your sprite sheets'. Default 16 |
| Reference Resolution | How many art pixels the screen is made to show, across and up. Default 320 by 180 |
| Upscale | Draws the scene at the art's own pixels and enlarges it, so turned and scaled sprites keep square pixels too |
| Pixel Snapping | With Upscale, moves the camera by whole art pixels, so nothing crawls as it glides |

A window that is not a whole number of references across shows a little more of the level at the sides, never a blurred picture.

```csharp
var pixels = camera.AddPixelPerfectCamera();
pixels.PixelsPerUnit = 16f;
pixels.ReferenceWidth = 320;
pixels.ReferenceHeight = 180;
```
