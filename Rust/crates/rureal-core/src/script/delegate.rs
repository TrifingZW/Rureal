//! Blueprint 多播委派属性的广播。

use std::ffi::{CString, c_char, c_void};
use std::mem::size_of;

use crate::binds::{self, OwnedSlotKind};
use crate::engine::{CallBuffer, ObjectPtr};
use rureal_sys::{PARAM_DIRECTION_INOUT, PARAM_DIRECTION_OUT};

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
    /// 带完整反射路径与类槽标记的对象；写入前由宿主校验。
    ObjectChecked(u64, &'a str, bool),
    /// 带完整反射路径的接口引用；写入前由宿主校验。
    InterfaceChecked(u64, &'a str),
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

/// 单播委派执行后的返回槽视图。
///
/// [`Frame::return_container`] 返回借用调用帧的解码器，而不是拥有式容器。
/// 可以在释放帧之前读取长度，并在释放后使用这个长度值：
///
/// ```no_run
/// use rureal_core::script::delegate::Frame;
///
/// fn array_len(mut frame: Frame, kinds: (u32, u32, u32)) -> Option<i32> {
///     let decoder = frame.return_container(kinds)?;
///     let len = decoder.return_array_length();
///     drop(frame);
///     Some(len)
/// }
/// ```
///
/// 如果释放帧后仍使用解码器，借用检查会拒绝这段代码：
///
/// ```compile_fail
/// use rureal_core::script::delegate::Frame;
///
/// fn array_len(mut frame: Frame, kinds: (u32, u32, u32)) -> Option<i32> {
///     let decoder = frame.return_container(kinds)?;
///     drop(frame);
///     let len = decoder.return_array_length();
///     Some(len)
/// }
/// ```
pub struct Frame {
    call: CallBuffer,
    function: *mut core::ffi::c_void,
    return_offset: i32,
    parms_size: i32,
}

impl Frame {
    /// 读取 `int32` 返回值。
    pub fn return_i32(&self) -> Option<i32> {
        if self.return_offset < 0 {
            return None;
        }
        self.call.read_i32(self.return_offset)
    }

    /// 读取 `float` 返回值。
    pub fn return_f32(&self) -> Option<f32> {
        if self.return_offset < 0 {
            return None;
        }
        self.call.read_f32(self.return_offset)
    }

    /// 读取 `double` 返回值。
    pub fn return_f64(&self) -> Option<f64> {
        if self.return_offset < 0 {
            return None;
        }
        self.call.read_f64(self.return_offset)
    }

    /// 读取 `bool` 返回值。
    pub fn return_bool(&self) -> Option<bool> {
        if self.return_offset < 0 {
            return None;
        }
        self.call.read_bool(self.return_offset)
    }

    /// 读取 `uint8` 返回值。
    pub fn return_u8(&self) -> Option<u8> {
        if self.return_offset < 0 {
            return None;
        }
        self.call.read_u8(self.return_offset)
    }

    /// 读取第 `index` 个纯出参的接口值。
    pub fn out_interface(&self, index: i32) -> Option<ObjectPtr> {
        self.call.read_interface(self.output_offset(index)?)
    }

    /// 读取第 `index` 个纯出参的对象值。
    pub fn out_object(&self, index: i32) -> Option<ObjectPtr> {
        self.call.read_object(self.output_offset(index)?)
    }

    /// Read a callback-produced object identity against the generated declaration.
    #[doc(hidden)]
    pub fn out_reference(&self, index: i32, slot: SlotType) -> Option<ObjectPtr> {
        let (kind, path) = match slot {
            SlotType::Object(path) => (rureal_sys::SCRIPT_TYPE_OBJECT, path),
            SlotType::Class(path) => (rureal_sys::SCRIPT_TYPE_CLASS, path),
            SlotType::Interface(path) => (rureal_sys::SCRIPT_TYPE_INTERFACE, path),
            _ => return None,
        };
        self.call.read_frame_reference(self.output_offset(index)?, kind, path)
    }

    /// 读取字符串返回值。
    pub fn return_string(&self) -> Option<String> {
        if self.return_offset < 0 {
            return None;
        }
        self.call.read_string(self.return_offset)
    }

    fn output_offset(&self, index: i32) -> Option<i32> {
        if !self.call.is_current() || index < 0 {
            return None;
        }
        let reflection = binds::reflection()?;
        // SAFETY: 函数由本次委派帧持有；宿主在游戏线程解析参数偏移。
        let offset = unsafe { (reflection.get_param_offset_by_index)(self.function, index) };
        (offset >= 0).then_some(offset)
    }

    /// 读取第 `index` 个纯出参的 `int32` 值。
    pub fn out_i32(&self, index: i32) -> Option<i32> {
        self.call.read_i32(self.output_offset(index)?)
    }

    /// 读取第 `index` 个纯出参的 `float` 值。
    pub fn out_f32(&self, index: i32) -> Option<f32> {
        self.call.read_f32(self.output_offset(index)?)
    }

    /// 读取第 `index` 个纯出参的 `double` 值。
    pub fn out_f64(&self, index: i32) -> Option<f64> {
        self.call.read_f64(self.output_offset(index)?)
    }

    /// 读取第 `index` 个纯出参的 `bool` 值。
    pub fn out_bool(&self, index: i32) -> Option<bool> {
        self.call.read_bool(self.output_offset(index)?)
    }

    /// 读取第 `index` 个纯出参的 `uint8` 值。
    pub fn out_u8(&self, index: i32) -> Option<u8> {
        self.call.read_u8(self.output_offset(index)?)
    }

    /// 读取第 `index` 个纯出参的字符串值。
    pub fn out_string(&self, index: i32) -> Option<String> {
        self.call.read_string(self.output_offset(index)?)
    }

    /// Read a container at its reflected non-return parameter index.
    #[doc(hidden)]
    pub fn read_out_container<T>(
        &self,
        index: i32,
        kinds: (u32, u32, u32),
        read: impl FnOnce(&CallBuffer) -> Option<T>,
    ) -> Option<T> {
        if index < 0 || !self.call.container_matches(index, kinds) {
            return None;
        }
        let value = read(&self.call)?;
        self.call.is_current().then_some(value)
    }

    /// Borrow the return slot of the same signature used to allocate the frame.
    #[doc(hidden)]
    pub fn return_container(&mut self, kinds: (u32, u32, u32)) -> Option<ReturnContainer<'_>> {
        if !(0..self.parms_size).contains(&self.return_offset)
            || !self.call.container_matches(-1, kinds)
        {
            return None;
        }
        let offset = self.return_offset as usize;
        let params = self.call.raw_params()?;
        Some(ReturnContainer {
            call: &self.call,
            address: params.wrapping_add(offset),
            function: self.function,
        })
    }
}

/// Container decoder for the return slot of a live delegate frame.
#[doc(hidden)]
pub struct ReturnContainer<'a> {
    call: &'a CallBuffer,
    address: *mut u8,
    function: *mut c_void,
}

macro_rules! return_value {
    ($name:ident, $binding:ident, $ty:ty $(, $arg:ident: $arg_ty:ty)*) => {
        pub fn $name(&self $(, $arg: $arg_ty)*) -> $ty {
            if let Some(reflection) = binds::reflection().filter(|_| self.is_current()) {
                // SAFETY: The address and function come from the same live owned frame.
                unsafe { (reflection.$binding)(self.address, self.function $(, $arg)*) }
            } else {
                <$ty>::default()
            }
        }
    };
}

macro_rules! return_string {
    ($name:ident, $binding:ident $(, $arg:ident: $arg_ty:ty)*) => {
        pub fn $name(&self, entry: i32 $(, $arg: $arg_ty)*) -> Option<String> {
            let reflection = binds::reflection()?;
            self.read_string(|out, capacity| {
                // SAFETY: read_string checks liveness and supplies a valid output buffer.
                unsafe {
                    (reflection.$binding)(self.address, self.function, entry, out, capacity $(, $arg)*)
                }
            })
        }
    };
}

impl ReturnContainer<'_> {
    /// Reject stale frames before publishing decoded values, including empty ones.
    pub fn is_current(&self) -> bool {
        self.call.is_current()
    }

    return_value!(return_array_length, get_return_array_length, i32);
    return_value!(return_array_bits, get_return_array_bits, u64, entry: i32, kind: u32);
    return_value!(return_array_number, get_return_array_number, f64, entry: i32, kind: u32);
    return_string!(return_array_string, get_return_array_string);

    return_value!(return_map_length, get_return_map_length, i32);
    return_value!(return_map_bits, get_return_map_bits, u64, entry: i32, kind: u32, key: bool);
    return_value!(return_map_number, get_return_map_number, f64, entry: i32, kind: u32, key: bool);
    return_string!(return_map_string, get_return_map_string, key: bool);

    return_value!(return_set_length, get_return_set_length, i32);
    return_value!(return_set_element_bits, get_return_set_element_bits, u64, entry: i32, kind: u32);
    return_string!(return_set_element_string, get_return_set_element_string);

    fn read_string(&self, read: impl Fn(*mut c_char, i32) -> i32) -> Option<String> {
        if !self.is_current() {
            return None;
        }
        let capacity = read(std::ptr::null_mut(), 0).checked_add(1)?;
        if capacity <= 0 {
            return None;
        }
        let mut bytes = vec![0u8; capacity as usize];
        if !self.is_current() {
            return None;
        }
        let written = read(bytes.as_mut_ptr().cast(), capacity);
        if !(0..capacity).contains(&written) || !self.is_current() {
            return None;
        }
        bytes.truncate(written as usize);
        String::from_utf8(bytes).ok()
    }
}

/// 在 `object_id` 上广播具名多播委派。
///
/// 签名或属性缺失，或某个值无法写入参数缓冲区时返回 `false`。
pub fn broadcast(object_id: u64, delegate_name: &str, values: &[Value<'_>]) -> bool {
    let Some(indexed) = index_values(values) else {
        return false;
    };
    dispatch_indexed(object_id, delegate_name, &indexed, None, |_| Some(())).is_some()
}

/// 在 `object_id` 上执行具名单播委派，并返回可读取返回槽的帧。
pub fn execute(object_id: u64, delegate_name: &str, values: &[Value<'_>]) -> Option<Frame> {
    let indexed = index_values(values)?;
    execute_indexed(object_id, delegate_name, &indexed)
}

fn index_values<'a>(values: &[Value<'a>]) -> Option<Vec<(i32, Value<'a>)>> {
    values
        .iter()
        .enumerate()
        .map(|(index, value)| Some((i32::try_from(index).ok()?, *value)))
        .collect()
}

/// 在 `object_id` 上执行具名单播委派，并按反射参数索引写入输入。
pub fn execute_indexed(
    object_id: u64,
    delegate_name: &str,
    values: &[(i32, Value<'_>)],
) -> Option<Frame> {
    execute_with(object_id, delegate_name, values, |_| Some(()))
}

/// Like `execute_indexed`, with a writer for container inputs in the same UE-owned frame.
/// Dispatch is skipped if the writer fails. Input-only multicast and sparse delegates
/// may use this entry point and discard the returned frame.
#[doc(hidden)]
pub fn execute_with(
    object_id: u64,
    delegate_name: &str,
    values: &[(i32, Value<'_>)],
    write: impl FnOnce(ContainerInputs<'_>) -> Option<()>,
) -> Option<Frame> {
    execute_impl(object_id, delegate_name, values, None, write)
}

/// Supported slot shapes for generated delegate signatures.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum SlotType {
    I32,
    F32,
    F64,
    Bool,
    U8,
    String,
    Object(&'static str),
    Class(&'static str),
    Interface(&'static str),
    Container((u32, u32, u32)),
}

impl SlotType {
    fn matches(self, call: &CallBuffer, index: i32, offset: i32, read: bool, write: bool) -> bool {
        let (kind, width) = match self {
            Self::I32 => (OwnedSlotKind::I32, Some(size_of::<i32>())),
            Self::F32 => (OwnedSlotKind::F32, Some(size_of::<f32>())),
            Self::F64 => (OwnedSlotKind::F64, Some(size_of::<f64>())),
            Self::U8 => (OwnedSlotKind::U8, Some(size_of::<u8>())),
            Self::String => (OwnedSlotKind::String, None),
            Self::Bool => return call.bool_slot_accessible(offset, read, write),
            Self::Object(path) => {
                return call.reference_slot_matches(
                    offset,
                    OwnedSlotKind::Object,
                    path,
                    read,
                    write,
                );
            }
            Self::Class(path) => {
                return call.reference_slot_matches(
                    offset,
                    OwnedSlotKind::Class,
                    path,
                    read,
                    write,
                );
            }
            Self::Interface(path) => {
                return call.reference_slot_matches(
                    offset,
                    OwnedSlotKind::Interface,
                    path,
                    read,
                    write,
                );
            }
            Self::Container(kinds) => return call.container_matches(index, kinds),
        };
        call.checked_slot(offset, kind, width)
    }
}

/// Borrowed signature contract emitted by the delegate generator.
#[doc(hidden)]
pub struct CheckedSignature<'a> {
    names: &'a [&'a str],
    directions: &'a [u8],
    slots: &'a [Option<SlotType>],
    returns: Option<SlotType>,
}

impl<'a> CheckedSignature<'a> {
    /// Supply metadata in reflected parameter order. A `None` return means void.
    pub const fn new(
        names: &'a [&'a str],
        directions: &'a [u8],
        slots: &'a [Option<SlotType>],
        returns: Option<SlotType>,
    ) -> Self {
        Self {
            names,
            directions,
            slots,
            returns,
        }
    }
}

impl CheckedSignature<'_> {
    fn validate_slots(
        &self,
        call: &CallBuffer,
        offsets: &[i32],
        delegate_name: &str,
    ) -> Option<()> {
        if let Some(slot) = self.returns
            && !slot.matches(call, -1, call.described_return_offset(), true, false)
        {
            crate::log_warn(&format!(
                "delegate: return slot mismatch or unavailable codec for {delegate_name} (expected {slot:?})"
            ));
            return None;
        }

        for (index, &slot) in self.slots.iter().enumerate() {
            let Some(slot) = slot else {
                continue;
            };
            let (Some(&direction), Some(&offset), Some(&name)) =
                (self.directions.get(index), offsets.get(index), self.names.get(index))
            else {
                crate::log_warn(&format!(
                    "delegate: missing slot metadata at index {index} for {delegate_name}"
                ));
                return None;
            };
            let read = matches!(direction, PARAM_DIRECTION_OUT | PARAM_DIRECTION_INOUT);
            let write = direction != PARAM_DIRECTION_OUT;
            if !slot.matches(call, index as i32, offset, read, write) {
                crate::log_warn(&format!(
                    "delegate: parameter '{name}' (index {index}) slot mismatch or unavailable codec for {delegate_name} (expected {slot:?})"
                ));
                return None;
            }
        }
        Some(())
    }
}

/// Dispatch a generated delegate only after matching its reflected parameter
/// directions and supported slot shapes, including declared reference types.
/// Generators emit a slot expectation for every parameter.
#[doc(hidden)]
pub fn execute_checked(
    object_id: u64,
    delegate_name: &str,
    signature: &CheckedSignature<'_>,
    values: &[(i32, Value<'_>)],
    write: impl FnOnce(ContainerInputs<'_>) -> Option<()>,
) -> Option<Frame> {
    if signature.slots.len() != signature.names.len()
        || signature.directions.len() != signature.slots.len()
    {
        crate::log_error(&format!("delegate: incomplete slot expectations for {delegate_name}"));
        return None;
    }
    execute_impl(object_id, delegate_name, values, Some(signature), write)
}

fn execute_impl(
    object_id: u64,
    delegate_name: &str,
    values: &[(i32, Value<'_>)],
    signature: Option<&CheckedSignature<'_>>,
    write: impl FnOnce(ContainerInputs<'_>) -> Option<()>,
) -> Option<Frame> {
    let (call, function, parms_size) =
        dispatch_indexed(object_id, delegate_name, values, signature, write)?;
    let return_offset = if signature.is_some() {
        call.described_return_offset()
    } else {
        let reflection = binds::reflection()?;
        reflection.get_return_offset.map(|read| unsafe { read(function) }).unwrap_or(-1)
    };
    Some(Frame {
        call,
        function,
        return_offset,
        parms_size,
    })
}

/// Restricted writer for generated delegate arguments. The caller cannot replace
/// the frame or invoke a different signature while populating its arguments.
#[doc(hidden)]
pub struct ContainerInputs<'a>(&'a mut CallBuffer);

macro_rules! input_writer {
    ($name:ident($($arg:ident: $ty:ty),+)) => {
        pub fn $name(&mut self, $($arg: $ty),+) -> bool {
            self.0.$name($($arg),+)
        }
    };
}

impl ContainerInputs<'_> {
    input_writer!(resize_param_array(index: usize, length: i32));
    input_writer!(set_param_array_bits(index: usize, entry: i32, kind: u32, bits: u64));
    input_writer!(set_param_array_number(index: usize, entry: i32, kind: u32, value: f64));
    input_writer!(set_param_array_string(index: usize, entry: i32, value: &str));
    input_writer!(clear_param_map(index: usize));
    input_writer!(clear_param_set(index: usize));

    /// # Safety
    /// Any non-null string payload in `key` or `value` must point to readable,
    /// NUL-terminated UTF-8 that remains valid and unchanged until this call returns.
    pub unsafe fn add_param_map_value(
        &mut self,
        index: usize,
        key: &crate::script::ScriptValue,
        value: &crate::script::ScriptValue,
    ) -> bool {
        // SAFETY: The caller upholds CallBuffer's string payload contract.
        unsafe { self.0.add_param_map_value(index, key, value) }
    }

    /// # Safety
    /// Any non-null string payload in `value` must point to readable, NUL-terminated
    /// UTF-8 that remains valid and unchanged until this call returns.
    pub unsafe fn add_param_set_value(
        &mut self,
        index: usize,
        value: &crate::script::ScriptValue,
    ) -> bool {
        // SAFETY: The caller upholds CallBuffer's string payload contract.
        unsafe { self.0.add_param_set_value(index, value) }
    }
}

fn dispatch_indexed(
    object_id: u64,
    delegate_name: &str,
    values: &[(i32, Value<'_>)],
    signature: Option<&CheckedSignature<'_>>,
    write: impl FnOnce(ContainerInputs<'_>) -> Option<()>,
) -> Option<(CallBuffer, *mut c_void, i32)> {
    let reflection = binds::reflection()?;
    // SAFETY: The predicate takes no arguments. Check it before resolving a
    // signature: CallBuffer's own thread check runs after these host lookups.
    if !unsafe { (reflection.is_game_thread)() } {
        return None;
    }
    let name = CString::new(delegate_name).ok()?;

    // SAFETY: 名称以 NUL 结尾，且能解析出该属性的签名。
    let function = unsafe { (reflection.find_delegate)(object_id, name.as_ptr()) };
    if function.is_null() {
        crate::log_error(&format!("delegate: signature not registered: {delegate_name}"));
        return None;
    }

    // SAFETY: 函数指针由宿主解析。
    let parms_size = unsafe { (reflection.get_parms_size)(function) };
    // SAFETY: the host resolved this signature and its parameter size.
    let call = unsafe {
        match signature {
            Some(signature) => CallBuffer::for_indexed_signature(
                function,
                parms_size,
                signature.names,
                signature.directions,
                signature.returns.is_some(),
            )
            .map(|(call, offsets)| (call, Some(offsets))),
            None => CallBuffer::for_function(function, parms_size).map(|call| (call, None)),
        }
    };
    let Some((mut call, offsets)) = call else {
        crate::log_error(&format!(
            "delegate: rejected signature layout or buffer for {delegate_name}"
        ));
        return None;
    };
    if let (Some(signature), Some(offsets)) = (signature, offsets.as_ref()) {
        signature.validate_slots(&call, offsets, delegate_name)?;
    }

    for (index, value) in values {
        let offset = if let Some(offsets) = &offsets {
            offsets.get(*index as usize).copied().unwrap_or(-1)
        } else {
            // SAFETY: 该签名在模块生命周期内由宿主持有。
            unsafe { (reflection.get_param_offset_by_index)(function, *index) }
        };
        if offset < 0 {
            crate::log_error(&format!("delegate: parameter {index} not found on {delegate_name}"));
            return None;
        }

        let written = match *value {
            Value::I32(value) => call.write_i32(offset, value),
            Value::F32(value) => call.write_f32(offset, value),
            Value::F64(value) => call.write_f64(offset, value),
            Value::Bool(value) => call.write_bool(offset, value),
            Value::U8(value) => call.write_u8(offset, value),
            Value::Str(value) => call.set_string(offset, value),
            Value::Object(value) => call.write_object(offset, ObjectPtr::from_id(value)),
            Value::ObjectChecked(value, path, is_class) => {
                call.write_object_checked(offset, ObjectPtr::from_id(value), path, is_class)
            }
            Value::InterfaceChecked(value, path) => {
                call.write_interface_checked(offset, ObjectPtr::from_id(value), path)
            }
        };

        if !written {
            crate::log_error(&format!(
                "delegate: failed to write parameter {index} for {delegate_name}"
            ));
            return None;
        }
    }

    if write(ContainerInputs(&mut call)).is_none() {
        crate::log_error(&format!(
            "delegate: failed to write container inputs for {delegate_name}"
        ));
        return None;
    }

    let params = call.raw_params()?;
    // SAFETY: raw_params validated the token immediately before dispatch. The
    // host pins the registered frame during callbacks.
    let dispatched = unsafe { (reflection.broadcast_delegate)(object_id, name.as_ptr(), params) };
    (dispatched && call.is_current()).then_some((call, function, parms_size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::binds::{OwnedCallFrameBinds, delegate_test_support};
    use core::{
        cell::RefCell,
        ffi::{CStr, c_char},
        ptr,
    };
    use rureal_sys::{SCRIPT_TYPE_INT32, SCRIPT_TYPE_MAP, SCRIPT_TYPE_STRING};
    use std::sync::LazyLock;

    const OBJECT_ID: u64 = 7;
    const FRAME_ID: u64 = 9;
    const SIZE: i32 = 16;
    const ALIGNMENT: i32 = 8;
    const RETURN_OFFSET: i32 = 8;
    const MAP: SlotType =
        SlotType::Container((SCRIPT_TYPE_MAP, SCRIPT_TYPE_INT32, SCRIPT_TYPE_STRING));

    #[derive(Default)]
    struct MockHost {
        // Opaque, aligned storage. Map types come from the mock's slot metadata.
        frame: Option<Box<[u64; 2]>>,
        allocations: usize,
        releases: usize,
        checked_indices: Vec<i32>,
        dispatches: usize,
        signature_lookups: usize,
        off_game_thread: bool,
    }

    impl MockHost {
        fn owns(&self, params: *const c_void) -> bool {
            self.frame.as_ref().is_some_and(|frame| frame.as_ptr().cast::<c_void>() == params)
        }
    }

    thread_local! {
        static HOST: RefCell<MockHost> = RefCell::new(MockHost::default());
    }

    fn signature() -> *mut c_void {
        // Opaque identity only; no callback dereferences the function pointer.
        ptr::dangling_mut::<u8>().cast()
    }

    unsafe extern "C" fn find_delegate(id: u64, name: *const c_char) -> *mut c_void {
        HOST.with_borrow_mut(|host| host.signature_lookups += 1);
        if id == OBJECT_ID && unsafe { CStr::from_ptr(name) } == c"MapQuery" {
            signature()
        } else {
            ptr::null_mut()
        }
    }

    unsafe extern "C" fn parms_size(function: *mut c_void) -> i32 {
        if function == signature() {
            SIZE
        } else {
            -1
        }
    }

    unsafe extern "C" fn game_thread() -> bool {
        HOST.with_borrow(|host| !host.off_game_thread)
    }

    unsafe extern "C" fn generation() -> u64 {
        1
    }

    unsafe extern "C" fn param_flags(function: *mut c_void, name: *const c_char) -> u32 {
        if function == signature() && unsafe { CStr::from_ptr(name) } == c"Out" {
            16 | 1 // Found | OutParm
        } else {
            0
        }
    }

    unsafe extern "C" fn indexed_offset(function: *mut c_void, index: i32) -> i32 {
        if function == signature() && index == 0 {
            0
        } else {
            -1
        }
    }

    unsafe extern "C" fn describe(
        function: *const c_void,
        names: *const *const c_char,
        count: i32,
        out: *mut i32,
    ) -> i32 {
        if function != signature().cast_const() || count != 1 {
            return -1;
        }
        // SAFETY: The named frame protocol supplies one C string and four output words.
        if unsafe { CStr::from_ptr(*names) } != c"Out" {
            return -1;
        }
        unsafe { out.cast::<[i32; 4]>().write([SIZE, ALIGNMENT, RETURN_OFFSET, 0]) };
        0
    }

    unsafe extern "C" fn create(
        function: *const c_void,
        size: i32,
        alignment: i32,
        id: *mut u64,
    ) -> *mut c_void {
        HOST.with_borrow_mut(|host| {
            if function != signature().cast_const()
                || size != SIZE
                || alignment != ALIGNMENT
                || host.frame.is_some()
            {
                return ptr::null_mut();
            }
            let params = host.frame.insert(Box::new([0u64; 2])).as_mut_ptr().cast();
            host.allocations += 1;
            // SAFETY: The owned frame protocol supplies a writable token pointer.
            unsafe { id.write(FRAME_ID) };
            params
        })
    }

    unsafe extern "C" fn release(id: u64) {
        HOST.with_borrow_mut(|host| {
            if id == FRAME_ID && host.frame.take().is_some() {
                host.releases += 1;
            }
        });
    }

    unsafe extern "C" fn live(id: u64, params: *const c_void, function: *const c_void) -> i32 {
        if id == FRAME_ID
            && function == signature().cast_const()
            && HOST.with_borrow(|host| host.owns(params))
        {
            1
        } else {
            -5
        }
    }

    unsafe extern "C" fn slot_width(_: u64, _: *const c_void, _: i32, _: i32) -> i32 {
        0 // The fixture has no scalar slots.
    }

    unsafe extern "C" fn container_match(
        id: u64,
        params: *const c_void,
        index: i32,
        kind: i32,
        key: i32,
        value: i32,
    ) -> i32 {
        HOST.with_borrow_mut(|host| {
            host.checked_indices.push(index);
            i32::from(
                id == FRAME_ID
                    && host.owns(params)
                    && matches!(index, -1 | 0)
                    && (kind as u32, key as u32, value as u32)
                        == (SCRIPT_TYPE_MAP, SCRIPT_TYPE_INT32, SCRIPT_TYPE_STRING),
            )
        })
    }

    unsafe extern "C" fn broadcast(id: u64, name: *const c_char, params: *mut u8) -> bool {
        HOST.with_borrow_mut(|host| {
            host.dispatches += 1;
            id == OBJECT_ID
                && unsafe { CStr::from_ptr(name) } == c"MapQuery"
                && host.owns(params.cast())
        })
    }

    #[test]
    fn checked_map_delegate_preflight_rejects_before_dispatch() {
        use delegate_test_support::{DelegateTestBinds, with_bindings};

        static BINDS: LazyLock<DelegateTestBinds> = LazyLock::new(|| {
            let mut reflection = binds::ReflectionBinds::unused_for_test();
            reflection.find_delegate = find_delegate;
            reflection.get_parms_size = parms_size;
            reflection.is_game_thread = game_thread;
            reflection.get_reflection_generation = generation;
            reflection.get_param_flags = Some(param_flags);
            reflection.get_param_offset_by_index = indexed_offset;
            reflection.broadcast_delegate = broadcast;
            DelegateTestBinds {
                reflection,
                describe,
                owned: OwnedCallFrameBinds {
                    create,
                    release,
                    live,
                    slot_width,
                },
                container_match,
            }
        });

        let wrong_key =
            SlotType::Container((SCRIPT_TYPE_MAP, SCRIPT_TYPE_STRING, SCRIPT_TYPE_STRING));
        let wrong_value =
            SlotType::Container((SCRIPT_TYPE_MAP, SCRIPT_TYPE_INT32, SCRIPT_TYPE_INT32));
        let cases: [(_, _, _, &[i32], _); 4] = [
            ("unexpected return", MAP, None, &[], false),
            ("wrong return value type", MAP, Some(wrong_value), &[-1], false),
            ("wrong pure-out key type", wrong_key, Some(MAP), &[-1, 0], false),
            ("matching map signature", MAP, Some(MAP), &[-1, 0], true),
        ];

        with_bindings(&BINDS, || {
            for (label, out, returns, checked_indices, dispatched) in cases {
                let mut writes = 0;
                let result = execute_checked(
                    OBJECT_ID,
                    "MapQuery",
                    &CheckedSignature::new(&["Out"], &[PARAM_DIRECTION_OUT], &[Some(out)], returns),
                    &[],
                    |_| {
                        writes += 1;
                        Some(())
                    },
                );
                assert_eq!(result.is_some(), dispatched, "{label}: checked entry result");
                if let Some(frame) = &result {
                    assert_eq!(frame.return_offset, RETURN_OFFSET, "{label}: described return");
                }
                drop(result);

                let host = HOST.with_borrow_mut(std::mem::take);
                let frame_count = returns.is_some() as usize;
                assert_eq!(host.signature_lookups, 1, "{label}: signature lookups");
                assert_eq!(host.allocations, frame_count, "{label}: frame allocations");
                assert_eq!(host.releases, frame_count, "{label}: frame releases");
                assert_eq!(
                    host.checked_indices.as_slice(),
                    checked_indices,
                    "{label}: checked slots"
                );
                assert_eq!(writes, dispatched as usize, "{label}: input writer calls");
                assert_eq!(host.dispatches, dispatched as usize, "{label}: dispatch calls");
            }

            // The writer can reenter the host. Retire the frame without changing
            // the fixture's generation and ensure the legacy entry is not called.
            let result = execute_checked(
                OBJECT_ID,
                "MapQuery",
                &CheckedSignature::new(&["Out"], &[PARAM_DIRECTION_OUT], &[Some(MAP)], Some(MAP)),
                &[],
                |_| {
                    unsafe { release(FRAME_ID) };
                    Some(())
                },
            );
            assert!(result.is_none());
            let host = HOST.with_borrow_mut(std::mem::take);
            assert_eq!((host.allocations, host.releases, host.dispatches), (1, 1, 0));

            HOST.with_borrow_mut(|host| host.off_game_thread = true);
            let mut writes = 0;
            let result = execute_checked(
                OBJECT_ID,
                "MapQuery",
                &CheckedSignature::new(&["Out"], &[PARAM_DIRECTION_OUT], &[Some(MAP)], Some(MAP)),
                &[],
                |_| {
                    writes += 1;
                    Some(())
                },
            );
            assert!(result.is_none());
            assert_eq!(writes, 0);
            let host = HOST.with_borrow_mut(std::mem::take);
            assert_eq!(host.signature_lookups, 0);
            assert_eq!(host.allocations, 0);
            assert_eq!(host.dispatches, 0);
        });
    }

    #[test]
    fn checked_signature_rejects_incomplete_slot_expectations_before_lookup() {
        use delegate_test_support::{DelegateTestBinds, with_bindings};

        static BINDS: LazyLock<DelegateTestBinds> = LazyLock::new(|| {
            let mut reflection = binds::ReflectionBinds::unused_for_test();
            reflection.find_delegate = find_delegate;
            reflection.get_parms_size = parms_size;
            reflection.is_game_thread = game_thread;
            reflection.get_reflection_generation = generation;
            reflection.get_param_flags = Some(param_flags);
            reflection.get_param_offset_by_index = indexed_offset;
            reflection.broadcast_delegate = broadcast;
            DelegateTestBinds {
                reflection,
                describe,
                owned: OwnedCallFrameBinds {
                    create,
                    release,
                    live,
                    slot_width,
                },
                container_match,
            }
        });

        with_bindings(&BINDS, || {
            type SlotCase<'a> = (&'a str, &'a [&'a str], &'a [Option<SlotType>]);
            let cases: [SlotCase; 3] = [
                ("no slots for one name", &["Out"], &[]),
                ("more slots than names", &["Out"], &[Some(MAP), Some(MAP)]),
                ("more names than slots", &["Out", "Other"], &[Some(MAP)]),
            ];
            for (label, names, slots) in cases {
                let mut writes = 0;
                let result = execute_checked(
                    OBJECT_ID,
                    "MapQuery",
                    &CheckedSignature::new(names, &[PARAM_DIRECTION_OUT], slots, None),
                    &[],
                    |_| {
                        writes += 1;
                        Some(())
                    },
                );
                assert!(result.is_none(), "{label}: incomplete signature must be rejected");
                assert_eq!(writes, 0, "{label}: no input writer calls");
                let host = HOST.with_borrow_mut(std::mem::take);
                assert_eq!(host.signature_lookups, 0, "{label}: no signature lookup");
                assert_eq!(host.allocations, 0, "{label}: no frame allocation");
                assert_eq!(host.dispatches, 0, "{label}: no dispatch");
            }
        });
    }
}
