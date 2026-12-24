//! P5：过渡期根级别名、冲突记录、门面重导出与 Target 级汇总覆盖。
//!
//! 使用合成 UHT 快照与真实 SDK `math.rs`/`fastpath.rs` 扩展验证新工作区。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::{WorkspaceExtension, generate_workspace, validate_corpus};
use serde_json::{Value, json};

use common::{class, field, scalar, snapshot, static_function, structure};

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
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("rureal-codegen-p5").join(
            format!("{label}-{}-{}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::Relaxed)),
        );
    fs::create_dir_all(&directory).expect("create scratch");
    Scratch(directory)
}

fn write_corpus(directory: &Path) {
    fs::create_dir_all(directory).expect("create reflection dir");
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
    ];
    let engine_types = vec![
        class("AActor", "/Script/Engine.Actor", Vec::new(), Vec::new()),
        class(
            "UKismetSystemLibrary",
            "/Script/Engine.KismetSystemLibrary",
            Vec::new(),
            vec![static_function("CollectGarbage", Vec::new(), None)],
        ),
    ];
    let first_types = vec![
        class("UThing", "/Script/First.Thing", Vec::new(), Vec::new()),
        class("UOnlyFirst", "/Script/First.OnlyFirst", Vec::new(), Vec::new()),
    ];
    let second_types = vec![class("UThing", "/Script/Second.Thing", Vec::new(), Vec::new())];

    for (module, types) in [
        ("CoreUObject", core_types),
        ("Engine", engine_types),
        ("First", first_types),
        ("Second", second_types),
    ] {
        let mut shard = snapshot(types);
        shard["engine"]["module"] = json!(module);
        shard["engine"]["target"] = json!("RurealExampleEditor");
        shard["engine"]["targetType"] = json!("Editor");
        fs::write(directory.join(format!("{module}.rureal.json")), shard.to_string())
            .expect("write shard");
    }
    common::write_manifest(directory);
    validate_corpus(directory).expect("validate synthetic corpus");
}

fn relative_from(from_dir: &Path, to: &Path) -> String {
    let from = std::path::absolute(from_dir).expect("absolute from");
    let to = std::path::absolute(to).expect("absolute to");
    let from_components: Vec<_> = from.components().collect();
    let to_components: Vec<_> = to.components().collect();
    let mut common = 0usize;
    while common < from_components.len()
        && common < to_components.len()
        && from_components[common]
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&to_components[common].as_os_str().to_string_lossy())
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

fn sdk_engine_src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("rureal-engine").join("src")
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
            "cargo {arguments:?} failed with {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn write_consumer(directory: &Path, workspace: &Path) {
    fs::create_dir_all(directory.join("src")).expect("create consumer src");
    let bindings = relative_from(directory, &workspace.join("bindings"));
    let manifest = format!(
        "[package]\nname = \"p5-consumer\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\n\
         ue = {{ package = \"rureal-bindings\", path = {bindings:?} }}\n\n\
         [workspace]\n"
    );
    fs::write(directory.join("Cargo.toml"), manifest).expect("write consumer manifest");
    fs::write(
        directory.join("src/lib.rs"),
        r#"#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_variables)]

pub fn canonical_identity(actor: ue::engine::AActor) -> ue::engine::AActor {
    actor
}

pub fn canonical_vector(vector: ue::core_uobject::FVector) -> ue::core_uobject::FVector {
    vector
}

pub fn canonical_unique_type(value: ue::first::UOnlyFirst) -> ue::first::UOnlyFirst {
    value
}

pub fn fastpath_facade_reexports() {
    let _: fn(
        &ue::fastpath::ActorHandle,
        ue::fastpath::Mode,
    ) -> Result<ue::fastpath::Read<ue::core_uobject::FVector>, ue::fastpath::ReadError> =
        ue::fastpath::actor_location;
    let _: fn(
        &ue::fastpath::ActorHandle,
        ue::fastpath::Mode,
    ) -> Result<ue::fastpath::Read<ue::core_uobject::FRotator>, ue::fastpath::ReadError> =
        ue::fastpath::actor_rotation;
    let _: fn(
        &ue::fastpath::ActorHandle,
        ue::fastpath::Mode,
    ) -> Result<ue::fastpath::Read<ue::core_uobject::FVector>, ue::fastpath::ReadError> =
        ue::fastpath::actor_scale3d;
    let _: fn(
        &ue::fastpath::ActorHandle,
        ue::fastpath::Mode,
    ) -> Result<ue::fastpath::Read<ue::core_uobject::FVector>, ue::fastpath::ReadError> =
        ue::fastpath::actor_velocity;
}

pub fn version_constants_and_target_summaries() -> bool {
    let _ = ue::RUREAL_ABI_FINGERPRINT;
    let _: &[u8] = ue::RUREAL_ABI_FINGERPRINT_NUL;
    let _ = ue::RUREAL_TARGET_TYPE;
    let _ = ue::RUREAL_CODEGEN_VERSION;
    let _: u64 = ue::RUREAL_SCHEMA_VERSION;
    let _: u64 = ue::RUREAL_IR_VERSION;
    let _: u32 = ue::RUREAL_HOST_ABI_VERSION;
    let _: u32 = ue::RUREAL_DESCRIPTOR_ABI_VERSION;
    ue::assert_layouts() && ue::warm_up() >= 0
}
"#,
    )
    .expect("write consumer lib");
}

#[test]
fn facade_fastpath_reexports_and_target_summaries_compile_without_root_aliases() {
    let scratch = scratch("facade");
    let reflection = scratch.join("Reflection");
    write_corpus(&reflection);
    let workspace = scratch.join("workspace");
    let engine_src = sdk_engine_src();
    let engine_entry_dir = workspace.join("engine/src");
    let extensions = vec![
        WorkspaceExtension::new(
            "CoreUObject",
            "math",
            relative_from(&engine_entry_dir, &engine_src.join("math.rs")),
        ),
        WorkspaceExtension::new(
            "Engine",
            "fastpath",
            relative_from(&engine_entry_dir, &engine_src.join("fastpath.rs")),
        )
        .facade_export(),
    ];
    let report = generate_workspace(&reflection, &workspace, &extensions)
        .expect("generate workspace with SDK extensions");

    let facade = fs::read_to_string(workspace.join("bindings/src/lib.rs")).expect("read facade");
    assert!(facade.contains("pub use abi::*;"), "{facade}");
    assert!(
        !facade.contains("pub use rureal_engine::core_uobject::FVector;"),
        "root type aliases were removed in P6: {facade}"
    );
    assert!(!facade.contains("pub use rureal_engine::engine::AActor;"), "{facade}");
    assert!(!facade.contains("pub use rureal_bindings_first::first::UOnlyFirst;"), "{facade}");
    assert!(!facade.contains("UThing"), "{facade}");
    assert!(facade.contains("pub use rureal_engine::engine::fastpath;"), "{facade}");
    assert!(facade.contains("pub use rureal_engine::{"), "{facade}");

    let index: Value = serde_json::from_str(
        &fs::read_to_string(workspace.join("RurealBindings.json")).expect("read index"),
    )
    .expect("parse index");
    let aliases = &index["rootAliases"];
    assert!(aliases["policy"].as_str().expect("policy").contains("removed in P6"), "{aliases}");
    assert!(aliases.get("exported").is_none(), "{aliases}");
    let conflicts = aliases["conflicts"].as_array().expect("alias conflicts");
    let thing = conflicts
        .iter()
        .find(|entry| entry["name"] == json!("UThing"))
        .expect("UThing conflict recorded");
    assert_eq!(thing["reason"], json!("duplicate_type_name"));
    let candidates: Vec<&str> = thing["candidates"]
        .as_array()
        .expect("candidates")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(candidates, vec!["ue::first::UThing", "ue::second::UThing"]);
    let facade_modules = aliases["facadeModules"].as_array().expect("facade modules");
    assert!(facade_modules.iter().any(|entry| {
        entry["name"] == json!("fastpath") && entry["path"] == json!("ue::fastpath")
    }));

    // Target-level layout/warm-up summaries visit each package once; each package
    // visits every module once; each module visits every layout item once.
    let package_count = report.packages.len();
    assert_eq!(facade.matches("::assert_layouts();").count(), package_count, "{facade}");
    assert_eq!(facade.matches("::warm_up();").count(), package_count, "{facade}");
    for package in &report.packages {
        let package_lib = fs::read_to_string(workspace.join(&package.directory).join("src/lib.rs"))
            .expect("read package lib");
        assert_eq!(
            package_lib.matches("::assert_layouts();").count(),
            package.modules.len(),
            "{}",
            package.directory
        );
        assert_eq!(
            package_lib.matches("::warm_up();").count(),
            package.modules.len(),
            "{}",
            package.directory
        );
    }
    let core_module = fs::read_to_string(workspace.join("engine/src/core_uobject.rs"))
        .expect("read core module entry");
    assert_eq!(core_module.matches("::__rureal_assert_layout();").count(), 5, "{core_module}");
    assert_eq!(core_module.matches("::__rureal_warm_up();").count(), 0, "{core_module}");
    let engine_module =
        fs::read_to_string(workspace.join("engine/src/engine.rs")).expect("read engine module");
    assert_eq!(engine_module.matches("::__rureal_assert_layout();").count(), 0, "{engine_module}");
    assert_eq!(engine_module.matches("::__rureal_warm_up();").count(), 2, "{engine_module}");
    assert!(engine_module.contains("pub mod fastpath;"), "{engine_module}");

    let target_dir = scratch.join("target");
    run_cargo(&["check", "--quiet"], &workspace.join("Cargo.toml"), &target_dir)
        .expect("workspace checks");
    let consumer = scratch.join("consumer");
    write_consumer(&consumer, &workspace);
    run_cargo(&["check", "--quiet"], &consumer.join("Cargo.toml"), &target_dir)
        .expect("consumer checks canonical paths, fastpath and summaries");
}

#[test]
fn workspace_generation_is_deterministic_and_index_matches_workspace_files() {
    let scratch = scratch("determinism");
    let reflection = scratch.join("Reflection");
    write_corpus(&reflection);
    let workspace = scratch.join("workspace");
    let first = generate_workspace(&reflection, &workspace, &[]).expect("first generate");
    assert!(first.changed);
    let second = generate_workspace(&reflection, &workspace, &[]).expect("repeat generate");
    assert!(!second.changed, "repeat generation must not rewrite files");
    let facade = fs::read_to_string(workspace.join("bindings/src/lib.rs")).expect("read facade");
    assert!(!facade.contains("pub use rureal_engine::engine::AActor;"), "{facade}");
    assert!(facade.contains("pub use rureal_engine::{"), "{facade}");
    assert!(!facade.contains("UThing"), "{facade}");
    let index: Value = serde_json::from_str(
        &fs::read_to_string(workspace.join("RurealBindings.json")).expect("read index"),
    )
    .expect("parse index");
    assert!(
        index["rootAliases"]["conflicts"]
            .as_array()
            .expect("conflicts")
            .iter()
            .any(|entry| entry["name"] == json!("UThing"))
    );
}
