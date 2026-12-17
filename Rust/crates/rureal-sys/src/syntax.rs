//! AST-only checks shared by script macros and the offline checker.
//!
//! These rules only use names and shapes visible in the parsed source. Unreal
//! registry identity (including inherited/base-class members), descriptor paths
//! that point at existing assets or engine types, and reflected type
//! compatibility remain host registration checks unless a helper explicitly
//! says otherwise.

use proc_macro2::Span;
use std::vec;
use std::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
use syn::{
    Attribute, Expr, ExprLit, Fields, FnArg, GenericArgument, Ident, Lit, Meta, Pat, PathArguments,
    ReceiverKind, ReturnType, Safety, Signature, Token, Type,
    ext::IdentExt,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    spanned::Spanned,
};

use crate::{SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY, type_rules::TypeKind};

pub fn attribute_is(attribute: &Attribute, name: &str) -> bool {
    attribute.path().segments.last().is_some_and(|segment| segment.ident == name)
}

pub fn reflected_name(ident: &syn::Ident) -> String {
    let ident = ident.to_string();
    let mut result = String::new();
    let mut uppercase = true;
    for character in ident.strip_prefix("r#").unwrap_or(&ident).chars() {
        if character == '_' {
            uppercase = true;
        } else if uppercase {
            result.extend(character.to_uppercase());
            uppercase = false;
        } else {
            result.push(character);
        }
    }
    result
}

pub fn member_name(name: &str, span: Span) -> syn::Result<()> {
    if name.is_empty() || name.eq_ignore_ascii_case("None") || name.contains('\0') {
        return Err(syn::Error::new(span, format!("invalid reflected name '{name}'")));
    }
    Ok(())
}

#[derive(Default)]
pub struct MemberNames(BTreeSet<String>);

impl MemberNames {
    pub fn insert(&mut self, name: &str, label: &str, span: Span) -> syn::Result<()> {
        member_name(name, span)?;
        if !self.0.insert(name.to_ascii_lowercase()) {
            return Err(syn::Error::new(span, duplicate_member_name_message(label, name)));
        }
        Ok(())
    }
}

/// Shared wording for duplicate member diagnostics.
///
/// Macros report it inside one expansion; the offline checker appends the
/// containing type and the source listing for duplicates visible across
/// modules or files.
pub fn duplicate_member_name_message(label: &str, name: &str) -> String {
    format!("duplicate reflected {label} name '{name}' (reflection names are case-insensitive)")
}

/// The registry a reflected name belongs to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReflectionScope {
    /// The global Unreal type registry shared by classes, structs, enums,
    /// interfaces and delegate signatures.
    Type,
    /// Members of one reflected type. The string is the Rust self type/struct
    /// identifier as written in source; Unreal identity resolution stays with
    /// the host.
    Member(String),
}

/// One reflected name and a caller-defined source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflectedName<Location> {
    pub name: String,
    pub location: Location,
}

/// Cross-file/cross-module reflection name table.
///
/// A single macro expansion cannot see sibling modules, so macros keep using
/// [`MemberNames`]. The offline checker parses every script file first and uses
/// this table so type names and visible member names follow the same
/// case-insensitive rule across modules. This only compares names that are
/// present in the scanned source; whether Unreal already owns a name, and
/// whether a member belongs to the final reflected engine type, stays a host
/// registry check.
pub struct ReflectionNames<Location> {
    entries: BTreeMap<(ReflectionScope, String), Vec<ReflectedName<Location>>>,
}

impl<Location> Default for ReflectionNames<Location> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<Location> ReflectionNames<Location> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a name in `scope`, ignoring ASCII case in the name itself.
    pub fn insert(&mut self, scope: ReflectionScope, name: &str, location: Location) {
        let key = (scope, name.to_ascii_lowercase());
        self.entries.entry(key).or_default().push(ReflectedName {
            name: name.to_string(),
            location,
        });
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn type_count(&self) -> usize {
        self.entries.keys().filter(|(scope, _)| *scope == ReflectionScope::Type).count()
    }

    pub fn contains_type(&self, name: &str) -> bool {
        self.entries.contains_key(&(ReflectionScope::Type, name.to_ascii_lowercase()))
    }

    /// Type names in registry order with their declared spelling.
    pub fn type_names(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|((scope, _), _)| *scope == ReflectionScope::Type)
            .map(|((_, _), entries)| entries[0].name.as_str())
    }

    pub fn registrations(&self, scope: &ReflectionScope, name: &str) -> &[ReflectedName<Location>] {
        self.entries
            .get(&(scope.clone(), name.to_ascii_lowercase()))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Groups with more than one registration, in scope/name order.
    pub fn duplicate_groups(
        &self,
    ) -> impl Iterator<Item = (&ReflectionScope, &[ReflectedName<Location>])> {
        self.entries.iter().filter_map(|((scope, _), entries)| {
            (entries.len() > 1).then_some((scope, entries.as_slice()))
        })
    }
}

pub fn prefixed_name(name: &str, prefixes: &[char], span: Span) -> syn::Result<()> {
    member_name(name, span)?;
    if name.len() > 1 && prefixes.iter().any(|prefix| name.starts_with(*prefix)) {
        return Ok(());
    }
    let expected = if let [first, second] = prefixes {
        format!("'{first}' or '{second}'")
    } else if let [prefix] = prefixes {
        format!("'{prefix}'")
    } else {
        String::from("an Unreal type prefix")
    };
    Err(syn::Error::new(span, format!("script type name '{name}' must start with {expected}")))
}

/// Resolves the descriptor name and path from the declaration alone.
pub fn type_identity(
    ident: &Ident,
    name: Option<&syn::LitStr>,
    path: Option<&syn::LitStr>,
    prefix: char,
) -> syn::Result<(String, String)> {
    let name_span = name.map_or_else(|| ident.span(), |text| text.span());
    let name = name.map_or_else(|| ident.to_string(), syn::LitStr::value);
    prefixed_name(&name, &[prefix], name_span)?;

    let span = path.map_or(name_span, |text| text.span());
    let path = path.map_or_else(|| format!("/Script/RurealGenerated.{name}"), syn::LitStr::value);
    // Preserve the macro's last-component rule without interpreting the package.
    let Some((_, leaf)) = path.rsplit_once('.') else {
        return Err(syn::Error::new(
            span,
            format!("descriptor path '{path}' must use the /Script/<module>.<Name> form"),
        ));
    };
    if leaf != name.as_str() {
        return Err(syn::Error::new(
            span,
            format!("descriptor path '{path}' must end with '.{name}'"),
        ));
    }
    Ok((name, path))
}

/// Only this native actor implements both the initial and per-update condition hooks.
pub const REPLICATION_ACTOR_PATH: &str = "/Script/Rureal.RsReplicationActor";

/// Checks a generated class before lowering its properties or resolving engine references.
pub fn class_declaration<'a>(
    item: &'a syn::ItemStruct,
    name: Option<&syn::LitStr>,
    base: Option<&syn::LitStr>,
    custom_replication: bool,
    attribute_span: Span,
) -> syn::Result<(String, &'a syn::FieldsNamed)> {
    if custom_replication && !base.is_some_and(|base| base.value() == REPLICATION_ACTOR_PATH) {
        return Err(syn::Error::new(
            base.map_or(attribute_span, Spanned::span),
            format!("custom_replication requires base = \"{REPLICATION_ACTOR_PATH}\""),
        ));
    }
    let span = name.map_or_else(|| item.ident.span(), |text| text.span());
    let name = name.map_or_else(|| item.ident.to_string(), syn::LitStr::value);
    prefixed_name(&name, &['A', 'U'], span)?;
    let Fields::Named(fields) = &item.fields else {
        return Err(syn::Error::new(
            item.ident.span(),
            "#[uclass] requires a struct with named fields",
        ));
    };
    Ok((name, fields))
}

/// Checks only the literal spelling; finding the named UFunction needs registration.
pub fn member_name_literal(expr: &syn::Expr, option: &str) -> syn::Result<syn::LitStr> {
    let syn::Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Str(text),
        ..
    }) = expr
    else {
        return Err(syn::Error::new(expr.span(), format!("{option} must be a string literal")));
    };
    member_name(&text.value(), text.span())?;
    Ok(text.clone())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PropertyOwner {
    Class,
    Struct,
}

/// Checks the fields consumed by `#[uclass]` or `#[ustruct]` without resolving types.
pub fn properties(fields: &Fields, owner: PropertyOwner) -> syn::Result<()> {
    properties_with_delegates(fields, owner, &[], &[], false)
}

/// Checks class fields together with the property descriptors generated from
/// `#[uclass(delegates = ...)]` and `#[uclass(single_delegates = ...)]`.
///
/// Delegate entries are lowered to properties, so they share the field name
/// scope: a delegate and a field with the same Unreal name would produce two
/// property descriptors. Unreal signature resolution still stays with the host.
pub fn class_properties(
    fields: &Fields,
    owner: PropertyOwner,
    delegates: &[DelegateSpec],
    single_delegates: &[DelegateSpec],
    custom_replication: bool,
) -> syn::Result<()> {
    properties_with_delegates(fields, owner, delegates, single_delegates, custom_replication)
}

fn properties_with_delegates(
    fields: &Fields,
    owner: PropertyOwner,
    delegates: &[DelegateSpec],
    single_delegates: &[DelegateSpec],
    custom_replication: bool,
) -> syn::Result<()> {
    let mut custom_count = 0u32;
    let mut names = MemberNames::default();
    let mut property_types = Vec::new();
    for field in fields {
        let mut attributes = field.attrs.iter().filter(|attr| attribute_is(attr, "uproperty"));
        let Some(attribute) = attributes.next() else {
            continue;
        };
        if let Some(duplicate) = attributes.next() {
            return Err(syn::Error::new(duplicate.span(), "duplicate #[uproperty] attribute"));
        }
        let ident = field
            .ident
            .as_ref()
            .ok_or_else(|| syn::Error::new(field.span(), "#[uproperty] requires a named field"))?;
        let options = PropertyOptions::from_attribute(attribute, &field.ty)?;
        let (name, span) = match &options.name {
            Some(text) => (text.value(), text.span()),
            None => (reflected_name(ident), ident.span()),
        };
        names.insert(&name, "field", span)?;

        // Bit n addresses the nth Custom descriptor, not the nth field or UE RepIndex.
        if options.lifetime_condition.as_deref().is_some_and(|condition| {
            condition.eq_ignore_ascii_case("Custom")
                || condition.eq_ignore_ascii_case("COND_Custom")
        }) {
            if owner != PropertyOwner::Class || !custom_replication {
                return Err(syn::Error::new(
                    attribute.span(),
                    "Custom lifetime requires #[uclass(custom_replication)] on the replication actor",
                ));
            }
            if options.flags & crate::SCRIPT_PROPERTY_REPLICATED == 0 {
                return Err(syn::Error::new(
                    attribute.span(),
                    "Custom lifetime requires replicated",
                ));
            }
            custom_count += 1;
            if custom_count > u32::BITS {
                return Err(syn::Error::new(
                    attribute.span(),
                    "at most 32 Custom properties per class",
                ));
            }
        }

        // Only class descriptors translate the named setter option into metadata.
        let writes_storage = options.flags & SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY == 0
            && (owner == PropertyOwner::Struct || options.setter.is_none())
            && !options.metadata.iter().any(|(key, _)| key.eq_ignore_ascii_case("BlueprintSetter"));
        let uses_replacement = owner == PropertyOwner::Struct
            || matches!(
                rust_kind(&field.ty),
                Some(TypeKind::Array | TypeKind::Set | TypeKind::Map | TypeKind::Optional)
            );
        property_types.push((&field.ty, writes_storage && uses_replacement));
    }

    if custom_replication && custom_count == 0 {
        return Err(syn::Error::new(
            fields.span(),
            "custom_replication requires at least one replicated Custom property",
        ));
    }

    // Delegate entries become property descriptors in the same class scope.
    for delegate in delegates.iter().chain(single_delegates) {
        names.insert(&reflected_name(&delegate.ident), "delegate", delegate.ident.span())?;
    }

    // Preserve the existing Option map-key diagnostic, including on fields without writes.
    for &(ty, _) in &property_types {
        validate_map_keys(ty)?;
    }
    for (ty, writes_replacement) in property_types {
        if writes_replacement {
            validate_property_replacement(ty, false)?;
        }
    }
    Ok(())
}

/// Checks property accessors whose reflected function has exactly one visible
/// declaration in the current scan. The offline checker may supply functions
/// collected from every script file, so accessors declared in one module can
/// resolve an impl block in another. Names whose declaring impl is not in the
/// scanned source, including engine/base-class and foreign-module functions,
/// stay with the host registry check. Ambiguous names and reflected struct/enum
/// identity still require host signature resolution; a value type whose
/// reflected kind is visible in both declarations is checked here.
///
/// Accessors only take effect on generated classes; `#[ustruct]` fields keep
/// their option spelling but never publish a getter or setter.
pub fn accessors(
    class: &Ident,
    fields: &Fields,
    owner: PropertyOwner,
    functions: &BTreeMap<(String, String), Vec<Signature>>,
) -> syn::Result<()> {
    if owner != PropertyOwner::Class {
        return Ok(());
    }
    let class = class.to_string().to_ascii_lowercase();
    for field in fields {
        let Some(attribute) =
            field.attrs.iter().find(|attribute| attribute_is(attribute, "uproperty"))
        else {
            continue;
        };
        // A malformed property is already reported by `properties`.
        let Ok(options) = PropertyOptions::from_attribute(attribute, &field.ty) else {
            continue;
        };
        let Some(ident) = field.ident.as_ref() else {
            continue;
        };
        let name = options.name.as_ref().map_or_else(|| reflected_name(ident), syn::LitStr::value);
        for (accessor, setter) in
            [(options.getter.as_deref(), false), (options.setter.as_deref(), true)]
        {
            let Some(accessor) = accessor else {
                continue;
            };
            let Some([signature]) =
                functions.get(&(class.clone(), accessor.to_ascii_lowercase())).map(Vec::as_slice)
            else {
                continue;
            };
            accessor_signature(signature, setter)
                .and_then(|()| {
                    accessor_value_type(
                        &field.ty,
                        options.enum_path.is_some(),
                        signature,
                        accessor,
                        setter,
                    )
                })
                .map_err(|error| {
                    syn::Error::new(error.span(), format!("property '{name}': {error}"))
                })?;
        }
    }
    Ok(())
}

fn validate_property_replacement(ty: &Type, needs_hash: bool) -> syn::Result<()> {
    let inner = match ty {
        Type::Reference(reference) => reference.elem.as_ref(),
        other => other,
    };
    let Type::Path(path) = inner else {
        return Ok(());
    };
    let Some(segment) = path.path.segments.last() else {
        return Ok(());
    };
    let name = &segment.ident;
    // Unknown aliases, named structs and enums need type resolution or host checks.
    if path.qself.is_some() {
        return Ok(());
    }
    let Some(kind) = TypeKind::from_rust_name(&name.to_string()) else {
        return Ok(());
    };
    if !kind.supports_property_replacement() {
        return Err(syn::Error::new(
            ty.span(),
            format!("`{name}` does not support whole-property replacement"),
        ));
    }
    if needs_hash && !kind.supports_property_replacement_hash() {
        return Err(syn::Error::new(
            ty.span(),
            format!("`{name}` does not support hashing for whole-property replacement"),
        ));
    }

    if let PathArguments::AngleBracketed(arguments) = &segment.arguments {
        let mut types = arguments.args.iter().filter_map(|arg| match arg {
            GenericArgument::Type(ty) => Some(ty),
            _ => None,
        });
        match kind {
            TypeKind::Array | TypeKind::Set | TypeKind::Map | TypeKind::Optional => {
                let element_needs_hash = matches!(kind, TypeKind::Set | TypeKind::Map)
                    || (kind == TypeKind::Optional && needs_hash);
                if let Some(element) = types.next() {
                    validate_property_replacement(element, element_needs_hash)?;
                }
                if kind == TypeKind::Map
                    && let Some(value) = types.next()
                {
                    validate_property_replacement(value, false)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Options parsed from the tokens passed to `#[uclass]`.
#[derive(Default)]
pub struct ClassOptions {
    pub name: Option<syn::LitStr>,
    pub base: Option<syn::LitStr>,
    pub config_name: Option<syn::LitStr>,
    pub class_flags: u32,
    pub custom_replication: bool,
    pub components: Vec<ComponentSpec>,
    pub override_components: Vec<ComponentSpec>,
    pub delegates: Vec<DelegateSpec>,
    pub single_delegates: Vec<DelegateSpec>,
    /// Writes in source order, including repeated keys.
    pub metadata: Vec<(String, String)>,
}

pub struct ComponentSpec {
    pub ident: Ident,
    pub class_path: String,
}

pub struct DelegateSpec {
    pub ident: Ident,
    pub signature: String,
}

impl Parse for ClassOptions {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut options = Self::default();
        while !input.is_empty() {
            let key = input.call(Ident::parse_any)?;
            let name = key.to_string();
            let unsupported =
                || syn::Error::new(key.span(), format!("unsupported #[uclass] option '{name}'"));
            if input.peek(Token![=]) {
                input.parse::<Token![=]>()?;
                match name.as_str() {
                    "name" => options.name = Some(input.parse()?),
                    "base" => options.base = Some(input.parse()?),
                    "config_name" | "config_file" => options.config_name = Some(input.parse()?),
                    "components" | "override_components" => {
                        let target = if name == "components" {
                            &mut options.components
                        } else {
                            &mut options.override_components
                        };
                        target.extend(
                            class_entries(input, &name, RegistryReference::Component)?
                                .into_iter()
                                .map(|(ident, class_path)| ComponentSpec {
                                    ident,
                                    class_path,
                                }),
                        );
                    }
                    "delegates" | "single_delegates" => {
                        let target = if name == "delegates" {
                            &mut options.delegates
                        } else {
                            &mut options.single_delegates
                        };
                        target.extend(
                            class_entries(input, &name, RegistryReference::Delegate)?
                                .into_iter()
                                .map(|(ident, signature)| DelegateSpec {
                                    ident,
                                    signature,
                                }),
                        );
                    }
                    _ => {
                        let value: Expr = input.parse()?;
                        options
                            .metadata
                            .push(metadata_sugar(&name, &value)?.ok_or_else(unsupported)?);
                    }
                }
            } else {
                match name.as_str() {
                    "meta" | "metadata" => {
                        let content;
                        syn::parenthesized!(content in input);
                        options.metadata.extend(parse_metadata_entries(&content)?);
                    }
                    "custom_replication" => options.custom_replication = true,
                    _ => {
                        options.class_flags |= match name.as_str() {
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
                            _ => return Err(unsupported()),
                        }
                    }
                }
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }
        validate_registry_entries(&options)?;
        Ok(options)
    }
}

/// Checks the names generated by `components`, `override_components`,
/// `delegates` and `single_delegates`.
///
/// The macro lowers component entries with the Rust identifier spelling and
/// delegate entries with the reflected (PascalCase) spelling, so duplicates are
/// compared with the same spelling each consumer emits. Unreal still resolves
/// the referenced class or delegate signature; only descriptor name collisions
/// and invalid reflected names are rejected here.
fn validate_registry_entries(options: &ClassOptions) -> syn::Result<()> {
    let mut component_names = BTreeSet::new();
    for component in options.components.iter().chain(&options.override_components) {
        let name = component.ident.to_string();
        member_name(&name, component.ident.span())?;
        if !component_names.insert(name.to_ascii_lowercase()) {
            return Err(syn::Error::new(
                component.ident.span(),
                duplicate_member_name_message("component", &name),
            ));
        }
    }

    let mut delegates = MemberNames::default();
    for delegate in options.delegates.iter().chain(&options.single_delegates) {
        let name = reflected_name(&delegate.ident);
        if component_names.contains(&name.to_ascii_lowercase()) {
            return Err(syn::Error::new(
                delegate.ident.span(),
                format!("component and delegate entries share the reflected name '{name}'"),
            ));
        }
        delegates.insert(&name, "delegate", delegate.ident.span())?;
    }
    Ok(())
}

/// How a `#[uclass]` entry names its UE registry target.
#[derive(Clone, Copy)]
enum RegistryReference {
    /// `components`/`override_components`: a short class name or an object path.
    Component,
    /// `delegates`/`single_delegates`: a reflected delegate signature name.
    Delegate,
}

/// Checks reference spelling without qualifying short names or resolving the target.
fn registry_reference(
    input: ParseStream<'_>,
    option: &str,
    reference: RegistryReference,
) -> syn::Result<String> {
    let literal: syn::LitStr = input.parse()?;
    let value = literal.value();
    let invalid = |detail: &str| {
        syn::Error::new(
            literal.span(),
            format!("invalid {option} registry reference {value:?}: {detail}"),
        )
    };
    if value.is_empty() || value.eq_ignore_ascii_case("None") || value.chars().any(char::is_control)
    {
        return Err(invalid("expected a name or path with nonempty segments"));
    }
    let shape = match reference {
        RegistryReference::Component => component_reference(&value),
        RegistryReference::Delegate => delegate_reference(&value),
    };
    shape.map_err(invalid)?;
    Ok(value)
}

/// Components resolve with `ResolveClassPath`, so a bare native/script short name
/// and a UE object path are both valid; a dotted reference without `/` is neither.
fn component_reference(value: &str) -> Result<(), &'static str> {
    if value.chars().any(char::is_whitespace) {
        return Err("expected a name or object path without whitespace");
    }
    let Some(path) = value.strip_prefix('/') else {
        return if value.contains(['/', '.']) {
            Err("short class names cannot contain '/' or '.'; use an object path starting with '/'")
        } else {
            Ok(())
        };
    };
    if path.is_empty() || path.split('/').any(str::is_empty) {
        return Err("object paths need nonempty segments");
    }
    let (directory, last) = path.rsplit_once('/').unwrap_or_default();
    if directory.split('/').any(|segment| segment.contains('.')) {
        return Err("component object paths may only name the class after the final '/'");
    }
    let Some((package, object)) = last.split_once('.') else {
        return Err("component object paths must use /Package/Path.Package.Object form");
    };
    if package.is_empty() || object.is_empty() || object.contains('.') {
        return Err("component object paths must use /Package/Path.Package.Object form");
    }
    Ok(())
}

/// Delegates are keyed by `FindScriptDelegate(FName(...))`, so only a bare
/// reflected signature name can resolve; the host requires an `F` prefix.
fn delegate_reference(value: &str) -> Result<(), &'static str> {
    if value.contains(['/', '.']) {
        return Err("delegate signatures must be bare reflected names, not object paths");
    }
    if value.chars().any(char::is_whitespace) {
        return Err("delegate signatures must not contain whitespace");
    }
    if value.len() == 1 || !value.starts_with('F') {
        return Err("delegate signatures must start with 'F'");
    }
    Ok(())
}

/// Parses component or delegate entries in declaration order.
fn class_entries(
    input: ParseStream<'_>,
    option: &str,
    reference: RegistryReference,
) -> syn::Result<Vec<(Ident, String)>> {
    let content;
    syn::braced!(content in input);
    let mut entries = Vec::new();
    while !content.is_empty() {
        let ident = content.parse()?;
        content.parse::<Token![:]>()?;
        entries.push((ident, registry_reference(&content, option, reference)?));
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
    }
    Ok(entries)
}

/// Parsed field options, without resolving Rust or Unreal types or accessor targets.
pub struct PropertyOptions {
    pub name: Option<syn::LitStr>,
    pub flags: u32,
    pub type_path: Option<String>,
    pub enum_path: Option<String>,
    pub default_number: f64,
    pub default_string: Option<String>,
    pub rep_notify: Option<String>,
    pub getter: Option<String>,
    pub setter: Option<String>,
    pub lifetime_condition: Option<String>,
    pub attachment_component: Option<String>,
    pub attachment_socket: Option<String>,
    /// Writes in source order, including repeated keys.
    pub metadata: Vec<(String, String)>,
}

impl PropertyOptions {
    pub fn from_attribute(attribute: &Attribute, ty: &Type) -> syn::Result<Self> {
        let metas = match &attribute.meta {
            Meta::Path(_) => Punctuated::new(),
            _ => attribute.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?,
        };
        let mut options = Self {
            name: None,
            flags: 0,
            type_path: None,
            enum_path: None,
            default_number: 0.0,
            default_string: None,
            rep_notify: None,
            getter: None,
            setter: None,
            lifetime_condition: None,
            attachment_component: None,
            attachment_socket: None,
            metadata: Vec::new(),
        };
        for meta in metas {
            let name = meta
                .path()
                .segments
                .last()
                .map(|segment| segment.ident.to_string())
                .unwrap_or_default();
            match meta {
                Meta::Path(path) => {
                    options.flags |= match name.as_str() {
                        "edit" => 1,
                        "blueprint_visible" | "blueprint_read_write" => 2,
                        "blueprint_read_only" => 2 | 4,
                        "default_component" => 2 | 8,
                        "root_component" => 2 | 8 | 64,
                        "replicated" => 32,
                        "edit_defaults_only" => 128,
                        "edit_instance_only" => 256,
                        "advanced_display" => 512,
                        "expose_on_spawn" => 1024,
                        "save_game" => 2048,
                        "transient" => 4096,
                        "duplicate_transient" => 8192,
                        "no_clear" => 16384,
                        "field_notify" => 32768,
                        "internal" | "blueprint_internal_use_only" => 65536,
                        "config" => 1 << 17,
                        "instanced" => 1 << 18,
                        "export" => 1 << 19,
                        "edit_fixed_size" => 1 << 20,
                        "edit_const" => 1 << 21,
                        "asset_registry" => 1 << 22,
                        "simple_display" => 1 << 23,
                        "protected" => 1 << 24,
                        "global_config" => 1 << 25,
                        "non_pie_duplicate_transient" => 1 << 26,
                        "editor_only" => 1 << 27,
                        "rep_skip" => 1 << 28,
                        "text_export_transient" => 1 << 29,
                        "persistent_instance" => 1 << 30,
                        "non_transactional" => 1 << 31,
                        "visible_anywhere" => 1 | (1 << 21),
                        "visible_defaults_only" => 1 | (1 << 21) | 128,
                        "visible_instance_only" => 1 | (1 << 21) | 256,
                        "blueprint_assignable" => 2 | 4 | 16,
                        _ => {
                            return Err(syn::Error::new(
                                path.span(),
                                format!("unsupported #[uproperty] option '{name}'"),
                            ));
                        }
                    };
                }
                Meta::NameValue(option) => {
                    let value = &option.value;
                    if let Some(entry) = metadata_sugar(&name, value)? {
                        options.metadata.push(entry);
                        continue;
                    }
                    match name.as_str() {
                        "default" => {
                            if matches!(rust_kind(ty), Some(TypeKind::Int64 | TypeKind::UInt64)) {
                                return Err(syn::Error::new(
                                    value.span(),
                                    "explicit defaults for i64/u64 properties are not supported; omit `default` for implicit zero",
                                ));
                            }
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = value
                            {
                                options.default_string = Some(text.value());
                            } else {
                                options.default_number = property_default_number(value)?;
                            }
                        }
                        "class" | "object" | "struct_path" => {
                            options.type_path = Some(property_string(
                                value,
                                "property type path must be a string literal",
                            )?);
                        }
                        "enum" | "enum_path" => {
                            options.enum_path =
                                Some(property_string(value, "enum path must be a string literal")?);
                        }
                        "rep_notify" => {
                            options.rep_notify = Some(property_string(
                                value,
                                "rep_notify must be a string literal",
                            )?);
                        }
                        "lifetime" | "lifetime_condition" => {
                            let condition = property_string(
                                value,
                                "lifetime condition must be a string literal",
                            )?;
                            if condition.contains('\0') {
                                return Err(syn::Error::new(
                                    value.span(),
                                    "lifetime condition contains NUL",
                                ));
                            }
                            options.lifetime_condition = Some(condition);
                        }
                        "getter" => {
                            options.getter =
                                Some(member_name_literal(value, "getter/setter")?.value())
                        }
                        "setter" => {
                            options.setter =
                                Some(member_name_literal(value, "getter/setter")?.value())
                        }
                        "name" => {
                            options.name =
                                Some(member_name_literal(value, "property name override")?)
                        }
                        "attachment_component" | "attachment_socket" => {
                            let text = property_string(
                                value,
                                "attachment options must be string literals",
                            )?;
                            if name == "attachment_component" {
                                options.attachment_component = Some(text);
                            } else {
                                options.attachment_socket = Some(text);
                            }
                        }
                        _ => {
                            return Err(syn::Error::new(
                                option.path.span(),
                                format!("unsupported #[uproperty] option '{name}'"),
                            ));
                        }
                    }
                }
                Meta::List(list) => {
                    if name != "meta" && name != "metadata" {
                        return Err(syn::Error::new(
                            list.span(),
                            "nested #[uproperty] options are not supported",
                        ));
                    }
                    options.metadata.extend(parse_meta_entry(&list)?);
                }
            }
        }
        if options.flags == 0 {
            options.flags = 1 | 2;
        }
        if options.rep_notify.is_some() {
            options.flags |= 32;
        }
        Ok(options)
    }
}

fn property_string(expr: &Expr, error: &str) -> syn::Result<String> {
    if let Expr::Lit(ExprLit {
        lit: Lit::Str(text),
        ..
    }) = expr
    {
        Ok(text.value())
    } else {
        Err(syn::Error::new(expr.span(), error))
    }
}

fn property_default_number(expr: &Expr) -> syn::Result<f64> {
    const ERROR: &str = "default value must be a number, bool or string literal";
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
            other => Err(syn::Error::new(other.span(), ERROR)),
        },
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => {
            Ok(-property_default_number(&unary.expr)?)
        }
        other => Err(syn::Error::new(other.span(), ERROR)),
    }
}

pub fn rust_kind(ty: &Type) -> Option<TypeKind> {
    match ty {
        Type::Path(path) => TypeKind::from_rust_name(&path.path.segments.last()?.ident.to_string()),
        Type::Reference(reference) => rust_kind(&reference.elem),
        _ => None,
    }
}

/// Rejects accessor shapes that can never register as a property getter or
/// setter. Reflected type compatibility still requires the host registry.
pub fn accessor_signature(signature: &Signature, setter: bool) -> syn::Result<()> {
    if signature.receiver().is_none() {
        return Err(syn::Error::new(
            signature.ident.span(),
            "property accessors must be instance functions",
        ));
    }
    if signature.variadic.is_some() {
        return Err(syn::Error::new(
            signature.ident.span(),
            "property accessors cannot be variadic",
        ));
    }
    let parameters: Vec<_> = signature
        .inputs
        .iter()
        .filter_map(|argument| match argument {
            FnArg::Typed(argument) => Some(argument),
            FnArg::Receiver(_) => None,
        })
        .collect();
    if setter
        && let Some(out) = parameters
            .iter()
            .flat_map(|argument| argument.attrs.iter())
            .find(|attribute| attribute_is(attribute, "out"))
    {
        return Err(syn::Error::new(out.span(), "property setters cannot take #[out] parameters"));
    }
    let returns_value = match &signature.output {
        ReturnType::Default => false,
        ReturnType::Type(_, ty) => !matches!(&**ty, Type::Tuple(tuple) if tuple.elems.is_empty()),
    };
    if setter {
        if parameters.len() != 1 {
            return Err(syn::Error::new(
                signature.ident.span(),
                "property setters must take exactly one parameter",
            ));
        }
        if returns_value {
            return Err(syn::Error::new(
                signature.output.span(),
                "property setters must not return a value",
            ));
        }
    } else {
        if !parameters.is_empty() {
            return Err(syn::Error::new(
                signature.ident.span(),
                "property getters must take no parameters",
            ));
        }
        if !returns_value {
            return Err(syn::Error::new(
                signature.output.span(),
                "property getters must return a value",
            ));
        }
    }
    Ok(())
}

/// Rejects an accessor whose value type is known from syntax to differ from the
/// property type. Comparisons use the same reflected kind inference as the
/// macros, including container arguments and the `E` + uppercase enum naming
/// convention. Reflected struct/enum identity and paths, engine class paths and
/// anything the shared type rules do not classify stay with the host, so an
/// undecidable shape is accepted here.
pub fn accessor_value_type(
    property: &Type,
    property_enum_override: bool,
    signature: &Signature,
    accessor: &str,
    setter: bool,
) -> syn::Result<()> {
    let Some(value) = accessor_value(signature, setter) else {
        return Ok(());
    };
    let property_shape = type_shape(property).map(|mut shape| {
        if property_enum_override {
            apply_enum_override(&mut shape);
        }
        shape
    });
    let (Some(property_shape), Some(value_shape)) = (property_shape, type_shape(value)) else {
        return Ok(());
    };
    if shapes_match(&property_shape, &value_shape) {
        return Ok(());
    }
    Err(syn::Error::new(
        value.span(),
        format!(
            "{} '{accessor}' value type must match the property type: expected {}, found {}",
            if setter {
                "setter"
            } else {
                "getter"
            },
            property_shape.describe(),
            value_shape.describe(),
        ),
    ))
}

fn accessor_value(signature: &Signature, setter: bool) -> Option<&Type> {
    if setter {
        signature.inputs.iter().find_map(|argument| match argument {
            FnArg::Typed(argument) => Some(&*argument.ty),
            FnArg::Receiver(_) => None,
        })
    } else {
        match &signature.output {
            ReturnType::Type(_, ty) => Some(&**ty),
            ReturnType::Default => None,
        }
    }
}

/// Reflected shapes that can be compared without resolving names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum TypeShape {
    Scalar(TypeKind),
    Container(TypeKind, Vec<TypeShape>),
}

impl TypeShape {
    fn describe(&self) -> String {
        match self {
            Self::Scalar(kind) => kind.reflection_name().to_string(),
            Self::Container(kind, arguments) => format!(
                "{}<{}>",
                kind.reflection_name(),
                arguments.iter().map(Self::describe).collect::<Vec<_>>().join(", "),
            ),
        }
    }
}

/// A property-side enum may match an accessor-side struct because a function
/// `enums(...)` option can promote that struct to an enum during macro lowering.
/// The reverse cannot happen: an enum spelling always lowers to an enum.
fn shapes_match(property: &TypeShape, value: &TypeShape) -> bool {
    match (property, value) {
        (TypeShape::Scalar(property), TypeShape::Scalar(value)) => {
            property == value || (*property == TypeKind::Enum && *value == TypeKind::Struct)
        }
        (
            TypeShape::Container(property_kind, property_arguments),
            TypeShape::Container(value_kind, value_arguments),
        ) => {
            property_kind == value_kind
                && property_arguments.len() == value_arguments.len()
                && property_arguments
                    .iter()
                    .zip(value_arguments)
                    .all(|(property, value)| shapes_match(property, value))
        }
        _ => false,
    }
}

fn apply_enum_override(shape: &mut TypeShape) {
    match shape {
        TypeShape::Scalar(TypeKind::Struct) => *shape = TypeShape::Scalar(TypeKind::Enum),
        TypeShape::Container(kind, arguments) => {
            let index = if *kind == TypeKind::Map {
                1
            } else {
                0
            };
            if let Some(inner) = arguments.get_mut(index) {
                apply_enum_override(inner);
            }
        }
        _ => {}
    }
}

fn type_shape(ty: &Type) -> Option<TypeShape> {
    let ty = match ty {
        Type::Reference(reference) => &*reference.elem,
        Type::Group(group) => &*group.elem,
        Type::Paren(paren) => &*paren.elem,
        other => other,
    };
    let Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    let kind = inferred_kind(&segment.ident.to_string());
    let arguments: Vec<_> = match &segment.arguments {
        PathArguments::AngleBracketed(arguments) => arguments
            .args
            .iter()
            .filter_map(|argument| match argument {
                GenericArgument::Type(ty) => Some(ty),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    match kind {
        TypeKind::Array | TypeKind::Set | TypeKind::Optional => {
            let [inner] = arguments.as_slice() else {
                return None;
            };
            Some(TypeShape::Container(kind, vec![type_shape(inner)?]))
        }
        TypeKind::Map => {
            let [key, value] = arguments.as_slice() else {
                return None;
            };
            Some(TypeShape::Container(kind, vec![type_shape(key)?, type_shape(value)?]))
        }
        _ => Some(TypeShape::Scalar(kind)),
    }
}

/// Mirrors the macro's syntax-only kind inference: known aliases first, then
/// the Unreal enum naming convention, otherwise a reflected struct.
fn inferred_kind(name: &str) -> TypeKind {
    TypeKind::from_rust_name(name).unwrap_or_else(|| {
        let mut characters = name.chars();
        if characters.next() == Some('E')
            && characters.next().is_some_and(|character| character.is_ascii_uppercase())
        {
            TypeKind::Enum
        } else {
            TypeKind::Struct
        }
    })
}

pub fn signature(sig: &Signature, flat: bool) -> syn::Result<()> {
    let mut names = MemberNames::default();
    for arg in &sig.inputs {
        let FnArg::Typed(arg) = arg else {
            continue;
        };
        let Pat::Ident(pattern) = arg.pat.as_ref() else {
            return Err(syn::Error::new(
                arg.pat.span(),
                "script function parameters must use plain identifiers",
            ));
        };
        let out = arg.attrs.iter().any(|attribute| attribute_is(attribute, "out"));
        if out
            && (flat
                || !matches!(&*arg.ty, Type::Reference(reference) if reference.mutability.is_some()))
        {
            return Err(syn::Error::new(
                arg.span(),
                "#[out] requires a mutable reference parameter on a script function",
            ));
        }
        if !flat
            && matches!(&*arg.ty, Type::Reference(reference) if matches!(&*reference.elem, Type::Path(path) if path.path.is_ident("Self")))
        {
            continue;
        }
        names.insert(&reflected_name(&pattern.ident), "parameter", pattern.ident.span())?;
        slot(&arg.ty, flat)?;
    }
    if let ReturnType::Type(_, ty) = &sig.output
        && !matches!(&**ty, Type::Tuple(tuple) if tuple.elems.is_empty())
    {
        names.insert("ReturnValue", "parameter", ty.span())?;
        slot(ty, flat)?;
    }
    Ok(())
}

fn slot(ty: &Type, flat: bool) -> syn::Result<()> {
    if let Some(kind) = rust_kind(ty)
        && !(if flat {
            kind.is_flat_signature_slot()
        } else {
            kind.is_script_call_slot()
        })
    {
        return Err(syn::Error::new(
            ty.span(),
            if flat {
                "unsupported interface/delegate signature type"
            } else {
                "FFieldPath is supported as a property or struct field only"
            },
        ));
    }
    validate_map_keys(ty)?;
    validate_script_container_elements(ty)
}

fn validate_script_container_elements(ty: &Type) -> syn::Result<()> {
    fn walk(shape: &TypeShape, span: Span) -> syn::Result<()> {
        let TypeShape::Container(kind, arguments) = shape else {
            return Ok(());
        };
        let struct_argument = |index: usize| {
            matches!(arguments.get(index), Some(TypeShape::Scalar(TypeKind::Struct)))
        };
        if *kind == TypeKind::Map && struct_argument(0) {
            return Err(syn::Error::new(
                span,
                "script function map keys cannot be script structs; use a scalar, string, enum, object or class value",
            ));
        }
        let value_index = if *kind == TypeKind::Map {
            1
        } else {
            0
        };
        if struct_argument(value_index) {
            return Err(syn::Error::new(
                span,
                "script function containers cannot hold script structs; pass fields individually or expose a reflected struct property",
            ));
        }
        for argument in arguments {
            walk(argument, span)?;
        }
        Ok(())
    }

    if let Some(shape) = type_shape(ty) {
        walk(&shape, ty.span())?;
    }
    Ok(())
}

fn validate_map_keys(ty: &Type) -> syn::Result<()> {
    let inner = match ty {
        Type::Reference(reference) => reference.elem.as_ref(),
        other => other,
    };
    let Type::Path(path) = inner else {
        return Ok(());
    };
    if let Some(span) = invalid_map_key(path) {
        return Err(syn::Error::new(span, "Option<T> map keys are not supported"));
    }

    // Like macro type lowering, recurse only into the type arguments that
    // represent reflected container elements, not arbitrary Rust generics.
    let Some(segment) = path.path.segments.last() else {
        return Ok(());
    };
    let count = match TypeKind::from_rust_name(&segment.ident.to_string()) {
        Some(TypeKind::Array | TypeKind::Set | TypeKind::Optional) => 1,
        Some(TypeKind::Map) => 2,
        _ => return Ok(()),
    };
    if let PathArguments::AngleBracketed(arguments) = &segment.arguments {
        let mut types = arguments.args.iter().filter_map(|arg| match arg {
            GenericArgument::Type(ty) => Some(ty),
            _ => None,
        });
        let first = types.next();
        if count == 2
            && let Some(value) = types.next()
        {
            validate_map_keys(value)?;
        }
        if let Some(first) = first {
            validate_map_keys(first)?;
        }
    }
    Ok(())
}

pub fn invalid_map_key(path: &syn::TypePath) -> Option<Span> {
    let segment = path.path.segments.last()?;
    if TypeKind::from_rust_name(&segment.ident.to_string()) != Some(TypeKind::Map) {
        return None;
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    let GenericArgument::Type(key) = arguments.args.first()? else {
        return None;
    };
    rust_kind(key).is_some_and(|kind| !kind.is_map_key()).then(|| key.span())
}

/// The emitted name, flags, and whether this method needs a trait registration shard.
pub fn api_method(trait_name: &str, method: &syn::Ident) -> (String, u32, ApiMethodKind) {
    match event_mapping(trait_name, &method.to_string()) {
        Some((name, flags)) => (name.to_string(), flags, ApiMethodKind::EngineEvent),
        None => {
            let kind = if trait_name.starts_with('I') {
                ApiMethodKind::Interface
            } else {
                ApiMethodKind::Delegate
            };
            (reflected_name(method), 1 | 2 | 16, kind)
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum ApiMethodKind {
    EngineEvent,
    Interface,
    Delegate,
}

fn event_mapping(trait_name: &str, method_name: &str) -> Option<(&'static str, u32)> {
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

/// Parses the outer function attribute grammar, including optional and trailing commas.
pub fn function_options(
    input: syn::parse::ParseStream<'_>,
) -> syn::Result<std::vec::Vec<syn::Meta>> {
    let mut options = std::vec::Vec::new();
    while !input.is_empty() {
        options.push(input.parse()?);
        if input.peek(syn::Token![,]) {
            input.parse::<syn::Token![,]>()?;
        }
    }
    Ok(options)
}

/// Options shared by `ustruct`, `uenum`, `uinterface`, and `udelegate`.
#[derive(Default)]
pub struct TypeOptions {
    pub name: Option<syn::LitStr>,
    pub path: Option<syn::LitStr>,
    pub cannot_implement_in_blueprint: bool,
    pub enums: Vec<(String, String)>,
    /// Entries in source order, including repeated keys.
    pub metadata: Vec<(String, String)>,
}

impl Parse for TypeOptions {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let key = input.call(Ident::parse_any)?;
            let name = key.to_string();
            let unsupported =
                || syn::Error::new(key.span(), format!("unsupported type option '{name}'"));

            if input.peek(Token![=]) {
                input.parse::<Token![=]>()?;
                match name.as_str() {
                    "name" => args.name = Some(input.parse()?),
                    "path" => args.path = Some(input.parse()?),
                    _ => {
                        let value: Expr = input.parse()?;
                        let entry = metadata_sugar(&name, &value)?.ok_or_else(unsupported)?;
                        args.metadata.push(entry);
                    }
                }
            } else {
                match name.as_str() {
                    "enums" | "enum_paths" => {
                        let content;
                        syn::braced!(content in input);
                        args.enums.extend(content.parse::<EnumList>()?.0);
                    }
                    "meta" | "metadata" => {
                        let content;
                        syn::parenthesized!(content in input);
                        args.metadata.extend(parse_metadata_entries(&content)?);
                    }
                    "cannot_implement_in_blueprint" => args.cannot_implement_in_blueprint = true,
                    _ => return Err(unsupported()),
                }
            }

            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(args)
    }
}

/// Parsed function options, before macro-specific merging and emission.
#[derive(Default)]
pub struct FunctionOptions {
    pub pure: bool,
    pub call: CallOptions,
    pub reliable: bool,
    pub internal: bool,
    pub exec: bool,
    pub authority_only: bool,
    pub cosmetic: bool,
    pub call_in_editor: bool,
    pub name: Option<String>,
    pub return_class: Option<String>,
    pub enums: Vec<(String, String)>,
    pub defaults: Vec<(String, String)>,
    /// Entries in source order, including repeated keys.
    pub metadata: Vec<(String, String)>,
}

impl Parse for FunctionOptions {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self::default();
        for meta in function_options(input)? {
            match meta {
                Meta::Path(path) => match args.call.parse_function_flag(&path)? {
                    FunctionFlag::CallMode => {}
                    FunctionFlag::Pure => {
                        args.pure = true;
                        args.call.pure = true;
                    }
                    FunctionFlag::Reliable => {
                        args.reliable = true;
                        args.call.reliable = true;
                    }
                    FunctionFlag::Internal => args.internal = true,
                    FunctionFlag::Exec => args.exec = true,
                    FunctionFlag::AuthorityOnly => args.authority_only = true,
                    FunctionFlag::Cosmetic => args.cosmetic = true,
                    FunctionFlag::CallInEditor => args.call_in_editor = true,
                },
                Meta::NameValue(value) => {
                    let name = option_name(&value.path);
                    match name.as_str() {
                        "name" => {
                            let text = member_name_literal(&value.value, "function name override")?;
                            args.name = Some(text.value());
                        }
                        "return_class" | "returns" => {
                            let Expr::Lit(ExprLit {
                                lit: Lit::Str(text),
                                ..
                            }) = &value.value
                            else {
                                return Err(syn::Error::new(
                                    value.value.span(),
                                    "return class override must be a string literal",
                                ));
                            };
                            args.return_class = Some(text.value());
                        }
                        _ => {
                            let Some(entry) = metadata_sugar(&name, &value.value)? else {
                                return Err(syn::Error::new(
                                    value.path.span(),
                                    format!("unsupported #[ufunction] option '{name}'"),
                                ));
                            };
                            args.metadata.push(entry);
                        }
                    }
                }
                Meta::List(list) => match option_name(&list.path).as_str() {
                    "enums" | "enum_paths" => args.enums.extend(list.parse_args::<EnumList>()?.0),
                    "defaults" => args.defaults.extend(list.parse_args::<DefaultList>()?.0),
                    "meta" | "metadata" => args.metadata.extend(parse_meta_entry(&list)?),
                    _ => {
                        return Err(syn::Error::new(
                            list.span(),
                            "nested #[ufunction] options are not supported",
                        ));
                    }
                },
            }
        }
        Ok(args)
    }
}

fn option_name(path: &syn::Path) -> String {
    path.segments.last().map(|segment| segment.ident.to_string()).unwrap_or_default()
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

/// A bare function option after alias normalization.
pub enum FunctionFlag {
    CallMode,
    Pure,
    Reliable,
    Internal,
    Exec,
    AuthorityOnly,
    Cosmetic,
    CallInEditor,
}

#[derive(Clone, Copy, Default)]
pub struct CallOptions {
    pub event: bool,
    pub implementable: bool,
    pub server: bool,
    pub client: bool,
    pub multicast: bool,
    pub with_validation: bool,
    pub reliable: bool,
    pub pure: bool,
}

impl CallOptions {
    /// Applies a call mode or returns the flag used during emission.
    pub fn parse_function_flag(&mut self, path: &syn::Path) -> syn::Result<FunctionFlag> {
        let name = option_name(path);
        if self.apply_flag(&name) {
            return Ok(FunctionFlag::CallMode);
        }
        Ok(match name.as_str() {
            "pure" => FunctionFlag::Pure,
            "reliable" => FunctionFlag::Reliable,
            "internal" | "blueprint_internal_use_only" => FunctionFlag::Internal,
            "exec" => FunctionFlag::Exec,
            "authority_only" | "blueprint_authority_only" => FunctionFlag::AuthorityOnly,
            "cosmetic" | "blueprint_cosmetic" => FunctionFlag::Cosmetic,
            "call_in_editor" => FunctionFlag::CallInEditor,
            _ => {
                return Err(syn::Error::new_spanned(
                    path,
                    format!("unsupported #[ufunction] option '{name}'"),
                ));
            }
        })
    }

    /// Returns false for flags outside the shared call-mode policy.
    pub fn apply_flag(&mut self, name: &str) -> bool {
        match name {
            "event" => self.event = true,
            "implementable" | "blueprint_implementable_event" => {
                self.implementable = true;
                self.event = true;
            }
            "server" => self.server = true,
            "client" => self.client = true,
            "multicast" => self.multicast = true,
            "with_validation" | "validate" => self.with_validation = true,
            _ => return false,
        }
        true
    }

    pub fn merge(&mut self, extra: Self) {
        self.event |= extra.event;
        self.implementable |= extra.implementable;
        self.server |= extra.server;
        self.client |= extra.client;
        self.multicast |= extra.multicast;
        self.with_validation |= extra.with_validation;
        self.reliable |= extra.reliable;
        self.pure |= extra.pure;
    }

    pub fn is_validation_method(self, sig: &Signature) -> bool {
        self.with_validation && sig.ident.to_string().starts_with("validate_")
    }

    pub fn validate(self, sig: &Signature) -> syn::Result<()> {
        let rpc_modes = u8::from(self.server) + u8::from(self.client) + u8::from(self.multicast);
        let fail = |message| Err(syn::Error::new(sig.ident.span(), message));
        if rpc_modes > 1 {
            return fail("#[ufunction] accepts at most one of server/client/multicast");
        }
        if sig.receiver().is_none() && (self.event || rpc_modes > 0 || self.with_validation) {
            return fail("static functions cannot be events, RPCs or validated RPCs");
        }
        if self.with_validation && rpc_modes == 0 {
            return fail("#[ufunction(with_validation)] requires an RPC mode");
        }
        if self.reliable && rpc_modes == 0 {
            return fail("#[ufunction(reliable)] requires an RPC mode");
        }
        if rpc_modes == 0 {
            return Ok(());
        }
        if self.event || self.implementable || self.pure {
            return fail("network RPCs cannot be events or pure functions");
        }
        if sig.asyncness.is_some()
            || matches!(sig.safety, Safety::Unsafe(_))
            || sig.variadic.is_some()
            || !sig.generics.params.is_empty()
            || !sig
                .receiver()
                .is_some_and(|receiver| matches!(receiver.kind, ReceiverKind::Reference(..)))
        {
            return fail(
                "network RPCs require a safe, synchronous, non-generic &self or &mut self method",
            );
        }
        if let ReturnType::Type(_, ty) = &sig.output
            && !matches!(&**ty, Type::Tuple(tuple) if tuple.elems.is_empty())
        {
            return Err(syn::Error::new(ty.span(), "network RPCs cannot publish return values"));
        }
        for input in &sig.inputs {
            let FnArg::Typed(arg) = input else {
                continue;
            };
            if arg.attrs.iter().any(|attr| attribute_is(attr, "out"))
                || matches!(&*arg.ty, Type::Reference(reference) if reference.mutability.is_some())
            {
                return Err(syn::Error::new(
                    arg.span(),
                    "network RPCs accept inputs only; mutable or out parameters are not supported",
                ));
            }
            if matches!(&*arg.ty, Type::Reference(reference)
                if matches!(&*reference.elem, Type::Path(path) if path.path.is_ident("Self")))
            {
                return Err(syn::Error::new(arg.ty.span(), RPC_INPUT_ERROR));
            }
            // A top-level shared borrow is copied into the frame. Array elements
            // must themselves be owned, even for a borrowed RsArray<T>.
            let ty = match &*arg.ty {
                Type::Reference(reference) => &*reference.elem,
                ty => ty,
            };
            let Type::Path(path) = ty else {
                return Err(syn::Error::new(ty.span(), RPC_INPUT_ERROR));
            };
            // Named types may be enum overrides, resolved during macro lowering.
            if let Some(kind) = rust_kind(ty) {
                let element = path.path.segments.last().and_then(|segment| {
                    let PathArguments::AngleBracketed(args) = &segment.arguments else {
                        return None;
                    };
                    let GenericArgument::Type(element @ Type::Path(_)) = args.args.first()? else {
                        return None;
                    };
                    rust_kind(element)
                });
                if !rpc_input_supported(kind, element) {
                    return Err(syn::Error::new(arg.ty.span(), RPC_INPUT_ERROR));
                }
            }
        }
        Ok(())
    }
}

/// A reverse thunk alone is not a safe encoder for an owned outgoing UE frame.
pub const RPC_INPUT_ERROR: &str = "unsupported network RPC input; use a scalar, string/name, enum, checked object/class/interface or flat scalar RsArray";

pub fn rpc_input_supported(kind: TypeKind, element: Option<TypeKind>) -> bool {
    kind.is_detachable_frame_leaf()
        || kind.is_forward_frame_reference()
        || kind.is_forward_frame_enum()
        || (kind == TypeKind::Array
            && element.is_some_and(TypeKind::is_forward_frame_container_element))
}

/// 将 Rust 风格的小写选项名映射为 UE 元数据键。
pub fn canonical_key(name: &str) -> String {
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

/// Parses a shorthand entry, leaving unknown options for the caller to handle.
pub fn metadata_sugar(name: &str, value: &Expr) -> syn::Result<Option<(String, String)>> {
    let key = canonical_key(name);
    if key == name {
        return Ok(None);
    }
    Ok(Some((key, meta_value_string(value)?)))
}

/// Identifies standalone metadata attributes consumed by script enum expansion.
pub fn is_metadata_attribute(attribute: &Attribute) -> bool {
    let path = attribute.path();
    path.is_ident("meta") || path.is_ident("metadata")
}

/// Parses standalone metadata, leaving attributes owned by other macros untouched.
pub fn metadata_attribute(attribute: &Attribute) -> syn::Result<Vec<(String, String)>> {
    if !is_metadata_attribute(attribute) {
        return Ok(Vec::new());
    }
    let syn::Meta::List(list) = &attribute.meta else {
        return Err(syn::Error::new_spanned(attribute, "expected a metadata key = value list"));
    };
    parse_meta_entry(list)
}

/// 解析 `meta(...)` 或 `metadata(...)` 列表。
pub fn parse_meta_entry(list: &syn::MetaList) -> syn::Result<Vec<(String, String)>> {
    list.parse_args_with(parse_metadata_entries)
}

fn parse_metadata_entries(input: ParseStream<'_>) -> syn::Result<Vec<(String, String)>> {
    let entries = Punctuated::<syn::MetaNameValue, Token![,]>::parse_terminated(input)?;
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
pub fn meta_value_string(expr: &Expr) -> syn::Result<String> {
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

fn validation_partner_name(sig: &Signature) -> String {
    format!("validate_{}", sig.ident)
}

/// Names to exclude from reflection even when validation is enabled only on the RPC method.
pub fn validation_companions<'a>(
    methods: impl IntoIterator<Item = (&'a Signature, CallOptions)>,
) -> BTreeSet<String> {
    methods
        .into_iter()
        .filter(|(sig, options)| options.with_validation && !options.is_validation_method(sig))
        .map(|(sig, _)| validation_partner_name(sig))
        .collect()
}

pub fn validation_partner<'a>(
    item: &'a syn::ItemImpl,
    sig: &Signature,
) -> syn::Result<&'a syn::ImplItemFn> {
    let name = validation_partner_name(sig);
    let mut candidates = item.items.iter().filter_map(|item| match item {
        syn::ImplItem::Fn(method) if method.sig.ident == name.as_str() => Some(method),
        _ => None,
    });
    let partner = candidates.next().ok_or_else(|| {
        syn::Error::new(
            sig.ident.span(),
            format!("#[ufunction(with_validation)] requires a companion method '{name}'"),
        )
    })?;

    let is_conditional = |attrs: &[Attribute]| {
        attrs.iter().any(|attr| attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"))
    };
    // The offline AST can contain alternatives that rustc will configure away.
    if candidates.next().is_some() || is_conditional(&partner.attrs) {
        return Ok(partner);
    }

    let signature = &partner.sig;
    if signature.receiver().is_none() {
        return Err(syn::Error::new(
            signature.ident.span(),
            format!("validation companion '{name}' must have a self receiver"),
        ));
    }

    // The generated method call supplies one argument per typed RPC input.
    let typed_inputs = |signature: &Signature| {
        signature.inputs.iter().filter(|arg| matches!(arg, FnArg::Typed(_))).count()
    };
    let expected = typed_inputs(sig);
    let fixed = typed_inputs(signature);
    let conditional_inputs = |signature: &Signature| {
        signature.inputs.iter().any(|arg| match arg {
            FnArg::Typed(arg) => is_conditional(&arg.attrs),
            FnArg::Receiver(_) => false,
        })
    };
    if !conditional_inputs(sig) && !conditional_inputs(signature) {
        let variadic = signature.variadic.is_some();
        if fixed > expected || (!variadic && fixed != expected) {
            let minimum = if variadic {
                "at least "
            } else {
                ""
            };
            return Err(syn::Error::new(
                signature.ident.span(),
                format!(
                    "validation companion '{name}' declares {minimum}{fixed} explicit parameters, but the RPC supplies {expected} arguments"
                ),
            ));
        }
    }

    // The generated call uses unwrap_or(false); aliases and other types are left to rustc.
    let unit_output = match &signature.output {
        ReturnType::Default => true,
        ReturnType::Type(_, ty) => {
            let mut ty = ty.as_ref();
            loop {
                match ty {
                    Type::Paren(paren) => ty = &paren.elem,
                    Type::Group(group) => ty = &group.elem,
                    Type::Tuple(tuple) => break tuple.elems.is_empty(),
                    _ => break false,
                }
            }
        }
    };
    if unit_output {
        let span = match &signature.output {
            ReturnType::Default => signature.ident.span(),
            output => output.span(),
        };
        return Err(syn::Error::new(
            span,
            format!("validation companion '{name}' must return bool, not unit"),
        ));
    }
    Ok(partner)
}

pub fn enum_values(item: &syn::ItemEnum) -> syn::Result<std::vec::Vec<i64>> {
    if item.variants.is_empty() {
        return Err(syn::Error::new(item.ident.span(), "script enum must declare a value"));
    }
    let mut next = 0i64;
    let mut names = BTreeSet::new();
    let mut values = BTreeSet::new();
    let mut output = std::vec::Vec::new();
    for variant in &item.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(
                variant.fields.span(),
                "script enum values must be fieldless",
            ));
        }
        if !names.insert(variant.ident.to_string().to_ascii_lowercase()) {
            return Err(syn::Error::new(
                variant.ident.span(),
                "duplicate script enum value name (reflection names are case-insensitive)",
            ));
        }
        let value = match &variant.discriminant {
            Some((_, expr)) => enum_integer(expr)?,
            None => next,
        };
        if !(0..=i64::from(u8::MAX)).contains(&value) {
            return Err(syn::Error::new(
                variant.span(),
                format!(
                    "script enum discriminant {value} does not fit Unreal's Blueprint byte storage (0..=255)"
                ),
            ));
        }
        if !values.insert(value) {
            return Err(syn::Error::new(
                variant.span(),
                format!("duplicate script enum discriminant {value}"),
            ));
        }
        output.push(value);
        next = value + 1;
    }
    Ok(output)
}

fn enum_integer(expr: &syn::Expr) -> syn::Result<i64> {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(value),
            ..
        }) => value.base10_parse(),
        syn::Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => {
            enum_integer(&unary.expr)?
                .checked_neg()
                .ok_or_else(|| syn::Error::new(expr.span(), "enum discriminant overflow"))
        }
        _ => Err(syn::Error::new(expr.span(), "enum discriminants must be integer literals")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    #[test]
    fn type_options_preserve_delimiters_order_and_optional_commas() {
        let args: TypeOptions = syn::parse_str(
            r#"
            name = "FInitial" name = "FFinal" path = "/Script/Fixture.FFinal"
            cannot_implement_in_blueprint
            enums { Mode = "/Script/Fixture.EMode" type = "/Script/Fixture.EType" }
            enum_paths { Mode = "/Script/Fixture.EOtherMode", }
            meta(ns::DisplayName = "initial", Enabled = true,)
            display_name = "final", metadata(Count = 42, Scale = 1.5),
        "#,
        )
        .expect("valid type options");

        assert_eq!(args.name.unwrap().value(), "FFinal");
        assert_eq!(args.path.unwrap().value(), "/Script/Fixture.FFinal");
        assert!(args.cannot_implement_in_blueprint);
        fn pairs(entries: &[(String, String)]) -> Vec<(&str, &str)> {
            entries.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect()
        }
        assert_eq!(
            pairs(&args.enums),
            [
                ("Mode", "/Script/Fixture.EMode"),
                ("type", "/Script/Fixture.EType"),
                ("Mode", "/Script/Fixture.EOtherMode"),
            ]
        );
        assert_eq!(
            pairs(&args.metadata),
            [
                ("DisplayName", "initial"),
                ("Enabled", "true"),
                ("DisplayName", "final"),
                ("Count", "42"),
                ("Scale", "1.5"),
            ]
        );
    }

    #[test]
    fn type_options_reject_invalid_forms() {
        for (source, expected) in [
            ("unknown", "unsupported type option 'unknown'"),
            ("unknown = true", "unsupported type option 'unknown'"),
            ("name = 0", "string literal"),
            ("path = SomePath", "string literal"),
            (r#"enums(Mode = "path")"#, "expected curly braces"),
            ("enum_paths { Mode = 0 }", "string literal"),
            ("meta { Enabled = true }", "expected parentheses"),
            (
                "metadata(Enabled = compute())",
                "metadata values must be string, number or bool literals",
            ),
            ("category = Gameplay", "metadata values must be string, number or bool literals"),
        ] {
            let error = syn::parse_str::<TypeOptions>(source).err().expect("invalid type options");
            assert!(error.to_string().contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn class_registry_references_check_component_paths_and_delegate_names() {
        for (option, reference) in [
            ("components", "Root"),
            ("components", "StaticMeshComponent_C"),
            ("components", "/Script/Engine.StaticMeshComponent"),
            ("override_components", "/Game/Props/Mesh.Mesh_C"),
            ("delegates", "FSignal"),
            ("single_delegates", "FCompleted"),
        ] {
            let source = format!("{option} = {{ entry: {reference:?} }}");
            syn::parse_str::<ClassOptions>(&source)
                .unwrap_or_else(|error| panic!("{source}: {error}"));
        }

        for (option, reference, expected) in [
            ("components", "Unknown.Mesh", "short class names"),
            ("components", "/Script/Engine", "component object paths"),
            ("components", "/Script/.Mesh", "component object paths"),
            ("components", "/Script/Engine.", "component object paths"),
            ("components", "/Script/Engine.Mesh.Extra", "component object paths"),
            ("components", "/Script/Mount.Extra/Engine.Mesh", "after the final '/'"),
            ("components", "/Script//Engine.Mesh", "nonempty segments"),
            ("delegates", "/Script/Fixture.FSignal", "bare reflected names"),
            ("delegates", "Signal", "start with 'F'"),
            ("delegates", "F", "start with 'F'"),
            ("single_delegates", "F Signal", "whitespace"),
        ] {
            let source = format!("{option} = {{ entry: {reference:?} }}");
            let error = syn::parse_str::<ClassOptions>(&source)
                .err()
                .unwrap_or_else(|| panic!("{source} unexpectedly parsed"));
            assert!(error.to_string().contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn class_delegate_properties_share_the_field_name_scope() {
        let options: ClassOptions =
            syn::parse_str(r#"delegates = { value: "FSignal" }"#).expect("delegate entry");
        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture {
                #[uproperty]
                value: i32,
                #[uproperty(name = "Other")]
                other: i32,
            }
        };
        let error = class_properties(
            &item.fields,
            PropertyOwner::Class,
            &options.delegates,
            &options.single_delegates,
            options.custom_replication,
        )
        .unwrap_err();
        assert!(error.to_string().contains("duplicate reflected delegate name 'Value'"));

        // The field-only entry point keeps the original field diagnostic.
        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture {
                #[uproperty]
                value: i32,
                #[uproperty(name = "VALUE")]
                other: i32,
            }
        };
        let error = properties(&item.fields, PropertyOwner::Class).unwrap_err();
        assert!(error.to_string().contains("duplicate reflected field name 'VALUE'"));
    }

    #[test]
    fn class_registry_entries_reject_duplicate_descriptor_names() {
        for (source, expected) in [
            (
                r#"components = { root: "Root" Root: "Other" }"#,
                "duplicate reflected component name 'Root'",
            ),
            (
                r#"components = { root: "Root" } override_components = { Root: "Other" }"#,
                "duplicate reflected component name 'Root'",
            ),
            (
                r#"delegates = { on_changed: "FSignal" OnChanged: "FOther" }"#,
                "duplicate reflected delegate name 'OnChanged'",
            ),
            (
                r#"delegates = { changed: "FSignal" } single_delegates = { Changed: "FOther" }"#,
                "duplicate reflected delegate name 'Changed'",
            ),
            (
                r#"components = { mesh: "Root" } delegates = { mesh: "FSignal" }"#,
                "component and delegate entries share the reflected name 'Mesh'",
            ),
        ] {
            let error = syn::parse_str::<ClassOptions>(source)
                .err()
                .unwrap_or_else(|| panic!("{source} unexpectedly parsed"));
            assert!(error.to_string().contains(expected), "{source}: {error}");
            if expected.starts_with("duplicate") {
                assert!(error.to_string().contains("case-insensitive"), "{source}: {error}");
            }
        }

        // Distinct names stay accepted even when the entries share a registry.
        syn::parse_str::<ClassOptions>(
            r#"components = { root: "Root" } override_components = { inherited: "Inherited" }
               delegates = { changed: "FSignal" } single_delegates = { completed: "FCompleted" }"#,
        )
        .expect("distinct registry entries");
    }

    #[test]
    fn reflection_names_share_case_insensitive_scope_rules() {
        let mut names = ReflectionNames::new();
        names.insert(ReflectionScope::Type, "AFoo", 1usize);
        names.insert(ReflectionScope::Type, "afoo", 2usize);
        names.insert(ReflectionScope::Member("UFixture".to_string()), "AFoo", 3usize);
        names.insert(ReflectionScope::Member("UFixture".to_string()), "afoo", 5usize);
        names.insert(ReflectionScope::Member("UOther".to_string()), "AFoo", 4usize);

        assert_eq!(names.type_count(), 1);
        assert!(names.contains_type("aFOO"));
        assert_eq!(names.type_names().collect::<Vec<_>>(), ["AFoo"]);
        assert_eq!(
            names
                .registrations(&ReflectionScope::Type, "afoo")
                .iter()
                .map(|entry| entry.location)
                .collect::<Vec<_>>(),
            [1, 2],
        );

        let groups: Vec<_> = names
            .duplicate_groups()
            .map(|(scope, entries)| (scope.clone(), entries.len()))
            .collect();
        assert_eq!(
            groups,
            [(ReflectionScope::Type, 2), (ReflectionScope::Member("UFixture".to_string()), 2),],
        );
    }

    #[test]
    fn accessor_options_check_literals_without_resolving_functions() {
        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture {
                #[uproperty(getter = "NamedByAnotherImpl", setter = "WriteValue")]
                value: i32,
            }
        };
        assert!(properties(&item.fields, PropertyOwner::Class).is_ok());

        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture { #[uproperty(getter = read_value)] value: i32 }
        };
        assert!(
            properties(&item.fields, PropertyOwner::Class)
                .unwrap_err()
                .to_string()
                .contains("string literal")
        );

        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture { #[uproperty(setter = "None")] value: i32 }
        };
        assert!(
            properties(&item.fields, PropertyOwner::Class)
                .unwrap_err()
                .to_string()
                .contains("invalid reflected name")
        );
    }

    #[test]
    fn accessor_signatures_reject_unregisterable_shapes() {
        let getter: Signature = syn::parse_quote!(fn read(&self) -> i32);
        accessor_signature(&getter, false).unwrap();
        let setter: Signature = syn::parse_quote!(fn write(&mut self, value: i32));
        accessor_signature(&setter, true).unwrap();

        let getter_with_parameter: Signature = syn::parse_quote!(fn read(&self, value: i32) -> i32);
        assert!(
            accessor_signature(&getter_with_parameter, false)
                .unwrap_err()
                .to_string()
                .contains("getters must take no parameters")
        );

        let getter_without_value: Signature = syn::parse_quote!(fn read(&self));
        assert!(
            accessor_signature(&getter_without_value, false)
                .unwrap_err()
                .to_string()
                .contains("getters must return a value")
        );

        let setter_without_parameter: Signature = syn::parse_quote!(fn write(&mut self));
        assert!(
            accessor_signature(&setter_without_parameter, true)
                .unwrap_err()
                .to_string()
                .contains("setters must take exactly one parameter")
        );

        let setter_with_value: Signature =
            syn::parse_quote!(fn write(&mut self, value: i32) -> i32);
        assert!(
            accessor_signature(&setter_with_value, true)
                .unwrap_err()
                .to_string()
                .contains("setters must not return a value")
        );

        let static_getter: Signature = syn::parse_quote!(fn read() -> i32);
        assert!(
            accessor_signature(&static_getter, false)
                .unwrap_err()
                .to_string()
                .contains("instance functions")
        );

        let variadic_getter: Signature =
            syn::parse_quote!(unsafe extern "C" fn read(&self, ...) -> i32);
        assert!(
            accessor_signature(&variadic_getter, false)
                .unwrap_err()
                .to_string()
                .contains("cannot be variadic")
        );

        let out_setter: Signature = syn::parse_quote!(fn write(&mut self, #[out] value: &mut i32));
        assert!(
            accessor_signature(&out_setter, true)
                .unwrap_err()
                .to_string()
                .contains("cannot take #[out] parameters")
        );
    }

    fn check_accessor_value(
        property: Type,
        property_enum_override: bool,
        signature: Signature,
        accessor: &str,
        setter: bool,
    ) -> syn::Result<()> {
        accessor_value_type(&property, property_enum_override, &signature, accessor, setter)
    }

    #[test]
    fn accessor_value_types_follow_the_property_shape() {
        check_accessor_value(
            syn::parse_quote!(i32),
            false,
            syn::parse_quote!(fn read(&self) -> i32),
            "Read",
            false,
        )
        .unwrap();
        check_accessor_value(
            syn::parse_quote!(i32),
            false,
            syn::parse_quote!(fn write(&mut self, value: i32)),
            "Write",
            true,
        )
        .unwrap();

        // Aliased spellings with the same reflected kind are compatible.
        check_accessor_value(
            syn::parse_quote!(String),
            false,
            syn::parse_quote!(fn read(&self) -> &str),
            "Read",
            false,
        )
        .unwrap();

        let error = check_accessor_value(
            syn::parse_quote!(i32),
            false,
            syn::parse_quote!(fn read(&self) -> String),
            "Read",
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("getter 'Read' value type must match"));
        assert!(error.contains("expected int32, found string"));

        // The same mismatch is visible through a setter parameter.
        let error = check_accessor_value(
            syn::parse_quote!(i32),
            false,
            syn::parse_quote!(fn write(&mut self, value: f32)),
            "Write",
            true,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("setter 'Write' value type must match"));
        assert!(error.contains("expected int32, found float"));

        // Container kind and nested element kinds participate in the shape.
        check_accessor_value(
            syn::parse_quote!(RsArray<FName>),
            false,
            syn::parse_quote!(fn read(&self) -> RsArray<FName>),
            "Read",
            false,
        )
        .unwrap();
        let error = check_accessor_value(
            syn::parse_quote!(RsArray<i32>),
            false,
            syn::parse_quote!(fn read(&self) -> RsArray<i64>),
            "Read",
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("expected array<int32>, found array<int64>"));

        // Unknown named types share the macro's struct/enum inference, but their
        // reflected identity still belongs to the host registry.
        check_accessor_value(
            syn::parse_quote!(FNested),
            false,
            syn::parse_quote!(fn read(&self) -> FOther),
            "Read",
            false,
        )
        .unwrap();
        let error = check_accessor_value(
            syn::parse_quote!(FNested),
            false,
            syn::parse_quote!(fn read(&self) -> i32),
            "Read",
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("expected struct, found int32"));

        // `enum_path` makes a naming-convention struct an enum, matching the
        // macro's property lowering before the host resolves the actual path.
        check_accessor_value(
            syn::parse_quote!(Color),
            true,
            syn::parse_quote!(fn read(&self) -> EColor),
            "Read",
            false,
        )
        .unwrap();
        // A function `enums(...)` option can promote the accessor's struct to an
        // enum too, so that direction stays with the host. An enum cannot be
        // demoted to a struct, so the reverse remains a static mismatch.
        check_accessor_value(
            syn::parse_quote!(Color),
            true,
            syn::parse_quote!(fn read(&self) -> Color),
            "Read",
            false,
        )
        .unwrap();
        let error = check_accessor_value(
            syn::parse_quote!(Color),
            false,
            syn::parse_quote!(fn read(&self) -> EColor),
            "Read",
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("expected struct, found enum"));
    }

    #[test]
    fn accessor_value_types_that_need_resolution_are_accepted() {
        check_accessor_value(
            syn::parse_quote!(FNested),
            false,
            syn::parse_quote!(fn read(&self) -> &FNested),
            "Read",
            false,
        )
        .unwrap();
        check_accessor_value(
            syn::parse_quote!(Option<i32>),
            false,
            syn::parse_quote!(fn write(&mut self, value: Option<i32>)),
            "Write",
            true,
        )
        .unwrap();
        // Opaque syntax (tuples, slices, macros) is left to rustc and the host.
        check_accessor_value(
            syn::parse_quote!(i32),
            false,
            syn::parse_quote!(fn read(&self) -> (i32, i32)),
            "Read",
            false,
        )
        .unwrap();
    }

    #[test]
    fn accessors_report_syntactic_value_type_mismatches() {
        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture {
                #[uproperty(getter = "ReadValue")]
                value: i32,
            }
        };
        let mut functions: BTreeMap<(String, String), Vec<Signature>> = BTreeMap::new();
        functions.insert(
            ("ufixture".to_string(), "readvalue".to_string()),
            vec![syn::parse_quote!(fn read_value(&self) -> String)],
        );

        let error =
            accessors(&item.ident, &item.fields, PropertyOwner::Class, &functions).unwrap_err();
        let error = error.to_string();
        assert!(error.contains("property 'Value': getter 'ReadValue' value type must match"));
        assert!(error.contains("expected int32, found string"));
    }

    #[test]
    fn accessors_apply_the_property_enum_override() {
        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture {
                #[uproperty(getter = "ReadColor", enum_path = "/Script/Fixture.EColor")]
                color: Color,
            }
        };
        let mut functions: BTreeMap<(String, String), Vec<Signature>> = BTreeMap::new();
        functions.insert(
            ("ufixture".to_string(), "readcolor".to_string()),
            vec![syn::parse_quote!(fn read_color(&self) -> EColor)],
        );

        accessors(&item.ident, &item.fields, PropertyOwner::Class, &functions).unwrap();
    }

    #[test]
    fn accessors_check_only_functions_declared_in_the_same_scan() {
        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture {
                #[uproperty(getter = "ReadValue")]
                value: i32,
                #[uproperty(setter = "WriteValue")]
                named: i32,
                #[uproperty(getter = "Unresolved")]
                missing: i32,
            }
        };
        let mut functions: BTreeMap<(String, String), Vec<Signature>> = BTreeMap::new();
        functions.insert(
            ("ufixture".to_string(), "readvalue".to_string()),
            vec![syn::parse_quote!(fn read_value(&self, value: i32) -> i32)],
        );
        functions.insert(
            ("ufixture".to_string(), "writevalue".to_string()),
            vec![syn::parse_quote!(fn write_value(&mut self, value: i32))],
        );

        let error =
            accessors(&item.ident, &item.fields, PropertyOwner::Class, &functions).unwrap_err();
        assert!(error.to_string().contains("property 'Value'"));
        assert!(error.to_string().contains("getters must take no parameters"));

        let _ = functions.remove(&("ufixture".to_string(), "readvalue".to_string()));
        accessors(&item.ident, &item.fields, PropertyOwner::Class, &functions).unwrap();
        accessors(&item.ident, &item.fields, PropertyOwner::Struct, &functions).unwrap();
    }

    #[test]
    fn ambiguous_accessor_candidates_stay_with_host_resolution() {
        let item: syn::ItemStruct = syn::parse_quote! {
            struct UFixture {
                #[uproperty(getter = "ReadValue")]
                value: i32,
            }
        };
        let mut functions: BTreeMap<(String, String), Vec<Signature>> = BTreeMap::new();
        functions.insert(
            ("ufixture".to_string(), "readvalue".to_string()),
            vec![
                syn::parse_quote!(fn read_value(&self) -> i32),
                syn::parse_quote!(fn read_value(&self, value: i32) -> i32),
            ],
        );

        accessors(&item.ident, &item.fields, PropertyOwner::Class, &functions).unwrap();
    }

    #[test]
    fn property_replacement_checks_known_container_roles_only() {
        let item: syn::ItemStruct = syn::parse_quote! {
            struct FFixture {
                #[uproperty]
                values: RsMap<FName, RsArray<FText>>,
                #[uproperty]
                optional: Option<FText>,
                #[uproperty]
                enum_keys: RsSet<EFixture>,
                #[uproperty]
                opaque: RsMap<FNamed, Opaque<RsSet<FText>>>,
                #[uproperty]
                associated: RsSet<<T as Trait>::FText>,
                local: RsSet<FText>,
            }
        };
        for owner in [PropertyOwner::Class, PropertyOwner::Struct] {
            properties(&item.fields, owner).unwrap();
        }

        let unsupported: [Type; 2] = [
            syn::parse_quote!(RsArray<rureal::RsSet<core::option::Option<rureal::FText>>>),
            syn::parse_quote!(RsMap<FName, RsSet<FText>>),
        ];
        for ty in unsupported {
            let item: syn::ItemStruct = syn::parse_quote! {
                struct UFixture { #[uproperty] value: #ty }
            };
            let error = properties(&item.fields, PropertyOwner::Class).unwrap_err();
            assert_eq!(
                error.to_string(),
                "`FText` does not support hashing for whole-property replacement"
            );
        }
    }

    #[test]
    fn parameter_names_are_checked_after_reflection_name_conversion() {
        let sig: Signature = syn::parse_quote!(fn fixture(some_value: i32, SomeValue: i32));
        let error = signature(&sig, false).unwrap_err();
        assert!(error.to_string().contains("duplicate reflected parameter"));

        let sig: Signature = syn::parse_quote!(fn fixture(return_value: i32) -> i32);
        assert!(signature(&sig, false).is_err());
    }

    #[test]
    fn explicit_out_and_flat_slots_obey_their_signature_context() {
        let sig: Signature = syn::parse_quote!(fn fixture(#[out] value: &mut i32));
        assert!(signature(&sig, false).is_ok());
        assert!(signature(&sig, true).is_err());
        let sig: Signature = syn::parse_quote!(fn fixture(value: RsArray<i32>));
        assert!(signature(&sig, false).is_ok());
        assert!(signature(&sig, true).is_err());
    }

    #[test]
    fn script_function_containers_reject_script_structs_with_clear_errors() {
        let array: Signature = syn::parse_quote!(fn fixture(values: RsArray<FProbeStats>) -> i32);
        let error = signature(&array, false).unwrap_err();
        assert!(error.to_string().contains("containers cannot hold script structs"));

        let map_value: Signature =
            syn::parse_quote!(fn fixture(values: RsMap<FName, FProbeStats>) -> i32);
        let error = signature(&map_value, false).unwrap_err();
        assert!(error.to_string().contains("containers cannot hold script structs"));

        let map_key: Signature =
            syn::parse_quote!(fn fixture(values: RsMap<FProbeStats, i32>) -> i32);
        let error = signature(&map_key, false).unwrap_err();
        assert!(error.to_string().contains("map keys cannot be script structs"));

        let enum_map: Signature =
            syn::parse_quote!(fn fixture(values: RsMap<EActorMode, i32>) -> i32);
        assert!(signature(&enum_map, false).is_ok());
    }

    #[test]
    fn reverse_call_admission_does_not_require_detachable_forward_leaves() {
        let sig: Signature = syn::parse_quote! {
            fn fixture(values: RsArray<UObj<UObject>>) -> RsMap<SubclassOf<UObject>, UInterface<IFixture>>
        };
        assert!(signature(&sig, false).is_ok());
        assert!(signature(&sig, true).is_err());
    }
}
