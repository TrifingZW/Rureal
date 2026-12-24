//! P5 只读迁移检查与显式依赖迁移差异。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use xtask::migrate::{OLD_PUBLIC_MODULES, check_migration};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "rureal-p5-migrate-{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp project");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_workspace_index(project: &Path) {
    let directory = project.join("Intermediate/Rureal/Bindings");
    fs::create_dir_all(&directory).expect("create bindings dir");
    let index = json!({
        "schemaVersion": 1,
        "identity": {
            "target": "GameEditor",
            "targetType": "Editor",
            "configuration": "Development",
            "platform": "Win64",
            "architecture": "x64"
        },
        "modules": [
            { "name": "Engine", "rustModule": "engine" },
            { "name": "CoreUObject", "rustModule": "core_uobject" },
            { "name": "First", "rustModule": "first" },
            { "name": "Second", "rustModule": "second" }
        ],
        "types": [
            { "rustName": "AActor", "module": "Engine", "kind": "class" },
            { "rustName": "USceneComponent", "module": "Engine", "kind": "class" },
            { "rustName": "UThing", "module": "First", "kind": "class" },
            { "rustName": "UThing", "module": "Second", "kind": "class" }
        ],
        "rootAliases": {
            "conflicts": [{ "name": "UThing", "reason": "duplicate_type_name" }]
        }
    });
    fs::write(
        directory.join("RurealBindings.json"),
        serde_json::to_string_pretty(&index).expect("render index"),
    )
    .expect("write index");
}

#[test]
fn migration_check_is_read_only_and_requires_explicit_dependency_update() {
    let dir = TempDir::new("readonly");
    let project = dir.path().join("Game");
    fs::create_dir_all(&project).expect("create project");
    fs::write(project.join("Game.uproject"), "{}\n").expect("write uproject");
    write_workspace_index(&project);
    let crate_dir = project.join("Rust/my-module");
    fs::create_dir_all(crate_dir.join("src")).expect("create module");
    let manifest = "[package]\nname = \"my-module\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = { path = \"../../Plugins/Rureal/Rust/crates/rureal\" }\nrureal-engine = { path = \"../../Plugins/Rureal/Rust/crates/rureal-engine\" }\n";
    fs::write(crate_dir.join("Cargo.toml"), manifest).expect("write manifest");
    let source = "use rureal::prelude::*;\nuse rureal_engine::{AActor, USceneComponent};\nuse rureal_engine::SystemLibrary;\n\n#[entry]\nfn on_load(context: &mut InitContext) {\n    let _ = rureal_engine::assert_layouts();\n    context.log_info(\"probe\");\n}\n";
    fs::write(crate_dir.join("src/lib.rs"), source).expect("write source");

    let report = check_migration(Some(&project), &[]).expect("check migration");
    assert!(report.has_pending());
    assert_eq!(report.crates.len(), 1);
    assert_eq!(report.crates[0].kind, "project-script");

    let manifest_proposal = report
        .proposals
        .iter()
        .find(|proposal| proposal.path.ends_with("Cargo.toml"))
        .expect("manifest proposal");
    assert!(
        manifest_proposal.migrated.contains(
            "ue = { package = \"rureal-bindings\", path = \"../../Intermediate/Rureal/Bindings/bindings\" }"
        ),
        "{}",
        manifest_proposal.migrated
    );
    assert!(
        !manifest_proposal.migrated.contains("rureal-engine"),
        "{}",
        manifest_proposal.migrated
    );
    assert!(manifest_proposal.diff.contains("-rureal-engine ="), "{}", manifest_proposal.diff);
    assert!(manifest_proposal.diff.contains("+ue = { package = \"rureal-bindings\""));

    let source_proposal = report
        .proposals
        .iter()
        .find(|proposal| proposal.path.ends_with("src/lib.rs"))
        .expect("source proposal");
    assert!(
        source_proposal.migrated.contains("use ue::engine::{AActor, USceneComponent};"),
        "{}",
        source_proposal.migrated
    );
    assert!(
        source_proposal.migrated.contains("use ue::engine::SystemLibrary;"),
        "{}",
        source_proposal.migrated
    );
    assert!(
        source_proposal.migrated.contains("#[entry(bindings = ue)]"),
        "{}",
        source_proposal.migrated
    );
    assert!(
        source_proposal.migrated.contains("ue::assert_layouts()"),
        "{}",
        source_proposal.migrated
    );
    assert!(source_proposal.diff.contains("+use ue::engine::SystemLibrary;"));
    assert!(source_proposal.diff.contains("-use rureal_engine::SystemLibrary;"));

    // Read-only guarantee: user files are byte-identical after the check.
    assert_eq!(fs::read_to_string(crate_dir.join("Cargo.toml")).unwrap(), manifest);
    assert_eq!(fs::read_to_string(crate_dir.join("src/lib.rs")).unwrap(), source);
}

#[test]
fn migration_check_reports_manual_public_module_and_fingerprint_items() {
    let dir = TempDir::new("manual");
    let project = dir.path().join("Game");
    fs::create_dir_all(&project).expect("create project");
    fs::write(project.join("Game.uproject"), "{}\n").expect("write uproject");
    write_workspace_index(&project);
    let crate_dir = project.join("Rust/my-module");
    fs::create_dir_all(crate_dir.join("src")).expect("create module");
    fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"my-module\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = { path = \"../../Plugins/Rureal/Rust/crates/rureal\" }\nue = { package = \"rureal-bindings\", path = \"../../Intermediate/Rureal/Bindings/bindings\" }\n",
    )
    .expect("write manifest");
    let source = "use rureal::prelude::*;\n\n#[used]\nstatic LINK: extern \"C\" fn() -> *const core::ffi::c_char = rureal_engine::rureal_generated_abi_fingerprint;\n\nfn probe() {\n    let _ = rureal_engine::hit_result::FHitResult::default();\n    let _ = rureal_engine::fastpath::ActorHandle::from_id(0);\n}\n\n#[entry]\nfn on_load(_context: &mut InitContext) {}\n";
    fs::write(crate_dir.join("src/lib.rs"), source).expect("write source");

    let report = check_migration(Some(&project), &[]).expect("check migration");
    assert!(report.issues.iter().any(|issue| {
        issue.path.ends_with("src/lib.rs")
            && issue.manual
            && issue.message.contains("rureal_generated_abi_fingerprint")
    }));
    assert!(report.issues.iter().any(|issue| {
        issue.path.ends_with("src/lib.rs")
            && issue.manual
            && issue.message.contains("rureal_engine::hit_result")
    }));
    let proposal = report
        .proposals
        .iter()
        .find(|proposal| proposal.path.ends_with("src/lib.rs"))
        .expect("source proposal");
    assert!(proposal.migrated.contains("ue::fastpath::ActorHandle"), "{}", proposal.migrated);
    assert!(
        proposal.migrated.contains("rureal_engine::rureal_generated_abi_fingerprint"),
        "blocked manual item must not be rewritten to an invalid path: {}",
        proposal.migrated
    );
    assert!(
        proposal.migrated.contains("rureal_engine::hit_result"),
        "blocked legacy module must not be rewritten to an invalid path: {}",
        proposal.migrated
    );
    assert!(report.has_pending());
}

#[test]
fn plugin_script_uses_plugin_relative_bindings_path_and_clean_files_are_clean() {
    let dir = TempDir::new("plugin");
    let project = dir.path().join("Game");
    fs::create_dir_all(&project).expect("create project");
    fs::write(project.join("Game.uproject"), "{}\n").expect("write uproject");
    write_workspace_index(&project);
    let plugin_dir = project.join("Plugins/MyPlugin/Rust/my-plugin");
    fs::create_dir_all(plugin_dir.join("src")).expect("create plugin script");
    fs::write(
        plugin_dir.join("Cargo.toml"),
        "[package]\nname = \"my-plugin\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = { path = \"../../../Rureal/Rust/crates/rureal\" }\nrureal-engine = { path = \"../../../Rureal/Rust/crates/rureal-engine\" }\n",
    )
    .expect("write plugin manifest");
    fs::write(
        plugin_dir.join("src/lib.rs"),
        "use rureal::prelude::*;\n\n#[entry]\nfn on_load(_context: &mut InitContext) {}\n",
    )
    .expect("write plugin source");

    let report = check_migration(Some(&project), &[]).expect("check migration");
    assert_eq!(report.crates.len(), 1);
    assert_eq!(report.crates[0].kind, "project-plugin-script");
    let proposal = report
        .proposals
        .iter()
        .find(|proposal| proposal.path.ends_with("Cargo.toml"))
        .expect("plugin manifest proposal");
    assert!(
        proposal.migrated.contains(
            "ue = { package = \"rureal-bindings\", path = \"../../../../Intermediate/Rureal/Bindings/bindings\" }"
        ),
        "{}",
        proposal.migrated
    );
    let source_proposal = report
        .proposals
        .iter()
        .find(|proposal| proposal.path.ends_with("src/lib.rs"))
        .expect("plugin source proposal");
    assert!(source_proposal.migrated.contains("#[entry(bindings = ue)]"));

    // Already migrated crate: no proposals or issues.
    let clean = dir.path().join("Clean");
    fs::create_dir_all(clean.join("Rust/clean/src")).expect("create clean module");
    fs::write(clean.join("Clean.uproject"), "{}\n").expect("write uproject");
    write_workspace_index(&clean);
    fs::write(
        clean.join("Rust/clean/Cargo.toml"),
        "[package]\nname = \"clean\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = { path = \"../../Plugins/Rureal/Rust/crates/rureal\" }\nue = { package = \"rureal-bindings\", path = \"../../Intermediate/Rureal/Bindings/bindings\" }\n",
    )
    .expect("write clean manifest");
    fs::write(
        clean.join("Rust/clean/src/lib.rs"),
        "use rureal::prelude::*;\nuse ue::engine::SystemLibrary;\n\n#[entry(bindings = ue)]\nfn on_load(_context: &mut InitContext) {\n    let _ = ue::assert_layouts();\n}\n",
    )
    .expect("write clean source");
    let clean_report = check_migration(Some(&clean), &[]).expect("check clean migration");
    assert!(!clean_report.has_pending(), "{:?}", clean_report);
    assert!(clean_report.proposals.is_empty());
    assert!(clean_report.issues.is_empty());
}

#[test]
fn temporary_fixture_accepts_workspace_and_fingerprint_validation() {
    let options = xtask::options::StageOptions::parse(vec![
        "--manifest".into(),
        "Tests/Fixtures/Rust/rureal_test_fixtures/Cargo.toml".into(),
        "--temporary-fixture".into(),
        "--project".into(),
        "C:/Project".into(),
        "--target".into(),
        "GameEditor".into(),
        "--target-type".into(),
        "Editor".into(),
        "--configuration".into(),
        "Development".into(),
        "--platform".into(),
        "Win64".into(),
        "--architecture".into(),
        "x64".into(),
        "--ubt-metadata".into(),
        "C:/Project/TargetMetadata.json".into(),
        "--versioned".into(),
        "--bindings-workspace".into(),
        "C:/Project/Intermediate/Rureal/Bindings".into(),
        "--expected-abi-fingerprint".into(),
        "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
    ]);
    assert!(options.is_ok(), "{options:?}");
    let options = options.expect("temporary fixture options");
    assert!(options.temporary_fixture);
    assert!(options.bindings_workspace.is_some());
    assert!(options.expected_abi_fingerprint.is_some());
}

#[test]
fn old_public_module_inventory_has_itemized_entries() {
    for module in ["fastpath", "hit_result", "input", "math", "plane", "transform"] {
        assert!(OLD_PUBLIC_MODULES.iter().any(|entry| entry.module == module));
    }
    let fastpath =
        OLD_PUBLIC_MODULES.iter().find(|entry| entry.module == "fastpath").expect("fastpath entry");
    assert_eq!(fastpath.status, "facade-reexport");
    assert_eq!(fastpath.facade_path, Some("ue::fastpath"));
    for entry in OLD_PUBLIC_MODULES {
        if entry.status == "facade-reexport" {
            assert!(entry.facade_path.is_some());
        } else {
            assert!(!entry.notes.is_empty());
        }
    }
}
