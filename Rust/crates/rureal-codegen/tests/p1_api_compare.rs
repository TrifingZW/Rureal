//! P1 对 `my-module` 使用面的旧单文件 / 新布局签名与编译对照。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_files;
use rureal_codegen::{generate_split_files, generate_workspace};
use serde_json::{Value, json};

use common::{
    class, class_type, class_with_super, field, function_with, ordinary_function, param, property,
    scalar, snapshot, static_function, string, struct_type, structure,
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
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("rureal-codegen-p1-api").join(
            format!("{label}-{}-{}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::Relaxed)),
        );
    fs::create_dir_all(&directory).expect("create scratch directory");
    Scratch(directory)
}

fn read_tree(root: &Path) -> Vec<(String, String)> {
    fn visit(root: &Path, current: &Path, output: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(current)
            .expect("read generated directory")
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                visit(root, &path, output);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .expect("relative path")
                    .to_string_lossy()
                    .replace('\\', "/");
                output.push((relative, fs::read_to_string(&path).expect("read generated file")));
            }
        }
    }
    let mut files = Vec::new();
    visit(root, root, &mut files);
    files
}

fn my_module_surface() -> Vec<Value> {
    let mut system_library = class(
        "UKismetSystemLibrary",
        "/Script/Engine.KismetSystemLibrary",
        Vec::new(),
        vec![static_function("CollectGarbage", Vec::new(), None)],
    );
    system_library["metadata"] = json!({
        "IncludePath": "Kismet/KismetSystemLibrary.h",
        "ScriptName": "SystemLibrary"
    });

    vec![
        class(
            "AActor",
            "/Script/Engine.Actor",
            vec![
                property("CustomTimeDilation", scalar("Double")),
                property("bHidden", scalar("Bool")),
            ],
            vec![
                ordinary_function(
                    "GetActorLabel",
                    vec![param("bIncludeComponent", scalar("Bool"), "in")],
                    Some(string("FString")),
                ),
                ordinary_function("HasAuthority", Vec::new(), Some(scalar("Bool"))),
                ordinary_function(
                    "GetActorLocation",
                    Vec::new(),
                    Some(struct_type("/Script/CoreUObject.Vector")),
                ),
                function_with(
                    "GetRootComponent",
                    common::FUNC_NATIVE,
                    common::capabilities(true, false, false, "Regular"),
                    Vec::new(),
                    Some(common::object_type_path(Some("/Script/Engine.SceneComponent"))),
                    json!({}),
                ),
            ],
        ),
        class(
            "USceneComponent",
            "/Script/Engine.SceneComponent",
            vec![
                property("bVisible", scalar("Bool")),
                property("RelativeLocation", struct_type("/Script/CoreUObject.Vector")),
            ],
            vec![ordinary_function(
                "GetWorldLocation",
                Vec::new(),
                Some(struct_type("/Script/CoreUObject.Vector")),
            )],
        ),
        system_library,
        class("UWorldSubsystem", "/Script/Engine.WorldSubsystem", Vec::new(), Vec::new()),
        class(
            "UBlueprint",
            "/Script/Engine.Blueprint",
            Vec::new(),
            vec![ordinary_function(
                "GeneratedClass",
                Vec::new(),
                Some(class_type("/Script/CoreUObject.Class")),
            )],
        ),
        class_with_super(
            class("URsBlueprint", "/Script/Rureal.RsBlueprint", Vec::new(), Vec::new()),
            "/Script/Engine.Blueprint",
        ),
        class("UClass", "/Script/CoreUObject.Class", Vec::new(), Vec::new()),
        structure(
            "FVector",
            "/Script/CoreUObject.Vector",
            vec![
                field("X", scalar("Double")),
                field("Y", scalar("Double")),
                field("Z", scalar("Double")),
            ],
        ),
    ]
}

const CONSUMER: &str = r#"
use rureal_core::ObjectPtr;

pub fn my_module_surface_check() -> bool {
    let object = ObjectPtr::from_id(0);
    let actor = crate::AActor::from_object(object);
    let _ = actor.get_actor_label(true);
    let _ = actor.has_authority();
    let _ = unsafe { actor.get_actor_location() };
    let _ = actor.get_root_component();
    let _ = actor.custom_time_dilation();
    actor.set_custom_time_dilation(1.5);
    let _ = actor.hidden();
    let scene = crate::USceneComponent::from_object(object);
    let _ = scene.visible();
    let _ = scene.relative_location();
    let _ = unsafe { scene.get_world_location() };
    let _ = crate::SystemLibrary::collect_garbage();
    let _ = crate::UWorldSubsystem::from_object(object);
    let blueprint = crate::UBlueprint::from_object(object);
    let rs_blueprint = crate::URsBlueprint::from_object(object);
    let _: &crate::UBlueprint = &rs_blueprint;
    let _ = blueprint.raw();
    let _ = rs_blueprint.raw();
    crate::assert_layouts() && crate::warm_up() >= 0 && crate::validate_call_plans().is_ok()
}
"#;

#[test]
fn my_module_style_surface_matches_between_isolated_and_workspace_layout() {
    let directory = scratch("compare");
    let reflection = directory.join("Reflection");
    fs::create_dir_all(&reflection).expect("reflection dir");
    let shard = snapshot(my_module_surface());
    fs::write(reflection.join("MyModule.rureal.json"), shard.to_string()).expect("write shard");
    common::write_manifest(&reflection);

    let split_output = directory.join("generated");
    let split_report =
        generate_split_files(&reflection, &split_output, &[]).expect("split generation");

    let workspace_reflection = directory.join("WorkspaceReflection");
    fs::create_dir_all(&workspace_reflection).expect("workspace reflection dir");
    let surface = my_module_surface();
    let defined: Vec<(String, String, String)> = surface
        .iter()
        .map(|declaration| {
            (
                declaration["kind"].as_str().expect("kind").to_string(),
                declaration["key"]["path"].as_str().expect("path").to_string(),
                declaration["module"].as_str().expect("module").to_string(),
            )
        })
        .collect();
    let mut by_module: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
    for declaration in surface {
        let module = declaration["module"].as_str().expect("module").to_string();
        by_module.entry(module).or_default().push(declaration);
    }
    for (module, types) in by_module {
        let mut module_shard = snapshot(types);
        module_shard["engine"]["module"] = json!(module);
        let externals: Vec<Value> = defined
            .iter()
            .filter(|(_, _, owner)| owner != &module)
            .map(|(kind, path, _)| common::external_type(kind, path))
            .collect();
        module_shard["externalTypes"] = Value::Array(externals);
        fs::write(
            workspace_reflection.join(format!("{module}.rureal.json")),
            module_shard.to_string(),
        )
        .expect("write workspace shard");
    }
    common::write_manifest(&workspace_reflection);
    let workspace_output = directory.join("workspace");
    let workspace_report = generate_workspace(&workspace_reflection, &workspace_output, &[])
        .expect("workspace generation");
    assert!(split_report.abi_fingerprint.starts_with("sha256:"));
    assert!(workspace_report.abi_fingerprint.starts_with("sha256:"));
    assert_eq!(split_report.classes, workspace_report.classes);
    assert_eq!(split_report.structs, workspace_report.structs);
    assert_eq!(split_report.enums, workspace_report.enums);
    assert_eq!(split_report.functions, workspace_report.functions);
    assert_eq!(
        split_report.typed_thunk_adapters.len(),
        workspace_report.typed_thunk_adapters.len()
    );

    let split_files = read_tree(&split_output);
    let split_joined = split_files
        .iter()
        .filter(|(path, _)| path != "lib.rs")
        .map(|(_, content)| content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let workspace_files = read_tree(&workspace_output);
    let workspace_joined = workspace_files
        .iter()
        .filter(|(path, _)| path.ends_with(".rs"))
        .map(|(_, content)| content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for signature in [
        "pub fn get_actor_label(&self, b_include_component: bool)",
        "pub fn try_get_actor_label(",
        "pub fn has_authority(&self) -> Option<bool>",
        "pub unsafe fn get_actor_location(&self)",
        "pub fn get_root_component(&self)",
        "pub fn custom_time_dilation(&self) -> f64",
        "pub fn set_custom_time_dilation(&self, value: f64)",
        "pub fn visible(&self) -> bool",
        "pub fn relative_location(&self)",
        "pub fn collect_garbage() -> Option<()>",
        "pub struct SystemLibrary",
        "pub struct AActor",
        "pub struct USceneComponent",
        "pub struct URsBlueprint",
        "impl core::ops::Deref for URsBlueprint",
    ] {
        assert!(split_joined.contains(signature), "split missing {signature}");
        assert!(workspace_joined.contains(signature), "workspace missing {signature}");
    }
    let system_file = split_report
        .type_files
        .iter()
        .find(|entry| entry.rust_name == "SystemLibrary")
        .expect("SystemLibrary file");
    assert_eq!(system_file.file, "engine/kismet_system_library.rs");

    // 隔离布局消费者：同一根级导入在唯一公开名上保持可用。
    let mut split_consumer = split_files.clone();
    let lib_index = split_consumer.iter().position(|(path, _)| path == "lib.rs").expect("lib.rs");
    split_consumer[lib_index].1.push_str("\nmod consumer;\n");
    split_consumer.push(("consumer.rs".to_string(), CONSUMER.to_string()));
    compile_files(&split_consumer).expect("split my-module surface compiles");

    // 布局文件不聚合到单个根文件。
    let lib = &split_files.iter().find(|(path, _)| path == "lib.rs").unwrap().1;
    assert!(!lib.contains("pub struct AActor"));
    assert!(!lib.contains("pub fn collect_garbage"));
    let actor_file = &split_files.iter().find(|(path, _)| path == "engine/actor.rs").unwrap().1;
    assert!(actor_file.contains("pub struct AActor"));
    assert!(actor_file.contains("pub fn get_actor_label"));
}
