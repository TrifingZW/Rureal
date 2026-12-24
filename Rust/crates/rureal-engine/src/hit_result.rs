//! `FHitResult`、`FLatentActionInfo` 与 `ETraceTypeQuery` 的反射包装。
//!
//! 这些类型属于 Engine 模块；`FHitResult` 与 `FLatentActionInfo` 按字段名称同步，
//! 不依赖引擎结构体内存布局。

use core::ffi::c_char;

use rureal_core::script::StructSync;
use rureal_core::script::dynamic;
use rureal_core::script::name::FName;
use rureal_core::script::structure::ScriptStructInfo;
use rureal_core::script::value::{Path, RurealValue};
use rureal_core::{WeakObjectPtr, api::marker};
use rureal_sys as sys;

use crate::FVector;

/// 引擎物理材质的非拥有对象引用。
///
/// 该类型仅保存对象 id，不拥有对象，也不参与宿主引用计数；复制或丢弃不会
/// 保活或释放对象。
pub type UPhysicalMaterial = WeakObjectPtr<marker::UObject>;

/// 反射的 Unreal `FHitResult`。
///
/// 对象字段均为非拥有引用，反映宿主结构体的引用语义，不改变 UE GC 行为。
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
    /// 命中的 Actor；非拥有引用，不保活也不释放对象。
    pub actor: WeakObjectPtr<marker::AActor>,
    /// 命中的组件；非拥有引用，不保活也不释放对象。
    pub component: WeakObjectPtr<marker::USceneComponent>,
    /// 命中的物理材质；非拥有引用，不保活也不释放对象。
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

fn try_read_vector(object_id: u64, property_name: &str, prefix: &str) -> Option<FVector> {
    Some(FVector::new(
        dynamic::try_read_field::<f64>(object_id, property_name, &format!("{prefix}.X"))?,
        dynamic::try_read_field::<f64>(object_id, property_name, &format!("{prefix}.Y"))?,
        dynamic::try_read_field::<f64>(object_id, property_name, &format!("{prefix}.Z"))?,
    ))
}

fn try_write_vector(object_id: u64, property_name: &str, prefix: &str, value: FVector) -> bool {
    dynamic::try_write_field(object_id, property_name, &format!("{prefix}.X"), &value.x)
        && dynamic::try_write_field(object_id, property_name, &format!("{prefix}.Y"), &value.y)
        && dynamic::try_write_field(object_id, property_name, &format!("{prefix}.Z"), &value.z)
}

impl StructSync for FHitResult {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        *self = dynamic::read_property::<Self>(object_id, property_name);
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let next = (|| -> Option<Self> {
            Some(Self {
                blocking_hit: dynamic::try_read_field::<bool>(
                    object_id,
                    property_name,
                    "bBlockingHit",
                )?,
                start_penetrating: dynamic::try_read_field::<bool>(
                    object_id,
                    property_name,
                    "bStartPenetrating",
                )?,
                time: dynamic::try_read_field::<f32>(object_id, property_name, "Time")?,
                distance: dynamic::try_read_field::<f32>(object_id, property_name, "Distance")?,
                location: try_read_vector(object_id, property_name, "Location")?,
                impact_point: try_read_vector(object_id, property_name, "ImpactPoint")?,
                normal: try_read_vector(object_id, property_name, "Normal")?,
                impact_normal: try_read_vector(object_id, property_name, "ImpactNormal")?,
                bone_name: dynamic::try_read_field::<FName>(object_id, property_name, "BoneName")?,
                item: dynamic::try_read_field::<i32>(object_id, property_name, "Item")?,
                element_index: dynamic::try_read_field::<i32>(
                    object_id,
                    property_name,
                    "ElementIndex",
                )?,
                face_index: dynamic::try_read_field::<i32>(object_id, property_name, "FaceIndex")?,
                actor: dynamic::try_read_field::<WeakObjectPtr<marker::AActor>>(
                    object_id,
                    property_name,
                    "Actor",
                )?,
                component: dynamic::try_read_field::<WeakObjectPtr<marker::USceneComponent>>(
                    object_id,
                    property_name,
                    "Component",
                )?,
                physical_material: dynamic::try_read_field::<UPhysicalMaterial>(
                    object_id,
                    property_name,
                    "PhysMaterial",
                )?,
            })
        })();
        let Some(next) = next else {
            return false;
        };
        *self = next;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_property::<Self>(object_id, property_name, self);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field(object_id, property_name, "bBlockingHit", &self.blocking_hit)
            && dynamic::try_write_field(
                object_id,
                property_name,
                "bStartPenetrating",
                &self.start_penetrating,
            )
            && dynamic::try_write_field(object_id, property_name, "Time", &self.time)
            && dynamic::try_write_field(object_id, property_name, "Distance", &self.distance)
            && try_write_vector(object_id, property_name, "Location", self.location)
            && try_write_vector(object_id, property_name, "ImpactPoint", self.impact_point)
            && try_write_vector(object_id, property_name, "Normal", self.normal)
            && try_write_vector(object_id, property_name, "ImpactNormal", self.impact_normal)
            && dynamic::try_write_field(object_id, property_name, "BoneName", &self.bone_name)
            && dynamic::try_write_field(object_id, property_name, "Item", &self.item)
            && dynamic::try_write_field(
                object_id,
                property_name,
                "ElementIndex",
                &self.element_index,
            )
            && dynamic::try_write_field(object_id, property_name, "FaceIndex", &self.face_index)
            && dynamic::try_write_field(object_id, property_name, "Actor", &self.actor)
            && dynamic::try_write_field(object_id, property_name, "Component", &self.component)
            && dynamic::try_write_field(
                object_id,
                property_name,
                "PhysMaterial",
                &self.physical_material,
            )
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
            actor: WeakObjectPtr::<marker::AActor>::read_property(
                object_id,
                &path.with_field("Actor"),
            ),
            component: WeakObjectPtr::<marker::USceneComponent>::read_property(
                object_id,
                &path.with_field("Component"),
            ),
            physical_material: WeakObjectPtr::<marker::UObject>::read_property(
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

impl rureal_core::script::types::ScriptTypeMeta for FHitResult {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;
    const PATH: &'static str = "/Script/Engine.HitResult";
    const PATH_PTR: *const c_char = c"/Script/Engine.HitResult".as_ptr();
}

/// 反射的 Unreal `FLatentActionInfo`。
///
/// 对象字段为非拥有引用，不改变 UE GC 行为。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FLatentActionInfo {
    pub linkage: i32,
    pub uuid: i32,
    pub execution_function: FName,
    /// 回调目标对象；非拥有引用，不保活也不释放对象。
    pub callback_target: WeakObjectPtr<marker::UObject>,
}

impl StructSync for FLatentActionInfo {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        *self = dynamic::read_property::<Self>(object_id, property_name);
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let next = (|| -> Option<Self> {
            Some(Self {
                linkage: dynamic::try_read_field::<i32>(object_id, property_name, "Linkage")?,
                uuid: dynamic::try_read_field::<i32>(object_id, property_name, "UUID")?,
                execution_function: dynamic::try_read_field::<FName>(
                    object_id,
                    property_name,
                    "ExecutionFunction",
                )?,
                callback_target: dynamic::try_read_field::<WeakObjectPtr<marker::UObject>>(
                    object_id,
                    property_name,
                    "CallbackTarget",
                )?,
            })
        })();
        let Some(next) = next else {
            return false;
        };
        *self = next;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_property::<Self>(object_id, property_name, self);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field(object_id, property_name, "Linkage", &self.linkage)
            && dynamic::try_write_field(object_id, property_name, "UUID", &self.uuid)
            && dynamic::try_write_field(
                object_id,
                property_name,
                "ExecutionFunction",
                &self.execution_function,
            )
            && dynamic::try_write_field(
                object_id,
                property_name,
                "CallbackTarget",
                &self.callback_target,
            )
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
            callback_target: WeakObjectPtr::<marker::UObject>::read_property(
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

impl rureal_core::script::types::ScriptTypeMeta for FLatentActionInfo {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;
    const PATH: &'static str = "/Script/Engine.LatentActionInfo";
    const PATH_PTR: *const c_char = c"/Script/Engine.LatentActionInfo".as_ptr();
}

/// 引擎追踪通道类型。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ETraceTypeQuery(pub i32);

impl rureal_core::script::types::ScriptTypeMeta for ETraceTypeQuery {
    const KIND: u32 = sys::SCRIPT_TYPE_ENUM;
    const PATH: &'static str = "/Script/Engine.ETraceTypeQuery";
    const PATH_PTR: *const c_char = c"/Script/Engine.ETraceTypeQuery".as_ptr();
}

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

    /// 与生成枚举调用约定兼容的原始值构造；保持开放值往返。
    pub const fn from_raw(raw: i32) -> Self {
        Self(raw)
    }

    /// 与生成枚举调用约定兼容的原始值读取。
    pub const fn raw(self) -> i32 {
        self.0
    }
}

impl rureal_core::script::types::__generated::Sealed for ETraceTypeQuery {}
impl rureal_core::script::types::__generated::ShapeProvider for ETraceTypeQuery {
    const SHAPE: rureal_core::script::types::ScriptShape =
        rureal_core::script::types::ScriptShape::enumeration(
            "/Script/Engine.ETraceTypeQuery",
            rureal_core::script::types::ScalarKind::Int32,
            false,
        );
}

impl rureal_core::script::types::ScriptType for ETraceTypeQuery {
    const PATH: &'static str = "/Script/Engine.ETraceTypeQuery";
    type Ffi = ETraceTypeQuery;
}

// SAFETY: the handwritten wrapper is `#[repr(transparent)]` over the reflected `i32`
// and delegates slot writes to `i32`; open values round-trip unchanged.
unsafe impl rureal_core::script::types::ScriptFfi for ETraceTypeQuery {
    fn ffi_type() -> rureal_core::script::types::FfiType {
        <i32 as rureal_core::script::types::ScriptFfi>::ffi_type()
    }

    fn encoded_size(&self) -> usize {
        <i32 as rureal_core::script::types::ScriptFfi>::encoded_size(&self.0)
    }

    unsafe fn from_ptr(
        ptr: *const core::ffi::c_void,
        ctx: &rureal_core::script::types::CallContext,
    ) -> rureal_core::ScriptResult<Self> {
        let raw = unsafe { <i32 as rureal_core::script::types::ScriptFfi>::from_ptr(ptr, ctx)? };
        Ok(Self::from_raw(raw))
    }

    unsafe fn into_ptr(
        self,
        ptr: *mut core::ffi::c_void,
        ctx: &rureal_core::script::types::CallContext,
    ) -> rureal_core::ScriptResult<()> {
        unsafe { <i32 as rureal_core::script::types::ScriptFfi>::into_ptr(self.0, ptr, ctx) }
    }

    unsafe fn clone_to_ptr(
        &self,
        ptr: *mut core::ffi::c_void,
        ctx: &rureal_core::script::types::CallContext,
    ) -> rureal_core::ScriptResult<()> {
        unsafe { <i32 as rureal_core::script::types::ScriptFfi>::clone_to_ptr(&self.0, ptr, ctx) }
    }
}

impl rureal_core::script::types::ToScript for ETraceTypeQuery {
    fn to_script(&self) -> rureal_core::ScriptResult<Self::Ffi> {
        Ok(*self)
    }
}

impl rureal_core::script::types::FromScript for ETraceTypeQuery {
    fn from_script(ffi: Self::Ffi) -> rureal_core::ScriptResult<Self> {
        Ok(ffi)
    }
}

impl rureal_core::script::types::ScriptArg for ETraceTypeQuery {
    type Repr<'a> = ETraceTypeQuery where Self: 'a;

    fn as_arg<'a>(&'a self) -> rureal_core::ScriptResult<Self::Repr<'a>> {
        Ok(*self)
    }
}

impl rureal_core::script::types::ScriptReturn for ETraceTypeQuery {
    fn into_return(self) -> rureal_core::ScriptResult<Self::Ffi> {
        Ok(self)
    }
}

impl rureal_core::script::types::ScriptFrameValue for ETraceTypeQuery {
    fn check_frame_shape(
        shape: &rureal_core::script::types::ScriptShape,
    ) -> rureal_core::ScriptResult<()> {
        rureal_core::script::types::expect_enum_shape::<Self>(shape)
    }

    fn write_frame_arg(
        &self,
        call: &mut rureal_core::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &rureal_core::script::types::ScriptShape,
        _direction: u8,
    ) -> rureal_core::ScriptResult<()> {
        let ffi = <Self as rureal_core::script::types::ScriptArg>::as_arg(self)?;
        rureal_core::script::types::validate_ffi_shape(&ffi, shape)?;
        rureal_core::script::types::write_enum_host_slot(call, offset, ffi.raw() as i64, shape)
    }

    fn read_frame_out(
        call: &rureal_core::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &rureal_core::script::types::ScriptShape,
    ) -> rureal_core::ScriptResult<Self> {
        let raw = rureal_core::script::types::read_enum_host_slot(call, offset, shape)?;
        <Self as rureal_core::script::types::FromScript>::from_script(Self::from_raw(raw as i32))
    }

    fn read_frame_return(
        call: &rureal_core::engine::CallBuffer,
        layout: &rureal_core::engine::FunctionLayout,
        shape: &rureal_core::script::types::ScriptShape,
    ) -> rureal_core::ScriptResult<Self> {
        let raw =
            rureal_core::script::types::read_enum_return_host_slot(call, layout, shape)?;
        <Self as rureal_core::script::types::FromScript>::from_script(Self::from_raw(raw as i32))
    }

    fn to_frame_raw_value(
        &self,
        shape: &rureal_core::script::types::ScriptShape,
    ) -> rureal_core::ScriptResult<rureal_core::script::types::ScriptFrameRawValue> {
        rureal_core::script::types::enum_frame_raw_value(self.raw() as i64, shape)
    }
}

impl rureal_core::script::value::ScriptEnum for ETraceTypeQuery {
    fn from_i64(value: i64) -> Option<Self> {
        i32::try_from(value).ok().map(Self::from_raw)
    }

    fn as_i64(&self) -> i64 {
        i64::from(self.0)
    }

    fn default_value() -> Self {
        Self(0)
    }
}

impl rureal_core::script::value::RurealValue for ETraceTypeQuery {
    const KIND: u32 = sys::SCRIPT_TYPE_ENUM;

    fn read_property(
        object_id: u64,
        path: &rureal_core::script::value::Path,
    ) -> Self {
        let bits = rureal_core::handle::get_element_bits_path(object_id, path, Self::KIND);
        Self::from_raw(bits as i32)
    }

    fn try_read_property(
        object_id: u64,
        path: &rureal_core::script::value::Path,
    ) -> Option<Self> {
        let bits = rureal_core::handle::try_get_element_bits_path(object_id, path, Self::KIND)?;
        Some(Self::from_raw(bits as i32))
    }

    fn write_property(
        &self,
        object_id: u64,
        path: &rureal_core::script::value::Path,
    ) {
        let _ = rureal_core::handle::set_element_bits_path(
            object_id,
            path,
            Self::KIND,
            self.0 as i64 as u64,
        );
    }

    fn encode_property_value(
        &self,
        encoder: &mut rureal_core::script::value::PropertyValueEncoder,
    ) -> bool {
        rureal_core::handle::encode_leaf_value(encoder, self)
    }
}

impl rureal_core::script::value::ToOwnedScriptValue for ETraceTypeQuery {
    fn to_owned_script_value(&self) -> rureal_core::script::value::OwnedScriptValue {
        rureal_core::script::value::OwnedScriptValue::number_bits(
            sys::SCRIPT_TYPE_ENUM,
            self.0 as i64 as u64,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_hit_result_sync_accepts_zero_and_propagates_failures() {
        crate::test_support::ensure_mock_host();
        let _ = crate::test_support::take_writes();
        let mut hit = FHitResult {
            blocking_hit: true,
            start_penetrating: true,
            time: 9.0,
            distance: 9.0,
            location: FVector::ONE,
            bone_name: FName::new("Old"),
            item: 9,
            actor: WeakObjectPtr::from_id(9),
            ..FHitResult::default()
        };

        assert!(hit.try_sync_from_host(1, "Hit"));
        assert_eq!(hit, FHitResult::default());

        assert!(hit.try_sync_from_host(2, "Hit"));
        assert!(hit.blocking_hit);
        assert!(hit.start_penetrating);
        assert_eq!(hit.time, 1.5);
        assert_eq!(hit.distance, 2.5);
        assert_eq!(hit.location, FVector::new(1.0, 2.0, 3.0));
        assert_eq!(hit.impact_point, FVector::new(1.0, 2.0, 3.0));
        assert_eq!(hit.normal, FVector::new(1.0, 2.0, 3.0));
        assert_eq!(hit.impact_normal, FVector::new(1.0, 2.0, 3.0));
        assert_eq!(hit.bone_name, FName::new("Bone"));
        assert_eq!(hit.item, 11);
        assert_eq!(hit.element_index, 12);
        assert_eq!(hit.face_index, 13);
        assert_eq!(hit.actor.id(), 101);
        assert_eq!(hit.component.id(), 202);
        assert_eq!(hit.physical_material.id(), 303);

        let before = hit.clone();
        assert!(!hit.try_sync_from_host(3, "Hit"));
        assert_eq!(hit, before);

        assert!(!hit.try_sync_from_host(4, "Hit"));
        assert_eq!(hit, before, "partial read failure must not commit defaults");
    }

    #[test]
    fn checked_hit_result_write_propagates_host_rejection() {
        crate::test_support::ensure_mock_host();
        let _ = crate::test_support::take_writes();
        let mut hit = FHitResult::default();
        assert!(hit.try_sync_from_host(2, "Hit"));
        let _ = crate::test_support::take_writes();

        assert!(hit.try_sync_to_host(2, "Hit"));
        let writes = crate::test_support::take_writes();
        assert_eq!(writes.len(), 23);
        assert!(writes.iter().any(|write| write.field == "Location.X" && write.number == 1.0));
        assert!(
            writes
                .iter()
                .any(|write| write.field == "BoneName" && write.kind == sys::SCRIPT_TYPE_NAME)
        );
        assert!(writes.iter().any(|write| write.field == "Actor" && write.object == 101));

        let _ = crate::test_support::take_writes();
        assert!(!hit.try_sync_to_host(3, "Hit"));
        let rejected = crate::test_support::take_writes();
        assert_eq!(rejected.len(), 1, "write failure must stop further fields");
        assert_eq!(rejected[0].field, "bBlockingHit");

        let _ = crate::test_support::take_writes();
        assert!(!hit.try_sync_to_host(4, "Hit"));
        let partial = crate::test_support::take_writes();
        assert_eq!(partial.len(), 23);
        let last = partial.last().expect("last write attempt");
        assert_eq!(last.field, "PhysMaterial");
        assert_eq!(last.object, 303, "rejected write must carry the real value");
    }

    #[test]
    fn checked_latent_action_info_sync_accepts_zero_and_propagates_failures() {
        crate::test_support::ensure_mock_host();
        let _ = crate::test_support::take_writes();
        let mut info = FLatentActionInfo {
            linkage: 9,
            uuid: 9,
            execution_function: FName::new("Old"),
            callback_target: WeakObjectPtr::from_id(9),
        };

        assert!(info.try_sync_from_host(1, "Info"));
        assert_eq!(info, FLatentActionInfo::default());
        assert!(info.try_sync_from_host(2, "Info"));
        assert_eq!(info.linkage, 21);
        assert_eq!(info.uuid, 22);
        assert_eq!(info.execution_function, FName::new("Exec"));
        assert_eq!(info.callback_target.id(), 404);

        let before = info.clone();
        assert!(!info.try_sync_from_host(3, "Info"));
        assert_eq!(info, before);
        assert!(!info.try_sync_from_host(4, "Info"));
        assert_eq!(info, before, "partial read failure must not commit defaults");

        let _ = crate::test_support::take_writes();
        assert!(info.try_sync_to_host(2, "Info"));
        let writes = crate::test_support::take_writes();
        assert_eq!(writes.len(), 4);
        assert!(writes.iter().any(|write| write.field == "Linkage" && write.bits == 21));
        assert!(writes.iter().any(|write| write.field == "CallbackTarget" && write.object == 404));

        let _ = crate::test_support::take_writes();
        assert!(!info.try_sync_to_host(3, "Info"));
        assert_eq!(crate::test_support::take_writes().len(), 1);

        let _ = crate::test_support::take_writes();
        assert!(!info.try_sync_to_host(4, "Info"));
        let partial = crate::test_support::take_writes();
        assert_eq!(partial.len(), 4);
        let last = partial.last().expect("last write attempt");
        assert_eq!(last.field, "CallbackTarget");
        assert_eq!(last.object, 404, "rejected write must carry the real value");
    }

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

    #[test]
    fn trace_type_raw_round_trips_open_values() {
        use rureal_core::script::value::ScriptEnum;

        assert_eq!(ETraceTypeQuery::from_raw(7), ETraceTypeQuery::new(7));
        assert_eq!(ETraceTypeQuery::from_raw(-3).raw(), -3);
        assert_eq!(ETraceTypeQuery::from_raw(i32::MAX).index(), i32::MAX);
        assert_eq!(
            <ETraceTypeQuery as ScriptEnum>::from_i64(19),
            Some(ETraceTypeQuery::new(19))
        );
        assert_eq!(<ETraceTypeQuery as ScriptEnum>::from_i64(i64::MAX), None);
        assert_eq!(<ETraceTypeQuery as ScriptEnum>::as_i64(&ETraceTypeQuery::CAMERA), 1);
    }

    #[test]
    fn hit_result_object_fields_default_to_non_owning_empty_references() {
        let hit = FHitResult::default();
        assert_eq!(hit.actor, WeakObjectPtr::<marker::AActor>::none());
        assert_eq!(hit.component, WeakObjectPtr::<marker::USceneComponent>::none());
        assert_eq!(hit.physical_material, WeakObjectPtr::<marker::UObject>::none());
        assert_eq!(hit.actor.id(), 0);
        assert_eq!(hit.component.id(), 0);
        assert_eq!(hit.physical_material.id(), 0);
        assert!(!hit.has_actor());
        assert!(!hit.actor.is_valid());
        assert!(!hit.component.is_valid());
        assert!(!hit.physical_material.is_valid());

        let copied = hit.clone();
        assert_eq!(copied, hit);
        drop(copied);
    }

    #[test]
    fn non_owning_object_fields_survive_copy_and_drop_without_a_host() {
        let hit = FHitResult {
            actor: WeakObjectPtr::from_id(17),
            component: WeakObjectPtr::from_id(23),
            physical_material: WeakObjectPtr::from_id(31),
            ..FHitResult::default()
        };
        let copied = hit.clone();
        assert_eq!(copied.actor.id(), 17);
        assert_eq!(copied.component.id(), 23);
        assert_eq!(copied.physical_material.id(), 31);
        assert!(!copied.has_actor());

        let field = hit.actor;
        drop(hit);
        assert_eq!(field.id(), 17);
        assert_eq!(copied.actor.id(), 17);

        let info = FLatentActionInfo {
            callback_target: WeakObjectPtr::from_id(41),
            ..FLatentActionInfo::default()
        };
        let info_copy = info.clone();
        assert_eq!(info_copy.callback_target.id(), 41);
        assert_eq!(FLatentActionInfo::default().callback_target.id(), 0);
        assert!(!info_copy.callback_target.is_valid());
    }

    #[test]
    fn value_sync_keeps_object_fields_non_owning_without_bindings() {
        let read = <FHitResult as RurealValue>::read_property(0, &Path::new("Hit"));
        assert_eq!(read.actor.id(), 0);
        assert_eq!(read.component.id(), 0);
        assert_eq!(read.physical_material.id(), 0);

        let hit = FHitResult {
            actor: WeakObjectPtr::from_id(17),
            ..FHitResult::default()
        };
        <FHitResult as RurealValue>::write_property(&hit, 0, &Path::new("Hit"));
        assert_eq!(hit.actor.id(), 17);

        let info = <FLatentActionInfo as RurealValue>::read_property(0, &Path::new("Info"));
        assert_eq!(info.callback_target.id(), 0);
        <FLatentActionInfo as RurealValue>::write_property(&info, 0, &Path::new("Info"));
    }
}
