#include "CoreMinimal.h"

#if UE_BUILD_DEVELOPMENT && !WITH_EDITOR && !UE_SERVER

#include "Components/StaticMeshComponent.h"
#include "Engine/InheritableComponentHandler.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/IConsoleManager.h"
#include "HAL/PlatformProperties.h"
#include "Misc/PackageName.h"
#include "Misc/ScopeExit.h"
#include "Binds/RsScriptAccess.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/GarbageCollection.h"
#include "UObject/SoftObjectPath.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

namespace Rureal::ScsCookedValueProbe
{
	/** A read-only check of an explicitly supplied cooked fixture, never a migration or an editor substitute. */
	static FString Probe(const TArray<FString>& Args, UWorld* World)
	{
		if (!IsInGameThread() || IsGarbageCollecting() || IsRunningCommandlet() || !FPlatformProperties::RequiresCookedData()
			|| !IsValid(World) || World->WorldType != EWorldType::Game || World->bIsTearingDown || !World->HasBegunPlay()
			|| World->GetNetMode() != NM_Standalone)
		{
			return TEXT("requires a running cooked standalone Development game");
		}
		int32 Expected = 0;
		if (Args.Num() != 4 || Args[0].IsEmpty() || Args[0].Len() >= NAME_SIZE || Args[2].IsEmpty() || Args[2].Len() >= NAME_SIZE
			|| !Args[1].StartsWith(TEXT("/Game/")) || !Args[1].EndsWith(TEXT("_C")) || !FPackageName::IsValidObjectPath(Args[1])
			|| !LexTryParseString(Expected, *Args[3]) || Expected == 0 || LexToString(Expected) != Args[3])
		{
			return TEXT("expected <script-name> <cooked /Game/..._C path> <mesh-field> <nonzero int32 priority>");
		}
		const FName Field(*Args[2]);
		FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
		URsClass* Parent = Host.FindScriptClass(FName(*Args[0]));
		if (!IsValid(Parent) || !Parent->IsChildOf(AActor::StaticClass())
			|| Parent->HasAnyClassFlags(CLASS_Abstract | CLASS_Deprecated | CLASS_NewerVersionExists))
		{
			return TEXT("the requested script parent is not a live concrete actor class");
		}
		USimpleConstructionScript* Script = Parent->SimpleConstructionScript;
		USCS_Node* Node = Script ? Script->FindSCSNode(Field) : nullptr;
		const auto* ParentTemplate = Node ? Cast<UStaticMeshComponent>(Node->ComponentTemplate) : nullptr;
		const auto* Slot = FindFProperty<FObjectProperty>(Parent, Field);
		if (!IsValid(ParentTemplate) || !Slot || Slot->ArrayDim != 1 || Slot->GetOwnerClass() != Parent
			|| !Script->GetRootNodes().Contains(Node) || Node->GetVariableName() != Field || !Node->VariableGuid.IsValid()
			|| Node->ComponentClass != ParentTemplate->GetClass() || ParentTemplate->GetOuter() != Parent
			|| !Slot->PropertyClass || !ParentTemplate->IsA(Slot->PropertyClass) || ParentTemplate->TranslucencySortPriority == Expected)
		{
			return TEXT("missing reflected parent mesh root or expected value equals the parent template");
		}
		const int32 Baseline = ParentTemplate->TranslucencySortPriority;
		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		TStrongObjectPtr<UBlueprintGeneratedClass> Child(Cast<UBlueprintGeneratedClass>(FSoftClassPath(Args[1]).TryLoad()));
		// Loading a class and spawning even a fixture actor can run user code. Never reuse a
		// property address after invalidation or keep spawning into a world being destroyed.
		auto IsCurrent = [&]()
		{
			return Generation == Rureal::Script::GetReflectionGeneration() && IsValid(World) && !World->bIsTearingDown
				&& IsValid(Parent) && Host.FindScriptClass(FName(*Args[0])) == Parent && IsValid(Child.Get())
				&& Child->GetSuperClass() == Parent && Parent->SimpleConstructionScript == Script
				&& IsValid(Node) && Node->ComponentTemplate == ParentTemplate && IsValid(ParentTemplate);
		};
		if (!IsCurrent() || Child->GetPathName() != Args[1] || !Child->UseFastPathComponentInstancing()
			|| Child->HasAnyClassFlags(CLASS_Abstract | CLASS_Deprecated | CLASS_NewerVersionExists))
		{
			return TEXT("missing direct cooked child, changed parent, or component fast path unavailable");
		}
		const FComponentKey Key(Node);
		UInheritableComponentHandler* Handler = Child->GetInheritableComponentHandler(false);
		auto* Override = Handler ? Cast<UStaticMeshComponent>(Handler->GetOverridenComponentTemplate(Key)) : nullptr;
		const FBlueprintCookedComponentInstancingData* Data = Handler ? Handler->GetOverridenComponentTemplateData(Key) : nullptr;
		if (!IsValid(Override) || Override == ParentTemplate || Override->GetOuter() != Child.Get()
			|| Override->GetClass() != ParentTemplate->GetClass() || Override->TranslucencySortPriority != Expected
			|| Node->GetActualComponentTemplate(Child.Get()) != Override || !Data || !Data->bHasValidCookedData
			|| Node->GetActualComponentTemplateData(Child.Get()) != Data || Data->ComponentTemplateClass != Override->GetClass()
			|| Data->ComponentTemplateName != Override->GetFName() || Data->GetCachedPropertyData().IsEmpty()
			|| !Data->ChangedPropertyList.ContainsByPredicate([&](const FBlueprintComponentChangedPropertyInfo& Entry)
			{
				return Entry.PropertyScope == Override->GetClass() && Entry.PropertyName == TEXT("TranslucencySortPriority") && Entry.ArrayIndex == 0;
			}))
		{
			return FString::Printf(TEXT("stale or empty cooked mesh override, runtime GUID %s"), *Node->VariableGuid.ToString(EGuidFormats::Digits));
		}

		TArray<TWeakObjectPtr<AActor>> Spawned;
		ON_SCOPE_EXIT
		{
			for (TWeakObjectPtr<AActor> Weak : Spawned)
			{
				if (AActor* Actor = Weak.Get())
				{
					Actor->Destroy();
				}
			}
		};
		auto SpawnMesh = [&](UClass* Class, int32 Priority) -> UStaticMeshComponent*
		{
			if (!IsCurrent())
			{
				return nullptr;
			}
			FActorSpawnParameters Params;
			Params.ObjectFlags = RF_Transient;
			Params.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
			AActor* Actor = World->SpawnActor<AActor>(Class, FTransform::Identity, Params);
			if (!IsValid(Actor))
			{
				return nullptr;
			}
			Spawned.Add(Actor);
			if (!IsCurrent() || Actor->GetClass() != Class)
			{
				return nullptr;
			}
			const auto* Property = FindFProperty<FObjectProperty>(Class, Field);
			auto* Mesh = Property == Slot ? Cast<UStaticMeshComponent>(Property->GetObjectPropertyValue_InContainer(Actor)) : nullptr;
			int32 ScsCount = 0;
			for (const UActorComponent* Component : Actor->GetComponents())
			{
				ScsCount += IsValid(Component) && Component->CreationMethod == EComponentCreationMethod::SimpleConstructionScript ? 1 : 0;
			}
			return ScsCount == 1 && IsValid(Mesh) && Mesh->GetOwner() == Actor && Mesh->GetWorld() == World
				&& Mesh->GetClass() == ParentTemplate->GetClass() && Mesh->IsRegistered() && Actor->GetRootComponent() == Mesh
				&& !Mesh->GetAttachParent() && Mesh->GetAttachSocketName().IsNone() && Mesh->TranslucencySortPriority == Priority
				&& Mesh->CreationMethod == EComponentCreationMethod::SimpleConstructionScript ? Mesh : nullptr;
		};
		UStaticMeshComponent* Original = SpawnMesh(Parent, Baseline);
		UStaticMeshComponent* First = SpawnMesh(Child.Get(), Expected);
		UStaticMeshComponent* Second = SpawnMesh(Child.Get(), Expected);
		if (!IsCurrent() || !IsValid(Override) || !IsValid(Original) || !IsValid(First) || !IsValid(Second)
			|| First == Second || Original == First || Original == Second
			|| Original->TranslucencySortPriority != Baseline || First->TranslucencySortPriority != Expected
			|| ParentTemplate->TranslucencySortPriority != Baseline || Override->TranslucencySortPriority != Expected)
		{
			return TEXT("parent or two child instances did not preserve the expected distinct mesh roots and values");
		}
		return FString();
	}

	static void Run(const TArray<FString>& Args, UWorld* World)
	{
		static bool bRunning = false;
		if (!IsInGameThread() || bRunning)
		{
			return;
		}
		TGuardValue<bool> Guard(bRunning, true);
		const FString Error = Probe(Args, World);
		if (Error.IsEmpty())
		{
			UE_LOG(LogRureal, Display, TEXT("PASS: cooked SCS value %s.%s -> %s priority=%s"), *Args[0], *Args[2], *Args[1], *Args[3]);
		}
		else
		{
			UE_LOG(LogRureal, Error, TEXT("FAIL: cooked SCS value: %s"), *Error);
		}
	}

	static FAutoConsoleCommandWithWorldAndArgs Command(TEXT("Rureal.ProbeCookedScsValue"),
		TEXT("Check one cooked inherited SCS mesh root: <script-name> <child-class-path> <mesh-field> <priority>"),
		FConsoleCommandWithWorldAndArgsDelegate::CreateStatic(&Run));
}

#endif // UE_BUILD_DEVELOPMENT && !WITH_EDITOR && !UE_SERVER
