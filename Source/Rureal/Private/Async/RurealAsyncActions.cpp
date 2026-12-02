#include "Async/RurealAsyncActions.h"

void URurealAsyncActionBase::Activate()
{
	Super::Activate();
	ReceiveActivate();
}

void URurealCancellableAsyncAction::Activate()
{
	Super::Activate();
	ReceiveActivate();
}

void URurealCancellableAsyncAction::Cancel()
{
	Super::Cancel();
	ReceiveCancel();
}
