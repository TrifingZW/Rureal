//! 生成的类同步所使用的递归容器访问。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;
use crate::script::{Path, ScriptValue};

fn with_path<T>(
    object_id: u64,
    path: &Path,
    action: impl FnOnce(*const sys::RsScriptAccessPath) -> T,
) -> T {
    let raw = path.as_raw();
    let _ = object_id;
    action(&raw)
}

/// `path` 所指向容器中的元素数量。
pub fn container_length(object_id: u64, path: &Path) -> i32 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 路径的生命周期长于本次调用，且描述的是一个存活属性。
        unsafe { (reflection.get_path_container_length)(object_id, raw) }
    })
}

/// 调整 `path` 所指向数组的大小。
pub fn resize_array(object_id: u64, path: &Path, length: i32) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 与 `container_length` 相同。
        unsafe { (reflection.resize_path_array)(object_id, raw, length) }
    })
}

/// 清空 `path` 所指向容器中的所有元素。
pub fn clear_container(object_id: u64, path: &Path) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 与 `container_length` 相同。
        unsafe { (reflection.clear_path_container)(object_id, raw) }
    })
}

/// `path` 所指向的 optional 当前是否持有值。
pub fn is_optional_set(object_id: u64, path: &Path) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 路径在本次调用期间有效。
        unsafe { (reflection.is_path_optional_set)(object_id, raw) }
    })
}

/// 清空 `path` 所指向的 optional。
pub fn clear_optional(object_id: u64, path: &Path) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 路径在本次调用期间有效。
        unsafe { (reflection.clear_path_optional)(object_id, raw) }
    })
}

/// 读取 `index` 处的数值元素或映射键/值。
pub fn get_element_number(object_id: u64, path: &Path, index: i32, kind: u32, side: u32) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 与 `container_length` 相同。
        unsafe { (reflection.get_path_element_number)(object_id, raw, index, kind, side) }
    })
}

/// 写入 `index` 处的数值元素或映射键/值。
pub fn set_element_number(
    object_id: u64,
    path: &Path,
    index: i32,
    kind: u32,
    side: u32,
    value: f64,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 与 `container_length` 相同。
        unsafe { (reflection.set_path_element_number)(object_id, raw, index, kind, side, value) }
    })
}

/// 读取 `index` 处的文本元素或映射键/值。
pub fn get_element_string(object_id: u64, path: &Path, index: i32, kind: u32, side: u32) -> String {
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 先探测容量，再进行限定范围的拷贝。
        let needed = unsafe {
            (reflection.get_path_element_string)(
                object_id,
                raw,
                index,
                kind,
                side,
                ptr::null_mut(),
                0,
            )
        };
        if needed < 0 {
            return String::new();
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        let written = unsafe {
            (reflection.get_path_element_string)(
                object_id,
                raw,
                index,
                kind,
                side,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
            )
        };
        if written < 0 {
            return String::new();
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).unwrap_or_default()
    })
}

/// 写入 `index` 处的文本元素或映射键/值。
pub fn set_element_string(
    object_id: u64,
    path: &Path,
    index: i32,
    kind: u32,
    side: u32,
    value: &str,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 宿主会把 UTF-8 值拷贝到元素中。
        unsafe {
            (reflection.set_path_element_string)(object_id, raw, index, kind, side, value.as_ptr())
        }
    })
}

/// 读取 `index` 处的对象或接口元素。
pub fn get_element_object(object_id: u64, path: &Path, index: i32, side: u32) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 与 `container_length` 相同。
        unsafe { (reflection.get_path_element_object)(object_id, raw, index, side) }
    })
}

/// 写入 `index` 处的对象或接口元素。
pub fn set_element_object(object_id: u64, path: &Path, index: i32, side: u32, value: u64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 与 `container_length` 相同。
        unsafe { (reflection.set_path_element_object)(object_id, raw, index, side, value) }
    })
}

/// 添加一个标量映射条目。
pub fn add_map_value(object_id: u64, path: &Path, key: &ScriptValue, value: &ScriptValue) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 两个值在本次调用期间均有效。
        unsafe { (reflection.add_path_map_value)(object_id, raw, key, value) }
    })
}

/// 添加一个值为空嵌套容器的映射条目。
pub fn add_map_container(object_id: u64, path: &Path, key: &ScriptValue, value_kind: u32) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 键在本次调用期间有效。
        unsafe { (reflection.add_path_map_container)(object_id, raw, key, value_kind) }
    })
}

/// 添加一个集合元素。
pub fn add_set_value(object_id: u64, path: &Path, value: &ScriptValue) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 值在本次调用期间有效。
        unsafe { (reflection.add_path_set_value)(object_id, raw, value) }
    })
}
