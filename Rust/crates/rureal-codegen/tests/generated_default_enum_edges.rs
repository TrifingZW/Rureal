//! Pins the ambiguous and non-representable edges of `CPP_Default_*` enum
//! convenience entries.
//!
//! A default may only move from an explicit parameter into a convenience
//! wrapper when the metadata selects exactly one variant or a number the
//! destination enum can represent. Ambiguous bare names, `TEXT(...)` spellings,
//! out-of-range numbers and leading-zero spellings must stay explicit, while a
//! qualified name, a unique bare name and an in-range number may be interpreted.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::{IR_VERSION, SCHEMA_VERSION, generate};
use serde_json::json;

struct ScratchDirectory(PathBuf);

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn enum_defaults_only_generate_unambiguous_convenience_entries() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-enum-defaults-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated enum default fixture directory");
    let directory = ScratchDirectory(directory);

    let shard = json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
        "classes": [{
            "name": "UDefaultEnumFixture",
            "path": "/Script/RurealFixture.DefaultEnumFixture",
            "interfaces": [],
            "properties": [],
            "functions": [
                // A qualified identity selects one variant even though a bare
                // short name would be ambiguous.
                {
                    "name": "Qualified",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EEdge"}
                    }],
                    "metadata": {"CPP_Default_Kind": "EEdge::Value"}
                },
                // `Value` matches both the unqualified variant and the short
                // name of `EEdge::Value`, so it must stay explicit.
                {
                    "name": "BareAmbiguous",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EEdge"}
                    }],
                    "metadata": {"CPP_Default_Kind": "Value"}
                },
                // `TEXT(...)` is import/localization text, not an enum value.
                {
                    "name": "TextOpaque",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EEdge"}
                    }],
                    "metadata": {"CPP_Default_Kind": "TEXT(\"Value\")"}
                },
                // 300 is outside the uint8 underlying range.
                {
                    "name": "OutOfRange",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EByte"}
                    }],
                    "metadata": {"CPP_Default_Kind": "300"}
                },
                // An in-range number is unambiguous even without a declared
                // variant; engine enums preserve unknown numeric values.
                {
                    "name": "UndeclaredNumber",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EByte"}
                    }],
                    "metadata": {"CPP_Default_Kind": "200"}
                },
                {
                    "name": "DeclaredNumber",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EByte"}
                    }],
                    "metadata": {"CPP_Default_Kind": "3"}
                },
                // Leading-zero digits can be octal C++ or padded import text.
                {
                    "name": "LeadingZero",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EByte"}
                    }],
                    "metadata": {"CPP_Default_Kind": "03"}
                },
                // Flags enums use the same unambiguous bare-name rule.
                {
                    "name": "FlagsName",
                    "params": [{
                        "name": "Mode",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EFlags"}
                    }],
                    "metadata": {"CPP_Default_Mode": "M1"}
                },
                {
                    "name": "BareUnique",
                    "params": [{
                        "name": "Kind",
                        "type": {"kind": "enum", "path": "/Script/RurealFixture.EByte"}
                    }],
                    "metadata": {"CPP_Default_Kind": "Low"}
                }
            ]
        }],
        "structs": [],
        "enums": [
            {
                "name": "EEdge",
                "path": "/Script/RurealFixture.EEdge",
                "underlying": "int32",
                "flags": false,
                "values": [
                    // Synthetic collision: the unqualified name and the short
                    // name of the qualified value both read as `Value`.
                    {"name": "Value", "value": 0},
                    {"name": "EEdge::Value", "value": 1},
                    {"name": "EEdge::Other", "value": 2}
                ]
            },
            {
                "name": "EByte",
                "path": "/Script/RurealFixture.EByte",
                "underlying": "uint8",
                "flags": false,
                "values": [
                    {"name": "EByte::Low", "value": 1},
                    {"name": "EByte::High", "value": 3}
                ]
            },
            {
                "name": "EFlags",
                "path": "/Script/RurealFixture.EFlags",
                "underlying": "uint8",
                "flags": true,
                "values": [
                    {"name": "EFlags::M1", "value": 1},
                    {"name": "EFlags::M2", "value": 2}
                ]
            }
        ]
    });
    fs::write(directory.0.join("EnumDefaults.rureal.json"), shard.to_string())
        .expect("write enum default shard");
    let output = directory.0.join("generated.rs");
    let report = generate(&directory.0, &output).expect("generate enum default bindings");
    let source = fs::read_to_string(output).expect("read generated enum default bindings");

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
    assert!(source.contains("self.qualified(EEdge::EEdge__Value)"));
    assert!(source.contains("pub fn bare_unique_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.bare_unique(EByte::EByte__Low)"));
    assert!(source.contains("pub fn flags_name_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.flags_name(EFlags::EFlags__M1)"));

    // An in-range number is interpreted as the raw underlying value, including
    // a value with no declared variant.
    assert!(source.contains("pub fn undeclared_number_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.undeclared_number(EByte::from_raw(200_u8))"));
    assert!(source.contains("pub fn declared_number_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.declared_number(EByte::from_raw(3_u8))"));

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
