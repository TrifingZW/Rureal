//! Generic reflection cell access routed through the `FRsValueCodec` primitives.
//!
//! The host resolves the reflected property or struct field and performs the
//! read/write with the generic value codec. Callers keep the existing typed
//! `ScriptError`/`bool` contracts around these low-level payload operations.

use core::ffi::c_char;

use rureal_sys as sys;

use crate::binds::ReflectionBinds;
use crate::error::ScriptResult;
use crate::script::codec::codec_failure;

pub(crate) const MODE_NUMBER: u32 = sys::VALUE_MODE_NUMBER as u32;
pub(crate) const MODE_BITS: u32 = sys::VALUE_MODE_BITS as u32;
pub(crate) const MODE_TEXT: u32 = sys::VALUE_MODE_TEXT as u32;
pub(crate) const MODE_OBJECT: u32 = sys::VALUE_MODE_OBJECT as u32;
pub(crate) const MODE_PRESENCE: u32 = sys::VALUE_MODE_PRESENCE as u32;

pub(crate) const FRAME_TARGET_PARAM: u32 = 0;
pub(crate) const FRAME_TARGET_RETURN: u32 = 1;
pub(crate) const FRAME_TARGET_PARAM_BY_OFFSET: u32 = 2;

pub(crate) const FRAME_ACCESS_ARRAY: u32 = 0;
pub(crate) const FRAME_ACCESS_MAP_KEY: u32 = 1;
pub(crate) const FRAME_ACCESS_MAP_VALUE: u32 = 2;
pub(crate) const FRAME_ACCESS_SET: u32 = 3;
pub(crate) const FRAME_ACCESS_TOP: u32 = 4;

pub(crate) const FRAME_MODE_OPTIONAL_BITS: u32 = 16;
pub(crate) const FRAME_MODE_OPTIONAL_SCALAR: u32 = 17;
pub(crate) const FRAME_MODE_OPTIONAL_ENUM: u32 = 18;
pub(crate) const FRAME_MODE_OPTIONAL_OBJECT: u32 = 19;
pub(crate) const FRAME_MODE_OPTIONAL_TEXT: u32 = 20;
pub(crate) const FRAME_MODE_ELEMENT_BITS_V1: u32 = 21;
pub(crate) const FRAME_MODE_EXACT_BITS: u32 = 22;
pub(crate) const FRAME_MODE_ELEMENT_OBJECT_PLAIN: u32 = 23;
pub(crate) const FRAME_MODE_ELEMENT_OBJECT_OPTIONAL: u32 = 24;
pub(crate) const FRAME_MODE_ELEMENT_TEXT: u32 = 25;
pub(crate) const FRAME_MODE_TOP_ENUM: u32 = 26;
pub(crate) const FRAME_MODE_PARAM_OFFSET: u32 = 27;
pub(crate) const FRAME_MODE_OPTIONAL_PRESENCE_UNCHECKED: u32 = 28;

pub(crate) const FRAME_CONTAINER_OP_LENGTH: u32 = 0;
pub(crate) const FRAME_CONTAINER_OP_RESIZE: u32 = 1;
pub(crate) const FRAME_CONTAINER_OP_CLEAR: u32 = 2;
pub(crate) const FRAME_CONTAINER_OP_ADD_MAP: u32 = 3;
pub(crate) const FRAME_CONTAINER_OP_ADD_SET: u32 = 4;

pub(crate) const FRAME_SCHEMA_SCALAR: u32 = 0;
pub(crate) const FRAME_SCHEMA_TEXT: u32 = 1;

pub(crate) const REFLECTION_CONTAINER_OP_LENGTH: u32 = 0;
pub(crate) const REFLECTION_CONTAINER_OP_RESIZE: u32 = 1;
pub(crate) const REFLECTION_CONTAINER_OP_CLEAR: u32 = 2;
pub(crate) const REFLECTION_CONTAINER_OP_ADD_MAP: u32 = 3;
pub(crate) const REFLECTION_CONTAINER_OP_ADD_SET: u32 = 4;

pub(crate) const DELEGATE_OP_FIND: u32 = 0;
pub(crate) const DELEGATE_OP_ADD: u32 = 1;
pub(crate) const DELEGATE_OP_REMOVE: u32 = 2;
pub(crate) const DELEGATE_OP_CONTAINS: u32 = 3;
pub(crate) const DELEGATE_OP_BROADCAST: u32 = 4;

pub(crate) const PATH_CONTAINER_OP_LENGTH: u32 = 0;
pub(crate) const PATH_CONTAINER_OP_CHECKED_STATE: u32 = 1;
pub(crate) const PATH_CONTAINER_OP_RESIZE: u32 = 2;
pub(crate) const PATH_CONTAINER_OP_CLEAR: u32 = 3;

pub(crate) const PATH_INSERT_OP_ADD_MAP_VALUE: u32 = 0;
pub(crate) const PATH_INSERT_OP_ADD_MAP_CONTAINER: u32 = 1;
pub(crate) const PATH_INSERT_OP_ADD_SET_VALUE: u32 = 2;

pub(crate) fn read_property(
    reflection: &ReflectionBinds,
    object_id: u64,
    name: *const c_char,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> (bool, sys::RsValuePayload) {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_property_read)(
            object_id,
            name,
            kind,
            mode,
            &mut payload,
            &mut error,
        )
    };
    (ok, payload)
}

pub(crate) fn write_property(
    reflection: &ReflectionBinds,
    object_id: u64,
    name: *const c_char,
    kind: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> bool {
    let mut error = sys::RsValueError::default();
    unsafe {
        (reflection.value_codec_reflection_property_write)(
            object_id, name, kind, mode, payload, &mut error,
        )
    }
}

pub(crate) fn read_struct_field(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_path: *const c_char,
    field_name: *const c_char,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> (bool, sys::RsValuePayload) {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_struct_read)(
            object_id,
            property_path,
            field_name,
            kind,
            mode,
            &mut payload,
            &mut error,
        )
    };
    (ok, payload)
}

pub(crate) fn write_struct_field(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_path: *const c_char,
    field_name: *const c_char,
    kind: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> bool {
    let mut error = sys::RsValueError::default();
    unsafe {
        (reflection.value_codec_reflection_struct_write)(
            object_id,
            property_path,
            field_name,
            kind,
            mode,
            payload,
            &mut error,
        )
    }
}

pub(crate) fn read_path(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    index: i32,
    kind: u32,
    side: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> (bool, sys::RsValuePayload) {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_path_read)(
            object_id,
            path,
            index,
            kind,
            side,
            mode,
            &mut payload,
            &mut error,
        )
    };
    (ok, payload)
}

pub(crate) fn write_path(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    index: i32,
    kind: u32,
    side: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> bool {
    let mut error = sys::RsValueError::default();
    unsafe {
        (reflection.value_codec_reflection_path_write)(
            object_id, path, index, kind, side, mode, payload, &mut error,
        )
    }
}

pub(crate) fn frame_read(
    reflection: &ReflectionBinds,
    params: *mut u8,
    function: *mut core::ffi::c_void,
    return_address: *mut u8,
    target: u32,
    param_index: i32,
    entry_index: i32,
    access: u32,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> (bool, sys::RsValuePayload) {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let Some(binding) = reflection.value_codec_frame_cell_read else {
        return (false, payload);
    };
    let ok = unsafe {
        (binding)(
            params,
            function,
            return_address,
            target,
            param_index,
            entry_index,
            access,
            kind,
            mode,
            &mut payload,
            &mut error,
        )
    };
    (ok, payload)
}

pub(crate) fn frame_write(
    reflection: &ReflectionBinds,
    params: *mut u8,
    function: *mut core::ffi::c_void,
    return_address: *mut u8,
    target: u32,
    param_index: i32,
    entry_index: i32,
    access: u32,
    kind: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> bool {
    let Some(binding) = reflection.value_codec_frame_cell_write else {
        return false;
    };
    let mut error = sys::RsValueError::default();
    unsafe {
        (binding)(
            params,
            function,
            return_address,
            target,
            param_index,
            entry_index,
            access,
            kind,
            mode,
            payload,
            &mut error,
        )
    }
}

pub(crate) fn frame_container_op(
    reflection: &ReflectionBinds,
    params: *mut u8,
    function: *mut core::ffi::c_void,
    return_address: *mut u8,
    target: u32,
    param_index: i32,
    op: u32,
    access: u32,
    length: i32,
    key: *const crate::script::ScriptValue,
    value: *const crate::script::ScriptValue,
    out_count: &mut i32,
) -> bool {
    let Some(binding) = reflection.value_codec_frame_container_op else {
        return false;
    };
    let mut error = sys::RsValueError::default();
    unsafe {
        (binding)(
            params,
            function,
            return_address,
            target,
            param_index,
            op,
            access,
            length,
            key,
            value,
            out_count,
            &mut error,
        )
    }
}

pub(crate) fn frame_element_schema(
    reflection: &ReflectionBinds,
    function: *mut core::ffi::c_void,
    param_index: i32,
    kind: u32,
    access: u32,
    optional: bool,
    mode: u32,
) -> bool {
    let Some(binding) = reflection.value_codec_frame_element_schema else {
        return false;
    };
    let mut error = sys::RsValueError::default();
    unsafe { (binding)(function, param_index, kind, access, optional, mode, &mut error) }
}

pub(crate) fn container_element_read(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_name: *const c_char,
    index: i32,
    access: u32,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> (bool, sys::RsValuePayload) {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let Some(binding) = reflection.value_codec_reflection_container_element_read else {
        return (false, payload);
    };
    let ok = unsafe {
        (binding)(object_id, property_name, index, access, kind, mode, &mut payload, &mut error)
    };
    (ok, payload)
}

pub(crate) fn container_op(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_name: *const c_char,
    op: u32,
    access: u32,
    length: i32,
    key: *const crate::script::ScriptValue,
    value: *const crate::script::ScriptValue,
    out_count: &mut i32,
) -> bool {
    let Some(binding) = reflection.value_codec_reflection_container_op else {
        return false;
    };
    let mut error = sys::RsValueError::default();
    unsafe {
        (binding)(object_id, property_name, op, access, length, key, value, out_count, &mut error)
    }
}

pub(crate) fn delegate_op(
    reflection: &ReflectionBinds,
    owner_id: u64,
    property_name: *const c_char,
    op: u32,
    target_id: u64,
    function_name: *const c_char,
    params: *mut u8,
    out_function: *mut *mut core::ffi::c_void,
) -> bool {
    let Some(binding) = reflection.value_codec_reflection_delegate_op else {
        return false;
    };
    let mut error = sys::RsValueError::default();
    unsafe {
        (binding)(
            owner_id,
            property_name,
            op,
            target_id,
            function_name,
            params,
            out_function,
            &mut error,
        )
    }
}

pub(crate) fn path_container_op(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    op: u32,
    length: i32,
    expected: *const sys::RsScriptTypeDescriptor,
) -> (bool, i32) {
    let mut payload = sys::RsValuePayload::default();
    let mut error = sys::RsValueError::default();
    let Some(binding) = reflection.value_codec_reflection_path_container_op else {
        return (false, -1);
    };
    let ok = unsafe { (binding)(object_id, path, op, length, expected, &mut payload, &mut error) };
    (ok, payload.count)
}

pub(crate) fn path_insert(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    op: u32,
    key: *const crate::script::ScriptValue,
    value: *const crate::script::ScriptValue,
    value_kind: u32,
) -> bool {
    let Some(binding) = reflection.value_codec_reflection_path_insert else {
        return false;
    };
    let mut error = sys::RsValueError::default();
    unsafe { (binding)(object_id, path, op, key, value, value_kind, &mut error) }
}

pub(crate) fn param_offset(
    reflection: &ReflectionBinds,
    function: *mut core::ffi::c_void,
    index: i32,
) -> i32 {
    let (ok, payload) = frame_read(
        reflection,
        core::ptr::null_mut(),
        function,
        core::ptr::null_mut(),
        FRAME_TARGET_PARAM,
        index,
        -1,
        FRAME_ACCESS_TOP,
        0,
        FRAME_MODE_PARAM_OFFSET,
        core::ptr::null_mut(),
        0,
    );
    if ok {
        payload.count
    } else {
        -1
    }
}

fn cell_result<T>(
    ok: bool,
    value: T,
    error: &sys::RsValueError,
    operation: &str,
) -> ScriptResult<T> {
    if ok {
        Ok(value)
    } else {
        let mut error = codec_failure(operation, error);
        if error.code() == crate::error::ScriptErrorCode::Rejected
            && operation.contains("read")
            && error
                .context()
                .is_some_and(|context| context.message.contains("without a host diagnostic"))
        {
            error = crate::error::ScriptError::new(crate::error::ScriptErrorCode::MissingMember)
                .with_context("property or field not found or unreadable")
                .with_target("value codec", operation);
        }
        Err(error)
    }
}

pub(crate) fn try_read_property(
    reflection: &ReflectionBinds,
    object_id: u64,
    name: *const c_char,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> ScriptResult<sys::RsValuePayload> {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_property_read)(
            object_id,
            name,
            kind,
            mode,
            &mut payload,
            &mut error,
        )
    };
    cell_result(ok, payload, &error, "reflection property read")
}

pub(crate) fn try_write_property(
    reflection: &ReflectionBinds,
    object_id: u64,
    name: *const c_char,
    kind: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> ScriptResult<()> {
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_property_write)(
            object_id, name, kind, mode, payload, &mut error,
        )
    };
    cell_result(ok, (), &error, "reflection property write")
}

pub(crate) fn try_read_struct_field(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_path: *const c_char,
    field_name: *const c_char,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> ScriptResult<sys::RsValuePayload> {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_struct_read)(
            object_id,
            property_path,
            field_name,
            kind,
            mode,
            &mut payload,
            &mut error,
        )
    };
    cell_result(ok, payload, &error, "reflection struct field read")
}

pub(crate) fn try_write_struct_field(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_path: *const c_char,
    field_name: *const c_char,
    kind: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> ScriptResult<()> {
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_struct_write)(
            object_id,
            property_path,
            field_name,
            kind,
            mode,
            payload,
            &mut error,
        )
    };
    cell_result(ok, (), &error, "reflection struct field write")
}

pub(crate) fn try_read_path(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    index: i32,
    kind: u32,
    side: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> ScriptResult<sys::RsValuePayload> {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_path_read)(
            object_id,
            path,
            index,
            kind,
            side,
            mode,
            &mut payload,
            &mut error,
        )
    };
    cell_result(ok, payload, &error, "reflection path read")
}

pub(crate) fn try_write_path(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    index: i32,
    kind: u32,
    side: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> ScriptResult<()> {
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (reflection.value_codec_reflection_path_write)(
            object_id, path, index, kind, side, mode, payload, &mut error,
        )
    };
    cell_result(ok, (), &error, "reflection path write")
}

pub(crate) fn try_frame_read(
    reflection: &ReflectionBinds,
    params: *mut u8,
    function: *mut core::ffi::c_void,
    return_address: *mut u8,
    target: u32,
    param_index: i32,
    entry_index: i32,
    access: u32,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> ScriptResult<sys::RsValuePayload> {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let mut error = sys::RsValueError::default();
    let Some(binding) = reflection.value_codec_frame_cell_read else {
        return Err(codec_failure("frame cell read unavailable", &error));
    };
    let ok = unsafe {
        (binding)(
            params,
            function,
            return_address,
            target,
            param_index,
            entry_index,
            access,
            kind,
            mode,
            &mut payload,
            &mut error,
        )
    };
    cell_result(ok, payload, &error, "frame cell read")
}

pub(crate) fn try_frame_write(
    reflection: &ReflectionBinds,
    params: *mut u8,
    function: *mut core::ffi::c_void,
    return_address: *mut u8,
    target: u32,
    param_index: i32,
    entry_index: i32,
    access: u32,
    kind: u32,
    mode: u32,
    payload: &sys::RsValuePayload,
) -> ScriptResult<()> {
    let Some(binding) = reflection.value_codec_frame_cell_write else {
        return Err(codec_failure("frame cell write unavailable", &sys::RsValueError::default()));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (binding)(
            params,
            function,
            return_address,
            target,
            param_index,
            entry_index,
            access,
            kind,
            mode,
            payload,
            &mut error,
        )
    };
    cell_result(ok, (), &error, "frame cell write")
}

pub(crate) fn try_frame_container_op(
    reflection: &ReflectionBinds,
    params: *mut u8,
    function: *mut core::ffi::c_void,
    return_address: *mut u8,
    target: u32,
    param_index: i32,
    op: u32,
    access: u32,
    length: i32,
    key: *const crate::script::ScriptValue,
    value: *const crate::script::ScriptValue,
    out_count: &mut i32,
) -> ScriptResult<()> {
    let Some(binding) = reflection.value_codec_frame_container_op else {
        return Err(codec_failure("frame container op unavailable", &sys::RsValueError::default()));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (binding)(
            params,
            function,
            return_address,
            target,
            param_index,
            op,
            access,
            length,
            key,
            value,
            out_count,
            &mut error,
        )
    };
    cell_result(ok, (), &error, "frame container op")
}

pub(crate) fn try_frame_element_schema(
    reflection: &ReflectionBinds,
    function: *mut core::ffi::c_void,
    param_index: i32,
    kind: u32,
    access: u32,
    optional: bool,
    mode: u32,
) -> ScriptResult<()> {
    let Some(binding) = reflection.value_codec_frame_element_schema else {
        return Err(codec_failure(
            "frame element schema unavailable",
            &sys::RsValueError::default(),
        ));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe { (binding)(function, param_index, kind, access, optional, mode, &mut error) };
    cell_result(ok, (), &error, "frame element schema")
}

pub(crate) fn try_container_element_read(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_name: *const c_char,
    index: i32,
    access: u32,
    kind: u32,
    mode: u32,
    out_text: *mut c_char,
    capacity: i32,
) -> ScriptResult<sys::RsValuePayload> {
    let mut payload = sys::RsValuePayload {
        out_text,
        capacity,
        text_length: -1,
        ..sys::RsValuePayload::default()
    };
    let Some(binding) = reflection.value_codec_reflection_container_element_read else {
        return Err(codec_failure(
            "reflection container element read unavailable",
            &sys::RsValueError::default(),
        ));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (binding)(object_id, property_name, index, access, kind, mode, &mut payload, &mut error)
    };
    cell_result(ok, payload, &error, "reflection container element read")
}

pub(crate) fn try_container_op(
    reflection: &ReflectionBinds,
    object_id: u64,
    property_name: *const c_char,
    op: u32,
    access: u32,
    length: i32,
    key: *const crate::script::ScriptValue,
    value: *const crate::script::ScriptValue,
    out_count: &mut i32,
) -> ScriptResult<()> {
    let Some(binding) = reflection.value_codec_reflection_container_op else {
        return Err(codec_failure(
            "reflection container op unavailable",
            &sys::RsValueError::default(),
        ));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (binding)(object_id, property_name, op, access, length, key, value, out_count, &mut error)
    };
    cell_result(ok, (), &error, "reflection container op")
}

pub(crate) fn try_delegate_op(
    reflection: &ReflectionBinds,
    owner_id: u64,
    property_name: *const c_char,
    op: u32,
    target_id: u64,
    function_name: *const c_char,
    params: *mut u8,
    out_function: *mut *mut core::ffi::c_void,
) -> ScriptResult<bool> {
    let Some(binding) = reflection.value_codec_reflection_delegate_op else {
        return Err(codec_failure(
            "reflection delegate op unavailable",
            &sys::RsValueError::default(),
        ));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe {
        (binding)(
            owner_id,
            property_name,
            op,
            target_id,
            function_name,
            params,
            out_function,
            &mut error,
        )
    };
    // delegate 的 false 是合法否定结果；只有宿主给出诊断时才视为失败。
    if ok {
        return Ok(true);
    }
    if error.code == sys::RESULT_OK && error.message.is_null() && error.index < 0 {
        return Ok(false);
    }
    Err(codec_failure("reflection delegate op", &error))
}

pub(crate) fn try_path_container_op(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    op: u32,
    length: i32,
    expected: *const sys::RsScriptTypeDescriptor,
) -> ScriptResult<i32> {
    let mut payload = sys::RsValuePayload::default();
    let Some(binding) = reflection.value_codec_reflection_path_container_op else {
        return Err(codec_failure(
            "reflection path container op unavailable",
            &sys::RsValueError::default(),
        ));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe { (binding)(object_id, path, op, length, expected, &mut payload, &mut error) };
    cell_result(ok, payload.count, &error, "reflection path container op")
}

pub(crate) fn try_path_insert(
    reflection: &ReflectionBinds,
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    op: u32,
    key: *const crate::script::ScriptValue,
    value: *const crate::script::ScriptValue,
    value_kind: u32,
) -> ScriptResult<()> {
    let Some(binding) = reflection.value_codec_reflection_path_insert else {
        return Err(codec_failure(
            "reflection path insert unavailable",
            &sys::RsValueError::default(),
        ));
    };
    let mut error = sys::RsValueError::default();
    let ok = unsafe { (binding)(object_id, path, op, key, value, value_kind, &mut error) };
    cell_result(ok, (), &error, "reflection path insert")
}

pub(crate) fn try_param_offset(
    reflection: &ReflectionBinds,
    function: *mut core::ffi::c_void,
    index: i32,
) -> ScriptResult<i32> {
    let payload = try_frame_read(
        reflection,
        core::ptr::null_mut(),
        function,
        core::ptr::null_mut(),
        FRAME_TARGET_PARAM,
        index,
        -1,
        FRAME_ACCESS_TOP,
        0,
        FRAME_MODE_PARAM_OFFSET,
        core::ptr::null_mut(),
        0,
    )?;
    Ok(payload.count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::ReflectionBinds;
    use crate::binds::delegate_test_support::with_reflection;
    use crate::error::ScriptErrorCode;
    use crate::script::Path;
    use rureal_sys as sys;

    fn write_error(error: *mut sys::RsValueError, code: i32, message: &'static CStr, index: i32) {
        if !error.is_null() {
            // SAFETY: Test callbacks only write through the host-provided error pointer.
            unsafe {
                (*error).code = code;
                (*error).message = message.as_ptr();
                (*error).index = index;
            }
        }
    }

    unsafe extern "C" fn reject_frame_element_schema(
        _: *mut core::ffi::c_void,
        _: i32,
        _: u32,
        _: u32,
        _: bool,
        _: u32,
        error: *mut sys::RsValueError,
    ) -> bool {
        write_error(error, sys::RESULT_ENTRY_FAILED, c"schema rejected", 2);
        false
    }

    unsafe extern "C" fn reject_container_element_read(
        _: u64,
        _: *const core::ffi::c_char,
        _: i32,
        _: u32,
        _: u32,
        _: u32,
        _: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        write_error(error, sys::RESULT_ENTRY_FAILED, c"element read rejected", 3);
        false
    }

    unsafe extern "C" fn reject_container_op(
        _: u64,
        _: *const core::ffi::c_char,
        _: u32,
        _: u32,
        _: i32,
        _: *const crate::script::ScriptValue,
        _: *const crate::script::ScriptValue,
        _: *mut i32,
        error: *mut sys::RsValueError,
    ) -> bool {
        write_error(error, sys::RESULT_ENTRY_FAILED, c"container op rejected", 4);
        false
    }

    unsafe extern "C" fn reject_delegate_op(
        _: u64,
        _: *const core::ffi::c_char,
        _: u32,
        _: u64,
        _: *const core::ffi::c_char,
        _: *mut u8,
        _: *mut *mut core::ffi::c_void,
        error: *mut sys::RsValueError,
    ) -> bool {
        write_error(error, sys::RESULT_ENTRY_FAILED, c"delegate op rejected", 5);
        false
    }

    unsafe extern "C" fn reject_path_container_op(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: u32,
        _: i32,
        _: *const sys::RsScriptTypeDescriptor,
        _: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        write_error(error, sys::RESULT_ENTRY_FAILED, c"path container rejected", 6);
        false
    }

    unsafe extern "C" fn reject_path_insert(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: u32,
        _: *const crate::script::ScriptValue,
        _: *const crate::script::ScriptValue,
        _: u32,
        error: *mut sys::RsValueError,
    ) -> bool {
        write_error(error, sys::RESULT_ENTRY_FAILED, c"path insert rejected", 7);
        false
    }

    unsafe extern "C" fn reject_frame_read(
        _: *mut u8,
        _: *mut core::ffi::c_void,
        _: *mut u8,
        _: u32,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
        _: u32,
        _: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        write_error(error, sys::RESULT_ENTRY_FAILED, c"frame read rejected", 8);
        false
    }

    static REJECTING_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_frame_cell_read = Some(reject_frame_read);
        reflection.value_codec_frame_element_schema = Some(reject_frame_element_schema);
        reflection.value_codec_reflection_container_element_read =
            Some(reject_container_element_read);
        reflection.value_codec_reflection_container_op = Some(reject_container_op);
        reflection.value_codec_reflection_delegate_op = Some(reject_delegate_op);
        reflection.value_codec_reflection_path_container_op = Some(reject_path_container_op);
        reflection.value_codec_reflection_path_insert = Some(reject_path_insert);
        reflection
    });

    fn assert_host_error(error: crate::error::ScriptError, message: &str, index: i32) {
        assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
        let context = error.context().expect("context");
        assert!(
            context.message.contains(message),
            "unexpected context message: {}",
            context.message
        );
        assert!(
            context.message.contains(&format!("(index {index})")),
            "missing host index in context message: {}",
            context.message
        );
        let expected = format!("EResult {}", sys::RESULT_ENTRY_FAILED);
        assert_eq!(context.actual.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn checked_cell_entries_preserve_host_failures() {
        let function = core::ptr::null_mut();
        let name = c"Items".as_ptr();
        let path = Path::new("Items");
        let raw = &path.as_raw();
        let mut count = 0;
        with_reflection(&REJECTING_REFLECTION, || {
            let error = try_frame_element_schema(
                &REJECTING_REFLECTION,
                function,
                0,
                0,
                FRAME_ACCESS_ARRAY,
                false,
                0,
            )
            .unwrap_err();
            assert_host_error(error, "schema rejected", 2);

            let error = try_container_element_read(
                &REJECTING_REFLECTION,
                7,
                name,
                0,
                FRAME_ACCESS_ARRAY,
                0,
                MODE_NUMBER,
                core::ptr::null_mut(),
                0,
            )
            .unwrap_err();
            assert_host_error(error, "element read rejected", 3);

            let error = try_container_op(
                &REJECTING_REFLECTION,
                7,
                name,
                FRAME_CONTAINER_OP_LENGTH,
                FRAME_ACCESS_ARRAY,
                0,
                core::ptr::null(),
                core::ptr::null(),
                &mut count,
            )
            .unwrap_err();
            assert_host_error(error, "container op rejected", 4);

            let error = try_delegate_op(
                &REJECTING_REFLECTION,
                7,
                name,
                DELEGATE_OP_FIND,
                0,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
            .unwrap_err();
            assert_host_error(error, "delegate op rejected", 5);

            let error = try_path_container_op(
                &REJECTING_REFLECTION,
                7,
                raw,
                PATH_CONTAINER_OP_LENGTH,
                0,
                core::ptr::null(),
            )
            .unwrap_err();
            assert_host_error(error, "path container rejected", 6);

            let error = try_path_insert(
                &REJECTING_REFLECTION,
                7,
                raw,
                PATH_INSERT_OP_ADD_SET_VALUE,
                core::ptr::null(),
                core::ptr::null(),
                0,
            )
            .unwrap_err();
            assert_host_error(error, "path insert rejected", 7);

            let error = try_param_offset(&REJECTING_REFLECTION, function, 0).unwrap_err();
            assert_host_error(error, "frame read rejected", 8);
        });
    }

    #[test]
    fn legacy_cell_entries_keep_their_return_shapes() {
        let function = core::ptr::null_mut();
        let name = c"Items".as_ptr();
        let path = Path::new("Items");
        let raw = &path.as_raw();
        let mut count = 0;
        with_reflection(&REJECTING_REFLECTION, || {
            assert!(!frame_element_schema(
                &REJECTING_REFLECTION,
                function,
                0,
                0,
                FRAME_ACCESS_ARRAY,
                false,
                0,
            ));
            let (ok, _) = container_element_read(
                &REJECTING_REFLECTION,
                7,
                name,
                0,
                FRAME_ACCESS_ARRAY,
                0,
                MODE_NUMBER,
                core::ptr::null_mut(),
                0,
            );
            assert!(!ok);
            assert!(!container_op(
                &REJECTING_REFLECTION,
                7,
                name,
                FRAME_CONTAINER_OP_LENGTH,
                FRAME_ACCESS_ARRAY,
                0,
                core::ptr::null(),
                core::ptr::null(),
                &mut count,
            ));
            assert!(!delegate_op(
                &REJECTING_REFLECTION,
                7,
                name,
                DELEGATE_OP_FIND,
                0,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            ));
            assert_eq!(
                path_container_op(
                    &REJECTING_REFLECTION,
                    7,
                    raw,
                    PATH_CONTAINER_OP_LENGTH,
                    0,
                    core::ptr::null(),
                ),
                (false, 0)
            );
            assert!(!path_insert(
                &REJECTING_REFLECTION,
                7,
                raw,
                PATH_INSERT_OP_ADD_SET_VALUE,
                core::ptr::null(),
                core::ptr::null(),
                0,
            ));
            assert_eq!(param_offset(&REJECTING_REFLECTION, function, 0), -1);
        });
    }

    unsafe extern "C" fn accept_frame_element_schema(
        _: *mut core::ffi::c_void,
        _: i32,
        _: u32,
        _: u32,
        _: bool,
        _: u32,
        _: *mut sys::RsValueError,
    ) -> bool {
        true
    }

    unsafe extern "C" fn accept_container_element_read(
        _: u64,
        _: *const core::ffi::c_char,
        _: i32,
        _: u32,
        _: u32,
        mode: u32,
        payload: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if !payload.is_null() {
            // SAFETY: Test callbacks only write through the host-provided payload pointer.
            unsafe {
                match mode {
                    MODE_BITS => (*payload).bits = 0xAB,
                    MODE_OBJECT => (*payload).object_id = 42,
                    _ => (*payload).number = 12.5,
                }
            }
        }
        true
    }

    unsafe extern "C" fn accept_container_op(
        _: u64,
        _: *const core::ffi::c_char,
        _: u32,
        _: u32,
        _: i32,
        _: *const crate::script::ScriptValue,
        _: *const crate::script::ScriptValue,
        out_count: *mut i32,
        _: *mut sys::RsValueError,
    ) -> bool {
        if !out_count.is_null() {
            // SAFETY: Test callbacks only write through the host-provided output pointer.
            unsafe { *out_count = 7 };
        }
        true
    }

    unsafe extern "C" fn accept_delegate_op(
        _: u64,
        _: *const core::ffi::c_char,
        op: u32,
        _: u64,
        _: *const core::ffi::c_char,
        _: *mut u8,
        _: *mut *mut core::ffi::c_void,
        _: *mut sys::RsValueError,
    ) -> bool {
        op != DELEGATE_OP_CONTAINS
    }

    unsafe extern "C" fn accept_path_container_op(
        _: u64,
        _: *const sys::RsScriptAccessPath,
        _: u32,
        _: i32,
        _: *const sys::RsScriptTypeDescriptor,
        payload: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if !payload.is_null() {
            // SAFETY: Test callbacks only write through the host-provided payload pointer.
            unsafe { (*payload).count = 5 };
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

    unsafe extern "C" fn accept_frame_read(
        _: *mut u8,
        _: *mut core::ffi::c_void,
        _: *mut u8,
        _: u32,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
        _: u32,
        payload: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if !payload.is_null() {
            // SAFETY: Test callbacks only write through the host-provided payload pointer.
            unsafe { (*payload).count = 16 };
        }
        true
    }

    static ACCEPTING_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_frame_cell_read = Some(accept_frame_read);
        reflection.value_codec_frame_element_schema = Some(accept_frame_element_schema);
        reflection.value_codec_reflection_container_element_read =
            Some(accept_container_element_read);
        reflection.value_codec_reflection_container_op = Some(accept_container_op);
        reflection.value_codec_reflection_delegate_op = Some(accept_delegate_op);
        reflection.value_codec_reflection_path_container_op = Some(accept_path_container_op);
        reflection.value_codec_reflection_path_insert = Some(accept_path_insert);
        reflection
    });

    #[test]
    fn checked_cell_entries_accept_host_success_and_negative_result() {
        let function = core::ptr::null_mut();
        let name = c"Items".as_ptr();
        let path = Path::new("Items");
        let raw = &path.as_raw();
        let mut count = 0;
        with_reflection(&ACCEPTING_REFLECTION, || {
            try_frame_element_schema(
                &ACCEPTING_REFLECTION,
                function,
                0,
                0,
                FRAME_ACCESS_ARRAY,
                false,
                0,
            )
            .expect("schema");

            let payload = try_container_element_read(
                &ACCEPTING_REFLECTION,
                7,
                name,
                0,
                FRAME_ACCESS_ARRAY,
                0,
                MODE_NUMBER,
                core::ptr::null_mut(),
                0,
            )
            .expect("element read");
            assert_eq!(payload.number, 12.5);

            try_container_op(
                &ACCEPTING_REFLECTION,
                7,
                name,
                FRAME_CONTAINER_OP_LENGTH,
                FRAME_ACCESS_ARRAY,
                0,
                core::ptr::null(),
                core::ptr::null(),
                &mut count,
            )
            .expect("container op");
            assert_eq!(count, 7);

            assert_eq!(
                try_delegate_op(
                    &ACCEPTING_REFLECTION,
                    7,
                    name,
                    DELEGATE_OP_ADD,
                    0,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
                .expect("delegate op"),
                true
            );
            assert_eq!(
                try_delegate_op(
                    &ACCEPTING_REFLECTION,
                    7,
                    name,
                    DELEGATE_OP_CONTAINS,
                    0,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
                .expect("delegate negative result"),
                false
            );

            assert_eq!(
                try_path_container_op(
                    &ACCEPTING_REFLECTION,
                    7,
                    raw,
                    PATH_CONTAINER_OP_LENGTH,
                    0,
                    core::ptr::null(),
                )
                .expect("path container op"),
                5
            );

            try_path_insert(
                &ACCEPTING_REFLECTION,
                7,
                raw,
                PATH_INSERT_OP_ADD_SET_VALUE,
                core::ptr::null(),
                core::ptr::null(),
                0,
            )
            .expect("path insert");

            assert_eq!(
                try_param_offset(&ACCEPTING_REFLECTION, function, 0).expect("param offset"),
                16
            );

            assert!(frame_element_schema(
                &ACCEPTING_REFLECTION,
                function,
                0,
                0,
                FRAME_ACCESS_ARRAY,
                false,
                0,
            ));
            let mut legacy_count = 0;
            assert!(container_op(
                &ACCEPTING_REFLECTION,
                7,
                name,
                FRAME_CONTAINER_OP_LENGTH,
                FRAME_ACCESS_ARRAY,
                0,
                core::ptr::null(),
                core::ptr::null(),
                &mut legacy_count,
            ));
            assert_eq!(legacy_count, 7);
            assert_eq!(
                path_container_op(
                    &ACCEPTING_REFLECTION,
                    7,
                    raw,
                    PATH_CONTAINER_OP_LENGTH,
                    0,
                    core::ptr::null(),
                ),
                (true, 5)
            );
            assert_eq!(param_offset(&ACCEPTING_REFLECTION, function, 0), 16);
        });
    }
}
