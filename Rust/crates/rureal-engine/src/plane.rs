//! `FPlane` 的运算扩展。
//!
//! 生成的 `FPlane` 镜像提供布局与字段；本模块补充构造、距离与归一化方法，
//! 并按字段名同步反射结构体。

use core::ffi::c_char;

use rureal_core::script::StructSync;
use rureal_core::script::dynamic;
use rureal_core::script::structure::ScriptStructInfo;
use rureal_core::value::{Path, RurealValue};
use rureal_sys as sys;

use crate::{FPlane, FVector};

impl FPlane {
    /// 构造平面。
    pub const fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self {
            x,
            y,
            z,
            w,
        }
    }

    /// 由平面上的点与法线构造平面；零法线返回默认值。
    pub fn from_point_and_normal(point: FVector, normal: FVector) -> Self {
        if normal.length() <= f64::EPSILON {
            return Self::default();
        }

        let normal = normal.normalized();
        Self::new(normal.x, normal.y, normal.z, -normal.dot(point))
    }

    /// 平面法线。
    pub fn normal(self) -> FVector {
        FVector::new(self.x, self.y, self.z)
    }

    /// 与另一个平面的四维点积。
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z + self.w * other.w
    }

    /// 平面方程在点上的取值。
    pub fn plane_dot(self, point: FVector) -> f64 {
        self.x * point.x + self.y * point.y + self.z * point.z + self.w
    }

    /// 点到平面的有符号距离；零法线返回 `0.0`。
    pub fn distance_to_point(self, point: FVector) -> f64 {
        let length = self.normal().length();
        if length <= f64::EPSILON {
            return 0.0;
        }

        self.plane_dot(point) / length
    }

    /// 单位化平面；零法线返回自身。
    pub fn normalized(self) -> Self {
        let length = self.normal().length();
        if length <= f64::EPSILON {
            return self;
        }

        Self::new(self.x / length, self.y / length, self.z / length, self.w / length)
    }

    /// 翻转平面朝向。
    pub fn flip(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, -self.w)
    }

    /// 法线是否有效。
    pub fn is_valid(self) -> bool {
        self.normal().length() > f64::EPSILON
    }
}

impl StructSync for FPlane {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.x = dynamic::read_field(object_id, property_name, "X");
        self.y = dynamic::read_field(object_id, property_name, "Y");
        self.z = dynamic::read_field(object_id, property_name, "Z");
        self.w = dynamic::read_field(object_id, property_name, "W");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let next = (|| -> Option<Self> {
            Some(Self::new(
                dynamic::try_read_field::<f64>(object_id, property_name, "X")?,
                dynamic::try_read_field::<f64>(object_id, property_name, "Y")?,
                dynamic::try_read_field::<f64>(object_id, property_name, "Z")?,
                dynamic::try_read_field::<f64>(object_id, property_name, "W")?,
            ))
        })();
        let Some(next) = next else {
            return false;
        };
        *self = next;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "X", &self.x);
        dynamic::write_field(object_id, property_name, "Y", &self.y);
        dynamic::write_field(object_id, property_name, "Z", &self.z);
        dynamic::write_field(object_id, property_name, "W", &self.w);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field(object_id, property_name, "X", &self.x)
            && dynamic::try_write_field(object_id, property_name, "Y", &self.y)
            && dynamic::try_write_field(object_id, property_name, "Z", &self.z)
            && dynamic::try_write_field(object_id, property_name, "W", &self.w)
    }
}

impl RurealValue for FPlane {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::new(
            f64::read_property(object_id, &path.with_field("X")),
            f64::read_property(object_id, &path.with_field("Y")),
            f64::read_property(object_id, &path.with_field("Z")),
            f64::read_property(object_id, &path.with_field("W")),
        )
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.x.write_property(object_id, &path.with_field("X"));
        self.y.write_property(object_id, &path.with_field("Y"));
        self.z.write_property(object_id, &path.with_field("Z"));
        self.w.write_property(object_id, &path.with_field("W"));
    }
}

impl ScriptStructInfo for FPlane {
    const ENGINE_NAME: &'static str = "Plane";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.Plane";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.Plane".as_ptr();
}

// The generated repr(C) mirror lacks native TPlane's 16-byte alignment.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_plane_sync_accepts_zero_and_propagates_failures() {
        crate::test_support::ensure_mock_host();
        let _ = crate::test_support::take_writes();
        let mut plane = FPlane::new(9.0, 9.0, 9.0, 9.0);

        assert!(plane.try_sync_from_host(1, "Plane"));
        assert_eq!(plane, FPlane::new(0.0, 0.0, 0.0, 0.0));
        assert!(plane.try_sync_from_host(2, "Plane"));
        assert_eq!(plane, FPlane::new(1.0, 2.0, 3.0, 4.0));

        let before = plane;
        assert!(!plane.try_sync_from_host(3, "Plane"));
        assert_eq!(plane, before);
        assert!(!plane.try_sync_from_host(4, "Plane"));
        assert_eq!(plane, before, "partial read failure must not commit defaults");

        let _ = crate::test_support::take_writes();
        assert!(plane.try_sync_to_host(2, "Plane"));
        let writes = crate::test_support::take_writes();
        assert_eq!(writes.len(), 4);
        assert!(writes.iter().any(|write| write.field == "W" && write.number == 4.0));

        let _ = crate::test_support::take_writes();
        assert!(!plane.try_sync_to_host(3, "Plane"));
        assert_eq!(crate::test_support::take_writes().len(), 1);

        let _ = crate::test_support::take_writes();
        assert!(!plane.try_sync_to_host(4, "Plane"));
        let partial = crate::test_support::take_writes();
        assert_eq!(partial.len(), 4);
        let last = partial.last().expect("last write attempt");
        assert_eq!(last.field, "W");
        assert_eq!(last.number, 4.0, "rejected write must carry the real value");
    }

    fn approx_eq(a: f64, b: f64) -> bool {
        (a - b).abs() < 1.0e-9
    }

    #[test]
    fn plane_through_origin_has_zero_distance() {
        let plane = FPlane::new(0.0, 0.0, 1.0, 0.0);
        assert!(approx_eq(plane.distance_to_point(FVector::ZERO), 0.0));
    }

    #[test]
    fn plane_at_height_has_expected_distance() {
        let plane = FPlane::new(0.0, 0.0, -1.0, 5.0);
        assert!(approx_eq(plane.distance_to_point(FVector::ZERO), 5.0));
        assert!(approx_eq(plane.distance_to_point(FVector::new(0.0, 0.0, 5.0)), 0.0));
    }

    #[test]
    fn point_and_normal_construction_matches_plane() {
        let point = FVector::new(0.0, 0.0, 5.0);
        let plane = FPlane::from_point_and_normal(point, FVector::UP);

        assert_eq!(plane.normal(), FVector::UP);
        assert!(plane.is_valid());
        assert!(approx_eq(plane.plane_dot(point), 0.0));
        assert!(approx_eq(plane.distance_to_point(FVector::ZERO), -5.0));

        let zero_normal = FPlane::from_point_and_normal(point, FVector::ZERO);
        assert_eq!(zero_normal, FPlane::default());
    }

    #[test]
    fn normalization_preserves_zero_distances() {
        let plane = FPlane::new(0.0, 0.0, 2.0, -10.0);
        let normalized = plane.normalized();

        assert!(approx_eq(plane.distance_to_point(FVector::ZERO), -5.0));
        assert!(approx_eq(normalized.distance_to_point(FVector::ZERO), -5.0));
        assert!(approx_eq(normalized.distance_to_point(FVector::new(0.0, 0.0, 5.0)), 0.0));

        assert_eq!(FPlane::default().normalized(), FPlane::default());
    }

    #[test]
    fn flip_negates_distance() {
        let plane = FPlane::new(0.0, 0.0, -1.0, 5.0);
        let flipped = plane.flip();

        assert!(approx_eq(plane.distance_to_point(FVector::ZERO), 5.0));
        assert!(approx_eq(flipped.distance_to_point(FVector::ZERO), -5.0));
    }

    #[test]
    fn dot_is_four_dimensional() {
        let a = FPlane::new(1.0, 2.0, 3.0, 4.0);
        let b = FPlane::new(5.0, 6.0, 7.0, 8.0);

        assert!(approx_eq(a.dot(b), 70.0));
    }

    #[test]
    fn layout_matches_engine_stride() {
        assert_eq!(core::mem::size_of::<FPlane>(), 32);
    }
}
