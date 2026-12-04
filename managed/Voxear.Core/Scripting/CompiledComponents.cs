using System;
using System.Collections.Generic;
using System.ComponentModel;
using Voxear.Saving;

namespace Voxear.Scripting;

/// <summary>
/// The scripts' IComponent structs in a game compiled to native code, each with the methods made for it, which code
/// Voxear.Analyzers writes into the scripts registers as the game starts. Scripts run as assemblies make those methods
/// as they need them instead, so nothing is registered here then.
/// </summary>
[EditorBrowsable(EditorBrowsableState.Never)]
public static class CompiledComponents
{
	private static readonly Dictionary<Type, CompiledComponent> registered = [];

	/// <summary>Registers a component struct of the scripts; the scripts' generated code calls it.</summary>
	public static void Add<T>() where T : unmanaged, IComponent
	{
		registered[typeof(T)] = new CompiledComponent(SceneComponents.Of<T>, SceneComponents.Put<T>, SceneComponentTypes.AddTyped<T>);
	}

	internal static CompiledComponent Of(Type type)
	{
		return registered.TryGetValue(type, out var component)
			? component
			: throw new NotSupportedException($"{type.FullName} was not compiled as a component, so it cannot be saved or added by name.");
	}
}
