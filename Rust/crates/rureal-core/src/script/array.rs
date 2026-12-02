//! 生成的类同步所使用的数组属性访问器。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;

/// 在具名数组属性上借用一段 POD 切片。
///
/// 仅当元素步长与 `T` 大小一致、元素对齐满足要求且属性确实是数组时回调；
/// 切片仅在回调期间有效，不得将其存储到回调之外。
///
/// # Safety
/// `T` 必须与数组元素的引擎内存布局完全一致，且不能包含引用计数或需要
/// 析构的资源。调用期间不得由回调修改数组大小。
pub unsafe fn with_pod_slice<T: Copy>(
    object_id: u64,
    name: &str,
    action: impl FnOnce(&[T]),
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    let mut data: *mut core::ffi::c_void = ptr::null_mut();
    let mut count = 0i32;
    let mut stride = 0i32;

    // SAFETY: 宿主填充指向数组元素存储的输出参数；调用期间数组保持存活。
    let resolved = unsafe {
        (reflection.get_array_raw_data)(
            object_id,
            name.as_ptr(),
            &mut data,
            &mut count,
            &mut stride,
        )
    };
    if !resolved
        || count <= 0
        || stride <= 0
        || data.is_null()
        || stride as usize != core::mem::size_of::<T>()
        || !(data as usize).is_multiple_of(core::mem::align_of::<T>())
    {
        return false;
    }

    // SAFETY: 上述检查保证元素布局与对齐兼容；切片仅在本次调用期间使用。
    let slice = unsafe { core::slice::from_raw_parts(data as *const T, count as usize) };
    action(slice);
    true
}

/// 具名数组中的元素数量。
pub fn length(object_id: u64, name: &str) -> i32 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 宿主按名称解析该数组属性。
    unsafe { (reflection.get_array_length)(object_id, name.as_ptr()) }
}

/// 调整具名数组属性的大小。
pub fn resize(object_id: u64, name: &str, length: i32) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.resize_array)(object_id, name.as_ptr(), length) }
}

fn read_number(object_id: u64, name: &str, index: i32, kind: u32) -> f64 {
    let Some(reflection) = binds::reflection() else {
        return 0.0;
    };
    let Ok(name) = CString::new(name) else {
        return 0.0;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.get_array_number)(object_id, name.as_ptr(), index, kind) }
}

fn write_number(object_id: u64, name: &str, index: i32, kind: u32, value: f64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.set_array_number)(object_id, name.as_ptr(), index, kind, value) }
}

/// 读取一个 `i32` 元素。
pub fn get_i32(object_id: u64, name: &str, index: i32) -> i32 {
    read_number(object_id, name, index, sys::SCRIPT_TYPE_INT32) as i32
}

/// 写入一个 `i32` 元素。
pub fn set_i32(object_id: u64, name: &str, index: i32, value: i32) -> bool {
    write_number(object_id, name, index, sys::SCRIPT_TYPE_INT32, f64::from(value))
}

/// 读取一个 `f32` 元素。
pub fn get_f32(object_id: u64, name: &str, index: i32) -> f32 {
    read_number(object_id, name, index, sys::SCRIPT_TYPE_FLOAT) as f32
}

/// 写入一个 `f32` 元素。
pub fn set_f32(object_id: u64, name: &str, index: i32, value: f32) -> bool {
    write_number(object_id, name, index, sys::SCRIPT_TYPE_FLOAT, f64::from(value))
}

/// 读取一个 `f64` 元素。
pub fn get_f64(object_id: u64, name: &str, index: i32) -> f64 {
    read_number(object_id, name, index, sys::SCRIPT_TYPE_DOUBLE)
}

/// 写入一个 `f64` 元素。
pub fn set_f64(object_id: u64, name: &str, index: i32, value: f64) -> bool {
    write_number(object_id, name, index, sys::SCRIPT_TYPE_DOUBLE, value)
}

/// 读取一个 `bool` 元素。
pub fn get_bool(object_id: u64, name: &str, index: i32) -> bool {
    read_number(object_id, name, index, sys::SCRIPT_TYPE_BOOL) != 0.0
}

/// 写入一个 `bool` 元素。
pub fn set_bool(object_id: u64, name: &str, index: i32, value: bool) -> bool {
    write_number(
        object_id,
        name,
        index,
        sys::SCRIPT_TYPE_BOOL,
        if value {
            1.0
        } else {
            0.0
        },
    )
}

/// 读取一个 `u8` 元素。
pub fn get_u8(object_id: u64, name: &str, index: i32) -> u8 {
    read_number(object_id, name, index, sys::SCRIPT_TYPE_UINT8) as u8
}

/// 写入一个 `u8` 元素。
pub fn set_u8(object_id: u64, name: &str, index: i32, value: u8) -> bool {
    write_number(object_id, name, index, sys::SCRIPT_TYPE_UINT8, f64::from(value))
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
        (reflection.get_array_string)(object_id, name.as_ptr(), index, ptr::null_mut(), 0)
    };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.get_array_string)(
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

/// 写入一个字符串元素。
pub fn set_string(object_id: u64, name: &str, index: i32, value: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 宿主会把 UTF-8 值拷贝到 FString 元素中。
    unsafe { (reflection.set_array_string)(object_id, name.as_ptr(), index, value.as_ptr()) }
}

/// 读取对象元素 id；0 表示空。
pub fn get_object(object_id: u64, name: &str, index: i32) -> u64 {
    let Some(reflection) = binds::reflection() else {
        return 0;
    };
    let Ok(name) = CString::new(name) else {
        return 0;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.get_array_object)(object_id, name.as_ptr(), index) }
}

/// 写入对象元素 id；0 会清空该元素。
pub fn set_object(object_id: u64, name: &str, index: i32, value: u64) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 与 `length` 相同。
    unsafe { (reflection.set_array_object)(object_id, name.as_ptr(), index, value) }
}
