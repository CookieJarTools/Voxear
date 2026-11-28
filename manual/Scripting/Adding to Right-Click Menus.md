---
order: 21
---

Your scripts, or a package's, can add items of their own to the right-click menus: the Project panel's on files of one kind, and the Hierarchy's on Objs. Each item runs a static method.

## On files of one kind

Mark a static method `[ProjectMenuItem]` and give it the item's path. Its parameter is a `Ref` of the kind of asset it works on, and the item shows on files of that kind alone:

```csharp
using Voxear;

namespace MyGame;

internal static class TextureTools
{
	[ProjectMenuItem("Tools/Count Pixels")]
	private static void CountPixels(Ref<Texture> texture)
	{
		Log.Info($"Counting {texture.Path}");
	}
}
```

Right-click a texture and **Tools ▸ Count Pixels** is in its menu, under **Delete**. On a scene or a prefab it is not there. The method is given the texture that was clicked.

Any asset type a `Ref` can name works: `Ref<Prefab>`, `Ref<SceneAsset>`, `Ref<MaterialAsset>`, `Ref<Sound>` and so on. For [[Data Assets|data assets]], take a `Ref` of your Definition, and the item shows on the data assets holding it, or a Definition deriving from it.

## On Objs

Mark a static method taking an `Obj` with `[ObjMenuItem]`, and the item shows on every Obj in the Hierarchy:

```csharp
[ObjMenuItem("Tools/Drop to Ground")]
private static void DropToGround(Obj obj)
{
	obj.Position = new Vector3(obj.Position.X, 0f, obj.Position.Z);
}
```

To show it only on Objs that have one of your scripts, name the script with `ObjMenuItem<T>`:

```csharp
[ObjMenuItem<Lantern>("Light Up")]
private static void LightUp(Obj obj)
{
}
```

Right-click an Obj that is selected with others, and the item runs once for each selected Obj it applies to.

## Paths and how items run

An item's path is its name, or a submenu's name, a slash and its name: `Tools/Count Pixels` is **Count Pixels** in a **Tools** submenu, beside the other items that name **Tools**. A path with no slash is an item of its own.

An item runs as a [[Commands|command]] does: on the level you are editing, what it changes one step to undo, or on the game while it plays. The first time, the scripts build and start, and the item runs once they have. A method that returns something, or takes anything other than its one `Ref` or `Obj`, is not added.

## From the command line

`vox editor call menu.items` lists the items on a file or an Obj, and `menu.run` runs one by its path, as picking it does:

```bash
vox editor call menu.items '{ "asset": "Textures/Grass.png" }'
vox editor call menu.run '{ "path": "Tools/Count Pixels", "asset": "Textures/Grass.png" }'
vox editor call menu.run '{ "path": "Tools/Drop to Ground", "obj": "Crate" }'
```
