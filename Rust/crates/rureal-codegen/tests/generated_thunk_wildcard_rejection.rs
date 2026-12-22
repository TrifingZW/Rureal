//! Checks the M3-06 CustomThunk/wildcard contract in production generator output.
//!
//! These signatures must not become ordinary parameter frames: codegen isolates
//! them per member with a stable reason code, and a caller must provide a
//! hand-written typed adapter. Ordinary instance, static, event and RPC frames
//! in the same class must keep generating normally.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::generate;
use serde_json::json;

use common::{
    FUNC_EVENT, FUNC_NATIVE, FUNC_NET, FUNC_NET_SERVER, FUNC_STATIC, capabilities, class,
    function_with, ordinary_function_with_metadata, param, scalar, snapshot,
};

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

    let int = || scalar("Int32");
    let regular = || capabilities(true, false, false, "Regular");
    let custom = || capabilities(false, false, false, "CustomThunk");
    let wildcard = || capabilities(false, false, false, "Wildcard");

    let shard = snapshot(vec![class(
        "UAdapterFixture",
        "/Script/RurealFixture.AdapterFixture",
        Vec::new(),
        vec![
            // Ordinary frames that must survive alongside the rejected members.
            ordinary_function_with_metadata(
                "ReadOrdinary",
                vec![param("Count", int(), "in")],
                Some(int()),
                json!({"CPP_Default_Count": "2"}),
            ),
            function_with(
                "ReadStatic",
                FUNC_NATIVE | FUNC_STATIC,
                regular(),
                Vec::new(),
                Some(int()),
                json!({}),
            ),
            function_with(
                "OnOrdinaryEvent",
                FUNC_NATIVE | FUNC_EVENT,
                capabilities(true, true, false, "Regular"),
                Vec::new(),
                None,
                json!({}),
            ),
            function_with(
                "SendOrdinaryRpc",
                FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                capabilities(true, false, true, "Regular"),
                vec![param("Value", int(), "in")],
                None,
                json!({}),
            ),
            // CustomThunk must win over every otherwise-routable entry.
            function_with(
                "KindThunk",
                FUNC_NATIVE,
                custom(),
                vec![param("Value", int(), "in")],
                None,
                json!({}),
            ),
            function_with(
                "BoolThunk",
                FUNC_NATIVE,
                custom(),
                vec![param("Value", int(), "in")],
                None,
                json!({}),
            ),
            function_with(
                "MetadataThunk",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"cUsToMtHuNk": ""}),
            ),
            function_with(
                "EventThunk",
                FUNC_NATIVE | FUNC_EVENT,
                custom(),
                Vec::new(),
                None,
                json!({}),
            ),
            function_with(
                "RpcThunk",
                FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                capabilities(true, false, true, "Regular"),
                Vec::new(),
                None,
                json!({"CustomThunk": ""}),
            ),
            function_with(
                "StaticThunk",
                FUNC_NATIVE | FUNC_STATIC,
                custom(),
                Vec::new(),
                None,
                json!({}),
            ),
            // Wildcard signatures must reject both the explicit kind/flag and
            // every UHT type-dependent metadata key, including case variants.
            function_with(
                "KindWildcard",
                FUNC_NATIVE,
                wildcard(),
                vec![param("Value", int(), "in")],
                None,
                json!({}),
            ),
            function_with(
                "BoolWildcard",
                FUNC_NATIVE,
                wildcard(),
                vec![param("Value", int(), "in")],
                None,
                json!({}),
            ),
            function_with(
                "CustomStructureWildcard",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"customStructureParam": "Value"}),
            ),
            function_with(
                "ArrayWildcard",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"ARRAYPARM": "Value"}),
            ),
            function_with(
                "ArrayDependentWildcard",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"ArrayTypeDependentParams": "Value"}),
            ),
            function_with(
                "MapWildcard",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"MapParam": "Value"}),
            ),
            function_with(
                "MapKeyWildcard",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"mapkeyparam": "Value"}),
            ),
            function_with(
                "MapValueWildcard",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"MapValueParam": "Value"}),
            ),
            function_with(
                "SetWildcard",
                FUNC_NATIVE,
                regular(),
                vec![param("Value", int(), "in")],
                None,
                json!({"SETPARAM": "Value"}),
            ),
            function_with(
                "RpcWildcard",
                FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                capabilities(true, false, true, "Regular"),
                Vec::new(),
                None,
                json!({"Wildcard": ""}),
            ),
        ],
    )]);
    fs::write(directory.0.join("Adapter.rureal.json"), shard.to_string())
        .expect("write thunk/wildcard shard");
    let output = directory.0.join("generated.rs");
    let report = generate(&directory.0, &output).expect("generate thunk/wildcard bindings");
    let source = fs::read_to_string(output).expect("read generated thunk/wildcard bindings");

    // Every ordinary entry keeps its typed signature and its normal dispatch path.
    let ordinary = [
        (
            "read_ordinary",
            "read_ordinary(&self, count: i32)",
            "frame.invoke_instance(self.raw())?;",
        ),
        ("read_static", "read_static()", "frame.invoke_static()?;"),
        ("on_ordinary_event", "on_ordinary_event(&self)", "frame.invoke_event(self.raw())?;"),
        (
            "send_ordinary_rpc",
            "send_ordinary_rpc(&self, value: i32)",
            "frame.invoke_rpc(self.raw())?;",
        ),
    ];
    for (stem, signature, invoke) in ordinary {
        let try_signature = format!("try_{signature}");
        let header = format!("    pub fn {try_signature} -> rureal_core::ScriptResult<");
        let (body, _) = source
            .split_once(&header)
            .and_then(|(_, rest)| rest.split_once("\n    }\n"))
            .unwrap_or_else(|| panic!("missing generated try wrapper for {stem}"));
        assert!(
            body.contains("TypedCallFrame::begin(&layout, plan)?;"),
            "missing typed frame for {stem}: {body}"
        );
        assert!(body.contains(invoke), "wrong dispatch for {stem}: {body}");
        assert_eq!(body.matches(invoke).count(), 1, "multiple dispatches for {stem}");
        let wrapper_header = format!("    pub fn {signature} -> Option<");
        let (_, wrapper_rest) = source
            .split_once(&wrapper_header)
            .unwrap_or_else(|| panic!("missing compat wrapper for {stem}"));
        let (wrapper_body, _) = wrapper_rest.split_once("\n    }\n").expect("wrapper body");
        assert!(wrapper_body.contains(&format!("try_{stem}(")), "compat wrapper for {stem}");
    }

    // Ordinary default-value handling is not disturbed by neighboring rejections.
    assert!(source.contains("pub fn read_ordinary_with_defaults(&self) -> Option<i32>"));
    assert!(source.contains(
        "pub fn try_read_ordinary_with_defaults(&self) -> rureal_core::ScriptResult<i32>"
    ));
    assert!(source.contains("self.try_read_ordinary(2_i32)"));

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
    assert_eq!(
        source.matches("rureal_core::handle::FunctionHandle::resolve(").count(),
        ordinary.len()
    );
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), 0);
    assert_eq!(report.classes, 1);
    assert_eq!(report.structs, 0);
    assert_eq!(report.enums, 0);
    assert_eq!(report.functions, ordinary.len());
}
