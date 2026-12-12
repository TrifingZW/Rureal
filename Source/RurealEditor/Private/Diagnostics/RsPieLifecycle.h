#pragma once

#include "CoreMinimal.h"

class FRurealRuntimeHost;
class UWorld;

/** 仅供显式 PIE smoke 进程使用。记录序列化对象 ID，不在 PIE 清理时保活 World 或子系统。 */
class FRsPieLifecycle final
{
public:
	bool Prepare(FRurealRuntimeHost& Host);
	bool Observe(FRurealRuntimeHost& Host, UWorld* World);
	bool VerifyShutdown() const;
	void Release();

private:
	TWeakObjectPtr<UClass> WorldClass;
	TWeakObjectPtr<UClass> GameInstanceClass;
	TWeakObjectPtr<UClass> PlayerClass;
	uint64 WorldSubsystemId = 0;
	uint64 GameInstanceSubsystemId = 0;
	uint64 PlayerSubsystemId = 0;
};
