using System;

namespace Voxear;

/// <summary>
/// Adds a static method to the Hierarchy's right-click menu on every Obj: <c>[ObjMenuItem("Tools/Drop to Ground")]
/// static void DropToGround(Obj obj)</c>. The path's first part, before a slash, is a submenu the item shows in. With
/// several Objs selected it runs once for each. It returns nothing and runs as a command does: against the level being
/// edited, as one step to undo, or against the game while it plays. To show it on Objs with one script alone, use
/// ObjMenuItem&lt;T&gt;.
/// </summary>
[AttributeUsage(AttributeTargets.Method, Inherited = false, AllowMultiple = true)]
public class ObjMenuItemAttribute : Attribute
{
	public ObjMenuItemAttribute(string path)
	{
		Path = path;
	}

	/// <summary>Where the item shows: its name, after a submenu's and a slash when it is in one.</summary>
	public string Path { get; }

	/// <summary>The script an Obj must have for the item to show; any Obj when null.</summary>
	public virtual Type? For => null;
}

/// <summary>
/// Adds a static method to the Hierarchy's right-click menu on the Objs that have the script
/// <typeparamref name="T"/>: <c>[ObjMenuItem&lt;Lantern&gt;("Light Up")] static void LightUp(Obj obj)</c>.
/// </summary>
[AttributeUsage(AttributeTargets.Method, Inherited = false, AllowMultiple = true)]
public sealed class ObjMenuItemAttribute<T> : ObjMenuItemAttribute where T : Behaviour
{
	public ObjMenuItemAttribute(string path)
		: base(path)
	{
	}

	public override Type? For => typeof(T);
}
