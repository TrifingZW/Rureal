mod support;

use rureal_ir::{
    AbiFingerprintInputs, DiagnosticSeverity, ExportDiagnostic, RurealSnapshot, TypeDef,
    abi_fingerprint, content_fingerprint, parse_snapshot,
};
use serde_json::json;

fn baseline_json() -> serde_json::Value {
    let mut value = json!({
        "schemaVersion": rureal_ir::SCHEMA_VERSION,
        "irVersion": rureal_ir::IR_VERSION,
        "exporterVersion": "test",
        "engine": {
            "version": "5.8",
            "target": "RurealExampleEditor",
            "targetType": "Editor",
            "configuration": "Development",
            "platform": "Win64",
            "architecture": "x64",
            "module": "Fixture"
        },
        "capabilities": {
            "protocol": ["typed-handles"],
            "maxContainerDepth": 4,
            "types": {
                "/Script/Fixture.Point": {
                    "hashable": false,
                    "valueParam": true,
                    "outParam": true,
                    "constRefParam": true,
                    "returnValue": true
                }
            }
        },
        "externalTypes": [{
            "key": { "path": "/Script/Engine.Actor", "shortName": "Actor" },
            "kind": "Class",
            "origin": "EngineNotExported",
            "reasonCode": "NotInUhtSession",
            "reason": "engine fixture",
            "capabilities": {
                "hashable": true,
                "valueParam": true,
                "outParam": true,
                "constRefParam": true,
                "returnValue": true
            }
        }],
        "types": [
            {
                "kind": "Struct",
                "key": { "path": "/Script/Fixture.Point", "shortName": "Point" },
                "sourceName": "Point",
                "module": "Fixture",
                "package": "/Script/Fixture",
                "binding": { "status": "Generated" },
                "fields": [{ "name": "X", "type": { "shape": { "kind": "Scalar", "scalar": "Int32" } } }],
                "layout": {
                    "size": 4,
                    "align": 4,
                    "mirrorable": true,
                    "fieldOffsets": [{ "name": "X", "offset": 0, "size": 4 }]
                }
            },
            {
                "kind": "Class",
                "key": { "path": "/Script/Fixture.Actor", "shortName": "Actor" },
                "sourceName": "Actor",
                "module": "Fixture",
                "package": "/Script/Fixture",
                "binding": { "status": "Generated" },
                "super": { "path": "/Script/Engine.Actor", "shortName": "Actor" },
                "properties": [{
                    "name": "Point",
                    "type": { "shape": { "kind": "Struct", "key": { "path": "/Script/Fixture.Point", "shortName": "Point" } } }
                }]
            }
        ]
    });
    support::normalize_snapshot(&mut value);
    value
}

fn baseline() -> RurealSnapshot {
    parse_snapshot("Fixture.rureal.json", &baseline_json().to_string()).expect("baseline snapshot")
}

fn inputs() -> AbiFingerprintInputs<'static> {
    AbiFingerprintInputs {
        host_abi_version: 6,
        descriptor_abi_version: 9,
        codegen_version: "rureal-codegen 0.1.0",
    }
}

#[test]
fn content_and_abi_fingerprints_use_sha256_prefix() {
    let snapshot = baseline();
    let content = content_fingerprint(&snapshot).expect("content fingerprint");
    let abi = abi_fingerprint(&snapshot, &inputs()).expect("abi fingerprint");

    assert!(content.starts_with("sha256:"));
    assert_eq!(content.len(), "sha256:".len() + 64);
    assert!(abi.starts_with("sha256:"));
    assert_eq!(abi.len(), "sha256:".len() + 64);
    assert_ne!(content, abi);
}

#[test]
fn fingerprints_are_stable_and_sensitive_to_protected_inputs() {
    let snapshot = baseline();
    let input = inputs();
    let base = abi_fingerprint(&snapshot, &input).expect("baseline abi fingerprint");
    assert_eq!(base, abi_fingerprint(&snapshot, &input).expect("stable"));

    let mut changed = baseline();
    changed.schema_version += 1;
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.ir_version += 1;
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.engine.version = "5.9".to_string();
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.engine.target_type = "Game".to_string();
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.capabilities.as_mut().expect("capabilities").protocol.push("data-codec-v2".to_string());
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.capabilities.as_mut().expect("capabilities").max_container_depth = Some(3);
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    let point = changed
        .types
        .iter_mut()
        .find_map(|def| match def {
            TypeDef::Struct(structure) if structure.key.path == "/Script/Fixture.Point" => {
                Some(structure)
            }
            _ => None,
        })
        .expect("point struct");
    point.layout.as_mut().expect("layout").field_offsets[0].offset = 1;
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.external_types[0].reason = "different reason".to_string();
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.external_types[0].capabilities.hashable = false;
    assert_ne!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed = baseline();
    changed.abi_fingerprint = Some("ignored".to_string());
    assert_eq!(base, abi_fingerprint(&changed, &input).unwrap());

    let mut changed_input = AbiFingerprintInputs {
        host_abi_version: 7,
        ..input.clone()
    };
    assert_ne!(base, abi_fingerprint(&snapshot, &changed_input).unwrap());
    changed_input = AbiFingerprintInputs {
        descriptor_abi_version: 10,
        ..input.clone()
    };
    assert_ne!(base, abi_fingerprint(&snapshot, &changed_input).unwrap());
    changed_input = AbiFingerprintInputs {
        codegen_version: "rureal-codegen 0.2.0",
        ..input
    };
    assert_ne!(base, abi_fingerprint(&snapshot, &changed_input).unwrap());
}

#[test]
fn diagnostics_affect_content_but_not_abi_fingerprint() {
    let snapshot = baseline();
    let content = content_fingerprint(&snapshot).unwrap();
    let abi = abi_fingerprint(&snapshot, &inputs()).unwrap();

    let mut changed = snapshot.clone();
    changed.diagnostics.push(ExportDiagnostic {
        code: "fixture_warning".to_string(),
        severity: DiagnosticSeverity::Warning,
        message: "diagnostic fixture".to_string(),
        type_key: None,
        member: None,
    });
    assert_ne!(content, content_fingerprint(&changed).unwrap());
    assert_eq!(abi, abi_fingerprint(&changed, &inputs()).unwrap());

    let mut changed_content = snapshot.clone();
    changed_content.engine.target = "OtherTarget".to_string();
    assert_ne!(content, content_fingerprint(&changed_content).unwrap());
    assert_eq!(content, content_fingerprint(&snapshot).unwrap());
}
