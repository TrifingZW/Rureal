//! 生成的类同步所使用的递归容器访问。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;
use crate::script::Path;
use crate::script::value::{OwnedScriptValue, PropertyValueEncoder, RurealValue};

fn with_path<T>(
    object_id: u64,
    path: &Path,
    action: impl FnOnce(*const sys::RsScriptAccessPath) -> T,
) -> T {
    let raw = path.as_raw();
    let _ = object_id;
    action(&raw)
}

pub(super) fn try_replace_property_value<T: RurealValue>(
    object_id: u64,
    path: &Path,
    value: &T,
) -> bool {
    let Some(replace) = binds::replace_path_value() else {
        return false;
    };
    let mut encoder = PropertyValueEncoder::new();
    if !encoder.value(value) {
        return false;
    }
    let Some(nodes) = encoder.nodes(T::KIND) else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: The host consumes the path and wire nodes synchronously; the encoder
        // owns all strings referenced by the nodes. The encoder bounds len by i32::MAX.
        unsafe { replace(object_id, raw, nodes.as_ptr(), nodes.len() as i32) }
    })
}

pub(super) fn write_property_or_warn<T: RurealValue>(object_id: u64, path: &Path, value: &T) {
    if !value.try_write_property(object_id, path) {
        crate::log_warn(&format!(
            "ReplacePathValue failed for object {object_id}, property {:?}, kind {} ({}); no incremental write attempted",
            path.name(),
            T::KIND,
            core::any::type_name::<T>(),
        ));
    }
}

/// `path` 所指向容器中的元素数量。
pub fn container_length(object_id: u64, path: &Path) -> i32 {
    get_container_length(object_id, path).unwrap_or(0)
}

/// 保留宿主长度查询的失败状态；空容器返回 `Some(0)`。
pub(super) fn try_container_length<T: RurealValue>(object_id: u64, path: &Path) -> Option<i32> {
    if T::CONTAINS_SCRIPT_ENUM {
        return checked_container_state::<T>(object_id, path);
    }
    get_container_length(object_id, path).filter(|&length| length >= 0)
}

/// For a matching schema, returns the container length or the Optional's 0/1 state.
pub(super) fn checked_container_state<T: RurealValue>(object_id: u64, path: &Path) -> Option<i32> {
    let probe = binds::reflection()?.get_path_container_state_checked?;
    let state = with_path(object_id, path, |raw| {
        // SAFETY: The host synchronously borrows the path and immutable type descriptors.
        unsafe { probe(object_id, raw, T::PROPERTY_READ_SCHEMA.as_raw()) }
    });
    (state >= 0).then_some(state)
}

fn get_container_length(object_id: u64, path: &Path) -> Option<i32> {
    let reflection = binds::reflection()?;
    Some(with_path(object_id, path, |raw| {
        // SAFETY: 路径及其缓冲区在调用期间有效，宿主负责校验对象与属性。
        unsafe { (reflection.get_path_container_length)(object_id, raw) }
    }))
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

/// 读取 `index` 处的整数元素或映射键/值的精确载荷。
pub fn get_element_bits(object_id: u64, path: &Path, index: i32, kind: u32, side: u32) -> u64 {
    try_get_element_bits(object_id, path, index, kind, side).unwrap_or(0)
}

/// 读取精确载荷；种类不匹配、Optional 未设置或宿主缺少检查绑定时返回 `None`。
pub fn try_get_element_bits(
    object_id: u64,
    path: &Path,
    index: i32,
    kind: u32,
    side: u32,
) -> Option<u64> {
    let read = binds::reflection()?.get_path_element_bits_checked?;
    with_path(object_id, path, |raw| {
        let mut value = 0u64;
        // SAFETY: 路径在本次调用期间有效；宿主校验槽位与种类后写入输出。
        unsafe { read(object_id, raw, index, kind, side, &mut value) }.then_some(value)
    })
}

/// 写入 `index` 处的整数元素或映射键/值的精确载荷。
pub fn set_element_bits(
    object_id: u64,
    path: &Path,
    index: i32,
    kind: u32,
    side: u32,
    value: u64,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 与 `container_length` 相同。
        unsafe { (reflection.set_path_element_bits)(object_id, raw, index, kind, side, value) }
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

/// 添加一个标量映射条目。宿主在返回前复制键和值。
pub fn add_map_value(
    object_id: u64,
    path: &Path,
    key: &OwnedScriptValue,
    value: &OwnedScriptValue,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 路径和拥有式值均借用至宿主完成同步复制。
        unsafe {
            (reflection.add_path_map_value)(object_id, raw, &key.as_value(), &value.as_value())
        }
    })
}

/// 添加一个值为空嵌套容器或默认结构体的映射条目。宿主在返回前复制键。
pub fn add_map_container(
    object_id: u64,
    path: &Path,
    key: &OwnedScriptValue,
    value_kind: u32,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 路径和拥有式键均借用至宿主完成同步复制。
        unsafe { (reflection.add_path_map_container)(object_id, raw, &key.as_value(), value_kind) }
    })
}

/// 添加一个集合元素。宿主在返回前复制该元素。
pub fn add_set_value(object_id: u64, path: &Path, value: &OwnedScriptValue) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        // SAFETY: 路径和拥有式值均借用至宿主完成同步复制。
        unsafe { (reflection.add_path_set_value)(object_id, raw, &value.as_value()) }
    })
}
