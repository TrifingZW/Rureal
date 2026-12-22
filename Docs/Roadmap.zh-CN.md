# Rureal 开发路线

**当前阶段为第 2 步“保存可回退的类型安全基线”已完成（2026-12-22 提交固化），第 1 步收尾回归已完成，第 3/4 步尚未开始。2026-12-22 已在真实 UE 5.9 宿主完成真实 DLL 指纹门禁验证并并入自动化脚本 `Build/Scripts/Test-RurealFingerprintGate.ps1` 端到端运行通过：缺失/空/不匹配导出在 `rureal_entry` 前拒绝且入口标记未写入，匹配对照通过并写入入口标记，临时 DLL/清单已清理，目标收据 SHA256 前后一致，清理后无夹具冷启动仅加载 `my-module`。同日 Round16 完成增量 UBT、无夹具冷启动与全量 192 项自动化；插件提交 `9e4ebbc`、`59093b3`、`62ed5d6` 与文档提交已落地，父仓库配套提交与 `Plugins/Rureal` 指针已固定，提交与决策见 [Plans/Type-Safety-Baseline.zh-CN.md](Plans/Type-Safety-Baseline.zh-CN.md) §12。启动诊断来源未定位、EOS `LogFab` 错误与 `HostGlueUnavailable` 产品策略仍保持开放。干净检出完整重建、Game/Shipping、PIE/热重载、Cook/Package、Miri、UE 5.8 快照与发布复核仍未验证；类型安全整体验收和发布验收仍开放，Cargo 绑定重构尚未开始。**

本页是 Rureal 项目进度、开发顺序和验收状态的唯一维护入口。日常接手先读本页，处理具体任务时再查对应设计或证据。`Plans/` 保存阶段方案和当时的记录，其中的排期、复选框和命令按原有时间理解。

## 当前可复现的基线

最近一次核对为 2026-12-22，目标为 `RurealExampleEditor`，UE 5.9.0、Win64 x64、Development。本轮新增 xtask 指纹夹具与真实宿主自动化脚本 `Build/Scripts/Test-RurealFingerprintGate.ps1`，并完成真实 UE 5.9 端到端冷启动验证（未改生产运行时/API/ABI/生成器/示例布局）；同日 Round16 重新执行增量 UBT、无夹具冷启动与全量 192 项自动化。基线提交记录见 [Plans/Type-Safety-Baseline.zh-CN.md](Plans/Type-Safety-Baseline.zh-CN.md) §12：`Plugins/Rureal` 提交 `9e4ebbc`、`59093b3`、`62ed5d6` 与文档提交，父仓库已提交示例配套改动并固定子模块指针，插件工作树排除生成物后干净。当前已具备 Editor 回归基线，类型安全整体验收和发布验收仍开放；干净检出完整重建、Game/Shipping、PIE/热重载、Cook/Package、Miri、UE 5.8 快照与发布复核仍未验证。

| 检查 | 最近结果 | 证据 |
| --- | --- | --- |
| 构建与无夹具冷启动 | UE 5.9 宿主增量构建成功；无夹具冷启动仅加载 `my-module`，类注册/实例创建成功，`Rureal.InteropBitfields` 1/1 通过，退出码 0 | `Saved/Logs/Round16-UBT.log`、`Round16-Cold-NoFixtures.log` |
| UE 自动化 | 192/192 通过，0 失败/跳过/崩溃；发现 192 项，重点用例和 Benchmark 通过；临时夹具清理；目标收据前后 SHA256 一致 | `Saved/Logs/Round16-AutomationFixtures.log`、`Round16-Automation-before.sha256`、`Round16-Automation-after.sha256` |
| 夹具清理 | 测试后无临时 DLL/清单残留，目标收据与 `TargetMetadata.json` 前后一致 | `Saved/Logs/Round16-Automation-before.sha256`、`Round16-Automation-after.sha256`；当前 `Binaries/Rust/Win64` 列表 |
| Rust 工作区 | 完整 9 个 workspace 成员通过：**904 passed / 0 failed / 1 ignored**（`xtask` 120→121，新增指纹夹具隔离契约测试；其余 8 个 crate 数量与 2026-12-21 基线一致），低调试信息/离线锁定参数 | `Saved/Logs/Rust-workspace-round16.log`、`Rust-workspace-round16/` |
| Rust 格式 | 本次只读复跑 `cargo fmt --all -- --check` 退出码为 0；Round16 目录 `cargo-fmt-check.log` 为 0 字节；历史 58 个文件整理见 `Rust-workspace-_q8usen8/comparison.json` | 插件 `Rust/` 下命令输出；`Saved/Logs/Rust-workspace-round16/cargo-fmt-check.log` |
| 发布契约 | `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` 退出码为 0，输出 `Source/index precheck only`（host ABI v6、class ABI v24、type ABI v9、schema v3、IR v2、脚本类型 31、能力位 15、能力种类 31），仅源码与 Git 索引预检，不构成发布验收 | 插件根目录执行该命令；覆盖范围见[检查脚本](../Build/Scripts/Test-RurealReleaseContract.ps1)；输出记录见[基线文档](Plans/Type-Safety-Baseline.zh-CN.md) §5.1 |
| 类型安全基线（2026-12-22 提交固化） | 已提交插件 `9e4ebbc`/`59093b3`/`62ed5d6` 与文档提交，父仓库配套提交并固定 `Plugins/Rureal` 指针；排除生成物与本地产物后工作树干净；提交后复跑 `cargo fmt --all -- --check`、`Test-RurealReleaseContract.ps1` 退出码 0，`cargo test -p xtask --offline` 121 passed | [Plans/Type-Safety-Baseline.zh-CN.md](Plans/Type-Safety-Baseline.zh-CN.md) §12 |
| 真实 DLL 指纹门禁 | 四个独立夹具变体逐次临时投放并在 UE 5.9 冷启动验证：缺失/空/不匹配均在 `rureal_entry` 前拒绝并输出对应诊断，入口标记未写入；匹配对照通过并写入入口标记；移除变体并重投对照后重启恢复；四轮 `Rureal.InteropBitfields` 均 `Success`、退出码 0，`my-module` 每轮正常加载 | `Saved/Logs/Verify-20261222-Fingerprint-{Missing,Empty,Mismatch,Match}.log`、`Verify-20261222-Cold-NoFixtures-AfterFingerprintGate.log`、`FingerprintGate-markers-*` |
| 指纹门禁自动化脚本 | 新增 `Build/Scripts/Test-RurealFingerprintGate.ps1`（参数化 Project、Editor/Engine、Target、Configuration、Platform、Architecture、LogDir、MarkerDir、RunId 等）；真实 UE 5.9 运行 runId `20261222-174839` 退出码 0，missing/empty/mismatch/match 断言通过并清理 8 个临时 DLL/清单，`Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留，清理后无夹具冷启动仅加载 `my-module`，目标收据前后 SHA256 一致；复跑 xtask 121 passed、格式检查与发布契约预检通过 | `Saved/Logs/FingerprintGate-20261222-174839-summary.log`、`FingerprintGate-20261222-174839-receipt.json`（SHA256 `8886e51931f1993d940c8de3e849387445ff73ba2dd88aa2b070b0773fee309a`）、`FingerprintGate-automation-script.console.log` |
| 指纹夹具清理与收据 | 无 `rureal_fingerprint_*` DLL/清单残留，`Binaries/Rust/Win64` 仅保留 `my_module-74e635b2c69c008f.dll`、`my_module-78a2072dd53019f5.dll`、`my-module.Development.Editor.RurealLoad.json`；`RurealExampleEditor.target` SHA256 `b07e3042c7c4cf7c2930c6e6deb77ac10e6dcc4d93de20716c46de6febc93594` 与 `TargetMetadata.json` SHA256 `63538f36a50dc163668a7043a535f0d666213d940538730ab383473138be4ec5` 前后一致 | 本轮命令输出与清理核对 |
| Rust/xtask 定向检查 | `cargo test -p xtask --offline` 121 passed / 0 failed；`cargo fmt --all -- --check`（及四个独立夹具 `cargo fmt -- --check`）通过 | 插件 `Rust/` 下本轮命令输出 |

日志路径相对示例工程的 `Saved/Logs/`。无夹具冷启动和全量自动化在测试开始前各记录了 13 条 `Condition failed`，来源尚未定位。冷启动禁用了 EOS，`LogFab` 另报 1 条 EOS 未初始化错误；2026-12-22 指纹门禁各轮日志同样复现 13 条 `Condition failed` 与 1 条 EOS 错误，来源仍未定位。

Round16（2026-12-22 18:23–18:26）已重新执行增量 UBT 构建、无夹具冷启动与全量 192 项自动化；2026-12-22 已完成第 2 步提交固化（提交与验证见基线文档 §12）。仍未从干净中间目录做完整重建，Game/Shipping、PIE/热重载/Cook/打包、Miri、UE 5.8 快照及类型安全整体/发布验收仍未验证。

Rust 工作区源码中唯一显式忽略的用例是 [`production_uht_typed_adapters_and_player_controller_rpc`](../Rust/crates/rureal-codegen/tests/generated_typed_thunk.rs#L374-L376)。它要求 `RUREAL_REFLECTION_DIR` 指向包含 Rureal 模块的 UE 5.8 目标所导出的 UHT 分片目录。

全量日志中 `FastPathParity` 通过，直连命中 0/29，含预设的未命中。[Actor 读取断言](../Source/Rureal/Private/Runtime/RsFastPathFixture.cpp#L107-L135)在 UE 5.9 下检查直连返回可回退状态、反射读取结果符合预期。UE 5.8 的直连命中分支仍待实测。

## 开发顺序

### 1. 收尾类型安全工作 · 已完成（2026-12-22 收尾回归）

1. ~~格式整理~~（已完成，2026-12-21）：58 个 Rust 文件执行 `cargo fmt --all`，`cargo fmt --all -- --check` 退出码 0；格式改动和行为改动分开审查，保留工作树中已有的用户修改。
2. 按真实调用关系继续核查剩余兼容接口——`OwnedScriptValue`/`ToOwnedScriptValue`、`CallBuffer` 主体、旧反射回调、`RurealValue` 读写兼容桥，以及属性读写适配。本轮已删除 `CallBuffer` 的四个无调用 Text/Soft 存根和 `ObjectPtr::handle`，保留 `Base::object` 与 keyed ABI 兼容回调；`SoftClassPtr::load`/`load_async`（`AsyncClass` 轮询输出）和 `reflection::load_class` 改为 `ScriptResult` 并保留非拥有 `UClass`，示例工程 `my-module` 的 `object_ref_probe` 已适配。异步加载共享内部状态改用 `ScriptResult`，保留空路径、非法 UTF-8、缺少绑定和无效主资产 ID 的具体错误码；公开 Future 输出、取消、销毁和无锁唤醒语义保持不变。同步对象、主资产和软引用加载已增加内部 `ScriptResult` 桥接，公开 `Option` 包装保持不变；`reflection::load_object` 现在保留缺少反射绑定的 `BindingsUnavailable`，`DataTable::load` 保持兼容包装。沿生成器、宏、手写实现和脚本调用方继续标明保留用途、替代路径和对应测试，仅删除确认已无依赖的实现。
3. 检查类型身份、所有权与借用、句柄失效、GC、跨模块卸载、错误传播以及 Rust 与宿主的双向编组。本批已审计并记录已覆盖、存在缺口和仅真实宿主可验证的范围，修复了代码生成显式路径短名回退、类句柄解析失败污染宿主注册表、`ObjectPtr` 容器键折叠，并补充对应测试；其余缺口见[审计记录](Plans/Type-Safety-Step1-3-Audit.zh-CN.md)。指纹门禁源码路径确认缺失/为空/不匹配在 `rureal_entry` 前拒绝；本轮已用四个独立 DLL 变体在真实 UE 5.9 宿主验证缺失/为空/不匹配拒绝且入口未调用、匹配对照通过并写入入口标记、移除变体重投对照后重启恢复（见[审计记录 §7](Plans/Type-Safety-Step1-3-Audit.zh-CN.md)），真实宿主自动化脚本集成已并入[Test-RurealFingerprintGate.ps1](../Build/Scripts/Test-RurealFingerprintGate.ps1)并在真实 UE 5.9 宿主端到端运行通过（见[审计记录 §7](Plans/Type-Safety-Step1-3-Audit.zh-CN.md)）。启动 13 条 `Condition failed` 与 EOS `LogFab` 在各轮日志持续复现，具体 Smoke 测试来源仍未定位，继续追查并记录能复现的条件和影响；`HostGlueUnavailable` 产品策略仍开放。
4. 每组改动先编译受影响的模块并运行对应测试，审阅生成快照和跨端契约变化。收尾时复跑 Rust 工作区、宏编译正反例和契约预检。重建 UE 5.9 宿主，先做无夹具冷启动，再临时投放匹配的夹具运行全量自动化。核对用例集合、忽略原因、夹具清理和收据完整性。

**本阶段进展（2026-12-21）**：完整 Rust 工作区 903/1 ignored 通过，UE 5.9 宿主重建、无夹具冷启动和 192 项夹具自动化均通过；启动 13 条 `Condition failed` 与 `-NoEOS` 下 EOS `LogFab` 复现但具体 Smoke 测试来源未定位。自定义 `#[uclass(path)]` 与启动诊断来源仍开放。Game/Shipping、PIE/热重载/Cook/打包未运行。

**本阶段进展（2026-12-22）**：真实 DLL 指纹门禁验证完成（不改生产运行时/公开 API/ABI/生成器输出契约/示例布局）：新增四个独立 `[workspace]` 夹具 crate（缺失导出、空指纹、不匹配指纹、匹配对照），`xtask --temporary-fixture` 白名单加入并校验路径，xtask 测试 121 项通过、`cargo fmt --all -- --check` 通过、发布契约预检通过；真实 UE 5.9 宿主逐次冷启动确认缺失/空/不匹配均拒绝并输出 `RsModuleFingerprint` 诊断、入口标记未出现、`my-module` 正常加载、`Rureal.InteropBitfields` 每轮 1/1 通过退出码 0；匹配对照通过并写入入口标记；移除变体并重新投放对照后重启恢复加载（本轮未单独执行 `rureal.Reload` 控制台命令）；全部临时 DLL/清单已清理，目标文件与 `TargetMetadata.json` SHA256 前后一致。

**本阶段进展（2026-12-22，指纹门禁自动化脚本集成）**：新增 `Build/Scripts/Test-RurealFingerprintGate.ps1`，参数化 `Project`、`Editor`/`Engine`、`Target`、`Configuration`、`Platform`、`Architecture`、`SmokeFilter`、`LogDir`、`MarkerDir`、`RunId`、`TimeoutSeconds`，复用四个独立夹具与 `cargo xtask stage --temporary-fixture`；未改生产运行时/公开 API/ABI/生成器输出契约/示例布局，未把指纹夹具加入 `Rust/Cargo.toml`。真实 UE 5.9 端到端运行 runId `20261222-174839` 退出码 0（`RESULT: SUCCESS ... variants=4 noFixtures=1 residue=0`）：预检无活动编辑器与无预置夹具；missing/empty/mismatch 分别命中对应 `RsModuleFingerprint` 拒绝诊断、入口标记不存在、`my-module` 正常加载、`Rureal.InteropBitfields` `Success`、退出码 0；match 门禁通过、入口标记存在并记录 `rureal_entry invoked`、console 记录 `RUREAL_FINGERPRINT_ENTRY:rureal_fingerprint_match`、`2 module(s) loaded`、`Success`、退出码 0；finally 清理 4 个 DLL 与 4 个清单，`Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留；清理后再做无夹具冷启动仅加载 `my-module` 且 `Success`/退出码 0。目标收据 `RurealExampleEditor.target` SHA256 `b07e3042c7c4cf7c2930c6e6deb77ac10e6dcc4d93de20716c46de6febc93594` 与 `TargetMetadata.json` SHA256 `63538f36a50dc163668a7043a535f0d666213d940538730ab383473138be4ec5` 运行前/清理后/无夹具冷启动后均一致。脚本输出/摘要 `Saved/Logs/FingerprintGate-20261222-174839-summary.log`、收据 `Saved/Logs/FingerprintGate-20261222-174839-receipt.json`（SHA256 `8886e51931f1993d940c8de3e849387445ff73ba2dd88aa2b070b0773fee309a`）、脚本控制台 `Saved/Logs/FingerprintGate-automation-script.console.log`。复跑 `cargo test -p xtask --offline` 121 passed / 0 failed，`cargo fmt --all -- --check` 与四夹具格式检查通过，`Test-RurealReleaseContract.ps1` 预检通过。启动 13 条 `Condition failed` 与 `-NoEOS` 下 EOS `LogFab` 错误仍各轮复现，保持开放；`HostGlueUnavailable` 产品策略仍开放。未重建 UE 宿主，完整工作区、全量自动化及 Game/Shipping/PIE/热重载/Cook/打包本轮未运行。

**本阶段完成条件**为格式检查和上述回归通过，兼容接口有明确去留依据，影响绑定生成的类型和 ABI 行为有可重复的回归测试，已知风险和待验证范围均有记录。若测试数量变化，按新增、移除和跳过的用例逐项解释。当前不作类型安全整体验收。

### 2. 保存可回退的类型安全基线 · 已完成（2026-12-22 提交固化）

记录对应源码版本、工作树差异、目标身份、工具链、快照摘要、公开 API、ABI 指纹和测试结果。经项目维护者确认后，单独提交插件变更，在示例工程中保存配套脚本并固定 `Plugins/Rureal` 子模块指针。排除无关改动和生成产物。

**第 2 步进展（2026-12-22，只读采集）**：已建立 [Type-Safety-Baseline.zh-CN.md](Plans/Type-Safety-Baseline.zh-CN.md)，记录父/子仓库 HEAD、子模块指针与工作树 145 M + 58 D + 173 ?? 差异分类、UE 5.9 目标身份与工具链、`Cargo.lock` 状态、Reflection/Generated/`generated.rs` 摘要、公开头文件与 ABI/契约指纹、Round16 结果、应排除生成物/本地产物、建议提交拆分与待确认项。当前 `Plugins/Rureal` 仍无新提交且工作树 dirty（相对父仓库记录指针 `51093ae`），`Plugins/UnrealSharp` 指针 `c876d22` → `2c1d078` 另待确认；未提交、未移动子模块指针，不宣称基线已保存。待维护者确认归属与拆分后，按基线文档 §10 提交插件和示例配套改动、固定 `Plugins/Rureal` 子模块指针，并复核排除生成物和本地产物。

**第 2 步进展（2026-12-22，提交固化）**：`Plugins/Rureal` 子模块提交 `9e4ebbc51d8ab406db9b1cb17216c1ed25b98bb8`（§10 第 1、2 步合并的代码生成/核心/运行时原子提交）、`59093b3c4596b025db66840bc5a86604c982898b`（测试迁移到 `RurealTests` 及测试/基准夹具）、`62ed5d63b4b35cc0a9d72b0e7cc7e6da883848f4`（xtask/指纹夹具/工具脚本/benchmarks）与文档提交（最终插件 HEAD，哈希由父仓库指针提交记录）；父仓库提交 UE 5.9 迁移、`my-module` API 适配与 `UnrealSharp` 指针 `c876d22`→`2c1d078`，并单独提交 `Plugins/Rureal` 子模块指针更新。提交后复跑 `cargo fmt --all -- --check`、`Test-RurealReleaseContract.ps1` 退出码 0，`cargo test -p xtask --offline` 121 passed / 0 failed / 0 ignored；Round16 的 UBT/冷启动/192 项自动化/指纹门禁为既有证据，本轮未重跑。详细决策、排除项、未验证项与两个 `Cargo.lock` 保留记录见 [Type-Safety-Baseline.zh-CN.md](Plans/Type-Safety-Baseline.zh-CN.md) §11/§12。

**完成条件**为能够从该版本重建示例并重复关键检查。后续代码生成重构以此作为行为对照。

### 3. 重构 Cargo 绑定生成 · 待开始

按 [Cargo 绑定方案](Plans/Cargo-Bindings-Refactoring-Plan.zh-CN.md) 的 P0–P6 展开。先在干净目标上完整重导出 UHT 分片，验证首次构建顺序、增量构建、宿主实际指纹和多目标隔离，再调整输出结构。

- UHT 是当前目标原生反射声明及模块归属的唯一事实来源。分别记录声明和绑定能力，缺少安全布局证明的类型保留声明及受限原因。
- 保留全局类型索引，每个生成类型有独立文件。采用 Rust 2024 的 `engine.rs` 与 `engine/actor.rs` 布局，全程不生成 `mod.rs`。
- 引擎模块集中编译，项目和项目插件的原生模块默认独立分包。循环依赖按强连通分量合并。用户通过 `ue::模块::类型` 访问，业务脚本继续使用自己的 Cargo 工作区和 `cdylib`。
- 在 Cargo 解析脚本依赖前准备生成工作区。迁移手写扩展、入口宏、模板和部署工具，检查每个 DLL 的指纹导出，目标或指纹不匹配时停止部署。源码拆分、增量生成和编译耗时对照在本阶段统一完成。

先用独立目录核对新旧输出，迁移示例、模板和夹具后切换默认入口。复验跨包类型身份、反射回退、热重载和部署后移除旧单文件生成路径。

**完成条件**为干净工程可一次构建，Editor 和 Game 选择正确的绑定，插件增删与 UHT 一致，旧脚本的 API 迁移和行为对照通过，清理中间产物后可完整重建。

### 4. 通过真实项目改进 Rust API · 待开始

在示例工程中同时使用 Rureal 和 UnrealSharp。记录具体任务、调用代码、遇到的问题和预期行为。产品交互参考 [UnrealSharp 组件分析](UnrealSharp-Component-Analysis.zh-CN.md)，Rust 所有权、借用和错误边界参考 `gdext`。每次改动保留可复现示例和回归测试，验证现有脚本的迁移成本。

## 尚未完成的验证

类型安全整体验收仍需补齐真实宿主、Game、热重载和打包验证。影响下一阶段正确性的缺口随对应任务处理，其余验证可独立推进。每个目标和发布结论均需单独记录证据。

| 范围 | 待验证内容 |
| --- | --- |
| 运行时与工具链 | 真实宿主能力协商、完整双向编组矩阵、跨模块卸载与句柄失效、Miri、UE 5.8 真实快照用例和直连命中分支 |
| 真实产品行为 | PIE、热重载、World 清理、Game Development 与 Shipping、Cook、Package 和打包后冷启动 |
| 性能 | 对相同目标和工作负载重采生成耗时、编译耗时、调用分配和性能回归。历史数据见[类型安全基准](Type-Safety-Benchmarks.zh-CN.md) |
| 发布 | 按 [ABI 契约](Abi-Contract.zh-CN.md) 与[互操作验收规范](Interop-Alignment.zh-CN.md) 核对版本、冻结证据和发布复核结果 |
| 类型安全基线 | 基线已于 2026-12-22 提交固化（插件提交与父仓库指针见基线文档 §12）；干净检出完整重建、Game/Shipping、PIE/热重载、Cook/Package 与打包冷启动、Miri、UE 5.8 快照和发布复核仍未验证 |

## 如何更新本页

每次阶段切换或验证结果变化时，更新页首的当前阶段和下一项工作，并注明验证日期、目标、结果、证据位置及未覆盖范围。保留最近有效基线，历史执行细节放入对应阶段记录。README 只链接本页，技术契约和基准报告各自维护规范与原始证据。


**本阶段进展（2026-12-22，第 1 步收尾回归）**：完整 9 成员工作区 904 passed / 0 failed / 1 ignored（`rureal-codegen` 唯一既有忽略用例 `production_uht_typed_adapters_and_player_controller_rpc` 仍需 UE 5.8 反射快照），`cargo fmt --all -- --check` 与发布契约预检通过；`RurealExampleEditor` Win64 Development 增量 UBT 构建成功，无夹具冷启动仅加载 `my-module` 且 `Rureal.InteropBitfields` 通过，全量夹具自动化 192/192 通过、无失败/跳过/崩溃，临时夹具清理无残留，`RurealExampleEditor.target` 与 `TargetMetadata.json` 前后 SHA256 一致。启动阶段 13 条 `Condition failed` 与 `-NoEOS` 下 EOS `LogFab` 仍复现且来源未定位。Game/Shipping、PIE、热重载、Cook/打包及类型安全整体/发布验收仍未验证。

**本阶段进展（2026-12-22，第 2 步只读采集）**：建立 [Type-Safety-Baseline.zh-CN.md](Plans/Type-Safety-Baseline.zh-CN.md)，固化当前 HEAD/子模块指针、工作树差异分类、生成物摘要、API/ABI 指纹与 Round16 证据路径；未提交 Git、未移动子模块、未改生产源码/API/ABI/生成器，因此仍不宣称基线已保存。

**本阶段进展（2026-12-22，第 2 步提交固化）**：类型安全基线已按 [Type-Safety-Baseline.zh-CN.md](Plans/Type-Safety-Baseline.zh-CN.md) §12 完成插件提交、父仓库配套提交与 `Plugins/Rureal` 子模块指针固定；排除生成物与本地产物后工作树干净。提交后 `cargo fmt --all -- --check`、`Test-RurealReleaseContract.ps1` 退出码 0，`cargo test -p xtask --offline` 121 passed；Round16 的 UBT/冷启动/自动化证据未在本轮重跑。干净检出完整重建、Game/Shipping、PIE/热重载、Cook/Package 与打包冷启动、Miri、UE 5.8 快照和发布复核仍未验证。
