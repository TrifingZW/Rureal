//! `#[uclass]` 的展开实现。

use crate::args::UClassArgs;
use crate::emit::emit_type_tree;
use crate::metadata::emit_metadata;
use crate::prelude::*;
use crate::property::{is_uproperty, parse_property, sync_from_host, sync_to_host};
use crate::types::kind_const;
use crate::util::{c_lit, pascal_case};

const COMPONENT_OVERRIDE_FLAG: u32 = 1;

struct ComponentEntry {
    name: String,
    class_path: String,
    attachment_component: Option<String>,
    attachment_socket: Option<String>,
    flags: u32,
}

/// 脚本类必须使用 `A`（Actor）或 `U`（对象）前缀。
fn validate_script_class_name(name: &str, span: Span) -> syn::Result<()> {
    if name.len() > 1 && (name.starts_with('A') || name.starts_with('U')) {
        return Ok(());
    }

    Err(syn::Error::new(span, format!("script class name '{name}' must start with 'A' or 'U'")))
}

pub(crate) fn expand(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let mut input = parse_macro_input!(item as ItemStruct);
    let args = parse_macro_input!(attributes as UClassArgs);

    let struct_name = input.ident.clone();
    let class_name =
        args.name.as_ref().map(syn::LitStr::value).unwrap_or_else(|| struct_name.to_string());
    if let Err(error) = validate_script_class_name(&class_name, struct_name.span()) {
        return error.to_compile_error().into();
    }
    let base_path = match &args.base {
        Some(base) => base.value(),
        None => "/Script/Engine.Actor".to_string(),
    };

    let mut properties = Vec::new();
    let fields: Vec<Field> = match &input.fields {
        Fields::Named(named) => named.named.iter().cloned().collect(),
        _ => {
            return syn::Error::new(
                input.ident.span(),
                "#[uclass] requires a struct with named fields",
            )
            .to_compile_error()
            .into();
        }
    };

    let has_base_field =
        fields.iter().any(|field| field.ident.as_ref().is_some_and(|ident| ident == "base"));

    for field in &fields {
        let Some(attribute) = field.attrs.iter().find(|attr| is_uproperty(attr)) else {
            continue;
        };

        match parse_property(field, attribute) {
            Ok(property) => properties.push(property),
            Err(error) => return error.to_compile_error().into(),
        }
    }

    for field in &mut input.fields {
        field.attrs.retain(|attr| !is_uproperty(attr));
    }

    let class_name_lit = syn::LitStr::new(&class_name, Span::call_site());
    let class_name_ptr = c_lit(&class_name);
    let base_path_lit = c_lit(&base_path);
    let class_flags = args.class_flags;

    let mut class_metadata = args.metadata.clone();
    class_metadata.apply_docs(&input.attrs);
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let (class_metadata_ptr, class_metadata_count) =
        emit_metadata(&class_metadata, &mut metadata_counter, &mut metadata_declarations);

    let config_name = match &args.config_name {
        Some(name) => c_lit(&name.value()),
        None => quote! { ::core::ptr::null() },
    };

    let (custom_replication_tokens, custom_replication_binding) = if args.custom_replication {
        (
            quote! {
                unsafe extern "C" fn __rureal_custom_replication(object_id: u64) -> u32 {
                    match ::rureal::core::guard_invoke(|| {
                        ::rureal::core::instance::with::<#struct_name, _>(object_id, |value| {
                            <#struct_name as ::rureal::core::script::ScriptClass>::sync_from_host(
                                value,
                                object_id,
                            );
                            value.custom_replication_state()
                        })
                        .unwrap_or(0)
                    }) {
                        ::core::option::Option::Some(mask) => mask,
                        ::core::option::Option::None => 0,
                    }
                }
            },
            quote! { ::core::option::Option::Some(__rureal_custom_replication) },
        )
    } else {
        (quote! {}, quote! { ::core::option::Option::None })
    };

    let delegate_entry = |delegate: &crate::args::DelegateSpec, kind: TokenStream2| {
        let name = c_lit(&pascal_case(&delegate.ident));
        let type_path = c_lit(&delegate.signature);
        quote! {
            ::rureal::sys::RsScriptPropertyDescriptor {
                name: #name,
                kind: #kind,
                flags: ::rureal::sys::SCRIPT_PROPERTY_EDIT
                    | ::rureal::sys::SCRIPT_PROPERTY_BLUEPRINT_VISIBLE
                    | ::rureal::sys::SCRIPT_PROPERTY_BLUEPRINT_ASSIGNABLE,
                type_path: #type_path,
                default_value: 0.0,
                default_string: ::core::ptr::null(),
                pad: 0,
                inner_kind: 0,
                inner_type_path: ::core::ptr::null(),
                key_kind: 0,
                key_type_path: ::core::ptr::null(),
                value_kind: 0,
                value_type_path: ::core::ptr::null(),
                type_tree: ::core::ptr::null(),
                rep_notify: ::core::ptr::null(),
                getter: ::core::ptr::null(),
                setter: ::core::ptr::null(),
                lifetime_condition: ::core::ptr::null(),
                metadata: ::core::ptr::null(),
                metadata_count: 0,
            }
        }
    };

    let delegate_entries = args
        .delegates
        .iter()
        .map(|delegate| delegate_entry(delegate, quote! { ::rureal::sys::SCRIPT_TYPE_DELEGATE }));
    let single_delegate_entries = args.single_delegates.iter().map(|delegate| {
        delegate_entry(delegate, quote! { ::rureal::sys::SCRIPT_TYPE_DELEGATE_SINGLE })
    });

    let property_count = properties.len() + args.delegates.len() + args.single_delegates.len();
    let mut type_declarations = Vec::new();
    let mut type_counter = 0usize;
    let property_type_roots: Vec<Ident> = properties
        .iter()
        .map(|property| emit_type_tree(&property.info, &mut type_counter, &mut type_declarations))
        .collect();
    let property_entries = properties
        .iter()
        .zip(&property_type_roots)
        .map(|(property, type_root)| {
            let name = c_lit(&property.ue_name);
            let kind = kind_const(property.kind);
            let flags = property.flags;
            let type_path = match &property.type_path {
                Some(path) => c_lit(path),
                None => quote! { ::core::ptr::null() },
            };
            let default_value = property.default_number;
            let default_string = match &property.default_string {
                Some(value) => c_lit(value),
                None => quote! { ::core::ptr::null() },
            };
            let inner_kind = property.inner_kind.map(kind_const).unwrap_or_else(|| quote! { 0 });
            let inner_type_path = match &property.inner_type_path {
                Some(path) => c_lit(path),
                None => quote! { ::core::ptr::null() },
            };
            let key_kind = property.key_kind.map(kind_const).unwrap_or_else(|| quote! { 0 });
            let key_type_path = match &property.key_type_path {
                Some(path) => c_lit(path),
                None => quote! { ::core::ptr::null() },
            };
            let value_kind = property.value_kind.map(kind_const).unwrap_or_else(|| quote! { 0 });
            let value_type_path = match &property.value_type_path {
                Some(path) => c_lit(path),
                None => quote! { ::core::ptr::null() },
            };
            let rep_notify = match &property.rep_notify {
                Some(name) => c_lit(name),
                None => quote! { ::core::ptr::null() },
            };
            let getter = match &property.getter {
                Some(name) => c_lit(name),
                None => quote! { ::core::ptr::null() },
            };
            let setter = match &property.setter {
                Some(name) => c_lit(name),
                None => quote! { ::core::ptr::null() },
            };
            let lifetime_condition = match &property.lifetime_condition {
                Some(name) => c_lit(name),
                None => quote! { ::core::ptr::null() },
            };
            let (metadata, metadata_count) = emit_metadata(
                &property.metadata,
                &mut metadata_counter,
                &mut metadata_declarations,
            );

            quote! {
                ::rureal::sys::RsScriptPropertyDescriptor {
                    name: #name,
                    kind: #kind,
                    flags: #flags,
                    type_path: #type_path,
                    default_value: #default_value,
                    default_string: #default_string,
                    pad: 0,
                    inner_kind: #inner_kind,
                    inner_type_path: #inner_type_path,
                    key_kind: #key_kind,
                    key_type_path: #key_type_path,
                    value_kind: #value_kind,
                    value_type_path: #value_type_path,
                    type_tree: &#type_root,
                    rep_notify: #rep_notify,
                    getter: #getter,
                    setter: #setter,
                    lifetime_condition: #lifetime_condition,
                    metadata: #metadata,
                    metadata_count: #metadata_count as i32,
                }
            }
        })
        .collect::<Vec<_>>();

    let mut component_specs: Vec<ComponentEntry> = args
        .components
        .iter()
        .map(|component| ComponentEntry {
            name: component.ident.to_string(),
            class_path: component.class_path.clone(),
            attachment_component: None,
            attachment_socket: None,
            flags: 0,
        })
        .collect();
    for component in &args.override_components {
        component_specs.push(ComponentEntry {
            name: component.ident.to_string(),
            class_path: component.class_path.clone(),
            attachment_component: None,
            attachment_socket: None,
            flags: COMPONENT_OVERRIDE_FLAG,
        });
    }
    for property in &properties {
        if property.flags & 8 == 0 {
            continue;
        }
        let Some(class_path) = &property.type_path else {
            continue;
        };
        if !component_specs.iter().any(|entry| entry.name == property.ue_name) {
            component_specs.push(ComponentEntry {
                name: property.ue_name.clone(),
                class_path: class_path.clone(),
                attachment_component: property.attachment_component.clone(),
                attachment_socket: property.attachment_socket.clone(),
                flags: 0,
            });
        }
    }

    let component_count = component_specs.len();
    let component_entries = component_specs.iter().map(|entry| {
        let name = c_lit(&entry.name);
        let class_path = c_lit(&entry.class_path);
        let attachment_component = match &entry.attachment_component {
            Some(value) => c_lit(value),
            None => quote! { ::core::ptr::null() },
        };
        let attachment_socket = match &entry.attachment_socket {
            Some(value) => c_lit(value),
            None => quote! { ::core::ptr::null() },
        };
        let flags = entry.flags;
        quote! {
            ::rureal::sys::RsScriptComponentDescriptor {
                name: #name,
                class_path: #class_path,
                flags: #flags,
                pad: 0,
                attachment_component: #attachment_component,
                attachment_socket: #attachment_socket,
                metadata: ::core::ptr::null(),
                metadata_count: 0,
            }
        }
    });

    let sync_from = properties.iter().map(sync_from_host);
    let sync_to = properties.iter().map(sync_to_host);

    let base_init = if has_base_field {
        quote! { value.base = ::rureal::core::Base::new(object_id); }
    } else {
        quote! {}
    };

    quote! {
        #input

        const _: () = {
            #(#type_declarations)*
            #(#metadata_declarations)*
            #custom_replication_tokens

            			static __RUREAL_PROPERTIES: [::rureal::sys::RsScriptPropertyDescriptor; #property_count] = [
            				#(#property_entries,)*
            				#(#delegate_entries,)*
            				#(#single_delegate_entries),*
            			];

            static __RUREAL_COMPONENTS: [::rureal::sys::RsScriptComponentDescriptor; #component_count] = [
                #(#component_entries),*
            ];

            unsafe extern "C" fn __rureal_create_instance(object_id: u64) {
                let _ = ::rureal::core::guard_invoke(|| {
                    ::rureal::core::instance::insert::<#struct_name>(
                        object_id,
                        <#struct_name as ::rureal::core::script::ScriptClass>::create(object_id),
                    );
                });
            }

            unsafe extern "C" fn __rureal_destroy_instance(object_id: u64) {
                let _ = ::rureal::core::guard_invoke(|| {
                    ::rureal::core::instance::remove(object_id);
                });
            }

            static __RUREAL_DESCRIPTOR: ::rureal::sys::RsScriptClassDescriptor =
                ::rureal::sys::RsScriptClassDescriptor {
                    abi_version: ::rureal::sys::SCRIPT_ABI_VERSION,
                    size: ::core::mem::size_of::<::rureal::sys::RsScriptClassDescriptor>() as i32,
                    class_name: #class_name_ptr,
                    base_class_path: #base_path_lit,
                    functions: ::core::ptr::null(),
                    function_count: 0,
                    properties: __RUREAL_PROPERTIES.as_ptr(),
                    property_count: #property_count as i32,
                    components: __RUREAL_COMPONENTS.as_ptr(),
                    component_count: #component_count as i32,
                    create_instance: Some(__rureal_create_instance),
                    destroy_instance: Some(__rureal_destroy_instance),
                    interfaces: ::core::ptr::null(),
                    interface_count: 0,
                    class_flags: #class_flags,
                    get_custom_replication_state: #custom_replication_binding,
                    metadata: #class_metadata_ptr,
                    metadata_count: #class_metadata_count as i32,
                    config_name: #config_name,
                    module_name: concat!(env!("CARGO_PKG_NAME"), "\0").as_ptr()
                        as *const ::core::ffi::c_char,
                    module_version: concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr()
                        as *const ::core::ffi::c_char,
                    feature_flags: ::rureal::sys::SCRIPT_CLASS_FEATURE_MODULE_INFO,
                };

            impl ::rureal::core::script::ScriptClass for #struct_name {
                const NAME: &'static str = #class_name_lit;

                fn create(object_id: u64) -> Self {
                    #[allow(unused_mut)]
                    let mut value = <Self as ::core::default::Default>::default();
                    #base_init
                    value
                }

                fn sync_from_host(&mut self, object_id: u64) {
                    let _ = object_id;
                    #(#sync_from)*
                }

                fn sync_to_host(&self, object_id: u64) {
                    let _ = object_id;
                    #(#sync_to)*
                }
            }

            ::rureal::script_class_shard!(__RUREAL_DESCRIPTOR);
        };
    }
    .into()
}
