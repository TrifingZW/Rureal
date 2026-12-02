//! `#[udelegate]`、`#[uinterface]`、`#[uenum]` 与 `#[ustruct]` 的展开实现。

use crate::args::TypeArgs;
use crate::emit::{emit_type_tree, signature_descriptor};
use crate::metadata::{Metadata, emit_metadata};
use crate::prelude::*;
use crate::property::{is_uproperty, parse_property};
use crate::types::{ValueKind, kind_const};
use crate::util::{c_lit, expr_to_i64, pascal_case, validate_prefixed_name, validate_type_path};

pub(crate) fn expand_udelegate(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemTrait);
    let args = parse_macro_input!(attributes as TypeArgs);
    let _enum_overrides = crate::types::enum_overrides(&args.enums);
    let trait_name = input.ident.to_string();
    let ue_name = args.name.as_ref().map(syn::LitStr::value).unwrap_or_else(|| trait_name.clone());
    let path = args
        .path
        .as_ref()
        .map(syn::LitStr::value)
        .unwrap_or_else(|| format!("/Script/RurealGenerated.{ue_name}"));
    if let Err(error) = validate_prefixed_name(&ue_name, 'F', input.ident.span())
        .and_then(|()| validate_type_path(&path, &ue_name, input.ident.span()))
    {
        return error.to_compile_error().into();
    }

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

    let signature = match signature_descriptor(methods[0], &trait_name, 0) {
        Ok(signature) => signature,
        Err(error) => return error.to_compile_error().into(),
    };

    let declarations = &signature.declarations;
    let params = &signature.params;
    let param_count = signature.param_count;
    let name = c_lit(&ue_name);
    let path = c_lit(&path);

    let mut metadata = args.metadata.clone();
    metadata.apply_docs(&input.attrs);
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let (metadata_ptr, metadata_count) =
        emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

    quote! {
        #input

        const _: () = {
            #declarations
            #(#metadata_declarations)*

            static __RUREAL_DELEGATE_DESCRIPTOR: ::rureal::sys::RsScriptDelegateDescriptor =
                ::rureal::sys::RsScriptDelegateDescriptor {
                    abi_version: ::rureal::sys::SCRIPT_TYPE_ABI_VERSION,
                    size: ::core::mem::size_of::<::rureal::sys::RsScriptDelegateDescriptor>() as i32,
                    name: #name,
                    path: #path,
                    params: #params.as_ptr(),
                    param_count: #param_count as i32,
                    metadata: #metadata_ptr,
                    metadata_count: #metadata_count as i32,
                };

            ::rureal::script_delegate_shard!(__RUREAL_DELEGATE_DESCRIPTOR);
        };
    }
    .into()
}

pub(crate) fn expand_uinterface(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemTrait);
    let args = parse_macro_input!(attributes as TypeArgs);
    let _enum_overrides = crate::types::enum_overrides(&args.enums);
    let trait_name = input.ident.to_string();
    let ue_name = args.name.as_ref().map(syn::LitStr::value).unwrap_or_else(|| trait_name.clone());
    let path = args
        .path
        .as_ref()
        .map(syn::LitStr::value)
        .unwrap_or_else(|| format!("/Script/RurealGenerated.{ue_name}"));
    if let Err(error) = validate_prefixed_name(&ue_name, 'I', input.ident.span())
        .and_then(|()| validate_type_path(&path, &ue_name, input.ident.span()))
    {
        return error.to_compile_error().into();
    }

    let mut declarations = Vec::new();
    let mut function_initializers = Vec::new();
    for item in &input.items {
        let TraitItem::Fn(method) = item else {
            continue;
        };

        let ue_method = pascal_case(&method.sig.ident);
        match signature_descriptor(method, &ue_method, 1) {
            Ok(signature) => {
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
    let (metadata_ptr, metadata_count) =
        emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

    quote! {
        #input

        const _: () = {
            #(#declarations)*
            #(#metadata_declarations)*

            static __RUREAL_INTERFACE_FUNCTIONS: [::rureal::sys::RsScriptFunctionDescriptor; #function_count] = [
                #(#function_initializers),*
            ];

            static __RUREAL_INTERFACE_DESCRIPTOR: ::rureal::sys::RsScriptInterfaceDescriptor =
                ::rureal::sys::RsScriptInterfaceDescriptor {
                    abi_version: ::rureal::sys::SCRIPT_TYPE_ABI_VERSION,
                    size: ::core::mem::size_of::<::rureal::sys::RsScriptInterfaceDescriptor>() as i32,
                    name: #name,
                    path: #path,
                    functions: __RUREAL_INTERFACE_FUNCTIONS.as_ptr(),
                    function_count: #function_count as i32,
                    flags: #interface_flags,
                    metadata: #metadata_ptr,
                    metadata_count: #metadata_count as i32,
                };

            ::rureal::script_interface_shard!(__RUREAL_INTERFACE_DESCRIPTOR);
        };
    }
    .into()
}

pub(crate) fn expand_uenum(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let mut input = parse_macro_input!(item as ItemEnum);
    let args = parse_macro_input!(attributes as TypeArgs);
    let enum_name = input.ident.to_string();
    let ue_name = args.name.as_ref().map(syn::LitStr::value).unwrap_or_else(|| enum_name.clone());
    let path = args
        .path
        .as_ref()
        .map(syn::LitStr::value)
        .unwrap_or_else(|| format!("/Script/RurealGenerated.{ue_name}"));
    if let Err(error) = validate_prefixed_name(&ue_name, 'E', input.ident.span())
        .and_then(|()| validate_type_path(&path, &ue_name, input.ident.span()))
    {
        return error.to_compile_error().into();
    }

    let mut entries = Vec::new();
    let mut variant_matches = Vec::new();
    let mut default_variant: Option<syn::Ident> = None;
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let mut next_value = 0i64;
    for variant in &input.variants {
        let value = match &variant.discriminant {
            Some((_, expression)) => match expr_to_i64(expression) {
                Ok(value) => value,
                Err(error) => return error.to_compile_error().into(),
            },
            None => next_value,
        };
        next_value = value + 1;

        let variant_ident = &variant.ident;
        if default_variant.is_none() || value == 0 {
            default_variant = Some(variant_ident.clone());
        }
        variant_matches.push(quote! {
            #value => ::core::option::Option::Some(Self::#variant_ident),
        });

        let full_name = format!("{ue_name}::{}", variant.ident);
        let name = c_lit(&full_name);
        let mut variant_metadata = Metadata::default();
        variant_metadata.apply_attributes(&variant.attrs);
        let (metadata_ptr, metadata_count) =
            emit_metadata(&variant_metadata, &mut metadata_counter, &mut metadata_declarations);
        entries.push(quote! {
            ::rureal::sys::RsScriptEnumValueDescriptor {
                name: #name,
                value: #value,
                metadata: #metadata_ptr,
                metadata_count: #metadata_count as i32,
            }
        });
    }

    for variant in &mut input.variants {
        variant.attrs.retain(|attribute| {
            !(attribute.path().is_ident("meta") || attribute.path().is_ident("metadata"))
        });
    }

    let entry_count = entries.len();
    let enum_ident = &input.ident;
    let name = c_lit(&ue_name);
    let path = c_lit(&path);

    let mut metadata = args.metadata.clone();
    metadata.apply_attributes(&input.attrs);
    let (metadata_ptr, metadata_count) =
        emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

    quote! {
        #input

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

            fn read_property(
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) -> Self {
                <Self as ::rureal::core::value::ScriptEnum>::from_i64(
                    ::rureal::core::script::access::get_element_number(
                        object_id,
                        path,
                        0,
                        Self::KIND,
                        ::rureal::core::value::SIDE_VALUE,
                    ) as i64,
                )
                .unwrap_or_else(::rureal::core::value::ScriptEnum::default_value)
            }

            fn write_property(
                &self,
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) {
                let _ = ::rureal::core::script::access::set_element_number(
                    object_id,
                    path,
                    0,
                    Self::KIND,
                    ::rureal::core::value::SIDE_VALUE,
                    <Self as ::rureal::core::value::ScriptEnum>::as_i64(self) as f64,
                );
            }
        }

        impl ::rureal::core::value::ToOwnedScriptValue for #enum_ident {
            fn to_owned_script_value(
                &self,
            ) -> ::rureal::core::value::OwnedScriptValue {
                ::rureal::core::value::OwnedScriptValue::number(
                    ::rureal::sys::SCRIPT_TYPE_ENUM,
                    <Self as ::rureal::core::value::ScriptEnum>::as_i64(self) as f64,
                )
            }
        }

        const _: () = {
            #(#metadata_declarations)*

            static __RUREAL_ENUM_VALUES: [::rureal::sys::RsScriptEnumValueDescriptor; #entry_count] = [
                #(#entries),*
            ];

            static __RUREAL_ENUM_DESCRIPTOR: ::rureal::sys::RsScriptEnumDescriptor =
                ::rureal::sys::RsScriptEnumDescriptor {
                    abi_version: ::rureal::sys::SCRIPT_TYPE_ABI_VERSION,
                    size: ::core::mem::size_of::<::rureal::sys::RsScriptEnumDescriptor>() as i32,
                    name: #name,
                    path: #path,
                    values: __RUREAL_ENUM_VALUES.as_ptr(),
                    value_count: #entry_count as i32,
                    pad: 0,
                    metadata: #metadata_ptr,
                    metadata_count: #metadata_count as i32,
                };

            ::rureal::script_enum_shard!(__RUREAL_ENUM_DESCRIPTOR);
        };
    }
    .into()
}

pub(crate) fn expand_ustruct(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let mut input = parse_macro_input!(item as ItemStruct);
    let args = parse_macro_input!(attributes as TypeArgs);
    let struct_ident = input.ident.clone();
    let ue_name =
        args.name.as_ref().map(syn::LitStr::value).unwrap_or_else(|| struct_ident.to_string());
    let path = args
        .path
        .as_ref()
        .map(syn::LitStr::value)
        .unwrap_or_else(|| format!("/Script/RurealGenerated.{ue_name}"));
    if let Err(error) = validate_prefixed_name(&ue_name, 'F', input.ident.span())
        .and_then(|()| validate_type_path(&path, &ue_name, input.ident.span()))
    {
        return error.to_compile_error().into();
    }

    let mut fields = Vec::new();
    let mut sync_from = Vec::new();
    let mut sync_to = Vec::new();
    let mut mirror_read = Vec::new();
    let mut mirror_write = Vec::new();
    let mut type_declarations = Vec::new();
    let mut type_counter = 0usize;
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let mut blittable = true;
    let mut nested_assertions = Vec::new();
    for field in &input.fields {
        let Some(attribute) = field.attrs.iter().find(|attr| is_uproperty(attr)) else {
            blittable = false;
            continue;
        };

        let property = match parse_property(field, attribute) {
            Ok(property) => property,
            Err(error) => return error.to_compile_error().into(),
        };

        match property.kind {
            ValueKind::Int32
            | ValueKind::Float
            | ValueKind::Double
            | ValueKind::UInt8
            | ValueKind::Object
            | ValueKind::WeakObject
            | ValueKind::LazyObject
            | ValueKind::Interface
            | ValueKind::Class => {}
            ValueKind::Struct => {
                if let Some(rust_type) = &property.rust_type {
                    nested_assertions.push(quote! {
                        const _: () = {
                            fn __rureal_assert_blittable<
                                T: ::rureal::core::script::structure::ScriptStructBlittable,
                            >() {}
                            let _ = __rureal_assert_blittable::<#rust_type>;
                        };
                    });
                } else {
                    blittable = false;
                }
            }
            _ => blittable = false,
        }

        let ident = &property.ident;
        let name = c_lit(&property.ue_name);
        let field_name = syn::LitStr::new(&property.ue_name, Span::call_site());
        let field_ty = &property.rust_field_ty;
        let kind = kind_const(property.kind);
        let flags = property.flags;
        let type_path = match &property.type_path {
            Some(path) => c_lit(path),
            None => quote! { ::core::ptr::null() },
        };
        let type_root = emit_type_tree(&property.info, &mut type_counter, &mut type_declarations);
        let default_value = property.default_number;
        let default_string = match &property.default_string {
            Some(value) => c_lit(value),
            None => quote! { ::core::ptr::null() },
        };
        let (field_metadata, field_metadata_count) =
            emit_metadata(&property.metadata, &mut metadata_counter, &mut metadata_declarations);

        fields.push(quote! {
            ::rureal::sys::RsScriptStructFieldDescriptor {
                name: #name,
                kind: #kind,
                flags: #flags,
                type_path: #type_path,
                offset: ::core::mem::offset_of!(#struct_ident, #ident) as i32,
                pad: 0,
                default_value: #default_value,
                default_string: #default_string,
                type_tree: &#type_root,
                metadata: #field_metadata,
                metadata_count: #field_metadata_count as i32,
            }
        });

        match property.kind {
            ValueKind::Int32 => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_i32(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_i32(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::Float => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_f32(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_f32(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::Double => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_f64(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_f64(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::Bool => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_bool(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_bool(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::UInt8 => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_u8(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_u8(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::Int16 => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_i16(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_i16(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::UInt16 => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_u16(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_u16(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::Int64 => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_i64(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_i64(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::UInt64 => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_u64(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_u64(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::Int8 => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_i8(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_i8(
                        object_id, property_name, #field_name, self.#ident,
                    );
                });
            }
            ValueKind::String => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::core::script::structure::get_string(
                        object_id, property_name, #field_name,
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_string(
                        object_id, property_name, #field_name, &self.#ident,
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_name(
                        object_id, property_name, #field_name, self.#ident.as_str(),
                    );
                });
            }
            ValueKind::Text => {
                sync_from.push(quote! {
                    self.#ident = ::rureal::FText::new(
                        ::rureal::core::script::structure::get_text(
                            object_id, property_name, #field_name,
                        ),
                    );
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_text(
                        object_id, property_name, #field_name, self.#ident.as_str(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_string(
                        object_id, property_name, #field_name, self.#ident.as_str(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_string(
                        object_id, property_name, #field_name, self.#ident.as_str(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_object(
                        object_id, property_name, #field_name, self.#ident.id(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_object(
                        object_id, property_name, #field_name, self.#ident.id(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_object(
                        object_id, property_name, #field_name, self.#ident.id(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_object(
                        object_id, property_name, #field_name, self.#ident.id(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_object(
                        object_id, property_name, #field_name, self.#ident.id(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_soft_path(
                        object_id, property_name, #field_name, self.#ident.as_str(),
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
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_soft_path(
                        object_id, property_name, #field_name, self.#ident.as_str(),
                    );
                });
            }
            ValueKind::Enum => {
                let field_type = &property.rust_field_ty;
                sync_from.push(quote! {
                    self.#ident = <#field_type as ::rureal::core::value::ScriptEnum>::from_i64(
                        i64::from(::rureal::core::script::structure::get_i32(
                            object_id, property_name, #field_name,
                        )),
                    )
                    .unwrap_or_else(::rureal::core::value::ScriptEnum::default_value);
                });
                sync_to.push(quote! {
                    let _ = ::rureal::core::script::structure::set_i32(
                        object_id,
                        property_name,
                        #field_name,
                        self.#ident.as_i64() as i32,
                    );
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
                    sync_to.push(quote! {
                        <#rust_type as ::rureal::core::script::StructSync>::sync_to_host(
                            &self.#ident,
                            object_id,
                            &::std::format!("{}.{}", property_name, #field_name),
                        );
                    });
                }
            }
            ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional => {
                let field_type = &property.rust_field_ty;
                sync_from.push(quote! {
                    self.#ident = <#field_type as ::rureal::core::value::RurealValue>::read_property(
                        object_id,
                        &::rureal::core::value::Path::new(&::std::format!(
                            "{}.{}",
                            property_name,
                            #field_name,
                        )),
                    );
                });
                sync_to.push(quote! {
                    <#field_type as ::rureal::core::value::RurealValue>::write_property(
                        &self.#ident,
                        object_id,
                        &::rureal::core::value::Path::new(&::std::format!(
                            "{}.{}",
                            property_name,
                            #field_name,
                        )),
                    );
                });
            }
        }

        mirror_read.push(quote! {
            value.#ident = <#field_ty as ::rureal::core::value::RurealValue>::read_property(
                object_id,
                &path.with_field(#field_name),
            );
        });
        mirror_write.push(quote! {
            <#field_ty as ::rureal::core::value::RurealValue>::write_property(
                &self.#ident,
                object_id,
                &path.with_field(#field_name),
            );
        });
    }

    let nested_assertions = if blittable {
        nested_assertions
    } else {
        Vec::new()
    };
    let blittable_impl = if blittable {
        quote! {
            impl ::rureal::core::script::structure::ScriptStructBlittable for #struct_ident {}
        }
    } else {
        quote! {}
    };

    for field in &mut input.fields {
        field.attrs.retain(|attr| !is_uproperty(attr));
    }

    let field_count = fields.len();
    let name = c_lit(&ue_name);
    let ue_name_lit = syn::LitStr::new(&ue_name, Span::call_site());
    let path_lit = syn::LitStr::new(&path, Span::call_site());
    let path_c = c_lit(&path);
    let path = c_lit(&path);

    let mut struct_metadata = args.metadata.clone();
    struct_metadata.apply_docs(&input.attrs);
    let (struct_metadata_ptr, struct_metadata_count) =
        emit_metadata(&struct_metadata, &mut metadata_counter, &mut metadata_declarations);

    quote! {
        #input

        impl ::rureal::core::script::structure::ScriptStructInfo for #struct_ident {
            const ENGINE_NAME: &'static str = #ue_name_lit;
            const ENGINE_PATH: &'static str = #path_lit;
            const ENGINE_PATH_PTR: *const ::core::ffi::c_char = #path_c;
        }

        #(#nested_assertions)*

        #blittable_impl

        impl ::rureal::core::script::StructSync for #struct_ident {
            fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
                #(#sync_from)*
            }

            fn sync_to_host(&self, object_id: u64, property_name: &str) {
                #(#sync_to)*
            }
        }

        impl ::rureal::core::value::RurealValue for #struct_ident {
            const KIND: u32 = ::rureal::sys::SCRIPT_TYPE_STRUCT;

            fn read_property(
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) -> Self {
                let mut value = <Self as ::core::default::Default>::default();
                #(#mirror_read)*
                value
            }

            fn write_property(
                &self,
                object_id: u64,
                path: &::rureal::core::value::Path,
            ) {
                #(#mirror_write)*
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

            static __RUREAL_STRUCT_FIELDS: [::rureal::sys::RsScriptStructFieldDescriptor; #field_count] = [
                #(#fields),*
            ];

            static __RUREAL_STRUCT_DESCRIPTOR: ::rureal::sys::RsScriptStructDescriptor =
                ::rureal::sys::RsScriptStructDescriptor {
                    abi_version: ::rureal::sys::SCRIPT_TYPE_ABI_VERSION,
                    size: ::core::mem::size_of::<::rureal::sys::RsScriptStructDescriptor>() as i32,
                    name: #name,
                    path: #path,
                    struct_size: ::core::mem::size_of::<#struct_ident>() as i32,
                    struct_align: ::core::mem::align_of::<#struct_ident>() as i32,
                    fields: __RUREAL_STRUCT_FIELDS.as_ptr(),
                    field_count: #field_count as i32,
                    pad: 0,
                    metadata: #struct_metadata_ptr,
                    metadata_count: #struct_metadata_count as i32,
                };

            ::rureal::script_struct_shard!(__RUREAL_STRUCT_DESCRIPTOR);
        };
    }
    .into()
}
