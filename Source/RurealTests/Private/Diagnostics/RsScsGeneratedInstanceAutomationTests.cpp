#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Components/SceneComponent.h"
#include "Components/StaticMeshComponent.h"
#include "Diagnostics/RsScsFixture.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/Engine.h"
#include "Engine/InheritableComponentHandler.h"
#include "Engine/Level.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "GameFramework/SpringArmComponent.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/ObjectKey.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace
{
	const FName MeshName(TEXT("mesh"));
	const FName ArmName(TEXT("ScsProbeArm"));
	const FName SocketChildName(TEXT("ScsProbeSocketChild"));
	constexpr float InitialArmLength = 173.0f;
	constexpr float EditedArmLength = 347.0f;

	template <typename ComponentType>
	ComponentType* ReadScsComponent(const AActor& Actor, FName Name)
	{
		const FObjectProperty* Property = FindFProperty<FObjectProperty>(Actor.GetClass(), Name);
		return Property != nullptr ? Cast<ComponentType>(Property->GetObjectPropertyValue_InContainer(&Actor)) : nullptr;
	}

	AActor* SpawnScsActor(UWorld& World, UClass* Class)
	{
		FActorSpawnParameters Parameters;
		Parameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		return World.SpawnActor<AActor>(Class, FTransform::Identity, Parameters);
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScsGeneratedInstanceAutomationTest,
	"Rureal.Runtime.SCS.GeneratedInstanceReinstance",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScsGeneratedInstanceAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	URsClass* ParentClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(FName(TestFixtureActorName()));
	if (ParentClass == nullptr)
	{
		AddInfo(TEXT("test fixture actor is not staged; using an in-process V2 descriptor, not packaged Rust evidence."));
		ParentClass = Rureal::ScsEditorFixture::RegisterParent(*this, true);
	}
	if (!TestNotNull(TEXT("Script actor fixture is registered"), ParentClass))
	{
		return false;
	}
	USimpleConstructionScript* ParentScript = ParentClass->SimpleConstructionScript;
	USCS_Node* MeshNode = ParentScript != nullptr ? ParentScript->FindSCSNode(MeshName) : nullptr;
	const UStaticMeshComponent* ParentTemplate = MeshNode != nullptr
		? Cast<UStaticMeshComponent>(MeshNode->ComponentTemplate) : nullptr;
	if (!TestNotNull(TEXT("Rust actor has a static mesh SCS template"), ParentTemplate))
	{
		return false;
	}
	const bool bParentCastsShadow = ParentTemplate->CastShadow;
	const int32 ParentPriority = ParentTemplate->TranslucencySortPriority;
	const int32 OverridePriority = ParentPriority == 317 ? 318 : 317;

	UEngine* Engine = GEngine;
	if (!TestNotNull(TEXT("Engine is available for the isolated world context"), Engine))
	{
		return false;
	}
	UWorld* World = UWorld::CreateWorld(EWorldType::Editor, false);
	if (!TestNotNull(TEXT("Isolated actor world is created"), World))
	{
		return false;
	}
	Engine->CreateNewWorldContext(EWorldType::Editor).SetCurrentWorld(World);
	ON_SCOPE_EXIT
	{
		World->DestroyWorld(false);
		Engine->DestroyWorldContext(World);
	};

	const FName BlueprintName = MakeUniqueObjectName(GetTransientPackage(), UBlueprint::StaticClass(), TEXT("RsScsProbe"));
	TStrongObjectPtr<UBlueprint> Blueprint(FKismetEditorUtilities::CreateBlueprint(
		ParentClass, GetTransientPackage(), BlueprintName,
		BPTYPE_Normal, UBlueprint::StaticClass(), UBlueprintGeneratedClass::StaticClass()));
	if (!TestNotNull(TEXT("Transient Blueprint child is created"), Blueprint.Get()))
	{
		return false;
	}
	USimpleConstructionScript* ChildScript = Blueprint->SimpleConstructionScript;
	if (!TestNotNull(TEXT("Blueprint child has a construction script"), ChildScript))
	{
		return false;
	}

	USCS_Node* ArmNode = ChildScript->CreateNode(USpringArmComponent::StaticClass(), ArmName);
	ChildScript->AddNode(ArmNode);
	ArmNode->SetParent(MeshNode);
	CastChecked<USpringArmComponent>(ArmNode->ComponentTemplate)->TargetArmLength = InitialArmLength;

	auto CompileChild = [this, &Blueprint]() -> UBlueprintGeneratedClass*
	{
		FKismetEditorUtilities::CompileBlueprint(Blueprint.Get(), EBlueprintCompileOptions::SkipSave | EBlueprintCompileOptions::SkipGarbageCollection);
		if (!TestTrue(TEXT("Blueprint child compiles without errors"), Blueprint->Status != BS_Error))
		{
			return nullptr;
		}
		UBlueprintGeneratedClass* GeneratedClass = Cast<UBlueprintGeneratedClass>(Blueprint->GeneratedClass);
		return TestNotNull(TEXT("Blueprint child has a generated class"), GeneratedClass) ? GeneratedClass : nullptr;
	};

	auto CheckMesh = [this](const AActor& Actor, const FString& Phase)
	{
		UStaticMeshComponent* Mesh = ReadScsComponent<UStaticMeshComponent>(Actor, MeshName);
		if (TestNotNull(Phase + TEXT(": reflected mesh property resolves"), Mesh))
		{
			TestTrue(Phase + TEXT(": mesh is an owned, registered SCS component"), Mesh->GetOwner() == &Actor
				&& Mesh->IsRegistered() && Mesh->CreationMethod == EComponentCreationMethod::SimpleConstructionScript);
			TestTrue(Phase + TEXT(": mesh is the instance root"), Actor.GetRootComponent() == Mesh);
		}
		return Mesh;
	};

	auto CheckShadowDefault = [this](const UStaticMeshComponent* Mesh, const FString& Phase, bool bExpectedCastShadow)
	{
		if (Mesh != nullptr)
		{
			TestEqual(Phase + TEXT(": mesh uses the expected template shadow setting"), bool(Mesh->CastShadow), bExpectedCastShadow);
		}
	};

	// SCS instances live on the actor, not on the class default object. Both the parent and
	// the Blueprint child (generated or skeleton class) must keep a null reflected slot.
	auto CheckCdoSlots = [this](const UClass* Class, const TCHAR* Phase)
	{
		const FObjectProperty* Slot = IsValid(Class) ? FindFProperty<FObjectProperty>(Class, MeshName) : nullptr;
		const UObject* Cdo = IsValid(Class) ? Class->GetDefaultObject() : nullptr;
		TestTrue(FString(Phase) + TEXT(": mesh slot exists and the CDO holds no SCS instance"),
			Slot != nullptr && Cdo != nullptr && Slot->GetObjectPropertyValue_InContainer(Cdo) == nullptr);
	};

	auto CheckChild = [this, &CheckMesh, &CheckShadowDefault, bParentCastsShadow](
		const AActor& Actor, const FString& Phase, bool bEdited, bool bFreshSpawn)
	{
		UStaticMeshComponent* Mesh = CheckMesh(Actor, Phase);
		if (bFreshSpawn)
		{
			CheckShadowDefault(Mesh, Phase, bEdited ? !bParentCastsShadow : bParentCastsShadow);
		}
		USpringArmComponent* Arm = ReadScsComponent<USpringArmComponent>(Actor, ArmName);
		if (TestNotNull(Phase + TEXT(": reflected spring arm property resolves"), Arm))
		{
			TestTrue(Phase + TEXT(": owned spring arm attaches to the inherited mesh instance"),
				Arm->GetOwner() == &Actor && Arm->IsRegistered() && Mesh != nullptr && Arm->GetAttachParent() == Mesh);
			if (bFreshSpawn)
			{
				TestEqual(Phase + TEXT(": spring arm uses the expected template length"), Arm->TargetArmLength,
					bEdited ? EditedArmLength : InitialArmLength);
			}
		}
		USceneComponent* SocketChild = ReadScsComponent<USceneComponent>(Actor, SocketChildName);
		if (!bEdited)
		{
			TestNull(Phase + TEXT(": socket child is not present before the structural edit"), SocketChild);
		}
		else if (TestNotNull(Phase + TEXT(": reflected socket child property resolves"), SocketChild))
		{
			TestTrue(Phase + TEXT(": owned socket child attaches to the local spring arm instance"),
				SocketChild->GetOwner() == &Actor && SocketChild->IsRegistered()
				&& Arm != nullptr && SocketChild->GetAttachParent() == Arm);
			TestEqual(Phase + TEXT(": socket child uses the spring arm socket"), SocketChild->GetAttachSocketName(),
				USpringArmComponent::SocketName);
		}
	};

	UBlueprintGeneratedClass* GeneratedClass = CompileChild();
	if (GeneratedClass == nullptr)
	{
		return false;
	}
	CheckCdoSlots(ParentClass, TEXT("Script parent before edit"));
	CheckCdoSlots(GeneratedClass, TEXT("Blueprint child generated class before edit"));
	CheckCdoSlots(Blueprint->SkeletonGeneratedClass, TEXT("Blueprint child skeleton class before edit"));
	AActor* ParentActor = SpawnScsActor(*World, ParentClass);
	AActor* LiveChild = SpawnScsActor(*World, GeneratedClass);
	if (!TestNotNull(TEXT("Rust actor fixture spawns"), ParentActor)
		|| !TestNotNull(TEXT("Initial Blueprint child spawns"), LiveChild))
	{
		return false;
	}
	const FString ParentBeforePhase(TEXT("Rust parent before edit"));
	CheckShadowDefault(CheckMesh(*ParentActor, ParentBeforePhase), ParentBeforePhase, bParentCastsShadow);
	CheckChild(*LiveChild, TEXT("Initial Blueprint child"), false, true);
	const FName LiveChildName = LiveChild->GetFName();
	const FObjectKey OriginalChild(LiveChild);

	// Recompilation takes the override handler from the Blueprint, not the old generated class.
	UInheritableComponentHandler* Handler = Blueprint->GetInheritableComponentHandler(true);
	if (!TestNotNull(TEXT("Blueprint child has an inherited component override handler"), Handler))
	{
		return false;
	}
	UStaticMeshComponent* MeshOverride = Cast<UStaticMeshComponent>(
		Handler->CreateOverridenComponentTemplate(FComponentKey(MeshNode)));
	if (!TestNotNull(TEXT("Blueprint child creates an inherited mesh override"), MeshOverride)
		|| !TestTrue(TEXT("Override is separate from the Rust template"), MeshOverride != ParentTemplate))
	{
		return false;
	}
	MeshOverride->SetCastShadow(!bParentCastsShadow);
	MeshOverride->SetTranslucentSortPriority(OverridePriority);
	CastChecked<USpringArmComponent>(ArmNode->ComponentTemplate)->TargetArmLength = EditedArmLength;

	// Add a reflected component to change the class layout and exercise actor replacement on compile.
	USCS_Node* SocketChildNode = ChildScript->CreateNode(USceneComponent::StaticClass(), SocketChildName);
	SocketChildNode->AttachToName = USpringArmComponent::SocketName;
	ArmNode->AddChildNode(SocketChildNode);

	GeneratedClass = CompileChild();
	if (GeneratedClass == nullptr)
	{
		return false;
	}
	CheckCdoSlots(GeneratedClass, TEXT("Blueprint child generated class after edit"));
	CheckCdoSlots(Blueprint->SkeletonGeneratedClass, TEXT("Blueprint child skeleton class after edit"));
	CheckCdoSlots(ParentClass, TEXT("Script parent after child edit"));
	// Resolve the record again after compile. A stale pointer to the pre-compile override
	// is not evidence that the generated class selected it, or that it has a cookable delta.
	UInheritableComponentHandler* CurrentHandler = GeneratedClass->GetInheritableComponentHandler(false);
	const FComponentKey Key(MeshNode);
	UStaticMeshComponent* CurrentOverride = CurrentHandler != nullptr
		? Cast<UStaticMeshComponent>(CurrentHandler->GetOverridenComponentTemplate(Key)) : nullptr;
	if (!TestTrue(TEXT("The child selects exactly its keyed value override"), IsValid(CurrentOverride)
		&& CurrentOverride != ParentTemplate && CurrentOverride->GetOuter() == GeneratedClass
		&& CurrentOverride == MeshNode->GetActualComponentTemplate(GeneratedClass)
		&& CurrentHandler->FindKey(CurrentOverride).Match(Key) && bool(CurrentOverride->CastShadow) != bParentCastsShadow))
	{
		return false;
	}
	FBlueprintCookedComponentInstancingData Delta;
	FBlueprintEditorUtils::BuildComponentInstancingData(CurrentOverride, Delta, /*bUseTemplateArchetype=*/true);
	if (!TestTrue(TEXT("The inherited override has a non-editor CastShadow value delta"), Delta.bHasValidCookedData
		&& Delta.ChangedPropertyList.ContainsByPredicate([](const FBlueprintComponentChangedPropertyInfo& Entry)
		{
			return Entry.PropertyName == TEXT("CastShadow") && Entry.ArrayIndex == 0;
		})))
	{
		return false;
	}
	// Use a separate data object for the cook-default (CDO) comparison. Never write an
	// editor-built cache into a live Blueprint record or pretend this is a packaged run.
	FBlueprintCookedComponentInstancingData Data;
	FBlueprintEditorUtils::BuildComponentInstancingData(CurrentOverride, Data);
	if (TestTrue(TEXT("Cook-default gathering includes a changed runtime value"), Data.bHasValidCookedData
		&& Data.ChangedPropertyList.ContainsByPredicate([](const FBlueprintComponentChangedPropertyInfo& Entry)
		{
			return Entry.PropertyName == TEXT("TranslucencySortPriority") && Entry.ArrayIndex == 0;
		})))
	{
		Data.BuildCachedPropertyDataFromTemplate(CurrentOverride);
		AActor* Receiver = SpawnScsActor(*World, AActor::StaticClass());
		UStaticMeshComponent* Restored = Receiver != nullptr && !Data.GetCachedPropertyData().IsEmpty()
			? Cast<UStaticMeshComponent>(Receiver->CreateComponentFromTemplateData(&Data)) : nullptr;
		TestTrue(TEXT("The instancing stream restores the changed value on a separate actor"),
			IsValid(Restored) && Restored->GetOwner() == Receiver && Restored->GetClass() == CurrentOverride->GetClass()
			&& bool(Restored->CastShadow) != bParentCastsShadow && Restored->TranslucencySortPriority == OverridePriority);
	}
	AActor* ReinstancedChild = FindObjectFast<AActor>(World->PersistentLevel, LiveChildName);
	if (TestTrue(TEXT("Live child remains in the world after compile"), IsValid(ReinstancedChild)))
	{
		TestTrue(TEXT("Compile replaced the live child"), FObjectKey(ReinstancedChild) != OriginalChild);
		TestTrue(TEXT("Reinstanced child uses the current generated class"), ReinstancedChild->GetClass() == GeneratedClass);
		CheckChild(*ReinstancedChild, TEXT("Reinstanced Blueprint child"), true, false);
	}
	if (AActor* FreshChild = SpawnScsActor(*World, GeneratedClass);
		TestNotNull(TEXT("Edited Blueprint child spawns"), FreshChild))
	{
		CheckChild(*FreshChild, TEXT("Fresh Blueprint child"), true, true);
		const auto* FreshMesh = ReadScsComponent<UStaticMeshComponent>(*FreshChild, MeshName);
		TestTrue(TEXT("The fresh child observes the gathered runtime override, not the parent default"),
			FreshMesh && FreshMesh->TranslucencySortPriority == OverridePriority && ParentTemplate->TranslucencySortPriority == ParentPriority);
		TestEqual(TEXT("No duplicated SCS nodes after recompilation"), Rureal::ScsEditorFixture::CountScs(*FreshChild), 3);
	}
	if (AActor* FreshParent = SpawnScsActor(*World, ParentClass);
		TestNotNull(TEXT("Rust parent still spawns after child edit"), FreshParent))
	{
		const FString ParentAfterPhase(TEXT("Rust parent after child edit"));
		CheckShadowDefault(CheckMesh(*FreshParent, ParentAfterPhase), ParentAfterPhase, bParentCastsShadow);
	}
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS
