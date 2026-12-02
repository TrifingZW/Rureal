#include "K2Node_RsCancellableAsyncAction.h"

#include "Async/RurealAsyncActions.h"

URsK2NodeCancellableAsyncAction::URsK2NodeCancellableAsyncAction()
{
	ProxyActivateFunctionName = GET_FUNCTION_NAME_CHECKED(URurealCancellableAsyncAction, Activate);
	ProxyFactoryClass = URurealCancellableAsyncAction::StaticClass();
	ProxyClass = URurealCancellableAsyncAction::StaticClass();
}
