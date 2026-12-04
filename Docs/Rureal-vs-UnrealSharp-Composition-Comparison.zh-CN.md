# Rureal 与 UnrealSharp 整体组成对比

> 分析对象：`Rureal` 当前仓库快照 `a438769`  
> 对比基线：`UnrealSharp` 组件分析文档，源码快照 `a7bdb8d1`  
> 文档目的：回答“整体组成 Rureal 和 UnrealSharp 是否有所不同”，并在组件粒度给出完整映射、结构性差异、边界情况与证据索引。  
> 分析口径：UnrealSharp 侧数据来自现有 `UnrealSharp-Component-Analysis.zh-CN.md`；Rureal 侧按当前仓库的 `.uplugin`、`Source/`、`Rust/`、`Build/`、`Templates/` 及关键 C++/Rust 实现逐项核对。  
> 交叉核对：2026-12-05 完成多轮交叉审查并修订；本文只讨论组成与实现结构，不评价工程质量或性能优劣。  
> 路径约定：下文路径除特别说明外，均相对 `Rureal` 仓库根目录。

---

## 零、结论先行

**是，Rureal 与 UnrealSharp 的整体组成有实质性不同。**

但这种不同不是“能力模型不同”，而是**同一套能力蓝图换了一套运行时与工具链来实现**：

- **相同的是能力分层与领域模型**：都以 UE 反射为总线，都支持脚本类派生引擎类、Blueprint 再派生脚本类，都覆盖结构体/枚举/接口/委托、默认组件、复制/RPC、异步、编辑器集成和热重载。
- **不同的是实现组成**：UnrealSharp 是 **C++ 宿主 + .NET/CLR 托管运行时 + C#/Roslyn/UHT 工具链**；Rureal 是 **C++ 宿主 + Rust cdylib 原生运行时 + Cargo/UHT JSON/Rust 宏工具链**。

用一句话概括：

> **Rureal 保留了 UnrealSharp 的“能力骨架”，但把托管运行时层整体替换为 Rust 原生运行时，并因此重写了互操作、代码生成、构建、加载和热重载五条链路。**

因此更准确的说法是：**Rureal 与 UnrealSharp 是“同构的能力分层、异构的实现组成”。**

---

## 一、规模与分层总览

### 1. 规模对比

| 维度 | UnrealSharp（按分析文档） | Rureal（按当前仓库） |
|---|---|---|
| Git 跟踪文件 | 861 个 | 约 260 个 |
| UE 原生模块 | 8 个 | 5 个 |
| 托管运行时项目 | 15 个库项目 + 2 个构建/工具项目 | **0 个**（无 .NET 游戏运行时；另有 2 个 C# 构建工具项目） |
| Rust 工作区 | 无 | 6 个 crate + `xtask` |
| 用户脚本载体 | C# 程序集（.NET 10） | Rust cdylib |
| 引擎 API 生成 | UHT 插件 → C# partial 类 | UHT 导出器 → JSON → Rust 代码生成 |
| 用户类型生成 | Roslyn Source Generator | Rust 过程宏 + 链接段描述符 |
| 互操作总线 | hostfxr、GCHandle、9 个托管回调 + 2 个插件回调、Binds | 直接加载 dylib、C ABI HostTable、描述符内函数指针、对象 ID/引用池 |
| 构建 | MSBuild/dotnet/UAT/`.sln` | Cargo/`xtask`/UAT/UBT PostBuildSteps |
| 加载单元 | 程序集 + ALC + `*.LoadOrder.json` | 动态库 + `*.RurealLoad.json` |
| 热重载 | Roslyn EnC + 程序集重载 | Cargo 重建 + dylib 整体重载，无 EnC |
| 编辑器 | 原生编辑器模块 + 托管 `UnrealSharp.Editor` | 仅原生 `RurealEditor` |
| RuntimeGlue | 有 | **无对应组件** |

### 2. 分层总览

| 层 | UnrealSharp | Rureal |
|---|---|---|
| 宿主/原生层 | 8 个 UE 模块：Utilities、Binds、Core、Editor、Compiler、Async、AsyncBlueprint、RuntimeGlue | 5 个 UE 模块：Rureal、RurealBinds、RurealUtilities、RurealEditor、RurealAsyncBlueprint；另有 `RurealGlue` UHT 导出器项目 |
| 运行时层 | .NET 10 CLR、15 个托管库、程序集/ALC、GCHandle、Marshaller | 无 CLR；`rureal-core` 静态链接进每个脚本 cdylib；对象 ID、引用池、实例旁表、panic 边界 |
| 类型/反射层 | 运行时 JSON 注册、`FCSManagedTypeDefinition`、类型编译器、属性/函数工厂 | 编译期静态 C 描述符、宿主注册函数、`URs*` UE 类型包装、属性/函数创建辅助函数 |
| 代码生成层 | UHT 插件生成 C# API；Roslyn 生成用户类型 partial 与注册 JSON；Analyzer/CodeFixer/RuntimeGlue | UHT 插件生成反射 JSON；`rureal-codegen` 生成 Rust；过程宏生成用户类型描述符；`xtask check` 做静态检查 |
| 构建/加载层 | MSBuild/dotnet/UAT、`.sln`、LoadOrder 优先级 100/0、自包含或共享 .NET | Cargo/`xtask`、UBT PostBuildSteps、`.RurealLoad.json`、dylib 直接加载；脚本运行时无 .NET 依赖，但 UBT/UAT 工具链仍用 .NET |
| 编辑器层 | 原生 `UnrealSharpEditor` + 托管 `UnrealSharp.Editor`（Roslyn/MSBuildWorkspace/EnC） | 原生 `RurealEditor`（含蓝图编译器、热重载、向导、诊断），无托管编辑器 |

### 3. Rureal 的实际组成清单

- `Rureal.uplugin`：5 个 UE 模块。
- `Source/Rureal`：核心运行时、脚本类型、异步动作、扩展、`Bind_*` 的大部分实现。
- `Source/RurealBinds`：扁平 C API 注册表。
- `Source/RurealUtilities`：路径约定与 Rust 工具链探测。
- `Source/RurealEditor`：编辑器集成、蓝图编译器、热重载、诊断。
- `Source/RurealAsyncBlueprint`：K2 异步节点。
- `Source/RurealGlue`：C# 写的 UHT 反射 JSON 导出器，不是 UE 运行时模块。
- `Build/Scripts`：C# 写的 UAT 构建命令，是 `cargo xtask` 的薄包装。
- `Rust/crates`：`rureal`、`rureal-sys`、`rureal-core`、`rureal-macros`、`rureal-codegen`、`rureal-engine`。
- `Rust/xtask`：`stage`、`watch`、`generate`、`new`、`check`。
- `Templates/Blank`、`Templates/RustOnly`：C++/Rust 联合插件与 RustOnly 插件模板。

---

## 二、组件级映射（对照 UnrealSharp 的 33 个组件）

### 1. 构建与代码生成层

| UnrealSharp 组件 | Rureal 对应物 | 判断 |
|---|---|---|
| 插件描述与 8 模块图 | `Rureal.uplugin` 的 5 模块 + `RurealGlue` UHT 项目 | 模块数减少；Compiler/Async 被折叠；无 RuntimeGlue |
| MSBuild 共享契约 | `Rust/Cargo.toml`、`Cargo.lock`、`rustfmt.toml`、`.cargo/config.toml` | 托管构建契约消失，改为 Cargo 工作区；仅构建工具保留 csproj |
| UAT 自动化脚本 | `Build/Scripts` 的 `BuildRust`、`StageRureal`、`EmitLoadOrder`、`GenerateRustProject`、`RustProcess` | 更薄，核心是转调 `cargo xtask`，没有 `BuildSolution`/`PackageProject` 等完整流水线 |
| 工程/解决方案脚手架 | `xtask new` + `Templates/Blank`、`Templates/RustOnly` + 编辑器向导 | 不生成 `.sln`/`.csproj`；生成 `.uproject`、`Build.cs`、`Cargo.toml` |
| 配置与类型翻译清单 | `RurealGlue/Exporter/TypeMapping.cs` 硬编码 + `rureal-codegen` 校验；编辑器设置只覆盖热重载/导航 | **没有** UnrealSharp 的 `Default.UnrealSharpTypes.json` 式可配置类型清单 |
| UHT 引擎绑定生成器 | `RurealGlue` 导出 `*.rureal.json`；`rureal-codegen` 生成 Rust | 输出从 C# 改为 JSON→Rust；覆盖类/函数/白名单结构体，未生成属性访问器/引擎枚举/接口/委托 |
| 属性翻译器与命名映射 | `TypeMapping.cs` + `render.rs` + `rust_ident` | 没有完整的 PropertyTranslator 体系；命名清洗也更轻 |
| 用户类型 Roslyn 生成器 | `rureal-macros` 的 `#[uclass]`/`#[ufunction]`/`#[uapi]` 等 + 链接段 shard | C# attributes/Roslyn → Rust attributes/过程宏 |
| 分析器/CodeFixer/扩展生成器 | `xtask check` 静态检查 + 宏编译期错误 | 没有 Roslyn Analyzer/CodeFixer；检查范围更窄 |
| 运行时 Glue 生成器 | **无** | 缺少 GameplayTags/AssetIds/StringTables/TraceChannel 常量生成 |

### 2. 运行时与互操作层

| UnrealSharp 组件 | Rureal 对应物 | 判断 |
|---|---|---|
| Binds ABI/注册表 | `RurealBinds` + `rureal-core/src/binding/binds.rs` | 仍是“名字 + 参数大小”注册表，但规模更小；ABI 版本显式握手 |
| 托管 Core | `rureal-core` | 容器、引用、字符串、异步、静态变量、反射调用集中在一个 crate |
| 托管插件加载 | `FRurealRuntimeHost` + 每模块 `entry/shutdown` | 程序集/ALC → 动态库/模块 |
| 托管 API 库 | `rureal-engine` 生成绑定 + `rureal` 门面 + 手写 math/input/transform 等 | 没有独立 API DLL，作为 Cargo 依赖静态链接 |
| 日志与静态变量 | `rureal-core` 的日志与 `GameStaticVar`/`WorldStaticVar` | 折叠进 core；没有独立可选程序集 |
| 托管编辑器 | **无** | 编辑器能力全部在 C++ `RurealEditor` |
| .NET Host | **无** | 改为 `FPlatformProcess::GetDllHandle` + C ABI HostTable |
| CSManager | `FRurealRuntimeHost` + `FRsReferencePool` + `FRsInstanceTable` | 用对象 ID、强引用计数和实例旁表管理生命周期 |
| CSManagedAssembly | `FRsLoadedModule` + 每模块 shard 注册 | 没有程序集级类型注册表；注册直接进入宿主全局表 |
| ReflectionData/JSON | `RsInterop.h` / `rureal-sys` 的 C 描述符 | **运行时不再解析反射 JSON**；只解析加载清单 JSON，反射 JSON 只存在于构建期 |
| ManagedTypeDefinition/编译队列 | `PendingScriptClasses` + 结构体依赖重试 | 有延迟注册/依赖重试；没有类型元数据级脏标记传播图，Blueprint 重编译另有 `ERsClassDirtyFlags` |
| 类型编译器与 UE 类型包装 | `URsClass`、`URsEnum`、`URsScriptStruct`、`URsInterface`、`URsFunction` + 注册函数 | 没有 Compiler 类层次，逻辑集中在 `RsScriptClasses.cpp` / `RsScriptDescriptors.cpp` |
| 属性/函数工厂与调用 thunk | `CreateScriptProperty*` + `URsFunction::InvokeRust` | 没有 Factory/GeneratorManager 体系 |
| 默认组件/SCS | 描述符 `Components` + SCS 构建 + `ComponentOverrides` | 功能对应，实现位置和粒度不同 |
| 原生 Binds | 约 11 个 `Bind_*.cpp` | 比 UnrealSharp 的 55 个文件小得多；更多依赖反射调用 |
| 扩展桥 | `Extensions` + `rureal-core/src/binding/extensions.rs` | 有 CheatManager/DataAsset/Replication/Subsystems/GameplayTag 等，但无 RuntimeGlue |
| 编辑器模块 | `RurealEditor` | 资产动作、源码导航、菜单、向导、设置、诊断都在一个模块 |
| 热重载子系统 | `RsHotReloadSubsystem` + `RsHotReload.cpp` | Cargo 重建 + dylib 重载；无 EnC |
| 蓝图编译器 | `RurealEditor/Private/Compiler` | 折叠进 Editor 模块，没有独立 `RurealCompiler` 模块 |
| 异步模型 | `RurealAsyncActions` + `RurealAsyncBlueprint` + core 的 executor/async_task | 没有 C# async 源生成器；用 Rust Future + 游戏线程执行器 |
| 共享原生工具 | `RurealUtilities` | 只有路径和 Rust 工具链探测，范围明显更窄 |

### 3. 测试与遗留

| UnrealSharp 组件 | Rureal 对应物 | 判断 |
|---|---|---|
| 测试 | Rust `#[cfg(test)]` + UE Automation/Smoke/Benchmark | 没有 C# 生成器夹具/xUnit；验证方式不同 |
| 遗留/风险 | 见下文“边界与薄弱点” | Rureal 也有自己的遗留点，不是零负担 |

---

## 三、结构性差异

### 1. 运行时底座：共享 CLR vs 每模块静态链接的 Rust 核心

UnrealSharp 的脚本运行在一个共享的 .NET 运行时里：

- `hostfxr` 启动 CLR；
- 所有程序集共享 `UnrealSharp.Core`；
- 用 `GCHandle` 建立原生对象与托管对象的双向映射；
- 用 `AssemblyLoadContext` 加载/卸载程序集。

Rureal 没有 CLR，也没有一个“宿主侧共享 Rust 运行时”：

- 每个脚本 crate 编译成 **cdylib**；
- `rureal-core` 作为 rlib **静态链接进每个脚本动态库**；
- 每个模块有自己的 `rureal-core` 静态状态（注册表、活动调用计数、静态变量、实例注册表等）；
- 宿主 C++ 通过 `FPlatformProcess::GetDllHandle` 加载，逐个调用 `rureal_entry` / `rureal_shutdown`；
- 宿主用 `rureal_active_calls` 聚合各模块的在途调用数。

这意味着 Rureal 的“运行时核心”不是一个独立层，而是**每个模块自带的运行时库**。它带来模块隔离和脚本运行时部署上不依赖 .NET 的好处，也带来“静态变量按模块隔离”“宿主必须在卸载任何模块前统一清理计时器/延迟回调/异步载荷，并逐模块调用 shutdown”等不同语义。部署形态也随之不同：UnrealSharp 的托管 DLL 是平台无关 IL，Rureal 的 cdylib 必须按平台/架构分别编译；`Rureal.Build.cs` 把 `Binaries/Rust/<Platform>/*` 作为 `RuntimeDependencies` 纳入打包。

### 2. 跨层总线：JSON + GCHandle + 全局回调 vs C 描述符 + 对象 ID + 模块函数指针

UnrealSharp 的跨层总线是：

- 托管 → 原生：`RegisterManagedType` 传 JSON 字符串；
- 原生 → 托管：`FCSManagedCallbacks` 的 9 个函数指针 + `FCSManagedPluginCallbacks` 的 2 个函数指针；
- 对象身份：`UObject*` / `UniqueID` ↔ `GCHandle`；
- Binds：`BinderName + FunctionName + 参数总大小`。

Rureal 的跨层总线是：

- 宿主 → Rust：`FRsHostTable`（ABI v2）只带 `Log`、`ReportError`、`GetBoundFunction` 三个回调；
- Rust → 宿主：脚本类/函数/类型描述符里**直接嵌入函数指针**（`Invoke`、`Validate`、`CreateInstance`、`DestroyInstance`、`GetCustomReplicationState`）；
- 对象身份：`uint64 ObjectId`，宿主用 `FRsReferencePool` 维护强引用，用 `FRsInstanceTable` 维护 Rust 存储旁表；
- Binds：仍是名字 + 参数大小，但规模更小；
- 注册：**编译期生成的静态 C 描述符**，不是运行时 JSON。

关键差异是：**Rureal 没有“运行时反射 JSON”这一层**。反射 JSON 只用于构建期把 UHT 反射信息交给 `rureal-codegen`；运行时注册的是 Rust 宏生成的静态描述符，运行时解析的 JSON 主要是模块加载清单 `.RurealLoad.json`。也正因为如此，Rureal 没有 UnrealSharp 那套 `FCSManagedTypeDefinition` 的 JSON 比较、类型元数据脏标记传播、延迟编译图，只有较简单的“类等待引擎初始化”和“结构体依赖重试”。

### 3. 代码生成：UHT→C# + Roslyn vs UHT→JSON + Rust codegen + 宏

UnrealSharp 的生成链是：

1. UHT 插件 `UnrealSharpManagedGlue` 生成 C# partial 类、属性、函数包装、Marshaller；
2. Roslyn `GlueGenerator` 把用户 `[UClass]` 等生成 partial 成员和注册 JSON；
3. Analyzer/CodeFixer/SourceGenerator 做约束检查和便捷 API；
4. RuntimeGlue 生成资产/标签常量。

Rureal 的生成链是：

1. UHT 插件 `RurealGlue` 遍历 UHT 会话，写出 `Intermediate/Rureal/Reflection/<Module>.rureal.json`；
2. `rureal-codegen` 读取 JSON，生成 Rust 代码；
3. `rureal-engine/build.rs` 把生成结果写进 `OUT_DIR/generated.rs`，随 crate 编译；
4. 用户类型由 `rureal-macros` 的过程宏在编译期生成描述符静态量和调用跳板；
5. `xtask check` 做少量静态检查，承担一部分 Analyzer/CodeFixer 的检查职责。

这里还有一个覆盖差异：UnrealSharp 的属性翻译器覆盖面很广；Rureal 的 UHT 导出器**只导出类、函数和经过白名单验证的定长结构体**，不把引擎枚举、引擎接口、引擎委托作为独立类型导出，也没有引擎属性访问器；函数签名里的枚举/接口仍以 kind + type_path 传递，但没有对应的强类型生成。README 的“Limitations”也明确说明了这一点。

### 4. 构建、部署与加载：MSBuild/dotnet vs Cargo/xtask

UnrealSharp：

- 用 `.csproj`、`.sln`、MSBuild、`dotnet build/publish`；
- UAT 负责生成解决方案、构建 Glue/用户程序集、写 `*.LoadOrder.json`；
- 加载优先级是 GlueCode=100、UserCode=0，高者先加载；
- 运行时依赖 .NET 运行时（自包含或共享框架）。

Rureal：

- 用 Cargo 工作区、`cargo xtask stage`；
- `Rureal.uplugin` 的 `PostBuildSteps` 仅在项目存在 `Rust/Cargo.toml` 时、于 Unreal 构建后自动执行 `cargo xtask stage --versioned --target-type ... --configuration ...`；
- `xtask stage` 构建脚本 crate，把 dylib 和 `<Package>.RurealLoad.json` 投放到 `Binaries/Rust/<Platform>/`；
- 运行时扫描每个 `*.RurealLoad.json`，按 `priority` 升序、再按名字排序加载；
- `RurealLoadOrder.json` 虽然由 UAT 的 `EmitLoadOrder` 生成，但当前 C++ 宿主并不读取它，实际读取的是逐个模块清单；
- 运行时不需要 Rust 工具链，只需要已编译好的动态库；Cargo 只在重建/热重载时需要；
- `StageOptions` 在 `Shipping`/`Test` 时使用 release profile，在 Editor target 或 `--editor` 时设置 `RUREAL_WITH_EDITOR=1`；这对应 UnrealSharp 通过 `UETargetType/UEBuildConfig` 注入宏、并用 EditorOnly 项目隔离编辑器代码的做法。

另外，Rureal 的 `rureal-engine/build.rs` 要求 `Intermediate/Rureal/Reflection/*.rureal.json` 已存在，否则会明确 panic 并提示先构建 Unreal 目标。这形成了“UBT/UHT 先产出反射 JSON，Cargo 再生成绑定”的构建顺序。

### 5. 模块与编辑器划分：8 模块 vs 5 模块

UnrealSharp 的 8 个模块把职责拆得很细：

- `Utilities`、`Binds`、`Core`、`Editor`、`Compiler`、`Async`、`AsyncBlueprint`、`RuntimeGlue`。

Rureal 只有 5 个：

- `Rureal`：核心运行时、脚本类型、异步动作、扩展、`Bind_*` 的大部分实现；
- `RurealBinds`：扁平 C API 注册表；
- `RurealUtilities`：路径与工具链探测；
- `RurealEditor`：编辑器集成 + 蓝图编译器 + 热重载 + 诊断；
- `RurealAsyncBlueprint`：K2 异步节点。

加载阶段也不同：Rureal 的 `Rureal`、`RurealBinds`、`RurealUtilities` 都是 Runtime/Default，`RurealEditor` 是 Editor/Default，`RurealAsyncBlueprint` 是 UncookedOnly/PostDefault；UnrealSharp 的 `Core` 与 `Editor` 是 PostDefault，`Compiler` 与 `RuntimeGlue` 是 Editor/Default，`Async` 是 Runtime/Default，`AsyncBlueprint` 是 UncookedOnly/PostDefault。Rureal 在编辑器启动时会把脚本类先排队，等 `PostEngineInit` 后再编译。

具体折叠关系：

- UnrealSharp 的 `UnrealSharpCompiler` → Rureal 的 `RurealEditor/Private/Compiler`；
- UnrealSharp 的 `UnrealSharpAsync` → Rureal 的 `Rureal` 模块内异步基类 + `rureal-core` 异步运行时；
- UnrealSharp 的 `UnrealSharpRuntimeGlue` → **无**；
- UnrealSharp 的托管 `UnrealSharp.Editor` → **无**，Rureal 没有托管编辑器程序集，编辑器运行时全部是 C++；UHT/UAT 工具仍有 C#。
- UnrealSharp 的 EditorOnly 项目/程序集 → Rureal 没有独立的编辑器脚本程序集，只提供 `RUREAL_WITH_EDITOR` 环境变量与 `--editor` 构建开关，作为编辑器专属代码的构建分支。

`Source/RurealGlue` 名字看起来像 RuntimeGlue，但它是 **UHT 反射导出器**，不是 UE 模块，也不生成资产常量。

### 6. 热重载与生命周期：EnC/ALC vs 整体重载/dylib

UnrealSharp：

- 监听 `.cs`；
- Roslyn 增量编译，优先 EnC 原地补丁；
- 失败则卸载/重载 collectible 程序集；
- PIE 中可以原地补丁，失败则推迟。

Rureal：

- 监听 `.rs` / `.toml`，忽略 `/target/`、`/bin/`、`/obj/`；
- 防抖后执行 `cargo xtask stage --versioned --editor`；
- 重载前等待没有在途脚本调用，并要求没有存活脚本实例；
- PIE 中推迟到 PIE 结束；
- 对运行时目录做备份，构建失败或加载模块数减少时回滚；
- **没有 EnC，也没有增量补丁**，每次都是完整卸载/重载动态库；
- 重载后重编译受影响的 Blueprint 子类，并清理未再注册的旧脚本类。

对象生命周期也不同：

- UnrealSharp：`GCHandle` + `FUObjectDeleteListener` + ALC 卸载；
- Rureal：`ObjectId` + `FRsReferencePool` 强引用计数 + `FRsInstanceTable` 存储旁表 + 删除监听器 + 访问 claim 计数，重入式销毁时延迟释放。

### 7. 类型、平台与版本覆盖

- UnrealSharp 的属性/类型覆盖更广，且分析文档记录了 UE 5.6/5.7/5.8 的条件编译、Win64/Mac/Linux/LinuxArm64 等分支。
- Rureal 当前生成绑定聚焦“函数调用”，结构体只镜像白名单里的定长值类型；没有引擎属性访问器、强类型枚举、原生委托、复杂结构体的完整生成。
- `xtask new --game` 生成的新项目默认写入 `EngineAssociation: "5.8"`、`BuildSettingsVersion.V7`、`Unreal5_8`；`RurealGlue.ubtplugin.csproj.props` 也默认指向 `UE_5.8`。虽然源码里有少量 `UE_VERSION_OLDER_THAN(5, 8, 0)` 兼容分支，但整体工具链明显更偏 5.8。
- Rureal 的平台投放是 Win64/Mac/Linux；`xtask` 在 Windows 上只接受 x86_64，没有像 UnrealSharp 那样明确的 LinuxArm64 组成。

### 8. 配置与扩展方式

UnrealSharp 有 `Config/Default.UnrealSharpTypes.json`，把类型分为 `CustomTypes`、`BlittableTypes`、`NativelyTranslatableTypes`，可以在不改生成器代码的情况下扩展类型翻译。

Rureal 插件仓库**没有 `Config/` 类型翻译清单**；`xtask new --game` 生成的 `Config/` 只有常规的 `DefaultEngine.ini`、`DefaultGame.ini`、`DefaultEditor.ini`。引擎绑定的类型映射硬编码在：

- `RurealGlue/Exporter/TypeMapping.cs`（UHT 属性 → JSON kind）；
- `rureal-codegen` 的类型校验与渲染（JSON kind → Rust 类型/编组）。

脚本类型的运行时属性创建则在宿主 C++ 的 `RsRuntimeSupport.cpp`（`CreateScriptProperty*`）与描述符类型树中；它和引擎绑定的类型映射不是同一层。要新增一类可导出的引擎类型，通常需要改前两处；要新增脚本属性类型，还要改宿主侧的运行时创建路径。这是两者在“可扩展性组成”上的明显差异。

---

## 四、Rureal 保留的 UnrealSharp 能力骨架

尽管实现不同，Rureal 在能力域上确实高度对应 UnrealSharp：

- **反射是唯一事实来源**：引擎类型来自 UHT，脚本类型最终都变成 UE 的 `UClass`/`UStruct`/`UEnum`/`UInterface`/`UFunction`。
- **脚本类可以派生引擎类，Blueprint 可以再派生脚本类**：`URsClass : UBlueprintGeneratedClass`、`URsBlueprint`、`RsCompilerContext` 对应 UnrealSharp 的 `UCSClass`/`UCSBlueprint`/`FCSCompilerContext`。
- **用户类型体系完整**：`#[uclass]`、`#[ustruct]`、`#[uenum]`、`#[uinterface]`、`#[udelegate]`、`#[umodule]` 对应 C# 的 `[UClass]`、`[UStruct]` 等。
- **默认组件/SCS、组件覆盖、复制/RPC、异步动作、子系统、CheatManager、DataAsset** 都有对应实现。
- **编辑器工作流保留**：资产动作、源码导航、父类控件、子对象编辑器、项目/类型向导、插件模板、设置、诊断命令。
- **热重载的安全语义保留**：有存活脚本实例时排队/拒绝，PIE 中推迟，重载后重编译 Blueprint。
- **验证方式保留并换了语言**：Rust 单测 + UE Automation/Smoke/Benchmark，而不是 C# 生成器夹具。

所以更准确的说法是：**Rureal 与 UnrealSharp 是“同构的能力分层、异构的实现组成”。**

---

## 五、边界情况与薄弱点

### 1. Rureal 侧

1. **没有 RuntimeGlue 对等物**：GameplayTags、AssetIds、StringTables、TraceChannel 的常量生成缺失。
2. **没有托管编辑器/增量编译/EnC**：热重载是完整 Cargo 重建 + dylib 重载，不能像 UnrealSharp 那样在 PIE 中做方法体补丁。
3. **类型覆盖窄**：生成绑定以函数为主；引擎枚举、属性访问器、原生委托、复杂结构体未完整生成；结构体只镜像白名单。
4. **单一生成包**：所有脚本类型进入 `/Script/RurealGenerated`，`Path` 只做一致性校验，不用于分命名空间；命名靠 A/U/E/F/I 前缀约束。
5. **加载顺序文件未被消费**：`EmitLoadOrder` 生成 `RurealLoadOrder.json`，但 `FRurealRuntimeHost::ScanManifests` 只扫描 `*.RurealLoad.json` 并自行排序。
6. **`unloadable` 字段未实际使用**：清单会解析并保存，但重载/关闭时仍统一卸载所有模块。
7. **UAT 命令有重复**：`BuildRust` 与 `StageRureal` 当前实现几乎相同，都是转调 `cargo xtask stage`。
8. **平台范围较窄**：Win64/Mac/Linux；没有显式 LinuxArm64；Windows 仅 x86_64。
9. **版本耦合**：`xtask new --game`、默认引擎路径、部分 API 兼容分支都偏 UE 5.8；升级引擎需要同步反射 JSON、Rust 绑定和 ABI。
10. **构建顺序耦合**：`rureal-engine/build.rs` 依赖 UHT 产出的 JSON；纯 Cargo 首次构建会失败，必须先跑 Unreal 构建。
11. **C# 仍存在于工具链**：`RurealGlue` 和 `Rureal.Automation` 是 C# 项目；它们不承载游戏脚本，但 UHT/UAT 扩展仍依赖 .NET 工具链。

### 2. UnrealSharp 侧（按分析文档）

- ALC 可收集性受调试器/强引用影响；
- EnC 对构造函数、模块类、特性、泛型、隐藏成员等有限制；
- 运行时 JSON 注册和类型脏标记传播更复杂；
- 打包、AOT、跨平台组合仍有未覆盖项；
- 存在过期 `.sln`、空 AOT props、未使用代码等遗留。

### 3. 对比结论

**Rureal 不是“更干净的 UnrealSharp”。** 它只是把复杂度从托管运行时/程序集/EnC 转移到了原生 ABI/动态库/完全重载上。两者的薄弱点位置不同，但都不是零负担。

---

## 六、最终判断

**整体组成确实不同，而且差异是结构性的，不是改名或换语言语法那么简单。**

可以这样记：

- **UnrealSharp**：C++ 宿主 + 共享 CLR + C# 程序集 + Roslyn/UHT 生成 C# + ALC/EnC 热重载。
- **Rureal**：C++ 宿主 + 每模块静态链接的 Rust 运行时 + Rust cdylib + UHT JSON/Rust codegen/过程宏 + Cargo/xtask + dylib 完全重载。

两者在“能力清单”上高度对应，在“组件实现和跨层契约”上明显不同。Rureal 不是 UnrealSharp 的逐行移植，而是以 UnrealSharp 为能力基线、以 gdext 为 API 风格参考，重新实现的一套 Rust 原生脚本方案。

---

## 七、证据索引

### Rureal 组成与模块

- `Rureal.uplugin`
- `Source/Rureal/Rureal.Build.cs`
- `Source/RurealBinds/RurealBinds.Build.cs`
- `Source/RurealEditor/RurealEditor.Build.cs`
- `Source/RurealUtilities/RurealUtilities.Build.cs`
- `Source/RurealAsyncBlueprint/RurealAsyncBlueprint.Build.cs`
- `Source/RurealGlue/Program.cs`
- `Source/RurealGlue/RurealGlue.ubtplugin.csproj`

### 互操作与元数据

- `Source/Rureal/Public/Interop/RsInterop.h`
- `Source/RurealBinds/Public/RsBindsRegistry.h`
- `Rust/crates/rureal-sys/src/lib.rs`
- `Rust/crates/rureal-sys/src/host.rs`
- `Rust/crates/rureal-sys/src/script.rs`
- `Rust/crates/rureal-sys/src/descriptor.rs`

### 运行时与生命周期

- `Source/Rureal/Private/Runtime/RsRuntimeHost.cpp`
- `Source/Rureal/Public/Runtime/RsRuntimeHost.h`
- `Source/Rureal/Private/Runtime/RsScriptClasses.cpp`
- `Source/Rureal/Private/Runtime/RsScriptDescriptors.cpp`
- `Source/Rureal/Private/Runtime/RsRuntimeSupport.cpp`
- `Source/Rureal/Private/Internal/RsRuntimeInternal.h`
- `Source/Rureal/Public/Runtime/RsReferencePool.h`
- `Source/Rureal/Public/Runtime/RsInstanceTable.h`
- `Rust/crates/rureal-core/src/lib.rs`
- `Rust/crates/rureal-core/src/runtime/instance.rs`
- `Rust/crates/rureal-core/src/runtime/storage.rs`
- `Rust/crates/rureal-core/src/runtime/async_task.rs`
- `Rust/crates/rureal-core/src/runtime/executor.rs`
- `Rust/crates/rureal-core/src/script/registry.rs`
- `Rust/crates/rureal-core/src/script/class.rs`
- `Rust/crates/rureal-core/src/binding/extensions.rs`
- `Rust/crates/rureal-core/src/runtime/static_vars.rs`
- `Source/Rureal/Private/Binds/Bind_UReflection.cpp`

### 代码生成与构建

- `Source/RurealGlue/Exporter/ReflectionExporter.cs`
- `Source/RurealGlue/Exporter/TypeMapping.cs`
- `Rust/crates/rureal-codegen/src/generator.rs`
- `Rust/crates/rureal-codegen/src/render.rs`
- `Rust/crates/rureal-engine/build.rs`
- `Rust/xtask/src/stage.rs`
- `Rust/xtask/src/options.rs`
- `Rust/xtask/src/generate.rs`
- `Rust/xtask/src/check.rs`
- `Rust/xtask/src/scaffold.rs`
- `Build/Scripts/BuildCommands/BuildRust.cs`
- `Build/Scripts/BuildCommands/StageRureal.cs`
- `Build/Scripts/BuildCommands/EmitLoadOrder.cs`
- `Build/Scripts/BuildCommands/GenerateRustProject.cs`
- `Build/Scripts/BuildCommands/RustProcess.cs`

### 编辑器与热重载

- `Source/RurealEditor/Private/RurealEditor.cpp`
- `Source/RurealEditor/Private/HotReload/RsHotReload.cpp`
- `Source/RurealEditor/Private/HotReload/RsHotReloadSubsystem.cpp`
- `Source/RurealEditor/Private/Compiler/RsBlueprintCompiler.cpp`
- `Source/RurealEditor/Private/Compiler/RsCompilerContext.h`
- `Source/RurealEditor/Private/Diagnostics/RsAutomationTests.cpp`
- `Source/RurealEditor/Private/Diagnostics/RsBlueprintSmoke.cpp`
- `Source/RurealEditor/Private/Diagnostics/RsPIESmoke.cpp`
- `Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp`

### 模板与项目脚手架

- `Templates/Blank/README.md`
- `Templates/Blank/Rust/PLUGIN_NAME/Cargo.toml`
- `Templates/Blank/Rust/PLUGIN_NAME/src/lib.rs`
- `Templates/RustOnly/README.md`
- `Templates/RustOnly/Rust/PLUGIN_NAME/Cargo.toml`
- `Templates/RustOnly/Rust/PLUGIN_NAME/src/lib.rs`

### 对比基线

- `Docs/UnrealSharp-Component-Analysis.zh-CN.md`

---

## 八、核对清单（自检）

- [x] Rureal 的 5 个 UE 模块与 `Rureal.uplugin` 逐一核对。
- [x] `RurealGlue` 确认是 UHT 导出器项目，不是 UE 运行时模块。
- [x] Rust 工作区 6 个 crate + `xtask` 与 `Rust/Cargo.toml` 核对。
- [x] `rureal-core` 确认静态链接进脚本 cdylib，而非独立共享运行时。
- [x] ABI 版本、HostTable、脚本描述符、类型描述符与 `RsInterop.h`/`rureal-sys` 双向核对。
- [x] 对象 ID、引用池、实例旁表、删除监听器、claim 计数与实现核对。
- [x] 脚本类/结构体/枚举/接口/委托的注册与等待/重试逻辑核对。
- [x] 区分 `URsClass` 的 Blueprint 重编译脏标记与类型元数据级脏传播。
- [x] UHT JSON 导出、`rureal-codegen`、`rureal-engine/build.rs` 的构建顺序核对。
- [x] 区分“反射 JSON 只在构建期”与“运行时仍解析加载清单 JSON”。
- [x] `.RurealLoad.json` 扫描、优先级排序、`RurealLoadOrder.json` 是否被消费核对。
- [x] `BuildRust`/`StageRureal` 重复实现、`unloadable` 未使用核对。
- [x] 热重载的监听范围、防抖、PIE 推迟、存活实例限制、备份回滚核对。
- [x] `PostBuildSteps` 的 `Rust/Cargo.toml` 条件与 `Rureal.Build.cs` 的 `RuntimeDependencies` 核对。
- [x] `Shipping`/`Test` 的 release profile、`RUREAL_WITH_EDITOR` 与 `Config/` 生成内容核对。
- [x] 编辑器模块、蓝图编译器、向导、资产动作、诊断命令核对。
- [x] 平台投放、Windows x86_64 限制、UE 5.8 默认模板核对。
- [x] 类型覆盖限制与 README “Limitations” 交叉核对。
- [x] UnrealSharp 侧的 8 模块、15 托管库、LoadOrder、EnC、RuntimeGlue 等数据以现有分析文档为准。
- [x] 本次只新增并修订该文档，未修改任何既有文件。

---

## 九、复核修订记录

本轮交叉审查修正了以下容易误读的表述：

1. “运行时不再解析 JSON” → “不解析反射 JSON；运行时仍解析 `.RurealLoad.json` 加载清单”。
2. “配置与类型翻译清单”中的“编辑器设置”与类型翻译解耦：编辑器设置只覆盖热重载/导航。
3. UHT 导出覆盖范围从“只覆盖函数和白名单结构体”修正为“覆盖类/函数/白名单结构体，未生成属性访问器/引擎枚举/接口/委托”。
4. “没有脏标记传播”修正为“没有类型元数据级脏标记传播图；Blueprint 重编译另有 `ERsClassDirtyFlags`”。
5. 补充 `PostBuildSteps` 的 `Rust/Cargo.toml` 条件、`Rureal.Build.cs` 的 `RuntimeDependencies`、`Shipping`/`Test` 的 release profile 和 `RUREAL_WITH_EDITOR`。
6. 精确化 `xtask new --game` 的 5.8 默认值，以及生成项目 `Config/` 的实际内容。
7. 精确化 `rureal-core/src/binding/extensions.rs` 路径；区分引擎绑定类型映射、脚本描述符与宿主 C++ 的运行时属性创建（`RsRuntimeSupport.cpp`）。
