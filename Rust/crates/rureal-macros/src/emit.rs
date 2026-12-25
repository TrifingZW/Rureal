//! 描述符与跳板的生成。

use crate::metadata::{Metadata, emit_metadata};
use crate::prelude::*;
use crate::types::{
    TypeInfo, TypeRef, ValueKind, kind_const, return_type_info, type_info, validate_optional_slot,
};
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

    let kind = kind_const(&info.kind);
    let type_path = match &info.type_path {
        Some(path) => path.ptr_tokens(),
        None => quote! { ::core::ptr::null() },
    };
    let inner = inner.map(|inner| {
        quote! { .with_inner(::core::option::Option::Some(&#inner)) }
    });
    let key = key.map(|key| {
        quote! { .with_key(::core::option::Option::Some(&#key)) }
    });

    declarations.push(quote! {
        static #ident: ::rureal::core::script::descriptor::TypeDescriptor =
            ::rureal::core::script::descriptor::TypeDescriptor::new(#kind, #type_path)
                #inner
                #key;
    });

    ident
}

pub(crate) struct SignatureDescriptor {
    pub(crate) declarations: TokenStream2,
    pub(crate) initializer: TokenStream2,
    pub(crate) params: Ident,
}

/// 扁平参数描述符使用的类型路径 token。
///
/// 命名类型的路径来自 `ScriptTypeMeta`，显式属性路径保持字面量。
fn descriptor_type_path(info: &TypeInfo) -> TokenStream2 {
    match &info.type_path {
        Some(path) => path.ptr_tokens(),
        None => quote! { ::core::ptr::null() },
    }
}

pub(crate) fn signature_descriptor(
    method: &syn::TraitItemFn,
    ue_name: &str,
    flags: u32,
) -> syn::Result<SignatureDescriptor> {
    rureal_sys::syntax::signature(&method.sig, true)?;
    let mut param_descriptors = Vec::new();
    for input in &method.sig.inputs {
        let FnArg::Typed(pat_type) = input else {
            continue;
        };

        let info = type_info(&pat_type.ty, None)?;
        if !info.kind.is_flat_signature_slot() {
            return Err(syn::Error::new(
                pat_type.ty.span(),
                "interface/delegate parameters support scalars, strings, objects, enums and registration-backed structs only",
            ));
        }
        let descriptor_name = c_lit(&pascal_case_from_type(&pat_type.pat));
        let kind = kind_const(&info.kind);
        let type_path = descriptor_type_path(&info);
        let direction = if info.is_mutable_reference {
            quote! { ::rureal::core::script::descriptor::ParamDirection::InOut }
        } else if info.is_reference {
            quote! { ::rureal::core::script::descriptor::ParamDirection::ConstRef }
        } else {
            quote! { ::rureal::core::script::descriptor::ParamDirection::In }
        };

        param_descriptors.push(quote! {
            ::rureal::core::script::descriptor::ParamDescriptor::new(
                #descriptor_name,
                #kind,
                #direction,
            )
            .with_type_path(#type_path)
        });
    }

    if let Some(info) = return_type_info(&method.sig.output)? {
        if !info.kind.is_flat_signature_slot() {
            return Err(syn::Error::new(
                method.sig.output.span(),
                "interface/delegate return values support scalars, strings, objects, enums and registration-backed structs only",
            ));
        }
        let descriptor_name = c_lit("ReturnValue");
        let kind = kind_const(&info.kind);
        let type_path = descriptor_type_path(&info);
        param_descriptors.push(quote! {
            ::rureal::core::script::descriptor::ParamDescriptor::new(
                #descriptor_name,
                #kind,
                ::rureal::core::script::descriptor::ParamDirection::Return,
            )
            .with_type_path(#type_path)
        });
    }

    let upper = ue_name.to_uppercase();
    let params_ident = format_ident!("__RUREAL_INTERFACE_PARAMS_{}", upper);
    let param_count = param_descriptors.len();
    let name = c_lit(ue_name);

    let declarations = quote! {
        static #params_ident: [::rureal::core::script::descriptor::ParamDescriptor; #param_count] = [
            #(#param_descriptors),*
        ];
    };

    let initializer = quote! {
        ::rureal::core::script::descriptor::FunctionDescriptor::new(
            #name,
            ::rureal::core::script::descriptor::FunctionFlags::from_bits(#flags),
        )
        .with_params(&#params_ident)
    };

    Ok(SignatureDescriptor {
        declarations,
        initializer,
        params: params_ident,
    })
}

/// 附加到脚本函数的可选配置。
pub(crate) struct FunctionOptions<'a> {
    pub(crate) metadata: &'a Metadata,
    pub(crate) defaults: &'a [(String, String)],
    pub(crate) return_class: Option<&'a str>,
    pub(crate) validate_method: Option<&'a syn::ImplItemFn>,
}

/// Build the send side from the *same* lowered inputs as the receiver descriptor.
/// A generated argument name cannot shadow the frame, layout or target binding.
#[derive(Default)]
struct RpcWrapper {
    inputs: Vec<TokenStream2>,
    names: Vec<String>,
    directions: Vec<u8>,
    containers: Vec<TokenStream2>,
    writes: Vec<TokenStream2>,
}

impl RpcWrapper {
    fn input(&mut self, name: &str, ty: &Type, info: &TypeInfo) -> syn::Result<()> {
        let unsupported = || syn::Error::new(ty.span(), rureal_sys::syntax::RPC_INPUT_ERROR);
        let supported = match &info.kind {
            TypeRef::Meta(_) => true,
            TypeRef::Known(kind) => {
                let inner_kind = match info.inner.as_ref().map(|inner| &inner.kind) {
                    Some(TypeRef::Known(inner)) => Some(*inner),
                    Some(TypeRef::Meta(_)) => return Err(unsupported()),
                    None => None,
                };
                rureal_sys::syntax::rpc_input_supported(*kind, inner_kind)
            }
        };
        if info.is_mutable_reference
            || info.inner.as_ref().is_some_and(|inner| inner.is_reference)
            || !supported
        {
            return Err(unsupported());
        }
        let index = self.inputs.len();
        let input = format_ident!("__rureal_input_{}", index);
        self.inputs.push(quote! { #input: #ty });
        self.names.push(name.to_owned());
        // SCRIPT_PARAM_CONST becomes CPF_ConstParm alone, not CPF_ReferenceParm.
        self.directions.push(rureal_sys::ue_param_direction(false, false, info.is_reference));
        let by_value = if info.is_reference {
            quote! { *#input }
        } else {
            quote! { #input }
        };
        let borrowed = if info.is_reference {
            quote! { #input }
        } else {
            quote! { &#input }
        };
        let offset = quote! { __layout.offset(#index) };
        let write = if matches!(&info.kind, TypeRef::Meta(_)) {
            quote! {
                __call.write_enum(
                    #offset,
                    ::rureal::core::value::ScriptEnum::as_i64(#borrowed),
                )
            }
        } else {
            let kind = info.kind.known().expect("known RPC input kind");
            match kind {
                ValueKind::Int8 => quote! { __call.write_i8(#offset, #by_value) },
                ValueKind::Int16 => quote! { __call.write_i16(#offset, #by_value) },
                ValueKind::Int32 => quote! { __call.write_i32(#offset, #by_value) },
                ValueKind::Int64 => quote! { __call.write_i64(#offset, #by_value) },
                ValueKind::UInt8 => quote! { __call.write_u8(#offset, #by_value) },
                ValueKind::UInt16 => quote! { __call.write_u16(#offset, #by_value) },
                ValueKind::UInt32 => quote! { __call.write_u32(#offset, #by_value) },
                ValueKind::UInt64 => quote! { __call.write_u64(#offset, #by_value) },
                ValueKind::Bool => quote! { __call.write_bool(#offset, #by_value) },
                ValueKind::Float => quote! { __call.write_f32(#offset, #by_value) },
                ValueKind::Double => quote! { __call.write_f64(#offset, #by_value) },
                ValueKind::String => quote! { __call.set_string(#offset, #borrowed) },
                ValueKind::Name => quote! { __call.set_name(#offset, #input.as_str()) },
                ValueKind::Utf8String => {
                    quote! { __call.set_utf8_string(#offset, #input.as_str()) }
                }
                ValueKind::Enum => quote! {
                    __call.write_enum(
                        #offset,
                        ::rureal::core::value::ScriptEnum::as_i64(#borrowed),
                    )
                },
                ValueKind::Object | ValueKind::Class | ValueKind::Interface => {
                    let path = info.type_path.as_ref().ok_or_else(unsupported)?.str_tokens();
                    let is_class = kind == ValueKind::Class;
                    let checked = if kind == ValueKind::Interface {
                        quote! { __call.write_interface_checked(#offset, object, #path) }
                    } else {
                        quote! { __call.write_object_checked(#offset, object, #path, #is_class) }
                    };
                    quote! {{
                        let id = #input.id();
                        let object = ::rureal::core::ObjectPtr::from_id(id);
                        (id == 0 || (!object.is_null() && object.is_valid())) && #checked
                    }}
                }
                ValueKind::Array => {
                    let inner =
                        info.inner.as_ref().map(|inner| &inner.kind).ok_or_else(unsupported)?;
                    let kind = kind_const(inner);
                    let slot = index as i32;
                    self.containers.push(quote! {
                        (#slot, (::rureal::sys::SCRIPT_TYPE_ARRAY, #kind, 0))
                    });
                    let element = match inner.known() {
                        Some(ValueKind::String | ValueKind::Name | ValueKind::Utf8String) => {
                            quote! {
                                __call.set_param_array_string(#index, entry as i32, item.as_str())
                            }
                        }
                        Some(ValueKind::Float | ValueKind::Double) => quote! {
                            __call.set_param_array_number(#index, entry as i32, #kind, *item as f64)
                        },
                        _ => quote! {
                            __call.set_param_array_bits(#index, entry as i32, #kind, *item as u64)
                        },
                    };
                    quote! {{
                        let ::core::result::Result::Ok(count) = <i32 as ::core::convert::TryFrom<usize>>::try_from(#input.len())
                        else { return false; };
                        __call.resize_param_array(#index, count)
                            && #input.iter().enumerate().all(|(entry, item)| #element)
                    }}
                }
                _ => return Err(unsupported()),
            }
        };
        self.writes.push(write);
        Ok(())
    }

    fn emit(self, self_ty: &Type, method: &syn::ImplItemFn, ue_name: &str) -> TokenStream2 {
        let Self {
            inputs,
            names,
            directions,
            containers,
            writes,
        } = self;
        let wrapper = format_ident!("rpc_{}", method.sig.ident);
        let vis = &method.vis;
        let doc = format!(
            "通过 UE callspace 发送 `{ue_name}`；返回宿主分派结果，不表示远端已接收或校验通过。不要在持有目标 Rust 借用时发起可能本地执行的 RPC。"
        );
        quote! {
            impl #self_ty {
                #[doc = #doc]
                #[must_use]
                #vis fn #wrapper(__target: &::rureal::core::UObj<Self>, #(#inputs),*) -> bool {
                    ::rureal::core::script::invoke_declared_rpc(
                        __target, #ue_name, &[#(#names),*], &[#(#directions),*],
                        &[#(#containers),*],
                        |__call, __layout| {
                            #(if !(#writes) { return false; })*
                            true
                        },
                    )
                }
            }
        }
    }
}

pub(crate) fn build_function(
    self_ty: &Type,
    method: &syn::ImplItemFn,
    ue_name: &str,
    flags: u32,
    trait_path: Option<&Path>,
    options: FunctionOptions<'_>,
) -> syn::Result<TokenStream2> {
    rureal_sys::syntax::signature(&method.sig, false)?;
    let method_name = &method.sig.ident;
    let mut param_descriptors = Vec::new();
    let mut param_reads = Vec::new();
    let mut param_writes = Vec::new();
    let mut call_arguments = Vec::new();
    let mut validate_arguments = Vec::new();
    let rpc_flags = rureal_sys::SCRIPT_FUNCTION_SERVER
        | rureal_sys::SCRIPT_FUNCTION_CLIENT
        | rureal_sys::SCRIPT_FUNCTION_NET_MULTICAST;
    let mut rpc = (flags & rpc_flags != 0).then(RpcWrapper::default);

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
        validate_optional_slot(&info, pat_type.ty.span())?;
        let is_explicit_out =
            pat_type.attrs.iter().any(|attribute| attribute.path().is_ident("out"));
        if is_explicit_out && !info.is_mutable_reference {
            return Err(syn::Error::new(
                pat_type.ty.span(),
                "#[out] requires a mutable reference parameter",
            ));
        }
        if !info.kind.is_script_call_slot() {
            return Err(syn::Error::new(
                pat_type.ty.span(),
                "FFieldPath is supported as a property or struct field only",
            ));
        }

        let param_name = pascal_case(&pattern.ident);
        if let Some(wrapper) = &mut rpc {
            wrapper.input(&param_name, &pat_type.ty, &info)?;
        }
        let descriptor_name = c_lit(&param_name);
        let kind = kind_const(&info.kind);
        let type_path = descriptor_type_path(&info);
        let type_tree = if info.kind.needs_type_tree() {
            let root = emit_type_tree(&info, &mut type_counter, &mut type_declarations);
            quote! { ::core::option::Option::Some(&#root) }
        } else {
            quote! { ::core::option::Option::None }
        };
        let direction = if is_explicit_out {
            quote! { ::rureal::core::script::descriptor::ParamDirection::Out }
        } else if info.is_mutable_reference {
            quote! { ::rureal::core::script::descriptor::ParamDirection::InOut }
        } else if info.is_reference {
            quote! { ::rureal::core::script::descriptor::ParamDirection::ConstRef }
        } else {
            quote! { ::rureal::core::script::descriptor::ParamDirection::In }
        };

        param_descriptors.push(quote! {
            ::rureal::core::script::descriptor::ParamDescriptor::new(
                #descriptor_name,
                #kind,
                #direction,
            )
            .with_type_path(#type_path)
            .with_type_tree(#type_tree)
        });

        let local = format_ident!("__rureal_arg_{}", param_index);
        if is_explicit_out {
            // 纯 out 参数不读取调用方内存，由 Rust 侧默认值开始。
            param_reads.push(quote! {
                let mut #local: _ = ::core::default::Default::default();
            });
        } else {
            param_reads.push(param_read(&local, &info, param_index));
        }
        if info.is_mutable_reference {
            param_writes.push(param_write(&local, &info, param_index));
        }
        call_arguments.push(arg_expression(&local, &info));
        validate_arguments.push(arg_expression_for_validation(&local, &info));
        param_index += 1;
    }

    let return_info = return_type_info(&method.sig.output)?;
    if let Some(info) = &return_info {
        validate_optional_slot(info, method.sig.output.span())?;
    }
    if options.return_class.is_some()
        && !return_info.as_ref().is_some_and(|info| {
            matches!(
                info.kind.known(),
                Some(
                    ValueKind::Object
                        | ValueKind::Class
                        | ValueKind::Interface
                        | ValueKind::SoftObject
                        | ValueKind::SoftClass
                )
            )
        })
    {
        return Err(syn::Error::new(
            method.sig.output.span(),
            "#[ufunction(returns = \"...\")] requires an object, class, interface or soft reference return value",
        ));
    }
    if let Some(info) = &return_info
        && !info.kind.is_script_call_slot()
    {
        return Err(syn::Error::new(
            method.sig.output.span(),
            "FFieldPath is supported as a property or struct field only",
        ));
    }
    if let Some(info) = &return_info {
        let descriptor_name = c_lit("ReturnValue");
        let kind = kind_const(&info.kind);
        let type_path = match options.return_class {
            Some(path) => c_lit(path),
            None => descriptor_type_path(info),
        };
        let type_tree = if info.kind.needs_type_tree() {
            let root = emit_type_tree(info, &mut type_counter, &mut type_declarations);
            quote! { ::core::option::Option::Some(&#root) }
        } else {
            quote! { ::core::option::Option::None }
        };
        param_descriptors.push(quote! {
            ::rureal::core::script::descriptor::ParamDescriptor::new(
                #descriptor_name,
                #kind,
                ::rureal::core::script::descriptor::ParamDirection::Return,
            )
            .with_type_path(#type_path)
            .with_type_tree(#type_tree)
        });
    }

    let upper_name = method_name.to_string().trim_start_matches("r#").to_uppercase();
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

    // 生成的回调可能因函数体触发 reinstance、蓝图重编译、GC 或模块生命周期
    // 变化而使宿主帧失效。入口处记录反射世代，发布任何参数或返回值之前
    // 再核对一次；只有存在回写时才付出这次宿主查询的开销。
    let (generation_snapshot, generation_recheck) =
        if !param_writes.is_empty() || !write_return.is_empty() {
            (
                quote! {
                    let __rureal_reflection_generation =
                        ::rureal::core::engine::reflection_generation();
                },
                quote! {
                    if ::rureal::core::engine::reflection_generation()
                        != __rureal_reflection_generation
                    {
                        return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                    }
                },
            )
        } else {
            (quote! {}, quote! {})
        };

    let mut metadata = options.metadata.clone();
    for (name, value) in options.defaults {
        metadata.push(&format!("CPP_Default_{name}"), value.clone());
    }
    metadata.apply_docs(&method.attrs);
    let mut metadata_declarations = Vec::new();
    let mut metadata_counter = 0usize;
    let metadata = emit_metadata(&metadata, &mut metadata_counter, &mut metadata_declarations);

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
                                <#self_ty as ::rureal::core::script::ScriptClass>::try_sync_from_host(
                                    value,
                                    object_id,
                                ) && value.#validate_name(#(#arguments),*)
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
            (tokens, quote! { ::core::option::Option::Some(#validate_invoke) })
        }
        None => (quote! {}, quote! { ::core::option::Option::None }),
    };

    let body = if has_receiver {
        quote! {
            let Some(result) = ::rureal::core::instance::with::<#self_ty, _>(object_id, |value| {
                if !<#self_ty as ::rureal::core::script::ScriptClass>::try_sync_from_host(value, object_id) {
                    return None;
                }
                let result = #call;
                <#self_ty as ::rureal::core::script::ScriptClass>::try_sync_to_host(value, object_id)
                    .then_some(result)
            }).flatten() else {
                return ::rureal::sys::RESULT_INVALID_ARGUMENT;
            };
        }
    } else {
        quote! { let result = #call; }
    };

    let wrapper = rpc.map(|rpc| rpc.emit(self_ty, method, ue_name));
    Ok(quote! {
        #wrapper
            const _: () = {
                #(#type_declarations)*
                #validate_tokens
                #(#metadata_declarations)*

                static #descriptor_params: [::rureal::core::script::descriptor::ParamDescriptor; #param_count] = [
                #(#param_descriptors),*
            ];

            unsafe extern "C" fn #invoke_function(
                object_id: u64,
                context: *const ::rureal::sys::RsScriptCallContext,
            ) -> i32 {
                match ::rureal::core::guard_invoke(|| {
                    let _call_guard = ::rureal::core::CallGuard::enter();
                    #generation_snapshot
                    #(#param_reads)*
                    #body
                    let _ = result;
                    #generation_recheck
                    #(#param_writes)*
                    #write_return
                    ::rureal::sys::RESULT_OK
                }) {
                    Some(code) => code,
                    None => ::rureal::sys::RESULT_PANIC,
                }
            }

            static #descriptor_function: ::rureal::sys::RsScriptFunctionDescriptor =
                ::rureal::core::script::descriptor::FunctionDescriptor::new(
                    #ue_name_lit,
                    ::rureal::core::script::descriptor::FunctionFlags::from_bits(#flags_value),
                )
                .with_params(&#descriptor_params)
                .with_callbacks(
                    ::core::option::Option::Some(#invoke_function),
                    #validate_binding,
                )
                .with_metadata(#metadata)
                .into_raw();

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

    if let TypeRef::Meta(rust_type) = &info.kind {
        return quote! {
            let #mutability #local: #rust_type = {
                use ::rureal::core::script::types::{
                    ScriptEnumParamCodec as _, ScriptStructParamCodec as _,
                };
                match unsafe {
                    (&::rureal::core::script::types::ScriptParamMarker::<#rust_type>::new())
                        .__rureal_read_param(context, #index)
                } {
                    ::core::option::Option::Some(value) => value,
                    ::core::option::Option::None => {
                        return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                    }
                }
            };
        };
    }
    let kind = kind_const(&info.kind);
    let Some(kind_value) = info.kind.known() else {
        unreachable!("metadata kinds returned above")
    };

    match kind_value {
        ValueKind::Int32 => quote! {
            let #mutability #local: i32 = unsafe { ::rureal::core::script::param::read_i32(context, #index) };
        },
        ValueKind::UInt32 => quote! {
            let #mutability #local: u32 = unsafe { ::rureal::core::script::param::read_u32(context, #index) };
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
            let #mutability #local: String = unsafe { ::rureal::core::script::param::read_string(context, #index) };
        },
        ValueKind::Name => quote! {
            let #mutability #local: ::rureal::FName = ::rureal::FName::new(
                unsafe { ::rureal::core::script::param::read_name(context, #index) },
            );
        },
        ValueKind::Text => quote! {
            let #mutability #local: ::rureal::FText = unsafe {
                ::rureal::core::script::param::read_text(context, #index)
            };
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
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index, #kind) };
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
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index, #kind) };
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
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index, #kind) };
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
                let #mutability #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index, #kind) };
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
                let #local: u64 = unsafe { ::rureal::core::script::param::read_object(context, #index, #kind) };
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
            quote! {
                let ::core::option::Option::Some(#mutability #local) = (unsafe {
                    ::rureal::core::script::param::read_enum_discriminant(context, #index)
                })
                .and_then(<#rust_type as ::rureal::core::value::ScriptEnum>::from_i64)
                else {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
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
                let #mutability #local: #rust_type =
                    match unsafe { ::rureal::core::script::param::read_value::<#rust_type>(context, #index) } {
                        ::core::option::Option::Some(value) => value,
                        ::core::option::Option::None => {
                            return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                        }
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
                let ::core::result::Result::Ok(#mutability #local) = (unsafe {
                        <#rust_type as ::rureal::core::script::param::ParamArray>::read_param_array(
                            context,
                            #index,
                        )
                }) else {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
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
                let ::core::result::Result::Ok(#mutability #local) = (unsafe {
                        <#rust_type as ::rureal::core::script::param::ParamMap>::read_param_map(
                            context,
                            #index,
                        )
                }) else {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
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
                let ::core::result::Result::Ok(#mutability #local) = (unsafe {
                        <#rust_type as ::rureal::core::script::param::ParamSet>::read_param_set(
                            context,
                            #index,
                        )
                }) else {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                };
            }
        }
        ValueKind::Optional => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            if let Some(inner) = info.inner.as_deref() {
                let wrapper = match inner.kind.known() {
                    Some(ValueKind::Object) => Some(quote! { UObj }),
                    Some(ValueKind::Class) => Some(quote! { SubclassOf }),
                    Some(ValueKind::Interface) => Some(quote! { UInterface }),
                    Some(ValueKind::WeakObject) => Some(quote! { WeakObjectPtr }),
                    Some(ValueKind::LazyObject) => Some(quote! { LazyObjectPtr }),
                    _ => None,
                };
                if let Some(wrapper) = wrapper {
                    let kind = kind_const(&inner.kind);
                    let target = inner
                        .object_inner
                        .as_ref()
                        .map(ToTokens::to_token_stream)
                        .unwrap_or_else(|| quote! { () });
                    return quote! {
                        let ::core::result::Result::Ok(#local) = (unsafe {
                            ::rureal::core::script::param::read_optional_object_checked(context, #index, #kind)
                        }) else {
                            return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                        };
                        let #mutability #local = #local.map(::rureal::#wrapper::<#target>::from_id);
                    };
                }
            }
            if let Some(inner) = info.inner.as_deref()
                && inner.kind.is_meta()
            {
                return quote! {
                    let ::core::result::Result::Ok(#mutability #local) = (unsafe {
                        {
                            use ::rureal::core::script::types::{
                                ScriptEnumParamCodec as _, ScriptStructParamCodec as _,
                            };
                            (&::rureal::core::script::types::ScriptParamMarker::<#rust_type>::new())
                                .__rureal_read_optional(context, #index)
                        }
                    }) else {
                        return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                    };
                };
            }
            let checked_read = match info.inner.as_deref().and_then(|inner| inner.kind.known()) {
                Some(ValueKind::Enum) => Some(quote! { read_optional_enum::<#rust_type> }),
                Some(ValueKind::Int8) => Some(quote! { read_optional_i8_checked }),
                Some(ValueKind::UInt8) => Some(quote! { read_optional_u8_checked }),
                Some(ValueKind::Int16) => Some(quote! { read_optional_i16_checked }),
                Some(ValueKind::UInt16) => Some(quote! { read_optional_u16_checked }),
                Some(ValueKind::Int32) => Some(quote! { read_optional_i32_checked }),
                Some(ValueKind::UInt32) => Some(quote! { read_optional_u32_checked }),
                Some(ValueKind::Int64) => Some(quote! { read_optional_i64 }),
                Some(ValueKind::UInt64) => Some(quote! { read_optional_u64 }),
                Some(ValueKind::Bool) => Some(quote! { read_optional_bool_checked }),
                Some(ValueKind::Float) => Some(quote! { read_optional_f32_checked }),
                Some(ValueKind::Double) => Some(quote! { read_optional_f64_checked }),
                Some(ValueKind::String) => Some(quote! { read_optional_string_checked }),
                Some(ValueKind::Name) => Some(quote! { read_optional_name_checked }),
                Some(ValueKind::Text) => Some(quote! { read_optional_text_checked }),
                Some(ValueKind::Utf8String) => Some(quote! { read_optional_utf8_string_checked }),
                Some(kind @ (ValueKind::SoftObject | ValueKind::SoftClass)) => {
                    let target = info
                        .inner
                        .as_deref()
                        .and_then(|inner| inner.object_inner.as_ref())
                        .map(ToTokens::to_token_stream)
                        .unwrap_or_else(|| quote! { () });
                    if kind == ValueKind::SoftObject {
                        Some(quote! { read_optional_soft_object_checked::<#target> })
                    } else {
                        Some(quote! { read_optional_soft_class_checked::<#target> })
                    }
                }
                _ => None,
            };
            if let Some(read) = checked_read {
                return quote! {
                    let ::core::result::Result::Ok(#mutability #local) = (unsafe {
                        ::rureal::core::script::param::#read(context, #index)
                    }) else {
                        return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                    };
                };
            }
            let inner = info
                .inner
                .as_deref()
                .map_or_else(|| quote! { () }, |inner| optional_inner_expression(inner, index));
            quote! {
                let #mutability #local: ::core::option::Option<#rust_type> = match unsafe {
                    ::rureal::core::script::param::is_param_optional_set_checked(context, #index)
                } {
                    ::core::result::Result::Ok(true) => ::core::option::Option::Some(#inner),
                    ::core::result::Result::Ok(false) => ::core::option::Option::None,
                    ::core::result::Result::Err(_) => return ::rureal::sys::RESULT_INVALID_ARGUMENT,
                };
            }
        }
        ValueKind::FieldPath => quote! {},
        ValueKind::Delegate | ValueKind::DelegateSingle => unreachable!("not a Rust slot type"),
    }
}

fn optional_inner_expression(info: &TypeInfo, index: usize) -> TokenStream2 {
    let Some(kind) = info.kind.known() else {
        unreachable!("metadata Optionals use the named codec")
    };
    match kind {
        ValueKind::String
        | ValueKind::Name
        | ValueKind::Text
        | ValueKind::Utf8String
        | ValueKind::SoftObject
        | ValueKind::SoftClass => unreachable!("text Optionals use checked readers"),
        ValueKind::Object
        | ValueKind::Class
        | ValueKind::Interface
        | ValueKind::WeakObject
        | ValueKind::LazyObject => unreachable!("object Optionals use checked readers"),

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
    if let TypeRef::Meta(rust_type) = &info.kind {
        return quote! {
            if !unsafe {
                {
                    use ::rureal::core::script::types::{
                        ScriptEnumParamCodec as _, ScriptStructParamCodec as _,
                    };
                    (&::rureal::core::script::types::ScriptParamMarker::<#rust_type>::new())
                        .__rureal_write_param(context, #index, &#local)
                }
            } {
                return ::rureal::sys::RESULT_INVALID_ARGUMENT;
            }
        };
    }
    let kind = kind_const(&info.kind);
    let Some(kind_value) = info.kind.known() else {
        unreachable!("metadata kinds returned above")
    };
    let write = match kind_value {
        ValueKind::Int32 => {
            quote! { ::rureal::core::script::param::write_param_i32(context, #index, #local) }
        }
        ValueKind::UInt32 => {
            quote! { ::rureal::core::script::param::write_param_u32(context, #index, #local) }
        }
        ValueKind::Float => {
            quote! { ::rureal::core::script::param::write_param_f32(context, #index, #local) }
        }
        ValueKind::Double => {
            quote! { ::rureal::core::script::param::write_param_f64(context, #index, #local) }
        }
        ValueKind::Bool => {
            quote! { ::rureal::core::script::param::write_param_bool(context, #index, #local) }
        }
        ValueKind::UInt8 => {
            quote! { ::rureal::core::script::param::write_param_u8(context, #index, #local) }
        }
        ValueKind::Int16 => {
            quote! { ::rureal::core::script::param::write_param_i16(context, #index, #local) }
        }
        ValueKind::UInt16 => {
            quote! { ::rureal::core::script::param::write_param_u16(context, #index, #local) }
        }
        ValueKind::Int64 => {
            quote! { ::rureal::core::script::param::write_param_i64(context, #index, #local) }
        }
        ValueKind::UInt64 => {
            quote! { ::rureal::core::script::param::write_param_u64(context, #index, #local) }
        }
        ValueKind::Int8 => {
            quote! { ::rureal::core::script::param::write_param_i8(context, #index, #local) }
        }
        ValueKind::String => {
            quote! { ::rureal::core::script::param::write_param_string(context, #index, #local.as_str()) }
        }
        ValueKind::Name => {
            quote! { ::rureal::core::script::param::write_param_name(context, #index, #local.as_str()) }
        }
        ValueKind::Text => {
            quote! { ::rureal::core::script::param::write_param_text(context, #index, &#local) }
        }
        ValueKind::Utf8String => {
            quote! { ::rureal::core::script::param::write_param_utf8_string(context, #index, #local.as_str()) }
        }
        ValueKind::Object
        | ValueKind::Interface
        | ValueKind::Class
        | ValueKind::WeakObject
        | ValueKind::LazyObject => {
            quote! { ::rureal::core::script::param::write_param_object(context, #index, #kind, #local.id()) }
        }
        ValueKind::SoftObject | ValueKind::SoftClass => {
            quote! { ::rureal::core::script::param::write_param_soft_path(context, #index, #local.as_str()) }
        }
        ValueKind::Enum => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::core::script::param::write_param_enum(
                    context,
                    #index,
                    <#rust_type as ::rureal::core::value::ScriptEnum>::as_i64(&#local),
                )
            }
        }
        ValueKind::Struct => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! {
                ::rureal::core::script::param::write_param_value::<#rust_type>(context, #index, #local)
            }
        }
        ValueKind::Array => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            return quote! {
                if !unsafe {
                    <#rust_type as ::rureal::core::script::param::ParamArray>::write_param_array(
                        &#local,
                        context,
                        #index,
                    )
                } {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                }
            };
        }
        ValueKind::Map => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            return quote! {
                if !unsafe {
                    <#rust_type as ::rureal::core::script::param::ParamMap>::write_param_map(
                        &#local,
                        context,
                        #index,
                    )
                } {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                }
            };
        }
        ValueKind::Set => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            return quote! {
                if !unsafe {
                    <#rust_type as ::rureal::core::script::param::ParamSet>::write_param_set(
                        &#local,
                        context,
                        #index,
                    )
                } {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                }
            };
        }
        ValueKind::Optional => return write_optional(info, quote! { &#local }, Some(index)),
        _ => return quote! {},
    };

    // Reverse outputs must fail the call instead of reporting success without a write.
    quote! {
        if !unsafe { #write } {
            return ::rureal::sys::RESULT_INVALID_ARGUMENT;
        }
    }
}

fn write_optional(info: &TypeInfo, option: TokenStream2, index: Option<usize>) -> TokenStream2 {
    let inner = info.inner.as_deref().expect("validated Optional payload");
    if inner.kind.is_meta() {
        let rust_type = info.rust_type.as_ref().expect("optional metadata payload type");
        let call = if let Some(index) = index {
            quote! {
                (&::rureal::core::script::types::ScriptParamMarker::<#rust_type>::new())
                    .__rureal_write_optional_param(context, #index, #option)
            }
        } else {
            quote! {
                (&::rureal::core::script::types::ScriptParamMarker::<#rust_type>::new())
                    .__rureal_write_optional_return(context, #option)
            }
        };
        return quote! {
            let written = unsafe {
                {
                    use ::rureal::core::script::types::{
                        ScriptEnumParamCodec as _, ScriptStructParamCodec as _,
                    };
                    #call
                }
            };
            if !written {
                return ::rureal::sys::RESULT_INVALID_ARGUMENT;
            }
        };
    }
    let kind = kind_const(&inner.kind);
    let Some(inner_kind) = inner.kind.known() else {
        unreachable!("metadata payloads returned above")
    };
    let (codec, args) = match inner_kind {
        ValueKind::Int64 | ValueKind::UInt64 => ("bits", quote! { #kind, *value as u64 }),
        ValueKind::Bool => ("number", quote! { #kind, if *value { 1.0 } else { 0.0 } }),
        ValueKind::Int32
        | ValueKind::UInt32
        | ValueKind::Float
        | ValueKind::Double
        | ValueKind::UInt8
        | ValueKind::Int16
        | ValueKind::UInt16
        | ValueKind::Int8 => ("number", quote! { #kind, *value as f64 }),
        ValueKind::Enum => (
            "number",
            quote! {
                #kind, <_ as ::rureal::core::value::ScriptEnum>::as_i64(value) as f64
            },
        ),
        ValueKind::String => ("string", quote! { value }),
        ValueKind::Text => ("text", quote! { value }),
        ValueKind::Name | ValueKind::Utf8String | ValueKind::SoftObject | ValueKind::SoftClass => {
            ("string", quote! { value.as_str() })
        }
        ValueKind::Object
        | ValueKind::Interface
        | ValueKind::Class
        | ValueKind::WeakObject
        | ValueKind::LazyObject => ("object", quote! { value.id() }),
        _ => unreachable!("validated Optional payload"),
    };
    let (write, clear, slot) = if let Some(index) = index {
        (
            format_ident!("write_param_optional_{}", codec),
            format_ident!("write_param_optional_none"),
            quote! { context, #index },
        )
    } else {
        (
            format_ident!("write_return_optional_{}", codec),
            format_ident!("clear_return_optional"),
            quote! { context },
        )
    };
    quote! {
        let written = match #option {
            ::core::option::Option::Some(value) => unsafe {
                ::rureal::core::script::param::#write(#slot, #args)
            },
            ::core::option::Option::None => unsafe {
                ::rureal::core::script::param::#clear(#slot)
            },
        };
        if !written {
            return ::rureal::sys::RESULT_INVALID_ARGUMENT;
        }
    }
}

pub(crate) fn write_return_value(info: &TypeInfo) -> TokenStream2 {
    if let TypeRef::Meta(rust_type) = &info.kind {
        return quote! {
            if !unsafe {
                {
                    use ::rureal::core::script::types::{
                        ScriptEnumParamCodec as _, ScriptStructParamCodec as _,
                    };
                    (&::rureal::core::script::types::ScriptParamMarker::<#rust_type>::new())
                        .__rureal_write_return(context, result)
                }
            } {
                return ::rureal::sys::RESULT_INVALID_ARGUMENT;
            }
        };
    }
    let kind = kind_const(&info.kind);
    let Some(kind_value) = info.kind.known() else {
        unreachable!("metadata kinds returned above")
    };
    let write = match kind_value {
        ValueKind::Int32 => {
            quote! { ::rureal::core::script::param::write_return_i32(context, result as i32) }
        }
        ValueKind::UInt32 => {
            quote! { ::rureal::core::script::param::write_return_u32(context, result as u32) }
        }
        ValueKind::Float => {
            quote! { ::rureal::core::script::param::write_return_f32(context, result) }
        }
        ValueKind::Double => {
            quote! { ::rureal::core::script::param::write_return_f64(context, result) }
        }
        ValueKind::Bool => {
            quote! { ::rureal::core::script::param::write_return_bool(context, result) }
        }
        ValueKind::UInt8 => {
            quote! { ::rureal::core::script::param::write_return_u8(context, result) }
        }
        ValueKind::Int16 => {
            quote! { ::rureal::core::script::param::write_return_i16(context, result) }
        }
        ValueKind::UInt16 => {
            quote! { ::rureal::core::script::param::write_return_u16(context, result) }
        }
        ValueKind::Int64 => {
            quote! { ::rureal::core::script::param::write_return_i64(context, result) }
        }
        ValueKind::UInt64 => {
            quote! { ::rureal::core::script::param::write_return_u64(context, result) }
        }
        ValueKind::Int8 => {
            quote! { ::rureal::core::script::param::write_return_i8(context, result) }
        }
        ValueKind::String => {
            quote! { ::rureal::core::script::param::write_return_string(context, &result) }
        }
        ValueKind::Name => {
            quote! { ::rureal::core::script::param::write_return_name(context, result.as_str()) }
        }
        ValueKind::Text => {
            quote! { ::rureal::core::script::param::write_return_text(context, &result) }
        }
        ValueKind::Utf8String => {
            quote! { ::rureal::core::script::param::write_return_utf8_string(context, result.as_str()) }
        }
        ValueKind::Object
        | ValueKind::Interface
        | ValueKind::WeakObject
        | ValueKind::LazyObject
        | ValueKind::Class => {
            quote! { ::rureal::core::script::param::write_return_object(context, #kind, result.id()) }
        }
        ValueKind::SoftObject | ValueKind::SoftClass => {
            quote! { ::rureal::core::script::param::write_return_soft_path(context, result.as_str()) }
        }
        ValueKind::Enum => {
            quote! {
                ::rureal::core::script::param::write_return_enum(
                    context,
                    <_ as ::rureal::core::value::ScriptEnum>::as_i64(&result),
                )
            }
        }
        ValueKind::Struct => {
            let rust_type = info
                .rust_type
                .as_ref()
                .map(ToTokens::to_token_stream)
                .unwrap_or_else(|| quote! { () });
            quote! { ::rureal::core::script::param::write_return_value::<#rust_type>(context, result) }
        }
        ValueKind::Array => {
            return quote! {
                if !unsafe { ::rureal::core::script::param::write_return_array(context, &result) } {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                }
            };
        }
        ValueKind::Map => {
            return quote! {
                if !unsafe { ::rureal::core::script::param::write_return_map(context, &result) } {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                }
            };
        }
        ValueKind::Set => {
            return quote! {
                if !unsafe { ::rureal::core::script::param::write_return_set(context, &result) } {
                    return ::rureal::sys::RESULT_INVALID_ARGUMENT;
                }
            };
        }
        ValueKind::Optional => return write_optional(info, quote! { &result }, None),
        ValueKind::FieldPath => return quote! {},
        ValueKind::Delegate | ValueKind::DelegateSingle => unreachable!("not a Rust slot type"),
    };

    // A missing or rejected return slot must fail the call instead of leaving the
    // UE-visible default and reporting success.
    quote! {
        if !unsafe { #write } {
            return ::rureal::sys::RESULT_INVALID_ARGUMENT;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(method: syn::ImplItemFn) -> syn::Result<TokenStream2> {
        build_function(
            &syn::parse_quote!(UFixture),
            &method,
            "OptionalFixture",
            0,
            None,
            FunctionOptions {
                metadata: &Metadata::default(),
                defaults: &[],
                return_class: None,
                validate_method: None,
            },
        )
    }

    #[test]
    fn rpc_sender_uses_the_renamed_function_and_never_the_receiver_or_validator() {
        let method: syn::ImplItemFn = syn::parse_quote! {
            pub fn accept(&mut self, round_code: i32, text: &str, values: &RsArray<u64>) {}
        };
        let tokens = build_function(
            &syn::parse_quote!(AProbe),
            &method,
            "RemoteAck",
            rureal_sys::SCRIPT_FUNCTION_SERVER | rureal_sys::SCRIPT_FUNCTION_RELIABLE,
            None,
            FunctionOptions {
                metadata: &Metadata::default(),
                defaults: &[],
                return_class: None,
                validate_method: None,
            },
        )
        .unwrap();
        let file: syn::File = syn::parse2(tokens).unwrap();
        let syn::Item::Impl(sender) = &file.items[0] else {
            panic!("missing rpc impl")
        };
        let syn::ImplItem::Fn(wrapper) = &sender.items[0] else {
            panic!("missing rpc wrapper")
        };
        assert_eq!(wrapper.sig.ident, "rpc_accept");
        assert!(wrapper.sig.receiver().is_none());
        let body = wrapper.block.to_token_stream().to_string();
        for expected in [
            "invoke_declared_rpc",
            "RemoteAck",
            "RoundCode",
            "write_i32",
            "set_string",
            "set_param_array_bits",
        ] {
            assert!(body.contains(expected), "{body}");
        }
        for forbidden in
            ["accept", "validate_", "invoke_instance", "invoke_event", "instance :: with"]
        {
            assert!(!body.contains(forbidden), "{body}");
        }
    }

    #[test]
    fn instance_sync_failure_exits_before_publishing_outputs() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(&mut self, #[out] out: &mut i32) -> i32 {
                *out = 1;
                2
            }
        })
        .unwrap()
        .to_string();
        assert!(tokens.contains("let Some (result) = :: rureal :: core :: instance :: with"));
        let (_, after_read) = tokens.split_once("ScriptClass > :: try_sync_from_host").unwrap();
        let (before_call, after_call) = after_read.split_once("value . fixture").unwrap();
        assert!(before_call.contains("return None"));
        let (_, before_publish) =
            after_call.split_once("ScriptClass > :: try_sync_to_host").unwrap();
        let (sync, publish) = before_publish.split_once("write_param_i32").unwrap();
        assert!(sync.contains("then_some (result)"));
        assert!(sync.contains("flatten ()"));
        assert!(sync.contains("return :: rureal :: sys :: RESULT_INVALID_ARGUMENT"));
        assert!(publish.contains("write_return_i32"));
    }

    #[test]
    fn generated_writes_are_guarded_by_a_stable_reflection_generation() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(&mut self, #[out] out: &mut i32) -> i32 {
                *out = 1;
                2
            }
        })
        .unwrap()
        .to_string();

        assert_eq!(
            tokens.matches("engine :: reflection_generation").count(),
            2,
            "one snapshot at entry and one recheck before writes"
        );

        let (snapshot, after_snapshot) = tokens
            .split_once("let __rureal_reflection_generation =")
            .expect("the thunk records the entry generation");
        assert!(!snapshot.contains("read_i32"), "capture precedes reads");
        assert!(after_snapshot.contains("engine :: reflection_generation ()"));

        let (before_recheck, after_recheck) = after_snapshot
            .split_once("if :: rureal :: core :: engine :: reflection_generation ()")
            .expect("the thunk rechecks the generation");
        assert!(before_recheck.contains("try_sync_to_host"));
        assert!(!before_recheck.contains("write_param_i32"));
        assert!(!before_recheck.contains("write_return_i32"));
        assert!(after_recheck.contains("return :: rureal :: sys :: RESULT_INVALID_ARGUMENT"));
        assert!(after_recheck.contains("write_param_i32"));
        assert!(after_recheck.contains("write_return_i32"));
    }

    #[test]
    fn functions_without_writes_do_not_query_the_generation() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(value: i32) {
                let _ = value;
            }
        })
        .unwrap()
        .to_string();

        assert!(!tokens.contains("reflection_generation"));
    }

    #[test]
    fn static_string_ref_out_uses_mutable_locals_and_skips_pure_out_read() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(
                input: &String,
                value: &mut String,
                #[out] out: &mut String,
            ) -> RsArray<String> {
                value.push_str(input);
                *out = value.clone();
                RsArray::new()
            }
        })
        .unwrap()
        .to_string();

        assert!(tokens.contains("let __rureal_arg_0 : String ="));
        assert!(tokens.contains("let mut __rureal_arg_1 : String ="));
        assert!(tokens.contains(concat!(
            "let mut __rureal_arg_2 : _ = ",
            ":: core :: default :: Default :: default",
        )));
        assert_eq!(tokens.matches("read_string").count(), 2);
        assert!(tokens.contains(concat!(
            "fixture (& __rureal_arg_0 , ",
            "& mut __rureal_arg_1 , & mut __rureal_arg_2)",
        )));
        assert_eq!(tokens.matches("write_param_string").count(), 2);
        assert!(tokens.contains("write_return_array"));
    }

    #[test]
    fn all_container_returns_publish_through_host_helpers() {
        let cases = [
            (
                syn::parse_quote!(
                    fn fixture() -> rureal::RsArray<i32> {
                        rureal::RsArray::new()
                    }
                ),
                "write_return_array",
            ),
            (
                syn::parse_quote!(
                    fn fixture() -> rureal::RsMap<String, i32> {
                        rureal::RsMap::new()
                    }
                ),
                "write_return_map",
            ),
            (
                syn::parse_quote!(
                    fn fixture() -> rureal::RsSet<i32> {
                        rureal::RsSet::new()
                    }
                ),
                "write_return_set",
            ),
        ];
        for (signature, helper) in cases {
            let tokens = expand(signature).expect("container return is supported").to_string();
            assert!(tokens.contains(helper), "missing {helper}");
        }
    }

    #[test]
    fn wide_optional_slots_generate_checked_exact_io() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(input: Option<i64>, value: &mut Option<u64>, #[out] out: &mut Option<i64>) -> Option<u64> {
                *out = input;
                value.take()
            }
        })
        .unwrap()
        .to_string();
        for helper in [
            "read_optional_i64",
            "read_optional_u64",
            "write_param_optional_bits",
            "write_return_optional_bits",
        ] {
            assert!(tokens.contains(helper), "missing {helper}");
        }
        assert_eq!(tokens.matches("read_optional_i64").count(), 1, "pure out is not read");
        assert!(!tokens.contains("is_param_optional_set"), "wide Optionals use one checked read");
        assert!(!tokens.contains("optional_number"));
        assert_eq!(tokens.matches("if ! written").count(), 3);
    }

    #[test]
    fn scalar_optional_slots_generate_one_checked_read_and_skip_pure_out() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(
                a: Option<i8>, b: Option<u8>, c: Option<i16>, d: Option<u16>,
                e: Option<i32>, f: Option<u32>, g: Option<bool>, h: Option<f32>,
                i: &mut Option<f64>, mode: Option<EFixtureMode>, #[out] out: &mut Option<i32>,
            ) {
                *out = e;
            }
        })
        .unwrap()
        .to_string();
        for (index, ty) in
            ["i8", "u8", "i16", "u16", "i32", "u32", "bool", "f32", "f64"].into_iter().enumerate()
        {
            let helper = format!("read_optional_{ty}_checked");
            assert_eq!(tokens.matches(helper.as_str()).count(), 1, "{ty}");
            assert!(tokens.contains(&format!("{helper} (context , {index}usize)")));
            assert!(tokens.contains(&format!("{helper} (context , {index}usize) }}) else {{ return :: rureal :: sys :: RESULT_INVALID_ARGUMENT ; }}")));
            assert!(!tokens.contains(&format!("read_optional_{ty} (")));
        }
        assert!(tokens.contains("Result :: Ok (mut __rureal_arg_8)"));
        assert!(tokens.contains("ScriptParamMarker :: < EFixtureMode >"));
        assert!(tokens.contains("__rureal_read_optional (context , 9usize)"));
        let (_, after_enum_read) = tokens.split_once("__rureal_read_optional").unwrap();
        assert!(
            after_enum_read
                .contains("else { return :: rureal :: sys :: RESULT_INVALID_ARGUMENT ; }")
        );
        assert!(!tokens.contains("is_param_optional_set"));
        assert!(tokens.contains("__rureal_arg_10 : _ = :: core :: default :: Default :: default"));
    }

    #[test]
    fn text_optional_slots_use_checked_readers_and_skip_pure_out() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(
                string: Option<String>, name: Option<FName>, text: &mut Option<FText>,
                utf8: Option<FUtf8String>, object: Option<SoftObjectPtr<UObject>>,
                class: Option<SoftClassPtr<UObject>>, #[out] out: &mut Option<FText>,
            ) {
                *out = text.clone();
            }
        })
        .unwrap()
        .to_string();
        for (index, helper) in [
            "read_optional_string_checked",
            "read_optional_name_checked",
            "read_optional_text_checked",
            "read_optional_utf8_string_checked",
            "read_optional_soft_object_checked :: < UObject >",
            "read_optional_soft_class_checked :: < UObject >",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(tokens.matches(helper).count(), 1, "{helper}");
            assert!(tokens.contains(&format!("{helper} (context , {index}usize) }}) else {{ return :: rureal :: sys :: RESULT_INVALID_ARGUMENT ; }}")));
        }
        assert!(tokens.contains("Result :: Ok (mut __rureal_arg_2)"));
        assert!(tokens.contains("__rureal_arg_6 : _ = :: core :: default :: Default :: default"));
        assert!(!tokens.contains("is_param_optional_set"));
        assert!(!tokens.contains("read_optional_string ("));
        assert!(!tokens.contains("read_optional_text ("));
        assert_eq!(tokens.matches("write_param_optional_text").count(), 2);
    }

    #[test]
    fn object_optional_slots_use_exact_checked_kinds_and_skip_pure_out() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(
                object: Option<UObj<UObject>>, class: Option<SubclassOf<UObject>>,
                interface: Option<UInterface<IFixture>>,
                weak: &mut Option<WeakObjectPtr<UObject>>, lazy: Option<LazyObjectPtr<UObject>>,
                #[out] out: &mut Option<UObj<UObject>>,
            ) {
                *out = object;
            }
        })
        .unwrap()
        .to_string();
        assert_eq!(tokens.matches("read_optional_object_checked").count(), 5);
        for (index, (kind, wrapper, target)) in [
            ("OBJECT", "UObj", "UObject"),
            ("CLASS", "SubclassOf", "UObject"),
            ("INTERFACE", "UInterface", "IFixture"),
            ("WEAK_OBJECT", "WeakObjectPtr", "UObject"),
            ("LAZY_OBJECT", "LazyObjectPtr", "UObject"),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(tokens.contains(&format!("read_optional_object_checked (context , {index}usize , :: rureal :: sys :: SCRIPT_TYPE_{kind}) }}) else {{ return :: rureal :: sys :: RESULT_INVALID_ARGUMENT ; }}")));
            assert!(tokens.contains(&format!(
                "__rureal_arg_{index} . map (:: rureal :: {wrapper} :: < {target} > :: from_id)"
            )));
        }
        assert!(tokens.contains("let mut __rureal_arg_3 ="));
        assert!(tokens.contains("__rureal_arg_5 : _ = :: core :: default :: Default :: default"));
        assert!(!tokens.contains("is_param_optional_set"));
        assert!(!tokens.contains("read_optional_object ("));
        assert_eq!(tokens.matches("write_param_optional_object").count(), 2);
    }

    #[test]
    fn reverse_call_keeps_reference_containers_that_forward_frames_cannot_detach() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(values: RsArray<UObj<UObject>>) -> RsMap<SubclassOf<UObject>, UObj<UObject>> {
                RsMap::new()
            }
        })
        .unwrap()
        .to_string();
        assert!(tokens.contains("read_param_array"));
        assert!(tokens.contains("write_return_map"));
        assert!(tokens.contains("SCRIPT_TYPE_OBJECT"));
        assert!(tokens.contains("SCRIPT_TYPE_CLASS"));
    }

    #[test]
    fn optional_container_params_use_fallible_readers_and_skip_pure_out() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(
                array: RsArray<Option<i32>>,
                map: RsMap<String, Option<EFixtureMode>>,
                set: RsSet<Option<u64>>,
                #[out] out: &mut RsArray<Option<i32>>,
            ) {}
        })
        .unwrap()
        .to_string();
        for (helper, index) in
            [("read_param_array", 0), ("read_param_map", 1), ("read_param_set", 2)]
        {
            assert_eq!(tokens.matches(helper).count(), 1, "{helper}");
            let call = format!("{helper} (context , {index}usize ,)");
            let (_, after_read) = tokens.split_once(&call).unwrap();
            assert!(
                after_read.starts_with(
                    " }) else { return :: rureal :: sys :: RESULT_INVALID_ARGUMENT ; }"
                )
            );
        }
        assert!(tokens.contains("__rureal_arg_3 : _ = :: core :: default :: Default :: default"));
    }

    #[test]
    fn both_optional_write_arms_feed_the_failure_check() {
        let tokens = expand(syn::parse_quote! {
            fn fixture(value: &mut Option<String>) -> Option<bool> {
                *value = Some(String::from("bad\0value"));
                None
            }
        })
        .unwrap()
        .to_string();
        for (set, clear) in [
            ("write_param_optional_string", "write_param_optional_none"),
            ("write_return_optional_number", "clear_return_optional"),
        ] {
            let (_, after_set) = tokens.split_once(set).unwrap();
            let (_, after_clear) = after_set.split_once(clear).unwrap();
            assert!(after_clear.trim_start().starts_with("(context"));
            let (_, after_check) = after_clear.split_once("if ! written").unwrap();
            assert!(after_check.split_once("}").unwrap().0.contains("RESULT_INVALID_ARGUMENT"));
        }
    }

    #[test]
    fn unsupported_optional_function_payload_is_a_macro_error() {
        let err = expand(syn::parse_quote! {
            fn fixture() -> Option<RsArray<i64>> { None }
        })
        .unwrap_err();
        assert!(err.to_string().contains("unsupported Optional function payload"));
    }
}
