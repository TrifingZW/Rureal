//! 生成的类同步所使用的集合属性访问器。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use super::value::OwnedScriptValue;
use crate::binds;
use crate::script::cell;

/// 具名集合属性中的元素数量。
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
        cell::FRAME_ACCESS_SET,
        0,
        ptr::null(),
        ptr::null(),
        &mut count,
    );
    count
}

fn get_number(object_id: u64, name: &str, index: i32, kind: u32) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };
    let Ok(name) = CString::new(name) else {
        return 0.0;
    };

    let (_, payload) = cell::container_element_read(
        reflection,
        object_id,
        name.as_ptr(),
        index,
        cell::FRAME_ACCESS_SET,
        kind,
        cell::MODE_NUMBER,
        ptr::null_mut(),
        0,
    );
    payload.number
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

    let (_, probe) = cell::container_element_read(
        reflection,
        object_id,
        name.as_ptr(),
        index,
        cell::FRAME_ACCESS_SET,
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
        cell::FRAME_ACCESS_SET,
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

/// 读取对象元素 id。
pub fn get_object(object_id: u64, name: &str, index: i32) -> u64 {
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
        cell::FRAME_ACCESS_SET,
        0,
        cell::MODE_OBJECT,
        ptr::null_mut(),
        0,
    );
    payload.object_id
}

/// 移除所有元素。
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
        cell::FRAME_ACCESS_SET,
        0,
        ptr::null(),
        ptr::null(),
        &mut ignored,
    )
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

    let value_value = value.as_value();
    let mut ignored = 0;
    cell::container_op(
        reflection,
        object_id,
        name.as_ptr(),
        cell::REFLECTION_CONTAINER_OP_ADD_SET,
        cell::FRAME_ACCESS_SET,
        0,
        ptr::null(),
        &value_value,
        &mut ignored,
    )
}
