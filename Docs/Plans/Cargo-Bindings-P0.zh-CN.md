# Cargo 绑定重构 P0 验证记录（2026-12-22）

> **P6 历史标注**：本记录为 P0 执行时的历史记录，保留当时内容；文中涉及的旧单文件 `generated.rs`、`rureal-engine/build.rs`/`rureal-engine` crate、`OUT_DIR/generated.rs`、`cargo xtask generate --legacy`、`Rust/target/rureal/generated.rs` 检查副本与过渡根级别名等旧链路径/命令已在 P6 删除或迁移，当前默认链见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md)。

本记录对应 [Cargo 绑定重构方案](Cargo-Bindings-Refactoring-Plan.zh-CN.md) §7.1、§7.3 与 §9 P0。基线提交 `81d14b55` 可回退；本轮未进入 P1+，未修改生产源码、默认生成路径、生产运行时、公开 API/ABI、生成器输出契约、用户导入或构建脚本，未提交 Git。实验产物全部位于 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0-20261222/`，记录完成后已清理。

## 1. 结论

**P0 未满足完成条件。** §9 P0 的完成条件为“清空中间产物后能启动工具、一次构建得到匹配的宿主胶水，且两个目标能独立选择正确的包”；本轮实测存在以下阻塞：

- UE 5.9 的 UHT 清单只提供 `TargetName`、`IsGameTarget` 与 `TargetSettings`，没有 `TargetType/Configuration/Platform/Architecture`。现有导出器从 `RUREAL_EXPORT_*` 环境变量和 UBT 进程命令行猜测后三项，`TargetType` 完全缺失，且 `EngineIdentity` 没有该字段。
- 现有链路中生成器只在 PostBuild 的 `cargo xtask stage` 中运行。全新构建实测先链接宿主 DLL，约 49 秒后才由 Cargo 生成胶水；宿主二进制不包含该指纹。胶水出现后未触发 UHT 的增量构建仍不重新编译宿主（makefile/包含路径沿用首次配置），不会自动采用新胶水。
- 快照读取会在清单丢失时放行；分片混用/导出中断留下混合快照时 `rureal-codegen` 仍接受并产出内容；空模块被导出器直接跳过（真实样本 705 个清单模块中 25 个无分片），仅空模块变化不可见。
- 实际宿主指纹可从二进制扫描与现有 C++ 导出符号取得，Editor 宿主对“只更新胶水未重编宿主”的拒绝路径已实测通过；但宿主构建记录尚未实现，`.target` 收据不包含指纹，Game 可执行文件路径未验证。
- §7.3 的最小离线工作区原型通过（独立包、继承工作区、项目插件外部 `--manifest`、含空格路径、Game 绑定缺少 Editor 类型按预期失败、切换绑定时 `--locked` 正确拒绝）；限制是同一工作树只能有一个活动目标、外部绝对路径可误指回 Editor、未使用真实 SDK 且未验证 `patch`。

逐项判断：

| P0 项 | 结果 | 说明 |
| --- | --- | --- |
| 1. UBT 在 UHT 前传递完整身份、跨语言路径样本、并发读取/丢失清单/导出中断/仅空模块变化 | **失败/阻塞**（附带可行性原型通过） | 身份不完整；UHT 导出器可同步启动子进程并传播错误、可登记外部依赖，但需修改生产接入；读取契约存在明确缺口 |
| 2. 实际宿主指纹与只更新胶水未重编宿主的拒绝路径 | **通过（Editor 范围）**，后续实现项明确 | 二进制扫描、导出符号、磁盘胶水 vs 宿主比对原型、真实宿主拒绝新指纹 DLL 均通过；收据/Game/持久构建记录需后续实现 |
| 3. 采集目标身份、分片摘要、旧版导出 API 清单、跳过原因、手写类型清单、宿主与 DLL 指纹 | **通过** | 基线复制到临时目录并完成汇总；临时目录已清理 |
| 4. §7.3 最小工作区（独立包、继承工作区、外部插件、无 Editor 的 Game） | **通过（最小工作区/离线原型）**，实际 UE 工程与真实 SDK 待后续 | 目标选择方式与限制已确认 |
| 5. UE 5.9 全新构建的 §7.1 生成时序与未触发 UHT 的增量构建 | **失败/阻塞（全新干净构建未完成）** | 已实际尝试全新干净构建并记录时序缺陷；Cargo 生成 `generated.rs` 编译超过 30 分钟超时；生产增量构建通过但全新增量构建未采用新胶水 |

## 2. 环境与基线

- 日期：2026-12-22；插件基线 HEAD `81d14b55`（`docs: record type-safety baseline, contract and roadmap`），父仓库与插件仓库实验前后 `git status --short` 均为空。
- UE 5.9.0：`C:/Users/TrifingZW/Epic Games/UE_5.9`；目标 `RurealExampleEditor`，Win64 x64，Development；Rust `rustc 1.100.1` / `cargo 1.100.1`；MSVC 14.52.37025。
- 磁盘：实验前 `D:` 可用 17G（`Intermediate` 17G，其中 `Intermediate/Rureal` 15G），`C:` 可用 241G；因此全新构建只在 `C:` 临时目录进行，未删除或覆盖原构建。
- 生产关键文件哈希在实验前后完全一致（临时日志 `production-baseline-before.sha256` / `production-baseline-after.sha256`，输出 `PRODUCTION_BASELINE_UNCHANGED`）：
  - `Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll` `0f6f3ae990be43d64c807781ded27f34aa6669a18d78fe8fb8618a37d6217890`
  - `Binaries/Rust/Win64/my_module-78a2072dd53019f5.dll` `78a2072dd53019f543d91baeff71b9396eaee0d12daa851917f4c130e222e060`
  - `Binaries/Rust/Win64/my-module.Development.Editor.RurealLoad.json` `e66299ee1bb1f707c85cc1d0c65f9d9268b9b5b9b6563eb8ec0335d109cd1bfb`
  - `Intermediate/Rureal/Generated/RurealExampleEditor/RurealGeneratedGlue.inl` `94e5aa6dea7122968edd3b66649a32529fbe784adc3a93a4d0dd8408836a59cf`
  - `Intermediate/Rureal/Reflection/RurealSchema.json` `597dc05937ef33ba6e860021a8d0bdd55b4f637c9866ea9c6496a0f01299ec72`
  - `Binaries/Win64/RurealExampleEditor.target` `b07e3042c7c4cf7c2930c6e6deb77ac10e6dcc4d93de20716c46de6febc93594`
  - `Intermediate/Build/Win64/x64/RurealExampleEditor/Development/TargetMetadata.json` `63538f36a50dc163668a7043a535f0d666213d940538730ab383473138be4ec5`
  - `Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.pdb` `8a9aa59a8ea89173d9ef2ff97c99b92a7daa57e1677151d21451b14085ebc323`

## 3. P0-1：UBT/UHT 身份、时序与快照边界

### 3.1 最小 UHT 导出器原型（临时，不修改生产源码）

在临时目录构建 `RurealP0Probe.ubtplugin.csproj`（引用 `EpicGames.UHT.dll` / `EpicGames.Core.dll` / `UnrealBuildTool.dll`），以 `[UnrealHeaderTool]` + `[UhtExporter(Name="RurealP0Probe", ModuleName="RurealP0")]` 运行，绕开默认导出器：

```text
dotnet Engine/Binaries/DotNET/UnrealBuildTool/UnrealBuildTool.dll \
  RurealExample.uproject <temp>/probe-manifest.json \
  -Mode=UnrealHeaderTool -NoOutput -NoDefaultExporters -RurealP0Probe
```

实测结果（临时日志 `probe-log-first.txt`、`probe-uht.log`、`probe-uht-fail.log`）：

- `Factory.Session.Manifest` 可用字段：`TargetName=RurealP0Target`、`IsGameTarget=False/True`、`RootLocalPath`、`ExternalDependenciesFile`、`TargetSettings`、`Modules`；`TargetSettings` 只有 `CompiledInObjectFormat`、`GenerateEnumMaxValues`、`ValidateModuleDependencies`、类型/函数清单路径与输入缓存开关。
- 没有 `TargetType`、`Configuration`、`Platform`、`Architecture` 字段；进程环境中 `RUREAL_EXPORT_*`、`RUREAL_TARGET_*`、`RUREAL_UE_BUILD_ID` 全部为 `<null>`；直接 UHT 模式命令行仅含项目、清单和选项参数。
- `Factory.Session.ProjectDirectory/ProjectFile/EngineVersion` 可用；`Factory.PluginModule` 可取到插件模块。
- 导出器内同步 `Process.Start` 子进程成功（返回码与标记文件均验证），说明 UHT 导出阶段可同步调用预构建生成工具。
- `Factory.AddExternalDependency(path)` 会写入清单的 `ExternalDependenciesFile`；UBT 源码 `UHTExecution.AreExternalDependenciesOutOfDate` 会在这些文件比 deps 文件新时重跑 UHT。
- 导出器调用 `Session.LogError` 后 UHT 返回 `Result: Failed (OtherCompilationError)`（退出码 6），UBT 的 `ExecuteHeaderToolIfNecessary` 会抛出 `CompilationResultException`，失败可传播。

UE 5.9 源码证据（引擎安装目录）：

- `Engine/Source/Programs/Shared/EpicGames.Core/UHTTypes.cs`：`UHTManifest` 仅 `TargetName`、`IsGameTarget`、`RootLocalPath`、`ExternalDependenciesFile`、`TargetSettings`、`Modules`、`UhtPlugins`；`UHTTargetSettings` 不含目标身份配置。
- `Engine/Source/Programs/UnrealBuildTool/System/UHTExecution.cs`（1394–1565）：UBT 在进程内调用 `UnrealHeaderToolMode.ExecuteAsync`，命令行参数仅为项目/清单、`-WarningsAsErrors`、`-installed`（以及目标的可选 `UHTAdditionalArguments`）；清单写 `TargetName` 与 `IsGameTarget`（`IsGameTarget = TargetType != Program`，Editor 与 Game 都为 true）。
- `Engine/Source/Programs/UnrealBuildTool/Configuration/UEBuildTarget.cs`（3151）：`UHTAdditionalArguments` 当前只由引擎在 `NativePointerMemberBehaviorOverride` 时设置，`TargetRules` 没有暴露给插件的同名字段。
- `Engine/Source/Programs/UnrealBuildTool/Modes/UnrealHeaderToolMode.cs`（648–810）：`Mode=UnrealHeaderTool` 可从 `-Target...` 重建 makefile/清单，或直接使用给定清单；UHT 导出器通过 `UhtSession.StepExport` 顺序执行。
- `Engine/Source/Programs/Shared/EpicGames.UHT/Tables/UhtExporterTable.cs`：`UhtExporterOptions` 支持 `Default`/`CompileOutput`，没有声明生成文件输入输出或 UBT 生成步骤的选项。

现有实现证据：

- `Source/RurealGlue/Exporter/ReflectionExporter.cs`（583–641）：`Target` 来自 `Session.Manifest?.TargetName`；`Configuration/Platform/Architecture` 从 `RUREAL_EXPORT_*` 环境变量或扫描 `Environment.GetCommandLineArgs()` 猜测，缺省回退宿主平台/进程架构与 `Configuration=Unknown`；不存在 `TargetType`。
- `Rust/crates/rureal-ir/src/model.rs`：`EngineIdentity` 只有 `version/target/configuration/platform/architecture/module`，没有 `targetType`。
- `Rureal.uplugin`（66–79）：完整身份由 PostBuild 的 `cargo xtask stage --target-type ... --configuration ... --target ... --platform ...` 传入，发生在宿主编译之后，不是 UHT 前。

**结论与阻塞证据**：UE 5.9 原生没有把完整身份传入 UHT；现有导出器依赖不稳定的进程命令行扫描且缺 `TargetType`。不改生产代码无法把完整身份绑定到本次 UBT 请求。

**建议接入方案（后续实现，P1/P2）**：

1. 在 `Rureal.Build.cs`（UBT 目标构建前已执行）生成按目标的请求文件（如 `Intermediate/Rureal/Targets/.../BuildRequest.json`），写入 `Target.Name/Target.Type/Target.Configuration/Target.Platform/Target.Architecture`；或增加插件侧 UBT 集成写入同一请求。UHT 导出器读取请求并与清单 `TargetName`/`IsGameTarget` 交叉核对，缺失或冲突直接 `Session.LogError` 拒绝。
2. 扩展 `EngineIdentity`/Schema（按 [ABI 契约](../Abi-Contract.zh-CN.md) 同步版本）加入 `targetType`，导出器只使用显式请求，禁止从宿主/命令行/目录名推断。
3. 构建时序：已验证 UHT 导出器可在 UHT 内同步调用预构建生成工具、登记外部依赖并传播失败；可采用该方式生成胶水。同时 `Rureal.Build.cs` 必须**无条件**注册 `Generated/` 包含根与胶水输入输出（不能以目录存在为条件），否则全新构建与首次增量构建都会错过包含路径/依赖（见 §7）。
4. 对 UHT 被跳过（源码/规则未变）但生成工具版本、手写适配器或空模块集合变化的情况：将工具版本/适配器/配置和模块清单登记为 UHT 外部依赖（已验证 deps 文件可触发 UHT 重跑），空模块变化需进入 manifest/快照并比较模块集合；若 UHT 仍会跳过，需增加独立的 UBT 生成步骤（声明输入输出、位于 UHT 后与编译前），不能只依赖 PostBuild。任何方案都不应在 `ModuleRules` 构造函数内启动 Cargo。

### 3.2 跨语言路径样本

按源码原样在临时 Rust 程序与 PowerShell/C# 中执行路径组件编码（`render_cpp.rs::encode_path_component` / `Rureal.Build.cs::EncodePathComponent`）：

| 输入 | Rust | C# |
| --- | --- | --- |
| `RurealExampleEditor` | `RurealExampleEditor` | `RurealExampleEditor` |
| `My Target` | `My%20Target` | `My%20Target` |
| `Módulo/名前` | `M%C3%B3dulo%2F%E5%90%8D%E5%89%8D` | `M%C3%B3dulo%2F%E5%90%8D%E5%89%8D` |
| `a%b` | `a%25b` | `a%25b` |
| 空字符串 | **`%00`** | **空字符串** |
| `A_B-c9` | `A_B-c9` | `A_B-c9` |
| `x.y` | `x%2Ey` | `x%2Ey` |
| `😀` | `%F0%9F%98%80` | `%F0%9F%98%80` |

除空路径组件外逐字节一致；空组件 Rust 输出 `%00`，C# 输出空串。当前导出器 `validate_engine_component` 拒绝空 target/module，所以现有样本不受影响，但接入前应固定共用测试向量或共享编码实现。日志：`path-rust.tsv`、`path-csharp.tsv`。

### 3.3 并发读取、丢失清单、导出中断、仅空模块变化

使用从仓库拷贝到临时目录的 xtask 库（`p0harness`，离线构建）调用 `identity::collect_schema` / `identity::verify_corpus_identity`，并对真实 680 分片语料做变体：

| 场景 | 结果 |
| --- | --- |
| 完整基线（Editor/Development） | `collect_schema` OK（`sha256:001a...`，680 分片），`verify_corpus_identity` OK |
| 同一基线请求 `Game/Shipping` | 仍 **OK**：`RurealSchema.json` 只有 `schemaVersion/irVersion/exporterVersion/hash/shards`，没有 `identity` 块，无法拒绝错误目标 |
| 删除 `RurealSchema.json`（丢失清单） | `collect_schema` OK，`verify_corpus_identity` **OK**（`identity.rs` 第 289 行 `NotFound => return Ok(())`） |
| 修改一个分片（`engine.configuration` 改为 `Shipping`） | `verify_corpus_identity` 报 shard hash mismatch；但 `xtask generate` **退出 0**，生成新指纹 `sha256:c56e...` 并接受混合身份 |
| 删除一个分片 | `verify_corpus_identity` 报清单列出但语料缺失；`xtask generate` 在没有校验清单时仍可处理剩余分片 |
| 丢失清单时运行 `xtask generate` | 退出 0，生成 `sha256:37d2...`（与基线相同），生成器完全不读取 `RurealSchema.json` |
| 并发写入 | `ReflectionExporter` 有同进程锁 + `.rureal-export.lock`（`FileShare.None`），单文件临时文件 + 原子替换；但**读取方没有锁/事务代次**，跨分片无一致性校验（上条混合分片接受即并发读取/中断的失配路径），且 `RurealSchema.json` 在分片之后才写 |
| 导出中断 | 单个分片原子写入不会撕裂，但可能留下部分新分片+旧清单；若清单仍在，`xtask stage` 的 `verify_corpus_identity` 可发现分片缺失/哈希不符；`rureal-codegen`/`rureal-engine/build.rs` 不校验清单，可消费混合快照；`WrittenShards.Count == 0` 时不写 `RurealSchema.json`，旧清单保留 |
| 仅空模块变化 | 导出器第 166–168 行在 `Classes/Structs/Enums` 均为空时 `continue`；真实 UHT 清单 705 个模块只产出 680 个分片，25 个模块被省略（如 `AudioSynesthesiaCore`、`WebBrowser`、`WidgetCarousel`、`SwarmInterface`、`TargetDeviceServices`、`UnrealEdMessages` 等）；空模块增删不改变分片集合与 schema 哈希。UHT 原型确认空模块会出现在 `Manifest.Modules` 中（Probe 的 `RurealP0` 无声明仍有记录） |

因此 P0-1 的“丢失清单/导出中断/仅空模块变化”契约要求目前均未满足，属于 P1/P2 必须修正项。相关源码：`ReflectionExporter.cs` 124–224、166–196、1797–1866；`Rust/xtask/src/identity.rs` 209–350；`Rust/crates/rureal-codegen/src/generator.rs` 41–120；`Rust/crates/rureal-engine/build.rs` 15–65。日志：`baseline-summary.stdout`、`gen-lost.*`、`gen-mod.*`。

## 4. P0-2：实际宿主指纹取得与只更新胶水拒绝路径

### 4.1 取得方式验证（Editor）

- 生成胶水 `RurealGeneratedGlue.inl` 与全部 681 个 `.inl` 注释中的 `abiFingerprint`：`sha256:37d2117f549dfc2aef4f146a9578fd8ea11b97996c41bf78adf32e3d6ae04e8b`；`generated.rs` 的 `RUREAL_ABI_FINGERPRINT` 与之相同。
- 宿主 DLL `Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll` 二进制中恰好包含 1 个 64 位十六进制 `sha256:` 指纹，值同上；`Strings` 方式需用严格 `sha256:[0-9a-f]{64}` 正则，因为二进制还含测试字面量 `sha256:abc`/`sha256:def`（临时全新构建 DLL 中确认）。
- `dumpbin -exports UnrealEditor-Rureal.dll`：宿主当前导出符号 `?GetGeneratedAbiFingerprint@Generated@Rureal@@YAPEBDXZ`（`Rureal::Generated::GetGeneratedAbiFingerprint()`），可直接读取编译进二进制的值；符号是 C++ 修饰名，不是稳定 ABI。
- 脚本 DLL `my_module-78a...dll` 与旧 `my_module-74e...dll` 均导出 `rureal_generated_abi_fingerprint`，二进制各恰含 1 个上述指纹。
- `Binaries/Win64/RurealExampleEditor.target` 包含 `Version.BuildId=61469031`、`TargetName/Type/Configuration/Platform/Architecture`，但**不包含生成胶水指纹**（搜索 64 位指纹出现 0 次）；磁盘 `.inl` 或 `.target` 都不能单独证明编入宿主的值。临时原型脚本 `host_fingerprint_probe.ps1` 通过扫描宿主二进制并比对全部 `.inl` 指纹，基线返回 `host_matches_glue=true`。

### 4.2 只更新胶水未重编宿主拒绝路径

- 在临时语料修改一个分片的 `engine.configuration` 后重新运行 `xtask generate`，得到目标相同但指纹不同（`sha256:c56eaabdb06b26efef02366368c2943567a20e0d57a3d4a8c685853313059b23`）的临时胶水，模拟“生成胶水已更新、宿主二进制未重编”；宿主二进制仍为 `sha256:37d2...`。原型脚本对该组合返回 `host_matches_glue=false`（退出 3），基线返回 true（退出 0）。日志：`host-fingerprint-baseline.json`、`host-fingerprint-glue-updated.json`。
- 构建临时 `rureal_glue_only.dll`（导出 `abi_version=6`、指纹 `c56e...`、带入口标记的 `rureal_entry`），临时投放到 `Binaries/Rust/Win64` 并用 UE 5.9 `UnrealEditor-Cmd` 冷启动执行 `Rureal.InteropBitfields`（完整命令与现有脚本一致，`-Log` 在临时目录）。结果：日志出现 `generated ABI fingerprint mismatch (host 'sha256:37d2...', module 'sha256:c56e...')`，入口标记目录为空，仅 `my-module` 加载（`1 module(s) loaded`），自动化 `Success`，退出码 0；临时 DLL/清单已删除，生产哈希复核不变。日志：`glue-only-host.log`、`glue-only-host.console.log`。
- 同轮运行 `Build/Scripts/Test-RurealFingerprintGate.ps1`（新 runId `p0-20261222`，LogDir/MarkerDir 在临时目录）：missing/empty/mismatch/match 四个夹具全部 PASS 且清理，`mismatch` 日志打印宿主 `sha256:37d2...` 并在入口前拒绝，match 写入入口标记并正常加载 2 个模块；无夹具冷启动仅加载 `my-module`；残留 0；收据前后哈希一致。日志：`FingerprintGate-p0-20261222-summary.log`、`FingerprintGate-p0-20261222-receipt.json` 及同前缀日志。

### 4.3 只能后续实现的部分

- 宿主构建记录（在链接成功后、`stage` 部署前提交完整目标身份、引擎 BuildId、宿主二进制标识、生成代次与编入 ABI 指纹）尚未实现；当前 `xtask receipt.rs` 只修补 `.target`，不含胶水指纹。
- 从实际产物读取指纹在 Editor DLL 上可用二进制扫描/导出符号；Game 单体可执行文件未构建验证（无 Game 构建），导出符号在单体/Shipping 下是否保留未知，需要在 P4 的构建集成中实测。
- 完整模式必须在本轮胶水指纹不匹配/过期/缺失时于编译期或部署前拒绝；当前 `RsModuleFingerprint.cpp`（20–43、66–93）仍允许 `HostGlueUnavailable` 旧握手，宿主缺少胶水不失败。
- 运行中的热重载需要核对运行中宿主返回的身份与指纹；本轮未涉及。

## 5. P0-3：基线数据采集

基线生成物（`Intermediate/Rureal/Reflection/` 全部 680 分片 + `RurealSchema.json` 与 `Intermediate/Rureal/Generated/RurealExampleEditor/` 681 个 `.inl`）已复制到临时目录 `work/baseline/`（约 101MB），汇总文件 `work/baseline/summary.json`，记录后随临时目录清理。核对结果：

- 全部分片 `engine` 身份一致：`5.9.0 / RurealExampleEditor / Development / Win64 / x64`（680/680）；没有 `targetType` 字段。
- `RurealSchema.json`：`hash=sha256:001a460fe9cb9213bb26629f2c7df6299b8b1d2fe7683c6030a626e33bf2197e`；按分片清单重算哈希一致；680 个分片清单哈希逐项匹配，无缺失/多余分片。
- 类型统计：Class 10368、Interface 383、Struct 25、Enum 3595；类/接口内函数 22697、属性 31721；`externalTypes` 去重后 4917 个，其中 3243 个引用路径在本次全部分片中找不到定义（清单为 `work/baseline/unresolved-external-types.txt`，样例见 `summary.json`），仍需逐项分类。
- 模块覆盖：UHT 清单 705 个模块，导出 680 个分片；25 个无分片模块（例：`AudioSynesthesiaCore`、`AudioWidgetsCore`、`AutomationMessages`、`AutomationWindow`、`DataflowMedialSkeleton`、`FileSandboxCore`、`GeometryFlowCore`、`IKRigUAF`、`LocalizableMessage`、`MassCore`、`MessagingRpc`、`ModelViewViewModelDebugger`、`OpenExrWrapper`、`PortalMessages`、`PortalRpc`、`RewindDebuggerRuntime`、`SessionMessages`、`SlateReflector`、`StateStream`、`StateTreeDeveloper`、`SwarmInterface`、`TargetDeviceServices`、`UnrealEdMessages`、`WebBrowser`、`WidgetCarousel`）。
- 旧版导出 API 清单：由临时重新生成（与生产 `Intermediate/Rureal/Cargo/.../e7338215a2ae08f9/out/generated.rs` SHA256 完全一致）的 `generated.rs` 提取，`generated.rs` 196,727,440 字节，SHA256 `6ef22c95f46d05fa67ab5db5c15b319699c7174fa054fa8a1141b161664cef41`；清单 `work/baseline/old-export-api.txt` 共 193,132 行、SHA256 `3a4319ef6a5c7dc24d4bb2570e395117231033e0fbec3252f39cbd6fa1307852`；按正则分级计数：`pub const` 38273、`pub struct/enum/type` 14371、`pub fn` 140487、`mod` 1（该清单仅为名称级清单，未包含完整签名）。
- 跳过原因（生成器 stderr，14621 条 `skipped` + 71 条导出诊断）：
  - `missing-struct`（引用未导出的结构体）11085；`unsupported-owned-frame-slot` 1805；`property-named-setter` 310；`property-constrained-write` 273；`delegate-param-type` 214；`blueprint-event-dispatch` 202；`property-named-getter` 167；`custom-thunk` 122；`property-replacement-unsupported` 93；`delegate-call-frame` 91；`unsupported-type` 68；`optional-call-frame` 61；`delegate-return` 42；`fname-hash-call-frame` 39；`weak-object-call-frame` 22；`unsupported-container-element` 18；`property-replacement-type` 5；`field-path-call-frame` 4。
  - 导出器诊断：67 条 `unsupported_member_shape`、4 条 `unsupported_callable_signature`。
- 手写类型清单（`Rust/crates/rureal-engine/src/`）：
  - `hit_result.rs`：手写 `FHitResult`、`FLatentActionInfo`、`ETraceTypeQuery`（`/Script/Engine.ETraceTypeQuery`）、类型别名 `UPhysicalMaterial = WeakObjectPtr<marker::UObject>`；包含 `StructSync`/`RurealValue`/`ScriptStructInfo`/`ScriptTypeMeta` 手写实现。
  - `transform.rs`：手写 `FTransform`（`/Script/CoreUObject.Transform`），不来自生成器镜像白名单。
  - `input.rs`：手写 `FInputActionValue` 与 `EInputActionValueType` 枚举（`/Script/EnhancedInput.EInputActionValueType`）。
  - `math.rs` / `plane.rs`：对生成镜像 `FVector`、`FVector2D`、`FRotator`、`FQuat`、`FLinearColor`、`FPlane` 的扩展方法与 trait 实现。
  - 需注意 `generated.rs` 中同时存在 `ETraceTypeQuery`、`EInputActionValueType`、`UPhysicalMaterial` 的生成定义，`lib.rs` 用显式 `pub use` 覆盖通配重导出（`pub use generated::*` 在 29 行），属于 P1/P3 迁移时必须消除的重复身份/可见性风险。
- 宿主/DLL 指纹：
  - 宿主 `UnrealEditor-Rureal.dll`（SHA256 `0f6f3a...`）：嵌入 `sha256:37d211...`；导出 `?GetGeneratedAbiFingerprint@Generated@Rureal@@YAPEBDXZ`。
  - 加载 DLL `my_module-78a2072dd53019f5.dll`（SHA256 `78a207...`）：导出 `rureal_generated_abi_fingerprint`，嵌入 `sha256:37d211...`；旧 DLL `my_module-74e635b2c69c008f.dll`（SHA256 `74e635...`）同样嵌入该指纹但未被清单引用。
  - 加载清单 identity：`targetName=RurealExampleEditor,targetType=Editor,configuration=Development,platform=Win64,arch=x86_64,ueBuildId=61469031,schemaHash=sha256:001a...`；`libraryHash` 与加载 DLL 一致。
  - `.target` 收据含 `BuildId=61469031`、`TargetType=Editor`、`Configuration=Development`、`Platform=Win64`、`Architecture=x64`，不含胶水指纹。

## 6. P0-4：§7.3 最小工作区离线实验

在临时目录构造最小工作区（桩 SDK `rureal`、桩绑定包 `rureal-bindings`/`rureal-bindings-engine`、Editor 专有模块 `rureal-bindings-proj-plugin` 与 Game 专有模块 `rureal-bindings-game-only`、`engine.rs + engine/actor.rs` 与 `foo.rs + foo/` 布局），全部命令加 `--offline` 且 `CARGO_NET_OFFLINE=true`；旧构建未触碰。日志：`workspace-experiment.log`、`workspace-experiment-summary.json`。

| 场景 | 命令/方式 | 结果 |
| --- | --- | --- |
| 独立包（Editor） | 在 `worktree-editor/Rust/my-module` 执行 `cargo check --offline`，使用工作树 `.cargo/config.toml` 的 `target-dir` | 退出 0（约 0.6s）；用 `.cargo/config.toml` 输出到 `cargo-out`；`cargo metadata` 中 `rureal-bindings` 唯一来源为 `worktree-editor/Intermediate/Rureal/Bindings/bindings` |
| 重命名依赖/feature/target 依赖/构建脚本/相对资源/未提交修改 | 同包 `--features extra`；`build.rs` 读取 `data.txt` 写入 `OUT_DIR`；修改 `data.txt` 后构建 | 退出 0（约 0.5s）；`my-module` rlib 中可见新资源字符串和 build-info；metadata 源码指向当前工作树 |
| 继承工作区 | `worktree-editor/Rust/my-workspace` 根 `[workspace.dependencies]` 提供 `ue`/`rureal`/`localdep`，成员使用 `version.workspace/edition.workspace/publish.workspace` 与 `ue.workspace = true` | 退出 0（约 0.4s）；metadata 唯一 SDK 来源正确 |
| 项目插件外部 `--manifest` | 从无关当前目录运行 `cargo check --offline --manifest-path worktree-editor/Plugins/MyPlugin/Rust/plugin-script/Cargo.toml` | 退出 0（约 0.4s）；相对 `../../../../Intermediate/Rureal/Bindings/bindings` 解析正确，metadata 唯一来源正确 |
| 含空格路径 | `worktree editor space` 下 `cargo check` | 退出 0（约 0.4s）；metadata 路径正确 |
| Game 工作树 | `worktree-game`（无 Editor 类型，含 Game 专有模块）`cargo check`、继承工作区 | 退出 0（约 0.4–0.6s）；metadata 仅含 Game 绑定/模块，无 `worktree-editor` 包 |
| Game 引用 Editor 独有类型 | 临时脚本引用 `ue::engine::UEditorOnly` | 退出 101，`error[E0425] cannot find type UEditorOnly in module ue::engine`，符合预期 |
| 外部插件绝对路径误指 Editor | `outside-plugin/script/Cargo.toml` 绝对指向 `worktree-editor/Intermediate/Rureal/Bindings/bindings`，按 Game 预期校验 | 构建退出 0（约 0.4s），但 metadata 校验发现来源为 Editor 绑定；说明必须在目标构建前校验 `cargo metadata` 的包来源，无法保证一致时停止 |
| 同一工作树切换活动目标 | 将 `worktree-editor/Intermediate/Rureal/Bindings` 替换为 Game 绑定后跑 `cargo check --locked`，再去掉 `--locked` | `--locked` 退出 101（`cannot update the lock file ... because --locked was passed`）；去掉后退出 0 并更新 `Cargo.lock`（加入 `rureal-bindings-game-only`、移除 Editor 模块）；切回 Editor 时 `--locked` 同样拒绝，解锁后退出 0 且锁文件恢复原内容 |
| 清单/配置不被改写 | 比较实验后全部 `Cargo.toml`/`.cargo/config.toml` 哈希与生成内容 | 工具与 Cargo 未改写用户清单/全局配置；仅 `Cargo.lock` 按前述切换按需变化 |

**确认的目标选择方式与限制**：

- 采用固定 `<Project>/Intermediate/Rureal/Bindings/` 作为工作树当前活动目标的绑定工作区；用户清单使用相对路径 `../../Intermediate/Rureal/Bindings/bindings`（继承工作区通过 `workspace.dependencies` 共享）；每个并行目标需独立工作树（各自保留相同相对路径与原始清单结构），同一工作树内切换目标必须显式重新生成并刷新 `Cargo.lock`，`--locked` 会按预期拒绝未同步的锁文件。
- 项目内插件可用相对路径；项目外/外部 `--manifest` 相对路径无法直接指向工作树，需要绝对路径或额外配置，可能误指回 Editor；需在构建入口校验 `cargo metadata` 每个包来源、依赖图无重复 SDK 来源，无法保证时报告具体路径并停止。
- 本轮为桩 SDK 最小工作区，未验证真实 `rureal-bindings` 生成工作区、真实 crate 编译成本、`[patch]`（无 registry 依赖未触发）、target 专属依赖矩阵的完整组合以及 UE Game 目标构建；这些在 P3/P4 用真实工程复验。

## 7. P0-5：UE 5.9 全新构建时序与未触发 UHT 的增量构建

### 7.1 全新干净构建尝试（临时副本）

使用 `git archive HEAD` 将父仓库与插件已提交源码复制到 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0-20261222/work/clean-project`（仅 11MB，无任何 `Intermediate/Binaries/target`），用引擎 `UnrealBuildTool.dll RurealExampleEditor Win64 Development -Project=<temp>/RurealExample.uproject` 构建：

- **尝试 1（无 `.git` 的归档副本）**：UBT 自适应 unity 将项目/插件源码全部排除出 unity（未找到 Git 工作集信息），编译进行到 214 个动作时 `RurealTests` 失败：`RsFrameReuseTest.cpp`、`RsTypedThunkRpcBoundaryTest.cpp` 缺少对 `Source/RurealTests/Public/RsTestFixture.h` 的直接 include，`ERsTestProbe`/`TestFixtureFunctionName` 未声明（`error C2653/C2065/C3861`）。这暴露现有源码依赖 unity 间接包含；不是本轮引入。日志：`p0-clean-ubt.log`。
- **尝试 2（在临时副本初始化干净 Git 仓库后重试）**：C++ 编译/链接 38 个动作在约 90 秒内推进到 `[37/38] WriteMetadata RurealExampleEditor.target`；UHT 于 `UHT processed RurealExampleEditor in 3.1361197 seconds (68 generated files written)` 完成并产出 675 个反射分片（临时工程无 UnrealSharp）；宿主各 DLL 于 19:24:33 链接完成。随后 PostBuild 启动 `cargo xtask stage`，在 19:25:22 生成 `Intermediate/Rureal/Generated/RurealExampleEditor/RurealGeneratedGlue.inl`（指纹 `sha256:2f37...`）。**胶水生成发生在宿主 DLL 链接之后约 49 秒**。
  - 扫描临时 `Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll`：不包含 `sha256:2f37...`（也没有任何 64 位十六进制指纹，仅有无关测试字面量 `sha256:abc`/`sha256:def`），即宿主 `RsGeneratedGlue.cpp` 按 `#if __has_include` 走了无胶水分支，`GetGeneratedAbiFingerprint()` 返回空串。
  - 该次全新构建在 PostBuild 的 Cargo 编译阶段超时（30 分钟）：`generated.rs` 已生成（195,881,581 字节），`rureal-engine` 编译出 rmeta 于 19:33（约 8 分钟），后续 `my-module` 未在超时前完成，`Binaries/Rust` 未产出。因此**未宣称全新构建完整成功**；日志 `p0-clean2-ubt.log`、`p0-clean2-ubt.console.log`。
- **尝试 2 后的未触发 UHT 增量构建**：临时脚本存在胶水后再次运行 UBT（临时重命名 `Rust` 使 PostBuild 直接退出）：UBT 日志 `Generated code is up to date.`（UHT 未运行）、总耗时 2 秒、仅执行 PostBuild，**没有重新编译宿主**；`UnrealEditor-Rureal.dll` 时间戳仍为 19:24:33，仍不含胶水指纹。原因是首次构建时 `Rureal.Build.cs` 的 `ConfigureGeneratedGlue()` 因 `Generated` 目录不存在提前返回，makefile 未记录包含路径/胶水依赖；后续仅目录出现不会使 makefile 失效。修复接入时必须无条件注册包含根并将生成物/输入纳入 UBT 依赖。日志：`p0-clean2-incremental-ubt.log`。

### 7.2 生产工程增量构建

在保持旧构建的前提下对生产工程执行增量 UBT：

```text
dotnet Engine/Binaries/DOTNET/UnrealBuildTool/UnrealBuildTool.dll \
  RurealExampleEditor Win64 Development -WaitMutex \
  -Project=D:/UnrealProjects/RurealExample/RurealExample.uproject \
  -Log=<temp>/logs/p0-ubt-incremental.log
```

结果：退出码 0，耗时 20 秒；`Generated code is up to date.`（UHT 未触发）；`PostBuild-1.bat` 执行 `cargo xtask stage`，输出 `library unchanged`、`manifest unchanged`、`target receipts -> 2 updated`（内容哈希前后不变）；目标收据、`TargetMetadata.json`、生成胶水、`RurealSchema.json`、加载清单哈希均与 §2 基线一致。日志：`p0-ubt-incremental.log`、`p0-ubt-incremental.console.log`。

### 7.3 结论与阻塞

- §7.1 要求的“全新构建一次得到匹配的宿主胶水”**未满足**：全新构建实测宿主先于胶水链接且不含胶水指纹；第二次未触发 UHT 的增量构建也不会自动采用新出现的胶水。
- 全新构建完整完成被阻塞在 PostBuild 的 Cargo 编译（`generated.rs` 约 196MB，`rureal-engine` 仅 rmeta 即约 8 分钟，总构建超过 30 分钟本轮超时）；不是磁盘不足（临时副本仅 ~11MB 源码，构建目录在 C: 约 15G 可用空间剩余充足），而是现有生成/编译成本与 30 分钟时间窗。生产旧构建保留未动。
- 可行的接入方向见 §3.1：无条件注册生成目录与依赖 + UHT 导出器同步调用预构建生成工具（已验证进程/失败/外部依赖可用）+ 处理 UHT 跳过/空模块变化；需要生产代码修改，P0 不得修改，故该分支记录阻塞并停止。

## 8. 未覆盖与后续

本轮未进入 P1+；未修改生产源码/生成器输出契约/运行时/公开 API/ABI/用户导入；未提交 Git。临时目录 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0-20261222` 下的副本、日志与基线生成物在记录完成后已清理；关键结果与哈希已写入本文件。后续（P1/P2/P4）需要：

1. 实现目标身份请求文件/UBT 集成与 Schema 升级（含 `targetType`），严格读取 `RurealSchema.json`（缺失/混合/空模块均拒绝或记录）。
2. 实现 UHT 导出器同步生成或独立 UBT 生成步骤，修正 `Rureal.Build.cs` 条件包含路径，覆盖 UHT 跳过与空模块变化。
3. 实现宿主构建记录并验证 Game/Shipping 产物指纹取得方式；完整模式去除 `HostGlueUnavailable` 放行。
4. 用真实生成绑定工作区复验 §7.3（含 `patch`、真实编译成本、目标切换与外部插件路径校验）。

## 9. 临时证据索引（已清理）

| 路径（均在 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0-20261222/`） | 内容 |
| --- | --- |
| `logs/baseline-summary.stdout`、`work/baseline/summary.json` | 680 分片身份/哈希/统计、旧 API 计数、跳过原因、胶水与生成物核对 |
| `work/baseline/Reflection/`、`work/baseline/Generated/` | 基线生成物副本（随后清理） |
| `work/baseline/old-export-api.txt`、`work/baseline/unresolved-external-types.txt` | 旧导出 API 名称清单、未解析外部类型清单 |
| `logs/probe-uht.log`、`work/probe-log-first.txt`、`probe-log-fail.txt` | UHT 导出器身份/环境/子进程/外部依赖/错误传播原型 |
| `logs/path-rust.tsv`、`logs/path-csharp.tsv` | 跨语言路径编码样本 |
| `logs/host-fingerprint-baseline.json`、`host-fingerprint-glue-updated.json` | 宿主二进制扫描与胶水比对原型 |
| `logs/fingerprint-gate/`、`logs/glue-only-host.log` | 真实宿主拒绝（含新胶水指纹 DLL）与夹具门禁日志 |
| `logs/workspace-experiment.log`、`workspace-experiment-summary.json` | §7.3 最小工作区完整命令/退出码/元数据检查 |
| `logs/p0-clean-ubt.log`、`p0-clean2-ubt.log`、`p0-clean2-incremental-ubt.log`、`p0-ubt-incremental.log` | 全新构建与增量构建日志 |
| `logs/production-baseline-before.sha256`、`production-baseline-after.sha256` | 生产基线前后哈希（一致） |

## 10. 2026-12-22 P0 复验与接入修正（工作树，未提交 Git）

本轮在不切换默认生成路径、不拆 `generated.rs`、不改用户导入/脚本 API、不进入 P1、不提交 Git 的前提下，完成了最小可回退 P0 接入并执行真实 UE 5.9 复验。改动文件：`Source/Rureal/Rureal.Build.cs`、`Source/RurealGlue/Exporter/{ReflectionExporter.cs,ReflectionSpecs.cs,PathEncoding.cs}`、`Rust/crates/rureal-ir/src/{model.rs,validate.rs,lib.rs}`、`Rust/crates/rureal-codegen/src/{corpus.rs,generator.rs,render.rs,render_cpp.rs,lib.rs}`、`Rust/crates/rureal-engine/build.rs`、`Rust/xtask/src/identity.rs`、对应测试、`Build/Scripts/{Test-RurealReleaseContract.ps1,Test-RurealPathEncoding.ps1}`、ABI/互操作/README/模板版本文档。

### 10.1 身份、版本与契约

- `Rureal.Build.cs` 在 UBT 构建前写出 `Intermediate/Rureal/Targets/<编码 Target.Name>/BuildRequest.json`（`targetName/targetType/configuration/platform/architecture`）；`ReflectionExporter` 只读取该请求，并与 UHT Manifest 的 `TargetName`/`IsGameTarget` 交叉核对（Editor/Game/Client/Server 为 game target，仅 Program 不是），缺失/损坏/字段不支持/不匹配均抛错并由 `Program.cs` `Session.LogError` 使 UHT 失败；已删除 `RUREAL_EXPORT_*` 与命令行推断。
- `rureal-ir::EngineIdentity` 新增必填 `targetType`；`reflection-schema` 3→4、`reflection-ir` 2→3、`RurealGlue/0.1.0`→`RurealGlue/0.2.0`；ABI 契约、README、模板版本表、`Test-RurealReleaseContract.ps1` 与测试夹具同步。生成 Rust 代码新增 `RUREAL_TARGET_TYPE`，C++ 模块/聚合胶水新增 `TargetType`。
- 真实 UHT 请求负例（生产 manifest，`-Mode=UnrealHeaderTool -NoOutput -NoDefaultExporters -RurealGlue -WarningsAsErrors`）均退出码 6：篡改 `targetType=Program` 报 IsGameTarget 冲突（`Saved/Logs/P0Recheck-20261222-request-tamper.log`）、删除请求报缺失（`...-request-missing.log`）、篡改 `targetName` 报 mismatch（`...-request-targetname.log`）、损坏 JSON 报 invalid（`...-request-corrupt.log`）。请求文件已恢复原内容。
- 临时副本合成 Game manifest（`TargetName=RurealExample`，`IsGameTarget=true`）配合 Game 请求运行 UHT 成功（28.8s，退出码 0）：`RurealSchema.json` 为 `target=RurealExample,targetType=Game,configuration=Development,platform=Win64,architecture=x64`，胶水含 `TargetName="RurealExample"`/`TargetType="Game"`，验证 TargetType 不由 IsGameTarget 推断（`Saved/Logs/P0Recheck-20261222-game-uht-synthetic.log`）。真实 Game 目标 UHT/UBT 被既有目标规则与 installed engine 阻塞（`IncludeTestsFolder` 与引擎构建环境冲突，Unique 构建环境不支持 installed engine），本轮未完成真实 Game 包构建，仅记录该阻塞。

### 10.2 严格快照与路径编码

- 导出器不再跳过空模块：生产 UHT 产出 **705** 个分片（含 25 个空模块，如 `WebBrowser`、`WidgetCarousel`、`AudioSynesthesiaCore`），`RurealModules.json` 记录全部模块、类型/引擎归属、包、空状态与分片摘要；`RurealSchema.json` 写入完整 `identity`（含 `targetType`）、聚合 `hash` 与分片列表，仍在跨进程锁内先原子写分片、最后写清单。
- `xtask::identity::verify_corpus_identity` 缺失清单/损坏 JSON/分片摘要或聚合哈希不符/分片列表不一致/混合身份均拒绝；`rureal-codegen` 新增严格 `validate_corpus`，`generate` 与 `rureal-engine/build.rs` 消费前校验；`xtask generate` 在临时副本实测缺失清单、损坏清单、聚合哈希篡改均退出 1（日志在命令输出/本轮记录）。
- 跨语言路径空组件统一为 `%00`；Rust 单元测试与 `Build/Scripts/Test-RurealPathEncoding.ps1` 对 8 组向量（含空串）双端通过。
- `Rureal.Build.cs` 无条件注册 `Intermediate/Rureal/Generated` 与目标目录包含根，不在 `ModuleRules` 构造函数启动 Cargo。

### 10.3 时序、外部依赖与构建结果

- UHT 导出器在释放发布锁后同步调用预构建 `xtask.exe generate --project ...`（缺失/过期时回退 `cargo run` 构建，失败抛错传播）；`AddExternalDependency` 登记请求文件、`RurealSchema.json`、`RurealModules.json`、`.uproject`/`.uplugin`、`Rureal.Build.cs`、生成工具/IR/适配器源码、`rureal-sys` 头文件与预构建工具。临时干净副本成功导出后的 deps 文件共 74 行，包含上述全部输入。
- **生产增量 UBT（Editor/Development/Win64）**：UHT 于 20:22–20:24 运行（23.15s，705 分片、706 个胶水文件、schema hash `sha256:eac5efbee6fc46fd573ad70fd29300089f1fefcb478b0d598c0d3957cdda4922`）；胶水 `RurealGeneratedGlue.inl` 生成于 20:23:13，宿主 `UnrealEditor-Rureal.dll` 链接于 20:24:59，二进制含唯一指纹 `sha256:31d020932a28e210dd55cd9ed200afaf078d4bb6494a758b0acfdf4e1dd179b2`，与胶水及 `generated.rs` 一致（`Saved/Logs/P0Recheck-20261222-UBT-incremental-2.log`、`.console.log`）。**PostBuild 的 Cargo 阶段在 30 分钟超时**：`generated.rs` 为 196,727,531 字节，`rustc` 在 `rureal-engine` 增量编译中未完成；因此生产增量 UBT 命令未返回成功，宿主编译/链接与指纹匹配已完成，该超时如实记录。
- **临时干净副本全新 UBT（无生产 Intermediate/Binaries，且临时副本不含用户脚本 Rust）**：先离线构建 `xtask` 用时 9.5s；全新 UBT 退出码 0，总耗时 **92.9s**（UHT 26.756s，68 generated files，699 分片）；胶水时间 12:58:27Z 早于宿主 DLL 12:59:25Z；DLL 指纹 `sha256:7f616f0a3b771ac6aa1d505bd26f030b95d80e6da33cef0c1e8eb6b41b4d6890` 与胶水一致；`generated.rs` 195,881,672 字节（`Saved/Logs/P0Recheck-20261222-clean-UBT.log`、`.console.log`、`...-clean-xtask-build.log`）。
- **空模块增删/适配器变化**（临时副本）：新增 `RurealEmptyProbe` 空模块（USTRUCT 不可镜像，无导出类型）后 UBT 成功（UHT 23.89s，分片 699→700，hash `1627306...`→`fcb1c81...`，`empty=true` 且空模块分片存在）；移除后 UBT 成功（UHT 27.88s，分片回到 699，hash 回到 `1627306...`，空分片删除）；修改 `rureal-engine/src/transform.rs` 后 UBT 重跑 UHT（24.86s，UHT 未跳过）。日志：`P0Recheck-20261222-empty-add4-UBT.log`、`...-empty-remove2-UBT.log`、`...-adapter-UBT.log`。

### 10.4 测试与未完成项

- `cargo test -p rureal-ir -p rureal-codegen -p xtask -p rureal-macros --offline`：**350 passed / 0 failed / 1 ignored**（唯一忽略仍为需 UE 5.8 反射快照的 `production_uht_typed_adapters_and_player_controller_rpc`）；日志 `Saved/Logs/P0Recheck-20261222-rust-targeted.log`。
- `cargo fmt --all -- --check` 通过；`Test-RurealReleaseContract.ps1` 通过并输出 `schema v4, IR v3, exporter RurealGlue/0.2.0`；`Test-RurealPathEncoding.ps1` 通过（8 向量，双端）。
- 完整 `cargo test --workspace --offline` 尝试失败于磁盘空间不足（`D:` 100% 满，`rustc` 写 `rureal-engine` rmeta 失败），不是测试断言失败；已记录日志 `Saved/Logs/P0Recheck-20261222-rust-workspace.log`。
- 未完成/阻塞：生产 `my-module` 的 196MB `generated.rs` Cargo 重建（30 分钟超时）导致生产增量 UBT 未返回成功；随后以 `xtask stage` 后台重试在约 29.5 分钟后仍停留在 `rureal-engine` 编译，已停止并记录（`Saved/Logs/P0Recheck-20261222-stage-background.log`、`.err.log`），`Binaries/Rust/Win64` 仍为旧 `my_module-78a...dll`/清单（旧指纹 `sha256:37d2...`），与新宿主 `sha256:31d0...` 不匹配，因此指纹门禁/无夹具冷启动回归未重跑，需待 `my-module` 成功重建投放；真实 Game 包构建被既有目标规则/installed engine 阻塞；并发导出/读取压力与 196MB 编译完成时间未实测。
- 生产关键文件复验后哈希（`Saved/Logs/P0Recheck-20261222-production-before.sha256` / `production-after.sha256`）：宿主 DLL `4011987e...`、胶水 `673314aa...`、`RurealSchema.json` `5f6523da...`、`RurealModules.json` `7f8fed00...`、目标收据 `17ddc2f5...`、`TargetMetadata.json` `e6e25ef8...`；`my_module-78a...dll` 与加载清单因未重建保持原哈希。临时副本 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Recheck-20261222` 已删除，`Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留，生产 `.deps` 文件 75 行包含请求/清单/插件/生成工具与适配器输入。

### 10.5 P0 收尾复验（2026-12-22 晚，工作树，未提交 Git）

本轮仅做 P0 收尾：不进入 P1+、不提交 Git，不改用户导入/脚本 API/默认生成路径/生产目标规则，不拆分 `generated.rs`。生产源码与既有生成物保留，仅按既有 `xtask stage`/收据流程重建投放 `my-module`，并更新本记录与路线图。

- **磁盘处理**：开始时 `D:` 可用 13.74GB；`Intermediate/Rureal/Cargo/RurealExampleEditor/Editor/Development` 占 16GB，其中 `debug/incremental/rureal_engine-0cisbzn5cmgan` 14GB（含 21:37 被中止的 `-working/dep-graph.part.bin` 4.4GB）。已将该可重建 Cargo 目标目录 17,486,965,817 字节迁移到 `C:/Users/TrifingZW/AppData/Local/RurealCargoTarget/RurealExampleEditor-Editor-Development`，核对 `generated.rs`（`13b5dccf...`）、`my_module.dll`（`78a2072d...`）与 `dep-graph.part.bin`（`1720cb9c...`）迁移前后 SHA256 一致后，在原路径建立 NTFS 目录联接；结束时 `D:` 可用约 87GB、`C:` 约 231GB。未删除生产源码、`Intermediate/Binaries` 有用产物或旧 `Rust/my-module/target`、`Plugins/Rureal/Rust/target` 缓存。新增临时 Cargo 目标目录 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Target` 仅用于本轮 workspace 测试/外层 xtask/Game 隔离副本，已删除；`C:/Users/TrifingZW/AppData/Local/RurealCargoTarget` 作为目录联接目标保留。
- **生产 `my-module` 离线增量重建与投放**：在 `Plugins/Rureal/Rust` 执行 `CARGO_TARGET_DIR=C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Target/workspace CARGO_NET_OFFLINE=true cargo xtask stage --project D:/UnrealProjects/RurealExample --all --versioned --target-type Editor --configuration Development --target RurealExampleEditor --platform Win64 --ubt-metadata D:/UnrealProjects/RurealExample/Intermediate/Build/Win64/x64/RurealExampleEditor/Development/TargetMetadata.json --offline`；`xtask` 子进程按既有逻辑显式传 `--target-dir D:/.../Intermediate/Rureal/Cargo/RurealExampleEditor/Editor/Development`，经目录联接实际写入 C: 缓存。开始 `2026-12-22T21:46:53.5788+08:00`，内层 Cargo 在 `rureal-engine` rustc 编译后链接 `my-module`，以 `Finished dev profile [unoptimized + debuginfo] target(s) in 33m 51s` 完成，`stage` 于 `22:21:18` 结束（总约 34m24s）；最终编译阶段为 `rureal_engine` rustc（峰值工作集约 21GB）→ `my-module` 链接/版本化投放 → 收据更新。日志：`Saved/Logs/P0Close-20261222-stage.stdout.log`（SHA256 `335496f24993591e1bcae8589904c52f9e1877cebbc1251f29ae2994a41171e6`）、`...-stage.stderr.log`（`28444912ef860674c58999006673d33cf78fda45b9d14241214c818e5d4306e7`）、`...-stage.meta`。
  - 新投放 `Binaries/Rust/Win64/my_module-08627a6086be555a.dll`（SHA256 `08627a6086be555a7bdc899bb00746fc36e125602324550128bba458757122ac`）与 `my-module.Development.Editor.RurealLoad.json`（SHA256 `dfb3e250d6d3b888778efba58a8a140044fe08fca71a0f29fbbb8c5fcdbbd7a9`）；清单 `libraryHash` 与 DLL 一致，`schemaHash=sha256:eac5efbee6fc46fd573ad70fd29300089f1fefcb478b0d598c0d3957cdda4922` 与当前 `RurealSchema.json` 一致。旧 `my_module-78a...dll`、`my_module-74e...dll` 仍保留但清单已指向新库；`stage` 输出 `target receipts -> 2 updated`，目标收据变为 `c439f0a03f1fc3aef808c0b2843b848059bdaab23e05aa6e5b2f7e83ba0cea08`，`TargetMetadata.json` 变为 `63f7f086181093048ce95db812df86334bfb66d75a2d316ffcf4db95ded4dfd9`。
  - **指纹一致性**：宿主 `Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll`（`4011987e...`，本轮未改）、胶水 `RurealGeneratedGlue.inl`（`673314aa...`）、当前 `generated.rs`（`13b5dccf...`）与新 DLL 均含唯一 `sha256:31d020932a28e210dd55cd9ed200afaf078d4bb6494a758b0acfdf4e1dd179b2`；`RurealSchema.json`（`5f6523da...`）与 `RurealModules.json`（`7f8fed00...`）未变。
- **生产验证**：
  - 无夹具冷启动（`UnrealEditor-Cmd`，`Rureal.InteropBitfields`，`-NoEOS` 等与既有脚本一致）：退出码 0，仅加载 `my-module`（`1 module(s) loaded`），`Test Completed. Result={Success}`，`**** TEST COMPLETE. EXIT CODE: 0 ****`；`Condition failed` 13 条、`LogFab: Error: EOS is not initialized.` 1 条（既有复现），标记目录 0 文件；冷启动前后新 DLL/清单/收据/`TargetMetadata.json` SHA256 一致。日志：`Saved/Logs/P0Close-20261222-Cold-NoFixtures.log`（SHA256 `65f22ae412126cdddaf532529efdfcea1fcc857f30ad3393b79f448958ad6e8d`）、`.console.log`、`...-cold-before.sha256` / `...-cold-after.sha256`、`...-cold-result.txt`。
  - `Plugins/Rureal/Build/Scripts/Test-RurealFingerprintGate.ps1` runId `P0Close-20261222`：退出码 0，`RESULT: SUCCESS runId=P0Close-20261222 variants=4 noFixtures=1 residue=0`；missing/empty/mismatch 在 `rureal_entry` 前拒绝且无入口标记，match 加载 2 模块并写入 `rureal_entry invoked`；清理 8 个临时 DLL/清单，`Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留；目标收据 `c439f0a0...` 与 `TargetMetadata.json` `63f7f086...` 在运行前/清理后/无夹具运行后一致。日志：`Saved/Logs/FingerprintGate-P0Close-20261222-summary.log`（`413e7206d2483a1b0d72817caa93e132f7cf2661aae12e9ffb39cb1efcf8713c`）、`...-receipt.json`（`0af198f55134a436fa4131e0bb9a993602b041be31c8b6060529531260e5550b`）、`...-{missing,empty,mismatch,match,no-fixtures}.log` 与 `P0Close-20261222-FingerprintGate.console.log`。
  - 全量自动化 `Plugins/Rureal/Build/Scripts/Test-RurealAutomation.ps1`（`-LogPath Saved/Logs/P0Close-20261222-AutomationFixtures.log`）：`Rureal | success=192 fail=0 exit=0`，耗时 80s；临时 `rureal_test_fixtures`/`rureal_benchmark` DLL/清单已在 finally 清理，`Binaries/Rust/Win64` 仅余 3 个 `my_module-*.dll` 与 `my-module.Development.Editor.RurealLoad.json`；目标收据/`TargetMetadata.json`/新 DLL/清单前后 SHA256 一致。日志：`Saved/Logs/P0Close-20261222-AutomationFixtures.log`（`1aa8d7920fde12e14b9f119c0a680901b006f6f6815e3d19c57abe76d4bcd228`）、`...-Automation.console.log`、`...-automation-before/after.{sha256,list}`。
- **完整 workspace 测试**：执行 `CARGO_TARGET_DIR=C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Target/workspace-test CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true cargo test --workspace --offline --locked --no-fail-fast`，开始 `22:29:25`、日志最后写入 `22:48:53`（约 19m28s）；69 个 `test result:` 汇总 **927 passed / 0 failed / 1 ignored**。唯一忽略仍为 `production_uht_typed_adapters_and_player_controller_rpc`（要求 `RUREAL_REFLECTION_DIR` 指向含 Rureal 模块的 UE 5.8 目标导出快照）。日志：`Saved/Logs/P0Close-20261222-rust-workspace.log`（SHA256 `76fb7b66eb215ddaafb75c8a739dd1464f085edef738e853f5e20470a4b15d37`）、`...-rust-workspace.meta`。
- **真实 Game 目标隔离排查**（临时副本在 `C:/.../Temp/RurealP0Target/game-probe/{base,unique,v8,override}`，仅复制 `RurealExample.uproject`/`Source`/`Config`/`Plugins/Rureal/{Rureal.uplugin,Source,Config}`，未改生产目标规则）：
  - 当前生产规则（`DefaultBuildSettings = V7`）：`dotnet ".../UnrealBuildTool.dll" RurealExample Win64 Development -Project=<tmp>/base/RurealExample.uproject -WaitMutex -SkipBuild -NoHotReload -Log=...` 退出码 6：`RurealExample modifies the values of properties: [ IncludeTestsFolder: True != False ]. This is not allowed, as RurealExample has build products in common with UnrealGame.`（日志 `Saved/Logs/P0Close-20261222-game-probe-base.log/.console.log`）。
  - 临时副本追加 `BuildEnvironment = TargetBuildEnvironment.Unique;`：退出码 8，`Targets with a unique build environment cannot be built with an installed engine.`（`...-unique.log/.console.log`）；`Unique` 被 installed engine 禁止。
  - 临时副本改 `DefaultBuildSettings = V8`（及另一副本 `bOverrideBuildEnvironment = true`）：目标校验通过并进入 UHT，导出 Game schema `identity.target=RurealExample,targetType=Game,configuration=Development,platform=Win64,architecture=x64`（`hash sha256:015982a64b84373e25bc6d6c75e65aa525eb247498cf232fa3f8384f3f46774e`，293 个分片），随后因隔离副本不含 `Plugins/Rureal/Rust` 而报 `Failed to start Rureal generation tool 'cargo' ... working directory ... 目录名称无效` 退出码 6（`...-v8.log/.console.log`、`...-override.log/.console.log`）。替代方式需要修改生产目标规则并提供插件 Rust，本轮未采用；**真实 Game 目标构建仍阻塞保持开放**。
- **清理与收尾**：`C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Target`（含 workspace 测试目标、外层 xtask 临时目标、Game 副本、冷启动标记目录）已删除；`Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留；保留 C: 持久 Cargo 缓存及目录联接。本轮未提交 Git，未进入 P1+，未修改用户导入/脚本 API/默认生成路径/生产目标规则，未拆分 `generated.rs`。
- **P0 状态与未完成项**：P0 仍**未满足完成条件**。本轮已补齐生产 `my-module` 重建投放与宿主/胶水指纹一致，并重跑无夹具冷启动、指纹门禁、全量 192 项自动化、完整 workspace 测试；未完成项包括：真实 Game 目标构建仍被既有目标规则与 installed engine 冲突阻塞；未在单次生产 UBT 流程（含 PostBuild `my-module`）中复验完整成功（本轮以既有 `xtask stage` 单独重建投放，内层 33m51s 超过此前 30 分钟 UBT 超时窗口）；并发导出/读取压力与真实 SDK 工作区/`patch` 仍待后续；因此不宣称 P0 完成，P1+ 保持未开始。

### 10.6 P0 收尾复验（2026-12-22 23:07–23:46，工作树，未提交 Git）

本轮只执行 P0 收尾验证：未进入 P1+、未提交 Git，未修改生产运行时语义/API/ABI/生成器输出/用户导入/脚本 API/生产目标规则，未改生产 `Source`、`Plugins/Rureal` 源码或生产有用 `Intermediate/Binaries` 的内容（UBT 未触发宿主编译/链接，关键文件哈希前后一致）。所有实验副本、临时 Cargo 目标目录、工作区夹具和辅助脚本位于 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Finish-20261222` 与 `Saved/P0Finish-20261222`，记录完成后已删除；生产 `Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留。

#### 1. 生产 `RurealExampleEditor` 完整 UBT 复验

命令：`dotnet "C:/Users/TrifingZW/Epic Games/UE_5.9/Engine/Binaries/DotNET/UnrealBuildTool/UnrealBuildTool.dll" RurealExampleEditor Win64 Development -WaitMutex -Project=D:/UnrealProjects/RurealExample/RurealExample.uproject -Log=D:/UnrealProjects/RurealExample/Saved/Logs/P0Finish-20261222-UBT-Editor.log`。退出码 **0**，总耗时 **50.967s**（23:07:04–23:07:55）。

- **UHT 与 PostBuild**：UHT 因 `UnrealHeaderTool` 时间戳（21:32:46）晚于 `UnrealSharpRuntimeGlue`（20:24:42）而自然触发，未修改源码或语义伪造触发；`UHT processed RurealExampleEditor in 26.6963938 seconds (0 generated files written)`，RurealGlue 生成器处理 705 输入分片，`generated 10751 class(es), 25 struct(s), 15251 function(s)`、`content unchanged`。随后 UBT 仅执行 2 个动作：`WriteMetadata RurealExampleEditor.target` 与 PostBuild `cmd`；PostBuild `cargo xtask stage` 0.12s 输出 `library unchanged`、`manifest unchanged`、`target receipts -> 2 updated`。本次未触发宿主编译/链接（宿主 DLL 已是 20:24:59 的当前产物，输入与胶水哈希均未变；`WriteMetadata` 重写相同内容，收据 SHA256 不变）。
- **身份/指纹/清单**：`RurealSchema.json` identity `5.9.0 / RurealExampleEditor / Editor / Development / Win64 / x64`，hash `sha256:eac5efbee6fc46fd573ad70fd29300089f1fefcb478b0d598c0d3957cdda4922`，705 分片、`RurealModules.json` 705 模块（25 空模块）；`BuildRequest.json` 与 `TargetMetadata.json`/`.target` 身份一致（BuildId `61469031`）。宿主 DLL、胶水、`generated.rs`（196,727,531 字节）、新 DLL 均含唯一 `sha256:31d020932a28e210dd55cd9ed200afaf078d4bb6494a758b0acfdf4e1dd179b2`；加载清单 `identity.targetType=Editor`、`schemaHash=sha256:eac5efbe...`、`libraryHash` 与 `my_module-08627a6086be555a.dll` 一致。生产关键文件哈希基线与复验后相同（`P0Finish-20261222-baseline.sha256` 与 `...-editor-after.sha256` 内容一致，SHA256 `04e337e7...`）：宿主 `4011987e...`、胶水 `673314aa...`、`RurealSchema.json` `5f6523da...`、`RurealModules.json` `7f8fed00...`、`generated.rs` `13b5dccf...`、新 DLL `08627a60...`、清单 `dfb3e250...`、目标收据 `c439f0a0...`、`TargetMetadata.json` `63f7f086...`。JSON 摘要：`Saved/Logs/P0Finish-20261222-editor-summary.json`（`e1b6634a...`）。日志哈希：`P0Finish-20261222-UBT-Editor.log` `9a472f74...`、`.console.log` `98677d11...`、`.meta.json` `88158506...`。
- **结论**：生产 Editor 增量全流程通过（真实 UHT + PostBuild），但未触发宿主重链，且这不是清空中间产物后的 clean 构建证明。

#### 2. 隔离 Game 副本真实 UBT

临时副本 `game-v8` 复制了 `RurealExample.uproject`、`Source`、`Config`、`Plugins/Rureal/{Rureal.uplugin,Source,Config,Rust}` 与项目 `Rust`（均排除 `target/bin/obj/Intermediate/Binaries`），**仅临时副本**将 `Source/RurealExample.Target.cs` 的 `V7` 改为 `V8`；生产 `Source/RurealExample.Target.cs` 保持 `V7`，未修改生产 Game 规则。命令：`dotnet ".../UnrealBuildTool.dll" RurealExample Win64 Development -WaitMutex -Project=<temp>/game-v8/RurealExample.uproject -Log=D:/UnrealProjects/RurealExample/Saved/Logs/P0Finish-20261222-Game-UBT.log`。退出码 **0**，总耗时 **1267.135s**（19m27s，23:11:18–23:32:25）。

- **成功部分**：UHT `UHT processed RurealExample in 28.271814 seconds (39 generated files written)`，导出 293 分片/293 模块（14 空模块），RurealGlue `content changed` 并生成 Game `generated.rs`（127,414,419 字节，SHA256 `5663875882607bd06d066189ae42f369533558d9920938502d488ad797bf0d7f`，`RUREAL_TARGET_TYPE="Game"`、`schema=4/IR=3`）。UBT 执行 117 个动作，包含 Game 模块/宿主 C++ 编译及 `Link [x64] RurealExample.exe`；PostBuild Cargo 19m17s 编译 `rureal-engine` 与 `my-module`，投放 `Binaries/Rust/Win64/my_module-bf301ab6f0aff22b.dll` 与 `my-module.Development.Game.RurealLoad.json`。
- **Game 身份与一致性**：`RurealSchema.json` identity `5.9.0 / RurealExample / Game / Development / Win64 / x64`，hash `sha256:015982a64b84373e25bc6d6c75e65aa525eb247498cf232fa3f8384f3f46774e`（文件哈希 `3ab6042f...`）；`RurealModules.json`（`3520a659...`）项目模块 `Rureal` 为 `GameRuntime`、`isPartOfEngine=false`，无 Editor 模块/类型；`BuildRequest.json`（`2904f08e...`）`targetType=Game`；`RurealGeneratedGlue.inl`（`30cdf5a1...`）声明 `TargetName="RurealExample"`、`TargetType="Game"`、指纹 `sha256:a3a4b7dad42b54bf82df2c64ea143a702ff9873410b36e83880f5030d039e96e`；`generated.rs` 同指纹；DLL（`bf301ab6...`）含该指纹并匹配清单 `libraryHash`；清单 identity `targetType=Game`、`schemaHash=sha256:015982a6...`；收据 `RurealExample.target`（`74fa88ed...`）`TargetType=Game`、`TargetBuildEnvironment=Shared`、`BuildSettingsVersion=V8`、`Architecture=x64`、`BuildId=61469031`；`TargetMetadata.json`（`e1d92df3...`）`TargetType=0`（Game）、`Architectures=[x64]`、`BuildSettingsVersion=8`。
- **关键不一致（P0 阻塞）**：Game makefile 生成阶段日志第 44–45 行警告 `Referenced directory '...\Intermediate\Rureal\Generated' does not exist.` 与 `...\Generated\RurealExample' does not exist.`；`RsGeneratedGlue.cpp.obj.rsp`/`.dep.json` 均未包含 `Intermediate/Rureal/Generated` 或 `RurealGeneratedGlue.inl`，对象 `RsGeneratedGlue.cpp.obj` 与 368,926,208 字节的 `RurealExample.exe`（`2e5ddffb...`）均不含 `sha256:a3a4...` 指纹。即 UHT 在编译前确实生成了 Game 胶水，但 `Rureal.Build.cs` 仅在 ModuleRules 中注册包含根，UBT 在目录尚不存在时警告并从编译命令中丢弃该路径，`RsGeneratedGlue.cpp` 走 `RUREAL_GENERATED_GLUE_AVAILABLE=0`（`GetGeneratedAbiFingerprint()` 返回空），Game 宿主/胶水/可执行文件不一致，运行时仍会进入 `HostGlueUnavailable`。这说明“清空中间产物后一次构建得到匹配宿主胶水”仍未满足（Editor 干净副本未在本轮重跑，但同一 Build.cs 路径条件在 Game clean 副本已暴露）；需在后续实现中先创建/稳定注册生成目录并验证 UBT 依赖，不能只写路径字符串。
- **生产 Game 规则阻塞**：生产 `RurealExample` 使用 V7，`IncludeTestsFolder` 与共享 `UnrealGame` 冲突；`TargetBuildEnvironment.Unique` 被 installed engine 拒绝（此前记录退出码 6/8）。本轮 V8 结果只说明临时副本可编译/链接/生成，不代表生产 Game 已解阻；未修改生产 Game 规则。
- **证据哈希**：`P0Finish-20261222-Game-UBT.log` `d0536992...`、`.console.log` `cc1ea549...`、`.meta.json` `9420f87f...`、Game summary `e19675b5...`（`Saved/Logs/P0Finish-20261222-game-summary.json` 及保存的 Game schema/modules/glue/request 副本）。

#### 3. 并发导出/读取压力（临时 Game 副本）

在临时 Game 副本复制真实的 `p0_stress` 校验程序（调用 `xtask::identity::collect_schema`、`verify_corpus_identity` 与 `rureal_codegen::validate_corpus`），2 个读者持续循环，期间修改临时插件头 `RurealPrimaryDataAsset.h`（仅在临时副本加入 UPROPERTY）两次并启动 UHT 导出：

- 并发导出 A（2 个 `dotnet UBT.dll ... -Mode=UnrealHeaderTool -WarningsAsErrors -installed` 进程同时指向同一项目/manifest）：进程 a1 退出码 **6**（18.021s，日志 `P0Finish-20261222-stress-export-a1.console.log` 报 `Failed to rename exported file ...RurealPrimaryDataAsset.gen.cpp.tmp` / `Rureal.init.gen.cpp.tmp`），进程 a2 退出码 **0**（18.017s）。共享 UHT `.gen.cpp.tmp` 文件存在跨进程竞争；Rureal 导出锁只串行化反射输出，不能保护 UHT 自身生成文件。
- 串行导出 B（内容改 Beta）：退出码 **0**（16.238s），日志 `...-stress-export-b1.console.log`；最终 `RurealSchema.json` hash `sha256:8de906923dd4f8b88c3aefdb8ae9cbd385eecacffa3a5077babf963641763214`，293 分片，`Rureal.rureal.json` hash `sha256:ac9c1e80...`，最终快照一次校验通过（`P0Finish-20261222-stress-final-check.json`）。
- 读者：2 个 `p0_stress` 进程各运行约 40.4s/40.9s，每个 **4 次 ok / 0 failed**（`P0Finish-20261222-stress-reader{1,2}.json`），严格校验每轮约 10s（293 个大分片 JSON 解析/hash），未观察到混合快照放行；但也未覆盖到高频率读取窗口，不能据此证明读取端无需代次/锁。汇总：`P0Finish-20261222-stress-summary.json`（`00f180e4...`）。临时头改动、副本和目标已清理，不影响生产。

#### 4. 真实 SDK 临时工作区矩阵

复制工作树中的实际 `Plugins/Rureal/Rust`（含 `rureal`、`rureal-core`、`rureal-sys`、`rureal-macros`、`rureal-ir`、`rureal-codegen`、`rureal-engine`）到临时目录，不修改生产；使用独立临时 `CARGO_TARGET_DIR`（C:）。全部场景命令与完整输出保存在 `Saved/Logs/P0Finish-20261222-ws-*.console.log`，汇总 `P0Finish-20261222-workspace-summary.json`（`bd430674...`）：

| 场景 | 命令/结果 | 元数据/结论 |
| --- | --- | --- |
| 独立包（重命名 SDK 依赖 + build.rs 资源 + 未提交源码更新） | `cargo metadata --offline` 退出 0（0.229s）；`cargo test --offline` 退出 0（7.73s）；修改 `data.txt` 后 `cargo test` 退出 0（0.716s） | workspace_root 为临时 `Rust/standalone-script`；9 包，唯一 SDK 来源均在临时 `Plugins/Rureal/Rust/crates`，无重复 `rureal*`；`sdk = { package = "rureal" }`、`env!("CARGO_MANIFEST_DIR")` 与 build.rs 资源更新均选中预期源码 |
| 继承工作区 | `cargo metadata --offline` 退出 0（0.114s）；`cargo test --offline` 退出 0（0.571s） | workspace_root 为临时 `Rust/workspace`；`app` 使用 `version/edition/publish.workspace` 与 `sdk.workspace=true`，唯一真实 SDK 来源 |
| 外部插件 `--manifest` | 从无关 cwd `cargo metadata --offline --manifest-path <outside>/script/Cargo.toml` 退出 0（0.121s）；`cargo check --offline --manifest-path ...` 退出 0（2.826s） | 包源指向外部 `outside-plugin/script/Cargo.toml`；依赖真实 `rureal` 来源唯一；外部路径与相对依赖可解析 |
| 真实 `xtask stage --manifest` | 临时 Game 副本的 `xtask.exe stage --project <temp-game> --manifest <outside>/script/Cargo.toml --versioned --target-type Game --configuration Development --target RurealExample --platform Win64 --ubt-metadata ... --offline` 退出 0（12.744s） | 输出 `staged outside-plugin-script -> <temp-game>/Binaries/Rust/Win64/outside_plugin_script-1beeac59df234f05.dll`、Game 清单与 `target receipts -> 2 updated`；仅写入临时副本 |
| 含空格路径 | `cargo metadata --offline` 退出 0（0.067s）；`cargo test --offline` 退出 0（0.525s） | workspace_root/包路径为临时 `space path/script with space`；SDK 来源唯一；相对路径与 build script 资源均正常 |
| `--locked` | 首次 `cargo check --offline --locked` 退出 0（0.119s）；加入本地 `lock-extra` 依赖后 `cargo check --offline --locked` 退出 **101**（0.060s，`cannot update the lock file ... because --locked was passed`）；去掉 `--locked` 更新锁退出 0（0.25s）；再次 `--locked` 退出 0（0.097s） | 锁文件变化按预期被拒绝，显式解除后通过，工具未放宽锁约束 |
| `patch` | 本地 git 源 `patch-probe`（`file:///.../patch-repo`）配合 `[patch."..."] patch-probe = { path = "../../patched-probe" }`；`cargo metadata` 退出 0（0.771s），`cargo test` 退出 0（0.584s） | metadata 中 `patch-probe` source=null、manifest_path 指向 `patched-probe/Cargo.toml`；测试断言 `SOURCE == "path-patch"` 通过；同时引用真实 `rureal` SDK；限制是 `patch` 仅覆盖本地探测 crate，真实分包绑定工作区仍属 P1/P3 |

这些实验验证的是临时工作区/工具调用前提，不等同于生产 §7.3 分包绑定工作区的目标选择验收；生产仍无 `Intermediate/Rureal/Bindings` 生成工作区，P0 完成条件不能据此宣布满足。

#### 5. 清理、证据与 P0 结论

- 已删除临时根 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Finish-20261222`（清理前约 14GB，含 Game 目标/工作区/补丁/压力夹具）与辅助脚本目录 `Saved/P0Finish-20261222`；`C:` 可用约 230GB、`D:` 约 87GB。
- `Binaries/Rust/Win64` 仅保留原有 `my_module-08627a6086be555a.dll`、`my_module-78a2072dd53019f5.dll`、`my_module-74e635b2c69c008f.dll` 与 `my-module.Development.Editor.RurealLoad.json`，无 `rureal_fingerprint_*`/测试夹具 DLL/清单残留；生产关键文件哈希与基线一致；未提交 Git。
- 证据总清单及逐文件 SHA256：`Saved/Logs/P0Finish-20261222-evidence.sha256`（`3dd5e434...`）；生产 Editor/Game 摘要、压力摘要、工作区摘要及所有 console 日志均留在 `Saved/Logs/P0Finish-20261222-*`。
- **P0 状态**：仍**未满足完成条件**，不宣称 P0 完成，不进入 P1+。未完成/阻塞项：生产 Game 目标仍被既有 V7 目标规则与 installed engine 阻塞；临时 V8 Game clean 副本虽能完成 UHT/UBT/可执行文件/PostBuild，但 `Generated` 目录在 makefile 阶段缺失导致 UBT 丢弃包含路径，可执行文件未编入胶水指纹（宿主/胶水/可执行文件不一致，`HostGlueUnavailable` 策略仍未关闭）；单次生产 UBT 未重链宿主，clean checkout 完整重建仍未通过；并发 UHT 导出跨进程共享生成文件不安全（本次 1/2 退出 6）；真实 SDK 工作区矩阵通过但生产分包绑定工作区/Game 目标选择仍未实现与验收。

## 11. 2026-12-23 P0 clean UBT 胶水包含路径时序阻塞修复（工作树，未提交 Git）

本轮只修复 P0 构建时序阻塞并在隔离副本复验，不进入 P1+、不提交 Git，不改运行时语义、公开 API/ABI、生成器输出契约、用户导入、脚本 API、默认生成入口或生产 Game 目标规则，未拆分 `generated.rs`。

### 11.1 根因定位

- `D:/UnrealProjects/RurealExample/Plugins/Rureal/Source/Rureal/Rureal.Build.cs` 原 `ConfigureGeneratedGlue()` 仅将 `Intermediate/Rureal/Generated` 与目标目录写入 `PrivateIncludePaths`；全新构建时这些目录尚未生成。
- UE 5.9 UBT 源码 `Engine/Source/Programs/UnrealBuildTool/Configuration/UEBuildModule.cs` 的 `CreateDirectoryHashSet()` 对每个 include path 调用 `DirectoryLookupCache.DirectoryExists`，目录不存在时只输出 `Log.TraceWarningTask(..., "Referenced directory '{Dir}' does not exist.")` 并跳过添加；`UEBuildModule` 构造（`PrivateIncludePaths = CreateDirectoryHashSet(Rules.PrivateIncludePaths)`，第 320 行）发生在规则求值和 makefile 生成阶段，早于 UHT。因此日志第 44/45 行的两条 warning 会直接丢弃两个胶水包含根。
- `TargetMakefile.IsValidForSourceFiles` 只用 `ExternalDependencies` 判定已有 makefile 是否失效，不会补回已丢弃的 include path；旧 `ConfigureGeneratedGlue()` 又在胶水尚不存在时不登记生成物为外部依赖。UHT 导出器随后同步调用 `xtask generate` 生成胶水与 `.inl`，但此时 makefile 已生成，编译命令/RSP/dep 不含胶水目录，`RsGeneratedGlue.cpp` 的 `__has_include("RurealGeneratedGlue.inl")` 走 `RUREAL_GENERATED_GLUE_AVAILABLE=0`，对象与宿主 DLL/Game exe 均无指纹。
- 日志证据：`Saved/Logs/P0Finish-20261222-Game-UBT.log:44-45` 与 `Saved/Logs/P0Recheck-20261222-clean-UBT.log:48-49`（修复前临时副本）均记录该 warning；修复后 Editor 隔离日志 `P0GlueFix-20261222-Editor-UBT.log` 中该 warning 计数为 0。

### 11.2 修改文件与方案

- `Plugins/Rureal/Source/Rureal/Rureal.Build.cs`：`ConfigureGeneratedGlue()` 在 `PrivateIncludePaths.Add` 之前无条件 `Directory.CreateDirectory(GeneratedRoot)` 与 `Directory.CreateDirectory(GeneratedTarget)`，不启动 Cargo、不改 `StageRustRuntime`；对已存在胶水登记 `ExternalDependencies`，并写入/核对目标级完成标记 `Intermediate/Rureal/Generated/<EncodedTarget>/.rureal-generated`。若标记存在但聚合胶水缺失（且非 `bGenerateProjectFiles`），抛出 `BuildException` 明确失败，不静默编译无胶水宿主。
- `Plugins/Rureal/Source/RurealGlue/Exporter/ReflectionExporter.cs`：`RunExport()` 在 `InvokeGenerator()` 成功后调用 `VerifyGeneratedGlue()`，验证聚合 `RurealGeneratedGlue.inl` 存在并写入相同目标完成标记；生成器成功却未产出聚合文件会抛错并由 UHT 失败。
- `Plugins/Rureal/Build/Scripts/Test-RurealReleaseContract.ps1`：为 `Rureal.Build.cs` 增加 `Directory.CreateDirectory` 与 `.rureal-generated` 契约 needle。
- 未修改 `RsGeneratedGlue.cpp/.h`、`RsModuleFingerprint.cpp`、用户导入、脚本 API、Rust 生成器输出或生产 `RurealExample.Target.cs`；未拆分 `generated.rs`（生产 `Plugins/Rureal/Rust/target/rureal/generated.rs` 保持 196,727,531 字节、SHA256 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`）。

### 11.3 隔离 clean 副本验证

临时根目录 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Glue-20261222`（编辑器/Game 两个副本）仅复制 `RurealExample.uproject`、`Source`、`Config`、`Content`、`Plugins/Rureal`（排除 `.git/Binaries/Intermediate/Rust/target` 及 `RurealGlue` bin/obj），保留离线预构建 `xtask.exe`，以临时 Git 仓库提交使工作集为空；仅在两个临时副本给 `RsGeneratedGlue.cpp` 追加一行无语义注释，强制 Adaptive Build 单独产出 `RsGeneratedGlue.cpp.obj`；Game 临时副本仅将 `BuildSettingsVersion.V7` 改为 `V8`（不代表生产规则解阻）。构建通过 UBT 脚本设置 `CARGO_TARGET_DIR=<temp>/Plugins/Rureal/Rust/target`、`CARGO_NET_OFFLINE=true`；临时副本无项目 `Rust`/`Binaries/Rust`，PostBuild Cargo 阶段直接退出。

1. **隔离 clean Editor（真实 `RurealExampleEditor` 目标）**
   - 命令：`dotnet UnrealBuildTool.dll RurealExampleEditor Win64 Development -WaitMutex -Project=<temp>/clean-editor/RurealExample.uproject -Log=Saved/Logs/P0GlueFix-20261222-Editor-UBT.log`。退出码 **0**，耗时 **81.392s**；UHT `27.4068266s`、68 generated files、RurealGlue `content changed`；39 个动作包含 `Compile [x64] RsGeneratedGlue.cpp` 与 `Link [x64] UnrealEditor-Rureal.dll`；makefile 日志无 `Referenced directory` warning（0 条）。
   - 编译命令与依赖：`Rureal.Shared.rsp` 第 46–47 行含 `/I "<temp>/clean-editor/Intermediate/Rureal/Generated"` 与 `.../Generated/RurealExampleEditor`（RSP SHA256 `519f92d1f6ccc643786f5a7c496e8a1995179580344c5443d3012b98ffc623ae`）；`RsGeneratedGlue.cpp.dep.json` 含 700 个 `RurealGeneratedGlue.inl`（聚合 + 699 模块），SHA256 `f93422bb55a3d8f00ce6b40884a6693dce3e26083f08c3d2e8ac40b96fd1ad8e`。
   - 指纹：聚合胶水 `RurealGeneratedAbiFingerprint` = `sha256:7f616f0a3b771ac6aa1d505bd26f030b95d80e6da33cef0c1e8eb6b41b4d6890`；`RsGeneratedGlue.cpp.obj`（617,360 字节）与 `UnrealEditor-Rureal.dll`（2,890,240 字节）各含该指纹 **1** 次（初始 clean 构建对象 SHA256 `60d5ce0f96970b3a599062704d4cd1fddfeffe7c116c6fdbfbefe363d4ee5248`、DLL `57529e018a78d5e6853e2f90503256560343c7b2bd0b8d110ee620bce9b42f69`；胶水初始文件 SHA256 `2228b7ca950d2d32dae4a62fb011b2f6cddac4dccb9277f2e2efd9a921807380`；标记 SHA256 `59b3625532bb1646cb964f4c6d2fbf441d0749ab437598c9b4a4c1b9bbb8f249`）。

2. **隔离 clean Game（仅临时副本 V8）**
   - 命令：同上目标 `RurealExample`，日志 `Saved/Logs/P0GlueFix-20261222-Game-V8-UBT.log`。退出码 **0**，耗时 **72.582s**；UHT `17.3833966s`、39 generated files、Game schema identity `RurealExample/Game/Development/Win64/x64`；动作包含 `Compile [x64] RsGeneratedGlue.cpp` 与 `Link [x64] RurealExample.exe`；makefile 无 `Referenced directory` warning。
   - 编译命令与依赖：`Rureal.Shared.rsp` 含 `/I ".../clean-game-v8/Intermediate/Rureal/Generated"` 与 `.../Generated/RurealExample`（SHA256 `222843a977833898617fa9a5c01d74d35e1d259815a434bfcfd966ee26d5829a`）；`RsGeneratedGlue.cpp.dep.json` 含 294 个 `RurealGeneratedGlue.inl`（聚合 + 293 模块），SHA256 `0acffc21fcbba32bef13accbede7466bb251c1e5463766d5d94a4efa686be3b2`。
   - 指纹：聚合胶水 SHA256 `30cdf5a1d6166bb83aedd39290cee26c14b25f5b6b4228523516ab5eff9bccc0`（23,713 字节），指纹 `sha256:a3a4b7dad42b54bf82df2c64ea143a702ff9873410b36e83880f5030d039e96e`；`RsGeneratedGlue.cpp.obj`（511,345 字节，SHA256 `e7e31875ba1fad119b64a70aa060f41c6a7cc8d7ff0caf76a9d8fdcd85f483db`）与 `RurealExample.exe`（368,924,160 字节，SHA256 `5a7bb4ff1c82cb412b39965e9f144cee3c7ad8a29eb6aa8ac030edcc781e1e41`）各含该指纹 **1** 次。

3. **UHT 未重跑但胶水变化（Editor 副本）**
   - 在 clean Editor 副本将聚合胶水中的指纹替换为探针值 `sha256:0000000000000000000000000000000000000000000000000000000000000001`（文件 SHA256 `9d5b71080d00452f55b021556ea3ba955228f13bdac1805e2661c7ea01b7f866`）后再次运行同一 UBT 命令（日志 `P0GlueFix-20261222-Editor-Incremental-UBT.log`）。退出码 **0**，耗时 **13.661s**；日志第 56 行 `Generated code is up to date.`（UHT 未运行），随后执行 5 个动作含 `Compile [x64] RsGeneratedGlue.cpp`、`Link [x64] UnrealEditor-Rureal.dll`。
   - 验证：对象（617,360 字节，SHA256 `c72790e6388deb148770368ceb06aa4d81be3dbdece8ed91cfd383d18f495aa3`）与 DLL（2,890,240 字节，SHA256 `f154f838bab58fa589f1dccbc8f9d6a56a85da8d5685f2f1d5afb938fe14a27a`）均含探针指纹 **1** 次；标记仍在且内容 `RurealExampleEditor`。

4. **胶水已生成后缺失但 UHT 未重跑（Editor 副本）**
   - 删除聚合 `RurealGeneratedGlue.inl` 并保留 `.rureal-generated` 标记后再次运行 UBT（日志 `P0GlueFix-20261222-Editor-MissingGlue-UBT.log`）：退出码 **8**（`RulesError`），耗时 **1.946s**；日志记录 `Invalidating makefile for RurealExampleEditor (RurealGeneratedGlue.inl deleted)`，并明确报错 `Unable to instantiate module 'Rureal': Rureal generated glue is missing at '...' ... refusing to compile a host without generated glue.`，未进入 UHT/编译，未静默编译无胶水宿主。

5. **契约与清理**
   - `Test-RurealReleaseContract.ps1` 退出码 0（host ABI v6/class v24/type v9、schema v4/IR v3、exporter RurealGlue/0.2.0）；`Test-RurealPathEncoding.ps1` 退出码 0（8 向量 exporter+Build.cs）。
   - 日志与哈希：`Editor-UBT.log` `1572c3ec...`、`.console.log` `0994b4da...`、`.json` `f3525f3a...`；`Game-V8-UBT.log` `4901ba96...`、`.console.log` `a6b57a1e...`、`.json` `0a670380...`；`Editor-Incremental-UBT.log` `f018eb88...`、`.console.log` `3b491842...`、`.json` `472ec84a...`；`Editor-MissingGlue-UBT.log` `e2970252...`、`.console.log` `03b32b61...`、`.json` `3ee0ef9d...`；总清单 `Saved/Logs/P0GlueFix-20261222-evidence.sha256`（`86a51e59625af489e3c86a8b422b35081fbd9b88fdfcbcf4bf6b13c638513757`）。
   - 已删除临时根 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Glue-20261222` 与脚本目录 `Saved/P0GlueFix-20261222`；保留 `Saved/Logs/P0GlueFix-20261222-*` 共 15 个证据文件，无临时副本/夹具残留；未提交 Git。

### 11.4 P0 状态

- 本次 P0 构建时序阻塞（UBT makefile 阶段丢弃不存在 include path，导致 clean Editor/Game 宿主不含胶水指纹）在隔离干净 Editor 与临时 V8 Game 副本均已解除并验证；同时验证 UHT 跳过时 glue 变化会触发宿主重编、标记存在但 glue 缺失会明确失败。
- **P0 仍不宣称完成**：生产 `RurealExample` Game 目标仍被既有 V7 `IncludeTestsFolder`/共享 `UnrealGame` 与 installed engine 规则阻塞（生产 Target.cs 未改；临时 V8 结果不代表生产 Game 解阻）；本轮未执行生产工程 clean 全链/PostBuild Cargo 重建，也尚未重跑生产冷启动/自动化/指纹门禁；并发 UHT 跨进程安全与 §7.3 生产分包工作区等既有未完成项保持开放。未进入 P1+。

## 12. 2026-12-23 P0 生产复验（工作树，未提交 Git）

本轮在 `D:/UnrealProjects/RurealExample` 执行 P0 生产复验：不提交 Git、不做破坏性操作、不进入 P1+，未修改生产运行时/API/ABI/生成器输出/用户导入/默认生成入口/生产 Game 规则，未改 `Source/generated.rs`（生产 `Plugins/Rureal/Rust/target/rureal/generated.rs`）或 `Target.cs`；除新增/更新文档外未改生产源码。构建与测试证据保留在 `Saved/Logs/P0GlueFixProd-20261223-*` 与 `Saved/Logs/FingerprintGate-P0GlueFixProd-20261223-*`。

### 12.1 生产关键文件基线与变化

构建前记录于 `Saved/Logs/P0GlueFixProd-20261223-production-before.sha256`（SHA256 `cfe4c44d480ca38cad1778dab30b5a7d9fdfc5dc44f0da93709767447130d54a`），复验后记录于 `...-production-after.sha256`（`45e1542afe0babb94053d0ae535d137540793d777e73089546b70fbee40f2353`）；9 个关键文件 SHA256 逐行 `diff` 一致（`PROD_SHA_IDENTICAL`）：

| 文件 | 实测 SHA256 | 说明 |
| --- | --- | --- |
| `Plugins/Rureal/Rust/target/rureal/generated.rs` | `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`（196,727,531 字节） | 与要求基线一致，未改 |
| `Binaries/Win64/RurealExampleEditor.target` | `c439f0a03f1fc3aef808c0b2843b848059bdaab23e05aa6e5b2f7e83ba0cea08` | 与要求基线一致；UBT `WriteMetadata` 重写相同内容，mtime 更新为 00:16:04 |
| `Intermediate/Build/Win64/x64/RurealExampleEditor/Development/TargetMetadata.json` | `63f7f086181093048ce95db812df86334bfb66d75a2d316ffcf4db95ded4dfd9` | 与要求基线一致；mtime 更新为 00:16:04 |
| `Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll` | `4011987ed106a37638a447ecd7e554ede20a38e674cbe4dfd8cf08dad4965357` | 未重链，mtime 仍为 12-22 20:24:59；内含唯一指纹 `sha256:31d020932a28e210dd55cd9ed200afaf078d4bb6494a758b0acfdf4e1dd179b2` |
| `Intermediate/Rureal/Generated/RurealExampleEditor/RurealGeneratedGlue.inl` | `673314aa2da263284e2793743aa82f1898dee32d1e0b2954547b3599317c0420` | 未变；聚合指纹 `sha256:31d02093...` |
| `Binaries/Rust/Win64/my-module.Development.Editor.RurealLoad.json` | `dfb3e250d6d3b888778efba58a8a140044fe08fca71a0f29fbbb8c5fcdbbd7a9` | 未变；`libraryHash`/`schemaHash` 与 DLL/`RurealSchema.json` 一致 |
| `Intermediate/Rureal/Reflection/RurealSchema.json` | `5f6523daaab646f9485db821521881cc09577bfb4aa996f7c074836adcfb3d20` | 未变 |
| `Intermediate/Rureal/Reflection/RurealModules.json` | `7f8fed0074d3d795e07375bef11b392c6ebc85e3c8e673d89a666cbca4b36497` | 未变（705 模块/25 空模块） |
| `Intermediate/Rureal/Targets/RurealExampleEditor/BuildRequest.json` | `960a6dc9438d524a13f46ace6f3e6d65fa96f8fd99ed94ac43b991c14d21a0e2` | 未变 |

本轮新增目标完成标记 `Intermediate/Rureal/Generated/RurealExampleEditor/.rureal-generated`（内容 `RurealExampleEditor\n`，SHA256 `59b3625532bb1646cb964f4c6d2fbf441d0749ab437598c9b4a4c1b9bbb8f249`，与 §11.3 隔离副本一致）；此前生产工程尚未执行过包含该 `Build.cs` 逻辑的构建，故该标记在本轮 UBT 规则求值阶段由 `Rureal.Build.cs` 创建。`Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll` 文件哈希未变（未重链）；UHT 插件 `Plugins/Rureal/Source/RurealGlue/bin/Development/RurealGlue.dll` 因源码较新由 UBT 重新编译（93,696 字节，mtime 00:15:19，SHA256 `1ac11669ccf7453ca737b5b074dae8cf729c66be17b790c85d12fbd0c75ce003`）。

### 12.2 生产 `RurealExampleEditor` 完整 UBT 构建

命令：`dotnet "C:/Users/TrifingZW/Epic Games/UE_5.9/Engine/Binaries/DotNET/UnrealBuildTool/UnrealBuildTool.dll" RurealExampleEditor Win64 Development -WaitMutex -Project=D:/UnrealProjects/RurealExample/RurealExample.uproject -Log=D:/UnrealProjects/RurealExample/Saved/Logs/P0GlueFixProd-20261223-Editor-UBT.log`。退出码 **0**，耗时 **51s**（日志开始 00:15:14，结束约 00:16:05），未使用探针、未篡改生产胶水、未改 `Source/generated.rs`/`Target.cs`。

- **RurealGlue 重新编译与 UHT**：日志记录删除失效的 `ScriptModules.UBT/RurealGlue.ubtplugin.json` 并重新执行 `dotnet build RurealGlue.ubtplugin.csproj`；UHT 因 `UnrealHeaderTool timestamp (12/23/2026 00:15:19)` 晚于 `RurealEditor` 时间戳自然触发，`UHT processed RurealExampleEditor in 23.8314811 seconds (0 generated files written)`；`RurealGlue` 导出器处理 705 个输入分片，`generated 10751 class(es), 25 struct(s), 15251 function(s)`，随后 `content unchanged`。
- **动作与耗时**：UBT 仅执行 2 个动作：`[1/2] WriteMetadata RurealExampleEditor.target`、`[2/2] cmd Executing post build script (PostBuild-1.bat)`；PostBuild `xtask stage --all --versioned ...` 0.34s 完成，输出 `library unchanged`、`manifest unchanged`、`target receipts -> 2 updated`。未触发宿主编译/链接。
- **标记与警告**：`Intermediate/Rureal/Generated/RurealExampleEditor/.rureal-generated` 存在且内容为 `RurealExampleEditor`；UBT 日志中 `Referenced directory` warning 计数 **0**。
- **RSP 与依赖**：`Plugins/Rureal/Intermediate/Build/Win64/x64/UnrealEditor/Development/Rureal/Rureal.Shared.rsp`（SHA256 `0fa0edff0e23d543fa7ea81639b33e041c5d375c8f9c1ef55873826bf7581a47`）第 46–47 行含 `/I "D:/UnrealProjects/RurealExample/Intermediate/Rureal/Generated"` 与 `.../Generated/RurealExampleEditor`。生产工程为自适应 unity 构建，不存在独立的 `RsGeneratedGlue.cpp.obj`/`RsGeneratedGlue.cpp.dep.json`：`RsGeneratedGlue.cpp` 由 `Module.Rureal.2.cpp` 统一包含（第 18 行）；`Module.Rureal.2.cpp.dep.json`（SHA256 `084b14eda1867948548a6395594dc7cceb19678963c5e795b90c0ec9c6b52f91`）含 722 个 `Intermediate/Rureal/Generated` 路径，其中 **706** 个 `RurealGeneratedGlue.inl`（聚合 + 705 模块）。`Module.Rureal.2.cpp.obj`（14,434,129 字节，SHA256 `6c9f13c37d7743c1ec0bc83ecda6a4ea4acbcd604a54dc40a29cf766003b70cd`，本轮未重编）与宿主 DLL 各含唯一聚合指纹 `sha256:31d020932a28e210dd55cd9ed200afaf078d4bb6494a758b0acfdf4e1dd179b2` **1** 次，与聚合胶水一致。
- **宿主未重链**：`UnrealEditor-Rureal.dll` 时间戳仍为 12-22 20:24:59、SHA256 未变，本轮无 `Compile`/`Link` 动作；如实记录为**“未重链但指纹/清单/收据一致”**——宿主 DLL 指纹 = 胶水指纹 = 清单 `libraryHash`/`schemaHash` 所对应的当前生成物，目标收据 `c439f0a0...` 与 `TargetMetadata.json` `63f7f086...` 哈希不变。
- 日志哈希：`P0GlueFixProd-20261223-Editor-UBT.log` `93c5d88b20debdee461cffbedfcbb99e532a6b249899b67461194e16ecdc43be`、`.console.log` `401a83b8ac7c1e4aab6a6b343bff6494de1028c06c792beca21089de54354b3a`、`.json` `00a84d970b0b7a3da17bab655650932b23126fe180a68866b57a3c96b08b554a`。

### 12.3 生产回归

1. **无夹具冷启动**（`UnrealEditor-Cmd`，`-ExecCmds="Automation RunTests Rureal.InteropBitfields;quit"`，`-unattended -nullrhi -nosplash -nosound -NoCrashDialog -NoSaveConfig -NoLiveCoding -NoP4 -NoEpicPortal -NoAnalytics -NoSendAnalytics -NoEOS -NoSteam -NoHttp -http=Null -DDC=NoShared -DisablePlugins=UdpMessaging,TcpMessaging,OnlineSubsystemEOS,EOSShared -log -abslog=...`，`RUREAL_FINGERPRINT_MARKER_DIR` 指向临时空目录）：退出码 **0**，耗时 **52s**；日志仅加载 `my-module`（`Rureal module loaded: my-module (.../my_module-08627a6086be555a.dll)`、`1 module(s) loaded`），`Rureal.InteropBitfields` `Result={Success}`、`TEST COMPLETE. EXIT CODE: 0`；临时标记目录 0 文件；`Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留；冷启动前后 DLL/清单/目标收据/`TargetMetadata.json` SHA256 一致（`cold-before.sha256` 与 `cold-after.sha256` 前 4 行一致，`COLD_HASHES_IDENTICAL`）；既有 13 条 `Condition failed` 与 1 条 EOS `LogFab` 错误仍复现。日志：`P0GlueFixProd-20261223-Cold-NoFixtures.log`（`f31b2557e6081512a9aeb6dbc447baebcd8dbb736fd09aa0ed3014a4e0038e5e`）、`.console.log`（`a1cf1098aba0cbfbcad8e4ebeed3e874d6c8cdd285643b936a7b18ffd7d84ecc`）。
2. **指纹门禁** `pwsh -NoProfile -File Plugins/Rureal/Build/Scripts/Test-RurealFingerprintGate.ps1 -RunId P0GlueFixProd-20261223`：退出码 **0**，耗时 **206s**，输出 `RESULT: SUCCESS runId=P0GlueFixProd-20261223 variants=4 noFixtures=1 residue=0`；missing/empty/mismatch 均 `PASS`（`modules=1`、`interop=Success`、`marker=False`、命中对应 `RsModuleFingerprint` 诊断），match `PASS`（`modules=2`、`marker=True`、`RUREAL_FINGERPRINT_ENTRY:rureal_fingerprint_match`）；finally 清理 8 个临时 DLL/清单，残留 0，`Binaries/Rust/Win64` 仅余 3 个 `my_module-*.dll` 与 `my-module.Development.Editor.RurealLoad.json`；运行前/清理后/无夹具运行后目标收据 `c439f0a0...` 与 `TargetMetadata.json` `63f7f086...` 均一致；清理后无夹具冷启动 `PASS`。日志：`FingerprintGate-P0GlueFixProd-20261223-summary.log`（`78d280a2ec90d51f42f4da8ac6b466350e2e9f95318963c07087789e45284433`）、`...-receipt.json`（`8da0e7d912bf7eadfd70c6efc4d5f6f03fa997feaf05e7aa47f94a6b87ba8f54`）、`...-{missing,empty,mismatch,match,no-fixtures}.log` 与 `...-stage.log`；脚本控制台 `P0GlueFixProd-20261223-FingerprintGate.console.log` 哈希同上。
3. **全量自动化** `pwsh -NoProfile -File Plugins/Rureal/Build/Scripts/Test-RurealAutomation.ps1 -LogPath D:/UnrealProjects/RurealExample/Saved/Logs/P0GlueFixProd-20261223-AutomationFixtures.log`：退出码 **0**，耗时 **69s**，输出 `Rureal | success=192 fail=0 exit=0`，`Found 192 automation tests based on 'Rureal'`，`TEST COMPLETE. EXIT CODE: 0`，无 `Fail`/`Skipped`；临时 `rureal_test_fixtures`/`rureal_benchmark` 已在 finally 清理，`Binaries/Rust/Win64` 前后列表一致（3 个 `my_module-*.dll` + 1 个清单）且无 `rureal_fingerprint_*` 残留；新 DLL/清单/目标收据/`TargetMetadata.json` SHA256 前后一致（`automation-before.sha256` 与 `...-after.sha256` 均为 `738e272e...`）。日志：`P0GlueFixProd-20261223-AutomationFixtures.log`（`d48e17dfcaa0f89a3ea96812f3a082a9ec5e71142bb08592b15d05cbb1b06583`）、`.console.log`（`d79ea08d8b26d91cc46a88240e8beba083874f54461ff8c7c3d88ff150d3cad9`）。
4. **契约/路径/格式/Rust 测试**：`Test-RurealReleaseContract.ps1` 退出码 **0**（2s；`host ABI v6, class ABI v24, type ABI v9, schema v4, IR v3, exporter RurealGlue/0.2.0 ... script types 31, capability bits 15, capability kinds 31`；`Source/index precheck only`；日志 `dbafb39c...`）；`Test-RurealPathEncoding.ps1` 退出码 **0**（1s；`Path encoding vectors passed: 8 (exporter + Build.cs)`；日志 `99e4a9d4...`）；`Plugins/Rureal/Rust` 下 `cargo fmt --all -- --check` 退出码 **0**（1s，日志 0 字节，`e3b0c442...`）；`cargo test -p xtask --offline` 退出码 **0**（5s，11 个 `test result:` 汇总 **122 passed / 0 failed / 0 ignored**：57+6+5+6+14+4+4+26；日志 `af130671...`）。

### 12.4 清理、证据与 P0 状态

- 临时标记根 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Prod-20261223` 已删除；`Binaries/Rust/Win64` 无 `rureal_fingerprint_*`/测试夹具残留，仅保留既有 3 个 `my_module-*.dll` 与 `my-module.Development.Editor.RurealLoad.json`；`Saved/Logs/FingerprintGate-markers-P0GlueFixProd-20261223` 与其他历史 marker 目录一样作为证据保留在 `Saved/Logs`，未在 `Binaries` 留下夹具。未提交 Git。
- 证据清单与逐文件 SHA256：`Saved/Logs/P0GlueFixProd-20261223-evidence.sha256`（SHA256 `64a8058e528a4f0b39bcdbc6a8d984efb4567195dab706292c5be14c8f30ea67`，42 行），覆盖本轮 UBT/冷启动/门禁/自动化/契约/路径/格式/xtask 日志、生产前后哈希、标记、RSP/dep/unity obj 与 RurealGlue.dll。
- **P0 状态**：仍**不宣称完成**，P1+ 未开始。本轮生产 `RurealExampleEditor` 完整 UBT（真实 UHT + RurealGlue 重编 + PostBuild `xtask stage`）退出码 0，胶水包含根/模块 `.inl` 进入 RSP/dep，标记与指纹一致，但宿主未重链（指纹/清单/收据一致），且不是清空中间产物后的 clean 重建。**保持开放**：生产 `RurealExample` Game 目标仍受既有 V7 `IncludeTestsFolder`/共享 `UnrealGame` 与 installed engine 规则阻塞（生产 Target.cs 未改；仅保留 §11.3 隔离临时 V8 证据，不代表生产 Game 解阻）；并发双 UHT 跨进程导出（§10.6 记录 1/2 退出 6）；§7.3 生产分包工作区/目标选择尚未实现与验收；生产工程 clean 全链/PostBuild Cargo（196MB `generated.rs`）未在本轮完成。本轮未重跑完整 workspace `cargo test --workspace`（仅 `cargo test -p xtask --offline`）与 Game/Shipping、PIE/热重载/Cook/Package、Miri、UE 5.8 快照/发布复核。

## 13. 2026-12-23 P0 收尾：生产 Game 解阻、生产 clean 全链、并发 UHT 限制与完成条件（工作树，未提交 Git）

本轮在 `D:/UnrealProjects/RurealExample` 执行 P0 收尾：保留未提交 P0 改动，不进入 P1+、不提交 Git、不做破坏性 Git 操作。**唯一生产源码改动**为解除 Game 阻塞的 `Source/RurealExample.Target.cs` 一行（`DefaultBuildSettings` V7→V8）；未修改运行时、公开 API/ABI、生成器输出契约、用户导入、脚本 API、默认生成入口、`Rureal.Build.cs`、`ReflectionExporter.cs` 或 `Target.cs` 之外的任何构建规则；未拆分 `generated.rs`。新增/更新文档与 `Saved/Logs/P0Finish-20261223-*` 证据；临时副本、辅助脚本与夹具已清理。

### 13.1 生产 Game Target 最小规则修正与回退

- **根因**：UE 5.9 `Engine/Source/Programs/UnrealBuildTool/Configuration/Rules/TargetRules.cs:690` 定义 `IncludeTestsFolder => DefaultBuildSettings < BuildSettingsVersion.V8 || bForceIncludeTestsFolder || Type == TargetType.Editor`；`GetBuildSettingsInfo`（3877–3890）显示 V8 相对 V7 的唯一默认差异即 `IncludeTestsFolder = false`（根目录 `Tests` 文件夹默认不加入编译）。V7 的 `RurealExample` Game 目标 `IncludeTestsFolder=True` 与共享 `UnrealGame` 冲突（退出码 6：`RurealExample modifies the values of properties: [ IncludeTestsFolder: True != False ] ... build products in common with UnrealGame`）；`TargetBuildEnvironment.Unique` 又被 installed engine 拒绝（退出码 8）。
- **最小修正**：`Source/RurealExample.Target.cs` 第 11 行 `BuildSettingsVersion.V7` → `BuildSettingsVersion.V8`；`RurealExampleEditor`/`Client`/`Server` 保持 V7（SHA256 分别保持 `5a0a1790bafb...`/`833024fe2fbe...`/`e7ba32e60e24...`）。改动前文件 SHA256 `c60eb773541cc5509099f15489ede31dedbf1e4740d146530848d5e812c34d60`，改后 `dfdd15feb0cd609737b3f226da670c80fa7780ab088886dab9a865fa40e48e64`。
- **回退方式**：将 `Source/RurealExample.Target.cs` 第 11 行恢复为 `DefaultBuildSettings = BuildSettingsVersion.V7;`（或恢复原文件内容，原 SHA256 如上）；不执行破坏性 Git 操作。Editor 目标未改且在 V7 下 clean 重建通过，V8 仅影响 Game/非 Editor 目标。

### 13.2 生产 `RurealExample` Game 完整 UBT/PostBuild（第 1 项）

命令（通过包装脚本设置 `CARGO_NET_OFFLINE=true`，后台运行，未设 30 分钟硬超时）：

```text
dotnet "C:/Users/TrifingZW/Epic Games/UE_5.9/Engine/Binaries/DotNET/UnrealBuildTool/UnrealBuildTool.dll" RurealExample Win64 Development -WaitMutex -Project=D:/UnrealProjects/RurealExample/RurealExample.uproject -Log=D:/UnrealProjects/RurealExample/Saved/Logs/P0Finish-20261223-Game-UBT.log
```

退出码 **0**，耗时 **1129.533s**（18m49.5s，日志开始 00:31:27、结束 00:50:16）。UHT `UHT processed RurealExample in 23.2223631 seconds (204 generated files written)`；RurealGlue 启动预构建工具 `Plugins/Rureal/Rust/target/debug/xtask.exe generate --project D:\UnrealProjects\RurealExample`（日志第 69 行）；C++ 39 动作含 `Link [x64] RurealExample.exe`；PostBuild `[39/39] cmd Executing post build script` 内层 Cargo `Finished dev profile ... in 17m 19s`，`xtask stage` 自身 0.09s，输出 `staged my-module -> Binaries/Rust/Win64/my_module-3c076c3017711d99.dll`、`manifest -> my-module.Development.Game.RurealLoad.json`、`target receipts -> 2 updated`。UBT 日志 `Referenced directory` warning 计数 **0**。

- **身份与生成物**：`RurealSchema.json`（`f6fb9189126b066d831c72a59c75aaf28dda7b6d10f4a30017173211c0809fde`）identity `{version: 5.9.0, target: RurealExample, targetType: Game, configuration: Development, platform: Win64, architecture: x64}`、hash `sha256:c26574ed83d66d2cb24e6ae15406a7e88808d99c37a2eb8f7007c490d6ad3361`、296 分片；`RurealModules.json` `4cbcb95b55ec7db23b139be23b99a1e66075698061506342e134036d680056a7`；`BuildRequest.json` `2904f08e9757b2b661fc2abbf75622ff21a6a2853c6eed29a5d7e3368ead646e`（`targetType=Game`）。聚合胶水 `Intermediate/Rureal/Generated/RurealExample/RurealGeneratedGlue.inl` `a34144a496f8bb95befdd1284a4ea491cd6bd4dbed578e003dd38961cbe00b60`（23,959 字节），唯一指纹 `sha256:f3da47c8f05c11929cb6289d6b3c33ea5aa755bd753b6e6df7e0d623cc001261`。`Plugins/Rureal/Rust/target/rureal/generated.rs` 与 Cargo OUT_DIR `.../RurealExample/Game/.../out/generated.rs` 均为 **128,139,921 字节**、SHA256 `e39c9fde45d6a39eb1359aecbb7ef1e4006d9719ae8cb7eb2c2d6c8f12f04dd4`，含 `RUREAL_TARGET_TYPE="Game"` 与同指纹。
- **可执行文件与宿主胶水**：`Binaries/Win64/RurealExample.exe` 369,690,112 字节，SHA256 `aa5778096e9721062879020eea57f662335dc7d61e4dc99060d3f12d30a47d80`，聚合胶水指纹出现 **1** 次（非 `RUREAL_GENERATED_GLUE_AVAILABLE=0` 分支）：`Plugins/Rureal/Intermediate/Build/Win64/x64/UnrealGame/Development/Rureal/Rureal.Shared.rsp`（`1641f7484ae66e5eaea9a92c0f4da6918c50db305cdda1c75fb432c7fc749d99`）第 45/46 行含 `/I ".../Intermediate/Rureal/Generated"` 与 `.../Generated/RurealExample`；`Module.Rureal.2.cpp` 第 18 行包含 `RsGeneratedGlue.cpp`，`Module.Rureal.2.cpp.dep.json`（`fa280f2ccc7566813a6de6d31b36e88aaea7b06b6b264019600e09d8f138cf8f`）含 297 个（小写路径）`RurealGeneratedGlue.inl`（聚合 + 296 模块）；`Module.Rureal.2.cpp.obj`（11,580,044 字节，`a5ec5eae1ad70fbc57acc43e4d5d95fb0362c8d1924412f7e52d36f14339c933`）含聚合指纹 1 次。
- **my-module/清单/收据/元数据**：`Binaries/Rust/Win64/my-module.Development.Game.RurealLoad.json`（`7be4729d99c1ebf603556c142fde6bb1ab1c7125f673e8566de186736330ab1f`）identity `targetName=RurealExample,targetType=Game,schemaHash=sha256:c26574ed...`、`library=my_module-3c076c3017711d99.dll`、`libraryHash=sha256:3c076c3017711d9904070379109c2ad50dbb66838973a91554c8b7050b5b8afd`；对应 DLL 1,508,352 字节、SHA256 同 `libraryHash`、含指纹 1 次。`Binaries/Win64/RurealExample.target` `b06a06038a469680a1060e2fc7ce95834c2bc054f036be260169d5e7853aa73d`（`TargetType=Game`、`TargetBuildEnvironment=Shared`、`BuildSettingsVersion=V8`、`BuildId=61469031`）；`Intermediate/Build/Win64/x64/RurealExample/Development/TargetMetadata.json` `69cb50f58ef16a9437521f18cc8abb83d8d6d7be9358dd285cff18d23efb30ec`（`TargetType=0`、`TargetType` Game、`BuildSettingsVersion=8`）。
- **证据**：`Saved/Logs/P0Finish-20261223-Game-UBT.log`（`cad4327888760a52c1b60b0f1e659c8d2220e3cd8243cd5e76c6e83512302774`）、`.meta.json`（`02d571e276ae69d45a9df7a32d8d56da20c88d08731e7276af06de7fa6af88a5`）；Game schema/modules/glue/请求/清单/收据副本在 `Saved/Logs/P0Finish-20261223-Game-evidence/`；工具启动、`RurealGlue` 输出与 UHT 时间见日志。

### 13.3 生产 clean 全链重建（第 2 项）

**清理边界（生产工程本身，非临时副本）**：先以 `cmd rmdir` 移除 `Intermediate/Rureal/Cargo/RurealExampleEditor/Editor/Development` 目录联接（不删除目标内容），随后删除旧 C: 缓存 `C:/Users/TrifingZW/AppData/Local/RurealCargoTarget/RurealExampleEditor-Editor-Development`（约 14GB）；删除 `Intermediate/`、`Binaries/`、`Plugins/Rureal/Intermediate/`、`Plugins/Rureal/Binaries/`、`Plugins/Rureal/Source/RurealGlue/{bin,obj}`、`Plugins/Rureal/Rust/target/rureal/`（镜像）及 `Rust/my-module/target/`（5.5GB）；在 `C:` 重建空 Cargo 目标目录并用 junction 挂到 `Intermediate/Rureal/Cargo/RurealExampleEditor/Editor/Development` 与 `.../RurealExample/Game/Development`。**等价性边界**：保留预构建工具缓存 `Plugins/Rureal/Rust/target/debug/xtask.exe`、引擎安装、`~/.cargo` 注册表缓存与 `Saved/Logs` 证据；所有 UE `Intermediate`/`Binaries`、目标 Cargo 输出、胶水/反射语料、`generated.rs` 镜像与运行时 DLL/清单均从空开始；`RurealGlue` UHT 插件 `bin/obj` 删除后由 UBT 重新编译（01:03:52，SHA256 与删除前相同 `1ac11669...`）。`D:` 可用约 89GB、`C:` 可用约 221GB（结束时）。

**clean Editor**（`RurealExampleEditor Win64 Development -WaitMutex -OfflineCargo`，日志 `P0Finish-20261223-Clean-Editor-UBT.log`）：退出码 **0**，耗时 **2121.694s**（35m21.7s，01:03:35–01:38:56）；工具启动日志第 81 行预构建 `xtask.exe`；UHT `28.582048s`、`68 generated files written`；70 个动作含 `[66/70] Link [x64] UnrealEditor-Rureal.dll`；PostBuild 内层 Cargo `Finished dev profile ... in 33m 25s`，`staged my-module -> my_module-b1376d1179e36205.dll`、`manifest -> my-module.Development.Editor.RurealLoad.json`、`target receipts -> 2 updated`；`Referenced directory` warning 计数 **0**。生成物：schema `5f6523daaab646f9485db821521881cc09577bfb4aa996f7c074836adcfb3d20`（identity Editor，hash `eac5efbe...`、705 分片），modules `7f8fed00...`，胶水 `673314aa...`（指纹 `sha256:31d020932a28e210dd55cd9ed200afaf078d4bb6494a758b0acfdf4e1dd179b2`），`generated.rs` 镜像与 OUT_DIR 均 196,727,531 字节 SHA256 `13b5dccf...`（`RUREAL_TARGET_TYPE="Editor"`）；宿主 `UnrealEditor-Rureal.dll` 2,886,656 字节 SHA256 `33f9c5c7bb5692535ee825e7b1f815fb04129b61f9a0effe80d3b7bd02ccea58`（指纹 1 次）；首次 clean Editor 清单 `e86ff396...`、DLL `my_module-b1376d1179e36205.dll`（`b1376d11...`，指纹 1 次，`libraryHash`/`schemaHash` 一致），Editor 收据 `5ec22177...`、元数据 `a7569ca5...`；`Rureal.Shared.rsp` `0fa0edff...` 第 46/47 行含两个 Generated 根，`Module.Rureal.2.cpp.dep.json` `084b14ed...` 含 706 个 `RurealGeneratedGlue.inl`，`Module.Rureal.2.cpp.obj`（14,434,129 字节，`a8a0abd9...`）含指纹 1 次；此时仅 Editor 清单存在，无 Game 清单/可执行文件/胶水/请求（已验证）。

**clean Game**（在 clean Editor 之后、Game 目标相关目录/缓存为空时执行，日志 `P0Finish-20261223-Clean-Game-UBT.log`）：退出码 **0**，耗时 **1062.267s**（17m42.3s，01:39:39–01:57:21）；UHT `16.4776506s`、`39 generated files written`；PostBuild 内层 Cargo `Finished dev profile ... in 16m 21s`，`staged my-module -> my_module-e0247b1201440e7c.dll`、`manifest -> my-module.Development.Game.RurealLoad.json`、`target receipts -> 2 updated`；`Referenced directory` warning **0**。schema identity Game、`c26574ed...`、296 分片；胶水 `a34144...`；镜像/OUT_DIR `generated.rs` 128,139,921 字节 `e39c9fde...`（`RUREAL_TARGET_TYPE="Game"`）；`RurealExample.exe` 369,690,112 字节 `800a6fbf0b81e7fecca792e9881eeb4bf7d10eb9b7ae6106f86a253402e1198f`（指纹 1 次）；Game 清单 `d10871e0d2f72bc87418a9f01e99e0201bc2dec384c04b9cc763dbc0e8f05851`、DLL `my_module-e0247b1201440e7c.dll`（`e0247b12...`，指纹 1 次，`libraryHash` 匹配、`schemaHash=c26574ed...`）；Game 收据 `efa10644...`、元数据 `bb090705...`、请求 `2904f08e...`；Game `Rureal.Shared.rsp` 含 Generated 根、dep `297` 个 `.inl`、obj 指纹 1 次。

**目标包选择与切回 Editor**：clean Editor 后仅 Editor 清单存在；clean Game 后 `Binaries/Rust/Win64` 同时保留 Editor 与 Game 两个 `*.RurealLoad.json`，分别指向各自 schemaHash/库，Cargo 目标目录 `RurealExampleEditor/Editor/Development` 与 `RurealExample/Game/Development` 各自 OUT_DIR `generated.rs` 分别验证为 `targetType=Editor`/`Game` 与对应指纹。随后再执行一次 Editor 增量 UBT（日志 `P0Finish-20261223-Editor-SwitchBack-UBT.log`）：退出码 **0**，**213.039s**（3m33s）；因共享 `Intermediate/Rureal/Reflection` 文件被 Game UHT 改写，makefile 因 `BuildRequest.json modified` 失效并重跑 UHT `24.7599471s`（0 generated files written），PostBuild 内层 Cargo `Finished ... in 2m 43s`，投放新 Editor `my_module-17961f7cacc1d9c4.dll`（`17961f7c...`），清单更新为 `8e241578...`（libraryHash/schemaHash 匹配），共享反射语料与 `generated.rs` 镜像恢复 Editor（schema `5f6523da...`、modules `7f8fed00...`、glue `673314aa...`、镜像 `13b5dccf...`），Editor 宿主 DLL/胶水保持不变（`33f9c5c7...`/`673314aa...`，指纹一致）；Editor 收据/元数据最终为 `59ef9b93...`/`6a829747...`。**限制**：`Intermediate/Rureal/Reflection` 与 `Plugins/Rureal/Rust/target/rureal/generated.rs` 仍是单活动目标共享；切换目标会改变分片 mtime 并触发 Cargo 重新编译（即使 `generated.rs` 内容/指纹相同，本次增量 2m43s；clean 为 33m25s），不能并行构建两个目标；目标独立选择包已在顺序构建/共存产物上验证，未实现 §7.3 生产分包工作区或目标级反射目录。

### 13.4 并发双 UHT 与 `-WaitMutex`（第 3 项）

- **源码依据**：`UnrealBuildTool.cs:457-462` 仅当 `ModeOptions & ToolModeOptions.SingleInstance != 0` 时获取 `SingleInstanceMutex`；`Modes/BuildMode.cs:52` Options 含 `SingleInstance`；`Modes/UnrealHeaderToolMode.cs:591` Options 不含 `SingleInstance`。因此 `-WaitMutex` 只作用于正常 BuildMode，直接 `-Mode=UnrealHeaderTool` 不会串行化。
- **正常 UBT `-WaitMutex`（隔离临时副本）**：临时副本 23MB，复制生产 Source/Config/Plugins/Rureal（含 V8 Target、Rust 源码与预构建 `xtask.exe`，无项目 Rust/Binaries/Rust，PostBuild 直接退出），临时 Git 提交；同一时刻启动两个 `RurealExample Win64 Development -WaitMutex`：A 退出码 0、69.492s（UHT 16.3885287s、39 generated files、23 动作含 Link，日志 `P0Finish-20261223-Conc-WaitMutex-A.log` `e368f2f6...`）；B 退出码 0、69.849s，`Generated code is up to date.`，其 action graph 在 69.126s 才开始、`ActionGraph.ExecuteActions()` +0.566s（日志 `...-B.log` `fb41625e...`）；A 退出文件 00:55:48.644、B 00:55:48.989；两日志 `Failed to rename` 计数 0。B 在互斥体上等待约 69s 后才执行，**正常带 `-WaitMutex` 的 UBT 工作流串行化并避免 `.gen.cpp.tmp` 竞争**。
- **直接并发 UHT**（同一临时副本，manifest 取自上述构建，强制修改临时头文件产生生成变化后运行 `dotnet UBT.dll <project> <manifest> -Mode=UnrealHeaderTool -WarningsAsErrors -installed`）：
  - 无 `-WaitMutex` + 每进程 `-Session`（跳过全局 trace 文件冲突，Probe2）：A 退出 0、16.506s；B 退出 **6**、16.633s，日志报 `Failed to rename exported file: '...\RurealPrimaryDataAsset.gen.cpp.tmp'` 与 `'...\Rureal.init.gen.cpp.tmp'`（A 日志 `...-A.console.log`、B 日志 `...-B.console.log`；均 `UHT processed ... (2 generated files written)`，重叠运行）。
  - 无 `-Session`（Probe1）：A 退出 **-532462766**（0xE0434352，`Unhandled exception. System.UnauthorizedAccessException: Access to the path '...\AppData\Local\UnrealBuildTool\Trace-backup-*.uba' is denied`，2.685s），B 退出 0（15.221s）——直接 UHT 还共享全局 trace/日志文件；输出未变化时（首轮无修改）两者退出 0（16.737s/16.362s），说明竞争取决于是否写入。
  - 两者均带 `-WaitMutex`（Probe3，另一次头文件修改，每进程 `-Session`）：A/B 均退出 0，分别 17.115s/15.397s，起始时间相同且运行完全重叠，证明 `-WaitMutex` 在直接 UHT 模式下无效；竞争是概率性的。
- **结论与限制**：`RurealGlue` 的 `.rureal-export.lock`（`ReflectionExporter.cs:258`）只串行化反射输出写入，不能保护 UHT 自身的 `.gen.cpp.tmp` 与 UBT 全局 trace/日志文件；未修改插件代码（保持最小 Target 规则修正）。正式记录：**直接并发 `-Mode=UnrealHeaderTool` 路径不具备跨进程并发安全性**；正常 BuildMode 使用 `-WaitMutex` 时由 UBT 全局单实例互斥串行化；不带 `-WaitMutex` 的第二 BuildMode 会立即拒绝启动（`AcquireNowOrThrow`）而非竞争。未宣称直接并发 UHT 安全，跨进程串行化/互斥可作为后续接入项。
- **导出中断/丢失清单/混合快照直接验证**（临时副本）：将 `Rureal.rureal.json` 追加空白使分片哈希与旧 `RurealSchema.json` 不符后运行预构建 `xtask.exe generate`，退出 **1** 并报 `schema shard 'Rureal.rureal.json' hash mismatch: corpus has ... identity expects ...`；随后移走 `RurealSchema.json` 再运行，退出 **1** 并报 `missing reflection snapshot manifest ...; rebuild the Unreal target with the current RurealGlue exporter`。日志 `Saved/Logs/P0Finish-20261223-InterruptMixed-Check.log`（`d7a15602...`）。此为“更新分片但未更新清单”的导出中断残留状态与丢失清单的直接拒绝验证；未执行进程中途 kill 实测。

### 13.5 清理、生产关键文件哈希与证据

- **清理**：删除临时副本 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP0Final-20261223`（含 conc-game 与 UHT 夹具/探针）及辅助脚本目录 `Saved/P0Finish-20261223`；无 `.gen.cpp.tmp`/探针残留；`Binaries/Rust/Win64` 仅保留 `my_module-17961f7cacc1d9c4.dll`、`my_module-e0247b1201440e7c.dll`、历史 `my_module-b1376d1179e36205.dll` 与 `my-module.Development.{Editor,Game}.RurealLoad.json`（无 `rureal_fingerprint_*`/测试夹具）；历史证据 `Saved/Logs/FingerprintGate-markers-match/rureal_fingerprint_match.entry` 保留；Cargo 缓存迁移保留在 C:（Editor/Game 目标目录共约 22GB，目录联接生效），D 可用约 89GB、C 可用约 221GB。未提交 Git；提交前 `git status --short` 仅 `M Source/RurealExample.Target.cs` 与既有 `m Plugins/Rureal`（52 项未提交 P0 改动保留）。
- **生产关键源文件（前后对比）**：仅 `Source/RurealExample.Target.cs` 改变（`c60eb773...`→`dfdd15fe...`）；`RurealExampleEditor/Client/Server.Target.cs`、`Rureal.Build.cs`、`ReflectionExporter.cs`/`ReflectionSpecs.cs`/`PathEncoding.cs`、`rureal-codegen/src/generator.rs`、`render_cpp.rs`、`rureal-ir/src/model.rs`、`xtask/src/identity.rs`、`RurealGlue.dll`（删除后重建仍 `1ac11669...`）全部 SHA256 一致。`Plugins/Rureal/Rust` 工作树既有未提交 P0 改动未改。
- **生产关键输出（前→后）**：`Plugins/Rureal/Binaries/Win64/UnrealEditor-Rureal.dll` `4011987e...`→`33f9c5c7...`（2,886,656 字节，指纹 `31d02093...` 1 次）；Editor 胶水 `673314aa...` 与 schema `5f6523da...`/modules `7f8fed00...` 复现基线一致；`generated.rs` 镜像/OUT 基线 `13b5dccf...`（196,727,531 字节，Editor）在 clean Game 期间为 `e39c9fde...`（128,139,921 字节，Game），切回 Editor 后恢复 `13b5dccf...`；`Binaries/Win64/RurealExampleEditor.target` `c439f0a0...`→`59ef9b93...`，Editor `TargetMetadata.json` `63f7f086...`→`6a829747...`；Editor 清单 `dfb3e250...`→`8e241578...`，库 `my_module-08627...`→`my_module-17961f7cacc1d9c4.dll`（`17961f7c...`，均含 `31d02093...` 指纹且 `libraryHash`/`schemaHash` 匹配）；新增 Game：`RurealExample.exe` `800a6fbf...`（369,690,112 字节，指纹 `f3da47c8...` 1 次）、`RurealExample.target` `efa10644...`、Game `TargetMetadata.json` `bb090705...`、Game 胶水 `a34144...`、Game 清单 `d10871e0...`、Game 库 `my_module-e0247b1201440e7c.dll`（`e0247b12...`）、Game 请求 `2904f08e...`。`Binaries/Rust/Win64` 无 `rureal_fingerprint_*`。
- **回归/契约**：`Test-RurealReleaseContract.ps1` 退出 0（`Saved/Logs/P0Finish-20261223-ReleaseContract.log` `dbafb39c...`）；`Test-RurealPathEncoding.ps1` 退出 0（8 向量，日志 `99e4a9d4...`）；`cargo fmt --all -- --check` 退出 0（0 字节日志 `e3b0c442...`）。
- **证据清单**：`Saved/Logs/P0Finish-20261223-evidence.sha256`（86 行，SHA256 `9214383667a4f7ea11835cf994865e631057bbf15997889981d1fe46563a8a24`），覆盖生产前后哈希、Game/clean Editor/clean Game/SwitchBack/并发/直接 UHT/中断检查/契约/路径/格式日志及 `P0Finish-20261223-Game-evidence`、`P0Finish-20261223-Clean-Game-evidence`。关键日志哈希：`P0Finish-20261223-Game-UBT.log` `cad43278...`、`Clean-Editor-UBT.log` `7999e714...`、`Clean-Game-UBT.log` `0cff02ef...`、`Editor-SwitchBack-UBT.log` `43008dea...`；生产前后哈希清单 `P0Finish-20261223-production-before.sha256` `5dbfa743...`、`...-after.sha256` `eeea0f87...`。

### 13.6 P0 完成条件、复选框与仍开放项

- **P0 完成条件（Plan §9）**：三项均已由本轮生产直接证据满足——(1) 清空中间产物后能启动工具：clean Editor/Game 日志记录预构建 `xtask.exe generate` 启动，且 `RurealGlue` 插件删除 `bin/obj` 后重建成功；(2) 一次构建得到匹配的宿主胶水：clean Editor 单次 UBT/PostBuild 得到宿主 DLL/胶水/`generated.rs`/Editor DLL 均含 `sha256:31d02093...`，clean Game 单次 UBT/PostBuild 得到 `RurealExample.exe`/胶水/`generated.rs`/Game DLL 均含 `sha256:f3da47c8...`（Game exe 指纹 1 次、RSP/dep 含 Generated 根与 297/706 个 `.inl`，非 `RUREAL_GENERATED_GLUE_AVAILABLE=0`）；(3) 两个目标独立选择正确包：Editor 与 Game 的 `RurealLoad.json`/库/schemaHash/Cargo 目标目录/OUT_DIR `generated.rs` 各自匹配并共存（顺序构建，单活动共享反射仍有上述限制）。
- **P0 复选框（Plan §9，直接证据）**：均已按直接证据核对勾选——身份/路径样本/并发读取/丢失清单/中断残留/空模块变化见 §10.1–§10.3、§10.6、§13.4；宿主指纹取得（Editor DLL 二进制扫描+导出符号、Game exe 二进制扫描）与只更新胶水拒绝路径见 §4、§12 `Test-RurealFingerprintGate.ps1`；基线身份/分片/旧 API/跳过原因/手写类型/指纹保存与临时生成物清理见 §5、§13.5；§7.3 最小工作区与限制见 §6、§10.6；UE 5.9 全新构建生成时序与未触发 UHT 的增量（§11.3 glue 变化重编、缺失胶水拒绝）见 §11、§13.3。导出中断项以“混合分片+旧清单/缺失清单”状态直接验证拒绝，未做进程中途 kill 实测。
- **保持开放（不宣称完成/验收的范围）**：直接并发 `-Mode=UnrealHeaderTool` 跨进程不安全（仅记录限制，未加互斥）；`HostGlueUnavailable` 产品策略与完整模式去除放行仍开放（§4.3/§8）；§7.3 生产分包绑定工作区与目标级反射目录/并行双目标未实现；真实 Game 可执行文件运行/PIE/热重载/Cook/Package/Shipping、Miri、UE 5.8 快照与发布复核未验证；本轮未重跑完整 `cargo test --workspace`、无夹具冷启动/全量自动化/指纹门禁（沿用 §12 既证，本轮源码除 Target.cs 外未改）。**未进入 P1+、未提交 Git；不宣称类型安全整体或发布验收通过。**
