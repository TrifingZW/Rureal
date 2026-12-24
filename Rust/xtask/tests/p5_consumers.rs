//! P5 消费者构建检查：新建项目脚本、插件脚手架与两种插件模板。
//!
//! 使用合成 Schema 5 / IR 4 语料生成目标工作区；临时项目位于 SDK 外，
//! 仅将 SDK `rureal` 依赖改写为绝对路径，保留相对绑定工作区路径以实际验证
//! 生成清单中的 `ue` 相对路径解析。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use xtask::generate::generate;
use xtask::hash;
use xtask::scaffold::new_module;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempProject(PathBuf);

impl TempProject {
    fn new(label: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(5)
            .expect("drive root")
            .join(".p5-tests");
        let path = root.join(format!(
            "{label}-{}-{}",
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

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        if let Some(parent) = self.0.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
}

fn write_corpus(project: &Path) {
    let reflection = project.join("Intermediate/Rureal/Reflection");
    fs::create_dir_all(&reflection).expect("create reflection");
    let snapshot = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "engine": {
            "version": "5.8.4",
            "target": "GameEditor",
            "targetType": "Editor",
            "configuration": "Development",
            "platform": "Win64",
            "architecture": "x64",
            "module": "ProbeMod"
        },
        "capabilities": {
            "protocol": ["rureal-ir-v2"],
            "maxContainerDepth": 4
        },
        "types": [{
            "kind": "Class",
            "key": { "path": "/Script/ProbeMod.Probe", "shortName": "Probe" },
            "module": "ProbeMod",
            "package": "/Script/ProbeMod",
            "binding": { "status": "Generated" },
            "sourceName": "UProbe",
            "interfaces": [],
            "properties": [],
            "functions": [],
            "metadata": {}
        }],
        "externalTypes": [],
        "diagnostics": []
    });
    let shard = serde_json::to_vec(&snapshot).expect("serialize shard");
    fs::write(reflection.join("ProbeMod.rureal.json"), &shard).expect("write shard");
    let shard_hash = format!("sha256:{}", hash::digest_hex(&shard));
    let mut aggregate = String::new();
    aggregate.push_str("ProbeMod.rureal.json\0");
    aggregate.push_str(&shard_hash);
    aggregate.push('\n');
    let aggregate_hash = format!("sha256:{}", hash::digest_hex(aggregate.as_bytes()));
    let identity = json!({
        "version": "5.8.4",
        "target": "GameEditor",
        "targetType": "Editor",
        "configuration": "Development",
        "platform": "Win64",
        "architecture": "x64"
    });
    let schema = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "identity": identity,
        "hash": aggregate_hash,
        "shards": [{ "name": "ProbeMod.rureal.json", "hash": shard_hash }]
    });
    fs::write(
        reflection.join(rureal_codegen::SCHEMA_IDENTITY_FILE),
        serde_json::to_string_pretty(&schema).expect("render schema"),
    )
    .expect("write schema");
    let modules = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "identity": identity,
        "modules": [{
            "name": "ProbeMod",
            "moduleType": "GameRuntime",
            "isPartOfEngine": false,
            "packages": ["/Script/ProbeMod"],
            "empty": false,
            "shard": "ProbeMod.rureal.json",
            "hash": shard_hash
        }]
    });
    fs::write(
        reflection.join("RurealModules.json"),
        serde_json::to_string_pretty(&modules).expect("render modules"),
    )
    .expect("write modules");
}

fn generate_workspace(project: &Path) {
    let workspace = project.join("Intermediate/Rureal/Bindings");
    generate(vec![
        "--project".into(),
        project.display().to_string(),
        "--workspace".into(),
        "--output".into(),
        workspace.display().to_string(),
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
    ])
    .expect("generate project workspace");
    assert!(workspace.join("RurealBindings.json").is_file());
    assert!(workspace.join("bindings/Cargo.toml").is_file());
}

fn sdk_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("Rust workspace root").to_path_buf()
}

fn rewrite_sdk_dependency(manifest: &Path) {
    let text = fs::read_to_string(manifest).expect("read manifest");
    let sdk = sdk_root().join("crates/rureal");
    let sdk = sdk.to_string_lossy().replace('\\', "/");
    let mut rewritten = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("rureal = {") {
            rewritten.push(format!("rureal = {{ path = {sdk:?} }}"));
        } else {
            rewritten.push(line.to_string());
        }
    }
    fs::write(manifest, rewritten.join("\n") + "\n").expect("write manifest");
}

fn cargo_build(manifest: &Path, target_dir: &Path) -> Result<(), String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["build", "--offline"])
        .arg("--manifest-path")
        .arg(manifest)
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_INCREMENTAL", "0")
        .output()
        .map_err(|error| format!("cannot run cargo build: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "cargo build failed for {} with {}\nstdout:\n{}\nstderr:\n{}",
            manifest.display(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn copy_text_tree(source: &Path, destination: &Path, replacements: &[(&str, &str)]) {
    let entries = fs::read_dir(source).expect("read template dir");
    fs::create_dir_all(destination).expect("create destination");
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().replace("PLUGIN_NAME", "template-plugin");
        let target = destination.join(name);
        if path.is_dir() {
            copy_text_tree(&path, &target, replacements);
        } else {
            let mut text = fs::read_to_string(&path).expect("read template file");
            for (from, to) in replacements {
                text = text.replace(from, to);
            }
            fs::write(&target, text).expect("write template file");
        }
    }
}

#[test]
fn scaffolded_project_script_plugin_and_plugin_templates_build_against_workspace() {
    let project = TempProject::new("consumers");
    fs::write(project.path().join("Game.uproject"), "{}\n").expect("write uproject");
    write_corpus(project.path());
    generate_workspace(project.path());
    let target_dir = project.path().join("cargo-target");

    // Project script scaffold (`new --module`).
    new_module(vec![
        "--module".into(),
        "probe-script".into(),
        "--project".into(),
        project.path().display().to_string(),
    ])
    .expect("scaffold project module");
    let project_manifest = project.path().join("Rust/probe-script/Cargo.toml");
    let project_toml = fs::read_to_string(&project_manifest).expect("read scaffold manifest");
    assert!(project_toml.contains("path = \"../../Intermediate/Rureal/Bindings/bindings\""));
    rewrite_sdk_dependency(&project_manifest);
    cargo_build(&project_manifest, &target_dir).expect("scaffolded project module builds");

    // Plugin script scaffold (`new --plugin`).
    new_module(vec![
        "--plugin".into(),
        "probe-plugin".into(),
        "--project".into(),
        project.path().display().to_string(),
    ])
    .expect("scaffold plugin");
    let plugin_manifest = project.path().join("Plugins/ProbePlugin/Rust/probe-plugin/Cargo.toml");
    let plugin_toml = fs::read_to_string(&plugin_manifest).expect("read plugin manifest");
    assert!(plugin_toml.contains("path = \"../../../../Intermediate/Rureal/Bindings/bindings\""));
    rewrite_sdk_dependency(&plugin_manifest);
    cargo_build(&plugin_manifest, &target_dir).expect("scaffolded plugin module builds");

    // Templates/Blank and Templates/RustOnly copied into plugin layout.
    let templates_root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("Templates");
    for (template, plugin_folder) in [("Blank", "BlankTemplate"), ("RustOnly", "RustOnlyTemplate")]
    {
        let destination =
            project.path().join("Plugins").join(plugin_folder).join("Rust").join("template-plugin");
        let source = templates_root.join(template).join("Rust").join("PLUGIN_NAME");
        copy_text_tree(&source, &destination, &[("PLUGIN_NAME", "template-plugin")]);
        let manifest = destination.join("Cargo.toml");
        let text = fs::read_to_string(&manifest).expect("read template manifest");
        assert!(
            text.contains("path = \"../../../../Intermediate/Rureal/Bindings/bindings\""),
            "{text}"
        );
        assert!(
            fs::read_to_string(destination.join("src/lib.rs"))
                .expect("read template source")
                .contains("#[entry(bindings = ue)]")
        );
        rewrite_sdk_dependency(&manifest);
        cargo_build(&manifest, &target_dir)
            .unwrap_or_else(|error| panic!("{template} template build failed: {error}"));
    }
}
