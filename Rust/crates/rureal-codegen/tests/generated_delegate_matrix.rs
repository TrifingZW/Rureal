//! Generated-source assertions for the delegate container, reference, binding, and
//! output-staging matrix.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_module;
use serde_json::Value;

use common::{
    array_type, class, class_type, delegate_property, interface, interface_type, map_type,
    object_type_path, optional_type, param, scalar, set_type, snapshot, string,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

fn schema_directory(shards: &[(&str, &str)]) -> PathBuf {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rureal-delegate-matrix")
        .join(format!(
            "{}-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        ));
    std::fs::create_dir_all(&directory).expect("schema directory");
    for (name, contents) in shards {
        std::fs::write(directory.join(name), contents).expect("schema shard");
    }
    directory
}

fn generate_module(types: Vec<Value>) -> String {
    let input = schema_directory(&[("DelegateMatrix.rureal.json", &snapshot(types).to_string())]);
    let output = input.join("generated.rs");
    let report = rureal_codegen::generate(&input, &output).expect("generation succeeds");
    assert!(report.changed);
    let source = std::fs::read_to_string(&output).expect("generated source");
    let _ = std::fs::remove_dir_all(&input);
    source
}

fn generated_body(source: &str, header: &str) -> String {
    let (_, rest) =
        source.split_once(header).unwrap_or_else(|| panic!("missing generated method: {header}"));
    rest.split("\n    pub fn ")
        .next()
        .expect("method body")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn single_cast_reference_directions_generate_slots() {
    let target = "/Script/RurealFixture.RefTarget";
    let interface_path = "/Script/RurealFixture.RefInterface";
    let object = object_type_path(Some(target));
    let class_ty = class_type(target);
    let interface_ty = interface_type(interface_path);

    let mut params = Vec::new();
    for (prefix, ty) in [("Object", &object), ("Class", &class_ty), ("Interface", &interface_ty)] {
        for (suffix, direction) in
            [("In", "in"), ("ConstRef", "const_ref"), ("InOut", "inout"), ("Out", "out")]
        {
            params.push(param(&format!("{prefix}{suffix}"), ty.clone(), direction));
        }
    }

    let mut source = generate_module(vec![
        class("URefTarget", target, Vec::new(), Vec::new()),
        interface("URefInterface", interface_path, Vec::new()),
        class(
            "UReferenceMatrixFixture",
            "/Script/RurealFixture.ReferenceMatrixFixture",
            vec![delegate_property("OnReferences", "Single", params, None)],
            Vec::new(),
        ),
    ]);
    source.push_str(concat!(
        "\nconst _: fn(&UReferenceMatrixFixture, ",
        "URefTarget, URefTarget, &mut URefTarget, &mut URefTarget, ",
        "rureal_core::SubclassOf<URefTarget>, rureal_core::SubclassOf<URefTarget>, ",
        "&mut rureal_core::SubclassOf<URefTarget>, &mut rureal_core::SubclassOf<URefTarget>, ",
        "URefInterface, URefInterface, &mut URefInterface, &mut URefInterface",
        ") -> Option<()> = UReferenceMatrixFixture::execute_on_references;\n"
    ));

    let body = generated_body(&source, "pub fn try_execute_on_references(");
    for fragment in [
        "object_in: URefTarget",
        "object_const_ref: URefTarget",
        "object_in_out: &mut URefTarget",
        "object_out: &mut URefTarget",
        "class_in: rureal_core::SubclassOf<URefTarget>",
        "class_const_ref: rureal_core::SubclassOf<URefTarget>",
        "class_in_out: &mut rureal_core::SubclassOf<URefTarget>",
        "class_out: &mut rureal_core::SubclassOf<URefTarget>",
        "interface_in: URefInterface",
        "interface_const_ref: URefInterface",
        "interface_in_out: &mut URefInterface",
        "interface_out: &mut URefInterface",
        "try_out_reference(",
    ] {
        assert!(body.contains(fragment), "missing reference fragment {fragment}");
    }
    for slot in [
        "rureal_core::script::delegate::SlotType::Object(\"/Script/RurealFixture.RefTarget\"",
        "rureal_core::script::delegate::SlotType::Class(\"/Script/RurealFixture.RefTarget\"",
        "rureal_core::script::delegate::SlotType::Interface(\"/Script/RurealFixture.RefInterface\"",
    ] {
        assert!(body.contains(slot), "missing reference slot {slot}");
    }
    compile_module(&source).expect("reference delegate matrix compiles");
}

#[test]
fn multicast_and_sparse_admitted_container_inputs_generate() {
    let array = array_type(string("FString"));
    let map = map_type(scalar("Int32"), string("FString"));
    let set = set_type(scalar("Int32"));

    let mut source = generate_module(vec![class(
        "UInputMatrixFixture",
        "/Script/RurealFixture.InputMatrixFixture",
        vec![
            delegate_property(
                "OnListened",
                "Multicast",
                vec![
                    param("Values", array.clone(), "in"),
                    param("Lookup", map.clone(), "const_ref"),
                    param("Tags", set.clone(), "in"),
                ],
                None,
            ),
            delegate_property(
                "OnSparse",
                "Sparse",
                vec![
                    param("Values", array.clone(), "const_ref"),
                    param("Lookup", map.clone(), "in"),
                    param("Tags", set.clone(), "const_ref"),
                ],
                None,
            ),
        ],
        Vec::new(),
    )]);
    source.push_str(concat!(
        "\ntype FixtureArray = rureal_core::RsArray<String>;\n",
        "type FixtureMap = rureal_core::RsMap<i32, String>;\n",
        "type FixtureSet = rureal_core::RsSet<i32>;\n",
        "const _: fn(&UInputMatrixFixture, FixtureArray, &FixtureMap, FixtureSet) -> bool = ",
        "UInputMatrixFixture::broadcast_on_listened;\n",
        "const _: fn(&UInputMatrixFixture, &FixtureArray, FixtureMap, &FixtureSet) -> bool = ",
        "UInputMatrixFixture::broadcast_on_sparse;\n"
    ));

    for (method, fragments) in [
        (
            "pub fn try_broadcast_on_listened(",
            [
                "values: rureal_core::RsArray<String>",
                "lookup: &rureal_core::RsMap<i32, String>",
                "tags: rureal_core::RsSet<i32>",
            ],
        ),
        (
            "pub fn try_broadcast_on_sparse(",
            [
                "values: &rureal_core::RsArray<String>",
                "lookup: rureal_core::RsMap<i32, String>",
                "tags: &rureal_core::RsSet<i32>",
            ],
        ),
    ] {
        let body = generated_body(&source, method);
        for fragment in fragments {
            assert!(body.contains(fragment), "missing input fragment {fragment}");
        }
        assert!(body.contains("CheckedSignature::new("), "missing signature precheck");
        for kind in ["SCRIPT_TYPE_ARRAY", "SCRIPT_TYPE_MAP", "SCRIPT_TYPE_SET"] {
            assert!(body.contains(kind), "missing container kind {kind}");
        }
    }
    compile_module(&source).expect("multicast and sparse input matrix compiles");
}

#[test]
fn single_cast_container_slots_stage_reads_and_returns() {
    let array = array_type(string("FString"));
    let map = map_type(scalar("Int32"), string("FString"));
    let set = set_type(scalar("Int32"));

    let container_delegate = |name: &str, ty: &Value| {
        delegate_property(
            name,
            "Single",
            vec![
                param("Borrowed", ty.clone(), "const_ref"),
                param("Updated", ty.clone(), "inout"),
                param("Output", ty.clone(), "out"),
            ],
            Some(ty.clone()),
        )
    };

    let mut source = generate_module(vec![class(
        "USingleContainerFixture",
        "/Script/RurealFixture.SingleContainerFixture",
        vec![
            container_delegate("OnArray", &array),
            container_delegate("OnMap", &map),
            container_delegate("OnSet", &set),
        ],
        Vec::new(),
    )]);
    source.push_str(concat!(
        "\ntype FixtureArray = rureal_core::RsArray<String>;\n",
        "type FixtureMap = rureal_core::RsMap<i32, String>;\n",
        "type FixtureSet = rureal_core::RsSet<i32>;\n",
        "const _: fn(&USingleContainerFixture, &FixtureArray, &mut FixtureArray, &mut FixtureArray) -> Option<FixtureArray> = USingleContainerFixture::execute_on_array;\n",
        "const _: fn(&USingleContainerFixture, &FixtureMap, &mut FixtureMap, &mut FixtureMap) -> Option<FixtureMap> = USingleContainerFixture::execute_on_map;\n",
        "const _: fn(&USingleContainerFixture, &FixtureSet, &mut FixtureSet, &mut FixtureSet) -> Option<FixtureSet> = USingleContainerFixture::execute_on_set;\n"
    ));

    let cases: [(&str, &str, &[&str], &str); 3] = [
        (
            "execute_on_array",
            "rureal_core::RsArray<String>",
            &["SCRIPT_TYPE_ARRAY", "SCRIPT_TYPE_STRING"],
            "resize_param_array(",
        ),
        (
            "execute_on_map",
            "rureal_core::RsMap<i32, String>",
            &["SCRIPT_TYPE_MAP", "SCRIPT_TYPE_INT32", "SCRIPT_TYPE_STRING"],
            "clear_param_map(",
        ),
        (
            "execute_on_set",
            "rureal_core::RsSet<i32>",
            &["SCRIPT_TYPE_SET", "SCRIPT_TYPE_INT32"],
            "clear_param_set(",
        ),
    ];
    for (method, ty, kinds, writer) in cases {
        let try_method = format!("try_{method}");
        let body = generated_body(&source, &format!("pub fn {try_method}("));
        for fragment in [
            format!("borrowed: &{ty}"),
            format!("updated: &mut {ty}"),
            format!("output: &mut {ty}"),
            format!("-> rureal_core::ScriptResult<{ty}>"),
            "try_read_out_container(1 as i32,".to_string(),
            "try_read_out_container(2 as i32,".to_string(),
            "try_read_return_container(".to_string(),
            writer.to_string(),
        ] {
            assert!(body.contains(&fragment), "missing {method} fragment {fragment}");
        }
        for kind in kinds {
            assert!(body.contains(kind), "missing {method} kind {kind}");
        }
    }
    compile_module(&source).expect("single-cast container matrix compiles");
}

#[test]
fn empty_container_inputs_emit_type_prechecks() {
    let array = array_type(scalar("Int32"));
    let map = map_type(scalar("Int32"), string("FString"));
    let set = set_type(scalar("Int32"));

    let source = generate_module(vec![class(
        "UEmptyPrecheckFixture",
        "/Script/RurealFixture.EmptyPrecheckFixture",
        vec![
            delegate_property(
                "OnEmptyArray",
                "Multicast",
                vec![param("Values", array, "const_ref")],
                None,
            ),
            delegate_property("OnEmptyMap", "Multicast", vec![param("Lookup", map, "in")], None),
            delegate_property(
                "OnEmptySet",
                "Multicast",
                vec![param("Tags", set, "const_ref")],
                None,
            ),
        ],
        Vec::new(),
    )]);
    let cases: [(&str, &[&str]); 3] = [
        ("pub fn broadcast_on_empty_array(", &["SCRIPT_TYPE_ARRAY", "SCRIPT_TYPE_INT32"]),
        (
            "pub fn broadcast_on_empty_map(",
            &["SCRIPT_TYPE_MAP", "SCRIPT_TYPE_INT32", "SCRIPT_TYPE_STRING"],
        ),
        ("pub fn broadcast_on_empty_set(", &["SCRIPT_TYPE_SET", "SCRIPT_TYPE_INT32"]),
    ];
    for (header, kinds) in cases {
        let try_header = header.replacen("pub fn broadcast_", "pub fn try_broadcast_", 1);
        let body = generated_body(&source, &try_header);
        assert!(body.contains("CheckedSignature::new("), "missing signature precheck");
        assert!(body.contains("try_broadcast_checked("), "missing checked dispatch");
        assert!(body.contains("SlotType::Container("), "missing container slot");
        for kind in kinds {
            assert!(body.contains(kind), "missing type precheck {kind}");
        }
    }
    compile_module(&source).expect("empty-container precheck fixture compiles");
}

#[test]
fn rejected_delegate_shapes_generate_no_invoke_wrappers() {
    let target = "/Script/RurealFixture.RefTarget";
    let object = object_type_path(Some(target));
    let array = array_type(string("FString"));
    let map = map_type(scalar("Int32"), string("FString"));
    let set = set_type(scalar("Int32"));
    let single = |name: &str, params: Vec<Value>, return_type: Option<Value>| {
        delegate_property(name, "Single", params, return_type)
    };

    let source = generate_module(vec![
        class("URefTarget", target, Vec::new(), Vec::new()),
        class(
            "URejectionFixture",
            "/Script/RurealFixture.RejectionFixture",
            vec![
                single("OnValid", vec![param("Input", map.clone(), "in")], Some(map.clone())),
                single(
                    "OnFloatKey",
                    vec![param("Input", map_type(scalar("Float"), string("FString")), "in")],
                    None,
                ),
                single(
                    "OnNestedArray",
                    vec![param("Input", array_type(array_type(scalar("Int32"))), "in")],
                    None,
                ),
                single(
                    "OnOptionalInput",
                    vec![param("Input", optional_type(scalar("Int32")), "in")],
                    None,
                ),
                single(
                    "OnOptionalReturn",
                    vec![param("Input", array.clone(), "in")],
                    Some(optional_type(array_type(scalar("Int32")))),
                ),
                single(
                    "OnUint32Element",
                    vec![param("Input", array_type(scalar("UInt32")), "in")],
                    None,
                ),
                single(
                    "OnReferenceReturn",
                    vec![param("Input", object.clone(), "in")],
                    Some(object.clone()),
                ),
                single("OnReferenceArray", vec![param("Input", array_type(object), "in")], None),
                delegate_property(
                    "OnMulticastOut",
                    "Multicast",
                    vec![param("Output", array, "out")],
                    None,
                ),
                delegate_property(
                    "OnSparseInOut",
                    "Sparse",
                    vec![param("Updated", map, "inout")],
                    None,
                ),
                delegate_property("OnMulticastReturn", "Multicast", Vec::new(), Some(set)),
            ],
            Vec::new(),
        ),
    ]);

    assert!(source.contains("pub fn execute_on_valid("), "missing valid baseline wrapper");
    for name in [
        "on_float_key",
        "on_nested_array",
        "on_optional_input",
        "on_optional_return",
        "on_uint32_element",
        "on_reference_return",
        "on_reference_array",
    ] {
        assert!(source.contains(&format!("pub fn bind_{name}(")), "missing bind_{name}");
        assert!(!source.contains(&format!("pub fn execute_{name}(")), "unexpected execute_{name}");
    }
    for name in ["on_multicast_out", "on_sparse_in_out", "on_multicast_return"] {
        assert!(source.contains(&format!("pub fn bind_{name}(")), "missing bind_{name}");
        assert!(
            !source.contains(&format!("pub fn broadcast_{name}(")),
            "unexpected broadcast_{name}"
        );
    }
    compile_module(&source).expect("rejection fixture compiles");
}

#[test]
fn delegate_binding_operations_follow_host_contract() {
    let int32 = scalar("Int32");
    let source = generate_module(vec![class(
        "UBindingMatrixFixture",
        "/Script/RurealFixture.BindingMatrixFixture",
        vec![
            delegate_property(
                "OnSingle",
                "Single",
                vec![param("Value", int32.clone(), "in")],
                None,
            ),
            delegate_property(
                "OnMulti",
                "Multicast",
                vec![param("Value", int32.clone(), "in")],
                None,
            ),
            delegate_property(
                "OnSparse",
                "Sparse",
                vec![param("Value", int32.clone(), "in")],
                None,
            ),
        ],
        Vec::new(),
    )]);

    for (property, base) in
        [("OnSingle", "on_single"), ("OnMulti", "on_multi"), ("OnSparse", "on_sparse")]
    {
        let bind = generated_body(&source, &format!("pub fn try_bind_{base}("));
        assert!(
            bind.contains("handle.try_add(self.raw().id(), target, function)"),
            "{base}: bind must forward the handle pair"
        );
        let bind_wrapper = generated_body(&source, &format!("pub fn bind_{base}("));
        assert!(bind_wrapper.contains(&format!("self.try_bind_{base}(target, function)")));

        let contains = generated_body(&source, &format!("pub fn try_is_{base}_bound("));
        assert!(
            contains.contains("handle.try_contains(self.raw().id(), target, function)"),
            "{base}: contains must forward the handle pair"
        );
    }

    let single_unbind = generated_body(&source, "pub fn unbind_on_single(");
    assert!(
        single_unbind.starts_with("&self) -> bool"),
        "singlecast unbind is the no-argument clear entry"
    );
    let single_try_unbind = generated_body(&source, "pub fn try_unbind_on_single(");
    assert!(single_try_unbind.contains("handle.try_clear(self.raw().id())"));

    for (property, base) in [("OnMulti", "on_multi"), ("OnSparse", "on_sparse")] {
        let unbind = generated_body(&source, &format!("pub fn unbind_{base}("));
        assert!(
            unbind.contains("target: ObjectPtr, function: &str) -> bool"),
            "{base}: multicast and sparse unbind take the exact pair"
        );
        let try_unbind = generated_body(&source, &format!("pub fn try_unbind_{base}("));
        assert!(
            try_unbind.contains("handle.try_remove(self.raw().id(), target, function)"),
            "{base}: unbind must forward the handle pair"
        );
    }

    let execute = generated_body(&source, "pub fn try_execute_on_single(");
    assert!(execute.contains("handle.try_execute_checked("), "singlecast uses checked dispatch");
    for base in ["on_multi", "on_sparse"] {
        let broadcast = generated_body(&source, &format!("pub fn try_broadcast_{base}("));
        assert!(
            broadcast.contains("handle.try_broadcast_checked("),
            "{base}: multicast and sparse use checked dispatch"
        );
    }

    compile_module(&source).expect("delegate binding matrix compiles");
}

#[test]
fn single_cast_outputs_stage_reads_before_publication() {
    let int32 = scalar("Int32");
    let source = generate_module(vec![class(
        "UOutputStagingFixture",
        "/Script/RurealFixture.OutputStagingFixture",
        vec![delegate_property(
            "OnStaged",
            "Single",
            vec![
                param("Input", int32.clone(), "in"),
                param("Updated", int32.clone(), "inout"),
                param("Output", int32.clone(), "out"),
            ],
            Some(int32),
        )],
        Vec::new(),
    )]);

    let body = generated_body(&source, "pub fn try_execute_on_staged(");
    for fragment in [
        "input: i32",
        "updated: &mut i32",
        "output: &mut i32",
        "-> rureal_core::ScriptResult<i32>",
        "let frame = handle.try_execute_checked(",
        "let delegate_out = frame.try_out_i32(1 as i32)?;",
        "let delegate_out_2 = frame.try_out_i32(2 as i32)?;",
        "let delegate_result = frame.try_return_i32()?;",
        "*updated = delegate_out;",
        "*output = delegate_out_2;",
        "Ok(delegate_result)",
    ] {
        assert!(body.contains(fragment), "missing staging fragment {fragment}");
    }

    // Every output and the return decode into a staged local first. Publication
    // happens only after all reads succeed, so a late failure keeps caller values.
    let return_read =
        body.find("let delegate_result = frame.try_return_i32()?").expect("return read");
    for publish in ["*updated = delegate_out;", "*output = delegate_out_2;"] {
        let position = body.find(publish).expect("output publish");
        assert!(return_read < position, "{publish} must follow every staged read");
    }
    let result_publish = body.find("Ok(delegate_result)").expect("result publish");
    assert!(result_publish > body.find("*output = delegate_out_2;").expect("output publish"));

    compile_module(&source).expect("single-cast output staging fixture compiles");
}
