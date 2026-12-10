//! 生成的类同步所使用的集合属性访问器。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use super::value::OwnedScriptValue;
use crate::binds;

/// 具名集合属性中的元素数量。
pub fn length(object_id: u64, name: &str) -> i32 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 宿主按名称解析该集合属性。
    unsafe { (reflection.get_set_length)(object_id, name.as_ptr()) }
}

fn get_number(object_id: u64, name: &str, index: i32, kind: u32) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };
    let Ok(name) = CString::new(name) else {
        return 0.0;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.get_set_element_number)(object_id, name.as_ptr(), index, kind) }
}

/// 读取一个 `i32` 元素。
pub fn get_i32(object_id: u64, name: &str, index: i32) -> i32 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_INT32) as i32
}

/// 读取一个 `f32` 元素。
pub fn get_f32(object_id: u64, name: &str, index: i32) -> f32 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_FLOAT) as f32
}

/// 读取一个 `f64` 元素。
pub fn get_f64(object_id: u64, name: &str, index: i32) -> f64 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_DOUBLE)
}

/// 读取一个 `bool` 元素。
pub fn get_bool(object_id: u64, name: &str, index: i32) -> bool {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_BOOL) != 0.0
}

/// 读取一个 `u8` 元素。
pub fn get_u8(object_id: u64, name: &str, index: i32) -> u8 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_UINT8) as u8
}

/// 读取一个字符串元素。
pub fn get_string(object_id: u64, name: &str, index: i32) -> String {
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };
    let Ok(name) = CString::new(name) else {
        return String::new();
    };

    // SAFETY: 先探测容量，再进行限定范围的拷贝。
    let needed = unsafe {
        (reflection.get_set_element_string)(object_id, name.as_ptr(), index, ptr::null_mut(), 0)
    };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.get_set_element_string)(
            object_id,
            name.as_ptr(),
            index,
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

/// 读取对象元素 id。
pub fn get_object(object_id: u64, name: &str, index: i32) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.get_set_element_object)(object_id, name.as_ptr(), index) }
}

/// 移除所有元素。
pub fn clear(object_id: u64, name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.clear_set)(object_id, name.as_ptr()) }
}

/// 添加一个元素。宿主在返回前复制该元素。
///
/// ```compile_fail,E0308
/// use rureal_core::script::{ScriptValue, set};
/// let raw = ScriptValue::default();
/// set::add(0, "Entries", &raw);
/// ```
pub fn add(object_id: u64, name: &str, value: &OwnedScriptValue) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 名称及拥有式值均借用至宿主完成同步复制。
    unsafe { (reflection.add_set_value)(object_id, name.as_ptr(), &value.as_value()) }
}
