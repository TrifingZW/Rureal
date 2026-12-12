#pragma once

#include "CoreMinimal.h"

#if WITH_DEV_AUTOMATION_TESTS

class AActor;

/**
 * M4-03 联网夹具的单端状态。每个进程为同一复制 Actor 保留一个对象，在收到
 * 每轮网络信号时调用 Advance，双方回执都确认后再推进下一轮。脚本对象 id 只在
 * 本进程比较；调用方按 run、进程、角色、阶段和复制 Actor 身份配对并保存回执。
 * 测试用委托存在该 Actor 的本地子对象上，不复制委托或目标指针。
 */
class RUREAL_API FRsScriptInheritanceDelegateEndpoint final
{
public:
	static constexpr int32 PhaseCount = 6;

	FRsScriptInheritanceDelegateEndpoint();
	~FRsScriptInheritanceDelegateEndpoint();

	/** 仅接受带 RurealNetworkFixture 令牌的真实 DedicatedServer / Client。
	 * 返回值只代表本端本阶段，不能替代对端确认。失败后丢弃整个探针。 */
	bool Advance(AActor* ReplicatedActor, int32 Phase, FString& OutReceipt);

private:
	friend class FRsNativeDelegateEndpointLifecycleTest;
	bool AdvanceLocal(UObject* Scope, bool bServer, int32 Phase, FString& OutReceipt);
	struct FState;
	TUniquePtr<FState> State;
};

#endif // WITH_DEV_AUTOMATION_TESTS
