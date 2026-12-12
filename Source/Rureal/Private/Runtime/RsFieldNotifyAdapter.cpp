#include "Runtime/RsFieldNotifyAdapter.h"

#include "Binds/RsScriptAccess.h"
#include "Blueprint/BlueprintExceptionInfo.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsFieldNotifyAdapterBinding.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Script.h"
#include "UObject/Stack.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

namespace
{
	bool CanUseFieldAdapter()
	{
		return IsInGameThread() && !IsGarbageCollecting() && !IsIncrementalReachabilityAnalysisPending();
	}

	URsFieldNotifyAdapterBinding* FindFieldPolicy(const FProperty* Property)
	{
		const URsClass* Owner = Property != nullptr ? Cast<URsClass>(Property->GetOwnerClass()) : nullptr;
		return IsValid(Owner) && !Owner->HasAnyClassFlags(CLASS_NewerVersionExists)
			? Cast<URsFieldNotifyAdapterBinding>(UBlueprintGeneratedClass::GetDynamicBindingObject(
				Owner, URsFieldNotifyAdapterBinding::StaticClass())) : nullptr;
	}

	/** A single plain int32 slot, with no hidden context, mutable reference, event or network callspace. */
	URsFunction* ResolveIntAccessor(UObject* Object, const FProperty& Field, FName Name, bool bSetter)
	{
		URsFunction* Function = Cast<URsFunction>(Object->FindFunction(Name));
		const FRurealRuntimeHost* Host = RsGetRuntimeHost();
		if (!IsValid(Function) || Function->GetOwnerClass() != Field.GetOwnerClass()
			|| !Function->HasAllFunctionFlags(FUNC_Native | FUNC_Public | FUNC_BlueprintCallable)
			|| Function->HasAnyFunctionFlags(FUNC_Static | FUNC_Net | FUNC_Event | FUNC_BlueprintEvent | FUNC_Delegate
				| FUNC_MulticastDelegate | FUNC_BlueprintAuthorityOnly | FUNC_BlueprintCosmetic | FUNC_Exec)
			|| Function->NumParms != 1 || Function->ParmsSize != sizeof(int32) || Function->GetStructureSize() != sizeof(int32)
			|| Function->GetNativeFunc() != &URsFunction::InvokeRust_Params
			|| Host == nullptr || !Host->CanDispatchScriptFunction(Function, Object) || !Function->RustBinding || !Function->RustBinding->Invoke)
		{
			return nullptr;
		}
		const FIntProperty* Slot = CastField<FIntProperty>(Function->ChildProperties);
		if (!Slot || Slot->Next || Slot->ArrayDim != 1 || Slot->GetOffset_ForInternal() != 0
			|| !Slot->HasAllPropertyFlags(CPF_Parm) || Slot->HasAnyPropertyFlags(CPF_ReferenceParm))
		{
			return nullptr;
		}
		if (bSetter)
		{
			return !Function->GetReturnProperty() && !Slot->HasAnyPropertyFlags(CPF_OutParm | CPF_ReturnParm)
				? Function : nullptr;
		}
		return Function->GetReturnProperty() == Slot && Slot->HasAllPropertyFlags(CPF_OutParm | CPF_ReturnParm)
			? Function : nullptr;
	}
}

bool URsFieldNotifyAdapter::BindToField(UObject* InTarget, FName InFieldName)
{
	if (!CanUseFieldAdapter() || bCallingAccessor || bBroadcasting)
	{
		return false;
	}
	Unbind();
	if (!IsValid(InTarget) || InFieldName.IsNone() || InTarget->IsTemplate() || IsTemplate())
	{
		return false;
	}
	Target = InTarget;
	TargetClass = InTarget->GetClass();
	FieldName = InFieldName;
	Policy = FindFieldPolicy(FindFProperty<FProperty>(InTarget->GetClass(), FieldName));
	if (!IsBound())
	{
		Unbind();
		return false;
	}
	FieldDescriptor.Adapter = this;
	return true;
}

void URsFieldNotifyAdapter::Unbind()
{
	if (!IsInGameThread())
	{
		return;
	}
	// Never destroy an executing lambda's captures or admit a new binding into the old broadcast.
	if (bBroadcasting)
	{
		bPendingUnbind = true;
		return;
	}
	bPendingUnbind = false;
	FieldDescriptor.Adapter.Reset();
	Target.Reset();
	TargetClass.Reset();
	Policy.Reset();
	FieldName = NAME_None;
	Delegates.Reset();
}

FProperty* URsFieldNotifyAdapter::ResolveField() const
{
	if (!CanUseFieldAdapter() || !IsValid(this) || FieldName.IsNone() || !Policy.IsValid())
	{
		return nullptr;
	}
	UObject* Object = Target.Get();
	UClass* Class = TargetClass.Get();
	const FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (!Object || !Class || Object->GetClass() != Class || Object->IsTemplate()
		|| Object->HasAnyFlags(RF_BeginDestroyed | RF_FinishDestroyed | RF_NewerVersionExists | RF_NeedInitialization | RF_NeedLoad | RF_NeedPostLoad)
		|| Class->HasAnyClassFlags(CLASS_NewerVersionExists) || Host == nullptr
		|| Host->FindScriptObject(Rureal::Interop::MakeObjectId(Object)) != Object)
	{
		return nullptr;
	}
	FProperty* Field = FindFProperty<FProperty>(Class, FieldName);
	const FRsFieldNotifyAdapterRoute* Route = Policy->Find(FieldName);
	if (!Field || !Route || FindFieldPolicy(Field) != Policy.Get() || Field->ArrayDim != 1 || Field->HasGetter() || Field->HasSetter()
		|| !Field->HasAllPropertyFlags(CPF_BlueprintVisible)
		|| Field->HasAnyPropertyFlags(CPF_BlueprintReadOnly | CPF_EditConst | CPF_DisableEditOnInstance | CPF_Deprecated
			| CPF_EditorOnly | CPF_Net | CPF_RepNotify | CPF_Protected))
	{
		return nullptr;
	}
	if (!Route->Getter.IsNone() || !Route->Setter.IsNone())
	{
		return CastField<FIntProperty>(Field) && ResolveIntAccessor(Object, *Field, Route->Getter, false)
			&& ResolveIntAccessor(Object, *Field, Route->Setter, true) ? Field : nullptr;
	}
	return Rureal::Script::CanAccessPropertyStorage(Field, false) && Rureal::Script::CanAccessPropertyStorage(Field, true)
		&& (CastField<FIntProperty>(Field) || CastField<FInt64Property>(Field) || CastField<FBoolProperty>(Field)
			|| CastField<FStrProperty>(Field) || CastField<FNameProperty>(Field)) ? Field : nullptr;
}

bool URsFieldNotifyAdapter::IsBound() const
{
	return ResolveField() != nullptr;
}

UObject* URsFieldNotifyAdapter::GetTarget() const
{
	return IsBound() ? Target.Get() : nullptr;
}

FName URsFieldNotifyAdapter::GetFieldName() const
{
	return IsBound() ? FieldName : NAME_None;
}

UE::FieldNotification::FFieldId URsFieldNotifyAdapter::GetFieldId() const
{
	return UE::FieldNotification::FFieldId(GetFieldName(), 0);
}

bool URsFieldNotifyAdapter::MatchesField(UE::FieldNotification::FFieldId Id) const
{
	// FFieldId equality only checks the name. A default (invalid) id has no initialized bit number.
	return Id.IsValid() && Id.GetIndex() == 0 && Id.GetName() == GetFieldName();
}

bool URsFieldNotifyAdapter::InvokeAccessor(FName FunctionName, bool bSetter, int32& Value) const
{
	FProperty* Field = ResolveField();
	if (!Field || bCallingAccessor)
	{
		return false;
	}
	UObject* Object = Target.Get();
	URsFunction* Function = ResolveIntAccessor(Object, *Field, FunctionName, bSetter);
	if (!Function)
	{
		return false;
	}
	TStrongObjectPtr<const URsFieldNotifyAdapter> Self(this);
	TStrongObjectPtr<UObject> Receiver(Object);
	TStrongObjectPtr<URsFunction> FunctionPin(Function);
	TGuardValue<bool> Calling(bCallingAccessor, true);
	const uint64 Generation = Rureal::Script::GetReflectionGeneration();
	const FRsRustFunctionBinding* Binding = Function->RustBinding;
	const uint32 PreviousCalls = static_cast<uint32>(Binding->InvokeCount);
	// The validated frame is exactly one POD slot. Never destruct a stale UFunction frame after reinstance.
	alignas(16) int32 Slot = bSetter ? Value : 0;
	// ProcessEvent has no result. A nested successful call on the same binding must not
	// mask a failing outer thunk; observe exceptions only for this receiver and function.
	bool bFailed = false;
	const FDelegateHandle ExceptionHandle = FBlueprintCoreDelegates::OnScriptException.AddLambda(
		[Object, Function, &bFailed](const UObject* Sender, const FFrame& Frame, const FBlueprintExceptionInfo& Info)
		{
			if (Sender == Object && (Frame.CurrentNativeFunction == Function || Frame.Node == Function)
				&& Info.GetType() != EBlueprintExceptionType::Breakpoint && Info.GetType() != EBlueprintExceptionType::Tracepoint
				&& Info.GetType() != EBlueprintExceptionType::WireTracepoint)
			{
				bFailed = true;
			}
		});
	Object->ProcessEvent(Function, &Slot);
	FBlueprintCoreDelegates::OnScriptException.Remove(ExceptionHandle);
	// No thunk entry, failed dispatch and suppressed writeback must not look like a zero read.
	if (bFailed || Generation != Rureal::Script::GetReflectionGeneration() || ResolveField() != Field || !IsValid(Function)
		|| Target.Get() != Object || Object->FindFunction(FunctionName) != Function || Function->RustBinding != Binding
		|| static_cast<uint32>(Binding->InvokeCount) != PreviousCalls + 1u)
	{
		return false;
	}
	if (!bSetter)
	{
		Value = Slot;
	}
	return true;
}

template <typename PropertyType, typename ValueType>
bool URsFieldNotifyAdapter::ReadStorage(ValueType& OutValue) const
{
	const auto* Field = CastField<PropertyType>(ResolveField());
	if (!Field || bCallingAccessor || !Policy->Find(FieldName)->Getter.IsNone())
	{
		return false;
	}
	OutValue = Field->GetPropertyValue_InContainer(Target.Get());
	return true;
}

template <typename PropertyType, typename ValueType>
bool URsFieldNotifyAdapter::WriteStorage(const ValueType& InValue)
{
	auto* Field = CastField<PropertyType>(ResolveField());
	if (!Field || bBroadcasting || bCallingAccessor || !Policy->Find(FieldName)->Setter.IsNone())
	{
		return false;
	}
	UObject* Object = Target.Get();
	if (Field->GetPropertyValue_InContainer(Object) != InValue)
	{
		Field->SetPropertyValue_InContainer(Object, InValue);
		NotifyFieldChanged();
	}
	return true;
}

bool URsFieldNotifyAdapter::GetInt32(int32& OutValue) const
{
	if (!CastField<FIntProperty>(ResolveField()))
	{
		return false;
	}
	const FName Getter = Policy->Find(FieldName)->Getter;
	return Getter.IsNone() ? ReadStorage<FIntProperty>(OutValue) : InvokeAccessor(Getter, false, OutValue);
}

bool URsFieldNotifyAdapter::SetInt32(int32 InValue)
{
	if (!CastField<FIntProperty>(ResolveField()) || bBroadcasting || bCallingAccessor)
	{
		return false;
	}
	const FRsFieldNotifyAdapterRoute Route = *Policy->Find(FieldName);
	if (Route.Setter.IsNone())
	{
		return WriteStorage<FIntProperty>(InValue);
	}
	int32 Before = 0;
	if (!InvokeAccessor(Route.Getter, false, Before))
	{
		return false;
	}
	if (Before == InValue)
	{
		return true;
	}
	int32 After = 0;
	if (!InvokeAccessor(Route.Setter, true, InValue) || !InvokeAccessor(Route.Getter, false, After))
	{
		return false;
	}
	if (Before != After)
	{
		NotifyFieldChanged();
	}
	return true;
}

bool URsFieldNotifyAdapter::GetInt64(int64& OutValue) const { return ReadStorage<FInt64Property>(OutValue); }
bool URsFieldNotifyAdapter::SetInt64(int64 InValue) { return WriteStorage<FInt64Property>(InValue); }
bool URsFieldNotifyAdapter::GetBool(bool& OutValue) const { return ReadStorage<FBoolProperty>(OutValue); }
bool URsFieldNotifyAdapter::SetBool(bool InValue) { return WriteStorage<FBoolProperty>(InValue); }
bool URsFieldNotifyAdapter::GetString(FString& OutValue) const { return ReadStorage<FStrProperty>(OutValue); }
bool URsFieldNotifyAdapter::SetString(const FString& InValue) { return WriteStorage<FStrProperty>(InValue); }
bool URsFieldNotifyAdapter::GetNameValue(FName& OutValue) const { return ReadStorage<FNameProperty>(OutValue); }
bool URsFieldNotifyAdapter::SetNameValue(FName InValue) { return WriteStorage<FNameProperty>(InValue); }

void URsFieldNotifyAdapter::NotifyFieldChanged()
{
	BroadcastFieldValueChanged(GetFieldId());
}

FDelegateHandle URsFieldNotifyAdapter::AddFieldValueChangedDelegate(
	UE::FieldNotification::FFieldId InFieldId, FFieldValueChangedDelegate InNewDelegate)
{
	if (!MatchesField(InFieldId) || bBroadcasting || bCallingAccessor || !InNewDelegate.IsBound())
	{
		return FDelegateHandle();
	}
	// Re-adding the same live handle replaces rather than duplicates the subscription.
	Delegates.RemoveFrom(this, InFieldId, InNewDelegate.GetHandle());
	return Delegates.Add(this, InFieldId, MoveTemp(InNewDelegate));
}

bool URsFieldNotifyAdapter::RemoveFieldValueChangedDelegate(
	UE::FieldNotification::FFieldId InFieldId, FDelegateHandle InHandle)
{
	return MatchesField(InFieldId) && InHandle.IsValid() && Delegates.RemoveFrom(this, InFieldId, InHandle).bRemoved;
}

int32 URsFieldNotifyAdapter::RemoveAllFieldValueChangedDelegates(FDelegateUserObjectConst InUserObject)
{
	return IsInGameThread() && InUserObject != nullptr ? Delegates.RemoveAll(this, InUserObject).RemoveCount : 0;
}

int32 URsFieldNotifyAdapter::RemoveAllFieldValueChangedDelegates(
	UE::FieldNotification::FFieldId InFieldId, FDelegateUserObjectConst InUserObject)
{
	return MatchesField(InFieldId) && InUserObject != nullptr ? Delegates.RemoveAll(this, InFieldId, InUserObject).RemoveCount : 0;
}

const UE::FieldNotification::IClassDescriptor& URsFieldNotifyAdapter::GetFieldNotificationDescriptor() const
{
	return FieldDescriptor;
}

void URsFieldNotifyAdapter::BroadcastFieldValueChanged(UE::FieldNotification::FFieldId InFieldId)
{
	if (!MatchesField(InFieldId) || bBroadcasting || bCallingAccessor)
	{
		return;
	}
	TStrongObjectPtr<URsFieldNotifyAdapter> Self(this);
	{
		TGuardValue<bool> Broadcasting(bBroadcasting, true);
		Delegates.Broadcast(this, InFieldId);
	}
	if (bPendingUnbind || !IsBound())
	{
		Unbind();
	}
}

void URsFieldNotifyAdapter::FSingleFieldDescriptor::ForEachField(
	const UClass* Class, TFunctionRef<bool(UE::FieldNotification::FFieldId)> Callback) const
{
	if (CanUseFieldAdapter() && Adapter.IsValid() && Class == Adapter->GetClass())
	{
		const auto Id = Adapter->GetFieldId();
		if (Id.IsValid())
		{
			Callback(Id);
		}
	}
}
