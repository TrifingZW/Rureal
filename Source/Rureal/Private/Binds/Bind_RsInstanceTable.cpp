#include "RsBindsRegistry.h"

#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsInstanceTable.h"
#include "Runtime/RsRuntimeHost.h"

DECLARE_RUREAL_BINDER(Bind_RsInstanceTable)
{
	void RegisterDeletionCallback(void* Callback)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		if (Host == nullptr)
		{
			return;
		}

		Host->GetInstanceTable().RegisterDeletionCallback(reinterpret_cast<FRsInstanceTable::FOnObjectDeletedFn>(Callback));
	}

	void UnregisterDeletionCallback(void* Callback)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		if (Host == nullptr)
		{
			return;
		}

		Host->GetInstanceTable().UnregisterDeletionCallback(reinterpret_cast<FRsInstanceTable::FOnObjectDeletedFn>(Callback));
	}

	bool Attach(uint64 ObjectId, void* Storage)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->GetInstanceTable().Attach(ObjectId, Storage);
	}

	void* Detach(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->GetInstanceTable().Detach(ObjectId) : nullptr;
	}

	void* Find(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->GetInstanceTable().Find(ObjectId) : nullptr;
	}

	BIND_RUREAL_FUNCTION(RegisterDeletionCallback)
	BIND_RUREAL_FUNCTION(UnregisterDeletionCallback)
	BIND_RUREAL_FUNCTION(Attach)
	BIND_RUREAL_FUNCTION(Detach)
	BIND_RUREAL_FUNCTION(Find)
}
