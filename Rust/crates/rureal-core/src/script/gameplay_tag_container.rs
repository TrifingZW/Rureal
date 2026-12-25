//! `FGameplayTagContainer` 的反射包装。
//!
//! 引擎容器的权威数据是 `GameplayTags` 数组，`ParentTags` 是由显式标签派生的
//! 父级缓存。本类型在 Rust 侧保存显式标签，并在同步时写回两个数组：`GameplayTags`
//! 保持显式集合，`ParentTags` 按点号层级重新计算，因此同步后引擎侧的 `HasTag`
//! 与 `HasTagExact` 语义保持一致。
//!
//! 容器不依赖引擎结构体的 Rust 内存布局，只通过按名称的结构体字段路径访问数组。

use rureal_sys as sys;

use crate::script::access;
use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::gameplay_tag::GameplayTag;
use crate::script::value::Path;

/// 引擎容器中保存显式标签的数组字段。
const GAMEPLAY_TAGS_FIELD: &str = "GameplayTags";

/// 引擎容器中保存父级标签的派生数组字段。
const PARENT_TAGS_FIELD: &str = "ParentTags";

/// 单个 `FGameplayTag` 的名称字段。
const TAG_NAME_FIELD: &str = "TagName";

/// 反射的 Unreal `FGameplayTagContainer`。
///
/// 顺序与引擎 `TArray` 一致：插入顺序保留，重复标签被忽略。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GameplayTagContainer {
    tags: Vec<GameplayTag>,
}

impl GameplayTagContainer {
    /// 创建空容器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 从标签序列创建容器，忽略空标签与重复项。
    pub fn from_tags(tags: impl IntoIterator<Item = GameplayTag>) -> Self {
        let mut container = Self::new();
        container.extend(tags);
        container
    }

    /// 显式标签切片。
    pub fn tags(&self) -> &[GameplayTag] {
        &self.tags
    }

    /// 遍历显式标签。
    pub fn iter(&self) -> impl Iterator<Item = &GameplayTag> {
        self.tags.iter()
    }

    /// 显式标签数量。
    pub fn len(&self) -> usize {
        self.tags.len()
    }

    /// 显式标签数量（引擎 `int32` 视图）。
    pub fn num(&self) -> i32 {
        i32::try_from(self.tags.len()).unwrap_or(i32::MAX)
    }

    /// 容器是否为空。
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    /// 添加标签；空标签或已存在的标签返回 `false`。
    pub fn add_tag(&mut self, tag: impl Into<GameplayTag>) -> bool {
        let tag = tag.into();
        if !tag.is_valid() || self.tags.contains(&tag) {
            return false;
        }

        self.tags.push(tag);
        true
    }

    /// 批量添加标签。
    pub fn add_tags(&mut self, tags: impl IntoIterator<Item = GameplayTag>) {
        self.extend(tags);
    }

    /// 追加另一个容器的全部标签。
    pub fn append(&mut self, other: &Self) {
        self.extend(other.tags.iter().cloned());
    }

    /// 移除指定标签；返回是否发生移除。
    pub fn remove_tag(&mut self, tag: &GameplayTag) -> bool {
        let before = self.tags.len();
        self.tags.retain(|candidate| candidate != tag);
        self.tags.len() != before
    }

    /// 移除另一个容器中的全部标签；返回移除数量。
    pub fn remove_tags(&mut self, other: &Self) -> i32 {
        let before = self.tags.len();
        self.tags.retain(|candidate| !other.tags.contains(candidate));
        i32::try_from(before - self.tags.len()).unwrap_or(0)
    }

    /// 仅保留满足 `predicate` 的标签。
    pub fn retain(&mut self, predicate: impl FnMut(&GameplayTag) -> bool) {
        self.tags.retain(predicate);
    }

    /// 清空全部标签。
    pub fn clear(&mut self) {
        self.tags.clear();
    }

    /// 精确包含标签。
    pub fn has_tag_exact(&self, tag: &GameplayTag) -> bool {
        self.tags.contains(tag)
    }

    /// 包含标签或其任一子级标签。
    ///
    /// 与引擎 `FGameplayTagContainer::HasTag` 对齐：`A.B` 在容器持有 `A.B.C`
    /// 时返回 `true`。
    pub fn has_tag(&self, tag: &GameplayTag) -> bool {
        self.tags.iter().any(|candidate| tag.matches_tag(candidate))
    }

    /// 是否精确包含另一个容器中的任一标签。
    pub fn has_any_exact(&self, other: &Self) -> bool {
        other.tags.iter().any(|tag| self.has_tag_exact(tag))
    }

    /// 是否精确包含另一个容器中的全部标签。
    pub fn has_all_exact(&self, other: &Self) -> bool {
        other.tags.iter().all(|tag| self.has_tag_exact(tag))
    }

    /// 是否包含另一个容器中的任一标签（含父级匹配）。
    pub fn has_any(&self, other: &Self) -> bool {
        other.tags.iter().any(|tag| self.has_tag(tag))
    }

    /// 是否包含另一个容器中的全部标签（含父级匹配）。
    pub fn has_all(&self, other: &Self) -> bool {
        other.tags.iter().all(|tag| self.has_tag(tag))
    }

    /// 是否不包含任何标签。
    pub fn has_none(&self, other: &Self) -> bool {
        !self.has_any(other)
    }

    /// 由显式标签派生的父级集合。
    ///
    /// 结果不包含显式标签本身，按插入顺序去重。该集合对应引擎的 `ParentTags`。
    pub fn parent_tags(&self) -> Vec<GameplayTag> {
        let mut parents: Vec<GameplayTag> = Vec::new();
        for tag in &self.tags {
            for parent in tag.request_all_parents() {
                if !parents.contains(&parent) {
                    parents.push(parent);
                }
            }
        }
        parents
    }

    fn element_path(root: &Path, index: usize) -> Path {
        root.with_segment(
            sys::SCRIPT_TYPE_ARRAY,
            i32::try_from(index).unwrap_or(i32::MAX),
            sys::SCRIPT_SIDE_VALUE,
        )
        .with_field(TAG_NAME_FIELD)
    }

    fn read_names(object_id: u64, root: &Path) -> Vec<GameplayTag> {
        let Some(length) =
            access::try_container_length::<crate::RsArray<crate::FName>>(object_id, root)
        else {
            return Vec::new();
        };
        if length <= 0 {
            return Vec::new();
        }

        let mut tags = Vec::new();
        for index in 0..length as usize {
            let path = Self::element_path(root, index);
            let Some(name) = access::try_get_element_string(
                object_id,
                &path,
                0,
                sys::SCRIPT_TYPE_NAME,
                sys::SCRIPT_SIDE_VALUE,
            ) else {
                continue;
            };
            let tag = GameplayTag::new(name);
            if tag.is_valid() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags
    }

    fn write_names(object_id: u64, root: &Path, tags: &[GameplayTag]) {
        let Ok(length) = i32::try_from(tags.len()) else {
            return;
        };
        if !access::try_resize_array(object_id, root, length) {
            return;
        }

        for (index, tag) in tags.iter().enumerate() {
            let path = Self::element_path(root, index);
            let _ = access::try_set_element_string(
                object_id,
                &path,
                0,
                sys::SCRIPT_TYPE_NAME,
                sys::SCRIPT_SIDE_VALUE,
                tag.as_str(),
            );
        }
    }

    fn try_read_names(object_id: u64, root: &Path) -> Option<Vec<GameplayTag>> {
        let length = access::try_container_length::<crate::RsArray<crate::FName>>(object_id, root)?;
        if length < 0 {
            return None;
        }
        if length == 0 {
            return Some(Vec::new());
        }

        let mut tags = Vec::new();
        for index in 0..length as usize {
            let path = Self::element_path(root, index);
            let name = access::try_get_element_string(
                object_id,
                &path,
                0,
                sys::SCRIPT_TYPE_NAME,
                sys::SCRIPT_SIDE_VALUE,
            )?;
            let tag = GameplayTag::new(name);
            if tag.is_valid() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        Some(tags)
    }

    fn try_write_names(object_id: u64, root: &Path, tags: &[GameplayTag]) -> bool {
        let Ok(length) = i32::try_from(tags.len()) else {
            return false;
        };
        if !access::try_resize_array(object_id, root, length) {
            return false;
        }

        for (index, tag) in tags.iter().enumerate() {
            let path = Self::element_path(root, index);
            if !access::try_set_element_string(
                object_id,
                &path,
                0,
                sys::SCRIPT_TYPE_NAME,
                sys::SCRIPT_SIDE_VALUE,
                tag.as_str(),
            ) {
                return false;
            }
        }
        true
    }
}

impl FromIterator<GameplayTag> for GameplayTagContainer {
    fn from_iter<T: IntoIterator<Item = GameplayTag>>(iter: T) -> Self {
        Self::from_tags(iter)
    }
}

impl Extend<GameplayTag> for GameplayTagContainer {
    fn extend<T: IntoIterator<Item = GameplayTag>>(&mut self, iter: T) {
        for tag in iter {
            self.add_tag(tag);
        }
    }
}

impl From<GameplayTag> for GameplayTagContainer {
    fn from(tag: GameplayTag) -> Self {
        Self::from_tags([tag])
    }
}

impl<'a> IntoIterator for &'a GameplayTagContainer {
    type Item = &'a GameplayTag;
    type IntoIter = core::slice::Iter<'a, GameplayTag>;

    fn into_iter(self) -> Self::IntoIter {
        self.tags.iter()
    }
}

impl core::fmt::Display for GameplayTagContainer {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut first = true;
        for tag in &self.tags {
            if !first {
                formatter.write_str(", ")?;
            }
            formatter.write_str(tag.as_str())?;
            first = false;
        }
        Ok(())
    }
}

impl core::fmt::Debug for GameplayTagContainer {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_tuple("GameplayTagContainer").field(&self.tags).finish()
    }
}

impl StructSync for GameplayTagContainer {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.tags = dynamic::with_field_path(property_name, GAMEPLAY_TAGS_FIELD, |root| {
            Self::read_names(object_id, root)
        });
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(tags) = dynamic::with_field_path(property_name, GAMEPLAY_TAGS_FIELD, |root| {
            Self::try_read_names(object_id, root)
        }) else {
            return false;
        };
        self.tags = tags;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::with_field_path(property_name, GAMEPLAY_TAGS_FIELD, |root| {
            Self::write_names(object_id, root, &self.tags);
        });

        // 引擎以 ParentTags 支撑分层匹配；写回前按显式标签重新派生。
        let parents = self.parent_tags();
        dynamic::with_field_path(property_name, PARENT_TAGS_FIELD, |root| {
            Self::write_names(object_id, root, &parents);
        });
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        if !dynamic::with_field_path(property_name, GAMEPLAY_TAGS_FIELD, |root| {
            Self::try_write_names(object_id, root, &self.tags)
        }) {
            return false;
        }

        let parents = self.parent_tags();
        dynamic::with_field_path(property_name, PARENT_TAGS_FIELD, |root| {
            Self::try_write_names(object_id, root, &parents)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};
    use crate::script::cell;

    unsafe extern "C" fn path_container_op(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        op: u32,
        length: i32,
        _: *const sys::RsScriptTypeDescriptor,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if path.is_null() {
            return false;
        }
        if op == cell::PATH_CONTAINER_OP_LENGTH {
            let length = match object_id {
                1 => 0,
                2 => 2,
                4 => 1,
                _ => return false,
            };
            if !out.is_null() {
                // SAFETY: The host supplies a writable payload for the query result.
                unsafe { (*out).count = length };
            }
            true
        } else if op == cell::PATH_CONTAINER_OP_RESIZE {
            if !matches!(object_id, 2 | 5) {
                return false;
            }
            if !out.is_null() {
                // SAFETY: The host supplies a writable payload for the query result.
                unsafe { (*out).count = length };
            }
            true
        } else {
            false
        }
    }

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
                if field != "TagName"
                    || path.segment_count != 1
                    || path.segments.is_null()
                    || path.property.is_null()
                {
                    return false;
                }
                let name = match CStr::from_ptr(path.property).to_str() {
                    Ok(name) => name,
                    Err(_) => return false,
                };
                if !name.ends_with(".GameplayTags") {
                    return false;
                }
                let index = (*path.segments).index;
                match (object_id, index) {
                    (2, 0) => b"A.B",
                    (2, 1) => b"A.C",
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
            field == "TagName"
                && path.segment_count == 1
                && !path.segments.is_null()
                && !path.property.is_null()
                && !(*payload).text.is_null()
                && CStr::from_ptr(path.property).to_str().is_ok_and(|name| {
                    name.ends_with(".GameplayTags") || name.ends_with(".ParentTags")
                })
        }
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_container_op = Some(path_container_op);
        reflection.value_codec_reflection_path_read = path_read;
        reflection.value_codec_reflection_path_write = path_write;
        reflection
    });

    fn container(tags: &[&str]) -> GameplayTagContainer {
        GameplayTagContainer::from_tags(tags.iter().map(|tag| GameplayTag::new(*tag)))
    }

    #[test]
    fn add_ignores_empty_and_duplicates() {
        let mut tags = GameplayTagContainer::new();
        assert!(tags.add_tag("A.B"));
        assert!(!tags.add_tag("A.B"));
        assert!(!tags.add_tag(""));
        assert_eq!(tags.len(), 1);
    }

    #[test]
    fn hierarchical_matching() {
        let tags = container(&["A.B.C"]);
        assert!(tags.has_tag(&GameplayTag::new("A")));
        assert!(tags.has_tag(&GameplayTag::new("A.B")));
        assert!(tags.has_tag(&GameplayTag::new("A.B.C")));
        assert!(!tags.has_tag(&GameplayTag::new("A.B.C.D")));
        assert!(!tags.has_tag(&GameplayTag::new("A.BC")));

        assert!(!tags.has_tag_exact(&GameplayTag::new("A.B")));
        assert!(tags.has_tag_exact(&GameplayTag::new("A.B.C")));
    }

    #[test]
    fn any_all_none_queries() {
        let tags = container(&["A.B", "A.C", "D"]);
        let expected = container(&["A.B", "A.C"]);
        let absent = container(&["X"]);

        assert!(tags.has_all(&expected));
        assert!(!tags.has_any(&absent));
        assert!(tags.has_none(&absent));
        assert!(!tags.has_all_exact(&container(&["A"])));
    }

    #[test]
    fn parent_derivation_is_deduplicated() {
        let tags = container(&["A.B.C", "A.B.D"]);
        let parents = tags.parent_tags();
        assert_eq!(parents, vec![GameplayTag::new("A.B"), GameplayTag::new("A"),]);
    }

    #[test]
    fn checked_sync_accepts_empty_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut value = container(&["Old"]);
            assert!(value.try_sync_from_host(1, "Container"));
            assert!(value.is_empty());
            assert!(value.try_sync_from_host(2, "Container"));
            assert_eq!(value, container(&["A.B", "A.C"]));
            let before = value.clone();
            assert!(!value.try_sync_from_host(3, "Container"));
            assert_eq!(value, before);
            assert!(!value.try_sync_from_host(4, "Container"));
            assert_eq!(value, before);

            assert!(value.try_sync_to_host(2, "Container"));
            assert!(GameplayTagContainer::new().try_sync_to_host(2, "Container"));
            assert!(!value.try_sync_to_host(3, "Container"));
            assert!(!value.try_sync_to_host(5, "Container"));
        });
    }

    #[test]
    fn remove_operations() {
        let mut tags = container(&["A", "B", "C"]);
        assert!(tags.remove_tag(&GameplayTag::new("B")));
        assert!(!tags.remove_tag(&GameplayTag::new("B")));

        let removed = tags.remove_tags(&container(&["A", "C", "D"]));
        assert_eq!(removed, 2);
        assert!(tags.is_empty());
    }
}
