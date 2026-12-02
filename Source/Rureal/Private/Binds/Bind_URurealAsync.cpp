#include "RsBindsRegistry.h"

#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsRuntimeHost.h"

#include "Engine/CancellableAsyncAction.h"
#include "Kismet/BlueprintAsyncActionBase.h"

namespace RurealAsync
{
	/** 将对象 id 解析为存活对象。 */
	UObject* ResolveObject(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
	}
}

DECLARE_RUREAL_BINDER(Bind_URurealAsync)
{
	bool RegisterWithGameInstance(uint64 ActionId, uint64 WorldContextId)
	{
		UBlueprintAsyncActionBase* Action = Cast<UBlueprintAsyncActionBase>(RurealAsync::ResolveObject(ActionId));
		UObject* WorldContext = RurealAsync::ResolveObject(WorldContextId);
		if (Action == nullptr || WorldContext == nullptr)
		{
			return false;
		}

		Action->RegisterWithGameInstance(WorldContext);
		return true;
	}

	bool SetReadyToDestroy(uint64 ActionId)
	{
		UBlueprintAsyncActionBase* Action = Cast<UBlueprintAsyncActionBase>(RurealAsync::ResolveObject(ActionId));
		if (Action == nullptr)
		{
			return false;
		}

		Action->SetReadyToDestroy();
		return true;
	}

	bool Cancel(uint64 ActionId)
	{
		UCancellableAsyncAction* Action = Cast<UCancellableAsyncAction>(RurealAsync::ResolveObject(ActionId));
		if (Action == nullptr)
		{
			return false;
		}

		Action->Cancel();
		return true;
	}

	bool IsActive(uint64 ActionId)
	{
		const UCancellableAsyncAction* Action = Cast<UCancellableAsyncAction>(RurealAsync::ResolveObject(ActionId));
		return Action != nullptr && Action->IsActive();
	}

	BIND_RUREAL_FUNCTION(RegisterWithGameInstance)
	BIND_RUREAL_FUNCTION(SetReadyToDestroy)
	BIND_RUREAL_FUNCTION(Cancel)
	BIND_RUREAL_FUNCTION(IsActive)
}
