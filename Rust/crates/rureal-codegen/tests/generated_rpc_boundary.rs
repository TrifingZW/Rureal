//! Pins the M3-06 boundary for non-native RPCs and RPC returns/out parameters.
//!
//! A replicated network function without a native callspace entry cannot be
//! invoked locally without changing semantics, and a remote dispatch cannot
//! publish a return value or an out parameter. Codegen must isolate both cases
//! per member with a stable reason code instead of emitting an ordinary
//! instance/event frame that would silently become a local call.
//!
//! Accepted native RPC inputs keep using `CallBuffer::invoke_rpc`, which hands
//! callspace selection to the host.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::{IR_VERSION, SCHEMA_VERSION, generate};
use serde_json::json;

// Unreal EFunctionFlags as serialized by the exporter.
const FUNC_NET: u32 = 0x0000_0040;
const FUNC_NATIVE: u32 = 0x0000_0400;
const FUNC_EVENT: u32 = 0x0000_0800;
const FUNC_NET_MULTICAST: u32 = 0x0000_4000;
const FUNC_NET_SERVER: u32 = 0x0020_0000;
const FUNC_NET_CLIENT: u32 = 0x0100_0000;

struct ScratchDirectory(PathBuf);

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rpc_returns_and_out_parameters_never_become_local_calls() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-rpc-boundary-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated RPC boundary fixture directory");
    let directory = ScratchDirectory(directory);

    let native_server = FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER;
    let native_client = FUNC_NATIVE | FUNC_NET | FUNC_NET_CLIENT;
    let native_multicast = FUNC_NATIVE | FUNC_NET | FUNC_NET_MULTICAST;

    let shard = json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
        "classes": [{
            "name": "URpcBoundary",
            "path": "/Script/RurealFixture.RpcBoundary",
            "interfaces": [],
            "properties": [],
            "functions": [
                // Native RPC inputs are the only shape a remote send can carry.
                {
                    "name": "SendInputs",
                    "flags": native_server,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {
                    "name": "SendConstRef",
                    "flags": native_client,
                    "params": [{
                        "name": "Label",
                        "type": {"kind": "string"},
                        "direction": "const_ref"
                    }]
                },
                {
                    "name": "SendMulticast",
                    "flags": native_multicast,
                    "params": [
                        {"name": "Count", "type": {"kind": "int32"}},
                        {
                            "name": "Label",
                            "type": {"kind": "string"},
                            "direction": "const_ref"
                        }
                    ]
                },
                // A local instance entry stays ordinary next to the RPCs.
                {
                    "name": "ReadLocal",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"}
                },

                // Native RPC with a return or out/inout slot: remote dispatch
                // cannot publish it, and a local call would change semantics.
                {
                    "name": "RejectsReturn",
                    "flags": native_server,
                    "params": [],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "RejectsOut",
                    "flags": native_server,
                    "params": [{"name": "Out", "type": {"kind": "int32"}, "direction": "out"}]
                },
                {
                    "name": "RejectsInOut",
                    "flags": native_client,
                    "params": [{"name": "Both", "type": {"kind": "int32"}, "direction": "inout"}]
                },

                // Non-native RPCs: no native callspace entry exists, so even an
                // input-only signature must be rejected rather than invoked.
                {
                    "name": "NoNativeInputs",
                    "flags": FUNC_NET | FUNC_NET_SERVER,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {
                    "name": "NoNativeReturn",
                    "flags": FUNC_NET | FUNC_NET_SERVER,
                    "params": [],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "NoNativeOut",
                    "flags": FUNC_NET | FUNC_NET_CLIENT,
                    "params": [{"name": "Out", "type": {"kind": "int32"}, "direction": "out"}]
                },
                {
                    "name": "NoNativeMulticastOut",
                    "flags": FUNC_NET | FUNC_NET_MULTICAST,
                    "params": [{"name": "Out", "type": {"kind": "int32"}, "direction": "out"}]
                },
                // The event bit on a non-native RPC must not fall through to
                // event dispatch either.
                {
                    "name": "NoNativeEventRpc",
                    "flags": FUNC_NET | FUNC_NET_SERVER | FUNC_EVENT,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },

                // The explicit kind alone must not select a local entry either,
                // with or without the native flag.
                {
                    "name": "KindOnlyNoNative",
                    "kind": "rpc",
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {
                    "name": "KindOnlyReturn",
                    "kind": "rpc",
                    "flags": FUNC_NATIVE,
                    "params": [],
                    "return": {"kind": "int32"}
                }
            ]
        }],
        "structs": [],
        "enums": []
    });
    fs::write(directory.0.join("RpcBoundary.rureal.json"), shard.to_string())
        .expect("write RPC boundary shard");
    let output = directory.0.join("generated.rs");
    let report = generate(&directory.0, &output).expect("generate RPC boundary bindings");
    let source = fs::read_to_string(output).expect("read generated RPC boundary bindings");

    // Every accepted entry keeps its typed signature and the RPC dispatch path.
    let accepted = [
        ("send_inputs(&self, value: i32)", "call.invoke_rpc(self.raw(), layout)"),
        ("send_const_ref(&self, label: &str)", "call.invoke_rpc(self.raw(), layout)"),
        ("send_multicast(&self, count: i32, label: &str)", "call.invoke_rpc(self.raw(), layout)"),
        ("read_local(&self, value: i32)", "call.invoke_instance(self.raw(), layout)"),
    ];
    let accepted_count = accepted.len();
    for (signature, invoke) in accepted {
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

    // Only the accepted RPCs use the RPC entry, and no rejected member was
    // downgraded to an ordinary instance or event frame.
    assert_eq!(source.matches("call.invoke_rpc(self.raw(), layout)").count(), 3);
    assert_eq!(source.matches("call.invoke_instance(self.raw(), layout)").count(), 1);
    assert_eq!(source.matches("call.invoke_event(self.raw(), layout)").count(), 0);
    assert!(!source.contains("call.invoke_static(layout)"));

    // Rejected members leave no wrapper, layout lookup or reflected-name string.
    const REJECTED: &[(&str, &str)] = &[
        ("RejectsReturn", "rejects_return"),
        ("RejectsOut", "rejects_out"),
        ("RejectsInOut", "rejects_in_out"),
        ("NoNativeInputs", "no_native_inputs"),
        ("NoNativeReturn", "no_native_return"),
        ("NoNativeOut", "no_native_out"),
        ("NoNativeMulticastOut", "no_native_multicast_out"),
        ("NoNativeEventRpc", "no_native_event_rpc"),
        ("KindOnlyNoNative", "kind_only_no_native"),
        ("KindOnlyReturn", "kind_only_return"),
    ];
    for (reflected, method) in REJECTED {
        assert!(!source.contains(reflected), "rejected {reflected} leaked into generated bindings");
        assert!(!source.contains(&format!("fn {method}(")), "unexpected wrapper for {reflected}");
    }

    // Only the accepted entries acquire layouts.
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), accepted_count);
    assert_eq!(report.classes, 1);
    assert_eq!(report.structs, 0);
    assert_eq!(report.enums, 0);
    assert_eq!(report.functions, accepted_count);
}
