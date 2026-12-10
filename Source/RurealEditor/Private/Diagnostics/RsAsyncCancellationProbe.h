#pragma once

#include "Async/RurealAsyncActions.h"
#include "RsAsyncCancellationProbe.generated.h"

UCLASS(Blueprintable, Transient)
class URsAsyncCancellationProbe : public URurealCancellableAsyncAction
{
	GENERATED_BODY()

public:
	// The fixture registers directly without creating an editor world.
	using UBlueprintAsyncActionBase::RegisterWithGameInstance;

	UFUNCTION(BlueprintCallable, Category = "Rureal|Tests")
	void RecordCancellationAndReenter();

	int32 CancellationCount = 0;
	bool bBroadcastAllowedDuringCancellation = false;
};
