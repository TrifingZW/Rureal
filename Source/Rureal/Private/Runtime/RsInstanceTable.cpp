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

	// 监听器注册之前不可能收到删除通知；清掉上一轮可能遗留的 id。
	PendingDeletions.Empty();
	TrackedIds.Reset();
	GUObjectArray.AddUObjectDeleteListener(this);
	bInitialized = true;
}

void FRsInstanceTable::Shutdown()
{
	if (!bInitialized)
	{
		return;
	}

	// 对象数组的监听器锁保证：移除返回后不再有通知在执行或入队。
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;

	// 排队的 id 属于即将注销的回调，不能留到下一次 Initialize。
	PendingDeletions.Empty();
	TrackedIds.Reset();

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

	int32 Index = 0;
	int32 Serial = 0;
	if (Rureal::Interop::DecodeObjectId(ObjectId, Index, Serial))
	{
		TrackedIds.Track(nullptr, Index, ObjectId);
	}
	StorageById.Add(ObjectId, Storage);
	return true;
}

void* FRsInstanceTable::Detach(uint64 ObjectId)
{
	void* Storage = nullptr;
	StorageById.RemoveAndCopyValue(ObjectId, Storage);
	TrackedIds.Untrack(ObjectId);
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
	uint64 ObjectId = TrackedIds.Take(Object, Index);
	if (ObjectId == 0)
	{
		// UE 5.8 在通知删除监听器前清零槽位序列号；未跟踪对象仅保留存活槽位回退路径。
		const FUObjectItem* Item = Index > 0 ? GUObjectArray.IndexToObject(Index) : nullptr;
		const int32 Serial = Item != nullptr ? Item->GetSerialNumber() : 0;
		if (Serial == 0)
		{
			return;
		}
		if (const UObjectBase* Occupant = Item->GetObject(); Occupant != nullptr && Occupant != Object)
		{
			return;
		}
		ObjectId = (static_cast<uint64>(static_cast<uint32>(Serial)) << 32)
			| static_cast<uint32>(Index);
	}

	if (!IsInGameThread())
	{
		// 存储、回调列表和 Rust 删除回调均由游戏线程独占；清扫线程只入队。
		// 按 id 幂等，重复排队或排队后又同步处理都不会二次调用回调。
		PendingDeletions.Enqueue(ObjectId);
		return;
	}

	ProcessDeletion(ObjectId);
}

void FRsInstanceTable::DrainDeletions()
{
	if (!IsInGameThread())
	{
		return;
	}

	uint64 ObjectId = 0;
	while (PendingDeletions.Dequeue(ObjectId))
	{
		ProcessDeletion(ObjectId);
	}
}

void FRsInstanceTable::ProcessDeletion(uint64 ObjectId)
{
	check(IsInGameThread());
	TrackedIds.Untrack(ObjectId);

	void* Storage = nullptr;
	if (!StorageById.RemoveAndCopyValue(ObjectId, Storage) || Storage == nullptr)
	{
		return;
	}

	// 先拷贝再调用：回调可能注册/注销回调，或触发同一表的另一次删除。
	TArray<FDeletionCallback> Snapshot;
	if (DeletionCallbacks.Num() > 0)
	{
		Snapshot = DeletionCallbacks;
	}
	for (const FDeletionCallback& Callback : Snapshot)
	{
		Callback.Function(ObjectId, Storage);
	}
}

void FRsInstanceTable::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
	// 引擎关闭后不会再排空；丢弃排队 id 以免注销回调后仍被引用。
	PendingDeletions.Empty();
	TrackedIds.Reset();
	StorageById.Empty();
	DeletionCallbacks.Reset();
}
