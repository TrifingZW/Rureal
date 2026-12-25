//! Strict reader for a published UHT reflection corpus.
//!
//! The exporter publishes `RurealSchema.json` last under its export lock. Every
//! consumer must validate the manifest, the listed shard hashes and the common
//! engine identity before reading shard contents. Missing, corrupt or mixed
//! snapshots are rejected instead of being partially consumed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::snapshot::check_snapshot_version;
use rureal_ir::{
    IR_VERSION, MODULE_MANIFEST_FILE, ModuleManifest, SCHEMA_VERSION, bytes_fingerprint,
    parse_module_manifest,
};

/// Name of the published snapshot manifest.
pub const SCHEMA_IDENTITY_FILE: &str = "RurealSchema.json";

/// Engine and target identity shared by every shard in a corpus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusIdentity {
    pub version: String,
    pub target: String,
    pub target_type: String,
    pub configuration: String,
    pub platform: String,
    pub architecture: String,
}

impl CorpusIdentity {
    fn from_value(value: &Value, source: &str) -> Result<Self, String> {
        let object =
            value.as_object().ok_or_else(|| format!("{source}: identity must be a JSON object"))?;
        let field = |name: &str| -> Result<String, String> {
            let value = object
                .get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{source}: identity is missing '{name}'"))?;
            Ok(value.to_string())
        };
        Ok(Self {
            version: field("version")?,
            target: field("target")?,
            target_type: field("targetType")?,
            configuration: field("configuration")?,
            platform: field("platform")?,
            architecture: field("architecture")?,
        })
    }

    /// Validate the identity carried by one shard against the corpus identity.
    pub fn verify_engine(&self, engine: &Value, source: &str) -> Result<(), String> {
        let object = engine
            .as_object()
            .ok_or_else(|| format!("{source}: engine identity must be a JSON object"))?;
        let field = |name: &str| -> Result<String, String> {
            let value = object
                .get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{source}: engine identity is missing '{name}'"))?;
            Ok(value.to_string())
        };
        let checks = [
            ("version", self.version.as_str(), field("version")?),
            ("target", self.target.as_str(), field("target")?),
            ("targetType", self.target_type.as_str(), field("targetType")?),
            ("configuration", self.configuration.as_str(), field("configuration")?),
            ("platform", self.platform.as_str(), field("platform")?),
            ("architecture", self.architecture.as_str(), field("architecture")?),
        ];
        for (name, expected, actual) in checks {
            let matches = if name == "architecture" {
                normalize_arch(&actual) == normalize_arch(expected)
            } else {
                expected == actual
            };
            if !matches {
                return Err(format!(
                    "{source}: mixed reflection snapshot identity for '{name}': corpus has \
                     '{expected}', shard has '{actual}'; rebuild the Unreal target with the \
                     current RurealGlue exporter"
                ));
            }
        }
        Ok(())
    }
}

/// One shard listed by the published manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusShardRecord {
    pub name: String,
    pub hash: String,
}

/// Parsed `RurealSchema.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusManifest {
    pub schema_version: u64,
    pub ir_version: u64,
    pub exporter_version: String,
    pub identity: CorpusIdentity,
    pub hash: String,
    pub shards: Vec<CorpusShardRecord>,
}

/// Validated shard bytes read from disk.
#[derive(Clone, Debug)]
pub struct ValidatedShard {
    pub name: String,
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// Complete corpus that passed manifest, hash and identity checks.
#[derive(Clone, Debug)]
pub struct ValidatedCorpus {
    pub manifest: CorpusManifest,
    pub module_manifest: ModuleManifest,
    pub shards: Vec<ValidatedShard>,
}

/// Read and validate the published manifest without reading shard contents.
pub fn read_corpus_manifest(directory: &Path) -> Result<CorpusManifest, String> {
    let path = directory.join(SCHEMA_IDENTITY_FILE);
    let text = fs::read_to_string(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!(
                "missing reflection snapshot manifest {}; rebuild the Unreal target with the \
                 current RurealGlue exporter",
                path.display()
            )
        } else {
            format!("cannot read {}: {error}", path.display())
        }
    })?;
    let source = path.display().to_string();
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("{source}: invalid JSON: {error}"))?;
    let object =
        value.as_object().ok_or_else(|| format!("{source}: manifest must be a JSON object"))?;

    let schema_version = object
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{source}: missing 'schemaVersion'"))?;
    let ir_version = object
        .get("irVersion")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{source}: missing 'irVersion'"))?;
    if schema_version != SCHEMA_VERSION || ir_version != IR_VERSION {
        return Err(format!(
            "{source}: [incompatible_version] incompatible reflection snapshot (expected \
             schemaVersion {SCHEMA_VERSION}, irVersion {IR_VERSION}; got schemaVersion \
             {schema_version}, irVersion {ir_version}). Rebuild the Unreal target with the \
             current RurealGlue exporter and regenerate the bindings."
        ));
    }

    let exporter_version = object
        .get("exporterVersion")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{source}: missing 'exporterVersion'"))?
        .to_string();

    let identity_value = object
        .get("identity")
        .ok_or_else(|| format!("{source}: missing 'identity'; rebuild the Unreal target"))?;
    let identity = CorpusIdentity::from_value(identity_value, &source)?;

    let hash = object
        .get("hash")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{source}: missing 'hash'"))?
        .to_string();
    validate_sha256(&hash, &format!("{source}: hash"))?;

    let shard_values = object
        .get("shards")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{source}: missing 'shards'"))?;
    let mut shards = Vec::with_capacity(shard_values.len());
    let mut names = BTreeSet::new();
    for shard in shard_values {
        let name = shard
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{source}: shard entry missing 'name'"))?
            .to_string();
        if name == "."
            || name == ".."
            || name == ".rureal.json"
            || !name.ends_with(".rureal.json")
            || name.contains("..")
            || name.chars().any(|character| {
                character.is_control()
                    || matches!(character, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*')
            })
        {
            return Err(format!("{source}: invalid shard name '{name}'"));
        }
        if !names.insert(name.clone()) {
            return Err(format!("{source}: duplicate shard entry '{name}'"));
        }
        let shard_hash = shard
            .get("hash")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{source}: shard '{name}' missing 'hash'"))?
            .to_string();
        validate_sha256(&shard_hash, &format!("{source}: shard '{name}' hash"))?;
        shards.push(CorpusShardRecord {
            name,
            hash: shard_hash,
        });
    }
    shards.sort_by(|left, right| left.name.cmp(&right.name));

    let expected_hash = aggregate_shard_hash(&shards);
    if !hash.eq_ignore_ascii_case(&expected_hash) {
        return Err(format!(
            "{source}: manifest hash {hash} does not match computed aggregate {expected_hash}; \
             the snapshot is incomplete or mixed"
        ));
    }

    Ok(CorpusManifest {
        schema_version,
        ir_version,
        exporter_version,
        identity,
        hash,
        shards,
    })
}

/// Validate the manifest, every listed shard and the common identity.
pub fn validate_corpus(directory: &Path) -> Result<ValidatedCorpus, String> {
    if !directory.is_dir() {
        return Err(format!(
            "UHT reflection corpus not found: {}; build the Unreal target first",
            directory.display()
        ));
    }
    let manifest = read_corpus_manifest(directory)?;
    let manifest_source = directory.join(SCHEMA_IDENTITY_FILE).display().to_string();

    let mut present = BTreeSet::new();
    for entry in fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
    {
        let entry =
            entry.map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.ends_with(".rureal.json") {
            present.insert(name.to_string());
        }
    }

    let listed: BTreeSet<String> = manifest.shards.iter().map(|shard| shard.name.clone()).collect();
    if let Some(extra) = present.difference(&listed).next() {
        return Err(format!(
            "{manifest_source}: shard '{extra}' is present in the corpus but missing from the \
             published identity"
        ));
    }

    let module_manifest = read_module_manifest(directory, &manifest)?;
    let modules_by_shard: BTreeMap<&str, &rureal_ir::ModuleDeclaration> =
        module_manifest.modules.iter().map(|module| (module.shard.as_str(), module)).collect();

    let mut shards = Vec::with_capacity(manifest.shards.len());
    for record in &manifest.shards {
        let path = directory.join(&record.name);
        let bytes = fs::read(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "{manifest_source}: shard '{}' listed by the manifest is missing",
                    record.name
                )
            } else {
                format!("cannot read {}: {error}", path.display())
            }
        })?;
        let actual = bytes_fingerprint(&bytes);
        if !actual.eq_ignore_ascii_case(&record.hash) {
            return Err(format!(
                "schema shard '{}' hash mismatch: corpus has {actual}, identity expects {}",
                record.name, record.hash
            ));
        }
        let source = path.display().to_string();
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("{source}: invalid reflection JSON: {error}"))?;
        check_snapshot_version(&value, &source)?;
        let engine =
            value.get("engine").ok_or_else(|| format!("{source}: missing 'engine' identity"))?;
        manifest.identity.verify_engine(engine, &source)?;
        let module = modules_by_shard.get(record.name.as_str()).ok_or_else(|| {
            format!(
                "{source}: shard '{}' has no module record in {}",
                record.name, MODULE_MANIFEST_FILE
            )
        })?;
        verify_shard_module(&source, &value, module)?;
        shards.push(ValidatedShard {
            name: record.name.clone(),
            path,
            bytes,
        });
    }

    Ok(ValidatedCorpus {
        manifest,
        module_manifest,
        shards,
    })
}

fn read_module_manifest(
    directory: &Path,
    manifest: &CorpusManifest,
) -> Result<ModuleManifest, String> {
    let path = directory.join(MODULE_MANIFEST_FILE);
    let text = fs::read_to_string(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!(
                "missing module manifest {}; rebuild the Unreal target with the current \
                 RurealGlue exporter",
                path.display()
            )
        } else {
            format!("cannot read {}: {error}", path.display())
        }
    })?;
    let source = path.display().to_string();
    let module_manifest = parse_module_manifest(&source, &text).map_err(|diagnostics| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                let mut line = format!("{source}: [{}]", diagnostic.code);
                if let Some(key) = &diagnostic.type_key {
                    line.push(' ');
                    line.push_str(&key.path);
                }
                line.push_str(": ");
                line.push_str(&diagnostic.message);
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    if module_manifest.identity.version != manifest.identity.version
        || module_manifest.identity.target != manifest.identity.target
        || module_manifest.identity.target_type != manifest.identity.target_type
        || module_manifest.identity.configuration != manifest.identity.configuration
        || module_manifest.identity.platform != manifest.identity.platform
        || module_manifest.identity.architecture != manifest.identity.architecture
    {
        return Err(format!(
            "{source}: [mixed_module_manifest] module manifest identity does not match the \
             reflection schema identity"
        ));
    }
    let shards: BTreeMap<&str, &str> =
        manifest.shards.iter().map(|shard| (shard.name.as_str(), shard.hash.as_str())).collect();
    let module_shards: BTreeMap<&str, &str> = module_manifest
        .modules
        .iter()
        .map(|module| (module.shard.as_str(), module.hash.as_str()))
        .collect();
    if shards.len() != module_shards.len() {
        return Err(format!(
            "{source}: [module_coverage_mismatch] manifest lists {} module shards but schema lists {} shards",
            module_shards.len(),
            shards.len()
        ));
    }
    for (name, hash) in &module_shards {
        match shards.get(name) {
            Some(schema_hash) if schema_hash.eq_ignore_ascii_case(hash) => {}
            Some(schema_hash) => {
                return Err(format!(
                    "{source}: [module_shard_hash_mismatch] module shard '{name}' hash {hash} \
                     does not match schema hash {schema_hash}"
                ));
            }
            None => {
                return Err(format!(
                    "{source}: [module_coverage_mismatch] module shard '{name}' is missing from the \
                     reflection schema shard list"
                ));
            }
        }
    }
    Ok(module_manifest)
}

fn verify_shard_module(
    source: &str,
    value: &Value,
    module: &rureal_ir::ModuleDeclaration,
) -> Result<(), String> {
    let engine_module = value
        .get("engine")
        .and_then(|engine| engine.get("module"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if engine_module != module.name {
        return Err(format!(
            "{source}: [module_ownership_mismatch] shard engine.module '{engine_module}' does not \
             match module manifest record '{}'",
            module.name
        ));
    }
    let types = value
        .get("types")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{source}: missing 'types' array"))?;
    if module.empty != types.is_empty() {
        return Err(format!(
            "{source}: [module_empty_mismatch] module '{}' declares empty={} but shard has {} \
             declaration(s)",
            module.name,
            module.empty,
            types.len()
        ));
    }
    let packages: BTreeSet<&str> = module.packages.iter().map(String::as_str).collect();
    for declaration in types {
        let Some(package) = declaration.get("package").and_then(Value::as_str) else {
            return Err(format!(
                "{source}: [module_ownership_mismatch] declaration in module '{}' has no package",
                module.name
            ));
        };
        if !packages.contains(package) {
            return Err(format!(
                "{source}: [module_ownership_mismatch] declaration package '{package}' is not owned \
                 by module '{}'",
                module.name
            ));
        }
    }
    Ok(())
}

fn aggregate_shard_hash(shards: &[CorpusShardRecord]) -> String {
    let mut ordered: Vec<&CorpusShardRecord> = shards.iter().collect();
    ordered.sort_by(|left, right| left.name.cmp(&right.name));
    let mut aggregate = String::new();
    for shard in ordered {
        aggregate.push_str(&shard.name);
        aggregate.push('\0');
        aggregate.push_str(&shard.hash);
        aggregate.push('\n');
    }
    bytes_fingerprint(aggregate.as_bytes())
}

fn validate_sha256(value: &str, context: &str) -> Result<(), String> {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return Err(format!("{context} must be a sha256 digest: {value}"));
    };
    if hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("{context} must be a sha256 digest: {value}"));
    }
    Ok(())
}

fn normalize_arch(value: &str) -> &str {
    match value.to_ascii_lowercase().as_str() {
        "x64" | "x86_64" | "amd64" => "x64",
        "arm64" | "aarch64" => "arm64",
        _ => value,
    }
}
