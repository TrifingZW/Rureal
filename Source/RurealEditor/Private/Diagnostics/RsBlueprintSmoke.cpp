#include "Diagnostics/RsBlueprintSmoke.h"

#include "Rureal.h"
#include "RurealEditor.h"
#include "Runtime/RsRuntimeHost.h"

#include "Components/SceneComponent.h"
#include "Components/StaticMeshComponent.h"
#include "Editor.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformMisc.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/PackageName.h"
#include "Misc/Paths.h"
#include "UObject/Package.h"
#include "UObject/SavePackage.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace
{
	const TCHAR* PersistentPackageName = TEXT("/Game/RurealTests/BP_PersistChild");
	const TCHAR* PersistentAssetName = TEXT("BP_PersistChild");

	/** 记录结果并退出进程。 */
	void FinishAndExit(bool bSuccess, const TCHAR* Reason)
	{
		if (bSuccess)
		{
			UE_LOG(LogRurealEditor, Log, TEXT("BP smoke: PASSED (%s)."), Reason);
		}
		else
		{
			UE_LOG(LogRurealEditor, Error, TEXT("BP smoke: FAILED (%s)."), Reason);
		}

		FPlatformMisc::RequestExit(true);
	}

	/**
	 * 编辑器世界默认阻止脚本执行，因此在那里 ProcessEvent 不会生效；
	 * 直接调用 UFunction 以启用 Rust thunk。
	 */
	bool InvokeFunction(AActor* Target, UFunction* Function)
	{
		if (Target == nullptr || Function == nullptr)
		{
			return false;
		}

		FFrame Stack(Target, Function, nullptr, nullptr, Function->ChildProperties);
		Function->Invoke(Target, Stack, nullptr);
		return true;
	}

	/** 返回由项目模块注册的测试脚本类。 */
	URsClass* FindTestScriptClass()
	{
		return FRurealModule::Get().GetRuntimeHost().FindScriptClass(FName(TEXT("ATestRustActor")));
	}
}

void RurealRunBlueprintSubclassSmokeTest()
{
	URsClass* ParentClass = FindTestScriptClass();
	if (ParentClass == nullptr)
	{
		FinishAndExit(false, TEXT("script class not registered"));
		return;
	}

	UE_LOG(LogRurealEditor, Log, TEXT("BP smoke: CanCreateBlueprintOfClass=%s"),
		FKismetEditorUtilities::CanCreateBlueprintOfClass(ParentClass) ? TEXT("true") : TEXT("false"));

	UPackage* Package = CreatePackage(TEXT("/RurealTest"));
	UBlueprint* ChildBlueprint = FKismetEditorUtilities::CreateBlueprint(
		ParentClass,
		Package,
		FName(TEXT("BP_TestRustActorChild")),
		BPTYPE_Normal,
		UBlueprint::StaticClass(),
		UBlueprintGeneratedClass::StaticClass());
	if (ChildBlueprint == nullptr)
	{
		FinishAndExit(false, TEXT("CreateBlueprint returned null"));
		return;
	}

	FKismetEditorUtilities::CompileBlueprint(ChildBlueprint);
	UClass* ChildClass = ChildBlueprint->GeneratedClass;
	if (ChildClass == nullptr)
	{
		FinishAndExit(false, TEXT("blueprint compile produced no class"));
		return;
	}

	UE_LOG(LogRurealEditor, Log, TEXT("BP smoke: compiled '%s' (parent '%s', status %d)."),
		*ChildClass->GetName(),
		ChildClass->GetSuperClass() != nullptr ? *ChildClass->GetSuperClass()->GetName() : TEXT("<none>"),
		static_cast<int32>(ChildBlueprint->Status));

	FIntProperty* CounterProperty = FindFProperty<FIntProperty>(ChildClass, TEXT("counter"));
	if (CounterProperty != nullptr)
	{
		CounterProperty->SetPropertyValue_InContainer(ChildClass->GetDefaultObject(), 99);
	}
	const int32 ChildDefaultCounter = CounterProperty != nullptr
		? CounterProperty->GetPropertyValue_InContainer(ChildClass->GetDefaultObject())
		: -1;
	UE_LOG(LogRurealEditor, Log, TEXT("BP smoke: child counter default=%d"), ChildDefaultCounter);

	UWorld* World = GEditor != nullptr ? GEditor->GetEditorWorldContext().World() : nullptr;
	if (World == nullptr)
	{
		FinishAndExit(false, TEXT("no editor world"));
		return;
	}

	FActorSpawnParameters SpawnParameters;
	SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	AActor* Actor = World->SpawnActor<AActor>(ChildClass, FTransform::Identity, SpawnParameters);
	if (Actor == nullptr)
	{
		FinishAndExit(false, TEXT("spawn of the blueprint subclass failed"));
		return;
	}

	const int32 InstanceCounter = CounterProperty != nullptr ? CounterProperty->GetPropertyValue_InContainer(Actor) : -1;
	const bool bHasComponent = Actor->FindComponentByClass(UStaticMeshComponent::StaticClass()) != nullptr;

	USceneComponent* MeshComponent = nullptr;
	USceneComponent* PivotComponent = nullptr;
	for (UActorComponent* Component : Actor->GetComponents())
	{
		USceneComponent* SceneComponent = Cast<USceneComponent>(Component);
		if (SceneComponent == nullptr)
		{
			continue;
		}

		if (SceneComponent->GetFName() == TEXT("Mesh"))
		{
			MeshComponent = SceneComponent;
		}
		else if (SceneComponent->GetFName() == TEXT("Pivot"))
		{
			PivotComponent = SceneComponent;
		}
	}

	const bool bPivotAttached = PivotComponent != nullptr
		&& MeshComponent != nullptr
		&& PivotComponent->GetAttachParent() == MeshComponent;
	UE_LOG(LogRurealEditor, Log, TEXT("BP smoke: spawned '%s', counter instance=%d, default component=%s, pivot attached=%s."),
		*Actor->GetName(), InstanceCounter, bHasComponent ? TEXT("present") : TEXT("missing"), bPivotAttached ? TEXT("ok") : TEXT("missing"));

	const bool bPingInvoked = InvokeFunction(Actor, ChildClass->FindFunctionByName(TEXT("Ping")));
	const bool bBeginPlayInvoked = InvokeFunction(Actor, ChildClass->FindFunctionByName(TEXT("ReceiveBeginPlay")));
	UE_LOG(LogRurealEditor, Log, TEXT("BP smoke: inherited dispatch ping=%s beginPlay=%s."),
		bPingInvoked ? TEXT("ok") : TEXT("missing"),
		bBeginPlayInvoked ? TEXT("ok") : TEXT("missing"));

	const bool bSuccess = ChildBlueprint->Status != BS_Error
		&& ChildClass->GetSuperClass() == ParentClass
		&& ChildDefaultCounter == 99
		&& InstanceCounter == 99
		&& bHasComponent
		&& bPivotAttached
		&& bPingInvoked
		&& bBeginPlayInvoked;

	Actor->Destroy();
	if (GEngine != nullptr)
	{
		GEngine->ForceGarbageCollection(true);
	}

	FinishAndExit(bSuccess, bSuccess ? TEXT("blueprint subclass inherits functions, defaults, components and attachment") : TEXT("see log"));
}

void RurealRunOwnedBlueprintCompilerSmokeTest()
{
	URsClass* ScriptClass = FindTestScriptClass();
	if (ScriptClass == nullptr)
	{
		FinishAndExit(false, TEXT("script class not registered"));
		return;
	}

	UBlueprint* OwningBlueprint = Cast<UBlueprint>(ScriptClass->ClassGeneratedBy);
	if (OwningBlueprint == nullptr)
	{
		FinishAndExit(false, TEXT("script class has no owning Blueprint"));
		return;
	}

	const auto CountFunctions = [](const UClass* Class)
	{
		int32 Count = 0;
		for (TFieldIterator<UFunction> It(Class, EFieldIteratorFlags::ExcludeSuper); It; ++It)
		{
			++Count;
		}
		return Count;
	};

	const int32 FunctionsBefore = CountFunctions(ScriptClass);
	FKismetEditorUtilities::CompileBlueprint(OwningBlueprint);
	const int32 FunctionsAfter = CountFunctions(ScriptClass);
	UObject* DefaultObject = ScriptClass->GetDefaultObject(false);
	const FIntProperty* CounterProperty = FindFProperty<FIntProperty>(ScriptClass, TEXT("counter"));
	const int32 CounterDefault = CounterProperty != nullptr && DefaultObject != nullptr
		? CounterProperty->GetPropertyValue_InContainer(DefaultObject)
		: INDEX_NONE;

	const bool bPassed = OwningBlueprint->Status != BS_Error
		&& OwningBlueprint->GeneratedClass == ScriptClass
		&& ScriptClass->FindFunctionByName(TEXT("Ping")) != nullptr
		&& FunctionsAfter == FunctionsBefore
		&& DefaultObject != nullptr
		&& DefaultObject->GetClass() == ScriptClass
		&& CounterDefault == 7;

	UE_LOG(LogRurealEditor, Log,
		TEXT("Owned BP compiler: status=%d generated=%s functions=%d->%d ping=%s counter=%d passed=%s."),
		static_cast<int32>(OwningBlueprint->Status),
		*GetNameSafe(OwningBlueprint->GeneratedClass),
		FunctionsBefore, FunctionsAfter,
		ScriptClass->FindFunctionByName(TEXT("Ping")) != nullptr ? TEXT("present") : TEXT("missing"),
		CounterDefault,
		bPassed ? TEXT("true") : TEXT("false"));

	FinishAndExit(bPassed, bPassed ? TEXT("owned Blueprint compile preserves the Rust class") : TEXT("see log"));
}

void RurealRunMetadataSmokeTest()
{
	URsClass* ScriptClass = FindTestScriptClass();
	if (ScriptClass == nullptr)
	{
		FinishAndExit(false, TEXT("script class not registered"));
		return;
	}

	const auto HasFieldMetaData = [](const UField* Field, const TCHAR* Key, const TCHAR* Expected)
	{
		return Field != nullptr && Field->GetMetaData(Key) == Expected;
	};
	const auto HasPropertyMetaData = [](const FField* Field, const TCHAR* Key, const TCHAR* Expected)
	{
		return Field != nullptr && Field->GetMetaData(Key) == Expected;
	};

	const UFunction* PingFunction = ScriptClass->FindFunctionByName(TEXT("Ping"));
	const FProperty* CounterProperty = FindFProperty<FProperty>(ScriptClass, TEXT("counter"));
	const UEnum* ColorEnum = FindObject<UEnum>(nullptr, TEXT("/Script/RurealGenerated.ETestRustColor"));
	const UScriptStruct* PointStruct = FindObject<UScriptStruct>(nullptr, TEXT("/Script/RurealGenerated.FTestRustPoint"));
	const UClass* TestInterface = FindObject<UClass>(nullptr, TEXT("/Script/RurealGenerated.ITestRustInterface"));
	const UFunction* TestDelegate = FindObject<UFunction>(nullptr, TEXT("/Script/RurealGenerated.FTestRustDelegate"));

	const bool bClassMetadata =
		HasFieldMetaData(ScriptClass, TEXT("BlueprintType"), TEXT("true"))
		&& HasFieldMetaData(ScriptClass, TEXT("DisplayName"), TEXT("ATestRustActor"))
		&& HasFieldMetaData(ScriptClass, TEXT("Category"), TEXT("Rureal"))
		&& ScriptClass->GetMetaData(TEXT("ToolTip")).Contains(TEXT("Rust script class"));
	const bool bFunctionMetadata =
		PingFunction != nullptr
		&& HasFieldMetaData(PingFunction, TEXT("Category"), TEXT("Rureal|ATestRustActor"))
		&& PingFunction->GetMetaData(TEXT("ToolTip")).Contains(TEXT("Rust function"));
	const bool bPropertyMetadata =
		CounterProperty != nullptr
		&& HasPropertyMetaData(CounterProperty, TEXT("Category"), TEXT("Rureal|ATestRustActor"))
		&& CounterProperty->GetMetaData(TEXT("ToolTip")).Contains(TEXT("Rust property"));
	const bool bTypeMetadata =
		HasFieldMetaData(ColorEnum, TEXT("BlueprintType"), TEXT("true"))
		&& HasFieldMetaData(ColorEnum, TEXT("DisplayName"), TEXT("ETestRustColor"))
		&& HasFieldMetaData(PointStruct, TEXT("BlueprintType"), TEXT("true"))
		&& HasFieldMetaData(PointStruct, TEXT("DisplayName"), TEXT("FTestRustPoint"))
		&& HasFieldMetaData(TestInterface, TEXT("BlueprintType"), TEXT("true"))
		&& HasFieldMetaData(TestInterface, TEXT("DisplayName"), TEXT("ITestRustInterface"))
		&& HasFieldMetaData(TestDelegate, TEXT("Category"), TEXT("Rureal"));

	const bool bPassed = bClassMetadata && bFunctionMetadata && bPropertyMetadata && bTypeMetadata;
	UE_LOG(LogRurealEditor, Log,
		TEXT("Metadata smoke: class=%s function=%s property=%s types=%s passed=%s."),
		bClassMetadata ? TEXT("ok") : TEXT("missing"),
		bFunctionMetadata ? TEXT("ok") : TEXT("missing"),
		bPropertyMetadata ? TEXT("ok") : TEXT("missing"),
		bTypeMetadata ? TEXT("ok") : TEXT("missing"),
		bPassed ? TEXT("true") : TEXT("false"));

	FinishAndExit(bPassed, bPassed ? TEXT("default metadata applied") : TEXT("see log"));
}

void RurealCreatePersistentBlueprint()
{
	URsClass* ParentClass = FindTestScriptClass();
	if (ParentClass == nullptr)
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Persistence: script class not registered."));
		FPlatformMisc::RequestExit(true);
		return;
	}

	UPackage* Package = CreatePackage(PersistentPackageName);
	UBlueprint* Blueprint = FKismetEditorUtilities::CreateBlueprint(
		ParentClass,
		Package,
		FName(PersistentAssetName),
		BPTYPE_Normal,
		UBlueprint::StaticClass(),
		UBlueprintGeneratedClass::StaticClass());
	if (Blueprint == nullptr)
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Persistence: failed to create Blueprint."));
		FPlatformMisc::RequestExit(true);
		return;
	}

	FKismetEditorUtilities::CompileBlueprint(Blueprint);
	Package->MarkPackageDirty();

	const FString Filename = FPackageName::LongPackageNameToFilename(
		PersistentPackageName,
		FPackageName::GetAssetPackageExtension());
	IFileManager::Get().MakeDirectory(*FPaths::GetPath(Filename), true);

	FSavePackageArgs SaveArgs;
	SaveArgs.TopLevelFlags = RF_Public | RF_Standalone;
	SaveArgs.SaveFlags = SAVE_NoError;
	SaveArgs.bSlowTask = false;
	const bool bSaved = UPackage::SavePackage(Package, Blueprint, *Filename, SaveArgs);

	if (bSaved)
	{
		UE_LOG(LogRurealEditor, Log, TEXT("Persistence: saved %s."), *Filename);
	}
	else
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Persistence: failed to save %s."), *Filename);
	}

	FPlatformMisc::RequestExit(true);
}

void RurealVerifyPersistentBlueprint()
{
	UPackage* Package = LoadPackage(nullptr, PersistentPackageName, LOAD_None);
	UBlueprint* Blueprint = Package != nullptr
		? FindObject<UBlueprint>(Package, PersistentAssetName)
		: nullptr;

	URsClass* ScriptClass = FindTestScriptClass();
	if (Blueprint != nullptr && ScriptClass != nullptr && Blueprint->ParentClass != ScriptClass)
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Persistence: parent mismatch (expected '%s', got '%s')."),
			*ScriptClass->GetName(),
			Blueprint->ParentClass != nullptr ? *Blueprint->ParentClass->GetName() : TEXT("<none>"));
	}

	const bool bPassed = Blueprint != nullptr
		&& ScriptClass != nullptr
		&& Blueprint->ParentClass == ScriptClass
		&& Blueprint->GeneratedClass != nullptr
		&& Blueprint->GeneratedClass->IsChildOf(ScriptClass);

	if (Blueprint != nullptr)
	{
		UE_LOG(LogRurealEditor, Log, TEXT("Persistence: loaded '%s', parent '%s'."),
			*Blueprint->GetName(),
			Blueprint->ParentClass != nullptr ? *Blueprint->ParentClass->GetName() : TEXT("<none>"));
	}

	if (bPassed)
	{
		UE_LOG(LogRurealEditor, Log, TEXT("Persistence: PASSED."));
	}
	else
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Persistence: FAILED."));
	}

	FPlatformMisc::RequestExit(true);
}
