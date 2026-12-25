//! 目标级工作区生成入口：模块依赖/包规划、手写扩展接入、Cargo 清单、
//! 模块索引、`ue` 门面与 C++ 胶水。
//!
//! 这是默认构建链唯一受支持的绑定生成入口，由 `xtask generate`、UBT 导出器
//! 与 PostBuild 使用；不再提供单文件 `generated.rs` 生成路径。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};

use rureal_ir::{ModuleType, bytes_fingerprint};
use serde_json::{Value, json};

use crate::analysis::analyze_corpus;
use crate::corpus::validate_corpus;
use crate::format::format_source;
use crate::model::{ShardAbiFingerprint, TypedThunkAdapter};
use crate::output::write_if_changed;
use crate::planning::{ModuleDependency, WorkspacePlan, plan_workspace};
use crate::providers::register_workspace_providers;
use crate::render::{
    ExtensionRender, RootAliasPlan, prepare_workspace_split, render_workspace_sources,
};

const BINDINGS_INDEX_FILE: &str = "RurealBindings.json";

/// 手写扩展声明的附加提供者槽位（如 `inherent:new`、`trait:StructSync`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceProvidedSlot {
    pub type_path: String,
    pub slot: String,
}

/// 隔离工作区的手写扩展声明。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceExtension {
    /// 所属 UE 模块（必须存在于本次 UHT 模块清单）。
    pub module: String,
    /// 在模块入口中声明的 Rust 模块名。
    pub name: String,
    /// 相对模块入口文件目录的 `#[path]` 路径。
    pub path: String,
    /// 该扩展提供类型定义的完整 UE 路径。
    pub owns_type_paths: Vec<String>,
    /// 该扩展实现的函数引用到的完整 UE 类型路径（用于登记包依赖）。
    pub dependency_type_paths: Vec<String>,
    /// 该扩展提供的方法/trait/能力槽位。
    pub provided_slots: Vec<WorkspaceProvidedSlot>,
    /// 在 `ue` 门面根重导出该手写扩展模块（过渡期兼容，如 `ue::fastpath`）。
    pub facade_reexport: bool,
    /// 仅在 `cfg(test)` 下声明该模块，不进入生产编译路径。
    pub test_only: bool,
    /// 将模块声明放在所属包的 crate 根（`lib.rs`），用于跨模块共享的测试支撑模块。
    pub crate_root: bool,
}

impl WorkspaceExtension {
    pub fn new(
        module: impl Into<String>,
        name: impl Into<String>,
        path: impl Into<String>,
    ) -> Self {
        Self {
            module: module.into(),
            name: name.into(),
            path: path.into(),
            owns_type_paths: Vec::new(),
            dependency_type_paths: Vec::new(),
            provided_slots: Vec::new(),
            facade_reexport: false,
            test_only: false,
            crate_root: false,
        }
    }

    /// 在门面根按原模块名重导出该扩展（例如 `ue::fastpath`）。
    pub fn facade_export(mut self) -> Self {
        self.facade_reexport = true;
        self
    }

    /// 仅在 `cfg(test)` 下声明该手写模块，使其不进入生产编译路径。
    pub fn test_only(mut self) -> Self {
        self.test_only = true;
        self
    }

    /// 将手写模块声明放到所属包的 crate 根（`lib.rs`），供同 crate 各模块共享。
    pub fn crate_root(mut self) -> Self {
        self.crate_root = true;
        self
    }

    pub fn owns(mut self, type_path: impl Into<String>) -> Self {
        self.owns_type_paths.push(type_path.into());
        self
    }

    pub fn depends_on(mut self, type_path: impl Into<String>) -> Self {
        self.dependency_type_paths.push(type_path.into());
        self
    }

    pub fn provides(mut self, type_path: impl Into<String>, slot: impl Into<String>) -> Self {
        self.provided_slots.push(WorkspaceProvidedSlot {
            type_path: type_path.into(),
            slot: slot.into(),
        });
        self
    }
}

/// 一个生成包的摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspacePackageSummary {
    pub name: String,
    pub crate_ident: String,
    pub directory: String,
    pub kind: &'static str,
    pub modules: Vec<String>,
    pub dependencies: Vec<String>,
}

/// 一个 UHT 模块在工作区中的归属摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceModuleSummary {
    pub name: String,
    pub module_type: String,
    pub is_part_of_engine: bool,
    pub empty: bool,
    pub packages: Vec<String>,
    pub package: Option<String>,
    pub rust_module: Option<String>,
    pub has_bindings: bool,
}

/// 一个生成类型的文件与归属摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceTypeFile {
    pub type_path: String,
    pub rust_name: String,
    pub kind: String,
    pub module: String,
    pub package: Option<String>,
    pub file: Option<String>,
    pub owner: String,
}

/// 隔离工作区生成报告。
#[derive(Clone, Debug)]
pub struct WorkspaceGenerateReport {
    pub inputs: Vec<String>,
    pub abi_fingerprint: String,
    pub shard_fingerprints: Vec<ShardAbiFingerprint>,
    pub classes: usize,
    pub structs: usize,
    pub enums: usize,
    pub functions: usize,
    pub typed_thunk_adapters: Vec<TypedThunkAdapter>,
    pub rpc_exclusions: Vec<String>,
    pub packages: Vec<WorkspacePackageSummary>,
    pub modules: Vec<WorkspaceModuleSummary>,
    pub types: Vec<WorkspaceTypeFile>,
    pub engine_merged_cycles: Vec<String>,
    pub files: Vec<String>,
    pub generated_cpp_glue: Vec<String>,
    pub changed: bool,
}

/// 从已验证反射语料生成隔离的目标级 Cargo 工作区。
pub fn generate_workspace(
    reflection_dir: &Path,
    output_dir: &Path,
    extensions: &[WorkspaceExtension],
) -> Result<WorkspaceGenerateReport, String> {
    let corpus = validate_corpus(reflection_dir)?;
    if corpus.shards.is_empty() {
        return Err(format!(
            "no *.rureal.json shards listed by {}; run a UBT build first",
            reflection_dir.join(crate::corpus::SCHEMA_IDENTITY_FILE).display()
        ));
    }

    let analysis = analyze_corpus(&corpus)?;
    let module_names: BTreeSet<String> =
        analysis.modules.iter().map(|module| module.name.clone()).collect();

    let mut owned_owners: BTreeMap<String, String> = BTreeMap::new();
    let mut extension_dependencies = Vec::new();
    let mut extra_slots = Vec::new();
    let mut extra_modules = BTreeSet::new();
    let mut extension_keys = BTreeSet::new();
    let mut extension_names = BTreeSet::new();
    for extension in extensions {
        validate_extension(extension, &module_names)?;
        let name_key = extension.name.to_ascii_lowercase();
        if !extension_keys.insert((extension.module.clone(), name_key.clone())) {
            return Err(format!(
                "[duplicate_handwritten_extension] module '{}' already declares extension '{}'",
                extension.module, extension.name
            ));
        }
        if !extension_names.insert((extension.module.clone(), name_key)) {
            return Err(format!(
                "[duplicate_handwritten_extension] duplicate extension name '{}' in module '{}'",
                extension.module, extension.name
            ));
        }
        if extension.crate_root && !extension.owns_type_paths.is_empty() {
            return Err(format!(
                "[invalid_handwritten_extension] crate-root extension '{}' must not own types; \
                 only the owning UE module extension can provide a handwritten type definition",
                extension.name
            ));
        }
        extra_modules.insert(extension.module.clone());
        let origin = format!("handwritten:{}:{}", extension.module, extension.name);
        for type_path in &extension.owns_type_paths {
            let entry = analysis.registry.get(type_path).ok_or_else(|| {
                format!(
                    "[handwritten_extension_unknown_type] extension '{}' owns '{type_path}', which \
                     is not a generated declaration in this snapshot",
                    extension.name
                )
            })?;
            if !entry.module.eq_ignore_ascii_case(&extension.module) {
                return Err(format!(
                    "[handwritten_owner_module_mismatch] extension in module '{}' owns '{}' \
                     declared by module '{}'",
                    extension.module, entry.path, entry.module
                ));
            }
            if let Some(existing) =
                owned_owners.insert(entry.path.to_ascii_lowercase(), origin.clone())
            {
                return Err(format!(
                    "[duplicate_provider] type '{}' slot 'type-definition' already provided by \
                     '{existing}', duplicate declared by '{origin}'",
                    entry.path
                ));
            }
        }
        for type_path in &extension.dependency_type_paths {
            let entry = analysis.registry.get(type_path).ok_or_else(|| {
                format!(
                    "[handwritten_extension_unknown_type] extension '{}' declares dependency on \
                     '{type_path}', which is not a generated declaration in this snapshot",
                    extension.name
                )
            })?;
            if !entry.module.eq_ignore_ascii_case(&extension.module) {
                extension_dependencies.push(ModuleDependency {
                    from_module: extension.module.clone(),
                    to_module: entry.module.clone(),
                    via: format!("handwritten:{}:{}", extension.module, extension.name),
                    target_type: entry.path.clone(),
                });
            }
        }
        for slot in &extension.provided_slots {
            let entry = analysis.registry.get(&slot.type_path).ok_or_else(|| {
                format!(
                    "[handwritten_extension_unknown_type] extension '{}' provides slot '{}' on \
                     '{}', which is not a generated declaration in this snapshot",
                    extension.name, slot.slot, slot.type_path
                )
            })?;
            if slot.slot.trim().is_empty() {
                return Err(format!(
                    "[invalid_handwritten_slot] extension '{}' declares an empty provider slot for '{}'",
                    extension.name, entry.path
                ));
            }
            extra_slots.push((entry.path.clone(), slot.slot.clone(), origin.clone()));
        }
    }
    validate_owned_enum_contracts(extensions, &analysis, &owned_owners)?;
    let providers = register_workspace_providers(&analysis.registry, &owned_owners, &extra_slots)?;
    if providers.type_count() != analysis.registry.len() {
        return Err(format!(
            "provider registry mismatch: {} type(s) registered but {} provider(s)",
            analysis.registry.len(),
            providers.type_count()
        ));
    }

    let prepared = prepare_workspace_split(
        &analysis.classes,
        &analysis.structs,
        &analysis.enums,
        &owned_owners,
        &extra_modules,
    )?;
    for (path_key, origin) in &owned_owners {
        let Some(item) =
            prepared.types.iter().find(|item| item.path.to_ascii_lowercase() == *path_key)
        else {
            return Err(format!(
                "[handwritten_extension_unknown_type] owned type '{path_key}' ({origin}) was not \
                 emitted into the workspace type set"
            ));
        };
        if item.owned_by.as_deref() != Some(origin.as_str()) {
            return Err(format!(
                "[handwritten_owner_mismatch] owned type '{}' was not assigned to '{origin}'",
                item.path
            ));
        }
    }
    let mut extension_renders = Vec::with_capacity(extensions.len());
    for extension in extensions {
        let origin = format!("handwritten:{}:{}", extension.module, extension.name);
        let mut owned_exports: Vec<String> = prepared
            .types
            .iter()
            .filter(|item| {
                item.module == extension.module && item.owned_by.as_deref() == Some(origin.as_str())
            })
            .map(|item| item.rust_name.clone())
            .collect();
        owned_exports.sort();
        owned_exports.dedup();
        extension_renders.push(ExtensionRender {
            module: extension.module.clone(),
            name: extension.name.clone(),
            path: extension.path.clone(),
            owned_exports,
            facade_reexport: extension.facade_reexport,
            test_only: extension.test_only,
            crate_root: extension.crate_root,
        });
    }

    let plan = plan_workspace(&analysis.modules, &prepared, &extension_dependencies)?;
    fs::create_dir_all(output_dir).map_err(|error| {
        format!("cannot create workspace root {}: {error}", output_dir.display())
    })?;
    let sdk_root = sdk_rust_root()?;
    let sdk_relative = relative_path_from(output_dir, &sdk_root)?;

    let (mut files, root_aliases) = render_workspace_sources(
        &prepared,
        &plan,
        &extension_renders,
        &analysis.abi_fingerprint,
        &analysis.target_type,
    )?;
    add_manifests(&mut files, &plan, extensions, output_dir, &sdk_relative)?;

    // Compose the deterministic module/type index and managed-file digest map.
    for (relative, content) in files.iter_mut() {
        if relative.ends_with(".rs") {
            *content = format_source(content);
        }
    }
    let mut file_hashes: BTreeMap<String, String> = BTreeMap::new();
    for (relative, content) in &files {
        file_hashes.insert(relative.clone(), bytes_fingerprint(content.as_bytes()));
    }
    let index = render_bindings_index(
        &corpus.manifest.identity,
        &corpus.manifest.hash,
        &corpus.manifest.exporter_version,
        &analysis,
        &prepared,
        &plan,
        &root_aliases,
        &file_hashes,
    )?;
    let index_content = format!(
        "{}\n",
        serde_json::to_string_pretty(&index)
            .map_err(|error| format!("render bindings index: {error}"))?
    );

    let mut changed = false;
    let old_managed = read_old_managed_files(output_dir)?;
    let new_managed: BTreeSet<String> = files.keys().cloned().collect();
    // Remove stale managed files before writing so a case-only rename cannot
    // make the stale path alias the newly written file on case-insensitive filesystems.
    let mut stale_paths = Vec::new();
    for old in old_managed {
        if !new_managed.contains(&old) {
            let relative = safe_relative_path(&old).ok_or_else(|| {
                format!("[invalid_binding_index_path] old managed path '{old}' is not safe")
            })?;
            let path = output_dir.join(&relative);
            if path.is_file() {
                fs::remove_file(&path)
                    .map_err(|error| format!("cannot remove stale {}: {error}", path.display()))?;
                changed = true;
                stale_paths.push(relative);
            }
        }
    }
    cleanup_empty_parents(output_dir, &stale_paths);
    for (relative, content) in &files {
        let path = output_dir.join(relative);
        changed |= write_if_changed(&path, content)?;
    }
    let index_path = output_dir.join(BINDINGS_INDEX_FILE);
    changed |= write_if_changed(&index_path, &index_content)?;
    let (glue_changed, generated_cpp_glue) = crate::render_cpp::write_outputs(
        reflection_dir,
        &analysis.glue_shards,
        &analysis.abi_fingerprint,
    )?;
    changed |= glue_changed;

    let mut all_files: Vec<String> = files.keys().cloned().collect();
    all_files.push(BINDINGS_INDEX_FILE.to_string());
    all_files.sort();
    all_files.dedup();

    let packages = plan
        .packages
        .iter()
        .map(|package| WorkspacePackageSummary {
            name: package.name.clone(),
            crate_ident: package.crate_ident.clone(),
            directory: package.directory.clone(),
            kind: package.kind,
            modules: package.modules.clone(),
            dependencies: package.dependencies.clone(),
        })
        .collect();
    let modules = plan
        .modules
        .iter()
        .map(|module| WorkspaceModuleSummary {
            name: module.declaration.name.clone(),
            module_type: module_type_name(module.declaration.module_type).to_string(),
            is_part_of_engine: module.declaration.is_part_of_engine,
            empty: module.declaration.empty,
            packages: module.declaration.packages.clone(),
            package: module.package.clone(),
            rust_module: module.rust_module.clone(),
            has_bindings: module.has_bindings,
        })
        .collect();
    let types = prepared
        .types
        .iter()
        .map(|item| {
            let package = plan.module_to_package.get(&item.module).cloned();
            let file = item.body.as_ref().and_then(|_| {
                plan.package(&package.clone().unwrap_or_default())
                    .map(|pkg| format!("{}/src/{}", pkg.directory, item.relative_path))
            });
            WorkspaceTypeFile {
                type_path: item.path.clone(),
                rust_name: item.rust_name.clone(),
                kind: item.kind.to_string(),
                module: item.module.clone(),
                package,
                file,
                owner: item.owned_by.clone().unwrap_or_else(|| "generated".to_string()),
            }
        })
        .collect();

    Ok(WorkspaceGenerateReport {
        inputs: analysis.inputs,
        abi_fingerprint: analysis.abi_fingerprint,
        shard_fingerprints: analysis.shard_fingerprints,
        classes: analysis.classes.len(),
        structs: prepared.stats.structs,
        enums: prepared.stats.enums,
        functions: prepared.stats.functions,
        typed_thunk_adapters: prepared.stats.typed_thunk_adapters,
        rpc_exclusions: prepared.stats.rpc_exclusions,
        packages,
        modules,
        types,
        engine_merged_cycles: plan.engine_merged_cycles,
        files: all_files,
        generated_cpp_glue,
        changed,
    })
}

/// 已拥有枚举的显式转换契约：要么提供与生成调用兼容的 `from_raw`/`raw`，
/// 要么显式声明可失败的 `from_i32`（或 `from_i64`）解析入口；`new`/`index`
/// 访问器可与 `from_raw`/`raw` 组合。缺失时在生成前报错，不悄悄生成
/// 与手写语义不一致的转换。
fn validate_owned_enum_contracts(
    extensions: &[WorkspaceExtension],
    analysis: &crate::analysis::Analysis,
    owned_owners: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut slots_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for extension in extensions {
        for slot in &extension.provided_slots {
            slots_by_type
                .entry(slot.type_path.to_ascii_lowercase())
                .or_default()
                .insert(slot.slot.clone());
        }
    }
    for (path_key, origin) in owned_owners {
        let Some(entry) = analysis.registry.get(path_key) else {
            continue;
        };
        if entry.kind != crate::registry::TypeKind::Enum {
            continue;
        }
        let slots = slots_by_type.get(path_key).cloned().unwrap_or_default();
        let compat = slots.contains("inherent:from_raw") && slots.contains("inherent:raw");
        let fallible = slots.contains("inherent:from_i32") || slots.contains("inherent:from_i64");
        if !compat && !fallible {
            return Err(format!(
                "[handwritten_enum_conversion_missing] {origin} owns enum '{}' but declares \
                 neither compatibility slots (inherent:from_raw + inherent:raw) nor an explicit \
                 fallible conversion (inherent:from_i32/inherent:from_i64)",
                entry.path
            ));
        }
        if !slots.contains("trait:ScriptTypeMeta") {
            return Err(format!(
                "[handwritten_extension_missing_trait] {origin} owns enum '{}' but does not \
                 declare trait:ScriptTypeMeta",
                entry.path
            ));
        }
        if enum_used_in_property(analysis, &entry.path) && !slots.contains("trait:RurealValue") {
            return Err(format!(
                "[handwritten_extension_missing_trait] {origin} owns enum '{}' used by generated \
                 property handles, which require trait:RurealValue",
                entry.path
            ));
        }
    }
    Ok(())
}

fn enum_used_in_property(analysis: &crate::analysis::Analysis, path: &str) -> bool {
    let target = path.to_ascii_lowercase();
    analysis.classes.iter().any(|class| {
        class.properties.iter().any(|property| type_ref_contains_path(&property.ty, &target))
            || class.functions.iter().any(|function| {
                function.output.as_ref().is_some_and(|ty| type_ref_contains_path(ty, &target))
                    || function
                        .params
                        .iter()
                        .any(|param| type_ref_contains_path(&param.ty, &target))
            })
    })
}

fn type_ref_contains_path(ty: &crate::model::TypeRef, target: &str) -> bool {
    use crate::model::TypeRef;
    match ty {
        TypeRef::Enum(name) | TypeRef::Struct(name) => {
            name.path.as_deref().is_some_and(|path| path.eq_ignore_ascii_case(target))
        }
        TypeRef::Array(inner) | TypeRef::Set(inner) | TypeRef::Optional(inner) => {
            type_ref_contains_path(inner, target)
        }
        TypeRef::Map(key, value) => {
            type_ref_contains_path(key, target) || type_ref_contains_path(value, target)
        }
        _ => false,
    }
}

fn validate_extension(
    extension: &WorkspaceExtension,
    modules: &BTreeSet<String>,
) -> Result<(), String> {
    if extension.module.trim().is_empty() || extension.module.trim() != extension.module {
        return Err("[invalid_handwritten_extension] module must be non-empty without surrounding whitespace".to_string());
    }
    if !modules.iter().any(|module| module.eq_ignore_ascii_case(&extension.module)) {
        return Err(format!(
            "[unknown_uht_module] handwritten extension '{}' targets module '{}', which is not in \
             the UHT module manifest",
            extension.name, extension.module
        ));
    }
    let name = extension.name.trim();
    if extension.name != name {
        return Err(format!(
            "handwritten extension name must not have surrounding whitespace: '{}'",
            extension.name
        ));
    }
    if name.is_empty()
        || name.starts_with(|character: char| character.is_ascii_digit())
        || !name.chars().all(|character| character.is_ascii_alphanumeric() || character == '_')
        || crate::names::rust_ident(name) != name
    {
        return Err(format!("invalid handwritten extension module name '{}'", extension.name));
    }
    let path = extension.path.trim();
    if extension.path != path {
        return Err(format!(
            "handwritten extension path must not have surrounding whitespace: '{}'",
            extension.path
        ));
    }
    let relative = Path::new(path);
    let safe_components = !path.is_empty()
        && !path.contains('\0')
        && !path.contains('\\')
        && !path.contains(':')
        && !path.chars().any(char::is_control)
        && !path.starts_with('/')
        && !relative.is_absolute()
        && relative.components().all(|component| {
            matches!(component, Component::Normal(_) | Component::CurDir | Component::ParentDir)
        });
    if !safe_components {
        return Err(format!(
            "handwritten extension path must be relative with forward slashes and no drive prefix: '{}'",
            extension.path
        ));
    }
    Ok(())
}

fn sdk_rust_root() -> Result<PathBuf, String> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    crate_dir
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot locate the Rureal SDK Rust workspace root".to_string())
}

fn relative_path_from(from: &Path, to: &Path) -> Result<String, String> {
    let from = fs::canonicalize(from)
        .map_err(|error| format!("cannot canonicalize {}: {error}", from.display()))?;
    let to = fs::canonicalize(to)
        .map_err(|error| format!("cannot canonicalize {}: {error}", to.display()))?;
    let from_components: Vec<Component<'_>> = from.components().collect();
    let to_components: Vec<Component<'_>> = to.components().collect();
    let mut common = 0usize;
    while common < from_components.len()
        && common < to_components.len()
        && same_component(&from_components[common], &to_components[common])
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
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from_components.len() {
        parts.push("..".to_string());
    }
    for component in &to_components[common..] {
        parts.push(component.as_os_str().to_string_lossy().to_string());
    }
    Ok(parts.join("/"))
}

fn same_component(left: &Component<'_>, right: &Component<'_>) -> bool {
    match (left, right) {
        (Component::Prefix(a), Component::Prefix(b)) => {
            format!("{a:?}").eq_ignore_ascii_case(&format!("{b:?}"))
        }
        (Component::RootDir, Component::RootDir) => true,
        (Component::CurDir, Component::CurDir) => true,
        (Component::ParentDir, Component::ParentDir) => true,
        (Component::Normal(a), Component::Normal(b)) => {
            if cfg!(windows) {
                a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
            } else {
                a == b
            }
        }
        _ => false,
    }
}

fn add_manifests(
    files: &mut BTreeMap<String, String>,
    plan: &WorkspacePlan,
    extensions: &[WorkspaceExtension],
    workspace_root: &Path,
    sdk_relative: &str,
) -> Result<(), String> {
    let uses_sys: BTreeMap<String, bool> = plan
        .packages
        .iter()
        .map(|package| {
            (
                package.name.clone(),
                package_uses_rureal_sys(
                    package.modules.iter().map(String::as_str).collect(),
                    extensions,
                    workspace_root,
                    &package.directory,
                ),
            )
        })
        .collect();
    let any_sys = uses_sys.values().any(|value| *value);
    let mut members: Vec<String> =
        plan.packages.iter().map(|package| package.directory.clone()).collect();
    members.push("bindings".to_string());
    members.sort();
    members.dedup();

    let mut workspace = String::new();
    workspace.push_str("# @generated by rureal-codegen. 请勿手工编辑。\n");
    workspace.push_str("[workspace]\nresolver = \"3\"\nmembers = [\n");
    for member in &members {
        let _ = writeln!(workspace, "    {:?},", member);
    }
    workspace.push_str("]\n\n[workspace.package]\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n[workspace.dependencies]\n");
    let _ = writeln!(
        workspace,
        "rureal-core = {{ path = {:?} }}",
        format!("{sdk_relative}/crates/rureal-core")
    );
    if any_sys {
        let _ = writeln!(
            workspace,
            "rureal-sys = {{ path = {:?} }}",
            format!("{sdk_relative}/crates/rureal-sys")
        );
    }
    for package in &plan.packages {
        let _ = writeln!(workspace, "{} = {{ path = {:?} }}", package.name, package.directory);
    }
    files.insert("Cargo.toml".to_string(), workspace);

    for package in &plan.packages {
        let mut manifest = String::new();
        manifest.push_str("# @generated by rureal-codegen. 请勿手工编辑。\n");
        manifest.push_str("[package]\n");
        let _ = writeln!(manifest, "name = {:?}", package.name);
        manifest.push_str("version.workspace = true\nedition.workspace = true\npublish.workspace = true\n\n[dependencies]\n");
        manifest.push_str("rureal-core.workspace = true\n");
        if uses_sys.get(&package.name).copied().unwrap_or(false) {
            manifest.push_str("rureal-sys.workspace = true\n");
        }
        for dependency in &package.dependencies {
            let _ = writeln!(manifest, "{dependency}.workspace = true");
        }
        files.insert(format!("{}/Cargo.toml", package.directory), manifest);
    }

    let mut bindings = String::new();
    bindings.push_str("# @generated by rureal-codegen. 请勿手工编辑。\n");
    bindings.push_str("[package]\nname = \"rureal-bindings\"\nversion.workspace = true\nedition.workspace = true\npublish.workspace = true\n\n[dependencies]\n");
    bindings.push_str("rureal-core.workspace = true\n");
    for package in &plan.packages {
        let _ = writeln!(bindings, "{}.workspace = true", package.name);
    }
    files.insert("bindings/Cargo.toml".to_string(), bindings);
    Ok(())
}

fn package_uses_rureal_sys(
    modules: Vec<&str>,
    extensions: &[WorkspaceExtension],
    workspace_root: &Path,
    package_directory: &str,
) -> bool {
    for extension in extensions {
        if !modules.iter().any(|module| *module == extension.module) {
            continue;
        }
        let path = workspace_root.join(package_directory).join("src").join(extension.path.trim());
        if let Ok(content) = fs::read_to_string(&path)
            && content
                .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
                .any(|token| token == "rureal_sys")
        {
            return true;
        }
    }
    false
}

// The index document combines independent identity, analysis and plan summaries.
#[allow(clippy::too_many_arguments)]
fn render_bindings_index(
    identity: &crate::corpus::CorpusIdentity,
    snapshot_hash: &str,
    exporter_version: &str,
    analysis: &crate::analysis::Analysis,
    prepared: &crate::render::WorkspacePrepared,
    plan: &WorkspacePlan,
    root_aliases: &RootAliasPlan,
    file_hashes: &BTreeMap<String, String>,
) -> Result<Value, String> {
    let packages: Vec<Value> = plan
        .packages
        .iter()
        .map(|package| {
            json!({
                "name": package.name,
                "directory": package.directory,
                "kind": package.kind,
                "modules": package.modules,
                "dependencies": package.dependencies,
            })
        })
        .collect();
    let modules: Vec<Value> = plan
        .modules
        .iter()
        .map(|module| {
            json!({
                "name": module.declaration.name,
                "moduleType": module_type_name(module.declaration.module_type),
                "isPartOfEngine": module.declaration.is_part_of_engine,
                "empty": module.declaration.empty,
                "packages": module.declaration.packages,
                "shard": module.declaration.shard,
                "package": module.package,
                "rustModule": module.rust_module,
                "hasBindings": module.has_bindings,
            })
        })
        .collect();
    let mut types: Vec<Value> = Vec::new();
    for item in &prepared.types {
        let package = plan.module_to_package.get(&item.module).cloned();
        let file = if item.body.is_some() {
            plan.package(&package.clone().unwrap_or_default())
                .map(|pkg| format!("{}/src/{}", pkg.directory, item.relative_path))
        } else {
            None
        };
        types.push(json!({
            "path": item.path,
            "rustName": item.rust_name,
            "kind": item.kind,
            "module": item.module,
            "package": package,
            "file": file,
            "owner": item.owned_by.clone().unwrap_or_else(|| "generated".to_string()),
        }));
    }
    let identity_value = json!({
        "version": identity.version,
        "target": identity.target,
        "targetType": identity.target_type,
        "configuration": identity.configuration,
        "platform": identity.platform,
        "architecture": identity.architecture,
    });
    Ok(json!({
        "schemaVersion": 1,
        "generatorVersion": crate::CODEGEN_VERSION,
        "reflectionSchemaVersion": crate::SCHEMA_VERSION,
        "irVersion": crate::IR_VERSION,
        "exporterVersion": exporter_version,
        "snapshotHash": snapshot_hash,
        "abiFingerprint": analysis.abi_fingerprint,
        "identity": identity_value,
        "packages": packages,
        "modules": modules,
        "types": types,
        "engineMergedCycles": plan.engine_merged_cycles,
        "rootAliases": {
            "policy": "Root-level type aliases were removed in P6; use canonical ue::<module>::<Type> paths. Old rureal-engine manifests still need explicit dependency migration, because facade re-exports cannot repair Cargo paths.",
            "conflicts": root_aliases.conflicts.iter().map(|conflict| json!({
                "name": conflict.name,
                "reason": conflict.reason,
                "candidates": conflict.candidates,
            })).collect::<Vec<_>>(),
            "facadeModules": root_aliases.facade_modules.iter().map(|module| json!({
                "name": module.name,
                "path": module.facade_path,
                "module": module.module,
            })).collect::<Vec<_>>(),
        },
        "files": file_hashes,
        "moduleDependencies": plan.module_dependencies.iter().map(|dependency| {
            json!({
                "from": dependency.from_module,
                "to": dependency.to_module,
                "via": dependency.via,
                "targetType": dependency.target_type,
            })
        }).collect::<Vec<_>>(),
    }))
}

fn module_type_name(module_type: ModuleType) -> &'static str {
    match module_type {
        ModuleType::Program => "Program",
        ModuleType::EngineRuntime => "EngineRuntime",
        ModuleType::EngineUncooked => "EngineUncooked",
        ModuleType::EngineDeveloper => "EngineDeveloper",
        ModuleType::EngineEditor => "EngineEditor",
        ModuleType::EngineThirdParty => "EngineThirdParty",
        ModuleType::GameRuntime => "GameRuntime",
        ModuleType::GameUncooked => "GameUncooked",
        ModuleType::GameDeveloper => "GameDeveloper",
        ModuleType::GameEditor => "GameEditor",
        ModuleType::GameThirdParty => "GameThirdParty",
    }
}

fn safe_relative_path(relative: &str) -> Option<PathBuf> {
    if relative.is_empty() || relative.contains('\\') || relative.contains(':') {
        return None;
    }
    let path = Path::new(relative);
    if path.is_absolute() {
        return None;
    }
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => output.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(output)
}

fn read_old_managed_files(output_dir: &Path) -> Result<BTreeSet<String>, String> {
    let path = output_dir.join(BINDINGS_INDEX_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("{}: invalid JSON: {error}", path.display()))?;
    let Some(files) = value.get("files").and_then(Value::as_object) else {
        if value.get("packages").is_some() {
            // Older/simple index without file map: no managed-file cleanup.
            return Ok(BTreeSet::new());
        }
        return Err(format!("{}: missing 'files' object", path.display()));
    };
    Ok(files.keys().cloned().collect())
}

fn cleanup_empty_parents(root: &Path, stale_paths: &[PathBuf]) {
    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
    for stale in stale_paths {
        let mut current = stale.parent().map(Path::to_path_buf);
        while let Some(directory) = current {
            if directory.as_os_str().is_empty() {
                break;
            }
            dirs.insert(directory.clone());
            current = directory.parent().map(Path::to_path_buf);
        }
    }
    let mut ordered: Vec<PathBuf> = dirs.into_iter().collect();
    ordered.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for relative in ordered {
        let path = root.join(relative);
        if path.is_dir()
            && fs::read_dir(&path).ok().is_some_and(|mut entries| entries.next().is_none())
        {
            let _ = fs::remove_dir(&path);
        }
    }
}
