//! 工作区布局：按 UE 模块作用域命名、渲染类型体并组织包源文件。
//!
//! 该模块通过 `generate_workspace` 接入默认构建链。类型体中的跨模块引用先
//! 写成占位符，待 [`crate::planning`] 完成包划分后再替换为同包 `crate::`
//! 或跨包 crate 路径。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::analysis::log_unsupported;
use crate::fingerprint::{CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION};
use crate::model::{ClassDef, EnumDef, StructDef};
use crate::names::{
    TypeNameEntry, TypeNames, rust_ident, snake_case, stable_suffix, strip_type_prefix,
};
use crate::planning::WorkspacePlan;
use rureal_ir::{IR_VERSION, SCHEMA_VERSION};

use super::stats::RenderStats;
use super::types::*;

#[derive(Clone)]
pub(crate) struct WorkspaceModuleLayout {
    pub(crate) module: String,
    pub(crate) ident: String,
    pub(crate) stem: String,
}

pub(crate) struct WorkspaceType {
    pub(crate) path: String,
    pub(crate) rust_name: String,
    pub(crate) kind: &'static str,
    pub(crate) module: String,
    pub(crate) module_ident: String,
    pub(crate) type_stem: String,
    pub(crate) relative_path: String,
    pub(crate) body: Option<String>,
    pub(crate) owned_by: Option<String>,
    pub(crate) layout_fn: bool,
    pub(crate) warm_up: bool,
    pub(crate) has_plans: bool,
}

pub(crate) struct WorkspacePrepared {
    pub(crate) types: Vec<WorkspaceType>,
    pub(crate) modules: Vec<WorkspaceModuleLayout>,
    pub(crate) stats: RenderStats,
    pub(crate) type_entries: Vec<TypeNameEntry>,
}

/// 手写扩展在包内模块入口中的渲染声明。
pub(crate) struct ExtensionRender {
    pub(crate) module: String,
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) owned_exports: Vec<String>,
    /// 在 `ue` 门面根重导出该扩展模块（例如 `ue::fastpath`）。
    pub(crate) facade_reexport: bool,
    /// 仅在 `cfg(test)` 下声明该模块。
    pub(crate) test_only: bool,
    /// 声明在所属包的 crate 根（`lib.rs`）。
    pub(crate) crate_root: bool,
}

/// 门面根级名称冲突诊断；冲突名称不生成根级别名。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RootAliasConflict {
    pub(crate) name: String,
    pub(crate) reason: &'static str,
    pub(crate) candidates: Vec<String>,
}

/// 门面根级显式重导出的手写扩展模块。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FacadeModuleExport {
    pub(crate) name: String,
    pub(crate) facade_path: String,
    pub(crate) generated_path: String,
    pub(crate) module: String,
}

/// 门面冲突记录与显式模块导出。
pub(crate) struct RootAliasPlan {
    pub(crate) conflicts: Vec<RootAliasConflict>,
    pub(crate) facade_modules: Vec<FacadeModuleExport>,
}

struct TempType {
    path: String,
    rust_name: String,
    kind: &'static str,
    module: String,
    module_ident: String,
    body: Option<String>,
    owned_by: Option<String>,
    layout_fn: bool,
    warm_up: bool,
    has_plans: bool,
    type_stem: String,
}

pub(crate) fn prepare_workspace_split(
    classes: &[ClassDef],
    structs: &[StructDef],
    enums: &[EnumDef],
    owned_types: &BTreeMap<String, String>,
    extra_modules: &BTreeSet<String>,
) -> Result<WorkspacePrepared, String> {
    // 手写拥有的结构体仍进入类型索引与模块导出，但只有镜像布局可验证的结构体
    // 才能被生成调用帧/属性句柄按值使用；metadata-only 手写类型仅提供自有
    // 定义（StructSync/RurealValue 等），生成引用照旧隔离，不假设字节布局。
    let mut render_structs: Vec<StructDef> = Vec::new();
    let mut export_structs: Vec<StructDef> = Vec::new();
    let all_structs = StructIndex::new(structs);
    for structure in structs {
        let owned = owned_types.contains_key(&structure.path.to_ascii_lowercase());
        if owned {
            if structure.mirrorable {
                render_structs.push(structure.clone());
            }
            export_structs.push(structure.clone());
            continue;
        }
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
        match validate_struct_def(structure, &all_structs, &EnumIndex::new(enums), &mut visiting) {
            Ok(()) => {
                render_structs.push(structure.clone());
                export_structs.push(structure.clone());
            }
            Err(error) => log_unsupported(&format!(
                "{}: struct '{}': {error}",
                structure.path, structure.name
            )),
        }
    }
    let sort_structs = |items: &mut Vec<StructDef>| {
        items.sort_by(|left, right| {
            left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path))
        });
    };
    sort_structs(&mut render_structs);
    sort_structs(&mut export_structs);

    let mut known_paths: BTreeSet<String> = classes
        .iter()
        .map(|class| class.path.to_ascii_lowercase())
        .chain(export_structs.iter().map(|structure| structure.path.to_ascii_lowercase()))
        .chain(enums.iter().map(|enumeration| enumeration.path.to_ascii_lowercase()))
        .collect();
    for structure in structs {
        if owned_types.contains_key(&structure.path.to_ascii_lowercase()) {
            known_paths.insert(structure.path.to_ascii_lowercase());
        }
    }
    for (path, owner) in owned_types {
        if !known_paths.contains(path) {
            return Err(format!(
                "[handwritten_extension_unknown_type] handwritten extension '{owner}' owns '{path}', \
                 which is not a generated class, struct or enum in this snapshot"
            ));
        }
    }

    let mut module_names: BTreeSet<String> = extra_modules.clone();
    for class in classes {
        module_names.insert(class.module.clone());
    }
    for structure in &export_structs {
        module_names.insert(structure.module.clone());
    }
    for enumeration in enums {
        module_names.insert(enumeration.module.clone());
    }
    let modules = plan_module_layouts(&module_names);
    let module_idents: BTreeMap<String, String> =
        modules.iter().map(|layout| (layout.module.clone(), layout.ident.clone())).collect();

    let enum_index = EnumIndex::new(enums);
    let names = TypeNames::build_scoped(classes, &render_structs, enums, &module_idents);
    let mut ctx = TypeContext {
        names,
        enums: enum_index,
        structs: StructIndex::new(&render_structs),
        classes: ClassIndex::new(classes),
        scope: None,
    };

    validate_hierarchy(classes, &ctx)?;
    let mut rpc_exclusions = Vec::new();
    let retained_classes = retain_supported_functions(classes, &ctx, &mut rpc_exclusions);
    let ordered = order_classes(&retained_classes, &ctx)?;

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

    let mut temp_types: Vec<TempType> = Vec::new();
    let mut typed_thunk_adapters = Vec::new();
    let mut layout_names = BTreeSet::new();
    let mut property_handle_names = BTreeSet::new();
    let mut generated_enums = 0usize;
    let mut generated_structs = 0usize;

    for enumeration in enums {
        let module_ident = module_idents.get(&enumeration.module).cloned().ok_or_else(|| {
            format!("module '{}' was not assigned a Rust module identifier", enumeration.module)
        })?;
        let owned_by = owned_types.get(&enumeration.path.to_ascii_lowercase()).cloned();
        let rust_name = ctx.names.enumeration(enumeration).to_string();
        if ctx.names.index_for_path(&enumeration.path).is_none() {
            return Err(format!(
                "enum '{}' was not registered in the global type index",
                enumeration.path
            ));
        }
        let body = if owned_by.is_some() {
            None
        } else {
            ctx.scope = Some(RenderScope {
                type_path: enumeration.path.clone(),
                module: enumeration.module.clone(),
            });
            let mut body = String::new();
            render_enum(&mut body, enumeration, &ctx)?;
            generated_enums += 1;
            Some(body)
        };
        temp_types.push(TempType {
            path: enumeration.path.clone(),
            rust_name,
            kind: "enum",
            module: enumeration.module.clone(),
            module_ident,
            body,
            owned_by,
            layout_fn: false,
            warm_up: false,
            has_plans: false,
            type_stem: String::new(),
        });
    }

    for structure in &export_structs {
        let module_ident = module_idents.get(&structure.module).cloned().ok_or_else(|| {
            format!("module '{}' was not assigned a Rust module identifier", structure.module)
        })?;
        let owned_by = owned_types.get(&structure.path.to_ascii_lowercase()).cloned();
        let rust_name = ctx.names.structure(structure).to_string();
        if ctx.names.index_for_path(&structure.path).is_none() && !owned_by.is_some() {
            return Err(format!(
                "struct '{}' was not registered in the global type index",
                structure.path
            ));
        }
        let body = if owned_by.is_some() {
            None
        } else {
            ctx.scope = Some(RenderScope {
                type_path: structure.path.clone(),
                module: structure.module.clone(),
            });
            let mut body = String::new();
            render_struct(&mut body, structure, &ctx)?;
            render_struct_layout(&mut body, structure, &ctx);
            generated_structs += 1;
            Some(body)
        };
        temp_types.push(TempType {
            path: structure.path.clone(),
            rust_name,
            kind: "struct",
            module: structure.module.clone(),
            module_ident,
            body,
            owned_by,
            layout_fn: !owned_types.contains_key(&structure.path.to_ascii_lowercase()),
            warm_up: false,
            has_plans: false,
            type_stem: String::new(),
        });
    }

    let mut functions = 0usize;
    for class in &ordered {
        let module_ident = module_idents.get(&class.module).cloned().ok_or_else(|| {
            format!("module '{}' was not assigned a Rust module identifier", class.module)
        })?;
        let owned_by = owned_types.get(&class.path.to_ascii_lowercase()).cloned();
        let rust_name = ctx.names.class(class).to_string();
        if ctx.names.index_for_path(&class.path).is_none() {
            return Err(format!(
                "class '{}' was not registered in the global type index",
                class.path
            ));
        }
        functions += class.functions.len();
        let mut has_plans = false;
        let body = if owned_by.is_some() {
            None
        } else {
            ctx.scope = Some(RenderScope {
                type_path: class.path.clone(),
                module: class.module.clone(),
            });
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
            has_plans = !class.functions.is_empty();
            if has_plans {
                render_typed_call_plans(&mut body, &[class], &ctx, &plan_names)?;
            }
            render_class_warm_up(&mut body, &class_layout_functions);
            Some(body)
        };
        temp_types.push(TempType {
            path: class.path.clone(),
            rust_name,
            kind: if class.is_interface {
                "interface"
            } else {
                "class"
            },
            module: class.module.clone(),
            module_ident,
            body,
            owned_by,
            layout_fn: false,
            warm_up: true,
            has_plans,
            type_stem: String::new(),
        });
    }

    assign_type_stems(&mut temp_types);

    let type_entries = ctx.names.entries_by_index().to_vec();
    let mut types: Vec<WorkspaceType> = temp_types
        .into_iter()
        .map(|temp| {
            let module_stem = modules
                .iter()
                .find(|layout| layout.module == temp.module)
                .map(|layout| layout.stem.as_str())
                .unwrap_or("unknown");
            WorkspaceType {
                relative_path: format!("{module_stem}/{}.rs", temp.type_stem),
                path: temp.path,
                rust_name: temp.rust_name,
                kind: temp.kind,
                module: temp.module,
                module_ident: temp.module_ident,
                type_stem: temp.type_stem,
                body: temp.body,
                owned_by: temp.owned_by,
                layout_fn: temp.layout_fn,
                warm_up: temp.warm_up,
                has_plans: temp.has_plans,
            }
        })
        .collect();
    types.sort_by(|left, right| left.path.cmp(&right.path));

    Ok(WorkspacePrepared {
        types,
        modules,
        stats: RenderStats {
            structs: generated_structs,
            enums: generated_enums,
            functions,
            typed_thunk_adapters,
            rpc_exclusions,
        },
        type_entries,
    })
}

fn plan_module_layouts(module_names: &BTreeSet<String>) -> Vec<WorkspaceModuleLayout> {
    let mut entries: Vec<(String, String)> = module_names
        .iter()
        .map(|module| (module.clone(), file_stem(&snake_case(module))))
        .collect();
    entries.sort_by(|left, right| {
        left.0
            .to_ascii_lowercase()
            .cmp(&right.0.to_ascii_lowercase())
            .then_with(|| left.0.cmp(&right.0))
    });
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, base) in &entries {
        *counts.entry(base.to_ascii_lowercase()).or_default() += 1;
    }
    let mut used = BTreeSet::new();
    let mut layouts = Vec::with_capacity(entries.len());
    for (module, base) in entries {
        let mut candidate = base.clone();
        if counts.get(&base.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
            candidate = format!("{base}_{}", stable_suffix(&module));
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
        layouts.push(WorkspaceModuleLayout {
            module: module.clone(),
            ident: rust_ident(&candidate),
            stem: candidate,
        });
    }
    layouts.sort_by(|left, right| left.module.cmp(&right.module));
    layouts
}

fn assign_type_stems(types: &mut [TempType]) {
    let mut per_module: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, item) in types.iter().enumerate() {
        per_module.entry(item.module.clone()).or_default().push(index);
    }
    for (_, indices) in per_module {
        let mut entries: Vec<(String, String, usize)> = indices
            .into_iter()
            .map(|index| {
                let item = &types[index];
                let base = type_file_base(&item.path);
                (format!("{}::{}", item.path, item.rust_name), base, index)
            })
            .collect();
        entries.sort_by(|left, right| {
            left.1
                .to_ascii_lowercase()
                .cmp(&right.1.to_ascii_lowercase())
                .then_with(|| left.0.cmp(&right.0))
        });
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for (_, base, _) in &entries {
            *counts.entry(base.to_ascii_lowercase()).or_default() += 1;
        }
        let mut used = BTreeSet::new();
        for (key, base, index) in entries {
            let mut candidate = base.clone();
            if counts.get(&base.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
                candidate = format!("{base}_{}", stable_suffix(&key));
            }
            if !used.insert(candidate.to_ascii_lowercase()) {
                let mut suffix = 2usize;
                loop {
                    let next = format!("{base}_{suffix}");
                    if used.insert(next.to_ascii_lowercase()) {
                        candidate = next;
                        break;
                    }
                    suffix += 1;
                }
            }
            types[index].type_stem = candidate;
        }
    }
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

fn finalize_body(
    body: &str,
    current_module: &str,
    prepared: &WorkspacePrepared,
    plan: &WorkspacePlan,
) -> Result<String, String> {
    let mut output = body.to_string();
    let mut indices = BTreeSet::new();
    const PREFIX: &str = "__RUREAL_TYPE_REF_";
    let mut offset = 0usize;
    while let Some(found) = output[offset..].find(PREFIX) {
        let start = offset + found + PREFIX.len();
        let Some(end_rel) = output[start..].find("__") else {
            break;
        };
        let end = start + end_rel;
        if let Ok(index) = output[start..end].parse::<usize>() {
            indices.insert(index);
        }
        offset = end + 2;
    }
    if indices.is_empty() {
        return Ok(output);
    }
    let current_package = plan
        .module_to_package
        .get(current_module)
        .ok_or_else(|| format!("module '{current_module}' has no generated package assignment"))?;
    for index in indices {
        let entry = prepared
            .type_entries
            .get(index)
            .ok_or_else(|| format!("cross-module type placeholder {index} has no type entry"))?;
        let target_module =
            prepared.modules.iter().find(|layout| layout.module == entry.module).ok_or_else(
                || format!("target module '{}' has no Rust module layout", entry.module),
            )?;
        let target_package = plan.module_to_package.get(&entry.module).ok_or_else(|| {
            format!("target module '{}' has no generated package assignment", entry.module)
        })?;
        let qualified = if target_package == current_package {
            format!("crate::{}::{}", target_module.ident, entry.name)
        } else {
            let crate_ident = plan.package_crate_ident(target_package).ok_or_else(|| {
                format!("target package '{target_package}' has no crate identifier")
            })?;
            format!("{crate_ident}::{}::{}", target_module.ident, entry.name)
        };
        let marker = format!("__RUREAL_TYPE_REF_{index}__");
        output = output.replace(&marker, &qualified);
    }
    if output.contains(PREFIX) {
        return Err(format!(
            "{current_module}: generated type body still contains unresolved cross-module placeholders"
        ));
    }
    Ok(output)
}

fn render_leaf_file(body: &str) -> String {
    let mut imports = BTreeSet::new();
    let tokens: BTreeSet<String> = body
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect();
    if tokens.contains("ObjectPtr") {
        imports.insert("use rureal_core::engine::ObjectPtr;".to_string());
    }
    if tokens.iter().any(|token| token.starts_with("assert_struct_")) {
        imports.insert(
            "use rureal_core::engine::{assert_struct_alignment, assert_struct_field_offset, assert_struct_size};"
                .to_string(),
        );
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

struct ModuleChild {
    ident: String,
    rust_name: String,
    layout_fn: bool,
    warm_up: bool,
    has_plans: bool,
}

fn render_module_entry(module_types: &[&WorkspaceType], extensions: &[&ExtensionRender]) -> String {
    let mut children: Vec<ModuleChild> = module_types
        .iter()
        .filter(|item| item.body.is_some())
        .map(|item| ModuleChild {
            ident: rust_ident(&item.type_stem),
            rust_name: item.rust_name.clone(),
            layout_fn: item.layout_fn,
            warm_up: item.warm_up,
            has_plans: item.has_plans,
        })
        .collect();
    children.sort_by(|left, right| {
        left.ident.cmp(&right.ident).then_with(|| left.rust_name.cmp(&right.rust_name))
    });
    let mut extensions: Vec<&ExtensionRender> = extensions.to_vec();
    extensions.sort_by(|left, right| left.name.cmp(&right.name));
    let any_plans = children.iter().any(|child| child.has_plans);

    let mut output = String::new();
    output.push_str("// @generated by rureal-codegen. 请勿手工编辑。\n\n");
    for child in &children {
        let _ = writeln!(output, "mod {};", child.ident);
    }
    for extension in &extensions {
        if extension.crate_root {
            continue;
        }
        if extension.test_only {
            output.push_str("#[cfg(test)]\n");
        }
        let _ = writeln!(output, "#[path = {:?}]", extension.path);
        if extension.facade_reexport {
            let _ = writeln!(output, "pub mod {};", extension.name);
        } else {
            let _ = writeln!(output, "mod {};", extension.name);
        }
    }
    if !children.is_empty() || !extensions.is_empty() {
        output.push('\n');
    }
    for child in &children {
        let _ = writeln!(output, "pub use {}::{};", child.ident, child.rust_name);
    }
    let mut extension_exports = Vec::new();
    for extension in &extensions {
        for export in &extension.owned_exports {
            extension_exports.push(format!("pub use {}::{export};", extension.name));
        }
    }
    extension_exports.sort();
    extension_exports.dedup();
    for export in extension_exports {
        output.push_str(&export);
        output.push('\n');
    }
    if !children.is_empty() || !extensions.is_empty() {
        if !output.ends_with("\n\n") {
            output.push('\n');
        }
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
    let has_layout = children.iter().any(|child| child.layout_fn);
    output.push_str(if has_layout {
        "    let mut ok = true;\n"
    } else {
        "    let ok = true;\n"
    });
    for child in children.iter().filter(|child| child.layout_fn) {
        let _ = writeln!(output, "    ok &= {}::__rureal_assert_layout();", child.ident);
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

fn render_package_lib(
    package_modules: &[&WorkspaceModuleLayout],
    package_types: &[&WorkspaceType],
    any_plans: bool,
    module_has_plans: &BTreeMap<String, bool>,
    root_extensions: &[&ExtensionRender],
) -> String {
    let mut output = String::new();
    output.push_str("// @generated by rureal-codegen. 请勿手工编辑。\n\n");
    output.push_str("#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_variables, clippy::all)]\n\n");
    for module in package_modules {
        let _ = writeln!(output, "pub mod {};", module.ident);
    }
    if !root_extensions.is_empty() {
        output.push('\n');
        let mut root_extensions = root_extensions.to_vec();
        root_extensions.sort_by(|left, right| left.name.cmp(&right.name));
        for extension in root_extensions {
            if extension.test_only {
                output.push_str("#[cfg(test)]\n");
            }
            let _ = writeln!(output, "#[path = {:?}]", extension.path);
            let _ = writeln!(output, "mod {};", extension.name);
        }
    }
    output.push('\n');

    let mut reserved: BTreeSet<String> = package_modules
        .iter()
        .map(|module| module.ident.trim_start_matches("r#").to_string())
        .collect();
    for name in
        ["assert_layouts", "warm_up", "validate_call_plans", "rureal_generated_abi_fingerprint"]
    {
        reserved.insert(name.to_string());
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for item in package_types {
        *counts.entry(item.rust_name.clone()).or_default() += 1;
    }
    let mut exports = Vec::new();
    for item in package_types {
        if counts.get(&item.rust_name).copied().unwrap_or(0) == 1
            && !reserved.contains(item.rust_name.trim_start_matches("r#"))
        {
            exports.push(format!("pub use {}::{};", item.module_ident, item.rust_name));
        }
    }
    exports.sort();
    exports.dedup();
    for export in exports {
        output.push_str(&export);
        output.push('\n');
    }
    if !output.ends_with("\n\n") {
        output.push('\n');
    }

    output.push_str("/// 校验该包所有生成结构体镜像的布局；逐个执行，避免短路遗漏。\n");
    output.push_str("pub fn assert_layouts() -> bool {\n");
    output.push_str(if package_modules.is_empty() {
        "    let ok = true;\n"
    } else {
        "    let mut ok = true;\n"
    });
    for module in package_modules {
        let _ = writeln!(output, "    ok &= {}::assert_layouts();", module.ident);
    }
    output.push_str("    ok\n}\n\n");

    output.push_str("/// 预解析该包所有生成的引擎函数布局。\n");
    output.push_str("pub fn warm_up() -> usize {\n");
    output.push_str(if package_modules.is_empty() {
        "    let resolved = 0usize;\n"
    } else {
        "    let mut resolved = 0usize;\n"
    });
    for module in package_modules {
        let _ = writeln!(output, "    resolved += {}::warm_up();", module.ident);
    }
    output.push_str("    resolved\n}\n");

    if any_plans {
        let plan_modules: Vec<&&WorkspaceModuleLayout> = package_modules
            .iter()
            .filter(|module| module_has_plans.get(&module.module).copied().unwrap_or(false))
            .collect();
        output.push_str("\n/// 校验该包所有生成的静态类型调用计划。\n");
        output.push_str("pub fn validate_call_plans() -> rureal_core::ScriptResult<()> {\n");
        for module in &plan_modules {
            let _ = writeln!(output, "    {}::validate_call_plans()?;", module.ident);
        }
        output.push_str("    Ok(())\n}\n");
        output.push_str("\n/// 聚合该包各模块的静态类型调用计划。\n");
        output.push_str("pub mod __rureal_typed_call_plans {\n");
        for module in &plan_modules {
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

fn facade_module_info(
    plan: &WorkspacePlan,
    package_modules: &BTreeMap<String, Vec<WorkspaceModuleLayout>>,
) -> BTreeMap<String, (String, String, String)> {
    let mut info = BTreeMap::new();
    for package in &plan.packages {
        let modules = package_modules.get(&package.name).cloned().unwrap_or_default();
        for module in modules {
            info.insert(
                module.module.clone(),
                (package.name.clone(), package.crate_ident.clone(), module.ident.clone()),
            );
        }
    }
    info
}

pub(crate) fn plan_root_aliases(
    prepared: &WorkspacePrepared,
    plan: &WorkspacePlan,
    extensions: &[ExtensionRender],
    package_modules: &BTreeMap<String, Vec<WorkspaceModuleLayout>>,
) -> RootAliasPlan {
    let module_info = facade_module_info(plan, package_modules);
    let mut reserved: BTreeSet<String> = [
        "__rureal_typed_call_plans",
        "abi",
        "assert_layouts",
        "warm_up",
        "validate_call_plans",
        "RUREAL_ABI_FINGERPRINT",
        "RUREAL_ABI_FINGERPRINT_NUL",
        "RUREAL_CODEGEN_VERSION",
        "RUREAL_DESCRIPTOR_ABI_VERSION",
        "RUREAL_HOST_ABI_VERSION",
        "RUREAL_IR_VERSION",
        "RUREAL_SCHEMA_VERSION",
        "RUREAL_TARGET_TYPE",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    for (_, _, module_ident) in module_info.values() {
        reserved.insert(module_ident.trim_start_matches("r#").to_string());
    }

    let mut by_name: BTreeMap<String, Vec<&WorkspaceType>> = BTreeMap::new();
    for item in &prepared.types {
        if item.body.is_none() && item.owned_by.is_none() {
            continue;
        }
        if !module_info.contains_key(&item.module) {
            continue;
        }
        by_name.entry(item.rust_name.trim_start_matches("r#").to_string()).or_default().push(item);
    }

    let mut conflicts = Vec::new();
    for (name, items) in by_name {
        let candidates: Vec<String> = items
            .iter()
            .filter_map(|item| {
                module_info
                    .get(&item.module)
                    .map(|(_, _, ident)| format!("ue::{}::{}", ident, item.rust_name))
            })
            .collect();
        if items.len() > 1 {
            conflicts.push(RootAliasConflict {
                name,
                reason: "duplicate_type_name",
                candidates,
            });
            continue;
        }
        if reserved.contains(&name) {
            conflicts.push(RootAliasConflict {
                name,
                reason: "reserved_facade_name",
                candidates,
            });
        }
    }
    conflicts.sort_by(|left, right| left.name.cmp(&right.name));

    let mut facade_modules = Vec::new();
    let mut facade_extensions: Vec<&ExtensionRender> =
        extensions.iter().filter(|extension| extension.facade_reexport).collect();
    facade_extensions.sort_by(|left, right| left.name.cmp(&right.name));
    for extension in facade_extensions {
        let Some((_, crate_ident, module_ident)) = module_info.get(&extension.module) else {
            continue;
        };
        let facade_path = format!("ue::{}", extension.name);
        let key = extension.name.trim_start_matches("r#").to_string();
        if reserved.contains(&key) {
            conflicts.push(RootAliasConflict {
                name: extension.name.clone(),
                reason: "reserved_facade_name",
                candidates: vec![facade_path],
            });
            continue;
        }
        facade_modules.push(FacadeModuleExport {
            name: extension.name.clone(),
            facade_path,
            generated_path: format!("{crate_ident}::{module_ident}::{}", extension.name),
            module: extension.module.clone(),
        });
        reserved.insert(key);
    }
    conflicts.sort_by(|left, right| left.name.cmp(&right.name));

    RootAliasPlan {
        conflicts,
        facade_modules,
    }
}

fn render_facade_lib(
    plan: &WorkspacePlan,
    package_modules: &BTreeMap<String, Vec<WorkspaceModuleLayout>>,
    aliases: &RootAliasPlan,
) -> String {
    let mut output = String::new();
    output.push_str("// @generated by rureal-codegen. 请勿手工编辑。\n\n");
    output.push_str("#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_variables, clippy::all)]\n\n");
    output.push_str("pub mod abi;\n");
    output.push_str("pub use abi::*;\n\n");
    for package in &plan.packages {
        let modules = package_modules.get(&package.name).cloned().unwrap_or_default();
        let idents: Vec<&str> = modules.iter().map(|module| module.ident.as_str()).collect();
        if idents.is_empty() {
            continue;
        }
        if idents.len() == 1 {
            let _ = writeln!(output, "pub use {}::{};", package.crate_ident, idents[0]);
        } else {
            let _ = writeln!(output, "pub use {}::{{{}}};", package.crate_ident, idents.join(", "));
        }
    }
    output.push('\n');
    if !aliases.facade_modules.is_empty() {
        for extension in &aliases.facade_modules {
            let _ = writeln!(output, "pub use {};", extension.generated_path);
        }
        output.push('\n');
    }

    output.push_str("/// 校验整个 Target 所有生成结构体镜像的布局；逐个执行，避免短路遗漏。\n");
    output.push_str("pub fn assert_layouts() -> bool {\n");
    output.push_str(if plan.packages.is_empty() {
        "    let ok = true;\n"
    } else {
        "    let mut ok = true;\n"
    });
    for package in &plan.packages {
        let _ = writeln!(output, "    ok &= {}::assert_layouts();", package.crate_ident);
    }
    output.push_str("    ok\n}\n\n");

    output.push_str("/// 预解析整个 Target 所有生成的引擎函数布局。\n");
    output.push_str("pub fn warm_up() -> usize {\n");
    output.push_str(if plan.packages.is_empty() {
        "    let resolved = 0usize;\n"
    } else {
        "    let mut resolved = 0usize;\n"
    });
    for package in &plan.packages {
        let _ = writeln!(output, "    resolved += {}::warm_up();", package.crate_ident);
    }
    output.push_str("    resolved\n}\n");

    let plan_packages: Vec<_> = plan.packages.iter().filter(|package| package.has_plans).collect();
    if !plan_packages.is_empty() {
        output.push_str("\n/// 校验整个 Target 所有生成的静态类型调用计划。\n");
        output.push_str("pub fn validate_call_plans() -> rureal_core::ScriptResult<()> {\n");
        for package in &plan_packages {
            let _ = writeln!(output, "    {}::validate_call_plans()?;", package.crate_ident);
        }
        output.push_str("    Ok(())\n}\n");
        output.push_str("\n/// 聚合整个 Target 的静态类型调用计划。\n");
        output.push_str("pub mod __rureal_typed_call_plans {\n");
        for package in &plan_packages {
            let _ = writeln!(
                output,
                "    pub use {}::__rureal_typed_call_plans::*;",
                package.crate_ident
            );
        }
        output.push_str("}\n");
    }
    output
}

pub(crate) fn render_workspace_sources(
    prepared: &WorkspacePrepared,
    plan: &WorkspacePlan,
    extensions: &[ExtensionRender],
    abi_fingerprint: &str,
    target_type: &str,
) -> Result<(BTreeMap<String, String>, RootAliasPlan), String> {
    let mut files = BTreeMap::new();
    let module_layouts: BTreeMap<&str, &WorkspaceModuleLayout> =
        prepared.modules.iter().map(|layout| (layout.module.as_str(), layout)).collect();

    let mut package_modules: BTreeMap<String, Vec<WorkspaceModuleLayout>> = BTreeMap::new();
    let mut package_types: BTreeMap<String, Vec<&WorkspaceType>> = BTreeMap::new();

    for package in &plan.packages {
        let mut modules = Vec::new();
        for module in &package.modules {
            let layout = module_layouts
                .get(module.as_str())
                .ok_or_else(|| format!("module '{module}' has no package module layout"))?;
            modules.push(WorkspaceModuleLayout {
                module: layout.module.clone(),
                ident: layout.ident.clone(),
                stem: layout.stem.clone(),
            });
        }
        package_modules.insert(package.name.clone(), modules);
    }
    for item in &prepared.types {
        if let Some(package) = plan.module_to_package.get(&item.module) {
            package_types.entry(package.clone()).or_default().push(item);
        }
    }

    for package in &plan.packages {
        let modules = package_modules.get(&package.name).cloned().unwrap_or_default();
        let types = package_types.get(&package.name).cloned().unwrap_or_default();
        let any_plans = types.iter().any(|item| item.has_plans);
        for item in &types {
            let Some(body) = &item.body else {
                continue;
            };
            let finalized = finalize_body(body, &item.module, prepared, plan)?;
            let relative = format!("{}/src/{}", package.directory, item.relative_path);
            files.insert(relative, render_leaf_file(&finalized));
        }
        for module in &modules {
            let module_types: Vec<&WorkspaceType> =
                types.iter().copied().filter(|item| item.module == module.module).collect();
            let module_extensions: Vec<&ExtensionRender> = extensions
                .iter()
                .filter(|extension| extension.module == module.module && !extension.crate_root)
                .collect();
            let entry = render_module_entry(&module_types, &module_extensions);
            files.insert(format!("{}/src/{}.rs", package.directory, module.stem), entry);
        }
        let module_refs: Vec<&WorkspaceModuleLayout> = modules.iter().collect();
        let mut module_has_plans: BTreeMap<String, bool> = BTreeMap::new();
        for module in &modules {
            module_has_plans.insert(
                module.module.clone(),
                types.iter().any(|item| item.module == module.module && item.has_plans),
            );
        }
        let root_extensions: Vec<&ExtensionRender> = extensions
            .iter()
            .filter(|extension| {
                extension.crate_root
                    && plan.module_to_package.get(&extension.module).map(String::as_str)
                        == Some(package.name.as_str())
            })
            .collect();
        files.insert(
            format!("{}/src/lib.rs", package.directory),
            render_package_lib(
                &module_refs,
                &types,
                any_plans,
                &module_has_plans,
                &root_extensions,
            ),
        );
    }

    let aliases = plan_root_aliases(prepared, plan, extensions, &package_modules);
    files.insert(
        "bindings/src/lib.rs".to_string(),
        render_facade_lib(plan, &package_modules, &aliases),
    );
    let mut abi = String::from("// @generated by rureal-codegen. 请勿手工编辑。\n\n");
    render_workspace_abi_constants(&mut abi, abi_fingerprint, target_type);
    files.insert("bindings/src/abi.rs".to_string(), abi);
    Ok((files, aliases))
}

/// Workspace 门面的 ABI 常量；导出的 `rureal_generated_abi_fingerprint`
/// 由最终脚本 cdylib 的入口宏生成一次，避免每个脚本同时获得旧生成器函数。
pub(crate) fn render_workspace_abi_constants(
    output: &mut String,
    abi_fingerprint: &str,
    target_type: &str,
) {
    use std::fmt::Write as _;
    let _ = writeln!(
        output,
        "/// ABI fingerprint of the complete reflection input set that produced this workspace.\npub const RUREAL_ABI_FINGERPRINT: &str = {abi_fingerprint:?};"
    );
    let _ = writeln!(
        output,
        "/// UE target type consumed by this workspace.\npub const RUREAL_TARGET_TYPE: &str = {target_type:?};"
    );
    let _ = writeln!(
        output,
        "/// Version of rureal-codegen that produced this workspace.\npub const RUREAL_CODEGEN_VERSION: &str = {CODEGEN_VERSION:?};"
    );
    let _ = writeln!(
        output,
        "/// Reflection schema version consumed by this workspace.\npub const RUREAL_SCHEMA_VERSION: u64 = {SCHEMA_VERSION};"
    );
    let _ = writeln!(
        output,
        "/// Semantic IR version consumed by this workspace.\npub const RUREAL_IR_VERSION: u64 = {IR_VERSION};"
    );
    let _ = writeln!(
        output,
        "/// Host table ABI version included in the workspace fingerprint.\npub const RUREAL_HOST_ABI_VERSION: u32 = {HOST_ABI_VERSION};"
    );
    let _ = writeln!(
        output,
        "/// Reflection type descriptor ABI version included in the workspace fingerprint.\npub const RUREAL_DESCRIPTOR_ABI_VERSION: u32 = {DESCRIPTOR_ABI_VERSION};"
    );
    let _ = writeln!(
        output,
        "/// NUL-terminated ABI fingerprint bytes returned by the script entry export.\npub static RUREAL_ABI_FINGERPRINT_NUL: &[u8] = concat!({abi_fingerprint:?}, \"\\0\").as_bytes();"
    );
    output.push('\n');
}
