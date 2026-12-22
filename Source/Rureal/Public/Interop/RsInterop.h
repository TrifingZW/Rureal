#pragma once

#include "CoreMinimal.h"
#include "Interop/RsHostAbi.h"

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <type_traits>

/**
 * Rureal 宿主模块与 Rureal 动态库之间的 C ABI 契约。
 * 内存布局必须与 Plugins/Rureal/Rust/crates/rureal-sys 中的 C 结构体定义保持一致。
 */
namespace Rureal::Interop
{

	/** 库导出函数返回的结果码。 */
	enum class EResult : int32
	{
		Ok = 0,
		InvalidArgument = -1,
		AbiMismatch = -2,
		EntryFailed = -3,
		Panic = -4,
		RegistrationFailed = -5,
	};

	/** 结构化错误类别；数值与 rureal-sys 保持一致。 */
	enum class EScriptErrorCategory : int32
	{
		Runtime = 1,
		Abi = 2,
		Registration = 3,
		Call = 4,
		Task = 5,
		Module = 6,
		Panic = 7,
	};

	/** 传给宿主日志回调的日志级别。 */
	enum class ELogLevel : uint8
	{
		Trace = 0,
		Debug = 1,
		Info = 2,
		Warning = 3,
		Error = 4,
	};

	/** 通过 `rureal_self_test` 分派的自检操作。 */
	namespace SelfTest
	{
		constexpr uint32 GcAcquire = 1;
		constexpr uint32 GcRelease = 2;
		constexpr uint32 Reentrancy = 3;
		constexpr uint32 Strings = 4;
		constexpr uint32 EngineCalls = 5;
	}


	/** 宿主与模块之间通过 Binds 协商的可选能力。 */
	namespace Capabilities
	{
#define RUREAL_CAPABILITY(Name, Bit, Label) constexpr uint64 Name = 1ull << Bit;
#include "../../../../Rust/crates/rureal-sys/capabilities.inl"
#undef RUREAL_CAPABILITY

		constexpr uint64 All = 0
#define RUREAL_CAPABILITY(Name, Bit, Label) | Name
#include "../../../../Rust/crates/rureal-sys/capabilities.inl"
#undef RUREAL_CAPABILITY
			;
	}

	/** 当前宿主实现的能力集合。 */
	RUREAL_API uint64 GetHostCapabilities();

	/**
	 * 停止接收新任务、取消未开始任务并等待已开始的后台任务。
	 *
	 * 必须在卸载任何脚本动态库之前调用一次，因为任务载荷与回调位于这些库中。
	 * 返回 false 表示仍有后台任务未结束、调用线程不正确，或当前正在游戏线程
	 * 任务内部请求卸载；调用方不得卸载脚本库。
	 */
	RUREAL_API bool PrepareForModuleUnload(double TimeoutSeconds = 5.0);

	/**
	 * 卸载的第一阶段：排空任务并关闭回调入口，但保留计时器、异步加载和延迟
	 * 回调，以便在最终提交检查失败时中止卸载而不丢失它们。
	 */
	RUREAL_API bool BeginModuleUnload(double TimeoutSeconds = 5.0);

	/** 卸载的提交阶段：在 BeginModuleUnload 通过最终检查后销毁计时器、加载和延迟回调。 */
	RUREAL_API bool CommitModuleUnload();

	/** 中止卸载：恢复回调排空状态与任务接收，不销毁任何保留的计时器或加载。 */
	RUREAL_API bool AbortModuleUnload();

	/** 在成功卸载或模块重新初始化后恢复任务接收。 */
	RUREAL_API void ResetTaskTracker();

	/** 当前仍被跟踪的脚本任务数。 */
	RUREAL_API int32 GetPendingTaskCount();

	/** 当前仍在执行的后台脚本任务数。 */
	RUREAL_API int32 GetRunningBackgroundTaskCount();

	/** 直接绑定命中次数。 */
	RUREAL_API uint64 GetFastPathHits();

	/** 直接绑定尝试次数。 */
	RUREAL_API uint64 GetFastPathAttempts();

	/** 在临时 Actor 上验证四个直接绑定。 */
	RUREAL_API bool RunFastPathSelfTest();

	/** 任务跟踪器自检：取消排队任务、等待后台任务；只操作本次自检的令牌。 */
	RUREAL_API bool RunTaskLifecycleSelfTest();

	/** 自检相邻位域 bool 写入不会改写其它位。 */
	RUREAL_API bool RunBitfieldSelfTest();


	// 脚本类与类型描述符

	constexpr int32 ScriptAbiVersion = 24;

	/** 脚本函数描述符使用的函数标志。 */
	enum class EScriptFunctionFlags : uint32
	{
		Callable = 1,
		Event = 2,
		Tick = 4,
		BlueprintPure = 8,
		BlueprintEvent = 16,
		Server = 32,
		Client = 64,
		NetMulticast = 128,
		Reliable = 256,
		BlueprintInternalUseOnly = 512,
		Exec = 1024,
		BlueprintAuthorityOnly = 2048,
		BlueprintCosmetic = 4096,
		CallInEditor = 8192,
		WithValidation = 16384,
		Static = 32768,
		BlueprintImplementableEvent = 65536,
	};

	/** 元数据键值对；正文由共享 `script_descriptors.inl` 载荷段落生成。 */
	struct FRsScriptMetadataEntry;

	/** 宿主可识别的脚本类标志。 */
	enum class EScriptClassFlags : uint32
	{
		Abstract = 1 << 0,
		DefaultConfig = 1 << 1,
		Config = 1 << 2,
		Transient = 1 << 3,
		Optional = 1 << 4,
		NotPlaceable = 1 << 5,
		PerObjectConfig = 1 << 6,
		EditInlineNew = 1 << 7,
		CollapseCategories = 1 << 8,
		Const = 1 << 9,
		DefaultToInstanced = 1 << 10,
		Hidden = 1 << 11,
		HideDropDown = 1 << 12,
		GlobalUserConfig = 1 << 13,
		Deprecated = 1 << 14,
		MinimalAPI = 1 << 15,
		RequiredAPI = 1 << 16,
		ConfigDoNotCheckDefaults = 1 << 17,
		ProjectUserConfig = 1 << 18,
		NeedsDeferredDependencyLoading = 1 << 19,
		MatchedSerializers = 1 << 20,
	};

	/** 函数参数、属性与结构体字段共用的类型种类。 */
	enum class EScriptTypeKind : uint32
	{
#define RUREAL_SCRIPT_TYPE(Kind, RustConstant, Tag, Reflection, Aliases) Kind = Tag,
#include "../../../../Rust/crates/rureal-sys/script_types.inl"
#undef RUREAL_SCRIPT_TYPE
	};

	namespace ScriptTypeRules
	{
#define RUREAL_TYPE_CAPABILITY(Name, Bit, Label) constexpr uint16 Name = static_cast<uint16>(1u << (Bit));
#define RUREAL_TYPE_CAPABILITIES(Kind, Capabilities)
#include "../../../../Rust/crates/rureal-sys/type_capabilities.inl"
#undef RUREAL_TYPE_CAPABILITY
#undef RUREAL_TYPE_CAPABILITIES

		constexpr uint16 TraitsFor(uint32 Tag)
		{
			switch (static_cast<EScriptTypeKind>(Tag))
			{
#define RUREAL_TYPE_CAPABILITY(Name, Bit, Label)
#define RUREAL_TYPE_CAPABILITIES(Kind, Capabilities) case EScriptTypeKind::Kind: return static_cast<uint16>((Capabilities) | Known);
#include "../../../../Rust/crates/rureal-sys/type_capabilities.inl"
#undef RUREAL_TYPE_CAPABILITY
#undef RUREAL_TYPE_CAPABILITIES
			default: return 0;
			}
		}
	}

	/** 容器元素访问时的选择侧。 */
	namespace PathSide
	{
		constexpr uint32 Value = 0;
		constexpr uint32 Key = 1;
	}

	/** 宿主可识别的属性标志。 */
	enum class EScriptPropertyFlags : uint32
	{
		Edit = 1,
		BlueprintVisible = 2,
		BlueprintReadOnly = 4,
		Component = 8,
		BlueprintAssignable = 16,
		Replicated = 32,
		RootComponent = 64,
		EditDefaultsOnly = 128,
		EditInstanceOnly = 256,
		AdvancedDisplay = 512,
		ExposeOnSpawn = 1024,
		SaveGame = 2048,
		Transient = 4096,
		DuplicateTransient = 8192,
		NoClear = 16384,
		FieldNotify = 32768,
		BlueprintInternalUseOnly = 65536,
		Config = 1 << 17,
		Instanced = 1 << 18,
		Export = 1 << 19,
		EditFixedSize = 1 << 20,
		EditConst = 1 << 21,
		AssetRegistrySearchable = 1 << 22,
		SimpleDisplay = 1 << 23,
		Protected = 1 << 24,
		GlobalConfig = 1 << 25,
		NonPIEDuplicateTransient = 1 << 26,
		EditorOnly = 1 << 27,
		RepSkip = 1 << 28,
		TextExportTransient = 1 << 29,
		PersistentInstance = 1 << 30,
		NonTransactional = 1u << 31,
	};

	/** 宿主可识别的参数标志。 */
	enum class EScriptParamFlags : uint32
	{
		Out = 1,
		Return = 2,
		Reference = 4,
		Const = 8,
	};

	/** 传入脚本跳板函数的一次函数调用缓冲区；由共享清单生成。 */
	struct FRsScriptCallContext;

	static_assert(sizeof(void*) == 8);

	/** 递归类型描述、路径段与访问路径载荷由共享清单生成。 */

	/** 对单个对象调用脚本函数；成功返回零，发生已隔离的 panic 时返回非零。 */
	// FScriptInvokeFn / FScriptValidateFn / FScriptCustomReplicationFn /
	// FScriptInstanceFn are generated from script_callbacks.inl in RsHostAbi.h.

	/** 参数载荷由共享 `script_descriptors.inl` 清单生成；此处仅为前置声明。 */
	struct FRsScriptParamDescriptor;

	/** 脚本函数与属性载荷由共享 `script_descriptors.inl` 清单生成。 */

	/** 类型擦除值与属性值节点载荷由共享清单生成。 */

	/** 一个导出给宿主的默认组件；布局由共享清单生成。 */

	/** 组件描述符标志。 */
	namespace EScriptComponentFlags
	{
		/** 不创建新的构造脚本节点，而是重写基类同名组件的类。 */
		constexpr uint32 Override = 1;
	}

	/** 脚本类描述符可选特性位。 */
	namespace ScriptClassFeatures
	{
		constexpr uint64 ModuleInfo = 1ull << 0;

		/** 对应 SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE。使用同一真实 UObject id，
		 * 每个声明类独立创建、借用和幂等销毁自己的 Rust 值；构造失败通过现有
		 * HostErrorCallback(Panic) 上报，允许宿主从失败层起逆序撤销。
		 * 仅成对回调不足以证明支持此契约。继承链各层必须显式置位；未置位的
		 * 旧描述符仍可独立使用，但不得作为 Rust 继承链的父层或子层。 */
		inline constexpr uint64 DeclaredInstanceState = 1ull << 1;
	}

	/** 通用描述符扩展的作用域。 */
	enum class EScriptExtensionScope : uint32
	{
		Module = 1,
		Class = 2,
		Function = 3,
		Property = 4,
	};

	/** 通用描述符扩展记录；按 Scope + OwnerPath + Kind 解释 Data，布局由共享清单生成。 */

	namespace ScriptExtensionKinds
	{
		/** Data 指向 FRsModuleInfoExtension。 */
		constexpr uint32 ModuleInfo = 1;
	}

	/** 模块信息扩展载荷；布局由共享清单生成。 */

	/** 枚举、结构体与接口描述符使用的 ABI 版本。 */
	constexpr int32 ScriptTypeAbiVersion = 9;

	/** 宿主可识别的接口标志。 */
	enum class EScriptInterfaceFlags : uint32
	{
		CannotImplementInBlueprint = 1 << 0,
	};

	/**
	 * 五个顶层脚本描述符（类、委托、接口、枚举、结构体）的固定头部与正文，
	 * 以及所有指针载荷结构体，都由共享 `script_descriptors.inl` 清单生成。
	 */

	/** 一个枚举条目；布局由共享清单生成。 */

	/** 导出为 UEnum 的 Rust 枚举由共享清单生成。 */

	/** 导出为 UScriptStruct 的 Rust 结构体的单个字段；布局由共享清单生成。 */

	/** 导出为 UScriptStruct 的 Rust 结构体由共享清单生成。 */

	/** 共享固定前缀；ABI 或尺寸不匹配时只能读取这 8 字节。 */
	struct FRsScriptDescriptorHeader
	{
		int32 AbiVersion = 0;
		int32 Size = 0;
	};

	static_assert(sizeof(FRsScriptDescriptorHeader) == 8);
	static_assert(alignof(FRsScriptDescriptorHeader) == alignof(int32));

	template <typename TDescriptor>
	struct TScriptDescriptorAbi;

#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_int32 int32
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_uint32 uint32
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_uint64 uint64
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_int64 int64
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_double double
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_utf8 const ANSICHAR*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_utf8_array const ANSICHAR* const*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptParamDescriptor const FRsScriptParamDescriptor*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptFunctionDescriptor const FRsScriptFunctionDescriptor*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptPropertyDescriptor const FRsScriptPropertyDescriptor*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptComponentDescriptor const FRsScriptComponentDescriptor*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptEnumValueDescriptor const FRsScriptEnumValueDescriptor*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptStructFieldDescriptor const FRsScriptStructFieldDescriptor*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptMetadataEntry const FRsScriptMetadataEntry*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptTypeDescriptor const FRsScriptTypeDescriptor*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptPathSegment const FRsScriptPathSegment*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_uint8_ptr uint8*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_int32_ptr const int32*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_void_ptr const void*
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_inline_RsScriptValue FRsScriptValue
	#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptInstanceFn FScriptInstanceFn
	#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptInvokeFn FScriptInvokeFn
	#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptValidateFn FScriptValidateFn
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptCustomReplicationFn FScriptCustomReplicationFn
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_ABI_class ScriptAbiVersion
#define RUREAL_SCRIPT_DESCRIPTOR_CPP_ABI_type ScriptTypeAbiVersion

	// 1) 固定头部、正文与已迁移的指针载荷。
#define RUREAL_SCRIPT_DESCRIPTOR(Rust, Native, Abi, Size, Align, Doc) \
	struct Native \
	{
#define RUREAL_SCRIPT_DESCRIPTOR_FIELD(Rust, Type, RustField, NativeField, Offset, Doc) \
	RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_##Type NativeField = {};
#define RUREAL_SCRIPT_DESCRIPTOR_END() };
#define RUREAL_SCRIPT_PAYLOAD(Rust, Native, Size, Align, Doc) \
	struct Native \
	{
#define RUREAL_SCRIPT_PAYLOAD_FIELD(Rust, Type, RustField, NativeField, Offset, Doc) \
	RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_##Type NativeField = {};
#define RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT(Rust, Type, RustField, NativeField, Offset, Default, Doc) \
	RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_##Type NativeField = Default;
#define RUREAL_SCRIPT_PAYLOAD_END() };
#include "../../../../Rust/crates/rureal-sys/script_descriptors.inl"

	// 2) 每个指针字段的可空、借用、所有权与释放责任来自同一共享清单。
	// 编译期核对字段确实为指针、配对计数为 int32、配对存在性也为指针；
	// 运行期按清单生成可空性/计数配对/存在性配对的校验表。
	/** 共享指针契约的可空性与配对类别。 */
	enum class EScriptPointerNullability : uint8
	{
		Nullable,
		NonNull,
		CountPaired,
		Paired,
	};

	/** 契约类别的稳定文本，用于诊断。 */
	inline const TCHAR* GetScriptPointerNullabilityName(EScriptPointerNullability Value)
	{
		switch (Value)
		{
		case EScriptPointerNullability::NonNull:
			return TEXT("NonNull");
		case EScriptPointerNullability::CountPaired:
			return TEXT("CountPaired");
		case EScriptPointerNullability::Paired:
			return TEXT("Paired");
		case EScriptPointerNullability::Nullable:
		default:
			return TEXT("Nullable");
		}
	}

	/** 无配对字段时的占位偏移。 */
	constexpr uint32 NoScriptPointerPairing = static_cast<uint32>(-1);

	/** 由共享契约行生成的一项运行期校验；偏移只描述当前 64 位布局。 */
	struct FRsScriptPointerContract
	{
		const TCHAR* Field = nullptr;
		uint32 Offset = 0;
		uint32 PairingOffset = NoScriptPointerPairing;
		EScriptPointerNullability Nullability = EScriptPointerNullability::Nullable;
	};

	/** 一次指针契约失败的位置与类别。 */
	struct FRsScriptPointerViolation
	{
		const TCHAR* Field = nullptr;
		EScriptPointerNullability Nullability = EScriptPointerNullability::Nullable;
	};

	/** 每个描述符或载荷结构体的契约表；仅对共享清单声明的类型特化。 */
	template <typename TDescriptor>
	struct TScriptPointerContracts;

#define RUREAL_SCRIPT_POINTER_NULLABILITY_Nullable Rureal::Interop::EScriptPointerNullability::Nullable
#define RUREAL_SCRIPT_POINTER_NULLABILITY_NonNull Rureal::Interop::EScriptPointerNullability::NonNull
#define RUREAL_SCRIPT_POINTER_NULLABILITY_CountPaired Rureal::Interop::EScriptPointerNullability::CountPaired
#define RUREAL_SCRIPT_POINTER_NULLABILITY_Paired Rureal::Interop::EScriptPointerNullability::Paired

#define RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_Nullable(Native, NativeField)
#define RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_NonNull(Native, NativeField)
#define RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_CountPaired(Native, NativeField) \
	static_assert(std::is_same_v<decltype(Native::NativeField), int32>, \
		"Rureal CountPaired contract names a non-int32 count: " #Native "::" #NativeField);
#define RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_Paired(Native, NativeField) \
	static_assert(std::is_pointer_v<decltype(Native::NativeField)>, \
		"Rureal Paired contract names a non-pointer presence field: " #Native "::" #NativeField);

#define RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(Rust, Native)
#define RUREAL_SCRIPT_POINTER_CONTRACT(Rust, Native, RustField, NativeField, Nullability, Borrow, Ownership, Release, Pairing, PairingNative) \
	static_assert(std::is_pointer_v<decltype(Native::NativeField)>, \
		"Rureal pointer contract names a non-pointer field: " #Native "::" #NativeField); \
	RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_##Nullability(Native, PairingNative)
#define RUREAL_SCRIPT_POINTER_CONTRACTS_END()
#include "../../../../Rust/crates/rureal-sys/script_pointer_contracts.inl"
#undef RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN
#undef RUREAL_SCRIPT_POINTER_CONTRACT
#undef RUREAL_SCRIPT_POINTER_CONTRACTS_END

	// 运行期校验表：只使用清单中的偏移与类别，不改变任何结构体布局或线格式。
#define RUREAL_SCRIPT_POINTER_PAIRING_Nullable(Native, NativeField) NoScriptPointerPairing
#define RUREAL_SCRIPT_POINTER_PAIRING_NonNull(Native, NativeField) NoScriptPointerPairing
#define RUREAL_SCRIPT_POINTER_PAIRING_CountPaired(Native, NativeField) \
	static_cast<uint32>(offsetof(Native, NativeField))
#define RUREAL_SCRIPT_POINTER_PAIRING_Paired(Native, NativeField) \
	static_cast<uint32>(offsetof(Native, NativeField))

#define RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(Rust, Native) \
	template <> struct TScriptPointerContracts<Native> \
	{ \
		static constexpr FRsScriptPointerContract Rows[] = {
#define RUREAL_SCRIPT_POINTER_CONTRACT(Rust, Native, RustField, NativeField, Nullability, Borrow, Ownership, Release, Pairing, PairingNative) \
		FRsScriptPointerContract{TEXT(#NativeField), static_cast<uint32>(offsetof(Native, NativeField)), RUREAL_SCRIPT_POINTER_PAIRING_##Nullability(Native, PairingNative), RUREAL_SCRIPT_POINTER_NULLABILITY_##Nullability},
#define RUREAL_SCRIPT_POINTER_CONTRACTS_END() \
		}; \
		static constexpr int32 Num = static_cast<int32>(sizeof(Rows) / sizeof(Rows[0])); \
	};
#include "../../../../Rust/crates/rureal-sys/script_pointer_contracts.inl"
#undef RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN
#undef RUREAL_SCRIPT_POINTER_CONTRACT
#undef RUREAL_SCRIPT_POINTER_CONTRACTS_END

#undef RUREAL_SCRIPT_POINTER_PAIRING_Nullable
#undef RUREAL_SCRIPT_POINTER_PAIRING_NonNull
#undef RUREAL_SCRIPT_POINTER_PAIRING_CountPaired
#undef RUREAL_SCRIPT_POINTER_PAIRING_Paired
#undef RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_Nullable
#undef RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_NonNull
#undef RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_CountPaired
#undef RUREAL_SCRIPT_POINTER_PAIRING_ASSERT_Paired
#undef RUREAL_SCRIPT_POINTER_NULLABILITY_Nullable
#undef RUREAL_SCRIPT_POINTER_NULLABILITY_NonNull
#undef RUREAL_SCRIPT_POINTER_NULLABILITY_CountPaired
#undef RUREAL_SCRIPT_POINTER_NULLABILITY_Paired

	/** 只读取指针的机器字，不把函数指针或对象指针转换成其它指针类型。 */
	inline bool ScriptPointerIsPresent(const uint8* Base, uint32 Offset)
	{
		std::uintptr_t Bits = 0;
		std::memcpy(&Bits, Base + Offset, sizeof(Bits));
		return Bits != 0;
	}

	/**
	 * 按共享契约执行运行期可空性、计数配对和存在性配对校验。
	 * 非空检查不证明指针可读、长度正确、对齐正确或寿命足够；
	 * 这些仍由登记/调用路径在读取数据时负责。
	 */
	template <typename TDescriptor>
	bool ValidateScriptPointerContracts(
		const TDescriptor& Descriptor, FRsScriptPointerViolation& OutViolation)
	{
		static_assert(sizeof(std::uintptr_t) == sizeof(void*));
		static_assert(std::is_trivially_copyable_v<TDescriptor>);

		const uint8* const Base = reinterpret_cast<const uint8*>(&Descriptor);
		for (int32 Index = 0; Index < TScriptPointerContracts<TDescriptor>::Num; ++Index)
		{
			const FRsScriptPointerContract& Contract = TScriptPointerContracts<TDescriptor>::Rows[Index];
			if (Contract.Nullability == EScriptPointerNullability::Nullable)
			{
				continue;
			}

			const bool bPresent = ScriptPointerIsPresent(Base, Contract.Offset);
			bool bValid = true;
			switch (Contract.Nullability)
			{
			case EScriptPointerNullability::NonNull:
				bValid = bPresent;
				break;
			case EScriptPointerNullability::CountPaired:
			{
				int32 Count = 0;
				std::memcpy(&Count, Base + Contract.PairingOffset, sizeof(Count));
				bValid = Count >= 0 && (Count == 0 || bPresent);
				break;
			}
			case EScriptPointerNullability::Paired:
				bValid = bPresent == ScriptPointerIsPresent(Base, Contract.PairingOffset);
				break;
			case EScriptPointerNullability::Nullable:
			default:
				break;
			}

			if (!bValid)
			{
				OutViolation.Field = Contract.Field;
				OutViolation.Nullability = Contract.Nullability;
				return false;
			}
		}
		return true;
	}

	// 3) 每个描述符的精确 ABI 家族；载荷没有独立 ABI 头部。
#undef RUREAL_SCRIPT_DESCRIPTOR
#undef RUREAL_SCRIPT_DESCRIPTOR_FIELD
#undef RUREAL_SCRIPT_DESCRIPTOR_END
#undef RUREAL_SCRIPT_PAYLOAD
#undef RUREAL_SCRIPT_PAYLOAD_FIELD
#undef RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT
#undef RUREAL_SCRIPT_PAYLOAD_END
#define RUREAL_SCRIPT_DESCRIPTOR(Rust, Native, Abi, Size, Align, Doc) \
	template <> struct TScriptDescriptorAbi<Native> \
	{ \
		static constexpr int32 Value = RUREAL_SCRIPT_DESCRIPTOR_CPP_ABI_##Abi; \
	};
#define RUREAL_SCRIPT_DESCRIPTOR_FIELD(Rust, Type, RustField, NativeField, Offset, Doc)
#define RUREAL_SCRIPT_DESCRIPTOR_END()
#define RUREAL_SCRIPT_PAYLOAD(Rust, Native, Size, Align, Doc)
#define RUREAL_SCRIPT_PAYLOAD_FIELD(Rust, Type, RustField, NativeField, Offset, Doc)
#define RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT(Rust, Type, RustField, NativeField, Offset, Default, Doc)
#define RUREAL_SCRIPT_PAYLOAD_END()
#include "../../../../Rust/crates/rureal-sys/script_descriptors.inl"

	// 4) 64 位布局断言；所有已声明载荷都由同一清单派生。
#undef RUREAL_SCRIPT_DESCRIPTOR
#undef RUREAL_SCRIPT_DESCRIPTOR_FIELD
#undef RUREAL_SCRIPT_DESCRIPTOR_END
#undef RUREAL_SCRIPT_PAYLOAD
#undef RUREAL_SCRIPT_PAYLOAD_FIELD
#undef RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT
#undef RUREAL_SCRIPT_PAYLOAD_END
#define RUREAL_SCRIPT_DESCRIPTOR(Rust, Native, Abi, Size, Align, Doc) \
	static_assert(std::is_same_v<Native, F##Rust>); \
	static_assert(sizeof(Native) == Size); \
	static_assert(alignof(Native) == Align);
#define RUREAL_SCRIPT_DESCRIPTOR_FIELD(Rust, Type, RustField, NativeField, Offset, Doc) \
	static_assert(offsetof(F##Rust, NativeField) == Offset);
#define RUREAL_SCRIPT_DESCRIPTOR_END()
#define RUREAL_SCRIPT_PAYLOAD(Rust, Native, Size, Align, Doc) \
	static_assert(std::is_same_v<Native, F##Rust>); \
	static_assert(sizeof(Native) == Size); \
	static_assert(alignof(Native) == Align);
#define RUREAL_SCRIPT_PAYLOAD_FIELD(Rust, Type, RustField, NativeField, Offset, Doc) \
	static_assert(offsetof(F##Rust, NativeField) == Offset);
#define RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT(Rust, Type, RustField, NativeField, Offset, Default, Doc) \
	static_assert(offsetof(F##Rust, NativeField) == Offset);
#define RUREAL_SCRIPT_PAYLOAD_END()
#include "../../../../Rust/crates/rureal-sys/script_descriptors.inl"

#undef RUREAL_SCRIPT_DESCRIPTOR
#undef RUREAL_SCRIPT_DESCRIPTOR_FIELD
#undef RUREAL_SCRIPT_DESCRIPTOR_END
#undef RUREAL_SCRIPT_PAYLOAD
#undef RUREAL_SCRIPT_PAYLOAD_FIELD
#undef RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT
#undef RUREAL_SCRIPT_PAYLOAD_END
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_int32
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_uint32
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_uint64
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_int64
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_double
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_utf8
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_utf8_array
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptParamDescriptor
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptFunctionDescriptor
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptPropertyDescriptor
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptComponentDescriptor
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptEnumValueDescriptor
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptStructFieldDescriptor
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptMetadataEntry
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptTypeDescriptor
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_desc_RsScriptPathSegment
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_uint8_ptr
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_int32_ptr
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_void_ptr
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_inline_RsScriptValue
	#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptInstanceFn
	#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptInvokeFn
	#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptValidateFn
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_TYPE_fn_ScriptCustomReplicationFn
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_ABI_class
#undef RUREAL_SCRIPT_DESCRIPTOR_CPP_ABI_type

	/**
	 * 只复制固定 8 字节头部；仅当具体描述符的 ABI 与完整尺寸都精确匹配时，
	 * 调用方才可以读取正文。
	 */
	template <typename TDescriptor>
	inline bool TryReadScriptDescriptorHeader(
		const TDescriptor* Descriptor, FRsScriptDescriptorHeader& Header)
	{
		static_assert(sizeof(FRsScriptDescriptorHeader) == 8);
		static_assert(offsetof(TDescriptor, AbiVersion) == 0);
		static_assert(offsetof(TDescriptor, Size) == 4);

		if (Descriptor == nullptr)
		{
			Header.AbiVersion = -1;
			Header.Size = -1;
			return false;
		}

		std::memcpy(&Header, Descriptor, sizeof(Header));
		return Header.AbiVersion == TScriptDescriptorAbi<TDescriptor>::Value
			&& Header.Size == static_cast<int32>(sizeof(TDescriptor));
	}
}
