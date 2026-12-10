//! 反射 `FFieldPath` 属性包装。
//!
//! 引擎的 `FFieldPath` 保存从字段到包的名称链；本类型以导出文本往返，避免依赖
//! 引擎内部内存布局。导出文本不足以校验目标字段类型，`ReplacePathValue` 不支持此属性。

use std::ffi::CString;
use std::fmt;

use rureal_sys as sys;

use crate::script::access;
use crate::script::value::{OwnedScriptValue, Path, RurealValue, SIDE_VALUE, ToOwnedScriptValue};

/// 反射的 `FFieldPath`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FFieldPath(String);

impl FFieldPath {
    /// 从导出文本创建字段路径。
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// 导出文本。
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 返回拥有的导出文本。
    pub fn into_string(self) -> String {
        self.0
    }

    /// 路径是否为空。
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for FFieldPath {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for FFieldPath {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<FFieldPath> for String {
    fn from(value: FFieldPath) -> Self {
        value.0
    }
}

impl fmt::Display for FFieldPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for FFieldPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl core::ops::Deref for FFieldPath {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for FFieldPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FFieldPath").field(&self.0).finish()
    }
}

impl RurealValue for FFieldPath {
    const KIND: u32 = sys::SCRIPT_TYPE_FIELD_PATH;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self(access::get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = access::set_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE, &self.0);
    }
}

impl ToOwnedScriptValue for FFieldPath {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::text(sys::SCRIPT_TYPE_FIELD_PATH, CString::new(self.0.as_str()).ok())
    }
}
