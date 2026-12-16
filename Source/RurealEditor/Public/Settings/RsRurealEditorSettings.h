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
	/** 允许从脚本蓝图资产操作中打开对应的 Rust 源文件。 */
	UPROPERTY(config, EditAnywhere, Category = "Navigation")
	bool bEnableSourceNavigation = true;
};
