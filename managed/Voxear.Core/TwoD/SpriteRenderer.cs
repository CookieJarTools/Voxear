using System;
using System.Numerics;
using System.Text.Json.Nodes;
using Voxear.Interop;

namespace Voxear;

/// <summary>How a Sprite Renderer draws its sprite.</summary>
public enum SpriteDrawMode
{
	/// <summary>At its own size, scaled by the Obj.</summary>
	Simple,

	/// <summary>At its Size, its corners kept and its sides and middle stretched by its sheet's borders.</summary>
	Sliced,

	/// <summary>At its Size, its middle repeated.</summary>
	Tiled,
}

/// <summary>
/// An Obj's Sprite Renderer: a sprite drawn in the XY plane at the Obj, facing the camera down Z. Get it with
/// Obj.SpriteRenderer, or give an Obj one with Obj.AddSpriteRenderer.
/// <code>
/// // The easy way: a coin, drawn whole.
/// coin.AddSpriteRenderer().Sprite = Sprite.Of(Texture.Load("Art/Coin.png"));
///
/// // The full way: the hero, facing left, over the scenery and tinted red as it is hit.
/// var drawn = hero.SpriteRenderer!;
/// drawn.FlipX = true;
/// drawn.SortingLayer = 2;
/// drawn.Color = new Color(1f, 0.4f, 0.4f);
/// </code>
/// </summary>
public sealed class SpriteRenderer : WholeComponent
{
	internal SpriteRenderer(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.SpriteRenderer)
	{
	}

	/// <summary>The sprite it draws.</summary>
	public Sprite Sprite
	{
		get => Sprite.FromKey(Settings()["sprite"]?.GetValue<string>());
		set => Change("sprite", value.IsSet ? value.Key : null);
	}

	/// <summary>Multiplies the sprite's colours and alpha.</summary>
	public Color Color
	{
		get => TwoDJson.Colour(Settings()["color"], Color.White);
		set => Change("color", TwoDJson.Of(value));
	}

	/// <summary>Draws it mirrored left to right.</summary>
	public bool FlipX
	{
		get => Switch("flip_x", false);
		set => Change("flip_x", value);
	}

	/// <summary>Draws it mirrored top to bottom.</summary>
	public bool FlipY
	{
		get => Switch("flip_y", false);
		set => Change("flip_y", value);
	}

	/// <summary>The sorting layer it is drawn in, by its place in the project's list: later layers are drawn over earlier ones.</summary>
	public int SortingLayer
	{
		get => (int)Number("sorting_layer", 0f);
		set => Change("sorting_layer", value);
	}

	/// <summary>Its order in its sorting layer: higher is drawn over lower.</summary>
	public int Order
	{
		get => (int)Number("order", 0f);
		set => Change("order", value);
	}

	/// <summary>How it is drawn: whole, sliced by its borders, or tiled.</summary>
	public SpriteDrawMode DrawMode
	{
		get => Choice("draw_mode", SpriteDrawMode.Simple);
		set => Change("draw_mode", PostJson.Of(value));
	}

	/// <summary>Sliced or tiled, how large it is drawn, in metres.</summary>
	public Vector2 Size
	{
		get => Two("size", Vector2.One);
		set => Change("size", PostJson.Of(Vector2.Max(value, Vector2.Zero)));
	}

	/// <summary>Whether 2D lights light it; off, it shows its colours as they are.</summary>
	public bool Lit
	{
		get => Switch("lit", true);
		set => Change("lit", value);
	}

	internal static SpriteRenderer? Of(Obj obj)
	{
		var drawn = new SpriteRenderer(obj);
		return drawn.IsValid ? drawn : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Sprite Renderer";
	}
}

/// <summary>The colours and shapes 2D components write as JSON.</summary>
internal static class TwoDJson
{
	public static Color Colour(JsonNode? read, Color otherwise)
	{
		if (read is not JsonArray { Count: >= 3 } parts)
		{
			return otherwise;
		}
		var alpha = parts.Count > 3 ? parts[3]!.GetValue<float>() : 1f;
		return new Color(parts[0]!.GetValue<float>(), parts[1]!.GetValue<float>(), parts[2]!.GetValue<float>(), alpha);
	}

	public static JsonArray Of(Color color)
	{
		return [color.R, color.G, color.B, color.A];
	}

	public static Vector2[] Points(JsonNode? read)
	{
		if (read is not JsonArray points)
		{
			return [];
		}
		var found = new Vector2[points.Count];
		for (var at = 0; at < found.Length; at++)
		{
			var point = points[at]!.AsArray();
			found[at] = new Vector2(point[0]!.GetValue<float>(), point[1]!.GetValue<float>());
		}
		return found;
	}

	public static JsonArray Of(ReadOnlySpan<Vector2> points)
	{
		var written = new JsonArray();
		foreach (var point in points)
		{
			written.Add(new JsonArray(point.X, point.Y));
		}
		return written;
	}
}
