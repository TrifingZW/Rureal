//! Checks the M3-06 routing and exclusion contracts in production generator output.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use common::{
    FUNC_EVENT, FUNC_NATIVE, FUNC_NET, FUNC_NET_SERVER, FUNC_STATIC, capabilities, class,
    function_with, snapshot,
};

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
    let regular = capabilities(true, false, false, "Regular");
    let shard = snapshot(vec![class(
        "URoutingFixture",
        "/Script/RurealFixture.RoutingFixture",
        Vec::new(),
        vec![
            function_with("ReadNative", FUNC_NATIVE, regular.clone(), vec![], None, json!({})),
            function_with("ReadStatic", static_flags, regular.clone(), vec![], None, json!({})),
            function_with(
                "OnNativeEvent",
                event_flags,
                capabilities(true, true, false, "Regular"),
                vec![],
                None,
                json!({}),
            ),
            function_with(
                "SendServer",
                rpc_flags,
                capabilities(true, true, true, "Regular"),
                vec![],
                None,
                json!({}),
            ),
            function_with(
                "KindThunk",
                event_flags,
                capabilities(false, false, false, "CustomThunk"),
                vec![],
                None,
                json!({}),
            ),
            function_with(
                "MetadataThunk",
                rpc_flags,
                capabilities(true, true, true, "Regular"),
                vec![],
                None,
                json!({"cUsToMtHuNk": ""}),
            ),
            function_with(
                "StaticThunk",
                static_flags,
                capabilities(false, false, false, "CustomThunk"),
                vec![],
                None,
                json!({}),
            ),
        ],
    )]);
    fs::write(directory.0.join("Routing.rureal.json"), shard.to_string())
        .expect("write routing shard");
    common::write_manifest(&directory.0);
    let output = directory.0.join("generated");
    let (generated, report) = common::generate_split_tree_with_report(&directory.0, &output)
        .expect("generate routing bindings");
    let source = &generated.source;

    let routes = [
        (
            "read_native",
            "read_native(&self)",
            "self.try_read_native()",
            "frame.invoke_instance(self.raw())?;",
        ),
        ("read_static", "read_static()", "Self::try_read_static()", "frame.invoke_static()?;"),
        (
            "on_native_event",
            "on_native_event(&self)",
            "self.try_on_native_event()",
            "frame.invoke_event(self.raw())?;",
        ),
        (
            "send_server",
            "send_server(&self)",
            "self.try_send_server()",
            "frame.invoke_rpc(self.raw())?;",
        ),
    ];
    for (stem, signature, wrapper_call, invoke) in routes {
        let header = format!("    pub fn try_{signature} -> rureal_core::ScriptResult<()> {{\n");
        let (body, _) = source
            .split_once(&header)
            .and_then(|(_, rest)| rest.split_once("\n    }\n"))
            .unwrap_or_else(|| panic!("missing generated wrapper for {stem}"));
        assert!(
            body.contains("TypedCallFrame::begin(&layout, plan)?;"),
            "missing typed frame for {stem}: {body}"
        );
        assert!(body.contains(invoke), "wrong dispatch or failure handling for {stem}: {body}");
        assert_eq!(source.matches(invoke).count(), 1, "multiple dispatches for {stem}");
        let wrapper_header = format!("    pub fn {signature} -> Option<()> {{\n");
        let (_, wrapper_rest) = source
            .split_once(&wrapper_header)
            .unwrap_or_else(|| panic!("missing generated Option wrapper for {stem}"));
        let (wrapper_body, _) = wrapper_rest.split_once("\n    }\n").expect("wrapper body");
        assert!(wrapper_body.contains(wrapper_call), "wrapper for {stem}: {wrapper_body}");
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
