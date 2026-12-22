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
    fn layout_matches_engine_size() {
        assert_eq!(core::mem::size_of::<FInputActionValue>(), 32);
    }
}
