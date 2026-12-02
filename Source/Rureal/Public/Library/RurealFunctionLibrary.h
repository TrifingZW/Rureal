#pragma once

#include "CoreMinimal.h"
#include "Kismet/BlueprintFunctionLibrary.h"
#include "RurealFunctionLibrary.generated.h"

/** 供 Rureal 绑定生成与运行期验证使用的容器函数库。 */
UCLASS()
class RUREAL_API URurealFunctionLibrary : public UBlueprintFunctionLibrary
{
	GENERATED_BODY()

public:
	/** 对整数数组求和。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Test")
	static int32 SumIntArray(const TArray<int32>& Values);

	/** 向整数数组追加元素。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|Test")
	static void AppendIntArray(UPARAM(ref) TArray<int32>& Values, int32 Value);

	/** 对整数映射的值求和。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Test")
	static int32 SumIntMap(const TMap<int32, int32>& Values);

	/** 向整数映射插入条目。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|Test")
	static void InsertIntMap(UPARAM(ref) TMap<int32, int32>& Values, int32 Key, int32 Value);

	/** 对整数集合求和。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Test")
	static int32 SumIntSet(const TSet<int32>& Values);

	/** 向整数集合插入元素。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|Test")
	static void InsertIntSet(UPARAM(ref) TSet<int32>& Values, int32 Value);

	/** 返回固定整数数组。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Test")
	static TArray<int32> MakeIntArray();

	/** 返回固定整数映射。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Test")
	static TMap<int32, int32> MakeIntMap();

	/** 返回固定整数集合。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Test")
	static TSet<int32> MakeIntSet();

	/** 原样返回 UTF-8 字符串。 */
	UFUNCTION(Category = "Rureal|Test")
	static FUtf8String EchoUtf8(const FUtf8String& Value);
};
