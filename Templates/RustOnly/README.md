# PLUGIN_NAME

Rureal 脚本插件模板。

## 构建

在项目根目录执行：

```bash
cd Plugins/Rureal/Rust
cargo xtask stage --package rureal_plugin --manifest "<项目>/Plugins/PLUGIN_NAME/Rust/PLUGIN_NAME/Cargo.toml" --project "<项目>"
```

脚本源码位于 `Rust/PLUGIN_NAME/src/lib.rs`。插件由项目内的 Rureal 宿主加载。
