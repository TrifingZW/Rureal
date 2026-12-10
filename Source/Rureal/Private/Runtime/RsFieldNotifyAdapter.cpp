#include "Runtime/RsFieldNotifyAdapter.h"

#include "UObject/UnrealType.h"

bool URsFieldNotifyAdapter::BindToField(UObject* InTarget, FName InFieldName)
{
	Unbind();

	if (InTarget == nullptr || InFieldName.IsNone())
	{
		return false;
	}

	Target = InTarget;
	FieldName = InFieldName;

	// Only storage-backed int32 fields are supported. Keeping the rejection here
	// prevents a container or accessor-backed property from publishing a field
	// whose get/set would silently differ from what the script declared.
	if (FindIntProperty() == nullptr)
	{
		Unbind();
		return false;
	}

	FieldDescriptor.FieldName = FieldName;
	return true;
}

void URsFieldNotifyAdapter::Unbind()
{
	Delegates.Reset();
	Target.Reset();
	FieldName = NAME_None;
	FieldDescriptor.FieldName = NAME_None;
}

bool URsFieldNotifyAdapter::IsBound() const
{
	return FindIntProperty() != nullptr;
}

UObject* URsFieldNotifyAdapter::GetTarget() const
{
	return Target.Get();
}

FName URsFieldNotifyAdapter::GetFieldName() const
{
	return FieldName;
}

UE::FieldNotification::FFieldId URsFieldNotifyAdapter::GetFieldId() const
{
	// FFieldId's default constructor leaves BitNumber indeterminate. Always build
	// both members; NAME_None is what makes the id invalid when unbound.
	return UE::FieldNotification::FFieldId(FieldName, 0);
}

bool URsFieldNotifyAdapter::GetInt32(int32& OutValue) const
{
	FIntProperty* Property = FindIntProperty();
	UObject* Object = Target.Get();
	if (Property == nullptr || Object == nullptr)
	{
		return false;
	}

	OutValue = Property->GetPropertyValue_InContainer(Object);
	return true;
}

bool URsFieldNotifyAdapter::SetInt32(int32 InValue)
{
	FIntProperty* Property = FindIntProperty();
	UObject* Object = Target.Get();
	if (Property == nullptr || Object == nullptr)
	{
		return false;
	}

	if (Property->GetPropertyValue_InContainer(Object) == InValue)
	{
		return true;
	}

	Property->SetPropertyValue_InContainer(Object, InValue);
	NotifyFieldChanged();
	return true;
}

void URsFieldNotifyAdapter::NotifyFieldChanged()
{
	const UE::FieldNotification::FFieldId FieldId = GetFieldId();
	if (FieldId.IsValid())
	{
		BroadcastFieldValueChanged(FieldId);
	}
}

FDelegateHandle URsFieldNotifyAdapter::AddFieldValueChangedDelegate(
	UE::FieldNotification::FFieldId InFieldId,
	FFieldValueChangedDelegate InNewDelegate)
{
	const UE::FieldNotification::FFieldId BoundField = GetFieldId();
	if (!BoundField.IsValid() || InFieldId != BoundField || !InNewDelegate.IsBound())
	{
		return FDelegateHandle();
	}

	return Delegates.Add(this, BoundField, MoveTemp(InNewDelegate));
}

bool URsFieldNotifyAdapter::RemoveFieldValueChangedDelegate(
	UE::FieldNotification::FFieldId InFieldId,
	FDelegateHandle InHandle)
{
	if (!InFieldId.IsValid() || !InHandle.IsValid())
	{
		return false;
	}

	return Delegates.RemoveFrom(this, InFieldId, InHandle).bRemoved;
}

int32 URsFieldNotifyAdapter::RemoveAllFieldValueChangedDelegates(FDelegateUserObjectConst InUserObject)
{
	if (InUserObject == nullptr)
	{
		return 0;
	}

	return Delegates.RemoveAll(this, InUserObject).RemoveCount;
}

int32 URsFieldNotifyAdapter::RemoveAllFieldValueChangedDelegates(
	UE::FieldNotification::FFieldId InFieldId,
	FDelegateUserObjectConst InUserObject)
{
	if (!InFieldId.IsValid() || InUserObject == nullptr)
	{
		return 0;
	}

	return Delegates.RemoveAll(this, InFieldId, InUserObject).RemoveCount;
}

const UE::FieldNotification::IClassDescriptor& URsFieldNotifyAdapter::GetFieldNotificationDescriptor() const
{
	return FieldDescriptor;
}

void URsFieldNotifyAdapter::BroadcastFieldValueChanged(UE::FieldNotification::FFieldId InFieldId)
{
	const UE::FieldNotification::FFieldId BoundField = GetFieldId();
	if (BoundField.IsValid() && InFieldId == BoundField)
	{
		Delegates.Broadcast(this, BoundField);
	}
}

void URsFieldNotifyAdapter::FSingleFieldDescriptor::ForEachField(
	const UClass* Class,
	TFunctionRef<bool(UE::FieldNotification::FFieldId)> Callback) const
{
	(void)Class;
	if (!FieldName.IsNone())
	{
		Callback(UE::FieldNotification::FFieldId(FieldName, 0));
	}
}

FIntProperty* URsFieldNotifyAdapter::FindIntProperty() const
{
	UObject* Object = Target.Get();
	if (Object == nullptr || FieldName.IsNone())
	{
		return nullptr;
	}

	FIntProperty* Property = FindFProperty<FIntProperty>(Object->GetClass(), FieldName);
	return Property != nullptr && Property->ArrayDim == 1 ? Property : nullptr;
}
