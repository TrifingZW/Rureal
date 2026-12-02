//! 供脚本属性与函数参数使用的反射 `FText` 值。

use std::ffi::CString;
use std::fmt;

use rureal_sys as sys;

use crate::script::access;
use crate::script::value::{OwnedScriptValue, Path, RurealValue, SIDE_VALUE, ToOwnedScriptValue};

/// 反射的 Unreal `FText` 值。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FText(String);

impl FText {
    /// 从任意字符串类值创建文本。
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// 以 UTF-8 借用文本。
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 返回拥有的 UTF-8 字符串。
    pub fn into_string(self) -> String {
        self.0
    }

    /// 文本是否为空。
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for FText {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for FText {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<FText> for String {
    fn from(value: FText) -> Self {
        value.0
    }
}

impl fmt::Display for FText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for FText {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl core::ops::Deref for FText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for FText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FText").field(&self.0).finish()
    }
}

impl RurealValue for FText {
    const KIND: u32 = sys::SCRIPT_TYPE_TEXT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self(access::get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = access::set_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE, &self.0);
    }
}

impl ToOwnedScriptValue for FText {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::text(sys::SCRIPT_TYPE_TEXT, CString::new(self.0.as_str()).ok())
    }
}
