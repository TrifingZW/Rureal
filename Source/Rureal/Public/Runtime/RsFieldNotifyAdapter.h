#pragma once

#include "CoreMinimal.h"
#include "FieldNotificationDelegate.h"
#include "INotifyFieldValueChanged.h"
#include "UObject/Object.h"
#include "RsFieldNotifyAdapter.generated.h"

class FProperty;
class URsFieldNotifyAdapterBinding;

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
	 * Requires a live instance and a supported writable, Blueprint-visible script field.
	 * Ordinary game-thread binds clear all previous subscriptions even on failure.
	 * Off-thread and reentrant binds are refused without touching the current binding.
	 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool BindToField(UObject* InTarget, FName InFieldName);

	/** Drops the binding and subscriptions. During delivery, takes effect after that broadcast. */
	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	void Unbind();

	/** True while the target, declaring class policy and reflected field still agree. */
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

	/** Reads int32 storage or the declared script getter. A failed read preserves OutValue. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	bool GetInt32(int32& OutValue) const;

	/**
	 * Writes int32 storage or calls the paired script setter. Broadcasts only on a
	 * confirmed change of the observable value, including after setter normalization.
	 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool SetInt32(int32 InValue);

	/** Exact-width signed integer access, without a floating-point intermediate. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	bool GetInt64(int64& OutValue) const;

	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool SetInt64(int64 InValue);

	/** Uses FBoolProperty's storage operations rather than reinterpreting a bitfield. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	bool GetBool(bool& OutValue) const;

	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool SetBool(bool InValue);

	/** Copies the string; no borrowed storage crosses the notification callback. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	bool GetString(FString& OutValue) const;

	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool SetString(const FString& InValue);

	/** Compares names using UE name identity. */
	UFUNCTION(BlueprintPure, Category = "Rureal|FieldNotify")
	bool GetNameValue(FName& OutValue) const;

	UFUNCTION(BlueprintCallable, Category = "Rureal|FieldNotify")
	bool SetNameValue(FName InValue);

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
	/** Re-resolve on each use. A recompiled class must not reuse an old slot or route. */
	FProperty* ResolveField() const;
	bool MatchesField(UE::FieldNotification::FFieldId Id) const;
	bool InvokeAccessor(FName FunctionName, bool bSetter, int32& Value) const;

	template <typename PropertyType, typename ValueType>
	bool ReadStorage(ValueType& OutValue) const;

	template <typename PropertyType, typename ValueType>
	bool WriteStorage(const ValueType& InValue);

	/** One-field descriptor so the standard FieldNotify lookup resolves this adapter. */
	struct FSingleFieldDescriptor : public UE::FieldNotification::IClassDescriptor
	{
		TWeakObjectPtr<URsFieldNotifyAdapter> Adapter;
		virtual void ForEachField(
			const UClass* Class,
			TFunctionRef<bool(UE::FieldNotification::FFieldId)> Callback) const override;
	};

	TWeakObjectPtr<UObject> Target;
	TWeakObjectPtr<UClass> TargetClass;
	TWeakObjectPtr<URsFieldNotifyAdapterBinding> Policy;
	FName FieldName;
	mutable bool bCallingAccessor = false;
	bool bBroadcasting = false;
	bool bPendingUnbind = false;
	FSingleFieldDescriptor FieldDescriptor;
	UE::FieldNotification::FFieldMulticastDelegate Delegates;
};
