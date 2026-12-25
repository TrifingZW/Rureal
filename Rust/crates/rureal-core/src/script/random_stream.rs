//! `FRandomStream` 的反射包装与确定性随机数序列。
//!
//! 引擎的 `FRandomStream` 保存 `InitialSeed` 与可变的 `Seed`；本类型按字段名称
//! 同步这两个 `int32` 值，并复现引擎使用的线性同余序列。

use core::ffi::c_char;

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FRandomStream`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(C)]
pub struct FRandomStream {
    initial_seed: i32,
    seed: i32,
}

impl FRandomStream {
    /// 以初始种子创建随机流。
    pub const fn new(initial_seed: i32) -> Self {
        Self {
            initial_seed,
            seed: initial_seed,
        }
    }

    /// 初始种子。
    pub const fn initial_seed(&self) -> i32 {
        self.initial_seed
    }

    /// 当前种子。
    pub const fn seed(&self) -> i32 {
        self.seed
    }

    /// 将当前种子重置为初始种子。
    pub fn reset(&mut self) {
        self.seed = self.initial_seed;
    }

    /// 生成 `[0, 1)` 区间的浮点值并推进种子。
    pub fn fr_and(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(196_314_165).wrapping_add(907_633_515);
        ((self.seed as u32) >> 9) as f32 / (1u32 << 23) as f32
    }

    /// 生成 `[0, max)` 区间的整数；`max <= 0` 时返回零。
    pub fn rand_helper(&mut self, max: i32) -> i32 {
        if max <= 0 {
            return 0;
        }

        let value = (self.fr_and() * max as f32) as i32;
        value.clamp(0, max - 1)
    }

    /// 生成 `[min, max)` 区间的整数；区间为空时返回 `min`。
    pub fn rand_range(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }

        if let Some(span) = max.checked_sub(min) {
            return min.wrapping_add(self.rand_helper(span));
        }

        let span = i64::from(max) - i64::from(min);
        let offset = ((f64::from(self.fr_and()) * span as f64) as i64).clamp(0, span - 1);
        (i64::from(min) + offset) as i32
    }
}

impl StructSync for FRandomStream {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.initial_seed = dynamic::read_field(object_id, property_name, "InitialSeed");
        self.seed = dynamic::read_field(object_id, property_name, "Seed");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(initial_seed) =
            dynamic::try_read_field::<i32>(object_id, property_name, "InitialSeed")
        else {
            return false;
        };
        let Some(seed) = dynamic::try_read_field::<i32>(object_id, property_name, "Seed") else {
            return false;
        };
        self.initial_seed = initial_seed;
        self.seed = seed;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "InitialSeed", &self.initial_seed);
        dynamic::write_field(object_id, property_name, "Seed", &self.seed);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_bits(
            object_id,
            property_name,
            "InitialSeed",
            sys::SCRIPT_TYPE_INT32,
            self.initial_seed as i64 as u64,
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "Seed",
            sys::SCRIPT_TYPE_INT32,
            self.seed as i64 as u64,
        )
    }
}

impl RurealValue for FRandomStream {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            initial_seed: i32::read_property(object_id, &path.with_field("InitialSeed")),
            seed: i32::read_property(object_id, &path.with_field("Seed")),
        }
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self {
            initial_seed: i32::try_read_property(object_id, &path.with_field("InitialSeed"))?,
            seed: i32::try_read_property(object_id, &path.with_field("Seed"))?,
        })
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.initial_seed.write_property(object_id, &path.with_field("InitialSeed"));
        self.seed.write_property(object_id, &path.with_field("Seed"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("InitialSeed", |encoder| encoder.value(&self.initial_seed))
                && encoder.field("Seed", |encoder| encoder.value(&self.seed))
        })
    }
}

impl ScriptStructInfo for FRandomStream {
    const ENGINE_NAME: &'static str = "RandomStream";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.RandomStream";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.RandomStream".as_ptr();
}

// SAFETY: repr(C) mirrors the two contiguous 32-bit seed words; all bits are valid.
unsafe impl ScriptStructBlittable for FRandomStream {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};

    unsafe extern "C" fn path_read(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null()
            || path.is_null()
            || kind != sys::SCRIPT_TYPE_INT32
            || mode != sys::VALUE_MODE_BITS as u32
        {
            return false;
        }
        // SAFETY: The host lends a live path and writes only into the provided payload.
        unsafe {
            let path = &*path;
            let field = if path.field.is_null() {
                ""
            } else {
                match CStr::from_ptr(path.field).to_str() {
                    Ok(field) => field,
                    Err(_) => return false,
                }
            };
            let value = match (object_id, field) {
                (1, "InitialSeed" | "Seed") => 0,
                (2, "InitialSeed") => 7,
                (2, "Seed") => -9,
                _ => return false,
            };
            (*out).bits = value as i64 as u64;
        }
        true
    }

    unsafe extern "C" fn path_write(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        payload: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if object_id != 2
            || path.is_null()
            || payload.is_null()
            || kind != sys::SCRIPT_TYPE_INT32
            || mode != sys::VALUE_MODE_BITS as u32
        {
            return false;
        }
        // SAFETY: The host lends a live path and reads only the provided payload.
        unsafe {
            let path = &*path;
            let field = if path.field.is_null() {
                ""
            } else {
                match CStr::from_ptr(path.field).to_str() {
                    Ok(field) => field,
                    Err(_) => return false,
                }
            };
            matches!(field, "InitialSeed" | "Seed")
        }
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = path_read;
        reflection.value_codec_reflection_path_write = path_write;
        reflection
    });

    #[test]
    fn checked_sync_and_read_accept_zero_and_report_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut stream = FRandomStream::new(99);
            assert!(stream.try_sync_from_host(1, "Stream"));
            assert_eq!(stream, FRandomStream::default());
            assert!(stream.try_sync_from_host(2, "Stream"));
            assert_eq!(stream.initial_seed(), 7);
            assert_eq!(stream.seed(), -9);
            assert!(!stream.try_sync_from_host(3, "Stream"));
            assert_eq!(stream.initial_seed(), 7);
            assert_eq!(stream.seed(), -9);
            assert!(stream.try_sync_to_host(2, "Stream"));
            assert!(!stream.try_sync_to_host(3, "Stream"));

            let path = Path::new("Stream");
            assert_eq!(FRandomStream::try_read_property(1, &path), Some(FRandomStream::default()));
            assert_eq!(
                FRandomStream::try_read_property(2, &path),
                Some(FRandomStream {
                    initial_seed: 7,
                    seed: -9,
                })
            );
            assert_eq!(FRandomStream::try_read_property(3, &path), None);
        });
    }

    #[test]
    fn new_sets_initial_and_current_seed() {
        let stream = FRandomStream::new(12345);
        assert_eq!(stream.initial_seed(), 12345);
        assert_eq!(stream.seed(), 12345);
    }

    #[test]
    fn identical_seeds_produce_identical_sequences() {
        let mut left = FRandomStream::new(42);
        let mut right = FRandomStream::new(42);
        for _ in 0..16 {
            assert_eq!(left.fr_and(), right.fr_and());
        }
    }

    #[test]
    fn reset_replays_the_sequence() {
        let mut stream = FRandomStream::new(7);
        let first: Vec<f32> = (0..8).map(|_| stream.fr_and()).collect();
        stream.reset();
        let second: Vec<f32> = (0..8).map(|_| stream.fr_and()).collect();
        assert_eq!(first, second);
    }

    #[test]
    fn float_values_stay_in_unit_interval() {
        let mut stream = FRandomStream::new(-9);
        for _ in 0..1024 {
            let value = stream.fr_and();
            assert!((0.0..1.0).contains(&value), "{value}");
        }
    }

    #[test]
    fn integer_ranges_are_inclusive_lower_exclusive_upper() {
        let mut stream = FRandomStream::new(2024);
        for _ in 0..512 {
            assert!((0..3).contains(&stream.rand_helper(3)));
            assert!((5..10).contains(&stream.rand_range(5, 10)));
        }

        assert_eq!(stream.rand_helper(0), 0);
        assert_eq!(stream.rand_helper(-1), 0);
        assert_eq!(stream.rand_range(4, 4), 4);
        assert_eq!(stream.rand_range(9, 3), 9);
    }

    #[test]
    fn layout_matches_engine_size() {
        assert_eq!(core::mem::size_of::<FRandomStream>(), 8);
    }
}
