#pragma once

#include "CoreMinimal.h"
#include "GameFramework/CheatManager.h"
#include "RurealCheatManagerExtension.generated.h"

/** 供 Rust 脚本类派生的 CheatManager 扩展基类。 */
UCLASS(Abstract)
class RUREAL_API URurealCheatManagerExtension : public UCheatManagerExtension
{
	GENERATED_BODY()

public:
	URurealCheatManagerExtension();
};
