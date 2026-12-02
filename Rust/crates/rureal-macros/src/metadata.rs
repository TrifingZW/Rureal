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

    /// 读取 `#[meta(...)]`/`#[metadata(...)]` 属性，并合并文档注释。
    pub(crate) fn apply_attributes(&mut self, attrs: &[Attribute]) {
        for attribute in attrs {
            if !(attribute.path().is_ident("meta") || attribute.path().is_ident("metadata")) {
                continue;
            }
            let Meta::List(list) = &attribute.meta else {
                continue;
            };
            if let Ok(entries) = parse_meta_entry(list) {
                for (key, value) in entries {
                    self.push(&key, value);
                }
            }
        }
        self.apply_docs(attrs);
    }

    /// 将文档注释转换为 ToolTip，仅当未显式提供时生效。
    pub(crate) fn apply_docs(&mut self, attrs: &[Attribute]) {
        if let Some(text) = doc_text(attrs) {
            self.push_default("ToolTip", text);
        }
    }
}

/// 将 Rust 风格的小写选项名映射为 UE 元数据键。
pub(crate) fn canonical_key(name: &str) -> String {
    match name {
        "display_name" => "DisplayName".to_string(),
        "category" => "Category".to_string(),
        "tooltip" => "ToolTip".to_string(),
        "short_tooltip" => "ShortToolTip".to_string(),
        "edit_condition" => "EditCondition".to_string(),
        "edit_condition_hides" => "EditConditionHides".to_string(),
        "inline_edit_condition_toggle" => "InlineEditConditionToggle".to_string(),
        "clamp_min" => "ClampMin".to_string(),
        "clamp_max" => "ClampMax".to_string(),
        "ui_min" => "UIMin".to_string(),
        "ui_max" => "UIMax".to_string(),
        "allowed_classes" => "AllowedClasses".to_string(),
        "display_priority" => "DisplayPriority".to_string(),
        "keywords" => "Keywords".to_string(),
        "advanced_display" => "AdvancedDisplay".to_string(),
        "world_context" => "WorldContext".to_string(),
        "unsafe_during_actor_construction" => "UnsafeDuringActorConstruction".to_string(),
        "blueprint_protected" => "BlueprintProtected".to_string(),
        "blueprint_thread_safe" => "BlueprintThreadSafe".to_string(),
        "default_to_self" => "DefaultToSelf".to_string(),
        "hide_self_pin" => "HideSelfPin".to_string(),
        "compact_node_title" => "CompactNodeTitle".to_string(),
        "deprecated_function" => "DeprecatedFunction".to_string(),
        "deprecation_message" => "DeprecationMessage".to_string(),
        "script_name" => "ScriptName".to_string(),
        "script_method" => "ScriptMethod".to_string(),
        "script_operator" => "ScriptOperator".to_string(),
        "deprecated_property" => "DeprecatedProperty".to_string(),
        "allowed_types" => "AllowedTypes".to_string(),
        "must_implement" => "MustImplement".to_string(),
        "blueprint_spawnable_component" => "BlueprintSpawnableComponent".to_string(),
        "child_cannot_tick" => "ChildCannotTick".to_string(),
        "child_can_tick" => "ChildCanTick".to_string(),
        "deprecated_node" => "DeprecatedNode".to_string(),
        "dont_use_generic_spawn_object" => "DontUseGenericSpawnObject".to_string(),
        "exposed_async_proxy" => "ExposedAsyncProxy".to_string(),
        "ignore_category_keywords_in_subclasses" => {
            "IgnoreCategoryKeywordsInSubclasses".to_string()
        }
        "is_blueprint_base" => "IsBlueprintBase".to_string(),
        "kismet_hide_overrides" => "KismetHideOverrides".to_string(),
        "prohibited_interfaces" => "ProhibitedInterfaces".to_string(),
        "restricted_to_classes" => "RestrictedToClasses".to_string(),
        "show_world_context_pin" => "ShowWorldContextPin".to_string(),
        "uses_hierarchy" => "UsesHierarchy".to_string(),
        "bitflags" => "Bitflags".to_string(),
        "experimental" => "Experimental".to_string(),
        "cannot_implement_interface_in_blueprint" => {
            "CannotImplementInterfaceInBlueprint".to_string()
        }
        "has_native_break" => "HasNativeBreak".to_string(),
        "has_native_make" => "HasNativeMake".to_string(),
        "hidden_by_default" => "HiddenByDefault".to_string(),
        "array_parm" => "ArrayParm".to_string(),
        "array_type_dependent_params" => "ArrayTypeDependentParams".to_string(),
        "auto_create_ref_term" => "AutoCreateRefTerm".to_string(),
        "blueprint_autocast" => "BlueprintAutocast".to_string(),
        "callable_without_world_context" => "CallableWithoutWorldContext".to_string(),
        "commutative_associative_binary_operator" => {
            "CommutativeAssociativeBinaryOperator".to_string()
        }
        "custom_structure_param" => "CustomStructureParam".to_string(),
        "determines_output_type" => "DeterminesOutputType".to_string(),
        "expand_enum_as_execs" => "ExpandEnumAsExecs".to_string(),
        "hide_pin" => "HidePin".to_string(),
        "latent" => "Latent".to_string(),
        "latent_info" => "LatentInfo".to_string(),
        "get_by_ref" => "GetByRef".to_string(),
        "bind_widget" => "BindWidget".to_string(),
        "bind_widget_optional" => "BindWidgetOptional".to_string(),
        "bind_widget_anim" => "BindWidgetAnim".to_string(),
        "bind_widget_anim_optional" => "BindWidgetAnimOptional".to_string(),
        "return_display_name" => "ReturnDisplayName".to_string(),
        "display_after" => "DisplayAfter".to_string(),
        "allow_private_access" => "AllowPrivateAccess".to_string(),
        "no_reset_to_default" => "NoResetToDefault".to_string(),
        "edit_fixed_order" => "EditFixedOrder".to_string(),
        "units" => "Units".to_string(),
        "force_units" => "ForceUnits".to_string(),
        "delta" => "Delta".to_string(),
        "linear_delta_sensitivity" => "LinearDeltaSensitivity".to_string(),
        "multiple" => "Multiple".to_string(),
        "array_clamp" => "ArrayClamp".to_string(),
        "title_property" => "TitleProperty".to_string(),
        "file_path_filter" => "FilePathFilter".to_string(),
        "relative_to_game_content_dir" => "RelativeToGameContentDir".to_string(),
        "long_package_name" => "LongPackageName".to_string(),
        "content_dir" => "ContentDir".to_string(),
        _ => name.to_string(),
    }
}

/// 该选项名是否为元数据快捷写法。
pub(crate) fn is_sugar(name: &str) -> bool {
    canonical_key(name) != name
}

/// 尝试将 `NameValue` 选项写入元数据；非快捷名称返回 `false`。
pub(crate) fn push_sugar(metadata: &mut Metadata, name: &str, value: &Expr) -> syn::Result<bool> {
    if !is_sugar(name) {
        return Ok(false);
    }
    metadata.push(&canonical_key(name), meta_value_string(value)?);
    Ok(true)
}

/// 解析 `meta(...)` 或 `metadata(...)` 列表。
pub(crate) fn parse_meta_entry(list: &syn::MetaList) -> syn::Result<Vec<(String, String)>> {
    let entries =
        list.parse_args_with(Punctuated::<syn::MetaNameValue, Token![,]>::parse_terminated)?;
    let mut result = Vec::with_capacity(entries.len());

    for entry in entries {
        let key = entry
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .ok_or_else(|| syn::Error::new(entry.path.span(), "metadata key is empty"))?;
        let value = meta_value_string(&entry.value)?;
        result.push((key, value));
    }

    Ok(result)
}

/// 把元数据值表达式转换为字符串；支持字符串、数字与布尔字面量。
pub(crate) fn meta_value_string(expr: &Expr) -> syn::Result<String> {
    match expr {
        Expr::Lit(ExprLit {
            lit,
            ..
        }) => match lit {
            Lit::Str(text) => Ok(text.value()),
            Lit::Int(value) => Ok(value.base10_digits().to_string()),
            Lit::Float(value) => Ok(value.base10_digits().to_string()),
            Lit::Bool(value) => Ok(if value.value {
                "true"
            } else {
                "false"
            }
            .to_string()),
            other => Err(syn::Error::new(
                other.span(),
                "metadata values must be string, number or bool literals",
            )),
        },
        other => Err(syn::Error::new(
            other.span(),
            "metadata values must be string, number or bool literals",
        )),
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

/// 生成元数据静态表，并返回描述符使用的指针与计数。
pub(crate) fn emit_metadata(
    metadata: &Metadata,
    counter: &mut usize,
    declarations: &mut Vec<TokenStream2>,
) -> (TokenStream2, usize) {
    if metadata.entries().is_empty() {
        return (quote! { ::core::ptr::null() }, 0);
    }

    let ident = format_ident!("__RUREAL_METADATA_{}", *counter);
    *counter += 1;
    let count = metadata.entries().len();
    let entries = metadata.entries().iter().map(|(key, value)| {
        let key = c_lit(key);
        let value = c_lit(value);
        quote! {
            ::rureal::sys::RsScriptMetadataEntry {
                key: #key,
                value: #value,
            }
        }
    });

    declarations.push(quote! {
        static #ident: [::rureal::sys::RsScriptMetadataEntry; #count] = [
            #(#entries),*
        ];
    });

    (quote! { #ident.as_ptr() }, count)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut metadata = Metadata::default();
        assert!(push_sugar(&mut metadata, "category", &parse_quote!("Gameplay")).unwrap());
        assert!(!push_sugar(&mut metadata, "unknown_key", &parse_quote!("x")).unwrap());
        assert_eq!(metadata.entries(), &[("Category".to_string(), "Gameplay".to_string())]);
    }
}
