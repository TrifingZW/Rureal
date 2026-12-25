//! `#[uclass]` 的展开实现。

use crate::args::UClassArgs;
use crate::emit::emit_type_tree;
use crate::metadata::emit_metadata;
use crate::prelude::*;
use crate::property::{
    PropertySpec, class_handle_checked_sync_from_host, class_handle_checked_sync_to_host,
    class_handle_declaration, class_handle_sync_from_host, class_handle_sync_to_host, is_uproperty,
    parse_property,
};
use crate::types::{ValueKind, kind_const, script_type_meta_impl};
use crate::util::{c_lit, pascal_case};
use rureal_sys::syntax::{self, PropertyOwner};

const COMPONENT_OVERRIDE_FLAG: u32 = 1;

struct ComponentEntry {
    name: String,
    class_path: TokenStream2,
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
    let meta_path =
        args.path.clone().unwrap_or_else(|| format!("/Script/RurealGenerated.{class_name}_C"));
    let meta_path_lit = syn::LitStr::new(&meta_path, Span::call_site());
    let base_path_lit = match &args.base {
        Some(base) => c_lit(&base.value()),
        None => quote! { ::rureal::core::script::types::DEFAULT_ACTOR_PATH_PTR },
    };
    let class_flags = args.class_flags;

    let mut class_metadata = args.metadata.clone();
    class_metadata.apply_docs(&input.attrs);
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let class_metadata =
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
            ::rureal::core::script::descriptor::PropertyDescriptor::new(
                #name,
                #kind,
                ::rureal::core::script::descriptor::PropertyFlags::from_bits(
                    ::rureal::sys::SCRIPT_PROPERTY_BLUEPRINT_VISIBLE
                        | ::rureal::sys::SCRIPT_PROPERTY_BLUEPRINT_ASSIGNABLE,
                ),
            )
            .with_type_path(#type_path)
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
            let kind = kind_const(&property.kind);
            let flags = property.flags;
            let type_path = match &property.type_path {
                Some(path) => path.ptr_tokens(),
                None => quote! { ::core::ptr::null() },
            };
            let default_value = property.default_number;
            let default_string = match &property.default_string {
                Some(value) => c_lit(value),
                None => quote! { ::core::ptr::null() },
            };
            let inner_kind =
                property.inner_kind.as_ref().map(kind_const).unwrap_or_else(|| quote! { 0 });
            let inner_type_path = match &property.inner_type_path {
                Some(path) => path.ptr_tokens(),
                None => quote! { ::core::ptr::null() },
            };
            let key_kind =
                property.key_kind.as_ref().map(kind_const).unwrap_or_else(|| quote! { 0 });
            let key_type_path = match &property.key_type_path {
                Some(path) => path.ptr_tokens(),
                None => quote! { ::core::ptr::null() },
            };
            let value_kind =
                property.value_kind.as_ref().map(kind_const).unwrap_or_else(|| quote! { 0 });
            let value_type_path = match &property.value_type_path {
                Some(path) => path.ptr_tokens(),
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
            let metadata = emit_metadata(
                &property.metadata,
                &mut metadata_counter,
                &mut metadata_declarations,
            );

            quote! {
                ::rureal::core::script::descriptor::PropertyDescriptor::new(
                    #name,
                    #kind,
                    ::rureal::core::script::descriptor::PropertyFlags::from_bits(#flags),
                )
                .with_type_path(#type_path)
                .with_default(#default_value)
                .with_default_string(#default_string)
                .with_inner(#inner_kind, #inner_type_path)
                .with_key(#key_kind, #key_type_path)
                .with_value(#value_kind, #value_type_path)
                .with_type_tree(::core::option::Option::Some(&#type_root))
                .with_rep_notify(#rep_notify)
                .with_getter(#getter)
                .with_setter(#setter)
                .with_lifetime_condition(#lifetime_condition)
                .with_metadata(#metadata)
            }
        })
        .collect::<Vec<_>>();

    let mut component_specs: Vec<ComponentEntry> = args
        .components
        .iter()
        .map(|component| ComponentEntry {
            name: component.ident.to_string(),
            class_path: c_lit(&component.class_path),
            attachment_component: None,
            attachment_socket: None,
            flags: 0,
        })
        .collect();
    for component in &args.override_components {
        component_specs.push(ComponentEntry {
            name: component.ident.to_string(),
            class_path: c_lit(&component.class_path),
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
        if !component_specs.iter().any(|entry| entry.name.eq_ignore_ascii_case(&property.ue_name)) {
            component_specs.push(ComponentEntry {
                name: property.ue_name.clone(),
                class_path: class_path.ptr_tokens(),
                attachment_component: property.attachment_component.clone(),
                attachment_socket: property.attachment_socket.clone(),
                flags: 0,
            });
        }
    }

    let component_count = component_specs.len();
    let component_entries = component_specs.iter().map(|entry| {
        let name = c_lit(&entry.name);
        let class_path = &entry.class_path;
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
            ::rureal::core::script::descriptor::ComponentDescriptor::new(
                #name,
                #class_path,
                ::rureal::core::script::descriptor::ComponentFlags::from_bits(#flags),
            )
            .with_attachment_component(#attachment_component)
            .with_attachment_socket(#attachment_socket)
        }
    });

    let handle_declarations: Vec<TokenStream2> = properties
        .iter()
        .map(|property| class_handle_declaration(property, &struct_name))
        .collect();
    let sync_from = properties
        .iter()
        .map(|property| class_handle_sync_from_host(property, &struct_name, &meta_path_lit));
    let try_sync_from = properties.iter().map(|property| {
        class_handle_checked_sync_from_host(property, &struct_name, &meta_path_lit)
    });
    // The host applies the class descriptor's named setter as BlueprintSetter metadata.
    let writable: Vec<&PropertySpec> = properties
        .iter()
        .filter(|property| property.setter.is_none() && property.allows_storage_write())
        .collect();
    let sync_to = writable
        .iter()
        .map(|property| class_handle_sync_to_host(property, &struct_name, &meta_path_lit));
    let try_sync_to = writable
        .iter()
        .map(|property| class_handle_checked_sync_to_host(property, &struct_name, &meta_path_lit));

    let base_init = if has_base_field {
        quote! { value.base = ::rureal::core::Base::new(object_id); }
    } else {
        quote! {}
    };

    let class_meta = script_type_meta_impl(&struct_name, ValueKind::Object, &meta_path);

    Ok(quote! {
        #input

        #class_meta

        #(#handle_declarations)*

        const _: () = {
            #(#type_declarations)*
            #(#metadata_declarations)*
            #custom_replication_tokens

            static __RUREAL_PROPERTIES: [::rureal::core::script::descriptor::PropertyDescriptor; #property_count] = [
                #(#property_entries,)*
                #(#delegate_entries,)*
                #(#single_delegate_entries),*
            ];

            static __RUREAL_COMPONENTS: [::rureal::core::script::descriptor::ComponentDescriptor; #component_count] = [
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
                ::rureal::core::script::descriptor::ClassDescriptor::new(
                    #class_name_ptr,
                    #base_path_lit,
                )
                .with_properties(&__RUREAL_PROPERTIES)
                .with_components(&__RUREAL_COMPONENTS)
                .with_instance_callbacks(
                    ::core::option::Option::Some(__rureal_create_instance),
                    ::core::option::Option::Some(__rureal_destroy_instance),
                )
                .with_class_flags(
                    ::rureal::core::script::descriptor::ClassFlags::from_bits(#class_flags),
                )
                .with_custom_replication(#custom_replication_binding)
                .with_metadata(#class_metadata)
                .with_config_name(#config_name)
                .with_module_info(
                    concat!(env!("CARGO_PKG_NAME"), "\0").as_ptr() as *const ::core::ffi::c_char,
                    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr()
                        as *const ::core::ffi::c_char,
                )
                .with_feature_flags(
                    ::rureal::core::script::descriptor::ClassFeatureFlags::from_bits(
                        ::rureal::sys::SCRIPT_CLASS_FEATURE_MODULE_INFO
                            | ::rureal::sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE,
                    ),
                )
                .into_raw();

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
                const CLASS_PATH: &'static str = #meta_path_lit;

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
            let (_, flags) = tokens.split_once("with_feature_flags").unwrap();
            assert!(flags.contains("SCRIPT_CLASS_FEATURE_MODULE_INFO"));
            assert!(flags.contains("SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE"));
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
        assert_eq!(tokens.matches("with_default (0f64)").count(), 2);
    }

    #[test]
    fn generated_class_syncs_fields_through_cached_handles() {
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
        assert!(!contains_path_constructor(&tokens));
        assert!(tokens.contains("HandleCache"));
        assert!(tokens.contains("PropertyPathHandle < RsArray < FText > >"));
        assert!(tokens.contains("PropertyPathHandle < FNested >"));
        assert!(tokens.contains("PropertyHandle < FFieldPath >"));
        assert!(tokens.contains("/Script/RurealGenerated.UFixture_C"));
        let (_, writes) = tokens.split_once("fn sync_to_host").unwrap();
        let (legacy, checked) = writes.split_once("fn try_sync_to_host").unwrap();
        assert_eq!(legacy.matches("handle . set").count(), 3);
        assert!(legacy.contains("& self . scalar"));
        assert!(checked.contains("is_err"));
        assert_eq!(checked.matches("is_err").count(), 3);
        assert_eq!(checked.matches("return false").count(), 6);
        assert!(!legacy.contains("RurealValue > :: write_property"));
    }

    #[test]
    fn enum_container_reads_use_path_handles_and_propagate_checked_failures() {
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
        assert!(!contains_path_constructor(&tokens));
        assert!(tokens.matches("PropertyPathHandle").count() >= 6);
        let (_, reads) = tokens.split_once("fn sync_from_host").unwrap();
        let (legacy, checked) = reads.split_once("fn try_sync_from_host").unwrap();
        let (checked, _) = checked.split_once("fn sync_to_host").unwrap();
        for read in [legacy, checked] {
            assert_eq!(read.matches("handle . get (object_id)").count(), 6);
            assert!(read.contains("\"Renamed\""));
            assert!(read.contains("self . plain ="));
        }
        assert!(!legacy.contains("return false"));
        assert_eq!(checked.matches("return false").count(), 12);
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
        assert!(tokens.contains("with_getter (c\"ReadValue\""));
        assert!(tokens.contains("with_setter (c\"WriteValue\""));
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
            assert!(descriptors.contains(&format!("c\"{name}\"")));
            assert!(reads.contains(&format!("self . {field}")));
            assert!(!writes.contains(&format!("self . {field}")));
        }
        assert!(descriptors.contains("with_setter (c\"WriteNamed\""));
        assert!(descriptors.contains("c\"WriteMetadata\""));
        assert_eq!(writes.matches("& self . writable").count(), 2);
        assert_eq!(writes.matches("return false").count(), 2);
        assert!(!contains_path_constructor(&tokens));
    }
}
