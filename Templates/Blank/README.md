# PLUGIN_NAME

Rureal C++/Rust 联合插件模板。

## 构建

1. 使用同一版本的 Rureal 宿主和 Rust 依赖重建所需的 Unreal 目标，先由 UBT/UHT 导出本次构建的反射快照。C++ 模块随 Unreal 目标构建。
2. 若该构建未投放本插件的 Rust crate，从项目内的 Rureal Rust 工作区投放：

```bash
cd "<Project>/Plugins/Rureal/Rust"
cargo xtask stage --project "<Project>" --manifest "<Project>/Plugins/PLUGIN_NAME/Rust/PLUGIN_NAME/Cargo.toml" --versioned \
  --target "<TargetName>" --target-type "<TargetType>" --configuration "<Configuration>" --platform "<Platform>"
```

`<Project>` 是项目目录的绝对路径；若 Rureal 插件不在 `<Project>/Plugins/Rureal`，同时替换命令中的 `cd` 路径和 `--manifest` 路径。包名由该清单的 `[package].name` 确定。目标参数须与刚构建的 Unreal 目标一致；`--target-type Editor` 已启用编辑器脚本分支，无需再加 `--editor`。

脚本源码位于 `Rust/PLUGIN_NAME/src/lib.rs`。ABI/IR 升级时，先按 `Plugins/Rureal/README.zh-CN.md` 中的「ABI 与反射快照升级」清理生成物并记录投放设置，再按上面的顺序导出、重建和投放；不要复用旧动态库、反射快照或生成绑定。
