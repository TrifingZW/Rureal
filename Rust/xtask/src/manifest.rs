//! 模块清单与加载顺序清单。
//!
//! 模块清单 v2 在 v1 的 `name/library/priority/unloadable/dependencies` 之上
//! 增加显式构建身份和 UHT 分片哈希。读取端同时接受 v1 与 v2，因此旧清单仍可
//! 被增量发布复用。

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::identity::{BuildIdentity, SchemaInfo};

/// 模块清单当前写出的 schema 版本。
pub const MANIFEST_SCHEMA_VERSION: u64 = 2;

/// 加载顺序清单 schema 版本（与运行时读取器保持一致）。
pub const LOAD_ORDER_SCHEMA_VERSION: u64 = 1;

/// 一条待发布的模块清单。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub library: String,
    pub library_hash: Option<String>,
    pub priority: i64,
    pub unloadable: bool,
    pub dependencies: Vec<String>,
    pub identity: Option<BuildIdentity>,
    pub schema: Option<SchemaInfo>,
    /// 由项目 `Rust/` 目录发现的模块；仅此类模块参与删除清理。
    pub project_managed: bool,
}

impl Manifest {
    /// 固定格式；字段按 serde_json 的字母序稳定输出，相同输入必须产生相同字节。
    pub fn render(&self) -> Result<String, String> {
        let mut dependencies = self.dependencies.clone();
        dependencies.sort();
        dependencies.dedup();

        let mut root = serde_json::Map::new();
        root.insert("schemaVersion".to_string(), json!(MANIFEST_SCHEMA_VERSION));
        root.insert("name".to_string(), json!(self.name));
        root.insert("library".to_string(), json!(self.library));
        if let Some(hash) = &self.library_hash {
            root.insert("libraryHash".to_string(), json!(hash));
        }
        root.insert("priority".to_string(), json!(self.priority));
        root.insert("unloadable".to_string(), json!(self.unloadable));
        root.insert("dependencies".to_string(), json!(dependencies));
        if let Some(identity) = &self.identity {
            root.insert("identity".to_string(), identity.to_value());
        }
        if let Some(schema) = &self.schema {
            root.insert("schema".to_string(), schema.to_value());
        }
        if self.project_managed {
            root.insert("projectManaged".to_string(), json!(true));
        }

        let text = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|error| format!("failed to render manifest: {error}"))?;
        Ok(format!("{text}\n"))
    }
}

/// 从已有清单中读取的兼容元数据。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManifestMetadata {
    pub schema_version: u64,
    pub name: Option<String>,
    pub library: Option<String>,
    pub priority: i64,
    pub unloadable: Option<bool>,
    pub dependencies: Vec<String>,
    pub identity: Option<BuildIdentity>,
    pub project_managed: bool,
}

/// 解析模块清单；接受 schemaVersion 1 与 2。
pub fn parse_metadata(text: &str) -> Result<ManifestMetadata, String> {
    let root: Value =
        serde_json::from_str(text).map_err(|error| format!("invalid JSON: {error}"))?;
    let schema_version = root
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .ok_or_else(|| "missing schemaVersion".to_string())?;
    if schema_version != 1 && schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(format!(
            "unsupported manifest schemaVersion {schema_version}; expected 1 or {MANIFEST_SCHEMA_VERSION}"
        ));
    }

    let mut dependencies = Vec::new();
    if let Some(values) = root.get("dependencies").and_then(Value::as_array) {
        for value in values {
            if let Some(value) = value.as_str()
                && !value.is_empty()
            {
                dependencies.push(value.to_string());
            }
        }
    }
    dependencies.sort();
    dependencies.dedup();

    let identity = root
        .get("identity")
        .map(|value| {
            identity_from_value(value)
                .ok_or_else(|| "incomplete or invalid manifest identity".to_string())
        })
        .transpose()?;
    if schema_version == MANIFEST_SCHEMA_VERSION && identity.is_none() {
        return Err("schema 2 manifest is missing identity".to_string());
    }
    let project_managed = match root.get("projectManaged") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("invalid manifest 'projectManaged'".to_string()),
    };
    Ok(ManifestMetadata {
        schema_version,
        name: root.get("name").and_then(Value::as_str).map(str::to_string),
        library: root.get("library").and_then(Value::as_str).map(str::to_string),
        priority: root.get("priority").and_then(Value::as_i64).unwrap_or(100),
        unloadable: root.get("unloadable").and_then(Value::as_bool),
        dependencies,
        identity,
        project_managed,
    })
}

impl ManifestMetadata {
    /// 配置、类型与架构相同仍可能是另一个项目目标。加载顺序不接收缺身份的旧清单。
    pub fn belongs_to(&self, requested: &BuildIdentity) -> bool {
        self.identity.as_ref().is_some_and(|candidate| {
            candidate.platform == requested.platform
                && candidate.arch == requested.arch
                && candidate.configuration == requested.configuration
                && candidate.profile == requested.profile
                && candidate.target_name == requested.target_name
                && candidate.target_type == requested.target_type
                && candidate.target_triple == requested.target_triple
                && self.name.as_ref() == Some(&candidate.module)
        })
    }
}

/// 内容寻址的版本化库名，保证相同内容重跑得到同一文件名。
pub fn versioned_library_name(library_name: &str, content_hash: &str) -> String {
    let path = Path::new(library_name);
    let stem = path.file_stem().and_then(|value| value.to_str()).unwrap_or(library_name);
    let extension = path.extension().and_then(|value| value.to_str()).unwrap_or("");
    let hash = content_hash.strip_prefix("sha256:").unwrap_or(content_hash);
    let short = &hash[..hash.len().min(16)];

    if extension.is_empty() {
        format!("{stem}-{short}")
    } else {
        format!("{stem}-{short}.{extension}")
    }
}

/// 加载顺序清单中的一个模块。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadOrderEntry {
    pub name: String,
    pub library: String,
    pub priority: i64,
    pub unloadable: bool,
    pub manifest: String,
    pub dependencies: Vec<String>,
}

/// 按依赖闭包生成稳定拓扑顺序；缺依赖、重名或循环都会失败。
pub fn build_load_order(entries: Vec<LoadOrderEntry>) -> Result<Vec<LoadOrderEntry>, String> {
    let mut indices = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if indices.insert(entry.name.clone(), index).is_some() {
            return Err(format!("duplicate Rureal module name: {}", entry.name));
        }
    }

    for entry in &entries {
        for dependency in &entry.dependencies {
            if !indices.contains_key(dependency) {
                return Err(format!(
                    "module '{}' depends on missing module '{dependency}'",
                    entry.name
                ));
            }
        }
    }

    let mut loaded = Vec::new();
    let mut remaining: Vec<usize> = (0..entries.len()).collect();
    let mut ordered = Vec::with_capacity(entries.len());

    while !remaining.is_empty() {
        let mut ready = Vec::new();
        let mut deferred = Vec::new();
        for &index in &remaining {
            if entries[index].dependencies.iter().all(|dependency| loaded.contains(dependency)) {
                ready.push(index);
            } else {
                deferred.push(index);
            }
        }

        if ready.is_empty() {
            let cycle = deferred
                .iter()
                .map(|index| entries[*index].name.clone())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("Rureal module dependency cycle: {cycle}"));
        }

        ready.sort_by(|left, right| {
            entries[*left]
                .priority
                .cmp(&entries[*right].priority)
                .then_with(|| entries[*left].name.cmp(&entries[*right].name))
        });

        for index in ready {
            loaded.push(entries[index].name.clone());
            ordered.push(entries[index].clone());
        }
        remaining = deferred;
    }

    Ok(ordered)
}

/// 渲染 `RurealLoadOrder.json`；schema 保持为运行时读取器支持的版本。
pub fn render_load_order(platform: &str, entries: &[LoadOrderEntry]) -> Result<String, String> {
    let modules = entries
        .iter()
        .map(|entry| {
            let mut dependencies = entry.dependencies.clone();
            dependencies.sort();
            dependencies.dedup();
            json!({
                "name": entry.name,
                "library": entry.library,
                "priority": entry.priority,
                "unloadable": entry.unloadable,
                "manifest": entry.manifest,
                "dependencies": dependencies,
            })
        })
        .collect::<Vec<_>>();

    let root = json!({
        "schemaVersion": LOAD_ORDER_SCHEMA_VERSION,
        "platform": platform,
        "modules": modules,
    });
    let text = serde_json::to_string_pretty(&root)
        .map_err(|error| format!("failed to render load order: {error}"))?;
    Ok(format!("{text}\n"))
}

fn identity_from_value(value: &Value) -> Option<BuildIdentity> {
    Some(BuildIdentity {
        ue_build_id: value.get("ueBuildId").and_then(Value::as_str).map(str::to_string),
        platform: value.get("platform").and_then(Value::as_str)?.to_string(),
        arch: crate::identity::normalize_arch(value.get("arch")?.as_str()?).ok()?.to_string(),
        target_name: value.get("targetName").and_then(Value::as_str).map(str::to_string),
        target_type: value.get("targetType").and_then(Value::as_str).map(str::to_string),
        configuration: value.get("configuration")?.as_str()?.to_string(),
        module: value.get("module")?.as_str()?.to_string(),
        features: value
            .get("features")
            .and_then(Value::as_array)
            .map(|features| features.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default(),
        schema_hash: value.get("schemaHash").and_then(Value::as_str).map(str::to_string),
        profile: value.get("profile")?.as_str()?.to_string(),
        target_triple: value.get("targetTriple").and_then(Value::as_str).map(str::to_string),
    })
}
