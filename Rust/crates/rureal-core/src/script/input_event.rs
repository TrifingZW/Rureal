//! `FInputEvent`、`FKeyEvent` 与 `FMargin` 的反射包装。
//!
//! `FMargin` 与 `FKeyEvent` 的公开字段通过按名称同步；`FInputEvent` 的修饰键
//! 状态不是反射字段，因此只作为类型标记与 `FKeyEvent` 的基类身份使用。

use core::ffi::c_char;

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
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
        self.key = dynamic::read_field(object_id, property_name, "Key");
        self.character_code = dynamic::read_field(object_id, property_name, "CharacterCode");
        self.key_code = dynamic::read_field(object_id, property_name, "KeyCode");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(key) = dynamic::try_read_field::<FKey>(object_id, property_name, "Key") else {
            return false;
        };
        let Some(character_code) =
            dynamic::try_read_field::<u32>(object_id, property_name, "CharacterCode")
        else {
            return false;
        };
        let Some(key_code) = dynamic::try_read_field::<u32>(object_id, property_name, "KeyCode")
        else {
            return false;
        };
        self.key = key;
        self.character_code = character_code;
        self.key_code = key_code;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "Key", &self.key);
        dynamic::write_field(object_id, property_name, "CharacterCode", &self.character_code);
        dynamic::write_field(object_id, property_name, "KeyCode", &self.key_code);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_string(
            object_id,
            property_name,
            "Key.KeyName",
            sys::SCRIPT_TYPE_NAME,
            self.key.as_str(),
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "CharacterCode",
            sys::SCRIPT_TYPE_UINT32,
            u64::from(self.character_code),
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "KeyCode",
            sys::SCRIPT_TYPE_UINT32,
            u64::from(self.key_code),
        )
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

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self::new(
            FKey::try_read_property(object_id, &path.with_field("Key"))?,
            u32::try_read_property(object_id, &path.with_field("CharacterCode"))?,
            u32::try_read_property(object_id, &path.with_field("KeyCode"))?,
        ))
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
        self.left = dynamic::read_field(object_id, property_name, "Left");
        self.top = dynamic::read_field(object_id, property_name, "Top");
        self.right = dynamic::read_field(object_id, property_name, "Right");
        self.bottom = dynamic::read_field(object_id, property_name, "Bottom");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(left) = dynamic::try_read_field::<f32>(object_id, property_name, "Left") else {
            return false;
        };
        let Some(top) = dynamic::try_read_field::<f32>(object_id, property_name, "Top") else {
            return false;
        };
        let Some(right) = dynamic::try_read_field::<f32>(object_id, property_name, "Right") else {
            return false;
        };
        let Some(bottom) = dynamic::try_read_field::<f32>(object_id, property_name, "Bottom")
        else {
            return false;
        };
        self.left = left;
        self.top = top;
        self.right = right;
        self.bottom = bottom;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "Left", &self.left);
        dynamic::write_field(object_id, property_name, "Top", &self.top);
        dynamic::write_field(object_id, property_name, "Right", &self.right);
        dynamic::write_field(object_id, property_name, "Bottom", &self.bottom);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_number(
            object_id,
            property_name,
            "Left",
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(self.left),
        ) && dynamic::try_write_field_number(
            object_id,
            property_name,
            "Top",
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(self.top),
        ) && dynamic::try_write_field_number(
            object_id,
            property_name,
            "Right",
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(self.right),
        ) && dynamic::try_write_field_number(
            object_id,
            property_name,
            "Bottom",
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(self.bottom),
        )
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

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self {
            left: f32::try_read_property(object_id, &path.with_field("Left"))?,
            top: f32::try_read_property(object_id, &path.with_field("Top"))?,
            right: f32::try_read_property(object_id, &path.with_field("Right"))?,
            bottom: f32::try_read_property(object_id, &path.with_field("Bottom"))?,
        })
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
        if out.is_null() || path.is_null() {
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
            if mode == sys::VALUE_MODE_TEXT as u32 {
                if kind != sys::SCRIPT_TYPE_NAME || field != "Key.KeyName" {
                    return false;
                }
                let text: &[u8] = match object_id {
                    1 => b"",
                    2 => b"A",
                    _ => return false,
                };
                let out = &mut *out;
                if !out.out_text.is_null() {
                    if out.capacity <= text.len() as i32 {
                        return false;
                    }
                    core::ptr::copy_nonoverlapping(
                        text.as_ptr(),
                        out.out_text.cast::<u8>(),
                        text.len(),
                    );
                }
                out.text_length = text.len() as i32;
                return true;
            }
            if mode == sys::VALUE_MODE_BITS as u32 {
                if kind != sys::SCRIPT_TYPE_UINT32 {
                    return false;
                }
                let value = match (object_id, field) {
                    (1, "CharacterCode" | "KeyCode") => 0,
                    (2, "CharacterCode") => 97,
                    (2, "KeyCode") => 65,
                    _ => return false,
                };
                (*out).bits = value;
                return true;
            }
            if mode == sys::VALUE_MODE_NUMBER as u32 {
                if kind != sys::SCRIPT_TYPE_FLOAT {
                    return false;
                }
                let value = match (object_id, field) {
                    (1, "Left" | "Top" | "Right" | "Bottom") => 0.0,
                    (2, "Left") => 1.0,
                    (2, "Top") => 2.0,
                    (2, "Right") => 3.0,
                    (2, "Bottom") => 4.0,
                    _ => return false,
                };
                (*out).number = value;
                return true;
            }
        }
        false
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
        if object_id != 2 || path.is_null() || payload.is_null() {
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
            match (field, kind, mode) {
                ("Key.KeyName", sys::SCRIPT_TYPE_NAME, mode)
                    if mode == sys::VALUE_MODE_TEXT as u32 =>
                {
                    !(*payload).text.is_null()
                }
                ("CharacterCode" | "KeyCode", sys::SCRIPT_TYPE_UINT32, mode)
                    if mode == sys::VALUE_MODE_BITS as u32 =>
                {
                    true
                }
                ("Left" | "Top" | "Right" | "Bottom", sys::SCRIPT_TYPE_FLOAT, mode)
                    if mode == sys::VALUE_MODE_NUMBER as u32 =>
                {
                    true
                }
                _ => false,
            }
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
            let path = Path::new("Value");
            assert_eq!(FKeyEvent::try_read_property(1, &path), Some(FKeyEvent::default()));
            assert_eq!(
                FKeyEvent::try_read_property(2, &path),
                Some(FKeyEvent::new(FKey::new("A"), 97, 65))
            );
            assert_eq!(FKeyEvent::try_read_property(3, &path), None);
            assert_eq!(FKeyEvent::read_property(3, &path), FKeyEvent::default());

            assert_eq!(FMargin::try_read_property(1, &path), Some(FMargin::default()));
            assert_eq!(
                FMargin::try_read_property(2, &path),
                Some(FMargin {
                    left: 1.0,
                    top: 2.0,
                    right: 3.0,
                    bottom: 4.0,
                })
            );
            assert_eq!(FMargin::try_read_property(3, &path), None);
            assert_eq!(FMargin::read_property(3, &path), FMargin::default());
        });
    }

    #[test]
    fn checked_sync_accepts_zero_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut event = FKeyEvent::new(FKey::new("Old"), 1, 2);
            assert!(event.try_sync_from_host(1, "Event"));
            assert_eq!(event, FKeyEvent::default());
            assert!(event.try_sync_from_host(2, "Event"));
            assert_eq!(event, FKeyEvent::new(FKey::new("A"), 97, 65));
            assert!(!event.try_sync_from_host(3, "Event"));
            assert_eq!(event, FKeyEvent::new(FKey::new("A"), 97, 65));
            assert!(event.try_sync_to_host(2, "Event"));
            assert!(!event.try_sync_to_host(3, "Event"));

            let mut margin = FMargin::uniform(9.0);
            assert!(margin.try_sync_from_host(1, "Margin"));
            assert_eq!(margin, FMargin::default());
            assert!(margin.try_sync_from_host(2, "Margin"));
            assert_eq!(
                margin,
                FMargin {
                    left: 1.0,
                    top: 2.0,
                    right: 3.0,
                    bottom: 4.0,
                }
            );
            assert!(!margin.try_sync_from_host(3, "Margin"));
            assert_eq!(margin.top, 2.0);
            assert!(margin.try_sync_to_host(2, "Margin"));
            assert!(!margin.try_sync_to_host(3, "Margin"));
        });
    }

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
