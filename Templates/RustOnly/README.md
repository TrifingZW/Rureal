# PLUGIN_NAME

Rureal 纯 Rust 脚本插件模板 / Rureal Rust-only script plugin template

脚本入口 / Script entry: `Rust/PLUGIN_NAME/src/lib.rs`.

| 版本线 / Contract | 当前值 / Current | 用途 / Use |
|---|---|---|
| `host-abi` | `6` | 宿主 / Host |
| `class-abi` | `24` | 类 / Class |
| `type-abi` | `9` | 类型 / Type |
| `reflection-schema` | `2` | UHT `schemaVersion` |
| `reflection-ir` | `1` | 独立必填 / Required `irVersion` |

## 构建与升级 / Build and upgrade

1. 统一宿主、导出器和 Rust 依赖版本。停掉编辑器、游戏及 watch，备份源码和投放设置（依赖、feature、卸载策略）。按 `Plugins/Rureal/README.zh-CN.md`「ABI 与反射快照升级」隔离旧快照、生成绑定、收据、加载清单与库；不清空共享目录。

   Align host, exporter and Rust dependencies. Stop Editor, game and watch. Preserve sources and deployment settings (dependencies, features, unload policy). Follow “ABI and reflection snapshot migration” in `Plugins/Rureal/README.md` to isolate old snapshots, generated bindings, receipts, manifests and libraries. Do not wipe shared directories.
2. 本插件没有 C++ 模块，仍须先用 UBT/UHT 重建项目的 UE 目标，由 `RurealGlue` 重新导出该目标的反射分片。遇到旧 DLL 或不兼容快照要重建，不能手改版本。

   Even without a C++ module, first rebuild the project's UE target with UBT/UHT for fresh reflection shards from `RurealGlue`. Rebuild stale DLLs and regenerate incompatible snapshots; never patch version numbers.
3. 项目构建后步骤若未投放本 crate，在切换目标前，从 `Plugins/Rureal/Rust` 执行下例。`stage` 负责构建和投放，绑定由 Cargo 构建脚本生成。

   If the project post-build step did not stage this crate, run the following from `Plugins/Rureal/Rust` before switching targets. `stage` builds and deploys; Cargo build scripts generate the bindings.

```text
cargo xtask stage --project "<Project>" --manifest "<Project>/Plugins/PLUGIN_NAME/Rust/PLUGIN_NAME/Cargo.toml" --versioned --target "<TargetName>" --target-type "<TargetType>" --configuration "<Configuration>" --platform "<Platform>" --architecture "<Architecture>"
```

`<Project>` 用项目绝对目录，按实际位置调整工作目录、依赖路径和 `--manifest`；包名取自 `[package].name`。目标名、类型、配置、平台和架构须与刚构建的目标一致（例如 `--platform Win64 --architecture x64`）；Editor 自动启用编辑器分支。投放身份属于本目标，不要把其它目标的清单、顺序文件或库改名复用。按需恢复 `--dependency`、`--features`、`--not-unloadable`。逐目标核对 `Binaries/Rust/<Platform>/` 中的清单、库与收据，Game 重新 Cook/Package，冷启动核对实际加载。确认无引用且不再用于回滚后才回收旧库。

Use an absolute project directory for `<Project>`; adjust the workspace, dependency paths and `--manifest` for your installation. The package comes from `[package].name`. Match target name, type, configuration, platform and architecture (for example `--platform Win64 --architecture x64`). Editor enables editor code automatically. Deployment identity belongs to this target; do not rename or reuse another target's manifest, order file or library. Restore `--dependency`, `--features` and `--not-unloadable` as needed. For each target match manifests and libraries under `Binaries/Rust/<Platform>/` to receipts, Cook/Package Game again and confirm actual loads on cold start. Retire old libraries only when unreferenced and no longer needed for rollback.

## 发布复核 / Release review

版本表只镜像 `Plugins/Rureal` 的当前声明，不是第二套事实来源。不要手改生成绑定、反射快照、投放清单或动态库；旧 DLL 和旧快照应重建或重导出。`reflection-ir` 的 `irVersion` 与 `reflection-schema` 独立校验，缺少或超前都不接受。

The version table mirrors the current declarations in `Plugins/Rureal`; it is not a second source of truth. Do not hand-edit generated bindings, reflection snapshots, deployment manifests or libraries; rebuild stale DLLs and re-export stale snapshots. `reflection-ir`'s `irVersion` is checked separately from `reflection-schema`; a missing or ahead value is rejected.
