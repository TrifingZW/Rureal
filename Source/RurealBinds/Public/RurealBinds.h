#pragma once

#include "CoreMinimal.h"
#include "Modules/ModuleManager.h"

/** Rureal 绑定模块。承载扁平 C API 注册表。 */
class FRurealBindsModule : public IModuleInterface
{
public:
	virtual void StartupModule() override;
	virtual void ShutdownModule() override;
};
