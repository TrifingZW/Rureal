#include "Runtime/RsInstanceTable.h"
#include "Runtime/RsReferencePool.h"

// These test cases use EngineFilter + EditorContext, so they never run as game-context
// automation. The worker-thread cases call the listener directly, which off the game thread
// only enqueues an id; nothing off-thread touches the tables or invokes a delete callback.
#if WITH_DEV_AUTOMATION_TESTS

#include "Async/Async.h"
#include "Engine/DataTable.h"
#include "Misc/AutomationTest.h"
#include "Runtime/RsObjectId.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"

#include <atomic>

namespace
{
	struct FDeferredDeletionProbe
	{
		std::atomic<int32> Calls{0};
		std::atomic<bool> bLastCallOnGameThread{false};
	};

	void OnDeferredProbeDeleted(uint64, void* Storage)
	{
		FDeferredDeletionProbe& Probe = *static_cast<FDeferredDeletionProbe*>(Storage);
		Probe.bLastCallOnGameThread.store(IsInGameThread());
		++Probe.Calls;
	}

	struct FReentrantDeletionProbe
	{
		FRsInstanceTable* Table = nullptr;
		UObject* NestedObject = nullptr;
		uint64 NestedObjectId = 0;
		int32 PrimaryCalls = 0;
		int32 RemovedCalls = 0;
		int32 AddedCalls = 0;
	};

	void OnRemovedReentrantDeleted(uint64, void* Storage);
	void OnAddedReentrantDeleted(uint64, void* Storage);

	void OnPrimaryReentrantDeleted(uint64 ObjectId, void* Storage)
	{
		FReentrantDeletionProbe& Probe = *static_cast<FReentrantDeletionProbe*>(Storage);
		++Probe.PrimaryCalls;

		// Mutate the live callback list while it is being dispatched.
		Probe.Table->UnregisterDeletionCallback(OnRemovedReentrantDeleted);
		Probe.Table->RegisterDeletionCallback(OnAddedReentrantDeleted);

		// Re-enter the table synchronously for a different object.
		if (Probe.NestedObject != nullptr && ObjectId != Probe.NestedObjectId)
		{
			Probe.Table->NotifyUObjectDeleted(Probe.NestedObject, Probe.NestedObject->GetUniqueID());
		}
	}

	void OnRemovedReentrantDeleted(uint64, void* Storage)
	{
		++static_cast<FReentrantDeletionProbe*>(Storage)->RemovedCalls;
	}

	void OnAddedReentrantDeleted(uint64, void* Storage)
	{
		++static_cast<FReentrantDeletionProbe*>(Storage)->AddedCalls;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsInstanceTableDeferredDeletionTest, "Rureal.Runtime.InstanceTableDeferredDeletion",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInstanceTableDeferredDeletionTest::RunTest(const FString& Parameters)
{
	FRsInstanceTable Table;
	UDataTable* const Object = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 ObjectId = Rureal::Interop::MakeObjectId(Object);
	const int32 Index = Object != nullptr ? Object->GetUniqueID() : 0;
	if (!TestTrue(TEXT("Probe has a valid object ID"), ObjectId != 0 && Index > 0))
	{
		return false;
	}

	FDeferredDeletionProbe Probe;
	if (!TestTrue(TEXT("Probe storage attached"), Table.Attach(ObjectId, &Probe)))
	{
		return false;
	}
	Table.RegisterDeletionCallback(OnDeferredProbeDeleted);

	// Mimic a parallel GC sweep thread; the game thread stays blocked in Wait().
	Async(EAsyncExecution::Thread, [&Table, Object, Index]
	{
		Table.NotifyUObjectDeleted(Object, Index);
	}).Wait();

	TestTrue(TEXT("Storage stays until the game thread drains"), Table.Find(ObjectId) == static_cast<void*>(&Probe));
	TestEqual(TEXT("Sweep thread never invokes the delete callback"), Probe.Calls.load(), 0);

	Table.DrainDeletions();
	TestTrue(TEXT("Drain removes the storage"), Table.Find(ObjectId) == nullptr);
	TestEqual(TEXT("Callback ran exactly once"), Probe.Calls.load(), 1);
	TestTrue(TEXT("Callback ran on the game thread"), Probe.bLastCallOnGameThread.load());

	Table.DrainDeletions();
	TestEqual(TEXT("A duplicate drain does not re-fire the callback"), Probe.Calls.load(), 1);

	// Game-thread direct notifications still process synchronously.
	FDeferredDeletionProbe DirectProbe;
	if (!TestTrue(TEXT("Direct storage attached"), Table.Attach(ObjectId, &DirectProbe)))
	{
		return false;
	}
	Table.NotifyUObjectDeleted(Object, Index);
	TestTrue(TEXT("Game-thread notification removes storage immediately"), Table.Find(ObjectId) == nullptr);
	TestEqual(TEXT("Game-thread notification invokes the callback immediately"), DirectProbe.Calls.load(), 1);

	Table.UnregisterDeletionCallback(OnDeferredProbeDeleted);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsInstanceTableReentrantDeletionTest, "Rureal.Runtime.InstanceTableReentrantDeletion",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInstanceTableReentrantDeletionTest::RunTest(const FString& Parameters)
{
	FRsInstanceTable Table;
	UDataTable* const Outer = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	UDataTable* const Nested = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 OuterId = Rureal::Interop::MakeObjectId(Outer);
	const uint64 NestedId = Rureal::Interop::MakeObjectId(Nested);
	if (!TestTrue(TEXT("Both probes have distinct ids"), OuterId != 0 && NestedId != 0 && OuterId != NestedId))
	{
		return false;
	}

	FReentrantDeletionProbe Probe;
	Probe.Table = &Table;
	Probe.NestedObject = Nested;
	Probe.NestedObjectId = NestedId;
	if (!TestTrue(TEXT("Outer storage attached"), Table.Attach(OuterId, &Probe))
		|| !TestTrue(TEXT("Nested storage attached"), Table.Attach(NestedId, &Probe)))
	{
		return false;
	}
	Table.RegisterDeletionCallback(OnPrimaryReentrantDeleted);
	Table.RegisterDeletionCallback(OnRemovedReentrantDeleted);

	Table.NotifyUObjectDeleted(Outer, Outer->GetUniqueID());

	TestEqual(TEXT("Primary callback handled the outer and nested deletions"), Probe.PrimaryCalls, 2);
	TestEqual(TEXT("A callback removed mid-dispatch completes the current dispatch"), Probe.RemovedCalls, 1);
	TestEqual(TEXT("A callback added mid-dispatch receives the nested deletion"), Probe.AddedCalls, 1);
	TestTrue(TEXT("Storage was removed before callbacks ran"),
		Table.Find(OuterId) == nullptr && Table.Find(NestedId) == nullptr);

	// The mutation persists for later deletions: removed stays removed, added stays added.
	Probe.NestedObject = nullptr;
	UDataTable* const Third = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 ThirdId = Rureal::Interop::MakeObjectId(Third);
	if (!TestTrue(TEXT("Third storage attached"), Table.Attach(ThirdId, &Probe)))
	{
		return false;
	}
	Table.NotifyUObjectDeleted(Third, Third->GetUniqueID());

	TestEqual(TEXT("Primary still handles later deletions"), Probe.PrimaryCalls, 3);
	TestEqual(TEXT("The removed callback stays removed"), Probe.RemovedCalls, 1);
	TestEqual(TEXT("The added callback stays registered"), Probe.AddedCalls, 2);
	TestEqual(TEXT("No storage is left behind"), Table.Num(), 0);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsReferencePoolDeferredDeletionTest, "Rureal.Runtime.ReferencePoolDeferredDeletion",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsReferencePoolDeferredDeletionTest::RunTest(const FString& Parameters)
{
	FRsReferencePool Pool;
	UDataTable* const Object = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 ObjectId = Pool.RegisterObject(Object);
	const int32 Index = Object != nullptr ? Object->GetUniqueID() : 0;
	if (!TestTrue(TEXT("Object registered"), ObjectId != 0 && Index > 0 && Pool.HasEntry(ObjectId)))
	{
		return false;
	}

	Async(EAsyncExecution::Thread, [&Pool, Object, Index]
	{
		Pool.NotifyUObjectDeleted(Object, Index);
	}).Wait();

	TestTrue(TEXT("Pool entry survives the sweep thread"), Pool.HasEntry(ObjectId));
	Pool.DrainDeletions();
	TestFalse(TEXT("Drain removes the pool entry"), Pool.HasEntry(ObjectId));

	Pool.DrainDeletions();
	TestFalse(TEXT("A duplicate drain is idempotent"), Pool.HasEntry(ObjectId));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsDeferredDeletionSerialResetTest, "Rureal.Runtime.DeferredDeletionSerialReset",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsDeferredDeletionSerialResetTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	UDataTable* const TableObject = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 TableObjectId = Rureal::Interop::MakeObjectId(TableObject);
	const int32 TableIndex = TableObject != nullptr ? TableObject->GetUniqueID() : 0;
	FUObjectItem* const TableItem = TableIndex > 0 ? GUObjectArray.IndexToObject(TableIndex) : nullptr;
	if (!TestTrue(TEXT("Table object has a locked serial"),
		TableObjectId != 0 && TableIndex > 0 && TableItem != nullptr && TableItem->GetSerialNumber() != 0))
	{
		return false;
	}
	const int32 TableSerial = TableItem->GetSerialNumber();

	// UE 5.8 ConditionalFinishDestroy resets the slot serial before notifying listeners.
	FRsInstanceTable Table;
	FDeferredDeletionProbe Probe;
	Table.RegisterDeletionCallback(OnDeferredProbeDeleted);
	Table.Attach(TableObjectId, &Probe);
	TableItem->SerialNumber = 0;
	Table.NotifyUObjectDeleted(TableObject, TableIndex);
	TestTrue(TEXT("Serial reset still removes table storage"), Table.Find(TableObjectId) == nullptr);
	TestEqual(TEXT("Serial reset still invokes table callback"), Probe.Calls.load(), 1);
	TableItem->SerialNumber = TableSerial;

	FRsReferencePool Pool;
	UDataTable* const PoolObject = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 PoolObjectId = Pool.RegisterObject(PoolObject);
	const int32 PoolIndex = PoolObject != nullptr ? PoolObject->GetUniqueID() : 0;
	FUObjectItem* const PoolItem = PoolIndex > 0 ? GUObjectArray.IndexToObject(PoolIndex) : nullptr;
	if (!TestTrue(TEXT("Pool object has a locked serial"),
		PoolObjectId != 0 && PoolIndex > 0 && PoolItem != nullptr && PoolItem->GetSerialNumber() != 0))
	{
		return false;
	}
	const int32 PoolSerial = PoolItem->GetSerialNumber();
	PoolItem->SerialNumber = 0;
	Async(EAsyncExecution::Thread, [&Pool, PoolObject, PoolIndex]
	{
		Pool.NotifyUObjectDeleted(PoolObject, PoolIndex);
	}).Wait();
	TestTrue(TEXT("Serial reset still queues worker deletion"), Pool.HasEntry(PoolObjectId));
	Pool.DrainDeletions();
	TestFalse(TEXT("Serial reset drain removes pool entry"), Pool.HasEntry(PoolObjectId));
	PoolItem->SerialNumber = PoolSerial;
	TestNull(TEXT("Removed pool entry no longer resolves"), Pool.FindObject(PoolObjectId));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS
