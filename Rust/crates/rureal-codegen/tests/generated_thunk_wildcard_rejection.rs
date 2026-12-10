//! Checks the M3-06 CustomThunk/wildcard contract in production generator output.
//!
//! These signatures must not become ordinary parameter frames: codegen isolates
//! them per member with a stable reason code, and a caller must provide a
//! hand-written typed adapter. Ordinary instance, static, event and RPC frames
//! in the same class must keep generating normally.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::{IR_VERSION, SCHEMA_VERSION, generate};
use serde_json::json;

// Unreal EFunctionFlags as serialized by the exporter.
const FUNC_NET: u32 = 0x0000_0040;
const FUNC_NATIVE: u32 = 0x0000_0400;
const FUNC_EVENT: u32 = 0x0000_0800;
const FUNC_STATIC: u32 = 0x0000_2000;
const FUNC_NET_SERVER: u32 = 0x0020_0000;

struct ScratchDirectory(PathBuf);

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn custom_thunks_and_wildcards_are_rejected_without_hiding_ordinary_frames() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-thunk-wildcard-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated thunk/wildcard fixture directory");
    let directory = ScratchDirectory(directory);

    let shard = json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
        "classes": [{
            "name": "UAdapterFixture",
            "path": "/Script/RurealFixture.AdapterFixture",
            "interfaces": [],
            "properties": [],
            "functions": [
                // Ordinary frames that must survive alongside the rejected members.
                {
                    "name": "ReadOrdinary",
                    "kind": "normal",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Count", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"},
                    "metadata": {"CPP_Default_Count": "2"}
                },
                {
                    "name": "ReadStatic",
                    "static": true,
                    "flags": FUNC_NATIVE | FUNC_STATIC,
                    "params": [],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "OnOrdinaryEvent",
                    "flags": FUNC_NATIVE | FUNC_EVENT,
                    "params": []
                },
                {
                    "name": "SendOrdinaryRpc",
                    "flags": FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },

                // CustomThunk must win over every otherwise-routable entry.
                {
                    "name": "KindThunk",
                    "kind": "custom_thunk",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {
                    "name": "BoolThunk",
                    "customThunk": true,
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {
                    "name": "MetadataThunk",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"cUsToMtHuNk": ""}
                },
                {
                    "name": "EventThunk",
                    "kind": "custom_thunk",
                    "flags": FUNC_NATIVE | FUNC_EVENT,
                    "params": []
                },
                {
                    "name": "RpcThunk",
                    "customThunk": true,
                    "flags": FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                    "params": []
                },
                {
                    "name": "StaticThunk",
                    "kind": "custom_thunk",
                    "static": true,
                    "flags": FUNC_NATIVE | FUNC_STATIC,
                    "params": []
                },

                // Wildcard signatures must reject both the explicit kind/flag and
                // every UHT type-dependent metadata key, including case variants.
                {
                    "name": "KindWildcard",
                    "kind": "wildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {
                    "name": "BoolWildcard",
                    "wildcard": true,
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {
                    "name": "CustomStructureWildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"customStructureParam": "Value"}
                },
                {
                    "name": "ArrayWildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"ARRAYPARM": "Value"}
                },
                {
                    "name": "ArrayDependentWildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"ArrayTypeDependentParams": "Value"}
                },
                {
                    "name": "MapWildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"MapParam": "Value"}
                },
                {
                    "name": "MapKeyWildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"mapkeyparam": "Value"}
                },
                {
                    "name": "MapValueWildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"MapValueParam": "Value"}
                },
                {
                    "name": "SetWildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"SETPARAM": "Value"}
                },
                {
                    "name": "RpcWildcard",
                    "kind": "wildcard",
                    "flags": FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                    "params": []
                }
            ]
        }],
        "structs": [],
        "enums": []
    });
    fs::write(directory.0.join("Adapter.rureal.json"), shard.to_string())
        .expect("write thunk/wildcard shard");
    let output = directory.0.join("generated.rs");
    let report = generate(&directory.0, &output).expect("generate thunk/wildcard bindings");
    let source = fs::read_to_string(output).expect("read generated thunk/wildcard bindings");

    // Every ordinary entry keeps its typed signature and its normal dispatch path.
    let ordinary = [
        ("read_ordinary(&self, count: i32)", "call.invoke_instance(self.raw(), layout)"),
        ("read_static()", "call.invoke_static(layout)"),
        ("on_ordinary_event(&self)", "call.invoke_event(self.raw(), layout)"),
        ("send_ordinary_rpc(&self, value: i32)", "call.invoke_rpc(self.raw(), layout)"),
    ];
    for (signature, invoke) in ordinary {
        let header = format!("    pub fn {signature} -> Option<");
        let (body, _) = source
            .split_once(&header)
            .and_then(|(_, rest)| rest.split_once("\n    }\n"))
            .unwrap_or_else(|| panic!("missing generated wrapper for {signature}"));
        let guard = format!("if !{invoke} {{\n            return None;\n        }}");
        assert!(
            body.contains(&guard),
            "wrong dispatch or failure handling for {signature}: {body}"
        );
        assert_eq!(body.matches("call.invoke_").count(), 1, "multiple dispatches for {signature}");
    }

    // Ordinary default-value handling is not disturbed by neighboring rejections.
    assert!(source.contains("pub fn read_ordinary_with_defaults(&self) -> Option<i32>"));
    assert!(source.contains("self.read_ordinary(2_i32)"));

    // Rejected members contribute no wrapper, layout lookup, doc comment or
    // warm-up entry. That is the explicit "no generic frame" rejection contract.
    const REJECTED: &[(&str, &str)] = &[
        ("KindThunk", "kind_thunk"),
        ("BoolThunk", "bool_thunk"),
        ("MetadataThunk", "metadata_thunk"),
        ("EventThunk", "event_thunk"),
        ("RpcThunk", "rpc_thunk"),
        ("StaticThunk", "static_thunk"),
        ("KindWildcard", "kind_wildcard"),
        ("BoolWildcard", "bool_wildcard"),
        ("CustomStructureWildcard", "custom_structure_wildcard"),
        ("ArrayWildcard", "array_wildcard"),
        ("ArrayDependentWildcard", "array_dependent_wildcard"),
        ("MapWildcard", "map_wildcard"),
        ("MapKeyWildcard", "map_key_wildcard"),
        ("MapValueWildcard", "map_value_wildcard"),
        ("SetWildcard", "set_wildcard"),
        ("RpcWildcard", "rpc_wildcard"),
    ];
    for (reflected, method) in REJECTED {
        assert!(!source.contains(reflected), "rejected {reflected} leaked into generated bindings");
        assert!(
            !source.contains(&format!("fn {method}(")),
            "unexpected wrapper for rejected {reflected}"
        );
    }

    // Only the four ordinary functions acquire layouts; rejected members do not
    // participate in warm-up or in the generated reflection frame surface.
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), ordinary.len());
    assert_eq!(report.classes, 1);
    assert_eq!(report.structs, 0);
    assert_eq!(report.enums, 0);
    assert_eq!(report.functions, ordinary.len());
}
