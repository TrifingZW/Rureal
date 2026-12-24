//! 隔离工作区的模块依赖分析与包规划。
//!
//! 输入是已验证的 UHT 模块清单、渲染后的生成体（跨模块引用占位符）与手写扩展
//! 声明。规划器建立 `使用方 -> 定义方` 的模块依赖，先把所有引擎模块合成一个
//! 节点，再对有绑定模块运行强连通分量合并，生成确定性的包名、目录和直接依赖。

use std::collections::{BTreeMap, BTreeSet};

use rureal_ir::{ModuleDeclaration, bytes_fingerprint};

use crate::names::{snake_case, stable_suffix};
use crate::render::workspace::WorkspacePrepared;

const ENGINE_NODE: &str = "@engine";

/// 一条模块级依赖边及其来源证据。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ModuleDependency {
    pub from_module: String,
    pub to_module: String,
    pub via: String,
    pub target_type: String,
}

/// 一个生成包的计划。
#[derive(Clone, Debug)]
pub(crate) struct PackagePlan {
    pub name: String,
    pub crate_ident: String,
    pub directory: String,
    pub kind: &'static str,
    pub modules: Vec<String>,
    pub dependencies: Vec<String>,
    pub dependency_crates: Vec<String>,
    pub has_plans: bool,
}

/// 一个 UHT 模块在工作区中的归属记录（包括空模块和无绑定模块）。
#[derive(Clone, Debug)]
pub(crate) struct ModulePlan {
    pub declaration: ModuleDeclaration,
    pub package: Option<String>,
    pub rust_module: Option<String>,
    pub has_bindings: bool,
}

/// 完整工作区规划结果。
#[derive(Clone, Debug)]
pub(crate) struct WorkspacePlan {
    pub packages: Vec<PackagePlan>,
    pub modules: Vec<ModulePlan>,
    pub module_dependencies: Vec<ModuleDependency>,
    pub engine_merged_cycles: Vec<String>,
    pub module_to_package: BTreeMap<String, String>,
}

impl WorkspacePlan {
    pub(crate) fn package(&self, name: &str) -> Option<&PackagePlan> {
        self.packages.iter().find(|package| package.name == name)
    }

    pub(crate) fn package_crate_ident(&self, name: &str) -> Option<&str> {
        self.package(name).map(|package| package.crate_ident.as_str())
    }
}

pub(crate) fn plan_workspace(
    declarations: &[ModuleDeclaration],
    prepared: &WorkspacePrepared,
    extension_dependencies: &[ModuleDependency],
) -> Result<WorkspacePlan, String> {
    let declaration_by_name: BTreeMap<&str, &ModuleDeclaration> =
        declarations.iter().map(|module| (module.name.as_str(), module)).collect();

    let mut active_modules = BTreeSet::new();
    for module in &prepared.modules {
        active_modules.insert(module.module.clone());
    }
    for dependency in extension_dependencies {
        active_modules.insert(dependency.from_module.clone());
        active_modules.insert(dependency.to_module.clone());
    }
    for module in &active_modules {
        if !declaration_by_name.contains_key(module.as_str()) {
            return Err(format!(
                "[unknown_uht_module] module '{module}' has bindings or handwritten extensions but \
                 is missing from the UHT module manifest"
            ));
        }
    }

    let mut dependencies = Vec::new();
    let mut seen_dependencies = BTreeSet::new();
    let mut push_dependency = |dependency: ModuleDependency| -> Result<(), String> {
        if !active_modules.contains(&dependency.from_module) {
            active_modules.insert(dependency.from_module.clone());
        }
        if !active_modules.contains(&dependency.to_module) {
            active_modules.insert(dependency.to_module.clone());
        }
        if seen_dependencies.insert(dependency.clone()) {
            dependencies.push(dependency);
        }
        Ok(())
    };

    for type_info in &prepared.types {
        let Some(body) = &type_info.body else {
            continue;
        };
        for index in collect_placeholder_indices(body) {
            let target = prepared.type_entries.get(index).ok_or_else(|| {
                format!(
                    "{}: cross-module type placeholder {} has no registered type",
                    type_info.path, index
                )
            })?;
            if !target.module.eq_ignore_ascii_case(&type_info.module) {
                push_dependency(ModuleDependency {
                    from_module: type_info.module.clone(),
                    to_module: target.module.clone(),
                    via: type_info.path.clone(),
                    target_type: target.path.clone(),
                })?;
            }
        }
    }
    for dependency in extension_dependencies {
        push_dependency(dependency.clone())?;
    }
    for module in &active_modules {
        if !declaration_by_name.contains_key(module.as_str()) {
            return Err(format!(
                "[unknown_uht_module] module '{module}' is referenced by a dependency but missing \
                 from the UHT module manifest"
            ));
        }
    }

    let mut nodes = BTreeSet::new();
    let mut node_for_module: BTreeMap<String, String> = BTreeMap::new();
    for module in &active_modules {
        let declaration = declaration_by_name[module.as_str()];
        let node = if declaration.is_part_of_engine {
            ENGINE_NODE.to_string()
        } else {
            module.clone()
        };
        nodes.insert(node.clone());
        node_for_module.insert(module.clone(), node);
    }

    let mut adjacency: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for node in &nodes {
        adjacency.entry(node.clone()).or_default();
    }
    let mut edge_evidence: BTreeMap<(String, String), Vec<ModuleDependency>> = BTreeMap::new();
    for dependency in &dependencies {
        let from_node = node_for_module
            .get(&dependency.from_module)
            .cloned()
            .ok_or_else(|| format!("missing node for module '{}'", dependency.from_module))?;
        let to_node = node_for_module
            .get(&dependency.to_module)
            .cloned()
            .ok_or_else(|| format!("missing node for module '{}'", dependency.to_module))?;
        if from_node == to_node {
            continue;
        }
        adjacency.entry(from_node.clone()).or_default().insert(to_node.clone());
        edge_evidence.entry((from_node, to_node)).or_default().push(dependency.clone());
    }

    let components = strongly_connected_components(&nodes, &adjacency);
    let engine_component = components
        .iter()
        .find(|component| component.iter().any(|node| node == ENGINE_NODE))
        .cloned();
    let engine_nodes: BTreeSet<String> =
        engine_component.iter().flat_map(|component| component.iter().cloned()).collect();

    let mut engine_merged_cycles = Vec::new();
    if engine_component.is_some() {
        for ((from_node, to_node), evidence) in &edge_evidence {
            if engine_nodes.contains(from_node)
                && engine_nodes.contains(to_node)
                && (from_node != ENGINE_NODE || to_node != ENGINE_NODE)
            {
                for dependency in evidence {
                    if dependency.from_module != dependency.to_module {
                        engine_merged_cycles.push(format!(
                            "{} -> {} via {} -> {}",
                            dependency.from_module,
                            dependency.to_module,
                            dependency.via,
                            dependency.target_type
                        ));
                    }
                }
            }
        }
    }
    engine_merged_cycles.sort();
    engine_merged_cycles.dedup();

    struct PackageProposal {
        base_name: String,
        base_directory: String,
        kind: &'static str,
        modules: Vec<String>,
    }

    let mut proposals = Vec::new();
    if engine_component.is_some() {
        let mut modules: Vec<String> = active_modules
            .iter()
            .filter(|module| {
                node_for_module.get(module.as_str()).is_some_and(|node| engine_nodes.contains(node))
            })
            .cloned()
            .collect();
        modules.sort();
        proposals.push(PackageProposal {
            base_name: "rureal-engine".to_string(),
            base_directory: "engine".to_string(),
            kind: "engine",
            modules,
        });
    }
    for component in &components {
        if engine_component.as_ref().is_some_and(|engine| engine == component) {
            continue;
        }
        let mut modules = component.clone();
        modules.sort();
        if modules.is_empty() {
            continue;
        }
        let (base_name, base_directory) = if modules.len() == 1 {
            let module = &modules[0];
            let stem = prepared
                .modules
                .iter()
                .find(|layout| layout.module == *module)
                .map(|layout| layout.stem.clone())
                .unwrap_or_else(|| snake_case(module));
            (format!("rureal-bindings-{}", kebab_case(module)), format!("modules/{stem}"))
        } else {
            let mut digest_source = String::new();
            for module in &modules {
                digest_source.push_str(module);
                digest_source.push('\n');
            }
            let digest = bytes_fingerprint(digest_source.as_bytes());
            let digest = digest.trim_start_matches("sha256:");
            let short: String = digest.chars().take(16).collect();
            (format!("rureal-bindings-group-{short}"), format!("modules/group-{short}"))
        };
        proposals.push(PackageProposal {
            base_name,
            base_directory,
            kind: if modules.len() == 1 {
                "module"
            } else {
                "group"
            },
            modules,
        });
    }
    proposals.sort_by(|left, right| left.base_name.cmp(&right.base_name));

    let mut used_names: BTreeSet<String> = BTreeSet::new();
    let mut used_directories: BTreeSet<String> = BTreeSet::new();
    let mut packages = Vec::new();
    for proposal in proposals {
        let mut name = proposal.base_name.clone();
        let mut directory = proposal.base_directory.clone();
        let module_key = proposal.modules.join("\n");
        if used_names.contains(&name.to_ascii_lowercase()) {
            name = format!("{}-{}", name, stable_suffix(&module_key));
        }
        while !used_names.insert(name.to_ascii_lowercase()) {
            name = format!("{}-{}", name, stable_suffix(&format!("{module_key}:{name}")));
        }
        if used_directories.contains(&directory.to_ascii_lowercase()) {
            directory = format!("{}-{}", directory, stable_suffix(&format!("{module_key}:dir")));
        }
        while !used_directories.insert(directory.to_ascii_lowercase()) {
            directory =
                format!("{}-{}", directory, stable_suffix(&format!("{module_key}:{directory}")));
        }
        let has_plans = prepared
            .types
            .iter()
            .any(|info| info.has_plans && proposal.modules.iter().any(|m| m == &info.module));
        packages.push(PackagePlan {
            crate_ident: name.replace('-', "_"),
            name,
            directory,
            kind: proposal.kind,
            modules: proposal.modules,
            dependencies: Vec::new(),
            dependency_crates: Vec::new(),
            has_plans,
        });
    }
    packages.sort_by(|left, right| left.directory.cmp(&right.directory));

    let mut module_to_package = BTreeMap::new();
    for package in &packages {
        for module in &package.modules {
            if let Some(previous) = module_to_package.insert(module.clone(), package.name.clone())
                && previous != package.name
            {
                return Err(format!(
                    "[package_module_conflict] module '{module}' assigned to '{previous}' and '{}'",
                    package.name
                ));
            }
        }
    }

    let mut package_dependencies: BTreeMap<String, BTreeSet<String>> =
        packages.iter().map(|package| (package.name.clone(), BTreeSet::new())).collect();
    for dependency in &dependencies {
        if dependency.from_module == dependency.to_module {
            continue;
        }
        let Some(from_package) = module_to_package.get(&dependency.from_module) else {
            continue;
        };
        let Some(to_package) = module_to_package.get(&dependency.to_module) else {
            continue;
        };
        if from_package != to_package {
            package_dependencies
                .entry(from_package.clone())
                .or_default()
                .insert(to_package.clone());
        }
    }
    let crate_ident_by_package: BTreeMap<String, String> = packages
        .iter()
        .map(|package| (package.name.clone(), package.crate_ident.clone()))
        .collect();
    for package in &mut packages {
        let direct = package_dependencies.get(&package.name).cloned().unwrap_or_default();
        package.dependencies = direct.iter().cloned().collect();
        package.dependency_crates =
            direct.iter().filter_map(|name| crate_ident_by_package.get(name).cloned()).collect();
    }

    verify_package_acyclic(&packages)?;

    let mut modules = Vec::with_capacity(declarations.len());
    for declaration in declarations {
        let package = module_to_package.get(&declaration.name).cloned();
        let rust_module = prepared
            .modules
            .iter()
            .find(|module| module.module == declaration.name)
            .map(|module| module.ident.clone());
        let has_bindings = package.is_some();
        modules.push(ModulePlan {
            declaration: declaration.clone(),
            package,
            rust_module,
            has_bindings,
        });
    }
    modules.sort_by(|left, right| left.declaration.name.cmp(&right.declaration.name));

    Ok(WorkspacePlan {
        packages,
        modules,
        module_dependencies: dependencies,
        engine_merged_cycles,
        module_to_package,
    })
}

fn verify_package_acyclic(packages: &[PackagePlan]) -> Result<(), String> {
    let by_name: BTreeMap<&str, &PackagePlan> =
        packages.iter().map(|package| (package.name.as_str(), package)).collect();
    let mut incoming: BTreeMap<&str, usize> =
        packages.iter().map(|package| (package.name.as_str(), 0usize)).collect();
    for package in packages {
        for dependency in &package.dependencies {
            if !by_name.contains_key(dependency.as_str()) {
                return Err(format!(
                    "[missing_package_dependency] package '{}' depends on unknown package '{dependency}'",
                    package.name
                ));
            }
            *incoming.entry(dependency.as_str()).or_default() += 1;
        }
    }
    let mut ready: BTreeSet<&str> =
        incoming.iter().filter(|(_, count)| **count == 0).map(|(name, _)| *name).collect();
    let mut visited = 0usize;
    while let Some(name) = ready.pop_first() {
        visited += 1;
        if let Some(package) = by_name.get(name) {
            for dependency in &package.dependencies {
                if let Some(count) = incoming.get_mut(dependency.as_str()) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        ready.insert(dependency.as_str());
                    }
                }
            }
        }
    }
    if visited != packages.len() {
        return Err(
            "[package_dependency_cycle] generated package graph contains a cycle".to_string()
        );
    }
    Ok(())
}

fn collect_placeholder_indices(body: &str) -> Vec<usize> {
    const PREFIX: &str = "__RUREAL_TYPE_REF_";
    let mut result = BTreeSet::new();
    let mut offset = 0usize;
    while let Some(found) = body[offset..].find(PREFIX) {
        let start = offset + found + PREFIX.len();
        let Some(end_rel) = body[start..].find("__") else {
            break;
        };
        let end = start + end_rel;
        if let Ok(index) = body[start..end].parse::<usize>() {
            result.insert(index);
        }
        offset = end + 2;
    }
    result.into_iter().collect()
}

fn strongly_connected_components(
    nodes: &BTreeSet<String>,
    adjacency: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Vec<String>> {
    let mut visited = BTreeSet::new();
    let mut order = Vec::new();
    for node in nodes {
        if !visited.contains(node) {
            dfs_postorder(node, adjacency, &mut visited, &mut order);
        }
    }
    let mut reverse: BTreeMap<String, BTreeSet<String>> =
        nodes.iter().map(|node| (node.clone(), BTreeSet::new())).collect();
    for (from, targets) in adjacency {
        for to in targets {
            reverse.entry(to.clone()).or_default().insert(from.clone());
        }
    }
    let mut assigned = BTreeSet::new();
    let mut components = Vec::new();
    for node in order.iter().rev() {
        if assigned.contains(node) {
            continue;
        }
        let mut component = Vec::new();
        let mut stack = vec![node.clone()];
        assigned.insert(node.clone());
        while let Some(current) = stack.pop() {
            component.push(current.clone());
            if let Some(sources) = reverse.get(&current) {
                for source in sources.iter().rev() {
                    if assigned.insert(source.clone()) {
                        stack.push(source.clone());
                    }
                }
            }
        }
        component.sort();
        components.push(component);
    }
    components.sort();
    components
}

fn dfs_postorder(
    node: &str,
    adjacency: &BTreeMap<String, BTreeSet<String>>,
    visited: &mut BTreeSet<String>,
    order: &mut Vec<String>,
) {
    visited.insert(node.to_string());
    if let Some(targets) = adjacency.get(node) {
        for target in targets {
            if !visited.contains(target) {
                dfs_postorder(target, adjacency, visited, order);
            }
        }
    }
    order.push(node.to_string());
}

fn kebab_case(name: &str) -> String {
    let mut output = String::new();
    for character in snake_case(name).chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
        } else if !output.ends_with('-') {
            output.push('-');
        }
    }
    let output = output.trim_matches('-').to_string();
    if output.is_empty() {
        "module".to_string()
    } else if output.starts_with(|character: char| character.is_ascii_digit()) {
        format!("m-{output}")
    } else {
        output
    }
}
