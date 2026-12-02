//! 各属性宏共享的脚本类型模型。

use std::cell::RefCell;
use std::collections::HashMap;

use crate::prelude::*;

thread_local! {
    /// 当前宏展开的显式枚举路径覆盖；键为 Rust 类型名。
    static ENUM_OVERRIDES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// 在显式枚举路径覆盖下展开一次宏；离开作用域时恢复之前的覆盖。
pub(crate) struct EnumOverrideGuard {
    previous: HashMap<String, String>,
}

pub(crate) fn enum_overrides(overrides: &[(String, String)]) -> EnumOverrideGuard {
    let previous = ENUM_OVERRIDES.with(|cell| {
        let mut map = cell.borrow_mut();
        let previous = map.clone();
        for (name, path) in overrides {
            map.insert(name.clone(), path.clone());
        }
        previous
    });
    EnumOverrideGuard {
        previous,
    }
}

impl Drop for EnumOverrideGuard {
    fn drop(&mut self) {
        let previous = std::mem::take(&mut self.previous);
        ENUM_OVERRIDES.with(|cell| *cell.borrow_mut() = previous);
    }
}

fn enum_override(ident: &str) -> Option<String> {
    ENUM_OVERRIDES.with(|cell| cell.borrow().get(ident).cloned())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ValueKind {
    Int32,
    Float,
    Double,
    Bool,
    UInt8,
    Int16,
    UInt16,
    Int64,
    UInt64,
    Int8,
    String,
    Name,
    Text,
    Utf8String,
    FieldPath,
    Object,
    Interface,
    WeakObject,
    LazyObject,
    Class,
    SoftObject,
    SoftClass,
    Optional,
    Enum,
    Struct,
    Array,
    Map,
    Set,
}

#[derive(Clone)]
pub(crate) struct TypeInfo {
    pub(crate) kind: ValueKind,
    pub(crate) type_path: Option<String>,
    pub(crate) object_inner: Option<Type>,
    pub(crate) is_reference: bool,
    pub(crate) is_mutable_reference: bool,
    pub(crate) inner: Option<Box<TypeInfo>>,
    pub(crate) key: Option<Box<TypeInfo>>,
    pub(crate) rust_type: Option<Type>,
}

pub(crate) fn return_type_info(output: &ReturnType) -> syn::Result<Option<TypeInfo>> {
    let ReturnType::Type(_, ty) = output else {
        return Ok(None);
    };

    if let Type::Tuple(tuple) = &**ty
        && tuple.elems.is_empty()
    {
        return Ok(None);
    }

    Ok(Some(type_info(ty, None)?))
}

pub(crate) fn type_info(ty: &Type, explicit_path: Option<&str>) -> syn::Result<TypeInfo> {
    let (inner, is_reference, is_mutable_reference) = match ty {
        Type::Reference(reference) => (&*reference.elem, true, reference.mutability.is_some()),
        other => (other, false, false),
    };

    let Type::Path(path) = inner else {
        return Err(syn::Error::new(
            ty.span(),
            "unsupported script type; use a primitive, String, &str, UObj<T> or a named struct",
        ));
    };

    let segment =
        path.path.segments.last().ok_or_else(|| syn::Error::new(ty.span(), "empty type path"))?;
    let ident = segment.ident.to_string();

    let explicit_enum = enum_override(&ident);
    let kind = if explicit_enum.is_some() {
        ValueKind::Enum
    } else {
        match ident.as_str() {
            "i32" => ValueKind::Int32,
            "u32" => {
                return Err(syn::Error::new(
                    ty.span(),
                    "u32 has no distinct reflected property; use i32 or u64",
                ));
            }
            "i64" => ValueKind::Int64,
            "u64" => ValueKind::UInt64,
            "i16" => ValueKind::Int16,
            "u16" => ValueKind::UInt16,
            "i8" => ValueKind::Int8,
            "f32" => ValueKind::Float,
            "f64" => ValueKind::Double,
            "bool" => ValueKind::Bool,
            "u8" => ValueKind::UInt8,
            "String" | "str" => ValueKind::String,
            "FName" => ValueKind::Name,
            "FText" => ValueKind::Text,
            "FUtf8String" => ValueKind::Utf8String,
            "FFieldPath" => ValueKind::FieldPath,
            "UObj" => ValueKind::Object,
            "WeakObjectPtr" => ValueKind::WeakObject,
            "LazyObjectPtr" => ValueKind::LazyObject,
            "UInterface" => ValueKind::Interface,
            "SubclassOf" => ValueKind::Class,
            "SoftObjectPtr" => ValueKind::SoftObject,
            "SoftClassPtr" => ValueKind::SoftClass,
            "Option" | "Optional" => ValueKind::Optional,
            "RsArray" => ValueKind::Array,
            "RsMap" => ValueKind::Map,
            "RsSet" => ValueKind::Set,
            _ if is_enum_ident(&ident) => ValueKind::Enum,
            _ => ValueKind::Struct,
        }
    };

    let generics: Vec<Type> = match &segment.arguments {
        syn::PathArguments::AngleBracketed(arguments) => arguments
            .args
            .iter()
            .filter_map(|arg| match arg {
                syn::GenericArgument::Type(ty) => Some(ty.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };

    let object_inner = matches!(
        kind,
        ValueKind::Object
            | ValueKind::WeakObject
            | ValueKind::LazyObject
            | ValueKind::Interface
            | ValueKind::Class
            | ValueKind::SoftObject
            | ValueKind::SoftClass
    )
    .then(|| generics.first().cloned())
    .flatten();
    let rust_type = match kind {
        ValueKind::Optional => generics.first().cloned(),
        ValueKind::Enum
        | ValueKind::Struct
        | ValueKind::Array
        | ValueKind::Map
        | ValueKind::Set => Some(inner.clone()),
        _ => None,
    };
    let inner = match kind {
        ValueKind::Array | ValueKind::Set | ValueKind::Optional => {
            generics.first().map(|ty| type_info(ty, None).map(Box::new)).transpose()?
        }
        ValueKind::Map => {
            generics.get(1).map(|ty| type_info(ty, None).map(Box::new)).transpose()?
        }
        _ => None,
    };
    let key = if kind == ValueKind::Map {
        generics.first().map(|ty| type_info(ty, None).map(Box::new)).transpose()?
    } else {
        None
    };
    let inferred_path = match kind {
        ValueKind::Object
        | ValueKind::WeakObject
        | ValueKind::LazyObject
        | ValueKind::Interface
        | ValueKind::Class
        | ValueKind::SoftObject
        | ValueKind::SoftClass => object_inner
            .as_ref()
            .and_then(object_type_path)
            .or_else(|| Some("/Script/CoreUObject.Object".to_string())),
        ValueKind::Enum => explicit_enum.or_else(|| {
            engine_enum_path(&ident)
                .map(str::to_string)
                .or_else(|| Some(format!("/Script/RurealGenerated.{ident}")))
        }),
        ValueKind::Struct => Some(
            engine_struct_path(&ident)
                .map(str::to_string)
                .unwrap_or_else(|| format!("/Script/Engine.{ident}")),
        ),
        _ => None,
    };

    Ok(TypeInfo {
        kind,
        type_path: explicit_path.map(str::to_string).or(inferred_path),
        object_inner,
        is_reference,
        is_mutable_reference,
        inner,
        key,
        rust_type,
    })
}

pub(crate) fn object_type_path(ty: &Type) -> Option<String> {
    let Type::Path(path) = ty else {
        return None;
    };
    let ident = path.path.segments.last()?.ident.to_string();
    if ident == "Object" {
        return Some("/Script/CoreUObject.Object".to_string());
    }
    if ident == "Actor" {
        return Some("/Script/Engine.Actor".to_string());
    }

    let stripped = if ident.len() > 1 && matches!(ident.as_bytes()[0], b'U' | b'A' | b'I') {
        &ident[1..]
    } else {
        ident.as_str()
    };

    Some(format!("/Script/Engine.{stripped}"))
}

/// 是否遵循 Unreal 枚举命名约定（`E` + 大写字母）。
///
/// 过程宏无法跨项解析 `#[uenum]`，因此按命名约定区分脚本枚举与结构体；
/// 显式 `#[uproperty(enum_path = "...")]` 仍可覆盖推断。
fn is_enum_ident(ident: &str) -> bool {
    let mut chars = ident.chars();
    matches!(chars.next(), Some('E'))
        && chars.next().is_some_and(|next| next.is_ascii_uppercase())
        && !engine_struct_path(ident).is_some()
}

/// 已知引擎枚举类型的反射路径。
fn engine_enum_path(ident: &str) -> Option<&'static str> {
    match ident {
        "EInputEvent" => Some("/Script/Engine.EInputEvent"),
        "ETriggerEvent" => Some("/Script/EnhancedInput.ETriggerEvent"),
        "EMovementMode" => Some("/Script/Engine.EMovementMode"),
        "ENetMode" => Some("/Script/Engine.ENetMode"),
        "EEndPlayReason" => Some("/Script/Engine.EEndPlayReason"),
        "ECollisionChannel" => Some("/Script/Engine.ECollisionChannel"),
        "ETeleportType" => Some("/Script/Engine.ETeleportType"),
        "EComponentMobility" => Some("/Script/Engine.EComponentMobility"),
        "EAttachmentRule" => Some("/Script/Engine.EAttachmentRule"),
        "EComponentCreationMethod" => Some("/Script/Engine.EComponentCreationMethod"),
        _ => None,
    }
}

/// 已知引擎结构体类型的反射路径。
///
/// Rust 类型名不足以推断非 `Engine` 模块中的结构体路径；这些类型在此映射到
/// 其真实模块，使 `#[uproperty]` 可以省略 `struct_path`。
fn engine_struct_path(ident: &str) -> Option<&'static str> {
    match ident {
        "GameplayTag" => Some("/Script/GameplayTags.GameplayTag"),
        "GameplayTagContainer" => Some("/Script/GameplayTags.GameplayTagContainer"),
        "FKey" => Some("/Script/InputCore.Key"),
        "FPlane" => Some("/Script/CoreUObject.Plane"),
        "FTransform" => Some("/Script/CoreUObject.Transform"),
        "FGuid" => Some("/Script/CoreUObject.Guid"),
        "FIntPoint" => Some("/Script/CoreUObject.IntPoint"),
        "FIntVector" => Some("/Script/CoreUObject.IntVector"),
        "FRandomStream" => Some("/Script/CoreUObject.RandomStream"),
        "FPrimaryAssetId" => Some("/Script/CoreUObject.PrimaryAssetId"),
        "FPrimaryAssetType" => Some("/Script/CoreUObject.PrimaryAssetType"),
        "FTopLevelAssetPath" => Some("/Script/CoreUObject.TopLevelAssetPath"),
        "FSoftObjectPath" => Some("/Script/CoreUObject.SoftObjectPath"),
        "FVector2f" => Some("/Script/CoreUObject.Vector2f"),
        "FVector3f" => Some("/Script/CoreUObject.Vector3f"),
        "FVector4f" => Some("/Script/CoreUObject.Vector4f"),
        "FVector4" => Some("/Script/CoreUObject.Vector4"),
        "FMatrix" => Some("/Script/CoreUObject.Matrix"),
        "FMatrix44f" => Some("/Script/CoreUObject.Matrix44f"),
        "FInstancedStruct" => Some("/Script/CoreUObject.InstancedStruct"),
        "FMargin" => Some("/Script/SlateCore.Margin"),
        "FKeyEvent" => Some("/Script/SlateCore.KeyEvent"),
        "FInputEvent" => Some("/Script/SlateCore.InputEvent"),
        "FInputActionValue" => Some("/Script/EnhancedInput.InputActionValue"),
        "FHitResult" => Some("/Script/Engine.HitResult"),
        "FLatentActionInfo" => Some("/Script/Engine.LatentActionInfo"),
        _ => None,
    }
}

pub(crate) fn kind_const(kind: ValueKind) -> TokenStream2 {
    match kind {
        ValueKind::Int32 => quote! { ::rureal::sys::SCRIPT_TYPE_INT32 },
        ValueKind::Float => quote! { ::rureal::sys::SCRIPT_TYPE_FLOAT },
        ValueKind::Double => quote! { ::rureal::sys::SCRIPT_TYPE_DOUBLE },
        ValueKind::Bool => quote! { ::rureal::sys::SCRIPT_TYPE_BOOL },
        ValueKind::UInt8 => quote! { ::rureal::sys::SCRIPT_TYPE_UINT8 },
        ValueKind::Int16 => quote! { ::rureal::sys::SCRIPT_TYPE_INT16 },
        ValueKind::UInt16 => quote! { ::rureal::sys::SCRIPT_TYPE_UINT16 },
        ValueKind::Int64 => quote! { ::rureal::sys::SCRIPT_TYPE_INT64 },
        ValueKind::UInt64 => quote! { ::rureal::sys::SCRIPT_TYPE_UINT64 },
        ValueKind::Int8 => quote! { ::rureal::sys::SCRIPT_TYPE_INT8 },
        ValueKind::String => quote! { ::rureal::sys::SCRIPT_TYPE_STRING },
        ValueKind::Name => quote! { ::rureal::sys::SCRIPT_TYPE_NAME },
        ValueKind::Text => quote! { ::rureal::sys::SCRIPT_TYPE_TEXT },
        ValueKind::Utf8String => quote! { ::rureal::sys::SCRIPT_TYPE_UTF8_STRING },
        ValueKind::FieldPath => quote! { ::rureal::sys::SCRIPT_TYPE_FIELD_PATH },
        ValueKind::Object => quote! { ::rureal::sys::SCRIPT_TYPE_OBJECT },
        ValueKind::WeakObject => quote! { ::rureal::sys::SCRIPT_TYPE_WEAK_OBJECT },
        ValueKind::LazyObject => quote! { ::rureal::sys::SCRIPT_TYPE_LAZY_OBJECT },
        ValueKind::Interface => quote! { ::rureal::sys::SCRIPT_TYPE_INTERFACE },
        ValueKind::Class => quote! { ::rureal::sys::SCRIPT_TYPE_CLASS },
        ValueKind::SoftObject => quote! { ::rureal::sys::SCRIPT_TYPE_SOFT_OBJECT },
        ValueKind::SoftClass => quote! { ::rureal::sys::SCRIPT_TYPE_SOFT_CLASS },
        ValueKind::Optional => quote! { ::rureal::sys::SCRIPT_TYPE_OPTIONAL },
        ValueKind::Enum => quote! { ::rureal::sys::SCRIPT_TYPE_ENUM },
        ValueKind::Struct => quote! { ::rureal::sys::SCRIPT_TYPE_STRUCT },
        ValueKind::Array => quote! { ::rureal::sys::SCRIPT_TYPE_ARRAY },
        ValueKind::Map => quote! { ::rureal::sys::SCRIPT_TYPE_MAP },
        ValueKind::Set => quote! { ::rureal::sys::SCRIPT_TYPE_SET },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn explicit_enum_override_wins() {
        let _guard = enum_overrides(&[(
            "TestRustColor".to_string(),
            "/Script/RurealGenerated.ETestRustColor".to_string(),
        )]);
        let info = type_info(&parse_quote!(TestRustColor), None).expect("type info");
        assert_eq!(info.kind, ValueKind::Enum);
        assert_eq!(info.type_path.as_deref(), Some("/Script/RurealGenerated.ETestRustColor"));
    }

    #[test]
    fn unreal_enum_naming_is_inferred() {
        let info = type_info(&parse_quote!(EInputEvent), None).expect("type info");
        assert_eq!(info.kind, ValueKind::Enum);
        assert_eq!(info.type_path.as_deref(), Some("/Script/Engine.EInputEvent"));
    }

    #[test]
    fn unsigned_integer_is_rejected() {
        assert!(type_info(&parse_quote!(u32), None).is_err());
    }

    #[test]
    fn user_struct_naming_is_not_an_enum() {
        let info = type_info(&parse_quote!(TestRustPoint), None).expect("type info");
        assert_eq!(info.kind, ValueKind::Struct);
    }
}
