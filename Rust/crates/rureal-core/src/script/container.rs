//! 与引擎兼容的容器包装器。
//!
//! `RsMap`/`RsSet` 采用哈希语义以对齐 Unreal `TMap`/`TSet`，并允许浮点键。
//! 浮点键按位规范化比较：`-0.0` 等于 `0.0`，所有 `NaN` 视为相等。

use core::hash::{Hash, Hasher};
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};

use crate::object::UObj;
use crate::script::class_ref::SubclassOf;
use crate::script::field_path::FFieldPath;
use crate::script::gameplay_tag::GameplayTag;
use crate::script::name::FName;
use crate::script::text::FText;
use crate::script::utf8_string::FUtf8String;
use crate::script::value::ScriptEnum;

/// 可作为映射键或集合元素的类型。
///
/// 该 trait 为 `f32`/`f64` 提供规范化相等与哈希，使其能像其他标量一样作为容器键；
/// 其余实现直接委托给 `Eq` 与 `Hash`。
pub trait RurealKey {
    /// 按键语义比较两个值。
    fn key_eq(&self, other: &Self) -> bool;

    /// 将键的哈希写入 `state`。
    fn key_hash<H: Hasher>(&self, state: &mut H);
}

macro_rules! ordered_key {
    ($($type:ty),+ $(,)?) => {
        $(
            impl RurealKey for $type {
                fn key_eq(&self, other: &Self) -> bool {
                    self == other
                }

                fn key_hash<H: Hasher>(&self, state: &mut H) {
                    Hash::hash(self, state);
                }
            }
        )+
    };
}

ordered_key!(i8, i16, i32, i64, u8, u16, u32, u64, bool, String);

impl<T: ScriptEnum + Clone> RurealKey for T {
    fn key_eq(&self, other: &Self) -> bool {
        self.as_i64() == other.as_i64()
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        self.as_i64().hash(state);
    }
}

/// 将浮点值规范化为可哈希的位模式。
fn canonical_bits(value: f64) -> u64 {
    if value.is_nan() {
        f64::NAN.to_bits()
    } else if value == 0.0 {
        0.0_f64.to_bits()
    } else {
        value.to_bits()
    }
}

impl RurealKey for f32 {
    fn key_eq(&self, other: &Self) -> bool {
        canonical_bits(f64::from(*self)) == canonical_bits(f64::from(*other))
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        canonical_bits(f64::from(*self)).hash(state);
    }
}

impl RurealKey for f64 {
    fn key_eq(&self, other: &Self) -> bool {
        canonical_bits(*self) == canonical_bits(*other)
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        canonical_bits(*self).hash(state);
    }
}

impl RurealKey for FName {
    fn key_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        Hash::hash(self, state);
    }
}

impl RurealKey for FText {
    fn key_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        Hash::hash(self, state);
    }
}

impl RurealKey for FUtf8String {
    fn key_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        Hash::hash(self, state);
    }
}

impl RurealKey for FFieldPath {
    fn key_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        Hash::hash(self, state);
    }
}

impl RurealKey for GameplayTag {
    fn key_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        Hash::hash(self, state);
    }
}

impl<T: RurealKey> RurealKey for Option<T> {
    fn key_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Some(left), Some(right)) => left.key_eq(right),
            (None, None) => true,
            _ => false,
        }
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Some(value) => {
                1_u8.hash(state);
                value.key_hash(state);
            }
            None => 0_u8.hash(state),
        }
    }
}

impl<T: ?Sized> RurealKey for UObj<T> {
    fn key_eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

impl<T: ?Sized> RurealKey for SubclassOf<T> {
    fn key_eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

impl RurealKey for crate::ObjectPtr {
    fn key_eq(&self, other: &Self) -> bool {
        object_ptr_key(self) == object_ptr_key(other)
    }

    fn key_hash<H: Hasher>(&self, state: &mut H) {
        object_ptr_key(self).hash(state);
    }
}

/// 优先使用宿主对象 id；无反射绑定时退回原始指针身份，避免所有键折叠为 0。
fn object_ptr_key(object: &crate::ObjectPtr) -> (u64, usize) {
    if object.is_null() {
        return (0, 0);
    }
    let id = object.id();
    if id != 0 {
        (id, 0)
    } else {
        (0, object.raw_ptr() as usize)
    }
}

/// 让内部键类型满足 `HashMap`/`HashSet` 的 `Eq + Hash` 约束。
#[doc(hidden)]
pub struct KeyValue<K>(K);

impl<K: RurealKey + Clone> Clone for KeyValue<K> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K: RurealKey> PartialEq for KeyValue<K> {
    fn eq(&self, other: &Self) -> bool {
        self.0.key_eq(&other.0)
    }
}

impl<K: RurealKey> Eq for KeyValue<K> {}

impl<K: RurealKey> Hash for KeyValue<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.key_hash(state);
    }
}

impl<K> KeyValue<K> {
    fn key(&self) -> &K {
        &self.0
    }

    fn into_key(self) -> K {
        self.0
    }
}

/// 在 Rust 中镜像的数组属性值。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RsArray<T> {
    values: Vec<T>,
}

impl<T> RsArray<T> {
    /// 创建一个空数组。
    pub const fn new() -> Self {
        Self {
            values: Vec::new(),
        }
    }

    /// 元素数量。
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// 数组是否为空。
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// 移除所有元素。
    pub fn clear(&mut self) {
        self.values.clear();
    }

    /// 追加一个元素。
    pub fn push(&mut self, value: T) {
        self.values.push(value);
    }

    /// 移除并返回最后一个元素。
    pub fn pop(&mut self) -> Option<T> {
        self.values.pop()
    }

    /// 遍历元素。
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.values.iter()
    }

    /// 可变遍历元素。
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.values.iter_mut()
    }

    /// 借用底层切片。
    pub fn as_slice(&self) -> &[T] {
        &self.values
    }

    /// 可变借用底层切片。
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.values
    }
}

impl<T> Deref for RsArray<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl<T> DerefMut for RsArray<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

impl<T> From<Vec<T>> for RsArray<T> {
    fn from(values: Vec<T>) -> Self {
        Self {
            values,
        }
    }
}

impl<T> FromIterator<T> for RsArray<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self {
            values: iter.into_iter().collect(),
        }
    }
}

impl<T> IntoIterator for RsArray<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.values.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a RsArray<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}

/// 在 Rust 中镜像的映射属性值。
pub struct RsMap<K: RurealKey, V> {
    values: HashMap<KeyValue<K>, V>,
}

impl<K: RurealKey + Clone, V: Clone> Clone for RsMap<K, V> {
    fn clone(&self) -> Self {
        Self {
            values: self.values.clone(),
        }
    }
}

impl<K: RurealKey, V> RsMap<K, V> {
    /// 创建一个空映射。
    pub fn new() -> Self {
        Self {
            values: HashMap::new(),
        }
    }

    /// 创建带有预留容量的空映射。
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            values: HashMap::with_capacity(capacity),
        }
    }

    /// 条目数量。
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// 映射是否为空。
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// 移除所有条目。
    pub fn clear(&mut self) {
        self.values.clear();
    }

    /// 预留容量。
    pub fn reserve(&mut self, additional: usize) {
        self.values.reserve(additional);
    }

    /// 插入或替换一个条目。
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.values.insert(KeyValue(key), value)
    }

    /// 查找一个条目。
    pub fn get(&self, key: &K) -> Option<&V>
    where
        K: Clone,
    {
        self.values.get(&KeyValue(key.clone()))
    }

    /// 可变查找一个条目。
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V>
    where
        K: Clone,
    {
        self.values.get_mut(&KeyValue(key.clone()))
    }

    /// 映射是否包含指定键。
    pub fn contains_key(&self, key: &K) -> bool
    where
        K: Clone,
    {
        self.values.contains_key(&KeyValue(key.clone()))
    }

    /// 移除一个条目。
    pub fn remove(&mut self, key: &K) -> Option<V>
    where
        K: Clone,
    {
        self.values.remove(&KeyValue(key.clone()))
    }

    /// 遍历条目。
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.values.iter().map(|(key, value)| (key.key(), value))
    }

    /// 可变遍历条目。
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.values.iter_mut().map(|(key, value)| (key.key(), value))
    }

    /// 遍历键。
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.values.keys().map(KeyValue::key)
    }

    /// 遍历值。
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.values.values()
    }

    /// 可变遍历值。
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.values.values_mut()
    }

    /// 保留满足条件的条目。
    pub fn retain(&mut self, mut predicate: impl FnMut(&K, &mut V) -> bool) {
        self.values.retain(|key, value| predicate(key.key(), value));
    }

    /// 添加其他映射的条目。
    pub fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, entries: I) {
        self.values.extend(entries.into_iter().map(|(key, value)| (KeyValue(key), value)));
    }
}

impl<K: RurealKey, V> Default for RsMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: RurealKey, V: PartialEq> PartialEq for RsMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl<K: RurealKey, V: Eq> Eq for RsMap<K, V> {}

impl<K: RurealKey + core::fmt::Debug, V: core::fmt::Debug> core::fmt::Debug for RsMap<K, V> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl<K: RurealKey, V> From<HashMap<K, V>> for RsMap<K, V> {
    fn from(values: HashMap<K, V>) -> Self {
        Self {
            values: values.into_iter().map(|(key, value)| (KeyValue(key), value)).collect(),
        }
    }
}

impl<K: RurealKey + Ord, V> From<std::collections::BTreeMap<K, V>> for RsMap<K, V> {
    fn from(values: std::collections::BTreeMap<K, V>) -> Self {
        values.into_iter().collect()
    }
}

impl<K: RurealKey, V> FromIterator<(K, V)> for RsMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self {
            values: iter.into_iter().map(|(key, value)| (KeyValue(key), value)).collect(),
        }
    }
}

impl<K: RurealKey, V> IntoIterator for RsMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::iter::Map<
        std::collections::hash_map::IntoIter<KeyValue<K>, V>,
        fn((KeyValue<K>, V)) -> (K, V),
    >;

    fn into_iter(self) -> Self::IntoIter {
        fn unpack<K, V>((key, value): (KeyValue<K>, V)) -> (K, V) {
            (key.into_key(), value)
        }

        self.values.into_iter().map(unpack::<K, V>)
    }
}

impl<'a, K: RurealKey, V> IntoIterator for &'a RsMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::iter::Map<
        std::collections::hash_map::Iter<'a, KeyValue<K>, V>,
        fn((&'a KeyValue<K>, &'a V)) -> (&'a K, &'a V),
    >;

    fn into_iter(self) -> Self::IntoIter {
        fn unpack<'a, K, V>((key, value): (&'a KeyValue<K>, &'a V)) -> (&'a K, &'a V) {
            (key.key(), value)
        }

        self.values.iter().map(unpack::<K, V>)
    }
}

impl<'a, K: RurealKey, V> IntoIterator for &'a mut RsMap<K, V> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = std::iter::Map<
        std::collections::hash_map::IterMut<'a, KeyValue<K>, V>,
        fn((&'a KeyValue<K>, &'a mut V)) -> (&'a K, &'a mut V),
    >;

    fn into_iter(self) -> Self::IntoIter {
        fn unpack<'a, K, V>((key, value): (&'a KeyValue<K>, &'a mut V)) -> (&'a K, &'a mut V) {
            (key.key(), value)
        }

        self.values.iter_mut().map(unpack::<K, V>)
    }
}

/// 在 Rust 中镜像的集合属性值。
pub struct RsSet<T: RurealKey> {
    values: HashSet<KeyValue<T>>,
}

impl<T: RurealKey + Clone> Clone for RsSet<T> {
    fn clone(&self) -> Self {
        Self {
            values: self.values.clone(),
        }
    }
}

impl<T: RurealKey> RsSet<T> {
    /// 创建一个空集合。
    pub fn new() -> Self {
        Self {
            values: HashSet::new(),
        }
    }

    /// 创建带有预留容量的空集合。
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            values: HashSet::with_capacity(capacity),
        }
    }

    /// 元素数量。
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// 集合是否为空。
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// 移除所有元素。
    pub fn clear(&mut self) {
        self.values.clear();
    }

    /// 预留容量。
    pub fn reserve(&mut self, additional: usize) {
        self.values.reserve(additional);
    }

    /// 插入一个元素；返回是否为新增。
    pub fn insert(&mut self, value: T) -> bool {
        self.values.insert(KeyValue(value))
    }

    /// 移除一个元素。
    pub fn remove(&mut self, value: &T) -> bool
    where
        T: Clone,
    {
        self.values.remove(&KeyValue(value.clone()))
    }

    /// 集合是否包含该值。
    pub fn contains(&self, value: &T) -> bool
    where
        T: Clone,
    {
        self.values.contains(&KeyValue(value.clone()))
    }

    /// 遍历元素。
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.values.iter().map(KeyValue::key)
    }

    /// 保留满足条件的元素。
    pub fn retain(&mut self, predicate: impl FnMut(&T) -> bool) {
        let mut predicate = predicate;
        self.values.retain(|value| predicate(value.key()));
    }

    /// 添加其他集合的元素。
    pub fn extend<I: IntoIterator<Item = T>>(&mut self, values: I) {
        self.values.extend(values.into_iter().map(KeyValue));
    }
}

impl<T: RurealKey> Default for RsSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: RurealKey> PartialEq for RsSet<T> {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl<T: RurealKey> Eq for RsSet<T> {}

impl<T: RurealKey + core::fmt::Debug> core::fmt::Debug for RsSet<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<T: RurealKey> From<HashSet<T>> for RsSet<T> {
    fn from(values: HashSet<T>) -> Self {
        Self {
            values: values.into_iter().map(KeyValue).collect(),
        }
    }
}

impl<T: RurealKey + Ord> From<std::collections::BTreeSet<T>> for RsSet<T> {
    fn from(values: std::collections::BTreeSet<T>) -> Self {
        values.into_iter().collect()
    }
}

impl<T: RurealKey> FromIterator<T> for RsSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self {
            values: iter.into_iter().map(KeyValue).collect(),
        }
    }
}

impl<T: RurealKey> IntoIterator for RsSet<T> {
    type Item = T;
    type IntoIter =
        std::iter::Map<std::collections::hash_set::IntoIter<KeyValue<T>>, fn(KeyValue<T>) -> T>;

    fn into_iter(self) -> Self::IntoIter {
        fn unpack<T>(key: KeyValue<T>) -> T {
            key.into_key()
        }

        self.values.into_iter().map(unpack::<T>)
    }
}

impl<'a, T: RurealKey> IntoIterator for &'a RsSet<T> {
    type Item = &'a T;
    type IntoIter = std::iter::Map<
        std::collections::hash_set::Iter<'a, KeyValue<T>>,
        fn(&'a KeyValue<T>) -> &'a T,
    >;

    fn into_iter(self) -> Self::IntoIter {
        fn unpack<T>(key: &KeyValue<T>) -> &T {
            key.key()
        }

        self.values.iter().map(unpack::<T>)
    }
}

#[cfg(test)]
mod tests {
    use super::{RsMap, RsSet};

    #[test]
    fn float_keys_follow_unreal_hash_semantics() {
        let mut map = RsMap::new();
        map.insert(-0.0_f64, 1);
        map.insert(f64::NAN, 2);
        map.insert(f64::NAN, 3);

        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&0.0), Some(&1));
        assert_eq!(map.get(&-0.0), Some(&1));
        assert_eq!(map.get(&f64::NAN), Some(&3));
        assert!(!map.contains_key(&1.0));
    }

    #[test]
    fn map_and_set_round_trip_standard_operations() {
        let mut map = RsMap::new();
        assert!(map.insert(1, "one").is_none());
        assert_eq!(map.insert(1, "uno"), Some("one"));
        assert_eq!(map.len(), 1);
        assert_eq!(map.get(&1), Some(&"uno"));

        let mut set = RsSet::new();
        assert!(set.insert(1.5_f32));
        assert!(!set.insert(1.5_f32));
        assert!(set.contains(&1.5));
        assert_eq!(set.len(), 1);
        assert!(set.remove(&1.5));
        assert!(set.is_empty());
    }

    #[test]
    fn map_iteration_exposes_owned_keys() {
        let map: RsMap<i32, i32> = RsMap::from_iter([(1, 10), (2, 20)]);
        let mut entries: Vec<(i32, i32)> = map.iter().map(|(k, v)| (*k, *v)).collect();
        entries.sort_unstable();
        assert_eq!(entries, vec![(1, 10), (2, 20)]);
    }

    #[test]
    fn script_enum_keys_compare_by_discriminant() {
        use crate::script::value::ScriptEnum;

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Mode {
            Idle = 1,
            Running = 2,
        }

        impl ScriptEnum for Mode {
            fn from_i64(value: i64) -> Option<Self> {
                match value {
                    1 => Some(Self::Idle),
                    2 => Some(Self::Running),
                    _ => None,
                }
            }

            fn as_i64(&self) -> i64 {
                *self as i64
            }

            fn default_value() -> Self {
                Self::Idle
            }
        }

        let mut map: RsMap<Mode, i32> = RsMap::new();
        map.insert(Mode::Idle, 10);
        map.insert(Mode::Running, 20);
        assert_eq!(map.get(&Mode::Idle), Some(&10));
        assert_eq!(map.get(&Mode::Running), Some(&20));
        assert_eq!(map.len(), 2);
        let mut set: RsSet<Mode> = RsSet::new();
        assert!(set.insert(Mode::Idle));
        assert!(!set.insert(Mode::Idle));
    }

    #[test]
    fn object_and_class_keys_compare_by_identity() {
        use crate::object::UObj;
        use crate::script::class_ref::SubclassOf;

        let mut objects: RsMap<UObj, i32> = RsMap::new();
        assert_eq!(objects.insert(UObj::from_id(7), 1), None);
        assert_eq!(objects.insert(UObj::from_id(7), 2), Some(1));
        assert_eq!(objects.insert(UObj::from_id(8), 3), None);
        assert_eq!(objects.len(), 2);

        let mut classes: RsMap<SubclassOf, i32> = RsMap::new();
        classes.insert(SubclassOf::from_id(3), 9);
        assert_eq!(classes.get(&SubclassOf::from_id(3)), Some(&9));

        let first = unsafe { crate::ObjectPtr::from_raw(0x100 as *mut core::ffi::c_void) };
        let second = unsafe { crate::ObjectPtr::from_raw(0x200 as *mut core::ffi::c_void) };
        assert_ne!(first, second);
        let mut pointers: RsMap<crate::ObjectPtr, i32> = RsMap::new();
        pointers.insert(first, 1);
        pointers.insert(second, 2);
        assert_eq!(pointers.len(), 2);
        assert_eq!(pointers.get(&first), Some(&1));
        assert_eq!(pointers.get(&second), Some(&2));
    }
}
