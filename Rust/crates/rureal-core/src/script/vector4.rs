//! `FVector2f`、`FVector3f`、`FVector4f` 与 `FVector4` 的反射包装。
//!
//! 这些类型都是 `noexport` 的 CoreUObject 值结构体；本模块按字段名称同步，
//! 并提供逐分量运算。

use core::ffi::c_char;
use core::ops::{Add, Div, Mul, Neg, Sub};

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

macro_rules! define_vector {
    ($name:ident, $scalar:ty, $engine_name:literal, $engine_path:literal, $(($field:ident, $ue:literal)),+ $(,)?) => {
        impl $name {
            /// 零向量。
            pub const ZERO: Self = Self::new($({ let _ = stringify!($field); 0.0 as $scalar }),+);

            /// 全一分量向量。
            pub const ONE: Self = Self::new($({ let _ = stringify!($field); 1.0 as $scalar }),+);

            /// 逐分量求和。
            pub fn dot(self, other: Self) -> $scalar {
                let mut total = 0.0 as $scalar;
                $(total += self.$field * other.$field;)+
                total
            }

            /// 长度的平方。
            pub fn length_squared(self) -> $scalar {
                self.dot(self)
            }

            /// 向量长度。
            pub fn length(self) -> $scalar {
                self.length_squared().sqrt()
            }

            /// 单位化向量；零向量返回零向量。
            pub fn normalized(self) -> Self {
                let length = self.length();
                if length > <$scalar>::EPSILON {
                    self / length
                } else {
                    Self::ZERO
                }
            }

            /// 逐分量乘积。
            pub fn component_mul(self, other: Self) -> Self {
                Self::new($(self.$field * other.$field),+)
            }

            /// 逐分量最小值。
            pub fn min(self, other: Self) -> Self {
                Self::new($(self.$field.min(other.$field)),+)
            }

            /// 逐分量最大值。
            pub fn max(self, other: Self) -> Self {
                Self::new($(self.$field.max(other.$field)),+)
            }

            /// 线性插值。
            pub fn lerp(self, other: Self, alpha: $scalar) -> Self {
                self + (other - self) * alpha
            }

            /// 是否接近零。
            pub fn is_near_zero(self) -> bool {
                self.length_squared() < <$scalar>::EPSILON
            }
        }

        impl Add for $name {
            type Output = Self;

            fn add(self, other: Self) -> Self {
                Self::new($(self.$field + other.$field),+)
            }
        }

        impl Sub for $name {
            type Output = Self;

            fn sub(self, other: Self) -> Self {
                Self::new($(self.$field - other.$field),+)
            }
        }

        impl Mul<$scalar> for $name {
            type Output = Self;

            fn mul(self, scale: $scalar) -> Self {
                Self::new($(self.$field * scale),+)
            }
        }

        impl Div<$scalar> for $name {
            type Output = Self;

            fn div(self, scale: $scalar) -> Self {
                Self::new($(self.$field / scale),+)
            }
        }

        impl Neg for $name {
            type Output = Self;

            fn neg(self) -> Self {
                Self::new($(-self.$field),+)
            }
        }

        impl StructSync for $name {
            fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
                let path = Path::new(property_name);
                $(self.$field = <$scalar>::read_property(object_id, &path.with_field($ue));)+
            }

            fn sync_to_host(&self, object_id: u64, property_name: &str) {
                let path = Path::new(property_name);
                $(self.$field.write_property(object_id, &path.with_field($ue));)+
            }
        }

        impl RurealValue for $name {
            const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

            fn read_property(object_id: u64, path: &Path) -> Self {
                Self::new($(<$scalar>::read_property(object_id, &path.with_field($ue))),+)
            }

            fn write_property(&self, object_id: u64, path: &Path) {
                $(self.$field.write_property(object_id, &path.with_field($ue));)+
            }

            fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
                encoder.node(Self::KIND, |encoder| {
                    $(encoder.field($ue, |encoder| encoder.value(&self.$field)))&&+
                })
            }
        }

        impl ScriptStructInfo for $name {
            const ENGINE_NAME: &'static str = $engine_name;
            const ENGINE_PATH: &'static str = $engine_path;
            const ENGINE_PATH_PTR: *const c_char = concat!($engine_path, "\0").as_ptr() as *const c_char;
        }

        // SAFETY: the private invocations below mirror contiguous float coordinates in
        // engine order, with the same alignment and no padding or invalid bit patterns.
        unsafe impl ScriptStructBlittable for $name {}
    };
}

/// 反射的 Unreal `FVector2f`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FVector2f {
    pub x: f32,
    pub y: f32,
}

impl FVector2f {
    /// 构造二维向量。
    pub const fn new(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
        }
    }
}

define_vector!(FVector2f, f32, "Vector2f", "/Script/CoreUObject.Vector2f", (x, "X"), (y, "Y"));

/// 反射的 Unreal `FVector3f`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FVector3f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl FVector3f {
    /// 构造三维向量。
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self {
            x,
            y,
            z,
        }
    }

    /// 与另一个向量的叉积。
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }
}

define_vector!(
    FVector3f,
    f32,
    "Vector3f",
    "/Script/CoreUObject.Vector3f",
    (x, "X"),
    (y, "Y"),
    (z, "Z")
);

/// 反射的 Unreal `FVector4f`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C, align(16))]
pub struct FVector4f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl FVector4f {
    /// 构造四维向量。
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self {
            x,
            y,
            z,
            w,
        }
    }
}

define_vector!(
    FVector4f,
    f32,
    "Vector4f",
    "/Script/CoreUObject.Vector4f",
    (x, "X"),
    (y, "Y"),
    (z, "Z"),
    (w, "W")
);

/// 反射的 Unreal `FVector4`（双精度）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C, align(16))]
pub struct FVector4 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl FVector4 {
    /// 构造四维向量。
    pub const fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self {
            x,
            y,
            z,
            w,
        }
    }

    /// 从三维坐标与齐次分量构造。
    pub const fn from_parts(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self::new(x, y, z, w)
    }
}

define_vector!(
    FVector4,
    f64,
    "Vector4",
    "/Script/CoreUObject.Vector4",
    (x, "X"),
    (y, "Y"),
    (z, "Z"),
    (w, "W")
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_arithmetic() {
        let a = FVector2f::new(1.0, 2.0);
        let b = FVector2f::new(3.0, 4.0);
        assert_eq!(a + b, FVector2f::new(4.0, 6.0));
        assert_eq!(a - b, FVector2f::new(-2.0, -2.0));
        assert_eq!(a * 3.0, FVector2f::new(3.0, 6.0));
        assert_eq!(a / 2.0, FVector2f::new(0.5, 1.0));
        assert_eq!(-a, FVector2f::new(-1.0, -2.0));
        assert_eq!(a.dot(b), 11.0);
        assert_eq!(a.component_mul(b), FVector2f::new(3.0, 8.0));
        assert_eq!(a.length_squared(), 5.0);
    }

    #[test]
    fn cross_and_normalize() {
        let x = FVector3f::new(1.0, 0.0, 0.0);
        let y = FVector3f::new(0.0, 1.0, 0.0);
        assert_eq!(x.cross(y), FVector3f::new(0.0, 0.0, 1.0));
        assert_eq!(FVector3f::new(2.0, 0.0, 0.0).normalized(), x);
        assert!(FVector3f::ZERO.normalized().is_near_zero());
    }

    #[test]
    fn vector4_math() {
        let a = FVector4::new(1.0, 2.0, 3.0, 4.0);
        let b = FVector4::new(2.0, 2.0, 2.0, 2.0);
        assert_eq!(a.dot(b), 20.0);
        assert_eq!(a.lerp(b, 0.5), FVector4::new(1.5, 2.0, 2.5, 3.0));
        assert_eq!(FVector4::from_parts(1.0, 2.0, 3.0, 1.0), a - FVector4::new(0.0, 0.0, 0.0, 3.0));
    }

    #[test]
    fn layout_matches_engine_sizes_and_alignment() {
        assert_eq!(core::mem::size_of::<FVector2f>(), 8);
        assert_eq!(core::mem::size_of::<FVector3f>(), 12);
        assert_eq!(core::mem::size_of::<FVector4f>(), 16);
        assert_eq!(core::mem::size_of::<FVector4>(), 32);
        assert_eq!(core::mem::align_of::<FVector4f>(), 16);
        assert_eq!(core::mem::align_of::<FVector4>(), 16);
    }
}
