use std::fs;
use std::path::Path;

use rureal_ir::{IR_VERSION, SCHEMA_VERSION, TypeDef, parse_snapshot, validate_snapshot};
use serde_json::{Value, json};

const SAMPLE: &str = include_str!("fixtures/export_v5_sample.rureal.json");
const PREVIOUS_SAMPLE: &str = include_str!("fixtures/export_v4_sample.rureal.json");
const SOURCE: &str = "Fixture.rureal.json";

fn sample_value() -> Value {
    serde_json::from_str(SAMPLE).expect("sample JSON")
}

#[test]
fn exporter_schema_v4_sample_parses_and_validates() {
    let snapshot = parse_snapshot(SOURCE, SAMPLE).expect("schema v4 sample");
    validate_snapshot(&snapshot, SOURCE).expect("valid sample");
    assert_eq!(snapshot.schema_version, SCHEMA_VERSION);
    assert_eq!(snapshot.ir_version, IR_VERSION);
    assert_eq!(snapshot.engine.target_type, "Editor");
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
    for def in &snapshot.types {
        let (key, module, package, binding) = match def {
            TypeDef::Class(def) => (&def.key, &def.module, &def.package, &def.binding),
            TypeDef::Struct(def) => (&def.key, &def.module, &def.package, &def.binding),
            TypeDef::Enum(def) => (&def.key, &def.module, &def.package, &def.binding),
            TypeDef::Interface(def) => (&def.key, &def.module, &def.package, &def.binding),
            TypeDef::Delegate(def) => (&def.key, &def.module, &def.package, &def.binding),
            TypeDef::Builtin(def) => (&def.key, &def.module, &def.package, &def.binding),
        };
        assert_eq!(module, "Fixture", "{}", key.path);
        assert_eq!(package, "/Script/Fixture", "{}", key.path);
        assert_eq!(binding.status, rureal_ir::BindingStatus::Generated);
    }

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
    let previous = parse_snapshot("Previous.rureal.json", PREVIOUS_SAMPLE)
        .expect_err("new reader must reject the previous schema/IR pair");
    assert_eq!(previous[0].code, "incompatible_version");
    assert!(
        previous[0].message.contains("got schemaVersion 4, irVersion 3"),
        "{}",
        previous[0].message
    );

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

    let mut missing_identity = sample_value();
    let class_def = missing_identity["types"]
        .as_array_mut()
        .expect("types")
        .iter_mut()
        .find(|def| def["kind"] == "Class")
        .expect("class");
    class_def.as_object_mut().expect("class").remove("package");
    let diagnostics = parse_snapshot(SOURCE, &missing_identity.to_string())
        .expect_err("missing declaration package must fail strict parsing");
    assert!(diagnostics.iter().any(|item| item.code == "parse_invalid_snapshot"));

    let mut missing_binding = sample_value();
    let enum_def = missing_binding["types"]
        .as_array_mut()
        .expect("types")
        .iter_mut()
        .find(|def| def["kind"] == "Enum")
        .expect("enum");
    enum_def.as_object_mut().expect("enum").remove("binding");
    let diagnostics = parse_snapshot(SOURCE, &missing_binding.to_string())
        .expect_err("missing binding status must fail strict parsing");
    assert!(diagnostics.iter().any(|item| item.code == "parse_invalid_snapshot"));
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
    let schema_version = identity["schemaVersion"].as_u64().expect("schemaVersion");
    let ir_version = identity["irVersion"].as_u64().expect("irVersion");
    if schema_version != SCHEMA_VERSION || ir_version != IR_VERSION {
        // The repository may still hold the previous paired export; the strict
        // reader must reject it with a migration hint instead of consuming it.
        let shard = fs::read_dir(&reflection_dir)
            .expect("reflection directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .find(|path| {
                path.extension().is_some_and(|ext| ext == "json")
                    && path.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
                        name.ends_with(".rureal.json") && name != "RurealSchema.json"
                    })
            })
            .expect("repository reflection shard");
        let text = fs::read_to_string(&shard).expect("read shard");
        let diagnostics = parse_snapshot(&shard.display().to_string(), &text)
            .expect_err("previous paired export must be rejected by this reader");
        assert_eq!(diagnostics[0].code, "incompatible_version");
        return;
    }
    assert!(identity["hash"].as_str().is_some_and(|hash| hash.starts_with("sha256:")));
    for field in ["version", "target", "targetType", "configuration", "platform", "architecture"] {
        assert!(
            identity["identity"][field].as_str().is_some_and(|value| !value.trim().is_empty()),
            "RurealSchema.json identity is missing {field}"
        );
    }

    let shards = identity["shards"].as_array().expect("shards");
    assert!(!shards.is_empty());
    let module_manifest_path = reflection_dir.join(rureal_ir::MODULE_MANIFEST_FILE);
    let module_manifest = fs::read_to_string(&module_manifest_path).expect("RurealModules.json");
    let parsed_modules = rureal_ir::parse_module_manifest(
        &module_manifest_path.display().to_string(),
        &module_manifest,
    )
    .expect("module manifest must validate");
    assert_eq!(parsed_modules.modules.len(), shards.len());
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
