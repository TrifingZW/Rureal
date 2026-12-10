#include "Runtime/RsRuntimeHost.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/DataTable.h"

#include "Misc/AutomationTest.h"
#include "Runtime/RsObjectId.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"

namespace
{
	struct FEntryListenerProbe
	{
		int32 Earlier = 0;
		int32 Failed = 0;
		int32 Native = 0;
	};

	void OnEarlierEntryObjectDeleted(uint64, void* Storage)
	{
		++static_cast<FEntryListenerProbe*>(Storage)->Earlier;
	}

	void OnFailedEntryObjectDeleted(uint64, void* Storage)
	{
		++static_cast<FEntryListenerProbe*>(Storage)->Failed;
	}

	void OnNativeEntryObjectDeleted(uint64, void* Storage)
	{
		++static_cast<FEntryListenerProbe*>(Storage)->Native;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFailedEntryListenersTest, "Rureal.Runtime.FailedEntryListeners",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFailedEntryListenersTest::RunTest(const FString& Parameters)
{
	using Rureal::Interop::EResult;
	const int32 Ok = static_cast<int32>(EResult::Ok);
	const int32 Failure = static_cast<int32>(EResult::RegistrationFailed);
	FRurealRuntimeHost Host;
	FRsInstanceTable& Table = Host.GetInstanceTable();
	UObject* const Object = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 ObjectId = Rureal::Interop::MakeObjectId(Object);
	if (!TestTrue(TEXT("Probe has a valid object ID"), ObjectId != 0))
	{
		return false;
	}
	// Exercise the real notification path without collecting objects in the editor.
	const auto Notify = [&](FEntryListenerProbe& Probe)
	{
		if (TestTrue(TEXT("Probe storage attached"), Table.Attach(ObjectId, &Probe)))
		{
			Table.NotifyUObjectDeleted(Object, Object->GetUniqueID());
			TestTrue(TEXT("Notification removed probe storage"), Table.Detach(ObjectId) == nullptr);
		}
	};

	Table.RegisterDeletionCallback(OnNativeEntryObjectDeleted);
	FRsLoadedModule EarlierModule;
	TestEqual(TEXT("Earlier entry committed"), Host.RunModuleEntry([&]
	{
		Host.RegisterInstanceDeletionCallback(OnEarlierEntryObjectDeleted);
		return Ok;
	}, nullptr, &EarlierModule.EntryId), Ok);

	static FRurealRuntimeHost* ShutdownHost = nullptr;
	static bool bShutdownCalled = false;
	const Rureal::Interop::FShutdownFn Shutdown = []
	{
		bShutdownCalled = true;
		ShutdownHost->UnregisterInstanceDeletionCallback(OnEarlierEntryObjectDeleted);
		ShutdownHost->UnregisterInstanceDeletionCallback(OnFailedEntryObjectDeleted);
		ShutdownHost->RegisterInstanceDeletionCallback(OnFailedEntryObjectDeleted);
	};
	TGuardValue<FRurealRuntimeHost*> HookScope(ShutdownHost, &Host);
	for (const Rureal::Interop::FShutdownFn Hook : {static_cast<Rureal::Interop::FShutdownFn>(nullptr), Shutdown})
	{
		bShutdownCalled = false;
		TestEqual(TEXT("Failed entry result propagated"), Host.RunModuleEntry([&]
		{
			Host.RegisterInstanceDeletionCallback(OnEarlierEntryObjectDeleted);
			Host.UnregisterInstanceDeletionCallback(OnEarlierEntryObjectDeleted);
			Host.RegisterInstanceDeletionCallback(OnFailedEntryObjectDeleted);
			FEntryListenerProbe DuringEntry;
			Notify(DuringEntry);
			TestEqual(TEXT("Earlier callback still registered during failed entry"), DuringEntry.Earlier, 1);
			TestEqual(TEXT("Failing entry actually registered a callback"), DuringEntry.Failed, 1);
			return Failure;
		}, Hook), Failure);
		TestEqual(TEXT("Optional shutdown hook honored"), bShutdownCalled, Hook != nullptr);

		FEntryListenerProbe AfterFailure;
		Notify(AfterFailure);
		TestEqual(TEXT("Earlier callback survived rollback exactly once"), AfterFailure.Earlier, 1);
		TestEqual(TEXT("Failed entry callback removed"), AfterFailure.Failed, 0);
		TestEqual(TEXT("Native callback survived rollback"), AfterFailure.Native, 1);
	}

	Host.UnloadModule(EarlierModule);
	FEntryListenerProbe AfterUnload;
	Notify(AfterUnload);
	TestEqual(TEXT("Unloading without a shutdown export removes the entry callback"), AfterUnload.Earlier, 0);
	TestEqual(TEXT("Unloading preserves native callbacks"), AfterUnload.Native, 1);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS
