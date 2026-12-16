#pragma once

#include "CoreMinimal.h"
#include "Templates/Function.h"

/** 编辑器内的 Rust 模块创建向导。 */
class FRsModuleWizard
{
public:
	/** 打开模态向导；创建成功后以生成的 lib.rs 路径调用回调。 */
	static void Open(const TFunction<void(const FString&)>& OnCreated);
};
