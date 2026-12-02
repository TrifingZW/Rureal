#pragma once

#include "CoreMinimal.h"
#include "Engine/Blueprint.h"
#include "RsBlueprint.generated.h"

/** 内存中的蓝图，持有一个 Rust 脚本类；不会作为内容资源保存。 */
UCLASS()
class RUREAL_API URsBlueprint : public UBlueprint
{
	GENERATED_BODY()
};
