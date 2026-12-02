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
	/** 将库的 UTF-8 日志转发到 Rureal 日志通道。 */
	void HostLogCallback(const ANSICHAR* CrateName, const ANSICHAR* Message, uint8 Level);

	/** 将库的 UTF-8 错误转发到 Rureal 日志通道。 */
	void HostErrorCallback(const ANSICHAR* CrateName, const ANSICHAR* Message, int32 Code);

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

	/** 清除为下一次脚本调用捕获的 panic 信息。 */
	void ClearPendingScriptException();

	/** 取出上一次脚本调用期间捕获的 panic 信息。 */
	bool ConsumePendingScriptException(FString& OutMessage);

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

	/** 向已初始化的属性存储槽应用标量或字符串默认值。 */
	void ApplyScriptDefault(
		FProperty* Property,
		uint8* Data,
		double DefaultValue,
		const ANSICHAR* DefaultString);
}
