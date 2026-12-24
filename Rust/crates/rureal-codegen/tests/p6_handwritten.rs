//! P6 手写扩展迁移：metadata-only 结构体/枚举由手写源唯一拥有，
//! 生成定义与重复 trait impl 被抑制；`test_support` 仅 `cfg(test)`；
//! 原手写单元测试在生成工作区中保留并可运行。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::{WorkspaceExtension, generate_workspace};
use serde_json::{Value, json};

use common::{
    class, enum_type, enumeration, field, ordinary_function, param, property, scalar, snapshot,
    struct_type, structure, variant,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.0.join(path)
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch(label: &str) -> Scratch {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rureal-codegen-p6-handwritten")
        .join(format!(
            "{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
    fs::create_dir_all(&directory).expect("create scratch");
    Scratch(directory)
}

fn metadata_only_structure(name: &str, path: &str, fields: Vec<Value>) -> Value {
    let mut value = structure(name, path, fields);
    value["binding"] = json!({
        "status": "MetadataOnly",
        "reasonCode": "struct_mirror_evidence_missing",
        "reason": "fixture metadata-only struct"
    });
    value.as_object_mut().expect("struct object").remove("layout");
    value
}

fn write_reflection(reflection: &Path) {
    fs::create_dir_all(reflection).expect("create reflection");

    let core_types = vec![
        structure(
            "FVector",
            "/Script/CoreUObject.Vector",
            vec![
                field("X", scalar("Double")),
                field("Y", scalar("Double")),
                field("Z", scalar("Double")),
            ],
        ),
        structure(
            "FVector2D",
            "/Script/CoreUObject.Vector2D",
            vec![field("X", scalar("Double")), field("Y", scalar("Double"))],
        ),
        structure(
            "FRotator",
            "/Script/CoreUObject.Rotator",
            vec![
                field("Pitch", scalar("Double")),
                field("Yaw", scalar("Double")),
                field("Roll", scalar("Double")),
            ],
        ),
        structure(
            "FQuat",
            "/Script/CoreUObject.Quat",
            vec![
                field("X", scalar("Double")),
                field("Y", scalar("Double")),
                field("Z", scalar("Double")),
                field("W", scalar("Double")),
            ],
        ),
        structure(
            "FLinearColor",
            "/Script/CoreUObject.LinearColor",
            vec![
                field("R", scalar("Float")),
                field("G", scalar("Float")),
                field("B", scalar("Float")),
                field("A", scalar("Float")),
            ],
        ),
        metadata_only_structure(
            "FTransform",
            "/Script/CoreUObject.Transform",
            vec![
                field("Rotation", struct_type("/Script/CoreUObject.Quat")),
                field("Translation", struct_type("/Script/CoreUObject.Vector")),
                field("Scale3D", struct_type("/Script/CoreUObject.Vector")),
            ],
        ),
    ];

    let engine_types = vec![
        enumeration(
            "ETraceTypeQuery",
            "/Script/Engine.ETraceTypeQuery",
            "Int32",
            false,
            vec![variant("TraceTypeQuery1", 0), variant("TraceTypeQuery2", 1)],
        ),
        metadata_only_structure("FHitResult", "/Script/Engine.HitResult", Vec::new()),
        metadata_only_structure("FLatentActionInfo", "/Script/Engine.LatentActionInfo", Vec::new()),
        class(
            "UQueryProbe",
            "/Script/Engine.QueryProbe",
            Vec::new(),
            vec![ordinary_function(
                "QueryChannel",
                Vec::new(),
                Some(enum_type("/Script/Engine.ETraceTypeQuery", "Int32", false)),
            )],
        ),
        class(
            "UHitProbe",
            "/Script/Engine.HitProbe",
            vec![{
                let mut hit = property("Hit", struct_type("/Script/Engine.HitResult"));
                hit["capabilities"] = json!({
                    "readable": false,
                    "writable": false,
                    "replaceable": false,
                    "hashable": false,
                    "frameSlot": false,
                    "containerElement": false
                });
                hit
            }],
            vec![common::function_with(
                "ReadHit",
                common::FUNC_NATIVE,
                common::capabilities(false, false, false, "Regular"),
                Vec::new(),
                Some(struct_type("/Script/Engine.HitResult")),
                json!({}),
            )],
        ),
    ];

    let enhanced_input_types = vec![
        enumeration(
            "EInputActionValueType",
            "/Script/EnhancedInput.EInputActionValueType",
            "UInt8",
            false,
            vec![
                variant("EInputActionValueType::Boolean", 0),
                variant("EInputActionValueType::Axis1D", 1),
                variant("EInputActionValueType::Axis2D", 2),
                variant("EInputActionValueType::Axis3D", 3),
            ],
        ),
        metadata_only_structure(
            "FInputActionValue",
            "/Script/EnhancedInput.InputActionValue",
            Vec::new(),
        ),
        class(
            "UInputAction",
            "/Script/EnhancedInput.InputAction",
            vec![property(
                "ValueType",
                enum_type("/Script/EnhancedInput.EInputActionValueType", "UInt8", false),
            )],
            vec![ordinary_function(
                "SetValueType",
                vec![param(
                    "Value",
                    enum_type("/Script/EnhancedInput.EInputActionValueType", "UInt8", false),
                    "in",
                )],
                None,
            )],
        ),
    ];

    for (module, types) in [
        ("CoreUObject", core_types),
        ("Engine", engine_types),
        ("EnhancedInput", enhanced_input_types),
    ] {
        let mut shard = snapshot(types);
        shard["engine"]["module"] = json!(module);
        fs::write(reflection.join(format!("{module}.rureal.json")), shard.to_string())
            .expect("write shard");
    }
    common::write_manifest(reflection);
}

fn sdk_src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("rureal-engine").join("src")
}

fn relative_from(from_dir: &Path, to: &Path) -> String {
    let from = std::path::absolute(from_dir).expect("absolute from");
    let to = std::path::absolute(to).expect("absolute to");
    let from_components: Vec<_> = from.components().collect();
    let to_components: Vec<_> = to.components().collect();
    let mut common = 0usize;
    while common < from_components.len()
        && common < to_components.len()
        && same_component(&from_components[common], &to_components[common])
    {
        common += 1;
    }
    let mut parts = Vec::new();
    for _ in common..from_components.len() {
        parts.push("..".to_string());
    }
    for component in &to_components[common..] {
        parts.push(component.as_os_str().to_string_lossy().to_string());
    }
    parts.join("/")
}

fn same_component(left: &std::path::Component<'_>, right: &std::path::Component<'_>) -> bool {
    match (left, right) {
        (std::path::Component::Prefix(a), std::path::Component::Prefix(b)) => {
            format!("{a:?}").eq_ignore_ascii_case(&format!("{b:?}"))
        }
        (std::path::Component::RootDir, std::path::Component::RootDir)
        | (std::path::Component::CurDir, std::path::Component::CurDir)
        | (std::path::Component::ParentDir, std::path::Component::ParentDir) => true,
        (std::path::Component::Normal(a), std::path::Component::Normal(b)) => {
            a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
        }
        _ => false,
    }
}

fn extensions(workspace: &Path) -> Vec<WorkspaceExtension> {
    let engine_src = workspace.join("engine").join("src");
    let sdk = sdk_src();
    let mut extensions = vec![
        WorkspaceExtension::new(
            "CoreUObject",
            "math",
            relative_from(&engine_src, &sdk.join("math.rs")),
        ),
        WorkspaceExtension::new(
            "CoreUObject",
            "transform",
            relative_from(&engine_src, &sdk.join("transform.rs")),
        )
        .owns("/Script/CoreUObject.Transform")
        .depends_on("/Script/CoreUObject.Quat")
        .depends_on("/Script/CoreUObject.Vector")
        .provides("/Script/CoreUObject.Transform", "inherent:identity")
        .provides("/Script/CoreUObject.Transform", "inherent:new")
        .provides("/Script/CoreUObject.Transform", "trait:StructSync")
        .provides("/Script/CoreUObject.Transform", "trait:RurealValue")
        .provides("/Script/CoreUObject.Transform", "trait:ScriptStructInfo")
        .provides("/Script/CoreUObject.Transform", "trait:ScriptTypeMeta"),
        WorkspaceExtension::new(
            "Engine",
            "hit_result",
            relative_from(&engine_src, &sdk.join("hit_result.rs")),
        )
        .owns("/Script/Engine.HitResult")
        .owns("/Script/Engine.LatentActionInfo")
        .owns("/Script/Engine.ETraceTypeQuery")
        .depends_on("/Script/CoreUObject.Vector")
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
        WorkspaceExtension::new(
            "EnhancedInput",
            "input",
            relative_from(&engine_src, &sdk.join("input.rs")),
        )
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
        .provides("/Script/EnhancedInput.InputActionValue", "trait:StructSync")
        .provides("/Script/EnhancedInput.InputActionValue", "trait:RurealValue")
        .provides("/Script/EnhancedInput.InputActionValue", "trait:ScriptStructInfo")
        .provides("/Script/EnhancedInput.InputActionValue", "trait:ScriptTypeMeta"),
    ];
    extensions.push(
        WorkspaceExtension::new(
            "Engine",
            "test_support",
            relative_from(&engine_src, &sdk.join("test_support.rs")),
        )
        .test_only()
        .crate_root(),
    );
    extensions
}

fn run_cargo(arguments: &[&str], manifest: &Path, target_dir: &Path) -> Result<String, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(arguments)
        .arg("--offline")
        .arg("--manifest-path")
        .arg(manifest)
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_INCREMENTAL", "0")
        .output()
        .map_err(|error| format!("cannot run cargo {arguments:?}: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err(format!(
            "cargo {arguments:?} failed ({})\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

#[test]
fn handwritten_extensions_own_metadata_types_and_keep_tests_runnable() {
    let scratch = scratch("workspace");
    let reflection = scratch.join("Reflection");
    write_reflection(&reflection);
    let workspace = scratch.join("workspace");
    let extensions = extensions(&workspace);
    let report = generate_workspace(&reflection, &workspace, &extensions)
        .expect("generate workspace with handwritten SDK extensions");

    for (path, owner) in [
        ("/Script/Engine.HitResult", "handwritten:Engine:hit_result"),
        ("/Script/Engine.LatentActionInfo", "handwritten:Engine:hit_result"),
        ("/Script/Engine.ETraceTypeQuery", "handwritten:Engine:hit_result"),
        ("/Script/EnhancedInput.EInputActionValueType", "handwritten:EnhancedInput:input"),
        ("/Script/EnhancedInput.InputActionValue", "handwritten:EnhancedInput:input"),
        ("/Script/CoreUObject.Transform", "handwritten:CoreUObject:transform"),
    ] {
        let entry = report
            .types
            .iter()
            .find(|item| item.type_path == path)
            .unwrap_or_else(|| panic!("owned type '{path}' must be listed"));
        assert_eq!(entry.owner, owner);
        assert!(entry.file.is_none(), "owned type '{path}' must not generate a definition file");
    }

    let index: Value = serde_json::from_str(
        &fs::read_to_string(workspace.join("RurealBindings.json")).expect("read index"),
    )
    .expect("parse index");
    let index_types = index["types"].as_array().expect("types");
    for (path, owner) in [
        ("/Script/Engine.HitResult", "handwritten:Engine:hit_result"),
        ("/Script/EnhancedInput.EInputActionValueType", "handwritten:EnhancedInput:input"),
        ("/Script/CoreUObject.Transform", "handwritten:CoreUObject:transform"),
    ] {
        let entry = index_types
            .iter()
            .find(|item| item["path"] == json!(path))
            .unwrap_or_else(|| panic!("index type '{path}' missing"));
        assert_eq!(entry["owner"], json!(owner));
        assert!(entry["file"].is_null(), "{entry}");
    }

    // 生成定义必须被抑制，避免重复定义/重复 trait impl。
    for forbidden in [
        "engine/src/engine/hit_result.rs",
        "engine/src/engine/latent_action_info.rs",
        "engine/src/engine/trace_type_query.rs",
        "engine/src/enhanced_input/input_action_value_type.rs",
        "engine/src/enhanced_input/input_action_value.rs",
        "engine/src/core_uobject/transform.rs",
    ] {
        assert!(
            !workspace.join(forbidden).is_file(),
            "generated definition must be suppressed: {forbidden}"
        );
    }

    let package_dir = |module: &str| {
        let package = report
            .modules
            .iter()
            .find(|entry| entry.name == module)
            .and_then(|entry| entry.package.clone())
            .unwrap_or_else(|| panic!("module '{module}' must belong to a package"));
        report
            .packages
            .iter()
            .find(|entry| entry.name == package)
            .unwrap_or_else(|| panic!("package '{package}' missing"))
            .directory
            .clone()
    };
    let engine_package = package_dir("Engine");
    let enhanced_package = package_dir("EnhancedInput");
    let core_package = package_dir("CoreUObject");
    let engine_entry = fs::read_to_string(workspace.join(&engine_package).join("src/engine.rs"))
        .expect("read engine entry");
    assert!(engine_entry.contains("mod hit_result;"), "{engine_entry}");
    for export in ["ETraceTypeQuery", "FHitResult", "FLatentActionInfo"] {
        assert!(engine_entry.contains(&format!("pub use hit_result::{export};")), "{engine_entry}");
    }
    let enhanced_entry =
        fs::read_to_string(workspace.join(&enhanced_package).join("src/enhanced_input.rs"))
            .expect("read enhanced input entry");
    assert!(enhanced_entry.contains("mod input;"), "{enhanced_entry}");
    for export in ["EInputActionValueType", "FInputActionValue"] {
        assert!(enhanced_entry.contains(&format!("pub use input::{export};")), "{enhanced_entry}");
    }
    let core_entry = fs::read_to_string(workspace.join(&core_package).join("src/core_uobject.rs"))
        .expect("read core entry");
    assert!(core_entry.contains("mod transform;"), "{core_entry}");
    assert!(core_entry.contains("pub use transform::FTransform;"), "{core_entry}");

    // metadata-only 手写结构体（FHitResult 等）不得进入生成的字节镜像调用帧/属性句柄；
    // 生成引用保持隔离，布局语义不被假定。
    let hit_probe =
        fs::read_to_string(workspace.join(&engine_package).join("src/engine/hit_probe.rs"))
            .expect("generated hit probe class");
    assert!(
        !hit_probe.contains("FHitResult") && !hit_probe.contains("write_arg"),
        "owned metadata-only struct must not be used as a generated mirror frame: {hit_probe}"
    );

    let package_lib = fs::read_to_string(workspace.join(&engine_package).join("src/lib.rs"))
        .expect("read package lib");
    assert!(
        package_lib.contains("#[cfg(test)]\n#[path = "),
        "test_support must be declared cfg(test) at the crate root: {package_lib}"
    );
    assert!(package_lib.contains("mod test_support;"), "{package_lib}");
    // test_support 仅允许 crate 根测试声明；模块入口不得再声明。
    assert!(!engine_entry.contains("mod test_support;"), "{engine_entry}");

    let target_dir = scratch.join("target");
    run_cargo(
        &["check", "--quiet", "-p", "rureal-engine"],
        &workspace.join("Cargo.toml"),
        &target_dir,
    )
    .expect("generated workspace production check");
    let test_output = run_cargo(
        &["test", "-p", "rureal-engine", "--lib"],
        &workspace.join("Cargo.toml"),
        &target_dir,
    )
    .expect("handwritten extension unit tests run in the generated workspace");
    for test_name in [
        "hit_result::tests::checked_hit_result_sync_accepts_zero_and_propagates_failures",
        "hit_result::tests::trace_type_raw_round_trips_open_values",
        "input::tests::checked_input_action_value_sync_accepts_zero_and_propagates_failures",
        "input::tests::enum_conversion_rejects_unknown_and_round_trips_known_values",
        "transform::tests::checked_transform_sync_accepts_zero_and_propagates_failures",
        "transform::tests::inverse_round_trips_positions",
    ] {
        assert!(test_output.contains(test_name), "missing test '{test_name}':\n{test_output}");
    }
    assert!(test_output.contains("test result: ok"), "{test_output}");
    assert!(!test_output.contains("FAILED"), "{test_output}");
}

#[test]
fn owned_enum_without_explicit_conversion_contract_is_rejected() {
    let scratch = scratch("missing-conversion");
    let reflection = scratch.join("Reflection");
    write_reflection(&reflection);
    let workspace = scratch.join("workspace");
    let mut extensions = extensions(&workspace);
    extensions.retain(|extension| extension.name != "input");
    extensions.push(
        WorkspaceExtension::new("EnhancedInput", "input", "extensions/input.rs")
            .owns("/Script/EnhancedInput.EInputActionValueType")
            .owns("/Script/EnhancedInput.InputActionValue"),
    );
    let error = generate_workspace(&reflection, &workspace, &extensions)
        .expect_err("owned enum without explicit conversion slots must fail");
    assert!(error.contains("handwritten_enum_conversion_missing"), "{error}");
    assert!(error.contains("/Script/EnhancedInput.EInputActionValueType"), "{error}");
}

#[test]
fn crate_root_extension_must_not_own_types() {
    let scratch = scratch("crate-root-own");
    let reflection = scratch.join("Reflection");
    write_reflection(&reflection);
    let workspace = scratch.join("workspace");
    let extensions = vec![
        WorkspaceExtension::new("Engine", "root_ext", "extensions/root.rs")
            .crate_root()
            .owns("/Script/Engine.HitResult"),
    ];
    let error = generate_workspace(&reflection, &workspace, &extensions)
        .expect_err("crate-root extension owning a type must fail");
    assert!(error.contains("invalid_handwritten_extension"), "{error}");
}
