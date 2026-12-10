//! 反射的 `FUtf8String` 值。

use std::ffi::CString;
use std::fmt;

use rureal_sys as sys;

use crate::script::access;
use crate::script::value::{
    OwnedScriptValue, Path, PropertyValueEncoder, RurealValue, SIDE_VALUE, ToOwnedScriptValue,
};

/// 反射的 Unreal `FUtf8String`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FUtf8String(String);

impl FUtf8String {
    /// 从 UTF-8 字符串创建值。
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// 借用 UTF-8 内容。
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 返回拥有的 UTF-8 字符串。
    pub fn into_string(self) -> String {
        self.0
    }

    /// 内容是否为空。
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for FUtf8String {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for FUtf8String {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<FUtf8String> for String {
    fn from(value: FUtf8String) -> Self {
        value.0
    }
}

impl fmt::Display for FUtf8String {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for FUtf8String {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl core::ops::Deref for FUtf8String {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for FUtf8String {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FUtf8String").field(&self.0).finish()
    }
}

impl RurealValue for FUtf8String {
    const KIND: u32 = sys::SCRIPT_TYPE_UTF8_STRING;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self(access::get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = access::set_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE, &self.0);
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.leaf(self.to_owned_script_value())
    }
}

impl ToOwnedScriptValue for FUtf8String {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::text(sys::SCRIPT_TYPE_UTF8_STRING, CString::new(self.0.as_str()).ok())
    }
}
