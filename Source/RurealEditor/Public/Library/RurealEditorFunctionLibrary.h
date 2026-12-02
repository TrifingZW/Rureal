#pragma once

#include "CoreMinimal.h"
#include "Kismet/BlueprintFunctionLibrary.h"
#include "RurealEditorFunctionLibrary.generated.h"

/** 编辑器蓝图可调用的 Rureal 控制入口。 */
UCLASS()
class RUREALEDITOR_API URurealEditorFunctionLibrary : public UBlueprintFunctionLibrary
{
	GENERATED_BODY()

public:
	/** 自动热重载是否启用。 */
	UFUNCTION(BlueprintPure, Category = "Rureal")
	static bool IsAutomaticHotReloadEnabled();

	/** 当前是否处于 PIE 或模拟运行。 */
	UFUNCTION(BlueprintPure, Category = "Rureal")
	static bool IsPIEActive();

	/** 请求一次防抖热重载；PIE 或存活实例期间会排队。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal")
	static void RequestHotReload();

	/** 重新编译脚本类的蓝图子类。 */
	UFUNCTION(BlueprintCallable, Category = "Rureal")
	static void RecompileBlueprints();
};
