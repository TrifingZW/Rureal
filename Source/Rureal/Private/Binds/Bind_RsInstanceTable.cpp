#include "RsKeyedBinding.h"

#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsInstanceTable.h"
#include "Runtime/RsRuntimeHost.h"

DECLARE_RUREAL_BINDER(Bind_RsInstanceTable)
{
	void RegisterDeletionCallback(void* Callback)
	{
		if (!IsInGameThread())
		{
			return;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		if (Host == nullptr)
		{
			return;
		}

		Host->RegisterInstanceDeletionCallback(reinterpret_cast<FRsInstanceTable::FOnObjectDeletedFn>(Callback));
	}

	void UnregisterDeletionCallback(void* Callback)
	{
		if (!IsInGameThread())
		{
			return;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		if (Host == nullptr)
		{
			return;
		}

		Host->UnregisterInstanceDeletionCallback(reinterpret_cast<FRsInstanceTable::FOnObjectDeletedFn>(Callback));
	}

	bool Attach(uint64 ObjectId, void* Storage)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->GetInstanceTable().Attach(ObjectId, Storage);
	}

	void* Detach(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->GetInstanceTable().Detach(ObjectId) : nullptr;
	}

	void* Find(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->GetInstanceTable().Find(ObjectId) : nullptr;
	}

#include "../../../../Rust/crates/rureal-core/reflection_bindings_instance_table.inl"
}
