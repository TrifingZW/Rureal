//! 属性参数解析器。

use crate::metadata::Metadata;
use crate::prelude::*;
use rureal_sys::syntax::ClassOptions;
pub(crate) use rureal_sys::syntax::DelegateSpec;

pub(crate) struct UClassArgs {
    pub(crate) name: Option<syn::LitStr>,
    pub(crate) path: Option<String>,
    pub(crate) base: Option<syn::LitStr>,
    pub(crate) config_name: Option<syn::LitStr>,
    pub(crate) class_flags: u32,
    pub(crate) custom_replication: bool,
    pub(crate) components: Vec<rureal_sys::syntax::ComponentSpec>,
    pub(crate) override_components: Vec<rureal_sys::syntax::ComponentSpec>,
    pub(crate) delegates: Vec<DelegateSpec>,
    pub(crate) single_delegates: Vec<DelegateSpec>,
    pub(crate) metadata: Metadata,
}

/// Extracts `path = "..."` from `#[uclass(...)]` before delegating the rest to `ClassOptions`.
fn extract_class_path(tokens: TokenStream2) -> syn::Result<(Option<String>, TokenStream2)> {
    let mut segments: Vec<Vec<proc_macro2::TokenTree>> = vec![Vec::new()];
    for token in tokens {
        match &token {
            proc_macro2::TokenTree::Punct(punct) if punct.as_char() == ',' => {
                segments.push(Vec::new());
            }
            _ => segments.last_mut().expect("non-empty segment list").push(token),
        }
    }

    let mut path = None;
    let mut kept = Vec::new();
    for segment in segments {
        if segment.is_empty() {
            continue;
        }
        let is_path = segment.len() == 3
            && matches!(&segment[0], proc_macro2::TokenTree::Ident(ident) if ident == "path")
            && matches!(&segment[1], proc_macro2::TokenTree::Punct(punct) if punct.as_char() == '=');
        if is_path {
            let literal = &segment[2];
            let value = syn::parse2::<syn::LitStr>(quote! { #literal })?;
            path = Some(value.value());
        } else {
            kept.push(segment);
        }
    }

    let mut remaining = TokenStream2::new();
    for (index, segment) in kept.into_iter().enumerate() {
        if index > 0 {
            remaining.extend(quote! { , });
        }
        remaining.extend(segment);
    }
    Ok((path, remaining))
}

impl Parse for UClassArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let tokens = input.parse::<TokenStream2>()?;
        let (path, remaining) = extract_class_path(tokens)?;
        let options = syn::parse2::<ClassOptions>(remaining)?;
        let mut metadata = Metadata::default();
        for (key, value) in options.metadata {
            metadata.push(&key, value);
        }
        Ok(Self {
            name: options.name,
            path,
            base: options.base,
            config_name: options.config_name,
            class_flags: options.class_flags,
            custom_replication: options.custom_replication,
            components: options.components,
            override_components: options.override_components,
            delegates: options.delegates,
            single_delegates: options.single_delegates,
            metadata,
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct FunctionArgs {
    pub(crate) call: rureal_sys::syntax::CallOptions,
    pub(crate) internal: bool,
    pub(crate) exec: bool,
    pub(crate) authority_only: bool,
    pub(crate) cosmetic: bool,
    pub(crate) call_in_editor: bool,
    pub(crate) name: Option<String>,
    pub(crate) return_class: Option<String>,
    pub(crate) enums: Vec<(String, String)>,
    pub(crate) defaults: Vec<(String, String)>,
    pub(crate) metadata: Metadata,
}

impl FunctionArgs {
    /// 将块级选项与单个方法上的 `#[ufunction(...)]` 选项合并。
    pub(crate) fn merged(mut self, extra: &Self) -> Self {
        self.call.merge(extra.call);
        self.internal |= extra.internal;
        self.exec |= extra.exec;
        self.authority_only |= extra.authority_only;
        self.cosmetic |= extra.cosmetic;
        self.call_in_editor |= extra.call_in_editor;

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
        let options = input.parse::<rureal_sys::syntax::FunctionOptions>()?;
        let mut metadata = Metadata::default();
        for (key, value) in options.metadata {
            metadata.push(&key, value);
        }
        Ok(Self {
            call: options.call,
            internal: options.internal,
            exec: options.exec,
            authority_only: options.authority_only,
            cosmetic: options.cosmetic,
            call_in_editor: options.call_in_editor,
            name: options.name,
            return_class: options.return_class,
            enums: options.enums,
            defaults: options.defaults,
            metadata,
        })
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
        let options = input.parse::<rureal_sys::syntax::TypeOptions>()?;
        let mut metadata = Metadata::default();
        for (key, value) in options.metadata {
            metadata.push(&key, value);
        }
        Ok(Self {
            name: options.name,
            path: options.path,
            cannot_implement_in_blueprint: options.cannot_implement_in_blueprint,
            enums: options.enums,
            metadata,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each entry list rejects malformed references during macro argument parsing.
    #[test]
    fn class_registry_references_reject_invalid_literals() {
        for (option, reference) in [
            ("components", ""),
            ("override_components", "/Script//Engine.Mesh"),
            ("delegates", "FSignal\0Other"),
            ("single_delegates", "nOnE"),
            ("delegates", "Unknown."),
            ("components", "  "),
        ] {
            let source = format!("{option} = {{ entry: {reference:?} }}");
            let error = syn::parse_str::<UClassArgs>(&source).err().expect("invalid reference");
            assert!(error.to_string().contains(&format!("invalid {option} registry reference")));
        }
    }

    /// Component paths and delegate names are checked with the same parser as
    /// `xtask check`; neither resolves the host registry.
    #[test]
    fn class_registry_references_check_component_paths_and_delegate_names() {
        let args: UClassArgs = syn::parse_quote! {
            components = { mesh: "/Script/Engine.StaticMeshComponent" root: "Root" }
            override_components = { inherited: "/Game/Props/Inherited.Inherited_C" }
            delegates = { changed: "FSignal" }
            single_delegates = { completed: "FCompleted" }
        };
        assert_eq!(args.components[0].class_path, "/Script/Engine.StaticMeshComponent");
        assert_eq!(args.components[1].class_path, "Root");
        assert_eq!(args.delegates[0].signature, "FSignal");

        for (option, reference, expected) in [
            ("components", "Unknown.Mesh", "short class names"),
            ("components", "/Script/Engine", "component object paths"),
            ("delegates", "/Script/Fixture.FSignal", "bare reflected names"),
            ("delegates", "Signal", "start with 'F'"),
            ("single_delegates", "F", "start with 'F'"),
        ] {
            let source = format!("{option} = {{ entry: {reference:?} }}");
            let error = syn::parse_str::<UClassArgs>(&source).err().expect("invalid reference");
            assert!(error.to_string().contains(expected), "{source}: {error}");
            assert!(
                error.to_string().contains(&format!("invalid {option} registry reference")),
                "{source}: {error}"
            );
        }
    }

    /// Component and delegate entries become descriptor members, so duplicate
    /// names are rejected by the same parser used by `xtask check`.
    #[test]
    fn class_registry_entries_reject_duplicate_reflected_names() {
        for (source, expected) in [
            (
                r#"components = { mesh: "/Script/Engine.StaticMeshComponent" Mesh: "/Script/Engine.SceneComponent" }"#,
                "duplicate reflected component name 'Mesh'",
            ),
            (
                r#"delegates = { on_changed: "FSignal" onChanged: "FOther" }"#,
                "duplicate reflected delegate name 'OnChanged'",
            ),
            (
                r#"delegates = { changed: "FSignal" } single_delegates = { CHANGED: "FOther" }"#,
                "duplicate reflected delegate name 'CHANGED'",
            ),
            (
                r#"components = { mesh: "Root" } delegates = { mesh: "FSignal" }"#,
                "component and delegate entries share the reflected name 'Mesh'",
            ),
        ] {
            let error = syn::parse_str::<UClassArgs>(source).err().expect("invalid entries");
            assert!(error.to_string().contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn class_options_accept_an_explicit_type_path() {
        let args: UClassArgs = syn::parse_quote! {
            path = "/Script/Test.UExplicit_C", name = "UExplicit",
            components = { root: "Root" }, meta(Category = "Test")
        };
        assert_eq!(args.path.as_deref(), Some("/Script/Test.UExplicit_C"));
        assert_eq!(args.name.unwrap().value(), "UExplicit");
        assert_eq!(args.components[0].class_path, "Root");
        assert_eq!(args.metadata.entries()[0].0, "Category");
    }

    #[test]
    fn class_options_accumulate_specs_and_overwrite_metadata_in_place() {
        let args: UClassArgs = syn::parse_quote! {
            const abstract, name = "First" name = "UFinal"
            config_name = "First" config_file = "Game"
            components = { root: "Root" child: "Child", }
            components = { nested: "AnotherRoot" }
            override_components = { inherited: "Override" }
            delegates = { changed: "FChanged" } delegates = { added: "FAdded" }
            single_delegates = { completed: "FCompleted" }
            meta(Category = "Old", ns::ToolTip = "Kept")
            category = "New", metadata(Extra = true),
        };
        assert_eq!(args.name.unwrap().value(), "UFinal");
        assert_eq!(args.config_name.unwrap().value(), "Game");
        assert!(args.base.is_none());
        assert_eq!(args.class_flags, 1 | (1 << 9));
        let components: Vec<_> =
            args.components.iter().map(|entry| entry.class_path.as_str()).collect();
        assert_eq!(components, ["Root", "Child", "AnotherRoot"]);
        assert_eq!(args.override_components[0].class_path, "Override");
        let delegates: Vec<_> =
            args.delegates.iter().map(|entry| entry.signature.as_str()).collect();
        assert_eq!(delegates, ["FChanged", "FAdded"]);
        assert_eq!(args.single_delegates[0].signature, "FCompleted");
        let metadata: Vec<_> = args
            .metadata
            .entries()
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(metadata, [("Category", "New"), ("ToolTip", "Kept"), ("Extra", "true")]);
    }
}
