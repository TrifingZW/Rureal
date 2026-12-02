//! Blueprint 多播委派属性的广播。

use std::ffi::CString;

use crate::binds;
use crate::engine::{CallBuffer, ObjectPtr};

/// 传给多播委派的一个参数值。
#[derive(Clone, Copy, Debug)]
pub enum Value<'a> {
    /// `int32` 值。
    I32(i32),
    /// `float` 值。
    F32(f32),
    /// `double` 值。
    F64(f64),
    /// `bool` 值。
    Bool(bool),
    /// `uint8` 值。
    U8(u8),
    /// UTF-8 字符串值。
    Str(&'a str),
    /// 对象 id；0 表示空。
    Object(u64),
}

/// 将 `target_id` 上的 `function_name` 绑定到具名多播委派。
///
/// 目标函数必须是反射 UFunction；脚本类函数天然满足该约束。
/// 目标无效或属性缺失时返回 `false`；重复绑定由多播委派自动去重。
pub fn add(object_id: u64, delegate_name: &str, target_id: u64, function_name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let (Ok(delegate), Ok(function)) = (CString::new(delegate_name), CString::new(function_name))
    else {
        return false;
    };

    // SAFETY: 两个名称均以 NUL 结尾且在调用期间有效。
    unsafe { (reflection.add_delegate)(object_id, delegate.as_ptr(), target_id, function.as_ptr()) }
}

/// 从具名多播委派移除绑定。
pub fn remove(object_id: u64, delegate_name: &str, target_id: u64, function_name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let (Ok(delegate), Ok(function)) = (CString::new(delegate_name), CString::new(function_name))
    else {
        return false;
    };

    // SAFETY: 与 `add` 相同。
    unsafe {
        (reflection.remove_delegate)(object_id, delegate.as_ptr(), target_id, function.as_ptr())
    }
}

/// 具名多播委派是否已包含该绑定。
pub fn contains(object_id: u64, delegate_name: &str, target_id: u64, function_name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let (Ok(delegate), Ok(function)) = (CString::new(delegate_name), CString::new(function_name))
    else {
        return false;
    };

    // SAFETY: 与 `add` 相同。
    unsafe {
        (reflection.contains_delegate)(object_id, delegate.as_ptr(), target_id, function.as_ptr())
    }
}

/// 在 `object_id` 上广播具名多播委派。
///
/// 签名或属性缺失，或某个值无法写入参数缓冲区时返回 `false`。
pub fn broadcast(object_id: u64, delegate_name: &str, values: &[Value<'_>]) -> bool {
    let Some(reflection) = binds::reflection() else {
        crate::log_error("delegate: reflection bindings unavailable");
        return false;
    };
    let Ok(name) = CString::new(delegate_name) else {
        return false;
    };

    // SAFETY: 名称以 NUL 结尾，且能解析出该属性的签名。
    let function = unsafe { (reflection.find_delegate)(object_id, name.as_ptr()) };
    if function.is_null() {
        crate::log_error(&format!("delegate: signature not registered: {delegate_name}"));
        return false;
    }

    // SAFETY: 函数指针由宿主解析。
    let parms_size = unsafe { (reflection.get_parms_size)(function) };
    // SAFETY: 宿主已解析该签名及其参数大小。
    let Some(mut call) = (unsafe { CallBuffer::for_function(function, parms_size) }) else {
        crate::log_error(&format!("delegate: invalid parameter buffer for {delegate_name}"));
        return false;
    };

    for (index, value) in values.iter().enumerate() {
        // SAFETY: 该签名在模块生命周期内由宿主持有。
        let offset = unsafe { (reflection.get_param_offset_by_index)(function, index as i32) };
        if offset < 0 {
            crate::log_error(&format!("delegate: parameter {index} not found on {delegate_name}"));
            return false;
        }

        let written = match *value {
            Value::I32(value) => call.write_i32(offset, value),
            Value::F32(value) => call.write_f32(offset, value),
            Value::F64(value) => call.write_f64(offset, value),
            Value::Bool(value) => call.write_bool(offset, value),
            Value::U8(value) => call.write_u8(offset, value),
            Value::Str(value) => call.set_string(offset, value),
            Value::Object(value) => {
                call.write_object(offset, ObjectPtr::from_raw(value as *mut core::ffi::c_void))
            }
        };

        if !written {
            crate::log_error(&format!(
                "delegate: failed to write parameter {index} for {delegate_name}"
            ));
            return false;
        }
    }

    // SAFETY: 缓冲区已为该签名初始化，并在调用期间保持存活。
    unsafe { (reflection.broadcast_delegate)(object_id, name.as_ptr(), call.raw_params()) }
}
