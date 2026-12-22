//! Strict parser for the shared `type_capabilities.inl` manifest.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityDefinition {
    pub name: String,
    pub bit: u32,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeCapabilityManifest {
    pub capabilities: Vec<CapabilityDefinition>,
    pub memberships: BTreeMap<String, Vec<String>>,
}

/// Parse capability bit definitions and per-kind membership rows.
pub fn parse(source: &str) -> Result<TypeCapabilityManifest, String> {
    let mut capabilities = Vec::new();
    let mut capability_by_name = BTreeSet::new();
    let mut capability_by_bit = BTreeMap::new();
    let mut memberships = BTreeMap::new();

    for (index, raw) in source.lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("RUREAL_TYPE_CAPABILITY(") {
            let inner = rest.strip_suffix(')').ok_or_else(|| {
                format!("line {line_number}: missing ')' in type capability row: {line}")
            })?;
            let fields: Vec<_> = inner.split(',').map(str::trim).collect();
            let [name, bit, label] = fields.as_slice() else {
                return Err(format!(
                    "line {line_number}: expected 3 type capability fields: {line}"
                ));
            };
            validate_identifier(name, line_number)?;
            let bit = bit
                .parse::<u32>()
                .map_err(|_| format!("line {line_number}: invalid type capability bit: {line}"))?;
            if bit == 0 {
                return Err(format!("line {line_number}: type capability bit index 0 is reserved"));
            }
            if bit >= u16::BITS {
                return Err(format!(
                    "line {line_number}: type capability bit {bit} must be below {}",
                    u16::BITS
                ));
            }
            validate_label(label, line_number)?;
            if !capability_by_name.insert((*name).to_string()) {
                return Err(format!("line {line_number}: duplicate type capability name '{name}'"));
            }
            if let Some(other) = capability_by_bit.insert(bit, (*name).to_string()) {
                return Err(format!(
                    "line {line_number}: type capability bit {bit} is shared by '{other}' and '{name}'"
                ));
            }
            capabilities.push(CapabilityDefinition {
                name: (*name).to_string(),
                bit,
                label: (*label).to_string(),
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("RUREAL_TYPE_CAPABILITIES(") {
            let inner = rest.strip_suffix(')').ok_or_else(|| {
                format!("line {line_number}: missing ')' in type capability kind row: {line}")
            })?;
            let (kind, expression) = inner.split_once(',').ok_or_else(|| {
                format!("line {line_number}: expected kind and capability list: {line}")
            })?;
            let kind = kind.trim();
            let expression = expression.trim();
            validate_identifier(kind, line_number)?;
            if memberships.contains_key(kind) {
                return Err(format!("line {line_number}: duplicate type capability kind '{kind}'"));
            }
            let mut names = Vec::new();
            if expression != "0" {
                for name in expression.split('|').map(str::trim) {
                    if name.is_empty() {
                        return Err(format!(
                            "line {line_number}: empty type capability name for kind '{kind}'"
                        ));
                    }
                    validate_identifier(name, line_number)?;
                    if names.iter().any(|existing| existing == name) {
                        return Err(format!(
                            "line {line_number}: repeated type capability '{name}' for kind '{kind}'"
                        ));
                    }
                    names.push(name.to_string());
                }
            }
            memberships.insert(kind.to_string(), names);
            continue;
        }
        return Err(format!("line {line_number}: invalid type capability row: {line}"));
    }

    for (kind, names) in &memberships {
        for name in names {
            if !capability_by_name.contains(name) {
                return Err(format!(
                    "type capability kind '{kind}' references undefined capability '{name}'"
                ));
            }
        }
    }

    Ok(TypeCapabilityManifest {
        capabilities,
        memberships,
    })
}

/// Check that the manifest is a one-to-one match with the wired script type kinds.
pub fn validate_kinds(manifest: &TypeCapabilityManifest, kinds: &[String]) -> Result<(), String> {
    let expected: BTreeSet<&str> = kinds.iter().map(String::as_str).collect();
    let actual: BTreeSet<&str> = manifest.memberships.keys().map(String::as_str).collect();
    if let Some(missing) = expected.difference(&actual).next() {
        return Err(format!("missing type capability entry for kind '{missing}'"));
    }
    if let Some(extra) = actual.difference(&expected).next() {
        return Err(format!("type capability entry for unknown kind '{extra}'"));
    }
    Ok(())
}

/// Compute the capability bitmask for every kind in the manifest.
pub fn masks(manifest: &TypeCapabilityManifest) -> BTreeMap<String, u16> {
    let bits: BTreeMap<&str, u32> = manifest
        .capabilities
        .iter()
        .map(|capability| (capability.name.as_str(), capability.bit))
        .collect();
    manifest
        .memberships
        .iter()
        .map(|(kind, names)| {
            let mask = names.iter().fold(0u16, |mask, name| {
                let bit = bits.get(name.as_str()).copied().expect("validated capability reference");
                mask | (1u16 << bit)
            });
            (kind.clone(), mask)
        })
        .collect()
}

fn validate_identifier(value: &str, line_number: usize) -> Result<(), String> {
    let mut chars = value.chars();
    match chars.next() {
        Some(first)
            if first.is_ascii_alphabetic()
                && chars.all(|character| character.is_ascii_alphanumeric() || character == '_') =>
        {
            Ok(())
        }
        _ => Err(format!("line {line_number}: invalid identifier '{value}'")),
    }
}

fn validate_label(label: &str, line_number: usize) -> Result<(), String> {
    if label.len() < 2 || !label.starts_with('"') || !label.ends_with('"') {
        return Err(format!("line {line_number}: type capability label must be quoted: {label}"));
    }
    Ok(())
}
