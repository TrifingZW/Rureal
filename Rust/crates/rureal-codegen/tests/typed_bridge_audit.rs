//! Generated-source audit for the typed call-frame bridge and delegate paths.

mod common;

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_module;
use rureal_codegen::generate;
use serde_json::Value;

use common::{
    array_type, class, delegate_property, enum_type, enumeration, field, map_type,
    object_type_path, ordinary_function, param, scalar, set_type, snapshot, string, struct_type,
    structure, variant,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

fn render_fixture(types: Vec<Value>) -> String {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rureal-typed-bridge-audit")
        .join(format!("{}-{}", std::process::id(), NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(&directory).expect("create scratch directory");
    let input = directory.join("Audit.rureal.json");
    fs::write(&input, snapshot(types).to_string()).expect("write shard");
    let output = directory.join("generated.rs");
    generate(&directory, &output).expect("generate audit fixture");
    let source = fs::read_to_string(&output).expect("read generated source");
    let _ = fs::remove_dir_all(&directory);
    source
}

fn generated_body(source: &str, header: &str) -> String {
    let (_, rest) =
        source.split_once(header).unwrap_or_else(|| panic!("missing generated header {header}"));
    rest.split("\n    pub ").next().expect("method body").to_string()
}

fn audit_static_body(source: &str, header: &str) {
    let body = generated_body(source, header);
    for forbidden in [
        "OwnedScriptValue",
        "ToOwnedScriptValue",
        "Path::new",
        ".unwrap(",
        ".expect(",
        "CallBuffer::new",
        "call.write_",
        "call.read_",
    ] {
        assert!(!body.contains(forbidden), "{header} contains forbidden {forbidden}: {body}");
    }
    assert!(body.contains("plan.validate()?;"), "{header} skips plan validation");
    assert!(
        body.contains("TypedCallFrame::begin(&layout, plan)?;"),
        "{header} skips typed frame setup"
    );
}

fn audit_delegate_body(source: &str, header: &str) {
    let body = generated_body(source, header);
    for forbidden in [
        "OwnedScriptValue",
        "ToOwnedScriptValue",
        "Path::new",
        ".unwrap(",
        ".expect(",
        "rureal_core::script::delegate::add(",
        "rureal_core::script::delegate::remove(",
        "rureal_core::script::delegate::contains(",
        "rureal_core::script::delegate::execute_checked(",
        "rureal_core::script::delegate::broadcast(",
    ] {
        assert!(!body.contains(forbidden), "{header} contains forbidden {forbidden}: {body}");
    }
}

#[test]
fn generated_source_uses_typed_bridge_without_static_owned_value_dependency() {
    let class_path = "/Script/RurealFixture.BridgeAudit";
    let struct_path = "/Script/RurealFixture.BridgeStats";
    let enum_path = "/Script/RurealFixture.BridgeKind";
    let actor_path = "/Script/Engine.Actor";
    let source = render_fixture(vec![
        class("AActor", actor_path, Vec::new(), Vec::new()),
        class(
            "UBridgeAudit",
            class_path,
            vec![delegate_property(
                "OnEvent",
                "Single",
                vec![param("Value", scalar("Int32"), "in")],
                Some(scalar("Int32")),
            )],
            vec![
                ordinary_function(
                    "Probe",
                    vec![
                        param("Input", scalar("Int32"), "in"),
                        param("Count", scalar("UInt32"), "in"),
                        param("Label", string("FString"), "const_ref"),
                        param("Utf8", string("Utf8String"), "const_ref"),
                        param("Values", array_type(scalar("Int32")), "in"),
                        param("Lookup", map_type(string("FString"), scalar("Int32")), "in"),
                        param("Tags", set_type(scalar("Int32")), "in"),
                        param("Kind", enum_type(enum_path, "UInt8", false), "in"),
                        param("Stats", struct_type(struct_path), "in"),
                        param("Target", object_type_path(Some(actor_path)), "in"),
                    ],
                    Some(struct_type(struct_path)),
                ),
                ordinary_function(
                    "ReadText",
                    vec![param("Index", scalar("Int32"), "in")],
                    Some(string("FString")),
                ),
            ],
        ),
        structure(
            "FBridgeStats",
            struct_path,
            vec![
                field("Count", scalar("Int32")),
                field("Kind", enum_type(enum_path, "UInt8", false)),
            ],
        ),
        enumeration(
            "EBridgeKind",
            enum_path,
            "UInt8",
            false,
            vec![variant("Zero", 0), variant("One", 1)],
        ),
    ]);

    for header in ["    pub unsafe fn try_probe(", "    pub fn try_read_text("] {
        audit_static_body(&source, header);
    }
    for header in [
        "    pub fn try_bind_on_event(",
        "    pub fn try_unbind_on_event(",
        "    pub fn try_is_on_event_bound(",
        "    pub fn try_execute_on_event(",
    ] {
        audit_delegate_body(&source, header);
    }
    assert!(
        source.contains("handle.try_execute_checked(self.raw().id(), "),
        "delegate execute must use the epoch-aware handle typed path"
    );
    assert!(
        source.contains("handle.try_add(self.raw().id(), target, function)"),
        "delegate bind must use the epoch-aware handle typed path"
    );
    assert!(
        !source.contains("::execute_checked("),
        "generated delegate source must not call legacy execute_checked directly"
    );
    assert!(!source.contains("Path::new("), "generated source must not construct legacy paths");
    let compact = source.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        compact.contains("pub unsafe fn probe(")
            && source.contains("Option<FBridgeStats>")
            && source.contains("self.try_probe("),
        "compatibility Option wrapper must remain"
    );
    assert!(
        source.contains("::Probe failed: {}"),
        "compatibility wrapper must log typed call errors"
    );

    // Remaining generated ToOwnedScriptValue impls are compatibility-only and documented.
    assert!(
        source
            .contains("Compatibility bridge required by legacy dynamic container/property bounds")
    );
    assert!(
        source.contains("impl rureal_core::script::value::ToOwnedScriptValue for EBridgeKind"),
        "enum compatibility impl remains available for legacy container bounds"
    );

    compile_module(&source).expect("typed bridge audit fixture compiles");
}
