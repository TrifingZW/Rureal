//! Pins the ambiguous and non-representable edges of `CPP_Default_*` enum
//! convenience entries.
//!
//! A default may only move from an explicit parameter into a convenience
//! wrapper when the metadata selects exactly one variant or a number the
//! destination enum can represent. Ambiguous bare names, `TEXT(...)` spellings,
//! out-of-range numbers and leading-zero spellings must stay explicit, while a
//! qualified name, a unique bare name and an in-range number may be interpreted.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use common::{
    class, enum_type, enumeration, ordinary_function_with_metadata, param, snapshot, variant,
};

struct ScratchDirectory(PathBuf);

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn defaulted_enum_function(
    name: &str,
    param_name: &str,
    path: &str,
    underlying: &str,
    flags: bool,
    default: &str,
) -> serde_json::Value {
    ordinary_function_with_metadata(
        name,
        vec![param(param_name, enum_type(path, underlying, flags), "in")],
        None,
        json!({ format!("CPP_Default_{param_name}"): default }),
    )
}

#[test]
fn enum_defaults_only_generate_unambiguous_convenience_entries() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-enum-defaults-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated enum default fixture directory");
    let directory = ScratchDirectory(directory);

    let edge = "/Script/RurealFixture.EEdge";
    let byte = "/Script/RurealFixture.EByte";
    let flags = "/Script/RurealFixture.EFlags";
    let shard = snapshot(vec![
        class(
            "UDefaultEnumFixture",
            "/Script/RurealFixture.DefaultEnumFixture",
            Vec::new(),
            vec![
                // A qualified identity selects one variant even though a bare
                // short name would be ambiguous.
                defaulted_enum_function("Qualified", "Kind", edge, "Int32", false, "EEdge::Value"),
                // `Value` matches both the unqualified variant and the short
                // name of `EEdge::Value`, so it must stay explicit.
                defaulted_enum_function("BareAmbiguous", "Kind", edge, "Int32", false, "Value"),
                // `TEXT(...)` is import/localization text, not an enum value.
                defaulted_enum_function(
                    "TextOpaque",
                    "Kind",
                    edge,
                    "Int32",
                    false,
                    "TEXT(\"Value\")",
                ),
                // 300 is outside the uint8 underlying range.
                defaulted_enum_function("OutOfRange", "Kind", byte, "UInt8", false, "300"),
                // An in-range number is unambiguous even without a declared
                // variant; engine enums preserve unknown numeric values.
                defaulted_enum_function("UndeclaredNumber", "Kind", byte, "UInt8", false, "200"),
                defaulted_enum_function("DeclaredNumber", "Kind", byte, "UInt8", false, "3"),
                // Leading-zero digits can be octal C++ or padded import text.
                defaulted_enum_function("LeadingZero", "Kind", byte, "UInt8", false, "03"),
                // Flags enums use the same unambiguous bare-name rule.
                defaulted_enum_function("FlagsName", "Mode", flags, "UInt8", true, "M1"),
                defaulted_enum_function("BareUnique", "Kind", byte, "UInt8", false, "Low"),
            ],
        ),
        enumeration(
            "EEdge",
            edge,
            "Int32",
            false,
            vec![
                // Synthetic collision: the unqualified name and the short
                // name of the qualified value both read as `Value`.
                variant("Value", 0),
                variant("EEdge::Value", 1),
                variant("EEdge::Other", 2),
            ],
        ),
        enumeration(
            "EByte",
            byte,
            "UInt8",
            false,
            vec![variant("EByte::Low", 1), variant("EByte::High", 3)],
        ),
        enumeration(
            "EFlags",
            flags,
            "UInt8",
            true,
            vec![variant("EFlags::M1", 1), variant("EFlags::M2", 2)],
        ),
    ]);
    fs::write(directory.0.join("EnumDefaults.rureal.json"), shard.to_string())
        .expect("write enum default shard");
    common::write_manifest(&directory.0);
    let output = directory.0.join("generated");
    let (generated, report) = common::generate_split_tree_with_report(&directory.0, &output)
        .expect("generate enum default bindings");
    let source = &generated.source;

    // The full entry always keeps the declared parameter.
    for signature in [
        "pub fn qualified(&self, kind: EEdge) -> Option<()>",
        "pub fn bare_ambiguous(&self, kind: EEdge) -> Option<()>",
        "pub fn text_opaque(&self, kind: EEdge) -> Option<()>",
        "pub fn out_of_range(&self, kind: EByte) -> Option<()>",
        "pub fn undeclared_number(&self, kind: EByte) -> Option<()>",
        "pub fn declared_number(&self, kind: EByte) -> Option<()>",
        "pub fn leading_zero(&self, kind: EByte) -> Option<()>",
        "pub fn flags_name(&self, mode: EFlags) -> Option<()>",
        "pub fn bare_unique(&self, kind: EByte) -> Option<()>",
    ] {
        assert!(source.contains(signature), "missing full entry: {signature}");
    }

    // A qualified name and a unique bare name resolve to the declared constant.
    assert!(source.contains("pub fn qualified_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_qualified(EEdge::EEdge__Value)"));
    assert!(source.contains("pub fn bare_unique_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_bare_unique(EByte::EByte__Low)"));
    assert!(source.contains("pub fn flags_name_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_flags_name(EFlags::EFlags__M1)"));

    // An in-range number is interpreted as the raw underlying value, including
    // a value with no declared variant.
    assert!(source.contains("pub fn undeclared_number_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_undeclared_number(EByte::from_raw(200_u8))"));
    assert!(source.contains("pub fn declared_number_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_declared_number(EByte::from_raw(3_u8))"));

    // Ambiguous, opaque, out-of-range and leading-zero defaults stay explicit
    // and produce no convenience entry.
    for wrapper in [
        "bare_ambiguous_with_defaults",
        "text_opaque_with_defaults",
        "out_of_range_with_defaults",
        "leading_zero_with_defaults",
    ] {
        assert!(!source.contains(wrapper), "unexpected convenience entry: {wrapper}");
    }

    // The raw metadata stays visible in the parameter docs when it is not
    // interpreted.
    assert!(source.contains("CPP_Default \"300\""));
    assert!(source.contains("CPP_Default \"03\""));
    assert!(source.contains("CPP_Default \"TEXT("));

    assert_eq!(report.functions, 9);
}
