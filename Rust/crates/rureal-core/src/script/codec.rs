//! Typed host bindings for the generic data-oriented value codec.
//!
//! The raw C++ `FRsValueCodec` family is mirrored in `rureal_sys::codec`.
//! This module keeps pointer validation, structured error translation and the
//! game-thread-independent slot contract in one place. All slot operations
//! still require the caller to uphold the raw pointer/lifetime contract and
//! are therefore marked `unsafe` with explicit preconditions.

use core::ffi::CStr;
use core::ptr;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use rureal_sys as sys;

use crate::binding::binds;
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::script::handle::script_kind_name;

pub use rureal_sys::{
    CONTAINER_OP_ADD_ENTRY, CONTAINER_OP_CLEAR, CONTAINER_OP_GET_ENTRY, CONTAINER_OP_LENGTH,
    CONTAINER_OP_RESIZE, CONTAINER_OP_SET_ENTRY, RsValueCodec as RawValueCodec, RsValueContainer,
    RsValueContainerRequest, RsValueContext, RsValueDelegate, RsValueError, RsValuePayload,
    RsValueSlot, RsValueStructField, RsValueStructLayout, RsValueText, VALUE_CODEC_FLAG_CONTAINER,
    VALUE_CODEC_FLAG_DELEGATE, VALUE_CODEC_FLAG_DYNAMIC, VALUE_CODEC_FLAG_HOST_MANAGED,
    VALUE_CODEC_FLAG_LEAF, VALUE_CODEC_FLAG_NONE, VALUE_CODEC_FLAG_OPTIONAL,
    VALUE_CODEC_FLAG_STRUCT, VALUE_CODEC_FLAG_TEXT, VALUE_MODE_BITS, VALUE_MODE_DEFAULT,
    VALUE_MODE_EXACT_BITS, VALUE_MODE_EXACT_OBJECT, VALUE_MODE_EXACT_TEXT, VALUE_MODE_NUMBER,
    VALUE_MODE_OBJECT, VALUE_MODE_PRESENCE, VALUE_MODE_TEXT,
};

/// Host-owned reference to a `FRsValueCodec` node with cached metadata.
///
/// Builtin codecs are valid for the whole process; composed codecs are owned by
/// the loading module/entry arena (or the host-shared fallback arena when no
/// module token exists) and remain valid until that owner is unloaded, rolled
/// back or explicitly reset. Metadata accessors are plain cached data and stay
/// safe after unload; value operations validate host membership and fail with
/// an explicit `ScriptErrorCode::Rejected` stale-handle error instead of
/// dereferencing freed host pointers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ValueCodec {
    raw: *const sys::RsValueCodec,
    kind: u32,
    size: i32,
    alignment: i32,
    flags: u32,
}

/// Metadata cached from the host so Rust never dereferences codec pointers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CodecMetadata {
    kind: u32,
    size: i32,
    alignment: i32,
    flags: u32,
}

fn metadata_cache() -> &'static Mutex<HashMap<usize, CodecMetadata>> {
    static CACHE: OnceLock<Mutex<HashMap<usize, CodecMetadata>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_metadata(raw: *const sys::RsValueCodec, metadata: CodecMetadata) {
    let mut cache = metadata_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.insert(raw as usize, metadata);
}

fn cached_metadata(raw: *const sys::RsValueCodec) -> Option<CodecMetadata> {
    let cache = metadata_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.get(&(raw as usize)).copied()
}

/// 清空本模块缓存的 codec 元数据并释放其容量。
///
/// 可重复调用。仅处理 Rust 侧本地缓存，不调用宿主 `reset_registry`，也不
/// 触碰宿主共享或模块 arena；包装器保存的元数据副本与失效校验路径保持不变。
pub(crate) fn cleanup() {
    let retired = {
        let mut cache = metadata_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::take(&mut *cache)
    };
    drop(retired);
}

#[cfg(test)]
thread_local! {
    static TEST_OWNER_TOKEN: core::cell::Cell<Option<u64>> = const { core::cell::Cell::new(None) };
}

fn current_owner_token() -> u64 {
    #[cfg(test)]
    {
        if let Some(token) = TEST_OWNER_TOKEN.with(|slot| slot.get()) {
            return token;
        }
    }
    crate::module_token()
}

#[cfg(test)]
fn set_test_owner_token(token: Option<u64>) {
    TEST_OWNER_TOKEN.with(|slot| slot.set(token));
}

impl ValueCodec {
    /// Wrap a raw codec pointer already known to be provided by the host.
    ///
    /// # Safety
    /// `raw` must be null or a pointer previously supplied by a live host
    /// binding. The host describe binding validates membership before reading
    /// fields; stale pointers or unavailable bindings return `None`.
    pub unsafe fn from_raw(raw: *const sys::RsValueCodec) -> Option<Self> {
        if raw.is_null() {
            return None;
        }
        let bindings = binds::codec_bindings()?;
        value_codec_from_pointer_with_bindings("from_raw", &bindings, raw).ok()
    }

    /// Return the underlying host pointer.
    pub const fn as_ptr(self) -> *const sys::RsValueCodec {
        self.raw
    }

    /// Value kind (`EScriptTypeKind`) cached at wrapper creation.
    pub fn kind(self) -> u32 {
        self.kind
    }

    /// Fixed storage size cached at wrapper creation, or zero for
    /// host-managed/dynamic codecs.
    pub fn size(self) -> i32 {
        self.size
    }

    /// Storage alignment cached at wrapper creation.
    pub fn alignment(self) -> i32 {
        self.alignment
    }

    /// Codec feature flags (`VALUE_CODEC_FLAG_*`) cached at wrapper creation.
    pub fn flags(self) -> u32 {
        self.flags
    }
}

fn bindings_or_unavailable(operation: &str) -> ScriptResult<binds::CodecBindings> {
    binds::codec_bindings().ok_or_else(|| {
        ScriptError::new(ScriptErrorCode::BindingsUnavailable)
            .with_context("value codec bindings unavailable")
            .with_target("value codec", operation)
    })
}

fn local_error(operation: &str, code: ScriptErrorCode, message: &str) -> ScriptError {
    ScriptError::new(code).with_context(message).with_target("value codec", operation)
}

fn copy_error_message(pointer: *const core::ffi::c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: Host errors point at NUL-terminated literals that stay valid for
    // the duration of the binding call; copy immediately before returning.
    let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
    (!text.is_empty()).then_some(text)
}

fn map_codec_error(error: &sys::RsValueError, message: Option<&str>) -> ScriptErrorCode {
    let message_lower = message.map(str::to_ascii_lowercase);
    let has = |needle: &str| message_lower.as_deref().is_some_and(|text| text.contains(needle));
    match error.code {
        sys::RESULT_OK => ScriptErrorCode::Rejected,
        sys::RESULT_INVALID_ARGUMENT => {
            if has("does not match") || has("mismatch") {
                ScriptErrorCode::TypeMismatch
            } else if has("unsupported") || has("unknown value codec kind") {
                ScriptErrorCode::UnsupportedType
            } else if has("does not fit") || has("malformed") || has("overflow") || has("too small")
            {
                ScriptErrorCode::ConversionFailed
            } else {
                ScriptErrorCode::InvalidArgument
            }
        }
        sys::RESULT_ABI_MISMATCH => ScriptErrorCode::BindingsUnavailable,
        sys::RESULT_ENTRY_FAILED => {
            if has("codec handle expired") || has("owner module unloaded") {
                ScriptErrorCode::Rejected
            } else {
                ScriptErrorCode::ConversionFailed
            }
        }
        sys::RESULT_PANIC => ScriptErrorCode::InvocationFailed,
        sys::RESULT_REGISTRATION_FAILED => ScriptErrorCode::Rejected,
        _ => ScriptErrorCode::ConversionFailed,
    }
}

pub(crate) fn codec_failure(operation: &str, error: &sys::RsValueError) -> ScriptError {
    let message = copy_error_message(error.message);
    let code = map_codec_error(error, message.as_deref());
    let mut context = message.unwrap_or_else(|| {
        if error.code == sys::RESULT_OK {
            format!("{operation} failed without a host diagnostic")
        } else {
            format!("{operation} failed (EResult {})", error.code)
        }
    });
    if error.index >= 0 {
        context.push_str(&format!(" (index {})", error.index));
    }
    let mut result =
        ScriptError::new(code).with_context(context).with_target("value codec", operation);
    result = result.with_types("valid value codec operation", format!("EResult {}", error.code));
    result
}

fn context_kind_name(context: &sys::RsValueContext) -> &'static str {
    if context.kind != 0 {
        script_kind_name(context.kind)
    } else {
        "value codec"
    }
}

fn local_slot_error(
    operation: &str,
    context: &sys::RsValueContext,
    code: ScriptErrorCode,
    message: &str,
) -> ScriptError {
    local_error(operation, code, message)
        .with_types(context_kind_name(context), "invalid slot contract")
}

fn describe_with_bindings(
    operation: &str,
    bindings: &binds::CodecBindings,
    raw: *const sys::RsValueCodec,
) -> ScriptResult<CodecMetadata> {
    if raw.is_null() {
        return Err(local_error(
            operation,
            ScriptErrorCode::InvalidArgument,
            "codec pointer is null",
        ));
    }
    let mut kind = 0_u32;
    let mut size = 0_i32;
    let mut alignment = 0_i32;
    let mut flags = 0_u32;
    let mut error = sys::RsValueError::default();
    // SAFETY: The host describe binding validates node membership before reading
    // fields; all output pointers are writable locals.
    let ok = unsafe {
        (bindings.describe)(raw, &mut kind, &mut size, &mut alignment, &mut flags, &mut error)
    };
    if !ok {
        return Err(codec_failure(operation, &error));
    }
    let metadata = CodecMetadata {
        kind,
        size,
        alignment,
        flags,
    };
    remember_metadata(raw, metadata);
    Ok(metadata)
}

fn value_codec_from_pointer_with_bindings(
    operation: &str,
    bindings: &binds::CodecBindings,
    raw: *const sys::RsValueCodec,
) -> ScriptResult<ValueCodec> {
    let metadata = describe_with_bindings(operation, bindings, raw)?;
    Ok(ValueCodec {
        raw,
        kind: metadata.kind,
        size: metadata.size,
        alignment: metadata.alignment,
        flags: metadata.flags,
    })
}

/// Checks alignment and capacity information without dereferencing any codec
/// pointer; metadata comes from the wrapper cache or the host describe binding.
fn precheck_slot(
    operation: &str,
    context: &sys::RsValueContext,
    slot: &sys::RsValueSlot,
    codec_override: *const sys::RsValueCodec,
) -> ScriptResult<()> {
    if slot.size < 0 {
        return Err(local_slot_error(
            operation,
            context,
            ScriptErrorCode::InvalidArgument,
            "value slot size is negative",
        ));
    }
    if slot.data.is_null() {
        return Err(local_slot_error(
            operation,
            context,
            ScriptErrorCode::InvalidArgument,
            "value slot data is null",
        ));
    }
    if context.codec.is_null() && context.kind == 0 && codec_override.is_null() {
        return Err(local_slot_error(
            operation,
            context,
            ScriptErrorCode::InvalidArgument,
            "value context has neither a codec nor a kind",
        ));
    }
    let codec_ptr = if !context.codec.is_null() {
        context.codec
    } else {
        codec_override
    };
    if codec_ptr.is_null() {
        return Ok(());
    }
    let metadata = if let Some(metadata) = cached_metadata(codec_ptr) {
        metadata
    } else {
        let bindings = bindings_or_unavailable(operation)?;
        describe_with_bindings(operation, &bindings, codec_ptr)?
    };
    if metadata.flags & sys::VALUE_CODEC_FLAG_HOST_MANAGED != 0 {
        return Ok(());
    }
    if metadata.alignment <= 0 || !(metadata.alignment as u32).is_power_of_two() {
        return Err(local_slot_error(
            operation,
            context,
            ScriptErrorCode::InvalidArgument,
            "codec alignment is malformed",
        ));
    }
    if !(slot.data as usize).is_multiple_of(metadata.alignment as usize) {
        return Err(local_slot_error(
            operation,
            context,
            ScriptErrorCode::InvalidArgument,
            "value slot is not aligned for its codec",
        ));
    }
    if slot.size > 0 && metadata.size > 0 && slot.size < metadata.size {
        return Err(local_slot_error(
            operation,
            context,
            ScriptErrorCode::ConversionFailed,
            "value slot is smaller than its codec",
        ));
    }
    Ok(())
}

/// Return a builtin codec for a script type kind, or the template codec for
/// composite kinds that must be composed first.
pub fn get_builtin(kind: u32) -> ScriptResult<ValueCodec> {
    let bindings = bindings_or_unavailable("get_builtin")?;
    let mut out = ptr::null();
    let mut error = sys::RsValueError::default();
    // SAFETY: The keyed binding accepts the kind, a writable out-pointer and a
    // writable error structure; no memory is dereferenced by Rust.
    let ok = unsafe { (bindings.get_builtin)(kind, &mut out, &mut error) };
    if !ok {
        return Err(codec_failure("get_builtin", &error));
    }
    if out.is_null() {
        return Err(local_error(
            "get_builtin",
            ScriptErrorCode::Rejected,
            "host returned a null builtin codec",
        ));
    }
    value_codec_from_pointer_with_bindings("get_builtin", &bindings, out)
}

/// Compose an Optional/Array/Set/Map codec from existing child codecs.
///
/// `key` must be `Some` exactly for `SCRIPT_TYPE_MAP` and `None` otherwise.
/// The composed node is owned by the active module/entry arena (or the calling
/// module identified by `module_token()` outside entry, falling back to the
/// host-shared arena only when no token exists). Child codecs from another
/// module may be referenced while both owners remain live; once a child's
/// owner unloads, operations and further composition fail explicitly with
/// `ScriptErrorCode::Rejected` after non-dereferencing membership validation.
pub fn compose_container(
    kind: u32,
    element: ValueCodec,
    key: Option<ValueCodec>,
) -> ScriptResult<ValueCodec> {
    let key_ptr = match kind {
        sys::SCRIPT_TYPE_MAP => {
            let Some(key) = key else {
                return Err(local_error(
                    "compose_container",
                    ScriptErrorCode::InvalidArgument,
                    "map composition requires a key codec",
                ));
            };
            key.as_ptr()
        }
        sys::SCRIPT_TYPE_OPTIONAL | sys::SCRIPT_TYPE_ARRAY | sys::SCRIPT_TYPE_SET => {
            if key.is_some() {
                return Err(local_error(
                    "compose_container",
                    ScriptErrorCode::InvalidArgument,
                    "non-map container composition does not accept a key codec",
                ));
            }
            ptr::null()
        }
        other => {
            return Err(local_error(
                "compose_container",
                ScriptErrorCode::UnsupportedType,
                &format!("kind {other} is not a composable container"),
            ));
        }
    };
    let bindings = bindings_or_unavailable("compose_container")?;
    let mut out = ptr::null();
    let mut error = sys::RsValueError::default();
    // SAFETY: Child codecs are host-owned handles validated by the host binding
    // before any dereference; the output/error pointers are valid for the call.
    let ok = unsafe {
        (bindings.compose_container_owned)(
            kind,
            element.as_ptr(),
            key_ptr,
            current_owner_token(),
            &mut out,
            &mut error,
        )
    };
    if !ok {
        return Err(codec_failure("compose_container", &error));
    }
    if out.is_null() {
        return Err(local_error(
            "compose_container",
            ScriptErrorCode::Rejected,
            "host returned a null composed container codec",
        ));
    }
    value_codec_from_pointer_with_bindings("compose_container", &bindings, out)
}

/// Compose a struct codec from a host-defined field table.
///
/// The composed node is owned by the active module/entry arena or the calling
/// module token; field codecs may come from other live owners and are validated
/// by the host before any dereference. A field codec from an unloaded owner
/// fails with `ScriptErrorCode::Rejected`.
///
/// # Safety
/// Every field's `codec` must be null or point to a live or stale host codec
/// handle previously produced by the host binding, and every non-null `name`
/// must point to a NUL-terminated string that remains valid for this call.
/// `offset` must be non-negative and aligned for the field's codec. The host
/// validates codec membership before copying and borrows the field table and
/// strings only for the duration of the call.
pub unsafe fn compose_struct(fields: &[sys::RsValueStructField]) -> ScriptResult<ValueCodec> {
    let count = i32::try_from(fields.len()).map_err(|_| {
        local_error(
            "compose_struct",
            ScriptErrorCode::InvalidArgument,
            "struct field count exceeds i32",
        )
    })?;
    let bindings = bindings_or_unavailable("compose_struct")?;
    let mut out = ptr::null();
    let mut error = sys::RsValueError::default();
    let fields_ptr = if fields.is_empty() {
        ptr::null()
    } else {
        fields.as_ptr()
    };
    // SAFETY: The caller guarantees the nested pointers and strings remain
    // valid; the slice stays live for the duration of this call.
    let ok = unsafe {
        (bindings.compose_struct_owned)(
            fields_ptr,
            count,
            current_owner_token(),
            &mut out,
            &mut error,
        )
    };
    if !ok {
        return Err(codec_failure("compose_struct", &error));
    }
    if out.is_null() {
        return Err(local_error(
            "compose_struct",
            ScriptErrorCode::Rejected,
            "host returned a null composed struct codec",
        ));
    }
    value_codec_from_pointer_with_bindings("compose_struct", &bindings, out)
}

/// Read a value from a slot.
///
/// Codec handles are validated by the host before dereference; stale handles
/// from unloaded/reset owners fail with `ScriptErrorCode::Rejected`.
///
/// # Safety
/// `slot.data` must point to at least `slot.size` readable bytes (when
/// `slot.size` is non-zero) aligned for the resolved codec; it must satisfy the
/// codec's storage format and remain valid for the call. If `out.out_text` is
/// non-null, it must be writable for `out.capacity + 1` bytes (including the
/// trailing NUL) and `out.capacity` must not be negative. `context` and any
/// referenced codec/descriptor pointers must be valid for the call.
pub unsafe fn read_value(
    context: &sys::RsValueContext,
    slot: &sys::RsValueSlot,
    out: &mut sys::RsValuePayload,
) -> ScriptResult<()> {
    if !out.out_text.is_null() && out.capacity < 0 {
        return Err(local_slot_error(
            "read_value",
            context,
            ScriptErrorCode::InvalidArgument,
            "text output capacity is negative",
        ));
    }
    precheck_slot("read_value", context, slot, ptr::null())?;
    let bindings = bindings_or_unavailable("read_value")?;
    let mut error = sys::RsValueError::default();
    // SAFETY: The caller upholds the slot/codec lifetime and alignment contract.
    let ok = unsafe {
        (bindings.read_value)(context, slot, out as *mut sys::RsValuePayload, &mut error)
    };
    if !ok {
        return Err(codec_failure("read_value", &error));
    }
    Ok(())
}

/// Write a value into a slot.
///
/// # Safety
/// `slot.data` must point to at least `slot.size` writable bytes (when non-zero)
/// aligned for the resolved codec and valid for the call. Payload string
/// pointers must be NUL-terminated or null as required by the resolved codec.
/// `context` and referenced codec/descriptor pointers must remain valid.
pub unsafe fn write_value(
    context: &sys::RsValueContext,
    slot: &mut sys::RsValueSlot,
    value: &sys::RsValuePayload,
) -> ScriptResult<()> {
    precheck_slot("write_value", context, slot, ptr::null())?;
    let bindings = bindings_or_unavailable("write_value")?;
    let mut error = sys::RsValueError::default();
    // SAFETY: The caller upholds the writable slot contract for this call.
    let ok = unsafe {
        (bindings.write_value)(context, slot as *mut sys::RsValueSlot, value, &mut error)
    };
    if !ok {
        return Err(codec_failure("write_value", &error));
    }
    Ok(())
}

/// Clone a value from one slot into another.
///
/// # Safety
/// `source.data` must be readable per its codec; `destination.data` must be
/// writable for at least `destination.size` bytes aligned for the resolved
/// codec. Both slots must remain valid during the call and must not alias
/// unless the resolved codec explicitly supports it.
pub unsafe fn clone_value(
    context: &sys::RsValueContext,
    source: &sys::RsValueSlot,
    destination: &mut sys::RsValueSlot,
) -> ScriptResult<()> {
    precheck_slot("clone_value", context, source, ptr::null())?;
    let codec_override = if !context.codec.is_null() {
        context.codec
    } else if !source.codec.is_null() {
        source.codec
    } else {
        destination.codec
    };
    precheck_slot("clone_value", context, destination, codec_override)?;
    let bindings = bindings_or_unavailable("clone_value")?;
    let mut error = sys::RsValueError::default();
    // SAFETY: The caller upholds source/destination validity and non-aliasing.
    let ok = unsafe {
        (bindings.clone_value)(context, source, destination as *mut sys::RsValueSlot, &mut error)
    };
    if !ok {
        return Err(codec_failure("clone_value", &error));
    }
    Ok(())
}

/// Return the fixed storage size or text byte length for a slot.
///
/// # Safety
/// `slot.data` must be readable according to the resolved codec for the call.
pub unsafe fn value_size(
    context: &sys::RsValueContext,
    slot: &sys::RsValueSlot,
) -> ScriptResult<i32> {
    precheck_slot("value_size", context, slot, ptr::null())?;
    let bindings = bindings_or_unavailable("value_size")?;
    let mut size = -1_i32;
    let mut error = sys::RsValueError::default();
    // SAFETY: The pointer/out parameters stay valid for the call.
    let ok = unsafe { (bindings.get_value_size)(context, slot, &mut size, &mut error) };
    if !ok {
        return Err(codec_failure("value_size", &error));
    }
    if size < 0 {
        return Err(local_error(
            "value_size",
            ScriptErrorCode::Rejected,
            "host returned a negative value size without an error",
        ));
    }
    Ok(size)
}

/// Perform a generic container operation.
///
/// # Safety
/// `slot` must reference a live canonical container header of the resolved
/// codec (or host-managed storage); any `request.entry` / `request.key` slot
/// data must obey the element/key codec contracts for the operation. The
/// container storage must stay live and unaliased for the call.
pub unsafe fn container_op(
    context: &sys::RsValueContext,
    slot: &sys::RsValueSlot,
    request: &mut sys::RsValueContainerRequest,
) -> ScriptResult<()> {
    precheck_slot("container_op", context, slot, ptr::null())?;
    let bindings = bindings_or_unavailable("container_op")?;
    let mut error = sys::RsValueError::default();
    // SAFETY: Request/slot pointers stay valid for the call.
    let ok = unsafe {
        (bindings.container_op)(
            context,
            slot,
            request as *mut sys::RsValueContainerRequest,
            &mut error,
        )
    };
    if !ok {
        return Err(codec_failure("container_op", &error));
    }
    Ok(())
}

/// Validate a raw codec pointer and its child tree.
///
/// # Safety
/// `codec` must be null or a host-supplied codec pointer; the host validates
/// membership of every reachable node before dereference, so stale pointers
/// produce an explicit error rather than undefined behavior.
pub unsafe fn validate_raw(codec: *const sys::RsValueCodec) -> ScriptResult<()> {
    let bindings = bindings_or_unavailable("validate")?;
    let mut error = sys::RsValueError::default();
    // SAFETY: The host binding performs non-dereferencing membership validation
    // of the codec tree; null is handled with a structured error.
    let ok = unsafe { (bindings.validate)(codec, &mut error) };
    if !ok {
        return Err(codec_failure("validate", &error));
    }
    Ok(())
}

/// Validate a codec wrapper and its child tree.
///
/// Returns `ScriptErrorCode::Rejected` if the owner module/arena has been
/// unloaded or reset; metadata accessors on the wrapper remain safe.
pub fn validate(codec: &ValueCodec) -> ScriptResult<()> {
    // SAFETY: The wrapper holds a host codec pointer; host validation rejects
    // stale pointers without dereferencing.
    unsafe { validate_raw(codec.as_ptr()) }
}

/// Reset every codec arena owned by the active host.
///
/// This includes the host-shared fallback arena plus all module and entry
/// arenas; it preserves the legacy host-wide reset scope for compatibility.
/// Builtin codecs remain valid. All previously returned composed
/// [`ValueCodec`] handles fail subsequent operations with
/// `ScriptErrorCode::Rejected`, while cached metadata accessors stay safe.
pub fn reset_registry() -> ScriptResult<()> {
    let bindings = bindings_or_unavailable("reset_registry")?;
    // SAFETY: The binding takes no arguments and only resets host-owned storage.
    if unsafe { (bindings.reset_registry)() } {
        Ok(())
    } else {
        Err(local_error(
            "reset_registry",
            ScriptErrorCode::Rejected,
            "host rejected value codec registry reset",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use core::ffi::{c_char, c_void};
    use std::cell::RefCell;
    use std::collections::HashMap;

    use crate::binds::bridge_test_support::with_codec_bindings;

    struct BuiltinCodec(sys::RsValueCodec);
    // SAFETY: Test-only immutable record with static null pointers and no
    // interior mutability; it is never written after initialization.
    unsafe impl Sync for BuiltinCodec {}

    static BUILTIN_CODEC: BuiltinCodec = BuiltinCodec(sys::RsValueCodec {
        kind: sys::SCRIPT_TYPE_INT32,
        size: 4,
        alignment: 4,
        flags: VALUE_CODEC_FLAG_LEAF,
        read: None,
        write: None,
        clone: None,
        container: None,
        element: ptr::null(),
        key: ptr::null(),
        struct_layout: ptr::null(),
        payload_offset: 0,
    });

    thread_local! {
        static MOCK_MODE: Cell<u8> = const { Cell::new(0) };
    }

    fn with_mode<T>(mode: u8, test: impl FnOnce() -> T) -> T {
        let previous = MOCK_MODE.with(Cell::get);
        MOCK_MODE.with(|slot| slot.set(mode));
        let result = test();
        MOCK_MODE.with(|slot| slot.set(previous));
        result
    }

    unsafe fn set_error(
        error: *mut sys::RsValueError,
        code: i32,
        message: &'static [u8],
        index: i32,
    ) -> bool {
        if !error.is_null() {
            // SAFETY: Caller provided a writable error output (or null).
            unsafe {
                (*error).code = code;
                (*error).message = message.as_ptr().cast::<c_char>();
                (*error).index = index;
            }
        }
        false
    }

    unsafe fn apply_mock_mode(error: *mut sys::RsValueError) -> bool {
        match MOCK_MODE.with(Cell::get) {
            0 => true,
            1 => unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"requested value kind does not match the selected codec.\0",
                    2,
                )
            },
            2 => unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"unsupported codec operation.\0",
                    -1,
                )
            },
            3 => unsafe {
                set_error(error, sys::RESULT_ENTRY_FAILED, b"value conversion failed.\0", 1)
            },
            _ => unsafe {
                set_error(error, sys::RESULT_INVALID_ARGUMENT, b"slot data is null.\0", -1)
            },
        }
    }

    unsafe extern "C" fn mock_get_builtin(
        kind: u32,
        out: *mut *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        if kind == sys::SCRIPT_TYPE_INT32 {
            if !out.is_null() {
                // SAFETY: out is a writable output pointer.
                unsafe { *out = &BUILTIN_CODEC.0 };
            }
            return true;
        }
        // SAFETY: error is checked inside set_error.
        unsafe {
            set_error(error, sys::RESULT_INVALID_ARGUMENT, b"unknown value codec kind.\0", -1)
        }
    }

    unsafe extern "C" fn mock_compose_container(
        _kind: u32,
        _element: *const sys::RsValueCodec,
        _key: *const sys::RsValueCodec,
        out: *mut *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error is writable or null.
        if !unsafe { apply_mock_mode(error) } {
            return false;
        }
        if !out.is_null() {
            // SAFETY: out is a writable output pointer.
            unsafe { *out = &BUILTIN_CODEC.0 };
        }
        true
    }

    unsafe extern "C" fn mock_compose_struct(
        _fields: *const sys::RsValueStructField,
        count: i32,
        out: *mut *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        if count < 0 {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"struct composition input is malformed.\0",
                    -1,
                )
            };
        }
        if !out.is_null() {
            // SAFETY: out is a writable output pointer.
            unsafe { *out = &BUILTIN_CODEC.0 };
        }
        true
    }

    unsafe extern "C" fn mock_read_value(
        _context: *const sys::RsValueContext,
        slot: *const sys::RsValueSlot,
        out: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error is writable or null.
        if !unsafe { apply_mock_mode(error) } {
            return false;
        }
        if slot.is_null() || out.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"read requires context, slot and payload.\0",
                    -1,
                )
            };
        }
        // SAFETY: Caller supplied valid slot/payload pointers.
        let data = unsafe { (*slot).data };
        if data.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(error, sys::RESULT_ENTRY_FAILED, b"value slot data is null.\0", -1)
            };
        }
        // SAFETY: out is valid and writable.
        unsafe {
            (*out).bits = 77;
            (*out).number = 7.0;
            (*out).is_set = true;
        }
        true
    }

    unsafe extern "C" fn mock_write_value(
        _context: *const sys::RsValueContext,
        _slot: *mut sys::RsValueSlot,
        _value: *const sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error is writable or null.
        unsafe { apply_mock_mode(error) }
    }

    unsafe extern "C" fn mock_clone_value(
        _context: *const sys::RsValueContext,
        _source: *const sys::RsValueSlot,
        _destination: *mut sys::RsValueSlot,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error is writable or null.
        unsafe { apply_mock_mode(error) }
    }

    unsafe extern "C" fn mock_get_value_size(
        _context: *const sys::RsValueContext,
        _slot: *const sys::RsValueSlot,
        out_size: *mut i32,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error is writable or null.
        if !unsafe { apply_mock_mode(error) } {
            return false;
        }
        if !out_size.is_null() {
            // SAFETY: out_size is a writable output pointer.
            unsafe { *out_size = 4 };
        }
        true
    }

    unsafe extern "C" fn mock_container_op(
        _context: *const sys::RsValueContext,
        _slot: *const sys::RsValueSlot,
        request: *mut sys::RsValueContainerRequest,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error is writable or null.
        if !unsafe { apply_mock_mode(error) } {
            return false;
        }
        if !request.is_null() {
            // SAFETY: request is a writable output structure.
            unsafe { (*request).out_count = 5 };
        }
        true
    }

    unsafe extern "C" fn mock_compose_container_owned(
        kind: u32,
        element: *const sys::RsValueCodec,
        key: *const sys::RsValueCodec,
        _owner_token: u64,
        out: *mut *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error/out pointers follow the mock calling contract.
        unsafe { mock_compose_container(kind, element, key, out, error) }
    }

    unsafe extern "C" fn mock_compose_struct_owned(
        fields: *const sys::RsValueStructField,
        count: i32,
        _owner_token: u64,
        out: *mut *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        // SAFETY: error/out pointers follow the mock calling contract.
        unsafe { mock_compose_struct(fields, count, out, error) }
    }

    unsafe extern "C" fn mock_describe(
        codec: *const sys::RsValueCodec,
        out_kind: *mut u32,
        out_size: *mut i32,
        out_alignment: *mut i32,
        out_flags: *mut u32,
        error: *mut sys::RsValueError,
    ) -> bool {
        if codec.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(error, sys::RESULT_INVALID_ARGUMENT, b"codec node is null.\0", -1)
            };
        }
        if !std::ptr::eq(codec, &BUILTIN_CODEC.0) {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_ENTRY_FAILED,
                    b"codec handle expired or owner module unloaded\0",
                    -1,
                )
            };
        }
        if out_kind.is_null()
            || out_size.is_null()
            || out_alignment.is_null()
            || out_flags.is_null()
        {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"codec describe requires output pointers.\0",
                    -1,
                )
            };
        }
        // SAFETY: output pointers are checked non-null and the builtin is static.
        unsafe {
            *out_kind = BUILTIN_CODEC.0.kind;
            *out_size = BUILTIN_CODEC.0.size;
            *out_alignment = BUILTIN_CODEC.0.alignment;
            *out_flags = BUILTIN_CODEC.0.flags;
        }
        true
    }

    unsafe extern "C" fn mock_validate(
        codec: *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        if codec.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(error, sys::RESULT_INVALID_ARGUMENT, b"codec node is null.\0", -1)
            };
        }
        true
    }

    unsafe extern "C" fn mock_reset() -> bool {
        MOCK_MODE.with(Cell::get) != 5
    }

    static CODEC_BINDS: binds::CodecBindings = binds::CodecBindings {
        get_builtin: mock_get_builtin,
        compose_container_owned: mock_compose_container_owned,
        compose_struct_owned: mock_compose_struct_owned,
        describe: mock_describe,
        read_value: mock_read_value,
        write_value: mock_write_value,
        clone_value: mock_clone_value,
        get_value_size: mock_get_value_size,
        container_op: mock_container_op,
        validate: mock_validate,
        reset_registry: mock_reset,
    };

    fn with_mock<T>(mode: u8, test: impl FnOnce() -> T) -> T {
        with_mode(mode, || with_codec_bindings(&CODEC_BINDS, test))
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum MockOwner {
        HostShared,
        Module(u64),
        Entry(u64),
    }

    #[derive(Default)]
    struct LifecycleState {
        nodes: HashMap<usize, Box<sys::RsValueCodec>>,
        owners: HashMap<usize, MockOwner>,
        #[allow(clippy::vec_box)] // Retains heap addresses observed through stale pointers.
        retired: Vec<Box<sys::RsValueCodec>>,
        scopes: Vec<(u64, u64)>,
    }

    impl LifecycleState {
        fn is_live(&self, ptr: *const sys::RsValueCodec) -> bool {
            if ptr.is_null() {
                return false;
            }
            if std::ptr::eq(ptr, &BUILTIN_CODEC.0) {
                return true;
            }
            self.nodes.contains_key(&(ptr as usize))
        }

        fn resolve_owner(&self, caller_token: u64) -> MockOwner {
            if let Some(&(entry_id, module_token)) = self.scopes.last() {
                if module_token != 0 {
                    return MockOwner::Module(module_token);
                }
                if caller_token != 0 {
                    return MockOwner::Module(caller_token);
                }
                if entry_id != 0 {
                    return MockOwner::Entry(entry_id);
                }
                return MockOwner::HostShared;
            }
            if caller_token != 0 {
                MockOwner::Module(caller_token)
            } else {
                MockOwner::HostShared
            }
        }

        fn validate_tree(&self, ptr: *const sys::RsValueCodec, depth: u32) -> bool {
            if ptr.is_null() || depth > 64 {
                return true;
            }
            if std::ptr::eq(ptr, &BUILTIN_CODEC.0) {
                return true;
            }
            let Some(node) = self.nodes.get(&(ptr as usize)) else {
                return false;
            };
            match node.kind {
                kind if kind == sys::SCRIPT_TYPE_OPTIONAL
                    || kind == sys::SCRIPT_TYPE_ARRAY
                    || kind == sys::SCRIPT_TYPE_SET =>
                {
                    self.validate_tree(node.element, depth + 1)
                }
                kind if kind == sys::SCRIPT_TYPE_MAP => {
                    self.validate_tree(node.key, depth + 1)
                        && self.validate_tree(node.element, depth + 1)
                }
                _ => true,
            }
        }

        fn codec_tree_live(&self, ptr: *const sys::RsValueCodec) -> bool {
            ptr.is_null() || (self.is_live(ptr) && self.validate_tree(ptr, 0))
        }

        // Test-only constructor mirroring the codec node fields.
        #[allow(clippy::too_many_arguments)]
        fn insert_node(
            &mut self,
            kind: u32,
            size: i32,
            alignment: i32,
            flags: u32,
            element: *const sys::RsValueCodec,
            key: *const sys::RsValueCodec,
            owner: MockOwner,
        ) -> *const sys::RsValueCodec {
            let boxed = Box::new(sys::RsValueCodec {
                kind,
                size,
                alignment,
                flags,
                read: None,
                write: None,
                clone: None,
                container: None,
                element,
                key,
                struct_layout: ptr::null(),
                payload_offset: 0,
            });
            let ptr: *const sys::RsValueCodec = &*boxed;
            let node_key = ptr as usize;
            self.nodes.insert(node_key, boxed);
            self.owners.insert(node_key, owner);
            ptr
        }

        fn unload(&mut self, module_token: u64, entry_id: u64) {
            let mut removed = Vec::new();
            for (&ptr, owner) in &self.owners {
                let matches_module = module_token != 0 && *owner == MockOwner::Module(module_token);
                let matches_entry = entry_id != 0 && *owner == MockOwner::Entry(entry_id);
                if matches_module || matches_entry {
                    removed.push(ptr);
                }
            }
            for ptr in removed {
                if let Some(node) = self.nodes.remove(&ptr) {
                    self.retired.push(node);
                }
                self.owners.remove(&ptr);
            }
        }

        fn reset_all(&mut self) {
            self.retired.extend(self.nodes.drain().map(|(_, node)| node));
            self.owners.clear();
        }
    }

    thread_local! {
        static LIFECYCLE: RefCell<LifecycleState> = RefCell::new(LifecycleState::default());
    }

    unsafe fn lifecycle_stale_error(error: *mut sys::RsValueError) -> bool {
        // SAFETY: error is writable or null.
        unsafe {
            set_error(
                error,
                sys::RESULT_ENTRY_FAILED,
                b"codec handle expired or owner module unloaded\0",
                -1,
            )
        }
    }

    unsafe extern "C" fn lifecycle_compose_container(
        kind: u32,
        element: *const sys::RsValueCodec,
        key: *const sys::RsValueCodec,
        owner_token: u64,
        out: *mut *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"container composition requires an output codec pointer.\0",
                    -1,
                )
            };
        }
        // SAFETY: out is writable.
        unsafe { *out = ptr::null() };
        LIFECYCLE.with(|cell| {
            let mut state = cell.borrow_mut();
            if element.is_null() {
                // SAFETY: error is writable or null.
                return unsafe {
                    set_error(
                        error,
                        sys::RESULT_INVALID_ARGUMENT,
                        b"container composition requires an element codec.\0",
                        -1,
                    )
                };
            }
            if !state.codec_tree_live(element) || !state.codec_tree_live(key) {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            }
            let owner = state.resolve_owner(owner_token);
            let node =
                state.insert_node(kind, 24, 8, VALUE_CODEC_FLAG_CONTAINER, element, key, owner);
            // SAFETY: out is writable.
            unsafe { *out = node };
            true
        })
    }

    unsafe extern "C" fn lifecycle_compose_struct(
        fields: *const sys::RsValueStructField,
        count: i32,
        owner_token: u64,
        out: *mut *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"struct composition requires an output codec pointer.\0",
                    -1,
                )
            };
        }
        // SAFETY: out is writable.
        unsafe { *out = ptr::null() };
        if count < 0 || (count > 0 && fields.is_null()) {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"struct composition input is malformed.\0",
                    -1,
                )
            };
        }
        LIFECYCLE.with(|cell| {
            let mut state = cell.borrow_mut();
            for index in 0..count {
                // SAFETY: the caller supplies `count` readable field records.
                let field = unsafe { &*fields.add(index as usize) };
                if field.codec.is_null() {
                    // SAFETY: error is writable or null.
                    return unsafe {
                        set_error(
                            error,
                            sys::RESULT_INVALID_ARGUMENT,
                            b"struct field has no codec.\0",
                            index,
                        )
                    };
                }
                if !state.codec_tree_live(field.codec) {
                    // SAFETY: error is writable or null.
                    return unsafe { lifecycle_stale_error(error) };
                }
            }
            let owner = state.resolve_owner(owner_token);
            let node = state.insert_node(
                sys::SCRIPT_TYPE_STRUCT,
                16,
                8,
                VALUE_CODEC_FLAG_STRUCT,
                ptr::null(),
                ptr::null(),
                owner,
            );
            // SAFETY: out is writable.
            unsafe { *out = node };
            true
        })
    }

    unsafe extern "C" fn lifecycle_describe(
        codec: *const sys::RsValueCodec,
        out_kind: *mut u32,
        out_size: *mut i32,
        out_alignment: *mut i32,
        out_flags: *mut u32,
        error: *mut sys::RsValueError,
    ) -> bool {
        if out_kind.is_null()
            || out_size.is_null()
            || out_alignment.is_null()
            || out_flags.is_null()
        {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"codec describe requires output pointers.\0",
                    -1,
                )
            };
        }
        if codec.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(error, sys::RESULT_INVALID_ARGUMENT, b"codec node is null.\0", -1)
            };
        }
        LIFECYCLE.with(|cell| {
            let state = cell.borrow();
            let metadata = if std::ptr::eq(codec, &BUILTIN_CODEC.0) {
                Some((
                    BUILTIN_CODEC.0.kind,
                    BUILTIN_CODEC.0.size,
                    BUILTIN_CODEC.0.alignment,
                    BUILTIN_CODEC.0.flags,
                ))
            } else {
                state
                    .nodes
                    .get(&(codec as usize))
                    .map(|node| (node.kind, node.size, node.alignment, node.flags))
            };
            let Some((kind, size, alignment, flags)) = metadata else {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            };
            // SAFETY: output pointers are checked non-null.
            unsafe {
                *out_kind = kind;
                *out_size = size;
                *out_alignment = alignment;
                *out_flags = flags;
            }
            true
        })
    }

    unsafe extern "C" fn lifecycle_read_value(
        context: *const sys::RsValueContext,
        slot: *const sys::RsValueSlot,
        out: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        if context.is_null() || slot.is_null() || out.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"read requires context, slot and payload.\0",
                    -1,
                )
            };
        }
        // SAFETY: context and slot are non-null readable structures.
        let (context_codec, slot_codec, data) =
            unsafe { ((*context).codec, (*slot).codec, (*slot).data) };
        LIFECYCLE.with(|cell| {
            let state = cell.borrow();
            if !state.codec_tree_live(context_codec) || !state.codec_tree_live(slot_codec) {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            }
            if data.is_null() {
                // SAFETY: error is writable or null.
                return unsafe {
                    set_error(error, sys::RESULT_ENTRY_FAILED, b"value slot data is null.\0", -1)
                };
            }
            // SAFETY: out is non-null and writable.
            unsafe {
                (*out).bits = 77;
                (*out).number = 7.0;
                (*out).is_set = true;
            }
            true
        })
    }

    unsafe extern "C" fn lifecycle_write_value(
        context: *const sys::RsValueContext,
        slot: *mut sys::RsValueSlot,
        _value: *const sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        if context.is_null() || slot.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"write requires context, slot and payload.\0",
                    -1,
                )
            };
        }
        // SAFETY: context and slot are non-null readable structures.
        let (context_codec, slot_codec) = unsafe { ((*context).codec, (*slot).codec) };
        LIFECYCLE.with(|cell| {
            let state = cell.borrow();
            if !state.codec_tree_live(context_codec) || !state.codec_tree_live(slot_codec) {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            }
            true
        })
    }

    unsafe extern "C" fn lifecycle_clone_value(
        context: *const sys::RsValueContext,
        source: *const sys::RsValueSlot,
        destination: *mut sys::RsValueSlot,
        error: *mut sys::RsValueError,
    ) -> bool {
        if context.is_null() || source.is_null() || destination.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"clone requires context, source and destination.\0",
                    -1,
                )
            };
        }
        // SAFETY: all pointers are non-null readable structures.
        let (context_codec, source_codec, destination_codec) =
            unsafe { ((*context).codec, (*source).codec, (*destination).codec) };
        LIFECYCLE.with(|cell| {
            let state = cell.borrow();
            if !state.codec_tree_live(context_codec)
                || !state.codec_tree_live(source_codec)
                || !state.codec_tree_live(destination_codec)
            {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            }
            true
        })
    }

    unsafe extern "C" fn lifecycle_get_value_size(
        context: *const sys::RsValueContext,
        slot: *const sys::RsValueSlot,
        out_size: *mut i32,
        error: *mut sys::RsValueError,
    ) -> bool {
        if context.is_null() || slot.is_null() || out_size.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"value size requires context, slot and size output.\0",
                    -1,
                )
            };
        }
        // SAFETY: context and slot are non-null readable structures.
        let (context_codec, slot_codec) = unsafe { ((*context).codec, (*slot).codec) };
        LIFECYCLE.with(|cell| {
            let state = cell.borrow();
            if !state.codec_tree_live(context_codec) || !state.codec_tree_live(slot_codec) {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            }
            // SAFETY: out_size is non-null and writable.
            unsafe { *out_size = 4 };
            true
        })
    }

    unsafe extern "C" fn lifecycle_container_op(
        context: *const sys::RsValueContext,
        slot: *const sys::RsValueSlot,
        request: *mut sys::RsValueContainerRequest,
        error: *mut sys::RsValueError,
    ) -> bool {
        if context.is_null() || slot.is_null() || request.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(
                    error,
                    sys::RESULT_INVALID_ARGUMENT,
                    b"container operation requires context, slot and request.\0",
                    -1,
                )
            };
        }
        // SAFETY: all pointers are non-null readable/writable structures.
        let (context_codec, slot_codec, entry_codec, key_codec) = unsafe {
            ((*context).codec, (*slot).codec, (*request).entry.codec, (*request).key.codec)
        };
        LIFECYCLE.with(|cell| {
            let state = cell.borrow();
            if !state.codec_tree_live(context_codec)
                || !state.codec_tree_live(slot_codec)
                || !state.codec_tree_live(entry_codec)
                || !state.codec_tree_live(key_codec)
            {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            }
            // SAFETY: request is non-null and writable.
            unsafe { (*request).out_count = 5 };
            true
        })
    }

    unsafe extern "C" fn lifecycle_validate(
        codec: *const sys::RsValueCodec,
        error: *mut sys::RsValueError,
    ) -> bool {
        if codec.is_null() {
            // SAFETY: error is writable or null.
            return unsafe {
                set_error(error, sys::RESULT_INVALID_ARGUMENT, b"codec node is null.\0", -1)
            };
        }
        LIFECYCLE.with(|cell| {
            let state = cell.borrow();
            if !state.codec_tree_live(codec) {
                // SAFETY: error is writable or null.
                return unsafe { lifecycle_stale_error(error) };
            }
            true
        })
    }

    unsafe extern "C" fn lifecycle_reset() -> bool {
        LIFECYCLE.with(|cell| cell.borrow_mut().reset_all());
        true
    }

    static LIFECYCLE_BINDS: binds::CodecBindings = binds::CodecBindings {
        get_builtin: mock_get_builtin,
        compose_container_owned: lifecycle_compose_container,
        compose_struct_owned: lifecycle_compose_struct,
        describe: lifecycle_describe,
        read_value: lifecycle_read_value,
        write_value: lifecycle_write_value,
        clone_value: lifecycle_clone_value,
        get_value_size: lifecycle_get_value_size,
        container_op: lifecycle_container_op,
        validate: lifecycle_validate,
        reset_registry: lifecycle_reset,
    };

    fn with_lifecycle<T>(test: impl FnOnce() -> T) -> T {
        LIFECYCLE.with(|cell| *cell.borrow_mut() = LifecycleState::default());
        set_test_owner_token(None);
        let result = with_codec_bindings(&LIFECYCLE_BINDS, test);
        set_test_owner_token(None);
        result
    }

    fn lifecycle_begin_scope(module_token: u64, entry_id: u64) {
        LIFECYCLE.with(|cell| cell.borrow_mut().scopes.push((entry_id, module_token)));
    }

    fn lifecycle_end_scope() {
        LIFECYCLE.with(|cell| {
            cell.borrow_mut().scopes.pop();
        });
    }

    fn lifecycle_unload(module_token: u64, entry_id: u64) {
        LIFECYCLE.with(|cell| cell.borrow_mut().unload(module_token, entry_id));
    }

    fn lifecycle_shutdown() {
        LIFECYCLE.with(|cell| cell.borrow_mut().reset_all());
    }

    fn lifecycle_live_count() -> usize {
        LIFECYCLE.with(|cell| cell.borrow().nodes.len())
    }

    fn assert_stale(error: &ScriptError) {
        assert_eq!(error.code(), ScriptErrorCode::Rejected);
        let context = error.context().expect("stale context");
        assert_eq!(context.message, "codec handle expired or owner module unloaded");
        assert_eq!(context.target.as_deref(), Some("value codec"));
    }

    #[test]
    fn codec_bindings_unavailable_without_host() {
        assert_eq!(
            get_builtin(sys::SCRIPT_TYPE_INT32).unwrap_err().code(),
            ScriptErrorCode::BindingsUnavailable
        );
        assert_eq!(reset_registry().unwrap_err().code(), ScriptErrorCode::BindingsUnavailable);
    }

    #[test]
    fn builtin_wrapper_reads_codec_metadata() {
        with_mock(0, || {
            let codec = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            assert_eq!(codec.kind(), sys::SCRIPT_TYPE_INT32);
            assert_eq!(codec.size(), 4);
            assert_eq!(codec.alignment(), 4);
            assert_eq!(codec.flags(), VALUE_CODEC_FLAG_LEAF);
            validate(&codec).expect("valid builtin");
            reset_registry().expect("reset");
        });
    }

    #[test]
    fn compose_container_validates_kind_and_key_shape() {
        with_mock(0, || {
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let array = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("array");
            assert_eq!(array.kind(), sys::SCRIPT_TYPE_INT32);
            assert_eq!(
                compose_container(sys::SCRIPT_TYPE_ARRAY, int, Some(int)).unwrap_err().code(),
                ScriptErrorCode::InvalidArgument
            );
            assert_eq!(
                compose_container(sys::SCRIPT_TYPE_MAP, int, None).unwrap_err().code(),
                ScriptErrorCode::InvalidArgument
            );
            assert!(compose_container(sys::SCRIPT_TYPE_MAP, int, Some(int)).is_ok());
            assert_eq!(
                compose_container(sys::SCRIPT_TYPE_STRING, int, None).unwrap_err().code(),
                ScriptErrorCode::UnsupportedType
            );
        });
    }

    #[test]
    fn slot_prechecks_reject_bad_alignment_capacity_and_null_data() {
        with_mock(0, || {
            let codec = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let context = sys::RsValueContext {
                codec: codec.as_ptr(),
                kind: sys::SCRIPT_TYPE_INT32,
                ..Default::default()
            };
            let mut bytes = [0_u32; 4];
            let misaligned = unsafe { bytes.as_mut_ptr().cast::<u8>().add(1) }.cast::<c_void>();
            let misaligned_slot = sys::RsValueSlot {
                data: misaligned,
                size: 4,
                codec: codec.as_ptr(),
            };
            let mut payload = sys::RsValuePayload::default();
            let error =
                unsafe { read_value(&context, &misaligned_slot, &mut payload) }.unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);
            assert_eq!(
                error.context().map(|context| context.message.as_str()),
                Some("value slot is not aligned for its codec")
            );

            let short_slot = sys::RsValueSlot {
                data: bytes.as_mut_ptr().cast(),
                size: 2,
                codec: codec.as_ptr(),
            };
            let error = unsafe { read_value(&context, &short_slot, &mut payload) }.unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
            assert_eq!(
                error.context().map(|context| context.message.as_str()),
                Some("value slot is smaller than its codec")
            );

            let null_slot = sys::RsValueSlot {
                data: ptr::null_mut(),
                size: 4,
                codec: codec.as_ptr(),
            };
            let error = unsafe { read_value(&context, &null_slot, &mut payload) }.unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);

            let mut negative_capacity = sys::RsValuePayload {
                out_text: bytes.as_mut_ptr().cast(),
                capacity: -1,
                ..sys::RsValuePayload::default()
            };
            let aligned_slot = sys::RsValueSlot {
                data: bytes.as_mut_ptr().cast(),
                size: 4,
                codec: codec.as_ptr(),
            };
            let error =
                unsafe { read_value(&context, &aligned_slot, &mut negative_capacity) }.unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);
            assert_eq!(
                error.context().map(|context| context.message.as_str()),
                Some("text output capacity is negative")
            );
        });
    }

    #[test]
    fn codec_errors_map_result_codes_and_copy_messages() {
        with_mock(0, || {
            let codec = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let mut bytes = [0_i32; 2];
            let slot = sys::RsValueSlot {
                data: bytes.as_mut_ptr().cast(),
                size: 4,
                codec: codec.as_ptr(),
            };
            let context = sys::RsValueContext {
                codec: codec.as_ptr(),
                kind: sys::SCRIPT_TYPE_INT32,
                ..Default::default()
            };

            let unknown = get_builtin(999).unwrap_err();
            assert_eq!(unknown.code(), ScriptErrorCode::UnsupportedType);
            let text = unknown.context().expect("context");
            assert_eq!(text.message, "unknown value codec kind.");
            assert_eq!(text.target.as_deref(), Some("value codec"));
            assert_eq!(text.member.as_deref(), Some("get_builtin"));

            with_mode(1, || {
                let error = unsafe { value_size(&context, &slot) }.unwrap_err();
                assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
                let context = error.context().expect("mismatch context");
                assert_eq!(
                    context.message,
                    "requested value kind does not match the selected codec. (index 2)"
                );
                assert_eq!(context.expected.as_deref(), Some("valid value codec operation"));
                assert_eq!(context.actual.as_deref(), Some("EResult -1"));
            });
            with_mode(2, || {
                let error = unsafe { value_size(&context, &slot) }.unwrap_err();
                assert_eq!(error.code(), ScriptErrorCode::UnsupportedType);
                assert_eq!(
                    error.context().map(|context| context.message.as_str()),
                    Some("unsupported codec operation.")
                );
            });
            with_mode(3, || {
                let error = unsafe { value_size(&context, &slot) }.unwrap_err();
                assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
                let context = error.context().expect("conversion context");
                assert_eq!(context.message, "value conversion failed. (index 1)");
            });
        });
    }

    #[test]
    fn codec_read_write_clone_size_and_container_wrappers() {
        with_mock(0, || {
            let codec = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let context = sys::RsValueContext {
                codec: codec.as_ptr(),
                kind: sys::SCRIPT_TYPE_INT32,
                ..Default::default()
            };
            let mut storage = [0_i32; 2];
            let slot = sys::RsValueSlot {
                data: storage.as_mut_ptr().cast(),
                size: 4,
                codec: codec.as_ptr(),
            };
            let mut payload = sys::RsValuePayload::default();
            unsafe { read_value(&context, &slot, &mut payload) }.expect("read");
            assert_eq!(payload.bits, 77);
            assert_eq!(payload.number, 7.0);
            assert!(payload.is_set);

            let write_payload = sys::RsValuePayload {
                bits: 9,
                number: 9.0,
                ..Default::default()
            };
            let mut write_slot = slot;
            unsafe { write_value(&context, &mut write_slot, &write_payload) }.expect("write");
            let mut destination = sys::RsValueSlot {
                data: unsafe { storage.as_mut_ptr().add(1) }.cast(),
                size: 4,
                codec: codec.as_ptr(),
            };
            unsafe { clone_value(&context, &slot, &mut destination) }.expect("clone");
            assert_eq!(unsafe { value_size(&context, &slot) }.expect("size"), 4);
            let mut request = sys::RsValueContainerRequest::default();
            unsafe { container_op(&context, &slot, &mut request) }.expect("container op");
            assert_eq!(request.out_count, 5);
            let field = sys::RsValueStructField {
                name: c"X".as_ptr(),
                offset: 0,
                codec: codec.as_ptr(),
            };
            let composed = unsafe { compose_struct(&[field]) }.expect("compose struct");
            assert_eq!(composed.kind(), sys::SCRIPT_TYPE_INT32);
            assert!(unsafe { compose_struct(&[]) }.is_ok());
        });
    }

    #[test]
    fn validate_rejects_null_codec_and_reset_failure_is_explicit() {
        with_mock(0, || {
            let error = unsafe { validate_raw(ptr::null()) }.unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);
            assert_eq!(
                error.context().map(|context| context.message.as_str()),
                Some("codec node is null.")
            );
        });
        with_mock(5, || {
            let error = reset_registry().unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                error.context().map(|context| context.message.as_str()),
                Some("host rejected value codec registry reset")
            );
        });
    }

    fn make_context(codec: ValueCodec) -> sys::RsValueContext {
        sys::RsValueContext {
            codec: codec.as_ptr(),
            kind: codec.kind(),
            ..Default::default()
        }
    }

    fn make_slot(codec: ValueCodec, data: *mut c_void, size: i32) -> sys::RsValueSlot {
        sys::RsValueSlot {
            data,
            size,
            codec: codec.as_ptr(),
        }
    }

    #[test]
    fn module_unload_releases_only_that_modules_codecs() {
        with_lifecycle(|| {
            set_test_owner_token(Some(1001));
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let array_a = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("array a");
            assert_eq!(array_a.kind(), sys::SCRIPT_TYPE_ARRAY);
            assert_eq!(array_a.size(), 24);
            assert_eq!(array_a.alignment(), 8);
            assert_eq!(array_a.flags(), VALUE_CODEC_FLAG_CONTAINER);

            set_test_owner_token(Some(2002));
            let int_b = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin b");
            let array_b = compose_container(sys::SCRIPT_TYPE_SET, int_b, None).expect("set b");

            lifecycle_unload(2002, 0);
            assert_eq!(lifecycle_live_count(), 1);

            let mut storage = [0_u64; 8];
            let context_a = make_context(array_a);
            let slot_a = make_slot(array_a, storage.as_mut_ptr().cast(), 24);
            let mut payload = sys::RsValuePayload::default();
            unsafe { read_value(&context_a, &slot_a, &mut payload) }.expect("module A read");
            assert_eq!(payload.bits, 77);
            let mut write_slot = slot_a;
            let write_payload = sys::RsValuePayload::default();
            unsafe { write_value(&context_a, &mut write_slot, &write_payload) }
                .expect("module A write");
            let mut destination =
                make_slot(array_a, unsafe { storage.as_mut_ptr().add(4) }.cast(), 24);
            unsafe { clone_value(&context_a, &slot_a, &mut destination) }.expect("module A clone");
            assert_eq!(unsafe { value_size(&context_a, &slot_a) }.expect("size"), 4);
            let mut request = sys::RsValueContainerRequest::default();
            unsafe { container_op(&context_a, &slot_a, &mut request) }.expect("module A container");
            assert_eq!(request.out_count, 5);
            validate(&array_a).expect("module A validate");

            let context_b = make_context(array_b);
            let mut payload_b = sys::RsValuePayload::default();
            let error = unsafe { read_value(&context_b, &slot_a, &mut payload_b) }.unwrap_err();
            assert_stale(&error);
            assert_eq!(array_b.kind(), sys::SCRIPT_TYPE_SET);
            assert_eq!(array_b.size(), 24);
            assert_eq!(array_b.alignment(), 8);
            assert_eq!(array_b.flags(), VALUE_CODEC_FLAG_CONTAINER);
        });
    }

    #[test]
    fn stale_codec_operations_fail_explicitly_while_metadata_stays_safe() {
        with_lifecycle(|| {
            set_test_owner_token(Some(3003));
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let array = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("array");
            let metadata = (array.kind(), array.size(), array.alignment(), array.flags());
            lifecycle_unload(3003, 0);

            let mut storage = [0_u64; 8];
            let context = make_context(array);
            let slot = make_slot(array, storage.as_mut_ptr().cast(), 24);
            let mut destination =
                make_slot(array, unsafe { storage.as_mut_ptr().add(4) }.cast(), 24);
            let mut payload = sys::RsValuePayload::default();
            assert_stale(&unsafe { read_value(&context, &slot, &mut payload) }.unwrap_err());
            let mut write_slot = slot;
            assert_stale(&unsafe { write_value(&context, &mut write_slot, &payload) }.unwrap_err());
            assert_stale(&unsafe { clone_value(&context, &slot, &mut destination) }.unwrap_err());
            assert_stale(&unsafe { value_size(&context, &slot) }.unwrap_err());
            let mut request = sys::RsValueContainerRequest::default();
            assert_stale(&unsafe { container_op(&context, &slot, &mut request) }.unwrap_err());
            assert_stale(&validate(&array).unwrap_err());

            assert_stale(&compose_container(sys::SCRIPT_TYPE_ARRAY, array, None).unwrap_err());
            let field = sys::RsValueStructField {
                name: c"X".as_ptr(),
                offset: 0,
                codec: array.as_ptr(),
            };
            assert_stale(&unsafe { compose_struct(&[field]) }.unwrap_err());

            assert_eq!(metadata, (array.kind(), array.size(), array.alignment(), array.flags()));
        });
    }

    #[test]
    fn entry_failure_rollback_releases_only_failed_module() {
        with_lifecycle(|| {
            set_test_owner_token(Some(4004));
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let array_a = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("array a");

            // The active entry scope takes precedence over the caller module token.
            set_test_owner_token(Some(9999));
            lifecycle_begin_scope(5005, 7);
            let array_b = compose_container(sys::SCRIPT_TYPE_SET, int, None).expect("entry b");
            lifecycle_end_scope();

            // A token-less module composition falls back to its visible entry scope.
            lifecycle_begin_scope(0, 8);
            set_test_owner_token(Some(0));
            let array_entry =
                compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("tokenless entry");
            lifecycle_end_scope();

            lifecycle_unload(5005, 7);
            lifecycle_unload(0, 8);
            assert_eq!(lifecycle_live_count(), 1);

            let mut storage = [0_u64; 8];
            let context_a = make_context(array_a);
            let slot_a = make_slot(array_a, storage.as_mut_ptr().cast(), 24);
            let mut payload = sys::RsValuePayload::default();
            unsafe { read_value(&context_a, &slot_a, &mut payload) }
                .expect("module A survives rollback");

            let context_b = make_context(array_b);
            let slot_b = make_slot(array_b, storage.as_mut_ptr().cast(), 24);
            assert_stale(&unsafe { read_value(&context_b, &slot_b, &mut payload) }.unwrap_err());
            let context_entry = make_context(array_entry);
            let slot_entry = make_slot(array_entry, storage.as_mut_ptr().cast(), 24);
            assert_stale(
                &unsafe { read_value(&context_entry, &slot_entry, &mut payload) }.unwrap_err(),
            );
            assert_eq!(array_b.kind(), sys::SCRIPT_TYPE_SET);
            assert_eq!(array_entry.kind(), sys::SCRIPT_TYPE_ARRAY);
        });
    }

    #[test]
    fn zero_token_fallback_uses_entry_scope_then_host_shared() {
        with_lifecycle(|| {
            set_test_owner_token(Some(0));
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            lifecycle_begin_scope(0, 55);
            let entry_codec =
                compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("entry codec");
            lifecycle_end_scope();
            let shared_codec =
                compose_container(sys::SCRIPT_TYPE_SET, int, None).expect("shared codec");
            assert_eq!(lifecycle_live_count(), 2);

            lifecycle_unload(0, 55);
            assert_eq!(lifecycle_live_count(), 1);

            let mut storage = [0_u64; 8];
            let context_entry = make_context(entry_codec);
            let slot_entry = make_slot(entry_codec, storage.as_mut_ptr().cast(), 24);
            let mut payload = sys::RsValuePayload::default();
            assert_stale(
                &unsafe { read_value(&context_entry, &slot_entry, &mut payload) }.unwrap_err(),
            );
            let context_shared = make_context(shared_codec);
            let slot_shared = make_slot(shared_codec, storage.as_mut_ptr().cast(), 24);
            unsafe { read_value(&context_shared, &slot_shared, &mut payload) }
                .expect("host-shared codec survives entry rollback");
        });
    }

    #[test]
    fn host_shutdown_and_reset_registry_clear_all_module_arenas() {
        with_lifecycle(|| {
            set_test_owner_token(Some(6006));
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let array_a = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("array a");
            set_test_owner_token(Some(7007));
            let int_b = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin b");
            let array_b = compose_container(sys::SCRIPT_TYPE_SET, int_b, None).expect("set b");
            assert_eq!(lifecycle_live_count(), 2);

            reset_registry().expect("host-wide compatibility reset");
            assert_eq!(lifecycle_live_count(), 0);

            let mut storage = [0_u64; 8];
            for codec in [array_a, array_b] {
                let context = make_context(codec);
                let slot = make_slot(codec, storage.as_mut_ptr().cast(), 24);
                let mut payload = sys::RsValuePayload::default();
                assert_stale(&unsafe { read_value(&context, &slot, &mut payload) }.unwrap_err());
            }
            assert_eq!(array_a.kind(), sys::SCRIPT_TYPE_ARRAY);
            assert_eq!(array_b.kind(), sys::SCRIPT_TYPE_SET);

            set_test_owner_token(Some(6006));
            let int2 = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin after reset");
            let array_a2 = compose_container(sys::SCRIPT_TYPE_ARRAY, int2, None).expect("array a2");
            set_test_owner_token(Some(7007));
            let array_b2 = compose_container(sys::SCRIPT_TYPE_SET, int2, None).expect("set b2");
            assert_eq!(lifecycle_live_count(), 2);

            lifecycle_shutdown();
            assert_eq!(lifecycle_live_count(), 0);
            assert_stale(&validate(&array_a2).unwrap_err());
            assert_stale(&validate(&array_b2).unwrap_err());

            let builtin = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin after shutdown");
            assert_eq!(builtin.kind(), sys::SCRIPT_TYPE_INT32);
            validate(&builtin).expect("builtin survives host shutdown");
        });
    }

    #[test]
    fn cross_owner_composition_fails_explicitly_when_child_owner_unloads() {
        with_lifecycle(|| {
            set_test_owner_token(Some(8008));
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let child_a = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("child a");

            set_test_owner_token(Some(9009));
            let child_b = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("child b");
            let map_b = compose_container(sys::SCRIPT_TYPE_MAP, child_a, Some(child_b))
                .expect("cross-owner map");

            let mut storage = [0_u64; 8];
            let context_map = make_context(map_b);
            let slot_map = make_slot(map_b, storage.as_mut_ptr().cast(), 24);
            let mut payload = sys::RsValuePayload::default();
            unsafe { read_value(&context_map, &slot_map, &mut payload) }
                .expect("cross-owner map works while both owners live");
            validate(&map_b).expect("cross-owner map validates while both live");

            lifecycle_unload(8008, 0);
            assert_eq!(lifecycle_live_count(), 2);
            let mut payload_after = sys::RsValuePayload::default();
            assert_stale(
                &unsafe { read_value(&context_map, &slot_map, &mut payload_after) }.unwrap_err(),
            );
            assert_stale(&validate(&map_b).unwrap_err());
            assert_eq!(map_b.kind(), sys::SCRIPT_TYPE_MAP);

            let context_b = make_context(child_b);
            let slot_b = make_slot(child_b, storage.as_mut_ptr().cast(), 24);
            unsafe { read_value(&context_b, &slot_b, &mut payload_after) }
                .expect("module B child survives module A unload");
        });
    }

    #[test]
    fn local_metadata_cache_cleanup_keeps_shared_reset_semantics() {
        with_lifecycle(|| {
            set_test_owner_token(Some(12012));
            let int = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin");
            let array = compose_container(sys::SCRIPT_TYPE_ARRAY, int, None).expect("array");
            assert!(cached_metadata(array.as_ptr()).is_some());
            assert_eq!(lifecycle_live_count(), 1);

            cleanup();
            assert!(cached_metadata(array.as_ptr()).is_none());
            assert_eq!(lifecycle_live_count(), 1);

            validate(&array).expect("shared node remains valid");
            let mut storage = [0_u64; 8];
            let context = make_context(array);
            let slot = make_slot(array, storage.as_mut_ptr().cast(), 24);
            let mut payload = sys::RsValuePayload::default();
            unsafe { read_value(&context, &slot, &mut payload) }
                .expect("live codec works after local cache cleanup");
            assert_eq!(payload.bits, 77);
            assert!(cached_metadata(array.as_ptr()).is_some());

            lifecycle_unload(12012, 0);
            cleanup();
            assert!(cached_metadata(array.as_ptr()).is_none());
            let mut payload_after = sys::RsValuePayload::default();
            assert_stale(&unsafe { read_value(&context, &slot, &mut payload_after) }.unwrap_err());
            assert_eq!(array.kind(), sys::SCRIPT_TYPE_ARRAY);
            assert_eq!(lifecycle_live_count(), 0);

            set_test_owner_token(Some(13013));
            let int2 = get_builtin(sys::SCRIPT_TYPE_INT32).expect("builtin 2");
            let set = compose_container(sys::SCRIPT_TYPE_SET, int2, None).expect("set");
            assert_eq!(lifecycle_live_count(), 1);
            cleanup();
            cleanup();
            assert_eq!(lifecycle_live_count(), 1);

            reset_registry().expect("shared reset stays explicit");
            assert_eq!(lifecycle_live_count(), 0);
            assert_stale(&validate(&set).unwrap_err());
            assert_eq!(set.kind(), sys::SCRIPT_TYPE_SET);
        });
    }
}
