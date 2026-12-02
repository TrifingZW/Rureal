#pragma once

#include "CoreMinimal.h"

/** 编辑器内的 Rust 游戏项目创建向导。 */
class FRsProjectWizard
{
public:
	/** 打开模态向导；创建成功后以新项目根目录调用回调。 */
	static void Open();
};
