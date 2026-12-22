//! 生成驱动、输入加载与确定性格式化。

use std::collections::{BTreeMap, btree_map::Entry};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_ir::{IrDiagnostic, RurealSnapshot};
use serde_json::Value;

use crate::adapter::adapt_snapshot;
use crate::fingerprint::{artifact_abi_fingerprint, snapshot_abi_fingerprint};
use crate::format::format_source;
use crate::model::{ClassDef, EnumDef, GenerateReport, ShardAbiFingerprint, StructDef};
use crate::render::render_with_stats;
use crate::render_cpp::{GlueShard, extract_shard, render_outputs};
use rureal_ir::{IR_VERSION, SCHEMA_VERSION};

static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(0);

/// Reject snapshots from another exporter/IR generation before consuming their contents.
pub fn check_snapshot_version(value: &Value, source: &str) -> Result<(), String> {
    let schema = value.get("schemaVersion").and_then(Value::as_u64);
    let ir = value.get("irVersion").and_then(Value::as_u64);
    if schema == Some(SCHEMA_VERSION) && ir == Some(IR_VERSION) {
        return Ok(());
    }

    let actual_schema =
        value.get("schemaVersion").map_or_else(|| "missing".to_string(), Value::to_string);
    let actual_ir = value.get("irVersion").map_or_else(|| "missing".to_string(), Value::to_string);
    Err(format!(
        "{source}: [incompatible_version] incompatible reflection snapshot (expected schemaVersion \
         {SCHEMA_VERSION}, irVersion {IR_VERSION}; got schemaVersion {actual_schema}, irVersion \
         {actual_ir}). Rebuild the Unreal target with the current RurealGlue exporter and regenerate \
         the bindings."
    ))
}

/// 读取 `reflection_dir` 中所有 `*.rureal.json`，仅在生成内容发生变化时重写 `output_file`。
pub fn generate(reflection_dir: &Path, output_file: &Path) -> Result<GenerateReport, String> {
    let mut files = collect_inputs(reflection_dir)?;
    files.sort();

    if files.is_empty() {
        return Err(format!(
            "no *.rureal.json files under {}; run a UBT build first",
            reflection_dir.display()
        ));
    }

    let mut classes: Vec<ClassDef> = Vec::new();
    let mut structs: Vec<StructDef> = Vec::new();
    let mut enums: Vec<EnumDef> = Vec::new();
    let mut type_sources = BTreeMap::new();
    let mut shard_fingerprints = Vec::new();
    let mut glue_shards: Vec<GlueShard> = Vec::new();

    for file in &files {
        let text = fs::read_to_string(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        let source = file.display().to_string();
        let snapshot = load_snapshot(&source, &text)?;
        log_snapshot_diagnostics(&source, &snapshot);
        let fingerprint = validate_snapshot_fingerprint(&source, &snapshot)?;
        glue_shards.push(extract_shard(&source, &fingerprint, &snapshot)?);
        shard_fingerprints.push(ShardAbiFingerprint {
            source: source.clone(),
            fingerprint,
        });

        let adapted = adapt_snapshot(&source, &snapshot)?;
        for class in adapted.classes {
            register_type_path(&mut type_sources, &class.path, &source)?;
            classes.push(class);
        }
        for structure in adapted.structs {
            register_type_path(&mut type_sources, &structure.path, &source)?;
            structs.push(structure);
        }
        for enumeration in adapted.enums {
            register_type_path(&mut type_sources, &enumeration.path, &source)?;
            enums.push(enumeration);
        }
    }

    classes
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));
    structs
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));
    enums
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));

    let abi_fingerprint = artifact_abi_fingerprint(
        &shard_fingerprints.iter().map(|entry| entry.fingerprint.clone()).collect::<Vec<_>>(),
    );
    let (source, stats) = render_with_stats(&classes, &structs, &enums, &abi_fingerprint)?;
    let source = format_source(&source);
    let glue_outputs = render_outputs(&glue_shards, &abi_fingerprint)?;
    let generated_root = generated_root(reflection_dir);

    let mut changed = write_if_changed(output_file, &source)?;
    let mut generated_cpp_glue = Vec::with_capacity(glue_outputs.len());
    for glue in &glue_outputs {
        let path = generated_root.join(&glue.relative_path);
        changed |= write_if_changed(&path, &glue.content)?;
        generated_cpp_glue.push(path.display().to_string());
    }

    Ok(GenerateReport {
        inputs: files.iter().map(|path| path.display().to_string()).collect(),
        abi_fingerprint,
        shard_fingerprints,
        classes: classes.len(),
        structs: stats.structs,
        enums: stats.enums,
        functions: stats.functions,
        typed_thunk_adapters: stats.typed_thunk_adapters,
        rpc_exclusions: stats.rpc_exclusions,
        generated_cpp_glue,
        changed,
    })
}

/// 标准导出布局 `.../Intermediate/Rureal/Reflection` 的胶水落到同级
/// `.../Intermediate/Rureal/Generated`；其它布局（测试或自定义反射目录）落到
/// `<reflection_dir>/Generated`，避免不同反射输入共享同一输出目录。
fn generated_root(reflection_dir: &Path) -> PathBuf {
    let standard_layout = reflection_dir
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("Reflection"))
        && reflection_dir
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("Rureal"))
        && reflection_dir
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("Intermediate"));
    if standard_layout {
        if let Some(parent) = reflection_dir.parent() {
            return parent.join("Generated");
        }
    }
    reflection_dir.join("Generated")
}

/// 仅在内容变化时写文件；同目录临时文件写完后再替换目标，避免留下半截文件。
fn write_if_changed(path: &Path, content: &str) -> Result<bool, String> {
    if let Ok(existing) = fs::read_to_string(path)
        && existing == content
    {
        return Ok(false);
    }

    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }

    let file_name = path
        .file_name()
        .ok_or_else(|| format!("output path has no file name: {}", path.display()))?
        .to_string_lossy();
    let temp_name = format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed)
    );
    let temp_path =
        parent.map_or_else(|| PathBuf::from(&temp_name), |parent| parent.join(&temp_name));

    if let Err(error) = fs::write(&temp_path, content.as_bytes()) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("cannot write {}: {error}", path.display()));
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("cannot replace {}: {error}", path.display()));
    }
    Ok(true)
}

fn load_snapshot(source: &str, json: &str) -> Result<RurealSnapshot, String> {
    rureal_ir::parse_snapshot(source, json)
        .map_err(|diagnostics| format_diagnostics(source, &diagnostics))
}

fn validate_snapshot_fingerprint(
    source: &str,
    snapshot: &RurealSnapshot,
) -> Result<String, String> {
    let computed = snapshot_abi_fingerprint(snapshot)
        .map_err(|diagnostic| format_diagnostics(source, std::slice::from_ref(&diagnostic)))?;
    if let Some(expected) = snapshot.abi_fingerprint.as_deref()
        && expected != computed
    {
        return Err(format!(
            "{source}: [abi_fingerprint_mismatch] reflection snapshot fingerprint mismatch: expected \
             {expected}, computed {computed}. Rebuild the Unreal target with the current \
             RurealGlue exporter and re-export the snapshot, then regenerate the bindings."
        ));
    }
    Ok(computed)
}

fn format_diagnostics(source: &str, diagnostics: &[IrDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let mut line = format!("{source}: [{}]", diagnostic.code);
            if let Some(key) = &diagnostic.type_key {
                line.push(' ');
                line.push_str(&key.path);
            }
            if let Some(member) = &diagnostic.member {
                line.push_str("::");
                line.push_str(member);
            }
            line.push_str(": ");
            line.push_str(&diagnostic.message);
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn log_snapshot_diagnostics(source: &str, snapshot: &RurealSnapshot) {
    for diagnostic in &snapshot.diagnostics {
        let mut context = format!("{source}");
        if let Some(key) = &diagnostic.type_key {
            context.push(' ');
            context.push_str(&key.path);
        }
        if let Some(member) = &diagnostic.member {
            context.push_str("::");
            context.push_str(member);
        }
        eprintln!(
            "cargo:warning=rureal-codegen: {context}: [{}] {}",
            diagnostic.code, diagnostic.message
        );
    }
}

fn collect_inputs(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;

    let mut files = Vec::new();
    for entry in entries {
        let path =
            entry.map_err(|error| format!("cannot read {}: {error}", directory.display()))?.path();
        let is_manifest = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".rureal.json"));
        if is_manifest {
            files.push(path);
        }
    }

    // Filesystem iteration order must not leak into reports or diagnostics.
    files.sort();
    Ok(files)
}

pub(crate) fn log_unsupported(message: &str) {
    eprintln!("cargo:warning=rureal-codegen: skipped {message}");
}

/// Register an Unreal type identity and report both sources on collision.
fn register_type_path(
    sources: &mut BTreeMap<String, String>,
    path: &str,
    source: &str,
) -> Result<(), String> {
    match sources.entry(path.to_ascii_lowercase()) {
        Entry::Vacant(entry) => {
            entry.insert(source.to_owned());
            Ok(())
        }
        Entry::Occupied(entry) => Err(format!(
            "{source}: [duplicate_type_path] duplicate UE type path '{path}' (first declared in {})",
            entry.get()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 大模块格式化必须是确定性的、幂等的，并且不依赖外部格式化进程。
    #[test]
    fn formats_large_generated_modules_deterministically() {
        use std::fmt::Write as _;

        let mut source = String::new();
        for index in 0..20_000 {
            writeln!(source, "fn generated_{index}(){{}}").unwrap();
        }
        let formatted = format_source(&source);
        let mut lines = formatted.lines();
        for index in 0..20_000 {
            let expected = format!("fn generated_{index}() {{}}");
            assert_eq!(lines.next(), Some(expected.as_str()));
        }
        assert_eq!(lines.next(), None);
        assert_eq!(format_source(&source), formatted);
        assert_eq!(format_source(&formatted), formatted);
    }

    /// 生成器源码不得再通过外部进程调用 rustfmt。
    #[test]
    fn generator_has_no_external_rustfmt_process() {
        let generator = include_str!("generator.rs");
        let format = include_str!("format.rs");
        let process_command = concat!("Command::new(", "\"rustfmt\"", ")");
        let process_import = concat!("std::process::", "Command");
        for source in [generator, format] {
            assert!(!source.contains(process_command));
            assert!(!source.contains(process_import));
        }
    }

    /// Matching short names in separate packages are not duplicate UE identities.
    #[test]
    fn duplicate_type_paths_report_both_sources() {
        let mut sources = BTreeMap::new();
        register_type_path(&mut sources, "/Script/First.Shared", "First.rureal.json").unwrap();
        register_type_path(&mut sources, "/Script/Second.Shared", "Second.rureal.json").unwrap();
        let error = register_type_path(&mut sources, "/script/first.SHARED", "Other.rureal.json")
            .unwrap_err();
        assert!(error.contains("Other.rureal.json"));
        assert!(error.contains("/script/first.SHARED"));
        assert!(error.contains("First.rureal.json"));
        assert!(error.contains("duplicate_type_path"));
    }
}
