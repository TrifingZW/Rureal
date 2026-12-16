//! 渲染层回归测试：命名、属性、枚举、容器、委托与入口。

use super::*;
use crate::model::{EnumUnderlying, EnumVariant, FUNC_NET_VALIDATE};

fn class(name: &str, path: &str) -> ClassDef {
    ClassDef {
        name: name.to_string(),
        path: path.to_string(),
        module: path
            .strip_prefix("/Script/")
            .and_then(|rest| rest.split_once('.'))
            .map(|(module, _)| module.to_string())
            .unwrap_or_default(),
        rust_name: None,
        super_path: None,
        interfaces: Vec::new(),
        is_interface: false,
        functions: Vec::new(),
        properties: Vec::new(),
        flags: 0,
        metadata: BTreeMap::new(),
    }
}

fn function(name: &str, kind: FunctionKind, params: Vec<ParamDef>) -> FunctionDef {
    FunctionDef {
        name: name.to_string(),
        rust_name: None,
        kind,
        callspace: CallSpace::Local,
        flags: 0,
        params,
        output: None,
        metadata: BTreeMap::new(),
    }
}

fn param(name: &str, ty: TypeRef, direction: ParamDirection) -> ParamDef {
    ParamDef {
        name: name.to_string(),
        rust_name: None,
        ty,
        direction,
        uht_out: direction.reads_output(),
        default: None,
        metadata: BTreeMap::new(),
    }
}

fn property(name: &str, ty: TypeRef) -> PropertyDef {
    PropertyDef {
        name: name.to_string(),
        rust_name: None,
        ty,
        flags: 0,
        read_only: false,
        property_replacement_unsupported: false,
        getter: None,
        setter: None,
        delegate_signature: None,
        default: None,
        metadata: BTreeMap::new(),
    }
}

fn structure(name: &str, path: &str, fields: Vec<(&str, TypeRef)>) -> StructDef {
    StructDef {
        name: name.to_string(),
        path: path.to_string(),
        module: "Test".to_string(),
        rust_name: None,
        fields: fields
            .into_iter()
            .map(|(name, ty)| crate::model::StructFieldDef {
                name: name.to_string(),
                ty,
                read_only: false,
                property_replacement_unsupported: false,
            })
            .collect(),
        alignment: None,
        metadata: BTreeMap::new(),
    }
}

fn enumeration(name: &str, path: &str, underlying: EnumUnderlying, flags: bool) -> EnumDef {
    EnumDef {
        name: name.to_string(),
        path: path.to_string(),
        module: "Test".to_string(),
        rust_name: None,
        underlying,
        is_flags: flags,
        variants: vec![
            EnumVariant {
                name: "None".to_string(),
                value: 0,
            },
            EnumVariant {
                name: "First".to_string(),
                value: 1,
            },
        ],
        metadata: BTreeMap::new(),
    }
}

fn empty_context() -> TypeContext<'static> {
    TypeContext {
        names: TypeNames::build(&[], &[], &[]),
        enums: EnumIndex::new(&[]),
        structs: StructIndex::new(&[]),
        classes: ClassIndex::new(&[]),
    }
}

#[test]
fn renders_uint32_properties_and_call_frames() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![property("Count", TypeRef::Uint32)];
    fixture.functions = vec![FunctionDef {
        params: vec![param("Value", TypeRef::Uint32, ParamDirection::In)],
        output: Some(TypeRef::Uint32),
        ..function("Echo", FunctionKind::Normal, Vec::new())
    }];
    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    assert!(generated.contains("pub fn count(&self) -> u32"));
    assert!(generated.contains("pub fn set_count(&self, value: u32)"));
    assert!(generated.contains("value: u32"));
    assert!(generated.contains("call.write_u32("));
    assert!(generated.contains("call.read_u32("));
}

#[test]
fn renders_engine_enums_as_unknown_preserving_newtypes() {
    let mut engine_flags = enumeration("EFlag", "/Script/Test.EFlag", EnumUnderlying::Uint8, true);
    engine_flags.variants.push(EnumVariant {
        name: "High".to_string(),
        value: 255,
    });
    let generated = render(&[], &[], &[engine_flags]).expect("render succeeds");
    assert!(generated.contains("#[repr(transparent)]"));
    assert!(generated.contains("pub struct EFlag(pub u8);"));
    assert!(generated.contains("pub const fn from_raw(raw: u8) -> Self"));
    assert!(generated.contains("pub const fn raw(self) -> u8"));
    assert!(generated.contains("pub const First: Self = Self(1);"));
    assert!(generated.contains("pub const High: Self = Self(255);"));
    assert!(generated.contains("pub const fn contains(self, other: Self) -> bool"));
    assert!(generated.contains("impl rureal_core::script::value::RurealValue for EFlag"));
    assert!(generated.contains("impl rureal_core::script::container::RurealKey for EFlag"));
    assert!(generated.contains("fn try_read_property("));
    assert!(generated.contains("rureal_core::script::access::try_get_element_bits("));
    assert!(generated.contains("Some(Self::from_raw(bits as u8))"));
    let (_, checked) = generated.split_once("fn try_read_property(").expect("checked enum read");
    let (checked, _) = checked.split_once("fn write_property(").expect("checked enum read body");
    assert!(!checked.contains("is_known"), "open enums must not reject unknown raw values");
    assert!(!generated.contains("pub enum EFlag"));
}

#[test]
fn renders_property_accessors_and_respects_read_only() {
    let mut visible = property("Health", TypeRef::Double);
    visible.metadata.insert("ScriptName".to_string(), "MaxHealth".to_string());
    let mut read_only = property("Owner", TypeRef::SoftObject(TypeName::from_short("AActor")));
    read_only.flags = crate::model::PROPERTY_BLUEPRINT_READ_ONLY;
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![visible, read_only];

    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    assert!(generated.contains("pub fn max_health(&self) -> f64"));
    assert!(generated.contains("pub fn set_max_health(&self, value: f64)"));
    assert!(generated.contains("Path::new(\"Health\")"));
    assert!(generated.contains("pub fn owner(&self) -> rureal_core::SoftObjectPtr"));
    assert!(!generated.contains("pub fn set_owner("));
}

#[test]
fn omits_only_unsupported_property_directions() {
    let mut computed = property("Computed", TypeRef::Int32);
    computed.getter = Some("ReadComputed".into());
    computed.read_only = true;
    let mut clamped = property("Clamped", TypeRef::Int32);
    clamped.metadata.insert("BlueprintSetter".into(), "WriteClamped".into());
    let mut mirrored = property("Mirrored", TypeRef::Int32);
    mirrored.metadata.insert("BlueprintGetter".into(), "ReadMirrored".into());
    let mut hidden = property("Hidden", TypeRef::Int32);
    hidden.getter = Some("ReadHidden".into());
    hidden.setter = Some("WriteHidden".into());
    let base = TypeName::from_short("AActor");
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![
        computed,
        clamped,
        mirrored,
        hidden,
        property("Field", TypeRef::FieldPath),
        property("Assets", TypeRef::Array(Box::new(TypeRef::SoftClass(base.clone())))),
        property("Target", TypeRef::WeakObject(base)),
    ];

    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    for method in ["clamped", "set_mirrored", "field", "assets", "target", "set_target"] {
        assert!(generated.contains(&format!("pub fn {method}(")), "missing {method}");
    }
    for method in [
        "computed",
        "set_computed",
        "set_clamped",
        "mirrored",
        "hidden",
        "set_hidden",
        "set_field",
        "set_assets",
    ] {
        assert!(!generated.contains(&format!("pub fn {method}(")), "unexpected {method}");
    }
    assert!(!generated.contains("Path::new(\"Hidden\")"));
}

#[test]
fn renders_nested_container_properties() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![
        property("Grid", TypeRef::Array(Box::new(TypeRef::Array(Box::new(TypeRef::Int32))))),
        property(
            "ByFlag",
            TypeRef::Map(
                Box::new(TypeRef::String),
                Box::new(TypeRef::Enum(TypeName::from_short("EFlag"))),
            ),
        ),
        property("Tags", TypeRef::Set(Box::new(TypeRef::Name))),
        property("Alias", TypeRef::Optional(Box::new(TypeRef::Name))),
    ];
    let generated = render(
        &[fixture],
        &[],
        &[enumeration("EFlag", "/Script/Test.EFlag", EnumUnderlying::Int32, false)],
    )
    .expect("render succeeds");
    assert!(
        generated.contains("pub fn grid(&self) -> rureal_core::RsArray<rureal_core::RsArray<i32>>")
    );
    assert!(
        generated.contains("pub fn by_flag(&self) -> Option<rureal_core::RsMap<String, EFlag>>")
    );
    assert!(generated.contains("pub fn tags(&self) -> rureal_core::RsSet<rureal_core::FName>"));
    assert!(generated.contains("pub fn alias(&self) -> Option<rureal_core::FName>"));
    for property in ["grid", "by_flag", "tags", "alias"] {
        assert!(generated.contains(&format!("pub fn try_set_{property}(")));
        assert!(generated.contains(&format!("if !self.try_set_{property}(value)")));
    }
    let (_, enum_getter) = generated.split_once("pub fn by_flag(&self)").expect("enum map getter");
    let (body, _) = enum_getter.split_once("\n    }\n").expect("enum map getter body");
    assert!(body.contains("::try_read_property("));
    assert!(!body.contains("::read_property("));
    assert_eq!(generated.matches("::try_write_property(&value,").count(), 4);
    assert!(!generated.contains("::write_property(&value,"));
    assert!(generated.contains("rureal_core::log_warn(&format!(\"ReplacePathValue failed"));
}

#[test]
fn atomic_setters_respect_existing_accessor_and_type_limits() {
    let array = TypeRef::Array(Box::new(TypeRef::Int32));
    let mut read_only = property("ReadOnlyItems", array.clone());
    read_only.read_only = true;
    let mut native_getter = property("WithNativeGetter", array.clone());
    native_getter.getter = Some("ReadItems".into());
    let mut native_setter = property("WithNativeSetter", array);
    native_setter.setter = Some("WriteItems".into());
    native_setter.property_replacement_unsupported = true;
    assert_eq!(
        property_write_rejection(&native_setter, true, &empty_context()),
        Some("property-named-setter")
    );
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![
        read_only,
        native_getter,
        native_setter,
        property("Plane", TypeRef::Struct(TypeName::from_short("FPlane"))),
        property(
            "Planes",
            TypeRef::Array(Box::new(TypeRef::Struct(TypeName::from_short("FPlane")))),
        ),
        property(
            "Assets",
            TypeRef::Optional(Box::new(TypeRef::SoftClass(TypeName::from_short("AActor")))),
        ),
    ];
    let generated = render(
        &[fixture],
        &[structure("FPlane", "/Script/CoreUObject.Plane", vec![("X", TypeRef::Double)])],
        &[],
    )
    .expect("render succeeds");
    for method in [
        "read_only_items",
        "with_native_setter",
        "plane",
        "set_plane",
        "planes",
        "assets",
        "set_with_native_getter",
        "try_set_with_native_getter",
    ] {
        assert!(generated.contains(&format!("pub fn {method}(")), "missing {method}");
    }
    for method in [
        "with_native_getter",
        "set_read_only_items",
        "try_set_read_only_items",
        "set_with_native_setter",
        "try_set_with_native_setter",
        "try_set_plane",
        "set_planes",
        "try_set_planes",
        "set_assets",
        "try_set_assets",
    ] {
        assert!(!generated.contains(&format!("pub fn {method}(")), "unexpected {method}");
    }
    assert!(!generated.contains("impl rureal_core::script::value::RurealValue for FPlane"));
    assert!(
        generated.contains(
            "<FPlane as rureal_core::script::value::RurealValue>::write_property(&value,"
        )
    );
}

#[test]
fn hand_written_mirror_legacy_setter_requires_unrestricted_fields() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![property("Plane", TypeRef::Struct(TypeName::from_short("FPlane")))];
    let plane = structure("FPlane", "/Script/CoreUObject.Plane", vec![("X", TypeRef::Double)]);
    for (read_only, unsupported) in [(true, false), (false, true)] {
        let mut restricted = plane.clone();
        restricted.fields[0].read_only = read_only;
        restricted.fields[0].property_replacement_unsupported = unsupported;
        let generated = render(&[fixture.clone()], &[restricted], &[]).unwrap();
        assert!(generated.contains("pub fn plane("));
        assert!(!generated.contains("pub fn set_plane("));
        assert!(!generated.contains("pub fn try_set_plane("));
    }
}

#[test]
fn nested_container_replacement_depth_includes_the_struct_fields() {
    let leaf = structure("FLeaf", "/Script/Test.Leaf", vec![("Value", TypeRef::Int32)]);
    let mut at_limit = TypeRef::Struct(TypeName::from_path(&leaf.path));
    for _ in 0..MAX_REPLACEMENT_DEPTH - 2 {
        at_limit = TypeRef::Array(Box::new(at_limit));
    }
    let over_limit = TypeRef::Array(Box::new(at_limit.clone()));
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![property("AtLimit", at_limit), property("OverLimit", over_limit)];
    let generated = render(&[fixture], &[leaf], &[]).unwrap();
    assert!(generated.contains("pub fn try_set_at_limit("));
    assert!(generated.contains("pub fn over_limit("));
    assert!(!generated.contains("pub fn set_over_limit("));
    assert!(!generated.contains("pub fn try_set_over_limit("));
}

#[test]
fn by_value_struct_fields_require_recursive_mirror_layouts() {
    let leaf = structure("FLeaf", "/Script/Test.Leaf", vec![("Value", TypeRef::Int32)]);
    let nested = structure(
        "FNested",
        "/Script/Test.Nested",
        vec![("Child", TypeRef::Struct(TypeName::from_path("/Script/Test.Leaf")))],
    );
    let mut read_only_nested = structure(
        "FReadOnlyNested",
        "/Script/Test.ReadOnlyNested",
        vec![("Child", TypeRef::Struct(TypeName::from_path("/Script/Test.Leaf")))],
    );
    read_only_nested.fields[0].read_only = true;
    let generated = render(&[], &[leaf.clone(), nested, read_only_nested], &[]).unwrap();
    assert!(generated.contains("pub struct FLeaf"));
    assert!(generated.contains("pub struct FNested"));
    assert!(generated.contains("pub struct FReadOnlyNested"));
    assert!(generated.contains("pub child: FLeaf"));
}

#[test]
fn recursive_struct_layout_cycles_are_rejected() {
    let first = structure(
        "FCycleA",
        "/Script/Test.CycleA",
        vec![("Child", TypeRef::Struct(TypeName::from_path("/Script/Test.CycleB")))],
    );
    let second = structure(
        "FCycleB",
        "/Script/Test.CycleB",
        vec![("Child", TypeRef::Struct(TypeName::from_path("/Script/Test.CycleA")))],
    );
    let generated = render(&[], &[first, second], &[]).unwrap();
    assert!(!generated.contains("pub struct FCycleA"));
    assert!(!generated.contains("pub struct FCycleB"));
}

#[test]
fn atomic_setters_use_shared_kind_rules_and_negative_exporter_hint() {
    use serde_json::json;

    let mut fixture = class("UTest", "/Script/Test.UTest");
    let text = json!({"kind": "text"});
    let array = json!({"kind": "array", "inner": text});
    let map_with_text_key = json!({"kind": "map", "key": text, "value": {"kind": "int32"}});
    let cases = [
        (json!({"name": "Labels", "type": array}), "labels", true, None),
        (
            json!({"name": "ById", "type": {"kind": "map", "key": {"kind": "int32"}, "value": text}}),
            "by_id",
            true,
            None,
        ),
        (
            json!({"name": "UniqueLabels", "type": {"kind": "set", "inner": text}}),
            "unique_labels",
            true,
            Some("property-replacement-type"),
        ),
        (
            json!({"name": "Nested", "type": {"kind": "array", "inner": map_with_text_key}, "propertyReplacementUnsupported": false}),
            "nested",
            true,
            Some("property-replacement-type"),
        ),
        (
            json!({"name": "ExportRejected", "type": array, "propertyReplacementUnsupported": true}),
            "export_rejected",
            true,
            Some("property-replacement-unsupported"),
        ),
        (
            json!({"name": "Label", "type": text, "propertyReplacementUnsupported": true}),
            "label",
            false,
            None,
        ),
    ];
    for (json, _, atomic, reason) in &cases {
        let property = crate::parse::parse_property(json, "Test.rureal.json").unwrap();
        assert_eq!(property_write_rejection(&property, *atomic, &empty_context()), *reason);
        fixture.properties.push(property);
    }

    let generated = render(&[fixture], &[], &[]).expect("supported getters still render");
    for (_, accessor, atomic, reason) in cases {
        assert!(generated.contains(&format!("pub fn {accessor}(&self)")));
        assert_eq!(generated.contains(&format!("pub fn set_{accessor}(")), reason.is_none());
        assert_eq!(
            generated.contains(&format!("pub fn try_set_{accessor}(")),
            atomic && reason.is_none()
        );
    }
    crate::compile_fixture::compile_module(&generated).expect("replacement fixture compiles");
}

#[test]
fn isolates_unsupported_properties_with_stable_reasons() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![property(
        "FloatKeys",
        TypeRef::Map(Box::new(TypeRef::Float), Box::new(TypeRef::Int32)),
    )];
    let generated = render(&[fixture], &[], &[]).expect("supported peers still render");
    assert!(!generated.contains("float_keys"));
}

#[test]
fn renders_multicast_delegate_methods() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let mut on_ping = property("OnPing", TypeRef::Delegate(DelegateKind::Multicast));
    on_ping.metadata.insert("ScriptName".to_string(), "Pinged".to_string());
    on_ping.delegate_signature = Some(crate::model::DelegateSignature {
        params: vec![],
        output: None,
    });
    fixture.properties = vec![on_ping];
    let generated = render(&[fixture], &[], &[]).expect("delegate renders");
    for name in ["bind_pinged", "unbind_pinged", "is_pinged_bound", "broadcast_pinged"] {
        assert!(generated.contains(&format!("pub fn {name}(")), "{name}");
    }
    assert!(generated.contains("rureal_core::script::delegate::add"));
    assert!(generated.contains("pub fn broadcast_pinged(&self) -> bool"));
    assert!(generated.contains(concat!(
        "delegate::execute_checked(self.raw().id(), \"OnPing\", ",
        "&rureal_core::script::delegate::CheckedSignature::new(&[], &[], &[], None), ",
        "&[], |_| Some(())).is_some()"
    )));
}

#[test]
fn renders_sparse_delegate_methods_through_multicast_storage() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let mut on_change = property("OnChange", TypeRef::Delegate(DelegateKind::Sparse));
    on_change.delegate_signature = Some(crate::model::DelegateSignature {
        params: vec![param("Value", TypeRef::Int32, ParamDirection::In)],
        output: None,
    });
    fixture.properties = vec![on_change];
    let generated = render(&[fixture], &[], &[]).expect("sparse delegate renders");
    for name in ["bind_on_change", "unbind_on_change", "is_on_change_bound", "broadcast_on_change"]
    {
        assert!(generated.contains(&format!("pub fn {name}(")), "{name}");
    }
    assert!(generated.contains(&format!(
        concat!(
            "delegate::execute_checked(self.raw().id(), \"OnChange\", ",
            "&rureal_core::script::delegate::CheckedSignature::new(&[\"Value\"], &[{}],"
        ),
        direction_code(ParamDirection::In)
    )));
    assert!(generated.contains("&[Some(rureal_core::script::delegate::SlotType::I32)], None), &["));
    assert!(generated.contains("delegate::Value::I32(value)"));
}

#[test]
fn renders_single_cast_with_typed_inputs_in_reflected_order() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties.push(
        crate::parse::parse_property(
            &serde_json::json!({
                "name": "OnQuery",
                "type": {"kind": "delegate", "delegateKind": "single"},
                "delegateSignature": {"params": [
                    {"name": "Number", "type": {"kind": "int32"}, "direction": "in"},
                    {"name": "Label", "type": {"kind": "string"}, "out": true, "const": true}
                ]}
            }),
            "test",
        )
        .expect("delegate schema parses"),
    );
    let generated = render(&[fixture], &[], &[]).expect("single-cast delegate renders");
    assert!(generated.contains("pub fn bind_on_query(&self, target: ObjectPtr, function: &str)"));
    assert!(generated.contains("pub fn unbind_on_query(&self) -> bool"));
    assert!(generated.contains("delegate::remove(self.raw().id(), \"OnQuery\", 0, \"\")"));
    assert!(generated.contains("pub fn is_on_query_bound("));
    assert!(generated.contains("pub fn execute_on_query(&self, number: i32, label: &str) -> bool"));
    assert!(generated.contains(&format!(
        concat!(
            "delegate::execute_checked(self.raw().id(), \"OnQuery\", ",
            "&rureal_core::script::delegate::CheckedSignature::new(&[\"Number\", \"Label\"], &[{}, {}], ",
            "&[Some(rureal_core::script::delegate::SlotType::I32), ",
            "Some(rureal_core::script::delegate::SlotType::String)], None), &[",
            "(0 as i32, rureal_core::script::delegate::Value::I32(number)), ",
            "(1 as i32, rureal_core::script::delegate::Value::Str(label))], |_| Some(())).is_some()"
        ),
        direction_code(ParamDirection::In),
        direction_code(ParamDirection::ConstRef)
    )));
    assert!(!generated.contains("pub fn broadcast_on_query("));
}

#[test]
fn renders_single_cast_return_value() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties.push(
        crate::parse::parse_property(
            &serde_json::json!({
                "name": "OnQuery",
                "type": {"kind": "delegate", "delegateKind": "single"},
                "delegateSignature": {
                    "params": [
                        {"name": "Number", "type": {"kind": "int32"}, "direction": "in"}
                    ],
                    "return": {"kind": "int32"}
                }
            }),
            "test",
        )
        .expect("delegate schema parses"),
    );
    let generated = render(&[fixture], &[], &[]).expect("single-cast return renders");
    assert!(generated.contains("pub fn execute_on_query(&self, number: i32) -> Option<i32>"));
    assert!(generated.contains(concat!(
        "delegate::execute_checked(self.raw().id(), \"OnQuery\", ",
        "&rureal_core::script::delegate::CheckedSignature::new(&[\"Number\"]"
    )));
    assert!(generated.contains(concat!(
        "&[Some(rureal_core::script::delegate::SlotType::I32)], ",
        "Some(rureal_core::script::delegate::SlotType::I32)), &["
    )));
    assert!(generated.contains("frame.return_i32()"));
}

#[test]
fn renders_single_cast_out_parameter() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties.push(
        crate::parse::parse_property(
            &serde_json::json!({
                "name": "OnQuery",
                "type": {"kind": "delegate", "delegateKind": "single"},
                "delegateSignature": {
                    "params": [
                        {"name": "Input", "type": {"kind": "int32"}, "direction": "in"},
                        {"name": "Result", "type": {"kind": "int32"}, "direction": "out"}
                    ]
                }
            }),
            "test",
        )
        .expect("delegate schema parses"),
    );
    let generated = render(&[fixture], &[], &[]).expect("single-cast out renders");
    assert!(
        generated
            .contains("pub fn execute_on_query(&self, input: i32, result: &mut i32) -> Option<()>")
    );
    assert!(generated.contains("let delegate_out = frame.out_i32(1 as i32)?;"));
    assert!(generated.contains("*result = delegate_out;"));
    assert!(generated.contains("Some(())"));
}

#[test]
fn renders_single_cast_object_parameters_with_checked_writes() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties.push(
        crate::parse::parse_property(
            &serde_json::json!({
                "name": "OnQuery",
                "type": {"kind": "delegate", "delegateKind": "single"},
                "delegateSignature": {
                    "params": [
                        {"name": "Target", "type": {"kind": "object", "path": "/Script/Engine.Actor"}, "direction": "in"},
                        {"name": "Result", "type": {"kind": "object", "path": "/Script/Engine.Actor"}, "direction": "out"}
                    ]
                }
            }),
            "test",
        )
        .expect("delegate schema parses"),
    );
    let actor = class("AActor", "/Script/Engine.Actor");
    let generated = render(&[fixture, actor], &[], &[]).expect("object delegate renders");
    assert!(generated.contains(
        "pub fn execute_on_query(&self, target: AActor, result: &mut AActor) -> Option<()>"
    ));
    assert!(
        generated
            .contains("Value::ObjectChecked((target).raw().id(), \"/Script/Engine.Actor\", false)")
    );
    assert!(generated.contains(concat!(
        "&[Some(rureal_core::script::delegate::SlotType::Object(\"/Script/Engine.Actor\")), ",
        "Some(rureal_core::script::delegate::SlotType::Object(\"/Script/Engine.Actor\"))], None), ",
        "&[(0 as i32, rureal_core::script::delegate::Value::ObjectChecked((target).raw().id(), \"/Script/Engine.Actor\", false))]"
    )));
    assert!(generated.contains(concat!(
        "let delegate_out = AActor::from_object(frame.out_reference(1 as i32, ",
        "rureal_core::script::delegate::SlotType::Object(\"/Script/Engine.Actor\"))?);"
    )));
    crate::compile_fixture::compile_module(&generated).expect("typed object delegate compiles");
}

#[test]
fn renders_single_cast_interface_parameters_with_checked_writes() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties.push(
        crate::parse::parse_property(
            &serde_json::json!({
                "name": "OnQuery",
                "type": {"kind": "delegate", "delegateKind": "single"},
                "delegateSignature": {
                    "params": [
                        {"name": "Target", "type": {"kind": "interface", "path": "/Script/Test.MyInterface"}, "direction": "in"},
                        {"name": "Result", "type": {"kind": "interface", "path": "/Script/Test.MyInterface"}, "direction": "out"}
                    ]
                }
            }),
            "test",
        )
        .expect("delegate schema parses"),
    );
    let mut interface = class("UMyInterface", "/Script/Test.MyInterface");
    interface.is_interface = true;
    let generated = render(&[fixture, interface], &[], &[]).expect("interface delegate renders");
    assert!(generated.contains(
        "pub fn execute_on_query(&self, target: UMyInterface, result: &mut UMyInterface) -> Option<()>"
    ));
    assert!(
        generated
            .contains("Value::InterfaceChecked((target).raw().id(), \"/Script/Test.MyInterface\")")
    );
    assert!(generated.contains(concat!(
        "&[Some(rureal_core::script::delegate::SlotType::Interface(\"/Script/Test.MyInterface\")), ",
        "Some(rureal_core::script::delegate::SlotType::Interface(\"/Script/Test.MyInterface\"))], None), ",
        "&[(0 as i32, rureal_core::script::delegate::Value::InterfaceChecked((target).raw().id(), \"/Script/Test.MyInterface\"))]"
    )));
    assert!(
        generated.contains(
            "UMyInterface::from_object(frame.out_reference(1 as i32, rureal_core::script::delegate::SlotType::Interface(\"/Script/Test.MyInterface\"))?)"
        )
    );
    crate::compile_fixture::compile_module(&generated).expect("typed interface delegate compiles");
}

#[test]
fn renders_delegate_class_slots_with_metaclass_expectations() {
    use crate::model::{DelegateSignature, ParamDirection, TypeName, TypeRef};

    let mut fixture = class("UTest", "/Script/Test.UTest");
    let mut property = property("OnClass", TypeRef::Delegate(DelegateKind::Single));
    let class_type = TypeRef::Class(TypeName::from_path("/Script/Engine.Actor"));
    property.delegate_signature = Some(DelegateSignature {
        params: vec![
            param("ReadOnly", class_type.clone(), ParamDirection::ConstRef),
            param("Result", class_type.clone(), ParamDirection::Out),
            param("InOutValue", class_type, ParamDirection::InOut),
        ],
        output: None,
    });
    fixture.properties.push(property);
    let generated = render(&[fixture], &[], &[]).expect("class delegate renders");
    let slot = "Some(rureal_core::script::delegate::SlotType::Class(\"/Script/Engine.Actor\"))";
    assert!(generated.contains(&format!("&[{slot}, {slot}, {slot}], None), &[")));
    assert!(generated.contains(concat!(
        "&[(0 as i32, rureal_core::script::delegate::Value::ObjectChecked((read_only).id(), \"/Script/Engine.Actor\", true)), ",
        "(2 as i32, rureal_core::script::delegate::Value::ObjectChecked((in_out_value).id(), \"/Script/Engine.Actor\", true))]"
    )));
    let first = generated.find("frame.out_reference(1 as i32, rureal_core::script::delegate::SlotType::Class(\"/Script/Engine.Actor\"))?").expect("checked pure out");
    let second = generated.find("frame.out_reference(2 as i32, rureal_core::script::delegate::SlotType::Class(\"/Script/Engine.Actor\"))?").expect("checked inout");
    for target in ["*result =", "*in_out_value ="] {
        let publish = generated.find(target).expect("publish decoded class");
        assert!(first < publish && second < publish, "all reads precede {target}");
    }

    crate::compile_fixture::compile_module(&generated).expect("class delegate compiles");
}

#[test]
fn delegate_admission_keeps_supported_storage_directions() {
    use crate::model::DelegateSignature;

    let mut fixture = class("UTest", "/Script/Test.UTest");
    let signature = DelegateSignature {
        params: vec![],
        output: None,
    };
    let mut read_only = property("ReadOnly", TypeRef::Delegate(DelegateKind::Multicast));
    read_only.flags = crate::model::PROPERTY_BLUEPRINT_READ_ONLY;
    let mut setter = property("WithSetter", TypeRef::Delegate(DelegateKind::Single));
    setter.setter = Some("SetDelegate".to_string());
    let mut getter = property("WithGetter", TypeRef::Delegate(DelegateKind::Multicast));
    getter.metadata.insert("blueprintgetter".to_string(), "GetDelegate".to_string());
    let mut both = getter.clone();
    both.name = "WithBoth".to_string();
    both.setter = setter.setter.clone();
    let sparse = property("Sparse", TypeRef::Delegate(DelegateKind::Sparse));
    fixture.properties = vec![read_only, setter, getter, both, sparse];
    for property in &mut fixture.properties {
        property.delegate_signature = Some(signature.clone());
    }
    let generated = render(&[fixture], &[], &[]).expect("eligible operations render");
    for (verb, property, present) in [
        ("bind", "read_only", false),
        ("broadcast", "read_only", true),
        ("bind", "with_setter", false),
        ("execute", "with_setter", true),
        ("bind", "with_getter", true),
        ("broadcast", "with_getter", false),
        ("bind", "with_both", false),
        ("broadcast", "with_both", false),
        ("bind", "sparse", true),
        ("broadcast", "sparse", true),
    ] {
        assert_eq!(
            generated.contains(&format!("pub fn {verb}_{property}(")),
            present,
            "{property}"
        );
    }
    assert!(generated.contains("pub fn is_with_setter_bound("));
    assert!(!generated.contains("pub fn is_with_getter_bound("));
}

#[test]
fn unsupported_delegate_call_directions_do_not_remove_binding_operations() {
    use crate::model::DelegateSignature;

    let mut fixture = class("UTest", "/Script/Test.UTest");
    let ctx = empty_context();
    for (name, kind, signature, reason) in [
        ("Unknown", DelegateKind::Multicast, None, R_DELEGATE_SIGNATURE),
        (
            "Unmarshallable",
            DelegateKind::Multicast,
            Some(DelegateSignature {
                params: vec![param("Value", TypeRef::Name, ParamDirection::In)],
                output: None,
            }),
            R_DELEGATE_PARAM_TYPE,
        ),
    ] {
        let mut property = property(name, TypeRef::Delegate(kind));
        property.delegate_signature = signature;
        assert!(
            delegate_params(&property, &ctx)
                .err()
                .expect("invocation rejected")
                .starts_with(reason)
        );
        fixture.properties.push(property);
    }
    let mut in_out = property("InOut", TypeRef::Delegate(DelegateKind::Single));
    in_out.delegate_signature = Some(DelegateSignature {
        params: vec![param("Result", TypeRef::Int32, ParamDirection::InOut)],
        output: None,
    });
    assert!(delegate_params(&in_out, &ctx).is_ok());
    fixture.properties.push(in_out);
    let mut out_multicast = property("Out", TypeRef::Delegate(DelegateKind::Multicast));
    out_multicast.delegate_signature = Some(DelegateSignature {
        params: vec![param("Result", TypeRef::Int32, ParamDirection::Out)],
        output: None,
    });
    assert!(delegate_params(&out_multicast, &ctx).is_ok());
    fixture.properties.push(out_multicast);
    fixture.properties.push(property("Count", TypeRef::Int32));
    let generated = render(&[fixture], &[], &[]).expect("supported peers still render");
    for name in ["unknown", "unmarshallable", "out"] {
        assert!(generated.contains(&format!("pub fn bind_{name}(")));
        assert!(!generated.contains(&format!("pub fn broadcast_{name}(")));
        assert!(!generated.contains(&format!("pub fn execute_{name}(")));
    }
    assert!(generated.contains("pub fn bind_in_out("));
    assert!(generated.contains("pub fn execute_in_out(&self, result: &mut i32) -> Option<()>"));
    assert!(generated.contains("let delegate_out = frame.out_i32(0 as i32)?;"));
    assert!(generated.contains("pub fn count("));
}

#[test]
fn renders_uht_scalar_delegate_parameter_directions() {
    use crate::parse::parse_property;
    use serde_json::json;

    let mut fixture = class("UTest", "/Script/Test.UTest");
    let field = json!({
        "name": "Probe",
        "type": {"kind": "delegate", "delegateKind": "single"},
        "delegateSignature": {"params": [
            {"name": "ByValue", "type": {"kind": "int32"}, "direction": "in", "const": true},
            {"name": "ReadOnly", "type": {"kind": "int32"}, "direction": "const_ref",
             "out": true, "const": true},
            {"name": "Weight", "type": {"kind": "float"}, "direction": "const_ref",
             "ref": true, "const": true},
            {"name": "OutValue", "type": {"kind": "int32"}, "direction": "out", "out": true},
            {"name": "InOutValue", "type": {"kind": "int32"}, "direction": "inout",
             "out": true, "ref": true},
            {"name": "Label", "type": {"kind": "string"}, "direction": "const_ref",
             "out": true, "const": true}
        ]}
    });
    fixture.properties.push(parse_property(&field, "Test.rureal.json").unwrap());

    let generated = render(&[fixture], &[], &[]).expect("scalar delegate renders");
    assert!(generated.contains(concat!(
        "pub fn execute_probe(&self, by_value: i32, read_only: &i32, weight: &f32, ",
        "out_value: &mut i32, in_out_value: &mut i32, label: &str) -> Option<()>"
    )));
    assert!(generated.contains(concat!(
        "&[(0 as i32, rureal_core::script::delegate::Value::I32(by_value)), ",
        "(1 as i32, rureal_core::script::delegate::Value::I32(*read_only)), ",
        "(2 as i32, rureal_core::script::delegate::Value::F32(*weight)), ",
        "(4 as i32, rureal_core::script::delegate::Value::I32(*in_out_value)), ",
        "(5 as i32, rureal_core::script::delegate::Value::Str(label))]"
    )));
    assert!(generated.contains(&format!(
        "&[\"ByValue\", \"ReadOnly\", \"Weight\", \"OutValue\", \"InOutValue\", \"Label\"], &[{}, {}, {}, {}, {}, {}]",
        direction_code(ParamDirection::In),
        direction_code(ParamDirection::ConstRef),
        direction_code(ParamDirection::ConstRef),
        direction_code(ParamDirection::Out),
        direction_code(ParamDirection::InOut),
        direction_code(ParamDirection::ConstRef),
    )));
    let expected_slots = ["I32", "I32", "F32", "I32", "I32", "String"]
        .map(|slot| format!("Some(rureal_core::script::delegate::SlotType::{slot})"))
        .join(", ");
    assert!(generated.contains(&format!("&[{expected_slots}], None), &[")));
    assert!(generated.contains("frame.out_i32(3 as i32)?"));
    assert!(generated.contains("frame.out_i32(4 as i32)?"));
    assert_eq!(generated.matches("frame.out_").count(), 2);
}

#[test]
fn renders_container_delegate_inputs_and_stages_single_cast_outputs() {
    use crate::model::DelegateSignature;

    let array = || TypeRef::Array(Box::new(TypeRef::String));
    let map = || TypeRef::Map(Box::new(TypeRef::Int32), Box::new(TypeRef::String));
    let set = || TypeRef::Set(Box::new(TypeRef::Int32));
    for (name, kind, output, reader) in [
        ("Arrays", DelegateKind::Single, Some(array()), "return_array_string(entry)?"),
        ("Maps", DelegateKind::Single, Some(map()), "return_map_string(entry, false)?"),
        ("Sets", DelegateKind::Single, Some(set()), "return_set_element_bits(entry,"),
        ("Multicast", DelegateKind::Multicast, None, "broadcast_multicast"),
        ("Sparse", DelegateKind::Sparse, None, "broadcast_sparse"),
    ] {
        let mut fixture = class("UTest", "/Script/Test.UTest");
        let mut field = property(name, TypeRef::Delegate(kind));
        let params = if kind == DelegateKind::Single {
            vec![
                param("Frame", array(), ParamDirection::Out),
                param("Call", map(), ParamDirection::InOut),
                param("DelegateOut", TypeRef::Int32, ParamDirection::In),
                param("Tags", set(), ParamDirection::ConstRef),
            ]
        } else {
            vec![
                param("Values", array(), ParamDirection::In),
                param("Number", TypeRef::Int32, ParamDirection::In),
                param("Tags", set(), ParamDirection::ConstRef),
            ]
        };
        field.delegate_signature = Some(DelegateSignature {
            params,
            output,
        });
        fixture.properties.push(field);
        let generated = render(&[fixture], &[], &[]).expect("container delegate renders");
        assert!(generated.contains(reader), "missing {reader} in {name}");
        assert!(generated.contains(&format!(
            "delegate::execute_checked(self.raw().id(), {name:?}, &rureal_core::script::delegate::CheckedSignature::new("
        )));
        assert!(generated.contains("|mut call|"));
        let array_slot = concat!(
            "Some(rureal_core::script::delegate::SlotType::Container((rureal_core::rureal_sys::SCRIPT_TYPE_ARRAY, ",
            "rureal_core::rureal_sys::SCRIPT_TYPE_STRING, 0)))"
        );
        let map_slot = concat!(
            "Some(rureal_core::script::delegate::SlotType::Container((rureal_core::rureal_sys::SCRIPT_TYPE_MAP, ",
            "rureal_core::rureal_sys::SCRIPT_TYPE_INT32, rureal_core::rureal_sys::SCRIPT_TYPE_STRING)))"
        );
        let set_slot = concat!(
            "Some(rureal_core::script::delegate::SlotType::Container((rureal_core::rureal_sys::SCRIPT_TYPE_SET, ",
            "rureal_core::rureal_sys::SCRIPT_TYPE_INT32, 0)))"
        );
        let scalar_slot = "Some(rureal_core::script::delegate::SlotType::I32)";
        if kind == DelegateKind::Single {
            assert!(generated.contains(&format!(
                "&[\"Frame\", \"Call\", \"DelegateOut\", \"Tags\"], &[{}, {}, {}, {}], &[{array_slot}, {map_slot}, {scalar_slot}, {set_slot}]",
                direction_code(ParamDirection::Out),
                direction_code(ParamDirection::InOut),
                direction_code(ParamDirection::In),
                direction_code(ParamDirection::ConstRef),
            )));
            assert!(
                generated.contains(
                    "(2 as i32, rureal_core::script::delegate::Value::I32(delegate_out))"
                )
            );
            assert!(!generated.contains("resize_param_array(0,"), "pure out is not seeded");
            assert!(generated.contains("add_param_map_value(1,"));
            assert!(generated.contains("add_param_set_value(3,"));
            assert!(generated.contains(concat!(
                "read_out_container(0 as i32, (rureal_core::rureal_sys::SCRIPT_TYPE_ARRAY, ",
                "rureal_core::rureal_sys::SCRIPT_TYPE_STRING, 0)"
            )));
            assert!(generated.contains(concat!(
                "read_out_container(1 as i32, (rureal_core::rureal_sys::SCRIPT_TYPE_MAP, ",
                "rureal_core::rureal_sys::SCRIPT_TYPE_INT32, rureal_core::rureal_sys::SCRIPT_TYPE_STRING)"
            )));
            assert!(generated.contains("let mut frame_2 ="));
            assert!(generated.contains("let delegate_out_2 ="));
            let kinds = match name {
                "Arrays" => {
                    "(rureal_core::rureal_sys::SCRIPT_TYPE_ARRAY, rureal_core::rureal_sys::SCRIPT_TYPE_STRING, 0)"
                }
                "Maps" => {
                    "(rureal_core::rureal_sys::SCRIPT_TYPE_MAP, rureal_core::rureal_sys::SCRIPT_TYPE_INT32, rureal_core::rureal_sys::SCRIPT_TYPE_STRING)"
                }
                "Sets" => {
                    "(rureal_core::rureal_sys::SCRIPT_TYPE_SET, rureal_core::rureal_sys::SCRIPT_TYPE_INT32, 0)"
                }
                _ => unreachable!(),
            };
            let expected = generated
                .find(&format!(
                    "], Some(rureal_core::script::delegate::SlotType::Container({kinds}))),"
                ))
                .expect("passes the expected return shape to checked dispatch");
            let decoded = generated
                .find(&format!(".return_container({kinds})?"))
                .expect("checks the return shape before decoding");
            let published = generated.find("*frame =").expect("publishes out array");
            assert!(expected < decoded && decoded < published);
        } else {
            assert!(
                generated
                    .contains(&format!("&[{array_slot}, {scalar_slot}, {set_slot}], None), &["))
            );
            assert!(
                generated.contains("(1 as i32, rureal_core::script::delegate::Value::I32(number))")
            );
            assert!(generated.contains("resize_param_array(0,"));
            assert!(generated.contains("add_param_set_value(2,"));
            assert!(generated.contains("}).is_some()"));
        }
    }
}

#[test]
fn rejects_unsupported_delegate_containers_without_losing_binding_methods() {
    use crate::model::DelegateSignature;

    let ctx = empty_context();
    let array = |ty| TypeRef::Array(Box::new(ty));
    let map = |key| TypeRef::Map(Box::new(key), Box::new(TypeRef::Int32));
    let mut fixture = class("UTest", "/Script/Test.UTest");
    for (name, ty, reason) in [
        ("Nested", array(array(TypeRef::Int32)), R_NESTED_CONTAINER),
        ("FloatKey", map(TypeRef::Float), R_FLOAT_MAP_KEY),
        ("NameKey", map(TypeRef::Name), R_CONTAINER_ELEMENT),
        ("Optional", array(TypeRef::Optional(Box::new(TypeRef::Int32))), R_OPTIONAL_FRAME),
        (
            "ObjectArray",
            array(TypeRef::Object(TypeName::from_path("/Script/Engine.Actor"))),
            R_OWNED_FRAME_SLOT,
        ),
    ] {
        let mut field = property(name, TypeRef::Delegate(DelegateKind::Single));
        field.delegate_signature = Some(DelegateSignature {
            params: vec![param("Value", ty.clone(), ParamDirection::In)],
            output: None,
        });
        assert!(delegate_params(&field, &ctx).err().expect("parameter rejected").contains(reason));
        assert!(delegate_return_info(&ty, &ctx).err().expect("return rejected").contains(reason));
        fixture.properties.push(field);
    }
    for (kind, name, direction, output) in [
        (DelegateKind::Multicast, "MulticastOut", ParamDirection::Out, None),
        (DelegateKind::Sparse, "SparseRef", ParamDirection::InOut, None),
        (
            DelegateKind::Multicast,
            "MulticastReturn",
            ParamDirection::In,
            Some(array(TypeRef::Int32)),
        ),
    ] {
        let mut field = property(name, TypeRef::Delegate(kind));
        field.delegate_signature = Some(DelegateSignature {
            params: vec![param("Value", array(TypeRef::Int32), direction)],
            output,
        });
        fixture.properties.push(field);
    }
    let generated = render(&[fixture], &[], &[]).expect("unsupported signatures are isolated");
    for name in [
        "nested",
        "float_key",
        "name_key",
        "optional",
        "object_array",
        "multicast_out",
        "sparse_ref",
        "multicast_return",
    ] {
        assert!(generated.contains(&format!("pub fn bind_{name}(")));
        assert!(!generated.contains(&format!("pub fn execute_{name}(")));
        assert!(!generated.contains(&format!("pub fn broadcast_{name}(")));
    }
}

#[test]
fn delegate_values_and_signature_functions_stay_out_of_ordinary_call_frames() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    for (kind, suffix) in [
        (DelegateKind::Single, "Single"),
        (DelegateKind::Multicast, "Multicast"),
        (DelegateKind::Sparse, "Sparse"),
    ] {
        fixture.functions.push(function(
            &format!("Take{suffix}"),
            FunctionKind::Normal,
            vec![param("Callback", TypeRef::Delegate(kind), ParamDirection::In)],
        ));
        fixture.functions.push(FunctionDef {
            output: Some(TypeRef::Delegate(kind)),
            ..function(&format!("Return{suffix}"), FunctionKind::Normal, Vec::new())
        });
    }
    fixture.functions.push(FunctionDef {
        flags: FUNC_DELEGATE,
        ..function("CallbackSignature", FunctionKind::Normal, Vec::new())
    });
    fixture.functions.push(function("Regular", FunctionKind::Normal, Vec::new()));
    let generated = render(&[fixture], &[], &[]).expect("supported peers still render");
    assert!(generated.contains("pub fn regular("));
    for name in [
        "take_single",
        "take_multicast",
        "take_sparse",
        "return_single",
        "return_multicast",
        "return_sparse",
        "callback_signature",
    ] {
        assert!(!generated.contains(&format!("pub fn {name}(")), "{name}");
    }
}

#[test]
fn typed_references_still_render_for_properties_and_interface_casts() {
    let actor = class("AActor", "/Script/Engine.Actor");
    let mut iface = class("UMyInterface", "/Script/Test.MyInterface");
    iface.is_interface = true;
    let mut user = class("UUser", "/Script/Test.UUser");
    user.interfaces = vec!["/Script/Test.MyInterface".to_string()];
    let actor_type = TypeName::from_path("/Script/Engine.Actor");
    user.properties = vec![
        property("Target", TypeRef::Object(actor_type.clone())),
        property("Widget", TypeRef::Class(actor_type.clone())),
        property("Asset", TypeRef::SoftObject(actor_type)),
    ];
    let generated = render(&[actor, iface, user], &[], &[]).expect("render succeeds");
    assert!(generated.contains("pub fn target(&self) -> AActor"));
    assert!(generated.contains("pub fn widget(&self) -> rureal_core::SubclassOf<AActor>"));
    assert!(generated.contains("pub fn asset(&self) -> rureal_core::SoftObjectPtr<AActor>"));
    assert!(generated.contains("pub fn as_my_interface(&self) -> UMyInterface"));
}

#[test]
fn renders_plain_object_slots_and_checked_interface_slots() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let object = TypeName::from_short("AActor");
    let mut take_object = function("TakeObject", FunctionKind::Normal, Vec::new());
    take_object.params.push(param("Value", TypeRef::Object(object), ParamDirection::In));
    let mut take_interface = function("TakeInterface", FunctionKind::Normal, Vec::new());
    take_interface.params.push(param(
        "Value",
        TypeRef::Interface(TypeName::from_short("UMyInterface")),
        ParamDirection::In,
    ));
    let mut take_interface_path = function("TakeInterfacePath", FunctionKind::Normal, Vec::new());
    take_interface_path.params.push(param(
        "Value",
        TypeRef::Interface(TypeName::from_path("/Script/Test.MyInterface")),
        ParamDirection::In,
    ));
    fixture.functions = vec![take_object, take_interface, take_interface_path];

    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    assert!(generated.contains("call.write_object(layout.offset(0),"));
    assert!(generated.contains("call.write_interface_checked(layout.offset(0),"));
    assert!(!generated.contains("\"TakeInterface\""));
}

#[test]
fn rendered_struct_mirrors_use_the_exported_alignment() {
    let mut aligned =
        structure("FMatrix", "/Script/CoreUObject.Matrix", vec![("X", TypeRef::Double)]);
    aligned.alignment = Some(16);
    let generated = render(&[], &[aligned], &[]).expect("render succeeds");
    assert!(generated.contains(
        "#[repr(C, align(16))]\n#[derive(Clone, Copy, Debug, Default, PartialEq)]\npub struct FMatrix {"
    ));

    let natural = structure("FPoint", "/Script/Test.Point", vec![("X", TypeRef::Double)]);
    let generated = render(&[], &[natural], &[]).expect("render succeeds");
    assert!(generated.contains(
        "#[repr(C)]\n#[derive(Clone, Copy, Debug, Default, PartialEq)]\npub struct FPoint {"
    ));
}

#[test]
fn renders_pod_structs_only_with_a_verified_full_path() {
    let structs = [structure("FPoint", "/Script/Test.Point", vec![("X", TypeRef::Double)])];
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let mut with_path = function("TakePoint", FunctionKind::Normal, Vec::new());
    with_path.params.push(param(
        "Point",
        TypeRef::Struct(TypeName::from_path("/Script/Test.Point")),
        ParamDirection::In,
    ));
    let mut short_name = function("TakeShort", FunctionKind::Normal, Vec::new());
    short_name.params.push(param(
        "Point",
        TypeRef::Struct(TypeName::from_short("FPoint")),
        ParamDirection::In,
    ));
    fixture.functions = vec![with_path, short_name];

    let generated = render(&[fixture], &structs, &[]).expect("render succeeds");
    assert!(generated.contains("pub unsafe fn take_point(&self, point: FPoint) -> Option<()>"));
    assert!(generated.contains("/// # Safety\n"));
    assert!(generated.contains("/// - `Point`: `FPoint` ↔ `/Script/Test.Point`."));
    assert!(generated.contains("Struct inputs must not overlap their slots"));
    assert!(!generated.contains("Struct outputs must contain initialized bytes"));
    assert!(generated.contains(
        "unsafe { call.write_struct_verified(layout.offset(0), \"/Script/Test.Point\", &point) }"
    ));
    // A short name alone cannot identify the layout at run time.
    assert!(!generated.contains("\"TakeShort\""));
    assert!(!generated.contains("call.write_struct("));
}

#[test]
fn omits_unsupported_owned_frame_slots_with_their_exact_position() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let structs = [structure("FPoint", "/Script/Test.Point", vec![("X", TypeRef::Double)])];
    let enums = [enumeration("EKind", "/Script/Test.Kind", EnumUnderlying::Uint8, false)];
    let ctx = TypeContext {
        names: TypeNames::build(&[], &structs, &enums),
        enums: EnumIndex::new(&enums),
        structs: StructIndex::new(&structs),
        classes: ClassIndex::new(&[]),
    };
    let actor = TypeName::from_short("AActor");
    let cases = [
        ("ReturnText", None, Some(TypeRef::Text), "return value", "FText"),
        (
            "TakeTextArray",
            Some(TypeRef::Array(Box::new(TypeRef::Text))),
            None,
            "parameter \"Value\" array element",
            "FText",
        ),
        (
            "ReturnSoftClass",
            None,
            Some(TypeRef::Map(
                Box::new(TypeRef::SoftClass(actor.clone())),
                Box::new(TypeRef::Int32),
            )),
            "return value map key",
            "soft class reference 'AActor'",
        ),
        (
            "ReturnSoftObject",
            None,
            Some(TypeRef::Map(Box::new(TypeRef::String), Box::new(TypeRef::SoftObject(actor)))),
            "return value map value",
            "soft object reference 'AActor'",
        ),
        (
            "ReturnStructArray",
            None,
            Some(TypeRef::Array(Box::new(TypeRef::Struct(TypeName::from_short("FPoint"))))),
            "return value array element",
            "struct 'FPoint'",
        ),
        (
            "ReturnEnumArray",
            None,
            Some(TypeRef::Array(Box::new(TypeRef::Enum(TypeName::from_short("EKind"))))),
            "return value array element",
            "container enum 'EKind'",
        ),
    ];
    for (name, input, output, position, kind) in &cases {
        let mut call = function(name, FunctionKind::Normal, Vec::new());
        if let Some(ty) = input {
            call.params.push(param("Value", ty.clone(), ParamDirection::InOut));
        }
        call.output = output.clone();
        assert_eq!(
            validate_function(&call, &ctx).unwrap_err(),
            format!("{R_OWNED_FRAME_SLOT}: {position}: owned call frames do not support {kind}"),
        );
        fixture.functions.push(call);
    }
    fixture.functions.push(FunctionDef {
        output: Some(TypeRef::Enum(TypeName::from_short("EKind"))),
        ..function("ReturnEnum", FunctionKind::Normal, Vec::new())
    });
    fixture.functions.push(FunctionDef {
        output: Some(TypeRef::Array(Box::new(TypeRef::String))),
        ..function("ReturnStrings", FunctionKind::Normal, Vec::new())
    });
    let generated = render(&[fixture], &structs, &enums).expect("render succeeds");
    for (name, ..) in cases {
        assert!(!generated.contains(&format!("\"{name}\"")), "unexpected layout for {name}");
    }
    assert!(generated.contains("pub struct FPoint"));
    assert!(generated.contains("pub fn return_enum(&self) -> Option<EKind>"));
    assert!(
        generated.contains("pub fn return_strings(&self) -> Option<rureal_core::RsArray<String>>")
    );
    assert!(generated.contains("call.return_array_string(layout, entry)?"));
    // An unreadable frame must not be reported as an empty container result.
    assert!(generated.contains("if !call.return_readable(layout) {"));
}

#[test]
fn forward_container_leaves_must_be_detachable_and_have_a_generated_codec() {
    let ctx = empty_context();
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let actor = TypeName::from_path("/Script/Engine.Actor");
    let interface = TypeName::from_path("/Script/Test.MyInterface");
    let array = |ty| TypeRef::Array(Box::new(ty));
    let map = |key, value| TypeRef::Map(Box::new(key), Box::new(value));
    let set = |ty| TypeRef::Set(Box::new(ty));

    for (name, ty, reason, position) in [
        ("ObjectArray", array(TypeRef::Object(actor.clone())), R_OWNED_FRAME_SLOT, "array element"),
        (
            "ClassKey",
            map(TypeRef::Class(actor.clone()), TypeRef::Int32),
            R_OWNED_FRAME_SLOT,
            "map key",
        ),
        (
            "InterfaceValue",
            map(TypeRef::Int32, TypeRef::Interface(interface)),
            R_OWNED_FRAME_SLOT,
            "map value",
        ),
        ("ObjectSet", set(TypeRef::Object(actor.clone())), R_OWNED_FRAME_SLOT, "set element"),
        ("UInt32Array", array(TypeRef::Uint32), R_CONTAINER_ELEMENT, "array element"),
    ] {
        let input = function(
            name,
            FunctionKind::Normal,
            vec![param("Value", ty.clone(), ParamDirection::In)],
        );
        let error = validate_function(&input, &ctx).unwrap_err();
        assert!(
            error.starts_with(&format!("{reason}: parameter \"Value\" {position}:")),
            "{error}"
        );
        fixture.functions.push(input);
        let output = FunctionDef {
            output: Some(ty),
            ..function(&format!("Return{name}"), FunctionKind::Normal, Vec::new())
        };
        let error = validate_function(&output, &ctx).unwrap_err();
        assert!(error.starts_with(&format!("{reason}: return value {position}:")), "{error}");
        fixture.functions.push(output);
    }
    fixture.functions.push(FunctionDef {
        output: Some(map(TypeRef::Uint64, TypeRef::String)),
        ..function(
            "KeepNames",
            FunctionKind::Normal,
            vec![
                param("Values", array(TypeRef::Name), ParamDirection::ConstRef),
                param("Target", TypeRef::Object(actor.clone()), ParamDirection::In),
            ],
        )
    });
    fixture.properties.push(property("Targets", array(TypeRef::Object(actor))));
    let generated = render(&[fixture], &[], &[]).expect("supported members still render");
    assert!(generated.contains("pub fn keep_names("));
    assert!(generated.contains("pub fn targets("));
    for name in ["ObjectArray", "ClassKey", "InterfaceValue", "ObjectSet", "UInt32Array"] {
        assert!(!generated.contains(&format!("\"{name}\"")));
        assert!(!generated.contains(&format!("\"Return{name}\"")));
    }
}

#[test]
fn forward_frame_admission_follows_the_shared_slot_traits() {
    let ctx = empty_context();
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let array = |ty| TypeRef::Array(Box::new(ty));
    let checks = [
        // Top-level leaves come from the 1024 trait; uint32 is admitted here.
        ("Leaf", TypeRef::Uint32, true),
        // Container elements come from the 32768 trait; uint32 is deliberately absent.
        ("UInt32Array", array(TypeRef::Uint32), false),
        ("Int32Array", array(TypeRef::Int32), true),
        ("UInt8Array", array(TypeRef::Uint8), true),
        // No shared container bit means the host rejects these too.
        ("NestedArray", array(array(TypeRef::Int32)), false),
        ("OptionalArray", array(TypeRef::Optional(Box::new(TypeRef::Int32))), false),
    ];
    for (name, ty, admitted) in checks {
        let input = function(
            name,
            FunctionKind::Normal,
            vec![param("Value", ty.clone(), ParamDirection::In)],
        );
        assert_eq!(validate_function(&input, &ctx).is_ok(), admitted, "{name}");
        let output = FunctionDef {
            output: Some(ty),
            ..function(&format!("Return{name}"), FunctionKind::Normal, Vec::new())
        };
        assert_eq!(validate_function(&output, &ctx).is_ok(), admitted, "Return{name}");
        fixture.functions.push(input);
        fixture.functions.push(output);
    }
    let generated = render(&[fixture], &[], &[]).expect("supported members render");
    for name in ["Leaf", "Int32Array", "UInt8Array"] {
        assert!(generated.contains(&format!("pub fn {}(", snake_case(name))), "{name}");
    }
    for name in ["UInt32Array", "NestedArray", "OptionalArray"] {
        assert!(!generated.contains(&format!("\"{name}\"")), "{name}");
    }
}

#[test]
fn forward_frame_rejects_fname_hash_positions_only() {
    let ctx = empty_context();
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let name_map = TypeRef::Map(Box::new(TypeRef::Name), Box::new(TypeRef::Int32));
    let name_set = TypeRef::Set(Box::new(TypeRef::Name));
    let mut rejected = Vec::new();
    for (suffix, ty, position) in
        [("NameMap", name_map.clone(), "map key"), ("NameSet", name_set.clone(), "set element")]
    {
        let diagnostic = |slot: &str| {
            format!(
                "fname-hash-call-frame: {slot} {position}: owned call frames have no lossless FName key codec; distinct strings can compare equal as FNames"
            )
        };
        for (prefix, direction) in [
            ("Take", ParamDirection::In),
            ("Borrow", ParamDirection::ConstRef),
            ("Fill", ParamDirection::Out),
            ("Update", ParamDirection::InOut),
        ] {
            let name = format!("{prefix}{suffix}");
            let call =
                function(&name, FunctionKind::Normal, vec![param("Value", ty.clone(), direction)]);
            assert_eq!(validate_function(&call, &ctx), Err(diagnostic("parameter \"Value\"")));
            fixture.functions.push(call);
            rejected.push(name);
        }
        let name = format!("Return{suffix}");
        let call = FunctionDef {
            output: Some(ty),
            ..function(&name, FunctionKind::Static, Vec::new())
        };
        assert_eq!(validate_function(&call, &ctx), Err(diagnostic("return value")));
        fixture.functions.push(call);
        rejected.push(name);
    }

    fixture.properties = vec![property("NameMap", name_map), property("NameSet", name_set)];
    fixture.functions.push(FunctionDef {
        output: Some(TypeRef::Name),
        ..function(
            "KeepNames",
            FunctionKind::Normal,
            vec![
                param("Name", TypeRef::Name, ParamDirection::In),
                param("Names", TypeRef::Array(Box::new(TypeRef::Name)), ParamDirection::InOut),
                param(
                    "Lookup",
                    TypeRef::Map(Box::new(TypeRef::String), Box::new(TypeRef::Name)),
                    ParamDirection::InOut,
                ),
                param("Tags", TypeRef::Set(Box::new(TypeRef::String)), ParamDirection::In),
            ],
        )
    });
    assert_eq!(validate_function(fixture.functions.last().unwrap(), &ctx), Ok(()));
    let (generated, stats) = render_with_stats(&[fixture], &[], &[]).expect("render succeeds");
    assert_eq!(stats.functions, 1);
    for name in rejected {
        assert!(!generated.contains(&format!("\"{name}\"")), "unexpected layout for {name}");
        assert!(!generated.contains(&format!("pub fn {}(", snake_case(&name))));
    }
    assert!(generated.contains("pub fn keep_names("));
    assert!(
        generated.contains("pub fn name_map(&self) -> rureal_core::RsMap<rureal_core::FName, i32>")
    );
    assert!(generated.contains("pub fn name_set(&self) -> rureal_core::RsSet<rureal_core::FName>"));
    assert!(generated.contains("pub fn try_set_name_map("));
    assert!(generated.contains("pub fn try_set_name_set("));
}

#[test]
fn forward_container_preflight_precedes_scalar_writes_and_dispatch() {
    let array = |ty| TypeRef::Array(Box::new(ty));
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.functions = vec![
        FunctionDef {
            output: Some(TypeRef::Set(Box::new(TypeRef::String))),
            ..function(
                "Probe",
                FunctionKind::Normal,
                vec![
                    param("Guard", TypeRef::Int32, ParamDirection::In),
                    param("Values", array(TypeRef::Uint64), ParamDirection::In),
                    param("Names", array(TypeRef::Name), ParamDirection::ConstRef),
                    param(
                        "Lookup",
                        TypeRef::Map(Box::new(TypeRef::String), Box::new(TypeRef::Name)),
                        ParamDirection::Out,
                    ),
                    param("Labels", array(TypeRef::Utf8String), ParamDirection::InOut),
                ],
            )
        },
        FunctionDef {
            output: Some(array(TypeRef::Int32)),
            ..function("ReturnOnly", FunctionKind::Static, Vec::new())
        },
        function(
            "ScalarOnly",
            FunctionKind::Normal,
            vec![param("Guard", TypeRef::Int32, ParamDirection::In)],
        ),
    ];
    let generated = render(&[fixture], &[], &[]).expect("render forward frame wrappers");
    let body = |name: &str| {
        generated
            .split_once(&format!("pub fn {name}("))
            .unwrap()
            .1
            .split_once("\n    }\n")
            .unwrap()
            .0
    };
    let (before_write, after_write) = body("probe").split_once("call.write_i32(").unwrap();
    let (_, rest) =
        before_write.split_once("CallBuffer::new_with_containers(layout, &[\n").unwrap();
    let (checks, after_check) = rest.split_once("])?;").unwrap();
    assert_eq!(checks.trim().lines().count(), 5);
    let tag = |name| format!("rureal_core::rureal_sys::SCRIPT_TYPE_{name}");
    for (index, kind, first, second) in [
        (1, "ARRAY", "UINT64", None),
        (2, "ARRAY", "NAME", None),
        (3, "MAP", "STRING", Some("NAME")),
        (4, "ARRAY", "UTF8_STRING", None),
        (-1, "SET", "STRING", None),
    ] {
        let second = second.map_or_else(|| "0".to_owned(), tag);
        let expected = format!("({index}, ({}, {}, {second})),", tag(kind), tag(first));
        assert!(checks.lines().any(|line| line.trim() == expected), "missing {expected}");
    }
    assert_eq!(after_check.trim(), "if !");
    assert!(after_write.contains("call.invoke_instance("));

    let (return_preflight, _) = body("return_only").split_once("call.invoke_static(").unwrap();
    assert!(return_preflight.contains("CallBuffer::new_with_containers("));
    assert!(return_preflight.contains(&format!("(-1, ({}, {}, 0))", tag("ARRAY"), tag("INT32"))));
    assert!(body("scalar_only").contains("CallBuffer::new(layout)?"));
    assert!(!body("scalar_only").contains("new_with_containers"));
}

#[test]
fn function_entry_kinds_are_preserved_and_unsupported_entries_isolated() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.functions = vec![
        function("OnCdo", FunctionKind::Cdo, Vec::new()),
        function("NativeOnly", FunctionKind::Native, Vec::new()),
        FunctionDef {
            callspace: CallSpace::Server,
            ..function("ServerRpc", FunctionKind::Rpc, Vec::new())
        },
        function("LocalRpc", FunctionKind::Rpc, Vec::new()),
        FunctionDef {
            callspace: CallSpace::Server,
            flags: FUNC_NATIVE | FUNC_NET | 0x0020_0000,
            ..function("NativeRpc", FunctionKind::Rpc, Vec::new())
        },
        function("StaticProbe", FunctionKind::Static, Vec::new()),
        function("Regular", FunctionKind::Normal, Vec::new()),
        function("BlueprintHook", FunctionKind::BlueprintEvent, Vec::new()),
        function("Thunk", FunctionKind::CustomThunk, Vec::new()),
        function("Wildcard", FunctionKind::Wildcard, Vec::new()),
        FunctionDef {
            flags: 0x0000_0040,
            ..function("FlaggedNetwork", FunctionKind::Normal, Vec::new())
        },
        FunctionDef {
            metadata: BTreeMap::from([("arrayparm".to_string(), "Value".to_string())]),
            ..function("MetadataWildcard", FunctionKind::Normal, Vec::new())
        },
    ];
    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    assert!(generated.contains("pub fn on_cdo() -> Option<()>"));
    assert!(generated.contains("call.invoke_static(layout)"));
    assert!(!generated.contains("native_only"));
    assert!(!generated.contains("server_rpc"));
    assert!(!generated.contains("local_rpc"));
    assert!(!generated.contains("flagged_network"));
    assert!(!generated.contains("thunk"));
    assert!(!generated.contains("wildcard"));
    assert!(generated.contains("pub fn static_probe()"));
    assert!(generated.contains("pub fn regular(&self)"));
    assert!(generated.contains("pub fn blueprint_hook(&self)"));
    assert!(generated.contains("call.invoke_event(self.raw(), layout)"));
    assert!(generated.contains("pub fn native_rpc(&self)"));
    assert!(generated.contains("call.invoke_rpc(self.raw(), layout)"));
    for (entry, prefix) in [
        (FunctionKind::Rpc, R_RPC_CALLSPACE),
        (FunctionKind::Native, R_NATIVE_FUNCTION),
        (FunctionKind::CustomThunk, R_CUSTOM_THUNK),
        (FunctionKind::Wildcard, R_WILDCARD),
    ] {
        let def = function("Probe", entry, Vec::new());
        assert!(function_entry(&def).err().expect("entry must be skipped").starts_with(prefix));
    }
    let mut event_with_return = function("EventReturn", FunctionKind::BlueprintEvent, Vec::new());
    event_with_return.output = Some(TypeRef::Int32);
    assert!(
        function_entry(&event_with_return)
            .err()
            .expect("event return must be rejected")
            .starts_with(R_BLUEPRINT_EVENT)
    );
    let mut rpc_with_return = FunctionDef {
        flags: FUNC_NATIVE | FUNC_NET | 0x0020_0000,
        callspace: CallSpace::Server,
        ..function("RpcReturn", FunctionKind::Rpc, Vec::new())
    };
    rpc_with_return.output = Some(TypeRef::Int32);
    assert!(
        function_entry(&rpc_with_return)
            .err()
            .expect("RPC return must be rejected")
            .starts_with(R_RPC_CALLSPACE)
    );
    assert!(generated.contains("call.invoke_instance(self.raw(), layout)"));
}

#[test]
fn full_and_default_entries_share_the_receiver_and_dispatch_once() {
    for (name, kind, flags, invoke) in [
        ("Plain", FunctionKind::Normal, FUNC_NATIVE, "invoke_instance(self.raw(), layout)"),
        ("Pure", FunctionKind::BlueprintPure, FUNC_NATIVE | FUNC_STATIC, "invoke_static(layout)"),
        ("StaticProbe", FunctionKind::Static, FUNC_NATIVE, "invoke_static(layout)"),
        ("Defaults", FunctionKind::Cdo, 0, "invoke_static(layout)"),
        ("Hook", FunctionKind::BlueprintEvent, 0, "invoke_event(self.raw(), layout)"),
        (
            "Notify",
            FunctionKind::Normal,
            FUNC_NATIVE | FUNC_EVENT,
            "invoke_event(self.raw(), layout)",
        ),
    ] {
        let mut fixture = class("UTest", "/Script/Test.UTest");
        let count = ParamDef {
            default: Some(DefaultValue::Integer(7)),
            ..param("Count", TypeRef::Int32, ParamDirection::ConstRef)
        };
        fixture.functions.push(FunctionDef {
            flags,
            ..function(name, kind, vec![count])
        });
        let generated = render(&[fixture], &[], &[]).unwrap();
        let method = snake_case(name);
        let (params, receiver, first) = if invoke.starts_with("invoke_static") {
            ("", "Self::", "")
        } else {
            ("&self", "self.", "&self, ")
        };
        let header = format!("pub fn {method}({first}count: &i32) -> Option<()> {{");
        let (_, rest) = generated.split_once(&header).unwrap_or_else(|| panic!("missing {header}"));
        let (body, _) = rest.split_once("\n    }\n").unwrap();
        let (before_frame, _) = body.split_once("CallBuffer::new(layout)?").unwrap();
        assert!(before_frame.contains("if layout.return_offset() != -1"));
        assert!(body.contains(&format!("if !call.{invoke} {{")), "{body}");
        assert_eq!(generated.matches("call.invoke_").count(), 1, "{name}");
        assert!(generated.contains(&format!(
            "pub fn {method}_with_defaults({params}) -> Option<()> {{\n        {receiver}{method}(&7_i32)\n    }}"
        )));
    }
}

#[test]
fn directions_drive_layout_writes_and_return_before_writeback() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let probe = crate::parse::parse_function(
        &serde_json::json!({
            "name": "Probe", "flags": FUNC_NATIVE,
            "params": [
                {"name": "CallResult", "type": {"kind": "int32"}},
                {"name": "Input", "type": {"kind": "int32"}, "out": true, "ref": true, "const": true},
                {"name": "Output", "type": {"kind": "int32"}, "out": true},
                {"name": "State", "type": {"kind": "int32"}, "ref": true, "default": 8},
                {"name": "Label", "type": {"kind": "string"}, "ref": true, "const": true, "default": "ok"}
            ],
            "return": {"kind": "bool"}
        }),
        "test",
    )
    .unwrap();
    fixture.functions.push(probe);
    let generated = render(&[fixture], &[], &[]).unwrap();
    assert!(generated.contains(
        r#""Probe", &["CallResult", "Input", "Output", "State", "Label"], &[0, 3, 1, 2, 3])"#
    ));
    let (_, rest) = generated.split_once("pub fn probe(").unwrap();
    let (body, _) = rest.split_once("\n    }\n").unwrap();
    let (inputs, outputs) = body.split_once("call.invoke_instance(self.raw(), layout)").unwrap();
    let (layout, writes) = inputs.split_once("CallBuffer::new(layout)?").unwrap();
    assert!(layout.contains("if layout.return_offset() < 0"));
    assert!(writes.contains("call.write_i32(layout.offset(0), call_result)"));
    assert!(writes.contains("call.write_i32(layout.offset(1), *input)"));
    assert!(!writes.contains("layout.offset(2)"));
    assert!(writes.contains("call.write_i32(layout.offset(3), *state)"));
    assert!(writes.contains("call.set_string(layout.offset(4), label)"));
    let (guard, publish) = outputs.split_once("call.read_bool(layout.return_offset())?").unwrap();
    assert!(guard.contains("if !call.return_readable(layout)"));
    assert_eq!(outputs.matches("call.read_i32(").count(), 2);
    assert!(publish.contains("*output = call.read_i32(layout.offset(2))?;"));
    assert!(publish.contains("*state = call.read_i32(layout.offset(3))?;"));
    assert!(publish.trim_end().ends_with("Some(call_result_2)"));
    assert!(generated.contains(concat!(
        "pub fn probe_with_defaults(&self, call_result: i32, input: &i32, ",
        "output: &mut i32, state: &mut i32) -> Option<bool> {\n",
        "        self.probe(call_result, input, output, state, \"ok\")"
    )));
}

#[test]
fn inconsistent_routes_never_fall_back_to_a_local_entry() {
    let server = FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER;
    for (kind, flags, callspace, reason) in [
        (FunctionKind::Normal, FUNC_NATIVE, CallSpace::Client, R_RPC_CALLSPACE),
        (FunctionKind::Rpc, server, CallSpace::Local, R_RPC_CALLSPACE),
        (FunctionKind::BlueprintEvent, server, CallSpace::Client, R_RPC_CALLSPACE),
        (FunctionKind::Static, server, CallSpace::Server, R_RPC_CALLSPACE),
        (FunctionKind::Rpc, server | FUNC_STATIC, CallSpace::Server, R_RPC_CALLSPACE),
        (FunctionKind::Cdo, FUNC_EVENT, CallSpace::Local, R_BLUEPRINT_EVENT),
        (FunctionKind::CustomThunk, server, CallSpace::Server, R_CUSTOM_THUNK),
        (FunctionKind::Wildcard, server, CallSpace::Server, R_WILDCARD),
        (FunctionKind::Native, FUNC_NATIVE, CallSpace::Local, R_NATIVE_FUNCTION),
    ] {
        let probe = FunctionDef {
            flags,
            callspace,
            ..function("Probe", kind, vec![])
        };
        let error = function_entry(&probe).err().expect("must reject ambiguous dispatch");
        assert!(error.starts_with(reason), "{error}");
    }
}

#[test]
fn static_and_returning_rpcs_stay_on_the_network_route() {
    let server = FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER;
    let static_rpc = FunctionDef {
        flags: server | FUNC_STATIC,
        callspace: CallSpace::Server,
        ..function("StaticRpc", FunctionKind::Rpc, Vec::new())
    };
    let error = function_entry(&static_rpc).err().expect("a static RPC has no InvokeRpc target");
    assert!(error.starts_with(R_RPC_CALLSPACE), "{error}");
    assert!(error.contains("rpc-static"), "{error}");

    let returning = FunctionDef {
        flags: server,
        callspace: CallSpace::Server,
        output: Some(TypeRef::Int32),
        ..function("ReturningRpc", FunctionKind::Rpc, Vec::new())
    };
    let error = function_entry(&returning).err().expect("an RPC cannot publish a return value");
    assert!(error.starts_with(R_RPC_CALLSPACE), "{error}");
    assert!(error.contains("rpc-sync-return"), "{error}");
}

/// `rpc_entry` 只接受与声明 callspace 一致的唯一网络目标，并按完整身份记录排除原因。
#[test]
fn rpc_targets_must_match_the_declared_callspace() {
    let server = FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER;
    for (flags, callspace, reason) in [
        (server, CallSpace::Client, "rpc-flags"),
        (server | FUNC_NET_CLIENT, CallSpace::Server, "rpc-flags"),
        (FUNC_NATIVE | FUNC_NET | FUNC_NET_REQUEST, CallSpace::Server, "rpc-service"),
    ] {
        let mut fixture = class("UTest", "/Script/Test.UTest");
        fixture.functions = vec![FunctionDef {
            flags,
            callspace,
            ..function("Send", FunctionKind::Rpc, Vec::new())
        }];
        let (generated, stats) = render_with_stats(&[fixture], &[], &[]).unwrap();
        assert_eq!(stats.functions, 0);
        assert!(stats.typed_thunk_adapters.is_empty());
        assert_eq!(stats.rpc_exclusions.len(), 1);
        let exclusion = &stats.rpc_exclusions[0];
        assert!(exclusion.starts_with("/Script/Test.UTest::Send: rpc-callspace:"), "{exclusion}");
        assert!(exclusion.contains(reason), "{exclusion}");
        assert!(!generated.contains("fn send("));
    }
}

/// `WithValidation` 在 UE 5.8 中记为发送函数上的 `FUNC_NetValidate`；只有单独反射的
/// `_Validate` 回调不是可发送入口。
#[test]
fn validation_flag_keeps_the_sender_and_excludes_only_the_callback() {
    let validated = FUNC_NATIVE | FUNC_NET | FUNC_NET_SERVER | FUNC_NET_VALIDATE;
    let sender = FunctionDef {
        flags: validated,
        callspace: CallSpace::Server,
        params: vec![param("Value", TypeRef::Int32, ParamDirection::In)],
        ..function("ServerRestartPlayer", FunctionKind::Rpc, Vec::new())
    };
    assert!(matches!(function_entry(&sender), Ok(Entry::Rpc)));

    let callback = FunctionDef {
        flags: validated,
        callspace: CallSpace::Server,
        output: Some(TypeRef::Bool),
        params: vec![param("Value", TypeRef::Int32, ParamDirection::In)],
        ..function("ServerRestartPlayer_Validate", FunctionKind::Rpc, Vec::new())
    };
    let error = function_entry(&callback).err().expect("reflected validate callback");
    assert!(error.starts_with(R_RPC_CALLSPACE), "{error}");
    assert!(error.contains("rpc-validate"), "{error}");
    assert!(!error.contains("rpc-flags"), "{error}");
}

/// A concrete reflected signature is not a contract for a custom thunk, and a
/// metadata hint is enough to reject even when its properties look concrete.
#[test]
fn concrete_thunk_and_wildcard_signatures_never_become_ordinary_frames() {
    let concrete = || vec![param("Value", TypeRef::Int32, ParamDirection::In)];

    let mut thunk = function("ConcreteThunk", FunctionKind::CustomThunk, concrete());
    thunk.output = Some(TypeRef::Int32);
    let reason = function_entry(&thunk).err().expect("custom thunk must be rejected");
    assert!(reason.starts_with(R_CUSTOM_THUNK), "{reason}");
    assert!(reason.contains("requires an explicit typed adapter"), "{reason}");

    // The boolean hint is normalized into the same entry kind by the parser, but
    // a hand-written FunctionDef must also be rejected through function_entry.
    let mut hinted = function("HintedThunk", FunctionKind::Normal, concrete());
    hinted.metadata.insert("cUsToMtHuNk".to_string(), String::new());
    assert!(
        function_entry(&hinted)
            .err()
            .expect("metadata hint must be rejected")
            .starts_with(R_CUSTOM_THUNK)
    );

    // CustomThunk takes precedence over a simultaneous wildcard hint.
    let mut both = function("ThunkWildcard", FunctionKind::CustomThunk, concrete());
    both.metadata.insert("ArrayParm".to_string(), "Value".to_string());
    assert!(
        function_entry(&both).err().expect("custom thunk must win").starts_with(R_CUSTOM_THUNK)
    );

    let mut wildcard_kind = function("WildcardKind", FunctionKind::Wildcard, concrete());
    wildcard_kind.output = Some(TypeRef::Int32);
    assert!(
        function_entry(&wildcard_kind)
            .err()
            .expect("wildcard kind must be rejected")
            .starts_with(R_WILDCARD)
    );

    let mut wildcard_metadata = function("WildcardMetadata", FunctionKind::Normal, concrete());
    wildcard_metadata.metadata.insert("customStructureParam".to_string(), "Value".to_string());
    assert!(
        function_entry(&wildcard_metadata)
            .err()
            .expect("wildcard metadata must be rejected")
            .starts_with(R_WILDCARD)
    );

    // Keys that narrow a pin without replacing its reflected storage type are
    // outside the wildcard set; the ordinary instance entry remains available.
    let mut determined = function("DeterminedOutput", FunctionKind::Normal, concrete());
    determined.metadata.insert("DeterminesOutputType".to_string(), "Value".to_string());
    assert!(function_entry(&determined).is_ok());
}

#[test]
fn a_default_does_not_bypass_typed_thunk_validation() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    let count = ParamDef {
        default: Some(DefaultValue::Integer(1)),
        ..param("Count", TypeRef::Int32, ParamDirection::In)
    };
    fixture.functions.push(FunctionDef {
        flags: FUNC_NATIVE | FUNC_STATIC,
        metadata: BTreeMap::from([(
            "RurealTypedThunk".into(),
            "/Script/Engine.KismetArrayLibrary::Array_Add".into(),
        )]),
        output: Some(TypeRef::Int32),
        ..function("ArrayAddInt", FunctionKind::Static, vec![count])
    });
    fixture.functions.push(function("Keep", FunctionKind::Normal, vec![]));

    let (generated, stats) = render_with_stats(&[fixture], &[], &[]).unwrap();
    assert_eq!(stats.functions, 1);
    assert!(stats.typed_thunk_adapters.is_empty());
    assert!(generated.contains("pub fn keep(&self)"));
    assert!(!generated.contains("ArrayAddInt"));
    assert!(!generated.contains("array_add_int"));
}

/// 适配器准入即使绕过解析层也必须是本地静态原生入口。
#[test]
fn typed_thunk_adapters_require_a_local_static_native_entry() {
    let library = class("URsTypedThunkLibrary", "/Script/Rureal.RsTypedThunkLibrary");
    let adapter = FunctionDef {
        flags: FUNC_NATIVE | FUNC_STATIC,
        metadata: BTreeMap::from([(
            "RurealTypedThunk".into(),
            "/Script/Engine.KismetArrayLibrary::Array_Add".into(),
        )]),
        ..function("ArrayAddInt", FunctionKind::Static, Vec::new())
    };
    for (label, candidate) in [
        (
            "remote callspace",
            FunctionDef {
                callspace: CallSpace::Server,
                ..adapter.clone()
            },
        ),
        (
            "instance entry",
            FunctionDef {
                kind: FunctionKind::Normal,
                ..adapter.clone()
            },
        ),
        (
            "missing native",
            FunctionDef {
                flags: FUNC_STATIC,
                ..adapter.clone()
            },
        ),
        (
            "missing static flag",
            FunctionDef {
                flags: FUNC_NATIVE,
                ..adapter.clone()
            },
        ),
    ] {
        let error = crate::typed_thunk::validate(&library, &candidate)
            .err()
            .unwrap_or_else(|| panic!("{label} must be rejected"));
        assert!(error.contains("local static native"), "{label}: {error}");
    }
}

#[test]
fn generates_default_wrappers_for_trailing_inputs() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.functions = vec![function(
        "Probe",
        FunctionKind::Normal,
        vec![
            param("Count", TypeRef::Int32, ParamDirection::In),
            ParamDef {
                default: Some(DefaultValue::Float(1.5)),
                ..param("Scale", TypeRef::Float, ParamDirection::In)
            },
            ParamDef {
                default: Some(DefaultValue::String("hi".to_string())),
                ..param("Label", TypeRef::String, ParamDirection::In)
            },
        ],
    )];
    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    assert!(generated.contains("pub fn probe_with_defaults(&self, count: i32) -> Option<()>"));
    assert!(generated.contains("self.probe(count, 1.5_f32, \"hi\")"));
}

#[test]
fn ambiguous_cpp_integer_stays_explicit_before_a_known_default() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.functions = vec![function(
        "Probe",
        FunctionKind::Normal,
        vec![
            ParamDef {
                default: Some(DefaultValue::Cpp("010".into())),
                ..param("Count", TypeRef::Int32, ParamDirection::In)
            },
            ParamDef {
                default: Some(DefaultValue::Cpp("0.5".into())),
                ..param("Scale", TypeRef::Float, ParamDirection::In)
            },
        ],
    )];
    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    assert!(generated.contains("pub fn probe(&self, count: i32, scale: f32)"));
    assert!(generated.contains("pub fn probe_with_defaults(&self, count: i32)"));
    assert!(generated.contains("self.probe(count, 0.5_f32)"));
}

#[test]
fn does_not_generate_default_wrappers_around_out_parameters() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.functions = vec![function(
        "Configure",
        FunctionKind::Normal,
        vec![
            param("Count", TypeRef::Int32, ParamDirection::In),
            ParamDef {
                default: Some(DefaultValue::Float(1.5)),
                ..param("Scale", TypeRef::Float, ParamDirection::In)
            },
            param("OutValue", TypeRef::Double, ParamDirection::Out),
        ],
    )];
    let generated = render(&[fixture], &[], &[]).expect("render succeeds");
    assert!(
        generated.contains("pub fn configure(&self, count: i32, scale: f32, out_value: &mut f64)")
    );
    assert!(!generated.contains("configure_with_defaults"));
}

#[test]
fn conflicting_cpp_defaults_keep_the_parameter_but_not_the_known_suffix_explicit() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.functions.push(
        crate::parse::parse_function(
            &serde_json::json!({
                "name": "Configure",
                "params": [
                    {"name": "Count", "type": {"kind": "int32"}},
                    {"name": "Scale", "type": {"kind": "float"}}
                ],
                "metadata": {"CPP_Default_Count": "1", "cpp_default_COUNT": "2",
                             "CPP_Default_Scale": "1.500e+0"}
            }),
            "test",
        )
        .unwrap(),
    );
    let generated = render(&[fixture], &[], &[]).unwrap();
    assert!(generated.contains(r#"UHT default for "Scale": CPP_Default "1.500e+0"."#));
    assert!(generated.contains("pub fn configure_with_defaults(&self, count: i32)"));
    assert!(generated.contains("self.configure(count, 1.5_f32)"));
}

#[test]
fn defaults_are_checked_against_the_parameter_type() {
    let ctx = empty_context();
    for (ty, default) in [
        (TypeRef::Int16, DefaultValue::Cpp(" -010 ".into())),
        (TypeRef::Uint32, DefaultValue::Cpp("+010".into())),
        (TypeRef::Double, DefaultValue::Cpp("010".into())),
        (TypeRef::Int16, DefaultValue::Integer(32768)),
        (TypeRef::Uint16, DefaultValue::Integer(-1)),
        (TypeRef::Int32, DefaultValue::Integer(i64::from(i32::MAX) + 1)),
        (TypeRef::Uint32, DefaultValue::Unsigned(u64::from(u32::MAX) + 1)),
        (TypeRef::Double, DefaultValue::Bool(true)),
        (TypeRef::Double, DefaultValue::Integer((1_i64 << 53) + 1)),
        (TypeRef::Float, DefaultValue::Integer((1_i64 << 24) + 1)),
        (TypeRef::Float, DefaultValue::Float(f64::MAX)),
        (TypeRef::Float, DefaultValue::Float(16_777_217.0)),
        (TypeRef::Float, DefaultValue::Cpp("1.6777217e7".into())),
        (TypeRef::Float, DefaultValue::Cpp("1e-60".into())),
        (TypeRef::Double, DefaultValue::Cpp("9007199254740993.0".into())),
        (TypeRef::Double, DefaultValue::Cpp("-1e-500".into())),
        (TypeRef::Float, DefaultValue::String("1.5".into())),
        (TypeRef::String, DefaultValue::Null),
        (TypeRef::Text, DefaultValue::String("localized".into())),
    ] {
        assert_eq!(default_expr(&ty, &default, &ctx), None, "{default:?}");
    }
    assert_eq!(
        default_expr(&TypeRef::Uint64, &DefaultValue::Unsigned(u64::MAX), &ctx).as_deref(),
        Some("18446744073709551615_u64")
    );
    assert_eq!(
        default_expr(&TypeRef::Int32, &DefaultValue::Cpp("-12".into()), &ctx).as_deref(),
        Some("-12_i32")
    );
    for (text, expected) in [("0.100000", "0.1_f32"), ("-0.0e-3", "-0.0_f32")] {
        let value = DefaultValue::Cpp(text.into());
        assert_eq!(default_expr(&TypeRef::Float, &value, &ctx).as_deref(), Some(expected));
    }
    assert_eq!(default_expr(&TypeRef::Int32, &DefaultValue::Cpp("1 << 3".into()), &ctx), None);
}

#[test]
fn same_name_types_and_member_collisions_get_suffixes() {
    let first = class("UTest", "/Script/First.UTest");
    let mut second = class("UTest", "/Script/Second.UTest");
    second.properties = vec![property("Health", TypeRef::Double)];
    second.functions = vec![function("Health", FunctionKind::Normal, Vec::new())];
    let generated = render(&[first, second], &[], &[]).expect("render succeeds");
    assert!(generated.contains("pub struct UTest {"));
    assert!(generated.contains("pub struct UTest_2 {"));
    assert!(generated.contains("pub fn health(&self) -> f64"));
    assert!(generated.contains("pub fn health_2(&self) -> Option<()>"));
}

#[test]
fn enum_getters_use_the_checked_channel_without_defaults() {
    let mut fixture = class("UTest", "/Script/Test.UTest");
    fixture.properties = vec![
        property("Kind", TypeRef::Enum(TypeName::from_short("EKind"))),
        property("Kinds", TypeRef::Array(Box::new(TypeRef::Enum(TypeName::from_short("EKind"))))),
        property(
            "MaybeKind",
            TypeRef::Optional(Box::new(TypeRef::Enum(TypeName::from_short("EKind")))),
        ),
        property("KindSet", TypeRef::Set(Box::new(TypeRef::Enum(TypeName::from_short("EKind"))))),
        property(
            "KindMap",
            TypeRef::Map(
                Box::new(TypeRef::Enum(TypeName::from_short("EKind"))),
                Box::new(TypeRef::Int32),
            ),
        ),
        property("State", TypeRef::Struct(TypeName::from_short("FState"))),
        property("Count", TypeRef::Int32),
    ];
    let generated = render(
        &[fixture],
        &[structure(
            "FState",
            "/Script/Test.State",
            vec![("Kind", TypeRef::Enum(TypeName::from_short("EKind")))],
        )],
        &[enumeration("EKind", "/Script/Test.EKind", EnumUnderlying::Uint8, false)],
    )
    .expect("render succeeds");

    for method in ["kind", "kinds", "maybe_kind", "kind_set", "kind_map", "state"] {
        let header = format!("pub fn {method}(&self) -> Option<");
        assert!(generated.contains(&header), "missing checked getter {method}");
        let (_, rest) = generated.split_once(&format!("pub fn {method}(&self)")).unwrap();
        let (body, _) = rest.split_once("\n    }\n").unwrap();
        assert!(body.contains("::try_read_property("), "unchecked {method}: {body}");
        assert!(!body.contains("::read_property("), "infallible {method}: {body}");
        assert!(!body.contains("unwrap_or"), "default substitution in {method}");
    }
    assert!(generated.contains("pub fn count(&self) -> i32"));
    let (_, count) = generated.split_once("pub fn count(&self)").unwrap();
    let (count_body, _) = count.split_once("\n    }\n").unwrap();
    assert!(count_body.contains("::read_property("));

    let (_, state_impl) =
        generated.split_once("impl rureal_core::script::value::RurealValue for FState").unwrap();
    let (state_impl, _) =
        state_impl.split_once("impl rureal_core::script::value::ToOwnedScriptValue").unwrap();
    assert!(state_impl.contains("fn try_read_property("));
    assert!(
        state_impl
            .contains("<EKind as rureal_core::script::value::RurealValue>::try_read_property(")
    );
    assert!(state_impl.contains("?,"));
}

#[test]
fn struct_with_enum_field_round_trips_through_property_paths() {
    let generated = render(
        &[],
        &[structure(
            "FState",
            "/Script/Test.State",
            vec![
                ("Kind", TypeRef::Enum(TypeName::from_short("EKind"))),
                ("ExactValue", TypeRef::Int64),
            ],
        )],
        &[enumeration("EKind", "/Script/Test.EKind", EnumUnderlying::Uint8, false)],
    )
    .expect("render succeeds");
    assert!(generated.contains("pub struct FState"));
    assert!(generated.contains("pub kind: EKind"));
    assert!(generated.contains("impl rureal_core::script::value::RurealValue for FState"));
    assert!(generated.contains("fn try_read_property("));
    assert!(generated.contains("path.with_field(\"Kind\")"));
    assert!(generated.contains("encoder.node(Self::KIND, |encoder| {"));
    assert!(generated.contains("encoder.field(\"Kind\", |encoder| encoder.value(&self.kind))"));
    assert!(
        generated.contains(
            "&& encoder.field(\"ExactValue\", |encoder| encoder.value(&self.exact_value))"
        )
    );
    assert!(generated.contains(concat!(
        "encoder.leaf(",
        "rureal_core::script::value::ToOwnedScriptValue::to_owned_script_value(self))"
    )));
}

#[test]
fn unsupported_structs_are_isolated_and_dependencies_fail_with_reasons() {
    let generated =
        render(&[], &[structure("FBad", "/Script/Test.Bad", vec![("Name", TypeRef::String)])], &[])
            .expect("unsupported struct is skipped");
    assert!(!generated.contains("struct FBad"));

    let missing = function(
        "UsesMissing",
        FunctionKind::Normal,
        vec![param("Value", TypeRef::Struct(TypeName::from_short("FMissing")), ParamDirection::In)],
    );
    let ctx = empty_context();
    let error = validate_function(&missing, &ctx).err().unwrap();
    assert!(error.starts_with(R_STRUCT_LAYOUT), "unexpected reason: {error}");

    let missing_export = function(
        "UsesMissingExport",
        FunctionKind::Normal,
        vec![param(
            "Value",
            TypeRef::Struct(TypeName::from_path("/Script/Test.FMissing")),
            ParamDirection::In,
        )],
    );
    let error = validate_function(&missing_export, &ctx).err().unwrap();
    assert!(error.starts_with(R_MISSING_STRUCT), "unexpected reason: {error}");

    let optional = function(
        "Optional",
        FunctionKind::Normal,
        vec![param("Value", TypeRef::Optional(Box::new(TypeRef::Int32)), ParamDirection::In)],
    );
    let error = validate_function(&optional, &ctx).err().unwrap();
    assert!(error.starts_with(R_OPTIONAL_FRAME));

    let float_key = function(
        "FloatKey",
        FunctionKind::Normal,
        vec![param(
            "Values",
            TypeRef::Map(Box::new(TypeRef::Float), Box::new(TypeRef::Int32)),
            ParamDirection::In,
        )],
    );
    let error = validate_function(&float_key, &ctx).err().unwrap();
    assert!(error.starts_with(R_FLOAT_MAP_KEY));
}
