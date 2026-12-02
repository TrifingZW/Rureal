//! 生成的跳板所使用的参数缓冲区访问。
//!
//! # Safety
//! 本模块的函数均接收宿主在调用脚本函数时提供的 `RsScriptCallContext` 指针。
//! 调用方必须保证该指针非空且在整个调用期间保持有效，`index` 落在描述符声明的
//! 参数数量范围内，且目标槽位已由宿主按参数类型初始化、Rust 侧类型与反射类型的
//! 内存布局一致。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binding::object::UObj;
use crate::binds;
use crate::script::container::{RsArray, RsMap, RsSet, RurealKey};
use crate::script::structure::ScriptStructBlittable;
use crate::script::value::{OwnedScriptValue, ToOwnedScriptValue};

use super::class_ref::SubclassOf;
use super::name::FName;
use super::soft_ptr::{SoftClassPtr, SoftObjectPtr};
use super::text::FText;

fn offset(context: *const sys::RsScriptCallContext, index: usize) -> Option<i32> {
    if context.is_null() {
        return None;
    }

    // SAFETY: 宿主在调用期间保持 context 有效。
    let context = unsafe { &*context };
    if context.params.is_null() || context.param_offsets.is_null() {
        return None;
    }

    // SAFETY: 生成的描述符声明了参数数量，宿主按相同长度构建偏移数组。
    let offset = unsafe { *context.param_offsets.add(index) };
    (offset >= 0).then_some(offset)
}

fn params(context: *const sys::RsScriptCallContext) -> Option<*mut u8> {
    if context.is_null() {
        return None;
    }

    // SAFETY: context 在本次调用期间有效。
    let params = unsafe { (*context).params };
    (!params.is_null()).then_some(params)
}

macro_rules! read_scalar {
    ($name:ident, $ty:ty) => {
        /// # Safety
        /// 参见模块文档。
        pub unsafe fn $name(context: *const sys::RsScriptCallContext, index: usize) -> $ty {
            let Some(offset) = offset(context, index) else {
                return <$ty>::default();
            };
            let Some(params) = params(context) else {
                return <$ty>::default();
            };

            // SAFETY: 宿主已按该参数类型初始化该槽位。
            unsafe { ptr::read_unaligned(params.add(offset as usize) as *const $ty) }
        }
    };
}

read_scalar!(read_i32, i32);
read_scalar!(read_u32, u32);
read_scalar!(read_f32, f32);
read_scalar!(read_f64, f64);
read_scalar!(read_u8, u8);
read_scalar!(read_i16, i16);
read_scalar!(read_u16, u16);
read_scalar!(read_i64, i64);
read_scalar!(read_u64, u64);
read_scalar!(read_i8, i8);

/// 读取一个 `bool` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_bool(context: *const sys::RsScriptCallContext, index: usize) -> bool {
    unsafe { read_u8(context, index) != 0 }
}

/// 将对象参数读取为内部对象 id。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_object(context: *const sys::RsScriptCallContext, index: usize) -> u64 {
    let Some(offset) = offset(context, index) else {
        return 0;
    };
    let Some(params) = params(context) else {
        return 0;
    };

    // SAFETY: 对象属性为指针大小，且该槽位已初始化。
    unsafe { ptr::read_unaligned(params.add(offset as usize) as *const usize) as u64 }
}

/// 读取一个 `FString` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_string(context: *const sys::RsScriptCallContext, index: usize) -> String {
    let Some(offset) = offset(context, index) else {
        return String::new();
    };
    let Some(params) = params(context) else {
        return String::new();
    };
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };

    let slot = unsafe { params.add(offset as usize) };

    // SAFETY: 该槽位持有已初始化的 FString。
    let needed = unsafe { (reflection.copy_string_param)(slot, ptr::null_mut(), 0) };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.copy_string_param)(
            slot,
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

/// 按值读取一个 POD 参数。
///
/// 结构体参数必须为 `#[repr(C)]`，且与宿主调用缓冲区中存储的反射结构体布局兼容。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_value<T: ScriptStructBlittable>(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> Option<T> {
    let offset = offset(context, index)?;
    let params = params(context)?;

    // SAFETY: 宿主已按匹配的布局初始化该槽位。
    Some(unsafe { ptr::read_unaligned(params.add(offset as usize) as *const T) })
}

/// 将 POD 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_value<T: ScriptStructBlittable>(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: T,
) {
    let Some(offset) = offset(context, index) else {
        return;
    };
    let Some(params) = params(context) else {
        return;
    };

    // SAFETY: 宿主已按匹配的布局初始化该槽位。
    unsafe { ptr::write_unaligned(params.add(offset as usize) as *mut T, value) };
}

/// 写入 POD 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_value<T: ScriptStructBlittable>(
    context: *const sys::RsScriptCallContext,
    value: T,
) {
    let Some(address) = return_address(context) else {
        return;
    };

    // SAFETY: 宿主已分配并初始化返回槽位，且布局匹配。
    unsafe { ptr::write_unaligned(address as *mut T, value) };
}

fn return_address(context: *const sys::RsScriptCallContext) -> Option<*mut u8> {
    if context.is_null() {
        return None;
    }

    // SAFETY: context 在本次调用期间有效。
    let address = unsafe { (*context).return_address };
    (!address.is_null()).then_some(address)
}

/// 读取一个 `FName` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_name(context: *const sys::RsScriptCallContext, index: usize) -> String {
    let Some(offset) = offset(context, index) else {
        return String::new();
    };
    let Some(params) = params(context) else {
        return String::new();
    };
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };

    let slot = unsafe { params.add(offset as usize) };

    // SAFETY: 该槽位持有已初始化的 FName。
    let needed = unsafe { (reflection.copy_name_param)(slot, ptr::null_mut(), 0) };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.copy_name_param)(slot, buffer.as_mut_ptr() as *mut c_char, buffer.len() as i32)
    };
    if written < 0 {
        return String::new();
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).unwrap_or_default()
}

/// 读取一个 `FText` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_text(context: *const sys::RsScriptCallContext, index: usize) -> String {
    let Some(offset) = offset(context, index) else {
        return String::new();
    };
    let Some(params) = params(context) else {
        return String::new();
    };
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };

    let slot = unsafe { params.add(offset as usize) };

    // SAFETY: 该槽位持有已初始化的 FText。
    let needed = unsafe { (reflection.copy_text_param)(slot, ptr::null_mut(), 0) };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.copy_text_param)(slot, buffer.as_mut_ptr() as *mut c_char, buffer.len() as i32)
    };
    if written < 0 {
        return String::new();
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).unwrap_or_default()
}

/// 读取一个 `FUtf8String` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_utf8_string(context: *const sys::RsScriptCallContext, index: usize) -> String {
    let Some(offset) = offset(context, index) else {
        return String::new();
    };
    let Some(params) = params(context) else {
        return String::new();
    };
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };

    let slot = unsafe { params.add(offset as usize) };

    // SAFETY: 该槽位持有已初始化的 FUtf8String。
    let needed = unsafe { (reflection.copy_utf8_string_param)(slot, ptr::null_mut(), 0) };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.copy_utf8_string_param)(
            slot,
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

/// 将可变 `FText` 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_text(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) {
    let Some(offset) = offset(context, index) else {
        return;
    };
    let Some(params) = params(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 该槽位持有已初始化的 FText。
    unsafe { (reflection.set_text_param)(params.add(offset as usize), value.as_ptr()) };
}

/// 读取 `FSoftObjectPtr` 参数的路径。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_soft_path(context: *const sys::RsScriptCallContext, index: usize) -> String {
    let Some(offset) = offset(context, index) else {
        return String::new();
    };
    let Some(params) = params(context) else {
        return String::new();
    };
    let Some(reflection) = binds::reflection() else {
        return String::new();
    };

    let slot = unsafe { params.add(offset as usize) };

    // SAFETY: 该槽位持有已初始化的软对象指针。
    let needed = unsafe { (reflection.copy_soft_path_param)(slot, ptr::null_mut(), 0) };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = unsafe {
        (reflection.copy_soft_path_param)(
            slot,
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

/// 将可变 `FSoftObjectPtr` 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_soft_path(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) {
    let Some(offset) = offset(context, index) else {
        return;
    };
    let Some(params) = params(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 该槽位持有已初始化的软对象指针。
    unsafe { (reflection.set_soft_path_param)(params.add(offset as usize), value.as_ptr()) };
}

/// 将可变 `FName` 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_name(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) {
    let Some(offset) = offset(context, index) else {
        return;
    };
    let Some(params) = params(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 该槽位持有已初始化的 FName。
    unsafe { (reflection.set_name_param)(params.add(offset as usize), value.as_ptr()) };
}

macro_rules! write_return {
    ($name:ident, $ty:ty) => {
        /// # Safety
        /// 参见模块文档。
        pub unsafe fn $name(context: *const sys::RsScriptCallContext, value: $ty) {
            let Some(address) = return_address(context) else {
                return;
            };

            // SAFETY: 宿主已分配并初始化返回槽位。
            unsafe { ptr::write_unaligned(address as *mut $ty, value) };
        }
    };
}

write_return!(write_return_i32, i32);
write_return!(write_return_f32, f32);
write_return!(write_return_f64, f64);
write_return!(write_return_u8, u8);
write_return!(write_return_i16, i16);
write_return!(write_return_u16, u16);
write_return!(write_return_i64, i64);
write_return!(write_return_u64, u64);
write_return!(write_return_i8, i8);

macro_rules! write_param {
    ($name:ident, $ty:ty) => {
        /// 将可变引用参数写回宿主缓冲区。
        ///
        /// # Safety
        /// 参见模块文档。
        pub unsafe fn $name(context: *const sys::RsScriptCallContext, index: usize, value: $ty) {
            let Some(offset) = offset(context, index) else {
                return;
            };
            let Some(params) = params(context) else {
                return;
            };

            // SAFETY: 宿主已按该参数类型初始化该槽位。
            unsafe { ptr::write_unaligned(params.add(offset as usize) as *mut $ty, value) };
        }
    };
}

write_param!(write_param_i32, i32);
write_param!(write_param_f32, f32);
write_param!(write_param_f64, f64);
write_param!(write_param_u8, u8);
write_param!(write_param_i16, i16);
write_param!(write_param_u16, u16);
write_param!(write_param_i64, i64);
write_param!(write_param_u64, u64);
write_param!(write_param_i8, i8);

/// 将可变 `bool` 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_bool(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: bool,
) {
    unsafe { write_param_u8(context, index, u8::from(value)) };
}

/// 写入 `bool` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_bool(context: *const sys::RsScriptCallContext, value: bool) {
    unsafe { write_return_u8(context, u8::from(value)) };
}

/// 将可变对象参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: u64,
) {
    let Some(offset) = offset(context, index) else {
        return;
    };
    let Some(params) = params(context) else {
        return;
    };

    // SAFETY: 对象属性为指针大小，且已初始化。
    unsafe { ptr::write_unaligned(params.add(offset as usize) as *mut usize, value as usize) };
}

/// 写入对象返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_object(context: *const sys::RsScriptCallContext, value: u64) {
    let Some(address) = return_address(context) else {
        return;
    };

    // SAFETY: 对象属性为指针大小，且已初始化。
    unsafe { ptr::write_unaligned(address as *mut usize, value as usize) };
}

/// 写入 `FString` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_string(context: *const sys::RsScriptCallContext, value: &str) {
    let Some(address) = return_address(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 返回槽位持有已初始化的 FString。
    unsafe {
        (reflection.set_string_param)(address, value.as_ptr());
    }
}

/// 写入 `FUtf8String` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_utf8_string(context: *const sys::RsScriptCallContext, value: &str) {
    let Some(address) = return_address(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 返回槽位持有已初始化的 FUtf8String。
    unsafe {
        (reflection.set_utf8_string_param)(address, value.as_ptr());
    }
}

/// 写入 `FName` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_name(context: *const sys::RsScriptCallContext, value: &str) {
    let Some(address) = return_address(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 返回槽位持有已初始化的 FName。
    unsafe {
        (reflection.set_name_param)(address, value.as_ptr());
    }
}

/// 写入 `FText` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_text(context: *const sys::RsScriptCallContext, value: &str) {
    let Some(address) = return_address(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 返回槽位持有已初始化的 FText。
    unsafe {
        (reflection.set_text_param)(address, value.as_ptr());
    }
}

/// 写入 `FSoftObjectPtr` 返回路径。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_soft_path(context: *const sys::RsScriptCallContext, value: &str) {
    let Some(address) = return_address(context) else {
        return;
    };
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 返回槽位持有已初始化的软对象指针。
    unsafe {
        (reflection.set_soft_path_param)(address, value.as_ptr());
    }
}

fn call_context<'a>(
    context: *const sys::RsScriptCallContext,
) -> Option<&'a sys::RsScriptCallContext> {
    // SAFETY: 宿主在调用期间保持 context 有效。
    unsafe { context.as_ref() }
}

/// 数组函数参数中的元素数量。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn param_array_length(context: *const sys::RsScriptCallContext, index: usize) -> i32 {
    let Some(context) = call_context(context) else {
        return 0;
    };
    if context.params.is_null() || context.function.is_null() {
        return 0;
    }
    let Some(reflection) = binds::reflection() else {
        return 0;
    };

    // SAFETY: 宿主解析该参数属性及其数组辅助函数。
    unsafe {
        (reflection.get_param_array_length)(
            context.params,
            context.function as *mut core::ffi::c_void,
            index as i32,
        )
    }
}

/// 调整数组函数参数的大小。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn resize_param_array(
    context: *const sys::RsScriptCallContext,
    index: usize,
    length: i32,
) -> bool {
    let Some(context) = call_context(context) else {
        return false;
    };
    if context.params.is_null() || context.function.is_null() {
        return false;
    }
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    // SAFETY: 宿主解析该参数属性及其数组辅助函数。
    unsafe {
        (reflection.resize_param_array)(
            context.params,
            context.function as *mut core::ffi::c_void,
            index as i32,
            length,
        )
    }
}

/// 可选参数是否已设置。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn is_param_optional_set(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    // SAFETY: 宿主按描述符解析该 optional 参数。
    unsafe { (reflection.is_param_optional_set)(params, function, index as i32) }
}

/// 清除可选参数，使其变为 `None`。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn clear_param_optional(context: *const sys::RsScriptCallContext, index: usize) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    // SAFETY: 宿主按描述符解析该 optional 参数。
    unsafe { (reflection.clear_param_optional)(params, function, index as i32) }
}

fn param_optional_number(context: *const sys::RsScriptCallContext, index: usize, kind: u32) -> f64 {
    let Some((reflection, params, function)) = param_call(context) else {
        return 0.0;
    };

    // SAFETY: 宿主按描述符解析该 optional 参数。
    unsafe { (reflection.get_param_optional_number)(params, function, index as i32, kind) }
}

fn param_optional_string(context: *const sys::RsScriptCallContext, index: usize) -> String {
    let Some((reflection, params, function)) = param_call(context) else {
        return String::new();
    };

    // SAFETY: 先探测容量，再进行限定范围的拷贝。
    let needed = unsafe {
        (reflection.get_param_optional_string)(params, function, index as i32, ptr::null_mut(), 0)
    };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    // SAFETY: 缓冲区容量足够容纳宿主报告的字节数。
    let written = unsafe {
        (reflection.get_param_optional_string)(
            params,
            function,
            index as i32,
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

fn param_optional_object(context: *const sys::RsScriptCallContext, index: usize) -> u64 {
    let Some((reflection, params, function)) = param_call(context) else {
        return 0;
    };

    // SAFETY: 宿主按描述符解析该 optional 参数。
    unsafe { (reflection.get_param_optional_object)(params, function, index as i32) }
}

fn set_param_optional_number(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
    value: f64,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    // SAFETY: 宿主按描述符解析该 optional 参数。
    unsafe { (reflection.set_param_optional_number)(params, function, index as i32, kind, value) }
}

fn set_param_optional_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 宿主会把 UTF-8 值拷贝到 optional 内部。
    unsafe {
        (reflection.set_param_optional_string)(params, function, index as i32, value.as_ptr())
    }
}

fn set_param_optional_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: u64,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    // SAFETY: 宿主会把对象 id 解析为内部引用。
    unsafe { (reflection.set_param_optional_object)(params, function, index as i32, value) }
}

fn return_optional_value_address(
    context: *const sys::RsScriptCallContext,
) -> Option<(*mut u8, *mut core::ffi::c_void)> {
    let context_ref = call_context(context)?;
    if context_ref.return_address.is_null() || context_ref.function.is_null() {
        return None;
    }

    Some((context_ref.return_address, context_ref.function as *mut core::ffi::c_void))
}

/// 将 optional 返回值设为 `None`。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn clear_return_optional(context: *const sys::RsScriptCallContext) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Some((address, function)) = return_optional_value_address(context) else {
        return false;
    };

    // SAFETY: 返回槽位与函数属于同一次调用。
    unsafe { (reflection.clear_return_optional)(address, function) }
}

/// 写入 optional 数值返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_optional_number(
    context: *const sys::RsScriptCallContext,
    kind: u32,
    value: f64,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Some((address, function)) = return_optional_value_address(context) else {
        return false;
    };

    // SAFETY: 返回槽位与函数属于同一次调用。
    unsafe { (reflection.set_return_optional_number)(address, function, kind, value) }
}

/// 写入 optional 字符串返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_optional_string(
    context: *const sys::RsScriptCallContext,
    value: &str,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Some((address, function)) = return_optional_value_address(context) else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 返回槽位与函数属于同一次调用。
    unsafe { (reflection.set_return_optional_string)(address, function, value.as_ptr()) }
}

/// 写入 optional 对象返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_optional_object(
    context: *const sys::RsScriptCallContext,
    value: u64,
) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Some((address, function)) = return_optional_value_address(context) else {
        return false;
    };

    // SAFETY: 返回槽位与函数属于同一次调用。
    unsafe { (reflection.set_return_optional_object)(address, function, value) }
}

/// 读取可选 `i32` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_i32(context: *const sys::RsScriptCallContext, index: usize) -> i32 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_INT32) as i32
}

/// 读取可选 `f32` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_f32(context: *const sys::RsScriptCallContext, index: usize) -> f32 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_FLOAT) as f32
}

/// 读取可选 `f64` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_f64(context: *const sys::RsScriptCallContext, index: usize) -> f64 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_DOUBLE)
}

/// 读取可选 `bool` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_bool(context: *const sys::RsScriptCallContext, index: usize) -> bool {
    param_optional_number(context, index, sys::SCRIPT_TYPE_BOOL) != 0.0
}

/// 读取可选 `u8` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_u8(context: *const sys::RsScriptCallContext, index: usize) -> u8 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_UINT8) as u8
}

/// 读取可选 `i16` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_i16(context: *const sys::RsScriptCallContext, index: usize) -> i16 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_INT16) as i16
}

/// 读取可选 `u16` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_u16(context: *const sys::RsScriptCallContext, index: usize) -> u16 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_UINT16) as u16
}

/// 读取可选 `i64` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_i64(context: *const sys::RsScriptCallContext, index: usize) -> i64 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_INT64) as i64
}

/// 读取可选 `u64` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_u64(context: *const sys::RsScriptCallContext, index: usize) -> u64 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_UINT64) as u64
}

/// 读取可选 `i8` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_i8(context: *const sys::RsScriptCallContext, index: usize) -> i8 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_INT8) as i8
}

/// 读取可选字符串、名称或文本参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> String {
    param_optional_string(context, index)
}

/// 读取可选对象参数 id。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_object(context: *const sys::RsScriptCallContext, index: usize) -> u64 {
    param_optional_object(context, index)
}

/// 将可选参数写为 `None`。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_optional_none(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> bool {
    unsafe { clear_param_optional(context, index) }
}

/// 写入可选数值参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_optional_number(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
    value: f64,
) -> bool {
    set_param_optional_number(context, index, kind, value)
}

/// 写入可选字符串参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_optional_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) -> bool {
    set_param_optional_string(context, index, value)
}

/// 写入可选对象参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_optional_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: u64,
) -> bool {
    set_param_optional_object(context, index, value)
}

fn set_param_array_number(
    context: *const sys::RsScriptCallContext,
    index: usize,
    element: i32,
    kind: u32,
    value: f64,
) {
    let Some(context) = call_context(context) else {
        return;
    };
    if context.params.is_null() || context.function.is_null() {
        return;
    }
    let Some(reflection) = binds::reflection() else {
        return;
    };

    // SAFETY: 宿主解析该参数属性及其数组辅助函数。
    unsafe {
        (reflection.set_param_array_number)(
            context.params,
            context.function as *mut core::ffi::c_void,
            index as i32,
            element,
            kind,
            value,
        );
    }
}

fn set_param_array_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    element: i32,
    value: &str,
) {
    let Some(context) = call_context(context) else {
        return;
    };
    if context.params.is_null() || context.function.is_null() {
        return;
    }
    let Some(reflection) = binds::reflection() else {
        return;
    };
    let Ok(value) = CString::new(value) else {
        return;
    };

    // SAFETY: 宿主解析该参数属性及其数组辅助函数。
    unsafe {
        (reflection.set_param_array_string)(
            context.params,
            context.function as *mut core::ffi::c_void,
            index as i32,
            element,
            value.as_ptr(),
        );
    }
}

fn set_param_array_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    element: i32,
    value: u64,
) {
    let Some(context) = call_context(context) else {
        return;
    };
    if context.params.is_null() || context.function.is_null() {
        return;
    }
    let Some(reflection) = binds::reflection() else {
        return;
    };

    // SAFETY: 宿主解析该参数属性及其数组辅助函数。
    unsafe {
        (reflection.set_param_array_object)(
            context.params,
            context.function as *mut core::ffi::c_void,
            index as i32,
            element,
            value,
        );
    }
}

/// 函数参数容器中元素所在的位置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamAccess {
    /// 数组元素。
    Array,
    /// 映射键。
    MapKey,
    /// 映射值。
    MapValue,
    /// 集合元素。
    Set,
}

fn param_call(
    context: *const sys::RsScriptCallContext,
) -> Option<(&'static binds::ReflectionBinds, *mut u8, *mut core::ffi::c_void)> {
    let context = call_context(context)?;
    if context.params.is_null() || context.function.is_null() {
        return None;
    }

    Some((binds::reflection()?, context.params, context.function as *mut core::ffi::c_void))
}

fn param_container_length(
    context: *const sys::RsScriptCallContext,
    index: usize,
    access: ParamAccess,
) -> i32 {
    let Some((reflection, params, function)) = param_call(context) else {
        return 0;
    };

    // SAFETY: 宿主按描述符解析该参数属性。
    unsafe {
        match access {
            ParamAccess::Array => {
                (reflection.get_param_array_length)(params, function, index as i32)
            }
            ParamAccess::MapKey | ParamAccess::MapValue => {
                (reflection.get_param_map_length)(params, function, index as i32)
            }
            ParamAccess::Set => (reflection.get_param_set_length)(params, function, index as i32),
        }
    }
}

fn param_container_number(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    kind: u32,
    access: ParamAccess,
) -> f64 {
    let Some((reflection, params, function)) = param_call(context) else {
        return 0.0;
    };

    // SAFETY: 宿主按描述符解析该参数属性及其容器辅助函数。
    unsafe {
        match access {
            ParamAccess::Array => {
                (reflection.get_param_array_number)(params, function, index as i32, entry, kind)
            }
            ParamAccess::MapKey => {
                (reflection.get_param_map_key_number)(params, function, index as i32, entry, kind)
            }
            ParamAccess::MapValue => {
                (reflection.get_param_map_value_number)(params, function, index as i32, entry, kind)
            }
            ParamAccess::Set => (reflection.get_param_set_element_number)(
                params,
                function,
                index as i32,
                entry,
                kind,
            ),
        }
    }
}

fn param_container_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: ParamAccess,
) -> String {
    let Some((reflection, params, function)) = param_call(context) else {
        return String::new();
    };

    let reader = match access {
        ParamAccess::Array => reflection.get_param_array_string,
        ParamAccess::MapKey => reflection.get_param_map_key_string,
        ParamAccess::MapValue => reflection.get_param_map_value_string,
        ParamAccess::Set => reflection.get_param_set_element_string,
    };

    // SAFETY: 先探测容量，再进行限定范围的拷贝。
    let needed = unsafe { reader(params, function, index as i32, entry, ptr::null_mut(), 0) };
    if needed < 0 {
        return String::new();
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    // SAFETY: 缓冲区容量足够容纳宿主报告的字节数。
    let written = unsafe {
        reader(
            params,
            function,
            index as i32,
            entry,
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

fn param_container_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: ParamAccess,
) -> u64 {
    let Some((reflection, params, function)) = param_call(context) else {
        return 0;
    };

    // SAFETY: 宿主按描述符解析该参数属性及其容器辅助函数。
    unsafe {
        match access {
            ParamAccess::Array => {
                (reflection.get_param_array_object)(params, function, index as i32, entry)
            }
            ParamAccess::MapKey => {
                (reflection.get_param_map_key_object)(params, function, index as i32, entry)
            }
            ParamAccess::MapValue => {
                (reflection.get_param_map_value_object)(params, function, index as i32, entry)
            }
            ParamAccess::Set => {
                (reflection.get_param_set_element_object)(params, function, index as i32, entry)
            }
        }
    }
}

fn clear_param_container(
    context: *const sys::RsScriptCallContext,
    index: usize,
    access: ParamAccess,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    // SAFETY: 宿主按描述符解析该参数属性。
    unsafe {
        match access {
            ParamAccess::MapKey | ParamAccess::MapValue => {
                (reflection.clear_param_map)(params, function, index as i32)
            }
            ParamAccess::Set => (reflection.clear_param_set)(params, function, index as i32),
            ParamAccess::Array => false,
        }
    }
}

fn add_param_map_value(
    context: *const sys::RsScriptCallContext,
    index: usize,
    key: &OwnedScriptValue,
    value: &OwnedScriptValue,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };
    let key = key.as_value();
    let value = value.as_value();

    // SAFETY: 两个值在本次宿主调用期间保持有效。
    unsafe { (reflection.add_param_map_value)(params, function, index as i32, &key, &value) }
}

fn add_param_set_value(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &OwnedScriptValue,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };
    let value = value.as_value();

    // SAFETY: 该值在本次宿主调用期间保持有效。
    unsafe { (reflection.add_param_set_value)(params, function, index as i32, &value) }
}

/// 可以跨函数参数边界传递的单个容器元素类型。
pub trait ParamElement: Sized {
    /// 元素的反射种类。
    const KIND: u32;

    /// 从宿主参数缓冲区读取一个元素。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self;

    /// 将一个数组元素回写到宿主参数缓冲区。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    );
}

fn param_element_optional_set(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: ParamAccess,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    // SAFETY: 宿主按描述符解析该容器元素。
    unsafe {
        match access {
            ParamAccess::Array => {
                (reflection.is_param_array_optional_set)(params, function, index as i32, entry)
            }
            ParamAccess::MapValue => {
                (reflection.is_param_map_value_optional_set)(params, function, index as i32, entry)
            }
            ParamAccess::Set => (reflection.is_param_set_element_optional_set)(
                params,
                function,
                index as i32,
                entry,
            ),
            ParamAccess::MapKey => false,
        }
    }
}

fn clear_param_element_optional(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: ParamAccess,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    // SAFETY: 宿主按描述符解析该容器元素。
    unsafe {
        match access {
            ParamAccess::Array => {
                (reflection.clear_param_array_optional)(params, function, index as i32, entry)
            }
            ParamAccess::MapValue => {
                (reflection.clear_param_map_value_optional)(params, function, index as i32, entry)
            }
            ParamAccess::Set => {
                (reflection.clear_param_set_element_optional)(params, function, index as i32, entry)
            }
            ParamAccess::MapKey => false,
        }
    }
}

impl<T: ParamElement> ParamElement for Option<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_OPTIONAL;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        if param_element_optional_set(context, index, entry, access) {
            // SAFETY: 由调用方保证上下文与元素索引有效。
            Some(unsafe { T::read_param_element(context, index, entry, access) })
        } else {
            None
        }
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
        value: &Self,
    ) {
        match value {
            // SAFETY: 由调用方保证上下文与元素索引有效。
            Some(value) => unsafe { T::write_param_element(context, index, entry, access, value) },
            None => {
                clear_param_element_optional(context, index, entry, access);
            }
        }
    }
}

macro_rules! param_element_number {
    ($type:ty, $kind:expr, $from:expr) => {
        impl ParamElement for $type {
            const KIND: u32 = $kind;

            unsafe fn read_param_element(
                context: *const sys::RsScriptCallContext,
                index: usize,
                entry: i32,
                access: ParamAccess,
            ) -> Self {
                $from(param_container_number(context, index, entry, Self::KIND, access))
            }

            unsafe fn write_param_element(
                context: *const sys::RsScriptCallContext,
                index: usize,
                entry: i32,
                _access: ParamAccess,
                value: &Self,
            ) {
                set_param_array_number(context, index, entry, Self::KIND, *value as f64);
            }
        }
    };
}

param_element_number!(i32, sys::SCRIPT_TYPE_INT32, |value| value as i32);
param_element_number!(u32, sys::SCRIPT_TYPE_INT32, |value| value as u32);
param_element_number!(f32, sys::SCRIPT_TYPE_FLOAT, |value| value as f32);
param_element_number!(f64, sys::SCRIPT_TYPE_DOUBLE, |value| value);
param_element_number!(u8, sys::SCRIPT_TYPE_UINT8, |value| value as u8);
param_element_number!(i16, sys::SCRIPT_TYPE_INT16, |value| value as i16);
param_element_number!(u16, sys::SCRIPT_TYPE_UINT16, |value| value as u16);
param_element_number!(i64, sys::SCRIPT_TYPE_INT64, |value| value as i64);
param_element_number!(u64, sys::SCRIPT_TYPE_UINT64, |value| value as u64);
param_element_number!(i8, sys::SCRIPT_TYPE_INT8, |value| value as i8);

impl ParamElement for bool {
    const KIND: u32 = sys::SCRIPT_TYPE_BOOL;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        param_container_number(context, index, entry, Self::KIND, access) != 0.0
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_number(
            context,
            index,
            entry,
            Self::KIND,
            if *value {
                1.0
            } else {
                0.0
            },
        );
    }
}

impl ParamElement for String {
    const KIND: u32 = sys::SCRIPT_TYPE_STRING;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        param_container_string(context, index, entry, access)
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_string(context, index, entry, value);
    }
}

impl ParamElement for FName {
    const KIND: u32 = sys::SCRIPT_TYPE_NAME;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        Self::new(param_container_string(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_string(context, index, entry, value.as_str());
    }
}

impl ParamElement for FText {
    const KIND: u32 = sys::SCRIPT_TYPE_TEXT;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        Self::new(param_container_string(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_string(context, index, entry, value.as_str());
    }
}

impl<T: ?Sized> ParamElement for UObj<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_OBJECT;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        UObj::from_id(param_container_object(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_object(context, index, entry, value.id());
    }
}

impl<T: ?Sized> ParamElement for crate::script::weak_ptr::WeakObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_WEAK_OBJECT;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        Self::from_id(param_container_object(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_object(context, index, entry, value.id());
    }
}

impl<T: ?Sized> ParamElement for crate::script::lazy_ptr::LazyObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_LAZY_OBJECT;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        Self::from_id(param_container_object(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_object(context, index, entry, value.id());
    }
}

impl<T: ?Sized> ParamElement for SubclassOf<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_CLASS;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        Self::from_id(param_container_object(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_object(context, index, entry, value.id());
    }
}

impl<T: ?Sized> ParamElement for SoftObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_SOFT_OBJECT;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        Self::new(param_container_string(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_string(context, index, entry, value.as_str());
    }
}

impl<T: ?Sized> ParamElement for SoftClassPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_SOFT_CLASS;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> Self {
        Self::new(param_container_string(context, index, entry, access))
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) {
        set_param_array_string(context, index, entry, value.as_str());
    }
}

/// 可以跨函数参数边界传递的数组类型。
pub trait ParamArray: Sized {
    /// 从宿主参数缓冲区读取整个数组。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_array(context: *const sys::RsScriptCallContext, index: usize) -> Self;

    /// 将整个数组回写到宿主参数缓冲区。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_array(&self, context: *const sys::RsScriptCallContext, index: usize);
}

impl<T: ParamElement> ParamArray for RsArray<T> {
    unsafe fn read_param_array(context: *const sys::RsScriptCallContext, index: usize) -> Self {
        // SAFETY: 由调用方保证该上下文在该数组参数期间有效。
        let length = param_container_length(context, index, ParamAccess::Array);
        let mut array = RsArray::new();
        for entry in 0..length.max(0) {
            // SAFETY: 元素索引落在宿主报告的数组长度内。
            array.push(unsafe { T::read_param_element(context, index, entry, ParamAccess::Array) });
        }
        array
    }

    unsafe fn write_param_array(&self, context: *const sys::RsScriptCallContext, index: usize) {
        // SAFETY: 由调用方保证该上下文在该数组参数期间有效。
        if !unsafe { resize_param_array(context, index, self.len() as i32) } {
            return;
        }

        for (entry, value) in self.iter().enumerate() {
            // SAFETY: 调整大小后，元素索引与宿主存储保持同步。
            unsafe {
                T::write_param_element(context, index, entry as i32, ParamAccess::Array, value)
            };
        }
    }
}

/// 可以跨函数参数边界传递的映射类型。
pub trait ParamMap: Sized {
    /// 从宿主参数缓冲区读取整个映射。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_map(context: *const sys::RsScriptCallContext, index: usize) -> Self;

    /// 将整个映射回写到宿主参数缓冲区。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_map(&self, context: *const sys::RsScriptCallContext, index: usize);
}

impl<K, V> ParamMap for RsMap<K, V>
where
    K: ParamElement + ToOwnedScriptValue + RurealKey,
    V: ParamElement + ToOwnedScriptValue,
{
    unsafe fn read_param_map(context: *const sys::RsScriptCallContext, index: usize) -> Self {
        // SAFETY: 由调用方保证该上下文在该映射参数期间有效。
        let length = param_container_length(context, index, ParamAccess::MapKey);
        let mut map = RsMap::new();
        for entry in 0..length.max(0) {
            // SAFETY: 条目索引落在宿主报告的映射长度内。
            let key = unsafe { K::read_param_element(context, index, entry, ParamAccess::MapKey) };
            // SAFETY: 同上。
            let value =
                unsafe { V::read_param_element(context, index, entry, ParamAccess::MapValue) };
            map.insert(key, value);
        }
        map
    }

    unsafe fn write_param_map(&self, context: *const sys::RsScriptCallContext, index: usize) {
        // SAFETY: 由调用方保证该上下文在该映射参数期间有效。
        if !clear_param_container(context, index, ParamAccess::MapValue) {
            return;
        }

        for (key, value) in self.iter() {
            // SAFETY: 每个条目均持有在宿主调用期间有效的拥有式值。
            add_param_map_value(
                context,
                index,
                &key.to_owned_script_value(),
                &value.to_owned_script_value(),
            );
        }
    }
}

/// 可以跨函数参数边界传递的集合类型。
pub trait ParamSet: Sized {
    /// 从宿主参数缓冲区读取整个集合。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_set(context: *const sys::RsScriptCallContext, index: usize) -> Self;

    /// 将整个集合回写到宿主参数缓冲区。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_set(&self, context: *const sys::RsScriptCallContext, index: usize);
}

impl<T> ParamSet for RsSet<T>
where
    T: ParamElement + ToOwnedScriptValue + RurealKey,
{
    unsafe fn read_param_set(context: *const sys::RsScriptCallContext, index: usize) -> Self {
        // SAFETY: 由调用方保证该上下文在该集合参数期间有效。
        let length = param_container_length(context, index, ParamAccess::Set);
        let mut set = RsSet::new();
        for entry in 0..length.max(0) {
            // SAFETY: 元素索引落在宿主报告的集合长度内。
            set.insert(unsafe { T::read_param_element(context, index, entry, ParamAccess::Set) });
        }
        set
    }

    unsafe fn write_param_set(&self, context: *const sys::RsScriptCallContext, index: usize) {
        // SAFETY: 由调用方保证该上下文在该集合参数期间有效。
        if !clear_param_container(context, index, ParamAccess::Set) {
            return;
        }

        for value in self.iter() {
            // SAFETY: 该值在宿主调用期间保持有效。
            add_param_set_value(context, index, &value.to_owned_script_value());
        }
    }
}
