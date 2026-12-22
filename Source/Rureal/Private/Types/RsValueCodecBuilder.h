#pragma once

#include "Interop/RsInterop.h"
#include "Interop/RsValueCodec.h"

class FProperty;

namespace Rureal::Interop::ValueCodec
{
	/** 返回一个叶子种类对应的 UE 桥接 codec；容器/结构体/Optional 由属性组合构建。 */
	const FRsValueCodec* GetKindCodec(EScriptTypeKind Kind);

	/** 按反射属性构建或缓存组合 codec；组合节点由属性 arena 拥有。 */
	const FRsValueCodec* GetPropertyCodec(const FProperty* Property);

	/** 精确反射类型匹配；保留原有 v2 标量/文本/对象/枚举契约。 */
	bool PropertyMatchesScalarKind(const FProperty* Property, EScriptTypeKind Kind);
	bool PropertyMatchesTextKind(const FProperty* Property, EScriptTypeKind Kind);
	bool PropertyMatchesObjectKind(const FProperty* Property, EScriptTypeKind Kind);
	bool PropertyMatchesEnumProperty(const FProperty* Property);

	bool ReadExactScalarBits(const FProperty* Property, EScriptTypeKind Kind, const void* Value, uint64& OutBits);
	int32 ReadExactTextValue(const FProperty* Property, const void* Value, EScriptTypeKind Kind,
		ANSICHAR* Out, int32 Capacity);
	int32 ReadExactObjectValue(const FProperty* Property, const void* Value, EScriptTypeKind Kind, uint64& OutId);

	/** 释放属性 codec 缓存（反射世代变化或模块卸载时调用）。 */
	void ResetPropertyCodecCache();

	inline FRsValueContext MakeKindContext(EScriptTypeKind Kind, EValueMode Mode, const FProperty* Property = nullptr)
	{
		FRsValueContext Context;
		Context.Codec = GetKindCodec(Kind);
		Context.Mode = Mode;
		Context.Descriptor = Property;
		return Context;
	}

	inline FRsValueContext MakePropertyContext(const FProperty* Property, EValueMode Mode)
	{
		FRsValueContext Context;
		Context.Codec = GetPropertyCodec(Property);
		Context.Mode = Mode;
		Context.Descriptor = Property;
		return Context;
	}

	inline FRsValueSlot MakeValueSlot(uint8* Data)
	{
		FRsValueSlot Slot;
		Slot.Data = Data;
		return Slot;
	}

	/**
	 * 旧导出兼容适配层；每个入口内部委托给通用 ReadValue/WriteValue/ContainerOp。
	 * 返回默认值的行为与原导出保持一致，仅用于 legacy 包装函数。
	 */
	namespace LegacyBridge
	{
		double ReadNumber(const FProperty* Property, const uint8* Data, uint32 Kind);
		uint64 ReadBits(const FProperty* Property, const uint8* Data, uint32 Kind);
		bool TryReadBits(const FProperty* Property, const uint8* Data, uint32 Kind, uint64& OutBits);
		int32 ReadString(const FProperty* Property, const uint8* Data, ANSICHAR* Out, int32 Capacity);
		uint64 ReadObjectId(const FProperty* Property, const uint8* Data);

		bool WriteNumber(FProperty* Property, uint8* Data, uint32 Kind, double Value);
		bool WriteBits(FProperty* Property, uint8* Data, uint32 Kind, uint64 Value);
		bool WriteString(FProperty* Property, uint8* Data, const ANSICHAR* Value);
		bool WriteObjectId(FProperty* Property, uint8* Data, uint64 ObjectId);

		bool TryReadExactBits(const FProperty* Property, EScriptTypeKind Kind, const void* Value, uint64& OutBits);
		int32 ReadExactText(const FProperty* Property, const void* Value, EScriptTypeKind Kind,
			ANSICHAR* Out, int32 Capacity);
		int32 ReadExactObject(const FProperty* Property, const void* Value, EScriptTypeKind Kind, uint64& OutId);

		bool IsPresenceSet(const FProperty* Property, const uint8* Data);
		bool ClearPresence(FProperty* Property, uint8* Data);

		bool ContainerLength(const FProperty* Property, uint8* Data, int32& OutCount);
		bool ContainerResize(FProperty* Property, uint8* Data, int32 Length);
		bool ContainerClear(FProperty* Property, uint8* Data);
	}
}
