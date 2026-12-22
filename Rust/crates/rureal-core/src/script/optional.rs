//! 反射 `TOptional` 属性与字段支持。
//!
//! `Option<T>` 复用 [`RurealValue`] 的路径访问：读取时先探测 optional 是否已设置，
//! 写入时由宿主在暂存值中解码 `Some` 或 `None`，不预先修改原属性。

use crate::script::access;
use crate::script::value::{
    Path, PropertyReadSchema, PropertyValueEncoder, RurealValue, warn_write_failure,
};

impl<T: RurealValue> RurealValue for Option<T> {
    const KIND: u32 = rureal_sys::SCRIPT_TYPE_OPTIONAL;
    const CONTAINS_SCRIPT_ENUM: bool = T::CONTAINS_SCRIPT_ENUM;
    const PROPERTY_READ_SCHEMA: PropertyReadSchema =
        PropertyReadSchema::container(Self::KIND, &T::PROPERTY_READ_SCHEMA, None);

    fn read_property(object_id: u64, path: &Path) -> Self {
        if !access::try_is_optional_set(object_id, path).unwrap_or(false) {
            return None;
        }

        T::try_read_property(object_id, path)
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        match access::checked_container_state::<Self>(object_id, path)? {
            0 => Some(None),
            1 => T::try_read_property(object_id, path).map(Some),
            _ => None,
        }
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        if !self.try_write_property(object_id, path) {
            warn_write_failure::<Self>(object_id, path);
        }
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| match self {
            Some(value) => encoder.value(value),
            None => true,
        })
    }
}
