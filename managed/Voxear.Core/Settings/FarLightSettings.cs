using System.Text.Json.Nodes;

namespace Voxear;

/// <summary>
/// How lights too far off to light anything glow as small points, as Project Settings ▸ Far Lights has them; changed
/// with ProjectSettings.ChangeFarLights. Each Light's FarGlow turns its own off.
/// </summary>
public sealed class FarLightSettings
{
	/// <summary>Whether lights glow far off at all.</summary>
	public bool Enabled = true;

	/// <summary>How bright the points are, times the light each lamp gives at that distance.</summary>
	public float Strength = 1f;

	/// <summary>How wide each point is drawn, in pixels at 1080 rows.</summary>
	public float Size = 2f;

	/// <summary>How far off lights still glow, in metres; they fade out over the last fifth.</summary>
	public float Distance = 20000f;

	internal static FarLightSettings Read(JsonObject from)
	{
		var settings = new FarLightSettings();
		settings.Enabled = SettingsJson.Read(from, "enabled", settings.Enabled);
		settings.Strength = SettingsJson.Read(from, "strength", settings.Strength);
		settings.Size = SettingsJson.Read(from, "size", settings.Size);
		settings.Distance = SettingsJson.Read(from, "distance", settings.Distance);
		return settings;
	}

	internal JsonObject ToNode()
	{
		return new JsonObject
		{
			["enabled"] = Enabled,
			["strength"] = Strength,
			["size"] = Size,
			["distance"] = Distance,
		};
	}
}
