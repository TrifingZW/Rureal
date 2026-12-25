mod support;

use rureal_ir::{
    IR_VERSION, IrDiagnostic, RurealSnapshot, SCHEMA_VERSION, canonical_json, content_fingerprint,
    parse_snapshot,
};
use serde_json::{Value, json};

fn base_types(mut types: Value) -> Value {
    support::normalize_types(&mut types);
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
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
        "types": types
    })
}

fn parse_types(types: Value) -> Result<RurealSnapshot, Vec<IrDiagnostic>> {
    parse_snapshot("Fixture.rureal.json", &base_types(types).to_string())
}

fn error_codes(result: Result<RurealSnapshot, Vec<IrDiagnostic>>) -> Vec<String> {
    result.expect_err("snapshot must be rejected").into_iter().map(|item| item.code).collect()
}

fn scalar_path(path: &str, short_name: &str) -> Value {
    json!({ "path": path, "shortName": short_name })
}

fn scalar_shapes() -> Value {
    json!({
        "kind": "Scalar",
        "scalar": "Int32"
    })
}

#[test]
fn parses_minimal_snapshot() {
    let snapshot = parse_types(json!([{
        "kind": "Class",
        "key": scalar_path("/Script/Fixture.Actor", "Actor"),
        "properties": [{
            "name": "Health",
            "type": { "shape": scalar_shapes() },
            "capabilities": { "readable": true, "writable": true }
        }]
    }]))
    .expect("valid snapshot");

    assert_eq!(snapshot.types.len(), 1);
    assert_eq!(snapshot.schema_version, SCHEMA_VERSION);
    assert_eq!(snapshot.ir_version, IR_VERSION);
}

#[test]
fn rejects_incompatible_version_and_unknown_fields() {
    let mut value = base_types(json!([]));
    value["schemaVersion"] = json!(SCHEMA_VERSION - 1);
    let codes = error_codes(parse_snapshot("Old.rureal.json", &value.to_string()));
    assert_eq!(codes, vec!["incompatible_version"]);

    let mut value = base_types(json!([]));
    value["unexpected"] = json!(true);
    let codes = error_codes(parse_snapshot("Extra.rureal.json", &value.to_string()));
    assert_eq!(codes, vec!["parse_invalid_snapshot"]);
}

#[test]
fn rejects_duplicate_paths_and_members() {
    let types = json!([
        {
            "kind": "Class",
            "key": scalar_path("/Script/Fixture.Actor", "Actor"),
            "properties": [
                { "name": "Health", "type": { "shape": scalar_shapes() } },
                { "name": "health", "type": { "shape": scalar_shapes() } }
            ]
        },
        {
            "kind": "Struct",
            "key": scalar_path("/Script/FIXTURE.ACTOR", "Actor")
        }
    ]);

    let codes = error_codes(parse_types(types));
    assert!(codes.contains(&"duplicate_member".to_string()));
    assert!(codes.contains(&"duplicate_type_path".to_string()));
}

#[test]
fn rejects_unsupported_hash_positions() {
    let types = json!([{
        "kind": "Class",
        "key": scalar_path("/Script/Fixture.Actor", "Actor"),
        "properties": [
            {
                "name": "MapWithOptionalKey",
                "type": {
                    "shape": {
                        "kind": "Map",
                        "key": { "shape": { "kind": "Optional", "inner": { "shape": scalar_shapes() } } },
                        "value": { "shape": scalar_shapes() }
                    }
                }
            },
            {
                "name": "SetWithArray",
                "type": {
                    "shape": {
                        "kind": "Set",
                        "element": { "shape": { "kind": "Array", "element": { "shape": { "kind": "Scalar", "scalar": "Int32" } } } }
                    }
                }
            }
        ]
    }]);

    let codes = error_codes(parse_types(types));
    assert_eq!(codes.iter().filter(|code| *code == "unsupported_hash_position").count(), 2);
}

#[test]
fn rejects_unproven_mirrorable_layout() {
    let types = json!([{
        "kind": "Struct",
        "key": scalar_path("/Script/Fixture.Point", "Point"),
        "fields": [{
            "name": "Label",
            "type": { "shape": { "kind": "String", "encoding": "Utf8" } }
        }],
        "layout": { "size": 8, "align": 8, "mirrorable": true }
    }]);

    let codes = error_codes(parse_types(types));
    assert_eq!(codes, vec!["unproven_struct_layout"]);
}

#[test]
fn validates_mirrorable_layout_offsets() {
    let types = json!([{
        "kind": "Struct",
        "key": scalar_path("/Script/Fixture.Point", "Point"),
        "fields": [{ "name": "X", "type": { "shape": scalar_shapes() } }],
        "layout": {
            "size": 4,
            "align": 4,
            "mirrorable": true,
            "fieldOffsets": [{ "name": "X", "offset": 0, "size": 4 }]
        }
    }]);

    parse_types(types).expect("valid mirrorable layout");

    let invalid = json!([{
        "kind": "Struct",
        "key": scalar_path("/Script/Fixture.Bad", "Bad"),
        "fields": [{ "name": "X", "type": { "shape": scalar_shapes() } }],
        "layout": {
            "size": 4,
            "align": 4,
            "mirrorable": true,
            "fieldOffsets": [{ "name": "X", "offset": 2, "size": 4 }]
        }
    }]);
    let codes = error_codes(parse_types(invalid));
    assert_eq!(codes, vec!["invalid_layout"]);
}

#[test]
fn rejects_unsupported_callable_members() {
    let types = json!([{
        "kind": "Class",
        "key": scalar_path("/Script/Fixture.Actor", "Actor"),
        "functions": [{
            "name": "Call",
            "params": [{
                "name": "Value",
                "direction": "in",
                "type": { "shape": { "kind": "Unsupported", "code": "NestedFrame", "reason": "nested frame" } }
            }],
            "capabilities": { "callable": true }
        }]
    }]);

    let codes = error_codes(parse_types(types));
    assert!(codes.contains(&"unsupported_member_shape".to_string()));
}

#[test]
fn canonical_output_is_order_independent_and_fingerprint_tracks_content() {
    let first = parse_types(json!([{
        "kind": "Class",
        "key": scalar_path("/Script/Fixture.Actor", "Actor"),
        "properties": [
            { "name": "Zed", "type": { "shape": scalar_shapes() } },
            { "name": "Alpha", "type": { "shape": scalar_shapes() } }
        ]
    }]))
    .expect("first snapshot");
    let second = parse_types(json!([{
        "kind": "Class",
        "key": scalar_path("/Script/Fixture.Actor", "Actor"),
        "properties": [
            { "name": "Alpha", "type": { "shape": scalar_shapes() } },
            { "name": "Zed", "type": { "shape": scalar_shapes() } }
        ]
    }]))
    .expect("second snapshot");

    let first_json = canonical_json(&first).expect("first canonical json");
    let second_json = canonical_json(&second).expect("second canonical json");
    assert_eq!(first_json, second_json);
    assert_eq!(
        content_fingerprint(&first).expect("first fingerprint"),
        content_fingerprint(&second).expect("second fingerprint")
    );

    let mut different = first.clone();
    different.abi_fingerprint = Some("ignored".to_string());
    assert_eq!(content_fingerprint(&different).unwrap(), content_fingerprint(&first).unwrap());

    let types = json!([{
        "kind": "Class",
        "key": scalar_path("/Script/Fixture.Actor", "Actor"),
        "properties": [{ "name": "Alpha", "type": { "shape": { "kind": "Scalar", "scalar": "Float" } } }]
    }]);
    let changed = parse_types(types).expect("changed snapshot");
    assert_ne!(content_fingerprint(&first).unwrap(), content_fingerprint(&changed).unwrap());
}

#[test]
fn positional_member_order_changes_canonical_output() {
    let fields = |first: &str, second: &str| {
        json!([{
            "kind": "Struct",
            "key": scalar_path("/Script/Fixture.Point", "Point"),
            "fields": [
                { "name": first, "type": { "shape": scalar_shapes() } },
                { "name": second, "type": { "shape": scalar_shapes() } }
            ]
        }])
    };
    let first = parse_types(fields("X", "Y")).expect("first struct");
    let second = parse_types(fields("Y", "X")).expect("second struct");
    assert_ne!(canonical_json(&first).unwrap(), canonical_json(&second).unwrap());

    let params = |first: &str, second: &str| {
        json!([{
            "kind": "Class",
            "key": scalar_path("/Script/Fixture.Actor", "Actor"),
            "functions": [{
                "name": "Call",
                "params": [
                    { "name": first, "direction": "in", "type": { "shape": scalar_shapes() } },
                    { "name": second, "direction": "in", "type": { "shape": scalar_shapes() } }
                ]
            }]
        }])
    };
    let first = parse_types(params("Left", "Right")).expect("first function");
    let second = parse_types(params("Right", "Left")).expect("second function");
    assert_ne!(canonical_json(&first).unwrap(), canonical_json(&second).unwrap());
}

#[test]
fn rejects_invalid_type_paths_and_enum_ranges() {
    let types = json!([
        {
            "kind": "Enum",
            "key": scalar_path("/Script/Fixture.Kind", "Kind"),
            "underlying": "UInt8",
            "variants": [{ "name": "TooLarge", "value": 300 }]
        },
        {
            "kind": "Struct",
            "key": scalar_path("/Game/Invalid", "Invalid")
        }
    ]);

    let codes = error_codes(parse_types(types));
    assert!(codes.contains(&"invalid_type_path".to_string()), "{codes:?}");
    assert!(codes.contains(&"enum_value_out_of_range".to_string()), "{codes:?}");
}
