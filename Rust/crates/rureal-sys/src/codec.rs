//! Data-oriented value codec C ABI mirrors.
//!
//! Layout pins correspond to `Rureal::Interop::ValueCodec` in
//! `Source/Rureal/Public/Interop/RsValueCodec.h`. Every enum stored in these
//! structures has an explicit fixed underlying type on the C++ side
//! (`EScriptTypeKind`/`EResult` are `uint32`/`int32`, `EValueMode` and
//! `ERsContainerOp` are `uint8`), so the Rust mirrors use the same integer
//! widths instead of opaque enum layouts.

use core::ffi::{c_char, c_void};

/// C++ `EValueMode` (`enum class EValueMode : uint8`).
pub type RsValueMode = u8;
/// C++ `ERsContainerOp` (`enum class ERsContainerOp : uint8`).
pub type RsContainerOp = u8;

pub const VALUE_MODE_DEFAULT: RsValueMode = 0;
pub const VALUE_MODE_NUMBER: RsValueMode = 1;
pub const VALUE_MODE_BITS: RsValueMode = 2;
pub const VALUE_MODE_TEXT: RsValueMode = 3;
pub const VALUE_MODE_OBJECT: RsValueMode = 4;
pub const VALUE_MODE_EXACT_BITS: RsValueMode = 5;
pub const VALUE_MODE_EXACT_TEXT: RsValueMode = 6;
pub const VALUE_MODE_PRESENCE: RsValueMode = 7;
pub const VALUE_MODE_EXACT_OBJECT: RsValueMode = 8;

pub const CONTAINER_OP_LENGTH: RsContainerOp = 0;
pub const CONTAINER_OP_RESIZE: RsContainerOp = 1;
pub const CONTAINER_OP_CLEAR: RsContainerOp = 2;
pub const CONTAINER_OP_GET_ENTRY: RsContainerOp = 3;
pub const CONTAINER_OP_SET_ENTRY: RsContainerOp = 4;
pub const CONTAINER_OP_ADD_ENTRY: RsContainerOp = 5;

/// C++ `ECodecFlags` bit definitions.
pub const VALUE_CODEC_FLAG_NONE: u32 = 0;
pub const VALUE_CODEC_FLAG_LEAF: u32 = 1 << 0;
pub const VALUE_CODEC_FLAG_DYNAMIC: u32 = 1 << 1;
pub const VALUE_CODEC_FLAG_CONTAINER: u32 = 1 << 2;
pub const VALUE_CODEC_FLAG_OPTIONAL: u32 = 1 << 3;
pub const VALUE_CODEC_FLAG_STRUCT: u32 = 1 << 4;
pub const VALUE_CODEC_FLAG_DELEGATE: u32 = 1 << 5;
pub const VALUE_CODEC_FLAG_HOST_MANAGED: u32 = 1 << 6;
pub const VALUE_CODEC_FLAG_TEXT: u32 = 1 << 7;

pub type RsValueReadFn = unsafe extern "C" fn(
    *const RsValueContext,
    *const RsValueSlot,
    *mut RsValuePayload,
    *mut RsValueError,
) -> bool;
pub type RsValueWriteFn = unsafe extern "C" fn(
    *const RsValueContext,
    *mut RsValueSlot,
    *const RsValuePayload,
    *mut RsValueError,
) -> bool;
pub type RsValueCloneFn = unsafe extern "C" fn(
    *const RsValueContext,
    *const RsValueSlot,
    *mut RsValueSlot,
    *mut RsValueError,
) -> bool;
pub type RsValueContainerFn = unsafe extern "C" fn(
    *const RsValueContext,
    *const RsValueSlot,
    *mut RsValueContainerRequest,
    *mut RsValueError,
) -> bool;

/// C++ `FRsValueError` (size 32, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueError {
    /// `EResult` (`int32`).
    pub code: i32,
    pub message: *const c_char,
    pub codec: *const RsValueCodec,
    pub index: i32,
}

impl Default for RsValueError {
    fn default() -> Self {
        Self {
            code: crate::RESULT_OK,
            message: core::ptr::null(),
            codec: core::ptr::null(),
            index: -1,
        }
    }
}

impl RsValueError {
    /// Whether the recorded `EResult` is success.
    pub fn is_ok(&self) -> bool {
        self.code == crate::RESULT_OK
    }

    /// Reset to the C++ default state.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// C++ `FRsValueSlot` (size 24, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueSlot {
    pub data: *mut c_void,
    pub size: i32,
    pub codec: *const RsValueCodec,
}

impl Default for RsValueSlot {
    fn default() -> Self {
        Self {
            data: core::ptr::null_mut(),
            size: 0,
            codec: core::ptr::null(),
        }
    }
}

/// C++ `FRsValuePayload` (size 56, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValuePayload {
    pub bits: u64,
    pub number: f64,
    pub object_id: u64,
    pub text: *const c_char,
    pub out_text: *mut c_char,
    pub capacity: i32,
    pub text_length: i32,
    pub count: i32,
    pub is_set: bool,
}

impl Default for RsValuePayload {
    fn default() -> Self {
        Self {
            bits: 0,
            number: 0.0,
            object_id: 0,
            text: core::ptr::null(),
            out_text: core::ptr::null_mut(),
            capacity: 0,
            text_length: -1,
            count: 0,
            is_set: false,
        }
    }
}

impl RsValuePayload {
    /// Reset to the C++ `Clear()` state.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// C++ `FRsValueContext` (size 40, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueContext {
    pub codec: *const RsValueCodec,
    pub kind: u32,
    pub mode: RsValueMode,
    pub descriptor: *const c_void,
    pub host: *const c_void,
    pub index: i32,
    pub access: u32,
}

impl Default for RsValueContext {
    fn default() -> Self {
        Self {
            codec: core::ptr::null(),
            kind: 0,
            mode: VALUE_MODE_DEFAULT,
            descriptor: core::ptr::null(),
            host: core::ptr::null(),
            index: 0,
            access: 0,
        }
    }
}

/// C++ `FRsValueStructField` (size 24, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueStructField {
    pub name: *const c_char,
    pub offset: i32,
    pub codec: *const RsValueCodec,
}

impl Default for RsValueStructField {
    fn default() -> Self {
        Self {
            name: core::ptr::null(),
            offset: 0,
            codec: core::ptr::null(),
        }
    }
}

/// C++ `FRsValueStructLayout` (size 24, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueStructLayout {
    pub fields: *const RsValueStructField,
    pub field_count: i32,
    pub size: i32,
    pub alignment: i32,
}

impl Default for RsValueStructLayout {
    fn default() -> Self {
        Self {
            fields: core::ptr::null(),
            field_count: 0,
            size: 0,
            alignment: 1,
        }
    }
}

/// C++ `FRsValueContainerRequest` (size 72, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueContainerRequest {
    pub op: RsContainerOp,
    pub index: i32,
    pub length: i32,
    /// `PathSide::Value` or `PathSide::Key`.
    pub access: u32,
    pub entry: RsValueSlot,
    pub key: RsValueSlot,
    pub out_count: i32,
}

impl Default for RsValueContainerRequest {
    fn default() -> Self {
        Self {
            op: CONTAINER_OP_LENGTH,
            index: 0,
            length: 0,
            access: 0,
            entry: RsValueSlot::default(),
            key: RsValueSlot::default(),
            out_count: 0,
        }
    }
}

/// C++ `FRsValueCodec` (size 80, align 8).
///
/// C++ stores plain function pointers; on every supported 64-bit target the
/// function pointer size and alignment are 8 bytes, matching `Option<fn>`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueCodec {
    /// `EScriptTypeKind` (`uint32`).
    pub kind: u32,
    pub size: i32,
    pub alignment: i32,
    pub flags: u32,
    pub read: Option<RsValueReadFn>,
    pub write: Option<RsValueWriteFn>,
    pub clone: Option<RsValueCloneFn>,
    pub container: Option<RsValueContainerFn>,
    pub element: *const RsValueCodec,
    pub key: *const RsValueCodec,
    pub struct_layout: *const RsValueStructLayout,
    pub payload_offset: i32,
}

impl Default for RsValueCodec {
    fn default() -> Self {
        Self {
            kind: 0,
            size: 0,
            alignment: 1,
            flags: VALUE_CODEC_FLAG_NONE,
            read: None,
            write: None,
            clone: None,
            container: None,
            element: core::ptr::null(),
            key: core::ptr::null(),
            struct_layout: core::ptr::null(),
            payload_offset: 0,
        }
    }
}

/// C++ `FRsValueText` (size 16, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueText {
    pub data: *mut c_char,
    pub length: i32,
    pub capacity: i32,
}

impl Default for RsValueText {
    fn default() -> Self {
        Self {
            data: core::ptr::null_mut(),
            length: 0,
            capacity: 0,
        }
    }
}

/// C++ `FRsValueContainer` (size 24, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueContainer {
    pub storage: *mut c_void,
    pub count: i32,
    pub capacity: i32,
    pub stride: i32,
    pub reserved: i32,
}

impl Default for RsValueContainer {
    fn default() -> Self {
        Self {
            storage: core::ptr::null_mut(),
            count: 0,
            capacity: 0,
            stride: 0,
            reserved: 0,
        }
    }
}

/// C++ `FRsValueDelegate` (size 16, align 8).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RsValueDelegate {
    pub target_id: u64,
    pub function_name: *const c_char,
}

impl Default for RsValueDelegate {
    fn default() -> Self {
        Self {
            target_id: 0,
            function_name: core::ptr::null(),
        }
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use core::mem::{align_of, offset_of, size_of};

    use super::*;

    #[test]
    fn codec_struct_sizes_and_alignment_match_cpp() {
        assert_eq!(size_of::<RsValueError>(), 32);
        assert_eq!(align_of::<RsValueError>(), 8);
        assert_eq!(offset_of!(RsValueError, code), 0);
        assert_eq!(offset_of!(RsValueError, message), 8);
        assert_eq!(offset_of!(RsValueError, codec), 16);
        assert_eq!(offset_of!(RsValueError, index), 24);

        assert_eq!(size_of::<RsValueSlot>(), 24);
        assert_eq!(align_of::<RsValueSlot>(), 8);
        assert_eq!(offset_of!(RsValueSlot, data), 0);
        assert_eq!(offset_of!(RsValueSlot, size), 8);
        assert_eq!(offset_of!(RsValueSlot, codec), 16);

        assert_eq!(size_of::<RsValuePayload>(), 56);
        assert_eq!(align_of::<RsValuePayload>(), 8);
        assert_eq!(offset_of!(RsValuePayload, bits), 0);
        assert_eq!(offset_of!(RsValuePayload, number), 8);
        assert_eq!(offset_of!(RsValuePayload, object_id), 16);
        assert_eq!(offset_of!(RsValuePayload, text), 24);
        assert_eq!(offset_of!(RsValuePayload, out_text), 32);
        assert_eq!(offset_of!(RsValuePayload, capacity), 40);
        assert_eq!(offset_of!(RsValuePayload, text_length), 44);
        assert_eq!(offset_of!(RsValuePayload, count), 48);
        assert_eq!(offset_of!(RsValuePayload, is_set), 52);

        assert_eq!(size_of::<RsValueContext>(), 40);
        assert_eq!(align_of::<RsValueContext>(), 8);
        assert_eq!(offset_of!(RsValueContext, codec), 0);
        assert_eq!(offset_of!(RsValueContext, kind), 8);
        assert_eq!(offset_of!(RsValueContext, mode), 12);
        assert_eq!(offset_of!(RsValueContext, descriptor), 16);
        assert_eq!(offset_of!(RsValueContext, host), 24);
        assert_eq!(offset_of!(RsValueContext, index), 32);
        assert_eq!(offset_of!(RsValueContext, access), 36);

        assert_eq!(size_of::<RsValueStructField>(), 24);
        assert_eq!(align_of::<RsValueStructField>(), 8);
        assert_eq!(offset_of!(RsValueStructField, name), 0);
        assert_eq!(offset_of!(RsValueStructField, offset), 8);
        assert_eq!(offset_of!(RsValueStructField, codec), 16);

        assert_eq!(size_of::<RsValueStructLayout>(), 24);
        assert_eq!(align_of::<RsValueStructLayout>(), 8);
        assert_eq!(offset_of!(RsValueStructLayout, fields), 0);
        assert_eq!(offset_of!(RsValueStructLayout, field_count), 8);
        assert_eq!(offset_of!(RsValueStructLayout, size), 12);
        assert_eq!(offset_of!(RsValueStructLayout, alignment), 16);

        assert_eq!(size_of::<RsValueContainerRequest>(), 72);
        assert_eq!(align_of::<RsValueContainerRequest>(), 8);
        assert_eq!(offset_of!(RsValueContainerRequest, op), 0);
        assert_eq!(offset_of!(RsValueContainerRequest, index), 4);
        assert_eq!(offset_of!(RsValueContainerRequest, length), 8);
        assert_eq!(offset_of!(RsValueContainerRequest, access), 12);
        assert_eq!(offset_of!(RsValueContainerRequest, entry), 16);
        assert_eq!(offset_of!(RsValueContainerRequest, key), 40);
        assert_eq!(offset_of!(RsValueContainerRequest, out_count), 64);

        assert_eq!(size_of::<RsValueCodec>(), 80);
        assert_eq!(align_of::<RsValueCodec>(), 8);
        assert_eq!(offset_of!(RsValueCodec, kind), 0);
        assert_eq!(offset_of!(RsValueCodec, size), 4);
        assert_eq!(offset_of!(RsValueCodec, alignment), 8);
        assert_eq!(offset_of!(RsValueCodec, flags), 12);
        assert_eq!(offset_of!(RsValueCodec, read), 16);
        assert_eq!(offset_of!(RsValueCodec, write), 24);
        assert_eq!(offset_of!(RsValueCodec, clone), 32);
        assert_eq!(offset_of!(RsValueCodec, container), 40);
        assert_eq!(offset_of!(RsValueCodec, element), 48);
        assert_eq!(offset_of!(RsValueCodec, key), 56);
        assert_eq!(offset_of!(RsValueCodec, struct_layout), 64);
        assert_eq!(offset_of!(RsValueCodec, payload_offset), 72);

        assert_eq!(size_of::<RsValueText>(), 16);
        assert_eq!(align_of::<RsValueText>(), 8);
        assert_eq!(size_of::<RsValueContainer>(), 24);
        assert_eq!(align_of::<RsValueContainer>(), 8);
        assert_eq!(size_of::<RsValueDelegate>(), 16);
        assert_eq!(align_of::<RsValueDelegate>(), 8);
    }

    #[test]
    fn defaults_match_cpp_member_initializers() {
        let error = RsValueError::default();
        assert!(error.is_ok());
        assert_eq!(error.index, -1);
        let payload = RsValuePayload::default();
        assert_eq!(payload.text_length, -1);
        assert_eq!(RsValueStructLayout::default().alignment, 1);
        assert_eq!(RsValueCodec::default().alignment, 1);
        assert_eq!(RsValueContext::default().mode, VALUE_MODE_DEFAULT);
        assert_eq!(RsValueContainerRequest::default().op, CONTAINER_OP_LENGTH);
    }
}
