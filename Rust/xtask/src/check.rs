//! `check` 命令：对脚本 crate 做离线静态诊断。
//!
//! 该命令不替代 rustc，只检查 Rureal 宏层面的常见错误：反射名称前缀、重复
//! 注册、RPC 输入及 `with_validation` 伙伴方法、`custom_replication` 实例适配器以及不支持的
//! 映射键与属性整值写入类型。诊断基于语法树而不是逐行文本猜测。
//!
//! 反射名称与访问器检查先收集所有扫描文件，再逐项诊断；因此同一 crate 内跨
//! 文件／模块可见的重复反射名、访问器形状以及语法可判定的访问器值类型可以静态
//! 判定。Unreal 注册表里已有的名称、声明在引擎／基类／未扫描 crate 中的访问器、
//! 需要解析别名或结构／枚举身份的访问器类型，以及最终 UE 类型的成员归属仍由
//! 宿主注册期校验。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use rureal_sys::syntax as rules;
use syn::spanned::Spanned;
use syn::{Attribute, ImplItem, Item, Meta};

use crate::project::find_project_root;

type NameLocation = (PathBuf, usize, Option<(PathBuf, usize)>);
type ReflectionNames = rules::ReflectionNames<NameLocation>;

struct Finding {
    file: PathBuf,
    line: usize,
    message: String,
}

struct AttributeInfo {
    kind: &'static str,
    name: String,
    line: usize,
    /// Delegate property entries parsed from `#[uclass]`; empty for other macros.
    delegates: Vec<rules::DelegateSpec>,
    single_delegates: Vec<rules::DelegateSpec>,
    custom_replication: bool,
}

pub fn check(arguments: Vec<String>) -> Result<(), String> {
    let project_root = parse_project(arguments)
        .or_else(find_project_root)
        .ok_or_else(|| "cannot locate a project root; pass --project <path>".to_string())?;

    let mut files = Vec::new();
    collect_script_files(&project_root.join("Rust"), &mut files)?;
    collect_plugin_files(&project_root.join("Plugins"), &mut files)?;
    files.sort();

    let mut names = ReflectionNames::default();
    let mut findings = Vec::new();
    let mut parsed = Vec::new();
    let mut scanned = 0usize;

    for file in &files {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) => {
                findings.push(Finding {
                    file: file.clone(),
                    line: 1,
                    message: format!("cannot read: {error}"),
                });
                continue;
            }
        };

        let syntax = match syn::parse_file(&text) {
            Ok(syntax) => syntax,
            Err(error) => {
                findings.push(Finding {
                    file: file.clone(),
                    line: error.span().start().line.max(1),
                    message: format!("cannot parse: {error}"),
                });
                continue;
            }
        };

        scanned += 1;
        parsed.push((file.clone(), syntax));
    }

    // Collect callable names before inspecting declarations. This lets an
    // accessor in one file resolve an impl block in another file or module,
    // and it applies the macro's case-insensitive duplicate rule across the
    // separately expanded `#[ufunction]` blocks.
    let mut functions = BTreeMap::new();
    let mut class_counts = BTreeMap::new();
    for (file, syntax) in &parsed {
        collect_accessor_functions(
            file,
            &syntax.items,
            &mut functions,
            &mut names,
            &mut class_counts,
        );
    }

    for (file, syntax) in &parsed {
        inspect_items_with_functions(file, &syntax.items, &functions, &mut names, &mut findings);
    }

    report_duplicate_groups(&names, &class_counts, &project_root, &mut findings);

    for finding in &findings {
        println!(
            "{}:{}: {}",
            display_relative(&finding.file, &project_root),
            finding.line,
            finding.message
        );
    }

    println!("checked {scanned} script file(s): {} issue(s)", findings.len());

    if findings.is_empty() {
        Ok(())
    } else {
        Err(format!("{} issue(s) found", findings.len()))
    }
}

/// Reports reflection names that repeat across separately expanded impl blocks.
fn report_duplicate_groups(
    names: &ReflectionNames,
    class_counts: &BTreeMap<String, usize>,
    project_root: &Path,
    findings: &mut Vec<Finding>,
) {
    for (scope, entries) in names.duplicate_groups() {
        let display_name = &entries[0].name;

        let listing = entries
            .iter()
            .map(|entry| {
                let (file, line, _) = &entry.location;
                format!("{}:{line}", display_relative(file, project_root))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let (file, line, _) = &entries[1].location;
        let message = match scope {
            rules::ReflectionScope::Type => {
                format!("duplicate reflection name '{display_name}' ({listing})")
            }
            rules::ReflectionScope::Member(owner) => {
                // A single macro expansion already reports duplicates inside its
                // own impl block. Only surface members that repeat across impl
                // blocks/files, and only when the scanned source has one class
                // with this Rust identifier; same-named classes in different
                // modules still require host identity resolution.
                if class_counts.get(owner) != Some(&1) {
                    continue;
                }
                let expansions = entries
                    .iter()
                    .filter_map(|entry| entry.location.2.clone())
                    .collect::<BTreeSet<_>>();

                if expansions.len() <= 1 {
                    continue;
                }
                format!(
                    "{} in '{owner}' ({listing})",
                    rules::duplicate_member_name_message("function", display_name),
                )
            }
        };
        findings.push(Finding {
            file: file.clone(),
            line: *line,
            message,
        });
    }
}

#[cfg(test)]
fn inspect_items(
    file: &Path,
    items: &[Item],
    names: &mut ReflectionNames,
    findings: &mut Vec<Finding>,
) {
    let mut functions = BTreeMap::new();
    let mut class_counts = BTreeMap::new();
    collect_accessor_functions(file, items, &mut functions, names, &mut class_counts);

    inspect_items_with_functions(file, items, &functions, names, findings);
    report_duplicate_groups(names, &class_counts, Path::new(""), findings);
}

fn inspect_items_with_functions(
    file: &Path,
    items: &[Item],
    functions: &BTreeMap<(String, String), Vec<syn::Signature>>,
    names: &mut ReflectionNames,
    findings: &mut Vec<Finding>,
) {
    for item in items {
        if let Item::Mod(module) = item
            && let Some((_, nested)) = &module.content
        {
            inspect_items_with_functions(file, nested, functions, names, findings);
        }

        let attributes = attributes_of(item);
        if attributes.is_empty() {
            continue;
        }

        let mut property_owner = None;
        let mut class_delegates = Vec::new();
        let mut class_single_delegates = Vec::new();
        let mut custom_replication = false;
        for attribute in attributes {
            let info = match classify_attribute(attribute, item) {
                Ok(info) => info,
                Err(error) => {
                    report(file, Err(error), findings);
                    continue;
                }
            };
            report(file, inspect_signatures(item, attribute), findings);
            let info = match info {
                Some(info) => info,
                None => continue,
            };

            if let Some(owner) = match info.kind {
                "uclass" => Some(rules::PropertyOwner::Class),
                "ustruct" => Some(rules::PropertyOwner::Struct),
                _ => None,
            } {
                property_owner.get_or_insert(owner);
            }
            if info.kind == "uclass" {
                class_delegates = info.delegates;
                class_single_delegates = info.single_delegates;
                custom_replication = info.custom_replication;
            }
            names.insert(
                rules::ReflectionScope::Type,
                &info.name,
                (file.to_path_buf(), info.line, None),
            );

            if info.kind == "uenum"
                && let Item::Enum(enum_item) = item
            {
                validate_enum_discriminants(file, enum_item, findings);
                inspect_enum_metadata(file, enum_item, findings);
            }
        }

        if let (Some(owner), Item::Struct(structure)) = (property_owner, item) {
            let properties = if owner == rules::PropertyOwner::Class {
                rules::class_properties(
                    &structure.fields,
                    owner,
                    &class_delegates,
                    &class_single_delegates,
                    custom_replication,
                )
            } else {
                rules::properties(&structure.fields, owner)
            };
            let valid = properties.is_ok();
            report(file, properties, findings);
            if valid {
                report(
                    file,
                    rules::accessors(&structure.ident, &structure.fields, owner, functions),
                    findings,
                );
            }
        }
    }
}

/// Collects reflected `#[ufunction]` and `#[uapi]` names and signatures into
/// the shared scan.
///
/// The offline checker calls this for every parsed file, so an accessor in one
/// module can resolve an impl block in another file. Accessors that resolve to
/// an engine/base-class function or a crate that was not scanned stay with the
/// host registry. When the same member name is visible more than once, the
/// duplicate is reported from the shared [`rules::ReflectionNames`] table and
/// accessor shape checks skip the ambiguous name.
fn collect_accessor_functions(
    file: &Path,
    items: &[Item],
    functions: &mut BTreeMap<(String, String), Vec<syn::Signature>>,
    names: &mut ReflectionNames,
    class_counts: &mut BTreeMap<String, usize>,
) {
    for item in items {
        if let Item::Mod(module) = item
            && let Some((_, nested)) = &module.content
        {
            collect_accessor_functions(file, nested, functions, names, class_counts);
        }
        if let Item::Struct(structure) = item
            && structure.attrs.iter().any(|attribute| script_attribute_is(attribute, "uclass"))
        {
            *class_counts.entry(structure.ident.to_string()).or_default() += 1;
        }
        let Item::Impl(block) = item else {
            continue;
        };
        let ufunction =
            block.attrs.iter().find(|attribute| script_attribute_is(attribute, "ufunction"));
        let uapi = block.attrs.iter().find(|attribute| script_attribute_is(attribute, "uapi"));
        let (attribute, is_api) = match (ufunction, uapi) {
            (Some(attribute), _) => (attribute, false),
            (None, Some(attribute)) => (attribute, true),
            (None, None) => continue,
        };
        let syn::Type::Path(path) = &*block.self_ty else {
            continue;
        };
        let Some(segment) = path.path.segments.last() else {
            continue;
        };
        let class_ident = segment.ident.to_string();
        let class = class_ident.to_ascii_lowercase();
        let impl_line = block.span().start().line.max(1);
        let impl_location = (file.to_path_buf(), impl_line);

        // `#[uapi]` expands to the same class function shard as `#[ufunction]`.
        // Collecting its reflected names lets the shared duplicate rule span the
        // separately expanded impl blocks; the item inspection still reports
        // shape errors for the interface methods themselves.
        if is_api {
            let Some((trait_path, _)) = &block.trait_ else {
                continue;
            };
            let trait_name = trait_path
                .segments
                .last()
                .map(|segment| segment.ident.to_string())
                .unwrap_or_default();
            for entry in &block.items {
                let ImplItem::Fn(method) = entry else {
                    continue;
                };
                if method.sig.receiver().is_none() || rules::signature(&method.sig, false).is_err()
                {
                    continue;
                }
                let (name, _, _) = rules::api_method(&trait_name, &method.sig.ident);
                names.insert(
                    rules::ReflectionScope::Member(class_ident.clone()),
                    &name,
                    (
                        file.to_path_buf(),
                        method.sig.ident.span().start().line.max(1),
                        Some(impl_location.clone()),
                    ),
                );
                functions
                    .entry((class.clone(), name.to_ascii_lowercase()))
                    .or_default()
                    .push(method.sig.clone());
            }
            continue;
        }
        let (base, base_name) = match call_options(attribute) {
            Ok(options) => options,
            Err(_) => continue,
        };
        let mut methods = Vec::new();
        for entry in &block.items {
            let ImplItem::Fn(method) = entry else {
                continue;
            };
            let mut options = base;
            let mut name = base_name.clone();
            if let Some(attribute) =
                method.attrs.iter().find(|attribute| attribute.path().is_ident("ufunction"))
            {
                let (extra, extra_name) = match call_options(attribute) {
                    Ok(options) => options,
                    Err(_) => continue,
                };
                options.merge(extra);
                name = extra_name.or(name);
            }
            methods.push((method, options, name));
        }
        let companions = rules::validation_companions(
            methods.iter().map(|(method, options, _)| (&method.sig, *options)),
        );
        for (method, options, name) in methods {
            if options.is_validation_method(&method.sig)
                || companions.contains(&method.sig.ident.to_string())
            {
                continue;
            }
            // Do not publish names from declarations that the shared macro rules
            // reject. The item inspection reports the primary diagnostic; a
            // rejected declaration must not create a duplicate-name finding for a
            // function that will never be registered.
            if options.validate(&method.sig).is_err()
                || rules::signature(&method.sig, false).is_err()
                || (options.with_validation
                    && rules::validation_partner(block, &method.sig).is_err())
            {
                continue;
            }
            let name = name.unwrap_or_else(|| rules::reflected_name(&method.sig.ident));
            names.insert(
                rules::ReflectionScope::Member(class_ident.clone()),
                &name,
                (
                    file.to_path_buf(),
                    method.sig.ident.span().start().line.max(1),
                    Some(impl_location.clone()),
                ),
            );
            functions
                .entry((class.clone(), name.to_ascii_lowercase()))
                .or_default()
                .push(method.sig.clone());
        }
    }
}

fn attributes_of(item: &Item) -> Vec<&Attribute> {
    match item {
        Item::Struct(item) => item.attrs.iter().collect(),
        Item::Enum(item) => item.attrs.iter().collect(),
        Item::Trait(item) => item.attrs.iter().collect(),
        Item::Impl(item) => item.attrs.iter().collect(),
        Item::Union(item) => item.attrs.iter().collect(),
        Item::Fn(item) => item.attrs.iter().collect(),
        Item::Mod(item) => item.attrs.iter().collect(),
        Item::Const(item) => item.attrs.iter().collect(),
        Item::ExternCrate(item) => item.attrs.iter().collect(),
        Item::ForeignMod(item) => item.attrs.iter().collect(),
        Item::Macro(item) => item.attrs.iter().collect(),
        Item::Static(item) => item.attrs.iter().collect(),
        Item::TraitAlias(item) => item.attrs.iter().collect(),
        Item::Type(item) => item.attrs.iter().collect(),
        Item::Use(item) => item.attrs.iter().collect(),
        _ => Vec::new(),
    }
}

fn report(file: &Path, result: syn::Result<()>, findings: &mut Vec<Finding>) {
    if let Err(error) = result {
        findings.push(Finding {
            file: file.to_path_buf(),
            line: error.span().start().line.max(1),
            message: error.to_string(),
        });
    }
}

// A foreign qualified macro can share the same final segment. Recognize only
// the bare spelling and known crate paths; aliases are not resolved here.
fn script_attribute_is(attribute: &Attribute, name: &str) -> bool {
    let path = attribute.path();
    if path.is_ident(name) {
        return true;
    }
    let mut segments = path.segments.iter();
    matches!((segments.next(), segments.next(), segments.next()), (Some(root), Some(leaf), None)
        if (root.ident == "rureal" || root.ident == "rureal_macros") && leaf.ident == name)
}

fn classify_attribute(attribute: &Attribute, item: &Item) -> syn::Result<Option<AttributeInfo>> {
    let Some(kind) = ["uclass", "uenum", "ustruct", "uinterface", "udelegate"]
        .into_iter()
        .find(|kind| script_attribute_is(attribute, kind))
    else {
        return Ok(None);
    };

    let (name, delegates, single_delegates, custom_replication) = if kind == "uclass" {
        let Item::Struct(item) = item else {
            return Err(syn::Error::new(item.span(), "expected a script struct"));
        };
        let options = match &attribute.meta {
            Meta::Path(_) => rules::ClassOptions::default(),
            _ => attribute.parse_args::<rules::ClassOptions>()?,
        };
        let name = rules::class_declaration(
            item,
            options.name.as_ref(),
            options.base.as_ref(),
            options.custom_replication,
            attribute.span(),
        )?
        .0;
        (name, options.delegates, options.single_delegates, options.custom_replication)
    } else {
        // Like the macros, reject a wrong item kind before interpreting options.
        let (ident, prefix) = match (kind, item) {
            ("ustruct", Item::Struct(item)) => (&item.ident, 'F'),
            ("uenum", Item::Enum(item)) => (&item.ident, 'E'),
            ("uinterface", Item::Trait(item)) => (&item.ident, 'I'),
            ("udelegate", Item::Trait(item)) => (&item.ident, 'F'),
            _ => {
                let expected = match kind {
                    "ustruct" => "expected a script struct",
                    "uenum" => "expected a script enum",
                    _ => "expected a script trait",
                };
                return Err(syn::Error::new(item.span(), expected));
            }
        };
        let options = match &attribute.meta {
            Meta::Path(_) => rules::TypeOptions::default(),
            _ => attribute.parse_args::<rules::TypeOptions>()?,
        };
        let name =
            rules::type_identity(ident, options.name.as_ref(), options.path.as_ref(), prefix)?.0;
        (name, Vec::new(), Vec::new(), false)
    };

    Ok(Some(AttributeInfo {
        kind,
        name,
        line: attribute.span().start().line.max(1),
        delegates,
        single_delegates,
        custom_replication,
    }))
}

fn validate_enum_discriminants(file: &Path, item: &syn::ItemEnum, findings: &mut Vec<Finding>) {
    report(file, rules::enum_values(item).map(|_| ()), findings);
}

/// Checks metadata on an enum and its variants without interpreting other attributes.
fn inspect_enum_metadata(file: &Path, item: &syn::ItemEnum, findings: &mut Vec<Finding>) {
    let attrs = item.attrs.iter().chain(item.variants.iter().flat_map(|variant| &variant.attrs));
    for attr in attrs {
        report(file, rules::metadata_attribute(attr).map(|_| ()), findings);
    }
}

fn inspect_signatures(item: &Item, attr: &Attribute) -> syn::Result<()> {
    let mut names = rules::MemberNames::default();
    if (script_attribute_is(attr, "uinterface") || script_attribute_is(attr, "udelegate"))
        && let Item::Trait(item) = item
    {
        let delegate = script_attribute_is(attr, "udelegate");
        let mut methods = 0;
        for entry in &item.items {
            if let syn::TraitItem::Fn(method) = entry {
                methods += 1;
                if !delegate {
                    names.insert(
                        &rules::reflected_name(&method.sig.ident),
                        "function",
                        method.sig.ident.span(),
                    )?;
                }
                rules::signature(&method.sig, true)?;
            }
        }
        if delegate && methods != 1 {
            return Err(syn::Error::new(
                item.ident.span(),
                "#[udelegate] requires exactly one trait method",
            ));
        }
    } else if script_attribute_is(attr, "ufunction") || script_attribute_is(attr, "uapi") {
        let Item::Impl(item) = item else {
            return Err(syn::Error::new(item.span(), "expected a script impl block"));
        };
        let is_api = script_attribute_is(attr, "uapi");
        if is_api && item.trait_.is_none() {
            return Err(syn::Error::new(item.span(), "#[uapi] requires a trait impl block"));
        }
        let trait_name = item
            .trait_
            .as_ref()
            .and_then(|(path, _)| path.segments.last())
            .map(|segment| segment.ident.to_string())
            .unwrap_or_default();
        let (base, base_name) = call_options(attr)?;
        let mut methods = Vec::new();
        for entry in &item.items {
            let ImplItem::Fn(method) = entry else {
                continue;
            };
            if is_api {
                if method.sig.receiver().is_some() {
                    let (name, _, _) = rules::api_method(&trait_name, &method.sig.ident);
                    names.insert(&name, "function", method.sig.ident.span())?;
                    rules::signature(&method.sig, false)?;
                }
                continue;
            }
            let mut options = base;
            let mut ue_name = base_name.clone();
            if let Some(attr) = method.attrs.iter().find(|attr| attr.path().is_ident("ufunction")) {
                let (extra, name) = call_options(attr)?;
                options.merge(extra);
                ue_name = name.or(ue_name);
            }
            methods.push((method, options, ue_name));
        }
        let companions = rules::validation_companions(
            methods.iter().map(|(method, options, _)| (&method.sig, *options)),
        );
        for (method, options, ue_name) in methods {
            if options.is_validation_method(&method.sig)
                || companions.contains(&method.sig.ident.to_string())
            {
                continue;
            }
            options.validate(&method.sig)?;
            if options.with_validation {
                rules::validation_partner(item, &method.sig)?;
            }
            let name = ue_name.unwrap_or_else(|| rules::reflected_name(&method.sig.ident));
            names.insert(&name, "function", method.sig.ident.span())?;
            rules::signature(&method.sig, false)?;
        }
    }
    Ok(())
}

fn call_options(attr: &Attribute) -> syn::Result<(rules::CallOptions, Option<String>)> {
    let options = match &attr.meta {
        Meta::List(_) => attr.parse_args::<rules::FunctionOptions>()?,
        _ => rules::FunctionOptions::default(),
    };
    Ok((options.call, options.name))
}

fn parse_project(arguments: Vec<String>) -> Option<PathBuf> {
    let mut index = 0;
    while index < arguments.len() {
        if arguments[index] == "--project"
            && let Some(value) = arguments.get(index + 1)
        {
            return Some(PathBuf::from(value));
        }
        index += 1;
    }
    None
}

fn collect_script_files(root: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    if !root.is_dir() {
        return Ok(());
    }
    collect_rust_files(root, files, true)
}

fn collect_plugin_files(plugins: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(plugins) else {
        return Ok(());
    };

    for entry in entries.flatten() {
        let rust_root = entry.path().join("Rust");
        if rust_root.is_dir() {
            collect_rust_files(&rust_root, files, true)?;
        }
    }

    Ok(())
}

fn collect_rust_files(
    root: &Path,
    files: &mut Vec<PathBuf>,
    skip_runtime: bool,
) -> Result<(), String> {
    let entries =
        fs::read_dir(root).map_err(|error| format!("cannot read {}: {error}", root.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            if name == "target" || (skip_runtime && (name == "crates" || name == "xtask")) {
                continue;
            }
            collect_rust_files(&path, files, false)?;
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn display_relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script_project(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "rureal-check-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(root.join("Rust")).expect("create fixture");
        root
    }

    fn write_script(root: &Path, name: &str, source: &str) {
        fs::write(root.join("Rust").join(name), source).expect("write script");
    }

    fn attribute(source: &str) -> AttributeInfo {
        let item: Item = syn::parse_str(source).expect("parses as an item");
        let attributes = attributes_of(&item);
        classify_attribute(attributes[0], &item).expect("valid options").expect("script attribute")
    }

    #[test]
    fn bare_class_uses_the_struct_name() {
        let info = attribute("#[uclass] struct AMyActor {}");
        assert_eq!(info.kind, "uclass");
        assert_eq!(info.name, "AMyActor");
    }

    #[test]
    fn explicit_class_name_and_options_follow_macro_grammar() {
        let info = attribute(
            r#"#[rureal::uclass(components = { root: "/Script/Unknown.Root" child: "/Script/Unknown.Child" }
                name = "AMyActor" abstract)] struct Actor {}"#,
        );
        assert_eq!(info.name, "AMyActor");
    }

    /// Reports the literal's line and skips field inspection for the rejected class.
    #[test]
    fn class_registry_reference_reports_literal_line() {
        let source = syn::parse_file(
            r#"#[uclass(single_delegates = {
    changed:
        "/Script/Unknown..Signal"
})]
struct UBad { #[uproperty(unknown)] value: i32 }
#[uclass(components = { mesh: "/Game/Props/Mesh.Mesh_C" }, delegates = { changed: "FSignal" })]
struct UGood {}
"#,
        )
        .expect("parses as Rust items");
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert_eq!(names.type_count(), 1);
        assert!(names.contains_type("ugood"));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].line, 3);
        assert!(findings[0].message.contains("invalid single_delegates registry reference"));
    }

    /// The offline checker parses component/delegate references through the
    /// shared macro grammar and reports mismatched shapes without host lookup.
    #[test]
    fn class_registry_reference_shape_depends_on_component_or_delegate_kind() {
        let source = syn::parse_file(
            r#"#[uclass(
    components = { mesh: "/Script/Engine.StaticMeshComponent" root: "Root" },
    delegates = { changed: "FSignal" },
    single_delegates = { completed: "FCompleted" }
)]
struct UGood {}
#[uclass(components = { mesh: "Unknown.Mesh" })]
struct UDottedComponent {}
#[uclass(delegates = { changed: "/Script/Fixture.FSignal" })]
struct UDelegatePath {}
#[uclass(single_delegates = { completed: "Signal" })]
struct UDelegatePrefix {}
"#,
        )
        .expect("parses as Rust items");
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert_eq!(names.type_count(), 1);
        assert!(names.contains_type("ugood"));
        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (
                    7,
                    "invalid components registry reference \"Unknown.Mesh\": short class names cannot contain '/' or '.'; use an object path starting with '/'"
                ),
                (
                    9,
                    "invalid delegates registry reference \"/Script/Fixture.FSignal\": delegate signatures must be bare reflected names, not object paths"
                ),
                (
                    11,
                    "invalid single_delegates registry reference \"Signal\": delegate signatures must start with 'F'"
                ),
            ],
        );
    }

    #[test]
    fn malformed_class_options_do_not_register_names_or_check_fields() {
        let source = syn::parse_file(
            r#"#[uclass(name = "UExplicit" custom_replication unknown)]
struct Invalid { #[uproperty(unknown)] field: i32 }
#[uclass(override_components = [root: "Unknown.Root"])]
struct AnotherInvalid {}
#[uclass(name = "UExplicit" components = { root: "/Script/Unknown.Root" })]
struct Valid {}
"#,
        )
        .expect("parses as Rust items");
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert_eq!(names.type_count(), 1);
        assert_eq!(names.registrations(&rules::ReflectionScope::Type, "uexplicit").len(), 1);
        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [(1, "unsupported #[uclass] option 'unknown'"), (3, "expected curly braces")],
        );
    }

    #[test]
    fn unsupported_class_replication_does_not_register_or_check_fields() {
        let source: syn::File = syn::parse_quote! {
            #[uclass(custom_replication)]
            struct WrongPrefix { #[uproperty(unknown)] field: i32 }
        };
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert!(names.is_empty());
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("custom_replication requires base"));
    }

    #[test]
    fn method_level_options_are_applied_before_static_validation() {
        let static_event: Item = syn::parse_quote! {
            #[ufunction]
            impl UFixture { #[ufunction(event)] fn event() {} }
        };
        let err = inspect_signatures(&static_event, attributes_of(&static_event)[0]).unwrap_err();
        assert!(err.to_string().contains("static functions"));

        let duplicate: Item = syn::parse_quote! {
            #[ufunction(name = "Ping")]
            impl UFixture { fn one(&self) {} #[ufunction(name = "pIng")] fn two(&self) {} }
        };
        let err = inspect_signatures(&duplicate, attributes_of(&duplicate)[0]).unwrap_err();
        assert!(err.to_string().contains("duplicate reflected function"));
    }

    #[test]
    fn custom_replication_requires_the_actor_hook_and_a_bounded_replicated_subsequence() {
        for (options, fields, expected) in [
            ("", "#[uproperty(replicated, lifetime = \"Custom\")] v: i32", "requires #[uclass"),
            ("custom_replication, base = \"/Script/Engine.Actor\"", "", "requires base"),
            (
                "custom_replication, base = \"/Script/Rureal.RsReplicationActor\"",
                "",
                "at least one",
            ),
            (
                "custom_replication, base = \"/Script/Rureal.RsReplicationActor\"",
                "#[uproperty(lifetime_condition = \"COND_Custom\")] v: i32",
                "requires replicated",
            ),
        ] {
            let source =
                syn::parse_file(&format!("#[uclass({options})] struct AProbe {{ {fields} }}"))
                    .unwrap();
            let mut findings = Vec::new();
            inspect_items(
                Path::new("probe.rs"),
                &source.items,
                &mut ReflectionNames::default(),
                &mut findings,
            );
            assert_eq!(findings.len(), 1);
            assert!(findings[0].message.contains(expected), "{}", findings[0].message);
        }
        for count in [32, 33] {
            let fields = (0..count)
                .map(|i| format!("#[uproperty(replicated, lifetime = \"Custom\")] value_{i}: i32,"))
                .collect::<String>();
            let source = syn::parse_file(&format!(
                "#[uclass(custom_replication, base = \"/Script/Rureal.RsReplicationActor\")] struct AProbe {{ #[uproperty(replicated)] ordinary: i32, {fields} }}"
            )).unwrap();
            let mut findings = Vec::new();
            inspect_items(
                Path::new("probe.rs"),
                &source.items,
                &mut ReflectionNames::default(),
                &mut findings,
            );
            if count == 32 {
                assert!(findings.is_empty());
            } else {
                assert_eq!(findings.len(), 1);
                assert!(findings[0].message.contains("at most 32"));
            }
        }
    }

    #[test]
    fn declared_rpc_checks_merged_modes_and_input_only_slots() {
        for (options, method, expected) in [
            ("server", "fn send(&self) -> i32 { 1 }", "return values"),
            ("client", "fn send(&self, value: &mut i32) {}", "inputs only"),
            ("multicast", "fn send(&mut self, #[out] value: &mut String) {}", "inputs only"),
            ("server", "#[ufunction(client)] fn send(&self) {}", "at most one"),
            ("server", "#[ufunction(implementable)] fn send(&self) {}", "events or pure"),
            ("server", "fn send(&self, value: Option<i32>) {}", "unsupported network RPC input"),
            ("server", "fn send(&self, value: RsArray<UObj>) {}", "unsupported network RPC input"),
            ("server", "fn send(&self, value: &RsArray<&str>) {}", "unsupported network RPC input"),
            ("reliable", "fn send(&self) {}", "requires an RPC mode"),
        ] {
            let item: Item =
                syn::parse_str(&format!("#[ufunction({options})] impl AProbe {{ {method} }}"))
                    .unwrap();
            let error = inspect_signatures(&item, attributes_of(&item)[0]).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
        let item: Item = syn::parse_quote! {
            #[ufunction(reliable)]
            impl AProbe {
                #[ufunction(client)] fn send(&self, label: &str, flag: bool) {}
                #[ufunction(multicast)] fn signal(&self) -> () {}
                #[ufunction(server)] fn submit(&mut self, values: &RsArray<u64>) {}
            }
        };
        inspect_signatures(&item, attributes_of(&item)[0]).unwrap();
    }

    #[test]
    fn method_level_rpc_validation_excludes_only_the_paired_companion() {
        let source: syn::File = syn::parse_quote! {
            type Decision = bool;

            #[ufunction(server)]
            impl UFixture {
                #[ufunction(name = "ValidateOther")]
                fn validate_action(&self, _: i32) -> Decision { true }

                #[ufunction(with_validation)]
                fn action(&mut self, value: i32) {}

                fn validate_other(&self) {}
            }
        };
        let accepted = &source.items[1];
        inspect_signatures(accepted, attributes_of(accepted)[0]).unwrap();

        let unrelated: Item = syn::parse_quote! {
            #[ufunction(server)]
            impl UFixture {
                #[ufunction(with_validation)]
                fn action(&self) {}
                fn validate_action(&self) -> bool { true }
                fn validate_other(&self, _: i32) {}
            }
        };
        let error = inspect_signatures(&unrelated, attributes_of(&unrelated)[0]).unwrap_err();
        assert_eq!(error.to_string(), "script function parameters must use plain identifiers");
    }

    #[test]
    fn rpc_validation_reports_invalid_companion_shapes() {
        let cases: [(syn::ImplItemFn, &str); 5] = [
            (
                syn::parse_quote!(
                    fn validate_action(_: i32) -> bool {
                        true
                    }
                ),
                "must have a self receiver",
            ),
            (
                syn::parse_quote!(
                    fn validate_action(&self) -> bool {
                        true
                    }
                ),
                "declares 0 explicit parameters, but the RPC supplies 1 arguments",
            ),
            (
                syn::parse_quote!(
                    fn validate_action(&self, _: i32, _: i32) -> bool {
                        true
                    }
                ),
                "declares 2 explicit parameters, but the RPC supplies 1 arguments",
            ),
            (
                syn::parse_quote!(
                    fn validate_action(&self, _: i32) {}
                ),
                "must return bool, not unit",
            ),
            (
                syn::parse_quote!(
                    fn validate_action(&self, _: i32) -> (()) {}
                ),
                "must return bool, not unit",
            ),
        ];
        for (companion, expected) in cases {
            let item: Item = syn::parse_quote! {
                #[ufunction(server)]
                impl UFixture {
                    #[ufunction(with_validation)]
                    fn action(&mut self, value: i32) {}
                    #companion
                }
            };
            let error = inspect_signatures(&item, attributes_of(&item)[0]).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("validation companion 'validate_action' {expected}")
            );
        }
    }

    #[test]
    fn rpc_validation_allows_variadic_and_conditional_companion_inputs() {
        let cases: [syn::ImplItemFn; 2] = [
            syn::parse_quote!(
                unsafe extern "C" fn validate_action(self: &Self, _: i32, ...) -> Decision {
                    true
                }
            ),
            syn::parse_quote!(
                fn validate_action(&self, _: i32, _: i32, #[cfg(any())] _: i32) -> Decision {
                    true
                }
            ),
        ];
        for companion in cases {
            let item: Item = syn::parse_quote! {
                #[ufunction(server)]
                impl UFixture {
                    #[ufunction(with_validation)]
                    fn action(&mut self, first: i32, second: i32) {}
                    #companion
                }
            };
            inspect_signatures(&item, attributes_of(&item)[0]).unwrap();
        }
    }

    /// Checks that block and method flags use the same grammar and diagnostics as the macro.
    #[test]
    fn function_flags_follow_macro_syntax() {
        let accepted: Item = syn::parse_quote! {
            #[ufunction(pure blueprint_cosmetic,)]
            impl UFixture {
                #[ufunction(exec call_in_editor)]
                fn action(&self) {}
            }
        };
        inspect_signatures(&accepted, attributes_of(&accepted)[0]).unwrap();

        let unknown_block: Item = syn::parse_quote! {
            #[ufunction(reliabl)]
            impl UFixture { fn action(&self) {} }
        };
        let unknown_method: Item = syn::parse_quote! {
            #[ufunction]
            impl UFixture { #[ufunction(reliabl)] fn action(&self) {} }
        };
        for item in [unknown_block, unknown_method] {
            let error = inspect_signatures(&item, attributes_of(&item)[0]).unwrap_err();
            assert_eq!(error.to_string(), "unsupported #[ufunction] option 'reliabl'");
        }
    }

    #[test]
    fn function_value_and_list_options_follow_macro_syntax() {
        let accepted: Item = syn::parse_quote! {
            #[ufunction(
                name = "Run", return_class = "/Script/Engine.Actor",
                display_name = "Run", meta(ToolTip = "Block", Enabled = true),
                enums(Mode = "/Script/Fixture.EMode"), defaults(count = 2,),
            )]
            impl UFixture {
                fn one(&self) {}
                #[ufunction(
                    name = "RunAgain", returns = "/Script/Engine.Pawn",
                    category = "Fixture", metadata(ToolTip = "Method"),
                    enum_paths{Mode = "/Script/Fixture.EOtherMode"}, defaults(count = 3),
                )]
                fn two(&self) {}
            }
        };
        inspect_signatures(&accepted, attributes_of(&accepted)[0]).unwrap();

        let invalid: [(Meta, &str); 7] = [
            (syn::parse_quote!(returns = Actor), "return class override must be a string literal"),
            (syn::parse_quote!(unknown = "value"), "unsupported #[ufunction] option 'unknown'"),
            (syn::parse_quote!(unknown()), "nested #[ufunction] options are not supported"),
            (syn::parse_quote!(enum_paths(Mode = 3)), "string literal"),
            (
                syn::parse_quote!(category = Gameplay),
                "metadata values must be string, number or bool literals",
            ),
            (
                syn::parse_quote!(metadata(ToolTip = Description)),
                "metadata values must be string, number or bool literals",
            ),
            (
                syn::parse_quote!(defaults(count = START)),
                "metadata values must be string, number or bool literals",
            ),
        ];
        for (option, expected) in invalid {
            let block: Item = syn::parse_quote! {
                #[ufunction(#option)]
                impl UFixture { fn action(&self) {} }
            };
            let method: Item = syn::parse_quote! {
                #[ufunction]
                impl UFixture { #[ufunction(#option)] fn action(&self) {} }
            };
            for item in [block, method] {
                let error = inspect_signatures(&item, attributes_of(&item)[0]).unwrap_err();
                assert!(error.to_string().contains(expected), "{error}");
            }
        }
    }

    #[test]
    fn type_options_supply_reflection_names_for_all_four_macros() {
        let source: syn::File = syn::parse_quote! {
            #[rureal::ustruct(enums { Mode = "/Script/Fixture.EMode" } name = "FRecord",)]
            struct Record;

            #[uenum(metadata(DisplayName = "Mode") name = "EMode",)]
            #[meta(ToolTip = "Standalone metadata still works")]
            enum Mode { First }

            #[uinterface(cannot_implement_in_blueprint name = "IService")]
            trait Service { fn ping(); }

            #[udelegate(name = "FCallback" path = "/Script/Fixture.FCallback")]
            trait Callback { fn invoke(); }

            #[ustruct()]
            struct FFallback;
        };
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert!(findings.is_empty());
        assert_eq!(
            names.type_names().collect::<Vec<_>>(),
            ["EMode", "FCallback", "FFallback", "FRecord", "IService"],
        );
    }

    #[test]
    fn invalid_type_options_report_once_without_registering_fallback_names() {
        let source = syn::parse_file(
            r#"#[ustruct(unknown)]
struct Record;
#[uenum(meta(DisplayName = display_name()))]
enum Mode { First }
#[uinterface(cannot_implement_in_blueprint = true)]
trait Service {}
#[udelegate(enum_paths(Mode = "/Script/Fixture.EMode"))]
trait Callback {}
"#,
        )
        .expect("parses as Rust items");
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert!(names.is_empty());
        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, "unsupported type option 'unknown'"),
                (3, "metadata values must be string, number or bool literals"),
                (5, "unsupported type option 'cannot_implement_in_blueprint'"),
                (7, "expected curly braces"),
            ],
        );
    }

    #[test]
    fn wrong_type_item_kinds_report_once_before_parsing_options() {
        let source: syn::File = syn::parse_quote! {
            #[uclass(abstract)]
            struct UActor {}
            #[ufunction(pure)]
            impl UActor { fn sample(&self) {} }
            #[other::uclass(unknown)]
            impl UActor {}
            #[other::uinterface(unknown)]
            fn unrelated() {}
            #[rureal::uclass(unknown)]
            impl UActor {}
            #[ustruct(unknown)]
            enum EWrongKind { First }
            #[::rureal_macros::uenum(unknown)]
            type EWrongAlias = i32;
            #[rureal::uinterface(unknown)]
            fn wrong_trait() {}
            #[udelegate(unknown)]
            struct FWrongKind;
        };
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert_eq!(names.type_names().collect::<Vec<_>>(), ["UActor"]);
        assert_eq!(
            findings.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>(),
            [
                "expected a script struct",
                "expected a script struct",
                "expected a script enum",
                "expected a script trait",
                "expected a script trait"
            ],
        );
    }

    #[test]
    fn invalid_type_identity_stops_further_checks_and_registration() {
        let source = syn::parse_file(
            r#"#[rureal::ustruct(name = "FRecord", path = "/Script/Fixture.FOther")]
struct Record { #[uproperty(unknown)] field: i32 }
#[uenum(path = "EMode")]
enum EMode { First = calculate() }
#[uinterface(path = "/Script/Fixture.iservice")]
trait IService { fn bad(_: i32); }
#[udelegate(name = "Callback", path = "/Script/Fixture.FCallback")]
trait Callback {}
#[ustruct(path = "Unresolved.Package.FRecord")]
struct FRecord;
"#,
        )
        .expect("parses as Rust items");
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert_eq!(names.type_count(), 1);
        assert_eq!(names.registrations(&rules::ReflectionScope::Type, "frecord").len(), 1);
        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, "descriptor path '/Script/Fixture.FOther' must end with '.FRecord'"),
                (3, "descriptor path 'EMode' must use the /Script/<module>.<Name> form"),
                (5, "descriptor path '/Script/Fixture.iservice' must end with '.IService'"),
                (7, "script type name 'Callback' must start with 'F'"),
            ],
        );
    }

    #[test]
    fn class_struct_shape_is_checked_without_resolving_engine_options() {
        let source: syn::File = syn::parse_quote! {
            #[uclass]
            struct UUnit;
            #[rureal::uclass(name = "UExplicit")]
            struct Tuple(i32);
            #[uclass(name = "UExplicit", base = "/Script/Unresolved.Actor",
                     override_components = { mesh: "/Script/Unresolved.Mesh" })]
            struct Named {}
        };
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert_eq!(names.type_count(), 1);
        assert_eq!(names.registrations(&rules::ReflectionScope::Type, "uexplicit").len(), 1);
        assert_eq!(
            findings.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>(),
            ["#[uclass] requires a struct with named fields"; 2],
        );
    }

    #[test]
    fn duplicate_reflection_names_are_case_insensitive() {
        let root = std::env::temp_dir().join(format!(
            "rureal-check-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let scripts = root.join("Rust");
        std::fs::create_dir_all(&scripts).expect("create fixture");
        std::fs::write(scripts.join("first.rs"), "#[uclass(name = \"AFoo\")] struct AFoo {}\n")
            .expect("write first");
        std::fs::write(scripts.join("second.rs"), "#[uclass(name = \"AFOO\")] struct AFooTwo {}\n")
            .expect("write second");

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = std::fs::remove_dir_all(&root);
        assert!(result.is_err());
    }

    /// Covers both metadata aliases, both enum scopes, and the shared error messages.
    #[test]
    fn enum_metadata_is_checked_during_item_inspection() {
        let source: syn::File = syn::parse_quote! {
            #[uenum]
            #[meta(ToolTip = "valid enum")]
            enum EValid {
                #[metadata(DisplayName = "First", Hidden = false)]
                First,
            }

            #[uenum]
            #[metadata = "not a list"]
            enum EInvalid {
                #[meta(DisplayName = display_name())]
                First,
                #[metadata]
                Second,
            }

            #[meta(DisplayName = display_name())]
            enum NotReflected { First }
        };
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );
        let messages: Vec<_> = findings.iter().map(|finding| finding.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "expected a metadata key = value list",
                "metadata values must be string, number or bool literals",
                "expected a metadata key = value list",
            ],
        );
    }

    #[test]
    fn enum_discriminants_are_checked_through_the_script_scan() {
        let root = std::env::temp_dir().join(format!(
            "rureal-check-enum-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let scripts = root.join("Rust");
        std::fs::create_dir_all(&scripts).expect("create fixture");
        std::fs::write(
            scripts.join("enum.rs"),
            "#[uenum]\npub enum EBig {\n    A = 2147483648,\n}\n",
        )
        .expect("write fixture");

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = std::fs::remove_dir_all(&root);
        assert!(result.is_err());
    }

    #[test]
    fn option_map_keys_are_reported_only_in_reflected_types() {
        let source = syn::parse_file(
            r#"type PlainAlias = RsMap<Option<i32>, i32>;
struct Plain { value: RsMap<Option<i32>, i32> }
#[uclass]
struct UFixture {
    ordinary: RsMap<Option<i32>, i32>,
    #[uproperty(struct_path = "/Script/Test.Opaque")]
    opaque: Opaque<RsMap<Option<i32>, i32>>,
    #[uproperty]
    nested: RsArray<RsMap<Option<FText>, i32>>,
}
#[ustruct]
struct FFixture {
    #[rureal::uproperty(blueprint_read_only)]
    direct: RsMap<Option<i32>, i32>,
}
#[ufunction]
impl UFixture {
    fn reflected(&self, valid: RsMap<i32, Option<i32>>) {
        let _: RsMap<Option<i32>, i32>;
    }
    fn invalid(&self, value: RsMap<Option<i32>, i32>) {}
}
"#,
        )
        .expect("parses as Rust items");
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );

        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (9, "Option<T> map keys are not supported"),
                (14, "Option<T> map keys are not supported"),
                (21, "Option<T> map keys are not supported"),
            ],
        );
    }

    #[test]
    fn reverse_function_reference_containers_are_not_owned_forward_frames() {
        let source: syn::File = syn::parse_quote! {
            #[uclass]
            struct UFixture {}
            #[ufunction]
            impl UFixture {
                fn swap(&self, values: RsArray<UObj<UObject>>) -> RsMap<SubclassOf<UObject>, UObj<UObject>> {
                    RsMap::new()
                }
            }
        };
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn whole_property_checks_follow_generated_writes() {
        let source = syn::parse_file(
            r#"#[uclass]
struct UValid {
    #[uproperty]
    array: RsArray<FText>,
    #[uproperty]
    scalar: FFieldPath,
    #[uproperty(blueprint_read_only)]
    read_only: RsSet<FText>,
    #[uproperty(setter = "WriteNamed")]
    named: RsSet<FText>,
    #[uproperty(meta(blueprintsetter = "WriteMetadata"))]
    metadata: RsSet<FText>,
}
#[uclass]
struct UBad {
    #[uproperty(getter = "ReadValue")]
    value: RsArray<RsMap<FText, i32>>,
}
#[ustruct]
struct FValid {
    #[uproperty(blueprint_read_only)]
    read_only: FFieldPath,
    #[uproperty(meta(BlueprintSetter = "WriteValue"))]
    accessor: RsSet<FText>,
    #[uproperty]
    array: RsArray<FText>,
}
#[ustruct]
struct FBad {
    #[uproperty]
    value: FFieldPath,
}
#[ufunction]
impl UValid {
    fn accept(&self, value: RsSet<FText>) {}
}
"#,
        )
        .expect("parses as Rust items");
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );

        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (17, "`FText` does not support hashing for whole-property replacement"),
                (31, "`FFieldPath` does not support whole-property replacement"),
            ],
        );
    }

    #[test]
    fn accessor_signatures_are_preflighted_when_declared_in_source() {
        let source = syn::parse_file(
            r#"#[uclass]
struct UFixture {
    #[uproperty(getter = "ReadValue", setter = "WriteValue")]
    value: i32,
    #[uproperty(getter = "MissingValue")]
    missing: i32,
    #[uproperty(getter = "ReadBad")]
    bad: i32,
}
#[ufunction]
impl UFixture {
    fn read_value(&self) -> i32 { 0 }
    #[ufunction(name = "WriteValue")]
    fn store(&mut self, value: i32) {}
    fn read_bad(&self, value: i32) -> i32 { value }
}
"#,
        )
        .expect("parses as Rust items");
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );

        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("property 'Bad'"));
        assert!(findings[0].message.contains("getters must take no parameters"));
    }

    #[test]
    fn accessors_resolve_functions_scanned_in_other_files() {
        let root = script_project("accessor-cross-file");
        write_script(
            &root,
            "class.rs",
            r#"#[uclass]
struct UFixture {
    #[uproperty(getter = "ReadValue", setter = "WriteValue")]
    value: i32,
}
"#,
        );
        write_script(
            &root,
            "functions.rs",
            r#"#[ufunction]
impl UFixture {
    fn read_value(&self) -> i32 { 0 }
    #[ufunction(name = "WriteValue")]
    fn store(&mut self, value: i32) {}
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn cross_file_accessor_signatures_are_preflighted() {
        let root = script_project("accessor-cross-file-bad");
        write_script(
            &root,
            "class.rs",
            r#"#[uclass]
struct UFixture {
    #[uproperty(getter = "ReadValue")]
    value: i32,
}
"#,
        );
        write_script(
            &root,
            "functions.rs",
            r#"#[ufunction]
impl UFixture {
    fn read_value(&self, value: i32) -> i32 { value }
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_err());
    }

    #[test]
    fn cross_file_accessor_value_types_are_preflighted() {
        let root = script_project("accessor-cross-file-type");
        write_script(
            &root,
            "class.rs",
            r#"#[uclass]
struct UFixture {
    #[uproperty(getter = "ReadValue", setter = "WriteValue")]
    value: i32,
}
"#,
        );
        write_script(
            &root,
            "functions.rs",
            r#"#[ufunction]
impl UFixture {
    fn read_value(&self) -> String { String::new() }
    fn write_value(&mut self, value: f32) {}
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_err());
    }

    #[test]
    fn accessor_value_types_that_need_resolution_remain_host_checks() {
        let root = script_project("accessor-host-type");
        write_script(
            &root,
            "class.rs",
            r#"#[uclass]
struct UFixture {
    #[uproperty(getter = "ReadValue", struct_path = "/Script/Fixture.FNested")]
    value: FNested,
}
"#,
        );
        write_script(
            &root,
            "functions.rs",
            r#"#[ufunction]
impl UFixture {
    fn read_value(&self) -> FOther { FOther }
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn accessors_without_a_scanned_declaration_remain_host_checks() {
        let root = script_project("accessor-host-only");
        write_script(
            &root,
            "class.rs",
            r#"#[uclass]
struct UFixture {
    #[uproperty(getter = "InheritedGetter")]
    value: i32,
}
"#,
        );
        write_script(
            &root,
            "functions.rs",
            r#"#[ufunction]
impl UFixture {
    fn unrelated(&self) {}
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn duplicate_reflected_function_names_span_files_and_modules() {
        let root = script_project("function-duplicate");
        write_script(
            &root,
            "first.rs",
            r#"#[uclass]
struct UFixture {}
#[ufunction]
impl UFixture {
    #[ufunction(name = "Run")]
    fn first(&self) {}
}
"#,
        );
        write_script(
            &root,
            "second.rs",
            r#"mod second {
    use super::UFixture;

    #[ufunction]
    impl UFixture {
        #[ufunction(name = "rUN")]
        fn second(&self) {}
    }
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_err());
    }

    #[test]
    fn same_named_rust_classes_keep_member_duplicates_as_host_checks() {
        let root = script_project("function-ambiguous-class");
        write_script(
            &root,
            "first.rs",
            r#"mod first {
    #[uclass(name = "UOne")]
    pub struct UFixture {}

    #[ufunction]
    impl UFixture {
        #[ufunction(name = "Run")]
        fn first(&self) {}
    }
}
"#,
        );
        write_script(
            &root,
            "second.rs",
            r#"mod second {
    #[uclass(name = "UTwo")]
    pub struct UFixture {}

    #[ufunction]
    impl UFixture {
        #[ufunction(name = "Run")]
        fn second(&self) {}
    }
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn distinct_reflected_function_names_across_files_are_accepted() {
        let root = script_project("function-distinct");
        write_script(
            &root,
            "first.rs",
            r#"#[uclass]
struct UFixture {}
#[ufunction]
impl UFixture {
    #[ufunction(name = "Run")]
    fn first(&self) {}
}
"#,
        );
        write_script(
            &root,
            "second.rs",
            r#"#[ufunction]
impl UFixture {
    #[ufunction(name = "RunAgain")]
    fn second(&self) {}
}
"#,
        );

        let result = check(vec!["--project".to_string(), root.display().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn uapi_and_ufunction_names_share_the_class_function_scope() {
        let source = syn::parse_file(
            r#"
#[uclass]
struct UFixture {}

#[ufunction]
impl UFixture {
    #[ufunction(name = "ReceiveBeginPlay")]
    fn first(&self) {}
}

#[uapi]
impl IActor for UFixture {
    fn begin_play(&mut self) {}
}
"#,
        )
        .expect("parses as a file");
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );

        assert_eq!(findings.len(), 1);
        assert!(
            findings[0].message.contains("duplicate reflected function name 'ReceiveBeginPlay'")
        );
        assert!(findings[0].message.contains("in 'UFixture'"));
    }

    #[test]
    fn class_delegate_names_collide_with_reflected_fields() {
        let source: syn::File = syn::parse_quote! {
            #[uclass(delegates = { value: "FSignal" })]
            struct UFixture {
                #[uproperty]
                value: i32,
            }
        };
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("duplicate reflected delegate name 'Value'"));
    }

    #[test]
    fn duplicate_class_registry_entries_report_the_entry_and_skip_registration() {
        let source = syn::parse_file(
            r#"#[uclass(components = { mesh: "Root" Mesh: "Other" })]
struct UBad {}
#[uclass(name = "UGood")]
struct UGood {}
"#,
        )
        .expect("parses as Rust items");
        let mut names = ReflectionNames::new();
        let mut findings = Vec::new();
        inspect_items(Path::new("fixture.rs"), &source.items, &mut names, &mut findings);

        assert_eq!(names.type_names().collect::<Vec<_>>(), ["UGood"]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].line, 1);
        assert!(findings[0].message.contains("duplicate reflected component name 'Mesh'"));
        assert!(findings[0].message.contains("case-insensitive"));
    }

    #[test]
    fn rejected_function_declarations_do_not_claim_reflected_names() {
        let methods: [Item; 2] = [
            syn::parse_quote!(
                #[ufunction(name = "Run")]
                fn broken(&self, 0: i32) {}
            ),
            syn::parse_quote!(
                #[ufunction(event, name = "Run")]
                fn broken() {}
            ),
        ];
        for method in methods {
            let item: Item = syn::parse_quote! {
                #[ufunction]
                impl UFixture {
                    #method
                    #[ufunction(name = "rUN")]
                    fn valid(&self) {}
                }
            };
            let mut findings = Vec::new();
            inspect_items(
                Path::new("fixture.rs"),
                std::slice::from_ref(&item),
                &mut ReflectionNames::new(),
                &mut findings,
            );

            assert_eq!(
                findings.len(),
                1,
                "{:?}",
                findings.iter().map(|f| &f.message).collect::<Vec<_>>()
            );
            assert!(
                findings[0].message.contains("plain identifiers")
                    || findings[0].message.contains("static functions")
            );
        }
    }

    #[test]
    fn enum_discriminants_outside_i32_are_reported() {
        let item: syn::ItemEnum =
            syn::parse_str("pub enum EBig { A = 2147483648 }").expect("parses");
        let mut findings = Vec::new();
        validate_enum_discriminants(Path::new("fixture.rs"), &item, &mut findings);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("signed 32-bit"));
    }

    #[test]
    fn implicit_enum_discriminants_that_overflow_i32_are_reported() {
        let item: syn::ItemEnum =
            syn::parse_str("pub enum EEdge { A = 2147483647, B }").expect("parses");
        let mut findings = Vec::new();
        validate_enum_discriminants(Path::new("fixture.rs"), &item, &mut findings);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("2147483648"));
    }

    #[test]
    fn duplicate_enum_discriminants_are_reported() {
        let item: syn::ItemEnum = syn::parse_str("pub enum EDup { A = 1, B = 1 }").expect("parses");
        let mut findings = Vec::new();
        validate_enum_discriminants(Path::new("fixture.rs"), &item, &mut findings);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("duplicate"));
    }

    #[test]
    fn duplicate_enum_names_are_case_insensitive() {
        let item: syn::ItemEnum =
            syn::parse_str("pub enum ENames { Value, VALUE }").expect("parses");
        let mut findings = Vec::new();
        validate_enum_discriminants(Path::new("fixture.rs"), &item, &mut findings);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("duplicate"));
        assert!(findings[0].message.contains("case-insensitive"));
    }

    #[test]
    fn property_options_are_checked_only_in_reflected_structs() {
        let source = syn::parse_file(
            r#"#[uclass]
struct UValid {
    #[rureal::uproperty(ue::edit, rep_notify = "OnRep", default = -2,
        getter = "UnresolvedGetter", setter = "UnresolvedSetter",
        struct_path = "Unknown.Path", metadata { Category = "Valid" })]
    value: UnresolvedType,
}
#[ustruct]
struct FBadDefault { #[uproperty(default = calculate())] value: i32 }
#[uclass]
struct UBadOption { #[uproperty(name = "Value", unknown)] value: i32, #[uproperty] Value: i32 }
#[ustruct]
struct FBadMetadata { #[uproperty(meta(Category = calculate()))] value: i32 }
struct Ignored { #[uproperty(unknown)] value: i32 }
"#,
        )
        .expect("parses as Rust items");
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );

        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (9, "default value must be a number, bool or string literal"),
                (11, "unsupported #[uproperty] option 'unknown'"),
                (13, "metadata values must be string, number or bool literals"),
            ],
        );
    }

    #[test]
    fn explicit_wide_defaults_are_reported_at_the_value() {
        let source = syn::parse_file(
            r#"#[uclass]
struct UBad {
    #[uproperty(default =
        9_007_199_254_740_993u64)]
    value: ::core::primitive::u64,
}
#[ustruct]
struct FBad { #[uproperty(default = 0)] value: i64 }
#[uclass]
struct UValid { #[uproperty] wide: i64, #[uproperty(default = 0)] narrow: i32 }
#[ustruct]
struct FValid { #[uproperty] wide: u64 }
"#,
        )
        .expect("parses as Rust items");
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );

        let expected = "explicit defaults for i64/u64 properties are not supported; omit `default` for implicit zero";
        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.line, finding.message.as_str()))
                .collect::<Vec<_>>(),
            [(4, expected), (8, expected)],
        );
    }

    #[test]
    fn duplicate_reflected_field_names_are_case_insensitive() {
        let source: syn::File = syn::parse_quote! {
            #[uclass]
            pub struct UFixture {
                #[uproperty(name = "Value")]
                a: i32,
                #[uproperty(name = "value")]
                b: i32,
            }
        };
        let mut findings = Vec::new();
        inspect_items(
            Path::new("fixture.rs"),
            &source.items,
            &mut ReflectionNames::new(),
            &mut findings,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("duplicate reflected field name"));
    }

    #[test]
    fn non_literal_enum_discriminants_are_reported() {
        let item: syn::ItemEnum =
            syn::parse_str("pub enum EShift { A = 1 << 31 }").expect("parses");
        let mut findings = Vec::new();
        validate_enum_discriminants(Path::new("fixture.rs"), &item, &mut findings);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("integer literals"));
    }
}
