//! Strict reader for the module ownership manifest (`RurealModules.json`).
//!
//! The exporter publishes this file alongside `RurealSchema.json`. It records
//! every UHT module in the session (including empty modules), its packages and
//! its shard digest so consumers can verify module ownership and coverage
//! without scanning source trees or deriving modules from shard file names.

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;

use crate::model::{ModuleDeclaration, ModuleManifest, ModuleType};
use crate::validate::IrDiagnostic;
use crate::{IR_VERSION, SCHEMA_VERSION, check_version_envelope};

/// Parse and validate a module ownership manifest.
pub fn parse_module_manifest(
    source: &str,
    json: &str,
) -> Result<ModuleManifest, Vec<IrDiagnostic>> {
    let value: Value = serde_json::from_str(json).map_err(|error| {
        vec![IrDiagnostic::error("parse_invalid_json", format!("{source}: {error}"))]
    })?;
    check_version_envelope(&value, source)?;
    let manifest: ModuleManifest = serde_json::from_value(value).map_err(|error| {
        vec![IrDiagnostic::error("parse_invalid_module_manifest", format!("{source}: {error}"))]
    })?;
    validate_module_manifest(&manifest, source)?;
    Ok(manifest)
}

/// Validate module declarations, package ownership and shard references.
pub fn validate_module_manifest(
    manifest: &ModuleManifest,
    source: &str,
) -> Result<(), Vec<IrDiagnostic>> {
    let mut diagnostics = Vec::new();
    if manifest.schema_version != SCHEMA_VERSION || manifest.ir_version != IR_VERSION {
        diagnostics.push(IrDiagnostic::error(
            "incompatible_version",
            format!(
                "{source}: incompatible module manifest (expected schemaVersion \
                 {SCHEMA_VERSION}, irVersion {IR_VERSION}; got schemaVersion {}, irVersion {}). \
                 Rebuild the Unreal target with the current RurealGlue exporter and regenerate \
                 the bindings.",
                manifest.schema_version, manifest.ir_version
            ),
        ));
        return Err(diagnostics);
    }
    if manifest.exporter_version.trim().is_empty() {
        diagnostics.push(IrDiagnostic::error(
            "invalid_module_manifest",
            format!("{source}: exporterVersion must not be empty"),
        ));
    }
    for (field, value) in [
        ("version", manifest.identity.version.as_str()),
        ("target", manifest.identity.target.as_str()),
        ("targetType", manifest.identity.target_type.as_str()),
        ("configuration", manifest.identity.configuration.as_str()),
        ("platform", manifest.identity.platform.as_str()),
        ("architecture", manifest.identity.architecture.as_str()),
    ] {
        if value.trim().is_empty() {
            diagnostics.push(IrDiagnostic::error(
                "invalid_module_manifest",
                format!("{source}: identity.{field} must not be empty"),
            ));
        }
    }
    if manifest.modules.is_empty() {
        diagnostics.push(IrDiagnostic::error(
            "invalid_module_manifest",
            format!("{source}: module manifest must list at least one UHT module"),
        ));
    }

    let mut names = HashSet::new();
    let mut shards = HashSet::new();
    let mut package_owners: BTreeMap<String, String> = BTreeMap::new();
    for module in &manifest.modules {
        validate_module_declaration(
            module,
            source,
            &mut names,
            &mut shards,
            &mut package_owners,
            &mut diagnostics,
        );
    }

    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

fn validate_module_declaration(
    module: &ModuleDeclaration,
    source: &str,
    names: &mut HashSet<String>,
    shards: &mut HashSet<String>,
    package_owners: &mut BTreeMap<String, String>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    let name = module.name.trim();
    if name.is_empty() || module.name != name {
        diagnostics.push(IrDiagnostic::error(
            "invalid_module_declaration",
            format!("{source}: module name '{}' must be non-empty without padding", module.name),
        ));
    }
    if !names.insert(module.name.to_ascii_lowercase()) {
        diagnostics.push(IrDiagnostic::error(
            "duplicate_module_declaration",
            format!("{source}: duplicate UHT module '{}'", module.name),
        ));
    }
    if module.module_type == ModuleType::Program && module.is_part_of_engine {
        // Program modules are not engine reflection modules; keep the flag
        // explicit rather than silently accepting contradictory ownership.
        diagnostics.push(IrDiagnostic::error(
            "invalid_module_declaration",
            format!(
                "{source}: module '{}' is a Program module and cannot claim isPartOfEngine",
                module.name
            ),
        ));
    }
    if !module.shard.ends_with(".rureal.json")
        || module.shard == ".rureal.json"
        || module.shard.contains("..")
        || module.shard.chars().any(|character| {
            character.is_control()
                || matches!(character, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*')
        })
    {
        diagnostics.push(IrDiagnostic::error(
            "invalid_module_declaration",
            format!(
                "{source}: module '{}' shard '{}' must be a plain *.rureal.json file name",
                module.name, module.shard
            ),
        ));
    }
    if !shards.insert(module.shard.to_ascii_lowercase()) {
        diagnostics.push(IrDiagnostic::error(
            "duplicate_module_declaration",
            format!("{source}: shard '{}' is claimed by more than one module", module.shard),
        ));
    }
    if !is_sha256(&module.hash) {
        diagnostics.push(IrDiagnostic::error(
            "invalid_module_declaration",
            format!(
                "{source}: module '{}' shard hash '{}' is not a sha256 digest",
                module.name, module.hash
            ),
        ));
    }
    // Empty modules may still own packages with no reflected declarations;
    // the empty flag is verified against the shard contents by the reader.
    let mut packages = HashSet::new();
    for package in &module.packages {
        if package.trim().is_empty() || package != package.trim() {
            diagnostics.push(IrDiagnostic::error(
                "invalid_module_declaration",
                format!("{source}: module '{}' lists an empty package name", module.name),
            ));
            continue;
        }
        if !packages.insert(package.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::error(
                "invalid_module_declaration",
                format!("{source}: module '{}' repeats package '{}'", module.name, package),
            ));
        }
        if let Some(owner) =
            package_owners.insert(package.to_ascii_lowercase(), module.name.clone())
        {
            diagnostics.push(IrDiagnostic::error(
                "duplicate_package_owner",
                format!(
                    "{source}: package '{}' is listed by both module '{}' and module '{}'",
                    package, owner, module.name
                ),
            ));
        }
    }
}

fn is_sha256(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}
