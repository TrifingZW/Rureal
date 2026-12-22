# Rureal 后续施工文档（最小干净跑通之后，历史记录）

> 本文为历史记录，原排期、勾选状态和命令仅供追溯。当前项目进度与开发顺序统一见 [开发路线](../Roadmap.zh-CN.md)。

> 原用途：当时的施工依据，2026-12-21 经源码、日志、文档与只读契约预检交叉核对。
> 适用范围：`Plugins/Rureal`（Rureal 插件）与 `RurealExample`（载体工程）。
> 核对基线：Rureal 子模块 HEAD `51093ae` + 未提交工作树；RurealExample HEAD `c052467` + 未提交工作树。
> 路径约定：`RurealExample/...`、`Plugins/Rureal/...`、`Saved/...`、`Rust/my-module/...` 相对主工程根；`Docs/Rureal-Example-Progress.zh-CN.md` 位于主工程 `Docs/`；其余 `Source/`、`Docs/`、`Build/`、`Tests/`、`Rust/crates/`、`Rust/xtask/` 相对插件根 `Plugins/Rureal/`。
> 原使用方式：每项开工前先复核“核对依据”；完成后勾选复选框，并在“施工记录”中写明提交、验证命令和结果。未实际跑过的验证不得写成通过。

## 0. 结论

Rureal 的最小链路已成立：脚本类型、反射调用、容器与值模型、组件、生命周期、异步与计时器、模块加载/卸载、Blueprint 集成、编辑器向导与诊断命令都已具备；类型安全现代化（`rureal-ir`、ABI 指纹、句柄、`FRsValueCodec`、严格描述符校验、生成 C++ glue、Rust 宏约束）主体已实现，`Test-RurealReleaseContract.ps1` 当前通过。

**2026-12-21 更新**　UE 5.9.0 Win64 Development Editor 构建成功。无夹具冷启动仅加载 `my-module`，`Rureal.InteropBitfields` 1/1 通过。使用 `xtask stage --temporary-fixture` 临时投放后，全量 `Rureal` 自动化 192/192 通过。两次退出码均为 0，两份收据逐字节不变，无夹具残留。Rust 工作区 830 通过、0 失败、1 忽略，58 个文件仍有既有格式差异。只读契约预检通过，发布尚未验收。

当时计划按以下三层顺序推进工作。

1. **P0**　处理格式差异、同步其余文档，再提交并固定子模块。
2. **P1**：补齐已设计但未实际运行的验证矩阵（Game/PIE/Cook/打包、真实宿主编组矩阵、ABI 拒绝演练、Miri、发布复核流水线、基准重采）。
3. **P2**：按 README `Limitations` 扩展能力与体验边界，并继续评估性能。

原排期要求在 P0 收口后再开始 P2 的能力开发。

## 1. 当时核对的状态

### 1.1 版本、工作树与环境

- **初次核对时的工作树快照**：`Plugins/Rureal` 有 259 个状态项（132 修改、58 删除、69 未跟踪）；已跟踪文件 `git diff --stat` 为 190 个文件、约 +18771 / -31736 行。`RurealExample` 侧 `Rust/my-module/src/new_rust_actor.rs`、`object_ref_probe.rs`、`Cargo.lock` 也有未提交修改，且主仓库的子模块指针未更新。文档（`Docs/Plans/Type-Safety-Implementation-Plan.zh-CN.md` §10.3）已记录“改动均未提交、未创建分支”。
- **契约预检通过**：在 `Plugins/Rureal` 执行 `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` 通过，输出 `Source/index precheck only`。脚本已要求 `Source/RurealTests` 下 `RurealTests.Build.cs`、`RurealTestsModule.h/.cpp`、`RsTestFixture.h/.cpp` 存在，并检查 `Rureal.uplugin` 的 `RurealTests` 模块接线。
- **引擎已切换至 UE 5.9**。迁移前 `RurealExample.uproject` 和自动化脚本默认指向 5.8，当前项目关联为 `5.9`，脚本按项目关联解析编辑器（见 P0-4）。README 的 UE 5.8.4 记录保留为历史证据。
- 注：`C:\Users\TrifingZW\AppData\Local\UnrealBuildTool\Log.txt` 在 2026-12-21 00:51 有更新，但内容是另一个工程 `D:\UnrealProjects\Reclaimers` 的构建（UE 5.9），不是 RurealExample 的构建证据。

### 1.2 自动化与构建证据（按时间）

| 证据文件 | 观测结果 | 结论 |
|---|---|---|
| `RurealExample/Saved/Logs/RurealAutomationFixtures-backup-2026.12.19-13.47.45.log` | 列出 192 项；`Test Started` 192；`Result={Success}` 191；`Result={Fail}` 0；最后 `Rureal.UnloadSafety` 触发 `Assertion failed: Index >= 0`（`UObjectArray.h:1083`，`FUObjectArray::IndexToObject`，调用栈位于 `FRsUnloadSafetyAutomationTest::RunTest`） | 历史基线，夹具解耦后 192 项，191 通过，0 失败，1 崩溃 |
| `RurealExample/Saved/Logs/RurealAutomationFixtures-backup-2026.12.19-14.38.33.log` | `Test Started` 163；`Success` 133；`Fail` 29；日志第 1547 行报告 `rureal_test_fixtures` 的生成 ABI 指纹不匹配（host `sha256:76b85877...`、module `sha256:d5a04b05...`），随后夹具相关测试失败 | 宿主重建后夹具必须重新 stage，并与宿主指纹一致，否则指纹握手会拒绝加载 |
| `RurealExample/Saved/Logs/RurealAutomationFixtures.log`（2026-12-19 22:41） | 列出 192 项；`Test Started` 163；`Success` 162；`Fail` 0；在 `Rureal.EditorIntegration` 触发 `Assertion failed: IsValid()`（`SharedPointer.h:1122`），调用栈 `TCommands<FRsEditorCommands>::Get()` ← `FRsEditorIntegrationAutomationTest::RunTest()`（测试文件当时位于 `Source/RurealTests/Private/Diagnostics/RsAutomationTests.cpp:396`）；后续测试未运行 | 迁入 `RurealTests` 后的历史中断，未运行到 `UnloadSafety` |
| `Source/RurealEditor/Private/Commands/RsEditorCommands.h:6-10`、`RsEditorCommands.cpp:7` | 2026-12-19 22:47–22:51 加入 `UE_DECLARE_TCOMMANDS(class FRsEditorCommands, RUREALEDITOR_API)` 与 `UE_DEFINE_TCOMMANDS(FRsEditorCommands)`；UE 5.9 `Commands.h:28-29` 提供这两个宏 | 这是针对 TCommands 跨模块实例分裂的补丁；12 月 21 日复跑通过 |
| `RurealExample/Saved/ubt-run.log`（2026-12-19 22:52） | 日志止于 `[17/18] WriteMetadata RurealExampleEditor.target [NoUba]`，没有 `Result:` 行 | 不能据此认定最终构建成功；后续成功见下行 |
| `Saved/Logs/UBT-UE59-Editor-Unbounded-20261221-124730.log` | 第 93 行投放 `my_module-74e635b2c69c008f.dll`，第 105 行 `Result: Succeeded` | UE 5.9.0 Win64 Development Editor 构建成功 |
| `Saved/Logs/Rureal-Full-UE59-20261221-FastPathRebuilt.log` | 第 1767、1772、1788 行分别加载 `my-module`、`rureal_benchmark`、`rureal_test_fixtures`。第 2631 行发现 192 项，启动、完成、成功各 192 项，失败、跳过、崩溃均为 0。第 5318 行 `EXIT CODE: 0` | `Rureal.Interop.FastPathParity`（3046）、`Rureal.EditorIntegration`（4964）、`Rureal.RuntimeLifecycle`（5242）、`Rureal.UnloadSafety`（5311）均为 `Success`。临时夹具 DLL 与清单已清理 |

**前一轮**　`Saved/Logs/Rust-workspace-f29r8yor/workspace.log` 记录 `rtk cargo test --workspace --offline --locked` 通过 828 项，失败 0 项，显式忽略 1 项（`production_uht_typed_adapters_and_player_controller_rpc` 需要 UE 5.8 的 UHT 分片）。同目录 `compile_fail.log` 独立复验 3 项通过，不重复计数。`rtk cargo fmt --all -- --check` 因既有差异退出 1（`fmt.log`），未改 Rust。

**最新复验**

- `Saved/Logs/Rureal-UE59-Cold-NoFixtures-20261221-InteropBitfields.log` 第 1811–1814 行确认仅加载 `my-module`，第 2039–2040 行注册 `UProbeWorldSubsystem` 和 `ANewRustActor`，第 2370 行创建 `BP_NewRustActor_C_1`。`Rureal.InteropBitfields` 1/1 通过（2614），退出码 0（2620）。
- `Saved/Logs/UE59-ReceiptCheck-20261221-UBT.log` 第 82、96、108 行记录元数据写入、项目 DLL 投放及构建成功。UBT 重新生成 `RurealExampleEditor.target` 和 `TargetMetadata.json`。`xtask stage --temporary-fixture` 隔离临时投放，`Saved/Logs/UE59-ReceiptCheck-20261221-Audit.log` 第 10–12 行确认两份收据运行前后逐字节相同，夹具残留为 0。
- `Saved/Logs/UE59-ReceiptCheck-20261221-Full.log` 第 2646 行发现 192 项，启动、完成、成功各 192 项，失败、跳过、崩溃均为 0，退出码 0（5335）。`FastPathParity`（3061）、`EditorIntegration`（4981）、`RuntimeLifecycle`（5259）、`UnloadSafety`（5328）均通过。
- 两份日志在测试启动前各有 13 条来源未明的 `Condition failed`。冷启动禁用 EOS 时，`LogFab` 另报 EOS 未初始化。见冷启动日志第 546、1835 行。
- `Saved/Logs/Rust-workspace-_q8usen8/workspace.log` 记录 `rtk cargo test --workspace --offline --locked` 830 通过、0 失败、1 显式忽略。`rtk cargo fmt --all -- --check` 退出 1。同目录 `comparison.json` 和两轮逐字节相同的 `fmt.log` 确认 58 个文件的格式差异均为既有差异，本轮未新增。

### 1.3 测试迁移与文档一致性

- **已完成的部分**：`Rureal.uplugin:50-53` 已注册 Editor-only 模块 `RurealTests`；`Source/RurealTests` 共 57 个文件，包含 91 处自动化测试宏（`IMPLEMENT_SIMPLE_AUTOMATION_TEST` / `IMPLEMENT_COMPLEX_AUTOMATION_TEST` / `BEGIN_DEFINE_SPEC`）；集中夹具头已位于 `Source/RurealTests/Public/RsTestFixture.h`（旧文档写的 `Source/Rureal/Public/Types/RsTestFixture.h` 已不存在）；B 类夹具测试已迁入该模块。
- **仍留在运行时/编辑器模块的测试**：`Source/Rureal/Private` 有 43 个 `*Test*.cpp`，`Source/RurealEditor/Private` 有 5 个测试文件。经核对，这些文件对夹具 helper/夹具名（`SpawnFixtureActor`、`rureal_test_fixtures`、`TestFixture*`、`RequireFunction` 等）的引用数为 0，且未包含 `UCLASS`/`USTRUCT`/`UENUM` 测试对象。也就是说，它们属于不依赖脚本夹具的 A 类测试，**不违反“仅 `RurealTests` 出现夹具符号”的规则**；需要决定的是是否仍要求全部测试物理迁移，而不是把它们当成未完成缺陷。
- **文档已过期的点**：
  - `Docs/Plans/Test-Fixture-Decoupling-Plan.zh-CN.md:5` 仍写“方案稿，尚未实施”。
  - 同文件 §10（第 294–296 行）仍写“尚未实际新建/迁移到独立的 `Source/RurealTests` UE 模块”、引用不存在的 `Source/Rureal/Public/Types/RsTestFixture.h`，并延续 192/191/0/1 的旧结果。
  - `Docs/Abi-Contract.zh-CN.md:67` 仍沿用旧基线。实施计划 §10 和中英文 README 已更新。

### 1.4 历史崩溃与版本断言复验

- **UnloadSafety**　原 `ON_SCOPE_EXIT` 在显式销毁和 GC 后对裸 `Actor` 调用 `IsValid`，与历史 `FUObjectArray::IndexToObject` 断言一致。`Source/RurealTests/Private/Diagnostics/RsInteropAutomationTests.cpp:2052-2059` 已移除该退出清理，断言销毁成功、GC 后弱引用失效、活实例减少且模块仍驻留。其余作用域守卫未做统一改造。
- **EditorIntegration**　迁移后曾在 `FRsEditorCommands::Get()` 崩溃。跨模块命令声明和定义补丁后，命令注册和源码导航等断言随整项通过。
- **FastPathParity**　`Source/Rureal/Private/Runtime/RsFastPathFixture.cpp:108-129` 按版本严格检查状态、尝试与命中数。UE 5.8 仍要求直连命中（本轮未复测），UE 5.9 直连不适用，`PreferDirect` 回退到受检反射，`DirectOnly` 不回退。前一轮全量日志第 3045、5241 行均为 0 次直连命中 / 29 次尝试（含刻意未命中）。生产直连限制不变。

## 2. 原排期 P0：收口成可重复的干净基线

### [x] P0-1 修复 `Rureal.UnloadSafety`

- **核对依据**：`Source/RurealTests/Private/Diagnostics/RsInteropAutomationTests.cpp:2023-2062`；基线日志 `Saved/Logs/RurealAutomationFixtures-backup-2026.12.19-13.47.45.log` 第 4722、4734 行。
- **复验通过**　保留有活实例时拒绝重载、拒绝后模块驻留及 Rust 绑定可用的断言。§1.2 前一轮全量日志第 5311 行通过，未见 `IndexToObject` 断言。
- **验收标准**：`Rureal.UnloadSafety` 在完整夹具环境下 `Success`；日志中不再出现 `FUObjectArray::IndexToObject` 断言。

### [x] P0-2 复验并修复 `Rureal.EditorIntegration`

- **核对依据**：`Source/RurealTests/Private/Diagnostics/RsAutomationTests.cpp:387-442`；`Source/RurealEditor/Private/Commands/RsEditorCommands.h:6-10`；`RsEditorCommands.cpp:7`；历史日志 `Saved/Logs/RurealAutomationFixtures.log:4372-4390`。
- **复验通过**　UE 5.9 重编后带夹具执行全量队列，见 §1.2 前一轮全量日志第 4964 行。`RsAutomationTests.cpp:429-431` 的源码索引检查随用例通过。
- **验收标准**：`Rureal.EditorIntegration` 返回 `Success`；命令注册、工具栏菜单、K2 节点、导航与资产动作断言全部通过；不再出现 `TCommands<FRsEditorCommands>::Get()` 断言。

### [ ] P0-3 同步测试迁移状态与文档

- **核对依据**：1.3 节所列文档与文件；`Build/Scripts/Test-RurealReleaseContract.ps1:717-721,759-764`；`Docs/Plans/Test-Fixture-Decoupling-Plan.zh-CN.md:5,290-296`。
- **施工步骤**
  1. 决定是否要求全部测试物理迁入 `RurealTests`，或接受 A 类无夹具测试留在运行时/编辑器模块。无论选哪种，都要把决定写进 `Docs/Plans/Test-Fixture-Decoupling-Plan.zh-CN.md`，不保留自相矛盾的描述。
  2. 更新 `Docs/Plans/Test-Fixture-Decoupling-Plan.zh-CN.md` 头部状态与 §10：记录 `RurealTests` 已建立、实际夹具头路径、B 类迁移完成情况、剩余 A 类测试清单口径。
  3. 实施计划和中英文 README 已同步，ABI 契约文档待核对。
  4. 更新 `Docs/Rureal-Example-Progress.zh-CN.md` §7 的过时表述（见第 4 节示例工程侧核对）。
- **验收标准**：文档中的命令、测试队列计数、模块路径、未验证项与实际工作树一致；`Test-RurealReleaseContract.ps1` 通过。

### [x] P0-4 统一引擎版本

- **已选 UE 5.9，Editor 已通过本项验收**。主工程的 `EngineAssociation` 与四个 Target 的 include order 已更新；自动化脚本从项目关联解析编辑器，仍接受 `-Editor` 覆盖。UnrealSharp 使用用户升级后的版本，未修改其源码。
- **清理备份**：40 个可重建目录移至 `D:/UnrealProjects/RurealExample-pre-UE59`，清单见其中的 `moved-paths.txt`。保留了 `Script/` 的 C# 源码和项目文件、`Content/`、`Config/`、历史日志及编辑器备份。
- **早期构建记录**：`Saved/Logs/UBT-UE59-Editor.log` 和 `UBT-UE59-Editor-02.log` 分别记录 UHT 字典类型与 `FLoadConfigParams` 字段变化，已修复。`UBT-UE59-Editor-03.log` 到达 `[5/6] WriteMetadata`；外层命令在 Rust post-build 未结束时达到 10 分钟超时。已确认 UE 5.9.0 Target 收据、编辑器 DLL、680 个新反射分片与生成胶水，没有确认 Rust DLL 投放、完整 UBT 成功、编辑器启动或自动化通过。
- **分步验证**：再次核对收据和 `TargetMetadata.json` 为 UE 5.9.0（CL 61469031）/ Win64 x64 / `RurealExampleEditor` / Development，抽查反射分片的目标身份一致。未清理或重建 C++，直接执行 UBT 已生成的 `Intermediate/Build/Win64/x64/RurealExampleEditor/Development/PostBuild-1.bat`。该脚本执行与 `Rureal.uplugin` 相同的 `cargo xtask stage --all --versioned` 投放链路，复用现有目标缓存；见 `Saved/Logs/UBT-UE59-Editor-PostBuild.log`。
- **当时的阻塞**：独立 post-build 再次达到 10 分钟上限。日志最后停在 `Compiling rureal-engine`；生成源码约 197 MB，缓存可见 `.rmeta`，未见已完成的 `rureal-engine` `.rlib` 或项目 Rust DLL/加载清单；超时后无剩余构建进程。`stage` 等待 `cargo build` 成功再选取、投放 DLL，现有缓存不能替代该产物。已将 C++ 与 Rust 投放分开，本次未找到保持现有构建配置和产物身份、又能进一步拆分该 crate 编译的办法。
- **历史续跑与诊断**：一次性授权的 30 分钟独立 post-build 已执行，用户在 `Compiling rureal-engine` 阶段手动停止；不得记为 30 分钟超时。日志见 `Saved/Logs/UBT-UE59-Editor-PostBuild-30min.log`。Cargo 目标目录中的 `generated.rs` 为 196,727,440 字节；`rureal-engine` 的 `.rmeta` 已在本次运行时间段更新，但无项目 Rust DLL 和加载清单。取消后未见本项目的 `rustc`、`xtask` 或 UBT 进程；发现的 `cargo.exe` 属于 `cargo leptos watch`，不是本项目的投放。未采集编译期间的逐进程 CPU、内存与磁盘数据，不能把低占用归因为锁、换页或 I/O。
- **验收通过**　构建、两份收据及无夹具冷启动均对应 UE 5.9.0 Win64 Development Editor。收据引用的 `my-module.Development.Editor.RurealLoad.json` 指向实际加载的 `my_module-74e635b2c69c008f.dll`。冒烟通过，启动诊断见 §1.2。
- **验收标准**：完整构建日志、目标收据、版本化 Rust DLL 与加载清单、编辑器冷启动和最小测试结果指向同一 UE 5.9 目标；四项证据齐全后才勾选。

### [ ] P0-5 全量复跑，得到新的干净基线

- **核对依据**：`Build/Scripts/Test-RurealAutomation.ps1`（自动构建并临时 stage `rureal_test_fixtures` / `rureal_benchmark`，在 `finally` 清理）；1.2 节指纹不匹配记录。
- **全量复跑通过**　只读契约预检通过，README 与实施计划已同步。步骤 3 的格式检查仍有 58 个文件的既有差异，P0-5 保持待办。
- **施工步骤**
  1. 先完成目标引擎的 UBT 构建并确认构建日志出现 `Result: Succeeded`。
  2. 确认夹具在宿主重建后重新 stage（`Test-RurealAutomation.ps1` 的 stage 步骤应在最终宿主二进制之后执行；若使用自定义命令，需手动重跑 `cargo xtask stage --manifest ... --versioned --temporary-fixture`）。
  3. 运行全量 `Rureal` 自动化并保留日志与退出码；同时运行 `Test-RurealReleaseContract.ps1` 和 Rust 工作区测试（`rtk cargo test --workspace --offline --locked`、`cargo fmt --all -- --check`）。
  4. 把实际数字与日志路径写回本文件和 README/实施计划。
- **验收标准**：`Rureal` 自动化列表 192 项全部 `Success`、0 项 `Fail`、0 项崩溃；运行后夹具 DLL/清单已清理；契约预检通过；Rust 测试通过。若数量有变化，以实际运行日志为准并写明原因。

### [ ] P0-6 提交与固定子模块指针

- **核对依据**：1.1 节工作树统计；`Docs/Plans/Type-Safety-Implementation-Plan.zh-CN.md` §10.3 “改动均未提交、未创建分支”。
- **施工步骤**
  1. 按主题拆分提交（Rust 类型/代码生成、宿主运行时、测试迁移、文档/脚本），避免单次提交混合无关改动。
  2. 在主仓库 `RurealExample` 提交 `Rust/my-module` 的改动，并更新 `Plugins/Rureal` 子模块指针。
  3. 在提交信息或文档中记录对应验证日志/命令，确保后续可追溯。
- **验收标准**：`Plugins/Rureal` 与 `RurealExample` 工作树干净或只剩明确说明的本地产物；主仓库子模块指针指向已提交的 Rureal 版本。

## 3. 原排期 P1：补齐验证矩阵

以下条目在 `Docs/Plans/Type-Safety-Implementation-Plan.zh-CN.md` §10、`Docs/Abi-Contract.zh-CN.md` 与 `Docs/Type-Safety-Benchmarks.zh-CN.md` 中均记录为未运行或部分验证；逐项补齐证据后再考虑发布验收。

- [ ] **P1-1 干净目标完整 UHT 重导出**：在干净目标上重新执行 `RurealGlue` 导出，抽查 schema v3 / IR v2 分片与现有生成结果（对应 P1-5 未验证项）。
- [ ] **P1-2 能力对拍与描述符回归**　UE 5.9 前一轮全量日志第 4874–4958 行的 `Rureal.Descriptor*` 六项通过，运行期能力对拍仍待验证。
- [ ] **P1-3 ABI 指纹拒绝演练**：构造缺失/为空/不匹配的模块导出，验证加载前被拒绝并给出可操作错误；随后完成真实的重新 stage 流程（P4-1）。
- [ ] **P1-4 双向编组矩阵与 codec/handle 全生命周期**：覆盖 Rust↔C++ 所有已支持类型、容器与委托，验证 `FRsValueCodec` 的跨模块 owner 卸载、arena 归属与回滚（P3-4/P3-5）。
- [ ] **P1-5 完整 GC / 模块生命周期夹具**：覆盖引用池、实例表、延迟删除、句柄注册/卸载、蓝图/脚本类型卸载（P2-3/P2-5/P2-6/P2-7 的完整回归）。
- [ ] **P1-6 Game 目标**：构建并 stage `RurealExample` Game（Development 与 Shipping），完成冷启动与模块加载检查。
- [ ] **P1-7 编辑器真实交互路径**：PIE、热重载（含被拒绝的诊断路径）、模块卸载（等待后台任务 drain）、World 清理。
- [ ] **P1-8 Cook / Package**：完成 Cook 与打包流程并验证打包后的冷启动；注意 Editor 打包为 `NotApplicable`。
- [ ] **P1-9 Miri**：纯 Rust 编解码测试保持不触碰宿主指针/FFI；在具备 Miri 组件的工具链上运行（当前工具链无组件）。
- [ ] **P1-10 发布复核流水线**：构造冻结的 M5-05 流水线目录并运行 `Build/Scripts/Test-RurealReleaseReview.ps1`；保留 `release-review.json` 与哈希证据。
- [ ] **P1-11 基准重采**：在当前最终构建（夹具解耦后）重新采集 `Rureal.Benchmark`；补齐当前缺失项：UnrealSharp 对照 fixture、RustFastPath 对等路径、属性句柄成功路径、单次调用分配/拷贝计数、per-function thunk 对照路径（是否重启 thunk 评估按 `Docs/Type-Safety-Benchmarks.zh-CN.md` §6 的量化门槛）。
- [ ] **P1-12 契约继续绿灯**：每次改动后运行 `Test-RurealReleaseContract.ps1`，确保没有夹具名回流生产目录、旧按类型导出回归或文档中未决项被静默删除。

## 4. 原排期 P2：能力与体验缺口

以 `README.md` 的 `Limitations` 为准（已逐条核对），当前明确边界包括：

- **类型与调用**：生成绑定支持原生实例/静态调用、枚举/标志、属性访问器、已验证结构体、常用容器与类型化委托；选定的平面 array/map/set 输入与 single-cast 输出/返回有源码路径，但委托容器路径限制 map 键与 set 元素为受支持整数；标量/字符串 InOut 及对象/类/接口参数仍依赖签名；普通脚本函数可返回单值、数组、map、set，可选容器仍通过 out 参数；`FText` 保留命名空间、key、source 与显示文本；不支持成员以 reason code 隔离（如不支持的委托元素、浮点 map 键、嵌套容器帧、Optional/Weak/Lazy 前向调用槽）。
- **脚本继承**：新 `#[uclass]` shard 需设置 `DeclaredInstanceState`（`1 << 1`）；旧 shard 不能作为 Rust 父子层；每层需要成对的 create/destroy 回调与直接注册的 Rust 基类；Blueprint 可派生自继承链但不能夹在 Rust 层之间；不得遮蔽字段/方法或覆盖 RPC，仅签名匹配的合资格事件可覆盖。
- **附加与父调用**：同一 UObject ID 的 Rust 值按基类到叶类创建，全部成功后才发布附加关系，清理按逆序；方法借用其声明层；`invoke_parent` 仅在同一接收者的当前声明之上查找，无参数帧/返回槽，目标是 Rust 实例方法或反射的原生 Blueprint 事件，而不是任意 C++ 虚函数。
- **RPC**：使用生成的 `T::rpc_<method>(&target, ...) -> bool` 发送器；直接调用 Rust 体不会发送。输入仅限标量、字符串/名称、枚举、已校验的对象/类/接口引用与选定的平面 `RsArray`；不支持可变输入、out 参数或同步返回；`InvokeRpc` 使用 `ProcessEvent` callspace，`true` 只表示宿主分派，不代表远端送达或校验；转发 UE RPC 仍需合资格原生签名，结果需另设响应 RPC。
- **自定义复制**：仅原生 `/Script/Rureal.RsReplicationActor` 的直接子类可声明 `custom_replication`；实现无副作用的 `fn custom_replication_state(&self) -> u32`；位 0–31 只对应按声明顺序的 `#[uproperty(replicated, lifetime = "Custom")]` 字段，按实例而非按连接；原生 `URurealReplicatedObject` 提供 `DestroyObject`、`DestroyOnRemotePeers`、`TearOffOnRemotePeers`，远端变体需 authority 与已注册子对象。
- **特殊 Thunk**：原始 `CustomThunk` 与通配节点不进入普通帧；只有 `RsTypedThunkLibrary` 的 7 个具体入口（`ArrayAddInt`、`ArrayAddUniqueInt`、`ArrayAddUniqueString`、`ArrayFindInt`、`ArrayRemoveItemInt`、`MapFindIntString`、`SetContainsInt`），不推断任意 pin 类型，也不重写原始调用。
- **FieldNotify**：动态类仍不能声明 `INotifyFieldValueChanged` 或标记生成属性为 `FieldNotify`；通过绑定到单个可写、Blueprint 可见、非复制的脚本字段的 `URsFieldNotifyAdapter` 订阅（支持 `int32`、`int64`、`bool`、`FString`、`FName`）；只有 `int32` 还允许匹配的脚本 getter/setter 对；适配器写入仅在确认变化时通知，不拦截无关写入。
- **结构体布局**：镜像仅覆盖已验证的定长值类型；含引用、容器、位域或隐式布局的结构体不做逐字节镜像，脚本结构体字段使用精确整数路径而非 `f64` 往返；部分常见引擎能力仍需手写适配器。
- **热重载**：没有托管运行时级别的原地补丁；PIE 活动或存在 live script 实例时拒绝并列出阻塞项；标记为不可卸载的模块阻止重载；后台任务必须先 drain。
- **平台与打包**：当前仅 Windows x64；历史证据覆盖 Win64 / UE 5.8 的 Editor Development 与 Game Development/Shipping；Editor Shipping 不受支持；Win64 Client/Server 不受当前引擎分发支持；Editor Cook/Package 为 `NotApplicable`；发布矩阵中其他 UE 版本仍为 `NotRun`；本次 UE 5.9 Editor 测试不改变发布范围。Mac、Linux、LinuxArm64、Arm64 不在范围。运行期依赖须写入加载清单由宿主排序，Cargo 依赖不是部署计划；每次发布都需重新采集 Game 构建/Cook/Package/打包冷启动证据。
- **帧复用**：默认关闭；`RUREAL_FRAME_REUSE=1` 在启动前启用有界布局/计划缓存与合资格小帧存储复用；Frame ID 永不复用；缓存命中不代表性能提升。
- **Actor 读取**：`fastpath::read_actor` 接收带 serial 的 ID，默认 `Reflected`；UE 5.8 直接 v2 key 仅覆盖 location、rotation、scale、velocity；`DirectOnly` 不回落，`PreferDirect` 仅在缺少直接 key 或分派前不适用时走等价受检反射；失败或 generation 变化不得重试；旧 ABI 6 指针 key 仅用于既有 DLL。
- **版本耦合**：升级引擎或更改构建配置必须重新导出反射与绑定，并重新验证脚本模块。
- **工具化**：诊断、代码生成测试与编辑器反馈仍在补全中。
- **性能**（`Docs/Type-Safety-Benchmarks.zh-CN.md` §1/§6）：在最终迁移构建的真实 UE 宿主侧单次运行中，生成 Rust 通用路径的 hot P50 比 Native C++ 慢约 4.2–53.6 倍（容器/批处理主导）；当前明确不启用 per-function C++ thunk，未来仅在“同函数同构建中位端到端收益 ≥ 20% 且无显著回退与不可接受的生成/构建成本”时重启评估。

### 示例工程侧方向的状态核对

`Docs/Rureal-Example-Progress.zh-CN.md` §7 的“后续可继续体验的方向”写于 2026-12-17，部分已被后续提交覆盖，不能直接当作缺失功能清单：

- 接口引用属性已由提交 `726ee32`（`Rust/my-module/src/new_rust_actor.rs` 增加 `probe_target: UInterface<()>` 等）与 `bfd79a5` 验证；插件已有 `Rureal.InteropInterfaceDispatch`、`Rureal.Interop.DynamicInterfaceCall` 与 `Rureal.Interop.NativeInterfaceInvocation` 测试。接口对象在 GC 失效后的独立场景仍值得补验证。
- 引擎/GameInstance/LocalPlayer/World/Editor 子系统接口与绑定已存在于 `Rust/crates/rureal/src/lib.rs` 与 `Rust/crates/rureal-core/src/binding/extensions.rs:41-44`；示例工程只验证了 `UProbeWorldSubsystem`，其余子系统需要示例或自动化证据。
- 异步世界清理已有 `Rureal.Runtime.WorldAsyncLoadCleanupIsolation` 等测试；非 `Send` Future 的体验问题未在 README 中列为已支持能力，继续验证前先对照实际 API。
- `RsMap<EActorMode, i32>` 与 `RsSet<EActorMode>` 已由 `75efd18` 支持；脚本结构体容器参数已由 `51093ae` 改为明确编译错误（仍不支持将自定义结构体作为脚本函数容器参数）。
- 复制与 RPC 的边界以 README 第 4 节所列限制为准，仓库已有 `Rureal` 复制/RPC 相关测试与 fixture。

## 5. 交叉核对记录

以下保留切换 UE 5.9 和最终复跑前的核对记录。当时的复验结论见 §1–2。

1. **测试迁移残留**：上一版称 43 个运行时测试文件“需要迁入 `RurealTests`”。实际核对显示这些文件不含夹具 helper/夹具名引用，也不含 `UCLASS`/`USTRUCT`/`UENUM` 测试对象，属于 A 类无夹具测试；`RurealTests` 模块已经存在并被契约脚本要求。真正需要处理的是文档过期以及“是否要求全部测试物理迁移”的决策。
2. **接口能力**：上一版把“接口引用属性”列为缺口。实际已由示例提交 `726ee32`/`bfd79a5` 验证，插件也已有接口分派、动态接口调用与原生接口调用测试；只有在更细的生命周期/GC 失效场景仍需补证据。
3. **子系统**：上一版把“GameInstance / Engine / LocalPlayer 子系统”列为缺口。实际 Rust 侧已有这些子系统的接口标记与绑定实现；示例工程只验证了 World 子系统，需补的是验证证据而非必然缺少实现。
4. **12 月 19 日自动化状态**：上一版把“192 项、191 通过、1 项 UnloadSafety 崩溃”当作当前状态。该结果对应 13:47 的历史基线日志；当晚运行（22:41，测试迁入 `RurealTests` 后）是 192 项列表中启动 163 项、162 项通过、0 项失败，随后在 `Rureal.EditorIntegration` 的 `TCommands` 断言崩溃，之后的测试（包括 `UnloadSafety`）没有运行。
5. **构建证据**：上一版未区分 22:52 的 `Saved/ubt-run.log` 缺失 `Result:` 行这一事实；该日志止于 `[17/18]`，不能作为构建成功证据。2026-12-21 00:51 的 UBT 日志属于 `Reclaimers` 工程，与 RurealExample 无关。
6. **`UnloadSafety` 根因**：上一版用“高度疑似”表述；修复前的代码在显式 `Destroy` + `CollectGarbage` 后由作用域守卫对裸 `Actor` 调用 `IsValid`，与历史崩溃调用栈一致。修复与复跑见 §1.4。
7. **`EditorIntegration` 根因**：上一版只描述 `TCommands::Get()` 断言。本次核对补充：迁移到独立 `RurealTests` 模块后，`TCommands` 的模块内联静态实例可能分裂为未注册副本；工作树在 22:47–22:51 已加入 `UE_DECLARE_TCOMMANDS`/`UE_DEFINE_TCOMMANDS` 补丁，当时未复跑。后续复验见 §1.4。
8. **引擎环境**：上一版说“机器只有 UE 5.9”。本次核对确认 `C:\Program Files\Epic Games\UE_5.8` 与用户目录下的 5.8 均不存在，注册表与可见安装只有 UE 5.9；当时 `.uproject`、测试脚本默认路径与文档仍指向 5.8，后续切换见 P0-4。

## 6. 开工前复核命令（历史示例）

以下命令仅记录当时的只读复核流程，工作目录为主工程根（`D:/UnrealProjects/RurealExample`）。

```sh
# 工作树状态
git -C Plugins/Rureal status --short
git status --short

# 只读契约预检
(cd Plugins/Rureal && pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1)

# 最新自动化日志摘要（按实际日志路径调整）
rtk grep -c "Test Started" Saved/Logs/UE59-ReceiptCheck-20261221-Full.log
rtk grep -c "Test Completed" Saved/Logs/UE59-ReceiptCheck-20261221-Full.log
rtk grep -c "Result={Success}" Saved/Logs/UE59-ReceiptCheck-20261221-Full.log
rtk grep -c "Result={Fail}" Saved/Logs/UE59-ReceiptCheck-20261221-Full.log
rtk grep -n "TEST COMPLETE" Saved/Logs/UE59-ReceiptCheck-20261221-Full.log

# 夹具符号是否回流生产目录
grep -rn "SpawnFixtureActor\|rureal_test_fixtures\|TestFixtureActorName" Plugins/Rureal/Source/Rureal Plugins/Rureal/Source/RurealEditor --include='*.cpp' --include='*.h'

# 引擎与项目版本一致性
grep -n "EngineAssociation" RurealExample.uproject
reg query 'HKCU\Software\Epic Games\Unreal Engine\Builds'
```

## 7. 施工记录

| 日期 | 工作项 | 提交/变更 | 验证命令与结果 | 备注 |
|---|---|---|---|---|
| 2026-12-21 | 文档建立与交叉核对 | 新增本文件 | 复核源码、日志、契约脚本 | 仅文档，无代码改动 |
| 2026-12-21 | P0-4：清理并切换 UE 5.9 | 备份旧生成目录，更新项目关联、Target、Rureal API 和测试 runner | UE 5.9 Editor C++ 编译链接及收据已核对；契约预检通过；自动探测找到 UE 5.9 编辑器；完整 UBT 命令超时 | 待完成 Rust 投放、冷启动和自动化 |
| 2026-12-21 | P0-4：独立复跑 Rust post-build | 复用 UE 5.9 产物与 Cargo 缓存；未改源码 | UBT 生成的 `PostBuild-1.bat` 达到 10 分钟上限；`Saved/Logs/UBT-UE59-Editor-PostBuild.log` 停在 `Compiling rureal-engine` | 无 DLL/加载清单，P0-4 未勾选 |
| 2026-12-21 | P0-4：一次性 30 分钟构建窗口 | 复用现有产物；用户手动停止；只读排查 | `Saved/Logs/UBT-UE59-Editor-PostBuild-30min.log` 停在 `Compiling rureal-engine`，有 `.rmeta`，无 DLL/加载清单 | 未自动重试；完整构建、冷启动和最小测试尚未验证 |
| 2026-12-21 | P0-1、P0-2 通过，P0-4、P0-5 推进 | 复核弱引用、命令注册及 FastPath 版本断言，未提交 | `Automation RunTests Rureal` 192/192，Rust 828 通过、1 忽略，契约预检通过（§1.2） | 冷启动待核，格式检查有差异，README 待同步 |
| 2026-12-21 | P0-4 通过，P0-5 待办 | 更新两份计划和中英文 README | 无夹具冒烟 1/1，全量 192/192，Rust 830 通过、1 忽略 | 收据不变，无残留，格式检查待处理 |
