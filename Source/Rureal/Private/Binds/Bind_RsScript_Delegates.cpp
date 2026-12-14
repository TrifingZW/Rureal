#include "RsScriptAccess.h"

#include "RsKeyedBinding.h"
#include "Engine/World.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsFunction.h"
#include "UObject/UObjectArray.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/UnrealType.h"

namespace Bind_RsScript
{
	UFunction* GetDelegateSignatureFunction(const FProperty* Property);
	bool BroadcastDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint8* Params);
}

namespace Bind_RsScript::NativeDelegates
{
	static const FName RurealBinderName(TEXT("Bind_RsScript"));

	enum class EBindingOperation : uint8
	{
		Add,
		Remove,
		Contains
	};

	/** 旧式无序列号 id 不能用于订阅，槽位复用后绝不能删除新对象的绑定。 */
	static UObject* ResolveEndpoint(uint64 Id)
	{
		int32 Index = 0;
		int32 Serial = 0;
		if (!IsInGameThread() || !Rureal::Interop::DecodeObjectId(Id, Index, Serial) || Serial == 0
			|| Index <= 0 || Index >= GUObjectArray.GetObjectArrayNum())
		{
			return nullptr;
		}
		const FUObjectItem* Item = GUObjectArray.IndexToObject(Index);
		if (Item == nullptr || Item->GetSerialNumber() != Serial)
		{
			return nullptr;
		}
		UObject* Object = static_cast<UObject*>(Item->GetObject());
		if (!IsValid(Object) || Object->IsUnreachable() || Object->HasAnyFlags(RF_BeginDestroyed | RF_FinishDestroyed | RF_NewerVersionExists)
			|| Object->GetClass()->HasAnyClassFlags(CLASS_NewerVersionExists) || Rureal::Script::ResolveObject(Id) != Object)
		{
			return nullptr;
		}
		const UWorld* World = Object->GetWorld();
		return World == nullptr || (IsValid(World) && !World->bIsTearingDown) ? Object : nullptr;
	}

	static bool SameEndpointWorld(const UObject* Owner, const UObject* Target)
	{
		const UWorld* OwnerWorld = Owner->GetWorld();
		const UWorld* TargetWorld = Target->GetWorld();
		// 允许没有 World 的工具对象；两个已经明确归属的 World 不能交叉订阅。
		return OwnerWorld == nullptr || TargetWorld == nullptr || OwnerWorld == TargetWorld;
	}

	static bool MatchesTarget(const FProperty* Property, UObject* Target, FName Name)
	{
		UFunction* Function = Target->FindFunction(Name);
		if (!IsValid(Function) || Function->HasAnyFunctionFlags(FUNC_Static | FUNC_Delegate | FUNC_MulticastDelegate)
			|| !URsFunction::MatchesReflectedSignature(GetDelegateSignatureFunction(Property), Function))
		{
			return false;
		}
		const URsFunction* Script = Cast<URsFunction>(Function);
		if (Script != nullptr && Cast<URsClass>(Script->GetOwnerClass()) != nullptr)
		{
			const FRurealRuntimeHost* Host = RsGetRuntimeHost();
			return Host != nullptr && Host->CanDispatchScriptFunction(Script, Target);
		}
		return true;
	}

	static FProperty* ResolveProperty(uint64 OwnerId, const ANSICHAR* PropertyName, bool bForWrite, UObject*& Owner)
	{
		if (!IsInGameThread() || PropertyName == nullptr || PropertyName[0] == '\0')
		{
			return nullptr;
		}
		Owner = ResolveEndpoint(OwnerId);
		if (!IsValid(Owner))
		{
			return nullptr;
		}
		FProperty* Property = Rureal::Script::FindScriptProperty(Owner, PropertyName);
		return Rureal::Script::CanAccessPropertyStorage(Property, bForWrite) ? Property : nullptr;
	}

	static bool ApplyBinding(EBindingOperation Operation, uint64 OwnerId, const ANSICHAR* PropertyName,
		uint64 TargetId, const ANSICHAR* FunctionName)
	{
		UObject* Owner = nullptr;
		FProperty* Property = ResolveProperty(OwnerId, PropertyName, Operation != EBindingOperation::Contains, Owner);
		if (Property == nullptr || FunctionName == nullptr || FunctionName[0] == '\0')
		{
			return false;
		}
		UObject* Target = ResolveEndpoint(TargetId);
		const FName Name(UTF8_TO_TCHAR(FunctionName), FNAME_Find);
		if (Target == nullptr || Name.IsNone() || !SameEndpointWorld(Owner, Target) || !MatchesTarget(Property, Target, Name))
		{
			return false;
		}

		// An unresolved pair must never compare equal to an empty singlecast slot.
		FScriptDelegate Handler;
		Handler.BindUFunction(Target, Name);
		if (!Handler.IsBound())
		{
			return false;
		}
		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Owner);
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			const auto ContainsHandler = [&]()
			{
				const FMulticastScriptDelegate* Value = Multicast->GetMulticastDelegate(Data);
				return Value != nullptr && Value->Contains(Handler);
			};
			const bool bContains = ContainsHandler();
			if (!bContains && Operation == EBindingOperation::Add)
			{
				// For sparse delegates UE must update the property's bound flag as well as the list.
				Multicast->AddDelegate(Handler, nullptr, Data);
				return ContainsHandler();
			}
			if (bContains && Operation == EBindingOperation::Remove)
			{
				Multicast->RemoveDelegate(Handler, nullptr, Data);
				return !ContainsHandler();
			}
			return bContains;
		}
		if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			FScriptDelegate* Value = Single->GetPropertyValuePtr(Data);
			if (Operation == EBindingOperation::Add)
			{
				Single->SetPropertyValue(Data, Handler);
				return true;
			}
			const bool bContains = Value->IsBound() && *Value == Handler;
			if (bContains && Operation == EBindingOperation::Remove)
			{
				Value->Unbind();
			}
			return bContains;
		}
		return false;
	}

	static bool AddDelegate(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName)
	{
		return ApplyBinding(EBindingOperation::Add, OwnerId, PropertyName, TargetId, FunctionName);
	}

	static bool RemoveDelegate(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName)
	{
		if (TargetId != 0)
		{
			return ApplyBinding(EBindingOperation::Remove, OwnerId, PropertyName, TargetId, FunctionName);
		}

		// Generated singlecast unbind_*() sends (0, ""); a null name is not that sentinel.
		if (FunctionName == nullptr || FunctionName[0] != '\0')
		{
			return false;
		}
		UObject* Owner = nullptr;
		FProperty* Property = ResolveProperty(OwnerId, PropertyName, true, Owner);
		// A multicast (inline or sparse) property is not one writable singlecast slot.
		// Exclude it explicitly instead of relying on the reflected property hierarchy;
		// unbinding multicast storage as a single FScriptDelegate would corrupt its list.
		if (Property == nullptr || CastField<FMulticastDelegateProperty>(Property) != nullptr)
		{
			return false;
		}
		FDelegateProperty* Single = CastField<FDelegateProperty>(Property);
		if (Single == nullptr)
		{
			return false;
		}
		FScriptDelegate* Value = Single->GetPropertyValuePtr(Single->ContainerPtrToValuePtr<uint8>(Owner));
		if (Value == nullptr)
		{
			return false;
		}
		Value->Unbind();
		return true;
	}

	static bool ContainsDelegate(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName)
	{
		return ApplyBinding(EBindingOperation::Contains, OwnerId, PropertyName, TargetId, FunctionName);
	}

	static bool BroadcastDelegate(uint64 OwnerId, const ANSICHAR* PropertyName, uint8* Params)
	{
		UObject* Owner = nullptr;
		FProperty* Property = ResolveProperty(OwnerId, PropertyName, false, Owner);
		if (Property == nullptr)
		{
			return false;
		}
		const UFunction* Signature = GetDelegateSignatureFunction(Property);
		if (!IsValid(Signature) || (Params == nullptr && Signature->ParmsSize != 0))
		{
			return false;
		}
		if (const FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			// 失效弱引用由 UE 清理；全失效不能报成功。不得让外部插入的跨世界
			// 监听者借一次合法广播收到事件。
			const auto* Value = Multicast->GetMulticastDelegate(Property->ContainerPtrToValuePtr<uint8>(Owner));
			if (Value == nullptr)
			{
				return false;
			}
			bool bHasLiveListener = false;
			for (const UObject* Target : Value->GetAllObjects())
			{
				if (IsValid(Target))
				{
					if (!SameEndpointWorld(Owner, Target) || ResolveEndpoint(Rureal::Interop::MakeObjectId(Target)) != Target)
					{
						return false;
					}
					bHasLiveListener = true;
				}
			}
			if (!bHasLiveListener)
			{
				return false;
			}
		}
		else if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			FScriptDelegate* Value = Single->GetPropertyValuePtr(Single->ContainerPtrToValuePtr<uint8>(Owner));
			UObject* Target = Value != nullptr ? Value->GetUObject() : nullptr;
			if (!IsValid(Target) || !SameEndpointWorld(Owner, Target) || ResolveEndpoint(Rureal::Interop::MakeObjectId(Target)) != Target
				|| !MatchesTarget(Property, Target, Value->GetFunctionName()))
			{
				return false;
			}
		}
		// Keep owned-frame admission, snapshot dispatch and generation checks on the existing path.
		return ::Bind_RsScript::BroadcastDelegate(OwnerId, PropertyName, Params);
	}

// Select the checked entry points without changing the wire binder, keys or native signature checks.
#pragma push_macro("RUREAL_KEYED_BINDING")
#undef RUREAL_KEYED_BINDING
#define RUREAL_KEYED_BINDING(Binder, FunctionName, Key, Result, ...) \
	RUREAL_KEYED_BINDING_IMPL(Binder::NativeDelegates, FunctionName, Key, -1, Result, __VA_ARGS__)
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_delegates.inl"
#pragma pop_macro("RUREAL_KEYED_BINDING")
}
