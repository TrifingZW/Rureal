//! 依据 `RurealGlue` UnrealHeaderTool 导出器产出的 Rureal 反射 JSON，
//! 生成 Rust 引擎绑定。

mod adapter;
mod analysis;
pub mod compile_fixture;
mod corpus;
mod fingerprint;
mod format;
mod model;
mod names;
mod output;
mod planning;
mod providers;
mod registry;
mod render;
mod render_cpp;
mod snapshot;
pub mod split;
mod typed_thunk;
mod workspace;

pub use corpus::{
    CorpusIdentity, CorpusManifest, CorpusShardRecord, SCHEMA_IDENTITY_FILE, ValidatedCorpus,
    ValidatedShard, read_corpus_manifest, validate_corpus,
};
pub use fingerprint::{
    CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION, abi_fingerprint_inputs,
    artifact_abi_fingerprint, snapshot_abi_fingerprint,
};
pub use model::{ShardAbiFingerprint, TypedThunkAdapter};
pub use rureal_ir::{AbiFingerprintInputs, IR_VERSION, SCHEMA_VERSION};
pub use snapshot::check_snapshot_version;
pub use split::{HandwrittenExtension, SplitGenerateReport, SplitTypeFile, generate_split_files};
pub use workspace::{
    WorkspaceExtension, WorkspaceGenerateReport, WorkspaceModuleSummary, WorkspacePackageSummary,
    WorkspaceProvidedSlot, WorkspaceTypeFile, generate_workspace,
};

/// Compute the artifact ABI fingerprint for a validated reflection corpus without writing files.
pub fn corpus_abi_fingerprint(reflection_dir: &std::path::Path) -> Result<String, String> {
    let corpus = validate_corpus(reflection_dir)?;
    let analysis = crate::analysis::analyze_corpus(&corpus)?;
    Ok(analysis.abi_fingerprint)
}

/// 将任意名称转为合法的 Rust 标识符（必要时加 `r#` 原始标识符前缀）。
pub fn rust_identifier(name: &str) -> String {
    names::rust_ident(name)
}
