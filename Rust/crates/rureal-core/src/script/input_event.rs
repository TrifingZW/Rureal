//! `FInputEvent`、`FKeyEvent` 与 `FMargin` 的反射包装。
//!
//! `FMargin` 与 `FKeyEvent` 的公开字段通过按名称同步；`FInputEvent` 的修饰键
//! 状态不是反射字段，因此只作为类型标记与 `FKeyEvent` 的基类身份使用。

use core::ffi::c_char;

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::key::FKey;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FInputEvent`。
///
/// 引擎未把修饰键状态暴露为反射字段；需要修饰键查询的脚本应使用
/// `FKeyEvent` 的按键与字符信息，或通过引擎扩展绑定读取。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct FInputEvent {
    marker: (),
}

impl ScriptStructInfo for FInputEvent {
    const ENGINE_NAME: &'static str = "InputEvent";
    const ENGINE_PATH: &'static str = "/Script/SlateCore.InputEvent";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/SlateCore.InputEvent".as_ptr();
}

/// 反射的 Unreal `FKeyEvent`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FKeyEvent {
    key: FKey,
    character_code: u32,
    key_code: u32,
}

impl FKeyEvent {
    /// 由按键、字符码与平台键码构造。
    pub fn new(key: FKey, character_code: u32, key_code: u32) -> Self {
        Self {
            key,
            character_code,
            key_code,
        }
    }

    /// 触发事件的按键。
    pub fn key(&self) -> &FKey {
        &self.key
    }

    /// Unicode 字符码；非字符按键为零。
    pub fn character_code(&self) -> u32 {
        self.character_code
    }

    /// 平台相关键码。
    pub fn key_code(&self) -> u32 {
        self.key_code
    }

    /// 是否有可用字符。
    pub fn is_character(&self) -> bool {
        self.character_code != 0
    }
}

impl StructSync for FKeyEvent {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.key = FKey::read_property(object_id, &path.with_field("Key"));
        self.character_code = u32::read_property(object_id, &path.with_field("CharacterCode"));
        self.key_code = u32::read_property(object_id, &path.with_field("KeyCode"));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.key.write_property(object_id, &path.with_field("Key"));
        self.character_code.write_property(object_id, &path.with_field("CharacterCode"));
        self.key_code.write_property(object_id, &path.with_field("KeyCode"));
    }
}

// Key, CharacterCode and KeyCode are native members, not reflected fields.
// Do not emit a whole-property node for this mirror.
impl RurealValue for FKeyEvent {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            key: FKey::read_property(object_id, &path.with_field("Key")),
            character_code: u32::read_property(object_id, &path.with_field("CharacterCode")),
            key_code: u32::read_property(object_id, &path.with_field("KeyCode")),
        }
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.key.write_property(object_id, &path.with_field("Key"));
        self.character_code.write_property(object_id, &path.with_field("CharacterCode"));
        self.key_code.write_property(object_id, &path.with_field("KeyCode"));
    }
}

impl ScriptStructInfo for FKeyEvent {
    const ENGINE_NAME: &'static str = "KeyEvent";
    const ENGINE_PATH: &'static str = "/Script/SlateCore.KeyEvent";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/SlateCore.KeyEvent".as_ptr();
}

/// 反射的 Unreal `FMargin`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FMargin {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl FMargin {
    /// 四边相同的边距。
    pub const fn uniform(value: f32) -> Self {
        Self {
            left: value,
            top: value,
            right: value,
            bottom: value,
        }
    }

    /// 水平与垂直边距。
    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self {
            left: horizontal,
            top: vertical,
            right: horizontal,
            bottom: vertical,
        }
    }

    /// 水平边距之和。
    pub const fn horizontal(self) -> f32 {
        self.left + self.right
    }

    /// 垂直边距之和。
    pub const fn vertical(self) -> f32 {
        self.top + self.bottom
    }
}

impl StructSync for FMargin {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.left = f32::read_property(object_id, &path.with_field("Left"));
        self.top = f32::read_property(object_id, &path.with_field("Top"));
        self.right = f32::read_property(object_id, &path.with_field("Right"));
        self.bottom = f32::read_property(object_id, &path.with_field("Bottom"));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.left.write_property(object_id, &path.with_field("Left"));
        self.top.write_property(object_id, &path.with_field("Top"));
        self.right.write_property(object_id, &path.with_field("Right"));
        self.bottom.write_property(object_id, &path.with_field("Bottom"));
    }
}

impl RurealValue for FMargin {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            left: f32::read_property(object_id, &path.with_field("Left")),
            top: f32::read_property(object_id, &path.with_field("Top")),
            right: f32::read_property(object_id, &path.with_field("Right")),
            bottom: f32::read_property(object_id, &path.with_field("Bottom")),
        }
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.left.write_property(object_id, &path.with_field("Left"));
        self.top.write_property(object_id, &path.with_field("Top"));
        self.right.write_property(object_id, &path.with_field("Right"));
        self.bottom.write_property(object_id, &path.with_field("Bottom"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("Left", |encoder| encoder.value(&self.left))
                && encoder.field("Top", |encoder| encoder.value(&self.top))
                && encoder.field("Right", |encoder| encoder.value(&self.right))
                && encoder.field("Bottom", |encoder| encoder.value(&self.bottom))
        })
    }
}

impl ScriptStructInfo for FMargin {
    const ENGINE_NAME: &'static str = "Margin";
    const ENGINE_PATH: &'static str = "/Script/SlateCore.Margin";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/SlateCore.Margin".as_ptr();
}

// SAFETY: repr(C) mirrors the four contiguous f32 fields in engine order.
unsafe impl ScriptStructBlittable for FMargin {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margin_helpers() {
        let margin = FMargin::uniform(4.0);
        assert_eq!(margin.horizontal(), 8.0);
        assert_eq!(margin.vertical(), 8.0);
        assert_eq!(FMargin::symmetric(2.0, 3.0).vertical(), 6.0);
    }

    #[test]
    fn key_event_accessors() {
        let event = FKeyEvent::new(FKey::new("A"), 97, 65);
        assert_eq!(event.key().as_str(), "A");
        assert_eq!(event.character_code(), 97);
        assert_eq!(event.key_code(), 65);
        assert!(event.is_character());
        assert!(!FKeyEvent::default().is_character());
    }

    #[test]
    fn layout_matches_engine_sizes() {
        assert_eq!(core::mem::size_of::<FMargin>(), 16);
        assert_eq!(core::mem::size_of::<FInputEvent>(), 0);
    }
}
