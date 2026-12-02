#pragma once

#include "CoreMinimal.h"
#include "UObject/Class.h"
#include "RsInterface.generated.h"

/** 由 Rust #[uinterface] 描述符创建的蓝图接口类。 */
UCLASS()
class RUREAL_API URsInterface : public UClass
{
	GENERATED_BODY()
};
