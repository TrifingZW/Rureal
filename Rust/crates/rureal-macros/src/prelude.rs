//! 宏实现模块的公共导入。

pub(crate) use proc_macro::TokenStream;
pub(crate) use proc_macro2::{Span, TokenStream as TokenStream2};
pub(crate) use quote::{ToTokens, format_ident, quote};
pub(crate) use syn::parse::{Parse, ParseStream};
pub(crate) use syn::spanned::Spanned;
pub(crate) use syn::{
    Attribute, Expr, ExprLit, Field, Fields, FnArg, Ident, ImplItem, ItemEnum, ItemFn, ItemImpl,
    ItemStruct, ItemTrait, Lit, Meta, Pat, Path, ReturnType, Token, TraitItem, Type, UnOp, braced,
    parse_macro_input, punctuated::Punctuated,
};
