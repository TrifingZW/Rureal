//! 只读迁移检查：旧脚本清单/源码向 `ue` 门面与目标级绑定工作区迁移。
//!
//! 默认只读取和输出建议，不写入用户文件。`--diff` 仅打印可审阅差异。
//! 重点检查：
//! - 仍直接依赖插件 `rureal-engine` 的 `Cargo.toml`（必须显式迁移依赖，
//!   仅添加门面 `pub use` 无法修复 Cargo 路径）；
//! - `rureal_engine::*` 导入、`#[entry]` 与旧指纹导出引用；
//! - 旧公开模块逐项状态（见 [`OLD_PUBLIC_MODULES`]）。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::modules::discover_project_modules;
use crate::project::find_project_root;

/// 旧 `rureal-engine` 公开模块的逐项迁移状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegacyModuleStatus {
    pub module: &'static str,
    pub status: &'static str,
    pub facade_path: Option<&'static str>,
    pub notes: &'static str,
}

/// 版本常量与 `fastpath` 兼容面清单，供迁移检查和测试核对。
pub const VERSION_CONSTANT_REEXPORTS: &[&str] = &[
    "RUREAL_ABI_FINGERPRINT",
    "RUREAL_ABI_FINGERPRINT_NUL",
    "RUREAL_CODEGEN_VERSION",
    "RUREAL_DESCRIPTOR_ABI_VERSION",
    "RUREAL_HOST_ABI_VERSION",
    "RUREAL_IR_VERSION",
    "RUREAL_SCHEMA_VERSION",
    "RUREAL_TARGET_TYPE",
];

pub const FASTPATH_REEXPORTS: &[&str] =
    &["ActorHandle", "actor_location", "actor_rotation", "actor_scale3d", "actor_velocity"];

pub const OLD_PUBLIC_MODULES: &[LegacyModuleStatus] = &[
    LegacyModuleStatus {
        module: "fastpath",
        status: "facade-reexport",
        facade_path: Some("ue::fastpath"),
        notes: "Workspace facade re-exports fastpath when the SDK fastpath extension is included; \
                the old single-file crate was removed in P6, so migrate rureal_engine::fastpath to \
                ue::fastpath.",
    },
    LegacyModuleStatus {
        module: "hit_result",
        status: "type-reexport",
        facade_path: None,
        notes: "Handwritten FHitResult/FLatentActionInfo/ETraceTypeQuery are owned by the SDK \
                Engine hit_result extension and re-exported at ue::engine::{FHitResult, \
                FLatentActionInfo, ETraceTypeQuery}; ETraceTypeQuery provides from_raw/raw and \
                open round-trip conversion. UPhysicalMaterial is a module-local alias, not a UE \
                type definition. Old qualified paths are not rewritten automatically.",
    },
    LegacyModuleStatus {
        module: "input",
        status: "type-reexport",
        facade_path: None,
        notes: "Handwritten EInputActionValueType/FInputActionValue are owned by the SDK \
                EnhancedInput input extension and re-exported at ue::enhanced_input::{ \
                EInputActionValueType, FInputActionValue }. EInputActionValueType explicitly \
                rejects unknown values via from_i32/try_from_raw and provides raw() plus \
                ScriptEnum/RurealValue/frame traits; there is no unchecked from_raw. Old \
                qualified paths are not rewritten automatically.",
    },
    LegacyModuleStatus {
        module: "math",
        status: "facade-extension",
        facade_path: None,
        notes: "Inherent math methods live on generated types via the SDK math extension; no \
                separate public module path is required.",
    },
    LegacyModuleStatus {
        module: "plane",
        status: "facade-extension",
        facade_path: None,
        notes: "FPlane methods/StructSync/RurealValue via the SDK plane extension automatically \
                included by the default workspace when CoreUObject exists; no separate public \
                module path is required.",
    },
    LegacyModuleStatus {
        module: "transform",
        status: "type-reexport",
        facade_path: None,
        notes: "Handwritten FTransform mirror and StructSync/RurealValue/ScriptStructInfo are \
                owned by the SDK CoreUObject transform extension and re-exported at \
                ue::core_uobject::FTransform. Old qualified paths are not rewritten \
                automatically.",
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationProposal {
    pub path: PathBuf,
    pub display_path: String,
    pub original: String,
    pub migrated: String,
    pub diff: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationIssue {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub message: String,
    pub manual: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MigrationReport {
    pub crates: Vec<CheckedCrate>,
    pub proposals: Vec<MigrationProposal>,
    pub issues: Vec<MigrationIssue>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedCrate {
    pub manifest: PathBuf,
    pub kind: &'static str,
}

impl MigrationReport {
    pub fn has_pending(&self) -> bool {
        !self.proposals.is_empty() || !self.issues.is_empty()
    }
}

pub fn migrate(arguments: Vec<String>) -> Result<(), String> {
    let mut project_root: Option<PathBuf> = None;
    let mut manifests = Vec::new();
    let mut show_diff = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--project" => {
                project_root =
                    Some(PathBuf::from(take_value(&arguments, &mut index, "--project")?));
            }
            "--manifest" => {
                manifests.push(PathBuf::from(take_value(&arguments, &mut index, "--manifest")?));
            }
            "--diff" => show_diff = true,
            other => return Err(format!("unknown migrate argument '{other}'")),
        }
        index += 1;
    }
    let report = check_migration(project_root.as_deref(), &manifests)?;
    println!(
        "migration check: {} crate(s), {} file proposal(s), {} issue(s)",
        report.crates.len(),
        report.proposals.len(),
        report.issues.len()
    );
    for note in &report.notes {
        println!("note: {note}");
    }
    for issue in &report.issues {
        let location = match issue.line {
            Some(line) => format!("{}:{line}", issue.path.display()),
            None => issue.path.display().to_string(),
        };
        let kind = if issue.manual {
            "manual"
        } else {
            "auto"
        };
        println!("issue [{kind}] {location}: {}", issue.message);
    }
    if show_diff {
        for proposal in &report.proposals {
            print!("{}", proposal.diff);
        }
    } else if !report.proposals.is_empty() {
        for proposal in &report.proposals {
            println!("proposed change: {}", proposal.display_path);
        }
        println!("re-run with --diff to review the proposed changes; no files were modified");
    }
    if report.has_pending() {
        return Err(format!(
            "migration required: {} proposal(s), {} issue(s); no files were modified",
            report.proposals.len(),
            report.issues.len()
        ));
    }
    Ok(())
}

fn take_value<'a>(
    arguments: &'a [String],
    index: &mut usize,
    flag: &str,
) -> Result<&'a str, String> {
    let value = arguments
        .get(*index + 1)
        .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
        .ok_or_else(|| format!("{flag} requires a value"))?;
    *index += 1;
    Ok(value.as_str())
}

/// 读取并检查项目脚本/插件脚本或显式清单；不写入任何文件。
pub fn check_migration(
    project_root: Option<&Path>,
    explicit_manifests: &[PathBuf],
) -> Result<MigrationReport, String> {
    let project_root = resolve_project_root(project_root, explicit_manifests)?;
    let mut crates: Vec<CheckedCrate> = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(root) = &project_root {
        for spec in discover_project_modules(root)? {
            let manifest = std::path::absolute(&spec.manifest)
                .map_err(|error| format!("cannot resolve {}: {error}", spec.manifest.display()))?;
            if seen.insert(manifest.clone()) {
                crates.push(CheckedCrate {
                    manifest,
                    kind: "project-script",
                });
            }
        }
        let plugins = root.join("Plugins");
        if plugins.is_dir() {
            let mut plugin_entries: Vec<_> = fs::read_dir(&plugins)
                .map_err(|error| format!("cannot read {}: {error}", plugins.display()))?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            plugin_entries.sort();
            for plugin in plugin_entries {
                if plugin
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case("Rureal"))
                {
                    continue;
                }
                let rust_root = plugin.join("Rust");
                if !rust_root.is_dir() {
                    continue;
                }
                let mut scripts: Vec<_> = fs::read_dir(&rust_root)
                    .map_err(|error| format!("cannot read {}: {error}", rust_root.display()))?
                    .flatten()
                    .map(|entry| entry.path().join("Cargo.toml"))
                    .filter(|manifest| manifest.is_file())
                    .collect();
                scripts.sort();
                for manifest in scripts {
                    if seen.insert(manifest.clone()) {
                        crates.push(CheckedCrate {
                            manifest,
                            kind: "project-plugin-script",
                        });
                    }
                }
            }
        }
    }
    for manifest in explicit_manifests {
        let manifest = std::path::absolute(manifest)
            .map_err(|error| format!("cannot resolve {}: {error}", manifest.display()))?;
        if seen.insert(manifest.clone()) {
            let kind = classify_crate(&manifest, project_root.as_deref());
            crates.push(CheckedCrate {
                manifest,
                kind,
            });
        }
    }
    crates.sort_by(|left, right| left.manifest.cmp(&right.manifest));

    let mut report = MigrationReport {
        crates,
        ..MigrationReport::default()
    };
    let workspace_index = project_root
        .as_ref()
        .map(|root| root.join("Intermediate/Rureal/Bindings/RurealBindings.json"))
        .filter(|path| path.is_file());
    let type_info = match &workspace_index {
        Some(path) => Some(read_type_modules(path, &mut report.notes)?),
        None => None,
    };
    if workspace_index.is_none() {
        report.notes.push(
            "workspace index Intermediate/Rureal/Bindings/RurealBindings.json is not available; \
             canonical ue::<module>::Type paths cannot be resolved, so unresolved type imports stay \
             unchanged and are reported as manual migration issues"
                .to_string(),
        );
    }
    let checked_list = report.crates.clone();
    for checked in &checked_list {
        check_crate(checked, project_root.as_deref(), type_info.as_ref(), &mut report)?;
    }
    Ok(report)
}

fn resolve_project_root(
    explicit: Option<&Path>,
    manifests: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    if let Some(root) = explicit {
        let root = std::path::absolute(root)
            .map_err(|error| format!("cannot resolve project root {}: {error}", root.display()))?;
        return Ok(Some(root));
    }
    if let Some(manifest) = manifests.first() {
        let manifest = std::path::absolute(manifest)
            .map_err(|error| format!("cannot resolve {}: {error}", manifest.display()))?;
        if let Some(root) = find_ancestor_project(&manifest) {
            return Ok(Some(root));
        }
    }
    Ok(find_project_root())
}

fn find_ancestor_project(start: &Path) -> Option<PathBuf> {
    let mut directory = start.parent()?.to_path_buf();
    loop {
        if fs::read_dir(&directory)
            .ok()?
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "uproject"))
        {
            return Some(directory);
        }
        if !directory.pop() {
            return None;
        }
    }
}

fn classify_crate(manifest: &Path, project_root: Option<&Path>) -> &'static str {
    let Some(root) = project_root else {
        return "explicit";
    };
    let manifest = std::path::absolute(manifest).unwrap_or_else(|_| manifest.to_path_buf());
    let relative = manifest.strip_prefix(root).ok().unwrap_or(&manifest);
    let components: Vec<_> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(value) => Some(value.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    match components.as_slice() {
        [first, ..] if first == "Rust" => "project-script",
        [first, second, ..] if first == "Plugins" && second != "Rureal" => "project-plugin-script",
        _ => "explicit",
    }
}

#[derive(Clone, Debug, Default)]
struct TypeMigrationInfo {
    modules: BTreeMap<String, String>,
    conflicts: BTreeSet<String>,
}

fn read_type_modules(
    index_path: &Path,
    notes: &mut Vec<String>,
) -> Result<TypeMigrationInfo, String> {
    let text = fs::read_to_string(index_path)
        .map_err(|error| format!("cannot read {}: {error}", index_path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("{}: invalid JSON: {error}", index_path.display()))?;
    let module_idents: BTreeMap<String, String> = value
        .get("modules")
        .and_then(serde_json::Value::as_array)
        .map(|modules| {
            modules
                .iter()
                .filter_map(|module| {
                    let name = module.get("name")?.as_str()?.to_string();
                    let ident = module.get("rustModule")?.as_str()?.to_string();
                    Some((name, ident))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let types =
        value.get("types").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let mut candidates: Vec<(String, String)> = Vec::new();
    for item in &types {
        let Some(rust_name) = item.get("rustName").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(module) = item.get("module").and_then(serde_json::Value::as_str) else {
            continue;
        };
        *counts.entry(rust_name.to_string()).or_default() += 1;
        if let Some(ident) = module_idents.get(module) {
            candidates.push((rust_name.to_string(), ident.clone()));
        }
    }
    let mut mapping = BTreeMap::new();
    for (name, ident) in candidates {
        if counts.get(&name).copied().unwrap_or(0) == 1 {
            mapping.insert(name, ident);
        }
    }
    let mut conflicts = BTreeSet::new();
    if let Some(entries) =
        value.pointer("/rootAliases/conflicts").and_then(serde_json::Value::as_array)
    {
        for conflict in entries {
            if let Some(name) = conflict.get("name").and_then(serde_json::Value::as_str)
                && !name.trim().is_empty()
            {
                mapping.remove(name);
                conflicts.insert(name.to_string());
                notes.push(format!(
                    "type name conflict recorded in the bindings index for '{name}'"
                ));
            }
        }
    }
    Ok(TypeMigrationInfo {
        modules: mapping,
        conflicts,
    })
}

fn check_crate(
    checked: &CheckedCrate,
    project_root: Option<&Path>,
    type_info: Option<&TypeMigrationInfo>,
    report: &mut MigrationReport,
) -> Result<(), String> {
    let crate_dir = checked.manifest.parent().unwrap_or(Path::new("."));
    let manifest_text = fs::read_to_string(&checked.manifest)
        .map_err(|error| format!("cannot read {}: {error}", checked.manifest.display()))?;
    if let Some((migrated, changed)) =
        migrate_manifest(&manifest_text, crate_dir, project_root, report)?
        && changed
    {
        let diff = unified_diff(&checked.manifest, &manifest_text, &migrated);
        report.proposals.push(MigrationProposal {
            path: checked.manifest.clone(),
            display_path: display_path(&checked.manifest, project_root),
            original: manifest_text.clone(),
            migrated,
            diff,
        });
    }

    let mut files = Vec::new();
    collect_rust_files(crate_dir, &mut files)?;
    files.sort();
    for file in files {
        let original = fs::read_to_string(&file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        let mut issues = Vec::new();
        let migrated = migrate_source(&original, type_info, &mut issues);
        for (line, message, manual) in issues {
            report.issues.push(MigrationIssue {
                path: file.clone(),
                line: Some(line),
                message,
                manual,
            });
        }
        if migrated != original {
            let diff = unified_diff(&file, &original, &migrated);
            report.proposals.push(MigrationProposal {
                path: file.clone(),
                display_path: display_path(&file, project_root),
                original,
                migrated,
                diff,
            });
        }
    }
    Ok(())
}

fn display_path(path: &Path, project_root: Option<&Path>) -> String {
    project_root
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn migrate_manifest(
    text: &str,
    crate_dir: &Path,
    project_root: Option<&Path>,
    report: &mut MigrationReport,
) -> Result<Option<(String, bool)>, String> {
    let mut section = String::new();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut has_ue = false;
    let mut old_indices = Vec::new();
    let manifest_path = crate_dir.join("Cargo.toml");
    for (index, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.trim_matches(['[', ']']).trim().to_string();
            let lowered = section.to_ascii_lowercase();
            if lowered == "dependencies.rureal-engine"
                || lowered == "dependencies.rureal_engine"
                || lowered == "workspace.dependencies.rureal-engine"
                || lowered == "workspace.dependencies.rureal_engine"
            {
                report.issues.push(MigrationIssue {
                    path: manifest_path.clone(),
                    line: Some(index + 1),
                    message: format!(
                        "legacy rureal-engine dependency table [{section}] requires manual \
                         migration to the bindings workspace package rureal-bindings"
                    ),
                    manual: true,
                });
            }
            continue;
        }
        let dependency_section = section.eq_ignore_ascii_case("dependencies")
            || section.eq_ignore_ascii_case("workspace.dependencies")
            || (section.starts_with("target.") && section.ends_with(".dependencies"));
        if !dependency_section {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let key = lhs.trim().trim_matches(['"', '\'']);
        if section.eq_ignore_ascii_case("dependencies") {
            if key == "ue" {
                has_ue = true;
            }
            if key == "rureal-engine" || key == "rureal_engine" {
                old_indices.push(index);
                continue;
            }
        }
        if key.eq_ignore_ascii_case("rureal-engine") || key.eq_ignore_ascii_case("rureal_engine") {
            report.issues.push(MigrationIssue {
                path: manifest_path.clone(),
                line: Some(index + 1),
                message: format!(
                    "legacy rureal-engine dependency in [{section}] requires manual migration \
                     to the bindings workspace package rureal-bindings"
                ),
                manual: true,
            });
            continue;
        }
        let compact: String = rhs.chars().filter(|character| !character.is_whitespace()).collect();
        if compact.contains("package=\"rureal-engine\"")
            || compact.contains("package='rureal-engine'")
            || compact.contains("package=\"rureal_engine\"")
            || compact.contains("package='rureal_engine'")
        {
            report.issues.push(MigrationIssue {
                path: manifest_path.clone(),
                line: Some(index + 1),
                message: format!(
                    "aliased rureal-engine dependency '{key}' requires manual migration to the \
                     bindings workspace package rureal-bindings"
                ),
                manual: true,
            });
        }
    }
    if old_indices.is_empty() {
        return Ok(None);
    }
    let bindings = match project_root {
        Some(root) => {
            let relative =
                relative_path(crate_dir, &root.join("Intermediate/Rureal/Bindings/bindings"))?;
            format!("ue = {{ package = \"rureal-bindings\", path = {relative:?} }}")
        }
        None => {
            report.issues.push(MigrationIssue {
                path: crate_dir.join("Cargo.toml"),
                line: None,
                message: "cannot compute the bindings workspace path without a project root; \
                          pass --project or an explicit --manifest inside a project"
                    .to_string(),
                manual: true,
            });
            return Ok(None);
        }
    };
    let mut insert_at = old_indices[0];
    for index in old_indices.into_iter().rev() {
        lines.remove(index);
    }
    if !has_ue {
        if insert_at > lines.len() {
            insert_at = lines.len();
        }
        lines.insert(insert_at, bindings);
    }
    report.notes.push(format!(
        "{}: old rureal-engine dependency requires an explicit Cargo manifest migration \
         to the generated workspace package rureal-bindings; pub use aliases cannot fix Cargo paths",
        crate_dir.join("Cargo.toml").display()
    ));
    let mut output = lines.join("\n");
    if text.ends_with('\n') {
        output.push('\n');
    }
    Ok(Some((output, true)))
}

fn collect_rust_files(directory: &Path, output: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if matches!(name.as_ref(), "target" | ".git" | "obj" | "bin") {
                continue;
            }
            collect_rust_files(&path, output)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            output.push(path);
        }
    }
    Ok(())
}

fn migrate_source(
    source: &str,
    type_info: Option<&TypeMigrationInfo>,
    issues: &mut Vec<(usize, String, bool)>,
) -> String {
    let mut output = String::with_capacity(source.len());
    let mut changed = false;
    for (index, raw_line) in source.split_inclusive('\n').enumerate() {
        let line_number = index + 1;
        let newline = if raw_line.ends_with("\r\n") {
            "\r\n"
        } else if raw_line.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let line = raw_line.strip_suffix(newline).unwrap_or(raw_line);
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") && !trimmed.starts_with("///") {
            output.push_str(raw_line);
            continue;
        }
        let mut line_out = line.to_string();
        if line_out.contains("#[entry]") {
            line_out = line_out.replace("#[entry]", "#[entry(bindings = ue)]");
        }
        if line_out.contains("rureal_engine::rureal_generated_abi_fingerprint") {
            issues.push((
                line_number,
                "legacy rureal_engine::rureal_generated_abi_fingerprint reference must be \
                 removed; `#[entry(bindings = ue)]` exports the fingerprint once per cdylib"
                    .to_string(),
                true,
            ));
        }
        // Legacy public modules with explicit pending/manual status.
        for legacy in OLD_PUBLIC_MODULES {
            if legacy.status != "facade-reexport"
                && line_out.contains(&format!("rureal_engine::{}", legacy.module))
            {
                issues.push((
                    line_number,
                    format!(
                        "rureal_engine::{} -> {}: {}",
                        legacy.module,
                        legacy.facade_path.unwrap_or("manual migration required"),
                        legacy.notes
                    ),
                    true,
                ));
            }
        }
        line_out = line_out.replace("rureal_engine::assert_layouts", "ue::assert_layouts");
        line_out = line_out.replace("rureal_engine::warm_up", "ue::warm_up");
        line_out = line_out.replace("rureal_engine::fastpath", "ue::fastpath");
        for constant in VERSION_CONSTANT_REEXPORTS {
            line_out =
                line_out.replace(&format!("rureal_engine::{constant}"), &format!("ue::{constant}"));
        }
        if line_out.contains("use rureal_engine::{") {
            if let Some(rewritten) =
                rewrite_grouped_import(&line_out, type_info, line_number, issues)
            {
                line_out = rewritten;
            } else if !line_out.contains("};") {
                issues.push((
                    line_number,
                    "multi-line `use rureal_engine::{ ... }` import requires manual migration \
                     to explicit `use ue::<module>::<Type>` imports"
                        .to_string(),
                    true,
                ));
            } else {
                line_out = rewrite_rureal_engine_paths(&line_out, type_info, line_number, issues);
            }
        } else if line_out.contains("use rureal_engine::") || line_out.contains("rureal_engine::") {
            line_out = rewrite_rureal_engine_paths(&line_out, type_info, line_number, issues);
        }
        if line_out != line {
            changed = true;
        }
        output.push_str(&line_out);
        output.push_str(newline);
    }
    if changed {
        output
    } else {
        source.to_string()
    }
}

fn rewrite_grouped_import(
    line: &str,
    type_info: Option<&TypeMigrationInfo>,
    line_number: usize,
    issues: &mut Vec<(usize, String, bool)>,
) -> Option<String> {
    let start = line.find("use rureal_engine::{")?;
    let rest = &line[start + "use rureal_engine::{".len()..];
    let end = rest.find("};")?;
    let items_text = &rest[..end];
    let suffix = &rest[end + 2..];
    let prefix = &line[..start];
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut unresolved = Vec::new();
    for raw in items_text.split(',') {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        let blocked_head = item.split("::").next().unwrap_or(item);
        if let Some(message) = blocked_import_message(blocked_head) {
            issues.push((line_number, message, true));
            unresolved.push(item.to_string());
            continue;
        }
        if !item.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '#'
        }) {
            unresolved.push(item.to_string());
            continue;
        }
        if let Some(module) = mapped_module(item, type_info) {
            grouped.entry(module).or_default().push(item.to_string());
        } else if conflicting_type(item, type_info) {
            issues.push((
                line_number,
                format!(
                    "type '{item}' has a workspace type name conflict; import it by ue::<module>::{item} explicitly"
                ),
                true,
            ));
            unresolved.push(item.to_string());
        } else {
            issues.push((
                line_number,
                format!(
                    "type '{item}' has no module mapping in the bindings workspace index; import it by ue::<module>::{item} explicitly"
                ),
                true,
            ));
            unresolved.push(item.to_string());
        }
    }
    if !unresolved.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for (module, items) in grouped {
        let items = items.join(", ");
        if items.contains(',') {
            lines.push(format!("{prefix}use ue::{module}::{{{items}}};{suffix}"));
        } else {
            lines.push(format!("{prefix}use ue::{module}::{items};{suffix}"));
        }
    }
    Some(lines.join("\n"))
}

fn rewrite_rureal_engine_paths(
    line: &str,
    type_info: Option<&TypeMigrationInfo>,
    line_number: usize,
    issues: &mut Vec<(usize, String, bool)>,
) -> String {
    let mut output = String::with_capacity(line.len());
    let mut rest = line;
    const PREFIX: &str = "rureal_engine::";
    while let Some(position) = rest.find(PREFIX) {
        output.push_str(&rest[..position]);
        let after = &rest[position + PREFIX.len()..];
        let ident_len = after
            .char_indices()
            .take_while(|(_, character)| character.is_ascii_alphanumeric() || *character == '_')
            .map(|(index, character)| index + character.len_utf8())
            .last()
            .unwrap_or(0);
        if ident_len == 0 {
            output.push_str(PREFIX);
            rest = after;
            continue;
        }
        let ident = &after[..ident_len];
        if blocked_import(ident) {
            output.push_str(PREFIX);
            output.push_str(ident);
            rest = &after[ident_len..];
            continue;
        }
        if let Some(module) = mapped_module(ident, type_info) {
            output.push_str("ue::");
            output.push_str(&module);
            output.push_str("::");
            output.push_str(ident);
        } else if conflicting_type(ident, type_info) {
            issues.push((
                line_number,
                format!(
                    "type '{ident}' has a workspace type name conflict; import it by ue::<module>::{ident} explicitly"
                ),
                true,
            ));
            output.push_str(PREFIX);
            output.push_str(ident);
        } else {
            issues.push((
                line_number,
                format!(
                    "type '{ident}' has no module mapping in the bindings workspace index; import it by ue::<module>::{ident} explicitly"
                ),
                true,
            ));
            output.push_str(PREFIX);
            output.push_str(ident);
        }
        rest = &after[ident_len..];
    }
    output.push_str(rest);
    output
}

fn blocked_import(ident: &str) -> bool {
    if ident == "rureal_generated_abi_fingerprint" {
        return true;
    }
    OLD_PUBLIC_MODULES
        .iter()
        .any(|legacy| legacy.status != "facade-reexport" && legacy.module == ident)
}

fn blocked_import_message(ident: &str) -> Option<String> {
    if ident == "rureal_generated_abi_fingerprint" {
        return Some(
            "legacy rureal_engine::rureal_generated_abi_fingerprint reference must be removed; \
             `#[entry(bindings = ue)]` exports the fingerprint once per cdylib"
                .to_string(),
        );
    }
    OLD_PUBLIC_MODULES
        .iter()
        .find(|legacy| legacy.status != "facade-reexport" && legacy.module == ident)
        .map(|legacy| {
            format!(
                "rureal_engine::{} -> {}: {}",
                legacy.module,
                legacy.facade_path.unwrap_or("manual migration required"),
                legacy.notes
            )
        })
}

fn mapped_module(ident: &str, type_info: Option<&TypeMigrationInfo>) -> Option<String> {
    if ident == "SystemLibrary" {
        return Some("engine".to_string());
    }
    type_info.and_then(|info| info.modules.get(ident).cloned())
}

fn conflicting_type(ident: &str, type_info: Option<&TypeMigrationInfo>) -> bool {
    type_info.is_some_and(|info| info.conflicts.contains(ident))
}

fn relative_path(from_dir: &Path, to: &Path) -> Result<String, String> {
    let from = std::path::absolute(from_dir)
        .map_err(|error| format!("cannot resolve {}: {error}", from_dir.display()))?;
    let to = std::path::absolute(to)
        .map_err(|error| format!("cannot resolve {}: {error}", to.display()))?;
    let from_components: Vec<Component<'_>> = from.components().collect();
    let to_components: Vec<Component<'_>> = to.components().collect();
    let same = |left: &Component<'_>, right: &Component<'_>| match (left, right) {
        (Component::Prefix(a), Component::Prefix(b)) => {
            format!("{a:?}").eq_ignore_ascii_case(&format!("{b:?}"))
        }
        (Component::RootDir, Component::RootDir)
        | (Component::CurDir, Component::CurDir)
        | (Component::ParentDir, Component::ParentDir) => true,
        (Component::Normal(a), Component::Normal(b)) => {
            if cfg!(windows) {
                a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
            } else {
                a == b
            }
        }
        _ => false,
    };
    let mut common = 0usize;
    while common < from_components.len()
        && common < to_components.len()
        && same(&from_components[common], &to_components[common])
    {
        common += 1;
    }
    if common == 0 {
        return Err(format!(
            "cannot compute a relative path from {} to {}",
            from.display(),
            to.display()
        ));
    }
    let mut parts = Vec::new();
    for _ in common..from_components.len() {
        parts.push("..".to_string());
    }
    for component in &to_components[common..] {
        parts.push(component.as_os_str().to_string_lossy().to_string());
    }
    Ok(parts.join("/"))
}

fn unified_diff(path: &Path, original: &str, migrated: &str) -> String {
    let old_lines: Vec<&str> = original.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = migrated.split_inclusive('\n').collect();
    let old_count = old_lines.len();
    let new_count = new_lines.len();
    let mut lcs = vec![vec![0usize; new_count + 1]; old_count + 1];
    for i in (0..old_count).rev() {
        for j in (0..new_count).rev() {
            lcs[i][j] = if old_lines[i] == new_lines[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut ops: Vec<(char, &str)> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < old_count && j < new_count {
        if old_lines[i] == new_lines[j] {
            ops.push((' ', old_lines[i]));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            ops.push(('-', old_lines[i]));
            i += 1;
        } else {
            ops.push(('+', new_lines[j]));
            j += 1;
        }
    }
    while i < old_count {
        ops.push(('-', old_lines[i]));
        i += 1;
    }
    while j < new_count {
        ops.push(('+', new_lines[j]));
        j += 1;
    }
    if !ops.iter().any(|(kind, _)| *kind != ' ') {
        return String::new();
    }
    let display = path.to_string_lossy().replace('\\', "/");
    let mut out = String::new();
    out.push_str(&format!("--- a/{display}\n+++ b/{display}\n"));
    let context = 3usize;
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(index, (kind, _))| (*kind != ' ').then_some(index))
        .collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in changed {
        let start = index.saturating_sub(context);
        let end = (index + context + 1).min(ops.len());
        if let Some(last) = ranges.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            ranges.push((start, end));
        }
    }
    let mut old_before = vec![0usize; ops.len() + 1];
    let mut new_before = vec![0usize; ops.len() + 1];
    for (index, (kind, _)) in ops.iter().enumerate() {
        old_before[index + 1] = old_before[index] + usize::from(*kind != '+');
        new_before[index + 1] = new_before[index] + usize::from(*kind != '-');
    }
    for (start, end) in ranges {
        let old_len = old_before[end] - old_before[start];
        let new_len = new_before[end] - new_before[start];
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            old_before[start] + 1,
            old_len,
            new_before[start] + 1,
            new_len
        ));
        for (kind, line) in &ops[start..end] {
            out.push(*kind);
            out.push_str(line.trim_end_matches(['\r', '\n']));
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_public_modules_inventory_covers_retained_handwritten_sources() {
        for module in ["fastpath", "hit_result", "input", "math", "plane", "transform"] {
            assert!(
                OLD_PUBLIC_MODULES.iter().any(|entry| entry.module == module),
                "missing inventory status for old public module '{module}'"
            );
        }
        assert!(OLD_PUBLIC_MODULES.iter().any(|entry| {
            entry.module == "fastpath" && entry.facade_path == Some("ue::fastpath")
        }));
        for (module, needle) in [
            ("hit_result", "ue::engine::"),
            ("input", "ue::enhanced_input::"),
            ("transform", "ue::core_uobject::FTransform"),
        ] {
            let entry = OLD_PUBLIC_MODULES
                .iter()
                .find(|entry| entry.module == module)
                .expect("migrated extension entry");
            assert_eq!(entry.status, "type-reexport");
            assert!(entry.notes.contains(needle), "{}: {}", entry.module, entry.notes);
        }
    }
}
