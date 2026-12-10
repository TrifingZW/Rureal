#pragma once

#include "CoreMinimal.h"

#include <type_traits>

RUREALBINDS_API DECLARE_LOG_CATEGORY_EXTERN(LogRurealBinds, Log, All);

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

	// Only the checked c64 path records exact spelling. FName lookup folds case.
	FString TypedBinder;
	FString TypedKey;
};

/**
 * 暴露给 Rureal 库的扁平 C API 注册表。
 *
	 * 受检键要求精确的 binder、键和参数字节数，并拒绝歧义或未受检的登记。
	 * 旧式裸名仅按原有规则解析；参数字节数不能证明签名兼容。
 */
class RUREALBINDS_API FRsBindsRegistry
{
public:
	static const FRsBoundFunction& RegisterBoundFunction(const FName& BinderName, const FName& FunctionName, void* FunctionPointer, int32 ParameterSize);

	/** 由 c64 绑定宏调用，记录精确的 wire 名称。 */
	static FRsBoundFunction RegisterTypedBoundFunction(const FName& BinderName, const ANSICHAR* NativeBinder, const ANSICHAR* Key, void* FunctionPointer, int32 ParameterSize);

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

/** 在 binder 命名空间中注册一个函数，并以旧版扁平表暴露给使用未版本化名字的宿主。 */
#define BIND_RUREAL_FUNCTION(FunctionName) \
	static const FRsBoundFunction ANONYMOUS_VARIABLE(RurealBoundFunction_) = FRsBindsRegistry::RegisterBoundFunction( \
		RurealBinderName, \
		FName(#FunctionName), \
		reinterpret_cast<void*>(&FunctionName), \
		static_cast<int32>(GetRurealFunctionSize(&FunctionName)));
