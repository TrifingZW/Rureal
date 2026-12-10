#include "RsScriptAccess.h"

#include "RsKeyedBinding.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/UnrealType.h"

namespace Bind_RsScript
{
	bool CanBindDelegateTarget(const FProperty* Property, uint64 TargetId, const ANSICHAR* FunctionName);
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

	static FProperty* ResolveProperty(uint64 OwnerId, const ANSICHAR* PropertyName, bool bForWrite, UObject*& Owner)
	{
		if (!IsInGameThread() || PropertyName == nullptr || PropertyName[0] == '\0')
		{
			return nullptr;
		}
		Owner = Rureal::Script::ResolveObject(OwnerId);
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
		UObject* Target = Rureal::Script::ResolveObject(TargetId);
		if (!IsValid(Target) || (Operation == EBindingOperation::Add && !CanBindDelegateTarget(Property, TargetId, FunctionName)))
		{
			return false;
		}

		// An unresolved pair must never compare equal to an empty singlecast slot.
		FScriptDelegate Handler;
		Handler.BindUFunction(Target, FName(UTF8_TO_TCHAR(FunctionName)));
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
		FDelegateProperty* Single = CastField<FDelegateProperty>(ResolveProperty(OwnerId, PropertyName, true, Owner));
		if (Single == nullptr)
		{
			return false;
		}
		Single->GetPropertyValuePtr(Single->ContainerPtrToValuePtr<uint8>(Owner))->Unbind();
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
		if (const FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			// A nonempty invocation list may consist entirely of expired weak targets.
			const auto* Value = Multicast->GetMulticastDelegate(Property->ContainerPtrToValuePtr<uint8>(Owner));
			if (Value == nullptr || !Value->GetAllObjects().ContainsByPredicate([](const UObject* Target) { return IsValid(Target); }))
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
