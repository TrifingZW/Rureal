//! FKey 的原生结构体包装。
//!
//! `FKey` 的引擎布局是单个 `KeyName` 字段；本类型通过按名称的结构体
//! 字段同步访问它，因此不依赖引擎结构体的 Rust 内存布局。

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::name::FName;
use crate::script::structure;
use crate::script::value::{Path, RurealValue};

/// 反射的 Unreal `FKey`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FKey {
    key_name: FName,
}

impl FKey {
    /// 从按键名称创建值。
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            key_name: FName::new(name),
        }
    }

    /// 从引擎名称创建值。
    pub fn from_name(name: FName) -> Self {
        Self {
            key_name: name,
        }
    }

    /// 按键名称。
    pub fn key_name(&self) -> &FName {
        &self.key_name
    }

    /// 引擎名称视图。
    pub fn name(&self) -> &FName {
        &self.key_name
    }

    /// 按键名称的 UTF-8 视图。
    pub fn as_str(&self) -> &str {
        self.key_name.as_str()
    }

    /// 按键是否为空。
    pub fn is_empty(&self) -> bool {
        self.key_name.is_none()
    }

    /// 按键是否非空。
    pub fn is_valid(&self) -> bool {
        !self.is_empty()
    }

    /// 是否为按钮轴，例如 `MouseX_Axis`。
    pub fn is_button_axis(&self) -> bool {
        self.as_str().ends_with("_Axis")
    }

    /// 是否为手柄按钮。
    pub fn is_gamepad_button(&self) -> bool {
        self.as_str().starts_with("Gamepad_") && !self.is_button_axis()
    }

    /// 是否为手柄轴。
    pub fn is_gamepad_axis(&self) -> bool {
        self.as_str().starts_with("Gamepad_") && self.as_str().ends_with("_Axis")
    }

    /// 是否为鼠标按键，覆盖 `LeftMouseButton`、`MouseX` 与 `Mouse2D` 等名称。
    pub fn is_mouse_button(&self) -> bool {
        self.as_str().contains("Mouse")
    }

    /// 是否为一维轴。
    pub fn is_axis1d(&self) -> bool {
        self.as_str().ends_with("_Axis1D")
    }

    /// 是否为二维轴。
    pub fn is_axis2d(&self) -> bool {
        self.as_str().ends_with("_Axis2D")
    }

    /// 是否为三维轴。
    pub fn is_axis3d(&self) -> bool {
        self.as_str().ends_with("_Axis3D")
    }

    /// 是否为修饰键。
    pub fn is_modifier_key(&self) -> bool {
        matches!(
            self.as_str(),
            "LeftShift"
                | "RightShift"
                | "LeftControl"
                | "RightControl"
                | "LeftAlt"
                | "RightAlt"
                | "LeftCommand"
                | "RightCommand"
                | "CapsLock"
        )
    }
}

impl From<&str> for FKey {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for FKey {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<FKey> for String {
    fn from(value: FKey) -> Self {
        value.key_name.into_string()
    }
}

impl core::fmt::Display for FKey {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.key_name.as_str())
    }
}

impl AsRef<str> for FKey {
    fn as_ref(&self) -> &str {
        self.key_name.as_str()
    }
}

impl core::ops::Deref for FKey {
    type Target = str;

    fn deref(&self) -> &str {
        self.key_name.as_str()
    }
}

impl core::fmt::Debug for FKey {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_tuple("FKey").field(&self.key_name).finish()
    }
}

impl StructSync for FKey {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.key_name = FName::new(structure::get_name(object_id, property_name, "KeyName"));
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(key_name) = dynamic::try_read_field::<FName>(object_id, property_name, "KeyName")
        else {
            return false;
        };
        self.key_name = key_name;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let _ = structure::set_name(object_id, property_name, "KeyName", self.key_name.as_str());
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_string(
            object_id,
            property_name,
            "KeyName",
            sys::SCRIPT_TYPE_NAME,
            self.key_name.as_str(),
        )
    }
}

// Replacing only KeyName in a staged copy of a live FKey could preserve a stale
// native KeyDetails cache. Whole-property writes need a host-side FKey codec.
impl RurealValue for FKey {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_name(FName::read_property(object_id, &path.with_field("KeyName")))
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        FName::try_read_property(object_id, &path.with_field("KeyName")).map(Self::from_name)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.key_name.write_property(object_id, &path.with_field("KeyName"));
    }
}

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
        if out.is_null()
            || path.is_null()
            || kind != sys::SCRIPT_TYPE_NAME
            || mode != sys::VALUE_MODE_TEXT as u32
        {
            return false;
        }
        let text: &[u8] = {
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
                if field != "KeyName" {
                    return false;
                }
                match object_id {
                    1 => b"",
                    2 => b"SpaceBar",
                    _ => return false,
                }
            }
        };
        // SAFETY: The host lends a writable payload whose out_text is backed by capacity bytes.
        unsafe {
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
        }
        true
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
        if object_id != 2
            || path.is_null()
            || payload.is_null()
            || kind != sys::SCRIPT_TYPE_NAME
            || mode != sys::VALUE_MODE_TEXT as u32
        {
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
            field == "KeyName" && !(*payload).text.is_null()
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
            let path = Path::new("Key");
            assert_eq!(FKey::try_read_property(1, &path), Some(FKey::default()));
            assert_eq!(FKey::try_read_property(2, &path), Some(FKey::new("SpaceBar")));
            assert_eq!(FKey::try_read_property(3, &path), None);
            assert_eq!(FKey::read_property(3, &path), FKey::default());
        });
    }

    #[test]
    fn checked_sync_accepts_empty_key_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut key = FKey::new("Old");
            assert!(key.try_sync_from_host(1, "Key"));
            assert_eq!(key, FKey::default());
            assert!(key.try_sync_from_host(2, "Key"));
            assert_eq!(key, FKey::new("SpaceBar"));
            assert!(!key.try_sync_from_host(3, "Key"));
            assert_eq!(key, FKey::new("SpaceBar"));
            assert!(key.try_sync_to_host(2, "Key"));
            assert!(!key.try_sync_to_host(3, "Key"));
        });
    }

    #[test]
    fn empty_and_valid_track_name() {
        assert!(FKey::default().is_empty());
        assert!(!FKey::default().is_valid());
        assert!(FKey::new("SpaceBar").is_valid());
        assert!(!FKey::new("SpaceBar").is_empty());
    }

    #[test]
    fn classifies_axes_and_buttons() {
        assert!(FKey::new("MouseX_Axis").is_button_axis());
        assert!(!FKey::new("Gamepad_LeftX").is_button_axis());

        assert!(FKey::new("Gamepad_FaceButton_Bottom").is_gamepad_button());
        assert!(!FKey::new("Gamepad_LeftX_Axis").is_gamepad_button());
        assert!(!FKey::new("LeftMouseButton").is_gamepad_button());

        assert!(FKey::new("Gamepad_LeftX_Axis").is_gamepad_axis());
        assert!(!FKey::new("Gamepad_FaceButton_Bottom").is_gamepad_axis());
        assert!(!FKey::new("MouseX_Axis").is_gamepad_axis());
    }

    #[test]
    fn classifies_mouse_and_axis_dimensions() {
        assert!(FKey::new("LeftMouseButton").is_mouse_button());
        assert!(FKey::new("MouseX").is_mouse_button());
        assert!(FKey::new("Mouse2D").is_mouse_button());
        assert!(!FKey::new("Gamepad_LeftX").is_mouse_button());

        assert!(FKey::new("MouseX_Axis1D").is_axis1d());
        assert!(!FKey::new("Mouse2D_Axis2D").is_axis1d());
        assert!(FKey::new("Mouse2D_Axis2D").is_axis2d());
        assert!(!FKey::new("Gamepad_LeftX_Axis1D").is_axis2d());
        assert!(FKey::new("Tilt_Axis3D").is_axis3d());
        assert!(!FKey::new("MouseX_Axis").is_axis3d());
    }

    #[test]
    fn recognizes_modifier_keys() {
        for name in [
            "LeftShift",
            "RightShift",
            "LeftControl",
            "RightControl",
            "LeftAlt",
            "RightAlt",
            "LeftCommand",
            "RightCommand",
            "CapsLock",
        ] {
            assert!(FKey::new(name).is_modifier_key(), "{name}");
        }
        assert!(!FKey::new("A").is_modifier_key());
        assert!(!FKey::new("LeftShift_Axis").is_modifier_key());
    }

    #[test]
    fn equality_and_conversion_round_trip() {
        assert_eq!(FKey::new("SpaceBar"), FKey::from("SpaceBar"));
        assert_eq!(FKey::new("SpaceBar"), FKey::from(String::from("SpaceBar")));
        assert_ne!(FKey::new("SpaceBar"), FKey::new("Enter"));
        assert_eq!(FKey::new("SpaceBar").as_str(), "SpaceBar");
        assert_eq!(FKey::new("SpaceBar").to_string(), "SpaceBar");
        assert_eq!(String::from(FKey::new("SpaceBar")), "SpaceBar");
        assert_eq!(FKey::from_name(FName::new("SpaceBar")), FKey::new("SpaceBar"));
    }
}
