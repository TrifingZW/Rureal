//! `check` 命令：对脚本 crate 做离线静态诊断。
//!
//! 该命令不替代 rustc，只检查 Rureal 宏层面的常见错误：反射名称前缀、重复
//! 注册、`with_validation` 伙伴方法、`custom_replication` 回调以及不支持的
//! 映射键。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::project::find_project_root;

struct Finding {
    file: PathBuf,
    line: usize,
    message: String,
}

struct Attribute {
    kind: &'static str,
    name: Option<String>,
    line: usize,
    has_validation: bool,
    custom_replication: bool,
}

pub(crate) fn check(arguments: Vec<String>) -> Result<(), String> {
    let project_root = parse_project(arguments)
        .or_else(find_project_root)
        .ok_or_else(|| "cannot locate a project root; pass --project <path>".to_string())?;

    let mut files = Vec::new();
    collect_script_files(&project_root.join("Rust"), &mut files)?;
    collect_plugin_files(&project_root.join("Plugins"), &mut files)?;
    files.sort();

    let mut names: BTreeMap<String, Vec<(PathBuf, usize)>> = BTreeMap::new();
    let mut findings = Vec::new();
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

        scanned += 1;
        let attributes = parse_attributes(file, &text, &mut findings);
        for attribute in attributes {
            if let Some(name) = &attribute.name {
                validate_prefix(file, attribute.line, attribute.kind, name, &mut findings);
                names.entry(name.clone()).or_default().push((file.clone(), attribute.line));
            }

            if attribute.has_validation {
                validate_validation_partner(file, &text, attribute.line, &mut findings);
            }
            if attribute.custom_replication {
                validate_custom_replication(file, &text, attribute.line, &mut findings);
            }
        }

        check_map_keys(file, &text, &mut findings);
    }

    for (name, locations) in &names {
        if locations.len() > 1 {
            let listing = locations
                .iter()
                .map(|(file, line)| format!("{}:{line}", display_relative(file, &project_root)))
                .collect::<Vec<_>>()
                .join(", ");
            findings.push(Finding {
                file: locations[1].0.clone(),
                line: locations[1].1,
                message: format!("duplicate reflection name '{name}' ({listing})"),
            });
        }
    }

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

fn parse_attributes(file: &Path, text: &str, findings: &mut Vec<Finding>) -> Vec<Attribute> {
    let lines: Vec<&str> = text.lines().collect();
    let mut attributes = Vec::new();
    let mut index = 0;

    while index < lines.len() {
        let trimmed = lines[index].trim();
        let Some((kind, has_validation, custom_replication)) = classify_attribute(trimmed) else {
            index += 1;
            continue;
        };

        let start = index;
        let mut collected = String::from(trimmed);
        while !collected.contains(")]") && index + 1 < lines.len() && index - start < 32 {
            index += 1;
            collected.push(' ');
            collected.push_str(lines[index].trim());
        }

        let name = extract_name(&collected).or_else(|| find_struct_name(&lines, index + 1));
        if name.is_none() {
            findings.push(Finding {
                file: file.to_path_buf(),
                line: start + 1,
                message: format!(
                    "#[{kind}] attribute has no name and no following struct/trait/enum"
                ),
            });
        }

        attributes.push(Attribute {
            kind,
            name,
            line: start + 1,
            has_validation,
            custom_replication,
        });
        index += 1;
    }

    attributes
}

fn classify_attribute(trimmed: &str) -> Option<(&'static str, bool, bool)> {
    for kind in ["uclass", "uenum", "ustruct", "uinterface", "udelegate"] {
        let needle = format!("#[{kind}");
        if trimmed.starts_with(&needle) {
            let has_validation =
                trimmed.contains("with_validation") || trimmed.contains("validate");
            let custom_replication = kind == "uclass" && trimmed.contains("custom_replication");
            return Some((kind, has_validation, custom_replication));
        }
    }
    None
}

fn extract_name(attribute: &str) -> Option<String> {
    let start = attribute.find("name")?;
    let rest = &attribute[start..];
    let equals = rest.find('=')?;
    let quote_start = rest[equals + 1..].find('"')? + equals + 1;
    let quote_end = rest[quote_start + 1..].find('"')? + quote_start + 1;
    Some(rest[quote_start + 1..quote_end].to_string())
}

fn find_struct_name(lines: &[&str], start: usize) -> Option<String> {
    let end = (start + 8).min(lines.len());
    for line in &lines[start..end] {
        for keyword in ["struct ", "enum ", "trait "] {
            if let Some(position) = line.find(keyword) {
                let rest = &line[position + keyword.len()..];
                let name: String = rest
                    .trim_start()
                    .chars()
                    .take_while(|character| character.is_alphanumeric() || *character == '_')
                    .collect();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn validate_prefix(file: &Path, line: usize, kind: &str, name: &str, findings: &mut Vec<Finding>) {
    let expected = match kind {
        "uclass" => Some(('A', 'U')),
        "uenum" => Some(('E', 'E')),
        "ustruct" | "udelegate" => Some(('F', 'F')),
        "uinterface" => Some(('I', 'I')),
        _ => None,
    };

    let Some((first, second)) = expected else {
        return;
    };
    let prefix = name.chars().next().unwrap_or('\0');
    if name.len() <= 1 || (prefix != first && prefix != second) {
        let suffix = if first == second {
            String::new()
        } else {
            format!(" or '{second}'")
        };
        findings.push(Finding {
            file: file.to_path_buf(),
            line,
            message: format!("#[{kind}] name '{name}' must start with '{first}'{suffix}"),
        });
    }
}

fn validate_validation_partner(file: &Path, text: &str, line: usize, findings: &mut Vec<Finding>) {
    let lines: Vec<&str> = text.lines().collect();
    let end = find_impl_end(&lines, line.saturating_sub(1));
    let mut functions = Vec::new();
    for candidate in &lines[line..end] {
        if let Some(name) = function_name(candidate) {
            functions.push(name);
        }
    }

    let missing: Vec<String> = functions
        .iter()
        .filter(|name| !name.starts_with("validate_"))
        .filter(|name| !functions.iter().any(|candidate| candidate == &format!("validate_{name}")))
        .cloned()
        .collect();

    if missing.is_empty() && functions.iter().any(|name| name.starts_with("validate_")) {
        return;
    }

    findings.push(Finding {
        file: file.to_path_buf(),
        line,
        message: format!(
            "with_validation impl is missing companion method(s): {}",
            if missing.is_empty() {
                "validate_<method>".to_string()
            } else {
                missing.join(", ")
            }
        ),
    });
}

fn validate_custom_replication(file: &Path, text: &str, line: usize, findings: &mut Vec<Finding>) {
    if text.contains("fn custom_replication_state") {
        return;
    }

    findings.push(Finding {
        file: file.to_path_buf(),
        line,
        message:
            "custom_replication requires an inherent fn custom_replication_state(&self) -> u32"
                .to_string(),
    });
}

fn find_impl_end(lines: &[&str], start: usize) -> usize {
    let end = (start + 400).min(lines.len());
    let mut index = start;
    while index < end {
        if lines[index].trim() == "}" {
            return index;
        }
        index += 1;
    }
    end
}

fn function_name(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.contains("fn ") || trimmed.starts_with("//") {
        return None;
    }
    let position = trimmed.find("fn ")?;
    let rest = &trimmed[position + 3..];
    let name: String = rest
        .trim_start()
        .chars()
        .take_while(|character| character.is_alphanumeric() || *character == '_')
        .collect();
    (!name.is_empty()).then_some(name)
}

fn check_map_keys(file: &Path, text: &str, findings: &mut Vec<Finding>) {
    for (index, line) in text.lines().enumerate() {
        if line.contains("RsMap<Option<") {
            findings.push(Finding {
                file: file.to_path_buf(),
                line: index + 1,
                message:
                    "RsMap keys cannot be Option<T>; use a scalar, string, object or class key"
                        .to_string(),
            });
        }
    }
}

fn display_relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}
