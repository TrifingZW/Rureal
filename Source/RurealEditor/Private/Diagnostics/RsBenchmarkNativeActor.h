#pragma once

#include "GameFramework/Actor.h"
#include "RsBenchmarkNativeActor.generated.h"

UCLASS(NotBlueprintable, Transient)
class ARsBenchmarkNativeActor : public AActor
{
	GENERATED_BODY()

public:
	UFUNCTION()
	void BenchmarkNoop();

	UFUNCTION()
	int32 BenchmarkValue(int32 Value);

	UFUNCTION()
	void BumpI32(UPARAM(ref) int32& Value);

	UFUNCTION()
	void WriteOutI32(int32& Value);

	UFUNCTION()
	FString BenchmarkString(FString Value);
};
