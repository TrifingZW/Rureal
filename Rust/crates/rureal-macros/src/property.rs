//! 属性解析、同步与默认值处理。

use crate::metadata::Metadata;
use crate::prelude::*;
use crate::types::{TypeInfo, ValueKind, type_info};
use crate::util::pascal_case;
use rureal_sys::SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY;
use rureal_sys::syntax::PropertyOptions;

pub(crate) struct PropertySpec {
    pub(crate) ident: Ident,
    pub(crate) ue_name: String,
    pub(crate) kind: ValueKind,
    pub(crate) flags: u32,
    pub(crate) type_path: Option<String>,
    pub(crate) default_number: f64,
    pub(crate) default_string: Option<String>,
    pub(crate) rep_notify: Option<String>,
    pub(crate) getter: Option<String>,
    pub(crate) setter: Option<String>,
    pub(crate) lifetime_condition: Option<String>,
    pub(crate) attachment_component: Option<String>,
    pub(crate) attachment_socket: Option<String>,
    pub(crate) inner_kind: Option<ValueKind>,
    pub(crate) inner_type_path: Option<String>,
    pub(crate) key_kind: Option<ValueKind>,
    pub(crate) key_type_path: Option<String>,
    pub(crate) value_kind: Option<ValueKind>,
    pub(crate) value_type_path: Option<String>,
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

fn unresolved_struct_path(info: &TypeInfo) -> Option<&str> {
    match info.kind {
        ValueKind::Struct => {
            info.type_path.as_deref().filter(|path| path.starts_with("/Script/Engine."))
        }
        ValueKind::Array | ValueKind::Set | ValueKind::Optional => {
            info.inner.as_deref().and_then(unresolved_struct_path)
        }
        ValueKind::Map => info
            .key
            .as_deref()
            .and_then(unresolved_struct_path)
            .or_else(|| info.inner.as_deref().and_then(unresolved_struct_path)),
        _ => None,
    }
}

fn apply_struct_path(info: &mut TypeInfo, struct_path: &str) -> bool {
    match info.kind {
        ValueKind::Struct => {
            info.type_path = Some(struct_path.to_string());
            true
        }
        ValueKind::Array | ValueKind::Set | ValueKind::Optional => {
            info.inner.as_mut().is_some_and(|inner| apply_struct_path(inner, struct_path))
        }
        ValueKind::Map => {
            let key = info.key.as_mut().is_some_and(|key| apply_struct_path(key, struct_path));
            let value =
                info.inner.as_mut().is_some_and(|value| apply_struct_path(value, struct_path));
            key || value
        }
        _ => false,
    }
}

pub(crate) fn apply_enum_path(info: &mut TypeInfo, enum_path: &str) -> bool {
    match info.kind {
        ValueKind::Struct => {
            info.kind = ValueKind::Enum;
            info.type_path = Some(enum_path.to_string());
            true
        }
        ValueKind::Array | ValueKind::Set | ValueKind::Map | ValueKind::Optional => {
            info.inner.as_mut().is_some_and(|inner| apply_enum_path(inner, enum_path))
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
    if let Some(unresolved) = unresolved_struct_path(&info) {
        return Err(syn::Error::new(
            field.span(),
            format!(
                "struct '{unresolved}' requires an explicit #[uproperty(struct_path = \"...\")] path"
            ),
        ));
    }

    if info.kind == ValueKind::Bool && default_number != 0.0 {
        default_number = 1.0;
    }

    let scalar_kind = |kind: ValueKind| {
        !matches!(kind, ValueKind::Struct | ValueKind::Array | ValueKind::Map | ValueKind::Set)
    };
    let container_kind =
        |kind: ValueKind| matches!(kind, ValueKind::Array | ValueKind::Map | ValueKind::Set);
    let optional_kind = |kind: ValueKind| kind == ValueKind::Optional;

    if info.kind == ValueKind::Optional {
        let inner_kind = info.inner.as_ref().map(|inner| inner.kind);
        if !matches!(
            inner_kind,
            Some(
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
                    | ValueKind::Text
                    | ValueKind::Utf8String
                    | ValueKind::FieldPath
                    | ValueKind::Object
                    | ValueKind::WeakObject
                    | ValueKind::LazyObject
                    | ValueKind::Interface
                    | ValueKind::Enum
                    | ValueKind::Struct
                    | ValueKind::Class
                    | ValueKind::SoftObject
                    | ValueKind::SoftClass
            )
        ) {
            return Err(syn::Error::new(
                field.span(),
                "Option<T> supports scalar, string, FName, FText, FUtf8String, FFieldPath, enum, struct, object, weak object, lazy object, interface, class and soft reference values only",
            ));
        }
    }

    let (inner_kind, inner_type_path) = match &info.inner {
        Some(inner) => {
            if info.kind != ValueKind::Optional
                && !scalar_kind(inner.kind)
                && !container_kind(inner.kind)
                && inner.kind != ValueKind::Struct
            {
                return Err(syn::Error::new(
                    field.span(),
                    "container elements must be scalars, strings, objects, structs or containers",
                ));
            }
            (Some(inner.kind), inner.type_path.clone())
        }
        None => (None, None),
    };
    let (key_kind, key_type_path) = match &info.key {
        Some(key) => {
            if !scalar_kind(key.kind)
                || key.kind == ValueKind::Interface
                || key.kind == ValueKind::SoftObject
                || key.kind == ValueKind::SoftClass
            {
                return Err(syn::Error::new(
                    field.span(),
                    "RsMap keys must be scalar, string, object or class values",
                ));
            }
            if optional_kind(key.kind) {
                return Err(syn::Error::new(field.span(), "Option<T> map keys are not supported"));
            }
            (Some(key.kind), key.type_path.clone())
        }
        None => (None, None),
    };

    if matches!(info.kind, ValueKind::Array | ValueKind::Set) && inner_kind.is_none() {
        return Err(syn::Error::new(field.span(), "container requires exactly one element type"));
    }
    if info.kind == ValueKind::Map && (key_kind.is_none() || inner_kind.is_none()) {
        return Err(syn::Error::new(field.span(), "RsMap requires key and value types"));
    }
    if info.kind == ValueKind::Set
        && inner_kind.is_some_and(|kind| container_kind(kind) || kind == ValueKind::Struct)
    {
        return Err(syn::Error::new(
            field.span(),
            "RsSet elements must be scalar, string or object values",
        ));
    }

    Ok(PropertySpec {
        ident: ident.clone(),
        ue_name: name.map(|text| text.value()).unwrap_or_else(|| pascal_case(&ident)),
        kind: info.kind,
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
        inner_kind,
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

pub(crate) fn sync_from_host(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());

    match property.kind {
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
                    <#field_type as ::rureal::core::value::RurealValue>::try_read_property(
                        object_id,
                        &::rureal::core::value::Path::new(#name),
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

pub(crate) fn sync_to_host(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());

    match property.kind {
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
                <#field_type as ::rureal::core::value::RurealValue>::write_property(
                    &self.#ident,
                    object_id,
                    &::rureal::core::value::Path::new(#name),
                );
            }
        }
        ValueKind::Enum => {
            let field_type = &property.rust_field_ty;
            quote! {
                <#field_type as ::rureal::core::value::RurealValue>::write_property(
                    &self.#ident,
                    object_id,
                    &::rureal::core::value::Path::new(#name),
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

/// Emit a checked write for compound properties, retaining the old write for other kinds.
pub(crate) fn checked_sync_to_host(
    property: &PropertySpec,
    name: TokenStream2,
) -> Option<TokenStream2> {
    let ident = &property.ident;
    let written = match property.kind {
        ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional => {
            let field_type = &property.rust_field_ty;
            quote! {
                <#field_type as ::rureal::core::value::RurealValue>::try_write_property(
                    &self.#ident,
                    object_id,
                    &::rureal::core::value::Path::new(#name),
                )
            }
        }
        ValueKind::Struct => {
            let rust_type = property.rust_type.as_ref()?;
            quote! {
                <#rust_type as ::rureal::core::script::StructSync>::try_sync_to_host(
                    &self.#ident,
                    object_id,
                    #name,
                )
            }
        }
        ValueKind::Text => quote! {
            let ::core::option::Option::Some(wire) = self.#ident.try_to_wire() else { return false; };
            let _ = ::rureal::core::script::property::set_text(object_id, #name, &wire);
        },
        _ => return None,
    };
    Some(quote! {
        if !#written {
            return false;
        }
    })
}

pub(crate) fn checked_sync_from_host(property: &PropertySpec) -> TokenStream2 {
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    checked_property_read(property, quote! { #name }).unwrap_or_else(|| sync_from_host(property))
}

pub(crate) fn checked_property_read(
    property: &PropertySpec,
    name: TokenStream2,
) -> Option<TokenStream2> {
    match property.kind {
        ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional => {
            Some(container_sync_from(property, name, true))
        }
        ValueKind::Struct => {
            let rust_type = property.rust_type.as_ref()?;
            let ident = &property.ident;
            Some(quote! {
                if !<#rust_type as ::rureal::core::script::StructSync>::try_sync_from_host(
                    &mut self.#ident,
                    object_id,
                    #name,
                ) {
                    return false;
                }
            })
        }
        _ => None,
    }
}

pub(crate) fn container_sync_from(
    property: &PropertySpec,
    name: TokenStream2,
    checked: bool,
) -> TokenStream2 {
    let ident = &property.ident;
    let field_type = &property.rust_field_ty;
    let read = quote! {
        <#field_type as ::rureal::core::value::RurealValue>::try_read_property(
            object_id,
            &::rureal::core::value::Path::new(#name),
        )
    };
    let checked_read = if checked {
        quote! {
            let ::core::option::Option::Some(value) = #read else { return false; };
            self.#ident = value;
        }
    } else {
        quote! {
            if let ::core::option::Option::Some(value) = #read {
                self.#ident = value;
            }
        }
    };
    quote! {
        if <#field_type as ::rureal::core::value::RurealValue>::CONTAINS_SCRIPT_ENUM {
            #checked_read
        } else {
            self.#ident = <#field_type as ::rureal::core::value::RurealValue>::read_property(
                object_id,
                &::rureal::core::value::Path::new(#name),
            );
        }
    }
}

pub(crate) fn container_sync_to(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    let field_type = &property.rust_field_ty;

    quote! {
        <#field_type as ::rureal::core::value::RurealValue>::write_property(
            &self.#ident,
            object_id,
            &::rureal::core::value::Path::new(#name),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn compound_properties_check_atomic_writes_without_scalar_fallback() {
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
            assert!(checked.contains("RurealValue > :: try_write_property"), "{ty}");
            assert!(checked.contains("Path :: new (\"CustomName\")"), "{ty}");
            assert!(checked.contains("return false"), "{ty}");
            assert!(!checked.contains(":: write_property"), "{ty}");
        }

        let (field, attr) = parse_field(quote! { struct Dummy { #[uproperty] value: i32 } });
        let property = parse_property(&field, &attr).unwrap();
        assert!(checked_sync_to_host(&property, quote! { "Value" }).is_none());
        assert!(sync_to_host(&property).to_string().contains("set_i32"));
    }

    #[test]
    fn text_properties_use_the_wire_codec() {
        let (field, attr) = parse_field(quote! {
            struct Dummy { #[uproperty(name = "Title")] title: FText }
        });
        let property = parse_property(&field, &attr).expect("property");
        assert_eq!(property.kind, ValueKind::Text);
        let read = sync_from_host(&property).to_string();
        assert!(read.contains("FText :: from_wire"), "{read}");
        let write = sync_to_host(&property).to_string();
        assert!(write.contains("try_to_wire"), "{write}");
        let checked = checked_sync_to_host(&property, quote! { "Title" }).unwrap().to_string();
        assert!(checked.contains("try_to_wire") && checked.contains("return false"), "{checked}");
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
    fn infers_known_gameplay_tag_paths() {
        let (field, attribute) = parse_field(quote::quote! {
            struct Dummy {
                #[uproperty]
                tags: GameplayTagContainer,
            }
        });
        let spec = parse_property(&field, &attribute).expect("property");
        assert_eq!(spec.kind, ValueKind::Struct);
        assert_eq!(spec.type_path.as_deref(), Some("/Script/GameplayTags.GameplayTagContainer"));
    }

    #[test]
    fn infers_input_key_path() {
        let (field, attribute) = parse_field(quote::quote! {
            struct Dummy {
                #[uproperty]
                key: FKey,
            }
        });
        let spec = parse_property(&field, &attribute).expect("property");
        assert_eq!(spec.type_path.as_deref(), Some("/Script/InputCore.Key"));
    }

    #[test]
    fn user_struct_still_requires_explicit_path() {
        let (field, attribute) = parse_field(quote::quote! {
            struct Dummy {
                #[uproperty]
                point: MyPoint,
            }
        });
        assert!(parse_property(&field, &attribute).is_err());
    }
}
