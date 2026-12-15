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
	// Snapshot both maps: callbacks may reenter the host and mutate them.
	TArray<TPair<uint64, void*>> StorageSnapshot;
	StorageSnapshot.Reserve(StorageById.Num());
	for (const TPair<uint64, void*>& Pair : StorageById)
	{
		StorageSnapshot.Emplace(Pair);
	}
	StorageById.Empty();
	const TArray<FDeletionCallback> Snapshot = DeletionCallbacks;
	DeletionCallbacks.Reset();
	for (const TPair<uint64, void*>& Pair : StorageSnapshot)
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
	const FUObjectItem* Item = Index > 0 ? GUObjectArray.IndexToObject(Index) : nullptr;
	const int32 Serial = Item != nullptr ? Item->GetSerialNumber() : 0;
	if (Serial == 0)
	{
		return;
	}
	const uint64 ObjectId = (static_cast<uint64>(static_cast<uint32>(Serial)) << 32)
		| static_cast<uint32>(Index);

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
