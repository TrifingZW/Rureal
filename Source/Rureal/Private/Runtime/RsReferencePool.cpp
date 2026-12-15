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
	Entries.Empty();
}

uint64 FRsReferencePool::RegisterObject(UObject* Object)
{
	if (Object == nullptr)
	{
		return 0;
	}

	const uint64 ObjectId = Rureal::Interop::MakeObjectId(Object);
	FEntry& Entry = Entries.FindOrAdd(ObjectId);
	Entry.Object = Object;
	return ObjectId;
}

UObject* FRsReferencePool::FindObject(uint64 ObjectId) const
{
	const FEntry* Entry = Entries.Find(ObjectId);
	return Entry != nullptr ? Entry->Object : nullptr;
}

bool FRsReferencePool::AddStrong(uint64 ObjectId)
{
	FEntry* Entry = Entries.Find(ObjectId);
	if (Entry == nullptr || Entry->Object == nullptr)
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
	return Entry != nullptr && ::IsValid(Entry->Object);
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
		if (Pair.Value.StrongCount > 0 && Pair.Value.Object != nullptr)
		{
			Collector.AddReferencedObject(Pair.Value.Object);
		}
	}
}

FString FRsReferencePool::GetReferencerName() const
{
	return TEXT("FRsReferencePool");
}

void FRsReferencePool::NotifyUObjectDeleted(const UObjectBase* Object, int32 Index)
{
	// 删除通知不得为未固定序列号的对象新建弱引用身份。
	const FUObjectItem* Item = Index > 0 ? GUObjectArray.IndexToObject(Index) : nullptr;
	const int32 Serial = Item != nullptr ? Item->GetSerialNumber() : 0;
	if (Serial == 0)
	{
		return;
	}
	// 并行清扫可能已将槽位交给新对象；迟到通知不得移除新对象的条目。
	if (const UObjectBase* Occupant = Item->GetObject(); Occupant != nullptr && Occupant != Object)
	{
		return;
	}
	const uint64 ObjectId = (static_cast<uint64>(static_cast<uint32>(Serial)) << 32)
		| static_cast<uint32>(Index);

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
	Entries.Remove(ObjectId);
}

void FRsReferencePool::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
	PendingDeletions.Empty();
	Entries.Empty();
}
