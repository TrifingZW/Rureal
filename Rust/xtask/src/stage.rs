//! 投放（stage）与监视（watch）命令。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::artifact::{self, ArtifactExpectation};
use crate::atomic::{self, WriteOutcome};
use crate::bindings;
use crate::hash;
use crate::identity;
use crate::manifest::{self, LoadOrderEntry, Manifest, ManifestMetadata};
use crate::modules::{self, ModuleMetadata, ModuleSpec};
use crate::options::StageOptions;
use crate::project::{default_target, find_project_root};
use crate::prune;
use crate::receipt;

pub use crate::manifest::MANIFEST_SCHEMA_VERSION;

/// 遗留临时文件的清理阈值；远大于一次正常写入所需时间。
const STALE_TEMP_AGE: Duration = Duration::from_secs(10 * 60);

/// `--temporary-fixture` 允许的独立夹具 crate；项目模块不能通过该入口投放。
const TEMPORARY_FIXTURE_PACKAGES: [&str; 6] = [
    "rureal_test_fixtures",
    "rureal_benchmark",
    "rureal_fingerprint_missing",
    "rureal_fingerprint_empty",
    "rureal_fingerprint_mismatch",
    "rureal_fingerprint_match",
];

fn is_temporary_fixture_package(package: &str) -> bool {
    TEMPORARY_FIXTURE_PACKAGES.contains(&package)
}

/// 一次 `stage` 要处理的目标模块。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageTarget {
    pub name: String,
    pub manifest: PathBuf,
    pub metadata: ModuleMetadata,
    pub project_managed: bool,
}

/// 根据选择参数解析本次要投放的模块。
pub fn resolve_stage_targets(
    options: &StageOptions,
    project_root: &Path,
) -> Result<Vec<StageTarget>, String> {
    // 库调用者也可修改选项，必须在项目发现和清理前拒绝非法组合。
    options.validate_temporary_fixture()?;
    if let Some(manifest) = &options.manifest {
        let package = modules::manifest_package_name(manifest)
            .ok_or_else(|| format!("could not read package name from {}", manifest.display()))?;
        if options.temporary_fixture
            && (!is_temporary_fixture_package(&package)
                || !manifest.ends_with(format!("Tests/Fixtures/Rust/{package}/Cargo.toml")))
        {
            return Err(format!(
                "--temporary-fixture requires a Rureal fixture manifest, got {}",
                manifest.display()
            ));
        }
        return Ok(vec![StageTarget {
            name: package,
            manifest: manifest.clone(),
            metadata: ModuleMetadata::default(),
            project_managed: false,
        }]);
    }

    let discovered = modules::discover_project_modules(project_root)?;
    if let Some(package) = &options.package {
        let Some(spec) = discovered.iter().find(|spec| &spec.name == package) else {
            return Err(format!(
                "Rust module '{package}' was not found; available: {}",
                describe_available(&discovered)
            ));
        };
        return Ok(vec![to_target(spec.clone())]);
    }

    if !options.modules.is_empty() {
        let mut targets = Vec::new();
        for requested in &options.modules {
            let Some(spec) = discovered.iter().find(|spec| &spec.name == requested) else {
                return Err(format!(
                    "Rust module '{requested}' was not found; available: {}",
                    describe_available(&discovered)
                ));
            };
            if !targets.iter().any(|target: &StageTarget| target.name == spec.name) {
                targets.push(to_target(spec.clone()));
            }
        }
        return Ok(targets);
    }

    Ok(discovered.into_iter().map(to_target).collect())
}

fn to_target(spec: ModuleSpec) -> StageTarget {
    StageTarget {
        name: spec.name,
        manifest: spec.manifest,
        metadata: spec.metadata,
        project_managed: true,
    }
}

fn describe_available(discovered: &[ModuleSpec]) -> String {
    if discovered.is_empty() {
        "<none>".to_string()
    } else {
        discovered.iter().map(|spec| spec.name.clone()).collect::<Vec<_>>().join(", ")
    }
}

pub fn stage(options: &StageOptions) -> Result<(), String> {
    let project_root = resolve_project_root(options)?;
    let mut options = options.clone();
    receipt::bind_ubt_architecture(&mut options)?;
    let workspace_mode = bindings::workspace_dir(&options, &project_root)?.is_some();
    let needs_prepare =
        workspace_mode || options.preflight || options.expected_abi_fingerprint.is_some();
    let mut prepared = None;
    if needs_prepare {
        // 工作区模式和部署前校验必须在发现/解析脚本 Cargo 图之前完成。
        let selection = bindings::prepare(&options, &project_root)?;
        if options.target_name.is_none() {
            options.target_name = selection.identity.target_name.clone();
        }
        if let Some(workspace) = &selection.workspace_dir {
            options.bindings_workspace = Some(workspace.clone());
        }
        if options.preflight {
            println!(
                "preflight ok: target={} targetType={} configuration={} platform={} arch={} fingerprint={}",
                selection.identity.target_name.as_deref().unwrap_or("<unspecified>"),
                selection.identity.target_type.as_deref().unwrap_or("<unspecified>"),
                selection.identity.configuration,
                selection.identity.platform,
                selection.identity.arch,
                selection.fingerprint
            );
            if let Some(workspace) = &selection.workspace_dir {
                println!("bindings workspace -> {}", workspace.display());
            }
            return Ok(());
        }
        prepared = Some(selection);
    }
    let targets = resolve_stage_targets(&options, &project_root)?;
    let full_project_stage =
        options.manifest.is_none() && options.package.is_none() && options.modules.is_empty();

    if options.load_order_only {
        let module_name =
            targets.first().map(|target| target.name.as_str()).unwrap_or("load_order");
        let mut identity = identity::resolve(&options, module_name)?;
        if identity.target_name.is_none() {
            options.target_name = Some(default_target(
                &project_root,
                identity.target_type.as_deref().ok_or("missing UE target type")?,
            )?);
            identity = identity::resolve(&options, module_name)?;
        }
        let runtime_dir = project_root.join(identity.runtime_relative());
        return write_load_order(&runtime_dir, &identity, options.load_order_output.as_deref());
    }

    if targets.is_empty() {
        if full_project_stage {
            let mut identity = identity::resolve(&options, "project_modules")?;
            if identity.target_name.is_none() {
                options.target_name = Some(default_target(
                    &project_root,
                    identity.target_type.as_deref().ok_or("missing UE target type")?,
                )?);
                identity = identity::resolve(&options, "project_modules")?;
            }
            receipt::bind_receipts(&project_root, &mut identity, options.ubt_metadata.as_deref())?;
            let runtime_dir = project_root.join(identity.runtime_relative());
            let removed =
                prune::prune_removed_project_modules(&runtime_dir, &identity, &BTreeSet::new())?;
            if !removed.is_empty() {
                let updated = receipt::remove_packages(&project_root, &identity, &removed)?;
                if updated > 0 {
                    println!("target receipts -> {updated} updated");
                }
                for name in &removed {
                    println!("removed stale project module {name}");
                }
                prune::remove_unused_load_order(&runtime_dir)?;
                prune::remove_empty_runtime_dirs(&project_root, &runtime_dir);
            }
        }
        println!("no Rust script modules found under {}", project_root.join("Rust").display());
        return Ok(());
    }

    let first_package = targets[0].name.as_str();
    manifest_component(first_package, "package")?;
    let mut base_identity = identity::resolve(&options, first_package)?;
    if base_identity.target_name.is_none() {
        options.target_name = Some(default_target(
            &project_root,
            base_identity.target_type.as_deref().ok_or("missing UE target type")?,
        )?);
        base_identity = identity::resolve(&options, first_package)?;
    }
    let runtime_dir = project_root.join(base_identity.runtime_relative());
    receipt::bind_receipts(&project_root, &mut base_identity, options.ubt_metadata.as_deref())?;
    let reflection_dir = match prepared.as_ref() {
        Some(selection) => selection.reflection_dir.clone(),
        None => bindings::resolve_reflection_dir(&project_root, &base_identity)?,
    };
    let schema = match prepared.as_ref() {
        Some(selection) => selection.schema.clone(),
        None => {
            let schema = identity::collect_schema(&reflection_dir)?;
            identity::verify_corpus_identity(&reflection_dir, &base_identity, &schema)?;
            if let Some(expected) = &options.schema_hash {
                identity::verify_schema_hash(expected, &schema.hash)?;
            }
            schema
        }
    };
    let expected_fingerprint = prepared.as_ref().map(|selection| selection.fingerprint.as_str());

    let mut last_identity = None;
    for target in &targets {
        let (identity, receipts) = stage_target(
            &options,
            &project_root,
            &runtime_dir,
            &reflection_dir,
            &schema,
            expected_fingerprint,
            target,
        )?;
        if receipts > 0 {
            println!("target receipts -> {receipts} updated");
        }
        last_identity = Some(identity);
    }

    if full_project_stage {
        let active_modules: BTreeSet<String> =
            targets.iter().map(|target| target.name.clone()).collect();
        let identity = last_identity.as_ref().ok_or("no modules were staged")?;
        let removed =
            prune::prune_removed_project_modules(&runtime_dir, identity, &active_modules)?;
        if !removed.is_empty() {
            let updated = receipt::remove_packages(&project_root, identity, &removed)?;
            if updated > 0 {
                println!("target receipts -> {updated} updated");
            }
            for name in &removed {
                println!("removed stale project module {name}");
            }
        }
    }

    if options.load_order {
        let identity = last_identity.as_ref().ok_or("no modules were staged")?;
        write_load_order(&runtime_dir, identity, options.load_order_output.as_deref())?;
    }
    Ok(())
}

fn stage_target(
    options: &StageOptions,
    project_root: &Path,
    runtime_dir: &Path,
    reflection_dir: &Path,
    schema: &identity::SchemaInfo,
    expected_fingerprint: Option<&str>,
    target: &StageTarget,
) -> Result<(identity::BuildIdentity, usize), String> {
    let package = &target.name;
    manifest_component(package, "package")?;
    let mut identity = identity::resolve(options, package)?;
    receipt::bind_receipts(project_root, &mut identity, options.ubt_metadata.as_deref())?;
    identity::verify_corpus_identity(reflection_dir, &identity, schema)?;
    identity.schema_hash = Some(schema.hash.clone());

    let file_name = library_file_name_for(&identity.platform, package);
    let expectation = ArtifactExpectation {
        package,
        preferred_file_name: Some(&file_name),
        features: &identity.features,
        release: options.release(),
        target_triple: identity.target_triple.as_deref(),
    };
    let mut module_options = options.clone();
    module_options.manifest = Some(target.manifest.clone());
    let artifact =
        artifact::build(&module_options, project_root, reflection_dir, &identity, &expectation)?;
    // Cargo 解析出的特性包含 default 和隐式特性，而不只是 CLI 上的请求子集。
    identity.features = artifact.features;
    identity.features.sort();
    identity.features.dedup();
    let current = identity::collect_schema(reflection_dir)?;
    if current != *schema {
        return Err("UHT corpus changed during cargo build; rebuild this UE target".into());
    }
    identity::verify_corpus_identity(reflection_dir, &identity, &current)?;
    receipt::bind_receipts(project_root, &mut identity, options.ubt_metadata.as_deref())?;
    fs::create_dir_all(runtime_dir)
        .map_err(|error| format!("failed to create {}: {error}", runtime_dir.display()))?;

    let manifest_suffix = format!(
        "{}.{}",
        manifest_component(&identity.configuration, "configuration")?,
        manifest_component(identity.target_type.as_deref().unwrap_or("Game"), "targetType")?
    );
    let manifest_file_name = format!("{package}.{manifest_suffix}.RurealLoad.json");
    let manifest_path = runtime_dir.join(&manifest_file_name);
    let legacy_manifest_path = runtime_dir.join(format!("{package}.RurealLoad.json"));
    let existing = if let Some(existing) = read_existing_metadata(&manifest_path)? {
        Some(existing)
    } else {
        read_existing_metadata(&legacy_manifest_path)?
    };
    if let Some(previous) = existing.as_ref().and_then(|metadata| metadata.identity.as_ref())
        && (previous.arch != identity.arch
            || previous.platform != identity.platform
            || previous.module != *package
            || previous.configuration != identity.configuration
            || previous
                .target_type
                .as_ref()
                .is_some_and(|kind| Some(kind) != identity.target_type.as_ref())
            || previous
                .target_name
                .as_ref()
                .is_some_and(|name| Some(name) != identity.target_name.as_ref()))
    {
        return Err(format!(
            "refusing to overwrite {} for another UE target; use a clean deployment",
            manifest_path.display()
        ));
    }
    let dependencies = resolve_dependencies(options, existing.as_ref(), &target.metadata)?;
    let unloadable =
        options.unloadable_override.or(target.metadata.unloadable).unwrap_or_else(|| {
            existing.as_ref().and_then(|metadata| metadata.unloadable).unwrap_or(true)
        });
    let priority = target
        .metadata
        .priority
        .map(i64::from)
        .unwrap_or_else(|| existing.as_ref().map_or(100, |metadata| metadata.priority));

    let library_bytes = fs::read(&artifact.library_path).map_err(|error| {
        format!("failed to read built library {}: {error}", artifact.library_path.display())
    })?;
    artifact::verify_library(&library_bytes, &identity)?;
    if let Some(expected) = expected_fingerprint {
        artifact::verify_embedded_fingerprint(&library_bytes, expected)?;
    }
    let library_hash = format!("sha256:{}", hash::digest_hex(&library_bytes));

    let staged_name = if options.versioned || options.ubt_metadata.is_some() {
        manifest::versioned_library_name(&artifact.file_name, &library_hash)
    } else {
        artifact.file_name.clone()
    };
    let staged_library = runtime_dir.join(&staged_name);

    atomic::cleanup_stale_temps(runtime_dir, &staged_name, STALE_TEMP_AGE);
    let library_outcome = atomic::write_if_changed(&staged_library, &library_bytes)?;

    let module_manifest = Manifest {
        name: package.clone(),
        library: staged_name.clone(),
        library_hash: Some(library_hash),
        priority,
        unloadable,
        dependencies,
        identity: Some(identity.clone()),
        schema: Some(schema.clone()),
        project_managed: target.project_managed,
    };
    let manifest_bytes = module_manifest.render()?;

    // 清单最后提交：读者要么看到旧的完整文件集，要么看到新的完整文件集。
    atomic::cleanup_stale_temps(runtime_dir, &manifest_file_name, STALE_TEMP_AGE);
    let manifest_outcome = atomic::write_if_changed(&manifest_path, manifest_bytes.as_bytes())?;

    // 旧的无身份清单无法区分 Editor/Game 或构建配置，迁移后删除。
    if legacy_manifest_path.exists() {
        fs::remove_file(&legacy_manifest_path).map_err(|error| {
            format!("failed to remove legacy manifest {}: {error}", legacy_manifest_path.display())
        })?;
    }

    // 仅跳过发布，保留构建前后的收据绑定与身份校验。
    let receipts = if options.temporary_fixture {
        0
    } else {
        receipt::update(&receipt::ReceiptUpdate {
            project_root,
            identity: &identity,
            package,
            manifest_file: &manifest_file_name,
            library_file: &staged_name,
        })?
    };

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
    Ok((identity, receipts))
}

pub fn watch(options: &StageOptions) -> Result<(), String> {
    if options.temporary_fixture {
        return Err("--temporary-fixture is only supported by stage".into());
    }
    let project_root = resolve_project_root(options)?;
    if bindings::workspace_dir(options, &project_root)?.is_some() {
        // watch 与 stage 共用同一目标选择/准备校验；未准备好时不启动监听。
        let selection = bindings::prepare(options, &project_root)?;
        println!(
            "bindings workspace -> {}",
            selection.workspace_dir.as_deref().unwrap_or(&project_root).display()
        );
    }
    let targets = resolve_stage_targets(options, &project_root)?;
    let label = if targets.is_empty() {
        "no modules".to_string()
    } else {
        targets.iter().map(|target| target.name.clone()).collect::<Vec<_>>().join(", ")
    };

    println!("watching Rust sources for {label} (Ctrl+C to stop)");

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
        println!("change detected; staging {label}");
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
        Some(root) => {
            let root = std::path::absolute(root).map_err(|error| error.to_string())?;
            if root.is_file()
                && root.extension().is_some_and(|value| value.eq_ignore_ascii_case("uproject"))
            {
                return root.parent().map(Path::to_path_buf).ok_or("invalid .uproject path".into());
            }
            if !root.is_dir() {
                return Err(format!("project directory not found: {}", root.display()));
            }
            Ok(root)
        }
        None => find_project_root().ok_or_else(|| {
            "could not locate a project root containing a *.uproject file (pass --project)"
                .to_string()
        }),
    }
}

fn resolve_dependencies(
    options: &StageOptions,
    existing: Option<&ManifestMetadata>,
    metadata: &ModuleMetadata,
) -> Result<Vec<String>, String> {
    // 显式参数优先，其次模块清单元数据，最后保留旧清单元数据，避免热重载或
    // UBT 重建在没有携带参数的情况下把已有配置清空。
    let mut dependencies = if !options.dependencies.is_empty() {
        options.dependencies.clone()
    } else if let Some(dependencies) = &metadata.dependencies {
        dependencies.clone()
    } else {
        existing.map(|metadata| metadata.dependencies.clone()).unwrap_or_default()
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

fn read_existing_metadata(path: &Path) -> Result<Option<ManifestMetadata>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    manifest::parse_metadata(&text)
        .map(Some)
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn write_load_order(
    runtime_dir: &Path,
    identity: &identity::BuildIdentity,
    output: Option<&Path>,
) -> Result<(), String> {
    let entries = fs::read_dir(runtime_dir)
        .map_err(|error| format!("cannot read {}: {error}", runtime_dir.display()))?;

    let suffix = format!(
        ".{}.{}.RurealLoad.json",
        identity.configuration,
        identity.target_type.as_deref().ok_or("missing UE target type")?
    );
    let mut modules = Vec::new();
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !file_name.ends_with(&suffix) {
            continue;
        }

        let text = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let metadata = manifest::parse_metadata(&text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !metadata.belongs_to(identity) {
            return Err(format!("{}: incompatible UE target identity", path.display()));
        }
        let name =
            metadata.name.ok_or_else(|| format!("{}: missing module name", path.display()))?;
        let library =
            metadata.library.ok_or_else(|| format!("{}: missing library", path.display()))?;
        if !is_valid_module_name(&name)
            || file_name != format!("{name}{suffix}")
            || library.contains(['/', '\\', ':'])
            || !runtime_dir.join(&library).is_file()
        {
            return Err(format!("invalid module name or missing library in {}", path.display()));
        }
        modules.push(LoadOrderEntry {
            name,
            library,
            priority: metadata.priority,
            unloadable: metadata.unloadable.unwrap_or(true),
            manifest: file_name.to_string(),
            dependencies: metadata.dependencies,
        });
    }

    if modules.is_empty() {
        return Err(format!("no matching *{suffix} in {}", runtime_dir.display()));
    }
    let ordered = manifest::build_load_order(modules)?;
    let rendered = manifest::render_load_order(&identity.platform, &ordered)?;
    let path = output.map_or_else(|| runtime_dir.join("RurealLoadOrder.json"), Path::to_path_buf);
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
        "LinuxArm64" => Ok("LinuxArm64"),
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
