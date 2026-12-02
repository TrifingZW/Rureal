//! 反射 `TOptional` 属性与字段支持。
//!
//! `Option<T>` 复用 [`RurealValue`] 的路径访问：读取时先探测 optional 是否已设置，
//! 写入 `Some` 时由宿主路径写入自动标记已设置，写入 `None` 时清除 optional。

use crate::script::access;
use crate::script::value::{Path, RurealValue};

impl<T: RurealValue> RurealValue for Option<T> {
    const KIND: u32 = rureal_sys::SCRIPT_TYPE_OPTIONAL;

    fn read_property(object_id: u64, path: &Path) -> Self {
        if !access::is_optional_set(object_id, path) {
            return None;
        }

        Some(T::read_property(object_id, path))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        match self {
            Some(value) => value.write_property(object_id, path),
            None => {
                let _ = access::clear_optional(object_id, path);
            }
        }
    }
}
