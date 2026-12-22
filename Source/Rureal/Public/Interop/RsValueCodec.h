#pragma once

#include "Interop/RsInterop.h"

#include <cstddef>
#include <cstdint>

/**
 * 数据导向的值 codec 注册表与通用原语。
 *
 * 每个类型种类对应一张不可变函数表；容器/Optional/结构体通过 Element、Key、
 * StructLayout 指针组合，不引入虚函数表、RTTI 或每次调用的堆分配。
 * 组合节点由 FRsValueCodecArena 拥有，生命周期与类型注册或模块卸载一致。
 */
namespace Rureal::Interop::ValueCodec
{
	/** 读取/写入时使用的载荷解释方式。 */
	enum class EValueMode : uint8
	{
		Default = 0,
		Number = 1,
		Bits = 2,
		Text = 3,
		Object = 4,
		ExactBits = 5,
		ExactText = 6,
		Presence = 7,
		ExactObject = 8,
	};

	/** codec 节点特征位。 */
	namespace ECodecFlags
	{
		constexpr uint32 None = 0;
		constexpr uint32 Leaf = 1u << 0;
		constexpr uint32 Dynamic = 1u << 1;
		constexpr uint32 Container = 1u << 2;
		constexpr uint32 Optional = 1u << 3;
		constexpr uint32 Struct = 1u << 4;
		constexpr uint32 Delegate = 1u << 5;
		/** 布局与操作由宿主桥接提供，跳过规范内存布局检查。 */
		constexpr uint32 HostManaged = 1u << 6;
		constexpr uint32 Text = 1u << 7;
	}

	struct FRsValueCodec;
	struct FRsValueStructLayout;

	/** codec 校验与运行失败的结构化错误；符合 EResult 约定。 */
	struct FRsValueError
	{
		EResult Code = EResult::Ok;
		const ANSICHAR* Message = nullptr;
		const FRsValueCodec* Codec = nullptr;
		int32 Index = -1;

		bool IsOk() const
		{
			return Code == EResult::Ok;
		}

		void Clear()
		{
			Code = EResult::Ok;
			Message = nullptr;
			Codec = nullptr;
			Index = -1;
		}

		void Set(EResult InCode, const ANSICHAR* InMessage, const FRsValueCodec* InCodec = nullptr, int32 InIndex = -1)
		{
			Code = InCode;
			Message = InMessage;
			Codec = InCodec;
			Index = InIndex;
		}
	};

	/** 对一段类型擦除存储槽的借用视图。 */
	struct FRsValueSlot
	{
		void* Data = nullptr;
		/** 可用存储字节数；0 表示宿主管理或未知，跳过规范尺寸检查。 */
		int32 Size = 0;
		const FRsValueCodec* Codec = nullptr;
	};

	/** 通用读写载荷；按 kind 与 mode 填充对应字段。 */
	struct FRsValuePayload
	{
		uint64 Bits = 0;
		double Number = 0.0;
		uint64 ObjectId = 0;
		const ANSICHAR* Text = nullptr;
		ANSICHAR* OutText = nullptr;
		int32 Capacity = 0;
		int32 TextLength = -1;
		int32 Count = 0;
		bool bIsSet = false;

		void Clear()
		{
			Bits = 0;
			Number = 0.0;
			ObjectId = 0;
			Text = nullptr;
			OutText = nullptr;
			Capacity = 0;
			TextLength = -1;
			Count = 0;
			bIsSet = false;
		}
	};

	/** 通用原语的上下文；Codec 为空时按 Kind 选择内置 codec。 */
	struct FRsValueContext
	{
		const FRsValueCodec* Codec = nullptr;
		uint32 Kind = 0;
		EValueMode Mode = EValueMode::Default;
		/** 不透明宿主元数据；UE 桥接中指向 const FProperty。 */
		const void* Descriptor = nullptr;
		/** 不透明宿主指针；由桥接自行解释。 */
		const void* Host = nullptr;
		int32 Index = 0;
		uint32 Access = 0;
	};

	/** 规范字符串类值的存储头。 */
	struct FRsValueText
	{
		ANSICHAR* Data = nullptr;
		int32 Length = 0;
		int32 Capacity = 0;
	};

	/** 规范 Array/Set/Map 容器的存储头；数据区由调用方提供。 */
	struct FRsValueContainer
	{
		void* Storage = nullptr;
		int32 Count = 0;
		int32 Capacity = 0;
		int32 Stride = 0;
		int32 Reserved = 0;
	};

	/** 规范委托值的存储；FunctionName 为借用指针。 */
	struct FRsValueDelegate
	{
		uint64 TargetId = 0;
		const ANSICHAR* FunctionName = nullptr;
	};

	/** 容器操作类型。 */
	enum class ERsContainerOp : uint8
	{
		Length = 0,
		Resize = 1,
		Clear = 2,
		GetEntry = 3,
		SetEntry = 4,
		AddEntry = 5,
	};

	struct FRsValueContainerRequest
	{
		ERsContainerOp Op = ERsContainerOp::Length;
		int32 Index = 0;
		int32 Length = 0;
		/** PathSide::Value 或 PathSide::Key。 */
		uint32 Access = 0;
		FRsValueSlot Entry;
		FRsValueSlot Key;
		int32 OutCount = 0;
	};

	/** 结构体字段布局条目。 */
	struct FRsValueStructField
	{
		const ANSICHAR* Name = nullptr;
		int32 Offset = 0;
		const FRsValueCodec* Codec = nullptr;
	};

	/** 结构体布局；字段数组由 arena 拥有并保持稳定。 */
	struct FRsValueStructLayout
	{
		const FRsValueStructField* Fields = nullptr;
		int32 FieldCount = 0;
		int32 Size = 0;
		int32 Alignment = 1;
	};

	/** 不可变 codec 函数表。 */
	struct FRsValueCodec
	{
		EScriptTypeKind Kind = static_cast<EScriptTypeKind>(0);
		int32 Size = 0;
		int32 Alignment = 1;
		uint32 Flags = ECodecFlags::None;
		bool (*Read)(const FRsValueContext& Context, const FRsValueSlot& Slot, FRsValuePayload& Out, FRsValueError& Error) = nullptr;
		bool (*Write)(const FRsValueContext& Context, FRsValueSlot& Slot, const FRsValuePayload& Value, FRsValueError& Error) = nullptr;
		bool (*Clone)(const FRsValueContext& Context, const FRsValueSlot& Source, FRsValueSlot& Destination, FRsValueError& Error) = nullptr;
		bool (*Container)(const FRsValueContext& Context, const FRsValueSlot& Slot, FRsValueContainerRequest& Request, FRsValueError& Error) = nullptr;
		const FRsValueCodec* Element = nullptr;
		const FRsValueCodec* Key = nullptr;
		const FRsValueStructLayout* StructLayout = nullptr;
		int32 PayloadOffset = 0;
	};

	static_assert(sizeof(EResult) == 4, "EResult must remain a 4-byte enum");
	static_assert(sizeof(EScriptTypeKind) == 4, "EScriptTypeKind must remain a 4-byte enum");
	static_assert(sizeof(EValueMode) == 1, "EValueMode must remain a 1-byte enum");
	static_assert(sizeof(ERsContainerOp) == 1, "ERsContainerOp must remain a 1-byte enum");

	static_assert(sizeof(FRsValueError) == 32, "FRsValueError layout changed");
	static_assert(offsetof(FRsValueError, Code) == 0);
	static_assert(offsetof(FRsValueError, Message) == 8);
	static_assert(offsetof(FRsValueError, Codec) == 16);
	static_assert(offsetof(FRsValueError, Index) == 24);

	static_assert(sizeof(FRsValueSlot) == 24, "FRsValueSlot layout changed");
	static_assert(offsetof(FRsValueSlot, Data) == 0);
	static_assert(offsetof(FRsValueSlot, Size) == 8);
	static_assert(offsetof(FRsValueSlot, Codec) == 16);

	static_assert(sizeof(FRsValuePayload) == 56, "FRsValuePayload layout changed");
	static_assert(offsetof(FRsValuePayload, Bits) == 0);
	static_assert(offsetof(FRsValuePayload, Number) == 8);
	static_assert(offsetof(FRsValuePayload, ObjectId) == 16);
	static_assert(offsetof(FRsValuePayload, Text) == 24);
	static_assert(offsetof(FRsValuePayload, OutText) == 32);
	static_assert(offsetof(FRsValuePayload, Capacity) == 40);
	static_assert(offsetof(FRsValuePayload, TextLength) == 44);
	static_assert(offsetof(FRsValuePayload, Count) == 48);
	static_assert(offsetof(FRsValuePayload, bIsSet) == 52);

	static_assert(sizeof(FRsValueContext) == 40, "FRsValueContext layout changed");
	static_assert(offsetof(FRsValueContext, Codec) == 0);
	static_assert(offsetof(FRsValueContext, Kind) == 8);
	static_assert(offsetof(FRsValueContext, Mode) == 12);
	static_assert(offsetof(FRsValueContext, Descriptor) == 16);
	static_assert(offsetof(FRsValueContext, Host) == 24);
	static_assert(offsetof(FRsValueContext, Index) == 32);
	static_assert(offsetof(FRsValueContext, Access) == 36);

	static_assert(sizeof(FRsValueStructField) == 24, "FRsValueStructField layout changed");
	static_assert(offsetof(FRsValueStructField, Name) == 0);
	static_assert(offsetof(FRsValueStructField, Offset) == 8);
	static_assert(offsetof(FRsValueStructField, Codec) == 16);

	static_assert(sizeof(FRsValueStructLayout) == 24, "FRsValueStructLayout layout changed");
	static_assert(offsetof(FRsValueStructLayout, Fields) == 0);
	static_assert(offsetof(FRsValueStructLayout, FieldCount) == 8);
	static_assert(offsetof(FRsValueStructLayout, Size) == 12);
	static_assert(offsetof(FRsValueStructLayout, Alignment) == 16);

	static_assert(sizeof(FRsValueContainerRequest) == 72, "FRsValueContainerRequest layout changed");
	static_assert(offsetof(FRsValueContainerRequest, Op) == 0);
	static_assert(offsetof(FRsValueContainerRequest, Index) == 4);
	static_assert(offsetof(FRsValueContainerRequest, Length) == 8);
	static_assert(offsetof(FRsValueContainerRequest, Access) == 12);
	static_assert(offsetof(FRsValueContainerRequest, Entry) == 16);
	static_assert(offsetof(FRsValueContainerRequest, Key) == 40);
	static_assert(offsetof(FRsValueContainerRequest, OutCount) == 64);

	static_assert(sizeof(FRsValueCodec) == 80, "FRsValueCodec layout changed");
	static_assert(offsetof(FRsValueCodec, Kind) == 0);
	static_assert(offsetof(FRsValueCodec, Size) == 4);
	static_assert(offsetof(FRsValueCodec, Alignment) == 8);
	static_assert(offsetof(FRsValueCodec, Flags) == 12);
	static_assert(offsetof(FRsValueCodec, Read) == 16);
	static_assert(offsetof(FRsValueCodec, Write) == 24);
	static_assert(offsetof(FRsValueCodec, Clone) == 32);
	static_assert(offsetof(FRsValueCodec, Container) == 40);
	static_assert(offsetof(FRsValueCodec, Element) == 48);
	static_assert(offsetof(FRsValueCodec, Key) == 56);
	static_assert(offsetof(FRsValueCodec, StructLayout) == 64);
	static_assert(offsetof(FRsValueCodec, PayloadOffset) == 72);

	static_assert(sizeof(FRsValueText) == 16, "FRsValueText layout changed");
	static_assert(sizeof(FRsValueContainer) == 24, "FRsValueContainer layout changed");
	static_assert(sizeof(FRsValueDelegate) == 16, "FRsValueDelegate layout changed");

	constexpr int32 MaxCodecValidationDepth = 64;

	/** 已知的脚本类型种类。 */
	bool IsKnownCodecKind(EScriptTypeKind Kind);

	/** 返回内置 codec；组合种类返回待组合的模板 codec。 */
	const FRsValueCodec* GetBuiltinCodec(EScriptTypeKind Kind);

	/** 递归校验 codec 树完整性、尺寸/对齐与子节点约束。 */
	bool ValidateValueCodec(const FRsValueCodec* Codec, FRsValueError& Error);

	/** 校验存储槽非空以及固定尺寸/对齐要求。 */
	bool ValidateValueSlot(const FRsValueCodec* Codec, const FRsValueSlot& Slot, FRsValueError& Error);

	/** 通用读原语；成功时按 kind/mode 填充 Out。 */
	bool ReadValue(const FRsValueContext& Context, const FRsValueSlot& Slot, FRsValuePayload& Out, FRsValueError& Error);

	/** 通用写原语；失败时不发布不完整写入（宿主管理布局由 bridge 负责）。 */
	bool WriteValue(const FRsValueContext& Context, FRsValueSlot& Slot, const FRsValuePayload& Value, FRsValueError& Error);

	/** 通用克隆原语；结构体/容器递归使用子 codec。 */
	bool CloneValue(const FRsValueContext& Context, const FRsValueSlot& Source, FRsValueSlot& Destination, FRsValueError& Error);

	/** 返回固定存储字节数；文本类返回 UTF-8/线格式字节长度；失败返回 -1。 */
	int32 GetValueSize(const FRsValueContext& Context, const FRsValueSlot& Slot, FRsValueError& Error);

	/** 通用容器操作原语。 */
	bool ContainerOp(const FRsValueContext& Context, const FRsValueSlot& Container, FRsValueContainerRequest& Request, FRsValueError& Error);

	/**
	 * codec 节点 arena；所有组合/结构体节点由它分配并按注册周期批量释放。
	 * 不提供单节点释放，避免指针悬挂。
	 */
	class FRsValueCodecArena
	{
	public:
		FRsValueCodecArena();
		~FRsValueCodecArena();
		FRsValueCodecArena(const FRsValueCodecArena&) = delete;
		FRsValueCodecArena& operator=(const FRsValueCodecArena&) = delete;

		/** 释放全部节点并重置统计。 */
		void Reset();

		/** 校验并复制一个完整 codec 节点到 arena。 */
		const FRsValueCodec* Allocate(const FRsValueCodec& Prototype, FRsValueError& Error);

		/** 复制结构体布局到 arena；字段数组在 Reset 前稳定有效。 */
		const FRsValueStructLayout* AllocateStructLayout(
			const FRsValueStructField* Fields, int32 FieldCount, int32 Size, int32 Alignment, FRsValueError& Error);

		const FRsValueCodec* BuildOptional(const FRsValueCodec* Element, FRsValueError& Error);
		const FRsValueCodec* BuildArray(const FRsValueCodec* Element, FRsValueError& Error);
		const FRsValueCodec* BuildSet(const FRsValueCodec* Element, FRsValueError& Error);
		const FRsValueCodec* BuildMap(const FRsValueCodec* Key, const FRsValueCodec* Element, FRsValueError& Error);
		/** 计算紧凑布局并构建结构体 codec。 */
		const FRsValueCodec* BuildStruct(const FRsValueStructField* Fields, int32 FieldCount, FRsValueError& Error);

		int32 GetNodeCount() const;
		int32 GetByteCount() const;

		/** Non-dereferencing membership checks against this arena's live allocations. */
		bool ContainsCodec(const void* Pointer) const;
		bool ContainsLayout(const void* Pointer) const;
		bool ContainsFieldArray(const void* Pointer) const;

	private:
		struct FImpl;
		FImpl* Impl = nullptr;
	};

	/** 宿主使用的 codec 注册表：内置表 + 组合 arena。 */
	class FRsValueCodecRegistry
	{
	public:
		FRsValueCodecRegistry() = default;

		const FRsValueCodec* FindBuiltin(EScriptTypeKind Kind) const;
		const FRsValueCodec* ComposeOptional(const FRsValueCodec* Element, FRsValueError& Error);
		const FRsValueCodec* ComposeArray(const FRsValueCodec* Element, FRsValueError& Error);
		const FRsValueCodec* ComposeSet(const FRsValueCodec* Element, FRsValueError& Error);
		const FRsValueCodec* ComposeMap(const FRsValueCodec* Key, const FRsValueCodec* Element, FRsValueError& Error);
		const FRsValueCodec* ComposeStruct(const FRsValueStructField* Fields, int32 FieldCount, FRsValueError& Error);
		const FRsValueCodec* Allocate(const FRsValueCodec& Prototype, FRsValueError& Error);
		FRsValueCodecArena& GetArena();
		const FRsValueCodecArena& GetArena() const;
		void Reset();

	private:
		FRsValueCodecArena Arena;
	};
}
