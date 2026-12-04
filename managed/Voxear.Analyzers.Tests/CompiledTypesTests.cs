using System;
using System.IO;
using System.Linq;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;

namespace Voxear.Analyzers.Tests;

internal static class CompiledTypesTests
{
	private static void TestEveryComponentStructTheGameCanNameIsListed()
	{
		const string code = """
			using Voxear;
			namespace Game;
			public struct Spin : IComponent { public float Speed; }
			internal struct Heat : IComponent { public int Degrees; }
			public struct Plain { public int Value; }
			public struct Named : IComponent { public string Name; }
			public struct Box<T> : IComponent where T : unmanaged { public T Value; }
			public sealed class Holder
			{
				public struct Inside : IComponent { public int A; }
				private struct Hidden : IComponent { public int B; }
			}
			""";
		var (generated, diagnostics) = Run(code, new ComponentsGenerator());
		if (diagnostics.Length > 0)
		{
			throw new Exception($"wanted nothing, got {string.Join("; ", diagnostics.Select(d => d.ToString()))}");
		}
		var listed = new[] { "Add<global::Game.Spin>()", "Add<global::Game.Heat>()", "Add<global::Game.Holder.Inside>()" };
		var left = new[] { "Plain", "Named", "Box", "Hidden" };
		if (!listed.All(generated.Contains) || left.Any(name => generated.Contains($"Game.{name}") || generated.Contains($"Holder.{name}")))
		{
			throw new Exception($"the unmanaged components the scripts can name, and only those:\n{generated}");
		}
		if (!generated.Contains("RuntimeFeature.IsDynamicCodeSupported"))
		{
			throw new Exception($"scripts run as assemblies register nothing:\n{generated}");
		}
	}

	private static void TestScriptsWithoutComponentsGetNoList()
	{
		var (generated, _) = Run("namespace Game; public struct Plain { public int Value; }", new ComponentsGenerator());
		if (generated.Length > 0)
		{
			throw new Exception($"nothing to list:\n{generated}");
		}
	}

	private static void TestTheGenericTypesFieldsHoldAreNamedWithWhatInterfacesReadBackAs()
	{
		const string code = """
			using System.Collections.Generic;
			using Voxear;
			namespace Game;
			public sealed class Keeper : Behaviour
			{
				public List<float> Speeds = [];
				public IReadOnlyList<Step> Steps = [];
				public ISet<long> Ids = new HashSet<long>();
				public IDictionary<string, List<int>> Groups = new Dictionary<string, List<int>>();
				public Ref<Prefab> Lamp;
				public Queue<int>[] Lines = [];
				public int Plain;
				private List<Hidden> hidden = [];
				private struct Hidden { }
			}
			public struct Step { public float At; }
			public sealed class Box<T> { public List<T> Items = []; }
			""";
		var (generated, diagnostics) = Run(code, new FieldTypesGenerator());
		if (diagnostics.Length > 0)
		{
			throw new Exception($"wanted nothing, got {string.Join("; ", diagnostics.Select(d => d.ToString()))}");
		}
		var kept = new[]
		{
			"Keep<global::System.Collections.Generic.List<float>>()",
			"Keep<global::System.Collections.Generic.IReadOnlyList<global::Game.Step>>()",
			"Keep<global::System.Collections.Generic.List<global::Game.Step>>()",
			"Keep<global::System.Collections.Generic.HashSet<long>>()",
			"Keep<global::System.Collections.Generic.Dictionary<string, global::System.Collections.Generic.List<int>>>()",
			"Keep<global::System.Collections.Generic.List<int>>()",
			"Keep<global::Voxear.Ref<global::Voxear.Prefab>>()",
			"Keep<global::System.Collections.Generic.Queue<int>>()",
		};
		var missing = kept.Where(name => !generated.Contains(name)).ToList();
		if (missing.Count > 0 || generated.Contains("Hidden") || generated.Contains("<T>"))
		{
			throw new Exception($"missing {string.Join(", ", missing)}, or names what it cannot:\n{generated}");
		}
	}

	private static (string Generated, Diagnostic[] Diagnostics) Run(string code, IIncrementalGenerator generator)
	{
		var references = ((string)AppContext.GetData("TRUSTED_PLATFORM_ASSEMBLIES")!)
			.Split(Path.PathSeparator)
			.Select(path => MetadataReference.CreateFromFile(path))
			.Append(MetadataReference.CreateFromFile(typeof(Voxear.Behaviour).Assembly.Location));
		var compilation = CSharpCompilation.Create(
			"Game",
			[CSharpSyntaxTree.ParseText(code, new CSharpParseOptions(LanguageVersion.Latest))],
			references,
			new CSharpCompilationOptions(OutputKind.DynamicallyLinkedLibrary));
		var driver = CSharpGeneratorDriver.Create(generator).RunGeneratorsAndUpdateCompilation(compilation, out var output, out var reported);
		var generated = string.Join("\n", driver.GetRunResult().GeneratedTrees.Select(tree => tree.ToString()));
		var errors = output.GetDiagnostics().Where(d => d.Severity == DiagnosticSeverity.Error);
		return (generated, reported.Concat(errors).ToArray());
	}
}
