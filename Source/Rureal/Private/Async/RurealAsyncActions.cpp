#include "Async/RurealAsyncActions.h"

void URurealAsyncActionBase::Activate()
{
	if (HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject) || IsUnreachable())
	{
		Super::Activate();
		return;
	}

	Super::Activate();
	ReceiveActivate();
}

void URurealCancellableAsyncAction::Activate()
{
	if (HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject) || IsUnreachable())
	{
		Super::Activate();
		return;
	}

	Super::Activate();
	ReceiveActivate();
}

void URurealCancellableAsyncAction::Cancel()
{
	if (bHasCancelled || HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject) || IsUnreachable())
	{
		Super::Cancel();
		return;
	}

	// Mark cancellation before cleanup and script dispatch: ReceiveCancel can call Cancel again.
	bHasCancelled = true;
	Super::Cancel();
	ReceiveCancel();
}
