mod support;

use rureal_ir::{IR_VERSION, IrDiagnostic, SCHEMA_VERSION, parse_snapshot};
use serde_json::{Value, json};

const SOURCE: &str = "Fixture.rureal.json";

fn key(path: &str, short_name: &str) -> Value {
    json!({ "path": path, "shortName": short_name })
}

fn scalar(name: &str) -> Value {
    json!({ "shape": { "kind": "Scalar", "scalar": name } })
}

fn type_caps(hashable: bool, value: bool, out: bool, const_ref: bool, return_value: bool) -> Value {
    json!({
        "hashable": hashable,
        "valueParam": value,
        "outParam": out,
        "constRefParam": const_ref,
        "returnValue": return_value
    })
}

fn snapshot(mut types: Value, capabilities: Option<Value>, external_types: Option<Value>) -> Value {
    support::normalize_types(&mut types);
    let mut external_types = external_types;
    if let Some(entries) = external_types.as_mut().and_then(Value::as_array_mut) {
        for entry in entries {
            if let Some(object) = entry.as_object_mut() {
                object.entry("reasonCode".to_string()).or_insert(json!("NotInUhtSession"));
            }
        }
    }
    let mut value = json!({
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
    });
    if let Some(capabilities) = capabilities {
        value["capabilities"] = capabilities;
    }
    if let Some(external_types) = external_types {
        value["externalTypes"] = external_types;
    }
    value
}

fn parse(
    types: Value,
    capabilities: Option<Value>,
    external_types: Option<Value>,
) -> Result<rureal_ir::RurealSnapshot, Vec<IrDiagnostic>> {
    parse_snapshot(SOURCE, &snapshot(types, capabilities, external_types).to_string())
}

fn codes(result: Result<rureal_ir::RurealSnapshot, Vec<IrDiagnostic>>) -> Vec<String> {
    result.expect_err("snapshot must be rejected").into_iter().map(|item| item.code).collect()
}

#[test]
fn unknown_references_require_explicit_external_declarations() {
    let types = json!([{
        "kind": "Class",
        "key": key("/Script/Fixture.Actor", "Actor"),
        "properties": [{
            "name": "Vector",
            "type": { "shape": { "kind": "Struct", "key": key("/Script/Engine.Vector", "Vector") } }
        }]
    }]);

    let diagnostics = parse(types.clone(), None, None).expect_err("unexported reference must fail");
    let diagnostic = diagnostics
        .iter()
        .find(|item| item.code == "unknown_type_reference")
        .expect("unknown_type_reference diagnostic");
    assert_eq!(diagnostic.source.as_deref(), Some(SOURCE));
    assert_eq!(
        diagnostic.type_key.as_ref().map(|key| key.path.as_str()),
        Some("/Script/Fixture.Actor")
    );
    assert_eq!(diagnostic.member.as_deref(), Some("Vector"));
    assert!(diagnostic.message.contains("/Script/Engine.Vector"));

    let external = json!([{
        "key": key("/Script/Engine.Vector", "Vector"),
        "kind": "Struct",
        "origin": "EngineNotExported",
        "reason": "exported by the Engine shard",
        "capabilities": type_caps(false, true, true, true, true)
    }]);
    parse(types.clone(), None, Some(external)).expect("explicit external declaration is accepted");

    let wrong_kind = json!([{
        "key": key("/Script/Engine.Vector", "Vector"),
        "kind": "Enum",
        "origin": "EngineNotExported",
        "reason": "wrong kind fixture",
        "capabilities": type_caps(true, true, true, true, true)
    }]);
    let codes = codes(parse(types, None, Some(wrong_kind)));
    assert_eq!(codes, vec!["type_reference_kind_mismatch"]);
}

#[test]
fn rejects_mismatched_superclass_and_interface_kinds() {
    let types = json!([
        {
            "kind": "Struct",
            "key": key("/Script/Fixture.NotAClass", "NotAClass")
        },
        {
            "kind": "Class",
            "key": key("/Script/Fixture.NotAnInterface", "NotAnInterface")
        },
        {
            "kind": "Class",
            "key": key("/Script/Fixture.Actor", "Actor"),
            "super": key("/Script/Fixture.NotAClass", "NotAClass"),
            "interfaces": [key("/Script/Fixture.NotAnInterface", "NotAnInterface")]
        }
    ]);

    let codes = codes(parse(types, None, None));
    assert_eq!(codes.iter().filter(|code| *code == "type_reference_kind_mismatch").count(), 2);
}

#[test]
fn enforces_container_nesting_limit() {
    let nested = json!([{
        "kind": "Class",
        "key": key("/Script/Fixture.Actor", "Actor"),
        "properties": [{
            "name": "Nested",
            "type": {
                "shape": {
                    "kind": "Array",
                    "element": { "shape": { "kind": "Array", "element": scalar("Int32") } }
                }
            }
        }]
    }]);

    let capabilities = json!({ "maxContainerDepth": 1 });
    let codes = codes(parse(nested.clone(), Some(capabilities), None));
    assert_eq!(codes, vec!["container_nesting_exceeded"]);

    let capabilities = json!({ "maxContainerDepth": 2 });
    parse(nested, Some(capabilities), None).expect("two container levels fit limit two");
}

#[test]
fn hash_position_rules_cover_every_shape_category() {
    let types = json!([
        {
            "kind": "Enum",
            "key": key("/Script/Fixture.EKind", "EKind"),
            "underlying": "Int32",
            "flags": false,
            "variants": []
        },
        {
            "kind": "Struct",
            "key": key("/Script/Fixture.Hashable", "Hashable")
        },
        {
            "kind": "Struct",
            "key": key("/Script/Fixture.Plain", "Plain")
        },
        {
            "kind": "Interface",
            "key": key("/Script/Fixture.IFace", "IFace")
        }
    ]);
    let capabilities = json!({
        "types": {
            "/Script/Fixture.Hashable": type_caps(true, true, true, true, true),
            "/Script/Fixture.Plain": type_caps(false, true, true, true, true)
        }
    });
    let external = json!([{
        "key": key("/Script/Engine.ExternalStruct", "ExternalStruct"),
        "kind": "Struct",
        "origin": "EngineNotExported",
        "reason": "hashable external struct fixture",
        "capabilities": type_caps(true, true, true, true, true)
    }]);

    let allowed_shapes = vec![
        scalar("Int32"),
        scalar("Bool"),
        scalar("Float"),
        scalar("Double"),
        json!({ "shape": { "kind": "String", "encoding": "Name" } }),
        json!({ "shape": { "kind": "String", "encoding": "FString" } }),
        json!({ "shape": { "kind": "String", "encoding": "Text" } }),
        json!({ "shape": { "kind": "Object", "reference": "Object" } }),
        json!({ "shape": { "kind": "Object", "reference": "Class" } }),
        json!({ "shape": { "kind": "Object", "reference": "Weak" } }),
        json!({ "shape": { "kind": "Object", "reference": "Lazy" } }),
        json!({ "shape": { "kind": "Object", "reference": "SoftObject" } }),
        json!({ "shape": { "kind": "Object", "reference": "SoftClass" } }),
        json!({ "shape": { "kind": "FieldPath" } }),
        json!({
            "shape": {
                "kind": "Enum",
                "key": key("/Script/Fixture.EKind", "EKind"),
                "underlying": "Int32"
            }
        }),
        json!({ "shape": { "kind": "Struct", "key": key("/Script/Fixture.Hashable", "Hashable") } }),
        json!({ "shape": { "kind": "Struct", "key": key("/Script/Engine.ExternalStruct", "ExternalStruct") } }),
    ];
    let rejected_shapes = vec![
        json!({ "shape": { "kind": "Object", "reference": "Interface" } }),
        json!({ "shape": { "kind": "Interface", "key": key("/Script/Fixture.IFace", "IFace") } }),
        json!({ "shape": { "kind": "Delegate", "delegateKind": "Single" } }),
        json!({ "shape": { "kind": "Array", "element": scalar("Int32") } }),
        json!({ "shape": { "kind": "Set", "element": scalar("Int32") } }),
        json!({
            "shape": {
                "kind": "Map",
                "key": scalar("Int32"),
                "value": scalar("Int32")
            }
        }),
        json!({ "shape": { "kind": "Optional", "inner": scalar("Int32") } }),
        json!({ "shape": { "kind": "Unsupported", "code": "Test", "reason": "fixture" } }),
        json!({ "shape": { "kind": "Struct", "key": key("/Script/Fixture.Plain", "Plain") } }),
    ];

    let mut allowed_properties = Vec::new();
    for (index, shape) in allowed_shapes.iter().enumerate() {
        allowed_properties.push(json!({
            "name": format!("Allowed{index}"),
            "type": {
                "shape": {
                    "kind": "Map",
                    "key": shape,
                    "value": scalar("Int32")
                }
            }
        }));
    }
    let mut allowed_types = types.as_array().cloned().expect("type array");
    allowed_types.push(json!({
        "kind": "Class",
        "key": key("/Script/Fixture.Allowed", "Allowed"),
        "properties": allowed_properties
    }));
    parse(Value::Array(allowed_types), Some(capabilities.clone()), Some(external.clone()))
        .expect("allowed hash keys must pass");

    let mut rejected_properties = Vec::new();
    for (index, shape) in rejected_shapes.iter().enumerate() {
        rejected_properties.push(json!({
            "name": format!("Rejected{index}"),
            "type": {
                "shape": {
                    "kind": "Map",
                    "key": shape,
                    "value": scalar("Int32")
                }
            }
        }));
    }
    let mut rejected_types = types.as_array().cloned().expect("type array");
    rejected_types.push(json!({
        "kind": "Class",
        "key": key("/Script/Fixture.Rejected", "Rejected"),
        "properties": rejected_properties
    }));
    let diagnostics = parse(Value::Array(rejected_types), Some(capabilities), Some(external))
        .expect_err("rejected hash keys");
    assert_eq!(
        diagnostics.iter().filter(|item| item.code == "unsupported_hash_position").count(),
        rejected_shapes.len(),
        "{diagnostics:?}"
    );
    for diagnostic in diagnostics {
        assert_eq!(diagnostic.source.as_deref(), Some(SOURCE));
        assert!(diagnostic.type_key.is_some());
        assert!(diagnostic.member.is_some());
    }
}

#[test]
fn rejects_parameter_direction_and_return_capability_conflicts() {
    let struct_key = key("/Script/Fixture.Restricted", "Restricted");
    let types = json!([
        {
            "kind": "Struct",
            "key": struct_key.clone()
        },
        {
            "kind": "Class",
            "key": key("/Script/Fixture.Actor", "Actor"),
            "functions": [
                {
                    "name": "OutRejected",
                    "capabilities": { "callable": true },
                    "params": [{ "name": "Value", "type": { "shape": { "kind": "Struct", "key": struct_key.clone() } }, "direction": "out" }]
                },
                {
                    "name": "InOutRejected",
                    "capabilities": { "callable": true },
                    "params": [{ "name": "Value", "type": { "shape": { "kind": "Struct", "key": struct_key.clone() } }, "direction": "inout" }]
                },
                {
                    "name": "ConstRefRejected",
                    "capabilities": { "callable": true },
                    "params": [{ "name": "Value", "type": { "shape": { "kind": "Struct", "key": struct_key.clone() } }, "direction": "const_ref" }]
                },
                {
                    "name": "ReturnCapabilityRejected",
                    "capabilities": { "callable": true },
                    "return": { "name": "ReturnValue", "type": { "shape": { "kind": "Struct", "key": struct_key.clone() } }, "direction": "out" }
                },
                {
                    "name": "FieldPathRejected",
                    "capabilities": { "callable": true },
                    "params": [{ "name": "Path", "type": { "shape": { "kind": "FieldPath" } }, "direction": "in" }]
                },
                {
                    "name": "ReturnDirectionRejected",
                    "capabilities": { "callable": true },
                    "return": { "name": "ReturnValue", "type": scalar("Int32"), "direction": "in" }
                }
            ]
        }
    ]);
    let capabilities = json!({
        "types": {
            "/Script/Fixture.Restricted": type_caps(false, true, false, false, false)
        }
    });

    let diagnostics = parse(types, Some(capabilities), None).expect_err("direction conflicts");
    let direction_conflicts = diagnostics
        .iter()
        .filter(|item| item.code == "parameter_direction_conflict")
        .collect::<Vec<_>>();
    assert_eq!(direction_conflicts.len(), 5, "{diagnostics:?}");
    assert!(diagnostics.iter().any(|item| item.code == "return_direction_conflict"));
    for diagnostic in direction_conflicts {
        assert_eq!(diagnostic.source.as_deref(), Some(SOURCE));
        assert_eq!(
            diagnostic.type_key.as_ref().map(|key| key.path.as_str()),
            Some("/Script/Fixture.Actor")
        );
        assert!(diagnostic.member.is_some());
    }
}

#[test]
fn rejects_rpc_and_function_flag_conflicts() {
    let types = json!([{
        "kind": "Class",
        "key": key("/Script/Fixture.Actor", "Actor"),
        "functions": [
            {
                "name": "RpcOut",
                "capabilities": { "callable": true, "rpc": true },
                "params": [{ "name": "Value", "type": scalar("Int32"), "direction": "out" }]
            },
            {
                "name": "RpcReturn",
                "capabilities": { "callable": true, "rpc": true },
                "return": { "name": "ReturnValue", "type": scalar("Int32"), "direction": "out" }
            },
            {
                "name": "RpcThunk",
                "capabilities": { "rpc": true, "thunkKind": "CustomThunk" }
            },
            {
                "name": "NetworkFlagOut",
                "flags": 64,
                "capabilities": { "callable": true },
                "params": [{ "name": "Value", "type": scalar("Int32"), "direction": "inout" }]
            },
            {
                "name": "StaticEvent",
                "flags": 8192,
                "capabilities": { "event": true }
            }
        ]
    }]);

    let diagnostics = parse(types, None, None).expect_err("RPC/flag conflicts");
    for expected in [
        "rpc_parameter_direction_conflict",
        "rpc_return_conflict",
        "rpc_thunk_conflict",
        "function_flag_conflict",
    ] {
        assert!(
            diagnostics.iter().any(|item| item.code == expected),
            "missing {expected}: {diagnostics:?}"
        );
    }
    assert_eq!(
        diagnostics.iter().filter(|item| item.code == "rpc_parameter_direction_conflict").count(),
        2,
        "{diagnostics:?}"
    );
}

#[test]
fn rejects_incomplete_mirrorable_layout_proofs() {
    let cases = vec![
        json!([{
            "kind": "Struct",
            "key": key("/Script/Fixture.MissingOffsets", "MissingOffsets"),
            "fields": [{ "name": "X", "type": scalar("Int32") }],
            "layout": { "size": 4, "align": 4, "mirrorable": true }
        }]),
        json!([{
            "kind": "Struct",
            "key": key("/Script/Fixture.Overlapping", "Overlapping"),
            "fields": [
                { "name": "X", "type": scalar("Int32") },
                { "name": "Y", "type": scalar("Int32") }
            ],
            "layout": {
                "size": 8,
                "align": 4,
                "mirrorable": true,
                "fieldOffsets": [
                    { "name": "X", "offset": 0, "size": 4 },
                    { "name": "Y", "offset": 2, "size": 4 }
                ]
            }
        }]),
        json!([{
            "kind": "Struct",
            "key": key("/Script/Fixture.BadAlign", "BadAlign"),
            "fields": [{ "name": "X", "type": scalar("Int32") }],
            "layout": {
                "size": 4,
                "align": 3,
                "mirrorable": true,
                "fieldOffsets": [{ "name": "X", "offset": 0, "size": 4 }]
            }
        }]),
        json!([
            {
                "kind": "Struct",
                "key": key("/Script/Fixture.Inline", "Inline"),
                "fields": [{ "name": "X", "type": scalar("Int32") }]
            },
            {
                "kind": "Class",
                "key": key("/Script/Fixture.Actor", "Actor"),
                "properties": [{
                    "name": "Inline",
                    "type": {
                        "shape": {
                            "kind": "Struct",
                            "key": key("/Script/Fixture.Inline", "Inline"),
                            "layout": { "size": 4, "align": 4, "mirrorable": true }
                        }
                    }
                }]
            }
        ]),
    ];

    for types in cases {
        let diagnostics = parse(types, None, None).expect_err("incomplete layout proof");
        assert!(diagnostics.iter().all(|item| item.code == "invalid_layout"), "{diagnostics:?}");
        assert!(!diagnostics.is_empty());
        for diagnostic in diagnostics {
            assert_eq!(diagnostic.source.as_deref(), Some(SOURCE));
            assert!(diagnostic.type_key.is_some());
        }
    }
}

#[test]
fn metadata_only_structs_default_to_no_binding_capabilities() {
    let metadata = json!({
        "kind": "Struct",
        "key": key("/Script/Fixture.Meta", "Meta"),
        "binding": {
            "status": "MetadataOnly",
            "reasonCode": "struct_mirror_evidence_missing",
            "reason": "fixture struct without evidence"
        },
        "fields": [{ "name": "X", "type": scalar("Int32") }]
    });
    let class = json!({
        "kind": "Class",
        "key": key("/Script/Fixture.Actor", "Actor"),
        "properties": [{
            "name": "Meta",
            "type": { "shape": { "kind": "Struct", "key": key("/Script/Fixture.Meta", "Meta") } },
            "capabilities": {
                "readable": false,
                "writable": false,
                "replaceable": false,
                "hashable": false,
                "frameSlot": false,
                "containerElement": false
            }
        }]
    });
    let mut value = snapshot(json!([metadata, class]), None, None);
    // Normalization above would add a mirror proof to structs without layout;
    // keep this declaration explicitly metadata-only for this contract test.
    value["types"][0].as_object_mut().unwrap().remove("layout");
    value["types"][0]["binding"] = json!({
        "status": "MetadataOnly",
        "reasonCode": "struct_mirror_evidence_missing",
        "reason": "fixture struct without evidence"
    });
    let parsed = parse_snapshot(SOURCE, &value.to_string()).expect("metadata-only struct is valid");
    let structure = parsed
        .types
        .iter()
        .find_map(|def| match def {
            rureal_ir::TypeDef::Struct(structure) => Some(structure),
            _ => None,
        })
        .expect("struct");
    assert!(structure.layout.is_none());
    assert_eq!(structure.binding.status, rureal_ir::BindingStatus::MetadataOnly);

    let bad_capabilities = json!({
        "types": {
            "/Script/Fixture.Meta": type_caps(false, true, false, false, false)
        }
    });
    let mut bad = value.clone();
    bad["capabilities"] = bad_capabilities;
    let diagnostics = parse_snapshot(SOURCE, &bad.to_string())
        .expect_err("metadata-only struct cannot enable value binding");
    assert!(diagnostics.iter().any(|item| item.code == "invalid_binding_capability"));

    let mut readable = value;
    readable["types"][1]["properties"][0]["capabilities"]["readable"] = json!(true);
    let diagnostics = parse_snapshot(SOURCE, &readable.to_string())
        .expect_err("readable property referencing metadata-only struct must fail");
    assert!(diagnostics.iter().any(|item| item.code == "unbindable_member_type"));
}

#[test]
fn generated_structs_require_a_mirror_layout_proof() {
    let mut value = snapshot(
        json!([{
            "kind": "Struct",
            "key": key("/Script/Fixture.Missing", "Missing"),
            "binding": { "status": "Generated" },
            "fields": [{ "name": "X", "type": scalar("Int32") }]
        }]),
        None,
        None,
    );
    value["types"][0].as_object_mut().unwrap().remove("layout");
    value["types"][0]["binding"] = json!({ "status": "Generated" });
    let diagnostics = parse_snapshot(SOURCE, &value.to_string())
        .expect_err("generated struct without layout proof must fail");
    assert!(diagnostics.iter().any(|item| item.code == "missing_struct_layout"));
}

#[test]
fn validates_capability_manifest_limits_and_external_declarations() {
    let types = json!([{
        "kind": "Class",
        "key": key("/Script/Fixture.Actor", "Actor")
    }]);

    let codes_with_zero =
        codes(parse(types.clone(), Some(json!({ "maxContainerDepth": 0 })), None));
    assert_eq!(codes_with_zero, vec!["invalid_capability_limit"]);

    let capabilities =
        json!({ "types": { "/Script/Fixture.Missing": type_caps(true, true, true, true, true) } });
    let codes_unknown_target = codes(parse(types.clone(), Some(capabilities), None));
    assert_eq!(codes_unknown_target, vec!["unknown_capability_target"]);

    let external = json!([{
        "key": key("/Script/Engine.Actor", "Actor"),
        "kind": "Class",
        "origin": "EngineNotExported",
        "reason": "   ",
        "capabilities": type_caps(true, true, true, true, true)
    }]);
    let codes_empty_reason = codes(parse(types.clone(), None, Some(external)));
    assert!(codes_empty_reason.contains(&"invalid_external_type".to_string()));

    let external_duplicate = json!([
        {
            "key": key("/Script/Engine.Actor", "Actor"),
            "kind": "Class",
            "origin": "EngineNotExported",
            "reason": "first",
            "capabilities": type_caps(true, true, true, true, true)
        },
        {
            "key": key("/Script/ENGINE.ACTOR", "Actor"),
            "kind": "Class",
            "origin": "Dynamic",
            "reason": "second",
            "capabilities": type_caps(true, true, true, true, true)
        }
    ]);
    let codes_duplicate = codes(parse(types, None, Some(external_duplicate)));
    assert!(codes_duplicate.contains(&"duplicate_external_type".to_string()));
}
