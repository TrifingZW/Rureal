#pragma once

#include "CoreMinimal.h"
#include "EditorSubsystem.h"
#include "Tickable.h"
#include "RsHotReloadSubsystem.generated.h"

/** 监视 Rust 源码树并安排带防抖的热重载。 */
UCLASS(BlueprintType)
class RUREALEDITOR_API URsHotReloadSubsystem : public UEditorSubsystem, public FTickableGameObject
{
	GENERATED_BODY()

public:
	/** 开始监视项目与插件的 Rust 源码树。 */
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;

	/** 停止监视 Rust 源码树。 */
	virtual void Deinitialize() override;

	/** 执行挂起的防抖重载；PIE 期间会延后。 */
	virtual void Tick(float DeltaTime) override;

	/** 防抖 ticker 是否允许运行。 */
	virtual bool IsTickable() const override;

	/** 暂停时防抖 ticker 是否继续运行。 */
	virtual bool IsTickableWhenPaused() const override;

	/** Tick 统计标识。 */
	virtual TStatId GetStatId() const override;

	/** 是否存在待处理的重载请求。 */
	UFUNCTION(BlueprintPure, Category = "Rureal")
	bool IsReloadPending() const { return bReloadPending; }

	/** 在防抖间隔后请求一次重载；PIE 期间会推迟请求。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal")
	void RequestReload();

private:
	/** 在相关 Rust 源文件变更时安排一次重载。 */
	void HandleDirectoryChanged(const TArray<struct FFileChangeData>& Changes);

	/** 目录存在时注册目录监视器。 */
	void RegisterWatcher(const FString& Directory);

	/** 注销目录监视器。 */
	void UnregisterWatcher(const FString& Directory);

	TMap<FString, FDelegateHandle> Watchers;
	double PendingReloadTime = 0.0;
	bool bReloadPending = false;
	bool bDeferredLogged = false;
	bool bLiveInstancesLogged = false;
};
