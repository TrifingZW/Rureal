//! 反射生成命令。
//!
//! 生成并校验目标级 Cargo 工作区（`Intermediate/Rureal/Bindings`）与 C++ 胶水。
//! P6 已移除旧单文件 `generated.rs` 镜像入口。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::bindings;
use crate::identity;
use crate::options::StageOptions;
use crate::project::find_project_root;

pub fn generate(arguments: Vec<String>) -> Result<(), String> {
    let mut project_root: Option<PathBuf> = None;
    let mut output_dir: Option<PathBuf> = None;
    let mut selection_arguments = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--project" => {
                project_root =
                    Some(PathBuf::from(take_value(&arguments, &mut index, "--project")?));
            }
            "--workspace" => {}
            "--legacy" => {
                return Err(
                    "--legacy was removed in P6; generate always writes the target bindings workspace"
                        .to_string(),
                );
            }
            "--output" => {
                output_dir = Some(PathBuf::from(take_value(&arguments, &mut index, "--output")?));
            }
            flag @ ("--target" | "--target-type" | "--configuration" | "--platform"
            | "--architecture" | "--arch" | "--target-triple" | "--schema-hash"
            | "--ubt-metadata" | "--ue-build-id") => {
                selection_arguments.push(flag.to_string());
                if let Some(value) = arguments.get(index + 1) {
                    selection_arguments.push(value.clone());
                    index += 1;
                }
            }
            flag @ ("--editor" | "--release") => selection_arguments.push(flag.to_string()),
            other => eprintln!("warning: ignoring unknown argument '{other}'"),
        }
        index += 1;
    }

    let project_root = match project_root {
        Some(root) => root,
        None => find_project_root().ok_or(
            "could not locate a project root containing a *.uproject file (pass --project)",
        )?,
    };

    // 生成工作区是唯一受支持的生成入口：未显式选择目标时与开发目标默认 Editor 对齐。
    if !selection_arguments.iter().any(|argument| {
        matches!(
            argument.as_str(),
            "--target" | "--target-type" | "--editor" | "--target-triple" | "--ubt-metadata"
        )
    }) {
        selection_arguments.push("--editor".into());
    }
    let mut selection = StageOptions::parse(selection_arguments)?;
    crate::receipt::bind_ubt_architecture(&mut selection)?;
    let identity = bindings::complete_identity(&selection, &project_root, "bindings")?;
    let reflection_dir = bindings::resolve_reflection_dir(&project_root, &identity)?;
    let schema = identity::collect_schema(&reflection_dir)?;
    identity::verify_corpus_identity(&reflection_dir, &identity, &schema)?;
    if let Some(expected) = &selection.schema_hash {
        identity::verify_schema_hash(expected, &schema.hash)?;
    }
    let workspace_dir = match output_dir {
        Some(directory) => std::path::absolute(directory)
            .map_err(|error| format!("invalid workspace output path: {error}"))?,
        None => bindings::default_workspace_dir(&project_root),
    };
    let extensions = sdk_workspace_extensions(&reflection_dir, &workspace_dir)?;
    let report = rureal_codegen::generate_workspace(&reflection_dir, &workspace_dir, &extensions)?;
    bindings::verify_workspace_prepared(
        &workspace_dir,
        &identity,
        &schema,
        Some(&report.abi_fingerprint),
    )?;
    for input in &report.inputs {
        println!("input  {input}");
    }
    println!(
        "generated workspace: {} package(s), {} module(s), {} type(s), {} file(s) -> {}",
        report.packages.len(),
        report.modules.len(),
        report.types.len(),
        report.files.len(),
        workspace_dir.display()
    );
    println!("ABI fingerprint {}", report.abi_fingerprint);
    if report.changed {
        println!("content changed");
    } else {
        println!("content unchanged");
    }
    Ok(())
}

/// 按本次 UHT 模块清单接入 SDK 手写引擎模块（math、fastpath 与 plane）。
/// 旧版反射快照或缺少对应模块的合成快照不会添加扩展。
fn sdk_workspace_extensions(
    reflection_dir: &Path,
    workspace_dir: &Path,
) -> Result<Vec<rureal_codegen::WorkspaceExtension>, String> {
    let manifest_path = reflection_dir.join("RurealModules.json");
    let text = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("cannot read {}: {error}", manifest_path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("{}: invalid JSON: {error}", manifest_path.display()))?;
    let modules: BTreeSet<String> = value
        .get("modules")
        .and_then(serde_json::Value::as_array)
        .map(|modules| {
            modules
                .iter()
                .filter_map(|module| module.get("name").and_then(serde_json::Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let sdk_src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("crates")
        .join("rureal-engine")
        .join("src");
    let engine_src = workspace_dir.join("engine").join("src");
    let mut extensions = Vec::new();
    if modules.contains("CoreUObject") {
        let path = relative_path_between(&engine_src, &sdk_src.join("math.rs"))?;
        extensions.push(rureal_codegen::WorkspaceExtension::new("CoreUObject", "math", path));
        // FPlane 属于 RUNTIME_VALUE_STRUCTS：生成定义刻意不实现 RurealValue，
        // 由 SDK plane.rs 补齐该方法、StructSync 与结构体反射元数据。
        let plane_path = relative_path_between(&engine_src, &sdk_src.join("plane.rs"))?;
        extensions.push(
            rureal_codegen::WorkspaceExtension::new("CoreUObject", "plane_ext", plane_path)
                .provides("/Script/CoreUObject.Plane", "inherent:new")
                .provides("/Script/CoreUObject.Plane", "inherent:normal")
                .provides("/Script/CoreUObject.Plane", "trait:StructSync")
                .provides("/Script/CoreUObject.Plane", "trait:RurealValue")
                .provides("/Script/CoreUObject.Plane", "trait:ScriptStructInfo"),
        );
    }
    if modules.contains("Engine") {
        let path = relative_path_between(&engine_src, &sdk_src.join("hit_result.rs"))?;
        extensions.push(
            rureal_codegen::WorkspaceExtension::new("Engine", "hit_result", path)
                .owns("/Script/Engine.HitResult")
                .owns("/Script/Engine.LatentActionInfo")
                .owns("/Script/Engine.ETraceTypeQuery")
                .depends_on("/Script/CoreUObject.Vector")
                .provides("/Script/Engine.HitResult", "inherent:is_blocking")
                .provides("/Script/Engine.HitResult", "inherent:impact_point")
                .provides("/Script/Engine.HitResult", "inherent:normal")
                .provides("/Script/Engine.HitResult", "inherent:has_actor")
                .provides("/Script/Engine.HitResult", "trait:StructSync")
                .provides("/Script/Engine.HitResult", "trait:RurealValue")
                .provides("/Script/Engine.HitResult", "trait:ScriptStructInfo")
                .provides("/Script/Engine.HitResult", "trait:ScriptTypeMeta")
                .provides("/Script/Engine.LatentActionInfo", "trait:StructSync")
                .provides("/Script/Engine.LatentActionInfo", "trait:RurealValue")
                .provides("/Script/Engine.LatentActionInfo", "trait:ScriptStructInfo")
                .provides("/Script/Engine.LatentActionInfo", "trait:ScriptTypeMeta")
                .provides("/Script/Engine.ETraceTypeQuery", "inherent:new")
                .provides("/Script/Engine.ETraceTypeQuery", "inherent:index")
                .provides("/Script/Engine.ETraceTypeQuery", "inherent:from_raw")
                .provides("/Script/Engine.ETraceTypeQuery", "inherent:raw")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ScriptTypeMeta")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ScriptType")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ScriptFfi")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ToScript")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:FromScript")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ScriptArg")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ScriptReturn")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ScriptFrameValue")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ScriptEnum")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:RurealValue")
                .provides("/Script/Engine.ETraceTypeQuery", "trait:ToOwnedScriptValue"),
        );
    }
    if modules.contains("EnhancedInput") {
        let path = relative_path_between(&engine_src, &sdk_src.join("input.rs"))?;
        extensions.push(
            rureal_codegen::WorkspaceExtension::new("EnhancedInput", "input", path)
                .owns("/Script/EnhancedInput.EInputActionValueType")
                .owns("/Script/EnhancedInput.InputActionValue")
                .depends_on("/Script/CoreUObject.Vector")
                .provides("/Script/EnhancedInput.EInputActionValueType", "inherent:from_i32")
                .provides("/Script/EnhancedInput.EInputActionValueType", "inherent:raw")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ScriptTypeMeta")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ScriptType")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ScriptFfi")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ToScript")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:FromScript")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ScriptArg")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ScriptReturn")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ScriptFrameValue")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ScriptEnum")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:RurealValue")
                .provides("/Script/EnhancedInput.EInputActionValueType", "trait:ToOwnedScriptValue")
                .provides("/Script/EnhancedInput.InputActionValue", "inherent:boolean")
                .provides("/Script/EnhancedInput.InputActionValue", "inherent:axis1d")
                .provides("/Script/EnhancedInput.InputActionValue", "inherent:axis2d")
                .provides("/Script/EnhancedInput.InputActionValue", "inherent:axis3d")
                .provides("/Script/EnhancedInput.InputActionValue", "trait:StructSync")
                .provides("/Script/EnhancedInput.InputActionValue", "trait:RurealValue")
                .provides("/Script/EnhancedInput.InputActionValue", "trait:ScriptStructInfo")
                .provides("/Script/EnhancedInput.InputActionValue", "trait:ScriptTypeMeta"),
        );
    }
    if modules.contains("CoreUObject") {
        let path = relative_path_between(&engine_src, &sdk_src.join("transform.rs"))?;
        extensions.push(
            rureal_codegen::WorkspaceExtension::new("CoreUObject", "transform", path)
                .owns("/Script/CoreUObject.Transform")
                .depends_on("/Script/CoreUObject.Quat")
                .depends_on("/Script/CoreUObject.Vector")
                .provides("/Script/CoreUObject.Transform", "inherent:identity")
                .provides("/Script/CoreUObject.Transform", "inherent:new")
                .provides("/Script/CoreUObject.Transform", "trait:StructSync")
                .provides("/Script/CoreUObject.Transform", "trait:RurealValue")
                .provides("/Script/CoreUObject.Transform", "trait:ScriptStructInfo")
                .provides("/Script/CoreUObject.Transform", "trait:ScriptTypeMeta"),
        );
    }
    if let Some(module) = ["Engine", "CoreUObject", "EnhancedInput"]
        .into_iter()
        .find(|module| modules.contains(*module))
    {
        let path = relative_path_between(&engine_src, &sdk_src.join("test_support.rs"))?;
        extensions.push(
            rureal_codegen::WorkspaceExtension::new(module, "test_support", path)
                .test_only()
                .crate_root(),
        );
    }
    if modules.contains("Engine") || modules.contains("CoreUObject") {
        let module = if modules.contains("Engine") {
            "Engine"
        } else {
            "CoreUObject"
        };
        let path = relative_path_between(&engine_src, &sdk_src.join("fastpath.rs"))?;
        extensions.push(
            rureal_codegen::WorkspaceExtension::new(module, "fastpath", path).facade_export(),
        );
    }
    Ok(extensions)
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

fn relative_path_between(from_dir: &Path, to: &Path) -> Result<String, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!(
            "rureal-p5-generate-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp root");
        path
    }

    #[test]
    fn sdk_extensions_follow_uht_module_manifest() {
        let root = temp_root("sdk-ext");
        let reflection = root.join("Reflection");
        let workspace = root.join("Workspace");
        fs::create_dir_all(&reflection).expect("create reflection");
        fs::write(
            reflection.join("RurealModules.json"),
            serde_json::json!({
                "modules": [
                    { "name": "CoreUObject" },
                    { "name": "Engine" },
                    { "name": "ProbeMod" }
                ]
            })
            .to_string(),
        )
        .expect("write modules");
        let extensions = sdk_workspace_extensions(&reflection, &workspace).expect("sdk extensions");
        assert_eq!(extensions.len(), 6);
        let math = extensions.iter().find(|ext| ext.name == "math").expect("math");
        assert_eq!(math.module, "CoreUObject");
        assert!(!math.facade_reexport);
        assert!(math.path.ends_with("rureal-engine/src/math.rs"), "{}", math.path);
        let plane = extensions.iter().find(|ext| ext.name == "plane_ext").expect("plane");
        assert_eq!(plane.module, "CoreUObject");
        assert!(!plane.facade_reexport);
        assert!(plane.path.ends_with("rureal-engine/src/plane.rs"), "{}", plane.path);
        assert_eq!(plane.provided_slots.len(), 5);
        let transform = extensions.iter().find(|ext| ext.name == "transform").expect("transform");
        assert_eq!(transform.module, "CoreUObject");
        assert_eq!(transform.owns_type_paths, vec!["/Script/CoreUObject.Transform"]);
        assert!(transform.path.ends_with("rureal-engine/src/transform.rs"), "{}", transform.path);
        let hit_result =
            extensions.iter().find(|ext| ext.name == "hit_result").expect("hit_result");
        assert_eq!(hit_result.module, "Engine");
        assert_eq!(
            hit_result.owns_type_paths,
            vec![
                "/Script/Engine.HitResult",
                "/Script/Engine.LatentActionInfo",
                "/Script/Engine.ETraceTypeQuery"
            ]
        );
        assert!(
            hit_result.path.ends_with("rureal-engine/src/hit_result.rs"),
            "{}",
            hit_result.path
        );
        assert!(
            hit_result
                .provided_slots
                .iter()
                .any(|slot| slot.type_path == "/Script/Engine.ETraceTypeQuery"
                    && slot.slot == "inherent:from_raw")
        );
        let test_support =
            extensions.iter().find(|ext| ext.name == "test_support").expect("test_support");
        assert_eq!(test_support.module, "Engine");
        assert!(test_support.test_only);
        assert!(test_support.crate_root);
        assert!(test_support.owns_type_paths.is_empty());
        assert!(
            test_support.path.ends_with("rureal-engine/src/test_support.rs"),
            "{}",
            test_support.path
        );
        let fastpath = extensions.iter().find(|ext| ext.name == "fastpath").expect("fastpath");
        assert_eq!(fastpath.module, "Engine");
        assert!(fastpath.facade_reexport);
        assert!(fastpath.path.ends_with("rureal-engine/src/fastpath.rs"), "{}", fastpath.path);

        fs::write(
            reflection.join("RurealModules.json"),
            serde_json::json!({
                "modules": [
                    { "name": "EnhancedInput" },
                    { "name": "CoreUObject" }
                ]
            })
            .to_string(),
        )
        .expect("write modules");
        let extensions =
            sdk_workspace_extensions(&reflection, &workspace).expect("input extensions");
        let input = extensions.iter().find(|ext| ext.name == "input").expect("input");
        assert_eq!(input.module, "EnhancedInput");
        assert_eq!(
            input.owns_type_paths,
            vec![
                "/Script/EnhancedInput.EInputActionValueType",
                "/Script/EnhancedInput.InputActionValue"
            ]
        );
        assert!(input.provided_slots.iter().any(|slot| {
            slot.type_path == "/Script/EnhancedInput.EInputActionValueType"
                && slot.slot == "inherent:from_i32"
        }));
        assert!(!input.provided_slots.iter().any(|slot| {
            slot.type_path == "/Script/EnhancedInput.EInputActionValueType"
                && slot.slot == "inherent:from_raw"
        }));
        let test_support =
            extensions.iter().find(|ext| ext.name == "test_support").expect("test_support");
        assert_eq!(test_support.module, "CoreUObject");

        fs::write(
            reflection.join("RurealModules.json"),
            serde_json::json!({ "modules": [{ "name": "ProbeMod" }] }).to_string(),
        )
        .expect("write modules");
        let extensions =
            sdk_workspace_extensions(&reflection, &workspace).expect("no sdk extensions");
        assert!(extensions.is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
