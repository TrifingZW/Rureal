//! 各属性宏共享的脚本类型模型。

use std::cell::RefCell;
use std::collections::HashMap;

use crate::prelude::*;
use crate::util::c_lit;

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

pub(crate) use rureal_sys::type_rules::TypeKind as ValueKind;

/// 类型种类来源：语法已知或调用显式属性时已知，否则由 `ScriptTypeMeta` 提供。
#[derive(Clone)]
pub(crate) enum TypeRef {
    Known(ValueKind),
    /// 命名脚本类型；种类与路径来自 `<T as ScriptTypeMeta>`。
    Meta(Box<Type>),
}

impl TypeRef {
    pub(crate) fn known(&self) -> Option<ValueKind> {
        match self {
            Self::Known(kind) => Some(*kind),
            Self::Meta(_) => None,
        }
    }

    pub(crate) fn is_meta(&self) -> bool {
        matches!(self, Self::Meta(_))
    }

    pub(crate) fn is_known(&self, kind: ValueKind) -> bool {
        matches!(self, Self::Known(known) if *known == kind)
    }

    pub(crate) fn is_optional_payload(&self) -> bool {
        match self {
            Self::Known(kind) => kind.is_optional_payload(),
            Self::Meta(_) => true,
        }
    }

    pub(crate) fn needs_type_tree(&self) -> bool {
        match self {
            Self::Known(kind) => kind.needs_type_tree(),
            Self::Meta(_) => false,
        }
    }

    pub(crate) fn is_script_call_slot(&self) -> bool {
        match self {
            Self::Known(kind) => kind.is_script_call_slot(),
            Self::Meta(_) => true,
        }
    }

    pub(crate) fn is_flat_signature_slot(&self) -> bool {
        match self {
            Self::Known(kind) => kind.is_flat_signature_slot(),
            Self::Meta(_) => true,
        }
    }

    pub(crate) fn is_container(&self) -> bool {
        matches!(self, Self::Known(ValueKind::Array | ValueKind::Map | ValueKind::Set))
    }
}

/// 描述符路径来源。
#[derive(Clone)]
pub(crate) enum PathSource {
    Literal(String),
    /// `<T as ScriptTypeMeta>` 提供的路径。
    Meta(Box<Type>),
    /// 未指定具体类型的默认对象引用路径。
    UntypedObject,
}

impl PathSource {
    pub(crate) fn ptr_tokens(&self) -> TokenStream2 {
        match self {
            Self::Literal(path) => c_lit(path),
            Self::Meta(ty) => quote! {
                <#ty as ::rureal::core::script::types::ScriptTypeMeta>::PATH_PTR
            },
            Self::UntypedObject => quote! {
                <::rureal::core::script::types::UntypedObject as
                    ::rureal::core::script::types::ScriptTypeMeta>::PATH_PTR
            },
        }
    }

    pub(crate) fn str_tokens(&self) -> TokenStream2 {
        match self {
            Self::Literal(path) => {
                let literal = syn::LitStr::new(path, Span::call_site());
                quote! { #literal }
            }
            Self::Meta(ty) => quote! {
                <#ty as ::rureal::core::script::types::ScriptTypeMeta>::PATH
            },
            Self::UntypedObject => quote! {
                <::rureal::core::script::types::UntypedObject as
                    ::rureal::core::script::types::ScriptTypeMeta>::PATH
            },
        }
    }

    #[cfg(test)]
    pub(crate) fn literal(&self) -> Option<&str> {
        match self {
            Self::Literal(path) => Some(path),
            Self::Meta(_) | Self::UntypedObject => None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct TypeInfo {
    pub(crate) kind: TypeRef,
    pub(crate) type_path: Option<PathSource>,
    pub(crate) object_inner: Option<Type>,
    pub(crate) is_reference: bool,
    pub(crate) is_mutable_reference: bool,
    pub(crate) inner: Option<Box<TypeInfo>>,
    pub(crate) key: Option<Box<TypeInfo>>,
    pub(crate) rust_type: Option<Type>,
}

pub(crate) fn validate_optional_slot(info: &TypeInfo, span: proc_macro2::Span) -> syn::Result<()> {
    if !info.kind.is_known(ValueKind::Optional) {
        return Ok(());
    }

    let Some(inner) = &info.inner else {
        return Err(syn::Error::new(span, "an Optional function slot requires a payload type"));
    };
    if inner.is_reference
        || !inner.kind.is_optional_payload()
        || info.rust_type.as_ref().is_some_and(|ty| {
            matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|seg| seg.ident == "str"))
        })
    {
        return Err(syn::Error::new(
            span,
            "unsupported Optional function payload; use an owned scalar, string, enum or object reference",
        ));
    }
    Ok(())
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
            "unsupported script type; use a primitive, String, &str, UObj<T> or a reflected named type",
        ));
    };

    if let Some(span) = rureal_sys::syntax::invalid_map_key(path) {
        return Err(syn::Error::new(span, "Option<T> map keys are not supported"));
    }
    let segment =
        path.path.segments.last().ok_or_else(|| syn::Error::new(ty.span(), "empty type path"))?;
    let ident = segment.ident.to_string();

    let explicit_enum = enum_override(&ident);
    let known_kind = ValueKind::from_rust_name(&ident);
    let kind = if explicit_enum.is_some() {
        TypeRef::Known(ValueKind::Enum)
    } else if let Some(kind) = known_kind {
        TypeRef::Known(kind)
    } else if explicit_path.is_some() {
        TypeRef::Known(ValueKind::Struct)
    } else {
        TypeRef::Meta(Box::new(inner.clone()))
    };
    let known = kind.known();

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
        known,
        Some(
            ValueKind::Object
                | ValueKind::WeakObject
                | ValueKind::LazyObject
                | ValueKind::Interface
                | ValueKind::Class
                | ValueKind::SoftObject
                | ValueKind::SoftClass
        )
    )
    .then(|| generics.first().cloned())
    .flatten();
    let rust_type = match &kind {
        TypeRef::Meta(_) => Some(inner.clone()),
        TypeRef::Known(ValueKind::Optional) => generics.first().cloned(),
        TypeRef::Known(
            ValueKind::Enum
            | ValueKind::Struct
            | ValueKind::Array
            | ValueKind::Map
            | ValueKind::Set,
        ) => Some(inner.clone()),
        TypeRef::Known(_) => None,
    };
    let inner = match known {
        Some(ValueKind::Array | ValueKind::Set | ValueKind::Optional) => {
            generics.first().map(|ty| type_info(ty, None).map(Box::new)).transpose()?
        }
        Some(ValueKind::Map) => {
            generics.get(1).map(|ty| type_info(ty, None).map(Box::new)).transpose()?
        }
        _ => None,
    };
    let key = if known == Some(ValueKind::Map) {
        generics.first().map(|ty| type_info(ty, None).map(Box::new)).transpose()?
    } else {
        None
    };
    let inferred_path = if let Some(path) = explicit_enum {
        Some(PathSource::Literal(path))
    } else {
        match &kind {
            TypeRef::Meta(ty) => Some(PathSource::Meta(ty.clone())),
            TypeRef::Known(
                ValueKind::Object
                | ValueKind::WeakObject
                | ValueKind::LazyObject
                | ValueKind::Interface
                | ValueKind::Class
                | ValueKind::SoftObject
                | ValueKind::SoftClass,
            ) => Some(object_path_source(object_inner.as_ref())),
            TypeRef::Known(_) => None,
        }
    };

    Ok(TypeInfo {
        kind,
        type_path: explicit_path
            .map(|path| PathSource::Literal(path.to_string()))
            .or(inferred_path),
        object_inner,
        is_reference,
        is_mutable_reference,
        inner,
        key,
        rust_type,
    })
}

fn object_path_source(inner: Option<&Type>) -> PathSource {
    match inner {
        Some(inner) if !is_unit_type(inner) => PathSource::Meta(Box::new(inner.clone())),
        _ => PathSource::UntypedObject,
    }
}

fn is_unit_type(ty: &Type) -> bool {
    matches!(ty, Type::Tuple(tuple) if tuple.elems.is_empty())
}

pub(crate) fn kind_const(kind: &TypeRef) -> TokenStream2 {
    match kind {
        TypeRef::Known(kind) => {
            let constant = format_ident!("{}", kind.wire_constant());
            quote! { ::rureal::sys::#constant }
        }
        TypeRef::Meta(ty) => quote! {
            <#ty as ::rureal::core::script::types::ScriptTypeMeta>::KIND
        },
    }
}

/// 为具体 Rust 类型生成 `ScriptTypeMeta` 实现，供宏描述符和用户属性使用。
pub(crate) fn script_type_meta_impl(ident: &Ident, kind: ValueKind, path: &str) -> TokenStream2 {
    let kind = kind_const(&TypeRef::Known(kind));
    let path_lit = syn::LitStr::new(path, Span::call_site());
    let path_ptr = c_lit(path);
    quote! {
        impl ::rureal::core::script::types::ScriptTypeMeta for #ident {
            const KIND: u32 = #kind;
            const PATH: &'static str = #path_lit;
            const PATH_PTR: *const ::core::ffi::c_char = #path_ptr;
        }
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
        assert!(info.kind.is_known(ValueKind::Enum));
        assert_eq!(
            info.type_path.as_ref().and_then(PathSource::literal),
            Some("/Script/RurealGenerated.ETestRustColor")
        );
    }

    #[test]
    fn named_types_defer_kind_and_path_to_script_type_meta() {
        for ty in [parse_quote!(EInputEvent), parse_quote!(TestRustPoint)] {
            let info = type_info(&ty, None).expect("type info");
            assert!(info.kind.is_meta(), "naming must not infer a kind");
            assert!(matches!(info.type_path, Some(PathSource::Meta(_))));
        }
    }

    #[test]
    fn explicit_struct_path_marks_a_named_type_as_known_struct() {
        let info =
            type_info(&parse_quote!(MyPoint), Some("/Script/Project.MyPoint")).expect("type info");
        assert!(info.kind.is_known(ValueKind::Struct));
        assert_eq!(
            info.type_path.as_ref().and_then(PathSource::literal),
            Some("/Script/Project.MyPoint")
        );
    }

    #[test]
    fn uint32_has_its_own_reflected_kind() {
        let info = type_info(&parse_quote!(u32), None).expect("type info");
        assert!(info.kind.is_known(ValueKind::UInt32));
    }

    #[test]
    fn primitives_and_known_wrappers_resolve_without_engine_tables() {
        let name = type_info(&parse_quote!(FName), None).expect("name");
        assert!(name.kind.is_known(ValueKind::Name));
        assert!(name.type_path.is_none());

        let object = type_info(&parse_quote!(UObj<AActor>), None).expect("object");
        assert!(object.kind.is_known(ValueKind::Object));
        assert!(
            matches!(object.type_path, Some(PathSource::Meta(ref ty)) if matches!(ty.as_ref(), Type::Path(p) if p.path.is_ident("AActor")))
        );

        let array = type_info(&parse_quote!(RsArray<EMode>), None).expect("array");
        assert!(array.kind.is_known(ValueKind::Array));
        let inner = array.inner.expect("element");
        assert!(inner.kind.is_meta());
    }

    #[test]
    fn untyped_object_wrappers_use_the_core_metadata() {
        let info = type_info(&parse_quote!(UObj), None).expect("object");
        assert!(info.kind.is_known(ValueKind::Object));
        assert!(matches!(info.type_path, Some(PathSource::UntypedObject)));
    }
}
