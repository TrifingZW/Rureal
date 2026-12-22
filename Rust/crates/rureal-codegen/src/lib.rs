//! 依据 `RurealGlue` UnrealHeaderTool 导出器产出的 Rureal 反射 JSON，
//! 生成 Rust 引擎绑定。

mod adapter;
pub mod compile_fixture;
mod fingerprint;
mod format;
mod generator;
mod model;
mod names;
mod render;
mod render_cpp;
mod typed_thunk;

pub use fingerprint::{
    CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION, abi_fingerprint_inputs,
    artifact_abi_fingerprint, snapshot_abi_fingerprint,
};
pub use generator::{check_snapshot_version, generate};
pub use model::{GenerateReport, ShardAbiFingerprint, TypedThunkAdapter};
pub use rureal_ir::{AbiFingerprintInputs, IR_VERSION, SCHEMA_VERSION};
