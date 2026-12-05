#include "Rureal.h"

#include "Internal/RsRuntimeAccess.h"
#include "RsBindsRegistry.h"
#include "Runtime/RsRuntimeHost.h"

#include "HAL/IConsoleManager.h"
#include "UObject/GarbageCollection.h"
#include "UObject/UObjectGlobals.h"

DEFINE_LOG_CATEGORY(LogRureal);

namespace
{
	FRurealRuntimeHost* GRuntimeHost = nullptr;
}

FRurealRuntimeHost* RsGetRuntimeHost()
{
	return GRuntimeHost;
}

void RsCollectGarbageNow()
{
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS, true);
}

void FRurealModule::StartupModule()
{
	RuntimeHost = new FRurealRuntimeHost();
	GRuntimeHost = RuntimeHost;
	RuntimeHost->Initialize();

#if !UE_BUILD_SHIPPING
	RegisterConsoleCommands();
#endif
}

void FRurealModule::ShutdownModule()
{
	ConsoleCommands.Reset();

	if (RuntimeHost != nullptr)
	{
		RuntimeHost->Shutdown();
		delete RuntimeHost;
		RuntimeHost = nullptr;
	}

	GRuntimeHost = nullptr;
}

FRurealModule& FRurealModule::Get()
{
	return FModuleManager::LoadModuleChecked<FRurealModule>(TEXT("Rureal"));
}

FRurealRuntimeHost& FRurealModule::GetRuntimeHost()
{
	check(RuntimeHost != nullptr);
	return *RuntimeHost;
}

void FRurealModule::RegisterConsoleCommands()
{
	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.Status"),
		TEXT("Prints the Rureal runtime state: ABI version, toolchain, and loaded modules."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleStatus)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.DumpScriptTypes"),
		TEXT("Lists every registered Rust script class, function and property."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleDumpScriptTypes)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.DumpBoundFunctions"),
		TEXT("Lists every host function exposed to Rust libraries."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleDumpBoundFunctions)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.DumpModules"),
		TEXT("Lists staged manifests, dependencies, loaded modules and task counts."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleDumpModules)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.DumpCapabilities"),
		TEXT("Prints the host capability bits negotiated through Bind_RurealHost."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleDumpCapabilities)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestTasks"),
		TEXT("Exercises task cancellation, background draining and tracker reset."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestTasks)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestFastPath"),
		TEXT("Exercises the direct Actor location/rotation/scale/velocity bindings."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestFastPath)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestPanic"),
		TEXT("Invokes every loaded module's panic containment self-test; the editor must keep running."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestPanic)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestGC"),
		TEXT("Verifies that script strong references survive garbage collection and release correctly."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestGc)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestReentrancy"),
		TEXT("Verifies claim counting when an object is destroyed while a script access is in flight."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestReentrancy)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestStrings"),
		TEXT("Verifies UTF-8 FName and FString round trips, including CJK and emoji samples."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestStrings)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestEngineCalls"),
		TEXT("Verifies the reflection call channel against representative engine functions."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestEngineCalls)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestScriptTypes"),
		TEXT("Verifies user-defined enum/struct state and by-value struct function signatures."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleTestScriptTypes)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.SpawnScriptActor"),
		TEXT("Spawns the test Rust actor, logs dispatch counts, destroys it and exits."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleSpawnScriptActor)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.Reload"),
		TEXT("Unloads and reloads all staged Rust libraries (refused while script instances exist)."),
		FConsoleCommandDelegate::CreateStatic(&FRurealModule::ConsoleReload)));
}

void FRurealModule::ConsoleStatus()
{
	FRurealModule::Get().GetRuntimeHost().LogStatus();
}

void FRurealModule::ConsoleDumpScriptTypes()
{
	FRurealModule::Get().GetRuntimeHost().DumpScriptTypes();
}

void FRurealModule::ConsoleDumpBoundFunctions()
{
	FRsBindsRegistry::DumpRegisteredFunctions();
}

void FRurealModule::ConsoleDumpModules()
{
	FRurealModule::Get().GetRuntimeHost().DumpModules();
}

void FRurealModule::ConsoleDumpCapabilities()
{
	const uint64 Capabilities = Rureal::Interop::GetHostCapabilities();
	UE_LOG(LogRureal, Log, TEXT("Rureal host capabilities: 0x%llx"), static_cast<unsigned long long>(Capabilities));

	struct FCapabilityEntry
	{
		uint64 Bit;
		const TCHAR* Label;
	};

	static constexpr FCapabilityEntry Entries[] = {
		{Rureal::Interop::Capabilities::TaskSchedulerV2, TEXT("task scheduler v2")},
		{Rureal::Interop::Capabilities::ModuleDependencies, TEXT("module dependencies")},
		{Rureal::Interop::Capabilities::LoadOrderFile, TEXT("load order file")},
		{Rureal::Interop::Capabilities::UnloadableModules, TEXT("unloadable modules")},
		{Rureal::Interop::Capabilities::TaskDiagnostics, TEXT("task diagnostics")},
		{Rureal::Interop::Capabilities::ReentrancyGuard, TEXT("reentrancy guard")},
		{Rureal::Interop::Capabilities::HostDiagnostics, TEXT("host diagnostics")},
		{Rureal::Interop::Capabilities::StructuredErrors, TEXT("structured errors")},
		{Rureal::Interop::Capabilities::ClassModuleInfo, TEXT("class module info")},
		{Rureal::Interop::Capabilities::DescriptorExtensions, TEXT("descriptor extensions")},
		{Rureal::Interop::Capabilities::DirectBindings, TEXT("direct bindings")},
	};

	for (const FCapabilityEntry& Entry : Entries)
	{
		UE_LOG(LogRureal, Log, TEXT("  %s: %s"), Entry.Label,
			(Capabilities & Entry.Bit) != 0 ? TEXT("yes") : TEXT("no"));
	}
}

void FRurealModule::ConsoleTestTasks()
{
	if (!Rureal::Interop::RunTaskLifecycleSelfTest())
	{
		UE_LOG(LogRureal, Error, TEXT("Task self-test failed; see the preceding log for details."));
	}
}

void FRurealModule::ConsoleTestFastPath()
{
	if (!Rureal::Interop::RunFastPathSelfTest())
	{
		UE_LOG(LogRureal, Error, TEXT("Fast path self-test failed."));
	}
}

void FRurealModule::ConsoleTestPanic()
{
	FRurealModule::Get().GetRuntimeHost().RunPanicSelfTest();
}

void FRurealModule::ConsoleTestGc()
{
	FRurealModule::Get().GetRuntimeHost().RunGcSelfTest();
}

void FRurealModule::ConsoleTestReentrancy()
{
	FRurealModule::Get().GetRuntimeHost().RunReentrancySelfTest();
}

void FRurealModule::ConsoleTestStrings()
{
	FRurealModule::Get().GetRuntimeHost().RunStringSelfTest();
}

void FRurealModule::ConsoleTestEngineCalls()
{
	FRurealModule::Get().GetRuntimeHost().RunEngineCallSelfTest();
}

void FRurealModule::ConsoleTestScriptTypes()
{
	FRurealModule::Get().GetRuntimeHost().RunScriptTypeSmokeTest();
}

void FRurealModule::ConsoleSpawnScriptActor()
{
	FRurealModule::Get().GetRuntimeHost().RunScriptActorSmokeTest();
}

void FRurealModule::ConsoleReload()
{
	FRurealModule::Get().GetRuntimeHost().ReloadModules();
}

FRurealModule::~FRurealModule() = default;

IMPLEMENT_MODULE(FRurealModule, Rureal)
