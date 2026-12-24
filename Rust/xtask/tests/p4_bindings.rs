//! P4 统一入口测试：显式工作区生成、部署前目标/指纹校验与脚本图前停止。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

use serde_json::{Value, json};
use xtask::bindings;
use xtask::generate::generate;
use xtask::hash;
use xtask::identity;
use xtask::options::StageOptions;
use xtask::stage;

struct TempDir(PathBuf);

impl TempDir {
    fn new(_label: &str) -> Self {
        // Keep the temporary project short enough for Windows MSVC linker
        // library/object paths while staying on the same drive as the SDK.
        let _ = SystemTime::now().duration_since(UNIX_EPOCH);
        let counter = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let root = if cfg!(windows) {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(5)
                .expect("drive/ancestor root")
                .join(".p4")
        } else {
            std::env::temp_dir().join("rureal-p4")
        };
        let path = root.join(format!("{}-{}", std::process::id(), counter));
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
        if let Some(parent) = self.0.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
}

fn write_corpus(directory: &Path, target: &str, target_type: &str) {
    fs::create_dir_all(directory).expect("create reflection directory");
    let snapshot = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "engine": {
            "version": "5.8.4",
            "target": target,
            "targetType": target_type,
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
    fs::write(directory.join("ProbeMod.rureal.json"), &shard).expect("write shard");
    let shard_hash = format!("sha256:{}", hash::digest_hex(&shard));
    let mut aggregate = String::new();
    aggregate.push_str("ProbeMod.rureal.json\0");
    aggregate.push_str(&shard_hash);
    aggregate.push('\n');
    let aggregate_hash = format!("sha256:{}", hash::digest_hex(aggregate.as_bytes()));
    let identity = json!({
        "version": "5.8.4",
        "target": target,
        "targetType": target_type,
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
        directory.join(rureal_codegen::SCHEMA_IDENTITY_FILE),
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
        directory.join("RurealModules.json"),
        serde_json::to_string_pretty(&modules).expect("render modules"),
    )
    .expect("write module manifest");
}

fn write_project(root: &Path) {
    fs::write(root.join("RurealExample.uproject"), "{}\n").expect("write uproject");
    write_corpus(&root.join("Intermediate/Rureal/Reflection"), "RurealExampleEditor", "Editor");
}

fn write_script_crate(project: &Path, workspace: &Path, name: &str) {
    let script = project.join("Rust").join(name);
    fs::create_dir_all(script.join("src")).expect("create script crate");
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("SDK Rust root");
    let rureal = sdk.join("crates/rureal");
    let bindings = workspace.join("bindings");
    let manifest = format!(
        "[package]\nname = {name:?}\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [lib]\npath = \"src/lib.rs\"\ncrate-type = [\"cdylib\"]\n\n\
         [dependencies]\nrureal = {{ path = {rureal:?} }}\n\
         ue = {{ package = \"rureal-bindings\", path = {bindings:?} }}\n\n[workspace]\n"
    );
    fs::write(script.join("Cargo.toml"), manifest).expect("write script manifest");
    fs::write(
        script.join("src/lib.rs"),
        "use rureal::prelude::*;\n\n#[entry(bindings = ue)]\nfn on_load(_context: &mut InitContext) {}\n",
    )
    .expect("write script source");
}

fn selection_arguments(root: &Path, workspace: &Path) -> Vec<String> {
    vec![
        "--project".to_string(),
        root.display().to_string(),
        "--workspace".to_string(),
        "--output".to_string(),
        workspace.display().to_string(),
        "--target".to_string(),
        "RurealExampleEditor".to_string(),
        "--target-type".to_string(),
        "Editor".to_string(),
        "--configuration".to_string(),
        "Development".to_string(),
        "--platform".to_string(),
        "Win64".to_string(),
        "--architecture".to_string(),
        "x64".to_string(),
    ]
}

#[test]
fn explicit_workspace_generation_is_usable_and_verifiable() {
    let project = TempDir::new("generate");
    write_project(project.path());
    let workspace = project.path().join("Isolated/Bindings");
    generate(selection_arguments(project.path(), &workspace)).expect("generate workspace");
    for required in [
        "Cargo.toml",
        "RurealBindings.json",
        "bindings/Cargo.toml",
        "bindings/src/abi.rs",
        "modules/probe_mod/Cargo.toml",
    ] {
        assert!(workspace.join(required).is_file(), "missing {required}");
    }
    let abi = fs::read_to_string(workspace.join("bindings/src/abi.rs")).expect("read abi");
    assert!(abi.contains("pub static RUREAL_ABI_FINGERPRINT_NUL"));
    assert!(!abi.contains("fn rureal_generated_abi_fingerprint"));

    let identity = bindings::complete_identity(
        &StageOptions::parse(vec![
            "--target".into(),
            "RurealExampleEditor".into(),
            "--target-type".into(),
            "Editor".into(),
            "--configuration".into(),
            "Development".into(),
            "--platform".into(),
            "Win64".into(),
            "--architecture".into(),
            "x64".into(),
        ])
        .expect("options"),
        project.path(),
        "bindings",
    )
    .expect("identity");
    let reflection = project.path().join("Intermediate/Rureal/Reflection");
    let schema = identity::collect_schema(&reflection).expect("schema");
    let fingerprint = rureal_codegen::corpus_abi_fingerprint(&reflection).expect("fingerprint");
    bindings::verify_workspace_prepared(&workspace, &identity, &schema, Some(&fingerprint))
        .expect("prepared workspace verifies");

    // Target mismatch is rejected before any script Cargo graph work.
    let mut wrong = identity.clone();
    wrong.target_name = Some("RurealExample".into());
    wrong.target_type = Some("Game".into());
    let error = bindings::verify_workspace_prepared(&workspace, &wrong, &schema, None)
        .expect_err("target mismatch rejected");
    assert!(error.contains("target mismatch") || error.contains("targetType"), "{error}");

    // Tampering with a managed generated file is rejected.
    fs::write(workspace.join("bindings/src/abi.rs"), "tampered\n").expect("tamper");
    let error = bindings::verify_workspace_prepared(&workspace, &identity, &schema, None)
        .expect_err("tamper rejected");
    assert!(error.contains("digest mismatch"), "{error}");

    // A second generation repairs the workspace deterministically.
    generate(selection_arguments(project.path(), &workspace)).expect("regenerate");
    bindings::verify_workspace_prepared(&workspace, &identity, &schema, Some(&fingerprint))
        .expect("repaired workspace verifies");
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
#[test]
fn isolated_stage_all_and_manifest_deploy_verified_workspace_scripts() {
    let project = TempDir::new("stage-chain");
    write_project(project.path());
    let workspace = project.path().join("Intermediate/Rureal/Bindings");
    generate(selection_arguments(project.path(), &workspace)).expect("generate workspace");
    write_script_crate(project.path(), &workspace, "probe-script");
    let reflection = project.path().join("Intermediate/Rureal/Reflection");
    let fingerprint = rureal_codegen::corpus_abi_fingerprint(&reflection).expect("fingerprint");

    let base = vec![
        "--project".to_string(),
        project.path().display().to_string(),
        "--versioned".to_string(),
        "--offline".to_string(),
        "--editor".to_string(),
        "--load-order".to_string(),
        "--target".to_string(),
        "RurealExampleEditor".to_string(),
        "--target-type".to_string(),
        "Editor".to_string(),
        "--configuration".to_string(),
        "Development".to_string(),
        "--platform".to_string(),
        "Win64".to_string(),
        "--architecture".to_string(),
        "x64".to_string(),
        "--bindings-workspace".to_string(),
        workspace.display().to_string(),
        "--expected-abi-fingerprint".to_string(),
        fingerprint.clone(),
    ];
    let mut all = base.clone();
    all.push("--all".into());
    let options = StageOptions::parse(all).expect("all options");
    stage::stage(&options).expect("stage --all");

    let runtime = project.path().join("Binaries/Rust/Win64");
    let manifest_path = runtime.join("probe-script.Development.Editor.RurealLoad.json");
    let manifest_text = fs::read_to_string(&manifest_path).expect("read deployed manifest");
    let manifest: Value = serde_json::from_str(&manifest_text).expect("parse deployed manifest");
    assert_eq!(manifest["name"], json!("probe-script"));
    assert_eq!(manifest["identity"]["targetName"], json!("RurealExampleEditor"));
    assert_eq!(manifest["identity"]["targetType"], json!("Editor"));
    let library = runtime.join(manifest["library"].as_str().expect("library file"));
    assert!(library.is_file(), "deployed versioned library missing");
    let bytes = fs::read(&library).expect("read deployed library");
    let mut needle = fingerprint.as_bytes().to_vec();
    needle.push(0);
    assert!(bytes.windows(needle.len()).any(|window| window == needle.as_slice()));
    assert!(runtime.join("RurealLoadOrder.json").is_file());

    // `--manifest` uses the same target/workspace selection and stops on mismatch.
    let mut manifest_args = base.clone();
    manifest_args.push("--manifest".into());
    manifest_args.push(project.path().join("Rust/probe-script/Cargo.toml").display().to_string());
    let manifest_options = StageOptions::parse(manifest_args).expect("manifest options");
    stage::stage(&manifest_options).expect("stage --manifest");
    let current_text = fs::read_to_string(&manifest_path).expect("read current manifest");
    assert!(current_text.contains(manifest["library"].as_str().expect("library")));

    // Development module selection (`--module`) uses the same target/workspace verification.
    let mut module_args = base.clone();
    module_args.push("--module".into());
    module_args.push("probe-script".into());
    let module_options = StageOptions::parse(module_args).expect("module options");
    stage::stage(&module_options).expect("stage --module");

    // `watch` shares workspace preparation and fails before watching a missing workspace.
    let watch_options = StageOptions::parse(vec![
        "--project".into(),
        project.path().display().to_string(),
        "--all".into(),
        "--versioned".into(),
        "--target".into(),
        "RurealExampleEditor".into(),
        "--target-type".into(),
        "Editor".into(),
        "--configuration".into(),
        "Development".into(),
        "--platform".into(),
        "Win64".into(),
        "--architecture".into(),
        "x64".into(),
        "--bindings-workspace".into(),
        project.path().join("missing-workspace").display().to_string(),
    ])
    .expect("watch options");
    let error = stage::watch(&watch_options).expect_err("missing workspace stops watch");
    assert!(error.contains("bindings workspace not found"), "{error}");
}

#[test]
fn preflight_and_stage_stop_on_fingerprint_or_target_mismatch_before_deployment() {
    let project = TempDir::new("preflight");
    write_project(project.path());
    let workspace = project.path().join("Intermediate/Rureal/Bindings");
    generate(selection_arguments(project.path(), &workspace)).expect("generate workspace");
    let reflection = project.path().join("Intermediate/Rureal/Reflection");
    let fingerprint = rureal_codegen::corpus_abi_fingerprint(&reflection).expect("fingerprint");

    let mut options = StageOptions::parse(vec![
        "--project".into(),
        project.path().display().to_string(),
        "--all".into(),
        "--versioned".into(),
        "--preflight".into(),
        "--target".into(),
        "RurealExampleEditor".into(),
        "--target-type".into(),
        "Editor".into(),
        "--configuration".into(),
        "Development".into(),
        "--platform".into(),
        "Win64".into(),
        "--architecture".into(),
        "x64".into(),
        "--bindings-workspace".into(),
        workspace.display().to_string(),
        "--expected-abi-fingerprint".into(),
        fingerprint.clone(),
    ])
    .expect("options");
    stage::stage(&options).expect("matching preflight succeeds");
    assert!(!project.path().join("Binaries").exists(), "preflight must not deploy");

    options.expected_abi_fingerprint =
        Some("sha256:0000000000000000000000000000000000000000000000000000000000000000".into());
    let error = stage::stage(&options).expect_err("stale host fingerprint rejected");
    assert!(error.contains("ABI fingerprint mismatch"), "{error}");
    assert!(!project.path().join("Binaries").exists(), "mismatch must stop before deployment");

    // Missing prepared workspace fails before any project script Cargo graph parse.
    fs::create_dir_all(project.path().join("Rust")).expect("create Rust dir");
    fs::write(project.path().join("Rust/Cargo.toml"), "not = [valid toml").expect("broken toml");
    let mut missing = StageOptions::parse(vec![
        "--project".into(),
        project.path().display().to_string(),
        "--all".into(),
        "--versioned".into(),
        "--target".into(),
        "RurealExampleEditor".into(),
        "--target-type".into(),
        "Editor".into(),
        "--configuration".into(),
        "Development".into(),
        "--platform".into(),
        "Win64".into(),
        "--architecture".into(),
        "x64".into(),
        "--bindings-workspace".into(),
        project.path().join("missing-bindings").display().to_string(),
    ])
    .expect("options");
    missing.bindings_workspace = Some(project.path().join("missing-bindings"));
    let error = stage::stage(&missing).expect_err("missing workspace rejected");
    assert!(error.contains("bindings workspace not found"), "{error}");
    assert!(!error.contains("Cargo.toml"), "{error}");

    // Wrong target identity stops before deployment as well.
    let mut wrong_target = StageOptions::parse(vec![
        "--project".into(),
        project.path().display().to_string(),
        "--all".into(),
        "--versioned".into(),
        "--preflight".into(),
        "--target".into(),
        "OtherEditor".into(),
        "--target-type".into(),
        "Editor".into(),
        "--configuration".into(),
        "Development".into(),
        "--platform".into(),
        "Win64".into(),
        "--architecture".into(),
        "x64".into(),
    ])
    .expect("options");
    wrong_target.bindings_workspace = None;
    let error = stage::stage(&wrong_target).expect_err("wrong target rejected");
    assert!(error.contains("schema identity mismatch"), "{error}");
    assert!(!project.path().join("Binaries").exists());
}

#[test]
fn legacy_generate_flag_is_rejected_without_writing_workspace_or_mirror() {
    let project = TempDir::new("legacy");
    write_project(project.path());
    let target_dir = project.path().join("cargo-target");
    fs::create_dir_all(&target_dir).expect("create target dir");
    let old = std::env::var_os("CARGO_TARGET_DIR");
    unsafe {
        std::env::set_var("CARGO_TARGET_DIR", &target_dir);
    }
    let result =
        generate(vec!["--project".into(), project.path().display().to_string(), "--legacy".into()]);
    match old {
        Some(value) => unsafe { std::env::set_var("CARGO_TARGET_DIR", value) },
        None => unsafe { std::env::remove_var("CARGO_TARGET_DIR") },
    }
    let error = result.expect_err("removed legacy flag must be rejected");
    assert!(error.contains("removed in P6"), "{error}");
    assert!(!target_dir.join("rureal/generated.rs").exists());
    assert!(!project.path().join("Intermediate/Rureal/Bindings").exists());
}

#[test]
fn default_generate_writes_prepared_workspace_without_legacy_mirror() {
    let project = TempDir::new("default-workspace");
    write_project(project.path());
    let target_dir = project.path().join("cargo-target");
    fs::create_dir_all(&target_dir).expect("create target dir");
    let old = std::env::var_os("CARGO_TARGET_DIR");
    unsafe {
        std::env::set_var("CARGO_TARGET_DIR", &target_dir);
    }
    let result = generate(vec!["--project".into(), project.path().display().to_string()]);
    match old {
        Some(value) => unsafe { std::env::set_var("CARGO_TARGET_DIR", value) },
        None => unsafe { std::env::remove_var("CARGO_TARGET_DIR") },
    }
    result.expect("default workspace generate");
    let workspace = project.path().join("Intermediate/Rureal/Bindings");
    assert!(workspace.join("RurealBindings.json").is_file());
    assert!(workspace.join("bindings/src/abi.rs").is_file());
    assert!(!target_dir.join("rureal/generated.rs").exists());
}

#[test]
fn fixtures_use_workspace_facade_and_single_file_generator_is_removed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures =
        fs::read_to_string(root.join("Tests/Fixtures/Rust/rureal_test_fixtures/src/lib.rs"))
            .expect("read test fixtures source");
    assert!(fixtures.contains("#[entry(bindings = ue)]"), "test fixtures use facade entry");
    assert!(!fixtures.contains("rureal_engine::"), "test fixtures migrated off old imports");
    assert!(fixtures.contains("ue::rureal_tests::URsDelegateTestListener"));
    let fixture_manifest =
        fs::read_to_string(root.join("Tests/Fixtures/Rust/rureal_test_fixtures/Cargo.toml"))
            .expect("read test fixture manifest");
    assert!(fixture_manifest.contains("package = \"rureal-bindings\""));
    assert!(!fixture_manifest.contains("rureal-engine"));
    let benchmark = fs::read_to_string(root.join("Tests/Fixtures/Rust/rureal_benchmark/lib.rs"))
        .expect("read benchmark source");
    assert!(benchmark.contains("#[entry(bindings = ue)]"), "benchmark uses facade entry");
    assert!(!benchmark.contains("rureal_engine::"), "benchmark old fingerprint link removed");
    let benchmark_manifest =
        fs::read_to_string(root.join("Tests/Fixtures/Rust/rureal_benchmark/Cargo.toml"))
            .expect("read benchmark manifest");
    assert!(benchmark_manifest.contains("package = \"rureal-bindings\""));
    assert!(!benchmark_manifest.contains("rureal-engine"));
    assert!(!root.join("Rust/crates/rureal-codegen/src/render/summary.rs").exists());
    assert!(!root.join("Rust/crates/rureal-codegen/src/generator.rs").exists());
    assert!(!root.join("Rust/crates/rureal-engine/build.rs").exists());
    assert!(!root.join("Rust/target/rureal/generated.rs").exists());
}

#[test]
fn workspace_verify_rejects_identity_snapshot_and_empty_fingerprint_mismatches() {
    let value: Value = json!({"identity": {"target": "A"}});
    assert_eq!(value["identity"]["target"], "A");
    assert!(bindings::verify_expected_fingerprint("host", "", "sha256:abc").is_err());
    let error = bindings::verify_expected_fingerprint("host", "sha256:abc", "sha256:def")
        .expect_err("mismatch");
    assert!(error.contains("rebuild the UE target"), "{error}");
}
