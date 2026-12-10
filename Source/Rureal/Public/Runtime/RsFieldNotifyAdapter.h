#pragma once

#include "CoreMinimal.h"
#include "FieldNotificationDelegate.h"
#include "INotifyFieldValueChanged.h"
#include "UObject/Object.h"
#include "RsFieldNotifyAdapter.generated.h"

class FIntProperty;

/**
 * Native INotifyFieldValueChanged adapter for one script-exposed reflected field.
 *
 * Dynamic Rust script classes (URsClass) cannot implement the native
 * INotifyFieldValueChanged interface, so the host rejects a script property that
 * requests FieldNotify. This object is the native boundary for that case: it
 * publishes one field under its own identity, reads and writes the target
 * property through reflection, and broadcasts after a successful write.
 *
 * The adapter is not the script object and does not own it. Subscription,
 * get/set and notification are game-thread operations; UE's FieldNotify
 * delegates are not thread-safe.
 */
UCLASS(BlueprintType)
class RUREAL_API URsFieldNotifyAdapter : public UObject, public INotifyFieldValueChanged
{
	GENERATED_BODY()

public:
	using FFieldValueChangedDelegate = INotifyFieldValueChanged::FFieldValueChangedDelegate;

	/**
	 * Binds this adapter to FieldName on InTarget.
	 *
	 * Succeeds only when the target is non-null, the property exists on its class,
	 * is a single non-container int32, and is reflected. Binding always replaces the
	 * previous state: any previous binding and all subscriptions are cleared first,
	 * so a failed bind leaves the adapter unbound.
	 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool BindToField(UObject* InTarget, FName InFieldName);

	/** Drops the binding and all subscriptions. */
	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	void Unbind();

	/** True when a target is alive and its reflected int32 field resolves. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	bool IsBound() const;

	/** Bound target, or null when unbound or expired. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	UObject* GetTarget() const;

	/** Bound field name, or NAME_None when unbound. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	FName GetFieldName() const;

	/** Field id published by this adapter; invalid when unbound. */
	UE::FieldNotification::FFieldId GetFieldId() const;

	/** Reads the target property storage. False when unbound or not an int32 field. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	bool GetInt32(int32& OutValue) const;

	/**
	 * Writes the target property storage.
	 * Broadcasts once only when the stored value actually changes.
	 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool SetInt32(int32 InValue);

	/** Broadcasts the current field without writing to the target. */
	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	void NotifyFieldChanged();

	//~ Begin INotifyFieldValueChanged
	virtual FDelegateHandle AddFieldValueChangedDelegate(
		UE::FieldNotification::FFieldId InFieldId,
		FFieldValueChangedDelegate InNewDelegate) override;
	virtual bool RemoveFieldValueChangedDelegate(
		UE::FieldNotification::FFieldId InFieldId,
		FDelegateHandle InHandle) override;
	virtual int32 RemoveAllFieldValueChangedDelegates(FDelegateUserObjectConst InUserObject) override;
	virtual int32 RemoveAllFieldValueChangedDelegates(
		UE::FieldNotification::FFieldId InFieldId,
		FDelegateUserObjectConst InUserObject) override;
	virtual const UE::FieldNotification::IClassDescriptor& GetFieldNotificationDescriptor() const override;
	virtual void BroadcastFieldValueChanged(UE::FieldNotification::FFieldId InFieldId) override;
	//~ End INotifyFieldValueChanged

private:
	/** Resolves the bound property as a writable int32, or null. */
	FIntProperty* FindIntProperty() const;

	/** One-field descriptor so the standard FieldNotify lookup resolves this adapter. */
	struct FSingleFieldDescriptor : public UE::FieldNotification::IClassDescriptor
	{
		FName FieldName;
		virtual void ForEachField(
			const UClass* Class,
			TFunctionRef<bool(UE::FieldNotification::FFieldId)> Callback) const override;
	};

	TWeakObjectPtr<UObject> Target;
	FName FieldName;
	FSingleFieldDescriptor FieldDescriptor;
	UE::FieldNotification::FFieldMulticastDelegate Delegates;
};
