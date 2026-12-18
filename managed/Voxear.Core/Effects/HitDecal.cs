using System;
using System.Numerics;
using System.Text.Json.Nodes;

namespace Voxear;

/// <summary>
/// The decal a Particle System leaves where each of its particles strikes something, laid along the surface it struck
/// and faded out over the last fifth of its Life. Its particles need Collision for it.
/// <code>
/// sparks.Collision = ParticleCollision.Depth;
/// sparks.HitDecal = new HitDecal { Picture = DecalPicture.Scorch, Glow = 4f, Life = 10f };
/// </code>
/// </summary>
public sealed class HitDecal
{
	/// <summary>The picture each lays down.</summary>
	public DecalPicture Picture { get; set; } = DecalPicture.Scorch;

	/// <summary>What each tints what it lies on: black darkens, white leaves it be.</summary>
	public Color Color { get; set; } = new(0.05f, 0.04f, 0.035f);

	/// <summary>How much each shows, 0 to 1.</summary>
	public float Opacity { get; set; } = 1f;

	/// <summary>How brightly each glows as it is left, cooling over the first fifth of its life; 0 for none.</summary>
	public float Glow { get; set; }

	/// <summary>The colour each glows.</summary>
	public Color GlowColor { get; set; } = new(1f, 0.35f, 0.08f);

	/// <summary>How wide each is, in metres, somewhere between the two.</summary>
	public Vector2 Size { get; set; } = new(0.3f, 0.5f);

	/// <summary>How long each lasts, in seconds.</summary>
	public float Life { get; set; } = 20f;

	/// <summary>The share of strikes that leave one, 0 to 1.</summary>
	public float Chance { get; set; } = 1f;

	/// <summary>The least speed, in metres a second, a particle strikes at to leave one.</summary>
	public float LeastSpeed { get; set; } = 1f;

	/// <summary>Drawn in this many square pixels across, as block textures are; 0 for smooth.</summary>
	public int Pixels { get; set; }

	internal JsonObject ToJson()
	{
		return new JsonObject
		{
			["picture"] = Picture.Key,
			["color"] = PostJson.Of(Color),
			["opacity"] = Math.Clamp(Opacity, 0f, 1f),
			["glow"] = Math.Max(Glow, 0f),
			["glow_color"] = PostJson.Of(GlowColor),
			["size"] = new JsonArray(Math.Max(Size.X, 0.01f), Math.Max(Size.Y, Math.Max(Size.X, 0.01f))),
			["life"] = Math.Max(Life, 0.1f),
			["chance"] = Math.Clamp(Chance, 0f, 1f),
			["least_speed"] = Math.Max(LeastSpeed, 0f),
			["pixels"] = Math.Clamp(Pixels, 0, 256),
		};
	}

	internal static HitDecal? FromJson(JsonObject? json)
	{
		if (json is null)
		{
			return null;
		}
		var made = new HitDecal { Picture = DecalPicture.FromKey(json["picture"]?.GetValue<string>()) };
		var color = made.Color;
		PostJson.Read(json, "color", ref color);
		var glowColor = made.GlowColor;
		PostJson.Read(json, "glow_color", ref glowColor);
		made.Color = color;
		made.GlowColor = glowColor;
		made.Opacity = json["opacity"]?.GetValue<float>() ?? made.Opacity;
		made.Glow = json["glow"]?.GetValue<float>() ?? 0f;
		if (json["size"] is JsonArray { Count: 2 } size)
		{
			made.Size = new Vector2(size[0]!.GetValue<float>(), size[1]!.GetValue<float>());
		}
		made.Life = json["life"]?.GetValue<float>() ?? made.Life;
		made.Chance = json["chance"]?.GetValue<float>() ?? made.Chance;
		made.LeastSpeed = json["least_speed"]?.GetValue<float>() ?? made.LeastSpeed;
		made.Pixels = json["pixels"]?.GetValue<int>() ?? 0;
		return made;
	}
}
