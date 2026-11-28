using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Text.Json;

namespace Voxear.Scripting;

/// <summary>
/// Describes the behaviours of a built game assembly for the editor, as JSON: each behaviour a scene can add, the
/// types it derives from and implements, and the fields BehaviourFields can set on it, with the kind of value each
/// takes and the value a new instance starts with. IComponent structs are described the same way, as components, and
/// Definitions, the types data assets hold, as definitions. The editor reads this rather than the source, so what it
/// shows is what the compiler made. [Serializable] types those fields use are described once each, by name, and every
/// [Command] method is listed for the palette, and every [CreateObject] prefab for Create Object.
/// </summary>
internal static class ScriptCatalog
{
	private const BindingFlags Static = BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly;

	public static string Describe(Assembly assembly)
	{
		return Describe([assembly]);
	}

	/// <summary>Describes the game's assembly with its packages' as one, as they run together.</summary>
	public static string Describe(IReadOnlyList<Assembly> assemblies)
	{
		var nested = new SortedSet<string>(StringComparer.Ordinal);
		var types = new Dictionary<string, Type>();
		var drawers = DrawerTable.Of(Loadable(assemblies));
		using var stream = new MemoryStream();
		using (var json = new Utf8JsonWriter(stream, new JsonWriterOptions { Indented = true }))
		{
			json.WriteStartObject();
			json.WriteStartArray("behaviours");
			foreach (var behaviour in Behaviours(assemblies))
			{
				WriteBehaviour(json, behaviour, types, drawers);
			}
			json.WriteEndArray();
			json.WriteStartArray("components");
			foreach (var component in Components(assemblies))
			{
				WriteComponent(json, component, types, drawers);
			}
			json.WriteEndArray();
			json.WriteStartArray("definitions");
			foreach (var definition in DefinitionTypes(assemblies))
			{
				WriteDefinition(json, definition, types, drawers);
			}
			json.WriteEndArray();
			WriteSystems(json, assemblies);
			WriteNestedTypes(json, types, nested, drawers);
			WriteCommands(json, assemblies);
			WriteTests(json, assemblies);
			WriteCalls(json, assemblies);
			WriteChecks(json, assemblies);
			WriteWindows(json, assemblies);
			WriteSideBar(json, assemblies);
			WriteCreateObjects(json, assemblies);
			WriteMenuItems(json, assemblies);
			json.WriteEndObject();
		}
		return Encoding.UTF8.GetString(stream.ToArray());
	}

	/// <summary>
	/// Every behaviour a scene can name: not abstract, and not generic. The engine's own sealed public ones, as
	/// <see cref="BlockUser"/>, come with them, so Add Component offers them in every project.
	/// </summary>
	private static List<Type> Behaviours(IReadOnlyList<Assembly> assemblies)
	{
		var found = new List<Type>();
		var engine = typeof(Behaviour).Assembly;
		IEnumerable<Type> engineTypes = assemblies.Contains(engine) ? [] : engine.GetExportedTypes().Where(type => type.IsSealed);
		foreach (var type in Loadable(assemblies).Concat(engineTypes))
		{
			if (type != null && typeof(Behaviour).IsAssignableFrom(type) && !type.IsAbstract && !type.ContainsGenericParameters)
			{
				found.Add(type);
			}
		}
		found.Sort((a, b) => string.CompareOrdinal(a.FullName, b.FullName));
		return found;
	}

	/// <summary>Every component a scene can give an Obj: an unmanaged struct marked IComponent.</summary>
	private static List<Type> Components(IReadOnlyList<Assembly> assemblies)
	{
		var found = new List<Type>();
		foreach (var type in Loadable(assemblies))
		{
			if (type != null && SceneComponentTypes.IsComponent(type))
			{
				found.Add(type);
			}
		}
		found.Sort((a, b) => string.CompareOrdinal(a.FullName, b.FullName));
		return found;
	}

	/// <summary>
	/// Every Definition a data asset can hold: not abstract, and not generic. The engine's own come with the game's,
	/// so its items, recipes and kinds of tool are made and edited as a game's Definitions are.
	/// </summary>
	private static List<Type> DefinitionTypes(IReadOnlyList<Assembly> assemblies)
	{
		var found = new List<Type>();
		var engine = typeof(Definition).Assembly;
		List<Assembly> all = [.. assemblies];
		if (!all.Contains(engine))
		{
			all.Add(engine);
		}
		foreach (var type in Loadable(all))
		{
			if (type != null && typeof(Definition).IsAssignableFrom(type) && !type.IsAbstract && !type.ContainsGenericParameters)
			{
				found.Add(type);
			}
		}
		found.Sort((a, b) => string.CompareOrdinal(a.FullName, b.FullName));
		return found;
	}

	/// <summary>
	/// A Definition, as a behaviour is described: the classes it derives from up to Definition, and its fields with the
	/// values a new data asset starts with. Its [CreateAsset] path is its place in the Create menu.
	/// </summary>
	private static void WriteDefinition(Utf8JsonWriter json, Type type, Dictionary<string, Type> types, DrawerTable drawers)
	{
		json.WriteStartObject();
		json.WriteString("name", type.FullName);
		json.WriteStartArray("bases");
		for (var current = type.BaseType; current != null && current != typeof(Definition); current = current.BaseType)
		{
			json.WriteStringValue(current.FullName);
		}
		json.WriteEndArray();
		json.WriteStartArray("interfaces");
		foreach (var contract in type.GetInterfaces())
		{
			json.WriteStringValue(contract.FullName);
		}
		json.WriteEndArray();
		WriteDocumentation(json, type);
		if (type.GetCustomAttribute<CreateAssetAttribute>(inherit: false) is { } menu)
		{
			json.WriteString("menu", menu.Path);
		}
		WriteFields(json, type, FieldDefaults.Create(type), types, drawers);
		WriteButtons(json, type);
		if (drawers.Inspector(type) is { } inspector)
		{
			json.WriteString("inspector", inspector.FullName);
		}
		json.WriteEndObject();
	}

	/// <summary>A component, as a behaviour is described but with no bases: its fields start as the struct's zero value.</summary>
	private static void WriteComponent(Utf8JsonWriter json, Type type, Dictionary<string, Type> types, DrawerTable drawers)
	{
		json.WriteStartObject();
		json.WriteString("name", type.FullName);
		json.WriteStartArray("bases");
		json.WriteEndArray();
		json.WriteStartArray("interfaces");
		foreach (var contract in type.GetInterfaces())
		{
			json.WriteStringValue(contract.FullName);
		}
		json.WriteEndArray();
		WriteDocumentation(json, type);
		WriteMenu(json, type);
		WriteFields(json, type, Activator.CreateInstance(type), types, drawers, ComponentLayout.Of(type));
		json.WriteEndObject();
	}

	/// <summary>Each system the engine will run: its stage and order, as the editor's Entities panel lists them.</summary>
	private static void WriteSystems(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		var systems = new List<Type>();
		foreach (var type in Loadable(assemblies))
		{
			if (type != null && type.IsSubclassOf(typeof(SystemBase)) && !type.IsAbstract)
			{
				systems.Add(type);
			}
		}
		systems.Sort((a, b) => string.CompareOrdinal(a.FullName, b.FullName));
		json.WriteStartArray("systems");
		foreach (var system in systems)
		{
			json.WriteStartObject();
			json.WriteString("name", system.FullName);
			json.WriteString("stage", (system.GetCustomAttribute<UpdateInAttribute>()?.Stage ?? Stage.Update).ToString());
			json.WriteNumber("order", system.GetCustomAttribute<ExecutionOrderAttribute>()?.Order ?? 0);
			json.WriteEndObject();
		}
		json.WriteEndArray();
	}

	/// <summary>The assemblies' types, leaving out any that cannot load rather than failing for all of them.</summary>
	private static Type?[] Loadable(IReadOnlyList<Assembly> assemblies)
	{
		var found = new List<Type?>();
		foreach (var assembly in assemblies)
		{
			found.AddRange(Loadable(assembly));
		}
		return found.ToArray();
	}

	private static Type?[] Loadable(Assembly assembly)
	{
		try
		{
			return assembly.GetTypes();
		}
		catch (ReflectionTypeLoadException exception)
		{
			return exception.Types;
		}
	}

	private static void WriteBehaviour(Utf8JsonWriter json, Type type, Dictionary<string, Type> types, DrawerTable drawers)
	{
		json.WriteStartObject();
		json.WriteString("name", type.FullName);
		json.WriteStartArray("bases");
		for (var current = type.BaseType; current != null && current != typeof(Behaviour); current = current.BaseType)
		{
			json.WriteStringValue(current.FullName);
		}
		json.WriteEndArray();
		json.WriteStartArray("interfaces");
		foreach (var contract in type.GetInterfaces())
		{
			json.WriteStringValue(contract.FullName);
		}
		json.WriteEndArray();
		WriteDocumentation(json, type);
		WriteMenu(json, type);
		WriteFields(json, type, FieldDefaults.Create(type), types, drawers);
		WriteButtons(json, type);
		if (drawers.Inspector(type) is { } inspector)
		{
			json.WriteString("inspector", inspector.FullName);
		}
		if (Behaviour.DrawsGizmos(type))
		{
			json.WriteBoolean("gizmos", true);
		}
		if (type.GetCustomAttribute<GizmoIconAttribute>(inherit: true) is { } icon)
		{
			json.WriteString("icon", IconNames.Of(icon.Icon));
		}
		json.WriteEndObject();
	}

	/// <summary>The behaviour's [Button] methods, which take nothing, with what each button says.</summary>
	private static void WriteButtons(Utf8JsonWriter json, Type type)
	{
		const BindingFlags Instance = BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;
		json.WriteStartArray("buttons");
		foreach (var method in type.GetMethods(Instance))
		{
			var button = method.GetCustomAttribute<ButtonAttribute>(inherit: true);
			if (button == null || method.GetParameters().Length > 0)
			{
				continue;
			}

			json.WriteStartObject();
			json.WriteString("method", method.Name);
			json.WriteString("label", button.Label ?? string.Empty);
			json.WriteEndObject();
		}
		json.WriteEndArray();
	}

	/// <summary>Where a type's [AddComponentMenu] lists it in Add Component, when it has one.</summary>
	private static void WriteMenu(Utf8JsonWriter json, Type type)
	{
		if (type.GetCustomAttribute<AddComponentMenuAttribute>(inherit: false) is { } menu)
		{
			json.WriteString("menu", menu.Path);
		}
	}

	/// <summary>The VoxDocs page a type's [Documentation] names, for the book button on its Inspector section.</summary>
	private static void WriteDocumentation(Utf8JsonWriter json, Type type)
	{
		var documentation = type.GetCustomAttribute<DocumentationAttribute>(inherit: true);
		if (documentation != null)
		{
			json.WriteString("documentation", documentation.Page);
		}
	}

	/// <summary>
	/// The fields scenes can set, each with its kind and the value it starts with in instance, and, for a component
	/// whose layout is known, where it lies in its bytes.
	/// </summary>
	public static void WriteFields(Utf8JsonWriter json, Type type, object? instance, Dictionary<string, Type> types, DrawerTable drawers, Dictionary<FieldInfo, int>? layout = null)
	{
		json.WriteStartArray("fields");
		foreach (var field in BehaviourFields.Settable(type))
		{
			json.WriteStartObject();
			json.WriteString("name", field.Name);
			json.WritePropertyName("type");
			FieldKinds.Write(json, field.FieldType, types);
			json.WritePropertyName("default");
			FieldDefaults.Write(json, instance == null ? null : field.GetValue(instance), field.FieldType);
			InspectorMetadata.Write(json, field, drawers);
			if (layout != null && layout.TryGetValue(field, out var offset))
			{
				WriteLayout(json, field, offset);
			}
			json.WriteEndObject();
		}
		json.WriteEndArray();
	}

	/// <summary>Where a component's field lies: its offset and size in bytes, and whether a whole number is signed.</summary>
	private static void WriteLayout(Utf8JsonWriter json, FieldInfo field, int offset)
	{
		var (size, signed) = ComponentLayout.Value(field.FieldType);
		json.WriteStartObject("layout");
		json.WriteNumber("offset", offset);
		json.WriteNumber("size", size);
		json.WriteBoolean("signed", signed);
		json.WriteEndObject();
	}

	/// <summary>
	/// Each [Serializable] type the fields use, by name. Describing one can find more, so this goes on until every
	/// type found has been written.
	/// </summary>
	private static void WriteNestedTypes(Utf8JsonWriter json, Dictionary<string, Type> types, SortedSet<string> written, DrawerTable drawers)
	{
		json.WriteStartObject("types");
		while (Next(types, written) is { } type)
		{
			written.Add(type.FullName!);
			json.WriteStartObject(type.FullName!);
			WriteFields(json, type, FieldDefaults.Create(type), types, drawers);
			json.WriteEndObject();
		}
		json.WriteEndObject();
	}

	/// <summary>Each static method marked [Command] that takes nothing and returns nothing, as the palette runs it.</summary>
	/// <summary>The game's editor windows, each with the title and icon its [Window] gives it, if any.</summary>
	private static void WriteWindows(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartArray("windows");
		foreach (var type in EditorWindows.In(Loadable(assemblies)))
		{
			if (typeof(SideBarItem).IsAssignableFrom(type))
			{
				continue;
			}

			var named = type.GetCustomAttribute<WindowAttribute>();
			json.WriteStartObject();
			json.WriteString("name", type.FullName);
			if (named != null)
			{
				json.WriteString("title", named.Title);
			}
			if (named is { HasIcon: true })
			{
				json.WriteString("icon", IconNames.Of(named.Icon));
			}
			json.WriteEndObject();
		}
		json.WriteEndArray();
	}

	/// <summary>
	/// What the game adds to the editor's side bar: each [SideBarButton] method, which takes nothing and returns
	/// nothing, with its icon, title and menu, and each SideBarItem.
	/// </summary>
	private static void WriteSideBar(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartObject("side_bar");
		json.WriteStartArray("buttons");
		foreach (var type in Loadable(assemblies))
		{
			foreach (var method in type?.GetMethods(BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic) ?? [])
			{
				var button = method.GetCustomAttribute<SideBarButtonAttribute>();
				if (button == null || method.GetParameters().Length > 0 || method.ReturnType != typeof(void))
				{
					continue;
				}

				json.WriteStartObject();
				json.WriteString("title", button.Title);
				json.WriteString("icon", IconNames.Of(button.Icon));
				if (button.Menu != null)
				{
					json.WriteString("menu", button.Menu);
				}
				json.WriteString("type", type!.FullName);
				json.WriteString("method", method.Name);
				json.WriteEndObject();
			}
		}
		json.WriteEndArray();
		json.WriteStartArray("items");
		foreach (var type in EditorWindows.In(Loadable(assemblies)))
		{
			if (typeof(SideBarItem).IsAssignableFrom(type))
			{
				json.WriteStringValue(type.FullName);
			}
		}
		json.WriteEndArray();
		json.WriteEndObject();
	}

	/// <summary>
	/// What the game adds to the Project panel's and the Hierarchy's right-click menus: each [ProjectMenuItem] method
	/// taking one Ref&lt;T&gt;, with the asset type it takes, and each [ObjMenuItem] method taking one Obj, with the
	/// script an Obj needs for it, if any. Each comes with its path, the method, and its parameter's name.
	/// </summary>
	private static void WriteMenuItems(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartObject("menu_items");
		json.WriteStartArray("project");
		foreach (var (type, method) in StaticMethods(assemblies))
		{
			var parameters = method.GetParameters();
			if (method.ReturnType != typeof(void) || parameters.Length != 1 || !FieldValues.IsGeneric(parameters[0].ParameterType, typeof(Ref<>)))
			{
				continue;
			}
			foreach (var item in method.GetCustomAttributes<ProjectMenuItemAttribute>())
			{
				json.WriteStartObject();
				json.WriteString("path", item.Path);
				json.WriteString("asset", parameters[0].ParameterType.GetGenericArguments()[0].FullName);
				WriteMethod(json, type, method, parameters[0]);
				json.WriteEndObject();
			}
		}
		json.WriteEndArray();
		json.WriteStartArray("objs");
		foreach (var (type, method) in StaticMethods(assemblies))
		{
			var parameters = method.GetParameters();
			if (method.ReturnType != typeof(void) || parameters.Length != 1 || parameters[0].ParameterType != typeof(Obj))
			{
				continue;
			}
			foreach (var item in method.GetCustomAttributes<ObjMenuItemAttribute>())
			{
				json.WriteStartObject();
				json.WriteString("path", item.Path);
				if (item.For != null)
				{
					json.WriteString("for", item.For.FullName);
				}
				WriteMethod(json, type, method, parameters[0]);
				json.WriteEndObject();
			}
		}
		json.WriteEndArray();
		json.WriteEndObject();
	}

	private static IEnumerable<(Type Type, MethodInfo Method)> StaticMethods(IReadOnlyList<Assembly> assemblies)
	{
		foreach (var type in Loadable(assemblies))
		{
			foreach (var method in type?.GetMethods(BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly) ?? [])
			{
				if (!method.ContainsGenericParameters)
				{
					yield return (type!, method);
				}
			}
		}
	}

	private static void WriteMethod(Utf8JsonWriter json, Type type, MethodInfo method, ParameterInfo parameter)
	{
		json.WriteString("type", type.FullName);
		json.WriteString("method", method.Name);
		json.WriteString("parameter", parameter.Name);
	}

	/// <summary>
	/// Each prefab a static Ref&lt;Prefab&gt; marked [CreateObject] adds to the editor's Create Object: where its path
	/// puts it, the prefab's path as written, and the assembly it is in, whose package's folder that path is from.
	/// </summary>
	private static void WriteCreateObjects(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartArray("create_objects");
		foreach (var type in Loadable(assemblies))
		{
			foreach (var member in type?.GetMembers(Static) ?? [])
			{
				WriteCreateObject(json, type!, member);
			}
		}
		json.WriteEndArray();
	}

	private static void WriteCreateObject(Utf8JsonWriter json, Type type, MemberInfo member)
	{
		var created = member.GetCustomAttribute<CreateObjectAttribute>();
		if (created == null || PrefabPath(member) is not { Length: > 0 } prefab)
		{
			return;
		}

		json.WriteStartObject();
		json.WriteString("menu", created.Path);
		json.WriteString("prefab", prefab);
		json.WriteString("assembly", type.Assembly.GetName().Name);
		json.WriteEndObject();
	}

	/// <summary>The path a static Ref&lt;Prefab&gt; field or property holds; null for another member, or one that throws.</summary>
	private static string? PrefabPath(MemberInfo member)
	{
		try
		{
			var value = member switch
			{
				FieldInfo field when field.FieldType == typeof(Ref<Prefab>) => field.GetValue(null),
				PropertyInfo property when property.PropertyType == typeof(Ref<Prefab>) => property.GetValue(null),
				_ => null,
			};
			return value is Ref<Prefab> reference ? reference.Path : null;
		}
		catch (Exception exception) when (exception is TargetInvocationException or TypeInitializationException)
		{
			return null;
		}
	}

	private static void WriteCommands(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartArray("commands");
		foreach (var type in Loadable(assemblies))
		{
			if (type == null)
			{
				continue;
			}
			foreach (var method in type.GetMethods(Static))
			{
				WriteCommand(json, type, method);
			}
		}
		json.WriteEndArray();
	}

	private static void WriteCommand(Utf8JsonWriter json, Type type, MethodInfo method)
	{
		var command = method.GetCustomAttribute<CommandAttribute>();
		if (command == null || method.GetParameters().Length > 0 || method.ReturnType != typeof(void))
		{
			return;
		}

		json.WriteStartObject();
		json.WriteString("title", command.Title);
		json.WriteString("keys", command.Keys);
		json.WriteString("type", type.FullName);
		json.WriteString("method", method.Name);
		json.WriteEndObject();
	}

	/// <summary>The <c>[Test]</c> methods, for the editor's Tests window, each with its title, category and order.</summary>
	private static void WriteTests(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartArray("tests");
		foreach (var type in Loadable(assemblies))
		{
			if (type == null)
			{
				continue;
			}
			foreach (var method in type.GetMethods(Static))
			{
				if (!TestRunner.IsTest(method))
				{
					continue;
				}
				var test = method.GetCustomAttribute<Voxear.Testing.TestAttribute>()!;
				json.WriteStartObject();
				json.WriteString("title", test.Title.Length == 0 ? method.Name : test.Title);
				json.WriteString("category", test.Category.Length == 0 ? "General" : test.Category);
				json.WriteNumber("order", test.Order);
				json.WriteString("type", type.FullName);
				json.WriteString("method", method.Name);
				json.WriteEndObject();
			}
		}
		json.WriteEndArray();
	}

	/// <summary>The <c>[Call]</c> methods, which tools call by name, each with its arguments and when it may run.</summary>
	private static void WriteCalls(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartArray("calls");
		foreach (var (type, method, call) in GameCalls.In(Loadable(assemblies)))
		{
			json.WriteStartObject();
			json.WriteString("name", call.Name);
			json.WriteString("about", string.IsNullOrEmpty(call.About) ? method.Name : call.About);
			json.WriteString("type", type.FullName);
			json.WriteString("method", method.Name);
			json.WriteString("when", call.When switch
			{
				CallWhen.Editing => "editing",
				CallWhen.Playing => "playing",
				_ => "both",
			});
			json.WriteBoolean("changes", call.Changes);
			json.WriteString("returns", method.ReturnType == typeof(void) ? "nothing" : method.ReturnType.Name);
			json.WriteStartArray("args");
			foreach (var parameter in method.GetParameters())
			{
				var kind = GameCalls.KindOf(parameter.ParameterType);
				json.WriteStartObject();
				json.WriteString("name", parameter.Name);
				json.WriteString("kind", kind);
				json.WriteString("type", parameter.ParameterType.Name);
				json.WriteBoolean("required", !parameter.HasDefaultValue);
				if (kind == "choice")
				{
					json.WriteStartArray("choices");
					foreach (var name in Enum.GetNames(Nullable.GetUnderlyingType(parameter.ParameterType) ?? parameter.ParameterType))
					{
						json.WriteStringValue(name);
					}
					json.WriteEndArray();
				}
				json.WriteEndObject();
			}
			json.WriteEndArray();
			json.WriteEndObject();
		}
		json.WriteEndArray();
	}

	/// <summary>The <c>[DocsCheck]</c> methods, which a VoxDocs page's Action… menu lists for a guide's steps.</summary>
	private static void WriteChecks(Utf8JsonWriter json, IReadOnlyList<Assembly> assemblies)
	{
		json.WriteStartArray("checks");
		foreach (var type in Loadable(assemblies))
		{
			if (type == null)
			{
				continue;
			}
			foreach (var method in type.GetMethods(Static))
			{
				WriteCheck(json, type, method);
			}
		}
		json.WriteEndArray();
	}

	private static void WriteCheck(Utf8JsonWriter json, Type type, MethodInfo method)
	{
		var check = method.GetCustomAttribute<DocsCheckAttribute>();
		var answers = method.ReturnType == typeof(bool) || method.ReturnType == typeof(string);
		if (check == null || method.GetParameters().Length > 0 || !answers)
		{
			return;
		}

		json.WriteStartObject();
		json.WriteString("title", check.Title);
		json.WriteString("type", type.FullName);
		json.WriteString("method", method.Name);
		json.WriteEndObject();
	}

	private static Type? Next(Dictionary<string, Type> types, SortedSet<string> written)
	{
		foreach (var (name, type) in types)
		{
			if (!written.Contains(name))
			{
				return type;
			}
		}
		return null;
	}
}
