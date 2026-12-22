//! 生成的类同步所使用的结构体字段访问器。

use core::ffi::c_char;

use rureal_sys as sys;

use crate::script::convert::{
    try_read_struct_field_bits, try_read_struct_field_number, try_read_struct_field_object,
    try_read_struct_field_string, try_write_struct_field_bits, try_write_struct_field_number,
    try_write_struct_field_object, try_write_struct_field_string,
};

/// 由 `#[ustruct]` 导出的引擎元数据，供按值传递的函数参数与返回值使用。
pub trait ScriptStructInfo {
    /// 发送给宿主的逻辑类型名。
    const ENGINE_NAME: &'static str;
    /// 已注册结构体的完整对象路径。
    const ENGINE_PATH: &'static str;
    /// 静态描述符中使用的 NUL 结尾路径指针。
    const ENGINE_PATH_PTR: *const c_char;
}

/// 标记可按原始字节在 Rust 与引擎之间双向拷贝的结构体。
///
/// `Copy` 与 `#[ustruct]` 均不保证此契约；需在审查布局后显式选择启用。
///
/// # Safety
///
/// - `ScriptStructInfo` 中的路径及其 C 字符串须指向同一个引擎结构体。
///   在支持的目标上，Rust 和引擎的大小、对齐、字段偏移和字段表示必须一致。
/// - Rust 表示不得包含隐式填充或未初始化字节；读取整个值的字节必须安全。
/// - 任意等长的已初始化字节都必须构成有效的 Rust 值，包括其安全 API 所
///   依赖的不变量。不得包含引用、受限判别值、依赖指针来源的值或所有权状态。
/// - 将有效的 Rust 值逐字节复制到引擎槽位必须安全，不得需要额外的构造、
///   销毁、引用跟踪或其他转换。
///
/// ```compile_fail,E0200
/// use rureal_core::script::structure::{ScriptStructBlittable, ScriptStructInfo};
///
/// #[derive(Clone, Copy)]
/// struct CopyOnly(bool);
///
/// impl ScriptStructInfo for CopyOnly {
///     const ENGINE_NAME: &'static str = "CopyOnly";
///     const ENGINE_PATH: &'static str = "/Script/Example.CopyOnly";
///     const ENGINE_PATH_PTR: *const core::ffi::c_char = c"/Script/Example.CopyOnly".as_ptr();
/// }
///
/// impl ScriptStructBlittable for CopyOnly {}
/// ```
pub unsafe trait ScriptStructBlittable: ScriptStructInfo + Copy {}

fn read_number(object_id: u64, property: &str, field: &str, kind: u32) -> f64 {
    try_read_struct_field_number(object_id, property, field, kind).unwrap_or(0.0)
}

fn write_number(object_id: u64, property: &str, field: &str, kind: u32, value: f64) -> bool {
    try_write_struct_field_number(object_id, property, field, kind, value).is_ok()
}

fn read_bits(object_id: u64, property: &str, field: &str, kind: u32) -> u64 {
    try_read_bits(object_id, property, field, kind).unwrap_or(0)
}

fn try_read_bits(object_id: u64, property: &str, field: &str, kind: u32) -> Option<u64> {
    try_read_struct_field_bits(object_id, property, field, kind).ok()
}

fn write_bits(object_id: u64, property: &str, field: &str, kind: u32, value: u64) -> bool {
    try_write_struct_field_bits(object_id, property, field, kind, value).is_ok()
}

/// 读取 `i32` 字段。
pub fn get_i32(object_id: u64, property: &str, field: &str) -> i32 {
    try_get_i32(object_id, property, field).unwrap_or(0)
}

/// 读取 `i32` 字段；种类不匹配或字段不可达时返回 `None`。
pub fn try_get_i32(object_id: u64, property: &str, field: &str) -> Option<i32> {
    try_read_bits(object_id, property, field, sys::SCRIPT_TYPE_INT32).map(|bits| bits as i32)
}

/// 写入 `i32` 字段。
pub fn set_i32(object_id: u64, property: &str, field: &str, value: i32) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_INT32, value as i64 as u64)
}

/// 读取 `u32` 字段。
pub fn get_u32(object_id: u64, property: &str, field: &str) -> u32 {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT32) as u32
}

/// 写入 `u32` 字段。
pub fn set_u32(object_id: u64, property: &str, field: &str, value: u32) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT32, u64::from(value))
}

/// 读取 `f32` 字段。
pub fn get_f32(object_id: u64, property: &str, field: &str) -> f32 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_FLOAT) as f32
}

/// 写入 `f32` 字段。
pub fn set_f32(object_id: u64, property: &str, field: &str, value: f32) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_FLOAT, f64::from(value))
}

/// 读取 `f64` 字段。
pub fn get_f64(object_id: u64, property: &str, field: &str) -> f64 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_DOUBLE)
}

/// 写入 `f64` 字段。
pub fn set_f64(object_id: u64, property: &str, field: &str, value: f64) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_DOUBLE, value)
}

/// 读取 `bool` 字段。
pub fn get_bool(object_id: u64, property: &str, field: &str) -> bool {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_BOOL) != 0
}

/// 写入 `bool` 字段。
pub fn set_bool(object_id: u64, property: &str, field: &str, value: bool) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_BOOL, u64::from(value))
}

/// 读取 `u8` 字段。
pub fn get_u8(object_id: u64, property: &str, field: &str) -> u8 {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT8) as u8
}

/// 写入 `u8` 字段。
pub fn set_u8(object_id: u64, property: &str, field: &str, value: u8) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT8, u64::from(value))
}

/// 读取 `i16` 字段。
pub fn get_i16(object_id: u64, property: &str, field: &str) -> i16 {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_INT16) as i16
}

/// 写入 `i16` 字段。
pub fn set_i16(object_id: u64, property: &str, field: &str, value: i16) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_INT16, value as i64 as u64)
}

/// 读取 `u16` 字段。
pub fn get_u16(object_id: u64, property: &str, field: &str) -> u16 {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT16) as u16
}

/// 写入 `u16` 字段。
pub fn set_u16(object_id: u64, property: &str, field: &str, value: u16) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT16, u64::from(value))
}

/// 读取 `i64` 字段。
pub fn get_i64(object_id: u64, property: &str, field: &str) -> i64 {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_INT64) as i64
}

/// 写入 `i64` 字段。
pub fn set_i64(object_id: u64, property: &str, field: &str, value: i64) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_INT64, value as u64)
}

/// 读取 `u64` 字段。
pub fn get_u64(object_id: u64, property: &str, field: &str) -> u64 {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT64)
}

/// 写入 `u64` 字段。
pub fn set_u64(object_id: u64, property: &str, field: &str, value: u64) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_UINT64, value)
}

/// 读取 `i8` 字段。
pub fn get_i8(object_id: u64, property: &str, field: &str) -> i8 {
    read_bits(object_id, property, field, sys::SCRIPT_TYPE_INT8) as i8
}

/// 写入 `i8` 字段。
pub fn set_i8(object_id: u64, property: &str, field: &str, value: i8) -> bool {
    write_bits(object_id, property, field, sys::SCRIPT_TYPE_INT8, value as i64 as u64)
}

/// 读取字符串字段。
pub fn get_string(object_id: u64, property: &str, field: &str) -> String {
    try_read_struct_field_string(object_id, property, field).unwrap_or_default()
}

/// 写入字符串字段。
pub fn set_string(object_id: u64, property: &str, field: &str, value: &str) -> bool {
    try_write_struct_field_string(object_id, property, field, value).is_ok()
}

/// 读取 `FName` 字段。
pub fn get_name(object_id: u64, property: &str, field: &str) -> String {
    get_string(object_id, property, field)
}

/// 写入 `FName` 字段。
pub fn set_name(object_id: u64, property: &str, field: &str, value: &str) -> bool {
    set_string(object_id, property, field, value)
}

/// 读取 `FText` 字段。
pub fn get_text(object_id: u64, property: &str, field: &str) -> String {
    get_string(object_id, property, field)
}

/// 写入 `FText` 字段。
pub fn set_text(object_id: u64, property: &str, field: &str, value: &str) -> bool {
    set_string(object_id, property, field, value)
}

/// 读取软对象/软类路径字段。
pub fn get_soft_path(object_id: u64, property: &str, field: &str) -> String {
    get_string(object_id, property, field)
}

/// 写入软对象/软类路径字段。
pub fn set_soft_path(object_id: u64, property: &str, field: &str, value: &str) -> bool {
    set_string(object_id, property, field, value)
}

/// 读取对象字段 id。
pub fn get_object(object_id: u64, property: &str, field: &str) -> u64 {
    try_read_struct_field_object(object_id, property, field).unwrap_or(0)
}

/// 写入对象字段 id。
pub fn set_object(object_id: u64, property: &str, field: &str, value: u64) -> bool {
    try_write_struct_field_object(object_id, property, field, value).is_ok()
}
