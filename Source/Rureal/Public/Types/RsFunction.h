#pragma once

#include "CoreMinimal.h"
#include "Interop/RsInterop.h"
#include "RsFunction.generated.h"

/** 单个脚本函数的宿主侧状态。 */
struct FRsRustFunctionBinding
{
	FName FunctionName;
	Rureal::Interop::FScriptInvokeFn Invoke = nullptr;
	/** RPC 校验跳板；无校验时为空。 */
	Rureal::Interop::FScriptValidateFn Validate = nullptr;
	/** 按描述符顺序排列的参数偏移（不含返回值）。 */
	TArray<int32> ParamOffsets;
	int32 InvokeCount = 0;
};

/** 原生实现会把调用分派到 Rust 跳板函数的 UFunction。 */
UCLASS()
class RUREAL_API URsFunction : public UFunction
{
	GENERATED_BODY()

public:
	/** 根据参数数量选择原生调用入口。 */
	virtual void Bind() override;

	/** 将无参函数分派到其 Rust 跳板函数。 */
	static void InvokeRust(UObject* ObjectToInvokeOn, FFrame& Stack, RESULT_DECL);

	/** 分派前准备蓝图/原生参数与出参缓冲区。 */
	static void InvokeRust_Params(UObject* ObjectToInvokeOn, FFrame& Stack, RESULT_DECL);

	/** 由运行时宿主的已编译类注册表持有。 */
	FRsRustFunctionBinding* RustBinding = nullptr;

private:
	/** 分派已准备好的参数缓冲区，并将 Rust panic 映射为脚本异常。 */
	static void DispatchRust(UObject* ObjectToInvokeOn, FFrame& Stack, uint8* Params, uint8* ReturnAddress);
};
