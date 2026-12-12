//! 脚本类与类型描述符。

use core::ffi::{c_char, c_void};

// 脚本类与类型描述符

/// 交给宿主的脚本类描述符版本。
pub const SCRIPT_ABI_VERSION: i32 = 24;

/// 脚本类描述符可选特性位。
pub const SCRIPT_CLASS_FEATURE_MODULE_INFO: u64 = 1 << 0;

/// 对应宿主 `ScriptClassFeatures::DeclaredInstanceState`。同一 UObject id 上，
/// 每个声明类独立持有其 Rust 值，方法只借用声明类型的状态。创建失败通过现有
/// `RESULT_PANIC` 通道上报；销毁只撤销本声明，重复调用及失败构造后的清理均安全。
///
/// 继承链各层必须显式置位并提供成对生命周期回调。未置位的旧描述符仍可独立
/// 使用，不能仅凭回调非空、模块信息或 ABI 版本推断其支持分层状态。
pub const SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE: u64 = 1 << 1;

/// 通用描述符扩展作用域。
pub const SCRIPT_EXTENSION_SCOPE_MODULE: u32 = 1;
pub const SCRIPT_EXTENSION_SCOPE_CLASS: u32 = 2;
pub const SCRIPT_EXTENSION_SCOPE_FUNCTION: u32 = 3;
pub const SCRIPT_EXTENSION_SCOPE_PROPERTY: u32 = 4;

/// 已知扩展类型。
pub const SCRIPT_EXTENSION_MODULE_INFO: u32 = 1;

// 扩展记录与模块信息载荷由共享 `script_descriptors.inl` 清单生成；
// 它们由 Extension 注册入口在读取前按声明尺寸与可空性校验。

/// 脚本函数描述符使用的函数标志。
pub const SCRIPT_FUNCTION_CALLABLE: u32 = 1;
pub const SCRIPT_FUNCTION_EVENT: u32 = 2;
pub const SCRIPT_FUNCTION_TICK: u32 = 4;
pub const SCRIPT_FUNCTION_BLUEPRINT_PURE: u32 = 8;
pub const SCRIPT_FUNCTION_BLUEPRINT_EVENT: u32 = 16;
pub const SCRIPT_FUNCTION_SERVER: u32 = 32;
pub const SCRIPT_FUNCTION_CLIENT: u32 = 64;
pub const SCRIPT_FUNCTION_NET_MULTICAST: u32 = 128;
pub const SCRIPT_FUNCTION_RELIABLE: u32 = 256;
pub const SCRIPT_FUNCTION_BLUEPRINT_INTERNAL_USE_ONLY: u32 = 512;
pub const SCRIPT_FUNCTION_EXEC: u32 = 1024;
pub const SCRIPT_FUNCTION_BLUEPRINT_AUTHORITY_ONLY: u32 = 2048;
pub const SCRIPT_FUNCTION_BLUEPRINT_COSMETIC: u32 = 4096;
pub const SCRIPT_FUNCTION_CALL_IN_EDITOR: u32 = 8192;
pub const SCRIPT_FUNCTION_WITH_VALIDATION: u32 = 16384;
pub const SCRIPT_FUNCTION_STATIC: u32 = 32768;
pub const SCRIPT_FUNCTION_BLUEPRINT_IMPLEMENTABLE_EVENT: u32 = 65536;

pub use crate::type_rules::wire_tags::*;

/// 容器元素访问时的选择侧。
pub const SCRIPT_SIDE_VALUE: u32 = 0;
pub const SCRIPT_SIDE_KEY: u32 = 1;

/// 宿主可识别的脚本类标志。
pub const SCRIPT_CLASS_ABSTRACT: u32 = 1 << 0;
pub const SCRIPT_CLASS_DEFAULT_CONFIG: u32 = 1 << 1;
pub const SCRIPT_CLASS_CONFIG: u32 = 1 << 2;
pub const SCRIPT_CLASS_TRANSIENT: u32 = 1 << 3;
pub const SCRIPT_CLASS_OPTIONAL: u32 = 1 << 4;
pub const SCRIPT_CLASS_NOT_PLACEABLE: u32 = 1 << 5;
pub const SCRIPT_CLASS_PER_OBJECT_CONFIG: u32 = 1 << 6;
pub const SCRIPT_CLASS_EDIT_INLINE_NEW: u32 = 1 << 7;
pub const SCRIPT_CLASS_COLLAPSE_CATEGORIES: u32 = 1 << 8;
pub const SCRIPT_CLASS_CONST: u32 = 1 << 9;
pub const SCRIPT_CLASS_DEFAULT_TO_INSTANCED: u32 = 1 << 10;
pub const SCRIPT_CLASS_HIDDEN: u32 = 1 << 11;
pub const SCRIPT_CLASS_HIDE_DROP_DOWN: u32 = 1 << 12;
pub const SCRIPT_CLASS_GLOBAL_USER_CONFIG: u32 = 1 << 13;
pub const SCRIPT_CLASS_DEPRECATED: u32 = 1 << 14;
pub const SCRIPT_CLASS_MINIMAL_API: u32 = 1 << 15;
pub const SCRIPT_CLASS_REQUIRED_API: u32 = 1 << 16;

/// 宿主可识别的属性标志。
pub const SCRIPT_PROPERTY_EDIT: u32 = 1;
pub const SCRIPT_PROPERTY_BLUEPRINT_VISIBLE: u32 = 2;
pub const SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY: u32 = 4;
pub const SCRIPT_PROPERTY_COMPONENT: u32 = 8;
pub const SCRIPT_PROPERTY_BLUEPRINT_ASSIGNABLE: u32 = 16;
pub const SCRIPT_PROPERTY_REPLICATED: u32 = 32;
pub const SCRIPT_PROPERTY_ROOT_COMPONENT: u32 = 64;
pub const SCRIPT_PROPERTY_EDIT_DEFAULTS_ONLY: u32 = 128;
pub const SCRIPT_PROPERTY_EDIT_INSTANCE_ONLY: u32 = 256;
pub const SCRIPT_PROPERTY_ADVANCED_DISPLAY: u32 = 512;
pub const SCRIPT_PROPERTY_EXPOSE_ON_SPAWN: u32 = 1024;
pub const SCRIPT_PROPERTY_SAVE_GAME: u32 = 2048;
pub const SCRIPT_PROPERTY_TRANSIENT: u32 = 4096;
pub const SCRIPT_PROPERTY_DUPLICATE_TRANSIENT: u32 = 8192;
pub const SCRIPT_PROPERTY_NO_CLEAR: u32 = 16384;
pub const SCRIPT_PROPERTY_FIELD_NOTIFY: u32 = 32768;
pub const SCRIPT_PROPERTY_BLUEPRINT_INTERNAL_USE_ONLY: u32 = 65536;
pub const SCRIPT_PROPERTY_CONFIG: u32 = 1 << 17;
pub const SCRIPT_PROPERTY_INSTANCED: u32 = 1 << 18;
pub const SCRIPT_PROPERTY_EXPORT: u32 = 1 << 19;
pub const SCRIPT_PROPERTY_EDIT_FIXED_SIZE: u32 = 1 << 20;
pub const SCRIPT_PROPERTY_EDIT_CONST: u32 = 1 << 21;
pub const SCRIPT_PROPERTY_ASSET_REGISTRY_SEARCHABLE: u32 = 1 << 22;

/// 宿主可识别的参数标志。
pub const SCRIPT_PARAM_OUT: u32 = 1;
pub const SCRIPT_PARAM_RETURN: u32 = 2;
pub const SCRIPT_PARAM_REFERENCE: u32 = 4;
pub const SCRIPT_PARAM_CONST: u32 = 8;

/// 生成布局使用的参数方向码。
pub const PARAM_DIRECTION_IN: u8 = 0;
pub const PARAM_DIRECTION_OUT: u8 = 1;
pub const PARAM_DIRECTION_INOUT: u8 = 2;
pub const PARAM_DIRECTION_CONST_REF: u8 = 3;

include!(concat!(env!("OUT_DIR"), "/ue_param_directions.rs"));

/// Logical direction of a non-return UE parameter, independent of storage and write-back.
pub const fn ue_param_direction(out: bool, by_ref: bool, is_const: bool) -> u8 {
    let index = (out as usize) | ((by_ref as usize) << 1) | ((is_const as usize) << 2);
    UE_PARAM_DIRECTIONS[index]
}

/// 组件描述符标志。
pub const SCRIPT_COMPONENT_OVERRIDE: u32 = 1;

// 脚本回调类型由共享 `script_callbacks.inl` 清单生成；描述符字段使用
// `fn_<RustAlias>` 键，构建期核对键与回调类型一致。
include!(concat!(env!("OUT_DIR"), "/script_callbacks.rs"));

/// 单次脚本函数调用的缓冲区布局由共享清单生成；此处补一条宿主对齐核对。
///
/// `param_offsets` 按描述符顺序为每个非返回值参数提供一个条目。
/// 当调用方不需要返回值时，`return_address` 为 null。
#[cfg(all(test, target_pointer_width = "64"))]
#[test]
fn script_call_context_layout_matches_host() {
    use core::mem::{align_of, offset_of, size_of};

    // FRsScriptCallContext in Source/Rureal/Public/Interop/RsInterop.h.
    assert_eq!(size_of::<RsScriptCallContext>(), 40);
    assert_eq!(align_of::<RsScriptCallContext>(), 8);
    assert_eq!(offset_of!(RsScriptCallContext, params), 0);
    assert_eq!(offset_of!(RsScriptCallContext, param_offsets), 8);
    assert_eq!(offset_of!(RsScriptCallContext, return_address), 16);
    assert_eq!(offset_of!(RsScriptCallContext, reserved), 24);
    assert_eq!(offset_of!(RsScriptCallContext, function), 32);
}

// 元数据条目、参数、函数、属性、类型描述、路径段、访问路径、擦除值、
// 属性值节点、组件、枚举值、结构体字段、调用上下文、扩展与模块信息载荷
// 均由共享 `script_descriptors.inl` 清单生成；它们没有 AbiVersion/Size 头部，
// 由所属描述符或调用边界在读取前校验 ABI、尺寸与可空性。
include!(concat!(env!("OUT_DIR"), "/script_payloads.rs"));

impl RsScriptValue {
    /// 数值；`i64` / `u64` 必须使用 `number_bits`，否则返回不可写入的空值。
    pub fn number(kind: u32, number: f64) -> Self {
        if matches!(kind, SCRIPT_TYPE_INT64 | SCRIPT_TYPE_UINT64) {
            return Self::default();
        }
        Self {
            kind,
            number,
            bits: number as i64 as u64,
            ..Self::default()
        }
    }

    /// 整数或布尔的精确载荷；`i64` / `u64` 不填充 `number`。
    pub fn number_bits(kind: u32, bits: u64) -> Self {
        let number = if matches!(kind, SCRIPT_TYPE_INT64 | SCRIPT_TYPE_UINT64) {
            0.0
        } else {
            bits as f64
        };
        Self {
            kind,
            number,
            bits,
            ..Self::default()
        }
    }

    /// 字符串值；其 C 字符串必须比宿主调用存活更久。
    pub fn string(kind: u32, string: *const c_char) -> Self {
        Self {
            kind,
            string,
            ..Self::default()
        }
    }

    /// 普通对象 ID。
    pub fn object(id: u64) -> Self {
        Self::object_with_kind(SCRIPT_TYPE_OBJECT, id)
    }

    /// 指定种类的对象或接口 ID。
    pub fn object_with_kind(kind: u32, id: u64) -> Self {
        Self {
            kind,
            object: id,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_script_values_require_bits() {
        for (kind, values) in [
            (SCRIPT_TYPE_INT64, [0, 1 << 53, (1 << 53) + 1, i64::MIN as u64, i64::MAX as u64]),
            (SCRIPT_TYPE_UINT64, [0, 1 << 53, (1 << 53) + 1, u64::MAX - 1, u64::MAX]),
        ] {
            for bits in values {
                let value = RsScriptValue::number_bits(kind, bits);
                assert_eq!(value.kind, kind);
                assert_eq!(value.bits, bits);
                assert_eq!(value.number, 0.0);
            }
            for number in [0.0, 1.0, (1_u64 << 53) as f64] {
                assert_eq!(RsScriptValue::number(kind, number).kind, 0);
            }
        }
        assert_eq!(
            RsScriptValue::number(SCRIPT_TYPE_DOUBLE, -0.0).number.to_bits(),
            (-0.0_f64).to_bits()
        );
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn script_callbacks_and_keys_are_schema_derived() {
        use core::mem::size_of;

        const KEYS: [&str; 4] = [
            "fn_ScriptInstanceFn",
            "fn_ScriptInvokeFn",
            "fn_ScriptValidateFn",
            "fn_ScriptCustomReplicationFn",
        ];
        let mut seen = [false; 4];
        assert_eq!(SCRIPT_CALLBACK_CONTRACTS.len(), KEYS.len());
        for contract in SCRIPT_CALLBACK_CONTRACTS {
            assert_eq!(
                contract.native,
                match contract.name {
                    "ScriptInstanceFn" => "FScriptInstanceFn",
                    "ScriptInvokeFn" => "FScriptInvokeFn",
                    "ScriptValidateFn" => "FScriptValidateFn",
                    "ScriptCustomReplicationFn" => "FScriptCustomReplicationFn",
                    other => panic!("unknown script callback alias: {other}"),
                }
            );
            let index = KEYS
                .iter()
                .position(|key| *key == contract.key)
                .unwrap_or_else(|| panic!("unknown script callback key: {}", contract.key));
            assert!(!seen[index], "duplicate script callback key");
            seen[index] = true;
        }
        assert!(seen.iter().all(|seen| *seen));
        assert_eq!(size_of::<ScriptInstanceFn>(), size_of::<usize>());
        assert_eq!(size_of::<ScriptInvokeFn>(), size_of::<usize>());
        assert_eq!(size_of::<ScriptValidateFn>(), size_of::<usize>());
        assert_eq!(size_of::<ScriptCustomReplicationFn>(), size_of::<usize>());

        // Every `fn_` wire token in the descriptor schema must name one of the
        // callback aliases declared by script_callbacks.inl.
        let schema = include_str!("../script_descriptors.inl");
        let mut used = [false; 4];
        for line in schema.lines().map(str::trim) {
            let row = line
                .strip_prefix("RUREAL_SCRIPT_DESCRIPTOR_FIELD(")
                .or_else(|| line.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD("))
                .or_else(|| line.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT("));
            let Some(row) = row.and_then(|row| row.strip_suffix(')')) else {
                continue;
            };
            let wire = row.split(',').nth(1).expect("descriptor wire type").trim();
            if wire.starts_with("fn_") {
                let index = KEYS
                    .iter()
                    .position(|key| *key == wire)
                    .unwrap_or_else(|| panic!("unknown script callback key: {wire}"));
                used[index] = true;
            }
        }
        assert_eq!(used, seen);
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn descriptor_payloads_are_schema_derived() {
        use core::mem::{align_of, offset_of, size_of};

        // The layouts come from the RUREAL_SCRIPT_PAYLOAD sections in
        // `script_descriptors.inl`; the C++ pass asserts the same numbers.
        assert_eq!(size_of::<RsScriptMetadataEntry>(), 16);
        assert_eq!(align_of::<RsScriptMetadataEntry>(), 8);
        assert_eq!(offset_of!(RsScriptMetadataEntry, key), 0);
        assert_eq!(offset_of!(RsScriptMetadataEntry, value), 8);

        assert_eq!(size_of::<RsScriptParamDescriptor>(), 48);
        assert_eq!(align_of::<RsScriptParamDescriptor>(), 8);
        assert_eq!(offset_of!(RsScriptParamDescriptor, name), 0);
        assert_eq!(offset_of!(RsScriptParamDescriptor, kind), 8);
        assert_eq!(offset_of!(RsScriptParamDescriptor, flags), 12);
        assert_eq!(offset_of!(RsScriptParamDescriptor, type_path), 16);
        assert_eq!(offset_of!(RsScriptParamDescriptor, type_tree), 24);
        assert_eq!(offset_of!(RsScriptParamDescriptor, metadata), 32);
        assert_eq!(offset_of!(RsScriptParamDescriptor, metadata_count), 40);

        assert_eq!(size_of::<RsScriptFunctionDescriptor>(), 64);
        assert_eq!(align_of::<RsScriptFunctionDescriptor>(), 8);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, name), 0);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, flags), 8);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, params), 16);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, param_count), 24);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, invoke), 32);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, validate), 40);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, metadata), 48);
        assert_eq!(offset_of!(RsScriptFunctionDescriptor, metadata_count), 56);

        assert_eq!(size_of::<RsScriptPropertyDescriptor>(), 144);
        assert_eq!(align_of::<RsScriptPropertyDescriptor>(), 8);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, name), 0);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, kind), 8);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, flags), 12);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, type_path), 16);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, default_value), 24);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, default_string), 32);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, pad), 40);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, inner_kind), 44);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, inner_type_path), 48);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, key_kind), 56);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, key_type_path), 64);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, value_kind), 72);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, value_type_path), 80);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, type_tree), 88);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, rep_notify), 96);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, getter), 104);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, setter), 112);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, lifetime_condition), 120);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, metadata), 128);
        assert_eq!(offset_of!(RsScriptPropertyDescriptor, metadata_count), 136);

        assert_eq!(size_of::<RsScriptTypeDescriptor>(), 32);
        assert_eq!(align_of::<RsScriptTypeDescriptor>(), 8);
        assert_eq!(offset_of!(RsScriptTypeDescriptor, kind), 0);
        assert_eq!(offset_of!(RsScriptTypeDescriptor, pad), 4);
        assert_eq!(offset_of!(RsScriptTypeDescriptor, type_path), 8);
        assert_eq!(offset_of!(RsScriptTypeDescriptor, inner), 16);
        assert_eq!(offset_of!(RsScriptTypeDescriptor, key), 24);

        assert_eq!(size_of::<RsScriptPathSegment>(), 16);
        assert_eq!(align_of::<RsScriptPathSegment>(), 4);
        assert_eq!(offset_of!(RsScriptPathSegment, kind), 0);
        assert_eq!(offset_of!(RsScriptPathSegment, index), 4);
        assert_eq!(offset_of!(RsScriptPathSegment, side), 8);
        assert_eq!(offset_of!(RsScriptPathSegment, pad), 12);

        assert_eq!(size_of::<RsScriptAccessPath>(), 32);
        assert_eq!(align_of::<RsScriptAccessPath>(), 8);
        assert_eq!(offset_of!(RsScriptAccessPath, property), 0);
        assert_eq!(offset_of!(RsScriptAccessPath, segments), 8);
        assert_eq!(offset_of!(RsScriptAccessPath, segment_count), 16);
        assert_eq!(offset_of!(RsScriptAccessPath, pad), 20);
        assert_eq!(offset_of!(RsScriptAccessPath, field), 24);

        assert_eq!(size_of::<RsScriptValue>(), 40);
        assert_eq!(align_of::<RsScriptValue>(), 8);
        assert_eq!(offset_of!(RsScriptValue, kind), 0);
        assert_eq!(offset_of!(RsScriptValue, pad), 4);
        assert_eq!(offset_of!(RsScriptValue, number), 8);
        assert_eq!(offset_of!(RsScriptValue, string), 16);
        assert_eq!(offset_of!(RsScriptValue, object), 24);
        assert_eq!(offset_of!(RsScriptValue, bits), 32);

        assert_eq!(size_of::<RsPropertyValueNode>(), 56);
        assert_eq!(align_of::<RsPropertyValueNode>(), 8);
        assert_eq!(offset_of!(RsPropertyValueNode, value), 0);
        assert_eq!(offset_of!(RsPropertyValueNode, field), 40);
        assert_eq!(offset_of!(RsPropertyValueNode, child_count), 48);
        assert_eq!(offset_of!(RsPropertyValueNode, subtree_size), 52);

        // A leaf created by aggregate initialization keeps a single-node subtree.
        let leaf = RsPropertyValueNode::default();
        assert_eq!(leaf.child_count, 0);
        assert_eq!(leaf.subtree_size, 1);
        assert!(leaf.field.is_null());

        assert_eq!(size_of::<RsScriptComponentDescriptor>(), 56);
        assert_eq!(align_of::<RsScriptComponentDescriptor>(), 8);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, name), 0);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, class_path), 8);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, flags), 16);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, pad), 20);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, attachment_component), 24);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, attachment_socket), 32);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, metadata), 40);
        assert_eq!(offset_of!(RsScriptComponentDescriptor, metadata_count), 48);

        assert_eq!(size_of::<RsScriptEnumValueDescriptor>(), 32);
        assert_eq!(align_of::<RsScriptEnumValueDescriptor>(), 8);
        assert_eq!(offset_of!(RsScriptEnumValueDescriptor, name), 0);
        assert_eq!(offset_of!(RsScriptEnumValueDescriptor, value), 8);
        assert_eq!(offset_of!(RsScriptEnumValueDescriptor, metadata), 16);
        assert_eq!(offset_of!(RsScriptEnumValueDescriptor, metadata_count), 24);

        assert_eq!(size_of::<RsScriptStructFieldDescriptor>(), 72);
        assert_eq!(align_of::<RsScriptStructFieldDescriptor>(), 8);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, name), 0);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, kind), 8);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, flags), 12);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, type_path), 16);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, offset), 24);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, pad), 28);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, default_value), 32);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, default_string), 40);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, type_tree), 48);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, metadata), 56);
        assert_eq!(offset_of!(RsScriptStructFieldDescriptor, metadata_count), 64);

        assert_eq!(size_of::<RsScriptCallContext>(), 40);
        assert_eq!(align_of::<RsScriptCallContext>(), 8);
        assert_eq!(offset_of!(RsScriptCallContext, params), 0);
        assert_eq!(offset_of!(RsScriptCallContext, param_offsets), 8);
        assert_eq!(offset_of!(RsScriptCallContext, return_address), 16);
        assert_eq!(offset_of!(RsScriptCallContext, reserved), 24);
        assert_eq!(offset_of!(RsScriptCallContext, function), 32);

        assert_eq!(size_of::<RsScriptExtension>(), 32);
        assert_eq!(align_of::<RsScriptExtension>(), 8);
        assert_eq!(offset_of!(RsScriptExtension, scope), 0);
        assert_eq!(offset_of!(RsScriptExtension, kind), 4);
        assert_eq!(offset_of!(RsScriptExtension, size), 8);
        assert_eq!(offset_of!(RsScriptExtension, data_size), 12);
        assert_eq!(offset_of!(RsScriptExtension, owner_path), 16);
        assert_eq!(offset_of!(RsScriptExtension, data), 24);

        assert_eq!(size_of::<RsModuleInfoExtension>(), 24);
        assert_eq!(align_of::<RsModuleInfoExtension>(), 8);
        assert_eq!(offset_of!(RsModuleInfoExtension, schema_version), 0);
        assert_eq!(offset_of!(RsModuleInfoExtension, pad), 4);
        assert_eq!(offset_of!(RsModuleInfoExtension, module_name), 8);
        assert_eq!(offset_of!(RsModuleInfoExtension, module_version), 16);

        // The v1 payload schema is the aggregate-initialized default.
        let module_info = RsModuleInfoExtension::default();
        assert_eq!(module_info.schema_version, 1);

        // Guard the single-declaration property: every field must still come
        // from the shared schema row, not a hand-written mirror.
        let schema = include_str!("../script_descriptors.inl");
        for (payload, fields) in [
            ("RsScriptMetadataEntry", 2),
            ("RsScriptTypeDescriptor", 5),
            ("RsScriptPathSegment", 4),
            ("RsScriptAccessPath", 5),
            ("RsScriptValue", 6),
            ("RsPropertyValueNode", 4),
            ("RsScriptParamDescriptor", 7),
            ("RsScriptFunctionDescriptor", 8),
            ("RsScriptPropertyDescriptor", 20),
            ("RsScriptComponentDescriptor", 8),
            ("RsScriptEnumValueDescriptor", 4),
            ("RsScriptStructFieldDescriptor", 11),
            ("RsScriptCallContext", 5),
            ("RsScriptExtension", 6),
            ("RsModuleInfoExtension", 4),
        ] {
            let count = schema
                .lines()
                .filter(|line| {
                    let rest = line
                        .strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD(")
                        .or_else(|| line.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT("));
                    rest.is_some_and(|rest| {
                        rest.starts_with(payload) && rest[payload.len()..].starts_with(',')
                    })
                })
                .count();
            assert_eq!(count, fields);
        }

        let first_payload = schema
            .lines()
            .position(|line| line.starts_with("RUREAL_SCRIPT_PAYLOAD("))
            .expect("payload rows");
        let first_descriptor = schema
            .lines()
            .position(|line| line.starts_with("RUREAL_SCRIPT_DESCRIPTOR("))
            .expect("descriptor rows");
        assert!(first_payload < first_descriptor);

        // The canonical form emitted by the macros pairs a null table with a
        // zero count; a non-positive count reads no table.
        let param = RsScriptParamDescriptor {
            name: c"Value".as_ptr(),
            kind: SCRIPT_TYPE_INT32,
            flags: SCRIPT_PARAM_OUT,
            type_path: core::ptr::null(),
            type_tree: core::ptr::null(),
            metadata: core::ptr::null(),
            metadata_count: 0,
        };
        assert!(param.metadata.is_null());
        assert_eq!(param.metadata_count, 0);

        let function = RsScriptFunctionDescriptor {
            name: c"Probe".as_ptr(),
            flags: 0,
            params: core::ptr::null(),
            param_count: 0,
            invoke: None,
            validate: None,
            metadata: core::ptr::null(),
            metadata_count: 0,
        };
        assert!(function.params.is_null());
        assert!(function.metadata.is_null());
        assert_eq!(function.metadata_count, 0);

        let property = RsScriptPropertyDescriptor {
            name: c"Value".as_ptr(),
            kind: SCRIPT_TYPE_INT32,
            flags: 0,
            type_path: core::ptr::null(),
            default_value: 0.0,
            default_string: core::ptr::null(),
            pad: 0,
            inner_kind: 0,
            inner_type_path: core::ptr::null(),
            key_kind: 0,
            key_type_path: core::ptr::null(),
            value_kind: 0,
            value_type_path: core::ptr::null(),
            type_tree: core::ptr::null(),
            rep_notify: core::ptr::null(),
            getter: core::ptr::null(),
            setter: core::ptr::null(),
            lifetime_condition: core::ptr::null(),
            metadata: core::ptr::null(),
            metadata_count: 0,
        };
        assert!(property.metadata.is_null());
        assert_eq!(property.metadata_count, 0);

        // Canonical null/zero pairings for the newly migrated payloads.
        let path = RsScriptAccessPath {
            property: c"Items".as_ptr(),
            segments: core::ptr::null(),
            segment_count: 0,
            pad: 0,
            field: core::ptr::null(),
        };
        assert!(path.segments.is_null());
        assert_eq!(path.segment_count, 0);

        let call = RsScriptCallContext {
            params: core::ptr::null_mut(),
            param_offsets: core::ptr::null(),
            return_address: core::ptr::null_mut(),
            reserved: 0,
            function: core::ptr::null(),
        };
        assert!(call.params.is_null());
        assert!(call.param_offsets.is_null());
        assert!(call.return_address.is_null());
        assert_eq!(call.reserved, 0);

        let extension = RsScriptExtension {
            scope: SCRIPT_EXTENSION_SCOPE_MODULE,
            kind: SCRIPT_EXTENSION_MODULE_INFO,
            size: size_of::<RsScriptExtension>() as i32,
            data_size: size_of::<RsModuleInfoExtension>() as i32,
            owner_path: c"Tests".as_ptr(),
            data: core::ptr::null(),
        };
        assert_eq!(extension.scope, 1);
        assert_eq!(extension.data_size, 24);
        assert!(!extension.owner_path.is_null());
    }
}

// 未迁移的手写载荷布局已全部移除；上述类型的大小、对齐和字段偏移
// 由 `build.rs` 从 `script_descriptors.inl` 生成并断言。
