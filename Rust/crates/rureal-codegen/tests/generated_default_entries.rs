//! Checks that ordinary call generation turns faithfully interpretable
//! `CPP_Default_*` metadata into convenience entries while keeping parameters
//! with opaque or ambiguous defaults explicit.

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
fn metadata_defaults_generate_only_faithful_convenience_entries() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-defaults-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated defaults fixture directory");
    let directory = ScratchDirectory(directory);

    let shard = json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
        "classes": [{
            "name": "UDefaultFixture",
            "path": "/Script/RurealFixture.DefaultFixture",
            "interfaces": [],
            "properties": [],
            "functions": [
                {
                    "name": "Configure",
                    "kind": "normal",
                    "params": [
                        {"name": "Count", "type": {"kind": "int32"}},
                        {"name": "Opaque", "type": {"kind": "string"}},
                        {"name": "Kind", "type": {"kind": "enum", "path": "/Script/RurealFixture.EKind"}},
                        {"name": "Scale", "type": {"kind": "float"}}
                    ],
                    "metadata": {
                        "CPP_Default_Opaque": "opaque",
                        "CPP_Default_Kind": "Second",
                        "CPP_Default_Scale": "1.5"
                    }
                },
                {
                    "name": "NumericKind",
                    "kind": "normal",
                    "params": [
                        {"name": "Kind", "type": {"kind": "enum", "path": "/Script/RurealFixture.EKind"}}
                    ],
                    "metadata": {"CPP_Default_Kind": "2"}
                },
                {
                    "name": "OnlyOpaque",
                    "kind": "normal",
                    "params": [
                        {"name": "Count", "type": {"kind": "int32"}},
                        {"name": "Opaque", "type": {"kind": "string"}}
                    ],
                    "metadata": {"CPP_Default_Opaque": "opaque"}
                },
                {
                    "name": "UnknownKind",
                    "kind": "normal",
                    "params": [
                        {"name": "Kind", "type": {"kind": "enum", "path": "/Script/RurealFixture.EKind"}}
                    ],
                    "metadata": {"CPP_Default_Kind": "Missing"}
                },
                {
                    "name": "AmbiguousLeadingZero",
                    "kind": "normal",
                    "params": [
                        {"name": "Count", "type": {"kind": "int32"}}
                    ],
                    "metadata": {"CPP_Default_Count": "010"}
                },
                // UHT 布尔默认值可保真解释；数字拼写无法分辨，仍保持显式。
                {
                    "name": "Toggle",
                    "kind": "normal",
                    "params": [
                        {"name": "bUnparsed", "type": {"kind": "bool"}},
                        {"name": "bEnabled", "type": {"kind": "bool"}}
                    ],
                    "metadata": {
                        "CPP_Default_bUnparsed": "1",
                        "CPP_Default_bEnabled": "True"
                    }
                }
            ]
        }],
        "structs": [],
        "enums": [{
            "name": "EKind",
            "path": "/Script/RurealFixture.EKind",
            "underlying": "int32",
            "flags": false,
            "values": [
                // The exporter keeps qualified identities, while UHT writes the
                // bare value name into `CPP_Default_*` metadata.
                {"name": "EKind::First", "value": 0},
                {"name": "EKind::Second", "value": 2}
            ]
        }]
    });
    fs::write(directory.0.join("Defaults.rureal.json"), shard.to_string())
        .expect("write defaults shard");
    let output = directory.0.join("generated.rs");
    let report = generate(&directory.0, &output).expect("generate defaults bindings");
    let source = fs::read_to_string(output).expect("read generated defaults bindings");

    // The full entry always keeps every declared parameter.
    assert!(source.contains(
        "pub fn configure(&self, count: i32, opaque: &str, kind: EKind, scale: f32) -> Option<()>"
    ));

    // The bare UHT enum name and the plain float are both faithfully
    // interpretable; the preceding opaque string stays explicit.
    assert!(
        source.contains("fn configure_with_defaults("),
        "missing convenience entry for faithful defaults"
    );
    let (wrapper, _) = source
        .split_once("pub fn configure_with_defaults(")
        .and_then(|(_, rest)| rest.split_once(" -> "))
        .expect("generated convenience entry");
    assert!(wrapper.contains("count: i32"), "missing explicit prefix parameter: {wrapper}");
    assert!(wrapper.contains("opaque: &str"), "missing explicit opaque default: {wrapper}");
    assert!(!wrapper.contains("kind:"), "enum default was not interpreted: {wrapper}");
    assert!(!wrapper.contains("scale:"), "float default was not interpreted: {wrapper}");
    assert!(source.contains("self.configure(count, opaque, EKind::EKind__Second, 1.5_f32)"));

    // A numeric enum default resolves through the declared value.
    assert!(source.contains("pub fn numeric_kind_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.numeric_kind(EKind::from_raw(2_i32))"));

    // Opaque, unknown and ambiguous defaults keep the parameter explicit and
    // produce no convenience entry.
    assert!(source.contains("pub fn only_opaque(&self, count: i32, opaque: &str) -> Option<()>"));
    assert!(!source.contains("only_opaque_with_defaults"));
    assert!(source.contains("pub fn unknown_kind(&self, kind: EKind) -> Option<()>"));
    assert!(!source.contains("unknown_kind_with_defaults"));
    assert!(source.contains("pub fn ambiguous_leading_zero(&self, count: i32) -> Option<()>"));
    assert!(!source.contains("ambiguous_leading_zero_with_defaults"));

    // 布尔默认值只有显式的 true/false 拼写可解释；数字 1 仍保持为显式参数。
    assert!(
        source.contains("pub fn toggle(&self, b_unparsed: bool, b_enabled: bool) -> Option<()>")
    );
    assert!(source.contains("pub fn toggle_with_defaults(&self, b_unparsed: bool) -> Option<()>"));
    assert!(source.contains("self.toggle(b_unparsed, true)"));

    // The raw metadata stays visible even when it is not interpreted.
    assert!(source.contains("/// UHT default for \"Opaque\": CPP_Default \"opaque\"."));
    assert!(source.contains("/// UHT default for \"Kind\": CPP_Default \"Second\"."));
    assert_eq!(report.functions, 6);
}
