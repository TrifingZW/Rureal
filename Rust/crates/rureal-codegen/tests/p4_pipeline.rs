//! P4 隔离链路：目标级工作区 + 入口宏单次指纹导出 + 脚本 cdylib 编译。
//!
//! 使用合成 UHT 快照验证目标级工作区与脚本 cdylib 导出。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::{generate_workspace, validate_corpus};
use serde_json::{Value, json};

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
        if std::env::var_os("RUREAL_P4_KEEP").is_none() {
            let _ = fs::remove_dir_all(&self.0);
            if let Some(parent) = self.0.parent() {
                let _ = fs::remove_dir(parent);
            }
        } else {
            eprintln!("kept scratch {}", self.0.display());
        }
    }
}

fn scratch(label: &str) -> Scratch {
    // Keep scratch outside the SDK `Rust/` Cargo workspace: scripts depend on both
    // the SDK `rureal` crate and the generated `ue` workspace, and Cargo must see
    // the generated workspace as a distinct workspace root.
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join(".rureal-p4-tests")
        .join(format!(
            "{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
    fs::create_dir_all(&directory).expect("create scratch");
    Scratch(directory)
}

fn write_reflection(directory: &Path) {
    fs::create_dir_all(directory).expect("create reflection directory");
    let mut snapshot = common::snapshot(vec![common::class(
        "UProbe",
        "/Script/ProbeMod.Probe",
        Vec::new(),
        Vec::new(),
    )]);
    snapshot["engine"]["module"] = json!("ProbeMod");
    snapshot["engine"]["target"] = json!("RurealExampleEditor");
    fs::write(directory.join("ProbeMod.rureal.json"), snapshot.to_string()).expect("write shard");
    common::write_manifest(directory);
    validate_corpus(directory).expect("validate synthetic corpus");
}

fn sdk_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("Rust workspace root")
        .to_path_buf()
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

fn write_script(root: &Path, name: &str, workspace: &Path, direct_generated_type: bool) {
    let src = root.join("src");
    fs::create_dir_all(&src).expect("create script src");
    let bindings = relative_from(root, &workspace.join("bindings"));
    let sdk = sdk_root();
    let manifest = format!(
        "[package]\nname = {name:?}\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [lib]\npath = \"src/lib.rs\"\ncrate-type = [\"cdylib\"]\n\n\
         [dependencies]\nrureal = {{ path = {rureal:?} }}\n\
         ue = {{ package = \"rureal-bindings\", path = {bindings:?} }}\n\n[workspace]\n",
        rureal = sdk.join("crates/rureal"),
        bindings = bindings,
    );
    fs::write(root.join("Cargo.toml"), manifest).expect("write script manifest");
    let probe = if direct_generated_type {
        "pub fn accepts_generated(_probe: Option<ue::probe_mod::UProbe>) {}\n"
    } else {
        ""
    };
    fs::write(
        src.join("lib.rs"),
        format!(
            "use rureal::prelude::*;\n\n#[entry(bindings = ue)]\nfn on_load(_context: &mut InitContext) {{}}\n\n{probe}"
        ),
    )
    .expect("write script source");
}

#[test]
fn generated_workspace_abi_exports_once_per_script_cdylib() {
    let scratch = scratch("pipeline");
    let reflection = scratch.join("Reflection");
    write_reflection(&reflection);
    let workspace = scratch.join("workspace");
    let report = generate_workspace(&reflection, &workspace, &[]).expect("generate workspace");
    assert!(report.changed);
    let abi_source =
        fs::read_to_string(workspace.join("bindings/src/abi.rs")).expect("read workspace abi");
    assert!(abi_source.contains("pub static RUREAL_ABI_FINGERPRINT_NUL"), "{abi_source}");
    assert!(
        !abi_source.contains("fn rureal_generated_abi_fingerprint"),
        "workspace facade must not export the legacy fingerprint function: {abi_source}"
    );
    assert!(!abi_source.contains("no_mangle"), "{abi_source}");

    let index: Value = serde_json::from_str(
        &fs::read_to_string(workspace.join("RurealBindings.json")).expect("read index"),
    )
    .expect("parse index");
    let expected = rureal_codegen::corpus_abi_fingerprint(&reflection).expect("corpus fingerprint");
    assert_eq!(report.abi_fingerprint, expected);
    assert_eq!(index["abiFingerprint"], json!(expected));
    assert_eq!(index["identity"]["target"], json!("RurealExampleEditor"));
    assert_eq!(index["identity"]["targetType"], json!("Editor"));

    let target_dir = scratch.join("target");
    run_cargo(&["build", "--quiet"], &workspace.join("Cargo.toml"), &target_dir)
        .expect("workspace builds");

    let normal = scratch.join("normal-script");
    write_script(&normal, "p4-normal-script", &workspace, true);
    run_cargo(&["build", "--quiet"], &normal.join("Cargo.toml"), &target_dir)
        .expect("ordinary script with generated type builds");
    let no_generated = scratch.join("plain-script");
    write_script(&no_generated, "p4-plain-script", &workspace, false);
    run_cargo(&["build", "--quiet"], &no_generated.join("Cargo.toml"), &target_dir)
        .expect("script without direct generated types builds");

    // P5 默认入口：无参数 `#[entry]` 解析到 `ue` 门面并导出一次指纹。
    let default_entry = scratch.join("default-entry-script");
    write_script(&default_entry, "p4-default-entry-script", &workspace, false);
    fs::write(
        default_entry.join("src/lib.rs"),
        "use rureal::prelude::*;\n\n#[entry]\nfn on_load(_context: &mut InitContext) {}\n",
    )
    .expect("write default entry script source");
    run_cargo(&["build", "--quiet"], &default_entry.join("Cargo.toml"), &target_dir)
        .expect("script with default #[entry] binding builds");

    for name in ["p4_normal_script", "p4_plain_script", "p4_default_entry_script"] {
        let file_name = if cfg!(target_os = "windows") {
            format!("{name}.dll")
        } else if cfg!(target_os = "macos") {
            format!("lib{name}.dylib")
        } else {
            format!("lib{name}.so")
        };
        let library = target_dir.join("debug").join(file_name);
        let bytes = fs::read(&library)
            .unwrap_or_else(|error| panic!("read {}: {error}", library.display()));
        let mut needle = expected.as_bytes().to_vec();
        needle.push(0);
        assert!(
            bytes.windows(needle.len()).any(|window| window == needle.as_slice()),
            "{} must embed the workspace ABI fingerprint",
            library.display()
        );
        assert!(
            bytes
                .windows(b"rureal_generated_abi_fingerprint".len())
                .any(|window| window == b"rureal_generated_abi_fingerprint"),
            "{} must export the fingerprint symbol",
            library.display()
        );
    }

    let duplicate = scratch.join("duplicate-script");
    write_script(&duplicate, "p4-duplicate-script", &workspace, false);
    let source = fs::read_to_string(duplicate.join("src/lib.rs")).expect("read duplicate source");
    fs::write(
        duplicate.join("src/lib.rs"),
        format!(
            "{source}
#[entry(bindings = ue)]
fn second_load(_context: &mut InitContext) {{}}
"
        ),
    )
    .expect("write duplicate entry source");
    let error = run_cargo(&["build", "--quiet"], &duplicate.join("Cargo.toml"), &target_dir)
        .expect_err("duplicate fingerprint export must be rejected");
    assert!(
        error.contains("rureal_generated_abi_fingerprint")
            || error.contains("symbol")
            || error.contains("duplicate"),
        "{error}"
    );
}
