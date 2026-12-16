#pragma once

#include "CoreMinimal.h"
#include "Containers/Queue.h"
#include "Interop/RsInterop.h"
#include "Misc/Optional.h"
#include "Runtime/RsInstanceTable.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsReferencePool.h"
#include "Serialization/AsyncLoadingEvents.h"
#include "Types/RsClass.h"
#include "Types/RsEnum.h"
#include "Types/RsFunction.h"
#include "Types/RsInterface.h"
#include "Types/RsScriptStruct.h"

class FRurealRuntimeHost;


/** 单个已编译的脚本类及其持有的函数绑定。 */
struct FRsCompiledScriptClass
{
	URsClass* Class = nullptr;
	/** 注册时固定的直接脚本父声明。整个实例链撤销前不得释放任何一层。 */
	FRsCompiledScriptClass* ParentDeclaration = nullptr;
	// Copying these addresses does not extend the lifetime of the owning DLL.
	Rureal::Interop::FScriptInstanceFn CreateInstance = nullptr;
	Rureal::Interop::FScriptInstanceFn DestroyInstance = nullptr;
	TArray<FRsRustFunctionBinding*> FunctionBindings;
	FString ModuleName;
	FString ModuleVersion;
	uint64 FeatureFlags = 0;
};

/** 将脚本对象删除事件回传给其所属的库。 */
class FRsScriptInstanceTracker : public FUObjectArray::FUObjectDeleteListener
{
public:
	explicit FRsScriptInstanceTracker(FRurealRuntimeHost& InHost)
		: Host(InHost)
	{
	}

	virtual void NotifyUObjectDeleted(const UObjectBase* Object, int32 Index) override;
	virtual void OnUObjectArrayShutdown() override;
	/** 记录已发布或构造中的脚本对象，供删除监听器在序列号清零后识别。 */
	void TrackObject(const UObjectBase* Object, uint64 ObjectId);
	/** 并行清扫只传递带序列号的 id；Rust 值和宿主映射始终在游戏线程销毁。 */
	void DrainDeletions();

private:
	FRurealRuntimeHost& Host;
	Rureal::Interop::FRsTrackedObjectIds TrackedIds;
	TQueue<uint64, EQueueMode::Mpsc> PendingDeletions;
};

/** 已通过 ABI 握手校验的 Rust 库。 */
struct FRsLoadedModule
{
	FString Name;
	FString LibraryPath;
	void* Handle = nullptr;
	uint64 EntryId = 0;
	uint64 TaskToken = 0;
	bool bUnloadable = true;
	Rureal::Interop::FShutdownFn Shutdown = nullptr;
	Rureal::Interop::FSelfTestPanicFn SelfTestPanic = nullptr;
	Rureal::Interop::FSelfTestFn SelfTest = nullptr;
	Rureal::Interop::FActiveCallsFn ActiveCalls = nullptr;
};

/** 一条已解析的 *.RurealLoad.json 清单条目。 */
struct FRsManifestEntry
{
	FString ManifestPath;
	FString Name;
	FString Library;
	int32 Priority = 0;
	bool bUnloadable = true;
	bool bHasIdentity = false;
	TArray<FString> Dependencies;
};

/** 脚本类完成注册后触发；编辑器层用于刷新蓝图动作数据库。 */
DECLARE_MULTICAST_DELEGATE_OneParam(FRsScriptClassRegisteredEvent, UClass*);

/** 加载 Rureal 动态库并管理其生命周期。 */
class RUREAL_API FRurealRuntimeHost
{
public:
	/** 脚本类注册完成（或热重载重建完成）后触发。 */
	FRsScriptClassRegisteredEvent OnScriptClassRegistered;
	/** 扫描清单并加载库；任一清单未能加载时返回 false。 */
	bool Initialize();

	/** 按逆序关闭模块。重载模式拒绝活实例，并保留蓝图引用的类对象。 */
	bool Shutdown(bool bForHotReload = false);

	/** 释放热重载后未重新注册的脚本类。 */
	void FinalizeHotReload();

	/** 卸载并重新加载所有已暂存的库；存在存活脚本实例时拒绝执行。 */
	bool ReloadModules();

	/** 对每个模块调用 panic 自检；返回成功隔离 panic 的模块数量。 */
	int32 RunPanicSelfTest();

	/** 验证脚本强引用能让对象跨越 GC 存活，并在之后正确释放。 */
	void RunGcSelfTest();

	/** 验证用户自定义枚举/结构体状态与结构体函数签名。 */
	void RunScriptTypeSmokeTest();

	/** 验证脚本访问进行中对象被销毁时的引用计数是否正确。 */
	void RunReentrancySelfTest();

	/** 验证 UTF-8 的 FName 与 FString 往返转换（含中日韩字符与表情样本）。 */
	void RunStringSelfTest();

	/** 针对代表性引擎函数验证反射调用通道。 */
	void RunEngineCallSelfTest();

	/** 借用描述符；若排队，调用方须保持描述符及其引用的数据有效，直到队列处理或丢弃它。 */
	bool RegisterScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor);

	/** Game-thread only. False leaves ownership with the caller. True calls non-null Release(Owner)
	 * exactly once: before returning on immediate success, or on queue completion, entry rollback,
	 * or committed shutdown. The caller keeps the descriptor graph valid until release.
	 * Release must return normally and must not drive the runtime lifecycle. Initialize, Shutdown,
	 * and ReloadModules refuse reentry; registration is closed during rollback/shutdown.
	 * Only descriptor data is covered. Compiled callback addresses and DLL lifetime are unchanged.
	 */
	bool RegisterScriptClassV2(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor, void* Owner, void (*Release)(void*));

	/** 注册一个 Rust 枚举描述符。 */
	bool RegisterScriptEnum(const Rureal::Interop::FRsScriptEnumDescriptor* Descriptor);

	/** 注册一个 Rust 结构体描述符。 */
	bool RegisterScriptStruct(const Rureal::Interop::FRsScriptStructDescriptor* Descriptor);

	/** 注册一个 Rust 接口描述符。 */
	bool RegisterScriptInterface(const Rureal::Interop::FRsScriptInterfaceDescriptor* Descriptor);

	/** 注册一个 Rust 多播委托签名描述符。 */
	bool RegisterScriptDelegate(const Rureal::Interop::FRsScriptDelegateDescriptor* Descriptor);

	/** 将类的委托属性绑定到匹配的 Rust 函数。 */
	bool RegisterScriptDelegateImpl(const ANSICHAR* ClassName, const ANSICHAR* PropertyName);

	/** 注册按作用域/所有者键控的通用描述符扩展。 */
	bool RegisterScriptExtensions(const Rureal::Interop::FRsScriptExtension* Extensions, int32 Count);

	/** 按短名查找已注册的脚本枚举、结构体或接口。 */
	UEnum* FindScriptEnum(const FName& EnumName) const;
	UScriptStruct* FindScriptStruct(const FName& StructName) const;
	UClass* FindScriptInterface(const FName& InterfaceName) const;
	UFunction* FindScriptDelegate(const FName& DelegateName) const;

	/** 记录生成的接口属性所使用的接口类。 */
	void RememberInterfaceProperty(class FInterfaceProperty* Property, UClass* InterfaceClass);

	/** 解析生成的接口属性所使用的接口类。 */
	UClass* FindInterfacePropertyClass(const class FInterfaceProperty* Property) const;

	/** 由受管类构造函数调用，用于创建对应的 Rust 部分。 */
	void OnScriptInstanceCreated(UObject* Object);

	/** 按函数实际声明（含 PIE 副本）核对接收者和已提交的状态链，不按函数短名重选派生实现。 */
	bool CanDispatchScriptFunction(const URsFunction* Function, const UObject* Receiver) const;

	/** 对象必须已提交、具有成对的 Rust 生命周期回调，且仍匹配构造时的声明链。 */
	bool HasScriptInstanceState(const UObject* Receiver) const;

	/** 构造后及进入脚本前按实际 UE 声明层恢复委托，避免用规范类的属性偏移访问副本。 */
	void BindDeclaredScriptDelegates(UObject* Object);

	/** 将复制出的脚本类关联到其源类的受管注册信息。 */
	void MapDuplicatedScriptClass(URsClass* DuplicateClass, URsClass* SourceClass);

	/** 重新应用由脚本类描述符创建的委托绑定。 */
	void BindDelegatesForObject(UObject* Object, UClass* ScriptClass);

	/** 引擎构造重置属性后重新应用委托绑定。 */
	void EnsureScriptDelegates(UObject* Object);

	/** 按短名查找已编译的脚本类。 */
	URsClass* FindScriptClass(const FName& ClassName) const;

	/** 将脚本对象 id 解析为存活的 UObject，不存在时返回空。 */
	UObject* FindScriptObject(uint64 ObjectId) const;

	/** 解析任意存活的 UObject id，包括普通引擎对象。 */
	UObject* ResolveObjectId(uint64 ObjectId) const;

	/** 生成、驱动、调用并销毁测试脚本 Actor，随后退出。 */
	void RunScriptActorSmokeTest();

	/** 将运行时状态打印到 Rureal 日志通道。 */
	void LogStatus() const;

	/** 以 Log 级别列出全部已注册脚本类及其函数、属性。 */
	void DumpScriptTypes() const;

	/** 以 Log 级别列出清单、依赖、已加载模块与任务计数。 */
	void DumpModules() const;

	/** 桥接到垃圾回收器的引用池。 */
	FRsReferencePool& GetReferencePool()
	{
		return ReferencePool;
	}

	/** 桥接到垃圾回收器的引用池。 */
	const FRsReferencePool& GetReferencePool() const
	{
		return ReferencePool;
	}

	/** 存放库所拥有脚本存储的旁表。 */
	FRsInstanceTable& GetInstanceTable()
	{
		return InstanceTable;
	}

	// The Rust binding has no owner argument. Registration is scoped to
	// synchronous entry; unregistration also works in that entry's shutdown hook.
	void RegisterInstanceDeletionCallback(FRsInstanceTable::FOnObjectDeletedFn Callback);
	void UnregisterInstanceDeletionCallback(FRsInstanceTable::FOnObjectDeletedFn Callback);

	// Engine-managed callbacks cannot be staged by the entry transaction.
	uint64 GetCallbackEntryId() const
	{
		return IsInGameThread() ? ActiveListenerEntryId : 0;
	}

	bool CanScheduleScriptCallbacks() const
	{
		return IsInGameThread() && ScriptInstanceTracker.IsValid() && !bRollingBackEntry;
	}

	/** 已加载 Rust 库的数量。 */
	int32 GetNumLoadedModules() const
	{
		return LoadedModules.Num();
	}

	/** 存活脚本实例的数量。 */
	int32 GetNumScriptInstances() const
	{
		return ScriptInstances.Num();
	}

	/** 存活脚本实例数量，不含类默认对象与原型对象。 */
	int32 GetNumLiveScriptInstances() const;

	/** 返回存活脚本实例名称及其类名，最多 MaxCount 项并附省略标记。 */
	TArray<FString> GetLiveScriptInstanceNames(int32 MaxCount = 8) const;

	/** 已加载且标记为不可卸载的模块名。 */
	TArray<FString> GetNonUnloadableModules() const;

	/** 已加载模块中当前正在进行的脚本调用总数。 */
	int32 GetTotalActiveCalls() const;


	/** 某个脚本函数的调用次数；无法解析时返回零。 */
	int32 GetFunctionInvokeCount(const FName& ClassName, const FName& FunctionName) const;

	/** 按加载顺序排列的已加载 Rust 库。 */
	const TArray<FRsLoadedModule>& GetLoadedModules() const
	{
		return LoadedModules;
	}

	/** 用于扫描 Rust 清单与库的目录。 */
	const FString& GetRuntimeRootDir() const
	{
		return RuntimeRootDir;
	}

	/** 最近一次初始化时发现的清单。 */
	const TArray<FRsManifestEntry>& GetManifests() const
	{
		return Manifests;
	}

	/** 对每个模块执行一次自检操作；返回非零结果的数量。 */
	int32 RunSelfTestOnAllModules(uint32 Op, uint64 Arg);

#if WITH_DEV_AUTOMATION_TESTS
	/** 仅供隔离夹具在构造回调内模拟嵌套实例删除。 */
	void NotifyScriptInstanceDeletedForTesting(uint64 ObjectId)
	{
		OnScriptInstanceDeleted(ObjectId);
	}
#endif

private:
	friend class FRsScriptInstanceTracker;
	friend class URsFunction;

	/** 读取目录中的每个清单文件；无法读取或非法的文件会记录日志并跳过。 */
	bool ScanManifests(const FString& Directory);

	/** 优先读取显式加载顺序文件，缺失或未完整覆盖清单时按依赖拓扑排序。 */
	TArray<FRsManifestEntry> BuildLoadOrder() const;

	/** 读取 RurealLoadOrder.json；完整覆盖全部清单且依赖顺序有效时返回 true。 */
	bool TryReadLoadOrderFile(const FString& FilePath, TArray<FRsManifestEntry>& OutOrder) const;

	/** 按清单 dependencies 做稳定拓扑排序；缺失依赖或环会被记录并跳过。 */
	TArray<FRsManifestEntry> SortManifestsByDependencies() const;

	/** 校验清单声明的每个依赖都已实际加载；失败时返回首个缺失项。 */
	static bool AreDependenciesLoaded(
		const FRsManifestEntry& Manifest,
		const TSet<FString>& LoadedNames,
		FString& OutMissing);

	/** 校验并加载单个清单；模块不可用时记录日志后返回 false。 */
	bool LoadModule(const FRsManifestEntry& Manifest);

	// Synchronous game-thread entry scope. Not an ownership record for arbitrary Rust calls.
	struct FEntryReflection
	{
		struct FType
		{
			FName Name;
			UField* Field;
			bool bReused;
		};
		TArray<FType> Types;
		TArray<TPair<UField*, ENotifyRegistrationType>> LoaderNotifications;
		TArray<URsClass*> ScriptClassPublications;
		TMap<FName, TArray<FName>> DelegateImpls;
		TMap<FInterfaceProperty*, TWeakObjectPtr<UClass>> PreviousInterfaceProperties;
	};
	int32 RunModuleEntry(TFunctionRef<int32()> Entry, Rureal::Interop::FShutdownFn Shutdown, uint64* OutEntryId = nullptr, uint64 TaskToken = 0);
	void PublishEntryReflection(FEntryReflection& Reflection);
	void RollbackEntryReflection(const FEntryReflection& Reflection);
	void NotifyAncillaryTypeRegistered(UField* Field, ENotifyRegistrationType Type);
	bool CanRegisterAncillaryTypes() const;
	FEntryReflection* EntryReflection = nullptr;
	// Shared registration gate for failed-entry rollback and runtime shutdown.
	bool bRollingBackEntry = false;
	uint64 LastEntryId = 0;
	uint64 ActiveListenerEntryId = 0;
	void RefreshScriptDelegateBindings(const FName& ClassName);

#if WITH_DEV_AUTOMATION_TESTS
	friend class FRsFailedEntryListenersTest;
	friend class FRsFailedEntryTasksTest;
	friend class FRsFailedEntryReflectionTest;
	friend class FRsScriptExtensionOwnershipTest;
	friend class FRsFailedEntryScriptClassTest;
	friend class FRsEntryClassNotificationTest;
	friend class FRsScriptEnumDefaultsTest;
	friend class FRsShutdownRegistrationTest;
	friend class FRsOwnedScriptClassDescriptorTest;
	friend class FRsRequiredTypedBindFixtureTest;
	friend class FRsManifestDependencyTest;
	friend class FRsDuplicateModuleLoadTest;
	friend class FRsGeneratedNativeEventOverrideTest;
	friend class FRsScriptInheritanceLifecycleTest;
	friend class FRsScriptClassParentDispatchTest;
	friend class FRsScriptInheritanceGeneratedParentTest;
#endif

	/** 调用模块的关闭导出（若有）并释放库句柄。 */
	void UnloadModule(FRsLoadedModule& Module);

	/** 构建宿主表；其 UTF-8 缓冲区与当前宿主对象同生命周期。 */
	void BuildHostTable();

	void OnScriptInstanceDeleted(uint64 ObjectId);

	/** 验证实例上的真实声明顺序，任何一层缺失、别名不匹配或正在重建均拒绝。 */
	FRsCompiledScriptClass* ResolveScriptDeclarationChain(UClass* Class) const;
	void DestroyScriptDeclarations(uint64 ObjectId, FRsCompiledScriptClass* Leaf);

	/** 撤销本次入口新增的类注册，包括共享绑定的副本。 */
	void RollbackModuleScriptClasses(const TSet<FRsCompiledScriptClass*>& PreviousRegistrations);

	void ShutdownScriptClasses();

	// Explicit ownership: transfer records out of their source array before invoking Release.
	// Array relocation/removal and host destruction do not call into Rust.
	struct FPendingScriptClass
	{
		const Rureal::Interop::FRsScriptClassDescriptor* Descriptor = nullptr;
		void* Owner = nullptr;
		void (*Release)(void*) = nullptr;

		bool operator==(const Rureal::Interop::FRsScriptClassDescriptor* Other) const { return Descriptor == Other; }
		void ReleaseDescriptor();
	};
	bool RegisterScriptClassInternal(FPendingScriptClass Registration);
	TArray<FPendingScriptClass> DetachPendingScriptClasses(int32 FirstIndex);
	static void ReleasePendingScriptClasses(TArray<FPendingScriptClass> Pending);
	void DiscardPendingScriptClassesForShutdown();

	/** 编译已排队的脚本类，无法完成时返回 false。 */
	bool ProcessPendingScriptClasses();

	/** 标记引擎就绪并编译排队的脚本类。 */
	void HandlePostEngineInit();

	/** 引擎循环完成后的后备入口；覆盖 PostEngineInit 早于模块加载的情况。 */
	void HandleEngineLoopInitComplete();

	/** 追加启动生命周期诊断；Shipping 默认不写日志时仍可定位阶段。 */
	void AppendRuntimeStatus(const FString& Text) const;

	/** 将一个脚本类描述符编译为 URsClass。 */
	bool CompileScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor);
	void PublishScriptClass(URsClass* Class);

	Rureal::Interop::FRsHostTable HostTable;

	FString RuntimeRootDir;
	FString EngineVersionSource;
	FString ProjectDirSource;
	TUniquePtr<FTCHARToUTF8> EngineVersionUtf8;
	TUniquePtr<FTCHARToUTF8> ProjectDirUtf8;

	FRsReferencePool ReferencePool;
	FRsInstanceTable InstanceTable;

	TMap<FName, URsClass*> ScriptClasses;
	TMap<FName, UEnum*> ScriptEnums;
	TMap<FName, UScriptStruct*> ScriptStructs;
	TMap<FName, UClass*> ScriptInterfaces;
	TMap<FName, UFunction*> ScriptDelegates;
	TMap<FName, TArray<FName>> DelegateImpls;
	TMap<FInterfaceProperty*, TWeakObjectPtr<UClass>> InterfaceProperties;
	TMap<UClass*, FRsCompiledScriptClass*> CompiledClasses;
	/** 副本不持有注册；删除时按完整对象 id 清除，避免在 GC 工作线程访问类表。 */
	TMap<uint64, UClass*> DuplicatedScriptClasses;
	/** 每个对象只计数一次；叶声明经 ParentDeclaration 持有完整的销毁顺序。 */
	TMap<uint64, FRsCompiledScriptClass*> ScriptInstances;
	/** 正在构造为 true，已取消或正在销毁为 false；禁止同一对象重入发布。 */
	TMap<uint64, bool> ChangingScriptInstances;
	TMap<uint64, TWeakObjectPtr<UObject>> ScriptObjects;
	TUniquePtr<FRsScriptInstanceTracker> ScriptInstanceTracker;
	FDelegateHandle ScriptDeletionHandle;
	FDelegateHandle InstanceTableDeletionHandle;
	FDelegateHandle ReferencePoolDeletionHandle;
	/** 依赖项尚未注册的脚本类。 */
	TArray<FPendingScriptClass> PendingScriptClasses;
	TArray<TWeakObjectPtr<UClass>> PreviousScriptClasses;
	bool bLifecycleTransition = false;
	bool bEngineReady = false;
	FDelegateHandle EngineInitHandle;
	FDelegateHandle EngineLoopInitCompleteHandle;

	TArray<FRsManifestEntry> Manifests;
	TArray<FRsLoadedModule> LoadedModules;
	// Entry ran, but the host cannot prove that every callback was withdrawn.
	TArray<FRsLoadedModule> FailedModules;
	struct FRegisteredScriptExtension
	{
		struct FModuleInfo
		{
			FString Name;
			TOptional<FString> Version;

			const TCHAR* GetVersionForDiagnostics() const
			{
				return Version.IsSet() ? *Version.GetValue() : TEXT("<unknown>");
			}
		};

		uint32 Scope = 0;
		uint32 Kind = 0;
		int32 DataSize = 0;
		FString OwnerPath;
		TOptional<FModuleInfo> ModuleInfo;
	};
	TArray<FRegisteredScriptExtension> ScriptExtensions;
};
