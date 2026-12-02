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

    fn container_path(property_name: &str, field: &str) -> Path {
        Path::new(&format!("{property_name}.{field}"))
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
        let length = access::container_length(object_id, root);
        if length <= 0 {
            return Vec::new();
        }

        let mut tags = Vec::with_capacity(length as usize);
        for index in 0..length as usize {
            let path = Self::element_path(root, index);
            let name = access::get_element_string(
                object_id,
                &path,
                0,
                sys::SCRIPT_TYPE_NAME,
                sys::SCRIPT_SIDE_VALUE,
            );
            let tag = GameplayTag::new(name);
            if tag.is_valid() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags
    }

    fn write_names(object_id: u64, root: &Path, tags: &[GameplayTag]) {
        if !access::resize_array(object_id, root, tags.len() as i32) {
            return;
        }

        for (index, tag) in tags.iter().enumerate() {
            let path = Self::element_path(root, index);
            let _ = access::set_element_string(
                object_id,
                &path,
                0,
                sys::SCRIPT_TYPE_NAME,
                sys::SCRIPT_SIDE_VALUE,
                tag.as_str(),
            );
        }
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
        let root = Self::container_path(property_name, GAMEPLAY_TAGS_FIELD);
        self.tags = Self::read_names(object_id, &root);
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let explicit = Self::container_path(property_name, GAMEPLAY_TAGS_FIELD);
        Self::write_names(object_id, &explicit, &self.tags);

        // 引擎以 ParentTags 支撑分层匹配；写回前按显式标签重新派生。
        let parents = self.parent_tags();
        let parent_root = Self::container_path(property_name, PARENT_TAGS_FIELD);
        Self::write_names(object_id, &parent_root, &parents);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn remove_operations() {
        let mut tags = container(&["A", "B", "C"]);
        assert!(tags.remove_tag(&GameplayTag::new("B")));
        assert!(!tags.remove_tag(&GameplayTag::new("B")));

        let removed = tags.remove_tags(&container(&["A", "C", "D"]));
        assert_eq!(removed, 2);
        assert!(tags.is_empty());
    }
}
