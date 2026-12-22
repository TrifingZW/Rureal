#[allow(dead_code)]
#[path = "../build_type_capabilities.rs"]
mod schema;

use rureal_sys::type_rules::*;

const SCRIPT_TYPES: &str = include_str!("../script_types.inl");
const CAPABILITIES: &str = include_str!("../type_capabilities.inl");

const PREVIOUS_TRAITS: &[(&str, u16)] = &[
    ("Int32", 34684),
    ("Float", 34684),
    ("Double", 34684),
    ("Bool", 34620),
    ("UInt8", 34684),
    ("String", 34620),
    ("Name", 34620),
    ("Object", 4924),
    ("Struct", 2828),
    ("Delegate", 0),
    ("Array", 16646),
    ("Map", 16646),
    ("Set", 16646),
    ("Interface", 4412),
    ("Enum", 9020),
    ("Class", 4924),
    ("Text", 316),
    ("SoftObject", 60),
    ("SoftClass", 60),
    ("Optional", 774),
    ("DelegateSingle", 0),
    ("Int64", 34684),
    ("UInt64", 34684),
    ("Int16", 34684),
    ("UInt16", 34684),
    ("Int8", 34684),
    ("WeakObject", 828),
    ("Utf8String", 34620),
    ("LazyObject", 828),
    ("FieldPath", 40),
    ("UInt32", 1852),
];

const CAPABILITY_CONSTANTS: &[(&str, u32, u16)] = &[
    ("TypeTree", 1, TYPE_CAPABILITY_TYPE_TREE),
    ("ScriptCall", 2, TYPE_CAPABILITY_SCRIPT_CALL),
    ("FlatSignature", 3, TYPE_CAPABILITY_FLAT_SIGNATURE),
    ("OptionalPayload", 4, TYPE_CAPABILITY_OPTIONAL_PAYLOAD),
    ("GeneratedElementTag", 5, TYPE_CAPABILITY_GENERATED_ELEMENT_TAG),
    ("UhtMirrorField", 6, TYPE_CAPABILITY_UHT_MIRROR_FIELD),
    ("Known", 7, TYPE_CAPABILITY_KNOWN),
    ("PropertyReplacement", 8, TYPE_CAPABILITY_PROPERTY_REPLACEMENT),
    ("PropertyReplacementHash", 9, TYPE_CAPABILITY_PROPERTY_REPLACEMENT_HASH),
    ("DetachableFrameLeaf", 10, TYPE_CAPABILITY_DETACHABLE_FRAME_LEAF),
    ("ForwardFrameStruct", 11, TYPE_CAPABILITY_FORWARD_FRAME_STRUCT),
    ("ForwardFrameReference", 12, TYPE_CAPABILITY_FORWARD_FRAME_REFERENCE),
    ("ForwardFrameEnum", 13, TYPE_CAPABILITY_FORWARD_FRAME_ENUM),
    ("ForwardFrameContainer", 14, TYPE_CAPABILITY_FORWARD_FRAME_CONTAINER),
    ("ForwardFrameContainerElement", 15, TYPE_CAPABILITY_FORWARD_FRAME_CONTAINER_ELEMENT),
];

fn script_type_rows() -> Vec<(String, u32)> {
    SCRIPT_TYPES
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .map(|line| {
            let fields: Vec<_> = line
                .strip_prefix("RUREAL_SCRIPT_TYPE(")
                .and_then(|line| line.strip_suffix(')'))
                .expect("script type row")
                .split(',')
                .map(str::trim)
                .collect();
            assert_eq!(fields.len(), 5, "script type row fields: {line}");
            (fields[0].to_string(), fields[2].parse::<u32>().expect("script type wire tag"))
        })
        .collect()
}

#[test]
fn manifest_covers_every_script_type_kind_once() {
    let manifest = schema::parse(CAPABILITIES).expect("parse type capability manifest");
    let kinds: Vec<String> = script_type_rows().into_iter().map(|(kind, _)| kind).collect();
    schema::validate_kinds(&manifest, &kinds).expect("manifest kinds match script types");
    assert_eq!(manifest.memberships.len(), kinds.len());
    assert_eq!(manifest.capabilities.len(), CAPABILITY_CONSTANTS.len());
}

#[test]
fn computed_masks_match_previous_decimal_values() {
    let manifest = schema::parse(CAPABILITIES).expect("parse type capability manifest");
    let masks = schema::masks(&manifest);
    let kinds = script_type_rows();
    assert_eq!(masks.len(), kinds.len());
    assert_eq!(PREVIOUS_TRAITS.len(), kinds.len());
    for (kind, value) in PREVIOUS_TRAITS {
        assert_eq!(masks.get(*kind).copied(), Some(*value), "capability mask for {kind}");
    }
    for (kind, _) in &kinds {
        assert!(masks.contains_key(kind), "missing capability mask for {kind}");
    }
}

#[test]
fn generated_capability_constants_match_manifest_bits() {
    let manifest = schema::parse(CAPABILITIES).expect("parse type capability manifest");
    for (name, bit, value) in CAPABILITY_CONSTANTS {
        let definition = manifest
            .capabilities
            .iter()
            .find(|capability| capability.name == *name)
            .unwrap_or_else(|| panic!("missing capability definition for {name}"));
        assert_eq!(definition.bit, *bit, "manifest bit for {name}");
        assert_eq!(*value, 1u16 << *bit, "generated constant for {name}");
    }
}

#[test]
fn generated_type_kind_methods_match_manifest_masks() {
    let manifest = schema::parse(CAPABILITIES).expect("parse type capability manifest");
    let masks = schema::masks(&manifest);
    for (kind, tag) in script_type_rows() {
        let type_kind = TypeKind::from_wire_tag(tag)
            .unwrap_or_else(|| panic!("missing TypeKind for wire tag {tag}"));
        let mask = masks[&kind];
        assert_eq!(
            type_kind.has_generated_element_tag(),
            mask & TYPE_CAPABILITY_GENERATED_ELEMENT_TAG != 0,
            "generated element tag: {kind}"
        );
        assert_eq!(
            type_kind.needs_type_tree(),
            mask & TYPE_CAPABILITY_TYPE_TREE != 0,
            "type tree: {kind}"
        );
        assert_eq!(
            type_kind.is_script_call_slot(),
            mask & TYPE_CAPABILITY_SCRIPT_CALL != 0,
            "script call slot: {kind}"
        );
        assert_eq!(
            type_kind.is_flat_signature_slot(),
            mask & TYPE_CAPABILITY_FLAT_SIGNATURE != 0,
            "flat signature slot: {kind}"
        );
        assert_eq!(
            type_kind.is_optional_payload(),
            mask & TYPE_CAPABILITY_OPTIONAL_PAYLOAD != 0,
            "optional payload: {kind}"
        );
        assert_eq!(
            type_kind.supports_property_replacement(),
            mask & TYPE_CAPABILITY_PROPERTY_REPLACEMENT != 0,
            "property replacement: {kind}"
        );
        assert_eq!(
            type_kind.supports_property_replacement_hash(),
            mask & TYPE_CAPABILITY_PROPERTY_REPLACEMENT_HASH != 0,
            "property replacement hash: {kind}"
        );
        assert_eq!(
            type_kind.is_detachable_frame_leaf(),
            mask & TYPE_CAPABILITY_DETACHABLE_FRAME_LEAF != 0,
            "detachable frame leaf: {kind}"
        );
        assert_eq!(
            type_kind.is_forward_frame_struct(),
            mask & TYPE_CAPABILITY_FORWARD_FRAME_STRUCT != 0,
            "forward frame struct: {kind}"
        );
        assert_eq!(
            type_kind.is_forward_frame_reference(),
            mask & TYPE_CAPABILITY_FORWARD_FRAME_REFERENCE != 0,
            "forward frame reference: {kind}"
        );
        assert_eq!(
            type_kind.is_forward_frame_enum(),
            mask & TYPE_CAPABILITY_FORWARD_FRAME_ENUM != 0,
            "forward frame enum: {kind}"
        );
        assert_eq!(
            type_kind.is_forward_frame_container(),
            mask & TYPE_CAPABILITY_FORWARD_FRAME_CONTAINER != 0,
            "forward frame container: {kind}"
        );
        assert_eq!(
            type_kind.is_forward_frame_container_element(),
            mask & TYPE_CAPABILITY_FORWARD_FRAME_CONTAINER_ELEMENT != 0,
            "forward frame container element: {kind}"
        );
        assert_eq!(
            type_kind.has_capability(TYPE_CAPABILITY_UHT_MIRROR_FIELD),
            mask & TYPE_CAPABILITY_UHT_MIRROR_FIELD != 0,
            "UHT mirror field: {kind}"
        );
    }
}

#[test]
fn build_parser_rejects_invalid_manifests() {
    let valid = "RUREAL_TYPE_CAPABILITY(A, 1, \"a\")\n\
                 RUREAL_TYPE_CAPABILITY(B, 2, \"b\")\n\
                 RUREAL_TYPE_CAPABILITIES(Int, A | B)\n";
    let manifest = schema::parse(valid).expect("valid manifest");
    assert_eq!(schema::masks(&manifest).get("Int"), Some(&6));

    let empty = "RUREAL_TYPE_CAPABILITY(A, 1, \"a\")\n\
                 RUREAL_TYPE_CAPABILITIES(Delegate, 0)\n";
    let manifest = schema::parse(empty).expect("empty membership");
    assert_eq!(schema::masks(&manifest).get("Delegate"), Some(&0));

    for invalid in [
        "RUREAL_TYPE_CAPABILITY(A, 2, \"a\")\nRUREAL_TYPE_CAPABILITY(A, 4, \"b\")\n",
        "RUREAL_TYPE_CAPABILITY(A, 2, \"a\")\nRUREAL_TYPE_CAPABILITY(B, 2, \"b\")\n",
        "RUREAL_TYPE_CAPABILITY(A, 0, \"a\")\n",
        "RUREAL_TYPE_CAPABILITY(A, 16, \"a\")\n",
        "RUREAL_TYPE_CAPABILITY(A, 2, \"a\")\nRUREAL_TYPE_CAPABILITIES(Int, B)\n",
        "RUREAL_TYPE_CAPABILITY(A, 2, \"a\")\nRUREAL_TYPE_CAPABILITIES(Int, A)\nRUREAL_TYPE_CAPABILITIES(Int, A)\n",
        "RUREAL_TYPE_CAPABILITY(A, 2, \"a\")\nRUREAL_TYPE_CAPABILITIES(Int, A | A)\n",
        "RUREAL_TYPE_CAPABILITY(A, 2, \"a\")\nRUREAL_TYPE_CAPABILITIES(Int, A |)\n",
        "RUREAL_TYPE_CAPABILITY(A, 2, a)\n",
        "RUREAL_TYPE_CAPABILITY(1A, 2, \"a\")\n",
        "RUREAL_TYPE_CAPABILITY(A)\n",
        "RUREAL_TYPE_UNKNOWN(A, 2, \"a\")\n",
    ] {
        assert!(schema::parse(invalid).is_err(), "parser accepted invalid manifest: {invalid}");
    }

    let manifest = schema::parse(valid).expect("valid manifest");
    assert!(schema::validate_kinds(&manifest, &["Int".to_string(), "Float".to_string()]).is_err());
    assert!(schema::validate_kinds(&manifest, &["Int".to_string()]).is_ok());
    assert!(schema::validate_kinds(&manifest, &[]).is_err());
}
