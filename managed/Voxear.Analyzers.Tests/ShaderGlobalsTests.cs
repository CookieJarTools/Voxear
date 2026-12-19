using System;
using System.Collections.Immutable;
using System.IO;
using System.Linq;
using System.Reflection;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;

namespace Voxear.Analyzers.Tests;

internal static class ShaderGlobalsTests
{
	private const string Madness = """
		// Global values every shader reads.
		[Globals]
		struct Madness
		{
		    [Property, Range(0, 1)] float sanity = 1.0;
		    [Property, Color] float3 tint = float3(1.0, 1.0, 1.0);
		    /* [Property] float hidden; */
		    float notAProperty;
		    [Property] float4 class = 0.0;
		}
		""";

	private const string Water = """
		struct Water
		{
		    [Property] float waveSpeed = 1.0;
		}
		void surface(Water water, SurfaceInput input, inout SurfaceOutput surface) {}
		""";

	private static readonly CSharpParseOptions Parse = new(LanguageVersion.Latest, DocumentationMode.Diagnose);

	private static void TestGlobalsStructsMakeTypedValues()
	{
		const string code = """
			namespace Game;
			internal static class Fear
			{
				public static Voxear.ShaderGlobal Sanity() { return ShaderGlobals.Madness.Sanity; }
			}
			""";
		var (compilation, source) = Generate(code, "Game", new TableText("Shaders/Madness.shader", Madness), new TableText("Shaders/Water.shader", Water));
		var errors = compilation.GetDiagnostics().Where(d => d.Severity >= DiagnosticSeverity.Warning).ToList();
		if (errors.Count > 0)
		{
			throw new Exception($"wanted nothing said, got {string.Join("; ", errors)}\n{source}");
		}
		var assembly = Load(compilation);
		ExpectGlobal(assembly, "Sanity", "Madness.sanity");
		ExpectGlobal(assembly, "Tint", "Madness.tint");
		ExpectGlobal(assembly, "Class", "Madness.class");
		if (source.Contains("Hidden") || source.Contains("NotAProperty") || source.Contains("WaveSpeed"))
		{
			throw new Exception($"what is no global value was made one:\n{source}");
		}
	}

	private static void TestARemovedGlobalDoesNotCompile()
	{
		const string code = """
			internal static class Fear
			{
				public static Voxear.ShaderGlobal Dread() { return ShaderGlobals.Madness.Dread; }
			}
			""";
		var (compilation, _) = Generate(code, string.Empty, new TableText("Shaders/Madness.shader", Madness));
		var errors = compilation.GetDiagnostics().Where(d => d.Severity == DiagnosticSeverity.Error).Select(d => d.Id).ToList();
		if (!errors.SequenceEqual(["CS0117"]))
		{
			throw new Exception($"wanted CS0117 for ShaderGlobals.Madness.Dread, got {string.Join(", ", errors)}");
		}
	}

	private static (Compilation Compilation, string Source) Generate(string code, string rootNamespace, params TableText[] files)
	{
		var references = ((string)AppContext.GetData("TRUSTED_PLATFORM_ASSEMBLIES")!)
			.Split(Path.PathSeparator)
			.Select(path => MetadataReference.CreateFromFile(path))
			.Append(MetadataReference.CreateFromFile(typeof(Voxear.ShaderGlobal).Assembly.Location));
		var compilation = CSharpCompilation.Create(
			"Game",
			[CSharpSyntaxTree.ParseText(code, Parse)],
			references,
			new CSharpCompilationOptions(OutputKind.DynamicallyLinkedLibrary, nullableContextOptions: NullableContextOptions.Enable));
		var properties = new BuildProperties(new() { ["build_property.RootNamespace"] = rootNamespace });
		var driver = CSharpGeneratorDriver.Create([new ShaderGlobalsGenerator().AsSourceGenerator()], [.. files], Parse, new BuildPropertiesProvider(properties));
		driver.RunGeneratorsAndUpdateCompilation(compilation, out var output, out _);
		var source = output.SyntaxTrees.Skip(1).Select(tree => tree.ToString()).SingleOrDefault() ?? string.Empty;
		return (output, source);
	}

	private static Assembly Load(Compilation compilation)
	{
		using var built = new MemoryStream();
		var emitted = compilation.Emit(built);
		if (!emitted.Success)
		{
			throw new Exception($"it does not build: {string.Join("; ", emitted.Diagnostics)}");
		}
		return Assembly.Load(built.ToArray());
	}

	private static void ExpectGlobal(Assembly assembly, string member, string name)
	{
		var property = assembly.GetType("Game.ShaderGlobals+Madness")?.GetProperty(member, BindingFlags.Public | BindingFlags.Static)
			?? throw new Exception($"ShaderGlobals.Madness has no {member}");
		var value = (Voxear.ShaderGlobal)property.GetValue(null)!;
		if (value.Name != name)
		{
			throw new Exception($"ShaderGlobals.Madness.{member} is \"{value.Name}\", not \"{name}\"");
		}
	}
}
