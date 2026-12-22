# Rureal 类型安全基线采集记录（2026-12-22）

> 本文件记录 2026-12-22 的类型安全基线。§1–§8 保留采集时点的工作树与证据事实；提交固化、决策、提交哈希、最终子模块指针与未验证项见 §12。类型安全基线已于 2026-12-22 通过插件提交与父仓库配套提交固化，插件工作树排除生成物与本地产物后保持干净。

## 1. 采集范围与目标身份

- 采集日期：2026-12-22。
- 工程：`D:/UnrealProjects/RurealExample`。
- 目标身份：`RurealExampleEditor` / `Win64` / `x64` / `Development` / UE `5.9.0-61469031+++UE5+Release-5.9`。
- UE 安装路径：`C:/Users/TrifingZW/Epic Games/UE_5.9`；`Engine/Build/Build.version`：Major 5、Minor 9、Patch 0、Changelist `61469031`、BranchName `++UE5+Release-5.9`、IsPromotedBuild 1。
- 项目 `RurealExample.uproject`：`EngineAssociation` 已从 `5.8` 改为 `5.9`（工作树未提交）；四个 `Source/*.Target.cs` 均使用 `BuildSettingsVersion.V7` 与 `IncludeOrderVersion.Unreal5_9`。
- 活动目标构建命令（见 `Saved/Logs/Round16-UBT.log` 第 28 行）：`RurealExampleEditor Win64 Development -WaitMutex -Project=D:/UnrealProjects/RurealExample/RurealExample.uproject`；第 191 行 `Result: Succeeded`。

## 2. Git 与子模块状态

| 仓库/子模块 | HEAD / 分支 | 上游与状态 | 工作树 |
| --- | --- | --- | --- |
| `RurealExample` | `c0524672eba7aea3b0b920220915f1995e30f0a7` / `main` | `origin/main`，`+0 -0`；最近提交 `2026-12-17 11:42:52 +0800` `docs: record P0 interface and container improvements` | 10 项父仓库变更（见 §3.1） |
| `Plugins/Rureal` | 记录指针 `51093aeea11c42e0d144797142c9ec6d14050ddf`；实际 HEAD 同指针 / `main` | `origin/main`，`+0 -0` | `145 M + 58 D + 173 ?? = 376` 条（不含忽略产物）；父仓库将其标记为 dirty（` m Plugins/Rureal`） |
| `Plugins/UnrealSharp` | 记录指针 `c876d22a0911a7390452cdfb2467846a8666d095`；实际 HEAD `2c1d078dd825fcaaec3fbc0fb5bc37b85c524321` / `main` | `origin/main`；子模块状态为 `+`（实际提交与记录指针不一致），工作树干净 | 实际 HEAD 含 `support-5.9-preview` 合并与 `Updated README` 等提交；与 Rureal 基线无直接归属，见 §3.3/§11 |

`.gitmodules`：

- `Plugins/Rureal` → `https://github.com/TrifingZW/Rureal.git`。
- `Plugins/UnrealSharp` → `https://github.com/UnrealSharp/UnrealSharp.git`。

`Plugins/Rureal` 当前没有新提交：HEAD 与父仓库记录的指针仍相同，只是工作树有大量未提交改动；因此基线尚未保存。父仓库 `Plugins/Rureal` 的 porcelain v2 子模块状态为 dirty（含已跟踪修改与未跟踪内容）。

> 注（2026-12-22 提交固化后）：以上为采集时点状态；固化后的插件提交哈希、父仓库提交与最终子模块指针见 §12。

## 3. 工作树差异分类

### 3.1 示例工程父仓库（10 项）

| 分类 | 数量 | 路径 |
| --- | --- | --- |
| UE 5.9 目标迁移 | 5 | `RurealExample.uproject`、`Source/RurealExample.Target.cs`、`Source/RurealExampleClient.Target.cs`、`Source/RurealExampleEditor.Target.cs`、`Source/RurealExampleServer.Target.cs` |
| 示例脚本模块适配新 API | 2 | `Rust/my-module/src/new_rust_actor.rs`（`world_subsystem` 改为 `Result`，区分 owned）、`Rust/my-module/src/object_ref_probe.rs`（`WeakObjectPtr::upgrade`/`spawn_actor`/`into_owned`/`new_object` 等改为 `Result`，显式 `Default`/`from_id(0)`） |
| 示例锁文件更新 | 1 | `Rust/my-module/Cargo.lock`（+10 行：加入 `rureal-ir` 依赖及 `serde_derive`） |
| 子模块指针变更（待确认归属） | 1 | `Plugins/UnrealSharp`（`c876d22` → `2c1d078`，与 Rureal 工作树分开） |
| 子模块工作树脏（基线主体） | 1 | `Plugins/Rureal`（见 §3.2） |

### 3.2 `Plugins/Rureal` 子模块（376 条路径）

统计：`145 modified` + `58 deleted` = `203` 条已跟踪路径；`173 untracked`（未被忽略）；`git diff --numstat` 合计 `+26485 / -32250`（仅已跟踪修改/删除，不含未跟踪文件）。忽略目录（`Binaries/`、`Intermediate/`、`Rust/target/`、`Build/Scripts/bin|obj/`、`Source/RurealGlue/bin|obj/` 等）不计入这 376 条。

按主题归组的可提交候选：

| 主题 | 路径数 | 组成明细 |
| --- | ---: | --- |
| 1. IR、代码生成、ABI 指纹、基准与 xtask | 55 | `Rust/crates/rureal-ir/**` 13 新增；`Rust/crates/rureal-codegen/**` 17 M + 1 D（`parse.rs` 删除）+ 12 untracked = 30；`Rust/crates/rureal-benchmarks/**` 3 新增；`Rust/Cargo.toml`、`Rust/Cargo.lock` 2 M；`Rust/xtask/**` 7 M |
| 2. Rust Core/类型安全 API 与 host/sys/宏/引擎 | 112 | `Rust/crates/rureal-core/**` 53 M + 5 D（4 个按类型 `.inl` 与 `script/array.rs`）+ 24 untracked = 82；`rureal-sys/**` 5 M + 6 untracked = 11；`rureal-macros/**` 8 M + 1 untracked = 9；`rureal-engine/**` 6 M + 1 untracked = 7；`rureal/**` 3 M |
| 3. C++ 运行时、绑定、编辑器与 Glue | 109 | `Source/Rureal/**` 25 M + 25 D + 18 untracked = 68；`Source/RurealBinds/**` 2 M；`Source/RurealEditor/**` 8 M + 27 D = 35；`Source/RurealGlue/**` 4 M |
| 4. UE 测试迁移与测试夹具 | 76 | `Source/RurealTests/**` 57 untracked（新 Editor 测试模块）；`Tests/Fixtures/Rust/**` 19 untracked（6 个夹具工程源码） |
| 5. 文档、脚本、README 与模板 | 24 | `README.md`、`README.zh-CN.md`、`Rureal.uplugin` 3 M；`Templates/Blank/README.md`、`Templates/RustOnly/README.md` 2 M；`Docs/**` 10 untracked；`Build/Scripts/**` 9 untracked |

合计 `55 + 112 + 109 + 76 + 24 = 376`。上述计数为采集时点；本文创建后 `Docs/Plans/Type-Safety-Baseline.zh-CN.md` 本身会额外成为 1 个未跟踪文件（采集后状态为 174 个未跟踪项）。其中 `Source/RurealEditor/Private/Diagnostics` 与部分 `Source/Rureal/Private/{Runtime,Types,Extensions/Replication}` 下的删除项对应迁移到 `Source/RurealTests` 的测试文件；当前 Git 尚未 `add` 新文件，所以显示为“删除 + 未跟踪”，尚未形成重命名检测。

### 3.3 无关改动、临时夹具、生成物与无法确认归属项

**单独列出的无关/外部改动**

- `Plugins/UnrealSharp` 指针 `c876d22` → `2c1d078`：父仓库子模块指针变更，与 `Plugins/Rureal` 的类型安全基线不属于同一工作包；建议不混入 Rureal 插件提交，由维护者确认是单独提交还是暂不纳入。
- 示例工程 `RurealExample.uproject` 与四个 `Target.cs`：属于示例宿主 UE 5.9 迁移，不是插件源码；建议在父仓库单独成提交。
- `Rust/my-module/src/*.rs` 与 `Rust/my-module/Cargo.lock`：属于示例脚本模块对新公开 API 与依赖锁的适配，不是 `Plugins/Rureal` 内部改动；建议随示例工程配套提交，并在插件 API 提交之后验证。

**临时夹具与本地验证产物（不属于可提交源码）**

- 运行期指纹夹具由脚本临时投放并在结束时清理；当前 `Binaries/Rust/Win64/` 无 `rureal_fingerprint_*`、`rureal_test_fixtures*`、`rureal_benchmark*` 残留。
- `Saved/Logs/FingerprintGate-markers-*`、`Saved/Logs/Rust-workspace-*`、`Saved/Logs/FingerprintGate-*`、`Saved/Logs/Round16-*`、`Saved/Logs/Verify-*` 等均为本地日志/标记/收据，应排除。
- `Tests/Fixtures/Rust/**` 的 19 个文件是**测试夹具源**（不是运行期临时投放物），当前未跟踪且未被忽略；`Test-RurealAutomation.ps1` 与 `Test-RurealFingerprintGate.ps1` 依赖这些工程。是否纳入基线需要确认（建议随测试/工具提交纳入，否则脚本无法从干净检出重复运行）。

**生成物与本地缓存（必须排除）**

- `Intermediate/Rureal/Reflection/`、`Intermediate/Rureal/Generated/`、`Intermediate/Rureal/Cargo/`（当前约 14G Cargo 构建缓存）、`Intermediate/Build/`、`Saved/`、`Binaries/`、`DerivedDataCache/`、`Script/`、`Rust/my-module/target/`、`.idea/`。
- 插件：`Plugins/Rureal/Binaries/`、`Plugins/Rureal/Intermediate/`（含 UHT 生成头与 UnrealSharp UHT 中间物）、`Plugins/Rureal/Rust/target/`、`Plugins/Rureal/Build/Scripts/bin|obj/`、`Plugins/Rureal/Source/RurealGlue/bin|obj/`。
- `Binaries/Rust/Win64/my_module-74e635b2c69c008f.dll`（2026-12-21 旧 DLL，当前加载清单未引用）属于本地构建产物，不应提交；当前加载清单指向 `my_module-78a2072dd53019f5.dll`。

**无法确认归属、需维护者确认**

- `Plugins/Rureal` 中新增的 `Docs/Plans/`、`Build/Scripts/` 文档与证据模板（例如 `MeasureBenchmark.zh-CN.md`、`RurealContentCatalogFixture.md`、`Win64ReplicationFixture.zh-CN.md`、`Win64ReleasePipelineEvidence.md`、`Next-Steps.zh-CN.md` 等）：是否全部属于本次基线，还是应作为独立文档/工具提交。
- `Rust/crates/rureal-benchmarks/**` 新基准 crate 与 `Rust/xtask/**` 改动：与指纹门禁/基线工具链相关，但是否纳入本次类型安全基线需确认。
- `Tests/Fixtures/Rust/**` 19 个夹具源文件的提交归属（测试迁移提交或工具提交）。
- `Plugins/Rureal/Tests/Fixtures/Rust/*/Cargo.lock` 是否作为离线可复现夹具锁文件一起提交。
- `Rureal.uplugin` 新增 `RurealTests` Editor 模块与 `Rureal.Build.cs` 的生成胶水 include 配置：需与测试迁移/生成胶水提交一起审阅，避免公开模块清单意外变化。
- `Rust/xtask/GAMEPLAY_TAGS.md`、`Rust/xtask/PRIMARY_ASSETS.md` 的修改内容与来源（看似 xtask 生成/说明文件）需确认是否应提交。
- 根目录 `.idea/` 等本地 IDE 状态不提交。

## 4. 当前绑定快照与生成物摘要

| 生成物/目录 | 数量与摘要 | 关键内容 |
| --- | --- | --- |
| `Intermediate/Rureal/Reflection/` | 680 个 `*.rureal.json` + `RurealSchema.json`（103292 bytes）+ `.rureal-export.lock`（0 bytes），顶层共 682 项；整个目录 93 MB | `RurealSchema.json` SHA256 `597dc05937ef33ba6e860021a8d0bdd55b4f637c9866ea9c6496a0f01299ec72`；内容 `schemaVersion 3`、`irVersion 2`、`exporterVersion RurealGlue/0.1.0`、`hash sha256:001a460fe9cb9213bb26629f2c7df6299b8b1d2fe7683c6030a626e33bf2197e` |
| `Intermediate/Rureal/Generated/RurealExampleEditor/` | 680 个模块子目录；680 个模块 `RurealGeneratedGlue.inl` + 1 个聚合 `RurealGeneratedGlue.inl` = 681 个文件；6.6 MB | 聚合文件 SHA256 `94e5aa6dea7122968edd3b66649a32529fbe784adc3a93a4d0dd8408836a59cf`；聚合文件声明 `abiFingerprint: sha256:37d2117f549dfc2aef4f146a9578fd8ea11b97996c41bf78adf32e3d6ae04e8b` 与 `RurealGeneratedAbiFingerprint` 同值 |
| `Intermediate/Rureal/Cargo/RurealExampleEditor/Editor/Development/x86_64-pc-windows-msvc/debug/build/rureal-engine/e7338215a2ae08f9/out/generated.rs` | 当前工程 `Intermediate` 下实际找到 1 个 `generated.rs` | SHA256 `6ef22c95f46d05fa67ab5db5c15b319699c7174fa054fa8a1141b161664cef41`；常量 `RUREAL_ABI_FINGERPRINT = sha256:37d2117f549dfc2aef4f146a9578fd8ea11b97996c41bf78adf32e3d6ae04e8b`、`RUREAL_CODEGEN_VERSION = 0.1.0`、`RUREAL_SCHEMA_VERSION = 3`、`RUREAL_IR_VERSION = 2`、`RUREAL_HOST_ABI_VERSION = 6`、`RUREAL_DESCRIPTOR_ABI_VERSION = 9`；导出 `rureal_generated_abi_fingerprint()` |
| `Plugins/Rureal/Intermediate/Build/Win64/UnrealEditor/Inc/` | 68 个文件，其中 28 个 `*.generated.h`（含 4 个模块的 `*.classes.json`） | UHT 中间物；另有 `Plugins/Rureal/Intermediate/UnrealSharp/UHT/` 216 个文件；均为本地生成物，不提交 |
| `Binaries/Rust/Win64/` | 当前 3 个文件：`my_module-78a2072dd53019f5.dll`、`my_module-74e635b2c69c008f.dll`、`my-module.Development.Editor.RurealLoad.json` | 当前清单 SHA256 `e66299ee1bb1f707c85cc1d0c65f9d9268b9b5b9b6563eb8ec0335d109cd1bfb`；清单 identity：`targetName=RurealExampleEditor`、`targetType=Editor`、`configuration=Development`、`platform=Win64`、`arch=x86_64`、`profile=debug`、`targetTriple=x86_64-pc-windows-msvc`、`ueBuildId=61469031`、`schemaHash=sha256:001a460fe9cb9213bb26629f2c7df6299b8b1d2fe7683c6030a626e33bf2197e`、`dependencies=[]`；加载 DLL `my_module-78a2072dd53019f5.dll` 的 SHA256 为 `78a2072dd53019f543d91baeff71b9396eaee0d12daa851917f4c130e222e060`（与清单 `libraryHash` 一致）；`my_module-74e...` 为未被引用的旧产物 |

## 5. 公开 API、ABI 与契约指纹

契约说明见 [`../Abi-Contract.zh-CN.md`](../Abi-Contract.zh-CN.md)（版本号唯一来源为源码常量，文档只做镜像）；预检脚本为 [`../../Build/Scripts/Test-RurealReleaseContract.ps1`](../../Build/Scripts/Test-RurealReleaseContract.ps1)。

源码与生成物固定值：

- `host-abi = 6`（`Rust/crates/rureal-sys/host_abi.inl`：`RUREAL_HOST_VERSION(6, 8, 5)`）。
- `class-abi = 24`（`Rust/crates/rureal-sys/src/script.rs`；`Source/Rureal/Public/Interop/RsInterop.h` 的 `ScriptAbiVersion = 24`）。
- `type-abi = 9`（`Rust/crates/rureal-sys/src/descriptor.rs`；`RsInterop.h` 的 `ScriptTypeAbiVersion = 9`）。
- `reflection-schema = 3`、`reflection-ir = 2`（`Source/RurealGlue/Exporter/ReflectionSpecs.cs`、`Rust/crates/rureal-ir/src/lib.rs`）。
- `exporterVersion = RurealGlue/0.1.0`；容器最大嵌套深度 `4`；分片身份文件 `RurealSchema.json`；脚本类型 `31`、能力位 `15`、能力种类 `31`。
- 当前生成 ABI 指纹：`sha256:37d2117f549dfc2aef4f146a9578fd8ea11b97996c41bf78adf32e3d6ae04e8b`；当前反射 schema 哈希：`sha256:001a460fe9cb9213bb26629f2c7df6299b8b1d2fe7683c6030a626e33bf2197e`。

当前公开头文件内容 SHA256（未提交工作树）：

| 文件 | SHA256 |
| --- | --- |
| `Source/Rureal/Public/Interop/RsInterop.h` | `e374b911cf4ae0963466a79bef383db3bb7d12403dbdcbc8ac7d288457c70674` |
| `Source/Rureal/Public/Rureal.h` | `82d328fbd4e8cd8e4c292c97c9378770337d7df514f2a0c07e355308cd2c1712` |
| `Source/Rureal/Public/Interop/RsGeneratedGlue.h` | `e8a0c6f9a4a837ba8c746ad50ad1c25ba9aee0674ddcc51143cff9cb2f99d8b4` |
| `Source/Rureal/Public/Interop/RsValueCodec.h` | `06c7b2215ae2cbdba27d9528711a4b6ecc5bcbd8c236064f66deab012dc943a7` |
| `Source/Rureal/Public/Interop/RsValueCodecRust.h` | `a256830e2ef91b87e6801bee0b9336a1b0c425ed1a1853b8180fd0e4429efd9c` |

公开 API 变化摘要（以契约为准）：生成胶水暴露 `Rureal::Generated::HasGeneratedGlue()` / `GetGeneratedAbiFingerprint()`，生成 Rust 绑定导出 `rureal_generated_abi_fingerprint()`；运行时含 `RsValueCodec`、`RsHandleRegistry`、描述符严格校验与模块指纹握手；旧按类型 `keyed_bindings_rsscript_{containers,delegates,structs}.inl`、`reflection_bindings_structs.inl`、`Bind_RsScript_Structs.cpp` 与 legacy 转换/路径入口已删除，迁移到通用 cell/codec/handle 原语。完整 ABI 约束与迁移步骤见 `../Abi-Contract.zh-CN.md`。

### 5.1 只读契约预检输出（2026-12-22）

在 `Plugins/Rureal` 根目录执行：

```text
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1
```

退出码 `0`，输出：

```text
Release declarations: host ABI v6, class ABI v24, type ABI v9, schema v3, IR v2, exporter RurealGlue/0.1.0, max container depth 4, schema identity RurealSchema.json; script types 31, capability bits 15, capability kinds 31
Source/index precheck only: read-only check of source declarations and Git index; no build, deploy or release certification was performed.
```

该预检只检查源码声明与 Git 索引，不构建、不投放、不认证目标；不构成发布验收。

文档变更后（写入本文件并更新 `Roadmap.zh-CN.md` 后，2026-12-22）再次执行同一命令，退出码仍为 `0`，输出与上段逐字一致；未修改生产源码/API/ABI/生成器。

## 6. 最近可复现验证结果与精确日志路径

以下日志路径均相对 `D:/UnrealProjects/RurealExample/`。除格式检查外，结果来自 2026-12-22 已存在的日志；未在当前只读采集中重跑 UBT/UE 自动化。

| 检查 | 最近结果 | 精确证据 |
| --- | --- | --- |
| Rust 工作区（9 个成员） | `904 passed / 0 failed / 1 ignored`；9 个成员均 `PASS`、退出码 0；逐 crate `cargo test -p <crate> --offline --locked --no-fail-fast`，低调试信息/离线/2 jobs；唯一忽略用例为 `rureal-codegen` 的 `production_uht_typed_adapters_and_player_controller_rpc`（需要 UE 5.8 目标真实 UHT 分片） | `Saved/Logs/Rust-workspace-round16.log`；分 crate 日志 `Saved/Logs/Rust-workspace-round16/*.log`（9 个 crate 日志，时间为 2026-12-22 17:56:50–17:58:45） |
| Rust 格式 | 本次只读复跑 `cargo fmt --all -- --check` 退出码 0；Round16 目录内 `cargo-fmt-check.log` 为 0 字节（无差异输出） | `Plugins/Rureal/Rust` 下执行 `cargo fmt --all -- --check`；`Saved/Logs/Rust-workspace-round16/cargo-fmt-check.log` |
| UE 5.9 宿主 UBT | `RurealExampleEditor Win64 Development` 增量构建 `Result: Succeeded`（第 191 行），日志时间 2026-12-22 18:23:47 起 | `Saved/Logs/Round16-UBT.log`（第 28 行命令、191 行结果）、`Saved/Logs/Round16-UBT.json` |
| 无夹具冷启动 | 仅加载 1 个模块 `my-module`（`my_module-78a2072dd53019f5.dll`）；`Rureal.InteropBitfields` 启动/完成各 1 项、`Success` 1/1；`EXIT CODE: 0`；日志含 13 条 `Condition failed` 与 1 条 `LogFab: Error: EOS is not initialized.`（来源仍未定位） | `Saved/Logs/Round16-Cold-NoFixtures.log`（第 536 行引擎版本、1746–1747 行模块加载、2524/2528/2534 行测试与退出码、1817–1829 行 Condition failed、1767 行 EOS 错误）；`Saved/Logs/Round16-Cold-NoFixtures.console.log` |
| 全量 UE 自动化 | 发现 `192` 项；`Test Started` 192、`Result={Success}` 192、`Result={Fail}` 0；临时夹具加载 `rureal_benchmark` 与 `rureal_test_fixtures` 后清理；`FastPathParity`、`EditorIntegration`、`RuntimeLifecycle`、`UnloadSafety` 均为 `Success`；`EXIT CODE: 0`；日志含 13 条 `Condition failed`，无 `Fail` | `Saved/Logs/Round16-AutomationFixtures.log`（第 1788/1804 行夹具加载、2648 行发现 192 项、5335 行退出码）；`Saved/Logs/Round16-Automation-before.sha256`、`Saved/Logs/Round16-Automation-after.sha256` |
| 目标收据一致性 | `RurealExampleEditor.target` SHA256 `b07e3042c7c4cf7c2930c6e6deb77ac10e6dcc4d93de20716c46de6febc93594`；`Intermediate/Build/Win64/x64/RurealExampleEditor/Development/TargetMetadata.json` SHA256 `63538f36a50dc163668a7043a535f0d666213d940538730ab383473138be4ec5`；自动化前后相同；当前 `Binaries/Rust/Win64` 无 `rureal_*` 夹具残留 | `Saved/Logs/Round16-Automation-before.sha256`、`Round16-Automation-after.sha256`；当前目录列表 |
| 真实 DLL 指纹门禁脚本 | runId `20261222-174839`：missing/empty/mismatch 均在 `rureal_entry` 前拒绝、入口标记未写入、`Rureal.InteropBitfields` 成功、退出码 0；match 通过并写入入口标记、2 个模块加载；清理 4 个临时 DLL 与 4 个清单；清理后无夹具冷启动仅加载 `my-module`；`RESULT: SUCCESS runId=20261222-174839 variants=4 noFixtures=1 residue=0` | `Saved/Logs/FingerprintGate-20261222-174839-summary.log`；收据 `Saved/Logs/FingerprintGate-20261222-174839-receipt.json`（SHA256 `8886e51931f1993d940c8de3e849387445ff73ba2dd88aa2b070b0773fee309a`）；`Saved/Logs/FingerprintGate-20261222-174839-{missing,empty,mismatch,match}.log`、对应 `*-stage.log`、`FingerprintGate-automation-script.console.log`；目标收据前后未变 |
| 契约预检 | 见 §5.1：退出码 0，`Release declarations: host ABI v6, class ABI v24, type ABI v9, schema v3, IR v2, exporter RurealGlue/0.1.0, max container depth 4, schema identity RurealSchema.json; script types 31, capability bits 15, capability kinds 31`；仅源码/索引预检 | 本次命令输出；历史日志 `Saved/Logs/Rust-workspace-round16/Test-RurealReleaseContract.log` |

## 7. 实测 vs 未验证

### 7.1 本次已实测（或由 2026-12-22 日志直接证明）

- 目标身份与当前工程关联为 UE 5.9.0 / Win64 / x64 / Development；Round16 增量 UBT 构建成功。
- 当前工作树的 Rust 工作区 9 个成员全部 PASS（904/0/1 ignored），且格式检查退出 0。
- 当前生成物存在并具有固定 SHA256：680 个 Reflection 分片 + schema + 导出锁（顶层 682 个文件）、680 个模块胶水 + 1 个聚合胶水、1 个 `generated.rs`、公开头文件与 ABI/契约指纹（§4/§5）。
- 无夹具冷启动（仅 `my-module`、`Rureal.InteropBitfields` 1/1）与全量 192 项自动化（192/192 Success）在 Round16 日志中通过；目标收据前后一致，夹具无残留。
- 指纹门禁脚本端到端通过；四个变体均符合预期，清理与无夹具冷启动恢复通过。
- `Test-RurealReleaseContract.ps1` 只读预检通过。

### 7.2 未验证/仍开放（不得据此宣称通过）

- **干净重建**：Round16 UBT 为使用现有 `Intermediate`/`Binaries` 的增量构建；未从干净检出、空 `Intermediate`/`Binaries` 开始完整重建验证。
- **目标与产品路径**：Game Development/Shipping、Client/Server、PIE、热重载/模块卸载真实交互、World 清理、Cook/Package 与打包后冷启动、UE 5.8 目标均未在本轮验证。
- **工具链矩阵**：当前 stable toolchain 未安装 Miri 组件，`cargo miri` 未运行；UE 5.8 真实 UHT 快照用例仍被 `#[ignore]`（需要 UE 5.8 目标的 `RUREAL_REFLECTION_DIR`）。
- **运行时缺口**：启动阶段 13 条 `Condition failed` 来源未定位；冷启动 `-NoEOS` 下 `LogFab: Error: EOS is not initialized.` 仍复现；`HostGlueUnavailable` 产品策略仍开放；完整双向编组矩阵、能力对拍与全部句柄/模块生命周期夹具仍未完成真实宿主验证。
- **发布验收**：`Test-RurealReleaseReview.ps1` 未运行（无冻结流水线目录）；契约预检不认证目标、不构成发布验收。
- **基线状态**：类型安全基线已于 2026-12-22 提交固化（见 §12）；`Plugins/Rureal` 工作树排除生成物与本地产物后干净，父仓库已提交示例配套改动并固定子模块指针。干净检出完整重建、Game/Shipping、PIE/热重载、Cook/Package、Miri、UE 5.8 快照与发布复核仍未验证。

## 8. 重建与重复关键检查的命令/脚本清单

以下路径以 `D:/UnrealProjects/RurealExample` 为根；命令均以只读检查或文档约定的流程列出，实际重建前按 `Abi-Contract.zh-CN.md` 的“迁移步骤”备份并停止编辑器/构建进程。

### 8.1 Rust 工作区与格式

```text
cd Plugins/Rureal/Rust
env CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true cargo test -p <crate> --offline --locked --no-fail-fast
# 单次合并命令（建议等价复跑）：
env CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true cargo test --workspace --offline --locked --no-fail-fast
cargo fmt --all -- --check
```

Round16 使用 `Saved/Logs/Rust-workspace-round16/run_one.sh` 逐 crate 执行（9 个成员均通过）；该脚本位于本地证据目录，不属于仓库源码。忽略用例 `production_uht_typed_adapters_and_player_controller_rpc` 需要 UE 5.8 目标的真实 UHT 分片目录。

### 8.2 契约预检

```text
cd Plugins/Rureal
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1
```

### 8.3 宿主构建、冷启动与全量自动化

UBT 构建（与 `Round16-UBT.log` 记录一致）：

```text
"C:\Users\TrifingZW\Epic Games\UE_5.9\Engine\Build\BatchFiles\Build.bat" RurealExampleEditor Win64 Development -Project="D:/UnrealProjects/RurealExample/RurealExample.uproject" -WaitMutex
```

直接冷启动（与 `Round16-Cold-NoFixtures.log` 第 33 行命令行一致）：

```text
"C:\Users\TrifingZW\Epic Games\UE_5.9\Engine\Binaries\Win64\UnrealEditor-Cmd.exe" \
  "D:/UnrealProjects/RurealExample/RurealExample.uproject" \
  -ExecCmds="Automation RunTests Rureal.InteropBitfields;quit" \
  -unattended -nullrhi -nosplash -nosound -NoCrashDialog -NoSaveConfig \
  -NoLiveCoding -NoP4 -NoEpicPortal -NoAnalytics -NoSendAnalytics -NoEOS \
  -NoSteam -NoHttp -http=Null -DDC=NoShared \
  -DisablePlugins=UdpMessaging,TcpMessaging,OnlineSubsystemEOS,EOSShared \
  -log -abslog="D:/UnrealProjects/RurealExample/Saved/Logs/Round16-Cold-NoFixtures.log"
```

全量自动化（临时构建/投放夹具并运行 `Rureal` 过滤，finally 清理）：

```text
cd Plugins/Rureal
pwsh -NoProfile -File Build/Scripts/Test-RurealAutomation.ps1 `
  -Filter Rureal \
  -LogPath "D:/UnrealProjects/RurealExample/Saved/Logs/<新日志名>.log"
```

指纹门禁（独立四个变体与无夹具核对，运行后清理临时 DLL/清单）：

```text
cd Plugins/Rureal
pwsh -NoProfile -File Build/Scripts/Test-RurealFingerprintGate.ps1 -RunId <新的RunId>
```

### 8.4 生成物与目标文件摘要复核

```text
cd D:/UnrealProjects/RurealExample
sha256sum \
  Intermediate/Rureal/Reflection/RurealSchema.json \
  Intermediate/Rureal/Generated/RurealExampleEditor/RurealGeneratedGlue.inl \
  Intermediate/Rureal/Cargo/RurealExampleEditor/Editor/Development/x86_64-pc-windows-msvc/debug/build/rureal-engine/e7338215a2ae08f9/out/generated.rs \
  Binaries/Win64/RurealExampleEditor.target \
  Intermediate/Build/Win64/x64/RurealExampleEditor/Development/TargetMetadata.json
```

生成物重建流程、目标隔离、时间/顺序要求及发布复核入口见 [`../Abi-Contract.zh-CN.md`](../Abi-Contract.zh-CN.md) 与 [`../../Build/Scripts/Win64ReleasePipelineEvidence.md`](../../Build/Scripts/Win64ReleasePipelineEvidence.md)。

## 9. 应排除的生成物和本地产物

- 工程生成/缓存：`Intermediate/**`（尤其 `Intermediate/Rureal/Reflection/**`、`Intermediate/Rureal/Generated/**`、`Intermediate/Rureal/Cargo/**`、`Intermediate/Build/**`）、`Binaries/**`（`Binaries/Rust/Win64/**` 的 DLL/加载清单/旧 DLL、`Binaries/Win64/**` 的 DLL/PDB/target/modules/uclasses）、`Saved/**`、`DerivedDataCache/**`、`Script/**`、`.idea/**`、`Rust/my-module/target/**`。
- 插件生成/缓存：`Plugins/Rureal/Binaries/**`、`Plugins/Rureal/Intermediate/**`（UHT `Inc/**`、`UnrealSharp/UHT/**` 等）、`Plugins/Rureal/Rust/target/**`、`Plugins/Rureal/Build/Scripts/bin|obj/**`、`Plugins/Rureal/Source/RurealGlue/bin|obj/**`。
- 本地日志/标记/收据/崩溃与自动保存：`Saved/Logs/**`（含 `Round16-*`、`FingerprintGate-*`、`Verify-*`、`Rust-workspace-*`、`UE59-*`、`AutoSDKInfo-*`）、`Saved/Crashes/**`、`Saved/Autosaves/**`、`Saved/Rureal/**`、`Saved/backup-pre-rurealtests/**`、`Saved/*.tmp`、`Saved/Logs/FingerprintGate-markers-*`。
- 临时夹具与本地构建残留：运行期 `rureal_fingerprint_*`、`rureal_test_fixtures*`、`rureal_benchmark*` DLL/清单（当前无残留）；`Binaries/Rust/Win64/my_module-74e635b2c69c008f.dll` 旧版本产物（当前清单引用的是 `my_module-78a2072dd53019f5.dll`）。
- 不应误排除的版本控制文件：`Plugins/Rureal/Rust/Cargo.lock` 与 `Rust/my-module/Cargo.lock` 是已跟踪锁文件的工作树更新（`--locked` 验证通过），应与对应清单/源码一起提交；`Tests/Fixtures/Rust/**` 是测试夹具源而非运行期生成物，归属待确认（见 §11）。

## 10. 按主题建议的提交拆分方案

> 以下为采集时点的建议方案。实际执行时，因生成代码、`rureal-sys`/core 与 C++ 运行时跨 crate/跨语言强耦合，第 1、2 步合并为单个原子提交；`Cargo.toml`/`Cargo.lock` 中 `rureal-benchmarks` 成员与锁条目随第 4 步工具提交加入，以保持各提交自洽。实际提交哈希见 §12。

在 `Plugins/Rureal` 子模块仓库（建议按顺序）：

1. **`feat(codegen): add versioned IR, ABI fingerprint and generated C++ glue`**  
   `Rust/crates/rureal-ir/**`、`Rust/crates/rureal-codegen/**`、`Rust/crates/rureal-sys/{src/codec.rs,build_type_capabilities.rs,type_capabilities.inl,tests/**}`、`Rust/Cargo.toml`、`Rust/Cargo.lock`、`Source/Rureal/Private/RsGeneratedGlue.cpp`、`Source/Rureal/Private/Runtime/RsModuleFingerprint.*`、`Source/Rureal/Public/Interop/RsGeneratedGlue.h`、`Source/Rureal/Rureal.Build.cs`、`Source/RurealGlue/Exporter/**`、`Source/RurealGlue/RurealGlue.ubtplugin.csproj`。
2. **`feat(core): migrate value codec, handle and reflection APIs`**  
   `Rust/crates/rureal-core/**`（含删除旧 per-kind `.inl`/`script/array.rs`、新增 cell/codec/handle/dynamic 文件与测试）、`Rust/crates/rureal-engine/**`、`Rust/crates/rureal-macros/**`、`Rust/crates/rureal/**`、`Source/Rureal/**`（运行时/公共头/绑定实现及删除的旧按类型绑定）、`Source/RurealBinds/**`、`Source/RurealEditor/` 中非测试迁移的生产变更、`Rureal.uplugin` 中非测试模块配置（若确认）。
3. **`test(ue): move and extend UE automation tests in RurealTests`**  
   `Source/RurealTests/**` 全部新增、`Rureal.uplugin` 的 `RurealTests` 模块条目、`Tests/Fixtures/Rust/rureal_test_fixtures/**`、`Tests/Fixtures/Rust/rureal_benchmark/**`，以及对应的旧测试删除（`Source/RurealEditor/Private/Diagnostics/**`、`Source/Rureal/Private/Runtime/*Test*.cpp`、`Source/Rureal/Private/Types/RsDelegateTest.*`、`Source/Rureal/Private/Extensions/Replication/**` 等迁移文件；按实际对应关系配对，确保删除与新增同提交以保留可读的迁移 diff）。
4. **`test(tooling): add fingerprint gate fixtures and xtask staging support`**  
   `Rust/xtask/**`、`Rust/crates/rureal-benchmarks/**`（若确认属于基线工具）、`Tests/Fixtures/Rust/rureal_fingerprint_{missing,empty,mismatch,match}/**`、`Build/Scripts/Test-RurealAutomation.ps1`、`Build/Scripts/Test-RurealFingerprintGate.ps1`、`Build/Scripts/Test-RurealReleaseContract.ps1`、`Build/Scripts/Test-RurealReleaseReview.ps1`、`Build/Scripts/RurealLegacyPerKindBaseline.txt`。
5. **`docs: record type-safety baseline, contract and roadmap`**  
   `Docs/**`（含本文件与 `Roadmap.zh-CN.md`）、`README.md`、`README.zh-CN.md`、`Templates/**`、`Build/Scripts/*.md`（证据/基准/夹具说明文档）。若第 4 步的脚本与文档需合并评审，可将第 4/5 步合并为一个工具与文档提交。

在示例工程 `RurealExample`（父仓库，建议分开）：

6. **`build(example): migrate project and targets to UE 5.9`**  
   `RurealExample.uproject` 与四个 `Source/*.Target.cs`。
7. **`feat(example): adapt my-module to migrated Rureal API`**  
   `Rust/my-module/src/new_rust_actor.rs`、`object_ref_probe.rs`、`Rust/my-module/Cargo.lock`（在插件 API 提交与构建通过后复验）。
8. **`chore(deps): update UnrealSharp submodule`**（或暂不纳入）  
   `Plugins/UnrealSharp` 指针 `c876d22` → `2c1d078`；与 Rureal 基线分开处理，需维护者确认。
9. **`chore: update Rureal submodule pointer`**  
   仅在 `Plugins/Rureal` 提交完成且确认工作树干净后更新 `Plugins/Rureal` 指针；在此之前不能宣称基线已保存。

所有提交均应排除 §9 的生成物、日志、临时夹具与 `my_module-74e...` 旧 DLL。

## 11. 待确认项

1. **归属与范围**：`Plugins/Rureal` 的 376 条路径是否全部纳入本次类型安全基线；特别是新增 `Docs/Plans/**`、`Build/Scripts/**` 文档、`Rust/crates/rureal-benchmarks/**`、`Rust/xtask/**` 与 `Tests/Fixtures/Rust/**` 的提交归属。
2. **测试夹具**：`Tests/Fixtures/Rust/**` 19 个未跟踪源文件（含各夹具 `Cargo.lock`）是否随基线提交；若不提交，需明确从干净检出复现 `Test-RurealAutomation.ps1`/`Test-RurealFingerprintGate.ps1` 的来源。
3. **示例工程改动**：`RurealExample.uproject`、四个 `Target.cs`、`Rust/my-module` 的 API 适配与锁文件是否分为独立提交；`my-module` 的行为调整（结果类型与日志）是否符合预期。
4. **UnrealSharp 指针**：`Plugins/UnrealSharp` 的 `2c1d078` 指针变更是否单独提交、回退还是暂不纳入本次基线。
5. **生成物排除复核**：提交前需确认 `git diff --cached`/文件清单中没有 `Intermediate/**`、`Binaries/**`、`Saved/**`、`Rust/target/**`、`Plugins/Rureal/Intermediate/**` 等生成物；确认是否清理旧 `my_module-74e635b2c69c008f.dll`（当前只读采集未删除）。
6. **未定位运行期现象**：启动阶段 13 条 `Condition failed` 的来源、冷启动 `-NoEOS` 下的 EOS `LogFab` 错误，以及 `HostGlueUnavailable` 产品策略仍开放。
7. **未覆盖验证**：从干净检出完整重建、Game Development/Shipping、PIE/热重载真实交互、Cook/Package 与打包后冷启动、Miri、UE 5.8 真实 UHT 快照用例与完整双向编组/句柄生命周期矩阵仍需后续验证。
8. **文档同步**：`Docs/Plans/Type-Safety-Implementation-Plan.zh-CN.md` 的 §10 仍保留 2026-12-21 的 830 测试快照，属于当时历史记录；本记录与 `Roadmap.zh-CN.md` 采用 2026-12-22 Round16 的 904/1 ignored、192/192、UBT/冷启动与指纹门禁结果。后续如需统一历史文档口径，需单独确认。
9. **基线正式化**：当前未提交、未移动子模块指针，基线未保存；需维护者确认提交拆分与上述归属后，再执行提交并更新父仓库子模块指针。

### 11.1 待确认项决策（2026-12-22 提交固化）

1. **归属与范围**：`Plugins/Rureal` 的全部 376 条采集路径（含本文档新增后共 377 条）纳入本次基线；`Docs/Plans/**`、`Build/Scripts/**`、`Rust/xtask/**` 与 `rureal-benchmarks/**` 均纳入。xtask 生成/维护的 `Rust/xtask/GAMEPLAY_TAGS.md`、`PRIMARY_ASSETS.md` 随工具提交；`Rureal.uplugin` 的 `RurealTests` 随测试提交；`Source/Rureal/Rureal.Build.cs` 的生成胶水 include 配置随代码生成/核心原子提交。
2. **测试夹具**：`Tests/Fixtures/Rust/**` 19 个夹具源文件及各夹具 `Cargo.lock` 全部纳入；`rureal_test_fixtures` 与 `rureal_benchmark` 随测试提交，4 组 `rureal_fingerprint_*` 随工具提交，保证干净检出可重复运行自动化脚本。
3. **示例工程改动**：在父仓库分开提交 `build(example): migrate project and targets to UE 5.9`（`RurealExample.uproject` + 四个 `Source/*.Target.cs`）与 `feat(example): adapt my-module to migrated Rureal API`（`Rust/my-module/src/*.rs` + `Rust/my-module/Cargo.lock`）；保留两个 `Cargo.lock` 更新。
4. **UnrealSharp 指针**：判定 UE 5.9 目标构建需要 `c876d22` → `2c1d078`（该指针包含 UE 5.9 Preview 绑定适配、`ENetMode` 生成类型/头排除、日志格式修复等；Round16 宿主实际加载并构建的是该提交），在父仓库单独提交 `chore(deps): update UnrealSharp submodule for UE 5.9`。
5. **生成物排除复核**：`Intermediate/**`、`Binaries/**`、`Saved/**`、`DerivedDataCache/**`、`Script/**`、`Rust/target/**`、插件 `Intermediate/**`、`Build/Scripts/bin|obj/**`、`Source/RurealGlue/bin|obj/**`、`.idea/**` 均未提交；`Binaries/Rust/Win64/my_module-74e635b2c69c008f.dll` 旧 DLL 不提交（保留为本地本地产物）。
6. **未定位运行期现象**：启动 13 条 `Condition failed` 来源、`-NoEOS` 下 EOS `LogFab` 错误与 `HostGlueUnavailable` 产品策略仍开放。
7. **未覆盖验证**：干净检出完整重建、Game Development/Shipping、PIE/热重载真实交互、Cook/Package 与打包后冷启动、Miri、UE 5.8 真实 UHT 快照用例与完整双向编组/句柄生命周期矩阵仍未验证。
8. **文档同步**：历史文档旧口径不改写；`Docs/Plans/Type-Safety-Implementation-Plan.zh-CN.md` 的 2026-12-21 830 测试快照等历史记录保持原样，本记录与 `Roadmap.zh-CN.md` 采用 2026-12-22 Round16 的 904/1 ignored、192/192 等结果。
9. **基线正式化**：已按 §12 执行插件提交、文档提交、父仓库配套提交与 `Plugins/Rureal` 子模块指针固定。

## 12. 正式基线提交记录（2026-12-22）

`Plugins/Rureal` 子模块仓库提交（按顺序）：

1. `9e4ebbc51d8ab406db9b1cb17216c1ed25b98bb8` `feat(codegen): add versioned IR, ABI fingerprint and typed value codec` — §10 第 1、2 步合并的原子提交（`rureal-ir`、`rureal-codegen`、`rureal-sys`、`rureal-core`、`rureal-macros`、`rureal-engine`、`rureal`、C++ 运行时/绑定/编辑器/Glue 与 `Rureal.Build.cs`）。
2. `59093b3c4596b025db66840bc5a86604c982898b` `test(ue): move and extend UE automation tests in RurealTests` — 旧测试迁移/删除与新增 `Source/RurealTests`、`Rureal.uplugin` 的 `RurealTests` 条目、`Tests/Fixtures/Rust/rureal_test_fixtures/**` 与 `rureal_benchmark/**`（含锁文件）。
3. `62ed5d63b4b35cc0a9d72b0e7cc7e6da883848f4` `test(tooling): add fingerprint gate fixtures and xtask staging support` — `Rust/xtask/**` 及其维护文档、`rureal-benchmarks/**`、4 组指纹夹具、`Build/Scripts/*.ps1` 与 `RurealLegacyPerKindBaseline.txt`、benchmarks 工作区与锁条目。
4. 文档提交（最终插件 HEAD）：`docs: record type-safety baseline, contract and roadmap` — 包含 `Docs/**`、`README.md`、`README.zh-CN.md`、`Templates/**` 与 `Build/Scripts/*.md`；其完整哈希由父仓库 `chore: update Rureal submodule pointer` 提交固定并记录。

父仓库 `RurealExample` 提交（在插件提交后，按顺序）：

- `build(example): migrate project and targets to UE 5.9` — `RurealExample.uproject` 与四个 `Source/*.Target.cs`。
- `feat(example): adapt my-module to migrated Rureal API` — `Rust/my-module/src/new_rust_actor.rs`、`object_ref_probe.rs` 与 `Rust/my-module/Cargo.lock`。
- `chore(deps): update UnrealSharp submodule for UE 5.9` — `Plugins/UnrealSharp` 指针 `c876d22` → `2c1d078`。
- `chore: update Rureal submodule pointer` — 将 `Plugins/Rureal` 固定到上述文档提交。

最终状态：`Plugins/Rureal` 最终 HEAD 为上述文档提交（完整哈希记录于父仓库指针更新提交）；`Plugins/UnrealSharp` 为 `2c1d078dd825fcaaec3fbc0fb5bc37b85c524321`。

本轮（提交后）实测：

- `cargo fmt --all -- --check`：退出码 0。
- `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1`：退出码 0，输出 `Release declarations: host ABI v6, class ABI v24, type ABI v9, schema v3, IR v2, exporter RurealGlue/0.1.0, max container depth 4, schema identity RurealSchema.json; script types 31, capability bits 15, capability kinds 31` 与 `Source/index precheck only`。
- `cargo test -p xtask --offline`：121 passed / 0 failed / 0 ignored。
- 区分既有证据：Round16 的增量 UBT、无夹具冷启动、192 项自动化与指纹门禁日志为提交前既有证据，本轮未重跑；本轮未重跑完整 Rust 工作区测试、UE 构建或自动化。

未纳入/未验证：按 §9 排除的生成物与本地产物均未提交，旧 `my_module-74e635b2c69c008f.dll` 未提交；未改源码语义，未进入第 3 步。干净检出完整重建、Game Development/Shipping、Client/Server、PIE/热重载、World 清理、Cook/Package 与打包后冷启动、Miri、UE 5.8 真实 UHT 快照、`Test-RurealReleaseReview.ps1` 发布复核，以及启动 13 条 `Condition failed`、EOS `LogFab` 与 `HostGlueUnavailable` 仍开放。
