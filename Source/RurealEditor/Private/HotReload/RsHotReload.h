#pragma once

#include "CoreMinimal.h"

/** 热重载运行目录的逐文件备份/恢复；返回是否每个文件都成功。 */
namespace RurealHotReloadFiles
{
	bool BackupRuntime(const FString& RuntimeDir, const FString& BackupDir);
	bool RestoreRuntime(const FString& RuntimeDir, const FString& BackupDir);
}

/** 重新编译脚本类的蓝图子类；可选地仅处理标记为脏的类。 */
void RurealRecompileBlueprints(bool bOnlyDirty = false);

/** 广播放置模式过滤变更，使新注册的脚本类立即出现在可放置项中。 */
void RurealRefreshPlacementMode();

/** 热重载后刷新蓝图动作库与放置模式；不重建类型，也不保存资产。 */
void RurealRefreshScriptTypeMenus();

/** 卸载、重新暂存并重载所有 Rust 模块，然后重新编译依赖者；存在存活的脚本实例时拒绝执行。 */
bool RurealRunHotReload();

/** 立即请求一次热重载；PIE 或存在存活脚本实例时拒绝并提示，不会自动重试。 */
void RurealRequestHotReload();

/** 通过 `cargo xtask generate` 重新生成引擎绑定。 */
bool RurealGenerateBindings();

/** 执行任意 `cargo xtask` 子命令；参数不包含 `--project`。 */
bool RurealRunCargo(const FString& XTaskArguments, FString& OutMessage);

/** 反复执行重载并记录模块/实例计数，用于稳定性检查。 */
void RurealStressHotReload();
