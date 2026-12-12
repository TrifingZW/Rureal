//! 依据 `RurealGlue` UnrealHeaderTool 导出器产出的 Rureal 反射 JSON，
//! 生成 Rust 引擎绑定。

pub mod compile_fixture;
mod generator;
mod model;
mod names;
mod parse;
mod render;
mod typed_thunk;

pub use generator::{check_snapshot_version, generate};
pub use model::{GenerateReport, IR_VERSION, SCHEMA_VERSION, TypedThunkAdapter};
