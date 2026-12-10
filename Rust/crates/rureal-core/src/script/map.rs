//! 生成的类同步所使用的映射属性访问器。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;
use crate::script::value::OwnedScriptValue;

/// 具名映射属性中的条目数量。
pub fn length(object_id: u64, name: &str) -> i32 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 宿主按名称解析该映射属性。
    unsafe { (reflection.get_map_length)(object_id, name.as_ptr()) }
}

fn get_number(object_id: u64, name: &str, index: i32, kind: u32, key: bool) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };
    let Ok(name) = CString::new(name) else {
        return 0.0;
    };

    // SAFETY: 与 `length` 相同。
    if key {
        unsafe { (reflection.get_map_key_number)(object_id, name.as_ptr(), index, kind) }
    } else {
        unsafe { (reflection.get_map_value_number)(object_id, name.as_ptr(), index, kind) }
    }
}

macro_rules! map_getters {
    ($prefix:ident, $key:expr) => {
        /// 读取一个 `i32` 值。
        pub fn $prefix(object_id: u64, name: &str, index: i32) -> i32 {
            get_number(object_id, name, index, sys::SCRIPT_TYPE_INT32, $key) as i32
        }
    };
}

map_getters!(get_key_i32, true);
map_getters!(get_value_i32, false);

/// 读取一个 `f32` 键。
pub fn get_key_f32(object_id: u64, name: &str, index: i32) -> f32 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_FLOAT, true) as f32
}

/// 读取一个 `f64` 键。
pub fn get_key_f64(object_id: u64, name: &str, index: i32) -> f64 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_DOUBLE, true)
}

/// 读取一个 `bool` 键。
pub fn get_key_bool(object_id: u64, name: &str, index: i32) -> bool {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_BOOL, true) != 0.0
}

/// 读取一个 `u8` 键。
pub fn get_key_u8(object_id: u64, name: &str, index: i32) -> u8 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_UINT8, true) as u8
}

/// 读取一个 `f32` 值。
pub fn get_value_f32(object_id: u64, name: &str, index: i32) -> f32 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_FLOAT, false) as f32
}

/// 读取一个 `f64` 值。
pub fn get_value_f64(object_id: u64, name: &str, index: i32) -> f64 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_DOUBLE, false)
}

/// 读取一个 `bool` 值。
pub fn get_value_bool(object_id: u64, name: &str, index: i32) -> bool {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_BOOL, false) != 0.0
}

/// 读取一个 `u8` 值。
pub fn get_value_u8(object_id: u64, name: &str, index: i32) -> u8 {
    get_number(object_id, name, index, sys::SCRIPT_TYPE_UINT8, false) as u8
}

fn get_string(object_id: u64, name: &str, index: i32, key: bool) -> String {
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };
    let Ok(name) = CString::new(name) else {
        return String::new();
    };

    // SAFETY: 先探测容量，再进行限定范围的拷贝。
    let needed = unsafe {
        if key {
            (reflection.get_map_key_string)(object_id, name.as_ptr(), index, ptr::null_mut(), 0)
        } else {
            (reflection.get_map_value_string)(object_id, name.as_ptr(), index, ptr::null_mut(), 0)
        }
    };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        if key {
            (reflection.get_map_key_string)(
                object_id,
                name.as_ptr(),
                index,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
            )
        } else {
            (reflection.get_map_value_string)(
                object_id,
                name.as_ptr(),
                index,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
            )
        }
    };
    if written < 0 {
        return String::new();
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).unwrap_or_default()
}

/// 读取字符串键。
pub fn get_key_string(object_id: u64, name: &str, index: i32) -> String {
    get_string(object_id, name, index, true)
}

/// 读取字符串值。
pub fn get_value_string(object_id: u64, name: &str, index: i32) -> String {
    get_string(object_id, name, index, false)
}

/// 读取对象键 id。
pub fn get_key_object(object_id: u64, name: &str, index: i32) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.get_map_key_object)(object_id, name.as_ptr(), index) }
}

/// 读取对象值 id。
pub fn get_value_object(object_id: u64, name: &str, index: i32) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.get_map_value_object)(object_id, name.as_ptr(), index) }
}

/// 移除所有条目。
pub fn clear(object_id: u64, name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.clear_map)(object_id, name.as_ptr()) }
}

/// 添加或替换一个键值对。宿主在返回前复制键和值。
///
/// ```compile_fail,E0308
/// use rureal_core::script::{ScriptValue, map};
/// let raw = ScriptValue::default();
/// map::add(0, "Entries", &raw, &raw);
/// ```
pub fn add(object_id: u64, name: &str, key: &OwnedScriptValue, value: &OwnedScriptValue) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 名称及拥有式键和值均借用至宿主完成同步复制。
    unsafe {
        (reflection.add_map_value)(object_id, name.as_ptr(), &key.as_value(), &value.as_value())
    }
}
