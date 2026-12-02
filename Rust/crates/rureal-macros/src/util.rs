//! 宏共用的标识符、字面量与表达式辅助函数。

use crate::prelude::*;

pub(crate) fn impl_self_type(input: &ItemImpl) -> Option<Type> {
    Some((*input.self_ty).clone())
}

pub(crate) fn event_mapping(trait_name: &str, method_name: &str) -> Option<(&'static str, u32)> {
    match (trait_name, method_name) {
        ("IActor", "begin_play") => Some(("ReceiveBeginPlay", 2)),
        ("IActor", "end_play") => Some(("ReceiveEndPlay", 2)),
        ("IActor", "tick") => Some(("ReceiveTick", 2 | 4)),
        ("IActor", "notify_actor_begin_overlap") => Some(("ReceiveActorBeginOverlap", 2)),
        ("IActor", "notify_actor_end_overlap") => Some(("ReceiveActorEndOverlap", 2)),
        ("IActor", "notify_actor_destroyed") => Some(("ReceiveDestroyed", 2)),
        ("IObject", "begin_play") => Some(("ReceiveBeginPlay", 2)),
        ("IEngineSubsystem", "initialize") => Some(("ReceiveInitialize", 2)),
        ("IEngineSubsystem", "deinitialize") => Some(("ReceiveDeinitialize", 2)),
        ("IEngineSubsystem", "tick") => Some(("ReceiveTick", 2 | 4)),
        ("IGameInstanceSubsystem", "initialize") => Some(("ReceiveInitialize", 2)),
        ("IGameInstanceSubsystem", "deinitialize") => Some(("ReceiveDeinitialize", 2)),
        ("IGameInstanceSubsystem", "tick") => Some(("ReceiveTick", 2 | 4)),
        ("ILocalPlayerSubsystem", "initialize") => Some(("ReceiveInitialize", 2)),
        ("ILocalPlayerSubsystem", "deinitialize") => Some(("ReceiveDeinitialize", 2)),
        ("ILocalPlayerSubsystem", "tick") => Some(("ReceiveTick", 2 | 4)),
        ("ILocalPlayerSubsystem", "player_controller_changed") => {
            Some(("ReceivePlayerControllerChanged", 2))
        }
        ("IWorldSubsystem", "initialize") => Some(("ReceiveInitialize", 2)),
        ("IWorldSubsystem", "deinitialize") => Some(("ReceiveDeinitialize", 2)),
        ("IWorldSubsystem", "tick") => Some(("ReceiveTick", 2 | 4)),
        ("IWorldSubsystem", "world_begin_play") => Some(("ReceiveWorldBeginPlay", 2)),
        ("IWorldSubsystem", "world_components_updated") => {
            Some(("ReceiveWorldComponentsUpdated", 2))
        }
        ("IAsyncAction", "activate") => Some(("ReceiveActivate", 2)),
        ("IAsyncAction", "cancel") => Some(("ReceiveCancel", 2)),
        ("IEditorSubsystem", "should_create_subsystem") => Some(("K2_ShouldCreateSubsystem", 2)),
        ("IEditorSubsystem", "initialize") => Some(("ReceiveInitialize", 2)),
        ("IEditorSubsystem", "deinitialize") => Some(("ReceiveDeinitialize", 2)),
        _ => None,
    }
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

pub(crate) fn expr_to_i64(expr: &Expr) -> syn::Result<i64> {
    match expr {
        Expr::Lit(ExprLit {
            lit,
            ..
        }) => match lit {
            Lit::Int(value) => value.base10_parse::<i64>(),
            other => {
                Err(syn::Error::new(other.span(), "enum discriminants must be integer literals"))
            }
        },
        Expr::Unary(unary) if matches!(unary.op, UnOp::Neg(_)) => Ok(-expr_to_i64(&unary.expr)?),
        other => Err(syn::Error::new(other.span(), "enum discriminants must be integer literals")),
    }
}

pub(crate) fn expr_to_f64(expr: &Expr) -> syn::Result<f64> {
    match expr {
        Expr::Lit(ExprLit {
            lit,
            ..
        }) => match lit {
            Lit::Int(value) => value.base10_parse::<f64>(),
            Lit::Float(value) => value.base10_parse::<f64>(),
            Lit::Bool(value) => Ok(if value.value {
                1.0
            } else {
                0.0
            }),
            other => Err(syn::Error::new(
                other.span(),
                "default value must be a number, bool or string literal",
            )),
        },
        Expr::Unary(unary) if matches!(unary.op, UnOp::Neg(_)) => Ok(-expr_to_f64(&unary.expr)?),
        other => Err(syn::Error::new(
            other.span(),
            "default value must be a number, bool or string literal",
        )),
    }
}

/// 校验脚本类型名是否符合 UE 对象家族前缀要求。
pub(crate) fn validate_prefixed_name(name: &str, prefix: char, span: Span) -> syn::Result<()> {
    if name.starts_with(prefix) && name.len() > 1 {
        return Ok(());
    }

    Err(syn::Error::new(span, format!("script type name '{name}' must start with '{prefix}'")))
}

/// 校验显式描述符路径是否指向声明的类型名。
pub(crate) fn validate_type_path(path: &str, name: &str, span: Span) -> syn::Result<()> {
    let Some(separator) = path.rfind('.') else {
        return Err(syn::Error::new(
            span,
            format!("descriptor path '{path}' must use the /Script/<module>.<Name> form"),
        ));
    };

    if &path[separator + 1..] == name {
        Ok(())
    } else {
        Err(syn::Error::new(span, format!("descriptor path '{path}' must end with '.{name}'")))
    }
}

pub(crate) fn pascal_case(ident: &Ident) -> String {
    let mut output = String::new();
    let mut uppercase = true;

    for character in ident.to_string().chars() {
        if character == '_' {
            uppercase = true;
            continue;
        }

        if uppercase {
            output.extend(character.to_uppercase());
            uppercase = false;
        } else {
            output.push(character);
        }
    }

    output
}

/// 由任意 UTF-8 文本生成 Rust C 字符串字面量。
pub(crate) fn c_lit(value: &str) -> TokenStream2 {
    let mut literal = String::from("c\"");
    for byte in value.as_bytes() {
        match byte {
            b'\\' => literal.push_str("\\\\"),
            b'"' => literal.push_str("\\\""),
            0x20..=0x7e => literal.push(*byte as char),
            other => literal.push_str(&format!("\\x{other:02x}")),
        }
    }
    literal.push_str("\".as_ptr()");

    literal.parse().expect("escaped C string literal is always valid")
}
