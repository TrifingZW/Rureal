# Rureal Win64 释放流水线与证据指南

本指南描述 Rureal 在 Win64 上的目标身份、生成物位置、投放路径与发布证据边界。它是只读约定说明；真正执行的构建、Cook/Package 与 Unreal 自动化测试必须按目标另行取证。

## 关键路径

```text
<Project>/
├─ Plugins/Rureal/                        插件源码与固定入口
├─ Rust/<Module>/Cargo.toml               项目脚本模块（每模块一个 crate 目录）
├─ Intermediate/Rureal/Reflection/        RurealGlue 导出的 *.rureal.json 与 RurealSchema.json
├─ Intermediate/Rureal/Generated/         生成 C++ 胶水
│  └─ <Target>/
│     ├─ RurealGeneratedGlue.inl          目标聚合文件
│     └─ <Module>/RurealGeneratedGlue.inl 模块胶水文件
├─ Binaries/Rust/<Platform>[/arm64]/      按平台/架构投放的库、清单与收据
└─ Saved/Rureal/Startup.txt               启动/注册统计（不等于实例已挂接）
```

`Binaries/Rust/` 下 x64 使用 `Win64/`、`Mac/` 或 `Linux/`；ARM64 使用 `Win64/arm64/`、`Mac/arm64/` 或独立 UE 平台 `LinuxArm64/`。一次构建只选一种架构。这些是投放路径约定，不是新增的认证目标。

## 目标与生成链

1. `RurealGlue`（`Source/RurealGlue/`）通过 UBT/UHT 为每个模块导出 `Intermediate/Rureal/Reflection/<Module>.rureal.json` 与 `Intermediate/Rureal/Reflection/RurealSchema.json`。`RurealSchema.json` 记录 `schemaVersion`、`irVersion`、`exporterVersion`、聚合 `hash` 与分片列表。
2. `Rureal` 模块的构建后步骤（`Rureal.uplugin` 的 `PostBuildSteps`）在存在项目 `Rust/` 或 `Binaries/Rust/<Platform>` 时，从 `Plugins/Rureal/Rust` 运行 `cargo xtask stage --project <Project> --all --versioned ...`，并传入当前 UBT 的 target、configuration、platform 与 `TargetMetadata.json`。
3. 导出器同步调用 `cargo xtask generate`，由 `rureal-codegen::generate_workspace` 读取反射目录（优先 `RUREAL_REFLECTION_DIR`，否则 `<Project>/Intermediate/Rureal/Reflection`），生成并校验目标级 Cargo 工作区到 `Intermediate/Rureal/Bindings/`，同时写出 C++ 胶水到 `Intermediate/Rureal/Generated/`。`Source/Rureal/Rureal.Build.cs` 将生成根目录与目标目录加入 `PrivateIncludePaths` 并登记聚合/模块 `.inl` 为外部依赖。原有单文件 `generated.rs`、`OUT_DIR/generated.rs` 与 `rureal-engine/build.rs` 已在 P6 移除。
4. 固定源码 `Source/Rureal/Private/RsGeneratedGlue.cpp` 通过 `__has_include("RurealGeneratedGlue.inl")` 包含目标聚合文件；聚合文件再包含各模块的 `RurealGeneratedGlue.inl`。若生成物不存在，模块仍可编译，`HasGeneratedGlue()` 返回 false，`GetGeneratedAbiFingerprint()` 返回空串。

## 投放身份与命令

由 `Rureal.uplugin` post-build 或手工投放生成的标准清单名为：

```text
<module>.<Configuration>.<TargetType>.RurealLoad.json
```

示例（参数需替换为实际构建身份；路径与目标参数必须与刚构建的目标一致）：

```text
cargo xtask stage --project "D:/Projects/MyGame" --manifest "D:/Projects/MyGame/Plugins/MyScripts/Rust/MyScripts/Cargo.toml" --versioned --target MyGameEditor --target-type Editor --configuration Development --platform Win64 --architecture x64
```

说明：

- `--ubt-metadata` 由 UE 5.8 的 post-build 步骤传入；手工投放不按构建机猜测架构，`--target-triple` 若指定必须与实际目标一致。
- `--all`（或未给 `--module` / `--package` / `--manifest` 时的默认项目投放）会按发现结果投放受管模块，并清理已消失的受管模块清单、无引用库与收据条目；显式 `--manifest` 的独立/插件 crate 与其它目标身份产物不会被误删。
- `--versioned` 投放带内容寻址文件名的动态库并在清单中指向它；同目录下其它配置、目标和旧版本可能同时存在，不要整目录清理。
- `RurealLoadOrder.json` 在同一运行目录共享；`--load-order` 只在最后一次投放该身份时请求。
- `Rureal.Build.cs` 与 `xtask` 只允许单一 `x64` 或 `arm64` 架构；多架构目标会直接失败。

## Win64 发布证据清单

一次可复核的 Win64 目标发布应保存以下证据（均为只读输入，不依赖脚本执行）：

- **构建身份**：项目路径、目标名/类型/配置、平台/架构、Rust triple、Cargo profile、feature、依赖与卸载策略；`TargetMetadata.json`。
- **反射与指纹**：`RurealSchema.json`、各 `*.rureal.json` 分片及其 `sha256:` 指纹、`exporterVersion`、`RUREAL_ABI_FINGERPRINT` / 生成胶水中的 `RurealGeneratedAbiFingerprint`。
- **生成与编译**：生成的 `Intermediate/Rureal/Generated/<Target>/...` 路径清单与内容哈希、构建日志、UBT/UHT 目标与模块列表；生成物不得出现在 Git 追踪列表。
- **投放产物**：`Binaries/Rust/Win64/`（或 `Win64/arm64/`）下实际被引用的动态库、`*.RurealLoad.json` 清单、`RurealLoadOrder.json`（若使用）与收据条目的哈希和对应关系。
- **运行验证**：冷启动日志、模块加载/注册日志、`Saved/Rureal/Startup.txt`、诊断命令输出；Game 需另含 Cook/Package 结果与打包后冷启动记录。
- **独立复核**：冻结的 M5-05 流水线目录与 `release-review.json`，由 `Build/Scripts/Test-RurealReleaseReview.ps1` 只读校验三轮证据、交叉引用覆盖、预期工作树及退役路径/临时开关。结构见 [`Docs/Interop-Alignment.zh-CN.md`](../../Docs/Interop-Alignment.zh-CN.md)。

## 只读检查入口

```text
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseReview.ps1 -PipelineDirectory <冻结流水线目录>
```

两个脚本只读取源码、Git 索引、本地生成物（存在时）或冻结证据；不构建、不运行 Cargo、不启动 Unreal、不清理目录、不执行报告中的命令，也不把目标标记为 `Passed` 或认证发布。本次文档变更未执行新的 Win64 UBT/UE 构建与打包；实际目标证据仍需重新采集。
