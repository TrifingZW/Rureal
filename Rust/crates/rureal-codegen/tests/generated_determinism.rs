//! Deterministic generation, version-envelope rejection and validation propagation checks.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::{IR_VERSION, SCHEMA_VERSION, generate_split_files};
use serde_json::{Value, json};

use common::{
    class, enumeration, field, property, scalar, snapshot, string, struct_type, structure, variant,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
    fn new(label: &str) -> Self {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("rureal-codegen-determinism")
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

fn representative_shard(reverse: bool) -> Value {
    let mut properties = vec![
        property("Health", scalar("Double")),
        property("Label", string("FString")),
        property("Kind", common::enum_type("/Script/Fixture.EKind", "UInt8", false)),
        property("Items", common::array_type(struct_type("/Script/Fixture.FItem"))),
    ];
    if reverse {
        properties.reverse();
    }

    let mut functions = vec![common::ordinary_function(
        "Update",
        vec![
            common::param("Delta", scalar("Double"), "in"),
            common::param("Result", scalar("Int32"), "out"),
        ],
        Some(scalar("Bool")),
    )];
    if reverse {
        functions.reverse();
    }

    let mut types = vec![
        class("UActorFixture", "/Script/Fixture.ActorFixture", properties, functions),
        structure(
            "FItem",
            "/Script/Fixture.FItem",
            vec![field("Count", scalar("Int32")), field("Weight", scalar("Double"))],
        ),
        enumeration(
            "EKind",
            "/Script/Fixture.EKind",
            "UInt8",
            false,
            vec![variant("EKind::First", 0), variant("EKind::Second", 1)],
        ),
    ];
    if reverse {
        types.reverse();
    }
    snapshot(types)
}

#[test]
fn generation_is_byte_deterministic_and_order_independent() {
    let first = ScratchDirectory::new("first");
    fs::write(first.path().join("Fixture.rureal.json"), representative_shard(false).to_string())
        .expect("write first shard");
    common::write_manifest(first.path());
    let first_output = first.path().join("generated");
    let (first_generated, report) =
        common::generate_split_tree_with_report(first.path(), &first_output)
            .expect("first generation");
    assert!(report.changed);
    let first_source = &first_generated.source;
    assert!(first_source.contains("pub struct UActorFixture"));
    assert!(first_source.contains("pub struct FItem"));
    assert!(first_source.contains("pub struct EKind"));

    let second = ScratchDirectory::new("second");
    fs::write(second.path().join("Fixture.rureal.json"), representative_shard(true).to_string())
        .expect("write second shard");
    common::write_manifest(second.path());
    let second_output = second.path().join("generated");
    let (second_generated, _) =
        common::generate_split_tree_with_report(second.path(), &second_output)
            .expect("second generation");
    let second_source = &second_generated.source;
    assert_eq!(first_source, second_source);

    let (repeated, repeat) = common::generate_split_tree_with_report(first.path(), &first_output)
        .expect("repeat generation");
    assert!(!repeat.changed);
    assert_eq!(first_generated.files, repeated.files);
}

#[test]
fn rejects_incompatible_schema_version_without_writing_output() {
    for (schema, ir) in
        [(SCHEMA_VERSION - 1, IR_VERSION), (SCHEMA_VERSION, IR_VERSION - 1), (1, IR_VERSION)]
    {
        let directory = ScratchDirectory::new("version");
        let mut shard = representative_shard(false);
        shard["schemaVersion"] = json!(schema);
        shard["irVersion"] = json!(ir);
        fs::write(directory.path().join("Fixture.rureal.json"), shard.to_string())
            .expect("write incompatible shard");
        common::write_manifest(directory.path());
        let output = directory.path().join("generated");

        let error = generate_split_files(directory.path(), &output, &[])
            .expect_err("version mismatch must fail");
        assert!(error.contains("incompatible reflection snapshot"), "{error}");
        assert!(error.contains("Fixture.rureal.json"), "{error}");
        assert!(!output.exists());
    }
}

#[test]
fn legacy_v2_snapshot_is_rejected() {
    let directory = ScratchDirectory::new("legacy-rejected");
    let shard = json!({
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
            "functions": [{
                "name": "Update",
                "params": [
                    {"name": "Delta", "type": {"kind": "double"}},
                    {"name": "Result", "type": {"kind": "int32"}, "out": true}
                ],
                "return": {"kind": "bool"}
            }]
        }],
        "structs": [{
            "name": "Stats",
            "path": "/Script/Fixture.Stats",
            "fields": [
                {"name": "Count", "type": {"kind": "int32"}},
                {"name": "Weight", "type": {"kind": "double"}}
            ]
        }],
        "enums": [{
            "name": "Kind",
            "path": "/Script/Fixture.Kind",
            "underlying": "uint8",
            "flags": false,
            "values": [
                {"name": "Kind::First", "value": 0},
                {"name": "Kind::Second", "value": 1}
            ]
        }]
    });
    fs::write(directory.path().join("Legacy.rureal.json"), shard.to_string())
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

#[test]
fn validation_failures_report_source_type_member_and_code() {
    let directory = ScratchDirectory::new("unknown-ref");
    let shard = snapshot(vec![class(
        "UBrokenFixture",
        "/Script/Fixture.BrokenFixture",
        vec![property("Broken", struct_type("/Script/Fixture.Missing"))],
        Vec::new(),
    )]);
    fs::write(directory.path().join("Broken.rureal.json"), shard.to_string())
        .expect("write broken shard");
    common::write_manifest(directory.path());
    let output = directory.path().join("generated");
    let error = generate_split_files(directory.path(), &output, &[])
        .expect_err("unknown type reference must fail");
    assert!(error.contains("Broken.rureal.json"), "{error}");
    assert!(error.contains("unknown_type_reference"), "{error}");
    assert!(error.contains("/Script/Fixture.BrokenFixture"), "{error}");
    assert!(error.contains("Broken"), "{error}");
    assert!(!output.exists());

    let directory = ScratchDirectory::new("duplicate-path");
    let duplicate = class("UDuplicate", "/Script/Fixture.Duplicate", Vec::new(), Vec::new());
    let shard = snapshot(vec![duplicate.clone(), duplicate]);
    fs::write(directory.path().join("Duplicate.rureal.json"), shard.to_string())
        .expect("write duplicate shard");
    common::write_manifest(directory.path());
    let output = directory.path().join("generated");
    let error =
        generate_split_files(directory.path(), &output, &[]).expect_err("duplicate path must fail");
    assert!(error.contains("Duplicate.rureal.json"), "{error}");
    assert!(error.contains("duplicate_type_path"), "{error}");
    assert!(error.contains("/Script/Fixture.Duplicate"), "{error}");
    assert!(!output.exists());
}
