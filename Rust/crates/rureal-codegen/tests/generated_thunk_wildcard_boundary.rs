//! Pins the M3-06 decision boundary for generated CustomThunk/wildcard entries.
//!
//! A reflected signature that *looks* fully concrete is not evidence that a
//! custom thunk reads the frame through those properties. The same is true when
//! `CustomStructureParam` or `ArrayParm` names a parameter whose reflected type
//! is already concrete. Those members must stay out of the generated typed call
//! frame surface; only an explicit hand-written adapter may expose them.
//!
//! Ordinary instance, static, event and RPC entries in the same class must keep
//! generating, and metadata that does not select a placeholder pin (for example
//! `DeterminesOutputType`) must not be mistaken for a wildcard.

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

fn method_body<'a>(source: &'a str, method: &str) -> &'a str {
    let header = format!("    pub fn {method}(");
    let (_, rest) =
        source.split_once(&header).unwrap_or_else(|| panic!("missing generated method {method}"));
    rest.split_once("\n    }\n")
        .unwrap_or_else(|| panic!("unterminated generated method {method}"))
        .0
}

#[test]
fn concrete_thunk_and_wildcard_signatures_stay_out_of_generated_frames() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-thunk-boundary-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated thunk boundary fixture directory");
    let directory = ScratchDirectory(directory);

    let shard = json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
        "classes": [{
            "name": "UThunkBoundary",
            "path": "/Script/RurealFixture.ThunkBoundary",
            "interfaces": [],
            "properties": [],
            "functions": [
                // Ordinary controls: these keep their normal entry and defaults.
                {
                    "name": "Echo",
                    "kind": "normal",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"},
                    "metadata": {"CPP_Default_Value": "7"}
                },
                {
                    "name": "EchoStatic",
                    "kind": "static",
                    "flags": FUNC_NATIVE | FUNC_STATIC,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "OnEcho",
                    "flags": FUNC_NATIVE | FUNC_EVENT,
                    "params": []
                },
                {
                    "name": "SendEcho",
                    "flags": FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}]
                },
                // A metadata key that narrows a pin type but does not replace
                // the reflected storage type is not a wildcard.
                {
                    "name": "EchoDeterminedOutput",
                    "kind": "normal",
                    "flags": FUNC_NATIVE,
                    "params": [{
                        "name": "Class",
                        "type": {"kind": "class", "path": "/Script/RurealFixture.ThunkBoundary"}
                    }],
                    "return": {"kind": "object", "path": "/Script/RurealFixture.ThunkBoundary"},
                    "metadata": {"DeterminesOutputType": "Class"}
                },

                // CustomThunk by kind, boolean, or case-insensitive metadata. The
                // concrete int32/return signature and the leading-zero-free default
                // do not make any of these safe ordinary frames.
                {
                    "name": "EchoThunkKind",
                    "kind": "custom_thunk",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"},
                    "metadata": {"CPP_Default_Value": "7"}
                },
                {
                    "name": "EchoThunkFlag",
                    "kind": "normal",
                    "customThunk": true,
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "EchoThunkMetadata",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"},
                    "metadata": {"cUsToMtHuNk": ""}
                },
                // A concrete exported struct argument is still not proof that the
                // native thunk consumes it as that mirror.
                {
                    "name": "EchoThunkStruct",
                    "kind": "custom_thunk",
                    "flags": FUNC_NATIVE,
                    "params": [{
                        "name": "Payload",
                        "type": {"kind": "struct", "path": "/Script/RurealFixture.ThunkBoundaryPayload"}
                    }],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "EchoThunkNoParams",
                    "kind": "custom_thunk",
                    "flags": FUNC_NATIVE,
                    "params": []
                },
                // Rejection is entry-kind driven, not FUNC_Native driven.
                {
                    "name": "EchoThunkNoNative",
                    "kind": "custom_thunk",
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"}
                },
                // CustomThunk wins over a simultaneous wildcard hint.
                {
                    "name": "EchoThunkAndWildcard",
                    "kind": "custom_thunk",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"ArrayParm": "Value"}
                },

                // Wildcard by kind, boolean, or any UHT type-dependent key. The
                // concrete reflected property is a placeholder, not a contract.
                {
                    "name": "EchoWildcardKind",
                    "kind": "wildcard",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "EchoWildcardFlag",
                    "kind": "normal",
                    "wildcard": true,
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "return": {"kind": "int32"}
                },
                {
                    "name": "EchoWildcardStruct",
                    "flags": FUNC_NATIVE,
                    "params": [{
                        "name": "Payload",
                        "type": {"kind": "struct", "path": "/Script/RurealFixture.ThunkBoundaryPayload"}
                    }],
                    "return": {"kind": "int32"},
                    "metadata": {"CustomStructureParam": "Payload"}
                },
                {
                    "name": "EchoWildcardArray",
                    "flags": FUNC_NATIVE,
                    "params": [{
                        "name": "Values",
                        "type": {"kind": "array", "inner": {"kind": "int32"}}
                    }],
                    "return": {"kind": "int32"},
                    "metadata": {"ArrayParm": "Values"}
                },
                {
                    "name": "EchoWildcardMetadata",
                    "flags": FUNC_NATIVE,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"WiLdCaRd": "", "CPP_Default_Value": "7"}
                },
                // A noncanonical marker on a foreign class must not fall through
                // as an unmarked static function.
                {
                    "name": "EchoForgedAdapter",
                    "flags": FUNC_NATIVE | FUNC_STATIC,
                    "params": [{"name": "Value", "type": {"kind": "int32"}}],
                    "metadata": {"rurealTypedThunk": "/Script/Engine.KismetArrayLibrary::Array_Add"}
                },
                {
                    "name": "EchoWildcardNoParams",
                    "kind": "wildcard",
                    "flags": FUNC_NATIVE,
                    "params": []
                }
            ]
        }],
        "structs": [{
            "name": "FThunkBoundaryPayload",
            "path": "/Script/RurealFixture.ThunkBoundaryPayload",
            "fields": [{"name": "Count", "type": {"kind": "int32"}}]
        }],
        "enums": []
    });
    fs::write(directory.0.join("ThunkBoundary.rureal.json"), shard.to_string())
        .expect("write thunk boundary shard");
    let output = directory.0.join("generated.rs");
    let report = generate(&directory.0, &output).expect("generate thunk boundary bindings");
    let source = fs::read_to_string(output).expect("read generated thunk boundary bindings");

    // Ordinary entries keep exactly one typed dispatch and their normal failure guard.
    let ordinary = [
        ("echo", "call.invoke_instance(self.raw(), layout)"),
        ("echo_static", "call.invoke_static(layout)"),
        ("on_echo", "call.invoke_event(self.raw(), layout)"),
        ("send_echo", "call.invoke_rpc(self.raw(), layout)"),
        ("echo_determined_output", "call.invoke_instance(self.raw(), layout)"),
    ];
    for (method, invoke) in ordinary {
        let body = method_body(&source, method);
        let guard = format!("if !{invoke} {{\n            return None;\n        }}");
        assert!(body.contains(&guard), "wrong dispatch for {method}: {body}");
        assert_eq!(body.matches("call.invoke_").count(), 1, "multiple dispatches for {method}");
    }

    // The ordinary default wrapper survives next to the rejected members.
    let defaults = method_body(&source, "echo_with_defaults");
    assert!(defaults.contains("self.echo(7_i32)"), "missing ordinary default wrapper: {defaults}");

    // Rejected members leave no wrapper, default wrapper, layout lookup or
    // reflected-name string. This is the explicit generated rejection contract.
    const REJECTED: &[(&str, &str)] = &[
        ("EchoThunkKind", "echo_thunk_kind"),
        ("EchoThunkFlag", "echo_thunk_flag"),
        ("EchoThunkMetadata", "echo_thunk_metadata"),
        ("EchoThunkStruct", "echo_thunk_struct"),
        ("EchoThunkNoParams", "echo_thunk_no_params"),
        ("EchoThunkNoNative", "echo_thunk_no_native"),
        ("EchoThunkAndWildcard", "echo_thunk_and_wildcard"),
        ("EchoWildcardKind", "echo_wildcard_kind"),
        ("EchoWildcardFlag", "echo_wildcard_flag"),
        ("EchoWildcardStruct", "echo_wildcard_struct"),
        ("EchoWildcardArray", "echo_wildcard_array"),
        ("EchoWildcardMetadata", "echo_wildcard_metadata"),
        ("EchoForgedAdapter", "echo_forged_adapter"),
        ("EchoWildcardNoParams", "echo_wildcard_no_params"),
    ];
    for (reflected, method) in REJECTED {
        assert!(!source.contains(reflected), "rejected {reflected} leaked into generated bindings");
        assert!(!source.contains(&format!("fn {method}(")), "unexpected wrapper for {reflected}");
        assert!(
            !source.contains(&format!("{method}_with_defaults")),
            "unexpected default wrapper for {reflected}"
        );
    }

    // Only the five ordinary entries acquire layouts and participate in warm-up.
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), ordinary.len());
    assert_eq!(report.classes, 1);
    assert_eq!(report.structs, 1);
    assert_eq!(report.enums, 0);
    assert_eq!(report.functions, ordinary.len());
    assert!(report.typed_thunk_adapters.is_empty());
}
