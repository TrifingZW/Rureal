//! 构建身份与 UHT schema 语料。
//!
//! 发布的每个模块都必须携带同一份构建身份（UE target、平台、架构、配置、
//! feature 与 schema），这样 Cargo 消费的 UHT 语料和最终动态库可以互相核对。
//! 这里只做纯数据与文件校验，不启动 Cargo。

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::hash;
use crate::options::StageOptions;

/// 可选的 UHT 语料身份文件名。存在时 `stage` 会在发布前核对它与请求身份。
pub const SCHEMA_IDENTITY_FILE: &str = "RurealSchema.json";

/// 一次构建的显式身份。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildIdentity {
    pub ue_build_id: Option<String>,
    pub platform: String,
    pub arch: String,
    pub target_name: Option<String>,
    pub target_type: Option<String>,
    pub configuration: String,
    pub module: String,
    pub features: Vec<String>,
    pub schema_hash: Option<String>,
    pub profile: String,
    pub target_triple: Option<String>,
}

impl BuildIdentity {
    /// 序列化为稳定字段名的 JSON 对象。
    pub fn to_value(&self) -> Value {
        let mut map = serde_json::Map::new();
        if let Some(value) = &self.ue_build_id {
            map.insert("ueBuildId".to_string(), json!(value));
        }
        map.insert("platform".to_string(), json!(self.platform));
        map.insert("arch".to_string(), json!(self.arch));
        if let Some(value) = &self.target_name {
            map.insert("targetName".to_string(), json!(value));
        }
        if let Some(value) = &self.target_type {
            map.insert("targetType".to_string(), json!(value));
        }
        map.insert("configuration".to_string(), json!(self.configuration));
        map.insert("module".to_string(), json!(self.module));
        map.insert("features".to_string(), json!(self.features));
        if let Some(value) = &self.schema_hash {
            map.insert("schemaHash".to_string(), json!(value));
        }
        map.insert("profile".to_string(), json!(self.profile));
        if let Some(value) = &self.target_triple {
            map.insert("targetTriple".to_string(), json!(value));
        }
        Value::Object(map)
    }
}

/// 一条 UHT 语料分片及其内容哈希。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaShard {
    pub name: String,
    pub hash: String,
}

/// 完整 UHT 语料的清单与聚合哈希。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaInfo {
    pub hash: String,
    pub shards: Vec<SchemaShard>,
}

impl SchemaInfo {
    pub fn to_value(&self) -> Value {
        let shards = self
            .shards
            .iter()
            .map(|shard| json!({ "name": shard.name, "hash": shard.hash }))
            .collect::<Vec<_>>();
        json!({ "hash": self.hash, "shards": shards })
    }
}

/// 根据命令行/环境解析一份显式构建身份。
pub fn resolve(options: &StageOptions, module: &str) -> Result<BuildIdentity, String> {
    let triple = options.target_triple.clone().map(|value| value.trim().to_string());
    let triple = triple.filter(|value| !value.is_empty());

    let platform = match (&options.platform, &triple) {
        (Some(platform), Some(triple)) => {
            let normalized = normalize_platform(platform)?;
            let from_triple = platform_from_triple(triple).ok_or_else(|| {
                format!("cannot determine a UE platform from target triple '{triple}'")
            })?;
            if normalized != from_triple {
                return Err(format!(
                    "--platform {platform} conflicts with --target-triple {triple} ({from_triple})"
                ));
            }
            normalized
        }
        (Some(platform), None) => normalize_platform(platform)?,
        (None, Some(triple)) => platform_from_triple(triple).ok_or_else(|| {
            format!("cannot determine a UE platform from target triple '{triple}'")
        })?,
        (None, None) => host_platform()?,
    };

    let arch = triple.as_deref().map_or_else(|| host_arch().to_string(), arch_from_triple);
    let release = options.release();
    let configuration = options.target_configuration.clone().unwrap_or_else(|| {
        if release {
            "Shipping"
        } else {
            "Development"
        }
        .to_string()
    });
    let target_type =
        options.target_type.clone().or_else(|| options.editor().then(|| "Editor".to_string()));
    let profile = if release {
        "release"
    } else {
        "debug"
    }
    .to_string();
    let features = normalize_features(options.features.as_deref());
    let ue_build_id = options
        .ue_build_id
        .clone()
        .or_else(|| env_non_empty("RUREAL_UE_BUILD_ID"))
        .or_else(|| env_non_empty("UE_BUILD_ID"));

    Ok(BuildIdentity {
        ue_build_id,
        platform,
        arch,
        target_name: options.target_name.clone(),
        target_type,
        configuration,
        module: module.to_string(),
        features,
        schema_hash: None,
        profile,
        target_triple: triple,
    })
}

/// 读取并哈希 `directory` 中所有 `*.rureal.json` 分片。
pub fn collect_schema(directory: &Path) -> Result<SchemaInfo, String> {
    if !directory.is_dir() {
        return Err(format!("UHT reflection corpus not found: {}", directory.display()));
    }

    let mut names = Vec::new();
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    for entry in entries {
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
            names.push(name.to_string());
        }
    }

    names.sort();
    if names.is_empty() {
        return Err(format!(
            "no *.rureal.json shards under {}; build the Unreal target first",
            directory.display()
        ));
    }

    let mut shards = Vec::with_capacity(names.len());
    for name in names {
        let path = directory.join(&name);
        let bytes =
            fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("{}: invalid reflection JSON: {error}", path.display()))?;
        rureal_codegen::check_snapshot_version(&value, &path.display().to_string())?;
        shards.push(SchemaShard {
            name,
            hash: format!("sha256:{}", hash::digest_hex(&bytes)),
        });
    }

    let mut aggregate = String::new();
    for shard in &shards {
        aggregate.push_str(&shard.name);
        aggregate.push('\0');
        aggregate.push_str(&shard.hash);
        aggregate.push('\n');
    }

    Ok(SchemaInfo {
        hash: format!("sha256:{}", hash::digest_hex(aggregate.as_bytes())),
        shards,
    })
}

/// 核对调用方通过 `--schema-hash` 声明的语料哈希。
pub fn verify_schema_hash(expected: &str, actual: &str) -> Result<(), String> {
    let expected = normalize_hash(expected);
    let actual = normalize_hash(actual);
    if expected != actual {
        return Err(format!(
            "schema hash mismatch: --schema-hash declares {expected}, computed {actual}"
        ));
    }
    Ok(())
}

/// 如果语料目录带身份清单，校验请求身份与分片完整性；缺失的文件不会回退。
pub fn verify_corpus_identity(
    directory: &Path,
    requested: &BuildIdentity,
    schema: &SchemaInfo,
) -> Result<(), String> {
    let path = directory.join(SCHEMA_IDENTITY_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };

    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("{}: invalid JSON: {error}", path.display()))?;

    if let Some(identity) = value.get("identity") {
        verify_field(identity, "platform", Some(&requested.platform))?;
        verify_field(identity, "arch", Some(&requested.arch))?;
        verify_field(identity, "configuration", Some(&requested.configuration))?;
        verify_field(identity, "targetName", requested.target_name.as_deref())?;
        verify_field(identity, "targetType", requested.target_type.as_deref())?;
        verify_field(identity, "targetTriple", requested.target_triple.as_deref())?;
        verify_field(identity, "ueBuildId", requested.ue_build_id.as_deref())?;
    }

    if let Some(shards) = value.get("shards").and_then(Value::as_array) {
        let mut expected: BTreeMap<&str, &str> =
            schema.shards.iter().map(|shard| (shard.name.as_str(), shard.hash.as_str())).collect();
        for shard in shards {
            let name = shard
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{}: shard entry missing 'name'", path.display()))?;
            let hash = shard
                .get("hash")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{}: shard '{name}' missing 'hash'", path.display()))?;
            match expected.remove(name) {
                Some(actual) if actual == hash => {}
                Some(actual) => {
                    return Err(format!(
                        "schema shard '{name}' hash mismatch: corpus has {actual}, identity expects {hash}"
                    ));
                }
                None => {
                    return Err(format!(
                        "{}: identity lists '{name}', but the corpus does not contain it",
                        path.display()
                    ));
                }
            }
        }
        if let Some((name, _)) = expected.iter().next() {
            return Err(format!(
                "schema shard '{name}' is present in the corpus but missing from the published identity"
            ));
        }
    }

    Ok(())
}

/// 把平台名规范化为 UE 目录名。
pub fn normalize_platform(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let normalized =
        if trimmed.eq_ignore_ascii_case("win64") || trimmed.eq_ignore_ascii_case("windows") {
            "Win64"
        } else if trimmed.eq_ignore_ascii_case("mac")
            || trimmed.eq_ignore_ascii_case("macos")
            || trimmed.eq_ignore_ascii_case("osx")
        {
            "Mac"
        } else if trimmed.eq_ignore_ascii_case("linux") {
            "Linux"
        } else {
            return Err(format!("unsupported platform '{value}'; expected Win64, Mac or Linux"));
        };
    Ok(normalized.to_string())
}

/// 从 Rust target triple 推导 UE 平台。
pub fn platform_from_triple(triple: &str) -> Option<String> {
    let lower = triple.to_ascii_lowercase();
    if lower.contains("windows") || lower.contains("msvc") || lower.contains("mingw") {
        Some("Win64".to_string())
    } else if lower.contains("darwin") || lower.contains("apple") {
        Some("Mac".to_string())
    } else if lower.contains("linux") {
        Some("Linux".to_string())
    } else {
        None
    }
}

/// 从 Rust target triple 推导架构名。
pub fn arch_from_triple(triple: &str) -> String {
    match triple.split('-').next().unwrap_or(triple) {
        "x86_64" | "amd64" => "x86_64".to_string(),
        "aarch64" | "arm64" => "arm64".to_string(),
        "i686" | "i586" | "x86" => "x86".to_string(),
        other => other.to_string(),
    }
}

/// 当前宿主对应的 UE 平台。
///
/// Windows 宿主既可能是 x86_64 也可能是 arm64；两者都使用 UE 的 Win64 平台，
/// 目标架构由 [`host_arch`] 或 `--target-triple` 决定，不能在这里写死 x86_64。
pub fn host_platform() -> Result<String, String> {
    if cfg!(target_os = "windows") {
        Ok("Win64".to_string())
    } else if cfg!(target_os = "macos") {
        Ok("Mac".to_string())
    } else if cfg!(target_os = "linux") {
        Ok("Linux".to_string())
    } else {
        Err("unsupported host platform".to_string())
    }
}

/// 当前宿主架构名。
pub fn host_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "unknown"
    }
}

/// 规范化逗号分隔的 feature 列表。
pub fn normalize_features(features: Option<&str>) -> Vec<String> {
    let mut values = features
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    values.sort();
    values.dedup();
    values
}

fn verify_field(identity: &Value, key: &str, requested: Option<&str>) -> Result<(), String> {
    let (Some(expected), Some(actual)) = (requested, identity.get(key).and_then(Value::as_str))
    else {
        return Ok(());
    };
    if expected != actual {
        return Err(format!(
            "schema identity mismatch for {key}: corpus has '{actual}', build requested '{expected}'"
        ));
    }
    Ok(())
}

fn normalize_hash(value: &str) -> String {
    let lowered = value.trim().to_ascii_lowercase();
    lowered.strip_prefix("sha256:").map_or_else(|| lowered.clone(), str::to_string)
}

fn env_non_empty(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}
