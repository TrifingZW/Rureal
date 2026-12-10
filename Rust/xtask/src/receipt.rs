//! UBT 目标收据修补。
//!
//! `RuntimeDependencies` 通配符在 UBT 写收据时展开，而 Rust 库由 post-build
//! 投放才生成。投放完成后把当前模块的清单与库补进收据，并移除同一模块的
//! 旧版本条目，使打包阶段既不缺新文件，也不会引用已清理的旧文件。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::atomic;
use crate::identity::BuildIdentity;

pub struct ReceiptUpdate<'a> {
    pub project_root: &'a Path,
    pub identity: &'a BuildIdentity,
    pub package: &'a str,
    pub manifest_file: &'a str,
    pub library_file: &'a str,
}

/// 当前构建可能使用的收据路径；不存在的路径由调用方跳过。
pub fn receipt_paths(project_root: &Path, identity: &BuildIdentity) -> Vec<PathBuf> {
    let Some(target) = identity.target_name.as_deref() else {
        return Vec::new();
    };
    let platform = &identity.platform;
    let configuration = &identity.configuration;
    let target_type = identity.target_type.as_deref().unwrap_or("Game");

    let mut paths = Vec::new();
    let binaries = project_root.join("Binaries").join(platform);
    if target_type.eq_ignore_ascii_case("Editor") {
        paths.push(binaries.join(format!("{target}.target")));
    } else {
        if configuration.eq_ignore_ascii_case("Development") {
            paths.push(binaries.join(format!("{target}.target")));
        }
        paths.push(binaries.join(format!("{target}-{platform}-{configuration}.target")));
    }

    let arch = match identity.arch.as_str() {
        "x86_64" => "x64",
        "aarch64" | "arm64" => "arm64",
        other => other,
    };
    paths.push(
        project_root
            .join("Intermediate")
            .join("Build")
            .join(platform)
            .join(arch)
            .join(target)
            .join(configuration)
            .join("TargetMetadata.json"),
    );
    paths
}

/// 修补所有存在的收据；返回实际更新的文件数。
pub fn update(update: &ReceiptUpdate<'_>) -> Result<usize, String> {
    let mut updated = 0usize;
    for path in receipt_paths(update.project_root, update.identity) {
        if !path.exists() {
            continue;
        }
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read target receipt {}: {error}", path.display()))?;
        let mut root: Value = serde_json::from_str(&text)
            .map_err(|error| format!("invalid target receipt {}: {error}", path.display()))?;

        let receipt = root.get_mut("Receipt");
        if let Some(receipt) = receipt {
            patch_dependencies(receipt, update)?;
        } else {
            patch_dependencies(&mut root, update)?;
        }
        let mut rendered = serde_json::to_string_pretty(&root)
            .map_err(|error| format!("cannot render target receipt {}: {error}", path.display()))?;
        rendered.push('\n');
        if atomic::write_if_changed(&path, rendered.as_bytes())? == atomic::WriteOutcome::Changed {
            updated += 1;
        }
    }
    Ok(updated)
}

fn patch_dependencies(receipt: &mut Value, update: &ReceiptUpdate<'_>) -> Result<(), String> {
    let dependencies = receipt
        .get_mut("RuntimeDependencies")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| "target receipt has no RuntimeDependencies array".to_string())?;

    dependencies.retain(|entry| {
        entry
            .get("Path")
            .and_then(Value::as_str)
            .is_none_or(|path| !is_package_runtime_file(path, update.package))
    });

    let runtime = format!("$(ProjectDir)/Binaries/Rust/{}", update.identity.platform);
    dependencies.push(json!({
        "Path": format!("{runtime}/{}", update.manifest_file),
        "Type": "NonUFS",
    }));
    dependencies.push(json!({
        "Path": format!("{runtime}/{}", update.library_file),
        "Type": "NonUFS",
    }));
    Ok(())
}

/// 匹配 `<package>.RurealLoad.json`、`<package>.<identity>.RurealLoad.json`、
/// `<package>.dll` 与 `<package>-<content hash>.dll`。
fn is_package_runtime_file(path: &str, package: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let Some(index) = normalized.rfind("/Binaries/Rust/") else {
        return false;
    };
    let Some((_, name)) = normalized[index + "/Binaries/Rust/".len()..].split_once('/') else {
        return false;
    };

    if name == format!("{package}.dll") {
        return true;
    }
    if let Some(rest) = name.strip_prefix(package).and_then(|rest| rest.strip_prefix('-'))
        && let Some(hash) = rest.strip_suffix(".dll")
    {
        return hash.len() == 16 && hash.chars().all(|character| character.is_ascii_hexdigit());
    }
    if let Some(rest) = name.strip_prefix(package).and_then(|rest| rest.strip_prefix('.')) {
        return rest.ends_with("RurealLoad.json");
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> BuildIdentity {
        BuildIdentity {
            ue_build_id: None,
            platform: "Win64".to_string(),
            arch: "x86_64".to_string(),
            target_name: Some("RurealTemplate".to_string()),
            target_type: Some("Game".to_string()),
            configuration: "Shipping".to_string(),
            module: "rureal_template".to_string(),
            features: Vec::new(),
            schema_hash: None,
            profile: "release".to_string(),
            target_triple: None,
        }
    }

    #[test]
    fn package_runtime_files_are_recognized_without_matching_neighbors() {
        assert!(is_package_runtime_file(
            "$(ProjectDir)/Binaries/Rust/Win64/rureal_template.RurealLoad.json",
            "rureal_template"
        ));
        assert!(is_package_runtime_file(
            "$(ProjectDir)/Binaries/Rust/Win64/rureal_template.Shipping.Game.RurealLoad.json",
            "rureal_template"
        ));
        assert!(is_package_runtime_file(
            "$(ProjectDir)/Binaries/Rust/Win64/rureal_template-0123456789abcdef.dll",
            "rureal_template"
        ));
        assert!(is_package_runtime_file(
            "$(ProjectDir)/Binaries/Rust/Win64/rureal_template.dll",
            "rureal_template"
        ));
        assert!(!is_package_runtime_file(
            "$(ProjectDir)/Binaries/Rust/Win64/rureal_template_extra-0123456789abcdef.dll",
            "rureal_template"
        ));
        assert!(!is_package_runtime_file(
            "$(ProjectDir)/Binaries/Rust/Win64/rureal_template-other.dll",
            "rureal_template"
        ));
        assert!(!is_package_runtime_file(
            "$(ProjectDir)/Binaries/Win64/RurealTemplate.exe",
            "rureal_template"
        ));
    }

    #[test]
    fn receipt_paths_follow_editor_and_game_names() {
        let root = Path::new("D:/Project");
        let mut value = identity();
        value.target_type = Some("Editor".to_string());
        value.target_name = Some("RurealTemplateEditor".to_string());
        value.configuration = "Development".to_string();
        let paths = receipt_paths(root, &value);
        assert!(paths.contains(&root.join("Binaries/Win64/RurealTemplateEditor.target")));
        assert!(paths.contains(&root.join(
            "Intermediate/Build/Win64/x64/RurealTemplateEditor/Development/TargetMetadata.json"
        )));

        let value = identity();
        let paths = receipt_paths(root, &value);
        assert!(paths.contains(&root.join("Binaries/Win64/RurealTemplate-Win64-Shipping.target")));
    }

    #[test]
    fn patching_replaces_the_current_package_and_keeps_others() {
        let mut root = json!({
            "RuntimeDependencies": [
                {"Path": "$(ProjectDir)/Binaries/Rust/Win64/rureal_template-0123456789abcdef.dll", "Type": "NonUFS"},
                {"Path": "$(ProjectDir)/Binaries/Rust/Win64/rureal_template.RurealLoad.json", "Type": "NonUFS"},
                {"Path": "$(ProjectDir)/Binaries/Rust/Win64/other_module-0123456789abcdef.dll", "Type": "NonUFS"},
            ]
        });
        let identity = identity();
        let update = ReceiptUpdate {
            project_root: Path::new("D:/Project"),
            identity: &identity,
            package: "rureal_template",
            manifest_file: "rureal_template.Shipping.Game.RurealLoad.json",
            library_file: "rureal_template-fedcba9876543210.dll",
        };
        patch_dependencies(&mut root, &update).expect("patch");
        let dependencies = root["RuntimeDependencies"].as_array().expect("array");
        assert_eq!(dependencies.len(), 3);
        assert!(dependencies.iter().any(|entry| entry["Path"]
            == "$(ProjectDir)/Binaries/Rust/Win64/rureal_template.Shipping.Game.RurealLoad.json"));
        assert!(dependencies.iter().any(|entry| entry["Path"]
            == "$(ProjectDir)/Binaries/Rust/Win64/rureal_template-fedcba9876543210.dll"));
        assert!(dependencies.iter().any(|entry| entry["Path"]
            == "$(ProjectDir)/Binaries/Rust/Win64/other_module-0123456789abcdef.dll"));
    }
}
