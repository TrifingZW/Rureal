//! `#[umodule]` 的展开实现。

use crate::prelude::*;
use crate::util::impl_self_type;

pub(crate) fn expand(_attributes: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemImpl);
    let Some(self_ty) = impl_self_type(&input) else {
        return syn::Error::new(input.span(), "#[umodule] requires an impl block")
            .to_compile_error()
            .into();
    };

    let mut has_startup = false;
    let mut has_shutdown = false;
    for item in &input.items {
        if let ImplItem::Fn(method) = item {
            match method.sig.ident.to_string().as_str() {
                "startup" => has_startup = true,
                "shutdown" => has_shutdown = true,
                _ => {}
            }
        }
    }

    if !has_startup || !has_shutdown {
        return syn::Error::new(
            input.span(),
            "#[umodule] requires startup(&mut self) and shutdown(&mut self)",
        )
        .to_compile_error()
        .into();
    }

    quote! {
        #input

        const _: () = {
            static __RUREAL_MODULE_STATE: ::std::sync::OnceLock<
                ::std::sync::Mutex<::core::option::Option<#self_ty>>,
            > = ::std::sync::OnceLock::new();

            fn __rureal_module_startup(_context: &mut ::rureal::core::InitContext) {
                let mut value = <#self_ty as ::core::default::Default>::default();
                value.startup();
                let state = __RUREAL_MODULE_STATE.get_or_init(|| ::std::sync::Mutex::new(None));
                match state.lock() {
                    Ok(mut slot) => *slot = Some(value),
                    Err(poisoned) => *poisoned.into_inner() = Some(value),
                }
            }

            fn __rureal_module_shutdown() {
                let Some(state) = __RUREAL_MODULE_STATE.get() else {
                    return;
                };
                let mut value = match state.lock() {
                    Ok(mut slot) => slot.take(),
                    Err(poisoned) => poisoned.into_inner().take(),
                };
                if let Some(value) = value.as_mut() {
                    value.shutdown();
                }
            }

            ::rureal::module_shard!(stringify!(#self_ty), __rureal_module_startup);
            ::rureal::module_shutdown_shard!(__rureal_module_shutdown);
        };
    }
    .into()
}
