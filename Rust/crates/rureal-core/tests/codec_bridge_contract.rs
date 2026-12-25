//! Codec bridge layout, schema, and type-capability drift checks.

use core::mem::{align_of, offset_of, size_of};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use rureal_core::ScriptErrorCode;
use rureal_core::rureal_sys as sys;
use rureal_core::script::codec;

fn manifest_file(relative: &str) -> String {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn split_fields(row: &str, macro_name: &str) -> Vec<String> {
    let body = row
        .strip_prefix(macro_name)
        .and_then(|rest| rest.strip_prefix('('))
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or_else(|| panic!("invalid schema row: {row}"));
    let (mut quoted, mut escaped, mut depth, mut start) = (false, false, 0_i32, 0_usize);
    let mut fields = Vec::new();
    for (index, ch) in body.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        match ch {
            '"' => quoted = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                fields.push(body[start..index].trim().to_string());
                start = index + 1;
            }
            _ => {}
        }
    }
    fields.push(body[start..].trim().to_string());
    fields
}

fn schema_rows(source: &str, macro_name: &str) -> Vec<Vec<String>> {
    source
        .lines()
        .map(str::trim)
        .filter(|row| row.starts_with(macro_name))
        .map(|row| split_fields(row, macro_name))
        .collect()
}

#[test]
fn codec_mirror_layout_matches_cpp_static_asserts() {
    assert_eq!(size_of::<sys::RsValueError>(), 32);
    assert_eq!(align_of::<sys::RsValueError>(), 8);
    assert_eq!(offset_of!(sys::RsValueError, code), 0);
    assert_eq!(offset_of!(sys::RsValueError, message), 8);
    assert_eq!(offset_of!(sys::RsValueError, codec), 16);
    assert_eq!(offset_of!(sys::RsValueError, index), 24);

    assert_eq!(size_of::<sys::RsValueSlot>(), 24);
    assert_eq!(offset_of!(sys::RsValueSlot, data), 0);
    assert_eq!(offset_of!(sys::RsValueSlot, size), 8);
    assert_eq!(offset_of!(sys::RsValueSlot, codec), 16);

    assert_eq!(size_of::<sys::RsValuePayload>(), 56);
    assert_eq!(offset_of!(sys::RsValuePayload, bits), 0);
    assert_eq!(offset_of!(sys::RsValuePayload, number), 8);
    assert_eq!(offset_of!(sys::RsValuePayload, object_id), 16);
    assert_eq!(offset_of!(sys::RsValuePayload, text), 24);
    assert_eq!(offset_of!(sys::RsValuePayload, out_text), 32);
    assert_eq!(offset_of!(sys::RsValuePayload, capacity), 40);
    assert_eq!(offset_of!(sys::RsValuePayload, text_length), 44);
    assert_eq!(offset_of!(sys::RsValuePayload, count), 48);
    assert_eq!(offset_of!(sys::RsValuePayload, is_set), 52);

    assert_eq!(size_of::<sys::RsValueContext>(), 40);
    assert_eq!(offset_of!(sys::RsValueContext, codec), 0);
    assert_eq!(offset_of!(sys::RsValueContext, kind), 8);
    assert_eq!(offset_of!(sys::RsValueContext, mode), 12);
    assert_eq!(offset_of!(sys::RsValueContext, descriptor), 16);
    assert_eq!(offset_of!(sys::RsValueContext, host), 24);
    assert_eq!(offset_of!(sys::RsValueContext, index), 32);
    assert_eq!(offset_of!(sys::RsValueContext, access), 36);

    assert_eq!(size_of::<sys::RsValueStructField>(), 24);
    assert_eq!(offset_of!(sys::RsValueStructField, name), 0);
    assert_eq!(offset_of!(sys::RsValueStructField, offset), 8);
    assert_eq!(offset_of!(sys::RsValueStructField, codec), 16);

    assert_eq!(size_of::<sys::RsValueStructLayout>(), 24);
    assert_eq!(offset_of!(sys::RsValueStructLayout, fields), 0);
    assert_eq!(offset_of!(sys::RsValueStructLayout, field_count), 8);
    assert_eq!(offset_of!(sys::RsValueStructLayout, size), 12);
    assert_eq!(offset_of!(sys::RsValueStructLayout, alignment), 16);

    assert_eq!(size_of::<sys::RsValueContainerRequest>(), 72);
    assert_eq!(offset_of!(sys::RsValueContainerRequest, op), 0);
    assert_eq!(offset_of!(sys::RsValueContainerRequest, index), 4);
    assert_eq!(offset_of!(sys::RsValueContainerRequest, length), 8);
    assert_eq!(offset_of!(sys::RsValueContainerRequest, access), 12);
    assert_eq!(offset_of!(sys::RsValueContainerRequest, entry), 16);
    assert_eq!(offset_of!(sys::RsValueContainerRequest, key), 40);
    assert_eq!(offset_of!(sys::RsValueContainerRequest, out_count), 64);

    assert_eq!(size_of::<sys::RsValueCodec>(), 80);
    assert_eq!(align_of::<sys::RsValueCodec>(), 8);
    assert_eq!(offset_of!(sys::RsValueCodec, kind), 0);
    assert_eq!(offset_of!(sys::RsValueCodec, size), 4);
    assert_eq!(offset_of!(sys::RsValueCodec, alignment), 8);
    assert_eq!(offset_of!(sys::RsValueCodec, flags), 12);
    assert_eq!(offset_of!(sys::RsValueCodec, read), 16);
    assert_eq!(offset_of!(sys::RsValueCodec, write), 24);
    assert_eq!(offset_of!(sys::RsValueCodec, clone), 32);
    assert_eq!(offset_of!(sys::RsValueCodec, container), 40);
    assert_eq!(offset_of!(sys::RsValueCodec, element), 48);
    assert_eq!(offset_of!(sys::RsValueCodec, key), 56);
    assert_eq!(offset_of!(sys::RsValueCodec, struct_layout), 64);
    assert_eq!(offset_of!(sys::RsValueCodec, payload_offset), 72);

    assert_eq!(size_of::<sys::RsValueText>(), 16);
    assert_eq!(size_of::<sys::RsValueContainer>(), 24);
    assert_eq!(size_of::<sys::RsValueDelegate>(), 16);
    assert_eq!(sys::VALUE_MODE_EXACT_OBJECT, 8);
}

#[test]
fn codec_bindings_are_unavailable_without_host() {
    let error = codec::get_builtin(sys::SCRIPT_TYPE_INT32).unwrap_err();
    assert_eq!(error.code(), ScriptErrorCode::BindingsUnavailable);
    assert_eq!(error.context().and_then(|context| context.member.as_deref()), Some("get_builtin"));
    let reset = codec::reset_registry().unwrap_err();
    assert_eq!(reset.code(), ScriptErrorCode::BindingsUnavailable);
}

const KNOWN_SCRIPT_TYPES: &[(&str, u32)] = &[
    ("SCRIPT_TYPE_INT32", sys::SCRIPT_TYPE_INT32),
    ("SCRIPT_TYPE_FLOAT", sys::SCRIPT_TYPE_FLOAT),
    ("SCRIPT_TYPE_DOUBLE", sys::SCRIPT_TYPE_DOUBLE),
    ("SCRIPT_TYPE_BOOL", sys::SCRIPT_TYPE_BOOL),
    ("SCRIPT_TYPE_UINT8", sys::SCRIPT_TYPE_UINT8),
    ("SCRIPT_TYPE_STRING", sys::SCRIPT_TYPE_STRING),
    ("SCRIPT_TYPE_NAME", sys::SCRIPT_TYPE_NAME),
    ("SCRIPT_TYPE_OBJECT", sys::SCRIPT_TYPE_OBJECT),
    ("SCRIPT_TYPE_STRUCT", sys::SCRIPT_TYPE_STRUCT),
    ("SCRIPT_TYPE_DELEGATE", sys::SCRIPT_TYPE_DELEGATE),
    ("SCRIPT_TYPE_ARRAY", sys::SCRIPT_TYPE_ARRAY),
    ("SCRIPT_TYPE_MAP", sys::SCRIPT_TYPE_MAP),
    ("SCRIPT_TYPE_SET", sys::SCRIPT_TYPE_SET),
    ("SCRIPT_TYPE_INTERFACE", sys::SCRIPT_TYPE_INTERFACE),
    ("SCRIPT_TYPE_ENUM", sys::SCRIPT_TYPE_ENUM),
    ("SCRIPT_TYPE_CLASS", sys::SCRIPT_TYPE_CLASS),
    ("SCRIPT_TYPE_TEXT", sys::SCRIPT_TYPE_TEXT),
    ("SCRIPT_TYPE_SOFT_OBJECT", sys::SCRIPT_TYPE_SOFT_OBJECT),
    ("SCRIPT_TYPE_SOFT_CLASS", sys::SCRIPT_TYPE_SOFT_CLASS),
    ("SCRIPT_TYPE_OPTIONAL", sys::SCRIPT_TYPE_OPTIONAL),
    ("SCRIPT_TYPE_DELEGATE_SINGLE", sys::SCRIPT_TYPE_DELEGATE_SINGLE),
    ("SCRIPT_TYPE_INT64", sys::SCRIPT_TYPE_INT64),
    ("SCRIPT_TYPE_UINT64", sys::SCRIPT_TYPE_UINT64),
    ("SCRIPT_TYPE_INT16", sys::SCRIPT_TYPE_INT16),
    ("SCRIPT_TYPE_UINT16", sys::SCRIPT_TYPE_UINT16),
    ("SCRIPT_TYPE_INT8", sys::SCRIPT_TYPE_INT8),
    ("SCRIPT_TYPE_WEAK_OBJECT", sys::SCRIPT_TYPE_WEAK_OBJECT),
    ("SCRIPT_TYPE_UTF8_STRING", sys::SCRIPT_TYPE_UTF8_STRING),
    ("SCRIPT_TYPE_LAZY_OBJECT", sys::SCRIPT_TYPE_LAZY_OBJECT),
    ("SCRIPT_TYPE_FIELD_PATH", sys::SCRIPT_TYPE_FIELD_PATH),
    ("SCRIPT_TYPE_UINT32", sys::SCRIPT_TYPE_UINT32),
];

const EXPECTED_CAPABILITY_MASKS: &[(&str, u16)] = &[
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

#[test]
fn script_type_and_capability_manifests_match_rust_and_cpp_sources() {
    let script_types = manifest_file("../rureal-sys/script_types.inl");
    let rows = schema_rows(&script_types, "RUREAL_SCRIPT_TYPE");
    assert_eq!(rows.len(), KNOWN_SCRIPT_TYPES.len());

    let mut parsed_constants = BTreeMap::new();
    let mut kinds = BTreeSet::new();
    for fields in &rows {
        assert_eq!(fields.len(), 5, "script type row fields");
        let kind = fields[0].as_str();
        let constant = fields[1].as_str();
        let tag: u32 = fields[2].parse().expect("wire tag");
        let reflection = fields[3].trim_matches('"');
        assert!(kinds.insert(kind.to_string()), "duplicate kind {kind}");
        parsed_constants.insert(constant.to_string(), tag);
        let type_kind = sys::type_rules::TypeKind::from_wire_tag(tag)
            .unwrap_or_else(|| panic!("missing TypeKind for {kind} tag {tag}"));
        assert_eq!(type_kind.wire_constant(), constant, "wire constant for {kind}");
        assert_eq!(type_kind.reflection_name(), reflection, "reflection name for {kind}");
        if !reflection.is_empty() {
            assert_eq!(
                rureal_core::handle::script_kind_name(tag),
                reflection,
                "diagnostic kind name for {kind}"
            );
        }
        if let Some((product_constant, _product_tag)) =
            KNOWN_SCRIPT_TYPES.iter().find(|(_, tag_value)| *tag_value == tag)
        {
            assert_eq!(*product_constant, constant, "constant name for tag {tag}");
        } else {
            panic!("new script type tag {tag} ({constant}) missing from audit fixture");
        }
        assert_eq!(
            parsed_constants.get(constant).copied(),
            Some(tag),
            "duplicate constant {constant}"
        );
        assert_eq!(
            rureal_sys_value(constant),
            Some(tag),
            "rureal-sys constant value drift for {constant}"
        );
    }
    assert_eq!(parsed_constants.len(), KNOWN_SCRIPT_TYPES.len());

    let capabilities = manifest_file("../rureal-sys/type_capabilities.inl");
    let capability_rows = schema_rows(&capabilities, "RUREAL_TYPE_CAPABILITY");
    let membership_rows = schema_rows(&capabilities, "RUREAL_TYPE_CAPABILITIES");
    assert_eq!(capability_rows.len(), 15);
    assert_eq!(membership_rows.len(), rows.len());

    let mut bits = BTreeMap::new();
    for fields in capability_rows {
        let name = fields[0].clone();
        let bit: u32 = fields[1].parse().expect("capability bit");
        assert!(bit > 0 && bit < 16);
        assert!(bits.insert(name, bit).is_none(), "duplicate capability");
    }

    let mut membership_masks = BTreeMap::new();
    let mut membership_kinds = BTreeSet::new();
    for fields in membership_rows {
        assert_eq!(fields.len(), 2);
        let kind = fields[0].clone();
        assert!(membership_kinds.insert(kind.clone()), "duplicate membership {kind}");
        let mask = if fields[1] == "0" {
            0_u16
        } else {
            fields[1].split('|').map(str::trim).fold(0_u16, |mask, name| {
                let bit =
                    bits.get(name).unwrap_or_else(|| panic!("unknown capability {name} on {kind}"));
                mask | (1_u16 << bit)
            })
        };
        membership_masks.insert(kind, mask);
    }
    assert_eq!(membership_kinds, kinds);
    for (kind, expected) in EXPECTED_CAPABILITY_MASKS {
        assert_eq!(
            membership_masks.get(*kind).copied(),
            Some(*expected),
            "capability mask drift for {kind}"
        );
        let tag = rows
            .iter()
            .find(|fields| fields[0] == *kind)
            .and_then(|fields| fields[2].parse::<u32>().ok())
            .expect("known kind tag");
        let type_kind = sys::type_rules::TypeKind::from_wire_tag(tag).expect("type kind");
        assert_eq!(
            type_kind.has_capability(sys::type_rules::TYPE_CAPABILITY_TYPE_TREE),
            *expected & (1 << 1) != 0,
            "TYPE_TREE bit for {kind}"
        );
        assert_eq!(
            type_kind.has_capability(sys::type_rules::TYPE_CAPABILITY_PROPERTY_REPLACEMENT),
            *expected & (1 << 8) != 0,
            "PROPERTY_REPLACEMENT bit for {kind}"
        );
    }
}

fn rureal_sys_value(constant: &str) -> Option<u32> {
    KNOWN_SCRIPT_TYPES.iter().find(|(name, _)| *name == constant).map(|(_, value)| *value)
}

const REQUIRED_CODEC_TOKENS: &[(&str, &str)] = &[
    ("ValueCodec", "*const sys::RsValueCodec"),
    ("ValueCodecOut", "*mut *const sys::RsValueCodec"),
    ("ValueErrorOut", "*mut sys::RsValueError"),
    ("ValueContext", "*const sys::RsValueContext"),
    ("ValueSlot", "*const sys::RsValueSlot"),
    ("ValueSlotOut", "*mut sys::RsValueSlot"),
    ("ValuePayload", "*const sys::RsValuePayload"),
    ("ValuePayloadOut", "*mut sys::RsValuePayload"),
    ("ValueContainerRequestOut", "*mut sys::RsValueContainerRequest"),
    ("ValueStructField", "*const sys::RsValueStructField"),
];

const EXPECTED_CODEC_BINDINGS: &[(&str, &str)] = &[
    (
        "ValueCodecGetBuiltin",
        "Bind_RsScript_ValueCodecGetBuiltin_v1_bool_u32_valuecodecout_valueerrorout_c64",
    ),
    (
        "ValueCodecComposeContainer",
        "Bind_RsScript_ValueCodecComposeContainer_v1_bool_u32_valuecodec_valuecodec_valuecodecout_valueerrorout_c64",
    ),
    (
        "ValueCodecComposeStruct",
        "Bind_RsScript_ValueCodecComposeStruct_v1_bool_valuestructfield_i32_valuecodecout_valueerrorout_c64",
    ),
    (
        "ValueCodecReadValue",
        "Bind_RsScript_ValueCodecReadValue_v1_bool_valuecontext_valueslot_valuepayloadout_valueerrorout_c64",
    ),
    (
        "ValueCodecWriteValue",
        "Bind_RsScript_ValueCodecWriteValue_v1_bool_valuecontext_valueslotout_valuepayload_valueerrorout_c64",
    ),
    (
        "ValueCodecCloneValue",
        "Bind_RsScript_ValueCodecCloneValue_v1_bool_valuecontext_valueslot_valueslotout_valueerrorout_c64",
    ),
    (
        "ValueCodecGetValueSize",
        "Bind_RsScript_ValueCodecGetValueSize_v1_bool_valuecontext_valueslot_i32out_valueerrorout_c64",
    ),
    (
        "ValueCodecContainerOp",
        "Bind_RsScript_ValueCodecContainerOp_v1_bool_valuecontext_valueslot_valuecontainerrequestout_valueerrorout_c64",
    ),
    ("ValueCodecValidate", "Bind_RsScript_ValueCodecValidate_v1_bool_valuecodec_valueerrorout_c64"),
    ("ValueCodecResetRegistry", "Bind_RsScript_ValueCodecResetRegistry_v1_bool_c64"),
    (
        "ValueCodecComposeContainerOwned",
        "Bind_RsScript_ValueCodecComposeContainerOwned_v1_bool_u32_valuecodec_valuecodec_u64_valuecodecout_valueerrorout_c64",
    ),
    (
        "ValueCodecComposeStructOwned",
        "Bind_RsScript_ValueCodecComposeStructOwned_v1_bool_valuestructfield_i32_u64_valuecodecout_valueerrorout_c64",
    ),
    (
        "ValueCodecDescribe",
        "Bind_RsScript_ValueCodecDescribe_v1_bool_valuecodec_u32out_i32out_i32out_u32out_valueerrorout_c64",
    ),
];

const EXPECTED_HANDLE_BINDINGS: &[(&str, &str)] = &[
    ("GetHandleRegistryEpoch", "Bind_RsScript_GetHandleRegistryEpoch_v1_u64_c64"),
    (
        "ResolveTypeHandle",
        "Bind_RsScript_ResolveTypeHandle_v1_bool_utf8_i32_u32out_u64out_i32out_i32out_c64",
    ),
    (
        "ResolveMemberHandle",
        "Bind_RsScript_ResolveMemberHandle_v1_bool_u32_u64_utf8_i32_u32out_u64out_i32out_c64",
    ),
    ("ValidateTypeHandle", "Bind_RsScript_ValidateTypeHandle_v1_i32_u32_u64_c64"),
    ("ValidateMemberHandle", "Bind_RsScript_ValidateMemberHandle_v1_i32_u32_u32_u64_c64"),
];

#[test]
fn keyed_handle_and_codec_bindings_are_canonical_and_typed() {
    let types_source = manifest_file("keyed_binding_types.inl");
    let mut tokens = BTreeMap::new();
    for fields in schema_rows(&types_source, "RUREAL_ABI_TYPE") {
        assert_eq!(fields.len(), 4);
        let rust = fields[2].trim_matches('"').replace("\\\"", "\"");
        let size: u32 = fields[3].parse().expect("ABI type size");
        tokens.insert(fields[0].clone(), (fields[1].clone(), rust, size));
    }
    for (token, rust_type) in REQUIRED_CODEC_TOKENS {
        let (cpp, rust, size) =
            tokens.get(*token).unwrap_or_else(|| panic!("missing ABI token {token}"));
        assert_eq!(*size, 8, "pointer token size for {token}");
        assert_eq!(rust, rust_type, "Rust mirror type for {token}");
        assert!(
            cpp.contains("Rureal::Interop::ValueCodec::FRsValue"),
            "C++ pointee for {token}: {cpp}"
        );
    }

    for (file, expected) in [
        ("keyed_bindings_rsscript_codec.inl", EXPECTED_CODEC_BINDINGS),
        ("keyed_bindings_rsscript_handles.inl", EXPECTED_HANDLE_BINDINGS),
    ] {
        let source = manifest_file(file);
        let mut actual = BTreeMap::new();
        for fields in schema_rows(&source, "RUREAL_KEYED_BINDING") {
            assert!(fields.len() >= 4, "{file} row");
            let binder = fields[0].as_str();
            let function = fields[1].as_str();
            let key = fields[2].trim_matches('"');
            assert_eq!(binder, "Bind_RsScript");
            let result = fields[3].as_str();
            let args = &fields[4..];
            for token in std::iter::once(result).chain(args.iter().map(String::as_str)) {
                assert!(tokens.contains_key(token), "{file}: unknown ABI token {token}");
            }
            let mut signature = vec![result.to_ascii_lowercase()];
            signature.extend(args.iter().map(|arg| match arg.as_str() {
                "I32" => "i32".to_string(),
                "U32" => "u32".to_string(),
                "U64" => "u64".to_string(),
                "Bool" => "bool".to_string(),
                "Utf8" | "Utf8Out" => arg.to_ascii_lowercase(),
                "I32Out" => "i32out".to_string(),
                "U32Out" => "u32out".to_string(),
                "U64Out" => "u64out".to_string(),
                other => other.to_ascii_lowercase(),
            }));
            let expected_key = format!("Bind_RsScript_{function}_v1_{}_c64", signature.join("_"));
            assert_eq!(key, expected_key, "{file}: canonical key for {function}");
            assert!(
                actual.insert(function.to_string(), key.to_string()).is_none(),
                "{file}: duplicate function {function}"
            );
        }
        let expected_map: BTreeMap<String, String> = expected
            .iter()
            .map(|(function, key)| (function.to_string(), key.to_string()))
            .collect();
        assert_eq!(actual, expected_map, "binding schema drift in {file}");
    }
}
