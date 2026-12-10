# Rureal 比较基线（M0-01）

本文件冻结一次可重复的比较配置。其它平台、引擎版本或构建配置必须单独登记，
不得借用这里的结论。

| 项 | 值 |
| --- | --- |
| Rureal 提交 | `1ed4120`（本工作树包含互操作修复；以 `git rev-parse HEAD` 为准） |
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
| UE 测试入口 | `UnrealEditor-Cmd.exe <Project>.uproject -ExecCmds="Automation RunTests Rureal" -TestExit="Automation Test Queue Empty" -RurealRequiredTypedBindDll=<Project>/Saved/Rureal/RequiredTypedBindFixture/x86_64-pc-windows-msvc/debug/rureal_required_typed_bind_fixture.dll -RurealMirrorReplacementFixture -unattended -nop4 -nosplash -nullrhi -stdout -abslog=<Project>/Saved/Logs/RurealUnifiedValidation.log`（144 项结果依赖该夹具 DLL 与 `-RurealMirrorReplacementFixture`） |

## 已认证组合

仅在下列组合上宣称达标；每组均绑定实际产物身份与结果。

- Win64 / UE 5.8 / Editor Development：`Saved/Logs/RurealUnifiedValidation.log` 执行 144 项 Rureal 自动化测试，全部 `Result={Success}`。
- Win64 / UE 5.8 / Game Development：构建、Cook、Package 与打包后冷启动均 `Passed`（`D:/Evidence/RurealM505Final3/release-pipeline-evidence.json`，`contentProbe: NotRun`）。
- Win64 / UE 5.8 / Game Shipping：构建、Cook、Package 与打包后冷启动均 `Passed`（同上）。

## 待验证或不支持

- Editor Shipping：`Unsupported`，`Unreal Engine does not support the Editor Shipping configuration.`。
- Editor Cook/Package 与冷启动：`NotRun`，未由当前 Win64 Game 发布流水线覆盖。
- Client / Server：`NotRun`，未由当前 Win64 Game 发布流水线构建或打包。
- Mac / Linux / Arm64（含 LinuxArm64）：构建脚本保留入口，当前 `NotRun`，不宣称达标。
- 其它 UE 版本：`NotRun`；ABI、UHT 语料与动态库布局均可能变化，必须重新生成并重新验证。
- 双端网络与多进程 PIE 已有专项夹具证据，但不在本基线的「已认证组合」内；其状态见路线图 `M4-05`/`M4-06` 与 `Saved/Rureal/NetworkFixture`。

## 产物标识

- 脚本动态库：`Binaries/Rust/Win64/rureal_template-<content-hash>.dll`。
- 清单包含 `identity`（平台、架构、目标、配置、profile、features、schema）与 UHT 分片内容哈希。
- 生成绑定不进入版本控制；夹具源码、测试断言与本基线文件进入版本控制。
