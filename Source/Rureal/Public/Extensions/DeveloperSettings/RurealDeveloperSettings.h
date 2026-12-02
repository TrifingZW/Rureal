#pragma once

#include "CoreMinimal.h"
#include "Engine/DeveloperSettings.h"
#include "RurealDeveloperSettings.generated.h"

/** 供 Rust 脚本类派生的开发者设置基类；由脚本自行注册设置页。 */
UCLASS(Abstract)
class RUREAL_API URurealDeveloperSettings : public UDeveloperSettings
{
	GENERATED_BODY()

#if WITH_EDITOR
	virtual bool SupportsAutoRegistration() const override { return false; }
#endif
};
