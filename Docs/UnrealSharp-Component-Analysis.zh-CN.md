# UnrealSharp 组成分析（组件解剖）

> 分析对象：`UnrealSharp` 插件源码  
> 源码快照：`a7bdb8d1`  
> 文档目的：在“组件”粒度上完整拆解 UnrealSharp 的组成、原理、数据流与边界。  
> 分析口径：以“可独立决策、可整体保留/替换/重写的组件”为粒度；同一组件内重复的 `.h/.cpp`、`Bind_*` 镜像文件按文件组处理，不逐行展开生成代码。
> 交叉核对：2026-12-04 按源码逐条复核并修订；已修正构建顺序、字段名、热重载条件、异步/编辑器行为与统计口径。

---

## 零、分析口径

- 规模：861 个被 Git 跟踪的文件；8 个 UE 模块；15 个托管库项目 + 2 个构建/工具项目；4 个 `.sln`。
- 粒度层次：整体组成 → 总体架构 → 组件清单与逐组件解析。
- 结论先行：UnrealSharp 的本质不是“C# 绑定生成器”，而是一套 **以 UE 反射元数据为总线、以 C ABI 函数指针为边界、以动态程序集为加载单元** 的脚本运行时。
- 跨层接缝集中在 5 处：
  1. 托管运行时入口与回调表；
  2. 用户类型元数据的生产者；
  3. 托管对象/方法/委托的创建与分派；
  4. 热重载机制；
  5. 构建与编辑器工具链。

---

## 一、整体组成

- **UE 引擎模块**: 提供 UObject、UClass、Blueprint、World、子系统与引擎运行能力。
- **C# 运行时**: 承载 .NET 程序集、托管类型/对象/委托并执行用户逻辑。
- **互操作层**: 通过 C ABI、函数指针、GCHandle、回调表与 Binds 连接原生与托管。
- **类型系统**: 在 C# 类型元数据与 UE UClass/UStruct/UEnum/UInterface/UDelegate 之间双向映射。
- **代码生成**: 按配置与类型翻译清单生成 UHT 引擎绑定、Roslyn 用户类型 Glue、RuntimeGlue 常量与模块工程。
- **编辑器工具**: 提供菜单/向导、源码导航、资产动作、Blueprint 编译与热重载。
- **构建与打包**: 通过 UAT 完成构建、解决方案、加载顺序、打包与安装。
- **用户项目**: 持有 `Script/` 下的 C# 项目、模块、配置与生成文件。

---

## 二、总体架构

### 1 分层总览

```text
┌──────────────────────────────── UE 宿主层（C++ / Editor / Game） ──────────────────────────────────────┐
│ Source/                                                                                                │
│ ├─ UnrealSharpUtilities       路径、进程、JSON、设置、SDK 探测、对话框                                 │
│ ├─ UnrealSharpBinds           交错类型约束、函数指针注册表                                             │
│ ├─ UnrealSharpCore            hostfxr、CSManager、程序集/类型注册、反射构造、工厂、Binds、扩展         │
│ ├─ UnrealSharpEditor          菜单/工具栏、向导、源码导航、资产动作、热重载子系统                      │
│ ├─ UnrealSharpCompiler        UCSBlueprint 的 Kismet 编译上下文与 Blueprint 重编译                     │
│ ├─ UnrealSharpAsync           异步 Action 基类、软对象/PrimaryDataAsset 加载器                         │
│ ├─ UnrealSharpAsyncBlueprint  K2 异步节点                                                              │
│ └─ UnrealSharpRuntimeGlue     GameplayTags/AssetIds/StringTables/TraceChannel 代码生成                 │
└────────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                             ▲
                                             │ 1) 反射 JSON  2) 托管回调表  3) Binds 函数指针  4) 加载顺序
                                             ▼
┌──────────────────────────────── 托管运行时层（.NET 10） ───────────────────────────────────────────────┐
│ Managed/UnrealSharp/                                                                                   │
│ ├─ UnrealSharp.Plugins/       入口、AssemblyLoadContext、PluginLoader、AssemblyCache、DllImport        │
│ ├─ UnrealSharp.Core/          ManagedCallbacks、GCHandle、Marshaller、NativeReflectionHelper           │
│ ├─ UnrealSharp.Binds/         NativeBinds 函数指针缓存                                                 │
│ ├─ UnrealSharp/               引擎 API（UHT 生成）+ 容器/指针/委托/扩展/Interop 镜像                   │
│ ├─ UnrealSharp.Log/           日志                                                                     │
│ ├─ UnrealSharp.StaticVars/    可选：PIE/World 生命周期静态变量                                         │
│ └─ UnrealSharp.Editor/        仅编辑器：MSBuildWorkspace、增量编译、EnC、源码导航                      │
│                                                                                                        │
│ Intermediate/UnrealSharp/UHT/<TargetType>/<Module>/                                                    │
│ └─ <Module>.csproj → Binaries/Managed/net10.0/<Module>.Glue.dll（优先级 100）                          │
│ Script/<Module>/                                                                                       │
│ └─ <User>.csproj → Binaries/Managed/net10.0/<User>.dll（优先级 0）                                     │
│ Script/<Project>.RuntimeGlue/                                                                          │
│ └─ RuntimeGlue.csproj → Binaries/Managed/net10.0/<Project>.RuntimeGlue.dll                             │
└────────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                             ▲
                                             │ dotnet build/publish + UAT
                                             ▼
┌──────────────────────────────── 构建/代码生成层 ───────────────────────────────────────────────────────┐
│ Source/UnrealSharpManagedGlue/                                                                         │
│ ├─ Program.cs、GlueGenerator.cs、Exporters/、PropertyTranslators/、Utilities/                          │
│ │  UHT 插件：C++ 反射 → C# 绑定、模块 csproj、Glue 构建                                                │
│ Managed/UnrealSharp/                                                                                   │
│ ├─ UnrealSharp.GlueGenerator/         用户 C# 类型 → partial 成员 + 注册 JSON                          │
│ ├─ UnrealSharp.Analyzers/             编译期约束检查                                                   │
│ ├─ UnrealSharp.CodeFixer/             分析器修复                                                       │
│ ├─ UnrealSharp.ExtensionSourceGenerators/  Actor/Component 便捷方法                                    │
│ └─ UnrealSharp.SourceGenerators/      CustomLog、NativeCallbacks 包装                                  │
│ Build/Scripts/                                                                                         │
│ ├─ BuildCommands/                     生成/构建/发布/加载顺序/打包                                     │
│ ├─ Utilities/                         路径、XML、SDK、解决方案                                         │
│ └─ Processes/                         dotnet/BuildTool 进程                                            │
│ Templates/, Config/                                                                                    │
│ └─ 工程模板、脚本目录、类型翻译清单                                                                    │
└────────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                             ▲
                                             │ 产物
                                             ▼
┌──────────────────────────────── 磁盘产物与运行单元 ────────────────────────────────────────────────────┐
│ Binaries/Managed/net10.0/                                                                              │
│ ├─ UnrealSharp.dll（引擎 API）                                                                         │
│ ├─ <Module>.Glue.dll（每模块 Glue）                                                                    │
│ ├─ <User>.dll（用户代码）                                                                              │
│ ├─ *.LoadOrder.json（GlueCode=100 / UserCode=0）                                                       │
│ └─ UnrealSharpBuild.flag                                                                               │
│ Script/<Module>/Properties/                                                                            │
│ └─ launchSettings.json                                                                                 │
└────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

### 2 原生宿主层：8 个 UE 模块

| 模块                        | 类型 / 加载阶段            | 核心职责                                                                        | 关键关系                                 |
| --------------------------- | -------------------------- | ------------------------------------------------------------------------------- | ---------------------------------------- |
| `UnrealSharpUtilities`      | Runtime / Default          | 路径、进程、JSON、设置、SDK 探测、对话框、版本宏、命名清理                      | 被 Core/Editor/Compiler/RuntimeGlue 共用 |
| `UnrealSharpBinds`          | Runtime / Default          | `FCSBindsRegistry`、交错安全断言、函数指针注册/查找                             | 被 Core/Editor/Async 使用                |
| `UnrealSharpCore`           | Runtime / PostDefault      | hostfxr、CSManager、程序集/类型注册、反射数据、编译器、工厂、原生 Binds、扩展桥 | 插件运行时主体                           |
| `UnrealSharpEditor`         | Editor / PostDefault       | 菜单/工具栏、向导、源码导航、资产动作、热重载                                   | 加载托管 `UnrealSharp.Editor`            |
| `UnrealSharpCompiler`       | Editor / Default           | `UCSBlueprint` 的 Kismet 编译、Blueprint 批量重编译                             | 消费 Core 的类型/反射数据                |
| `UnrealSharpAsync`          | Runtime / Default          | `UCSAsyncActionBase`、软对象/PrimaryDataAsset 加载器                            | 被 C# async 包装与蓝图节点使用           |
| `UnrealSharpAsyncBlueprint` | UncookedOnly / PostDefault | `UK2Node_CSAsyncAction`、`UK2Node_CSCancellableAsyncAction`                     | 依赖 Core/BlueprintGraph                 |
| `UnrealSharpRuntimeGlue`    | Editor / Default           | 生成资产/标签/字符串表/碰撞通道 C# 常量                                         | 把 RuntimeGlue 项目加入托管构建          |

模块依赖主干：`Utilities` 与 `Binds` 是底层；`Core` 同时依赖两者；`Editor` 依赖 `Core/Binds/Utilities`；`Compiler` 与 `RuntimeGlue` 依赖 `Core/Editor/Utilities`；`Async` 依赖 `Core/Binds`；`AsyncBlueprint` 依赖 `Core`。`ForceAsEngineGlue=1` 的模块并入引擎 API 程序集；`SkipGlueGeneration=1` 的模块不生成 C# 绑定。

### 3 托管运行时层：程序集与构建产物

| 程序集 / 项目                                                | 运行时机     | 核心职责                                                                                                                              |
| ------------------------------------------------------------ | ------------ | ------------------------------------------------------------------------------------------------------------------------------------- |
| `UnrealSharp.Plugins`                                        | 运行         | `Main.InitializeUnrealSharp`、PluginLoader、PluginLoadContext、AssemblyCache、卸载/GC                                                 |
| `UnrealSharp.Core`                                           | 运行         | `UnrealSharpObject`、ManagedCallbacks/UnmanagedCallbacks、GCHandle、Marshaller、NativeReflectionHelper、NativeBool、Attributes、Flags |
| `UnrealSharp.Binds`                                          | 运行         | `NativeBinds.Initialize/TryGetBoundFunction`                                                                                          |
| `UnrealSharp`                                                | 运行         | UHT 生成的引擎 API + 手写容器/指针/委托/扩展/Interop 镜像 + `UnrealSharpModule`                                                       |
| `UnrealSharp.Log`                                            | 运行         | `[CustomLog]` 与 Unreal 日志桥                                                                                                        |
| `UnrealSharp.StaticVars`                                     | 运行（可选） | PIE/World 生命周期静态变量                                                                                                            |
| `UnrealSharp.Editor`                                         | 仅编辑器     | MSBuildWorkspace、增量编译、EnC 热补丁、源码导航                                                                                      |
| `UnrealSharp.GlueGenerator`                                  | 编译期       | 用户类型 → partial 成员、`Invoke_*`、注册 JSON                                                                                        |
| `UnrealSharp.Analyzers` / `CodeFixer`                        | 编译期       | 约束检查与修复                                                                                                                        |
| `UnrealSharp.ExtensionSourceGenerators` / `SourceGenerators` | 编译期       | Actor/Component 便捷方法、`[CustomLog]`、`[NativeCallbacks]` 包装                                                                     |
| `<Module>.Glue.dll`                                          | 运行         | 每模块 C++ 类型绑定 + 扩展目录编译结果，优先级 100                                                                                    |
| 用户 `<User>.dll`                                            | 运行         | 用户 C# 类型与逻辑，优先级 0                                                                                                          |
| `<Project>.RuntimeGlue`                                      | 构建/运行    | GameplayTags/AssetIds/StringTables/TraceChannel 生成项目                                                                              |

### 4 运行时对象模型与反射构造

```text
托管侧                                 原生侧
[UClass] class AMyActor  ────────►  UCSClass : UBlueprintGeneratedClass
[UStruct] struct FMyData ────────►  UCSScriptStruct : UUserDefinedStruct
[UEnum] enum EMyState    ────────►  UCSEnum : UUserDefinedEnum
[UInterface] interface   ────────►  UCSInterface : UClass (CLASS_Interface)
[UMultiDelegate] delegate────────►  UCSDelegateFunction : UFunction

UnrealSharpObject <── FGCHandle / FCSObjectID ──► UObject
```

- `FCSManagedTypeDefinition` 持有 `UField`、`ReflectionData`、`Compiler`、`DirtyFlags`、`TypeGCHandle`；类型可延迟编译并向依赖传播脏标记。
- `UCSManagedClassCompiler`/`StructCompiler`/`EnumCompiler`/`InterfaceCompiler`/`DelegateCompiler` 把 JSON 元数据构造成 UE 反射类型。
- `FCSPropertyFactory` 与 `FCSFunctionFactory` 创建 `FProperty`/`UFunction`；`FCSSimpleConstructionScriptCompiler` 处理 DefaultComponent/SCS。
- `UCSFunctionBase` 与 `UCSFunction_Params` 是 C++ 调 C# 的 thunk；生成的 `CallInvokeNativeFunction*` 是 C# 调 C++ 的包装。
- `UCSBlueprint` 是 C# 类对应的伪 Blueprint 资产；`UCSSkeletonClass` 是编辑器骨架类；`TCSGetterSetterProperty` 把原生属性访问转发到 C# getter/setter。
- `UCSClass` 的 CDO 采用延迟创建；普通编辑器下由 `FCSCompilerContext` 完成 Blueprint 编译/CDO/SCS，StandalonePIE/Game 由类编译器直接完成。

### 5 跨层总线

| 总线            | 方向          | 载体                                             | 用途                                                                |
| --------------- | ------------- | ------------------------------------------------ | ------------------------------------------------------------------- |
| 反射元数据 JSON | 托管 → 原生   | `RegisterManagedType` 的 JSON 字符串             | 创建/更新 UClass、UStruct、UEnum、UInterface、UDelegate             |
| 托管回调表      | 原生 → 托管   | `FCSManagedCallbacks` 的 9 个函数指针            | 创建对象/接口包装、调用方法/委托、找方法/类型、初始化结构、释放句柄 |
| 插件回调表      | 原生 → 托管   | `FCSManagedPluginCallbacks` 的 2 个函数指针      | 加载/卸载程序集                                                     |
| Binds 注册表    | 托管 → 原生   | `BinderName + FunctionName + 参数总大小`         | 按名字+大小查找原生函数指针                                         |
| 加载顺序清单    | 构建 → 运行时 | `*.LoadOrder.json`                               | 程序集优先级与拓扑加载顺序                                          |
| 构建产物        | UAT → 磁盘    | `.dll`、`.csproj`、`.sln`、`launchSettings.json` | 运行时加载与 IDE 调试                                               |

### 6 生命周期分层

- **构建期**：UHT 插件导出 C# 绑定 → UAT 构建引擎 API/模块 Glue/用户程序集 → 生成加载顺序清单与工程文件。
- **启动期**：`UnrealSharpCore` 启动 hostfxr → `UnrealSharp.Plugins.Main` 注册回调 → `UCSManager` 扫描清单并按优先级加载 → 程序集模块初始化器注册类型 → 原生编译 UClass/UStruct/... → Blueprint 编译器重编译受影响类。
- **编辑期**：`UnrealSharp.Editor` 加载解决方案；文件监听触发 Roslyn 增量编译/EnC 或程序集重载；刷新 Blueprint、结构体、蓝图动作与放置模式。
- **打包期**：发布自包含引擎 API、Glue 与用户程序集，复制或生成加载顺序清单，写安装标志。

### 7 架构不变量

- UE 反射是引擎 API 的唯一事实来源；托管类型必须通过 JSON 元数据注册为 UE 反射类型。
- 原生/托管跨边界只允许指针、基本数值、`NativeBool` 与平凡可拷贝结构；复杂类型通过显式 Marshaller。
- 程序集是可加载单元；Glue 先于用户代码加载；用户程序集必须引用对应模块 Glue。
- 对象身份由 `UObject` 指针/UniqueID 与 `GCHandle` 双向映射；原生对象销毁通过 `FUObjectDeleteListener` 回收托管句柄。
- 编辑器专属能力（Roslyn、EnC、源码导航、热重载）不进入打包运行时路径。

---

## 三、组件扁平清单

| #   | 组件                           | 位置                                                                                  | 语言/产物      | 核心职责                                                        |
| --- | ------------------------------ | ------------------------------------------------------------------------------------- | -------------- | --------------------------------------------------------------- |
| 1   | 插件描述与模块图               | `UnrealSharp.uplugin`, `Source/*/*.Build.cs`                                          | UE 模块        | 8 个模块、加载阶段、依赖、平台                                  |
| 2   | MSBuild 共享契约               | `*.props`, `Directory.Packages.props`, `Managed/Directory.Build.props`, `global.json` | MSBuild        | 统一 TFM、输出目录、分析器、引用                                |
| 3   | UAT 自动化脚本                 | `Build/Scripts`                                                                       | C# UAT         | 生成工程/解决方案、构建、打包、加载顺序                         |
| 4   | 工程/解决方案脚手架            | `Templates/*`, `GenerateProject/GenerateSolution`                                     | 模板 + XML     | 创建 csproj、模块类、launchSettings、sln                        |
| 5   | 配置与类型翻译清单             | `Config/*`                                                                            | JSON/INI       | 脚本目录名、UE 类型 → 托管类型映射                              |
| 6   | UHT 引擎绑定生成器             | `Source/UnrealSharpManagedGlue`                                                       | C# UHT 插件    | C++ 反射 → C# partial 类/偏移/静态构造                          |
| 7   | 属性翻译器与命名映射           | `PropertyTranslators/*`, `NameMapper.cs`                                              | C#             | C++ 属性 → C# 类型、Marshaller、命名清洗                        |
| 8   | 用户类型 Roslyn 生成器         | `Managed/.../UnrealSharp.GlueGenerator`                                               | C# Roslyn      | `[UClass]` 等 → partial 成员 + 注册 JSON                        |
| 9   | 分析器/CodeFixer/扩展生成器    | `UnrealSharp.Analyzers`, `CodeFixer`, `ExtensionSourceGenerators`                     | C# Roslyn      | 约束检查、自动修复、Actor/Component 便捷方法                    |
| 10  | 运行时 Glue 生成器             | `Source/UnrealSharpRuntimeGlue`                                                       | C++ 编辑器模块 | 生成 GameplayTags/AssetIds/StringTables/TraceChannel 的 `.cs`   |
| 11  | Binds ABI/注册表               | `UnrealSharpBinds`, `UnrealSharp.Binds`                                               | C++/C#         | 交错安全断言、函数指针注册与查找                                |
| 12  | 托管 Core                      | `Managed/.../UnrealSharp.Core`                                                        | C#             | GCHandle、Marshaller、NativeBool、回调表                        |
| 13  | 托管插件加载                   | `Managed/.../UnrealSharp.Plugins`                                                     | C#             | 入口、ALC、AssemblyCache、卸载                                  |
| 14  | 托管 API 库                    | `Managed/.../UnrealSharp`（生成 + 手写）                                              | C#             | 引擎 API、容器、指针包装、扩展方法                              |
| 15  | 日志与静态变量                 | `UnrealSharp.Log`, `UnrealSharp.StaticVars`                                           | C#             | 日志、PIE/World 生命周期静态变量                                |
| 16  | 托管编辑器                     | `Managed/.../UnrealSharp.Editor`                                                      | C# Roslyn      | 解决方案加载、增量编译、EnC 热补丁、导航                        |
| 17  | .NET Host                      | `CSDotNetRuntimeHost`                                                                 | C++            | hostfxr 加载、自包含/共享框架解析                               |
| 18  | CSManager                      | `CSManager.h/.cpp`                                                                    | C++            | 包、程序集、对象句柄、接口包装、世界上下文                      |
| 19  | CSManagedAssembly              | `CSManagedAssembly.h/.cpp`                                                            | C++            | 程序集加载/卸载、类型注册、对象创建                             |
| 20  | ReflectionData/JSON            | `ReflectionData/*`, `Json/*`                                                          | C++            | JSON → 类型/属性/函数模型                                       |
| 21  | ManagedTypeDefinition/编译队列 | `CSManagedTypeDefinition`                                                             | C++            | 脏标记传播、延迟编译、类型句柄                                  |
| 22  | 类型编译器与 UE 类型包装       | `Compilers/*`, `Types/*`                                                              | C++            | 动态构造 UClass/UStruct/UEnum/UInterface/UDelegate              |
| 23  | 属性/函数工厂与调用 thunk      | `Factories/*`, `Functions/*`                                                          | C++            | FProperty/UFunction 创建、C# 调用入口                           |
| 24  | 默认组件/SCS                   | `CSSimpleConstructionScriptCompiler`                                                  | C++            | DefaultComponent → SCS 节点、根组件、附件                       |
| 25  | 原生 Binds                     | `Source/UnrealSharpCore/Private/Binds` 55 个文件                                      | C++            | 暴露原生能力给托管                                              |
| 26  | 扩展桥                         | `Source/UnrealSharpCore/Private/Extensions/*`, `Public/Extensions/*`                  | C++            | 子系统、复制、DataAsset、GameplayTags、Cheat、DeveloperSettings |
| 27  | 编辑器模块                     | `Source/UnrealSharpEditor`                                                            | C++            | 菜单、工具栏、向导、源码导航、资产动作                          |
| 28  | 热重载子系统                   | `CSHotReloadSubsystem`, `CSHotReloadUtilities`                                        | C++            | 文件监听、编译触发、程序集重载、BP 刷新                         |
| 29  | 蓝图编译器                     | `Source/UnrealSharpCompiler`                                                          | C++            | 为 UCSBlueprint 提供 Kismet 编译上下文                          |
| 30  | 异步模型                       | `Source/UnrealSharpAsync`, `AsyncBlueprint`, C# async 生成                            | C++/C#         | Task/async UFunction → AsyncAction + K2 节点                    |
| 31  | 共享原生工具                   | `Source/UnrealSharpUtilities`                                                         | C++            | 路径、进程、JSON、对话框、设置、SDK 探测                        |
| 32  | 测试                           | `*.Tests`                                                                             | C#             | 生成器/分析器夹具与单测                                         |
| 33  | 遗留/风险                      | 分散                                                                                  | —              | 过期 sln、空 AOT、未使用代码                                    |

---

## 四、逐组件解析

### 1 构建与交付层

#### 1. 插件描述与模块图

- **边界**：决定 UE 如何加载 UnrealSharp，不涉及运行时逻辑。
- **关键文件**：`UnrealSharp.uplugin`、8 个 `Source/*/*.Build.cs`。
- **机制**：
  - 模块：`UnrealSharpUtilities`（Default）、`UnrealSharpCore`（PostDefault）、`UnrealSharpEditor`（Editor/PostDefault）、`UnrealSharpCompiler`（Editor/Default）、`UnrealSharpBinds`（Runtime/Default）、`UnrealSharpAsyncBlueprint`（UncookedOnly/PostDefault）、`UnrealSharpAsync`（Runtime/Default）、`UnrealSharpRuntimeGlue`（Editor/Default）。
  - `UnrealSharpCore` 依赖 `UnrealSharpUtilities`、`UnrealSharpBinds`；编辑器构建额外依赖 `UnrealEd/BlueprintGraph`。
  - `ForceAsEngineGlue=1`：把本模块的反射类型并入引擎绑定程序集；`SkipGlueGeneration=1`：不为该模块生成 C# 绑定。
  - 支持平台仅 Win64/Mac；Linux 实验性。
- **边界情况**：模块加载顺序、Editor vs Game、UncookedOnly、插件被外部项目引用时的相对路径。

#### 2. MSBuild 共享契约

- **边界**：所有托管项目的编译约定。
- **关键文件**：`UnrealSharp.Shared.props`、`UnrealSharp.Build.props`、`UnrealSharp.Automation.props`、`Directory.Packages.props`、`Managed/Directory.Build.props`、`Managed/global.json`。
- **机制**：
  - 统一 `net10.0`；`AllowUnsafeBlocks`；`EnableDynamicLoading`。
  - `UnrealSharp.Shared.props` 为所有用户项目注入对 `Binaries/Managed/net10.0/*.dll` 的引用。分析器分两组：受 `SkipIncludeAnalyzers` 控制的 `Newtonsoft.Json`、`GlueGenerator`、`Analyzers`、`CodeFixer`；以及不受该开关控制、始终注入的 `SourceGenerators`。
  - `UnrealSharp.Build.props` 根据 `UETargetType/UEBuildConfig` 注入 `WITH_EDITOR`、`WITH_GAME` 等宏；`BuildingAOT` 注入 `NATIVE_AOT`（但 AOT props 为空）。
  - `UnrealSharp.Automation.props` 让 UAT 脚本在 UE 5.8+ 使用 `net10.0`，否则 `net8.0`。
  - `Managed/Directory.Build.props` 把所有项目输出集中到 `Binaries/Managed/<TFM>`。
- **边界情况**：`UseDefaultOutputPath=true` 用于打包/测试；`SolutionDir` 默认值；netstandard 分析器与 net10 运行库分目录。

#### 3. UAT 自动化脚本

- **边界**：所有“从编辑器/命令行触发”的构建、生成、打包动作。
- **关键文件**：`Build/Scripts/BuildCommands/*`、`Build/Scripts/Utilities/*`、`Build/Scripts/Processes/*`。
- **机制**：
  - `BuildSolution`：对目录执行 `dotnet build/publish`。
  - `BuildEmitLoadOrder`：发布（publish）后读取程序集元数据，拓扑排序，写 `*.LoadOrder.json`；只有 `UserCode` 清单会生成 launchSettings，`GlueCode` 不生成。
  - `BuildUserSolution`：生成用户解决方案，调用 `BuildEmitLoadOrder` 构建/发布用户程序集，并输出 `UserCode` 加载顺序。
  - `BuildUserGlue`：收集 `Intermediate/UnrealSharp/UHT/<TargetType>/**/*.csproj`，生成 `UnrealSharpGlue.sln`，构建/发布 Glue；仅 `AddReferences=true` 时才把 Glue DLL 引用写回用户 csproj（`PackageProject` 传 `false`）。
  - `GenerateProject`：写 csproj/模块类，注入 `UnrealSharp.Shared.props`、依赖、`CompileIncludeFolder`、`EditorOnly`、`SkipIncludeAnalyzers`；`GenerateSolution` 开关调用 `GenerateUserSolution`，`RunUSharpProjectSetup` 开关生成 launchSettings 并执行 `dotnet build`，两者独立。
  - `GenerateSolution`：`dotnet new sln` + `dotnet sln add`，按虚拟文件夹分组，带重试和文件解锁等待。
  - `GenerateUserSolution`：在 `Script/` 生成 `Managed<Project>.sln`，用 stamp 文件避免重复生成。
  - `PackageProject`：发布引擎绑定 + Glue + 用户程序集，按 RID 自包含，写 `UnrealSharpBuild.flag` 和加载顺序；安装版则复制已构建 Glue。
  - `StageUnrealSharp`：`PackageProject` 的安装版包装。
  - `UpdateProjectDependencies`：XML 方式追加 `ProjectReference`/`Reference`。
  - 工具：.NET SDK 探测、RID 映射、`global.json` 复制、launchSettings、路径/配置/模板/日志。
- **边界情况**：SDK 未安装、`DOTNET_ROOT`/PATH/自带运行时、Linux shim、多插件/多项目、循环依赖、文件锁、解决方案 stamp、EditorOnly 项目过滤、安装版 vs 源码版。`BuildUserGlue` 在安装版直接抛异常，且写回引用时跳过名称含 `RuntimeGlue` 的项目；`PackageProject` 还会校验 hostfxr 存在、`LinuxArm64` 必须配 `Arm64`。

#### 4. 工程/解决方案脚手架

- **边界**：用户新建 C# 项目/插件时生成的文件。
- **关键文件**：`Templates/Csproj.template`、`Templates/Module.template`、`Templates/Blank/**`、`GenerateProject.cs`、`GenerateSolution.cs`、`LaunchSettingsScaffolding.cs`。
- **机制**：
  - csproj 模板只含 TFM/ImplicitUsings/Nullable；后续由 XML 注入 Shared.props、依赖、编译目录。
  - 模块模板生成 `[UModule] class F<Name> : IModuleInterface`。
  - Blank 插件模板创建 C++ 插件 + `Managed<Plugin>` C# 项目；另有 CSharpOnly 模板，只创建内容与 C# 脚本插件。
  - launchSettings 生成 UnrealEditor Development/Debug 两个 profile。
- **边界情况**：编辑器专用项目、插件项目、运行时 Glue 项目、模板占位符替换、同名项目。

#### 5. 配置与类型翻译清单

- **边界**：构建/代码生成读取的配置，不参与运行时逻辑。
- **关键文件**：`Config/UnrealSharp.Settings.json`、`Config/Default.UnrealSharpTypes.json`、`Config/DefaultUnrealSharp.ini`、`Config/FilterPlugin.ini`。
- **机制**：
  - `ScriptDirectoryName` 决定用户代码目录；随插件 `Config/UnrealSharp.Settings.json` 提供的默认值为 `Script`。代码没有硬编码兜底（缺失时 C++ 返回空串，UAT 侧会索引失败）；插件配置与项目配置合并，项目覆盖插件。
  - `Default.UnrealSharpTypes.json` 定义三类结构体：
    - `CustomTypes`：跳过自动生成，手写托管类型（如 `FInstancedStruct`）。
    - `BlittableTypes`：内存布局一致，直接按值拷贝（`FVector`、`FRotator`、`FTransform` 等），可指定 `ManagedType` 与 `Attributes`（如 `UserSpecifiedLayout`）。
    - `NativelyTranslatableTypes`：非 blittable、由原生构造/析构/拷贝（`FGameplayEffectSpec`、`FKey` 等），标记 `HasDestructor`。
  - `DefaultUnrealSharp.ini` 保留旧 `CSharpForUE` → `UnrealSharpCore` 的 CoreRedirects。
- **边界情况**：多个同名配置报错；命名空间支持开关；UE 版本差异（`FOptionalProperty` 仅 5.6+）。

---

### 2 代码生成层

#### 6. UHT 引擎绑定生成器

- **边界**：把引擎/插件/项目中的 C++ 反射类型转成托管 API。运行在 UHT 进程中，不进入运行时。
- **关键文件**：`Source/UnrealSharpManagedGlue/Program.cs`、`GlueGenerator.cs`、`Exporters/*`、`ModuleFactory.cs`、`TaskManager.cs`、`PackageHeadersTracker.cs`、`Utilities/*`。
- **机制**：
  - `Program` 标注 `[UnrealHeaderTool]`，由 UBT 作为 UHT 插件加载；`Main` 串行化导出，避免 UBT 并行会话共享静态状态。
  - `PackageExporter` 遍历 UHT 包；按头文件时间戳增量决定“重新导出”或“登记未变文件”。
  - 类型分派：`UhtClass`（接口 → `InterfaceExporter`，否则 `ClassExporter`）、`UhtEnum`、`UhtScriptStruct`、`UhtFunction`（委托）。
  - `ClassExporter`：生成 `partial class`、`NativeClassPtr`、静态构造（属性偏移、函数指针、参数大小）、属性、函数、getter/setter 属性、覆盖函数、扩展方法、autocast。
  - `StructExporter`：生成 `record struct` / `MarshalledStruct` / blittable 结构 / 原生可拷贝结构 / 构造器 / 运算符 / Marshaller。
  - `EnumExporter`：生成 `enum`，底层类型映射（byte/sbyte/short/int/long...）。
  - `InterfaceExporter`：生成接口、`Wrap`、`Wrapper` 类、Marshaller、静态构造。
  - `DelegateExporter`：生成委托包装类、`Invoke` 扩展、原生函数指针静态构造。
  - `FunctionExporter`：生成方法签名、参数编组、`CallInvokeNativeFunction*` 调用包装、out/ref 处理、自定义结构体特化、扩展方法。
  - `AutocastExporter`：把 `Conv_*` 转换函数生成为 `ToXxx` 属性。
  - `FileExporter`：写 `.generated.cs`，清理旧文件；引擎 Glue 变更时触发重新构建绑定程序集。
  - `ModuleFactory`：为需要项目级 Glue 的模块（非引擎模块，或被 `ExtendModule` 重定向到项目目录的引擎模块）生成/更新 csproj，注入依赖与扩展目录；当模块项目依赖变化或 Glue 变脏，且目标为 Editor 时调用 `BuildUserGlue`（跳过 `SkipGlueGeneration` 与 `IsExtendingModule`）。
  - `PreprocessorExporter`：把 UBT 预处理宏写成 `UE5Rules.Defines.props`；该文件目前主要由 `UnrealSharp.csproj` 导入。
- **边界情况**：uplugin/uproject 根定位；引擎模块被强制视为引擎 Glue；`ExtendModule` / `AdditionalExtensionFolder`；`SkipGlueGeneration`；`EditorOnly/UncookedOnly/Developer` 包；同名类型/属性/函数冲突；`_DEPRECATED` 名称裁剪；`ScriptName/ScriptMethod/DisplayName` 元数据；UHT 并行。

#### 7. 属性翻译器与命名映射

- **边界**：C++ 属性类型 → 托管类型 + Marshaller；C++ 名称 → 托管名称。
- **关键文件**：`PropertyTranslators/*`、`PropertyTranslatorManager.cs`、`NameMapper.cs`、`ScriptGeneratorUtilities.cs`、`InclusionList.cs`。
- **机制**：
  - 按 `UhtProperty` 具体类型注册翻译器；同一 C++ 类型可有多个翻译器，按 `CanExport` 选择。
  - 基础类型：整数/浮点/bool/字符串/Name/Text/Utf8String。
  - 对象：`ObjectPropertyTranslator`（`ObjectMarshaller<T>`）、`WorldContextObject`、`WeakObject`、`SoftObject/SoftClass`、`SubclassOf`、`Interface`、`FieldPath`。
  - 容器：`Array/Map/Set/Optional`，含只读/拷贝/可观察 Marshaller；容器属性缓存 Marshaller。
  - 结构体：blittable 直接值；原生可拷贝用 `NativeStructHandle`；普通结构用逐字段 Marshaller。
  - 委托：单播/多播/稀疏；生成 `NativeProperty` 缓存。
  - 名称：`GetStructName` 为接口加 `I`；`GetNamespace` 为 `UnrealSharp.<Module>`；`ScriptifyName` 对参数去 `b`/`In` 前缀并转 camelCase，对属性只去前缀；两者都转义关键字；冲突时回退 `EngineName`；接口函数优先；`K2_`/`BP_` 前缀剥离；`_Implementation` 剥离。
  - `InclusionList` 手动禁用不安全/重复的属性与函数（如 `UWorld.GameState`、`AActor.bReplicates`、`FQuat` 算术）。
- **边界情况**：`bFoo` 与 `Foo` 同名、接口函数隐藏属性、关键字、数字开头、弃用属性、BlueprintReadOnly 决定只读容器、map key 必须可哈希。

#### 8. 用户类型 Roslyn 生成器

- **边界**：用户 C# 源码中的 `[UClass]/[UStruct]/[UEnum]/[UInterface]/[UFunction]/[UProperty]` → partial 成员 + 原生注册 JSON。
- **关键文件**：`UnrealTypeDiscoveryGenerator.cs`、`InspectionDispatcher.cs`、`InspectAttribute.cs`、`NativeTypes/*`、`NativeTypes/Properties/*`、`StringBuilderExtensions.cs`、`JsonUtilities.cs`。
- **机制**：
  - 增量生成器按特性名收集语法节点；`InspectionDispatcher` 通过反射发现 `[Inspector]` 类型和 `[Inspect]/[InspectArgument]` 方法。
  - 生成 partial 类型、`NativeTypePtr`（UHT 引擎绑定用 `NativeClassPtr`，用户类型生成器用 `NativeTypePtr`）、静态构造（属性偏移、函数指针）、属性 getter/setter、`Invoke_<Function>` 分派方法、`<Function>_Implementation` 声明、结构体 `MarshalledStruct`、接口 `Wrapper`、委托包装。
  - 每个类型生成一个 `file static class <Type>_Registration`，带 `[ModuleInitializer]`，在程序集加载时调用 `Bind_FTypeBuilder.RegisterManagedType(typeof(T), json, fieldType)`。
  - JSON 由 `PopulateJsonObject` 递归生成，键包括 `FieldName/Dependencies/MetaData/Properties/Functions/...`。
- **边界情况**：partial 类型跨文件、主构造器 record struct、required/init、可空注解、out/ref、自定义 getter/setter、异步方法、`CancellationToken`、接口成员、抽象类（禁止，需用 `ClassFlags.Abstract`）、枚举必须 byte。

#### 9. 分析器/CodeFixer/扩展生成器

- **边界**：编译期约束与便捷 API。
- **关键文件**：`UnrealSharp.Analyzers/*`、`UnrealSharp.CodeFixer/*`、`UnrealSharp.ExtensionSourceGenerators/*`、`UnrealSharp.SourceGenerators/*`。
- **机制**：
  - 分析器：US0001 静态 UFunction lambda；US0002 UEnum 必须 byte；US0003/4 UInterface 类型约束；US0006 UClass 字段不能是 UProperty 字段（US0005 仅保留常量、当前未注册）；US0007–0011 UObject/Actor/Widget/ActorComponent/SceneComponent 创建方式约束；US0012 接口函数与实现同时标 `[UFunction]`；US0013/14 DefaultComponent 类型/Setter；US0015 原生交错签名中的 bool/char；命名前缀由 `PrefixAnalyzer` 负责。
  - CodeFixer：为静态 lambda、命名前缀提供修复。
  - 扩展生成器：为每个 `[UClass]` 的 Actor 生成 `Spawn`/`GetAllActorsOfClass`，为 ActorComponent 生成 `Construct`/`Get`。
  - SourceGenerators：`CustomLog` 生成日志方法；`NativeCallbacksWrapperGenerator` 为 `[NativeCallbacks]` 类型生成静态构造，调用 `NativeBinds.TryGetBoundFunction`。
- **边界情况**：生成代码是否分析、分析器 ID 稳定性、修复不破坏用户代码。

#### 10. 运行时 Glue 生成器

- **边界**：把编辑器中的资产/标签/字符串表/碰撞配置生成为 C# 常量类。
- **关键文件**：`Source/UnrealSharpRuntimeGlue/**`。
- **机制**：
  - `FUnrealSharpRuntimeGlueModule` 在编辑器启动时注册生成器，并把 `Script/<Project>.RuntimeGlue` 作为一个托管项目加入。
  - 默认生成器：
    - AssetManager：`AssetIds`、`AssetTypes`；监听资产移除/重命名、内存资产创建/删除、资产搜索根新增、AssetManager 设置变化。
    - GameplayTags：`GameplayTags` 静态字段；监听标签树变化；程序集加载期间跳过。
    - StringTables：`StringTables` 类与 `FText` 属性。
    - TraceTypeQuery：生成 `TraceChannel.cs`，包含 `ETraceChannel`、`EObjectChannel`、`CollisionProfiles`、`QueryChannelConverter`。
  - `UCSGlueGenerator::SaveRuntimeGlue` 只在内容变化时写文件，并广播变更事件；输出目录为 `Script/<Project>.RuntimeGlue/`，文件为 `AssetIds.cs`、`AssetTypes.cs`、`GameplayTags.cs`、`StringTables.cs`、`TraceChannel.cs`。
  - `UCSRuntimeGlueSettings::Generators` 是 `TSoftClassPtr<UCSGlueGenerator>` 列表，可配置自定义生成器。
- **边界情况**：仅 GameplayTags 生成器在程序集加载期间跳过，其余生成器未做该检查；PIE/保存/资产扫描时序；GameplayTag 来源过滤。

---

### 3 托管运行时层

#### 11. Binds ABI/注册表

- **边界**：原生与托管之间的函数指针目录。
- **关键文件**：`Source/UnrealSharpBinds/Public/CSBindsRegistry.h`、`CSInteropTypeTraits.h`、`Private/CSBindsRegistry.cpp`、`Managed/.../UnrealSharp.Binds/*`、`Managed/.../UnrealSharp.SourceGenerators/NativeCallbacksWrapperGenerator.cs`。
- **机制**：
  - 原生用 `DECLARE_UNREALSHARP_BINDER(Name)` + `BIND_UNREALSHARP_FUNCTION(Fn)` 静态注册：`BinderName + FunctionName + 函数指针 + 参数总大小`。
  - `GetFunctionSize` 计算返回值和参数大小；引用按指针大小；用于检测托管/原生签名不一致。
  - `CS_ASSERT_INTEROP_SAFE_TYPE/FUNCTION` 在编译期拒绝按值传递非平凡/过对齐类型。
  - 托管 `NativeBinds.Initialize(bindsCallbacks)` 保存 `GetBoundFunction` 指针；`TryGetBoundFunction` 按名字 + 大小查找。
  - 生成的 `[NativeCallbacks]` 静态构造在第一次使用时填充函数指针。
- **边界情况**：同名重载、参数大小相同但类型不同、未注册、调用顺序（必须先 Initialize）。

#### 12. 托管 Core

- **边界**：所有托管侧底层原语，不含业务 API。
- **关键文件**：`Managed/.../UnrealSharp.Core/**`。
- **机制**：
  - `UnrealSharpObject`：托管对象基类；`Create` 用 `RuntimeHelpers.GetUninitializedObject` + 默认构造函数指针创建，先设置 `NativeObject`，再执行用户构造函数。
  - `GCHandleUtilities`：强引用按 ALC 分组；弱 GCHandle 作为原生句柄；`Dispose`/`Free`/`FreeAssembly` 会清理强引用表，`FreeHandle` 只释放 GCHandle。
  - `ManagedCallbacks` / `UnmanagedCallbacks`：原生→托管的 9 个回调（创建对象、创建接口包装、调用方法、调用委托、找方法、找类型、初始化结构、释放、自由释放）。
  - `UnmanagedArray`：C# 侧对 `FString/FArray` 等原生内存的镜像（`Data/ArrayNum/ArrayMax`）。
  - `Marshallers/*`：Blittable、Bool、BitfieldBool、Enum、Object、String、Struct、Utf8String、MarshallingDelegates。
  - `NativeBool`、`FUtf8String`、`FDelegateHandle`。`NativeStructHandle`、`UnmanagedTypeMarshaller`、`ManagedObjectMarshaller` 位于 API 库（`Managed/.../UnrealSharp`），不属于 Core。
  - `NativeReflectionHelper`：按程序集名/命名空间/源名/字段类型查询原生 UField。
  - `FCSManagedDelegate`：在正确世界上下文中调用托管委托；`FUnmanagedDataStore`：为 `Bind_ManagedHandle` 提供 56 字节内联/大对象堆存储；`FCSReferencesCollection`：编辑器下跟踪引用托管类型的 `UStruct`。
  - `IModuleInterface`：托管模块生命周期接口。
  - `Flags/*`：与 UE 数值完全一致的 Flags 枚举。
  - `Attributes/*`：UClass/UFunction/UProperty/UStruct/UEnum/UInterface/USingleDelegate/UMultiDelegate/UModule/UMetaData/OverrideComponent/BlittableType/CustomMetaData/GeneratedFunction/WeaverGenerated/MetaTags。
- **边界情况**：ALC 卸载、句柄失效、字符串 UTF-16 长度与终止符、bool 位域、空字符串、结构体析构、过对齐。

#### 13. 托管插件加载

- **边界**：程序集加载/卸载、模块生命周期。
- **关键文件**：`Managed/.../UnrealSharp.Plugins/**`。
- **机制**：
  - `Main.InitializeUnrealSharp`：设置 `APP_CONTEXT_BASE_DIRECTORY`；编辑器下注册 MSBuildLocator；保存插件/托管/绑定回调。
  - `PluginsCallbacks`：原生→托管的 `LoadPlugin`/`UnloadPlugin` 两个回调；`FCSInitializationResult`：4096 字节 UTF-8 错误缓冲，初始化失败时回传异常文本。
  - `PluginLoader`：按程序集名缓存 `Plugin`；`Plugin` 持有 `AssemblyLoadContext`、模块初始化函数和 `IModuleInterface` 实例。
  - `PluginLoadContext`：优先从 `AssemblyCache` 解析，再用 `AssemblyDependencyResolver`；加载 PDB。
  - `AssemblyCache`：按程序集名保存弱引用，支持同 ALC/非收集 ALC 的回退；静态构造预置 `PluginLoader`、`NativeBinds`、`UnrealSharpObject`、`UnrealSharp`、`UnrealSharp.Log` 五个核心程序集；resolver 返回空时回退 `Default.LoadFromAssemblyName`。
  - `Plugin.Load`：`LoadFromAssemblyName` + `RuntimeHelpers.RunModuleConstructor` + `StartupModule`。
  - `Plugin.Unload`：`ShutdownModule`、清理缓存、释放 ALC 强引用、`Unload`；真正的 `TaskTracker.WaitForAllActiveTasks()`、8 次 GC 轮询与卸载失败告警在 `PluginLoader.UnloadPlugin`。
  - `UnrealSharpDllImportResolver`：把 `__Internal` 解析到宿主进程/当前模块。
- **边界情况**：不可收集程序集不能卸载；调试器持有引用导致 ALC 不回收；模块初始化顺序；多个程序集共享依赖。

#### 14. 托管 API 库

- **边界**：用户直接使用的引擎 API 与值类型。
- **关键文件**：`Managed/.../UnrealSharp/**`（UHT 生成的引擎绑定 + 手写文件）。
- **机制**：
  - UHT 生成所有引擎/插件/项目 C++ 类型的 partial C# 类；引擎/强制引擎 Glue 进入 `UnrealSharp.csproj` 的 `UHTGeneratedPath`，项目/插件模块 Glue 进入各自模块 csproj 和 Glue 程序集。
  - 手写容器：`TArray<T>`、`TMap<TKey,TValue>`、`TSet<T>`、只读变体、`TNativeArray<T>`、`UnrealArrayBase<T>`、`ScriptMap/SetHelper`，直接包装原生内存。
  - 指针/引用包装：`TSubclassOf<T>`、`TSoftObjectPtr<T>`、`TSoftClassPtr<T>`、`TWeakObjectPtr<T>`、`FPersistentObjectPtr`、`TStrongObjectPtr`、`FSharedPtr`、`TOptional<T>`、`FUtf8String`；另有 `NativeStructHandle`、`UnmanagedTypeMarshaller`、`ManagedObjectMarshaller`、`DefaultComponentMarshaller`。
  - 委托：`DelegateBase<T>`、`TDelegate<T>`、`TMulticastDelegate<T>`、Marshaller。
  - 扩展：`Extensions/Core`、`Extensions/CoreUObject`（Object/Vector/Quat/Transform/...）、`Extensions/Engine`、`Extensions/EnhancedInput`、`Extensions/GameplayTags`、`Extensions/InputCore`、`Extensions/SlateCore`、`Extensions/UMG`、`Extensions/UnrealSharp`、`Extensions/UnrealSharpAsync`。
  - 其他：空的运行时模块入口 `UnrealSharpModule`；`Profiler`/`CpuTraceScope` 公开 Unreal Insights CPU 追踪 API。
  - 互操作声明：`Interop/Bind_*.cs` 与 `Core/Interop/Bind_*.cs` 是原生 `Bind_*` 的镜像。
- **边界情况**：`TMap` 的 Keys/Values 只读视图不支持增删（`NotSupportedException`）；`TArray`/`TMap` 索引器本身可写；只读容器、可观察容器（FieldNotify）、字符串空值、对象空引用、结构体 blittable、接口包装；52 个 Interop 文件中包含 `Bind_AActor`、`Bind_SoftObjectPath` 等空/stub 声明，`Interop/TimerExtensions` 当前无调用。

#### 15. 日志与静态变量

- **边界**：托管侧日志与生命周期静态变量。
- **关键文件**：`Managed/.../UnrealSharp.Log/**`、`Managed/.../UnrealSharp.StaticVars/**`。
- **机制**：
  - `[CustomLog]` 由 `CustomLogSourceGenerator` 生成 `Log/LogWarning/LogError/LogFatal` 方法；底层调用 `Bind_FMsg.CallLog`。
  - `FBaseStaticVar<T>`：普通字段；编辑器下监听 ALC 卸载。
  - `FGameStaticVar<T>`：监听 PIE 开始/结束重置，析构/ALC 卸载时解绑。
  - `FWorldStaticVar<T>`：按 `UWorld` 指针保存值，监听 WorldCleanup。
  - 注意：`StaticVars` 未包含在 `UnrealSharp.Shared.props`，属于可选引用库。
- **边界情况**：PIE 多次启动、World 切换、ALC 卸载、析构时原生回调已失效。

#### 16. 托管编辑器

- **边界**：编辑器内的 C# 解决方案/增量编译/热补丁/源码导航。
- **关键文件**：`Managed/.../UnrealSharp.Editor/**`。
- **机制**：
  - `FUnrealSharpEditor`（托管模块类，不是原生 `FUnrealSharpEditorModule`）启动时通过原生 bind 注册 `FManagedUnrealSharpEditorCallbacks`。
  - `SolutionManager`：`MSBuildWorkspace.OpenSolutionAsync`；对每个项目取 `Compilation`、运行源生成器、保存 `GeneratorDriver/Compilation/TreesByPath` 状态；建立项目依赖图。
  - `IncrementalCompilationManager`：标记脏文件 → 重新解析语法树 → 重跑生成器 → 更新依赖项目编译引用 → 输出 DLL/PDB → 尝试 EnC 补丁；失败则准备完整重载。
  - `LoadedAssemblyPatcher`：用 Roslyn `EmitDifference` + `MetadataUpdater.ApplyUpdate` 做方法体/属性访问器体/受限新普通类型的热补丁；构造函数、`[UModule]` 类不可补丁，特性/泛型/lambda/await/yield/局部函数/匿名对象等隐藏成员受限，签名变化仅走受限的 delete+insert 逻辑。
  - `SourceCodeNavigation`：按程序集名 + 类型名查声明位置，返回文件/行/列。
  - `SyntaxUtilities`：比较新旧语法树中的 Unreal 类型变化。
  - `Interop/Bind_FUnrealSharpEditorModule.cs`：原生回调的托管镜像。
- **边界情况**：项目自启动/上次完整重载后的首次修改必须完整重载；PIE/SIE 中只能原地补丁；删除文件、新文件、签名变化、生成器错误、项目未加载、MSBuild 环境泄漏。

---

### 4 原生运行时层

#### 17. .NET Host

- **边界**：在 UE 进程内启动 .NET 运行时，加载 `UnrealSharp.Plugins.dll`。
- **关键文件**：`Source/UnrealSharpCore/Public/DotNet/CSDotNetRuntimeHost.h`、`Private/DotNet/CSDotNetRuntimeHost.cpp`、`Source/UnrealSharpUtilities/Private/CSDotnetUtilties.cpp`。
- **机制**：
  - 解析布局：自包含目录直接用 `hostfxr`；否则在 `UnrealSharp.Plugins.dll` 所在目录/DotNet、其父目录/DotNet、可执行文件目录/DotNet、系统探测目录中查找共享框架根。
  - 自包含布局使用 `hostfxr_initialize_for_dotnet_command_line`，非自包含使用 `hostfxr_initialize_for_runtime_config`。
  - 获取 `load_assembly_and_get_function_pointer`，加载 `UnrealSharp.Plugins.Main.InitializeUnrealSharp`。
  - 传入工作目录、插件回调表、Binds 查找函数、托管回调表、初始化结果（4096 字节 UTF-8 错误消息）。
  - 编辑器下设置 `DOTNET_MODIFIABLE_ASSEMBLIES=debug`。
- **边界情况**：Windows UTF-16 vs Unix UTF-8 host 字符；自包含/共享框架；`DOTNET_ROOT`、PATH、bundled .NET、Linux well-known 路径；arm64；`COREHOST_TRACE`。

#### 18. CSManager

- **边界**：原生侧全局对象/程序集/包/句柄总管。
- **关键文件**：`Source/UnrealSharpCore/Public/CSManager.h`、`Private/CSManager.cpp`。
- **机制**：
  - 单例 `UObject`，根集常驻；初始化时创建 `UnrealSharp` 全局包，注册 `FUObjectDeleteListener`，发现并加载 `*.LoadOrder.json`。
  - 管理 `ManagedPackages`（按命名空间）、`Assemblies`（按名字）、`PackageToManagedAssembly` 缓存。
  - `FindManagedObject`：按 UObject UniqueID 查 GCHandle；没有则找所属程序集并创建托管包装。
  - `FindManagedInterfaceWrapper`：按对象 + 接口类创建/复用包装。
  - `FindOwningAssembly`：先 `GetFirstNonBlueprintField` 取非 Blueprint 字段，无效直接返回；再看 `ICSManagedTypeInterface`、包缓存，最后遍历程序集按 `FCSFieldName` 查类型句柄。
  - 世界上下文栈：`FCSCurrentWorldContext` 在调用托管时压栈，供同步上下文/异步使用。
  - 编辑器事件：`OnNewClass/Struct/Interface/Enum`。
- **边界情况**：对象删除时句柄释放、接口包装清理、程序集加载中、命名空间包创建（逐级创建父包并设 `PKG_CompiledIn`）、UObject UniqueID 复用；`NotifyUObjectDeleted` 在无托管句柄时直接返回，且 `FindOwningAssembly` 结果未判空。

#### 19. CSManagedAssembly

- **边界**：单个托管程序集的生命周期与类型注册。
- **关键文件**：`Source/UnrealSharpCore/Public/CSManagedAssembly.h`、`Private/CSManagedAssembly.cpp`。
- **机制**：
  - `Initialize` 保存路径、是否可收集、监听反射数据变更。
  - `LoadAssembly`：调用插件回调 `LoadPlugin`；成功后编译挂起类型。
  - `UnloadAssembly`：只允许 collectible；释放所有类型/方法句柄，卸载插件。
  - `RegisterManagedType`：接收 `FieldName/Namespace/FieldType/GCHandle/JSON`；编辑器下若反射数据未变则只更新句柄和脏标记；否则解析 JSON、创建/更新 `FCSManagedTypeDefinition`。
  - `FindTypeHandle` / `GetManagedMethod`：按全名查托管 `Type`，按方法名查并缓存函数指针。
  - `CreateManagedObjectFromNative`：用类型句柄创建托管对象，登记到 `UCSManager`。
  - `GetOrCreateManagedInterface`：创建接口包装。
  - 类型注册表：`FCSFieldName -> FCSManagedTypeDefinition`；句柄表用于卸载。
- **边界情况**：程序集已加载、路径不存在、不可收集卸载警告、反射数据相同/不同、类型被删除后仍存活的原生对象、接口包装已存在。

#### 20. ReflectionData/JSON

- **边界**：托管类型元数据的原生模型。
- **关键文件**：`Source/UnrealSharpCore/Public/ReflectionData/*`、`Private/ReflectionData/*`、`Source/UnrealSharpUtilities/Public/Json/*`、`Private/Json/*`。
- **机制**：
  - 基类 `FCSTypeReferenceReflectionData`：`FieldName`、`Dependencies`、`MetaData`，保存原始 JSON 用于变更比较。
  - `FCSClassBaseReflectionData`：`Properties`、`Functions`、`ClassFlags`、`Config`。
  - `FCSClassReflectionData`：`ParentClass`、`Overrides`、`Interfaces`、`ComponentOverrides`。
  - `FCSStructReflectionData`：`Properties`。
  - `FCSEnumReflectionData`：`EnumNames`。
  - `FCSFunctionReflectionData`：继承 `FCSStructReflectionData`，因此参数在 `Properties`；另有 `FunctionFlags`、`ReturnValue`。
  - `FCSPropertyReflectionData`：`InnerType`、`PropertyFlags`、`LifetimeCondition`、`ReplicatedUsing`、`GetterMethod`、`SetterMethod`。`PropertyType` 是 JSON 键/解析后的 `InnerType->PropertyType`，不是该结构自身成员。
  - `FCSFieldType`：`InnerType`。
  - `FCSTemplateType`：`TemplateParameters`。
  - `FCSDefaultComponentType`：继承 `FCSFieldType`（含 `InnerType`），自有 `IsRootComponent`、`AttachmentComponent`、`AttachmentSocket`。`DefaultComponent` 是托管侧属性类型标记；原生通过 `PropertyType == DefaultComponent` 选择生成器，不在该结构里读取。
  - `FCSComponentOverrideReflectionData`：`OwningClass`、`ComponentType`、`PropertyName`。
  - `FCSFieldName`：存储 `SourceName/EngineName/Namespace/AssemblyName`；`FieldType` 只是 JSON 键/构造参数。`FromNativeBase` 的 `EngineName` 直接取原生 `UField::GetFName()`；JSON/注册构造器仅在已知非枚举类型时去掉 `SourceName` 首字符，`Unknown` 与 `Enum` 保留原样。命名空间支持由 `UCSUnrealSharpSettings::HasNamespaceSupport()` 控制；关闭时所有类型进全局包 `UnrealSharp`。
- **边界情况**：JSON 缺字段（required/optional）、原始 JSON 比较、依赖脏传播、命名空间空值、程序集名。

#### 21. ManagedTypeDefinition/编译队列

- **边界**：一个托管类型从“元数据”到“UE UField”的延迟编译单元。
- **关键文件**：`Source/UnrealSharpCore/Public/CSManagedTypeDefinition.h`、`Private/CSManagedTypeDefinition.cpp`。
- **机制**：
  - 持有 `DefinitionField`（TStrongObjectPtr）、`Compiler`、`OwningAssembly`、`ReflectionData`、`DirtyFlags`、`TypeGCHandle`。
  - `CreateFromReflectionData`：创建 UField（由编译器决定类型），标记结构性脏。
  - `CreateFromNativeField`：为原生类型建立定义。
  - `Compile`：仅在需要且程序集已加载时执行；清脏后调用编译器。
  - `SetDirtyFlags`：自身脏标记直接覆盖；仅向同一 `OwningAssembly` 内、脏标记更低的依赖传播（只升不降）。
  - 编辑器下 `GetTypeGCHandle` 可懒加载。
- **边界情况**：程序集未加载、依赖类型缺失、构造变更、反射数据相同。

#### 22. 类型编译器与 UE 类型包装

- **边界**：把 JSON 元数据变成真正的 UE 反射类型。
- **关键文件**：`Compilers/*`、`Types/*`。
- **机制**：
  - `UCSManagedTypeCompiler` 基类：按命名空间解析包、创建 UField、绑定 `ICSManagedTypeInterface`、应用元数据。
  - `UCSManagedClassCompiler`：创建/更新 `UCSBlueprint`，设置父类（含 `UDeveloperSettings` 重定向）、类标志、配置、接口、属性、SCS、覆盖函数、函数、构造器、`Bind/StaticLink/AssembleReferenceTokenStream`、延迟 CDO、最终 CDO、复制数据、子系统激活。普通编辑器下由 Blueprint 编译器（`FCSCompilerContext`）完成 `FinishCompilingClass`/CDO/SCS；只有 StandalonePIE 或非编辑器构建才在类编译器内直接 `CompileClass`。
  - `UCSManagedStructCompiler`：`UCSScriptStruct`（继承 `UUserDefinedStruct`），清空/重建属性、GUID、默认值、注册。
  - `UCSManagedEnumCompiler`：`UCSEnum`（继承 `UUserDefinedEnum`），`SetEnums`，uint8 底层。
  - `UCSManagedInterfaceCompiler`：`UCSInterface`，`CLASS_Interface`，生成函数，默认对象。
  - `UCSManagedDelegateCompiler`：`UCSDelegateFunction`，重建参数、`StaticLink`。
  - 运行时类型：`UCSClass : UBlueprintGeneratedClass`、`UCSSkeletonClass`、`UCSBlueprint`、`UCSScriptStruct`、`UCSEnum`、`UCSInterface`、`UCSDelegateFunction`。
- **边界情况**：UE 5.6/5.7/5.8 API 差异、`TObjectPtr`、`FField::Duplicate` 参数、`UDeveloperSettings` 注册、BT/StateTree 需要伪原生类、PIE 复制、骨架类、重新实例化；`UCSScriptStruct::PrepareForRecompile` 会复制旧布局并重定向旧 `FStructProperty`，`UCSClass::PostDuplicate` 为 PIE 重新绑定 managed type definition，`PurgeClass` 重置 `NumReplicatedProperties`。

#### 23. 属性/函数工厂与调用 thunk

- **边界**：动态创建 FProperty/UFunction，并让 C++ 能调用 C# 实现。
- **关键文件**：`Factories/CSPropertyFactory.*`、`Factories/CSFunctionFactory.*`、`Factories/PropertyGenerators/*`、`Functions/CSFunction.*`、`Functions/CSFunction_Params.*`、`Properties/CSPropertyGeneratorManager.*`、`Properties/CSGetterSetterProperty.h`。
- **机制**：
  - `FCSPropertyFactory`：按 `ECSPropertyType` 找 `UCSPropertyGenerator`，创建属性，设置 Flags/Lifetime/MetaData/ReplicatedUsing/FieldNotify。
  - 属性生成器：Bool、数值、Enum、Struct、Class、Object、Weak/Soft、Delegate、Array/Set/Map/Optional、DefaultComponent、ScriptInterface、Simple/Common。
  - `TCSGetterSetterProperty`：当 C# 属性有自定义 getter/setter 时，原生属性访问会回调生成的 `UCSFunctionBase`，再进入托管 getter/setter。
  - `FCSFunctionFactory`：创建参数（返回值在前，参数倒序插入）、创建覆盖函数、生成函数；标记 `FUNC_Native`，设置 `SetNativeFunc` 为 `InvokeManagedMethod` 或 `InvokeManagedMethod_Params`。
  - `UCSFunctionBase::InvokeManagedMethod`：解析世界上下文，调用托管 `InvokeManagedMethod` 回调；异常转为蓝图脚本异常。
  - `UCSFunction_Params::InvokeManagedMethod_Params`：处理 Blueprint 调用帧的参数复制、out/ref 参数、返回值和结构体生命周期；非 Blueprint 帧还要处理 POD/对象 out 参数的特殊生命周期。
  - `UCSFunctionBase::Bind` 在重实例化/复制函数上重新设置 native thunk；`UpdateMethodHandle` 忽略委托签名、非生成类与接口类。
- **边界情况**：数组按引用传递、out/ref 参数、自定义结构体特化、BlueprintEvent vs Native、静态函数、网络函数、返回值为结构体、参数默认值。

#### 24. 默认组件/SCS

- **边界**：C# 的 `[UProperty(DefaultComponent=true)]` → Actor 的 SimpleConstructionScript。
- **关键文件**：`Compilers/CSSimpleConstructionScriptCompiler.*`、`Factories/PropertyGenerators/CSDefaultComponentPropertyGenerator.cpp`、`ReflectionData/CSDefaultComponentType.*`。
- **机制**：
  - C# 读取 `RootComponent`，原生字段为 `FCSDefaultComponentType::IsRootComponent`；同时读取 `AttachmentComponent`、`AttachmentSocket`。
  - 根节点、非 `USceneComponent` 节点、父组件在外部 SCS/原生的节点会进入 SCS 根列表；只有本地父组件节点才挂到父节点 ChildNodes。无附件 SceneComponent 会被提升为根，`DefaultSceneRoot_UnrealSharp` 作为兜底。
  - 支持原生父组件附件、继承组件、根组件提升、默认场景根替换、模板组件更新。
  - 在 `UCSManagedClassCompiler` 和 `FCSCompilerContext` 中同步到 Blueprint 的 SCS。
- **边界情况**：多个根、没有根、原生根组件、父组件在其他 SCS、组件类变化、模板组件/继承组件、默认场景根占位符；`ComponentOverrides`/`FBPComponentClassOverride` 在类编译时写入 Blueprint 组件覆盖。

#### 25. 原生 Binds

- **边界**：C++ 暴露给托管的底层函数集合。
- **关键文件**：`Source/UnrealSharpCore/Private/Binds/*.cpp`（55 个文件）。
- **机制**：
  - 每个文件声明一个 Binder（如 `Bind_UObject`、`Bind_FString`、`Bind_UClass`、`Bind_FProperty`、`Bind_FScriptArray`、`Bind_ManagedHandle`、`Bind_Async`、`Bind_UCSManager`、`Bind_FTypeBuilder` 等）。
  - 函数覆盖：对象创建/查找、UFUNCTION 调用（普通/静态/网络/out parms）、属性偏移/大小/Flags/哈希/复制、字符串/容器/委托/结构体、UClass/UEnum/UScriptStruct、AssetManager/DataTable/EnhancedInput、Profiler、Timer、GEditor/GEngine、子系统、托管句柄。
  - `BIND_UNREALSHARP_FUNCTION` 静态注册，供托管按名字查找。
- **边界情况**：参数大小校验、对象无效、空字符串、容器析构、线程、网络 callspace。

#### 26. 扩展桥

- **边界**：把 UE 的常用扩展点包装成 C# 可继承/可调用的类型。
- **关键文件**：`Source/UnrealSharpCore/Private/Extensions/**`、`Public/Extensions/**`。
- **机制**：
  - 蓝图异步动作：`UCSBlueprintAsyncActionBase`、`UCSCancellableAsyncAction`。
  - CheatManager：`UCSCheatManagerExtension` 在 CDO 构造时注册创建回调。
  - DataAsset：`UCSPrimaryDataAsset` + `AssetName`。
  - DeveloperSettings：`UCSDeveloperSettings`（禁止自动注册，交给 C# 编译器注册）。
  - GameplayTags：`UCSGameplayTagsManager` 运行时/编辑器注册标签；编辑器下按程序集卸载清理，运行时无此清理。
  - 函数库扩展：Actor、ActorComponent、DataTable、GameplayTag/Container/Query、Movement、Object、PackageName、PlayerController、PrimitiveComponent、Quat、SkinnedMesh、SoftObjectPath、System、Text、UserWidget、World；输入/按键扩展为 header-only。
  - 复制：`UCSReplicatedObject` 支持非 Actor UObject 复制。
  - 子系统：Engine/GameInstance/LocalPlayer/World 子系统包装 + `UCSManagedSubsystemManager` 延迟激活。
- **边界情况**：子系统在模块加载后激活；编辑器下按程序集卸载清理 GameplayTag（运行时无此清理）；PIE 取消异步；复制对象 Outer/World；CheatManager 生命周期。

#### 27. 编辑器模块

- **边界**：UE 编辑器中的 UnrealSharp UI 与集成。
- **关键文件**：`Source/UnrealSharpEditor/**`。
- **机制**：
  - 资产动作：`UCSBlueprint` 作为 C# Class 资产，打开时导航到源码；枚举/结构体只读资产。`OnObjectPostCDOCompiled` 修正 `UUserWidget` Tick 标记并设置托管类 Tick。
  - 源码导航：`FCSSourceCodeNavigation` 通过托管回调 `FindClassSource` 查文件/行/列，调用 UE 的源码打开。
  - 编辑器定制：子对象编辑器“Edit in C#”超链接；蓝图编辑器父类控件/菜单。
  - 菜单/工具栏：新建项目、打开/重新生成解决方案、合并原生/托管 sln、强制热重载、打包、设置、文档、报 Bug；插件模板注册到 Plugin Browser，不在工具栏。
  - 向导：新建 C# 项目；新建 C# 类型支持类/结构体/枚举/接口，没有委托选项。
  - 设置：`UCSUnrealSharpEditorSettings`（自动热重载模式、类型名后缀、项目名长度、常用父类）。
  - 控制台命令：编辑器模块注册 `UnrealSharp.DumpTypeReflectionData`、`UnrealSharp.ListTypesInAssembly`；`UnrealSharp.DumpBoundFunctions`/`DumpBoundFunctionsForBinder` 在 Binds 模块；`UnrealSharp.DumpLoadedAssemblies` 在 Core。
  - 样式/图标：`CSStyle`、`Resources/*`。
- **边界情况**：无 GEditor 时延迟注册、命令面板、插件模板、PIE；无 .NET SDK 时隐藏依赖 SDK 的 Build/Code/Project/Package 区段，保留 Plugin 区段。
- **UE 版本差异**：5.6 `Package->GetMetaData()` 返回类型变化；5.7 子对象编辑器 customization 注册 API 变化；5.8 `GetControlsWidget` 增加参数、`OnPostEngineInit` 改为 `GetOnPostEngineInit()`、源码打开改为 `OpenSourceFileAsync`。
- **项目/打包入口**：`AddNewProject` 使用 `ProjectParentFolder/ModuleName`，写入 `ProjectName/ProjectFolder/GenerateSolution=true/RunUSharpProjectSetup=true`；`bOpenProject` 控制是否加载并打开。`PackageProject` 校验打包目录下 `<Project>.exe`，传 `ArchiveDirectory/UEBuildConfig/UETargetType=Game/TargetPlatform`，LinuxArm64 额外传 `TargetArchitecture=arm64`。

#### 28. 热重载子系统

- **边界**：编辑器内 C# 代码变更 → 重新编译 → 重载/补丁 → 刷新 UE 对象。
- **关键文件**：`Source/UnrealSharpEditor/Public/HotReload/CSHotReloadSubsystem.h`、`Private/HotReload/CSHotReloadSubsystem.cpp`、`CSHotReloadUtilities.*`。
- **机制**：
  - 编辑器子系统；启动时异步加载托管解决方案，暂停热重载直到就绪；仅非 commandlet 且已安装 .NET SDK 时创建。
  - 监听各托管项目 `*.csproj` 所在目录（项目与插件），过滤 `/obj/`、`/bin/`；文件变更后等待 0.1 秒聚合。
  - 过滤 `.cs`；标记脏文件；调用托管 `RecompileChangedFile` / `RemoveSourceFile`。
  - 触发 `PerformHotReload`：
    - 从修改程序集出发，沿 `GetDependentAssemblies()` 收集传递依赖方，再排序；
    - `RecompileDirtyProjects` → 尝试 EnC 原地补丁；
    - 非播放会话中失败则完整重载；PIE/SIE 中失败则保留待处理变更并推迟；
    - 完整重载：卸载旧程序集、逆序加载新程序集；重建受影响的 Blueprint；仅 `bDetectedNewManagedType` 时刷新放置模式；仅 `ReloadedTypes.Num()>0` 时刷新蓝图动作/结构体并 GC。
  - 自动模式：保存时、编辑器获得焦点时、PIE 结束（`AutomaticHotReloading != Off` 时）；关闭。
  - RuntimeGlue 被排除在普通热重载的 pending 判定之外；仅 RuntimeGlue 变更不会触发普通热重载。
- **边界情况**：PIE/SIE、项目自启动/上次完整重载后的首次修改必须完整重载、collectible ALC、调试器持有引用、编译失败弹窗、`bDetectedNewManagedType`。

#### 29. 蓝图编译器

- **边界**：为 `UCSBlueprint` 提供 Kismet 编译流程。
- **关键文件**：`Source/UnrealSharpCompiler/**`。
- **机制**：
  - `FCSBlueprintCompiler::CanCompile` 只接受 `UCSBlueprint`。
  - `FCSCompilerContext` 继承 `FKismetCompilerContext`：
    - `FinishCompilingClass`：设置类标志/配置、SCS、CDO、复制数据、FieldNotify、DeveloperSettings 注册、BT/StateTree 伪原生类、元数据；父类是 `UActorComponent` 时调用 `FComponentTypeRegistry::InvalidateClass`。
    - `AddInterfacesFromBlueprint`：单独把反射数据中的接口加入类。
    - `CreateClassVariablesFromBlueprint`：从反射数据创建属性与 dummy BP 变量。
    - `CleanAndSanitizeClass`：清理 FieldNotify、反注册 DeveloperSettings、生成函数。
    - `SpawnNewClass`：创建 `UCSSkeletonClass`。
    - `CopyTermDefaultsToDefaultObject`：最终 CDO。
    - `ValidateSimpleConstructionScript`：私有辅助函数（非 override），由 `CreateClassVariablesFromBlueprint` 调用，重建/清理 SCS 节点。
    - `GenerateFunctions`：覆盖函数 + 普通函数。
  - `OnNewClass` 入队；`OnNewEnum/OnNewStruct` 只通过引用关系把相关 class 入队；`OnManagedAssemblyLoaded` 在程序集加载完成后统一重编译/重实例化。
- **边界情况**：骨架类、PIE 重实例化、组件先于 Actor 编译、子关卡 loader 刷新、Tick 设置、接口函数、DeveloperSettings、行为树/StateTree 查找类。

#### 30. 异步模型

- **边界**：C# `async Task/ValueTask` UFunction → UE 异步动作/蓝图节点。
- **关键文件**：`Source/UnrealSharpAsync/**`、`Source/UnrealSharpAsyncBlueprint/**`、`Managed/.../UnrealSharp.GlueGenerator/NativeTypes/UnrealAsyncFunction.cs`、`TaskProperty*`、`Managed/.../UnrealSharp/UnrealSynchronizationContext.cs`、`Extensions/UnrealSharpAsync/*`。
- **机制**：
  - C# 源生成器把 `async` UFunction 包装成 `UCLASS`，继承 `UCSCancellableAsyncAction`，生成 `Completed/Failed` 多播委托、`Activate/Cancel/RunAsync/OnTaskCompleted`、静态/实例工厂 UFunction。
  - 工厂函数统一 `BlueprintCallable|Static|BlueprintInternalUseOnly`；实例方法额外插入 `Target` 参数并加 `DefaultToSelf`，静态方法以 `UGameplayStatics.GameInstance` 为 Outer。
  - `CancellationToken` 从原生参数中移除，转换为内部 `CancellationTokenSource`。
  - C++ 侧有两类基类：生成的 async UFunction wrapper 继承 `UCSCancellableAsyncAction`；`UCSAsyncActionBase` 只被资产加载器 `UCSAsyncLoadSoftPtr`/`UCSAsyncLoadPrimaryDataAssets` 继承，保存托管回调句柄并在完成后调用、销毁。
  - `UnrealSynchronizationContext` 把 `Task` 续体调度回游戏线程；`TaskTracker` 只跟踪泛型 `Task<T>`/`ValueTask<T>`，非泛型 `Task`/`ValueTask` 与 `async void` 不注册，卸载等待并非覆盖所有异步路径。
  - `UCSAsyncLoadSoftPtr` / `UCSAsyncLoadPrimaryDataAssets` 封装资产加载。
  - K2 节点：`UK2Node_CSAsyncAction` 服务 `UCSBlueprintAsyncActionBase`；`UK2Node_CSCancellableAsyncAction` 服务 `UCSCancellableAsyncAction`（生成的 wrapper 走后者）。
- **边界情况**：PIE 结束取消、静态/实例工厂、无返回值/ValueTask/泛型 Task、异常/取消、World 上下文失效、任务未完成时卸载。

#### 31. 共享原生工具

- **边界**：所有原生模块共用的工具。
- **关键文件**：`Source/UnrealSharpUtilities/**`。
- **机制**：
  - 路径：插件目录、托管目录、用户程序集目录、脚本目录、解决方案路径、安装标志。
  - .NET SDK 探测：`DOTNET_ROOT`、PATH、well-known、bundled 排除、hostfxr 版本。
  - 进程：启动进程、捕获输出、UAT 调用、错误回调。
  - 设置：插件/项目 JSON 合并、`ScriptDirectoryName`、全局设置。
  - JSON/RapidJSON 工具、对话框、蓝图函数库、脚本构建器、安装工具、项目/构建/路径工具。
  - 版本宏：`UE_VERSION_BEFORE/SINCE/EQUAL`。
  - 命名/清理：`GetPrefix`、`GetNamespace`、`PurgeStruct`、`PurgeMetaData`、GUID 生成。
- **边界情况**：Linux 符号链接/shim、无 SDK、打包版无编辑器、路径含空格、配置多份、版本差异。

---

### 5 测试与遗留

#### 32. 测试

- **边界**：生成器/分析器的编译期与单测保障。
- **关键文件**：`Managed/.../UnrealSharp.GlueGenerator.Tests/*`、`UnrealSharp.SourceGenerators.Tests/*`。
- **机制**：
  - `GlueGenerator.Tests` 是一个“编译夹具”项目：包含大量 `[UClass]/[UStruct]/[UInterface]` 用例（可空类型、out/ref、字符串、对象、容器、委托、接口等），用于验证源生成器能编译通过；当前夹具没有 DefaultComponent 或 async 用例。
  - `SourceGenerators.Tests` 使用 xUnit 测试 NativeInteropSignatureAnalyzer。
- **边界情况**：这些不是运行时 UE 测试；真正的运行时验证依赖示例项目/手工测试。

#### 33. 遗留/风险清单

这些是不建议继承的负担：

1. 根 `UnrealSharp.sln` 引用了不存在的项目：
   - `Managed/UnrealSharp/UnrealSharp.EditorSourceGenerators/...`
   - `Managed/UnrealSharpPrograms/UnrealSharpBuildTool/...`
     实际构建不使用该 sln。
2. `Managed/UnrealSharp/UnrealSharp/UnrealSharp.sln` 是冗余的单项目 sln；UAT 以目录形式执行 `dotnet build Managed/UnrealSharp`，目录中的 `UnrealSharp.sln` 会被 dotnet 使用，但仓库源码没有显式引用它。
3. `UnrealSharp.AOT.props` 为空；`PackageProject` 明确拒绝 `NativeAOT`；`NATIVE_AOT` 宏没有实际实现。
4. `ExportedFunctionsManager` 在当前仓库中未被调用；实际函数指针解析由 `NativeBinds.TryGetBoundFunction` + 生成的静态构造完成，需确认后删除。
5. `ModuleFactory` 向 `GenerateProject` 传了 `ProjectRoot` 参数，但 `GenerateProject` 不解析 `ProjectRoot`，该参数被忽略。
6. `UnrealSharp.StaticVars` 未加入 `UnrealSharp.Shared.props`，是可选库；用户需手动引用。
7. `BuildToolProcess.WaitForExit()` 没有超时，异常情况下可能挂起构建。
8. `Config/DefaultUnrealSharp.ini` 保留旧 `CSharpForUE` 重定向，属于历史兼容。
9. `UnrealSharp.sln` 与 `Managed/UnrealSharp/UnrealSharp.sln` 的 GUID/项目集合不一致，容易误导 IDE。
10. `UnrealSharp.Core` csproj 的 `NoWarn` 包含 `CS8500`，说明存在指针/泛型警告被压制，迁移时需重新审视。
11. 第 4 个 `.sln` 是 `Source/UnrealSharpManagedGlue/UnrealSharpManagedGlue.sln`，仅包含 Automation 与 UHT 插件项目；前文遗留清单只讨论了根 sln 与 `Managed` 下的两个 sln。
12. 安装版检测存在两个不同标志：UAT 侧用 `Binaries/UnrealSharp/InstalledUnrealSharp.flag`，打包输出用 `UnrealSharpBuild.flag`；文档此前只提到后者。

---

## 五、端到端流程

### 1 冷启动

1. `UnrealSharpCore::StartupModule`（编辑器）：
   - `VerifyCSharpEnvironment()` 找 .NET SDK；
   - `BuildUserSolution()` 通过 UAT 构建用户解决方案；
   - `InitializeManagedRuntime()` 启动 hostfxr；
   - `UCSManager::Initialize()`。
2. `UnrealSharp.Plugins.Main.InitializeUnrealSharp`：
   - 设置工作目录；
   - 保存插件回调、托管回调、Binds 查找函数。
3. `UCSManager::InitialAssemblyLoad`：
   - 扫描 `Binaries/Managed/net10.0/*.LoadOrder.json`；
   - 按 `Priority` 降序加载；
   - `GlueCode`（优先级 100）先于 `UserCode`（优先级 0）。
4. `UCSManagedAssembly::LoadAssembly`：
   - 调用 `PluginLoader.LoadPlugin`；
   - 托管程序集模块初始化器执行；
   - 每个生成类型的 `[ModuleInitializer]` 调用 `RegisterManagedType`；
   - 原生解析 JSON，创建/更新 UClass/UStruct/UEnum/UInterface/UDelegate；
   - 延迟编译，生成属性/函数/CDO；
   - `FUnrealSharpCompilerModule` 重编译受影响的 Blueprint。
5. `UnrealSharpEditorModule` 监听 `UCSManager` 初始化完成后加载 `UnrealSharp.Editor`，注册编辑器回调。
6. `UCSHotReloadSubsystem` 异步加载托管解决方案，开始监听脚本目录。

### 2 引擎绑定生成

1. UBT 运行 UHT，加载 `UnrealSharpManagedGlue`。
2. `PackageExporter` 遍历 UHT 包/类型，按头文件时间戳判断增量。
3. 各 Exporter 生成 `.generated.cs`，写入：
   - 引擎模块：`<Plugin>/Intermediate/UnrealSharp/UHT/<TargetType>/<Module>/`；
   - 项目/插件模块：`<ModuleRoot>/Intermediate/UnrealSharp/UHT/<TargetType>/<Module>/`；
   - 例外：带 `ExtendModule` 扩展的引擎模块会改写到项目 `Intermediate/UnrealSharp/UHT/<TargetType>/<Module>/`。
4. 清理旧文件后，若引擎 Glue 变化且目标是 Editor：通过同进程反射执行 `BuildSolution` 重建 `UnrealSharp.dll`（不是启动 UAT 进程）。
5. `ModuleFactory` 为需要项目级 Glue 的模块生成/更新 `.csproj`；若项目依赖变化或 Glue 变脏且目标是 Editor，执行 `BuildUserGlue`；仅 `AddReferences=true` 时把 Glue DLL 引用写回用户项目。
6. 生成用户解决方案 `Script/Managed<Project>.sln`。
7. 注：`PreprocessorExporter` 生成的 `UE5Rules.Defines.props` 目前主要由 `UnrealSharp.csproj` 导入。

### 3 用户类型注册

1. 用户写 `[UClass] partial class AMyActor : AActor`。
2. `UnrealTypeDiscoveryGenerator` 生成：
   - partial 成员与属性访问器；
   - `NativeTypePtr`、静态构造中的偏移/函数指针；
   - `Invoke_<Function>` 分派方法；
   - `[ModuleInitializer]` 注册类，内含 JSON。
3. 编译成用户 DLL。
4. 运行时 `RegisterManagedType` 把 JSON 交给原生。
5. 原生编译器构造 UClass，注册到包，创建属性/函数/SCS，绑定/静态链接，最后创建延迟 CDO 与最终 CDO（普通编辑器下 CDO/SCS 主要由 Blueprint 编译器完成；Game/StandalonePIE 才由类编译器直接完成）。
6. 原生对象创建时，`ManagedObjectConstructor` 调用托管构造函数，C# 对象与原生对象互相绑定。

### 4 C# → C++ 调用

1. 生成的静态构造解析 `UFunction` 指针、参数大小、参数偏移。
2. 调用时 `stackalloc` 参数缓冲区，`CallInitializeFunctionParams` 初始化。
3. 各 Marshaller 把 C# 值写入偏移。
4. 调用生成包装 `Bind_UObject.CallInvokeNativeFunction` / `CallInvokeNativeFunctionOutParms` / `CallInvokeNativeStaticFunction` / `CallInvokeNativeNetFunction`；其底层原生 binder 是 `Bind_UObject.InvokeNativeFunction*`。
5. 原生侧 `UFunction::Invoke` 或 `ProcessEvent` 执行；处理 out/ref/返回值。
6. 托管侧从缓冲区读回 out/ref/返回值；`finally` 中销毁参数缓冲区。

### 5 C++ → C# 调用

1. 原生函数在创建/静态链接时解析并缓存 `Invoke_<Name>` 的 `MethodHandle`；编辑器下全量重载导致句柄失效时，首次调用前懒更新。
2. 无参函数走 `UCSFunctionBase::InvokeManagedMethod`；有参函数走 `UCSFunction_Params::InvokeManagedMethod_Params`（先复制 Blueprint/ProcessEvent 参数、处理 out/ref），再进入基类调用托管 `InvokeManagedMethod` 回调。
3. 托管 `UnmanagedCallbacks.InvokeManagedMethod`：
   - 从 GCHandle 取方法指针和对象；
   - 调用生成的 `Invoke_<Name>`。
4. 生成的 `Invoke_<Name>`：
   - 从原生参数缓冲区读参数；
   - 调用用户方法或 `_Implementation`；
   - 写回 out/ref/返回值。
5. 异常被捕获并写回字符串，原生转成蓝图脚本异常。

### 6 热重载

1. 文件监听器发现 `.cs` 变化，聚合 0.1 秒。
2. 标记脏文件 → 托管 `IncrementalCompilationManager`。
3. 重新解析语法树、重跑源生成器、更新依赖项目编译引用。
4. 输出新 DLL/PDB，并重新生成 `UserCode.LoadOrder.json`。
5. 尝试 Roslyn EnC：允许普通方法体、属性访问器体；实现中另有受限的方法增删/签名变化分支（具体以源码为准），但构造函数、`[UModule]` 类、特性/泛型/隐藏成员等不可补丁。
6. 非播放会话中补丁失败则完整重载；PIE/SIE 中失败则保留待处理变更并推迟。
7. 完整重载：按依赖顺序卸载旧程序集（仅 collectible）；逆序加载；重新注册类型/重建 CDO；重编译受影响 Blueprint；仅新类型时刷新放置模式；仅有 `ReloadedTypes` 时刷新动作/结构体并 GC。
8. PIE/SIE 中只允许原地补丁；自动模式下推迟到 PIE 结束，`Off` 模式等待手动触发。

### 7 打包

1. 编辑器“Package Project”选择打包目录。
2. UAT `PackageProject`：
   - 清理输出；
   - 发布引擎绑定程序集（自包含，按 RID）；
   - 源码版构建 Glue 并生成 `GlueCode.LoadOrder.json`；安装版复制已有 `GlueCode.LoadOrder.json` 及对应 DLL/PDB；
   - 生成/构建用户解决方案；
   - 生成 `UserCode.LoadOrder.json`；
   - 写 `UnrealSharpBuild.flag`。
3. 运行时按加载顺序清单加载。

### 8 运行时 Glue

1. `UnrealSharpRuntimeGlue` 启动时把 `Script/<Project>.RuntimeGlue` 注册为托管项目。
2. 生成器扫描 AssetManager/GameplayTags/StringTables/CollisionProfile。
3. 写 `.cs` 文件（内容不变则跳过）。
4. 项目被 UAT 构建/加载，用户可直接使用生成的常量类。

---

## 六、跨组件契约

### 1 命名

- 托管命名空间：`UnrealSharp.<ModuleShortName>`。
- C# 类型名保留 UE 前缀：`AActor`、`UObject`、`IInterface`、`FStruct`、`EEnum`。
- 原生 `FCSFieldName`：
  - `SourceName`：C# 名（含前缀）；
  - `EngineName`：UE 名；`FromNativeBase` 直接取原生 `UField::GetFName()`；JSON/注册构造器仅在已知非枚举类型时去掉 `SourceName` 首字符，`Unknown` 与 `Enum` 保留原样；
  - `Namespace`、`AssemblyName`；`FieldType` 是 JSON 键/构造参数，不是存储成员。
- 名称清洗：
  - 属性/参数去掉 `b`、`In` 前缀；
  - 参数转 camelCase；
  - 关键字/数字开头加 `_`；
  - 与同类成员冲突时回退 `EngineName`；
  - 接口函数优先，属性让位为 `K2_`；
  - 函数名去掉 `K2_`/`BP_` 前缀和 `_Implementation` 后缀；
  - 弃用属性去掉 `_DEPRECATED` 后缀。

### 2 反射 JSON

按对象层级划分：

- 类型对象：`FieldName`（含 `SourceName/EngineName/Namespace/AssemblyName/FieldType`）、`Dependencies`、`MetaData`、`Properties`、`Functions`、`ParentClass`、`Interfaces`、`Overrides`、`ComponentOverrides`、`EnumNames`、`ClassFlags`、`Config`。
- 属性对象：`PropertyFlags`、`PropertyType`、`LifetimeCondition`、`ReplicatedUsing`、`InnerType`、`TemplateParameters`、`GetterMethod`、`SetterMethod`。
- 默认组件属性额外有 `DefaultComponent`（托管标记，原生不读取）、`IsRootComponent`、`AttachmentComponent`、`AttachmentSocket`。
- 函数对象：`FunctionFlags`、`ReturnValue`、`Properties`（参数列表）。

### 3 原生/托管 ABI

- 只允许：
  - 基本数值、指针、`NativeBool`（1 字节）；
  - 平凡可拷贝且不过对齐的结构体按值；
  - 其他类型按指针/引用；
  - `UObject*`/`FField*` 指针永远允许。
- `CS_ASSERT_INTEROP_SAFE_TYPE/FUNCTION` 在编译期强制。
- 回调表函数统一 `__stdcall`（非 Windows 定义为空）。
- 字符串：UE `TCHAR` 在所有平台都是 16 位；hostfxr 的 host 字符在 Windows 为 UTF-16、Unix 为 UTF-8。`FString/FText/FName` 的专用路径使用 UTF-16 指针 + 长度；但部分名字查询 bind 仍直接声明 `string`，依赖 .NET 默认编组（Windows ANSI / Unix UTF-8），只保证 ASCII 名称安全。
- 结构体初始化：原生回调字段名 `InitializeStructure`，托管实现为 `UnmanagedCallbacks.InitializeStruct`；托管 `ToNative(buffer)` 写入默认值。

### 4 句柄与生命周期

- 原生 `FGCHandle` 包装托管 `GCHandle`；`AssemblyHandle` 用于在 ALC 中释放强引用。
- `GCHandleUtilities` 以 ALC 为键维护强引用，支持 collectible 卸载；`Dispose`/`Free`/`FreeAssembly` 会清理强引用表，但 `UnmanagedCallbacks.FreeHandle` 只释放 GCHandle，不清理强引用表。
- `UCSManager` 以 `UObject::GetUniqueID()` 为键维护对象句柄；注册 `FUObjectDeleteListener` 在对象销毁时释放。
- 接口包装以 `(ObjectID, InterfaceClassID)` 为键。
- 用户 C# 对象由 `RuntimeHelpers.GetUninitializedObject` 创建，构造函数在原生对象存在后执行；找不到默认构造函数时 `UnrealSharpObject.Create` 返回 `IntPtr.Zero`，原生随后 Fatal。
- CDO 创建延迟，避免构造函数递归；Blueprint 编译器负责后续重实例化。

### 5 加载顺序

- `*.LoadOrder.json`：
  - `Priority`：高者先加载；
  - `Collectible`：是否可卸载；
  - `LoadOrder`：拓扑排序后的程序集名。
- 生成时读取 PE 元数据，按程序集引用建图，检测循环。
- Glue 优先级 100，用户代码 0。
- 运行时 `UCSManager` 按优先级加载；热重载按依赖顺序卸载/逆序加载。

### 6 错误模型

- 托管异常在回调边界捕获，写入 UTF-8/UTF-16 错误缓冲。
- 原生 `UCSFunctionBase::InvokeManagedMethod` 把错误转成 `FBlueprintExceptionInfo`；UE 5.6+ 才根据 `bCrashOnException`（默认 true）在 `FatalError`/`UserRaisedError` 间选择，低版本一律 `FatalError`。
- 初始化失败通过 `FCSInitializationResult` 返回，原生打印 Fatal。
- 热重载失败弹窗/返回错误字符串。

---

## 七、边界情况全集（核对清单）

### 构建/平台

- [x] Editor / Game / Client / Server / UncookedOnly
- [x] UE 5.6 / 5.7 / 5.8 条件编译
- [x] `ForceAsEngineGlue` / `SkipGlueGeneration` / `ExtendModule` / `AdditionalExtensionFolder`
- [x] 源码版 vs 安装版（`UnrealSharpBuild.flag`）
- [x] 自包含 vs 共享 .NET；`DOTNET_ROOT`、PATH、bundled、Linux well-known、shim
- [x] Win64 / Mac / Linux / LinuxArm64；X64 / Arm64
- [x] `global.json`、SDK 版本、`net10.0` / `netstandard2.0`
- [x] 输出目录、`UseDefaultOutputPath`、launchSettings
- [x] 循环程序集依赖、缺失程序集、加载顺序
- [x] 增量 Glue：头文件时间戳、旧文件清理、引擎 Glue 迁移
- [x] UHT 并行会话锁

### 类型/命名

- [x] A/U/I/F/E 前缀
- [x] `b`/`In` 前缀、关键字、数字开头、冲突、接口函数、`K2_`/`BP_`、`_Implementation`、`_DEPRECATED`
- [x] 命名空间支持开/关；全局包名冲突
- [x] `ScriptName`/`ScriptMethod`/`DisplayName` 元数据
- [x] 抽象类只能用 `ClassFlags.Abstract`
- [x] UEnum 必须 byte
- [x] UProperty 在类中必须是属性
- [x] UInterface 属性/参数必须是 `[UInterface]`
- [x] 静态 UFunction lambda 禁止
- [x] DefaultComponent 必须是 UActorComponent 且有 setter
- [x] 原生交错签名禁止 bool/char

### 属性/结构体/容器

- [x] Bool 位域
- [x] Enum underlying type
- [x] Blittable / 原生可拷贝 / 手写结构体
- [x] 过对齐类型只能按指针
- [x] `TObjectPtr` / `UObjectWrapper`
- [x] Soft/Weak/SubclassOf/Interface/FieldPath
- [x] Array 参数按引用传递
- [x] Map key 必须可哈希
- [x] Optional 仅 UE 5.6+
- [x] 容器只读/拷贝/可观察
- [x] 字符串空值/UTF-16/终止符/UTF8
- [x] 结构体默认值、构造器、运算符、析构
- [x] 自定义 getter/setter 属性 → `TCSGetterSetterProperty`

### 函数/委托/复制

- [x] 普通/静态/网络/BlueprintEvent/Native
- [x] Out/Ref/返回值/默认值
- [x] 自定义结构体参数特化
- [x] 单播/多播/稀疏委托
- [x] 委托目标必须是 UObject
- [x] BlueprintAssignable/RepNotify/LifetimeCondition
- [x] 非 Actor UObject 复制（`UCSReplicatedObject`）
- [x] 网络 callspace / remote function

### 对象/生命周期

- [x] CDO 延迟创建
- [x] 骨架类 / 生成类 / PIE 复制
- [x] Blueprint 子类 / 重新实例化
- [x] 接口包装
- [x] UObject 删除监听 / UniqueID 复用
- [x] ALC 卸载 / 调试器持有引用
- [x] 世界上下文栈
- [x] 子系统激活/反激活
- [x] DeveloperSettings 注册
- [x] CheatManager 扩展
- [x] GameplayTag 注册/卸载

### 默认组件/SCS

- [x] 根组件/多根/无根
- [x] 附件组件/插槽
- [x] 原生父组件
- [x] 继承组件/模板组件
- [x] 默认场景根替换
- [x] 组件类变化

### 热重载

- [x] 项目自启动/上次完整重载后的首次修改必须完整重载
- [x] EnC 限制（构造函数/模块类/特性/泛型/隐藏成员等）
- [x] PIE/SIE 中只能原地补丁
- [x] 删除/新增文件
- [x] RuntimeGlue 变更延迟
- [x] 编译失败/弹窗
- [x] 新类型检测/放置模式刷新
- [x] 结构体刷新/蓝图动作刷新/Dependent Blueprint 重编译

### 异步

- [x] Task / Task<T> / ValueTask / ValueTask<T> / void
- [x] CancellationToken 移除
- [x] 静态/实例工厂
- [x] DefaultToSelf
- [x] 异常/取消/失败/完成
- [x] PIE 结束取消
- [x] 卸载前等待活动任务
- [x] 世界上下文失效

---

## 八、自检与覆盖说明

- 已覆盖 8 个 UE 模块、15 个托管库项目（含 2 个测试项目）、2 个构建/工具项目、4 个 `.sln`、`Build/Scripts` 28 个文件（27 个 `.cs` + 1 个 `.csproj`）、4 个配置文件、7 个模板文件、4 个图标资源。
- 数量口径：55 个原生 Binds 仅指 `Source/UnrealSharpCore/Private/Binds` 的 `.cpp`；52 个托管 Binds 镜像 = `UnrealSharp/Interop` 45 + `UnrealSharp.Core/Interop` 7，全 `Managed` 下 `Bind_*.cs` 共 56；原生 `Private/Extensions` 29 个 `.cpp`、`Public/Extensions` 34 个文件（合计 63）；26 个 `Managed/.../CoreUObject` 手写扩展；58 个 `Managed/UnrealSharp/UnrealSharp/Extensions` 文件。
- 已核对所有跨层数据契约：命名、JSON schema、C ABI、GCHandle、加载顺序、错误模型。
- 已核对所有主要边界：Editor/Game、UE 5.6–5.8、源码/安装、自包含/共享运行时、PIE/热重载、CDO/骨架类/Blueprint 子类、默认组件/SCS、容器/字符串/委托/异步；UE 5.6–5.8 条件编译已核对构建/工具层与编辑器层，异步/编译器/RuntimeGlue 模块未发现版本分支。
- 已标注不建议继承的历史遗留：根 sln 缺失项目、冗余 sln、空 AOT、未使用 `ExportedFunctionsManager`、被忽略的 `ProjectRoot` 参数、可选 StaticVars。
- 本文档只做源码分析，未修改任何源码文件。
