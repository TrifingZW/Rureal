#pragma once

#include "CoreMinimal.h"
#include "Interop/RsInterop.h"

class FProperty;
class UFunction;
class UObject;

namespace Bind_UReflection
{
	void InvalidateOwnedCallFrames();
	void SetOwnedCallFrameAcceptance(bool bAccept);
	RUREAL_API bool IsOwnedCallFrameBusy();
	// Dispatch must not borrow the original delegate storage across callbacks for an owned frame.
	bool InvokeDelegateWithFrame(UObject* Owner, UFunction* SignatureFunction, uint8* Params,
		TFunctionRef<void(bool bOwned)> Dispatch);
}

/** 供脚本绑定各编译单元共用的属性访问辅助函数。 */
namespace Rureal::Script
{
	/** 将脚本对象 id 解析为存活的 UObject。 */
	UObject* ResolveObject(uint64 ObjectId);

	/** 按 UTF-8 名称在对象的类上查找属性。 */
	FProperty* FindScriptProperty(UObject* Object, const ANSICHAR* PropertyName);

	/** Whether this direction can use property storage directly. */
	bool CanAccessPropertyStorage(const FProperty* Property, bool bForWrite);

	/** Lifetime of a temporary whole-property value for a native accessor. */
	class FScopedPropertyValue
	{
	public:
		FScopedPropertyValue() = default;
		~FScopedPropertyValue();
		FScopedPropertyValue(const FScopedPropertyValue&) = delete;
		FScopedPropertyValue& operator=(const FScopedPropertyValue&) = delete;

		bool Open(UObject* Object, FProperty* Property, bool bForWrite, uint8*& OutData);
		bool Commit(bool bSuccess);

	private:
		UObject* SetterTarget = nullptr;
		FProperty* TemporaryProperty = nullptr;
		void* TemporaryData = nullptr;
	};

	/** 清除已缓存的属性查找；类布局变化后调用。 */
	void ResetScriptPropertyCache();

	/** 当前反射世代；缓存必须与该值绑定。 */
	RUREAL_API uint64 GetReflectionGeneration();

	/** 类布局、蓝图父类或模块生命周期变化后递增。 */
	RUREAL_API void BumpReflectionGeneration();

	/** Install/remove frame invalidation hooks with the lifetime of the runtime host. */
	void StartOwnedCallFrames();
	void StopOwnedCallFrames();

	/** 将 FString 拷贝到 UTF-8 缓冲区；返回编码后的长度。 */
	int32 WriteUtf8(const FString& Value, ANSICHAR* Out, int32 Capacity);

	/** 将容器下降路径解析为属性及其值地址。 */
	bool ResolveAccessPath(
		UObject* Object,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		FProperty*& OutProperty,
		uint8*& OutData,
		bool bForWrite = false,
		bool bResolveOptional = true);

	/** 按共享指针契约校验访问路径；不读取路径引用的字符串或段表。 */
	bool ValidateScriptAccessPath(const Rureal::Interop::FRsScriptAccessPath* Path);

	/** True for a wide integer selector or a reflected 64-bit integer leaf, including enum storage. */
	bool RequiresBitsForNumber(const FProperty* Property, uint32 Kind);

	/** Wide integers require Bits and return NaN here; other legacy misses still return zero. */
	double GetValueNumber(FProperty* Property, const uint8* Data, uint32 Kind);

	/** Rejects wide integers without changing the slot or publishing an Optional value. */
	bool SetValueNumber(FProperty* Property, uint8* Data, uint32 Kind, double Value);

	/** 将整数型属性值读取为精确的 64 位载荷。 */
	uint64 GetValueBits(FProperty* Property, uint8* Data, uint32 Kind);

	/** 读取整数型属性的精确载荷；种类不匹配或 Optional 未设置时返回 false。 */
	bool TryGetValueBits(FProperty* Property, const uint8* Data, uint32 Kind, uint64& OutValue);

	/** 以精确的 64 位载荷写入整数型属性值。 */
	bool SetValueBits(FProperty* Property, uint8* Data, uint32 Kind, uint64 Value);

	/** 将字符串型属性值读入 UTF-8 缓冲区。 */
	int32 GetValueString(FProperty* Property, uint8* Data, ANSICHAR* Out, int32 Capacity);

	/** 是否为最终包裹 FText 的 Optional 属性。 */
	bool IsOptionalTextProperty(FProperty* Property);

	/** 将 UTF-8 字符串写入字符串型属性；FText 在设置 Optional 前完成解码。 */
	bool SetValueString(FProperty* Property, uint8* Data, const ANSICHAR* Value);

	/** 拷贝 RFT2 帧；长度按 UTF-8 字节计，不含末尾 NUL。 */
	int32 CopyTextWire(const FText& Text, ANSICHAR* Out, int32 Capacity);

	/** 校验并解码完整 RFT2 帧；失败时不修改 Out。 */
	bool TryDecodeTextWire(const ANSICHAR* Wire, FText& Out);

	/** 读取对象或接口型属性的值。 */
	UObject* GetObjectFromValue(FProperty* Property, uint8* Data);

	/** 写入对象或接口型属性的值。 */
	bool SetObjectOnValue(FProperty* Property, uint8* Data, UObject* Value);
	/** Unlike a null ID, a stale nonzero ID must not clear the property. */
	bool SetObjectIdOnValue(FProperty* Property, uint8* Data, uint64 ObjectId);

	/** 将一个类型擦除值写入属性存储槽。 */
	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue& Value);

	/** 将一个类型擦除值指针写入属性存储槽。 */
	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue* Value);

	/** Read a scalar or object result supported by dynamic interface calls. */
	bool FillScriptValue(FProperty* Property, uint8* Data, Rureal::Interop::FRsScriptValue* Out);
}
