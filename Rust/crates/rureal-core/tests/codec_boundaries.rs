//! Boundary and adversarial tests for the pure-Rust codec/conversion layer.
//!
//! These tests are host-independent and Miri-eligible: they only use raw
//! pointers into aligned local slot buffers, with no `rureal-sys` host calls.
//! Every error assertion checks both the stable `ScriptErrorCode` and the
//! presence/shape of diagnostic context.

use core::ffi::c_void;
use core::ptr;

use rureal_core::script::types::{
    CallContext, ContainerKind, DelegateKind, FfiType, FromScript, ObjectRefKind, ScalarKind,
    ScriptFfi, ScriptShape, ScriptStr, ScriptType, StringEncoding, ToScript,
};
use rureal_core::{ScriptErrorCode, ScriptResult};

const SLOT_SIZE: usize = 4096;
const TAIL_SENTINEL: u8 = 0xA5;

/// 8-byte aligned slot buffer used for every codec read/write.
#[repr(align(8))]
struct Slot {
    bytes: [u8; SLOT_SIZE],
}

impl Slot {
    fn new() -> Self {
        Self {
            bytes: [0; SLOT_SIZE],
        }
    }

    fn filled(fill: u8) -> Self {
        Self {
            bytes: [fill; SLOT_SIZE],
        }
    }

    fn as_ptr(&self) -> *const c_void {
        self.bytes.as_ptr().cast::<c_void>()
    }

    fn as_mut_ptr(&mut self) -> *mut c_void {
        self.bytes.as_mut_ptr().cast::<c_void>()
    }
}

fn ctx(size: usize) -> CallContext {
    CallContext::new().with_slot_size(size)
}

fn write_exact<F: ScriptFfi>(value: &F) -> (Slot, usize) {
    let size = value.encoded_size();
    assert!(size <= SLOT_SIZE, "encoded size {size} exceeds test slot");
    let mut slot = Slot::new();
    let context =
        CallContext::new().with_slot_size(size).with_expected(<F as ScriptFfi>::ffi_type());
    // SAFETY: slot is 8-byte aligned with SLOT_SIZE readable/writable bytes, and
    // the context declares the exact encoded size.
    unsafe { value.clone_to_ptr(slot.as_mut_ptr(), &context) }.expect("clone_to_ptr");
    (slot, size)
}

fn encoded_bytes<F: ScriptFfi>(value: &F) -> Vec<u8> {
    let (slot, size) = write_exact(value);
    slot.bytes[..size].to_vec()
}

fn decode_with<F: ScriptFfi>(bytes: &[u8], context: &CallContext) -> ScriptResult<F> {
    assert!(bytes.len() <= SLOT_SIZE);
    if let Some(size) = context.slot_size() {
        assert!(size <= SLOT_SIZE, "context size {size} exceeds test slot");
    }
    let mut slot = Slot::new();
    slot.bytes[..bytes.len()].copy_from_slice(bytes);
    // SAFETY: slot is aligned and provides SLOT_SIZE readable bytes; the context
    // never declares more than SLOT_SIZE bytes.
    unsafe { <F as ScriptFfi>::from_ptr(slot.as_ptr(), context) }
}

fn assert_error(error: &rureal_core::ScriptError, code: ScriptErrorCode) {
    assert_eq!(error.code(), code);
    let context = error.context().expect("codec errors must carry diagnostic context");
    assert!(!context.message.is_empty());
}

#[test]
fn ffi_type_metadata_matches_slot_layout() {
    let scalar_rows = [
        (ScalarKind::Bool, 1, false, false, "Bool"),
        (ScalarKind::Int8, 1, true, false, "Int8"),
        (ScalarKind::Int16, 2, true, false, "Int16"),
        (ScalarKind::Int32, 4, true, false, "Int32"),
        (ScalarKind::Int64, 8, true, false, "Int64"),
        (ScalarKind::Uint8, 1, true, false, "Uint8"),
        (ScalarKind::Uint16, 2, true, false, "Uint16"),
        (ScalarKind::Uint32, 4, true, false, "Uint32"),
        (ScalarKind::Uint64, 8, true, false, "Uint64"),
        (ScalarKind::Float, 4, false, true, "Float"),
        (ScalarKind::Double, 8, false, true, "Double"),
    ];
    for (kind, size, is_integer, is_float, name) in scalar_rows {
        assert_eq!(kind.size(), size, "{kind:?}");
        assert_eq!(kind.align(), size, "{kind:?}");
        assert_eq!(kind.is_integer(), is_integer, "{kind:?}");
        assert_eq!(kind.is_float(), is_float, "{kind:?}");
        assert_eq!(kind.name(), name, "{kind:?}");

        let ffi = FfiType::Scalar(kind);
        assert_eq!(ffi.min_slot_size(), size);
        assert_eq!(ffi.align(), size);
        assert_eq!(ffi.name(), name);
    }

    for (ffi, align, min_size, name) in [
        (FfiType::Unit, 1, 0, "Unit"),
        (FfiType::Bool, 1, 1, "Bool"),
        (FfiType::String(StringEncoding::Utf8), 4, 4, "String"),
        (FfiType::String(StringEncoding::Name), 4, 4, "String"),
        (FfiType::ObjectId(ObjectRefKind::Object), 8, 8, "ObjectId"),
        (FfiType::Container(ContainerKind::Array), 4, 4, "Array"),
        (FfiType::Container(ContainerKind::Set), 4, 4, "Set"),
        (FfiType::Container(ContainerKind::Map), 4, 4, "Map"),
        (FfiType::Optional, 1, 1, "Optional"),
        (FfiType::Tuple, 4, 8, "Tuple"),
        (FfiType::Delegate(DelegateKind::Single), 8, 8, "Delegate"),
        (
            FfiType::StructBytes {
                path: "Example.Struct",
                size: 12,
                align: 0,
            },
            1,
            12,
            "Example.Struct",
        ),
        (
            FfiType::StructBytes {
                path: "Example.Struct",
                size: 12,
                align: 8,
            },
            8,
            12,
            "Example.Struct",
        ),
        (
            FfiType::Unsupported {
                code: "E",
                reason: "r",
            },
            1,
            0,
            "Unsupported",
        ),
    ] {
        assert_eq!(ffi.align(), align, "{ffi:?}");
        assert_eq!(ffi.min_slot_size(), min_size, "{ffi:?}");
        assert_eq!(ffi.name(), name, "{ffi:?}");
    }

    assert_eq!(<i32 as ScriptType>::shape(), &ScriptShape::scalar(ScalarKind::Int32));
    assert_eq!(<bool as ScriptType>::shape(), &ScriptShape::scalar(ScalarKind::Bool));
    assert_eq!(<String as ScriptType>::shape(), &ScriptShape::string(StringEncoding::Utf8));
    assert_eq!(
        <Vec<i32> as ScriptType>::shape(),
        &ScriptShape::array(<i32 as ScriptType>::shape())
    );
    assert_eq!(
        <Option<bool> as ScriptType>::shape(),
        &ScriptShape::optional(<bool as ScriptType>::shape())
    );
    assert_eq!(
        <(i32, String) as ScriptType>::shape(),
        &ScriptShape::tuple2(<i32 as ScriptType>::shape(), <String as ScriptType>::shape())
    );
    assert!(<Vec<Option<String>> as ScriptType>::shape().is_supported());
    assert!(!ScriptShape::unsupported("Example.U", "unsupported").is_supported());
}

#[test]
fn scalar_slot_layout_is_little_endian() {
    assert_eq!(encoded_bytes(&0x1234_i16), vec![0x34, 0x12]);
    assert_eq!(encoded_bytes(&(-2_i16)), vec![0xFE, 0xFF]);
    assert_eq!(encoded_bytes(&0x1234_5678_i32), vec![0x78, 0x56, 0x34, 0x12]);
    assert_eq!(
        encoded_bytes(&0x0123_4567_89AB_CDEF_i64),
        0x0123_4567_89AB_CDEF_u64.to_le_bytes().to_vec()
    );
    assert_eq!(encoded_bytes(&0xABCD_u16), vec![0xCD, 0xAB]);
    assert_eq!(encoded_bytes(&0xDEAD_BEEF_u32), 0xDEAD_BEEF_u32.to_le_bytes().to_vec());
    assert_eq!(
        encoded_bytes(&0x0123_4567_89AB_CDEF_u64),
        0x0123_4567_89AB_CDEF_u64.to_le_bytes().to_vec()
    );
    assert_eq!(encoded_bytes(&0xFF_u8), vec![0xFF]);
    assert_eq!(encoded_bytes(&(-128_i8)), vec![0x80]);
    assert_eq!(encoded_bytes(&true), vec![1]);
    assert_eq!(encoded_bytes(&false), vec![0]);
    assert_eq!(encoded_bytes(&1.0_f32), vec![0x00, 0x00, 0x80, 0x3F]);
    assert_eq!(encoded_bytes(&0.0_f32), vec![0; 4]);
    assert_eq!(encoded_bytes(&(-0.0_f32)), vec![0x00, 0x00, 0x00, 0x80]);
    assert_eq!(encoded_bytes(&(-2.5_f64)), vec![0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0xC0]);
    assert_eq!(encoded_bytes(&0.0_f64), vec![0; 8]);
    assert_eq!(encoded_bytes(&(-0.0_f64)), vec![0, 0, 0, 0, 0, 0, 0, 0x80]);

    assert_eq!(<() as ScriptFfi>::encoded_size(&()), 0);
    let mut slot = Slot::filled(TAIL_SENTINEL);
    let context = ctx(0).with_expected(FfiType::Unit);
    // SAFETY: slot is aligned; Unit requires zero bytes.
    unsafe { ().into_ptr(slot.as_mut_ptr(), &context) }.expect("unit into_ptr");
    assert!(slot.bytes.iter().all(|&byte| byte == TAIL_SENTINEL));
    // SAFETY: slot is aligned; Unit requires zero bytes.
    let unit =
        unsafe { <() as ScriptFfi>::from_ptr(slot.as_ptr(), &context) }.expect("unit from_ptr");
    assert_eq!(unit, ());
}

#[test]
fn empty_values_and_containers_round_trip() {
    let (slot, size) = write_exact(&());
    assert_eq!(size, 0);
    assert!(slot.bytes.iter().all(|&byte| byte == 0));

    let (slot, size) = write_exact(&String::new());
    assert_eq!(size, 4);
    assert_eq!(&slot.bytes[..4], &[0, 0, 0, 0]);
    let empty: String = decode_with(&slot.bytes[..size], &ctx(size)).expect("empty string");
    assert!(empty.is_empty());
    let padded: String = decode_with(&[0, 0, 0, 0, 0xFF], &ctx(5)).expect("padded string");
    assert!(padded.is_empty());
    let err = decode_with::<String>(&slot.bytes[..size], &ctx(3)).expect_err("short string");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let mut short_slot = Slot::new();
    let err = unsafe { String::new().into_ptr(short_slot.as_mut_ptr(), &ctx(3)) }
        .expect_err("short string write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let (slot, size) = write_exact(&Vec::<i32>::new());
    assert_eq!(size, 4);
    assert_eq!(&slot.bytes[..4], &[0, 0, 0, 0]);
    let empty_vec: Vec<i32> = decode_with(&slot.bytes[..size], &ctx(size)).expect("empty vec");
    assert!(empty_vec.is_empty());
    let extra: Vec<i32> = decode_with(&[0, 0, 0, 0, 9, 9], &ctx(6)).expect("empty vec with tail");
    assert!(extra.is_empty());
    let err = decode_with::<Vec<i32>>(&slot.bytes[..size], &ctx(3)).expect_err("short vec");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let (slot, size) = write_exact(&Option::<i32>::None);
    assert_eq!(size, 1);
    assert_eq!(slot.bytes[0], 0);
    assert_eq!(decode_with::<Option<i32>>(&slot.bytes[..size], &ctx(size)).unwrap(), None);
    let err = decode_with::<Option<i32>>(&slot.bytes[..size], &ctx(0)).expect_err("short option");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let (slot, size) = write_exact(&Option::<String>::Some(String::new()));
    assert_eq!(size, 9);
    assert_eq!(&slot.bytes[..9], &[1, 4, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        decode_with::<Option<String>>(&slot.bytes[..size], &ctx(size)).unwrap(),
        Some(String::new())
    );
    let err =
        decode_with::<Option<String>>(&slot.bytes[..size], &ctx(8)).expect_err("short option");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let (slot, size) = write_exact(&vec![(), (), ()]);
    assert_eq!(size, 16);
    assert_eq!(&slot.bytes[..4], &3_u32.to_le_bytes());
    assert!(slot.bytes[4..16].iter().all(|&byte| byte == 0));
    let units: Vec<()> = decode_with(&slot.bytes[..size], &ctx(size)).expect("unit vec");
    assert_eq!(units, vec![(), (), ()]);

    let (slot, size) = write_exact(&Option::<()>::Some(()));
    assert_eq!(size, 5);
    assert_eq!(&slot.bytes[..5], &[1, 0, 0, 0, 0]);
    assert_eq!(decode_with::<Option<()>>(&slot.bytes[..size], &ctx(size)).unwrap(), Some(()));

    let (slot, size) = write_exact(&((), ()));
    assert_eq!(size, 8);
    assert!(slot.bytes[..8].iter().all(|&byte| byte == 0));
    assert_eq!(decode_with::<((), ())>(&slot.bytes[..size], &ctx(size)).unwrap(), ((), ()));
    let err = decode_with::<((), ())>(&slot.bytes[..size], &ctx(7)).expect_err("short tuple");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
}

#[test]
fn string_capacity_and_adversarial_lengths() {
    let max_payload = SLOT_SIZE - 4;
    let huge = "a".repeat(max_payload);
    let mut slot = Slot::filled(TAIL_SENTINEL);
    let full_ctx = ctx(SLOT_SIZE).with_expected(FfiType::String(StringEncoding::Utf8));
    assert_eq!(<String as ScriptFfi>::encoded_size(&huge), SLOT_SIZE);
    // SAFETY: slot holds SLOT_SIZE writable bytes and context declares exactly SLOT_SIZE.
    unsafe { huge.clone_to_ptr(slot.as_mut_ptr(), &full_ctx) }.expect("max string write");
    assert_eq!(&slot.bytes[..4], &(max_payload as u32).to_le_bytes());
    // SAFETY: slot holds SLOT_SIZE readable bytes.
    let decoded = unsafe { <String as ScriptFfi>::from_ptr(slot.as_ptr(), &full_ctx) }
        .expect("max string read");
    assert_eq!(decoded, huge);

    let mut short_slot = Slot::new();
    let err = unsafe { huge.clone_to_ptr(short_slot.as_mut_ptr(), &ctx(SLOT_SIZE - 1)) }
        .expect_err("max string write with short capacity");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = unsafe { <String as ScriptFfi>::from_ptr(slot.as_ptr(), &ctx(SLOT_SIZE - 1)) }
        .expect_err("max string read with short capacity");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    // Length header larger than available payload.
    let mut too_long = Slot::new();
    too_long.bytes[..4].copy_from_slice(&10_u32.to_le_bytes());
    let err = decode_with::<String>(&too_long.bytes[..4], &ctx(4)).expect_err("length beyond slot");
    assert_error(&err, ScriptErrorCode::ConversionFailed);
    let err = decode_with::<String>(&too_long.bytes[..4], &ctx(9)).expect_err("partial payload");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let mut max_header = Slot::new();
    max_header.bytes[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let err = decode_with::<String>(&max_header.bytes[..4], &ctx(8)).expect_err("u32::MAX header");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let err = decode_with::<String>(&[1, 0, 0], &ctx(3)).expect_err("truncated header");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let controls = String::from("\u{0001}\u{0007}\u{001B}\u{007F}");
    let (slot, size) = write_exact(&controls);
    assert_eq!(decode_with::<String>(&slot.bytes[..size], &ctx(size)).unwrap(), controls);

    // Embedded NUL is rejected on encode and decode.
    for text in ["\0", "a\0b", "abc\0"] {
        let mut slot = Slot::new();
        let size = text.len() + 4;
        let expected_ctx = ctx(size);
        let err = unsafe { String::from(text).into_ptr(slot.as_mut_ptr(), &expected_ctx) }
            .expect_err("NUL string write");
        assert_error(&err, ScriptErrorCode::InvalidUtf8);
        assert!(err.context().unwrap().message.contains("NUL"));
        let err = unsafe { ScriptStr::new(text).clone_to_ptr(slot.as_mut_ptr(), &expected_ctx) }
            .expect_err("NUL ScriptStr clone");
        assert_error(&err, ScriptErrorCode::InvalidUtf8);
    }
    let mut nul_payload = Slot::new();
    nul_payload.bytes[..4].copy_from_slice(&1_u32.to_le_bytes());
    nul_payload.bytes[4] = 0;
    let err = decode_with::<String>(&nul_payload.bytes[..5], &ctx(5)).expect_err("NUL payload");
    assert_error(&err, ScriptErrorCode::InvalidUtf8);
    let err = decode_with::<String>(&nul_payload.bytes[..4], &ctx(4))
        .expect_err("length without payload");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let mut payload = Slot::new();
    payload.bytes[..4].copy_from_slice(&3_u32.to_le_bytes());
    payload.bytes[4..7].copy_from_slice(b"a\0b");
    let err = decode_with::<String>(&payload.bytes[..7], &ctx(7)).expect_err("mid NUL payload");
    assert_error(&err, ScriptErrorCode::InvalidUtf8);

    for invalid in [
        &[0xFF][..],
        &[0xFE][..],
        &[0xC0, 0xAF][..],
        &[0xE2, 0x82][..],
        &[0xED, 0xA0, 0x80][..],
        &[0xF4, 0x90, 0x80, 0x80][..],
    ] {
        let mut slot = Slot::new();
        let len = invalid.len() as u32;
        slot.bytes[..4].copy_from_slice(&len.to_le_bytes());
        slot.bytes[4..4 + invalid.len()].copy_from_slice(invalid);
        let total = 4 + invalid.len();
        let err = decode_with::<String>(&slot.bytes[..total], &ctx(total))
            .expect_err("invalid UTF-8 payload");
        assert_error(&err, ScriptErrorCode::InvalidUtf8);
        assert!(err.context().unwrap().message.contains("UTF-8"));
    }
}

#[test]
fn bool_and_option_tag_boundaries() {
    for (byte, expected) in [(0_u8, false), (1_u8, true)] {
        let decoded = decode_with::<bool>(&[byte], &ctx(1)).expect("valid bool byte");
        assert_eq!(decoded, expected);
    }
    for byte in [2_u8, 0x7F, 0xFF] {
        let err = decode_with::<bool>(&[byte], &ctx(1)).expect_err("invalid bool byte");
        assert_error(&err, ScriptErrorCode::ConversionFailed);
    }
    let err = decode_with::<bool>(&[0], &ctx(0)).expect_err("short bool slot");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let mut slot = Slot::new();
    let err = unsafe { true.into_ptr(slot.as_mut_ptr(), &ctx(0)) }.expect_err("short bool write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    assert_eq!(encoded_bytes(&true), vec![1]);
    assert_eq!(encoded_bytes(&false), vec![0]);

    let decoded: Option<i32> = decode_with(&[0], &ctx(1)).expect("valid option none tag");
    assert_eq!(decoded, None);
    let decoded: Option<i32> =
        decode_with(&[0, 0xFF, 0xAA], &ctx(3)).expect("none with shared tail capacity");
    assert_eq!(decoded, None);

    for tag in [2_u8, 0x80, 0xFF] {
        let err = decode_with::<Option<i32>>(&[tag], &ctx(1)).expect_err("invalid option tag");
        assert_error(&err, ScriptErrorCode::ConversionFailed);
    }
    let err = decode_with::<Option<i32>>(&[], &ctx(0)).expect_err("short option slot");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    // Tag 1 with truncated/missing/oversized frames.
    let err = decode_with::<Option<i32>>(&[1], &ctx(1)).expect_err("missing frame header");
    assert_error(&err, ScriptErrorCode::ConversionFailed);
    let err = decode_with::<Option<i32>>(&[1, 4, 0, 0, 0], &ctx(5)).expect_err("missing payload");
    assert_error(&err, ScriptErrorCode::ConversionFailed);
    let err =
        decode_with::<Option<i32>>(&[1, 4, 0, 0, 0, 1, 2], &ctx(7)).expect_err("truncated payload");
    assert_error(&err, ScriptErrorCode::ConversionFailed);
    let err = decode_with::<Option<i32>>(&[1, 0, 0, 0, 0], &ctx(5)).expect_err("empty i32 frame");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let mut huge_frame = [0_u8; 5];
    huge_frame[0] = 1;
    huge_frame[1..5].copy_from_slice(&u32::MAX.to_le_bytes());
    let err = decode_with::<Option<i32>>(&huge_frame, &ctx(5)).expect_err("huge frame length");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let mut valid = Slot::new();
    valid.bytes[0] = 1;
    valid.bytes[1..5].copy_from_slice(&4_u32.to_le_bytes());
    valid.bytes[5..9].copy_from_slice(&0x0102_0304_i32.to_le_bytes());
    assert_eq!(decode_with::<Option<i32>>(&valid.bytes[..9], &ctx(9)).unwrap(), Some(0x0102_0304));

    // Nested decoding propagates inner error codes.
    let mut nested_utf8 = Slot::new();
    nested_utf8.bytes[0] = 1;
    nested_utf8.bytes[1..5].copy_from_slice(&5_u32.to_le_bytes());
    nested_utf8.bytes[5..9].copy_from_slice(&1_u32.to_le_bytes());
    nested_utf8.bytes[9] = 0xFF;
    let err = decode_with::<Option<String>>(&nested_utf8.bytes[..10], &ctx(10))
        .expect_err("nested invalid UTF-8");
    assert_error(&err, ScriptErrorCode::InvalidUtf8);

    let mut nested_bool = Slot::new();
    nested_bool.bytes[0] = 1;
    nested_bool.bytes[1..5].copy_from_slice(&1_u32.to_le_bytes());
    nested_bool.bytes[5] = 2;
    let err = decode_with::<Option<bool>>(&nested_bool.bytes[..6], &ctx(6))
        .expect_err("nested invalid bool");
    assert_error(&err, ScriptErrorCode::ConversionFailed);
}

#[test]
fn container_frame_boundaries() {
    let (slot, size) = write_exact(&Vec::<i32>::new());
    assert_eq!(size, 4);
    assert_eq!(&slot.bytes[..4], &[0, 0, 0, 0]);

    let mut two = Slot::new();
    two.bytes[..4].copy_from_slice(&2_u32.to_le_bytes());
    let mut offset = 4;
    for value in [0x0102_0304_i32, -7_i32] {
        two.bytes[offset..offset + 4].copy_from_slice(&4_u32.to_le_bytes());
        two.bytes[offset + 4..offset + 8].copy_from_slice(&value.to_le_bytes());
        offset += 8;
    }
    assert_eq!(offset, 20);
    assert_eq!(decode_with::<Vec<i32>>(&two.bytes[..20], &ctx(20)).unwrap(), vec![0x0102_0304, -7]);

    let mut count_only = [0_u8; 4];
    count_only.copy_from_slice(&1_u32.to_le_bytes());
    let err = decode_with::<Vec<i32>>(&count_only, &ctx(4)).expect_err("count beyond capacity");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    for count in [2_u32, 5, u32::MAX] {
        let bytes = count.to_le_bytes();
        let err = decode_with::<Vec<i32>>(&bytes, &ctx(4)).expect_err("count beyond capacity");
        assert_error(&err, ScriptErrorCode::ConversionFailed);
    }

    let mut two_counts_one_frame = [0_u8; 12];
    two_counts_one_frame[..4].copy_from_slice(&2_u32.to_le_bytes());
    two_counts_one_frame[4..8].copy_from_slice(&4_u32.to_le_bytes());
    two_counts_one_frame[8..12].copy_from_slice(&1_i32.to_le_bytes());
    let err =
        decode_with::<Vec<i32>>(&two_counts_one_frame, &ctx(12)).expect_err("two counts one frame");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let mut truncated_payload = Slot::new();
    truncated_payload.bytes[..4].copy_from_slice(&1_u32.to_le_bytes());
    truncated_payload.bytes[4..8].copy_from_slice(&4_u32.to_le_bytes());
    truncated_payload.bytes[8..10].copy_from_slice(&[1, 2]);
    let err = decode_with::<Vec<i32>>(&truncated_payload.bytes[..10], &ctx(10))
        .expect_err("truncated frame payload");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let mut oversized_payload = Slot::new();
    oversized_payload.bytes[..4].copy_from_slice(&1_u32.to_le_bytes());
    oversized_payload.bytes[4..8].copy_from_slice(&8_u32.to_le_bytes());
    oversized_payload.bytes[8..12].copy_from_slice(&1_i32.to_le_bytes());
    let err = decode_with::<Vec<i32>>(&oversized_payload.bytes[..12], &ctx(10))
        .expect_err("frame payload beyond slot");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let mut empty_frame = Slot::new();
    empty_frame.bytes[..4].copy_from_slice(&1_u32.to_le_bytes());
    let err =
        decode_with::<Vec<i32>>(&empty_frame.bytes[..8], &ctx(8)).expect_err("empty i32 frame");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let mut nested_utf8 = Slot::new();
    nested_utf8.bytes[..4].copy_from_slice(&1_u32.to_le_bytes());
    nested_utf8.bytes[4..8].copy_from_slice(&5_u32.to_le_bytes());
    nested_utf8.bytes[8..12].copy_from_slice(&1_u32.to_le_bytes());
    nested_utf8.bytes[12] = 0xFF;
    let err = decode_with::<Vec<String>>(&nested_utf8.bytes[..13], &ctx(13))
        .expect_err("vector string invalid UTF-8");
    assert_error(&err, ScriptErrorCode::InvalidUtf8);

    let mut nested_tag = Slot::new();
    nested_tag.bytes[..4].copy_from_slice(&1_u32.to_le_bytes());
    nested_tag.bytes[4..8].copy_from_slice(&1_u32.to_le_bytes());
    nested_tag.bytes[8] = 2;
    let err = decode_with::<Vec<Option<i32>>>(&nested_tag.bytes[..9], &ctx(9))
        .expect_err("vector invalid option tag");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    // Large but bounded vector: 818 u8 elements fit in a 4096-byte slot.
    let large: Vec<u8> = (0..818).map(|index| (index % 251) as u8).collect();
    let (slot, size) = write_exact(&large);
    assert_eq!(size, 4 + 818 * 5);
    assert_eq!(&slot.bytes[..4], &818_u32.to_le_bytes());
    assert_eq!(decode_with::<Vec<u8>>(&slot.bytes[..size], &ctx(size)).unwrap(), large);
    let mut short_slot = Slot::new();
    let err = unsafe { large.clone_to_ptr(short_slot.as_mut_ptr(), &ctx(size - 1)) }
        .expect_err("large vec short write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<Vec<u8>>(&slot.bytes[..size], &ctx(size - 1))
        .expect_err("large vec short read");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    // Tuple frame boundaries.
    let mut tuple = Slot::new();
    let value = (0x1122_3344_i32, 77_u8);
    let (encoded_slot, tuple_size) = write_exact(&value);
    assert_eq!(tuple_size, 8 + 4 + 1);
    assert_eq!(&encoded_slot.bytes[..4], &4_u32.to_le_bytes());
    assert_eq!(&encoded_slot.bytes[4..8], &0x1122_3344_i32.to_le_bytes());
    assert_eq!(&encoded_slot.bytes[8..12], &1_u32.to_le_bytes());
    assert_eq!(encoded_slot.bytes[12], 77);
    assert_eq!(
        decode_with::<(i32, u8)>(&encoded_slot.bytes[..tuple_size], &ctx(tuple_size)).unwrap(),
        value
    );

    let err = decode_with::<(i32, u8)>(&encoded_slot.bytes[..tuple_size], &ctx(7))
        .expect_err("tuple below minimum size");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<(i32, u8)>(&encoded_slot.bytes[..tuple_size], &ctx(tuple_size - 1))
        .expect_err("tuple truncated tail");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    // First frame payload extends past the declared slot size.
    tuple.bytes[..4].copy_from_slice(&8_u32.to_le_bytes());
    tuple.bytes[4..8].copy_from_slice(&1_i32.to_le_bytes());
    let err =
        decode_with::<(i32, i32)>(&tuple.bytes[..10], &ctx(10)).expect_err("tuple trunc payload");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    // Missing second frame header.
    let err = decode_with::<(i32, ())>(&encoded_slot.bytes[..11], &ctx(11))
        .expect_err("tuple missing second header");
    assert_error(&err, ScriptErrorCode::ConversionFailed);
}

macro_rules! assert_null_rejected {
    ($ty:ty, $value:expr) => {{
        let context = ctx(64);
        let err = unsafe { <$ty as ScriptFfi>::from_ptr(ptr::null(), &context) }
            .expect_err("null from_ptr must fail");
        assert_error(&err, ScriptErrorCode::InvalidArgument);
        let value: $ty = $value;
        let err = unsafe { value.clone_to_ptr(ptr::null_mut(), &context) }
            .expect_err("null clone_to_ptr must fail");
        assert_error(&err, ScriptErrorCode::InvalidArgument);
        let value: $ty = $value;
        let err = unsafe { value.into_ptr(ptr::null_mut(), &context) }
            .expect_err("null into_ptr must fail");
        assert_error(&err, ScriptErrorCode::InvalidArgument);

        let no_size = CallContext::new();
        let err = unsafe { <$ty as ScriptFfi>::from_ptr(ptr::null(), &no_size) }
            .expect_err("null from_ptr without capacity must fail");
        assert_error(&err, ScriptErrorCode::InvalidArgument);
    }};
}

#[test]
fn null_pointers_are_rejected_for_every_codec_family() {
    assert_null_rejected!(i8, -7_i8);
    assert_null_rejected!(i16, -300_i16);
    assert_null_rejected!(i32, 0x1234_i32);
    assert_null_rejected!(i64, i64::MIN);
    assert_null_rejected!(u8, 0xFF_u8);
    assert_null_rejected!(u16, 0xFFFF_u16);
    assert_null_rejected!(u32, u32::MAX);
    assert_null_rejected!(u64, u64::MAX);
    assert_null_rejected!(bool, true);
    assert_null_rejected!(f32, 1.5_f32);
    assert_null_rejected!(f64, -2.5_f64);
    assert_null_rejected!((), ());
    assert_null_rejected!(String, String::from("hello"));
    assert_null_rejected!(Option<i32>, Some(42_i32));
    assert_null_rejected!(Option<i32>, None);
    assert_null_rejected!(Vec<i32>, vec![1_i32, 2, 3]);
    assert_null_rejected!(Vec<String>, vec![String::from("a")]);
    assert_null_rejected!((i32, String), (7_i32, String::from("x")));
}

macro_rules! assert_misaligned_rejected {
    ($ty:ty, $value:expr, $offset:expr) => {{
        let offset: usize = $offset;
        let value: $ty = $value;
        let size = value.encoded_size();
        assert!(offset + size <= SLOT_SIZE);
        let align = <$ty as ScriptFfi>::ffi_type().align();
        let mut slot = Slot::new();
        let pointer = slot.bytes.as_mut_ptr().wrapping_add(offset).cast::<c_void>();
        assert_ne!((pointer as usize) % align, 0, "offset must break alignment");
        let context = CallContext::new().with_slot_size(size);
        let err = unsafe { <$ty as ScriptFfi>::from_ptr(pointer.cast_const(), &context) }
            .expect_err("misaligned from_ptr must fail");
        assert_error(&err, ScriptErrorCode::InvalidArgument);
        let value: $ty = $value;
        let err = unsafe { value.clone_to_ptr(pointer, &context) }
            .expect_err("misaligned clone_to_ptr must fail");
        assert_error(&err, ScriptErrorCode::InvalidArgument);
        let value: $ty = $value;
        let err = unsafe { value.into_ptr(pointer, &context) }
            .expect_err("misaligned into_ptr must fail");
        assert_error(&err, ScriptErrorCode::InvalidArgument);
    }};
}

#[test]
fn misaligned_pointers_are_rejected_for_aligned_types() {
    assert_misaligned_rejected!(i16, -300_i16, 1);
    assert_misaligned_rejected!(u16, 300_u16, 1);
    assert_misaligned_rejected!(i32, 7_i32, 1);
    assert_misaligned_rejected!(i32, 7_i32, 2);
    assert_misaligned_rejected!(u32, 7_u32, 1);
    assert_misaligned_rejected!(i64, 7_i64, 1);
    assert_misaligned_rejected!(i64, 7_i64, 2);
    assert_misaligned_rejected!(u64, 7_u64, 3);
    assert_misaligned_rejected!(f32, 1.5_f32, 1);
    assert_misaligned_rejected!(f64, 1.5_f64, 2);
    assert_misaligned_rejected!(String, String::from("hello"), 1);
    assert_misaligned_rejected!(String, String::from("hello"), 2);
    assert_misaligned_rejected!(Vec<i32>, vec![1_i32, 2], 1);
    assert_misaligned_rejected!((i32, i32), (1_i32, 2_i32), 1);
    assert_misaligned_rejected!((i32, i32), (1_i32, 2_i32), 2);
}

#[test]
fn alignment_one_types_accept_unaligned_pointers() {
    let mut slot = Slot::filled(TAIL_SENTINEL);
    let pointer = slot.bytes.as_mut_ptr().wrapping_add(1).cast::<c_void>();

    let context = ctx(1);
    // SAFETY: pointer is inside the aligned slot and 1 byte is writable.
    unsafe { 0xAB_u8.into_ptr(pointer, &context) }.expect("u8 at offset 1");
    // SAFETY: pointer is inside the aligned slot and 1 byte is readable.
    assert_eq!(
        unsafe { <u8 as ScriptFfi>::from_ptr(pointer.cast_const(), &context) }.unwrap(),
        0xAB
    );

    let context = ctx(9);
    // SAFETY: pointer is inside the aligned slot and 9 bytes are writable.
    unsafe { Some(-123_i32).into_ptr(pointer, &context) }.expect("option at offset 1");
    // SAFETY: pointer is inside the aligned slot and 9 bytes are readable.
    assert_eq!(
        unsafe { <Option<i32> as ScriptFfi>::from_ptr(pointer.cast_const(), &context) }.unwrap(),
        Some(-123)
    );
}

#[test]
fn context_and_expected_type_errors() {
    let empty = CallContext::new();
    assert_eq!(empty, CallContext::default());
    assert_eq!(empty.slot_size(), None);
    assert_eq!(empty.expected(), None);
    let configured = CallContext::new().with_slot_size(16).with_expected(FfiType::Bool);
    assert_eq!(configured.slot_size(), Some(16));
    assert_eq!(configured.expected(), Some(FfiType::Bool));

    macro_rules! assert_type_mismatch {
        ($ty:ty, $value:expr, $wrong:expr) => {{
            let value: $ty = $value;
            let actual = <$ty as ScriptFfi>::ffi_type();
            let wrong = $wrong;
            assert_ne!(actual, wrong);
            let mut slot = Slot::new();
            let context = CallContext::new().with_slot_size(64).with_expected(wrong);
            let err = unsafe { <$ty as ScriptFfi>::from_ptr(slot.as_ptr(), &context) }
                .expect_err("wrong expected type on read");
            assert_error(&err, ScriptErrorCode::TypeMismatch);
            let error_context = err.context().unwrap();
            assert_eq!(error_context.expected.as_deref(), Some(wrong.name()));
            assert_eq!(error_context.actual.as_deref(), Some(actual.name()));
            let err = unsafe { value.clone_to_ptr(slot.as_mut_ptr(), &context) }
                .expect_err("wrong expected type on write");
            assert_error(&err, ScriptErrorCode::TypeMismatch);
            let error_context = err.context().unwrap();
            assert_eq!(error_context.expected.as_deref(), Some(wrong.name()));
            assert_eq!(error_context.actual.as_deref(), Some(actual.name()));
        }};
    }

    assert_type_mismatch!(i32, 7_i32, FfiType::Bool);
    assert_type_mismatch!(bool, true, FfiType::Scalar(ScalarKind::Int32));
    assert_type_mismatch!(String, String::from("x"), FfiType::Container(ContainerKind::Array));
    assert_type_mismatch!(Vec<i32>, vec![1_i32], FfiType::Container(ContainerKind::Set));
    assert_type_mismatch!(Option<i32>, Some(1_i32), FfiType::Bool);
    assert_type_mismatch!((i32, i32), (1_i32, 2_i32), FfiType::Bool);
    assert_type_mismatch!((), (), FfiType::Bool);
    assert_type_mismatch!(i64, 7_i64, FfiType::Scalar(ScalarKind::Int32));

    // Wrong expected type wins even when slot capacity is absent.
    let context = CallContext::new().with_expected(FfiType::Bool);
    let err = decode_with::<String>(&[0, 0, 0, 0], &context).expect_err("expected type no size");
    assert_error(&err, ScriptErrorCode::TypeMismatch);

    // Matching expected type succeeds.
    let (slot, size) = write_exact(&7_i32);
    let matching =
        CallContext::new().with_slot_size(size).with_expected(<i32 as ScriptFfi>::ffi_type());
    assert_eq!(decode_with::<i32>(&slot.bytes[..size], &matching).unwrap(), 7);

    // Fixed-size reads work without explicit capacity, variable-size reads do not.
    let mut slot = Slot::new();
    let no_size = CallContext::new();
    // SAFETY: slot holds at least 4 writable bytes.
    unsafe { 7_i32.into_ptr(slot.as_mut_ptr(), &no_size) }.expect("scalar write no capacity");
    // SAFETY: slot holds 4 readable bytes.
    assert_eq!(unsafe { <i32 as ScriptFfi>::from_ptr(slot.as_ptr(), &no_size) }.unwrap(), 7);

    for value in [String::from("hi"), String::new()] {
        let mut slot = Slot::new();
        // SAFETY: slot holds SLOT_SIZE writable bytes; write assumes sufficient space.
        unsafe { value.clone_to_ptr(slot.as_mut_ptr(), &no_size) }
            .expect("string write no capacity");
        // SAFETY: slot holds SLOT_SIZE readable bytes; decode must fail before reading.
        let err = unsafe { <String as ScriptFfi>::from_ptr(slot.as_ptr(), &no_size) }
            .expect_err("variable-length decode requires capacity");
        assert_error(&err, ScriptErrorCode::InvalidArgument);
    }
    let err = decode_with::<Vec<i32>>(&[0, 0, 0, 0], &no_size).expect_err("vec requires capacity");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<Option<i32>>(&[0], &no_size).expect_err("option requires capacity");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<((), ())>(&[0; 8], &no_size).expect_err("tuple requires capacity");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    // Capacity shorter than the encoded payload.
    let mut slot = Slot::new();
    let err = unsafe { 7_i32.into_ptr(slot.as_mut_ptr(), &ctx(3)) }.expect_err("short i32 write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<i32>(&[0; 4], &ctx(3)).expect_err("short i32 read");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let err = unsafe { 7_i64.into_ptr(slot.as_mut_ptr(), &ctx(7)) }.expect_err("short i64 write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<i64>(&[0; 8], &ctx(7)).expect_err("short i64 read");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let mut slot = Slot::new();
    let err = unsafe { true.into_ptr(slot.as_mut_ptr(), &ctx(0)) }.expect_err("short bool write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<bool>(&[1], &ctx(0)).expect_err("short bool read");
    assert_error(&err, ScriptErrorCode::InvalidArgument);

    let (slot, size) = write_exact(&String::from("hello"));
    assert_eq!(size, 9);
    let mut short_slot = Slot::new();
    let err = unsafe { String::from("hello").into_ptr(short_slot.as_mut_ptr(), &ctx(8)) }
        .expect_err("short string write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
    let err = decode_with::<String>(&slot.bytes[..size], &ctx(8)).expect_err("short string read");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let (slot, size) = write_exact(&vec![1_i32, 2]);
    assert_eq!(size, 20);
    let err = decode_with::<Vec<i32>>(&slot.bytes[..size], &ctx(19)).expect_err("short vec read");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let (slot, size) = write_exact(&Some(1_i32));
    assert_eq!(size, 9);
    let err =
        decode_with::<Option<i32>>(&slot.bytes[..size], &ctx(8)).expect_err("short option read");
    assert_error(&err, ScriptErrorCode::ConversionFailed);
}

#[test]
fn script_str_borrow_and_error_paths() {
    let text = String::from("héllo 边界");
    let arg = ScriptStr::new(text.as_str());
    assert_eq!(arg.as_str().as_ptr(), text.as_ptr());
    assert_eq!(arg.encoded_size(), text.len() + 4);

    let mut slot = Slot::new();
    let context = ctx(text.len() + 4);
    // SAFETY: slot is aligned and context gives exact encoded size.
    unsafe { arg.into_ptr(slot.as_mut_ptr(), &context) }.expect("ScriptStr into_ptr");
    assert_eq!(&slot.bytes[..4], &(text.len() as u32).to_le_bytes());
    // SAFETY: slot holds encoded bytes of declared size.
    let decoded = unsafe { <String as ScriptFfi>::from_ptr(slot.as_ptr(), &context) }
        .expect("decode ScriptStr");
    assert_eq!(decoded, text);

    let clone = ScriptStr::new("clone");
    // SAFETY: slot is aligned and capacity 9 covers "clone" (5 + 4).
    unsafe { clone.clone_to_ptr(slot.as_mut_ptr(), &ctx(9)) }.expect("ScriptStr clone_to_ptr");
    // SAFETY: slot holds 9 readable bytes.
    let decoded = unsafe { <String as ScriptFfi>::from_ptr(slot.as_ptr(), &ctx(9)) }
        .expect("decode cloned ScriptStr");
    assert_eq!(decoded, "clone");

    let err = unsafe { <ScriptStr<'static> as ScriptFfi>::from_ptr(slot.as_ptr(), &context) }
        .expect_err("ScriptStr reads are unsupported");
    assert_error(&err, ScriptErrorCode::ConversionFailed);

    let empty = ScriptStr::new("");
    assert_eq!(empty.encoded_size(), 4);
    let mut slot = Slot::new();
    // SAFETY: slot is aligned and context gives 4 bytes.
    unsafe { empty.into_ptr(slot.as_mut_ptr(), &ctx(4)) }.expect("empty ScriptStr");
    assert_eq!(&slot.bytes[..4], &[0, 0, 0, 0]);
    // SAFETY: slot holds 4 readable bytes.
    let decoded = unsafe { <String as ScriptFfi>::from_ptr(slot.as_ptr(), &ctx(4)) }.unwrap();
    assert!(decoded.is_empty());

    let nested = String::from("a\0b");
    let arg = <String as rureal_core::script::types::ScriptArg>::as_arg(&nested)
        .expect("as_arg does not validate content");
    let mut slot = Slot::new();
    let err = unsafe { arg.into_ptr(slot.as_mut_ptr(), &ctx(7)) }.expect_err("NUL ScriptStr");
    assert_error(&err, ScriptErrorCode::InvalidUtf8);
    assert!(err.context().unwrap().message.contains("NUL"));

    let err = unsafe { ScriptStr::new("ab").into_ptr(slot.as_mut_ptr(), &ctx(3)) }
        .expect_err("short ScriptStr write");
    assert_error(&err, ScriptErrorCode::InvalidArgument);
}

#[test]
fn scalar_encoding_round_trips_written_bytes() {
    macro_rules! assert_scalar_bytes {
        ($ty:ty, $value:expr, $bytes:expr) => {{
            let value: $ty = $value;
            let bytes = encoded_bytes(&value);
            assert_eq!(bytes, $bytes);
            assert_eq!(bytes.len(), value.encoded_size());
            let decoded: $ty = decode_with(&bytes, &ctx(bytes.len())).expect("decode scalar");
            assert_eq!(decoded, value);
        }};
    }
    assert_scalar_bytes!(i32, 0x1234_5678_i32, vec![0x78, 0x56, 0x34, 0x12]);
    assert_scalar_bytes!(i16, 0x1234_i16, vec![0x34, 0x12]);
    assert_scalar_bytes!(
        u64,
        0x0123_4567_89AB_CDEF_u64,
        0x0123_4567_89AB_CDEF_u64.to_le_bytes().to_vec()
    );
    assert_eq!(<i32 as ToScript>::to_script(&5_i32).unwrap(), 5);
    assert_eq!(<i32 as FromScript>::from_script(5).unwrap(), 5);
    assert_eq!(<i16 as ToScript>::to_script(&-300_i16).unwrap(), -300);
    assert_eq!(<u32 as FromScript>::from_script(u32::MAX).unwrap(), u32::MAX);
    assert_eq!(<f64 as ToScript>::to_script(&-0.0_f64).unwrap().to_bits(), (-0.0_f64).to_bits());
}
