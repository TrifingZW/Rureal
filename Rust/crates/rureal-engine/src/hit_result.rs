//! `FHitResult`、`FLatentActionInfo` 与 `ETraceTypeQuery` 的反射包装。
//!
//! 这些类型属于 Engine 模块；`FHitResult` 与 `FLatentActionInfo` 按字段名称同步，
//! 不依赖引擎结构体内存布局。

use core::ffi::c_char;

use rureal_core::script::StructSync;
use rureal_core::script::name::FName;
use rureal_core::script::structure::ScriptStructInfo;
use rureal_core::script::value::{Path, RurealValue};
use rureal_core::{UObj, api::marker};
use rureal_sys as sys;

use crate::FVector;

/// 引擎物理材质的对象句柄。
pub type UPhysicalMaterial = UObj<marker::UObject>;

/// 反射的 Unreal `FHitResult`。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FHitResult {
    pub blocking_hit: bool,
    pub start_penetrating: bool,
    pub time: f32,
    pub distance: f32,
    pub location: FVector,
    pub impact_point: FVector,
    pub normal: FVector,
    pub impact_normal: FVector,
    pub bone_name: FName,
    pub item: i32,
    pub element_index: i32,
    pub face_index: i32,
    pub actor: UObj<marker::AActor>,
    pub component: UObj<marker::USceneComponent>,
    pub physical_material: UPhysicalMaterial,
}

impl FHitResult {
    /// 是否命中。
    pub const fn is_blocking(&self) -> bool {
        self.blocking_hit
    }

    /// 命中点。
    pub const fn impact_point(&self) -> FVector {
        self.impact_point
    }

    /// 命中法线。
    pub const fn normal(&self) -> FVector {
        self.normal
    }

    /// 命中 Actor 是否有效。
    pub fn has_actor(&self) -> bool {
        self.actor.is_valid()
    }
}

fn read_vector(object_id: u64, path: &Path) -> FVector {
    FVector::new(
        f64::read_property(object_id, &path.with_field("X")),
        f64::read_property(object_id, &path.with_field("Y")),
        f64::read_property(object_id, &path.with_field("Z")),
    )
}

fn write_vector(object_id: u64, path: &Path, value: FVector) {
    value.x.write_property(object_id, &path.with_field("X"));
    value.y.write_property(object_id, &path.with_field("Y"));
    value.z.write_property(object_id, &path.with_field("Z"));
}

impl StructSync for FHitResult {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        *self = <Self as RurealValue>::read_property(object_id, &Path::new(property_name));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        <Self as RurealValue>::write_property(self, object_id, &Path::new(property_name));
    }
}

impl RurealValue for FHitResult {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            blocking_hit: bool::read_property(object_id, &path.with_field("bBlockingHit")),
            start_penetrating: bool::read_property(
                object_id,
                &path.with_field("bStartPenetrating"),
            ),
            time: f32::read_property(object_id, &path.with_field("Time")),
            distance: f32::read_property(object_id, &path.with_field("Distance")),
            location: read_vector(object_id, &path.with_field("Location")),
            impact_point: read_vector(object_id, &path.with_field("ImpactPoint")),
            normal: read_vector(object_id, &path.with_field("Normal")),
            impact_normal: read_vector(object_id, &path.with_field("ImpactNormal")),
            bone_name: FName::read_property(object_id, &path.with_field("BoneName")),
            item: i32::read_property(object_id, &path.with_field("Item")),
            element_index: i32::read_property(object_id, &path.with_field("ElementIndex")),
            face_index: i32::read_property(object_id, &path.with_field("FaceIndex")),
            actor: UObj::<marker::AActor>::read_property(object_id, &path.with_field("Actor")),
            component: UObj::<marker::USceneComponent>::read_property(
                object_id,
                &path.with_field("Component"),
            ),
            physical_material: UObj::<marker::UObject>::read_property(
                object_id,
                &path.with_field("PhysMaterial"),
            ),
        }
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.blocking_hit.write_property(object_id, &path.with_field("bBlockingHit"));
        self.start_penetrating.write_property(object_id, &path.with_field("bStartPenetrating"));
        self.time.write_property(object_id, &path.with_field("Time"));
        self.distance.write_property(object_id, &path.with_field("Distance"));
        write_vector(object_id, &path.with_field("Location"), self.location);
        write_vector(object_id, &path.with_field("ImpactPoint"), self.impact_point);
        write_vector(object_id, &path.with_field("Normal"), self.normal);
        write_vector(object_id, &path.with_field("ImpactNormal"), self.impact_normal);
        self.bone_name.write_property(object_id, &path.with_field("BoneName"));
        self.item.write_property(object_id, &path.with_field("Item"));
        self.element_index.write_property(object_id, &path.with_field("ElementIndex"));
        self.face_index.write_property(object_id, &path.with_field("FaceIndex"));
        self.actor.write_property(object_id, &path.with_field("Actor"));
        self.component.write_property(object_id, &path.with_field("Component"));
        self.physical_material.write_property(object_id, &path.with_field("PhysMaterial"));
    }
}

impl ScriptStructInfo for FHitResult {
    const ENGINE_NAME: &'static str = "HitResult";
    const ENGINE_PATH: &'static str = "/Script/Engine.HitResult";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/Engine.HitResult".as_ptr();
}

/// 反射的 Unreal `FLatentActionInfo`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FLatentActionInfo {
    pub linkage: i32,
    pub uuid: i32,
    pub execution_function: FName,
    pub callback_target: UObj<marker::UObject>,
}

impl StructSync for FLatentActionInfo {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        *self = <Self as RurealValue>::read_property(object_id, &Path::new(property_name));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        <Self as RurealValue>::write_property(self, object_id, &Path::new(property_name));
    }
}

impl RurealValue for FLatentActionInfo {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            linkage: i32::read_property(object_id, &path.with_field("Linkage")),
            uuid: i32::read_property(object_id, &path.with_field("UUID")),
            execution_function: FName::read_property(
                object_id,
                &path.with_field("ExecutionFunction"),
            ),
            callback_target: UObj::<marker::UObject>::read_property(
                object_id,
                &path.with_field("CallbackTarget"),
            ),
        }
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.linkage.write_property(object_id, &path.with_field("Linkage"));
        self.uuid.write_property(object_id, &path.with_field("UUID"));
        self.execution_function.write_property(object_id, &path.with_field("ExecutionFunction"));
        self.callback_target.write_property(object_id, &path.with_field("CallbackTarget"));
    }
}

impl ScriptStructInfo for FLatentActionInfo {
    const ENGINE_NAME: &'static str = "LatentActionInfo";
    const ENGINE_PATH: &'static str = "/Script/Engine.LatentActionInfo";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/Engine.LatentActionInfo".as_ptr();
}

/// 引擎追踪通道类型。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ETraceTypeQuery(pub i32);

impl ETraceTypeQuery {
    /// 可见性通道。
    pub const VISIBILITY: Self = Self(0);
    /// 摄像机通道。
    pub const CAMERA: Self = Self(1);

    /// 由索引构造；索引必须在 `[0, 18]` 内。
    pub const fn new(index: i32) -> Self {
        Self(index)
    }

    /// 通道索引。
    pub const fn index(self) -> i32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_result_accessors() {
        let hit = FHitResult {
            blocking_hit: true,
            impact_point: FVector::new(1.0, 2.0, 3.0),
            ..FHitResult::default()
        };
        assert!(hit.is_blocking());
        assert_eq!(hit.impact_point(), FVector::new(1.0, 2.0, 3.0));
        assert_eq!(hit.normal(), FVector::ZERO);
        assert!(!hit.has_actor());
    }

    #[test]
    fn trace_type_defaults() {
        assert_eq!(ETraceTypeQuery::VISIBILITY.index(), 0);
        assert_eq!(ETraceTypeQuery::CAMERA.index(), 1);
        assert_eq!(ETraceTypeQuery::new(5).index(), 5);
    }
}
