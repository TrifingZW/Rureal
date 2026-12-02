//! 属性参数解析器。

use crate::metadata::{Metadata, meta_value_string, parse_meta_entry, push_sugar};
use crate::prelude::*;
use syn::ext::IdentExt;

pub(crate) struct UClassArgs {
    pub(crate) name: Option<syn::LitStr>,
    pub(crate) base: Option<syn::LitStr>,
    pub(crate) config_name: Option<syn::LitStr>,
    pub(crate) class_flags: u32,
    pub(crate) custom_replication: bool,
    pub(crate) components: Vec<ComponentSpec>,
    pub(crate) override_components: Vec<ComponentSpec>,
    pub(crate) delegates: Vec<DelegateSpec>,
    pub(crate) single_delegates: Vec<DelegateSpec>,
    pub(crate) metadata: Metadata,
}

pub(crate) struct ComponentSpec {
    pub(crate) ident: Ident,
    pub(crate) class_path: String,
}

pub(crate) struct DelegateSpec {
    pub(crate) ident: Ident,
    pub(crate) signature: String,
}

impl Parse for UClassArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self {
            name: None,
            base: None,
            config_name: None,
            class_flags: 0,
            custom_replication: false,
            components: Vec::new(),
            override_components: Vec::new(),
            delegates: Vec::new(),
            single_delegates: Vec::new(),
            metadata: Metadata::default(),
        };

        while !input.is_empty() {
            let key: Ident = input.call(Ident::parse_any)?;

            if !input.peek(Token![=]) {
                let option = key.to_string();
                if option == "meta" || option == "metadata" {
                    let content;
                    syn::parenthesized!(content in input);
                    let entries = content.parse_terminated(syn::MetaNameValue::parse, Token![,])?;
                    for entry in entries {
                        let key = entry
                            .path
                            .segments
                            .last()
                            .map(|segment| segment.ident.to_string())
                            .unwrap_or_default();
                        args.metadata.push(&key, meta_value_string(&entry.value)?);
                    }
                    if input.peek(Token![,]) {
                        input.parse::<Token![,]>()?;
                    }
                    continue;
                }
                if option == "custom_replication" {
                    args.custom_replication = true;
                    if input.peek(Token![,]) {
                        input.parse::<Token![,]>()?;
                    }
                    continue;
                }

                args.class_flags |= match option.as_str() {
                    "abstract" => 1 << 0,
                    "default_config" => 1 << 1,
                    "config" => 1 << 2,
                    "transient" => 1 << 3,
                    "optional" => 1 << 4,
                    "not_placeable" => 1 << 5,
                    "per_object_config" => 1 << 6,
                    "edit_inline_new" => 1 << 7,
                    "collapse_categories" => 1 << 8,
                    "const" => 1 << 9,
                    "default_to_instanced" => 1 << 10,
                    "hidden" => 1 << 11,
                    "hide_drop_down" => 1 << 12,
                    "global_user_config" => 1 << 13,
                    "deprecated" => 1 << 14,
                    "minimal_api" => 1 << 15,
                    "required_api" => 1 << 16,
                    "config_do_not_check_defaults" => 1 << 17,
                    "project_user_config" => 1 << 18,
                    "needs_deferred_dependency_loading" => 1 << 19,
                    "matched_serializers" => 1 << 20,
                    other => {
                        return Err(syn::Error::new(
                            key.span(),
                            format!("unsupported #[uclass] option '{other}'"),
                        ));
                    }
                };

                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                }
                continue;
            }

            input.parse::<Token![=]>()?;

            match key.to_string().as_str() {
                "name" => args.name = Some(input.parse()?),
                "base" => args.base = Some(input.parse()?),
                "config_name" | "config_file" => args.config_name = Some(input.parse()?),
                "components" => {
                    let content;
                    braced!(content in input);
                    while !content.is_empty() {
                        let ident: Ident = content.parse()?;
                        content.parse::<Token![:]>()?;
                        let path: syn::LitStr = content.parse()?;
                        args.components.push(ComponentSpec {
                            ident,
                            class_path: path.value(),
                        });

                        if content.peek(Token![,]) {
                            content.parse::<Token![,]>()?;
                        }
                    }
                }
                "override_components" => {
                    let content;
                    braced!(content in input);
                    while !content.is_empty() {
                        let ident: Ident = content.parse()?;
                        content.parse::<Token![:]>()?;
                        let path: syn::LitStr = content.parse()?;
                        args.override_components.push(ComponentSpec {
                            ident,
                            class_path: path.value(),
                        });

                        if content.peek(Token![,]) {
                            content.parse::<Token![,]>()?;
                        }
                    }
                }
                "delegates" => {
                    let content;
                    braced!(content in input);
                    while !content.is_empty() {
                        let ident: Ident = content.parse()?;
                        content.parse::<Token![:]>()?;
                        let signature: syn::LitStr = content.parse()?;
                        args.delegates.push(DelegateSpec {
                            ident,
                            signature: signature.value(),
                        });

                        if content.peek(Token![,]) {
                            content.parse::<Token![,]>()?;
                        }
                    }
                }
                "single_delegates" => {
                    let content;
                    braced!(content in input);
                    while !content.is_empty() {
                        let ident: Ident = content.parse()?;
                        content.parse::<Token![:]>()?;
                        let signature: syn::LitStr = content.parse()?;
                        args.single_delegates.push(DelegateSpec {
                            ident,
                            signature: signature.value(),
                        });

                        if content.peek(Token![,]) {
                            content.parse::<Token![,]>()?;
                        }
                    }
                }
                other => {
                    let value: Expr = input.parse()?;
                    if push_sugar(&mut args.metadata, other, &value)? {
                        if input.peek(Token![,]) {
                            input.parse::<Token![,]>()?;
                        }
                        continue;
                    }
                    return Err(syn::Error::new(
                        key.span(),
                        format!("unsupported #[uclass] option '{other}'"),
                    ));
                }
            }

            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(args)
    }
}

struct DefaultList(Vec<(String, String)>);

impl Parse for DefaultList {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut entries = Vec::new();
        while !input.is_empty() {
            let ident: Ident = input.call(Ident::parse_any)?;
            input.parse::<Token![=]>()?;
            let value: Expr = input.parse()?;
            entries.push((ident.to_string(), meta_value_string(&value)?));
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(Self(entries))
    }
}

struct EnumList(Vec<(String, String)>);

impl Parse for EnumList {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut entries = Vec::new();
        while !input.is_empty() {
            let ident: Ident = input.call(Ident::parse_any)?;
            input.parse::<Token![=]>()?;
            let path: syn::LitStr = input.parse()?;
            entries.push((ident.to_string(), path.value()));
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(Self(entries))
    }
}

#[derive(Clone, Default)]
pub(crate) struct FunctionArgs {
    pub(crate) pure: bool,
    pub(crate) event: bool,
    pub(crate) implementable: bool,
    pub(crate) server: bool,
    pub(crate) client: bool,
    pub(crate) multicast: bool,
    pub(crate) reliable: bool,
    pub(crate) internal: bool,
    pub(crate) exec: bool,
    pub(crate) authority_only: bool,
    pub(crate) cosmetic: bool,
    pub(crate) call_in_editor: bool,
    pub(crate) with_validation: bool,
    pub(crate) name: Option<String>,
    pub(crate) return_class: Option<String>,
    pub(crate) enums: Vec<(String, String)>,
    pub(crate) defaults: Vec<(String, String)>,
    pub(crate) metadata: Metadata,
}

impl FunctionArgs {
    /// 将块级选项与单个方法上的 `#[ufunction(...)]` 选项合并。
    pub(crate) fn merged(mut self, extra: &Self) -> Self {
        self.pure |= extra.pure;
        self.event |= extra.event;
        self.implementable |= extra.implementable;
        self.server |= extra.server;
        self.client |= extra.client;
        self.multicast |= extra.multicast;
        self.reliable |= extra.reliable;
        self.internal |= extra.internal;
        self.exec |= extra.exec;
        self.authority_only |= extra.authority_only;
        self.cosmetic |= extra.cosmetic;
        self.call_in_editor |= extra.call_in_editor;
        self.with_validation |= extra.with_validation;

        if extra.name.is_some() {
            self.name.clone_from(&extra.name);
        }
        if extra.return_class.is_some() {
            self.return_class.clone_from(&extra.return_class);
        }
        self.enums.extend(extra.enums.iter().cloned());
        self.defaults.extend(extra.defaults.iter().cloned());
        for (key, value) in extra.metadata.entries() {
            self.metadata.push(key, value.clone());
        }
        self
    }
}

impl Parse for FunctionArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self {
            pure: false,
            event: false,
            implementable: false,
            server: false,
            client: false,
            multicast: false,
            reliable: false,
            internal: false,
            exec: false,
            authority_only: false,
            cosmetic: false,
            call_in_editor: false,
            with_validation: false,
            name: None,
            return_class: None,
            enums: Vec::new(),
            defaults: Vec::new(),
            metadata: Metadata::default(),
        };

        if input.is_empty() {
            return Ok(args);
        }

        while !input.is_empty() {
            let meta: Meta = input.parse()?;
            match meta {
                Meta::Path(path) => {
                    let name = path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string())
                        .unwrap_or_default();
                    match name.as_str() {
                        "pure" => args.pure = true,
                        "event" => args.event = true,
                        "implementable" | "blueprint_implementable_event" => {
                            args.implementable = true;
                            args.event = true;
                        }
                        "server" => args.server = true,
                        "client" => args.client = true,
                        "multicast" => args.multicast = true,
                        "reliable" => args.reliable = true,
                        "internal" | "blueprint_internal_use_only" => args.internal = true,
                        "exec" => args.exec = true,
                        "authority_only" | "blueprint_authority_only" => args.authority_only = true,
                        "cosmetic" | "blueprint_cosmetic" => args.cosmetic = true,
                        "call_in_editor" => args.call_in_editor = true,
                        "with_validation" | "validate" => args.with_validation = true,
                        other => {
                            return Err(syn::Error::new(
                                path.span(),
                                format!("unsupported #[ufunction] option '{other}'"),
                            ));
                        }
                    }
                }
                Meta::NameValue(value) => {
                    let name = value
                        .path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string())
                        .unwrap_or_default();
                    if name == "return_class" || name == "returns" {
                        if let Expr::Lit(ExprLit {
                            lit: Lit::Str(text),
                            ..
                        }) = &value.value
                        {
                            args.return_class = Some(text.value());
                        } else {
                            return Err(syn::Error::new(
                                value.value.span(),
                                "return class override must be a string literal",
                            ));
                        }
                        if input.peek(Token![,]) {
                            input.parse::<Token![,]>()?;
                        }
                        continue;
                    }
                    if name != "name" {
                        if push_sugar(&mut args.metadata, &name, &value.value)? {
                            if input.peek(Token![,]) {
                                input.parse::<Token![,]>()?;
                            }
                            continue;
                        }
                        return Err(syn::Error::new(
                            value.path.span(),
                            format!("unsupported #[ufunction] option '{name}'"),
                        ));
                    }
                    if let Expr::Lit(ExprLit {
                        lit: Lit::Str(text),
                        ..
                    }) = &value.value
                    {
                        args.name = Some(text.value());
                    } else {
                        return Err(syn::Error::new(
                            value.value.span(),
                            "function name override must be a string literal",
                        ));
                    }
                }
                Meta::List(list) => {
                    let name = list
                        .path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string())
                        .unwrap_or_default();
                    if name == "enums" || name == "enum_paths" {
                        let EnumList(entries) = list.parse_args::<EnumList>()?;
                        args.enums.extend(entries);
                        if input.peek(Token![,]) {
                            input.parse::<Token![,]>()?;
                        }
                        continue;
                    }
                    if name == "defaults" {
                        let DefaultList(entries) = list.parse_args::<DefaultList>()?;
                        args.defaults.extend(entries);
                        if input.peek(Token![,]) {
                            input.parse::<Token![,]>()?;
                        }
                        continue;
                    }
                    if name != "meta" && name != "metadata" {
                        return Err(syn::Error::new(
                            list.span(),
                            "nested #[ufunction] options are not supported",
                        ));
                    }
                    for (key, value) in parse_meta_entry(&list)? {
                        args.metadata.push(&key, value);
                    }
                }
            }

            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(args)
    }
}

pub(crate) struct TypeArgs {
    pub(crate) name: Option<syn::LitStr>,
    pub(crate) path: Option<syn::LitStr>,
    pub(crate) cannot_implement_in_blueprint: bool,
    pub(crate) enums: Vec<(String, String)>,
    pub(crate) metadata: Metadata,
}

impl Parse for TypeArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self {
            name: None,
            path: None,
            cannot_implement_in_blueprint: false,
            enums: Vec::new(),
            metadata: Metadata::default(),
        };

        while !input.is_empty() {
            let key: Ident = input.call(Ident::parse_any)?;
            if !input.peek(Token![=]) {
                let option = key.to_string();
                if option == "enums" || option == "enum_paths" {
                    let content;
                    syn::braced!(content in input);
                    while !content.is_empty() {
                        let ident: Ident = content.call(Ident::parse_any)?;
                        content.parse::<Token![=]>()?;
                        let path: syn::LitStr = content.parse()?;
                        args.enums.push((ident.to_string(), path.value()));
                        if content.peek(Token![,]) {
                            content.parse::<Token![,]>()?;
                        }
                    }
                    if input.peek(Token![,]) {
                        input.parse::<Token![,]>()?;
                    }
                    continue;
                }
                if option == "meta" || option == "metadata" {
                    let content;
                    syn::parenthesized!(content in input);
                    let entries = content.parse_terminated(syn::MetaNameValue::parse, Token![,])?;
                    for entry in entries {
                        let entry_key = entry
                            .path
                            .segments
                            .last()
                            .map(|segment| segment.ident.to_string())
                            .unwrap_or_default();
                        args.metadata.push(&entry_key, meta_value_string(&entry.value)?);
                    }
                    if input.peek(Token![,]) {
                        input.parse::<Token![,]>()?;
                    }
                    continue;
                }

                match option.as_str() {
                    "cannot_implement_in_blueprint" => args.cannot_implement_in_blueprint = true,
                    other => {
                        return Err(syn::Error::new(
                            key.span(),
                            format!("unsupported type option '{other}'"),
                        ));
                    }
                }

                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                }
                continue;
            }

            input.parse::<Token![=]>()?;
            let key_name = key.to_string();
            match key_name.as_str() {
                "name" => args.name = Some(input.parse()?),
                "path" => args.path = Some(input.parse()?),
                other => {
                    let value: Expr = input.parse()?;
                    if push_sugar(&mut args.metadata, other, &value)? {
                        if input.peek(Token![,]) {
                            input.parse::<Token![,]>()?;
                        }
                        continue;
                    }
                    return Err(syn::Error::new(
                        key.span(),
                        format!("unsupported type option '{other}'"),
                    ));
                }
            }

            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(args)
    }
}
