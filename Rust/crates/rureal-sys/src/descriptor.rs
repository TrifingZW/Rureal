//! 枚举、结构体、接口、委托与类描述符。
//!
//! 五个顶层描述符的固定头部和正文由共享 `script_descriptors.inl` 清单同时生成
//! Rust 与 C++ 声明。元数据、参数、函数、属性、组件、枚举值、结构体字段、类型、
//! 路径、调用上下文、擦除值、属性值节点、扩展与模块信息载荷也由同一清单的
//! `RUREAL_SCRIPT_PAYLOAD` 段落派生。

use core::ffi::c_char;

use crate::script::{
    RsScriptComponentDescriptor, RsScriptEnumValueDescriptor, RsScriptFunctionDescriptor,
    RsScriptMetadataEntry, RsScriptParamDescriptor, RsScriptPropertyDescriptor,
    RsScriptStructFieldDescriptor, ScriptCustomReplicationFn, ScriptInstanceFn,
};

/// 枚举、结构体与接口描述符的 ABI 版本。
pub const SCRIPT_TYPE_ABI_VERSION: i32 = 9;

/// 接口不能在蓝图中实现。
pub const SCRIPT_INTERFACE_CANNOT_IMPLEMENT_IN_BLUEPRINT: u32 = 1;

// 枚举条目与结构体字段载荷由共享清单生成。

include!(concat!(env!("OUT_DIR"), "/script_descriptors.rs"));

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use core::mem::{offset_of, size_of};

    use super::*;

    #[test]
    fn shared_descriptor_headers_start_with_abi_and_size() {
        macro_rules! check {
            ($($descriptor:ty => $size:expr),* $(,)?) => {
                $(
                    assert_eq!(offset_of!($descriptor, abi_version), 0);
                    assert_eq!(offset_of!($descriptor, size), 4);
                    assert_eq!(size_of::<$descriptor>(), $size);
                )*
            };
        }

        check!(
            RsScriptClassDescriptor => 160,
            RsScriptDelegateDescriptor => 56,
            RsScriptInterfaceDescriptor => 56,
            RsScriptEnumDescriptor => 56,
            RsScriptStructDescriptor => 64,
        );
    }

    #[test]
    fn pointer_contracts_cover_shared_schema() {
        fn is_pointer(wire: &str) -> bool {
            matches!(wire, "utf8" | "utf8_array" | "uint8_ptr" | "int32_ptr" | "void_ptr")
                || wire.starts_with("desc_")
                || wire.starts_with("fn_")
        }

        fn field_rows(
            schema: &'static str,
        ) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
            schema.lines().map(str::trim).filter_map(|line| {
                let row = line
                    .strip_prefix("RUREAL_SCRIPT_DESCRIPTOR_FIELD(")
                    .or_else(|| line.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD("))
                    .or_else(|| line.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT("))?
                    .strip_suffix(')')?;
                let mut parts = row.split(',');
                Some((parts.next()?.trim(), parts.next()?.trim(), parts.next()?.trim()))
            })
        }

        let schema = include_str!("../script_descriptors.inl");
        let mut pointer_count = 0;
        for (owner, wire, field) in field_rows(schema) {
            if is_pointer(wire) {
                pointer_count += 1;
                assert!(
                    SCRIPT_POINTER_CONTRACTS
                        .iter()
                        .any(|contract| contract.owner == owner && contract.field == field),
                    "missing pointer contract for {owner}.{field}"
                );
            }
        }
        assert_eq!(SCRIPT_POINTER_CONTRACTS.len(), pointer_count);
        assert_eq!(
            SCRIPT_POINTER_CONTRACTS.len(),
            include_str!("../script_pointer_contracts.inl")
                .lines()
                .filter(|line| line.starts_with("RUREAL_SCRIPT_POINTER_CONTRACT("))
                .count()
        );

        for contract in SCRIPT_POINTER_CONTRACTS {
            assert!(!contract.native_field.is_empty());
            assert!(matches!(
                contract.nullability,
                "Nullable" | "NonNull" | "CountPaired" | "Paired"
            ));
            assert!(matches!(
                contract.borrow,
                "Registration" | "Call" | "HostCall" | "ModuleLifetime"
            ));
            assert!(matches!(contract.ownership, "Module" | "Host"));
            assert_eq!(contract.release, "HostMustNotFree");
            assert_eq!(
                contract.pairing == "None",
                contract.pairing_native == "None",
                "pairing Rust and native fields must be present together"
            );
            let pair_wire = field_rows(schema)
                .find(|(owner, _, field)| *owner == contract.owner && *field == contract.pairing)
                .map(|(_, wire, _)| wire);
            if contract.pairing != "None" {
                let wire = pair_wire
                    .unwrap_or_else(|| panic!("unknown pairing field: {}", contract.pairing));
                match contract.nullability {
                    "CountPaired" => assert!(!is_pointer(wire), "count pairing must be scalar"),
                    "Paired" => assert!(is_pointer(wire), "presence pairing must be a pointer"),
                    _ => panic!("pairing is only valid for CountPaired or Paired"),
                }
            } else {
                assert!(!matches!(contract.nullability, "CountPaired" | "Paired"));
            }
        }
    }

    #[test]
    fn pointer_contract_runtime_coverage_is_explicit() {
        let mut nullable = 0usize;
        let mut non_null = 0usize;
        let mut count_paired = 0usize;
        let mut paired = 0usize;
        for contract in SCRIPT_POINTER_CONTRACTS {
            match contract.nullability {
                "Nullable" => nullable += 1,
                "NonNull" => non_null += 1,
                "CountPaired" => count_paired += 1,
                "Paired" => paired += 1,
                other => panic!("unknown pointer nullability: {other}"),
            }
        }
        assert_eq!(nullable, 41, "Nullable rows are documentation-only");
        assert_eq!(non_null, 16, "NonNull rows are runtime-presence checks");
        assert_eq!(count_paired, 21, "CountPaired rows validate count/pointer pairing");
        assert_eq!(paired, 2, "Paired rows validate callback presence pairing");
        assert_eq!(nullable + non_null + count_paired + paired, 80);
    }

    #[test]
    fn boundary_pointer_contracts_are_explicit() {
        let find = |owner: &str, field: &str| {
            SCRIPT_POINTER_CONTRACTS
                .iter()
                .find(|contract| contract.owner == owner && contract.field == field)
                .unwrap_or_else(|| panic!("missing pointer contract for {owner}.{field}"))
        };

        assert_eq!(find("RsScriptAccessPath", "property").nullability, "NonNull");
        let segments = find("RsScriptAccessPath", "segments");
        assert_eq!(segments.nullability, "CountPaired");
        assert_eq!(segments.pairing, "segment_count");
        assert_eq!(segments.pairing_native, "SegmentCount");
        assert_eq!(find("RsScriptExtension", "owner_path").nullability, "NonNull");
        assert_eq!(find("RsScriptExtension", "data").nullability, "NonNull");
        assert_eq!(find("RsModuleInfoExtension", "module_name").nullability, "NonNull");
    }

    #[test]
    fn descriptor_abi_versions_are_wire_stable() {
        assert_eq!(crate::SCRIPT_ABI_VERSION, 24);
        assert_eq!(SCRIPT_TYPE_ABI_VERSION, 9);
    }
}
