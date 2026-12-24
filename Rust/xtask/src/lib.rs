//! Rureal 脚本 crate 的构建编排库。
//!
//! 二进制入口位于 `main.rs`，这里暴露可测试的构建身份、产物选择、清单发布与
//! 原子写入逻辑，供集成测试和未来的宿主集成复用。

pub mod artifact;
pub mod atomic;
pub mod bindings;
pub mod check;
pub mod content;
pub mod generate;
pub mod hash;
pub mod identity;
pub mod manifest;
pub mod migrate;
pub mod modules;
pub mod options;
pub mod project;
pub mod prune;
pub mod receipt;
pub mod scaffold;
pub mod stage;
