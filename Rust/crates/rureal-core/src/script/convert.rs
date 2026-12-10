//! 供生成代码使用的标量、字符串与对象属性转换。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use crate::binds;

/// 从宿主读取数值属性并转换为 `f64`。
pub(crate) fn read_number(object_id: u64, name: &str, kind: u32) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };
    let Ok(name) = CString::new(name) else {
        return 0.0;
    };

    // SAFETY: 宿主按名称和种类解析该属性。
    unsafe { (reflection.get_property_number)(object_id, name.as_ptr(), kind) }
}

/// 向宿主写入数值属性。
pub(crate) fn write_number(object_id: u64, name: &str, kind: u32, value: f64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `read_number` 相同。
    unsafe { (reflection.set_property_number)(object_id, name.as_ptr(), kind, value) }
}

/// 从宿主读取整数属性的精确载荷。
pub(crate) fn read_bits(object_id: u64, name: &str, kind: u32) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 宿主按名称和种类解析该属性。
    unsafe { (reflection.get_property_bits)(object_id, name.as_ptr(), kind) }
}

/// 向宿主写入整数属性的精确载荷。
pub(crate) fn write_bits(object_id: u64, name: &str, kind: u32, value: u64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `read_bits` 相同。
    unsafe { (reflection.set_property_bits)(object_id, name.as_ptr(), kind, value) }
}

/// 从宿主读取对象属性 id；0 表示空。
pub(crate) fn read_object(object_id: u64, name: &str) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 与 `read_number` 相同。
    unsafe { (reflection.get_property_object)(object_id, name.as_ptr()) }
}

/// 向宿主写入对象属性 id。
pub(crate) fn write_object(object_id: u64, name: &str, value: u64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `read_number` 相同。
    unsafe { (reflection.set_property_object)(object_id, name.as_ptr(), value) }
}

/// 从宿主读取字符串属性。
pub(crate) fn read_string(object_id: u64, name: &str) -> String {
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };
    let Ok(name) = CString::new(name) else {
        return String::new();
    };

    // SAFETY: 先探测容量，再进行限定范围的拷贝。
    let needed =
        unsafe { (reflection.get_property_string)(object_id, name.as_ptr(), ptr::null_mut(), 0) };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.get_property_string)(
            object_id,
            name.as_ptr(),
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

/// 向宿主写入字符串属性。
pub(crate) fn write_string(object_id: u64, name: &str, value: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 宿主会把 UTF-8 值拷贝到 FString 属性中。
    unsafe { (reflection.set_property_string)(object_id, name.as_ptr(), value.as_ptr()) }
}
