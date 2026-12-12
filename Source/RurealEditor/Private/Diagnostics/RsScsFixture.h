#pragma once

#if WITH_DEV_AUTOMATION_TESTS

#include "Components/ActorComponent.h"
#include "Containers/StringConv.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/Engine.h"
#include "Engine/SimpleConstructionScript.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/AutomationTest.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/UnrealType.h"

namespace Rureal::ScsEditorFixture
{
	/** Unique, host-owned script parent. Never change a project's loaded Rust actor or a saved Blueprint. */
	inline URsClass* RegisterParent(FAutomationTestBase& Test, bool bWithMesh)
	{
		using namespace Interop;
		struct FOwner
		{
			FTCHARToUTF8 Name;
			FRsScriptComponentDescriptor Mesh{"mesh", "/Script/Engine.StaticMeshComponent"};
			FRsScriptPropertyDescriptor Properties[2]{};
			FRsScriptClassDescriptor Descriptor{};

			FOwner(const FString& ClassName, bool bIncludeMesh) : Name(*ClassName)
			{
				Properties[0].Name = "ScsParentDefault";
				Properties[0].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
				Properties[0].Flags = static_cast<uint32>(EScriptPropertyFlags::BlueprintVisible) | static_cast<uint32>(EScriptPropertyFlags::Edit);
				Properties[0].DefaultValue = 73;
				Properties[1].Name = Mesh.Name;
				Properties[1].Kind = static_cast<uint32>(EScriptTypeKind::Object);
				Properties[1].TypePath = Mesh.ClassPath;
				Properties[1].Flags = static_cast<uint32>(EScriptPropertyFlags::BlueprintVisible)
					| static_cast<uint32>(EScriptPropertyFlags::Component) | static_cast<uint32>(EScriptPropertyFlags::RootComponent);
				Descriptor.AbiVersion = ScriptAbiVersion;
				Descriptor.Size = sizeof(Descriptor);
				Descriptor.ClassName = Name.Get();
				Descriptor.BaseClassPath = "/Script/Engine.Actor";
				Descriptor.Properties = Properties;
				Descriptor.PropertyCount = bIncludeMesh ? 2 : 1;
				Descriptor.Components = bIncludeMesh ? &Mesh : nullptr;
				Descriptor.ComponentCount = bIncludeMesh ? 1 : 0;
			}
		};

		const FString Name = TEXT("ARsScsEditor") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
		FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
		FOwner* Owner = new FOwner(Name, bWithMesh);
		if (!Host.RegisterScriptClassV2(&Owner->Descriptor, Owner, [](void* Data) { delete static_cast<FOwner*>(Data); }))
		{
			delete Owner;
			Test.AddError(TEXT("Register a fixture script parent: ") + Name);
			return nullptr;
		}
		URsClass* Parent = Host.FindScriptClass(FName(*Name));
		UBlueprint* Blueprint = Parent != nullptr ? Cast<UBlueprint>(Parent->ClassGeneratedBy) : nullptr;
		if (!Test.TestTrue(TEXT("Script parent owns one authoritative generated/skeleton layout"), Blueprint != nullptr
			&& Blueprint->GeneratedClass == Parent && Blueprint->SkeletonGeneratedClass == Parent
			&& Blueprint->SimpleConstructionScript == Parent->SimpleConstructionScript))
		{
			return nullptr;
		}
		return Parent;
	}

	inline UBlueprint* CreateChild(URsClass* Parent)
	{
		if (Parent == nullptr)
		{
			return nullptr;
		}
		const FName Name = MakeUniqueObjectName(GetTransientPackage(), UBlueprint::StaticClass(), TEXT("RsScsChild"));
		return FKismetEditorUtilities::CreateBlueprint(Parent, GetTransientPackage(), Name, BPTYPE_Normal,
			UBlueprint::StaticClass(), UBlueprintGeneratedClass::StaticClass());
	}

	inline bool HasParentDefault(const UObject* Object)
	{
		const FIntProperty* Field = IsValid(Object) ? FindFProperty<FIntProperty>(Object->GetClass(), TEXT("ScsParentDefault")) : nullptr;
		return Field != nullptr && Field->GetPropertyValue_InContainer(Object) == 73;
	}

	/** Compile only the transient ordinary child; never ask Kismet to reconstruct the managed parent. */
	inline UBlueprintGeneratedClass* CompileChild(FAutomationTestBase& Test, UBlueprint& Child, FName LocalField)
	{
		FKismetEditorUtilities::CompileBlueprint(&Child, EBlueprintCompileOptions::SkipSave | EBlueprintCompileOptions::SkipGarbageCollection);
		UBlueprintGeneratedClass* Class = Cast<UBlueprintGeneratedClass>(Child.GeneratedClass);
		UClass* Skeleton = Child.SkeletonGeneratedClass;
		if (!Test.TestTrue(TEXT("Blueprint child compiles to a distinct generated class and skeleton"),
			Child.Status != BS_Error && IsValid(Class) && IsValid(Skeleton) && Class != Skeleton
			&& Class->GetSuperClass() == Child.ParentClass && Class->SimpleConstructionScript == Child.SimpleConstructionScript
			&& FindFProperty<FObjectProperty>(Class, LocalField) && FindFProperty<FObjectProperty>(Skeleton, LocalField)))
		{
			return nullptr;
		}
		Test.TestTrue(TEXT("Parent and child CDOs keep the declared nonzero default"),
			HasParentDefault(Child.ParentClass->GetDefaultObject()) && HasParentDefault(Class->GetDefaultObject()));
		return Class;
	}

	/** Isolated contexts; never replace GWorld or tear down a pre-existing editor/PIE session. */
	struct FWorld final
	{
		FWorld() = default;
		FWorld(const FWorld&) = delete;
		FWorld& operator=(const FWorld&) = delete;
		~FWorld() { Destroy(); }

		bool Create(FAutomationTestBase& Test, int32 PieId = INDEX_NONE)
		{
			if (!Test.TestTrue(TEXT("Create one isolated context on the game thread"), IsInGameThread() && GEngine && !World))
			{
				return false;
			}
			const EWorldType::Type Type = PieId == INDEX_NONE ? EWorldType::Editor : EWorldType::PIE;
			UPackage* Package = CreatePackage(nullptr);
			if (!Test.TestNotNull(TEXT("Create a dedicated world package"), Package))
			{
				return false;
			}
			Package->SetPIEInstanceID(PieId);
			World = UWorld::CreateWorld(Type, false, NAME_None, Package);
			if (!Test.TestNotNull(TEXT("Create an initialized world"), World))
			{
				return false;
			}
			FWorldContext& Context = GEngine->CreateNewWorldContext(Type);
			Context.PIEInstance = PieId;
			Context.SetCurrentWorld(World);
			return true;
		}

		void Destroy()
		{
			if (World != nullptr)
			{
				UWorld* Old = World;
				World = nullptr;
				Old->DestroyWorld(false);
				GEngine->DestroyWorldContext(Old);
			}
		}

		AActor* Spawn(UClass* Class, FName Name = NAME_None) const
		{
			FActorSpawnParameters Params;
			Params.Name = Name;
			Params.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
			return IsValid(Class) && IsValid(World) && !World->bIsTearingDown
				? World->SpawnActor<AActor>(Class, FTransform::Identity, Params) : nullptr;
		}
		UWorld* World = nullptr;
	};

	template <typename T>
	T* Read(const AActor* Actor, FName Name)
	{
		const auto* Slot = IsValid(Actor) ? FindFProperty<FObjectProperty>(Actor->GetClass(), Name) : nullptr;
		T* Value = Slot != nullptr ? Cast<T>(Slot->GetObjectPropertyValue_InContainer(Actor)) : nullptr;
		return IsValid(Value) && Value->GetClass() == T::StaticClass() && Value->GetOwner() == Actor
			&& Value->GetOuter() == Actor && Value->GetWorld() == Actor->GetWorld() && Value->IsRegistered()
			&& !Value->IsTemplate() && Value->CreationMethod == EComponentCreationMethod::SimpleConstructionScript ? Value : nullptr;
	}

	inline int32 CountScs(const AActor& Actor)
	{
		int32 Count = 0;
		for (const UActorComponent* Component : Actor.GetComponents())
		{
			// Editor sprite components are created for visualized scene components and are not part of the runtime layout.
			Count += IsValid(Component) && !Component->IsVisualizationComponent()
				&& Component->CreationMethod == EComponentCreationMethod::SimpleConstructionScript ? 1 : 0;
		}
		return Count;
	}
}

#endif // WITH_DEV_AUTOMATION_TESTS
