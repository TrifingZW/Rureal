//! `new --module` 脚手架的集成测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use xtask::modules::discover_project_modules;
use xtask::scaffold::new_module;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos =
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir()
            .join(format!("rureal-scaffold-{label}-{}-{nanos}", std::process::id()));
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

fn create_module(project: &Path, module: &str, extra: &[&str]) -> Result<(), String> {
    let mut arguments = vec![
        "--module".to_string(),
        module.to_string(),
        "--project".to_string(),
        project.to_string_lossy().into_owned(),
    ];
    arguments.extend(extra.iter().map(|value| (*value).to_string()));
    new_module(arguments)
}

#[test]
fn module_creation_writes_a_standalone_crate_without_root_workspace() {
    let dir = TempDir::new("standalone");
    let project = dir.path().join("Game");
    fs::create_dir_all(&project).unwrap();

    create_module(&project, "my-module", &[]).unwrap();

    assert!(!project.join("Rust/Cargo.toml").exists());
    let crate_toml = fs::read_to_string(project.join("Rust/my-module/Cargo.toml")).unwrap();
    assert!(crate_toml.contains("name = \"my-module\""));
    assert!(crate_toml.contains("version = \"0.1.0\""));
    assert!(crate_toml.contains("edition = \"2024\""));
    assert!(crate_toml.contains("crate-type = [\"cdylib\"]"));
    assert!(!crate_toml.contains("[workspace]"));
    assert!(crate_toml.contains("path = \"../../Plugins/Rureal/Rust/crates/rureal\""));
    assert!(crate_toml.contains("ue = { package = \"rureal-bindings\", path = \"../../Intermediate/Rureal/Bindings/bindings\" }"));
    assert!(!crate_toml.contains("rureal-engine"));
    let lib_rs = fs::read_to_string(project.join("Rust/my-module/src/lib.rs")).unwrap();
    assert!(lib_rs.contains("#[entry(bindings = ue)]"));

    let modules = discover_project_modules(&project).unwrap();
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].name, "my-module");

    let error = create_module(&project, "my-module", &[]).unwrap_err();
    assert!(error.contains("module already exists"), "unexpected error: {error}");
}

#[test]
fn module_creation_in_legacy_workspace_keeps_root_untouched_and_isolates_crate() {
    let dir = TempDir::new("legacy");
    let project = dir.path().join("Game");
    let rust_root = project.join("Rust");
    fs::create_dir_all(&rust_root).unwrap();
    let workspace = "[workspace]\nresolver = \"3\"\nmembers = [\"old_module\"]\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    fs::write(rust_root.join("Cargo.toml"), workspace).unwrap();

    create_module(&project, "new_module", &[]).unwrap();

    assert_eq!(fs::read_to_string(rust_root.join("Cargo.toml")).unwrap(), workspace);
    let crate_toml = fs::read_to_string(rust_root.join("new_module/Cargo.toml")).unwrap();
    assert!(crate_toml.contains("[workspace]\nresolver = \"3\""));
}

#[test]
fn script_type_can_be_added_to_existing_independent_or_legacy_module() {
    let dir = TempDir::new("types");
    let project = dir.path().join("Game");
    fs::create_dir_all(&project).unwrap();
    create_module(&project, "my-module", &[]).unwrap();
    create_module(&project, "my-module", &["--class", "PauseMenu", "--kind", "actor"]).unwrap();

    let source = project.join("Rust/my-module/src/pause_menu.rs");
    assert!(fs::read_to_string(&source).unwrap().contains("APauseMenu"));
    let lib_rs = fs::read_to_string(project.join("Rust/my-module/src/lib.rs")).unwrap();
    assert!(lib_rs.contains("mod pause_menu;"));

    create_module(&project, "my-module", &["--class", "Type", "--kind", "actor"]).unwrap();
    assert!(project.join("Rust/my-module/src/type.rs").is_file());
    let lib_rs = fs::read_to_string(project.join("Rust/my-module/src/lib.rs")).unwrap();
    assert!(lib_rs.contains("mod r#type;"));

    let rust_root = project.join("Rust");
    fs::create_dir_all(rust_root.join("crates/legacy_script/src")).unwrap();
    fs::write(
        rust_root.join("crates/legacy_script/Cargo.toml"),
        "[package]\nname = \"legacy_script\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n",
    )
    .unwrap();
    fs::write(rust_root.join("crates/legacy_script/src/lib.rs"), "").unwrap();
    create_module(&project, "legacy_script", &["--class", "LegacyThing", "--kind", "object"])
        .unwrap();
    assert!(rust_root.join("crates/legacy_script/src/legacy_thing.rs").is_file());
    assert!(!rust_root.join("legacy_script").exists());
}

#[test]
fn scaffold_rejects_unknown_and_missing_options() {
    let dir = TempDir::new("options");
    let project = dir.path().join("Game");
    fs::create_dir_all(&project).unwrap();

    let error = create_module(&project, "my-module", &["--unknown"]).unwrap_err();
    assert!(error.contains("unknown argument"), "{error}");
    let error = create_module(&project, "my-module", &["--kind"]).unwrap_err();
    assert!(error.contains("--kind requires a value"), "{error}");
    assert!(!project.join("Rust/my-module").exists());
}

#[test]
fn plugin_creation_uses_kebab_case_crate_and_pascal_case_folder() {
    let dir = TempDir::new("plugin");
    let project = dir.path().join("Game");
    fs::create_dir_all(&project).unwrap();
    new_module(vec![
        "--plugin".to_string(),
        "my-plugin".to_string(),
        "--project".to_string(),
        project.to_string_lossy().into_owned(),
    ])
    .unwrap();

    let plugin_root = project.join("Plugins/MyPlugin");
    assert!(plugin_root.join("MyPlugin.uplugin").is_file());
    let crate_toml = fs::read_to_string(plugin_root.join("Rust/my-plugin/Cargo.toml")).unwrap();
    assert!(crate_toml.contains("name = \"my-plugin\""));
    assert!(crate_toml.contains("path = \"../../../Rureal/Rust/crates/rureal\""));
    assert!(crate_toml.contains("ue = { package = \"rureal-bindings\", path = \"../../../../Intermediate/Rureal/Bindings/bindings\" }"));
    assert!(!crate_toml.contains("rureal-engine"));
    let lib_rs = fs::read_to_string(plugin_root.join("Rust/my-plugin/src/lib.rs")).unwrap();
    assert!(lib_rs.contains("#[entry(bindings = ue)]"));
    let project_toml = fs::read_to_string(project.join("Rust/my-module/Cargo.toml"));
    assert!(project_toml.is_err(), "plugin creation must not create a project module");
}
