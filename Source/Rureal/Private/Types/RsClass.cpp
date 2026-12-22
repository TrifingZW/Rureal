#include "Types/RsClass.h"

#include "Binds/RsScriptAccess.h"
#include "Engine/Blueprint.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "Extensions/Replication/RsReplicationActor.h"
#include "Internal/RsRuntimeAccess.h"
#include "Net/Core/PropertyConditions/PropertyConditions.h"
#include "Net/Core/PropertyConditions/RepChangedPropertyTracker.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "RsHandleRegistry.h"
#include "Rureal.h"
#include "UObject/CoreNet.h"
#include "UObject/GarbageCollection.h"
#include "UObject/UnrealType.h"

bool URsClass::ConfigureCustomReplication(
	const Rureal::Interop::FRsScriptClassDescriptor& Descriptor, FString& OutError)
{
	OutError.Reset();
	if (!IsInGameThread() || HasAnyClassFlags(CLASS_ReplicationDataIsSetUp)
		|| Descriptor.PropertyCount < 0 || (Descriptor.PropertyCount > 0 && Descriptor.Properties == nullptr))
	{
		OutError = TEXT("invalid custom replication table or class already linked for networking.");
		return false;
	}

	TArray<FName> Names;
	for (int32 Index = 0; Index < Descriptor.PropertyCount; ++Index)
	{
		const auto& Field = Descriptor.Properties[Index];
		if (Field.LifetimeCondition == nullptr)
		{
			continue;
		}
		FString Condition(UTF8_TO_TCHAR(Field.LifetimeCondition));
		Condition.RemoveFromStart(TEXT("COND_"));
		if (Condition != TEXT("Custom"))
		{
			continue;
		}

		const FName Name = Field.Name != nullptr ? FName(UTF8_TO_TCHAR(Field.Name)) : NAME_None;
		if (Name.IsNone() || Names.Contains(Name) || Names.Num() >= 32
			|| (Field.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::Replicated)) == 0)
		{
			OutError = FString::Printf(TEXT("invalid Custom property '%s'; expected at most 32 distinct replicated fields."),
				*Name.ToString());
			return false;
		}
		Names.Add(Name);
	}

	if ((!Names.IsEmpty() || Descriptor.GetCustomReplicationState != nullptr)
		&& (Names.IsEmpty() || GetSuperClass() != ARsReplicationActor::StaticClass()
			|| Descriptor.GetCustomReplicationState == nullptr
			|| Descriptor.CreateInstance == nullptr || Descriptor.DestroyInstance == nullptr))
	{
		OutError = TEXT("Custom replication requires RsReplicationActor, replicated Custom fields and an instance condition hook with create/destroy.");
		return false;
	}
	CustomReplicationProperties = MoveTemp(Names);
	CustomReplicationCallback = Descriptor.GetCustomReplicationState;
	return true;
}

void URsClass::Link(FArchive& Ar, bool bRelinkExistingProperties)
{
	Super::Link(Ar, bRelinkExistingProperties);

	// GetLifetimeBlueprintReplicationList stops at this count. Recompute rather than
	// incrementing on relink, and never count the native parent's replicated fields.
	NumReplicatedProperties = 0;
	for (FProperty* Property : TFieldRange<FProperty>(this, EFieldIteratorFlags::ExcludeSuper))
	{
		if (!Property->HasAnyPropertyFlags(CPF_Net))
		{
			continue;
		}
		if (Property->GetBlueprintReplicationCondition() == COND_Custom
			&& (!IsChildOf(ARsReplicationActor::StaticClass()) || !CustomReplicationProperties.Contains(Property->GetFName())))
		{
			Property->ClearPropertyFlags(CPF_Net | CPF_RepNotify);
			Property->RepNotifyFunc = NAME_None;
			UE_LOG(LogRureal, Warning, TEXT("Script class '%s': custom replication disabled for '%s' (no instance condition hook)."),
				*GetName(), *Property->GetName());
			continue;
		}
		++NumReplicatedProperties;
	}
}

void URsClass::ApplyReplicationConditions(const ARsReplicationActor& Instance, FCustomPropertyConditionState* InitialState)
{
	// The tracker is created lazily *after* GetReplicatedCustomConditionState.
	// PreReplication's IRepChangedPropertyTracker argument is a dummy in UE 5.8.
	const bool bGameThread = IsInGameThread();
	TSharedPtr<FRepChangedPropertyTracker> Tracker;
	if (InitialState == nullptr)
	{
		if (!bGameThread || !IsValid(&Instance))
		{
			return;
		}
		Tracker = UE::Net::Private::FNetPropertyConditionManager::Get().FindPropertyTracker(FObjectKey(&Instance));
		if (!Tracker.IsValid())
		{
			return;
		}
	}
	const UClass* Actual = Instance.GetClass();
	for (const UClass* It = Actual; It != nullptr; It = It->GetSuperClass())
	{
		const URsClass* Declaring = Cast<URsClass>(It);
		if (Declaring == nullptr || Declaring->CustomReplicationProperties.IsEmpty())
		{
			continue;
		}

		// UE prepends parent slots and sorts ClassReps by offset. Snapshot indices,
		// not FProperty pointers, before a callback that can invalidate reflection.
		struct FSlot { uint16 RepIndex; uint32 Bit; };
		TArray<FSlot, TInlineAllocator<32>> Slots;
		const int32 Count = InitialState != nullptr ? InitialState->GetNumProperties() : Tracker->GetParentCount();
		for (const FRepRecord& Rep : Actual->ClassReps)
		{
			const FProperty* Property = Rep.Property;
			if (Property == nullptr || Property->GetOwnerClass() != Declaring
				|| Property->GetBlueprintReplicationCondition() != COND_Custom || Property->RepIndex >= Count)
			{
				continue;
			}
			const int32 Bit = Declaring->CustomReplicationProperties.IndexOfByKey(Property->GetFName());
			Slots.Add(FSlot{Property->RepIndex, Bit >= 0 && Bit < 32 ? (1u << Bit) : 0u});
			if (InitialState != nullptr)
			{
				InitialState->SetActiveState(Property->RepIndex, false);
			}
		}

		// A PIE copy has the same bit order, but never owns the DLL callback.
		uint32 Mask = 0;
		FRurealRuntimeHost* Host = bGameThread ? RsGetRuntimeHost() : nullptr;
		if (!Slots.IsEmpty() && Host != nullptr && Host->CanScheduleScriptCallbacks()
			&& !IsGarbageCollecting() && Host->HasScriptInstanceState(&Instance)
			&& !Instance.IsTemplate() && !Instance.IsActorBeingDestroyed()
			&& !Actual->HasAnyClassFlags(CLASS_NewerVersionExists))
		{
			const FName Name = Declaring->GetScriptClassName();
			const URsClass* Registered = Host->FindScriptClass(Name);
			const uint64 ObjectId = Rureal::Interop::MakeObjectId(&Instance);
			if (IsValid(Registered) && Registered->CustomReplicationCallback != nullptr
				&& Registered->CustomReplicationProperties == Declaring->CustomReplicationProperties && ObjectId != 0)
			{
				const uint64 Generation = Rureal::Script::GetReflectionGeneration();
				const TWeakObjectPtr<const ARsReplicationActor> WeakInstance(&Instance);
				const auto Callback = Registered->CustomReplicationCallback;
				Mask = Callback(ObjectId);
				if (!WeakInstance.IsValid() || Instance.GetClass() != Actual || Instance.IsActorBeingDestroyed()
					|| (Tracker.IsValid() && Tracker != UE::Net::Private::FNetPropertyConditionManager::Get().FindPropertyTracker(FObjectKey(&Instance))))
				{
					return;
				}
				if (Generation != Rureal::Script::GetReflectionGeneration() || Host != RsGetRuntimeHost()
					|| Host->FindScriptClass(Name) != Registered || !Host->HasScriptInstanceState(&Instance)
					|| Registered->CustomReplicationCallback != Callback)
				{
					Mask = 0;
				}
			}
		}
		for (const FSlot& Slot : Slots)
		{
			const bool bActive = (Mask & Slot.Bit) != 0;
			if (InitialState != nullptr)
			{
				InitialState->SetActiveState(Slot.RepIndex, bActive);
			}
			else if (Tracker->IsParentActive(Slot.RepIndex) != bActive)
			{
				UE::Net::Private::FNetPropertyConditionManager::Get().SetPropertyActiveOverride(&Instance, Slot.RepIndex, bActive);
			}
		}
		// Only the direct native-adapter child can declare a custom mask.
		return;
	}
}

void URsClass::PostDuplicate(bool bDuplicateForPIE)
{
	Super::PostDuplicate(bDuplicateForPIE);
	bDeferredCreation = false;
	Rureal::Internal::BumpAllRsHandleReflectionEpochs();

#if WITH_EDITOR
	// PIE 与编辑器复制会创建新的类对象。复用源类的受管注册，使副本的实例仍能
	// 解析到自己的 Rust 部分、函数与委托绑定。
	UBlueprint* Blueprint = Cast<UBlueprint>(ClassGeneratedBy);
	if (Blueprint == nullptr)
	{
		return;
	}

	URsClass* SourceClass = Cast<URsClass>(Blueprint->GeneratedClass);
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if ((SourceClass == nullptr || SourceClass == this) && Host != nullptr)
	{
		// 复制出的蓝图可能已将 GeneratedClass 指向本类。
		// 因此改为按拷贝过来的脚本名称解析规范注册。
		SourceClass = Host->FindScriptClass(GetScriptClassName());
	}

	if (SourceClass == nullptr || SourceClass == this || Host == nullptr)
	{
		return;
	}

	Host->MapDuplicatedScriptClass(this, SourceClass);
#endif
}

void URsClass::PurgeClass(bool bRecompilingOnLoad)
{
	Rureal::Internal::BumpAllRsHandleReflectionEpochs();
	UnbindCustomReplication();
	CustomReplicationProperties.Reset();
	Super::PurgeClass(bRecompilingOnLoad);
	bDeferredCreation = false;
	NumReplicatedProperties = 0;
}

#if WITH_EDITOR
UObject* URsClass::FindArchetype(const UClass* ArchetypeClass, const FName ArchetypeName) const
{
	UObject* Archetype = Super::FindArchetype(ArchetypeClass, ArchetypeName);

	static const FName DefaultSceneRootName(TEXT("DefaultSceneRoot_GEN_VARIABLE"));
	if (ArchetypeName != DefaultSceneRootName || SimpleConstructionScript == nullptr)
	{
		return Archetype;
	}

	const USCS_Node* DefaultSceneRoot = SimpleConstructionScript->GetDefaultSceneRootNode();
	if (DefaultSceneRoot == nullptr
		|| Archetype != DefaultSceneRoot->ComponentTemplate
		|| Archetype == nullptr
		|| Archetype->GetOuter() != this)
	{
		return Archetype;
	}

	// ValidateSceneRootNodes 在真实根组件替换后仍会保留一个编辑器占位对象。
	// 该占位对象不存在于烘焙后的受管类中，因此绝不应将其序列化为子对象的原型。
	TArray<USCS_Node*> Nodes = SimpleConstructionScript->GetRootNodes();
	TSet<const USCS_Node*> Visited;
	for (int32 NodeIndex = 0; NodeIndex < Nodes.Num(); ++NodeIndex)
	{
		const USCS_Node* Node = Nodes[NodeIndex];
		if (Node == nullptr || Visited.Contains(Node))
		{
			continue;
		}
		Visited.Add(Node);

		if (Node->ComponentTemplate == Archetype)
		{
			return Archetype;
		}

		Nodes.Append(Node->GetChildNodes());
	}

	const UClass* ParentClass = GetSuperClass();
	return ParentClass != nullptr ? ParentClass->FindArchetype(ArchetypeClass, ArchetypeName) : nullptr;
}
#endif

void URsClass::ManagedRsConstructor(const FObjectInitializer& ObjectInitializer)
{
	UObject* Object = ObjectInitializer.GetObj();
	UClass* Class = ObjectInitializer.GetClass();

	// 1) 跳过脚本类以及复用该构造函数的类（蓝图骨架类与生成类）；
	// 2) 随后运行找到的第一个原生构造函数。
	const UClass* NativeClass = Class;
	while (NativeClass != nullptr)
	{
		const bool bIsScriptClass = Cast<URsClass>(NativeClass) != nullptr;
		const bool bUsesScriptConstructor = NativeClass->ClassConstructor == &URsClass::ManagedRsConstructor;
		if (!bIsScriptClass && !bUsesScriptConstructor)
		{
			break;
		}

		NativeClass = NativeClass->GetSuperClass();
	}

	if (NativeClass != nullptr && NativeClass->ClassConstructor != nullptr)
	{
		NativeClass->ClassConstructor(ObjectInitializer);
	}

#if WITH_EDITORONLY_DATA
	// 骨架类等临时类不会创建 Rust 部分。
	if (const UBlueprint* OwningBlueprint = Cast<UBlueprint>(Class->ClassGeneratedBy))
	{
		if (OwningBlueprint->GeneratedClass != Class)
		{
			return;
		}
	}
#endif

	// 类默认对象没有脚本部分。
	for (UClass* It = Class; It != nullptr; It = It->GetSuperClass())
	{
		if (const URsClass* ScriptClass = Cast<URsClass>(It))
		{
			if (ScriptClass->bDeferredCreation)
			{
				return;
			}
			break;
		}
	}

	if (FRurealRuntimeHost* Host = RsGetRuntimeHost())
	{
		Host->OnScriptInstanceCreated(Object);
	}
}
