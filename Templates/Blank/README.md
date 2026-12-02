# PLUGIN_NAME

Rureal C++/Rust 联合插件模板。

## 构建

1. 构建插件的 C++ 模块。
2. 在项目根目录执行：

```bash
cd Plugins/Rureal/Rust
cargo xtask stage --package rureal_plugin --manifest "<项目>/Plugins/PLUGIN_NAME/Rust/PLUGIN_NAME/Cargo.toml" --project "<项目>"
```

脚本源码位于 `Rust/PLUGIN_NAME/src/lib.rs`。
