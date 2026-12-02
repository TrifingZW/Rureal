//! 生成的类同步所使用的结构体字段访问器。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;

/// 由 `#[ustruct]` 导出的引擎元数据，供按值传递的函数参数与返回值使用。
pub trait ScriptStructInfo {
    /// 发送给宿主的逻辑类型名。
    const ENGINE_NAME: &'static str;
    /// 已注册结构体的完整对象路径。
    const ENGINE_PATH: &'static str;
    /// 静态描述符中使用的 NUL 结尾路径指针。
    const ENGINE_PATH_PTR: *const c_char;
}

/// 标记 Rust 结构体的内存布局与引擎反射布局逐字节兼容。
///
/// 只有字段全部为数值、字节、对象、类、接口或逐字节兼容的嵌套结构体时，
/// `#[ustruct]` 才会实现该 trait。按值传递的引擎函数参数与返回值要求此约束。
pub trait ScriptStructBlittable: Copy {}

fn read_number(object_id: u64, property: &str, field: &str, kind: u32) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };
    let (Ok(property), Ok(field)) = (CString::new(property), CString::new(field)) else {
        return 0.0;
    };

    // SAFETY: 宿主按名称解析该结构体属性与字段。
    unsafe {
        (reflection.get_struct_field_number)(object_id, property.as_ptr(), field.as_ptr(), kind)
    }
}

fn write_number(object_id: u64, property: &str, field: &str, kind: u32, value: f64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let (Ok(property), Ok(field)) = (CString::new(property), CString::new(field)) else {
        return false;
    };

    // SAFETY: 与 `read_number` 相同。
    unsafe {
        (reflection.set_struct_field_number)(
            object_id,
            property.as_ptr(),
            field.as_ptr(),
            kind,
            value,
        )
    }
}

/// 读取 `i32` 字段。
pub fn get_i32(object_id: u64, property: &str, field: &str) -> i32 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_INT32) as i32
}

/// 写入 `i32` 字段。
pub fn set_i32(object_id: u64, property: &str, field: &str, value: i32) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_INT32, f64::from(value))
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
    read_number(object_id, property, field, sys::SCRIPT_TYPE_BOOL) != 0.0
}

/// 写入 `bool` 字段。
pub fn set_bool(object_id: u64, property: &str, field: &str, value: bool) -> bool {
    write_number(
        object_id,
        property,
        field,
        sys::SCRIPT_TYPE_BOOL,
        if value {
            1.0
        } else {
            0.0
        },
    )
}

/// 读取 `u8` 字段。
pub fn get_u8(object_id: u64, property: &str, field: &str) -> u8 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_UINT8) as u8
}

/// 写入 `u8` 字段。
pub fn set_u8(object_id: u64, property: &str, field: &str, value: u8) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_UINT8, f64::from(value))
}

/// 读取 `i16` 字段。
pub fn get_i16(object_id: u64, property: &str, field: &str) -> i16 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_INT16) as i16
}

/// 写入 `i16` 字段。
pub fn set_i16(object_id: u64, property: &str, field: &str, value: i16) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_INT16, f64::from(value))
}

/// 读取 `u16` 字段。
pub fn get_u16(object_id: u64, property: &str, field: &str) -> u16 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_UINT16) as u16
}

/// 写入 `u16` 字段。
pub fn set_u16(object_id: u64, property: &str, field: &str, value: u16) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_UINT16, f64::from(value))
}

/// 读取 `i64` 字段。
pub fn get_i64(object_id: u64, property: &str, field: &str) -> i64 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_INT64) as i64
}

/// 写入 `i64` 字段。
pub fn set_i64(object_id: u64, property: &str, field: &str, value: i64) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_INT64, value as f64)
}

/// 读取 `u64` 字段。
pub fn get_u64(object_id: u64, property: &str, field: &str) -> u64 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_UINT64) as u64
}

/// 写入 `u64` 字段。
pub fn set_u64(object_id: u64, property: &str, field: &str, value: u64) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_UINT64, value as f64)
}

/// 读取 `i8` 字段。
pub fn get_i8(object_id: u64, property: &str, field: &str) -> i8 {
    read_number(object_id, property, field, sys::SCRIPT_TYPE_INT8) as i8
}

/// 写入 `i8` 字段。
pub fn set_i8(object_id: u64, property: &str, field: &str, value: i8) -> bool {
    write_number(object_id, property, field, sys::SCRIPT_TYPE_INT8, f64::from(value))
}

/// 读取字符串字段。
pub fn get_string(object_id: u64, property: &str, field: &str) -> String {
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };
    let (Ok(property), Ok(field)) = (CString::new(property), CString::new(field)) else {
        return String::new();
    };

    // SAFETY: 先探测容量，再进行限定范围的拷贝。
    let needed = unsafe {
        (reflection.get_struct_field_string)(
            object_id,
            property.as_ptr(),
            field.as_ptr(),
            ptr::null_mut(),
            0,
        )
    };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.get_struct_field_string)(
            object_id,
            property.as_ptr(),
            field.as_ptr(),
            buffer.as_mut_ptr() as *mut c_char,
            buffer.len() as i32,
        )
    };
    if written < 0 {
        return String::new();
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).unwrap_or_default()
}

/// 写入字符串字段。
pub fn set_string(object_id: u64, property: &str, field: &str, value: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let (Ok(property), Ok(field), Ok(value)) =
        (CString::new(property), CString::new(field), CString::new(value))
    else {
        return false;
    };

    // SAFETY: 宿主会把 UTF-8 值拷贝到 FString 字段中。
    unsafe {
        (reflection.set_struct_field_string)(
            object_id,
            property.as_ptr(),
            field.as_ptr(),
            value.as_ptr(),
        )
    }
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
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let (Ok(property), Ok(field)) = (CString::new(property), CString::new(field)) else {
        return 0;
    };

    // SAFETY: 与 `read_number` 相同。
    unsafe { (reflection.get_struct_field_object)(object_id, property.as_ptr(), field.as_ptr()) }
}

/// 写入对象字段 id。
pub fn set_object(object_id: u64, property: &str, field: &str, value: u64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let (Ok(property), Ok(field)) = (CString::new(property), CString::new(field)) else {
        return false;
    };

    // SAFETY: 与 `read_number` 相同。
    unsafe {
        (reflection.set_struct_field_object)(object_id, property.as_ptr(), field.as_ptr(), value)
    }
}
