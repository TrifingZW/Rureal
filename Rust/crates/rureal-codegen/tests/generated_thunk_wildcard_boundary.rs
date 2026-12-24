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

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use common::{
    FUNC_EVENT, FUNC_NATIVE, FUNC_NET, FUNC_NET_SERVER, FUNC_STATIC, array_type, capabilities,
    class, class_type, field, function_with, object_type_path, ordinary_function_with_metadata,
    param, scalar, snapshot, struct_type, structure,
};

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

    let class_path = "/Script/RurealFixture.ThunkBoundary";
    let payload_path = "/Script/RurealFixture.ThunkBoundaryPayload";
    let int = || scalar("Int32");
    let custom = || capabilities(false, false, false, "CustomThunk");
    let wildcard = || capabilities(false, false, false, "Wildcard");
    let regular = || capabilities(true, false, false, "Regular");

    let shard = snapshot(vec![
        class(
            "UThunkBoundary",
            class_path,
            Vec::new(),
            vec![
                // Ordinary controls: these keep their normal entry and defaults.
                ordinary_function_with_metadata(
                    "Echo",
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({"CPP_Default_Value": "7"}),
                ),
                function_with(
                    "EchoStatic",
                    FUNC_NATIVE | FUNC_STATIC,
                    regular(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({}),
                ),
                function_with(
                    "OnEcho",
                    FUNC_NATIVE | FUNC_EVENT,
                    capabilities(true, true, false, "Regular"),
                    Vec::new(),
                    None,
                    json!({}),
                ),
                function_with(
                    "SendEcho",
                    FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                    capabilities(true, false, true, "Regular"),
                    vec![param("Value", int(), "in")],
                    None,
                    json!({}),
                ),
                // A metadata key that narrows a pin type but does not replace
                // the reflected storage type is not a wildcard.
                ordinary_function_with_metadata(
                    "EchoDeterminedOutput",
                    vec![param("Class", class_type(class_path), "in")],
                    Some(object_type_path(Some(class_path))),
                    json!({"DeterminesOutputType": "Class"}),
                ),
                // CustomThunk by kind, boolean, or case-insensitive metadata. The
                // concrete int32/return signature and the leading-zero-free default
                // do not make any of these safe ordinary frames.
                function_with(
                    "EchoThunkKind",
                    FUNC_NATIVE,
                    custom(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({"CPP_Default_Value": "7"}),
                ),
                function_with(
                    "EchoThunkFlag",
                    FUNC_NATIVE,
                    custom(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({}),
                ),
                function_with(
                    "EchoThunkMetadata",
                    FUNC_NATIVE,
                    custom(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({"cUsToMtHuNk": ""}),
                ),
                // A concrete exported struct argument is still not proof that the
                // native thunk consumes it as that mirror.
                function_with(
                    "EchoThunkStruct",
                    FUNC_NATIVE,
                    custom(),
                    vec![param("Payload", struct_type(payload_path), "in")],
                    Some(int()),
                    json!({}),
                ),
                function_with(
                    "EchoThunkNoParams",
                    FUNC_NATIVE,
                    custom(),
                    Vec::new(),
                    None,
                    json!({}),
                ),
                // Rejection is entry-kind driven, not FUNC_Native driven.
                function_with(
                    "EchoThunkNoNative",
                    0,
                    custom(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({}),
                ),
                // CustomThunk wins over a simultaneous wildcard hint.
                function_with(
                    "EchoThunkAndWildcard",
                    FUNC_NATIVE,
                    custom(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({"ArrayParm": "Value"}),
                ),
                // Wildcard by kind, boolean, or any UHT type-dependent key. The
                // concrete reflected property is a placeholder, not a contract.
                function_with(
                    "EchoWildcardKind",
                    FUNC_NATIVE,
                    wildcard(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({}),
                ),
                function_with(
                    "EchoWildcardFlag",
                    FUNC_NATIVE,
                    wildcard(),
                    vec![param("Value", int(), "in")],
                    Some(int()),
                    json!({}),
                ),
                function_with(
                    "EchoWildcardStruct",
                    FUNC_NATIVE,
                    wildcard(),
                    vec![param("Payload", struct_type(payload_path), "in")],
                    Some(int()),
                    json!({"CustomStructureParam": "Payload"}),
                ),
                function_with(
                    "EchoWildcardArray",
                    FUNC_NATIVE,
                    wildcard(),
                    vec![param("Values", array_type(int()), "in")],
                    Some(int()),
                    json!({"ArrayParm": "Values"}),
                ),
                function_with(
                    "EchoWildcardMetadata",
                    FUNC_NATIVE,
                    regular(),
                    vec![param("Value", int(), "in")],
                    None,
                    json!({"WiLdCaRd": "", "CPP_Default_Value": "7"}),
                ),
                // A noncanonical marker on a foreign class must not fall through
                // as an unmarked static function.
                function_with(
                    "EchoForgedAdapter",
                    FUNC_NATIVE | FUNC_STATIC,
                    regular(),
                    vec![param("Value", int(), "in")],
                    None,
                    json!({"rurealTypedThunk": "/Script/Engine.KismetArrayLibrary::Array_Add"}),
                ),
                function_with(
                    "EchoWildcardNoParams",
                    FUNC_NATIVE,
                    wildcard(),
                    Vec::new(),
                    None,
                    json!({}),
                ),
            ],
        ),
        structure("FThunkBoundaryPayload", payload_path, vec![field("Count", int())]),
    ]);
    fs::write(directory.0.join("ThunkBoundary.rureal.json"), shard.to_string())
        .expect("write thunk boundary shard");
    common::write_manifest(&directory.0);
    let output = directory.0.join("generated");
    let (generated, report) = common::generate_split_tree_with_report(&directory.0, &output)
        .expect("generate thunk boundary bindings");
    let source = &generated.source;

    // Ordinary entries keep exactly one typed dispatch and their Option wrapper.
    let ordinary = [
        ("echo", "frame.invoke_instance(self.raw())?;"),
        ("echo_static", "frame.invoke_static()?;"),
        ("on_echo", "frame.invoke_event(self.raw())?;"),
        ("send_echo", "frame.invoke_rpc(self.raw())?;"),
        ("echo_determined_output", "frame.invoke_instance(self.raw())?;"),
    ];
    for (method, invoke) in ordinary {
        let try_method = format!("try_{method}");
        let body = method_body(&source, &try_method);
        assert!(
            body.contains("TypedCallFrame::begin(&layout, plan)?;"),
            "missing typed frame for {method}: {body}"
        );
        assert!(body.contains(invoke), "wrong dispatch for {method}: {body}");
        assert_eq!(body.matches(invoke).count(), 1, "multiple dispatches for {method}");
        let wrapper = method_body(&source, method);
        assert!(
            wrapper.contains(&format!("{try_method}(")),
            "missing compat wrapper for {method}: {wrapper}"
        );
    }

    // The ordinary default wrapper survives next to the rejected members.
    let defaults = method_body(&source, "try_echo_with_defaults");
    assert!(
        defaults.contains("self.try_echo(7_i32)"),
        "missing ordinary default wrapper: {defaults}"
    );
    let default_wrapper = method_body(&source, "echo_with_defaults");
    assert!(default_wrapper.contains("self.try_echo_with_defaults()"));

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
    assert_eq!(
        source.matches("rureal_core::handle::FunctionHandle::resolve(").count(),
        ordinary.len()
    );
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), 0);
    assert_eq!(report.classes, 1);
    assert_eq!(report.structs, 1);
    assert_eq!(report.enums, 0);
    assert_eq!(report.functions, ordinary.len());
    assert!(report.typed_thunk_adapters.is_empty());
}
