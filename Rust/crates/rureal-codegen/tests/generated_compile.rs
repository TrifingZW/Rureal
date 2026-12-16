//! Compiles representative generated bindings without an Unreal Editor session.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_module;

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

/// Create a unique reflection directory populated with schema shards.
fn schema_directory(shards: &[(&str, &str)]) -> PathBuf {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rureal-codegen-schema")
        .join(format!("{}-{}", std::process::id(), NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&directory).expect("schema directory");
    for (name, contents) in shards {
        std::fs::write(directory.join(name), contents).expect("schema shard");
    }
    directory
}

/// Generate a current module with no enums and return its source.
fn generate_basic(classes: &str, structs: &str) -> String {
    generate_extended(classes, structs, "[]")
}

/// Generate a current module from a class/struct/enum shard.
fn generate_extended(classes: &str, structs: &str, enums: &str) -> String {
    let schema = rureal_codegen::SCHEMA_VERSION;
    let ir = rureal_codegen::IR_VERSION;
    let input = schema_directory(&[(
        "Fixture.rureal.json",
        &format!(
            "{{\"schemaVersion\": {schema}, \"irVersion\": {ir}, \"classes\": {classes}, \"structs\": {structs}, \"enums\": {enums}}}"
        ),
    )]);
    let output = input.join("generated.rs");
    let report = rureal_codegen::generate(&input, &output).expect("generation succeeds");
    assert!(report.changed);
    let source = std::fs::read_to_string(&output).expect("generated source");
    let _ = std::fs::remove_dir_all(&input);
    source
}

#[test]
fn mirror_write_capabilities_generated_module_compiles() {
    let source = generate_basic(
        r#"[{
            "name": "UWriteFixture", "path": "/Script/Fixture.WriteFixture",
            "interfaces": [], "functions": [],
            "properties": [
                {"name": "Partial", "type": {"kind": "struct", "path": "/Script/Fixture.Partial"}},
                {"name": "Blocked", "type": {"kind": "struct", "path": "/Script/Fixture.Blocked"}},
                {"name": "AllReadOnly", "type": {"kind": "struct", "path": "/Script/Fixture.AllReadOnly"}},
                {"name": "Empty", "type": {"kind": "struct", "path": "/Script/Fixture.Empty"}},
                {"name": "Complete", "type": {"kind": "struct", "path": "/Script/Fixture.Complete"}},
                {"name": "ArrayOk", "type": {"kind": "array", "inner": {"kind": "struct", "path": "/Script/Fixture.Complete"}}},
                {"name": "ArrayPartial", "type": {"kind": "array", "inner": {"kind": "struct", "path": "/Script/Fixture.Partial"}}},
                {"name": "OptionalOk", "type": {"kind": "optional", "inner": {"kind": "struct", "path": "/Script/Fixture.Complete"}}},
                {"name": "OptionalPartial", "type": {"kind": "optional", "inner": {"kind": "struct", "path": "/Script/Fixture.Partial"}}},
                {"name": "MapOk", "type": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "struct", "path": "/Script/Fixture.Complete"}}},
                {"name": "MapPartial", "type": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "struct", "path": "/Script/Fixture.Partial"}}},
                {"name": "MapBlocked", "type": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "struct", "path": "/Script/Fixture.Blocked"}}},
                {"name": "NestedOk", "type": {"kind": "array", "inner": {"kind": "array", "inner": {"kind": "struct", "path": "/Script/Fixture.Complete"}}}},
                {"name": "NestedPartial", "type": {"kind": "array", "inner": {"kind": "array", "inner": {"kind": "struct", "path": "/Script/Fixture.Partial"}}}}
            ]
        }]"#,
        r#"[
            {"name": "FPartial", "path": "/Script/Fixture.Partial", "fields": [
                {"name": "ReadOnlyValue", "type": {"kind": "int32"}, "readOnly": true},
                {"name": "WritableValue", "type": {"kind": "int32"}}
            ]},
            {"name": "FBlocked", "path": "/Script/Fixture.Blocked", "fields": [
                {"name": "OtherwiseWritable", "type": {"kind": "int32"}},
                {"name": "NativeSetter", "type": {"kind": "int32"}, "propertyReplacementUnsupported": true}
            ]},
            {"name": "FAllReadOnly", "path": "/Script/Fixture.AllReadOnly", "fields": [
                {"name": "Count", "type": {"kind": "int32"}, "readOnly": true}
            ]},
            {"name": "FEmpty", "path": "/Script/Fixture.Empty", "fields": []},
            {"name": "FComplete", "path": "/Script/Fixture.Complete", "fields": [
                {"name": "CompleteValue", "type": {"kind": "int32"}}
            ]}
        ]"#,
    );

    for property in ["partial", "complete", "array_ok", "optional_ok", "map_ok", "nested_ok"] {
        assert!(source.contains(&format!("pub fn {property}(")), "missing getter for {property}");
        assert!(
            source.contains(&format!("pub fn set_{property}(")),
            "missing setter for {property}"
        );
        assert!(
            source.contains(&format!("pub fn try_set_{property}(")),
            "missing checked setter for {property}"
        );
    }
    for property in [
        "blocked",
        "all_read_only",
        "empty",
        "array_partial",
        "optional_partial",
        "map_partial",
        "map_blocked",
        "nested_partial",
    ] {
        assert!(source.contains(&format!("pub fn {property}(")), "missing getter for {property}");
        assert!(
            !source.contains(&format!("pub fn set_{property}(")),
            "unexpected setter for {property}"
        );
        assert!(
            !source.contains(&format!("pub fn try_set_{property}(")),
            "unexpected checked setter for {property}"
        );
    }

    for (mirror, ident, field) in [
        ("FPartial", "read_only_value", "ReadOnlyValue"),
        ("FBlocked", "native_setter", "NativeSetter"),
    ] {
        assert!(source.contains(&format!("core::mem::offset_of!({mirror}, {ident})")));
        assert!(source.contains(&format!("path.with_field({field:?})")));
    }
    for field in ["WritableValue", "CompleteValue"] {
        assert!(source.contains(&format!("encoder.field({field:?},")));
    }
    for field in ["ReadOnlyValue", "NativeSetter", "OtherwiseWritable"] {
        assert!(!source.contains(&format!("encoder.field({field:?},")));
    }
    assert!(source.contains("false // no writable fields"));
    assert!(
        source.contains("false // a non-read-only field does not support property replacement")
    );
    assert!(source.contains("if !Self::try_write_property(self, object_id, path)"));
    assert!(source.contains("rureal_core::log_warn"));
    assert!(!source.contains("::write_property(&self."));
    compile_module(&source).expect("mixed mirror write capabilities compile");
}

#[test]
fn enum_mirror_getters_use_checked_option_reads() {
    let mut source = generate_extended(
        r#"[{
            "name": "UEnumReadFixture",
            "path": "/Script/Fixture.EnumReadFixture",
            "interfaces": [], "functions": [],
            "properties": [
                {"name": "Kind", "type": {"kind": "enum", "path": "/Script/Fixture.Kind"}},
                {"name": "Kinds", "type": {"kind": "array", "inner": {"kind": "enum", "path": "/Script/Fixture.Kind"}}},
                {"name": "MaybeKind", "type": {"kind": "optional", "inner": {"kind": "enum", "path": "/Script/Fixture.Kind"}}},
                {"name": "State", "type": {"kind": "struct", "path": "/Script/Fixture.State"}},
                {"name": "Count", "type": {"kind": "int32"}}
            ]
        }]"#,
        r#"[{
            "name": "FState",
            "path": "/Script/Fixture.State",
            "fields": [{"name": "Kind", "type": {"kind": "enum", "path": "/Script/Fixture.Kind"}}]
        }]"#,
        r#"[{
            "name": "EKind",
            "path": "/Script/Fixture.Kind",
            "underlying": "uint8",
            "flags": false,
            "values": [{"name": "Zero", "value": 0}, {"name": "One", "value": 1}]
        }]"#,
    );

    for method in ["kind", "kinds", "maybe_kind", "state"] {
        assert!(
            source.contains(&format!("pub fn {method}(&self) -> Option<")),
            "missing checked {method}"
        );
        let (_, rest) = source.split_once(&format!("pub fn {method}(&self)")).expect("getter");
        let (body, _) = rest.split_once("\n    }\n").expect("getter body");
        assert!(body.contains("::try_read_property("), "unchecked {method}");
        assert!(!body.contains("::read_property("), "infallible {method}");
    }
    assert!(source.contains("pub fn count(&self) -> i32"));
    assert!(source.contains("Some(Self::from_raw(bits as u8))"));
    assert!(source.contains("try_get_element_bits("));

    source.push_str(
        "\nconst _: fn(&UEnumReadFixture) -> Option<EKind> = UEnumReadFixture::kind;\n\
         const _: fn(&UEnumReadFixture) -> Option<rureal_core::RsArray<EKind>> = UEnumReadFixture::kinds;\n\
         const _: fn(&UEnumReadFixture) -> Option<Option<EKind>> = UEnumReadFixture::maybe_kind;\n\
         const _: fn(&UEnumReadFixture) -> Option<FState> = UEnumReadFixture::state;\n\
         const _: fn(&UEnumReadFixture) -> i32 = UEnumReadFixture::count;\n\
         const _: fn(u64, &rureal_core::script::value::Path) -> Option<FState> = <FState as rureal_core::script::value::RurealValue>::try_read_property;\n",
    );
    compile_module(&source).expect("checked enum mirror getters compile");
}

#[test]
fn stale_snapshots_require_regeneration() {
    for stale in [r#"{"schemaVersion":1}"#, r#"{"schemaVersion":2}"#] {
        let input = schema_directory(&[("Stale.rureal.json", stale)]);
        let output = input.join("generated.rs");
        let error = rureal_codegen::generate(&input, &output).expect_err("reject stale snapshot");
        assert!(error.contains("Stale.rureal.json") && error.contains("regenerate the bindings"));
        assert!(!output.exists());
        let _ = std::fs::remove_dir_all(&input);
    }
}

/// Representative generated call shapes must type-check.
#[test]
fn basic_schema_generated_module_compiles() {
    let mut source = generate_basic(
        r#"[{
            "name": "UCompileFixture",
            "path": "/Script/RurealFixture.CompileFixture",
                        "interfaces": [], "properties": [],
            "functions": [
                {"name": "Scalars", "params": [
                    {"name": "I", "type": {"kind": "int32"}},
                    {"name": "W", "type": {"kind": "uint64"}},
                    {"name": "B", "type": {"kind": "bool"}},
                    {"name": "S", "type": {"kind": "string"}},
                    {"name": "Utf8", "type": {"kind": "utf8_string"}}
                ]},
                {"name": "UnsupportedStruct", "params": [
                    {"name": "V", "type": {"kind": "struct", "name": "FPoint"}}
                ]},
                {"name": "Returns", "params": [], "return": {"kind": "int64"}},
                {"name": "Containers", "params": [
                    {"name": "Values", "type": {"kind": "array", "inner": {"kind": "int32"}}},
                    {"name": "Names", "type": {"kind": "map", "key": {"kind": "string"}, "value": {"kind": "name"}}},
                    {"name": "Tags", "type": {"kind": "set", "inner": {"kind": "string"}}}
                ]},
                {"name": "References", "params": [
                    {"name": "Input", "type": {"kind": "object"}},
                    {"name": "ConstRef", "type": {"kind": "interface"}, "ref": true, "const": true}
                ]},
                {"name": "AnsiLabels", "params": [
                    {"name": "Labels", "type": {"kind": "array", "inner": {"kind": "AnsiStrProperty"}}}
                ]},
                {"name": "VerseType", "params": [], "return": {"kind": "VerseClassProperty"}},
                {"name": "ObjectArray", "params": [], "return": {
                    "kind": "array", "inner": {"kind": "object", "path": "/Script/Engine.Actor"}
                }},
                {"name": "NameKey", "params": [
                    {"name": "Lookup", "type": {"kind": "map", "key": {"kind": "name"}, "value": {"kind": "int32"}}}
                ]},
                {"name": "NameSet", "params": [], "return": {"kind": "set", "inner": {"kind": "name"}}},
                {"name": "Static", "static": true, "params": [], "return": {"kind": "int64"}}
            ]
        }]"#,
        r#"[{
            "name": "FPoint",
            "path": "/Script/RurealFixture.Point",
            "alignment": 16,
            "fields": [
                {"name": "X", "type": {"kind": "double"}},
                {"name": "Y", "type": {"kind": "double"}}
            ]
        }]"#,
    );
    assert!(source.contains("#[repr(C, align(16))]"));
    assert!(source.contains("pub fn scalars("));
    assert!(source.contains("pub fn containers("));
    assert!(source.contains("call.set_utf8_string("));
    assert!(source.contains("pub fn r#static()"));
    for name in [
        "UnsupportedStruct",
        "References",
        "AnsiLabels",
        "VerseType",
        "ObjectArray",
        "NameKey",
        "NameSet",
    ] {
        assert!(!source.contains(&format!("\"{name}\"")), "unexpected wrapper for {name}");
    }
    assert!(!source.contains("pub fn name_key("));
    assert!(!source.contains("pub fn name_set("));
    let (_, rest) = source.split_once("pub fn containers(").expect("safe container method");
    let (body, _) = rest.split_once("\n    }\n").expect("container method body");
    for (call, locals) in [
        ("call.add_param_map_value(", &["key_c", "value_c"][..]),
        ("call.add_param_set_value(", &["value_c"][..]),
    ] {
        let (before, after) = body.split_once(call).expect("container write");
        let (prelude, _) = before.rsplit_once("if !unsafe {").expect("explicit unsafe block");
        let (_, loop_body) = prelude.rsplit_once(".iter() {").expect("entry loop");
        let (args, _) = after.split_once("return None;").expect("failed write exits");
        for local in locals {
            assert!(loop_body.contains(&format!("let {local} = std::ffi::CString::new(")));
            assert!(args.contains(&format!("{local}.as_ptr()")));
        }
    }
    source.push_str(
        "\nconst _: fn(&UCompileFixture, rureal_core::RsArray<i32>, rureal_core::RsMap<String, String>, rureal_core::RsSet<String>)\n\
             -> Option<()> = UCompileFixture::containers;\n",
    );
    compile_module(&source).expect("basic generated module compiles");
}

#[test]
fn byte_backed_enum_call_slot_uses_byte_codec() {
    let mut source = generate_extended(
        r#"[{
            "name": "URadialForceComponent", "path": "/Script/Engine.RadialForceComponent",
            "interfaces": [], "properties": [],
            "functions": [
                {"name": "AddObjectTypeToAffect", "params": [
                    {"name": "ObjectType", "type": {"kind": "uint8"}}
                ]},
                {"name": "EchoEnum", "params": [
                    {"name": "Value", "type": {"kind": "enum", "path": "/Script/Engine.EObjectTypeQuery"}}
                ], "return": {"kind": "enum", "path": "/Script/Engine.EObjectTypeQuery"}},
                {"name": "EnumArray", "params": [
                    {"name": "Values", "type": {"kind": "array", "inner": {
                        "kind": "enum", "path": "/Script/Engine.EObjectTypeQuery"
                    }}}
                ]}
            ]
        }]"#,
        "[]",
        r#"[{
            "name": "EObjectTypeQuery", "path": "/Script/Engine.EObjectTypeQuery",
            "underlying": "int32", "values": [{"name": "ObjectTypeQuery1", "value": 0}]
        }]"#,
    );
    source.push_str(
        "\nconst _: fn(&URadialForceComponent, u8) -> Option<()> = URadialForceComponent::add_object_type_to_affect;\n\
         const _: fn(&URadialForceComponent, EObjectTypeQuery) -> Option<EObjectTypeQuery> = URadialForceComponent::echo_enum;\n",
    );
    let (_, body) = source.split_once("pub fn add_object_type_to_affect(").expect("byte wrapper");
    let (body, _) = body.split_once("\n    }\n").expect("byte wrapper body");
    assert!(body.contains("call.write_u8(") && !body.contains("call.write_i32("));
    assert!(source.contains("pub struct EObjectTypeQuery(pub i32);"));
    assert!(source.contains("call.write_i32(") && source.contains("call.read_i32("));
    assert!(!source.contains("\"EnumArray\""));
    compile_module(&source).expect("byte-backed enum call fixture compiles");
}

/// Existing method names must not collide with allocator suffixes or helpers.
#[test]
fn colliding_names_generated_module_compiles() {
    let mut source = generate_basic(
        r#"[{
            "name": "UTest_Sub",
            "path": "/Script/RurealFixture.Test_Sub",
            "interfaces": [], "properties": [
                {"name": "Items", "type": {"kind": "array", "inner": {"kind": "int32"}}},
                {"name": "TrySetItems", "type": {"kind": "int32"}}
            ],
            "functions": [
                {"name": "Get", "params": [
                    {"name": "Layout", "type": {"kind": "int32"}},
                    {"name": "Call", "type": {"kind": "int32"}},
                    {"name": "Ok", "type": {"kind": "array", "inner": {"kind": "int32"}}}
                ]},
                {"name": "Raw", "params": []},
                {"name": "FromObject", "params": []},
                {"name": "Sub_Get", "params": []},
                {"name": "Try_Set_Items", "params": []}
            ]
        }]"#,
        "[]",
    );
    source.push_str(
        "\nconst _: fn(&UTest_Sub) -> i32 = UTest_Sub::try_set_items;\n\
         const _: fn(&UTest_Sub) -> Option<()> = UTest_Sub::try_set_items_2;\n\
         const _: fn(&UTest_Sub, rureal_core::RsArray<i32>) = UTest_Sub::set_items;\n\
         const _: fn(&UTest_Sub, rureal_core::RsArray<i32>) -> bool = UTest_Sub::try_set_items_3;\n",
    );
    assert!(source.contains("if !self.try_set_items_3(value)"));
    compile_module(&source).expect("collision fixture compiles");
}

/// Type-check the full single-cast Map wrapper, including writes and staged reads.
#[test]
fn single_cast_map_delegate_generated_module_compiles() {
    let mut source = generate_basic(
        r#"[{
            "name": "UMapDelegateFixture",
            "path": "/Script/RurealFixture.MapDelegateFixture",
            "interfaces": [],
            "properties": [{
                "name": "OnMap",
                "type": {"kind": "delegate", "delegateKind": "single"},
                "delegateSignature": {
                    "params": [
                        {"name": "Input", "direction": "const_ref", "type": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}}},
                        {"name": "InOut", "direction": "inout", "type": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}}},
                        {"name": "Output", "direction": "out", "type": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}}}
                    ],
                    "return": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}}
                }
            }],
            "functions": []
        }]"#,
        "[]",
    );
    // A typed reference makes an omitted wrapper fail compilation too.
    source.push_str(
        "\ntype FixtureMap = rureal_core::RsMap<i32, String>;\n\
         const _: fn(&UMapDelegateFixture, &FixtureMap, &mut FixtureMap, &mut FixtureMap)\n\
             -> Option<FixtureMap> = UMapDelegateFixture::execute_on_map;\n",
    );
    compile_module(&source).expect("single-cast Map delegate generated module compiles");
}

/// Type-check admitted Array and Set delegate directions and isolate rejected signatures.
#[test]
fn array_and_set_delegate_generated_module_compiles() {
    use serde_json::json;

    let array = json!({"kind": "array", "inner": {"kind": "string"}});
    let set = json!({"kind": "set", "inner": {"kind": "int32"}});
    let optional = json!({"kind": "optional", "inner": {"kind": "int32"}});
    let delegate = |name, kind, signature| {
        json!({
            "name": name,
            "type": {"kind": "delegate", "delegateKind": kind},
            "delegateSignature": signature
        })
    };
    let single_cast = |name, ty| {
        delegate(
            name,
            "single",
            json!({
                "params": [
                    {"name": "Value", "direction": "in", "type": ty},
                    {"name": "Borrowed", "direction": "const_ref", "type": ty},
                    {"name": "Output", "direction": "out", "type": ty},
                    {"name": "Updated", "direction": "inout", "type": ty}
                ],
                "return": ty
            }),
        )
    };
    let classes = json!([{
        "name": "USequenceDelegateFixture",
        "path": "/Script/RurealFixture.SequenceDelegateFixture",
        "interfaces": [],
        "properties": [
            single_cast("OnArray", &array),
            single_cast("OnSet", &set),
            delegate("OnListened", "multicast", json!({"params": [
                {"name": "Values", "direction": "const_ref", "type": array},
                {"name": "Tags", "direction": "in", "type": set}
            ]})),
            delegate("OnSparse", "sparse", json!({"params": [
                {"name": "Values", "direction": "in", "type": array},
                {"name": "Tags", "direction": "const_ref", "type": set}
            ]})),
            delegate("OptionalInput", "single", json!({"params": [
                {"name": "Value", "direction": "in", "type": optional}
            ]})),
            delegate("OptionalReturn", "single", json!({
                "params": [{"name": "Value", "direction": "in", "type": array}],
                "return": {"kind": "optional", "inner": array}
            })),
            delegate("OptionalSetElement", "single", json!({"params": [
                {"name": "Value", "direction": "inout",
                 "type": {"kind": "set", "inner": optional}}
            ]})),
            delegate("StringSetReturn", "single", json!({
                "params": [],
                "return": {"kind": "set", "inner": {"kind": "string"}}
            })),
            delegate("MulticastSetOut", "multicast", json!({"params": [
                {"name": "Value", "direction": "out", "type": set}
            ]})),
            delegate("SparseSetReturn", "sparse", json!({"params": [], "return": set}))
        ],
        "functions": []
    }]);
    let mut source = generate_basic(&classes.to_string(), "[]");

    for (name, verb) in [
        ("optional_input", "execute"),
        ("optional_return", "execute"),
        ("optional_set_element", "execute"),
        ("string_set_return", "execute"),
        ("multicast_set_out", "broadcast"),
        ("sparse_set_return", "broadcast"),
    ] {
        for method in [format!("bind_{name}"), format!("unbind_{name}"), format!("is_{name}_bound")]
        {
            assert!(source.contains(&format!("pub fn {method}(")), "missing {method}");
        }
        assert!(
            !source.contains(&format!("pub fn {verb}_{name}(")),
            "unexpected invocation for {name}"
        );
    }

    source.push_str(
        "\ntype FixtureArray = rureal_core::RsArray<String>;\n\
         type FixtureSet = rureal_core::RsSet<i32>;\n\
         const _: fn(&USequenceDelegateFixture, FixtureArray, &FixtureArray, &mut FixtureArray, &mut FixtureArray)\n\
             -> Option<FixtureArray> = USequenceDelegateFixture::execute_on_array;\n\
         const _: fn(&USequenceDelegateFixture, FixtureSet, &FixtureSet, &mut FixtureSet, &mut FixtureSet)\n\
             -> Option<FixtureSet> = USequenceDelegateFixture::execute_on_set;\n\
         const _: fn(&USequenceDelegateFixture, &FixtureArray, FixtureSet) -> bool =\n\
             USequenceDelegateFixture::broadcast_on_listened;\n\
         const _: fn(&USequenceDelegateFixture, FixtureArray, &FixtureSet) -> bool =\n\
             USequenceDelegateFixture::broadcast_on_sparse;\n",
    );
    compile_module(&source).expect("Array and Set delegate generated module compiles");
}

/// reference positions without admitting reference returns or reference containers.
#[test]
fn reference_delegate_generated_module_compiles() {
    use serde_json::json;

    let object_ty = json!({"kind": "object", "path": "/Script/RurealFixture.RefTarget"});
    let class_ty = json!({"kind": "class", "path": "/Script/RurealFixture.RefTarget"});
    let interface_ty = json!({"kind": "interface", "path": "/Script/RurealFixture.RefInterface"});
    let delegate = |name, kind, signature| {
        json!({
            "name": name,
            "type": {"kind": "delegate", "delegateKind": kind},
            "delegateSignature": signature
        })
    };

    // Single-cast publishes In, ConstRef, InOut and pure Out for each reference kind.
    let mut single_params = Vec::new();
    for (prefix, ty) in [("Object", &object_ty), ("Class", &class_ty), ("Interface", &interface_ty)]
    {
        for (suffix, direction) in
            [("In", "in"), ("Const", "const_ref"), ("InOut", "inout"), ("Out", "out")]
        {
            single_params.push(json!({
                "name": format!("{prefix}{suffix}"),
                "direction": direction,
                "type": ty,
            }));
        }
    }

    // Multicast and sparse admit reference inputs only.
    let input_params = || {
        json!([
            {"name": "ObjectIn", "direction": "in", "type": object_ty.clone()},
            {"name": "ObjectConst", "direction": "const_ref", "type": object_ty.clone()},
            {"name": "ClassIn", "direction": "in", "type": class_ty.clone()},
            {"name": "ClassConst", "direction": "const_ref", "type": class_ty.clone()},
            {"name": "InterfaceIn", "direction": "in", "type": interface_ty.clone()},
            {"name": "InterfaceConst", "direction": "const_ref", "type": interface_ty.clone()}
        ])
    };

    let classes = json!([
        {
            "name": "URefTarget",
            "path": "/Script/RurealFixture.RefTarget",
            "interfaces": [], "functions": [], "properties": []
        },
        {
            "name": "URefInterface",
            "path": "/Script/RurealFixture.RefInterface",
            "isInterface": true,
            "interfaces": [], "functions": [], "properties": []
        },
        {
            "name": "UReferenceDelegateFixture",
            "path": "/Script/RurealFixture.ReferenceDelegateFixture",
            "interfaces": [], "functions": [],
            "properties": [
                delegate("OnSingle", "single", json!({"params": single_params})),
                delegate("OnListened", "multicast", json!({"params": input_params()})),
                delegate("OnSparse", "sparse", json!({"params": input_params()})),
                delegate("OnMulticastOut", "multicast", json!({"params": [
                    {"name": "Result", "direction": "out", "type": object_ty.clone()}
                ]})),
                delegate("OnSparseInOut", "sparse", json!({"params": [
                    {"name": "Result", "direction": "inout", "type": interface_ty.clone()}
                ]})),
                delegate("OnReferenceReturn", "single", json!({
                    "params": [{"name": "Value", "direction": "in", "type": object_ty.clone()}],
                    "return": object_ty.clone()
                })),
                delegate("OnReferenceArray", "single", json!({"params": [
                    {"name": "Values", "direction": "in",
                     "type": {"kind": "array", "inner": object_ty.clone()}}
                ]}))
            ]
        }
    ]);
    let mut source = generate_basic(&classes.to_string(), "[]");
    let flat_source = source
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(", )", ")");

    assert!(source.contains("pub fn execute_on_single("));
    assert!(source.contains("pub fn broadcast_on_listened("));
    assert!(source.contains("pub fn broadcast_on_sparse("));

    // In, ConstRef and InOut inputs carry the declared identity and full reflected path.
    for value in [
        concat!(
            "Value::ObjectChecked((object_in).raw().id(), ",
            "\"/Script/RurealFixture.RefTarget\", false)"
        ),
        concat!(
            "Value::ObjectChecked((object_const).raw().id(), ",
            "\"/Script/RurealFixture.RefTarget\", false)"
        ),
        concat!(
            "Value::ObjectChecked((object_in_out).raw().id(), ",
            "\"/Script/RurealFixture.RefTarget\", false)"
        ),
        concat!(
            "Value::ObjectChecked((class_in).id(), ",
            "\"/Script/RurealFixture.RefTarget\", true)"
        ),
        concat!(
            "Value::ObjectChecked((class_const).id(), ",
            "\"/Script/RurealFixture.RefTarget\", true)"
        ),
        concat!(
            "Value::ObjectChecked((class_in_out).id(), ",
            "\"/Script/RurealFixture.RefTarget\", true)"
        ),
        concat!(
            "Value::InterfaceChecked((interface_in).raw().id(), ",
            "\"/Script/RurealFixture.RefInterface\")"
        ),
        concat!(
            "Value::InterfaceChecked((interface_const).raw().id(), ",
            "\"/Script/RurealFixture.RefInterface\")"
        ),
        concat!(
            "Value::InterfaceChecked((interface_in_out).raw().id(), ",
            "\"/Script/RurealFixture.RefInterface\")"
        ),
    ] {
        assert!(flat_source.contains(value), "missing reference input {value}");
    }
    // Single-cast, multicast and sparse all write In and ConstRef inputs, while only
    for slot in [
        "SlotType::Object(\"/Script/RurealFixture.RefTarget\")",
        "SlotType::Class(\"/Script/RurealFixture.RefTarget\")",
        "SlotType::Interface(\"/Script/RurealFixture.RefInterface\")",
    ] {
        assert!(flat_source.contains(slot), "missing reference slot {slot}");
    }

    // Pure Out is never seeded; both InOut and Out read back through the declared slot.
    for seeded in ["(object_out).raw()", "(class_out).id()", "(interface_out).raw()"] {
        assert!(!source.contains(seeded), "pure out must not be written: {seeded}");
    }
    for index in [2, 3, 6, 7, 10, 11] {
        assert!(
            flat_source.contains(&format!("out_reference({index}")),
            "missing out reference {index}"
        );
    }
    let out_reference_count = source.matches(".out_reference(").count();
    assert_eq!(out_reference_count, 6, "one read per InOut and Out; got {out_reference_count}");

    // Unsupported positions keep their binding operations but never dispatch.
    for name in
        ["on_multicast_out", "on_sparse_in_out", "on_reference_return", "on_reference_array"]
    {
        assert!(source.contains(&format!("pub fn bind_{name}(")), "missing bind_{name}");
        assert!(!source.contains(&format!("pub fn execute_{name}(")), "unexpected execute_{name}");
        assert!(
            !source.contains(&format!("pub fn broadcast_{name}(")),
            "unexpected broadcast_{name}"
        );
    }

    source.push_str(concat!(
        "\nconst _: fn(&UReferenceDelegateFixture, URefTarget, URefTarget, &mut URefTarget, ",
        "&mut URefTarget, rureal_core::SubclassOf<URefTarget>, ",
        "rureal_core::SubclassOf<URefTarget>, &mut rureal_core::SubclassOf<URefTarget>, ",
        "&mut rureal_core::SubclassOf<URefTarget>, URefInterface, URefInterface, ",
        "&mut URefInterface, &mut URefInterface) -> Option<()> = ",
        "UReferenceDelegateFixture::execute_on_single;\n",
        "const _: fn(&UReferenceDelegateFixture, URefTarget, URefTarget, ",
        "rureal_core::SubclassOf<URefTarget>, rureal_core::SubclassOf<URefTarget>, ",
        "URefInterface, URefInterface) -> bool = ",
        "UReferenceDelegateFixture::broadcast_on_listened;\n",
        "const _: fn(&UReferenceDelegateFixture, URefTarget, URefTarget, ",
        "rureal_core::SubclassOf<URefTarget>, rureal_core::SubclassOf<URefTarget>, ",
        "URefInterface, URefInterface) -> bool = ",
        "UReferenceDelegateFixture::broadcast_on_sparse;\n",
    ));
    compile_module(&source).expect("reference delegate generated module compiles");
}

/// Type-check Map inputs in multicast and sparse delegates alongside the single-cast
/// input/return path, and isolate out/inout/return positions those kinds cannot publish.
#[test]
fn map_delegate_inputs_in_multicast_and_sparse_compile() {
    use serde_json::json;

    let map_ty = json!({"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}});
    let delegate = |name, kind, signature| {
        json!({
            "name": name,
            "type": {"kind": "delegate", "delegateKind": kind},
            "delegateSignature": signature
        })
    };
    let input_params = || {
        json!([
            {"name": "Input", "direction": "in", "type": map_ty.clone()},
            {"name": "Borrowed", "direction": "const_ref", "type": map_ty.clone()}
        ])
    };

    let classes = json!([{
        "name": "UMapListenerFixture",
        "path": "/Script/RurealFixture.MapListenerFixture",
        "interfaces": [], "functions": [],
        "properties": [
            delegate("OnListened", "multicast", json!({"params": input_params()})),
            delegate("OnSparse", "sparse", json!({"params": input_params()})),
            delegate("OnSingle", "single", json!({
                "params": [{"name": "Input", "direction": "in", "type": map_ty.clone()}],
                "return": map_ty.clone()
            })),
            delegate("OnMulticastOut", "multicast", json!({"params": [
                {"name": "Output", "direction": "out", "type": map_ty.clone()}
            ]})),
            delegate("OnSparseInOut", "sparse", json!({"params": [
                {"name": "Updated", "direction": "inout", "type": map_ty.clone()}
            ]})),
            delegate("OnMulticastReturn", "multicast", json!({
                "params": [], "return": map_ty.clone()
            }))
        ]
    }]);
    let mut source = generate_basic(&classes.to_string(), "[]");

    assert!(source.contains(concat!(
        "pub fn broadcast_on_listened(\n",
        "        &self,\n",
        "        input: rureal_core::RsMap<i32, String>,\n",
        "        borrowed: &rureal_core::RsMap<i32, String>,\n",
        "    ) -> bool"
    )));
    assert!(source.contains(concat!(
        "pub fn broadcast_on_sparse(\n",
        "        &self,\n",
        "        input: rureal_core::RsMap<i32, String>,\n",
        "        borrowed: &rureal_core::RsMap<i32, String>,\n",
        "    ) -> bool"
    )));
    assert!(source.contains(concat!(
        "pub fn execute_on_single(\n",
        "        &self,\n",
        "        input: rureal_core::RsMap<i32, String>,\n",
        "    ) -> Option<rureal_core::RsMap<i32, String>>"
    )));

    for name in ["on_multicast_out", "on_sparse_in_out", "on_multicast_return"] {
        assert!(source.contains(&format!("pub fn bind_{name}(")), "missing bind_{name}");
        assert!(
            !source.contains(&format!("pub fn broadcast_{name}(")),
            "unexpected broadcast_{name}"
        );
    }
    // Map inputs repopulate their reflected slot in each generated call path.
    assert_eq!(source.matches("call.clear_param_map(").count(), 5, "Map inputs clear slots");
    assert!(source.contains("call.add_param_map_value("));

    source.push_str(concat!(
        "\ntype FixtureMap = rureal_core::RsMap<i32, String>;\n",
        "const _: fn(&UMapListenerFixture, FixtureMap, &FixtureMap) -> bool = ",
        "UMapListenerFixture::broadcast_on_listened;\n",
        "const _: fn(&UMapListenerFixture, FixtureMap, &FixtureMap) -> bool = ",
        "UMapListenerFixture::broadcast_on_sparse;\n",
        "const _: fn(&UMapListenerFixture, FixtureMap) -> Option<FixtureMap> = ",
        "UMapListenerFixture::execute_on_single;\n",
    ));
    compile_module(&source).expect("Map multicast and sparse delegate generated module compiles");
}

/// v2 enums, flags, properties, nested containers, delegates, defaults, typed
/// references and same-name types all render into a compiling module.
#[test]
fn extended_schema_generated_module_compiles() {
    let mut source = generate_extended(
        r#"[
            {
                "name": "AActor",
                "path": "/Script/Engine.Actor",
                "interfaces": [],
                "properties": [],
                "functions": []
            },
            {
                "name": "UFixInterface",
                "path": "/Script/RurealFixture.FixInterface",
                "isInterface": true,
                "interfaces": [],
                "properties": [],
                "functions": []
            },
            {
                "name": "UFixtureBase",
                "path": "/Script/RurealFixture.FixtureBase",
                "interfaces": [],
                "properties": [
                    {
                        "name": "bIsActive",
                        "type": {"kind": "bool"},
                        "metadata": {"ScriptName": "IsActive"}
                    },
                    {
                        "name": "Score",
                        "type": {"kind": "double"},
                        "default": 1.5
                    }
                ],
                "functions": [
                    {
                        "name": "BaseProbe",
                        "kind": "blueprint_event",
                        "params": [
                            {"name": "Value", "type": {"kind": "int32"}, "direction": "const_ref"}
                        ]
                    }
                ]
            },
            {
                "name": "UFixture",
                "path": "/Script/RurealFixture.Fixture",
                "super": "/Script/RurealFixture.FixtureBase",
                "interfaces": ["/Script/RurealFixture.FixInterface"],
                "properties": [
                    {
                        "name": "Health",
                        "type": {"kind": "double"},
                        "default": 100.0
                    },
                    {
                        "name": "Id",
                        "type": {"kind": "int32"},
                        "readOnly": true
                    },
                    {
                        "name": "Kind",
                        "type": {"kind": "enum", "name": "EKind"}
                    },
                    {
                        "name": "Flags",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EFlag"}
                    },
                    {
                        "name": "Owner",
                        "type": {"kind": "object", "path": "/Script/Engine.Actor"}
                    },
                    {
                        "name": "WeakOwner",
                        "type": {"kind": "weak_object", "path": "/Script/Engine.Actor"}
                    },
                    {
                        "name": "LazyOwner",
                        "type": {"kind": "lazy_object", "path": "/Script/Engine.Actor"}
                    },
                    {
                        "name": "SoftOwner",
                        "type": {"kind": "soft_object", "path": "/Script/Engine.Actor"},
                        "readOnly": true
                    },
                    {
                        "name": "Face",
                        "type": {"kind": "interface", "path": "/Script/RurealFixture.FixInterface"}
                    },
                    {
                        "name": "Point",
                        "type": {"kind": "struct", "path": "/Script/RurealFixture.Point"}
                    },
                    {
                        "name": "Grid",
                        "type": {"kind": "array", "inner": {"kind": "array", "inner": {"kind": "int32"}}}
                    },
                    {
                        "name": "ByFlag",
                        "type": {"kind": "map", "key": {"kind": "string"}, "value": {"kind": "enum", "name": "EFlag"}}
                    },
                    {
                        "name": "Tags",
                        "type": {"kind": "set", "inner": {"kind": "name"}}
                    },
                    {
                        "name": "Alias",
                        "type": {"kind": "optional", "inner": {"kind": "name"}}
                    },
                    {
                        "name": "Points",
                        "type": {"kind": "map", "key": {"kind": "enum", "name": "EKind"}, "value": {"kind": "struct", "name": "FPoint"}}
                    },
                    {
                        "name": "Actors",
                        "type": {"kind": "set", "inner": {"kind": "object", "path": "/Script/Engine.Actor"}}
                    },
                    {
                        "name": "Faces",
                        "type": {"kind": "array", "inner": {"kind": "optional", "inner": {"kind": "interface", "path": "/Script/RurealFixture.FixInterface"}}}
                    },
                    {
                        "name": "Selected",
                        "type": {"kind": "field_path"}
                    },
                    {
                        "name": "OnPing",
                        "type": {"kind": "delegate", "delegateKind": "multicast"},
                        "delegateSignature": {
                            "params": [{"name": "Value", "type": {"kind": "int32"}, "direction": "in"}]
                        }
                    },
                    {
                        "name": "OnSingle",
                        "type": {"kind": "delegate", "delegateKind": "single"},
                        "delegateSignature": {
                            "params": [
                                {"name": "Label", "type": {"kind": "string"}, "direction": "in"},
                                {"name": "Result", "type": {"kind": "int32"}, "direction": "out"}
                            ],
                            "return": {"kind": "int32"}
                        }
                    },
                    {
                        "name": "OnSparse",
                        "type": {"kind": "delegate", "delegateKind": "sparse"},
                        "delegateSignature": {
                            "params": [{"name": "Value", "type": {"kind": "int32"}, "direction": "in"}]
                        }
                    },
                    {
                        "name": "FloatKeys",
                        "type": {"kind": "map", "key": {"kind": "float"}, "value": {"kind": "int32"}}
                    }
                ],
                "functions": [
                    {
                        "name": "Probe",
                        "kind": "normal",
                        "metadata": {"ScriptName": "DoProbe"},
                        "params": [
                            {"name": "Kind", "type": {"kind": "enum", "path": "/Script/RurealFixture.EKind"}},
                            {"name": "Flags", "type": {"kind": "array", "inner": {"kind": "int32"}}, "direction": "inout"},
                            {"name": "Lookup", "type": {"kind": "map", "key": {"kind": "string"}, "value": {"kind": "name"}}, "direction": "out"},
                            {"name": "Unique", "type": {"kind": "set", "inner": {"kind": "string"}}}
                        ],
                        "return": {"kind": "array", "inner": {"kind": "string"}}
                    },
                    {
                        "name": "Directions",
                        "kind": "normal",
                        "params": [
                            {"name": "Input", "type": {"kind": "int32"}, "direction": "const_ref", "out": true, "const": true},
                            {"name": "InOut", "type": {"kind": "int32"}, "direction": "inout", "out": true, "ref": true},
                            {"name": "Output", "type": {"kind": "double"}, "direction": "out", "out": true}
                        ],
                        "return": {"kind": "bool"}
                    },
                    {
                        "name": "WithDefaults",
                        "kind": "normal",
                        "params": [
                            {"name": "Count", "type": {"kind": "int32"}},
                            {"name": "Scale", "type": {"kind": "float"}, "default": 2.5},
                            {"name": "Label", "type": {"kind": "string"}, "default": "hello"}
                        ],
                        "return": {"kind": "bool"}
                    },
                    {
                        "name": "StaticProbe",
                        "kind": "static",
                        "params": [],
                        "return": {"kind": "int64"}
                    },
                    {
                        "name": "CdoProbe",
                        "kind": "cdo",
                        "static": true,
                        "params": [
                            {"name": "Opaque", "type": {"kind": "string"}},
                            {"name": "TooWide", "type": {"kind": "int16"}, "default": 32768},
                            {"name": "Wide", "type": {"kind": "uint64"}, "direction": "const_ref", "default": 18446744073709551615}
                        ],
                        "metadata": {"CPP_Default_Opaque": "TEXT(\"hi\")"}
                    },
                    {
                        "name": "NativeOnly",
                        "kind": "native",
                        "params": []
                    },
                    {
                        "name": "ServerRpc",
                        "kind": "rpc",
                        "callspace": "server",
                        "params": []
                    },
                    {
                        "name": "LocalRpc",
                        "kind": "rpc",
                        "callspace": "local",
                        "params": []
                    },
                    {
                        "name": "NativeRpc",
                        "kind": "rpc",
                        "callspace": "server",
                        "flags": 2098240,
                        "params": [{"name": "Value", "type": {"kind": "int32"}, "direction": "in"}]
                    },
                    {
                        "name": "FlaggedRpc",
                        "kind": "normal",
                        "flags": 2097216,
                        "params": []
                    },
                    {
                        "name": "MarkedThunk",
                        "customThunk": true,
                        "params": [{"name": "Fake", "type": {"kind": "int32"}}]
                    },
                    {
                        "name": "WildcardPin",
                        "metadata": {"CustomStructureParam": "Fake"},
                        "params": [{"name": "Fake", "type": {"kind": "int32"}}]
                    },
                    {
                        "name": "TakePoint",
                        "kind": "normal",
                        "params": [
                            {"name": "Point", "type": {"kind": "struct", "path": "/Script/RurealFixture.Point"}},
                            {"name": "Scale", "type": {"kind": "int32"}, "default": 2}
                        ],
                        "return": {"kind": "struct", "path": "/Script/RurealFixture.Point"}
                    },
                    {
                        "name": "UpdatePoint",
                        "params": [
                            {"name": "Point", "type": {"kind": "struct", "path": "/Script/RurealFixture.Point"}, "direction": "inout"},
                            {"name": "Output", "type": {"kind": "struct", "path": "/Script/RurealFixture.Point"}, "direction": "out"}
                        ]
                    },
                    {
                        "name": "ReadPoint",
                        "static": true,
                        "params": [{"name": "Index", "type": {"kind": "int32"}, "default": 0}],
                        "return": {"kind": "struct", "path": "/Script/RurealFixture.Point"}
                    }
                ]
            },
            {
                "name": "UFixtureShadow",
                "path": "/Script/RurealFixture.UFixtureShadow",
                "interfaces": [],
                "properties": [
                    {"name": "Probe", "type": {"kind": "double"}}
                ],
                "functions": [
                    {"name": "Probe", "kind": "normal", "params": []}
                ]
            },
            {
                "name": "UFixtureShadow",
                "path": "/Script/RurealFixtureOther.UFixtureShadow",
                "interfaces": [],
                "properties": [],
                "functions": []
            },
            {
                "name": "UShadowUser",
                "path": "/Script/RurealFixture.ShadowUser",
                "interfaces": [],
                "properties": [],
                "functions": [
                    {
                        "name": "UseShadow",
                        "kind": "normal",
                        "params": [
                            {"name": "Value", "type": {"kind": "object", "path": "/Script/RurealFixtureOther.UFixtureShadow"}}
                        ]
                    }
                ]
            }
        ]"#,
        r#"[{
            "name": "FPoint",
            "path": "/Script/RurealFixture.Point",
            "fields": [
                {"name": "X", "type": {"kind": "double"}},
                {"name": "Y", "type": {"kind": "double"}},
                {"name": "Kind", "type": {"kind": "enum", "path": "/Script/RurealFixture.EKind"}}
            ]
        }]"#,
        r#"[
            {
                "name": "EKind",
                "path": "/Script/RurealFixture.EKind",
                "underlying": "int32",
                "values": [
                    {"name": "First", "value": 0},
                    {"name": "Second", "value": 2}
                ]
            },
            {
                "name": "EFlag",
                "path": "/Script/RurealFixture.EFlag",
                "underlying": "uint8",
                "flags": true,
                "values": [
                    {"name": "None", "value": 0},
                    {"name": "One", "value": 1},
                    {"name": "Two", "value": 2},
                    {"name": "High", "value": 128}
                ]
            }
        ]"#,
    );
    source.push_str(
        "\nconst _: fn(&UFixture, FPoint) -> bool = UFixture::try_set_point;\n\
         const _: fn(&UFixture, rureal_core::RsMap<EKind, FPoint>) -> bool = UFixture::try_set_points;\n\
         const _: fn(&UFixture, rureal_core::RsSet<AActor>) -> bool = UFixture::try_set_actors;\n\
         const _: fn(&UFixture, rureal_core::RsArray<Option<UFixInterface>>) -> bool = UFixture::try_set_faces;\n\
         const _: fn(&UFixture, Option<rureal_core::FName>) -> bool = UFixture::try_set_alias;\n\
         const _: unsafe fn(&UFixture, FPoint, i32) -> Option<FPoint> = UFixture::take_point;\n\
         const _: unsafe fn(&UFixture, FPoint) -> Option<FPoint> = UFixture::take_point_with_defaults;\n\
         const _: unsafe fn(&UFixture, &mut FPoint, &mut FPoint) -> Option<()> = UFixture::update_point;\n\
         const _: unsafe fn(i32) -> Option<FPoint> = UFixture::read_point;\n\
         const _: unsafe fn() -> Option<FPoint> = UFixture::read_point_with_defaults;\n",
    );
    compile_module(&source).expect("extended generated module compiles");
    for wrapper in ["EKind", "AActor", "UFixInterface"] {
        let header = format!("impl rureal_core::script::value::RurealValue for {wrapper} {{");
        let (value_impl, _) = source
            .split_once(&header)
            .and_then(|(_, rest)| rest.split_once("\n}"))
            .expect("generated RurealValue impl");
        assert!(value_impl.contains("encoder.leaf("), "missing leaf encoder for {wrapper}");
    }
    assert!(source.contains("pub struct EFlag(pub u8);"));
    assert!(source.contains("pub fn health(&self) -> f64"));
    assert!(
        source.contains("pub fn grid(&self) -> rureal_core::RsArray<rureal_core::RsArray<i32>>")
    );
    assert!(source.contains("pub fn bind_on_ping("));
    assert!(source.contains("pub fn broadcast_on_ping("));
    assert!(source.contains("pub fn bind_on_single("));
    assert!(
        source.contains(
            "pub fn execute_on_single(&self, label: &str, result: &mut i32) -> Option<i32>"
        )
    );
    let output_read = source
        .find("let delegate_out = frame.out_i32(1 as i32)?;")
        .expect("delegate out value is decoded into a local");
    let return_read = source
        .find("let delegate_result = frame.return_i32()?;")
        .expect("delegate return value is decoded into a local");
    let output_commit =
        source.find("*result = delegate_out;").expect("decoded delegate out value is committed");
    assert!(output_read < return_read && return_read < output_commit);
    assert!(source.contains("pub fn bind_on_sparse("));
    assert!(source.contains("pub fn broadcast_on_sparse("));
    assert!(source.contains("call.invoke_event(self.raw(), layout)"));
    assert!(source.contains("pub fn native_rpc(&self, value: i32)"));
    assert!(source.contains("call.invoke_rpc(self.raw(), layout)"));
    assert!(source.contains("pub fn with_defaults_with_defaults(&self, count: i32)"));
    assert!(source.contains("pub fn cdo_probe_with_defaults(opaque: &str, too_wide: i16)"));
    assert!(source.contains("Self::cdo_probe(opaque, too_wide, &18446744073709551615_u64)"));
    assert!(source.contains("call.write_i32(layout.offset(0), *input)"));
    assert!(source.contains("call.write_i32(layout.offset(1), *in_out)"));
    assert!(!source.contains("call.write_f64(layout.offset(2),"));
    assert!(!source.contains("*input = call.read_i32"));
    assert!(source.contains("*in_out = call.read_i32(layout.offset(1))?;"));
    assert!(source.contains("*output = call.read_f64(layout.offset(2))?;"));
    assert!(source.contains("call.read_bool(layout.return_offset())"));
    assert!(source.contains("CPP_Default \"TEXT"));
    for skipped in
        ["NativeOnly", "ServerRpc", "LocalRpc", "FlaggedRpc", "MarkedThunk", "WildcardPin"]
    {
        assert!(!source.contains(skipped), "unexpected layout lookup for {skipped}");
    }
    assert!(source.contains("pub struct UFixtureShadow_2"));
    assert!(source.contains("\"UseShadow\""));
    assert!(source.contains("call.write_object_checked("));
    assert!(source.contains("call.param_map_key_string(2, entry)?"));
    assert!(source.contains("call.param_map_value_string(2, entry)?"));
    assert!(source.contains("call.return_array_string(layout, entry)?"));
    for method in [
        "take_point",
        "take_point_with_defaults",
        "update_point",
        "read_point",
        "read_point_with_defaults",
    ] {
        let header = format!("    pub unsafe fn {method}(");
        let (before, _) = source.split_once(&header).expect("unsafe struct-call wrapper");
        let (_, docs) = before.rsplit_once("    /// # Safety\n").expect("struct safety docs");
        assert!(docs.lines().all(|line| line.starts_with("    ///")));
        assert!(docs.contains("`FPoint` ↔ `/Script/RurealFixture.Point`"));
    }
    let compact: String = source.chars().filter(|ch| !ch.is_whitespace()).collect();
    assert!(compact.contains(concat!(
        "unsafe{call.write_struct_verified(layout.offset(0),",
        "\"/Script/RurealFixture.Point\","
    )));
    assert!(!compact.contains("call.write_struct_verified(layout.offset(1),"));
    for offset in ["layout.offset(1)", "layout.return_offset()"] {
        let read = format!(
            "unsafe{{call.read_struct_verified::<FPoint>({offset},\"/Script/RurealFixture.Point\""
        );
        assert!(compact.contains(&read), "missing checked read at {offset}");
    }
    assert!(source.contains("unsafe { self.take_point(point, 2_i32) }"));
    assert!(source.contains("unsafe { Self::read_point(0_i32) }"));
    assert!(source.contains("assert_struct_field_offset("));
    assert!(source.contains("core::mem::offset_of!(FPoint, x)"));
    assert!(source.contains("assert_struct_alignment(\"/Script/RurealFixture.Point\""));
    // A stale frame must fail before container reads can look like an empty result.
    assert!(source.contains("if !call.return_readable(layout) {"));
    assert!(source.contains("pub fn lazy_owner"));
}
