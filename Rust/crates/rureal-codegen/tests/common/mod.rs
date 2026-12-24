#![allow(dead_code)]

use std::ops::Deref;
use std::path::Path;

use serde_json::{Value, json};

pub const FUNC_NET: u32 = 0x0000_0040;
pub const FUNC_NET_RELIABLE: u32 = 0x0000_0080;
pub const FUNC_NET_REQUEST: u32 = 0x0000_0100;
pub const FUNC_NATIVE: u32 = 0x0000_0400;
pub const FUNC_EVENT_BIT: u32 = 0x0000_0800;
pub const FUNC_NET_RESPONSE: u32 = 0x0000_1000;
pub const FUNC_STATIC: u32 = 0x0000_2000;
pub const FUNC_NET_MULTICAST: u32 = 0x0000_4000;
pub const FUNC_NET_SERVER: u32 = 0x0020_0000;
pub const FUNC_HAS_OUT_PARMS: u32 = 0x0040_0000;
pub const FUNC_NET_CLIENT: u32 = 0x0100_0000;
pub const FUNC_BLUEPRINT_EVENT: u32 = 0x0800_0000;
pub const FUNC_NET_VALIDATE: u32 = 0x8000_0000;
pub const FUNC_EVENT: u32 = FUNC_EVENT_BIT | FUNC_BLUEPRINT_EVENT;

pub fn type_key(path: &str) -> Value {
    let short = path.rsplit('.').next().unwrap_or(path);
    json!({ "path": path, "shortName": short })
}

fn package_of(path: &str) -> String {
    path.rsplit_once('.')
        .map(|(package, _)| package.to_string())
        .unwrap_or_else(|| path.to_string())
}

fn module_of(path: &str) -> String {
    path.strip_prefix("/Script/")
        .and_then(|rest| rest.split_once('.'))
        .map(|(module, _)| module.to_string())
        .unwrap_or_else(|| "Fixture".to_string())
}

fn generated_binding() -> Value {
    json!({ "status": "Generated" })
}

fn align_up(value: u32, alignment: u32) -> u32 {
    if alignment <= 1 {
        value
    } else {
        (value + alignment - 1) / alignment * alignment
    }
}

fn scalar_layout(name: &str) -> (u32, u32) {
    match name {
        "Bool" | "Int8" | "UInt8" => (1, 1),
        "Int16" | "UInt16" => (2, 2),
        "Int32" | "UInt32" | "Float" => (4, 4),
        "Int64" | "UInt64" | "Double" => (8, 8),
        _ => (8, 8),
    }
}

fn field_layout(ty: &Value) -> (u32, u32) {
    let shape = &ty["shape"];
    match shape["kind"].as_str() {
        Some("Scalar") => scalar_layout(shape["scalar"].as_str().unwrap_or("Int32")),
        Some("Enum") => scalar_layout(shape["underlying"].as_str().unwrap_or("Int32")),
        _ => (8, 8),
    }
}

fn mirror_layout(fields: &[Value], forced_align: Option<u32>) -> Value {
    let mut offset = 0u32;
    let mut max_align = forced_align.unwrap_or(1);
    let mut offsets = Vec::new();
    for field in fields {
        let name = field["name"].as_str().expect("field name");
        let (size, align) = field_layout(&field["type"]);
        max_align = max_align.max(align);
        let field_offset = align_up(offset, align);
        offsets.push(json!({ "name": name, "offset": field_offset, "size": size }));
        offset = field_offset + size;
    }
    let size = if fields.is_empty() {
        1
    } else {
        align_up(offset, max_align)
    };
    let align = if fields.is_empty() {
        1
    } else {
        max_align
    };
    json!({
        "size": size,
        "align": align,
        "mirrorable": true,
        "fieldOffsets": offsets
    })
}

pub fn external_type(kind: &str, path: &str) -> Value {
    let hashable = !matches!(kind, "Struct" | "Interface" | "Delegate");
    json!({
        "key": type_key(path),
        "kind": kind,
        "origin": "EngineNotExported",
        "reasonCode": "NotInUhtSession",
        "reason": "referenced by fixture",
        "capabilities": {
            "hashable": hashable,
            "valueParam": true,
            "outParam": true,
            "constRefParam": true,
            "returnValue": true
        }
    })
}

pub fn scalar(name: &str) -> Value {
    json!({ "shape": { "kind": "Scalar", "scalar": name } })
}

pub fn string(encoding: &str) -> Value {
    json!({ "shape": { "kind": "String", "encoding": encoding } })
}

pub fn struct_type(path: &str) -> Value {
    json!({ "shape": { "kind": "Struct", "key": type_key(path) } })
}

pub fn enum_type(path: &str, underlying: &str, flags: bool) -> Value {
    json!({
        "shape": {
            "kind": "Enum",
            "key": type_key(path),
            "underlying": underlying,
            "flags": flags
        }
    })
}

pub fn object_type(reference: &str, path: Option<&str>) -> Value {
    let mut shape = json!({ "kind": "Object", "reference": reference });
    if let Some(path) = path {
        shape["class"] = type_key(path);
    }
    json!({ "shape": shape })
}

pub fn object_type_path(path: Option<&str>) -> Value {
    object_type("Object", path)
}

pub fn class_type(path: &str) -> Value {
    object_type("Class", Some(path))
}

pub fn interface_type(path: &str) -> Value {
    object_type("Interface", Some(path))
}

pub fn weak_object_type(path: &str) -> Value {
    object_type("Weak", Some(path))
}

pub fn lazy_object_type(path: &str) -> Value {
    object_type("Lazy", Some(path))
}

pub fn soft_object_type(path: &str) -> Value {
    object_type("SoftObject", Some(path))
}

pub fn soft_class_type(path: &str) -> Value {
    object_type("SoftClass", Some(path))
}

pub fn array_type(element: Value) -> Value {
    json!({ "shape": { "kind": "Array", "element": element } })
}

pub fn set_type(element: Value) -> Value {
    json!({ "shape": { "kind": "Set", "element": element } })
}

pub fn map_type(key: Value, value: Value) -> Value {
    json!({ "shape": { "kind": "Map", "key": key, "value": value } })
}

pub fn optional_type(inner: Value) -> Value {
    json!({ "shape": { "kind": "Optional", "inner": inner } })
}

pub fn delegate_type(kind: &str) -> Value {
    json!({ "shape": { "kind": "Delegate", "delegateKind": kind } })
}

pub fn field_path_type() -> Value {
    json!({ "shape": { "kind": "FieldPath" } })
}

pub fn unsupported_type(code: &str) -> Value {
    json!({
        "shape": {
            "kind": "Unsupported",
            "code": code,
            "reason": "fixture unsupported property"
        }
    })
}

pub fn param(name: &str, ty: Value, direction: &str) -> Value {
    json!({ "name": name, "type": ty, "direction": direction })
}

pub fn param_with_default(name: &str, ty: Value, direction: &str, default: Value) -> Value {
    json!({
        "name": name,
        "type": ty,
        "direction": direction,
        "default": default
    })
}

pub fn return_param(ty: Value) -> Value {
    json!({ "name": "ReturnValue", "type": ty, "direction": "out" })
}

pub fn capabilities(callable: bool, event: bool, rpc: bool, thunk_kind: &str) -> Value {
    json!({
        "callable": callable,
        "event": event,
        "rpc": rpc,
        "frameLayoutVerified": callable,
        "thunkKind": thunk_kind
    })
}

pub fn function_with(
    name: &str,
    flags: u32,
    caps: Value,
    params: Vec<Value>,
    return_type: Option<Value>,
    metadata: Value,
) -> Value {
    let mut function = json!({
        "name": name,
        "flags": flags,
        "capabilities": caps,
        "params": params,
        "metadata": metadata
    });
    if let Some(ty) = return_type {
        function["return"] = return_param(ty);
    }
    function
}

pub fn ordinary_function(name: &str, params: Vec<Value>, return_type: Option<Value>) -> Value {
    function_with(
        name,
        FUNC_NATIVE,
        capabilities(true, false, false, "Regular"),
        params,
        return_type,
        json!({}),
    )
}

pub fn ordinary_function_with_metadata(
    name: &str,
    params: Vec<Value>,
    return_type: Option<Value>,
    metadata: Value,
) -> Value {
    function_with(
        name,
        FUNC_NATIVE,
        capabilities(true, false, false, "Regular"),
        params,
        return_type,
        metadata,
    )
}

pub fn static_function(name: &str, params: Vec<Value>, return_type: Option<Value>) -> Value {
    function_with(
        name,
        FUNC_NATIVE | FUNC_STATIC,
        capabilities(true, false, false, "Regular"),
        params,
        return_type,
        json!({}),
    )
}

pub fn custom_thunk_function(
    name: &str,
    flags: u32,
    params: Vec<Value>,
    return_type: Option<Value>,
) -> Value {
    function_with(
        name,
        flags,
        capabilities(false, false, false, "CustomThunk"),
        params,
        return_type,
        json!({}),
    )
}

pub fn wildcard_function(
    name: &str,
    flags: u32,
    params: Vec<Value>,
    return_type: Option<Value>,
) -> Value {
    function_with(
        name,
        flags,
        capabilities(false, false, false, "Wildcard"),
        params,
        return_type,
        json!({}),
    )
}

pub fn property(name: &str, ty: Value) -> Value {
    json!({
        "name": name,
        "type": ty,
        "capabilities": {
            "readable": true,
            "writable": true,
            "replaceable": true,
            "hashable": false,
            "frameSlot": true,
            "containerElement": true
        }
    })
}

pub fn read_only_property(name: &str, ty: Value) -> Value {
    json!({
        "name": name,
        "type": ty,
        "readOnly": true,
        "capabilities": {
            "readable": true,
            "writable": false,
            "replaceable": false,
            "hashable": false,
            "frameSlot": true,
            "containerElement": true
        }
    })
}

pub fn property_with_metadata(mut property: Value, metadata: Value) -> Value {
    property["metadata"] = metadata;
    property
}

pub fn property_with_default(mut property: Value, default: Value) -> Value {
    property["default"] = default;
    property
}

pub fn delegate_property(
    name: &str,
    kind: &str,
    params: Vec<Value>,
    return_type: Option<Value>,
) -> Value {
    let mut signature = json!({ "params": params });
    if let Some(ty) = return_type {
        signature["return"] = ty;
    }
    json!({
        "name": name,
        "type": delegate_type(kind),
        "capabilities": {
            "readable": true,
            "writable": true,
            "replaceable": false,
            "hashable": false,
            "frameSlot": true,
            "containerElement": true
        },
        "delegateSignature": signature
    })
}

pub fn class(name: &str, path: &str, properties: Vec<Value>, functions: Vec<Value>) -> Value {
    json!({
        "kind": "Class",
        "key": type_key(path),
        "module": module_of(path),
        "package": package_of(path),
        "binding": generated_binding(),
        "sourceName": name,
        "interfaces": [],
        "properties": properties,
        "functions": functions,
        "metadata": {}
    })
}

pub fn class_with_super(mut class: Value, super_path: &str) -> Value {
    class["super"] = type_key(super_path);
    class
}

pub fn class_with_interfaces(mut class: Value, interfaces: &[&str]) -> Value {
    class["interfaces"] = Value::Array(interfaces.iter().map(|path| type_key(path)).collect());
    class
}

pub fn interface(name: &str, path: &str, functions: Vec<Value>) -> Value {
    json!({
        "kind": "Interface",
        "key": type_key(path),
        "module": module_of(path),
        "package": package_of(path),
        "binding": generated_binding(),
        "sourceName": name,
        "functions": functions,
        "metadata": {}
    })
}

pub fn structure(name: &str, path: &str, fields: Vec<Value>) -> Value {
    let layout = mirror_layout(&fields, None);
    json!({
        "kind": "Struct",
        "key": type_key(path),
        "module": module_of(path),
        "package": package_of(path),
        "binding": generated_binding(),
        "sourceName": name,
        "fields": fields,
        "layout": layout,
        "metadata": {}
    })
}

pub fn structure_with_alignment(
    name: &str,
    path: &str,
    alignment: u32,
    fields: Vec<Value>,
) -> Value {
    let layout = mirror_layout(&fields, Some(alignment));
    json!({
        "kind": "Struct",
        "key": type_key(path),
        "module": module_of(path),
        "package": package_of(path),
        "binding": generated_binding(),
        "sourceName": name,
        "alignment": alignment,
        "fields": fields,
        "layout": layout,
        "metadata": {}
    })
}

pub fn field(name: &str, ty: Value) -> Value {
    json!({ "name": name, "type": ty })
}

pub fn read_only_field(name: &str, ty: Value) -> Value {
    json!({ "name": name, "type": ty, "readOnly": true })
}

pub fn no_replacement_field(name: &str, ty: Value) -> Value {
    json!({ "name": name, "type": ty, "propertyReplacementUnsupported": true })
}

pub fn enumeration(
    name: &str,
    path: &str,
    underlying: &str,
    flags: bool,
    variants: Vec<Value>,
) -> Value {
    json!({
        "kind": "Enum",
        "key": type_key(path),
        "module": module_of(path),
        "package": package_of(path),
        "binding": generated_binding(),
        "sourceName": name,
        "underlying": underlying,
        "flags": flags,
        "variants": variants
    })
}

pub fn variant(name: &str, value: i64) -> Value {
    json!({ "name": name, "value": value })
}

pub fn snapshot(types: Vec<Value>) -> Value {
    snapshot_with_external(types, Vec::new())
}

pub fn snapshot_with_external(types: Vec<Value>, external: Vec<Value>) -> Value {
    json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "engine": {
            "version": "5.8.4",
            "target": "RurealExampleEditor",
            "targetType": "Editor",
            "configuration": "Development",
            "platform": "Win64",
            "architecture": "x64",
            "module": "Fixture"
        },
        "capabilities": {
            "protocol": ["rureal-ir-v2"],
            "maxContainerDepth": 4
        },
        "types": types,
        "externalTypes": external,
        "diagnostics": []
    })
}

/// Publish the strict `RurealSchema.json` manifest for shards already written
/// into `directory`. Tests use this after writing their fixture shards.
/// Read every generated file under `root` in deterministic path order.
pub fn read_tree(root: &Path) -> Vec<(String, String)> {
    fn visit(root: &Path, current: &Path, output: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(current)
            .expect("read generated directory")
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                visit(root, &path, output);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .expect("relative path")
                    .to_string_lossy()
                    .replace('\\', "/");
                output
                    .push((relative, std::fs::read_to_string(&path).expect("read generated file")));
            }
        }
    }
    let mut files = Vec::new();
    visit(root, root, &mut files);
    files
}

/// Generated isolated split-layout fixture view used by legacy behavior tests.
pub struct GeneratedTree {
    pub files: Vec<(String, String)>,
    pub source: String,
    appended: String,
}

impl Deref for GeneratedTree {
    type Target = str;

    fn deref(&self) -> &str {
        &self.source
    }
}

impl std::fmt::Display for GeneratedTree {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.source)
    }
}

impl GeneratedTree {
    pub fn push_str(&mut self, text: &str) {
        self.source.push_str(text);
        self.appended.push_str(text);
    }

    pub fn compile(&self) -> Result<(), String> {
        let mut files = self.files.clone();
        if !self.appended.is_empty() {
            let index =
                files.iter().position(|(path, _)| path == "lib.rs").expect("generated tree lib.rs");
            files[index].1.push('\n');
            files[index].1.push_str(&self.appended);
        }
        rureal_codegen::compile_fixture::compile_files(&files)
    }
}

pub fn generate_split_tree(reflection: &Path, output: &Path) -> Result<GeneratedTree, String> {
    generate_split_tree_with_report(reflection, output).map(|(tree, _)| tree)
}

pub fn generate_split_tree_with_report(
    reflection: &Path,
    output: &Path,
) -> Result<(GeneratedTree, rureal_codegen::SplitGenerateReport), String> {
    let report = rureal_codegen::generate_split_files(reflection, output, &[])?;
    let files = read_tree(output);
    let source = files.iter().map(|(_, content)| content.as_str()).collect::<Vec<_>>().join("\n");
    Ok((
        GeneratedTree {
            files,
            source,
            appended: String::new(),
        },
        report,
    ))
}

/// Publish the strict `RurealSchema.json` manifest for shards already written
/// into `directory`. Tests use this after writing their fixture shards.
pub fn write_manifest(directory: &std::path::Path) {
    let mut names = std::fs::read_dir(directory)
        .expect("read fixture directory")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".rureal.json"))
        .collect::<Vec<_>>();
    names.sort();

    let mut shards = Vec::new();
    let mut modules = Vec::new();
    let mut identity = json!({
        "version": "5.8.4",
        "target": "RurealExampleEditor",
        "targetType": "Editor",
        "configuration": "Development",
        "platform": "Win64",
        "architecture": "x64"
    });
    let mut identity_found = false;
    for name in &names {
        let bytes = std::fs::read(directory.join(name)).expect("read fixture shard");
        let hash = rureal_ir::bytes_fingerprint(&bytes);
        let mut module_name = String::new();
        let mut module_type = "GameRuntime";
        let mut is_part_of_engine = false;
        let mut packages = Vec::new();
        let mut empty = true;
        if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
            if let Some(engine) = value.get("engine").and_then(Value::as_object) {
                let field = |key: &str| engine.get(key).and_then(Value::as_str);
                module_name = field("module").unwrap_or_default().to_string();
                if module_name.starts_with("Engine")
                    || matches!(
                        module_name.as_str(),
                        "CoreUObject" | "Engine" | "Rureal" | "EnhancedInput"
                    )
                {
                    is_part_of_engine =
                        matches!(module_name.as_str(), "CoreUObject" | "Engine" | "EnhancedInput");
                }
                if !identity_found {
                    if let (
                        Some(version),
                        Some(target),
                        Some(target_type),
                        Some(configuration),
                        Some(platform),
                        Some(architecture),
                    ) = (
                        field("version"),
                        field("target"),
                        field("targetType"),
                        field("configuration"),
                        field("platform"),
                        field("architecture"),
                    ) {
                        identity = json!({
                            "version": version,
                            "target": target,
                            "targetType": target_type,
                            "configuration": configuration,
                            "platform": platform,
                            "architecture": architecture
                        });
                        identity_found = true;
                    }
                }
            }
            if let Some(types) = value.get("types").and_then(Value::as_array) {
                empty = types.is_empty();
                let mut seen = std::collections::BTreeSet::new();
                for declaration in types {
                    if let Some(package) = declaration.get("package").and_then(Value::as_str) {
                        if seen.insert(package.to_string()) {
                            packages.push(package.to_string());
                        }
                    }
                }
                packages.sort();
                if packages.is_empty() && !empty {
                    packages.push("/Script/Fixture".to_string());
                }
            }
        }
        if module_name.is_empty() {
            module_name = "Fixture".to_string();
        }
        if packages.is_empty() {
            packages.push(format!("/Script/{module_name}"));
        }
        if module_type == "GameRuntime" && is_part_of_engine {
            module_type = "EngineRuntime";
        }
        modules.push(json!({
            "name": module_name,
            "moduleType": module_type,
            "isPartOfEngine": is_part_of_engine,
            "packages": packages,
            "empty": empty,
            "shard": name,
            "hash": hash
        }));
        shards.push(json!({ "name": name, "hash": hash }));
    }

    let mut aggregate = String::new();
    for shard in &shards {
        aggregate.push_str(shard["name"].as_str().expect("shard name"));
        aggregate.push('\0');
        aggregate.push_str(shard["hash"].as_str().expect("shard hash"));
        aggregate.push('\n');
    }
    let hash = rureal_ir::bytes_fingerprint(aggregate.as_bytes());
    let manifest = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "identity": identity,
        "hash": hash,
        "shards": shards
    });
    std::fs::write(
        directory.join(rureal_codegen::SCHEMA_IDENTITY_FILE),
        serde_json::to_string_pretty(&manifest).expect("render manifest"),
    )
    .expect("write manifest");
    let module_manifest = json!({
        "schemaVersion": rureal_codegen::SCHEMA_VERSION,
        "irVersion": rureal_codegen::IR_VERSION,
        "exporterVersion": "RurealGlue/0.3.0",
        "identity": identity,
        "modules": modules
    });
    std::fs::write(
        directory.join(rureal_ir::MODULE_MANIFEST_FILE),
        serde_json::to_string_pretty(&module_manifest).expect("render module manifest"),
    )
    .expect("write module manifest");
}
