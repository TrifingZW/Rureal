//! 生成的类同步所使用的属性访问器。
use std::ffi::CString;

use crate::binds;
use crate::script::convert::{
    read_bits, read_number, read_object, read_string, write_bits, write_number, write_object,
    write_string,
};
use rureal_sys as sys;

/// 读取 `i32` 属性。
pub fn get_i32(object_id: u64, name: &str) -> i32 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_INT32) as i32
}

/// 写入 `i32` 属性。
pub fn set_i32(object_id: u64, name: &str, value: i32) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_INT32, value as i64 as u64)
}

/// 读取 `u32` 属性。
pub fn get_u32(object_id: u64, name: &str) -> u32 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_UINT32) as u32
}

/// 写入 `u32` 属性。
pub fn set_u32(object_id: u64, name: &str, value: u32) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_UINT32, u64::from(value))
}

/// 读取 `f32` 属性。
pub fn get_f32(object_id: u64, name: &str) -> f32 {
    read_number(object_id, name, sys::SCRIPT_TYPE_FLOAT) as f32
}

/// 写入 `f32` 属性。
pub fn set_f32(object_id: u64, name: &str, value: f32) -> bool {
    write_number(object_id, name, sys::SCRIPT_TYPE_FLOAT, f64::from(value))
}

/// 读取 `f64` 属性。
pub fn get_f64(object_id: u64, name: &str) -> f64 {
    read_number(object_id, name, sys::SCRIPT_TYPE_DOUBLE)
}

/// 写入 `f64` 属性。
pub fn set_f64(object_id: u64, name: &str, value: f64) -> bool {
    write_number(object_id, name, sys::SCRIPT_TYPE_DOUBLE, value)
}

/// 读取 `bool` 属性。
pub fn get_bool(object_id: u64, name: &str) -> bool {
    read_bits(object_id, name, sys::SCRIPT_TYPE_BOOL) != 0
}

/// 写入 `bool` 属性。
pub fn set_bool(object_id: u64, name: &str, value: bool) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_BOOL, u64::from(value))
}

/// 读取 `u8` 属性。
pub fn get_u8(object_id: u64, name: &str) -> u8 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_UINT8) as u8
}

/// 写入 `u8` 属性。
pub fn set_u8(object_id: u64, name: &str, value: u8) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_UINT8, u64::from(value))
}

/// 读取 `i16` 属性。
pub fn get_i16(object_id: u64, name: &str) -> i16 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_INT16) as i16
}

/// 写入 `i16` 属性。
pub fn set_i16(object_id: u64, name: &str, value: i16) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_INT16, value as i64 as u64)
}

/// 读取 `u16` 属性。
pub fn get_u16(object_id: u64, name: &str) -> u16 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_UINT16) as u16
}

/// 写入 `u16` 属性。
pub fn set_u16(object_id: u64, name: &str, value: u16) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_UINT16, u64::from(value))
}

/// 读取 `i64` 属性。
pub fn get_i64(object_id: u64, name: &str) -> i64 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_INT64) as i64
}

/// 写入 `i64` 属性。
pub fn set_i64(object_id: u64, name: &str, value: i64) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_INT64, value as u64)
}

/// 读取 `u64` 属性。
pub fn get_u64(object_id: u64, name: &str) -> u64 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_UINT64)
}

/// 写入 `u64` 属性。
pub fn set_u64(object_id: u64, name: &str, value: u64) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_UINT64, value)
}

/// 读取 `i8` 属性。
pub fn get_i8(object_id: u64, name: &str) -> i8 {
    read_bits(object_id, name, sys::SCRIPT_TYPE_INT8) as i8
}

/// 写入 `i8` 属性。
pub fn set_i8(object_id: u64, name: &str, value: i8) -> bool {
    write_bits(object_id, name, sys::SCRIPT_TYPE_INT8, value as i64 as u64)
}

/// 读取 `String` 属性。
pub fn get_string(object_id: u64, name: &str) -> String {
    read_string(object_id, name)
}

/// 写入 `String` 属性。
pub fn set_string(object_id: u64, name: &str, value: &str) -> bool {
    write_string(object_id, name, value)
}

/// 读取 `FName` 属性。
pub fn get_name(object_id: u64, name: &str) -> String {
    read_string(object_id, name)
}

/// 写入 `FName` 属性。
pub fn set_name(object_id: u64, name: &str, value: &str) -> bool {
    write_string(object_id, name, value)
}

/// 读取 `FText` 属性。
pub fn get_text(object_id: u64, name: &str) -> String {
    read_string(object_id, name)
}

/// 写入 `FText` 属性。
pub fn set_text(object_id: u64, name: &str, value: &str) -> bool {
    write_string(object_id, name, value)
}

/// 读取软对象/软类路径属性。
pub fn get_soft_path(object_id: u64, name: &str) -> String {
    read_string(object_id, name)
}

/// 写入软对象/软类路径属性。
pub fn set_soft_path(object_id: u64, name: &str, value: &str) -> bool {
    write_string(object_id, name, value)
}

/// 具名 optional 属性当前是否持有值。
pub fn is_optional_set(object_id: u64, name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 宿主按名称解析该 optional 属性。
    unsafe { (reflection.is_property_optional_set)(object_id, name.as_ptr()) }
}

/// 清空具名 optional 属性。
pub fn clear_optional(object_id: u64, name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 宿主按名称解析该 optional 属性。
    unsafe { (reflection.clear_property_optional)(object_id, name.as_ptr()) }
}

/// 读取对象属性 id；0 表示空。
pub fn get_object(object_id: u64, name: &str) -> u64 {
    read_object(object_id, name)
}

/// 写入对象属性 id；0 会清除引用。
pub fn set_object(object_id: u64, name: &str, value: u64) -> bool {
    write_object(object_id, name, value)
}
