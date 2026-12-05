#include "Runtime/RsRuntimeHost.h"
#include "Runtime/RsObjectId.h"

#include <cstddef>

#include "Async/RurealAsyncActions.h"
#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Rureal.h"
#include "Types/RsBlueprint.h"
#include "Types/RsFunction.h"
#include "Types/RsScriptStruct.h"

#include "Components/ActorComponent.h"
#include "Containers/Utf8String.h"
#include "Components/SceneComponent.h"
#include "Engine/Blueprint.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "GameFramework/Actor.h"
#include "Subsystems/Subsystem.h"
#include "Subsystems/SubsystemCollection.h"
#include "UObject/Class.h"
#include "UObject/CoreNetTypes.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UObjectHash.h"
#include "UObject/UnrealType.h"

using Rureal::Internal::ApplyScriptMetadata;
using Rureal::Internal::ApplyScriptPropertyFlags;
using Rureal::Internal::ApplyScriptPropertyMetadata;
using Rureal::Internal::ApplyScriptTypeMetadata;
using Rureal::Internal::CreateScriptProperty;
using Rureal::Internal::CreateScriptPropertyFromType;
using Rureal::Internal::GetScriptPackage;
using Rureal::Internal::NotifyScriptTypeRegistered;

namespace
{
	/** 脚本类名称遵循 UE 的对象家族前缀约定。 */
	bool HasValidScriptClassPrefix(const FString& Name)
	{
		return Name.Len() > 1 && (Name[0] == TEXT('A') || Name[0] == TEXT('U'));
	}

	/** 释放构建到一半的脚本类，避免注册失败时留下孤儿对象。 */
	void DiscardFailedScriptClass(
		URsClass* NewClass,
		UBlueprint* OwningBlueprint,
		FRsCompiledScriptClass* Compiled,
		bool bReuseExistingClass)
	{
		if (NewClass != nullptr)
		{
			for (TFieldIterator<URsFunction> It(NewClass, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				It->RustBinding = nullptr;
			}
		}

		if (Compiled != nullptr)
		{
			for (FRsRustFunctionBinding* Binding : Compiled->FunctionBindings)
			{
				delete Binding;
			}
			delete Compiled;
		}

		if (NewClass == nullptr || bReuseExistingClass)
		{
			return;
		}

#if WITH_EDITORONLY_DATA
		if (OwningBlueprint != nullptr)
		{
			NewClass->ClassGeneratedBy = nullptr;
			OwningBlueprint->MarkAsGarbage();
		}
#endif

		NewClass->MarkAsGarbage();
	}

	/** 脚本类从父类继承的类标志。 */
	constexpr EClassFlags ScriptInheritedClassFlags =
		CLASS_DefaultConfig | CLASS_Config | CLASS_Transient | CLASS_Optional
		| CLASS_NotPlaceable | CLASS_PerObjectConfig | CLASS_EditInlineNew
		| CLASS_CollapseCategories | CLASS_Const | CLASS_DefaultToInstanced
		| CLASS_Hidden | CLASS_HideDropDown | CLASS_GlobalUserConfig
		| CLASS_MinimalAPI | CLASS_RequiredAPI | CLASS_Deprecated;

	/** 将描述符中的位掩码转换为引擎类标志。 */
	EClassFlags ToScriptClassFlags(uint32 Flags)
	{
		EClassFlags Result = CLASS_None;
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Abstract)) != 0) { Result |= CLASS_Abstract; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::DefaultConfig)) != 0) { Result |= CLASS_DefaultConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Config)) != 0) { Result |= CLASS_Config; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Transient)) != 0) { Result |= CLASS_Transient; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Optional)) != 0) { Result |= CLASS_Optional; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::NotPlaceable)) != 0) { Result |= CLASS_NotPlaceable; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::PerObjectConfig)) != 0) { Result |= CLASS_PerObjectConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::EditInlineNew)) != 0) { Result |= CLASS_EditInlineNew; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::CollapseCategories)) != 0) { Result |= CLASS_CollapseCategories; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Const)) != 0) { Result |= CLASS_Const; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::DefaultToInstanced)) != 0) { Result |= CLASS_DefaultToInstanced; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Hidden)) != 0) { Result |= CLASS_Hidden; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::HideDropDown)) != 0) { Result |= CLASS_HideDropDown; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::GlobalUserConfig)) != 0) { Result |= CLASS_GlobalUserConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Deprecated)) != 0) { Result |= CLASS_Deprecated; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::MinimalAPI)) != 0) { Result |= CLASS_MinimalAPI; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::RequiredAPI)) != 0) { Result |= CLASS_RequiredAPI; }

		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::ConfigDoNotCheckDefaults)) != 0) { Result |= CLASS_ConfigDoNotCheckDefaults; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::ProjectUserConfig)) != 0) { Result |= CLASS_ProjectUserConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::NeedsDeferredDependencyLoading)) != 0) { Result |= CLASS_NeedsDeferredDependencyLoading; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::MatchedSerializers)) != 0) { Result |= CLASS_MatchedSerializers; }
		return Result;
	}

	/** 将描述符中的生命周期条件名称转换为引擎枚举。 */
	TOptional<ELifetimeCondition> ParseLifetimeCondition(const ANSICHAR* Name)
	{
		if (Name == nullptr)
		{
			return {};
		}

		FString Value(UTF8_TO_TCHAR(Name));
		Value.RemoveFromStart(TEXT("COND_"));

		static const TMap<FString, ELifetimeCondition> Conditions = {
			{ TEXT("None"), COND_None },
			{ TEXT("InitialOnly"), COND_InitialOnly },
			{ TEXT("OwnerOnly"), COND_OwnerOnly },
			{ TEXT("SkipOwner"), COND_SkipOwner },
			{ TEXT("SimulatedOnly"), COND_SimulatedOnly },
			{ TEXT("AutonomousOnly"), COND_AutonomousOnly },
			{ TEXT("SimulatedOrPhysics"), COND_SimulatedOrPhysics },
			{ TEXT("InitialOrOwner"), COND_InitialOrOwner },
			{ TEXT("Custom"), COND_Custom },
			{ TEXT("ReplayOrOwner"), COND_ReplayOrOwner },
			{ TEXT("ReplayOnly"), COND_ReplayOnly },
			{ TEXT("SimulatedOnlyNoReplay"), COND_SimulatedOnlyNoReplay },
			{ TEXT("SimulatedOrPhysicsNoReplay"), COND_SimulatedOrPhysicsNoReplay },
			{ TEXT("SkipReplay"), COND_SkipReplay },
			{ TEXT("Dynamic"), COND_Dynamic },
			{ TEXT("Never"), COND_Never },
		};

		if (const ELifetimeCondition* Found = Conditions.Find(Value))
		{
			return *Found;
		}

		return {};
	}

	/** 根据父类与脚本 Tick 函数决定默认 Tick 设置。 */
	void SetupRustTickSettings(
		UObject* DefaultObject,
		UClass* Class,
		const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
	{
		if (DefaultObject == nullptr || Class == nullptr || Class->GetSuperClass() == nullptr)
		{
			return;
		}

		FTickFunction* TickFunction = nullptr;
		FTickFunction* ParentTickFunction = nullptr;
		if (AActor* Actor = Cast<AActor>(DefaultObject))
		{
			TickFunction = &Actor->PrimaryActorTick;
			ParentTickFunction = &Class->GetSuperClass()->GetDefaultObject<AActor>()->PrimaryActorTick;
		}
		else if (UActorComponent* Component = Cast<UActorComponent>(DefaultObject))
		{
			TickFunction = &Component->PrimaryComponentTick;
			ParentTickFunction = &Class->GetSuperClass()->GetDefaultObject<UActorComponent>()->PrimaryComponentTick;
		}

		if (TickFunction == nullptr || ParentTickFunction == nullptr)
		{
			return;
		}

		TickFunction->bCanEverTick = ParentTickFunction->bCanEverTick;
		TickFunction->bStartWithTickEnabled = ParentTickFunction->bStartWithTickEnabled;
		if (TickFunction->bCanEverTick && TickFunction->bStartWithTickEnabled)
		{
			return;
		}

		bool bHasScriptTick = false;
		if (Descriptor != nullptr && Descriptor->Functions != nullptr)
		{
			const uint32 TickFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Tick);
			for (int32 Index = 0; Index < Descriptor->FunctionCount; ++Index)
			{
				if ((Descriptor->Functions[Index].Flags & TickFlag) != 0)
				{
					bHasScriptTick = true;
					break;
				}
			}
		}

		TickFunction->bCanEverTick = bHasScriptTick;
		TickFunction->bStartWithTickEnabled = bHasScriptTick;
	}

	/** 为从原生父类继承而来的组件名称添加蓝图组件重写项。 */
	void PopulateComponentOverrides(
		UClass* BaseClass,
		UBlueprint* OwningBlueprint,
		const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
	{
#if WITH_EDITORONLY_DATA
		if (OwningBlueprint == nullptr || Descriptor == nullptr)
		{
			return;
		}

		OwningBlueprint->ComponentClassOverrides.Reset();
		if (Descriptor->ComponentCount <= 0 || Descriptor->Components == nullptr || BaseClass == nullptr)
		{
			return;
		}

		AActor* OwnerDefaultObject = Cast<AActor>(BaseClass->GetDefaultObject(false));
		if (OwnerDefaultObject == nullptr)
		{
			return;
		}

		for (int32 Index = 0; Index < Descriptor->ComponentCount; ++Index)
		{
			const Rureal::Interop::FRsScriptComponentDescriptor& Component = Descriptor->Components[Index];
			if (Component.Name == nullptr || Component.ClassPath == nullptr)
			{
				continue;
			}

			FObjectProperty* Property = FindFProperty<FObjectProperty>(BaseClass, FName(UTF8_TO_TCHAR(Component.Name)));
			if (Property == nullptr)
			{
				continue;
			}

			UClass* ComponentClass = Rureal::Internal::ResolveClassPath(Component.ClassPath);
			if (ComponentClass == nullptr)
			{
				continue;
			}

			UObject* ComponentObject = Property->GetObjectPropertyValue_InContainer(OwnerDefaultObject);
			if (ComponentObject == nullptr)
			{
				continue;
			}

			FBPComponentClassOverride& Override = OwningBlueprint->ComponentClassOverrides.AddDefaulted_GetRef();
			Override.ComponentName = ComponentObject->GetFName();
			Override.ComponentClass = ComponentClass;
		}
#else
		(void)BaseClass;
		(void)OwningBlueprint;
		(void)Descriptor;
#endif
	}
}

bool FRurealRuntimeHost::RegisterScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
{
	if (Descriptor == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: null descriptor."));
		return false;
	}

	if (bEngineReady)
	{
		return CompileScriptClass(Descriptor);
	}

	PendingScriptClasses.Add(Descriptor);
	UE_LOG(LogRureal, Log, TEXT("Script class queued until engine init: %s"),
		Descriptor->ClassName != nullptr ? UTF8_TO_TCHAR(Descriptor->ClassName) : TEXT("<null>"));
	return true;
}

void FRurealRuntimeHost::HandlePostEngineInit()
{
	bEngineReady = true;
	ProcessPendingScriptClasses();
}

void FRurealRuntimeHost::ProcessPendingScriptClasses()
{
	TArray<const Rureal::Interop::FRsScriptClassDescriptor*> Pending = MoveTemp(PendingScriptClasses);
	PendingScriptClasses.Reset();

	while (!Pending.IsEmpty())
	{
		TArray<const Rureal::Interop::FRsScriptClassDescriptor*> Remaining;
		bool bProgress = false;

		for (const Rureal::Interop::FRsScriptClassDescriptor* Descriptor : Pending)
		{
			if (CompileScriptClass(Descriptor))
			{
				bProgress = true;
			}
			else
			{
				Remaining.Add(Descriptor);
			}
		}

		if (!bProgress)
		{
			UE_LOG(LogRureal, Error, TEXT("Failed to register %d script class(es) after dependency resolution."), Remaining.Num());
			break;
		}

		Pending = MoveTemp(Remaining);
	}
}

bool FRurealRuntimeHost::CompileScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
{
	constexpr int32 BaseDescriptorSize = static_cast<int32>(offsetof(Rureal::Interop::FRsScriptClassDescriptor, ModuleName));
	if (Descriptor == nullptr
		|| Descriptor->AbiVersion < Rureal::Interop::MinScriptAbiVersion
		|| Descriptor->AbiVersion > Rureal::Interop::ScriptAbiVersion
		|| Descriptor->Size < BaseDescriptorSize)
	{
		UE_LOG(LogRureal, Error,
			TEXT("Script class rejected: descriptor ABI/size mismatch (abi %d, size %d; supported %d-%d, base %d)."),
			Descriptor != nullptr ? Descriptor->AbiVersion : -1,
			Descriptor != nullptr ? Descriptor->Size : -1,
			Rureal::Interop::MinScriptAbiVersion,
			Rureal::Interop::ScriptAbiVersion,
			BaseDescriptorSize);
		return false;
	}

	const bool bHasModuleInfo = Descriptor->AbiVersion >= Rureal::Interop::ModuleInfoAbiVersion
		&& Descriptor->Size >= static_cast<int32>(sizeof(Rureal::Interop::FRsScriptClassDescriptor));

	const FString ClassName = Descriptor->ClassName != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->ClassName)) : FString();
	const FString BasePath = Descriptor->BaseClassPath != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->BaseClassPath)) : FString();
	if (ClassName.IsEmpty() || BasePath.IsEmpty())
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: empty name or base path."));
		return false;
	}

	Rureal::Script::ResetScriptPropertyCache();

	if (!HasValidScriptClassPrefix(ClassName))
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: '%s' must start with 'A' or 'U'."), *ClassName);
		return false;
	}

	if (FindScriptClass(FName(*ClassName)) != nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: duplicate registration for '%s'."), *ClassName);
		return false;
	}

	UClass* BaseClass = Rureal::Internal::ResolveClassPath(Descriptor->BaseClassPath);
	if (BaseClass == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script class '%s': base class not found: %s"), *ClassName, *BasePath);
		return false;
	}

	// 运行时脚本类型位于稳定的编译期内置包中。这使已保存的蓝图子类在编辑器
	// 重启后仍可解析，同时不会创建 Content Browser 能够保存的资产。
	UPackage* ScriptPackage = GetScriptPackage();

	const FName ClassFName(*ClassName);
	const FName ClassObjectFName(*FString::Printf(TEXT("%s_C"), *ClassName));
	URsClass* ExistingClass = FindObject<URsClass>(ScriptPackage, *ClassObjectFName.ToString());
	URsClass* NewClass = NewObject<URsClass>(ScriptPackage, URsClass::StaticClass(), ClassObjectFName, RF_Public);
	const bool bRebuildingExistingClass = ExistingClass != nullptr && ExistingClass == NewClass;
	if (bRebuildingExistingClass)
	{
		// NewObject 会复用同一地址上的对象；重建属性、函数与 CDO 之前，
		// 先清理被恢复的类状态。
		NewClass->PurgeClass(true);
		NewClass->MarkDirty(ERsClassDirtyFlags::Structural | ERsClassDirtyFlags::Constructor);
	}
	NewClass->SetScriptClassName(ClassFName);
	NewClass->SetSuperStruct(BaseClass);
	NewClass->ClassFlags = BaseClass->ClassFlags & ScriptInheritedClassFlags;
	NewClass->ClassFlags &= ~(CLASS_Abstract | CLASS_Deprecated);
	NewClass->ClassFlags |= ToScriptClassFlags(Descriptor->ClassFlags);
	NewClass->ClassCastFlags = BaseClass->ClassCastFlags;
	NewClass->ClassWithin = BaseClass->ClassWithin;
	NewClass->ClassConfigName = BaseClass->ClassConfigName;
	if (Descriptor->ConfigName != nullptr)
	{
		NewClass->ClassConfigName = FName(UTF8_TO_TCHAR(Descriptor->ConfigName));
	}

	UBlueprint* OwningBlueprint = nullptr;
#if WITH_EDITORONLY_DATA
	OwningBlueprint = NewObject<URsBlueprint>(ScriptPackage, ClassFName, RF_Public | RF_LoadCompleted);
	OwningBlueprint->GeneratedClass = NewClass;
	OwningBlueprint->SkeletonGeneratedClass = GIsEditor ? nullptr : NewClass;
	OwningBlueprint->ParentClass = BaseClass;
	OwningBlueprint->BlueprintType = BPTYPE_Normal;
	OwningBlueprint->Status = BS_UpToDate;
	OwningBlueprint->bLegacyNeedToPurgeSkelRefs = false;
	OwningBlueprint->bIsRegeneratingOnLoad = false;
	OwningBlueprint->bRecompileOnLoad = false;
	OwningBlueprint->SimpleConstructionScript = nullptr;
	OwningBlueprint->ComponentClassOverrides.Reset();
	OwningBlueprint->BlueprintDisplayName = ClassName;
	NewClass->ClassGeneratedBy = OwningBlueprint;
#endif

	const FString MemberCategory = FString::Printf(TEXT("Rureal|%s"), *ClassName);
	ApplyScriptTypeMetadata(
		NewClass,
		ClassName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust script class '%s'."), *ClassName),
		true);
	ApplyScriptMetadata(NewClass, Descriptor->Metadata, Descriptor->MetadataCount);
#if WITH_EDITORONLY_DATA
	if (BaseClass->IsChildOf(URurealAsyncActionBase::StaticClass())
		|| BaseClass->IsChildOf(URurealCancellableAsyncAction::StaticClass()))
	{
		NewClass->SetMetaData(TEXT("HasDedicatedAsyncNode"), TEXT("true"));
	}
#endif

	FRsCompiledScriptClass* Compiled = new FRsCompiledScriptClass();
	Compiled->Class = NewClass;
	Compiled->Descriptor = Descriptor;
	if (bHasModuleInfo)
	{
		Compiled->ModuleName = Descriptor->ModuleName != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->ModuleName)) : FString();
		Compiled->ModuleVersion = Descriptor->ModuleVersion != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->ModuleVersion)) : FString();
		Compiled->FeatureFlags = Descriptor->FeatureFlags;
	}

	// 此后的任何失败都必须释放构建了一半的类及其持有的绑定；
	// 这样重试时能从干净的包状态开始。
	auto Fail = [&](const TCHAR* Reason) -> bool
	{
		UE_LOG(LogRureal, Error, TEXT("Script class '%s': %s"), *ClassName, Reason);
		DiscardFailedScriptClass(NewClass, OwningBlueprint, Compiled, bRebuildingExistingClass);
		return false;
	};

	const int32 FunctionCount = Descriptor->FunctionCount > 0 ? Descriptor->FunctionCount : 0;
	if (FunctionCount > 0 && Descriptor->Functions == nullptr)
	{
		return Fail(TEXT("function table is null."));
	}

	const uint32 TickFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Tick);
	const uint32 EventFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Event);
	const uint32 PureFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintPure);
	const uint32 ServerFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Server);
	const uint32 ClientFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Client);
	const uint32 MulticastFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::NetMulticast);
	const uint32 ReliableFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Reliable);
	const uint32 OutFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
	const uint32 ReturnFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
	const uint32 ReferenceFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);
	const uint32 ConstFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Const);
	const uint32 InternalFunctionFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintInternalUseOnly);
	const uint32 ExecFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Exec);
	const uint32 AuthorityOnlyFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintAuthorityOnly);
	const uint32 CosmeticFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintCosmetic);
	const uint32 CallInEditorFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::CallInEditor);
	const uint32 WithValidationFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::WithValidation);
	const uint32 StaticFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Static);

	for (int32 Index = 0; Index < FunctionCount; ++Index)
	{
		const Rureal::Interop::FRsScriptFunctionDescriptor& FunctionDescriptor = Descriptor->Functions[Index];
		const FString FunctionName = FunctionDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(FunctionDescriptor.Name)) : FString();
		const int32 DescriptorParamCount = FunctionDescriptor.ParamCount > 0 ? FunctionDescriptor.ParamCount : 0;
		if (FunctionName.IsEmpty() || FunctionDescriptor.Invoke == nullptr)
		{
			continue;
		}
		if ((FunctionDescriptor.Flags & WithValidationFlag) != 0
			&& (FunctionDescriptor.Validate == nullptr || (FunctionDescriptor.Flags & (ServerFlag | ClientFlag | MulticastFlag)) == 0))
		{
			UE_LOG(LogRureal, Error, TEXT("Script class '%s': function '%s' declared WithValidation without a validation hook or RPC mode."), *ClassName, *FunctionName);
			continue;
		}
		if (DescriptorParamCount > 0 && FunctionDescriptor.Params == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Script class '%s': function '%s' has a null parameter table."), *ClassName, *FunctionName);
			continue;
		}

		URsFunction* NewFunction = NewObject<URsFunction>(NewClass, URsFunction::StaticClass(), FName(*FunctionName), RF_Public | RF_Transient);
		ApplyScriptTypeMetadata(
			NewFunction,
			FString(),
			MemberCategory,
			FString::Printf(TEXT("Rust function '%s' on '%s'."), *FunctionName, *ClassName),
			false);
		ApplyScriptMetadata(NewFunction, FunctionDescriptor.Metadata, FunctionDescriptor.MetadataCount);
#if WITH_EDITORONLY_DATA
		if ((FunctionDescriptor.Flags & InternalFunctionFlag) != 0)
		{
			NewFunction->SetMetaData(TEXT("BlueprintInternalUseOnly"), TEXT("true"));
		}
#endif

		const bool bIsEvent = (FunctionDescriptor.Flags & (EventFlag | TickFlag)) != 0;
		const bool bIsPure = (FunctionDescriptor.Flags & PureFlag) != 0;

		UFunction* ParentFunction = bIsEvent ? BaseClass->FindFunctionByName(FName(*FunctionName)) : nullptr;
		if (ParentFunction != nullptr)
		{
			constexpr EFunctionFlags InheritFlags = FUNC_FuncInherit | FUNC_Public | FUNC_Protected | FUNC_Private | FUNC_BlueprintPure | FUNC_BlueprintEvent | FUNC_Event | FUNC_HasOutParms;
			NewFunction->FunctionFlags = ParentFunction->FunctionFlags & InheritFlags;
			NewFunction->SetSuperStruct(ParentFunction);

			TArray<FProperty*> Parameters;
			for (TFieldIterator<FProperty> It(ParentFunction); It && It->PropertyFlags & CPF_Parm; ++It)
			{
				FProperty* Clone = CastField<FProperty>(FField::Duplicate(*It, NewFunction, It->GetFName()));
				if (Clone == nullptr)
				{
					continue;
				}

				Clone->PropertyFlags |= CPF_BlueprintVisible | CPF_BlueprintReadOnly;
				Clone->Next = nullptr;
				Parameters.Add(Clone);
			}

			// AddCppProperty 会在链表头部插入；因此反向添加以保持声明顺序。
			for (int32 ParameterIndex = Parameters.Num() - 1; ParameterIndex >= 0; --ParameterIndex)
			{
				NewFunction->AddCppProperty(Parameters[ParameterIndex]);
			}
		}
		else
		{
			NewFunction->FunctionFlags = FUNC_Public | FUNC_BlueprintCallable | FUNC_FuncInherit;

			TArray<FProperty*> Parameters;
			bool bHasOutParams = false;
			for (int32 ParamIndex = 0; ParamIndex < DescriptorParamCount; ++ParamIndex)
			{
				const Rureal::Interop::FRsScriptParamDescriptor& ParamDescriptor = FunctionDescriptor.Params[ParamIndex];
				const FString ParamName = ParamDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(ParamDescriptor.Name)) : FString();
				if (ParamName.IsEmpty())
				{
					continue;
				}

				FProperty* ParamProperty = ParamDescriptor.TypeTree != nullptr
					? CreateScriptPropertyFromType(NewFunction, FName(*ParamName), ParamDescriptor.TypeTree)
					: CreateScriptProperty(NewFunction, FName(*ParamName), ParamDescriptor.Kind, ParamDescriptor.TypePath);
				if (ParamProperty == nullptr)
				{
					UE_LOG(LogRureal, Error, TEXT("Script class '%s': function '%s' parameter '%s' has unsupported type %u."), *ClassName, *FunctionName, *ParamName, ParamDescriptor.Kind);
					continue;
				}

				ParamProperty->PropertyFlags |= CPF_Parm;
				if ((ParamDescriptor.Flags & ConstFlag) != 0)
				{
					ParamProperty->PropertyFlags |= CPF_ConstParm;
				}
				ApplyScriptMetadata(ParamProperty, ParamDescriptor.Metadata, ParamDescriptor.MetadataCount);
				if ((ParamDescriptor.Flags & ReturnFlag) != 0)
				{
					ParamProperty->PropertyFlags |= CPF_OutParm | CPF_ReturnParm;
					bHasOutParams = true;
				}
				else if ((ParamDescriptor.Flags & OutFlag) != 0)
				{
					ParamProperty->PropertyFlags |= CPF_OutParm;
					if ((ParamDescriptor.Flags & ReferenceFlag) != 0)
					{
						ParamProperty->PropertyFlags |= CPF_ReferenceParm;
					}
					bHasOutParams = true;
				}

				Parameters.Add(ParamProperty);
			}

			for (int32 ParameterIndex = Parameters.Num() - 1; ParameterIndex >= 0; --ParameterIndex)
			{
				NewFunction->AddCppProperty(Parameters[ParameterIndex]);
			}

			if (bHasOutParams)
			{
				NewFunction->FunctionFlags |= FUNC_HasOutParms;
			}
		}

		const uint32 ImplementableEventFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintImplementableEvent);
		const bool bImplementableEvent = (FunctionDescriptor.Flags & ImplementableEventFlag) != 0;
		if (!bImplementableEvent)
		{
			NewFunction->FunctionFlags |= FUNC_Native;
		}
		if ((FunctionDescriptor.Flags & StaticFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_Static;
		}
		if (bIsEvent)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintEvent;
			if (ParentFunction == nullptr)
			{
				NewFunction->FunctionFlags |= FUNC_Event;
			}
		}
		if (bIsPure)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintPure | FUNC_BlueprintCallable;
		}

		const uint32 RpcFlags = FunctionDescriptor.Flags & (ServerFlag | ClientFlag | MulticastFlag);
		if (RpcFlags != 0)
		{
			NewFunction->FunctionFlags |= FUNC_Net;
			if (RpcFlags & ServerFlag) { NewFunction->FunctionFlags |= FUNC_NetServer; }
			if (RpcFlags & ClientFlag) { NewFunction->FunctionFlags |= FUNC_NetClient; }
			if (RpcFlags & MulticastFlag) { NewFunction->FunctionFlags |= FUNC_NetMulticast; }
		}
		if ((FunctionDescriptor.Flags & ReliableFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_NetReliable;
		}
		if ((FunctionDescriptor.Flags & ExecFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_Exec;
		}
		if ((FunctionDescriptor.Flags & AuthorityOnlyFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintAuthorityOnly;
		}
		if ((FunctionDescriptor.Flags & CosmeticFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintCosmetic;
		}
		if ((FunctionDescriptor.Flags & CallInEditorFlag) != 0)
		{
			#if WITH_EDITORONLY_DATA
			NewFunction->SetMetaData(TEXT("CallInEditor"), TEXT("true"));
			#endif
		}
		if ((FunctionDescriptor.Flags & WithValidationFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_NetValidate;
		}

		NewFunction->RustBinding = new FRsRustFunctionBinding();
		NewFunction->RustBinding->FunctionName = FName(*FunctionName);
		NewFunction->RustBinding->Invoke = FunctionDescriptor.Invoke;
		NewFunction->RustBinding->Validate = FunctionDescriptor.Validate;
		Compiled->FunctionBindings.Add(NewFunction->RustBinding);

		NewFunction->Next = NewClass->Children;
		NewClass->Children = NewFunction;
		NewFunction->StaticLink(true);

		for (int32 ParamIndex = 0; ParamIndex < DescriptorParamCount; ++ParamIndex)
		{
			const Rureal::Interop::FRsScriptParamDescriptor& ParamDescriptor = FunctionDescriptor.Params[ParamIndex];
			if ((ParamDescriptor.Flags & ReturnFlag) != 0 || ParamDescriptor.Name == nullptr)
			{
				continue;
			}

			FProperty* ParamProperty = FindFProperty<FProperty>(NewFunction, FName(UTF8_TO_TCHAR(ParamDescriptor.Name)));
			NewFunction->RustBinding->ParamOffsets.Add(ParamProperty != nullptr ? ParamProperty->GetOffset_ForInternal() : -1);
		}

		if (!bImplementableEvent)
		{
			NewClass->AddNativeFunction(*NewFunction->GetName(), &URsFunction::InvokeRust);
		}
		NewFunction->Bind();
		NewClass->AddFunctionToFunctionMap(NewFunction, NewFunction->GetFName());
	}

	const int32 PropertyCount = Descriptor->PropertyCount > 0 ? Descriptor->PropertyCount : 0;
	if (PropertyCount > 0 && Descriptor->Properties == nullptr)
	{
		return Fail(TEXT("property table is null."));
	}

	TArray<FProperty*> Properties;
	TArray<FProperty*> CustomReplicationProperties;
	for (int32 Index = 0; Index < PropertyCount; ++Index)
	{
		const Rureal::Interop::FRsScriptPropertyDescriptor& PropertyDescriptor = Descriptor->Properties[Index];
		const FString PropertyName = PropertyDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(PropertyDescriptor.Name)) : FString();
		if (PropertyName.IsEmpty())
		{
			continue;
		}

		FProperty* NewProperty = PropertyDescriptor.TypeTree != nullptr
			? CreateScriptPropertyFromType(NewClass, FName(*PropertyName), PropertyDescriptor.TypeTree)
			: CreateScriptProperty(
				NewClass,
				FName(*PropertyName),
				PropertyDescriptor.Kind,
				PropertyDescriptor.TypePath,
				PropertyDescriptor.InnerKind,
				PropertyDescriptor.InnerTypePath,
				PropertyDescriptor.KeyKind,
				PropertyDescriptor.KeyTypePath,
				PropertyDescriptor.ValueKind,
				PropertyDescriptor.ValueTypePath);
		if (NewProperty == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Script class '%s': property '%s' has unsupported type %u."), *ClassName, *PropertyName, PropertyDescriptor.Kind);
			continue;
		}

		ApplyScriptPropertyFlags(NewProperty, PropertyDescriptor.Flags);

		if (PropertyDescriptor.RepNotify != nullptr)
		{
			NewProperty->PropertyFlags |= CPF_RepNotify;
			NewProperty->RepNotifyFunc = FName(UTF8_TO_TCHAR(PropertyDescriptor.RepNotify));
		}
		if (const TOptional<ELifetimeCondition> Condition = ParseLifetimeCondition(PropertyDescriptor.LifetimeCondition))
		{
			NewProperty->SetBlueprintReplicationCondition(*Condition);
			if (*Condition == COND_Custom)
			{
				CustomReplicationProperties.Add(NewProperty);
			}
		}

		ApplyScriptPropertyMetadata(
			NewProperty,
			MemberCategory,
			FString::Printf(TEXT("Rust property '%s' on '%s'."), *PropertyName, *ClassName));
		ApplyScriptMetadata(
			NewProperty,
			PropertyDescriptor.Metadata,
			PropertyDescriptor.MetadataCount);
#if WITH_EDITORONLY_DATA
		if ((PropertyDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::FieldNotify)) != 0)
		{
			NewProperty->SetMetaData(TEXT("FieldNotify"), TEXT(""));
		}
		if ((PropertyDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::BlueprintInternalUseOnly)) != 0)
		{
			NewProperty->SetMetaData(TEXT("BlueprintInternalUseOnly"), TEXT("true"));
		}
		if (PropertyDescriptor.Getter != nullptr)
		{
			NewProperty->SetMetaData(TEXT("BlueprintGetter"), UTF8_TO_TCHAR(PropertyDescriptor.Getter));
		}
		if (PropertyDescriptor.Setter != nullptr)
		{
			NewProperty->SetMetaData(TEXT("BlueprintSetter"), UTF8_TO_TCHAR(PropertyDescriptor.Setter));
		}
#endif

		NewProperty->Next = nullptr;
		Properties.Add(NewProperty);
	}

	// AddCppProperty 会在链表头部插入；因此反向添加以保持声明顺序。
	for (int32 PropertyIndex = Properties.Num() - 1; PropertyIndex >= 0; --PropertyIndex)
	{
		NewClass->AddCppProperty(Properties[PropertyIndex]);
	}

	const int32 ComponentCount = Descriptor->ComponentCount > 0 ? Descriptor->ComponentCount : 0;
	if (ComponentCount > 0 && Descriptor->Components == nullptr)
	{
		return Fail(TEXT("component table is null."));
	}

	if (ComponentCount > 0 && BaseClass->IsChildOf(AActor::StaticClass()))
	{
		USimpleConstructionScript* ConstructionScript = NewObject<USimpleConstructionScript>(NewClass);
		TArray<USCS_Node*> Nodes;
		USCS_Node* ExplicitRoot = nullptr;

		for (int32 Index = 0; Index < ComponentCount; ++Index)
		{
			const Rureal::Interop::FRsScriptComponentDescriptor& ComponentDescriptor = Descriptor->Components[Index];
			const FString ComponentName = ComponentDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(ComponentDescriptor.Name)) : FString();
			const FString ComponentPath = ComponentDescriptor.ClassPath != nullptr ? FString(UTF8_TO_TCHAR(ComponentDescriptor.ClassPath)) : FString();
			if (ComponentName.IsEmpty() || ComponentPath.IsEmpty())
			{
				continue;
			}
			if ((ComponentDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptComponentFlags::Override)) != 0)
			{
				// 重写项只修改基类组件类，不创建新的构造脚本节点。
				continue;
			}

			UClass* ComponentClass = Rureal::Internal::ResolveClassPath(ComponentDescriptor.ClassPath);
			if (ComponentClass == nullptr || !ComponentClass->IsChildOf(UActorComponent::StaticClass()))
			{
				UE_LOG(LogRureal, Error, TEXT("Script class '%s': invalid component class '%s'."), *ClassName, *ComponentPath);
				continue;
			}

			USCS_Node* Node = NewObject<USCS_Node>(ConstructionScript, NAME_None, RF_Transient);
			Node->SetVariableName(FName(*ComponentName), false);
			Node->VariableGuid = FGuid::NewGuid();
			Node->ComponentClass = ComponentClass;

			if (ComponentDescriptor.AttachmentComponent != nullptr)
			{
				const FName ParentName(UTF8_TO_TCHAR(ComponentDescriptor.AttachmentComponent));
				Node->ParentComponentOrVariableName = ParentName;

				const bool bScriptParent = [&Descriptor, &ParentName]()
				{
					for (int32 CandidateIndex = 0; CandidateIndex < Descriptor->ComponentCount; ++CandidateIndex)
					{
						const Rureal::Interop::FRsScriptComponentDescriptor& Candidate = Descriptor->Components[CandidateIndex];
						if (Candidate.Name != nullptr && FName(UTF8_TO_TCHAR(Candidate.Name)) == ParentName)
						{
							return true;
						}
					}
					return false;
				}();
				Node->bIsParentComponentNative = !bScriptParent;
				bool bResolvedParent = bScriptParent;
				if (!bScriptParent)
				{
					for (UClass* OwnerClass = BaseClass; OwnerClass != nullptr; OwnerClass = OwnerClass->GetSuperClass())
					{
						if (FindFProperty<FProperty>(OwnerClass, ParentName) != nullptr)
						{
							Node->ParentComponentOwnerClassName = OwnerClass->GetFName();
							bResolvedParent = true;
							break;
						}
					}
				}

				if (!bResolvedParent)
				{
					UE_LOG(LogRureal, Warning,
						TEXT("Script class '%s': component '%s' attaches to unknown component '%s'."),
						*ClassName, *ComponentName, *ParentName.ToString());
				}
			}

			if (ComponentDescriptor.AttachmentSocket != nullptr)
			{
				Node->AttachToName = FName(UTF8_TO_TCHAR(ComponentDescriptor.AttachmentSocket));
			}

			const FName TemplateName(*FString::Printf(TEXT("%s_GEN_VARIABLE"), *ComponentName));
			Node->ComponentTemplate = NewObject<UActorComponent>(NewClass, ComponentClass, TemplateName, RF_Transient);
			Nodes.Add(Node);

			for (int32 PropertyIndex = 0; PropertyIndex < PropertyCount; ++PropertyIndex)
			{
				const Rureal::Interop::FRsScriptPropertyDescriptor& PropertyDescriptor = Descriptor->Properties[PropertyIndex];
				const FString PropertyName = PropertyDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(PropertyDescriptor.Name)) : FString();
				if (PropertyName == ComponentName
					&& (PropertyDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::RootComponent)) != 0)
				{
					ExplicitRoot = Node;
					break;
				}
			}
		}

		USCS_Node* RootNode = ExplicitRoot;
		if (RootNode == nullptr)
		{
			for (USCS_Node* Node : Nodes)
			{
				if (Node->ComponentClass != nullptr && Node->ComponentClass->IsChildOf(USceneComponent::StaticClass()))
				{
					RootNode = Node;
					break;
				}
			}
		}

		for (USCS_Node* Node : Nodes)
		{
			if (Node == RootNode)
			{
				Node->ParentComponentOrVariableName = NAME_None;
				Node->ParentComponentOwnerClassName = NAME_None;
				Node->bIsParentComponentNative = false;
				Node->AttachToName = NAME_None;
			}
			else if (Node->ParentComponentOrVariableName.IsNone()
				&& RootNode != nullptr
				&& Node->ComponentClass != nullptr
				&& Node->ComponentClass->IsChildOf(USceneComponent::StaticClass()))
			{
				Node->ParentComponentOrVariableName = RootNode->GetVariableName();
				Node->bIsParentComponentNative = false;
			}
			ConstructionScript->AddNode(Node);
		}

		ConstructionScript->FixupRootNodeParentReferences();
		ConstructionScript->ValidateSceneRootNodes();
		NewClass->SimpleConstructionScript = ConstructionScript;

#if WITH_EDITORONLY_DATA
		// 所属蓝图驱动子对象编辑器与组件重写项。
		if (OwningBlueprint != nullptr)
		{
			OwningBlueprint->SimpleConstructionScript = ConstructionScript;
		}
#endif
	}

	PopulateComponentOverrides(BaseClass, OwningBlueprint, Descriptor);

	const int32 InterfaceCount = Descriptor->InterfaceCount > 0 ? Descriptor->InterfaceCount : 0;
	if (InterfaceCount > 0 && Descriptor->Interfaces != nullptr)
	{
		for (int32 Index = 0; Index < InterfaceCount; ++Index)
		{
			const ANSICHAR* InterfaceNameUtf8 = Descriptor->Interfaces[Index];
			if (InterfaceNameUtf8 == nullptr)
			{
				continue;
			}

			const FName InterfaceName(UTF8_TO_TCHAR(InterfaceNameUtf8));
			UClass* InterfaceClass = FindScriptInterface(InterfaceName);
			const bool bScriptInterface = InterfaceClass != nullptr;
			if (InterfaceClass == nullptr)
			{
				// 原生 UInterface 以短名或对象路径注册；仅接受标记为 Interface 的类。
				const FString InterfacePath(UTF8_TO_TCHAR(InterfaceNameUtf8));
				InterfaceClass = FindObject<UClass>(nullptr, *InterfacePath);
				if (InterfaceClass == nullptr)
				{
					InterfaceClass = FindFirstObject<UClass>(*InterfacePath, EFindFirstObjectOptions::NativeFirst);
				}
				if (InterfaceClass != nullptr && !InterfaceClass->HasAnyClassFlags(CLASS_Interface))
				{
					InterfaceClass = nullptr;
				}
			}

			if (InterfaceClass == nullptr)
			{
				UE_LOG(LogRureal, Warning, TEXT("Script class '%s': interface '%s' is not registered."), *ClassName, *InterfaceName.ToString());
				continue;
			}

			FImplementedInterface ImplementedInterface;
			ImplementedInterface.Class = InterfaceClass;
			ImplementedInterface.bImplementedByK2 = bScriptInterface;
			ImplementedInterface.PointerOffset = 0;
			NewClass->Interfaces.Add(ImplementedInterface);
		}
	}

	NewClass->ClassConstructor = &URsClass::ManagedRsConstructor;
	NewClass->Bind();
	NewClass->StaticLink(true);
	NewClass->AssembleReferenceTokenStream();

	NewClass->bDeferredCreation = true;
	UObject* ClassDefaultObject = NewClass->GetDefaultObject(true);
	NewClass->bDeferredCreation = false;

	for (int32 Index = 0; Index < PropertyCount; ++Index)
	{
		const Rureal::Interop::FRsScriptPropertyDescriptor& PropertyDescriptor = Descriptor->Properties[Index];
		const FString PropertyName = PropertyDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(PropertyDescriptor.Name)) : FString();
		FProperty* Property = PropertyName.IsEmpty() ? nullptr : FindFProperty<FProperty>(NewClass, FName(*PropertyName));
		if (Property == nullptr)
		{
			continue;
		}

		if (FIntProperty* IntProperty = CastField<FIntProperty>(Property))
		{
			IntProperty->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<int32>(PropertyDescriptor.DefaultValue));
		}
		else if (FInt64Property* Int64Property = CastField<FInt64Property>(Property))
		{
			Int64Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<int64>(PropertyDescriptor.DefaultValue));
		}
		else if (FUInt64Property* UInt64Property = CastField<FUInt64Property>(Property))
		{
			UInt64Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<uint64>(PropertyDescriptor.DefaultValue));
		}
		else if (FInt16Property* Int16Property = CastField<FInt16Property>(Property))
		{
			Int16Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<int16>(PropertyDescriptor.DefaultValue));
		}
		else if (FUInt16Property* UInt16Property = CastField<FUInt16Property>(Property))
		{
			UInt16Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<uint16>(PropertyDescriptor.DefaultValue));
		}
		else if (FInt8Property* Int8Property = CastField<FInt8Property>(Property))
		{
			Int8Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<int8>(PropertyDescriptor.DefaultValue));
		}
		else if (FFloatProperty* FloatProperty = CastField<FFloatProperty>(Property))
		{
			FloatProperty->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<float>(PropertyDescriptor.DefaultValue));
		}
		else if (FDoubleProperty* DoubleProperty = CastField<FDoubleProperty>(Property))
		{
			DoubleProperty->SetPropertyValue_InContainer(ClassDefaultObject, PropertyDescriptor.DefaultValue);
		}
		else if (FBoolProperty* BoolProperty = CastField<FBoolProperty>(Property))
		{
			BoolProperty->SetPropertyValue_InContainer(ClassDefaultObject, PropertyDescriptor.DefaultValue != 0.0);
		}
		else if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
		{
			ByteProperty->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<uint8>(PropertyDescriptor.DefaultValue));
		}
		else if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
		{
			if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
			{
				Underlying->SetIntPropertyValue(EnumProperty->ContainerPtrToValuePtr<uint8>(ClassDefaultObject), static_cast<int64>(PropertyDescriptor.DefaultValue));
			}
		}
		else if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				StringProperty->SetPropertyValue_InContainer(ClassDefaultObject, FString(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString)));
			}
		}
		else if (FNameProperty* NameProperty = CastField<FNameProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				NameProperty->SetPropertyValue_InContainer(ClassDefaultObject, FName(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString)));
			}
		}
		else if (FTextProperty* TextProperty = CastField<FTextProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				TextProperty->SetPropertyValue_InContainer(ClassDefaultObject, FText::FromString(FString(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString))));
			}
		}
		else if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				Utf8Property->SetPropertyValue_InContainer(
					ClassDefaultObject,
					FUtf8String(reinterpret_cast<const UTF8CHAR*>(PropertyDescriptor.DefaultString)));
			}
		}
		else if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				SoftProperty->SetPropertyValue_InContainer(ClassDefaultObject, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString)))));
			}
		}
		else if (FStructProperty* StructProperty = CastField<FStructProperty>(Property))
		{
			if (URsScriptStruct* RsStruct = Cast<URsScriptStruct>(StructProperty->Struct))
			{
				RsStruct->ApplyDefaults(StructProperty->ContainerPtrToValuePtr<void>(ClassDefaultObject), 1);
			}
		}
	}

	if (AActor* ActorDefaultObject = Cast<AActor>(ClassDefaultObject))
	{
		for (int32 Index = 0; Index < PropertyCount; ++Index)
		{
			const Rureal::Interop::FRsScriptPropertyDescriptor& PropertyDescriptor = Descriptor->Properties[Index];
			if (PropertyDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::Replicated))
			{
				ActorDefaultObject->SetReplicates(true);
				break;
			}
		}

		const uint32 RpcFlagMask = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Server)
			| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Client)
			| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::NetMulticast);
		for (int32 Index = 0; Index < FunctionCount; ++Index)
		{
			if ((Descriptor->Functions[Index].Flags & RpcFlagMask) != 0)
			{
				ActorDefaultObject->SetReplicates(true);
				break;
			}
		}
	}

	SetupRustTickSettings(ClassDefaultObject, NewClass, Descriptor);

	NewClass->SetUpRuntimeReplicationData();
	NewClass->UpdateCustomPropertyListForPostConstruction();

	NewClass->CustomReplication = Descriptor->GetCustomReplicationState;
	NewClass->CustomReplicationIndices.Reset();
	for (FProperty* Property : CustomReplicationProperties)
	{
		NewClass->CustomReplicationIndices.Add(Property->RepIndex);
	}

	NotifyScriptTypeRegistered(NewClass, ENotifyRegistrationType::NRT_Class);

	NewClass->AddToRoot();
	ScriptClasses.Add(FName(*ClassName), NewClass);
	CompiledClasses.Add(NewClass, Compiled);

	if (NewClass->IsChildOf(USubsystem::StaticClass()))
	{
		// 脚本类在引擎启动后才创建，因此需要向所有已初始化的
		// 子系统集合注册。
		FSubsystemCollectionBase::ActivateExternalSubsystem(NewClass);
		UE_LOG(LogRureal, Log, TEXT("Script subsystem activated: %s."), *ClassName);
	}

	FString ModuleSuffix;
	if (!Compiled->ModuleName.IsEmpty())
	{
		ModuleSuffix = FString::Printf(TEXT(", module=%s version=%s"), *Compiled->ModuleName, *Compiled->ModuleVersion);
	}

	UE_LOG(LogRureal, Log, TEXT("Script class registered: %s (%d function(s)%s)."),
		*ClassName,
		Compiled->FunctionBindings.Num(),
		*ModuleSuffix);
	return true;
}

void FRurealRuntimeHost::OnScriptInstanceCreated(UObject* Object)
{
	if (Object == nullptr)
	{
		return;
	}

	FRsCompiledScriptClass* Compiled = nullptr;
	for (UClass* Class = Object->GetClass(); Class != nullptr; Class = Class->GetSuperClass())
	{
		FRsCompiledScriptClass* const* Found = CompiledClasses.Find(Class);
		if (Found != nullptr && *Found != nullptr)
		{
			Compiled = *Found;
			break;
		}
	}

	if (Compiled == nullptr)
	{
		return;
	}
	const uint64 ObjectId = Rureal::Interop::MakeObjectId(Object);

	if (Compiled->Descriptor->CreateInstance != nullptr)
	{
		Compiled->Descriptor->CreateInstance(ObjectId);
	}

	ScriptInstances.Add(ObjectId, Compiled);
	ScriptObjects.Add(ObjectId, Object);
	BindDelegatesForObject(Object, Compiled->Class);
	UE_LOG(LogRureal, Log, TEXT("Script instance created: %s (%llu)."), *Object->GetName(), ObjectId);
}

void FRurealRuntimeHost::MapDuplicatedScriptClass(URsClass* DuplicateClass, URsClass* SourceClass)
{
	if (DuplicateClass == nullptr || SourceClass == nullptr || DuplicateClass == SourceClass)
	{
		return;
	}

	FRsCompiledScriptClass* const* Compiled = CompiledClasses.Find(SourceClass);
	if (Compiled == nullptr || *Compiled == nullptr)
	{
		UE_LOG(LogRureal, Warning,
			TEXT("Duplicated script class '%s' has no managed registration for '%s'."),
			*DuplicateClass->GetName(), *SourceClass->GetName());
		return;
	}

	// 副本共享源类的注册信息及其函数绑定。
	// ShutdownScriptClasses 在释放前会对指针去重。
	CompiledClasses.Add(DuplicateClass, *Compiled);

	// 参数偏移与跳板函数指针不是 UPROPERTY 数据，
	// 因此被复制的函数必须显式重新挂接源类的绑定。
	for (TFieldIterator<URsFunction> It(DuplicateClass, EFieldIteratorFlags::ExcludeSuper); It; ++It)
	{
		URsFunction* SourceFunction = Cast<URsFunction>(SourceClass->FindFunctionByName(It->GetFName()));
		if (SourceFunction == nullptr || SourceFunction->RustBinding == nullptr)
		{
			continue;
		}

		It->RustBinding = SourceFunction->RustBinding;
		It->Bind();
	}

	UE_LOG(LogRureal, Verbose, TEXT("Duplicated script class mapped: %s -> %s."),
		*DuplicateClass->GetName(), *SourceClass->GetName());
}

void FRurealRuntimeHost::DumpScriptTypes() const
{
	UE_LOG(LogRureal, Log, TEXT("Rureal script types: %d registered."), ScriptClasses.Num());
	for (const TPair<FName, URsClass*>& Pair : ScriptClasses)
	{
		URsClass* ScriptClass = Pair.Value;
		if (!IsValid(ScriptClass))
		{
			continue;
		}

		UE_LOG(LogRureal, Log, TEXT("  class %s (%s) -> %s"),
			*ScriptClass->GetName(),
			*Pair.Key.ToString(),
			*GetPathNameSafe(ScriptClass->GetSuperClass()));

		if (FRsCompiledScriptClass* const* Compiled = CompiledClasses.Find(ScriptClass); Compiled != nullptr && *Compiled != nullptr)
		{
			UE_LOG(LogRureal, Log, TEXT("    module %s version %s flags=0x%llx"),
				(*Compiled)->ModuleName.IsEmpty() ? TEXT("<legacy>") : *(*Compiled)->ModuleName,
				(*Compiled)->ModuleVersion.IsEmpty() ? TEXT("<legacy>") : *(*Compiled)->ModuleVersion,
				static_cast<unsigned long long>((*Compiled)->FeatureFlags));
		}

		for (TFieldIterator<UFunction> Function(ScriptClass); Function; ++Function)
		{
			UE_LOG(LogRureal, Log, TEXT("    fn %s flags=0x%08x"),
				*Function->GetName(),
				Function->FunctionFlags);
		}

		for (TFieldIterator<FProperty> Property(ScriptClass); Property; ++Property)
		{
			UE_LOG(LogRureal, Log, TEXT("    prop %s : %s"),
				*Property->GetName(),
				*Property->GetCPPType());
		}
	}
}

void FRurealRuntimeHost::OnObjectDeleted(const UObjectBase* Object)
{
	if (Object == nullptr)
	{
		return;
	}

	const UClass* ObjectClass = Object->GetClass();
	if (ObjectClass == nullptr || !ObjectClass->IsChildOf(UClass::StaticClass()))
	{
		return;
	}

	UClass* DeletedClass = const_cast<UClass*>(static_cast<const UClass*>(Object));
	for (const TPair<FName, URsClass*>& Pair : ScriptClasses)
	{
		if (Pair.Value == DeletedClass)
		{
			return;
		}
	}

	// 只有 PIE/编辑器副本可能不在规范注册表中。
	CompiledClasses.Remove(DeletedClass);
}

void FRurealRuntimeHost::OnScriptInstanceDeleted(uint64 ObjectId)
{
	ScriptObjects.Remove(ObjectId);

	FRsCompiledScriptClass* Compiled = nullptr;
	if (!ScriptInstances.RemoveAndCopyValue(ObjectId, Compiled) || Compiled == nullptr)
	{
		return;
	}

	if (Compiled->Descriptor->DestroyInstance != nullptr)
	{
		Compiled->Descriptor->DestroyInstance(ObjectId);
	}

	UE_LOG(LogRureal, Log, TEXT("Script instance destroyed (%llu)."), ObjectId);
}

void FRurealRuntimeHost::PrepareForHotReload()
{
	PreviousScriptClasses.Reset();
	for (const TPair<UClass*, FRsCompiledScriptClass*>& Pair : CompiledClasses)
	{
		if (Pair.Key == nullptr)
		{
			continue;
		}

		PreviousScriptClasses.Add(Pair.Key);

		// 热重载期间 NewObject 可能会复用函数对象。
		// 在 ShutdownScriptClasses 释放记录之前先清除它们的绑定。
		for (TFieldIterator<URsFunction> It(Pair.Key, EFieldIteratorFlags::ExcludeSuper); It; ++It)
		{
			It->RustBinding = nullptr;
		}
	}
}

void FRurealRuntimeHost::FinalizeHotReload()
{
	TSet<UClass*> CurrentClasses;
	for (const TPair<FName, URsClass*>& Pair : ScriptClasses)
	{
		if (Pair.Value != nullptr)
		{
			CurrentClasses.Add(Pair.Value);
		}
	}

	for (const TWeakObjectPtr<UClass>& WeakClass : PreviousScriptClasses)
	{
		UClass* OldClass = WeakClass.Get();
		if (OldClass == nullptr || CurrentClasses.Contains(OldClass))
		{
			continue;
		}

		TArray<UClass*> DerivedClasses;
		GetDerivedClasses(OldClass, DerivedClasses, false);
		const bool bReferencedByDerivedClass = DerivedClasses.ContainsByPredicate(
			[](const UClass* DerivedClass)
			{
				return IsValid(DerivedClass);
			});

		if (bReferencedByDerivedClass)
		{
			UE_LOG(LogRureal, Warning,
				TEXT("Script class '%s' is no longer registered but still has derived classes; keeping it alive."),
				*OldClass->GetName());
			continue;
		}

		for (TFieldIterator<URsFunction> It(OldClass, EFieldIteratorFlags::ExcludeSuper); It; ++It)
		{
			It->RustBinding = nullptr;
			It->MarkAsGarbage();
		}

#if WITH_EDITORONLY_DATA
		if (UObject* OwningBlueprint = OldClass->ClassGeneratedBy)
		{
			OldClass->ClassGeneratedBy = nullptr;
			OwningBlueprint->MarkAsGarbage();
		}
#endif

		OldClass->RemoveFromRoot();
		OldClass->MarkAsGarbage();
		UE_LOG(LogRureal, Log, TEXT("Removed script class released: %s"), *OldClass->GetName());
	}

	PreviousScriptClasses.Reset();
}

void FRurealRuntimeHost::ShutdownScriptClasses()
{
	Rureal::Script::ResetScriptPropertyCache();
	TSet<FRsCompiledScriptClass*> ReleasedRegistrations;
	for (TPair<UClass*, FRsCompiledScriptClass*>& Pair : CompiledClasses)
	{
		if (Pair.Value == nullptr || ReleasedRegistrations.Contains(Pair.Value))
		{
			continue;
		}
		ReleasedRegistrations.Add(Pair.Value);

		for (FRsRustFunctionBinding* Binding : Pair.Value->FunctionBindings)
		{
			delete Binding;
		}
		delete Pair.Value;
	}

	CompiledClasses.Empty();
	ScriptInstances.Empty();
	ScriptObjects.Empty();
	ScriptClasses.Empty();
	ScriptEnums.Empty();
	ScriptStructs.Empty();
	ScriptInterfaces.Empty();
	ScriptDelegates.Empty();
	DelegateImpls.Empty();
	InterfaceProperties.Empty();
}
