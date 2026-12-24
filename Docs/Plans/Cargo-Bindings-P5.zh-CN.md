# Cargo 绑定重构 P5 记录（2026-12-23，真实验证与默认链切换）

> **P6 历史标注**：本记录为 P5 执行时的历史记录，保留当时内容；文中涉及的旧单文件 `generated.rs`、`render/summary.rs`、`rureal-engine/build.rs`/`rureal-engine` crate、`OUT_DIR/generated.rs`、`cargo xtask generate --legacy`、`Rust/target/rureal/generated.rs` 检查副本与过渡根级别名等旧链路径/命令已在 P6 删除或迁移，当前默认链见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md)。

本记录对应 [Cargo 绑定重构方案](Cargo-Bindings-Refactoring-Plan.zh-CN.md) §9 P5 与 §6.2/§7.3/§1.1、[Cargo-Bindings-P4.zh-CN.md](Cargo-Bindings-P4.zh-CN.md)。执行时工作树基线为提交 `81d14b55`（`docs: record type-safety baseline, contract and roadmap`）；保留全部未提交改动、未提交 Git、只做 P5、**未进入 P6**，未删除旧单文件渲染路径、`rureal-engine/build.rs` 的 `OUT_DIR/generated.rs` 引入、`Rust/target/rureal/generated.rs` 检查副本或过渡根级别名。证据日志位于项目 `Saved/Logs/P5-20261223/`。

## 1. 结论与范围

P5 的迁移实现、真实 UE 5.9 生产重导出与构建验证均已完成，并且在真实验证通过后**切换了默认构建链与默认 `#[entry]`**：

- 生产 UE 5.9 UHT 重导出升级为成对 **Schema 5 / IR 4 / `RurealGlue/0.3.0`**；生产快照身份 `RurealExampleEditor / Editor / Development / Win64 / x64 / 5.9.0`，705 分片。旧 Schema 4 / IR 3 快照被新读取器拒绝（`incompatible_version`）。
- `cargo xtask generate --workspace` 生成生产 `Intermediate/Rureal/Bindings`：11 个包、705 个模块、14,371 个类型、15,078 个文件；`RurealBindings.json` 目标身份/受管文件摘要/`snapshotHash`/`abiFingerprint` 与 `bindings/src/abi.rs` 一致；SDK 手写扩展 `math.rs`、`plane.rs`（`plane_ext`）与 `fastpath.rs`（门面重导出 `ue::fastpath`）已接入工作区。
- 真实生产工作区构建通过：`Rust/my-module`、`Tests/Fixtures/Rust/rureal_test_fixtures`、`Tests/Fixtures/Rust/rureal_benchmark` 均 `cargo build --offline` 退出码 0；对应 `Cargo.lock` 已刷新并包含 `rureal-bindings`/`rureal-engine` 生成包。
- 修复 P5 范围真实暴露的构建/迁移问题：
  1. `FPlane` 属于 `RUNTIME_VALUE_STRUCTS`，生成定义有意不实现 `RurealValue`，而默认工作区扩展此前未接入 SDK `plane.rs`；现按 `CoreUObject` 模块自动接入 `plane_ext` 并提供 `inherent:new`/`inherent:normal`/`trait:StructSync`/`trait:RurealValue`/`trait:ScriptStructInfo`。
  2. 新长包名使 Windows MSVC `link.exe` 的 rlib 路径达到 260–261 字符（`LNK1104`）；`xtask` 现解析既有 Cargo 目标目录联接并在 Windows 目标根偏长时使用 8.3 短路径基目录，保持子路径与产物文件名不变。
- 真实 UE 5.9 验证通过：生产 `RurealExampleEditor` UBT/PostBuild 退出码 0（默认链切换后 UBT5：UE 导出器默认 `--workspace --output Intermediate/Rureal/Bindings`，PostBuild `--preflight` 校验工作区并部署 `my_module-044b5652...dll`）；宿主 `UnrealEditor-Rureal.dll` 含唯一指纹 `sha256:972516a4...`；无夹具冷启动仅加载 `my-module` 且 `Rureal.InteropBitfields` Success；指纹门禁 4 变体 + 无夹具 `RESULT: SUCCESS variants=4 noFixtures=1 residue=0`；`Test-RurealAutomation.ps1` **192/192** 通过；`Test-RurealReleaseContract.ps1` 与 `Test-RurealPathEncoding.ps1`（8 向量）退出码 0；Rust 定向全量 **947 passed / 0 failed / 1 ignored**，`cargo fmt --all -- --check` 退出码 0。
- 默认切换：`xtask generate` 默认生成并校验工作区（`--legacy` 保留旧单文件镜像），导出器与 `Rureal.Build.cs` 默认准备/传递目标级工作区，`Rureal.uplugin` PostBuild 默认带 `--bindings-workspace` 预检，无参数 `#[entry]` 默认解析到 `ue` 门面。**旧单文件路径/兼容项按 P6 保留要求未删除**；`Rust/target/rureal/generated.rs` 在切换前后哈希保持 `d98bf452...`。

**P5 完成条件未全部满足（唯一明确缺口）**：`Zed` 从脚本跳转到生成类型/手写扩展、以及禁用插件后自动补全不再出现过期模块需要真实编辑器 UI/交互；本环境无 UI 自动化工具，Zed CLI 仅提供打开文件/窗口能力，无法执行或观察跳转/补全，因此**该两项保持未验证，不以源码/索引/rust-analyzer 存在冒充通过**。其余完成条件已由真实构建与真实 UE 运行证据满足；**P6 未开始**。

## 2. 代码改动

| 文件 | 改动 |
| --- | --- |
| `Rust/crates/rureal-codegen/src/render/workspace.rs`、`workspace.rs`、`render.rs`、`planning.rs`、`providers.rs`、`names.rs` | P3/P5 既有工作区门面、确定性包规划/显式依赖、`rootAliases`、`facade_reexport`、`ue` 门面与受管文件索引；工作区 `bindings/src/abi.rs` 只含常量与 NUL 静态字节。 |
| `Rust/xtask/src/generate.rs` | **默认生成并校验目标级工作区**（`--workspace` 仍接受）；新增 `--legacy` 保留旧单文件 `generated.rs` 镜像；`sdk_workspace_extensions` 按本次 UHT 模块清单接入 `math.rs`、`plane_ext`（`CoreUObject`）与 `fastpath.rs`（`Engine`/`CoreUObject`，`facade_export()`）；更新单元测试。 |
| `Rust/xtask/src/bindings.rs` | 目标 Cargo 目录解析既有 NTFS 联接并去除 Windows verbatim 前缀；目标根路径偏长时使用 Windows 8.3 短路径基目录，避免 `link.exe` `MAX_PATH`/`LNK1104`；错误提示改为默认工作区生成命令。 |
| `Rust/xtask/src/main.rs` | `generate` 帮助与用法更新为默认工作区与 `--legacy`。 |
| `Rust/crates/rureal-macros/src/macros/entry.rs` | **默认 `#[entry]` 解析到 `ue` 门面并导出一次 `rureal_generated_abi_fingerprint`**；`#[entry(bindings = <别名>)]` 仍支持；更新解析/展开单测。 |
| `Rust/crates/rureal/tests/entry_handshake.rs` | 内部测试提供最小 `ue::abi::RUREAL_ABI_FINGERPRINT_NUL` 占位以满足默认入口宏契约（不引入生产依赖）。 |
| `Source/RurealGlue/Exporter/ReflectionExporter.cs` | 请求缺失 `bindingsWorkspace` 时默认 `Intermediate/Rureal/Bindings`，生成器调用始终回传 `--workspace --output <dir>` 与完整目标身份；旧单文件渲染仍保留于代码/`--legacy`。 |
| `Source/Rureal/Rureal.Build.cs` | `BuildRequest.json` 默认写入 `bindingsWorkspace = Intermediate/Rureal/Bindings`；`RUREAL_BINDINGS_WORKSPACE` 仍可显式覆盖。 |
| `Rureal.uplugin` | Win64/Mac/Linux/LinuxArm64 PostBuild `--preflight` 与正式 `stage` 默认传 `--bindings-workspace` 目标工作区路径。 |
| `Build/Scripts/BuildCommands/StageRureal.cs` | `-BindingsWorkspace` 帮助文本更新。 |
| `Rust/xtask/src/migrate.rs` | 旧公开模块 `plane` 状态更新为 `facade-extension`（已由默认工作区自动接入）；迁移检查仍只读。 |
| `Rust/xtask/tests/p4_bindings.rs` | 更新为 `--legacy` 保留旧镜像测试，并新增“默认 `generate` 生成工作区且不写旧镜像”测试。 |
| `Rust/crates/rureal-codegen/tests/p3_workspace.rs` | 静态断言更新为默认工作区生成且 `--legacy` 旧单文件渲染保留至 P6。 |
| `Rust/crates/rureal-codegen/tests/p4_pipeline.rs` | 增加无参数 `#[entry]` 脚本 `cdylib` 构建并验证指纹嵌入/导出。 |
| `Rust/xtask/src/scaffold.rs`、`Templates/Blank`、`Templates/RustOnly`、`Tests/Fixtures/Rust`、`Rust/my-module` | P5 既有迁移保持：项目/插件脚本相对 `ue` 依赖路径区分，入口 `#[entry(bindings = ue)]`，示例 `assert_layouts()`/`AActor`/`USceneComponent`/`SystemLibrary` 迁移到 `ue`。 |
| `Build/Scripts/Test-RurealAutomation.ps1`、`Test-RurealReleaseContract.ps1`、双语文档/ABI 文档 | P5 既有的工作区身份/受管文件摘要/ABI 指纹/`bindings/src/abi.rs` 检查；本轮 README 与 ABI 文档将默认链描述更新为工作区默认、旧单文件通过 `--legacy`/旧 `build.rs` 保留至 P6。 |

## 3. 真实验证命令、退出码、日志与哈希

### 3.1 旧快照拒绝与生产 UHT 重导出

| 命令/动作 | 结果与直接证据 |
| --- | --- |
| `cargo run --offline --locked -p xtask -- generate --workspace --project ../../.. --output ../../../Saved/P5-old-schema-reject-workspace`（`Rust/` 下） | 退出码 **1**：`[incompatible_version] incompatible reflection snapshot (expected schemaVersion 5, irVersion 4; got schemaVersion 4, irVersion 3)`；未创建工作区。日志 `old-schema-rejection.log`。 |
| 基线哈希 | 旧快照 `RurealSchema.json` `5f6523daaab646f9485db821521881cc09577bfb4aa996f7c074836adcfb3d20`；`RurealModules.json` `7f8fed0074d3d795e07375bef11b392c6ebc85e3c8e673d89a666cbca4b36497`；旧 `generated.rs` `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`；旧胶水 `673314aa...`（`baseline-hashes.txt`）。 |
| `dotnet "C:/Users/TrifingZW/Epic Games/UE_5.9/Engine/Binaries/DotNET/UnrealBuildTool/UnrealBuildTool.dll" RurealExampleEditor Win64 Development -WaitMutex -Project=D:/UnrealProjects/RurealExample/RurealExample.uproject -Log=.../Editor-UBT-01.log` | 退出码 **6**（PostBuild 阶段），UHT/导出/宿主编译已完成：UHT 705 分片，`RurealSchema.json` 升级为 Schema 5 / IR 4 / `RurealGlue/0.3.0`，身份 `RurealExampleEditor / Editor / Development / Win64 / x64 / 5.9.0`。失败原因仅为 `Intermediate/Rureal/Bindings` 尚未生成（`no matching package named rureal-bindings`）。日志 `Editor-UBT-01.log`/`.console.log`。 |
| 重导出后哈希 | `RurealSchema.json` `8aaf0906bd5f09a62c5c43fa88c3d82239740e09e9ac40e3ec82677e3b1fc44b`；`RurealModules.json` `1d32da8a4faddabe00fb5f71fc5e49a159faf58a968e71e2f8ee68038a82429d`；705 个 `*.rureal.json`；默认旧单文件镜像 `Rust/target/rureal/generated.rs` 更新为 `d98bf452c27e214cdf37469190cec43674a0da7c6ce63358770cbe1281cdeea5`（196,727,531 字节）；胶水 `82b43130da3f4027e4feda0ca447a9caebf47ab8490dabde77f76b695bdc6546`。 |

### 3.2 生产工作区生成与清单核对

| 命令/检查 | 结果 |
| --- | --- |
| `cargo run --offline --locked -p xtask -- generate --workspace --project ../../..`（`Rust/` 下） | 初始退出码 **0**，`generated workspace: 11 package(s), 705 module(s), 14371 type(s), 15078 file(s)`；`ABI fingerprint sha256:972516a42767e648907afe47aece09ad0109fef3497ee028b4d6c62d29e98807`。接入 `plane_ext` 后再次生成退出码 **0** 且内容变化；最终 `RurealBindings.json` SHA256 `5e4803135a82c7a3611756d836531bbd2cde1de5ece18cc5a745d67b26e432af`。日志 `generate-workspace.log`/`generate-workspace-02.log`。 |
| `RurealBindings.json` 核对 | `identity = { version: 5.9.0, target: RurealExampleEditor, targetType: Editor, configuration: Development, platform: Win64, architecture: x64 }`；`snapshotHash = sha256:41c476e9c41fe706ba7cc0c25f842d98680ef45c8bb6eb3fbffc6be0d0dec78c`；`abiFingerprint = sha256:972516a4...`；`files` 共 15,077 条受管文件 SHA256（含 `bindings/src/abi.rs`）；`rootAliases.exported` 14,371 个无歧义类型、`conflicts` 0、`facadeModules = [{ module: Engine, name: fastpath, path: ue::fastpath }]`。 |
| `bindings/src/abi.rs` 核对 | `RUREAL_ABI_FINGERPRINT`/`RUREAL_ABI_FINGERPRINT_NUL` 均为 `sha256:972516a4...`；文件 SHA256 `df6078aad403b83fd929a6f52de773c7cf8b430c226a0b9bf270fb529c850d94`；**不含** `rureal_generated_abi_fingerprint`/`no_mangle`。 |
| SDK 扩展接入 | `engine/src/core_uobject.rs` 含 `#[path = "../../../../../Plugins/Rureal/Rust/crates/rureal-engine/src/math.rs"] mod math;` 与 `plane_ext`（提供 FPlane 手写 RurealValue/StructSync 等）；`engine/src/engine.rs` 含 `#[path = ".../fastpath.rs"] pub mod fastpath;`，门面根 `ue::fastpath` 重导出。 |
| `stage --preflight --bindings-workspace ... --expected-abi-fingerprint ...` | 退出码 **0**：`preflight ok: target=RurealExampleEditor targetType=Editor configuration=Development platform=Win64 arch=x86_64 fingerprint=sha256:972516a4...`；日志 `stage-preflight.log`。 |

### 3.3 真实生产工作区构建与 P5 暴露问题修复

| 命令 | 结果 |
| --- | --- |
| `cargo build --manifest-path ../../../Rust/my-module/Cargo.toml --offline`（首次） | 退出码 **101**：`rureal-engine` 生成代码 28 个 `E0277/E0599`，均为 `FPlane: RurealValue is not satisfied`（`RUNTIME_VALUE_STRUCTS` 的 FPlane 依赖手写 `plane.rs`，而默认扩展示例未接入）。日志 `my-module-build.log`。 |
| 修复后再次 `cargo build --manifest-path ../../../Rust/my-module/Cargo.toml --offline` | 退出码 **0**（8m45s）；刷新 `Rust/my-module/Cargo.lock`；日志 `my-module-build-02.log`。 |
| `cargo build --manifest-path ../Tests/Fixtures/Rust/rureal_test_fixtures/Cargo.toml --offline` | 退出码 **0**（8m31s）；刷新夹具 `Cargo.lock`；日志 `rureal_test_fixtures-build.log`。 |
| `cargo build --manifest-path ../Tests/Fixtures/Rust/rureal_benchmark/Cargo.toml --offline` | 退出码 **0**（8m22s）；刷新夹具 `Cargo.lock`；日志 `rureal_benchmark-build.log`。 |
| 生产 UBT 第二次尝试（未解析联接） | 退出码 **6**：阶段 `link.exe LNK1104` 无法打开路径长度 **261** 的 `librureal_bindings_unreal_sharp_runtime_glue-...rlib`。日志 `Editor-UBT-02.*`。 |
| 生产 UBT 第三次尝试（仅解析联接） | 退出码 **6**：最长 rlib 路径仍 **260** 字符（`librureal_bindings_unreal_sharp_async_blueprint-...rlib`），`LNK1104`。日志 `Editor-UBT-03.*`。 |
| 解析联接 + Windows 8.3 短路径基目录后 `UBT Editor` | 退出码 **0**（`Total time in Unreal Build Accelerator local executor: 73.35 seconds`）；PostBuild 预检与部署 `my_module-beede8d2311dab6f.dll`；日志 `Editor-UBT-04.*`。 |

### 3.4 真实 UE 5.9 默认链切换后复验与自动化

| 命令 | 结果与直接证据 |
| --- | --- |
| `dotnet ... UnrealBuildTool.dll RurealExampleEditor Win64 Development -WaitMutex -Project=... -Log=.../Editor-UBT-05.log` | 退出码 **0**（本地执行器 123.64s）；UHT 按时间戳自动运行；`RurealGlue` 默认调用 `xtask.exe generate --project ... --workspace --output .../Intermediate/Rureal/Bindings --target RurealExampleEditor --target-type Editor --configuration Development --platform Win64 --architecture x64`；生成器 `content unchanged`；PostBuild `preflight ok ... fingerprint=sha256:972516a4...`、`bindings workspace -> .../Intermediate/Rureal/Bindings`；部署 `my_module-044b56521a6b83ff.dll` 与清单（`target receipts -> 2 updated`）；日志 `Editor-UBT-05.*`。 |
| `BuildRequest.json` | `{"targetName":"RurealExampleEditor","targetType":"Editor","configuration":"Development","platform":"Win64","architecture":"x64","bindingsWorkspace":"D:\\UnrealProjects\\RurealExample\\Intermediate\\Rureal\\Bindings"}`。 |
| 产物/宿主指纹 | 宿主 `Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll` SHA256 `6af4ba7ebb59516633f1198b3f77a89100663ee2e114c7713cb3382d08ac56a0`，含唯一指纹 `sha256:972516a4...`；聚合胶水 `RurealGeneratedGlue.inl` 含 `RurealGeneratedAbiFingerprint = "sha256:972516a4..."`；`my_module-044b56521a6b83ff.dll` 导出 `rureal_generated_abi_fingerprint`（`objdump -p` 见证）并嵌入当前指纹；目标收据 `RurealExampleEditor.target` SHA256 `e9f7eb1cf19c48b33c5452dcfc4c5ce237fc650f8110f38405925e3e8c45e0d5`，`TargetMetadata.json` `d066e0b7bffbd7d2de0dbe6577a52e497c2e558bb23e96531cb8811fddfd73d5`（指纹门禁前后一致）。 |
| 无夹具冷启动（`UnrealEditor-Cmd.exe`，`Rureal.InteropBitfields`，`-NoEOS` 等既有参数，`RUREAL_FINGERPRINT_MARKER_DIR` 空目录） | 退出码 **0**；日志 `Rureal module loaded: my-module (.../my_module-044b56521a6b83ff.dll)`、`1 module(s) loaded`、`Test Completed. Result={Success}`、`**** TEST COMPLETE. EXIT CODE: 0 ****`；既有 13 条 `Condition failed` 与 EOS `LogFab` 复现；日志 `cold-switch.log`。切换前同参数冷启动亦退出 0（`cold-no-fixtures.log`）。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealFingerprintGate.ps1 -RunId P5-20261223 -LogDir .../P5-20261223 -MarkerDir .../P5-20261223/FingerprintGate-markers` | 退出码 **0**；missing/empty/mismatch 均在入口前拒绝（marker=False、`modules=1`），match 通过并写入入口标记（marker=True、`modules=2`），无夹具冷启动仅加载 `my-module`；`RESULT: SUCCESS runId=P5-20261223 variants=4 noFixtures=1 residue=0`；收据前后 `targetMatch=True metadataMatch=True`。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealAutomation.ps1 -LogPath .../automation-switch.log` | 退出码 **0**；真实执行工作区身份/清单/ABI 指纹校验（`Assert-BindingsWorkspacePrepared`）并构建/投放两个夹具；`success=192 fail=0 exit=0`；日志 `automation.console.log`/`automation-switch.console.log`。首次运行（切换前）同为 192/192、退出 0。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` | 退出码 **0**；`host ABI v6, class ABI v24, type ABI v9, schema v5, IR v4, exporter RurealGlue/0.3.0, max container depth 4, schema identity RurealSchema.json; script types 31, capability bits 15, capability kinds 31`；`Source/index precheck only`。日志 `release-contract.log`。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealPathEncoding.ps1` | 退出码 **0**；`Path encoding vectors passed: 8 (exporter + Build.cs)`。日志 `path-encoding.log`。 |
| `cargo test -p rureal-sys -p rureal-core -p rureal-macros -p rureal-ir -p rureal-codegen -p rureal -p xtask --offline --locked --no-fail-fast` | 退出码 **0**；76 个 `test result:` 行汇总 **947 passed / 0 failed / 1 ignored**（唯一既有忽略为需 UE 5.8 快照的 `production_uht_typed_adapters_and_player_controller_rpc`）；含默认入口宏展开/默认 `#[entry]` 脚本构建（`p4_pipeline`）、默认 `generate` 写工作区（`p4_bindings`）、`p5_consumers`、`p5_migration`、`entry_handshake`。日志 `rust-full-targeted-02.log`。 |
| `cargo fmt --all -- --check` | 退出码 **0**。 |

### 3.5 默认链与默认 `#[entry]` 切换记录

- **切换前**：默认导出器调用旧单文件 `xtask generate`（无 `--workspace`），脚本依赖 `rureal-engine` 的 `OUT_DIR/generated.rs`，`#[entry]` 无参数不导出指纹。基线快照 Schema 4/IR 3、旧 `generated.rs` `13b5dccf...`。
- **切换后**：`xtask generate` 默认生成并校验 `Intermediate/Rureal/Bindings`；`--legacy` 仍可只写旧单文件镜像，`rureal_codegen::generate`/`render/summary.rs`/`rureal-engine/build.rs` 的 `OUT_DIR/generated.rs` 引入均保留。导出器与 `Rureal.Build.cs` 默认准备/传递目标工作区；`Rureal.uplugin` PostBuild 默认传 `--bindings-workspace`；无参数 `#[entry]` 默认使用 `ue` 并导出一次指纹，重命名依赖仍用 `#[entry(bindings = <别名>)]`。
- **切换前后 `generated.rs` 哈希**：`Plugins/Rureal/Rust/target/rureal/generated.rs` 保持 `d98bf452c27e214cdf37469190cec43674a0da7c6ce63358770cbe1281cdeea5`（P5 重导出后值；切换前后一致，`generated-before/after-switch-ubt5.sha256`）。旧单文件检查副本未删除、未改写。
- **默认入口行为**：`p4_pipeline::generated_workspace_abi_exports_once_per_script_cdylib` 新增无参数 `#[entry]` 脚本构建，cdylib 嵌入并导出一次 `rureal_generated_abi_fingerprint`；`crates/rureal/tests/entry_handshake` 提供本地 `ue::abi` 占位验证默认解析。`my-module`、夹具与模板仍使用显式 `#[entry(bindings = ue)]`，行为与默认等价。
- **回退方式**：将 `Rust/xtask/src/generate.rs` 默认分支改回旧镜像（或仅使用 `--legacy`）、移除 `bindings.rs` 目标目录短路径解析、将 `entry.rs` 默认改回无导出并显式保留 `bindings` 分支、恢复 `Rureal.Build.cs`/`ReflectionExporter.cs`/`Rureal.uplugin` 的默认工作区注入即可回到旧默认链；旧单文件渲染/`OUT_DIR`/`target/rureal/generated.rs`/根级别名均未删除。当前未提交 Git，可直接按工作树 diff 回退。

### 3.6 Zed 验证尝试与阻塞（保持未验证）

尝试执行 `which zed zed-cli rust-analyzer`、`zed --version`、`zed --help`、检查 `.zed`/Zed `settings.json` 与 `APPDATA/Zed`：

- 可用 Zed Preview 1.34.0 与 `rust-analyzer 1.100.1`，但 Zed CLI 仅支持打开项目/文件/窗口/前台模式，**没有**无头的方式触发“从脚本跳转到生成类型/手写扩展”或“禁用插件后查询自动补全列表”的操作或返回结果；本环境也没有 UI 自动化/截图/编辑器会话工具。
- 因此未冒用源码、索引、rust-analyzer 存在或 `Rust/target/rureal/generated.rs` 检查副本作为通过证据；**Zed 跳转/补全与禁用插件后无过期模块仍未验证**。

## 4. 未验证项与仍开放边界（不宣称通过）

1. **Zed UI 行为未验证**：见 §3.6；这是 P5 完成条件剩余缺口。需要在真实 Zed 窗口中人工/UI 自动化验证：打开脚本 `use ue::...` 跳转到生成类型/手写扩展；禁用对应插件并重新构建/索引后自动补全不再出现过期模块。
2. **未进入 P6**：旧单文件渲染入口、`rureal-engine/build.rs` 的 `OUT_DIR/generated.rs` 引入、`Rust/target/rureal/generated.rs` 检查副本与过渡根级别名均按要求保留，未删除。
3. **旧单文件默认链的真实 UE 重新构建未在切换后单独复跑**：切换前 UHT1 已验证旧默认链写出 Schema5/IR4 与 `generated.rs`；切换后真实 UE 验证的是新默认工作区链；`--legacy` 由 `p4_bindings` 合成测试验证。P6 删除旧链前应补一次旧链冷构建对照。
4. **未运行**：Game/Shipping/Cook/Package/冷启动、真实热重载/PIE、Miri、性能/峰值内存基准、UE 5.8 快照、完整发布复核；`HostGlueUnavailable` 产品策略与直接并发 UHT 不安全限制仍开放。
5. 真实 UI 手工编辑产物（`Saved/P5-fingerprint-markers` 等临时标记）与夹具已清理；`Binaries/Rust/Win64` 仅保留既有生产版本化 `my-module` DLL 与清单，无 `rureal_fingerprint_*`/夹具残留。

## 5. 完成判定与复选框

- §9 P5 四项任务的实现与直接证据均已具备：迁移脚本/模板/夹具/示例（真实构建通过）；过渡根级别名/冲突记录/只读迁移检查（测试与示例 0 proposal/0 issue）；公开入口迁移与门面重导出（真实工作区构建、`ue::fastpath`/版本常量/`assert_layouts()`/`warm_up()`；**默认构建与入口宏已切换**）；自动化/发布契约/文档改为工作区身份/文件清单/ABI 检查（真实自动化 192/192、契约/路径 8 向量退出 0）。
- **P5 完成条件仍未全部满足**：新建脚本、插件模板、已有示例 `Rust/my-module` 和两个独立夹具均能在真实生产工作区构建，真实 UE 5.9 UBT/PostBuild/宿主加载/指纹门禁/自动化通过；但 **Zed 跳转与禁用插件后补全行为未验证**。因此不宣称 P5 完成，下一开放项为 Zed 两项真实编辑器验证；**P6 未开始**。
