//! GameplayTag 的原生结构体包装。
//!
//! `FGameplayTag` 的引擎布局是单个 `TagName` 字段；本类型通过按名称的结构体
//! 字段同步访问它，因此不依赖引擎结构体的 Rust 内存布局。

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::name::FName;
use crate::script::structure;
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FGameplayTag`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GameplayTag {
    tag_name: FName,
}

impl GameplayTag {
    /// 从标签名称创建值。
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            tag_name: FName::new(name),
        }
    }

    /// 从引擎名称创建值。
    pub fn from_name(name: FName) -> Self {
        Self {
            tag_name: name,
        }
    }

    /// 标签名称。
    pub fn tag_name(&self) -> &FName {
        &self.tag_name
    }

    /// 引擎名称视图。
    pub fn name(&self) -> &FName {
        &self.tag_name
    }

    /// 标签名称的 UTF-8 视图。
    pub fn as_str(&self) -> &str {
        self.tag_name.as_str()
    }

    /// 标签是否为空。
    pub fn is_empty(&self) -> bool {
        self.tag_name.is_none()
    }

    /// 标签是否非空。
    pub fn is_valid(&self) -> bool {
        !self.is_empty()
    }

    /// 在引擎标签管理器中注册标签；已存在时返回现有标签。
    pub fn register(name: impl AsRef<str>, comment: &str) -> Option<Self> {
        crate::binding::extensions::register_gameplay_tag(name.as_ref(), comment).map(Self::new)
    }

    /// 该标签是否已在引擎标签管理器中注册。
    pub fn is_registered(&self) -> bool {
        crate::binding::extensions::is_gameplay_tag_valid(self.as_str())
    }

    /// 当前标签是否为 `other` 的父级或与 `other` 相等。
    ///
    /// 语义对齐 `FGameplayTag::MatchesTag`：`A.B` 匹配 `A.B` 与 `A.B.C`，
    /// 但不匹配 `A`、`A.BC` 或 `X.A.B`。空标签不匹配任何值。
    pub fn matches_tag(&self, other: &GameplayTag) -> bool {
        if self.is_empty() {
            return false;
        }
        if self == other {
            return true;
        }

        let prefix = self.as_str().as_bytes();
        let value = other.as_str().as_bytes();
        value.len() > prefix.len()
            && value[..prefix.len()].eq_ignore_ascii_case(prefix)
            && value[prefix.len()] == b'.'
    }

    /// 直接父标签；根标签或空标签返回空值。
    pub fn request_direct_parent(&self) -> Self {
        match self.as_str().rfind('.') {
            Some(index) => Self::new(&self.as_str()[..index]),
            None => Self::default(),
        }
    }

    /// 全部父标签（不含自身），由近及远。
    pub fn request_all_parents(&self) -> Vec<GameplayTag> {
        let mut parents = Vec::new();
        let mut current = self.request_direct_parent();
        while current.is_valid() {
            parents.push(current.clone());
            current = current.request_direct_parent();
        }
        parents
    }
}

impl From<&str> for GameplayTag {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for GameplayTag {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl core::fmt::Display for GameplayTag {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.tag_name.as_str())
    }
}

impl AsRef<str> for GameplayTag {
    fn as_ref(&self) -> &str {
        self.tag_name.as_str()
    }
}

impl core::ops::Deref for GameplayTag {
    type Target = str;

    fn deref(&self) -> &str {
        self.tag_name.as_str()
    }
}

impl core::fmt::Debug for GameplayTag {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_tuple("GameplayTag").field(&self.tag_name).finish()
    }
}

impl StructSync for GameplayTag {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.tag_name = FName::new(structure::get_name(object_id, property_name, "TagName"));
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(tag_name) = dynamic::try_read_field::<FName>(object_id, property_name, "TagName")
        else {
            return false;
        };
        self.tag_name = tag_name;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let _ = structure::set_name(object_id, property_name, "TagName", self.tag_name.as_str());
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_string(
            object_id,
            property_name,
            "TagName",
            sys::SCRIPT_TYPE_NAME,
            self.tag_name.as_str(),
        )
    }
}

impl RurealValue for GameplayTag {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_name(FName::read_property(object_id, &path.with_field("TagName")))
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        FName::try_read_property(object_id, &path.with_field("TagName")).map(Self::from_name)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.tag_name.write_property(object_id, &path.with_field("TagName"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("TagName", |encoder| encoder.value(&self.tag_name))
        })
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
                if field != "TagName" {
                    return false;
                }
                match object_id {
                    1 => b"",
                    2 => b"A.B",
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
            field == "TagName" && !(*payload).text.is_null()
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
            let path = Path::new("Tag");
            assert_eq!(GameplayTag::try_read_property(1, &path), Some(GameplayTag::default()));
            assert_eq!(GameplayTag::try_read_property(2, &path), Some(GameplayTag::new("A.B")));
            assert_eq!(GameplayTag::try_read_property(3, &path), None);
            assert_eq!(GameplayTag::read_property(3, &path), GameplayTag::default());
        });
    }

    #[test]
    fn checked_sync_accepts_empty_tag_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut tag = GameplayTag::new("Old");
            assert!(tag.try_sync_from_host(1, "Tag"));
            assert_eq!(tag, GameplayTag::default());
            assert!(tag.try_sync_from_host(2, "Tag"));
            assert_eq!(tag, GameplayTag::new("A.B"));
            assert!(!tag.try_sync_from_host(3, "Tag"));
            assert_eq!(tag, GameplayTag::new("A.B"));
            assert!(tag.try_sync_to_host(2, "Tag"));
            assert!(!tag.try_sync_to_host(3, "Tag"));
        });
    }

    #[test]
    fn matches_tag_tracks_hierarchy() {
        let parent = GameplayTag::new("A.B");
        assert!(parent.matches_tag(&GameplayTag::new("A.B")));
        assert!(parent.matches_tag(&GameplayTag::new("A.B.C")));
        assert!(!parent.matches_tag(&GameplayTag::new("A")));
        assert!(!parent.matches_tag(&GameplayTag::new("A.BC")));
        assert!(!GameplayTag::default().matches_tag(&GameplayTag::new("A")));
    }

    #[test]
    fn matches_tag_uses_engine_case_insensitive_names() {
        let parent = GameplayTag::new("Ab.Cd");
        assert!(parent.matches_tag(&GameplayTag::new("ab.cd")));
        assert!(parent.matches_tag(&GameplayTag::new("ab.cd.ef")));
        assert!(!parent.matches_tag(&GameplayTag::new("ab.cdef")));
    }

    #[test]
    fn parent_chain_is_ordered() {
        assert_eq!(
            GameplayTag::new("A.B.C").request_all_parents(),
            vec![GameplayTag::new("A.B"), GameplayTag::new("A")]
        );
        assert!(!GameplayTag::new("A").request_direct_parent().is_valid());
    }
}
