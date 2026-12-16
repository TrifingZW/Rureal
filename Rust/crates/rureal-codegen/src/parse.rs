//! 反射模型的 JSON 解析。
//!
//! 解析层严格区分「模式字段缺失/错型」（硬错误）与「类型合法但生成器
//! 暂不支持」（记为 `Unsupported`，由上层逐成员隔离）。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::model::{
    CallSpace, ClassDef, DefaultValue, DelegateKind, DelegateSignature, EnumDef, EnumUnderlying,
    EnumVariant, FUNC_EVENT, FUNC_NET_CLIENT, FUNC_NET_MULTICAST, FUNC_NET_SERVER,
    FUNC_NET_TARGETS, FUNC_NETWORK, FUNC_STATIC, FunctionDef, FunctionKind, ParamDef,
    ParamDirection, PropertyDef, StructDef, StructFieldDef, TypeName, TypeRef,
};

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

    // Filesystem iteration order must not leak into reports or diagnostics.
    files.sort();
    Ok(files)
}

pub(crate) fn log_unsupported(message: &str) {
    eprintln!("cargo:warning=rureal-codegen: skipped {message}");
}

/// 校验并拆分 `/Script/Module.Type`，返回模块名。
pub(crate) fn parse_module(path: &str, context: &str) -> Result<String, String> {
    let rest = path
        .strip_prefix("/Script/")
        .ok_or_else(|| format!("{context}: type path '{path}' must start with '/Script/'"))?;
    let (module, short) = rest
        .split_once('.')
        .ok_or_else(|| format!("{context}: type path '{path}' must be '/Script/Module.Type'"))?;
    if module.is_empty() || short.is_empty() || short.contains('.') || module.contains('/') {
        return Err(format!("{context}: type path '{path}' is not '/Script/Module.Type'"));
    }
    Ok(module.to_string())
}

/// 校验对象自身声明的路径与短名一致。
///
/// UHT 导出的对象路径省略类前缀（`U`/`A`/`F`/`E`）和 `DEPRECATED_` 标记，
/// 因此比较时允许这些前缀。
fn short_name_matches(name: &str, short: &str) -> bool {
    if name == short {
        return true;
    }
    let stripped = {
        let mut characters = name.chars();
        match characters.next() {
            Some(first) if first.is_ascii_uppercase() => &name[first.len_utf8()..],
            _ => name,
        }
    };
    if stripped == short {
        return true;
    }
    stripped.strip_prefix("DEPRECATED_") == Some(short)
}

pub(crate) fn parse_class(value: &Value, source: &str) -> Result<ClassDef, String> {
    let name = required_string(value, "name", source)?;
    let path = required_string(value, "path", source)?;
    let context = format!("{source}: class '{path}'");
    let module = parse_module(&path, &context)?;
    let path_short = path.rsplit('.').next().unwrap_or_default();
    if !short_name_matches(&name, path_short) {
        return Err(format!("{context}: name '{name}' does not match path '{path}'"));
    }

    let super_path = optional_string(value, "super", &context)?;
    if let Some(super_path) = &super_path {
        parse_module(super_path, &format!("{context}: superclass"))?;
    }

    let mut seen = BTreeSet::new();
    let mut interfaces = Vec::new();
    for item in required_array(value, "interfaces", &context)? {
        let interface = item
            .as_str()
            .ok_or_else(|| format!("{context}: 'interfaces' must contain paths"))?
            .to_string();
        parse_module(&interface, &format!("{context}: interface"))?;
        if !seen.insert(interface.to_ascii_lowercase()) {
            return Err(format!("{context}: duplicate interface '{interface}'"));
        }
        interfaces.push(interface);
    }

    let mut seen = BTreeSet::new();
    let mut properties = Vec::new();
    for item in required_array(value, "properties", &context)? {
        let property = parse_property(item, &context)?;
        if !seen.insert(property.name.to_ascii_lowercase()) {
            return Err(format!("{context}: duplicate property '{}'", property.name));
        }
        properties.push(property);
    }
    properties.sort_by(|left, right| left.name.cmp(&right.name));

    let mut functions = required_array(value, "functions", &context)?
        .iter()
        .map(|item| parse_function(item, &context))
        .collect::<Result<Vec<_>, _>>()?;
    let mut function_names = BTreeSet::new();
    for function in &functions {
        if !function_names.insert(function.name.to_ascii_lowercase()) {
            return Err(format!("{context}: duplicate function '{}'", function.name));
        }
    }
    functions.sort_by(|left, right| left.name.cmp(&right.name));

    let flags = optional_u32(value, "flags", &context)?.unwrap_or(0);
    let metadata = optional_metadata(value, "metadata", &context)?;

    Ok(ClassDef {
        name,
        path,
        module,
        rust_name: optional_string(value, "rustName", &context)?,
        super_path,
        interfaces,
        is_interface: optional_bool(value, "isInterface", &context)?
            || optional_bool(value, "interface", &context)?,
        functions,
        properties,
        flags,
        metadata,
    })
}

pub(crate) fn parse_property(value: &Value, source: &str) -> Result<PropertyDef, String> {
    let name = required_string(value, "name", source)?;
    let context = format!("{source}: property '{name}'");

    let type_value = value.get("type").ok_or_else(|| format!("{context}: missing 'type'"))?;
    let ty = parse_type(type_value, &context)?;
    // An omitted signature is unknown, not equivalent to an empty parameter list.
    let delegate_signature = value
        .get("delegateSignature")
        .map(|signature| {
            if !matches!(&ty, TypeRef::Delegate(_)) {
                return Err(format!("{context}: 'delegateSignature' requires a delegate property"));
            }
            parse_delegate_signature(signature, &format!("{context}: delegateSignature"))
        })
        .transpose()?;

    Ok(PropertyDef {
        name,
        rust_name: optional_string(value, "rustName", &context)?,
        ty,
        flags: optional_u32(value, "flags", &context)?.unwrap_or(0),
        read_only: optional_bool(value, "readOnly", &context)?
            || optional_bool(value, "read_only", &context)?,
        property_replacement_unsupported: optional_bool(
            value,
            "propertyReplacementUnsupported",
            &context,
        )?,
        getter: optional_string(value, "getter", &context)?,
        setter: optional_string(value, "setter", &context)?,
        delegate_signature,
        default: value.get("default").map(|item| parse_default(item, &context)).transpose()?,
        metadata: optional_metadata(value, "metadata", &context)?,
    })
}

fn parse_delegate_signature(value: &Value, context: &str) -> Result<DelegateSignature, String> {
    if !value.is_object() {
        return Err(format!("{context}: expected an object"));
    }
    let mut names = BTreeSet::new();
    let mut params = Vec::new();
    for item in required_array(value, "params", context)? {
        let parameter = parse_param(item, context)?;
        if !names.insert(parameter.name.to_ascii_lowercase()) {
            return Err(format!("{context}: duplicate parameter '{}'", parameter.name));
        }
        params.push(parameter);
    }
    let output =
        value.get("return").map(|ty| parse_type(ty, &format!("{context}: return"))).transpose()?;
    Ok(DelegateSignature {
        params,
        output,
    })
}

pub(crate) fn parse_function(value: &Value, source: &str) -> Result<FunctionDef, String> {
    let name = required_string(value, "name", source)?;
    let context = format!("{source}: function '{name}'");

    let static_flag = optional_bool(value, "static", &context)?;
    let flags = optional_u32(value, "flags", &context)?.unwrap_or(0);
    let mut kind = match optional_string(value, "kind", &context)?.as_deref() {
        None | Some("normal") | Some("function") => {
            if static_flag {
                FunctionKind::Static
            } else {
                FunctionKind::Normal
            }
        }
        Some("static") => FunctionKind::Static,
        Some("blueprint_event") | Some("event") => FunctionKind::BlueprintEvent,
        Some("blueprint_pure") | Some("pure") => FunctionKind::BlueprintPure,
        Some("native") => FunctionKind::Native,
        Some("rpc") => FunctionKind::Rpc,
        Some("custom_thunk") => FunctionKind::CustomThunk,
        Some("wildcard") => FunctionKind::Wildcard,
        Some("cdo") => FunctionKind::Cdo,
        Some(other) => return Err(format!("{context}: unknown function kind '{other}'")),
    };

    let is_static = static_flag || flags & FUNC_STATIC != 0 || kind.is_static_entry();
    let is_rpc = flags & FUNC_NETWORK != 0 || kind == FunctionKind::Rpc;
    let is_event = flags & FUNC_EVENT != 0 || kind == FunctionKind::BlueprintEvent;
    if is_static && (is_rpc || is_event || kind == FunctionKind::Native) {
        return Err(format!(
            "{context}: static entry conflicts with event, RPC or native entry (kind '{}', flags {flags:#010x})",
            kind.as_str()
        ));
    }
    let custom_thunk = optional_bool(value, "customThunk", &context)?;
    let wildcard = optional_bool(value, "wildcard", &context)?;
    kind = match (is_rpc, is_event, is_static, kind) {
        _ if custom_thunk || kind == FunctionKind::CustomThunk => FunctionKind::CustomThunk,
        _ if wildcard || kind == FunctionKind::Wildcard => FunctionKind::Wildcard,
        (true, _, _, _) => FunctionKind::Rpc,
        (_, true, _, _) => FunctionKind::BlueprintEvent,
        (_, _, true, FunctionKind::Normal | FunctionKind::BlueprintPure) => FunctionKind::Static,
        _ => kind,
    };

    let flagged_callspace = match flags & FUNC_NET_TARGETS {
        0 => None,
        FUNC_NET_SERVER => Some(CallSpace::Server),
        FUNC_NET_CLIENT => Some(CallSpace::Client),
        FUNC_NET_MULTICAST => Some(CallSpace::NetMulticast),
        _ => return Err(format!("{context}: conflicting network flags")),
    };
    let callspace = match optional_string(value, "callspace", &context)?.as_deref() {
        None => flagged_callspace.unwrap_or(CallSpace::Local),
        Some("local") => CallSpace::Local,
        Some("server") => CallSpace::Server,
        Some("client") => CallSpace::Client,
        Some("net_multicast") | Some("multicast") => CallSpace::NetMulticast,
        Some(other) => return Err(format!("{context}: unknown callspace '{other}'")),
    };
    if flagged_callspace.is_some_and(|flagged| flagged != callspace) {
        return Err(format!("{context}: callspace conflicts with network flags"));
    }
    if callspace != CallSpace::Local && !is_rpc {
        return Err(format!(
            "{context}: callspace '{}' is only valid for RPC functions",
            callspace.as_str()
        ));
    }

    let output =
        value.get("return").map(|ty| parse_type(ty, &format!("{context}: return"))).transpose()?;

    let mut params = Vec::new();
    let mut names = BTreeSet::new();
    let metadata = optional_metadata(value, "metadata", &context)?;
    for item in required_array(value, "params", &context)? {
        let mut parameter = parse_param(item, &context)?;
        if parameter.default.is_none() {
            let key = format!("CPP_Default_{}", parameter.name);
            parameter.default = metadata
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(&key))
                .map(|(_, text)| DefaultValue::Cpp(text.clone()));
        }
        if !names.insert(parameter.name.to_ascii_lowercase()) {
            return Err(format!("{context}: duplicate parameter '{}'", parameter.name));
        }
        params.push(parameter);
    }

    Ok(FunctionDef {
        name,
        rust_name: optional_string(value, "rustName", &context)?,
        kind,
        callspace,
        flags,
        params,
        output,
        metadata,
    })
}

pub(crate) fn parse_param(value: &Value, source: &str) -> Result<ParamDef, String> {
    let name = required_string(value, "name", source)?;
    let context = format!("{source}: parameter '{name}'");

    let type_value = value.get("type").ok_or_else(|| format!("{context}: missing 'type'"))?;
    let ty = parse_type(type_value, &context)?;

    let out = optional_flag(value, "out", &context)?;
    let is_ref = optional_flag(value, "ref", &context)?;
    let is_const = optional_flag(value, "const", &context)?;
    let explicit_direction = optional_string(value, "direction", &context)?;

    let direction = match explicit_direction.as_deref() {
        Some(text) => {
            let direction = ParamDirection::from_snapshot_name(text)
                .ok_or_else(|| format!("{context}: unknown direction '{text}'"))?;
            if !direction.matches_uht_flags(out, is_ref, is_const) {
                return Err(format!(
                    "{context}: direction '{text}' conflicts with out/ref/const flags"
                ));
            }
            direction
        }
        None => ParamDirection::from_uht_flags(
            out.unwrap_or(false),
            is_ref.unwrap_or(false),
            is_const.unwrap_or(false),
        ),
    };

    Ok(ParamDef {
        name,
        rust_name: optional_string(value, "rustName", &context)?,
        ty,
        direction,
        uht_out: out.unwrap_or(false),
        default: value.get("default").map(|item| parse_default(item, &context)).transpose()?,
        metadata: optional_metadata(value, "metadata", &context)?,
    })
}

pub(crate) fn parse_struct(value: &Value, source: &str) -> Result<StructDef, String> {
    let name = required_string(value, "name", source)?;
    let path = required_string(value, "path", source)?;
    let context = format!("{source}: struct '{path}'");
    let module = parse_module(&path, &context)?;
    let path_short = path.rsplit('.').next().unwrap_or_default();
    if !short_name_matches(&name, path_short) {
        return Err(format!("{context}: name '{name}' does not match path '{path}'"));
    }

    let mut fields = Vec::new();
    let mut names = BTreeSet::new();
    for item in required_array(value, "fields", &context)? {
        let field_name = required_string(item, "name", &context)?;
        let field_context = format!("{context}: field '{field_name}'");
        if !names.insert(field_name.to_ascii_lowercase()) {
            return Err(format!("{context}: duplicate field '{field_name}'"));
        }
        let type_value =
            item.get("type").ok_or_else(|| format!("{field_context}: missing 'type'"))?;
        let ty = parse_type(type_value, &field_context)?;
        fields.push(StructFieldDef {
            name: field_name,
            ty,
            read_only: optional_bool(item, "readOnly", &field_context)?,
            property_replacement_unsupported: optional_bool(
                item,
                "propertyReplacementUnsupported",
                &field_context,
            )?,
        });
    }

    let alignment = optional_u32(value, "alignment", &context)?;
    if alignment.is_some_and(|alignment| alignment == 0 || !alignment.is_power_of_two()) {
        return Err(format!("{context}: 'alignment' must be a positive power of two"));
    }

    Ok(StructDef {
        name,
        path,
        module,
        rust_name: optional_string(value, "rustName", &context)?,
        fields,
        alignment,
        metadata: optional_metadata(value, "metadata", &context)?,
    })
}

pub(crate) fn parse_enum(value: &Value, source: &str) -> Result<EnumDef, String> {
    let name = required_string(value, "name", source)?;
    let path = required_string(value, "path", source)?;
    let context = format!("{source}: enum '{path}'");
    let module = parse_module(&path, &context)?;
    let path_short = path.rsplit('.').next().unwrap_or_default();
    if !short_name_matches(&name, path_short) {
        return Err(format!("{context}: name '{name}' does not match path '{path}'"));
    }

    let underlying_value =
        value.get("underlying").ok_or_else(|| format!("{context}: missing 'underlying'"))?;
    let underlying = parse_enum_underlying(underlying_value, &context)?;

    let raw_variants = value
        .get("values")
        .or_else(|| value.get("variants"))
        .ok_or_else(|| format!("{context}: missing 'values'"))?
        .as_array()
        .ok_or_else(|| format!("{context}: 'values' must be an array"))?;

    let mut variants = Vec::new();
    let mut names = BTreeSet::new();
    let (minimum, maximum) = underlying.range();
    for item in raw_variants {
        let variant_name = required_string(item, "name", &context)?;
        let variant_context = format!("{context}: value '{variant_name}'");
        if !names.insert(variant_name.to_ascii_lowercase()) {
            return Err(format!("{context}: duplicate enum value '{variant_name}'"));
        }
        let number =
            item.get("value").ok_or_else(|| format!("{variant_context}: missing 'value'"))?;
        let number = json_i128(number)
            .ok_or_else(|| format!("{variant_context}: 'value' must be an integer"))?;
        if number < minimum || number > maximum {
            return Err(format!(
                "{variant_context}: value {number} is outside the {} range",
                underlying.rust_repr()
            ));
        }
        variants.push(EnumVariant {
            name: variant_name,
            value: number,
        });
    }

    Ok(EnumDef {
        name,
        path,
        module,
        rust_name: optional_string(value, "rustName", &context)?,
        underlying,
        is_flags: optional_bool(value, "flags", &context)?,
        variants,
        metadata: optional_metadata(value, "metadata", &context)?,
    })
}

/// 解析当前 schema 的类型树。
pub(crate) fn parse_type(value: &Value, source: &str) -> Result<TypeRef, String> {
    let kind = required_string(value, "kind", source)?;

    use rureal_sys::type_rules::TypeKind;

    let Some(class) = TypeKind::from_reflection_name(&kind) else {
        return Ok(TypeRef::Unsupported(kind));
    };

    Ok(match class {
        TypeKind::Double => TypeRef::Double,
        TypeKind::Float => TypeRef::Float,
        TypeKind::Bool => TypeRef::Bool,
        TypeKind::UInt8 => TypeRef::Uint8,
        TypeKind::Int32 => TypeRef::Int32,
        TypeKind::UInt32 => TypeRef::Uint32,
        TypeKind::Int64 => TypeRef::Int64,
        TypeKind::UInt64 => TypeRef::Uint64,
        TypeKind::Int16 => TypeRef::Int16,
        TypeKind::UInt16 => TypeRef::Uint16,
        TypeKind::Int8 => TypeRef::Int8,
        TypeKind::String => TypeRef::String,
        TypeKind::Name => TypeRef::Name,
        TypeKind::Text => TypeRef::Text,
        TypeKind::Utf8String => TypeRef::Utf8String,
        TypeKind::Struct => TypeRef::Struct(parse_type_name(value, source)?),
        TypeKind::Enum => TypeRef::Enum(parse_type_name(value, source)?),
        TypeKind::Object => TypeRef::Object(parse_reference_name(value, source)?),
        TypeKind::Class => TypeRef::Class(parse_reference_name(value, source)?),
        TypeKind::Interface => TypeRef::Interface(parse_reference_name(value, source)?),
        TypeKind::SoftObject => TypeRef::SoftObject(parse_reference_name(value, source)?),
        TypeKind::SoftClass => TypeRef::SoftClass(parse_reference_name(value, source)?),
        TypeKind::FieldPath => TypeRef::FieldPath,
        TypeKind::WeakObject => TypeRef::WeakObject(parse_reference_name(value, source)?),
        TypeKind::LazyObject => TypeRef::LazyObject(parse_reference_name(value, source)?),
        TypeKind::Array => TypeRef::Array(Box::new(parse_inner(value, "inner", source)?)),
        TypeKind::Set => TypeRef::Set(Box::new(parse_inner(value, "inner", source)?)),
        TypeKind::Map => {
            let key = parse_inner(value, "key", source)?;
            let item = parse_inner(value, "value", source)?;
            TypeRef::Map(Box::new(key), Box::new(item))
        }
        TypeKind::Optional => TypeRef::Optional(Box::new(parse_inner(value, "inner", source)?)),
        TypeKind::Delegate => {
            let delegate = optional_string(value, "delegateKind", source)?
                .or(optional_string(value, "delegate", source)?)
                .ok_or_else(|| format!("{source}: delegate type is missing 'delegateKind'"))?;
            TypeRef::Delegate(match delegate.as_str() {
                "multicast" => DelegateKind::Multicast,
                "single" => DelegateKind::Single,
                "sparse" => DelegateKind::Sparse,
                other => return Err(format!("{source}: unknown delegate kind '{other}'")),
            })
        }
        TypeKind::DelegateSingle => TypeRef::Unsupported(kind),
    })
}

fn parse_inner(value: &Value, field: &str, source: &str) -> Result<TypeRef, String> {
    let inner = value.get(field).ok_or_else(|| {
        format!("{source}: {} type is missing its '{field}' type", kind_of(value))
    })?;
    parse_type(inner, source)
}

fn kind_of(value: &Value) -> &str {
    value.get("kind").and_then(Value::as_str).unwrap_or("container")
}

/// 解析命名类型：优先完整路径，其次短名。
fn parse_type_name(value: &Value, source: &str) -> Result<TypeName, String> {
    parse_named(value, source, false)
}

/// 对象/类/接口引用允许省略名称，此时由生成器回退到通用 `ObjectPtr`/`SubclassOf`。
fn parse_reference_name(value: &Value, source: &str) -> Result<TypeName, String> {
    parse_named(value, source, true)
}

fn parse_named(value: &Value, source: &str, optional: bool) -> Result<TypeName, String> {
    let path = optional_string(value, "path", source)?;

    let name = optional_string(value, "name", source)?;

    match (path, name) {
        (Some(path), None) => {
            parse_module(&path, source)?;
            Ok(TypeName::from_path(path))
        }
        (Some(path), Some(name)) => {
            parse_module(&path, source)?;
            let short = path.rsplit('.').next().unwrap_or_default().to_string();
            if !short_name_matches(&name, &short) && !name.starts_with('/') {
                return Err(format!("{source}: type name '{name}' does not match path '{path}'"));
            }
            Ok(TypeName {
                path: Some(path),
                name: short,
            })
        }
        (None, Some(name)) if name.starts_with('/') => {
            parse_module(&name, source)?;
            Ok(TypeName::from_path(name))
        }
        (None, Some(name)) => Ok(TypeName::from_short(name)),
        (None, None) if optional => Ok(TypeName {
            path: None,
            name: String::new(),
        }),
        (None, None) => Err(format!("{source}: named type is missing 'name'/'path'")),
    }
}

fn parse_enum_underlying(value: &Value, source: &str) -> Result<EnumUnderlying, String> {
    let kind = match value {
        Value::String(text) => text.as_str(),
        Value::Object(_) => {
            return Err(format!(
                "{source}: enum 'underlying' must be a kind string in this schema version"
            ));
        }
        _ => return Err(format!("{source}: enum 'underlying' must be a kind string")),
    };
    Ok(match kind {
        "int8" | "i8" => EnumUnderlying::Int8,
        "uint8" | "u8" | "byte" => EnumUnderlying::Uint8,
        "int16" | "i16" => EnumUnderlying::Int16,
        "uint16" | "u16" => EnumUnderlying::Uint16,
        "int32" | "i32" => EnumUnderlying::Int32,
        "uint32" | "u32" => EnumUnderlying::Uint32,
        "int64" | "i64" => EnumUnderlying::Int64,
        "uint64" | "u64" => EnumUnderlying::Uint64,
        other => return Err(format!("{source}: unsupported enum underlying kind '{other}'")),
    })
}

fn parse_default(value: &Value, source: &str) -> Result<DefaultValue, String> {
    Ok(match value {
        Value::Null => DefaultValue::Null,
        Value::Bool(flag) => DefaultValue::Bool(*flag),
        Value::String(text) => DefaultValue::String(text.clone()),
        Value::Number(number) => {
            if let Some(value) = number.as_i64() {
                DefaultValue::Integer(value)
            } else if let Some(value) = number.as_u64() {
                DefaultValue::Unsigned(value)
            } else if let Some(value) = number.as_f64() {
                DefaultValue::Float(value)
            } else {
                return Err(format!("{source}: default number is not representable"));
            }
        }
        _ => return Err(format!("{source}: default must be null, boolean, number or string")),
    })
}

fn json_i128(value: &Value) -> Option<i128> {
    if let Some(value) = value.as_i64() {
        return Some(i128::from(value));
    }
    if let Some(value) = value.as_u64() {
        return Some(i128::from(value));
    }
    None
}

/// 读取一个可省略的元数据对象；值必须是字符串。
fn optional_metadata(
    value: &Value,
    field: &str,
    source: &str,
) -> Result<BTreeMap<String, String>, String> {
    let Some(item) = value.get(field) else {
        return Ok(BTreeMap::new());
    };
    let object = item
        .as_object()
        .ok_or_else(|| format!("{source}: '{field}' must be an object of strings"))?;
    let mut metadata = BTreeMap::new();
    for (key, item) in object {
        let text =
            item.as_str().ok_or_else(|| format!("{source}: '{field}.{key}' must be a string"))?;
        metadata.insert(key.clone(), text.to_string());
    }
    Ok(metadata)
}

/// Require a schema array even when its valid contents are empty.
pub(crate) fn required_array<'a>(
    value: &'a Value,
    field: &str,
    source: &str,
) -> Result<&'a [Value], String> {
    optional_field(value, field, source, "an array", |item| item.as_array().map(Vec::as_slice))?
        .ok_or_else(|| format!("{source}: missing array '{field}'"))
}

/// Omitted flags default to false; an invalid explicit value is not a default.
fn optional_bool(value: &Value, field: &str, source: &str) -> Result<bool, String> {
    Ok(optional_flag(value, field, source)?.unwrap_or(false))
}

fn optional_flag(value: &Value, field: &str, source: &str) -> Result<Option<bool>, String> {
    optional_field(value, field, source, "a boolean", Value::as_bool)
}

fn optional_u32(value: &Value, field: &str, source: &str) -> Result<Option<u32>, String> {
    optional_field(value, field, source, "a 32-bit unsigned integer", |item| {
        item.as_u64().and_then(|number| u32::try_from(number).ok())
    })
}

/// Read a string field that the exporter may omit.
fn optional_string(value: &Value, field: &str, source: &str) -> Result<Option<String>, String> {
    optional_field(value, field, source, "a string", Value::as_str)
        .map(|item| item.map(str::to_string))
}

/// Distinguish an omitted member from an explicitly invalid member.
fn optional_field<'a, T>(
    value: &'a Value,
    field: &str,
    source: &str,
    expected: &str,
    parse: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, String> {
    value
        .get(field)
        .map(|item| parse(item).ok_or_else(|| format!("{source}: '{field}' must be {expected}")))
        .transpose()
}

/// Read a required string and distinguish an absent field from an invalid value.
pub(crate) fn required_string(value: &Value, field: &str, source: &str) -> Result<String, String> {
    optional_string(value, field, source)?
        .ok_or_else(|| format!("{source}: missing string field '{field}'"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TypeRef;
    use serde_json::json;

    /// Empty arrays are valid; missing or malformed arrays are not equivalent to them.
    #[test]
    fn requires_schema_arrays() {
        let empty = json!({"classes": [], "structs": []});
        assert!(required_array(&empty, "classes", "Engine.rureal.json").unwrap().is_empty());
        for invalid in [json!({}), json!({"classes": null}), json!({"classes": {}})] {
            let error = required_array(&invalid, "classes", "Engine.rureal.json").unwrap_err();
            assert!(error.contains("Engine.rureal.json") && error.contains("'classes'"));
        }
        let mut class = json!({
            "name": "UTest", "path": "/Script/Test.Test",
            "interfaces": [], "properties": [], "functions": {}
        });
        let error = parse_class(&class, "Test.rureal.json").err().unwrap();
        assert!(error.contains("/Script/Test.Test") && error.contains("'functions'"));
        class["path"] = json!(42);
        let error = parse_class(&class, "Test.rureal.json").err().unwrap();
        assert!(error.contains("'path' must be a string"));
        let structure = json!({"name": "FPoint", "path": "/Script/Test.Point"});
        let error = parse_struct(&structure, "Test.rureal.json").err().unwrap();
        assert!(error.contains("/Script/Test.Point") && error.contains("'fields'"));
    }

    #[test]
    fn requires_class_interfaces_and_properties() {
        let mut class = json!({
            "name": "UTest", "path": "/Script/Test.Test", "functions": []
        });
        let error = parse_class(&class, "Test.rureal.json").err().unwrap();
        assert!(error.contains("/Script/Test.Test") && error.contains("'interfaces'"));
        class["interfaces"] = json!([]);
        let error = parse_class(&class, "Test.rureal.json").err().unwrap();
        assert!(error.contains("/Script/Test.Test") && error.contains("'properties'"));
    }

    /// Full paths are validated and split into module identities.
    #[test]
    fn validates_type_paths_and_modules() {
        assert_eq!(parse_module("/Script/Engine.Actor", "ctx").unwrap(), "Engine");
        for invalid in ["/Game/Thing", "/Script/Engine", "/Script/.Actor", "/Script/Engine."] {
            assert!(parse_module(invalid, "ctx").is_err(), "{invalid}");
        }
        let class = json!({
            "name": "Wrong",
            "path": "/Script/Test.Test",
            "functions": []
        });
        let error = parse_class(&class, "Test.rureal.json").err().unwrap();
        assert!(error.contains("does not match path"));

        let ty = json!({"kind": "object", "path": "/Script/Engine.Actor", "name": "Actor"});

        let parsed = parse_type(&ty, "ctx").unwrap();
        assert_eq!(parsed, TypeRef::Object(TypeName::from_path("/Script/Engine.Actor")));
    }

    /// Unknown kinds are isolated, not fatal.
    #[test]
    fn unknown_kinds_are_isolated_instead_of_failing_the_schema() {
        let function = json!({
            "name": "Future",
            "params": [{"name": "Value", "type": {"kind": "something_new", "inner": {"kind": "int32"}}}]
        });
        let parsed = parse_function(&function, "Test.rureal.json").expect("schema parses");
        assert!(
            matches!(&parsed.params[0].ty, TypeRef::Unsupported(kind) if kind == "something_new")
        );
    }

    #[test]
    fn rejects_non_boolean_property_replacement_hint() {
        let property = json!({
            "name": "Labels",
            "type": {"kind": "array", "inner": {"kind": "text"}},
            "propertyReplacementUnsupported": "true"
        });
        let error = parse_property(&property, "Test.rureal.json").err().unwrap();
        assert_eq!(
            error,
            "Test.rureal.json: property 'Labels': 'propertyReplacementUnsupported' must be a boolean"
        );
    }

    /// Explicitly wrong direction flags must not silently become by-value parameters.
    #[test]
    fn rejects_invalid_parameter_flags_with_context() {
        let mut function = json!({
            "name": "Probe",
            "params": [{"name": "Value", "type": {"kind": "int32"}, "out": true, "ref": true}]
        });
        let parsed = parse_function(&function, "Test.rureal.json").unwrap();
        assert_eq!(parsed.params[0].direction, ParamDirection::InOut);
        function["params"][0]["out"] = json!("true");
        let error = parse_function(&function, "Test.rureal.json").err().unwrap();
        assert!(error.contains("function 'Probe': parameter 'Value': 'out' must be a boolean"));
    }

    /// Explicit-only schemas and the existing aliases remain supported.
    #[test]
    fn parses_explicit_parameter_directions() {
        for (direction, expected) in [
            ("in", ParamDirection::In),
            ("value", ParamDirection::In),
            ("out", ParamDirection::Out),
            ("inout", ParamDirection::InOut),
            ("in_out", ParamDirection::InOut),
            ("ref", ParamDirection::InOut),
            ("const_ref", ParamDirection::ConstRef),
            ("constref", ParamDirection::ConstRef),
            ("const", ParamDirection::ConstRef),
        ] {
            let function = json!({
                "name": "Probe",
                "params": [{"name": "Value", "type": {"kind": "int32"}, "direction": direction}]
            });
            let parsed = parse_function(&function, "Test.rureal.json").unwrap();
            assert_eq!(parsed.params[0].direction, expected, "{direction}");
        }
    }

    #[test]
    fn rejects_invalid_explicit_directions_instead_of_inferring_from_flags() {
        for (direction, message) in [
            (json!("sideways"), "unknown direction 'sideways'"),
            (json!(""), "unknown direction ''"),
            (json!(null), "'direction' must be a string"),
            (json!(false), "'direction' must be a string"),
        ] {
            let function = json!({
                "name": "Probe",
                "params": [{
                    "name": "Value", "type": {"kind": "int32"},
                    "direction": direction, "out": true
                }]
            });
            let error = parse_function(&function, "Test.rureal.json").err().unwrap();
            assert_eq!(
                error,
                format!("Test.rureal.json: function 'Probe': parameter 'Value': {message}")
            );
        }
    }

    #[test]
    fn parameter_directions_agree_with_uht_flags() {
        use ParamDirection::{ConstRef, In, InOut, Out};

        for (text, out, by_ref, is_const, expected) in [
            ("in", false, false, false, In),
            ("in", false, false, true, In),
            ("out", true, false, false, Out),
            ("inout", false, true, false, InOut),
            ("inout", true, true, false, InOut),
            ("const_ref", true, false, true, ConstRef),
            ("const_ref", false, true, true, ConstRef),
            ("const_ref", true, true, true, ConstRef),
        ] {
            let mut param = json!({"name": "Value", "type": {"kind": "int32"}});
            for (field, value) in [("out", out), ("ref", by_ref), ("const", is_const)] {
                if value {
                    param[field] = json!(true);
                }
            }
            // Legacy flags-only input and the exporter's sparse flags with a direction.
            assert_eq!(parse_param(&param, "Test.rureal.json").unwrap().direction, expected);
            param["direction"] = json!(text);
            assert_eq!(parse_param(&param, "Test.rureal.json").unwrap().direction, expected);
            // With all flags supplied, only the one canonical direction is possible.
            param["out"] = json!(out);
            param["ref"] = json!(by_ref);
            param["const"] = json!(is_const);
            for candidate in ["in", "out", "inout", "const_ref"] {
                param["direction"] = json!(candidate);
                let parsed = parse_param(&param, "Test.rureal.json");
                if candidate == text {
                    assert_eq!(parsed.unwrap().direction, expected);
                } else {
                    assert_eq!(
                        parsed.err().unwrap(),
                        format!(
                            "Test.rureal.json: parameter 'Value': direction '{candidate}' conflicts with out/ref/const flags"
                        ),
                    );
                }
            }
        }
    }

    #[test]
    fn partial_flags_must_allow_the_explicit_direction() {
        for (text, flags, valid) in [
            ("in", json!({"out": true}), false),
            ("out", json!({"ref": true}), false),
            ("out", json!({"out": false}), false),
            ("inout", json!({"ref": false}), false),
            ("inout", json!({"out": true, "const": true}), false),
            ("inout", json!({"out": true}), true),
            ("const_ref", json!({"const": false}), false),
            ("const_ref", json!({"out": false, "ref": false}), false),
            ("const_ref", json!({"out": false}), true),
            ("const_ref", json!({"ref": false}), true),
            ("const_ref", json!({"const": true}), true),
        ] {
            let mut param = flags;
            param["name"] = json!("Value");
            param["type"] = json!({"kind": "int32"});
            param["direction"] = json!(text);
            let parsed = parse_param(&param, "Test.rureal.json");
            if valid {
                assert!(parsed.is_ok(), "{param}");
            } else {
                assert_eq!(
                    parsed.err().unwrap(),
                    format!(
                        "Test.rureal.json: parameter 'Value': direction '{text}' conflicts with out/ref/const flags"
                    ),
                );
            }
        }
    }

    #[test]
    fn rejects_contradictory_delegate_parameter_flags() {
        let property = json!({
            "name": "OnProbe",
            "type": {"kind": "delegate", "delegateKind": "single"},
            "delegateSignature": {"params": [{
                "name": "Result", "type": {"kind": "int32"}, "direction": "out", "out": false
            }]}
        });
        let error = parse_property(&property, "Test.rureal.json").err().unwrap();
        assert_eq!(
            error,
            "Test.rureal.json: property 'OnProbe': delegateSignature: parameter 'Result': direction 'out' conflicts with out/ref/const flags",
        );
    }

    #[test]
    fn validates_network_and_static_entry_flags() {
        let mut rpc = json!({"name": "Remote", "flags": 0x0020_0040, "params": []});
        let parsed = parse_function(&rpc, "Test.rureal.json").unwrap();
        assert_eq!(parsed.kind, FunctionKind::Rpc);
        assert_eq!(parsed.callspace, CallSpace::Server);
        rpc["callspace"] = json!("local");
        assert!(
            parse_function(&rpc, "Test.rureal.json").err().unwrap().contains("callspace conflicts")
        );

        let invalid = json!({"name": "StaticEvent", "flags": 0x0800_2000, "params": []});
        assert!(
            parse_function(&invalid, "Test.rureal.json")
                .err()
                .unwrap()
                .contains("static entry conflicts")
        );
        let ordinary = json!({"name": "PublicNative", "flags": 0x0002_0400, "params": []});
        assert_eq!(
            parse_function(&ordinary, "Test.rureal.json").unwrap().kind,
            FunctionKind::Normal
        );
    }

    /// Duplicate parameter/function identities are hard schema errors.
    #[test]
    fn rejects_duplicate_members() {
        let function = json!({
            "name": "Probe",
            "params": [
                {"name": "Value", "type": {"kind": "int32"}},
                {"name": "value", "type": {"kind": "int32"}}
            ]
        });
        let error = parse_function(&function, "Test.rureal.json").err().unwrap();
        assert!(error.contains("duplicate parameter 'value'"));

        let class = json!({
            "name": "UTest",
            "path": "/Script/Test.Test",
            "interfaces": [],
            "properties": [],
            "functions": [
                {"name": "Probe", "params": []},
                {"name": "probe", "params": []}
            ]
        });
        let error = parse_class(&class, "Test.rureal.json").err().unwrap();
        assert!(error.contains("duplicate function 'probe'"));
    }

    /// v2 enums record signedness/width, flags and range-checked values.
    #[test]
    fn parses_enums_and_rejects_invalid_underlying_values() {
        let value = json!({
            "name": "EFlag",
            "path": "/Script/Test.Flag",
            "underlying": "uint8",
            "flags": true,
            "values": [
                {"name": "None", "value": 0},
                {"name": "First", "value": 1},
                {"name": "High", "value": 128}
            ]
        });
        let parsed = parse_enum(&value, "Test.rureal.json").unwrap();
        assert_eq!(parsed.underlying, EnumUnderlying::Uint8);
        assert!(parsed.is_flags);
        assert_eq!(parsed.variants.len(), 3);

        let mut invalid = value.clone();
        invalid["name"] = json!("EFlag");
        invalid["path"] = json!("/Script/Test.Flag");
        invalid["values"][2]["value"] = json!(256);
        let error = parse_enum(&invalid, "Test.rureal.json").err().unwrap();
        assert!(error.contains("outside the u8 range"));

        let duplicate = value.clone();
        let mut duplicate = duplicate;
        duplicate["values"][1]["name"] = json!("none");
        let error = parse_enum(&duplicate, "Test.rureal.json").err().unwrap();
        assert!(error.contains("duplicate enum value"));
    }

    /// Defaults and metadata are strict; wrong value types keep member context.
    #[test]
    fn parses_defaults_and_metadata() {
        let function = json!({
            "name": "Probe",
            "kind": "blueprint_event",
            "callspace": "local",
            "flags": 16,
            "metadata": {"ScriptName": "DoProbe"},
            "params": [{
                "name": "Value",
                "type": {"kind": "float"},
                "default": 1.5,
                "metadata": {"ScriptName": "Amount"}
            }]
        });
        let parsed = parse_function(&function, "Test.rureal.json").unwrap();
        assert_eq!(parsed.kind, FunctionKind::BlueprintEvent);
        assert_eq!(parsed.flags, 16);
        assert_eq!(parsed.metadata_name(), Some("DoProbe"));
        assert_eq!(parsed.params[0].default, Some(DefaultValue::Float(1.5)));
        assert_eq!(parsed.params[0].metadata_name(), Some("Amount"));

        let invalid = json!({
            "name": "Probe",
            "params": [{
                "name": "Value",
                "type": {"kind": "float"},
                "metadata": {"ScriptName": 3}
            }]
        });
        let error = parse_function(&invalid, "Test.rureal.json").err().unwrap();
        assert!(error.contains("parameter 'Value'") && error.contains("metadata.ScriptName"));
    }

    #[test]
    fn parses_delegate_optional_and_weak_object_kinds() {
        let delegate = json!({"kind": "delegate", "delegateKind": "multicast"});
        assert_eq!(
            parse_type(&delegate, "ctx").unwrap(),
            TypeRef::Delegate(DelegateKind::Multicast)
        );
        let missing = json!({"kind": "delegate"});
        let error = parse_type(&missing, "ctx").err().unwrap();
        assert!(error.contains("delegateKind"));

        let optional = json!({"kind": "optional", "inner": {"kind": "int32"}});
        assert_eq!(
            parse_type(&optional, "ctx").unwrap(),
            TypeRef::Optional(Box::new(TypeRef::Int32))
        );

        let weak = json!({"kind": "weak_object", "name": "AActor"});
        assert_eq!(
            parse_type(&weak, "ctx").unwrap(),
            TypeRef::WeakObject(TypeName::from_short("AActor"))
        );
    }

    /// Legacy flags recover static/event entries when `kind` is absent.
    #[test]
    fn function_flags_drive_entry_kind() {
        let function = json!({
            "name": "StaticFromFlags",
            "flags": 8192,
            "params": []
        });
        let parsed = parse_function(&function, "Test.rureal.json").unwrap();
        assert_eq!(parsed.kind, FunctionKind::Static);

        let function = json!({
            "name": "EventFromFlags",
            "flags": 134217728,
            "params": []
        });
        let parsed = parse_function(&function, "Test.rureal.json").unwrap();
        assert_eq!(parsed.kind, FunctionKind::BlueprintEvent);
    }

    /// UHT omits prefixes and `DEPRECATED_` markers in object paths.
    #[test]
    fn path_names_tolerate_uht_prefixes() {
        assert!(short_name_matches("UObject", "Object"));
        assert!(short_name_matches("AActor", "Actor"));
        assert!(short_name_matches("FVector", "Vector"));
        assert!(short_name_matches("EKind", "Kind"));
        assert!(short_name_matches("UDEPRECATED_Node", "Node"));
        assert!(!short_name_matches("UDifferent", "Node"));
    }

    #[test]
    fn struct_fields_require_type_trees() {
        let mut structure = json!({
            "name": "FPoint",
            "path": "/Script/Test.Point",
            "fields": [{"name": "X", "kind": "double"}]
        });
        let error = parse_struct(&structure, "Test.rureal.json").err().unwrap();
        assert!(error.contains("field 'X': missing 'type'"));

        structure["fields"] = json!([
            {"name": "X", "type": {"kind": "double"}},
            {"name": "Kind", "type": {"kind": "enum", "path": "/Script/Test.Kind"}}
        ]);
        let parsed = parse_struct(&structure, "Test.rureal.json").unwrap();
        assert_eq!(parsed.fields[0].ty, TypeRef::Double);
        assert_eq!(parsed.fields[1].ty, TypeRef::Enum(TypeName::from_path("/Script/Test.Kind")));
    }

    #[test]
    fn parses_optional_struct_alignment_and_rejects_invalid_values() {
        let mut structure = json!({
            "name": "FPoint",
            "path": "/Script/Test.Point",
            "fields": [{"name": "X", "type": {"kind": "double"}}]
        });
        assert_eq!(parse_struct(&structure, "Test.rureal.json").unwrap().alignment, None);

        for alignment in [1, 4, 16] {
            structure["alignment"] = json!(alignment);
            assert_eq!(
                parse_struct(&structure, "Test.rureal.json").unwrap().alignment,
                Some(alignment)
            );
        }

        for invalid in [0, 3, 24] {
            structure["alignment"] = json!(invalid);
            let error = parse_struct(&structure, "Test.rureal.json").err().unwrap();
            assert_eq!(
                error,
                "Test.rureal.json: struct '/Script/Test.Point': 'alignment' must be a positive power of two"
            );
        }
        for invalid in [json!(null), json!("16"), json!(1.5), json!({})] {
            structure["alignment"] = invalid;
            let error = parse_struct(&structure, "Test.rureal.json").err().unwrap();
            assert_eq!(
                error,
                "Test.rureal.json: struct '/Script/Test.Point': 'alignment' must be a 32-bit unsigned integer"
            );
        }
    }

    #[test]
    fn parses_optional_struct_field_write_flags_strictly() {
        let mut structure = json!({
            "name": "FPoint",
            "path": "/Script/Test.Point",
            "fields": [
                {"name": "Old", "type": {"kind": "double"}},
                {"name": "ReadOnly", "type": {"kind": "double"}, "readOnly": true,
                    "propertyReplacementUnsupported": false},
                {"name": "NoReplacement", "type": {"kind": "double"}, "readOnly": false,
                    "propertyReplacementUnsupported": true}
            ]
        });
        let parsed = parse_struct(&structure, "Test.rureal.json").unwrap();
        let flags: Vec<_> = parsed
            .fields
            .iter()
            .map(|field| (field.read_only, field.property_replacement_unsupported))
            .collect();
        assert_eq!(flags, [(false, false), (true, false), (false, true)]);

        for key in ["readOnly", "propertyReplacementUnsupported"] {
            for bad in [json!(null), json!("true"), json!(1), json!({})] {
                structure["fields"][0][key] = bad;
                let error = parse_struct(&structure, "Test.rureal.json").err().unwrap();
                assert_eq!(
                    error,
                    format!(
                        "Test.rureal.json: struct '/Script/Test.Point': field 'Old': '{key}' must be a boolean"
                    )
                );
            }
            structure["fields"][0].as_object_mut().unwrap().remove(key);
        }
    }
}
