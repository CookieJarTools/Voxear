namespace Voxear.Tests;

/// <summary>The Camera Rig API with no engine behind it: no Obj has one, every value reads as none, nothing throws.</summary>
internal static class CameraRigTests
{
	[Test]
	private static void NoObjHasACameraRigWithoutTheEngine()
	{
		var rig = Obj.None.AddCameraRig();
		Check.True(!rig.IsValid && rig == Obj.None.CameraRig, "nothing to add it to");
		rig.AddTarget(Obj.None);
		rig.SideView = true;
		rig.Margin = new System.Numerics.Vector2(2f, 1f);
		rig.MaxSize = 20f;
		rig.Shake(0.5f, 1f);
		CameraRig.ShakeAll(0.5f, 1f);
		rig.Snap();
		Check.True(rig.Targets.Length == 0 && !rig.SideView && rig.Margin == System.Numerics.Vector2.Zero, "nothing to read");
		Check.True(rig.MaxSize == 0f && rig.Size == 0f && rig.Shaking == 0f, "nothing to read");
		rig.Remove();
		Check.True(rig.ToString().Contains("Camera Rig"), rig.ToString());
	}
}
