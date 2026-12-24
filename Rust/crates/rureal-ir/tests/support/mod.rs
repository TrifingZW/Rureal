#![allow(dead_code)]

use serde_json::{Value, json};

fn module_from_path(path: &str) -> &str {
    path.strip_prefix("/Script/")
        .and_then(|rest| rest.split_once('.'))
        .map(|(module, _)| module)
        .unwrap_or("Fixture")
}

fn package_from_path(path: &str) -> &str {
    path.rsplit_once('.').map(|(package, _)| package).unwrap_or(path)
}

fn synthetic_layout(fields: &[Value]) -> Value {
    let mut offset = 0u32;
    let mut offsets = Vec::new();
    for field in fields {
        let name = field["name"].as_str().unwrap_or("Value");
        offsets.push(json!({ "name": name, "offset": offset, "size": 4 }));
        offset += 4;
    }
    let size = offset.max(1);
    json!({
        "size": size,
        "align": if fields.is_empty() { 1 } else { 4 },
        "mirrorable": true,
        "fieldOffsets": offsets
    })
}

/// Fill declaration ownership/binding fields that older minimal test fixtures omit.
///
/// The strict parser itself never fills these; only tests that predate schema 5
/// use this helper so their actual validation rule remains the subject under test.
pub fn normalize_types(types: &mut Value) {
    let Some(array) = types.as_array_mut() else {
        return;
    };
    for definition in array {
        let Some(object) = definition.as_object_mut() else {
            continue;
        };
        let Some(kind) = object.get("kind").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        let Some(path) = object
            .get("key")
            .and_then(|key| key.get("path"))
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            continue;
        };
        let short = object
            .get("key")
            .and_then(|key| key.get("shortName"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        object.entry("module".to_string()).or_insert_with(|| json!(module_from_path(&path)));
        object.entry("package".to_string()).or_insert_with(|| json!(package_from_path(&path)));
        if !matches!(kind.as_str(), "Delegate" | "Builtin") {
            object.entry("sourceName".to_string()).or_insert_with(|| json!(short));
        }
        if kind == "Struct" && !object.contains_key("layout") {
            let fields =
                object.get("fields").and_then(Value::as_array).cloned().unwrap_or_default();
            object.insert("layout".to_string(), synthetic_layout(&fields));
        }
        let has_mirrorable_layout = object
            .get("layout")
            .and_then(|layout| layout.get("mirrorable"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !object.contains_key("binding") {
            let binding =
                if kind == "Struct" && !has_mirrorable_layout && object.contains_key("layout") {
                    json!({
                        "status": "MetadataOnly",
                        "reasonCode": "fixture_metadata_only",
                        "reason": "fixture declaration without mirror layout proof"
                    })
                } else {
                    json!({ "status": "Generated" })
                };
            object.insert("binding".to_string(), binding);
        }
    }
}

pub fn normalize_snapshot(value: &mut Value) {
    if let Some(types) = value.get_mut("types") {
        normalize_types(types);
    }
    if let Some(external) = value.get_mut("externalTypes").and_then(Value::as_array_mut) {
        for entry in external {
            if let Some(object) = entry.as_object_mut() {
                object.entry("reasonCode".to_string()).or_insert_with(|| json!("NotInUhtSession"));
            }
        }
    }
}
