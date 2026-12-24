use rureal_ir::{
    IR_VERSION, MODULE_MANIFEST_FILE, SCHEMA_VERSION, parse_module_manifest,
    validate_module_manifest,
};
use serde_json::{Value, json};

fn valid_manifest() -> Value {
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "irVersion": IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "identity": {
            "version": "5.9.0",
            "target": "RurealExampleEditor",
            "targetType": "Editor",
            "configuration": "Development",
            "platform": "Win64",
            "architecture": "x64"
        },
        "modules": [
            {
                "name": "Engine",
                "moduleType": "EngineRuntime",
                "isPartOfEngine": true,
                "packages": ["/Script/Engine"],
                "empty": false,
                "shard": "Engine.rureal.json",
                "hash": format!("sha256:{}", "a".repeat(64))
            },
            {
                "name": "EmptyModule",
                "moduleType": "GameRuntime",
                "isPartOfEngine": false,
                "packages": ["/Script/EmptyModule"],
                "empty": true,
                "shard": "EmptyModule.rureal.json",
                "hash": format!("sha256:{}", "b".repeat(64))
            }
        ]
    })
}

fn parse(value: &Value) -> Result<rureal_ir::ModuleManifest, Vec<rureal_ir::IrDiagnostic>> {
    parse_module_manifest(MODULE_MANIFEST_FILE, &value.to_string())
}

fn codes(result: Result<rureal_ir::ModuleManifest, Vec<rureal_ir::IrDiagnostic>>) -> Vec<String> {
    result.expect_err("manifest must be rejected").into_iter().map(|item| item.code).collect()
}

#[test]
fn parses_modules_ownership_and_empty_module_record() {
    let manifest = parse(&valid_manifest()).expect("valid module manifest");
    assert_eq!(manifest.modules.len(), 2);
    assert!(manifest.modules[1].empty);
    assert_eq!(manifest.modules[1].module_type, rureal_ir::ModuleType::GameRuntime);
}

#[test]
fn rejects_previous_version_pair() {
    let mut previous = valid_manifest();
    previous["schemaVersion"] = json!(SCHEMA_VERSION - 1);
    previous["irVersion"] = json!(IR_VERSION - 1);
    let diagnostics = parse(&previous).expect_err("previous pair must fail");
    assert_eq!(diagnostics[0].code, "incompatible_version");
    assert!(diagnostics[0].message.contains("got schemaVersion 4, irVersion 3"));
}

#[test]
fn rejects_unknown_module_type_and_malformed_records() {
    let mut value = valid_manifest();
    value["modules"][0]["moduleType"] = json!("UnknownKind");
    let diagnostics = parse(&value).expect_err("unknown module type must fail");
    assert_eq!(diagnostics[0].code, "parse_invalid_module_manifest");

    let mut value = valid_manifest();
    value["modules"][0]["shard"] = json!("../Engine.rureal.json");
    assert!(codes(parse(&value)).contains(&"invalid_module_declaration".to_string()));

    let mut value = valid_manifest();
    value["modules"][0]["hash"] = json!("not-a-sha256");
    assert!(codes(parse(&value)).contains(&"invalid_module_declaration".to_string()));

    let mut value = valid_manifest();
    value["modules"][0]["name"] = json!("EmptyModule");
    let diagnostics = parse(&value).expect_err("duplicate module must fail");
    assert!(diagnostics.iter().any(|item| item.code == "duplicate_module_declaration"));

    let mut value = valid_manifest();
    value["modules"][0]["packages"] = json!(["/Script/Shared"]);
    value["modules"][1]["packages"] = json!(["/Script/Shared"]);
    let diagnostics = parse(&value).expect_err("duplicate package owner must fail");
    assert!(diagnostics.iter().any(|item| item.code == "duplicate_package_owner"));

    let mut value = valid_manifest();
    value["modules"] = json!([]);
    assert!(codes(parse(&value)).contains(&"invalid_module_manifest".to_string()));
}

#[test]
fn validate_function_rejects_missing_identity_fields() {
    let value = valid_manifest();
    let mut manifest: rureal_ir::ModuleManifest =
        serde_json::from_value(value).expect("typed manifest");
    manifest.identity.target.clear();
    let diagnostics =
        validate_module_manifest(&manifest, "RurealModules.json").expect_err("empty identity");
    assert!(diagnostics.iter().any(|item| item.code == "invalid_module_manifest"));
}
