#include "Runtime/RsInstanceTable.h"

#include "Runtime/RsObjectId.h"

#include "UObject/UObjectArray.h"

FRsInstanceTable::FRsInstanceTable() = default;

FRsInstanceTable::~FRsInstanceTable()
{
	Shutdown();
}

void FRsInstanceTable::Initialize()
{
	if (bInitialized)
	{
		return;
	}

	GUObjectArray.AddUObjectDeleteListener(this);
	bInitialized = true;
}

void FRsInstanceTable::Shutdown()
{
	if (!bInitialized)
	{
		return;
	}

	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;

	// 模块注销回调之前，先让每个仍存活的存储条目完成析构。
	for (const TPair<uint64, void*>& Pair : StorageById)
	{
		for (FOnObjectDeletedFn Callback : DeletionCallbacks)
		{
			if (Callback != nullptr)
			{
				Callback(Pair.Key, Pair.Value);
			}
		}
	}

	StorageById.Empty();
	DeletionCallbacks.Reset();
}

void FRsInstanceTable::RegisterDeletionCallback(FOnObjectDeletedFn Callback)
{
	if (Callback != nullptr && !DeletionCallbacks.Contains(Callback))
	{
		DeletionCallbacks.Add(Callback);
	}
}

void FRsInstanceTable::UnregisterDeletionCallback(FOnObjectDeletedFn Callback)
{
	DeletionCallbacks.Remove(Callback);
}

bool FRsInstanceTable::Attach(uint64 ObjectId, void* Storage)
{
	if (ObjectId == 0 || Storage == nullptr)
	{
		return false;
	}

	StorageById.Add(ObjectId, Storage);
	return true;
}

void* FRsInstanceTable::Detach(uint64 ObjectId)
{
	void* Storage = nullptr;
	StorageById.RemoveAndCopyValue(ObjectId, Storage);
	return Storage;
}

void* FRsInstanceTable::Find(uint64 ObjectId) const
{
	void* const* Storage = StorageById.Find(ObjectId);
	return Storage != nullptr ? *Storage : nullptr;
}

int32 FRsInstanceTable::Num() const
{
	return StorageById.Num();
}

void FRsInstanceTable::NotifyUObjectDeleted(const UObjectBase* Object, int32 Index)
{
	const uint64 ObjectId = Rureal::Interop::MakeObjectIdFromIndex(Index);

	void* Storage = nullptr;
	if (!StorageById.RemoveAndCopyValue(ObjectId, Storage))
	{
		return;
	}

	for (FOnObjectDeletedFn Callback : DeletionCallbacks)
	{
		if (Callback != nullptr)
		{
			Callback(ObjectId, Storage);
		}
	}
}

void FRsInstanceTable::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
	StorageById.Empty();
	DeletionCallbacks.Reset();
}
