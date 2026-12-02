//! 属性解析、同步与默认值处理。

use crate::metadata::{Metadata, parse_meta_entry, push_sugar};
use crate::prelude::*;
use crate::types::{TypeInfo, ValueKind, type_info};
use crate::util::{expr_to_f64, pascal_case};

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

pub(crate) fn is_uproperty(attribute: &Attribute) -> bool {
    attribute.path().segments.last().is_some_and(|segment| segment.ident == "uproperty")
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

    let mut flags = 0u32;
    let mut type_path: Option<String> = None;
    let mut enum_path: Option<String> = None;
    let mut default_number: Option<f64> = None;
    let mut default_string: Option<String> = None;
    let mut rep_notify: Option<String> = None;
    let mut getter: Option<String> = None;
    let mut setter: Option<String> = None;
    let mut lifetime_condition: Option<String> = None;
    let mut attachment_component: Option<String> = None;
    let mut attachment_socket: Option<String> = None;
    let mut override_name: Option<String> = None;
    let mut metadata = Metadata::default();

    if !attribute.meta.require_path_only().is_ok() {
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let metas = attribute.parse_args_with(parser)?;

        for meta in metas {
            match meta {
                Meta::Path(path) => {
                    let name = path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string())
                        .unwrap_or_default();
                    match name.as_str() {
                        "edit" => flags |= 1,
                        "blueprint_visible" | "blueprint_read_write" => flags |= 2,
                        "blueprint_read_only" => flags |= 2 | 4,
                        "default_component" => flags |= 2 | 8,
                        "root_component" => flags |= 2 | 8 | 64,
                        "replicated" => flags |= 32,
                        "edit_defaults_only" => flags |= 128,
                        "edit_instance_only" => flags |= 256,
                        "advanced_display" => flags |= 512,
                        "expose_on_spawn" => flags |= 1024,
                        "save_game" => flags |= 2048,
                        "transient" => flags |= 4096,
                        "duplicate_transient" => flags |= 8192,
                        "no_clear" => flags |= 16384,
                        "field_notify" => flags |= 32768,
                        "internal" | "blueprint_internal_use_only" => flags |= 65536,
                        "config" => flags |= 1 << 17,
                        "instanced" => flags |= 1 << 18,
                        "export" => flags |= 1 << 19,
                        "edit_fixed_size" => flags |= 1 << 20,
                        "edit_const" => flags |= 1 << 21,
                        "asset_registry" => flags |= 1 << 22,
                        "simple_display" => flags |= 1 << 23,
                        "protected" => flags |= 1 << 24,
                        "global_config" => flags |= 1 << 25,
                        "non_pie_duplicate_transient" => flags |= 1 << 26,
                        "editor_only" => flags |= 1 << 27,
                        "rep_skip" => flags |= 1 << 28,
                        "text_export_transient" => flags |= 1 << 29,
                        "persistent_instance" => flags |= 1 << 30,
                        "non_transactional" => flags |= 1 << 31,
                        "visible_anywhere" => flags |= 1 | (1 << 21),
                        "visible_defaults_only" => flags |= 1 | (1 << 21) | 128,
                        "visible_instance_only" => flags |= 1 | (1 << 21) | 256,
                        "blueprint_assignable" => flags |= 2 | 4 | 16,
                        other => {
                            return Err(syn::Error::new(
                                path.span(),
                                format!("unsupported #[uproperty] option '{other}'"),
                            ));
                        }
                    }
                }
                Meta::NameValue(value) => {
                    let name = value
                        .path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string())
                        .unwrap_or_default();

                    if push_sugar(&mut metadata, &name, &value.value)? {
                        continue;
                    }

                    match name.as_str() {
                        "default" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                default_string = Some(text.value());
                            } else {
                                default_number = Some(expr_to_f64(&value.value)?);
                            }
                        }
                        "class" | "object" | "struct_path" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                type_path = Some(text.value());
                            } else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "property type path must be a string literal",
                                ));
                            }
                        }
                        "enum" | "enum_path" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                enum_path = Some(text.value());
                            } else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "enum path must be a string literal",
                                ));
                            }
                        }
                        "rep_notify" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                rep_notify = Some(text.value());
                            } else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "rep_notify must be a string literal",
                                ));
                            }
                        }
                        "lifetime" | "lifetime_condition" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                lifetime_condition = Some(text.value());
                            } else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "lifetime condition must be a string literal",
                                ));
                            }
                        }
                        "getter" | "setter" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                if name == "getter" {
                                    getter = Some(text.value());
                                } else {
                                    setter = Some(text.value());
                                }
                            } else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "getter/setter must be a string literal",
                                ));
                            }
                        }
                        "name" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                override_name = Some(text.value());
                            } else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "property name override must be a string literal",
                                ));
                            }
                        }
                        "attachment_component" | "attachment_socket" => {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            {
                                if name == "attachment_component" {
                                    attachment_component = Some(text.value());
                                } else {
                                    attachment_socket = Some(text.value());
                                }
                            } else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "attachment options must be string literals",
                                ));
                            }
                        }
                        other => {
                            return Err(syn::Error::new(
                                value.path.span(),
                                format!("unsupported #[uproperty] option '{other}'"),
                            ));
                        }
                    }
                }
                Meta::List(list) => {
                    let name = list
                        .path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string())
                        .unwrap_or_default();
                    if name != "meta" && name != "metadata" {
                        return Err(syn::Error::new(
                            list.span(),
                            "nested #[uproperty] options are not supported",
                        ));
                    }
                    for (key, value) in parse_meta_entry(&list)? {
                        metadata.push(&key, value);
                    }
                }
            }
        }
    }

    if flags == 0 {
        flags = 1 | 2;
    }
    if rep_notify.is_some() {
        flags |= 32;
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

    let mut default_number = default_number.unwrap_or(0.0);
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
        ue_name: override_name.unwrap_or_else(|| pascal_case(&ident)),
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
                self.#ident = ::rureal::FText::new(
                    ::rureal::core::script::property::get_text(object_id, #name),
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
        ValueKind::Optional => {
            let field_type = &property.rust_field_ty;
            quote! {
                self.#ident = <#field_type as ::rureal::core::value::RurealValue>::read_property(
                    object_id,
                    &::rureal::core::value::Path::new(#name),
                );
            }
        }
        ValueKind::Enum => {
            let field_type = &property.rust_field_ty;
            quote! {
                self.#ident = <#field_type as ::rureal::core::value::RurealValue>::read_property(
                    object_id,
                    &::rureal::core::value::Path::new(#name),
                );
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
        ValueKind::Array | ValueKind::Map | ValueKind::Set => container_sync_from(property),
    }
}

pub(crate) fn sync_to_host(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());

    match property.kind {
        ValueKind::Int32 => quote! {
            let _ = ::rureal::core::script::property::set_i32(object_id, #name, self.#ident);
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
            let _ = ::rureal::core::script::property::set_text(
                object_id,
                #name,
                self.#ident.as_str(),
            );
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
    }
}

pub(crate) fn container_sync_from(property: &PropertySpec) -> TokenStream2 {
    let ident = &property.ident;
    let name = syn::LitStr::new(&property.ue_name, Span::call_site());
    let field_type = &property.rust_field_ty;

    quote! {
        self.#ident = <#field_type as ::rureal::core::value::RurealValue>::read_property(
            object_id,
            &::rureal::core::value::Path::new(#name),
        );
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
