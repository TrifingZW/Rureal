#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && PLATFORM_WINDOWS && PLATFORM_64BITS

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

		bool IsPending() const { return Calls == 0 && Releases == 0 && RustReplies == 0; }
		bool WasDrained() const { return Calls == 0 && Releases == 1 && bBindingResident && RustReplies == (bWorldFirst ? 1 : 0); }
	};

	template <typename T>
	T ResolveUnloadBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	bool IsScriptModuleUnloadFixtureLaunch(const FString& TestPath)
	{
		const TCHAR* CommandLine = FCommandLine::GetOriginal();
		FString ExecCommands;
		FString TestExit;
		if (!FParse::Param(CommandLine, TEXT("RurealScriptModuleUnloadFixture"))
			|| !FParse::Param(CommandLine, TEXT("unattended"))
			|| !FParse::Param(CommandLine, TEXT("nullrhi"))
			|| !FParse::Value(CommandLine, TEXT("ExecCmds="), ExecCommands)
			|| ExecCommands != FString::Printf(TEXT("Automation RunTests %s.%s"), *TestPath, ScriptModuleUnloadCase)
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
}

IMPLEMENT_COMPLEX_AUTOMATION_TEST(FRsScriptModuleUnloadTest, "Rureal.Isolated.ScriptModuleUnload",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

void FRsScriptModuleUnloadTest::GetTests(TArray<FString>& OutBeautifiedNames, TArray<FString>& OutTestCommands) const
{
	if (IsScriptModuleUnloadFixtureLaunch(GetBeautifiedTestName()))
	{
		OutBeautifiedNames.Add(ScriptModuleUnloadCase);
		OutTestCommands.Add(ScriptModuleUnloadCase);
	}
}

bool FRsScriptModuleUnloadTest::RunTest(const FString& Parameters)
{
	static bool bStarted = false;
	if (!TestTrue(TEXT("Script module unload requires a fresh, exclusively opted-in fixture launch on the game thread"),
		IsInGameThread() && !bStarted && Parameters == ScriptModuleUnloadCase
		&& IsScriptModuleUnloadFixtureLaunch(GetBeautifiedTestName())))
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

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString ExpectedRuntime = FPaths::ConvertRelativePathToFull(FPaths::Combine(FPaths::ProjectDir(), TEXT("Binaries/Rust/Win64")));
	const FString LibraryPath = FPaths::Combine(ExpectedRuntime, TEXT("rureal_callback_unload_fixture.dll"));
	if (!TestTrue(TEXT("Normal startup found and loaded only the staged fixture manifest and DLL"),
		FPaths::IsSamePath(Host.GetRuntimeRootDir(), ExpectedRuntime)
		&& Host.GetManifests().Num() == 1 && Host.GetManifests()[0].Name == ScriptModuleUnloadFixtureName
		&& Host.GetNumLoadedModules() == 1 && Host.GetLoadedModules()[0].Name == ScriptModuleUnloadFixtureName
		&& FPaths::IsSamePath(Host.GetLoadedModules()[0].LibraryPath, LibraryPath)
		&& Host.GetNonUnloadableModules().IsEmpty() && Host.GetNumLiveScriptInstances() == 0))
	{
		return false;
	}

	// Use a full native path and do not take a DLL reference that would interfere with shutdown.
	void* const ExpectedImage = Host.GetLoadedModules()[0].Handle;
	FString NativeLibraryPath = LibraryPath;
	NativeLibraryPath.ReplaceInline(TEXT("/"), TEXT("\\"));
	{
		HMODULE LoadedImage = nullptr;
		if (!TestTrue(TEXT("Windows identifies the staged image as the same DLL held by the host"),
			::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *NativeLibraryPath, &LoadedImage)
			&& LoadedImage == ExpectedImage))
		{
			return false;
		}
	}

	const FName ClassName(TEXT("URurealCallbackUnloadFixture"));
	const FName FunctionName(TEXT("Ping"));
	// Keep reflection alive so destruction or GC cannot masquerade as clearing a live function's binding.
	const TStrongObjectPtr<URsClass> ScriptClass(Host.FindScriptClass(ClassName));
	if (!TestNotNull(TEXT("The fixture class is published in the host registry"), ScriptClass.Get()))
	{
		return false;
	}
	const TStrongObjectPtr<URsFunction> ScriptFunction(Cast<URsFunction>(ScriptClass->FindFunctionByName(FunctionName)));
	if (!TestTrue(TEXT("The reflected fixture function has a Rust invocation binding before shutdown"),
		ScriptFunction.Get() != nullptr && ScriptFunction->RustBinding != nullptr && ScriptFunction->RustBinding->Invoke != nullptr))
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
		Payload.NativePath = NativeLibraryPath;
		Payload.ExpectedImage = ExpectedImage;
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
		IsScriptModuleUnloadFixtureLaunch(GetBeautifiedTestName()) && Host.GetNumLoadedModules() == 1
		&& Host.GetLoadedModules()[0].Handle == ExpectedImage && Host.GetLoadedModules()[0].Name == ScriptModuleUnloadFixtureName
		&& Host.GetNonUnloadableModules().IsEmpty() && Host.GetNumLiveScriptInstances() == 0
		&& Host.GetTotalActiveCalls() == 0 && Host.FindScriptClass(ClassName) == ScriptClass.Get())
		|| !TestTrue(TEXT("The host completes normal shutdown"), Host.Shutdown()))
	{
		return false;
	}

	const bool bClassCleared = TestNull(TEXT("The outgoing class is no longer in the host registry"), Host.FindScriptClass(ClassName));
	const bool bBindingCleared = TestNull(TEXT("The retained function no longer has a Rust binding"), ScriptFunction->RustBinding);
	const bool bModulesCleared = TestEqual(TEXT("The host no longer tracks loaded modules"), Host.GetNumLoadedModules(), 0);
	const bool bManifestsCleared = TestTrue(TEXT("The host no longer tracks discovered manifests"), Host.GetManifests().IsEmpty());

	HMODULE RemainingImage = nullptr;
	if (::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *NativeLibraryPath, &RemainingImage))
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
