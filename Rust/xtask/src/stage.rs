//! 投放（stage）与监视（watch）命令。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use crate::options::{DEFAULT_PACKAGE, StageOptions};
use crate::project::find_project_root;

pub(crate) const MANIFEST_SCHEMA_VERSION: u32 = 1;

pub(crate) fn stage(options: &StageOptions) -> Result<(), String> {
    let project_root = match &options.project_root {
        Some(root) => root.clone(),
        None => find_project_root().ok_or(
            "could not locate a project root containing a *.uproject file (pass --project)",
        )?,
    };

    let package = match &options.manifest {
        Some(manifest) if options.package == DEFAULT_PACKAGE => {
            manifest_package_name(manifest).unwrap_or_else(|| options.package.clone())
        }
        _ => options.package.clone(),
    };

    let mut build = Command::new("cargo");
    build.arg("build");
    match &options.manifest {
        Some(manifest) => {
            if !manifest.is_file() {
                return Err(format!("crate manifest not found: {}", manifest.display()));
            }
            build.arg("--manifest-path").arg(manifest);
        }
        None => {
            let rust_workspace = project_root.join("Rust").join("Cargo.toml");
            if !rust_workspace.is_file() {
                return Err(format!("Rust workspace not found: {}", rust_workspace.display()));
            }
            build.arg("--manifest-path").arg(&rust_workspace);
        }
    }
    build.arg("--package").arg(&package);
    let release = options.release();
    if release {
        build.arg("--release");
    }
    if options.offline {
        build.arg("--offline");
    }
    if let Some(features) = &options.features {
        build.arg("--features").arg(features);
    }
    // 脚本 crate 通过该环境变量分支处理仅编辑器行为，
    // 与 Unreal 目标中的 WITH_EDITOR 宏定义保持一致。
    build.env(
        "RUREAL_WITH_EDITOR",
        if options.editor() {
            "1"
        } else {
            "0"
        },
    );

    let status = build.status().map_err(|error| format!("failed to run cargo: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build failed with status {status}"));
    }

    let profile = if release {
        "release"
    } else {
        "debug"
    };
    let library_name = library_file_name(&package);
    let built_library =
        find_built_library(&project_root, options.manifest.as_deref(), profile, &library_name)?;

    let platform = ue_platform()?;
    let runtime_dir = project_root.join("Binaries").join("Rust").join(platform);
    fs::create_dir_all(&runtime_dir)
        .map_err(|error| format!("failed to create {}: {error}", runtime_dir.display()))?;

    let staged_file_name = if options.versioned {
        versioned_library_name(&library_name)
    } else {
        library_name.clone()
    };
    let staged_library = runtime_dir.join(&staged_file_name);
    fs::copy(&built_library, &staged_library).map_err(|error| {
        format!(
            "failed to copy {} to {}: {error}",
            built_library.display(),
            staged_library.display()
        )
    })?;

    if options.versioned {
        prune_versioned_libraries(&runtime_dir, &library_name, 3);
    }

    let manifest_path = runtime_dir.join(format!("{}.RurealLoad.json", package));

    // 未显式指定依赖/不可卸载语义时，保留旧清单元数据，避免热重载或 UBT 重建
    // 在没有携带参数的情况下把已有配置清空。
    let mut dependencies = options.dependencies.clone();
    let mut unloadable = options.unloadable_override.unwrap_or(true);
    if let Ok(existing) = fs::read_to_string(&manifest_path) {
        if let Ok(serde_json::Value::Object(root)) =
            serde_json::from_str::<serde_json::Value>(&existing)
        {
            if options.dependencies.is_empty() {
                if let Some(items) = root.get("dependencies").and_then(|value| value.as_array()) {
                    dependencies = items
                        .iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .filter(|value| !value.is_empty())
                        .collect();
                }
            }
            if options.unloadable_override.is_none() {
                unloadable =
                    root.get("unloadable").and_then(|value| value.as_bool()).unwrap_or(true);
            }
        }
    }

    for dependency in &dependencies {
        if !is_valid_module_name(dependency) {
            return Err(format!("invalid dependency name: {dependency}"));
        }
    }
    let dependencies = dependencies
        .iter()
        .map(|dependency| format!("\"{}\"", json_escape(dependency)))
        .collect::<Vec<_>>()
        .join(", ");
    let manifest = format!(
        "{{\n  \"schemaVersion\": {MANIFEST_SCHEMA_VERSION},\n  \"name\": \"{}\",\n  \"library\": \"{}\",\n  \"priority\": 100,\n  \"unloadable\": {},\n  \"dependencies\": [{}]\n}}\n",
        json_escape(&package),
        json_escape(&staged_file_name),
        if unloadable {
            "true"
        } else {
            "false"
        },
        dependencies
    );
    fs::write(&manifest_path, manifest)
        .map_err(|error| format!("failed to write {}: {error}", manifest_path.display()))?;

    println!("staged {} -> {}", package, staged_library.display());
    println!("manifest -> {}", manifest_path.display());
    Ok(())
}

pub(crate) fn watch(options: &StageOptions) -> Result<(), String> {
    let project_root = match &options.project_root {
        Some(root) => root.clone(),
        None => find_project_root().ok_or(
            "could not locate a project root containing a *.uproject file (pass --project)",
        )?,
    };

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

pub(crate) fn latest_source_timestamp(project_root: &Path) -> Result<SystemTime, String> {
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

pub(crate) fn scan_source_tree(directory: &Path, latest: &mut SystemTime) {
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

pub(crate) fn find_built_library(
    project_root: &Path,
    manifest: Option<&Path>,
    profile: &str,
    library_name: &str,
) -> Result<PathBuf, String> {
    let mut candidates =
        vec![project_root.join("Rust").join("target").join(profile).join(library_name)];

    if let Some(manifest) = manifest
        && let Some(crate_dir) = manifest.parent()
    {
        candidates.push(crate_dir.join("target").join(profile).join(library_name));
        if let Some(parent) = crate_dir.parent() {
            candidates.push(parent.join("target").join(profile).join(library_name));
        }
        if let Some(grandparent) = crate_dir.parent().and_then(Path::parent) {
            candidates.push(grandparent.join("target").join(profile).join(library_name));
        }
    }

    candidates.iter().find(|candidate| candidate.is_file()).cloned().ok_or_else(|| {
        let searched = candidates
            .iter()
            .map(|candidate| candidate.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        format!("built library not found; searched: {searched}")
    })
}

pub(crate) fn manifest_package_name(manifest: &Path) -> Option<String> {
    let contents = fs::read_to_string(manifest).ok()?;
    contents.lines().find_map(|line| {
        let line = line.trim();
        let value = line.strip_prefix("name")?;
        let value = value.trim_start().strip_prefix('=')?.trim();
        let value = value.strip_prefix('"')?;
        value.split('"').next().map(str::to_string)
    })
}

pub(crate) fn versioned_library_name(library_name: &str) -> String {
    let path = Path::new(library_name);
    let stem = path.file_stem().and_then(|value| value.to_str()).unwrap_or(library_name);
    let extension = path.extension().and_then(|value| value.to_str()).unwrap_or("");
    let tag = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);

    if extension.is_empty() {
        format!("{stem}-{tag}")
    } else {
        format!("{stem}-{tag}.{extension}")
    }
}

pub(crate) fn prune_versioned_libraries(directory: &Path, library_name: &str, keep: usize) {
    let stem =
        Path::new(library_name).file_stem().and_then(|value| value.to_str()).unwrap_or_default();
    let prefix = format!("{stem}-");
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    let mut staged: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix) && name != library_name)
        })
        .collect();
    staged.sort();

    if staged.len() <= keep {
        return;
    }

    for path in staged.iter().take(staged.len() - keep) {
        let _ = fs::remove_file(path);
    }
}

fn is_valid_module_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            other => escaped.push(other),
        }
    }
    escaped
}

pub(crate) fn library_file_name(package: &str) -> String {
    let lib_name = package.replace('-', "_");
    if cfg!(target_os = "windows") {
        format!("{lib_name}.dll")
    } else if cfg!(target_os = "macos") {
        format!("lib{lib_name}.dylib")
    } else {
        format!("lib{lib_name}.so")
    }
}

pub(crate) fn ue_platform() -> Result<&'static str, String> {
    if cfg!(target_os = "windows") {
        if cfg!(target_arch = "x86_64") {
            Ok("Win64")
        } else {
            Err("unsupported Windows architecture; expected x86_64".to_string())
        }
    } else if cfg!(target_os = "macos") {
        Ok("Mac")
    } else if cfg!(target_os = "linux") {
        Ok("Linux")
    } else {
        Err("unsupported host platform".to_string())
    }
}
