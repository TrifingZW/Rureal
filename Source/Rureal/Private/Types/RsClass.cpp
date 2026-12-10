#include "Types/RsClass.h"

#include "Engine/Blueprint.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "UObject/CoreNet.h"
#include "UObject/UnrealType.h"

void URsClass::Link(FArchive& Ar, bool bRelinkExistingProperties)
{
	Super::Link(Ar, bRelinkExistingProperties);

	// UE initializes COND_Custom on the replicated UObject, not on its UClass.
	// Its default is active, so exclude these fields from replication entirely.
	for (FProperty* Property : TFieldRange<FProperty>(this, EFieldIteratorFlags::ExcludeSuper))
	{
		if (Property->HasAnyPropertyFlags(CPF_Net) && Property->GetBlueprintReplicationCondition() == COND_Custom)
		{
			Property->ClearPropertyFlags(CPF_Net | CPF_RepNotify);
			Property->RepNotifyFunc = NAME_None;
			UE_LOG(LogRureal, Warning, TEXT("Script class '%s': custom replication disabled for '%s' (no instance condition hook)."),
				*GetName(), *Property->GetName());
		}
	}
}

void URsClass::PostDuplicate(bool bDuplicateForPIE)
{
	Super::PostDuplicate(bDuplicateForPIE);
	bDeferredCreation = false;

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
