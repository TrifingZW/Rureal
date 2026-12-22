//! 显式按名动态属性边界。
//!
//! 生成的动态结构体同步与成员包装器在这里集中构造运行时属性路径；静态脚本类
//! 字段应使用 [`crate::script::handle`] 的类型化句柄。本模块是生产代码中除
//! 句柄内部存储外唯一构造 [`Path::new`] 的位置。

use std::ffi::CString;

use crate::script::access;
use crate::script::value::{Path, RurealValue, SIDE_VALUE};

fn named_path(name: &str) -> Path {
    Path::new(name)
}

fn field_path(property_path: &str, field: &str) -> Path {
    Path::new(property_path).with_field(field)
}

/// 从动态属性路径读取值；失败返回 `None`。
pub fn try_read_property<T: RurealValue>(object_id: u64, property_path: &str) -> Option<T> {
    T::try_read_property(object_id, &named_path(property_path))
}

/// 从动态属性路径读取值；失败时沿用 [`RurealValue::read_property`] 的默认值。
pub fn read_property<T: RurealValue>(object_id: u64, property_path: &str) -> T {
    T::read_property(object_id, &named_path(property_path))
}

/// 向动态属性路径写入值；失败返回 `false`。
pub fn try_write_property<T: RurealValue>(object_id: u64, property_path: &str, value: &T) -> bool {
    value.try_write_property(object_id, &named_path(property_path))
}

/// 向动态属性路径写入值；忽略失败，保持旧兼容边界语义。
pub fn write_property<T: RurealValue>(object_id: u64, property_path: &str, value: &T) {
    value.write_property(object_id, &named_path(property_path));
}

/// 从动态属性路径下的结构体字段读取值；失败返回 `None`。
pub fn try_read_field<T: RurealValue>(
    object_id: u64,
    property_path: &str,
    field: &str,
) -> Option<T> {
    T::try_read_property(object_id, &field_path(property_path, field))
}

/// 从动态属性路径下的结构体字段读取值；失败时返回类型默认值。
pub fn read_field<T: RurealValue>(object_id: u64, property_path: &str, field: &str) -> T {
    T::read_property(object_id, &field_path(property_path, field))
}

/// 向动态属性路径下的结构体字段写入值；失败返回 `false`。
pub fn try_write_field<T: RurealValue>(
    object_id: u64,
    property_path: &str,
    field: &str,
    value: &T,
) -> bool {
    value.try_write_property(object_id, &field_path(property_path, field))
}

/// 向动态属性路径下的结构体字段写入值；忽略失败。
pub fn write_field<T: RurealValue>(object_id: u64, property_path: &str, field: &str, value: &T) {
    value.write_property(object_id, &field_path(property_path, field));
}

/// 在动态边界内借用 `property_path.field`，供递归容器访问复用路径。
pub fn with_field_path<T>(property_path: &str, field: &str, action: impl FnOnce(&Path) -> T) -> T {
    action(&field_path(property_path, field))
}

/// 向路径写入精确整数载荷；失败返回 `false`。
pub(crate) fn try_write_path_bits(object_id: u64, path: &Path, kind: u32, value: u64) -> bool {
    access::try_set_element_bits(object_id, path, 0, kind, SIDE_VALUE, value)
}

/// 向路径写入数值载荷；失败返回 `false`。
pub(crate) fn try_write_path_number(object_id: u64, path: &Path, kind: u32, value: f64) -> bool {
    access::try_set_element_number(object_id, path, 0, kind, SIDE_VALUE, value)
}

/// 向路径写入文本载荷；失败返回 `false`。
pub(crate) fn try_write_path_string(object_id: u64, path: &Path, kind: u32, value: &str) -> bool {
    access::try_set_element_string(object_id, path, 0, kind, SIDE_VALUE, value)
}

/// 向动态属性路径下的字段写入精确整数载荷；失败返回 `false`。
pub(crate) fn try_write_field_bits(
    object_id: u64,
    property_path: &str,
    field: &str,
    kind: u32,
    value: u64,
) -> bool {
    with_field_path(property_path, field, |path| try_write_path_bits(object_id, path, kind, value))
}

/// 向动态属性路径下的字段写入数值载荷；失败返回 `false`。
pub(crate) fn try_write_field_number(
    object_id: u64,
    property_path: &str,
    field: &str,
    kind: u32,
    value: f64,
) -> bool {
    with_field_path(property_path, field, |path| {
        try_write_path_number(object_id, path, kind, value)
    })
}

/// 向动态属性路径下的字段写入文本载荷；失败返回 `false`。
pub(crate) fn try_write_field_string(
    object_id: u64,
    property_path: &str,
    field: &str,
    kind: u32,
    value: &str,
) -> bool {
    with_field_path(property_path, field, |path| {
        try_write_path_string(object_id, path, kind, value)
    })
}

/// 动态 optional 属性当前是否持有值。
pub fn try_is_optional_set(object_id: u64, property_path: &str) -> Option<bool> {
    if CString::new(property_path).is_err() {
        return None;
    }
    access::try_is_optional_set(object_id, &named_path(property_path))
}

/// 清空动态 optional 属性；缺少绑定、名称非法或宿主拒绝时返回 `false`。
pub fn try_clear_optional(object_id: u64, property_path: &str) -> bool {
    if CString::new(property_path).is_err() {
        return false;
    }
    access::try_clear_optional(object_id, &named_path(property_path))
}
