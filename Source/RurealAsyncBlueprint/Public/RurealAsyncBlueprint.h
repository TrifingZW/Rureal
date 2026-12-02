#pragma once

#include "CoreMinimal.h"
#include "Modules/ModuleManager.h"

/** 为 Rust 脚本异步动作提供专用蓝图节点。 */
class FRurealAsyncBlueprintModule : public IModuleInterface
{
public:
	virtual void StartupModule() override;
	virtual void ShutdownModule() override;
};
