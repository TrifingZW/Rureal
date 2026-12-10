#include "CoreMinimal.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && PLATFORM_WINDOWS && PLATFORM_64BITS

#include "CoreGlobals.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformProcess.h"
#include "Internal/RsRuntimeAccess.h"
#include "Interop/RsInterop.h"
#include "Misc/AutomationTest.h"
#include "Misc/CommandLine.h"
#include "Misc/Guid.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"
#include "RsBindsRegistry.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsRuntimeHost.h"

namespace
{
	using namespace Rureal::Interop;

	constexpr TCHAR FixtureArgument[] = TEXT("RurealRequiredTypedBindDll=");
	constexpr TCHAR SameSizeRegistrationMismatchCase[] = TEXT("SameSizeRegistrationMismatch");
	constexpr TCHAR QueueCancellationCase[] = TEXT("OwnedClassQueueCancellation");
	constexpr TCHAR QueueSuccessCase[] = TEXT("OwnedClassQueueSuccess");
	constexpr TCHAR RollbackCase[] = TEXT("OwnedClassEntryRollback");
	constexpr ANSICHAR ScriptBinder[] = "Bind_RsScript";
	constexpr ANSICHAR LegacyEnumName[] = "RegisterScriptEnum";
	constexpr ANSICHAR EnumKeyPrefix[] = "Bind_RsScript_RegisterScriptEnum_";
	constexpr ANSICHAR StructTypedEnumKey[] = "Bind_RsScript_RegisterScriptEnum_v1_bool_structdescriptor_c64";
	constexpr int32 EnumArgumentBytes = sizeof(Rureal::KeyedAbi::EnumDescriptor);
	constexpr int32 StructArgumentBytes = sizeof(Rureal::KeyedAbi::StructDescriptor);
	static_assert(!std::is_same_v<Rureal::KeyedAbi::EnumDescriptor, Rureal::KeyedAbi::StructDescriptor>);
	static_assert(EnumArgumentBytes == StructArgumentBytes);

	using FRegisterClassV2 = bool (RUREAL_KEYED_CC *)(const FRsScriptClassDescriptor*, void*, Rureal::KeyedAbi::PayloadCallback);
	using FRegisterOwnedClass = bool (RUREAL_KEYED_CC *)(FRegisterClassV2, const ANSICHAR*);
	using FRollbackEntry = int32 (RUREAL_KEYED_CC *)(FRegisterClassV2, const ANSICHAR*);
	using FGetFixtureCount = uint32 (RUREAL_KEYED_CC *)();
	constexpr int32 ClassV2ArgumentBytes = sizeof(const FRsScriptClassDescriptor*) + sizeof(void*)
		+ sizeof(Rureal::KeyedAbi::PayloadCallback);

	namespace RegistrationKeys
	{
#pragma push_macro("RUREAL_KEYED_BINDING")
#undef RUREAL_KEYED_BINDING
#define RUREAL_KEYED_BINDING(Binder, Function, Key, ...) [[maybe_unused]] constexpr ANSICHAR Function[] = Key;
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript.inl"
#pragma pop_macro("RUREAL_KEYED_BINDING")
	}

	// Replace only the enum operation's keyed entries in this fixture view. The alternate
	// key names the signature of the real struct registration address it resolves to.
	void* ResolveStructTypedEnumFixture(const ANSICHAR* Binder, const ANSICHAR* Function, int32 ParameterBytes)
	{
		if (FCStringAnsi::Strcmp(Binder, ScriptBinder) == 0
			&& FCStringAnsi::Strncmp(Function, EnumKeyPrefix, UE_ARRAY_COUNT(EnumKeyPrefix) - 1) == 0)
		{
			if (FCStringAnsi::Strcmp(Function, StructTypedEnumKey) != 0)
			{
				return nullptr;
			}
			return FRsBindsRegistry::GetBoundFunction(Binder, RegistrationKeys::RegisterScriptStruct, ParameterBytes);
		}
		return FRsBindsRegistry::GetBoundFunction(Binder, Function, ParameterBytes);
	}

	struct FRequiredTypedBindObservations
	{
		bool bSameSizeRegistrationMismatch = false;
		int32 EarlierClassLookupResolved = 0;
		int32 RequiredEnumLookupCount = 0;
		int32 RequestedEnumArgumentBytes = 0;
		int32 AlternateEnumLookupCount = 0;
		int32 LegacyEnumLookupCount = 0;
		int32 LookupsAfterRequiredEnum = 0;
		int32 MissingBindingLogCount = 0;
		int32 ErrorCount = 0;
		int32 ReportedCode = 0;
		FString ReportedMessage;
	};

	// Entry and its host callbacks run synchronously on the game thread.
	FRequiredTypedBindObservations* ActiveRequiredTypedBindProbe = nullptr;

	void* ResolveRequiredTypedBindFixture(const ANSICHAR* Binder, const ANSICHAR* Function, int32 ParameterBytes)
	{
		FRequiredTypedBindObservations& Probe = *ActiveRequiredTypedBindProbe;
		if (Probe.RequiredEnumLookupCount != 0)
		{
			++Probe.LookupsAfterRequiredEnum;
		}
		const bool bScriptBinder = FCStringAnsi::Strcmp(Binder, ScriptBinder) == 0;
		if (bScriptBinder && FCStringAnsi::Strcmp(Function, RegistrationKeys::RegisterScriptEnum) == 0)
		{
			++Probe.RequiredEnumLookupCount;
			Probe.RequestedEnumArgumentBytes = ParameterBytes;
			if (!Probe.bSameSizeRegistrationMismatch)
			{
				return nullptr;
			}
		}
		if (Probe.bSameSizeRegistrationMismatch && bScriptBinder && FCStringAnsi::Strcmp(Function, StructTypedEnumKey) == 0)
		{
			// The alternate address is for the positive control only. A bad DLL request
			// must fail the test without receiving an address it might cast as an enum binding.
			++Probe.AlternateEnumLookupCount;
			return nullptr;
		}
		if (bScriptBinder && FCStringAnsi::Strcmp(Function, LegacyEnumName) == 0)
		{
			++Probe.LegacyEnumLookupCount;
		}
		void* Address = Probe.bSameSizeRegistrationMismatch
			? ResolveStructTypedEnumFixture(Binder, Function, ParameterBytes)
			: FRsBindsRegistry::GetBoundFunction(Binder, Function, ParameterBytes);
		if (Address && bScriptBinder && FCStringAnsi::Strcmp(Function, RegistrationKeys::RegisterScriptClass) == 0)
		{
			++Probe.EarlierClassLookupResolved;
		}
		return Address;
	}

	void CaptureRequiredTypedBindLog(const ANSICHAR*, const ANSICHAR* Message, uint8 Level)
	{
		if (Level == static_cast<uint8>(ELogLevel::Error)
			&& FCStringAnsi::Strcmp(Message, "required registration binding unavailable: Bind_RsScript.RegisterScriptEnum") == 0)
		{
			++ActiveRequiredTypedBindProbe->MissingBindingLogCount;
		}
	}

	void CaptureRequiredTypedBindError(const ANSICHAR*, const ANSICHAR* Message, int32 Code)
	{
		FRequiredTypedBindObservations& Probe = *ActiveRequiredTypedBindProbe;
		++Probe.ErrorCount;
		Probe.ReportedCode = Code;
		Probe.ReportedMessage = UTF8_TO_TCHAR(Message);
	}

	bool IsQueuedClassFixtureLaunch(const FString& TestPath, const TCHAR* Case)
	{
		// Even a local host's lifecycle changes process-wide Rureal tasks and frames.
		const TCHAR* CommandLine = FCommandLine::GetOriginal();
		FString ExecCommands;
		FString TestExit;
		if (!FParse::Param(CommandLine, TEXT("RurealOwnedClassQueueFixture"))
			|| !FParse::Param(CommandLine, TEXT("unattended"))
			|| !FParse::Param(CommandLine, TEXT("nullrhi"))
			|| !FParse::Value(CommandLine, TEXT("ExecCmds="), ExecCommands)
			|| ExecCommands != FString::Printf(TEXT("Automation RunTests %s.%s"), *TestPath, Case)
			|| !FParse::Value(CommandLine, TEXT("TestExit="), TestExit)
			|| TestExit != TEXT("Automation Test Queue Empty"))
		{
			return false;
		}

		const FString ProjectFile = FPaths::ConvertRelativePathToFull(FPaths::GetProjectFilePath());
		const FString TempDir = FPlatformProcess::UserTempDir();
		return !TempDir.IsEmpty()
			&& FPaths::GetCleanFilename(ProjectFile) == TEXT("RurealOwnedClassQueueFixture.uproject")
			&& FPaths::IsUnderDirectory(ProjectFile, TempDir)
			&& FPaths::FileExists(ProjectFile);
	}

	bool RunQueuedClassOwnership(FAutomationTestBase& Test, void* DllHandle, bool bCompile, bool& bCanUnload)
	{
		static bool bStarted = false;
		FRurealRuntimeHost* const EditorHost = RsGetRuntimeHost();
		if (!Test.TestTrue(TEXT("The disposable Editor host has no staged runtime, modules, instances, or active tasks"),
			!bStarted && EditorHost != nullptr && !EditorHost->GetRuntimeRootDir().IsEmpty()
			&& !FPaths::DirectoryExists(EditorHost->GetRuntimeRootDir()) && EditorHost->GetNumLoadedModules() == 0
			&& EditorHost->GetNumScriptInstances() == 0 && GetPendingTaskCount() == 0 && GetRunningBackgroundTaskCount() == 0))
		{
			return false;
		}

		const auto RegisterOwned = reinterpret_cast<FRegisterOwnedClass>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_register_owned_class")));
		const auto GetReleaseCalls = reinterpret_cast<FGetFixtureCount>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_release_calls")));
		const auto GetReleasedAllocations = reinterpret_cast<FGetFixtureCount>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_released_allocations")));
		if (!Test.TestTrue(TEXT("Resolve the Rust ownership fixture exports"), RegisterOwned && GetReleaseCalls && GetReleasedAllocations))
		{
			return false;
		}
		// Owned-frame hooks are process-wide. Only the disposable Editor may hand
		// them off to the fresh host that will run production initialization.
		if (bCompile && !Test.TestTrue(TEXT("The empty Editor host shuts down before local initialization"), EditorHost->Shutdown()))
		{
			return false;
		}

		// Initialize skips queue processing if the runtime directory is missing. Create
		// it only for the compile case so Initialize scans an empty disposable runtime.
		const FString RuntimeDir = bCompile ? EditorHost->GetRuntimeRootDir() : FString();
		if (bCompile && (!Test.TestTrue(TEXT("The Editor engine is running"), GIsRunning)
			|| !Test.TestTrue(TEXT("The runtime directory is inside the disposable project"),
				FPaths::IsUnderDirectory(RuntimeDir, FPaths::ConvertRelativePathToFull(FPaths::ProjectDir())))
			|| !Test.TestTrue(TEXT("Create an empty runtime directory for initialization"),
				IFileManager::Get().MakeDirectory(*RuntimeDir, /*Tree=*/true))))
		{
			return false;
		}
		ON_SCOPE_EXIT
		{
			if (bCompile)
			{
				Test.TestTrue(TEXT("Remove the empty runtime directory"),
					IFileManager::Get().DeleteDirectory(*RuntimeDir, /*RequireExists=*/true, /*Tree=*/false));
			}
		};
		bStarted = true;

		// A fresh host is not engine-ready. The keyed binder targets the Editor singleton,
		// so route the DLL's ABI call directly to the real implementation on this local host.
		TUniquePtr<FRurealRuntimeHost> Host = MakeUnique<FRurealRuntimeHost>();
		static FRurealRuntimeHost* RegistrationHost = nullptr;
		const FRegisterClassV2 RegisterV2 = [](const FRsScriptClassDescriptor* Descriptor, void* Owner,
			Rureal::KeyedAbi::PayloadCallback Release)
		{
			return RegistrationHost->RegisterScriptClassV2(Descriptor, Owner, Release);
		};
		const ANSICHAR* ClassName = bCompile ? "ARsLoadedOwnedQueueSuccess" : "ARsLoadedOwnedQueued";
		const FName ClassKey(UTF8_TO_TCHAR(ClassName));
		const uint32 ReleaseCallsBefore = GetReleaseCalls();
		const uint32 ReleasedAllocationsBefore = GetReleasedAllocations();
		{
			TGuardValue<FRurealRuntimeHost*> RegistrationScope(RegistrationHost, Host.Get());
			if (!Test.TestTrue(TEXT("RegisterScriptClassV2 accepts the Rust descriptor while the host is not ready"),
				RegisterOwned(RegisterV2, ClassName)))
			{
				return false;
			}
		}
		bCanUnload = false;

		const bool bUnpublished = Test.TestNull(TEXT("The queued class is not published before queue processing"),
			Host->FindScriptClass(ClassKey));
		const bool bNoReleaseCalls = Test.TestEqual(TEXT("Registration returns without calling the Rust release callback"),
			GetReleaseCalls() - ReleaseCallsBefore, 0u);
		const bool bNoReleasedAllocations = Test.TestEqual(TEXT("The Rust allocation has not been dropped while queued"),
			GetReleasedAllocations() - ReleasedAllocationsBefore, 0u);

		// Do not compile a descriptor that may already have been freed on registration.
		if (bCompile && bUnpublished && bNoReleaseCalls && bNoReleasedAllocations)
		{
			Test.TestTrue(TEXT("The local host initializes and processes the pending class queue"), Host->Initialize());
			Test.TestNotNull(TEXT("Queue processing publishes the Rust class"), Host->FindScriptClass(ClassKey));
			Test.TestEqual(TEXT("Queue processing calls the Rust release callback exactly once"),
				GetReleaseCalls() - ReleaseCallsBefore, 1u);
			Test.TestEqual(TEXT("Queue processing drops the Rust allocation exactly once"),
				GetReleasedAllocations() - ReleasedAllocationsBefore, 1u);
		}

		// Shutdown also drains the queue. Keep the DLL loaded if cleanup is not confirmed.
		const uint32 ReleaseCallsBeforeShutdown = GetReleaseCalls();
		const uint32 ReleasedAllocationsBeforeShutdown = GetReleasedAllocations();
		const bool bShutdown = Host->Shutdown();
		const uint32 ReleaseCallsAfterShutdown = GetReleaseCalls();
		const uint32 ReleasedAllocationsAfterShutdown = GetReleasedAllocations();
		const uint32 ReleaseCalls = ReleaseCallsAfterShutdown - ReleaseCallsBefore;
		const uint32 ReleasedAllocations = ReleasedAllocationsAfterShutdown - ReleasedAllocationsBefore;
		bCanUnload = bShutdown && ReleaseCalls == 1u && ReleasedAllocations == 1u;
		Test.TestTrue(TEXT("The local host completes shutdown"), bShutdown);
		if (bCompile)
		{
			Test.TestEqual(TEXT("Shutdown does not call the Rust release callback again"),
				ReleaseCallsAfterShutdown - ReleaseCallsBeforeShutdown, 0u);
			Test.TestEqual(TEXT("Shutdown does not drop another Rust allocation"),
				ReleasedAllocationsAfterShutdown - ReleasedAllocationsBeforeShutdown, 0u);
			if (!bShutdown)
			{
				// Initialize may have installed engine delegates and a UObject listener.
				// Keep their host alive until this disposable process exits.
				(void)Host.Release();
			}
		}
		else
		{
			Test.TestEqual(TEXT("Queue cancellation calls the Rust release callback exactly once"), ReleaseCalls, 1u);
			Test.TestEqual(TEXT("Queue cancellation drops the Rust allocation exactly once"), ReleasedAllocations, 1u);
			Test.TestNull(TEXT("The cancelled class is never published"), Host->FindScriptClass(ClassKey));
		}
		return !Test.HasAnyErrors();
	}

	bool RunOwnedClassRegistration(FAutomationTestBase& Test, void* DllHandle, bool bCheckRejection, bool& bCanUnload)
	{
		const FRurealRuntimeHost* Host = RsGetRuntimeHost();
		const auto RegisterV2 = reinterpret_cast<FRegisterClassV2>(
			FRsBindsRegistry::GetBoundFunction(ScriptBinder, RegistrationKeys::RegisterScriptClassV2, ClassV2ArgumentBytes));
		const auto RegisterOwned = reinterpret_cast<FRegisterOwnedClass>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_register_owned_class")));
		const auto GetReleaseCalls = reinterpret_cast<FGetFixtureCount>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_release_calls")));
		const auto GetReleasedAllocations = reinterpret_cast<FGetFixtureCount>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_released_allocations")));
		const auto GetRejectedAllocations = bCheckRejection ? reinterpret_cast<FGetFixtureCount>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_rejected_allocations"))) : nullptr;
		if (!Test.TestTrue(TEXT("Resolve the Editor host and real typed class v2 binding"), Host && RegisterV2)
			|| !Test.TestTrue(TEXT("Resolve the Rust ownership fixture exports"), RegisterOwned && GetReleaseCalls && GetReleasedAllocations)
			|| (bCheckRejection && !Test.TestTrue(TEXT("Resolve the Rust caller drop counter"), GetRejectedAllocations != nullptr)))
		{
			return false;
		}

		const FString ClassName = TEXT("ARsLoadedOwned") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
		const FName ClassKey(*ClassName);
		const FTCHARToUTF8 ClassUtf8(*ClassName);
		const uint32 ReleaseCallsBefore = GetReleaseCalls();
		const uint32 ReleasedAllocationsBefore = GetReleasedAllocations();
		const bool bAccepted = RegisterOwned(RegisterV2, ClassUtf8.Get());
		const uint32 ReleaseCalls = GetReleaseCalls() - ReleaseCallsBefore;
		const uint32 ReleasedAllocations = GetReleasedAllocations() - ReleasedAllocationsBefore;

		// If the host queued the descriptor or otherwise still owns it, it can still call into this DLL.
		bCanUnload = !bAccepted || ReleasedAllocations == 1u;
		auto* const PublishedClass = Host->FindScriptClass(ClassKey);
		Test.TestTrue(TEXT("RegisterScriptClassV2 accepts the Rust descriptor"), bAccepted);
		Test.TestNotNull(TEXT("The Editor host published the fixture class"), PublishedClass);
		Test.TestEqual(TEXT("The Rust release callback ran exactly once before registration returned"), ReleaseCalls, 1u);
		Test.TestEqual(TEXT("The callback returned the Rust allocation exactly once"), ReleasedAllocations, 1u);
		if (!bCheckRejection)
		{
			return true;
		}
		if (!bAccepted || !PublishedClass || ReleaseCalls != 1u || ReleasedAllocations != 1u)
		{
			return false;
		}

		const uint32 DuplicateReleaseCallsBefore = GetReleaseCalls();
		const uint32 DuplicateReleasedAllocationsBefore = GetReleasedAllocations();
		const uint32 RejectedAllocationsBefore = GetRejectedAllocations();
		Test.AddExpectedError(FString::Printf(TEXT("Script class rejected: duplicate registration for '%s'"), *ClassName),
			EAutomationExpectedErrorFlags::Contains, 1);
		const bool bDuplicateAccepted = RegisterOwned(RegisterV2, ClassUtf8.Get());
		const uint32 DuplicateReleaseCalls = GetReleaseCalls() - DuplicateReleaseCallsBefore;
		const uint32 DuplicateReleasedAllocations = GetReleasedAllocations() - DuplicateReleasedAllocationsBefore;
		const uint32 RejectedAllocations = GetRejectedAllocations() - RejectedAllocationsBefore;

		bCanUnload = RejectedAllocations == 1u || DuplicateReleasedAllocations == 1u;
		Test.TestFalse(TEXT("RegisterScriptClassV2 rejects the duplicate Rust class name"), bDuplicateAccepted);
		Test.TestEqual(TEXT("The Rust caller dropped the rejected allocation exactly once"), RejectedAllocations, 1u);
		Test.TestEqual(TEXT("The host did not call the Rust release callback on rejection"), DuplicateReleaseCalls, 0u);
		Test.TestEqual(TEXT("The callback did not drop the rejected Rust allocation"), DuplicateReleasedAllocations, 0u);
		Test.TestTrue(TEXT("The previously published class retains its identity"), Host->FindScriptClass(ClassKey) == PublishedClass);
		return true;
	}
}

IMPLEMENT_COMPLEX_AUTOMATION_TEST(FRsRequiredTypedBindFixtureTest, "Rureal.Interop.LoadedRequiredTypedBind",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

void FRsRequiredTypedBindFixtureTest::GetTests(TArray<FString>& OutBeautifiedNames, TArray<FString>& OutTestCommands) const
{
	FString DllPath;
	if (FParse::Value(FCommandLine::Get(), FixtureArgument, DllPath))
	{
		OutBeautifiedNames.Add(TEXT("MissingRegistration"));
		OutTestCommands.Add(TEXT("MissingRegistration"));
		OutBeautifiedNames.Add(SameSizeRegistrationMismatchCase);
		OutTestCommands.Add(SameSizeRegistrationMismatchCase);
		OutBeautifiedNames.Add(TEXT("OwnedClassRelease"));
		OutTestCommands.Add(TEXT("OwnedClassRelease"));
		OutBeautifiedNames.Add(TEXT("OwnedClassRejection"));
		OutTestCommands.Add(TEXT("OwnedClassRejection"));
		for (const TCHAR* Case : { QueueCancellationCase, QueueSuccessCase, RollbackCase })
		{
			if (IsQueuedClassFixtureLaunch(GetBeautifiedTestName(), Case))
			{
				OutBeautifiedNames.Add(Case);
				OutTestCommands.Add(Case);
			}
		}
	}
}

bool FRsRequiredTypedBindFixtureTest::RunTest(const FString& Parameters)
{
	const bool bSameSizeRegistrationMismatch = Parameters == SameSizeRegistrationMismatchCase;
	const bool bOwnedClassRejection = Parameters == TEXT("OwnedClassRejection");
	const bool bQueueSuccess = Parameters == QueueSuccessCase;
	const bool bQueuedClassCase = bQueueSuccess || Parameters == QueueCancellationCase;
	const bool bRollbackCase = Parameters == RollbackCase;
	const bool bIsolatedClassCase = bQueuedClassCase || bRollbackCase;
	const bool bOwnedClassCase = bOwnedClassRejection || bIsolatedClassCase || Parameters == TEXT("OwnedClassRelease");
	FString DllPath;
	if (!TestTrue(TEXT("Run the loaded fixture on the game thread"), IsInGameThread())
		|| (bIsolatedClassCase && !TestTrue(TEXT("Queued ownership and rollback require an exclusive disposable fixture launch"),
			IsQueuedClassFixtureLaunch(GetBeautifiedTestName(), *Parameters)))
		|| !TestTrue(TEXT("Supply an absolute path to the standalone fixture DLL"),
			FParse::Value(FCommandLine::Get(), FixtureArgument, DllPath) && !FPaths::IsRelative(DllPath) && FPaths::FileExists(DllPath))
		|| (!bOwnedClassCase && !TestNotNull(TEXT("The unfiltered Editor registry resolves the required typed enum binding"),
			FRsBindsRegistry::GetBoundFunction(ScriptBinder, RegistrationKeys::RegisterScriptEnum, EnumArgumentBytes))))
	{
		return false;
	}

	static bool bRollbackStarted = false;
	if (bRollbackCase)
	{
		const FRurealRuntimeHost* const EditorHost = RsGetRuntimeHost();
		if (!TestTrue(TEXT("Run rollback once in a disposable Editor with no staged runtime or live Rust state"),
			!bRollbackStarted && EditorHost && !EditorHost->GetRuntimeRootDir().IsEmpty()
			&& !FPaths::DirectoryExists(EditorHost->GetRuntimeRootDir()) && EditorHost->Manifests.IsEmpty()
			&& EditorHost->LoadedModules.IsEmpty() && EditorHost->FailedModules.IsEmpty()
			&& EditorHost->PendingScriptClasses.IsEmpty() && EditorHost->CompiledClasses.IsEmpty()
			&& EditorHost->GetNumScriptInstances() == 0 && !EditorHost->bLifecycleTransition
			&& GetPendingTaskCount() == 0 && GetRunningBackgroundTaskCount() == 0)
			|| !TestTrue(TEXT("Load the rollback DLL from the disposable project"),
				FPaths::IsUnderDirectory(DllPath, FPaths::ConvertRelativePathToFull(FPaths::ProjectDir()))))
		{
			return false;
		}
	}

	void* DllHandle = FPlatformProcess::GetDllHandle(*DllPath);
	if (!TestNotNull(TEXT("Load the standalone Rust fixture DLL"), DllHandle))
	{
		return false;
	}
	bool bCanUnload = true;
	ON_SCOPE_EXIT
	{
		if (bCanUnload)
		{
			FPlatformProcess::FreeDllHandle(DllHandle);
		}
	};

	const auto GetAbiVersion = reinterpret_cast<FAbiVersionFn>(FPlatformProcess::GetDllExport(DllHandle, Exports::AbiVersion));
	if (bRollbackCase)
	{
		if (!TestTrue(TEXT("Resolve the Rust ABI export"), GetAbiVersion != nullptr)
			|| !TestEqual(TEXT("The DLL matches the Editor ABI"), GetAbiVersion(), AbiVersion))
		{
			return false;
		}

		const auto Entry = reinterpret_cast<FRollbackEntry>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_rollback_entry")));
		const auto Shutdown = reinterpret_cast<FShutdownFn>(
			FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_rollback_shutdown")));
		const auto GetCount = [DllHandle](const TCHAR* Export)
		{
			return reinterpret_cast<FGetFixtureCount>(FPlatformProcess::GetDllExport(DllHandle, Export));
		};
		const auto ReleaseCalls = GetCount(TEXT("rureal_fixture_release_calls"));
		const auto ReleasedAllocations = GetCount(TEXT("rureal_fixture_released_allocations"));
		const auto ShutdownCalls = GetCount(TEXT("rureal_fixture_rollback_shutdown_calls"));
		const auto ShutdownReleaseCalls = GetCount(TEXT("rureal_fixture_rollback_shutdown_release_calls"));
		const auto ShutdownReleasedAllocations = GetCount(TEXT("rureal_fixture_rollback_shutdown_released_allocations"));
		if (!TestTrue(TEXT("Resolve the Rust rollback entry, shutdown and ownership probes"),
			Entry && Shutdown && ReleaseCalls && ReleasedAllocations && ShutdownCalls
			&& ShutdownReleaseCalls && ShutdownReleasedAllocations))
		{
			return false;
		}

		// Keep the failed DLL resident through process exit, as LoadModule does.
		// This host is never initialized, so there is no engine lifecycle to shut down.
		bRollbackStarted = true;
		bCanUnload = false;
		FRurealRuntimeHost Host;
		static FRurealRuntimeHost* RegistrationHost = nullptr;
		TGuardValue<FRurealRuntimeHost*> RegistrationScope(RegistrationHost, &Host);
		const FRegisterClassV2 RegisterV2 = [](const FRsScriptClassDescriptor* Descriptor, void* Owner,
			Rureal::KeyedAbi::PayloadCallback Release)
		{
			return RegistrationHost->RegisterScriptClassV2(Descriptor, Owner, Release);
		};
		constexpr ANSICHAR ClassName[] = "ARsLoadedOwnedEntryRollback";
		const FName ClassKey(UTF8_TO_TCHAR(ClassName));
		const uint32 ReleaseCallsBefore = ReleaseCalls();
		const uint32 ReleasedAllocationsBefore = ReleasedAllocations();
		const uint32 ShutdownCallsBefore = ShutdownCalls();
		const int32 Result = Host.RunModuleEntry([&]
		{
			const int32 EntryResult = Entry(RegisterV2, ClassName);
			TestEqual(TEXT("Entry queued one Rust-owned descriptor"), Host.PendingScriptClasses.Num(), 1);
			TestNull(TEXT("Entry did not publish the queued class"), Host.FindScriptClass(ClassKey));
			TestEqual(TEXT("Entry did not call the Rust release callback"), ReleaseCalls() - ReleaseCallsBefore, 0u);
			TestEqual(TEXT("Entry did not drop the Rust allocation"), ReleasedAllocations() - ReleasedAllocationsBefore, 0u);
			return EntryResult;
		}, Shutdown);

		TestEqual(TEXT("The intentional entry failure was propagated"), Result, static_cast<int32>(EResult::EntryFailed));
		TestEqual(TEXT("Rollback removed the queued descriptor"), Host.PendingScriptClasses.Num(), 0);
		TestNull(TEXT("Rollback did not publish the queued class"), Host.FindScriptClass(ClassKey));
		TestEqual(TEXT("The failed-entry shutdown hook ran exactly once"), ShutdownCalls() - ShutdownCallsBefore, 1u);
		TestEqual(TEXT("Shutdown observed exactly one Rust release callback"), ShutdownReleaseCalls() - ReleaseCallsBefore, 1u);
		TestEqual(TEXT("Shutdown observed exactly one Rust allocation dropped"),
			ShutdownReleasedAllocations() - ReleasedAllocationsBefore, 1u);
		TestEqual(TEXT("Rollback made no additional release calls"), ReleaseCalls() - ReleaseCallsBefore, 1u);
		TestEqual(TEXT("Rollback dropped no additional allocations"), ReleasedAllocations() - ReleasedAllocationsBefore, 1u);
		return !HasAnyErrors();
	}
	if (bOwnedClassCase)
	{
		return TestTrue(TEXT("Resolve the Rust ABI export"), GetAbiVersion != nullptr)
			&& TestEqual(TEXT("The DLL matches the Editor ABI"), GetAbiVersion(), AbiVersion)
			&& (bQueuedClassCase ? RunQueuedClassOwnership(*this, DllHandle, bQueueSuccess, bCanUnload)
				: RunOwnedClassRegistration(*this, DllHandle, bOwnedClassRejection, bCanUnload))
			&& !HasAnyErrors();
	}
	const auto Entry = reinterpret_cast<FEntryFn>(FPlatformProcess::GetDllExport(DllHandle, Exports::Entry));
	const auto Shutdown = reinterpret_cast<FShutdownFn>(FPlatformProcess::GetDllExport(DllHandle, Exports::Shutdown));
	const auto GetInitCalls = reinterpret_cast<uint32 (*)()>(FPlatformProcess::GetDllExport(DllHandle, TEXT("rureal_fixture_init_calls")));
	if (!TestTrue(TEXT("Resolve the Rust entry, shutdown, ABI and fixture exports"), GetAbiVersion && Entry && Shutdown && GetInitCalls)
		|| !TestEqual(TEXT("The DLL matches the Editor ABI"), GetAbiVersion(), AbiVersion)
		|| !TestEqual(TEXT("The fixture has not initialized before entry"), GetInitCalls(), 0u))
	{
		return false;
	}

	if (bSameSizeRegistrationMismatch
		&& !TestNotNull(TEXT("The fixture resolves the struct-typed enum key at the required enum byte count"),
			ResolveStructTypedEnumFixture(ScriptBinder, StructTypedEnumKey, EnumArgumentBytes)))
	{
		return false;
	}

	FRequiredTypedBindObservations Probe;
	Probe.bSameSizeRegistrationMismatch = bSameSizeRegistrationMismatch;
	ActiveRequiredTypedBindProbe = &Probe;
	ON_SCOPE_EXIT { ActiveRequiredTypedBindProbe = nullptr; };

	FRsHostTable Table;
	Table.Size = static_cast<int32>(sizeof(Table));
	Table.EngineVersion = "RequiredTypedBindFixture";
	Table.ProjectDir = ".";
	Table.Log = &CaptureRequiredTypedBindLog;
	Table.ReportError = &CaptureRequiredTypedBindError;
	Table.GetBoundFunction = &ResolveRequiredTypedBindFixture;

	const int32 Result = Entry(&Table);
	ON_SCOPE_EXIT { Shutdown(); };

	TestEqual(TEXT("Entry rejects the filtered host"), Result, static_cast<int32>(EResult::EntryFailed));
	TestEqual(TEXT("The earlier typed class binding resolved from the real registry"), Probe.EarlierClassLookupResolved, 1);
	TestEqual(TEXT("Entry requests the required typed enum binding exactly once"), Probe.RequiredEnumLookupCount, 1);
	TestEqual(TEXT("Entry requests the correct parameter byte count"), Probe.RequestedEnumArgumentBytes, EnumArgumentBytes);
	if (bSameSizeRegistrationMismatch)
	{
		TestEqual(TEXT("Entry never requests the struct-typed enum key"), Probe.AlternateEnumLookupCount, 0);
	}
	TestEqual(TEXT("Entry does not fall back to the legacy enum name"), Probe.LegacyEnumLookupCount, 0);
	TestEqual(TEXT("Entry stops binding resolution at the missing requirement"), Probe.LookupsAfterRequiredEnum, 0);
	TestEqual(TEXT("Entry logs the exact missing binding"), Probe.MissingBindingLogCount, 1);
	TestEqual(TEXT("Entry reports exactly one failure"), Probe.ErrorCount, 1);
	TestEqual(TEXT("The reported code matches the entry failure"), Probe.ReportedCode, static_cast<int32>(EResult::EntryFailed));
	TestEqual(TEXT("The error identifies required script registration"), Probe.ReportedMessage,
		FString(TEXT("required script registration bindings unavailable")));
	TestEqual(TEXT("User initialization never runs"), GetInitCalls(), 0u);
	return !HasAnyErrors();
}

#endif
