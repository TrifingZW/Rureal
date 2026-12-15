//! `FInstancedStruct` 的反射包装。
//!
//! 引擎的实例化结构体保存结构体类型与按类型分配的内存；本类型以结构体路径
//! 与原始字节表达该值，并通过宿主绑定读写。宿主的字节绑定仅接受标记为
//! `STRUCT_IsPlainOldData` 的结构体；该标记不能验证任意字节的有效性。

use core::ffi::{CStr, c_char};

use rureal_sys as sys;

use crate::binding::extensions;
use crate::script::class::StructSync;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, RurealValue};

/// 反射的 Unreal `FInstancedStruct`。
///
/// 从宿主读取的快照不能直接写回；请用 [`Self::get`] 解码后通过
/// [`Self::from_value`] 创建可写入的值。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FInstancedStruct {
    struct_path: String,
    bytes: Vec<u8>,
    can_write: bool,
}

impl FInstancedStruct {
    /// 空实例化结构体。
    pub fn new() -> Self {
        Self::default()
    }

    /// 由结构体路径与原始字节创建可写回宿主的值。
    ///
    /// # Safety
    ///
    /// 非空值的路径必须标识实际的引擎结构体，且字节必须是可由引擎逐字节
    /// 复制、独立存储与销毁的完整值。路径、大小和 POD 标记不能验证字段值、
    /// 指针来源或引用的生命周期。不可信字节应先解析为受支持的 Rust 类型，
    /// 再通过 [`Self::from_value`] 构造。
    pub unsafe fn from_bytes(struct_path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            struct_path: struct_path.into(),
            bytes: bytes.into(),
            can_write: true,
        }
    }

    /// A host snapshot may contain padding or state that cannot outlive the source.
    pub(crate) fn from_host_snapshot(struct_path: String, bytes: Vec<u8>) -> Self {
        Self {
            struct_path,
            bytes,
            can_write: false,
        }
    }

    /// 由逐字节兼容的 Rust 值创建实例化结构体。
    pub fn from_value<T: ScriptStructBlittable>(value: &T) -> Self {
        // SAFETY: the trait guarantees all bytes of a shared `T` are initialized.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                core::ptr::from_ref(value).cast::<u8>(),
                core::mem::size_of::<T>(),
            )
        };
        // SAFETY: the trait also guarantees these bytes are copyable by the engine at this path.
        unsafe { Self::from_bytes(T::ENGINE_PATH, bytes.to_vec()) }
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

    /// 复制为逐字节兼容的 Rust 值；路径或大小不匹配时返回 `None`。
    pub fn get<T: ScriptStructBlittable>(&self) -> Option<T> {
        if self.struct_path != T::ENGINE_PATH || self.bytes.len() != core::mem::size_of::<T>() {
            return None;
        }

        // SAFETY: an initialized, size-matched byte sequence is valid for `T` by contract.
        Some(unsafe { core::ptr::read_unaligned(self.bytes.as_ptr().cast::<T>()) })
    }

    /// 清空结构体。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn try_write_to_host(&self, object_id: u64, property_name: &str) -> bool {
        if !self.can_write || !self.is_valid() {
            return false;
        }

        // SAFETY: only `from_value` and the unsafe `from_bytes` authorize host writes.
        unsafe {
            extensions::write_instanced_struct(
                object_id,
                property_name,
                &self.struct_path,
                &self.bytes,
            )
        }
    }

    /// The keyed instanced-struct binding carries a UTF-8 property path. Include the
    /// dotted struct-field suffix so nested fields resolve to the same leaf the path
    /// describes. Container segments are not representable by that binding yet, so a
    /// segmented path fails closed instead of resolving a different root/field.
    fn host_path(path: &Path) -> Option<String> {
        let raw = path.as_raw();
        if raw.segment_count != 0 {
            return None;
        }

        let mut full = String::from(path.name());
        if !raw.field.is_null() {
            let field = unsafe { CStr::from_ptr(raw.field) }.to_str().ok()?;
            if field.is_empty() {
                return None;
            }
            if !full.is_empty() {
                full.push('.');
            }
            full.push_str(field);
        }

        (!full.is_empty()).then_some(full)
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
        let _ = self.try_sync_from_host(object_id, property_name);
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        match extensions::read_instanced_struct(object_id, property_name) {
            Some(value) => {
                *self = value;
                true
            }
            None => false,
        }
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let _ = self.try_sync_to_host(object_id, property_name);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        self.try_write_to_host(object_id, property_name)
    }
}

impl RurealValue for FInstancedStruct {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::try_read_property(object_id, path).unwrap_or_default()
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        let full_path = Self::host_path(path)?;
        extensions::read_instanced_struct(object_id, &full_path)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = self.try_write_property(object_id, path);
    }

    fn try_write_property(&self, object_id: u64, path: &Path) -> bool {
        match Self::host_path(path) {
            Some(full_path) => self.try_write_to_host(object_id, &full_path),
            None => false,
        }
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
    fn rejects_same_size_with_wrong_path() {
        // Synthetic payload: only exercise the Rust decoder, never pass it to the host.
        let instanced = FInstancedStruct {
            struct_path: "/Script/Example.Other".into(),
            bytes: vec![0; 8],
            can_write: false,
        };
        assert_eq!(instanced.get::<crate::script::int_vector::FIntPoint>(), None);
    }

    #[test]
    fn rejects_matching_path_with_wrong_size() {
        let instanced = FInstancedStruct {
            struct_path: "/Script/CoreUObject.IntPoint".into(),
            bytes: vec![0; 7],
            can_write: false,
        };
        assert_eq!(instanced.get::<crate::script::int_vector::FIntPoint>(), None);
    }

    #[test]
    fn accepts_all_initialized_bit_patterns_for_int_point() {
        // SAFETY: IntPoint consists of two native-endian signed words with no invalid bits.
        let instanced =
            unsafe { FInstancedStruct::from_bytes("/Script/CoreUObject.IntPoint", vec![0xff; 8]) };
        assert_eq!(
            instanced.get::<crate::script::int_vector::FIntPoint>(),
            Some(crate::script::int_vector::FIntPoint::new(-1, -1)),
        );
    }

    #[test]
    fn host_snapshot_can_be_decoded_but_not_written_back_directly() {
        use crate::script::int_vector::FIntPoint;

        let value = FIntPoint::new(3, 4);
        let encoded = FInstancedStruct::from_value(&value);
        let snapshot = FInstancedStruct::from_host_snapshot(
            encoded.struct_path().into(),
            encoded.bytes().to_vec(),
        );
        assert!(!snapshot.try_sync_to_host(0, "Value"));
        assert!(!snapshot.try_write_property(0, &Path::new("Value")));
        let decoded = snapshot.get::<FIntPoint>().unwrap();
        assert_eq!(decoded, value);
        assert!(FInstancedStruct::from_value(&decoded).can_write);
    }

    #[test]
    fn reset_clears_value() {
        let mut instanced =
            FInstancedStruct::from_value(&crate::script::int_vector::FIntPoint::new(0, 0));
        assert!(instanced.is_valid());
        instanced.reset();
        assert!(!instanced.is_valid());
        assert!(instanced.bytes().is_empty());
    }

    #[test]
    fn host_path_includes_dotted_struct_fields() {
        assert_eq!(
            FInstancedStruct::host_path(&Path::new("Root").with_field("Inner")).as_deref(),
            Some("Root.Inner"),
        );
        assert_eq!(
            FInstancedStruct::host_path(
                &Path::new("Root").with_field("Outer").with_field("Inner"),
            )
            .as_deref(),
            Some("Root.Outer.Inner"),
        );
        assert_eq!(
            FInstancedStruct::host_path(&Path::new("Root.Inner")).as_deref(),
            Some("Root.Inner"),
        );
    }

    #[test]
    fn container_segments_fail_closed_instead_of_dropping_the_path() {
        let path = Path::new("Root")
            .with_segment(sys::SCRIPT_TYPE_ARRAY, 0, sys::SCRIPT_SIDE_VALUE)
            .with_field("Inner");
        assert_eq!(FInstancedStruct::host_path(&path), None);
        assert!(
            !FInstancedStruct::from_value(&crate::script::int_vector::FIntPoint::new(1, 2))
                .try_write_property(0, &path)
        );
        assert!(FInstancedStruct::try_read_property(0, &path).is_none());
    }

    #[test]
    fn failed_host_read_is_distinct_from_a_default_value() {
        use crate::script::int_vector::FIntPoint;

        let value = FIntPoint::new(3, 4);
        let mut instanced = FInstancedStruct::from_value(&value);
        assert!(!instanced.try_sync_from_host(0, "Missing"));
        assert_eq!(instanced.get::<FIntPoint>(), Some(value));
        assert!(FInstancedStruct::try_read_property(0, &Path::new("Missing")).is_none());
    }
}
