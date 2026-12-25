//! 生成的类同步所使用的映射属性访问器。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;
use crate::script::cell;
use crate::script::value::OwnedScriptValue;

/// 具名映射属性中的条目数量。
pub fn length(object_id: u64, name: &str) -> i32 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    let mut count = 0;
    cell::container_op(
        reflection,
        object_id,
        name.as_ptr(),
        cell::REFLECTION_CONTAINER_OP_LENGTH,
        cell::FRAME_ACCESS_MAP_KEY,
        0,
        ptr::null(),
        ptr::null(),
        &mut count,
    );
    count
}

fn get_number(object_id: u64, name: &str, index: i32, kind: u32, key: bool) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };
    let Ok(name) = CString::new(name) else {
        return 0.0;
    };

    let access = if key {
        cell::FRAME_ACCESS_MAP_KEY
    } else {
        cell::FRAME_ACCESS_MAP_VALUE
    };
    let (_, payload) = cell::container_element_read(
        reflection,
        object_id,
        name.as_ptr(),
        index,
        access,
        kind,
        cell::MODE_NUMBER,
        ptr::null_mut(),
        0,
    );
    payload.number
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

    let access = if key {
        cell::FRAME_ACCESS_MAP_KEY
    } else {
        cell::FRAME_ACCESS_MAP_VALUE
    };
    let (_, probe) = cell::container_element_read(
        reflection,
        object_id,
        name.as_ptr(),
        index,
        access,
        0,
        cell::MODE_TEXT,
        ptr::null_mut(),
        0,
    );
    let needed = probe.text_length;
    if needed < 0 {
        return String::new();
    }
    let Some(capacity) = needed.checked_add(1) else {
        return String::new();
    };

    let mut buffer = vec![0u8; capacity as usize];
    let (ok, payload) = cell::container_element_read(
        reflection,
        object_id,
        name.as_ptr(),
        index,
        access,
        0,
        cell::MODE_TEXT,
        buffer.as_mut_ptr() as *mut c_char,
        capacity,
    );
    let written = payload.text_length;
    if !ok || written < 0 || written > needed {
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

    let (_, payload) = cell::container_element_read(
        reflection,
        object_id,
        name.as_ptr(),
        index,
        cell::FRAME_ACCESS_MAP_KEY,
        0,
        cell::MODE_OBJECT,
        ptr::null_mut(),
        0,
    );
    payload.object_id
}

/// 读取对象值 id。
pub fn get_value_object(object_id: u64, name: &str, index: i32) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    let (_, payload) = cell::container_element_read(
        reflection,
        object_id,
        name.as_ptr(),
        index,
        cell::FRAME_ACCESS_MAP_VALUE,
        0,
        cell::MODE_OBJECT,
        ptr::null_mut(),
        0,
    );
    payload.object_id
}

/// 移除所有条目。
pub fn clear(object_id: u64, name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    let mut ignored = 0;
    cell::container_op(
        reflection,
        object_id,
        name.as_ptr(),
        cell::REFLECTION_CONTAINER_OP_CLEAR,
        cell::FRAME_ACCESS_MAP_KEY,
        0,
        ptr::null(),
        ptr::null(),
        &mut ignored,
    )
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

    let key_value = key.as_value();
    let value_value = value.as_value();
    let mut ignored = 0;
    cell::container_op(
        reflection,
        object_id,
        name.as_ptr(),
        cell::REFLECTION_CONTAINER_OP_ADD_MAP,
        cell::FRAME_ACCESS_MAP_KEY,
        0,
        &key_value,
        &value_value,
        &mut ignored,
    )
}
