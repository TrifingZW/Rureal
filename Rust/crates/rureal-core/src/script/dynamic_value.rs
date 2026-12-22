//! 动态反射、变参与委托边界使用的借贷视图与拥有值。
//!
//! 静态生成的属性访问、函数调用和结构体字段访问直接使用类型化 FFI，
//! 只有类型直到运行期才确定的动态路径才经过 [`ScriptValueRef`] /
//! [`ScriptValue`]。借用视图不克隆字符串、容器或嵌套值；拥有值用于返回值、
//! 动态存储与委托载荷。
//!
//! 转换失败一律返回明确错误码，不回退到零值或空值。

use core::cmp::Ordering;
use core::ffi::c_void;
use std::alloc::{Layout, alloc_zeroed, dealloc};

use rureal_sys as sys;

use super::OwnedScriptValue;
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::object::UObj;
use crate::script::container::{RsArray, RsMap, RsSet, RurealKey};
use crate::script::handle::{ObjectId, TypeId};
use crate::script::name::FName;
use crate::script::text::FText;
use crate::script::types::{CallContext, DelegateKind, FfiType, ScriptFfi};

/// 能够自行给出期望会话内 `TypeId` 的 FFI 类型。
///
/// 实现本 trait 的类型可通过 [`ScriptStructRef::decode_typed`] 走带身份校验的解码，
/// 无需手工传递 `TypeId`。恒定的会话内身份用关联常量表达；身份在运行期才确定的
/// 类型应保留 [`ScriptStructRef::decode_with_type_id`] 路径。
pub trait ScriptStructType: ScriptFfi {
    /// 该类型对应的会话内结构体类型身份。
    const TYPE_ID: TypeId;
}

/// 结构体动态值的借用视图。
///
/// `bytes` 是按反射布局编码的不透明字节；`decode` 系列方法会校验字节长度、
/// 对齐与 FFI 类型后再按 [`ScriptFfi`] 解码，禁止 `transmute`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptStructRef<'a> {
    type_id: TypeId,
    bytes: &'a [u8],
}

impl<'a> ScriptStructRef<'a> {
    /// 以类型身份与借用字节构造结构体视图。
    pub const fn new(type_id: TypeId, bytes: &'a [u8]) -> Self {
        Self {
            type_id,
            bytes,
        }
    }

    /// 结构体的会话内类型身份。
    pub const fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// 不透明的结构体字节。
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// 字节长度。
    pub const fn len(&self) -> usize {
        self.bytes.len()
    }

    /// 字节是否为空。
    pub const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// 转换为拥有式动态值。
    pub fn to_owned(&self) -> ScriptValue {
        ScriptValue::Struct {
            type_id: self.type_id,
            bytes: self.bytes.to_vec().into_boxed_slice(),
        }
    }

    /// [`Self::to_owned`] 的别名。
    pub fn to_value(&self) -> ScriptValue {
        self.to_owned()
    }

    /// 按目标 FFI 表示校验布局后解码结构体字节。
    ///
    /// 该方法校验 FFI 类型、最小槽位长度与对齐；它无法验证 `type_id`
    /// 与 `T` 的对应关系。保留此签名与仅校验布局的行为以兼容既有调用方；
    /// 需要身份校验时使用 [`Self::decode_with_type_id`] 或
    /// [`Self::decode_typed`]。
    pub fn decode<T: ScriptFfi>(&self) -> ScriptResult<T> {
        let ffi = T::ffi_type();
        let required = ffi.min_slot_size();
        let length_valid = match fixed_ffi_size(ffi) {
            Some(size) => self.bytes.len() == size,
            None => self.bytes.len() >= required,
        };
        if !length_valid {
            return Err(conversion_failed_error(
                ffi.name(),
                "StructBytes",
                format!(
                    "struct byte length {} does not match {} (required {required})",
                    self.bytes.len(),
                    ffi.name()
                ),
            ));
        }

        let scratch = AlignedBytes::new(self.bytes, ffi.align())?;
        let context = CallContext::new().with_slot_size(self.bytes.len()).with_expected(ffi);
        // SAFETY: scratch is non-null, aligned to `ffi.align()`, and holds
        // `self.bytes.len()` initialized readable bytes.
        let decoded = unsafe { T::from_ptr(scratch.as_ptr(), &context) };
        decoded.map_err(|error| {
            let message = error
                .context()
                .map(|context| context.message.as_str())
                .filter(|message| !message.is_empty())
                .unwrap_or_else(|| error.code().as_str());
            conversion_failed_error(
                ffi.name(),
                "StructBytes",
                format!("typed struct decode failed: {message}"),
            )
        })
    }

    /// 校验类型身份后再按目标 FFI 表示解码结构体字节。
    ///
    /// `expected_type_id` 由调用方显式提供，供身份在运行期才确定的调用方使用；
    /// 类型自身可确定身份时优先使用 [`Self::decode_typed`]。
    pub fn decode_with_type_id<T: ScriptFfi>(&self, expected_type_id: TypeId) -> ScriptResult<T> {
        self.decode_checked::<T>(expected_type_id)
    }

    /// 按类型自身声明的 `TypeId` 校验身份后解码结构体字节。
    ///
    /// 身份不匹配时返回 [`ScriptErrorCode::TypeMismatch`]，不会解码或产生值；
    /// 身份匹配但字节布局无效时返回 [`ScriptErrorCode::ConversionFailed`]。
    pub fn decode_typed<T: ScriptStructType>(&self) -> ScriptResult<T> {
        self.decode_checked::<T>(T::TYPE_ID)
    }

    fn decode_checked<T: ScriptFfi>(&self, expected_type_id: TypeId) -> ScriptResult<T> {
        if self.type_id != expected_type_id {
            return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
                .with_context(format!(
                    "struct type id mismatch: expected {}, found {}",
                    expected_type_id.raw(),
                    self.type_id.raw()
                ))
                .with_types(
                    format!("TypeId({})", expected_type_id.raw()),
                    format!("TypeId({})", self.type_id.raw()),
                ));
        }
        self.decode::<T>()
    }
}

fn fixed_ffi_size(ffi: FfiType) -> Option<usize> {
    match ffi {
        FfiType::StructBytes {
            size,
            ..
        } => Some(size),
        FfiType::Unit => Some(0),
        FfiType::Bool => Some(1),
        FfiType::Scalar(kind) => Some(kind.size()),
        FfiType::ObjectId(_) => Some(8),
        _ => None,
    }
}

/// 借用视图所需的对齐临时缓冲；析构时释放。
struct AlignedBytes {
    ptr: *mut u8,
    layout: Layout,
}

impl AlignedBytes {
    fn new(bytes: &[u8], align: usize) -> ScriptResult<Self> {
        let align = align.max(1);
        let size = bytes.len().max(1);
        let layout = Layout::from_size_align(size, align).map_err(|_| {
            conversion_failed_error(
                "StructBytes",
                "StructBytes",
                format!("invalid aligned layout: size {size}, align {align}"),
            )
        })?;
        // SAFETY: layout has non-zero size; alloc_zeroed returns null on failure.
        let ptr = unsafe { alloc_zeroed(layout) };
        if ptr.is_null() {
            return Err(conversion_failed_error(
                "StructBytes",
                "StructBytes",
                "failed to allocate aligned struct buffer",
            ));
        }
        let scratch = Self {
            ptr,
            layout,
        };
        if !bytes.is_empty() {
            // SAFETY: destination is valid for `bytes.len()` writes and does
            // not overlap the source slice.
            unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), scratch.ptr, bytes.len()) };
        }
        Ok(scratch)
    }

    fn as_ptr(&self) -> *const c_void {
        self.ptr.cast()
    }
}

impl Drop for AlignedBytes {
    fn drop(&mut self) {
        // SAFETY: `ptr` was allocated with exactly `self.layout`.
        unsafe { dealloc(self.ptr, self.layout) };
    }
}

/// 动态数组的借用视图。
#[derive(Clone, Copy)]
pub struct ScriptArrayRef<'a> {
    source: ScriptArrayRefSource<'a>,
}

#[derive(Clone, Copy)]
enum ScriptArrayRefSource<'a> {
    Values(&'a [ScriptValue]),
    Refs(&'a [ScriptValueRef<'a>]),
}

impl<'a> ScriptArrayRef<'a> {
    /// 借用拥有式数组元素。
    pub const fn from_values(values: &'a [ScriptValue]) -> Self {
        Self {
            source: ScriptArrayRefSource::Values(values),
        }
    }

    /// 借用已有的元素视图切片。
    pub const fn from_refs(values: &'a [ScriptValueRef<'a>]) -> Self {
        Self {
            source: ScriptArrayRefSource::Refs(values),
        }
    }

    /// 元素数量。
    pub const fn len(&self) -> usize {
        match self.source {
            ScriptArrayRefSource::Values(values) => values.len(),
            ScriptArrayRefSource::Refs(values) => values.len(),
        }
    }

    /// 是否为空数组。
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 按索引取得元素视图。
    pub fn get(self, index: usize) -> Option<ScriptValueRef<'a>> {
        match self.source {
            ScriptArrayRefSource::Values(values) => values.get(index).map(ScriptValue::to_ref),
            ScriptArrayRefSource::Refs(values) => values.get(index).copied(),
        }
    }

    /// 顺序遍历元素视图。
    pub fn iter(self) -> ScriptArrayIter<'a> {
        ScriptArrayIter {
            inner: match self.source {
                ScriptArrayRefSource::Values(values) => ScriptArrayIterInner::Values(values.iter()),
                ScriptArrayRefSource::Refs(values) => ScriptArrayIterInner::Refs(values.iter()),
            },
        }
    }

    /// 转换为拥有式动态数组值。
    pub fn to_owned(&self) -> ScriptValue {
        ScriptValue::Array(self.iter().map(|value| value.to_owned()).collect())
    }

    /// [`Self::to_owned`] 的别名。
    pub fn to_value(&self) -> ScriptValue {
        self.to_owned()
    }
}

impl PartialEq for ScriptArrayRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl core::fmt::Debug for ScriptArrayRef<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

/// [`ScriptArrayRef`] 的顺序迭代器。
pub struct ScriptArrayIter<'a> {
    inner: ScriptArrayIterInner<'a>,
}

enum ScriptArrayIterInner<'a> {
    Values(core::slice::Iter<'a, ScriptValue>),
    Refs(core::slice::Iter<'a, ScriptValueRef<'a>>),
}

impl<'a> Iterator for ScriptArrayIter<'a> {
    type Item = ScriptValueRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.inner {
            ScriptArrayIterInner::Values(iter) => iter.next().map(ScriptValue::to_ref),
            ScriptArrayIterInner::Refs(iter) => iter.next().copied(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.inner {
            ScriptArrayIterInner::Values(iter) => iter.size_hint(),
            ScriptArrayIterInner::Refs(iter) => iter.size_hint(),
        }
    }
}

impl ExactSizeIterator for ScriptArrayIter<'_> {}

impl<'a> IntoIterator for ScriptArrayRef<'a> {
    type Item = ScriptValueRef<'a>;
    type IntoIter = ScriptArrayIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// 动态映射的借用视图；条目顺序与拥有值中的顺序一致。
#[derive(Clone, Copy)]
pub struct ScriptMapRef<'a> {
    source: ScriptMapRefSource<'a>,
}

#[derive(Clone, Copy)]
enum ScriptMapRefSource<'a> {
    Values(&'a [(ScriptValue, ScriptValue)]),
    Refs(&'a [(ScriptValueRef<'a>, ScriptValueRef<'a>)]),
}

impl<'a> ScriptMapRef<'a> {
    /// 借用拥有式映射条目。
    pub const fn from_values(entries: &'a [(ScriptValue, ScriptValue)]) -> Self {
        Self {
            source: ScriptMapRefSource::Values(entries),
        }
    }

    /// 借用已有的键值视图切片。
    pub const fn from_refs(entries: &'a [(ScriptValueRef<'a>, ScriptValueRef<'a>)]) -> Self {
        Self {
            source: ScriptMapRefSource::Refs(entries),
        }
    }

    /// 条目数量。
    pub const fn len(&self) -> usize {
        match self.source {
            ScriptMapRefSource::Values(entries) => entries.len(),
            ScriptMapRefSource::Refs(entries) => entries.len(),
        }
    }

    /// 是否为空映射。
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 按视图相等性查找键对应的值。
    pub fn get(self, key: impl Into<ScriptValueRef<'a>>) -> Option<ScriptValueRef<'a>> {
        let key = key.into();
        self.iter().find(|(candidate, _)| *candidate == key).map(|(_, value)| value)
    }

    /// 顺序遍历键值视图。
    pub fn iter(self) -> ScriptMapIter<'a> {
        ScriptMapIter {
            inner: match self.source {
                ScriptMapRefSource::Values(entries) => ScriptMapIterInner::Values(entries.iter()),
                ScriptMapRefSource::Refs(entries) => ScriptMapIterInner::Refs(entries.iter()),
            },
        }
    }

    /// 转换为拥有式动态映射值，保留当前条目顺序。
    pub fn to_owned(&self) -> ScriptValue {
        ScriptValue::Map(
            self.iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect(),
        )
    }

    /// [`Self::to_owned`] 的别名。
    pub fn to_value(&self) -> ScriptValue {
        self.to_owned()
    }
}

impl PartialEq for ScriptMapRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl core::fmt::Debug for ScriptMapRef<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

/// [`ScriptMapRef`] 的顺序迭代器。
pub struct ScriptMapIter<'a> {
    inner: ScriptMapIterInner<'a>,
}

enum ScriptMapIterInner<'a> {
    Values(core::slice::Iter<'a, (ScriptValue, ScriptValue)>),
    Refs(core::slice::Iter<'a, (ScriptValueRef<'a>, ScriptValueRef<'a>)>),
}

impl<'a> Iterator for ScriptMapIter<'a> {
    type Item = (ScriptValueRef<'a>, ScriptValueRef<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.inner {
            ScriptMapIterInner::Values(iter) => {
                iter.next().map(|(key, value)| (key.to_ref(), value.to_ref()))
            }
            ScriptMapIterInner::Refs(iter) => iter.next().copied(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.inner {
            ScriptMapIterInner::Values(iter) => iter.size_hint(),
            ScriptMapIterInner::Refs(iter) => iter.size_hint(),
        }
    }
}

impl ExactSizeIterator for ScriptMapIter<'_> {}

impl<'a> IntoIterator for ScriptMapRef<'a> {
    type Item = (ScriptValueRef<'a>, ScriptValueRef<'a>);
    type IntoIter = ScriptMapIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// 动态集合的借用视图；元素顺序与拥有值中的顺序一致。
#[derive(Clone, Copy)]
pub struct ScriptSetRef<'a> {
    source: ScriptSetRefSource<'a>,
}

#[derive(Clone, Copy)]
enum ScriptSetRefSource<'a> {
    Values(&'a [ScriptValue]),
    Refs(&'a [ScriptValueRef<'a>]),
}

impl<'a> ScriptSetRef<'a> {
    /// 借用拥有式集合元素。
    pub const fn from_values(values: &'a [ScriptValue]) -> Self {
        Self {
            source: ScriptSetRefSource::Values(values),
        }
    }

    /// 借用已有的元素视图切片。
    pub const fn from_refs(values: &'a [ScriptValueRef<'a>]) -> Self {
        Self {
            source: ScriptSetRefSource::Refs(values),
        }
    }

    /// 元素数量。
    pub const fn len(&self) -> usize {
        match self.source {
            ScriptSetRefSource::Values(values) => values.len(),
            ScriptSetRefSource::Refs(values) => values.len(),
        }
    }

    /// 是否为空集合。
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 按视图相等性判断集合是否包含元素。
    pub fn contains(self, value: impl Into<ScriptValueRef<'a>>) -> bool {
        let value = value.into();
        self.iter().any(|candidate| candidate == value)
    }

    /// 顺序遍历元素视图。
    pub fn iter(self) -> ScriptSetIter<'a> {
        ScriptSetIter {
            inner: match self.source {
                ScriptSetRefSource::Values(values) => ScriptSetIterInner::Values(values.iter()),
                ScriptSetRefSource::Refs(values) => ScriptSetIterInner::Refs(values.iter()),
            },
        }
    }

    /// 转换为拥有式动态集合值，保留当前元素顺序。
    pub fn to_owned(&self) -> ScriptValue {
        ScriptValue::Set(self.iter().map(|value| value.to_owned()).collect())
    }

    /// [`Self::to_owned`] 的别名。
    pub fn to_value(&self) -> ScriptValue {
        self.to_owned()
    }
}

impl PartialEq for ScriptSetRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl core::fmt::Debug for ScriptSetRef<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

/// [`ScriptSetRef`] 的顺序迭代器。
pub struct ScriptSetIter<'a> {
    inner: ScriptSetIterInner<'a>,
}

enum ScriptSetIterInner<'a> {
    Values(core::slice::Iter<'a, ScriptValue>),
    Refs(core::slice::Iter<'a, ScriptValueRef<'a>>),
}

impl<'a> Iterator for ScriptSetIter<'a> {
    type Item = ScriptValueRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.inner {
            ScriptSetIterInner::Values(iter) => iter.next().map(ScriptValue::to_ref),
            ScriptSetIterInner::Refs(iter) => iter.next().copied(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.inner {
            ScriptSetIterInner::Values(iter) => iter.size_hint(),
            ScriptSetIterInner::Refs(iter) => iter.size_hint(),
        }
    }
}

impl ExactSizeIterator for ScriptSetIter<'_> {}

impl<'a> IntoIterator for ScriptSetRef<'a> {
    type Item = ScriptValueRef<'a>;
    type IntoIter = ScriptSetIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// 动态可选值的借用视图。
///
/// 视图可以借自拥有式 [`ScriptValue`] 或已有的 [`ScriptValueRef`]。
#[derive(Clone, Copy)]
pub struct ScriptOptionalRef<'a> {
    source: Option<ScriptOptionalSource<'a>>,
}

#[derive(Clone, Copy)]
enum ScriptOptionalSource<'a> {
    Value(&'a ScriptValue),
    Ref(&'a ScriptValueRef<'a>),
}

impl<'a> ScriptOptionalRef<'a> {
    /// 未设置的借用视图。
    pub const fn none() -> Self {
        Self {
            source: None,
        }
    }

    /// 借用拥有式值的 `Some` 内容。
    pub const fn some_value(value: &'a ScriptValue) -> Self {
        Self {
            source: Some(ScriptOptionalSource::Value(value)),
        }
    }

    /// 借用已有视图的 `Some` 内容。
    pub const fn some_ref(value: &'a ScriptValueRef<'a>) -> Self {
        Self {
            source: Some(ScriptOptionalSource::Ref(value)),
        }
    }

    /// 是否已设置。
    pub const fn is_some(&self) -> bool {
        self.source.is_some()
    }

    /// 是否未设置。
    pub const fn is_none(&self) -> bool {
        self.source.is_none()
    }

    /// 取得内部值的借用视图。
    pub fn get(&self) -> Option<ScriptValueRef<'a>> {
        match self.source {
            Some(ScriptOptionalSource::Value(value)) => Some(value.to_ref()),
            Some(ScriptOptionalSource::Ref(value)) => Some(*value),
            None => None,
        }
    }

    /// [`Self::get`] 的别名。
    pub fn into_option(&self) -> Option<ScriptValueRef<'a>> {
        self.get()
    }

    /// 转换为拥有式动态可选值。
    pub fn to_owned(&self) -> ScriptValue {
        ScriptValue::Optional(self.get().map(|value| Box::new(value.to_owned())))
    }

    /// [`Self::to_owned`] 的别名。
    pub fn to_value(&self) -> ScriptValue {
        self.to_owned()
    }
}

impl PartialEq for ScriptOptionalRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl core::fmt::Debug for ScriptOptionalRef<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_tuple("ScriptOptionalRef").field(&self.get()).finish()
    }
}

/// 委托中的单个绑定目标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegateBinding {
    /// 目标对象 id；0 表示空目标。
    pub object: ObjectId,
    /// 目标函数名。
    pub function: String,
}

impl DelegateBinding {
    /// 构造一个委托绑定目标。
    pub fn new(object: ObjectId, function: impl Into<String>) -> Self {
        Self {
            object,
            function: function.into(),
        }
    }
}

/// 委托绑定目标的借用视图。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelegateBindingRef<'a> {
    /// 目标对象 id；0 表示空目标。
    pub object: ObjectId,
    /// 借用的目标函数名。
    pub function: &'a str,
}

/// 拥有式委托载荷。
///
/// 仅表示委托种类与绑定目标列表（对象 id + 函数名）；原生 thunk 指针
/// 与调用实参不属于该载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegateValue {
    /// 委托种类。
    pub kind: DelegateKind,
    /// 按顺序保存的绑定目标。
    pub bindings: Vec<DelegateBinding>,
}

impl DelegateValue {
    /// 创建空委托载荷。
    pub fn new(kind: DelegateKind) -> Self {
        Self {
            kind,
            bindings: Vec::new(),
        }
    }

    /// 以绑定目标列表创建委托载荷。
    pub fn from_bindings(kind: DelegateKind, bindings: Vec<DelegateBinding>) -> Self {
        Self {
            kind,
            bindings,
        }
    }

    /// 追加一个绑定目标。
    pub fn push_binding(&mut self, object: ObjectId, function: impl Into<String>) {
        self.bindings.push(DelegateBinding::new(object, function));
    }

    /// 借用为委托载荷视图。
    pub fn to_ref(&self) -> DelegateValueRef<'_> {
        DelegateValueRef::from_value(self)
    }
}

/// 委托载荷的借用视图。
#[derive(Clone, Copy)]
pub struct DelegateValueRef<'a> {
    kind: DelegateKind,
    bindings: DelegateBindingsSource<'a>,
}

#[derive(Clone, Copy)]
enum DelegateBindingsSource<'a> {
    Owned(&'a [DelegateBinding]),
    Refs(&'a [DelegateBindingRef<'a>]),
}

impl<'a> DelegateValueRef<'a> {
    /// 借用拥有式委托载荷。
    pub const fn from_value(value: &'a DelegateValue) -> Self {
        Self {
            kind: value.kind,
            bindings: DelegateBindingsSource::Owned(value.bindings.as_slice()),
        }
    }

    /// 借用拥有式绑定切片。
    pub const fn from_parts(kind: DelegateKind, bindings: &'a [DelegateBinding]) -> Self {
        Self {
            kind,
            bindings: DelegateBindingsSource::Owned(bindings),
        }
    }

    /// 借用已有的绑定视图切片。
    pub const fn from_refs(kind: DelegateKind, bindings: &'a [DelegateBindingRef<'a>]) -> Self {
        Self {
            kind,
            bindings: DelegateBindingsSource::Refs(bindings),
        }
    }

    /// 无绑定目标的委托视图。
    pub const fn empty(kind: DelegateKind) -> Self {
        Self {
            kind,
            bindings: DelegateBindingsSource::Owned(&[]),
        }
    }

    /// 委托种类。
    pub const fn kind(&self) -> DelegateKind {
        self.kind
    }

    /// 绑定目标数量。
    pub const fn len(&self) -> usize {
        match self.bindings {
            DelegateBindingsSource::Owned(bindings) => bindings.len(),
            DelegateBindingsSource::Refs(bindings) => bindings.len(),
        }
    }

    /// 是否没有绑定目标。
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 顺序遍历绑定目标视图。
    pub fn bindings(self) -> DelegateBindingsIter<'a> {
        DelegateBindingsIter {
            inner: match self.bindings {
                DelegateBindingsSource::Owned(bindings) => {
                    DelegateBindingsIterInner::Owned(bindings.iter())
                }
                DelegateBindingsSource::Refs(bindings) => {
                    DelegateBindingsIterInner::Refs(bindings.iter())
                }
            },
        }
    }

    /// 转换为拥有式委托载荷。
    pub fn to_owned(&self) -> DelegateValue {
        DelegateValue {
            kind: self.kind,
            bindings: self
                .bindings()
                .map(|binding| DelegateBinding::new(binding.object, binding.function))
                .collect(),
        }
    }

    /// [`Self::to_owned`] 的别名。
    pub fn to_value(&self) -> DelegateValue {
        self.to_owned()
    }
}

impl PartialEq for DelegateValueRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.bindings().eq(other.bindings())
    }
}

impl core::fmt::Debug for DelegateValueRef<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("DelegateValueRef")
            .field("kind", &self.kind)
            .field("bindings", &self.bindings().collect::<Vec<_>>())
            .finish()
    }
}

/// [`DelegateValueRef`] 的绑定顺序迭代器。
pub struct DelegateBindingsIter<'a> {
    inner: DelegateBindingsIterInner<'a>,
}

enum DelegateBindingsIterInner<'a> {
    Owned(core::slice::Iter<'a, DelegateBinding>),
    Refs(core::slice::Iter<'a, DelegateBindingRef<'a>>),
}

impl<'a> Iterator for DelegateBindingsIter<'a> {
    type Item = DelegateBindingRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.inner {
            DelegateBindingsIterInner::Owned(iter) => {
                iter.next().map(|binding| DelegateBindingRef {
                    object: binding.object,
                    function: binding.function.as_str(),
                })
            }
            DelegateBindingsIterInner::Refs(iter) => iter.next().copied(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.inner {
            DelegateBindingsIterInner::Owned(iter) => iter.size_hint(),
            DelegateBindingsIterInner::Refs(iter) => iter.size_hint(),
        }
    }
}

impl ExactSizeIterator for DelegateBindingsIter<'_> {}

impl<'a> IntoIterator for DelegateValueRef<'a> {
    type Item = DelegateBindingRef<'a>;
    type IntoIter = DelegateBindingsIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.bindings()
    }
}

/// 变参调用、反射参数读取与委托派发使用的借用动态值。
///
/// 借用视图不克隆字符串与容器内容；拥有式 [`ScriptValue`] 是它对应的
/// 拥有形式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScriptValueRef<'a> {
    /// 布尔值。
    Bool(bool),
    /// 有符号 8 位整数。
    Int8(i8),
    /// 有符号 16 位整数。
    Int16(i16),
    /// 有符号 32 位整数。
    Int32(i32),
    /// 有符号 64 位整数。
    Int64(i64),
    /// 无符号 8 位整数。
    UInt8(u8),
    /// 无符号 16 位整数。
    UInt16(u16),
    /// 无符号 32 位整数。
    UInt32(u32),
    /// 无符号 64 位整数。
    UInt64(u64),
    /// 32 位浮点数。
    Float(f32),
    /// 64 位浮点数。
    Double(f64),
    /// 借用的 UTF-8 字符串。
    String(&'a str),
    /// 借用的反射名称。
    Name(&'a FName),
    /// 借用的反射文本。
    Text(&'a FText),
    /// 对象 id。
    Object(ObjectId),
    /// 借用的结构体类型身份与字节。
    Struct(ScriptStructRef<'a>),
    /// 借用的数组视图。
    Array(ScriptArrayRef<'a>),
    /// 借用的映射视图。
    Map(ScriptMapRef<'a>),
    /// 借用的集合视图。
    Set(ScriptSetRef<'a>),
    /// 借用的可选值视图。
    Optional(ScriptOptionalRef<'a>),
    /// 借用的委托载荷视图。
    Delegate(DelegateValueRef<'a>),
}

/// 动态边界的拥有值（返回值、动态容器存储与委托载荷）。
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptValue {
    /// 布尔值。
    Bool(bool),
    /// 有符号 8 位整数。
    Int8(i8),
    /// 有符号 16 位整数。
    Int16(i16),
    /// 有符号 32 位整数。
    Int32(i32),
    /// 有符号 64 位整数。
    Int64(i64),
    /// 无符号 8 位整数。
    UInt8(u8),
    /// 无符号 16 位整数。
    UInt16(u16),
    /// 无符号 32 位整数。
    UInt32(u32),
    /// 无符号 64 位整数。
    UInt64(u64),
    /// 32 位浮点数。
    Float(f32),
    /// 64 位浮点数。
    Double(f64),
    /// 拥有的 UTF-8 字符串。
    String(String),
    /// 拥有的反射名称。
    Name(FName),
    /// 拥有的反射文本。
    Text(FText),
    /// 对象 id。
    ///
    /// 仅保存 id，不持有宿主强引用；需要拥有式存活保证时使用
    /// `OwnedScriptObject` 或 [`Self::acquire_object`]。
    Object(ObjectId),
    /// 结构体类型身份与对齐字节。
    Struct {
        /// 会话内结构体类型身份。
        type_id: TypeId,
        /// 不透明结构体字节。
        bytes: Box<[u8]>,
    },
    /// 拥有的动态数组。
    Array(Vec<ScriptValue>),
    /// 拥有的动态映射，保持条目顺序。
    Map(Vec<(ScriptValue, ScriptValue)>),
    /// 拥有的动态集合，保持元素顺序。
    Set(Vec<ScriptValue>),
    /// 拥有的动态可选值。
    Optional(Option<Box<ScriptValue>>),
    /// 拥有的委托载荷。
    Delegate(DelegateValue),
}

fn mismatch_error(expected: &'static str, actual: &'static str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::TypeMismatch)
        .with_context(format!("expected {expected} value, found {actual}"))
        .with_types(expected, actual)
}

fn conversion_failed_error(
    expected: &'static str,
    actual: &'static str,
    message: impl Into<String>,
) -> ScriptError {
    ScriptError::new(ScriptErrorCode::ConversionFailed)
        .with_context(message)
        .with_types(expected, actual)
}

fn with_position_context(error: ScriptError, description: &str, index: usize) -> ScriptError {
    let message = match error.context() {
        Some(context) if !context.message.is_empty() => {
            format!("{description} {index}: {}", context.message)
        }
        _ => format!("{description} {index} conversion failed"),
    };
    error.with_context(message)
}

impl<'a> ScriptValueRef<'a> {
    /// 动态变体的稳定名称。
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "Bool",
            Self::Int8(_) => "Int8",
            Self::Int16(_) => "Int16",
            Self::Int32(_) => "Int32",
            Self::Int64(_) => "Int64",
            Self::UInt8(_) => "UInt8",
            Self::UInt16(_) => "UInt16",
            Self::UInt32(_) => "UInt32",
            Self::UInt64(_) => "UInt64",
            Self::Float(_) => "Float",
            Self::Double(_) => "Double",
            Self::String(_) => "String",
            Self::Name(_) => "Name",
            Self::Text(_) => "Text",
            Self::Object(_) => "Object",
            Self::Struct(_) => "Struct",
            Self::Array(_) => "Array",
            Self::Map(_) => "Map",
            Self::Set(_) => "Set",
            Self::Optional(_) => "Optional",
            Self::Delegate(_) => "Delegate",
        }
    }

    /// 转换为拥有式动态值，克隆字符串、容器与嵌套值。
    pub fn to_owned(&self) -> ScriptValue {
        match *self {
            Self::Bool(value) => ScriptValue::Bool(value),
            Self::Int8(value) => ScriptValue::Int8(value),
            Self::Int16(value) => ScriptValue::Int16(value),
            Self::Int32(value) => ScriptValue::Int32(value),
            Self::Int64(value) => ScriptValue::Int64(value),
            Self::UInt8(value) => ScriptValue::UInt8(value),
            Self::UInt16(value) => ScriptValue::UInt16(value),
            Self::UInt32(value) => ScriptValue::UInt32(value),
            Self::UInt64(value) => ScriptValue::UInt64(value),
            Self::Float(value) => ScriptValue::Float(value),
            Self::Double(value) => ScriptValue::Double(value),
            Self::String(value) => ScriptValue::String(value.to_owned()),
            Self::Name(value) => ScriptValue::Name(value.clone()),
            Self::Text(value) => ScriptValue::Text(value.clone()),
            Self::Object(value) => ScriptValue::Object(value),
            Self::Struct(value) => value.to_owned(),
            Self::Array(value) => value.to_owned(),
            Self::Map(value) => value.to_owned(),
            Self::Set(value) => value.to_owned(),
            Self::Optional(value) => value.to_owned(),
            Self::Delegate(value) => ScriptValue::Delegate(value.to_owned()),
        }
    }

    /// 消费借用视图并转换为拥有式动态值；等价于 [`Self::to_owned`]。
    pub fn into_owned(self) -> ScriptValue {
        self.to_owned()
    }

    /// [`Self::to_owned`] 的别名。
    pub fn to_value(self) -> ScriptValue {
        self.to_owned()
    }

    /// 提取布尔值；其他变体返回 `TypeMismatch`。
    pub fn as_bool(&self) -> ScriptResult<bool> {
        match *self {
            Self::Bool(value) => Ok(value),
            other => Err(mismatch_error("Bool", other.variant_name())),
        }
    }

    fn integer_i128(&self) -> Option<i128> {
        match *self {
            Self::Int8(value) => Some(i128::from(value)),
            Self::Int16(value) => Some(i128::from(value)),
            Self::Int32(value) => Some(i128::from(value)),
            Self::Int64(value) => Some(i128::from(value)),
            Self::UInt8(value) => Some(i128::from(value)),
            Self::UInt16(value) => Some(i128::from(value)),
            Self::UInt32(value) => Some(i128::from(value)),
            Self::UInt64(value) => Some(i128::from(value)),
            _ => None,
        }
    }

    fn as_signed(&self, expected: &'static str) -> ScriptResult<i64> {
        let Some(value) = self.integer_i128() else {
            return Err(mismatch_error(expected, self.variant_name()));
        };
        i64::try_from(value).map_err(|_| {
            conversion_failed_error(
                expected,
                self.variant_name(),
                format!("integer {value} does not fit in {expected}"),
            )
        })
    }

    fn as_unsigned(&self, expected: &'static str) -> ScriptResult<u64> {
        let Some(value) = self.integer_i128() else {
            return Err(mismatch_error(expected, self.variant_name()));
        };
        u64::try_from(value).map_err(|_| {
            conversion_failed_error(
                expected,
                self.variant_name(),
                format!("integer {value} does not fit in {expected}"),
            )
        })
    }

    fn as_narrow_signed<T>(
        &self,
        expected: &'static str,
        convert: impl FnOnce(i128) -> Option<T>,
    ) -> ScriptResult<T> {
        let Some(value) = self.integer_i128() else {
            return Err(mismatch_error(expected, self.variant_name()));
        };
        convert(value).ok_or_else(|| {
            conversion_failed_error(
                expected,
                self.variant_name(),
                format!("integer {value} does not fit in {expected}"),
            )
        })
    }

    fn as_narrow_unsigned<T>(
        &self,
        expected: &'static str,
        convert: impl FnOnce(i128) -> Option<T>,
    ) -> ScriptResult<T> {
        let Some(value) = self.integer_i128() else {
            return Err(mismatch_error(expected, self.variant_name()));
        };
        convert(value).ok_or_else(|| {
            conversion_failed_error(
                expected,
                self.variant_name(),
                format!("integer {value} does not fit in {expected}"),
            )
        })
    }

    /// 提取可无损表示为目标宽度的有符号整数。
    pub fn as_i8(&self) -> ScriptResult<i8> {
        self.as_narrow_signed("Int8", |value| i8::try_from(value).ok())
    }

    /// 提取可无损表示为目标宽度的有符号整数。
    pub fn as_i16(&self) -> ScriptResult<i16> {
        self.as_narrow_signed("Int16", |value| i16::try_from(value).ok())
    }

    /// 提取可无损表示为目标宽度的有符号整数。
    pub fn as_i32(&self) -> ScriptResult<i32> {
        self.as_narrow_signed("Int32", |value| i32::try_from(value).ok())
    }

    /// 提取可无损表示为 `i64` 的整数。
    pub fn as_i64(&self) -> ScriptResult<i64> {
        self.as_signed("Int64")
    }

    /// 提取可无损表示为目标宽度的无符号整数。
    pub fn as_u8(&self) -> ScriptResult<u8> {
        self.as_narrow_unsigned("UInt8", |value| u8::try_from(value).ok())
    }

    /// 提取可无损表示为目标宽度的无符号整数。
    pub fn as_u16(&self) -> ScriptResult<u16> {
        self.as_narrow_unsigned("UInt16", |value| u16::try_from(value).ok())
    }

    /// 提取可无损表示为目标宽度的无符号整数。
    pub fn as_u32(&self) -> ScriptResult<u32> {
        self.as_narrow_unsigned("UInt32", |value| u32::try_from(value).ok())
    }

    /// 提取可无损表示为 `u64` 的非负整数。
    pub fn as_u64(&self) -> ScriptResult<u64> {
        self.as_unsigned("UInt64")
    }

    /// 提取 32 位浮点数；`Double` 仅在其值可精确表示为 `f32` 时接受。
    pub fn as_f32(&self) -> ScriptResult<f32> {
        match *self {
            Self::Float(value) => Ok(value),
            Self::Double(value) => {
                let narrowed = value as f32;
                let exact = if value.is_nan() {
                    narrowed.is_nan()
                } else if value.is_infinite() {
                    narrowed == value as f32
                } else {
                    f64::from(narrowed) == value && f64::from(narrowed).to_bits() == value.to_bits()
                };
                if exact {
                    Ok(narrowed)
                } else {
                    Err(conversion_failed_error(
                        "Float",
                        self.variant_name(),
                        format!("double {value} cannot be represented exactly as Float"),
                    ))
                }
            }
            other => Err(mismatch_error("Float", other.variant_name())),
        }
    }

    /// 提取 64 位浮点数；`Float` 无损提升。
    pub fn as_f64(&self) -> ScriptResult<f64> {
        match *self {
            Self::Float(value) => Ok(f64::from(value)),
            Self::Double(value) => Ok(value),
            other => Err(mismatch_error("Double", other.variant_name())),
        }
    }

    /// 提取借用的 UTF-8 字符串；`Name` 与 `Text` 需使用各自的访问器。
    pub fn as_str(&self) -> ScriptResult<&'a str> {
        match *self {
            Self::String(value) => Ok(value),
            other => Err(mismatch_error("String", other.variant_name())),
        }
    }

    /// 提取借用的名称。
    pub fn as_name(&self) -> ScriptResult<&'a FName> {
        match *self {
            Self::Name(value) => Ok(value),
            other => Err(mismatch_error("Name", other.variant_name())),
        }
    }

    /// 提取借用的文本。
    pub fn as_text(&self) -> ScriptResult<&'a FText> {
        match *self {
            Self::Text(value) => Ok(value),
            other => Err(mismatch_error("Text", other.variant_name())),
        }
    }

    /// 提取对象 id。
    pub fn as_object(&self) -> ScriptResult<ObjectId> {
        match *self {
            Self::Object(value) => Ok(value),
            other => Err(mismatch_error("Object", other.variant_name())),
        }
    }

    /// 提取结构体借用视图。
    pub fn as_struct(&self) -> ScriptResult<ScriptStructRef<'a>> {
        match *self {
            Self::Struct(value) => Ok(value),
            other => Err(mismatch_error("Struct", other.variant_name())),
        }
    }

    /// 提取结构体不透明字节。
    pub fn as_struct_bytes(&self) -> ScriptResult<&'a [u8]> {
        self.as_struct().map(|value| value.bytes())
    }

    /// 提取结构体会话内类型身份。
    pub fn as_struct_type_id(&self) -> ScriptResult<TypeId> {
        self.as_struct().map(|value| value.type_id())
    }

    /// 提取数组借用视图。
    pub fn as_array(&self) -> ScriptResult<ScriptArrayRef<'a>> {
        match *self {
            Self::Array(value) => Ok(value),
            other => Err(mismatch_error("Array", other.variant_name())),
        }
    }

    /// 提取映射借用视图。
    pub fn as_map(&self) -> ScriptResult<ScriptMapRef<'a>> {
        match *self {
            Self::Map(value) => Ok(value),
            other => Err(mismatch_error("Map", other.variant_name())),
        }
    }

    /// 提取集合借用视图。
    pub fn as_set(&self) -> ScriptResult<ScriptSetRef<'a>> {
        match *self {
            Self::Set(value) => Ok(value),
            other => Err(mismatch_error("Set", other.variant_name())),
        }
    }

    /// 提取可选值借用视图。
    pub fn as_optional(&self) -> ScriptResult<ScriptOptionalRef<'a>> {
        match *self {
            Self::Optional(value) => Ok(value),
            other => Err(mismatch_error("Optional", other.variant_name())),
        }
    }

    /// 提取委托载荷借用视图。
    pub fn as_delegate(&self) -> ScriptResult<DelegateValueRef<'a>> {
        match *self {
            Self::Delegate(value) => Ok(value),
            other => Err(mismatch_error("Delegate", other.variant_name())),
        }
    }
}

impl ScriptValue {
    /// 动态变体的稳定名称。
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "Bool",
            Self::Int8(_) => "Int8",
            Self::Int16(_) => "Int16",
            Self::Int32(_) => "Int32",
            Self::Int64(_) => "Int64",
            Self::UInt8(_) => "UInt8",
            Self::UInt16(_) => "UInt16",
            Self::UInt32(_) => "UInt32",
            Self::UInt64(_) => "UInt64",
            Self::Float(_) => "Float",
            Self::Double(_) => "Double",
            Self::String(_) => "String",
            Self::Name(_) => "Name",
            Self::Text(_) => "Text",
            Self::Object(_) => "Object",
            Self::Struct {
                ..
            } => "Struct",
            Self::Array(_) => "Array",
            Self::Map(_) => "Map",
            Self::Set(_) => "Set",
            Self::Optional(_) => "Optional",
            Self::Delegate(_) => "Delegate",
        }
    }

    /// 借用为动态值视图，不克隆内容。
    pub fn to_ref(&self) -> ScriptValueRef<'_> {
        match self {
            Self::Bool(value) => ScriptValueRef::Bool(*value),
            Self::Int8(value) => ScriptValueRef::Int8(*value),
            Self::Int16(value) => ScriptValueRef::Int16(*value),
            Self::Int32(value) => ScriptValueRef::Int32(*value),
            Self::Int64(value) => ScriptValueRef::Int64(*value),
            Self::UInt8(value) => ScriptValueRef::UInt8(*value),
            Self::UInt16(value) => ScriptValueRef::UInt16(*value),
            Self::UInt32(value) => ScriptValueRef::UInt32(*value),
            Self::UInt64(value) => ScriptValueRef::UInt64(*value),
            Self::Float(value) => ScriptValueRef::Float(*value),
            Self::Double(value) => ScriptValueRef::Double(*value),
            Self::String(value) => ScriptValueRef::String(value.as_str()),
            Self::Name(value) => ScriptValueRef::Name(value),
            Self::Text(value) => ScriptValueRef::Text(value),
            Self::Object(value) => ScriptValueRef::Object(*value),
            Self::Struct {
                type_id,
                bytes,
            } => ScriptValueRef::Struct(ScriptStructRef::new(*type_id, bytes.as_ref())),
            Self::Array(values) => ScriptValueRef::Array(ScriptArrayRef::from_values(values)),
            Self::Map(entries) => ScriptValueRef::Map(ScriptMapRef::from_values(entries)),
            Self::Set(values) => ScriptValueRef::Set(ScriptSetRef::from_values(values)),
            Self::Optional(value) => ScriptValueRef::Optional(match value {
                Some(inner) => ScriptOptionalRef::some_value(inner.as_ref()),
                None => ScriptOptionalRef::none(),
            }),
            Self::Delegate(value) => ScriptValueRef::Delegate(value.to_ref()),
        }
    }

    /// 提取布尔值。
    pub fn as_bool(&self) -> ScriptResult<bool> {
        self.to_ref().as_bool()
    }

    /// 提取可无损表示为目标宽度的有符号整数。
    pub fn as_i8(&self) -> ScriptResult<i8> {
        self.to_ref().as_i8()
    }

    /// 提取可无损表示为目标宽度的有符号整数。
    pub fn as_i16(&self) -> ScriptResult<i16> {
        self.to_ref().as_i16()
    }

    /// 提取可无损表示为目标宽度的有符号整数。
    pub fn as_i32(&self) -> ScriptResult<i32> {
        self.to_ref().as_i32()
    }

    /// 提取可无损表示为 `i64` 的整数。
    pub fn as_i64(&self) -> ScriptResult<i64> {
        self.to_ref().as_i64()
    }

    /// 提取可无损表示为目标宽度的无符号整数。
    pub fn as_u8(&self) -> ScriptResult<u8> {
        self.to_ref().as_u8()
    }

    /// 提取可无损表示为目标宽度的无符号整数。
    pub fn as_u16(&self) -> ScriptResult<u16> {
        self.to_ref().as_u16()
    }

    /// 提取可无损表示为目标宽度的无符号整数。
    pub fn as_u32(&self) -> ScriptResult<u32> {
        self.to_ref().as_u32()
    }

    /// 提取可无损表示为 `u64` 的非负整数。
    pub fn as_u64(&self) -> ScriptResult<u64> {
        self.to_ref().as_u64()
    }

    /// 提取 32 位浮点数。
    pub fn as_f32(&self) -> ScriptResult<f32> {
        self.to_ref().as_f32()
    }

    /// 提取 64 位浮点数。
    pub fn as_f64(&self) -> ScriptResult<f64> {
        self.to_ref().as_f64()
    }

    /// 提取 UTF-8 字符串。
    pub fn as_str(&self) -> ScriptResult<&str> {
        self.to_ref().as_str()
    }

    /// 提取名称。
    pub fn as_name(&self) -> ScriptResult<&FName> {
        self.to_ref().as_name()
    }

    /// 提取文本。
    pub fn as_text(&self) -> ScriptResult<&FText> {
        self.to_ref().as_text()
    }

    /// 提取对象 id。
    pub fn as_object(&self) -> ScriptResult<ObjectId> {
        self.to_ref().as_object()
    }

    /// 为对象值获取持有宿主强引用的句柄；非对象值返回 `TypeMismatch`。
    ///
    /// `ScriptValue::Object` 只保存 id，调用方可用本方法取得替代路径的拥有式
    /// 存活保证（或使用 [`OwnedScriptObject`]）。
    pub fn acquire_object(&self) -> ScriptResult<UObj<()>> {
        let id = self.as_object()?;
        UObj::acquire(id.raw())
    }

    /// 提取结构体借用视图。
    pub fn as_struct(&self) -> ScriptResult<ScriptStructRef<'_>> {
        self.to_ref().as_struct()
    }

    /// 提取结构体不透明字节。
    pub fn as_struct_bytes(&self) -> ScriptResult<&[u8]> {
        self.to_ref().as_struct_bytes()
    }

    /// 提取结构体会话内类型身份。
    pub fn as_struct_type_id(&self) -> ScriptResult<TypeId> {
        self.to_ref().as_struct_type_id()
    }

    /// 提取数组借用视图。
    pub fn as_array(&self) -> ScriptResult<ScriptArrayRef<'_>> {
        self.to_ref().as_array()
    }

    /// 提取映射借用视图。
    pub fn as_map(&self) -> ScriptResult<ScriptMapRef<'_>> {
        self.to_ref().as_map()
    }

    /// 提取集合借用视图。
    pub fn as_set(&self) -> ScriptResult<ScriptSetRef<'_>> {
        self.to_ref().as_set()
    }

    /// 提取可选值借用视图。
    pub fn as_optional(&self) -> ScriptResult<ScriptOptionalRef<'_>> {
        self.to_ref().as_optional()
    }

    /// 提取委托载荷借用视图。
    pub fn as_delegate(&self) -> ScriptResult<DelegateValueRef<'_>> {
        self.to_ref().as_delegate()
    }

    /// 从旧类型擦除边界的拥有式值解码。
    ///
    /// 仅支持可完整往返的标量、字符串、名称、文本与普通对象；未知种类、
    /// 缺失字符串载荷、无效文本帧与结构体/容器/委托等无子载荷的种类
    /// 返回明确错误。
    pub fn from_owned_script_value(value: &OwnedScriptValue) -> ScriptResult<Self> {
        match value.kind {
            sys::SCRIPT_TYPE_BOOL => match value.bits {
                0 => Ok(Self::Bool(false)),
                1 => Ok(Self::Bool(true)),
                other => Err(conversion_failed_error(
                    "Bool",
                    "Bool",
                    format!("bool payload must be 0 or 1, found {other}"),
                )),
            },
            sys::SCRIPT_TYPE_INT8 => Ok(Self::Int8(value.bits as i8)),
            sys::SCRIPT_TYPE_INT16 => Ok(Self::Int16(value.bits as i16)),
            sys::SCRIPT_TYPE_INT32 => Ok(Self::Int32(value.bits as i32)),
            sys::SCRIPT_TYPE_INT64 => Ok(Self::Int64(value.bits as i64)),
            sys::SCRIPT_TYPE_UINT8 => Ok(Self::UInt8(value.bits as u8)),
            sys::SCRIPT_TYPE_UINT16 => Ok(Self::UInt16(value.bits as u16)),
            sys::SCRIPT_TYPE_UINT32 => Ok(Self::UInt32(value.bits as u32)),
            sys::SCRIPT_TYPE_UINT64 => Ok(Self::UInt64(value.bits)),
            sys::SCRIPT_TYPE_FLOAT => Ok(Self::Float(value.number as f32)),
            sys::SCRIPT_TYPE_DOUBLE => Ok(Self::Double(value.number)),
            sys::SCRIPT_TYPE_STRING => {
                let text = owned_utf8(value, "String")?;
                Ok(Self::String(text.to_owned()))
            }
            sys::SCRIPT_TYPE_NAME => {
                let text = owned_utf8(value, "Name")?;
                Ok(Self::Name(FName::new(text)))
            }
            sys::SCRIPT_TYPE_TEXT => {
                let wire = owned_utf8(value, "Text")?;
                let text = FText::try_from_wire(wire).ok_or_else(|| {
                    conversion_failed_error(
                        "Text",
                        "Text",
                        "text payload is not a valid RFT2 wire frame",
                    )
                })?;
                Ok(Self::Text(text))
            }
            sys::SCRIPT_TYPE_OBJECT => Ok(Self::Object(ObjectId::new(value.object))),
            kind => {
                let actual = wire_kind_name(kind);
                Err(conversion_failed_error(
                    "ScriptValue",
                    actual,
                    format!(
                        "dynamic wire kind {kind} ({actual}) cannot be decoded into ScriptValue"
                    ),
                ))
            }
        }
    }
}

fn wire_kind_name(kind: u32) -> &'static str {
    match kind {
        0 => "Uninitialized",
        sys::SCRIPT_TYPE_INT32 => "Int32",
        sys::SCRIPT_TYPE_FLOAT => "Float",
        sys::SCRIPT_TYPE_DOUBLE => "Double",
        sys::SCRIPT_TYPE_BOOL => "Bool",
        sys::SCRIPT_TYPE_UINT8 => "UInt8",
        sys::SCRIPT_TYPE_STRING => "String",
        sys::SCRIPT_TYPE_NAME => "Name",
        sys::SCRIPT_TYPE_OBJECT => "Object",
        sys::SCRIPT_TYPE_STRUCT => "Struct",
        sys::SCRIPT_TYPE_DELEGATE => "Delegate",
        sys::SCRIPT_TYPE_ARRAY => "Array",
        sys::SCRIPT_TYPE_MAP => "Map",
        sys::SCRIPT_TYPE_SET => "Set",
        sys::SCRIPT_TYPE_INTERFACE => "Interface",
        sys::SCRIPT_TYPE_ENUM => "Enum",
        sys::SCRIPT_TYPE_CLASS => "Class",
        sys::SCRIPT_TYPE_TEXT => "Text",
        sys::SCRIPT_TYPE_SOFT_OBJECT => "SoftObject",
        sys::SCRIPT_TYPE_SOFT_CLASS => "SoftClass",
        sys::SCRIPT_TYPE_OPTIONAL => "Optional",
        sys::SCRIPT_TYPE_DELEGATE_SINGLE => "DelegateSingle",
        sys::SCRIPT_TYPE_INT64 => "Int64",
        sys::SCRIPT_TYPE_UINT64 => "UInt64",
        sys::SCRIPT_TYPE_INT16 => "Int16",
        sys::SCRIPT_TYPE_UINT16 => "UInt16",
        sys::SCRIPT_TYPE_INT8 => "Int8",
        sys::SCRIPT_TYPE_WEAK_OBJECT => "WeakObject",
        sys::SCRIPT_TYPE_UTF8_STRING => "Utf8String",
        sys::SCRIPT_TYPE_LAZY_OBJECT => "LazyObject",
        sys::SCRIPT_TYPE_FIELD_PATH => "FieldPath",
        sys::SCRIPT_TYPE_UINT32 => "UInt32",
        _ => "Unknown",
    }
}

fn owned_utf8<'a>(value: &'a OwnedScriptValue, expected: &'static str) -> ScriptResult<&'a str> {
    let string = value.string.as_ref().ok_or_else(|| {
        conversion_failed_error(expected, expected, "wire value is missing its string payload")
    })?;
    string.to_str().map_err(|_| {
        ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context("string payload is not valid UTF-8")
            .with_types(expected, "UTF-8")
    })
}

fn script_value_cmp(left: &ScriptValue, right: &ScriptValue) -> Ordering {
    fn rank(value: &ScriptValue) -> u8 {
        match value {
            ScriptValue::Bool(_) => 0,
            ScriptValue::Int8(_) => 1,
            ScriptValue::Int16(_) => 2,
            ScriptValue::Int32(_) => 3,
            ScriptValue::Int64(_) => 4,
            ScriptValue::UInt8(_) => 5,
            ScriptValue::UInt16(_) => 6,
            ScriptValue::UInt32(_) => 7,
            ScriptValue::UInt64(_) => 8,
            ScriptValue::Float(_) => 9,
            ScriptValue::Double(_) => 10,
            ScriptValue::String(_) => 11,
            ScriptValue::Name(_) => 12,
            ScriptValue::Text(_) => 13,
            ScriptValue::Object(_) => 14,
            ScriptValue::Struct {
                ..
            } => 15,
            ScriptValue::Array(_) => 16,
            ScriptValue::Map(_) => 17,
            ScriptValue::Set(_) => 18,
            ScriptValue::Optional(_) => 19,
            ScriptValue::Delegate(_) => 20,
        }
    }

    let ordering = rank(left).cmp(&rank(right));
    if ordering != Ordering::Equal {
        return ordering;
    }
    match (left, right) {
        (ScriptValue::Bool(a), ScriptValue::Bool(b)) => a.cmp(b),
        (ScriptValue::Int8(a), ScriptValue::Int8(b)) => a.cmp(b),
        (ScriptValue::Int16(a), ScriptValue::Int16(b)) => a.cmp(b),
        (ScriptValue::Int32(a), ScriptValue::Int32(b)) => a.cmp(b),
        (ScriptValue::Int64(a), ScriptValue::Int64(b)) => a.cmp(b),
        (ScriptValue::UInt8(a), ScriptValue::UInt8(b)) => a.cmp(b),
        (ScriptValue::UInt16(a), ScriptValue::UInt16(b)) => a.cmp(b),
        (ScriptValue::UInt32(a), ScriptValue::UInt32(b)) => a.cmp(b),
        (ScriptValue::UInt64(a), ScriptValue::UInt64(b)) => a.cmp(b),
        (ScriptValue::Float(a), ScriptValue::Float(b)) => a.total_cmp(b),
        (ScriptValue::Double(a), ScriptValue::Double(b)) => a.total_cmp(b),
        (ScriptValue::String(a), ScriptValue::String(b)) => a.cmp(b),
        (ScriptValue::Name(a), ScriptValue::Name(b)) => a.cmp(b),
        (ScriptValue::Text(a), ScriptValue::Text(b)) => a.cmp(b),
        (ScriptValue::Object(a), ScriptValue::Object(b)) => a.raw().cmp(&b.raw()),
        (
            ScriptValue::Struct {
                type_id: left_type,
                bytes: left_bytes,
            },
            ScriptValue::Struct {
                type_id: right_type,
                bytes: right_bytes,
            },
        ) => left_type.raw().cmp(&right_type.raw()).then_with(|| left_bytes.cmp(right_bytes)),
        (ScriptValue::Array(a), ScriptValue::Array(b)) => slice_cmp(a, b),
        (ScriptValue::Set(a), ScriptValue::Set(b)) => slice_cmp(a, b),
        (ScriptValue::Map(a), ScriptValue::Map(b)) => {
            for ((left_key, left_value), (right_key, right_value)) in a.iter().zip(b.iter()) {
                let ordering = script_value_cmp(left_key, right_key)
                    .then_with(|| script_value_cmp(left_value, right_value));
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            a.len().cmp(&b.len())
        }
        (ScriptValue::Optional(a), ScriptValue::Optional(b)) => match (a, b) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(left), Some(right)) => script_value_cmp(left, right),
        },
        (ScriptValue::Delegate(a), ScriptValue::Delegate(b)) => {
            let kind_ordering = delegate_kind_rank(a.kind).cmp(&delegate_kind_rank(b.kind));
            if kind_ordering != Ordering::Equal {
                return kind_ordering;
            }
            for (left, right) in a.bindings.iter().zip(b.bindings.iter()) {
                let ordering = left
                    .object
                    .raw()
                    .cmp(&right.object.raw())
                    .then_with(|| left.function.cmp(&right.function));
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            a.bindings.len().cmp(&b.bindings.len())
        }
        _ => Ordering::Equal,
    }
}

fn slice_cmp(left: &[ScriptValue], right: &[ScriptValue]) -> Ordering {
    for (left, right) in left.iter().zip(right.iter()) {
        let ordering = script_value_cmp(left, right);
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.len().cmp(&right.len())
}

fn delegate_kind_rank(kind: DelegateKind) -> u8 {
    match kind {
        DelegateKind::Single => 0,
        DelegateKind::Multicast => 1,
        DelegateKind::Sparse => 2,
    }
}

fn sort_map_entries(entries: &mut [(ScriptValue, ScriptValue)]) {
    entries.sort_by(|left, right| {
        script_value_cmp(&left.0, &right.0).then_with(|| script_value_cmp(&left.1, &right.1))
    });
}

fn sort_set_values(values: &mut [ScriptValue]) {
    values.sort_by(script_value_cmp);
}

macro_rules! scalar_conversions {
    ($($type:ty => $variant:ident, $method:ident),+ $(,)?) => {
        $(
            impl From<$type> for ScriptValue {
                fn from(value: $type) -> Self {
                    Self::$variant(value)
                }
            }

            impl<'a> From<$type> for ScriptValueRef<'a> {
                fn from(value: $type) -> Self {
                    Self::$variant(value)
                }
            }

            impl TryFrom<ScriptValue> for $type {
                type Error = ScriptError;

                fn try_from(value: ScriptValue) -> ScriptResult<Self> {
                    value.$method()
                }
            }

            impl<'a> TryFrom<ScriptValueRef<'a>> for $type {
                type Error = ScriptError;

                fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
                    value.$method()
                }
            }
        )+
    };
}

scalar_conversions! {
    bool => Bool, as_bool,
    i8 => Int8, as_i8,
    i16 => Int16, as_i16,
    i32 => Int32, as_i32,
    i64 => Int64, as_i64,
    u8 => UInt8, as_u8,
    u16 => UInt16, as_u16,
    u32 => UInt32, as_u32,
    u64 => UInt64, as_u64,
    f32 => Float, as_f32,
    f64 => Double, as_f64,
}

impl From<String> for ScriptValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for ScriptValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<&String> for ScriptValue {
    fn from(value: &String) -> Self {
        Self::String(value.clone())
    }
}

impl<'a> From<&'a str> for ScriptValueRef<'a> {
    fn from(value: &'a str) -> Self {
        Self::String(value)
    }
}

impl<'a> From<&'a String> for ScriptValueRef<'a> {
    fn from(value: &'a String) -> Self {
        Self::String(value.as_str())
    }
}

impl From<FName> for ScriptValue {
    fn from(value: FName) -> Self {
        Self::Name(value)
    }
}

impl From<&FName> for ScriptValue {
    fn from(value: &FName) -> Self {
        Self::Name(value.clone())
    }
}

impl<'a> From<&'a FName> for ScriptValueRef<'a> {
    fn from(value: &'a FName) -> Self {
        Self::Name(value)
    }
}

impl From<FText> for ScriptValue {
    fn from(value: FText) -> Self {
        Self::Text(value)
    }
}

impl From<&FText> for ScriptValue {
    fn from(value: &FText) -> Self {
        Self::Text(value.clone())
    }
}

impl<'a> From<&'a FText> for ScriptValueRef<'a> {
    fn from(value: &'a FText) -> Self {
        Self::Text(value)
    }
}

impl From<ObjectId> for ScriptValue {
    fn from(value: ObjectId) -> Self {
        Self::Object(value)
    }
}

impl<'a> From<ObjectId> for ScriptValueRef<'a> {
    fn from(value: ObjectId) -> Self {
        Self::Object(value)
    }
}

/// 同时持有对象 id 与宿主强引用的拥有式对象值。
///
/// [`ScriptValue::Object`] 公开载荷仅为 [`ObjectId`]，且 `ScriptValue` 的枚举布局、
/// ABI 与生成器输出必须保持不变，因此无法在 `ScriptValue::Object` 内保存强引用。
/// 需要拥有式生命周期保证时使用本类型（或自行保留 [`UObj`] 句柄）。它拥有一个
/// 强引用，析构时释放；`id`/`value`/`to_ref` 只导出非拥有视图。
pub struct OwnedScriptObject {
    id: ObjectId,
    handle: UObj<()>,
}

impl OwnedScriptObject {
    /// 从对象 id 获取强引用并构造拥有式对象值。
    pub fn acquire(id: ObjectId) -> ScriptResult<Self> {
        let handle = UObj::acquire(id.raw())?;
        Ok(Self {
            id: ObjectId::new(handle.id()),
            handle,
        })
    }

    /// 对象 id。
    pub fn id(&self) -> ObjectId {
        self.id
    }

    /// 对象当前是否仍存活。
    pub fn is_valid(&self) -> bool {
        self.handle.is_valid()
    }

    /// 导出对应的拥有式动态值；返回的 `ScriptValue` 仅保存 id，不携带此强引用。
    pub fn value(&self) -> ScriptValue {
        ScriptValue::Object(self.id)
    }

    /// 导出借用的动态值；不额外获取引用。
    pub fn to_ref(&self) -> ScriptValueRef<'_> {
        ScriptValueRef::Object(self.id)
    }
}

impl core::fmt::Debug for OwnedScriptObject {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "OwnedScriptObject({})", self.id.raw())
    }
}

impl PartialEq for OwnedScriptObject {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for OwnedScriptObject {}

impl<T: ?Sized> TryFrom<&UObj<T>> for OwnedScriptObject {
    type Error = ScriptError;

    fn try_from(value: &UObj<T>) -> ScriptResult<Self> {
        let handle = value.try_clone()?.erase_type();
        Ok(Self {
            id: ObjectId::new(handle.id()),
            handle,
        })
    }
}

impl<T: ?Sized> TryFrom<UObj<T>> for OwnedScriptObject {
    type Error = ScriptError;

    fn try_from(value: UObj<T>) -> ScriptResult<Self> {
        let handle = value.into_owned()?.erase_type();
        Ok(Self {
            id: ObjectId::new(handle.id()),
            handle,
        })
    }
}

impl From<&OwnedScriptObject> for ScriptValue {
    fn from(value: &OwnedScriptObject) -> Self {
        value.value()
    }
}

impl<'a> From<&'a OwnedScriptObject> for ScriptValueRef<'a> {
    fn from(value: &'a OwnedScriptObject) -> Self {
        ScriptValueRef::Object(value.id())
    }
}

/// 借用 [`UObj`] 并只复制对象 id；不获取额外强引用。
///
/// 需要让动态值独立持有强引用时，使用 [`OwnedScriptObject`] 或保留源 [`UObj`]。
impl<T: ?Sized> From<&UObj<T>> for ScriptValue {
    fn from(value: &UObj<T>) -> Self {
        Self::Object(ObjectId::new(value.id()))
    }
}

impl<T: ?Sized> From<&UObj<T>> for ScriptValueRef<'_> {
    fn from(value: &UObj<T>) -> Self {
        Self::Object(ObjectId::new(value.id()))
    }
}

impl<T: ?Sized> From<UObj<T>> for ScriptValueRef<'_> {
    fn from(value: UObj<T>) -> Self {
        Self::Object(ObjectId::new(value.id()))
    }
}

/// 兼容路径：把 `UObj` 转换为只保存 id 的 `ScriptValue::Object`。
///
/// 无法在不破坏公开枚举布局/ABI 的前提下在该变体中保存强引用，因此此实现
/// 不保留源句柄的强引用；需要拥有式存活保证时使用 [`OwnedScriptObject`]
/// 或 [`ScriptValue::acquire_object`]。
impl<T: ?Sized> From<UObj<T>> for ScriptValue {
    fn from(value: UObj<T>) -> Self {
        Self::Object(ObjectId::new(value.id()))
    }
}

impl From<ScriptValueRef<'_>> for ScriptValue {
    fn from(value: ScriptValueRef<'_>) -> Self {
        value.to_owned()
    }
}

impl From<&ScriptValue> for ScriptValue {
    fn from(value: &ScriptValue) -> Self {
        value.clone()
    }
}

impl<'a> From<&'a ScriptValue> for ScriptValueRef<'a> {
    fn from(value: &'a ScriptValue) -> Self {
        value.to_ref()
    }
}

impl<'a> From<&ScriptValueRef<'a>> for ScriptValueRef<'a> {
    fn from(value: &ScriptValueRef<'a>) -> Self {
        *value
    }
}

impl<'a> From<Option<&'a ScriptValue>> for ScriptOptionalRef<'a> {
    fn from(value: Option<&'a ScriptValue>) -> Self {
        value.map_or_else(Self::none, Self::some_value)
    }
}

impl<'a> From<Option<&'a ScriptValueRef<'a>>> for ScriptOptionalRef<'a> {
    fn from(value: Option<&'a ScriptValueRef<'a>>) -> Self {
        value.map_or_else(Self::none, Self::some_ref)
    }
}

impl<'a> From<Option<&'a ScriptValue>> for ScriptValueRef<'a> {
    fn from(value: Option<&'a ScriptValue>) -> Self {
        Self::Optional(ScriptOptionalRef::from(value))
    }
}

impl<'a> From<Option<&'a ScriptValueRef<'a>>> for ScriptValueRef<'a> {
    fn from(value: Option<&'a ScriptValueRef<'a>>) -> Self {
        Self::Optional(ScriptOptionalRef::from(value))
    }
}

impl<T: Into<ScriptValue>> From<Option<T>> for ScriptValue {
    fn from(value: Option<T>) -> Self {
        Self::Optional(value.map(|inner| Box::new(inner.into())))
    }
}

impl<T: Into<ScriptValue>> From<Vec<T>> for ScriptValue {
    fn from(values: Vec<T>) -> Self {
        Self::Array(values.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<ScriptValue>> From<RsArray<T>> for ScriptValue {
    fn from(values: RsArray<T>) -> Self {
        Self::Array(values.into_iter().map(Into::into).collect())
    }
}

impl<T: Clone + Into<ScriptValue>> From<&RsArray<T>> for ScriptValue {
    fn from(values: &RsArray<T>) -> Self {
        Self::Array(values.iter().cloned().map(Into::into).collect())
    }
}

impl<K, V> From<RsMap<K, V>> for ScriptValue
where
    K: RurealKey + Into<ScriptValue>,
    V: Into<ScriptValue>,
{
    fn from(map: RsMap<K, V>) -> Self {
        let mut entries: Vec<(ScriptValue, ScriptValue)> =
            map.into_iter().map(|(key, value)| (key.into(), value.into())).collect();
        sort_map_entries(&mut entries);
        Self::Map(entries)
    }
}

impl<K, V> From<&RsMap<K, V>> for ScriptValue
where
    K: RurealKey + Clone + Into<ScriptValue>,
    V: Clone + Into<ScriptValue>,
{
    fn from(map: &RsMap<K, V>) -> Self {
        let mut entries: Vec<(ScriptValue, ScriptValue)> =
            map.iter().map(|(key, value)| (key.clone().into(), value.clone().into())).collect();
        sort_map_entries(&mut entries);
        Self::Map(entries)
    }
}

impl<T> From<RsSet<T>> for ScriptValue
where
    T: RurealKey + Into<ScriptValue>,
{
    fn from(values: RsSet<T>) -> Self {
        let mut items: Vec<ScriptValue> = values.into_iter().map(Into::into).collect();
        sort_set_values(&mut items);
        Self::Set(items)
    }
}

impl<T> From<&RsSet<T>> for ScriptValue
where
    T: RurealKey + Clone + Into<ScriptValue>,
{
    fn from(values: &RsSet<T>) -> Self {
        let mut items: Vec<ScriptValue> = values.iter().cloned().map(Into::into).collect();
        sort_set_values(&mut items);
        Self::Set(items)
    }
}

impl From<DelegateValue> for ScriptValue {
    fn from(value: DelegateValue) -> Self {
        Self::Delegate(value)
    }
}

impl From<&DelegateValue> for ScriptValue {
    fn from(value: &DelegateValue) -> Self {
        Self::Delegate(value.clone())
    }
}

impl<'a> From<&'a DelegateValue> for ScriptValueRef<'a> {
    fn from(value: &'a DelegateValue) -> Self {
        Self::Delegate(value.to_ref())
    }
}

impl TryFrom<&OwnedScriptValue> for ScriptValue {
    type Error = ScriptError;

    fn try_from(value: &OwnedScriptValue) -> ScriptResult<Self> {
        Self::from_owned_script_value(value)
    }
}

impl TryFrom<OwnedScriptValue> for ScriptValue {
    type Error = ScriptError;

    fn try_from(value: OwnedScriptValue) -> ScriptResult<Self> {
        Self::from_owned_script_value(&value)
    }
}

impl TryFrom<ScriptValue> for String {
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::String(text) => Ok(text),
            other => Err(mismatch_error("String", other.variant_name())),
        }
    }
}

impl TryFrom<ScriptValue> for FName {
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::Name(name) => Ok(name),
            other => Err(mismatch_error("Name", other.variant_name())),
        }
    }
}

impl TryFrom<ScriptValue> for FText {
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::Text(text) => Ok(text),
            other => Err(mismatch_error("Text", other.variant_name())),
        }
    }
}

impl TryFrom<ScriptValue> for ObjectId {
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        value.as_object()
    }
}

impl TryFrom<ScriptValue> for DelegateValue {
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::Delegate(delegate) => Ok(delegate),
            other => Err(mismatch_error("Delegate", other.variant_name())),
        }
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for String {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_str().map(str::to_owned)
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for &'a str {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_str()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for &'a [u8] {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_struct_bytes()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for FName {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_name().map(Clone::clone)
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for &'a FName {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_name()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for FText {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_text().map(Clone::clone)
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for &'a FText {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_text()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for ObjectId {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_object()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for ScriptStructRef<'a> {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_struct()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for ScriptArrayRef<'a> {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_array()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for ScriptMapRef<'a> {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_map()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for ScriptSetRef<'a> {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_set()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for ScriptOptionalRef<'a> {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_optional()
    }
}

impl<'a> TryFrom<ScriptValueRef<'a>> for DelegateValueRef<'a> {
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        value.as_delegate()
    }
}

impl<T> TryFrom<ScriptValue> for RsArray<T>
where
    T: TryFrom<ScriptValue, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::Array(values) => {
                let mut result = RsArray::new();
                for (index, value) in values.into_iter().enumerate() {
                    let converted = T::try_from(value)
                        .map_err(|error| with_position_context(error, "array element", index))?;
                    result.push(converted);
                }
                Ok(result)
            }
            other => Err(mismatch_error("Array", other.variant_name())),
        }
    }
}

impl<K, V> TryFrom<ScriptValue> for RsMap<K, V>
where
    K: RurealKey + TryFrom<ScriptValue, Error = ScriptError>,
    V: TryFrom<ScriptValue, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::Map(entries) => {
                let mut result = RsMap::new();
                for (index, (key, value)) in entries.into_iter().enumerate() {
                    let key = K::try_from(key)
                        .map_err(|error| with_position_context(error, "map key at entry", index))?;
                    let entry_value = V::try_from(value).map_err(|error| {
                        with_position_context(error, "map value at entry", index)
                    })?;
                    if result.insert(key, entry_value).is_some() {
                        return Err(conversion_failed_error(
                            "Map",
                            "Map",
                            format!("duplicate map key at entry {index}"),
                        ));
                    }
                }
                Ok(result)
            }
            other => Err(mismatch_error("Map", other.variant_name())),
        }
    }
}

impl<T> TryFrom<ScriptValue> for RsSet<T>
where
    T: RurealKey + TryFrom<ScriptValue, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::Set(values) => {
                let mut result = RsSet::new();
                for (index, value) in values.into_iter().enumerate() {
                    let converted = T::try_from(value)
                        .map_err(|error| with_position_context(error, "set element", index))?;
                    if !result.insert(converted) {
                        return Err(conversion_failed_error(
                            "Set",
                            "Set",
                            format!("duplicate set element at index {index}"),
                        ));
                    }
                }
                Ok(result)
            }
            other => Err(mismatch_error("Set", other.variant_name())),
        }
    }
}

impl<T> TryFrom<ScriptValue> for Option<T>
where
    T: TryFrom<ScriptValue, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValue) -> ScriptResult<Self> {
        match value {
            ScriptValue::Optional(None) => Ok(None),
            ScriptValue::Optional(Some(inner)) => T::try_from(*inner).map(Some),
            other => Err(mismatch_error("Optional", other.variant_name())),
        }
    }
}

impl<'a, T> TryFrom<ScriptValueRef<'a>> for RsArray<T>
where
    T: TryFrom<ScriptValueRef<'a>, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        let array = value.as_array()?;
        let mut result = RsArray::new();
        for (index, value) in array.iter().enumerate() {
            let converted = T::try_from(value)
                .map_err(|error| with_position_context(error, "array element", index))?;
            result.push(converted);
        }
        Ok(result)
    }
}

impl<'a, K, V> TryFrom<ScriptValueRef<'a>> for RsMap<K, V>
where
    K: RurealKey + TryFrom<ScriptValueRef<'a>, Error = ScriptError>,
    V: TryFrom<ScriptValueRef<'a>, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        let map = value.as_map()?;
        let mut result = RsMap::new();
        for (index, (key, entry_value)) in map.iter().enumerate() {
            let key = K::try_from(key)
                .map_err(|error| with_position_context(error, "map key at entry", index))?;
            let entry_value = V::try_from(entry_value)
                .map_err(|error| with_position_context(error, "map value at entry", index))?;
            if result.insert(key, entry_value).is_some() {
                return Err(conversion_failed_error(
                    "Map",
                    "Map",
                    format!("duplicate map key at entry {index}"),
                ));
            }
        }
        Ok(result)
    }
}

impl<'a, T> TryFrom<ScriptValueRef<'a>> for RsSet<T>
where
    T: RurealKey + TryFrom<ScriptValueRef<'a>, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        let set = value.as_set()?;
        let mut result = RsSet::new();
        for (index, value) in set.iter().enumerate() {
            let converted = T::try_from(value)
                .map_err(|error| with_position_context(error, "set element", index))?;
            if !result.insert(converted) {
                return Err(conversion_failed_error(
                    "Set",
                    "Set",
                    format!("duplicate set element at index {index}"),
                ));
            }
        }
        Ok(result)
    }
}

impl<'a, T> TryFrom<ScriptValueRef<'a>> for Option<T>
where
    T: TryFrom<ScriptValueRef<'a>, Error = ScriptError>,
{
    type Error = ScriptError;

    fn try_from(value: ScriptValueRef<'a>) -> ScriptResult<Self> {
        let optional = value.as_optional()?;
        optional.get().map(T::try_from).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    mod object_pool_tests {
        use super::*;
        use crate::binds::reference_pool_test_support::{
            ReferencePoolOverride, with_reference_pool,
        };
        use std::cell::RefCell;

        struct PoolState {
            id: u64,
            alive: bool,
            strong: u32,
            add_calls: usize,
            release_calls: usize,
        }

        impl Default for PoolState {
            fn default() -> Self {
                Self {
                    id: 0,
                    alive: false,
                    strong: 0,
                    add_calls: 0,
                    release_calls: 0,
                }
            }
        }

        thread_local! {
            static POOL: RefCell<PoolState> = RefCell::new(PoolState::default());
        }

        fn reset(id: u64) {
            POOL.with(|pool| {
                *pool.borrow_mut() = PoolState {
                    id,
                    alive: true,
                    ..PoolState::default()
                };
            });
        }

        fn mock_add_strong(id: u64) -> bool {
            POOL.with(|pool| {
                let mut pool = pool.borrow_mut();
                pool.add_calls += 1;
                if pool.alive && id == pool.id {
                    pool.strong += 1;
                    true
                } else {
                    false
                }
            })
        }

        fn mock_release_strong(id: u64) {
            POOL.with(|pool| {
                let mut pool = pool.borrow_mut();
                pool.release_calls += 1;
                if id == pool.id {
                    pool.strong = pool.strong.saturating_sub(1);
                }
            });
        }

        fn mock_alive(id: u64) -> bool {
            POOL.with(|pool| {
                let pool = pool.borrow();
                pool.alive && id == pool.id
            })
        }

        fn callbacks() -> ReferencePoolOverride {
            ReferencePoolOverride {
                add_strong: mock_add_strong,
                release_strong: mock_release_strong,
                is_object_alive: mock_alive,
            }
        }

        fn counts() -> (u32, usize, usize) {
            POOL.with(|pool| {
                let pool = pool.borrow();
                (pool.strong, pool.add_calls, pool.release_calls)
            })
        }

        #[test]
        fn owned_object_value_keeps_strong_reference_after_source_drop() {
            reset(17);
            with_reference_pool(callbacks(), || {
                let source = UObj::<()>::acquire(17).unwrap();
                assert_eq!(counts(), (1, 1, 0));
                let owned = OwnedScriptObject::try_from(&source).unwrap();
                assert_eq!(counts(), (2, 2, 0));
                assert_eq!(owned.id(), ObjectId::new(17));
                assert!(owned.is_valid());

                drop(source);
                assert_eq!(counts(), (1, 2, 1));
                assert!(owned.is_valid());
                assert_eq!(owned.value(), ScriptValue::Object(ObjectId::new(17)));
                assert_eq!(owned.to_ref().as_object().unwrap(), ObjectId::new(17));
                assert_eq!(ScriptValue::from(&owned), ScriptValue::Object(ObjectId::new(17)));

                drop(owned);
                assert_eq!(counts(), (0, 2, 2));
            });
        }

        #[test]
        fn consuming_owned_object_conversion_transfers_reference() {
            reset(18);
            with_reference_pool(callbacks(), || {
                let source = UObj::<()>::acquire(18).unwrap();
                assert_eq!(counts(), (1, 1, 0));
                let owned = OwnedScriptObject::try_from(source).unwrap();
                assert_eq!(counts(), (1, 1, 0));
                drop(owned);
                assert_eq!(counts(), (0, 1, 1));

                let legacy = UObj::<()>::from_id(18);
                let upgraded = OwnedScriptObject::try_from(legacy).unwrap();
                assert_eq!(counts(), (1, 2, 1));
                drop(upgraded);
                assert_eq!(counts(), (0, 2, 2));
            });
        }

        #[test]
        fn borrowed_object_conversions_do_not_retain_extra_references() {
            reset(21);
            with_reference_pool(callbacks(), || {
                let source = UObj::<()>::acquire(21).unwrap();
                assert_eq!(counts(), (1, 1, 0));
                assert_eq!(ScriptValue::from(&source), ScriptValue::Object(ObjectId::new(21)));
                assert_eq!(ScriptValueRef::from(&source).as_object().unwrap(), ObjectId::new(21));
                assert_eq!(counts(), (1, 1, 0));
                assert!(source.is_owned());

                let consuming = ScriptValue::from(source);
                assert_eq!(counts(), (0, 1, 1));
                assert_eq!(consuming, ScriptValue::Object(ObjectId::new(21)));
                let acquired = consuming.acquire_object().unwrap();
                assert_eq!(counts(), (1, 2, 1));
                assert_eq!(acquired.id(), 21);
                drop(acquired);
                assert_eq!(counts(), (0, 2, 2));

                let mismatch = ScriptValue::Int32(1).acquire_object().unwrap_err();
                assert_eq!(mismatch.code(), ScriptErrorCode::TypeMismatch);
            });
        }
    }

    mod typed_struct_tests {
        use super::*;
        use crate::script::types::{struct_ffi_type, validate_struct_slot};
        use core::ffi::c_void;

        const PATH: &str = "/Script/Test.TypedStruct";

        #[repr(transparent)]
        #[derive(Clone, Copy, Debug, PartialEq)]
        struct TypedStruct(i32);

        impl crate::script::types::__generated::Sealed for TypedStruct {}

        unsafe impl ScriptFfi for TypedStruct {
            fn ffi_type() -> FfiType {
                struct_ffi_type(PATH, 4, 4)
            }

            fn encoded_size(&self) -> usize {
                4
            }

            unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
                unsafe { validate_struct_slot(ptr, ctx, PATH, 4, 4)? };
                // SAFETY: validate_struct_slot guarantees non-null, 4-byte aligned
                // and at least 4 readable bytes.
                Ok(Self(unsafe { core::ptr::read(ptr.cast::<i32>()) }))
            }

            unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
                unsafe { self.clone_to_ptr(ptr, ctx) }
            }

            unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
                unsafe { validate_struct_slot(ptr, ctx, PATH, 4, 4)? };
                // SAFETY: validate_struct_slot guarantees non-null, 4-byte aligned
                // and at least 4 writable bytes.
                unsafe { core::ptr::write(ptr.cast::<i32>(), self.0) };
                Ok(())
            }
        }

        impl ScriptStructType for TypedStruct {
            const TYPE_ID: TypeId = TypeId::new(77);
        }

        #[test]
        fn decode_typed_checks_type_id_and_layout() {
            let bytes = 42_i32.to_le_bytes();

            let matching = ScriptStructRef::new(TypeId::new(77), &bytes);
            assert_eq!(matching.decode_typed::<TypedStruct>().unwrap(), TypedStruct(42));

            let mismatched = ScriptStructRef::new(TypeId::new(78), &bytes);
            let error = mismatched.decode_typed::<TypedStruct>().unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
            let context = error.context().expect("context");
            assert!(context.expected.as_deref().unwrap().contains("TypeId(77)"));
            assert!(context.actual.as_deref().unwrap().contains("TypeId(78)"));
            assert_eq!(mismatched.decode::<TypedStruct>().unwrap(), TypedStruct(42));

            let mismatch_with_bad_bytes = ScriptStructRef::new(TypeId::new(78), &bytes[..2]);
            let error = mismatch_with_bad_bytes.decode_typed::<TypedStruct>().unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);

            let short = ScriptStructRef::new(TypeId::new(77), &bytes[..2]);
            let error = short.decode_typed::<TypedStruct>().unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
            assert!(error.context().is_some());
        }
    }

    #[test]
    fn scalar_widths_round_trip_between_ref_and_owned() {
        macro_rules! assert_round_trip {
            ($value:expr, $variant:ident) => {{
                let owned = ScriptValue::from($value);
                assert!(matches!(owned, ScriptValue::$variant(_)));
                let view = owned.to_ref();
                assert!(matches!(view, ScriptValueRef::$variant(_)));
                let rebuilt = view.to_owned();
                assert_eq!(rebuilt, owned);
            }};
        }

        assert_round_trip!(true, Bool);
        assert_round_trip!(false, Bool);
        assert_round_trip!(i8::MIN, Int8);
        assert_round_trip!(i8::MAX, Int8);
        assert_round_trip!(i16::MIN, Int16);
        assert_round_trip!(i16::MAX, Int16);
        assert_round_trip!(i32::MIN, Int32);
        assert_round_trip!(i32::MAX, Int32);
        assert_round_trip!(i64::MIN, Int64);
        assert_round_trip!(i64::MAX, Int64);
        assert_round_trip!(u8::MAX, UInt8);
        assert_round_trip!(u16::MAX, UInt16);
        assert_round_trip!(u32::MAX, UInt32);
        assert_round_trip!(u64::MAX, UInt64);
        assert_round_trip!(-7_i8, Int8);
        assert_round_trip!(-7_000_i16, Int16);
        assert_round_trip!(-7_000_000_i32, Int32);
        assert_round_trip!(-7_000_000_000_i64, Int64);
        assert_round_trip!(1.5_f32, Float);
        assert_round_trip!(f32::INFINITY, Float);
        assert_round_trip!(-0.0_f32, Float);
        assert_round_trip!(1.5_f64, Double);
        assert_round_trip!(f64::INFINITY, Double);
        assert_round_trip!(-0.0_f64, Double);

        for value in [f64::NAN, -f64::NAN] {
            let owned = ScriptValue::Double(value);
            let rebuilt = owned.to_ref().to_owned();
            match rebuilt {
                ScriptValue::Double(actual) => {
                    assert!(actual.is_nan());
                    assert_eq!(actual.to_bits(), value.to_bits());
                }
                other => panic!("unexpected variant: {other:?}"),
            }
        }
        let nan = ScriptValue::Float(f32::NAN);
        match nan.to_ref().to_owned() {
            ScriptValue::Float(actual) => assert!(actual.is_nan()),
            other => panic!("unexpected variant: {other:?}"),
        }
    }

    #[test]
    fn scalar_extractors_validate_width_and_sign() {
        assert_eq!(ScriptValueRef::Int32(-7).as_i64().unwrap(), -7);
        assert_eq!(ScriptValueRef::UInt32(7).as_i64().unwrap(), 7);
        assert_eq!(ScriptValueRef::Int8(7).as_i64().unwrap(), 7);
        assert_eq!(ScriptValueRef::UInt8(255).as_u64().unwrap(), 255);
        assert_eq!(
            ScriptValueRef::Int16(300).as_i8().unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );
        assert_eq!(
            ScriptValueRef::Int8(-1).as_u64().unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );
        assert_eq!(
            ScriptValueRef::UInt64(u64::MAX).as_i64().unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );
        assert_eq!(ScriptValueRef::Float(1.5).as_f64().unwrap(), 1.5_f64);
        assert_eq!(ScriptValueRef::Double(2.5).as_f64().unwrap(), 2.5_f64);
        assert_eq!(ScriptValueRef::Double(1.5).as_f32().unwrap(), 1.5_f32);
        assert_eq!(
            ScriptValueRef::Double(1.1).as_f32().unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );
        assert_eq!(ScriptValueRef::Bool(true).as_bool().unwrap(), true);
    }

    #[test]
    fn borrowed_string_points_into_source_and_owned_copy_is_independent() {
        let source = String::from("borrowed-text");
        let view = ScriptValueRef::String(source.as_str());
        let borrowed = view.as_str().unwrap();
        assert_eq!(borrowed.as_ptr(), source.as_ptr());
        assert_eq!(borrowed.len(), source.len());

        let owned = view.to_owned();
        match &owned {
            ScriptValue::String(text) => assert_ne!(text.as_ptr(), source.as_ptr()),
            other => panic!("unexpected variant: {other:?}"),
        }
        drop(source);
        assert_eq!(owned, ScriptValue::String("borrowed-text".into()));

        let owned_source = ScriptValue::String("owned-text".into());
        let source_ptr = match &owned_source {
            ScriptValue::String(text) => text.as_ptr(),
            _ => unreachable!(),
        };
        let view = owned_source.to_ref();
        match view {
            ScriptValueRef::String(text) => {
                assert_eq!(text.as_ptr(), source_ptr);
                assert_eq!(text, "owned-text");
            }
            other => panic!("unexpected variant: {other:?}"),
        }
        assert_eq!(
            ScriptValueRef::from("literal").to_owned(),
            ScriptValue::String("literal".into())
        );
    }

    #[test]
    fn mismatch_errors_report_context_without_defaults() {
        let error = ScriptValueRef::Int32(7).as_bool().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
        let context = error.context().expect("context");
        assert_eq!(context.expected.as_deref(), Some("Bool"));
        assert_eq!(context.actual.as_deref(), Some("Int32"));
        assert!(!context.message.is_empty());

        let error = ScriptValueRef::String("x").as_i64().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
        assert_eq!(error.context().unwrap().expected.as_deref(), Some("Int64"));
        assert_eq!(error.context().unwrap().actual.as_deref(), Some("String"));

        let error = ScriptValue::Struct {
            type_id: TypeId::new(1),
            bytes: Box::new([]),
        }
        .as_array()
        .unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
        assert_eq!(error.context().unwrap().expected.as_deref(), Some("Array"));
        assert_eq!(error.context().unwrap().actual.as_deref(), Some("Struct"));

        let error = i32::try_from(ScriptValue::String("x".into())).unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
    }

    #[test]
    fn named_and_text_values_round_trip_and_borrow() {
        let name = FName::new("PlayerName");
        let name_value = ScriptValue::from(name.clone());
        match name_value.to_ref() {
            ScriptValueRef::Name(borrowed) => {
                assert_eq!(borrowed.as_str(), "PlayerName");
                assert_eq!(borrowed, &name);
            }
            other => panic!("unexpected variant: {other:?}"),
        }
        assert_eq!(name_value.as_name().unwrap(), &name);
        assert_eq!(name_value.clone().as_name().unwrap().as_str(), "PlayerName");

        let text = FText::localizable("NS", "KEY", "Source");
        let text_value = ScriptValue::from(text.clone());
        match text_value.to_ref() {
            ScriptValueRef::Text(borrowed) => assert_eq!(borrowed, &text),
            other => panic!("unexpected variant: {other:?}"),
        }
        assert_eq!(text_value.as_text().unwrap(), &text);
        assert_eq!(ScriptValueRef::from(&text).to_owned(), text_value);
        assert_eq!(ScriptValueRef::from(&name).to_owned(), name_value);
    }

    #[test]
    fn object_conversions_keep_only_object_ids() {
        let id = ObjectId::new(42);
        let owned = ScriptValue::from(id);
        assert_eq!(owned, ScriptValue::Object(id));
        assert_eq!(ScriptValueRef::from(id).as_object().unwrap(), id);
        assert_eq!(owned.as_object().unwrap(), id);

        let object = UObj::<()>::from_id(17);
        assert_eq!(ScriptValue::from(&object), ScriptValue::Object(ObjectId::new(17)));
        assert_eq!(ScriptValueRef::from(&object).as_object().unwrap(), ObjectId::new(17));
        assert_eq!(ScriptValue::from(object), ScriptValue::Object(ObjectId::new(17)));
        assert_eq!(
            ScriptValue::from(Some(ObjectId::new(3))),
            ScriptValue::Optional(Some(Box::new(ScriptValue::Object(ObjectId::new(3)))))
        );
    }

    #[test]
    fn optional_array_map_set_nested_round_trip() {
        let nested = ScriptValue::Map(vec![
            (
                ScriptValue::String("key".into()),
                ScriptValue::Array(vec![
                    ScriptValue::Int32(1),
                    ScriptValue::Optional(Some(Box::new(ScriptValue::Double(2.5)))),
                    ScriptValue::Optional(None),
                ]),
            ),
            (
                ScriptValue::Int32(7),
                ScriptValue::Set(vec![ScriptValue::Bool(true), ScriptValue::Bool(false)]),
            ),
        ]);

        let view = nested.to_ref();
        assert_eq!(view.to_owned(), nested);
        assert_eq!(ScriptValue::from(&nested), nested);

        let map = view.as_map().unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(ScriptValueRef::String("key")).unwrap().variant_name(), "Array");
        assert_eq!(map.get(ScriptValueRef::Int32(7)).unwrap().variant_name(), "Set");

        let array = map.get(ScriptValueRef::String("key")).unwrap().as_array().unwrap();
        assert_eq!(array.len(), 3);
        assert_eq!(array.get(0).unwrap().as_i64().unwrap(), 1);
        assert_eq!(
            array.get(1).unwrap().as_optional().unwrap().get().unwrap().as_f64().unwrap(),
            2.5
        );
        assert!(array.get(2).unwrap().as_optional().unwrap().is_none());
        assert_eq!(
            ScriptValue::try_from(array.to_owned()).unwrap(),
            ScriptValue::Array(vec![
                ScriptValue::Int32(1),
                ScriptValue::Optional(Some(Box::new(ScriptValue::Double(2.5)))),
                ScriptValue::Optional(None),
            ])
        );

        let set = map.get(ScriptValueRef::Int32(7)).unwrap().as_set().unwrap();
        assert!(set.contains(ScriptValueRef::Bool(true)));
        assert!(set.contains(ScriptValueRef::Bool(false)));
        assert_eq!(set.iter().count(), 2);

        let owned_array: Vec<ScriptValue> = vec![ScriptValue::Int32(1), ScriptValue::Int32(2)];
        let mut ref_array = Vec::new();
        for value in &owned_array {
            ref_array.push(value.to_ref());
        }
        let array_view = ScriptArrayRef::from_refs(&ref_array);
        assert_eq!(array_view.len(), 2);
        assert_eq!(array_view.get(1).unwrap().as_i32().unwrap(), 2);

        let entries = vec![
            (ScriptValueRef::String("a"), ScriptValueRef::Int32(1)),
            (ScriptValueRef::String("b"), ScriptValueRef::Int32(2)),
        ];
        let map_view = ScriptMapRef::from_refs(&entries);
        assert_eq!(map_view.get(ScriptValueRef::String("b")).unwrap().as_i32().unwrap(), 2);

        let refs = [ScriptValueRef::Int32(4)];
        let set_view = ScriptSetRef::from_refs(&refs);
        assert!(set_view.contains(ScriptValueRef::Int32(4)));

        let some_ref = ScriptValueRef::Int32(9);
        let optional_view = ScriptOptionalRef::some_ref(&some_ref);
        assert_eq!(optional_view.get().unwrap().as_i32().unwrap(), 9);
        assert!(ScriptOptionalRef::none().is_none());
        assert!(
            ScriptValueRef::from(Option::<&ScriptValue>::None).as_optional().unwrap().is_none()
        );
        assert!(
            ScriptValueRef::from(Some(&some_ref))
                .as_optional()
                .unwrap()
                .get()
                .unwrap()
                .as_i32()
                .unwrap()
                == 9
        );
    }

    #[test]
    fn core_container_conversions_are_deterministic() {
        let mut map: RsMap<String, i32> = RsMap::new();
        for key in ["zeta", "alpha", "mu", "beta"] {
            map.insert(key.to_owned(), key.len() as i32);
        }
        let value = ScriptValue::from(&map);
        let entries = match &value {
            ScriptValue::Map(entries) => entries,
            other => panic!("unexpected variant: {other:?}"),
        };
        let keys: Vec<&str> = entries
            .iter()
            .map(|(key, _)| match key {
                ScriptValue::String(text) => text.as_str(),
                other => panic!("unexpected key: {other:?}"),
            })
            .collect();
        assert_eq!(keys, vec!["alpha", "beta", "mu", "zeta"]);

        let owned_value = ScriptValue::from(map.clone());
        assert_eq!(owned_value, value);
        let rebuilt: RsMap<String, i32> = RsMap::try_from(owned_value.clone()).unwrap();
        assert_eq!(rebuilt, map);
        let rebuilt_ref: RsMap<String, i32> = RsMap::try_from(value.to_ref()).unwrap();
        assert_eq!(rebuilt_ref, map);

        let mut set: RsSet<i32> = RsSet::new();
        for value in [9, -3, 4, 0] {
            set.insert(value);
        }
        let set_value = ScriptValue::from(&set);
        assert_eq!(
            set_value,
            ScriptValue::Set(vec![
                ScriptValue::Int32(-3),
                ScriptValue::Int32(0),
                ScriptValue::Int32(4),
                ScriptValue::Int32(9),
            ])
        );
        assert_eq!(ScriptValue::from(set.clone()), set_value);
        let rebuilt: RsSet<i32> = RsSet::try_from(set_value.clone()).unwrap();
        assert_eq!(rebuilt, set);
        let rebuilt_ref: RsSet<i32> = RsSet::try_from(set_value.to_ref()).unwrap();
        assert_eq!(rebuilt_ref, set);

        let array: RsArray<i16> = RsArray::from(vec![-5, 2, 9]);
        let array_value = ScriptValue::from(&array);
        assert_eq!(
            array_value,
            ScriptValue::Array(vec![
                ScriptValue::Int16(-5),
                ScriptValue::Int16(2),
                ScriptValue::Int16(9),
            ])
        );
        let rebuilt: RsArray<i16> = RsArray::try_from(array_value.clone()).unwrap();
        assert_eq!(rebuilt.as_slice(), &[-5, 2, 9]);
        let rebuilt_ref: RsArray<i16> = RsArray::try_from(array_value.to_ref()).unwrap();
        assert_eq!(rebuilt_ref.as_slice(), &[-5, 2, 9]);
    }

    #[test]
    fn duplicate_map_and_set_entries_are_rejected() {
        let duplicate_map = ScriptValue::Map(vec![
            (ScriptValue::Int32(1), ScriptValue::Int32(10)),
            (ScriptValue::Int32(1), ScriptValue::Int32(20)),
        ]);
        let error = RsMap::<i32, i32>::try_from(duplicate_map).unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
        assert!(error.context().is_some());

        let duplicate_set = ScriptValue::Set(vec![ScriptValue::Int32(5), ScriptValue::Int32(5)]);
        let error = RsSet::<i32>::try_from(duplicate_set).unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);

        let bad_element =
            ScriptValue::Array(vec![ScriptValue::Int32(1), ScriptValue::String("bad".into())]);
        let error = RsArray::<i32>::try_from(bad_element).unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
        assert!(error.context().unwrap().message.contains("array element 1"));
    }

    #[test]
    fn option_and_rsarray_conversions_validate_variant() {
        let some = ScriptValue::from(Some(42_i32));
        assert_eq!(Option::<i32>::try_from(some.clone()).unwrap(), Some(42));
        assert_eq!(Option::<i32>::try_from(some.to_ref()).unwrap(), Some(42));
        let none = ScriptValue::from(Option::<i32>::None);
        assert_eq!(Option::<i32>::try_from(none.clone()).unwrap(), None);
        assert_eq!(Option::<i32>::try_from(none.to_ref()).unwrap(), None);

        let error = Option::<i32>::try_from(ScriptValue::Int32(1)).unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);

        let owned = ScriptValue::from(vec![
            ScriptValue::String("a".into()),
            ScriptValue::String("b".into()),
        ]);
        let array: RsArray<String> = RsArray::try_from(owned.clone()).unwrap();
        assert_eq!(array.as_slice(), &["a".to_owned(), "b".to_owned()]);
        let borrowed: RsArray<&str> = RsArray::try_from(owned.to_ref()).unwrap();
        assert_eq!(borrowed.as_slice(), &["a", "b"]);
    }

    #[test]
    fn struct_bytes_are_opaque_and_typed_decode_checks_layout() {
        let bytes = 42_i32.to_le_bytes();
        let value = ScriptValue::Struct {
            type_id: TypeId::new(99),
            bytes: bytes.to_vec().into_boxed_slice(),
        };
        assert_eq!(value.as_struct_type_id().unwrap(), TypeId::new(99));
        assert_eq!(value.as_struct_bytes().unwrap(), bytes);
        let view = value.to_ref();
        let structure = view.as_struct().unwrap();
        assert_eq!(structure.type_id(), TypeId::new(99));
        assert_eq!(structure.len(), 4);
        assert!(!structure.is_empty());

        assert_eq!(structure.decode::<i32>().unwrap(), 42);
        assert_eq!(structure.decode_with_type_id::<i32>(TypeId::new(99)).unwrap(), 42);
        let error = structure.decode_with_type_id::<i32>(TypeId::new(1)).unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
        assert!(error.context().unwrap().expected.as_deref().unwrap().contains("TypeId"));
        assert_eq!(structure.to_owned(), value);

        let short = ScriptValue::Struct {
            type_id: TypeId::new(99),
            bytes: vec![1, 2].into_boxed_slice(),
        };
        let error = short.as_struct().unwrap().decode::<i32>().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
        assert!(error.context().is_some());

        let mut misaligned_source = vec![0u8; 5];
        misaligned_source[1..5].copy_from_slice(&7_i32.to_le_bytes());
        let misaligned_view = ScriptStructRef::new(TypeId::new(1), &misaligned_source[1..5]);
        assert_ne!(misaligned_view.bytes().as_ptr() as usize % 4, 0);
        assert_eq!(misaligned_view.decode::<i32>().unwrap(), 7);

        let bool_value = ScriptValue::Struct {
            type_id: TypeId::new(1),
            bytes: vec![1].into_boxed_slice(),
        };
        assert!(bool_value.as_struct().unwrap().decode::<bool>().unwrap());
    }

    #[test]
    fn delegate_payload_round_trips_and_borrows_bindings() {
        let mut delegate = DelegateValue::new(DelegateKind::Multicast);
        delegate.push_binding(ObjectId::new(11), "OnEvent");
        delegate.push_binding(ObjectId::new(12), "HandleEvent");
        let value = ScriptValue::from(delegate.clone());
        let view = value.to_ref();
        let delegate_view = view.as_delegate().unwrap();
        assert_eq!(delegate_view.kind(), DelegateKind::Multicast);
        assert_eq!(delegate_view.len(), 2);
        assert!(!delegate_view.is_empty());
        let bindings: Vec<DelegateBindingRef<'_>> = delegate_view.bindings().collect();
        assert_eq!(bindings.len(), 2);
        assert_eq!(bindings[0].object, ObjectId::new(11));
        assert_eq!(bindings[0].function, "OnEvent");
        assert_eq!(bindings[1].function, "HandleEvent");
        assert_eq!(delegate_view.to_owned(), delegate);
        assert_eq!(delegate_view.to_owned(), delegate);
        assert_eq!(ScriptValue::from(&delegate), value);
        assert_eq!(DelegateValue::try_from(value.clone()).unwrap(), delegate);
        assert_eq!(ScriptValue::from(delegate.clone()), value);

        let borrowed_refs = [
            DelegateBindingRef {
                object: ObjectId::new(1),
                function: "A",
            },
            DelegateBindingRef {
                object: ObjectId::new(2),
                function: "B",
            },
        ];
        let borrowed = DelegateValueRef::from_refs(DelegateKind::Single, &borrowed_refs);
        assert_eq!(borrowed.len(), 2);
        assert_eq!(borrowed.bindings().next().unwrap().function, "A");
        assert!(DelegateValueRef::empty(DelegateKind::Sparse).is_empty());

        let owned_bindings = [DelegateBinding::new(ObjectId::new(3), "Run")];
        let parts = DelegateValueRef::from_parts(DelegateKind::Single, &owned_bindings);
        assert_eq!(parts.to_owned().bindings.len(), 1);
    }

    #[test]
    fn owned_script_value_wire_decode_reports_errors() {
        assert_eq!(
            ScriptValue::try_from(&OwnedScriptValue::number_bits(sys::SCRIPT_TYPE_BOOL, 1))
                .unwrap(),
            ScriptValue::Bool(true)
        );
        assert_eq!(
            ScriptValue::try_from(&OwnedScriptValue::number_bits(sys::SCRIPT_TYPE_BOOL, 0))
                .unwrap(),
            ScriptValue::Bool(false)
        );
        assert_eq!(
            ScriptValue::try_from(&OwnedScriptValue::number_bits(sys::SCRIPT_TYPE_BOOL, 2))
                .unwrap_err()
                .code(),
            ScriptErrorCode::ConversionFailed
        );

        for (kind, value, expected) in [
            (sys::SCRIPT_TYPE_INT8, (-7_i8) as i64 as u64, ScriptValue::Int8(-7)),
            (sys::SCRIPT_TYPE_INT16, (-300_i16) as i64 as u64, ScriptValue::Int16(-300)),
            (sys::SCRIPT_TYPE_INT32, (-70_000_i32) as i64 as u64, ScriptValue::Int32(-70_000)),
            (sys::SCRIPT_TYPE_INT64, i64::MIN as u64, ScriptValue::Int64(i64::MIN)),
            (sys::SCRIPT_TYPE_UINT8, 200, ScriptValue::UInt8(200)),
            (sys::SCRIPT_TYPE_UINT16, 60_000, ScriptValue::UInt16(60_000)),
            (sys::SCRIPT_TYPE_UINT32, u64::from(u32::MAX), ScriptValue::UInt32(u32::MAX)),
            (sys::SCRIPT_TYPE_UINT64, u64::MAX, ScriptValue::UInt64(u64::MAX)),
        ] {
            let decoded =
                ScriptValue::try_from(&OwnedScriptValue::number_bits(kind, value)).unwrap();
            assert_eq!(decoded, expected);
        }

        assert_eq!(
            ScriptValue::try_from(&OwnedScriptValue::number(sys::SCRIPT_TYPE_FLOAT, 1.5)).unwrap(),
            ScriptValue::Float(1.5)
        );
        assert_eq!(
            ScriptValue::try_from(&OwnedScriptValue::number(sys::SCRIPT_TYPE_DOUBLE, 2.5)).unwrap(),
            ScriptValue::Double(2.5)
        );
        assert_eq!(
            ScriptValue::try_from(&OwnedScriptValue::object(sys::SCRIPT_TYPE_OBJECT, 8)).unwrap(),
            ScriptValue::Object(ObjectId::new(8))
        );

        let text = FText::new("hello");
        let wire = text.to_wire();
        let owned_text =
            OwnedScriptValue::text(sys::SCRIPT_TYPE_TEXT, Some(CString::new(wire).unwrap()));
        assert_eq!(ScriptValue::try_from(&owned_text).unwrap(), ScriptValue::Text(text));

        let bad_text = OwnedScriptValue::text(
            sys::SCRIPT_TYPE_TEXT,
            Some(CString::new("not-a-frame").unwrap()),
        );
        assert_eq!(
            ScriptValue::try_from(&bad_text).unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );

        let missing_string = OwnedScriptValue::number(sys::SCRIPT_TYPE_STRING, 0.0);
        assert_eq!(
            ScriptValue::try_from(&missing_string).unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );

        let invalid_utf8 = OwnedScriptValue::text(
            sys::SCRIPT_TYPE_STRING,
            Some(CString::new(vec![0xFF, b'a']).unwrap()),
        );
        assert_eq!(
            ScriptValue::try_from(&invalid_utf8).unwrap_err().code(),
            ScriptErrorCode::InvalidUtf8
        );

        let invalid_name =
            OwnedScriptValue::text(sys::SCRIPT_TYPE_NAME, Some(CString::new(vec![0xFF]).unwrap()));
        assert_eq!(
            ScriptValue::try_from(&invalid_name).unwrap_err().code(),
            ScriptErrorCode::InvalidUtf8
        );

        let unknown = OwnedScriptValue::number(9999, 1.0);
        let error = ScriptValue::try_from(&unknown).unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::ConversionFailed);
        assert!(error.context().is_some());
        assert_eq!(
            ScriptValue::try_from(&OwnedScriptValue::default()).unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );
        let unsupported = OwnedScriptValue::number(sys::SCRIPT_TYPE_STRUCT, 0.0);
        assert_eq!(
            ScriptValue::try_from(&unsupported).unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );
        let interface = OwnedScriptValue::object(sys::SCRIPT_TYPE_INTERFACE, 1);
        assert_eq!(
            ScriptValue::try_from(&interface).unwrap_err().code(),
            ScriptErrorCode::ConversionFailed
        );
    }

    #[test]
    fn borrowed_conversions_compile_and_extract_borrowed_data() {
        fn borrowed_str<'a>(value: &'a ScriptValue) -> ScriptResult<&'a str> {
            <&'a str>::try_from(value.to_ref())
        }

        let value = ScriptValue::String("hello".into());
        assert_eq!(borrowed_str(&value).unwrap(), "hello");

        fn borrowed_array<'a>(value: &'a ScriptValue) -> ScriptResult<ScriptArrayRef<'a>> {
            value.as_array()
        }
        let array = ScriptValue::Array(vec![ScriptValue::Int64(1 << 40)]);
        let view: ScriptArrayRef<'_> = borrowed_array(&array).unwrap();
        assert_eq!(view.get(0).unwrap().as_i64().unwrap(), 1 << 40);

        let struct_ref: ScriptStructRef<'_> = ScriptStructRef::new(TypeId::new(1), &[]);
        assert!(struct_ref.is_empty());
        assert!(struct_ref.decode::<()>().is_ok());
    }
}
