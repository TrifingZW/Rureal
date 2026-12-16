//! UBT 目标收据修补。
//!
//! UE 5.8 的 PostBuild 脚本和 TargetMetadata.json 同目录；后者指向本次构建
//! 唯一的 `.target`。前者的输入用绝对路径和数值枚举，最终收据用变量和枚举名。
//! 不枚举其它目标，也不从相邻收据的修改时间猜测架构。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::atomic;
use crate::identity::{self, BuildIdentity};
use crate::options::StageOptions;

pub struct ReceiptUpdate<'a> {
    pub project_root: &'a Path,
    pub identity: &'a BuildIdentity,
    pub package: &'a str,
    pub manifest_file: &'a str,
    pub library_file: &'a str,
}

fn read(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read target receipt {}: {error}", path.display()))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("invalid target receipt {}: {error}", path.display()))
}

fn metadata_arch(root: &Value) -> Result<&'static str, String> {
    let arches = root
        .pointer("/Receipt/Architectures/Architectures")
        .and_then(Value::as_array)
        .ok_or("missing Receipt.Architectures.Architectures")?;
    let [arch] = arches.as_slice() else {
        return Err(
            "Rureal requires a single UE architecture; specify -Architecture=x64 or arm64".into()
        );
    };
    identity::normalize_arch(arch.as_str().ok_or("invalid UE architecture")?)
}

/// 仅将 UBT 实际生成的架构补入选项；调用方的显式值必须一致。
pub(crate) fn bind_ubt_architecture(options: &mut StageOptions) -> Result<(), String> {
    if let Some(path) = &options.ubt_metadata {
        let arch = metadata_arch(&read(path)?)?;
        if let Some(value) = &options.architecture
            && identity::normalize_arch(value)? != arch
        {
            return Err(format!("--architecture {value} conflicts with UBT {arch}"));
        }
        options.architecture = Some(arch.to_owned());
    }
    Ok(())
}

/// 与 UE 5.8 TargetReceipt.GetDefaultPath 对齐。非 x64 的 Win64 即使是
/// Development 也附带平台、配置与紧邻配置的架构后缀。
pub fn receipt_paths(project_root: &Path, identity: &BuildIdentity) -> Vec<PathBuf> {
    let Some(target) = identity.target_name.as_deref() else {
        return Vec::new();
    };
    let platform = &identity.platform;
    let configuration = &identity.configuration;
    let arch = identity.ue_arch();
    let suffix = if platform == "Win64" && arch != "x64" {
        arch
    } else {
        ""
    };
    let file = if configuration == "Development" && suffix.is_empty() {
        format!("{target}.target")
    } else {
        format!("{target}-{platform}-{configuration}{suffix}.target")
    };
    let mut paths = vec![project_root.join("Binaries").join(platform).join(file)];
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

fn same_file(left: &Path, right: &Path) -> bool {
    matches!((left.canonicalize(), right.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// 先检查两份身份，再做任何投放。手动构建可以没有 UBT 收据，但绝不能改写错误的目标。
pub(crate) fn bind_receipts(
    project_root: &Path,
    identity: &mut BuildIdentity,
    metadata: Option<&Path>,
) -> Result<(), String> {
    let paths = receipt_paths(project_root, identity);
    let [target_path, metadata_path] = paths.as_slice() else {
        return Err("target name is required to bind UBT receipts".into());
    };
    if let Some(path) = metadata
        && (!same_file(path, metadata_path) || !target_path.is_file())
    {
        return Err(format!(
            "expected UBT metadata {} and receipt {}",
            metadata_path.display(),
            target_path.display()
        ));
    }
    if !target_path.is_file() && !metadata_path.is_file() && metadata.is_none() {
        return Ok(());
    }
    let target = read(target_path)?;
    validate(&target, identity, false).map_err(|e| format!("{}: {e}", target_path.display()))?;
    if let Some(build_id) =
        target.pointer("/Version/BuildId").and_then(Value::as_str).filter(|id| !id.is_empty())
    {
        if identity.ue_build_id.as_deref().is_some_and(|expected| expected != build_id) {
            return Err(format!("UE build id conflicts with {}", target_path.display()));
        }
        identity.ue_build_id = Some(build_id.to_owned());
    } else if metadata.is_some() {
        return Err(format!("missing Version.BuildId in {}", target_path.display()));
    }
    if metadata_path.is_file() {
        let root = read(metadata_path)?;
        validate(&root, identity, true).map_err(|e| format!("{}: {e}", metadata_path.display()))?;
        if !root["ReceiptFile"].as_str().is_some_and(|path| same_file(Path::new(path), target_path))
        {
            return Err(format!(
                "{} does not point to {}",
                metadata_path.display(),
                target_path.display()
            ));
        }
    }
    Ok(())
}

fn validate(root: &Value, identity: &BuildIdentity, metadata: bool) -> Result<(), String> {
    let data = if metadata {
        &root["Receipt"]
    } else {
        root
    };
    let arch = if metadata {
        metadata_arch(root)?
    } else {
        identity::normalize_arch(data["Architecture"].as_str().ok_or("missing Architecture")?)?
    };
    // WriteMetadataMode 使用 System.Text.Json；TargetType 没有 JsonStringEnumConverter。
    let target_type = if metadata && data["TargetType"].is_number() {
        match data["TargetType"].as_u64() {
            Some(0) => Some("Game"),
            Some(1) => Some("Editor"),
            Some(2) => Some("Client"),
            Some(3) => Some("Server"),
            _ => None,
        }
    } else {
        data["TargetType"].as_str()
    };
    if arch != identity.arch
        || target_type != identity.target_type.as_deref()
        || data["TargetName"].as_str() != identity.target_name.as_deref()
        || data["Platform"].as_str() != Some(identity.platform.as_str())
        || data["Configuration"].as_str() != Some(identity.configuration.as_str())
    {
        return Err("UBT receipt identity mismatch".into());
    }
    if !data["RuntimeDependencies"].is_array() {
        return Err("missing RuntimeDependencies array".into());
    }
    Ok(())
}

/// 先准备全部更新，再按元数据、最终收据顺序原子替换。无变化时不改变 mtime。
pub fn update(update: &ReceiptUpdate<'_>) -> Result<usize, String> {
    let mut pending = Vec::new();
    for path in receipt_paths(update.project_root, update.identity).into_iter().rev() {
        if !path.try_exists().map_err(|error| error.to_string())? {
            continue;
        }
        let mut root = read(&path)?;
        let metadata = path.ends_with("TargetMetadata.json");
        validate(&root, update.identity, metadata)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let receipt = if metadata {
            &mut root["Receipt"]
        } else {
            &mut root
        };
        patch_dependencies(receipt, update, metadata)?;
        let mut rendered = serde_json::to_string_pretty(&root)
            .map_err(|error| format!("cannot render target receipt {}: {error}", path.display()))?;
        rendered.push('\n');
        pending.push((path, rendered));
    }
    let mut updated = 0;
    for (path, rendered) in pending {
        if atomic::write_if_changed(&path, rendered.as_bytes())? == atomic::WriteOutcome::Changed {
            updated += 1;
        }
    }
    Ok(updated)
}

/// 从目标收据中移除指定模块的运行时依赖条目（清单与动态库）。
pub fn remove_packages(
    project_root: &Path,
    identity: &BuildIdentity,
    packages: &[String],
) -> Result<usize, String> {
    if packages.is_empty() {
        return Ok(0);
    }
    let mut pending = Vec::new();
    for path in receipt_paths(project_root, identity).into_iter().rev() {
        if !path.try_exists().map_err(|error| error.to_string())? {
            continue;
        }
        let mut root = read(&path)?;
        let metadata = path.ends_with("TargetMetadata.json");
        validate(&root, identity, metadata).map_err(|e| format!("{}: {e}", path.display()))?;
        let receipt = if metadata {
            &mut root["Receipt"]
        } else {
            &mut root
        };
        if !strip_package_dependencies(receipt, packages)? {
            continue;
        }
        let mut rendered = serde_json::to_string_pretty(&root)
            .map_err(|error| format!("cannot render target receipt {}: {error}", path.display()))?;
        rendered.push('\n');
        pending.push((path, rendered));
    }
    let mut updated = 0;
    for (path, rendered) in pending {
        if atomic::write_if_changed(&path, rendered.as_bytes())? == atomic::WriteOutcome::Changed {
            updated += 1;
        }
    }
    Ok(updated)
}

fn strip_package_dependencies(receipt: &mut Value, packages: &[String]) -> Result<bool, String> {
    let dependencies = receipt
        .get_mut("RuntimeDependencies")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| "target receipt has no RuntimeDependencies array".to_string())?;
    let before = dependencies.len();
    dependencies.retain(|entry| {
        entry.get("Path").and_then(Value::as_str).is_none_or(|path| {
            !packages.iter().any(|package| is_package_runtime_file(path, package))
        })
    });
    Ok(dependencies.len() != before)
}

fn patch_dependencies(
    receipt: &mut Value,
    update: &ReceiptUpdate<'_>,
    metadata: bool,
) -> Result<(), String> {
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

    let runtime = update.identity.runtime_relative();
    for file in [update.manifest_file, update.library_file] {
        dependencies.push(if metadata {
            // FileReferenceJsonConverter 读取绝对路径；StagedFileType.NonUFS = 1。
            json!({"Path": update.project_root.join(&runtime).join(file), "Type": 1})
        } else {
            json!({"Path": format!("$(ProjectDir)/{runtime}/{file}"), "Type": "NonUFS"})
        });
    }
    Ok(())
}

/// 匹配 `<package>.RurealLoad.json`、`<package>.<identity>.RurealLoad.json`、
/// 以及按 Cargo 规则规范化后的 DLL、dylib 和 so（包括 16 位内容哈希）。
fn is_package_runtime_file(path: &str, package: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let Some(index) = normalized.rfind("/Binaries/Rust/") else {
        return false;
    };
    let parts: Vec<_> = normalized[index + "/Binaries/Rust/".len()..].split('/').collect();
    let (platform, name) = match parts.as_slice() {
        [platform, name] | [platform, "arm64", name] => (*platform, *name),
        _ => return false,
    };
    if !matches!(platform, "Win64" | "Mac" | "Linux" | "LinuxArm64") {
        return false;
    }
    if let Some(rest) = name.strip_prefix(package).and_then(|rest| rest.strip_prefix('.'))
        && (rest == "RurealLoad.json" || rest.ends_with(".RurealLoad.json"))
    {
        return true;
    }
    let library = crate::stage::library_file_name_for(platform, package);
    let Some((stem, ext)) = library.rsplit_once('.') else {
        return false;
    };
    name == library
        || name
            .strip_prefix(stem)
            .and_then(|rest| rest.strip_prefix('-'))
            .and_then(|rest| rest.strip_suffix(&format!(".{ext}")))
            .is_some_and(|hash| hash.len() == 16 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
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
    fn arm64_receipts_and_unix_names_do_not_alias_neighbors() {
        let mut value = identity();
        value.target_name = Some("ExampleServer".into());
        value.target_type = Some("Server".into());
        value.arch = "arm64".into();
        value.configuration = "Development".into();
        let paths = receipt_paths(Path::new("fixture"), &value);
        assert!(paths[0].ends_with("Win64/ExampleServer-Win64-Developmentarm64.target"));
        assert!(paths[1].ends_with("Win64/arm64/ExampleServer/Development/TargetMetadata.json"));
        for (platform, extension) in [("Mac/arm64", "dylib"), ("LinuxArm64", "so")] {
            let prefix = format!("$(ProjectDir)/Binaries/Rust/{platform}/libsample_mod");
            assert!(is_package_runtime_file(
                &format!("{prefix}-0123456789abcdef.{extension}"),
                "sample-mod"
            ));
            assert!(is_package_runtime_file(&format!("{prefix}.{extension}"), "sample-mod"));
            assert!(!is_package_runtime_file(&format!("{prefix}_extra.{extension}"), "sample-mod"));
        }
    }

    #[test]
    fn metadata_uses_native_enums_and_refuses_multiarch_or_wrong_role() {
        let mut metadata = json!({ "Receipt": {
            "Architectures": { "Architectures": ["x64"] }, "TargetType": 0,
            "Platform": "Win64", "Configuration": "Shipping", "TargetName": "RurealTemplate",
            "RuntimeDependencies": []
        }});
        validate(&metadata, &identity(), true).expect("UE 5.8 metadata");
        metadata["Receipt"]["TargetType"] = json!(2);
        assert!(validate(&metadata, &identity(), true).is_err());
        metadata["Receipt"]["Architectures"]["Architectures"] = json!(["x64", "arm64"]);
        assert!(metadata_arch(&metadata).is_err());
    }

    #[test]
    fn removing_packages_strips_only_the_requested_module_files() {
        let mut root = json!({
            "RuntimeDependencies": [
                {"Path": "$(ProjectDir)/Binaries/Rust/Win64/rureal_template-0123456789abcdef.dll", "Type": "NonUFS"},
                {"Path": "$(ProjectDir)/Binaries/Rust/Win64/rureal_template.RurealLoad.json", "Type": "NonUFS"},
                {"Path": "$(ProjectDir)/Binaries/Rust/Win64/removed-0123456789abcdef.dll", "Type": "NonUFS"},
                {"Path": "$(ProjectDir)/Binaries/Rust/Win64/removed.Development.Editor.RurealLoad.json", "Type": "NonUFS"},
            ]
        });
        let packages = vec!["removed".to_string()];
        assert!(strip_package_dependencies(&mut root, &packages).expect("strip"));
        let dependencies = root["RuntimeDependencies"].as_array().expect("array");
        assert_eq!(dependencies.len(), 2);
        assert!(dependencies.iter().all(|entry| {
            let path = entry["Path"].as_str().unwrap_or_default();
            !path.contains("removed")
        }));
        assert!(!strip_package_dependencies(&mut root, &packages).expect("no-op"));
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
        patch_dependencies(&mut root, &update, false).expect("patch");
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
