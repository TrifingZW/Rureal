#pragma once

#include "CoreMinimal.h"
#include "Kismet/BlueprintFunctionLibrary.h"
#include "RsTypedThunkLibrary.generated.h"

/**
 * 游戏线程上的具体容器适配器。只有这些普通原生 UFUNCTION 有可供绑定使用的参数帧。
 * 非游戏线程、GC 期间或容器属性不匹配时不访问容器，返回 INDEX_NONE 或 false。
 * RurealTypedThunk 标记原节点身份，仅用于覆盖追踪，不改变分派或推断通配引脚类型。
 */
UCLASS()
class RUREAL_API URsTypedThunkLibrary final : public UBlueprintFunctionLibrary
{
	GENERATED_BODY()

public:
	/** 追加整数，允许重复；返回新增下标，未能追加时返回 INDEX_NONE。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|Array", meta = (RurealTypedThunk = "/Script/Engine.KismetArrayLibrary::Array_Add"))
	static int32 ArrayAddInt(UPARAM(ref) TArray<int32>& TargetArray, int32 NewItem);

	/** 仅追加尚不存在的整数；与蓝图 Add Unique 一致，重复时返回 INDEX_NONE 而非旧下标。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|Array", meta = (RurealTypedThunk = "/Script/Engine.KismetArrayLibrary::Array_AddUnique"))
	static int32 ArrayAddUniqueInt(UPARAM(ref) TArray<int32>& TargetArray, int32 NewItem);

	/** 按 FString 的反射相等语义去重，空串也是有效值；返回新增下标，未新增时返回 INDEX_NONE。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|Array", meta = (RurealTypedThunk = "/Script/Engine.KismetArrayLibrary::Array_AddUnique"))
	static int32 ArrayAddUniqueString(UPARAM(ref) TArray<FString>& TargetArray, const FString& NewItem);

	/** 返回首个匹配的整数下标；未找到时返回 INDEX_NONE。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Array", meta = (RurealTypedThunk = "/Script/Engine.KismetArrayLibrary::Array_Find"))
	static int32 ArrayFindInt(const TArray<int32>& TargetArray, int32 ItemToFind);

	/** 移除所有匹配项；仅在实际移除过元素时返回 true。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal|Array", meta = (RurealTypedThunk = "/Script/Engine.KismetArrayLibrary::Array_RemoveItem"))
	static bool ArrayRemoveItemInt(UPARAM(ref) TArray<int32>& TargetArray, int32 Item);

	/** 命中时将字符串副本写入 Value，空串也返回 true；返回 false 时清空 Value。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Map", meta = (RurealTypedThunk = "/Script/Engine.BlueprintMapLibrary::Map_Find"))
	static bool MapFindIntString(const TMap<int32, FString>& TargetMap, int32 Key, FString& Value);

	/** 以 UE 集合的哈希与相等语义查询整数。 */
	UFUNCTION(BlueprintPure, Category = "Rureal|Set", meta = (RurealTypedThunk = "/Script/Engine.BlueprintSetLibrary::Set_Contains"))
	static bool SetContainsInt(const TSet<int32>& TargetSet, int32 ItemToFind);
};
