use std::fs;
use std::path::Path;

use rureal_ir::{IR_VERSION, SCHEMA_VERSION, parse_snapshot};
use serde_json::json;

const SAMPLE: &str = include_str!("fixtures/legacy_v2_sample.rureal.json");
const SOURCE: &str = "LegacySample.rureal.json";

fn assert_incompatible_version(message: &str) {
    assert!(
        message
            .contains(&format!("expected schemaVersion {SCHEMA_VERSION}, irVersion {IR_VERSION}")),
        "{message}"
    );
    assert!(
        message.contains("Rebuild the Unreal target with the current RurealGlue exporter"),
        "{message}"
    );
    assert!(message.contains("regenerate the bindings"), "{message}");
}

#[test]
fn rejects_legacy_schema_v2_sample_with_migration_hint() {
    let diagnostics = parse_snapshot(SOURCE, SAMPLE).expect_err("schema v2 must be rejected");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "incompatible_version");
    let message = &diagnostics[0].message;
    assert!(message.contains("got schemaVersion 2, irVersion 1"), "{message}");
    assert_incompatible_version(message);
}

#[test]
fn rejects_mixed_or_missing_version_envelopes() {
    for (schema, ir) in [
        (json!(2), json!(1)),
        (json!(SCHEMA_VERSION), json!(1)),
        (json!(2), json!(IR_VERSION)),
        (json!(1), json!(IR_VERSION)),
    ] {
        let payload = json!({ "schemaVersion": schema, "irVersion": ir });
        let diagnostics =
            parse_snapshot(SOURCE, &payload.to_string()).expect_err("incompatible envelope");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "incompatible_version");
        assert_incompatible_version(&diagnostics[0].message);
    }

    for (payload, actual) in [
        (json!({}), "got schemaVersion missing, irVersion missing".to_string()),
        (
            json!({ "schemaVersion": SCHEMA_VERSION }),
            format!("got schemaVersion {SCHEMA_VERSION}, irVersion missing"),
        ),
        (
            json!({ "irVersion": IR_VERSION }),
            format!("got schemaVersion missing, irVersion {IR_VERSION}"),
        ),
    ] {
        let diagnostics =
            parse_snapshot(SOURCE, &payload.to_string()).expect_err("missing envelope field");
        assert_eq!(diagnostics[0].code, "incompatible_version");
        assert!(diagnostics[0].message.contains(&actual), "{}", diagnostics[0].message);
        assert_incompatible_version(&diagnostics[0].message);
    }
}

#[test]
fn validates_repository_export_samples_when_available() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(project_root) = crate_dir.ancestors().nth(5) else {
        return;
    };
    let reflection_dir = project_root.join("Intermediate").join("Rureal").join("Reflection");
    if !reflection_dir.is_dir() {
        return;
    }

    let mut count = 0;
    let mut rejected_previous_pair = 0;
    for entry in fs::read_dir(&reflection_dir).expect("read reflection directory") {
        let path = entry.expect("reflection entry").path();
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".rureal.json"))
        {
            continue;
        }
        let name = path.file_name().and_then(|name| name.to_str()).expect("file name").to_string();
        let text = fs::read_to_string(&path).expect("read reflection shard");
        match parse_snapshot(&name, &text) {
            Ok(_) => count += 1,
            Err(diagnostics)
                if diagnostics.len() == 1 && diagnostics[0].code == "incompatible_version" =>
            {
                rejected_previous_pair += 1;
            }
            Err(diagnostics) => panic!("{name}: {diagnostics:?}"),
        }
    }
    assert!(count > 0 || rejected_previous_pair > 0, "expected repository reflection samples");
    assert!(reflection_dir.join("RurealSchema.json").is_file());
}
