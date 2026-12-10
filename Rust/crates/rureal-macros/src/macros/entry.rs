//! `#[entry]` 的展开实现。

use crate::prelude::*;

pub(crate) fn expand(_attributes: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    let function_name = &function.sig.ident;

    quote! {
        #function

        ::rureal::module_shard!(env!("CARGO_PKG_NAME"), #function_name);

        ::rureal::sys::__rureal_module_exports! {
            AbiVersion = || ::rureal::sys::ABI_VERSION;
            Entry = |host| {
                // SAFETY: The caller of the export supplies the host ABI contract.
                unsafe {
                    ::rureal::core::entry_impl(
                        host,
                        ::rureal::core::ModuleMetadata {
                            crate_name: env!("CARGO_PKG_NAME"),
                            crate_version: env!("CARGO_PKG_VERSION"),
                        },
                    )
                }
            };
            Shutdown = ::rureal::core::shutdown_impl;
            ModuleToken = ::rureal::core::module_token;
            SelfTestPanic = ::rureal::core::panic_self_test_impl;
            SelfTest = ::rureal::core::self_test_impl;
            ActiveCalls = ::rureal::core::active_calls;
        }
    }
    .into()
}
