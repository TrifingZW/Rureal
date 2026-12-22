//! Layout pins for the C++ `FRsValueCodec` family mirrors.

#![cfg(target_pointer_width = "64")]

use core::mem::{align_of, offset_of, size_of};

use rureal_sys::*;

#[test]
fn codec_structs_match_cpp_sizes_and_offsets() {
    assert_eq!(size_of::<RsValueError>(), 32);
    assert_eq!(align_of::<RsValueError>(), 8);
    assert_eq!(offset_of!(RsValueError, code), 0);
    assert_eq!(offset_of!(RsValueError, message), 8);
    assert_eq!(offset_of!(RsValueError, codec), 16);
    assert_eq!(offset_of!(RsValueError, index), 24);

    assert_eq!(size_of::<RsValueSlot>(), 24);
    assert_eq!(offset_of!(RsValueSlot, data), 0);
    assert_eq!(offset_of!(RsValueSlot, size), 8);
    assert_eq!(offset_of!(RsValueSlot, codec), 16);

    assert_eq!(size_of::<RsValuePayload>(), 56);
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
    assert_eq!(offset_of!(RsValueContext, codec), 0);
    assert_eq!(offset_of!(RsValueContext, kind), 8);
    assert_eq!(offset_of!(RsValueContext, mode), 12);
    assert_eq!(offset_of!(RsValueContext, descriptor), 16);
    assert_eq!(offset_of!(RsValueContext, host), 24);
    assert_eq!(offset_of!(RsValueContext, index), 32);
    assert_eq!(offset_of!(RsValueContext, access), 36);

    assert_eq!(size_of::<RsValueStructField>(), 24);
    assert_eq!(offset_of!(RsValueStructField, name), 0);
    assert_eq!(offset_of!(RsValueStructField, offset), 8);
    assert_eq!(offset_of!(RsValueStructField, codec), 16);

    assert_eq!(size_of::<RsValueStructLayout>(), 24);
    assert_eq!(offset_of!(RsValueStructLayout, fields), 0);
    assert_eq!(offset_of!(RsValueStructLayout, field_count), 8);
    assert_eq!(offset_of!(RsValueStructLayout, size), 12);
    assert_eq!(offset_of!(RsValueStructLayout, alignment), 16);

    assert_eq!(size_of::<RsValueContainerRequest>(), 72);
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
    assert_eq!(size_of::<RsValueContainer>(), 24);
    assert_eq!(size_of::<RsValueDelegate>(), 16);
}

#[test]
fn codec_defaults_and_mode_constants_match_cpp() {
    assert_eq!(RsValueError::default().index, -1);
    assert!(RsValueError::default().is_ok());
    assert_eq!(RsValuePayload::default().text_length, -1);
    assert_eq!(RsValueStructLayout::default().alignment, 1);
    assert_eq!(RsValueCodec::default().alignment, 1);
    assert_eq!(VALUE_MODE_DEFAULT, 0);
    assert_eq!(VALUE_MODE_NUMBER, 1);
    assert_eq!(VALUE_MODE_BITS, 2);
    assert_eq!(VALUE_MODE_TEXT, 3);
    assert_eq!(VALUE_MODE_OBJECT, 4);
    assert_eq!(VALUE_MODE_EXACT_BITS, 5);
    assert_eq!(VALUE_MODE_EXACT_TEXT, 6);
    assert_eq!(VALUE_MODE_PRESENCE, 7);
    assert_eq!(VALUE_MODE_EXACT_OBJECT, 8);
    assert_eq!(CONTAINER_OP_LENGTH, 0);
    assert_eq!(CONTAINER_OP_RESIZE, 1);
    assert_eq!(CONTAINER_OP_CLEAR, 2);
    assert_eq!(CONTAINER_OP_GET_ENTRY, 3);
    assert_eq!(CONTAINER_OP_SET_ENTRY, 4);
    assert_eq!(CONTAINER_OP_ADD_ENTRY, 5);
}
