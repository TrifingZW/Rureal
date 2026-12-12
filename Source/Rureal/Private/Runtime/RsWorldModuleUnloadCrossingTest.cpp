#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/AssetManager.h"
#include "Engine/Engine.h"
#include "Engine/StreamableManager.h"
#include "Engine/World.h"
#include "HAL/IConsoleManager.h"
#include "HAL/PlatformTime.h"
#include "Interop/RsInterop.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "RsKeyedBinding.h"
#include "UObject/SoftObjectPath.h"

#include <atomic>

namespace RurealWorldModuleUnloadCrossingTest
{

// M4-06: World 销毁与模块卸载交叉场景。
// 计时器、异步加载和排队的任务都在模块卸载前释放，随后销毁 World 不得再次
// 触发载荷析构；重置追踪器后，新的计时器和任务必须重新可用，且 World 清理
// 回调必须重新注册。单独覆盖的 World 计时器清理与任务生命周期自检不在此重复。
namespace
{
	// 虽不会卸载 DLL，但 PrepareForModuleUnload 会清空整个进程的异步工作。
	// 保留无人值守审计路径，不允许在交互式编辑器里运行或在失败清理时误排空。
	bool CanDrainWorldFixture()
	{
		const TCHAR* Args = FCommandLine::GetOriginal();
		return FParse::Param(Args, TEXT("unattended")) && FParse::Param(Args, TEXT("nullrhi"));
	}

	bool HasLivePlayWorld()
	{
		if (GEngine)
		{
			for (const FWorldContext& Context : GEngine->GetWorldContexts())
			{
				if (Context.World() && (Context.WorldType == EWorldType::Game || Context.WorldType == EWorldType::PIE))
				{
					return true;
				}
			}
		}
		return false;
	}

	class FWorldDrainAutomationBase : public FAutomationTestBase
	{
	public:
		using FAutomationTestBase::FAutomationTestBase;

		bool CanRunInEnvironment(const FString&, FString* OutReason, bool* OutWarn) const override
		{
			if (CanDrainWorldFixture()) { return true; }
			if (OutReason) { *OutReason = TEXT("Process-wide drain requires a dedicated -unattended -nullrhi editor."); }
			if (OutWarn) { *OutWarn = false; }
			return false;
		}
	};

	constexpr ANSICHAR UnloadAssetPath[] = "/Engine/BasicShapes/Cube.Cube";
	constexpr ANSICHAR UnloadSecondAssetPath[] = "/Engine/BasicShapes/Sphere.Sphere";

	using FSetWorldTimer = uint64 (RUREAL_KEYED_CC *)(UObject*, Rureal::KeyedAbi::PayloadCallback,
		Rureal::KeyedAbi::PayloadCallback, void*, float, bool);
	using FRequestAsyncLoad = uint64 (RUREAL_KEYED_CC *)(UObject*, const ANSICHAR*,
		void (*)(void*, uint64, bool), Rureal::KeyedAbi::PayloadCallback, void*);
	using FCancelAsyncLoad = bool (RUREAL_KEYED_CC *)(uint64);
	using FScheduleGameThread = bool (RUREAL_KEYED_CC *)(Rureal::KeyedAbi::PayloadCallback,
		Rureal::KeyedAbi::PayloadCallback, void*);

	template <typename T>
	T ResolveBinding(const ANSICHAR* Binder, const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction(Binder, Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FUnloadTimerProbe
	{
		static void OnTimer(void* Payload) { ++static_cast<FUnloadTimerProbe*>(Payload)->Calls; }
		static void OnDestroy(void* Payload) { ++static_cast<FUnloadTimerProbe*>(Payload)->Destructions; }

		int32 Calls = 0;
		int32 Destructions = 0;
	};

	struct FUnloadLoadProbe
	{
		static void OnComplete(void* Payload, uint64 ObjectId, bool bSucceeded)
		{
			FUnloadLoadProbe& Probe = *static_cast<FUnloadLoadProbe*>(Payload);
			++Probe.Completions;
			Probe.ObjectId = ObjectId;
			Probe.bSucceeded = bSucceeded;
		}

		static void OnDestroy(void* Payload)
		{
			++static_cast<FUnloadLoadProbe*>(Payload)->Destructions;
		}

		int32 Completions = 0;
		int32 Destructions = 0;
		uint64 ObjectId = 0;
		bool bSucceeded = false;
		uint64 Id = 0;
		TSharedPtr<FStreamableHandle> Handle;
	};

	// 静态探针：即使清理路径失败，宿主也不会持有已结束测试的栈地址。
	FUnloadTimerProbe GFirstTimer;
	FUnloadTimerProbe GSecondTimer;
	FUnloadTimerProbe GPostResetTimer;
	FUnloadLoadProbe GFirstLoad;
	FUnloadLoadProbe GSecondLoad;

	std::atomic<int32> GUnloadTaskCallbacks{0};
	std::atomic<int32> GUnloadTaskDestroys{0};

	void UnloadTaskCallback(void*)
	{
		GUnloadTaskCallbacks.fetch_add(1, std::memory_order_relaxed);
	}

	void UnloadTaskDestroy(void*)
	{
		GUnloadTaskDestroys.fetch_add(1, std::memory_order_relaxed);
	}

	class FExerciseWorldModuleUnloadCrossing final : public IAutomationLatentCommand
	{
	public:
		FExerciseWorldModuleUnloadCrossing(FAutomationTestBase& InTest, FSetWorldTimer InSetTimer,
			FRequestAsyncLoad InRequestLoad, FCancelAsyncLoad InCancelLoad,
			FScheduleGameThread InScheduleGameThread)
			: Test(InTest)
			, SetTimer(InSetTimer)
			, RequestLoad(InRequestLoad)
			, CancelLoad(InCancelLoad)
			, ScheduleGameThread(InScheduleGameThread)
		{
		}

		~FExerciseWorldModuleUnloadCrossing() override
		{
			CleanUp();
		}

		bool Update() override
		{
			if (!bStarted)
			{
				return !Start();
			}

			if (!bTaskObserved
				&& GUnloadTaskCallbacks.load(std::memory_order_relaxed) == 0
				&& FPlatformTime::Seconds() < Deadline)
			{
				return false;
			}
			bTaskObserved = true;

			if (GUnloadTaskCallbacks.load(std::memory_order_relaxed) != 1)
			{
				Test.AddError(TEXT("The game-thread task scheduled after module reset did not run exactly once."));
			}
			Test.TestEqual(TEXT("A successful task does not use the cancellation destructor"),
				GUnloadTaskDestroys.load(std::memory_order_relaxed), 0);
			Test.TestEqual(TEXT("No tracked task remains after the reset task ran"),
				Rureal::Interop::GetPendingTaskCount(), 0);

			Test.TestEqual(TEXT("The post-reset timer has not fired before teardown"),
				GPostResetTimer.Calls, 0);
			Test.TestEqual(TEXT("The post-reset timer still owns its payload before teardown"),
				GPostResetTimer.Destructions, 0);
			DestroyWorld(PostResetWorld);
			Test.TestEqual(TEXT("World teardown after module reset released the timer payload once"),
				GPostResetTimer.Destructions, 1);
			Test.TestEqual(TEXT("The post-reset timer never fired"), GPostResetTimer.Calls, 0);

			RestoreDelegateDelay();
			return true;
		}

	private:
		bool Start()
		{
			bStarted = true;
			if (!Test.TestTrue(TEXT("The process-wide drain starts on an idle, isolated game thread"),
				IsInGameThread() && CanDrainWorldFixture() && !HasLivePlayWorld()
				&& Rureal::Interop::GetPendingTaskCount() == 0))
			{
				return false;
			}

			GFirstTimer = {};
			GSecondTimer = {};
			GPostResetTimer = {};
			GFirstLoad = {};
			GSecondLoad = {};
			GUnloadTaskCallbacks.store(0, std::memory_order_relaxed);
			GUnloadTaskDestroys.store(0, std::memory_order_relaxed);

			FirstWorld = UWorld::CreateWorld(EWorldType::Game, false);
			SecondWorld = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("The first unload world was created"), FirstWorld)
				|| !Test.TestNotNull(TEXT("The second unload world was created"), SecondWorld))
			{
				return false;
			}

			IConsoleVariable* DelegateDelay = IConsoleManager::Get().FindConsoleVariable(
				TEXT("s.StreamableDelegateDelayFrames"));
			if (!Test.TestNotNull(TEXT("The streamable delegate delay setting exists"), DelegateDelay))
			{
				return false;
			}
			PreviousDelay = DelegateDelay->GetInt();
			if (PreviousDelay != 1)
			{
				DelegateDelay->SetWithCurrentPriority(1);
			}

			const FSoftObjectPath AssetPath{UTF8_TO_TCHAR(UnloadAssetPath)};
			const FSoftObjectPath SecondAssetPath{UTF8_TO_TCHAR(UnloadSecondAssetPath)};
			FStreamableManager& Manager = UAssetManager::Get().GetStreamableManager();

			const uint64 FirstTimerId = SetTimer(FirstWorld, FUnloadTimerProbe::OnTimer,
				FUnloadTimerProbe::OnDestroy, &GFirstTimer, 5.0f, false);
			const uint64 SecondTimerId = SetTimer(SecondWorld, FUnloadTimerProbe::OnTimer,
				FUnloadTimerProbe::OnDestroy, &GSecondTimer, 5.0f, false);
			if (!Test.TestTrue(TEXT("The first world registered a timer"), FirstTimerId != 0)
				|| !Test.TestTrue(TEXT("The second world registered a timer"), SecondTimerId != 0))
			{
				return false;
			}

			TArray<TSharedRef<FStreamableHandle>> ExistingHandles;
			Manager.GetActiveHandles(AssetPath, ExistingHandles, true);
			GFirstLoad.Id = RequestLoad(FirstWorld, UnloadAssetPath, FUnloadLoadProbe::OnComplete,
				FUnloadLoadProbe::OnDestroy, &GFirstLoad);
			GFirstLoad.Handle = CaptureNewHandle(Manager, AssetPath, ExistingHandles);

			ExistingHandles.Reset();
			Manager.GetActiveHandles(SecondAssetPath, ExistingHandles, true);
			GSecondLoad.Id = RequestLoad(SecondWorld, UnloadSecondAssetPath, FUnloadLoadProbe::OnComplete,
				FUnloadLoadProbe::OnDestroy, &GSecondLoad);
			GSecondLoad.Handle = CaptureNewHandle(Manager, SecondAssetPath, ExistingHandles);

			if (!Test.TestTrue(TEXT("The first world requested an async load"), GFirstLoad.Id != 0)
				|| !Test.TestTrue(TEXT("The second world requested an async load"), GSecondLoad.Id != 0)
				|| !Test.TestTrue(TEXT("The first request started one managed handle"),
					GFirstLoad.Handle.IsValid())
				|| !Test.TestTrue(TEXT("The second request started one managed handle"),
					GSecondLoad.Handle.IsValid()))
			{
				return false;
			}

			Test.TestEqual(TEXT("The first world's load has not completed before unload"),
				GFirstLoad.Completions, 0);
			Test.TestEqual(TEXT("The second world's load has not completed before unload"),
				GSecondLoad.Completions, 0);

			// Module unload stops callbacks before it releases each payload. Worlds stay
			// alive across the drain, so a later world teardown must not release again.
			bDrainStarted = true;
			if (!Test.TestTrue(TEXT("Module unload drained the pending work"),
				Rureal::Interop::PrepareForModuleUnload(5.0)))
			{
				return false;
			}

			Test.TestEqual(TEXT("Module unload released the first world's timer payload once"),
				GFirstTimer.Destructions, 1);
			Test.TestEqual(TEXT("Module unload released the second world's timer payload once"),
				GSecondTimer.Destructions, 1);
			Test.TestEqual(TEXT("The first world's timer never fired during unload"), GFirstTimer.Calls, 0);
			Test.TestEqual(TEXT("The second world's timer never fired during unload"), GSecondTimer.Calls, 0);
			Test.TestEqual(TEXT("Module unload released the first load's payload once"),
				GFirstLoad.Destructions, 1);
			Test.TestEqual(TEXT("Module unload released the second load's payload once"),
				GSecondLoad.Destructions, 1);
			Test.TestEqual(TEXT("Module unload did not complete the first load"), GFirstLoad.Completions, 0);
			Test.TestEqual(TEXT("Module unload did not complete the second load"), GSecondLoad.Completions, 0);
			Test.TestTrue(TEXT("Module unload cancelled the first underlying handle"),
				GFirstLoad.Handle->WasCanceled());
			Test.TestTrue(TEXT("Module unload cancelled the second underlying handle"),
				GSecondLoad.Handle->WasCanceled());
			Test.TestFalse(TEXT("The first load is no longer cancellable"), CancelLoad(GFirstLoad.Id));
			Test.TestFalse(TEXT("The second load is no longer cancellable"), CancelLoad(GSecondLoad.Id));
			Test.TestEqual(TEXT("No task remains tracked after module unload"),
				Rureal::Interop::GetPendingTaskCount(), 0);

			// New submissions are rejected while the tracker is still draining.
			Test.TestFalse(TEXT("Task submission is rejected while unloaded"),
				ScheduleGameThread(UnloadTaskCallback, UnloadTaskDestroy, nullptr));
			Test.TestEqual(TEXT("A rejected task never ran"), GUnloadTaskCallbacks.load(), 0);
			Test.TestEqual(TEXT("A rejected task did not use the cancellation destructor"),
				GUnloadTaskDestroys.load(), 0);

			// Repeated unload preparation is a no-op and must not double-destroy.
			if (!Test.TestTrue(TEXT("Repeated module unload preparation succeeds"),
				Rureal::Interop::PrepareForModuleUnload(5.0)))
			{
				return false;
			}
			Test.TestEqual(TEXT("Repeated module unload did not release the timer payload again"),
				GFirstTimer.Destructions + GSecondTimer.Destructions, 2);
			Test.TestEqual(TEXT("Repeated module unload did not release the load payload again"),
				GFirstLoad.Destructions + GSecondLoad.Destructions, 2);

			DestroyWorld(FirstWorld);
			DestroyWorld(SecondWorld);
			Test.TestEqual(TEXT("World teardown after module unload did not release the timer payload again"),
				GFirstTimer.Destructions + GSecondTimer.Destructions, 2);
			Test.TestEqual(TEXT("World teardown after module unload did not release the load payload again"),
				GFirstLoad.Destructions + GSecondLoad.Destructions, 2);

			// Reset restores acceptance and re-registers the world cleanup hook on demand.
			Rureal::Interop::ResetTaskTracker();
			bDrainStarted = false;
			Test.TestTrue(TEXT("Task submission is accepted after the module tracker resets"),
				ScheduleGameThread(UnloadTaskCallback, UnloadTaskDestroy, nullptr));

			PostResetWorld = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("The post-reset world was created"), PostResetWorld))
			{
				return false;
			}
			const uint64 PostResetTimerId = SetTimer(PostResetWorld, FUnloadTimerProbe::OnTimer,
				FUnloadTimerProbe::OnDestroy, &GPostResetTimer, 5.0f, false);
			if (!Test.TestTrue(TEXT("A new timer registers after module reset"), PostResetTimerId != 0))
			{
				return false;
			}

			Deadline = FPlatformTime::Seconds() + 5.0;
			return true;
		}

		static void DestroyWorld(UWorld*& World)
		{
			if (World != nullptr)
			{
				World->DestroyWorld(false);
				World = nullptr;
			}
		}

		static TSharedPtr<FStreamableHandle> CaptureNewHandle(FStreamableManager& Manager,
			const FSoftObjectPath& Path, const TArray<TSharedRef<FStreamableHandle>>& ExistingHandles)
		{
			TArray<TSharedRef<FStreamableHandle>> ActiveHandles;
			Manager.GetActiveHandles(Path, ActiveHandles, true);
			ActiveHandles.RemoveAll([&ExistingHandles](const TSharedRef<FStreamableHandle>& Handle)
			{
				return ExistingHandles.Contains(Handle);
			});
			if (ActiveHandles.Num() != 1)
			{
				return nullptr;
			}
			return ActiveHandles[0];
		}

		void RestoreDelegateDelay()
		{
			if (PreviousDelay < 0)
			{
				return;
			}
			if (IConsoleVariable* DelegateDelay = IConsoleManager::Get().FindConsoleVariable(
				TEXT("s.StreamableDelegateDelayFrames")))
			{
				DelegateDelay->SetWithCurrentPriority(PreviousDelay);
			}
			PreviousDelay = -1;
		}

		void CleanUp()
		{
			if (IsInGameThread() && bDrainStarted && CanDrainWorldFixture())
			{
				// 失败退出时才恢复；成功路径不再排空其它任务。
				Rureal::Interop::ResetTaskTracker();
			}

			DestroyWorld(FirstWorld);
			DestroyWorld(SecondWorld);
			DestroyWorld(PostResetWorld);

			if (GFirstLoad.Id != 0)
			{
				CancelLoad(GFirstLoad.Id);
				GFirstLoad.Id = 0;
			}
			if (GSecondLoad.Id != 0)
			{
				CancelLoad(GSecondLoad.Id);
				GSecondLoad.Id = 0;
			}
			if (GFirstLoad.Handle.IsValid())
			{
				GFirstLoad.Handle->ReleaseHandle();
				GFirstLoad.Handle.Reset();
			}
			if (GSecondLoad.Handle.IsValid())
			{
				GSecondLoad.Handle->ReleaseHandle();
				GSecondLoad.Handle.Reset();
			}
			RestoreDelegateDelay();
		}

		FAutomationTestBase& Test;
		FSetWorldTimer SetTimer;
		FRequestAsyncLoad RequestLoad;
		FCancelAsyncLoad CancelLoad;
		FScheduleGameThread ScheduleGameThread;
		UWorld* FirstWorld = nullptr;
		UWorld* SecondWorld = nullptr;
		UWorld* PostResetWorld = nullptr;
		double Deadline = 0.0;
		int32 PreviousDelay = -1;
		bool bStarted = false;
		bool bTaskObserved = false;
		bool bDrainStarted = false;
	};
}

IMPLEMENT_CUSTOM_SIMPLE_AUTOMATION_TEST(
	FRsWorldModuleUnloadCrossingTest, FWorldDrainAutomationBase,
	"Rureal.Runtime.WorldModuleUnloadCrossing",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsWorldModuleUnloadCrossingTest::RunTest(const FString& Parameters)
{
	if (!CanDrainWorldFixture())
	{
		AddError(TEXT("Refusing to drain the global task tracker in an interactive editor."));
		return false;
	}
	const FSetWorldTimer SetTimer = ResolveBinding<FSetWorldTimer>("Bind_UReflection",
		"Bind_UReflection_SetWorldTimer_v1_u64_object_payloadcallback_payloadcallback_ptr_f32_bool_c64");
	const FRequestAsyncLoad RequestLoad = ResolveBinding<FRequestAsyncLoad>("Bind_UReflection",
		"Bind_UReflection_RequestAsyncLoad_v1_u64_object_utf8_asyncloadcallback_payloadcallback_ptr_c64");
	const FCancelAsyncLoad CancelLoad = ResolveBinding<FCancelAsyncLoad>("Bind_UReflection",
		"Bind_UReflection_CancelAsyncLoad_v1_bool_u64_c64");
	const FScheduleGameThread ScheduleGameThread = ResolveBinding<FScheduleGameThread>("Bind_UReflection",
		"Bind_UReflection_ScheduleGameThread_v1_bool_payloadcallback_payloadcallback_ptr_c64");
	if (!TestTrue(TEXT("The unload crossing bindings are registered"),
		SetTimer != nullptr && RequestLoad != nullptr
			&& CancelLoad != nullptr && ScheduleGameThread != nullptr))
	{
		return false;
	}

	ADD_LATENT_AUTOMATION_COMMAND(FExerciseWorldModuleUnloadCrossing(
		*this, SetTimer, RequestLoad, CancelLoad, ScheduleGameThread));
	return true;
}

} // namespace RurealWorldModuleUnloadCrossingTest
#endif // WITH_DEV_AUTOMATION_TESTS
