//! 描述符与跳板的生成。

use crate::metadata::{Metadata, emit_metadata};
use crate::prelude::*;
use crate::types::{TypeInfo, ValueKind, kind_const, return_type_info, type_info};
use crate::util::{c_lit, is_self_type, pascal_case, pascal_case_from_type};

/// 为单个属性或结构体字段生成静态类型树，并返回其根节点的标识符。
pub(crate) fn emit_type_tree(
    info: &TypeInfo,
    counter: &mut usize,
    declarations: &mut Vec<TokenStream2>,
) -> Ident {
    let inner = info.inner.as_ref().map(|inner| emit_type_tree(inner, counter, declarations));
    let key = info.key.as_ref().map(|key| emit_type_tree(key, counter, declarations));

    let ident = format_ident!("__RUREAL_TYPE_TREE_{}", *counter);
    *counter += 1;

    let kind = kind_const(info.kind);
    let type_path = match &info.type_path {
        Some(path) => c_lit(path),
        None => quote! { ::core::ptr::null() },
    };
    let inner = match inner {
        Some(inner) => quote! { &#inner },
        None => quote! { ::core::ptr::null() },
    };
    let key = match key {
        Some(key) => quote! { &#key },
        None => quote! { ::core::ptr::null() },
    };

    declarations.push(quote! {
        static #ident: ::rureal::sys::RsScriptTypeDescriptor =
            ::rureal::sys::RsScriptTypeDescriptor {
                kind: #kind,
                pad: 0,
                type_path: #type_path,
                inner: #inner,
                key: #key,
            };
    });

    ident
}

pub(crate) struct SignatureDescriptor {
    pub(crate) declarations: TokenStream2,
    pub(crate) initializer: TokenStream2,
    pub(crate) params: Ident,
    pub(crate) param_count: usize,
}

/// 扁平参数描述符使用的类型路径 token。
///
/// 结构体参数从 `#[ustruct]` 元数据获取其路径，因此描述符始终指向已注册的
/// 脚本结构体，而非推测出的引擎模块。
fn descriptor_type_path(info: &TypeInfo) -> TokenStream2 {
    if info.kind == ValueKind::Struct
        && let Some(rust_type) = &info.rust_type
    {
        return quote! {
            <#rust_type as ::rureal::core::script::structure::ScriptStructInfo>::ENGINE_PATH_PTR
        };
    }

    match &info.type_path {
        Some(path) => c_lit(path),
        None => quote! { ::core::ptr::null() },
    }
}

pub(crate) fn signature_descriptor(
    method: &syn::TraitItemFn,
    ue_name: &str,
    flags: u32,
) -> syn::Result<SignatureDescriptor> {
    let mut param_descriptors = Vec::new();
    for input in &method.sig.inputs {
        let FnArg::Typed(pat_type) = input else {
            continue;
        };

        let info = type_info(&pat_type.ty, None)?;
        if matches!(
            info.kind,
            ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional
        ) {
            return Err(syn::Error::new(
                pat_type.ty.span(),
                "interface/delegate parameters support scalars, strings, objects, enums and registration-backed structs only",
            ));
        }
        let descriptor_name = c_lit(&pascal_case_from_type(&pat_type.pat));
        let kind = kind_const(info.kind);
        let type_path = descriptor_type_path(&info);
        let param_flags = if info.is_mutable_reference {
            quote! { ::rureal::sys::SCRIPT_PARAM_OUT | ::rureal::sys::SCRIPT_PARAM_REFERENCE }
        } else if info.is_reference {
            quote! { ::rureal::sys::SCRIPT_PARAM_CONST }
        } else {
            quote! { 0 }
        };

        param_descriptors.push(quote! {
            ::rureal::sys::RsScriptParamDescriptor {
                name: #descriptor_name,
                kind: #kind,
                flags: #param_flags,
                type_path: #type_path,
                type_tree: ::core::ptr::null(),
                metadata: ::core::ptr::null(),
                metadata_count: 0,
            }
        });
    }

    if let Some(info) = return_type_info(&method.sig.output)? {
        if matches!(
            info.kind,
            ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional
        ) {
            return Err(syn::Error::new(
                method.sig.output.span(),
                "interface/delegate return values support scalars, strings, objects, enums and registration-backed structs only",
            ));
        }
        let descriptor_name = c_lit("ReturnValue");
        let kind = kind_const(info.kind);
        let type_path = descriptor_type_path(&info);
        param_descriptors.push(quote! {
            ::rureal::sys::RsScriptParamDescriptor {
                name: #descriptor_name,
                kind: #kind,
                flags: 2,
                type_path: #type_path,
                type_tree: ::core::ptr::null(),
                metadata: ::core::ptr::null(),
                metadata_count: 0,
            }
        });
    }

    let upper = ue_name.to_uppercase();
    let params_ident = format_ident!("__RUREAL_INTERFACE_PARAMS_{}", upper);
    let param_count = param_descriptors.len();
    let name = c_lit(ue_name);

    let declarations = quote! {
        static #params_ident: [::rureal::sys::RsScriptParamDescriptor; #param_count] = [
            #(#param_descriptors),*
        ];
    };

    let initializer = quote! {
        ::rureal::sys::RsScriptFunctionDescriptor {
            name: #name,
            flags: #flags,
            params: #params_ident.as_ptr(),
            param_count: #param_count as i32,
            invoke: None,
            validate: None,
            metadata: ::core::ptr::null(),
            metadata_count: 0,
        }
    };

    Ok(SignatureDescriptor {
        declarations,
        initializer,
        params: params_ident,
        param_count,
    })
}

/// 附加到脚本函数的可选配置。
pub(crate) struct FunctionOptions<'a> {
    pub(crate) metadata: &'a Metadata,
    pub(crate) defaults: &'a [(String, String)],
    pub(crate) return_class: Option<&'a str>,
    pub(crate) validate_method: Option<&'a syn::ImplItemFn>,
}

pub(crate) fn build_function(
    self_ty: &Type,
    method: &syn::ImplItemFn,
    ue_name: &str,
    flags: u32,
    trait_path: Option<&Path>,
    options: FunctionOptions<'_>,
) -> syn::Result<TokenStream2> {
    let method_name = &method.sig.ident;
    let mut param_descriptors = Vec::new();
    let mut param_reads = Vec::new();
    let mut param_writes = Vec::new();
    let mut call_arguments = Vec::new();
    let mut validate_arguments = Vec::new();

    let mut param_index = 0usize;
    let mut type_declarations = Vec::new();
    let mut type_counter = 0usize;
    for input in &method.sig.inputs {
        let FnArg::Typed(pat_type) = input else {
            continue;
        };

        let Pat::Ident(pattern) = pat_type.pat.as_ref() else {
            return Err(syn::Error::new(
                pat_type.pat.span(),
                "script function parameters must use plain identifiers",
            ));
        };

        if matches!(&*pat_type.ty, Type::Reference(reference) if is_self_type(&reference.elem)) {
            continue;
        }

        let info = type_info(&pat_type.ty, None)?;
        if info.kind == ValueKind::FieldPath {
            return Err(syn::Error::new(
                pat_type.ty.span(),
                "FFieldPath is supported as a property or struct field only",
            ));
        }
        if info.is_mutable_reference
            && !matches!(
                info.kind,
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
                    | ValueKind::Name
                    | ValueKind::Text
                    | ValueKind::Enum
                    | ValueKind::Object
                    | ValueKind::WeakObject
                    | ValueKind::LazyObject
                    | ValueKind::Interface
                    | ValueKind::Class
                    | ValueKind::SoftObject
                    | ValueKind::SoftClass
                    | ValueKind::Struct
                    | ValueKind::Array
                    | ValueKind::Map
                    | ValueKind::Set
                    | ValueKind::Optional
            )
        {
            return Err(syn::Error::new(
                pat_type.ty.span(),
                "mutable reference parameters support scalar, enum, struct and array types only",
            ));
        }

        let param_name = pascal_case(&pattern.ident);
        let descriptor_name = c_lit(&param_name);
        let kind = kind_const(info.kind);
        let type_path = descriptor_type_path(&info);
        let type_tree = if matches!(
            info.kind,
            ValueKind::Array | ValueKind::Map | ValueKind::Set | ValueKind::Optional
        ) {
            let root = emit_type_tree(&info, &mut type_counter, &mut type_declarations);
            quote! { &#root }
        } else {
            quote! { ::core::ptr::null() }
        };
        let param_flags = if info.is_mutable_reference {
            quote! { ::rureal::sys::SCRIPT_PARAM_OUT | ::rureal::sys::SCRIPT_PARAM_REFERENCE }
        } else if info.is_reference {
            quote! { ::rureal::sys::SCRIPT_PARAM_CONST }
        } else {
            quote! { 0 }
        };

        param_descriptors.push(quote! {
            ::rureal::sys::RsScriptParamDescriptor {
                name: #descriptor_name,
                kind: #kind,
                flags: #param_flags,
                type_path: #type_path,
                type_tree: #type_tree,
                metadata: ::core::ptr::null(),
                metadata_count: 0,
            }
        });

        let local = format_ident!("__rureal_arg_{}", param_index);
        param_reads.push(param_read(&local, &info, param_index));
        if info.is_mutable_reference {
            param_writes.push(param_write(&local, &info, param_index));
        }
        call_arguments.push(arg_expression(&local, &info));
        validate_arguments.push(arg_expression_for_validation(&local, &info));
        param_index += 1;
    }

    let return_info = return_type_info(&method.sig.output)?;
    if options.return_class.is_some()
        && !return_info.as_ref().is_some_and(|info| {
            matches!(
                info.kind,
                ValueKind::Object
                    | ValueKind::Class
                    | ValueKind::Interface
                    | ValueKind::SoftObject
                    | ValueKind::SoftClass
            )
        })
    {
        return Err(syn::Error::new(
            method.sig.output.span(),
            "#[ufunction(returns = \"...\")] requires an object, class, interface or soft reference return value",
        ));
    }
    if let Some(info) = &return_info
        && info.kind == ValueKind::FieldPath
    {
        return Err(syn::Error::new(
            method.sig.output.span(),
            "FFieldPath is supported as a property or struct field only",
        ));
    }
    if let Some(info) = &return_info {
        let descriptor_name = c_lit("ReturnValue");
        let kind = kind_const(info.kind);
        let type_path = match options.return_class {
            Some(path) => c_lit(path),
            None => descriptor_type_path(info),
        };
        let type_tree = if info.kind == ValueKind::Optional {
            let root = emit_type_tree(info, &mut type_counter, &mut type_declarations);
            quote! { &#root }
        } else {
            quote! { ::core::ptr::null() }
        };
        param_descriptors.push(quote! {
            ::rureal::sys::RsScriptParamDescriptor {
                name: #descriptor_name,
                kind: #kind,
                flags: 2,
                type_path: #type_path,
                type_tree: #type_tree,
                metadata: ::core::ptr::null(),
                metadata_count: 0,
            }
        });
    }

    let upper_name = method_name.to_string().to_uppercase();
    let descriptor_params = format_ident!("__RUREAL_PARAMS_{}", upper_name);
    let descriptor_function = format_ident!("__RUREAL_FUNCTION_{}", upper_name);
    let invoke_function = format_ident!("__rureal_invoke_{}", method_name);
    let param_count = param_descriptors.len();
    let ue_name_lit = c_lit(ue_name);
    let flags_value = flags;
    let has_receiver = method.sig.receiver().is_some();

    let call = match trait_path {
        Some(path) => quote! { <#self_ty as #path>::#method_name(value, #(#call_arguments),*) },
        None if has_receiver => quote! { value.#method_name(#(#call_arguments),*) },
        None => quote! { <#self_ty>::#method_name(#(#call_arguments),*) },
    };

    let write_return = match &return_info {
        Some(info) => write_return_value(info),
        None => quote! {},
    };

    let mut metadata = options.metadata.clone();
    for (name, value) in options.defaults {
        metadata.push(&format!("CPP_Default_{name}"), value.clone());
    }
    metadata.apply_docs(&method.attrs);
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let (metadata_ptr, metadata_count) =
        emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

    let (validate_tokens, validate_binding) = match options.validate_method {
        Some(validate) => {
            let validate_name = &validate.sig.ident;
            let validate_invoke = format_ident!("__rureal_validate_{}", method_name);
            let reads = param_reads.clone();
            let arguments = validate_arguments.clone();
            let tokens = quote! {
                unsafe extern "C" fn #validate_invoke(
                    object_id: u64,
                    context: *const ::rureal::sys::RsScriptCallContext,
                ) -> i32 {
                    match ::rureal::core::guard_invoke(|| {
                        let _call_guard = ::rureal::core::CallGuard::enter();
                        #(#reads)*
                        let accepted = ::rureal::core::instance::with::<#self_ty, _>(
                            object_id,
                            |value| {
                                <#self_ty as ::rureal::core::script::ScriptClass>::sync_from_host(
                                    value,
                                    object_id,
                                );
                                value.#validate_name(#(#arguments),*)
                            },
                        )
                        .unwrap_or(false);
                        if accepted { 0 } else { 1 }
                    }) {
                        Some(code) => code,
                        None => ::rureal::sys::RESULT_PANIC,
                    }
                }
            };
            (tokens, quote! { Some(#validate_invoke) })
        }
        None => (quote! {}, quote! { ::core::option::Option::None }),
    };

    let body = if has_receiver {
        quote! {
            let outcome = ::rureal::core::instance::with::<#self_ty, _>(object_id, |value| {
                <#self_ty as ::rureal::core::script::ScriptClass>::sync_from_host(value, object_id);
                let result = #call;
                <#self_ty as ::rureal::core::script::ScriptClass>::sync_to_host(value, object_id);
                result
            });
        }
    } else {
        quote! {
            let outcome = ::rureal::core::guard_invoke(|| #call);
        }
    };

    Ok(quote! {
            const _: () = {
                #(#type_declarations)*
                #validate_tokens
                #(#metadata_declarations)*

                static #descriptor_params: [::rureal::sys::RsScriptParamDescriptor; #param_count] = [
                #(#param_descriptors),*
            ];

            unsafe extern "C" fn #invoke_function(
                object_id: u64,
                context: *const ::rureal::sys::RsScriptCallContext,
            ) -> i32 {
                match ::rureal::core::guard_invoke(|| {
                    let _call_guard = ::rureal::core::CallGuard::enter();
                    #(#param_reads)*
                    #body
                    if let Some(result) = outcome {
                        let _ = result;
                        #(#param_writes)*
                        #write_return
                    }
                }) {
                    Some(()) => ::rureal::sys::RESULT_OK,
                    None => ::rureal::sys::RESULT_PANIC,
                }
            }

            static #descriptor_function: ::rureal::sys::RsScriptFunctionDescriptor =
                ::rureal::sys::RsScriptFunctionDescriptor {
                    name: #ue_name_lit,
                    flags: #flags_value,
                    params: #descriptor_params.as_ptr(),
                    param_count: #param_count as i32,
                    invoke: Some(#invoke_function),
                    validate: #validate_binding,
                    metadata: #metadata_ptr,
                    metadata_count: #metadata_count as i32,
                };

            ::rureal::script_function_shard!(
                <#self_ty as ::rureal::core::script::ScriptClass>::NAME,
                #descriptor_function
            );
        };
    })
}

pub(crate) fn param_read(local: &Ident, info: &TypeInfo, index: usize) -> TokenStream2 {
    let mutability = if info.is_mutable_reference {
        quote! { mut }
    } else {
        quote! {}
    };

    match info.kind {
        ValueKind::Int32 => quote! {
            let #mutability #local: i32 = unsafe { ::rureal::core::script::param::read_i32(context, #index) };
        },
        ValueKind::Float => quote! {
            let #mutability #local: f32 = unsafe { ::rureal::core::script::param::read_f32(context, #index) };
        },
        ValueKind::Double => quote! {
            let #mutability #local: f64 = unsafe { ::rureal::core::script::param::read_f64(context, #index) };
        },
        ValueKind::Bool => quote! {
            let #mutability #local: bool = unsafe { ::rureal::core::script::param::read_bool(context, #index) };
        },
        ValueKind::UInt8 => quote! {
            let #mutability #local: u8 = unsafe { ::rureal::core::script::param::read_u8(context, #index) };
        },
        ValueKind::Int16 => quote! {
            let #mutability #local: i16 = unsafe { ::rureal::core::script::param::read_i16(context, #index) };
        },
        ValueKind::UInt16 => quote! {
            let #mutability #local: u16 = unsafe { ::rureal::core::script::param::read_u16(context, #index) };
        },
        ValueKind::Int64 => quote! {
            let #mutability #local: i64 = unsafe { ::rureal::core::script::param::read_i64(context, #index) };
        },
        ValueKind::UInt64 => quote! {
            let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_u64(context, #index) };
        },
        ValueKind::Int8 => quote! {
            let #mutability #local: i8 = unsafe { ::rureal::core::script::param::read_i8(context, #index) };
        },
        ValueKind::String => quote! {
            let #local: String = unsafe { ::rureal::core::script::param::read_string(context, #index) };
        },
        ValueKind::Name => quote! {
            let #mutability #local: ::rureal::FName = ::rureal::FName::new(
                unsafe { ::rureal::core::script::param::read_name(context, #index) },
            );
        },
        ValueKind::Text => quote! {
            let #mutability #local: ::rureal::FText = ::rureal::FText::new(
                unsafe { ::rureal::core::script::param::read_text(context, #index) },
            );
        },
        ValueKind::Utf8String => quote! {
            let #mutability #local: ::rureal::FUtf8String = ::rureal::FUtf8String::new(
                unsafe { ::rureal::core::script::param::read_utf8_string(context, #index) },
            );
        },
        ValueKind::Object => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index) };
                let #mutability #local = ::rureal::core::UObj::<#inner>::from_id(#local);
            }
        }
        ValueKind::Interface => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index) };
                let #mutability #local = ::rureal::core::UInterface::<#inner>::from_id(#local);
            }
        }
        ValueKind::WeakObject => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index) };
                let #mutability #local = ::rureal::WeakObjectPtr::<#inner>::from_id(#local);
            }
        }
        ValueKind::LazyObject => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index) };
                let #mutability #local = ::rureal::LazyObjectPtr::<#inner>::from_id(#local);
            }
        }
        ValueKind::Class => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index) };
                let #local = ::rureal::SubclassOf::<#inner>::from_id(#local);
            }
        }
        ValueKind::SoftObject => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: ::rureal::SoftObjectPtr<#inner> = ::rureal::SoftObjectPtr::new(
                    unsafe { ::rureal::core::script::param::read_soft_path(context, #index) },
                );
            }
        }
        ValueKind::SoftClass => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: ::rureal::SoftClassPtr<#inner> = ::rureal::SoftClassPtr::new(
                    unsafe { ::rureal::core::script::param::read_soft_path(context, #index) },
                );
            }
        }
        ValueKind::Enum => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            if info.is_mutable_reference {
                quote! {
                    let #mutability #local: #rust_type =
                        <#rust_type as ::rureal::core::value::ScriptEnum>::from_i64(i64::from(
                            unsafe { ::rureal::core::script::param::read_i32(context, #index) },
                        ))
                        .unwrap_or_else(::rureal::core::value::ScriptEnum::default_value);
                }
            } else {
                quote! {
                    let #local: i32 = unsafe { ::rureal::core::script::param::read_i32(context, #index) };
                    let #local: #rust_type =
                        <#rust_type as ::rureal::core::value::ScriptEnum>::from_i64(i64::from(#local))
                            .unwrap_or_else(::rureal::core::value::ScriptEnum::default_value);
                }
            }
        }
        ValueKind::Struct => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: #rust_type =
                    match unsafe { ::rureal::core::script::param::read_value::<#rust_type>(context, #index) } {
                        ::core::option::Option::Some(value) => value,
                        ::core::option::Option::None => return,
                    };
            }
        }
        ValueKind::Array => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: #rust_type =
                    unsafe {
                        <#rust_type as ::rureal::core::script::param::ParamArray>::read_param_array(
                            context,
                            #index,
                        )
                    };
            }
        }
        ValueKind::Map => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: #rust_type =
                    unsafe {
                        <#rust_type as ::rureal::core::script::param::ParamMap>::read_param_map(
                            context,
                            #index,
                        )
                    };
            }
        }
        ValueKind::Set => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                let #mutability #local: #rust_type =
                    unsafe {
                        <#rust_type as ::rureal::core::script::param::ParamSet>::read_param_set(
                            context,
                            #index,
                        )
                    };
            }
        }
        ValueKind::Optional => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            let inner = info
                .inner
                .as_deref()
                .map_or_else(|| quote! { () }, |inner| optional_inner_expression(inner, index));
            quote! {
                let #mutability #local: ::core::option::Option<#rust_type> =
                    if unsafe { ::rureal::core::script::param::is_param_optional_set(context, #index) } {
                        ::core::option::Option::Some(#inner)
                    } else {
                        ::core::option::Option::None
                    };
            }
        }
        ValueKind::FieldPath => quote! {},
    }
}

fn optional_inner_expression(info: &TypeInfo, index: usize) -> TokenStream2 {
    match info.kind {
        ValueKind::Int32 => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_i32(context, #index) } }
        }
        ValueKind::Float => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_f32(context, #index) } }
        }
        ValueKind::Double => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_f64(context, #index) } }
        }
        ValueKind::Bool => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_bool(context, #index) } }
        }
        ValueKind::UInt8 => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_u8(context, #index) } }
        }
        ValueKind::Int16 => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_i16(context, #index) } }
        }
        ValueKind::UInt16 => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_u16(context, #index) } }
        }
        ValueKind::Int64 => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_i64(context, #index) } }
        }
        ValueKind::UInt64 => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_u64(context, #index) } }
        }
        ValueKind::Int8 => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_i8(context, #index) } }
        }
        ValueKind::String => {
            quote! { unsafe { ::rureal::core::script::param::read_optional_string(context, #index) } }
        }
        ValueKind::Name => quote! {
            ::rureal::FName::new(unsafe { ::rureal::core::script::param::read_optional_string(context, #index) })
        },
        ValueKind::Text => quote! {
            ::rureal::FText::new(unsafe { ::rureal::core::script::param::read_optional_string(context, #index) })
        },
        ValueKind::Utf8String => quote! {
            ::rureal::FUtf8String::new(unsafe { ::rureal::core::script::param::read_optional_string(context, #index) })
        },
        ValueKind::Object => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::UObj::<#inner>::from_id(unsafe {
                    ::rureal::core::script::param::read_optional_object(context, #index)
                })
            }
        }
        ValueKind::Interface => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::UInterface::<#inner>::from_id(unsafe {
                    ::rureal::core::script::param::read_optional_object(context, #index)
                })
            }
        }
        ValueKind::WeakObject => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::WeakObjectPtr::<#inner>::from_id(unsafe {
                    ::rureal::core::script::param::read_optional_object(context, #index)
                })
            }
        }
        ValueKind::LazyObject => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::LazyObjectPtr::<#inner>::from_id(unsafe {
                    ::rureal::core::script::param::read_optional_object(context, #index)
                })
            }
        }
        ValueKind::Class => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::SubclassOf::<#inner>::from_id(unsafe {
                    ::rureal::core::script::param::read_optional_object(context, #index)
                })
            }
        }
        ValueKind::SoftObject => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::SoftObjectPtr::<#inner>::new(unsafe {
                    ::rureal::core::script::param::read_optional_string(context, #index)
                })
            }
        }
        ValueKind::SoftClass => {
            let inner = info
                .object_inner
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::SoftClassPtr::<#inner>::new(unsafe {
                    ::rureal::core::script::param::read_optional_string(context, #index)
                })
            }
        }
        ValueKind::Enum => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                <#rust_type as ::rureal::core::value::ScriptEnum>::from_i64(i64::from(unsafe {
                    ::rureal::core::script::param::read_optional_i32(context, #index)
                }))
                .unwrap_or_else(::rureal::core::value::ScriptEnum::default_value)
            }
        }
        ValueKind::Struct => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                unsafe {
                    ::rureal::core::script::param::read_value::<#rust_type>(context, #index)
                }
                .unwrap_or_default()
            }
        }
        _ => quote! { () },
    }
}

pub(crate) fn arg_expression(local: &Ident, info: &TypeInfo) -> TokenStream2 {
    if info.is_mutable_reference {
        quote! { &mut #local }
    } else if info.is_reference {
        quote! { &#local }
    } else {
        quote! { #local }
    }
}

pub(crate) fn arg_expression_for_validation(local: &Ident, info: &TypeInfo) -> TokenStream2 {
    if info.is_reference {
        quote! { &#local }
    } else {
        quote! { #local }
    }
}

pub(crate) fn param_write(local: &Ident, info: &TypeInfo, index: usize) -> TokenStream2 {
    match info.kind {
        ValueKind::Int32 => quote! {
            unsafe { ::rureal::core::script::param::write_param_i32(context, #index, #local) };
        },
        ValueKind::Float => quote! {
            unsafe { ::rureal::core::script::param::write_param_f32(context, #index, #local) };
        },
        ValueKind::Double => quote! {
            unsafe { ::rureal::core::script::param::write_param_f64(context, #index, #local) };
        },
        ValueKind::Bool => quote! {
            unsafe { ::rureal::core::script::param::write_param_bool(context, #index, #local) };
        },
        ValueKind::UInt8 => quote! {
            unsafe { ::rureal::core::script::param::write_param_u8(context, #index, #local) };
        },
        ValueKind::Int16 => quote! {
            unsafe { ::rureal::core::script::param::write_param_i16(context, #index, #local) };
        },
        ValueKind::UInt16 => quote! {
            unsafe { ::rureal::core::script::param::write_param_u16(context, #index, #local) };
        },
        ValueKind::Int64 => quote! {
            unsafe { ::rureal::core::script::param::write_param_i64(context, #index, #local) };
        },
        ValueKind::UInt64 => quote! {
            unsafe { ::rureal::core::script::param::write_param_u64(context, #index, #local) };
        },
        ValueKind::Int8 => quote! {
            unsafe { ::rureal::core::script::param::write_param_i8(context, #index, #local) };
        },
        ValueKind::Name => quote! {
            unsafe { ::rureal::core::script::param::write_param_name(context, #index, #local.as_str()) };
        },
        ValueKind::Text => quote! {
            unsafe { ::rureal::core::script::param::write_param_text(context, #index, #local.as_str()) };
        },
        ValueKind::Class => quote! {
            unsafe { ::rureal::core::script::param::write_param_object(context, #index, #local.id()) };
        },
        ValueKind::Object | ValueKind::Interface => quote! {
            unsafe { ::rureal::core::script::param::write_param_object(context, #index, #local.id()) };
        },
        ValueKind::WeakObject => quote! {
            unsafe { ::rureal::core::script::param::write_param_object(context, #index, #local.id()) };
        },
        ValueKind::LazyObject => quote! {
            unsafe { ::rureal::core::script::param::write_param_object(context, #index, #local.id()) };
        },
        ValueKind::SoftObject | ValueKind::SoftClass => quote! {
            unsafe { ::rureal::core::script::param::write_param_soft_path(context, #index, #local.as_str()) };
        },
        ValueKind::Enum => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                unsafe {
                    ::rureal::core::script::param::write_param_i32(
                        context,
                        #index,
                        <#rust_type as ::rureal::core::value::ScriptEnum>::as_i64(&#local) as i32,
                    )
                };
            }
        }
        ValueKind::Struct => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                unsafe {
                    ::rureal::core::script::param::write_param_value::<#rust_type>(context, #index, #local)
                };
            }
        }
        ValueKind::Array => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                unsafe {
                    <#rust_type as ::rureal::core::script::param::ParamArray>::write_param_array(
                        &#local,
                        context,
                        #index,
                    );
                }
            }
        }
        ValueKind::Map => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                unsafe {
                    <#rust_type as ::rureal::core::script::param::ParamMap>::write_param_map(
                        &#local,
                        context,
                        #index,
                    );
                }
            }
        }
        ValueKind::Set => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                unsafe {
                    <#rust_type as ::rureal::core::script::param::ParamSet>::write_param_set(
                        &#local,
                        context,
                        #index,
                    );
                }
            }
        }
        ValueKind::Optional => {
            let inner = info.inner.as_deref().map_or_else(
                || quote! {},
                |inner| optional_write_expression(inner, index, quote! { value }),
            );
            quote! {
                match &#local {
                    ::core::option::Option::Some(value) => {
                        #inner
                    }
                    ::core::option::Option::None => {
                        unsafe {
                            let _ = ::rureal::core::script::param::write_param_optional_none(
                                context,
                                #index,
                            );
                        }
                    }
                }
            }
        }
        _ => quote! {},
    }
}

fn optional_write_expression(info: &TypeInfo, index: usize, value: TokenStream2) -> TokenStream2 {
    let kind = kind_const(info.kind);
    match info.kind {
        ValueKind::Int32
        | ValueKind::Float
        | ValueKind::Double
        | ValueKind::Bool
        | ValueKind::UInt8
        | ValueKind::Int16
        | ValueKind::UInt16
        | ValueKind::Int64
        | ValueKind::UInt64
        | ValueKind::Int8 => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_param_optional_number(
                    context,
                    #index,
                    #kind,
                    *#value as f64,
                );
            }
        },
        ValueKind::Enum => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_param_optional_number(
                    context,
                    #index,
                    #kind,
                    <_ as ::rureal::core::value::ScriptEnum>::as_i64(#value) as f64,
                );
            }
        },
        ValueKind::String => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_param_optional_string(
                    context,
                    #index,
                    #value,
                );
            }
        },
        ValueKind::Name
        | ValueKind::Text
        | ValueKind::Utf8String
        | ValueKind::SoftObject
        | ValueKind::SoftClass => {
            quote! {
                unsafe {
                    let _ = ::rureal::core::script::param::write_param_optional_string(
                        context,
                        #index,
                        #value.as_str(),
                    );
                }
            }
        }
        ValueKind::Object | ValueKind::Interface | ValueKind::Class => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_param_optional_object(
                    context,
                    #index,
                    #value.id(),
                );
            }
        },
        ValueKind::WeakObject => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_param_optional_object(
                    context,
                    #index,
                    #value.id(),
                );
            }
        },
        ValueKind::LazyObject => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_param_optional_object(
                    context,
                    #index,
                    #value.id(),
                );
            }
        },
        _ => quote! {},
    }
}

pub(crate) fn write_return_value(info: &TypeInfo) -> TokenStream2 {
    match info.kind {
        ValueKind::Int32 => {
            quote! { unsafe { ::rureal::core::script::param::write_return_i32(context, result as i32) }; }
        }
        ValueKind::Float => {
            quote! { unsafe { ::rureal::core::script::param::write_return_f32(context, result) }; }
        }
        ValueKind::Double => {
            quote! { unsafe { ::rureal::core::script::param::write_return_f64(context, result) }; }
        }
        ValueKind::Bool => {
            quote! { unsafe { ::rureal::core::script::param::write_return_bool(context, result) }; }
        }
        ValueKind::UInt8 => {
            quote! { unsafe { ::rureal::core::script::param::write_return_u8(context, result) }; }
        }
        ValueKind::Int16 => {
            quote! { unsafe { ::rureal::core::script::param::write_return_i16(context, result) }; }
        }
        ValueKind::UInt16 => {
            quote! { unsafe { ::rureal::core::script::param::write_return_u16(context, result) }; }
        }
        ValueKind::Int64 => {
            quote! { unsafe { ::rureal::core::script::param::write_return_i64(context, result) }; }
        }
        ValueKind::UInt64 => {
            quote! { unsafe { ::rureal::core::script::param::write_return_u64(context, result) }; }
        }
        ValueKind::Int8 => {
            quote! { unsafe { ::rureal::core::script::param::write_return_i8(context, result) }; }
        }
        ValueKind::String => {
            quote! { unsafe { ::rureal::core::script::param::write_return_string(context, &result) }; }
        }
        ValueKind::Name => {
            quote! { unsafe { ::rureal::core::script::param::write_return_name(context, result.as_str()) }; }
        }
        ValueKind::Text => {
            quote! { unsafe { ::rureal::core::script::param::write_return_text(context, result.as_str()) }; }
        }
        ValueKind::Utf8String => {
            quote! { unsafe { ::rureal::core::script::param::write_return_utf8_string(context, result.as_str()) }; }
        }
        ValueKind::Object => {
            quote! { unsafe { ::rureal::core::script::param::write_return_object(context, result.id()) }; }
        }
        ValueKind::Interface => {
            quote! { unsafe { ::rureal::core::script::param::write_return_object(context, result.id()) }; }
        }
        ValueKind::WeakObject => {
            quote! { unsafe { ::rureal::core::script::param::write_return_object(context, result.id()) }; }
        }
        ValueKind::LazyObject => {
            quote! { unsafe { ::rureal::core::script::param::write_return_object(context, result.id()) }; }
        }
        ValueKind::Class => {
            quote! { unsafe { ::rureal::core::script::param::write_return_object(context, result.id()) }; }
        }
        ValueKind::SoftObject | ValueKind::SoftClass => {
            quote! { unsafe { ::rureal::core::script::param::write_return_soft_path(context, result.as_str()) }; }
        }
        ValueKind::Enum => {
            quote! { unsafe { ::rureal::core::script::param::write_return_i32(context, result.as_i64() as i32) }; }
        }
        ValueKind::Struct => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! { unsafe { ::rureal::core::script::param::write_return_value::<#rust_type>(context, result) }; }
        }
        ValueKind::Array | ValueKind::Map | ValueKind::Set => quote! {},
        ValueKind::Optional => {
            let inner = info.inner.as_deref().map_or_else(
                || quote! {},
                |inner| optional_return_expression(inner, quote! { value }),
            );
            quote! {
                match result {
                    ::core::option::Option::Some(value) => {
                        #inner
                    }
                    ::core::option::Option::None => {
                        unsafe {
                            let _ = ::rureal::core::script::param::clear_return_optional(context);
                        }
                    }
                }
            }
        }
        ValueKind::FieldPath => quote! {},
    }
}

fn optional_return_expression(info: &TypeInfo, value: TokenStream2) -> TokenStream2 {
    let kind = kind_const(info.kind);
    match info.kind {
        ValueKind::Int32
        | ValueKind::Float
        | ValueKind::Double
        | ValueKind::Bool
        | ValueKind::UInt8
        | ValueKind::Int16
        | ValueKind::UInt16
        | ValueKind::Int64
        | ValueKind::UInt64
        | ValueKind::Int8 => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_return_optional_number(
                    context,
                    #kind,
                    #value as f64,
                );
            }
        },
        ValueKind::Enum => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_return_optional_number(
                    context,
                    #kind,
                    <_ as ::rureal::core::value::ScriptEnum>::as_i64(&#value) as f64,
                );
            }
        },
        ValueKind::String => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_return_optional_string(
                    context,
                    &#value,
                );
            }
        },
        ValueKind::Name
        | ValueKind::Text
        | ValueKind::Utf8String
        | ValueKind::SoftObject
        | ValueKind::SoftClass => {
            quote! {
                unsafe {
                    let _ = ::rureal::core::script::param::write_return_optional_string(
                        context,
                        #value.as_str(),
                    );
                }
            }
        }
        ValueKind::Object | ValueKind::Interface | ValueKind::Class => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_return_optional_object(
                    context,
                    #value.id(),
                );
            }
        },
        ValueKind::WeakObject => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_return_optional_object(
                    context,
                    #value.id(),
                );
            }
        },
        ValueKind::LazyObject => quote! {
            unsafe {
                let _ = ::rureal::core::script::param::write_return_optional_object(
                    context,
                    #value.id(),
                );
            }
        },
        _ => quote! {},
    }
}
