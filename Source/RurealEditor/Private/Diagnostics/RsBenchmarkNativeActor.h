#pragma once

#include "GameFramework/Actor.h"
#include "Math/Matrix.h"
#include "RsBenchmarkNativeActor.generated.h"

/** 仅供基准生成的瞬态蓝图重写。用父签名保留真正的 ReturnParm，而非同名纯 out 引脚。 */
UCLASS(Abstract, Blueprintable, Transient)
class ARsBenchmarkBlueprintBase : public AActor
{
	GENERATED_BODY()

public:
	UFUNCTION(BlueprintImplementableEvent, Category = "Rureal|Benchmark")
	int32 BenchmarkValue(int32 Value);

	UFUNCTION(BlueprintImplementableEvent, Category = "Rureal|Benchmark")
	FString BenchmarkString(const FString& Value);
};

/** ProcessEvent 的原生对照；蓝图不能继承这些实现冒充脚本分派。 */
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

	UFUNCTION()
	void BenchmarkStringOut(FString Value, FString& Output);

	UFUNCTION()
	int32 BenchmarkMixed(int32 Input, UPARAM(ref) int32& Value, int32& Output);

	UFUNCTION()
	FMatrix BenchmarkMatrix(FMatrix Value);

	UFUNCTION()
	void BenchmarkStrings(UPARAM(ref) TArray<FString>& Value);

	UFUNCTION()
	void BenchmarkBatch(UPARAM(ref) TArray<int32>& Value);
};
