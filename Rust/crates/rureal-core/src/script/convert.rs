//! 供生成代码使用的标量、字符串与对象属性转换。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::script::cell;

fn property_error(object_id: u64, name: &str, code: ScriptErrorCode, message: &str) -> ScriptError {
    ScriptError::new(code).with_context(message).with_target(format!("object {object_id}"), name)
}

fn struct_field_error(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
    code: ScriptErrorCode,
    message: &str,
) -> ScriptError {
    ScriptError::new(code)
        .with_context(message)
        .with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
}

fn ensure_nonzero_object_id(
    object_id: u64,
    make_error: impl FnOnce() -> ScriptError,
) -> ScriptResult<()> {
    if object_id == 0 {
        return Err(make_error().with_types("non-zero object id", "0"));
    }
    Ok(())
}

fn ensure_number_kind(kind: u32, make_error: impl FnOnce() -> ScriptError) -> ScriptResult<()> {
    if matches!(kind, sys::SCRIPT_TYPE_INT64 | sys::SCRIPT_TYPE_UINT64) {
        return Err(make_error().with_types("number-readable type", "64-bit integer"));
    }
    Ok(())
}

fn read_utf8(
    read: impl Fn(*mut c_char, i32) -> ScriptResult<i32>,
    error: impl Fn(ScriptErrorCode, &str) -> ScriptError,
) -> ScriptResult<String> {
    let needed = read(ptr::null_mut(), 0)?;
    if needed < 0 {
        return Err(error(
            ScriptErrorCode::MissingMember,
            "property or field not found or unreadable",
        ));
    }
    let Some(capacity) = needed.checked_add(1) else {
        return Err(error(
            ScriptErrorCode::ConversionFailed,
            "host string length overflows capacity",
        ));
    };
    let mut buffer = vec![0u8; capacity as usize];
    let written = read(buffer.as_mut_ptr().cast(), capacity)?;
    if written < 0 {
        return Err(error(
            ScriptErrorCode::MissingMember,
            "property or field not found or unreadable",
        ));
    }
    if written >= capacity {
        return Err(error(ScriptErrorCode::ConversionFailed, "host returned an oversized string"));
    }
    buffer.truncate(written as usize);
    String::from_utf8(buffer)
        .map_err(|_| error(ScriptErrorCode::InvalidUtf8, "host returned invalid UTF-8"))
}

/// 读取数值属性；缺少绑定、参数非法或宽整数通道误用均返回错误。
///
/// 宿主数值读取回调没有失败标志：缺失或类型不匹配的属性会返回默认值 0。
/// 调用方需要成员存在性与类型时，应依赖写入路径的布尔结果或受检读取回调。
pub(crate) fn try_read_number(object_id: u64, name: &str, kind: u32) -> ScriptResult<f64> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    ensure_number_kind(kind, || {
        property_error(
            object_id,
            name,
            ScriptErrorCode::ConversionFailed,
            "64-bit integer values require the bits channel",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = cell::try_read_property(
        reflection,
        object_id,
        name_c.as_ptr(),
        kind,
        cell::MODE_NUMBER,
        ptr::null_mut(),
        0,
    )
    .map_err(|error| error.with_target(format!("object {object_id}"), name))?;
    Ok(payload.number)
}

/// 写入数值属性；宿主拒绝写入时返回错误。
pub(crate) fn try_write_number(
    object_id: u64,
    name: &str,
    kind: u32,
    value: f64,
) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    ensure_number_kind(kind, || {
        property_error(
            object_id,
            name,
            ScriptErrorCode::ConversionFailed,
            "64-bit integer values require the bits channel",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        number: value,
        ..sys::RsValuePayload::default()
    };
    cell::try_write_property(
        reflection,
        object_id,
        name_c.as_ptr(),
        kind,
        cell::MODE_NUMBER,
        &payload,
    )
    .map_err(|error| error.with_target(format!("object {object_id}"), name))?;
    Ok(())
}

/// 读取整数属性的精确载荷。
///
/// 宿主位读取回调没有失败标志：缺失或类型不匹配的属性会返回 0。
pub(crate) fn try_read_bits(object_id: u64, name: &str, kind: u32) -> ScriptResult<u64> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = cell::try_read_property(
        reflection,
        object_id,
        name_c.as_ptr(),
        kind,
        cell::MODE_BITS,
        ptr::null_mut(),
        0,
    )
    .map_err(|error| error.with_target(format!("object {object_id}"), name))?;
    Ok(payload.bits)
}

/// 向宿主写入整数属性的精确载荷；宿主拒绝写入时返回错误。
pub(crate) fn try_write_bits(
    object_id: u64,
    name: &str,
    kind: u32,
    value: u64,
) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        bits: value,
        ..sys::RsValuePayload::default()
    };
    cell::try_write_property(
        reflection,
        object_id,
        name_c.as_ptr(),
        kind,
        cell::MODE_BITS,
        &payload,
    )
    .map_err(|error| error.with_target(format!("object {object_id}"), name))?;
    Ok(())
}

/// 读取对象属性的宿主对象 id；0 表示空引用。
///
/// 宿主对象读取回调没有失败标志：缺失或类型不匹配的属性与空引用同样返回 0。
pub(crate) fn try_read_object(object_id: u64, name: &str) -> ScriptResult<u64> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = cell::try_read_property(
        reflection,
        object_id,
        name_c.as_ptr(),
        0,
        cell::MODE_OBJECT,
        ptr::null_mut(),
        0,
    )
    .map_err(|error| error.with_target(format!("object {object_id}"), name))?;
    Ok(payload.object_id)
}

/// 向宿主写入对象属性 id；宿主拒绝写入时返回错误。
pub(crate) fn try_write_object(object_id: u64, name: &str, value: u64) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        object_id: value,
        ..sys::RsValuePayload::default()
    };
    cell::try_write_property(
        reflection,
        object_id,
        name_c.as_ptr(),
        0,
        cell::MODE_OBJECT,
        &payload,
    )
    .map_err(|error| error.with_target(format!("object {object_id}"), name))?;
    Ok(())
}

/// 读取字符串属性；负返回值、容量越界或非法 UTF-8 都返回错误。
pub(crate) fn try_read_string(object_id: u64, name: &str) -> ScriptResult<String> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    read_utf8(
        |out, capacity| {
            cell::try_read_property(
                reflection,
                object_id,
                name_c.as_ptr(),
                0,
                cell::MODE_TEXT,
                out,
                capacity,
            )
            .map_err(|error| error.with_target(format!("object {object_id}"), name))
            .map(|payload| payload.text_length)
        },
        |code, message| property_error(object_id, name, code, message),
    )
}

/// 向宿主写入字符串属性；NUL 值或宿主拒绝写入都返回错误。
pub(crate) fn try_write_string(object_id: u64, name: &str, value: &str) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        property_error(object_id, name, ScriptErrorCode::InvalidArgument, "object id is zero")
    })?;
    let name_c = CString::new(name).map_err(|_| {
        property_error(object_id, name, ScriptErrorCode::InvalidUtf8, "property name contains NUL")
    })?;
    let value_c = CString::new(value).map_err(|_| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::InvalidUtf8,
            "property string value contains NUL",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        property_error(
            object_id,
            name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        text: value_c.as_ptr(),
        ..sys::RsValuePayload::default()
    };
    cell::try_write_property(reflection, object_id, name_c.as_ptr(), 0, cell::MODE_TEXT, &payload)
        .map_err(|error| error.with_target(format!("object {object_id}"), name))?;
    Ok(())
}

/// 读取结构体数值字段；缺少绑定或参数非法时返回错误。
///
/// 与 [`try_read_number`] 相同，宿主数值读取回调没有失败标志，缺失或类型
/// 不匹配的字段会返回 0。
pub(crate) fn try_read_struct_field_number(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
    kind: u32,
) -> ScriptResult<f64> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    ensure_number_kind(kind, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::ConversionFailed,
            "64-bit integer values require the bits channel",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = cell::try_read_struct_field(
        reflection,
        object_id,
        struct_c.as_ptr(),
        field_c.as_ptr(),
        kind,
        cell::MODE_NUMBER,
        ptr::null_mut(),
        0,
    )
    .map_err(|error| {
        error.with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
    })?;
    Ok(payload.number)
}

/// 写入结构体数值字段；宿主拒绝写入时返回错误。
pub(crate) fn try_write_struct_field_number(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
    kind: u32,
    value: f64,
) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    ensure_number_kind(kind, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::ConversionFailed,
            "64-bit integer values require the bits channel",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        number: value,
        ..sys::RsValuePayload::default()
    };
    cell::try_write_struct_field(
        reflection,
        object_id,
        struct_c.as_ptr(),
        field_c.as_ptr(),
        kind,
        cell::MODE_NUMBER,
        &payload,
    )
    .map_err(|error| {
        error.with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
    })?;
    Ok(())
}

/// 读取结构体整数字段的精确载荷。
///
/// 宿主提供受检读取时，缺失、未设置或种类不匹配会返回错误；仅存在旧式
/// 非受检读取时，失败与值 0 无法区分。
pub(crate) fn try_read_struct_field_bits(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
    kind: u32,
) -> ScriptResult<u64> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = cell::try_read_struct_field(
        reflection,
        object_id,
        struct_c.as_ptr(),
        field_c.as_ptr(),
        kind,
        cell::MODE_BITS,
        ptr::null_mut(),
        0,
    )
    .map_err(|error| {
        error.with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
    })?;
    Ok(payload.bits)
}

/// 写入结构体整数字段的精确载荷；宿主拒绝写入时返回错误。
pub(crate) fn try_write_struct_field_bits(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
    kind: u32,
    value: u64,
) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        bits: value,
        ..sys::RsValuePayload::default()
    };
    cell::try_write_struct_field(
        reflection,
        object_id,
        struct_c.as_ptr(),
        field_c.as_ptr(),
        kind,
        cell::MODE_BITS,
        &payload,
    )
    .map_err(|error| {
        error.with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
    })?;
    Ok(())
}

/// 读取结构体对象字段的宿主对象 id；0 表示空引用。
///
/// 与 [`try_read_object`] 相同，缺失或类型不匹配与空引用同样返回 0。
pub(crate) fn try_read_struct_field_object(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
) -> ScriptResult<u64> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = cell::try_read_struct_field(
        reflection,
        object_id,
        struct_c.as_ptr(),
        field_c.as_ptr(),
        0,
        cell::MODE_OBJECT,
        ptr::null_mut(),
        0,
    )
    .map_err(|error| {
        error.with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
    })?;
    Ok(payload.object_id)
}

/// 写入结构体对象字段 id；宿主拒绝写入时返回错误。
pub(crate) fn try_write_struct_field_object(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
    value: u64,
) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        object_id: value,
        ..sys::RsValuePayload::default()
    };
    cell::try_write_struct_field(
        reflection,
        object_id,
        struct_c.as_ptr(),
        field_c.as_ptr(),
        0,
        cell::MODE_OBJECT,
        &payload,
    )
    .map_err(|error| {
        error.with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
    })?;
    Ok(())
}

/// 读取结构体字符串字段；负返回值、容量越界或非法 UTF-8 都返回错误。
pub(crate) fn try_read_struct_field_string(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
) -> ScriptResult<String> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    read_utf8(
        |out, capacity| {
            cell::try_read_struct_field(
                reflection,
                object_id,
                struct_c.as_ptr(),
                field_c.as_ptr(),
                0,
                cell::MODE_TEXT,
                out,
                capacity,
            )
            .map_err(|error| {
                error.with_target(
                    format!("object {object_id}"),
                    format!("{struct_path}.{field_name}"),
                )
            })
            .map(|payload| payload.text_length)
        },
        |code, message| struct_field_error(object_id, struct_path, field_name, code, message),
    )
}

/// 向宿主写入结构体字符串字段；NUL 值或宿主拒绝写入都返回错误。
pub(crate) fn try_write_struct_field_string(
    object_id: u64,
    struct_path: &str,
    field_name: &str,
    value: &str,
) -> ScriptResult<()> {
    ensure_nonzero_object_id(object_id, || {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidArgument,
            "object id is zero",
        )
    })?;
    let struct_c = CString::new(struct_path).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field path contains NUL",
        )
    })?;
    let field_c = CString::new(field_name).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field name contains NUL",
        )
    })?;
    let value_c = CString::new(value).map_err(|_| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::InvalidUtf8,
            "struct field string value contains NUL",
        )
    })?;
    let reflection = binds::reflection().ok_or_else(|| {
        struct_field_error(
            object_id,
            struct_path,
            field_name,
            ScriptErrorCode::BindingsUnavailable,
            "reflection bindings unavailable",
        )
    })?;

    let payload = sys::RsValuePayload {
        text: value_c.as_ptr(),
        ..sys::RsValuePayload::default()
    };
    cell::try_write_struct_field(
        reflection,
        object_id,
        struct_c.as_ptr(),
        field_c.as_ptr(),
        0,
        cell::MODE_TEXT,
        &payload,
    )
    .map_err(|error| {
        error.with_target(format!("object {object_id}"), format!("{struct_path}.{field_name}"))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};
    use rureal_sys as sys;

    unsafe extern "C" fn reject_property_read(
        _: u64,
        _: *const c_char,
        _: u32,
        _: u32,
        _: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if !error.is_null() {
                (*error).code = sys::RESULT_ENTRY_FAILED;
                (*error).message = c"host read failed".as_ptr();
                (*error).index = 3;
            }
        }
        false
    }

    unsafe extern "C" fn reject_property_write(
        _: u64,
        _: *const c_char,
        _: u32,
        _: u32,
        _: *const sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if !error.is_null() {
                (*error).code = sys::RESULT_ENTRY_FAILED;
                (*error).message = c"host write failed".as_ptr();
                (*error).index = 4;
            }
        }
        false
    }

    unsafe extern "C" fn reject_struct_read(
        _: u64,
        _: *const c_char,
        _: *const c_char,
        _: u32,
        _: u32,
        _: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if !error.is_null() {
                (*error).code = sys::RESULT_ENTRY_FAILED;
                (*error).message = c"host read failed".as_ptr();
                (*error).index = 5;
            }
        }
        false
    }

    unsafe extern "C" fn reject_struct_write(
        _: u64,
        _: *const c_char,
        _: *const c_char,
        _: u32,
        _: u32,
        _: *const sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if !error.is_null() {
                (*error).code = sys::RESULT_ENTRY_FAILED;
                (*error).message = c"host write failed".as_ptr();
                (*error).index = 6;
            }
        }
        false
    }

    static REJECTING_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_property_read = reject_property_read;
        reflection.value_codec_reflection_property_write = reject_property_write;
        reflection.value_codec_reflection_struct_read = reject_struct_read;
        reflection.value_codec_reflection_struct_write = reject_struct_write;
        reflection
    });

    #[test]
    fn checked_property_and_struct_reads_propagate_host_failure() {
        with_reflection(&REJECTING_REFLECTION, || {
            let number_error = try_read_number(7, "Health", sys::SCRIPT_TYPE_FLOAT).unwrap_err();
            assert_eq!(number_error.code(), ScriptErrorCode::ConversionFailed);
            let context = number_error.context().expect("context");
            assert_eq!(context.message, "host read failed (index 3)");
            assert_eq!(context.actual.as_deref(), Some("EResult -3"));
            assert_eq!(context.target.as_deref(), Some("object 7"));
            assert_eq!(context.member.as_deref(), Some("Health"));

            assert_eq!(
                try_read_bits(7, "Health", sys::SCRIPT_TYPE_INT32).unwrap_err().code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_read_object(7, "Health").unwrap_err().code(),
                ScriptErrorCode::ConversionFailed
            );
            let string_error = try_read_string(7, "Health").unwrap_err();
            assert_eq!(string_error.code(), ScriptErrorCode::ConversionFailed);
            assert_eq!(
                string_error.context().expect("context").message,
                "host read failed (index 3)"
            );
            assert_eq!(
                try_read_struct_field_number(7, "Stats", "Count", sys::SCRIPT_TYPE_FLOAT)
                    .unwrap_err()
                    .code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_read_struct_field_bits(7, "Stats", "Count", sys::SCRIPT_TYPE_INT32)
                    .unwrap_err()
                    .code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_read_struct_field_object(7, "Stats", "Count").unwrap_err().code(),
                ScriptErrorCode::ConversionFailed
            );
            let field_error = try_read_struct_field_string(7, "Stats", "Name").unwrap_err();
            assert_eq!(field_error.code(), ScriptErrorCode::ConversionFailed);
            assert_eq!(
                field_error.context().expect("context").message,
                "host read failed (index 5)"
            );
        });
    }

    #[test]
    fn checked_property_and_struct_writes_propagate_host_failure() {
        with_reflection(&REJECTING_REFLECTION, || {
            let property_error =
                try_write_number(7, "Health", sys::SCRIPT_TYPE_FLOAT, 1.0).unwrap_err();
            assert_eq!(property_error.code(), ScriptErrorCode::ConversionFailed);
            let context = property_error.context().expect("context");
            assert_eq!(context.message, "host write failed (index 4)");
            assert_eq!(context.actual.as_deref(), Some("EResult -3"));
            assert_eq!(context.target.as_deref(), Some("object 7"));
            assert_eq!(context.member.as_deref(), Some("Health"));

            assert_eq!(
                try_write_bits(7, "Health", sys::SCRIPT_TYPE_INT32, 3).unwrap_err().code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_write_object(7, "Health", 9).unwrap_err().code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_write_string(7, "Health", "value").unwrap_err().code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_write_struct_field_number(7, "Stats", "Count", sys::SCRIPT_TYPE_FLOAT, 1.0)
                    .unwrap_err()
                    .code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_write_struct_field_bits(7, "Stats", "Count", sys::SCRIPT_TYPE_INT32, 3)
                    .unwrap_err()
                    .code(),
                ScriptErrorCode::ConversionFailed
            );
            assert_eq!(
                try_write_struct_field_object(7, "Stats", "Count", 9).unwrap_err().code(),
                ScriptErrorCode::ConversionFailed
            );
            let field_error =
                try_write_struct_field_string(7, "Stats", "Name", "value").unwrap_err();
            assert_eq!(field_error.code(), ScriptErrorCode::ConversionFailed);
            assert_eq!(
                field_error.context().expect("context").message,
                "host write failed (index 6)"
            );
        });
    }

    fn fill_read_payload(mode: u32, payload: *mut sys::RsValuePayload) -> bool {
        if payload.is_null() {
            return false;
        }
        // SAFETY: Test callbacks only write through the host-provided payload pointer.
        unsafe {
            match mode {
                cell::MODE_NUMBER => (*payload).number = 42.0,
                cell::MODE_BITS => (*payload).bits = 7,
                cell::MODE_OBJECT => (*payload).object_id = 9,
                cell::MODE_TEXT => {
                    let text = b"ok";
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

    unsafe extern "C" fn accept_property_read(
        _: u64,
        _: *const c_char,
        _: u32,
        mode: u32,
        payload: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        fill_read_payload(mode, payload)
    }

    unsafe extern "C" fn accept_property_write(
        _: u64,
        _: *const c_char,
        _: u32,
        _: u32,
        _: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        true
    }

    unsafe extern "C" fn accept_struct_read(
        _: u64,
        _: *const c_char,
        _: *const c_char,
        _: u32,
        mode: u32,
        payload: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        fill_read_payload(mode, payload)
    }

    unsafe extern "C" fn accept_struct_write(
        _: u64,
        _: *const c_char,
        _: *const c_char,
        _: u32,
        _: u32,
        _: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        true
    }

    static ACCEPTING_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_property_read = accept_property_read;
        reflection.value_codec_reflection_property_write = accept_property_write;
        reflection.value_codec_reflection_struct_read = accept_struct_read;
        reflection.value_codec_reflection_struct_write = accept_struct_write;
        reflection
    });

    #[test]
    fn checked_property_and_struct_conversions_accept_host_success() {
        with_reflection(&ACCEPTING_REFLECTION, || {
            assert_eq!(try_read_number(7, "Health", sys::SCRIPT_TYPE_FLOAT).expect("number"), 42.0);
            assert_eq!(try_read_bits(7, "Health", sys::SCRIPT_TYPE_INT32).expect("bits"), 7);
            assert_eq!(try_read_object(7, "Health").expect("object"), 9);
            assert_eq!(try_read_string(7, "Health").expect("string"), "ok");
            assert_eq!(
                try_read_struct_field_number(7, "Stats", "Count", sys::SCRIPT_TYPE_FLOAT)
                    .expect("field number"),
                42.0
            );
            assert_eq!(
                try_read_struct_field_bits(7, "Stats", "Count", sys::SCRIPT_TYPE_INT32)
                    .expect("field bits"),
                7
            );
            assert_eq!(try_read_struct_field_object(7, "Stats", "Count").expect("field object"), 9);
            assert_eq!(
                try_read_struct_field_string(7, "Stats", "Name").expect("field string"),
                "ok"
            );

            try_write_number(7, "Health", sys::SCRIPT_TYPE_FLOAT, 1.0).expect("write number");
            try_write_bits(7, "Health", sys::SCRIPT_TYPE_INT32, 1).expect("write bits");
            try_write_object(7, "Health", 9).expect("write object");
            try_write_string(7, "Health", "value").expect("write string");
            try_write_struct_field_number(7, "Stats", "Count", sys::SCRIPT_TYPE_FLOAT, 1.0)
                .expect("write field number");
            try_write_struct_field_bits(7, "Stats", "Count", sys::SCRIPT_TYPE_INT32, 1)
                .expect("write field bits");
            try_write_struct_field_object(7, "Stats", "Count", 9).expect("write field object");
            try_write_struct_field_string(7, "Stats", "Name", "value").expect("write field string");
        });
    }
}
