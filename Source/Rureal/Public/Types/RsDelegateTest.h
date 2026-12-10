#pragma once

#include "CoreMinimal.h"
#include "Templates/SubclassOf.h"
#if WITH_DEV_AUTOMATION_TESTS
#include "Delegates/Delegate.h"
#endif
#include "UObject/Interface.h"
#include "UObject/ScriptInterface.h"
#include "UObject/SparseDelegate.h"
#include "RsDelegateTest.generated.h"

class AActor;

/** Native interface used by the generated reference-slot delegate fixture. */
UINTERFACE(MinimalAPI)
class URsReferenceDelegateInterface : public UInterface
{
	GENERATED_BODY()
};

class RUREAL_API IRsReferenceDelegateInterface
{
	GENERATED_BODY()
};

/** Second native interface used to make a live slot deliberately wrong. */
UINTERFACE(MinimalAPI)
class URsOtherReferenceDelegateInterface : public UInterface
{
	GENERATED_BODY()
};

class RUREAL_API IRsOtherReferenceDelegateInterface
{
	GENERATED_BODY()
};

DECLARE_DYNAMIC_DELEGATE_ThreeParams(FRsReferenceQuery,
	AActor*, Object, TSubclassOf<AActor>, Class, TScriptInterface<IRsReferenceDelegateInterface>, Interface);

DECLARE_DYNAMIC_DELEGATE_ThreeParams(FRsWrongReferenceQuery,
	AActor*, Object, TSubclassOf<AActor>, Class, TScriptInterface<IRsOtherReferenceDelegateInterface>, Interface);

DECLARE_DYNAMIC_DELEGATE_ThreeParams(FRsReferenceConstRefQuery,
	const AActor* const&, Object, const TSubclassOf<AActor>&, Class,
	const TScriptInterface<IRsReferenceDelegateInterface>&, Interface);

DECLARE_DYNAMIC_DELEGATE_ThreeParams(FRsReferenceInOutQuery,
	UPARAM(ref) AActor*&, Object, UPARAM(ref) TSubclassOf<AActor>&, Class,
	UPARAM(ref) TScriptInterface<IRsReferenceDelegateInterface>&, Interface);

DECLARE_DYNAMIC_DELEGATE_ThreeParams(FRsReferenceOutQuery,
	AActor*&, Object, TSubclassOf<AActor>&, Class,
	TScriptInterface<IRsReferenceDelegateInterface>&, Interface);

DECLARE_DYNAMIC_MULTICAST_DELEGATE_ThreeParams(FRsReferenceMulticastNotify,
	AActor*, Object, TSubclassOf<AActor>, Class, TScriptInterface<IRsReferenceDelegateInterface>, Interface);

DECLARE_DYNAMIC_MULTICAST_DELEGATE_ThreeParams(FRsReferenceMulticastConstRefNotify,
	const AActor* const&, Object, const TSubclassOf<AActor>&, Class,
	const TScriptInterface<IRsReferenceDelegateInterface>&, Interface);

DECLARE_DYNAMIC_DELEGATE_RetVal_ThreeParams(TArray<FString>, FRsContainerQuery,
	const TArray<FString>&, Input, UPARAM(ref) TSet<int32>&, Tags, TArray<FString>&, OutLabels);

DECLARE_DYNAMIC_MULTICAST_DELEGATE_OneParam(FRsContainerNotify, const TArray<FString>&, Labels);

class URsDelegateTestListener;
DECLARE_DYNAMIC_MULTICAST_SPARSE_DELEGATE_OneParam(FRsSparseContainerNotify, URsDelegateTestListener,
	SparseContainerNotify, const TArray<FString>&, Labels);

class URsReferenceSparseTestOwner;
DECLARE_DYNAMIC_MULTICAST_SPARSE_DELEGATE_ThreeParams(FRsReferenceSparseNotify, URsReferenceSparseTestOwner,
	SparseReferenceNotify, AActor*, Object, TSubclassOf<AActor>, Class,
	TScriptInterface<IRsReferenceDelegateInterface>, Interface);
DECLARE_DYNAMIC_MULTICAST_SPARSE_DELEGATE_ThreeParams(FRsReferenceSparseConstRefNotify, URsReferenceSparseTestOwner,
	SparseReferenceConstRefNotify, const AActor* const&, Object, const TSubclassOf<AActor>&, Class,
	const TScriptInterface<IRsReferenceDelegateInterface>&, Interface);

/** Object that satisfies both reference-slot interface expectations. */
UCLASS()
class RUREAL_API URsReferenceDelegateTarget : public UObject, public IRsReferenceDelegateInterface,
	public IRsOtherReferenceDelegateInterface
{
	GENERATED_BODY()
};

/** Native fixture exposing a generated reference-slot single-cast delegate. */
UCLASS()
class RUREAL_API URsReferenceDelegateTestOwner : public UObject
{
	GENERATED_BODY()

public:
	UPROPERTY()
	FRsReferenceQuery ReferenceQuery;

	UPROPERTY()
	FRsReferenceConstRefQuery ConstRefQuery;

	UPROPERTY()
	FRsReferenceInOutQuery InOutQuery;

	UPROPERTY()
	FRsReferenceOutQuery OutQuery;
};

/** Native fixture exposing generated reference slots on multicast delegates. */
UCLASS()
class RUREAL_API URsReferenceMulticastTestOwner : public UObject
{
	GENERATED_BODY()

public:
	UPROPERTY()
	FRsReferenceMulticastNotify InValueNotify;

	UPROPERTY()
	FRsReferenceMulticastConstRefNotify ConstRefNotify;
};

/** Native fixture exposing generated reference slots on sparse delegates. */
UCLASS()
class RUREAL_API URsReferenceSparseTestOwner : public UObject
{
	GENERATED_BODY()

public:
	UPROPERTY()
	FRsReferenceSparseNotify SparseReferenceNotify;

	UPROPERTY()
	FRsReferenceSparseConstRefNotify SparseReferenceConstRefNotify;
};

/** Native fixture whose live interface slot differs from the generated expectation. */
UCLASS()
class RUREAL_API URsWrongReferenceDelegateTestOwner : public UObject
{
	GENERATED_BODY()

public:
	UPROPERTY()
	FRsWrongReferenceQuery ReferenceQuery;
};

/** Native listener used by delegate automation. */
UCLASS()
class RUREAL_API URsDelegateTestListener : public UObject
{
	GENERATED_BODY()

public:
	UFUNCTION()
	void OnTest(int32 Value);

	UPROPERTY()
	FRsContainerQuery ContainerQuery;

	UFUNCTION()
	TArray<FString> QueryContainers(const TArray<FString>& Input, UPARAM(ref) TSet<int32>& Tags, TArray<FString>& OutLabels);

	UPROPERTY()
	FRsContainerNotify ContainerNotify;

	UPROPERTY()
	FRsSparseContainerNotify SparseContainerNotify;

	UFUNCTION()
	TMap<int32, FString> EchoMap(const TMap<int32, FString>& Input);

	UFUNCTION()
	TMap<int32, FString> QueryMaps(const TMap<int32, FString>& Input,
		UPARAM(ref) TMap<int32, FString>& InOutEntries, TMap<int32, FString>& OutEntries);

	UFUNCTION()
	void OnLabels(const TArray<FString>& Labels);

	UFUNCTION()
	void OnReferences(AActor* Object, TSubclassOf<AActor> Class,
		TScriptInterface<IRsReferenceDelegateInterface> Interface);

	UFUNCTION()
	void OnReferencesConstRef(const AActor* const& Object, const TSubclassOf<AActor>& Class,
		const TScriptInterface<IRsReferenceDelegateInterface>& Interface);

	UFUNCTION()
	void OnReferencesInOut(UPARAM(ref) AActor*& Object, UPARAM(ref) TSubclassOf<AActor>& Class,
		UPARAM(ref) TScriptInterface<IRsReferenceDelegateInterface>& Interface);

	UFUNCTION()
	void OnReferencesOut(AActor*& Object, TSubclassOf<AActor>& Class,
		TScriptInterface<IRsReferenceDelegateInterface>& Interface);

	UFUNCTION()
	void OnMulticastReferences(AActor* Object, TSubclassOf<AActor> Class,
		TScriptInterface<IRsReferenceDelegateInterface> Interface);

	UFUNCTION()
	void OnMulticastConstRefReferences(const AActor* const& Object, const TSubclassOf<AActor>& Class,
		const TScriptInterface<IRsReferenceDelegateInterface>& Interface);

	UFUNCTION()
	void OnSparseReferences(AActor* Object, TSubclassOf<AActor> Class,
		TScriptInterface<IRsReferenceDelegateInterface> Interface);

	UFUNCTION()
	void OnSparseConstRefReferences(const AActor* const& Object, const TSubclassOf<AActor>& Class,
		const TScriptInterface<IRsReferenceDelegateInterface>& Interface);

	UFUNCTION()
	void OnWrongReferences(AActor* Object, TSubclassOf<AActor> Class,
		TScriptInterface<IRsOtherReferenceDelegateInterface> Interface);

	FString LastLabel;

	int32 Count = 0;
	int32 LastValue = 0;
	int32 ReferenceCount = 0;
	int32 WrongReferenceCount = 0;
	int32 ConstRefCount = 0;
	int32 InOutCount = 0;
	int32 OutCount = 0;
	int32 MulticastReferenceCount = 0;
	int32 MulticastConstRefCount = 0;
	int32 SparseReferenceCount = 0;
	int32 SparseConstRefCount = 0;
	bool bOutInputsEmpty = false;
	const AActor* LastReferenceObject = nullptr;
	UClass* LastReferenceClass = nullptr;
	UObject* LastReferenceInterface = nullptr;
	const AActor* LastInOutObject = nullptr;
	UClass* LastInOutClass = nullptr;
	UObject* LastInOutInterface = nullptr;

	UPROPERTY()
	AActor* ReplacementObject = nullptr;
	UPROPERTY()
	TSubclassOf<AActor> ReplacementClass;
	UPROPERTY()
	TScriptInterface<IRsReferenceDelegateInterface> ReplacementInterface;

#if WITH_DEV_AUTOMATION_TESTS
	virtual int32 GetFunctionCallspace(UFunction* Function, FFrame* Stack) override;
	virtual void ProcessEvent(UFunction* Function, void* Params) override;
	virtual bool CallRemoteFunction(UFunction* Function, void* Params, struct FOutParmRec* OutParms, FFrame* Stack) override;

	UFunction* RpcProbeFunction = nullptr;
	FSimpleDelegate OnRpcProbeCallspace;
	int32 RpcProbeLocalDispatches = 0;
	int32 RpcProbeRemoteDispatches = 0;
#endif
};
