//! `FTransform` 的 Rust 镜像与字段同步。
//!
//! 此镜像用于字段访问，不作为原生 `FTransform` 的逐字节布局。
//! 变换顺序对齐引擎语义——先缩放、再旋转、最后平移。

use core::ffi::c_char;

use rureal_core::script::StructSync;
use rureal_core::script::dynamic;
use rureal_core::script::structure::ScriptStructInfo;
use rureal_core::value::{Path, RurealValue};
use rureal_sys as sys;

use crate::{FQuat, FVector};

/// 反射的 Unreal `FTransform`。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FTransform {
    pub rotation: FQuat,
    pub translation: FVector,
    pub scale3d: FVector,
}

impl Default for FTransform {
    fn default() -> Self {
        Self {
            rotation: FQuat::IDENTITY,
            translation: FVector::ZERO,
            scale3d: FVector::ONE,
        }
    }
}

impl rureal_core::script::types::ScriptTypeMeta for FTransform {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;
    const PATH: &'static str = "/Script/CoreUObject.Transform";
    const PATH_PTR: *const c_char = c"/Script/CoreUObject.Transform".as_ptr();
}

impl FTransform {
    /// 单位变换。
    pub fn identity() -> Self {
        Self::default()
    }

    /// 由旋转、平移与缩放构造变换。
    pub const fn new(rotation: FQuat, translation: FVector, scale3d: FVector) -> Self {
        Self {
            rotation,
            translation,
            scale3d,
        }
    }

    /// 仅包含平移的变换。
    pub const fn from_translation(translation: FVector) -> Self {
        Self::new(FQuat::IDENTITY, translation, FVector::ONE)
    }

    /// 仅包含旋转的变换。
    pub const fn from_rotation(rotation: FQuat) -> Self {
        Self::new(rotation, FVector::ZERO, FVector::ONE)
    }

    /// 仅包含缩放的变换。
    pub const fn from_scale(scale3d: FVector) -> Self {
        Self::new(FQuat::IDENTITY, FVector::ZERO, scale3d)
    }

    /// 替换平移分量。
    pub const fn with_translation(self, translation: FVector) -> Self {
        Self {
            rotation: self.rotation,
            translation,
            scale3d: self.scale3d,
        }
    }

    /// 替换旋转分量。
    pub const fn with_rotation(self, rotation: FQuat) -> Self {
        Self {
            rotation,
            translation: self.translation,
            scale3d: self.scale3d,
        }
    }

    /// 替换缩放分量。
    pub const fn with_scale(self, scale3d: FVector) -> Self {
        Self {
            rotation: self.rotation,
            translation: self.translation,
            scale3d,
        }
    }

    /// 变换一个位置：先缩放、再旋转、最后平移。
    pub fn transform_position(self, point: FVector) -> FVector {
        self.rotation.rotate_vector(self.scale3d.component_mul(point)) + self.translation
    }

    /// 变换一个方向：先缩放、再旋转，不受平移影响。
    pub fn transform_vector(self, vector: FVector) -> FVector {
        self.rotation.rotate_vector(self.scale3d.component_mul(vector))
    }

    /// 逆变换；缩放分量接近零时返回单位变换。
    pub fn inverse(self) -> Self {
        let scale = self.scale3d;
        if scale.x.abs() <= f64::EPSILON
            || scale.y.abs() <= f64::EPSILON
            || scale.z.abs() <= f64::EPSILON
        {
            return Self::identity();
        }

        let inverse_scale = FVector::new(1.0 / scale.x, 1.0 / scale.y, 1.0 / scale.z);
        let inverse_rotation = self.rotation.inverse();
        let inverse_translation =
            -(inverse_rotation.rotate_vector(self.translation).component_mul(inverse_scale));
        Self::new(inverse_rotation, inverse_translation, inverse_scale)
    }

    /// 是否为单位变换。
    pub fn is_identity(self) -> bool {
        self == Self::identity()
    }
}

impl StructSync for FTransform {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.rotation.x = dynamic::read_field(object_id, property_name, "Rotation.X");
        self.rotation.y = dynamic::read_field(object_id, property_name, "Rotation.Y");
        self.rotation.z = dynamic::read_field(object_id, property_name, "Rotation.Z");
        self.rotation.w = dynamic::read_field(object_id, property_name, "Rotation.W");
        self.translation.x = dynamic::read_field(object_id, property_name, "Translation.X");
        self.translation.y = dynamic::read_field(object_id, property_name, "Translation.Y");
        self.translation.z = dynamic::read_field(object_id, property_name, "Translation.Z");
        self.scale3d.x = dynamic::read_field(object_id, property_name, "Scale3D.X");
        self.scale3d.y = dynamic::read_field(object_id, property_name, "Scale3D.Y");
        self.scale3d.z = dynamic::read_field(object_id, property_name, "Scale3D.Z");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let next = (|| -> Option<Self> {
            Some(Self::new(
                FQuat::new(
                    dynamic::try_read_field::<f64>(object_id, property_name, "Rotation.X")?,
                    dynamic::try_read_field::<f64>(object_id, property_name, "Rotation.Y")?,
                    dynamic::try_read_field::<f64>(object_id, property_name, "Rotation.Z")?,
                    dynamic::try_read_field::<f64>(object_id, property_name, "Rotation.W")?,
                ),
                FVector::new(
                    dynamic::try_read_field::<f64>(object_id, property_name, "Translation.X")?,
                    dynamic::try_read_field::<f64>(object_id, property_name, "Translation.Y")?,
                    dynamic::try_read_field::<f64>(object_id, property_name, "Translation.Z")?,
                ),
                FVector::new(
                    dynamic::try_read_field::<f64>(object_id, property_name, "Scale3D.X")?,
                    dynamic::try_read_field::<f64>(object_id, property_name, "Scale3D.Y")?,
                    dynamic::try_read_field::<f64>(object_id, property_name, "Scale3D.Z")?,
                ),
            ))
        })();
        let Some(next) = next else {
            return false;
        };
        *self = next;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "Rotation.X", &self.rotation.x);
        dynamic::write_field(object_id, property_name, "Rotation.Y", &self.rotation.y);
        dynamic::write_field(object_id, property_name, "Rotation.Z", &self.rotation.z);
        dynamic::write_field(object_id, property_name, "Rotation.W", &self.rotation.w);
        dynamic::write_field(object_id, property_name, "Translation.X", &self.translation.x);
        dynamic::write_field(object_id, property_name, "Translation.Y", &self.translation.y);
        dynamic::write_field(object_id, property_name, "Translation.Z", &self.translation.z);
        dynamic::write_field(object_id, property_name, "Scale3D.X", &self.scale3d.x);
        dynamic::write_field(object_id, property_name, "Scale3D.Y", &self.scale3d.y);
        dynamic::write_field(object_id, property_name, "Scale3D.Z", &self.scale3d.z);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field(object_id, property_name, "Rotation.X", &self.rotation.x)
            && dynamic::try_write_field(object_id, property_name, "Rotation.Y", &self.rotation.y)
            && dynamic::try_write_field(object_id, property_name, "Rotation.Z", &self.rotation.z)
            && dynamic::try_write_field(object_id, property_name, "Rotation.W", &self.rotation.w)
            && dynamic::try_write_field(
                object_id,
                property_name,
                "Translation.X",
                &self.translation.x,
            )
            && dynamic::try_write_field(
                object_id,
                property_name,
                "Translation.Y",
                &self.translation.y,
            )
            && dynamic::try_write_field(
                object_id,
                property_name,
                "Translation.Z",
                &self.translation.z,
            )
            && dynamic::try_write_field(object_id, property_name, "Scale3D.X", &self.scale3d.x)
            && dynamic::try_write_field(object_id, property_name, "Scale3D.Y", &self.scale3d.y)
            && dynamic::try_write_field(object_id, property_name, "Scale3D.Z", &self.scale3d.z)
    }
}

impl RurealValue for FTransform {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::new(
            FQuat::new(
                f64::read_property(object_id, &path.with_field("Rotation.X")),
                f64::read_property(object_id, &path.with_field("Rotation.Y")),
                f64::read_property(object_id, &path.with_field("Rotation.Z")),
                f64::read_property(object_id, &path.with_field("Rotation.W")),
            ),
            FVector::new(
                f64::read_property(object_id, &path.with_field("Translation.X")),
                f64::read_property(object_id, &path.with_field("Translation.Y")),
                f64::read_property(object_id, &path.with_field("Translation.Z")),
            ),
            FVector::new(
                f64::read_property(object_id, &path.with_field("Scale3D.X")),
                f64::read_property(object_id, &path.with_field("Scale3D.Y")),
                f64::read_property(object_id, &path.with_field("Scale3D.Z")),
            ),
        )
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.rotation.x.write_property(object_id, &path.with_field("Rotation.X"));
        self.rotation.y.write_property(object_id, &path.with_field("Rotation.Y"));
        self.rotation.z.write_property(object_id, &path.with_field("Rotation.Z"));
        self.rotation.w.write_property(object_id, &path.with_field("Rotation.W"));
        self.translation.x.write_property(object_id, &path.with_field("Translation.X"));
        self.translation.y.write_property(object_id, &path.with_field("Translation.Y"));
        self.translation.z.write_property(object_id, &path.with_field("Translation.Z"));
        self.scale3d.x.write_property(object_id, &path.with_field("Scale3D.X"));
        self.scale3d.y.write_property(object_id, &path.with_field("Scale3D.Y"));
        self.scale3d.z.write_property(object_id, &path.with_field("Scale3D.Z"));
    }
}

impl ScriptStructInfo for FTransform {
    const ENGINE_NAME: &'static str = "Transform";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.Transform";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.Transform".as_ptr();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_transform_sync_accepts_zero_and_propagates_failures() {
        crate::test_support::ensure_mock_host();
        let _ = crate::test_support::take_writes();
        let mut transform = FTransform::new(
            FQuat::new(9.0, 9.0, 9.0, 9.0),
            FVector::new(9.0, 9.0, 9.0),
            FVector::new(9.0, 9.0, 9.0),
        );

        assert!(transform.try_sync_from_host(1, "Transform"));
        assert_eq!(
            transform,
            FTransform::new(FQuat::new(0.0, 0.0, 0.0, 0.0), FVector::ZERO, FVector::ZERO)
        );
        assert_ne!(transform, FTransform::default());

        assert!(transform.try_sync_from_host(2, "Transform"));
        assert_eq!(
            transform,
            FTransform::new(
                FQuat::new(1.0, 2.0, 3.0, 4.0),
                FVector::new(1.0, 2.0, 3.0),
                FVector::new(1.0, 2.0, 3.0)
            )
        );

        let before = transform;
        assert!(!transform.try_sync_from_host(3, "Transform"));
        assert_eq!(transform, before);
        assert!(!transform.try_sync_from_host(4, "Transform"));
        assert_eq!(transform, before, "partial read failure must not commit defaults");

        let _ = crate::test_support::take_writes();
        assert!(transform.try_sync_to_host(2, "Transform"));
        let writes = crate::test_support::take_writes();
        assert_eq!(writes.len(), 10);
        assert!(writes.iter().any(|write| write.field == "Rotation.W" && write.number == 4.0));
        assert!(writes.iter().any(|write| write.field == "Scale3D.Z" && write.number == 3.0));

        let _ = crate::test_support::take_writes();
        assert!(!transform.try_sync_to_host(3, "Transform"));
        assert_eq!(crate::test_support::take_writes().len(), 1);

        let _ = crate::test_support::take_writes();
        assert!(!transform.try_sync_to_host(4, "Transform"));
        let partial = crate::test_support::take_writes();
        assert_eq!(partial.len(), 10);
        let last = partial.last().expect("last write attempt");
        assert_eq!(last.field, "Scale3D.Z");
        assert_eq!(last.number, 3.0, "rejected write must carry the real value");
    }

    const EPSILON: f64 = 1.0e-9;

    fn vector_is(value: FVector, expected: FVector) -> bool {
        (value - expected).length() < EPSILON
    }

    fn quarter_turn_about_z() -> FQuat {
        FQuat::new(
            0.0,
            0.0,
            (core::f64::consts::FRAC_PI_4).sin(),
            (core::f64::consts::FRAC_PI_4).cos(),
        )
    }

    #[test]
    fn identity_leaves_positions_unchanged() {
        let transform = FTransform::identity();
        for point in [FVector::ZERO, FVector::new(1.0, -2.0, 3.5), FVector::new(-100.0, 0.25, 7.0)]
        {
            assert!(vector_is(transform.transform_position(point), point));
            assert!(vector_is(transform.transform_vector(point), point));
        }
        assert!(transform.is_identity());
    }

    #[test]
    fn translation_only_shifts_points() {
        let transform = FTransform::from_translation(FVector::new(10.0, 20.0, 30.0));
        assert!(vector_is(
            transform.transform_position(FVector::new(1.0, 2.0, 3.0)),
            FVector::new(11.0, 22.0, 33.0)
        ));
        // 方向不受平移影响。
        assert!(vector_is(
            transform.transform_vector(FVector::new(1.0, 2.0, 3.0)),
            FVector::new(1.0, 2.0, 3.0)
        ));
    }

    #[test]
    fn uniform_scale_applies_before_translation() {
        let transform = FTransform::from_scale(FVector::new(2.0, 2.0, 2.0))
            .with_translation(FVector::new(10.0, 20.0, 30.0));
        assert!(vector_is(
            transform.transform_position(FVector::new(1.0, 2.0, 3.0)),
            FVector::new(12.0, 24.0, 36.0)
        ));
    }

    #[test]
    fn quarter_turn_about_z_maps_forward_to_right() {
        let transform = FTransform::from_rotation(quarter_turn_about_z());
        assert!(vector_is(transform.transform_position(FVector::FORWARD), FVector::RIGHT));
        assert!(vector_is(transform.transform_vector(FVector::FORWARD), FVector::RIGHT));
    }

    #[test]
    fn inverse_round_trips_positions() {
        let transform = FTransform::new(
            quarter_turn_about_z(),
            FVector::new(10.0, -5.0, 3.0),
            FVector::new(2.0, 2.0, 2.0),
        );
        let point = FVector::new(1.0, 4.0, -2.0);
        let restored = transform.inverse().transform_position(transform.transform_position(point));
        assert!(vector_is(restored, point));
    }

    #[test]
    fn inverse_of_zero_scale_is_identity() {
        let transform = FTransform::new(
            quarter_turn_about_z(),
            FVector::new(1.0, 2.0, 3.0),
            FVector::new(0.0, 1.0, 1.0),
        );
        assert!(transform.inverse().is_identity());
    }

    #[test]
    fn layout_matches_engine_size() {
        assert_eq!(core::mem::size_of::<FTransform>(), 80);
    }
}
