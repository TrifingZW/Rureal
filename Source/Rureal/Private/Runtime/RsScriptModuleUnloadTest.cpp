#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && PLATFORM_WINDOWS && PLATFORM_64BITS

#include "Binds/RsScriptAccess.h"

#include "Engine/Engine.h"
#include "Engine/World.h"
#include "HAL/IConsoleManager.h"
#include "HAL/PlatformProcess.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsFunction.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"
#include "Windows/WindowsHWrapper.h"

namespace
{
	constexpr TCHAR ScriptModuleUnloadCase[] = TEXT("Shutdown");
	constexpr TCHAR ScriptModuleReloadCase[] = TEXT("Reload");
	constexpr TCHAR ScriptModuleUnloadFixtureName[] = TEXT("rureal_callback_unload_fixture");

	// 仅此隔离进程可走真实宿主 Shutdown。载荷由原生夹具持有，即使宿主清理失败也不悬空。
	struct FUnloadPayload
	{
		FString NativePath;
		void* ExpectedImage = nullptr;
		TWeakObjectPtr<URsFunction> Ping;
		int32 Calls = 0;
		int32 Releases = 0;
		bool bWorldFirst = false;
		bool bBindingResident = false;
		int32 RustReplies = 0;

		static void Run(void* Data) { ++static_cast<FUnloadPayload*>(Data)->Calls; }
		static void Complete(void* Data, uint64, bool) { Run(Data); }

		static void Release(void* Data)
		{
			FUnloadPayload& Probe = *static_cast<FUnloadPayload*>(Data);
			++Probe.Releases;
			HMODULE Image = nullptr;
			if (Probe.Releases != 1 || !IsInGameThread()
				|| !::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *Probe.NativePath, &Image)
				|| Image != Probe.ExpectedImage)
			{
				return;
			}
			// 地址仅用于核对代码所属映像，不直接调用 DLL 函数指针。
			URsFunction* Function = Probe.Ping.Get();
			if (!Function || !Function->RustBinding || !Function->RustBinding->Invoke
				|| !Function->HasAnyFunctionFlags(FUNC_Static))
			{
				return;
			}
			HMODULE BindingImage = nullptr;
			Probe.bBindingResident = ::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT
				| GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, reinterpret_cast<LPCWSTR>(Function->RustBinding->Invoke), &BindingImage)
				&& BindingImage == Image;
			// 只有正常 World 清理允许脚本分派。Shutdown 已关闭入口，不绕过宿主守卫。
			if (!Probe.bBindingResident || !Probe.bWorldFirst)
			{
				return;
			}
			auto* Result = CastField<FIntProperty>(Function->GetReturnProperty());
			UObject* Defaults = Function->GetOuterUClass()->GetDefaultObject(false);
			if (Result && IsValid(Defaults))
			{
				FStructOnScope Frame(Function);
				Defaults->ProcessEvent(Function, Frame.GetStructMemory());
				Probe.RustReplies += Result->GetPropertyValue_InContainer(Frame.GetStructMemory()) == 42 ? 1 : 0;
			}
		}

		struct FCounters
		{
			int32 Calls;
			int32 Releases;
			int32 RustReplies;
			bool bBindingResident;
		};

		FCounters Capture() const { return { Calls, Releases, RustReplies, bBindingResident }; }
		bool Matches(const FCounters& Other) const
		{
			return Calls == Other.Calls && Releases == Other.Releases
				&& RustReplies == Other.RustReplies && bBindingResident == Other.bBindingResident;
		}

		bool IsPending() const { return Calls == 0 && Releases == 0 && RustReplies == 0; }
		bool WasDrained() const { return Calls == 0 && Releases == 1 && bBindingResident && RustReplies == (bWorldFirst ? 1 : 0); }
	};

	template <typename T>
	T ResolveUnloadBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	bool IsScriptModuleUnloadFixtureLaunch(const FString& TestPath, const FString& Case)
	{
		const TCHAR* CommandLine = FCommandLine::GetOriginal();
		FString ExecCommands;
		FString TestExit;
		if (!FParse::Param(CommandLine, TEXT("RurealScriptModuleUnloadFixture"))
			|| !FParse::Param(CommandLine, TEXT("unattended"))
			|| !FParse::Param(CommandLine, TEXT("nullrhi"))
			|| !FParse::Value(CommandLine, TEXT("ExecCmds="), ExecCommands)
			|| ExecCommands != FString::Printf(TEXT("Automation RunTests %s.%s"), *TestPath, *Case)
			|| !FParse::Value(CommandLine, TEXT("TestExit="), TestExit)
			|| TestExit != TEXT("Automation Test Queue Empty"))
		{
			return false;
		}

		const FString ProjectFile = FPaths::ConvertRelativePathToFull(FPaths::GetProjectFilePath());
		const FString TempDir = FPlatformProcess::UserTempDir();
		return !TempDir.IsEmpty()
			&& FPaths::GetCleanFilename(ProjectFile) == TEXT("RurealScriptModuleUnloadFixture.uproject")
			&& FPaths::IsUnderDirectory(ProjectFile, TempDir)
			&& FPaths::FileExists(ProjectFile);
	}

	struct FScriptModuleUnloadState
	{
		FRurealRuntimeHost* Host = nullptr;
		FString LibraryPath;
		FString NativeLibraryPath;
		void* ExpectedImage = nullptr;
		FName ClassName;
		FName FunctionName;
		uint64 ModuleEntryId = 0;
		URsFunction* Ping = nullptr;
	};

	/** 通过真实 ProcessEvent 调用已绑定的 int32 静态脚本函数。 */
	bool InvokeIntFunctionThroughProcessEvent(URsFunction* Function, int32& OutValue)
	{
		if (!IsValid(Function) || !Function->HasAnyFunctionFlags(FUNC_Static))
		{
			return false;
		}
		UClass* Owner = Function->GetOuterUClass();
		const FIntProperty* Result = CastField<FIntProperty>(Function->GetReturnProperty());
		UObject* Defaults = IsValid(Owner) ? Owner->GetDefaultObject(false) : nullptr;
		if (Result == nullptr || !IsValid(Defaults))
		{
			return false;
		}
		FStructOnScope Frame(Function);
		Defaults->ProcessEvent(Function, Frame.GetStructMemory());
		OutValue = Result->GetPropertyValue_InContainer(Frame.GetStructMemory());
		return true;
	}

	/** 核对已加载的一次性夹具，并在失败时返回空。 */
	URsClass* VerifyScriptModuleFixtureReady(FAutomationTestBase& Test, FScriptModuleUnloadState& Out)
	{
		Out.Host = &FRurealModule::Get().GetRuntimeHost();
		const FString ExpectedRuntime = FPaths::ConvertRelativePathToFull(FPaths::Combine(FPaths::ProjectDir(), TEXT("Binaries/Rust/Win64")));
		Out.LibraryPath = FPaths::Combine(ExpectedRuntime, TEXT("rureal_callback_unload_fixture.dll"));
		if (!Test.TestTrue(TEXT("Normal startup found and loaded only the staged fixture manifest and DLL"),
			FPaths::IsSamePath(Out.Host->GetRuntimeRootDir(), ExpectedRuntime)
			&& Out.Host->GetManifests().Num() == 1 && Out.Host->GetManifests()[0].Name == ScriptModuleUnloadFixtureName
			&& Out.Host->GetNumLoadedModules() == 1 && Out.Host->GetLoadedModules()[0].Name == ScriptModuleUnloadFixtureName
			&& FPaths::IsSamePath(Out.Host->GetLoadedModules()[0].LibraryPath, Out.LibraryPath)
			&& Out.Host->GetNonUnloadableModules().IsEmpty() && Out.Host->GetNumLiveScriptInstances() == 0))
		{
			return nullptr;
		}

		Out.ExpectedImage = Out.Host->GetLoadedModules()[0].Handle;
		Out.ModuleEntryId = Out.Host->GetLoadedModules()[0].EntryId;
		Out.NativeLibraryPath = Out.LibraryPath;
		Out.NativeLibraryPath.ReplaceInline(TEXT("/"), TEXT("\\"));
		{
			HMODULE LoadedImage = nullptr;
			if (!Test.TestTrue(TEXT("Windows identifies the staged image as the same DLL held by the host"),
				::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *Out.NativeLibraryPath, &LoadedImage)
				&& LoadedImage == Out.ExpectedImage))
			{
				return nullptr;
			}
		}

		Out.ClassName = FName(TEXT("URurealCallbackUnloadFixture"));
		Out.FunctionName = FName(TEXT("Ping"));
		URsClass* ScriptClass = Out.Host->FindScriptClass(Out.ClassName);
		if (!Test.TestNotNull(TEXT("The fixture class is published in the host registry"), ScriptClass))
		{
			return nullptr;
		}
		URsFunction* ScriptFunction = Cast<URsFunction>(ScriptClass->FindFunctionByName(Out.FunctionName));
		if (!Test.TestTrue(TEXT("The reflected fixture function has a Rust invocation binding before shutdown"),
			ScriptFunction != nullptr && ScriptFunction->RustBinding != nullptr && ScriptFunction->RustBinding->Invoke != nullptr))
		{
			return nullptr;
		}
		Out.Ping = ScriptFunction;
		return ScriptClass;
	}

	/** 完整卸载后经 Initialize + FinalizeHotReload 重新加载，并核对重新注册与再次卸载。 */
	bool RunScriptModuleReloadCase(FAutomationTestBase& Test, const FString& TestPath)
	{
		FScriptModuleUnloadState State;
		URsClass* const PublishedClass = VerifyScriptModuleFixtureReady(Test, State);
		if (PublishedClass == nullptr)
		{
			return false;
		}

		int32 BeforePing = 0;
		if (!Test.TestTrue(TEXT("The fixture Ping binding dispatches through ProcessEvent before unload"),
			InvokeIntFunctionThroughProcessEvent(State.Ping, BeforePing) && BeforePing == 42))
		{
			return false;
		}

		using FCallback = Rureal::KeyedAbi::PayloadCallback;
		using FTimer = uint64 (RUREAL_KEYED_CC *)(UObject*, FCallback, FCallback, void*, float, bool);
		using FLoad = uint64 (RUREAL_KEYED_CC *)(UObject*, const ANSICHAR*, void (*)(void*, uint64, bool), FCallback, void*);
		using FTask = bool (RUREAL_KEYED_CC *)(FCallback, FCallback, void*);
		const auto SetTimer = ResolveUnloadBinding<FTimer>(
			"Bind_UReflection_SetWorldTimer_v1_u64_object_payloadcallback_payloadcallback_ptr_f32_bool_c64");
		const auto RequestLoad = ResolveUnloadBinding<FLoad>(
			"Bind_UReflection_RequestAsyncLoad_v1_u64_object_utf8_asyncloadcallback_payloadcallback_ptr_c64");
		const auto Schedule = ResolveUnloadBinding<FTask>(
			"Bind_UReflection_ScheduleGameThread_v1_bool_payloadcallback_payloadcallback_ptr_c64");
		IConsoleVariable* Delay = IConsoleManager::Get().FindConsoleVariable(TEXT("s.StreamableDelegateDelayFrames"));
		if (!Test.TestTrue(TEXT("World, stream and task bindings are available before reload"), SetTimer && RequestLoad && Schedule && Delay))
		{
			return false;
		}
		const int32 PreviousDelay = Delay->GetInt();
		Delay->SetWithCurrentPriority(1);
		UWorld* Before = UWorld::CreateWorld(EWorldType::Game, false);
		UWorld* After = UWorld::CreateWorld(EWorldType::Game, false);
		ON_SCOPE_EXIT
		{
			if (Before) { Before->DestroyWorld(false); }
			if (After) { After->DestroyWorld(false); }
			Delay->SetWithCurrentPriority(PreviousDelay);
		};
		static FUnloadPayload Payloads[5];
		Payloads[0].bWorldFirst = true;
		Payloads[1].bWorldFirst = true;
		for (FUnloadPayload& Payload : Payloads)
		{
			Payload.NativePath = State.NativeLibraryPath;
			Payload.ExpectedImage = State.ExpectedImage;
			Payload.Ping = State.Ping;
		}
		if (!Test.TestTrue(TEXT("Two worlds have outstanding timers and stream requests before reload"),
			Before && After && Before != After
			&& SetTimer(Before, &FUnloadPayload::Run, &FUnloadPayload::Release, &Payloads[0], 60.f, false)
			&& RequestLoad(Before, "/Engine/BasicShapes/Cube.Cube", &FUnloadPayload::Complete, &FUnloadPayload::Release, &Payloads[1])
			&& SetTimer(After, &FUnloadPayload::Run, &FUnloadPayload::Release, &Payloads[2], 60.f, true)
			&& RequestLoad(After, "/Engine/BasicShapes/Sphere.Sphere", &FUnloadPayload::Complete, &FUnloadPayload::Release, &Payloads[3])
			&& Payloads[0].IsPending() && Payloads[1].IsPending() && Payloads[2].IsPending() && Payloads[3].IsPending()))
		{
			return false;
		}
		Before->DestroyWorld(false);
		Before = nullptr;
		if (!Test.TestTrue(TEXT("World cleanup called Rust only for its two payloads before reload"),
			Payloads[0].WasDrained() && Payloads[1].WasDrained() && Payloads[2].IsPending() && Payloads[3].IsPending())
			|| !Test.TestTrue(TEXT("The queued game-thread task is pending at the reload shutdown boundary"),
				Schedule(&FUnloadPayload::Run, &FUnloadPayload::Release, &Payloads[4]) && Payloads[4].IsPending()
				&& Rureal::Interop::GetPendingTaskCount() == 1))
		{
			return false;
		}

		if (!Test.TestTrue(TEXT("Only the original unloadable fixture remains before reload"),
			IsScriptModuleUnloadFixtureLaunch(TestPath, ScriptModuleReloadCase)
			&& State.Host->GetNumLoadedModules() == 1
			&& State.Host->GetLoadedModules()[0].Handle == State.ExpectedImage
			&& State.Host->GetLoadedModules()[0].Name == ScriptModuleUnloadFixtureName
			&& State.Host->GetNonUnloadableModules().IsEmpty() && State.Host->GetNumLiveScriptInstances() == 0
			&& State.Host->GetTotalActiveCalls() == 0 && State.Host->FindScriptClass(State.ClassName) == PublishedClass))
		{
			return false;
		}

		if (!Test.TestTrue(TEXT("The host completes a full shutdown before reload"), State.Host->Shutdown()))
		{
			return false;
		}

		const bool bClassCleared = Test.TestNull(TEXT("The outgoing class is no longer in the host registry before reload"), State.Host->FindScriptClass(State.ClassName));
		const bool bBindingCleared = Test.TestNull(TEXT("The retained function no longer has a Rust binding before reload"), State.Ping->RustBinding);
		const bool bModulesCleared = Test.TestEqual(TEXT("The host no longer tracks loaded modules before reload"), State.Host->GetNumLoadedModules(), 0);
		const bool bManifestsCleared = Test.TestTrue(TEXT("The host no longer tracks discovered manifests before reload"), State.Host->GetManifests().IsEmpty());
		if (!bClassCleared || !bBindingCleared || !bModulesCleared || !bManifestsCleared)
		{
			return false;
		}

		HMODULE RemainingImage = nullptr;
		if (::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *State.NativeLibraryPath, &RemainingImage))
		{
			Test.AddError(TEXT("Windows still reports the fixture DLL loaded after the first shutdown."));
			return false;
		}
		const uint32 FirstLoaderError = ::GetLastError();
		if (FirstLoaderError != ERROR_MOD_NOT_FOUND)
		{
			Test.AddError(FString::Printf(TEXT("Windows could not confirm fixture DLL unload before reload (loader error %u)."), FirstLoaderError));
			return false;
		}

		if (!Test.TestEqual(TEXT("The full shutdown leaves no pending script task"), Rureal::Interop::GetPendingTaskCount(), 0))
		{
			return false;
		}
		const uint64 GenerationAfterShutdown = Rureal::Script::GetReflectionGeneration();

		const auto AllDrained = [&]()
		{
			for (const FUnloadPayload& Payload : Payloads)
			{
				if (!Payload.WasDrained()) { return false; }
			}
			return Rureal::Interop::GetPendingTaskCount() == 0;
		};
		if (!Test.TestTrue(TEXT("Shutdown drained every staged payload and queued task"), AllDrained()))
		{
			return false;
		}

		FUnloadPayload::FCounters Drained[5];
		for (int32 Index = 0; Index < 5; ++Index)
		{
			Drained[Index] = Payloads[Index].Capture();
		}
		const auto PayloadsUnchanged = [&]()
		{
			for (int32 Index = 0; Index < 5; ++Index)
			{
				if (!Payloads[Index].Matches(Drained[Index])) { return false; }
			}
			return true;
		};

		// 生产的 ReloadModules 在卸载后调用 Initialize + FinalizeHotReload；这里先做完整 Shutdown，再拆开重初始化以便核对两阶段之间。
		const bool bReloaded = State.Host->Initialize();
		State.Host->FinalizeHotReload();
		if (!Test.TestTrue(TEXT("The host reloads the fixture module after the full shutdown"), bReloaded))
		{
			return false;
		}

		const TArray<FRsLoadedModule>& Modules = State.Host->GetLoadedModules();
		if (!Test.TestTrue(TEXT("The staged manifest, module and DLL image are resident again"),
			State.Host->GetManifests().Num() == 1 && State.Host->GetManifests()[0].Name == ScriptModuleUnloadFixtureName
			&& Modules.Num() == 1 && Modules[0].Name == ScriptModuleUnloadFixtureName
			&& FPaths::IsSamePath(Modules[0].LibraryPath, State.LibraryPath)
			&& Modules[0].Handle != nullptr && Modules[0].EntryId > State.ModuleEntryId
			&& State.Host->GetNonUnloadableModules().IsEmpty()
			&& State.Host->GetNumScriptInstances() == 0 && State.Host->GetNumLiveScriptInstances() == 0
			&& State.Host->GetTotalActiveCalls() == 0
			&& Rureal::Interop::GetPendingTaskCount() == 0))
		{
			return false;
		}

		HMODULE ReloadedImage = nullptr;
		if (!Test.TestTrue(TEXT("Windows reports the reloaded fixture DLL image"),
			::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *State.NativeLibraryPath, &ReloadedImage)
			&& ReloadedImage == Modules[0].Handle))
		{
			return false;
		}

		URsClass* const ReloadedClass = State.Host->FindScriptClass(State.ClassName);
		if (!Test.TestTrue(TEXT("The fixture class is registered again after reload"),
			ReloadedClass != nullptr && ReloadedClass->GetScriptClassName() == State.ClassName))
		{
			return false;
		}

		URsFunction* const ReloadedPing = Cast<URsFunction>(ReloadedClass->FindFunctionByName(State.FunctionName));
		HMODULE BindingImage = nullptr;
		if (!Test.TestTrue(TEXT("The re-registered Ping binding belongs to the reloaded DLL image"),
			ReloadedPing != nullptr && ReloadedPing->RustBinding != nullptr && ReloadedPing->RustBinding->Invoke != nullptr
			&& ::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
				reinterpret_cast<LPCWSTR>(ReloadedPing->RustBinding->Invoke), &BindingImage)
			&& BindingImage == ReloadedImage))
		{
			return false;
		}

		int32 AfterPing = 0;
		if (!Test.TestTrue(TEXT("The re-registered Ping dispatches through ProcessEvent after reload"),
			InvokeIntFunctionThroughProcessEvent(ReloadedPing, AfterPing) && AfterPing == 42))
		{
			return false;
		}

		const uint64 GenerationAfterReload = Rureal::Script::GetReflectionGeneration();
		if (!Test.TestTrue(TEXT("Reload advanced the reflected registration generation"),
			GenerationAfterReload > GenerationAfterShutdown))
		{
			return false;
		}

		if (!Test.TestTrue(TEXT("Reloading did not replay the outgoing world payloads or queued task"),
			PayloadsUnchanged() && Rureal::Interop::GetPendingTaskCount() == 0))
		{
			return false;
		}

		UE_LOG(LogRureal, Display, TEXT("Script module reload fixture: module entry %llu -> %llu, class %s, generation %llu -> %llu, pending tasks=0."),
			State.ModuleEntryId, Modules[0].EntryId,
			PublishedClass == ReloadedClass ? TEXT("rebuilt in place") : TEXT("recreated"),
			GenerationAfterShutdown, GenerationAfterReload);
		UE_LOG(LogRureal, Display, TEXT("Script module reload fixture: DLL reloaded and class re-registered."));

		if (!Test.TestTrue(TEXT("The host completes the second shutdown"), State.Host->Shutdown()))
		{
			return false;
		}

		const bool bReloadedClassCleared = Test.TestNull(TEXT("The reloaded class is no longer in the host registry"), State.Host->FindScriptClass(State.ClassName));
		const bool bReloadedBindingCleared = Test.TestNull(TEXT("The re-registered function no longer has a Rust binding"), ReloadedPing->RustBinding);
		const bool bReloadedModulesCleared = Test.TestEqual(TEXT("The host no longer tracks loaded modules after the second shutdown"), State.Host->GetNumLoadedModules(), 0);
		const bool bReloadedManifestsCleared = Test.TestTrue(TEXT("The host no longer tracks discovered manifests after the second shutdown"), State.Host->GetManifests().IsEmpty());

		HMODULE SecondImage = nullptr;
		if (::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *State.NativeLibraryPath, &SecondImage))
		{
			Test.AddError(TEXT("Windows still reports the fixture DLL loaded after the second host shutdown."));
			return false;
		}
		const uint32 SecondLoaderError = ::GetLastError();
		if (SecondLoaderError != ERROR_MOD_NOT_FOUND)
		{
			Test.AddError(FString::Printf(TEXT("Windows could not confirm fixture DLL unload after the second shutdown (loader error %u)."), SecondLoaderError));
			return false;
		}

		const bool bNoReplayAfterShutdown = Test.TestTrue(TEXT("The second shutdown left every released payload and task unreplayed"),
			PayloadsUnchanged() && Rureal::Interop::GetPendingTaskCount() == 0);
		After->DestroyWorld(false);
		After = nullptr;
		if (!Test.TestTrue(TEXT("Destroying the surviving world after the second shutdown did not dispatch or release again"),
			PayloadsUnchanged() && Rureal::Interop::GetPendingTaskCount() == 0)
			|| !bReloadedClassCleared || !bReloadedBindingCleared || !bReloadedModulesCleared
			|| !bReloadedManifestsCleared || !bNoReplayAfterShutdown)
		{
			return false;
		}

		UE_LOG(LogRureal, Display, TEXT("Script module reload fixture: Windows loader confirmed DLL absent after second shutdown."));
		return true;
	}
}

IMPLEMENT_COMPLEX_AUTOMATION_TEST(FRsScriptModuleUnloadTest, "Rureal.Isolated.ScriptModuleUnload",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

void FRsScriptModuleUnloadTest::GetTests(TArray<FString>& OutBeautifiedNames, TArray<FString>& OutTestCommands) const
{
	const FString TestPath = GetBeautifiedTestName();
	const TCHAR* const Cases[] = { ScriptModuleUnloadCase, ScriptModuleReloadCase };
	for (const TCHAR* Case : Cases)
	{
		if (IsScriptModuleUnloadFixtureLaunch(TestPath, Case))
		{
			OutBeautifiedNames.Add(Case);
			OutTestCommands.Add(Case);
		}
	}
}

bool FRsScriptModuleUnloadTest::RunTest(const FString& Parameters)
{
	static bool bStarted = false;
	const bool bReload = Parameters == ScriptModuleReloadCase;
	if (!TestTrue(TEXT("Script module unload requires a fresh, exclusively opted-in fixture launch on the game thread"),
		IsInGameThread() && !bStarted && (bReload || Parameters == ScriptModuleUnloadCase)
		&& IsScriptModuleUnloadFixtureLaunch(GetBeautifiedTestName(), Parameters)))
	{
		return false;
	}
	bStarted = true;
	if (!TestTrue(TEXT("The fixture starts with an idle engine"), GEngine && Rureal::Interop::GetPendingTaskCount() == 0))
	{
		return false;
	}
	for (const FWorldContext& Context : GEngine->GetWorldContexts())
	{
		if (Context.WorldType == EWorldType::Game || Context.WorldType == EWorldType::PIE)
		{
			AddError(TEXT("Refusing real DLL unload while another play session exists."));
			return false;
		}
	}

	if (bReload)
	{
		return RunScriptModuleReloadCase(*this, GetBeautifiedTestName());
	}

	FScriptModuleUnloadState State;
	URsClass* const PublishedClass = VerifyScriptModuleFixtureReady(*this, State);
	if (PublishedClass == nullptr)
	{
		return false;
	}
	FRurealRuntimeHost& Host = *State.Host;
	// Keep reflection alive so destruction or GC cannot masquerade as clearing a live function's binding.
	const TStrongObjectPtr<URsClass> ScriptClass(PublishedClass);
	const TStrongObjectPtr<URsFunction> ScriptFunction(State.Ping);

	using FCallback = Rureal::KeyedAbi::PayloadCallback;
	using FTimer = uint64 (RUREAL_KEYED_CC *)(UObject*, FCallback, FCallback, void*, float, bool);
	using FLoad = uint64 (RUREAL_KEYED_CC *)(UObject*, const ANSICHAR*, void (*)(void*, uint64, bool), FCallback, void*);
	using FTask = bool (RUREAL_KEYED_CC *)(FCallback, FCallback, void*);
	const auto SetTimer = ResolveUnloadBinding<FTimer>(
		"Bind_UReflection_SetWorldTimer_v1_u64_object_payloadcallback_payloadcallback_ptr_f32_bool_c64");
	const auto RequestLoad = ResolveUnloadBinding<FLoad>(
		"Bind_UReflection_RequestAsyncLoad_v1_u64_object_utf8_asyncloadcallback_payloadcallback_ptr_c64");
	const auto Schedule = ResolveUnloadBinding<FTask>(
		"Bind_UReflection_ScheduleGameThread_v1_bool_payloadcallback_payloadcallback_ptr_c64");
	IConsoleVariable* Delay = IConsoleManager::Get().FindConsoleVariable(TEXT("s.StreamableDelegateDelayFrames"));
	if (!TestTrue(TEXT("World, stream and task bindings are available before unload"), SetTimer && RequestLoad && Schedule && Delay))
	{
		return false;
	}
	const int32 PreviousDelay = Delay->GetInt();
	Delay->SetWithCurrentPriority(1);
	UWorld* Before = UWorld::CreateWorld(EWorldType::Game, false);
	UWorld* After = UWorld::CreateWorld(EWorldType::Game, false);
	ON_SCOPE_EXIT
	{
		if (Before) { Before->DestroyWorld(false); }
		if (After) { After->DestroyWorld(false); }
		Delay->SetWithCurrentPriority(PreviousDelay);
	};
	static FUnloadPayload Payloads[5];
	Payloads[0].bWorldFirst = true;
	Payloads[1].bWorldFirst = true;
	for (FUnloadPayload& Payload : Payloads)
	{
		Payload.NativePath = State.NativeLibraryPath;
		Payload.ExpectedImage = State.ExpectedImage;
		Payload.Ping = ScriptFunction.Get();
	}
	if (!TestTrue(TEXT("Two worlds have outstanding timers and stream requests"), Before && After && Before != After
		&& SetTimer(Before, &FUnloadPayload::Run, &FUnloadPayload::Release, &Payloads[0], 60.f, false)
		&& RequestLoad(Before, "/Engine/BasicShapes/Cube.Cube", &FUnloadPayload::Complete, &FUnloadPayload::Release, &Payloads[1])
		&& SetTimer(After, &FUnloadPayload::Run, &FUnloadPayload::Release, &Payloads[2], 60.f, true)
		&& RequestLoad(After, "/Engine/BasicShapes/Sphere.Sphere", &FUnloadPayload::Complete, &FUnloadPayload::Release, &Payloads[3])
		&& Payloads[0].IsPending() && Payloads[1].IsPending() && Payloads[2].IsPending() && Payloads[3].IsPending()))
	{
		return false;
	}
	Before->DestroyWorld(false);
	Before = nullptr;
	if (!TestTrue(TEXT("World cleanup called Rust only for its two payloads; the other world is still pending"),
		Payloads[0].WasDrained() && Payloads[1].WasDrained() && Payloads[2].IsPending() && Payloads[3].IsPending())
		|| !TestTrue(TEXT("The queued game-thread task is pending at the real shutdown boundary"),
			Schedule(&FUnloadPayload::Run, &FUnloadPayload::Release, &Payloads[4]) && Payloads[4].IsPending()
			&& Rureal::Interop::GetPendingTaskCount() == 1))
	{
		return false;
	}

	// World 清理和 Rust 回调已执行，提交关闭前再次检查隔离边界。
	if (!TestTrue(TEXT("Only the original unloadable fixture remains after world cleanup"),
		IsScriptModuleUnloadFixtureLaunch(GetBeautifiedTestName(), ScriptModuleUnloadCase) && Host.GetNumLoadedModules() == 1
		&& Host.GetLoadedModules()[0].Handle == State.ExpectedImage && Host.GetLoadedModules()[0].Name == ScriptModuleUnloadFixtureName
		&& Host.GetNonUnloadableModules().IsEmpty() && Host.GetNumLiveScriptInstances() == 0
		&& Host.GetTotalActiveCalls() == 0 && Host.FindScriptClass(State.ClassName) == ScriptClass.Get())
		|| !TestTrue(TEXT("The host completes normal shutdown"), Host.Shutdown()))
	{
		return false;
	}

	const bool bClassCleared = TestNull(TEXT("The outgoing class is no longer in the host registry"), Host.FindScriptClass(State.ClassName));
	const bool bBindingCleared = TestNull(TEXT("The retained function no longer has a Rust binding"), ScriptFunction->RustBinding);
	const bool bModulesCleared = TestEqual(TEXT("The host no longer tracks loaded modules"), Host.GetNumLoadedModules(), 0);
	const bool bManifestsCleared = TestTrue(TEXT("The host no longer tracks discovered manifests"), Host.GetManifests().IsEmpty());

	HMODULE RemainingImage = nullptr;
	if (::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *State.NativeLibraryPath, &RemainingImage))
	{
		AddError(TEXT("Windows still reports the fixture DLL loaded after host shutdown."));
		return false;
	}
	const uint32 LoaderError = ::GetLastError();
	if (LoaderError != ERROR_MOD_NOT_FOUND)
	{
		AddError(FString::Printf(TEXT("Windows could not confirm fixture DLL unload (loader error %u)."), LoaderError));
		return false;
	}

	const auto AllDrained = [&]()
	{
		for (const FUnloadPayload& Payload : Payloads)
		{
			if (!Payload.WasDrained()) { return false; }
		}
		return Rureal::Interop::GetPendingTaskCount() == 0;
	};
	const bool bDrainedBeforeUnload = TestTrue(TEXT("All five releases observed the live Rust binding in the staged image"), AllDrained());
	After->DestroyWorld(false);
	After = nullptr;
	if (!TestTrue(TEXT("Destroying the surviving world after DLL removal did not dispatch or release again"), AllDrained())
		|| !bDrainedBeforeUnload)
	{
		return false;
	}
	UE_LOG(LogRureal, Display, TEXT("Script module unload fixture: World -> DLL -> World, pending callbacks=0, resident releases=5, Rust replies=2."));
	UE_LOG(LogRureal, Display, TEXT("Script module unload fixture: Windows loader confirmed DLL absent."));
	return bClassCleared && bBindingCleared && bModulesCleared && bManifestsCleared;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && PLATFORM_WINDOWS && PLATFORM_64BITS
