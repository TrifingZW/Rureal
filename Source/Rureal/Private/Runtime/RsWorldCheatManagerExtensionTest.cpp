#include "Misc/AutomationTest.h"

#include "GameFramework/CheatManagerDefines.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && UE_WITH_CHEAT_MANAGER

#include "Engine/Engine.h"
#include "Engine/World.h"
#include "Extensions/CheatManager/RurealCheatManagerExtension.h"
#include "Extensions/DeveloperSettings/RsSettingsLifecycle.h"
#include "GameFramework/PlayerController.h"
#include "Misc/OutputDeviceNull.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"

namespace
{
	struct FCheatExtensionProbe
	{
		TArray<uint64> Added;
		TArray<uint64> Removed;
		TArray<uint64> Executed;
	};

	// 反射类可比测试活得更久，只有测试作用域内才观察分派。
	FCheatExtensionProbe* ActiveCheatProbe = nullptr;

	int32 OnExtensionAdded(uint64 Id, const Rureal::Interop::FRsScriptCallContext*)
	{
		if (ActiveCheatProbe) { ActiveCheatProbe->Added.Add(Id); }
		return 0;
	}

	int32 OnExtensionRemoved(uint64 Id, const Rureal::Interop::FRsScriptCallContext*)
	{
		if (ActiveCheatProbe) { ActiveCheatProbe->Removed.Add(Id); }
		return 0;
	}

	int32 OnExtensionExec(uint64 Id, const Rureal::Interop::FRsScriptCallContext*)
	{
		if (ActiveCheatProbe) { ActiveCheatProbe->Executed.Add(Id); }
		return 0;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsWorldCheatManagerExtensionTest, "Rureal.Runtime.CheatManagerExtensionLifecycle",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsWorldCheatManagerExtensionTest::RunTest(const FString& Parameters)
{
	using namespace Rureal::Interop;
	if (!TestTrue(TEXT("The cheat fixture runs on the game thread"), IsInGameThread() && GIsRunning && GEngine))
	{
		return false;
	}
	for (const FWorldContext& Context : GEngine->GetWorldContexts())
	{
		if (Context.WorldType == EWorldType::PIE || Context.WorldType == EWorldType::Game)
		{
			AddError(TEXT("Refusing global cheat registration while a play session is active."));
			return false;
		}
	}
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	FCheatExtensionProbe Probe;
	TGuardValue<FCheatExtensionProbe*> Capture(ActiveCheatProbe, &Probe);
	UWorld* World = UWorld::CreateWorld(EWorldType::Game, false);
	if (!TestNotNull(TEXT("A private game world exists"), World))
	{
		return false;
	}
	URsClass* Class = nullptr;
	ON_SCOPE_EXIT
	{
		Rureal::Extensions::UnregisterScriptExtensions(Class);
		World->DestroyWorld(false);
	};
	const auto CreateManager = [World]() -> UCheatManager*
	{
		FActorSpawnParameters Spawn;
		Spawn.ObjectFlags |= RF_Transient;
		Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		if (APlayerController* Controller = World->SpawnActor<APlayerController>(APlayerController::StaticClass(), FTransform::Identity, Spawn))
		{
			Controller->AddCheats(/*bForce=*/true);
			return Controller->CheatManager.Get();
		}
		return nullptr;
	};
	UCheatManager* First = CreateManager();
	if (!TestNotNull(TEXT("The first manager predates script publication"), First))
	{
		return false;
	}

	const FString ClassName = TEXT("URurealCheatProbe") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FTCHARToUTF8 Name(*ClassName);
	const FTCHARToUTF8 Base(*URurealCheatManagerExtension::StaticClass()->GetPathName());
	FRsScriptFunctionDescriptor Functions[3] = {};
	Functions[0].Name = "AddedToCheatManager";
	Functions[0].Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
	Functions[0].Invoke = &OnExtensionAdded;
	Functions[1].Name = "RemovedFromCheatManager";
	Functions[1].Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
	Functions[1].Invoke = &OnExtensionRemoved;
	Functions[2].Name = "RurealM406CheatProbe";
	Functions[2].Flags = static_cast<uint32>(EScriptFunctionFlags::Exec);
	Functions[2].Invoke = &OnExtensionExec;
	FRsScriptClassDescriptor Descriptor = {};
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = Name.Get();
	Descriptor.BaseClassPath = Base.Get();
	Descriptor.Functions = Functions;
	Descriptor.FunctionCount = UE_ARRAY_COUNT(Functions);
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	if (!TestTrue(TEXT("The script extension registers"), Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}
	Class = Host.FindScriptClass(FName(*ClassName));
	if (!TestNotNull(TEXT("The script extension was published"), Class))
	{
		return false;
	}
	auto* Defaults = Cast<URurealCheatManagerExtension>(Class->GetDefaultObject(false));
	UCheatManagerExtension* A = First->FindCheatManagerExtension(Class);
	if (!TestNotNull(TEXT("The extension CDO exists"), Defaults) || !TestNotNull(TEXT("Existing manager replayed"), A))
	{
		return false;
	}
	Defaults->RegisterExtension();
	UCheatManager* Second = CreateManager();
	if (!TestNotNull(TEXT("Another manager was created after publication"), Second))
	{
		return false;
	}
	UCheatManagerExtension* B = Second->FindCheatManagerExtension(Class);
	if (!TestTrue(TEXT("Each manager owns a different live extension"), B && B != A && A->GetOuter() == First
		&& B->GetOuter() == Second && A->GetWorld() == World && B->GetWorld() == World))
	{
		return false;
	}
	const uint64 FirstId = MakeObjectId(A);
	const uint64 SecondId = MakeObjectId(B);
	TestTrue(TEXT("Both added events reached their own script instance once"),
		Probe.Added.Num() == 2 && Probe.Added.Contains(FirstId) && Probe.Added.Contains(SecondId));
	FOutputDeviceNull Output;
	TestTrue(TEXT("An exec command travels through the second manager only"),
		Second->ProcessConsoleExec(TEXT("RurealM406CheatProbe"), Output, Second->GetPlayerController())
		&& Probe.Executed.Num() == 1 && Probe.Executed[0] == SecondId);
	Rureal::Extensions::UnregisterScriptExtensions(Class);
	Rureal::Extensions::UnregisterScriptExtensions(Class);
	TestTrue(TEXT("Removal dispatches once per owned instance and leaves no duplicate"),
		Probe.Removed.Num() == 2 && Probe.Removed.Contains(FirstId) && Probe.Removed.Contains(SecondId)
		&& !First->FindCheatManagerExtension(Class) && !Second->FindCheatManagerExtension(Class));
	UCheatManager* Third = CreateManager();
	if (!TestTrue(TEXT("Unsubscribed CDO ignores later managers"), Third && !Third->FindCheatManagerExtension(Class)))
	{
		return false;
	}
	UCheatManagerExtension* Foreign = NewObject<UCheatManagerExtension>(Third, Class);
	Third->AddCheatManagerExtension(Foreign);
	Defaults->RegisterExtension();
	TestTrue(TEXT("Re-registration creates fresh instances without replacing third-party extensions"),
		First->FindCheatManagerExtension(Class) && First->FindCheatManagerExtension(Class) != A
		&& Third->FindCheatManagerExtension(Class) == Foreign);
	Defaults->UnregisterExtension();
	TestTrue(TEXT("Unregistration leaves the third-party instance intact"), Third->FindCheatManagerExtension(Class) == Foreign);
	Third->RemoveCheatManagerExtension(Foreign);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && UE_WITH_CHEAT_MANAGER
