//! 生成的跳板所使用的参数缓冲区访问。
//!
//! # Safety
//! 本模块的函数均接收宿主在调用脚本函数时提供的 `RsScriptCallContext` 指针。
//! 调用方必须保证该指针非空且在整个调用期间保持有效，`index` 落在描述符声明的
//! 参数数量范围内，且目标槽位已由宿主按参数类型初始化、Rust 侧类型与反射类型的
//! 内存布局一致。

use core::ffi::{c_char, c_void};
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binding::object::UObj;
use crate::binds;
use crate::script::cell;
use crate::script::container::{RsArray, RsMap, RsSet, RurealKey};
use crate::script::structure::ScriptStructBlittable;
use crate::script::value::{OwnedScriptValue, ScriptEnum, ToOwnedScriptValue};
use crate::{RurealError, RurealResult};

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

fn function(context: *const sys::RsScriptCallContext) -> Option<*mut c_void> {
    if context.is_null() {
        return None;
    }

    // SAFETY: context 在本次调用期间有效；函数句柄由宿主持有。
    let function = unsafe { (*context).function };
    (!function.is_null()).then_some(function.cast_mut())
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

/// Reads an enum parameter's exact discriminant through the host's reflected slot width.
///
/// # Safety
/// The parameter index must be declared by the callback's descriptor. The host frame
/// must remain live for the duration of this call.
#[doc(hidden)]
pub unsafe fn read_enum_discriminant(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> Option<i64> {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return None;
    };
    #[cfg(test)]
    if let Some(override_binding) = tests::enum_param_override() {
        let read = override_binding?;
        let mut bits = 0u64;
        // SAFETY: The frame is live and the host validates the parameter slot and its enum metadata.
        return if unsafe { read(params, function, index, &mut bits) } {
            Some(bits as i64)
        } else {
            None
        };
    }

    let reflection = binds::reflection()?;
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::FRAME_MODE_TOP_ENUM,
        ptr::null_mut(),
        0,
    );
    ok.then_some(payload.bits as i64)
}

/// Writes an enum output parameter using the host's reflected slot width.
///
/// # Safety
/// The context must be null or point to a live host call frame, and the parameter
/// index must be declared by the callback's descriptor.
#[doc(hidden)]
pub unsafe fn write_param_enum(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: i64,
) -> bool {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return false;
    };
    #[cfg(test)]
    if let Some(override_binding) = tests::set_param_enum_override() {
        let Some(write) = override_binding else {
            return false;
        };
        // SAFETY: The frame is live and the host validates the parameter slot and its enum metadata.
        return unsafe { write(params, function, index, value as u64) };
    }

    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let payload = sys::RsValuePayload {
        bits: value as u64,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::FRAME_MODE_TOP_ENUM,
        &payload,
    )
}

/// Writes an enum return value using the host's reflected slot width.
///
/// # Safety
/// The context must be null or point to a live host call frame.
#[doc(hidden)]
pub unsafe fn write_return_enum(context: *const sys::RsScriptCallContext, value: i64) -> bool {
    let (Some(address), Some(function)) = (return_address(context), function(context)) else {
        return false;
    };
    #[cfg(test)]
    if let Some(override_binding) = tests::set_return_enum_override() {
        let Some(write) = override_binding else {
            return false;
        };
        // SAFETY: The return slot belongs to the live call frame, and the host validates its enum metadata.
        return unsafe { write(address, function, value as u64) };
    }

    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let payload = sys::RsValuePayload {
        bits: value as u64,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::FRAME_MODE_TOP_ENUM,
        &payload,
    )
}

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
pub unsafe fn read_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
) -> u64 {
    let Some(offset) = offset(context, index) else {
        return 0;
    };
    let Some(params) = params(context) else {
        return 0;
    };

    // The host validates the actual FProperty against the declared kind and performs
    // property-specific object/weak/lazy/interface extraction.
    if let (Some(reflection), Some(function)) = (binds::reflection(), function(context))
        && reflection.value_codec_frame_cell_read.is_some()
    {
        let (_, payload) = cell::frame_read(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM_BY_OFFSET,
            offset,
            -1,
            cell::FRAME_ACCESS_TOP,
            kind,
            cell::MODE_OBJECT,
            ptr::null_mut(),
            0,
        );
        return payload.object_id;
    }
    legacy_object_id(params, offset, kind)
}

/// Fallback for hosts without the typed binder: only plain object/class slots are pointers.
fn legacy_object_id(params: *mut u8, offset: i32, kind: u32) -> u64 {
    if kind != sys::SCRIPT_TYPE_OBJECT && kind != sys::SCRIPT_TYPE_CLASS {
        return 0;
    }
    let Some(reflection) = binds::reflection() else {
        return 0;
    };

    // SAFETY: 对象属性为指针大小，且该槽位已初始化。
    let pointer =
        unsafe { ptr::read_unaligned(params.add(offset as usize) as *const *const c_void) };
    // SAFETY: 宿主把存活对象转换为稳定 id；空指针同样由宿主处理。
    unsafe { (reflection.get_object_id)(pointer) }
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
    let Some(capacity) = needed.checked_add(1) else {
        return String::new();
    };

    let mut buffer = vec![0u8; capacity as usize];
    let written = unsafe {
        (reflection.copy_string_param)(slot, buffer.as_mut_ptr() as *mut c_char, capacity)
    };
    if written < 0 || written > needed {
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
) -> bool {
    let Some(offset) = offset(context, index) else {
        return false;
    };
    let Some(params) = params(context) else {
        return false;
    };

    // SAFETY: 宿主已按匹配的布局初始化该槽位。
    unsafe { ptr::write_unaligned(params.add(offset as usize) as *mut T, value) };
    true
}

/// 写入 POD 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_value<T: ScriptStructBlittable>(
    context: *const sys::RsScriptCallContext,
    value: T,
) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };

    // SAFETY: 宿主已分配并初始化返回槽位，且布局匹配。
    unsafe { ptr::write_unaligned(address as *mut T, value) };
    true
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
    let Some(capacity) = needed.checked_add(1) else {
        return String::new();
    };

    let mut buffer = vec![0u8; capacity as usize];
    let written =
        unsafe { (reflection.copy_name_param)(slot, buffer.as_mut_ptr() as *mut c_char, capacity) };
    if written < 0 || written > needed {
        return String::new();
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).unwrap_or_default()
}

/// 读取一个 `FText` 参数，并恢复其命名空间、键与源字符串。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_text(context: *const sys::RsScriptCallContext, index: usize) -> crate::FText {
    let Some(offset) = offset(context, index) else {
        return crate::FText::new("");
    };
    let Some(params) = params(context) else {
        return crate::FText::new("");
    };
    let Some(reflection) = binds::reflection() else {
        return crate::FText::new("");
    };

    let slot = unsafe { params.add(offset as usize) };

    // SAFETY: 该槽位持有已初始化的 FText。
    let needed = unsafe { (reflection.copy_text_param)(slot, ptr::null_mut(), 0) };
    if needed < 0 {
        return crate::FText::new("");
    }
    let Some(capacity) = needed.checked_add(1) else {
        return crate::FText::new("");
    };

    let mut buffer = vec![0u8; capacity as usize];
    let written =
        unsafe { (reflection.copy_text_param)(slot, buffer.as_mut_ptr() as *mut c_char, capacity) };
    if written < 0 || written > needed {
        return crate::FText::new("");
    }

    buffer.truncate(written as usize);
    std::str::from_utf8(&buffer).ok().map_or_else(crate::FText::default, crate::FText::from_wire)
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
    let Some(capacity) = needed.checked_add(1) else {
        return String::new();
    };

    let mut buffer = vec![0u8; capacity as usize];
    let written = unsafe {
        (reflection.copy_utf8_string_param)(slot, buffer.as_mut_ptr() as *mut c_char, capacity)
    };
    if written < 0 || written > needed {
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
    value: &crate::FText,
) -> bool {
    let Some(offset) = offset(context, index) else {
        return false;
    };
    let Some(params) = params(context) else {
        return false;
    };
    let Some(value) = value.try_to_wire().and_then(|wire| CString::new(wire).ok()) else {
        return false;
    };

    // SAFETY: 该槽位持有已初始化的 FText。
    write_text_slot(unsafe { params.add(offset as usize) }, &value)
}

/// 优先使用校验版 setter；旧宿主没有该绑定时退回未校验写入。
fn write_text_slot(slot: *mut u8, wire: &CString) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    if let Some(checked) = reflection.set_text_param_checked {
        // SAFETY: 槽位持有已初始化的 FText，wire 以 NUL 结尾。
        return unsafe { checked(slot, wire.as_ptr()) };
    }
    // SAFETY: 槽位持有已初始化的 FText，wire 以 NUL 结尾。
    unsafe { (reflection.set_text_param)(slot, wire.as_ptr()) };
    true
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
    let Some(capacity) = needed.checked_add(1) else {
        return String::new();
    };

    let mut buffer = vec![0u8; capacity as usize];
    let written = unsafe {
        (reflection.copy_soft_path_param)(slot, buffer.as_mut_ptr() as *mut c_char, capacity)
    };
    if written < 0 || written > needed {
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
) -> bool {
    let Some(offset) = offset(context, index) else {
        return false;
    };
    let Some(params) = params(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 该槽位持有已初始化的软对象指针。
    unsafe { (reflection.set_soft_path_param)(params.add(offset as usize), value.as_ptr()) };
    true
}

/// 将可变 `FName` 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_name(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) -> bool {
    let Some(offset) = offset(context, index) else {
        return false;
    };
    let Some(params) = params(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 该槽位持有已初始化的 FName。
    unsafe { (reflection.set_name_param)(params.add(offset as usize), value.as_ptr()) };
    true
}

/// 将可变 `FString` 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) -> bool {
    let Some(offset) = offset(context, index) else {
        return false;
    };
    let Some(params) = params(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 该槽位持有已初始化的 FString。
    unsafe { (reflection.set_string_param)(params.add(offset as usize), value.as_ptr()) };
    true
}

/// 将可变 `FUtf8String` 参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_utf8_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &str,
) -> bool {
    let Some(offset) = offset(context, index) else {
        return false;
    };
    let Some(params) = params(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 该槽位持有已初始化的 FUtf8String。
    unsafe { (reflection.set_utf8_string_param)(params.add(offset as usize), value.as_ptr()) };
    true
}

macro_rules! write_return {
    ($name:ident, $ty:ty) => {
        /// 写入标量返回值；返回槽不存在时返回 false。
        ///
        /// # Safety
        /// 参见模块文档。
        pub unsafe fn $name(context: *const sys::RsScriptCallContext, value: $ty) -> bool {
            let Some(address) = return_address(context) else {
                return false;
            };

            // SAFETY: 宿主已分配并初始化返回槽位。
            unsafe { ptr::write_unaligned(address as *mut $ty, value) };
            true
        }
    };
}

write_return!(write_return_i32, i32);
write_return!(write_return_u32, u32);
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
        /// 将可变引用参数写回宿主缓冲区；槽位缺失时返回 false。
        ///
        /// # Safety
        /// 参见模块文档。
        pub unsafe fn $name(
            context: *const sys::RsScriptCallContext,
            index: usize,
            value: $ty,
        ) -> bool {
            let Some(offset) = offset(context, index) else {
                return false;
            };
            let Some(params) = params(context) else {
                return false;
            };

            // SAFETY: 宿主已按该参数类型初始化该槽位。
            unsafe { ptr::write_unaligned(params.add(offset as usize) as *mut $ty, value) };
            true
        }
    };
}

write_param!(write_param_i32, i32);
write_param!(write_param_u32, u32);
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
) -> bool {
    unsafe { write_param_u8(context, index, u8::from(value)) }
}

/// 写入 `bool` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_bool(context: *const sys::RsScriptCallContext, value: bool) -> bool {
    unsafe { write_return_u8(context, u8::from(value)) }
}

/// 将可变对象参数回写到宿主缓冲区。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
    value: u64,
) -> bool {
    let Some(offset) = offset(context, index) else {
        return false;
    };
    let Some(params) = params(context) else {
        return false;
    };

    if let (Some(reflection), Some(function)) = (binds::reflection(), function(context))
        && reflection.value_codec_frame_cell_write.is_some()
    {
        let payload = sys::RsValuePayload {
            object_id: value,
            ..sys::RsValuePayload::default()
        };
        return cell::frame_write(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM_BY_OFFSET,
            offset,
            -1,
            cell::FRAME_ACCESS_TOP,
            kind,
            cell::MODE_OBJECT,
            &payload,
        );
    }

    let Some(pointer) = legacy_object_pointer(kind, value) else {
        return false;
    };
    // SAFETY: 对象属性为指针大小，且已初始化。
    unsafe { ptr::write_unaligned(params.add(offset as usize) as *mut *mut c_void, pointer) };
    true
}

/// 写入对象返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_object(
    context: *const sys::RsScriptCallContext,
    kind: u32,
    value: u64,
) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };

    if let (Some(reflection), Some(function)) = (binds::reflection(), function(context))
        && reflection.value_codec_frame_cell_write.is_some()
    {
        let payload = sys::RsValuePayload {
            object_id: value,
            ..sys::RsValuePayload::default()
        };
        return cell::frame_write(
            reflection,
            ptr::null_mut(),
            function,
            address,
            cell::FRAME_TARGET_RETURN,
            0,
            -1,
            cell::FRAME_ACCESS_TOP,
            kind,
            cell::MODE_OBJECT,
            &payload,
        );
    }

    let Some(pointer) = legacy_object_pointer(kind, value) else {
        return false;
    };
    // SAFETY: 对象属性为指针大小，且已初始化。
    unsafe { ptr::write_unaligned(address as *mut *mut c_void, pointer) };
    true
}

/// Resolve a host object id for the legacy plain-object slot layout.
fn legacy_object_pointer(kind: u32, id: u64) -> Option<*mut c_void> {
    if kind != sys::SCRIPT_TYPE_OBJECT && kind != sys::SCRIPT_TYPE_CLASS {
        return None;
    }
    if id == 0 {
        return Some(ptr::null_mut());
    }
    let reflection = binds::reflection()?;
    // SAFETY: 宿主把有效 id 解析为存活对象指针。
    let pointer = unsafe { (reflection.get_object_pointer)(id) };
    (!pointer.is_null()).then_some(pointer)
}

/// 写入 `FString` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_string(context: *const sys::RsScriptCallContext, value: &str) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 返回槽位持有已初始化的 FString。
    unsafe {
        (reflection.set_string_param)(address, value.as_ptr());
    }
    true
}

/// 写入 `FUtf8String` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_utf8_string(
    context: *const sys::RsScriptCallContext,
    value: &str,
) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 返回槽位持有已初始化的 FUtf8String。
    unsafe {
        (reflection.set_utf8_string_param)(address, value.as_ptr());
    }
    true
}

/// 写入 `FName` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_name(context: *const sys::RsScriptCallContext, value: &str) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 返回槽位持有已初始化的 FName。
    unsafe {
        (reflection.set_name_param)(address, value.as_ptr());
    }
    true
}

/// 写入 `FText` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_text(
    context: *const sys::RsScriptCallContext,
    value: &crate::FText,
) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(value) = value.try_to_wire().and_then(|wire| CString::new(wire).ok()) else {
        return false;
    };

    // SAFETY: 返回槽位持有已初始化的 FText。
    write_text_slot(address, &value)
}

/// 写入 `FSoftObjectPtr` 返回路径。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_soft_path(
    context: *const sys::RsScriptCallContext,
    value: &str,
) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    // SAFETY: 返回槽位持有已初始化的软对象指针。
    unsafe {
        (reflection.set_soft_path_param)(address, value.as_ptr());
    }
    true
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

    let mut count = 0;
    cell::frame_container_op(
        reflection,
        context.params,
        context.function as *mut core::ffi::c_void,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        cell::FRAME_CONTAINER_OP_LENGTH,
        cell::FRAME_ACCESS_ARRAY,
        0,
        ptr::null(),
        ptr::null(),
        &mut count,
    );
    count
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

    let mut count = 0;
    cell::frame_container_op(
        reflection,
        context.params,
        context.function as *mut core::ffi::c_void,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        cell::FRAME_CONTAINER_OP_RESIZE,
        cell::FRAME_ACCESS_ARRAY,
        length,
        ptr::null(),
        ptr::null(),
        &mut count,
    )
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

    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::FRAME_MODE_OPTIONAL_PRESENCE_UNCHECKED,
        ptr::null_mut(),
        0,
    );
    ok && payload.is_set
}

/// Checks whether a top-level Optional is set without conflating an invalid slot with `None`.
/// This checks presence only, not the type or value of the inner property.
///
/// # Safety
/// The context must be null or point to a live host call frame. See the module documentation.
#[doc(hidden)]
pub unsafe fn is_param_optional_set_checked(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> RurealResult<bool> {
    param_optional_state_checked(context, index, -1, 4)
}

fn param_optional_state_checked(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: u32,
) -> RurealResult<bool> {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return Err(RurealError::InvalidArgument);
    };

    #[cfg(test)]
    if let Some(override_binding) = tests::optional_state_override() {
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        // SAFETY: The caller keeps the frame live; the host validates the Optional slot.
        return match unsafe { read(params, function, index, entry, access) } {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(RurealError::InvalidArgument),
        };
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        entry,
        access,
        0,
        cell::MODE_PRESENCE,
        ptr::null_mut(),
        0,
    );
    if !ok {
        return Err(RurealError::InvalidArgument);
    }
    Ok(payload.is_set)
}

/// 清除可选参数，使其变为 `None`。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn clear_param_optional(context: *const sys::RsScriptCallContext, index: usize) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    let payload = sys::RsValuePayload::default();
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_PRESENCE,
        &payload,
    )
}

fn param_optional_bits(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
) -> RurealResult<Option<u64>> {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return Err(RurealError::InvalidArgument);
    };
    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::FRAME_MODE_OPTIONAL_BITS,
        ptr::null_mut(),
        0,
    );
    if !ok {
        return Err(RurealError::InvalidArgument);
    }
    if payload.is_set {
        Ok(Some(payload.bits))
    } else {
        Ok(None)
    }
}

fn decode_optional_bits(status: i32, bits: u64) -> RurealResult<Option<u64>> {
    match status {
        0 => Ok(None),
        1 => Ok(Some(bits)),
        _ => Err(RurealError::InvalidArgument),
    }
}

fn param_optional_scalar_checked(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
) -> RurealResult<Option<u64>> {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return Err(RurealError::InvalidArgument);
    };

    #[cfg(test)]
    if let Some(override_binding) = tests::optional_scalar_override() {
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        let mut bits = 0;
        // SAFETY: The frame is live and the host checks the slot type before reading it.
        let status = unsafe { read(params, function, index, kind, &mut bits) };
        return decode_optional_bits(status, bits);
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::FRAME_MODE_OPTIONAL_SCALAR,
        ptr::null_mut(),
        0,
    );
    if !ok {
        return Err(RurealError::InvalidArgument);
    }
    decode_optional_bits(
        if payload.is_set {
            1
        } else {
            0
        },
        payload.bits,
    )
}

macro_rules! read_optional_scalar_checked {
    ($name:ident, $ty:ty, $kind:ident, $decode:expr) => {
        /// Reads a top-level Optional scalar. A missing binding or a mismatched slot is an error.
        ///
        /// # Safety
        /// The context must be null or point to a live host call frame. See the module documentation.
        #[doc(hidden)]
        pub unsafe fn $name(
            context: *const sys::RsScriptCallContext,
            index: usize,
        ) -> RurealResult<Option<$ty>> {
            param_optional_scalar_checked(context, index, sys::$kind)?
                .map($decode)
                .transpose()
                .map_err(|_| RurealError::InvalidArgument)
        }
    };
}

read_optional_scalar_checked!(read_optional_i8_checked, i8, SCRIPT_TYPE_INT8, |bits| i8::try_from(
    bits as i64
));
read_optional_scalar_checked!(read_optional_u8_checked, u8, SCRIPT_TYPE_UINT8, u8::try_from);
read_optional_scalar_checked!(read_optional_i16_checked, i16, SCRIPT_TYPE_INT16, |bits| {
    i16::try_from(bits as i64)
});
read_optional_scalar_checked!(read_optional_u16_checked, u16, SCRIPT_TYPE_UINT16, u16::try_from);
read_optional_scalar_checked!(read_optional_i32_checked, i32, SCRIPT_TYPE_INT32, |bits| {
    i32::try_from(bits as i64)
});
read_optional_scalar_checked!(read_optional_u32_checked, u32, SCRIPT_TYPE_UINT32, u32::try_from);
read_optional_scalar_checked!(
    read_optional_bool_checked,
    bool,
    SCRIPT_TYPE_BOOL,
    |bits| match bits {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(()),
    }
);
read_optional_scalar_checked!(read_optional_f32_checked, f32, SCRIPT_TYPE_FLOAT, |bits| {
    u32::try_from(bits).map(f32::from_bits)
});
read_optional_scalar_checked!(read_optional_f64_checked, f64, SCRIPT_TYPE_DOUBLE, |bits| Ok::<
    _,
    core::convert::Infallible,
>(
    f64::from_bits(bits)
));

/// Reads a top-level Optional object-family slot. `Some(0)` means the slot is
/// set but has no live target, including unresolved weak or lazy references.
/// A nonzero ID does not keep its object alive.
///
/// # Safety
/// The context must be null or point to a live host call frame. `kind` must
/// describe the declared object-family type of this parameter.
#[doc(hidden)]
pub unsafe fn read_optional_object_checked(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
) -> RurealResult<Option<u64>> {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return Err(RurealError::InvalidArgument);
    };

    #[cfg(test)]
    if let Some(override_binding) = tests::optional_object_override() {
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        // UE object IDs use positive i32 indices. This cannot be an ID or a null payload.
        let mut id = u64::MAX;
        // SAFETY: The frame is live and the host checks the slot type before reading it.
        let status = unsafe { read(params, function, index, kind, &mut id) };
        return match decode_optional_bits(status, id)? {
            Some(u64::MAX) => Err(RurealError::InvalidArgument),
            result => Ok(result),
        };
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::FRAME_MODE_OPTIONAL_OBJECT,
        ptr::null_mut(),
        0,
    );
    if !ok {
        return Err(RurealError::InvalidArgument);
    }
    if !payload.is_set {
        return Ok(None);
    }
    if payload.object_id == u64::MAX {
        return Err(RurealError::InvalidArgument);
    }
    Ok(Some(payload.object_id))
}

fn param_optional_text_checked(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
) -> RurealResult<Option<String>> {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return Err(RurealError::InvalidArgument);
    };

    #[cfg(test)]
    if let Some(override_binding) = tests::optional_text_override() {
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        let mut needed = -1i32;
        // SAFETY: The frame is live; a null buffer and zero capacity request a length probe.
        match unsafe { read(params, function, index, kind, ptr::null_mut(), 0, &mut needed) } {
            0 => return Ok(None),
            1 if needed >= 0 => {}
            _ => return Err(RurealError::InvalidArgument),
        }
        return copy_checked_text(needed, |out, capacity| {
            let mut written = -1;
            // SAFETY: The frame remains live and the buffer holds capacity writable bytes.
            match unsafe { read(params, function, index, kind, out, capacity, &mut written) } {
                1 => written,
                _ => -1,
            }
        })
        .map(Some);
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let read = |out: *mut c_char, capacity: i32| -> (i32, i32) {
        let (ok, payload) = cell::frame_read(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM,
            index,
            -1,
            cell::FRAME_ACCESS_TOP,
            kind,
            cell::FRAME_MODE_OPTIONAL_TEXT,
            out,
            capacity,
        );
        if !ok {
            (-1, -1)
        } else if payload.is_set {
            (1, payload.text_length)
        } else {
            (0, 0)
        }
    };
    let (status, needed) = read(ptr::null_mut(), 0);
    match status {
        0 => Ok(None),
        1 if needed >= 0 => copy_checked_text(needed, |out, capacity| {
            let (status, written) = read(out, capacity);
            if status == 1 {
                written
            } else {
                -1
            }
        })
        .map(Some),
        _ => Err(RurealError::InvalidArgument),
    }
}

/// Require a complete, terminated copy matching the probed byte length.
fn copy_checked_text(
    needed: i32,
    copy: impl FnOnce(*mut c_char, i32) -> i32,
) -> RurealResult<String> {
    let capacity = needed.checked_add(1).filter(|&n| n > 0).ok_or(RurealError::InvalidArgument)?;
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(capacity as usize).map_err(|_| RurealError::InvalidArgument)?;
    // Require the copy to write the terminator even when the payload is empty.
    buffer.resize(capacity as usize, 0xffu8);
    if copy(buffer.as_mut_ptr().cast(), capacity) != needed || buffer.pop() != Some(0) {
        return Err(RurealError::InvalidArgument);
    }
    String::from_utf8(buffer).map_err(|_| RurealError::InvalidArgument)
}

macro_rules! read_optional_text_checked {
    ($name:ident $(<$generic:ident>)?, $ty:ty, $kind:ident, $decode:expr) => {
        /// Reads a checked top-level Optional text slot for a generated trampoline.
        ///
        /// # Safety
        /// The context must be null or point to a live host call frame; see module documentation.
        #[doc(hidden)]
        pub unsafe fn $name $(<$generic: ?Sized>)?(
            context: *const sys::RsScriptCallContext,
            index: usize,
        ) -> RurealResult<Option<$ty>> {
            param_optional_text_checked(context, index, sys::$kind)?
                .map($decode)
                .transpose()
        }
    };
}

read_optional_text_checked!(read_optional_string_checked, String, SCRIPT_TYPE_STRING, Ok);
read_optional_text_checked!(read_optional_name_checked, FName, SCRIPT_TYPE_NAME, |value| Ok(
    FName::new(value)
));
read_optional_text_checked!(read_optional_text_checked, FText, SCRIPT_TYPE_TEXT, |wire: String| {
    FText::try_from_wire(&wire).ok_or(RurealError::InvalidArgument)
});
read_optional_text_checked!(
    read_optional_utf8_string_checked,
    super::utf8_string::FUtf8String,
    SCRIPT_TYPE_UTF8_STRING,
    |value| { Ok(super::utf8_string::FUtf8String::new(value)) }
);
read_optional_text_checked!(
    read_optional_soft_object_checked<T>,
    SoftObjectPtr<T>,
    SCRIPT_TYPE_SOFT_OBJECT,
    |path| Ok(SoftObjectPtr::new(path))
);
read_optional_text_checked!(
    read_optional_soft_class_checked<T>,
    SoftClassPtr<T>,
    SCRIPT_TYPE_SOFT_CLASS,
    |path| Ok(SoftClassPtr::new(path))
);

fn param_optional_number(context: *const sys::RsScriptCallContext, index: usize, kind: u32) -> f64 {
    let Some((reflection, params, function)) = param_call(context) else {
        return 0.0;
    };

    let (_, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::MODE_NUMBER,
        ptr::null_mut(),
        0,
    );
    payload.number
}

fn param_optional_string(context: *const sys::RsScriptCallContext, index: usize) -> String {
    let Some((reflection, params, function)) = param_call(context) else {
        return String::new();
    };

    let (_, probe) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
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
    let (_, written) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_TEXT,
        buffer.as_mut_ptr() as *mut c_char,
        capacity,
    );
    if written.text_length < 0 || written.text_length > needed {
        return String::new();
    }

    buffer.truncate(written.text_length as usize);
    String::from_utf8(buffer).unwrap_or_default()
}

fn param_optional_object(context: *const sys::RsScriptCallContext, index: usize) -> u64 {
    let Some((reflection, params, function)) = param_call(context) else {
        return 0;
    };

    let (_, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_OBJECT,
        ptr::null_mut(),
        0,
    );
    payload.object_id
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

    let payload = sys::RsValuePayload {
        number: value,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::MODE_NUMBER,
        &payload,
    )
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

    let payload = sys::RsValuePayload {
        text: value.as_ptr(),
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_TEXT,
        &payload,
    )
}

fn set_param_optional_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: u64,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    let payload = sys::RsValuePayload {
        object_id: value,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_OBJECT,
        &payload,
    )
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

    let payload = sys::RsValuePayload::default();
    cell::frame_write(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_PRESENCE,
        &payload,
    )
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

    let payload = sys::RsValuePayload {
        number: value,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::MODE_NUMBER,
        &payload,
    )
}

/// Writes an exact `i64` or `u64` Optional return value.
///
/// # Safety
/// The return slot must belong to the current call and match `kind`.
#[doc(hidden)]
pub unsafe fn write_return_optional_bits(
    context: *const sys::RsScriptCallContext,
    kind: u32,
    bits: u64,
) -> bool {
    let (Some(reflection), Some((address, function))) =
        (binds::reflection(), return_optional_value_address(context))
    else {
        return false;
    };
    let payload = sys::RsValuePayload {
        bits,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::FRAME_MODE_OPTIONAL_BITS,
        &payload,
    )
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

    let payload = sys::RsValuePayload {
        text: value.as_ptr(),
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_TEXT,
        &payload,
    )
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

    let payload = sys::RsValuePayload {
        object_id: value,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::MODE_OBJECT,
        &payload,
    )
}

/// 读取可选 `i32` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_i32(context: *const sys::RsScriptCallContext, index: usize) -> i32 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_INT32) as i32
}

/// Reads a top-level Optional script enum using the host's checked signed payload.
/// A missing binding, invalid slot, or unknown discriminant is an error.
///
/// # Safety
/// The context must be null or point to a live host call frame. The declared enum
/// type must match `T`; see the module documentation.
#[doc(hidden)]
pub unsafe fn read_optional_enum<T: ScriptEnum>(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> RurealResult<Option<T>> {
    let (Some(params), Some(function), Ok(index)) =
        (params(context), function(context), i32::try_from(index))
    else {
        return Err(RurealError::InvalidArgument);
    };

    #[cfg(test)]
    if let Some(override_binding) = tests::optional_enum_override() {
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        // Sign-extended i32 payloads cannot equal this sentinel. Reject a success with no write.
        let mut bits = 1u64 << 32;
        // SAFETY: The frame is live, and the host validates the Optional enum slot before reading.
        return match unsafe { read(params, function, index, &mut bits) } {
            0 => Ok(None),
            1 => {
                let raw = bits as i64;
                i32::try_from(raw).map_err(|_| RurealError::InvalidArgument)?;
                decode_enum(raw).map(Some)
            }
            _ => Err(RurealError::InvalidArgument),
        };
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        -1,
        cell::FRAME_ACCESS_TOP,
        0,
        cell::FRAME_MODE_OPTIONAL_ENUM,
        ptr::null_mut(),
        0,
    );
    if !ok {
        return Err(RurealError::InvalidArgument);
    }
    if !payload.is_set {
        return Ok(None);
    }
    let raw = payload.bits as i64;
    i32::try_from(raw).map_err(|_| RurealError::InvalidArgument)?;
    decode_enum(raw).map(Some)
}

fn decode_enum<T: ScriptEnum>(raw: i64) -> RurealResult<T> {
    T::from_i64(raw).ok_or(RurealError::InvalidArgument)
}

/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_u32(context: *const sys::RsScriptCallContext, index: usize) -> u32 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_UINT32) as u32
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
pub unsafe fn read_optional_i64(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> RurealResult<Option<i64>> {
    param_optional_bits(context, index, sys::SCRIPT_TYPE_INT64)
        .map(|value| value.map(|bits| bits as i64))
}

/// 读取可选 `u64` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_u64(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> RurealResult<Option<u64>> {
    param_optional_bits(context, index, sys::SCRIPT_TYPE_UINT64)
}

/// 读取可选 `i8` 参数。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_i8(context: *const sys::RsScriptCallContext, index: usize) -> i8 {
    param_optional_number(context, index, sys::SCRIPT_TYPE_INT8) as i8
}

/// 读取可选 `FText` 参数，并恢复其命名空间、键与源字符串。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn read_optional_text(
    context: *const sys::RsScriptCallContext,
    index: usize,
) -> crate::FText {
    crate::FText::from_wire(&param_optional_string(context, index))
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

/// Writes an exact `i64` or `u64` Optional parameter.
///
/// # Safety
/// The parameter slot must belong to the current call and match `kind`.
#[doc(hidden)]
pub unsafe fn write_param_optional_bits(
    context: *const sys::RsScriptCallContext,
    index: usize,
    kind: u32,
    bits: u64,
) -> bool {
    let (Some(reflection), Some(params), Some(function), Ok(index)) =
        (binds::reflection(), params(context), function(context), i32::try_from(index))
    else {
        return false;
    };
    let payload = sys::RsValuePayload {
        bits,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        -1,
        cell::FRAME_ACCESS_TOP,
        kind,
        cell::FRAME_MODE_OPTIONAL_BITS,
        &payload,
    )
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

/// 写入可选 `FText` 参数，保留命名空间、键与源字符串。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_param_optional_text(
    context: *const sys::RsScriptCallContext,
    index: usize,
    value: &crate::FText,
) -> bool {
    let Some(wire) = value.try_to_wire() else {
        return false;
    };
    unsafe { write_param_optional_string(context, index, &wire) }
}

/// 写入可选 `FText` 返回值。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_optional_text(
    context: *const sys::RsScriptCallContext,
    value: &crate::FText,
) -> bool {
    let Some(wire) = value.try_to_wire() else {
        return false;
    };
    unsafe { write_return_optional_string(context, &wire) }
}

fn set_param_array_number(
    context: *const sys::RsScriptCallContext,
    index: usize,
    element: i32,
    kind: u32,
    value: f64,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    let payload = sys::RsValuePayload {
        number: value,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        element,
        cell::FRAME_ACCESS_ARRAY,
        kind,
        cell::MODE_NUMBER,
        &payload,
    )
}

fn set_param_array_bits(
    context: *const sys::RsScriptCallContext,
    index: usize,
    element: i32,
    kind: u32,
    value: u64,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    let payload = sys::RsValuePayload {
        bits: value,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        element,
        cell::FRAME_ACCESS_ARRAY,
        kind,
        cell::MODE_BITS,
        &payload,
    )
}

fn set_param_array_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    element: i32,
    value: &str,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };
    let Ok(value) = CString::new(value) else {
        return false;
    };

    let payload = sys::RsValuePayload {
        text: value.as_ptr(),
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        element,
        cell::FRAME_ACCESS_ARRAY,
        0,
        cell::MODE_TEXT,
        &payload,
    )
}

fn set_param_array_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    element: i32,
    value: u64,
) -> bool {
    let Some((reflection, params, function)) = param_call(context) else {
        return false;
    };

    let payload = sys::RsValuePayload {
        object_id: value,
        ..sys::RsValuePayload::default()
    };
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        element,
        cell::FRAME_ACCESS_ARRAY,
        0,
        cell::MODE_OBJECT,
        &payload,
    )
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
) -> RurealResult<i32> {
    let index = i32::try_from(index).map_err(|_| RurealError::InvalidArgument)?;
    let (reflection, params, function) = param_call(context).ok_or(RurealError::InvalidArgument)?;

    let mut count = 0;
    let ok = cell::frame_container_op(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        cell::FRAME_CONTAINER_OP_LENGTH,
        param_element_access(access),
        0,
        ptr::null(),
        ptr::null(),
        &mut count,
    );
    if !ok {
        return Err(RurealError::Rejected);
    }
    Ok(count)
}

fn param_scalar_element_bits(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    kind: u32,
    access: ParamAccess,
) -> RurealResult<u64> {
    let index = checked_param_element_index(index, entry)?;
    let params = params(context).ok_or(RurealError::InvalidArgument)?;
    let function = function(context).ok_or(RurealError::InvalidArgument)?;
    #[cfg(test)]
    if let Some(override_binding) = tests::element_bits_override() {
        // The v1 binding does not guarantee exact scalar types. Never fall back to it.
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        let mut bits = 0;
        // SAFETY: The caller guarantees a live frame; the host validates the slot and type.
        return if unsafe {
            read(params, function, index, entry, kind, param_element_access(access), &mut bits)
        } {
            Ok(bits)
        } else {
            Err(RurealError::InvalidArgument)
        };
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        entry,
        param_element_access(access),
        kind,
        cell::FRAME_MODE_EXACT_BITS,
        ptr::null_mut(),
        0,
    );
    if ok {
        Ok(payload.bits)
    } else {
        Err(RurealError::InvalidArgument)
    }
}

fn param_container_string(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: ParamAccess,
    kind: u32,
) -> RurealResult<String> {
    let index = checked_param_element_index(index, entry)?;
    let params = params(context).ok_or(RurealError::InvalidArgument)?;
    let function = function(context).ok_or(RurealError::InvalidArgument)?;
    let access = param_element_access(access);
    #[cfg(test)]
    if let Some(override_binding) = tests::ELEMENT_TEXT_OVERRIDE.get() {
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        // SAFETY: The frame is live; null with zero capacity probes the exact length.
        let needed =
            unsafe { read(params, function, index, entry, kind, access, ptr::null_mut(), 0) };
        return copy_checked_text(needed, |out, capacity| {
            // SAFETY: The frame remains live and the buffer holds capacity writable bytes.
            unsafe { read(params, function, index, entry, kind, access, out, capacity) }
        });
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let read = |out: *mut c_char, capacity: i32| -> i32 {
        let (ok, payload) = cell::frame_read(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM,
            index,
            entry,
            access,
            kind,
            cell::FRAME_MODE_ELEMENT_TEXT,
            out,
            capacity,
        );
        if ok {
            payload.text_length
        } else {
            -1
        }
    };
    let needed = read(ptr::null_mut(), 0);
    copy_checked_text(needed, read)
}

// INDEX_NONE is an explicit schema probe, used only when there are no entries to read.
const PARAM_ELEMENT_SCHEMA_PROBE: i32 = -1;

fn param_container_object(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: ParamAccess,
    kind: u32,
    optional: bool,
) -> RurealResult<Option<u64>> {
    let index = i32::try_from(index).map_err(|_| RurealError::InvalidArgument)?;
    let params = params(context).ok_or(RurealError::InvalidArgument)?;
    let function = function(context).ok_or(RurealError::InvalidArgument)?;
    #[cfg(test)]
    if let Some(override_binding) = tests::ELEMENT_OBJECT_OVERRIDE.get() {
        let read = override_binding.ok_or(RurealError::InvalidArgument)?;
        let mut id = u64::MAX;
        // SAFETY: The caller guarantees a live frame; the host validates the slot and kind.
        let status = unsafe {
            read(
                params,
                function,
                index,
                entry,
                kind,
                param_element_access(access),
                optional,
                &mut id,
            )
        };
        return match status {
            0 if (optional || entry == PARAM_ELEMENT_SCHEMA_PROBE) && id == u64::MAX => Ok(None),
            1 if entry >= 0 && id != u64::MAX => Ok(Some(id)),
            _ => Err(RurealError::InvalidArgument),
        };
    }

    let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
    let mode = if optional {
        cell::FRAME_MODE_ELEMENT_OBJECT_OPTIONAL
    } else {
        cell::FRAME_MODE_ELEMENT_OBJECT_PLAIN
    };
    let (ok, payload) = cell::frame_read(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index,
        entry,
        param_element_access(access),
        kind,
        mode,
        ptr::null_mut(),
        0,
    );
    if !ok {
        return Err(RurealError::InvalidArgument);
    }
    if payload.is_set {
        if entry >= 0 && payload.object_id != u64::MAX {
            Ok(Some(payload.object_id))
        } else {
            Err(RurealError::InvalidArgument)
        }
    } else if optional || entry == PARAM_ELEMENT_SCHEMA_PROBE {
        Ok(None)
    } else {
        Err(RurealError::InvalidArgument)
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

    if matches!(access, ParamAccess::Array) {
        return false;
    }
    let mut count = 0;
    cell::frame_container_op(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        cell::FRAME_CONTAINER_OP_CLEAR,
        param_element_access(access),
        0,
        ptr::null(),
        ptr::null(),
        &mut count,
    )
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

    let mut count = 0;
    cell::frame_container_op(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        cell::FRAME_CONTAINER_OP_ADD_MAP,
        cell::FRAME_ACCESS_MAP_KEY,
        0,
        &key,
        &value,
        &mut count,
    )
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

    let mut count = 0;
    cell::frame_container_op(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        cell::FRAME_CONTAINER_OP_ADD_SET,
        cell::FRAME_ACCESS_SET,
        0,
        ptr::null(),
        &value,
        &mut count,
    )
}

/// 可以跨函数参数边界传递的单个容器元素类型。
pub trait ParamElement: Sized {
    /// 元素的反射种类。
    const KIND: u32;

    /// 从宿主参数缓冲区读取一个元素。
    /// An unknown enum discriminant is an error, including inside a set optional element.
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self>;

    /// Reads an Optional of this element type. Reference codecs override this to read state and
    /// payload through one binding.
    ///
    /// # Safety
    /// Same as `read_param_element`.
    #[doc(hidden)]
    unsafe fn read_optional_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Option<Self>> {
        if param_element_optional_set_checked(context, index, entry, access)? {
            // SAFETY: The caller guarantees a live context and valid entry.
            unsafe { Self::read_param_element(context, index, entry, access) }.map(Some)
        } else {
            // An unset wrapper is not evidence that its reflected leaf matches Self.
            // SAFETY: The caller guarantees a live context.
            unsafe { Self::validate_empty_param_container(context, index, access, true) }?;
            Ok(None)
        }
    }

    /// Validates codecs that require a binding or a kind check even without a payload.
    ///
    /// # Safety
    /// The context must point to a live host call frame.
    #[doc(hidden)]
    unsafe fn validate_empty_param_container(
        _context: *const sys::RsScriptCallContext,
        _index: usize,
        _access: ParamAccess,
        _optional: bool,
    ) -> RurealResult<()> {
        Ok(())
    }

    /// 将一个数组元素回写到宿主参数缓冲区；无法写入或宿主拒绝时返回 `false`。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool;
}

fn param_element_optional_set_checked(
    context: *const sys::RsScriptCallContext,
    index: usize,
    entry: i32,
    access: ParamAccess,
) -> RurealResult<bool> {
    if entry < 0 {
        return Err(RurealError::InvalidArgument);
    }
    let access = match access {
        ParamAccess::Array => 0,
        ParamAccess::MapKey => return Err(RurealError::InvalidArgument),
        ParamAccess::MapValue => 2,
        ParamAccess::Set => 3,
    };
    param_optional_state_checked(context, index, entry, access)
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

    let access = match access {
        ParamAccess::Array => cell::FRAME_ACCESS_ARRAY,
        ParamAccess::MapValue => cell::FRAME_ACCESS_MAP_VALUE,
        ParamAccess::Set => cell::FRAME_ACCESS_SET,
        ParamAccess::MapKey => return false,
    };
    let payload = sys::RsValuePayload::default();
    cell::frame_write(
        reflection,
        params,
        function,
        ptr::null_mut(),
        cell::FRAME_TARGET_PARAM,
        index as i32,
        entry,
        access,
        0,
        cell::MODE_PRESENCE,
        &payload,
    )
}

impl<T: ParamElement> ParamElement for Option<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_OPTIONAL;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        // SAFETY: The caller guarantees a live context and valid entry.
        unsafe { T::read_optional_param_element(context, index, entry, access) }
    }

    unsafe fn validate_empty_param_container(
        context: *const sys::RsScriptCallContext,
        index: usize,
        access: ParamAccess,
        optional: bool,
    ) -> RurealResult<()> {
        if optional {
            return Err(RurealError::InvalidArgument);
        }
        // SAFETY: The caller guarantees a live context.
        unsafe { T::validate_empty_param_container(context, index, access, true) }
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
        value: &Self,
    ) -> bool {
        match value {
            // SAFETY: 由调用方保证上下文与元素索引有效。
            Some(value) => unsafe { T::write_param_element(context, index, entry, access, value) },
            None => clear_param_element_optional(context, index, entry, access),
        }
    }
}

macro_rules! validate_param_element_schema {
    ($mode:expr, $override:ident) => {
        unsafe fn validate_empty_param_container(
            context: *const sys::RsScriptCallContext,
            index: usize,
            access: ParamAccess,
            optional: bool,
        ) -> RurealResult<()> {
            let index = i32::try_from(index).map_err(|_| RurealError::InvalidArgument)?;
            let function = function(context).ok_or(RurealError::InvalidArgument)?;
            #[cfg(test)]
            if let Some(override_binding) = tests::$override.get() {
                let check = override_binding.ok_or(RurealError::InvalidArgument)?;
                // SAFETY: The caller guarantees a live frame; the host only inspects function metadata.
                return if unsafe {
                    check(
                        function,
                        index,
                        <Self as ParamElement>::KIND,
                        param_element_access(access),
                        optional,
                    )
                } {
                    Ok(())
                } else {
                    Err(RurealError::InvalidArgument)
                };
            }
            let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
            let ok = cell::frame_element_schema(
                reflection,
                function,
                index,
                <Self as ParamElement>::KIND,
                param_element_access(access),
                optional,
                $mode,
            );
            if ok {
                Ok(())
            } else {
                Err(RurealError::InvalidArgument)
            }
        }
    };
}

macro_rules! validate_scalar_param_element_schema {
    () => {
        validate_param_element_schema!(cell::FRAME_SCHEMA_SCALAR, ELEMENT_SCALAR_SCHEMA_OVERRIDE);
    };
}

macro_rules! param_element_number {
    ($type:ty, $kind:expr, $from:expr) => {
        impl ParamElement for $type {
            const KIND: u32 = $kind;

            validate_scalar_param_element_schema!();

            unsafe fn read_param_element(
                context: *const sys::RsScriptCallContext,
                index: usize,
                entry: i32,
                access: ParamAccess,
            ) -> RurealResult<Self> {
                param_scalar_element_bits(
                    context,
                    index,
                    entry,
                    <Self as ParamElement>::KIND,
                    access,
                )
                .and_then($from)
            }

            unsafe fn write_param_element(
                context: *const sys::RsScriptCallContext,
                index: usize,
                entry: i32,
                _access: ParamAccess,
                value: &Self,
            ) -> bool {
                set_param_array_number(
                    context,
                    index,
                    entry,
                    <Self as ParamElement>::KIND,
                    *value as f64,
                )
            }
        }
    };
}

macro_rules! param_element_bits {
    ($type:ty, $kind:expr, $from:expr, $to:expr) => {
        impl ParamElement for $type {
            const KIND: u32 = $kind;

            validate_scalar_param_element_schema!();

            unsafe fn read_param_element(
                context: *const sys::RsScriptCallContext,
                index: usize,
                entry: i32,
                access: ParamAccess,
            ) -> RurealResult<Self> {
                param_scalar_element_bits(
                    context,
                    index,
                    entry,
                    <Self as ParamElement>::KIND,
                    access,
                )
                .map($from)
            }

            unsafe fn write_param_element(
                context: *const sys::RsScriptCallContext,
                index: usize,
                entry: i32,
                _access: ParamAccess,
                value: &Self,
            ) -> bool {
                set_param_array_bits(
                    context,
                    index,
                    entry,
                    <Self as ParamElement>::KIND,
                    $to(*value),
                )
            }
        }
    };
}

param_element_number!(f32, sys::SCRIPT_TYPE_FLOAT, |bits| {
    u32::try_from(bits).map(f32::from_bits).map_err(|_| RurealError::InvalidArgument)
});
param_element_number!(f64, sys::SCRIPT_TYPE_DOUBLE, |bits| Ok(f64::from_bits(bits)));

param_element_bits!(i32, sys::SCRIPT_TYPE_INT32, |value| value as i32, |value| value as i64 as u64);
param_element_bits!(u32, sys::SCRIPT_TYPE_UINT32, |value| value as u32, u64::from);
param_element_bits!(u8, sys::SCRIPT_TYPE_UINT8, |value| value as u8, u64::from);
param_element_bits!(i16, sys::SCRIPT_TYPE_INT16, |value| value as i16, |value| value as i64 as u64);
param_element_bits!(u16, sys::SCRIPT_TYPE_UINT16, |value| value as u16, u64::from);
param_element_bits!(i64, sys::SCRIPT_TYPE_INT64, |value| value as i64, |value| value as u64);
param_element_bits!(u64, sys::SCRIPT_TYPE_UINT64, |value| value, |value| value);
param_element_bits!(i8, sys::SCRIPT_TYPE_INT8, |value| value as i8, |value| value as i64 as u64);

impl ParamElement for bool {
    const KIND: u32 = sys::SCRIPT_TYPE_BOOL;

    validate_scalar_param_element_schema!();

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        match param_scalar_element_bits(
            context,
            index,
            entry,
            <Self as ParamElement>::KIND,
            access,
        )? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(RurealError::InvalidArgument),
        }
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_bits(context, index, entry, <Self as ParamElement>::KIND, u64::from(*value))
    }
}

fn checked_param_element_index(index: usize, entry: i32) -> RurealResult<i32> {
    if entry < 0 {
        return Err(RurealError::InvalidArgument);
    }
    i32::try_from(index).map_err(|_| RurealError::InvalidArgument)
}

fn param_element_access(access: ParamAccess) -> u32 {
    match access {
        ParamAccess::Array => 0,
        ParamAccess::MapKey => 1,
        ParamAccess::MapValue => 2,
        ParamAccess::Set => 3,
    }
}

fn read_param_enum_with<T: ScriptEnum>(
    index: usize,
    entry: i32,
    access: ParamAccess,
    read_bits: impl FnOnce(i32, i32, u32, u32, &mut u64) -> bool,
) -> RurealResult<T> {
    let index = checked_param_element_index(index, entry)?;
    let access = param_element_access(access);
    let mut bits = 0;
    if !read_bits(index, entry, sys::SCRIPT_TYPE_ENUM, access, &mut bits) {
        return Err(RurealError::InvalidArgument);
    }
    decode_enum(bits as i64)
}

impl<T: ScriptEnum> ParamElement for T {
    const KIND: u32 = sys::SCRIPT_TYPE_ENUM;

    validate_scalar_param_element_schema!();

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        let params = params(context).ok_or(RurealError::InvalidArgument)?;
        let function = function(context).ok_or(RurealError::InvalidArgument)?;
        let reflection = binds::reflection().ok_or(RurealError::InvalidArgument)?;
        read_param_enum_with(index, entry, access, |index, entry, kind, access, bits| {
            let (ok, payload) = cell::frame_read(
                reflection,
                params,
                function,
                ptr::null_mut(),
                cell::FRAME_TARGET_PARAM,
                index,
                entry,
                access,
                kind,
                cell::FRAME_MODE_ELEMENT_BITS_V1,
                ptr::null_mut(),
                0,
            );
            if ok {
                *bits = payload.bits;
            }
            ok
        })
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_bits(
            context,
            index,
            entry,
            <Self as ParamElement>::KIND,
            <Self as ScriptEnum>::as_i64(value) as u64,
        )
    }
}

macro_rules! validate_empty_text_param_container {
    () => {
        validate_param_element_schema!(cell::FRAME_SCHEMA_TEXT, ELEMENT_TEXT_SCHEMA_OVERRIDE);
    };
}

impl ParamElement for String {
    const KIND: u32 = sys::SCRIPT_TYPE_STRING;

    validate_empty_text_param_container!();

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        param_container_string(context, index, entry, access, sys::SCRIPT_TYPE_STRING)
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_string(context, index, entry, value)
    }
}

impl ParamElement for FName {
    const KIND: u32 = sys::SCRIPT_TYPE_NAME;

    validate_empty_text_param_container!();

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        param_container_string(context, index, entry, access, sys::SCRIPT_TYPE_NAME).map(Self::new)
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_string(context, index, entry, value.as_str())
    }
}

impl ParamElement for FText {
    const KIND: u32 = sys::SCRIPT_TYPE_TEXT;

    validate_empty_text_param_container!();

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        let wire = param_container_string(context, index, entry, access, sys::SCRIPT_TYPE_TEXT)?;
        Self::try_from_wire(&wire).ok_or(RurealError::InvalidArgument)
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        value.try_to_wire().is_some_and(|wire| set_param_array_string(context, index, entry, &wire))
    }
}

macro_rules! read_param_reference_element {
    () => {
        unsafe fn read_param_element(
            context: *const sys::RsScriptCallContext,
            index: usize,
            entry: i32,
            access: ParamAccess,
        ) -> RurealResult<Self> {
            checked_param_element_index(index, entry)?;
            param_container_object(
                context,
                index,
                entry,
                access,
                <Self as ParamElement>::KIND,
                false,
            )?
            .map(Self::from_id)
            .ok_or(RurealError::InvalidArgument)
        }

        unsafe fn read_optional_param_element(
            context: *const sys::RsScriptCallContext,
            index: usize,
            entry: i32,
            access: ParamAccess,
        ) -> RurealResult<Option<Self>> {
            checked_param_element_index(index, entry)?;
            param_container_object(
                context,
                index,
                entry,
                access,
                <Self as ParamElement>::KIND,
                true,
            )
            .map(|id| id.map(Self::from_id))
        }

        unsafe fn validate_empty_param_container(
            context: *const sys::RsScriptCallContext,
            index: usize,
            access: ParamAccess,
            optional: bool,
        ) -> RurealResult<()> {
            param_container_object(
                context,
                index,
                PARAM_ELEMENT_SCHEMA_PROBE,
                access,
                <Self as ParamElement>::KIND,
                optional,
            )
            .map(|_| ())
        }
    };
}

impl<T: ?Sized> ParamElement for UObj<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_OBJECT;

    read_param_reference_element!();

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_object(context, index, entry, value.id())
    }
}

impl<T: ?Sized> ParamElement for crate::script::weak_ptr::WeakObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_WEAK_OBJECT;

    read_param_reference_element!();

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_object(context, index, entry, value.id())
    }
}

impl<T: ?Sized> ParamElement for crate::script::lazy_ptr::LazyObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_LAZY_OBJECT;

    read_param_reference_element!();

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_object(context, index, entry, value.id())
    }
}

impl<T: ?Sized> ParamElement for SubclassOf<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_CLASS;

    read_param_reference_element!();

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_object(context, index, entry, value.id())
    }
}

impl<T: ?Sized> ParamElement for SoftObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_SOFT_OBJECT;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        param_container_string(context, index, entry, access, sys::SCRIPT_TYPE_SOFT_OBJECT)
            .map(Self::new)
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_string(context, index, entry, value.as_str())
    }
}

impl<T: ?Sized> ParamElement for SoftClassPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_SOFT_CLASS;

    unsafe fn read_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        access: ParamAccess,
    ) -> RurealResult<Self> {
        param_container_string(context, index, entry, access, sys::SCRIPT_TYPE_SOFT_CLASS)
            .map(Self::new)
    }

    unsafe fn write_param_element(
        context: *const sys::RsScriptCallContext,
        index: usize,
        entry: i32,
        _access: ParamAccess,
        value: &Self,
    ) -> bool {
        set_param_array_string(context, index, entry, value.as_str())
    }
}

/// 可以跨函数参数边界传递的数组类型。
pub trait ParamArray: Sized {
    /// 从宿主参数缓冲区读取整个数组。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_array(
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Self>;

    /// 将整个数组回写到宿主参数缓冲区；长度或参数索引超出 `i32` 范围、调整大小或写入元素失败时返回 `false`。
    /// 已完成的修改不会回滚；需要原子发布输出时，由调用方暂存，并仅在调用成功后提交。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_array(
        &self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> bool;
}

impl<T: ParamElement> ParamArray for RsArray<T> {
    unsafe fn read_param_array(
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Self> {
        // SAFETY: 由调用方保证该上下文在该数组参数期间有效。
        let length = param_container_length(context, index, ParamAccess::Array)?;
        if length == 0 {
            // SAFETY: The caller guarantees a live context.
            unsafe {
                T::validate_empty_param_container(context, index, ParamAccess::Array, false)
            }?;
        }
        let mut array = RsArray::new();
        for entry in 0..length {
            // SAFETY: 元素索引落在宿主报告的数组长度内。
            array
                .push(unsafe { T::read_param_element(context, index, entry, ParamAccess::Array) }?);
        }
        Ok(array)
    }

    unsafe fn write_param_array(
        &self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> bool {
        let Ok(length) = i32::try_from(self.len()) else {
            return false;
        };
        if i32::try_from(index).is_err() {
            return false;
        }

        // SAFETY: 由调用方保证该上下文在该数组参数期间有效。
        if !unsafe { resize_param_array(context, index, length) } {
            return false;
        }

        for (entry, value) in (0..length).zip(self.iter()) {
            // SAFETY: 调整大小后，元素索引与宿主存储保持同步。
            if !unsafe { T::write_param_element(context, index, entry, ParamAccess::Array, value) }
            {
                return false;
            }
        }
        true
    }
}

/// 可写入数组返回值的元素类型。
pub trait ReturnArrayElement {
    /// 元素在返回值数组中的反射种类。
    const KIND: u32;

    /// 将一个元素写入返回数组。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_return_element(
        address: *mut u8,
        function: *mut c_void,
        entry: i32,
        value: &Self,
    ) -> bool;
}

/// 将整个数组写入返回值槽。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_array<T: ReturnArrayElement>(
    context: *const sys::RsScriptCallContext,
    values: &RsArray<T>,
) -> bool {
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(function) = function(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    let Ok(length) = i32::try_from(values.len()) else {
        return false;
    };
    let mut count = 0;
    if !cell::frame_container_op(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        cell::FRAME_CONTAINER_OP_RESIZE,
        cell::FRAME_ACCESS_ARRAY,
        length,
        ptr::null(),
        ptr::null(),
        &mut count,
    ) {
        return false;
    }
    for (index, value) in values.iter().enumerate() {
        let Ok(index) = i32::try_from(index) else {
            return false;
        };
        if !unsafe { T::write_return_element(address, function, index, value) } {
            return false;
        }
    }
    true
}

/// 将整个映射写入返回值槽。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_map<K, V>(
    context: *const sys::RsScriptCallContext,
    values: &RsMap<K, V>,
) -> bool
where
    K: ToOwnedScriptValue + RurealKey,
    V: ToOwnedScriptValue,
{
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(function) = function(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    let mut count = 0;
    if !cell::frame_container_op(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        cell::FRAME_CONTAINER_OP_CLEAR,
        cell::FRAME_ACCESS_MAP_VALUE,
        0,
        ptr::null(),
        ptr::null(),
        &mut count,
    ) {
        return false;
    }
    for (key, value) in values.iter() {
        let owned_key = key.to_owned_script_value();
        let owned_value = value.to_owned_script_value();
        let key_value = owned_key.as_value();
        let value_value = owned_value.as_value();
        if !cell::frame_container_op(
            reflection,
            ptr::null_mut(),
            function,
            address,
            cell::FRAME_TARGET_RETURN,
            0,
            cell::FRAME_CONTAINER_OP_ADD_MAP,
            cell::FRAME_ACCESS_MAP_VALUE,
            0,
            &key_value,
            &value_value,
            &mut count,
        ) {
            return false;
        }
    }
    true
}

/// 将整个集合写入返回值槽。
///
/// # Safety
/// 参见模块文档。
pub unsafe fn write_return_set<T>(
    context: *const sys::RsScriptCallContext,
    values: &RsSet<T>,
) -> bool
where
    T: ToOwnedScriptValue + RurealKey,
{
    let Some(address) = return_address(context) else {
        return false;
    };
    let Some(function) = function(context) else {
        return false;
    };
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    let mut count = 0;
    if !cell::frame_container_op(
        reflection,
        ptr::null_mut(),
        function,
        address,
        cell::FRAME_TARGET_RETURN,
        0,
        cell::FRAME_CONTAINER_OP_CLEAR,
        cell::FRAME_ACCESS_SET,
        0,
        ptr::null(),
        ptr::null(),
        &mut count,
    ) {
        return false;
    }
    for value in values.iter() {
        let owned = value.to_owned_script_value();
        let element = owned.as_value();
        if !cell::frame_container_op(
            reflection,
            ptr::null_mut(),
            function,
            address,
            cell::FRAME_TARGET_RETURN,
            0,
            cell::FRAME_CONTAINER_OP_ADD_SET,
            cell::FRAME_ACCESS_SET,
            0,
            ptr::null(),
            &element,
            &mut count,
        ) {
            return false;
        }
    }
    true
}

macro_rules! return_element_number {
    ($type:ty, $kind:expr, $to:expr) => {
        impl ReturnArrayElement for $type {
            const KIND: u32 = $kind;

            unsafe fn write_return_element(
                address: *mut u8,
                function: *mut c_void,
                entry: i32,
                value: &Self,
            ) -> bool {
                let Some(reflection) = binds::reflection() else {
                    return false;
                };
                let payload = sys::RsValuePayload {
                    number: $to(*value),
                    ..sys::RsValuePayload::default()
                };
                cell::frame_write(
                    reflection,
                    ptr::null_mut(),
                    function,
                    address,
                    cell::FRAME_TARGET_RETURN,
                    0,
                    entry,
                    cell::FRAME_ACCESS_ARRAY,
                    <Self as ReturnArrayElement>::KIND,
                    cell::MODE_NUMBER,
                    &payload,
                )
            }
        }
    };
}

macro_rules! return_element_bits {
    ($type:ty, $kind:expr, $to:expr) => {
        impl ReturnArrayElement for $type {
            const KIND: u32 = $kind;

            unsafe fn write_return_element(
                address: *mut u8,
                function: *mut c_void,
                entry: i32,
                value: &Self,
            ) -> bool {
                let Some(reflection) = binds::reflection() else {
                    return false;
                };
                let payload = sys::RsValuePayload {
                    bits: $to(*value),
                    ..sys::RsValuePayload::default()
                };
                cell::frame_write(
                    reflection,
                    ptr::null_mut(),
                    function,
                    address,
                    cell::FRAME_TARGET_RETURN,
                    0,
                    entry,
                    cell::FRAME_ACCESS_ARRAY,
                    <Self as ReturnArrayElement>::KIND,
                    cell::MODE_BITS,
                    &payload,
                )
            }
        }
    };
}

return_element_number!(f32, sys::SCRIPT_TYPE_FLOAT, |value| value as f64);
return_element_number!(f64, sys::SCRIPT_TYPE_DOUBLE, |value| value);
return_element_number!(i32, sys::SCRIPT_TYPE_INT32, |value| value as f64);
return_element_number!(u32, sys::SCRIPT_TYPE_UINT32, |value| value as f64);
return_element_number!(u8, sys::SCRIPT_TYPE_UINT8, |value| value as f64);
return_element_number!(i16, sys::SCRIPT_TYPE_INT16, |value| value as f64);
return_element_number!(u16, sys::SCRIPT_TYPE_UINT16, |value| value as f64);
return_element_number!(i8, sys::SCRIPT_TYPE_INT8, |value| value as f64);
return_element_bits!(i64, sys::SCRIPT_TYPE_INT64, |value| value as u64);
return_element_bits!(u64, sys::SCRIPT_TYPE_UINT64, |value| value);
return_element_bits!(bool, sys::SCRIPT_TYPE_BOOL, u64::from);

impl<T: ScriptEnum> ReturnArrayElement for T {
    const KIND: u32 = sys::SCRIPT_TYPE_ENUM;

    unsafe fn write_return_element(
        address: *mut u8,
        function: *mut c_void,
        entry: i32,
        value: &Self,
    ) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        let payload = sys::RsValuePayload {
            bits: ScriptEnum::as_i64(value) as u64,
            ..sys::RsValuePayload::default()
        };
        cell::frame_write(
            reflection,
            ptr::null_mut(),
            function,
            address,
            cell::FRAME_TARGET_RETURN,
            0,
            entry,
            cell::FRAME_ACCESS_ARRAY,
            <Self as ReturnArrayElement>::KIND,
            cell::MODE_BITS,
            &payload,
        )
    }
}

macro_rules! return_element_string {
    ($type:ty, $kind:expr) => {
        impl ReturnArrayElement for $type {
            const KIND: u32 = $kind;

            unsafe fn write_return_element(
                address: *mut u8,
                function: *mut c_void,
                entry: i32,
                value: &Self,
            ) -> bool {
                let Some(reflection) = binds::reflection() else {
                    return false;
                };
                let Ok(text) = CString::new(value.as_str()) else {
                    return false;
                };
                let payload = sys::RsValuePayload {
                    text: text.as_ptr(),
                    ..sys::RsValuePayload::default()
                };
                cell::frame_write(
                    reflection,
                    ptr::null_mut(),
                    function,
                    address,
                    cell::FRAME_TARGET_RETURN,
                    0,
                    entry,
                    cell::FRAME_ACCESS_ARRAY,
                    0,
                    cell::MODE_TEXT,
                    &payload,
                )
            }
        }
    };
}

return_element_string!(String, sys::SCRIPT_TYPE_STRING);
return_element_string!(FName, sys::SCRIPT_TYPE_NAME);
return_element_string!(crate::FUtf8String, sys::SCRIPT_TYPE_UTF8_STRING);

impl ReturnArrayElement for FText {
    const KIND: u32 = sys::SCRIPT_TYPE_TEXT;

    unsafe fn write_return_element(
        address: *mut u8,
        function: *mut c_void,
        entry: i32,
        value: &Self,
    ) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        let Some(wire) = value.try_to_wire() else {
            return false;
        };
        let Ok(text) = CString::new(wire) else {
            return false;
        };
        let payload = sys::RsValuePayload {
            text: text.as_ptr(),
            ..sys::RsValuePayload::default()
        };
        cell::frame_write(
            reflection,
            ptr::null_mut(),
            function,
            address,
            cell::FRAME_TARGET_RETURN,
            0,
            entry,
            cell::FRAME_ACCESS_ARRAY,
            0,
            cell::MODE_TEXT,
            &payload,
        )
    }
}

macro_rules! return_element_object {
    ($type:ty, $kind:expr) => {
        impl<T: ?Sized> ReturnArrayElement for $type {
            const KIND: u32 = $kind;

            unsafe fn write_return_element(
                address: *mut u8,
                function: *mut c_void,
                entry: i32,
                value: &Self,
            ) -> bool {
                let Some(reflection) = binds::reflection() else {
                    return false;
                };
                let payload = sys::RsValuePayload {
                    object_id: value.id(),
                    ..sys::RsValuePayload::default()
                };
                cell::frame_write(
                    reflection,
                    ptr::null_mut(),
                    function,
                    address,
                    cell::FRAME_TARGET_RETURN,
                    0,
                    entry,
                    cell::FRAME_ACCESS_ARRAY,
                    0,
                    cell::MODE_OBJECT,
                    &payload,
                )
            }
        }
    };
}

return_element_object!(UObj<T>, sys::SCRIPT_TYPE_OBJECT);
return_element_object!(crate::script::weak_ptr::WeakObjectPtr<T>, sys::SCRIPT_TYPE_WEAK_OBJECT);
return_element_object!(crate::script::lazy_ptr::LazyObjectPtr<T>, sys::SCRIPT_TYPE_LAZY_OBJECT);
return_element_object!(crate::script::class_ref::SubclassOf<T>, sys::SCRIPT_TYPE_CLASS);

pub trait ParamMap: Sized {
    /// 从宿主参数缓冲区读取整个映射。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_map(
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Self>;

    /// 将整个映射回写到宿主参数缓冲区；清空容器或插入条目失败时返回 `false`。
    /// 已完成的修改不会回滚。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_map(
        &self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> bool;
}

impl<K, V> ParamMap for RsMap<K, V>
where
    K: ParamElement + ToOwnedScriptValue + RurealKey,
    V: ParamElement + ToOwnedScriptValue,
{
    unsafe fn read_param_map(
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Self> {
        // SAFETY: 由调用方保证该上下文在该映射参数期间有效。
        let length = param_container_length(context, index, ParamAccess::MapKey)?;
        if length == 0 {
            // SAFETY: The caller guarantees a live context.
            unsafe {
                K::validate_empty_param_container(context, index, ParamAccess::MapKey, false)?;
                V::validate_empty_param_container(context, index, ParamAccess::MapValue, false)?;
            }
        }
        let mut map = RsMap::new();
        for entry in 0..length {
            // SAFETY: 条目索引落在宿主报告的映射长度内。
            let key = unsafe { K::read_param_element(context, index, entry, ParamAccess::MapKey) }?;
            // SAFETY: 同上。
            let value =
                unsafe { V::read_param_element(context, index, entry, ParamAccess::MapValue) }?;
            map.insert(key, value);
        }
        Ok(map)
    }

    unsafe fn write_param_map(
        &self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> bool {
        // SAFETY: 由调用方保证该上下文在该映射参数期间有效。
        if !clear_param_container(context, index, ParamAccess::MapValue) {
            return false;
        }

        for (key, value) in self.iter() {
            // SAFETY: 每个条目均持有在宿主调用期间有效的拥有式值。
            if !add_param_map_value(
                context,
                index,
                &key.to_owned_script_value(),
                &value.to_owned_script_value(),
            ) {
                return false;
            }
        }
        true
    }
}

/// 可以跨函数参数边界传递的集合类型。
pub trait ParamSet: Sized {
    /// 从宿主参数缓冲区读取整个集合。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn read_param_set(
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Self>;

    /// 将整个集合回写到宿主参数缓冲区；清空容器或插入元素失败时返回 `false`。
    /// 已完成的修改不会回滚。
    ///
    /// # Safety
    /// 参见模块文档。
    unsafe fn write_param_set(
        &self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> bool;
}

impl<T> ParamSet for RsSet<T>
where
    T: ParamElement + ToOwnedScriptValue + RurealKey,
{
    unsafe fn read_param_set(
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Self> {
        // SAFETY: 由调用方保证该上下文在该集合参数期间有效。
        let length = param_container_length(context, index, ParamAccess::Set)?;
        if length == 0 {
            // SAFETY: The caller guarantees a live context.
            unsafe { T::validate_empty_param_container(context, index, ParamAccess::Set, false) }?;
        }
        let mut set = RsSet::new();
        for entry in 0..length {
            // SAFETY: 元素索引落在宿主报告的集合长度内。
            set.insert(unsafe { T::read_param_element(context, index, entry, ParamAccess::Set) }?);
        }
        Ok(set)
    }

    unsafe fn write_param_set(
        &self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> bool {
        // SAFETY: 由调用方保证该上下文在该集合参数期间有效。
        if !clear_param_container(context, index, ParamAccess::Set) {
            return false;
        }

        for value in self.iter() {
            // SAFETY: 该值在宿主调用期间保持有效。
            if !add_param_set_value(context, index, &value.to_owned_script_value()) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, ffi::CStr, sync::OnceLock};

    type OptionalTextBinding =
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32, *mut c_char, i32, *mut i32) -> i32;
    type ElementTextBinding =
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32, u32, *mut c_char, i32) -> i32;
    type ElementTextSchemaBinding = unsafe extern "C" fn(*mut c_void, i32, u32, u32, bool) -> bool;
    type ElementScalarSchemaBinding = ElementTextSchemaBinding;
    type ElementObjectBinding =
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32, u32, bool, *mut u64) -> i32;

    thread_local! {
        pub(super) static ELEMENT_OBJECT_OVERRIDE: Cell<Option<Option<ElementObjectBinding>>> =
            const { Cell::new(None) };
        pub(super) static ELEMENT_TEXT_OVERRIDE: Cell<Option<Option<ElementTextBinding>>> =
            const { Cell::new(None) };
        pub(super) static ELEMENT_TEXT_SCHEMA_OVERRIDE: Cell<Option<Option<ElementTextSchemaBinding>>> =
            const { Cell::new(None) };
        pub(super) static ELEMENT_SCALAR_SCHEMA_OVERRIDE: Cell<Option<Option<ElementScalarSchemaBinding>>> =
            const { Cell::new(None) };
        static OPTIONAL_TEXT_OVERRIDE: Cell<Option<Option<OptionalTextBinding>>> =
            const { Cell::new(None) };
    }

    pub(super) fn optional_text_override() -> Option<Option<OptionalTextBinding>> {
        OPTIONAL_TEXT_OVERRIDE.get()
    }

    fn with_optional_text_override<T>(
        binding: Option<OptionalTextBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<OptionalTextBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                OPTIONAL_TEXT_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(OPTIONAL_TEXT_OVERRIDE.replace(Some(binding)));
        run()
    }

    struct OptionalTextFrame<'a> {
        kind: u32,
        bytes: &'a [u8],
        probe: i32,
        copy: i32,
        reported: Option<i32>,
        terminate: bool,
        calls: usize,
    }

    impl<'a> OptionalTextFrame<'a> {
        fn new(kind: u32, bytes: &'a [u8]) -> Self {
            Self {
                kind,
                bytes,
                probe: 1,
                copy: 1,
                reported: None,
                terminate: true,
                calls: 0,
            }
        }

        fn context(&mut self) -> sys::RsScriptCallContext {
            static FUNCTION_TOKEN: u8 = 0;
            sys::RsScriptCallContext {
                params: ptr::from_mut(self).cast(),
                param_offsets: ptr::null(),
                return_address: ptr::null_mut(),
                reserved: 0,
                function: ptr::from_ref(&FUNCTION_TOKEN).cast(),
            }
        }
    }

    unsafe extern "C" fn optional_text(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        kind: u32,
        out: *mut c_char,
        capacity: i32,
        length: *mut i32,
    ) -> i32 {
        // SAFETY: This fixture passes a live frame and a writable length pointer.
        let frame = unsafe { &mut *params.cast::<OptionalTextFrame<'_>>() };
        frame.calls += 1;
        if index != 2 || kind != frame.kind {
            return -1;
        }
        if out.is_null() {
            if frame.probe == 1 {
                unsafe { length.write(frame.bytes.len() as i32) };
            }
            return frame.probe;
        }
        if frame.copy == 1 && capacity as usize > frame.bytes.len() {
            unsafe {
                ptr::copy_nonoverlapping(frame.bytes.as_ptr(), out.cast(), frame.bytes.len());
                if frame.terminate {
                    out.add(frame.bytes.len()).write(0);
                }
                length.write(frame.reported.unwrap_or(frame.bytes.len() as i32));
            }
        }
        frame.copy
    }

    unsafe extern "C" fn element_text(
        params: *mut u8,
        function: *mut c_void,
        index: i32,
        entry: i32,
        kind: u32,
        access: u32,
        out: *mut c_char,
        capacity: i32,
    ) -> i32 {
        if access != 2 || entry != 3 {
            return -1;
        }
        let mut length = -1;
        // SAFETY: Both fixtures use the same live frame and synchronous output buffer.
        if unsafe { optional_text(params, function, index, kind, out, capacity, &mut length) } == 1
        {
            length
        } else {
            -1
        }
    }

    #[test]
    #[allow(unused_assignments)] // The assignments mutate the frame read by the mock FFI callbacks.
    fn checked_container_text_requires_the_key_and_a_complete_typed_payload() {
        struct Restore(Option<Option<ElementTextBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                ELEMENT_TEXT_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(ELEMENT_TEXT_OVERRIDE.replace(Some(None)));
        let mut frame = OptionalTextFrame::new(sys::SCRIPT_TYPE_STRING, b"");
        let context = frame.context();
        // SAFETY: The mock alone accesses the frame, synchronously, during each read.
        let read = || unsafe { String::read_param_element(&context, 2, 3, ParamAccess::MapValue) };
        assert!(matches!(read(), Err(RurealError::InvalidArgument)));
        ELEMENT_TEXT_OVERRIDE.set(Some(Some(element_text)));
        assert_eq!(read().unwrap(), "");
        frame.bytes = "井".as_bytes();
        assert_eq!(read().unwrap(), "井");
        assert!(
            unsafe { FName::read_param_element(&context, 2, 3, ParamAccess::MapValue) }.is_err()
        );
        assert!(
            unsafe { String::read_param_element(&context, 2, 3, ParamAccess::MapKey) }.is_err()
        );
        frame.bytes = b"\xff";
        assert!(read().is_err());
        frame.bytes = b"x";
        frame.reported = Some(0);
        assert!(read().is_err());
        frame.reported = None;
        frame.terminate = false;
        assert!(read().is_err());
        frame.terminate = true;
        frame.copy = -1;
        assert!(read().is_err());
        frame.copy = 1;
        frame.kind = sys::SCRIPT_TYPE_TEXT;
        assert!(
            unsafe { FText::read_param_element(&context, 2, 3, ParamAccess::MapValue) }.is_err()
        );
        let wire = FText::localizable("ns", "key", "井").try_to_wire().unwrap();
        frame.bytes = wire.as_bytes();
        let text =
            unsafe { FText::read_param_element(&context, 2, 3, ParamAccess::MapValue) }.unwrap();
        assert_eq!((text.namespace(), text.key(), text.source()), ("ns", "key", "井"));
    }

    unsafe extern "C" fn empty_container_length(_: *mut u8, _: *mut c_void, _: i32) -> i32 {
        0
    }

    unsafe extern "C" fn empty_container_op(
        params: *mut u8,
        function: *mut c_void,
        _: *mut u8,
        target: u32,
        param_index: i32,
        op: u32,
        _: u32,
        _: i32,
        _: *const crate::script::ScriptValue,
        _: *const crate::script::ScriptValue,
        out_count: *mut i32,
        _: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if target != cell::FRAME_TARGET_PARAM || op != cell::FRAME_CONTAINER_OP_LENGTH {
                return false;
            }
            let count = empty_container_length(params, function, param_index);
            if !out_count.is_null() {
                *out_count = count;
            }
            true
        }
    }

    unsafe extern "C" fn text_schema(
        _: *mut c_void,
        index: i32,
        kind: u32,
        access: u32,
        optional: bool,
    ) -> bool {
        matches!(
            (index, kind, access, optional),
            (2, sys::SCRIPT_TYPE_STRING, 0, false)
                | (3, sys::SCRIPT_TYPE_STRING, 0, true)
                | (4, sys::SCRIPT_TYPE_STRING, 2, true)
        )
    }

    #[test]
    fn empty_text_arrays_require_a_matching_schema() {
        struct Restore(Option<Option<ElementTextSchemaBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                ELEMENT_TEXT_SCHEMA_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(ELEMENT_TEXT_SCHEMA_OVERRIDE.replace(Some(None)));
        static REFLECTION: OnceLock<binds::ReflectionBinds> = OnceLock::new();
        let reflection = REFLECTION.get_or_init(|| binds::ReflectionBinds {
            value_codec_frame_container_op: Some(empty_container_op),
            ..binds::ReflectionBinds::unused_for_test()
        });
        let mut frame = OptionalTextFrame::new(sys::SCRIPT_TYPE_STRING, b"");
        let context = frame.context();
        // SAFETY: The fixture keeps the context live and supplies the host callbacks.
        binds::delegate_test_support::with_reflection(reflection, || unsafe {
            assert!(matches!(
                RsArray::<String>::read_param_array(&context, 2),
                Err(RurealError::InvalidArgument)
            ));
            ELEMENT_TEXT_SCHEMA_OVERRIDE.set(Some(Some(text_schema)));
            assert_eq!(RsArray::<String>::read_param_array(&context, 2).unwrap().len(), 0);
            assert_eq!(RsArray::<Option<String>>::read_param_array(&context, 3).unwrap().len(), 0);
            assert!(matches!(
                RsArray::<FName>::read_param_array(&context, 2),
                Err(RurealError::InvalidArgument)
            ));
            assert!(matches!(
                RsArray::<String>::read_param_array(&context, 3),
                Err(RurealError::InvalidArgument)
            ));
        });
    }

    unsafe extern "C" fn scalar_schema(
        _: *mut c_void,
        index: i32,
        kind: u32,
        access: u32,
        optional: bool,
    ) -> bool {
        matches!(
            (index, kind, access, optional),
            (2, sys::SCRIPT_TYPE_FLOAT, 0, false)
                | (3, sys::SCRIPT_TYPE_INT32, 1, false)
                | (3, sys::SCRIPT_TYPE_BOOL, 2, true)
                | (3, sys::SCRIPT_TYPE_INT32, 3, false)
                | (4, sys::SCRIPT_TYPE_INT32, 0 | 2 | 3, true)
                | (5, sys::SCRIPT_TYPE_ENUM, 0, false)
        )
    }

    fn with_scalar_schema<T>(
        binding: Option<ElementScalarSchemaBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<ElementScalarSchemaBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                ELEMENT_SCALAR_SCHEMA_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(ELEMENT_SCALAR_SCHEMA_OVERRIDE.replace(Some(binding)));
        run()
    }

    #[test]
    fn empty_scalar_containers_require_matching_schemas() {
        static REFLECTION: OnceLock<binds::ReflectionBinds> = OnceLock::new();
        let reflection = REFLECTION.get_or_init(|| binds::ReflectionBinds {
            value_codec_frame_container_op: Some(empty_container_op),
            ..binds::ReflectionBinds::unused_for_test()
        });
        let mut frame = OptionalTextFrame::new(sys::SCRIPT_TYPE_STRING, b"");
        let context = frame.context();
        binds::delegate_test_support::with_reflection(reflection, || {
            // SAFETY: The frame is live and the mock length and schema callbacks use no payload.
            with_scalar_schema(Some(scalar_schema), || unsafe {
                assert_eq!(RsArray::<f32>::read_param_array(&context, 2).unwrap().len(), 0);
                assert_eq!(RsArray::<Option<i32>>::read_param_array(&context, 4).unwrap().len(), 0);
                assert!(RsMap::<i32, Option<bool>>::read_param_map(&context, 3).is_ok());
                assert!(RsSet::<i32>::read_param_set(&context, 3).is_ok());
                assert_eq!(RsArray::<Mode>::read_param_array(&context, 5).unwrap().len(), 0);
                assert!(RsArray::<f64>::read_param_array(&context, 2).is_err());
                assert!(RsArray::<Option<f32>>::read_param_array(&context, 2).is_err());
                assert!(RsArray::<i32>::read_param_array(&context, 4).is_err());
                assert!(RsMap::<u32, Option<bool>>::read_param_map(&context, 3).is_err());
                assert!(RsMap::<i32, Option<i32>>::read_param_map(&context, 3).is_err());
                assert!(RsMap::<i32, bool>::read_param_map(&context, 3).is_err());
                assert!(RsSet::<u8>::read_param_set(&context, 3).is_err());
                assert!(RsArray::<f32>::read_param_array(&context, i32::MAX as usize + 1).is_err());
            });
            // SAFETY: The frame is live; the scalar schema key is deliberately absent.
            with_scalar_schema(None, || unsafe {
                assert!(RsArray::<f32>::read_param_array(&context, 2).is_err());
                assert!(RsMap::<i32, Option<bool>>::read_param_map(&context, 3).is_err());
                assert!(RsSet::<i32>::read_param_set(&context, 3).is_err());
            });
        });
    }

    #[test]
    #[allow(unused_assignments)] // The assignments mutate the frame read by the mock FFI callbacks.
    fn checked_optional_text_distinguishes_unset_empty_and_failure() {
        with_optional_text_override(Some(optional_text), || {
            let mut frame = OptionalTextFrame::new(sys::SCRIPT_TYPE_STRING, b"");
            let context = frame.context();
            frame.probe = 0;
            assert_eq!(unsafe { read_optional_string_checked(&context, 2) }.unwrap(), None);
            assert_eq!(frame.calls, 1);
            frame.probe = 1;
            assert_eq!(
                unsafe { read_optional_string_checked(&context, 2) }.unwrap(),
                Some(String::new())
            );
            assert_eq!(frame.calls, 3);
            assert!(matches!(
                unsafe { read_optional_name_checked(&context, 2) },
                Err(RurealError::InvalidArgument)
            ));
            assert!(matches!(
                unsafe { read_optional_string_checked(&context, 3) },
                Err(RurealError::InvalidArgument)
            ));
            frame.copy = -1;
            assert!(unsafe { read_optional_string_checked(&context, 2) }.is_err());
            frame.copy = 0;
            assert!(unsafe { read_optional_string_checked(&context, 2) }.is_err());
            frame.copy = 1;
            frame.reported = Some(1);
            assert!(unsafe { read_optional_string_checked(&context, 2) }.is_err());
            frame.reported = None;
            frame.terminate = false;
            assert!(unsafe { read_optional_string_checked(&context, 2) }.is_err());
        });
    }

    #[test]
    #[allow(unused_assignments)] // The assignments mutate the frame read by the mock FFI callbacks.
    fn checked_optional_text_requires_utf8_and_complete_rft2() {
        with_optional_text_override(Some(optional_text), || {
            let mut frame = OptionalTextFrame::new(sys::SCRIPT_TYPE_UTF8_STRING, b"\xff");
            let context = frame.context();
            assert!(unsafe { read_optional_utf8_string_checked(&context, 2) }.is_err());
            frame.bytes = "井".as_bytes();
            assert_eq!(
                unsafe { read_optional_utf8_string_checked(&context, 2) }
                    .unwrap()
                    .unwrap()
                    .as_str(),
                "井"
            );

            let empty = FText::default().try_to_wire().unwrap();
            let localizable = FText::localizable("ns", "key", "井").try_to_wire().unwrap();
            let extra = format!("{localizable}!");
            let mut frame = OptionalTextFrame::new(sys::SCRIPT_TYPE_TEXT, empty.as_bytes());
            let context = frame.context();
            assert!(
                unsafe { read_optional_text_checked(&context, 2) }.unwrap().unwrap().is_empty()
            );
            frame.bytes = localizable.as_bytes();
            let text = unsafe { read_optional_text_checked(&context, 2) }.unwrap().unwrap();
            assert_eq!(
                (text.namespace(), text.key(), text.source(), text.as_str()),
                ("ns", "key", "井", "井")
            );
            for bad in [&b""[..], b"legacy", b"\x1fRFT2\x1f000000ff", b"\xff", extra.as_bytes()] {
                frame.bytes = bad;
                assert!(
                    unsafe { read_optional_text_checked(&context, 2) }.is_err(),
                    "accepted {bad:?}"
                );
            }
        });
    }

    #[test]
    fn checked_optional_text_has_no_missing_binding_or_invalid_context_fallback() {
        with_optional_text_override(None, || {
            let mut frame = OptionalTextFrame::new(sys::SCRIPT_TYPE_STRING, b"");
            let mut context = frame.context();
            assert!(unsafe { read_optional_string_checked(&context, 2) }.is_err());
            with_optional_text_override(Some(optional_text), || {
                assert!(unsafe { read_optional_string_checked(ptr::null(), 2) }.is_err());
                assert!(unsafe { read_optional_string_checked(&context, usize::MAX) }.is_err());
                context.function = ptr::null();
                assert!(unsafe { read_optional_string_checked(&context, 2) }.is_err());
            });
            assert_eq!(frame.calls, 0);
        });
    }

    type OptionalStateBinding = unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> i32;
    type OptionalEnumBinding = unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut u64) -> i32;
    type OptionalScalarBinding =
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32, *mut u64) -> i32;
    type ElementBitsBinding =
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32, u32, *mut u64) -> bool;
    type OptionalObjectBinding = OptionalScalarBinding;

    thread_local! {
        // Keep the mocks (including missing bindings) out of the production OnceLocks.
        static OPTIONAL_STATE_OVERRIDE: Cell<Option<Option<OptionalStateBinding>>> =
            const { Cell::new(None) };
        static OPTIONAL_ENUM_OVERRIDE: Cell<Option<Option<OptionalEnumBinding>>> =
            const { Cell::new(None) };
        static OPTIONAL_SCALAR_OVERRIDE: Cell<Option<Option<OptionalScalarBinding>>> =
            const { Cell::new(None) };
        static ELEMENT_BITS_OVERRIDE: Cell<Option<Option<ElementBitsBinding>>> =
            const { Cell::new(None) };
        static OPTIONAL_OBJECT_OVERRIDE: Cell<Option<Option<OptionalObjectBinding>>> =
            const { Cell::new(None) };
    }

    pub(super) fn optional_object_override() -> Option<Option<OptionalObjectBinding>> {
        OPTIONAL_OBJECT_OVERRIDE.get()
    }

    fn with_optional_object_override<T>(
        binding: Option<OptionalObjectBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<OptionalObjectBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                OPTIONAL_OBJECT_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(OPTIONAL_OBJECT_OVERRIDE.replace(Some(binding)));
        run()
    }

    pub(super) fn element_bits_override() -> Option<Option<ElementBitsBinding>> {
        ELEMENT_BITS_OVERRIDE.get()
    }

    fn with_element_bits_override<T>(
        binding: Option<ElementBitsBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<ElementBitsBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                ELEMENT_BITS_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(ELEMENT_BITS_OVERRIDE.replace(Some(binding)));
        run()
    }

    pub(super) fn optional_scalar_override() -> Option<Option<OptionalScalarBinding>> {
        OPTIONAL_SCALAR_OVERRIDE.get()
    }

    fn with_optional_scalar_override<T>(
        binding: Option<OptionalScalarBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<OptionalScalarBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                OPTIONAL_SCALAR_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(OPTIONAL_SCALAR_OVERRIDE.replace(Some(binding)));
        run()
    }

    pub(super) fn optional_enum_override() -> Option<Option<OptionalEnumBinding>> {
        OPTIONAL_ENUM_OVERRIDE.get()
    }

    fn with_optional_enum_override<T>(
        binding: Option<OptionalEnumBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<OptionalEnumBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                OPTIONAL_ENUM_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(OPTIONAL_ENUM_OVERRIDE.replace(Some(binding)));
        run()
    }

    pub(super) fn optional_state_override() -> Option<Option<OptionalStateBinding>> {
        OPTIONAL_STATE_OVERRIDE.get()
    }

    fn with_optional_state_override<T>(
        binding: Option<OptionalStateBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<OptionalStateBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                OPTIONAL_STATE_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(OPTIONAL_STATE_OVERRIDE.replace(Some(binding)));
        run()
    }

    #[derive(Debug, PartialEq, Eq)]
    enum ArrayWrite {
        Resize(i32, i32),
        Set(i32, i32, Vec<u8>),
    }

    struct ArrayWriteFrame {
        reject_entry: Option<i32>,
        operations: Vec<ArrayWrite>,
    }

    unsafe extern "C" fn resize_text_array(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        length: i32,
    ) -> bool {
        // SAFETY: write_text_array supplies an exclusive ArrayWriteFrame as params.
        let frame = unsafe { &mut *params.cast::<ArrayWriteFrame>() };
        frame.operations.push(ArrayWrite::Resize(index, length));
        true
    }

    unsafe extern "C" fn set_text_array_element(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        entry: i32,
        value: *const c_char,
    ) -> bool {
        // SAFETY: write_text_array supplies the frame; the setter caller supplies a live C string.
        let (frame, value) =
            unsafe { (&mut *params.cast::<ArrayWriteFrame>(), CStr::from_ptr(value)) };
        frame.operations.push(ArrayWrite::Set(index, entry, value.to_bytes().to_vec()));
        frame.reject_entry != Some(entry)
    }

    unsafe extern "C" fn array_frame_container(
        params: *mut u8,
        function: *mut c_void,
        _: *mut u8,
        target: u32,
        param_index: i32,
        op: u32,
        access: u32,
        length: i32,
        _: *const crate::script::ScriptValue,
        _: *const crate::script::ScriptValue,
        _: *mut i32,
        _: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if target != cell::FRAME_TARGET_PARAM
                || op != cell::FRAME_CONTAINER_OP_RESIZE
                || access != cell::FRAME_ACCESS_ARRAY
            {
                return false;
            }
            resize_text_array(params, function, param_index, length)
        }
    }

    unsafe extern "C" fn array_frame_write(
        params: *mut u8,
        function: *mut c_void,
        _: *mut u8,
        target: u32,
        param_index: i32,
        entry: i32,
        access: u32,
        _: u32,
        mode: u32,
        payload: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if target != cell::FRAME_TARGET_PARAM
                || access != cell::FRAME_ACCESS_ARRAY
                || mode != cell::MODE_TEXT
                || payload.is_null()
            {
                return false;
            }
            // SAFETY: The caller supplies a readable payload for the synchronous call.
            let value = (*payload).text;
            set_text_array_element(params, function, param_index, entry, value)
        }
    }

    fn write_text_array(
        values: [&str; 3],
        reject_entry: Option<i32>,
        index: usize,
    ) -> (bool, Vec<ArrayWrite>) {
        static REFLECTION: OnceLock<binds::ReflectionBinds> = OnceLock::new();
        static FUNCTION_TOKEN: u8 = 0;
        let reflection = REFLECTION.get_or_init(|| binds::ReflectionBinds {
            value_codec_frame_container_op: Some(array_frame_container),
            value_codec_frame_cell_write: Some(array_frame_write),
            ..binds::ReflectionBinds::unused_for_test()
        });
        let mut array = RsArray::<String>::new();
        for value in values {
            array.push(value.to_owned());
        }
        let mut frame = ArrayWriteFrame {
            reject_entry,
            operations: Vec::new(),
        };
        let offset = 0;
        let context = sys::RsScriptCallContext {
            params: ptr::from_mut(&mut frame).cast(),
            param_offsets: ptr::from_ref(&offset),
            return_address: ptr::null_mut(),
            reserved: 0,
            function: ptr::from_ref(&FUNCTION_TOKEN).cast(),
        };
        let written = binds::delegate_test_support::with_reflection(reflection, || {
            // SAFETY: Both mock callbacks receive the live frame and ignore the opaque token.
            unsafe { array.write_param_array(&context, index) }
        });
        (written, frame.operations)
    }

    fn text_write(entry: i32, value: &[u8]) -> ArrayWrite {
        ArrayWrite::Set(0, entry, value.to_vec())
    }

    #[test]
    fn write_string_array_writes_all_elements_in_order() {
        let (written, operations) = write_text_array(["first", "middle", "last"], None, 0);
        assert!(written);
        assert_eq!(
            operations,
            [
                ArrayWrite::Resize(0, 3),
                text_write(0, b"first"),
                text_write(1, b"middle"),
                text_write(2, b"last"),
            ]
        );
    }

    #[test]
    fn write_string_array_stops_before_passing_embedded_nul_to_host() {
        let (written, operations) = write_text_array(["first", "bad\0text", "last"], None, 0);
        assert!(!written);
        assert_eq!(operations, [ArrayWrite::Resize(0, 3), text_write(0, b"first")]);
    }

    #[test]
    fn write_string_array_stops_when_host_setter_returns_false() {
        let (written, operations) = write_text_array(["first", "middle", "last"], Some(1), 0);
        assert!(!written);
        assert_eq!(
            operations,
            [ArrayWrite::Resize(0, 3), text_write(0, b"first"), text_write(1, b"middle"),]
        );
    }

    #[test]
    fn write_string_array_rejects_out_of_range_parameter_index_before_resize() {
        let index = i32::MAX as usize + 1;
        let (written, operations) = write_text_array(["first", "middle", "last"], None, index);
        assert!(!written);
        assert!(operations.is_empty());
    }

    #[derive(Debug, PartialEq, Eq)]
    enum AssocWrite {
        ClearMap(i32),
        AddMap(i32),
        ClearSet(i32),
        AddSet(i32),
    }

    fn record_assoc_write(params: *mut u8, operation: AssocWrite) {
        // SAFETY: Only the callbacks installed by write_assoc_container call this,
        // using its exclusive pointer to a live Vec<AssocWrite>.
        unsafe { &mut *params.cast::<Vec<AssocWrite>>() }.push(operation);
    }

    unsafe extern "C" fn clear_map(params: *mut u8, _: *mut c_void, index: i32) -> bool {
        record_assoc_write(params, AssocWrite::ClearMap(index));
        true
    }

    unsafe extern "C" fn reject_map_entry(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        _: *const sys::RsScriptValue,
        _: *const sys::RsScriptValue,
    ) -> bool {
        record_assoc_write(params, AssocWrite::AddMap(index));
        false
    }

    unsafe extern "C" fn clear_set(params: *mut u8, _: *mut c_void, index: i32) -> bool {
        record_assoc_write(params, AssocWrite::ClearSet(index));
        true
    }

    unsafe extern "C" fn reject_set_element(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        _: *const sys::RsScriptValue,
    ) -> bool {
        record_assoc_write(params, AssocWrite::AddSet(index));
        false
    }

    unsafe extern "C" fn assoc_container_op(
        params: *mut u8,
        function: *mut c_void,
        _: *mut u8,
        target: u32,
        param_index: i32,
        op: u32,
        access: u32,
        _: i32,
        key: *const crate::script::ScriptValue,
        value: *const crate::script::ScriptValue,
        _: *mut i32,
        _: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if target != cell::FRAME_TARGET_PARAM {
                return false;
            }
            match op {
                cell::FRAME_CONTAINER_OP_CLEAR => {
                    if access == cell::FRAME_ACCESS_SET {
                        clear_set(params, function, param_index)
                    } else {
                        clear_map(params, function, param_index)
                    }
                }
                cell::FRAME_CONTAINER_OP_ADD_MAP => {
                    reject_map_entry(params, function, param_index, key, value)
                }
                cell::FRAME_CONTAINER_OP_ADD_SET => {
                    reject_set_element(params, function, param_index, value)
                }
                _ => false,
            }
        }
    }

    fn write_assoc_container(
        write: impl FnOnce(&sys::RsScriptCallContext) -> bool,
    ) -> (bool, Vec<AssocWrite>) {
        static REFLECTION: OnceLock<binds::ReflectionBinds> = OnceLock::new();
        static FUNCTION_TOKEN: u8 = 0;
        let reflection = REFLECTION.get_or_init(|| binds::ReflectionBinds {
            value_codec_frame_container_op: Some(assoc_container_op),
            ..binds::ReflectionBinds::unused_for_test()
        });
        let mut operations = Vec::<AssocWrite>::new();
        let offset = 0;
        let context = sys::RsScriptCallContext {
            params: ptr::from_mut(&mut operations).cast(),
            param_offsets: ptr::from_ref(&offset),
            return_address: ptr::null_mut(),
            reserved: 0,
            function: ptr::from_ref(&FUNCTION_TOKEN).cast(),
        };
        let written = binds::delegate_test_support::with_reflection(reflection, || write(&context));
        (written, operations)
    }

    #[test]
    fn write_map_stops_after_first_host_rejection() {
        let mut map = RsMap::<i32, i32>::new();
        map.insert(1, 10);
        map.insert(2, 20);
        let (written, operations) = write_assoc_container(|context| {
            // SAFETY: The fixture keeps the context and mock host frame live.
            unsafe { map.write_param_map(context, 0) }
        });
        assert!(!written);
        assert_eq!(operations, [AssocWrite::ClearMap(0), AssocWrite::AddMap(0)]);
    }

    #[test]
    fn write_set_stops_after_first_host_rejection() {
        let mut set = RsSet::<i32>::new();
        set.insert(1);
        set.insert(2);
        let (written, operations) = write_assoc_container(|context| {
            // SAFETY: The fixture keeps the context and mock host frame live.
            unsafe { set.write_param_set(context, 0) }
        });
        assert!(!written);
        assert_eq!(operations, [AssocWrite::ClearSet(0), AssocWrite::AddSet(0)]);
    }

    #[derive(Debug, PartialEq, Eq)]
    enum ReturnWrite {
        ResizeArray(i32),
        SetArrayString(i32, Vec<u8>),
        ClearMap,
        AddMap,
        ClearSet,
        AddSet,
    }

    struct ReturnWriteFrame {
        operations: Vec<ReturnWrite>,
        reject_resize: bool,
        reject_entry: Option<i32>,
        reject_add: bool,
    }

    fn record_return_write(function: *mut c_void, write: ReturnWrite) {
        // SAFETY: Only the callbacks installed by write_return_container receive this
        // token, which points at the live frame owned by the test.
        let frame = unsafe { &mut *function.cast::<ReturnWriteFrame>() };
        frame.operations.push(write);
    }

    unsafe extern "C" fn resize_return_array_frame(
        _: *mut u8,
        function: *mut c_void,
        length: i32,
    ) -> bool {
        record_return_write(function, ReturnWrite::ResizeArray(length));
        // SAFETY: The function token is the live frame described by record_return_write.
        let frame = unsafe { &*function.cast::<ReturnWriteFrame>() };
        !frame.reject_resize
    }

    unsafe extern "C" fn set_return_array_string_frame(
        _: *mut u8,
        function: *mut c_void,
        entry: i32,
        value: *const c_char,
    ) -> bool {
        // SAFETY: The caller passes a live C string for the duration of this call.
        let value = unsafe { CStr::from_ptr(value) };
        record_return_write(
            function,
            ReturnWrite::SetArrayString(entry, value.to_bytes().to_vec()),
        );
        // SAFETY: The function token is the live frame described by record_return_write.
        let frame = unsafe { &*function.cast::<ReturnWriteFrame>() };
        frame.reject_entry != Some(entry)
    }

    unsafe extern "C" fn clear_return_map_frame(_: *mut u8, function: *mut c_void) -> bool {
        record_return_write(function, ReturnWrite::ClearMap);
        true
    }

    unsafe extern "C" fn add_return_map_value_frame(
        _: *mut u8,
        function: *mut c_void,
        _: *const sys::RsScriptValue,
        _: *const sys::RsScriptValue,
    ) -> bool {
        record_return_write(function, ReturnWrite::AddMap);
        // SAFETY: The function token is the live frame described by record_return_write.
        let frame = unsafe { &*function.cast::<ReturnWriteFrame>() };
        !frame.reject_add
    }

    unsafe extern "C" fn clear_return_set_frame(_: *mut u8, function: *mut c_void) -> bool {
        record_return_write(function, ReturnWrite::ClearSet);
        true
    }

    unsafe extern "C" fn add_return_set_value_frame(
        _: *mut u8,
        function: *mut c_void,
        _: *const sys::RsScriptValue,
    ) -> bool {
        record_return_write(function, ReturnWrite::AddSet);
        // SAFETY: The function token is the live frame described by record_return_write.
        let frame = unsafe { &*function.cast::<ReturnWriteFrame>() };
        !frame.reject_add
    }

    unsafe extern "C" fn return_frame_write(
        _: *mut u8,
        function: *mut c_void,
        _: *mut u8,
        target: u32,
        _: i32,
        entry: i32,
        access: u32,
        _: u32,
        mode: u32,
        payload: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if target != cell::FRAME_TARGET_RETURN
                || access != cell::FRAME_ACCESS_ARRAY
                || mode != cell::MODE_TEXT
                || payload.is_null()
            {
                return false;
            }
            // SAFETY: The caller supplies a readable payload for the synchronous call.
            let value = (*payload).text;
            set_return_array_string_frame(ptr::null_mut(), function, entry, value)
        }
    }

    unsafe extern "C" fn return_frame_container(
        _: *mut u8,
        function: *mut c_void,
        _: *mut u8,
        target: u32,
        _: i32,
        op: u32,
        access: u32,
        length: i32,
        key: *const crate::script::ScriptValue,
        value: *const crate::script::ScriptValue,
        _: *mut i32,
        _: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if target != cell::FRAME_TARGET_RETURN {
                return false;
            }
            match op {
                cell::FRAME_CONTAINER_OP_RESIZE if access == cell::FRAME_ACCESS_ARRAY => {
                    resize_return_array_frame(ptr::null_mut(), function, length)
                }
                cell::FRAME_CONTAINER_OP_CLEAR if access == cell::FRAME_ACCESS_SET => {
                    clear_return_set_frame(ptr::null_mut(), function)
                }
                cell::FRAME_CONTAINER_OP_CLEAR => clear_return_map_frame(ptr::null_mut(), function),
                cell::FRAME_CONTAINER_OP_ADD_MAP => {
                    add_return_map_value_frame(ptr::null_mut(), function, key, value)
                }
                cell::FRAME_CONTAINER_OP_ADD_SET => {
                    add_return_set_value_frame(ptr::null_mut(), function, value)
                }
                _ => false,
            }
        }
    }

    fn write_return_container<T>(
        with_address: bool,
        reject_resize: bool,
        reject_entry: Option<i32>,
        reject_add: bool,
        run: impl FnOnce(&sys::RsScriptCallContext) -> T,
    ) -> (T, Vec<ReturnWrite>) {
        static REFLECTION: OnceLock<binds::ReflectionBinds> = OnceLock::new();
        let reflection = REFLECTION.get_or_init(|| binds::ReflectionBinds {
            value_codec_frame_cell_write: Some(return_frame_write),
            value_codec_frame_container_op: Some(return_frame_container),
            ..binds::ReflectionBinds::unused_for_test()
        });
        let mut frame = ReturnWriteFrame {
            operations: Vec::new(),
            reject_resize,
            reject_entry,
            reject_add,
        };
        let mut address = 0u8;
        let return_address = if with_address {
            ptr::from_mut(&mut address)
        } else {
            ptr::null_mut()
        };
        let function = ptr::from_mut(&mut frame).cast::<c_void>();
        let context = sys::RsScriptCallContext {
            params: ptr::null_mut(),
            param_offsets: ptr::null(),
            return_address,
            reserved: 0,
            function,
        };
        let result = binds::delegate_test_support::with_reflection(reflection, || run(&context));
        (result, frame.operations)
    }

    #[test]
    fn return_array_writes_all_elements_in_order() {
        let (written, operations) = write_return_container(true, false, None, false, |context| {
            let mut array = RsArray::<String>::new();
            array.push(String::from("first"));
            array.push(String::from("second"));
            array.push(String::from("third"));
            // SAFETY: The fixture keeps the context and mock reflection live.
            unsafe { write_return_array(context, &array) }
        });
        assert!(written);
        assert_eq!(
            operations,
            [
                ReturnWrite::ResizeArray(3),
                ReturnWrite::SetArrayString(0, b"first".to_vec()),
                ReturnWrite::SetArrayString(1, b"second".to_vec()),
                ReturnWrite::SetArrayString(2, b"third".to_vec()),
            ]
        );
    }

    #[test]
    fn return_array_stops_after_first_host_rejection() {
        let (written, operations) =
            write_return_container(true, false, Some(1), false, |context| {
                let mut array = RsArray::<String>::new();
                array.push(String::from("first"));
                array.push(String::from("second"));
                array.push(String::from("third"));
                // SAFETY: The fixture keeps the context and mock reflection live.
                unsafe { write_return_array(context, &array) }
            });
        assert!(!written);
        assert_eq!(
            operations,
            [
                ReturnWrite::ResizeArray(3),
                ReturnWrite::SetArrayString(0, b"first".to_vec()),
                ReturnWrite::SetArrayString(1, b"second".to_vec()),
            ]
        );
    }

    #[test]
    fn return_array_stops_before_passing_embedded_nul_to_host() {
        let (written, operations) = write_return_container(true, false, None, false, |context| {
            let mut array = RsArray::<String>::new();
            array.push(String::from("first"));
            array.push(String::from("bad\0text"));
            array.push(String::from("third"));
            // SAFETY: The fixture keeps the context and mock reflection live.
            unsafe { write_return_array(context, &array) }
        });
        assert!(!written);
        assert_eq!(
            operations,
            [ReturnWrite::ResizeArray(3), ReturnWrite::SetArrayString(0, b"first".to_vec()),]
        );
    }

    #[test]
    fn return_array_fails_before_resize_when_the_return_slot_is_missing() {
        let (written, operations) = write_return_container(false, false, None, false, |context| {
            let mut array = RsArray::<String>::new();
            array.push(String::from("first"));
            // SAFETY: The fixture keeps the context and mock reflection live.
            unsafe { write_return_array(context, &array) }
        });
        assert!(!written);
        assert!(operations.is_empty());
    }

    #[test]
    fn return_array_stops_when_resize_is_rejected() {
        let (written, operations) = write_return_container(true, true, None, false, |context| {
            let mut array = RsArray::<String>::new();
            array.push(String::from("first"));
            // SAFETY: The fixture keeps the context and mock reflection live.
            unsafe { write_return_array(context, &array) }
        });
        assert!(!written);
        assert_eq!(operations, [ReturnWrite::ResizeArray(1)]);
    }

    #[test]
    fn return_map_stops_after_first_host_rejection() {
        let (written, operations) = write_return_container(true, false, None, true, |context| {
            let mut map = RsMap::<i32, i32>::new();
            map.insert(1, 10);
            map.insert(2, 20);
            // SAFETY: The fixture keeps the context and mock reflection live.
            unsafe { write_return_map(context, &map) }
        });
        assert!(!written);
        assert_eq!(operations, [ReturnWrite::ClearMap, ReturnWrite::AddMap]);
    }

    #[test]
    fn return_set_stops_after_first_host_rejection() {
        let (written, operations) = write_return_container(true, false, None, true, |context| {
            let mut set = RsSet::<i32>::new();
            set.insert(1);
            set.insert(2);
            // SAFETY: The fixture keeps the context and mock reflection live.
            unsafe { write_return_set(context, &set) }
        });
        assert!(!written);
        assert_eq!(operations, [ReturnWrite::ClearSet, ReturnWrite::AddSet]);
    }

    #[test]
    fn empty_return_map_only_clears_the_caller_slot() {
        let (written, operations) = write_return_container(true, false, None, false, |context| {
            let map = RsMap::<i32, i32>::new();
            // SAFETY: The fixture keeps the context and mock reflection live.
            unsafe { write_return_map(context, &map) }
        });
        assert!(written);
        assert_eq!(operations, [ReturnWrite::ClearMap]);
    }

    #[test]
    fn optional_bits_distinguish_unset_zero_and_failure() {
        assert_eq!(decode_optional_bits(0, u64::MAX), Ok(None));
        assert_eq!(decode_optional_bits(1, 0), Ok(Some(0)));
        assert_eq!(decode_optional_bits(-1, 0), Err(RurealError::InvalidArgument));
        assert_eq!(decode_optional_bits(2, 0), Err(RurealError::InvalidArgument));

        for bits in [1u64 << 53, (1u64 << 53) + 1, u64::MAX] {
            assert_eq!(decode_optional_bits(1, bits), Ok(Some(bits)));
        }
        for signed in [i64::MIN, -((1i64 << 53) + 1), i64::MAX] {
            assert_eq!(
                decode_optional_bits(1, signed as u64).unwrap().map(|bits| bits as i64),
                Some(signed),
            );
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Negative = -7,
        Off = 0,
        Max = 2_147_483_647,
    }

    impl ScriptEnum for Mode {
        fn from_i64(value: i64) -> Option<Self> {
            match value {
                -7 => Some(Self::Negative),
                0 => Some(Self::Off),
                2_147_483_647 => Some(Self::Max),
                _ => None,
            }
        }

        fn as_i64(&self) -> i64 {
            *self as i64
        }

        fn default_value() -> Self {
            Self::Off
        }
    }

    struct OptionalReadFrame {
        status: i32,
        queries: Vec<(i32, i32, u32)>,
        enum_queries: Vec<i32>,
        enum_raw: Option<i64>,
        scalar_queries: Vec<(i32, u32)>,
        scalar_bits: u64,
        element_queries: Vec<(i32, i32, u32, u32)>,
        element_bits: Option<u64>,
        leaf_reads: usize,
    }

    unsafe extern "C" fn optional_scalar(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        kind: u32,
        out: *mut u64,
    ) -> i32 {
        // SAFETY: The fixture supplies a live frame and a writable out pointer.
        let frame = unsafe { &mut *params.cast::<OptionalReadFrame>() };
        frame.scalar_queries.push((index, kind));
        if frame.status == 1 {
            unsafe { out.write(frame.scalar_bits) };
        }
        frame.status
    }

    unsafe extern "C" fn element_bits(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        entry: i32,
        kind: u32,
        access: u32,
        out: *mut u64,
    ) -> bool {
        // SAFETY: The fixture supplies a live frame and a writable out pointer.
        let frame = unsafe { &mut *params.cast::<OptionalReadFrame>() };
        frame.element_queries.push((index, entry, kind, access));
        if let Some(bits) = frame.element_bits {
            unsafe { out.write(bits) };
            true
        } else {
            false
        }
    }

    unsafe extern "C" fn element_object(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        entry: i32,
        kind: u32,
        access: u32,
        optional: bool,
        out: *mut u64,
    ) -> i32 {
        // SAFETY: The fixture supplies a live frame and a writable out pointer.
        let frame = unsafe { &mut *params.cast::<OptionalReadFrame>() };
        assert_eq!(index, 4);
        frame.element_queries.push((index, entry, kind, access));
        match (entry, kind, optional, access) {
            (PARAM_ELEMENT_SCHEMA_PROBE, sys::SCRIPT_TYPE_CLASS, false, 1)
            | (0, sys::SCRIPT_TYPE_WEAK_OBJECT, true, 2) => 0,
            (0, sys::SCRIPT_TYPE_OBJECT, false, 0) => {
                unsafe { out.write(41) };
                1
            }
            (0, sys::SCRIPT_TYPE_LAZY_OBJECT, true, 3) => {
                unsafe { out.write(0) };
                1
            }
            // A host reporting success must publish a value, even for null.
            (1, sys::SCRIPT_TYPE_OBJECT, false, 0) => 1,
            _ => -1,
        }
    }

    fn with_element_object_override<T>(
        binding: Option<ElementObjectBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(Option<Option<ElementObjectBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                ELEMENT_OBJECT_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(ELEMENT_OBJECT_OVERRIDE.replace(Some(binding)));
        run()
    }

    #[test]
    fn checked_reference_elements_distinguish_null_none_and_failure() {
        type Object = UObj<()>;
        type Weak = crate::script::weak_ptr::WeakObjectPtr<()>;
        type Lazy = crate::script::lazy_ptr::LazyObjectPtr<()>;
        let (_, frame) = with_optional_read_frame(1, None, |context| {
            with_element_object_override(Some(element_object), || {
                // SAFETY: The fixture owns the live frame and intercepts each read.
                unsafe {
                    let object = Object::read_param_element(&context, 4, 0, ParamAccess::Array);
                    assert_eq!(object.unwrap().id(), 41);
                    let weak =
                        Option::<Weak>::read_param_element(&context, 4, 0, ParamAccess::MapValue);
                    assert!(weak.unwrap().is_none());
                    let lazy = Option::<Lazy>::read_param_element(&context, 4, 0, ParamAccess::Set);
                    assert_eq!(lazy.unwrap().unwrap().id(), 0);
                    assert!(
                        SubclassOf::<()>::validate_empty_param_container(
                            &context,
                            4,
                            ParamAccess::MapKey,
                            false
                        )
                        .is_ok()
                    );
                    assert!(
                        SubclassOf::<()>::read_param_element(&context, 4, 0, ParamAccess::Array)
                            .is_err()
                    );
                    assert!(
                        Object::read_param_element(&context, 4, 1, ParamAccess::Array).is_err()
                    );
                    assert!(
                        Object::read_param_element(&context, 4, -1, ParamAccess::Array).is_err()
                    );
                    assert!(
                        Object::read_param_element(&context, usize::MAX, 0, ParamAccess::Array)
                            .is_err()
                    );
                }
            });
            // SAFETY: The same live frame is used, but the binding lookup now fails.
            with_element_object_override(None, || unsafe {
                assert!(Object::read_param_element(&context, 4, 0, ParamAccess::Array).is_err());
                assert!(
                    Option::<Weak>::read_param_element(&context, 4, 0, ParamAccess::MapValue)
                        .is_err()
                );
                assert!(
                    SubclassOf::<()>::validate_empty_param_container(
                        &context,
                        4,
                        ParamAccess::MapKey,
                        false
                    )
                    .is_err()
                );
            });
        });
        assert_eq!(frame.element_queries.len(), 6);
        assert!(frame.queries.is_empty(), "reference Optionals use the typed binding directly");
        assert_eq!(frame.leaf_reads, 0);
    }

    unsafe extern "C" fn optional_object_no_write(
        _: *mut u8,
        _: *mut c_void,
        _: i32,
        _: u32,
        _: *mut u64,
    ) -> i32 {
        1
    }

    unsafe extern "C" fn optional_enum(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        out: *mut u64,
    ) -> i32 {
        // SAFETY: The fixture supplies a live frame and a writable out pointer.
        let frame = unsafe { &mut *params.cast::<OptionalReadFrame>() };
        frame.enum_queries.push(index);
        if let Some(raw) = frame.enum_raw {
            // Also allow mock hosts to send out-of-contract payloads.
            unsafe { out.write(raw as u64) };
        }
        frame.status
    }

    unsafe extern "C" fn optional_state(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        entry: i32,
        access: u32,
    ) -> i32 {
        // SAFETY: The fixture supplies an exclusive, live OptionalReadFrame.
        let frame = unsafe { &mut *params.cast::<OptionalReadFrame>() };
        frame.queries.push((index, entry, access));
        frame.status
    }

    unsafe extern "C" fn optional_zero_number(
        params: *mut u8,
        _: *mut c_void,
        _: i32,
        _: u32,
    ) -> f64 {
        // SAFETY: The fixture supplies an exclusive, live OptionalReadFrame.
        unsafe { (*params.cast::<OptionalReadFrame>()).leaf_reads += 1 };
        0.0
    }

    unsafe extern "C" fn optional_zero_element(
        params: *mut u8,
        _: *mut c_void,
        _: i32,
        _: i32,
        _: u32,
    ) -> u64 {
        // SAFETY: The fixture supplies an exclusive, live OptionalReadFrame.
        unsafe { (*params.cast::<OptionalReadFrame>()).leaf_reads += 1 };
        0
    }

    unsafe extern "C" fn optional_frame_read(
        params: *mut u8,
        function: *mut c_void,
        _: *mut u8,
        target: u32,
        param_index: i32,
        entry: i32,
        access: u32,
        kind: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if target != cell::FRAME_TARGET_PARAM || out.is_null() {
                return false;
            }
            match mode {
                cell::MODE_NUMBER => {
                    let value = optional_zero_number(params, function, param_index, kind);
                    (*out).number = value;
                    true
                }
                cell::MODE_BITS => {
                    let value = optional_zero_element(params, function, param_index, entry, kind);
                    (*out).bits = value;
                    let _ = access;
                    true
                }
                _ => false,
            }
        }
    }

    fn with_optional_read_frame<T>(
        status: i32,
        binding: Option<OptionalStateBinding>,
        run: impl FnOnce(sys::RsScriptCallContext) -> T,
    ) -> (T, OptionalReadFrame) {
        static REFLECTION: OnceLock<binds::ReflectionBinds> = OnceLock::new();
        static FUNCTION_TOKEN: u8 = 0;
        let reflection = REFLECTION.get_or_init(|| binds::ReflectionBinds {
            value_codec_frame_cell_read: Some(optional_frame_read),
            ..binds::ReflectionBinds::unused_for_test()
        });
        let mut frame = OptionalReadFrame {
            status,
            queries: Vec::new(),
            enum_queries: Vec::new(),
            enum_raw: None,
            scalar_queries: Vec::new(),
            scalar_bits: 0,
            element_queries: Vec::new(),
            element_bits: Some(0),
            leaf_reads: 0,
        };
        let context = sys::RsScriptCallContext {
            params: ptr::from_mut(&mut frame).cast(),
            param_offsets: ptr::null(),
            return_address: ptr::null_mut(),
            reserved: 0,
            function: ptr::from_ref(&FUNCTION_TOKEN).cast(),
        };
        let result = with_optional_state_override(binding, || {
            binds::delegate_test_support::with_reflection(reflection, || run(context))
        });
        (result, frame)
    }

    fn check_optional_scalar<T: std::fmt::Debug + PartialEq>(
        kind: u32,
        status: i32,
        bits: u64,
        read: impl FnOnce(*const sys::RsScriptCallContext, usize) -> RurealResult<Option<T>>,
        expected: RurealResult<Option<T>>,
    ) {
        let (result, frame) = with_optional_read_frame(status, Some(optional_state), |context| {
            // SAFETY: The fixture owns this live frame.
            unsafe { (*context.params.cast::<OptionalReadFrame>()).scalar_bits = bits };
            with_optional_scalar_override(Some(optional_scalar), || read(&context, 4))
        });
        assert_eq!(result, expected);
        assert_eq!(frame.scalar_queries, [(4, kind)]);
        assert!(frame.queries.is_empty());
        assert_eq!(frame.leaf_reads, 0);
    }

    #[test]
    fn checked_optional_scalar_reads_validate_status_and_payload() {
        let read_i32 = |context, index| unsafe { read_optional_i32_checked(context, index) };
        for (status, expected) in [
            (0, Ok(None)),
            (1, Ok(Some(0))),
            (-1, Err(RurealError::InvalidArgument)),
            (2, Err(RurealError::InvalidArgument)),
        ] {
            check_optional_scalar(sys::SCRIPT_TYPE_INT32, status, 0, read_i32, expected);
        }
        check_optional_scalar(
            sys::SCRIPT_TYPE_INT32,
            1,
            1_u64 << 32,
            read_i32,
            Err(RurealError::InvalidArgument),
        );
        check_optional_scalar(sys::SCRIPT_TYPE_INT32, 1, (-7_i64) as u64, read_i32, Ok(Some(-7)));
        let read_bool = |context, index| unsafe { read_optional_bool_checked(context, index) };
        check_optional_scalar(sys::SCRIPT_TYPE_BOOL, 1, 0, read_bool, Ok(Some(false)));
        check_optional_scalar(sys::SCRIPT_TYPE_BOOL, 1, 1, read_bool, Ok(Some(true)));
        check_optional_scalar(
            sys::SCRIPT_TYPE_BOOL,
            1,
            2,
            read_bool,
            Err(RurealError::InvalidArgument),
        );
    }

    #[test]
    fn checked_optional_scalar_float_reads_preserve_ieee_bits() {
        let read_f32 = |context, index| unsafe {
            read_optional_f32_checked(context, index).map(|value| value.map(f32::to_bits))
        };
        for bits in [0_u32, 0x8000_0000, 0x7f80_0000, 0x7f80_0001, 0x7fc1_2345] {
            check_optional_scalar(
                sys::SCRIPT_TYPE_FLOAT,
                1,
                u64::from(bits),
                read_f32,
                Ok(Some(bits)),
            );
        }
        let read_f64 = |context, index| unsafe {
            read_optional_f64_checked(context, index).map(|value| value.map(f64::to_bits))
        };
        for bits in [
            0_u64,
            0x8000_0000_0000_0000,
            0x7ff0_0000_0000_0000,
            0x7ff0_0000_0000_0001,
            0x7ff8_0123_4567_89ab,
        ] {
            check_optional_scalar(sys::SCRIPT_TYPE_DOUBLE, 1, bits, read_f64, Ok(Some(bits)));
        }
    }

    #[test]
    fn checked_optional_object_preserves_null_and_id_and_rejects_failure() {
        let id = 0x1234_5678_0000_002a;
        for kind in [
            sys::SCRIPT_TYPE_OBJECT,
            sys::SCRIPT_TYPE_CLASS,
            sys::SCRIPT_TYPE_INTERFACE,
            sys::SCRIPT_TYPE_WEAK_OBJECT,
            sys::SCRIPT_TYPE_LAZY_OBJECT,
        ] {
            for (status, payload, expected) in [
                (0, id, Ok(None)),
                (1, 0, Ok(Some(0))),
                (1, id, Ok(Some(id))),
                (-1, 0, Err(RurealError::InvalidArgument)),
                (2, 0, Err(RurealError::InvalidArgument)),
            ] {
                let (result, frame) =
                    with_optional_read_frame(status, Some(optional_state), |context| {
                        // The object and scalar keyed ABIs have the same signature.
                        unsafe {
                            (*context.params.cast::<OptionalReadFrame>()).scalar_bits = payload
                        };
                        with_optional_object_override(Some(optional_scalar), || unsafe {
                            read_optional_object_checked(&context, 4, kind)
                        })
                    });
                assert_eq!(result, expected);
                assert_eq!(frame.scalar_queries, [(4, kind)]);
                assert!(frame.queries.is_empty());
                assert_eq!(frame.leaf_reads, 0);
            }
        }
    }

    #[test]
    fn checked_optional_object_fails_closed_without_binding_frame_or_payload() {
        let kind = sys::SCRIPT_TYPE_OBJECT;
        let invalid = Err(RurealError::InvalidArgument);
        let (_, frame) = with_optional_read_frame(1, Some(optional_state), |mut context| {
            with_optional_object_override(None, || {
                assert_eq!(unsafe { read_optional_object_checked(&context, 4, kind) }, invalid);
            });
            with_optional_object_override(Some(optional_object_no_write), || {
                assert_eq!(unsafe { read_optional_object_checked(&context, 4, kind) }, invalid);
            });
            with_optional_object_override(Some(optional_scalar), || unsafe {
                assert_eq!(read_optional_object_checked(ptr::null(), 4, kind), invalid);
                assert_eq!(read_optional_object_checked(&context, usize::MAX, kind), invalid);
                let function = context.function;
                context.function = ptr::null();
                assert_eq!(read_optional_object_checked(&context, 4, kind), invalid);
                context.function = function;
                context.params = ptr::null_mut();
                assert_eq!(read_optional_object_checked(&context, 4, kind), invalid);
            });
        });
        assert!(frame.scalar_queries.is_empty());
        assert!(frame.queries.is_empty());
        assert_eq!(frame.leaf_reads, 0);
    }

    #[test]
    fn checked_optional_scalar_fails_closed_without_binding() {
        let (_, frame) = with_optional_read_frame(1, Some(optional_state), |context| {
            with_optional_scalar_override(None, || {
                assert_eq!(
                    unsafe { read_optional_i32_checked(&context, 0) },
                    Err(RurealError::InvalidArgument)
                );
                assert_eq!(unsafe { read_optional_i32(&context, 0) }, 0);
            });
        });
        assert!(frame.scalar_queries.is_empty());
        assert!(frame.queries.is_empty());
        assert_eq!(frame.leaf_reads, 1, "only the explicit legacy read hits the legacy binding");
    }

    #[test]
    fn checked_optional_enum_reads_exact_signed_payload_without_legacy_fallback() {
        let invalid = || Err(RurealError::InvalidArgument);
        for (status, raw, expected) in [
            (0, None, Ok(None)),
            (1, Some(0), Ok(Some(Mode::Off))),
            (1, Some(-7), Ok(Some(Mode::Negative))),
            (1, Some(i64::from(i32::MAX)), Ok(Some(Mode::Max))),
            (1, Some(37), invalid()),
            (1, Some(1_i64 << 32), invalid()), // Would truncate to Off.
            (1, Some(-(1_i64 << 32) - 7), invalid()), // Would truncate to Negative.
            (1, None, invalid()), // Success without writing Out must not decode as zero.
            (-1, None, invalid()),
            (2, Some(0), invalid()),
        ] {
            let (result, frame) =
                with_optional_read_frame(status, Some(optional_state), |context| {
                    // SAFETY: The fixture supplies a live frame for the checked and legacy paths.
                    unsafe { (*context.params.cast::<OptionalReadFrame>()).enum_raw = raw };
                    with_optional_enum_override(Some(optional_enum), || unsafe {
                        read_optional_enum::<Mode>(&context, 4)
                    })
                });
            assert_eq!(result, expected);
            assert_eq!(frame.enum_queries, [4]);
            assert!(frame.queries.is_empty());
            assert_eq!(frame.leaf_reads, 0);
        }
    }

    #[test]
    fn checked_optional_enum_fails_closed_on_missing_binding_and_invalid_context() {
        let invalid = Err(RurealError::InvalidArgument);
        let (_, frame) = with_optional_read_frame(1, Some(optional_state), |mut context| {
            // A valid frame and a legacy getter that returns zero must not save a missing binding.
            with_optional_enum_override(None, || {
                assert_eq!(unsafe { read_optional_enum::<Mode>(&context, 0) }, invalid);
            });
            with_optional_enum_override(Some(optional_enum), || unsafe {
                assert_eq!(read_optional_enum::<Mode>(ptr::null(), 0), invalid);
                assert_eq!(read_optional_enum::<Mode>(&context, i32::MAX as usize + 1), invalid);
                let params = context.params;
                context.params = ptr::null_mut();
                assert_eq!(read_optional_enum::<Mode>(&context, 0), invalid);
                context.params = params;
                context.function = ptr::null();
                assert_eq!(read_optional_enum::<Mode>(&context, 0), invalid);
            });
        });
        assert!(frame.enum_queries.is_empty());
        assert!(frame.queries.is_empty());
        assert_eq!(frame.leaf_reads, 0);
    }

    #[test]
    fn checked_optional_container_elements_distinguish_none_zero_and_invalid_state() {
        for (access, tag) in
            [(ParamAccess::Array, 0), (ParamAccess::MapValue, 2), (ParamAccess::Set, 3)]
        {
            for (status, expected) in [
                (0, Ok(None)),
                (1, Ok(Some(0))),
                (-1, Err(RurealError::InvalidArgument)),
                (2, Err(RurealError::InvalidArgument)),
            ] {
                let (result, frame) =
                    with_optional_read_frame(status, Some(optional_state), |context| {
                        with_scalar_schema(Some(scalar_schema), || {
                            with_element_bits_override(Some(element_bits), || {
                                // SAFETY: The fixture supplies live callbacks for a mock Optional i32 element.
                                unsafe { Option::<i32>::read_param_element(&context, 4, 2, access) }
                            })
                        })
                    });
                assert_eq!(result, expected);
                assert_eq!(frame.queries, [(4, 2, tag)]);
                if status == 1 {
                    assert_eq!(frame.element_queries, [(4, 2, sys::SCRIPT_TYPE_INT32, tag)]);
                } else {
                    assert!(frame.element_queries.is_empty());
                }
                assert_eq!(frame.leaf_reads, 0);
            }
        }
    }

    #[test]
    fn unset_scalar_and_text_entries_require_matching_schemas() {
        struct Restore(Option<Option<ElementTextSchemaBinding>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                ELEMENT_TEXT_SCHEMA_OVERRIDE.set(self.0);
            }
        }
        let _restore = Restore(ELEMENT_TEXT_SCHEMA_OVERRIDE.replace(Some(Some(text_schema))));
        let (_, frame) = with_optional_read_frame(0, Some(optional_state), |context| {
            // SAFETY: The fixture reports a live, unset Optional and provides only schema callbacks.
            with_scalar_schema(Some(scalar_schema), || unsafe {
                assert_eq!(
                    Option::<i32>::read_param_element(&context, 4, 2, ParamAccess::MapValue),
                    Ok(None)
                );
                assert!(
                    Option::<u32>::read_param_element(&context, 4, 2, ParamAccess::MapValue)
                        .is_err()
                );
                assert!(
                    Option::<Option<i32>>::read_param_element(
                        &context,
                        4,
                        2,
                        ParamAccess::MapValue
                    )
                    .is_err()
                );
            });
            // SAFETY: Same frame, with a missing binding or a different requested leaf kind.
            with_scalar_schema(None, || unsafe {
                assert!(
                    Option::<i32>::read_param_element(&context, 4, 2, ParamAccess::MapValue)
                        .is_err()
                );
            });
            // SAFETY: The unset payload must not be read; the text schema is checked separately.
            unsafe {
                assert_eq!(
                    Option::<String>::read_param_element(&context, 4, 2, ParamAccess::MapValue),
                    Ok(None)
                );
                assert!(
                    Option::<FName>::read_param_element(&context, 4, 2, ParamAccess::MapValue)
                        .is_err()
                );
                assert!(
                    Option::<FText>::read_param_element(&context, 4, 2, ParamAccess::MapValue)
                        .is_err()
                );
                ELEMENT_TEXT_SCHEMA_OVERRIDE.set(Some(None));
                assert!(
                    Option::<String>::read_param_element(&context, 4, 2, ParamAccess::MapValue)
                        .is_err()
                );
            }
        });
        assert!(frame.element_queries.is_empty());
        assert_eq!(frame.leaf_reads, 0);
    }

    #[test]
    fn checked_scalar_container_reads_preserve_ieee_bits() {
        let (_, frame) = with_optional_read_frame(1, Some(optional_state), |context| {
            with_element_bits_override(Some(element_bits), || {
                // SAFETY: The fixture supplies a live frame and writable mock payload.
                unsafe {
                    let fixture = context.params.cast::<OptionalReadFrame>();
                    for bits in [0_u32, 0x8000_0000, 0x7fc0_0042] {
                        (*fixture).element_bits = Some(u64::from(bits));
                        let read = f32::read_param_element(&context, 4, 2, ParamAccess::MapKey);
                        assert_eq!(read.map(f32::to_bits), Ok(bits));
                    }
                    for bits in [0_u64, 0x8000_0000_0000_0000, 0x7ff8_0000_0000_0042] {
                        (*fixture).element_bits = Some(bits);
                        let read = Option::<f64>::read_param_element(
                            &context,
                            4,
                            2,
                            ParamAccess::MapValue,
                        );
                        assert_eq!(read.map(|value| value.map(f64::to_bits)), Ok(Some(bits)));
                    }
                }
            });
        });
        assert_eq!(frame.queries, [(4, 2, 2); 3]);
        assert_eq!(&frame.element_queries[..3], &[(4, 2, sys::SCRIPT_TYPE_FLOAT, 1); 3]);
        assert_eq!(&frame.element_queries[3..], &[(4, 2, sys::SCRIPT_TYPE_DOUBLE, 2); 3]);
        assert_eq!(frame.leaf_reads, 0);
    }

    #[test]
    fn checked_scalar_container_reads_fail_closed_on_rejection_or_missing_binding() {
        for binding in [Some(element_bits as ElementBitsBinding), None] {
            let (_, frame) = with_optional_read_frame(1, Some(optional_state), |context| {
                with_element_bits_override(binding, || {
                    // SAFETY: The frame is live. The host rejects the requested payload type.
                    unsafe {
                        (*context.params.cast::<OptionalReadFrame>()).element_bits = None;
                        assert_eq!(
                            i32::read_param_element(&context, 4, 2, ParamAccess::Array),
                            Err(RurealError::InvalidArgument)
                        );
                        assert_eq!(
                            Option::<i32>::read_param_element(&context, 4, 2, ParamAccess::Set),
                            Err(RurealError::InvalidArgument)
                        );
                    }
                });
            });
            assert_eq!(frame.queries, [(4, 2, 3)]);
            if binding.is_some() {
                assert_eq!(
                    frame.element_queries,
                    [(4, 2, sys::SCRIPT_TYPE_INT32, 0), (4, 2, sys::SCRIPT_TYPE_INT32, 3)]
                );
            } else {
                assert!(frame.element_queries.is_empty());
            }
            assert_eq!(frame.leaf_reads, 0);
        }
    }

    #[test]
    fn checked_optional_reads_reject_missing_binding_and_invalid_frames_or_indices() {
        let (_, frame) = with_optional_read_frame(0, None, |context| {
            // SAFETY: The frame is live; the checked binding is deliberately absent.
            unsafe {
                assert_eq!(
                    Option::<i32>::read_param_element(&context, 0, 0, ParamAccess::Array),
                    Err(RurealError::InvalidArgument),
                );
            }
        });
        assert!(frame.queries.is_empty());
        assert_eq!(frame.leaf_reads, 0);

        let (_, frame) = with_optional_read_frame(0, Some(optional_state), |mut context| {
            // SAFETY: The only non-null context pointer is to this live fixture; malformed
            // arguments must be rejected before reaching the callbacks.
            unsafe {
                let invalid = Err(RurealError::InvalidArgument);
                assert_eq!(is_param_optional_set_checked(ptr::null(), 0), invalid);
                assert_eq!(is_param_optional_set_checked(&context, i32::MAX as usize + 1), invalid);
                for (index, entry, access) in [
                    (i32::MAX as usize + 1, 0, ParamAccess::Array),
                    (0, -1, ParamAccess::Array),
                    (0, 0, ParamAccess::MapKey),
                ] {
                    assert_eq!(
                        Option::<i32>::read_param_element(&context, index, entry, access),
                        Err(RurealError::InvalidArgument),
                    );
                }
                let params = context.params;
                context.params = ptr::null_mut();
                assert_eq!(is_param_optional_set_checked(&context, 0), invalid);
                context.params = params;
                context.function = ptr::null();
                assert_eq!(is_param_optional_set_checked(&context, 0), invalid);
            }
        });
        assert!(frame.queries.is_empty());
        assert_eq!(frame.leaf_reads, 0);
    }

    #[test]
    fn checked_container_enum_read_distinguishes_zero_failure_and_unknown() {
        for (access, tag) in [
            (ParamAccess::Array, 0),
            (ParamAccess::MapKey, 1),
            (ParamAccess::MapValue, 2),
            (ParamAccess::Set, 3),
        ] {
            for (read_ok, raw, expected) in [
                (true, 0, Ok(Mode::Off)),
                (true, -7, Ok(Mode::Negative)),
                (false, 0, Err(RurealError::InvalidArgument)),
                (true, 37, Err(RurealError::InvalidArgument)),
                (true, 1_i64 << 32, Err(RurealError::InvalidArgument)),
            ] {
                let decoded =
                    read_param_enum_with(4, 2, access, |index, entry, kind, access, bits| {
                        assert_eq!(
                            (index, entry, kind, access),
                            (4, 2, sys::SCRIPT_TYPE_ENUM, tag)
                        );
                        if read_ok {
                            *bits = raw as u64;
                        }
                        read_ok
                    });
                assert_eq!(decoded, expected);
            }
        }
    }

    #[test]
    fn checked_container_enum_read_rejects_invalid_indices_before_reading() {
        for (index, entry) in [(i32::MAX as usize + 1, 0), (0, -1)] {
            assert_eq!(
                read_param_enum_with::<Mode>(index, entry, ParamAccess::Array, |_, _, _, _, _| {
                    panic!("invalid index reached the host read")
                }),
                Err(RurealError::InvalidArgument),
            );
        }
    }

    type EnumParamBinding = unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut u64) -> bool;
    type SetParamEnumBinding = unsafe extern "C" fn(*mut u8, *mut c_void, i32, u64) -> bool;
    type SetReturnEnumBinding = unsafe extern "C" fn(*mut u8, *mut c_void, u64) -> bool;

    thread_local! {
        static ENUM_PARAM_OVERRIDE: Cell<Option<Option<EnumParamBinding>>> = const { Cell::new(None) };
        static SET_PARAM_ENUM_OVERRIDE: Cell<Option<Option<SetParamEnumBinding>>> =
            const { Cell::new(None) };
        static SET_RETURN_ENUM_OVERRIDE: Cell<Option<Option<SetReturnEnumBinding>>> =
            const { Cell::new(None) };
    }

    pub(super) fn enum_param_override() -> Option<Option<EnumParamBinding>> {
        ENUM_PARAM_OVERRIDE.get()
    }

    pub(super) fn set_param_enum_override() -> Option<Option<SetParamEnumBinding>> {
        SET_PARAM_ENUM_OVERRIDE.get()
    }

    pub(super) fn set_return_enum_override() -> Option<Option<SetReturnEnumBinding>> {
        SET_RETURN_ENUM_OVERRIDE.get()
    }

    struct EnumFrame {
        value: u64,
        allow_read: bool,
        allow_write: bool,
        read_queries: Vec<i32>,
        write_queries: Vec<(i32, u64)>,
        return_queries: Vec<u64>,
    }

    unsafe extern "C" fn enum_read(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        out: *mut u64,
    ) -> bool {
        // SAFETY: The fixture supplies a live frame and a writable output pointer.
        let frame = unsafe { &mut *params.cast::<EnumFrame>() };
        frame.read_queries.push(index);
        if frame.allow_read {
            // SAFETY: The host contract requires a non-null output for a successful read.
            unsafe { out.write(frame.value) };
            true
        } else {
            false
        }
    }

    unsafe extern "C" fn enum_write(
        params: *mut u8,
        _: *mut c_void,
        index: i32,
        value: u64,
    ) -> bool {
        // SAFETY: The fixture supplies a live frame.
        let frame = unsafe { &mut *params.cast::<EnumFrame>() };
        frame.write_queries.push((index, value));
        frame.allow_write
    }

    unsafe extern "C" fn enum_return(_: *mut u8, function: *mut c_void, value: u64) -> bool {
        // SAFETY: The fixture points `function` at the live frame for this mock only.
        let frame = unsafe { &mut *function.cast::<EnumFrame>() };
        frame.return_queries.push(value);
        frame.allow_write
    }

    fn with_enum_overrides<T>(
        read: Option<EnumParamBinding>,
        write: Option<SetParamEnumBinding>,
        write_return: Option<SetReturnEnumBinding>,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Restore(
            Option<Option<EnumParamBinding>>,
            Option<Option<SetParamEnumBinding>>,
            Option<Option<SetReturnEnumBinding>>,
        );
        impl Drop for Restore {
            fn drop(&mut self) {
                ENUM_PARAM_OVERRIDE.set(self.0);
                SET_PARAM_ENUM_OVERRIDE.set(self.1);
                SET_RETURN_ENUM_OVERRIDE.set(self.2);
            }
        }
        let _restore = Restore(
            ENUM_PARAM_OVERRIDE.replace(Some(read)),
            SET_PARAM_ENUM_OVERRIDE.replace(Some(write)),
            SET_RETURN_ENUM_OVERRIDE.replace(Some(write_return)),
        );
        run()
    }

    #[test]
    fn checked_enum_parameters_use_reflected_slot_width_and_fail_closed() {
        let run = |frame: &mut EnumFrame, index: usize| {
            let frame_ptr: *mut EnumFrame = frame;
            let context = sys::RsScriptCallContext {
                params: frame_ptr.cast(),
                param_offsets: ptr::null(),
                return_address: frame_ptr.cast(),
                reserved: 0,
                function: frame_ptr.cast(),
            };
            // SAFETY: The fixture owns a live frame and the mock callbacks are synchronous.
            unsafe {
                (
                    read_enum_discriminant(&context, index),
                    write_param_enum(&context, index, -7),
                    write_return_enum(&context, 9),
                )
            }
        };

        with_enum_overrides(Some(enum_read), Some(enum_write), Some(enum_return), || {
            let mut frame = EnumFrame {
                value: 255,
                allow_read: true,
                allow_write: true,
                read_queries: Vec::new(),
                write_queries: Vec::new(),
                return_queries: Vec::new(),
            };
            assert_eq!(run(&mut frame, 3), (Some(255), true, true));
            assert_eq!(frame.read_queries, [3]);
            assert_eq!(frame.write_queries, [(3, (-7i64) as u64)]);
            assert_eq!(frame.return_queries, [9]);

            frame.value = (-7i64) as u64;
            let frame_ptr: *mut EnumFrame = &mut frame;
            let context = sys::RsScriptCallContext {
                params: frame_ptr.cast(),
                param_offsets: ptr::null(),
                return_address: frame_ptr.cast(),
                reserved: 0,
                function: frame_ptr.cast(),
            };
            // SAFETY: The fixture owns this live frame.
            assert_eq!(unsafe { read_enum_discriminant(&context, 0) }, Some(-7));

            frame.allow_read = false;
            frame.allow_write = false;
            assert_eq!(run(&mut frame, 1), (None, false, false));
            assert_eq!(unsafe { read_enum_discriminant(ptr::null(), 0) }, None);
            assert_eq!(unsafe { read_enum_discriminant(&context, usize::MAX) }, None);
            assert!(!unsafe { write_param_enum(ptr::null(), 0, 1) });
            assert!(!unsafe { write_return_enum(ptr::null(), 1) });
        });

        with_enum_overrides(None, None, None, || {
            let mut frame = EnumFrame {
                value: 1,
                allow_read: true,
                allow_write: true,
                read_queries: Vec::new(),
                write_queries: Vec::new(),
                return_queries: Vec::new(),
            };
            assert_eq!(run(&mut frame, 0), (None, false, false));
            assert!(frame.read_queries.is_empty());
            assert!(frame.write_queries.is_empty());
            assert!(frame.return_queries.is_empty());
        });
    }
}
