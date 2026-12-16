//! 项目脚本模块发现与选择测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use xtask::modules::{discover_project_modules, manifest_package_name, read_module_metadata};
use xtask::options::StageOptions;
use xtask::stage::resolve_stage_targets;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos =
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir()
            .join(format!("rureal-modules-{label}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp dir");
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

fn write_crate(root: &Path, relative: &str, name: &str, cdylib: bool) {
    let directory = root.join("Rust").join(relative);
    fs::create_dir_all(directory.join("src")).unwrap();
    let crate_type = if cdylib {
        "[\"cdylib\"]"
    } else {
        "[\"rlib\"]"
    };
    fs::write(
        directory.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = {crate_type}\n"
        ),
    )
    .unwrap();
    fs::write(directory.join("src/lib.rs"), "").unwrap();
}

fn write_file(root: &Path, relative: &str, contents: &str) {
    let path = root.join("Rust").join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn names(root: &Path) -> Vec<String> {
    discover_project_modules(root).unwrap().into_iter().map(|spec| spec.name).collect()
}

#[test]
fn discovers_independent_modules_and_ignores_non_cdylib() {
    let dir = TempDir::new("independent");
    let root = dir.path();
    write_crate(root, "gameplay", "gameplay", true);
    write_crate(root, "editor_tools", "editor_tools", true);
    write_crate(root, "helper", "helper", false);
    write_crate(root, "target/ghost", "ghost", true);

    assert_eq!(names(root), vec!["editor_tools", "gameplay"]);
    assert!(
        discover_project_modules(root).unwrap().iter().all(|spec| !spec.legacy_workspace_member)
    );
}

#[test]
fn discovers_legacy_root_workspace_members() {
    let dir = TempDir::new("legacy");
    let root = dir.path();
    write_file(root, "Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n");
    write_crate(root, "crates/rureal_template", "rureal_template", true);
    write_crate(root, "crates/shared", "shared", false);

    let modules = discover_project_modules(root).unwrap();
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].name, "rureal_template");
    assert!(modules[0].legacy_workspace_member);
}

#[test]
fn workspace_member_and_direct_child_are_deduplicated() {
    let dir = TempDir::new("dedupe");
    let root = dir.path();
    write_file(root, "Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"./gameplay\"]\n");
    write_crate(root, "gameplay", "gameplay", true);

    assert_eq!(names(root), vec!["gameplay"]);
}

#[test]
fn module_nested_workspace_discovers_cdylib_members() {
    let dir = TempDir::new("nested");
    let root = dir.path();
    write_file(
        root,
        "bundle/Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"script\", \"helper\"]\n",
    );
    write_crate(root, "bundle/script", "bundled_script", true);
    write_crate(root, "bundle/helper", "bundle_helper", false);

    assert_eq!(names(root), vec!["bundled_script"]);
}

#[test]
fn duplicate_module_names_are_rejected() {
    let dir = TempDir::new("duplicate");
    let root = dir.path();
    write_crate(root, "first", "same_name", true);
    write_crate(root, "second", "same_name", true);

    let error = discover_project_modules(root).unwrap_err();
    assert!(error.contains("duplicate Rust module 'same_name'"), "{error}");
}

#[test]
fn module_metadata_is_parsed() {
    let dir = TempDir::new("metadata");
    let root = dir.path();
    write_file(
        root,
        "gameplay/Cargo.toml",
        "[package]\nname = \"gameplay\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[package.metadata.rureal]\ndependencies = [\"core\", \"ui\"]\nunloadable = false\npriority = 42\n",
    );
    let manifest = root.join("Rust/gameplay/Cargo.toml");
    let metadata = read_module_metadata(&manifest).unwrap();
    assert_eq!(metadata.dependencies, Some(vec!["core".to_string(), "ui".to_string()]));
    assert_eq!(metadata.unloadable, Some(false));
    assert_eq!(metadata.priority, Some(42));
}

#[test]
fn module_metadata_defaults_when_absent() {
    let dir = TempDir::new("no-metadata");
    let root = dir.path();
    write_crate(root, "gameplay", "gameplay", true);
    let metadata = read_module_metadata(&root.join("Rust/gameplay/Cargo.toml")).unwrap();
    assert_eq!(metadata, Default::default());
}

#[test]
fn all_selects_every_discovered_module() {
    let dir = TempDir::new("all");
    let root = dir.path();
    write_crate(root, "gameplay", "gameplay", true);
    write_crate(root, "editor_tools", "editor_tools", true);
    let options = StageOptions::parse(vec!["--all".to_string()]).unwrap();

    let targets = resolve_stage_targets(&options, root).unwrap();
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].name, "editor_tools");
    assert_eq!(targets[1].name, "gameplay");
}

#[test]
fn module_filter_selects_requested_modules() {
    let dir = TempDir::new("filter");
    let root = dir.path();
    write_crate(root, "gameplay", "gameplay", true);
    write_crate(root, "editor_tools", "editor_tools", true);
    let options = StageOptions::parse(vec![
        "--module".to_string(),
        "gameplay".to_string(),
        "--module".to_string(),
        "gameplay".to_string(),
    ])
    .unwrap();

    let targets = resolve_stage_targets(&options, root).unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, "gameplay");
    assert!(targets[0].manifest.ends_with("Rust/gameplay/Cargo.toml"));
}

#[test]
fn unknown_module_lists_available_modules() {
    let dir = TempDir::new("unknown");
    let root = dir.path();
    write_crate(root, "gameplay", "gameplay", true);
    let options = StageOptions::parse(vec!["--module".to_string(), "missing".to_string()]).unwrap();

    let error = resolve_stage_targets(&options, root).unwrap_err();
    assert!(error.contains("missing"), "{error}");
    assert!(error.contains("gameplay"), "{error}");
}

#[test]
fn explicit_package_resolves_to_discovered_module() {
    let dir = TempDir::new("package");
    let root = dir.path();
    write_crate(root, "gameplay", "gameplay", true);
    let options =
        StageOptions::parse(vec!["--package".to_string(), "gameplay".to_string()]).unwrap();

    let targets = resolve_stage_targets(&options, root).unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, "gameplay");
    assert!(targets[0].manifest.ends_with("Rust/gameplay/Cargo.toml"));
}

#[test]
fn explicit_manifest_uses_crate_package_name() {
    let dir = TempDir::new("manifest");
    let root = dir.path();
    let manifest = root.join("External/Cargo.toml");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(
        &manifest,
        "[lib]\nname = \"wrong\"\n\n[package]\nname = \"external_module\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    assert_eq!(manifest_package_name(&manifest).as_deref(), Some("external_module"));

    let options = StageOptions::parse(vec![
        "--manifest".to_string(),
        manifest.to_string_lossy().into_owned(),
    ])
    .unwrap();
    let targets = resolve_stage_targets(&options, root).unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, "external_module");
    assert_eq!(targets[0].manifest, manifest);
}

#[test]
fn conflicting_selectors_are_rejected() {
    for arguments in [
        vec!["--all", "--module", "gameplay"],
        vec!["--manifest", "x/Cargo.toml", "--module", "gameplay"],
        vec!["--manifest", "x/Cargo.toml", "--package", "gameplay"],
        vec!["--package", "gameplay", "--all"],
    ] {
        let parsed =
            StageOptions::parse(arguments.iter().map(|value| (*value).to_string()).collect());
        assert!(parsed.is_err(), "expected conflict for {arguments:?}");
    }
}

#[test]
fn empty_project_returns_no_targets() {
    let dir = TempDir::new("empty");
    let root = dir.path();
    fs::create_dir_all(root.join("Rust/empty_dir")).unwrap();
    let options = StageOptions::parse(vec!["--all".to_string()]).unwrap();

    assert!(discover_project_modules(root).unwrap().is_empty());
    assert!(resolve_stage_targets(&options, root).unwrap().is_empty());
}
