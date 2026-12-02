//! 依据 `RurealGlue` UnrealHeaderTool 导出器产出的 Rureal 反射 JSON，
//! 生成 Rust 引擎绑定。

mod generator;
mod model;
mod parse;
mod render;

pub use generator::generate;
pub use model::{GenerateReport, SCHEMA_VERSION};
