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
public:
	using FTaskFunction = void (*)(void*);

	FRsAsyncTaskTracker();

	static FRsAsyncTaskTracker& Get();

	/** 投递到游戏线程；成功时宿主取得 Payload 与 Destroy 的所有权。 */
	bool ScheduleGameThread(FTaskFunction Callback, FTaskFunction Destroy, void* Payload);

	/** 投递到后台线程；成功时宿主取得 Payload 与 Destroy 的所有权。 */
	bool ScheduleBackground(FTaskFunction Callback, FTaskFunction Destroy, void* Payload);

	/** 当前仍被跟踪的任务数（含已开始与未开始）。 */
	int32 GetPendingCount() const;

	/** 当前仍在执行的后台任务数。 */
	int32 GetRunningBackgroundCount() const;

	/**
	 * 停止接收新任务，取消未开始任务并等待已开始的后台任务。
	 *
	 * 必须在游戏线程调用。返回 false 表示仍有后台任务未结束，调用方不得卸载脚本库。
	 */
	bool PrepareForModuleUnload(double TimeoutSeconds);

	/** 在成功卸载或模块重新初始化后恢复接收任务。 */
	void Reset();

private:
	struct FTask;

	void Execute(const TSharedPtr<FTask, ESPMode::ThreadSafe>& Task);
	bool Schedule(FTaskFunction Callback, FTaskFunction Destroy, void* Payload, bool bBackground);

	mutable FCriticalSection Mutex;
	TMap<uint64, TSharedPtr<FTask, ESPMode::ThreadSafe>> Tasks;
	FEvent* WakeEvent = nullptr;
	uint64 NextTaskId = 1;
	int32 BackgroundPending = 0;
	bool bAccepting = true;
	bool bGameThreadTaskRunning = false;
};
