//! 清理已删除项目模块产物的集成测试。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use xtask::identity::BuildIdentity;
use xtask::manifest::{self, Manifest};
use xtask::options::StageOptions;
use xtask::prune;
use xtask::stage;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos =
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir()
            .join(format!("rureal-prune-{label}-{}-{nanos}", std::process::id()));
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

fn identity(target_type: &str, module: &str) -> BuildIdentity {
    BuildIdentity {
        ue_build_id: None,
        platform: "Win64".to_string(),
        arch: "x86_64".to_string(),
        target_name: Some("FixtureEditor".to_string()),
        target_type: Some(target_type.to_string()),
        configuration: "Development".to_string(),
        module: module.to_string(),
        features: Vec::new(),
        schema_hash: None,
        profile: "debug".to_string(),
        target_triple: Some("x86_64-pc-windows-msvc".to_string()),
    }
}

fn write_manifest(
    runtime_dir: &Path,
    name: &str,
    library: &str,
    target_type: &str,
    project_managed: bool,
) {
    let manifest = Manifest {
        name: name.to_string(),
        library: library.to_string(),
        library_hash: Some("sha256:0123456789abcdef".to_string()),
        priority: 100,
        unloadable: true,
        dependencies: Vec::new(),
        identity: Some(identity(target_type, name)),
        schema: None,
        project_managed,
    };
    fs::write(
        runtime_dir.join(format!("{name}.Development.{target_type}.RurealLoad.json")),
        manifest.render().expect("render manifest"),
    )
    .expect("write manifest");
    fs::write(runtime_dir.join(library), b"library").expect("write library");
}

#[test]
fn prune_removes_only_stale_managed_modules_and_unreferenced_libraries() {
    let dir = TempDir::new("managed");
    let runtime = dir.path().join("Binaries/Rust/Win64");
    fs::create_dir_all(&runtime).unwrap();
    write_manifest(&runtime, "gameplay", "gameplay-0123456789abcdef.dll", "Editor", true);
    write_manifest(&runtime, "gone", "gone-0123456789abcdef.dll", "Editor", true);
    fs::write(runtime.join("gone-aaaaaaaaaaaaaaaa.dll"), b"old").unwrap();
    fs::write(runtime.join("gone.dll"), b"old").unwrap();
    write_manifest(&runtime, "shared", "shared-0123456789abcdef.dll", "Editor", true);
    write_manifest(&runtime, "shared", "shared-0123456789abcdef.dll", "Game", true);
    write_manifest(&runtime, "plugin_tool", "plugin_tool.dll", "Editor", false);
    write_manifest(&runtime, "external", "external.dll", "Editor", false);

    let active = BTreeSet::from(["gameplay".to_string()]);
    let removed =
        prune::prune_removed_project_modules(&runtime, &identity("Editor", "gameplay"), &active)
            .expect("prune");
    assert_eq!(removed, vec!["gone".to_string(), "shared".to_string()]);

    assert!(runtime.join("gameplay.Development.Editor.RurealLoad.json").is_file());
    assert!(runtime.join("gameplay-0123456789abcdef.dll").is_file());
    assert!(!runtime.join("gone.Development.Editor.RurealLoad.json").exists());
    assert!(!runtime.join("gone-0123456789abcdef.dll").exists());
    assert!(!runtime.join("gone-aaaaaaaaaaaaaaaa.dll").exists());
    assert!(!runtime.join("gone.dll").exists());
    assert!(!runtime.join("shared.Development.Editor.RurealLoad.json").exists());
    assert!(runtime.join("shared.Development.Game.RurealLoad.json").is_file());
    assert!(runtime.join("shared-0123456789abcdef.dll").is_file());
    assert!(runtime.join("plugin_tool.Development.Editor.RurealLoad.json").is_file());
    assert!(runtime.join("plugin_tool.dll").is_file());
    assert!(runtime.join("external.Development.Editor.RurealLoad.json").is_file());
    assert!(runtime.join("external.dll").is_file());
}

#[test]
fn stage_all_without_modules_cleans_stale_project_artifacts() {
    let dir = TempDir::new("stage-all");
    let project = dir.path().join("Project");
    let runtime = project.join("Binaries/Rust/Win64");
    fs::create_dir_all(&runtime).unwrap();
    write_manifest(&runtime, "removed", "removed-0123456789abcdef.dll", "Editor", true);
    write_manifest(&runtime, "external", "external.dll", "Editor", false);

    let options = StageOptions::parse(
        [
            "--all",
            "--project",
            project.to_string_lossy().as_ref(),
            "--target",
            "FixtureEditor",
            "--target-type",
            "Editor",
            "--configuration",
            "Development",
            "--platform",
            "Win64",
            "--architecture",
            "x64",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    )
    .unwrap();
    stage::stage(&options).expect("cleanup stage");

    assert!(!runtime.join("removed.Development.Editor.RurealLoad.json").exists());
    assert!(!runtime.join("removed-0123456789abcdef.dll").exists());
    assert!(runtime.join("external.Development.Editor.RurealLoad.json").is_file());
    assert!(runtime.join("external.dll").is_file());
}

#[test]
fn stage_all_removes_empty_runtime_directory_and_load_order() {
    let dir = TempDir::new("empty-dir");
    let project = dir.path().join("Project");
    let runtime = project.join("Binaries/Rust/Win64");
    fs::create_dir_all(&runtime).unwrap();
    write_manifest(&runtime, "removed", "removed-0123456789abcdef.dll", "Editor", true);
    fs::write(runtime.join("RurealLoadOrder.json"), b"{}").unwrap();

    let options = StageOptions::parse(
        [
            "--all",
            "--project",
            project.to_string_lossy().as_ref(),
            "--target",
            "FixtureEditor",
            "--target-type",
            "Editor",
            "--configuration",
            "Development",
            "--platform",
            "Win64",
            "--architecture",
            "x64",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    )
    .unwrap();
    stage::stage(&options).expect("cleanup stage");

    assert!(!runtime.exists(), "empty runtime directory must be removed");
}

#[test]
fn manifest_roundtrip_marks_project_managed_modules() {
    let dir = TempDir::new("manifest");
    let runtime = dir.path();
    write_manifest(runtime, "gameplay", "gameplay.dll", "Editor", true);
    let text =
        fs::read_to_string(runtime.join("gameplay.Development.Editor.RurealLoad.json")).unwrap();
    let metadata = manifest::parse_metadata(&text).unwrap();
    assert!(metadata.project_managed);

    write_manifest(runtime, "plugin_tool", "plugin_tool.dll", "Editor", false);
    let text =
        fs::read_to_string(runtime.join("plugin_tool.Development.Editor.RurealLoad.json")).unwrap();
    assert!(!manifest::parse_metadata(&text).unwrap().project_managed);
}
