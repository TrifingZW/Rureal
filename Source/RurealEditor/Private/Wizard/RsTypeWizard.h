#pragma once

#include "CoreMinimal.h"
#include "Templates/Function.h"

/** 编辑器内的 Rust 类型创建向导。 */
class FRsTypeWizard
{
public:
	/** 打开模态向导；创建成功后以生成的源文件路径调用回调。 */
	static void Open(const TFunction<void(const FString&)>& OnCreated);
};
