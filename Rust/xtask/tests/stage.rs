//! `stage` 发布的集成测试。
//!
//! 使用临时目录验证投放，不打开 Unreal Editor。覆盖构建身份、
//! 清单格式化、原子写入、产物选择与加载顺序等可复现契约。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;
use xtask::artifact::{self, ArtifactExpectation};
use xtask::atomic::{self, WriteOutcome};
use xtask::identity::{self, BuildIdentity, SchemaInfo, SchemaShard};
use xtask::manifest::{self, LoadOrderEntry, Manifest};
use xtask::options::StageOptions;
use xtask::stage;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos =
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir()
            .join(format!("rureal-xtask-{label}-{}-{nanos}", std::process::id()));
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

fn sample_identity() -> BuildIdentity {
    BuildIdentity {
        ue_build_id: Some("build-42".to_string()),
        platform: "Win64".to_string(),
        arch: "x86_64".to_string(),
        target_name: Some("RurealTemplateEditor".to_string()),
        target_type: Some("Editor".to_string()),
        configuration: "Development".to_string(),
        module: "rureal_template".to_string(),
        features: vec!["editor".to_string()],
        schema_hash: Some("sha256:abc".to_string()),
        profile: "debug".to_string(),
        target_triple: Some("x86_64-pc-windows-msvc".to_string()),
    }
}

fn sample_schema() -> SchemaInfo {
    SchemaInfo {
        hash: "sha256:0123456789abcdef".to_string(),
        shards: vec![
            SchemaShard {
                name: "Engine.rureal.json".to_string(),
                hash: "sha256:1111".to_string(),
            },
            SchemaShard {
                name: "CoreUObject.rureal.json".to_string(),
                hash: "sha256:2222".to_string(),
            },
        ],
    }
}

#[test]
fn manifest_render_is_deterministic_and_parses_back() {
    let manifest = Manifest {
        name: "rureal_template".to_string(),
        library: "rureal_template-abc.dll".to_string(),
        library_hash: Some("sha256:deadbeef".to_string()),
        priority: 100,
        unloadable: true,
        dependencies: vec!["z_base".to_string(), "a_core".to_string(), "z_base".to_string()],
        identity: Some(sample_identity()),
        schema: Some(sample_schema()),
        project_managed: true,
    };

    let first = manifest.render().expect("render");
    let second = manifest.render().expect("render");
    assert_eq!(first, second, "same inputs must produce identical bytes");

    let value: serde_json::Value = serde_json::from_str(&first).expect("valid json");
    assert_eq!(value["schemaVersion"], 2);
    assert_eq!(value["identity"]["ueBuildId"], "build-42");
    assert_eq!(value["identity"]["platform"], "Win64");
    assert_eq!(value["identity"]["configuration"], "Development");
    assert_eq!(value["schema"]["shards"].as_array().expect("shards").len(), 2);
    // Dependencies are sorted and deduplicated.
    assert_eq!(value["dependencies"], json!(["a_core", "z_base"]));
    assert_eq!(value["projectManaged"], json!(true));
    assert!(first.ends_with('\n'));

    let metadata = manifest::parse_metadata(&first).expect("parse");
    assert_eq!(metadata.schema_version, 2);
    assert_eq!(metadata.name.as_deref(), Some("rureal_template"));
    assert_eq!(metadata.dependencies, vec!["a_core", "z_base"]);
    assert!(metadata.project_managed);
    assert_eq!(
        metadata.identity.and_then(|identity| identity.ue_build_id),
        Some("build-42".to_string())
    );
}

#[test]
fn v1_manifest_metadata_remains_readable() {
    let text = r#"{
        "schemaVersion": 1,
        "name": "legacy",
        "library": "legacy.dll",
        "priority": 150,
        "unloadable": false,
        "dependencies": ["base"]
    }"#;

    let metadata = manifest::parse_metadata(text).expect("v1 parses");
    assert_eq!(metadata.schema_version, 1);
    assert_eq!(metadata.name.as_deref(), Some("legacy"));
    assert_eq!(metadata.library.as_deref(), Some("legacy.dll"));
    assert_eq!(metadata.priority, 150);
    assert_eq!(metadata.unloadable, Some(false));
    assert_eq!(metadata.dependencies, vec!["base"]);
    assert!(metadata.identity.is_none());
    assert!(!metadata.project_managed);

    assert!(manifest::parse_metadata(r#"{"schemaVersion": 9}"#).is_err());
    assert!(manifest::parse_metadata(r#"{"name": "missing-version"}"#).is_err());
}

#[test]
fn uncommitted_atomic_file_is_cleaned_up() {
    let dir = TempDir::new("atomic");
    let final_path = dir.path().join("module.dll");

    let temp_path = {
        let mut file = atomic::AtomicFile::create(&final_path).expect("create temp");
        file.write_all(b"partial").expect("write");
        let temp = file.temp_path().to_path_buf();
        assert!(temp.is_file());
        // Dropping without commit simulates an interrupted write.
        temp
    };

    assert!(!temp_path.exists(), "temporary file must be removed on drop");
    assert!(!final_path.exists(), "final file must not appear before commit");
}

#[test]
fn stale_temp_cleanup_only_removes_our_expired_files() {
    let dir = TempDir::new("stale");
    let stale = dir.path().join(".module.dll.999.0.tmp");
    let other = dir.path().join(".other.dll.999.0.tmp");
    let fresh = dir.path().join(".module.dll.1.1.tmp");
    fs::write(&stale, b"stale").expect("write stale");
    fs::write(&other, b"other").expect("write other");
    fs::write(&fresh, b"fresh").expect("write fresh");

    let old = SystemTime::now() - Duration::from_secs(3600);
    let file = fs::OpenOptions::new().write(true).open(&stale).expect("open stale");
    let _ = file.set_times(fs::FileTimes::new().set_modified(old));

    let removed = atomic::cleanup_stale_temps(dir.path(), "module.dll", Duration::from_secs(60));
    assert_eq!(removed, 1);
    assert!(!stale.exists());
    assert!(other.exists(), "other modules' temps must be left alone");
    assert!(fresh.exists(), "fresh temps must be left alone");
}

#[test]
fn write_if_changed_is_a_noop_for_identical_content() {
    let dir = TempDir::new("nochange");
    let path = dir.path().join("module.RurealLoad.json");

    assert_eq!(
        atomic::write_if_changed(&path, b"stable").expect("first write"),
        WriteOutcome::Changed
    );
    let first_modified = fs::metadata(&path).expect("metadata").modified().expect("mtime");

    // Leaving a gap makes an accidental rewrite observable through mtime.
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(
        atomic::write_if_changed(&path, b"stable").expect("second write"),
        WriteOutcome::Unchanged
    );
    let second_modified = fs::metadata(&path).expect("metadata").modified().expect("mtime");

    assert_eq!(first_modified, second_modified);
    assert_eq!(fs::read(&path).expect("read"), b"stable");
}

#[test]
fn platform_and_target_triple_conflict_is_rejected() {
    let options = StageOptions::parse(vec![
        "--platform".to_string(),
        "Win64".to_string(),
        "--target-triple".to_string(),
        "aarch64-apple-darwin".to_string(),
    ])
    .expect("parse options");

    let error = identity::resolve(&options, "rureal_template").expect_err("conflict");
    assert!(error.contains("conflicts"), "{error}");
}

#[test]
fn identity_uses_target_triple_instead_of_host_platform() {
    let options = StageOptions::parse(vec![
        "--target-triple".to_string(),
        "aarch64-unknown-linux-gnu".to_string(),
        "--configuration".to_string(),
        "Shipping".to_string(),
        "--target".to_string(),
        "MyGame".to_string(),
        "--target-type".to_string(),
        "Game".to_string(),
    ])
    .expect("parse options");

    let identity = identity::resolve(&options, "mymod").expect("identity");
    // UE 5.8 的 Linux/arm64 收据和运行时根均使用独立的 LinuxArm64 平台。
    assert_eq!(identity.platform, "LinuxArm64");
    assert_eq!(identity.arch, "arm64");
    assert_eq!(identity.profile, "release");
    assert_eq!(identity.configuration, "Shipping");
    assert_eq!(identity.target_name.as_deref(), Some("MyGame"));
    assert_eq!(identity.target_type.as_deref(), Some("Game"));
    assert_eq!(identity.target_triple.as_deref(), Some("aarch64-unknown-linux-gnu"));
}

fn release_options(platform: &str, arch: &str, kind: &str) -> StageOptions {
    StageOptions::parse(
        [
            "--platform",
            platform,
            "--architecture",
            arch,
            "--target-type",
            kind,
            "--target",
            "Fixture",
            "--configuration",
            "Shipping",
            "--versioned",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    )
    .expect("stage options")
}

#[test]
fn desktop_targets_select_exact_abi_and_runtime_root() {
    for (platform, arch, triple, folder, library) in [
        ("Win64", "x64", "x86_64-pc-windows-msvc", "Win64", "sample_mod.dll"),
        ("Win64", "arm64", "aarch64-pc-windows-msvc", "Win64/arm64", "sample_mod.dll"),
        ("Mac", "x86_64", "x86_64-apple-darwin", "Mac", "libsample_mod.dylib"),
        ("Mac", "aarch64", "aarch64-apple-darwin", "Mac/arm64", "libsample_mod.dylib"),
        ("Linux", "x64", "x86_64-unknown-linux-gnu", "Linux", "libsample_mod.so"),
        ("LinuxArm64", "arm64", "aarch64-unknown-linux-gnu", "LinuxArm64", "libsample_mod.so"),
    ] {
        for kind in ["Game", "Client", "Server"] {
            let options = release_options(platform, arch, kind);
            let id = identity::resolve(&options, "sample-mod").expect("resolved target");
            assert_eq!(id.target_triple.as_deref(), Some(triple));
            assert_eq!(id.runtime_relative(), format!("Binaries/Rust/{folder}"));
            assert_eq!(id.profile, "release");
            assert_eq!(id.to_value()["targetType"], kind);
            assert_eq!(stage::library_file_name_for(platform, "sample-mod"), library);
        }
    }
    let local = identity::resolve(&StageOptions::parse(vec![]).unwrap(), "local").unwrap();
    assert_eq!(local.to_value()["targetType"], "Game");
    assert!(local.target_triple.is_some());
}

#[test]
fn rejects_ambiguous_architecture_wrong_abi_and_unbuildable_editor() {
    for (platform, arch) in
        [("Linux", "arm64"), ("LinuxArm64", "x64"), ("Win64", "arm64ec"), ("Mac", "arm64+x64")]
    {
        assert!(identity::resolve(&release_options(platform, arch, "Client"), "sample").is_err());
    }
    let mut options = release_options("Mac", "arm64", "Server");
    options.architecture = None;
    assert!(identity::resolve(&options, "sample").is_err());
    for triple in [
        "aarch64-apple-ios",
        "aarch64-linux-android",
        "x86_64-unknown-linux-musl",
        "x86_64-pc-windows-gnu",
    ] {
        assert!(identity::platform_from_triple(triple).is_none());
    }
    options.architecture = Some("arm64".into());
    options.target_triple = Some("x86_64-apple-darwin".into());
    assert!(identity::resolve(&options, "sample").is_err());
    assert!(identity::resolve(&release_options("Win64", "x64", "Editor"), "sample").is_err());
    let mut options = release_options("Win64", "x64", "Server");
    options.editor = true;
    assert!(identity::resolve(&options, "sample").is_err());
}

#[test]
fn artifact_needs_the_library_itself_in_the_target_profile_directory() {
    let dir = TempDir::new("wrong-triple");
    let triple = "aarch64-unknown-linux-gnu";
    let profile = dir.path().join(triple).join("release");
    fs::create_dir_all(&profile).unwrap();
    let wanted = profile.join("libsample.so");
    let host = dir.path().join("libsample.so");
    let sidecar = profile.join("sample.pdb");
    let wrong = profile.join("sample.dll");
    for file in [&wanted, &host, &sidecar, &wrong] {
        fs::write(file, b"fixture").unwrap();
    }
    let expectation = ArtifactExpectation {
        package: "sample",
        preferred_file_name: Some("libsample.so"),
        features: &[],
        release: true,
        target_triple: Some(triple),
    };
    let select = |library: &Path| {
        artifact::select(
            &[json!({
                "reason": "compiler-artifact", "target": { "kind": ["cdylib"], "name": "sample" },
                "profile": {"debug_assertions": false, "test": false}, "features": [],
                "filenames": [library, sidecar]
            })],
            &expectation,
        )
    };
    assert!(select(&host).is_err());
    assert!(select(&wrong).is_err());
    assert_eq!(select(&wanted).unwrap().library_path, wanted);
}

#[test]
fn library_header_must_match_the_requested_machine_and_dynamic_library_kind() {
    let mut pe = vec![0; 128];
    pe[..2].copy_from_slice(b"MZ");
    pe[60] = 64;
    pe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    pe[86..90].copy_from_slice(b"\0\x20\x0b\x02");
    let elf = b"\x7fELF\x02\x01\0\0\0\0\0\0\0\0\0\0\x03\0\xb7\0";
    let macho = b"\xcf\xfa\xed\xfe\x0c\0\0\x01\0\0\0\0\x06\0\0\0";
    for (platform, arch, bytes) in [
        ("Win64", "x64", pe.as_slice()),
        ("LinuxArm64", "arm64", elf.as_slice()),
        ("Mac", "arm64", macho.as_slice()),
    ] {
        let mut id =
            identity::resolve(&release_options(platform, arch, "Client"), "fixture").unwrap();
        artifact::verify_library(bytes, &id).unwrap();
        assert!(artifact::verify_library(&bytes[..5], &id).is_err());
        id.arch = if arch == "x64" {
            "arm64"
        } else {
            "x86_64"
        }
        .into();
        assert!(artifact::verify_library(bytes, &id).is_err());
    }
}

#[test]
fn schema_hash_mismatch_is_rejected() {
    let schema = sample_schema();
    assert!(identity::verify_schema_hash("sha256:ffff", &schema.hash).is_err());
    assert!(identity::verify_schema_hash(&schema.hash, &schema.hash).is_ok());
    assert!(
        identity::verify_schema_hash(
            schema.hash.strip_prefix("sha256:").expect("prefix"),
            &schema.hash
        )
        .is_ok()
    );
}

fn write_shard(dir: &Path, name: &str, revision: u32) {
    let shard = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.2.0",
        "engine": {
            "version": "5.8.4",
            "target": "RurealTemplateEditor",
            "targetType": "Editor",
            "configuration": "Development",
            "platform": "Win64",
            "architecture": "x64",
            "module": "Fixture"
        },
        "classes": [], "structs": [], "enums": [], "fixtureRevision": revision,
    });
    fs::write(dir.join(name), shard.to_string()).expect("shard");
}

fn manifest_identity() -> serde_json::Value {
    json!({
        "version": "5.8.4",
        "target": "RurealTemplateEditor",
        "targetType": "Editor",
        "configuration": "Development",
        "platform": "Win64",
        "architecture": "x64"
    })
}

fn write_manifest(dir: &Path, schema: &SchemaInfo, identity: serde_json::Value) {
    let shards = schema
        .shards
        .iter()
        .map(|shard| json!({ "name": shard.name, "hash": shard.hash }))
        .collect::<Vec<_>>();
    fs::write(
        dir.join(identity::SCHEMA_IDENTITY_FILE),
        json!({
            "schemaVersion": rureal_codegen::SCHEMA_VERSION,
            "irVersion": rureal_codegen::IR_VERSION,
            "exporterVersion": "RurealGlue/0.2.0",
            "identity": identity,
            "hash": schema.hash,
            "shards": shards
        })
        .to_string(),
    )
    .expect("identity file");
}

#[test]
fn corpus_rejects_unstamped_schema_v2() {
    let dir = TempDir::new("stale-corpus");
    write_shard(dir.path(), "A.rureal.json", 1);
    fs::write(dir.path().join("Z.rureal.json"), br#"{"schemaVersion":2}"#).expect("stale shard");
    let error = identity::collect_schema(dir.path()).expect_err("stale shard rejected");
    assert!(error.contains("Z.rureal.json") && error.contains("Rebuild the Unreal target"));
}

#[test]
fn corpus_identity_mismatch_is_rejected() {
    let dir = TempDir::new("corpus-identity");
    write_shard(dir.path(), "A.rureal.json", 1);
    let schema = identity::collect_schema(dir.path()).expect("schema");
    let mut identity = manifest_identity();
    identity["platform"] = json!("Linux");
    write_manifest(dir.path(), &schema, identity);

    let error = identity::verify_corpus_identity(dir.path(), &sample_identity(), &schema)
        .expect_err("platform mismatch");
    assert!(error.contains("platform"), "{error}");
}

#[test]
fn corpus_identity_missing_field_is_rejected() {
    let dir = TempDir::new("corpus-identity-missing");
    write_shard(dir.path(), "A.rureal.json", 1);
    let schema = identity::collect_schema(dir.path()).expect("schema");
    let mut identity = manifest_identity();
    identity.as_object_mut().expect("identity object").remove("architecture");
    write_manifest(dir.path(), &schema, identity);

    let error = identity::verify_corpus_identity(dir.path(), &sample_identity(), &schema)
        .expect_err("missing arch");
    assert!(error.contains("missing 'architecture'"), "{error}");
}

#[test]
fn corpus_shard_missing_from_identity_is_rejected() {
    let dir = TempDir::new("corpus-shards");
    write_shard(dir.path(), "A.rureal.json", 1);
    write_shard(dir.path(), "B.rureal.json", 1);
    let schema = identity::collect_schema(dir.path()).expect("schema");
    let a = schema.shards.iter().find(|shard| shard.name == "A.rureal.json").expect("A shard");

    fs::write(
        dir.path().join(identity::SCHEMA_IDENTITY_FILE),
        json!({
            "schemaVersion": rureal_codegen::SCHEMA_VERSION,
            "irVersion": rureal_codegen::IR_VERSION,
            "exporterVersion": "RurealGlue/0.2.0",
            "identity": manifest_identity(),
            "hash": schema.hash,
            "shards": [ { "name": a.name, "hash": a.hash } ]
        })
        .to_string(),
    )
    .expect("identity file");

    let error = identity::verify_corpus_identity(dir.path(), &sample_identity(), &schema)
        .expect_err("missing shard");
    assert!(error.contains("missing from the published identity"), "{error}");
}

#[test]
fn corpus_missing_corrupt_or_mixed_snapshot_is_rejected() {
    let dir = TempDir::new("corpus-missing-manifest");
    write_shard(dir.path(), "A.rureal.json", 1);
    let schema = identity::collect_schema(dir.path()).expect("schema");
    let error = identity::verify_corpus_identity(dir.path(), &sample_identity(), &schema)
        .expect_err("missing manifest");
    assert!(error.contains("missing schema identity"), "{error}");

    let dir = TempDir::new("corpus-corrupt-manifest");
    write_shard(dir.path(), "A.rureal.json", 1);
    let schema = identity::collect_schema(dir.path()).expect("schema");
    fs::write(dir.path().join(identity::SCHEMA_IDENTITY_FILE), b"{not json")
        .expect("corrupt manifest");
    let error = identity::verify_corpus_identity(dir.path(), &sample_identity(), &schema)
        .expect_err("corrupt manifest");
    assert!(error.contains("invalid JSON"), "{error}");

    let dir = TempDir::new("corpus-mixed");
    write_shard(dir.path(), "A.rureal.json", 1);
    let mut mixed = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.2.0",
        "engine": {
            "version": "5.8.4",
            "target": "RurealTemplateEditor",
            "targetType": "Game",
            "configuration": "Development",
            "platform": "Win64",
            "architecture": "x64",
            "module": "Fixture"
        },
        "classes": [], "structs": [], "enums": []
    });
    fs::write(dir.path().join("B.rureal.json"), mixed.to_string()).expect("mixed shard");
    let schema = identity::collect_schema(dir.path()).expect("schema");
    write_manifest(dir.path(), &schema, manifest_identity());
    let error = identity::verify_corpus_identity(dir.path(), &sample_identity(), &schema)
        .expect_err("mixed identity");
    assert!(error.contains("mixed reflection snapshot identity"), "{error}");
    assert!(error.contains("targetType"), "{error}");
    mixed = json!({});
    let _ = mixed;
}

#[test]
fn artifact_selection_validates_package_profile_and_features() {
    let dir = TempDir::new("artifact");
    let file_name = stage::library_file_name("rureal_template");
    let library = dir.path().join(&file_name);
    fs::write(&library, b"binary").expect("library");

    let artifacts = vec![json!({
        "reason": "compiler-artifact",
        "package_id": "path+file:///x#0.1.0",
        "target": {
            "kind": ["cdylib"],
            "crate_types": ["cdylib"],
            "name": "rureal_template"
        },
        "profile": {
            "opt_level": "0",
            "debuginfo": 0,
            "debug_assertions": true,
            "test": false
        },
        "features": ["default", "editor"],
        "filenames": [library.to_string_lossy().to_string()],
        "fresh": true
    })];

    let features = vec!["editor".to_string()];
    let expectation = ArtifactExpectation {
        package: "rureal_template",
        preferred_file_name: Some(&file_name),
        features: &features,
        release: false,
        target_triple: None,
    };
    let built = artifact::select(&artifacts, &expectation).expect("select");
    assert_eq!(built.library_path, library);
    assert_eq!(built.file_name, file_name);
    assert!(built.fresh);

    // A requested feature that Cargo did not report must fail rather than
    // silently publish a differently configured library.
    let missing = vec!["missing-feature".to_string()];
    let missing_expectation = ArtifactExpectation {
        package: "rureal_template",
        preferred_file_name: Some(&file_name),
        features: &missing,
        release: false,
        target_triple: None,
    };
    assert!(artifact::select(&artifacts, &missing_expectation).is_err());

    // A release expectation must not accept a debug artifact.
    let release_expectation = ArtifactExpectation {
        package: "rureal_template",
        preferred_file_name: Some(&file_name),
        features: &features,
        release: true,
        target_triple: None,
    };
    assert!(artifact::select(&artifacts, &release_expectation).is_err());

    // A different package must not borrow another crate's artifact.
    let other_expectation = ArtifactExpectation {
        package: "other_module",
        preferred_file_name: Some(&file_name),
        features: &features,
        release: false,
        target_triple: None,
    };
    assert!(artifact::select(&artifacts, &other_expectation).is_err());
}

#[test]
fn load_order_is_stable_and_detects_missing_dependencies_and_cycles() {
    let a = LoadOrderEntry {
        name: "A".to_string(),
        library: "a.dll".to_string(),
        priority: 100,
        unloadable: true,
        manifest: "A.RurealLoad.json".to_string(),
        dependencies: Vec::new(),
    };
    let b = LoadOrderEntry {
        name: "B".to_string(),
        library: "b.dll".to_string(),
        priority: 100,
        unloadable: true,
        manifest: "B.RurealLoad.json".to_string(),
        dependencies: vec!["A".to_string()],
    };

    let ordered = manifest::build_load_order(vec![b.clone(), a.clone()]).expect("order");
    assert_eq!(ordered.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);

    let missing = LoadOrderEntry {
        name: "C".to_string(),
        library: "c.dll".to_string(),
        priority: 100,
        unloadable: true,
        manifest: "C.RurealLoad.json".to_string(),
        dependencies: vec!["missing".to_string()],
    };
    assert!(manifest::build_load_order(vec![missing]).is_err());

    let left = LoadOrderEntry {
        name: "Left".to_string(),
        library: "left.dll".to_string(),
        priority: 100,
        unloadable: true,
        manifest: "Left.RurealLoad.json".to_string(),
        dependencies: vec!["Right".to_string()],
    };
    let right = LoadOrderEntry {
        name: "Right".to_string(),
        library: "right.dll".to_string(),
        priority: 100,
        unloadable: true,
        manifest: "Right.RurealLoad.json".to_string(),
        dependencies: vec!["Left".to_string()],
    };
    assert!(manifest::build_load_order(vec![left, right]).is_err());

    let rendered = manifest::render_load_order("Win64", &ordered).expect("render");
    let value: serde_json::Value = serde_json::from_str(&rendered).expect("json");
    assert_eq!(value["schemaVersion"], 1);
    assert_eq!(value["platform"], "Win64");
    assert_eq!(value["modules"][0]["name"], "A");
    assert_eq!(value["modules"][1]["dependencies"], json!(["A"]));
}

#[test]
fn versioned_library_names_are_content_addressed() {
    let library_name = stage::library_file_name("rureal_template");
    let first = manifest::versioned_library_name(&library_name, "sha256:abc123456789");
    let second = manifest::versioned_library_name(&library_name, "sha256:abc123456789");
    let third = manifest::versioned_library_name(&library_name, "sha256:def456");

    assert_eq!(first, second, "same content must reuse the same staged name");
    assert_ne!(first, third, "changed content must get a new staged name");
    assert!(first.contains("abc123456789"));
}

#[test]
fn concurrent_distinct_module_writes_do_not_interfere() {
    let dir = TempDir::new("parallel");
    let first_path = dir.path().join("editor_module.dll");
    let second_path = dir.path().join("game_module.dll");

    let mut first = atomic::AtomicFile::create(&first_path).expect("first temp");
    let mut second = atomic::AtomicFile::create(&second_path).expect("second temp");
    assert_ne!(
        first.temp_path(),
        second.temp_path(),
        "concurrent writers must get distinct temp files"
    );

    first.write_all(b"editor").expect("write first");
    second.write_all(b"game").expect("write second");
    first.commit().expect("commit first");
    second.commit().expect("commit second");

    assert_eq!(fs::read(&first_path).expect("read first"), b"editor");
    assert_eq!(fs::read(&second_path).expect("read second"), b"game");
}

#[test]
fn pruning_versioned_libraries_keeps_current_and_other_modules_files() {
    let dir = TempDir::new("prune");
    let current = "module-0000000000000001.dll";
    for tag in ["0000000000000002", "0000000000000003", "0000000000000004"] {
        fs::write(dir.path().join(format!("module-{tag}.dll")), b"old").expect("versioned");
    }
    fs::write(dir.path().join(current), b"current").expect("current");
    let non_hex = dir.path().join("module-not-a-content-hash.dll");
    fs::write(&non_hex, b"other").expect("non-hex");
    let unrelated = dir.path().join("other_module.dll");
    fs::write(&unrelated, b"unrelated").expect("unrelated");

    stage::prune_versioned_libraries(dir.path(), "module.dll", 2, current);

    assert!(dir.path().join(current).exists(), "current library must be kept");
    assert!(non_hex.exists(), "non-content-addressed files must not be pruned");
    assert!(unrelated.exists(), "other modules' files must not be pruned");

    let versioned = fs::read_dir(dir.path())
        .expect("read dir")
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(tag) = name.strip_prefix("module-").and_then(|rest| rest.strip_suffix(".dll"))
            else {
                return false;
            };
            !tag.is_empty()
                && tag.len() <= 16
                && tag.chars().all(|character| character.is_ascii_hexdigit())
        })
        .count();
    assert_eq!(versioned, 2, "keep should count the current file plus keep - 1 others");
}

#[test]
fn schema_collection_is_deterministic_and_content_addressed() {
    let dir = TempDir::new("schema");
    write_shard(dir.path(), "Z.rureal.json", 1);
    write_shard(dir.path(), "A.rureal.json", 1);
    fs::write(dir.path().join("ignore.json"), b"{\"ignored\":true}").expect("ignored");

    let first = identity::collect_schema(dir.path()).expect("first");
    let second = identity::collect_schema(dir.path()).expect("second");
    assert_eq!(first, second);
    assert_eq!(
        first.shards.iter().map(|shard| shard.name.as_str()).collect::<Vec<_>>(),
        ["A.rureal.json", "Z.rureal.json"]
    );

    write_shard(dir.path(), "A.rureal.json", 2);
    let changed = identity::collect_schema(dir.path()).expect("changed");
    assert_ne!(first.hash, changed.hash);
}

fn temporary_fixture_args() -> Vec<String> {
    [
        "--temporary-fixture",
        "--versioned",
        "--offline",
        "--project",
        ".",
        "--manifest",
        "Tests/Fixtures/Rust/rureal_test_fixtures/Cargo.toml",
        "--target",
        "RurealTemplateEditor",
        "--target-type",
        "Editor",
        "--platform",
        "Win64",
        "--configuration",
        "Development",
        "--architecture",
        "x86_64",
        "--ubt-metadata",
        "Intermediate/Build/Win64/x64/RurealTemplateEditor/Development/TargetMetadata.json",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

#[test]
fn temporary_fixture_rejects_discovery_and_unsafe_modes() {
    let args = temporary_fixture_args();
    let options = StageOptions::parse(args.clone()).unwrap();
    assert!(options.temporary_fixture);
    assert!(stage::watch(&options).unwrap_err().contains("--temporary-fixture"));
    for flag in
        ["--manifest", "--project", "--target", "--target-type", "--ubt-metadata", "--versioned"]
    {
        let mut invalid = args.clone();
        let i = invalid.iter().position(|s| s == flag).unwrap();
        invalid.remove(i);
        if flag != "--versioned" {
            invalid.remove(i);
        }
        assert!(StageOptions::parse(invalid).is_err(), "missing {flag}");
    }
    for extra in [
        "--all",
        "--package game",
        "--module game",
        "--load-order",
        "--load-order-only",
        "--target-type Game --editor",
        "--target-type Server",
        "--target-type Client",
    ] {
        let mut invalid = args.clone();
        invalid.extend(extra.split_whitespace().map(str::to_owned));
        assert!(StageOptions::parse(invalid).is_err(), "{extra}");
    }
    let dir = TempDir::new("fixture-selection");
    let mut options = options;
    let accepted = [
        "rureal_test_fixtures",
        "rureal_benchmark",
        "rureal_fingerprint_missing",
        "rureal_fingerprint_empty",
        "rureal_fingerprint_mismatch",
        "rureal_fingerprint_match",
    ];
    for name in accepted.into_iter().chain(["my_module", "rureal_fingerprint_unknown"]) {
        let path = dir.path().join("Tests/Fixtures/Rust").join(name).join("Cargo.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("[package]\nname = \"{name}\"\n")).unwrap();
        options.manifest = Some(path);
        assert_eq!(
            stage::resolve_stage_targets(&options, dir.path()).is_ok(),
            accepted.contains(&name),
            "{name}"
        );
    }
    // 指纹变体只能从对应目录的独立夹具清单位置读取。
    let wrong_directory = dir.path().join("Tests/Fixtures/Rust/renamed/Cargo.toml");
    fs::create_dir_all(wrong_directory.parent().unwrap()).unwrap();
    fs::write(&wrong_directory, "[package]\nname = \"rureal_fingerprint_match\"\n").unwrap();
    options.manifest = Some(wrong_directory);
    assert!(stage::resolve_stage_targets(&options, dir.path()).is_err());
    options.manifest = None;
    options.all = true;
    options.project_root = Some(dir.path().to_owned());
    options.ubt_metadata = Some(dir.path().join("TargetMetadata.json"));
    assert!(stage::resolve_stage_targets(&options, dir.path()).is_err());
}

#[test]
fn fingerprint_fixture_crates_are_isolated_and_export_minimal_contract() {
    let plugin_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = plugin_root.join("Tests/Fixtures/Rust");
    let workspace = fs::read_to_string(plugin_root.join("Rust/Cargo.toml")).unwrap();
    let cases = [
        ("rureal_fingerprint_missing", false),
        ("rureal_fingerprint_empty", true),
        ("rureal_fingerprint_mismatch", true),
        ("rureal_fingerprint_match", true),
    ];
    for (name, exports_fingerprint) in cases {
        let directory = fixtures.join(name);
        let manifest = fs::read_to_string(directory.join("Cargo.toml")).unwrap();
        let source = fs::read_to_string(directory.join("src/lib.rs")).unwrap();
        assert!(manifest.contains(&format!("name = \"{name}\"")), "{name}");
        assert!(
            manifest.lines().any(|line| line.trim() == "[workspace]"),
            "{name} must be a standalone workspace"
        );
        assert!(source.contains("fn rureal_abi_version"), "{name}");
        assert!(source.contains("fn rureal_entry"), "{name}");
        assert!(source.contains("RUREAL_FINGERPRINT_MARKER_DIR"), "{name}");
        assert_eq!(
            source.contains("fn rureal_generated_abi_fingerprint"),
            exports_fingerprint,
            "{name}"
        );
        assert!(!workspace.contains(name), "{name} must stay out of the release workspace");
    }
    let matching = fs::read_to_string(fixtures.join("rureal_fingerprint_match/build.rs")).unwrap();
    assert!(matching.contains("RurealGeneratedAbiFingerprint"));
    assert!(matching.contains("RUREAL_FIXTURE_ABI_FINGERPRINT"));
}

// 用独立的无依赖 cdylib 走完整投放流程，避免依赖 UE、真实收据或交叉编译工具链。
#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
#[test]
fn temporary_fixture_validates_but_does_not_publish_either_receipt() {
    let dir = TempDir::new("temporary");
    let root = dir.path();
    let mut args = temporary_fixture_args();
    let options = StageOptions::parse(args.clone()).unwrap();
    let manifest = root.join(options.manifest.unwrap());
    let fixture = manifest.parent().unwrap();
    fs::create_dir_all(fixture.join("src")).unwrap();
    fs::write(&manifest, "[package]\nname = \"rureal_test_fixtures\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n[workspace]\n").unwrap();
    fs::write(fixture.join("src/lib.rs"), "#[unsafe(no_mangle)] pub extern \"C\" fn probe() {}")
        .unwrap();
    let reflection = root.join("Intermediate/Rureal/Reflection");
    fs::create_dir_all(&reflection).unwrap();
    write_shard(&reflection, "Probe.rureal.json", 1);
    let schema = identity::collect_schema(&reflection).unwrap();
    write_manifest(&reflection, &schema, manifest_identity());
    let target = root.join("Binaries/Win64/RurealTemplateEditor.target");
    let metadata = root.join(options.ubt_metadata.unwrap());
    let other = target.with_file_name("OtherEditor.target");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::create_dir_all(metadata.parent().unwrap()).unwrap();
    fs::write(&other, b"unrelated").unwrap();
    let runtime = root.join("Binaries/Rust/Win64");
    let mut receipt = json!({
        "TargetName":"RurealTemplateEditor", "TargetType":"Editor", "Configuration":"Development",
        "Platform":"Win64", "Architecture":"x64", "Version":{"BuildId":"build-42"},
        "RuntimeDependencies":[]
    });
    let mut nested = receipt.clone();
    nested["TargetType"] = json!(1);
    nested["Architectures"] = json!({"Architectures":["x64"]});
    for name in ["my_module.dll", "rureal_test_fixtures-0123456789abcdef.dll"] {
        receipt["RuntimeDependencies"].as_array_mut().unwrap().push(json!({
            "Path":format!("$(ProjectDir)/Binaries/Rust/Win64/{name}"), "Type":"NonUFS"
        }));
        nested["RuntimeDependencies"]
            .as_array_mut()
            .unwrap()
            .push(json!({"Path":runtime.join(name), "Type":1}));
    }
    let meta = json!({"ReceiptFile":target, "Receipt":nested});
    let run = |args: &[String], error: Option<&str>| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(root)
            .arg("stage")
            .args(args)
            .env_remove("RUREAL_REFLECTION_DIR")
            .env_remove("RUREAL_UE_BUILD_ID")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), error.is_none(), "{stderr}");
        if let Some(expected) = error {
            assert!(stderr.contains(expected), "{stderr}");
        }
        assert_eq!(fs::read(&other).unwrap(), b"unrelated");
    };
    fs::write(&target, receipt.to_string()).unwrap();
    let mut wrong = meta.clone();
    wrong["ReceiptFile"] = json!(other);
    fs::write(&metadata, wrong.to_string()).unwrap();
    run(&args, Some("does not point to"));
    fs::write(&metadata, meta.to_string()).unwrap();
    let mut conflict = args.clone();
    conflict.extend(["--ue-build-id".into(), "wrong".into()]);
    run(&conflict, Some("UE build id conflicts"));
    assert!(!runtime.exists());
    run(&args, None);
    assert_eq!(fs::read(&target).unwrap(), receipt.to_string().as_bytes());
    assert_eq!(fs::read(&metadata).unwrap(), meta.to_string().as_bytes());
    let load = runtime.join("rureal_test_fixtures.Development.Editor.RurealLoad.json");
    let staged = manifest::parse_metadata(&fs::read_to_string(load).unwrap()).unwrap();
    let library = staged.library.unwrap();
    assert!(runtime.join(&library).is_file());
    assert_eq!(staged.identity.unwrap().ue_build_id.as_deref(), Some("build-42"));

    args.retain(|arg| arg != "--temporary-fixture");
    run(&args, None);
    for (path, pointer) in
        [(target, "/RuntimeDependencies"), (metadata, "/Receipt/RuntimeDependencies")]
    {
        let data: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let entries = data.pointer(pointer).unwrap().as_array().unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[0]["Path"].as_str().unwrap().ends_with("my_module.dll"));
        assert!(
            entries[1]["Path"]
                .as_str()
                .unwrap()
                .ends_with("rureal_test_fixtures.Development.Editor.RurealLoad.json")
        );
        assert!(entries[2]["Path"].as_str().unwrap().ends_with(&library));
    }
}
