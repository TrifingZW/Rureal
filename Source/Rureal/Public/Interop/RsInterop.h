#pragma once

#include "CoreMinimal.h"

/**
 * Rureal 宿主模块与 Rureal 动态库之间的 C ABI 契约（ABI v3）。
 * 内存布局必须与 Plugins/Rureal/Rust/crates/rureal-sys 中的 C 结构体定义保持一致。
 */
namespace Rureal::Interop
{
	/** 握手时协商的 ABI 版本。 */
	constexpr int32 AbiVersion = 3;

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

	/** 由宿主实现的 UTF-8 日志回调。 */
	using FLogFn = void (*)(const ANSICHAR* CrateName, const ANSICHAR* Message, uint8 Level);

	/** 由宿主实现的 UTF-8 错误回调。 */
	using FErrorFn = void (*)(const ANSICHAR* CrateName, const ANSICHAR* Message, int32 Code);

	/** 按名称查询宿主扁平 C API 注册表；名称为 UTF-8 编码。 */
	using FGetBoundFunctionFn = void* (*)(const ANSICHAR* BinderName, const ANSICHAR* FunctionName, int32 ParameterSize);

	/** 入口调用时传递给 Rureal 库的宿主能力表。 */
	struct FRsHostTable
	{
		int32 AbiVersion = Rureal::Interop::AbiVersion;
		int32 Size = 0;
		const ANSICHAR* EngineVersion = nullptr;
		const ANSICHAR* ProjectDir = nullptr;
		FLogFn Log = nullptr;
		FErrorFn ReportError = nullptr;
		FGetBoundFunctionFn GetBoundFunction = nullptr;
	};

	/** 导出签名：查询 ABI 版本。 */
	using FAbiVersionFn = int32 (*)();

	/** 导出签名：模块入口。 */
	using FEntryFn = int32 (*)(const FRsHostTable* Host);

	/** 导出签名：模块关闭。 */
	using FShutdownFn = void (*)();

	/** 导出签名：panic 隔离自检。 */
	using FSelfTestPanicFn = int32 (*)();

	/** 导出签名：运行时自检（参见 SelfTest 操作码）。 */
	using FSelfTestFn = int32 (*)(uint32 Op, uint64 Arg);

	/** 导出签名：当前正在进行的脚本调用数量。 */
	using FActiveCallsFn = uint32 (*)();

	/** 宿主与模块之间通过 Binds 协商的可选能力。 */
	namespace Capabilities
	{
		constexpr uint64 TaskSchedulerV2 = 1ull << 0;
		constexpr uint64 ModuleDependencies = 1ull << 1;
		constexpr uint64 LoadOrderFile = 1ull << 2;
		constexpr uint64 UnloadableModules = 1ull << 3;
		constexpr uint64 TaskDiagnostics = 1ull << 4;
		constexpr uint64 ReentrancyGuard = 1ull << 5;
		constexpr uint64 HostDiagnostics = 1ull << 6;
		constexpr uint64 StructuredErrors = 1ull << 7;
		constexpr uint64 ClassModuleInfo = 1ull << 8;
		constexpr uint64 DescriptorExtensions = 1ull << 9;
		constexpr uint64 DirectBindings = 1ull << 10;

		constexpr uint64 All = TaskSchedulerV2 | ModuleDependencies | LoadOrderFile
			| UnloadableModules | TaskDiagnostics | ReentrancyGuard | HostDiagnostics
			| StructuredErrors | ClassModuleInfo | DescriptorExtensions | DirectBindings;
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

	/** 任务跟踪器自检：取消排队任务、等待后台任务、Reset 后可继续调度。 */
	RUREAL_API bool RunTaskLifecycleSelfTest();

	/** 导出符号名称。 */
	namespace Exports
	{
		inline const TCHAR* AbiVersion = TEXT("rureal_abi_version");
		inline const TCHAR* Entry = TEXT("rureal_entry");
		inline const TCHAR* Shutdown = TEXT("rureal_shutdown");
		inline const TCHAR* SelfTestPanic = TEXT("rureal_self_test_panic");
		inline const TCHAR* SelfTest = TEXT("rureal_self_test");
		inline const TCHAR* ActiveCalls = TEXT("rureal_active_calls");
	}

	// 脚本类与类型描述符

	constexpr int32 ScriptAbiVersion = 23;

	/** 宿主仍接受的最低脚本类描述符版本。 */
	constexpr int32 MinScriptAbiVersion = 22;

	/** 首次提供模块信息可选尾部的描述符版本。 */
	constexpr int32 ModuleInfoAbiVersion = 23;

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

	/** 一个元数据键值对；键与值均为 UTF-8。 */
	struct FRsScriptMetadataEntry
	{
		const ANSICHAR* Key = nullptr;
		const ANSICHAR* Value = nullptr;
	};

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
		Int32 = 1,
		Float = 2,
		Double = 3,
		Bool = 4,
		UInt8 = 5,
		String = 6,
		Name = 7,
		Object = 8,
		Struct = 9,
		Delegate = 10,
		Array = 11,
		Map = 12,
		Set = 13,
		Interface = 14,
		Enum = 15,
		Class = 16,
		Text = 17,
		SoftObject = 18,
		SoftClass = 19,
		Optional = 20,
		DelegateSingle = 21,
		Int64 = 22,
		UInt64 = 23,
		Int16 = 24,
		UInt16 = 25,
		Int8 = 26,
		WeakObject = 27,
		Utf8String = 28,
		LazyObject = 29,
		FieldPath = 30,
	};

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

	/** 传入脚本跳板函数的一次函数调用缓冲区。 */
	struct FRsScriptCallContext
	{
		uint8* Params = nullptr;
		const int32* ParamOffsets = nullptr;
		uint8* ReturnAddress = nullptr;
		int32 Reserved = 0;
		const void* Function = nullptr;
	};

	/** 嵌套容器与接口值使用的递归类型描述。 */
	struct FRsScriptTypeDescriptor
	{
		uint32 Kind = 0;
		uint32 Pad = 0;
		const ANSICHAR* TypePath = nullptr;
		const FRsScriptTypeDescriptor* Inner = nullptr;
		const FRsScriptTypeDescriptor* Key = nullptr;
	};

	/** 访问路径中的单个容器下降层级。 */
	struct FRsScriptPathSegment
	{
		uint32 Kind = 0;
		int32 Index = 0;
		uint32 Side = 0;
		uint32 Pad = 0;
	};

	/** 供嵌套容器访问器使用的属性路径。 */
	struct FRsScriptAccessPath
	{
		const ANSICHAR* Property = nullptr;
		const FRsScriptPathSegment* Segments = nullptr;
		int32 SegmentCount = 0;
		int32 Pad = 0;
		const ANSICHAR* Field = nullptr;
	};

	/** 对单个对象调用脚本函数；成功返回零，发生已隔离的 panic 时返回非零。 */
	using FScriptInvokeFn = int32 (*)(uint64 ObjectId, const FRsScriptCallContext* Context);

	/** RPC 校验函数；返回零表示通过，非零表示拒绝。 */
	using FScriptValidateFn = int32 (*)(uint64 ObjectId, const FRsScriptCallContext* Context);

	/** 自定义复制条件回调；返回位掩码，第 i 位对应描述符顺序中的第 i 个自定义属性。 */
	using FScriptCustomReplicationFn = uint32 (*)(uint64 ObjectId);

	/** 创建或销毁脚本对象的 Rust 部分。 */
	using FScriptInstanceFn = void (*)(uint64 ObjectId);

	/** 一个脚本函数参数或返回值。 */
	struct FRsScriptParamDescriptor
	{
		const ANSICHAR* Name = nullptr;
		uint32 Kind = 0;
		uint32 Flags = 0;
		const ANSICHAR* TypePath = nullptr;
		const FRsScriptTypeDescriptor* TypeTree = nullptr;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 一个导出给宿主的脚本函数。 */
	struct FRsScriptFunctionDescriptor
	{
		const ANSICHAR* Name = nullptr;
		uint32 Flags = 0;
		const FRsScriptParamDescriptor* Params = nullptr;
		int32 ParamCount = 0;
		FScriptInvokeFn Invoke = nullptr;
		FScriptValidateFn Validate = nullptr;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 一个导出给宿主的脚本属性。 */
	struct FRsScriptPropertyDescriptor
	{
		const ANSICHAR* Name = nullptr;
		uint32 Kind = 0;
		uint32 Flags = 0;
		const ANSICHAR* TypePath = nullptr;
		double DefaultValue = 0.0;
		const ANSICHAR* DefaultString = nullptr;
		uint32 Pad = 0;
		uint32 InnerKind = 0;
		const ANSICHAR* InnerTypePath = nullptr;
		uint32 KeyKind = 0;
		const ANSICHAR* KeyTypePath = nullptr;
		uint32 ValueKind = 0;
		const ANSICHAR* ValueTypePath = nullptr;
		const FRsScriptTypeDescriptor* TypeTree = nullptr;
		const ANSICHAR* RepNotify = nullptr;
		const ANSICHAR* Getter = nullptr;
		const ANSICHAR* Setter = nullptr;
		const ANSICHAR* LifetimeCondition = nullptr;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 用于映射/集合写入的类型擦除值。 */
	struct FRsScriptValue
	{
		uint32 Kind = 0;
		uint32 Pad = 0;
		double Number = 0.0;
		const ANSICHAR* String = nullptr;
		uint64 Object = 0;
	};

	/** 一个导出给宿主的默认组件。 */
	struct FRsScriptComponentDescriptor
	{
		const ANSICHAR* Name = nullptr;
		const ANSICHAR* ClassPath = nullptr;
		uint32 Flags = 0;
		uint32 Pad = 0;
		const ANSICHAR* AttachmentComponent = nullptr;
		const ANSICHAR* AttachmentSocket = nullptr;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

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
	}

	/** 通用描述符扩展的作用域。 */
	enum class EScriptExtensionScope : uint32
	{
		Module = 1,
		Class = 2,
		Function = 3,
		Property = 4,
	};

	/** 通用描述符扩展记录；按 Scope + OwnerPath + Kind 解释 Data。 */
	struct FRsScriptExtension
	{
		uint32 Scope = 0;
		uint32 Kind = 0;
		int32 Size = 0;
		int32 DataSize = 0;
		const ANSICHAR* OwnerPath = nullptr;
		const void* Data = nullptr;
	};

	namespace ScriptExtensionKinds
	{
		/** Data 指向 FRsModuleInfoExtension。 */
		constexpr uint32 ModuleInfo = 1;
	}

	/** 模块信息扩展载荷。 */
	struct FRsModuleInfoExtension
	{
		int32 SchemaVersion = 1;
		int32 Pad = 0;
		const ANSICHAR* ModuleName = nullptr;
		const ANSICHAR* ModuleVersion = nullptr;
	};

	/** 导出给宿主的 Rust 脚本类描述符。 */
	struct FRsScriptClassDescriptor
	{
		int32 AbiVersion = 0;
		int32 Size = 0;
		const ANSICHAR* ClassName = nullptr;
		const ANSICHAR* BaseClassPath = nullptr;
		const FRsScriptFunctionDescriptor* Functions = nullptr;
		int32 FunctionCount = 0;
		const FRsScriptPropertyDescriptor* Properties = nullptr;
		int32 PropertyCount = 0;
		const FRsScriptComponentDescriptor* Components = nullptr;
		int32 ComponentCount = 0;
		FScriptInstanceFn CreateInstance = nullptr;
		FScriptInstanceFn DestroyInstance = nullptr;
		const ANSICHAR* const* Interfaces = nullptr;
		int32 InterfaceCount = 0;
		uint32 ClassFlags = 0;
		FScriptCustomReplicationFn GetCustomReplicationState = nullptr;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
		const ANSICHAR* ConfigName = nullptr;

		// ABI 23 可选尾部：旧模块可以省略这些字段，用 Size 判断是否可读。
		const ANSICHAR* ModuleName = nullptr;
		const ANSICHAR* ModuleVersion = nullptr;
		uint64 FeatureFlags = 0;
	};

	/** 枚举、结构体与接口描述符使用的 ABI 版本。 */
	constexpr int32 ScriptTypeAbiVersion = 8;

	/** 宿主可识别的接口标志。 */
	enum class EScriptInterfaceFlags : uint32
	{
		CannotImplementInBlueprint = 1 << 0,
	};

	/** 导出为蓝图多播委托签名的 Rust trait。 */
	struct FRsScriptDelegateDescriptor
	{
		int32 AbiVersion = 0;
		int32 Size = 0;
		const ANSICHAR* Name = nullptr;
		const ANSICHAR* Path = nullptr;
		const FRsScriptParamDescriptor* Params = nullptr;
		int32 ParamCount = 0;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 导出为蓝图接口的 Rust trait。 */
	struct FRsScriptInterfaceDescriptor
	{
		int32 AbiVersion = 0;
		int32 Size = 0;
		const ANSICHAR* Name = nullptr;
		const ANSICHAR* Path = nullptr;
		const FRsScriptFunctionDescriptor* Functions = nullptr;
		int32 FunctionCount = 0;
		uint32 Flags = 0;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 一个枚举条目。 */
	struct FRsScriptEnumValueDescriptor
	{
		const ANSICHAR* Name = nullptr;
		int64 Value = 0;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 导出为 UEnum 的 Rust 枚举。 */
	struct FRsScriptEnumDescriptor
	{
		int32 AbiVersion = 0;
		int32 Size = 0;
		const ANSICHAR* Name = nullptr;
		const ANSICHAR* Path = nullptr;
		const FRsScriptEnumValueDescriptor* Values = nullptr;
		int32 ValueCount = 0;
		int32 Pad = 0;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 导出为 UScriptStruct 的 Rust 结构体的单个字段。 */
	struct FRsScriptStructFieldDescriptor
	{
		const ANSICHAR* Name = nullptr;
		uint32 Kind = 0;
		uint32 Flags = 0;
		const ANSICHAR* TypePath = nullptr;
		int32 Offset = 0;
		int32 Pad = 0;
		double DefaultValue = 0.0;
		const ANSICHAR* DefaultString = nullptr;
		const FRsScriptTypeDescriptor* TypeTree = nullptr;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};

	/** 导出为 UScriptStruct 的 Rust 结构体。 */
	struct FRsScriptStructDescriptor
	{
		int32 AbiVersion = 0;
		int32 Size = 0;
		const ANSICHAR* Name = nullptr;
		const ANSICHAR* Path = nullptr;
		int32 StructSize = 0;
		int32 StructAlign = 0;
		const FRsScriptStructFieldDescriptor* Fields = nullptr;
		int32 FieldCount = 0;
		int32 Pad = 0;
		const FRsScriptMetadataEntry* Metadata = nullptr;
		int32 MetadataCount = 0;
	};
}
