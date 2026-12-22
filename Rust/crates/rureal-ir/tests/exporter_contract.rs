use std::fs;
use std::path::Path;

use rureal_ir::{IR_VERSION, SCHEMA_VERSION, TypeDef, parse_snapshot, validate_snapshot};
use serde_json::{Value, json};

const SAMPLE: &str = include_str!("fixtures/export_v3_sample.rureal.json");
const SOURCE: &str = "Fixture.rureal.json";

fn sample_value() -> Value {
    serde_json::from_str(SAMPLE).expect("sample JSON")
}

#[test]
fn exporter_schema_v3_sample_parses_and_validates() {
    let snapshot = parse_snapshot(SOURCE, SAMPLE).expect("schema v3 sample");
    validate_snapshot(&snapshot, SOURCE).expect("valid sample");
    assert_eq!(snapshot.schema_version, SCHEMA_VERSION);
    assert_eq!(snapshot.ir_version, IR_VERSION);
    assert!(!snapshot.external_types.is_empty());

    let mut kinds = std::collections::BTreeMap::new();
    for def in &snapshot.types {
        let (kind, path) = match def {
            TypeDef::Class(class) => ("Class", class.key.path.as_str()),
            TypeDef::Struct(structure) => ("Struct", structure.key.path.as_str()),
            TypeDef::Enum(definition) => ("Enum", definition.key.path.as_str()),
            TypeDef::Interface(interface) => ("Interface", interface.key.path.as_str()),
            TypeDef::Delegate(delegate) => ("Delegate", delegate.key.path.as_str()),
            TypeDef::Builtin(builtin) => ("Builtin", builtin.key.path.as_str()),
        };
        kinds.insert(path, kind);
    }
    assert_eq!(kinds.get("/Script/Fixture.ActorFixture"), Some(&"Class"));
    assert_eq!(kinds.get("/Script/Fixture.FStats"), Some(&"Struct"));
    assert_eq!(kinds.get("/Script/Fixture.EKind"), Some(&"Enum"));
    assert_eq!(kinds.get("/Script/Fixture.IFixture"), Some(&"Interface"));

    let class = snapshot
        .types
        .iter()
        .find_map(|def| match def {
            TypeDef::Class(class) => Some(class),
            _ => None,
        })
        .expect("class");
    assert_eq!(
        class.super_class.as_ref().map(|key| key.path.as_str()),
        Some("/Script/Engine.Actor")
    );
    assert_eq!(class.interfaces.len(), 1);
    assert_eq!(class.properties.len(), 2);
    assert!(class.properties.iter().any(|property| property.delegate_signature.is_some()));
    assert_eq!(class.functions.len(), 1);

    let structure = snapshot
        .types
        .iter()
        .find_map(|def| match def {
            TypeDef::Struct(structure) => Some(structure),
            _ => None,
        })
        .expect("struct");
    let layout = structure.layout.as_ref().expect("layout proof");
    assert!(layout.mirrorable);
    assert_eq!(layout.field_offsets.len(), 2);
}

#[test]
fn strict_v3_parser_rejects_legacy_envelopes_and_broken_exports() {
    let mut legacy = sample_value();
    legacy["schemaVersion"] = json!(2);
    legacy["irVersion"] = json!(1);
    let diagnostics = parse_snapshot("Legacy.rureal.json", &legacy.to_string())
        .expect_err("strict path must reject legacy schema");
    assert_eq!(diagnostics[0].code, "incompatible_version");
    let message = &diagnostics[0].message;
    assert!(
        message
            .contains(&format!("expected schemaVersion {SCHEMA_VERSION}, irVersion {IR_VERSION}")),
        "{message}"
    );
    assert!(message.contains("got schemaVersion 2, irVersion 1"), "{message}");
    assert!(message.contains("Rebuild the Unreal target"), "{message}");
    assert!(message.contains("regenerate the bindings"), "{message}");

    let mut missing_external = sample_value();
    missing_external.as_object_mut().expect("root").remove("externalTypes");
    let diagnostics = parse_snapshot(SOURCE, &missing_external.to_string())
        .expect_err("missing external declaration must fail");
    assert!(diagnostics.iter().any(|item| item.code == "unknown_type_reference"));

    let mut broken_layout = sample_value();
    let struct_def = broken_layout["types"]
        .as_array_mut()
        .expect("types")
        .iter_mut()
        .find(|def| def["kind"] == "Struct")
        .expect("struct");
    struct_def["layout"].as_object_mut().expect("layout").remove("fieldOffsets");
    let diagnostics = parse_snapshot(SOURCE, &broken_layout.to_string())
        .expect_err("incomplete layout proof must fail");
    assert!(diagnostics.iter().any(|item| item.code == "invalid_layout"));
}

#[test]
fn repository_export_schema_identity_matches_shards_when_available() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(project_root) = crate_dir.ancestors().nth(5) else {
        return;
    };
    let reflection_dir = project_root.join("Intermediate").join("Rureal").join("Reflection");
    let identity_path = reflection_dir.join("RurealSchema.json");
    if !identity_path.is_file() {
        return;
    }
    let identity: Value =
        serde_json::from_str(&fs::read_to_string(identity_path).expect("schema identity"))
            .expect("schema identity json");
    assert_eq!(identity["schemaVersion"], json!(SCHEMA_VERSION));
    assert_eq!(identity["irVersion"], json!(IR_VERSION));
    assert!(identity["hash"].as_str().is_some_and(|hash| hash.starts_with("sha256:")));

    let shards = identity["shards"].as_array().expect("shards");
    assert!(!shards.is_empty());
    let mut listed = std::collections::BTreeSet::new();
    for shard in shards {
        let name = shard["name"].as_str().expect("shard name");
        assert!(reflection_dir.join(name).is_file(), "missing shard {name}");
        assert!(shard["hash"].as_str().is_some_and(|hash| hash.starts_with("sha256:")));
        listed.insert(name.to_string());
    }
    let present = fs::read_dir(&reflection_dir)
        .expect("reflection directory")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".rureal.json"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(listed, present);
}
