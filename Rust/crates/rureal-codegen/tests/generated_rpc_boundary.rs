//! Checks the M3-06 RPC routing and exclusion contracts in production generator output.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::generate_split_files;
use serde_json::json;

use common::{
    FUNC_EVENT, FUNC_HAS_OUT_PARMS, FUNC_NATIVE, FUNC_NET, FUNC_NET_CLIENT, FUNC_NET_MULTICAST,
    FUNC_NET_RELIABLE, FUNC_NET_REQUEST, FUNC_NET_RESPONSE, FUNC_NET_SERVER, FUNC_NET_VALIDATE,
    capabilities, class, function_with, ordinary_function, param, param_with_default, scalar,
    snapshot, string,
};

struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
        let directory = std::env::temp_dir()
            .join(format!("rureal-rpc-boundary-{label}-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).expect("create isolated RPC boundary fixture directory");
        Self(directory)
    }
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rpc_capabilities(event: bool) -> serde_json::Value {
    capabilities(true, event, true, "Regular")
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

    let shard = snapshot(vec![class(
        "URpcBoundary",
        "/Script/RurealFixture.RpcBoundary",
        Vec::new(),
        vec![
            // Native RPC inputs are the only shape a remote send can carry.
            function_with(
                "SendInputs",
                native_server,
                rpc_capabilities(false),
                vec![param("Value", scalar("Int32"), "in")],
                None,
                json!({}),
            ),
            function_with(
                "SendConstRef",
                native_client,
                rpc_capabilities(false),
                vec![param("Label", string("FString"), "const_ref")],
                None,
                json!({}),
            ),
            function_with(
                "SendMulticast",
                native_multicast | FUNC_EVENT,
                rpc_capabilities(true),
                vec![
                    param("Count", scalar("Int32"), "in"),
                    param_with_default(
                        "Label",
                        string("FString"),
                        "const_ref",
                        json!({"kind": "String", "value": "ready"}),
                    ),
                ],
                None,
                json!({"CPP_Default_Count": "3"}),
            ),
            // A local instance entry stays ordinary next to the RPCs.
            ordinary_function(
                "ReadLocal",
                vec![param("Value", scalar("Int32"), "in")],
                Some(scalar("Int32")),
            ),
            // `WithValidation` sets FUNC_NetValidate on the sender itself, so an
            // otherwise valid native RPC keeps its dispatch entry.
            function_with(
                "SendValidated",
                native_server | FUNC_NET_RELIABLE | FUNC_NET_VALIDATE,
                rpc_capabilities(false),
                vec![param("Value", scalar("Int32"), "in")],
                None,
                json!({}),
            ),
            function_with(
                "StaleOutFlag",
                native_server | FUNC_HAS_OUT_PARMS,
                rpc_capabilities(false),
                Vec::new(),
                None,
                json!({}),
            ),
            // A separately reflected `_Validate` callback is invoked by the network
            // layer; its otherwise valid sender signature must not become a second
            // dispatch entry for the same callspace.
            function_with(
                "RejectsValidate_Validate",
                native_server | FUNC_NET_VALIDATE,
                rpc_capabilities(false),
                vec![param("Value", scalar("Int32"), "in")],
                None,
                json!({}),
            ),
            // Non-native RPCs: no native callspace entry exists, so even an
            // input-only signature must be rejected rather than invoked.
            function_with(
                "NoNativeInputs",
                FUNC_NET | FUNC_NET_SERVER,
                rpc_capabilities(false),
                vec![param("Value", scalar("Int32"), "in")],
                None,
                json!({}),
            ),
            // The event bit on a non-native RPC must not fall through to
            // event dispatch either.
            function_with(
                "NoNativeEventRpc",
                FUNC_NET | FUNC_NET_SERVER | FUNC_EVENT,
                rpc_capabilities(true),
                vec![param("Value", scalar("Int32"), "in")],
                None,
                json!({}),
            ),
            // UHT marks service requests as Net|NetReliable|NetRequest custom thunks
            // without a Server/Client/Multicast target.
            function_with(
                "ServiceRequest",
                FUNC_NATIVE | FUNC_NET | FUNC_NET_RELIABLE | FUNC_NET_REQUEST,
                rpc_capabilities(false),
                Vec::new(),
                None,
                json!({"CustomThunk": ""}),
            ),
            function_with(
                "ServiceResponse",
                FUNC_NATIVE | FUNC_NET | FUNC_NET_RELIABLE | FUNC_NET_RESPONSE,
                rpc_capabilities(false),
                Vec::new(),
                None,
                json!({}),
            ),
            function_with(
                "MissingTarget",
                FUNC_NET | FUNC_NATIVE,
                rpc_capabilities(false),
                Vec::new(),
                None,
                json!({}),
            ),
            function_with(
                "MissingNet",
                FUNC_NATIVE | FUNC_NET_SERVER,
                rpc_capabilities(false),
                Vec::new(),
                None,
                json!({}),
            ),
            // The explicit capabilities alone must not select a local entry either,
            // with or without the native flag.
            function_with(
                "KindOnlyNoNative",
                0,
                rpc_capabilities(false),
                vec![param("Value", scalar("Int32"), "in")],
                None,
                json!({}),
            ),
            function_with(
                "KindOnlyNative",
                FUNC_NATIVE,
                rpc_capabilities(false),
                Vec::new(),
                None,
                json!({}),
            ),
        ],
    )]);
    fs::write(directory.0.join("RpcBoundary.rureal.json"), shard.to_string())
        .expect("write RPC boundary shard");
    common::write_manifest(&directory.0);
    let output = directory.0.join("generated");
    let (generated, report) = common::generate_split_tree_with_report(&directory.0, &output)
        .expect("generate RPC boundary bindings");
    let source = &generated.source;

    // Every accepted entry keeps its typed signature and the RPC dispatch path.
    // `SendValidated` is the control for `RejectsValidate_Validate`: the same
    // native server signature without a `_Validate` name keeps its sender.
    let accepted = [
        ("try_send_inputs(&self, value: i32)", "frame.invoke_rpc(self.raw())?;"),
        ("try_send_const_ref(&self, label: &str)", "frame.invoke_rpc(self.raw())?;"),
        ("try_send_multicast(&self, count: i32, label: &str)", "frame.invoke_rpc(self.raw())?;"),
        ("try_send_validated(&self, value: i32)", "frame.invoke_rpc(self.raw())?;"),
        ("try_read_local(&self, value: i32)", "frame.invoke_instance(self.raw())?;"),
    ];
    let accepted_count = accepted.len();
    for (signature, invoke) in accepted {
        let header = format!("    pub fn {signature} -> rureal_core::ScriptResult<");
        let (body, _) = source
            .split_once(&header)
            .and_then(|(_, rest)| rest.split_once("\n    }\n"))
            .unwrap_or_else(|| panic!("missing generated wrapper for {signature}"));
        assert!(
            body.contains("TypedCallFrame::begin(&layout, plan)?;"),
            "missing typed frame for {signature}: {body}"
        );
        assert!(
            body.contains(invoke),
            "wrong dispatch or failure handling for {signature}: {body}"
        );
        assert_eq!(body.matches(invoke).count(), 1, "multiple dispatches for {signature}");
        if invoke.contains("invoke_rpc") {
            assert!(body.starts_with("()> {"));
            let frame =
                body.find("TypedCallFrame::begin(&layout, plan)?;").expect("allocate frame");
            assert!(frame < body.find(invoke).expect("rpc dispatch"));
            assert!(
                !body.contains("frame.read_") && !body.contains("frame.ensure_return_readable(")
            );
        }
    }

    // The layout is rendered through the shared formatter, so compare normalized
    // whitespace instead of assuming a single physical line.
    let compact = source.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(compact.contains(r#"handle.layout_with_directions(&["Count", "Label"], &[0, 3])"#));
    assert!(source.contains(concat!(
        "pub fn try_send_multicast_with_defaults(&self) -> rureal_core::ScriptResult<()> {\n",
        "        self.try_send_multicast(3_i32, \"ready\")\n    }"
    )));
    assert!(source.contains(concat!(
        "pub fn send_multicast_with_defaults(&self) -> Option<()> {\n",
        "        match self.try_send_multicast_with_defaults() {"
    )));

    // Only the accepted RPCs use the RPC entry, and no rejected member was
    // downgraded to an ordinary instance or event frame.
    assert_eq!(source.matches("frame.invoke_rpc(self.raw())?;").count(), 4);
    assert_eq!(source.matches("frame.invoke_instance(self.raw())?;").count(), 1);
    assert_eq!(source.matches("frame.invoke_event(self.raw())?;").count(), 0);
    assert!(!source.contains("frame.invoke_static()?;"));

    // Rejected members leave no wrapper, layout lookup or reflected-name string.
    const REJECTED: &[(&str, &str)] = &[
        ("StaleOutFlag", "stale_out_flag"),
        ("RejectsValidate_Validate", "rejects_validate_validate"),
        ("NoNativeInputs", "no_native_inputs"),
        ("NoNativeEventRpc", "no_native_event_rpc"),
        ("ServiceRequest", "service_request"),
        ("ServiceResponse", "service_response"),
        ("MissingTarget", "missing_target"),
        ("MissingNet", "missing_net"),
        ("KindOnlyNative", "kind_only_native"),
        ("KindOnlyNoNative", "kind_only_no_native"),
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
    assert!(exclusion("StaleOutFlag").contains("FUNC_HasOutParms"));
    let validate = exclusion("RejectsValidate_Validate");
    assert!(validate.contains("rpc-validate"), "{validate}");
    assert!(validate.contains("'RejectsValidate_Validate'"), "{validate}");
    assert!(!validate.contains("rpc-flags"), "{validate}");
    assert!(exclusion("NoNativeInputs").contains("rpc-non-native"));
    assert!(!exclusion("NoNativeInputs").contains("rpc-sync-"));
    assert!(exclusion("NoNativeEventRpc").contains("rpc-non-native"));
    for name in ["ServiceRequest", "ServiceResponse"] {
        assert!(exclusion(name).contains("rpc-service"));
    }
    for name in ["KindOnlyNative", "MissingNet", "MissingTarget", "KindOnlyNoNative"] {
        assert!(exclusion(name).contains("rpc-flags"));
    }

    // Only the accepted entries acquire layouts; direction checking stays in one shared helper.
    assert_eq!(
        source.matches("rureal_core::handle::FunctionHandle::resolve(").count(),
        accepted_count
    );
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), 0);
    assert_eq!(report.classes, 1);
    assert_eq!(report.structs, 0);
    assert_eq!(report.enums, 0);
    assert_eq!(report.functions, accepted_count);
    assert!(report.typed_thunk_adapters.is_empty());
}

#[test]
fn invalid_rpc_signatures_are_rejected_by_ir_validation() {
    let directory = ScratchDirectory::new("invalid");
    let native_server = FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER;
    let native_client = FUNC_NATIVE | FUNC_NET | FUNC_NET_CLIENT;
    let shard = snapshot(vec![class(
        "UInvalidRpcBoundary",
        "/Script/RurealFixture.InvalidRpcBoundary",
        Vec::new(),
        vec![
            function_with(
                "RejectsReturn",
                native_server,
                rpc_capabilities(false),
                Vec::new(),
                Some(scalar("Int32")),
                json!({}),
            ),
            function_with(
                "RejectsOut",
                native_server,
                rpc_capabilities(false),
                vec![param("Out", scalar("Int32"), "out")],
                None,
                json!({}),
            ),
            function_with(
                "RejectsInOut",
                native_client,
                rpc_capabilities(false),
                vec![param("Both", scalar("Int32"), "inout")],
                None,
                json!({}),
            ),
            function_with(
                "RejectsRefOnly",
                native_client | FUNC_EVENT,
                rpc_capabilities(true),
                vec![param("Counter", scalar("Int32"), "inout")],
                None,
                json!({}),
            ),
            function_with(
                "KindOnlyReturn",
                FUNC_NATIVE,
                rpc_capabilities(false),
                Vec::new(),
                Some(scalar("Int32")),
                json!({}),
            ),
        ],
    )]);
    fs::write(directory.0.join("InvalidRpc.rureal.json"), shard.to_string())
        .expect("write invalid RPC shard");
    common::write_manifest(&directory.0);
    let output = directory.0.join("generated");
    let error = generate_split_files(&directory.0, &output, &[])
        .expect_err("invalid RPC signatures must fail");
    assert!(error.contains("InvalidRpc.rureal.json"), "{error}");
    assert!(error.contains("/Script/RurealFixture.InvalidRpcBoundary"), "{error}");
    assert!(error.contains("rpc_return_conflict"), "{error}");
    assert!(error.contains("rpc_parameter_direction_conflict"), "{error}");
    for member in
        ["RejectsReturn", "RejectsOut", "RejectsInOut", "RejectsRefOnly", "KindOnlyReturn"]
    {
        assert!(error.contains(member), "missing member {member}: {error}");
    }
    assert!(!output.exists());
}
