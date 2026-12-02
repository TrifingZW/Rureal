//! `#[entry]` 的展开实现。

use crate::prelude::*;

pub(crate) fn expand(_attributes: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    let function_name = &function.sig.ident;

    quote! {
        #function

        ::rureal::module_shard!(env!("CARGO_PKG_NAME"), #function_name);

        #[unsafe(no_mangle)]
        pub extern "C" fn rureal_abi_version() -> i32 {
            ::rureal::sys::ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rureal_entry(host: *const ::rureal::sys::RsHostTable) -> i32 {
            ::rureal::core::entry_impl(
                host,
                ::rureal::core::ModuleMetadata {
                    crate_name: env!("CARGO_PKG_NAME"),
                    crate_version: env!("CARGO_PKG_VERSION"),
                },
            )
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rureal_shutdown() {
            ::rureal::core::shutdown_impl()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rureal_self_test_panic() -> i32 {
            ::rureal::core::panic_self_test_impl()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rureal_self_test(op: u32, arg: u64) -> i32 {
            ::rureal::core::self_test_impl(op, arg)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rureal_active_calls() -> u32 {
            ::rureal::core::active_calls()
        }
    }
    .into()
}
