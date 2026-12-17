using Voxear.Scripting;

namespace Voxear.Tests;

/// <summary>Motion Sets' parts with no engine behind them: references read, and an Obj without a matcher says so.</summary>
internal static class MotionTests
{
	[Test]
	private static void ActionsAndMarksAreAssetsNamedByTheirSet()
	{
		Check.True(FieldValues.IsAsset(typeof(MotionAction)) && FieldValues.IsAsset(typeof(MotionMark)), "fields load them");
		var cast = MotionAction.Load("Sets/Hero.motionset#action:Cast");
		Check.True(cast.IsValid && cast.Name == "Cast", "the action's name");
		Check.True(cast.Set == MotionSet.Load("Sets/Hero.motionset"), "of its set");
		var release = MotionMark.Load("Sets/Hero.motionset#mark:Release");
		Check.True(release == MotionMark.Load("Sets/Hero.motionset#mark:Release"), "the same mark");
		Check.True(release != MotionMark.Load("Sets/Other.motionset#mark:Release"), "of another set, another mark");
		Check.True(!MotionMark.Load("Sets/Hero.motionset#action:Cast").IsValid, "an action is no mark");
		Check.True(!MotionAction.Load(string.Empty).IsValid && MotionAction.None == default, "unset is None");
	}

	[Test]
	private static void AnObjWithoutAMotionMatcherPlaysNothing()
	{
		var matcher = Obj.None.MotionMatcher;
		Check.True(!matcher.IsValid && !matcher.ActionPlaying.IsValid, "no action plays");
		Check.True(matcher.State == MotionState.Grounded && !matcher.CurrentState.IsValid, "no state");
		Check.True(!matcher.MotionSet.IsValid && !matcher.RootMotion, "no set");
		Check.True(matcher.SearchOn == MotionSearchOn.Auto && !matcher.SearchedOnGpu, "no search");
	}

	[Test]
	private static void AnimationGraphsAreAssetsAndAnObjWithoutAnAnimatorPlaysNoState()
	{
		Check.True(FieldValues.IsAsset(typeof(AnimationGraph)), "fields load them");
		Check.True(AnimationGraph.Load("Graphs/Guard.animgraph") == AnimationGraph.Load("Graphs/Guard.animgraph"), "the same graph");
		Check.True(AnimationGraph.Load("Graphs/Guard.animgraph") != AnimationGraph.Load("Graphs/Other.animgraph"), "another graph");
		Check.True(!AnimationGraph.Load(string.Empty).IsValid && AnimationGraph.None == default, "unset is None");
		Check.True(Obj.None.Animator == null, "no Animator");
		Check.True(!AnimatorState.None.IsValid && new AnimatorState("Walking", 0.5f, 1f).IsValid, "a state by its name");
	}

	[Test]
	private static void AnObjWithoutAModelWearsNoBlendShapes()
	{
		var model = Obj.None.Model;
		Check.True(model.BlendShapes.Length == 0, "no shapes");
		Check.True(model.GetBlendShape("Smile") == 0f, "none worn");
		model.SetBlendShape("Smile", 1f);
		Check.True(model.GetBlendShape("Smile") == 0f, "nothing to wear it");
	}
}
