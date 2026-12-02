//! `#[ufunction]` 与 `#[uapi]` 的展开实现。

use crate::args::FunctionArgs;
use crate::emit::{FunctionOptions, build_function};
use crate::metadata::Metadata;
use crate::prelude::*;
use crate::util::{c_lit, event_mapping, impl_self_type, pascal_case};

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
        let parsed = match attribute.meta {
            syn::Meta::List(list) => match syn::parse2::<FunctionArgs>(list.tokens) {
                Ok(parsed) => parsed,
                Err(error) => return error.to_compile_error().into(),
            },
            _ => FunctionArgs::default(),
        };
        overrides.push((method.sig.ident.to_string(), parsed));
    }

    let mut generated = Vec::new();
    for item in &input.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };

        if method.sig.receiver().is_none()
            && (args.event || args.server || args.client || args.multicast || args.with_validation)
        {
            return syn::Error::new(
                method.sig.ident.span(),
                "static functions cannot be events, RPCs or validated RPCs",
            )
            .to_compile_error()
            .into();
        }

        let method_name = &method.sig.ident;
        let method_args = overrides
            .iter()
            .find(|(name, _)| name == &method_name.to_string())
            .map(|(_, extra)| args.clone().merged(extra))
            .unwrap_or_else(|| args.clone());
        let args = &method_args;
        let _enum_overrides = crate::types::enum_overrides(&args.enums);
        let validate_name = format_ident!("validate_{}", method_name);
        if args.with_validation && method_name.to_string().starts_with("validate_") {
            continue;
        }

        let ue_name = args.name.clone().unwrap_or_else(|| pascal_case(method_name));

        let mut flags = 1u32;
        if method.sig.receiver().is_none() {
            flags |= STATIC_FUNCTION_FLAG;
        }
        if args.pure {
            flags |= 8;
        }
        if args.event {
            flags |= 2 | 16;
        }
        if args.implementable {
            flags |= 65536;
        }
        let rpc_modes = [args.server, args.client, args.multicast]
            .into_iter()
            .filter(|enabled| *enabled)
            .count();
        if rpc_modes > 1 {
            return syn::Error::new(
                Span::call_site(),
                "#[ufunction] accepts at most one of server/client/multicast",
            )
            .to_compile_error()
            .into();
        }
        if args.server {
            flags |= 32;
        }
        if args.client {
            flags |= 64;
        }
        if args.multicast {
            flags |= 128;
        }
        if args.reliable {
            flags |= 256;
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
        if args.with_validation {
            flags |= 16384;
        }

        let validate_method = if args.with_validation {
            let Some(validate) = input.items.iter().find_map(|item| match item {
                ImplItem::Fn(candidate) if candidate.sig.ident == validate_name => Some(candidate),
                _ => None,
            }) else {
                return syn::Error::new(
                    method.sig.ident.span(),
                    format!(
                        "#[ufunction(with_validation)] requires a companion method '{validate_name}'"
                    ),
                )
                .to_compile_error()
                .into();
            };
            Some(validate)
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

    quote! {
        #input
        #(#generated)*
    }
    .into()
}

pub(crate) fn expand_uapi(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemImpl);
    let args = parse_macro_input!(attributes as FunctionArgs);
    let _enum_overrides = crate::types::enum_overrides(&args.enums);

    let Some((_, trait_path, _)) = input.trait_.clone() else {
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

        let method_name = method.sig.ident.to_string();
        let (ue_name, flags, is_interface, is_delegate) =
            match event_mapping(&trait_name, &method_name) {
                Some((ue_name, flags)) => (ue_name.to_string(), flags, false, false),
                None if trait_name.starts_with('I') => {
                    (pascal_case(&method.sig.ident), 1 | 2 | 16, true, false)
                }
                None => {
                    let property = pascal_case(&method.sig.ident);
                    (property, 1 | 2 | 16, false, true)
                }
            };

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

        if is_interface {
            interface_impl = true;
        }
        if is_delegate {
            delegate_impl = true;
            delegate_property = Some(ue_name.clone());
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

    quote! {
        #input
        #(#generated)*
        #interface_shard
        #delegate_shard
    }
    .into()
}
