using System;
using System.Text.Json.Nodes;
using Voxear.Interop;

namespace Voxear;

/// <summary>
/// An Obj's Pixel Perfect Camera: keeps its camera orthographic and sized so every pixel of the art is a whole square
/// block of the screen's at any window size, the largest its reference size fits. With Upscale the scene is drawn at
/// the art's own pixels and enlarged, and with Snap the camera moves by them, so nothing crawls as it glides. Get it
/// with Obj.PixelPerfectCamera, or give an Obj one with Obj.AddPixelPerfectCamera.
/// <code>
/// var pixels = camera.AddPixelPerfectCamera();
/// pixels.PixelsPerUnit = 16f;
/// pixels.ReferenceWidth = 320;
/// pixels.ReferenceHeight = 180;
/// </code>
/// </summary>
public sealed class PixelPerfectCamera : WholeComponent
{
	internal PixelPerfectCamera(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.PixelPerfectCamera)
	{
	}

	/// <summary>How many of the art's pixels make a metre.</summary>
	public float PixelsPerUnit
	{
		get => Number("pixels_per_unit", 16f);
		set => Change("pixels_per_unit", Math.Max(value, 0.01f));
	}

	/// <summary>How many of the art's pixels the screen is made to show across.</summary>
	public int ReferenceWidth
	{
		get => Reference(0, 320);
		set => SetReference(0, value);
	}

	/// <summary>How many of the art's pixels the screen is made to show up.</summary>
	public int ReferenceHeight
	{
		get => Reference(1, 180);
		set => SetReference(1, value);
	}

	/// <summary>Draws the scene at the art's own pixels and enlarges it: turned and scaled sprites keep square pixels too.</summary>
	public bool Upscale
	{
		get => Switch("upscale", true);
		set => Change("upscale", value);
	}

	/// <summary>With Upscale, moves the camera by whole art pixels, so the art does not crawl as it glides.</summary>
	public bool Snap
	{
		get => Switch("snap", true);
		set => Change("snap", value);
	}

	internal static PixelPerfectCamera? Of(Obj obj)
	{
		var camera = new PixelPerfectCamera(obj);
		return camera.IsValid ? camera : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Pixel Perfect Camera";
	}

	private int Reference(int at, int otherwise)
	{
		return Settings()["reference"] is JsonArray { Count: 2 } size ? size[at]!.GetValue<int>() : otherwise;
	}

	private void SetReference(int at, int value)
	{
		JsonArray size = [ReferenceWidth, ReferenceHeight];
		size[at] = Math.Max(value, 1);
		Change("reference", size);
	}
}
