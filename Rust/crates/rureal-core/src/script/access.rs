//! 生成的类同步所使用的递归容器访问。
//!
//! 读取接口在缺少反射绑定、参数非法或宿主报告失败时返回 `None`；
//! 写入与容器操作在相同条件下返回 `false`。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use crate::binds;
use crate::script::Path;
use crate::script::cell;
use crate::script::value::{OwnedScriptValue, PropertyValueEncoder, RurealValue};

fn with_path<T>(
    object_id: u64,
    path: &Path,
    action: impl FnOnce(*const rureal_sys::RsScriptAccessPath) -> T,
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

/// 保留宿主长度查询的失败状态；空容器返回 `Some(0)`。
pub(super) fn try_container_length<T: RurealValue>(object_id: u64, path: &Path) -> Option<i32> {
    if T::CONTAINS_SCRIPT_ENUM {
        return checked_container_state::<T>(object_id, path);
    }
    get_container_length(object_id, path).filter(|&length| length >= 0)
}

/// For a matching schema, returns the container length or the Optional's 0/1 state.
pub(super) fn checked_container_state<T: RurealValue>(object_id: u64, path: &Path) -> Option<i32> {
    let reflection = binds::reflection()?;
    with_path(object_id, path, |raw| {
        // SAFETY: The host synchronously borrows the path and immutable type descriptors.
        cell::try_path_container_op(
            reflection,
            object_id,
            raw,
            cell::PATH_CONTAINER_OP_CHECKED_STATE,
            0,
            T::PROPERTY_READ_SCHEMA.as_raw(),
        )
        .ok()
        .filter(|&state| state >= 0)
    })
}

fn get_container_length(object_id: u64, path: &Path) -> Option<i32> {
    let reflection = binds::reflection()?;
    with_path(object_id, path, |raw| {
        cell::try_path_container_op(
            reflection,
            object_id,
            raw,
            cell::PATH_CONTAINER_OP_LENGTH,
            0,
            ptr::null(),
        )
        .ok()
    })
}

/// 调整 `path` 所指向数组的大小。
///
/// 缺少反射绑定或宿主拒绝调整时返回 `false`。
pub fn try_resize_array(object_id: u64, path: &Path, length: i32) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        cell::try_path_container_op(
            reflection,
            object_id,
            raw,
            cell::PATH_CONTAINER_OP_RESIZE,
            length,
            ptr::null(),
        )
        .is_ok()
    })
}

/// 清空 `path` 所指向容器中的所有元素。
///
/// 缺少反射绑定或宿主拒绝清空时返回 `false`。
pub fn try_clear_container(object_id: u64, path: &Path) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        cell::try_path_container_op(
            reflection,
            object_id,
            raw,
            cell::PATH_CONTAINER_OP_CLEAR,
            0,
            ptr::null(),
        )
        .is_ok()
    })
}

/// `path` 所指向的 optional 当前是否持有值。
///
/// 缺少反射绑定或宿主无法解析该 optional 时返回 `None`。
pub fn try_is_optional_set(object_id: u64, path: &Path) -> Option<bool> {
    let reflection = binds::reflection()?;
    with_path(object_id, path, |raw| {
        let payload = cell::try_read_path(
            reflection,
            object_id,
            raw,
            0,
            0,
            0,
            cell::MODE_PRESENCE,
            ptr::null_mut(),
            0,
        )
        .ok()?;
        Some(payload.is_set)
    })
}

/// 清空 `path` 所指向的 optional。
///
/// 缺少反射绑定或宿主拒绝清空时返回 `false`。
pub fn try_clear_optional(object_id: u64, path: &Path) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let payload = rureal_sys::RsValuePayload::default();

    with_path(object_id, path, |raw| {
        cell::try_write_path(reflection, object_id, raw, 0, 0, 0, cell::MODE_PRESENCE, &payload)
            .is_ok()
    })
}

/// 读取 `index` 处的数值元素或映射键/值。
///
/// 缺少反射绑定或路径参数无法由宿主解析时返回 `None`。宿主数值读取回调没有
/// 失败标志：缺失或不匹配的元素返回默认值 0。
pub fn try_get_element_number(
    object_id: u64,
    path: &Path,
    index: i32,
    kind: u32,
    side: u32,
) -> Option<f64> {
    let reflection = binds::reflection()?;
    with_path(object_id, path, |raw| {
        let payload = cell::try_read_path(
            reflection,
            object_id,
            raw,
            index,
            kind,
            side,
            cell::MODE_NUMBER,
            ptr::null_mut(),
            0,
        )
        .ok()?;
        Some(payload.number)
    })
}

/// 读取精确载荷；种类不匹配、Optional 未设置或宿主缺少检查绑定时返回 `None`。
pub fn try_get_element_bits(
    object_id: u64,
    path: &Path,
    index: i32,
    kind: u32,
    side: u32,
) -> Option<u64> {
    let reflection = binds::reflection()?;
    with_path(object_id, path, |raw| {
        let payload = cell::try_read_path(
            reflection,
            object_id,
            raw,
            index,
            kind,
            side,
            cell::MODE_BITS,
            ptr::null_mut(),
            0,
        )
        .ok()?;
        Some(payload.bits)
    })
}

/// 写入 `index` 处的整数元素或映射键/值的精确载荷。
///
/// 缺少反射绑定或宿主拒绝写入时返回 `false`。
pub fn try_set_element_bits(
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

    let payload = rureal_sys::RsValuePayload {
        bits: value,
        ..rureal_sys::RsValuePayload::default()
    };
    with_path(object_id, path, |raw| {
        cell::try_write_path(
            reflection,
            object_id,
            raw,
            index,
            kind,
            side,
            cell::MODE_BITS,
            &payload,
        )
        .is_ok()
    })
}

/// 写入 `index` 处的数值元素或映射键/值。
///
/// 缺少反射绑定或宿主拒绝写入时返回 `false`。
pub fn try_set_element_number(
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

    let payload = rureal_sys::RsValuePayload {
        number: value,
        ..rureal_sys::RsValuePayload::default()
    };
    with_path(object_id, path, |raw| {
        cell::try_write_path(
            reflection,
            object_id,
            raw,
            index,
            kind,
            side,
            cell::MODE_NUMBER,
            &payload,
        )
        .is_ok()
    })
}

/// 读取 `index` 处的文本元素或映射键/值。
///
/// 缺少反射绑定、宿主报告失败、返回超长或非法 UTF-8 时返回 `None`。
pub fn try_get_element_string(
    object_id: u64,
    path: &Path,
    index: i32,
    kind: u32,
    side: u32,
) -> Option<String> {
    let reflection = binds::reflection()?;
    with_path(object_id, path, |raw| {
        let probe = cell::try_read_path(
            reflection,
            object_id,
            raw,
            index,
            kind,
            side,
            cell::MODE_TEXT,
            ptr::null_mut(),
            0,
        )
        .ok()?;
        let needed = probe.text_length;
        if needed < 0 {
            return None;
        }
        let capacity = needed.checked_add(1)?;
        let mut buffer = vec![0u8; capacity as usize];
        let payload = cell::try_read_path(
            reflection,
            object_id,
            raw,
            index,
            kind,
            side,
            cell::MODE_TEXT,
            buffer.as_mut_ptr() as *mut c_char,
            capacity,
        )
        .ok()?;
        let written = payload.text_length;
        if written < 0 || written >= capacity {
            return None;
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
    })
}

/// 写入 `index` 处的文本元素或映射键/值。
///
/// 缺少反射绑定、值包含 NUL 或宿主拒绝写入时返回 `false`。
pub fn try_set_element_string(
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

    let payload = rureal_sys::RsValuePayload {
        text: value.as_ptr(),
        ..rureal_sys::RsValuePayload::default()
    };
    with_path(object_id, path, |raw| {
        cell::try_write_path(
            reflection,
            object_id,
            raw,
            index,
            kind,
            side,
            cell::MODE_TEXT,
            &payload,
        )
        .is_ok()
    })
}

/// 读取 `index` 处的对象或接口元素。
///
/// 缺少反射绑定或路径参数无法由宿主解析时返回 `None`；空引用仍返回 `Some(0)`。
pub fn try_get_element_object(object_id: u64, path: &Path, index: i32, side: u32) -> Option<u64> {
    let reflection = binds::reflection()?;
    with_path(object_id, path, |raw| {
        let payload = cell::try_read_path(
            reflection,
            object_id,
            raw,
            index,
            0,
            side,
            cell::MODE_OBJECT,
            ptr::null_mut(),
            0,
        )
        .ok()?;
        Some(payload.object_id)
    })
}

/// 写入 `index` 处的对象或接口元素。
///
/// 缺少反射绑定或宿主拒绝写入时返回 `false`。
pub fn try_set_element_object(
    object_id: u64,
    path: &Path,
    index: i32,
    side: u32,
    value: u64,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    let payload = rureal_sys::RsValuePayload {
        object_id: value,
        ..rureal_sys::RsValuePayload::default()
    };
    with_path(object_id, path, |raw| {
        cell::try_write_path(
            reflection,
            object_id,
            raw,
            index,
            0,
            side,
            cell::MODE_OBJECT,
            &payload,
        )
        .is_ok()
    })
}

/// 添加一个标量映射条目。宿主在返回前复制键和值。
///
/// 缺少反射绑定或宿主拒绝插入时返回 `false`。
pub fn try_add_map_value(
    object_id: u64,
    path: &Path,
    key: &OwnedScriptValue,
    value: &OwnedScriptValue,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        let key = key.as_value();
        let value = value.as_value();
        // SAFETY: 路径和拥有式值均借用至宿主完成同步复制。
        cell::try_path_insert(
            reflection,
            object_id,
            raw,
            cell::PATH_INSERT_OP_ADD_MAP_VALUE,
            &key,
            &value,
            0,
        )
        .is_ok()
    })
}

/// 添加一个值为空嵌套容器或默认结构体的映射条目。宿主在返回前复制键。
///
/// 缺少反射绑定或宿主拒绝插入时返回 `false`。
pub fn try_add_map_container(
    object_id: u64,
    path: &Path,
    key: &OwnedScriptValue,
    value_kind: u32,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        let key = key.as_value();
        // SAFETY: 路径和拥有式键均借用至宿主完成同步复制。
        cell::try_path_insert(
            reflection,
            object_id,
            raw,
            cell::PATH_INSERT_OP_ADD_MAP_CONTAINER,
            &key,
            ptr::null(),
            value_kind,
        )
        .is_ok()
    })
}

/// 添加一个集合元素。宿主在返回前复制该元素。
///
/// 缺少反射绑定或宿主拒绝插入时返回 `false`。
pub fn try_add_set_value(object_id: u64, path: &Path, value: &OwnedScriptValue) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    with_path(object_id, path, |raw| {
        let value = value.as_value();
        // SAFETY: 路径和拥有式值均借用至宿主完成同步复制。
        cell::try_path_insert(
            reflection,
            object_id,
            raw,
            cell::PATH_INSERT_OP_ADD_SET_VALUE,
            ptr::null(),
            &value,
            0,
        )
        .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};
    use rureal_sys as sys;

    unsafe extern "C" fn reject_path_read(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: i32,
        _: u32,
        _: u32,
        _: u32,
        _: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        false
    }

    unsafe extern "C" fn reject_container_op(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: u32,
        _: i32,
        _: *const sys::RsScriptTypeDescriptor,
        _: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        false
    }

    static REJECTING_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = reject_path_read;
        reflection.value_codec_reflection_path_container_op = Some(reject_container_op);
        reflection
    });

    #[test]
    fn path_reads_and_container_queries_report_host_failure() {
        let path = Path::new("Items");
        let key = OwnedScriptValue::number(sys::SCRIPT_TYPE_INT32, 1.0);
        let value = OwnedScriptValue::number(sys::SCRIPT_TYPE_INT32, 2.0);
        with_reflection(&REJECTING_REFLECTION, || {
            assert_eq!(try_is_optional_set(7, &path), None);
            assert_eq!(try_get_element_number(7, &path, 0, sys::SCRIPT_TYPE_INT32, 0), None);
            assert_eq!(try_get_element_object(7, &path, 0, 0), None);
            assert_eq!(try_container_length::<i32>(7, &path), None);
            assert_eq!(checked_container_state::<i32>(7, &path), None);
            assert!(!try_resize_array(7, &path, 2));
            assert!(!try_clear_container(7, &path));
            assert!(!try_add_map_value(7, &path, &key, &value));
            assert!(!try_add_map_container(7, &path, &key, sys::SCRIPT_TYPE_ARRAY));
            assert!(!try_add_set_value(7, &path, &value));
        });
    }

    fn fill_path_read(mode: u32, payload: *mut sys::RsValuePayload) -> bool {
        if payload.is_null() {
            return false;
        }
        // SAFETY: Test callbacks only write through the host-provided payload pointer.
        unsafe {
            match mode {
                cell::MODE_NUMBER => (*payload).number = 3.5,
                cell::MODE_BITS => (*payload).bits = 11,
                cell::MODE_OBJECT => (*payload).object_id = 9,
                cell::MODE_PRESENCE => (*payload).is_set = true,
                cell::MODE_TEXT => {
                    let text = b"hi";
                    let needed = text.len() as i32;
                    let capacity = (*payload).capacity;
                    let out = (*payload).out_text;
                    if !out.is_null() && capacity >= needed {
                        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast(), text.len());
                    }
                    (*payload).text_length = needed;
                }
                _ => {}
            }
        }
        true
    }

    unsafe extern "C" fn accept_path_read(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: i32,
        _: u32,
        _: u32,
        mode: u32,
        payload: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        fill_path_read(mode, payload)
    }

    unsafe extern "C" fn accept_path_write(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: i32,
        _: u32,
        _: u32,
        _: u32,
        _: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        true
    }

    unsafe extern "C" fn accept_path_container_op(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        op: u32,
        _: i32,
        _: *const sys::RsScriptTypeDescriptor,
        payload: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if !payload.is_null() {
            // SAFETY: Test callbacks only write through the host-provided payload pointer.
            unsafe {
                (*payload).count = if op == cell::PATH_CONTAINER_OP_CHECKED_STATE {
                    1
                } else {
                    4
                };
            }
        }
        true
    }

    unsafe extern "C" fn accept_path_insert(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: u32,
        _: *const crate::script::ScriptValue,
        _: *const crate::script::ScriptValue,
        _: u32,
        _: *mut sys::RsValueError,
    ) -> bool {
        true
    }

    static ACCEPTING_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = accept_path_read;
        reflection.value_codec_reflection_path_write = accept_path_write;
        reflection.value_codec_reflection_path_container_op = Some(accept_path_container_op);
        reflection.value_codec_reflection_path_insert = Some(accept_path_insert);
        reflection
    });

    #[test]
    fn path_reads_and_container_operations_accept_host_success() {
        let path = Path::new("Items");
        let key = OwnedScriptValue::number(sys::SCRIPT_TYPE_INT32, 1.0);
        let value = OwnedScriptValue::number(sys::SCRIPT_TYPE_INT32, 2.0);
        with_reflection(&ACCEPTING_REFLECTION, || {
            assert_eq!(try_is_optional_set(7, &path), Some(true));
            assert_eq!(try_get_element_number(7, &path, 0, sys::SCRIPT_TYPE_INT32, 0), Some(3.5));
            assert_eq!(try_get_element_bits(7, &path, 0, sys::SCRIPT_TYPE_INT32, 0), Some(11));
            assert_eq!(
                try_get_element_string(7, &path, 0, sys::SCRIPT_TYPE_STRING, 0),
                Some("hi".to_string())
            );
            assert_eq!(try_get_element_object(7, &path, 0, 0), Some(9));
            assert_eq!(try_container_length::<i32>(7, &path), Some(4));
            assert_eq!(checked_container_state::<i32>(7, &path), Some(1));

            assert!(try_resize_array(7, &path, 2));
            assert!(try_clear_container(7, &path));
            assert!(try_clear_optional(7, &path));
            assert!(try_set_element_bits(7, &path, 0, sys::SCRIPT_TYPE_INT32, 0, 11));
            assert!(try_set_element_number(7, &path, 0, sys::SCRIPT_TYPE_INT32, 0, 3.5));
            assert!(try_set_element_string(7, &path, 0, sys::SCRIPT_TYPE_STRING, 0, "hi"));
            assert!(try_set_element_object(7, &path, 0, 0, 9));
            assert!(try_add_map_value(7, &path, &key, &value));
            assert!(try_add_map_container(7, &path, &key, sys::SCRIPT_TYPE_ARRAY));
            assert!(try_add_set_value(7, &path, &value));
        });
    }
}
