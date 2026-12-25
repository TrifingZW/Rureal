//! 将已验证的 `rureal-ir` 快照转换为渲染层消费的代码生成模型。

use std::collections::BTreeMap;

use rureal_ir::{
    BindingStatus, ClassDef as IrClassDef, DefaultValue as IrDefaultValue, DelegateDef,
    DelegateKind as IrDelegateKind, DelegateSignatureDef, EnumDef as IrEnumDef,
    FunctionDef as IrFunctionDef, IntegerWidth, InterfaceDef, ParamDef as IrParamDef,
    ParamDirection as IrParamDirection, PropertyDef as IrPropertyDef, RurealSnapshot, ScalarKind,
    StringEncoding, StructDef as IrStructDef, ThunkKind, TypeDef, TypeKey, TypeRef as IrTypeRef,
    TypeShape,
};

use crate::model::{
    CallSpace, ClassDef, DefaultValue, DelegateKind, DelegateSignature, EnumDef, EnumUnderlying,
    EnumVariant, FUNC_EVENT, FUNC_NATIVE, FUNC_NET_CLIENT, FUNC_NET_MULTICAST, FUNC_NET_SERVER,
    FUNC_NET_TARGETS, FUNC_NETWORK, FUNC_STATIC, FunctionDef, FunctionKind, ParamDef,
    ParamDirection, PropertyDef, StructDef, StructFieldDef, TypeName, TypeRef,
};

/// 单个快照转换后的代码生成定义集合。
pub(crate) struct AdaptedSnapshot {
    pub(crate) classes: Vec<ClassDef>,
    pub(crate) structs: Vec<StructDef>,
    pub(crate) enums: Vec<EnumDef>,
}

type DelegateIndex<'a> = BTreeMap<String, &'a DelegateDef>;

/// 将已验证的快照转换为代码生成模型。
pub(crate) fn adapt_snapshot(
    source: &str,
    snapshot: &RurealSnapshot,
) -> Result<AdaptedSnapshot, String> {
    let mut delegates = DelegateIndex::new();
    for definition in &snapshot.types {
        if let TypeDef::Delegate(delegate) = definition {
            delegates.insert(delegate.key.path.to_ascii_lowercase(), delegate);
        }
    }

    let mut classes = Vec::new();
    let mut structs = Vec::new();
    let mut enums = Vec::new();
    for definition in &snapshot.types {
        match definition {
            TypeDef::Class(class) => classes.push(adapt_class(source, class, &delegates)?),
            TypeDef::Interface(interface) => {
                classes.push(adapt_interface(source, interface, &delegates)?);
            }
            TypeDef::Struct(structure) => structs.push(adapt_struct(source, structure)?),
            TypeDef::Enum(enumeration) => enums.push(adapt_enum(source, enumeration)?),
            TypeDef::Delegate(_) | TypeDef::Builtin(_) => {}
        }
    }

    Ok(AdaptedSnapshot {
        classes,
        structs,
        enums,
    })
}

fn adapt_class(
    source: &str,
    class: &IrClassDef,
    delegates: &DelegateIndex<'_>,
) -> Result<ClassDef, String> {
    let module = declaration_module(source, &class.key, &class.module, &class.package)?;
    let mut properties = class
        .properties
        .iter()
        .map(|property| adapt_property(source, &class.key, property, delegates))
        .collect::<Result<Vec<_>, _>>()?;
    properties.sort_by(|left, right| left.name.cmp(&right.name));

    let mut functions = class
        .functions
        .iter()
        .map(|function| adapt_function(source, &class.key, function, delegates))
        .collect::<Result<Vec<_>, _>>()?;
    functions.sort_by(|left, right| left.name.cmp(&right.name));

    Ok(ClassDef {
        name: display_name(&class.key, class.source_name.as_deref()),
        path: class.key.path.clone(),
        module,
        rust_name: None,
        super_path: class.super_class.as_ref().map(|key| key.path.clone()),
        interfaces: class.interfaces.iter().map(|key| key.path.clone()).collect(),
        is_interface: false,
        functions,
        properties,
        flags: class.flags,
        metadata: class.metadata.clone(),
    })
}

fn adapt_interface(
    source: &str,
    interface: &InterfaceDef,
    delegates: &DelegateIndex<'_>,
) -> Result<ClassDef, String> {
    let module = declaration_module(source, &interface.key, &interface.module, &interface.package)?;
    let mut functions = interface
        .functions
        .iter()
        .map(|function| adapt_function(source, &interface.key, function, delegates))
        .collect::<Result<Vec<_>, _>>()?;
    functions.sort_by(|left, right| left.name.cmp(&right.name));

    Ok(ClassDef {
        name: display_name(&interface.key, interface.source_name.as_deref()),
        path: interface.key.path.clone(),
        module,
        rust_name: None,
        super_path: None,
        interfaces: Vec::new(),
        is_interface: true,
        functions,
        properties: Vec::new(),
        flags: 0,
        metadata: interface.metadata.clone(),
    })
}

fn adapt_struct(source: &str, structure: &IrStructDef) -> Result<StructDef, String> {
    let module = declaration_module(source, &structure.key, &structure.module, &structure.package)?;
    let fields = structure
        .fields
        .iter()
        .map(|field| {
            let ty = adapt_type_ref(source, &structure.key, &field.name, &field.ty)?;
            Ok(StructFieldDef {
                name: field.name.clone(),
                ty,
                read_only: field.read_only,
                property_replacement_unsupported: field.property_replacement_unsupported,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let mirrorable = structure.binding.status == BindingStatus::Generated
        && structure.layout.as_ref().is_some_and(|layout| layout.mirrorable);
    let binding_reason = match &structure.binding {
        binding if binding.status == BindingStatus::Generated => None,
        binding => match (&binding.reason_code, &binding.reason) {
            (Some(code), Some(reason)) => Some(format!("{code}: {reason}")),
            (Some(code), None) => Some(code.clone()),
            (None, Some(reason)) => Some(reason.clone()),
            (None, None) => Some("metadataOnly".to_string()),
        },
    };

    Ok(StructDef {
        name: display_name(&structure.key, structure.source_name.as_deref()),
        path: structure.key.path.clone(),
        module,
        rust_name: None,
        fields,
        alignment: structure.alignment,
        mirrorable,
        binding_reason,
        metadata: structure.metadata.clone(),
    })
}

fn adapt_enum(source: &str, enumeration: &IrEnumDef) -> Result<EnumDef, String> {
    let module =
        declaration_module(source, &enumeration.key, &enumeration.module, &enumeration.package)?;
    Ok(EnumDef {
        name: display_name(&enumeration.key, enumeration.source_name.as_deref()),
        path: enumeration.key.path.clone(),
        module,
        rust_name: None,
        underlying: match enumeration.underlying {
            IntegerWidth::Int8 => EnumUnderlying::Int8,
            IntegerWidth::Int16 => EnumUnderlying::Int16,
            IntegerWidth::Int32 => EnumUnderlying::Int32,
            IntegerWidth::Int64 => EnumUnderlying::Int64,
            IntegerWidth::Uint8 => EnumUnderlying::Uint8,
            IntegerWidth::Uint16 => EnumUnderlying::Uint16,
            IntegerWidth::Uint32 => EnumUnderlying::Uint32,
            IntegerWidth::Uint64 => EnumUnderlying::Uint64,
        },
        is_flags: enumeration.flags,
        variants: enumeration
            .variants
            .iter()
            .map(|variant| EnumVariant {
                name: variant.name.clone(),
                value: variant.value,
            })
            .collect(),
        metadata: enumeration.metadata.clone(),
    })
}

fn adapt_property(
    source: &str,
    owner: &TypeKey,
    property: &IrPropertyDef,
    delegates: &DelegateIndex<'_>,
) -> Result<PropertyDef, String> {
    let ty = adapt_type_ref(source, owner, &property.name, &property.ty)?;
    let delegate_signature = match &property.delegate_signature {
        Some(signature) => {
            Some(adapt_delegate_signature(source, owner, &property.name, signature)?)
        }
        None => delegate_signature_from_type(source, owner, property, delegates)?,
    };

    Ok(PropertyDef {
        name: property.name.clone(),
        rust_name: property.source_name.clone(),
        ty,
        flags: property.flags,
        read_only: property.read_only,
        property_replacement_unsupported: !property.capabilities.replaceable,
        getter: property.getter.clone(),
        setter: property.setter.clone(),
        delegate_signature,
        default: property.default_value.as_ref().map(adapt_default),
        metadata: property.metadata.clone(),
    })
}

fn delegate_signature_from_type(
    source: &str,
    owner: &TypeKey,
    property: &IrPropertyDef,
    delegates: &DelegateIndex<'_>,
) -> Result<Option<DelegateSignature>, String> {
    let TypeShape::Delegate {
        key: Some(key),
        ..
    } = &property.ty.shape
    else {
        return Ok(None);
    };
    let Some(definition) = delegates.get(&key.path.to_ascii_lowercase()) else {
        return Ok(None);
    };

    let params = definition
        .params
        .iter()
        .map(|param| adapt_param(source, owner, &property.name, param))
        .collect::<Result<Vec<_>, _>>()?;
    let output = definition
        .return_type
        .as_ref()
        .map(|return_type| adapt_type_ref(source, owner, &property.name, &return_type.ty))
        .transpose()?;
    Ok(Some(DelegateSignature {
        params,
        output,
    }))
}

fn adapt_delegate_signature(
    source: &str,
    owner: &TypeKey,
    member: &str,
    signature: &DelegateSignatureDef,
) -> Result<DelegateSignature, String> {
    let params = signature
        .params
        .iter()
        .map(|param| adapt_param(source, owner, member, param))
        .collect::<Result<Vec<_>, _>>()?;
    let output = signature
        .return_type
        .as_ref()
        .map(|ty| adapt_type_ref(source, owner, member, ty))
        .transpose()?;
    Ok(DelegateSignature {
        params,
        output,
    })
}

fn adapt_function(
    source: &str,
    owner: &TypeKey,
    function: &IrFunctionDef,
    _delegates: &DelegateIndex<'_>,
) -> Result<FunctionDef, String> {
    let kind = function_kind(function);
    let callspace = function_callspace(source, owner, function)?;

    let mut params = Vec::with_capacity(function.params.len());
    for param in &function.params {
        let member = format!("{}.{}", function.name, param.name);
        let mut adapted = adapt_param(source, owner, &member, param)?;
        if adapted.default.is_none() {
            adapted.default = metadata_default(&function.metadata, &adapted.name);
        }
        params.push(adapted);
    }

    let output = function
        .return_type
        .as_ref()
        .map(|return_type| adapt_type_ref(source, owner, &function.name, &return_type.ty))
        .transpose()?;

    Ok(FunctionDef {
        name: function.name.clone(),
        rust_name: function.source_name.clone(),
        kind,
        callspace,
        flags: function.flags,
        params,
        output,
        metadata: function.metadata.clone(),
    })
}

fn adapt_param(
    source: &str,
    owner: &TypeKey,
    member: &str,
    param: &IrParamDef,
) -> Result<ParamDef, String> {
    let ty = adapt_type_ref(source, owner, member, &param.ty)?;
    let direction = match param.direction {
        IrParamDirection::In => ParamDirection::In,
        IrParamDirection::Out => ParamDirection::Out,
        IrParamDirection::InOut => ParamDirection::InOut,
        IrParamDirection::ConstRef => ParamDirection::ConstRef,
    };
    Ok(ParamDef {
        name: param.name.clone(),
        rust_name: param.source_name.clone(),
        ty,
        direction,
        uht_out: matches!(direction, ParamDirection::Out | ParamDirection::InOut),
        default: param.default_value.as_ref().map(adapt_default),
        metadata: param.metadata.clone(),
    })
}

fn function_kind(function: &IrFunctionDef) -> FunctionKind {
    if matches!(function.capabilities.thunk_kind, Some(ThunkKind::CustomThunk)) {
        return FunctionKind::CustomThunk;
    }
    if matches!(function.capabilities.thunk_kind, Some(ThunkKind::Wildcard)) {
        return FunctionKind::Wildcard;
    }
    if function.capabilities.rpc || function.flags & FUNC_NETWORK != 0 {
        return FunctionKind::Rpc;
    }
    if function.capabilities.event || function.flags & FUNC_EVENT != 0 {
        return FunctionKind::BlueprintEvent;
    }
    let is_static = function.flags & FUNC_STATIC != 0;
    let is_native_flag = function.flags & FUNC_NATIVE != 0;
    if !is_native_flag && !is_static && !function.capabilities.callable {
        return FunctionKind::Native;
    }
    if is_static {
        FunctionKind::Static
    } else {
        FunctionKind::Normal
    }
}

fn function_callspace(
    source: &str,
    owner: &TypeKey,
    function: &IrFunctionDef,
) -> Result<CallSpace, String> {
    match function.flags & FUNC_NET_TARGETS {
        0 => Ok(CallSpace::Local),
        FUNC_NET_SERVER => Ok(CallSpace::Server),
        FUNC_NET_CLIENT => Ok(CallSpace::Client),
        FUNC_NET_MULTICAST => Ok(CallSpace::NetMulticast),
        targets => Err(error(
            source,
            Some(owner),
            Some(&function.name),
            "conflicting_network_targets",
            format!(
                "function flags {:#010x} select multiple network targets ({targets:#010x})",
                function.flags
            ),
        )),
    }
}

fn adapt_type_ref(
    source: &str,
    owner: &TypeKey,
    member: &str,
    ty: &IrTypeRef,
) -> Result<TypeRef, String> {
    adapt_shape(source, owner, member, &ty.shape)
}

fn adapt_shape(
    source: &str,
    owner: &TypeKey,
    member: &str,
    shape: &TypeShape,
) -> Result<TypeRef, String> {
    Ok(match shape {
        TypeShape::Scalar {
            scalar,
        } => match scalar {
            ScalarKind::Double => TypeRef::Double,
            ScalarKind::Float => TypeRef::Float,
            ScalarKind::Bool => TypeRef::Bool,
            ScalarKind::Int8 => TypeRef::Int8,
            ScalarKind::Int16 => TypeRef::Int16,
            ScalarKind::Int32 => TypeRef::Int32,
            ScalarKind::Int64 => TypeRef::Int64,
            ScalarKind::Uint8 => TypeRef::Uint8,
            ScalarKind::Uint16 => TypeRef::Uint16,
            ScalarKind::Uint32 => TypeRef::Uint32,
            ScalarKind::Uint64 => TypeRef::Uint64,
        },
        TypeShape::String {
            encoding,
        } => match encoding {
            StringEncoding::FString => TypeRef::String,
            StringEncoding::Name => TypeRef::Name,
            StringEncoding::Text => TypeRef::Text,
            StringEncoding::Utf8String => TypeRef::Utf8String,
            StringEncoding::Utf8 | StringEncoding::Ansi => {
                TypeRef::Unsupported(format!("string:{}", encoding_label(*encoding)))
            }
        },
        TypeShape::Object {
            class,
            reference,
        } => {
            let name = class.as_ref().map_or_else(
                || TypeName::from_short(""),
                |key| TypeName::from_path(key.path.clone()),
            );
            match reference {
                rureal_ir::ObjectRefKind::Object => TypeRef::Object(name),
                rureal_ir::ObjectRefKind::Class => TypeRef::Class(name),
                rureal_ir::ObjectRefKind::Interface => TypeRef::Interface(name),
                rureal_ir::ObjectRefKind::Weak => TypeRef::WeakObject(name),
                rureal_ir::ObjectRefKind::Lazy => TypeRef::LazyObject(name),
                rureal_ir::ObjectRefKind::SoftObject => TypeRef::SoftObject(name),
                rureal_ir::ObjectRefKind::SoftClass => TypeRef::SoftClass(name),
            }
        }
        TypeShape::Struct {
            key,
            ..
        } => TypeRef::Struct(TypeName::from_path(key.path.clone())),
        TypeShape::Enum {
            key,
            ..
        } => TypeRef::Enum(TypeName::from_path(key.path.clone())),
        TypeShape::Interface {
            key,
        } => TypeRef::Interface(TypeName::from_path(key.path.clone())),
        TypeShape::Delegate {
            delegate_kind,
            ..
        } => TypeRef::Delegate(match delegate_kind {
            IrDelegateKind::Multicast => DelegateKind::Multicast,
            IrDelegateKind::Single => DelegateKind::Single,
            IrDelegateKind::Sparse => DelegateKind::Sparse,
        }),
        TypeShape::FieldPath => TypeRef::FieldPath,
        TypeShape::Array {
            element,
        } => TypeRef::Array(Box::new(adapt_type_ref(source, owner, member, element)?)),
        TypeShape::Set {
            element,
        } => TypeRef::Set(Box::new(adapt_type_ref(source, owner, member, element)?)),
        TypeShape::Map {
            key,
            value,
        } => TypeRef::Map(
            Box::new(adapt_type_ref(source, owner, member, key)?),
            Box::new(adapt_type_ref(source, owner, member, value)?),
        ),
        TypeShape::Optional {
            inner,
        } => TypeRef::Optional(Box::new(adapt_type_ref(source, owner, member, inner)?)),
        TypeShape::Unsupported {
            code,
            ..
        } => TypeRef::Unsupported(code.clone()),
    })
}

fn encoding_label(encoding: StringEncoding) -> &'static str {
    match encoding {
        StringEncoding::Utf8 => "utf8",
        StringEncoding::Ansi => "ansi",
        _ => "unknown",
    }
}

fn adapt_default(value: &IrDefaultValue) -> DefaultValue {
    match value {
        IrDefaultValue::Null => DefaultValue::Null,
        IrDefaultValue::Bool {
            value,
        } => DefaultValue::Bool(*value),
        IrDefaultValue::Integer {
            value,
        } => DefaultValue::Integer(*value),
        IrDefaultValue::Unsigned {
            value,
        } => DefaultValue::Unsigned(*value),
        IrDefaultValue::Float {
            value,
        } => DefaultValue::Float(*value),
        IrDefaultValue::String {
            value,
        } => DefaultValue::String(value.clone()),
        IrDefaultValue::Cpp {
            text,
        } => DefaultValue::Cpp(text.clone()),
    }
}

fn metadata_default(metadata: &BTreeMap<String, String>, param_name: &str) -> Option<DefaultValue> {
    let key = format!("CPP_Default_{param_name}");
    metadata
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&key))
        .map(|(_, text)| DefaultValue::Cpp(text.clone()))
}

fn display_name(key: &TypeKey, source_name: Option<&str>) -> String {
    source_name
        .filter(|name| !name.is_empty())
        .map_or_else(|| key.short_name.clone(), str::to_string)
}

fn declaration_module(
    source: &str,
    key: &TypeKey,
    module: &str,
    package: &str,
) -> Result<String, String> {
    let path_module = module_of(source, key)?;
    if module.trim().is_empty() || package.trim().is_empty() {
        return Err(error(
            source,
            Some(key),
            None,
            "invalid_declaration_identity",
            "declaration is missing module or package ownership",
        ));
    }
    if module != path_module {
        return Err(error(
            source,
            Some(key),
            None,
            "declaration_module_mismatch",
            format!("declaration module '{module}' does not match path module '{path_module}'"),
        ));
    }
    Ok(module.to_string())
}

fn module_of(source: &str, key: &TypeKey) -> Result<String, String> {
    let invalid = |message: String| error(source, Some(key), None, "invalid_type_path", message);
    let rest = key
        .path
        .strip_prefix("/Script/")
        .ok_or_else(|| invalid(format!("type path '{}' must start with '/Script/'", key.path)))?;
    let (module, short) = rest.split_once('.').ok_or_else(|| {
        invalid(format!("type path '{}' must be '/Script/Module.Type'", key.path))
    })?;
    if module.is_empty() || short.is_empty() || short.contains('.') || module.contains('/') {
        return Err(invalid(format!("type path '{}' is not '/Script/Module.Type'", key.path)));
    }
    Ok(module.to_string())
}

fn error(
    source: &str,
    owner: Option<&TypeKey>,
    member: Option<&str>,
    code: &str,
    message: impl Into<String>,
) -> String {
    let mut text = format!("{source}: [{code}]");
    if let Some(owner) = owner {
        text.push(' ');
        text.push_str(&owner.path);
    }
    if let Some(member) = member.filter(|name| !name.is_empty()) {
        text.push_str("::");
        text.push_str(member);
    }
    text.push_str(": ");
    text.push_str(&message.into());
    text
}

#[cfg(test)]
pub(crate) fn test_property(value: serde_json::Value) -> PropertyDef {
    let owner = TypeKey {
        path: "/Script/Test.Owner".to_string(),
        short_name: "Owner".to_string(),
    };
    let property: IrPropertyDef = serde_json::from_value(value).expect("v3 property fixture");
    let delegates = DelegateIndex::new();
    adapt_property("Test.rureal.json", &owner, &property, &delegates).expect("property adapts")
}

#[cfg(test)]
pub(crate) fn test_function(value: serde_json::Value) -> FunctionDef {
    let owner = TypeKey {
        path: "/Script/Test.Owner".to_string(),
        short_name: "Owner".to_string(),
    };
    let function: IrFunctionDef = serde_json::from_value(value).expect("v3 function fixture");
    let delegates = DelegateIndex::new();
    adapt_function("Test.rureal.json", &owner, &function, &delegates).expect("function adapts")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse_and_adapt(value: serde_json::Value) -> Result<AdaptedSnapshot, String> {
        let text = value.to_string();
        let snapshot = rureal_ir::parse_snapshot("Test.rureal.json", &text)
            .unwrap_or_else(|diagnostics| panic!("fixture must validate: {diagnostics:?}"));
        adapt_snapshot("Test.rureal.json", &snapshot)
    }

    fn property_capabilities(replaceable: bool) -> serde_json::Value {
        json!({
            "readable": true,
            "writable": true,
            "replaceable": replaceable,
            "hashable": false,
            "frameSlot": true,
            "containerElement": true
        })
    }

    #[test]
    fn adapts_v3_snapshot_fields_types_and_members() {
        let value = json!({
            "schemaVersion": rureal_ir::SCHEMA_VERSION,
            "irVersion": rureal_ir::IR_VERSION,
            "exporterVersion": "RurealGlue/0.3.0",
            "engine": {
                "version": "5.8.4",
                "target": "Fixture",
                "targetType": "Editor",
                "configuration": "Development",
                "platform": "Win64",
                "architecture": "x64",
                "module": "Test"
            },
            "types": [
                {
                    "kind": "Interface",
                    "key": {"path": "/Script/Test.IFace", "shortName": "IFace"},
                    "module": "Test",
                    "package": "/Script/Test",
                    "binding": {"status": "Generated"},
                    "sourceName": "IIFace"
                },
                {
                    "kind": "Class",
                    "key": {"path": "/Script/Test.Base", "shortName": "Base"},
                    "module": "Test",
                    "package": "/Script/Test",
                    "binding": {"status": "Generated"},
                    "sourceName": "UBase"
                },
                {
                    "kind": "Class",
                    "key": {"path": "/Script/Test.Test", "shortName": "Test"},
                    "module": "Test",
                    "package": "/Script/Test",
                    "binding": {"status": "Generated"},
                    "sourceName": "UTest",
                    "super": {"path": "/Script/Test.Base", "shortName": "Base"},
                    "interfaces": [{"path": "/Script/Test.IFace", "shortName": "IFace"}],
                    "flags": 3,
                    "metadata": {"DisplayName": "Test"},
                    "properties": [
                        {
                            "name": "Health",
                            "flags": 1,
                            "type": {"shape": {"kind": "Scalar", "scalar": "Double"}},
                            "capabilities": property_capabilities(true),
                            "default": {"kind": "Float", "value": 1.5},
                            "metadata": {"Category": "Stats"}
                        },
                        {
                            "name": "Target",
                            "type": {
                                "shape": {
                                    "kind": "Object",
                                    "class": {"path": "/Script/Test.Base", "shortName": "Base"},
                                    "reference": "Object"
                                }
                            },
                            "capabilities": property_capabilities(false)
                        },
                        {
                            "name": "OnEvent",
                            "type": {"shape": {"kind": "Delegate", "delegateKind": "Multicast"}},
                            "capabilities": {
                                "readable": true,
                                "writable": true,
                                "replaceable": false,
                                "hashable": false,
                                "frameSlot": true,
                                "containerElement": true
                            },
                            "delegateSignature": {
                                "params": [{
                                    "name": "Value",
                                    "type": {"shape": {"kind": "Scalar", "scalar": "Int32"}},
                                    "direction": "in"
                                }],
                                "return": {"shape": {"kind": "Scalar", "scalar": "Bool"}}
                            }
                        },
                        {
                            "name": "Ansi",
                            "type": {"shape": {"kind": "String", "encoding": "Ansi"}}
                        },
                        {
                            "name": "ShapeMap",
                            "type": {
                                "shape": {
                                    "kind": "Map",
                                    "key": {"shape": {"kind": "Enum", "key": {"path": "/Script/Test.EKind", "shortName": "EKind"}, "underlying": "UInt8", "flags": true}},
                                    "value": {"shape": {"kind": "Struct", "key": {"path": "/Script/Test.FStats", "shortName": "FStats"}}}
                                }
                            },
                            "capabilities": property_capabilities(true)
                        },
                        {
                            "name": "OptionalFlag",
                            "type": {"shape": {"kind": "Optional", "inner": {"shape": {"kind": "Scalar", "scalar": "Bool"}}}},
                            "capabilities": property_capabilities(true)
                        }
                    ],
                    "functions": [
                        {
                            "name": "Normal",
                            "flags": 1024,
                            "capabilities": {"callable": true, "event": false, "rpc": false, "frameLayoutVerified": true, "thunkKind": "Regular"},
                            "params": [
                                {"name": "Value", "type": {"shape": {"kind": "String", "encoding": "FString"}}, "direction": "const_ref", "metadata": {"ScriptName": "InputValue"}},
                                {"name": "Result", "type": {"shape": {"kind": "Scalar", "scalar": "Int32"}}, "direction": "inout"}
                            ],
                            "return": {"name": "ReturnValue", "type": {"shape": {"kind": "Scalar", "scalar": "Bool"}}, "direction": "out"},
                            "metadata": {"CPP_Default_Value": "x"}
                        },
                        {
                            "name": "Static",
                            "flags": 9216,
                            "capabilities": {"callable": true, "event": false, "rpc": false, "frameLayoutVerified": true, "thunkKind": "Regular"}
                        },
                        {
                            "name": "Event",
                            "flags": 134219776,
                            "capabilities": {"callable": true, "event": true, "rpc": false, "frameLayoutVerified": true, "thunkKind": "Regular"}
                        },
                        {
                            "name": "RpcServer",
                            "flags": 2097216,
                            "capabilities": {"callable": true, "event": false, "rpc": true, "frameLayoutVerified": true, "thunkKind": "Regular"},
                            "params": [{"name": "Value", "type": {"shape": {"kind": "Scalar", "scalar": "Int32"}}, "direction": "in"}]
                        },
                        {
                            "name": "RpcClient",
                            "flags": 16777280,
                            "capabilities": {"callable": true, "event": false, "rpc": true, "frameLayoutVerified": true, "thunkKind": "Regular"}
                        },
                        {
                            "name": "RpcMulticast",
                            "flags": 16448,
                            "capabilities": {"callable": true, "event": false, "rpc": true, "frameLayoutVerified": true, "thunkKind": "Regular"}
                        },
                        {
                            "name": "Thunk",
                            "flags": 1024,
                            "capabilities": {"callable": false, "event": false, "rpc": false, "frameLayoutVerified": false, "thunkKind": "CustomThunk"}
                        },
                        {
                            "name": "Wildcard",
                            "flags": 1024,
                            "capabilities": {"callable": false, "event": false, "rpc": false, "frameLayoutVerified": false, "thunkKind": "Wildcard"}
                        },
                        {
                            "name": "NativeEntry",
                            "flags": 0,
                            "capabilities": {"callable": false, "event": false, "rpc": false, "frameLayoutVerified": false, "thunkKind": "Regular"}
                        },
                        {
                            "name": "Restricted",
                            "flags": 1024,
                            "capabilities": {"callable": false, "event": false, "rpc": false, "frameLayoutVerified": false, "thunkKind": "Regular"},
                            "params": [{"name": "Value", "type": {"shape": {"kind": "FieldPath"}}, "direction": "in"}]
                        }
                    ]
                },
                {
                    "kind": "Struct",
                    "key": {"path": "/Script/Test.FStats", "shortName": "FStats"},
                    "module": "Test",
                    "package": "/Script/Test",
                    "binding": {"status": "Generated"},
                    "sourceName": "FStats",
                    "alignment": 8,
                    "fields": [
                        {"name": "Count", "type": {"shape": {"kind": "Scalar", "scalar": "Int32"}}},
                        {"name": "Scale", "type": {"shape": {"kind": "Scalar", "scalar": "Float"}}, "readOnly": true}
                    ],
                    "layout": {
                        "size": 8,
                        "align": 8,
                        "mirrorable": true,
                        "fieldOffsets": [
                            {"name": "Count", "offset": 0, "size": 4},
                            {"name": "Scale", "offset": 4, "size": 4}
                        ]
                    }
                },
                {
                    "kind": "Enum",
                    "key": {"path": "/Script/Test.EKind", "shortName": "EKind"},
                    "module": "Test",
                    "package": "/Script/Test",
                    "binding": {"status": "Generated"},
                    "sourceName": "EKind",
                    "underlying": "UInt8",
                    "flags": true,
                    "variants": [
                        {"name": "First", "value": 0},
                        {"name": "Second", "value": 1}
                    ]
                }
            ]
        });

        let mut value = value;
        value["capabilities"] = json!({
            "maxContainerDepth": 4,
            "types": {
                "/Script/Test.FStats": {
                    "hashable": true,
                    "valueParam": true,
                    "outParam": true,
                    "constRefParam": true,
                    "returnValue": true
                }
            }
        });
        let adapted = parse_and_adapt(value).expect("v3 snapshot adapts");
        assert_eq!(adapted.classes.len(), 3);
        assert_eq!(adapted.structs.len(), 1);
        assert_eq!(adapted.enums.len(), 1);

        let interface = adapted.classes.iter().find(|class| class.name == "IIFace").unwrap();
        assert!(interface.is_interface);
        assert_eq!(interface.path, "/Script/Test.IFace");
        assert_eq!(interface.module, "Test");

        let class = adapted.classes.iter().find(|class| class.name == "UTest").unwrap();
        assert_eq!(class.path, "/Script/Test.Test");
        assert_eq!(class.module, "Test");
        assert_eq!(class.super_path.as_deref(), Some("/Script/Test.Base"));
        assert_eq!(class.interfaces, vec!["/Script/Test.IFace".to_string()]);
        assert_eq!(class.flags, 3);
        assert_eq!(class.metadata.get("DisplayName").map(String::as_str), Some("Test"));

        let property = |name: &str| class.properties.iter().find(|item| item.name == name).unwrap();
        let health = property("Health");
        assert_eq!(health.ty, TypeRef::Double);
        assert_eq!(health.default, Some(DefaultValue::Float(1.5)));
        assert!(!health.property_replacement_unsupported);
        assert_eq!(health.metadata.get("Category").map(String::as_str), Some("Stats"));
        assert_eq!(
            property("Target").ty,
            TypeRef::Object(TypeName::from_path("/Script/Test.Base"))
        );
        assert!(property("Target").property_replacement_unsupported);
        let on_event = property("OnEvent");
        assert_eq!(on_event.ty, TypeRef::Delegate(DelegateKind::Multicast));
        let signature = on_event.delegate_signature.as_ref().unwrap();
        assert_eq!(signature.params.len(), 1);
        assert_eq!(signature.params[0].direction, ParamDirection::In);
        assert_eq!(signature.output, Some(TypeRef::Bool));
        assert_eq!(property("Ansi").ty, TypeRef::Unsupported("string:ansi".to_string()));
        assert_eq!(
            property("ShapeMap").ty,
            TypeRef::Map(
                Box::new(TypeRef::Enum(TypeName::from_path("/Script/Test.EKind"))),
                Box::new(TypeRef::Struct(TypeName::from_path("/Script/Test.FStats")))
            )
        );
        assert_eq!(property("OptionalFlag").ty, TypeRef::Optional(Box::new(TypeRef::Bool)));

        let function = |name: &str| class.functions.iter().find(|item| item.name == name).unwrap();
        let normal = function("Normal");
        assert_eq!(normal.kind, FunctionKind::Normal);
        assert_eq!(normal.callspace, CallSpace::Local);
        assert_eq!(normal.params.len(), 2);
        assert_eq!(normal.params[0].ty, TypeRef::String);
        assert_eq!(normal.params[0].direction, ParamDirection::ConstRef);
        assert_eq!(normal.params[0].metadata_name(), Some("InputValue"));
        assert_eq!(normal.params[0].default, Some(DefaultValue::Cpp("x".to_string())));
        assert!(!normal.params[0].uht_out);
        assert_eq!(normal.params[1].direction, ParamDirection::InOut);
        assert!(normal.params[1].uht_out);
        assert_eq!(normal.output, Some(TypeRef::Bool));
        assert_eq!(function("Static").kind, FunctionKind::Static);
        assert_eq!(function("Event").kind, FunctionKind::BlueprintEvent);
        assert_eq!(function("RpcServer").kind, FunctionKind::Rpc);
        assert_eq!(function("RpcServer").callspace, CallSpace::Server);
        assert_eq!(function("RpcClient").callspace, CallSpace::Client);
        assert_eq!(function("RpcMulticast").callspace, CallSpace::NetMulticast);
        assert_eq!(function("Thunk").kind, FunctionKind::CustomThunk);
        assert_eq!(function("Wildcard").kind, FunctionKind::Wildcard);
        assert_eq!(function("NativeEntry").kind, FunctionKind::Native);
        assert_eq!(function("Restricted").kind, FunctionKind::Normal);
        assert_eq!(function("Restricted").params[0].ty, TypeRef::FieldPath);

        let structure = &adapted.structs[0];
        assert_eq!(structure.name, "FStats");
        assert_eq!(structure.module, "Test");
        assert_eq!(structure.alignment, Some(8));
        assert_eq!(structure.fields[0].ty, TypeRef::Int32);
        assert!(structure.fields[1].read_only);

        let enumeration = &adapted.enums[0];
        assert_eq!(enumeration.name, "EKind");
        assert_eq!(enumeration.underlying, EnumUnderlying::Uint8);
        assert!(enumeration.is_flags);
        assert_eq!(enumeration.variants.len(), 2);
        assert_eq!(enumeration.variants[1].name, "Second");
        assert_eq!(enumeration.variants[1].value, 1);
    }

    #[test]
    fn rejects_conflicting_network_targets_with_location() {
        let value = json!({
            "schemaVersion": rureal_ir::SCHEMA_VERSION,
            "irVersion": rureal_ir::IR_VERSION,
            "exporterVersion": "RurealGlue/0.3.0",
            "engine": {
                "version": "5.8.4",
                "target": "Fixture",
                "targetType": "Editor",
                "configuration": "Development",
                "platform": "Win64",
                "architecture": "x64",
                "module": "Test"
            },
            "types": [{
                "kind": "Class",
                "key": {"path": "/Script/Test.Test", "shortName": "Test"},
                "module": "Test",
                "package": "/Script/Test",
                "binding": {"status": "Generated"},
                "sourceName": "UTest",
                "functions": [{
                    "name": "Broken",
                    "flags": 18874432,
                    "capabilities": {"callable": true, "event": false, "rpc": true, "frameLayoutVerified": true, "thunkKind": "Regular"}
                }]
            }]
        });
        let error = match parse_and_adapt(value) {
            Ok(_) => panic!("conflicting targets must fail"),
            Err(error) => error,
        };
        assert!(error.contains("Test.rureal.json"), "{error}");
        assert!(error.contains("conflicting_network_targets"), "{error}");
        assert!(error.contains("/Script/Test.Test"), "{error}");
        assert!(error.contains("Broken"), "{error}");
    }
}
