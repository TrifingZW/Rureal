//! Deterministic property-style tests for the pure-Rust codec/conversion layer.
//!
//! The suite is host-independent and Miri-eligible: it never calls into
//! `rureal-sys` host bindings or dereferences engine pointers. Every codec slot
//! access uses a stack buffer aligned to 8 bytes and an explicit `CallContext`
//! capacity, and all randomized cases are driven by a fixed-seed splitmix64
//! generator so failures reproduce without external dependencies.

use core::ffi::c_void;
use core::ptr;
use std::fmt::Debug;

use rureal_core::script::container::{RsArray, RsMap, RsSet};
use rureal_core::script::handle::{ObjectId, TypeId};
use rureal_core::script::types::{
    CallContext, FfiType, FromScript, ScriptArg, ScriptFfi, ScriptReturn, ScriptType, ToScript,
};
use rureal_core::script::value::{
    ScriptArrayRef, ScriptMapRef, ScriptOptionalRef, ScriptSetRef, ScriptValue, ScriptValueRef,
};
use rureal_core::{ScriptError, ScriptErrorCode};

const SEED: u64 = 0x5255_5245_414C_0001;
const SLOT_SIZE: usize = 4096;
const TAIL_SENTINEL: u8 = 0xA5;
const SCALAR_CASES: usize = 300;
const STRING_CASES: usize = 300;
const CONTAINER_CASES: usize = 256;
const DYNAMIC_CASES: usize = 200;

/// Fixed-seed splitmix64 generator for reproducible property cases.
struct Rng {
    state: u64,
}

impl Rng {
    const fn new(seed: u64) -> Self {
        Self {
            state: seed,
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    fn next_u32(&mut self) -> u32 {
        self.next_u64() as u32
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        assert!(bound > 0, "bound must be positive");
        (self.next_u64() % bound as u64) as usize
    }

    fn next_bool(&mut self) -> bool {
        self.next_u64() & 1 != 0
    }
}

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

fn eq_default<T: PartialEq>(left: &T, right: &T) -> bool {
    left == right
}

fn eq_f32_bits(left: &f32, right: &f32) -> bool {
    left.to_bits() == right.to_bits()
}

fn eq_f64_bits(left: &f64, right: &f64) -> bool {
    left.to_bits() == right.to_bits()
}

fn eq_opt_f64_bits(left: &Option<f64>, right: &Option<f64>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => left.to_bits() == right.to_bits(),
        _ => false,
    }
}

fn eq_vec_f32_bits(left: &[f32], right: &[f32]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right.iter()).all(|(a, b)| a.to_bits() == b.to_bits())
}

fn eq_vec_f64_bits(left: &[f64], right: &[f64]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right.iter()).all(|(a, b)| a.to_bits() == b.to_bits())
}

fn eq_tuple_f64_i32(left: &(f64, i32), right: &(f64, i32)) -> bool {
    left.0.to_bits() == right.0.to_bits() && left.1 == right.1
}

fn assert_round_trip<T>(value: &T, equal: impl Fn(&T, &T) -> bool)
where
    T: ScriptType + ToScript + FromScript + Debug,
    T::Ffi: ScriptFfi + Debug,
{
    let actual = <T::Ffi as ScriptFfi>::ffi_type();
    let encoded = <T as ToScript>::to_script(value).expect("to_script must succeed");
    let size = encoded.encoded_size();
    assert!(size <= SLOT_SIZE, "encoded size {size} exceeds test slot");

    // Exact-capacity slot, clone_to_ptr path.
    let mut slot = Slot::new();
    let exact = CallContext::new().with_slot_size(size).with_expected(actual);
    // SAFETY: slot is 8-byte aligned (satisfies every codec alignment) and holds
    // SLOT_SIZE >= size writable bytes; context declares the exact encoded size.
    unsafe { encoded.clone_to_ptr(slot.as_mut_ptr(), &exact) }.expect("clone_to_ptr");
    // SAFETY: slot contains the encoded bytes and context limits reads to `size`.
    let decoded = unsafe { <T::Ffi as ScriptFfi>::from_ptr(slot.as_ptr(), &exact) }
        .expect("from_ptr after clone_to_ptr");
    let restored = <T as FromScript>::from_script(decoded).expect("from_script");
    assert!(equal(value, &restored), "clone_to_ptr round-trip mismatch for {value:?}");

    // Larger shared slot: writes must not touch bytes past encoded_size and
    // decoding must tolerate trailing capacity.
    let mut shared = Slot::filled(TAIL_SENTINEL);
    let shared_ctx = CallContext::new().with_slot_size(SLOT_SIZE).with_expected(actual);
    // SAFETY: slot is aligned and SLOT_SIZE bytes writable; encoded_size <= SLOT_SIZE.
    unsafe { encoded.clone_to_ptr(shared.as_mut_ptr(), &shared_ctx) }.expect("shared clone");
    assert!(
        shared.bytes[size..].iter().all(|&byte| byte == TAIL_SENTINEL),
        "write touched bytes beyond encoded_size {size} for {value:?}"
    );
    // SAFETY: shared holds SLOT_SIZE readable bytes and the full encoded prefix.
    let decoded = unsafe { <T::Ffi as ScriptFfi>::from_ptr(shared.as_ptr(), &shared_ctx) }
        .expect("from_ptr on shared slot");
    let restored = <T as FromScript>::from_script(decoded).expect("from_script shared");
    assert!(equal(value, &restored), "shared-slot round-trip mismatch for {value:?}");

    // Exact-capacity slot, consuming into_ptr path.
    let consumed = <T as ToScript>::to_script(value).expect("to_script for into_ptr");
    let mut owned_slot = Slot::new();
    // SAFETY: slot aligned and sized as above.
    unsafe { consumed.into_ptr(owned_slot.as_mut_ptr(), &exact) }.expect("into_ptr");
    // SAFETY: slot holds the encoded bytes within `size`.
    let decoded = unsafe { <T::Ffi as ScriptFfi>::from_ptr(owned_slot.as_ptr(), &exact) }
        .expect("from_ptr after into_ptr");
    let restored = <T as FromScript>::from_script(decoded).expect("from_script after into_ptr");
    assert!(equal(value, &restored), "into_ptr round-trip mismatch for {value:?}");

    assert_error_contracts::<T>(value, &encoded, size, actual, equal);
}

fn assert_error_contracts<T>(
    value: &T,
    encoded: &T::Ffi,
    size: usize,
    actual: FfiType,
    equal: impl Fn(&T, &T) -> bool,
) where
    T: ScriptType + ToScript + FromScript + Debug,
    T::Ffi: ScriptFfi + Debug,
{
    let ctx = CallContext::new().with_slot_size(size);
    let mut slot = Slot::new();
    // SAFETY: slot aligned and >= size writable bytes; context matches the encoding.
    unsafe { encoded.clone_to_ptr(slot.as_mut_ptr(), &ctx) }.expect("seed error-check slot");

    // Null pointers must fail with InvalidArgument before any dereference.
    let err = unsafe { <T::Ffi as ScriptFfi>::from_ptr(ptr::null(), &ctx) }
        .expect_err("null from_ptr must fail");
    assert_eq!(err.code(), ScriptErrorCode::InvalidArgument, "{value:?}");
    assert!(err.context().is_some());
    let err = unsafe { encoded.clone_to_ptr(ptr::null_mut(), &ctx) }
        .expect_err("null clone_to_ptr must fail");
    assert_eq!(err.code(), ScriptErrorCode::InvalidArgument, "{value:?}");
    assert!(err.context().is_some());

    // Misaligned pointers must be rejected for types requiring alignment > 1.
    if actual.align() > 1 {
        assert!(size < SLOT_SIZE);
        let misaligned = slot.bytes.as_mut_ptr().wrapping_add(1).cast::<c_void>();
        let err = unsafe { <T::Ffi as ScriptFfi>::from_ptr(misaligned.cast_const(), &ctx) }
            .expect_err("misaligned from_ptr must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument, "{value:?}");
        assert!(err.context().is_some());
        let err = unsafe { encoded.clone_to_ptr(misaligned, &ctx) }
            .expect_err("misaligned clone_to_ptr must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument, "{value:?}");
        assert!(err.context().is_some());
    }

    // A context one byte shorter than the encoding must fail explicitly.
    if size > 0 {
        let small = CallContext::new().with_slot_size(size - 1);
        let err = unsafe { <T::Ffi as ScriptFfi>::from_ptr(slot.as_ptr(), &small) }
            .expect_err("undersized from_ptr must fail");
        assert!(
            matches!(
                err.code(),
                ScriptErrorCode::InvalidArgument | ScriptErrorCode::ConversionFailed
            ),
            "unexpected code {:?} for {value:?}",
            err.code()
        );
        assert!(err.context().is_some());
        let err = unsafe { encoded.clone_to_ptr(slot.as_mut_ptr(), &small) }
            .expect_err("undersized clone_to_ptr must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument, "{value:?}");
        assert!(err.context().is_some());
    }

    // Missing capacity: writes are allowed to assume a sufficient buffer, but
    // variable-length decoding must demand an explicit slot size.
    let no_size = CallContext::new();
    let mut no_size_slot = Slot::new();
    // SAFETY: slot provides SLOT_SIZE >= size bytes for the write.
    unsafe { encoded.clone_to_ptr(no_size_slot.as_mut_ptr(), &no_size) }
        .expect("write without explicit capacity");
    let variable_length = matches!(
        actual,
        FfiType::String(_) | FfiType::Container(_) | FfiType::Optional | FfiType::Tuple
    );
    if variable_length {
        let err = unsafe { <T::Ffi as ScriptFfi>::from_ptr(no_size_slot.as_ptr(), &no_size) }
            .expect_err("variable-length decode must require slot size");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument, "{value:?}");
        assert!(err.context().is_some());
    } else {
        // SAFETY: fixed-size read from the slot just written.
        let decoded = unsafe { <T::Ffi as ScriptFfi>::from_ptr(no_size_slot.as_ptr(), &no_size) }
            .expect("fixed-size decode without explicit capacity");
        let restored = <T as FromScript>::from_script(decoded).expect("from_script no size");
        assert!(equal(value, &restored), "no-size round-trip mismatch for {value:?}");
    }

    // Expected-type validation must report TypeMismatch with both type names.
    let wrong = if actual == FfiType::Bool {
        FfiType::Unit
    } else {
        FfiType::Bool
    };
    let wrong_ctx = CallContext::new().with_slot_size(size).with_expected(wrong);
    let err = unsafe { <T::Ffi as ScriptFfi>::from_ptr(slot.as_ptr(), &wrong_ctx) }
        .expect_err("wrong expected type must fail");
    assert_eq!(err.code(), ScriptErrorCode::TypeMismatch, "{value:?}");
    let context = err.context().expect("mismatch context");
    assert_eq!(context.expected.as_deref(), Some(wrong.name()));
    assert_eq!(context.actual.as_deref(), Some(actual.name()));
    let err = unsafe { encoded.clone_to_ptr(slot.as_mut_ptr(), &wrong_ctx) }
        .expect_err("wrong expected type on write must fail");
    assert_eq!(err.code(), ScriptErrorCode::TypeMismatch, "{value:?}");
}

fn check_scalar_property<T>(
    rng: &mut Rng,
    boundaries: &[T],
    generate: fn(&mut Rng) -> T,
    equal: fn(&T, &T) -> bool,
) where
    T: ScriptType + ToScript + FromScript + Debug,
    T::Ffi: ScriptFfi + Debug,
{
    for value in boundaries {
        assert_round_trip(value, equal);
    }
    for _ in 0..SCALAR_CASES {
        let value = generate(rng);
        assert_round_trip(&value, equal);
    }
}

fn random_bool(rng: &mut Rng) -> bool {
    rng.next_bool()
}

fn random_i8(rng: &mut Rng) -> i8 {
    rng.next_u64() as i8
}

fn random_i16(rng: &mut Rng) -> i16 {
    rng.next_u64() as i16
}

fn random_i32(rng: &mut Rng) -> i32 {
    rng.next_u32() as i32
}

fn random_i64(rng: &mut Rng) -> i64 {
    rng.next_u64() as i64
}

fn random_u8(rng: &mut Rng) -> u8 {
    rng.next_u64() as u8
}

fn random_u16(rng: &mut Rng) -> u16 {
    rng.next_u64() as u16
}

fn random_u32(rng: &mut Rng) -> u32 {
    rng.next_u32()
}

fn random_u64(rng: &mut Rng) -> u64 {
    rng.next_u64()
}

fn random_f32(rng: &mut Rng) -> f32 {
    f32::from_bits(rng.next_u32())
}

fn random_f64(rng: &mut Rng) -> f64 {
    f64::from_bits(rng.next_u64())
}

#[test]
fn scalar_bool_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x01);
    check_scalar_property(&mut rng, &[false, true], random_bool, eq_default::<bool>);
}

#[test]
fn scalar_i8_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x02);
    check_scalar_property(&mut rng, &[i8::MIN, -1, 0, 1, i8::MAX], random_i8, eq_default::<i8>);
}

#[test]
fn scalar_i16_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x03);
    check_scalar_property(
        &mut rng,
        &[i16::MIN, -1, 0, 1, 0x1234, -0x1234, i16::MAX],
        random_i16,
        eq_default::<i16>,
    );
}

#[test]
fn scalar_i32_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x04);
    check_scalar_property(
        &mut rng,
        &[i32::MIN, -1, 0, 1, 0x1234_5678, -0x1234_5678, i32::MAX],
        random_i32,
        eq_default::<i32>,
    );
}

#[test]
fn scalar_i64_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x05);
    check_scalar_property(
        &mut rng,
        &[i64::MIN, -1, 0, 1, 0x0123_4567_89AB_CDEF, i64::MAX],
        random_i64,
        eq_default::<i64>,
    );
}

#[test]
fn scalar_u8_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x06);
    check_scalar_property(&mut rng, &[0, 1, 0x7F, 0x80, u8::MAX], random_u8, eq_default::<u8>);
}

#[test]
fn scalar_u16_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x07);
    check_scalar_property(
        &mut rng,
        &[0, 1, 0x7FFF, 0x8000, 0x1234, u16::MAX],
        random_u16,
        eq_default::<u16>,
    );
}

#[test]
fn scalar_u32_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x08);
    check_scalar_property(
        &mut rng,
        &[0, 1, 0x7FFF_FFFF, 0x8000_0000, 0x1234_5678, u32::MAX],
        random_u32,
        eq_default::<u32>,
    );
}

#[test]
fn scalar_u64_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x09);
    check_scalar_property(
        &mut rng,
        &[0, 1, 0x7FFF_FFFF_FFFF_FFFF, 0x8000_0000_0000_0000, u64::MAX],
        random_u64,
        eq_default::<u64>,
    );
}

#[test]
fn scalar_f32_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x0A);
    let boundaries = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        f32::EPSILON,
        f32::MIN,
        f32::MAX,
        f32::MIN_POSITIVE,
        f32::from_bits(0x0000_0001),
        f32::from_bits(0x8000_0001),
        f32::from_bits(0x007F_FFFF),
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        f32::from_bits(0x7FC0_1234),
        f32::from_bits(0x7F80_0001),
    ];
    check_scalar_property(&mut rng, &boundaries, random_f32, eq_f32_bits);
}

#[test]
fn scalar_f64_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x0B);
    let boundaries = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        f64::EPSILON,
        f64::MIN,
        f64::MAX,
        f64::MIN_POSITIVE,
        f64::from_bits(0x0000_0000_0000_0001),
        f64::from_bits(0x8000_0000_0000_0001),
        f64::from_bits(0x000F_FFFF_FFFF_FFFF),
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::from_bits(0x7FF8_0000_0000_1234),
        f64::from_bits(0x7FF0_0000_0000_0001),
    ];
    check_scalar_property(&mut rng, &boundaries, random_f64, eq_f64_bits);
}

const STRING_ALPHABET: &[char] = &[
    'a',
    'Z',
    '0',
    ' ',
    '\u{0001}',
    '\u{0007}',
    '\t',
    '\n',
    '\r',
    '\u{001B}',
    '\u{007F}',
    '\u{0085}',
    'é',
    'ß',
    'ζ',
    '界',
    'あ',
    '🚀',
    '🧪',
    '\u{0301}',
    '\u{202E}',
    '\u{FFFD}',
    '\u{10FFFF}',
];

fn random_string(rng: &mut Rng) -> String {
    let chars = match rng.next_usize(8) {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3 + rng.next_usize(3),
        4 => 6 + rng.next_usize(4),
        5 => 10 + rng.next_usize(4),
        _ => rng.next_usize(16),
    };
    let mut text = String::new();
    for _ in 0..chars {
        text.push(STRING_ALPHABET[rng.next_usize(STRING_ALPHABET.len())]);
    }
    text
}

#[test]
fn string_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x101);
    let boundaries = [
        String::new(),
        String::from("a"),
        String::from("é"),
        String::from("界"),
        String::from("🚀"),
        String::from("\u{0001}\u{001B}\u{007F}"),
        String::from("e\u{0301}"),
        String::from("mixed 边界 🚀 text"),
        "\u{10FFFF}".repeat(8),
        "x".repeat(512),
    ];
    for value in &boundaries {
        assert_round_trip(value, eq_default::<String>);
    }
    for _ in 0..STRING_CASES {
        let text = random_string(&mut rng);
        assert_round_trip(&text, eq_default::<String>);

        let arg = <String as ScriptArg>::as_arg(&text).expect("string as_arg");
        assert_eq!(arg.as_str().as_ptr(), text.as_ptr());
        assert_eq!(arg.as_str(), text);
        let size = arg.encoded_size();
        assert_eq!(size, text.len() + 4);
        let mut slot = Slot::new();
        let ctx = CallContext::new().with_slot_size(size);
        // SAFETY: slot aligned and >= size writable bytes.
        unsafe { arg.into_ptr(slot.as_mut_ptr(), &ctx) }.expect("ScriptStr into_ptr");
        // SAFETY: slot holds size readable encoded bytes.
        let decoded = unsafe { <String as ScriptFfi>::from_ptr(slot.as_ptr(), &ctx) }
            .expect("decode ScriptStr slot");
        assert_eq!(decoded, text);
        let returned = <String as ScriptReturn>::into_return(text.clone()).expect("into_return");
        assert_eq!(returned, text);
    }
}

#[test]
fn option_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x201);

    for value in [None, Some(0), Some(-1), Some(i32::MIN), Some(i32::MAX)] {
        assert_round_trip(&value, eq_default::<Option<i32>>);
    }
    for _ in 0..CONTAINER_CASES {
        let value = if rng.next_bool() {
            Some(rng.next_u32() as i32)
        } else {
            None
        };
        assert_round_trip(&value, eq_default::<Option<i32>>);
    }

    for value in [None, Some(String::new()), Some(String::from("x")), Some(String::from("边界 🚀"))]
    {
        assert_round_trip(&value, eq_default::<Option<String>>);
    }
    for _ in 0..CONTAINER_CASES {
        let value = if rng.next_bool() {
            Some(random_string(&mut rng))
        } else {
            None
        };
        assert_round_trip(&value, eq_default::<Option<String>>);
    }

    for value in [None, Some(0.0), Some(-0.0), Some(f64::NAN), Some(f64::INFINITY)] {
        assert_round_trip(&value, eq_opt_f64_bits);
    }
    for _ in 0..CONTAINER_CASES {
        let value = if rng.next_bool() {
            Some(f64::from_bits(rng.next_u64()))
        } else {
            None
        };
        assert_round_trip(&value, eq_opt_f64_bits);
    }

    for value in [None, Some(None), Some(Some(0)), Some(Some(-7))] {
        assert_round_trip(&value, eq_default::<Option<Option<i32>>>);
    }
    for _ in 0..CONTAINER_CASES {
        let value = match rng.next_usize(3) {
            0 => None,
            1 => Some(None),
            _ => Some(Some(rng.next_u32() as i32)),
        };
        assert_round_trip(&value, eq_default::<Option<Option<i32>>>);
    }
}

fn random_len(rng: &mut Rng) -> usize {
    match rng.next_usize(8) {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4 + rng.next_usize(2),
        5 => 6 + rng.next_usize(3),
        6 => 9 + rng.next_usize(4),
        _ => 13 + rng.next_usize(4),
    }
}

fn random_small_len(rng: &mut Rng) -> usize {
    match rng.next_usize(6) {
        0 => 0,
        1 => 1,
        2 => 2 + rng.next_usize(2),
        3 => 4 + rng.next_usize(2),
        _ => rng.next_usize(7),
    }
}

#[test]
fn vec_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x301);

    assert_round_trip(&Vec::<i32>::new(), eq_default::<Vec<i32>>);
    assert_round_trip(&vec![1_i32], eq_default::<Vec<i32>>);
    assert_round_trip(
        &(0..32).map(|index| index * -17).collect::<Vec<i32>>(),
        eq_default::<Vec<i32>>,
    );
    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<i32> = (0..len).map(|_| rng.next_u32() as i32).collect();
        assert_round_trip(&values, eq_default::<Vec<i32>>);
    }

    for value in [
        Vec::<String>::new(),
        vec![String::new()],
        vec![String::from("a"), String::from("边界 🚀")],
    ] {
        assert_round_trip(&value, eq_default::<Vec<String>>);
    }
    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<String> = (0..len).map(|_| random_string(&mut rng)).collect();
        assert_round_trip(&values, eq_default::<Vec<String>>);
    }

    for value in [Vec::<bool>::new(), vec![true, false, true]] {
        assert_round_trip(&value, eq_default::<Vec<bool>>);
    }
    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<bool> = (0..len).map(|_| rng.next_bool()).collect();
        assert_round_trip(&values, eq_default::<Vec<bool>>);
    }

    for value in [Vec::<f32>::new(), vec![0.0, -0.0, f32::NAN, f32::INFINITY]] {
        assert_round_trip(&value, |left, right| eq_vec_f32_bits(left, right));
    }
    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<f32> = (0..len).map(|_| f32::from_bits(rng.next_u32())).collect();
        assert_round_trip(&values, |left, right| eq_vec_f32_bits(left, right));
    }

    for value in [Vec::<f64>::new(), vec![0.0, -0.0, f64::NAN, f64::INFINITY]] {
        assert_round_trip(&value, |left, right| eq_vec_f64_bits(left, right));
    }
    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<f64> = (0..len).map(|_| f64::from_bits(rng.next_u64())).collect();
        assert_round_trip(&values, |left, right| eq_vec_f64_bits(left, right));
    }

    for value in [Vec::<Option<i32>>::new(), vec![None, Some(1), None, Some(-5)]] {
        assert_round_trip(&value, eq_default::<Vec<Option<i32>>>);
    }
    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<Option<i32>> = (0..len)
            .map(|_| {
                if rng.next_bool() {
                    Some(rng.next_u32() as i32)
                } else {
                    None
                }
            })
            .collect();
        assert_round_trip(&values, eq_default::<Vec<Option<i32>>>);
    }

    for _ in 0..CONTAINER_CASES {
        let outer = random_small_len(&mut rng);
        let values: Vec<Vec<i16>> = (0..outer)
            .map(|_| {
                let inner = random_small_len(&mut rng);
                (0..inner).map(|_| rng.next_u64() as i16).collect()
            })
            .collect();
        assert_round_trip(&values, eq_default::<Vec<Vec<i16>>>);
    }
}

#[test]
fn nested_container_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x401);

    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<i32> = (0..len).map(|_| rng.next_u32() as i32).collect();
        let value = if rng.next_bool() {
            Some(values)
        } else {
            None
        };
        assert_round_trip(&value, eq_default::<Option<Vec<i32>>>);
    }

    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<Option<String>> = (0..len)
            .map(|_| {
                if rng.next_bool() {
                    Some(random_string(&mut rng))
                } else {
                    None
                }
            })
            .collect();
        assert_round_trip(&values, eq_default::<Vec<Option<String>>>);
    }

    for _ in 0..CONTAINER_CASES {
        let outer = random_small_len(&mut rng);
        let values: Vec<Option<Vec<i32>>> = (0..outer)
            .map(|_| {
                if rng.next_bool() {
                    let inner = random_small_len(&mut rng);
                    Some((0..inner).map(|_| rng.next_u32() as i32).collect())
                } else {
                    None
                }
            })
            .collect();
        assert_round_trip(&values, eq_default::<Vec<Option<Vec<i32>>>>);
    }

    for _ in 0..CONTAINER_CASES {
        let outer = random_small_len(&mut rng);
        let inner: Vec<Option<String>> = (0..outer)
            .map(|_| {
                if rng.next_bool() {
                    Some(random_string(&mut rng))
                } else {
                    None
                }
            })
            .collect();
        let value = if rng.next_bool() {
            Some(inner)
        } else {
            None
        };
        assert_round_trip(&value, eq_default::<Option<Vec<Option<String>>>>);
    }

    for value in
        [(0_i32, String::new()), (-1, String::from("tuple")), (i32::MAX, String::from("边界 🚀"))]
    {
        assert_round_trip(&value, eq_default::<(i32, String)>);
    }
    for _ in 0..CONTAINER_CASES {
        let value = (rng.next_u32() as i32, random_string(&mut rng));
        assert_round_trip(&value, eq_default::<(i32, String)>);
    }

    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let bytes: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
        let value = (rng.next_bool(), bytes);
        assert_round_trip(&value, eq_default::<(bool, Vec<u8>)>);
    }

    for _ in 0..CONTAINER_CASES {
        let value = (f64::from_bits(rng.next_u64()), rng.next_u32() as i32);
        assert_round_trip(&value, eq_tuple_f64_i32);
    }
}

#[test]
fn dynamic_value_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x501);
    for _ in 0..DYNAMIC_CASES {
        let value = random_script_value(&mut rng, 2);
        assert_dynamic_round_trip(&value);
        assert_dynamic_view_contracts(&value);
    }
}

fn assert_dynamic_round_trip(value: &ScriptValue) {
    let view = value.to_ref();
    assert_eq!(view.variant_name(), value.variant_name());

    let owned = view.to_owned();
    assert!(
        script_values_equivalent(value, &owned),
        "borrow round-trip mismatch: {value:?} vs {owned:?}"
    );
    let via_value = view.to_value();
    assert!(script_values_equivalent(value, &via_value));
    let clone_from_ref = ScriptValue::from(view);
    assert!(script_values_equivalent(value, &clone_from_ref));
    let clone_from_value = ScriptValue::from(value);
    assert!(script_values_equivalent(value, &clone_from_value));
    let into_owned = view.into_owned();
    assert!(script_values_equivalent(value, &into_owned));
}

fn script_values_equivalent(left: &ScriptValue, right: &ScriptValue) -> bool {
    match (left, right) {
        (ScriptValue::Float(left), ScriptValue::Float(right)) => left.to_bits() == right.to_bits(),
        (ScriptValue::Double(left), ScriptValue::Double(right)) => {
            left.to_bits() == right.to_bits()
        }
        (ScriptValue::Array(left), ScriptValue::Array(right))
        | (ScriptValue::Set(left), ScriptValue::Set(right)) => {
            left.len() == right.len()
                && left.iter().zip(right.iter()).all(|(a, b)| script_values_equivalent(a, b))
        }
        (ScriptValue::Map(left), ScriptValue::Map(right)) => {
            left.len() == right.len()
                && left.iter().zip(right.iter()).all(|((ak, av), (bk, bv))| {
                    script_values_equivalent(ak, bk) && script_values_equivalent(av, bv)
                })
        }
        (ScriptValue::Optional(left), ScriptValue::Optional(right)) => match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => script_values_equivalent(left, right),
            _ => false,
        },
        (
            ScriptValue::Struct {
                type_id: left_type,
                bytes: left_bytes,
            },
            ScriptValue::Struct {
                type_id: right_type,
                bytes: right_bytes,
            },
        ) => left_type == right_type && left_bytes == right_bytes,
        _ => left == right,
    }
}

fn assert_dynamic_view_contracts(value: &ScriptValue) {
    match value {
        ScriptValue::Array(items) => {
            let array = value.to_ref().as_array().expect("array view");
            assert_eq!(array.len(), items.len());
            assert_eq!(array.is_empty(), items.is_empty());
            for (index, item) in items.iter().enumerate() {
                let got = array.get(index).expect("array element");
                assert!(script_values_equivalent(&got.to_owned(), item));
            }
            assert!(array.get(items.len()).is_none());
            assert_eq!(array.iter().count(), items.len());

            let via_values = ScriptArrayRef::from_values(items);
            assert!(script_values_equivalent(&via_values.to_owned(), value));
            let refs: Vec<ScriptValueRef<'_>> = items.iter().map(|item| item.to_ref()).collect();
            let via_refs = ScriptArrayRef::from_refs(&refs);
            assert!(script_values_equivalent(&via_refs.to_owned(), value));
            assert_eq!(via_values, via_refs);
        }
        ScriptValue::Map(entries) => {
            let map = value.to_ref().as_map().expect("map view");
            assert_eq!(map.len(), entries.len());
            assert_eq!(map.is_empty(), entries.is_empty());
            assert_eq!(map.iter().count(), entries.len());
            for (key, expected) in entries {
                let found = map.get(key.to_ref()).expect("map entry");
                assert!(script_values_equivalent(&found.to_owned(), expected));
            }
            let via_values = ScriptMapRef::from_values(entries);
            assert!(script_values_equivalent(&via_values.to_owned(), value));
            let refs: Vec<(ScriptValueRef<'_>, ScriptValueRef<'_>)> =
                entries.iter().map(|(key, item)| (key.to_ref(), item.to_ref())).collect();
            let via_refs = ScriptMapRef::from_refs(&refs);
            assert!(script_values_equivalent(&via_refs.to_owned(), value));
            assert_eq!(via_values, via_refs);
        }
        ScriptValue::Set(items) => {
            let set = value.to_ref().as_set().expect("set view");
            assert_eq!(set.len(), items.len());
            assert_eq!(set.is_empty(), items.is_empty());
            assert_eq!(set.iter().count(), items.len());
            for item in items {
                assert!(set.contains(item.to_ref()));
            }
            let via_values = ScriptSetRef::from_values(items);
            assert!(script_values_equivalent(&via_values.to_owned(), value));
            let refs: Vec<ScriptValueRef<'_>> = items.iter().map(|item| item.to_ref()).collect();
            let via_refs = ScriptSetRef::from_refs(&refs);
            assert!(script_values_equivalent(&via_refs.to_owned(), value));
            assert_eq!(via_values, via_refs);
        }
        ScriptValue::Optional(inner) => {
            let optional = value.to_ref().as_optional().expect("optional view");
            assert_eq!(optional.is_some(), inner.is_some());
            assert_eq!(optional.is_none(), inner.is_none());
            assert_eq!(optional.get().is_some(), inner.is_some());
            assert_eq!(optional.into_option().is_some(), inner.is_some());
            if let Some(expected) = inner {
                let got = optional.get().expect("some value");
                assert!(script_values_equivalent(&got.to_owned(), expected));
            }
            let via_option = ScriptOptionalRef::from(inner.as_deref());
            assert!(script_values_equivalent(&via_option.to_owned(), value));
            let optional_ref = ScriptValueRef::from(inner.as_deref());
            assert!(script_values_equivalent(&optional_ref.to_owned(), value));
        }
        ScriptValue::Struct {
            type_id,
            bytes,
        } => {
            let structure = value.to_ref().as_struct().expect("struct view");
            assert_eq!(structure.type_id(), *type_id);
            assert_eq!(structure.bytes(), bytes.as_ref());
            assert_eq!(structure.len(), bytes.len());
            assert_eq!(structure.is_empty(), bytes.is_empty());
            assert!(script_values_equivalent(&structure.to_owned(), value));
        }
        ScriptValue::Object(id) => {
            let view = value.to_ref();
            assert_eq!(view.as_object().expect("object view"), *id);
            assert_eq!(*id, view.as_object().expect("object view"));
        }
        _ => {}
    }
}

fn random_non_float_scalar(rng: &mut Rng) -> ScriptValue {
    match rng.next_usize(10) {
        0 => ScriptValue::Bool(rng.next_bool()),
        1 => ScriptValue::Int8(rng.next_u64() as i8),
        2 => ScriptValue::Int16(rng.next_u64() as i16),
        3 => ScriptValue::Int32(rng.next_u32() as i32),
        4 => ScriptValue::Int64(rng.next_u64() as i64),
        5 => ScriptValue::UInt8(rng.next_u64() as u8),
        6 => ScriptValue::UInt16(rng.next_u64() as u16),
        7 => ScriptValue::UInt32(rng.next_u32()),
        8 => ScriptValue::UInt64(rng.next_u64()),
        _ => ScriptValue::String(random_string(rng)),
    }
}

fn random_scalar_script_value(rng: &mut Rng) -> ScriptValue {
    match rng.next_usize(15) {
        0 => ScriptValue::Bool(rng.next_bool()),
        1 => ScriptValue::Int8(rng.next_u64() as i8),
        2 => ScriptValue::Int16(rng.next_u64() as i16),
        3 => ScriptValue::Int32(rng.next_u32() as i32),
        4 => ScriptValue::Int64(rng.next_u64() as i64),
        5 => ScriptValue::UInt8(rng.next_u64() as u8),
        6 => ScriptValue::UInt16(rng.next_u64() as u16),
        7 => ScriptValue::UInt32(rng.next_u32()),
        8 => ScriptValue::UInt64(rng.next_u64()),
        9 => ScriptValue::Float(f32::from_bits(rng.next_u32())),
        10 => ScriptValue::Double(f64::from_bits(rng.next_u64())),
        11 => ScriptValue::String(random_string(rng)),
        12 => ScriptValue::Object(ObjectId::new(rng.next_u64())),
        13 => {
            let len = rng.next_usize(8);
            let bytes: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
            ScriptValue::Struct {
                type_id: TypeId::new(rng.next_u64()),
                bytes: bytes.into_boxed_slice(),
            }
        }
        _ => ScriptValue::String(random_string(rng)),
    }
}

fn random_script_value(rng: &mut Rng, depth: usize) -> ScriptValue {
    if depth == 0 || rng.next_usize(4) != 0 {
        return random_scalar_script_value(rng);
    }
    match rng.next_usize(5) {
        0 => {
            let len = rng.next_usize(5);
            ScriptValue::Array((0..len).map(|_| random_script_value(rng, depth - 1)).collect())
        }
        1 => {
            let len = rng.next_usize(4);
            let use_string_keys = rng.next_bool();
            let entries = (0..len)
                .map(|index| {
                    let key = if use_string_keys {
                        ScriptValue::String(format!("key-{index}"))
                    } else {
                        ScriptValue::Int32(index as i32)
                    };
                    (key, random_script_value(rng, depth - 1))
                })
                .collect();
            ScriptValue::Map(entries)
        }
        2 => {
            let len = rng.next_usize(5);
            let items = (0..len).map(|_| random_non_float_scalar(rng)).collect();
            ScriptValue::Set(items)
        }
        3 => {
            let inner = if rng.next_bool() {
                Some(Box::new(random_script_value(rng, depth - 1)))
            } else {
                None
            };
            ScriptValue::Optional(inner)
        }
        _ => {
            let len = rng.next_usize(4);
            ScriptValue::Array((0..len).map(|_| random_scalar_script_value(rng)).collect())
        }
    }
}

#[test]
fn dynamic_scalar_extraction_properties() {
    let mut rng = Rng::new(SEED ^ 0x601);

    for value in [0_i32, 1, -1, i32::MIN, i32::MAX] {
        let view = ScriptValueRef::Int32(value);
        assert_eq!(view.as_i32().expect("as_i32"), value);
        assert_eq!(view.as_i64().expect("as_i64"), i64::from(value));
        assert_eq!(view.as_i16().ok(), i16::try_from(value).ok());
        assert_eq!(view.as_u16().ok(), u16::try_from(value).ok());
        assert_eq!(view.as_u32().ok(), u32::try_from(value).ok());
        assert_eq!(view.as_u64().ok(), u64::try_from(value).ok());
    }

    for _ in 0..SCALAR_CASES {
        let value = rng.next_u32() as i32;
        let view = ScriptValueRef::Int32(value);
        assert_eq!(view.as_i32().expect("as_i32"), value);
        assert_eq!(view.as_i64().expect("as_i64"), i64::from(value));

        let expect_range = |result: Result<i64, ScriptError>, expected: Option<i64>| match expected
        {
            Some(expected) => assert_eq!(result.expect("in-range extraction"), expected),
            None => {
                let error = result.expect_err("out-of-range extraction must fail");
                assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
                assert!(error.context().is_some());
            }
        };
        expect_range(view.as_i8().map(i64::from), i8::try_from(value).ok().map(i64::from));
        expect_range(view.as_i16().map(i64::from), i16::try_from(value).ok().map(i64::from));
        expect_range(view.as_i32().map(i64::from), Some(i64::from(value)));

        let expect_unsigned =
            |result: Result<u64, ScriptError>, expected: Option<u64>| match expected {
                Some(expected) => assert_eq!(result.expect("in-range extraction"), expected),
                None => {
                    let error = result.expect_err("out-of-range extraction must fail");
                    assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
                    assert!(error.context().is_some());
                }
            };
        expect_unsigned(view.as_u8().map(u64::from), u8::try_from(value).ok().map(u64::from));
        expect_unsigned(view.as_u16().map(u64::from), u16::try_from(value).ok().map(u64::from));
        expect_unsigned(view.as_u32().map(u64::from), u32::try_from(value).ok().map(u64::from));
        expect_unsigned(view.as_u64(), u64::try_from(value).ok());
    }

    for value in [0_i64, 1, -1, i64::MIN, i64::MAX] {
        let view = ScriptValueRef::Int64(value);
        assert_eq!(view.as_i64().expect("as_i64"), value);
        assert_eq!(view.as_i8().ok(), i8::try_from(value).ok());
        assert_eq!(view.as_i16().ok(), i16::try_from(value).ok());
        assert_eq!(view.as_i32().ok(), i32::try_from(value).ok());
        assert_eq!(view.as_u64().ok(), u64::try_from(value).ok());
    }

    for value in [0_u64, 1, u64::MAX] {
        let view = ScriptValueRef::UInt64(value);
        assert_eq!(view.as_u64().expect("as_u64"), value);
        assert_eq!(view.as_i64().ok(), i64::try_from(value).ok());
    }

    for _ in 0..SCALAR_CASES {
        let value = f32::from_bits(rng.next_u32());
        let as_f64 = ScriptValueRef::Float(value).as_f64().expect("float as_f64");
        assert_eq!(as_f64.to_bits(), f64::from(value).to_bits());
        assert_eq!(
            ScriptValueRef::Float(value).as_f32().expect("float as_f32").to_bits(),
            value.to_bits()
        );

        let double = f64::from_bits(rng.next_u64());
        let narrowed = ScriptValueRef::Double(double).as_f32();
        match narrowed {
            Ok(actual) => {
                assert_eq!(actual.to_bits(), (double as f32).to_bits());
                if double.is_nan() {
                    assert!(actual.is_nan());
                } else if double.is_infinite() {
                    assert_eq!(actual, double as f32);
                } else {
                    assert_eq!(f64::from(actual).to_bits(), double.to_bits());
                }
            }
            Err(error) => {
                assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
                assert!(error.context().is_some());
                if double.is_nan() || double.is_infinite() {
                    panic!("non-finite double {double} must convert to f32");
                }
                let narrowed = double as f32;
                assert!(
                    !(f64::from(narrowed) == double
                        && f64::from(narrowed).to_bits() == double.to_bits())
                );
            }
        }
    }
}

#[test]
fn dynamic_container_conversions_properties() {
    let mut rng = Rng::new(SEED ^ 0x701);

    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<i32> = (0..len).map(|_| rng.next_u32() as i32).collect();
        let value = ScriptValue::from(values.clone());
        assert_dynamic_round_trip(&value);
        let array: RsArray<i32> = <RsArray<i32>>::try_from(value.clone()).expect("owned array");
        assert_eq!(array.as_slice(), values.as_slice());
        let array_view: RsArray<i32> =
            <RsArray<i32>>::try_from(value.to_ref()).expect("view array");
        assert_eq!(array_view.as_slice(), values.as_slice());
        let rebuilt = ScriptValue::from(&array);
        assert!(script_values_equivalent(&rebuilt, &value));
    }

    for _ in 0..CONTAINER_CASES {
        let option = if rng.next_bool() {
            Some(rng.next_u32() as i32)
        } else {
            None
        };
        let value = ScriptValue::from(option);
        assert_dynamic_round_trip(&value);
        let owned: Option<i32> = <Option<i32>>::try_from(value.clone()).expect("owned option");
        assert_eq!(owned, option);
        let borrowed: Option<i32> = <Option<i32>>::try_from(value.to_ref()).expect("view option");
        assert_eq!(borrowed, option);
    }

    for _ in 0..CONTAINER_CASES / 2 {
        let len = rng.next_usize(12);
        let mut map: RsMap<String, i32> = RsMap::new();
        for index in 0..len {
            map.insert(format!("k{index:02}"), rng.next_u32() as i32);
        }
        let value = ScriptValue::from(&map);
        assert_dynamic_round_trip(&value);
        assert!(script_values_equivalent(&ScriptValue::from(map.clone()), &value));
        let rebuilt: RsMap<String, i32> =
            <RsMap<String, i32>>::try_from(value.clone()).expect("owned map");
        assert_eq!(rebuilt, map);
        let rebuilt_view: RsMap<String, i32> =
            <RsMap<String, i32>>::try_from(value.to_ref()).expect("view map");
        assert_eq!(rebuilt_view, map);
    }

    for _ in 0..CONTAINER_CASES / 2 {
        let len = rng.next_usize(12);
        let mut set: RsSet<i32> = RsSet::new();
        while set.len() < len {
            set.insert(rng.next_u32() as i32);
        }
        let value = ScriptValue::from(&set);
        assert_dynamic_round_trip(&value);
        assert!(script_values_equivalent(&ScriptValue::from(set.clone()), &value));
        let rebuilt: RsSet<i32> = <RsSet<i32>>::try_from(value.clone()).expect("owned set");
        assert_eq!(rebuilt, set);
        let rebuilt_view: RsSet<i32> = <RsSet<i32>>::try_from(value.to_ref()).expect("view set");
        assert_eq!(rebuilt_view, set);
    }
}

fn assert_mismatch(error: ScriptError, expected: &str, actual: &str) {
    assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
    let context = error.context().expect("mismatch context");
    assert_eq!(context.expected.as_deref(), Some(expected));
    assert_eq!(context.actual.as_deref(), Some(actual));
    assert!(!context.message.is_empty());
}

#[test]
fn dynamic_accessor_mismatches_report_type_mismatch() {
    let samples = [
        ScriptValue::Bool(true),
        ScriptValue::Int32(7),
        ScriptValue::Float(1.5),
        ScriptValue::String(String::from("text")),
        ScriptValue::Object(ObjectId::new(3)),
        ScriptValue::Struct {
            type_id: TypeId::new(1),
            bytes: vec![0; 4].into_boxed_slice(),
        },
        ScriptValue::Array(vec![ScriptValue::Int32(1)]),
        ScriptValue::Map(vec![(ScriptValue::Int32(1), ScriptValue::Int32(2))]),
        ScriptValue::Set(vec![ScriptValue::Int32(1)]),
        ScriptValue::Optional(None),
    ];

    for value in &samples {
        let view = value.to_ref();
        let actual = view.variant_name();

        macro_rules! check_mismatch {
            ($expected:literal, $method:ident) => {{
                if actual != $expected {
                    let error = view.$method().expect_err("view accessor mismatch");
                    assert_mismatch(error, $expected, actual);
                    let error = value.$method().expect_err("owned accessor mismatch");
                    assert_mismatch(error, $expected, actual);
                }
            }};
        }

        check_mismatch!("Bool", as_bool);
        check_mismatch!("String", as_str);
        check_mismatch!("Object", as_object);
        check_mismatch!("Struct", as_struct);
        check_mismatch!("Array", as_array);
        check_mismatch!("Map", as_map);
        check_mismatch!("Set", as_set);
        check_mismatch!("Optional", as_optional);
    }
}

#[test]
fn dynamic_float_bits_are_preserved() {
    for bits in [
        f32::NAN.to_bits(),
        0x7FC0_1234,
        0x7F80_0001,
        (-0.0_f32).to_bits(),
        f32::INFINITY.to_bits(),
    ] {
        let value = ScriptValue::Float(f32::from_bits(bits));
        match value.to_ref().to_owned() {
            ScriptValue::Float(actual) => assert_eq!(actual.to_bits(), bits),
            other => panic!("unexpected variant: {other:?}"),
        }
        match ScriptValue::from(&value) {
            ScriptValue::Float(actual) => assert_eq!(actual.to_bits(), bits),
            other => panic!("unexpected variant: {other:?}"),
        }
    }

    for bits in [
        f64::NAN.to_bits(),
        0x7FF8_0000_0000_1234,
        0x7FF0_0000_0000_0001,
        (-0.0_f64).to_bits(),
        f64::NEG_INFINITY.to_bits(),
    ] {
        let value = ScriptValue::Double(f64::from_bits(bits));
        match value.to_ref().to_owned() {
            ScriptValue::Double(actual) => assert_eq!(actual.to_bits(), bits),
            other => panic!("unexpected variant: {other:?}"),
        }
        match ScriptValue::from(&value) {
            ScriptValue::Double(actual) => assert_eq!(actual.to_bits(), bits),
            other => panic!("unexpected variant: {other:?}"),
        }
    }
}

#[test]
fn arg_and_return_representations_round_trip_properties() {
    let mut rng = Rng::new(SEED ^ 0x801);

    for _ in 0..CONTAINER_CASES {
        let len = random_len(&mut rng);
        let values: Vec<String> = (0..len).map(|_| random_string(&mut rng)).collect();
        let arg = <Vec<String> as ScriptArg>::as_arg(&values).expect("vec as_arg");
        let size = arg.encoded_size();
        let mut slot = Slot::new();
        let ctx = CallContext::new()
            .with_slot_size(size)
            .with_expected(<Vec<String> as ScriptFfi>::ffi_type());
        // SAFETY: slot aligned and >= size writable bytes.
        unsafe { arg.clone_to_ptr(slot.as_mut_ptr(), &ctx) }.expect("vec arg clone_to_ptr");
        // SAFETY: slot holds size readable encoded bytes.
        let decoded = unsafe { <Vec<String> as ScriptFfi>::from_ptr(slot.as_ptr(), &ctx) }
            .expect("decode vec arg");
        assert_eq!(decoded, values);

        let returned =
            <Vec<String> as ScriptReturn>::into_return(values.clone()).expect("vec into_return");
        assert_eq!(returned, values);
    }

    for _ in 0..CONTAINER_CASES {
        let value = if rng.next_bool() {
            Some(rng.next_u32() as i32)
        } else {
            None
        };
        let arg = <Option<i32> as ScriptArg>::as_arg(&value).expect("option as_arg");
        let size = arg.encoded_size();
        let mut slot = Slot::new();
        let ctx = CallContext::new()
            .with_slot_size(size)
            .with_expected(<Option<i32> as ScriptFfi>::ffi_type());
        // SAFETY: slot aligned and >= size writable bytes.
        unsafe { arg.clone_to_ptr(slot.as_mut_ptr(), &ctx) }.expect("option arg clone_to_ptr");
        // SAFETY: slot holds size readable encoded bytes.
        let decoded = unsafe { <Option<i32> as ScriptFfi>::from_ptr(slot.as_ptr(), &ctx) }
            .expect("decode option arg");
        assert_eq!(decoded, value);

        let returned =
            <Option<i32> as ScriptReturn>::into_return(value).expect("option into_return");
        assert_eq!(returned, value);
    }

    for value in [0_i32, -1, i32::MIN, i32::MAX] {
        assert_eq!(<i32 as ScriptArg>::as_arg(&value).expect("scalar as_arg"), value);
        assert_eq!(<i32 as ScriptReturn>::into_return(value).expect("scalar return"), value);
    }
}
