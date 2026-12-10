//! 供脚本属性与函数参数使用的反射 `FName` 值。

use std::ffi::CString;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ptr;

use rureal_sys as sys;

use crate::script::access;
use crate::script::value::{
    OwnedScriptValue, Path, PropertyValueEncoder, RurealValue, SIDE_VALUE, ToOwnedScriptValue,
};

/// 反射的 Unreal `FName`。
///
/// 相等、哈希与排序遵循引擎的大小写不敏感语义；原始大小写仍由显示与
/// `as_str` 保留。
#[derive(Clone, Default)]
pub struct FName(String);

impl PartialEq for FName {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}

impl Eq for FName {}

impl Hash for FName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for byte in self.0.bytes() {
            state.write_u8(byte.to_ascii_lowercase());
        }
    }
}

impl PartialOrd for FName {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FName {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.0
            .bytes()
            .map(|byte| byte.to_ascii_lowercase())
            .cmp(other.0.bytes().map(|byte| byte.to_ascii_lowercase()))
    }
}

impl FName {
    /// 从任意字符串类值创建名称。
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// 以 UTF-8 借用名称。
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 返回拥有的 UTF-8 字符串。
    pub fn into_string(self) -> String {
        self.0
    }

    /// 是否为空名称。
    pub fn is_none(&self) -> bool {
        self.0.is_empty()
    }

    /// 按引擎 `FName` 语义进行大小写不敏感比较。
    pub fn equals_ignore_case(&self, other: &str) -> bool {
        let Some(reflection) = crate::binds::reflection() else {
            return self.0.eq_ignore_ascii_case(other);
        };
        let (Ok(left), Ok(right)) = (CString::new(self.0.as_str()), CString::new(other)) else {
            return false;
        };

        // SAFETY: 两个名称均以 NUL 结尾，且在调用期间保持有效。
        unsafe { (reflection.are_names_equal)(left.as_ptr(), right.as_ptr()) }
    }

    /// 按引擎 `FName` 语义比较两个名称；返回小于、等于或大于零。
    pub fn compare_ignore_case(&self, other: &str) -> i32 {
        let Some(reflection) = crate::binds::reflection() else {
            return match self.0.cmp(&other.to_string()) {
                core::cmp::Ordering::Less => -1,
                core::cmp::Ordering::Equal => 0,
                core::cmp::Ordering::Greater => 1,
            };
        };
        let (Ok(left), Ok(right)) = (CString::new(self.0.as_str()), CString::new(other)) else {
            return 0;
        };

        // SAFETY: 与 `equals_ignore_case` 相同。
        unsafe { (reflection.compare_names)(left.as_ptr(), right.as_ptr()) }
    }

    /// 返回引擎规范化后的名称（截断非法字符与超长部分）。
    pub fn sanitized(&self) -> Self {
        let Some(reflection) = crate::binds::reflection() else {
            return self.clone();
        };
        let Ok(value) = CString::new(self.0.as_str()) else {
            return self.clone();
        };

        // SAFETY: 先探测容量，再进行限定范围的拷贝。
        let needed = unsafe { (reflection.sanitize_name)(value.as_ptr(), ptr::null_mut(), 0) };
        if needed < 0 {
            return self.clone();
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        let written = unsafe {
            (reflection.sanitize_name)(
                value.as_ptr(),
                buffer.as_mut_ptr() as *mut std::ffi::c_char,
                buffer.len() as i32,
            )
        };
        if written < 0 {
            return self.clone();
        }

        buffer.truncate(written as usize);
        Self(String::from_utf8(buffer).unwrap_or_default())
    }
}

impl From<&str> for FName {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for FName {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<FName> for String {
    fn from(value: FName) -> Self {
        value.0
    }
}

impl fmt::Display for FName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for FName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl core::ops::Deref for FName {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for FName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FName").field(&self.0).finish()
    }
}

impl RurealValue for FName {
    const KIND: u32 = sys::SCRIPT_TYPE_NAME;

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

impl ToOwnedScriptValue for FName {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::text(sys::SCRIPT_TYPE_NAME, CString::new(self.0.as_str()).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn equality_and_hashing_ignore_ascii_case() {
        let upper = FName::new("PlayerName");
        let lower = FName::new("playername");
        assert_eq!(upper, lower);
        assert_eq!(upper.as_str(), "PlayerName");

        let mut names = HashSet::new();
        names.insert(upper);
        assert!(names.contains(&lower));
    }
}
