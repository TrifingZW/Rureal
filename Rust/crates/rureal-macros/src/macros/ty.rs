//! `#[udelegate]`、`#[uinterface]`、`#[uenum]` 与 `#[ustruct]` 的展开实现。

use crate::args::TypeArgs;
use crate::emit::{emit_type_tree, signature_descriptor};
use crate::metadata::{Metadata, emit_metadata};
use crate::prelude::*;
use crate::property::{
    checked_property_read, checked_property_write, container_sync_from, is_uproperty,
    parse_property,
};
use crate::types::{ValueKind, kind_const, script_type_meta_impl};
use crate::util::{c_lit, c_str_lit, pascal_case};
use rureal_sys::syntax::{self, PropertyOwner, type_identity};

pub(crate) fn expand_udelegate(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemTrait);
    let args = parse_macro_input!(attributes as TypeArgs);
    let _enum_overrides = crate::types::enum_overrides(&args.enums);
    let (ue_name, path) =
        match type_identity(&input.ident, args.name.as_ref(), args.path.as_ref(), 'F') {
            Ok(identity) => identity,
            Err(error) => return error.to_compile_error().into(),
        };

    let methods: Vec<_> = input
        .items
        .iter()
        .filter_map(|item| match item {
            TraitItem::Fn(method) => Some(method),
            _ => None,
        })
        .collect();

    if methods.len() != 1 {
        return syn::Error::new(
            input.ident.span(),
            "#[udelegate] requires exactly one trait method",
        )
        .to_compile_error()
        .into();
    }

    let trait_name = input.ident.to_string();
    let signature = match signature_descriptor(methods[0], &trait_name, 0) {
        Ok(signature) => signature,
        Err(error) => return error.to_compile_error().into(),
    };

    let declarations = &signature.declarations;
    let params = &signature.params;
    let name = c_lit(&ue_name);
    let path = c_lit(&path);

    let mut metadata = args.metadata.clone();
    metadata.apply_docs(&input.attrs);
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let metadata = emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

    quote! {
        #input

        const _: () = {
            #declarations
            #(#metadata_declarations)*

            static __RUREAL_DELEGATE_DESCRIPTOR: ::rureal::sys::RsScriptDelegateDescriptor =
                ::rureal::core::script::descriptor::DelegateDescriptor::new(#name, #path)
                    .with_params(&#params)
                    .with_metadata(#metadata)
                    .into_raw();

            ::rureal::script_delegate_shard!(__RUREAL_DELEGATE_DESCRIPTOR);
        };
    }
    .into()
}

pub(crate) fn expand_uinterface(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemTrait);
    let args = parse_macro_input!(attributes as TypeArgs);
    let _enum_overrides = crate::types::enum_overrides(&args.enums);
    let (ue_name, path) =
        match type_identity(&input.ident, args.name.as_ref(), args.path.as_ref(), 'I') {
            Ok(identity) => identity,
            Err(error) => return error.to_compile_error().into(),
        };

    let mut declarations = Vec::new();
    let mut function_initializers = Vec::new();
    let mut names = rureal_sys::syntax::MemberNames::default();
    for item in &input.items {
        let TraitItem::Fn(method) = item else {
            continue;
        };

        let ue_method = pascal_case(&method.sig.ident);
        match signature_descriptor(method, &ue_method, 1) {
            Ok(signature) => {
                // Register only after the shared signature preflight succeeds.
                if let Err(error) = names.insert(&ue_method, "function", method.sig.ident.span()) {
                    return error.to_compile_error().into();
                }
                declarations.push(signature.declarations);
                function_initializers.push(signature.initializer);
            }
            Err(error) => return error.to_compile_error().into(),
        }
    }

    let function_count = function_initializers.len();
    let name = c_lit(&ue_name);
    let path = c_lit(&path);
    let interface_flags: u32 = u32::from(args.cannot_implement_in_blueprint);

    let mut metadata = args.metadata.clone();
    metadata.apply_docs(&input.attrs);
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let metadata = emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

    quote! {
        #input

        const _: () = {
            #(#declarations)*
            #(#metadata_declarations)*

            static __RUREAL_INTERFACE_FUNCTIONS: [::rureal::core::script::descriptor::FunctionDescriptor; #function_count] = [
                #(#function_initializers),*
            ];

            static __RUREAL_INTERFACE_DESCRIPTOR: ::rureal::sys::RsScriptInterfaceDescriptor =
                ::rureal::core::script::descriptor::InterfaceDescriptor::new(#name, #path)
                    .with_functions(&__RUREAL_INTERFACE_FUNCTIONS)
                    .with_flags(
                        ::rureal::core::script::descriptor::InterfaceFlags::from_bits(#interface_flags),
                    )
                    .with_metadata(#metadata)
                    .into_raw();

            ::rureal::script_interface_shard!(__RUREAL_INTERFACE_DESCRIPTOR);
        };
    }
    .into()
}

pub(crate) fn expand_uenum(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemEnum);
    let args = parse_macro_input!(attributes as TypeArgs);
    emit_uenum(input, args).unwrap_or_else(|error| error.to_compile_error()).into()
}

fn emit_uenum(mut input: ItemEnum, args: TypeArgs) -> syn::Result<TokenStream2> {
    let (ue_name, path) = type_identity(&input.ident, args.name.as_ref(), args.path.as_ref(), 'E')?;

    let mut entries = Vec::new();
    let mut variant_matches = Vec::new();
    let mut default_variant: Option<syn::Ident> = None;
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let values = rureal_sys::syntax::enum_values(&input)?;
    for (variant, value) in input.variants.iter().zip(values) {
        let variant_ident = &variant.ident;
        if default_variant.is_none() || value == 0 {
            default_variant = Some(variant_ident.clone());
        }
        variant_matches.push(quote! {
            #value => ::core::option::Option::Some(Self::#variant_ident),
        });

        let name = c_lit(&variant.ident.to_string());
        let mut variant_metadata = Metadata::default();
        variant_metadata.apply_attributes(&variant.attrs)?;
        let metadata =
            emit_metadata(&variant_metadata, &mut metadata_counter, &mut metadata_declarations);
        entries.push(quote! {
            ::rureal::core::script::descriptor::EnumValueDescriptor::new(#name, #value)
                .with_metadata(#metadata)
        });
    }

    for variant in &mut input.variants {
        variant.attrs.retain(|attr| !rureal_sys::syntax::is_metadata_attribute(attr));
    }

    let mut metadata = args.metadata.clone();
    metadata.apply_attributes(&input.attrs)?;
    input.attrs.retain(|attr| !rureal_sys::syntax::is_metadata_attribute(attr));

    let entry_count = entries.len();
    let enum_ident = &input.ident;
    let enum_meta = script_type_meta_impl(enum_ident, ValueKind::Enum, &path);
    let enum_name = c_str_lit(&ue_name);
    let name = c_lit(&ue_name);
    let path = c_lit(&path);

    let metadata = emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

    Ok(quote! {
        #input

        #enum_meta

        impl ::rureal::core::value::ScriptEnum for #enum_ident {
            fn from_i64(value: i64) -> ::core::option::Option<Self> {
                match value {
                    #(#variant_matches)*
                    _ => ::core::option::Option::None,
                }
            }

            fn as_i64(&self) -> i64 {
                *self as i64
            }

            fn default_value() -> Self {
                Self::#default_variant
            }
        }

        impl ::rureal::core::value::RurealValue for #enum_ident {
            const KIND: u32 = ::rureal::sys::SCRIPT_TYPE_ENUM;
            const CONTAINS_SCRIPT_ENUM: bool = true;
            const PROPERTY_READ_SCHEMA: ::rureal::core::value::PropertyReadSchema =
                ::rureal::core::value::PropertyReadSchema::named(Self::KIND, #enum_name);

            fn read_property(
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) -> Self {
                <Self as ::rureal::core::value::RurealValue>::try_read_property(object_id, path)
                    .unwrap_or_else(::rureal::core::value::ScriptEnum::default_value)
            }

            fn try_read_property(
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) -> ::core::option::Option<Self> {
                <Self as ::rureal::core::value::ScriptEnum>::from_i64(
                    ::rureal::core::script::access::try_get_element_bits(
                        object_id,
                        path,
                        0,
                        Self::KIND,
                        ::rureal::core::value::SIDE_VALUE,
                    )? as i64,
                )
            }

            fn write_property(
                &self,
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) {
                let _ = ::rureal::core::script::access::try_set_element_bits(
                    object_id,
                    path,
                    0,
                    Self::KIND,
                    ::rureal::core::value::SIDE_VALUE,
                    <Self as ::rureal::core::value::ScriptEnum>::as_i64(self) as u64,
                );
            }

            fn encode_property_value(
                &self,
                encoder: &mut ::rureal::core::value::PropertyValueEncoder,
            ) -> bool {
                encoder.leaf(::rureal::core::value::ToOwnedScriptValue::to_owned_script_value(self))
            }
        }

        impl ::rureal::core::value::ToOwnedScriptValue for #enum_ident {
            fn to_owned_script_value(
                &self,
            ) -> ::rureal::core::value::OwnedScriptValue {
                ::rureal::core::value::OwnedScriptValue::number_bits(
                    ::rureal::sys::SCRIPT_TYPE_ENUM,
                    <Self as ::rureal::core::value::ScriptEnum>::as_i64(self) as u64,
                )
            }
        }

        const _: () = {
            #(#metadata_declarations)*

            static __RUREAL_ENUM_VALUES: [::rureal::core::script::descriptor::EnumValueDescriptor; #entry_count] = [
                #(#entries),*
            ];

            static __RUREAL_ENUM_DESCRIPTOR: ::rureal::sys::RsScriptEnumDescriptor =
                ::rureal::core::script::descriptor::EnumDescriptor::new(#name, #path)
                    .with_values(&__RUREAL_ENUM_VALUES)
                    .with_metadata(#metadata)
                    .into_raw();

            ::rureal::script_enum_shard!(__RUREAL_ENUM_DESCRIPTOR);
        };
    })
}

pub(crate) fn expand_ustruct(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemStruct);
    let args = parse_macro_input!(attributes as TypeArgs);
    emit_ustruct(input, args).unwrap_or_else(|error| error.to_compile_error()).into()
}

fn emit_ustruct(mut input: ItemStruct, args: TypeArgs) -> syn::Result<TokenStream2> {
    let (ue_name, path) = type_identity(&input.ident, args.name.as_ref(), args.path.as_ref(), 'F')?;
    syntax::properties(&input.fields, PropertyOwner::Struct)?;
    let struct_ident = input.ident.clone();
    let mut fields = Vec::new();
    let mut sync_from = Vec::new();
    let mut mirror_read = Vec::new();
    let mut checked_mirror_read = Vec::new();
    let mut field_enum_checks = Vec::new();
    let mut checked_sync_fields = Vec::new();
    let mut checked_sync_writes = Vec::new();
    let mut encode_fields = Vec::new();
    let mut type_declarations = Vec::new();
    let mut type_counter = 0usize;
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    for field in &input.fields {
        let Some(attribute) = field.attrs.iter().find(|attr| is_uproperty(attr)) else {
            continue;
        };

        let property = parse_property(field, attribute)?;

        let ident = &property.ident;
        let name = c_lit(&property.ue_name);
        let field_name = syn::LitStr::new(&property.ue_name, Span::call_site());
        let field_ty = &property.rust_field_ty;
        let field_path = quote! { &::std::format!("{}.{}", property_name, #field_name) };
        let kind = kind_const(&property.kind);
        let flags = property.flags;
        let type_path = match &property.type_path {
            Some(path) => path.ptr_tokens(),
            None => quote! { ::core::ptr::null() },
        };
        let type_root = emit_type_tree(&property.info, &mut type_counter, &mut type_declarations);
        let default_value = property.default_number;
        let default_string = match &property.default_string {
            Some(value) => c_lit(value),
            None => quote! { ::core::ptr::null() },
        };
        let field_metadata =
            emit_metadata(&property.metadata, &mut metadata_counter, &mut metadata_declarations);

        fields.push(quote! {
            ::rureal::core::script::descriptor::StructFieldDescriptor::new(
                #name,
                #kind,
                ::rureal::core::script::descriptor::PropertyFlags::from_bits(#flags),
                ::core::mem::offset_of!(#struct_ident, #ident) as i32,
            )
            .with_type_path(#type_path)
            .with_default(#default_value)
            .with_default_string(#default_string)
            .with_type_tree(::core::option::Option::Some(&#type_root))
            .with_metadata(#field_metadata)
        });

        if property.kind.is_meta() {
            sync_from.push(quote! {
                {
                    use ::rureal::core::script::types::{
                        ScriptStructSyncProperty as _, ScriptValueProperty as _,
                    };
                    let _ = (&::rureal::core::script::types::ScriptPropertyMarker::<#field_ty>::new())
                        .__rureal_read_property(&mut self.#ident, object_id, #field_path, false);
                }
            });
        } else {
            let Some(kind) = property.kind.known() else {
                unreachable!("metadata kinds handled above")
            };
            match kind {
                ValueKind::Int32 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_i32(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::UInt32 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_u32(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::Float => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_f32(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::Double => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_f64(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::Bool => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_bool(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::UInt8 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_u8(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::Int16 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_i16(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::UInt16 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_u16(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::Int64 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_i64(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::UInt64 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_u64(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::Int8 => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_i8(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::String => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::script::structure::get_string(
                            object_id, property_name, #field_name,
                        );
                    });
                }
                ValueKind::Name => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::FName::new(
                            ::rureal::core::script::structure::get_name(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::Text => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::FText::from_wire(
                            &::rureal::core::script::structure::get_text(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::Utf8String => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::FUtf8String::new(
                            ::rureal::core::script::structure::get_string(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::FieldPath => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::FFieldPath::new(
                            ::rureal::core::script::structure::get_string(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::Object => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::UObj::from_id(
                            ::rureal::core::script::structure::get_object(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::WeakObject => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::WeakObjectPtr::from_id(
                            ::rureal::core::script::structure::get_object(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::LazyObject => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::LazyObjectPtr::from_id(
                            ::rureal::core::script::structure::get_object(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::Interface => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::core::UInterface::from_id(
                            ::rureal::core::script::structure::get_object(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::Class => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::SubclassOf::from_id(
                            ::rureal::core::script::structure::get_object(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::SoftObject => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::SoftObjectPtr::new(
                            ::rureal::core::script::structure::get_soft_path(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::SoftClass => {
                    sync_from.push(quote! {
                        self.#ident = ::rureal::SoftClassPtr::new(
                            ::rureal::core::script::structure::get_soft_path(
                                object_id, property_name, #field_name,
                            ),
                        );
                    });
                }
                ValueKind::Enum => {
                    let field_type = &property.rust_field_ty;
                    sync_from.push(quote! {
                        if let ::core::option::Option::Some(raw) =
                            ::rureal::core::script::structure::try_get_i32(
                                object_id, property_name, #field_name,
                            )
                            && let ::core::option::Option::Some(value) =
                                <#field_type as ::rureal::core::value::ScriptEnum>::from_i64(
                                    i64::from(raw),
                                )
                        {
                            self.#ident = value;
                        }
                    });
                }
                ValueKind::Struct => {
                    if let Some(rust_type) = &property.rust_type {
                        sync_from.push(quote! {
                            <#rust_type as ::rureal::core::script::StructSync>::sync_from_host(
                                &mut self.#ident,
                                object_id,
                                &::std::format!("{}.{}", property_name, #field_name),
                            );
                        });
                    }
                }
                ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional => {
                    sync_from.push(container_sync_from(&property, field_path.clone(), false));
                }
                ValueKind::Delegate | ValueKind::DelegateSingle => {
                    unreachable!("not a Rust field type")
                }
            }
        }

        if property.kind.is_known(ValueKind::Enum) {
            checked_sync_fields.push(quote! {
                {
                    let ::core::option::Option::Some(raw) =
                        ::rureal::core::script::structure::try_get_i32(
                            object_id, property_name, #field_name,
                        )
                    else {
                        return false;
                    };
                    let ::core::option::Option::Some(value) =
                        <#field_ty as ::rureal::core::value::ScriptEnum>::from_i64(i64::from(raw))
                    else {
                        return false;
                    };
                    self.#ident = value;
                }
            });
        } else {
            let checked = checked_property_read(&property, field_path.clone())
                .expect("checked reads are generated for every field kind");
            checked_sync_fields.push(checked);
        }

        if property.allows_storage_write() {
            encode_fields.push(quote! {
                encoder.field(#field_name, |encoder| encoder.value(&self.#ident))
            });
            if let Some(checked) = checked_property_write(&property, field_path.clone()) {
                checked_sync_writes.push(checked);
            }
        }

        let read = quote! {
            <#field_ty as ::rureal::core::value::RurealValue>::try_read_property(
                object_id,
                &path.with_field(#field_name),
            )
        };
        let read_or_keep_default = quote! {
            if let ::core::option::Option::Some(read) = #read {
                value.#ident = read;
            }
        };
        let contains_script_enum = quote! {
            <#field_ty as ::rureal::core::value::RurealValue>::CONTAINS_SCRIPT_ENUM
        };
        field_enum_checks.push(contains_script_enum.clone());
        checked_mirror_read.push(quote! {
            if #contains_script_enum {
                value.#ident = #read?;
            } else {
                #read_or_keep_default
            }
        });
        mirror_read.push(read_or_keep_default);
    }

    let encode_children = if encode_fields.is_empty() {
        quote! { |_| true }
    } else {
        quote! { |encoder| #(#encode_fields)&&* }
    };

    for field in &mut input.fields {
        field.attrs.retain(|attr| !is_uproperty(attr));
    }

    let field_count = fields.len();
    let struct_name = c_str_lit(&ue_name);
    let struct_meta = script_type_meta_impl(&struct_ident, ValueKind::Struct, &path);
    let name = c_lit(&ue_name);
    let ue_name_lit = syn::LitStr::new(&ue_name, Span::call_site());
    let path_lit = syn::LitStr::new(&path, Span::call_site());
    let path_c = c_lit(&path);
    let path = c_lit(&path);

    let mut struct_metadata = args.metadata.clone();
    struct_metadata.apply_docs(&input.attrs);
    let struct_metadata =
        emit_metadata(&struct_metadata, &mut metadata_counter, &mut metadata_declarations);

    Ok(quote! {
        #input

        #struct_meta

        impl ::rureal::core::script::structure::ScriptStructInfo for #struct_ident {
            const ENGINE_NAME: &'static str = #ue_name_lit;
            const ENGINE_PATH: &'static str = #path_lit;
            const ENGINE_PATH_PTR: *const ::core::ffi::c_char = #path_c;
        }

        impl ::rureal::core::script::StructSync for #struct_ident {
            fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
                #(#sync_from)*
            }

            fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
                #(#checked_sync_fields)*
                true
            }

            fn sync_to_host(&self, object_id: u64, property_name: &str) {
                ::rureal::core::script::dynamic::write_property::<Self>(
                    object_id,
                    property_name,
                    self,
                );
            }

            fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
                #(#checked_sync_writes)*
                true
            }
        }

        impl ::rureal::core::value::RurealValue for #struct_ident {
            const KIND: u32 = ::rureal::sys::SCRIPT_TYPE_STRUCT;
            const CONTAINS_SCRIPT_ENUM: bool = false #(|| #field_enum_checks)*;
            const PROPERTY_READ_SCHEMA: ::rureal::core::value::PropertyReadSchema =
                ::rureal::core::value::PropertyReadSchema::named(Self::KIND, #struct_name);

            fn read_property(
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) -> Self {
                let mut value = <Self as ::core::default::Default>::default();
                #(#mirror_read)*
                value
            }

            fn try_read_property(
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) -> ::core::option::Option<Self> {
                let mut value = <Self as ::core::default::Default>::default();
                #(#checked_mirror_read)*
                ::core::option::Option::Some(value)
            }

            fn write_property(
                &self,
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) {
                if !<Self as ::rureal::core::value::RurealValue>::try_write_property(self, object_id, path) {
                    ::rureal::core::log_warn(&::std::format!(
                        "ReplacePathValue failed for object {}, property {:?}, kind {} ({}); no incremental write attempted",
                        object_id,
                        path.name(),
                        <Self as ::rureal::core::value::RurealValue>::KIND,
                        ::core::any::type_name::<Self>(),
                    ));
                }
            }

            fn encode_property_value(
                &self,
                encoder: &mut ::rureal::core::value::PropertyValueEncoder,
            ) -> bool {
                encoder.node(Self::KIND, #encode_children)
            }
        }

        impl ::rureal::core::value::ToOwnedScriptValue for #struct_ident {
            fn to_owned_script_value(
                &self,
            ) -> ::rureal::core::value::OwnedScriptValue {
                ::rureal::core::value::OwnedScriptValue::default()
            }
        }

        const _: () = {
            #(#type_declarations)*
            #(#metadata_declarations)*

            static __RUREAL_STRUCT_FIELDS: [::rureal::core::script::descriptor::StructFieldDescriptor; #field_count] = [
                #(#fields),*
            ];

            static __RUREAL_STRUCT_DESCRIPTOR: ::rureal::sys::RsScriptStructDescriptor =
                ::rureal::core::script::descriptor::StructDescriptor::new(
                    #name,
                    #path,
                    ::core::mem::size_of::<#struct_ident>() as i32,
                    ::core::mem::align_of::<#struct_ident>() as i32,
                )
                .with_fields(&__RUREAL_STRUCT_FIELDS)
                .with_metadata(#struct_metadata)
                .into_raw();

            ::rureal::script_struct_shard!(__RUREAL_STRUCT_DESCRIPTOR);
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

    fn struct_fixture() -> TokenStream2 {
        emit_ustruct(
            syn::parse_quote! {
                struct FFixture {
                    #[uproperty(name = "Renamed")]
                    items: RsArray<FText>,
                    #[uproperty(struct_path = "/Script/RurealGenerated.Nested")]
                    nested: FNested,
                    #[uproperty]
                    mode: EFixture,
                    local_only: i32,
                }
            },
            syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
        )
        .unwrap()
    }

    #[test]
    fn wide_struct_fields_only_emit_implicit_zero_defaults() {
        for field in [
            quote! { #[uproperty(default = 18_446_744_073_709_551_615u64)] value: u64 },
            quote! { #[uproperty(default = -0)] value: i64 },
            quote! { #[uproperty(default = true)] value: i64 },
        ] {
            let error =
                emit_ustruct(syn::parse_quote!(struct FFixture { #field }), syn::parse_quote!())
                    .unwrap_err();
            assert!(error.to_string().contains("explicit defaults for i64/u64 properties"));
        }

        let tokens = emit_ustruct(
            syn::parse_quote! {
                struct FFixture {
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
    fn struct_registration_does_not_opt_into_raw_copy() {
        let tokens = emit_ustruct(
            syn::parse_quote! {
                #[repr(C)]
                #[derive(Clone, Copy, Default)]
                struct FFixture {
                    #[uproperty]
                    small: u8,
                    #[uproperty]
                    large: i32,
                }
            },
            syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
        )
        .unwrap()
        .to_string();

        assert!(tokens.contains("ScriptStructInfo"));
        assert!(!tokens.contains("ScriptStructBlittable"));
    }

    #[test]
    fn struct_legacy_writes_whole_value_and_checked_writes_each_field() {
        let tokens = struct_fixture().to_string();
        let (_, legacy) = tokens.split_once("fn sync_to_host").unwrap();
        let (legacy, checked) = legacy.split_once("fn try_sync_to_host").unwrap();
        let (checked, value_impl) = checked.split_once("impl").unwrap();
        let (_, void_write) = value_impl.split_once("fn write_property").unwrap();
        let (void_write, _) = void_write.split_once("fn encode_property_value").unwrap();

        assert!(legacy.contains(
            ":: rureal :: core :: script :: dynamic :: write_property :: < Self > (object_id , property_name , self ,)"
        ));
        assert!(!checked.contains("try_write_property :: < Self >"));
        assert!(checked.contains("dynamic :: try_write_property"));
        assert!(checked.contains("StructSync > :: try_sync_to_host"));
        assert!(checked.contains("__rureal_write_property"));
        assert_eq!(checked.matches("return false").count(), 3);
        assert!(void_write.contains(
            "if ! < Self as :: rureal :: core :: value :: RurealValue > :: try_write_property (self , object_id , path)"
        ));
        assert_eq!(tokens.matches("dynamic :: write_property").count(), 1);
        assert_eq!(tokens.matches("dynamic :: try_write_property").count(), 1);
        assert_eq!(tokens.matches(":: try_write_property (").count(), 1);
        assert!(!contains_path_constructor(&tokens));
        assert!(void_write.contains(":: log_warn"));
        for write in [legacy, checked, void_write] {
            assert!(!write.contains("with_field"));
            assert!(!write.contains("structure :: set_"));
        }
        assert!(!legacy.contains("StructSync > ::"));
        assert!(!void_write.contains("StructSync > ::"));
    }

    #[test]
    fn struct_text_fields_use_the_wire_codec() {
        let tokens = emit_ustruct(
            syn::parse_quote! {
                struct FFixture {
                    #[uproperty]
                    title: FText,
                }
            },
            syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
        )
        .unwrap()
        .to_string();
        assert!(tokens.contains("FText :: from_wire"));
        assert!(tokens.contains("structure :: get_text"));
        assert!(tokens.contains("encoder . value (& self . title)"));
        assert!(!tokens.contains("FText :: new"));
    }

    #[test]
    fn struct_encoding_uses_only_reflected_fields_and_preserves_default_reads() {
        let tokens = struct_fixture().to_string();
        assert!(tokens.contains("Default > :: default ()"));
        assert!(tokens.contains("RurealValue > :: try_read_property"));
        assert!(tokens.contains("path . with_field (\"Renamed\")"));
        assert!(tokens.contains("StructSync > :: sync_from_host"));
        assert!(!contains_path_constructor(&tokens));
        assert!(!tokens.contains(". local_only"));
        let (_, encoder) = tokens.split_once("fn encode_property_value").unwrap();
        assert!(encoder.contains("encoder . node (Self :: KIND"));
        for (name, field) in [("Renamed", "items"), ("Nested", "nested"), ("Mode", "mode")] {
            assert!(encoder.contains(&format!(
                "encoder . field (\"{name}\" , | encoder | encoder . value (& self . {field})"
            )));
        }
        assert!(encoder.contains("&&"));
    }

    #[test]
    fn enum_container_and_optional_field_reads_propagate_failure_on_checked_paths() {
        let tokens = emit_ustruct(
            syn::parse_quote! {
                struct FFixture {
                    #[uproperty(name = "Modes")]
                    modes: RsMap<i32, EMode>,
                    #[uproperty(name = "OptionalMode")]
                    optional_mode: Option<EMode>,
                }
            },
            syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
        )
        .unwrap()
        .to_string();
        let (_, sync) = tokens.split_once("fn try_sync_from_host").unwrap();
        let (sync, _) = sync.split_once("fn sync_to_host").unwrap();
        assert!(sync.contains("dynamic :: try_read_property"));
        assert!(sync.contains("property_name , \"Modes\""));
        assert!(sync.contains("property_name , \"OptionalMode\""));
        assert_eq!(sync.matches("return false").count(), 2);
        assert!(!contains_path_constructor(&tokens));

        let (_, read) = tokens.split_once("fn try_read_property").unwrap();
        let (read, _) = read.split_once("fn write_property").unwrap();
        assert!(read.contains("path . with_field (\"Modes\") ,) ?"));
    }

    #[test]
    fn enum_checked_struct_reads_propagate_failure() {
        let tokens = emit_ustruct(
            syn::parse_quote! {
                struct FFixture {
                    #[uproperty(name = "Mode", enum_path = "/Script/RurealGenerated.EMode")]
                    mode: EMode,
                    #[uproperty(name = "Nested", struct_path = "/Script/RurealGenerated.Nested")]
                    nested: FNested,
                }
            },
            syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
        )
        .unwrap()
        .to_string();
        assert!(!contains_path_constructor(&tokens));
        let (_, sync) = tokens.split_once("fn try_sync_from_host").unwrap();
        let (sync, _) = sync.split_once("fn sync_to_host").unwrap();
        assert!(sync.contains("StructSync > :: try_sync_from_host"));
        assert!(sync.contains("structure :: try_get_i32"));
        assert!(sync.contains("ScriptEnum > :: from_i64"));
        assert!(sync.matches("return false").count() >= 3);
    }

    #[test]
    fn struct_encoding_requires_replacement_support_for_writable_fields() {
        for (ty, expected) in [
            (quote!(FFieldPath), "`FFieldPath` does not support whole-property replacement"),
            (
                quote!(RsSet<FText>),
                "`FText` does not support hashing for whole-property replacement",
            ),
            (
                quote!(RsArray<RsSet<Option<FText>>>),
                "`FText` does not support hashing for whole-property replacement",
            ),
        ] {
            let error = emit_ustruct(
                syn::parse_quote!(struct FFixture { #[uproperty] value: #ty }),
                syn::parse_quote!(),
            )
            .unwrap_err();
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn struct_encoding_omits_only_storage_write_restricted_fields() {
        let tokens = emit_ustruct(
            syn::parse_quote! {
                struct FFixture {
                    #[uproperty(blueprint_read_only, name = "ReadOnly")]
                    read_only: FFieldPath,
                    #[uproperty(meta(BlueprintSetter = "WriteField"))]
                    accessor: RsSet<FText>,
                    #[uproperty]
                    writable: i32,
                }
            },
            syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
        )
        .unwrap()
        .to_string();
        let (_, sync) = tokens.split_once("fn sync_from_host").unwrap();
        let (sync, _) = sync.split_once("fn sync_to_host").unwrap();
        let (_, read) = tokens.split_once("fn read_property").unwrap();
        let (read, _) = read.split_once("fn write_property").unwrap();
        let (_, encoder) = tokens.split_once("fn encode_property_value").unwrap();
        let (encoder, descriptors) = encoder
            .split_once(":: rureal :: core :: script :: descriptor :: StructFieldDescriptor")
            .unwrap();
        for (name, field) in [("ReadOnly", "read_only"), ("Accessor", "accessor")] {
            assert!(sync.contains(&format!("self . {field} =")));
            assert!(read.contains(&format!("path . with_field (\"{name}\")")));
            assert!(descriptors.contains(&format!("c\"{name}\"")));
            assert!(!encoder.contains(&format!("\"{name}\"")));
        }
        assert!(tokens.contains("c\"WriteField\""));
        assert!(encoder.contains("encoder . field (\"Writable\""));
        assert_eq!(encoder.matches("encoder . field (").count(), 1);
        assert!(!contains_path_constructor(&tokens));
    }

    #[test]
    fn struct_with_no_writable_fields_encodes_an_empty_node() {
        for field in
            [quote! { local_only: i32 }, quote! { #[uproperty(blueprint_read_only)] value: i32 }]
        {
            let tokens = emit_ustruct(
                syn::parse_quote!(struct FFixture { #field }),
                syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
            )
            .unwrap()
            .to_string();
            assert!(tokens.contains("encoder . node (Self :: KIND , | _ | true)"));
        }
    }

    #[test]
    fn all_field_kinds_generate_checked_struct_reads_and_writes() {
        let tokens = emit_ustruct(
            syn::parse_quote! {
                struct FFixture {
                    #[uproperty]
                    scalar: i32,
                    #[uproperty]
                    text: String,
                    #[uproperty]
                    name: FName,
                    #[uproperty]
                    rich: FText,
                    #[uproperty]
                    utf8: FUtf8String,
                    #[uproperty(blueprint_read_only)]
                    field_path: FFieldPath,
                    #[uproperty]
                    object: UObj,
                    #[uproperty]
                    weak: WeakObjectPtr,
                    #[uproperty]
                    lazy: LazyObjectPtr,
                    #[uproperty]
                    interface: UInterface,
                    #[uproperty]
                    class: SubclassOf,
                    #[uproperty(blueprint_read_only)]
                    soft: SoftObjectPtr,
                    #[uproperty(blueprint_read_only)]
                    soft_class: SoftClassPtr,
                    #[uproperty(name = "Mode", enum_path = "/Script/RurealGenerated.EMode")]
                    mode: EMode,
                    #[uproperty(name = "Items")]
                    items: RsArray<FText>,
                    #[uproperty]
                    optional: Option<i32>,
                    #[uproperty(struct_path = "/Script/RurealGenerated.Nested")]
                    nested: FNested,
                    #[uproperty]
                    metadata: FKey,
                }
            },
            syn::parse_quote!(path = "/Script/RurealGenerated.FFixture"),
        )
        .unwrap()
        .to_string();
        assert!(!contains_path_constructor(&tokens));

        let (_, sync) = tokens.split_once("fn try_sync_from_host").unwrap();
        let (read, writes) = sync.split_once("fn sync_to_host").unwrap();
        assert!(!read.contains("structure :: get_"));
        assert!(!read.contains("dynamic :: read_property"));
        assert!(!read.contains("CONTAINS_SCRIPT_ENUM"));
        assert!(read.contains("try_read_property"));
        assert!(read.contains("FText :: try_from_wire"));
        assert!(read.contains("FUtf8String :: new"));
        assert!(read.contains("SubclassOf :: from_id"));
        assert!(read.contains("SoftObjectPtr :: new"));
        assert!(read.contains("SoftClassPtr :: new"));
        assert!(read.contains("__rureal_read_property"));
        assert!(read.contains("structure :: try_get_i32"));
        assert!(read.contains("StructSync > :: try_sync_from_host"));
        assert!(read.contains("return false"));

        let (_, writes) = writes.split_once("fn try_sync_to_host").unwrap();
        let (writes, _) = writes.split_once("impl").unwrap();
        assert!(!writes.contains("structure :: set_"));
        assert!(!writes.contains(":: write_property"));
        assert!(writes.contains("try_write_property"));
        assert!(writes.contains("try_to_wire"));
        assert!(writes.contains("__rureal_write_property"));
        assert!(writes.contains("StructSync > :: try_sync_to_host"));
        assert!(!writes.contains("self . field_path"));
        assert!(!writes.contains("self . soft"));
        assert!(!writes.contains("self . soft_class"));
        assert_eq!(writes.matches("return false").count(), 16);
    }

    #[test]
    fn enum_encoder_uses_the_owned_enum_bits_leaf() {
        let tokens = emit_uenum(
            syn::parse_quote!(
                enum EFixture {
                    Zero,
                    High = 255,
                }
            ),
            syn::parse_quote!(path = "/Script/RurealGenerated.EFixture"),
        )
        .unwrap()
        .to_string();
        assert!(tokens.contains("encoder . leaf (:: rureal :: core :: value :: ToOwnedScriptValue :: to_owned_script_value (self))"));
        assert!(tokens.contains("number_bits (:: rureal :: sys :: SCRIPT_TYPE_ENUM"));
        assert!(tokens.contains("\"Zero\""));
        assert!(tokens.contains("\"High\""));
        assert!(!tokens.contains("EFixture ::"));
    }
}
