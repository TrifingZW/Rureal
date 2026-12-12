#pragma once

#include "CoreMinimal.h"
#include "Engine/DeveloperSettings.h"
#include "RurealDeveloperSettings.generated.h"

/** 脚本设置默认使用 Game 层；描述符可指定其它配置名。设置页只在类发布后注册。 */
UCLASS(Abstract, Config=Game)
class RUREAL_API URurealDeveloperSettings : public UDeveloperSettings
{
	GENERATED_BODY()

public:
	virtual void PostCDOContruct() override;

#if WITH_EDITOR
	// UE 自动发现会拾取未提交的类和重建前的 CDO；由 RurealEditor 按发布事件管理。
	virtual bool SupportsAutoRegistration() const override { return false; }

	DECLARE_MULTICAST_DELEGATE_OneParam(FOnUnregisterSettings, UClass*);

	/** 宿主确认撤销脚本类时通知编辑器；运行时模块不依赖 Settings 模块。 */
	static FOnUnregisterSettings& OnUnregisterSettings();
#endif
};
