//! P2 contracts: module ownership coverage, strict snapshot pairing and
//! evidence-driven metadata-only structs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::{SCHEMA_VERSION, validate_corpus};
use serde_json::{Value, json};

use common::{class, enum_type, enumeration, property, scalar, snapshot, struct_type, variant};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.0.join(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch(label: &str) -> Scratch {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("rureal-codegen-p2").join(
            format!("{label}-{}-{}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::Relaxed)),
        );
    fs::create_dir_all(&directory).expect("create scratch directory");
    Scratch(directory)
}

fn write_single_shard(directory: &Path, value: &Value) {
    fs::write(directory.join("Fixture.rureal.json"), value.to_string()).expect("write shard");
    common::write_manifest(directory);
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).expect("read json")).expect("parse json")
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, value.to_string()).expect("write json");
}

#[test]
fn module_manifest_coverage_and_readonly_ownership_are_enforced() {
    let directory = scratch("module-manifest");
    let shard =
        snapshot(vec![class("UP2Actor", "/Script/Fixture.P2Actor", Vec::new(), Vec::new())]);
    write_single_shard(&directory.0, &shard);
    validate_corpus(&directory.0).expect("complete corpus validates");

    let modules_path = directory.join("RurealModules.json");
    let original_modules = read_json(&modules_path);

    fs::remove_file(&modules_path).expect("remove module manifest");
    let error = validate_corpus(&directory.0).expect_err("missing module manifest must fail");
    assert!(error.contains("missing module manifest"), "{error}");
    write_json(&modules_path, &original_modules);

    let mut mismatched_identity = original_modules.clone();
    mismatched_identity["identity"]["targetType"] = json!("Game");
    write_json(&modules_path, &mismatched_identity);
    let error = validate_corpus(&directory.0).expect_err("mixed identity must fail");
    assert!(error.contains("mixed_module_manifest"), "{error}");
    write_json(&modules_path, &original_modules);

    let mut wrong_empty = original_modules.clone();
    wrong_empty["modules"][0]["empty"] = json!(true);
    write_json(&modules_path, &wrong_empty);
    let error = validate_corpus(&directory.0).expect_err("empty flag mismatch must fail");
    assert!(error.contains("module_empty_mismatch"), "{error}");
    write_json(&modules_path, &original_modules);

    let mut wrong_package = original_modules.clone();
    wrong_package["modules"][0]["packages"] = json!(["/Script/Other"]);
    write_json(&modules_path, &wrong_package);
    let error = validate_corpus(&directory.0).expect_err("package ownership mismatch must fail");
    assert!(error.contains("module_ownership_mismatch"), "{error}");
    write_json(&modules_path, &original_modules);

    // Previous schema/IR pair is rejected by the new reader even when hashes are
    // recomputed, so old and new exporter/reader generations cannot be mixed.
    let mut previous = shard.clone();
    previous["schemaVersion"] = json!(SCHEMA_VERSION - 1);
    fs::write(directory.join("Fixture.rureal.json"), previous.to_string())
        .expect("write previous shard");
    common::write_manifest(&directory.0);
    let error = validate_corpus(&directory.0).expect_err("previous paired snapshot must fail");
    assert!(error.contains("incompatible_version"), "{error}");
    assert!(error.contains("Fixture.rureal.json"), "{error}");
}

#[test]
fn module_coverage_mismatch_is_rejected() {
    let directory = scratch("module-coverage");
    let first = snapshot(vec![class("UOne", "/Script/One.UOne", Vec::new(), Vec::new())]);
    let mut first = first;
    first["engine"]["module"] = json!("One");
    let mut second = snapshot(vec![class("UTwo", "/Script/Two.UTwo", Vec::new(), Vec::new())]);
    second["engine"]["module"] = json!("Two");
    fs::write(directory.join("One.rureal.json"), first.to_string()).expect("write one");
    fs::write(directory.join("Two.rureal.json"), second.to_string()).expect("write two");
    common::write_manifest(&directory.0);
    validate_corpus(&directory.0).expect("two-module corpus validates");

    let modules_path = directory.join("RurealModules.json");
    let mut modules = read_json(&modules_path);
    modules["modules"].as_array_mut().expect("modules").pop();
    write_json(&modules_path, &modules);
    let error = validate_corpus(&directory.0).expect_err("missing module record must fail");
    assert!(error.contains("module_coverage_mismatch"), "{error}");
}

#[test]
fn empty_module_is_recorded_and_cross_checked() {
    let directory = scratch("empty-module");
    let mut shard = snapshot(Vec::new());
    shard["engine"]["module"] = json!("EmptyModule");
    fs::write(directory.join("EmptyModule.rureal.json"), shard.to_string())
        .expect("write empty shard");
    common::write_manifest(&directory.0);
    validate_corpus(&directory.0).expect("empty module shard is valid");

    let modules_path = directory.join("RurealModules.json");
    let modules = read_json(&modules_path);
    assert_eq!(modules["modules"].as_array().expect("modules").len(), 1);
    assert_eq!(modules["modules"][0]["empty"], json!(true));

    let mut false_empty = modules;
    false_empty["modules"][0]["empty"] = json!(false);
    write_json(&modules_path, &false_empty);
    let error = validate_corpus(&directory.0).expect_err("empty flag mismatch must fail");
    assert!(error.contains("module_empty_mismatch"), "{error}");
}

#[test]
fn metadata_only_struct_is_preserved_but_excluded_from_generation() {
    let directory = scratch("metadata-only");
    let mut metadata = common::structure(
        "FMetadataOnly",
        "/Script/Fixture.FMetadataOnly",
        vec![common::field("Value", scalar("Int32"))],
    );
    metadata.as_object_mut().expect("struct").remove("layout");
    metadata["binding"] = json!({
        "status": "MetadataOnly",
        "reasonCode": "struct_mirror_evidence_missing",
        "reason": "new declaration has no mirror layout evidence"
    });
    let mut unbound_property =
        common::property("Meta", struct_type("/Script/Fixture.FMetadataOnly"));
    unbound_property["capabilities"] = json!({
        "readable": false,
        "writable": false,
        "replaceable": false,
        "hashable": false,
        "frameSlot": false,
        "containerElement": false
    });
    let mut actor = class(
        "UP2Actor",
        "/Script/Fixture.P2Actor",
        vec![
            unbound_property,
            property("Mode", enum_type("/Script/Fixture.EMode", "UInt8", false)),
        ],
        Vec::new(),
    );
    actor["module"] = json!("Fixture");
    actor["package"] = json!("/Script/Fixture");
    let bound_mode = enumeration(
        "EMode",
        "/Script/Fixture.EMode",
        "UInt8",
        false,
        vec![variant("EMode::Idle", 0), variant("EMode::Run", 1)],
    );
    let shard = snapshot(vec![actor, metadata, bound_mode]);
    write_single_shard(&directory.0, &shard);

    let output = directory.join("generated");
    let (generated, report) = common::generate_split_tree_with_report(&directory.0, &output)
        .expect("metadata-only struct does not block generation");
    assert_eq!(report.classes, 1);
    let source = &generated.source;
    assert!(source.contains("pub struct UP2Actor"));
    assert!(source.contains("pub struct EMode"));
    assert!(!source.contains("pub struct FMetadataOnly"), "{source}");
    assert!(!source.contains("FMetadataOnly"), "metadata-only struct must not be bound: {source}");
    assert!(!source.contains("pub fn meta("), "isolated member must not be generated: {source}");
}
