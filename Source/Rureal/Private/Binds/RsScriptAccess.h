#pragma once

#include "CoreMinimal.h"
#include "Interop/RsInterop.h"

class FProperty;
class UObject;

/** 供脚本绑定各编译单元共用的属性访问辅助函数。 */
namespace Rureal::Script
{
	/** 将脚本对象 id 解析为存活的 UObject。 */
	UObject* ResolveObject(uint64 ObjectId);

	/** 按 UTF-8 名称在对象的类上查找属性。 */
	FProperty* FindScriptProperty(UObject* Object, const ANSICHAR* PropertyName);

	/** 清除已缓存的属性查找；类布局变化后调用。 */
	void ResetScriptPropertyCache();

	/** 将 FString 拷贝到 UTF-8 缓冲区；返回编码后的长度。 */
	int32 WriteUtf8(const FString& Value, ANSICHAR* Out, int32 Capacity);

	/** 将点分属性路径解析为属性及其值地址。 */
	bool ResolvePropertyPath(UObject* Object, const FString& Path, FProperty*& OutProperty, uint8*& OutData);

	/** 将容器下降路径解析为属性及其值地址。 */
	bool ResolveAccessPath(
		UObject* Object,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		FProperty*& OutProperty,
		uint8*& OutData,
		bool bForWrite = false,
		bool bResolveOptional = true);

	/** 将数值型属性值读取为 double。 */
	double GetValueNumber(FProperty* Property, uint8* Data, uint32 Kind);

	/** 以 double 写入数值型属性值。 */
	bool SetValueNumber(FProperty* Property, uint8* Data, uint32 Kind, double Value);

	/** 将字符串型属性值读入 UTF-8 缓冲区。 */
	int32 GetValueString(FProperty* Property, uint8* Data, ANSICHAR* Out, int32 Capacity);

	/** 将 UTF-8 字符串写入字符串型属性。 */
	bool SetValueString(FProperty* Property, uint8* Data, const ANSICHAR* Value);

	/** 读取对象或接口型属性的值。 */
	UObject* GetObjectFromValue(FProperty* Property, uint8* Data);

	/** 写入对象或接口型属性的值。 */
	bool SetObjectOnValue(FProperty* Property, uint8* Data, UObject* Value);

	/** 将一个类型擦除值写入属性存储槽。 */
	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue& Value);

	/** 将一个类型擦除值指针写入属性存储槽。 */
	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue* Value);

	/** 将属性存储槽读入一个类型擦除值。 */
	void FillScriptValue(FProperty* Property, uint8* Data, Rureal::Interop::FRsScriptValue* Out);
}
