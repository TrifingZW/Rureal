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
	uint64 Token = 0;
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
	// Process-lifetime singleton: the pooled event is intentionally retained,
	// because returning it during static teardown can race platform shutdown.
}

FRsAsyncTaskTracker& FRsAsyncTaskTracker::Get()
{
	static FRsAsyncTaskTracker Tracker;
	return Tracker;
}

FRsAsyncTaskTracker::FEntryScope::FEntryScope(FRsAsyncTaskTracker& InTracker)
	: Tracker(InTracker)
{
	check(IsInGameThread() && Tracker.ActiveEntryScope == nullptr);
	Tracker.ActiveEntryScope = this;
}

FRsAsyncTaskTracker::FEntryScope::~FEntryScope()
{
	check(IsInGameThread());
	if (!StagedTasks.IsEmpty())
	{
		Cancel();
	}
	if (Tracker.ActiveEntryScope == this)
	{
		Tracker.ActiveEntryScope = nullptr;
	}
}

void FRsAsyncTaskTracker::FEntryScope::EndCapture()
{
	check(IsInGameThread() && Tracker.ActiveEntryScope == this && !bCanceling);
	Tracker.ActiveEntryScope = nullptr;
}

void FRsAsyncTaskTracker::FEntryScope::Commit()
{
	check(IsInGameThread() && Tracker.ActiveEntryScope != this && !bCanceling);
	for (const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task : StagedTasks)
	{
		{
			FScopeLock Lock(&Tracker.Mutex);
			if (Task->bCanceled)
			{
				continue;
			}
		}
		Tracker.Dispatch(Task);
	}
	StagedTasks.Reset();
}

void FRsAsyncTaskTracker::FEntryScope::Cancel()
{
	check(IsInGameThread());
	bCanceling = true;
	TArray<FCanceledPayload> PayloadsToDestroy;
	{
		FScopeLock Lock(&Tracker.Mutex);
		for (const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task : StagedTasks)
		{
			if (!Task->bCanceled)
			{
				Tracker.CancelTaskLocked(*Task, PayloadsToDestroy);
				Tracker.Tasks.Remove(Task->Id);
			}
		}
		Tracker.SignalNoBackgroundWorkLocked();
	}
	StagedTasks.Reset();
	DestroyCanceledPayloads(PayloadsToDestroy);
}

bool FRsAsyncTaskTracker::ScheduleGameThread(FTaskFunction Callback, FTaskFunction Destroy, void* Payload)
{
	return Schedule(Callback, Destroy, Payload, false, 0);
}

bool FRsAsyncTaskTracker::ScheduleBackground(FTaskFunction Callback, FTaskFunction Destroy, void* Payload)
{
	return Schedule(Callback, Destroy, Payload, true, 0);
}

bool FRsAsyncTaskTracker::ScheduleGameThreadForToken(
	FTaskFunction Callback, FTaskFunction Destroy, void* Payload, uint64 Token)
{
	return Schedule(Callback, Destroy, Payload, false, Token);
}

bool FRsAsyncTaskTracker::ScheduleBackgroundForToken(
	FTaskFunction Callback, FTaskFunction Destroy, void* Payload, uint64 Token)
{
	return Schedule(Callback, Destroy, Payload, true, Token);
}

bool FRsAsyncTaskTracker::Schedule(
	FTaskFunction Callback, FTaskFunction Destroy, void* Payload, bool bBackground, uint64 Token)
{
	if (Callback == nullptr || Destroy == nullptr)
	{
		return false;
	}

	FEntryScope* const EntryScope = IsInGameThread() ? ActiveEntryScope : nullptr;
	if (EntryScope != nullptr && EntryScope->bCanceling)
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
		Task->Token = Token;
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

	if (EntryScope != nullptr)
	{
		EntryScope->StagedTasks.Add(Task);
	}
	else
	{
		Dispatch(Task);
	}
	return true;
}

int32 FRsAsyncTaskTracker::CancelQueuedTasksForToken(uint64 Token)
{
	if (Token == 0)
	{
		return 0;
	}

	TArray<FCanceledPayload> PayloadsToDestroy;
	int32 Canceled = 0;
	{
		FScopeLock Lock(&Mutex);
		TArray<uint64> ToRemove;
		for (const TPair<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>>& Pair : Tasks)
		{
			const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task = Pair.Value;
			if (!Task.IsValid() || Task->Token != Token || Task->bStarted)
			{
				continue;
			}
			CancelTaskLocked(*Task, PayloadsToDestroy);
			ToRemove.Add(Pair.Key);
			++Canceled;
		}
		for (uint64 Id : ToRemove)
		{
			Tasks.Remove(Id);
		}
		if (Canceled > 0)
		{
			SignalNoBackgroundWorkLocked();
		}
	}

	// Destroy runs script code; never call it under the tracker lock.
	DestroyCanceledPayloads(PayloadsToDestroy);
	return Canceled;
}

int32 FRsAsyncTaskTracker::CountStartedTasksForToken(uint64 Token) const
{
	if (Token == 0)
	{
		return 0;
	}

	FScopeLock Lock(&Mutex);
	int32 Count = 0;
	for (const TPair<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>>& Pair : Tasks)
	{
		if (Pair.Value.IsValid() && Pair.Value->Token == Token && Pair.Value->bStarted)
		{
			++Count;
		}
	}
	return Count;
}

int32 FRsAsyncTaskTracker::CountTasksForToken(uint64 Token) const
{
	if (Token == 0)
	{
		return 0;
	}

	FScopeLock Lock(&Mutex);
	int32 Count = 0;
	for (const TPair<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>>& Pair : Tasks)
	{
		if (Pair.Value.IsValid() && Pair.Value->Token == Token)
		{
			++Count;
		}
	}
	return Count;
}

bool FRsAsyncTaskTracker::WaitForTasksForToken(uint64 Token, double TimeoutSeconds)
{
	if (!IsInGameThread())
	{
		UE_LOG(LogRureal, Error, TEXT("Task tracker: token wait must run on the game thread."));
		return false;
	}

	if (Token == 0)
	{
		return true;
	}

	const double Deadline = FPlatformTime::Seconds() + FMath::Max(0.0, TimeoutSeconds);
	for (;;)
	{
		if (CountTasksForToken(Token) == 0)
		{
			return true;
		}

		if (FPlatformTime::Seconds() >= Deadline)
		{
			return false;
		}
		// Poll instead of using WakeEvent: an unrelated background task may keep
		// BackgroundPending above zero and the event silent.
		FPlatformProcess::Sleep(0.001f);
	}
}

void FRsAsyncTaskTracker::Dispatch(const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task)
{
	// The process-wide tracker outlives its TaskGraph work.
	if (Task->bBackground)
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
}

void FRsAsyncTaskTracker::CancelTaskLocked(FTask& Task, TArray<FCanceledPayload>& PayloadsToDestroy)
{
	check(!Task.bCanceled && !Task.bStarted);
	Task.bCanceled = true;
	if (Task.bBackground)
	{
		check(BackgroundPending > 0);
		--BackgroundPending;
	}
	PayloadsToDestroy.Emplace(Task.Destroy, Task.Payload);
	Task.Callback = nullptr;
	Task.Destroy = nullptr;
	Task.Payload = nullptr;
}

void FRsAsyncTaskTracker::SignalNoBackgroundWorkLocked()
{
	if (BackgroundPending == 0 && WakeEvent != nullptr)
	{
		WakeEvent->Trigger();
	}
}

void FRsAsyncTaskTracker::DestroyCanceledPayloads(const TArray<FCanceledPayload>& PayloadsToDestroy)
{
	// Destroy can reenter the host. Never call it under the tracker lock.
	for (const FCanceledPayload& Payload : PayloadsToDestroy)
	{
		Payload.Key(Payload.Value);
	}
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
			// Cancellation already claimed the payload; the queued closure is inert.
			return;
		}

		Task->bStarted = true;
		bGameThreadTask = !Task->bBackground;
		if (bGameThreadTask)
		{
			++ActiveGameThreadTasks;
		}
	}

	if (bGameThreadTask)
	{
		// A queued task pumped reentrantly is not part of the entry that pumped it.
		TGuardValue<FEntryScope*> EntryScope(ActiveEntryScope, nullptr);
		Task->Callback(Task->Payload);
	}
	else
	{
		Task->Callback(Task->Payload);
	}

	{
		FScopeLock Lock(&Mutex);
		if (bGameThreadTask)
		{
			check(ActiveGameThreadTasks > 0);
			--ActiveGameThreadTasks;
		}
		if (Task->bBackground)
		{
			check(BackgroundPending > 0);
			--BackgroundPending;
			SignalNoBackgroundWorkLocked();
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

	{
		FScopeLock Lock(&Mutex);
		if (ActiveGameThreadTasks != 0)
		{
			UE_LOG(LogRureal, Error, TEXT("Task tracker: cannot unload from inside a game-thread task."));
			return false;
		}

		bAccepting = false;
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
			FScopeLock Lock(&Mutex);
			bAccepting = true;
			return false;
		}
		if (WakeEvent != nullptr)
		{
			WakeEvent->Wait(FMath::Max(1, static_cast<int32>(Remaining * 1000.0)));
		}
	}
}

void FRsAsyncTaskTracker::CommitModuleUnload()
{
	TArray<FCanceledPayload> PayloadsToDestroy;
	{
		FScopeLock Lock(&Mutex);
		TArray<uint64> ToRemove;
		for (const TPair<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>>& Pair : Tasks)
		{
			const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task = Pair.Value;
			if (!Task.IsValid() || Task->bStarted)
			{
				continue;
			}

			CancelTaskLocked(*Task, PayloadsToDestroy);
			ToRemove.Add(Pair.Key);
		}
		for (uint64 Id : ToRemove)
		{
			Tasks.Remove(Id);
		}
		if (!ToRemove.IsEmpty())
		{
			SignalNoBackgroundWorkLocked();
		}
	}

	DestroyCanceledPayloads(PayloadsToDestroy);
}

void FRsAsyncTaskTracker::Reset()
{
	// Restore acceptance only. Queued work may belong to another live module,
	// so Reset must not cancel it.
	FScopeLock Lock(&Mutex);
	bAccepting = true;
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
	// A private token keeps the self-test from cancelling work owned by live modules.
	static std::atomic<uint64> NextSelfTestToken{0x5253525445535401ULL};
	const uint64 Token = NextSelfTestToken.fetch_add(1, std::memory_order_relaxed);

	constexpr int32 MaxWaitMilliseconds = 5000;

	// 从后台线程投递 game-thread 任务，确保它在游戏线程上处于排队而非内联执行状态。
	GTaskSelfTestScheduled.store(false);
	GTaskSelfTestScheduleAccepted.store(false);
	const int32 GameCallbacksBefore = GTaskSelfTestCallbacks.load();
	const int32 GameDestroysBefore = GTaskSelfTestDestroys.load();
	AsyncTask(ENamedThreads::AnyBackgroundThreadNormalTask, [&Tracker, Token]()
	{
		GTaskSelfTestScheduleAccepted.store(
			Tracker.ScheduleGameThreadForToken(TaskSelfTestCallback, TaskSelfTestDestroy, nullptr, Token));
		GTaskSelfTestScheduled.store(true);
	});
	for (int32 Attempt = 0; Attempt < MaxWaitMilliseconds && !GTaskSelfTestScheduled.load(); ++Attempt)
	{
		FPlatformProcess::Sleep(0.001f);
	}
	const int32 GameCanceled = Tracker.CancelQueuedTasksForToken(Token);
	const bool bGamePassed = GTaskSelfTestScheduleAccepted.load()
		&& GameCanceled == 1
		&& GTaskSelfTestCallbacks.load() == GameCallbacksBefore
		&& GTaskSelfTestDestroys.load() == GameDestroysBefore + 1;
	UE_LOG(LogRureal, Log,
		TEXT("Task self-test detail: game accepted=%d scheduled=%d canceled=%d callbacks %d->%d destroys %d->%d."),
		GTaskSelfTestScheduleAccepted.load() ? 1 : 0,
		GTaskSelfTestScheduled.load() ? 1 : 0,
		GameCanceled,
		GameCallbacksBefore,
		GTaskSelfTestCallbacks.load(),
		GameDestroysBefore,
		GTaskSelfTestDestroys.load());

	// 等待后台任务真正开始后再等待，验证运行中的任务不会被取消。
	GTaskSelfTestBackgroundStarted.store(false);
	const int32 BackgroundCallbacksBefore = GTaskSelfTestCallbacks.load();
	const int32 BackgroundDestroysBefore = GTaskSelfTestDestroys.load();
	const bool bBackgroundAccepted = Tracker.ScheduleBackgroundForToken(
		TaskSelfTestBackgroundCallback, TaskSelfTestDestroy, nullptr, Token);
	for (int32 Attempt = 0; Attempt < MaxWaitMilliseconds && !GTaskSelfTestBackgroundStarted.load(); ++Attempt)
	{
		FPlatformProcess::Sleep(0.001f);
	}
	const bool bBackgroundDrained = Tracker.WaitForTasksForToken(Token, 5.0);
	const bool bBackgroundPassed = bBackgroundAccepted
		&& GTaskSelfTestBackgroundStarted.load()
		&& bBackgroundDrained
		&& GTaskSelfTestCallbacks.load() == BackgroundCallbacksBefore + 1
		&& GTaskSelfTestDestroys.load() == BackgroundDestroysBefore;
	// Best-effort cleanup if the background task never started.
	Tracker.CancelQueuedTasksForToken(Token);

	const bool bPassed = bGamePassed && bBackgroundPassed;
	UE_LOG(LogRureal, Log,
		TEXT("Task self-test: game-thread cancel=%s background wait=%s."),
		bGamePassed ? TEXT("passed") : TEXT("failed"),
		bBackgroundPassed ? TEXT("passed") : TEXT("failed"));
	return bPassed;
}
