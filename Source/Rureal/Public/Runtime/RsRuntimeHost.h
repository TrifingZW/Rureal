#pragma once

#include "CoreMinimal.h"
#include "Interop/RsInterop.h"
#include "Runtime/RsInstanceTable.h"
#include "Runtime/RsReferencePool.h"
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
	const Rureal::Interop::FRsScriptClassDescriptor* Descriptor = nullptr;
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

private:
	FRurealRuntimeHost& Host;
};

/** 已通过 ABI 握手校验的 Rust 库。 */
struct FRsLoadedModule
{
	FString Name;
	FString LibraryPath;
	void* Handle = nullptr;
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
	TArray<FString> Dependencies;
};

/** 加载 Rureal 动态库并管理其生命周期。 */
class RUREAL_API FRurealRuntimeHost
{
public:
	/** 扫描清单、加载库并完成 ABI 握手。失败仅记录日志，不视为致命错误。 */
	void Initialize();

	/** 按加载的逆序调用关闭导出并释放库。 */
	void Shutdown();

	/** 在热重载卸载库之前失效所有函数绑定。 */
	void PrepareForHotReload();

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

	/** 注册一个 Rust 脚本类描述符；待引擎初始化后再编译。 */
	bool RegisterScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor);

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

	/** 已加载且标记为不可卸载的模块名。 */
	TArray<FString> GetNonUnloadableModules() const;

	/** 已加载模块中当前正在进行的脚本调用总数。 */
	int32 GetTotalActiveCalls() const;

	/** 等待直到没有正在进行的脚本调用；超时时记录日志。 */
	bool WaitForScriptSafePoint(double TimeoutSeconds);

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

private:
	friend class FRsScriptInstanceTracker;

	/** 读取目录中的每个清单文件；无法读取或非法的文件会记录日志并跳过。 */
	void ScanManifests(const FString& Directory);

	/** 优先读取显式加载顺序文件，缺失或未完整覆盖清单时按依赖拓扑排序。 */
	TArray<FRsManifestEntry> BuildLoadOrder() const;

	/** 读取 RurealLoadOrder.json；完整覆盖全部清单且依赖顺序有效时返回 true。 */
	bool TryReadLoadOrderFile(const FString& FilePath, TArray<FRsManifestEntry>& OutOrder) const;

	/** 按清单 dependencies 做稳定拓扑排序；缺失依赖或环会被记录并跳过。 */
	TArray<FRsManifestEntry> SortManifestsByDependencies() const;

	/** 校验并加载单个清单；模块不可用时记录日志后返回 false。 */
	bool LoadModule(const FRsManifestEntry& Manifest);

	/** 调用模块的关闭导出（若有）并释放库句柄。 */
	void UnloadModule(FRsLoadedModule& Module);

	/** 构建宿主表；其 UTF-8 缓冲区与当前宿主对象同生命周期。 */
	void BuildHostTable();

	void OnScriptInstanceDeleted(uint64 ObjectId);

	/** 清理已删除的重复类对应的编译注册映射。 */
	void OnObjectDeleted(const UObjectBase* Object);

	/** 删除宿主绑定记录并清空生成的类型注册表。 */
	void ShutdownScriptClasses();

	/** 引擎就绪后编译排队的脚本类。 */
	void ProcessPendingScriptClasses();

	/** 标记引擎就绪并编译排队的脚本类。 */
	void HandlePostEngineInit();

	/** 将一个脚本类描述符编译为 URsClass。 */
	bool CompileScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor);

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
	TMap<uint64, FRsCompiledScriptClass*> ScriptInstances;
	TMap<uint64, TWeakObjectPtr<UObject>> ScriptObjects;
	TUniquePtr<FRsScriptInstanceTracker> ScriptInstanceTracker;
	/** 依赖项尚未注册的脚本类。 */
	TArray<const Rureal::Interop::FRsScriptClassDescriptor*> PendingScriptClasses;
	TArray<TWeakObjectPtr<UClass>> PreviousScriptClasses;
	bool bEngineReady = false;
	FDelegateHandle EngineInitHandle;

	TArray<FRsManifestEntry> Manifests;
	TArray<FRsLoadedModule> LoadedModules;
	TArray<Rureal::Interop::FRsScriptExtension> ScriptExtensions;
};
