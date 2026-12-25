#include "RsKeyedBinding.h"

#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsReferencePool.h"
#include "Runtime/RsRuntimeHost.h"

DECLARE_RUREAL_BINDER(Bind_FReferencePool)
{
	bool AddStrong(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		if (Host == nullptr)
		{
			return false;
		}

		UObject* Object = Host->ResolveObjectId(ObjectId);
		if (!IsValid(Object))
		{
			return false;
		}

		Host->GetReferencePool().RegisterObject(Object);
		return Host->GetReferencePool().AddStrong(ObjectId);
	}

	bool ReleaseStrong(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->GetReferencePool().ReleaseStrong(ObjectId);
	}

	bool IsObjectValid(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->GetReferencePool().IsObjectValid(ObjectId);
	}

	bool IsObjectAlive(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && ::IsValid(Host->ResolveObjectId(ObjectId));
	}

#include "../../../../Rust/crates/rureal-core/reflection_bindings_reference_pool.inl"
#include "../../../../Rust/crates/rureal-core/keyed_bindings_freferencepool.inl"
}
