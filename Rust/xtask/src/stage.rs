//! 投放（stage）与监视（watch）命令。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::artifact::{self, ArtifactExpectation};
use crate::atomic::{self, WriteOutcome};
use crate::hash;
use crate::identity;
use crate::manifest::{self, LoadOrderEntry, Manifest, ManifestMetadata};
use crate::options::{DEFAULT_PACKAGE, StageOptions};
use crate::project::find_project_root;
use crate::receipt;

pub use crate::manifest::MANIFEST_SCHEMA_VERSION;

/// 遗留临时文件的清理阈值；远大于一次正常写入所需时间。
const STALE_TEMP_AGE: Duration = Duration::from_secs(10 * 60);

pub fn stage(options: &StageOptions) -> Result<(), String> {
    let project_root = resolve_project_root(options)?;
    let package = resolve_package(options);

    let mut identity = identity::resolve(options, &package)?;
    let reflection_dir = resolve_reflection_dir(&project_root)?;
    let schema = identity::collect_schema(&reflection_dir)?;
    identity::verify_corpus_identity(&reflection_dir, &identity, &schema)?;
    if let Some(expected) = &options.schema_hash {
        identity::verify_schema_hash(expected, &schema.hash)?;
    }
    identity.schema_hash = Some(schema.hash.clone());

    let expectation = ArtifactExpectation {
        package: &package,
        preferred_file_name: None,
        features: &identity.features,
        release: options.release(),
        target_triple: identity.target_triple.as_deref(),
    };
    let artifact = artifact::build(options, &project_root, &reflection_dir, &expectation)?;

    let runtime_dir = project_root.join("Binaries").join("Rust").join(&identity.platform);
    fs::create_dir_all(&runtime_dir)
        .map_err(|error| format!("failed to create {}: {error}", runtime_dir.display()))?;

    let manifest_suffix = format!(
        "{}.{}",
        manifest_component(&identity.configuration, "configuration")?,
        manifest_component(identity.target_type.as_deref().unwrap_or("Game"), "targetType")?
    );
    let manifest_file_name = format!("{package}.{manifest_suffix}.RurealLoad.json");
    let manifest_path = runtime_dir.join(&manifest_file_name);
    let legacy_manifest_path = runtime_dir.join(format!("{package}.RurealLoad.json"));
    let existing = read_existing_metadata(&manifest_path)
        .or_else(|| read_existing_metadata(&legacy_manifest_path));
    if let Some(previous) = existing.as_ref().and_then(|metadata| metadata.identity.as_ref())
        && previous.arch != "unknown"
        && previous.arch != identity.arch
    {
        return Err(format!(
            "refusing to overwrite {} for architecture '{}' with '{}'; use a separate runtime directory",
            manifest_path.display(),
            previous.arch,
            identity.arch
        ));
    }
    let dependencies = resolve_dependencies(options, existing.as_ref())?;
    let unloadable = options.unloadable_override.unwrap_or_else(|| {
        existing.as_ref().and_then(|metadata| metadata.unloadable).unwrap_or(true)
    });

    let library_bytes = fs::read(&artifact.library_path).map_err(|error| {
        format!("failed to read built library {}: {error}", artifact.library_path.display())
    })?;
    let library_hash = format!("sha256:{}", hash::digest_hex(&library_bytes));

    let staged_name = if options.versioned {
        manifest::versioned_library_name(&artifact.file_name, &library_hash)
    } else {
        artifact.file_name.clone()
    };
    let staged_library = runtime_dir.join(&staged_name);

    atomic::cleanup_stale_temps(&runtime_dir, &staged_name, STALE_TEMP_AGE);
    let library_outcome = atomic::write_if_changed(&staged_library, &library_bytes)?;

    let module_manifest = Manifest {
        name: package.clone(),
        library: staged_name.clone(),
        library_hash: Some(library_hash),
        priority: 100,
        unloadable,
        dependencies,
        identity: Some(identity.clone()),
        schema: Some(schema),
    };
    let manifest_bytes = module_manifest.render()?;

    // 清单最后提交：读者要么看到旧的完整文件集，要么看到新的完整文件集。
    atomic::cleanup_stale_temps(&runtime_dir, &manifest_file_name, STALE_TEMP_AGE);
    let manifest_outcome = atomic::write_if_changed(&manifest_path, manifest_bytes.as_bytes())?;

    // 旧的无身份清单无法区分 Editor/Game 或构建配置，迁移后删除。
    if legacy_manifest_path.exists() {
        fs::remove_file(&legacy_manifest_path).map_err(|error| {
            format!("failed to remove legacy manifest {}: {error}", legacy_manifest_path.display())
        })?;
    }

    if options.load_order {
        write_load_order(&runtime_dir, &identity)?;
    }

    let receipts = receipt::update(&receipt::ReceiptUpdate {
        project_root: &project_root,
        identity: &identity,
        package: &package,
        manifest_file: &manifest_file_name,
        library_file: &staged_name,
    })?;
    if receipts > 0 {
        println!("target receipts -> {receipts} updated");
    }

    println!("staged {package} -> {}", staged_library.display());
    println!("manifest -> {}", manifest_path.display());
    println!(
        "identity -> platform={} arch={} profile={} configuration={} target={}",
        identity.platform,
        identity.arch,
        identity.profile,
        identity.configuration,
        identity.target_name.as_deref().unwrap_or("<unspecified>")
    );
    println!("library {}", describe_outcome(library_outcome));
    println!("manifest {}", describe_outcome(manifest_outcome));
    Ok(())
}

pub fn watch(options: &StageOptions) -> Result<(), String> {
    let project_root = resolve_project_root(options)?;

    println!("watching Rust sources for '{}' (Ctrl+C to stop)", options.package);

    let mut last = latest_source_timestamp(&project_root)?;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let current = latest_source_timestamp(&project_root)?;
        if current <= last {
            continue;
        }

        // 等待编辑器连续保存稳定后再编译。
        std::thread::sleep(Duration::from_millis(300));
        last = latest_source_timestamp(&project_root)?;
        println!("change detected; staging {}", options.package);
        if let Err(error) = stage(options) {
            eprintln!("stage failed: {error}");
        }
    }
}

pub fn latest_source_timestamp(project_root: &Path) -> Result<SystemTime, String> {
    let mut latest = SystemTime::UNIX_EPOCH;
    scan_source_tree(&project_root.join("Rust"), &mut latest);

    let plugins_dir = project_root.join("Plugins");
    if let Ok(entries) = fs::read_dir(&plugins_dir) {
        for entry in entries.flatten() {
            scan_source_tree(&entry.path().join("Rust"), &mut latest);
        }
    }

    Ok(latest)
}

pub fn scan_source_tree(directory: &Path, latest: &mut SystemTime) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_dir() {
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| matches!(name, "target" | ".git" | ".idea" | "bin" | "obj"))
            {
                continue;
            }
            scan_source_tree(&path, latest);
            continue;
        }

        let is_source = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension, "rs" | "toml"));
        if !is_source {
            continue;
        }

        if let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified())
            && modified > *latest
        {
            *latest = modified;
        }
    }
}

/// 从 Cargo.toml 中读取 `[package] name`（仅用于 `--manifest` 的默认包名）。
pub fn manifest_package_name(manifest: &Path) -> Option<String> {
    let contents = fs::read_to_string(manifest).ok()?;
    contents.lines().find_map(|line| {
        let line = line.trim();
        let value = line.strip_prefix("name")?;
        let value = value.trim_start().strip_prefix('=')?.trim();
        let value = value.strip_prefix('"')?;
        value.split('"').next().map(str::to_string)
    })
}

/// 仅保留本模块的版本化库，按修改时间保留最新的 `keep` 个（含当前文件）。
pub fn prune_versioned_libraries(directory: &Path, library_name: &str, keep: usize, current: &str) {
    let stem =
        Path::new(library_name).file_stem().and_then(|value| value.to_str()).unwrap_or_default();
    let extension =
        Path::new(library_name).extension().and_then(|value| value.to_str()).unwrap_or("");
    let suffix = if extension.is_empty() {
        String::new()
    } else {
        format!(".{extension}")
    };
    let prefix = format!("{stem}-");
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    let mut staged: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            if name == current || name == library_name || !name.starts_with(&prefix) {
                return None;
            }
            // 只清理形如 `<stem>-<hex>.<ext>` 的本模块文件，避免误删名称
            // 恰好同前缀的其它模块产物。
            let rest = &name[prefix.len()..];
            let tag = rest.strip_suffix(&suffix).unwrap_or(rest);
            if tag.is_empty() || tag.len() > 16 || !tag.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();

    if staged.len() < keep {
        return;
    }

    staged.sort_by_key(|entry| entry.0);
    let remove = staged.len() + 1 - keep;
    for (_, path) in staged.into_iter().take(remove) {
        let _ = fs::remove_file(path);
    }
}

fn resolve_project_root(options: &StageOptions) -> Result<PathBuf, String> {
    match &options.project_root {
        Some(root) => Ok(root.clone()),
        None => find_project_root().ok_or_else(|| {
            "could not locate a project root containing a *.uproject file (pass --project)"
                .to_string()
        }),
    }
}

fn resolve_package(options: &StageOptions) -> String {
    match &options.manifest {
        Some(manifest) if options.package == DEFAULT_PACKAGE => {
            manifest_package_name(manifest).unwrap_or_else(|| options.package.clone())
        }
        _ => options.package.clone(),
    }
}

fn resolve_reflection_dir(project_root: &Path) -> Result<PathBuf, String> {
    if let Some(value) = env::var_os("RUREAL_REFLECTION_DIR").filter(|value| !value.is_empty()) {
        let directory = PathBuf::from(value);
        if !directory.is_dir() {
            return Err(format!(
                "RUREAL_REFLECTION_DIR is set to a missing directory: {}; refusing to fall back to another corpus",
                directory.display()
            ));
        }
        return Ok(directory);
    }

    let directory = project_root.join("Intermediate").join("Rureal").join("Reflection");
    if !directory.is_dir() {
        return Err(format!(
            "UHT reflection corpus not found: {}; build the Unreal target first",
            directory.display()
        ));
    }
    Ok(directory)
}

fn resolve_dependencies(
    options: &StageOptions,
    existing: Option<&ManifestMetadata>,
) -> Result<Vec<String>, String> {
    // 未显式指定依赖时保留旧清单元数据，避免热重载或 UBT 重建在没有携带
    // 参数的情况下把已有配置清空。
    let mut dependencies = if options.dependencies.is_empty() {
        existing.map(|metadata| metadata.dependencies.clone()).unwrap_or_default()
    } else {
        options.dependencies.clone()
    };
    dependencies.sort();
    dependencies.dedup();

    for dependency in &dependencies {
        if !is_valid_module_name(dependency) {
            return Err(format!("invalid dependency name: {dependency}"));
        }
    }
    Ok(dependencies)
}

fn read_existing_metadata(path: &Path) -> Option<ManifestMetadata> {
    let text = fs::read_to_string(path).ok()?;
    match manifest::parse_metadata(&text) {
        Ok(metadata) => Some(metadata),
        Err(error) => {
            eprintln!("warning: ignoring existing manifest {}: {error}", path.display());
            None
        }
    }
}

fn write_load_order(runtime_dir: &Path, identity: &identity::BuildIdentity) -> Result<(), String> {
    let entries = fs::read_dir(runtime_dir)
        .map_err(|error| format!("cannot read {}: {error}", runtime_dir.display()))?;

    let expected_target = identity.target_type.as_deref().unwrap_or("Game");
    let mut modules = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !file_name.ends_with(".RurealLoad.json") {
            continue;
        }

        let text = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let metadata = manifest::parse_metadata(&text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if let Some(candidate) = &metadata.identity {
            let same_configuration =
                candidate.configuration.eq_ignore_ascii_case(&identity.configuration);
            let same_target = candidate
                .target_type
                .as_deref()
                .is_none_or(|target| target.eq_ignore_ascii_case(expected_target));
            if !same_configuration || !same_target {
                continue;
            }
        }
        let name =
            metadata.name.ok_or_else(|| format!("{}: missing module name", path.display()))?;
        let library =
            metadata.library.ok_or_else(|| format!("{}: missing library", path.display()))?;
        modules.push(LoadOrderEntry {
            name,
            library,
            priority: metadata.priority,
            unloadable: metadata.unloadable.unwrap_or(true),
            manifest: file_name.to_string(),
            dependencies: metadata.dependencies,
        });
    }

    let ordered = manifest::build_load_order(modules)?;
    let rendered = manifest::render_load_order(&identity.platform, &ordered)?;
    let path = runtime_dir.join("RurealLoadOrder.json");
    atomic::write_if_changed(&path, rendered.as_bytes())?;
    println!("load order -> {} ({} module(s))", path.display(), ordered.len());
    Ok(())
}

fn manifest_component<'a>(value: &'a str, field: &str) -> Result<&'a str, String> {
    if value.is_empty()
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
    {
        return Err(format!("invalid {field} for a runtime manifest name: {value:?}"));
    }
    Ok(value)
}

fn describe_outcome(outcome: WriteOutcome) -> &'static str {
    match outcome {
        WriteOutcome::Changed => "written",
        WriteOutcome::Unchanged => "unchanged",
    }
}

fn is_valid_module_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

/// 当前宿主对应的 UE 平台；保留旧接口供外部工具使用。
pub fn ue_platform() -> Result<&'static str, String> {
    match identity::host_platform()?.as_str() {
        "Win64" => Ok("Win64"),
        "Mac" => Ok("Mac"),
        _ => Ok("Linux"),
    }
}

pub fn library_file_name(package: &str) -> String {
    // 保留旧接口给外部工具：按宿主平台推导。需要按目标身份投放时使用
    // [`library_file_name_for`]，避免在交叉编译时用宿主扩展名覆盖目标产物。
    let platform = ue_platform().unwrap_or("Linux");
    library_file_name_for(platform, package)
}

/// 按目标 UE 平台（而非构建宿主）生成动态库文件名。
pub fn library_file_name_for(platform: &str, package: &str) -> String {
    let lib_name = package.replace('-', "_");
    match platform {
        "Win64" => format!("{lib_name}.dll"),
        "Mac" => format!("lib{lib_name}.dylib"),
        _ => format!("lib{lib_name}.so"),
    }
}
