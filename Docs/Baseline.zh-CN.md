# Rureal 比较基线（M0-01）

本文件冻结一次可重复的比较配置。其它平台、引擎版本或构建配置必须单独登记，
不得借用这里的结论。

| 项 | 值 |
| --- | --- |
| Rureal 提交 | `1ed4120`（历史冻结快照；本次复核 HEAD 见下行） |
| UnrealSharp 提交 | `8073a021ee0455669dfa735cc3326b55c34708f0` |
| 引擎 | Unreal Engine 5.8.4 |
| Build ID | `5.8.4-58902052++UE5+Release-5.8` |
| UHT | UE 5.8 内置 UHT（`Engine/Binaries/DotNET/UnrealBuildTool` 同版本） |
| 首发目标 | Win64 / `RurealTemplateEditor` |
| 配置 | Development（编辑器自动化）、Game Development / Game Shipping（发布流水线）；Editor Shipping 引擎不支持 |
| 启用模块 | `Rureal`、`RurealBinds`、`RurealAsyncBlueprint`、`RurealEditor`、`RurealUtilities` |
| Rust | 1.100.1（`stable-x86_64-pc-windows-msvc`） |
| Cargo | 1.100.1 |
| Cargo profile | `dev`（脚本模块）/ `release` 仅用于发布验证 |
| 脚本模块 | `rureal_template`（夹具位于 `<Project>/Rust/crates/rureal_template`） |
| 反射语料 | `<Project>/Intermediate/Rureal/Reflection/*.rureal.json` |
| 部署目录 | `<Project>/Binaries/Rust/Win64` |
| 清单 | `*.RurealLoad.json` schema 2；`RurealLoadOrder.json` schema 1 |
| Rust 测试入口 | `cargo test -p rureal -p rureal-codegen -p rureal-core -p rureal-macros -p rureal-sys -p xtask` |
| UE 测试入口 | `UnrealEditor-Cmd.exe <Project>.uproject -ExecCmds="Automation RunTests Rureal" -TestExit="Automation Test Queue Empty" -RurealRequiredTypedBindDll=<Project>/Saved/Rureal/RequiredTypedBindFixture/x86_64-pc-windows-msvc/debug/rureal_required_typed_bind_fixture.dll -RurealMirrorReplacementFixture -unattended -nop4 -nosplash -nullrhi -stdout -abslog=<Project>/Saved/Logs/RurealUnifiedValidation.log`（144 项结果依赖该夹具 DLL 与 `-RurealMirrorReplacementFixture`）；2026-12-14 统一复跑使用 `-ExecCmds="Automation RunTests Rureal" -TestExit="Automation Test Queue Empty" -unattended -nop4 -nosplash -nullrhi -stdout -abslog=<Project>/Saved/Logs/RurealUnifiedValidation20261214Final.log`，未传上述夹具开关，故 `Rureal.Interop.LoadedRequiredTypedBind` 变体未枚举 |
| 本次复核 HEAD | `82a0f8545445346c60d832a6ddbf3f77548c34dd`（工作树另有未提交源码改动；以 `git rev-parse HEAD` 和 `git status` 为准） |
| 发布版本线 | `host-abi` 6 / `class-abi` 24 / `type-abi` 9；`reflection-schema` 2 + `reflection-ir` 1（独立 `irVersion`） |
| M6-05 预检 | `Build/Scripts/Test-RurealReleaseContract.ps1`（只读源码与 Git 索引；2026-12-14 工作树预检通过，不认证目标） |
| M6-06 复核 | `Build/Scripts/Test-RurealReleaseReview.ps1`（三轮证据关联；2026-12-14 仅运行合成夹具，未关联真实冻结证据） |

发布版本线只镜像源码声明，并由 M6-05 预检按每个版本键至多一行核对；本文件不是第二套版本事实来源。

## 已认证组合

仅在下列组合上宣称达标；每组均绑定实际产物身份与结果。项目当前只支持 Win64；其它平台 `OutOfScope`，不在计划内，不扩大本表。

- Win64 / UE 5.8 / Editor Development，2026-12-10 历史审计：`Saved/Logs/RurealUnifiedValidation.log` 执行 144 项 Rureal 自动化测试，全部 `Result={Success}`。
- Win64 / UE 5.8 / Editor Development，2026-12-14 统一复跑：`Saved/Logs/RurealUnifiedValidation20261214Final.log` 执行 175 项 Rureal 自动化测试，175 项均 `Test Completed. Result={Success}`；第 4208 行队列汇总为 `...Automation Test Queue Empty 175 tests performed.`。本轮日志确认覆盖的测试族：typed thunk 与容器帧（`Rureal.Interop.TypedThunk.ArrayFrame`、`Rureal.Interop.TypedThunk.Containers`）、RPC callspace（`Rureal.Interop.RpcCallspaceExclusions`）、委托签名与移除（`Rureal.Interop.DelegateBindingSignature`、`Rureal.Interop.DelegateRemoval`、`Rureal.Interop.NativeDelegateRemoval`）、Rust 派生与父调用（`Rureal.Async.RustDerivedCancellableAction`、`Rureal.Runtime.ScriptInheritanceGeneratedParent`、`Rureal.Runtime.ScriptParentCallNativeEvent`）、SCS 根矩阵/默认根替换/继承类变化（`Rureal.Runtime.SCS.RootMatrix`、`Rureal.Runtime.SCS.DefaultRootReplacement`、`Rureal.Runtime.SCS.InheritedClassChange`）、FieldNotify（`Rureal.Runtime.FieldNotifyAdapter`、`Rureal.Runtime.FieldNotifyAdapterSafety`）、异步可取消与 PIE 类型世界（`Rureal.Async.CancellablePerInstance`、`Rureal.Runtime.PIESubsystemActivation`）、DeveloperSettings（`Rureal.Runtime.DeveloperSettingsRegistrationAndIni`）、编辑器放置与动作库刷新（`Rureal.Runtime.EditorPlacementRefresh`、`Rureal.Runtime.EditorScriptTypeMenuRefresh`、`Rureal.Runtime.EditorScriptBlueprintRecompile`）、复制条件/RPC/子对象（`Rureal.Replication.LifetimeConditions`、`Rureal.Replication.RpcDeclaration`、`Rureal.Replication.SubobjectLifecycle`、`Rureal.Replication.SubobjectProperties`）。该 175 项是 Editor Development 单进程自动化结果，不扩大下两条 Game 流水线结论，也不构成 G2/G3 放行。
- Win64 / UE 5.8 / Game Development：构建、Cook、Package 与打包后冷启动均 `Passed`（`D:/Evidence/RurealM505Final3/release-pipeline-evidence.json`，`contentProbe: NotRun`）。
- Win64 / UE 5.8 / Game Shipping：构建、Cook、Package 与打包后冷启动均 `Passed`（同上）。

`M4-06` 的专用进程 PIE smoke（`rureal.TestPIE`）与隔离 `ScriptModuleUnload.Reload` 证据见路线图 §4；它们是 Win64 / UE 5.8.4 Development Editor 的专项证据，不属于 175 项 Automation 队列，也不构成新的已认证组合。

## 待验证或不支持

- 模块种类（Runtime / UncookedOnly / Editor）由 `Test-RurealTargetSupport.ps1` 单列声明；`UncookedOnly` 不是 UE TargetType，不产生独立构建、Cook/Package 或冷启动证据。
- Editor Shipping：`Unsupported`，`Unreal Engine does not support the Editor Shipping configuration.`。
- Editor Cook/Package 与冷启动：`NotApplicable`，Editor 不是打包目标。
- Client / Server：`Unsupported`，安装版 UE 5.8 不提供 Client/Server TargetType（`Client/Server targets are not currently supported from this engine distribution.`）。
- Mac / Linux / Arm64（含 LinuxArm64）：`OutOfScope`（2026-12-14 项目范围决定）；不要求取证，不宣称支持。
- 其它 UE 版本：`NotRun`；ABI、UHT 语料与动态库布局均可能变化，必须重新生成并重新验证。
- 双端网络与多进程 PIE 已有专项夹具证据，但不在本基线的「已认证组合」内；其状态见路线图 `M4-05`/`M4-06` 与 `Saved/Rureal/NetworkFixture`。

## 产物标识

- 脚本动态库：`Binaries/Rust/Win64/rureal_template-<content-hash>.dll`。
- 清单包含 `identity`（平台、架构、目标、配置、profile、features、schema）与 UHT 分片内容哈希。
- 生成绑定不进入版本控制；夹具源码、测试断言与本基线文件进入版本控制。
