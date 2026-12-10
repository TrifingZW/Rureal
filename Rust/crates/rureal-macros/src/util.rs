//! 宏共用的标识符、字面量与表达式辅助函数。

use crate::prelude::*;

pub(crate) fn impl_self_type(input: &ItemImpl) -> Option<Type> {
    Some((*input.self_ty).clone())
}

pub(crate) fn pascal_case_from_type(pat: &Pat) -> String {
    match pat {
        Pat::Ident(ident) => pascal_case(&ident.ident),
        _ => "Value".to_string(),
    }
}

pub(crate) fn is_self_type(ty: &Type) -> bool {
    matches!(ty, Type::Path(path) if path.path.is_ident("Self"))
}

pub(crate) fn pascal_case(ident: &Ident) -> String {
    rureal_sys::syntax::reflected_name(ident)
}

/// 由任意 UTF-8 文本生成 Rust C 字符串字面量。
pub(crate) fn c_lit(value: &str) -> TokenStream2 {
    let literal = c_str_lit(value);
    quote::quote!(#literal.as_ptr())
}

pub(crate) fn c_str_lit(value: &str) -> TokenStream2 {
    let mut literal = String::from("c\"");
    for byte in value.as_bytes() {
        match byte {
            b'\\' => literal.push_str("\\\\"),
            b'"' => literal.push_str("\\\""),
            0x20..=0x7e => literal.push(*byte as char),
            other => literal.push_str(&format!("\\x{other:02x}")),
        }
    }
    literal.push('"');

    literal.parse().expect("escaped C string literal is always valid")
}
