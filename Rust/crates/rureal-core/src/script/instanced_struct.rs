//! `FInstancedStruct` 的反射包装。
//!
//! 引擎的实例化结构体保存结构体类型与按类型分配的内存；本类型以结构体路径
//! 与原始字节表达该值，并通过宿主绑定读写。只有逐字节兼容的结构体可以安全
//! 往返，含引用字段的结构体会被宿主拒绝。

use core::ffi::c_char;

use rureal_sys as sys;

use crate::binding::extensions;
use crate::script::class::StructSync;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, RurealValue};

/// 反射的 Unreal `FInstancedStruct`。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FInstancedStruct {
    struct_path: String,
    bytes: Vec<u8>,
}

impl FInstancedStruct {
    /// 空实例化结构体。
    pub fn new() -> Self {
        Self::default()
    }

    /// 由结构体路径与原始字节创建值。
    pub fn from_bytes(struct_path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            struct_path: struct_path.into(),
            bytes: bytes.into(),
        }
    }

    /// 由逐字节兼容的 Rust 值创建实例化结构体。
    pub fn from_value<T: ScriptStructInfo + ScriptStructBlittable>(value: &T) -> Self {
        // SAFETY: `T` 声明为逐字节兼容，其内存可直接解释为字节序列。
        let bytes = unsafe {
            core::slice::from_raw_parts(
                core::ptr::from_ref(value).cast::<u8>(),
                core::mem::size_of::<T>(),
            )
        };
        Self::from_bytes(T::ENGINE_PATH, bytes.to_vec())
    }

    /// 结构体路径；空值返回空字符串。
    pub fn struct_path(&self) -> &str {
        &self.struct_path
    }

    /// 原始字节。
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// 原始字节大小。
    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    /// 是否持有有效结构体。
    pub fn is_valid(&self) -> bool {
        !self.struct_path.is_empty() && !self.bytes.is_empty()
    }

    /// 复制为逐字节兼容的 Rust 值；大小不匹配时返回 `None`。
    pub fn get<T: ScriptStructInfo + ScriptStructBlittable>(&self) -> Option<T> {
        if self.struct_path != T::ENGINE_PATH || self.bytes.len() != core::mem::size_of::<T>() {
            return None;
        }

        // SAFETY: 路径与大小均已校验，`T` 声明为逐字节兼容且实现了 `Copy`。
        Some(unsafe { core::ptr::read_unaligned(self.bytes.as_ptr().cast::<T>()) })
    }

    /// 清空结构体。
    pub fn reset(&mut self) {
        self.struct_path.clear();
        self.bytes.clear();
    }
}

impl core::fmt::Debug for FInstancedStruct {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("FInstancedStruct")
            .field("struct_path", &self.struct_path)
            .field("size", &self.bytes.len())
            .finish()
    }
}

impl StructSync for FInstancedStruct {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        *self = extensions::read_instanced_struct(object_id, property_name).unwrap_or_default();
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let _ = extensions::write_instanced_struct(
            object_id,
            property_name,
            &self.struct_path,
            &self.bytes,
        );
    }
}

impl RurealValue for FInstancedStruct {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        extensions::read_instanced_struct(object_id, path.name()).unwrap_or_default()
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = extensions::write_instanced_struct(
            object_id,
            path.name(),
            &self.struct_path,
            &self.bytes,
        );
    }
}

impl ScriptStructInfo for FInstancedStruct {
    const ENGINE_NAME: &'static str = "InstancedStruct";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.InstancedStruct";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.InstancedStruct".as_ptr();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_round_trip_for_matching_layout() {
        let value = crate::script::int_vector::FIntPoint::new(3, 4);
        let instanced = FInstancedStruct::from_value(&value);
        assert_eq!(instanced.struct_path(), "/Script/CoreUObject.IntPoint");
        assert!(instanced.is_valid());
        assert_eq!(instanced.get::<crate::script::int_vector::FIntPoint>(), Some(value));
    }

    #[test]
    fn mismatched_layout_is_rejected() {
        let instanced = FInstancedStruct::from_bytes("/Script/CoreUObject.IntVector", vec![0; 12]);
        assert_eq!(instanced.get::<crate::script::int_vector::FIntPoint>(), None);
    }

    #[test]
    fn reset_clears_value() {
        let mut instanced =
            FInstancedStruct::from_bytes("/Script/CoreUObject.IntPoint", vec![0; 8]);
        assert!(instanced.is_valid());
        instanced.reset();
        assert!(!instanced.is_valid());
        assert!(instanced.bytes().is_empty());
    }
}
