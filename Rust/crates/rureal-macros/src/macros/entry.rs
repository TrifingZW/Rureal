//! `#[entry]` 的展开实现。

use crate::prelude::*;

/// `#[entry]` 的可选参数。
///
/// 缺省使用 `ue` 门面（新工作区默认入口）；重命名依赖时显式写
/// `#[entry(bindings = <别名>)]`，把最终 cdylib 的 ABI 指纹导出交给入口宏。
#[derive(Default)]
struct EntryArgs {
    bindings: Option<Path>,
}

impl Parse for EntryArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            if key != "bindings" {
                return Err(syn::Error::new(
                    key.span(),
                    format!("unknown #[entry] argument '{key}'; expected `bindings = <path>`"),
                ));
            }
            if args.bindings.is_some() {
                return Err(syn::Error::new(key.span(), "duplicate #[entry] argument 'bindings'"));
            }
            input.parse::<syn::Token![=]>()?;
            let path: Path = input.parse()?;
            args.bindings = Some(path);
            if input.is_empty() {
                break;
            }
            input.parse::<syn::Token![,]>()?;
        }
        Ok(args)
    }
}

pub(crate) fn expand(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let args = parse_macro_input!(attributes as EntryArgs);
    let function = parse_macro_input!(item as ItemFn);
    expand_tokens(&args, &function).into()
}

fn expand_tokens(args: &EntryArgs, function: &ItemFn) -> TokenStream2 {
    let function_name = &function.sig.ident;
    let default_bindings: Path = syn::parse_quote!(ue);
    let bindings = args.bindings.as_ref().unwrap_or(&default_bindings);
    let fingerprint_export = quote! {
        /// 返回以 NUL 结尾的静态 ABI 指纹字符串指针；每个 cdylib 恰好导出一次。
        #[unsafe(no_mangle)]
        pub extern "C" fn rureal_generated_abi_fingerprint() -> *const ::core::ffi::c_char {
            #bindings::abi::RUREAL_ABI_FINGERPRINT_NUL
                .as_ptr()
                .cast::<::core::ffi::c_char>()
        }

        const _: ::rureal::sys::FingerprintFn = rureal_generated_abi_fingerprint;
    };

    quote! {
        #function

        #fingerprint_export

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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(source: &str) -> syn::Result<EntryArgs> {
        syn::parse_str::<EntryArgs>(source)
    }

    #[test]
    fn defaults_to_ue_and_accepts_renamed_bindings_path() {
        assert!(parse_args("").expect("empty").bindings.is_none());
        let alias = parse_args("bindings = my_ue").expect("alias");
        assert_eq!(alias.bindings.expect("path").to_token_stream().to_string(), "my_ue");
        let path = parse_args("bindings = ::ue,").expect("trailing comma");
        assert_eq!(path.bindings.expect("path").to_token_stream().to_string(), ":: ue");
    }

    #[test]
    fn rejects_unknown_and_duplicate_arguments() {
        for (source, expected) in [
            ("alias = ue", "unknown #[entry] argument"),
            ("bindings = ue, bindings = ue", "duplicate #[entry] argument"),
            ("bindings =", "unexpected end of input"),
        ] {
            let error = parse_args(source).err().expect("invalid entry args");
            assert!(error.to_string().contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn expansion_exports_fingerprint_by_default_and_with_bindings_override() {
        let item: syn::ItemFn = syn::parse_quote! {
            fn on_load(_context: &mut ::rureal::core::InitContext) {}
        };
        let default = expand_tokens(&EntryArgs::default(), &item).to_string();
        assert_eq!(default.matches("rureal_generated_abi_fingerprint").count(), 2, "{default}");
        assert!(default.contains("ue :: abi :: RUREAL_ABI_FINGERPRINT_NUL"), "{default}");
        assert!(default.contains("FingerprintFn"), "{default}");

        let args = parse_args("bindings = my_ue").expect("args");
        let modern = expand_tokens(&args, &item).to_string();
        assert_eq!(modern.matches("rureal_generated_abi_fingerprint").count(), 2, "{modern}");
        assert!(modern.contains("my_ue :: abi :: RUREAL_ABI_FINGERPRINT_NUL"), "{modern}");
        assert!(modern.contains("FingerprintFn"), "{modern}");
    }
}
