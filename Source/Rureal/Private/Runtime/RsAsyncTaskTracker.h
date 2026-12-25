#pragma once

#include "CoreMinimal.h"

class FEvent;

/**
 * 跟踪脚本库投递到 TaskGraph 的任务。
 *
 * 任务载荷与回调函数指针都属于脚本动态库，因此在卸载任何脚本库之前，必须：
 * 1. 拒绝新任务；
 * 2. 取消尚未开始的任务，并在库仍加载时调用其 Destroy 回调；payload 可以为空，回调需自行处理；
 * 3. 等待已经开始的后台任务完成；
 * 4. 对已经排队但尚未执行的 game-thread 任务，执行时只观察取消标记，不再进入脚本库。
 */
class FRsAsyncTaskTracker
{
	struct FTask;

public:
	using FTaskFunction = void (*)(void*);

	FRsAsyncTaskTracker();

	static FRsAsyncTaskTracker& Get();

	// Owns only tracker submissions on the game-thread entry stack. The entry
	// must not wait for these tasks: neither queue receives them until commit.
	class FEntryScope
	{
	public:
		explicit FEntryScope(FRsAsyncTaskTracker& InTracker);
		~FEntryScope();

		FEntryScope(const FEntryScope&) = delete;
		FEntryScope& operator=(const FEntryScope&) = delete;

		void EndCapture(); // Success: detach before publishing reflection.
		void Commit(); // Dispatch after publication.
		void Cancel(); // Keep rejecting synchronous submissions through rollback.

	private:
		friend class FRsAsyncTaskTracker;

		FRsAsyncTaskTracker& Tracker;
		TArray<TSharedPtr<FTask, ESPMode::ThreadSafe>> StagedTasks;
		bool bCanceling = false;
	};

	/** 投递到游戏线程；成功时宿主取得 Payload 与 Destroy 的所有权。 */
	bool ScheduleGameThread(FTaskFunction Callback, FTaskFunction Destroy, void* Payload);

	/** 投递到后台线程；成功时宿主取得 Payload 与 Destroy 的所有权。 */
	bool ScheduleBackground(FTaskFunction Callback, FTaskFunction Destroy, void* Payload);

	/** 带模块令牌的投递；用于失败入口按模块撤销未开始的任务。 */
	bool ScheduleGameThreadForToken(FTaskFunction Callback, FTaskFunction Destroy, void* Payload, uint64 Token);
	bool ScheduleBackgroundForToken(FTaskFunction Callback, FTaskFunction Destroy, void* Payload, uint64 Token);

	/** 取消该模块尚未开始的任务；返回取消数量。不得在任务回调内调用。 */
	int32 CancelQueuedTasksForToken(uint64 Token);

	/** 该模块已开始但尚未结束的任务数；用于报告无法撤销的工作。 */
	int32 CountStartedTasksForToken(uint64 Token) const;

	/** 该模块仍被跟踪的任务数（含已开始与未开始）。 */
	int32 CountTasksForToken(uint64 Token) const;

	/**
	 * 等待该模块的任务全部结束；不影响全局接收状态，也不取消其它模块的任务。
	 * 必须在游戏线程调用。
	 */
	bool WaitForTasksForToken(uint64 Token, double TimeoutSeconds);

	/** 当前仍被跟踪的任务数（含已开始与未开始）。 */
	int32 GetPendingCount() const;

	/** 当前仍在执行的后台任务数。 */
	int32 GetRunningBackgroundCount() const;

	/**
	 * 停止接收新任务并等待已开始的后台任务；不取消排队任务，以便卸载中止时保留其它模块工作。
	 *
	 * 必须在游戏线程调用。返回 false 表示仍有后台任务未结束，调用方不得卸载脚本库。
	 */
	bool PrepareForModuleUnload(double TimeoutSeconds);

	/** 取消并销毁所有尚未开始的任务载荷；仅在模块卸载已经决定提交后调用。 */
	void CommitModuleUnload();

	/** 在成功卸载或模块重新初始化后恢复接收任务；保留其它模块已排队的任务。 */
	void Reset();

private:
	using FCanceledPayload = TPair<FTaskFunction, void*>;

	void Dispatch(const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task);
	void CancelTaskLocked(FTask& Task, TArray<FCanceledPayload>& PayloadsToDestroy);
	void SignalNoBackgroundWorkLocked();
	static void DestroyCanceledPayloads(const TArray<FCanceledPayload>& PayloadsToDestroy);
	void Execute(const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task);
	bool Schedule(FTaskFunction Callback, FTaskFunction Destroy, void* Payload, bool bBackground, uint64 Token);

	mutable FCriticalSection Mutex;
	TMap<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>> Tasks;
	FEvent* WakeEvent = nullptr;
	uint64 NextTaskId = 1;
	int32 BackgroundPending = 0;
	bool bAccepting = true;
	int32 ActiveGameThreadTasks = 0;
	FEntryScope* ActiveEntryScope = nullptr; // Game-thread access only.
};
