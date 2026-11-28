using System;

namespace Voxear;

/// <summary>
/// Adds a static method to the Project panel's right-click menu on files of one kind, the kind of the Ref&lt;T&gt; it
/// takes: <c>[ProjectMenuItem("Tools/Count Pixels")] static void CountPixels(Ref&lt;Texture&gt; texture)</c> shows on
/// textures alone. The path's first part, before a slash, is a submenu the item shows in. The method returns nothing
/// and runs as a command does: against the level being edited, as one step to undo, or against the game while it
/// plays. For a Definition's data assets, take a Ref of the Definition.
/// </summary>
[AttributeUsage(AttributeTargets.Method, Inherited = false, AllowMultiple = true)]
public sealed class ProjectMenuItemAttribute : Attribute
{
	public ProjectMenuItemAttribute(string path)
	{
		Path = path;
	}

	/// <summary>Where the item shows: its name, after a submenu's and a slash when it is in one.</summary>
	public string Path { get; }
}
