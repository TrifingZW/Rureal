//! 隔离的按类型文件布局输出（仅测试/验证入口调用）。
//!
//! 输出遵循 Rust 2024 `foo.rs + foo/` 布局：每个 UE 模块一个入口文件
//! `<module>.rs`，每个生成类型一个独立叶子文件 `<module>/<type>.rs`。
//! 模块入口只负责组织模块、必要重导出与汇总函数；不生成 `mod.rs`，也不把
//! 全部类型聚合到单个源文件。该模块不接入生产默认链、xtask 工作区生成、UBT
//! 或 PostBuild；生产默认链只使用 `generate_workspace`。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use crate::analysis::log_unsupported;
use crate::model::{ClassDef, EnumDef, StructDef, TypedThunkAdapter};
use crate::names::{snake_case, strip_type_prefix};
use crate::split::HandwrittenExtension;

use super::stats::{RenderStats, render_abi_constants};
use super::types::*;

/// 单个待写入文件（相对输出目录）。
#[derive(Clone, Debug)]
pub(crate) struct LayoutFile {
    pub(crate) path: PathBuf,
    pub(crate) content: String,
}

/// 生成类型到独立文件的映射，用于布局校验与报告。
#[derive(Clone, Debug)]
pub(crate) struct TypeFileEntry {
    pub(crate) type_path: String,
    pub(crate) rust_name: String,
    pub(crate) kind: &'static str,
    pub(crate) module: String,
    pub(crate) relative_path: String,
}

/// 新布局渲染的完整结果。
pub(crate) struct SplitRender {
    pub(crate) files: Vec<LayoutFile>,
    pub(crate) stats: RenderStats,
    pub(crate) modules: Vec<String>,
    pub(crate) type_files: Vec<TypeFileEntry>,
}

struct ModulePlan {
    module: String,
    ident: String,
    stem: String,
}

struct TypePlan<'a> {
    path: &'a str,
    rust_name: String,
    module: String,
    type_stem: String,
    relative_path: String,
}

/// 将已分析类型渲染为按模块/类型拆分的文件集合。
pub(crate) fn render_split_with_stats(
    classes: &[ClassDef],
    structs: &[StructDef],
    enums: &[EnumDef],
    abi_fingerprint: &str,
    target_type: &str,
    extensions: &[HandwrittenExtension],
) -> Result<SplitRender, String> {
    let enum_index = EnumIndex::new(enums);
    let all_structs = StructIndex::new(structs);

    let mut supported_structs = Vec::new();
    for structure in structs {
        if !structure.mirrorable {
            log_unsupported(&format!(
                "{}: struct '{}' is metadata-only ({})",
                structure.path,
                structure.name,
                structure.binding_reason.as_deref().unwrap_or("no layout proof")
            ));
            continue;
        }
        let mut visiting = BTreeSet::new();
        visiting.insert(structure.path.to_ascii_lowercase());
        match validate_struct_def(structure, &all_structs, &enum_index, &mut visiting) {
            Ok(()) => supported_structs.push(structure.clone()),
            Err(error) => log_unsupported(&format!(
                "{}: struct '{}': {error}",
                structure.path, structure.name
            )),
        }
    }
    supported_structs.sort_by(|left, right| left.name.cmp(&right.name));

    let struct_index = StructIndex::new(&supported_structs);
    let names = crate::names::TypeNames::build(classes, &supported_structs, enums);
    let ctx = TypeContext {
        names,
        enums: enum_index,
        structs: struct_index,
        classes: ClassIndex::new(classes),
        scope: None,
    };

    validate_hierarchy(classes, &ctx)?;
    let mut rpc_exclusions = Vec::new();
    let classes = retain_supported_functions(classes, &ctx, &mut rpc_exclusions);
    let ordered = order_classes(&classes, &ctx)?;

    let mut plan_names = BTreeMap::new();
    let mut used_plan_names = BTreeSet::new();
    for class in &ordered {
        let class_rust = ctx.names.class(class);
        let stem = snake_case(strip_type_prefix(class_rust)).to_uppercase();
        for function in &class.functions {
            let function_stem =
                snake_case(function.metadata_name().unwrap_or(&function.name)).to_uppercase();
            let plan_name = crate::names::unique_ident(
                &format!("__RUREAL_CALL_PLAN_{stem}_{function_stem}"),
                &mut used_plan_names,
            );
            plan_names.insert((class.path.clone(), function.name.clone()), plan_name);
        }
    }

    let emitted_paths: Vec<(&str, String)> =
        ordered
            .iter()
            .map(|class| (class.path.as_str(), ctx.names.class(class).to_owned()))
            .chain(supported_structs.iter().map(|structure| {
                (structure.path.as_str(), ctx.names.structure(structure).to_owned())
            }))
            .chain(enums.iter().map(|enumeration| {
                (enumeration.path.as_str(), ctx.names.enumeration(enumeration).to_owned())
            }))
            .collect();

    let module_plans = plan_modules(&emitted_paths)?;
    let type_plans = plan_type_files(&emitted_paths, &module_plans)?;

    let import_map: BTreeMap<String, (String, String)> = type_plans
        .iter()
        .map(|plan| {
            let ident = module_ident_for_path(&module_plans, &plan.module);
            (plan.rust_name.clone(), (ident, plan.rust_name.clone()))
        })
        .collect();

    let mut files = Vec::new();
    let mut type_entries = Vec::new();
    let mut module_children: BTreeMap<String, Vec<ModuleChild>> = BTreeMap::new();
    let mut layout_names = BTreeSet::new();
    let mut property_handle_names = BTreeSet::new();
    let mut typed_thunk_adapters: Vec<TypedThunkAdapter> = Vec::new();
    let mut any_plans = false;

    // Enums
    for enumeration in enums {
        let plan = type_plan(&type_plans, &enumeration.path)?;
        let mut body = String::new();
        render_enum(&mut body, enumeration, &ctx)?;
        let file = type_file(&body, &plan.rust_name, &import_map);
        files.push(LayoutFile {
            path: PathBuf::from(&plan.relative_path),
            content: file,
        });
        type_entries.push(TypeFileEntry {
            type_path: enumeration.path.clone(),
            rust_name: plan.rust_name.clone(),
            kind: "enum",
            module: plan.module.clone(),
            relative_path: plan.relative_path.clone(),
        });
        module_children.entry(plan.module.clone()).or_default().push(ModuleChild {
            ident: crate::names::rust_ident(&plan.type_stem),
            rust_name: plan.rust_name.clone(),
            layout_fn: None,
            warm_up: false,
            has_plans: false,
        });
    }

    // Structs
    for structure in &supported_structs {
        let plan = type_plan(&type_plans, &structure.path)?;
        let mut body = String::new();
        render_struct(&mut body, structure, &ctx)?;
        render_struct_layout(&mut body, structure, &ctx);
        let file = type_file(&body, &plan.rust_name, &import_map);
        files.push(LayoutFile {
            path: PathBuf::from(&plan.relative_path),
            content: file,
        });
        type_entries.push(TypeFileEntry {
            type_path: structure.path.clone(),
            rust_name: plan.rust_name.clone(),
            kind: "struct",
            module: plan.module.clone(),
            relative_path: plan.relative_path.clone(),
        });
        module_children.entry(plan.module.clone()).or_default().push(ModuleChild {
            ident: crate::names::rust_ident(&plan.type_stem),
            rust_name: plan.rust_name.clone(),
            layout_fn: Some("__rureal_assert_layout".to_string()),
            warm_up: false,
            has_plans: false,
        });
    }

    // Classes (including interfaces)
    for class in &ordered {
        let plan = type_plan(&type_plans, &class.path)?;
        let mut body = String::new();
        let mut class_layout_functions = Vec::new();
        render_class(
            &mut body,
            class,
            &ctx,
            &plan_names,
            &mut class_layout_functions,
            &mut layout_names,
            &mut property_handle_names,
            &mut typed_thunk_adapters,
        )?;
        let has_plans = !class.functions.is_empty();
        if has_plans {
            render_typed_call_plans(&mut body, &[class], &ctx, &plan_names)?;
            any_plans = true;
        }
        render_class_warm_up(&mut body, &class_layout_functions);
        let file = type_file(&body, &plan.rust_name, &import_map);
        files.push(LayoutFile {
            path: PathBuf::from(&plan.relative_path),
            content: file,
        });
        type_entries.push(TypeFileEntry {
            type_path: class.path.clone(),
            rust_name: plan.rust_name.clone(),
            kind: if class.is_interface {
                "interface"
            } else {
                "class"
            },
            module: plan.module.clone(),
            relative_path: plan.relative_path.clone(),
        });
        module_children.entry(plan.module.clone()).or_default().push(ModuleChild {
            ident: crate::names::rust_ident(&plan.type_stem),
            rust_name: plan.rust_name.clone(),
            layout_fn: None,
            warm_up: true,
            has_plans,
        });
    }

    let mut module_names = Vec::new();
    let mut module_sources: Vec<(String, String)> = Vec::new();
    for module in &module_plans {
        let children = module_children.get(&module.module).cloned().unwrap_or_default();
        let source = render_module_file(module, &children, extensions, any_plans);
        module_names.push(module.ident.clone());
        module_sources.push((module.stem.clone(), source));
    }
    for (stem, source) in module_sources {
        files.push(LayoutFile {
            path: PathBuf::from(format!("{stem}.rs")),
            content: source,
        });
    }

    let rust_name_counts = rust_name_counts(&type_plans);
    files.push(LayoutFile {
        path: PathBuf::from("lib.rs"),
        content: render_lib_file(
            &module_plans,
            &type_plans,
            &rust_name_counts,
            abi_fingerprint,
            target_type,
            any_plans,
        ),
    });

    files.sort_by(|left, right| left.path.cmp(&right.path));
    type_entries.sort_by(|left, right| left.type_path.cmp(&right.type_path));

    let functions = classes.iter().map(|class| class.functions.len()).sum();
    Ok(SplitRender {
        files,
        stats: RenderStats {
            structs: supported_structs.len(),
            enums: enums.len(),
            functions,
            typed_thunk_adapters,
            rpc_exclusions,
        },
        modules: module_names,
        type_files: type_entries,
    })
}

#[derive(Clone)]
struct ModuleChild {
    ident: String,
    rust_name: String,
    layout_fn: Option<String>,
    warm_up: bool,
    has_plans: bool,
}

fn plan_modules(paths: &[(&str, String)]) -> Result<Vec<ModulePlan>, String> {
    let mut modules: BTreeMap<String, String> = BTreeMap::new();
    for (path, _) in paths {
        let module = module_name_from_path(path)?;
        modules.entry(module.clone()).or_insert(module);
    }
    let mut entries: Vec<(String, String, String)> = modules
        .into_values()
        .map(|module| {
            let base = file_stem(&snake_case(&module));
            (module.clone(), base, module)
        })
        .collect();
    entries.sort_by(|left, right| left.0.to_ascii_lowercase().cmp(&right.0.to_ascii_lowercase()));
    let stems = assign_stems(entries);
    let mut plans = Vec::new();
    for (stem, module) in stems {
        let ident = module_ident(&stem);
        plans.push(ModulePlan {
            module,
            ident,
            stem,
        });
    }
    plans.sort_by(|left, right| left.module.cmp(&right.module));
    Ok(plans)
}

fn plan_type_files<'a>(
    paths: &[(&'a str, String)],
    modules: &[ModulePlan],
) -> Result<Vec<TypePlan<'a>>, String> {
    let module_stems: BTreeMap<&str, &str> =
        modules.iter().map(|module| (module.module.as_str(), module.stem.as_str())).collect();
    let mut per_module: BTreeMap<String, Vec<(&'a str, String)>> = BTreeMap::new();
    for (path, rust_name) in paths {
        let module = module_name_from_path(path)?;
        per_module.entry(module).or_default().push((*path, rust_name.clone()));
    }
    let mut plans = Vec::new();
    for (module, entries) in per_module {
        let module_stem = *module_stems
            .get(module.as_str())
            .ok_or_else(|| format!("module '{module}' was not planned"))?;
        let mut named: Vec<(String, String, (&'a str, String))> = entries
            .into_iter()
            .map(|entry| {
                let base = type_file_base(entry.0);
                (format!("{}::{}", entry.0, entry.1), base, entry)
            })
            .collect();
        named.sort_by(|left, right| {
            left.1
                .to_ascii_lowercase()
                .cmp(&right.1.to_ascii_lowercase())
                .then_with(|| left.2.0.cmp(right.2.0))
        });
        let stems = assign_stems(named);
        for (stem, (path, rust_name)) in stems {
            plans.push(TypePlan {
                path,
                rust_name,
                module: module.clone(),
                type_stem: stem.clone(),
                relative_path: format!("{module_stem}/{stem}.rs"),
            });
        }
    }
    plans.sort_by(|left, right| left.path.cmp(right.path));
    Ok(plans)
}

fn assign_stems<T>(entries: Vec<(String, String, T)>) -> Vec<(String, T)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, base, _) in &entries {
        *counts.entry(base.to_ascii_lowercase()).or_default() += 1;
    }
    let mut used = BTreeSet::new();
    let mut result = Vec::with_capacity(entries.len());
    for (key, base, value) in entries {
        let mut candidate = base.clone();
        if counts.get(&base.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
            candidate = format!("{base}_{}", stable_suffix(&key));
        }
        if !used.insert(candidate.to_ascii_lowercase()) {
            let mut index = 2usize;
            loop {
                let next = format!("{base}_{index}");
                if used.insert(next.to_ascii_lowercase()) {
                    candidate = next;
                    break;
                }
                index += 1;
            }
        }
        result.push((candidate, value));
    }
    result
}

fn stable_suffix(text: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (hash & 0xffff_ffff) as u32)
}

fn module_name_from_path(path: &str) -> Result<String, String> {
    let rest = path
        .strip_prefix("/Script/")
        .ok_or_else(|| format!("type path '{path}' must start with '/Script/'"))?;
    let (module, short) = rest
        .split_once('.')
        .ok_or_else(|| format!("type path '{path}' must be '/Script/Module.Type'"))?;
    if module.is_empty() || short.is_empty() || short.contains('.') {
        return Err(format!("type path '{path}' is not '/Script/Module.Type'"));
    }
    Ok(module.to_owned())
}

fn type_file_base(path: &str) -> String {
    let short = path.rsplit('.').next().unwrap_or(path);
    file_stem(&snake_case(strip_type_prefix(short)))
}

fn file_stem(name: &str) -> String {
    const WINDOWS_RESERVED: &[&str] = &[
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let mut stem = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || character == '_' {
            stem.push(character);
        } else {
            stem.push('_');
        }
    }
    if stem.is_empty() {
        stem.push('_');
    }
    if stem.starts_with(|character: char| character.is_ascii_digit()) {
        stem.insert(0, '_');
    }
    if WINDOWS_RESERVED.contains(&stem.to_ascii_lowercase().as_str()) {
        stem.push('_');
    }
    stem
}

fn module_ident(stem: &str) -> String {
    crate::names::rust_ident(stem)
}

fn module_ident_for_path(modules: &[ModulePlan], module: &str) -> String {
    modules
        .iter()
        .find(|plan| plan.module == module)
        .map(|plan| plan.ident.clone())
        .unwrap_or_else(|| module_ident(&snake_case(module)))
}

fn type_plan<'a>(plans: &'a [TypePlan<'a>], path: &str) -> Result<&'a TypePlan<'a>, String> {
    plans
        .iter()
        .find(|plan| plan.path == path)
        .ok_or_else(|| format!("type '{path}' was not assigned a file"))
}

fn rust_name_counts(plans: &[TypePlan<'_>]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for plan in plans {
        *counts.entry(plan.rust_name.clone()).or_default() += 1;
    }
    counts
}

fn render_struct_layout(output: &mut String, structure: &StructDef, ctx: &TypeContext<'_>) {
    let rust_name = ctx.names.structure(structure);
    output.push_str("/// 校验该结构体镜像的大小、对齐与导出字段偏移。\n");
    output.push_str(
        "/// This does not establish field representations, byte validity, or ownership.\n",
    );
    output.push_str("pub(crate) fn __rureal_assert_layout() -> bool {\n");
    output.push_str("    let mut ok = true;\n");
    let _ = writeln!(
        output,
        "    ok &= assert_struct_size({:?}, core::mem::size_of::<{}>());",
        structure.path, rust_name
    );
    let _ = writeln!(
        output,
        "    ok &= assert_struct_alignment({:?}, core::mem::align_of::<{}>());",
        structure.path, rust_name
    );
    for (field, ident) in structure.fields.iter().zip(struct_field_idents(structure)) {
        let _ = writeln!(
            output,
            "    ok &= assert_struct_field_offset({:?}, {:?}, core::mem::offset_of!({}, {}));",
            structure.path, field.name, rust_name, ident
        );
    }
    output.push_str("    ok\n}\n");
}

fn render_class_warm_up(output: &mut String, layout_functions: &[String]) {
    output.push_str("/// 预解析该类型生成的引擎函数布局。\n");
    output.push_str("pub(crate) fn __rureal_warm_up() -> usize {\n");
    output.push_str(if layout_functions.is_empty() {
        "    let resolved = 0usize;\n"
    } else {
        "    let mut resolved = 0usize;\n"
    });
    for layout in layout_functions {
        let _ = writeln!(output, "    if {layout}().is_ok() {{ resolved += 1; }}");
    }
    output.push_str("    resolved\n}\n");
}

fn type_file(
    body: &str,
    own_rust_name: &str,
    import_map: &BTreeMap<String, (String, String)>,
) -> String {
    let tokens: BTreeSet<String> = body
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect();

    let mut imports = BTreeSet::new();
    if tokens.contains("ObjectPtr") {
        imports.insert("use rureal_core::engine::ObjectPtr;".to_string());
    }
    if tokens.iter().any(|token| token.starts_with("assert_struct_")) {
        imports.insert(
            "use rureal_core::engine::{assert_struct_alignment, assert_struct_field_offset, assert_struct_size};"
                .to_string(),
        );
    }
    for (rust_name, (module_ident, _)) in import_map {
        let token = rust_name.strip_prefix("r#").unwrap_or(rust_name);
        if token == own_rust_name
            || token == own_rust_name.strip_prefix("r#").unwrap_or(own_rust_name)
        {
            continue;
        }
        if tokens.contains(token) {
            imports.insert(format!("use crate::{module_ident}::{rust_name};"));
        }
    }

    let mut output = String::new();
    output.push_str("// @generated by rureal-codegen. 请勿手工编辑。\n\n");
    for import in imports {
        output.push_str(&import);
        output.push('\n');
    }
    if !output.ends_with("\n\n") {
        output.push('\n');
    }
    output.push_str(body.trim_start_matches('\n'));
    if !output.ends_with('\n') {
        output.push('\n');
    }
    output
}

fn render_module_file(
    module: &ModulePlan,
    children: &[ModuleChild],
    extensions: &[HandwrittenExtension],
    any_plans: bool,
) -> String {
    let mut children = children.to_vec();
    children.sort_by(|left, right| left.ident.cmp(&right.ident));

    let mut output = String::new();
    output.push_str("// @generated by rureal-codegen. 请勿手工编辑。\n\n");
    for child in &children {
        let _ = writeln!(output, "mod {};", child.ident);
    }
    let matching_extensions: Vec<&HandwrittenExtension> = extensions
        .iter()
        .filter(|extension| extension.module.eq_ignore_ascii_case(&module.module))
        .collect();
    for extension in &matching_extensions {
        let _ = writeln!(output, "#[path = {:?}]", extension.path);
        let _ = writeln!(output, "mod {};", extension.name);
    }
    if !children.is_empty() || !matching_extensions.is_empty() {
        output.push('\n');
    }
    for child in &children {
        let _ = writeln!(output, "pub use {}::{};", child.ident, child.rust_name);
    }
    if !children.is_empty() {
        output.push('\n');
    }

    if any_plans {
        output.push_str("/// 该模块生成函数的静态类型调用计划。\n");
        output.push_str("pub mod __rureal_typed_call_plans {\n");
        for child in children.iter().filter(|child| child.has_plans) {
            let _ = writeln!(
                output,
                "    pub use super::{}::__rureal_typed_call_plans::*;",
                child.ident
            );
        }
        output.push_str("}\n\n");
    }

    output.push_str("/// 汇总该模块所有结构体镜像的布局检查。\n");
    output.push_str("pub fn assert_layouts() -> bool {\n");
    let has_layout = children.iter().any(|child| child.layout_fn.is_some());
    output.push_str(if has_layout {
        "    let mut ok = true;\n"
    } else {
        "    let ok = true;\n"
    });
    for child in children.iter().filter(|child| child.layout_fn.is_some()) {
        if let Some(layout) = &child.layout_fn {
            let _ = writeln!(output, "    ok &= {}::{layout}();", child.ident);
        }
    }
    output.push_str("    ok\n}\n\n");

    output.push_str("/// 汇总该模块所有类型的布局预热。\n");
    output.push_str("pub fn warm_up() -> usize {\n");
    let has_warm_up = children.iter().any(|child| child.warm_up);
    output.push_str(if has_warm_up {
        "    let mut resolved = 0usize;\n"
    } else {
        "    let resolved = 0usize;\n"
    });
    for child in children.iter().filter(|child| child.warm_up) {
        let _ = writeln!(output, "    resolved += {}::__rureal_warm_up();", child.ident);
    }
    output.push_str("    resolved\n}\n");

    if any_plans {
        output.push_str("\n/// 校验该模块所有静态类型调用计划。\n");
        output.push_str("pub fn validate_call_plans() -> rureal_core::ScriptResult<()> {\n");
        for child in children.iter().filter(|child| child.has_plans) {
            let _ = writeln!(output, "    {}::validate_call_plans()?;", child.ident);
        }
        output.push_str("    Ok(())\n}\n");
    }
    output
}

fn render_lib_file(
    modules: &[ModulePlan],
    type_plans: &[TypePlan<'_>],
    rust_name_counts: &BTreeMap<String, usize>,
    abi_fingerprint: &str,
    target_type: &str,
    any_plans: bool,
) -> String {
    let mut output = String::new();
    output.push_str("// @generated by rureal-codegen. 请勿手工编辑。\n\n");
    output.push_str("#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_variables, clippy::all)]\n\n");
    for module in modules {
        let _ = writeln!(output, "pub mod {};", module.ident);
    }
    output.push('\n');
    render_abi_constants(&mut output, abi_fingerprint, target_type);

    let mut reserved = BTreeSet::from([
        "assert_layouts".to_string(),
        "warm_up".to_string(),
        "validate_call_plans".to_string(),
        "rureal_generated_abi_fingerprint".to_string(),
        "RUREAL_ABI_FINGERPRINT".to_string(),
        "RUREAL_TARGET_TYPE".to_string(),
        "RUREAL_CODEGEN_VERSION".to_string(),
        "RUREAL_SCHEMA_VERSION".to_string(),
        "RUREAL_IR_VERSION".to_string(),
        "RUREAL_HOST_ABI_VERSION".to_string(),
        "RUREAL_DESCRIPTOR_ABI_VERSION".to_string(),
    ]);
    for module in modules {
        reserved.insert(module.ident.trim_start_matches("r#").to_string());
    }
    let mut root_exports = Vec::new();
    for plan in type_plans {
        if rust_name_counts.get(&plan.rust_name).copied().unwrap_or(0) == 1
            && !reserved.contains(plan.rust_name.trim_start_matches("r#"))
        {
            let module_ident = module_ident_for_path(modules, &plan.module);
            root_exports.push(format!("pub use {module_ident}::{};", plan.rust_name));
        }
    }
    root_exports.sort();
    root_exports.dedup();
    for export in root_exports {
        output.push_str(&export);
        output.push('\n');
    }
    if !output.ends_with("\n\n") {
        output.push('\n');
    }

    output.push_str("/// 校验所有生成结构体镜像的布局；逐个执行，避免短路遗漏。\n");
    output.push_str("pub fn assert_layouts() -> bool {\n");
    output.push_str(if modules.is_empty() {
        "    let ok = true;\n"
    } else {
        "    let mut ok = true;\n"
    });
    for module in modules {
        let _ = writeln!(output, "    ok &= {}::assert_layouts();", module.ident);
    }
    output.push_str("    ok\n}\n\n");

    output.push_str("/// 预解析所有生成的引擎函数布局。\n");
    output.push_str("pub fn warm_up() -> usize {\n");
    output.push_str(if modules.is_empty() {
        "    let resolved = 0usize;\n"
    } else {
        "    let mut resolved = 0usize;\n"
    });
    for module in modules {
        let _ = writeln!(output, "    resolved += {}::warm_up();", module.ident);
    }
    output.push_str("    resolved\n}\n");

    if any_plans {
        output.push_str("\n/// 校验所有生成的静态类型调用计划。\n");
        output.push_str("pub fn validate_call_plans() -> rureal_core::ScriptResult<()> {\n");
        for module in modules {
            let _ = writeln!(output, "    {}::validate_call_plans()?;", module.ident);
        }
        output.push_str("    Ok(())\n}\n");
        output.push_str("\n/// 聚合各模块的静态类型调用计划，保持既有根级计划路径。\n");
        output.push_str("pub mod __rureal_typed_call_plans {\n");
        for module in modules {
            let _ = writeln!(
                output,
                "    pub use crate::{}::__rureal_typed_call_plans::*;",
                module.ident
            );
        }
        output.push_str("}\n");
    }
    output
}
