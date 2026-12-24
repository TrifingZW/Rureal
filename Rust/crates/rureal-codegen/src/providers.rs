//! 类型能力唯一提供者登记。
//!
//! 完整 UE 路径下的类型定义、固有方法、每项 trait 实现和编组能力分别登记；
//! 同一槽位只能有一个提供者。生成代码与手写扩展可以组合在同一类型上，但
//! 重复提供同一定义或 trait 实现会在写盘/生成前被拒绝。

use std::collections::BTreeMap;

use crate::registry::{TypeKind, TypeRegistry};

pub(crate) const SLOT_TYPE_DEFINITION: &str = "type-definition";

pub(crate) fn inherent_slot(method: &str) -> String {
    format!("inherent:{method}")
}

pub(crate) fn trait_slot(trait_name: &str) -> String {
    format!("trait:{trait_name}")
}

pub(crate) fn capability_slot(capability: &str) -> String {
    format!("capability:{capability}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProviderRecord {
    slot: String,
    provider: String,
}

/// 按完整 UE 路径（大小写不敏感）登记的提供者集合。
#[derive(Clone, Debug, Default)]
pub(crate) struct ProviderRegistry {
    types: BTreeMap<String, Vec<ProviderRecord>>,
}

/// 登记生成代码为每个类型提供的定义、固有方法与 trait 实现。
/// 任何同一槽位的重复提供都会在写盘前拒绝。
pub(crate) fn register_generated_providers(
    registry: &TypeRegistry,
) -> Result<ProviderRegistry, String> {
    register_workspace_providers(registry, &BTreeMap::new(), &[])
}

/// Register generated providers plus handwritten extension ownership and slots.
///
/// `owned_owners` maps lowercase full UE type paths to the handwritten provider
/// origin that owns the type definition. `extra_slots` holds
/// `(type_path, slot, provider_origin)` entries declared by handwritten modules.
pub(crate) fn register_workspace_providers(
    registry: &TypeRegistry,
    owned_owners: &BTreeMap<String, String>,
    extra_slots: &[(String, String, String)],
) -> Result<ProviderRegistry, String> {
    let mut providers = ProviderRegistry::new();
    for entry in registry.entries() {
        if let Some(owner) = owned_owners.get(&entry.path.to_ascii_lowercase()) {
            providers.register(&entry.path, SLOT_TYPE_DEFINITION, owner)?;
            continue;
        }
        let origin = format!("generated:{}:{} ({})", entry.source, entry.path, entry.kind.as_str());
        providers.register(&entry.path, SLOT_TYPE_DEFINITION, &origin)?;
        match entry.kind {
            TypeKind::Class => {
                for method in ["raw", "from_object"] {
                    providers.register(&entry.path, &inherent_slot(method), &origin)?;
                }
                for trait_name in [
                    "ScriptTypeMeta",
                    "ScriptType",
                    "ScriptArg",
                    "ScriptReturn",
                    "ScriptFrameValue",
                    "RurealValue",
                    "RurealKey",
                ] {
                    providers.register(&entry.path, &trait_slot(trait_name), &origin)?;
                }
                providers.register(&entry.path, &capability_slot("call-frame"), &origin)?;
            }
            TypeKind::Struct => {
                for trait_name in [
                    "ScriptTypeMeta",
                    "ScriptType",
                    "ScriptFfi",
                    "ScriptArg",
                    "ScriptReturn",
                    "ScriptFrameValue",
                ] {
                    providers.register(&entry.path, &trait_slot(trait_name), &origin)?;
                }
                providers.register(&entry.path, &capability_slot("struct-mirror"), &origin)?;
            }
            TypeKind::Enum => {
                for trait_name in [
                    "ScriptTypeMeta",
                    "ScriptType",
                    "ScriptFfi",
                    "ToScript",
                    "FromScript",
                    "ScriptArg",
                    "ScriptReturn",
                    "ScriptFrameValue",
                    "ScriptEnum",
                    "RurealValue",
                    "ToOwnedScriptValue",
                ] {
                    providers.register(&entry.path, &trait_slot(trait_name), &origin)?;
                }
            }
        }
    }
    for (type_path, slot, provider) in extra_slots {
        let entry = registry.get(type_path).ok_or_else(|| {
            format!(
                "[handwritten_extension_unknown_type] handwritten slot '{slot}' targets '{type_path}', \
                 which is not a declaration in this UHT snapshot"
            )
        })?;
        providers.register(&entry.path, slot, provider)?;
    }
    Ok(providers)
}

#[allow(dead_code)]
impl ProviderRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 登记一个能力提供者；同一槽位重复登记时报告双方来源。
    pub(crate) fn register(
        &mut self,
        type_path: &str,
        slot: &str,
        provider: &str,
    ) -> Result<(), String> {
        let key = type_path.to_ascii_lowercase();
        let records = self.types.entry(key).or_default();
        if let Some(existing) = records.iter().find(|record| record.slot == slot) {
            return Err(format!(
                "{type_path}: [duplicate_provider] slot '{slot}' already provided by '{}', \
                 duplicate declared by '{provider}'",
                existing.provider
            ));
        }
        records.push(ProviderRecord {
            slot: slot.to_owned(),
            provider: provider.to_owned(),
        });
        Ok(())
    }

    pub(crate) fn provider(&self, type_path: &str, slot: &str) -> Option<&str> {
        self.types
            .get(&type_path.to_ascii_lowercase())
            .and_then(|records| records.iter().find(|record| record.slot == slot))
            .map(|record| record.provider.as_str())
    }

    pub(crate) fn has_provider(&self, type_path: &str, slot: &str) -> bool {
        self.provider(type_path, slot).is_some()
    }

    /// 返回该类型缺少的必需槽位（按输入顺序）。
    pub(crate) fn missing(&self, type_path: &str, required: &[&str]) -> Vec<String> {
        required
            .iter()
            .filter(|slot| !self.has_provider(type_path, slot))
            .map(|slot| (*slot).to_owned())
            .collect()
    }

    pub(crate) fn slots(&self, type_path: &str) -> Vec<&str> {
        self.types
            .get(&type_path.to_ascii_lowercase())
            .map(|records| records.iter().map(|record| record.slot.as_str()).collect())
            .unwrap_or_default()
    }

    pub(crate) fn type_count(&self) -> usize {
        self.types.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_definition_and_handwritten_extension_compose() {
        let mut providers = ProviderRegistry::new();
        let plane = "/Script/CoreUObject.Plane";
        providers
            .register(plane, SLOT_TYPE_DEFINITION, "generated:CoreUObject.rureal.json")
            .unwrap();
        for slot in [
            inherent_slot("new"),
            inherent_slot("from_point_and_normal"),
            trait_slot("StructSync"),
            trait_slot("RurealValue"),
            trait_slot("ScriptStructInfo"),
        ] {
            providers
                .register(plane, &slot, "handwritten:crates/rureal-engine/src/plane.rs")
                .unwrap();
        }
        assert_eq!(
            providers.provider(plane, SLOT_TYPE_DEFINITION),
            Some("generated:CoreUObject.rureal.json")
        );
        assert!(providers.has_provider(plane, &trait_slot("RurealValue")));
        let required = trait_slot("ScriptStructInfo");
        assert!(providers.missing(plane, &[required.as_str()]).is_empty());
    }

    #[test]
    fn duplicate_definition_or_trait_impl_is_rejected() {
        let mut providers = ProviderRegistry::new();
        let query = "/Script/Engine.ETraceTypeQuery";
        providers.register(query, SLOT_TYPE_DEFINITION, "handwritten:hit_result.rs").unwrap();
        let error = providers
            .register(query, SLOT_TYPE_DEFINITION, "generated:Engine.rureal.json")
            .unwrap_err();
        assert!(error.contains("duplicate_provider"), "{error}");
        assert!(error.contains("hit_result.rs"), "{error}");

        providers
            .register(query, &trait_slot("ScriptTypeMeta"), "handwritten:hit_result.rs")
            .unwrap();
        let error = providers
            .register(query, &trait_slot("ScriptTypeMeta"), "generated:Engine.rureal.json")
            .unwrap_err();
        assert!(error.contains("trait:ScriptTypeMeta"), "{error}");
    }

    #[test]
    fn handwritten_enum_conversion_contracts_are_explicit_against_generated_calls() {
        let mut providers = ProviderRegistry::new();
        let value_type = "/Script/EnhancedInput.EInputActionValueType";
        providers.register(value_type, SLOT_TYPE_DEFINITION, "handwritten:input.rs").unwrap();
        providers
            .register(value_type, &trait_slot("ScriptTypeMeta"), "handwritten:input.rs")
            .unwrap();
        // 可失败显式转换（from_i32/raw）与生成调用的兼容转换（from_raw/raw）可区分。
        providers.register(value_type, &inherent_slot("from_i32"), "handwritten:input.rs").unwrap();
        providers.register(value_type, &inherent_slot("raw"), "handwritten:input.rs").unwrap();
        let compat = [inherent_slot("from_raw"), inherent_slot("raw")];
        let compat_refs: Vec<&str> = compat.iter().map(String::as_str).collect();
        assert_eq!(providers.missing(value_type, &compat_refs), vec!["inherent:from_raw"]);
        let explicit = [inherent_slot("from_i32"), inherent_slot("raw")];
        let explicit_refs: Vec<&str> = explicit.iter().map(String::as_str).collect();
        assert!(providers.missing(value_type, &explicit_refs).is_empty());
        for slot in [
            trait_slot("RurealValue"),
            trait_slot("ScriptEnum"),
            trait_slot("ScriptArg"),
            trait_slot("ScriptFrameValue"),
        ] {
            providers.register(value_type, &slot, "handwritten:input.rs").unwrap();
        }
        assert!(providers.has_provider(value_type, &trait_slot("RurealValue")));
    }

    #[test]
    fn owned_enum_suppresses_generated_definition_and_trait_slots() {
        let mut registry = TypeRegistry::new();
        registry
            .register(
                "/Script/Engine.ETraceTypeQuery",
                TypeKind::Enum,
                "Engine",
                "Engine.rureal.json",
            )
            .unwrap();
        let mut owned = BTreeMap::new();
        owned.insert(
            "/script/engine.etracetypequery".to_string(),
            "handwritten:Engine:hit_result".to_string(),
        );
        let extra = vec![(
            "/Script/Engine.ETraceTypeQuery".to_string(),
            inherent_slot("from_raw"),
            "handwritten:Engine:hit_result".to_string(),
        )];
        let providers = register_workspace_providers(&registry, &owned, &extra).unwrap();
        let query = "/Script/Engine.ETraceTypeQuery";
        assert_eq!(
            providers.provider(query, SLOT_TYPE_DEFINITION),
            Some("handwritten:Engine:hit_result")
        );
        // 被手写拥有的类型不得再登记生成定义的 trait 槽位，避免重复 impl。
        assert!(!providers.has_provider(query, &trait_slot("ScriptEnum")));
        assert!(providers.has_provider(query, &inherent_slot("from_raw")));
    }

    #[test]
    fn generated_fplane_leaves_runtime_value_to_handwritten_extension() {
        let mut registry = TypeRegistry::new();
        registry
            .register(
                "/Script/CoreUObject.Plane",
                TypeKind::Struct,
                "CoreUObject",
                "CoreUObject.rureal.json",
            )
            .unwrap();
        let mut providers = register_generated_providers(&registry).unwrap();
        let plane = "/Script/CoreUObject.Plane";
        assert!(providers.has_provider(plane, SLOT_TYPE_DEFINITION));
        assert!(providers.has_provider(plane, &trait_slot("ScriptFfi")));
        // RuntimeValue 由手写 plane.rs 提供；生成定义不得登记或重复实现。
        assert!(!providers.has_provider(plane, &trait_slot("RurealValue")));
        providers.register(plane, &trait_slot("RurealValue"), "handwritten:plane.rs").unwrap();
        assert_eq!(
            providers.provider(plane, &trait_slot("RurealValue")),
            Some("handwritten:plane.rs")
        );
    }

    #[test]
    fn cross_module_same_name_types_are_independent_providers() {
        let mut providers = ProviderRegistry::new();
        providers.register("/Script/First.Thing", SLOT_TYPE_DEFINITION, "generated:First").unwrap();
        providers
            .register("/Script/Second.Thing", SLOT_TYPE_DEFINITION, "generated:Second")
            .unwrap();
        assert_eq!(providers.type_count(), 2);
        assert!(providers.has_provider("/Script/First.Thing", SLOT_TYPE_DEFINITION));
        assert!(providers.has_provider("/Script/Second.Thing", SLOT_TYPE_DEFINITION));
    }
}
