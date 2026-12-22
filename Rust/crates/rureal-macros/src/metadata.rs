//! 引擎元数据（metadata specifiers）的解析与描述符生成。

use crate::prelude::*;
use crate::util::c_lit;

/// 有序的元数据键值集合；后写入的同名键覆盖先前的值。
#[derive(Clone, Default)]
pub(crate) struct Metadata {
    entries: Vec<(String, String)>,
}

impl Metadata {
    /// 写入一项元数据；键名按 UE 元数据规范保留大小写。
    pub(crate) fn push(&mut self, key: &str, value: String) {
        match self.entries.iter_mut().find(|(name, _)| name == key) {
            Some(entry) => entry.1 = value,
            None => self.entries.push((key.to_string(), value)),
        }
    }

    /// 当键不存在时写入；用于文档注释等低优先级来源。
    pub(crate) fn push_default(&mut self, key: &str, value: String) {
        if !self.entries.iter().any(|(name, _)| name == key) {
            self.entries.push((key.to_string(), value));
        }
    }

    /// 元数据条目。
    pub(crate) fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    /// 读取独立的元数据属性，并以文档注释补充未显式设置的提示文本。
    pub(crate) fn apply_attributes(&mut self, attrs: &[Attribute]) -> syn::Result<()> {
        for attribute in attrs {
            for (key, value) in rureal_sys::syntax::metadata_attribute(attribute)? {
                self.push(&key, value);
            }
        }
        self.apply_docs(attrs);
        Ok(())
    }

    /// 将文档注释转换为 ToolTip，仅当未显式提供时生效。
    pub(crate) fn apply_docs(&mut self, attrs: &[Attribute]) {
        if let Some(text) = doc_text(attrs) {
            self.push_default("ToolTip", text);
        }
    }
}

/// 提取 `///` 文档注释并合并为单段文本。
pub(crate) fn doc_text(attrs: &[Attribute]) -> Option<String> {
    let mut lines = Vec::new();
    for attribute in attrs {
        if !attribute.path().is_ident("doc") {
            continue;
        }
        let Meta::NameValue(value) = &attribute.meta else {
            continue;
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) = &value.value
        else {
            continue;
        };
        let line = text.value();
        let line = line.trim();
        if !line.is_empty() {
            lines.push(line.to_string());
        }
    }

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// 生成元数据静态表，并返回描述符构建器使用的静态切片引用。
pub(crate) fn emit_metadata(
    metadata: &Metadata,
    counter: &mut usize,
    declarations: &mut Vec<TokenStream2>,
) -> TokenStream2 {
    if metadata.entries().is_empty() {
        return quote! {
            &[] as &'static [::rureal::core::script::descriptor::MetadataEntry]
        };
    }

    let ident = format_ident!("__RUREAL_METADATA_{}", *counter);
    *counter += 1;
    let count = metadata.entries().len();
    let entries = metadata.entries().iter().map(|(key, value)| {
        let key = c_lit(key);
        let value = c_lit(value);
        quote! {
            ::rureal::core::script::descriptor::MetadataEntry::new(#key, #value)
        }
    });

    declarations.push(quote! {
        static #ident: [::rureal::core::script::descriptor::MetadataEntry; #count] = [
            #(#entries),*
        ];
    });

    quote! { & #ident }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rureal_sys::syntax::{canonical_key, metadata_sugar, parse_meta_entry};
    use syn::parse_quote;

    #[test]
    fn canonicalizes_known_keys() {
        assert_eq!(canonical_key("display_name"), "DisplayName");
        assert_eq!(canonical_key("clamp_min"), "ClampMin");
        assert_eq!(canonical_key("CustomKey"), "CustomKey");
    }

    #[test]
    fn parses_meta_list_entries() {
        let Meta::List(list) =
            parse_quote!(meta(EditCondition = "bEnabled", ClampMin = 0, bHidden = true))
        else {
            panic!("expected a metadata list");
        };

        let entries = parse_meta_entry(&list).expect("metadata must parse");
        assert_eq!(
            entries,
            vec![
                ("EditCondition".to_string(), "bEnabled".to_string()),
                ("ClampMin".to_string(), "0".to_string()),
                ("bHidden".to_string(), "true".to_string()),
            ]
        );
    }

    /// Standalone metadata overrides an existing value and takes priority over doc comments.
    #[test]
    fn standalone_metadata_overrides_lower_priority_values() {
        let attrs = [
            parse_quote!(#[doc = "fallback"]),
            parse_quote!(#[meta(ToolTip = "explicit", Hidden = false)]),
            parse_quote!(#[metadata(Hidden = true)]),
        ];
        let mut metadata = Metadata::default();
        metadata.push("ToolTip", "inline".to_string());
        metadata.apply_attributes(&attrs).unwrap();
        assert_eq!(
            metadata.entries(),
            &[
                ("ToolTip".to_owned(), "explicit".to_owned()),
                ("Hidden".to_owned(), "true".to_owned()),
            ],
        );
    }

    #[test]
    fn doc_comments_become_tool_tips() {
        let attributes: Vec<Attribute> = vec![
            parse_quote!(#[doc = "First line"]),
            parse_quote!(#[doc = ""]),
            parse_quote!(#[doc = "Second line"]),
        ];

        let mut metadata = Metadata::default();
        metadata.apply_docs(&attributes);
        assert_eq!(
            metadata.entries(),
            &[("ToolTip".to_string(), "First line\nSecond line".to_string())]
        );
    }

    #[test]
    fn explicit_tool_tip_wins_over_docs() {
        let attributes: Vec<Attribute> = vec![parse_quote!(#[doc = "Generated"])];
        let mut metadata = Metadata::default();
        metadata.push("ToolTip", "Hand-written".to_string());
        metadata.apply_docs(&attributes);
        assert_eq!(metadata.entries(), &[("ToolTip".to_string(), "Hand-written".to_string())]);
    }

    #[test]
    fn sugar_maps_only_known_keys() {
        assert_eq!(
            metadata_sugar("category", &parse_quote!("Gameplay")).unwrap(),
            Some(("Category".to_string(), "Gameplay".to_string())),
        );
        assert!(metadata_sugar("unknown_key", &parse_quote!("x")).unwrap().is_none());
    }
}
