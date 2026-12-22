#pragma once

#include "CoreMinimal.h"
#include "Interop/RsInterop.h"
#include "Serialization/AsyncLoadingEvents.h"

class FField;
class FFieldVariant;
class FProperty;
class UClass;
class UEnum;
class UField;
class UPackage;
class UScriptStruct;

/** 供运行时各编译单元共享的宿主内部辅助函数。 */
namespace Rureal::Internal
{
	/** 脚本委托处理函数名；与同名委托属性区分，避免 Blueprint 函数/属性命名冲突。 */
	inline FName ScriptDelegateHandlerName(const FName& PropertyName)
	{
		return FName(*(PropertyName.ToString() + TEXT("__Handler")));
	}

	/** 将库的 UTF-8 日志转发到 Rureal 日志通道。 */
	void HostLogCallback(const ANSICHAR* CrateName, const ANSICHAR* Message, uint8 Level);

	/** 将库的 UTF-8 错误转发到 Rureal 日志通道。 */
	RUREAL_API void HostErrorCallback(const ANSICHAR* CrateName, const ANSICHAR* Message, int32 Code);

	/** 将宿主返回码转换为诊断字符串。 */
	const TCHAR* ResultToString(int32 Code);

	/** 返回持有运行时生成脚本类型的内存内（编译期内置）包。 */
	UPackage* GetScriptPackage();

	/** 通知包加载器：某个运行时生成的脚本类型已完成注册。 */
	void NotifyScriptTypeRegistered(UField* Field, ENotifyRegistrationType RegistrationType);

	/** 为脚本类型或函数应用默认的编辑器元数据。 */
	void ApplyScriptTypeMetadata(
		UField* Field,
		const FString& DisplayName,
		const FString& Category,
		const FString& ToolTip,
		bool bBlueprintType);

	/** 为脚本属性或结构体字段应用默认的编辑器元数据。 */
	void ApplyScriptPropertyMetadata(FField* Field, const FString& Category, const FString& ToolTip);

	/** 将脚本属性标志位映射为引擎 `EPropertyFlags`。 */
	void ApplyScriptPropertyFlags(FProperty* Property, uint32 Flags);

	/** 将描述符中的显式元数据应用到 UField；后写入的值覆盖默认值。 */
	void ApplyScriptMetadata(
		UField* Field,
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count);

	/** 将描述符中的显式元数据应用到 FProperty 等字段。 */
	void ApplyScriptMetadata(
		FField* Field,
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count);

	/** 将描述符中的显式元数据应用到 UEnum 的单个枚举值。 */
	void ApplyScriptEnumValueMetadata(
		UEnum* Enum,
		int32 ValueIndex,
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count);

	/**
	 * 校验借用表与计数是否成对：负计数，或正计数配空表时立即拒绝。
	 * 计数为零时不读取表，因此允许非空的空表指针。
	 */
	bool ValidateBorrowedTable(
		int32 Count, const void* Table, const FString& Context, const TCHAR* TableName);

	/** 校验元数据表与计数；规则与 ValidateBorrowedTable 相同。 */
	bool ValidateScriptMetadataTable(
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count,
		const FString& Context);

	/** 记录一次共享指针契约失败；始终返回 false。 */
	bool ReportScriptPointerContractViolation(
		const TCHAR* Field,
		Rureal::Interop::EScriptPointerNullability Nullability,
		const FString& Context);

	/** 校验描述符或载荷的共享指针契约；失败时写日志并返回 false。 */
	template <typename TDescriptor>
	bool ValidateScriptPointerContracts(const TDescriptor& Descriptor, const FString& Context)
	{
		Rureal::Interop::FRsScriptPointerViolation Violation;
		if (Rureal::Interop::ValidateScriptPointerContracts(Descriptor, Violation))
		{
			return true;
		}
		return ReportScriptPointerContractViolation(Violation.Field, Violation.Nullability, Context);
	}

	/** 为一次脚本调用建立独立 panic 诊断作用域。 */
	uint64 BeginPendingScriptExceptionScope();

	/** 结束脚本调用诊断作用域。 */
	void EndPendingScriptExceptionScope(uint64 Token);

	/** 清除为下一次脚本调用捕获的 panic 信息。 */
	void ClearPendingScriptException();

	/** 取出上一次脚本调用期间捕获的 panic 信息。 */
	bool ConsumePendingScriptException(FString& OutMessage);

	/** 按调用作用域取出 panic 信息；失败调用可选择携带未归属的工作线程诊断。 */
	bool ConsumePendingScriptException(uint64 Token, FString& OutMessage, bool bIncludeUnscoped);

	/** 开启一次动态接口调用的脚本失败捕获作用域。 */
	uint64 BeginScriptFailureScope();

	/** 结束作用域并报告该作用域内是否发生过脚本调用失败。 */
	bool EndScriptFailureScope(uint64 Token);

	/** 当前线程是否处于接口调用失败捕获作用域。 */
	bool HasScriptFailureScope();

	/** 将最近一次脚本调用标记为失败；无作用域时忽略。 */
	void ReportScriptFailure();

	/** 按对象路径或原生短名解析类。 */
	UClass* ResolveClassPath(const ANSICHAR* Path);

	/** 按对象路径或原生短名解析脚本结构体。 */
	UScriptStruct* ResolveStructPath(const ANSICHAR* Path);

	/** 按对象路径、原生短名或已注册脚本枚举解析枚举。 */
	UEnum* ResolveEnumPath(const ANSICHAR* Path);

	/** 根据递归类型描述符创建反射属性。 */
	FProperty* CreateScriptPropertyFromType(
		FFieldVariant Outer,
		const FName& PropertyName,
		const Rureal::Interop::FRsScriptTypeDescriptor* Type);

	/** 根据扁平描述符字段创建反射属性；为保持 ABI 兼容而保留。 */
	FProperty* CreateScriptProperty(
		FFieldVariant Outer,
		const FName& PropertyName,
		uint32 Kind,
		const ANSICHAR* TypePath,
		uint32 InnerKind = 0,
		const ANSICHAR* InnerTypePath = nullptr,
		uint32 KeyKind = 0,
		const ANSICHAR* KeyTypePath = nullptr,
		uint32 ValueKind = 0,
		const ANSICHAR* ValueTypePath = nullptr);

	/** 类型树中任意层级是否包含数组、集合或映射。 */
	bool TypeTreeContainsContainer(const Rureal::Interop::FRsScriptTypeDescriptor* Type);

	inline bool HasUnsupportedWideIntegerDefault(
		uint32 Kind, double DefaultValue, const ANSICHAR* DefaultString)
	{
		using Interop::EScriptTypeKind;
		const bool bIsWideInteger = Kind == static_cast<uint32>(EScriptTypeKind::Int64)
			|| Kind == static_cast<uint32>(EScriptTypeKind::UInt64);
		// The descriptor has no presence bit: omitted and explicit numeric zero look the same.
		return bIsWideInteger && (DefaultValue != 0.0 || DefaultString != nullptr);
	}

	/** 向已初始化的属性存储槽应用标量或字符串默认值。 */
	void ApplyScriptDefault(
		FProperty* Property,
		uint8* Data,
		double DefaultValue,
		const ANSICHAR* DefaultString);
}
