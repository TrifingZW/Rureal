#include "Runtime/RsAsyncTaskTracker.h"

#include "Async/Async.h"
#include "HAL/Event.h"
#include "HAL/PlatformProcess.h"
#include "HAL/PlatformTime.h"
#include "Interop/RsInterop.h"
#include "Misc/ScopeLock.h"
#include "Rureal.h"

#include <atomic>

struct FRsAsyncTaskTracker::FTask
{
	uint64 Id = 0;
	FTaskFunction Callback = nullptr;
	FTaskFunction Destroy = nullptr;
	void* Payload = nullptr;
	bool bBackground = false;
	bool bStarted = false;
	bool bCanceled = false;
};

FRsAsyncTaskTracker::FRsAsyncTaskTracker()
	: WakeEvent(FPlatformProcess::GetSynchEventFromPool(false))
{
}

FRsAsyncTaskTracker& FRsAsyncTaskTracker::Get()
{
	static FRsAsyncTaskTracker Tracker;
	return Tracker;
}

bool FRsAsyncTaskTracker::ScheduleGameThread(FTaskFunction Callback, FTaskFunction Destroy, void* Payload)
{
	return Schedule(Callback, Destroy, Payload, false);
}

bool FRsAsyncTaskTracker::ScheduleBackground(FTaskFunction Callback, FTaskFunction Destroy, void* Payload)
{
	return Schedule(Callback, Destroy, Payload, true);
}

bool FRsAsyncTaskTracker::Schedule(FTaskFunction Callback, FTaskFunction Destroy, void* Payload, bool bBackground)
{
	if (Callback == nullptr || Destroy == nullptr)
	{
		return false;
	}

	TSharedPtr<FTask, ESPMode::ThreadSafe> Task = MakeShared<FTask, ESPMode::ThreadSafe>();
	{
		FScopeLock Lock(&Mutex);
		if (!bAccepting)
		{
			return false;
		}

		Task->Id = NextTaskId++;
		Task->Callback = Callback;
		Task->Destroy = Destroy;
		Task->Payload = Payload;
		Task->bBackground = bBackground;
		Tasks.Add(Task->Id, Task);
		if (bBackground)
		{
			++BackgroundPending;
		}
	}

	// Tracker 是进程级静态对象，生命周期长于所有 TaskGraph 任务。
	if (bBackground)
	{
		AsyncTask(ENamedThreads::AnyBackgroundThreadNormalTask, [this, Task]()
		{
			Execute(Task);
		});
	}
	else
	{
		AsyncTask(ENamedThreads::GameThread, [this, Task]()
		{
			Execute(Task);
		});
	}

	return true;
}

void FRsAsyncTaskTracker::Execute(const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task)
{
	if (!Task.IsValid())
	{
		return;
	}

	bool bGameThreadTask = false;
	{
		FScopeLock Lock(&Mutex);
		if (Task->bCanceled || Task->bStarted)
		{
			// 已取消的载荷在卸载前由 PrepareForModuleUnload 销毁；这里不再触碰。
			return;
		}

		Task->bStarted = true;
		bGameThreadTask = !Task->bBackground;
		if (bGameThreadTask)
		{
			bGameThreadTaskRunning = true;
		}
	}

	Task->Callback(Task->Payload);

	{
		FScopeLock Lock(&Mutex);
		if (bGameThreadTask)
		{
			bGameThreadTaskRunning = false;
		}
		if (Task->bBackground)
		{
			check(BackgroundPending > 0);
			--BackgroundPending;
			if (BackgroundPending == 0 && WakeEvent != nullptr)
			{
				WakeEvent->Trigger();
			}
		}
		Tasks.Remove(Task->Id);
	}
}

int32 FRsAsyncTaskTracker::GetPendingCount() const
{
	FScopeLock Lock(&Mutex);
	return Tasks.Num();
}

int32 FRsAsyncTaskTracker::GetRunningBackgroundCount() const
{
	FScopeLock Lock(&Mutex);
	int32 Count = 0;
	for (const TPair<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>>& Pair : Tasks)
	{
		if (Pair.Value.IsValid() && Pair.Value->bBackground && Pair.Value->bStarted)
		{
			++Count;
		}
	}
	return Count;
}

bool FRsAsyncTaskTracker::PrepareForModuleUnload(double TimeoutSeconds)
{
	if (!IsInGameThread())
	{
		UE_LOG(LogRureal, Error, TEXT("Task tracker: unload must be prepared on the game thread."));
		return false;
	}

	TArray<TPair<FTaskFunction, void*>> PayloadsToDestroy;
	{
		FScopeLock Lock(&Mutex);
		if (bGameThreadTaskRunning)
		{
			UE_LOG(LogRureal, Error, TEXT("Task tracker: cannot unload from inside a game-thread task."));
			return false;
		}

		bAccepting = false;

		TArray<uint64> ToRemove;
		for (const TPair<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>>& Pair : Tasks)
		{
			const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task = Pair.Value;
			if (!Task.IsValid() || Task->bStarted)
			{
				continue;
			}

			Task->bCanceled = true;
			if (Task->bBackground)
			{
				check(BackgroundPending > 0);
				--BackgroundPending;
			}
			if (Task->Destroy != nullptr)
			{
				PayloadsToDestroy.Emplace(Task->Destroy, Task->Payload);
			}
			Task->Payload = nullptr;
			ToRemove.Add(Pair.Key);
		}
		for (uint64 Id : ToRemove)
		{
			Tasks.Remove(Id);
		}
		if (BackgroundPending == 0 && WakeEvent != nullptr)
		{
			WakeEvent->Trigger();
		}
	}

	// Destroy 回调属于脚本库，必须在库仍加载时调用；放在锁外避免用户析构重入锁。
	for (const TPair<FTaskFunction, void*>& Payload : PayloadsToDestroy)
	{
		if (Payload.Key != nullptr)
		{
			Payload.Key(Payload.Value);
		}
	}

	const double Deadline = FPlatformTime::Seconds() + FMath::Max(0.0, TimeoutSeconds);
	for (;;)
	{
		{
			FScopeLock Lock(&Mutex);
			if (BackgroundPending == 0)
			{
				return true;
			}
		}

		const double Remaining = Deadline - FPlatformTime::Seconds();
		if (Remaining <= 0.0)
		{
			return false;
		}
		if (WakeEvent != nullptr)
		{
			WakeEvent->Wait(FMath::Max(1, static_cast<int32>(Remaining * 1000.0)));
		}
	}
}

void FRsAsyncTaskTracker::Reset()
{
	TArray<TPair<FTaskFunction, void*>> PayloadsToDestroy;
	{
		FScopeLock Lock(&Mutex);
		bAccepting = true;

		TArray<uint64> ToRemove;
		for (const TPair<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>>& Pair : Tasks)
		{
			const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task = Pair.Value;
			if (!Task.IsValid() || Task->bStarted)
			{
				continue;
			}

			Task->bCanceled = true;
			if (Task->bBackground)
			{
				check(BackgroundPending > 0);
				--BackgroundPending;
			}
			if (Task->Destroy != nullptr)
			{
				PayloadsToDestroy.Emplace(Task->Destroy, Task->Payload);
			}
			Task->Payload = nullptr;
			ToRemove.Add(Pair.Key);
		}
		for (uint64 Id : ToRemove)
		{
			Tasks.Remove(Id);
		}
		if (BackgroundPending == 0 && WakeEvent != nullptr)
		{
			WakeEvent->Trigger();
		}
	}

	for (const TPair<FTaskFunction, void*>& Payload : PayloadsToDestroy)
	{
		if (Payload.Key != nullptr)
		{
			Payload.Key(Payload.Value);
		}
	}
}

namespace
{
	std::atomic<int32> GTaskSelfTestCallbacks{0};
	std::atomic<int32> GTaskSelfTestDestroys{0};
	std::atomic<bool> GTaskSelfTestScheduled{false};
	std::atomic<bool> GTaskSelfTestScheduleAccepted{false};
	std::atomic<bool> GTaskSelfTestBackgroundStarted{false};

	void TaskSelfTestCallback(void*)
	{
		++GTaskSelfTestCallbacks;
	}

	void TaskSelfTestDestroy(void*)
	{
		++GTaskSelfTestDestroys;
	}

	void TaskSelfTestBackgroundCallback(void*)
	{
		GTaskSelfTestBackgroundStarted.store(true);
		FPlatformProcess::Sleep(0.05f);
		++GTaskSelfTestCallbacks;
	}
}

bool Rureal::Interop::RunTaskLifecycleSelfTest()
{
	FRsAsyncTaskTracker& Tracker = FRsAsyncTaskTracker::Get();
	Tracker.Reset();

	constexpr int32 MaxWaitMilliseconds = 5000;

	// 从后台线程投递 game-thread 任务，确保它在游戏线程上处于排队而非内联执行状态。
	GTaskSelfTestScheduled.store(false);
	GTaskSelfTestScheduleAccepted.store(false);
	const int32 GameCallbacksBefore = GTaskSelfTestCallbacks.load();
	const int32 GameDestroysBefore = GTaskSelfTestDestroys.load();
	AsyncTask(ENamedThreads::AnyBackgroundThreadNormalTask, [&Tracker]()
	{
		GTaskSelfTestScheduleAccepted.store(
			Tracker.ScheduleGameThread(TaskSelfTestCallback, TaskSelfTestDestroy, nullptr));
		GTaskSelfTestScheduled.store(true);
	});
	for (int32 Attempt = 0; Attempt < MaxWaitMilliseconds && !GTaskSelfTestScheduled.load(); ++Attempt)
	{
		FPlatformProcess::Sleep(0.001f);
	}
	const bool bGameDrained = Tracker.PrepareForModuleUnload(2.0);
	const bool bGamePassed = GTaskSelfTestScheduleAccepted.load()
		&& bGameDrained
		&& GTaskSelfTestCallbacks.load() == GameCallbacksBefore
		&& GTaskSelfTestDestroys.load() == GameDestroysBefore + 1;
	UE_LOG(LogRureal, Log,
		TEXT("Task self-test detail: game accepted=%d scheduled=%d drained=%d callbacks %d->%d destroys %d->%d."),
		GTaskSelfTestScheduleAccepted.load() ? 1 : 0,
		GTaskSelfTestScheduled.load() ? 1 : 0,
		bGameDrained ? 1 : 0,
		GameCallbacksBefore,
		GTaskSelfTestCallbacks.load(),
		GameDestroysBefore,
		GTaskSelfTestDestroys.load());
	Tracker.Reset();

	// 等待后台任务真正开始后再卸载，验证 Prepare 会等待运行中的任务而不是取消它。
	GTaskSelfTestBackgroundStarted.store(false);
	const int32 BackgroundCallbacksBefore = GTaskSelfTestCallbacks.load();
	const int32 BackgroundDestroysBefore = GTaskSelfTestDestroys.load();
	const bool bBackgroundAccepted =
		Tracker.ScheduleBackground(TaskSelfTestBackgroundCallback, TaskSelfTestDestroy, nullptr);
	for (int32 Attempt = 0; Attempt < MaxWaitMilliseconds && !GTaskSelfTestBackgroundStarted.load(); ++Attempt)
	{
		FPlatformProcess::Sleep(0.001f);
	}
	const bool bBackgroundDrained = Tracker.PrepareForModuleUnload(5.0);
	const bool bBackgroundPassed = bBackgroundAccepted
		&& bBackgroundDrained
		&& GTaskSelfTestCallbacks.load() == BackgroundCallbacksBefore + 1
		&& GTaskSelfTestDestroys.load() == BackgroundDestroysBefore;
	Tracker.Reset();

	const bool bPassed = bGamePassed && bBackgroundPassed;
	UE_LOG(LogRureal, Log,
		TEXT("Task self-test: game-thread cancel=%s background wait=%s."),
		bGamePassed ? TEXT("passed") : TEXT("failed"),
		bBackgroundPassed ? TEXT("passed") : TEXT("failed"));
	return bPassed;
}
