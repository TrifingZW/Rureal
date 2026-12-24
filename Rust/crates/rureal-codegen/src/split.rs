//! 隔离的按类型文件布局输出入口。
//!
//! 该入口仅用于测试与隔离验证：不接入生产默认链、xtask、UBT 或 PostBuild，
//! 也不改变用户导入、运行时或 ABI。生产默认链只使用工作区生成入口；单文件
//! `generated.rs` 入口已在 P6 移除。

use std::path::Path;

use crate::analysis::analyze_corpus;
use crate::corpus::validate_corpus;
use crate::format::format_source;
use crate::model::{ShardAbiFingerprint, TypedThunkAdapter};
use crate::output::write_if_changed;
use crate::render::render_split_with_stats;

/// 受控手写扩展模块声明：在对应 UE 模块入口文件里以相对 `#[path]` 引入。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandwrittenExtension {
    /// UE 模块名（如 `CoreUObject`）。
    pub module: String,
    /// 生成的模块标识符（如 `plane_ext`）。
    pub name: String,
    /// 相对生成模块入口源文件的 `#[path]` 文本。
    pub path: String,
}

/// 单个生成类型到独立文件的映射。
#[derive(Clone, Debug)]
pub struct SplitTypeFile {
    pub type_path: String,
    pub rust_name: String,
    pub kind: String,
    pub module: String,
    pub file: String,
}

/// 隔离布局输出报告。
#[derive(Clone, Debug)]
pub struct SplitGenerateReport {
    pub inputs: Vec<String>,
    pub abi_fingerprint: String,
    pub shard_fingerprints: Vec<ShardAbiFingerprint>,
    pub classes: usize,
    pub structs: usize,
    pub enums: usize,
    pub functions: usize,
    pub typed_thunk_adapters: Vec<TypedThunkAdapter>,
    pub rpc_exclusions: Vec<String>,
    pub modules: Vec<String>,
    pub registered_types: usize,
    pub files: Vec<String>,
    pub type_files: Vec<SplitTypeFile>,
    pub changed: bool,
}

/// 从反射语料生成按模块/类型拆分的文件树到 `output_dir`。
///
/// 仅测试/验证入口调用；每个生成类型独立源文件，模块入口只负责组织、
/// 必要重导出与汇总函数，不生成 `mod.rs` 或巨型聚合源码。
pub fn generate_split_files(
    reflection_dir: &Path,
    output_dir: &Path,
    extensions: &[HandwrittenExtension],
) -> Result<SplitGenerateReport, String> {
    let corpus = validate_corpus(reflection_dir)?;
    if corpus.shards.is_empty() {
        return Err(format!(
            "no *.rureal.json shards listed by {}; run a UBT build first",
            reflection_dir.join(crate::corpus::SCHEMA_IDENTITY_FILE).display()
        ));
    }

    for extension in extensions {
        validate_extension(extension)?;
    }
    let analysis = analyze_corpus(&corpus)?;
    let providers = crate::providers::register_generated_providers(&analysis.registry)?;
    if providers.type_count() != analysis.registry.len() {
        return Err(format!(
            "provider registry mismatch: {} type(s) registered but {} provider(s)",
            analysis.registry.len(),
            providers.type_count()
        ));
    }
    let rendered = render_split_with_stats(
        &analysis.classes,
        &analysis.structs,
        &analysis.enums,
        &analysis.abi_fingerprint,
        &analysis.target_type,
        extensions,
    )?;

    let mut changed = false;
    let mut files = Vec::with_capacity(rendered.files.len());
    for file in &rendered.files {
        let path = output_dir.join(&file.path);
        let formatted = format_source(&file.content);
        changed |= write_if_changed(&path, &formatted)?;
        files.push(path.display().to_string());
    }

    Ok(SplitGenerateReport {
        inputs: analysis.inputs,
        abi_fingerprint: analysis.abi_fingerprint,
        shard_fingerprints: analysis.shard_fingerprints,
        classes: analysis.classes.len(),
        structs: rendered.stats.structs,
        enums: rendered.stats.enums,
        functions: rendered.stats.functions,
        typed_thunk_adapters: rendered.stats.typed_thunk_adapters,
        rpc_exclusions: rendered.stats.rpc_exclusions,
        modules: rendered.modules,
        registered_types: analysis.registry.len(),
        files,
        type_files: rendered
            .type_files
            .into_iter()
            .map(|entry| SplitTypeFile {
                type_path: entry.type_path,
                rust_name: entry.rust_name,
                kind: entry.kind.to_string(),
                module: entry.module,
                file: entry.relative_path,
            })
            .collect(),
        changed,
    })
}

fn validate_extension(extension: &HandwrittenExtension) -> Result<(), String> {
    if extension.module.trim().is_empty() {
        return Err("handwritten extension module must not be empty".to_string());
    }
    let name = extension.name.trim();
    if name.is_empty()
        || name.starts_with(|character: char| character.is_ascii_digit())
        || !name.chars().all(|character| character.is_ascii_alphanumeric() || character == '_')
        || crate::names::rust_ident(name) != name
    {
        return Err(format!("invalid handwritten extension module name '{name}'"));
    }
    let path = extension.path.trim();
    if path.is_empty()
        || path.contains('\0')
        || path.starts_with('/')
        || path.starts_with('\\')
        || Path::new(path).is_absolute()
    {
        return Err(format!("handwritten extension path must be relative: '{}'", extension.path));
    }
    Ok(())
}
