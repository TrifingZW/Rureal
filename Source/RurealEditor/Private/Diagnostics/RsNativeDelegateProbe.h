#pragma once

#include "CoreMinimal.h"
#include "UObject/Object.h"
#include "UObject/SparseDelegate.h"
#include "RsNativeDelegateProbe.generated.h"

DECLARE_DYNAMIC_DELEGATE(FRsNativeSingleSignal);
DECLARE_DYNAMIC_MULTICAST_DELEGATE(FRsNativeInlineSignal);

class URsNativeDelegateProbe;
DECLARE_DYNAMIC_MULTICAST_SPARSE_DELEGATE(FRsNativeSparseSignal, URsNativeDelegateProbe, SparseSignal);

struct FRsNativeDelegateCalls
{
	int32 Primary = 0;
	int32 Alternate = 0;
};

UCLASS(Transient)
class URsNativeDelegateProbe : public UObject
{
	GENERATED_BODY()

public:
	UPROPERTY()
	FRsNativeSingleSignal SingleSignal;

	UPROPERTY()
	FRsNativeInlineSignal InlineSignal;

	UPROPERTY()
	FRsNativeSparseSignal SparseSignal;

	// Tests can retain the observations without keeping the target UObject alive.
	TSharedRef<FRsNativeDelegateCalls> Calls = MakeShared<FRsNativeDelegateCalls>();

	UFUNCTION()
	void OnPrimary() { ++Calls->Primary; }

	UFUNCTION()
	void OnAlternate() { ++Calls->Alternate; }

	UFUNCTION()
	int32 QueryCount() const { return Calls->Primary; }
};
