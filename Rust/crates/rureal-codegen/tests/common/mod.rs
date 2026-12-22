#![allow(dead_code)]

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

pub fn external_type(kind: &str, path: &str) -> Value {
    let hashable = !matches!(kind, "Struct" | "Interface" | "Delegate");
    json!({
        "key": type_key(path),
        "kind": kind,
        "origin": "EngineNotExported",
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
        "sourceName": name,
        "functions": functions,
        "metadata": {}
    })
}

pub fn structure(name: &str, path: &str, fields: Vec<Value>) -> Value {
    json!({
        "kind": "Struct",
        "key": type_key(path),
        "sourceName": name,
        "fields": fields,
        "metadata": {}
    })
}

pub fn structure_with_alignment(
    name: &str,
    path: &str,
    alignment: u32,
    fields: Vec<Value>,
) -> Value {
    json!({
        "kind": "Struct",
        "key": type_key(path),
        "sourceName": name,
        "alignment": alignment,
        "fields": fields,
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
        "exporterVersion": "RurealGlue/0.1.0",
        "engine": {
            "version": "5.8.4",
            "target": "RurealExampleEditor",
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
