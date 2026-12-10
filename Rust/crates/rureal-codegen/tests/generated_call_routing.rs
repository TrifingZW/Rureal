//! Checks the M3-06 routing and exclusion contracts in production generator output.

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
fn routes_flagged_functions_without_exposing_explicit_custom_thunks() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-call-routing-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated routing fixture directory");
    let directory = ScratchDirectory(directory);

    // A server RPC can also have the event bit; network routing must take precedence.
    let event_flags = FUNC_NATIVE | FUNC_EVENT;
    let rpc_flags = event_flags | FUNC_NET | FUNC_NET_SERVER;
    let static_flags = FUNC_NATIVE | FUNC_STATIC;
    let shard = json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
        "classes": [{
            "name": "URoutingFixture",
            "path": "/Script/RurealFixture.RoutingFixture",
            "interfaces": [],
            "properties": [],
            "functions": [
                {"name": "ReadNative", "flags": FUNC_NATIVE, "params": []},
                {"name": "ReadStatic", "flags": static_flags, "params": []},
                {"name": "OnNativeEvent", "flags": event_flags, "params": []},
                {"name": "SendServer", "flags": rpc_flags, "params": []},
                {
                    "name": "KindThunk", "kind": "custom_thunk",
                    "flags": event_flags, "params": []
                },
                {
                    "name": "MetadataThunk", "metadata": {"cUsToMtHuNk": ""},
                    "flags": rpc_flags, "params": []
                },
                {
                    "name": "StaticThunk", "customThunk": true,
                    "flags": static_flags, "params": []
                }
            ]
        }],
        "structs": [],
        "enums": []
    });
    fs::write(directory.0.join("Routing.rureal.json"), shard.to_string())
        .expect("write routing shard");
    let output = directory.0.join("generated.rs");
    let report = generate(&directory.0, &output).expect("generate routing bindings");
    let source = fs::read_to_string(output).expect("read generated routing bindings");

    let routes = [
        ("read_native(&self)", "call.invoke_instance(self.raw(), layout)"),
        ("read_static()", "call.invoke_static(layout)"),
        ("on_native_event(&self)", "call.invoke_event(self.raw(), layout)"),
        ("send_server(&self)", "call.invoke_rpc(self.raw(), layout)"),
    ];
    for (signature, invoke) in routes {
        let header = format!("    pub fn {signature} -> Option<()> {{\n");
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

    for (reflected, method) in [
        ("KindThunk", "kind_thunk"),
        ("MetadataThunk", "metadata_thunk"),
        ("StaticThunk", "static_thunk"),
    ] {
        assert!(!source.contains(&format!("fn {method}(")), "unexpected wrapper for {reflected}");
        assert!(
            !source.contains(&format!("{reflected:?}")),
            "unexpected layout lookup for {reflected}"
        );
    }
    assert_eq!(report.functions, routes.len());
}
