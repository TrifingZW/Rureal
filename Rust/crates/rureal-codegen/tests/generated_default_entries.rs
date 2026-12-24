//! Checks that ordinary call generation turns faithfully interpretable
//! `CPP_Default_*` metadata into convenience entries while keeping parameters
//! with opaque or ambiguous defaults explicit.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use common::{
    class, enum_type, enumeration, ordinary_function_with_metadata, param, scalar, snapshot,
    variant,
};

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

    let kind_type = || enum_type("/Script/RurealFixture.EKind", "Int32", false);
    let shard = snapshot(vec![
        class(
            "UDefaultFixture",
            "/Script/RurealFixture.DefaultFixture",
            Vec::new(),
            vec![
                ordinary_function_with_metadata(
                    "Configure",
                    vec![
                        param("Count", scalar("Int32"), "in"),
                        param("Opaque", common::string("FString"), "in"),
                        param("Kind", kind_type(), "in"),
                        param("Scale", scalar("Float"), "in"),
                    ],
                    None,
                    json!({
                        "CPP_Default_Opaque": "opaque",
                        "CPP_Default_Kind": "Second",
                        "CPP_Default_Scale": "1.5"
                    }),
                ),
                ordinary_function_with_metadata(
                    "NumericKind",
                    vec![param("Kind", kind_type(), "in")],
                    None,
                    json!({"CPP_Default_Kind": "2"}),
                ),
                ordinary_function_with_metadata(
                    "OnlyOpaque",
                    vec![
                        param("Count", scalar("Int32"), "in"),
                        param("Opaque", common::string("FString"), "in"),
                    ],
                    None,
                    json!({"CPP_Default_Opaque": "opaque"}),
                ),
                ordinary_function_with_metadata(
                    "UnknownKind",
                    vec![param("Kind", kind_type(), "in")],
                    None,
                    json!({"CPP_Default_Kind": "Missing"}),
                ),
                ordinary_function_with_metadata(
                    "AmbiguousLeadingZero",
                    vec![param("Count", scalar("Int32"), "in")],
                    None,
                    json!({"CPP_Default_Count": "010"}),
                ),
                // UHT 布尔默认值可保真解释；数字拼写无法分辨，仍保持显式。
                ordinary_function_with_metadata(
                    "Toggle",
                    vec![
                        param("bUnparsed", scalar("Bool"), "in"),
                        param("bEnabled", scalar("Bool"), "in"),
                    ],
                    None,
                    json!({
                        "CPP_Default_bUnparsed": "1",
                        "CPP_Default_bEnabled": "True"
                    }),
                ),
            ],
        ),
        enumeration(
            "EKind",
            "/Script/RurealFixture.EKind",
            "Int32",
            false,
            vec![
                // The exporter keeps qualified identities, while UHT writes the
                // bare value name into `CPP_Default_*` metadata.
                variant("EKind::First", 0),
                variant("EKind::Second", 2),
            ],
        ),
    ]);
    fs::write(directory.0.join("Defaults.rureal.json"), shard.to_string())
        .expect("write defaults shard");
    common::write_manifest(&directory.0);
    let output = directory.0.join("generated");
    let (generated, report) = common::generate_split_tree_with_report(&directory.0, &output)
        .expect("generate defaults bindings");
    let source = &generated.source;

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
    assert!(source.contains("self.try_configure(count, opaque, EKind::EKind__Second, 1.5_f32)"));

    // A numeric enum default resolves through the declared value.
    assert!(source.contains("pub fn numeric_kind_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_numeric_kind(EKind::from_raw(2_i32))"));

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
    assert!(source.contains("self.try_toggle(b_unparsed, true)"));

    // The raw metadata stays visible even when it is not interpreted.
    assert!(source.contains("/// UHT default for \"Opaque\": CPP_Default \"opaque\"."));
    assert!(source.contains("/// UHT default for \"Kind\": CPP_Default \"Second\"."));
    assert_eq!(report.functions, 6);
}
