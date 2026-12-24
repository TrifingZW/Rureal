[English](README.md) | 简体中文

<!-- PROJECT LOGO -->
<br />
<div align="center">
  <a href="https://github.com/TrifingZW/Rureal">
    <img src="Resources/Icon.png" alt="Logo" width="128" height="128">
  </a>

  <h1 align="center">Rureal</h1>
</div>

# 关于

Rureal 是一个面向 Unreal Engine 5 的 Rust 脚本方案。它希望在不侵入引擎内部实现的前提下，让 Rust 站到 C++ 与蓝图之间：既保留引擎反射、蓝图和资源系统的能力，又提供接近现代 Rust 生态的开发体验。

## 哲学

Rureal 以 [UnrealSharp](https://github.com/UnrealSharp/UnrealSharp)（Unreal 侧的 C# 脚本方案）作为能力基线，以 [gdext](https://github.com/godot-rust/gdext)（Godot 的 Rust 绑定）作为 API 人体工程学参考。它不试图逐行复刻某一种既有实现，而是把托管运行时的成熟能力，翻译为适合 Rust 所有权模型的原生机制。

## 特性

Rureal 以脚本类型为中心组织能力。

项目进度与排期统一以[路线图](Docs/Roadmap.zh-CN.md)为准。

- **脚本类型**：支持从引擎类派生脚本类，并允许蓝图继续派生。Rust 类直接继承 Rust 类另有[限制](#限制)。脚本类可以声明属性、函数、默认组件、组件覆盖、复制规则、远程调用和生命周期行为，设计者可以在蓝图层调整默认值与组件配置。
- **反射契约**：支持脚本结构体、枚举、接口和委托。结构体可用于字段级同步和按值调用；枚举可进入属性与函数签名；接口和委托可用于蓝图与 Rust 之间的契约表达。类型在编译期生成描述符，在模块加载时注册到引擎反射系统。
- **引擎调用**：支持引擎函数的反射调用。调用参数通过参数帧编组，对象、字符串、容器、结构体和基础数值按各自的安全路径读写；调用结果与输出参数回填到 Rust 值。函数布局按需解析，脚本无需在编译期绑定具体引擎符号。
- **值模型**：支持常用容器、可选值、对象引用、类引用、软引用、弱引用和懒引用。对象引用区分拥有与非拥有语义；软引用可按路径解析；容器与可选值通过统一的路径访问模型处理。
- **调度与生命周期**：支持异步动作、延迟、计时器、静态变量和游戏线程调度。异步加载通过引擎流式加载系统完成，世界清理和模块卸载会回收相关回调与载荷，避免跨动态库边界悬挂。脚本任务由宿主跟踪；模块卸载会拒绝新任务、销毁排队载荷，并等待已开始的后台任务完成后再释放动态库。
- **编辑器集成**：脚本类可参与蓝图编译，资产可打开对应脚本源码，类型和模块可通过向导创建，热重载可重新构建并加载脚本模块，诊断命令可转储脚本类型与宿主绑定。
- **构建工具链**：引擎反射元数据导出、Rust 绑定生成、脚本模块构建与投放、按目标类型和构建配置选择运行档位。可选的编辑器快照可生成主资产、Gameplay Tags、资产型 String Tables 和碰撞通道及配置的 Rust 标识。Cargo 读取快照时无需启动引擎；生成的标识只描述快照内容，不保证任意内容已进入 Cook。生成结果不应进入源码版本库。
- **验证体系**涵盖 Rust 单元测试、宏与类型系统测试、编辑器自动化、蓝图与 PIE 冒烟测试及调用栈基准。只读发布契约检查与三轮复核用于核验声明、已追踪产物和冻结证据。目标认证需单独进行。结论仅适用于实际测试的修订、目标和用例。[类型安全基准](Docs/Type-Safety-Benchmarks.zh-CN.md)记录了历史测量结果。

## 行为

1. **构建阶段**：UBT/UHT 运行 `RurealGlue` 导出器，按模块写出反射快照。`<Project>/Rust/` 下存在脚本模块时，插件的构建后步骤会发现全部模块，读取快照、生成绑定，并逐个构建和投放各模块的动态库及清单。每个模块是独立的 crate 目录（可以是独立 package，也可以属于自身 workspace）。外部脚本 crate 可在导出后单独投放。
2. **加载阶段**：宿主从目标运行目录选择 `<module>.<Configuration>.<TargetType>.RurealLoad.json`。正常加载要求投放清单为 schema 2，模块、目标名与类型、配置、平台、架构、Rust 目标三元组及 profile 均匹配。完整的 `RurealLoadOrder.json` 可为已选模块排序；否则按依赖顺序加载，每批就绪模块按优先级和名称排序。各模块在入口登记枚举、结构体、委托、接口和脚本类。结构体按依赖重试，排队的脚本类在引擎初始化后先编译父类。`Saved/Rureal/Startup.txt` 记录待处理和失败的类计数，不能证明实例已挂接。
3. **运行阶段**：脚本调用从对象进入 Rust 实例。调用前后按需同步脚本属性；引擎函数通过反射参数帧执行，输出参数与返回值回填。脚本 panic 在动态库边界被捕获并上报，不会穿透到引擎调用栈。对象销毁、世界清理和模块卸载会按各自的边界回收实例、引用、计时器、延迟任务和异步载荷。
4. **编辑器阶段**：脚本类参与蓝图编译与父类解析；资产动作、源码导航、类型与模块向导和插件模板把脚本开发接入既有编辑器工作流。热重载由编辑器显式触发并重新构建、加载模块；PIE 进行中或存在存活脚本实例时，请求会被拒绝并列出阻塞对象，以避免把旧动态库中的 Rust 状态迁移到新库。
5. **调度**：脚本执行保持在游戏线程；异步加载、计时器和延迟任务通过宿主调度回到游戏线程。对象引用以“索引加序列号”表达，弱引用解析时校验序列号；实例存储使用占用计数，使销毁期间的活跃访问可以安全完成。

## 布局

Rureal 安装后会同时占用插件自身目录与项目级的脚本、构建和缓存目录。

```text
<Project>/
├─ Plugins/Rureal/         插件本体
├─ Rust/                   项目级 Rust 脚本模块（每个模块一个独立 crate）
├─ Binaries/Rust/          按平台和架构投放的脚本动态库与加载清单
├─ Intermediate/Rureal/    反射快照、生成 C++ 胶水与可选内容快照
└─ Saved/                  日志、缓存与基准输出
```

每个模块是位于 `<Project>/Rust/<Module>/Cargo.toml` 的独立 crate 目录；发现时以 `[package] name` 作为运行时模块名。模块名与目录使用 `my-module` 这样的 kebab-case（Cargo 会将 Rust crate 标识符与动态库文件名规范化为 `my_module`；已有的下划线名称仍然兼容）。模块可以是独立 package，可以属于可选 workspace，也可以通过 `[package.metadata.rureal]` 声明运行时 `dependencies`、`unloadable` 与 `priority`。由模块发现投放的清单会标记为项目受管：全量项目投放（`--all` 或默认选择）会清理已从 `<Project>/Rust/` 消失的受管模块清单、无引用动态库及收据条目，同时保留以 `--manifest` 投放的独立/插件 crate 以及其他目标身份的产物。

目标绑定工作区记录在 `<Project>/Intermediate/Rureal/Bindings/`，其中 `RurealBindings.json` 保存完整目标身份、快照哈希（`snapshotHash`）、ABI 指纹（`abiFingerprint`）以及全部受管文件（含 `bindings/src/abi.rs`）的 SHA-256 清单。迁移后的脚本清单显式依赖门面：`ue = { package = "rureal-bindings", path = "../../Intermediate/Rureal/Bindings/bindings" }`，入口使用 `#[entry(bindings = ue)]`；`stage` 在投放前校验已准备工作区的文件清单、目标身份与期望 ABI 指纹。仍指向插件 `rureal-engine` 的旧清单必须显式迁移依赖；仅添加 `pub use` 重导出无法修复 Cargo 路径。`cargo xtask migrate` 提供只读迁移检查，`--diff` 打印可审阅差异且默认不改写用户文件。门面重导出版本常量、`ue::fastpath`（`ActorHandle` 与 Actor 读取函数）和模块；类型通过规范路径 `ue::<module>::<Type>` 访问。P6 在确认生产、模板、夹具与示例均无迁移依赖后移除了过渡期根级别名；`RurealBindings.json` 继续记录根级名称冲突诊断（`rootAliases.conflicts`）与迁移路径，不做猜测。默认且唯一受支持的构建链生成并校验目标工作区、写出 C++ 胶水；P6 移除了 `cargo xtask generate --legacy`、单文件 `generated.rs` 渲染入口、`OUT_DIR/generated.rs` 引入与 `target/rureal/generated.rs` 检查副本。无参数 `#[entry]` 默认使用 `ue` 门面。

插件本体内部按职责划分：

- 宿主与运行时：对象生命周期、反射注册、参数编组、模块加载。
- 绑定与扩展：对象引用、容器、字符串、数学类型和引擎能力封装。
- 编辑器集成：蓝图编译、资产动作、源码导航、热重载、向导与诊断。
- Rust 工作区：运行时核心、过程宏、代码生成器、引擎绑定与构建工具。
- 模板与资源：插件模板、图标与插件内容。
- 构建自动化：面向 Unreal 构建与打包流程的脚本源码。

构建自动化源码属于插件源码；其编译产物和中间记录属于生成物。生成物不应进入版本库，清理后可由标准构建重新产生。`Build/Scripts/` 下的发布契约与复核入口只读取源码和证据，不构建、不投放，也不认证目标。

## ABI 与反射快照升级

| 版本线 | 当前值 | 用途 |
|---|---|---|
| `host-abi` | `6` | 宿主表与 DLL 握手 |
| `class-abi` | `24` | 脚本类描述符 |
| `type-abi` | `9` | 枚举、结构体、接口与委托描述符 |
| `reflection-schema` | `5` | UHT JSON 的 `schemaVersion` |
| `reflection-ir` | `4` | 每个反射分片独立必填的 `irVersion` |

**绑定工作区契约。** 目标工作区在 `RurealBindings.json` 中记录完整身份、快照哈希（`snapshotHash`）、ABI 指纹（`abiFingerprint`）与受管文件摘要；`bindings/src/abi.rs` 保存版本常量与 NUL 结尾的指纹字节，脚本入口宏在每个 cdylib 中恰好导出一次 `rureal_generated_abi_fingerprint`，`ue::fastpath` 提供 `ActorHandle` 与 Actor 读取函数的门面重导出。投放与自动化检查在投放前校验工作区文件清单、目标身份与 `bindings/src/abi.rs`；索引中的 `rootAliases.conflicts` 记录根级名称冲突诊断与迁移路径，根级类型别名已在 P6 移除。

**生成 C++ 胶水与 ABI 指纹。** `rureal-codegen` 将模块胶水写到 `Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl`，并写出目标聚合文件 `Intermediate/Rureal/Generated/<Target>/RurealGeneratedGlue.inl`（非标准反射目录使用 `<reflectionDir>/Generated/`；`[A-Za-z0-9_-]` 之外的路径组件按 `%XX` 编码）。固定的 `Source/Rureal/Private/RsGeneratedGlue.cpp` 与 `Source/Rureal/Public/Interop/RsGeneratedGlue.h` 在生成物存在时包含聚合文件，并暴露 `Rureal::Generated::HasGeneratedGlue()` / `GetGeneratedAbiFingerprint()`。生成的 Rust 绑定嵌入 `RUREAL_ABI_FINGERPRINT` 以及 codegen、schema、IR、宿主 ABI 与描述符 ABI 版本常量，并导出 `rureal_generated_abi_fingerprint`（NUL 结尾的静态 `sha256:` 字符串）；C++ 胶水定义 `RurealGeneratedAbiFingerprint`、模块/聚合共享版本常量，并在提供 `RUREAL_EXPECTED_ABI_FINGERPRINT`、`RUREAL_EXPECTED_HOST_ABI_VERSION`、`RUREAL_EXPECTED_CLASS_ABI_VERSION`、`RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION` 时以 `static_assert` 校验。指纹是对规范化 schema/IR 版本、引擎身份、类型与布局证明、外部声明、能力清单、宿主/类型 ABI 及 codegen 版本计算的 `sha256:` 摘要；快照自带 `abiFingerprint` 不一致时以 `abi_fingerprint_mismatch` 拒绝，不支持的 schema/IR 版本（包括 schema v2 / IR v1）以 `incompatible_version` 拒绝并给出迁移提示，不再保留 legacy 转换回退。宿主加载模块时先校验 `rureal_abi_version`（ABI 6），随后在宿主自身含生成胶水时用 `Rureal::Generated::GetGeneratedAbiFingerprint()` 比较模块导出；缺失/空导出或不一致会在进入模块前拒绝加载，宿主无生成胶水时记录并走旧路径。描述符注册校验 ABI/尺寸，类型/成员句柄注册通过 `FRsHandleRegistry` 维护反射世代。

**宿主、导出器和所有脚本 crate 必须一起升级。** 遇到 `ABI mismatch` 或 `descriptor ABI/size mismatch` 要重建并重新投放，不能只给 DLL 改名。遇到 `incompatible reflection snapshot` 要用同版 `RurealGlue` 重新导出；生产输入不接受 schema v1 或缺少当前 IR 的 v2。不要手改版本号。投放清单格式、绑定键版本和能力位均独立于上表。

保留的过渡入口连同稳定键、当前状态、期限、所需证据与唯一替代入口列在 [ABI 契约的发布检查](Docs/Abi-Contract.zh-CN.md#发布检查)中；当前过渡表已为空，已完成的 `ir-legacy-schema-v2`、`core-legacy-conversion-api`、`objectptr-raw`、`path-hot-path` 与 `bind-rsscript-per-kind-exports` 不再列出，预检会拒绝重新引入任何已退役过渡行或 legacy per-kind 绑定。它们不构成第二套版本声明。

1. **停用并备份。** 关闭编辑器、游戏、watch/热重载和构建进程。备份源码、Cargo 清单与锁文件、资产、配置和回滚集。**投放前**逐目标记录平台、架构、配置、feature、模块依赖和卸载策略；`stage` 可能继承清单元数据并移除同包无身份旧清单 `<module>.RurealLoad.json`。
2. **隔离失效产物。** 首选全新工作副本和独立 Cargo 目标目录。原地迁移时，只将确认归属的产物移出构建和加载路径：项目 `Intermediate/Rureal/Reflection/` 下的 `*.rureal.json` 分片及配套的 `RurealSchema.json`（如有）、相关 UE 宿主/导出器中间物与收据，以及 `Intermediate/Rureal/Bindings/` 中本目标的受管文件。旧 `OUT_DIR/generated.rs` 绑定与 `target/rureal/generated.rs` 检视副本已在 P6 移除、不再产生。核对 `RUREAL_REFLECTION_DIR`、`CARGO_TARGET_DIR` 覆盖值。将 `Binaries/Rust/<Platform>/` 中失效的清单、顺序文件、库与相关收据**成组隔离**；不要整目录清空，保留其它目标、用户文件及仍被引用的库。
3. **逐个重建 UE 目标。** 用 UBT/UHT 重建插件和目标，确保 Cargo 消费前确实发生了本轮导出。共享目录时本目标完成投放后再切换，或使用隔离工作区。`stage` 优先使用显式的 `RUREAL_REFLECTION_DIR`；否则若存在 `Reflection/Targets/`，必须提供其中对应目标的 `RurealSchema.json`，不能退回共享根目录的散片。例如先重建 `MyGameEditor` / Editor / Development，再分别重建 `MyGame` / Game 的 Development 和 Shipping。不能把 Editor 分片或库用于发行包。用到可选内容快照时另行重新导出。
4. **生成、构建、投放。** `<Project>/Rust/` 下存在脚本模块时，插件构建后步骤调用 `cargo xtask stage --all` 发现并投放全部模块（可用 `--module <name>` 或 `--package <name>` 选择子集）。UHT 调用 `cargo xtask generate` 生成并校验 `Intermediate/Rureal/Bindings/` 下的目标绑定工作区和 C++ 胶水；不再存在单文件 `generated.rs` 或 `OUT_DIR` 生成路径。未被该步骤投放的独立 crate 在导出后从**插件的 `Rust/` 目录**执行下例，路径和全部目标参数替换为本次实际构建身份：

   ```text
   cargo xtask stage --project "D:/Projects/MyGame" --manifest "D:/Projects/MyGame/Plugins/MyScripts/Rust/MyScripts/Cargo.toml" --versioned --target MyGameEditor --target-type Editor --configuration Development --platform Win64 --architecture x64
   ```

   UE 5.8 构建后步骤传递 `--ubt-metadata`；手动投放填实际目标架构，不能按构建机猜测。传入 `--target-triple` 时必须匹配。按需恢复 `--features`、可重复的 `--dependency` 和 `--not-unloadable`/`--unloadable`。使用 `--load-order` 时，在该身份最后一次投放时指定；`RurealLoadOrder.json` 在同一运行目录共享。
5. **核对后再回收。** 将 `<module>.<Configuration>.<TargetType>.RurealLoad.json` 的身份、分片与库哈希、依赖和库路径与实际产物、`.target` 及 `TargetMetadata.json` 对照。Game 重新 Cook/Package。逐目标冷启动，核对日志中的实际加载、注册和 `Saved/Rureal/Startup.txt`。所有清单、顺序文件、收据、暂存包及回滚集不再需要旧版本后，才回收失效产物。失败时整套回滚，不单独换库。

**逐目标重新投放。** `stage` 可从可解析的旧清单继承迁移设置，但宿主不会回退加载无身份清单。遇到旧清单、身份不全或目标不符，先隔离受影响的文件集，再按实际目标用 `stage --versioned` 重新投放模块及依赖。不要改名或复制其它目标的清单，也不要复用其加载顺序。目标名不同但配置和目标类型后缀相同时，应隔离投放目录。

`Binaries/Rust/` 下，x64 使用 `Win64/`、`Mac/` 或 `Linux/`；ARM64 使用 `Win64/arm64/`、`Mac/arm64/` 或独立 UE 平台 `LinuxArm64/`。一次构建只选一种架构。这些是[投放路径约定](Build/Scripts/Win64ReleasePipelineEvidence.md)，不是新增认证目标。

在插件根目录运行 `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` 仅做源码和 Git 索引的只读检查，**不等于发布验收**。成功时只输出一条 `Release declarations:` 摘要和 `Source/index precheck only` 提示；版本不符或缺少输入就直接失败。另见[发布检查](Docs/Abi-Contract.zh-CN.md#发布检查)与 [Win64 证据流水线](Build/Scripts/Win64ReleasePipelineEvidence.md)。

发布复核是独立的证据步骤。[`Test-RurealReleaseReview.ps1`](Build/Scripts/Test-RurealReleaseReview.ps1) 从同一个冻结的 M5-05 流水线目录关联三轮：UHT 或宏声明到生成代码及宿主编组、真实 UE 行为失败到诊断与回滚、全清理构建到目标快照、ABI/描述符定义、Cargo 产物和打包清单。它还要求预期工作树与实际工作树路径集合一致、三轮对照差集条目都有带哈希的去向文件，并为已退役路径和临时开关提供移除证据。读取器只打开文件，不启动 Unreal、不运行 Cargo、不清理目录，也不执行报告里记录的命令。合成正反例与 `release-review.json` 的具体布局见[对齐快照](Docs/Interop-Alignment.zh-CN.md)。关联成立不等于 G3 或发布通过，不把目标提升为 `Passed`，也不更新路线图复选框。

## 限制

Rureal 仍在成长阶段，当前不适合被描述为 UnrealSharp 或 C++ 的完整替代品。

- **类型与调用**：生成绑定包括普通原生实例与静态调用、枚举/flags、属性访问器、已证结构体、常用容器和类型化单播、多播、稀疏委托。部分非嵌套数组、Map、Set 有委托输入及单播输出和返回的源码路径；这里的生成委托容器路径中，Map 键和 Set 元素限于受支持的整数类型；标量/字符串 InOut 和对象/类/接口参数仍须按签名判断。普通脚本函数可返回单值、数组、Map、Set，Optional 容器仍走出参。`FText` 保留显示文本、命名空间、键和源字符串。不支持的委托元素、浮点 Map 键、嵌套容器帧及前向调用的 Optional/Weak/Lazy 槽按成员隔离并记录原因码。
- **脚本继承**：新 `#[uclass]` 分片置 `DeclaredInstanceState`（`1 << 1`）。同 ABI 的旧分片未置位时仍可独立使用，不能作为 Rust 继承链的父层或子层，须一起重建父子模块。每层都要有成对的创建与销毁回调；Rust 父类必须是直接、已登记的原类。蓝图可继续派生，但不能夹在两层 Rust 之间。禁止遮蔽继承的属性或普通方法、覆盖 RPC；只允许覆盖反射签名匹配且可重写的事件。
- **挂接与父调用**：同一存活 UObject ID 上，宿主从基类到派生类逐层创建独立 Rust 值，全链成功才发布挂接，逆序清理。方法借用其声明层的状态。实例分派期间，`invoke_parent` 在同一接收者上从当前声明类的父类向上查找，只能调用无参、无返回的 Rust 实例方法或已反射的原生蓝图事件，不能调用任意 C++ 虚函数。
- **RPC**：脚本 Server、Client、NetMulticast 方法通过生成的 `T::rpc_<方法名>(&target, ...) -> bool` 发送；直接调用 Rust 方法体不发包。输入限于可编码的标量、字符串/名称、枚举、受检对象/类/接口引用及部分扁平 `RsArray`，不接受可变参数、出参或同步返回值。`InvokeRpc` 经 `ProcessEvent` 按 callspace 分派，`true` 仅表示宿主分派，不代表远端收到或校验通过。前向调用 UE RPC 仍要求合规的原生签名；结果另发响应 RPC。
- **自定义复制**：仅直接继承原生 `/Script/Rureal.RsReplicationActor` 的脚本类可声明 `custom_replication`。实现无副作用的 `fn custom_replication_state(&self) -> u32`，第 0–31 位按声明顺序只计 `#[uproperty(replicated, lifetime = "Custom")]` 字段，按实例而非按连接查询。原生 `URurealReplicatedObject` 基类提供 `DestroyObject`、`DestroyOnRemotePeers` 和 `TearOffOnRemotePeers`；远端变体要求服务器权威和已登记子对象，并会移除本端登记。见[复制夹具说明](Build/Scripts/Win64ReplicationFixture.zh-CN.md)。
- **特殊 thunk**：原始 `CustomThunk` 和通配节点仍不进入普通帧。`RsTypedThunkLibrary` 提供七个具体入口：`ArrayAddInt`、`ArrayAddUniqueInt`、`ArrayAddUniqueString`、`ArrayFindInt`、`ArrayRemoveItemInt`、`MapFindIntString`、`SetContainsInt`。不推断任意引脚类型，也不改写原调用。
- **FieldNotify**：动态类仍不能声明 `INotifyFieldValueChanged`，也不能把生成属性标为 `FieldNotify`。订阅的是独立的 `URsFieldNotifyAdapter`；每个适配器绑定一个蓝图可见、可写、非复制的脚本字段（`int32`、`int64`、`bool`、`FString` 或 `FName`）。只有 `int32` 另可走匹配的脚本 getter/setter 对。适配器写入并确认值变化后才通知，不拦截其它写入。
- **结构体布局**：结构体镜像只覆盖经过验证的定长值类型。含引用、容器、位域或隐藏布局的结构体不会被按字节镜像，以避免内存错位；脚本结构体字段使用精确整数路径，不再经过 `f64` 中转。部分常用引擎能力仍需手写适配器。
- **热重载**：没有托管运行时级别的原地补丁能力。PIE 进行中或存在存活脚本实例时，重载会被拒绝并列出阻塞对象；标记为不可卸载的模块会阻止热重载；后台任务必须在模块释放前排空。这是安全取舍，不是完整的即时热更新。
- **平台支持**仅限 Windows x64。Mac、Linux、LinuxArm64 和 Arm64 均为 `OutOfScope`。Editor Shipping 因引擎限制标为 `Unsupported`。Win64 Client 和 Server 因安装版引擎分发限制标为 `Unsupported`。Editor Cook 和 Package 均为 `NotApplicable`。UE 5.8 的 Win64 历史验证记录覆盖 Editor Development、Game Development 和 Game Shipping。
- **模块与打包**：运行时依赖在加载清单中声明，由宿主排序，不能直接从 Cargo 依赖推断。既有 Game 夹具覆盖构建、Cook、Package 及打包后冷启动；每次发布仍需重新取证。Editor 不是打包目标，其 Cook/Package 为 `NotApplicable`。
- **帧复用**：默认关闭。启动前显式设置 `RUREAL_FRAME_REUSE=1` 才启用有界布局与计划缓存及符合条件的小帧存储复用。帧 ID 不复用。缓存命中不代表性能提升，见[采样说明](Build/Scripts/MeasureBenchmark.zh-CN.md)。
- **Actor 读取**：生成调用不按方法名自动选快路。`fastpath::read_actor` 使用带序列号的 ID，默认走 `Reflected`。UE 5.8 可选直绑 v2 仅限位置、旋转、缩放和速度。`DirectOnly` 不回退；`PreferDirect` 仅在缺少直绑键或派发前明确不适用时，才可转到等价的受检反射入口。失败或代际变化不得重试。旧 ABI 6 指针键仅供存量 DLL 调用，地址不能证明此前未被复用。
- **版本耦合**：Rureal 与引擎版本、反射元数据和动态库 ABI 存在耦合。升级引擎或改变构建配置时，需要重新生成反射与绑定，并重新验证脚本模块。
- **工具链**：诊断、代码生成测试和编辑器反馈仍在补齐。当前能力适合验证方向、开发原型和受控项目，不应被理解为已经具备成熟产品的全部边界。

## 来源与致谢

Rureal 的能力边界来自 [UnrealSharp](https://github.com/UnrealSharp/UnrealSharp)。它提供了一个成熟的 C# 方案作为参照：如何用反射暴露引擎类型，如何组织脚本类与用户类型，如何把编译、生成、编辑器集成和打包串成一条工程链路。Rureal 研究这些领域模型，并以 Rust 的方式独立实现对应能力，而不是复制其托管运行时。

Rureal 的 API 人体工程学来自 [gdext](https://github.com/godot-rust/gdext)。它展示了 Rust 绑定可以如何尊重所有权、借用和错误边界，如何用自然的 Rust 表达方式承载引擎对象、容器和值类型。Rureal 借鉴这些设计取舍，但不把面向对象的 C# 习惯直接翻译成 Rust。

Rureal 自身采用 MIT 或 Apache-2.0 双许可。UnrealSharp 采用 MIT 许可，gdext 采用 MPL-2.0 许可。当前 Rureal 仅参考二者的公开领域模型、API 设计与工程取舍，不包含二者的源码；若未来引入或修改其源码，相关文件将继续保留原许可与版权声明，并单独列出第三方声明。

> [!IMPORTANT]
>
> 感谢 UnrealSharp 与 gdext 的维护者和贡献者，感谢 Unreal Engine 与 Rust 社区，以及所有提出问题、提交代码、分享经验的人。开源社区的每一份馈赠，都让这个项目得以继续。

## 参与贡献

欢迎参与改进。功能建议、问题反馈与代码改动都可以通过 Issue 或 Pull Request 提出；参与前请阅读仓库的 [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md)。

1. 复刻（Fork）本仓库
2. 创建功能分支（`git checkout -b feature/your-feature`）
3. 提交改动（`git commit -m 'Add your feature'`）
4. 推送分支（`git push origin feature/your-feature`）
5. 发起 Pull Request

如果只是想提出建议，也可以直接创建带 `enhancement` 标签的 Issue。

### 贡献者

<a href="https://github.com/TrifingZW/Rureal/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=TrifingZW/Rureal" alt="贡献者" />
</a>

## 许可

本项目采用双许可，可在 MIT 与 Apache-2.0 之间选择。仓库根目录的 [`LICENSE-MIT`](LICENSE-MIT) 与 [`LICENSE-APACHE`](LICENSE-APACHE) 分别为对应许可文本；`Rust/Cargo.toml` 中的工作区声明为 `MIT OR Apache-2.0`。

## 联系

维护者：TrifingZW

- 邮箱：<TrifingZW@gmail.com>
- 仓库：[https://github.com/TrifingZW/Rureal](https://github.com/TrifingZW/Rureal)
- 问题反馈：优先使用仓库的 Issues
