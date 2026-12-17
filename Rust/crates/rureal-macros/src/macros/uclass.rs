//! `#[uclass]` 的展开实现。

use crate::args::UClassArgs;
use crate::emit::emit_type_tree;
use crate::metadata::emit_metadata;
use crate::prelude::*;
use crate::property::{
    checked_sync_from_host, checked_sync_to_host, is_uproperty, parse_property, sync_from_host,
    sync_to_host,
};
use crate::types::kind_const;
use crate::util::{c_lit, pascal_case};
use rureal_sys::syntax::{self, PropertyOwner};

const COMPONENT_OVERRIDE_FLAG: u32 = 1;

struct ComponentEntry {
    name: String,
    class_path: String,
    attachment_component: Option<String>,
    attachment_socket: Option<String>,
    flags: u32,
}

pub(crate) fn expand(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemStruct);
    let args = parse_macro_input!(attributes as UClassArgs);
    emit_class(input, args).unwrap_or_else(|error| error.to_compile_error()).into()
}

/// 每层只构造自己的 Rust 值。`base` 记录共享的对象 ID，不存放或借用父类状态。
/// 创建与销毁的声明作用域统一由 `script_class_shard!` 建立。
fn emit_class(mut input: ItemStruct, args: UClassArgs) -> syn::Result<TokenStream2> {
    let (class_name, named_fields) = syntax::class_declaration(
        &input,
        args.name.as_ref(),
        args.base.as_ref(),
        args.custom_replication,
        Span::call_site(),
    )?;
    let struct_name = input.ident.clone();
    let base_path = match &args.base {
        Some(base) => base.value(),
        None => "/Script/Engine.Actor".to_string(),
    };

    syntax::class_properties(
        &input.fields,
        PropertyOwner::Class,
        &args.delegates,
        &args.single_delegates,
        args.custom_replication,
    )?;
    let mut properties = Vec::new();
    let fields = &named_fields.named;

    let has_base_field =
        fields.iter().any(|field| field.ident.as_ref().is_some_and(|ident| ident == "base"));

    for field in fields {
        let Some(attribute) = field.attrs.iter().find(|attr| is_uproperty(attr)) else {
            continue;
        };

        properties.push(parse_property(field, attribute)?);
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

    // A separate, non-reflected method must have exactly fn(&Self) -> u32. A missing
    // hook is a compile error, not an always-active Custom field on the network.
    let (custom_replication_tokens, custom_replication_binding) = if args.custom_replication {
        (
            quote! {
                unsafe extern "C" fn __rureal_custom_replication(object_id: u64) -> u32 {
                    ::rureal::core::script::custom_replication_mask::<#struct_name>(
                        object_id,
                        #struct_name::custom_replication_state,
                    )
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
                flags: ::rureal::sys::SCRIPT_PROPERTY_BLUEPRINT_VISIBLE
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
    let try_sync_from = properties.iter().map(checked_sync_from_host);
    // The host applies the class descriptor's named setter as BlueprintSetter metadata.
    let writable = properties
        .iter()
        .filter(|property| property.setter.is_none() && property.allows_storage_write());
    let sync_to = writable.clone().map(sync_to_host);
    let try_sync_to = writable.map(|property| {
        let name = syn::LitStr::new(&property.ue_name, Span::call_site());
        checked_sync_to_host(property, quote! { #name }).unwrap_or_else(|| sync_to_host(property))
    });

    let base_init = if has_base_field {
        quote! { value.base = ::rureal::core::Base::new(object_id); }
    } else {
        quote! {}
    };

    Ok(quote! {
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
                    create_instance: ::core::option::Option::Some(__rureal_create_instance),
                    destroy_instance: ::core::option::Option::Some(__rureal_destroy_instance),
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
                    feature_flags: ::rureal::sys::SCRIPT_CLASS_FEATURE_MODULE_INFO
                        | ::rureal::sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE,
                };

            // 只约束新生成的描述符。旧 core 不能借新 sys 声明分层能力，缺回调也不能
            // 静默退回按对象 ID 操作的独立分片路径。
            const _: () = {
                let state = ::rureal::core::registry::DECLARED_INSTANCE_STATE;
                ::core::assert!(state == ::rureal::sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE);
                ::core::assert!(__RUREAL_DESCRIPTOR.feature_flags & state != 0);
                ::core::assert!(__RUREAL_DESCRIPTOR.create_instance.is_some());
                ::core::assert!(__RUREAL_DESCRIPTOR.destroy_instance.is_some());
            };

            impl ::rureal::core::script::ScriptClass for #struct_name {
                const NAME: &'static str = #class_name_lit;
                const CLASS_PATH: &'static str = concat!("/Script/RurealGenerated.", #class_name_lit, "_C");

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

                fn try_sync_from_host(&mut self, object_id: u64) -> bool {
                    let _ = object_id;
                    #(#try_sync_from)*
                    true
                }

                fn sync_to_host(&self, object_id: u64) {
                    let _ = object_id;
                    #(#sync_to)*
                }

                fn try_sync_to_host(&self, object_id: u64) -> bool {
                    let _ = object_id;
                    #(#try_sync_to)*
                    true
                }
            }

            ::rureal::script_class_shard!(__RUREAL_DESCRIPTOR);
        };
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_classes_explicitly_opt_into_declaring_state_even_for_native_bases() {
        for base in ["/Script/CoreUObject.Object", "/Script/RurealGenerated.UParent_C"] {
            let tokens = emit_class(
                syn::parse_quote!(
                    struct UFixture {
                        value: i32,
                    }
                ),
                syn::parse_quote!(base = #base),
            )
            .unwrap()
            .to_string();
            let (_, flags) = tokens.split_once("feature_flags :").unwrap();
            assert!(flags.starts_with(
                " :: rureal :: sys :: SCRIPT_CLASS_FEATURE_MODULE_INFO | :: rureal :: sys :: SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE"
            ));
            assert!(tokens.contains("Some (__rureal_create_instance)"));
            assert!(tokens.contains("Some (__rureal_destroy_instance)"));
            assert!(tokens.contains("script_class_shard ! (__RUREAL_DESCRIPTOR)"));
        }
    }

    #[test]
    fn delegate_properties_are_blueprint_assignable_without_editable_defaults() {
        let tokens = emit_class(
            syn::parse_quote!(
                struct UFixture {}
            ),
            syn::parse_quote!(delegates = { value: "FSignal" }),
        )
        .unwrap()
        .to_string();
        assert!(tokens.contains("SCRIPT_PROPERTY_BLUEPRINT_VISIBLE"));
        assert!(tokens.contains("SCRIPT_PROPERTY_BLUEPRINT_ASSIGNABLE"));
        assert!(!tokens.contains("SCRIPT_PROPERTY_EDIT"));
    }

    #[test]
    fn custom_replication_is_only_emitted_for_the_explicit_instance_adapter() {
        let item: ItemStruct = syn::parse_quote! {
            struct AProbe { #[uproperty(replicated, lifetime = "Custom")] value: i32 }
        };
        for (args, expected) in [
            ("custom_replication", "requires base"),
            ("base = \"/Script/Rureal.RsReplicationActor\"", "requires #[uclass"),
        ] {
            let error = emit_class(item.clone(), syn::parse_str(args).unwrap()).unwrap_err();
            assert!(error.to_string().contains(expected));
        }
        let tokens = emit_class(
            item,
            syn::parse_quote! {
                base = "/Script/Rureal.RsReplicationActor", custom_replication
            },
        )
        .unwrap()
        .to_string();
        assert!(tokens.contains("custom_replication_mask"));
        assert!(tokens.contains("AProbe :: custom_replication_state"));
        assert!(tokens.contains("Some (__rureal_custom_replication)"));
        assert!(
            tokens.contains("| :: rureal :: sys :: SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE")
        );
    }

    #[test]
    fn wide_class_properties_only_emit_implicit_zero_defaults() {
        for field in [
            quote! { #[uproperty(default = -9_007_199_254_740_993i64)] value: i64 },
            quote! { #[uproperty(default = 0)] value: u64 },
            quote! { #[uproperty(default = 1)] value: u64 },
            quote! { #[uproperty(default = "1")] value: ::core::primitive::u64 },
        ] {
            let error =
                emit_class(syn::parse_quote!(struct UFixture { #field }), syn::parse_quote!())
                    .unwrap_err();
            assert!(error.to_string().contains("explicit defaults for i64/u64 properties"));
        }

        let tokens = emit_class(
            syn::parse_quote! {
                struct UFixture {
                    #[uproperty]
                    signed: i64,
                    #[uproperty]
                    unsigned: u64,
                }
            },
            syn::parse_quote!(),
        )
        .unwrap()
        .to_string();
        assert_eq!(tokens.matches("default_value : 0f64").count(), 2);
    }

    #[test]
    fn generated_class_overrides_checked_sync_but_keeps_legacy_and_scalar_writes() {
        let tokens = emit_class(
            syn::parse_quote! {
                struct UFixture {
                    #[uproperty]
                    items: RsArray<FText>,
                    #[uproperty(struct_path = "/Script/RurealGenerated.Nested")]
                    nested: FNested,
                    #[uproperty]
                    scalar: FFieldPath,
                }
            },
            syn::parse_quote!(),
        )
        .unwrap()
        .to_string();
        let (_, writes) = tokens.split_once("fn sync_to_host").unwrap();
        let (legacy, checked) = writes.split_once("fn try_sync_to_host").unwrap();
        assert!(legacy.contains("RurealValue > :: write_property"));
        assert!(checked.contains("RurealValue > :: try_write_property"));
        assert!(checked.contains("StructSync > :: try_sync_to_host"));
        assert!(checked.contains("let _ = :: rureal :: core :: script :: property :: set_string"));
        assert_eq!(checked.matches("return false").count(), 2);
    }

    #[test]
    fn enum_container_reads_check_both_map_sides_without_migrating_other_properties() {
        let tokens = emit_class(
            syn::parse_quote! {
                struct UFixture {
                    #[uproperty(name = "Renamed")]
                    items: RsArray<EMode>,
                    #[uproperty]
                    keys: RsMap<EMode, i32>,
                    #[uproperty]
                    values: RsMap<i32, EMode>,
                    #[uproperty]
                    set: RsSet<EMode>,
                    #[uproperty]
                    nested: RsArray<RsMap<i32, Option<EMode>>>,
                    #[uproperty]
                    plain: RsArray<i32>,
                }
            },
            syn::parse_quote!(),
        )
        .unwrap()
        .to_string();
        let (_, reads) = tokens.split_once("fn sync_from_host").unwrap();
        let (legacy, checked) = reads.split_once("fn try_sync_from_host").unwrap();
        let (checked, _) = checked.split_once("fn sync_to_host").unwrap();
        for read in [legacy, checked] {
            assert_eq!(read.matches("RurealValue > :: CONTAINS_SCRIPT_ENUM").count(), 6);
            assert_eq!(read.matches("RurealValue > :: try_read_property").count(), 6);
            assert_eq!(read.matches("RurealValue > :: read_property").count(), 6);
            assert!(read.contains("Path :: new (\"Renamed\")"));
            assert!(read.contains("self . plain ="));
        }
        assert!(!legacy.contains("return false"));
        assert_eq!(checked.matches("return false").count(), 6);
    }

    #[test]
    fn delegate_properties_share_the_field_name_scope() {
        let error = emit_class(
            syn::parse_quote! {
                struct UFixture {
                    #[uproperty]
                    value: i32,
                }
            },
            syn::parse_quote!(delegates = { value: "FSignal" }),
        )
        .unwrap_err();
        assert!(error.to_string().contains("duplicate reflected delegate name 'Value'"));
    }

    #[test]
    fn accessor_names_are_emitted_without_resolving_ufunctions() {
        // The macro sees only the struct, so accessor resolution stays with the
        // offline checker and the host registry.
        let tokens = emit_class(
            syn::parse_quote! {
                struct UFixture {
                    #[uproperty(getter = "ReadValue", setter = "WriteValue")]
                    value: i32,
                }
            },
            syn::parse_quote!(),
        )
        .unwrap()
        .to_string();
        assert!(tokens.contains("getter : c\"ReadValue\""));
        assert!(tokens.contains("setter : c\"WriteValue\""));
    }

    #[test]
    fn writable_compound_properties_require_replacement_support() {
        for (field, expected) in [
            (
                quote! { #[uproperty] value: RsSet<FText> },
                "`FText` does not support hashing for whole-property replacement",
            ),
            (
                quote! { #[uproperty(getter = "ReadValue")] value: RsArray<RsMap<FText, i32>> },
                "`FText` does not support hashing for whole-property replacement",
            ),
            (
                quote! { #[uproperty] value: Option<FFieldPath> },
                "`FFieldPath` does not support whole-property replacement",
            ),
            (
                quote! { #[uproperty(blueprint_read_only)] value: RsArray<RsMap<Option<FText>, i32>> },
                "Option<T> map keys are not supported",
            ),
        ] {
            let error =
                emit_class(syn::parse_quote!(struct UFixture { #field }), syn::parse_quote!())
                    .unwrap_err();
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn storage_write_restrictions_do_not_remove_class_reads_or_descriptors() {
        let tokens = emit_class(
            syn::parse_quote! {
                struct UFixture {
                    #[uproperty(blueprint_read_only)]
                    read_only_array: RsArray<i32>,
                    #[uproperty(blueprint_read_only)]
                    read_only_map: RsMap<String, i32>,
                    #[uproperty(blueprint_read_only)]
                    read_only_set: RsSet<FText>,
                    #[uproperty(blueprint_read_only)]
                    read_only_optional: Option<i32>,
                    #[uproperty(blueprint_read_only, struct_path = "/Script/RurealGenerated.Nested")]
                    read_only_struct: FNested,
                    #[uproperty(setter = "WriteNamed")]
                    named: RsSet<FText>,
                    #[uproperty(meta(blueprintsetter = "WriteMetadata"))]
                    metadata_setter: Option<FFieldPath>,
                    #[uproperty(getter = "ReadWritable")]
                    writable: RsArray<i32>,
                }
            },
            syn::parse_quote!(),
        )
        .unwrap()
        .to_string();
        let (descriptors, sync) = tokens.split_once("fn sync_from_host").unwrap();
        let (reads, writes) = sync.split_once("fn sync_to_host").unwrap();
        for (name, field) in [
            ("ReadOnlyArray", "read_only_array"),
            ("ReadOnlyMap", "read_only_map"),
            ("ReadOnlySet", "read_only_set"),
            ("ReadOnlyOptional", "read_only_optional"),
            ("ReadOnlyStruct", "read_only_struct"),
            ("Named", "named"),
            ("MetadataSetter", "metadata_setter"),
        ] {
            assert!(descriptors.contains(&format!("name : c\"{name}\"")));
            assert!(reads.contains(&format!("self . {field}")));
            assert!(!writes.contains(&format!("self . {field}")));
        }
        assert!(descriptors.contains("setter : c\"WriteNamed\""));
        assert!(descriptors.contains("value : c\"WriteMetadata\""));
        assert_eq!(writes.matches("& self . writable").count(), 2);
        assert_eq!(writes.matches("return false").count(), 1);
    }
}
