//! ABI fingerprint contract, snapshot validation and generated constant checks.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::{
    CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION, IR_VERSION, SCHEMA_VERSION,
    abi_fingerprint_inputs, artifact_abi_fingerprint, generate_split_files,
    snapshot_abi_fingerprint,
};
use rureal_ir::{AbiFingerprintInputs, TypeDef, parse_snapshot};
use serde_json::{Value, json};

use common::{class, field, property, scalar, snapshot, structure};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
    fn new(label: &str) -> Self {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("rureal-codegen-abi-fingerprint")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&directory).expect("create scratch directory");
        Self(directory)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn shard(extra_properties: Vec<Value>) -> Value {
    let mut properties = vec![property("Health", scalar("Double"))];
    properties.extend(extra_properties);
    snapshot(vec![
        class("UActorFixture", "/Script/Fixture.ActorFixture", properties, Vec::new()),
        structure("FItem", "/Script/Fixture.FItem", vec![field("Count", scalar("Int32"))]),
    ])
}

fn parse(source: &str, shard: &Value) -> rureal_ir::RurealSnapshot {
    parse_snapshot(source, &shard.to_string()).expect("fixture snapshot")
}

fn extract_fingerprint(source: &str) -> String {
    let marker = "RUREAL_ABI_FINGERPRINT";
    let start = source.find(marker).expect("embedded fingerprint constant");
    let rest = &source[start..];
    let quote = rest.find('"').expect("fingerprint literal start");
    let rest = &rest[quote + 1..];
    let end = rest.find('"').expect("fingerprint literal end");
    rest[..end].to_string()
}

#[test]
fn snapshot_fingerprint_is_stable_and_sensitive_to_protected_inputs() {
    let base_shard = shard(Vec::new());
    let snapshot = parse("Fixture.rureal.json", &base_shard);
    let inputs = abi_fingerprint_inputs();
    assert_eq!(inputs.host_abi_version, HOST_ABI_VERSION);
    assert_eq!(inputs.host_abi_version, rureal_sys::ABI_VERSION as u32);
    assert_eq!(inputs.descriptor_abi_version, DESCRIPTOR_ABI_VERSION);
    assert_eq!(inputs.descriptor_abi_version, rureal_sys::SCRIPT_TYPE_ABI_VERSION as u32);
    assert_eq!(inputs.codegen_version, CODEGEN_VERSION);
    assert_eq!(CODEGEN_VERSION, env!("CARGO_PKG_VERSION"));

    let base = snapshot_abi_fingerprint(&snapshot).expect("baseline fingerprint");
    assert!(base.starts_with("sha256:"));
    assert_eq!(base.len(), "sha256:".len() + 64);
    assert_eq!(base, rureal_ir::abi_fingerprint(&snapshot, &inputs).unwrap());
    assert_eq!(base, snapshot_abi_fingerprint(&parse("Fixture.rureal.json", &base_shard)).unwrap());

    let mut changed = snapshot.clone();
    changed.engine.version = "5.9".to_string();
    assert_ne!(base, snapshot_abi_fingerprint(&changed).unwrap());

    let mut changed = snapshot.clone();
    let class = changed
        .types
        .iter_mut()
        .find_map(|definition| match definition {
            TypeDef::Class(class) => Some(class),
            _ => None,
        })
        .expect("class fixture");
    class.properties[0].name = "Mana".to_string();
    assert_ne!(base, snapshot_abi_fingerprint(&changed).unwrap());

    let mut changed = snapshot.clone();
    changed
        .capabilities
        .as_mut()
        .expect("capabilities fixture")
        .protocol
        .push("data-codec-v2".to_string());
    assert_ne!(base, snapshot_abi_fingerprint(&changed).unwrap());

    let codegen_changed = AbiFingerprintInputs {
        codegen_version: "0.2.0",
        ..inputs.clone()
    };
    assert_ne!(base, rureal_ir::abi_fingerprint(&snapshot, &codegen_changed).unwrap());

    let host_changed = AbiFingerprintInputs {
        host_abi_version: HOST_ABI_VERSION + 1,
        ..inputs.clone()
    };
    assert_ne!(base, rureal_ir::abi_fingerprint(&snapshot, &host_changed).unwrap());

    let descriptor_changed = AbiFingerprintInputs {
        descriptor_abi_version: DESCRIPTOR_ABI_VERSION + 1,
        ..inputs
    };
    assert_ne!(base, rureal_ir::abi_fingerprint(&snapshot, &descriptor_changed).unwrap());
}

#[test]
fn matching_snapshot_fingerprint_succeeds_and_is_embedded() {
    let base = shard(Vec::new());
    let computed = snapshot_abi_fingerprint(&parse("Fixture.rureal.json", &base)).unwrap();
    let mut accepted = base.clone();
    accepted["abiFingerprint"] = json!(computed);

    let directory = ScratchDirectory::new("matching");
    fs::write(directory.path().join("Fixture.rureal.json"), accepted.to_string())
        .expect("write matching shard");
    common::write_manifest(directory.path());
    let output = directory.path().join("generated");
    let (generated, report) = common::generate_split_tree_with_report(directory.path(), &output)
        .expect("matching fingerprint succeeds");

    assert_eq!(report.abi_fingerprint, computed);
    assert_eq!(report.shard_fingerprints.len(), 1);
    assert_eq!(report.shard_fingerprints[0].fingerprint, computed);
    assert!(report.shard_fingerprints[0].source.ends_with("Fixture.rureal.json"));

    let source = &generated.source;
    assert_eq!(extract_fingerprint(&source), computed);
    for expected in [
        format!("pub const RUREAL_CODEGEN_VERSION: &str = {CODEGEN_VERSION:?};"),
        format!("pub const RUREAL_SCHEMA_VERSION: u64 = {SCHEMA_VERSION};"),
        format!("pub const RUREAL_IR_VERSION: u64 = {IR_VERSION};"),
        format!("pub const RUREAL_HOST_ABI_VERSION: u32 = {HOST_ABI_VERSION};"),
        format!("pub const RUREAL_DESCRIPTOR_ABI_VERSION: u32 = {DESCRIPTOR_ABI_VERSION};"),
    ] {
        assert!(source.contains(&expected), "missing {expected}");
    }
}

#[test]
fn missing_snapshot_fingerprint_is_computed_and_embedded() {
    let base = shard(Vec::new());
    let computed = snapshot_abi_fingerprint(&parse("Fixture.rureal.json", &base)).unwrap();

    let directory = ScratchDirectory::new("missing");
    fs::write(directory.path().join("Fixture.rureal.json"), base.to_string())
        .expect("write shard without fingerprint");
    common::write_manifest(directory.path());
    let output = directory.path().join("generated");
    let (generated, report) = common::generate_split_tree_with_report(directory.path(), &output)
        .expect("missing fingerprint succeeds");

    assert_eq!(report.abi_fingerprint, computed);
    assert!(computed.starts_with("sha256:"));
    let source = &generated.source;
    assert_eq!(extract_fingerprint(&source), computed);
}

#[test]
fn mismatched_snapshot_fingerprint_is_rejected_without_writing_output() {
    let base = shard(Vec::new());
    let computed = snapshot_abi_fingerprint(&parse("Fixture.rureal.json", &base)).unwrap();
    let expected = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
    let mut rejected = base.clone();
    rejected["abiFingerprint"] = json!(expected);

    let directory = ScratchDirectory::new("mismatch");
    fs::write(directory.path().join("Fixture.rureal.json"), rejected.to_string())
        .expect("write mismatched shard");
    common::write_manifest(directory.path());
    let output = directory.path().join("generated");
    let error =
        generate_split_files(directory.path(), &output, &[]).expect_err("mismatch must fail");

    assert!(error.contains("Fixture.rureal.json"), "{error}");
    assert!(error.contains("[abi_fingerprint_mismatch]"), "{error}");
    assert!(error.contains(expected), "{error}");
    assert!(error.contains(&computed), "{error}");
    assert!(error.contains("Rebuild"), "{error}");
    assert!(error.contains("re-export"), "{error}");
    assert!(!output.exists());
}

#[test]
fn generated_artifact_fingerprint_is_deterministic_and_tracks_input_changes() {
    let first_directory = ScratchDirectory::new("artifact-first");
    fs::write(first_directory.path().join("Fixture.rureal.json"), shard(Vec::new()).to_string())
        .expect("write first shard");
    common::write_manifest(first_directory.path());
    let first_output = first_directory.path().join("generated");
    let (first_generated, first_report) =
        common::generate_split_tree_with_report(first_directory.path(), &first_output)
            .expect("first generation");
    let first_source = &first_generated.source;

    let (repeated, repeat) =
        common::generate_split_tree_with_report(first_directory.path(), &first_output)
            .expect("repeat generation");
    assert!(!repeat.changed);
    assert_eq!(first_report.abi_fingerprint, repeat.abi_fingerprint);
    assert_eq!(first_generated.files, repeated.files);

    let mut changed = shard(Vec::new());
    changed["types"][0]["properties"][0]["name"] = json!("Mana");
    let second_directory = ScratchDirectory::new("artifact-second");
    fs::write(second_directory.path().join("Fixture.rureal.json"), changed.to_string())
        .expect("write changed shard");
    common::write_manifest(second_directory.path());
    let second_output = second_directory.path().join("generated");
    let (second_generated, second_report) =
        common::generate_split_tree_with_report(second_directory.path(), &second_output)
            .expect("second generation");
    let second_source = &second_generated.source;

    assert_ne!(first_report.abi_fingerprint, second_report.abi_fingerprint);
    assert_ne!(extract_fingerprint(first_source), extract_fingerprint(second_source));
}

#[test]
fn multiple_shards_validate_per_source_and_combine_artifact_fingerprint() {
    let first = shard(Vec::new());
    let mut second = snapshot(vec![class(
        "UOtherFixture",
        "/Script/Other.UOtherFixture",
        vec![property("Value", scalar("Int32"))],
        Vec::new(),
    )]);
    second["engine"]["module"] = json!("Other");
    let _ = &second;
    let first_fingerprint = snapshot_abi_fingerprint(&parse("A.rureal.json", &first)).unwrap();
    let second_fingerprint = snapshot_abi_fingerprint(&parse("B.rureal.json", &second)).unwrap();
    assert_eq!(
        artifact_abi_fingerprint(&[first_fingerprint.clone(), second_fingerprint.clone()]),
        artifact_abi_fingerprint(&[second_fingerprint.clone(), first_fingerprint.clone()])
    );
    let expected_artifact =
        artifact_abi_fingerprint(&[first_fingerprint.clone(), second_fingerprint.clone()]);

    let directory = ScratchDirectory::new("multi");
    fs::write(directory.path().join("A.rureal.json"), first.to_string())
        .expect("write first shard");
    fs::write(directory.path().join("B.rureal.json"), second.to_string())
        .expect("write second shard");
    common::write_manifest(directory.path());
    let output = directory.path().join("generated");
    let (generated, report) = common::generate_split_tree_with_report(directory.path(), &output)
        .expect("multi-shard generation");

    assert_eq!(report.shard_fingerprints.len(), 2);
    assert!(report.shard_fingerprints[0].source.ends_with("A.rureal.json"));
    assert_eq!(report.shard_fingerprints[0].fingerprint, first_fingerprint);
    assert!(report.shard_fingerprints[1].source.ends_with("B.rureal.json"));
    assert_eq!(report.shard_fingerprints[1].fingerprint, second_fingerprint);
    assert_eq!(report.abi_fingerprint, expected_artifact);
    assert_ne!(report.abi_fingerprint, first_fingerprint);
    let source = &generated.source;
    assert_eq!(extract_fingerprint(source), expected_artifact);

    let mismatch_directory = ScratchDirectory::new("multi-mismatch");
    fs::write(mismatch_directory.path().join("A.rureal.json"), first.to_string())
        .expect("write first shard");
    let mut bad_second = second;
    bad_second["abiFingerprint"] = json!("sha256:deadbeef");
    fs::write(mismatch_directory.path().join("B.rureal.json"), bad_second.to_string())
        .expect("write mismatched second shard");
    common::write_manifest(mismatch_directory.path());
    let mismatch_output = mismatch_directory.path().join("generated");
    let error = generate_split_files(mismatch_directory.path(), &mismatch_output, &[])
        .expect_err("mismatched shard fails");
    assert!(error.contains("B.rureal.json"), "{error}");
    assert!(error.contains("expected sha256:deadbeef"), "{error}");
    assert!(error.contains(&second_fingerprint), "{error}");
    assert!(error.contains("[abi_fingerprint_mismatch]"), "{error}");
    assert!(!mismatch_output.exists());
}

#[test]
fn legacy_v2_snapshot_is_rejected_without_writing_output() {
    let directory = ScratchDirectory::new("legacy-rejected");
    let legacy = json!({
        "schemaVersion": 2,
        "irVersion": 1,
        "module": "Fixture",
        "classes": [{
            "name": "LegacyFixture",
            "path": "/Script/Fixture.LegacyFixture",
            "interfaces": [],
            "properties": [{
                "name": "Health",
                "type": {"kind": "double"},
                "metadata": {"Category": "Fixture"}
            }],
            "functions": []
        }],
        "structs": [],
        "enums": []
    });
    fs::write(directory.path().join("Legacy.rureal.json"), legacy.to_string())
        .expect("write legacy shard");
    common::write_manifest(directory.path());
    let output = directory.path().join("generated");

    let error = generate_split_files(directory.path(), &output, &[])
        .expect_err("schema v2 must be rejected");
    assert!(error.contains("Legacy.rureal.json"), "{error}");
    assert!(error.contains("[incompatible_version]"), "{error}");
    assert!(
        error.contains(&format!("expected schemaVersion {SCHEMA_VERSION}, irVersion {IR_VERSION}")),
        "{error}"
    );
    assert!(error.contains("got schemaVersion 2, irVersion 1"), "{error}");
    assert!(error.contains("Rebuild the Unreal target"), "{error}");
    assert!(error.contains("regenerate the bindings"), "{error}");
    assert!(!output.exists());
}
