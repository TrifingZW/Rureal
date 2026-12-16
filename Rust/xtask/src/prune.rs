//! 清理已从项目 `Rust/` 目录移除的受管脚本模块产物。

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::identity::BuildIdentity;
use crate::manifest;
use crate::stage::library_file_name_for;

/// 删除当前目标身份下已不存在于项目模块集合中的受管清单与动态库。
///
/// 外部/插件模块（未标记 `projectManaged`）、其他目标身份以及仍被其它清单
/// 引用的动态库都会保留。
pub fn prune_removed_project_modules(
    runtime_dir: &Path,
    identity: &BuildIdentity,
    active_modules: &BTreeSet<String>,
) -> Result<Vec<String>, String> {
    if !runtime_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut manifest_paths = Vec::new();
    let entries = fs::read_dir(runtime_dir)
        .map_err(|error| format!("cannot read {}: {error}", runtime_dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if !path.is_file() {
            continue;
        }
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".RurealLoad.json"))
        {
            manifest_paths.push(path);
        }
    }
    manifest_paths.sort();

    let mut parsed = Vec::new();
    for path in manifest_paths {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(metadata) = manifest::parse_metadata(&text) else {
            continue;
        };
        parsed.push((path, metadata));
    }

    let mut stale = Vec::new();
    let mut referenced_libraries = BTreeSet::new();
    for (path, metadata) in &parsed {
        let stale_managed = metadata.project_managed
            && metadata.belongs_to(identity)
            && metadata.name.as_ref().is_some_and(|name| !active_modules.contains(name));
        if stale_managed {
            if let Some(name) = &metadata.name {
                stale.push((name.clone(), path.clone(), metadata.library.clone()));
            }
        } else if let Some(library) = &metadata.library {
            referenced_libraries.insert(library.clone());
        }
    }
    if stale.is_empty() {
        return Ok(Vec::new());
    }

    let mut removed = BTreeSet::new();
    for (name, manifest_path, library) in stale {
        remove_file_if_exists(&manifest_path)?;
        removed.insert(name.clone());
        if let Some(library) = library.as_deref()
            && !referenced_libraries.contains(library)
            && is_safe_runtime_file(library)
        {
            remove_file_if_exists(&runtime_dir.join(library))?;
        }
        prune_module_libraries(runtime_dir, &identity.platform, &name, &referenced_libraries)?;
    }
    Ok(removed.into_iter().collect())
}

fn is_safe_runtime_file(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".."
}

fn remove_file_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("failed to remove {}: {error}", path.display())),
    }
}

fn prune_module_libraries(
    runtime_dir: &Path,
    platform: &str,
    module: &str,
    referenced_libraries: &BTreeSet<String>,
) -> Result<(), String> {
    let library = library_file_name_for(platform, module);
    let Some((stem, extension)) = library.rsplit_once('.') else {
        return Ok(());
    };
    let prefix = format!("{stem}-");
    let suffix = format!(".{extension}");
    let expected_hash_len = prefix.len() + 16 + suffix.len();

    let entries = fs::read_dir(runtime_dir)
        .map_err(|error| format!("cannot read {}: {error}", runtime_dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let versioned = name.starts_with(&prefix)
            && name.ends_with(&suffix)
            && name.len() == expected_hash_len
            && name[prefix.len()..prefix.len() + 16].bytes().all(|byte| byte.is_ascii_hexdigit());
        if (name == library || versioned) && !referenced_libraries.contains(name) {
            remove_file_if_exists(&path)?;
        }
    }
    Ok(())
}

/// 运行时目录已没有任何模块清单时，删除可能仍引用旧模块的加载顺序文件。
pub fn remove_unused_load_order(runtime_dir: &Path) -> Result<(), String> {
    if !runtime_dir.is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(runtime_dir)
        .map_err(|error| format!("cannot read {}: {error}", runtime_dir.display()))?;
    let has_manifest = entries.flatten().any(|entry| {
        let path = entry.path();
        path.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".RurealLoad.json"))
    });
    if !has_manifest {
        remove_file_if_exists(&runtime_dir.join("RurealLoadOrder.json"))?;
    }
    Ok(())
}

/// 移除 `Binaries/Rust` 下清理后变空的目录，供 PostBuild 判定是否仍需要运行。
pub fn remove_empty_runtime_dirs(project_root: &Path, runtime_dir: &Path) {
    let base = project_root.join("Binaries").join("Rust");
    let mut current = runtime_dir.to_path_buf();
    while current.starts_with(&base) {
        if fs::remove_dir(&current).is_err() {
            break;
        }
        if current == base {
            break;
        }
        let Some(parent) = current.parent() else {
            break;
        };
        current = parent.to_path_buf();
    }
}
