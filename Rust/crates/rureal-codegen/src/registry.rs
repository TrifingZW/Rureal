//! 全局 UE 类型身份索引。
//!
//! 每个完整 UE 路径（大小写不敏感）在全部输入分片中只能登记一次，并记录
//! 类型种类、所属 UE 模块与来源分片。后续分析与按类型输出都使用该索引解析
//! 稳定身份；重复路径在分析阶段即带双方来源报错。

use std::collections::{BTreeMap, btree_map::Entry};

/// 反射中参与代码生成的类型种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypeKind {
    Class,
    Struct,
    Enum,
}

impl TypeKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Struct => "struct",
            Self::Enum => "enum",
        }
    }
}

/// 一个 UE 类型的全局登记项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TypeRegistryEntry {
    pub(crate) path: String,
    pub(crate) kind: TypeKind,
    pub(crate) module: String,
    pub(crate) source: String,
}

/// 跨分片的全局类型索引。
#[derive(Clone, Debug, Default)]
pub(crate) struct TypeRegistry {
    entries: BTreeMap<String, TypeRegistryEntry>,
}

impl TypeRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 登记一个类型身份；大小写不敏感冲突时同时报告首次与本次来源。
    pub(crate) fn register(
        &mut self,
        path: &str,
        kind: TypeKind,
        module: &str,
        source: &str,
    ) -> Result<(), String> {
        match self.entries.entry(path.to_ascii_lowercase()) {
            Entry::Vacant(entry) => {
                entry.insert(TypeRegistryEntry {
                    path: path.to_owned(),
                    kind,
                    module: module.to_owned(),
                    source: source.to_owned(),
                });
                Ok(())
            }
            Entry::Occupied(entry) => Err(format!(
                "{source}: [duplicate_type_path] duplicate UE type path '{path}' (first declared in {})",
                entry.get().source
            )),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn get(&self, path: &str) -> Option<&TypeRegistryEntry> {
        self.entries.get(&path.to_ascii_lowercase())
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = &TypeRegistryEntry> {
        self.entries.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Matching short names in separate packages are not duplicate UE identities.
    #[test]
    fn duplicate_type_paths_report_both_sources() {
        let mut sources = TypeRegistry::new();
        sources
            .register("/Script/First.Shared", TypeKind::Class, "First", "First.rureal.json")
            .unwrap();
        sources
            .register("/Script/Second.Shared", TypeKind::Class, "Second", "Second.rureal.json")
            .unwrap();
        let error = sources
            .register("/script/first.SHARED", TypeKind::Class, "First", "Other.rureal.json")
            .unwrap_err();
        assert!(error.contains("Other.rureal.json"));
        assert!(error.contains("/script/first.SHARED"));
        assert!(error.contains("First.rureal.json"));
        assert!(error.contains("duplicate_type_path"));
        assert_eq!(sources.len(), 2);
    }

    #[test]
    fn records_kind_module_and_source() {
        let mut registry = TypeRegistry::new();
        registry
            .register("/Script/Engine.Actor", TypeKind::Class, "Engine", "Engine.rureal.json")
            .unwrap();
        let entry = registry.get("/script/engine.actor").expect("registered");
        assert_eq!(entry.kind, TypeKind::Class);
        assert_eq!(entry.module, "Engine");
        assert_eq!(entry.source, "Engine.rureal.json");
    }
}
