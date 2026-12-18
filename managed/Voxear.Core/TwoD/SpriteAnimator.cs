using System;
using Voxear.Interop;

namespace Voxear;

/// <summary>How a Sprite Animator goes through its frames.</summary>
public enum FlipbookMode
{
	/// <summary>From the first to the last, then the first again.</summary>
	Loop,

	/// <summary>Once through, then holding the last.</summary>
	Once,

	/// <summary>To the last and back, again and again.</summary>
	PingPong,
}

/// <summary>
/// An Obj's Sprite Animator: plays its Sprite Renderer's sprite and the sprites after it in their sheet, or its
/// picture cut into equal columns, as a flipbook. Frames are picked as the view is drawn, so thousands of animated
/// pieces cost next to nothing. Get it with Obj.SpriteAnimator, or give an Obj one with Obj.AddSpriteAnimator.
/// <code>
/// // The easy way: a torch flickering through four frames.
/// torch.AddSpriteAnimator().Frames = 4;
///
/// // The full way: a tuft of grass that sways out of step with its neighbours, faster in gusts.
/// var sway = tuft.AddSpriteAnimator();
/// sway.Frames = 6;
/// sway.Fps = 6f;
/// sway.Mode = FlipbookMode.PingPong;
/// sway.RandomStart = true;
/// sway.Ripple = 0.15f;
/// sway.Wind = 1f;
/// </code>
/// </summary>
public sealed class SpriteAnimator : WholeComponent
{
	internal SpriteAnimator(Obj obj)
		: base(obj, NativeWhole.Whole, NativeWhole.SpriteAnimator)
	{
	}

	/// <summary>How many frames it plays: 1 is still.</summary>
	public int Frames
	{
		get => (int)Number("frames", 4f);
		set => Change("frames", Math.Clamp(value, 1, 1024));
	}

	/// <summary>Frames a second at speed 1.</summary>
	public float Fps
	{
		get => Number("fps", 8f);
		set => Change("fps", Math.Max(value, 0f));
	}

	/// <summary>Multiplies the frames a second: 0 holds it, 2 plays twice as fast.</summary>
	public float Speed
	{
		get => Number("speed", 1f);
		set => Change("speed", Math.Max(value, 0f));
	}

	public FlipbookMode Mode
	{
		get => Choice("mode", FlipbookMode.Loop);
		set => Change("mode", PostJson.Of(value));
	}

	/// <summary>Off, it holds the frame it is on; on again, it carries on from there.</summary>
	public bool Playing
	{
		get => Switch("playing", true);
		set => Change("playing", value);
	}

	/// <summary>Whether it starts at a frame of its own, so many of them never play in step.</summary>
	public bool RandomStart
	{
		get => Switch("random_start", false);
		set => Change("random_start", value);
	}

	/// <summary>Seconds later it plays for each metre along X, so a field of them shows a wave going across.</summary>
	public float Ripple
	{
		get => Number("ripple", 0f);
		set => Change("ripple", value);
	}

	/// <summary>How much the level's wind hurries it: at 1, a wind of strength 1 plays it twice as fast.</summary>
	public float Wind
	{
		get => Number("wind", 0f);
		set => Change("wind", Math.Max(value, 0f));
	}

	/// <summary>Plays it from its first frame again.</summary>
	public void Restart()
	{
		Change("restart", true);
	}

	internal static SpriteAnimator? Of(Obj obj)
	{
		var animator = new SpriteAnimator(obj);
		return animator.IsValid ? animator : null;
	}

	public override string ToString()
	{
		return $"{Obj}'s Sprite Animator";
	}
}
