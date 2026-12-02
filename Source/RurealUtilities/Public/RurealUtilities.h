#pragma once

#include "CoreMinimal.h"
#include "Modules/ModuleManager.h"

/** Rureal 工具模块。提供共享的路径与工具链辅助功能。 */
class FRurealUtilitiesModule : public IModuleInterface
{
public:
	virtual void StartupModule() override;
	virtual void ShutdownModule() override;
};
