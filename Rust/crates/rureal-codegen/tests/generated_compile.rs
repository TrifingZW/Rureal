//! Compiles representative generated bindings without an Unreal Editor session.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_module;
use serde_json::{Value, json};

use common::{
    FUNC_EVENT, FUNC_NATIVE, FUNC_NET, FUNC_NET_SERVER, array_type, capabilities, class,
    class_type, class_with_interfaces, class_with_super, delegate_property, enum_type, enumeration,
    external_type, field, field_path_type, function_with, interface, interface_type,
    lazy_object_type, map_type, object_type, object_type_path, optional_type, ordinary_function,
    ordinary_function_with_metadata, param, param_with_default, property, property_with_default,
    property_with_metadata, read_only_field, read_only_property, scalar, set_type,
    snapshot_with_external, soft_object_type, static_function, string, struct_type, structure,
    structure_with_alignment, unsupported_type, variant, weak_object_type,
};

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

fn generate_types(types: Vec<Value>) -> String {
    generate_with_external(types, Vec::new())
}

fn generate_with_external(types: Vec<Value>, external: Vec<Value>) -> String {
    let input = schema_directory(&[(
        "Fixture.rureal.json",
        &snapshot_with_external(types, external).to_string(),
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
    let partial = "/Script/Fixture.Partial";
    let blocked = "/Script/Fixture.Blocked";
    let all_read_only = "/Script/Fixture.AllReadOnly";
    let empty = "/Script/Fixture.Empty";
    let complete = "/Script/Fixture.Complete";
    let source = generate_types(vec![
        class(
            "UWriteFixture",
            "/Script/Fixture.WriteFixture",
            vec![
                property("Partial", struct_type(partial)),
                property("Blocked", struct_type(blocked)),
                property("AllReadOnly", struct_type(all_read_only)),
                property("Empty", struct_type(empty)),
                property("Complete", struct_type(complete)),
                property("ArrayOk", array_type(struct_type(complete))),
                property("ArrayPartial", array_type(struct_type(partial))),
                property("OptionalOk", optional_type(struct_type(complete))),
                property("OptionalPartial", optional_type(struct_type(partial))),
                property("MapOk", map_type(scalar("Int32"), struct_type(complete))),
                property("MapPartial", map_type(scalar("Int32"), struct_type(partial))),
                property("MapBlocked", map_type(scalar("Int32"), struct_type(blocked))),
                property("NestedOk", array_type(array_type(struct_type(complete)))),
                property("NestedPartial", array_type(array_type(struct_type(partial)))),
            ],
            Vec::new(),
        ),
        structure(
            "FPartial",
            partial,
            vec![
                read_only_field("ReadOnlyValue", scalar("Int32")),
                field("WritableValue", scalar("Int32")),
            ],
        ),
        structure(
            "FBlocked",
            blocked,
            vec![
                field("OtherwiseWritable", scalar("Int32")),
                common::no_replacement_field("NativeSetter", scalar("Int32")),
            ],
        ),
        structure("FAllReadOnly", all_read_only, vec![read_only_field("Count", scalar("Int32"))]),
        structure("FEmpty", empty, Vec::new()),
        structure("FComplete", complete, vec![field("CompleteValue", scalar("Int32"))]),
    ]);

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
    let kind = "/Script/Fixture.Kind";
    let state = "/Script/Fixture.State";
    let mut source = generate_types(vec![
        class(
            "UEnumReadFixture",
            "/Script/Fixture.EnumReadFixture",
            vec![
                property("Kind", enum_type(kind, "UInt8", false)),
                property("Kinds", array_type(enum_type(kind, "UInt8", false))),
                property("MaybeKind", optional_type(enum_type(kind, "UInt8", false))),
                property("State", struct_type(state)),
                property("Count", scalar("Int32")),
            ],
            Vec::new(),
        ),
        structure("FState", state, vec![field("Kind", enum_type(kind, "UInt8", false))]),
        enumeration("EKind", kind, "UInt8", false, vec![variant("Zero", 0), variant("One", 1)]),
    ]);

    for method in ["kind", "kinds", "maybe_kind", "state"] {
        assert!(
            source.contains(&format!("pub fn {method}(&self) -> Option<")),
            "missing checked {method}"
        );
        let (_, rest) = source.split_once(&format!("pub fn {method}(&self)")).expect("getter");
        let (body, _) = rest.split_once("\n    }\n").expect("getter body");
        assert!(body.contains(&format!("self.try_get_{method}()")), "unchecked {method}");
        assert!(!body.contains("Path::new"), "legacy path in {method}");
    }
    assert!(source.contains("pub fn count(&self) -> i32"));
    assert!(source.contains("Some(Self::from_raw(bits as u8))"));
    assert!(source.contains("try_get_element_bits_path("));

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
    let point = "/Script/RurealFixture.Point";
    let actor = "/Script/Engine.Actor";
    let restricted = || capabilities(false, false, false, "Regular");
    let mut source = generate_with_external(
        vec![
            class(
                "UCompileFixture",
                "/Script/RurealFixture.CompileFixture",
                Vec::new(),
                vec![
                    ordinary_function(
                        "Scalars",
                        vec![
                            param("I", scalar("Int32"), "in"),
                            param("W", scalar("UInt64"), "in"),
                            param("B", scalar("Bool"), "in"),
                            param("S", string("FString"), "in"),
                            param("Utf8", string("Utf8String"), "in"),
                        ],
                        None,
                    ),
                    function_with(
                        "UnsupportedStruct",
                        FUNC_NATIVE,
                        restricted(),
                        vec![param("V", unsupported_type("unsupported_property"), "in")],
                        None,
                        json!({}),
                    ),
                    ordinary_function("Returns", Vec::new(), Some(scalar("Int64"))),
                    ordinary_function(
                        "Containers",
                        vec![
                            param("Values", array_type(scalar("Int32")), "in"),
                            param("Names", map_type(string("FString"), string("Name")), "in"),
                            param("Tags", set_type(string("FString")), "in"),
                        ],
                        None,
                    ),
                    ordinary_function(
                        "References",
                        vec![
                            param("Input", object_type("Object", None), "in"),
                            param("ConstRef", object_type("Interface", None), "const_ref"),
                        ],
                        None,
                    ),
                    function_with(
                        "AnsiLabels",
                        FUNC_NATIVE,
                        restricted(),
                        vec![param("Labels", array_type(string("Ansi")), "in")],
                        None,
                        json!({}),
                    ),
                    function_with(
                        "VerseType",
                        FUNC_NATIVE,
                        restricted(),
                        Vec::new(),
                        Some(unsupported_type("unsupported_property")),
                        json!({}),
                    ),
                    ordinary_function(
                        "ObjectArray",
                        Vec::new(),
                        Some(array_type(object_type_path(Some(actor)))),
                    ),
                    ordinary_function(
                        "NameKey",
                        vec![param("Lookup", map_type(string("Name"), scalar("Int32")), "in")],
                        None,
                    ),
                    ordinary_function("NameSet", Vec::new(), Some(set_type(string("Name")))),
                    static_function("Static", Vec::new(), Some(scalar("Int64"))),
                ],
            ),
            structure_with_alignment(
                "FPoint",
                point,
                16,
                vec![field("X", scalar("Double")), field("Y", scalar("Double"))],
            ),
        ],
        vec![external_type("Class", actor)],
    );
    assert!(source.contains("#[repr(C, align(16))]"));
    assert!(source.contains("pub fn scalars("));
    assert!(source.contains("pub fn try_scalars("));
    assert!(source.contains("pub fn containers("));
    assert!(source.contains("pub fn try_containers("));
    assert!(source.contains("ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Uint64)"));
    assert!(source.contains("StringEncoding::FString"));
    assert!(source.contains("StringEncoding::Utf8"));
    assert!(source.contains("frame.write_str_arg(3, s)?;"));
    assert!(source.contains("frame.write_str_arg(4, utf8)?;"));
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
    let (_, rest) = source.split_once("pub fn try_containers(").expect("typed container method");
    let (body, _) = rest.split_once("\n    }\n").expect("container method body");
    assert!(body.contains("TypedCallFrame::begin(&layout, plan)?;"));
    assert!(body.contains("frame.write_arg(0, &values)?;"));
    assert!(body.contains("frame.write_arg(1, &names)?;"));
    assert!(body.contains("frame.write_arg(2, &tags)?;"));
    assert!(body.contains("frame.invoke_instance(self.raw())?;"));
    assert!(!source.contains("call.add_param_map_value("));
    assert!(!source.contains("call.add_param_set_value("));
    assert!(!body.contains("OwnedScriptValue"));
    assert!(!body.contains("ToOwnedScriptValue"));
    assert!(!body.contains("Path::new"));
    source.push_str(
        "\nconst _: fn(&UCompileFixture, rureal_core::RsArray<i32>, rureal_core::RsMap<String, String>, rureal_core::RsSet<String>)\n\
             -> Option<()> = UCompileFixture::containers;\n",
    );
    compile_module(&source).expect("basic generated module compiles");
}

#[test]
fn byte_backed_enum_call_slot_uses_byte_codec() {
    let object_type_query = "/Script/Engine.EObjectTypeQuery";
    let mut source = generate_types(vec![
        class(
            "URadialForceComponent",
            "/Script/Engine.RadialForceComponent",
            Vec::new(),
            vec![
                ordinary_function(
                    "AddObjectTypeToAffect",
                    vec![param("ObjectType", scalar("UInt8"), "in")],
                    None,
                ),
                ordinary_function(
                    "EchoEnum",
                    vec![param("Value", enum_type(object_type_query, "Int32", false), "in")],
                    Some(enum_type(object_type_query, "Int32", false)),
                ),
                ordinary_function(
                    "EnumArray",
                    vec![param(
                        "Values",
                        array_type(enum_type(object_type_query, "Int32", false)),
                        "in",
                    )],
                    None,
                ),
            ],
        ),
        enumeration(
            "EObjectTypeQuery",
            object_type_query,
            "Int32",
            false,
            vec![variant("ObjectTypeQuery1", 0)],
        ),
    ]);
    source.push_str(
        "\nconst _: fn(&URadialForceComponent, u8) -> Option<()> = URadialForceComponent::add_object_type_to_affect;\n\
         const _: fn(&URadialForceComponent, EObjectTypeQuery) -> Option<EObjectTypeQuery> = URadialForceComponent::echo_enum;\n",
    );
    let (_, body) =
        source.split_once("pub fn try_add_object_type_to_affect(").expect("byte wrapper");
    let (body, _) = body.split_once("\n    }\n").expect("byte wrapper body");
    assert!(body.contains("frame.write_arg(0, &object_type)?;"));
    assert!(!body.contains("write_i32"));
    assert!(source.contains("ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Uint8)"));
    assert!(source.contains("pub struct EObjectTypeQuery(pub i32);"));
    assert!(source.contains(
        "ScriptShape::enumeration(\"/Script/Engine.EObjectTypeQuery\", rureal_core::script::types::ScalarKind::Int32, false)"
    ));
    assert!(source.contains("rureal_core::script::types::write_enum_host_slot("));
    assert!(!source.contains("\"EnumArray\""));
    compile_module(&source).expect("byte-backed enum call fixture compiles");
}

/// Existing method names must not collide with allocator suffixes or helpers.
#[test]
fn colliding_names_generated_module_compiles() {
    let mut source = generate_types(vec![class(
        "UTest_Sub",
        "/Script/RurealFixture.Test_Sub",
        vec![
            property("Items", array_type(scalar("Int32"))),
            property("TrySetItems", scalar("Int32")),
        ],
        vec![
            ordinary_function(
                "Get",
                vec![
                    param("Layout", scalar("Int32"), "in"),
                    param("Call", scalar("Int32"), "in"),
                    param("Ok", array_type(scalar("Int32")), "in"),
                ],
                None,
            ),
            ordinary_function("Raw", Vec::new(), None),
            ordinary_function("FromObject", Vec::new(), None),
            ordinary_function("Sub_Get", Vec::new(), None),
            ordinary_function("Try_Set_Items", Vec::new(), None),
        ],
    )]);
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
    let map = || map_type(scalar("Int32"), string("FString"));
    let mut source = generate_types(vec![class(
        "UMapDelegateFixture",
        "/Script/RurealFixture.MapDelegateFixture",
        vec![delegate_property(
            "OnMap",
            "Single",
            vec![
                param("Input", map(), "const_ref"),
                param("InOut", map(), "inout"),
                param("Output", map(), "out"),
            ],
            Some(map()),
        )],
        Vec::new(),
    )]);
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
    let array = || array_type(string("FString"));
    let set = || set_type(scalar("Int32"));
    let optional = || optional_type(scalar("Int32"));
    let single_cast = |name: &str, ty: Value| {
        delegate_property(
            name,
            "Single",
            vec![
                param("Value", ty.clone(), "in"),
                param("Borrowed", ty.clone(), "const_ref"),
                param("Output", ty.clone(), "out"),
                param("Updated", ty.clone(), "inout"),
            ],
            Some(ty.clone()),
        )
    };

    let mut source = generate_types(vec![
        class(
            "USequenceDelegateFixture",
            "/Script/RurealFixture.SequenceDelegateFixture",
            vec![
                single_cast("OnArray", array()),
                single_cast("OnSet", set()),
                delegate_property(
                    "OnListened",
                    "Multicast",
                    vec![param("Values", array(), "const_ref"), param("Tags", set(), "in")],
                    None,
                ),
                delegate_property(
                    "OnSparse",
                    "Sparse",
                    vec![param("Values", array(), "in"), param("Tags", set(), "const_ref")],
                    None,
                ),
                delegate_property(
                    "OptionalInput",
                    "Single",
                    vec![param("Value", optional(), "in")],
                    None,
                ),
                delegate_property(
                    "OptionalReturn",
                    "Single",
                    vec![param("Value", array(), "in")],
                    Some(optional_type(array())),
                ),
                delegate_property(
                    "OptionalSetElement",
                    "Single",
                    vec![param("Value", optional_type(set()), "inout")],
                    None,
                ),
                delegate_property(
                    "StringSetReturn",
                    "Single",
                    Vec::new(),
                    Some(set_type(string("FString"))),
                ),
                delegate_property(
                    "MulticastSetOut",
                    "Multicast",
                    vec![param("Value", set(), "out")],
                    None,
                ),
                delegate_property("SparseSetReturn", "Sparse", Vec::new(), Some(set())),
            ],
            Vec::new(),
        ),
        enumeration(
            "EUnused",
            "/Script/RurealFixture.Unused",
            "UInt8",
            false,
            vec![variant("Zero", 0)],
        ),
    ]);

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
    let target = "/Script/RurealFixture.RefTarget";
    let interface_path = "/Script/RurealFixture.RefInterface";
    let object_ty = object_type_path(Some(target));
    let class_ty = class_type(target);
    let interface_ty = interface_type(interface_path);

    let mut single_params = Vec::new();
    for (prefix, ty) in [("Object", &object_ty), ("Class", &class_ty), ("Interface", &interface_ty)]
    {
        for (suffix, direction) in
            [("In", "in"), ("Const", "const_ref"), ("InOut", "inout"), ("Out", "out")]
        {
            single_params.push(param(&format!("{prefix}{suffix}"), ty.clone(), direction));
        }
    }

    let input_params = || {
        vec![
            param("ObjectIn", object_ty.clone(), "in"),
            param("ObjectConst", object_ty.clone(), "const_ref"),
            param("ClassIn", class_ty.clone(), "in"),
            param("ClassConst", class_ty.clone(), "const_ref"),
            param("InterfaceIn", interface_ty.clone(), "in"),
            param("InterfaceConst", interface_ty.clone(), "const_ref"),
        ]
    };

    let mut source = generate_types(vec![
        class("URefTarget", target, Vec::new(), Vec::new()),
        interface("URefInterface", interface_path, Vec::new()),
        class(
            "UReferenceDelegateFixture",
            "/Script/RurealFixture.ReferenceDelegateFixture",
            vec![
                delegate_property("OnSingle", "Single", single_params, None),
                delegate_property("OnListened", "Multicast", input_params(), None),
                delegate_property("OnSparse", "Sparse", input_params(), None),
                delegate_property(
                    "OnMulticastOut",
                    "Multicast",
                    vec![param("Result", object_ty.clone(), "out")],
                    None,
                ),
                delegate_property(
                    "OnSparseInOut",
                    "Sparse",
                    vec![param("Result", interface_ty.clone(), "inout")],
                    None,
                ),
                delegate_property(
                    "OnReferenceReturn",
                    "Single",
                    vec![param("Value", object_ty.clone(), "in")],
                    Some(object_ty.clone()),
                ),
                delegate_property(
                    "OnReferenceArray",
                    "Single",
                    vec![param("Values", array_type(object_ty.clone()), "in")],
                    None,
                ),
            ],
            Vec::new(),
        ),
    ]);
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
            flat_source.contains(&format!("try_out_reference({index}")),
            "missing out reference {index}"
        );
    }
    let out_reference_count = source.matches(".try_out_reference(").count();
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
    let map = || map_type(scalar("Int32"), string("FString"));
    let input_params = || vec![param("Input", map(), "in"), param("Borrowed", map(), "const_ref")];

    let mut source = generate_types(vec![class(
        "UMapListenerFixture",
        "/Script/RurealFixture.MapListenerFixture",
        vec![
            delegate_property("OnListened", "Multicast", input_params(), None),
            delegate_property("OnSparse", "Sparse", input_params(), None),
            delegate_property("OnSingle", "Single", vec![param("Input", map(), "in")], Some(map())),
            delegate_property(
                "OnMulticastOut",
                "Multicast",
                vec![param("Output", map(), "out")],
                None,
            ),
            delegate_property(
                "OnSparseInOut",
                "Sparse",
                vec![param("Updated", map(), "inout")],
                None,
            ),
            delegate_property("OnMulticastReturn", "Multicast", Vec::new(), Some(map())),
        ],
        Vec::new(),
    )]);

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

/// v3 enums, flags, properties, nested containers, delegates, defaults, typed
/// references and same-name types all render into a compiling module.
#[test]
fn extended_schema_generated_module_compiles() {
    let kind_path = "/Script/RurealFixture.EKind";
    let flag_path = "/Script/RurealFixture.EFlag";
    let point_path = "/Script/RurealFixture.Point";
    let actor_path = "/Script/Engine.Actor";
    let base_path = "/Script/RurealFixture.FixtureBase";
    let fixture_path = "/Script/RurealFixture.Fixture";
    let interface_path = "/Script/RurealFixture.FixInterface";
    let shadow_path = "/Script/RurealFixture.UFixtureShadow";
    let other_shadow_path = "/Script/RurealFixtureOther.UFixtureShadow";

    let kind_ty = || enum_type(kind_path, "Int32", false);
    let flag_ty = || enum_type(flag_path, "UInt8", true);
    let point_ty = || struct_type(point_path);
    let actor_ty = || object_type_path(Some(actor_path));

    let mut source = generate_types(vec![
        class("AActor", actor_path, Vec::new(), Vec::new()),
        interface("UFixInterface", interface_path, Vec::new()),
        class(
            "UFixtureBase",
            base_path,
            vec![
                property_with_metadata(
                    property("bIsActive", scalar("Bool")),
                    json!({"ScriptName": "IsActive"}),
                ),
                property_with_default(
                    property("Score", scalar("Double")),
                    json!({"kind": "Float", "value": 1.5}),
                ),
            ],
            vec![function_with(
                "BaseProbe",
                FUNC_EVENT,
                capabilities(true, true, false, "Regular"),
                vec![param("Value", scalar("Int32"), "const_ref")],
                None,
                json!({}),
            )],
        ),
        class_with_interfaces(
            class_with_super(
                class(
                    "UFixture",
                    fixture_path,
                    vec![
                        property_with_default(
                            property("Health", scalar("Double")),
                            json!({"kind": "Float", "value": 100.0}),
                        ),
                        read_only_property("Id", scalar("Int32")),
                        property("Kind", kind_ty()),
                        property("Flags", flag_ty()),
                        property("Owner", actor_ty()),
                        property("WeakOwner", weak_object_type(actor_path)),
                        property("LazyOwner", lazy_object_type(actor_path)),
                        read_only_property("SoftOwner", soft_object_type(actor_path)),
                        property("Face", interface_type(interface_path)),
                        property("Point", point_ty()),
                        property("Grid", array_type(array_type(scalar("Int32")))),
                        property("ByFlag", map_type(string("FString"), flag_ty())),
                        property("Tags", set_type(string("Name"))),
                        property("Alias", optional_type(string("Name"))),
                        property("Points", map_type(kind_ty(), point_ty())),
                        property("Actors", set_type(actor_ty())),
                        property(
                            "Faces",
                            array_type(optional_type(interface_type(interface_path))),
                        ),
                        property("Selected", field_path_type()),
                        delegate_property(
                            "OnPing",
                            "Multicast",
                            vec![param("Value", scalar("Int32"), "in")],
                            None,
                        ),
                        delegate_property(
                            "OnSingle",
                            "Single",
                            vec![
                                param("Label", string("FString"), "in"),
                                param("Result", scalar("Int32"), "out"),
                            ],
                            Some(scalar("Int32")),
                        ),
                        delegate_property(
                            "OnSparse",
                            "Sparse",
                            vec![param("Value", scalar("Int32"), "in")],
                            None,
                        ),
                        property("FloatKeys", map_type(scalar("Float"), scalar("Int32"))),
                    ],
                    vec![
                        ordinary_function_with_metadata(
                            "Probe",
                            vec![
                                param("Kind", kind_ty(), "in"),
                                param("Flags", array_type(scalar("Int32")), "inout"),
                                param("Lookup", map_type(string("FString"), string("Name")), "out"),
                                param("Unique", set_type(string("FString")), "in"),
                            ],
                            Some(array_type(string("FString"))),
                            json!({"ScriptName": "DoProbe"}),
                        ),
                        ordinary_function(
                            "Directions",
                            vec![
                                param("Input", scalar("Int32"), "const_ref"),
                                param("InOut", scalar("Int32"), "inout"),
                                param("Output", scalar("Double"), "out"),
                            ],
                            Some(scalar("Bool")),
                        ),
                        ordinary_function(
                            "WithDefaults",
                            vec![
                                param("Count", scalar("Int32"), "in"),
                                param_with_default(
                                    "Scale",
                                    scalar("Float"),
                                    "in",
                                    json!({"kind": "Float", "value": 2.5}),
                                ),
                                param_with_default(
                                    "Label",
                                    string("FString"),
                                    "in",
                                    json!({"kind": "String", "value": "hello"}),
                                ),
                            ],
                            Some(scalar("Bool")),
                        ),
                        static_function("StaticProbe", Vec::new(), Some(scalar("Int64"))),
                        function_with(
                            "CdoProbe",
                            FUNC_NATIVE | common::FUNC_STATIC,
                            capabilities(true, false, false, "Regular"),
                            vec![
                                param("Opaque", string("FString"), "in"),
                                param_with_default(
                                    "TooWide",
                                    scalar("Int16"),
                                    "in",
                                    json!({"kind": "Integer", "value": 32768}),
                                ),
                                param_with_default(
                                    "Wide",
                                    scalar("UInt64"),
                                    "const_ref",
                                    json!({"kind": "Unsigned", "value": 18446744073709551615u64}),
                                ),
                            ],
                            None,
                            json!({"CPP_Default_Opaque": "TEXT(\"hi\")"}),
                        ),
                        function_with(
                            "NativeOnly",
                            0,
                            capabilities(false, false, false, "Regular"),
                            Vec::new(),
                            None,
                            json!({}),
                        ),
                        function_with(
                            "ServerRpc",
                            0,
                            capabilities(true, false, true, "Regular"),
                            Vec::new(),
                            None,
                            json!({}),
                        ),
                        function_with(
                            "LocalRpc",
                            0,
                            capabilities(true, false, true, "Regular"),
                            Vec::new(),
                            None,
                            json!({}),
                        ),
                        function_with(
                            "NativeRpc",
                            FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER,
                            capabilities(true, false, true, "Regular"),
                            vec![param("Value", scalar("Int32"), "in")],
                            None,
                            json!({}),
                        ),
                        function_with(
                            "FlaggedRpc",
                            FUNC_NET,
                            capabilities(true, false, false, "Regular"),
                            Vec::new(),
                            None,
                            json!({}),
                        ),
                        function_with(
                            "MarkedThunk",
                            0,
                            capabilities(false, false, false, "CustomThunk"),
                            vec![param("Fake", scalar("Int32"), "in")],
                            None,
                            json!({}),
                        ),
                        function_with(
                            "WildcardPin",
                            0,
                            capabilities(true, false, false, "Regular"),
                            vec![param("Fake", scalar("Int32"), "in")],
                            None,
                            json!({"CustomStructureParam": "Fake"}),
                        ),
                        ordinary_function(
                            "TakePoint",
                            vec![
                                param("Point", point_ty(), "in"),
                                param_with_default(
                                    "Scale",
                                    scalar("Int32"),
                                    "in",
                                    json!({"kind": "Integer", "value": 2}),
                                ),
                            ],
                            Some(point_ty()),
                        ),
                        ordinary_function(
                            "UpdatePoint",
                            vec![
                                param("Point", point_ty(), "inout"),
                                param("Output", point_ty(), "out"),
                            ],
                            None,
                        ),
                        static_function(
                            "ReadPoint",
                            vec![param_with_default(
                                "Index",
                                scalar("Int32"),
                                "in",
                                json!({"kind": "Integer", "value": 0}),
                            )],
                            Some(point_ty()),
                        ),
                    ],
                ),
                base_path,
            ),
            &[interface_path],
        ),
        class(
            "UFixtureShadow",
            shadow_path,
            vec![property("Probe", scalar("Double"))],
            vec![ordinary_function("Probe", Vec::new(), None)],
        ),
        class("UFixtureShadow", other_shadow_path, Vec::new(), Vec::new()),
        class(
            "UShadowUser",
            "/Script/RurealFixture.ShadowUser",
            Vec::new(),
            vec![ordinary_function(
                "UseShadow",
                vec![param("Value", object_type_path(Some(other_shadow_path)), "in")],
                None,
            )],
        ),
        structure(
            "FPoint",
            point_path,
            vec![
                field("X", scalar("Double")),
                field("Y", scalar("Double")),
                field("Kind", kind_ty()),
            ],
        ),
        enumeration(
            "EKind",
            kind_path,
            "Int32",
            false,
            vec![variant("First", 0), variant("Second", 2)],
        ),
        enumeration(
            "EFlag",
            flag_path,
            "UInt8",
            true,
            vec![variant("None", 0), variant("One", 1), variant("Two", 2), variant("High", 128)],
        ),
    ]);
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
        assert!(
            value_impl.contains("rureal_core::handle::encode_leaf_value(encoder, self)"),
            "missing leaf encoder for {wrapper}"
        );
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
        .find("let delegate_out = frame.try_out_i32(1 as i32)?;")
        .expect("delegate out value is decoded into a local");
    let return_read = source
        .find("let delegate_result = frame.try_return_i32()?;")
        .expect("delegate return value is decoded into a local");
    let output_commit =
        source.find("*result = delegate_out;").expect("decoded delegate out value is committed");
    assert!(output_read < return_read && return_read < output_commit);
    assert!(source.contains("pub fn bind_on_sparse("));
    assert!(source.contains("pub fn broadcast_on_sparse("));
    assert!(source.contains("frame.invoke_event(self.raw())?;"));
    assert!(source.contains("pub fn native_rpc(&self, value: i32)"));
    assert!(source.contains("frame.invoke_rpc(self.raw())?;"));
    assert!(source.contains("pub fn with_defaults_with_defaults(&self, count: i32)"));
    assert!(source.contains("pub fn cdo_probe_with_defaults(opaque: &str, too_wide: i16)"));
    assert!(source.contains("Self::try_cdo_probe(opaque, too_wide, &18446744073709551615_u64)"));
    let (_, directions_rest) =
        source.split_once("pub fn try_directions(").expect("typed directions method");
    let (directions_body, _) =
        directions_rest.split_once("\n    }\n").expect("typed directions body");
    assert!(directions_body.contains("frame.write_arg(0, input)?;"));
    assert!(directions_body.contains("frame.write_arg(1, &*in_out)?;"));
    assert!(!directions_body.contains("frame.write_arg(2,"));
    assert!(!directions_body.contains("*input = "));
    assert!(directions_body.contains("let in_out_out: i32 = frame.read_out(1)?;"));
    assert!(directions_body.contains("let output_out: f64 = frame.read_out(2)?;"));
    assert!(directions_body.contains("*in_out = in_out_out;"));
    assert!(directions_body.contains("*output = output_out;"));
    assert!(directions_body.contains("let call_result: bool = frame.read_return()?;"));
    assert!(source.contains("CPP_Default \"TEXT"));
    for skipped in
        ["NativeOnly", "ServerRpc", "LocalRpc", "FlaggedRpc", "MarkedThunk", "WildcardPin"]
    {
        assert!(!source.contains(skipped), "unexpected layout lookup for {skipped}");
    }
    assert!(source.contains("pub struct UFixtureShadow_2"));
    assert!(source.contains("\"UseShadow\""));
    assert!(source.contains(
        "rureal_core::script::types::write_object_host_slot(call, offset, ffi.raw(), shape)"
    ));
    assert!(!source.contains("call.param_map_key_string("));
    assert!(!source.contains("call.param_map_value_string("));
    assert!(!source.contains("call.return_array_string("));
    assert!(source.contains("rureal_core::script::types::ScriptShape::map("));
    assert!(source.contains("rureal_core::script::types::ScriptShape::array("));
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
        "unsafe{rureal_core::script::types::write_struct_host_slot(call,offset,shape,&ffi)}"
    )));
    assert!(
        compact.contains(
            "rureal_core::script::types::read_struct_host_slot::<Self>(call,offset,shape)"
        )
    );
    assert!(!compact.contains("call.write_struct_verified"));
    assert!(source.contains("frame.write_arg(0, &point)?;"));
    assert!(source.contains("frame.ensure_return_readable()?;"));
    assert!(source.contains("unsafe { self.try_take_point(point, 2_i32) }"));
    assert!(source.contains("unsafe { Self::try_read_point(0_i32) }"));
    assert!(source.contains("assert_struct_field_offset("));
    assert!(source.contains("core::mem::offset_of!(FPoint, x)"));
    assert!(source.contains("assert_struct_alignment(\"/Script/RurealFixture.Point\""));
    assert!(source.contains("pub fn lazy_owner"));
}
