using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Voxear.Scripting;

namespace Voxear.Interop;

/// <summary>
/// The first managed code the engine runs. It keeps the engine's function table and hands back
/// every entry point the engine needs, so nothing else has to be looked up by name. A game compiled
/// to native code exports it from its library as <see cref="NativeEntryPoint"/>.
/// </summary>
internal static unsafe class Bootstrap
{
	public const uint ApiVersion = 106;

	/// <summary>The name Initialize is exported by from a game's native library; the engine looks it up by this name.</summary>
	public const string NativeEntryPoint = "voxear_initialize";

	[UnmanagedCallersOnly(EntryPoint = NativeEntryPoint, CallConvs = [typeof(CallConvCdecl)])]
	public static int Initialize(NativeApi* native, ManagedApi* managed)
	{
		if (native == null || managed == null || native->Version != ApiVersion)
		{
			return 1;
		}

		Native.Api = native;
		managed->Size = (uint)sizeof(ManagedApi);
		managed->Version = ApiVersion;
		managed->LoadGameAssembly = &EntryPoints.LoadGameAssembly;
		managed->CreateBehaviour = &EntryPoints.CreateBehaviour;
		managed->Invoke = &EntryPoints.Invoke;
		managed->Release = &EntryPoints.Release;
		managed->Update = &EntryPoints.Update;
		managed->ContentRoots = &EntryPoints.ContentRoots;
		managed->SwitchLevel = &EntryPoints.SwitchLevel;
		managed->RunCommand = &EntryPoints.RunCommand;
		managed->ReloadGameAssembly = &EntryPoints.ReloadGameAssembly;
		managed->RunSystems = &EntryPoints.RunSystems;
		managed->AddComponent = &EntryPoints.AddComponent;
		managed->ConsoleRun = &EntryPoints.ConsoleRun;
		managed->ConsoleNames = &EntryPoints.ConsoleNames;
		managed->RunCheck = &EntryPoints.RunCheck;
		managed->InspectorCall = &EntryPoints.InspectorCall;
		managed->ManagedMemory = &EntryPoints.ManagedMemory;
		managed->PhysicsEvents = &EntryPoints.PhysicsEvents;
		managed->MotionMarks = &EntryPoints.MotionMarks;
		managed->TakeNetFields = &EntryPoints.TakeNetFields;
		managed->SetEnabled = &EntryPoints.SetEnabled;
		managed->OriginMoved = &EntryPoints.OriginMoved;
		managed->ParticleHits = &EntryPoints.ParticleHits;
		managed->HeatEvents = &EntryPoints.HeatEvents;
		managed->GroundEvents = &EntryPoints.GroundEvents;
		managed->ColumnEvents = &EntryPoints.ColumnEvents;
		managed->GameCall = &EntryPoints.GameCall;
		MainThreadContext.Instance.Install();
		return 0;
	}
}
