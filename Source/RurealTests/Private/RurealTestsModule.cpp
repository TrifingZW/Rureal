#include "RurealTestsModule.h"

#include "Diagnostics/RsBlueprintSmoke.h"
#include "Diagnostics/RsPIESmoke.h"
#include "HAL/IConsoleManager.h"
#include "Modules/ModuleManager.h"

DEFINE_LOG_CATEGORY(LogRurealTests);

void FRurealTestsModule::StartupModule()
{
	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestBlueprintSubclass"),
		TEXT("Creates, compiles and exercises a Blueprint subclass of the Rust test actor, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunBlueprintSubclassSmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestOwnedBlueprintCompiler"),
		TEXT("Compiles the Rust class owner Blueprint and verifies the generated class survives intact, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunOwnedBlueprintCompilerSmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestMetadata"),
		TEXT("Verifies default editor metadata on generated script types and members, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunMetadataSmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestPIE"),
		TEXT("Dedicated -unattended -NoWrite -ExecCmds=\"rureal.TestPIE\" only: validates actor and subsystem dispatch through PIE shutdown, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunPIESmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.CreatePersistentBlueprint"),
		TEXT("Creates and saves a Blueprint subclass asset for the persistence probe."),
		FConsoleCommandDelegate::CreateStatic(&RurealCreatePersistentBlueprint)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.VerifyPersistentBlueprint"),
		TEXT("Loads the saved Blueprint subclass and validates its script parent."),
		FConsoleCommandDelegate::CreateStatic(&RurealVerifyPersistentBlueprint)));
}

void FRurealTestsModule::ShutdownModule()
{
	RurealDetachPIESmokeTest();
	ConsoleCommands.Reset();
}

IMPLEMENT_MODULE(FRurealTestsModule, RurealTests)
