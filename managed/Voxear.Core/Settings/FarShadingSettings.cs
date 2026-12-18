using System.Text.Json.Nodes;

namespace Voxear;

/// <summary>
/// How far ground keeps its shape past the sun's real-time shadows, as Project Settings ▸ Far Shading has it; changed
/// with ProjectSettings.ChangeFarShading.
/// </summary>
public sealed class FarShadingSettings
{
	/// <summary>Whether far hills cast shadows and darken their valleys past the sun's real-time shadows.</summary>
	public bool Enabled = true;

	/// <summary>How far from the camera far ground is shaded, each way, in metres.</summary>
	public float Distance = 8000f;

	/// <summary>How many texels a side its map has: twice the distance over this is a texel's size.</summary>
	public int Resolution = 2048;

	internal static FarShadingSettings Read(JsonObject from)
	{
		var settings = new FarShadingSettings();
		settings.Enabled = SettingsJson.Read(from, "enabled", settings.Enabled);
		settings.Distance = SettingsJson.Read(from, "distance", settings.Distance);
		settings.Resolution = SettingsJson.Read(from, "resolution", settings.Resolution);
		return settings;
	}

	internal JsonObject ToNode()
	{
		return new JsonObject
		{
			["enabled"] = Enabled,
			["distance"] = Distance,
			["resolution"] = Resolution,
		};
	}
}
