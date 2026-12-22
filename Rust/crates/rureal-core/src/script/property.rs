//! 生成的类同步所使用的属性访问器。
use rureal_sys as sys;

use crate::script::convert::{
    try_read_bits, try_read_number, try_read_object, try_read_string, try_write_bits,
    try_write_number, try_write_object, try_write_string,
};

/// 读取 `i32` 属性。
pub fn get_i32(object_id: u64, name: &str) -> i32 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_INT32).unwrap_or_default() as i32
}

/// 写入 `i32` 属性。
pub fn set_i32(object_id: u64, name: &str, value: i32) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_INT32, value as i64 as u64).is_ok()
}

/// 读取 `u32` 属性。
pub fn get_u32(object_id: u64, name: &str) -> u32 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_UINT32).unwrap_or_default() as u32
}

/// 写入 `u32` 属性。
pub fn set_u32(object_id: u64, name: &str, value: u32) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_UINT32, u64::from(value)).is_ok()
}

/// 读取 `f32` 属性。
pub fn get_f32(object_id: u64, name: &str) -> f32 {
    try_read_number(object_id, name, sys::SCRIPT_TYPE_FLOAT).unwrap_or_default() as f32
}

/// 写入 `f32` 属性。
pub fn set_f32(object_id: u64, name: &str, value: f32) -> bool {
    try_write_number(object_id, name, sys::SCRIPT_TYPE_FLOAT, f64::from(value)).is_ok()
}

/// 读取 `f64` 属性。
pub fn get_f64(object_id: u64, name: &str) -> f64 {
    try_read_number(object_id, name, sys::SCRIPT_TYPE_DOUBLE).unwrap_or_default()
}

/// 写入 `f64` 属性。
pub fn set_f64(object_id: u64, name: &str, value: f64) -> bool {
    try_write_number(object_id, name, sys::SCRIPT_TYPE_DOUBLE, value).is_ok()
}

/// 读取 `bool` 属性。
pub fn get_bool(object_id: u64, name: &str) -> bool {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_BOOL).unwrap_or_default() != 0
}

/// 写入 `bool` 属性。
pub fn set_bool(object_id: u64, name: &str, value: bool) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_BOOL, u64::from(value)).is_ok()
}

/// 读取 `u8` 属性。
pub fn get_u8(object_id: u64, name: &str) -> u8 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_UINT8).unwrap_or_default() as u8
}

/// 写入 `u8` 属性。
pub fn set_u8(object_id: u64, name: &str, value: u8) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_UINT8, u64::from(value)).is_ok()
}

/// 读取 `i16` 属性。
pub fn get_i16(object_id: u64, name: &str) -> i16 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_INT16).unwrap_or_default() as i16
}

/// 写入 `i16` 属性。
pub fn set_i16(object_id: u64, name: &str, value: i16) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_INT16, value as i64 as u64).is_ok()
}

/// 读取 `u16` 属性。
pub fn get_u16(object_id: u64, name: &str) -> u16 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_UINT16).unwrap_or_default() as u16
}

/// 写入 `u16` 属性。
pub fn set_u16(object_id: u64, name: &str, value: u16) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_UINT16, u64::from(value)).is_ok()
}

/// 读取 `i64` 属性。
pub fn get_i64(object_id: u64, name: &str) -> i64 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_INT64).unwrap_or_default() as i64
}

/// 写入 `i64` 属性。
pub fn set_i64(object_id: u64, name: &str, value: i64) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_INT64, value as u64).is_ok()
}

/// 读取 `u64` 属性。
pub fn get_u64(object_id: u64, name: &str) -> u64 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_UINT64).unwrap_or_default()
}

/// 写入 `u64` 属性。
pub fn set_u64(object_id: u64, name: &str, value: u64) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_UINT64, value).is_ok()
}

/// 读取 `i8` 属性。
pub fn get_i8(object_id: u64, name: &str) -> i8 {
    try_read_bits(object_id, name, sys::SCRIPT_TYPE_INT8).unwrap_or_default() as i8
}

/// 写入 `i8` 属性。
pub fn set_i8(object_id: u64, name: &str, value: i8) -> bool {
    try_write_bits(object_id, name, sys::SCRIPT_TYPE_INT8, value as i64 as u64).is_ok()
}

/// 读取 `String` 属性。
pub fn get_string(object_id: u64, name: &str) -> String {
    try_read_string(object_id, name).unwrap_or_default()
}

/// 写入 `String` 属性。
pub fn set_string(object_id: u64, name: &str, value: &str) -> bool {
    try_write_string(object_id, name, value).is_ok()
}

/// 读取 `FName` 属性。
pub fn get_name(object_id: u64, name: &str) -> String {
    try_read_string(object_id, name).unwrap_or_default()
}

/// 写入 `FName` 属性。
pub fn set_name(object_id: u64, name: &str, value: &str) -> bool {
    try_write_string(object_id, name, value).is_ok()
}

/// 读取 `FText` 属性。
pub fn get_text(object_id: u64, name: &str) -> String {
    try_read_string(object_id, name).unwrap_or_default()
}

/// 写入 `FText` 属性。
pub fn set_text(object_id: u64, name: &str, value: &str) -> bool {
    try_write_string(object_id, name, value).is_ok()
}

/// 读取软对象/软类路径属性。
pub fn get_soft_path(object_id: u64, name: &str) -> String {
    try_read_string(object_id, name).unwrap_or_default()
}

/// 写入软对象/软类路径属性。
pub fn set_soft_path(object_id: u64, name: &str, value: &str) -> bool {
    try_write_string(object_id, name, value).is_ok()
}

/// 具名 optional 属性当前是否持有值。
pub fn is_optional_set(object_id: u64, name: &str) -> bool {
    crate::script::dynamic::try_is_optional_set(object_id, name) == Some(true)
}

/// 清空具名 optional 属性。
pub fn clear_optional(object_id: u64, name: &str) -> bool {
    crate::script::dynamic::try_clear_optional(object_id, name)
}

/// 读取对象属性 id；0 表示空。
pub fn get_object(object_id: u64, name: &str) -> u64 {
    try_read_object(object_id, name).unwrap_or_default()
}

/// 写入对象属性 id；0 会清除引用。
pub fn set_object(object_id: u64, name: &str, value: u64) -> bool {
    try_write_object(object_id, name, value).is_ok()
}
