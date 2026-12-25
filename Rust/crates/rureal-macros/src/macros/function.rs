//! `#[ufunction]` 与 `#[uapi]` 的展开实现。

use crate::args::FunctionArgs;
use crate::emit::{FunctionOptions, build_function};
use crate::metadata::Metadata;
use crate::prelude::*;
use crate::util::{c_lit, impl_self_type, pascal_case};
use rureal_sys::syntax::{ApiMethodKind, api_method};

/// `EScriptFunctionFlags::Static` 的位值。
const STATIC_FUNCTION_FLAG: u32 = 32768;

pub(crate) fn expand_ufunction(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let mut input = parse_macro_input!(item as ItemImpl);
    let args = parse_macro_input!(attributes as FunctionArgs);

    let Some(self_ty) = impl_self_type(&input) else {
        return syn::Error::new(input.span(), "#[ufunction] requires an impl block")
            .to_compile_error()
            .into();
    };

    // 方法级 `#[ufunction(...)]` 覆盖块级选项；属性本身在展开时被移除。
    let mut overrides: Vec<(String, FunctionArgs)> = Vec::new();
    for item in &mut input.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };
        let Some(index) = method.attrs.iter().position(|attr| attr.path().is_ident("ufunction"))
        else {
            continue;
        };
        let attribute = method.attrs.remove(index);
        if method.attrs.iter().any(|attr| attr.path().is_ident("ufunction")) {
            return syn::Error::new(
                method.sig.ident.span(),
                "duplicate method-level #[ufunction] attribute",
            )
            .to_compile_error()
            .into();
        }
        let parsed = match attribute.meta {
            syn::Meta::List(list) => match syn::parse2::<FunctionArgs>(list.tokens) {
                Ok(parsed) => parsed,
                Err(error) => return error.to_compile_error().into(),
            },
            _ => FunctionArgs::default(),
        };
        overrides.push((method.sig.ident.to_string(), parsed));
    }

    let methods: Vec<_> = input
        .items
        .iter()
        .filter_map(|item| {
            let ImplItem::Fn(method) = item else {
                return None;
            };
            let method_args = overrides
                .iter()
                .find(|(name, _)| name == &method.sig.ident.to_string())
                .map(|(_, extra)| args.clone().merged(extra))
                .unwrap_or_else(|| args.clone());
            Some((method, method_args))
        })
        .collect();
    let companions = rureal_sys::syntax::validation_companions(
        methods.iter().map(|(method, args)| (&method.sig, args.call)),
    );

    let mut generated = Vec::new();
    let mut names = rureal_sys::syntax::MemberNames::default();
    for (method, args) in &methods {
        let method_name = &method.sig.ident;
        let _enum_overrides = crate::types::enum_overrides(&args.enums);
        let options = args.call;
        if options.is_validation_method(&method.sig)
            || companions.contains(&method_name.to_string())
        {
            continue;
        }

        let ue_name = args.name.clone().unwrap_or_else(|| pascal_case(method_name));
        // Preflight the shared signature rules before registering the reflected
        // name, so a rejected declaration cannot claim a name or trigger a
        // duplicate diagnostic for a function the host will never see.
        if let Err(error) = options
            .validate(&method.sig)
            .and_then(|()| rureal_sys::syntax::signature(&method.sig, false))
            .and_then(|()| names.insert(&ue_name, "function", method_name.span()))
        {
            return error.to_compile_error().into();
        }

        let mut flags = 1u32;
        if method.sig.receiver().is_none() {
            flags |= STATIC_FUNCTION_FLAG;
        }
        if options.pure {
            flags |= rureal_sys::SCRIPT_FUNCTION_BLUEPRINT_PURE;
        }
        if options.event {
            flags |= 2 | 16;
        }
        if options.implementable {
            flags |= 65536;
        }
        if options.server {
            flags |= rureal_sys::SCRIPT_FUNCTION_SERVER;
        }
        if options.client {
            flags |= rureal_sys::SCRIPT_FUNCTION_CLIENT;
        }
        if options.multicast {
            flags |= rureal_sys::SCRIPT_FUNCTION_NET_MULTICAST;
        }
        if options.reliable {
            flags |= rureal_sys::SCRIPT_FUNCTION_RELIABLE;
        }
        if args.internal {
            flags |= 512;
        }
        if args.exec {
            flags |= 1024;
        }
        if args.authority_only {
            flags |= 2048;
        }
        if args.cosmetic {
            flags |= 4096;
        }
        if args.call_in_editor {
            flags |= 8192;
        }
        if options.with_validation {
            flags |= rureal_sys::SCRIPT_FUNCTION_WITH_VALIDATION;
        }

        let validate_method = if options.with_validation {
            match rureal_sys::syntax::validation_partner(&input, &method.sig) {
                Ok(validate) => Some(validate),
                Err(error) => return error.to_compile_error().into(),
            }
        } else {
            None
        };

        match build_function(
            &self_ty,
            method,
            &ue_name,
            flags,
            None,
            FunctionOptions {
                metadata: &args.metadata,
                defaults: &args.defaults,
                return_class: args.return_class.as_deref(),
                validate_method,
            },
        ) {
            Ok(tokens) => generated.push(tokens),
            Err(error) => return error.to_compile_error().into(),
        }
    }

    for item in &mut input.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };
        for argument in &mut method.sig.inputs {
            if let FnArg::Typed(pat_type) = argument {
                pat_type.attrs.retain(|attr| !attr.path().is_ident("out"));
            }
        }
    }

    quote! {
        #input
        #(#generated)*
    }
    .into()
}

pub(crate) fn expand_uapi(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let mut input = parse_macro_input!(item as ItemImpl);
    let args = parse_macro_input!(attributes as FunctionArgs);
    let _enum_overrides = crate::types::enum_overrides(&args.enums);

    let Some((trait_path, _)) = input.trait_.clone() else {
        return syn::Error::new(input.span(), "#[uapi] requires a trait impl block")
            .to_compile_error()
            .into();
    };

    let Some(self_ty) = impl_self_type(&input) else {
        return syn::Error::new(input.span(), "#[uapi] requires an impl block")
            .to_compile_error()
            .into();
    };

    let trait_name =
        trait_path.segments.last().map(|segment| segment.ident.to_string()).unwrap_or_default();

    let mut generated = Vec::new();
    let mut names = rureal_sys::syntax::MemberNames::default();
    let mut interface_impl = false;
    let mut delegate_impl = false;
    let mut delegate_property = None;
    for item in &input.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        if method.sig.receiver().is_none() {
            continue;
        }

        let (property_name, mut flags, kind) = api_method(&trait_name, &method.sig.ident);
        let ue_name = if kind == ApiMethodKind::Delegate {
            flags = rureal_sys::SCRIPT_FUNCTION_CALLABLE
                | rureal_sys::SCRIPT_FUNCTION_BLUEPRINT_INTERNAL_USE_ONLY;
            format!("{property_name}__Handler")
        } else {
            property_name.clone()
        };

        if let Err(error) = rureal_sys::syntax::signature(&method.sig, false)
            .and_then(|()| names.insert(&ue_name, "function", method.sig.ident.span()))
        {
            return error.to_compile_error().into();
        }
        match build_function(
            &self_ty,
            method,
            &ue_name,
            flags,
            Some(&trait_path),
            FunctionOptions {
                metadata: &Metadata::default(),
                defaults: &[],
                return_class: None,
                validate_method: None,
            },
        ) {
            Ok(tokens) => generated.push(tokens),
            Err(error) => return error.to_compile_error().into(),
        }

        if kind == ApiMethodKind::Interface {
            interface_impl = true;
        }
        if kind == ApiMethodKind::Delegate {
            delegate_impl = true;
            delegate_property = Some(property_name);
        }
    }

    let interface_shard = if interface_impl {
        let interface_name = c_lit(&trait_name);
        quote! {
            const _: () = {
                ::rureal::script_interface_impl_shard!(
                    <#self_ty as ::rureal::core::script::ScriptClass>::NAME,
                    #interface_name
                );
            };
        }
    } else {
        quote! {}
    };

    let delegate_shard = if delegate_impl {
        let property = c_lit(delegate_property.as_deref().unwrap_or(""));
        quote! {
            ::rureal::script_delegate_impl_shard!(
                <#self_ty as ::rureal::core::script::ScriptClass>::NAME,
                #property
            );
        }
    } else {
        quote! {}
    };

    for item in &mut input.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };
        for argument in &mut method.sig.inputs {
            if let FnArg::Typed(pat_type) = argument {
                pat_type.attrs.retain(|attr| !attr.path().is_ident("out"));
            }
        }
    }

    quote! {
        #input
        #(#generated)*
        #interface_shard
        #delegate_shard
    }
    .into()
}
