//! `FInputActionValue` 的反射包装。
//!
//! 增强输入把动作值统一表示为三维向量与值类型；本模块按字段名称同步，并提供
//! 布尔、一维、二维与三维视图。

use core::ffi::c_char;
use core::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use rureal_core::script::StructSync;
use rureal_core::script::dynamic;
use rureal_core::script::structure::ScriptStructInfo;
use rureal_core::script::value::{Path, RurealValue};
use rureal_sys as sys;

use crate::FVector;

/// 增强输入值的类型。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EInputActionValueType {
    /// 布尔按钮。
    #[default]
    Boolean = 0,
    /// 一维轴。
    Axis1D = 1,
    /// 二维轴。
    Axis2D = 2,
    /// 三维轴。
    Axis3D = 3,
}

impl rureal_core::script::types::ScriptTypeMeta for EInputActionValueType {
    const KIND: u32 = sys::SCRIPT_TYPE_ENUM;
    const PATH: &'static str = "/Script/EnhancedInput.EInputActionValueType";
    const PATH_PTR: *const c_char = c"/Script/EnhancedInput.EInputActionValueType".as_ptr();
}

impl EInputActionValueType {
    /// 由宿主返回的枚举值解析；未知值返回 `None`。
    pub const fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Boolean),
            1 => Some(Self::Axis1D),
            2 => Some(Self::Axis2D),
            3 => Some(Self::Axis3D),
            _ => None,
        }
    }

    /// 由底层字节解析；未知判别值返回 `None`。
    pub const fn try_from_raw(raw: u8) -> Option<Self> {
        Self::from_i32(raw as i32)
    }

    /// 底层判别值；与生成调用约定的 `raw()` 对齐。
    pub const fn raw(self) -> u8 {
        self as u8
    }
}

fn unknown_value_type(raw: i64) -> rureal_core::ScriptError {
    rureal_core::ScriptError::new(rureal_core::ScriptErrorCode::ConversionFailed)
        .with_context("unknown EInputActionValueType discriminant")
        .with_types("/Script/EnhancedInput.EInputActionValueType", raw.to_string())
}

impl rureal_core::script::types::__generated::Sealed for EInputActionValueType {}
impl rureal_core::script::types::__generated::ShapeProvider for EInputActionValueType {
    const SHAPE: rureal_core::script::types::ScriptShape =
        rureal_core::script::types::ScriptShape::enumeration(
            "/Script/EnhancedInput.EInputActionValueType",
            rureal_core::script::types::ScalarKind::Uint8,
            false,
        );
}

impl rureal_core::script::types::ScriptType for EInputActionValueType {
    const PATH: &'static str = "/Script/EnhancedInput.EInputActionValueType";
    type Ffi = EInputActionValueType;
}

// SAFETY: the handwritten enum is a `repr(u8)` closed set; slot writes delegate to `u8`
// and unknown discriminants are rejected instead of being coerced into a variant.
unsafe impl rureal_core::script::types::ScriptFfi for EInputActionValueType {
    fn ffi_type() -> rureal_core::script::types::FfiType {
        <u8 as rureal_core::script::types::ScriptFfi>::ffi_type()
    }

    fn encoded_size(&self) -> usize {
        <u8 as rureal_core::script::types::ScriptFfi>::encoded_size(&self.raw())
    }

    unsafe fn from_ptr(
        ptr: *const core::ffi::c_void,
        ctx: &rureal_core::script::types::CallContext,
    ) -> rureal_core::ScriptResult<Self> {
        let raw = unsafe { <u8 as rureal_core::script::types::ScriptFfi>::from_ptr(ptr, ctx)? };
        Self::try_from_raw(raw).ok_or_else(|| unknown_value_type(raw as i64))
    }

    unsafe fn into_ptr(
        self,
        ptr: *mut core::ffi::c_void,
        ctx: &rureal_core::script::types::CallContext,
    ) -> rureal_core::ScriptResult<()> {
        unsafe {
            <u8 as rureal_core::script::types::ScriptFfi>::into_ptr(self.raw(), ptr, ctx)
        }
    }

    unsafe fn clone_to_ptr(
        &self,
        ptr: *mut core::ffi::c_void,
        ctx: &rureal_core::script::types::CallContext,
    ) -> rureal_core::ScriptResult<()> {
        unsafe {
            <u8 as rureal_core::script::types::ScriptFfi>::clone_to_ptr(&self.raw(), ptr, ctx)
        }
    }
}

impl rureal_core::script::types::ToScript for EInputActionValueType {
    fn to_script(&self) -> rureal_core::ScriptResult<Self::Ffi> {
        Ok(*self)
    }
}

impl rureal_core::script::types::FromScript for EInputActionValueType {
    fn from_script(ffi: Self::Ffi) -> rureal_core::ScriptResult<Self> {
        Ok(ffi)
    }
}

impl rureal_core::script::types::ScriptArg for EInputActionValueType {
    type Repr<'a> = EInputActionValueType where Self: 'a;

    fn as_arg<'a>(&'a self) -> rureal_core::ScriptResult<Self::Repr<'a>> {
        Ok(*self)
    }
}

impl rureal_core::script::types::ScriptReturn for EInputActionValueType {
    fn into_return(self) -> rureal_core::ScriptResult<Self::Ffi> {
        Ok(self)
    }
}

impl rureal_core::script::types::ScriptFrameValue for EInputActionValueType {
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
        let value = Self::from_i32(raw as i32).ok_or_else(|| unknown_value_type(raw))?;
        <Self as rureal_core::script::types::FromScript>::from_script(value)
    }

    fn read_frame_return(
        call: &rureal_core::engine::CallBuffer,
        layout: &rureal_core::engine::FunctionLayout,
        shape: &rureal_core::script::types::ScriptShape,
    ) -> rureal_core::ScriptResult<Self> {
        let raw =
            rureal_core::script::types::read_enum_return_host_slot(call, layout, shape)?;
        let value = Self::from_i32(raw as i32).ok_or_else(|| unknown_value_type(raw))?;
        <Self as rureal_core::script::types::FromScript>::from_script(value)
    }

    fn to_frame_raw_value(
        &self,
        shape: &rureal_core::script::types::ScriptShape,
    ) -> rureal_core::ScriptResult<rureal_core::script::types::ScriptFrameRawValue> {
        rureal_core::script::types::enum_frame_raw_value(self.raw() as i64, shape)
    }
}

impl rureal_core::script::value::ScriptEnum for EInputActionValueType {
    fn from_i64(value: i64) -> Option<Self> {
        i32::try_from(value).ok().and_then(Self::from_i32)
    }

    fn as_i64(&self) -> i64 {
        self.raw() as i64
    }

    fn default_value() -> Self {
        Self::Boolean
    }
}

impl rureal_core::script::value::RurealValue for EInputActionValueType {
    const KIND: u32 = sys::SCRIPT_TYPE_ENUM;

    fn read_property(
        object_id: u64,
        path: &rureal_core::script::value::Path,
    ) -> Self {
        let bits = rureal_core::handle::get_element_bits_path(object_id, path, Self::KIND);
        Self::try_from_raw(bits as u8).unwrap_or_default()
    }

    fn try_read_property(
        object_id: u64,
        path: &rureal_core::script::value::Path,
    ) -> Option<Self> {
        let bits = rureal_core::handle::try_get_element_bits_path(object_id, path, Self::KIND)?;
        Self::try_from_raw(bits as u8)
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
            self.raw() as i64 as u64,
        );
    }

    fn encode_property_value(
        &self,
        encoder: &mut rureal_core::script::value::PropertyValueEncoder,
    ) -> bool {
        rureal_core::handle::encode_leaf_value(encoder, self)
    }
}

impl rureal_core::script::value::ToOwnedScriptValue for EInputActionValueType {
    fn to_owned_script_value(&self) -> rureal_core::script::value::OwnedScriptValue {
        rureal_core::script::value::OwnedScriptValue::number_bits(
            sys::SCRIPT_TYPE_ENUM,
            self.raw() as i64 as u64,
        )
    }
}

/// 反射的 Unreal `FInputActionValue`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FInputActionValue {
    pub value: FVector,
    pub value_type: EInputActionValueType,
}

impl FInputActionValue {
    /// 布尔值。
    pub const fn boolean(value: bool) -> Self {
        Self {
            value: FVector::new(
                if value {
                    1.0
                } else {
                    0.0
                },
                0.0,
                0.0,
            ),
            value_type: EInputActionValueType::Boolean,
        }
    }

    /// 一维轴值。
    pub const fn axis1d(value: f64) -> Self {
        Self {
            value: FVector::new(value, 0.0, 0.0),
            value_type: EInputActionValueType::Axis1D,
        }
    }

    /// 二维轴值。
    pub const fn axis2d(x: f64, y: f64) -> Self {
        Self {
            value: FVector::new(x, y, 0.0),
            value_type: EInputActionValueType::Axis2D,
        }
    }

    /// 三维轴值。
    pub const fn axis3d(x: f64, y: f64, z: f64) -> Self {
        Self {
            value: FVector::new(x, y, z),
            value_type: EInputActionValueType::Axis3D,
        }
    }

    /// 是否为布尔类型。
    pub const fn is_boolean(self) -> bool {
        matches!(self.value_type, EInputActionValueType::Boolean)
    }

    /// 布尔视图；非布尔类型按非零判断。
    pub fn as_bool(self) -> bool {
        self.value.x != 0.0
    }

    /// 一维视图。
    pub const fn as_axis1d(self) -> f64 {
        self.value.x
    }

    /// 二维视图。
    pub const fn as_axis2d(self) -> (f64, f64) {
        (self.value.x, self.value.y)
    }

    /// 三维视图。
    pub const fn as_axis3d(self) -> FVector {
        self.value
    }

    /// 值的模长。
    pub fn magnitude(self) -> f64 {
        self.value.length()
    }

    /// 值模长的平方。
    pub fn magnitude_squared(self) -> f64 {
        self.value.length_squared()
    }
}

impl Add for FInputActionValue {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            value: self.value + other.value,
            value_type: self.value_type,
        }
    }
}

impl Sub for FInputActionValue {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            value: self.value - other.value,
            value_type: self.value_type,
        }
    }
}

impl Mul<f64> for FInputActionValue {
    type Output = Self;

    fn mul(self, scale: f64) -> Self {
        Self {
            value: self.value * scale,
            value_type: self.value_type,
        }
    }
}

impl Div<f64> for FInputActionValue {
    type Output = Self;

    fn div(self, scale: f64) -> Self {
        Self {
            value: self.value / scale,
            value_type: self.value_type,
        }
    }
}

impl Neg for FInputActionValue {
    type Output = Self;

    fn neg(self) -> Self {
        Self {
            value: -self.value,
            value_type: self.value_type,
        }
    }
}

impl AddAssign for FInputActionValue {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl SubAssign for FInputActionValue {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl StructSync for FInputActionValue {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.value = FVector::new(
            dynamic::read_field(object_id, property_name, "Value.X"),
            dynamic::read_field(object_id, property_name, "Value.Y"),
            dynamic::read_field(object_id, property_name, "Value.Z"),
        );
        self.value_type = EInputActionValueType::from_i32(dynamic::read_field::<i32>(
            object_id,
            property_name,
            "ValueType",
        ))
        .unwrap_or_default();
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let next = (|| -> Option<Self> {
            let value = FVector::new(
                dynamic::try_read_field::<f64>(object_id, property_name, "Value.X")?,
                dynamic::try_read_field::<f64>(object_id, property_name, "Value.Y")?,
                dynamic::try_read_field::<f64>(object_id, property_name, "Value.Z")?,
            );
            let value_type = EInputActionValueType::from_i32(dynamic::try_read_field::<i32>(
                object_id,
                property_name,
                "ValueType",
            )?)?;
            Some(Self {
                value,
                value_type,
            })
        })();
        let Some(next) = next else {
            return false;
        };
        *self = next;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "Value.X", &self.value.x);
        dynamic::write_field(object_id, property_name, "Value.Y", &self.value.y);
        dynamic::write_field(object_id, property_name, "Value.Z", &self.value.z);
        let value_type = self.value_type as i32;
        dynamic::write_field(object_id, property_name, "ValueType", &value_type);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        let value_type = self.value_type as i32;
        dynamic::try_write_field(object_id, property_name, "Value.X", &self.value.x)
            && dynamic::try_write_field(object_id, property_name, "Value.Y", &self.value.y)
            && dynamic::try_write_field(object_id, property_name, "Value.Z", &self.value.z)
            && dynamic::try_write_field(object_id, property_name, "ValueType", &value_type)
    }
}

impl RurealValue for FInputActionValue {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            value: FVector::new(
                f64::read_property(object_id, &path.with_field("Value.X")),
                f64::read_property(object_id, &path.with_field("Value.Y")),
                f64::read_property(object_id, &path.with_field("Value.Z")),
            ),
            value_type: EInputActionValueType::from_i32(i32::read_property(
                object_id,
                &path.with_field("ValueType"),
            ))
            .unwrap_or_default(),
        }
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.value.x.write_property(object_id, &path.with_field("Value.X"));
        self.value.y.write_property(object_id, &path.with_field("Value.Y"));
        self.value.z.write_property(object_id, &path.with_field("Value.Z"));
        (self.value_type as i32).write_property(object_id, &path.with_field("ValueType"));
    }
}

impl rureal_core::script::types::ScriptTypeMeta for FInputActionValue {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;
    const PATH: &'static str = "/Script/EnhancedInput.InputActionValue";
    const PATH_PTR: *const c_char = c"/Script/EnhancedInput.InputActionValue".as_ptr();
}

impl ScriptStructInfo for FInputActionValue {
    const ENGINE_NAME: &'static str = "InputActionValue";
    const ENGINE_PATH: &'static str = "/Script/EnhancedInput.InputActionValue";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/EnhancedInput.InputActionValue".as_ptr();
}

// No raw-copy impl: ValueType has restricted discriminants and the struct has padding.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_input_action_value_sync_accepts_zero_and_propagates_failures() {
        crate::test_support::ensure_mock_host();
        let _ = crate::test_support::take_writes();
        let mut value = FInputActionValue::axis2d(9.0, 9.0);

        assert!(value.try_sync_from_host(1, "Input"));
        assert_eq!(value, FInputActionValue::boolean(false));
        assert_eq!(value.value, FVector::ZERO);
        assert!(value.is_boolean());

        assert!(value.try_sync_from_host(2, "Input"));
        assert_eq!(value, FInputActionValue::axis3d(1.0, 2.0, 3.0));

        let before = value;
        assert!(!value.try_sync_from_host(3, "Input"));
        assert_eq!(value, before);
        assert!(!value.try_sync_from_host(4, "Input"));
        assert_eq!(value, before, "partial read failure must not commit defaults");
        assert!(!value.try_sync_from_host(5, "Input"));
        assert_eq!(value, before, "invalid enum value must fail without default fallback");

        let _ = crate::test_support::take_writes();
        assert!(value.try_sync_to_host(2, "Input"));
        let writes = crate::test_support::take_writes();
        assert_eq!(writes.len(), 4);
        assert!(writes.iter().any(|write| write.field == "Value.Y" && write.number == 2.0));
        assert!(writes.iter().any(|write| write.field == "ValueType" && write.bits == 3));

        let _ = crate::test_support::take_writes();
        assert!(!value.try_sync_to_host(3, "Input"));
        assert_eq!(crate::test_support::take_writes().len(), 1);

        let _ = crate::test_support::take_writes();
        assert!(!value.try_sync_to_host(4, "Input"));
        let partial = crate::test_support::take_writes();
        assert_eq!(partial.len(), 4);
        let last = partial.last().expect("last write attempt");
        assert_eq!(last.field, "ValueType");
        assert_eq!(last.bits, 3, "rejected write must carry the real value");
    }

    #[test]
    fn constructors_match_types() {
        assert!(FInputActionValue::boolean(true).as_bool());
        assert_eq!(FInputActionValue::axis1d(2.0).as_axis1d(), 2.0);
        assert_eq!(FInputActionValue::axis2d(1.0, 2.0).as_axis2d(), (1.0, 2.0));
        assert_eq!(
            FInputActionValue::axis3d(1.0, 2.0, 3.0).as_axis3d(),
            FVector::new(1.0, 2.0, 3.0)
        );
        assert!(FInputActionValue::axis1d(1.0).value_type == EInputActionValueType::Axis1D);
    }

    #[test]
    fn magnitude_and_arithmetic() {
        let value = FInputActionValue::axis2d(3.0, 4.0);
        assert_eq!(value.magnitude(), 5.0);
        assert_eq!(value.magnitude_squared(), 25.0);
        assert_eq!((value + value).as_axis2d(), (6.0, 8.0));
        assert_eq!((value * 2.0).as_axis2d(), (6.0, 8.0));
    }

    #[test]
    fn enum_conversion_rejects_unknown_and_round_trips_known_values() {
        use rureal_core::script::value::ScriptEnum;

        assert_eq!(EInputActionValueType::from_i32(0), Some(EInputActionValueType::Boolean));
        assert_eq!(EInputActionValueType::from_i32(3), Some(EInputActionValueType::Axis3D));
        assert_eq!(EInputActionValueType::from_i32(-1), None);
        assert_eq!(EInputActionValueType::from_i32(4), None);
        assert_eq!(EInputActionValueType::try_from_raw(9), None);
        assert_eq!(EInputActionValueType::Axis2D.raw(), 2);

        assert_eq!(
            <EInputActionValueType as ScriptEnum>::from_i64(1),
            Some(EInputActionValueType::Axis1D)
        );
        assert_eq!(<EInputActionValueType as ScriptEnum>::from_i64(4), None);
        assert_eq!(<EInputActionValueType as ScriptEnum>::from_i64(i64::from(u8::MAX) + 1), None);
        assert_eq!(<EInputActionValueType as ScriptEnum>::from_i64(-1), None);
        assert_eq!(<EInputActionValueType as ScriptEnum>::as_i64(&EInputActionValueType::Axis3D), 3);
        assert_eq!(
            <EInputActionValueType as ScriptEnum>::default_value(),
            EInputActionValueType::Boolean
        );
    }

    #[test]
    fn layout_matches_engine_size() {
        assert_eq!(core::mem::size_of::<FInputActionValue>(), 32);
    }
}
