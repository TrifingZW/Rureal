//! Pins the M3-06 boundary for non-native RPCs and RPC returns/out parameters.
//!
//! A replicated network function without a native callspace entry cannot be
//! invoked locally without changing semantics, and a remote dispatch cannot
//! publish a return value or an out parameter. Codegen must isolate both cases
//! per member with a stable reason code instead of emitting an ordinary
//! instance/event frame that would silently become a local call.
//!
//! Accepted native RPC inputs keep using `CallBuffer::invoke_rpc`, which hands
//! callspace selection to the host. `WithValidation` marks the sender itself;
//! only a separately reflected `_Validate` callback is excluded.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::{IR_VERSION, SCHEMA_VERSION, generate};
use serde_json::json;

// Unreal EFunctionFlags as serialized by the exporter.
const FUNC_NET: u32 = 0x0000_0040;
const FUNC_NET_RELIABLE: u32 = 0x0000_0080;
const FUNC_NET_REQUEST: u32 = 0x0000_0100;
const FUNC_NATIVE: u32 = 0x0000_0400;
const FUNC_NET_RESPONSE: u32 = 0x0000_1000;
const FUNC_EVENT: u32 = 0x0000_0800;
const FUNC_NET_MULTICAST: u32 = 0x0000_4000;
const FUNC_NET_SERVER: u32 = 0x0020_0000;
const FUNC_HAS_OUT_PARMS: u32 = 0x0040_0000;
const FUNC_NET_CLIENT: u32 = 0x0100_0000;
const FUNC_BLUEPRINT_EVENT: u32 = 0x0800_0000;
const FUNC_NET_VALIDATE: u32 = 0x8000_0000;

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
                        "direction": "const_ref", "ref": true, "const": true
                    }]
                },
                {
                    "name": "SendMulticast",
                    "flags": native_multicast | FUNC_EVENT,
                    "metadata": {"CPP_Default_Count": "3"},
                    "params": [
                        {"name": "Count", "type": {"kind": "int32"}},
                        {
                            "name": "Label",
                            "type": {"kind": "string"},
                            "direction": "const_ref", "default": "ready"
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

                // ReferenceParm alone is writable, even without CPF_OutParm or FUNC_HasOutParms.
                {
                    "name": "RejectsRefOnly", "flags": native_client | FUNC_EVENT,
                    "params": [{"name": "Counter", "type": {"kind": "int32"},
                        "out": false, "ref": true, "const": false}]
                },
                // A regular function may label this ConstRef, but UE 5.8 rejects
                // the explicit OutParm flag on replicated arguments.
                {
                    "name": "ConstOutFlag", "flags": native_client,
                    "params": [{"name": "Payload", "type": {"kind": "string"},
                        "out": true, "ref": true, "const": true, "direction": "const_ref"}]
                },
                {"name": "StaleOutFlag", "flags": native_server | FUNC_HAS_OUT_PARMS, "params": []},
                // `WithValidation` sets FUNC_NetValidate on the sender itself, so an
                // otherwise valid native RPC keeps its dispatch entry.
                {
                    "name": "SendValidated",
                    "flags": native_server | FUNC_NET_RELIABLE | FUNC_NET_VALIDATE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                // A separately reflected `_Validate` callback is invoked by the network
                // layer; its otherwise valid sender signature must not become a second
                // dispatch entry for the same callspace.
                {
                    "name": "RejectsValidate_Validate",
                    "flags": native_server | FUNC_NET_VALIDATE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "bool"}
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

                // Non-native plus multiple output failures must retain all reasons, even
                // when direction is only available via the original UHT property flags.
                {
                    "name": "NoNativeMixed",
                    "flags": FUNC_NET | FUNC_NET_CLIENT | FUNC_EVENT,
                    "params": [
                        {"name": "OutLabel", "type": {"kind": "string"}, "out": true},
                        {"name": "Count", "type": {"kind": "int32"}, "out": true, "ref": true}
                    ],
                    "return": {"kind": "bool"}
                },
                {
                    "name": "NoNativeRef", "kind": "blueprint_event",
                    "flags": FUNC_NET | FUNC_NET_SERVER | FUNC_BLUEPRINT_EVENT,
                    "params": [
                        {"name": "Counter", "type": {"kind": "int32"}, "ref": true},
                        {"name": "Delta", "type": {"kind": "int32"}, "default": 1}
                    ]
                },
                // A second exclusion must not hide the network and output failures.
                {
                    "name": "NoNativeMarked", "flags": FUNC_NET | FUNC_NET_CLIENT | FUNC_HAS_OUT_PARMS,
                    "metadata": {"CustomThunk": "", "CPP_Default_Amount": "2"},
                    "params": [
                        {"name": "Label", "type": {"kind": "string"}, "out": true, "const": true},
                        {"name": "Amount", "type": {"kind": "int32"}}
                    ],
                    "return": {"kind": "bool"}
                },
                // UHT marks service requests as Net|NetReliable|NetRequest custom thunks
                // without a Server/Client/Multicast target.
                {
                    "name": "ServiceRequest",
                    "kind": "custom_thunk",
                    "flags": FUNC_NATIVE | FUNC_NET | FUNC_NET_RELIABLE | FUNC_NET_REQUEST,
                    "params": []
                },
                {
                    "name": "ServiceResponse",
                    "flags": FUNC_NATIVE | FUNC_NET | FUNC_NET_RELIABLE | FUNC_NET_RESPONSE,
                    "params": []
                },
                {"name": "MissingTarget", "flags": FUNC_NET | FUNC_NATIVE, "params": []},
                {"name": "MissingNet", "flags": FUNC_NATIVE | FUNC_NET_SERVER, "params": []},
                // The explicit kind alone must not select a local entry either,
                // with or without the native flag.
                {
                    "name": "KindOnlyNoNative",
                    "kind": "rpc",
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                {"name": "KindOnlyNative", "kind": "rpc", "flags": FUNC_NATIVE, "params": []},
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
    // `SendValidated` is the control for `RejectsValidate_Validate`: the same
    // native server signature without a `_Validate` name keeps its sender.
    let accepted = [
        ("send_inputs(&self, value: i32)", "call.invoke_rpc(self.raw(), layout)"),
        ("send_const_ref(&self, label: &str)", "call.invoke_rpc(self.raw(), layout)"),
        ("send_multicast(&self, count: i32, label: &str)", "call.invoke_rpc(self.raw(), layout)"),
        ("send_validated(&self, value: i32)", "call.invoke_rpc(self.raw(), layout)"),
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
        if invoke.contains("invoke_rpc") {
            assert!(body.starts_with("()> {"));
            let guard = body.find("if layout.return_offset() != -1").expect("reject live return");
            assert!(guard < body.find("CallBuffer::new(").expect("allocate frame"));
            assert!(!body.contains("call.read_") && !body.contains("call.return_readable("));
        }
    }

    // The layout is rendered through the shared formatter, so compare normalized
    // whitespace instead of assuming a single physical line.
    let compact = source.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(compact.contains(r#""SendMulticast", &["Count", "Label"], &[0, 3],"#));
    assert!(source.contains(concat!(
        "pub fn send_multicast_with_defaults(&self) -> Option<()> {\n",
        "        self.send_multicast(3_i32, \"ready\")\n    }"
    )));

    // Only the accepted RPCs use the RPC entry, and no rejected member was
    // downgraded to an ordinary instance or event frame.
    assert_eq!(source.matches("call.invoke_rpc(self.raw(), layout)").count(), 4);
    assert_eq!(source.matches("call.invoke_instance(self.raw(), layout)").count(), 1);
    assert_eq!(source.matches("call.invoke_event(self.raw(), layout)").count(), 0);
    assert!(!source.contains("call.invoke_static(layout)"));

    // Rejected members leave no wrapper, layout lookup or reflected-name string.
    const REJECTED: &[(&str, &str)] = &[
        ("RejectsReturn", "rejects_return"),
        ("RejectsOut", "rejects_out"),
        ("RejectsInOut", "rejects_in_out"),
        ("RejectsRefOnly", "rejects_ref_only"),
        ("ConstOutFlag", "const_out_flag"),
        ("StaleOutFlag", "stale_out_flag"),
        ("RejectsValidate_Validate", "rejects_validate_validate"),
        ("NoNativeInputs", "no_native_inputs"),
        ("NoNativeReturn", "no_native_return"),
        ("NoNativeOut", "no_native_out"),
        ("NoNativeMulticastOut", "no_native_multicast_out"),
        ("NoNativeEventRpc", "no_native_event_rpc"),
        ("NoNativeMixed", "no_native_mixed"),
        ("NoNativeRef", "no_native_ref"),
        ("NoNativeMarked", "no_native_marked"),
        ("ServiceRequest", "service_request"),
        ("ServiceResponse", "service_response"),
        ("MissingTarget", "missing_target"),
        ("MissingNet", "missing_net"),
        ("KindOnlyNative", "kind_only_native"),
        ("KindOnlyNoNative", "kind_only_no_native"),
        ("KindOnlyReturn", "kind_only_return"),
    ];
    for (reflected, method) in REJECTED {
        assert!(!source.contains(reflected), "rejected {reflected} leaked into generated bindings");
        assert!(!source.contains(&format!("fn {method}(")), "unexpected wrapper for {reflected}");
        assert!(!source.contains(&format!("fn {method}_with_defaults(")));
    }

    // The report distinguishes the host constraint from the UE synchronous-output rule.
    assert_eq!(report.rpc_exclusions.len(), REJECTED.len());
    let exclusion = |name: &str| {
        let prefix = format!("/Script/RurealFixture.RpcBoundary::{name}: rpc-callspace:");
        report.rpc_exclusions.iter().find(|line| line.starts_with(&prefix)).expect("RPC reason")
    };
    assert!(exclusion("RejectsReturn").contains("rpc-sync-return"));
    assert!(exclusion("RejectsOut").contains("rpc-sync-out: Out 'Out'"));
    assert!(exclusion("RejectsInOut").contains("rpc-sync-inout: InOut 'Both'"));
    for name in ["RejectsRefOnly", "NoNativeRef"] {
        assert!(exclusion(name).contains("rpc-sync-inout: InOut 'Counter'"));
    }
    assert!(exclusion("NoNativeRef").contains("rpc-non-native"));
    for reason in
        ["rpc-non-native", "rpc-sync-return", "CPF_OutParm on 'Label'", "FUNC_HasOutParms"]
    {
        assert!(exclusion("NoNativeMarked").contains(reason), "missing {reason}");
    }
    assert!(exclusion("ConstOutFlag").contains("CPF_OutParm on 'Payload'"));
    assert!(exclusion("StaleOutFlag").contains("FUNC_HasOutParms"));
    let validate = exclusion("RejectsValidate_Validate");
    assert!(validate.contains("rpc-validate"), "{validate}");
    assert!(validate.contains("'RejectsValidate_Validate'"), "{validate}");
    assert!(validate.contains("rpc-sync-return"), "{validate}");
    assert!(!validate.contains("rpc-flags"), "{validate}");
    assert!(exclusion("NoNativeInputs").contains("rpc-non-native"));
    assert!(!exclusion("NoNativeInputs").contains("rpc-sync-"));
    for reason in
        ["'client' RPC", "rpc-non-native", "rpc-sync-return", "Out 'OutLabel'", "InOut 'Count'"]
    {
        assert!(exclusion("NoNativeMixed").contains(reason));
    }
    for name in ["ServiceRequest", "ServiceResponse"] {
        assert!(exclusion(name).contains("rpc-service"));
    }
    for name in ["KindOnlyNative", "MissingNet", "MissingTarget", "KindOnlyReturn"] {
        assert!(exclusion(name).contains("rpc-flags"));
    }
    assert!(exclusion("KindOnlyReturn").contains("rpc-sync-return"));

    // Only the accepted entries acquire layouts.
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), accepted_count);
    assert_eq!(report.classes, 1);
    assert_eq!(report.structs, 0);
    assert_eq!(report.enums, 0);
    assert_eq!(report.functions, accepted_count);
    assert!(report.typed_thunk_adapters.is_empty());
}
