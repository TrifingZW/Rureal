#pragma once

#include "CoreMinimal.h"
#include "RsDelegateTest.generated.h"

/** 委托冒烟测试使用的原生监听对象。 */
UCLASS()
class RUREAL_API URsDelegateTestListener : public UObject
{
	GENERATED_BODY()

public:
	UFUNCTION()
	void OnTest(int32 Value);

	int32 Count = 0;
	int32 LastValue = 0;
};
