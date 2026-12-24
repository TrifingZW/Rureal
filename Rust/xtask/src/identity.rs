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
    /// UE 5.8 的架构名用于 Intermediate 和 UBT 收据，不是 Rust triple 的前缀。
    pub fn ue_arch(&self) -> &str {
        match self.arch.as_str() {
            "x86_64" => "x64",
            other => other,
        }
    }

    /// 与 RsPaths 和发布矩阵一致；保留已有 Win64/x64 部署根。
    pub fn runtime_relative(&self) -> String {
        let mut path = format!("Binaries/Rust/{}", self.platform);
        if self.arch == "arm64" && matches!(self.platform.as_str(), "Win64" | "Mac") {
            path.push_str("/arm64");
        }
        path
    }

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
    let triple = options.target_triple.as_deref();
    let explicit_platform = options.platform.as_deref().map(normalize_platform).transpose()?;
    let explicit_arch = options.architecture.as_deref().map(normalize_arch).transpose()?;
    let (platform, arch, triple) = if let Some(triple) = triple {
        let &(platform, arch, triple) = TARGETS
            .iter()
            .find(|entry| entry.2 == triple)
            .ok_or_else(|| format!("unsupported UE Rust target triple '{triple}'"))?;
        if explicit_platform.as_deref().is_some_and(|value| value != platform)
            || explicit_arch.is_some_and(|value| value != arch)
        {
            return Err(format!(
                "--target-triple {triple} conflicts with requested platform/architecture; expected {platform}/{arch}"
            ));
        }
        (platform.to_owned(), arch.to_owned(), triple)
    } else {
        // 仅无平台参数的本机手动入口允许取宿主值。显式 UE 目标不能猜多架构平台。
        let (platform, arch) = match explicit_platform {
            None => (host_platform()?, explicit_arch.unwrap_or_else(host_arch)),
            Some(platform) => {
                let arch = match (platform.as_str(), explicit_arch) {
                    (_, Some(arch)) => arch,
                    ("Linux", None) => "x86_64",
                    ("LinuxArm64", None) => "arm64",
                    _ => {
                        return Err(format!(
                            "--platform {platform} needs --architecture, --target-triple or --ubt-metadata"
                        ));
                    }
                };
                (platform, arch)
            }
        };
        let triple = triple_for(&platform, arch)?;
        (platform, arch.to_string(), triple)
    };
    let release = options.release();
    let configuration = canonical(
        options.target_configuration.as_deref().unwrap_or(if release {
            "Shipping"
        } else {
            "Development"
        }),
        &["Debug", "DebugGame", "Development", "Shipping", "Test"],
        "configuration",
    )?;
    let kind = canonical(
        options.target_type.as_deref().unwrap_or(if options.editor {
            "Editor"
        } else {
            "Game"
        }),
        &["Editor", "Game", "Client", "Server"],
        "target type",
    )?;
    if options.editor && kind != "Editor" {
        return Err(format!("--editor conflicts with --target-type {kind}"));
    }
    if release != matches!(configuration.as_str(), "Shipping" | "Test") {
        return Err(format!("--release conflicts with --configuration {configuration}"));
    }
    if kind == "Editor" && release {
        return Err(format!("unsupported UE Editor configuration: {configuration}"));
    }
    if let Some(name) = options.target_name.as_deref()
        && (name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
    {
        return Err(format!("invalid UE target name: {name:?}"));
    }
    let target_type = Some(kind);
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
        target_triple: Some(triple.to_owned()),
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

/// 严格校验语料清单、请求身份、分片摘要与所有分片的共同身份。
/// 清单缺失、损坏、摘要不符、分片缺失/多余或身份混用都拒绝。
pub fn verify_corpus_identity(
    directory: &Path,
    requested: &BuildIdentity,
    schema: &SchemaInfo,
) -> Result<(), String> {
    let path = directory.join(SCHEMA_IDENTITY_FILE);
    let text = fs::read_to_string(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!(
                "missing schema identity {}; rebuild the Unreal target with the current RurealGlue exporter",
                path.display()
            )
        } else {
            format!("cannot read {}: {error}", path.display())
        }
    })?;
    let source = path.display().to_string();
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("{source}: invalid JSON: {error}"))?;

    let schema_version = value.get("schemaVersion").and_then(Value::as_u64);
    let ir_version = value.get("irVersion").and_then(Value::as_u64);
    if schema_version != Some(rureal_codegen::SCHEMA_VERSION)
        || ir_version != Some(rureal_codegen::IR_VERSION)
    {
        return Err(format!(
            "{source}: [incompatible_version] incompatible reflection snapshot (expected schemaVersion {}, irVersion {}; got schemaVersion {}, irVersion {})",
            rureal_codegen::SCHEMA_VERSION,
            rureal_codegen::IR_VERSION,
            schema_version.map_or_else(|| "missing".to_string(), |value| value.to_string()),
            ir_version.map_or_else(|| "missing".to_string(), |value| value.to_string())
        ));
    }

    let identity = value
        .get("identity")
        .ok_or_else(|| format!("{source}: missing 'identity'; rebuild the Unreal target"))?;
    let identity_object =
        identity.as_object().ok_or_else(|| format!("{source}: identity must be a JSON object"))?;
    let identity_field = |name: &str| -> Result<&str, String> {
        identity_object
            .get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{source}: schema identity is missing '{name}'"))
    };
    let version = identity_field("version")?;
    let target = identity_field("target")?;
    let target_type = identity_field("targetType")?;
    let configuration = identity_field("configuration")?;
    let platform = identity_field("platform")?;
    let architecture = identity_field("architecture")?;

    if let Some(expected) = requested.target_name.as_deref()
        && expected != target
    {
        return Err(format!(
            "schema identity mismatch for target: corpus has '{target}', build requested '{expected}'"
        ));
    }
    if let Some(expected) = requested.target_type.as_deref()
        && expected != target_type
    {
        return Err(format!(
            "schema identity mismatch for targetType: corpus has '{target_type}', build requested '{expected}'"
        ));
    }
    if requested.configuration != configuration {
        return Err(format!(
            "schema identity mismatch for configuration: corpus has '{configuration}', build requested '{}'",
            requested.configuration
        ));
    }
    if requested.platform != platform {
        return Err(format!(
            "schema identity mismatch for platform: corpus has '{platform}', build requested '{}'",
            requested.platform
        ));
    }
    if normalize_arch(architecture)? != requested.arch {
        return Err(format!(
            "schema identity mismatch for arch: {architecture} vs {}",
            requested.arch
        ));
    }
    verify_optional_field(identity, "targetTriple", requested.target_triple.as_deref())?;
    verify_optional_field(identity, "ueBuildId", requested.ue_build_id.as_deref())?;

    let shards = value
        .get("shards")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{source}: missing 'shards'"))?;
    let mut expected: BTreeMap<&str, &str> =
        schema.shards.iter().map(|shard| (shard.name.as_str(), shard.hash.as_str())).collect();
    let mut listed = 0usize;
    for shard in shards {
        let name = shard
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{source}: shard entry missing 'name'"))?;
        let hash = shard
            .get("hash")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{source}: shard '{name}' missing 'hash'"))?;
        listed += 1;
        match expected.remove(name) {
            Some(actual) if actual == hash => {}
            Some(actual) => {
                return Err(format!(
                    "schema shard '{name}' hash mismatch: corpus has {actual}, identity expects {hash}"
                ));
            }
            None => {
                return Err(format!(
                    "{source}: identity lists '{name}', but the corpus does not contain it"
                ));
            }
        }
    }
    if let Some((name, _)) = expected.iter().next() {
        return Err(format!(
            "schema shard '{name}' is present in the corpus but missing from the published identity"
        ));
    }
    if listed != schema.shards.len() {
        return Err(format!(
            "{source}: shard list length {} does not match corpus {} (duplicate or missing entries)",
            listed,
            schema.shards.len()
        ));
    }
    let aggregate = value
        .get("hash")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{source}: missing 'hash'"))?;
    if !normalize_hash(aggregate).eq_ignore_ascii_case(&normalize_hash(&schema.hash)) {
        return Err(format!(
            "{source}: manifest hash {aggregate} does not match computed aggregate {}",
            schema.hash
        ));
    }

    for shard in &schema.shards {
        let shard_path = directory.join(&shard.name);
        let shard_text = fs::read_to_string(&shard_path)
            .map_err(|error| format!("cannot read {}: {error}", shard_path.display()))?;
        let shard_source = shard_path.display().to_string();
        let shard_value: Value = serde_json::from_str(&shard_text)
            .map_err(|error| format!("{shard_source}: invalid reflection JSON: {error}"))?;
        let engine = shard_value
            .get("engine")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{shard_source}: missing 'engine' identity"))?;
        let engine_field = |name: &str| -> Result<&str, String> {
            engine
                .get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{shard_source}: engine identity is missing '{name}'"))
        };
        let checks = [
            ("version", version, engine_field("version")?),
            ("target", target, engine_field("target")?),
            ("targetType", target_type, engine_field("targetType")?),
            ("configuration", configuration, engine_field("configuration")?),
            ("platform", platform, engine_field("platform")?),
            ("architecture", architecture, engine_field("architecture")?),
        ];
        for (name, expected, actual) in checks {
            let matches = if name == "architecture" {
                normalize_arch(actual)? == normalize_arch(expected)?
            } else {
                expected == actual
            };
            if !matches {
                return Err(format!(
                    "{shard_source}: mixed reflection snapshot identity for '{name}': corpus has '{expected}', shard has '{actual}'; rebuild the Unreal target with the current RurealGlue exporter"
                ));
            }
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
        } else if trimmed.eq_ignore_ascii_case("linuxarm64") {
            "LinuxArm64"
        } else {
            return Err(format!(
                "unsupported platform '{value}'; expected Win64, Mac, Linux or LinuxArm64"
            ));
        };
    Ok(normalized.to_string())
}

/// 仅列出具备部署约定的单架构目标，不代表已通过发布验收。
const TARGETS: &[(&str, &str, &str)] = &[
    ("Win64", "x86_64", "x86_64-pc-windows-msvc"),
    ("Win64", "arm64", "aarch64-pc-windows-msvc"),
    ("Mac", "x86_64", "x86_64-apple-darwin"),
    ("Mac", "arm64", "aarch64-apple-darwin"),
    ("Linux", "x86_64", "x86_64-unknown-linux-gnu"),
    ("LinuxArm64", "arm64", "aarch64-unknown-linux-gnu"),
];

fn canonical(value: &str, choices: &[&str], field: &str) -> Result<String, String> {
    choices
        .iter()
        .find(|choice| choice.eq_ignore_ascii_case(value))
        .map(|choice| (*choice).to_string())
        .ok_or_else(|| format!("unsupported {field} '{value}'"))
}

/// 拒绝 universal、ARM64EC 和未知架构，不能把多个 slice 当作第一个 slice 投放。
pub fn normalize_arch(value: &str) -> Result<&'static str, String> {
    match value.to_ascii_lowercase().as_str() {
        "x64" | "amd64" | "x86_64" => Ok("x86_64"),
        "arm64" | "aarch64" => Ok("arm64"),
        _ => Err(format!("unsupported architecture '{value}'; expected a single x64 or arm64")),
    }
}

pub fn triple_for(platform: &str, arch: &str) -> Result<&'static str, String> {
    TARGETS
        .iter()
        .find(|entry| entry.0 == platform && entry.1 == arch)
        .map(|entry| entry.2)
        .ok_or_else(|| {
            format!("unsupported UE target {platform}/{arch}; use LinuxArm64 for Linux ARM64")
        })
}

/// 精确匹配目标 ABI；apple-ios、Android、musl 等不能借用桌面平台身份。
pub fn platform_from_triple(triple: &str) -> Option<String> {
    TARGETS.iter().find(|entry| entry.2 == triple).map(|entry| entry.0.to_owned())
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
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Ok("LinuxArm64".to_string())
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

fn verify_optional_field(
    identity: &Value,
    key: &str,
    requested: Option<&str>,
) -> Result<(), String> {
    let Some(expected) = requested else {
        return Ok(());
    };
    let Some(actual) = identity.get(key).and_then(Value::as_str) else {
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
