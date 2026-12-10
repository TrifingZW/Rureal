//! `FIntPoint` 与 `FIntVector` 的反射包装。
//!
//! 两者都是整数坐标结构体；本类型按字段名称同步，并提供常用整数向量运算。

use core::ffi::c_char;
use core::ops::{Add, Mul, Neg, Sub};

use rureal_sys as sys;

use crate::script::class::StructSync;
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
        Self::new(self.x * other.x, self.y * other.y)
    }

    /// 点积。
    pub const fn dot(self, other: Self) -> i32 {
        self.x * other.x + self.y * other.y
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
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for FIntPoint {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<i32> for FIntPoint {
    type Output = Self;

    fn mul(self, scale: i32) -> Self {
        Self::new(self.x * scale, self.y * scale)
    }
}

impl Neg for FIntPoint {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

impl StructSync for FIntPoint {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.x = i32::read_property(object_id, &path.with_field("X"));
        self.y = i32::read_property(object_id, &path.with_field("Y"));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.x.write_property(object_id, &path.with_field("X"));
        self.y.write_property(object_id, &path.with_field("Y"));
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
        Self::new(self.x * other.x, self.y * other.y, self.z * other.z)
    }

    /// 点积。
    pub const fn dot(self, other: Self) -> i32 {
        self.x * other.x + self.y * other.y + self.z * other.z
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
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for FIntVector {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<i32> for FIntVector {
    type Output = Self;

    fn mul(self, scale: i32) -> Self {
        Self::new(self.x * scale, self.y * scale, self.z * scale)
    }
}

impl Neg for FIntVector {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

impl StructSync for FIntVector {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.x = i32::read_property(object_id, &path.with_field("X"));
        self.y = i32::read_property(object_id, &path.with_field("Y"));
        self.z = i32::read_property(object_id, &path.with_field("Z"));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.x.write_property(object_id, &path.with_field("X"));
        self.y.write_property(object_id, &path.with_field("Y"));
        self.z.write_property(object_id, &path.with_field("Z"));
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
