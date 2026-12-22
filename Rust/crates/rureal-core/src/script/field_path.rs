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
        Self(
            access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)
                .unwrap_or_default(),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE).map(Self)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = access::try_set_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE, &self.0);
    }
}

impl ToOwnedScriptValue for FFieldPath {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::text(sys::SCRIPT_TYPE_FIELD_PATH, CString::new(self.0.as_str()).ok())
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
            || kind != sys::SCRIPT_TYPE_FIELD_PATH
            || mode != sys::VALUE_MODE_TEXT as u32
        {
            return false;
        }
        let text: &[u8] = match object_id {
            1 => b"FieldPath.Value",
            2 => b"",
            _ => return false,
        };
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
            if !field.is_empty() {
                return false;
            }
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

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = path_read;
        reflection
    });

    #[test]
    fn try_read_property_distinguishes_values_and_failures() {
        with_reflection(&REFLECTION, || {
            let path = Path::new("Value");
            assert_eq!(
                FFieldPath::try_read_property(1, &path),
                Some(FFieldPath::new("FieldPath.Value"))
            );
            assert_eq!(FFieldPath::try_read_property(2, &path), Some(FFieldPath::new("")));
            assert_eq!(FFieldPath::try_read_property(3, &path), None);
            assert_eq!(FFieldPath::read_property(3, &path), FFieldPath::default());
        });
    }
}
