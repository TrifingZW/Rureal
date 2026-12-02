//! 反射模型的 JSON 解析。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::model::{ClassDef, FunctionDef, ParamDef, StructDef, TypeRef};

pub(crate) fn collect_inputs(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;

    let mut files = Vec::new();
    for entry in entries {
        let path =
            entry.map_err(|error| format!("cannot read {}: {error}", directory.display()))?.path();
        let is_manifest = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".rureal.json"));
        if is_manifest {
            files.push(path);
        }
    }

    Ok(files)
}

pub(crate) fn parse_class(value: &Value, source: &str) -> Result<ClassDef, String> {
    let name = required_string(value, "name", source)?;
    let path = required_string(value, "path", source)?;
    let super_path = value.get("super").and_then(Value::as_str).map(str::to_string);

    let mut functions = Vec::new();
    if let Some(items) = value.get("functions").and_then(Value::as_array) {
        for item in items {
            functions.push(parse_function(item, source)?);
        }
    }
    functions.sort_by(|left, right| left.name.cmp(&right.name));

    Ok(ClassDef {
        name,
        path,
        super_path,
        functions,
    })
}

pub(crate) fn parse_function(value: &Value, source: &str) -> Result<FunctionDef, String> {
    let name = required_string(value, "name", source)?;
    let is_static = value.get("static").and_then(Value::as_bool).unwrap_or(false);
    let output = match value.get("return") {
        Some(type_value) => Some(parse_type(type_value, source)?),
        None => None,
    };

    let mut params = Vec::new();
    if let Some(items) = value.get("params").and_then(Value::as_array) {
        for item in items {
            let param_name = required_string(item, "name", source)?;
            let type_value = item
                .get("type")
                .ok_or_else(|| format!("{source}: parameter '{param_name}' has no type"))?;
            params.push(ParamDef {
                name: param_name,
                ty: parse_type(type_value, source)?,
                is_out: item.get("out").and_then(Value::as_bool).unwrap_or(false),
                is_const: item.get("const").and_then(Value::as_bool).unwrap_or(false),
                is_ref: item.get("ref").and_then(Value::as_bool).unwrap_or(false),
            });
        }
    }

    Ok(FunctionDef {
        name,
        is_static,
        params,
        output,
    })
}

pub(crate) fn parse_type(value: &Value, source: &str) -> Result<TypeRef, String> {
    let kind = required_string(value, "kind", source)?;

    Ok(match kind.as_str() {
        "double" => TypeRef::Double,
        "float" => TypeRef::Float,
        "bool" => TypeRef::Bool,
        "uint8" => TypeRef::Uint8,
        "int32" => TypeRef::Int32,
        "int64" => TypeRef::Int64,
        "uint64" => TypeRef::Uint64,
        "int16" => TypeRef::Int16,
        "uint16" => TypeRef::Uint16,
        "int8" => TypeRef::Int8,
        "string" => TypeRef::String,
        "name" => TypeRef::Name,
        "text" => TypeRef::Text,
        "utf8_string" => TypeRef::Utf8String,
        "struct" => {
            let name = value
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{source}: struct type is missing its name"))?;
            TypeRef::Struct(name.to_string())
        }
        "object" => TypeRef::Object,
        "class" => TypeRef::Class,
        "interface" => TypeRef::Interface,
        "soft_object" => TypeRef::SoftObject,
        "soft_class" => TypeRef::SoftClass,
        "enum" => {
            let name = value
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{source}: enum type is missing its name"))?;
            TypeRef::Enum(name.to_string())
        }
        "array" => {
            let inner = value
                .get("inner")
                .ok_or_else(|| format!("{source}: array type is missing its inner type"))?;
            TypeRef::Array(Box::new(parse_type(inner, source)?))
        }
        "set" => {
            let inner = value
                .get("inner")
                .ok_or_else(|| format!("{source}: set type is missing its inner type"))?;
            TypeRef::Set(Box::new(parse_type(inner, source)?))
        }
        "map" => {
            let key = value
                .get("key")
                .ok_or_else(|| format!("{source}: map type is missing its key type"))?;
            let item = value
                .get("value")
                .ok_or_else(|| format!("{source}: map type is missing its value type"))?;
            TypeRef::Map(Box::new(parse_type(key, source)?), Box::new(parse_type(item, source)?))
        }
        other => return Err(format!("{source}: unsupported type kind '{other}'")),
    })
}

pub(crate) fn parse_struct(value: &Value, source: &str) -> Result<StructDef, String> {
    let name = required_string(value, "name", source)?;
    let path = required_string(value, "path", source)?;

    let mut fields = Vec::new();
    if let Some(items) = value.get("fields").and_then(Value::as_array) {
        for item in items {
            let field_name = required_string(item, "name", source)?;
            let kind = required_string(item, "kind", source)?;
            if kind != "double"
                && kind != "float"
                && kind != "bool"
                && kind != "uint8"
                && kind != "int32"
                && kind != "int64"
                && kind != "uint64"
                && kind != "int16"
                && kind != "uint16"
                && kind != "int8"
            {
                return Err(format!(
                    "{source}: struct field {name}::{field_name} has unsupported kind '{kind}'"
                ));
            }
            fields.push((field_name, kind));
        }
    }

    Ok(StructDef {
        name,
        path,
        fields,
    })
}

pub(crate) fn required_string(value: &Value, field: &str, source: &str) -> Result<String, String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{source}: missing string field '{field}'"))
}
