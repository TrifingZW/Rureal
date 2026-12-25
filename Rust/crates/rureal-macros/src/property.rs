//! 属性解析、同步与默认值处理。

use crate::metadata::Metadata;
use crate::prelude::*;
use crate::types::{PathSource, TypeInfo, TypeRef, ValueKind, type_info};
use crate::util::pascal_case;
use rureal_sys::SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY;
use rureal_sys::syntax::PropertyOptions;

pub(crate) struct PropertySpec {
    pub(crate) ident: Ident,
    pub(crate) ue_name: String,
    pub(crate) kind: TypeRef,
    pub(crate) flags: u32,
    pub(crate) type_path: Option<PathSource>,
    pub(crate) default_number: f64,
    pub(crate) default_string: Option<String>,
    pub(crate) rep_notify: Option<String>,
    pub(crate) getter: Option<String>,
    pub(crate) setter: Option<String>,
    pub(crate) lifetime_condition: Option<String>,
    pub(crate) attachment_component: Option<String>,
    pub(crate) attachment_socket: Option<String>,
    pub(crate) inner_kind: Option<TypeRef>,
    pub(crate) inner_type_path: Option<PathSource>,
    pub(crate) key_kind: Option<TypeRef>,
    pub(crate) key_type_path: Option<PathSource>,
    pub(crate) value_kind: Option<TypeRef>,
    pub(crate) value_type_path: Option<PathSource>,
    pub(crate) rust_type: Option<Type>,
    pub(crate) rust_field_ty: Type,
    pub(crate) info: TypeInfo,
    pub(crate) metadata: Metadata,
}

impl PropertySpec {
    /// Checks the flags and metadata that forbid direct storage writes on the host.
    pub(crate) fn allows_storage_write(&self) -> bool {
        self.flags & SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY == 0
            && !self
                .metadata
                .entries()
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case("BlueprintSetter"))
    }
}

pub(crate) fn is_uproperty(attribute: &Attribute) -> bool {
    rureal_sys::syntax::attribute_is(attribute, "uproperty")
}

fn apply_struct_path(info: &mut TypeInfo, struct_path: &str) -> bool {
    match info.kind.clone() {
        TypeRef::Meta(_) | TypeRef::Known(ValueKind::Struct) => {
            info.kind = TypeRef::Known(ValueKind::Struct);
            info.type_path = Some(PathSource::Literal(struct_path.to_string()));
            true
        }
        TypeRef::Known(ValueKind::Array | ValueKind::Set | ValueKind::Optional) => {
            info.inner.as_mut().is_some_and(|inner| apply_struct_path(inner, struct_path))
        }
        TypeRef::Known(ValueKind::Map) => {
            let key = info.key.as_mut().is_some_and(|key| apply_struct_path(key, struct_path));
            let value =
                info.inner.as_mut().is_some_and(|value| apply_struct_path(value, struct_path));
            key || value
        }
        _ => false,
    }
}

pub(crate) fn apply_enum_path(info: &mut TypeInfo, enum_path: &str) -> bool {
    match info.kind.clone() {
        TypeRef::Meta(_) | TypeRef::Known(ValueKind::Struct | ValueKind::Enum) => {
            info.kind = TypeRef::Known(ValueKind::Enum);
            info.type_path = Some(PathSource::Literal(enum_path.to_string()));
            true
        }
        TypeRef::Known(ValueKind::Array | ValueKind::Set | ValueKind::Optional) => {
            info.inner.as_mut().is_some_and(|inner| apply_enum_path(inner, enum_path))
        }
        TypeRef::Known(ValueKind::Map) => {
            let key = info.key.as_mut().is_some_and(|key| apply_enum_path(key, enum_path));
            let value = info.inner.as_mut().is_some_and(|value| apply_enum_path(value, enum_path));
            key || value
        }
        _ => false,
    }
}

pub(crate) fn parse_property(field: &Field, attribute: &Attribute) -> syn::Result<PropertySpec> {
    let ident = field
        .ident
        .clone()
        .ok_or_else(|| syn::Error::new(field.span(), "#[uproperty] requires a named field"))?;

    let PropertyOptions {
        name,
        flags,
        type_path,
        enum_path,
        mut default_number,
        default_string,
        rep_notify,
        getter,
        setter,
        lifetime_condition,
        attachment_component,
        attachment_socket,
        metadata: entries,
    } = PropertyOptions::from_attribute(attribute, &field.ty)?;
    let mut metadata = Metadata::default();
    for (key, value) in entries {
        metadata.push(&key, value);
    }

    metadata.apply_docs(&field.attrs);

    let mut info = type_info(&field.ty, type_path.as_deref())?;
    if let Some(path) = type_path.as_deref() {
        apply_struct_path(&mut info, path);
    }
    if let Some(enum_path) = &enum_path
        && !apply_enum_path(&mut info, enum_path)
    {
        return Err(syn::Error::new(
            field.span(),
            "enum_path requires a named enum type (or a container of it)",
        ));
    }

    if info.kind.is_known(ValueKind::Bool) && default_number != 0.0 {
        default_number = 1.0;
    }

    let scalar_kind = |kind: &TypeRef| match kind {
        TypeRef::Meta(_) => true,
        TypeRef::Known(kind) => {
            !matches!(kind, ValueKind::Struct | ValueKind::Array | ValueKind::Map | ValueKind::Set)
        }
    };
    let container_kind = |kind: &TypeRef| kind.is_container();
    let optional_kind = |kind: &TypeRef| kind.is_known(ValueKind::Optional);

    if info.kind.is_known(ValueKind::Optional) {
        let inner_kind = info.inner.as_ref().map(|inner| &inner.kind);
        if !inner_kind.is_some_and(|kind| {
            kind.is_meta()
                || kind.is_known(ValueKind::Int32)
                || kind.is_known(ValueKind::UInt32)
                || kind.is_known(ValueKind::Float)
                || kind.is_known(ValueKind::Double)
                || kind.is_known(ValueKind::Bool)
                || kind.is_known(ValueKind::UInt8)
                || kind.is_known(ValueKind::Int16)
                || kind.is_known(ValueKind::UInt16)
                || kind.is_known(ValueKind::Int64)
                || kind.is_known(ValueKind::UInt64)
                || kind.is_known(ValueKind::Int8)
                || kind.is_known(ValueKind::String)
                || kind.is_known(ValueKind::Name)
                || kind.is_known(ValueKind::Text)
                || kind.is_known(ValueKind::Utf8String)
                || kind.is_known(ValueKind::FieldPath)
                || kind.is_known(ValueKind::Object)
                || kind.is_known(ValueKind::WeakObject)
                || kind.is_known(ValueKind::LazyObject)
                || kind.is_known(ValueKind::Interface)
                || kind.is_known(ValueKind::Enum)
                || kind.is_known(ValueKind::Struct)
                || kind.is_known(ValueKind::Class)
                || kind.is_known(ValueKind::SoftObject)
                || kind.is_known(ValueKind::SoftClass)
        }) {
            return Err(syn::Error::new(
                field.span(),
                "Option<T> supports scalar, string, FName, FText, FUtf8String, FFieldPath, enum, struct, object, weak object, lazy object, interface, class and soft reference values only",
            ));
        }
    }

    let (inner_kind, inner_type_path) = match &info.inner {
        Some(inner) => {
            if !info.kind.is_known(ValueKind::Optional)
                && !scalar_kind(&inner.kind)
                && !container_kind(&inner.kind)
                && !inner.kind.is_known(ValueKind::Struct)
            {
                return Err(syn::Error::new(
                    field.span(),
                    "container elements must be scalars, strings, objects, structs or containers",
                ));
            }
            (Some(inner.kind.clone()), inner.type_path.clone())
        }
        None => (None, None),
    };
    let (key_kind, key_type_path) = match &info.key {
        Some(key) => {
            if !scalar_kind(&key.kind)
                || key.kind.is_known(ValueKind::Interface)
                || key.kind.is_known(ValueKind::SoftObject)
                || key.kind.is_known(ValueKind::SoftClass)
            {
                return Err(syn::Error::new(
                    field.span(),
                    "RsMap keys must be scalar, string, object or class values",
                ));
            }
            if optional_kind(&key.kind) {
                return Err(syn::Error::new(field.span(), "Option<T> map keys are not supported"));
            }
            (Some(key.kind.clone()), key.type_path.clone())
        }
        None => (None, None),
    };

    if matches!(info.kind.known(), Some(ValueKind::Array | ValueKind::Set)) && inner_kind.is_none()
    {
        return Err(syn::Error::new(field.span(), "container requires exactly one element type"));
    }
    if info.kind.is_known(ValueKind::Map) && (key_kind.is_none() || inner_kind.is_none()) {
        return Err(syn::Error::new(field.span(), "RsMap requires key and value types"));
    }
    if info.kind.is_known(ValueKind::Set)
        && inner_kind
            .as_ref()
            .is_some_and(|kind| container_kind(kind) || kind.is_known(ValueKind::Struct))
    {
        return Err(syn::Error::new(
            field.span(),
            "RsSet elements must be scalar, string or object values",
        ));
    }

    Ok(PropertySpec {
        ident: ident.clone(),
        ue_name: name.map(|text| text.value()).unwrap_or_else(|| pascal_case(&ident)),
        kind: info.kind.clone(),
        flags,
        type_path: info.type_path.clone(),
        default_number,
        default_string,
        rep_notify,
        getter,
        setter,
        lifetime_condition,
        attachment_component,
        attachment_socket,
        inner_kind: inner_kind.clone(),
        inner_type_path: inner_type_path.clone(),
        key_kind,
        key_type_path,
        value_kind: inner_kind,
        value_type_path: inner_type_path,
        rust_type: info.rust_type.clone(),
        rust_field_ty: field.ty.clone(),
        info,
        metadata,
    })
}

#[allow(dead_code)]
pub(crate) fn sync_from_host(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());

    if property.kind.is_meta() {
        let field_type = &property.rust_field_ty;
        return quote! {
            {
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                let _ = (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_read_property(&mut self.#ident, object_id, #name, false);
            }
        };
    }
    let Some(kind) = property.kind.known() else {
        unreachable!("metadata kinds returned above")
    };

    match kind {
        ValueKind::Int32 => {
            quote! { self.#ident = ::rureal::core::script::property::get_i32(object_id, #name); }
        }
        ValueKind::UInt32 => {
            quote! { self.#ident = ::rureal::core::script::property::get_u32(object_id, #name); }
        }
        ValueKind::Float => {
            quote! { self.#ident = ::rureal::core::script::property::get_f32(object_id, #name); }
        }
        ValueKind::Double => {
            quote! { self.#ident = ::rureal::core::script::property::get_f64(object_id, #name); }
        }
        ValueKind::Bool => {
            quote! { self.#ident = ::rureal::core::script::property::get_bool(object_id, #name); }
        }
        ValueKind::UInt8 => {
            quote! { self.#ident = ::rureal::core::script::property::get_u8(object_id, #name); }
        }
        ValueKind::Int16 => {
            quote! { self.#ident = ::rureal::core::script::property::get_i16(object_id, #name); }
        }
        ValueKind::UInt16 => {
            quote! { self.#ident = ::rureal::core::script::property::get_u16(object_id, #name); }
        }
        ValueKind::Int64 => {
            quote! { self.#ident = ::rureal::core::script::property::get_i64(object_id, #name); }
        }
        ValueKind::UInt64 => {
            quote! { self.#ident = ::rureal::core::script::property::get_u64(object_id, #name); }
        }
        ValueKind::Int8 => {
            quote! { self.#ident = ::rureal::core::script::property::get_i8(object_id, #name); }
        }
        ValueKind::String => {
            quote! { self.#ident = ::rureal::core::script::property::get_string(object_id, #name); }
        }
        ValueKind::Name => {
            quote! {
                self.#ident = ::rureal::FName::new(
                    ::rureal::core::script::property::get_name(object_id, #name),
                );
            }
        }
        ValueKind::Text => {
            quote! {
                self.#ident = ::rureal::FText::from_wire(
                    &::rureal::core::script::property::get_text(object_id, #name),
                );
            }
        }
        ValueKind::Utf8String => {
            quote! {
                self.#ident = ::rureal::FUtf8String::new(
                    ::rureal::core::script::property::get_string(object_id, #name),
                );
            }
        }
        ValueKind::FieldPath => {
            quote! {
                self.#ident = ::rureal::FFieldPath::new(
                    ::rureal::core::script::property::get_string(object_id, #name),
                );
            }
        }
        ValueKind::Object => {
            quote! {
                self.#ident = ::rureal::core::UObj::from_id(
                    ::rureal::core::script::property::get_object(object_id, #name),
                );
            }
        }
        ValueKind::Interface => {
            quote! {
                self.#ident = ::rureal::core::UInterface::from_id(
                    ::rureal::core::script::property::get_object(object_id, #name),
                );
            }
        }
        ValueKind::WeakObject => {
            quote! {
                self.#ident = ::rureal::WeakObjectPtr::from_id(
                    ::rureal::core::script::property::get_object(object_id, #name),
                );
            }
        }
        ValueKind::LazyObject => {
            quote! {
                self.#ident = ::rureal::LazyObjectPtr::from_id(
                    ::rureal::core::script::property::get_object(object_id, #name),
                );
            }
        }
        ValueKind::Class => {
            quote! {
                self.#ident = ::rureal::SubclassOf::from_id(
                    ::rureal::core::script::property::get_object(object_id, #name),
                );
            }
        }
        ValueKind::SoftObject => {
            quote! {
                self.#ident = ::rureal::SoftObjectPtr::new(
                    ::rureal::core::script::property::get_soft_path(object_id, #name),
                );
            }
        }
        ValueKind::SoftClass => {
            quote! {
                self.#ident = ::rureal::SoftClassPtr::new(
                    ::rureal::core::script::property::get_soft_path(object_id, #name),
                );
            }
        }
        ValueKind::Optional => container_sync_from(property, quote! { #name }, false),
        ValueKind::Enum => {
            let field_type = &property.rust_field_ty;
            quote! {
                if let ::core::option::Option::Some(value) =
                    ::rureal::core::script::dynamic::try_read_property::<#field_type>(
                        object_id,
                        #name,
                    )
                {
                    self.#ident = value;
                }
            }
        }
        ValueKind::Struct => match &property.rust_type {
            Some(rust_type) => quote! {
                <#rust_type as ::rureal::core::script::StructSync>::sync_from_host(
                    &mut self.#ident,
                    object_id,
                    #name,
                );
            },
            None => quote! {},
        },
        ValueKind::Array | ValueKind::Map | ValueKind::Set => {
            container_sync_from(property, quote! { #name }, false)
        }
        ValueKind::Delegate | ValueKind::DelegateSingle => unreachable!("not a Rust field type"),
    }
}

#[allow(dead_code)]
pub(crate) fn sync_to_host(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());

    if property.kind.is_meta() {
        let field_type = &property.rust_field_ty;
        return quote! {
            {
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                let _ = (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_write_property(&self.#ident, object_id, #name, false);
            }
        };
    }
    let Some(kind) = property.kind.known() else {
        unreachable!("metadata kinds returned above")
    };

    match kind {
        ValueKind::Int32 => quote! {
            let _ = ::rureal::core::script::property::set_i32(object_id, #name, self.#ident);
        },
        ValueKind::UInt32 => quote! {
            let _ = ::rureal::core::script::property::set_u32(object_id, #name, self.#ident);
        },
        ValueKind::Float => quote! {
            let _ = ::rureal::core::script::property::set_f32(object_id, #name, self.#ident);
        },
        ValueKind::Double => quote! {
            let _ = ::rureal::core::script::property::set_f64(object_id, #name, self.#ident);
        },
        ValueKind::Bool => quote! {
            let _ = ::rureal::core::script::property::set_bool(object_id, #name, self.#ident);
        },
        ValueKind::UInt8 => quote! {
            let _ = ::rureal::core::script::property::set_u8(object_id, #name, self.#ident);
        },
        ValueKind::Int16 => quote! {
            let _ = ::rureal::core::script::property::set_i16(object_id, #name, self.#ident);
        },
        ValueKind::UInt16 => quote! {
            let _ = ::rureal::core::script::property::set_u16(object_id, #name, self.#ident);
        },
        ValueKind::Int64 => quote! {
            let _ = ::rureal::core::script::property::set_i64(object_id, #name, self.#ident);
        },
        ValueKind::UInt64 => quote! {
            let _ = ::rureal::core::script::property::set_u64(object_id, #name, self.#ident);
        },
        ValueKind::Int8 => quote! {
            let _ = ::rureal::core::script::property::set_i8(object_id, #name, self.#ident);
        },
        ValueKind::String => quote! {
            let _ = ::rureal::core::script::property::set_string(object_id, #name, &self.#ident);
        },
        ValueKind::Name => quote! {
            let _ = ::rureal::core::script::property::set_name(
                object_id,
                #name,
                self.#ident.as_str(),
            );
        },
        ValueKind::Text => quote! {
            if let ::core::option::Option::Some(wire) = self.#ident.try_to_wire() {
                let _ = ::rureal::core::script::property::set_text(
                    object_id,
                    #name,
                    &wire,
                );
            }
        },
        ValueKind::Utf8String => quote! {
            let _ = ::rureal::core::script::property::set_string(
                object_id,
                #name,
                self.#ident.as_str(),
            );
        },
        ValueKind::FieldPath => quote! {
            let _ = ::rureal::core::script::property::set_string(
                object_id,
                #name,
                self.#ident.as_str(),
            );
        },
        ValueKind::Object => quote! {
            let _ = ::rureal::core::script::property::set_object(
                object_id,
                #name,
                self.#ident.id(),
            );
        },
        ValueKind::WeakObject => quote! {
            let _ = ::rureal::core::script::property::set_object(
                object_id,
                #name,
                self.#ident.id(),
            );
        },
        ValueKind::LazyObject => quote! {
            let _ = ::rureal::core::script::property::set_object(
                object_id,
                #name,
                self.#ident.id(),
            );
        },
        ValueKind::Interface => quote! {
            let _ = ::rureal::core::script::property::set_object(
                object_id,
                #name,
                self.#ident.id(),
            );
        },
        ValueKind::Class => quote! {
            let _ = ::rureal::core::script::property::set_object(
                object_id,
                #name,
                self.#ident.id(),
            );
        },
        ValueKind::SoftObject | ValueKind::SoftClass => quote! {
            let _ = ::rureal::core::script::property::set_soft_path(
                object_id,
                #name,
                self.#ident.as_str(),
            );
        },
        ValueKind::Optional => {
            let field_type = &property.rust_field_ty;
            quote! {
                ::rureal::core::script::dynamic::write_property::<#field_type>(
                    object_id,
                    #name,
                    &self.#ident,
                );
            }
        }
        ValueKind::Enum => {
            let field_type = &property.rust_field_ty;
            quote! {
                ::rureal::core::script::dynamic::write_property::<#field_type>(
                    object_id,
                    #name,
                    &self.#ident,
                );
            }
        }
        ValueKind::Struct => match &property.rust_type {
            Some(rust_type) => quote! {
                <#rust_type as ::rureal::core::script::StructSync>::sync_to_host(
                    &self.#ident,
                    object_id,
                    #name,
                );
            },
            None => quote! {},
        },
        ValueKind::Array | ValueKind::Map | ValueKind::Set => container_sync_to(property),
        ValueKind::Delegate | ValueKind::DelegateSingle => unreachable!("not a Rust field type"),
    }
}

/// Emit a checked write for every field kind; failures return `false`.
#[allow(dead_code)]
pub(crate) fn checked_sync_to_host(
    property: &PropertySpec,
    name: TokenStream2,
) -> Option<TokenStream2> {
    checked_property_write(property, name)
}

#[allow(dead_code)]
pub(crate) fn checked_sync_from_host(property: &PropertySpec) -> TokenStream2 {
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    checked_property_read(property, quote! { #name }).unwrap_or_else(|| sync_from_host(property))
}

pub(crate) fn checked_property_write(
    property: &PropertySpec,
    name: TokenStream2,
) -> Option<TokenStream2> {
    let ident = &property.ident;
    let field_type = &property.rust_field_ty;
    if property.kind.is_meta() {
        return Some(quote! {
            if !{
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_write_property(&self.#ident, object_id, #name, true)
            } {
                return false;
            }
        });
    }
    let Some(kind) = property.kind.known() else {
        unreachable!("metadata kinds returned above")
    };
    let written = match kind {
        ValueKind::Int32
        | ValueKind::UInt32
        | ValueKind::Float
        | ValueKind::Double
        | ValueKind::Bool
        | ValueKind::UInt8
        | ValueKind::Int16
        | ValueKind::UInt16
        | ValueKind::Int64
        | ValueKind::UInt64
        | ValueKind::Int8
        | ValueKind::String
        | ValueKind::Name
        | ValueKind::Utf8String
        | ValueKind::Object
        | ValueKind::Interface
        | ValueKind::WeakObject
        | ValueKind::LazyObject
        | ValueKind::Class
        | ValueKind::Enum
        | ValueKind::Array
        | ValueKind::Map
        | ValueKind::Set
        | ValueKind::Optional => quote! {
            ::rureal::core::script::dynamic::try_write_property::<#field_type>(
                object_id,
                #name,
                &self.#ident,
            )
        },
        ValueKind::FieldPath => quote! {
            ::rureal::core::script::property::set_string(
                object_id,
                #name,
                self.#ident.as_str(),
            )
        },
        ValueKind::SoftObject | ValueKind::SoftClass => quote! {
            ::rureal::core::script::property::set_soft_path(
                object_id,
                #name,
                self.#ident.as_str(),
            )
        },
        ValueKind::Text => quote! {
            let ::core::option::Option::Some(wire) = self.#ident.try_to_wire() else {
                return false;
            };
            let _ = wire;
            ::rureal::core::script::dynamic::try_write_property::<#field_type>(
                object_id,
                #name,
                &self.#ident,
            )
        },
        ValueKind::Struct => match &property.rust_type {
            Some(rust_type) => quote! {
                <#rust_type as ::rureal::core::script::StructSync>::try_sync_to_host(
                    &self.#ident,
                    object_id,
                    #name,
                )
            },
            None => quote! {
                ::rureal::core::script::dynamic::try_write_property::<#field_type>(
                    object_id,
                    #name,
                    &self.#ident,
                )
            },
        },
        ValueKind::Delegate | ValueKind::DelegateSingle => return None,
    };
    Some(quote! {
        if !{ #written } {
            return false;
        }
    })
}

pub(crate) fn checked_property_read(
    property: &PropertySpec,
    name: TokenStream2,
) -> Option<TokenStream2> {
    let ident = &property.ident;
    let field_type = &property.rust_field_ty;
    if property.kind.is_meta() {
        return Some(quote! {
            if !{
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_read_property(&mut self.#ident, object_id, #name, true)
            } {
                return false;
            }
        });
    }
    let Some(kind) = property.kind.known() else {
        unreachable!("metadata kinds returned above")
    };
    let read = match kind {
        ValueKind::Int32
        | ValueKind::UInt32
        | ValueKind::Float
        | ValueKind::Double
        | ValueKind::Bool
        | ValueKind::UInt8
        | ValueKind::Int16
        | ValueKind::UInt16
        | ValueKind::Int64
        | ValueKind::UInt64
        | ValueKind::Int8
        | ValueKind::String
        | ValueKind::Name
        | ValueKind::FieldPath
        | ValueKind::Object
        | ValueKind::Interface
        | ValueKind::WeakObject
        | ValueKind::LazyObject
        | ValueKind::Enum => quote! {
            let ::core::option::Option::Some(value) =
                ::rureal::core::script::dynamic::try_read_property::<#field_type>(
                    object_id,
                    #name,
                )
            else {
                return false;
            };
            self.#ident = value;
        },
        ValueKind::Text => quote! {
            let ::core::option::Option::Some(wire) =
                ::rureal::core::script::dynamic::try_read_property::<::std::string::String>(
                    object_id,
                    #name,
                )
            else {
                return false;
            };
            let ::core::option::Option::Some(value) = ::rureal::FText::try_from_wire(&wire) else {
                return false;
            };
            self.#ident = value;
        },
        ValueKind::Utf8String => quote! {
            let ::core::option::Option::Some(value) =
                ::rureal::core::script::dynamic::try_read_property::<::std::string::String>(
                    object_id,
                    #name,
                )
            else {
                return false;
            };
            self.#ident = ::rureal::FUtf8String::new(value);
        },
        ValueKind::Class => quote! {
            let ::core::option::Option::Some(object) =
                ::rureal::core::script::dynamic::try_read_property::<::rureal::core::UObj<()>>(
                    object_id,
                    #name,
                )
            else {
                return false;
            };
            self.#ident = ::rureal::SubclassOf::from_id(object.id());
        },
        ValueKind::SoftObject => quote! {
            let ::core::option::Option::Some(value) =
                ::rureal::core::script::dynamic::try_read_property::<::std::string::String>(
                    object_id,
                    #name,
                )
            else {
                return false;
            };
            self.#ident = ::rureal::SoftObjectPtr::new(value);
        },
        ValueKind::SoftClass => quote! {
            let ::core::option::Option::Some(value) =
                ::rureal::core::script::dynamic::try_read_property::<::std::string::String>(
                    object_id,
                    #name,
                )
            else {
                return false;
            };
            self.#ident = ::rureal::SoftClassPtr::new(value);
        },
        ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional => {
            container_sync_from(property, name, true)
        }
        ValueKind::Struct => match &property.rust_type {
            Some(rust_type) => quote! {
                if !<#rust_type as ::rureal::core::script::StructSync>::try_sync_from_host(
                    &mut self.#ident,
                    object_id,
                    #name,
                ) {
                    return false;
                }
            },
            None => quote! {
                let ::core::option::Option::Some(value) =
                    ::rureal::core::script::dynamic::try_read_property::<#field_type>(
                        object_id,
                        #name,
                    )
                else {
                    return false;
                };
                self.#ident = value;
            },
        },
        ValueKind::Delegate | ValueKind::DelegateSingle => return None,
    };
    Some(read)
}

pub(crate) fn container_sync_from(
    property: &PropertySpec,
    name: TokenStream2,
    checked: bool,
) -> TokenStream2 {
    let ident = &property.ident;
    let field_type = &property.rust_field_ty;
    let read = quote! {
        ::rureal::core::script::dynamic::try_read_property::<#field_type>(object_id, #name)
    };
    if checked {
        return quote! {
            let ::core::option::Option::Some(value) = #read else { return false; };
            self.#ident = value;
        };
    }
    quote! {
        if <#field_type as ::rureal::core::value::RurealValue>::CONTAINS_SCRIPT_ENUM {
            if let ::core::option::Option::Some(value) = #read {
                self.#ident = value;
            }
        } else {
            self.#ident = ::rureal::core::script::dynamic::read_property::<#field_type>(
                object_id,
                #name,
            );
        }
    }
}

#[allow(dead_code)]
pub(crate) fn container_sync_to(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    let field_type = &property.rust_field_ty;

    quote! {
        ::rureal::core::script::dynamic::write_property::<#field_type>(
            object_id,
            #name,
            &self.#ident,
        );
    }
}

fn property_uses_value_handle(property: &PropertySpec) -> bool {
    !property.kind.is_meta()
        && matches!(
            property.kind.known(),
            Some(
                ValueKind::Int8
                    | ValueKind::Int16
                    | ValueKind::Int32
                    | ValueKind::Int64
                    | ValueKind::UInt8
                    | ValueKind::UInt16
                    | ValueKind::UInt32
                    | ValueKind::UInt64
                    | ValueKind::Float
                    | ValueKind::Double
                    | ValueKind::Bool
                    | ValueKind::String
                    | ValueKind::Name
                    | ValueKind::Text
                    | ValueKind::Utf8String
                    | ValueKind::FieldPath
                    | ValueKind::Object
                    | ValueKind::Interface
                    | ValueKind::WeakObject
                    | ValueKind::LazyObject
                    | ValueKind::Class
                    | ValueKind::SoftObject
                    | ValueKind::SoftClass
            )
        )
}

fn handle_cache_ident(owner: &Ident, property: &PropertySpec) -> Ident {
    let field = property.ident.to_string();
    let field = field.trim_start_matches("r#").to_uppercase();
    let owner = owner.to_string().to_uppercase();
    format_ident!("__RUREAL_HANDLE_{}_{}", owner, field)
}

fn handle_type_and_constructor(property: &PropertySpec) -> (TokenStream2, TokenStream2) {
    let field_ty = &property.rust_field_ty;
    if property_uses_value_handle(property) {
        (
            quote! { ::rureal::core::script::handle::PropertyHandle<#field_ty> },
            quote! { ::rureal::core::script::handle::PropertyHandle::<#field_ty> },
        )
    } else {
        (
            quote! { ::rureal::core::script::handle::PropertyPathHandle<#field_ty> },
            quote! { ::rureal::core::script::handle::PropertyPathHandle::<#field_ty> },
        )
    }
}

fn resolve_handle(
    property: &PropertySpec,
    owner: &Ident,
    class_path: &syn::LitStr,
) -> TokenStream2 {
    let cache = handle_cache_ident(owner, property);
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    let (_, constructor) = handle_type_and_constructor(property);
    quote! {
        #cache.get_or_resolve(
            #class_path,
            #name,
            || #constructor::resolve(#class_path, #name),
        )
    }
}

pub(crate) fn class_handle_declaration(property: &PropertySpec, owner: &Ident) -> TokenStream2 {
    if property.kind.is_meta() {
        return quote! {};
    }
    let cache = handle_cache_ident(owner, property);
    let (handle_ty, _) = handle_type_and_constructor(property);
    quote! {
        static #cache: ::rureal::core::script::handle::HandleCache<#handle_ty> =
            ::rureal::core::script::handle::HandleCache::new();
    }
}

pub(crate) fn class_handle_sync_from_host(
    property: &PropertySpec,
    owner: &Ident,
    class_path: &syn::LitStr,
) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    if property.kind.is_meta() {
        let field_type = &property.rust_field_ty;
        return quote! {
            {
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                let _ = (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_read_property(&mut self.#ident, object_id, #name, false);
            }
        };
    }
    let resolved = resolve_handle(property, owner, class_path);
    quote! {
        {
            let handle = #resolved;
            if let ::core::result::Result::Ok(handle) = handle
                && let ::core::result::Result::Ok(value) = handle.get(object_id)
            {
                self.#ident = value;
            }
        }
    }
}

pub(crate) fn class_handle_checked_sync_from_host(
    property: &PropertySpec,
    owner: &Ident,
    class_path: &syn::LitStr,
) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    if property.kind.is_meta() {
        let field_type = &property.rust_field_ty;
        return quote! {
            if !{
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_read_property(&mut self.#ident, object_id, #name, true)
            } {
                return false;
            }
        };
    }
    let resolved = resolve_handle(property, owner, class_path);
    if property_uses_value_handle(property) {
        return quote! {
            {
                if ::rureal::core::script::handle::ReflectionEpoch::current().is_some() {
                    let handle = #resolved;
                    let ::core::result::Result::Ok(handle) = handle else { return false; };
                    let ::core::result::Result::Ok(value) = handle.get(object_id) else {
                        return false;
                    };
                    self.#ident = value;
                }
            }
        };
    }
    quote! {
        {
            let handle = #resolved;
            let ::core::result::Result::Ok(handle) = handle else { return false; };
            let ::core::result::Result::Ok(value) = handle.get(object_id) else { return false; };
            self.#ident = value;
        }
    }
}

pub(crate) fn class_handle_sync_to_host(
    property: &PropertySpec,
    owner: &Ident,
    class_path: &syn::LitStr,
) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    if property.kind.is_meta() {
        let field_type = &property.rust_field_ty;
        return quote! {
            {
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                let _ = (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_write_property(&self.#ident, object_id, #name, false);
            }
        };
    }
    let resolved = resolve_handle(property, owner, class_path);
    quote! {
        {
            let handle = #resolved;
            if let ::core::result::Result::Ok(handle) = handle {
                let _ = handle.set(object_id, &self.#ident);
            }
        }
    }
}

pub(crate) fn class_handle_checked_sync_to_host(
    property: &PropertySpec,
    owner: &Ident,
    class_path: &syn::LitStr,
) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    if property.kind.is_meta() {
        let field_type = &property.rust_field_ty;
        return quote! {
            if !{
                use ::rureal::core::script::types::{
                    ScriptStructSyncProperty as _, ScriptValueProperty as _,
                };
                (&::rureal::core::script::types::ScriptPropertyMarker::<#field_type>::new())
                    .__rureal_write_property(&self.#ident, object_id, #name, true)
            } {
                return false;
            }
        };
    }
    let resolved = resolve_handle(property, owner, class_path);
    if property_uses_value_handle(property) {
        return quote! {
            {
                if ::rureal::core::script::handle::ReflectionEpoch::current().is_some() {
                    let handle = #resolved;
                    let ::core::result::Result::Ok(handle) = handle else { return false; };
                    if handle.set(object_id, &self.#ident).is_err() {
                        return false;
                    }
                }
            }
        };
    }
    quote! {
        {
            let handle = #resolved;
            let ::core::result::Result::Ok(handle) = handle else { return false; };
            if handle.set(object_id, &self.#ident).is_err() {
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains_path_constructor(source: &str) -> bool {
        let mut rest = source;
        while let Some(index) = rest.find("Path") {
            let before = rest[..index].chars().next_back();
            let after = rest[index + "Path".len()..].trim_start();
            let constructed = after.starts_with(":: new") || after.starts_with("::new");
            if constructed
                && !before.is_some_and(|character| character.is_alphanumeric() || character == '_')
            {
                return true;
            }
            rest = &rest[index + "Path".len()..];
        }
        false
    }

    fn parse_field(tokens: proc_macro2::TokenStream) -> (syn::Field, syn::Attribute) {
        let item: syn::ItemStruct = syn::parse2(tokens).expect("struct");
        let field = item.fields.into_iter().next().expect("field");
        let attribute = field
            .attrs
            .iter()
            .find(|attribute| attribute.path().is_ident("uproperty"))
            .cloned()
            .expect("uproperty attribute");
        (field, attribute)
    }

    #[test]
    fn checked_writes_cover_compound_and_scalar_properties() {
        for ty in [
            quote! { RsArray<i32> },
            quote! { RsMap<String, i32> },
            quote! { RsSet<i32> },
            quote! { Option<i32> },
        ] {
            let (field, attr) = parse_field(quote! {
                struct Dummy { #[uproperty(name = "CustomName")] value: #ty }
            });
            let property = parse_property(&field, &attr).unwrap();
            let name = &property.ue_name;
            let checked = checked_sync_to_host(&property, quote! { #name }).unwrap().to_string();
            assert!(checked.contains("dynamic :: try_write_property"), "{ty}");
            assert!(checked.contains("CustomName"), "{ty}");
            assert!(checked.contains("return false"), "{ty}");
            assert!(!checked.contains(":: write_property"), "{ty}");
            assert!(!contains_path_constructor(&checked), "{ty}: {checked}");
        }

        let (field, attr) = parse_field(quote! { struct Dummy { #[uproperty] value: i32 } });
        let property = parse_property(&field, &attr).unwrap();
        let checked = checked_sync_to_host(&property, quote! { "Value" }).unwrap().to_string();
        assert!(checked.contains("dynamic :: try_write_property"), "{checked}");
        assert!(checked.contains("return false"), "{checked}");
        assert!(!checked.contains(":: write_property"), "{checked}");
        let written = sync_to_host(&property).to_string();
        assert!(written.contains("set_i32"));
        assert!(!contains_path_constructor(&written), "{written}");
    }

    #[test]
    fn checked_reads_and_writes_cover_all_field_kinds() {
        for (field_tokens, checked_fragment) in [
            (quote! { #[uproperty] value: i32 }, "try_read_property"),
            (quote! { #[uproperty] value: String }, "try_read_property"),
            (quote! { #[uproperty] value: FName }, "try_read_property"),
            (quote! { #[uproperty] value: FText }, "FText :: try_from_wire"),
            (quote! { #[uproperty] value: FUtf8String }, "FUtf8String :: new"),
            (quote! { #[uproperty] value: FFieldPath }, "try_read_property"),
            (quote! { #[uproperty] value: UObj }, "try_read_property"),
            (quote! { #[uproperty] value: WeakObjectPtr }, "try_read_property"),
            (quote! { #[uproperty] value: LazyObjectPtr }, "try_read_property"),
            (quote! { #[uproperty] value: UInterface }, "try_read_property"),
            (quote! { #[uproperty] value: SubclassOf }, "SubclassOf :: from_id"),
            (quote! { #[uproperty] value: SoftObjectPtr }, "SoftObjectPtr :: new"),
            (quote! { #[uproperty] value: SoftClassPtr }, "SoftClassPtr :: new"),
            (
                quote! { #[uproperty(enum_path = "/Script/Test.EMode")] value: EMode },
                "try_read_property",
            ),
            (quote! { #[uproperty] value: RsArray<i32> }, "try_read_property"),
            (quote! { #[uproperty] value: Option<i32> }, "try_read_property"),
            (
                quote! { #[uproperty(struct_path = "/Script/Test.FNested")] value: FNested },
                "StructSync > :: try_sync_from_host",
            ),
            (quote! { #[uproperty] value: FKey }, "__rureal_read_property"),
        ] {
            let (field, attr) = parse_field(quote! { struct Dummy { #field_tokens } });
            let property = parse_property(&field, &attr).expect("property");
            let read = checked_property_read(&property, quote! { "Value" }).expect("checked read");
            let read = read.to_string();
            assert!(read.contains(checked_fragment), "{field_tokens}: {read}");
            assert!(read.contains("return false"), "{field_tokens}: {read}");
            assert!(!read.contains("structure :: get_"), "{field_tokens}: {read}");
            assert!(!read.contains("dynamic :: read_property"), "{field_tokens}: {read}");
            assert!(!contains_path_constructor(&read), "{field_tokens}: {read}");

            let write = checked_property_write(&property, quote! { "Value" })
                .expect("checked write")
                .to_string();
            assert!(write.contains("return false"), "{field_tokens}: {write}");
            assert!(!write.contains(":: write_property"), "{field_tokens}: {write}");
            assert!(!contains_path_constructor(&write), "{field_tokens}: {write}");
        }

        let (field, attr) = parse_field(quote! {
            struct Dummy { #[uproperty] value: FFieldPath }
        });
        let property = parse_property(&field, &attr).expect("property");
        let write = checked_property_write(&property, quote! { "Value" })
            .expect("checked field path write")
            .to_string();
        assert!(write.contains("property :: set_string"), "{write}");

        let (field, attr) = parse_field(quote! {
            struct Dummy { #[uproperty] value: SoftObjectPtr }
        });
        let property = parse_property(&field, &attr).expect("property");
        let write = checked_property_write(&property, quote! { "Value" })
            .expect("checked soft object write")
            .to_string();
        assert!(write.contains("property :: set_soft_path"), "{write}");
    }

    #[test]
    fn text_properties_use_the_wire_codec() {
        let (field, attr) = parse_field(quote! {
            struct Dummy { #[uproperty(name = "Title")] title: FText }
        });
        let property = parse_property(&field, &attr).expect("property");
        assert!(property.kind.is_known(ValueKind::Text));
        let read = sync_from_host(&property).to_string();
        assert!(read.contains("FText :: from_wire"), "{read}");
        let write = sync_to_host(&property).to_string();
        assert!(write.contains("try_to_wire"), "{write}");
        let checked = checked_sync_to_host(&property, quote! { "Title" }).unwrap().to_string();
        assert!(checked.contains("try_to_wire") && checked.contains("return false"), "{checked}");
        assert!(
            !contains_path_constructor(&read)
                && !contains_path_constructor(&write)
                && !contains_path_constructor(&checked)
        );
    }

    #[test]
    fn dynamic_property_generation_never_constructs_member_paths() {
        for field in [
            quote! { #[uproperty] value: EMode },
            quote! { #[uproperty] value: Option<i32> },
            quote! { #[uproperty] value: RsArray<i32> },
            quote! { #[uproperty] value: RsMap<String, i32> },
            quote! { #[uproperty(struct_path = "/Script/Project.FPoint")] value: FPoint },
        ] {
            let (field, attribute) = parse_field(quote! { struct Dummy { #field } });
            let property = parse_property(&field, &attribute).expect("property");
            let read = sync_from_host(&property).to_string();
            let written = sync_to_host(&property).to_string();
            let checked_read = checked_sync_from_host(&property).to_string();
            let checked_write =
                checked_sync_to_host(&property, quote! { "Value" }).unwrap().to_string();
            for generated in [read, written, checked_read, checked_write] {
                assert!(!contains_path_constructor(&generated), "{generated}");
            }
            let checked_read = checked_sync_from_host(&property).to_string();
            let checked_write =
                checked_sync_to_host(&property, quote! { "Value" }).unwrap().to_string();
            assert!(checked_read.contains("return false"), "{checked_read}");
            assert!(checked_write.contains("return false"), "{checked_write}");
        }
    }

    #[test]
    fn property_options_keep_independent_defaults_and_metadata_order() {
        let (field, attribute) = parse_field(quote::quote! {
            struct Dummy {
                /// Doc fallback.
                #[uproperty(default = "old", default = -2, default = "new",
                    rep_notify = "OnRep", meta(Category = "Old", ToolTip = "Explicit"),
                    ue::category = "New", metadata { Extra = true })]
                value: i32,
            }
        });
        let spec = parse_property(&field, &attribute).expect("property");
        assert_eq!(spec.flags, 1 | 2 | 32);
        assert_eq!(spec.default_number, -2.0);
        assert_eq!(spec.default_string.as_deref(), Some("new"));
        let metadata: Vec<_> = spec
            .metadata
            .entries()
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(metadata, [("Category", "New"), ("ToolTip", "Explicit"), ("Extra", "true")]);
    }

    #[test]
    fn named_struct_types_use_generated_type_metadata() {
        for ty in [quote!(GameplayTagContainer), quote!(FKey)] {
            let (field, attribute) = parse_field(quote::quote! {
                struct Dummy {
                    #[uproperty]
                    value: #ty,
                }
            });
            let spec = parse_property(&field, &attribute).expect("property");
            assert!(spec.kind.is_meta());
            assert!(matches!(spec.type_path, Some(PathSource::Meta(_))));
        }
    }

    #[test]
    fn explicit_struct_path_overrides_generated_metadata() {
        let (field, attribute) = parse_field(quote::quote! {
            struct Dummy {
                #[uproperty(struct_path = "/Script/Project.MyPoint")]
                point: MyPoint,
            }
        });
        let spec = parse_property(&field, &attribute).expect("property");
        assert!(spec.kind.is_known(ValueKind::Struct));
        assert_eq!(
            spec.type_path.as_ref().and_then(PathSource::literal),
            Some("/Script/Project.MyPoint")
        );
    }

    #[test]
    fn explicit_enum_path_marks_named_type_as_enum() {
        let (field, attribute) = parse_field(quote::quote! {
            struct Dummy {
                #[uproperty(enum_path = "/Script/Project.EMode")]
                mode: SomeMode,
            }
        });
        let spec = parse_property(&field, &attribute).expect("property");
        assert!(spec.kind.is_known(ValueKind::Enum));
        assert_eq!(
            spec.type_path.as_ref().and_then(PathSource::literal),
            Some("/Script/Project.EMode")
        );
    }
}
