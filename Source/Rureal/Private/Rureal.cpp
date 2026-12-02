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
