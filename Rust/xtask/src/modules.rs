//! 项目脚本模块发现与 Cargo 清单元数据解析。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 模块 `Cargo.toml` 中 `[package.metadata.rureal]` 的声明。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleMetadata {
    /// 运行时模块依赖；`None` 表示未声明，继续沿用旧清单。
    pub dependencies: Option<Vec<String>>,
    /// 是否允许热重载卸载；`None` 表示未声明。
    pub unloadable: Option<bool>,
    /// 加载顺序分组优先级；`None` 表示未声明。
    pub priority: Option<i32>,
}

/// 一个可投放的 Rureal 脚本模块。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSpec {
    pub name: String,
    pub directory: PathBuf,
    pub manifest: PathBuf,
    pub metadata: ModuleMetadata,
    /// 通过 workspace 成员发现（包含旧项目根 workspace）。
    pub legacy_workspace_member: bool,
}

/// 从 `Cargo.toml` 中读取 `[package] name`。
pub fn manifest_package_name(manifest: &Path) -> Option<String> {
    let contents = fs::read_to_string(manifest).ok()?;
    parse_package_name(&contents)
}

/// 读取模块清单中的 `[package.metadata.rureal]`。
pub fn read_module_metadata(manifest: &Path) -> Result<ModuleMetadata, String> {
    let contents = fs::read_to_string(manifest)
        .map_err(|error| format!("cannot read {}: {error}", manifest.display()))?;
    parse_module_metadata(&contents, manifest)
}

pub fn parse_package_name(contents: &str) -> Option<String> {
    toml_section_string_value(contents, "package", "name")
}

fn parse_module_metadata(contents: &str, manifest: &Path) -> Result<ModuleMetadata, String> {
    const SECTION: &str = "package.metadata.rureal";
    let dependencies = toml_section_array_values(contents, SECTION, "dependencies");
    let unloadable = toml_section_bool_value(contents, SECTION, "unloadable");
    let priority = match toml_section_scalar_value(contents, SECTION, "priority") {
        Some(raw) => Some(raw.parse::<i32>().map_err(|_| {
            format!(
                "{}: package.metadata.rureal.priority must be an integer, got {raw:?}",
                manifest.display()
            )
        })?),
        None => None,
    };
    Ok(ModuleMetadata {
        dependencies,
        unloadable,
        priority,
    })
}

fn is_cdylib(contents: &str) -> bool {
    toml_section_array_values(contents, "lib", "crate-type")
        .is_some_and(|types| types.iter().any(|kind| kind == "cdylib"))
}

fn has_workspace_section(contents: &str) -> bool {
    contents.lines().any(|line| {
        let trimmed = strip_toml_comment(line).trim();
        trimmed == "[workspace]"
    })
}

/// 发现项目 `Rust/` 下全部脚本模块。
///
/// 直接子目录中的 package 与旧根 workspace 成员都会被识别；只有 `lib.crate-type`
/// 包含 `cdylib` 的 package 才算模块。
pub fn discover_project_modules(project_root: &Path) -> Result<Vec<ModuleSpec>, String> {
    let rust_root = project_root.join("Rust");
    if !rust_root.is_dir() {
        return Ok(Vec::new());
    }

    let mut visited = Vec::new();
    let mut collected = Vec::new();
    let root_manifest = rust_root.join("Cargo.toml");
    if root_manifest.is_file() {
        collect_from_manifest(&root_manifest, true, &mut visited, &mut collected)?;
    }

    let entries = fs::read_dir(&rust_root)
        .map_err(|error| format!("cannot read {}: {error}", rust_root.display()))?;
    let mut child_manifests = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.starts_with('.') || matches!(name, "target" | "bin" | "obj") {
            continue;
        }
        let manifest = path.join("Cargo.toml");
        if manifest.is_file() {
            child_manifests.push(manifest);
        }
    }
    child_manifests.sort();
    for manifest in child_manifests {
        collect_from_manifest(&manifest, false, &mut visited, &mut collected)?;
    }

    let mut by_name: BTreeMap<String, ModuleSpec> = BTreeMap::new();
    for spec in collected {
        if let Some(previous) = by_name.get(&spec.name) {
            return Err(format!(
                "duplicate Rust module '{}': {} and {}",
                spec.name,
                previous.manifest.display(),
                spec.manifest.display()
            ));
        }
        by_name.insert(spec.name.clone(), spec);
    }
    Ok(by_name.into_values().collect())
}

fn collect_from_manifest(
    manifest: &Path,
    from_workspace: bool,
    visited: &mut Vec<PathBuf>,
    collected: &mut Vec<ModuleSpec>,
) -> Result<(), String> {
    let manifest = std::path::absolute(manifest).map_err(|error| error.to_string())?;
    let key = fs::canonicalize(&manifest).unwrap_or_else(|_| manifest.clone());
    if visited.contains(&key) {
        return Ok(());
    }
    visited.push(key);
    let contents = fs::read_to_string(&manifest)
        .map_err(|error| format!("cannot read {}: {error}", manifest.display()))?;
    let directory = manifest.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();

    if let Some(name) = parse_package_name(&contents)
        && is_cdylib(&contents)
    {
        let metadata = parse_module_metadata(&contents, &manifest)?;
        collected.push(ModuleSpec {
            name,
            directory: directory.clone(),
            manifest: manifest.clone(),
            metadata,
            legacy_workspace_member: from_workspace,
        });
    }

    if has_workspace_section(&contents) {
        for member in parse_toml_workspace_members(&contents) {
            for member_manifest in workspace_member_manifests(&directory, &member) {
                collect_from_manifest(&member_manifest, true, visited, collected)?;
            }
        }
    }
    Ok(())
}

fn toml_section_scalar_value(contents: &str, section: &str, key: &str) -> Option<String> {
    let mut current_section: Option<String> = None;
    for raw_line in contents.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current_section = Some(line.trim_matches(['[', ']']).trim().to_string());
            continue;
        }
        if current_section.as_deref() != Some(section) {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        if lhs.trim() == key {
            return Some(rhs.trim().to_string());
        }
    }
    None
}

fn toml_section_string_value(contents: &str, section: &str, key: &str) -> Option<String> {
    let raw = toml_section_scalar_value(contents, section, key)?;
    parse_toml_string(&raw)
}

fn toml_section_bool_value(contents: &str, section: &str, key: &str) -> Option<bool> {
    match toml_section_scalar_value(contents, section, key)?.as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn toml_section_array_values(contents: &str, section: &str, key: &str) -> Option<Vec<String>> {
    let mut current_section: Option<String> = None;
    let mut collecting = false;
    let mut buffer = String::new();
    for raw_line in contents.lines() {
        let line = strip_toml_comment(raw_line);
        let trimmed = line.trim();
        if collecting {
            if let Some((body, _)) = split_closing_bracket(line) {
                buffer.push_str(body);
                return Some(parse_toml_string_list(&buffer));
            }
            buffer.push_str(line);
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = Some(trimmed.trim_matches(['[', ']']).trim().to_string());
            continue;
        }
        if current_section.as_deref() != Some(section) {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        if lhs.trim() != key {
            continue;
        }
        let Some(rest) = rhs.trim().strip_prefix('[') else {
            continue;
        };
        if let Some((body, _)) = split_closing_bracket(rest) {
            return Some(parse_toml_string_list(body));
        }
        buffer.push_str(rest);
        collecting = true;
    }
    if collecting {
        Some(parse_toml_string_list(&buffer))
    } else {
        None
    }
}

fn parse_toml_workspace_members(contents: &str) -> Vec<String> {
    toml_section_array_values(contents, "workspace", "members").unwrap_or_default()
}

fn split_closing_bracket(text: &str) -> Option<(&str, &str)> {
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    for (index, character) in text.char_indices() {
        match character {
            '\\' if in_basic && !escaped => {
                escaped = true;
                continue;
            }
            '"' if !in_literal && !escaped => in_basic = !in_basic,
            '\'' if !in_basic => in_literal = !in_literal,
            ']' if !in_basic && !in_literal => {
                return Some((&text[..index], &text[index + 1..]));
            }
            _ => {}
        }
        escaped = false;
    }
    None
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        match character {
            '\\' if in_basic && !escaped => {
                escaped = true;
                continue;
            }
            '"' if !in_literal && !escaped => in_basic = !in_basic,
            '\'' if !in_basic => in_literal = !in_literal,
            '#' if !in_basic && !in_literal => return &line[..index],
            _ => {}
        }
        escaped = false;
    }
    line
}

fn parse_toml_string(value: &str) -> Option<String> {
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let mut parsed = String::new();
    let mut chars = value[quote.len_utf8()..].chars();
    while let Some(character) = chars.next() {
        if quote == '"' && character == '\\' {
            parsed.push(chars.next()?);
            continue;
        }
        if character == quote {
            return Some(parsed);
        }
        parsed.push(character);
    }
    None
}

fn parse_toml_string_list(body: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut chars = body.chars().peekable();
    while let Some(&character) = chars.peek() {
        if character != '"' && character != '\'' {
            chars.next();
            continue;
        }
        chars.next();
        let quote = character;
        let mut value = String::new();
        while let Some(next) = chars.next() {
            if quote == '"' && next == '\\' {
                if let Some(escaped) = chars.next() {
                    value.push(escaped);
                }
                continue;
            }
            if next == quote {
                break;
            }
            value.push(next);
        }
        values.push(value);
    }
    values
}

fn workspace_member_manifests(workspace_dir: &Path, member: &str) -> Vec<PathBuf> {
    if !member.contains('*') {
        let manifest = workspace_dir.join(member).join("Cargo.toml");
        return if manifest.is_file() {
            vec![manifest]
        } else {
            Vec::new()
        };
    }

    let member_path = Path::new(member);
    let Some(pattern) = member_path.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    let base = workspace_dir.join(member_path.parent().unwrap_or_else(|| Path::new("")));
    let Ok(entries) = fs::read_dir(&base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let manifest = entry.path().join("Cargo.toml");
            (wildcard_matches(pattern, &name) && manifest.is_file()).then_some(manifest)
        })
        .collect()
}

fn wildcard_matches(pattern: &str, candidate: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == candidate;
    }
    let Some(mut rest) = candidate.strip_prefix(parts[0]) else {
        return false;
    };
    for (index, part) in parts[1..].iter().enumerate() {
        if index == parts.len() - 2 {
            return rest.ends_with(part);
        }
        let Some(position) = rest.find(part) else {
            return false;
        };
        rest = &rest[position + part.len()..];
    }
    true
}
