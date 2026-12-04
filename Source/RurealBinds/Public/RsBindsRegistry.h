#pragma once

#include "CoreMinimal.h"

#include <type_traits>

DECLARE_LOG_CATEGORY_EXTERN(LogRurealBinds, Log, All);

/** 一个已注册的扁平 C API 函数。 */
struct FRsBoundFunction
{
	FRsBoundFunction() = default;

	FRsBoundFunction(const FName& InName, int32 InParameterSize, void* InFunctionPointer)
		: Name(InName)
		, ParameterSize(InParameterSize)
		, FunctionPointer(InFunctionPointer)
	{
	}

	FName Name;
	int32 ParameterSize = 0;
	void* FunctionPointer = nullptr;
};

/**
 * 暴露给 Rureal 库的扁平 C API 注册表。
 *
 * 函数按（binder、function、参数大小）三元组解析；参数大小不匹配会在解析阶段被
 * 拒绝，因此 ABI 漂移会表现为启动期错误。
 */
class RUREALBINDS_API FRsBindsRegistry
{
public:
	static const FRsBoundFunction& RegisterBoundFunction(const FName& BinderName, const FName& FunctionName, void* FunctionPointer, int32 ParameterSize);

	/** 名称为 UTF-8 编码；未知的 binder/函数或参数大小不匹配时返回 null。 */
	static void* GetBoundFunction(const ANSICHAR* BinderName, const ANSICHAR* FunctionName, int32 ParameterSize);

	/** 以 Verbose 级别记录每个已注册的 binder 函数。 */
	static void LogRegisteredFunctions();

	/** 以 Log 级别转储每个已注册的 binder 函数。 */
	static void DumpRegisteredFunctions();

private:
	static TMap<FName, TArray<FRsBoundFunction>>& GetStorage();
};

/** 跨 ABI 参数大小：引用按指针大小计，其他类型按值大小计。 */
template <typename T>
struct TRurealAbiSize
{
	static constexpr int32 Value = std::is_reference_v<T> ? sizeof(void*) : sizeof(T);
};

/** 函数签名的参数大小总和（不含返回值）。 */
template <typename ReturnType, typename... ArgumentTypes>
constexpr int32 GetRurealFunctionSize(ReturnType (*)(ArgumentTypes...))
{
	return (0 + ... + static_cast<int32>(TRurealAbiSize<ArgumentTypes>::Value));
}

#define DECLARE_RUREAL_BINDER(BinderName) \
	namespace BinderName { static const FName RurealBinderName(#BinderName); } \
	namespace BinderName

/** 重新打开在另一翻译单元中声明的 binder 命名空间。 */
#define DECLARE_RUREAL_BINDER_CONTINUATION(BinderName) \
	namespace BinderName { static const FName RurealBinderName(#BinderName); } \
	namespace BinderName

#define BIND_RUREAL_FUNCTION(FunctionName) \
	static const FRsBoundFunction ANONYMOUS_VARIABLE(RurealBoundFunction_) = FRsBindsRegistry::RegisterBoundFunction( \
		RurealBinderName, \
		FName(#FunctionName), \
		reinterpret_cast<void*>(&FunctionName), \
		static_cast<int32>(GetRurealFunctionSize(&FunctionName)));
