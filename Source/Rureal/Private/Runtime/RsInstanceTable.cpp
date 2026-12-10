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
	// Copy: callbacks may unregister themselves through the host.
	const TArray<FDeletionCallback> Snapshot = DeletionCallbacks;
	for (const TPair<uint64, void*>& Pair : StorageById)
	{
		for (const FDeletionCallback& Callback : Snapshot)
		{
			Callback.Function(Pair.Key, Pair.Value);
		}
	}

	StorageById.Empty();
	DeletionCallbacks.Reset();
}

void FRsInstanceTable::RegisterDeletionCallback(FOnObjectDeletedFn Callback, uint64 EntryId)
{
	// A duplicate (function, entry) pair must not transfer ownership of a live registration.
	if (Callback != nullptr && !DeletionCallbacks.ContainsByPredicate([Callback, EntryId](const FDeletionCallback& Registered)
		{ return Registered.Function == Callback && Registered.EntryId == EntryId; }))
	{
		DeletionCallbacks.Add(FDeletionCallback{Callback, EntryId});
	}
}

void FRsInstanceTable::UnregisterDeletionCallback(FOnObjectDeletedFn Callback, uint64 EntryId)
{
	DeletionCallbacks.RemoveAll([Callback, EntryId](const FDeletionCallback& Registered)
		{ return Registered.Function == Callback && Registered.EntryId == EntryId; });
}

void FRsInstanceTable::RemoveEntryDeletionCallbacks(uint64 EntryId)
{
	if (EntryId != 0)
	{
		DeletionCallbacks.RemoveAll([EntryId](const FDeletionCallback& Registered)
			{ return Registered.EntryId == EntryId; });
	}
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

	const TArray<FDeletionCallback> Snapshot = DeletionCallbacks;
	for (const FDeletionCallback& Callback : Snapshot)
	{
		Callback.Function(ObjectId, Storage);
	}
}

void FRsInstanceTable::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
	StorageById.Empty();
	DeletionCallbacks.Reset();
}
