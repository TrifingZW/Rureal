# Cargo 绑定重构 P4 记录（2026-12-23）

> **P6 历史标注**：本记录为 P4 执行时的历史记录，保留当时内容；文中涉及的旧单文件 `generated.rs`、`render/summary.rs`、`rureal-engine/build.rs`/`rureal-engine` crate、`OUT_DIR/generated.rs`、`cargo xtask generate --legacy`、`Rust/target/rureal/generated.rs` 检查副本与过渡根级别名等旧链路径/命令已在 P6 删除或迁移，当前默认链见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md)。

本记录对应 [Cargo 绑定重构方案](Cargo-Bindings-Refactoring-Plan.zh-CN.md) §9 P4、§7.1/§7.2/§7.4/§7.5 与 [Roadmap](../Roadmap.zh-CN.md) 第 3 步。执行时保留全部未提交改动，未提交 Git，未进入 P5/P6，未切换生产默认构建/生成入口或生产反射快照。

## 1. 结论与范围

P4 在**显式隔离模式**下接通了「生成工作区 → 入口宏指纹导出 → 脚本 `cargo build` → `stage` 部署校验」整条新链路，同时保留旧单文件 `generated.rs` 默认链：

- `xtask` 新增统一模块 `bindings.rs`，集中解析目标身份、反射语料目录、显式工作区根、期望 ABI 指纹并校验已准备工作区。`generate`、`stage`、`watch`、`artifact` 与编辑器热重载共用同一套选择/验证逻辑；缺省行为不变。
- `cargo xtask generate --workspace` 在显式隔离模式下生成可直接供 Cargo 使用的目标级工作区，并在返回前校验索引、目标身份、快照哈希和受管文件摘要；缺省 `generate` 仍只写旧单文件 `generated.rs` 镜像。
- `stage --bindings-workspace <dir>` 在发现/解析脚本 Cargo 图与构建前先校验工作区已准备；`--preflight` 只做目标/语料/工作区/指纹校验不构建投放；`--expected-abi-fingerprint` 在构建后、投放前核对语料指纹并确认产物字节嵌入了该指纹。目标、语料或指纹不匹配都在部署前停止；`--all`、`--manifest`、`watch` 与开发模块选择共用相同选择逻辑。
- `rureal-macros` 的 `#[entry]` 新增显式迁移参数 `#[entry(bindings = <路径>)]`：在最终脚本 `cdylib` 中恰好生成一次 `rureal_generated_abi_fingerprint`，从生成门面 `ue::abi::RUREAL_ABI_FINGERPRINT_NUL` 返回静态 NUL 结尾指针。工作区 `bindings/src/abi.rs` 不再生成旧指纹函数，只保留常量与静态字节。缺省 `#[entry]` 保持旧链行为，避免与 `rureal-engine` 旧生成器导出的同名符号冲突（P5 再切换默认入口与迁移用户）。
- `Rureal.uplugin`、`Source/Rureal/Rureal.Build.cs`、`Build/Scripts/BuildCommands/StageRureal.cs`、`Source/RurealEditor/Private/HotReload/RsHotReload.cpp` 与 `ReflectionExporter.cs` 接入同一目标身份/显式工作区/部署前预检：热重载先以运行中宿主指纹运行 `stage --preflight --expected-abi-fingerprint`，不一致时提示重新构建 UE 目标并在关闭宿主/投放脚本前停止。`Rureal.Build.cs` 仅在显式设置 `RUREAL_BINDINGS_WORKSPACE` 时向导出器传递 `bindingsWorkspace`，导出器才调用 `generate --workspace`；生产默认仍走旧链。

**未验证边界**：本轮未在真实 UE 5.9 中编译/运行修改后的 C++/C#（`RsHotReload.cpp`、`RsModuleExportsTest.cpp`、`Rureal.Build.cs`、`StageRureal.cs`、`ReflectionExporter.cs`）与 `Rureal.uplugin` PostBuild；未重跑生产 UBT/PostBuild、编辑器/PIE/真实热重载、运行时自动化、Cook/Package/Shipping、Miri、UE 5.8 快照或性能/发布验收。既有两个脚本测试夹具（`rureal_test_fixtures`、`rureal_benchmark`）保持旧默认链，本轮通过源码静态检查与旧模板回归测试确认兼容，但未重建它们（环境无生产 UHT 反射语料/目标产物）。生产默认入口、生产 `generated.rs`、生产反射快照与生产配置均未切换。

## 2. 代码改动

| 文件 | 改动 |
| --- | --- |
| `Rust/xtask/src/bindings.rs` | 新增统一入口：`complete_identity`（默认目标名规则）、`resolve_reflection_dir`（从 `stage.rs` 提取）、`workspace_dir`（显式 `--bindings-workspace` 或 `RUREAL_BINDINGS_WORKSPACE`）、`cargo_target_dir`/`apply_build_env`（`artifact.rs` 共用）、`prepare`（目标/语料/工作区/指纹一次校验）、`verify_expected_fingerprint`、`verify_workspace_prepared`（索引身份、`snapshotHash`、`abiFingerprint`、全部受管文件 SHA256）。 |
| `Rust/xtask/src/generate.rs` | 新增显式 `--workspace [--output <dir>]` 分支：解析目标选择、校验语料、调用 `rureal_codegen::generate_workspace` 并验证生成结果；未显式指定目标时默认开发 Editor 目标。缺省路径调用旧 `rureal_codegen::generate` 写 `generated.rs`，保持旧行为。 |
| `Rust/xtask/src/options.rs` | `StageOptions` 增加 `bindings_workspace`、`expected_abi_fingerprint`、`preflight` 及参数解析；`--temporary-fixture` 明确拒绝新选项组合。 |
| `Rust/xtask/src/stage.rs` | 工作区/预检/期望指纹模式在 `resolve_stage_targets`（脚本 Cargo 图发现）之前调用 `bindings::prepare`；`--preflight` 打印校验结果后返回；`stage_target` 在写盘/部署前调用 `artifact::verify_embedded_fingerprint`；`watch` 启动循环前用同一准备校验拒绝未准备工作区；旧默认流程与收据/加载顺序/卸载安全逻辑保持。 |
| `Rust/xtask/src/artifact.rs` | 目标目录与环境变量改走 `bindings::cargo_target_dir`/`apply_build_env`；透传 `RUREAL_BINDINGS_WORKSPACE`；新增 `verify_embedded_fingerprint`（在产物字节中查找 NUL 结尾的期望指纹，未命中拒绝投放）。 |
| `Rust/xtask/src/lib.rs` | 导出 `bindings` 模块。 |
| `Rust/crates/rureal-codegen/src/lib.rs` | 导出只读 `corpus_abi_fingerprint(reflection_dir)`（验证语料并返回 artifact ABI 指纹），供 `stage`/热重载预检共用。 |
| `Rust/crates/rureal-codegen/src/render/workspace.rs` | 工作区 `bindings/src/abi.rs` 改由 `render_workspace_abi_constants` 生成：仅常量与 `pub static RUREAL_ABI_FINGERPRINT_NUL`，不再生成 `rureal_generated_abi_fingerprint` 函数。旧 `render/summary.rs` 与 `render/module.rs` 默认模板未改。 |
| `Rust/crates/rureal-sys/module_exports.inl` | 增加 `Fingerprint` 导出声明行（`rureal_generated_abi_fingerprint`，`AfterEntry`/`Optional`，返回 `HostAbi::EntryUtf8`），由宿主 `FRsModuleExports` 解析与 C++ 契约共享。 |
| `Rust/crates/rureal-sys/build_host_abi.rs` | 生成 Rust 导出宏时跳过 `Fingerprint` 行的无条件展开（只生成类型别名），由迁移后的入口宏按需生成一次，避免旧链重复导出。 |
| `Rust/crates/rureal-macros/src/macros/entry.rs` | 解析可选 `bindings = <路径>`：缺省保持旧行为；提供时生成 `#[unsafe(no_mangle)] rureal_generated_abi_fingerprint` 并静态检查为 `FingerprintFn`，返回绑定门面的静态 NUL 指纹指针。拒绝未知参数、重复参数；新增单元测试覆盖解析、展开与重复导出拒绝。 |
| `Source/Rureal/Private/Runtime/RsModuleExportsTest.cpp` | 同步 `Fingerprint` 导出行的解析顺序断言（entry 之后可选查找，未提供时为空）。 |
| `Source/Rureal/Rureal.Build.cs` | 仅当 `RUREAL_BINDINGS_WORKSPACE` 非空时在 `BuildRequest.json` 增加 `bindingsWorkspace`；默认请求字段与旧链不变。 |
| `Source/RurealGlue/Exporter/ReflectionExporter.cs` | 读取可选 `bindingsWorkspace`；仅在存在时给生成器追加 `--workspace --output <dir>` 及完整目标身份参数，默认 `xtask generate` 旧单文件路径不变。 |
| `Build/Scripts/BuildCommands/StageRureal.cs` | 新增 `-BindingsWorkspace`、`-ExpectedAbiFingerprint`、`-Preflight` 并转发到 `xtask stage`；默认参数不变。 |
| `Rureal.uplugin` | 各平台 PostBuild 在正式 `stage` 前增加同目标 `--preflight` 步骤；仍使用 `--all --versioned` 与原有目标/配置/平台/UBT 元数据参数，显式工作区通过环境变量接入，未切换默认配置。 |
| `Source/RurealEditor/Private/HotReload/RsHotReload.cpp` | 热重载在关闭宿主/构建前读取运行中宿主指纹并运行 `stage --all --versioned --editor --target-type/--configuration/--platform/--architecture --preflight --expected-abi-fingerprint`；宿主无胶水指纹或预检不一致时记录错误、通知「重新构建 UE 目标」并拒绝加载。实际 `stage` 也携带 `--expected-abi-fingerprint` 在投放前复验。 |
| `Rust/crates/rureal-codegen/tests/p3_workspace.rs` | 更新 P3 静态断言以反映 P4 只在显式 `--workspace` 分支接入，旧 `generate`、`rureal-engine/build.rs` 与导出器默认路径仍不调用 `generate_workspace`。 |
| `Rust/crates/rureal-codegen/tests/p4_pipeline.rs` | 新增隔离整链测试：生成工作区、`abi.rs` 无旧导出、索引/指纹一致；普通脚本（直接引用生成类型）与未直接调用生成类型的脚本都用 `#[entry(bindings = ue)]` 构建 `cdylib`；重复入口导出构建失败。 |
| `Rust/xtask/tests/p4_bindings.rs` | 新增测试：显式工作区生成/验证、目标与受管文件篡改拒绝、`--preflight` 匹配/过期指纹与目标不匹配在部署前停止、缺失工作区在解析脚本 Cargo 图前停止、`stage --all`/`--manifest`/`watch` 共用准备与部署（版本化库、清单、加载顺序、嵌入指纹）、旧 `generate` 默认镜像不生成工作区、旧两个夹具入口/旧模板指纹表面保持。 |

### 2.1 统一入口设计

- **目标选择**：`bindings::complete_identity` 统一调用 `identity::resolve` 与项目默认目标名规则；`stage`、`watch`、`generate --workspace` 与热重载传递的 `--target/--target-type/--configuration/--platform/--architecture` 都进入同一 `BuildIdentity`。
- **语料与工作区**：`bindings::resolve_reflection_dir` 保留 `RUREAL_REFLECTION_DIR` 显式优先和 `Targets/` 目标级拒绝回退；`verify_workspace_prepared` 验证 `RurealBindings.json` 的 `identity`、`snapshotHash`、`abiFingerprint` 以及索引内全部受管文件 SHA256。工作区检查先于 `resolve_stage_targets`，因此未准备好的工作区不会触发脚本 Cargo 图解析。
- **生成入口**：缺省 `xtask generate` 仍调用旧 `rureal_codegen::generate` 写 `Rust/target/rureal/generated.rs`；只有 `--workspace` 才调用 P3 `generate_workspace`，支持 `--output` 隔离目录并验证生成结果即可用。
- **验证/部署入口**：`stage` 在需要时先 `bindings::prepare`（目标、语料、工作区、期望指纹），构建后 `artifact::verify_library` 校验二进制头，`artifact::verify_embedded_fingerprint` 确认内置指纹，再原子写版本化库/清单与收据；`watch`、`--all`、`--manifest`、`--temporary-fixture` 与热重载均复用该流程/选择函数。

## 3. 验证命令与直接证据

### 3.1 Rust 离线测试、格式与契约/路径预检

| 命令 | 结果 |
| --- | --- |
| `cargo test -p rureal-sys -p rureal-core -p rureal-macros -p rureal-ir -p rureal-codegen -p rureal -p xtask --offline --locked --no-fail-fast` | 退出码 **0**；73 个 `test result:` 行汇总 **936 passed / 0 failed / 1 ignored**；唯一既有忽略为需 UE 5.8 反射快照的 `production_uht_typed_adapters_and_player_controller_rpc`。包含 `p4_pipeline` 1 项与 `p4_bindings` 6 项。 |
| `cargo fmt --all -- --check` | 退出码 **0**。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` | 退出码 **0**；`host ABI v6, class ABI v24, type ABI v9, schema v5, IR v4, exporter RurealGlue/0.3.0, max container depth 4, schema identity RurealSchema.json; script types 31, capability bits 15, capability kinds 31`；`Source/index precheck only`。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealPathEncoding.ps1` | 退出码 **0**；`Path encoding vectors passed: 8 (exporter + Build.cs)`。 |

### 3.2 隔离整链与 DLL 导出

在仓库外隔离临时项目（路径位于插件外的独立临时根，测试结束自动清理）用合成 Schema 5 / IR 4 快照验证：

- `cargo test -p rureal-codegen --test p4_pipeline --offline --locked`：生成 `Cargo.toml`/`RurealBindings.json`/`bindings/src/abi.rs`/`modules/...`；`abi.rs` 含 `RUREAL_ABI_FINGERPRINT_NUL` 且无 `fn rureal_generated_abi_fingerprint`/`no_mangle`；`RurealBindings.json` 的 `schemaVersion=5` 对应身份 `RurealExampleEditor/Editor` 且 `abiFingerprint` 等于 `corpus_abi_fingerprint`。
- 工作区 `cargo build` 退出 0；随后两个独立脚本 crate 都以 `#[entry(bindings = ue)]` 构建为 `cdylib` 退出 0：
  - 普通脚本（引用 `ue::probe_mod::UProbe`）
  - 未直接调用生成类型的脚本（只导出入口）
- 对两个实际生成的 DLL 运行 `objdump -p <dll> | grep -c rureal_generated_abi_fingerprint`：均为 **1**；导出表同时含 `rureal_abi_version`、`rureal_entry` 与 `rureal_generated_abi_fingerprint`，二进制包含当前指纹的 NUL 结尾字节。重复 `#[entry(bindings = ue)]` 的构建被拒绝（测试捕获非零退出）。
- 旧默认链夹具保持：`xtask/tests/p4_bindings.rs` 的静态回归断言 `rureal_test_fixtures`、`rureal_benchmark` 仍使用旧 `#[entry]`、benchmark 保留旧 `rureal_engine::rureal_generated_abi_fingerprint` 引用、旧 `render/summary.rs` 模板仍生成该函数；未改动/未重建这两个夹具（见未验证项）。

### 3.3 `generate`/`stage`/`watch` 部署前停止与选择一致性

`cargo test -p xtask --test p4_bindings --offline --locked`（6 passed / 0 failed）直接覆盖：

- `generate --workspace --output` 生成隔离工作区并校验；改动受管文件后 `verify_workspace_prepared` 报 `digest mismatch`，后续重新生成恢复；错误目标身份被拒绝。
- 匹配的 `stage --preflight --bindings-workspace <dir> --expected-abi-fingerprint <fp>` 退出 0 且不创建 `Binaries/`；过期指纹报 `ABI fingerprint mismatch` 且不创建 `Binaries/`；错误目标报 `schema identity mismatch` 且不创建 `Binaries/`。
- 缺失工作区 + 故意损坏的项目 `Rust/Cargo.toml`：`stage --bindings-workspace <missing>` 在解析脚本 Cargo 图前报 `bindings workspace not found`（错误中不出现脚本 Cargo 解析）。
- `stage --all --versioned --bindings-workspace <dir> --expected-abi-fingerprint <fp> --load-order` 在隔离项目成功构建并部署 `probe_script-*.dll`、带完整目标身份的 `*.RurealLoad.json` 与 `RurealLoadOrder.json`；库文件含嵌入指纹。`stage --module probe-script` 开发构建选择与 `stage --manifest <script Cargo.toml> --bindings-workspace <dir>` 均使用相同目标/指纹校验并成功（后者覆盖为同版本清单）。`watch --bindings-workspace <missing>` 在进入监听前返回同一未准备工作区错误。
- 缺省 `generate --project <p>` 只写旧镜像 `generated.rs`，不创建 `Intermediate/Rureal/Bindings`；旧单文件模板保持兼容。

### 3.4 生产状态核对

- `Rust/target/rureal/generated.rs` SHA256 前后保持 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`（196,727,531 字节）。
- 未生成或修改生产 `Intermediate/Rureal/Bindings`/绑定工作区，未重导出生产反射语料，未切换生产默认 `generate`/UBT/PostBuild 配置；未修改 `Rust/crates/rureal-engine/build.rs`、`Source/Rureal/Rureal.Build.cs` 的默认 glue 路径或旧单文件模板输出契约。
- 未提交 Git；测试临时目录/生成的隔离工作区/日志均已清理，`D:/UnrealProjects/.p4`、插件 `.rureal-p4-tests`/`.p4t` 等残留为 0。

## 4. 未验证项与仍开放边界（不宣称通过）

1. **真实 UE 5.9 编译/运行未执行**：未编译修改后的 `RsHotReload.cpp`、`RsModuleExportsTest.cpp`、`Rureal.Build.cs`、`StageRureal.cs`、`ReflectionExporter.cs` 与 `Rureal.uplugin`；未运行生产或隔离 UBT/PostBuild。热重载源码接入与预检命令逻辑只由静态 diff + Rust `stage --preflight` 测试佐证，不能视为真实编辑器热重载通过。
2. **既有夹具未重建**：`Tests/Fixtures/Rust/rureal_test_fixtures` 与 `rureal_benchmark` 保持旧默认链并静态兼容；未在真实反射语料上重建（生产反射目录当前不存在）。真实 UHT 会话重导出后的宏/夹具构建仍待 P5/后续 UE 验证。
3. **显式工作区未覆盖真实手写扩展全集**：`xtask generate --workspace` 本轮使用合成快照验证可生成可用工作区；P3 的 `plane.rs` 扩展编译证据仍有效，但 `transform.rs`/`hit_result.rs`/`input.rs`/`math.rs` 等完整手写迁移、两个手写枚举能力缺口仍开放；真实项目工作区需在 P5 迁移调用方/模板与扩展声明后验证。
4. **未运行**：生产 UBT/UBT 目标选择（Editor/Game 实际构建）、生产 PostBuild `--preflight`、真实热重载/PIE/存活实例/卸载恢复、运行时自动化、Cook/Package/Shipping、Miri、UE 5.8 快照、性能/峰值内存与发布验收。上述均保持未验证。

## 5. 完成判定与复选框

- P4 四项均由隔离合成项目、Rust 离线测试、格式/契约/路径预检与 DLL 导出检查直接证据支持，已在 Plan §9 P4 勾选；旧默认链与生产默认配置保持未切换。
- 生产/真实 UE 交互（C++/C# 编译与 UBT/PostBuild、热重载编辑器实跑、既有夹具重建、完整手写扩展真实工程、运行时/性能/发布）保持未验证，不纳入本轮“通过”声明；下一开放项为 P5。
