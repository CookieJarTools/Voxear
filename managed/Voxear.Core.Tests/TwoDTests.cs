namespace Voxear.Tests;

/// <summary>The 2D API with no engine behind it: no Obj has its parts, every value reads as none, nothing throws.</summary>
internal static class TwoDTests
{
	[Test]
	private static void NoObjHasTwoDPartsWithoutTheEngine()
	{
		var drawn = Obj.None.AddSpriteRenderer();
		drawn.Sprite = Sprite.None;
		drawn.FlipX = true;
		drawn.Order = 3;
		Check.True(!drawn.IsValid && !drawn.FlipX && drawn.Order == 0 && drawn.Sprite == Sprite.None, "no sprite renderer to read");

		var sway = Obj.None.AddSpriteAnimator();
		sway.Frames = 6;
		sway.Mode = FlipbookMode.PingPong;
		sway.Restart();
		Check.True(!sway.IsValid && sway.Frames == 4 && sway.Mode == FlipbookMode.Loop && sway.Playing, "no animator: its defaults");

		var map = Obj.None.AddTilemap();
		Check.True(!map.Set(1, 2, TileAsset.None), "nothing to paint");
		Check.True(map.Fill(0, 0, 3, 3, TileAsset.None) == 0 && map.Flood(0, 0, TileAsset.None) == 0, "nothing to fill");
		Check.True(map.Get(1, 2) == TileAsset.None && map.Count() == 0, "no tilemap to read");
		map.Clear();

		var light = Obj.None.AddLight2D();
		light.Kind = Light2DKind.Spot;
		light.Points = [new System.Numerics.Vector2(1f, 2f)];
		Check.True(light.Points.Length == 0 && light.Kind == Light2DKind.Point, "no light to read: its defaults");

		var pixels = Obj.None.AddPixelPerfectCamera();
		pixels.ReferenceWidth = 320;
		Check.True(pixels.ReferenceWidth == 320, $"no camera to read, so its default: {pixels.ReferenceWidth}");

		Check.True(!Sprite.None.IsSet && Sprite.None.ToString().Length > 0, Sprite.None.ToString());
		Check.True(TileAsset.Load("") == TileAsset.None, "an empty path is no tile");
	}
}
