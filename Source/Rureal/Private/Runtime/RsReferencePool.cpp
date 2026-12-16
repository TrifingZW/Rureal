#include "Runtime/RsReferencePool.h"

#include "Runtime/RsObjectId.h"

#include "UObject/Object.h"
#include "UObject/UObjectArray.h"
#include "UObject/UObjectGlobals.h"

FRsReferencePool::FRsReferencePool() = default;

FRsReferencePool::~FRsReferencePool()
{
	Shutdown();
}

void FRsReferencePool::Initialize()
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

void FRsReferencePool::Shutdown()
{
	if (!bInitialized)
	{
		return;
	}

	// 对象数组的监听器锁保证：移除返回后不再有通知在执行或入队。
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
	PendingDeletions.Empty();
	TrackedIds.Reset();
	Entries.Empty();
}

uint64 FRsReferencePool::RegisterObject(UObject* Object)
{
	if (Object == nullptr)
	{
		return 0;
	}

	const uint64 ObjectId = Rureal::Interop::MakeObjectId(Object);
	TrackedIds.Track(Object, Object->GetUniqueID(), ObjectId);
	FEntry& Entry = Entries.FindOrAdd(ObjectId);
	Entry.Object = Object;
	return ObjectId;
}

UObject* FRsReferencePool::FindObject(uint64 ObjectId) const
{
	const FEntry* Entry = Entries.Find(ObjectId);
	return Entry != nullptr ? Entry->Object.Get() : nullptr;
}

bool FRsReferencePool::AddStrong(uint64 ObjectId)
{
	FEntry* Entry = Entries.Find(ObjectId);
	if (Entry == nullptr || Entry->Object.Get() == nullptr)
	{
		return false;
	}

	++Entry->StrongCount;
	return true;
}

bool FRsReferencePool::ReleaseStrong(uint64 ObjectId)
{
	FEntry* Entry = Entries.Find(ObjectId);
	if (Entry == nullptr)
	{
		return false;
	}

	if (Entry->StrongCount > 0)
	{
		--Entry->StrongCount;
	}

	return true;
}

bool FRsReferencePool::IsObjectValid(uint64 ObjectId) const
{
	const FEntry* Entry = Entries.Find(ObjectId);
	return Entry != nullptr && ::IsValid(Entry->Object.Get());
}

bool FRsReferencePool::HasEntry(uint64 ObjectId) const
{
	return Entries.Contains(ObjectId);
}

int32 FRsReferencePool::GetStrongCount(uint64 ObjectId) const
{
	const FEntry* Entry = Entries.Find(ObjectId);
	return Entry != nullptr ? Entry->StrongCount : 0;
}

int32 FRsReferencePool::Num() const
{
	return Entries.Num();
}

void FRsReferencePool::AddReferencedObjects(FReferenceCollector& Collector)
{
	for (TPair<uint64, FEntry>& Pair : Entries)
	{
		if (Pair.Value.StrongCount > 0)
		{
			TObjectPtr<UObject> Object = Pair.Value.Object.Get();
			if (Object != nullptr)
			{
				Collector.AddReferencedObject(Object);
			}
		}
	}
}

FString FRsReferencePool::GetReferencerName() const
{
	return TEXT("FRsReferencePool");
}

void FRsReferencePool::NotifyUObjectDeleted(const UObjectBase* Object, int32 Index)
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
		// Entries 由游戏线程独占（包括 GC 标记阶段的 AddReferencedObjects）。
		PendingDeletions.Enqueue(ObjectId);
		return;
	}

	ProcessDeletion(ObjectId);
}

void FRsReferencePool::DrainDeletions()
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

void FRsReferencePool::ProcessDeletion(uint64 ObjectId)
{
	check(IsInGameThread());
	TrackedIds.Untrack(ObjectId);
	Entries.Remove(ObjectId);
}

void FRsReferencePool::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
	PendingDeletions.Empty();
	TrackedIds.Reset();
	Entries.Empty();
}
