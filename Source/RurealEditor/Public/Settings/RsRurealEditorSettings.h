#pragma once

#include "CoreMinimal.h"
#include "Engine/DeveloperSettings.h"
#include "RsRurealEditorSettings.generated.h"

/** 在“项目设置”中暴露的编辑器级 Rureal 选项。 */
UCLASS(config = Editor, defaultconfig, meta = (DisplayName = "Rureal"))
class RUREALEDITOR_API URsRurealEditorSettings : public UDeveloperSettings
{
	GENERATED_BODY()

public:
	/** Rust 源文件变更时触发带防抖的热重载。 */
	UPROPERTY(config, EditAnywhere, Category = "Hot Reload")
	bool bEnableAutomaticHotReload = true;

	/** 编辑器启动后自动构建一次脚本模块。 */
	UPROPERTY(config, EditAnywhere, Category = "Hot Reload")
	bool bCompileOnStartup = true;

	/** 延迟窗口，使编辑器的连续保存稳定后再开始重载。 */
	UPROPERTY(config, EditAnywhere, Category = "Hot Reload", meta = (ClampMin = "0.1", UIMin = "0.1"))
	float ReloadDebounceSeconds = 0.75f;

	/** PIE 停止时重试挂起的重载，而不是取消它。 */
	UPROPERTY(config, EditAnywhere, Category = "Hot Reload")
	bool bReloadWhenPIEStops = true;

	/** 允许从脚本蓝图资产操作中打开对应的 Rust 源文件。 */
	UPROPERTY(config, EditAnywhere, Category = "Navigation")
	bool bEnableSourceNavigation = true;
};
