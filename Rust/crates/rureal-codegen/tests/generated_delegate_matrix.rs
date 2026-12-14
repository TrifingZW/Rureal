//! Generated-source assertions for the delegate container, reference, binding, and
//! output-staging matrix.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_module;
use serde_json::{Value, json};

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

fn generate_module(classes: &Value) -> String {
    let schema = rureal_codegen::SCHEMA_VERSION;
    let ir = rureal_codegen::IR_VERSION;
    let input = schema_directory(&[(
        "DelegateMatrix.rureal.json",
        &format!(
            "{{\"schemaVersion\": {schema}, \"irVersion\": {ir}, \"classes\": {classes}, \"structs\": [], \"enums\": []}}"
        ),
    )]);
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

fn delegate(name: &str, kind: &str, signature: Value) -> Value {
    json!({
        "name": name,
        "type": {"kind": "delegate", "delegateKind": kind},
        "delegateSignature": signature
    })
}

fn param(name: &str, direction: &str, ty: &Value) -> Value {
    json!({"name": name, "direction": direction, "type": ty})
}

#[test]
fn single_cast_reference_directions_generate_slots() {
    let target = "/Script/RurealFixture.RefTarget";
    let interface = "/Script/RurealFixture.RefInterface";
    let object = json!({"kind": "object", "path": target});
    let class = json!({"kind": "class", "path": target});
    let interface_ty = json!({"kind": "interface", "path": interface});

    let mut params = Vec::new();
    for (prefix, ty) in [("Object", &object), ("Class", &class), ("Interface", &interface_ty)] {
        for (suffix, direction) in
            [("In", "in"), ("ConstRef", "const_ref"), ("InOut", "inout"), ("Out", "out")]
        {
            params.push(json!({
                "name": format!("{prefix}{suffix}"),
                "direction": direction,
                "type": ty
            }));
        }
    }

    let classes = json!([
        {
            "name": "URefTarget",
            "path": target,
            "interfaces": [], "properties": [], "functions": []
        },
        {
            "name": "URefInterface",
            "path": interface,
            "isInterface": true,
            "interfaces": [], "properties": [], "functions": []
        },
        {
            "name": "UReferenceMatrixFixture",
            "path": "/Script/RurealFixture.ReferenceMatrixFixture",
            "interfaces": [], "functions": [],
            "properties": [delegate("OnReferences", "single", json!({"params": params}))]
        }
    ]);
    let mut source = generate_module(&classes);
    source.push_str(concat!(
        "\nconst _: fn(&UReferenceMatrixFixture, ",
        "URefTarget, URefTarget, &mut URefTarget, &mut URefTarget, ",
        "rureal_core::SubclassOf<URefTarget>, rureal_core::SubclassOf<URefTarget>, ",
        "&mut rureal_core::SubclassOf<URefTarget>, &mut rureal_core::SubclassOf<URefTarget>, ",
        "URefInterface, URefInterface, &mut URefInterface, &mut URefInterface",
        ") -> Option<()> = UReferenceMatrixFixture::execute_on_references;\n"
    ));

    let body = generated_body(&source, "pub fn execute_on_references(");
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
        "out_reference(",
    ] {
        assert!(body.contains(fragment), "missing reference fragment {fragment}");
    }
    for slot in [
        "rureal_core::script::delegate::SlotType::Object( \"/Script/RurealFixture.RefTarget\"",
        "rureal_core::script::delegate::SlotType::Class( \"/Script/RurealFixture.RefTarget\"",
        "rureal_core::script::delegate::SlotType::Interface( \"/Script/RurealFixture.RefInterface\"",
    ] {
        assert!(body.contains(slot), "missing reference slot {slot}");
    }
    compile_module(&source).expect("reference delegate matrix compiles");
}

#[test]
fn multicast_and_sparse_admitted_container_inputs_generate() {
    let array = json!({"kind": "array", "inner": {"kind": "string"}});
    let map = json!({"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}});
    let set = json!({"kind": "set", "inner": {"kind": "int32"}});

    let classes = json!([{
        "name": "UInputMatrixFixture",
        "path": "/Script/RurealFixture.InputMatrixFixture",
        "interfaces": [], "functions": [],
        "properties": [
            delegate("OnListened", "multicast", json!({"params": [
                param("Values", "in", &array),
                param("Lookup", "const_ref", &map),
                param("Tags", "in", &set)
            ]})),
            delegate("OnSparse", "sparse", json!({"params": [
                param("Values", "const_ref", &array),
                param("Lookup", "in", &map),
                param("Tags", "const_ref", &set)
            ]}))
        ]
    }]);
    let mut source = generate_module(&classes);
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
            "pub fn broadcast_on_listened(",
            [
                "values: rureal_core::RsArray<String>",
                "lookup: &rureal_core::RsMap<i32, String>",
                "tags: rureal_core::RsSet<i32>",
            ],
        ),
        (
            "pub fn broadcast_on_sparse(",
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
    let array = json!({"kind": "array", "inner": {"kind": "string"}});
    let map = json!({"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}});
    let set = json!({"kind": "set", "inner": {"kind": "int32"}});

    let container_delegate = |name: &str, ty: &Value| {
        json!({
            "name": name,
            "type": {"kind": "delegate", "delegateKind": "single"},
            "delegateSignature": {
                "params": [
                    param("Borrowed", "const_ref", ty),
                    param("Updated", "inout", ty),
                    param("Output", "out", ty)
                ],
                "return": ty
            }
        })
    };

    let classes = json!([{
        "name": "USingleContainerFixture",
        "path": "/Script/RurealFixture.SingleContainerFixture",
        "interfaces": [], "functions": [],
        "properties": [
            container_delegate("OnArray", &array),
            container_delegate("OnMap", &map),
            container_delegate("OnSet", &set)
        ]
    }]);
    let mut source = generate_module(&classes);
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
        let body = generated_body(&source, &format!("pub fn {method}("));
        for fragment in [
            format!("borrowed: &{ty}"),
            format!("updated: &mut {ty}"),
            format!("output: &mut {ty}"),
            format!("-> Option<{ty}>"),
            "read_out_container( 1 as i32,".to_string(),
            "read_out_container( 2 as i32,".to_string(),
            "return_container(".to_string(),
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
    let array = json!({"kind": "array", "inner": {"kind": "int32"}});
    let map = json!({"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}});
    let set = json!({"kind": "set", "inner": {"kind": "int32"}});

    let classes = json!([{
        "name": "UEmptyPrecheckFixture",
        "path": "/Script/RurealFixture.EmptyPrecheckFixture",
        "interfaces": [], "functions": [],
        "properties": [
            delegate("OnEmptyArray", "multicast", json!({"params": [
                param("Values", "const_ref", &array)
            ]})),
            delegate("OnEmptyMap", "multicast", json!({"params": [
                param("Lookup", "in", &map)
            ]})),
            delegate("OnEmptySet", "multicast", json!({"params": [
                param("Tags", "const_ref", &set)
            ]}))
        ]
    }]);
    let source = generate_module(&classes);
    let cases: [(&str, &[&str]); 3] = [
        ("pub fn broadcast_on_empty_array(", &["SCRIPT_TYPE_ARRAY", "SCRIPT_TYPE_INT32"]),
        (
            "pub fn broadcast_on_empty_map(",
            &["SCRIPT_TYPE_MAP", "SCRIPT_TYPE_INT32", "SCRIPT_TYPE_STRING"],
        ),
        ("pub fn broadcast_on_empty_set(", &["SCRIPT_TYPE_SET", "SCRIPT_TYPE_INT32"]),
    ];
    for (header, kinds) in cases {
        let body = generated_body(&source, header);
        assert!(body.contains("CheckedSignature::new("), "missing signature precheck");
        assert!(body.contains("execute_checked("), "missing checked dispatch");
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
    let object = json!({"kind": "object", "path": target});
    let array = json!({"kind": "array", "inner": {"kind": "string"}});
    let map = json!({"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}});
    let set = json!({"kind": "set", "inner": {"kind": "int32"}});
    let single = |name: &str, signature: Value| delegate(name, "single", signature);

    let classes = json!([
        {
            "name": "URefTarget",
            "path": target,
            "interfaces": [], "properties": [], "functions": []
        },
        {
            "name": "URejectionFixture",
            "path": "/Script/RurealFixture.RejectionFixture",
            "interfaces": [], "functions": [],
            "properties": [
                single("OnValid", json!({
                    "params": [param("Input", "in", &map)],
                    "return": &map
                })),
                single("OnFloatKey", json!({"params": [
                    param("Input", "in", &json!({
                        "kind": "map", "key": {"kind": "float"}, "value": {"kind": "string"}
                    }))
                ]})),
                single("OnNestedArray", json!({"params": [
                    param("Input", "in", &json!({
                        "kind": "array", "inner": {"kind": "array", "inner": {"kind": "int32"}}
                    }))
                ]})),
                single("OnOptionalInput", json!({"params": [
                    param("Input", "in", &json!({"kind": "optional", "inner": {"kind": "int32"}}))
                ]})),
                single("OnOptionalReturn", json!({
                    "params": [param("Input", "in", &array)],
                    "return": {"kind": "optional", "inner": {"kind": "array", "inner": {"kind": "int32"}}}
                })),
                single("OnUint32Element", json!({"params": [
                    param("Input", "in", &json!({
                        "kind": "array", "inner": {"kind": "uint32"}
                    }))
                ]})),
                single("OnReferenceReturn", json!({
                    "params": [param("Input", "in", &object)],
                    "return": &object
                })),
                single("OnReferenceArray", json!({"params": [
                    param("Input", "in", &json!({"kind": "array", "inner": &object}))
                ]})),
                delegate("OnMulticastOut", "multicast", json!({"params": [
                    param("Output", "out", &array)
                ]})),
                delegate("OnSparseInOut", "sparse", json!({"params": [
                    param("Updated", "inout", &map)
                ]})),
                delegate("OnMulticastReturn", "multicast", json!({
                    "params": [],
                    "return": &set
                }))
            ]
        }
    ]);
    let source = generate_module(&classes);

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
    let int32 = json!({"kind": "int32"});
    let classes = json!([{
        "name": "UBindingMatrixFixture",
        "path": "/Script/RurealFixture.BindingMatrixFixture",
        "interfaces": [], "functions": [],
        "properties": [
            delegate("OnSingle", "single", json!({"params": [param("Value", "in", &int32)]})),
            delegate("OnMulti", "multicast", json!({"params": [param("Value", "in", &int32)]})),
            delegate("OnSparse", "sparse", json!({"params": [param("Value", "in", &int32)]}))
        ]
    }]);
    let source = generate_module(&classes);

    for (property, base) in
        [("OnSingle", "on_single"), ("OnMulti", "on_multi"), ("OnSparse", "on_sparse")]
    {
        let bind = generated_body(&source, &format!("pub fn bind_{base}("));
        assert!(
            bind.contains(&format!(
                "delegate::add(self.raw().id(), \"{property}\", target.id(), function)"
            )),
            "{base}: bind must forward the exact pair"
        );

        let contains = generated_body(&source, &format!("pub fn is_{base}_bound("));
        assert!(
            contains.contains(&format!(
                "delegate::contains(self.raw().id(), \"{property}\", target.id(), function)"
            )),
            "{base}: contains must forward the exact pair"
        );
    }

    let single_unbind = generated_body(&source, "pub fn unbind_on_single(");
    assert!(
        single_unbind.starts_with("&self) -> bool"),
        "singlecast unbind is the no-argument clear entry"
    );
    assert!(
        single_unbind.contains("delegate::remove(self.raw().id(), \"OnSingle\", 0, \"\")"),
        "singlecast unbind must use the clear sentinel"
    );

    for (property, base) in [("OnMulti", "on_multi"), ("OnSparse", "on_sparse")] {
        let unbind = generated_body(&source, &format!("pub fn unbind_{base}("));
        assert!(
            unbind.contains("target: ObjectPtr, function: &str) -> bool"),
            "{base}: multicast and sparse unbind take the exact pair"
        );
        assert!(
            unbind.contains(&format!(
                "delegate::remove(self.raw().id(), \"{property}\", target.id(), function)"
            )),
            "{base}: unbind must forward the exact pair"
        );
    }

    let execute = generated_body(&source, "pub fn execute_on_single(");
    assert!(execute.contains("delegate::execute_checked("), "singlecast uses checked dispatch");
    assert!(execute.contains(".is_some()"), "singlecast reports dispatch failure");
    for base in ["on_multi", "on_sparse"] {
        let broadcast = generated_body(&source, &format!("pub fn broadcast_{base}("));
        assert!(
            broadcast.contains("delegate::execute_checked("),
            "{base}: multicast and sparse use checked dispatch"
        );
        assert!(broadcast.contains(".is_some()"), "{base}: broadcast reports failure");
    }

    compile_module(&source).expect("delegate binding matrix compiles");
}

#[test]
fn single_cast_outputs_stage_reads_before_publication() {
    let int32 = json!({"kind": "int32"});
    let classes = json!([{
        "name": "UOutputStagingFixture",
        "path": "/Script/RurealFixture.OutputStagingFixture",
        "interfaces": [], "functions": [],
        "properties": [delegate("OnStaged", "single", json!({
            "params": [
                param("Input", "in", &int32),
                param("Updated", "inout", &int32),
                param("Output", "out", &int32)
            ],
            "return": &int32
        }))]
    }]);
    let source = generate_module(&classes);

    let body = generated_body(&source, "pub fn execute_on_staged(");
    for fragment in [
        "input: i32",
        "updated: &mut i32",
        "output: &mut i32",
        "-> Option<i32>",
        "let frame = rureal_core::script::delegate::execute_checked(",
        "let delegate_out = frame.out_i32(1 as i32)?;",
        "let delegate_out_2 = frame.out_i32(2 as i32)?;",
        "let delegate_result = frame.return_i32()?;",
        "*updated = delegate_out;",
        "*output = delegate_out_2;",
        "Some(delegate_result)",
    ] {
        assert!(body.contains(fragment), "missing staging fragment {fragment}");
    }

    // Every output and the return decode into a staged local first. Publication
    // happens only after all reads succeed, so a late failure keeps caller values.
    let return_read = body.find("let delegate_result = frame.return_i32()?;").expect("return read");
    for publish in ["*updated = delegate_out;", "*output = delegate_out_2;"] {
        let position = body.find(publish).expect("output publish");
        assert!(return_read < position, "{publish} must follow every staged read");
    }
    let result_publish = body.find("Some(delegate_result)").expect("result publish");
    assert!(result_publish > body.find("*output = delegate_out_2;").expect("output publish"));

    compile_module(&source).expect("single-cast output staging fixture compiles");
}
