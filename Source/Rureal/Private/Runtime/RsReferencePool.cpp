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

	GUObjectArray.AddUObjectDeleteListener(this);
	bInitialized = true;
}

void FRsReferencePool::Shutdown()
{
	if (!bInitialized)
	{
		return;
	}

	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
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
	const FUObjectItem* Item = Index > 0 ? GUObjectArray.IndexToObject(Index) : nullptr;
	const int32 Serial = Item != nullptr ? Item->GetSerialNumber() : 0;
	if (Serial == 0)
	{
		return;
	}
	const uint64 ObjectId = (static_cast<uint64>(static_cast<uint32>(Serial)) << 32)
		| static_cast<uint32>(Index);
	Entries.Remove(ObjectId);
}

void FRsReferencePool::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
	bInitialized = false;
	Entries.Empty();
}
