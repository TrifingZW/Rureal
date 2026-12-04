# Rureal 与 UnrealSharp 整体组成对比

> 分析对象：`Rureal` 当前仓库快照 `a438769`  
> 对比基线：`UnrealSharp` 组件分析文档，源码快照 `a7bdb8d1`  
> 文档目的：回答“整体组成 Rureal 和 UnrealSharp 是否有所不同”，并在组件粒度给出完整映射、结构性差异、边界情况与证据索引。  
> 分析口径：UnrealSharp 侧数据来自现有 `UnrealSharp-Component-Analysis.zh-CN.md`；Rureal 侧按当前仓库的 `.uplugin`、`Source/`、`Rust/`、`Build/`、`Templates/` 及关键 C++/Rust 实现逐项核对。  
> 路径约定：下文路径除特别说明外，均相对 `Rureal` 仓库根目录。

---

## 一、结论先行

**是，Rureal 与 UnrealSharp 的整体组成有实质性不同。**

但这种不同不是“能力模型不同”，而是**同一套能力蓝图换了一套运行时与工具链来实现**：

- **相同的是能力分层与领域模型**：都以 UE 反射为总线，都支持脚本类派生引擎类、Blueprint 再派生脚本类，都覆盖结构体/枚举/接口/委托、默认组件、复制/RPC、异步、编辑器集成和热重载。
- **不同的是实现组成**：UnrealSharp 是 **C++ 宿主 + .NET/CLR 托管运行时 + C#/Roslyn/UHT 工具链**；Rureal 是 **C++ 宿主 + Rust cdylib 原生运行时 + Cargo/UHT JSON/Rust 宏工具链**。

用一句话概括：

> **Rureal 保留了 UnrealSharp 的“能力骨架”，但把托管运行时层整体替换为 Rust 原生运行时，并因此重写了互操作、代码生成、构建、加载和热重载五条链路。**

因此更准确的说法是：**Rureal 与 UnrealSharp 是“同构的能力分层、异构的实现组成”。**

---

## 二、结构性差异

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

## 三、Rureal 保留的 UnrealSharp 能力骨架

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

## 四、边界情况与薄弱点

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

## 五、最终判断

**整体组成确实不同，而且差异是结构性的，不是改名或换语言语法那么简单。**

可以这样记：

- **UnrealSharp**：C++ 宿主 + 共享 CLR + C# 程序集 + Roslyn/UHT 生成 C# + ALC/EnC 热重载。
- **Rureal**：C++ 宿主 + 每模块静态链接的 Rust 运行时 + Rust cdylib + UHT JSON/Rust codegen/过程宏 + Cargo/xtask + dylib 完全重载。

两者在“能力清单”上高度对应，在“组件实现和跨层契约”上明显不同。Rureal 不是 UnrealSharp 的逐行移植，而是以 UnrealSharp 为能力基线、以 gdext 为 API 风格参考，重新实现的一套 Rust 原生脚本方案。

---
