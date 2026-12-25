//! `FIntPoint` 与 `FIntVector` 的反射包装。
//!
//! 两者都是整数坐标结构体；本类型按字段名称同步，并提供常用整数向量运算。

use core::ffi::c_char;
use core::ops::{Add, Mul, Neg, Sub};

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FIntPoint`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(C)]
pub struct FIntPoint {
    pub x: i32,
    pub y: i32,
}

impl FIntPoint {
    /// 零坐标。
    pub const ZERO: Self = Self::new(0, 0);
    /// 全一坐标。
    pub const ONE: Self = Self::new(1, 1);

    /// 构造整数坐标。
    pub const fn new(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
        }
    }

    /// 逐分量乘积。
    pub const fn component_mul(self, other: Self) -> Self {
        Self::new(self.x.wrapping_mul(other.x), self.y.wrapping_mul(other.y))
    }

    /// 点积。
    pub const fn dot(self, other: Self) -> i32 {
        self.x.wrapping_mul(other.x).wrapping_add(self.y.wrapping_mul(other.y))
    }

    /// 长度平方。
    pub const fn length_squared(self) -> i32 {
        self.dot(self)
    }

    /// 是否为零坐标。
    pub const fn is_zero(self) -> bool {
        self.x == 0 && self.y == 0
    }
}

impl Add for FIntPoint {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x.wrapping_add(other.x), self.y.wrapping_add(other.y))
    }
}

impl Sub for FIntPoint {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x.wrapping_sub(other.x), self.y.wrapping_sub(other.y))
    }
}

impl Mul<i32> for FIntPoint {
    type Output = Self;

    fn mul(self, scale: i32) -> Self {
        Self::new(self.x.wrapping_mul(scale), self.y.wrapping_mul(scale))
    }
}

impl Neg for FIntPoint {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(self.x.wrapping_neg(), self.y.wrapping_neg())
    }
}

impl StructSync for FIntPoint {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.x = dynamic::read_field(object_id, property_name, "X");
        self.y = dynamic::read_field(object_id, property_name, "Y");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(x) = dynamic::try_read_field::<i32>(object_id, property_name, "X") else {
            return false;
        };
        let Some(y) = dynamic::try_read_field::<i32>(object_id, property_name, "Y") else {
            return false;
        };
        self.x = x;
        self.y = y;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "X", &self.x);
        dynamic::write_field(object_id, property_name, "Y", &self.y);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_bits(
            object_id,
            property_name,
            "X",
            sys::SCRIPT_TYPE_INT32,
            self.x as i64 as u64,
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "Y",
            sys::SCRIPT_TYPE_INT32,
            self.y as i64 as u64,
        )
    }
}

impl RurealValue for FIntPoint {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::new(
            i32::read_property(object_id, &path.with_field("X")),
            i32::read_property(object_id, &path.with_field("Y")),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self::new(
            i32::try_read_property(object_id, &path.with_field("X"))?,
            i32::try_read_property(object_id, &path.with_field("Y"))?,
        ))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.x.write_property(object_id, &path.with_field("X"));
        self.y.write_property(object_id, &path.with_field("Y"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("X", |encoder| encoder.value(&self.x))
                && encoder.field("Y", |encoder| encoder.value(&self.y))
        })
    }
}

impl ScriptStructInfo for FIntPoint {
    const ENGINE_NAME: &'static str = "IntPoint";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.IntPoint";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.IntPoint".as_ptr();
}

// SAFETY: repr(C) mirrors two contiguous i32 coordinates, with no padding.
unsafe impl ScriptStructBlittable for FIntPoint {}

/// 反射的 Unreal `FIntVector`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(C)]
pub struct FIntVector {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl FIntVector {
    /// 零坐标。
    pub const ZERO: Self = Self::new(0, 0, 0);
    /// 全一坐标。
    pub const ONE: Self = Self::new(1, 1, 1);

    /// 构造整数向量。
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self {
            x,
            y,
            z,
        }
    }

    /// 逐分量乘积。
    pub const fn component_mul(self, other: Self) -> Self {
        Self::new(
            self.x.wrapping_mul(other.x),
            self.y.wrapping_mul(other.y),
            self.z.wrapping_mul(other.z),
        )
    }

    /// 点积。
    pub const fn dot(self, other: Self) -> i32 {
        self.x
            .wrapping_mul(other.x)
            .wrapping_add(self.y.wrapping_mul(other.y))
            .wrapping_add(self.z.wrapping_mul(other.z))
    }

    /// 长度平方。
    pub const fn length_squared(self) -> i32 {
        self.dot(self)
    }

    /// 是否为零坐标。
    pub const fn is_zero(self) -> bool {
        self.x == 0 && self.y == 0 && self.z == 0
    }
}

impl Add for FIntVector {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(
            self.x.wrapping_add(other.x),
            self.y.wrapping_add(other.y),
            self.z.wrapping_add(other.z),
        )
    }
}

impl Sub for FIntVector {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(
            self.x.wrapping_sub(other.x),
            self.y.wrapping_sub(other.y),
            self.z.wrapping_sub(other.z),
        )
    }
}

impl Mul<i32> for FIntVector {
    type Output = Self;

    fn mul(self, scale: i32) -> Self {
        Self::new(
            self.x.wrapping_mul(scale),
            self.y.wrapping_mul(scale),
            self.z.wrapping_mul(scale),
        )
    }
}

impl Neg for FIntVector {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(self.x.wrapping_neg(), self.y.wrapping_neg(), self.z.wrapping_neg())
    }
}

impl StructSync for FIntVector {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.x = dynamic::read_field(object_id, property_name, "X");
        self.y = dynamic::read_field(object_id, property_name, "Y");
        self.z = dynamic::read_field(object_id, property_name, "Z");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(x) = dynamic::try_read_field::<i32>(object_id, property_name, "X") else {
            return false;
        };
        let Some(y) = dynamic::try_read_field::<i32>(object_id, property_name, "Y") else {
            return false;
        };
        let Some(z) = dynamic::try_read_field::<i32>(object_id, property_name, "Z") else {
            return false;
        };
        self.x = x;
        self.y = y;
        self.z = z;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "X", &self.x);
        dynamic::write_field(object_id, property_name, "Y", &self.y);
        dynamic::write_field(object_id, property_name, "Z", &self.z);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_bits(
            object_id,
            property_name,
            "X",
            sys::SCRIPT_TYPE_INT32,
            self.x as i64 as u64,
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "Y",
            sys::SCRIPT_TYPE_INT32,
            self.y as i64 as u64,
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "Z",
            sys::SCRIPT_TYPE_INT32,
            self.z as i64 as u64,
        )
    }
}

impl RurealValue for FIntVector {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::new(
            i32::read_property(object_id, &path.with_field("X")),
            i32::read_property(object_id, &path.with_field("Y")),
            i32::read_property(object_id, &path.with_field("Z")),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self::new(
            i32::try_read_property(object_id, &path.with_field("X"))?,
            i32::try_read_property(object_id, &path.with_field("Y"))?,
            i32::try_read_property(object_id, &path.with_field("Z"))?,
        ))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.x.write_property(object_id, &path.with_field("X"));
        self.y.write_property(object_id, &path.with_field("Y"));
        self.z.write_property(object_id, &path.with_field("Z"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("X", |encoder| encoder.value(&self.x))
                && encoder.field("Y", |encoder| encoder.value(&self.y))
                && encoder.field("Z", |encoder| encoder.value(&self.z))
        })
    }
}

impl ScriptStructInfo for FIntVector {
    const ENGINE_NAME: &'static str = "IntVector";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.IntVector";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.IntVector".as_ptr();
}

// SAFETY: repr(C) mirrors three contiguous i32 coordinates, with no padding.
unsafe impl ScriptStructBlittable for FIntVector {}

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
            let value: i64 = match object_id {
                1 => match field {
                    "X" | "Y" | "Z" => 0,
                    _ => return false,
                },
                2 => match field {
                    "X" => 1,
                    "Y" => -2,
                    "Z" => 3,
                    _ => return false,
                },
                3 => match field {
                    "X" => 0,
                    _ => return false,
                },
                _ => return false,
            };
            (*out).bits = value as u64;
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
            matches!(field, "X" | "Y" | "Z")
        }
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = path_read;
        reflection.value_codec_reflection_path_write = path_write;
        reflection
    });

    #[test]
    fn try_read_property_distinguishes_values_and_failures() {
        with_reflection(&REFLECTION, || {
            let path = Path::new("Point");
            assert_eq!(FIntPoint::try_read_property(1, &path), Some(FIntPoint::ZERO));
            assert_eq!(FIntPoint::try_read_property(2, &path), Some(FIntPoint::new(1, -2)));
            assert_eq!(FIntPoint::try_read_property(3, &path), None);
            assert_eq!(FIntPoint::read_property(3, &path), FIntPoint::ZERO);

            assert_eq!(FIntVector::try_read_property(1, &path), Some(FIntVector::ZERO));
            assert_eq!(FIntVector::try_read_property(2, &path), Some(FIntVector::new(1, -2, 3)));
            assert_eq!(FIntVector::try_read_property(3, &path), None);
            assert_eq!(FIntVector::read_property(3, &path), FIntVector::ZERO);
        });
    }

    #[test]
    fn checked_sync_accepts_zero_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut point = FIntPoint::new(9, 9);
            assert!(point.try_sync_from_host(1, "Point"));
            assert_eq!(point, FIntPoint::ZERO);
            assert!(point.try_sync_from_host(2, "Point"));
            assert_eq!(point, FIntPoint::new(1, -2));
            assert!(!point.try_sync_from_host(3, "Point"));
            assert_eq!(point, FIntPoint::new(1, -2));
            assert!(point.try_sync_to_host(2, "Point"));
            assert!(!point.try_sync_to_host(3, "Point"));

            let mut vector = FIntVector::new(9, 9, 9);
            assert!(vector.try_sync_from_host(1, "Vector"));
            assert_eq!(vector, FIntVector::ZERO);
            assert!(vector.try_sync_from_host(2, "Vector"));
            assert_eq!(vector, FIntVector::new(1, -2, 3));
            assert!(!vector.try_sync_from_host(3, "Vector"));
            assert_eq!(vector, FIntVector::new(1, -2, 3));
            assert!(vector.try_sync_to_host(2, "Vector"));
            assert!(!vector.try_sync_to_host(3, "Vector"));
        });
    }

    #[test]
    fn point_arithmetic() {
        let a = FIntPoint::new(1, 2);
        let b = FIntPoint::new(3, 4);
        assert_eq!(a + b, FIntPoint::new(4, 6));
        assert_eq!(a - b, FIntPoint::new(-2, -2));
        assert_eq!(a * 3, FIntPoint::new(3, 6));
        assert_eq!(-a, FIntPoint::new(-1, -2));
        assert_eq!(a.component_mul(b), FIntPoint::new(3, 8));
        assert_eq!(a.dot(b), 11);
        assert_eq!(a.length_squared(), 5);
        assert!(FIntPoint::ZERO.is_zero());
    }

    #[test]
    fn vector_arithmetic() {
        let a = FIntVector::new(1, 2, 3);
        let b = FIntVector::new(4, 5, 6);
        assert_eq!(a + b, FIntVector::new(5, 7, 9));
        assert_eq!(a - b, FIntVector::new(-3, -3, -3));
        assert_eq!(a * 2, FIntVector::new(2, 4, 6));
        assert_eq!(-a, FIntVector::new(-1, -2, -3));
        assert_eq!(a.component_mul(b), FIntVector::new(4, 10, 18));
        assert_eq!(a.dot(b), 32);
        assert_eq!(a.length_squared(), 14);
        assert!(FIntVector::ZERO.is_zero());
    }

    #[test]
    fn layout_matches_engine_sizes() {
        assert_eq!(core::mem::size_of::<FIntPoint>(), 8);
        assert_eq!(core::mem::size_of::<FIntVector>(), 12);
    }
}
