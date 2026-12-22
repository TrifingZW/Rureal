//! 脚本属性基于路径的值同步。
//!
//! 脚本属性、结构体字段与容器元素均通过 [`Path`] 寻址。容器、结构体与标量
//! 均实现 [`RurealValue`]，因此嵌套容器与容器内结构体共用同一条编组路径。

use core::marker::PhantomData;
use std::ffi::CString;

use rureal_sys as sys;

use crate::object::UObjView;
use crate::script::{self, ScriptValue as RawScriptValue};
use crate::{RsArray, RsMap, RsSet, UObj};

/// 在旧 [`RurealValue::write_property`] 兼容边界记录整值写入失败。
pub(super) fn warn_write_failure<T: RurealValue>(object_id: u64, path: &Path) {
    crate::log_warn(&format!(
        "ReplacePathValue failed for object {object_id}, property {:?}, kind {} ({}); no incremental write attempted",
        path.name(),
        T::KIND,
        core::any::type_name::<T>(),
    ));
}

#[path = "property_value_encoder.rs"]
mod property_value_encoder;
pub use property_value_encoder::PropertyValueEncoder;

#[path = "dynamic_value.rs"]
mod dynamic_value;
pub use dynamic_value::*;

/// 属性路径：点号分隔的字段名、容器下钻与字段后缀。
#[derive(Clone, Default)]
pub struct Path {
    name: CString,
    segments: Vec<sys::RsScriptPathSegment>,
    field: Option<CString>,
}

impl Path {
    /// 创建一个以类属性或点号分隔结构体字段为根的路径。
    pub fn new(name: &str) -> Self {
        Self {
            name: CString::new(name).unwrap_or_default(),
            segments: Vec::new(),
            field: None,
        }
    }

    /// 创建下钻到某个容器元素的子路径。
    pub fn with_segment(&self, kind: u32, index: i32, side: u32) -> Self {
        let mut child = self.clone();
        // The host resolves the dotted root before container segments and `field` after them.
        if child.segments.is_empty()
            && let Some(field) = child.field.take()
        {
            child.name = CString::new(format!("{}.{}", child.name(), field.to_string_lossy()))
                .unwrap_or_default();
        }
        child.segments.push(sys::RsScriptPathSegment {
            kind,
            index,
            side,
            pad: 0,
        });
        child
    }

    /// 追加一个结构体字段（嵌套结构体用点号分隔）。
    pub fn with_field(&self, field: &str) -> Self {
        let mut child = self.clone();
        child.field = Some(match &self.field {
            Some(existing) => {
                let mut text = existing.to_string_lossy().into_owned();
                text.push('.');
                text.push_str(field);
                CString::new(text).unwrap_or_default()
            }
            None => CString::new(field).unwrap_or_default(),
        });
        child
    }

    /// 不包含容器下钻的属性名。
    pub fn name(&self) -> &str {
        self.name.to_str().unwrap_or_default()
    }

    /// 原始 ABI 视图；仅在该路径被借用期间有效。
    pub fn as_raw(&self) -> sys::RsScriptAccessPath {
        sys::RsScriptAccessPath {
            property: self.name.as_ptr(),
            segments: if self.segments.is_empty() {
                core::ptr::null()
            } else {
                self.segments.as_ptr()
            },
            segment_count: self.segments.len() as i32,
            pad: 0,
            field: match &self.field {
                Some(field) => field.as_ptr(),
                None => core::ptr::null(),
            },
        }
    }
}

/// 传给映射/集合插入操作的单个拥有式类型擦除值。
#[derive(Debug, Default)]
pub struct OwnedScriptValue {
    kind: u32,
    number: f64,
    bits: u64,
    string: Option<CString>,
    object: u64,
}

impl OwnedScriptValue {
    /// 指定种类的数值；`i64` / `u64` 必须使用 `number_bits`。
    pub fn number(kind: u32, number: f64) -> Self {
        let value = RawScriptValue::number(kind, number);
        Self {
            kind: value.kind,
            number: value.number,
            bits: value.bits,
            ..Self::default()
        }
    }

    /// 指定种类的精确整数载荷。
    pub fn number_bits(kind: u32, bits: u64) -> Self {
        let value = RawScriptValue::number_bits(kind, bits);
        Self {
            kind: value.kind,
            number: value.number,
            bits: value.bits,
            ..Self::default()
        }
    }

    /// 指定种类的 UTF-8 字符串值。
    pub fn text(kind: u32, string: Option<CString>) -> Self {
        Self {
            kind,
            string,
            ..Self::default()
        }
    }

    /// 指定种类的对象值。
    pub fn object(kind: u32, object: u64) -> Self {
        Self {
            kind,
            object,
            ..Self::default()
        }
    }

    /// 构造供同步宿主调用使用的 ABI 值。返回值不携带生命周期，调用方须保持
    /// `self` 存活，直到宿主不再读取其中的字符串指针。
    pub(super) fn as_value(&self) -> RawScriptValue {
        if let Some(string) = &self.string {
            return RawScriptValue::string(self.kind, string.as_ptr());
        }

        if is_object_kind(self.kind) {
            return RawScriptValue::object_with_kind(self.kind, self.object);
        }

        if is_integer_kind(self.kind) {
            return RawScriptValue::number_bits(self.kind, self.bits);
        }

        RawScriptValue::number(self.kind, self.number)
    }
}

/// 可作为脚本值插入容器的值。
pub trait ToOwnedScriptValue {
    /// 将该值转换为其拥有式 ABI 形式。
    fn to_owned_script_value(&self) -> OwnedScriptValue;
}

/// 映射访问器使用的容器侧选择子。
pub const SIDE_VALUE: u32 = sys::SCRIPT_SIDE_VALUE;
/// 映射键侧选择子。
pub const SIDE_KEY: u32 = sys::SCRIPT_SIDE_KEY;

/// 类型种类是否表示容器。
pub const fn is_container_kind(kind: u32) -> bool {
    matches!(kind, sys::SCRIPT_TYPE_ARRAY | sys::SCRIPT_TYPE_MAP | sys::SCRIPT_TYPE_SET)
}

/// 类型种类是否需要在写入字段前先放置占位符。
pub const fn is_complex_kind(kind: u32) -> bool {
    is_container_kind(kind) || kind == sys::SCRIPT_TYPE_STRUCT
}

const fn is_object_kind(kind: u32) -> bool {
    matches!(kind, sys::SCRIPT_TYPE_OBJECT | sys::SCRIPT_TYPE_INTERFACE | sys::SCRIPT_TYPE_CLASS)
}

/// 是否需要使用 `ScriptValue::bits` 而不是 `number` 传输的数值种类。
pub const fn is_integer_kind(kind: u32) -> bool {
    matches!(
        kind,
        sys::SCRIPT_TYPE_INT32
            | sys::SCRIPT_TYPE_UINT32
            | sys::SCRIPT_TYPE_UINT8
            | sys::SCRIPT_TYPE_BOOL
            | sys::SCRIPT_TYPE_INT16
            | sys::SCRIPT_TYPE_UINT16
            | sys::SCRIPT_TYPE_INT64
            | sys::SCRIPT_TYPE_UINT64
            | sys::SCRIPT_TYPE_INT8
            | sys::SCRIPT_TYPE_ENUM
    )
}

/// 用作 Blueprint 属性的 `#[uenum]` 类型的转换契约。
pub trait ScriptEnum: Sized {
    /// 将反射的数值转换为枚举（若有效）。
    fn from_i64(value: i64) -> Option<Self>;

    /// 将枚举转换为其反射的数值。
    fn as_i64(&self) -> i64;

    /// 无效反射值使用的回退变体；`#[uenum]` 选择数值 0 的变体，否则选择首个变体。
    fn default_value() -> Self;
}

/// Expected reflected schema for checked script property reads.
#[doc(hidden)]
#[repr(transparent)]
pub struct PropertyReadSchema(sys::RsScriptTypeDescriptor);

impl PropertyReadSchema {
    pub const fn leaf(kind: u32) -> Self {
        Self::new(kind, None, None, None)
    }

    pub const fn named(kind: u32, name: &'static core::ffi::CStr) -> Self {
        Self::new(kind, Some(name), None, None)
    }

    pub(super) const fn container(
        kind: u32,
        inner: &'static Self,
        key: Option<&'static Self>,
    ) -> Self {
        Self::new(kind, None, Some(inner), key)
    }

    const fn new(
        kind: u32,
        name: Option<&'static core::ffi::CStr>,
        inner: Option<&'static Self>,
        key: Option<&'static Self>,
    ) -> Self {
        Self(sys::RsScriptTypeDescriptor {
            kind,
            pad: 0,
            type_path: match name {
                Some(name) => name.as_ptr(),
                None => core::ptr::null(),
            },
            inner: Self::descriptor_ptr(inner),
            key: Self::descriptor_ptr(key),
        })
    }

    const fn descriptor_ptr(schema: Option<&'static Self>) -> *const sys::RsScriptTypeDescriptor {
        match schema {
            Some(schema) => &schema.0,
            None => core::ptr::null(),
        }
    }

    pub(super) fn as_raw(&self) -> &sys::RsScriptTypeDescriptor {
        &self.0
    }
}

/// 在宿主与 Rust 镜像之间同步单个脚本字段。
pub trait RurealValue: Sized {
    /// 该值的 ABI 类型种类。
    const KIND: u32;

    /// Whether generated property synchronization must propagate closed script-enum read failures.
    #[doc(hidden)]
    const CONTAINS_SCRIPT_ENUM: bool = false;

    #[doc(hidden)]
    const PROPERTY_READ_SCHEMA: PropertyReadSchema = PropertyReadSchema::leaf(Self::KIND);

    /// 读取 `path` 所指向的值。
    ///
    /// 兼容旧生成代码的默认返回路径：读失败时按类型返回默认值。新的静态与
    /// 生成代码必须使用 [`Self::try_read_property`] 区分失败，不得依赖此处默认值。
    fn read_property(object_id: u64, path: &Path) -> Self;

    /// 写入 `path` 所指向的值。
    ///
    /// 兼容旧生成代码的写入路径；新的静态与生成代码必须使用
    /// [`Self::try_write_property`] 处理编码或宿主拒绝，不得依赖此处回退。
    fn write_property(&self, object_id: u64, path: &Path);

    /// 写入完整值。编码失败、缺少绑定或宿主拒绝时返回 `false`，不回退到逐元素写入。
    fn try_write_property(&self, object_id: u64, path: &Path) -> bool {
        script::access::try_replace_property_value(object_id, path, self)
    }

    /// 发射恰好一个 `Self::KIND` 的节点及其子树。默认不支持整值编码。
    #[doc(hidden)]
    fn encode_property_value(&self, _encoder: &mut PropertyValueEncoder) -> bool {
        false
    }

    /// 读取 `path` 所指向的值；无法无损表示宿主值时返回 `None`。
    ///
    /// 默认实现返回 `None`，要求实现者显式提供可失败读取路径。
    fn try_read_property(_object_id: u64, _path: &Path) -> Option<Self> {
        None
    }
}

macro_rules! encode_owned_leaf {
    () => {
        fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
            encoder.leaf(self.to_owned_script_value())
        }
    };
}

macro_rules! number_value {
    ($type:ty, $kind:expr) => {
        impl RurealValue for $type {
            const KIND: u32 = $kind;

            fn read_property(object_id: u64, path: &Path) -> Self {
                script::access::try_get_element_number(object_id, path, 0, Self::KIND, SIDE_VALUE)
                    .unwrap_or_default() as Self
            }

            fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
                script::access::try_get_element_number(object_id, path, 0, Self::KIND, SIDE_VALUE)
                    .map(|value| value as Self)
            }

            fn write_property(&self, object_id: u64, path: &Path) {
                let _ = script::access::try_set_element_number(
                    object_id,
                    path,
                    0,
                    Self::KIND,
                    SIDE_VALUE,
                    *self as f64,
                );
            }

            encode_owned_leaf!();
        }

        impl ToOwnedScriptValue for $type {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                OwnedScriptValue::number($kind, *self as f64)
            }
        }
    };
}

macro_rules! integer_value {
    ($type:ty, $kind:expr, $from:expr, $to:expr) => {
        impl RurealValue for $type {
            const KIND: u32 = $kind;

            fn read_property(object_id: u64, path: &Path) -> Self {
                $from(
                    script::access::try_get_element_bits(
                        object_id,
                        path,
                        0,
                        Self::KIND,
                        SIDE_VALUE,
                    )
                    .unwrap_or_default(),
                )
            }

            fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
                script::access::try_get_element_bits(object_id, path, 0, Self::KIND, SIDE_VALUE)
                    .map($from)
            }

            fn write_property(&self, object_id: u64, path: &Path) {
                let _ = script::access::try_set_element_bits(
                    object_id,
                    path,
                    0,
                    Self::KIND,
                    SIDE_VALUE,
                    $to(*self),
                );
            }

            encode_owned_leaf!();
        }

        impl ToOwnedScriptValue for $type {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                OwnedScriptValue::number_bits($kind, $to(*self))
            }
        }
    };
}

number_value!(f32, sys::SCRIPT_TYPE_FLOAT);
number_value!(f64, sys::SCRIPT_TYPE_DOUBLE);

integer_value!(i32, sys::SCRIPT_TYPE_INT32, |bits| bits as i32, |value| value as i64 as u64);
integer_value!(u32, sys::SCRIPT_TYPE_UINT32, |bits| bits as u32, u64::from);
integer_value!(u8, sys::SCRIPT_TYPE_UINT8, |bits| bits as u8, u64::from);
integer_value!(i16, sys::SCRIPT_TYPE_INT16, |bits| bits as i16, |value| value as i64 as u64);
integer_value!(u16, sys::SCRIPT_TYPE_UINT16, |bits| bits as u16, u64::from);
integer_value!(i64, sys::SCRIPT_TYPE_INT64, |bits| bits as i64, |value| value as u64);
integer_value!(u64, sys::SCRIPT_TYPE_UINT64, |bits| bits, |value| value);
integer_value!(i8, sys::SCRIPT_TYPE_INT8, |bits| bits as i8, |value| value as i64 as u64);

impl RurealValue for bool {
    const KIND: u32 = sys::SCRIPT_TYPE_BOOL;

    fn read_property(object_id: u64, path: &Path) -> Self {
        script::access::try_get_element_bits(object_id, path, 0, Self::KIND, SIDE_VALUE)
            .unwrap_or_default()
            != 0
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        script::access::try_get_element_bits(object_id, path, 0, Self::KIND, SIDE_VALUE)
            .map(|value| value != 0)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::try_set_element_bits(
            object_id,
            path,
            0,
            Self::KIND,
            SIDE_VALUE,
            u64::from(*self),
        );
    }

    encode_owned_leaf!();
}

impl RurealValue for String {
    const KIND: u32 = sys::SCRIPT_TYPE_STRING;

    fn read_property(object_id: u64, path: &Path) -> Self {
        script::access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)
            .unwrap_or_default()
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        script::access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::try_set_element_string(
            object_id,
            path,
            0,
            Self::KIND,
            SIDE_VALUE,
            self,
        );
    }

    encode_owned_leaf!();
}

impl<T: ?Sized> RurealValue for UObj<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_OBJECT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        UObj::from_id(
            script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE)
                .unwrap_or_default(),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE).map(UObj::from_id)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::try_set_element_object(object_id, path, 0, SIDE_VALUE, self.id());
    }

    encode_owned_leaf!();
}

/// 对象所实现 Blueprint 接口的非拥有句柄。
pub struct UInterface<T: ?Sized = ()> {
    id: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> UInterface<T> {
    /// 包装一个对象 id，但不获取强引用。
    pub const fn from_id(id: u64) -> Self {
        Self {
            id,
            marker: PhantomData,
        }
    }

    /// 宿主对象 id；0 表示空。
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 被引用的对象是否非空且存活。
    pub fn is_valid(&self) -> bool {
        self.object().is_valid()
    }

    /// 实现该接口的对象的非拥有借用视图；生命周期绑定到 `&self`。
    pub fn object(&self) -> UObjView<'_, T> {
        UObjView::new(self.id)
    }

    /// 以类型化参数调用 Blueprint 接口函数。
    ///
    /// 可变引用、输出参数及 `InterfaceResult` 无法表示的返回类型不受支持。
    /// 参数或结果无法编组、目标函数未实现，或同一实例重入借用被拒时返回 `None`。
    pub fn call(
        &self,
        function_name: &str,
        args: &[crate::delegate::Value<'_>],
    ) -> Option<InterfaceResult> {
        let reflection = crate::binds::reflection()?;
        let name = CString::new(function_name).ok()?;
        let count = i32::try_from(args.len()).ok()?;
        let owned: Vec<OwnedScriptValue> =
            args.iter().map(ToOwnedScriptValue::to_owned_script_value).collect();
        let values: Vec<RawScriptValue> = owned.iter().map(OwnedScriptValue::as_value).collect();
        let mut result = RawScriptValue::default();

        // SAFETY: 名称与值在调用期间保持有效；宿主拥有该对象，
        // 且至多写入一个结果值。
        let accepted = unsafe {
            (reflection.call_interface_function)(
                self.id,
                name.as_ptr(),
                if values.is_empty() {
                    core::ptr::null()
                } else {
                    values.as_ptr()
                },
                count,
                &mut result,
            )
        };
        if !accepted {
            return None;
        }

        InterfaceResult::from_script_value(result)
    }
}

impl InterfaceResult {
    /// Decode only the result discriminants supported by the dynamic interface protocol.
    fn from_script_value(result: RawScriptValue) -> Option<Self> {
        Some(match result.kind {
            0 => Self::Void,
            sys::SCRIPT_TYPE_INT32 => Self::I32(result.bits as i32),
            sys::SCRIPT_TYPE_UINT32 => Self::U32(result.bits as u32),
            sys::SCRIPT_TYPE_FLOAT => Self::F32(result.number as f32),
            sys::SCRIPT_TYPE_DOUBLE => Self::F64(result.number),
            sys::SCRIPT_TYPE_BOOL => Self::Bool(result.bits != 0),
            sys::SCRIPT_TYPE_UINT8 => Self::U8(result.bits as u8),
            sys::SCRIPT_TYPE_INTERFACE => Self::Interface(result.object),
            sys::SCRIPT_TYPE_OBJECT => Self::Object(result.object),
            _ => return None,
        })
    }
}

/// 动态 Blueprint 接口调用的结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InterfaceResult {
    /// 函数无返回值。
    Void,
    /// `int32` 结果。
    I32(i32),
    /// `uint32` 结果。
    U32(u32),
    /// `float` 结果。
    F32(f32),
    /// `double` 结果。
    F64(f64),
    /// `bool` 结果。
    Bool(bool),
    /// `uint8` 结果。
    U8(u8),
    /// 对象 id 结果。
    Object(u64),
    /// 接口对象 id 结果。
    Interface(u64),
}

impl<T: ?Sized> Default for UInterface<T> {
    fn default() -> Self {
        Self::from_id(0)
    }
}

impl<T: ?Sized> Clone for UInterface<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for UInterface<T> {}

impl<T: ?Sized> core::fmt::Debug for UInterface<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "UInterface({})", self.id)
    }
}

impl<T: ?Sized> RurealValue for UInterface<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_INTERFACE;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_id(
            script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE)
                .unwrap_or_default(),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE).map(Self::from_id)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::try_set_element_object(object_id, path, 0, SIDE_VALUE, self.id);
    }

    encode_owned_leaf!();
}

impl<T: RurealValue> RurealValue for RsArray<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_ARRAY;
    const CONTAINS_SCRIPT_ENUM: bool = T::CONTAINS_SCRIPT_ENUM;
    const PROPERTY_READ_SCHEMA: PropertyReadSchema =
        PropertyReadSchema::container(Self::KIND, &T::PROPERTY_READ_SCHEMA, None);

    fn read_property(object_id: u64, path: &Path) -> Self {
        let mut result = Self::new();
        let length =
            script::access::try_container_length::<Self>(object_id, path).unwrap_or_default();
        for index in 0..length.max(0) {
            let child = path.with_segment(Self::KIND, index, SIDE_VALUE);
            result.push(T::read_property(object_id, &child));
        }
        result
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        let length = script::access::try_container_length::<Self>(object_id, path)?;
        (0..length)
            .map(|index| {
                let child = path.with_segment(Self::KIND, index, SIDE_VALUE);
                T::try_read_property(object_id, &child)
            })
            .collect()
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        if !self.try_write_property(object_id, path) {
            warn_write_failure::<Self>(object_id, path);
        }
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| self.iter().all(|value| encoder.value(value)))
    }
}

impl<K, V> RurealValue for RsMap<K, V>
where
    K: RurealValue + ToOwnedScriptValue + crate::script::container::RurealKey,
    V: RurealValue + ToOwnedScriptValue,
{
    const KIND: u32 = sys::SCRIPT_TYPE_MAP;
    const CONTAINS_SCRIPT_ENUM: bool = K::CONTAINS_SCRIPT_ENUM || V::CONTAINS_SCRIPT_ENUM;
    const PROPERTY_READ_SCHEMA: PropertyReadSchema = PropertyReadSchema::container(
        Self::KIND,
        &V::PROPERTY_READ_SCHEMA,
        Some(&K::PROPERTY_READ_SCHEMA),
    );

    fn read_property(object_id: u64, path: &Path) -> Self {
        let mut result = Self::new();
        let length =
            script::access::try_container_length::<Self>(object_id, path).unwrap_or_default();
        for index in 0..length.max(0) {
            let key_path = path.with_segment(Self::KIND, index, SIDE_KEY);
            let value_path = path.with_segment(Self::KIND, index, SIDE_VALUE);
            result.insert(
                K::read_property(object_id, &key_path),
                V::read_property(object_id, &value_path),
            );
        }
        result
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        let length = script::access::try_container_length::<Self>(object_id, path)?;
        (0..length)
            .map(|index| {
                let key_path = path.with_segment(Self::KIND, index, SIDE_KEY);
                let value_path = path.with_segment(Self::KIND, index, SIDE_VALUE);
                Some((
                    K::try_read_property(object_id, &key_path)?,
                    V::try_read_property(object_id, &value_path)?,
                ))
            })
            .collect()
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        if !self.try_write_property(object_id, path) {
            warn_write_failure::<Self>(object_id, path);
        }
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            self.iter()
                .all(|(key, value)| encoder.value_or_leaf(key) && encoder.value_or_leaf(value))
        })
    }
}

impl<T> RurealValue for RsSet<T>
where
    T: RurealValue + ToOwnedScriptValue + crate::script::container::RurealKey,
{
    const KIND: u32 = sys::SCRIPT_TYPE_SET;
    const CONTAINS_SCRIPT_ENUM: bool = T::CONTAINS_SCRIPT_ENUM;
    const PROPERTY_READ_SCHEMA: PropertyReadSchema =
        PropertyReadSchema::container(Self::KIND, &T::PROPERTY_READ_SCHEMA, None);

    fn read_property(object_id: u64, path: &Path) -> Self {
        let mut result = Self::new();
        let length =
            script::access::try_container_length::<Self>(object_id, path).unwrap_or_default();
        for index in 0..length.max(0) {
            let child = path.with_segment(Self::KIND, index, SIDE_VALUE);
            result.insert(T::read_property(object_id, &child));
        }
        result
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        let length = script::access::try_container_length::<Self>(object_id, path)?;
        (0..length)
            .map(|index| {
                let child = path.with_segment(Self::KIND, index, SIDE_VALUE);
                T::try_read_property(object_id, &child)
            })
            .collect()
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        if !self.try_write_property(object_id, path) {
            warn_write_failure::<Self>(object_id, path);
        }
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| self.iter().all(|value| encoder.value_or_leaf(value)))
    }
}

impl<T: ToOwnedScriptValue> ToOwnedScriptValue for Option<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        match self {
            Some(value) => value.to_owned_script_value(),
            None => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_OPTIONAL,
                ..OwnedScriptValue::default()
            },
        }
    }
}

impl ToOwnedScriptValue for bool {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue {
            kind: sys::SCRIPT_TYPE_BOOL,
            number: u8::from(*self) as f64,
            bits: u64::from(*self),
            ..OwnedScriptValue::default()
        }
    }
}

impl ToOwnedScriptValue for String {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue {
            kind: sys::SCRIPT_TYPE_STRING,
            string: CString::new(self.as_str()).ok(),
            ..OwnedScriptValue::default()
        }
    }
}

impl ToOwnedScriptValue for &str {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue {
            kind: sys::SCRIPT_TYPE_STRING,
            string: CString::new(*self).ok(),
            ..OwnedScriptValue::default()
        }
    }
}

/// 兼容说明：ABI 拥有值仅保留对象 id，不持有强引用；需要拥有式存活保证时
/// 保留源 [`UObj`] 句柄或使用 `OwnedScriptObject` 替代路径。
impl<T: ?Sized> ToOwnedScriptValue for UObj<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue {
            kind: sys::SCRIPT_TYPE_OBJECT,
            object: self.id(),
            ..OwnedScriptValue::default()
        }
    }
}

impl<T: ?Sized> RurealValue for crate::script::weak_ptr::WeakObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_WEAK_OBJECT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_id(
            script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE)
                .unwrap_or_default(),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE).map(Self::from_id)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::try_set_element_object(object_id, path, 0, SIDE_VALUE, self.id());
    }

    encode_owned_leaf!();
}

impl<T: ?Sized> ToOwnedScriptValue for crate::script::weak_ptr::WeakObjectPtr<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue {
            kind: sys::SCRIPT_TYPE_WEAK_OBJECT,
            object: self.id(),
            ..OwnedScriptValue::default()
        }
    }
}

impl<T: ?Sized> RurealValue for crate::script::lazy_ptr::LazyObjectPtr<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_LAZY_OBJECT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_id(
            script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE)
                .unwrap_or_default(),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        script::access::try_get_element_object(object_id, path, 0, SIDE_VALUE).map(Self::from_id)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::try_set_element_object(object_id, path, 0, SIDE_VALUE, self.id());
    }

    encode_owned_leaf!();
}

impl<T: ?Sized> ToOwnedScriptValue for crate::script::lazy_ptr::LazyObjectPtr<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue {
            kind: sys::SCRIPT_TYPE_LAZY_OBJECT,
            object: self.id(),
            ..OwnedScriptValue::default()
        }
    }
}

impl<T: ?Sized> ToOwnedScriptValue for UInterface<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue {
            kind: sys::SCRIPT_TYPE_INTERFACE,
            object: self.id,
            ..OwnedScriptValue::default()
        }
    }
}

// 复杂值通过 encode_property_value 递归发射，而不是作为标量脚本值；
// 这些实现仅用于满足映射/集合的类型约束。
impl<T> ToOwnedScriptValue for RsArray<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::default()
    }
}

impl<K: crate::script::container::RurealKey, V> ToOwnedScriptValue for RsMap<K, V> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::default()
    }
}

impl<T: crate::script::container::RurealKey> ToOwnedScriptValue for RsSet<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::default()
    }
}

impl ToOwnedScriptValue for crate::delegate::Value<'_> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        use crate::delegate::Value;
        match *self {
            Value::I32(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_INT32,
                number: f64::from(value),
                bits: value as i64 as u64,
                ..OwnedScriptValue::default()
            },
            Value::F32(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_FLOAT,
                number: f64::from(value),
                ..OwnedScriptValue::default()
            },
            Value::F64(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_DOUBLE,
                number: value,
                ..OwnedScriptValue::default()
            },
            Value::Bool(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_BOOL,
                number: u8::from(value) as f64,
                bits: u64::from(value),
                ..OwnedScriptValue::default()
            },
            Value::U8(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_UINT8,
                number: f64::from(value),
                bits: u64::from(value),
                ..OwnedScriptValue::default()
            },
            Value::Str(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_STRING,
                string: CString::new(value).ok(),
                ..OwnedScriptValue::default()
            },
            Value::Object(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_OBJECT,
                object: value,
                ..OwnedScriptValue::default()
            },
            Value::ObjectChecked(value, _, is_class) => OwnedScriptValue {
                kind: if is_class {
                    sys::SCRIPT_TYPE_CLASS
                } else {
                    sys::SCRIPT_TYPE_OBJECT
                },
                object: value,
                ..OwnedScriptValue::default()
            },
            Value::InterfaceChecked(value, _) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_INTERFACE,
                object: value,
                ..OwnedScriptValue::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::c_char;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};
    use crate::script::container::RurealKey;

    #[test]
    fn named_container_inserts_keep_typed_text_alive() {
        unsafe extern "C" fn container_op(
            _: u64,
            _: *const c_char,
            op: u32,
            access: u32,
            _: i32,
            key: *const RawScriptValue,
            value: *const RawScriptValue,
            _: *mut i32,
            _: *mut sys::RsValueError,
        ) -> bool {
            // SAFETY: The insertion wrapper supplies live ABI values backed by owned C strings.
            unsafe {
                match (op, access) {
                    (3, 1) => {
                        (*key).kind == sys::SCRIPT_TYPE_STRING
                            && (*value).kind == sys::SCRIPT_TYPE_STRING
                            && !(*key).string.is_null()
                            && !(*value).string.is_null()
                            && CStr::from_ptr((*key).string).to_bytes() == "键🦀".as_bytes()
                            && CStr::from_ptr((*value).string).to_bytes().is_empty()
                    }
                    (4, 3) => {
                        (*value).kind == sys::SCRIPT_TYPE_STRING
                            && !(*value).string.is_null()
                            && CStr::from_ptr((*value).string).to_bytes() == "键🦀".as_bytes()
                    }
                    _ => false,
                }
            }
        }

        static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.value_codec_reflection_container_op = Some(container_op);
            reflection
        });
        with_reflection(&REFLECTION, || {
            let key = String::from("键🦀").to_owned_script_value();
            assert!(script::map::add(1, "Map", &key, &"".to_owned_script_value()));
            assert!(script::set::add(1, "Set", &key));
        });
    }

    #[test]
    fn checked_containers_propagate_enum_read_failures_without_losing_empty() {
        const VALID: u64 = 1;
        const UNKNOWN: u64 = 2;
        const MISSING_VALUE: u64 = 3;
        const MISSING_KEY: u64 = 4;
        const EMPTY: u64 = 5;
        const MISSING_CONTAINER: u64 = 6;
        const WRONG_EMPTY_SCHEMA: u64 = 7;
        const WRONG_UNSET_SCHEMA: u64 = 8;
        const UNSET: u64 = 9;

        unsafe extern "C" fn length(id: u64, _: *const sys::RsScriptAccessPath) -> i32 {
            match id {
                EMPTY | WRONG_EMPTY_SCHEMA => 0,
                MISSING_CONTAINER => -1,
                _ => 2,
            }
        }

        unsafe extern "C" fn reject_path_read(
            _: u64,
            _: *const sys::RsScriptAccessPath,
            _: i32,
            _: u32,
            _: u32,
            _: u32,
            _: *mut sys::RsValuePayload,
            _: *mut sys::RsValueError,
        ) -> bool {
            false
        }

        unsafe extern "C" fn read_bits(
            id: u64,
            path: *const sys::RsScriptAccessPath,
            _: i32,
            kind: u32,
            _: u32,
            mode: u32,
            out: *mut sys::RsValuePayload,
            error: *mut sys::RsValueError,
        ) -> bool {
            if kind != sys::SCRIPT_TYPE_ENUM || mode != sys::VALUE_MODE_BITS as u32 || out.is_null()
            {
                return false;
            }
            if !error.is_null() {
                // SAFETY: The host passes a writable error structure.
                unsafe { (*error).clear() };
            }
            // SAFETY: The checked wrapper passes a live path and writable payload; the path
            // owns at least `segment_count` segments for the duration of the call.
            unsafe {
                let path = &*path;
                if path.segment_count == 0 {
                    (*out).bits = if id == UNKNOWN {
                        99
                    } else {
                        0
                    };
                    return true;
                }
                let segment = &*path.segments.add((path.segment_count - 1) as usize);
                if segment.index == 1
                    && ((id == MISSING_VALUE && segment.side == SIDE_VALUE)
                        || (id == MISSING_KEY && segment.side == SIDE_KEY))
                {
                    return false;
                }
                (*out).bits = if id == UNKNOWN && segment.index == 1 {
                    99
                } else {
                    segment.index as u64
                };
                true
            }
        }

        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        enum TestEnum {
            Zero,
            One,
        }

        impl RurealValue for TestEnum {
            const KIND: u32 = sys::SCRIPT_TYPE_ENUM;
            const CONTAINS_SCRIPT_ENUM: bool = true;
            const PROPERTY_READ_SCHEMA: PropertyReadSchema =
                PropertyReadSchema::named(Self::KIND, c"ETestEnum");

            fn read_property(id: u64, path: &Path) -> Self {
                Self::try_read_property(id, path).unwrap_or(Self::Zero)
            }

            fn try_read_property(id: u64, path: &Path) -> Option<Self> {
                match script::access::try_get_element_bits(id, path, 0, Self::KIND, SIDE_VALUE)? {
                    0 => Some(Self::Zero),
                    1 => Some(Self::One),
                    _ => None,
                }
            }

            fn write_property(&self, _: u64, _: &Path) {}
        }

        impl ToOwnedScriptValue for TestEnum {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                OwnedScriptValue::number_bits(Self::KIND, *self as u64)
            }
        }

        impl RurealKey for TestEnum {
            fn key_eq(&self, other: &Self) -> bool {
                self == other
            }

            fn key_hash<H: core::hash::Hasher>(&self, state: &mut H) {
                core::hash::Hash::hash(self, state);
            }
        }

        unsafe extern "C" fn container_state(
            id: u64,
            path: *const sys::RsScriptAccessPath,
            schema: *const sys::RsScriptTypeDescriptor,
        ) -> i32 {
            // SAFETY: The callback borrows the live path and immutable descriptor tree.
            unsafe {
                let schema = &*schema;
                let inner = &*schema.inner;
                if schema.kind == sys::SCRIPT_TYPE_OPTIONAL && inner.kind != sys::SCRIPT_TYPE_ENUM {
                    return match id {
                        MISSING_CONTAINER | WRONG_UNSET_SCHEMA => -1,
                        UNSET => 0,
                        _ => 1,
                    };
                }
                if schema.kind == sys::SCRIPT_TYPE_MAP {
                    assert_eq!((*schema.key).kind, sys::SCRIPT_TYPE_ENUM);
                    assert_eq!(CStr::from_ptr((*schema.key).type_path), c"ETestEnum");
                } else {
                    assert!(schema.key.is_null());
                }
                let leaf = match inner.kind {
                    sys::SCRIPT_TYPE_ARRAY | sys::SCRIPT_TYPE_OPTIONAL => &*inner.inner,
                    _ => inner,
                };
                assert_eq!(leaf.kind, sys::SCRIPT_TYPE_ENUM);
                assert_eq!(CStr::from_ptr(leaf.type_path), c"ETestEnum");
                match (id, schema.kind) {
                    (MISSING_CONTAINER | WRONG_EMPTY_SCHEMA | WRONG_UNSET_SCHEMA, _) => -1,
                    (UNSET | MISSING_KEY, sys::SCRIPT_TYPE_OPTIONAL) => 0,
                    (_, sys::SCRIPT_TYPE_OPTIONAL) => 1,
                    (EMPTY, _) => 0,
                    _ => {
                        assert!(!(*path).property.is_null());
                        2
                    }
                }
            }
        }

        unsafe extern "C" fn path_container_op(
            id: u64,
            path: *const sys::RsScriptAccessPath,
            op: u32,
            _: i32,
            expected: *const sys::RsScriptTypeDescriptor,
            out: *mut sys::RsValuePayload,
            error: *mut sys::RsValueError,
        ) -> bool {
            unsafe {
                if !error.is_null() {
                    unsafe { (*error).clear() };
                }
                let count = match op {
                    crate::script::cell::PATH_CONTAINER_OP_LENGTH => length(id, path),
                    crate::script::cell::PATH_CONTAINER_OP_CHECKED_STATE => {
                        container_state(id, path, expected)
                    }
                    _ => -1,
                };
                if !out.is_null() {
                    unsafe { (*out).count = count };
                }
                count >= 0
            }
        }

        static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.value_codec_reflection_path_read = read_bits;
            reflection.value_codec_reflection_path_container_op = Some(path_container_op);
            reflection
        });
        with_reflection(&REFLECTION, || {
            type Array = RsArray<TestEnum>;
            type Map = RsMap<TestEnum, TestEnum>;
            type Set = RsSet<TestEnum>;
            let path = Path::new("Items");
            assert!(
                Array::try_read_property(VALID, &path)
                    .unwrap()
                    .iter()
                    .copied()
                    .eq([TestEnum::Zero, TestEnum::One])
            );
            assert_eq!(Map::try_read_property(VALID, &path).unwrap().len(), 2);
            assert_eq!(Set::try_read_property(VALID, &path).unwrap().len(), 2);
            assert!(Array::try_read_property(EMPTY, &path).is_some_and(|array| array.is_empty()));
            assert!(Map::try_read_property(EMPTY, &path).is_some_and(|map| map.is_empty()));
            assert!(Set::try_read_property(EMPTY, &path).is_some_and(|set| set.is_empty()));
            for id in [UNKNOWN, MISSING_VALUE, MISSING_CONTAINER, WRONG_EMPTY_SCHEMA] {
                assert!(Array::try_read_property(id, &path).is_none());
                assert!(Map::try_read_property(id, &path).is_none());
                assert!(Set::try_read_property(id, &path).is_none());
            }
            assert!(Map::try_read_property(MISSING_KEY, &path).is_none());
            assert!(RsArray::<Array>::try_read_property(UNKNOWN, &path).is_none());

            type Optional = Option<TestEnum>;
            assert_eq!(Optional::try_read_property(UNSET, &path), Some(None));
            assert_eq!(Optional::try_read_property(VALID, &path), Some(Some(TestEnum::Zero)));
            for id in [UNKNOWN, MISSING_CONTAINER, WRONG_UNSET_SCHEMA] {
                assert_eq!(Optional::try_read_property(id, &path), None);
            }
            assert_eq!(Option::<i32>::try_read_property(MISSING_CONTAINER, &path), None);
            assert!(
                RsArray::<i32>::try_read_property(WRONG_EMPTY_SCHEMA, &path)
                    .is_some_and(|array| array.is_empty())
            );

            type OptionalArray = RsArray<Option<TestEnum>>;
            assert!(
                OptionalArray::try_read_property(VALID, &path)
                    .unwrap()
                    .iter()
                    .copied()
                    .eq([Some(TestEnum::Zero), Some(TestEnum::One)])
            );
            assert!(OptionalArray::try_read_property(UNKNOWN, &path).is_none());
            assert!(OptionalArray::try_read_property(MISSING_VALUE, &path).is_none());
            assert!(
                OptionalArray::try_read_property(MISSING_KEY, &path)
                    .is_some_and(|array| array.iter().all(Option::is_none))
            );

            let field = Path::new("Struct").with_field("Items");
            let element = field.with_segment(sys::SCRIPT_TYPE_ARRAY, 0, SIDE_VALUE);
            assert_eq!(element.name(), "Struct.Items");
            assert!(element.as_raw().field.is_null());
        });

        static WITHOUT_CHECKED_BITS: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.value_codec_reflection_path_container_op = Some(path_container_op);
            reflection.value_codec_reflection_path_read = reject_path_read;
            reflection
        });
        with_reflection(&WITHOUT_CHECKED_BITS, || {
            let path = Path::new("Items");
            assert!(RsArray::<TestEnum>::try_read_property(VALID, &path).is_none());
            assert!(
                RsArray::<TestEnum>::try_read_property(EMPTY, &path)
                    .is_some_and(|array| array.is_empty())
            );
        });

        static WITHOUT_SCHEMA_PROBE: LazyLock<ReflectionBinds> =
            LazyLock::new(ReflectionBinds::unused_for_test);
        with_reflection(&WITHOUT_SCHEMA_PROBE, || {
            let path = Path::new("Items");
            assert!(RsArray::<TestEnum>::try_read_property(EMPTY, &path).is_none());
            assert_eq!(Option::<TestEnum>::try_read_property(UNSET, &path), None);
        });
    }

    /// Unknown result kinds cannot be mistaken for an actual void result.
    #[test]
    fn dynamic_interface_distinguishes_void_from_unsupported_values() {
        let decode = InterfaceResult::from_script_value;
        assert_eq!(decode(RawScriptValue::default()), Some(InterfaceResult::Void));
        assert_eq!(
            decode(RawScriptValue::number(sys::SCRIPT_TYPE_INT32, 42.0)),
            Some(InterfaceResult::I32(42))
        );
        assert_eq!(
            decode(RawScriptValue::number_bits(sys::SCRIPT_TYPE_UINT32, u64::from(u32::MAX))),
            Some(InterfaceResult::U32(u32::MAX))
        );
        assert_eq!(
            decode(RawScriptValue::object_with_kind(sys::SCRIPT_TYPE_OBJECT, 0)),
            Some(InterfaceResult::Object(0))
        );
        for kind in
            [sys::SCRIPT_TYPE_STRING, sys::SCRIPT_TYPE_INT64, sys::SCRIPT_TYPE_OPTIONAL, u32::MAX]
        {
            assert_eq!(
                decode(RawScriptValue {
                    kind,
                    ..RawScriptValue::default()
                }),
                None
            );
        }
    }

    /// 验证拥有式标量保留种类和值。
    #[test]
    fn scalar_owned_values_keep_their_kind() {
        let integer = 3i32.to_owned_script_value();
        let value = integer.as_value();
        assert_eq!(value.kind, sys::SCRIPT_TYPE_INT32);
        assert_eq!(value.number, 3.0);

        let boolean = true.to_owned_script_value();
        let value = boolean.as_value();
        assert_eq!(value.kind, sys::SCRIPT_TYPE_BOOL);
        assert_eq!(value.number, 1.0);
    }

    #[test]
    fn wide_integer_values_use_only_bits() {
        let boundary = 1_i64 << 53;
        for value in [i64::MIN, -boundary - 1, 0, boundary - 1, boundary, boundary + 1, i64::MAX] {
            let raw = value.to_owned_script_value().as_value();
            assert_eq!(raw.kind, sys::SCRIPT_TYPE_INT64);
            assert_eq!(raw.bits as i64, value);
            assert_eq!(raw.number, 0.0);
        }
        let boundary = 1_u64 << 53;
        for value in [0, boundary - 1, boundary, boundary + 1, u64::MAX - 1, u64::MAX] {
            let raw = value.to_owned_script_value().as_value();
            assert_eq!(raw.kind, sys::SCRIPT_TYPE_UINT64);
            assert_eq!(raw.bits, value);
            assert_eq!(raw.number, 0.0);
        }
        for kind in [sys::SCRIPT_TYPE_INT64, sys::SCRIPT_TYPE_UINT64] {
            assert_eq!(OwnedScriptValue::number(kind, 1.0).as_value().kind, 0);
        }
    }

    /// Delegate integer payloads must reach the host's exact `Bits` channel.
    #[test]
    fn delegate_integer_values_populate_the_bits_channel() {
        use crate::delegate::Value as DelegateValue;
        let integer = DelegateValue::I32(-7).to_owned_script_value().as_value();
        assert_eq!(integer.kind, sys::SCRIPT_TYPE_INT32);
        assert_eq!(integer.bits as u32, (-7i32) as u32);

        let boolean = DelegateValue::Bool(true).to_owned_script_value().as_value();
        assert_eq!(boolean.kind, sys::SCRIPT_TYPE_BOOL);
        assert_eq!(boolean.bits, 1);

        let byte = DelegateValue::U8(200).to_owned_script_value().as_value();
        assert_eq!(byte.kind, sys::SCRIPT_TYPE_UINT8);
        assert_eq!(byte.bits, 200);
    }

    /// 验证键和值可以独立拥有 ABI 借用的空字符串和非 ASCII 文本。
    #[test]
    fn owned_strings_keep_independent_abi_buffers() {
        let key = String::from("键🦀").to_owned_script_value();
        let value = "".to_owned_script_value();
        let raw_key = key.as_value();
        let raw_value = value.as_value();

        assert_eq!(raw_key.kind, sys::SCRIPT_TYPE_STRING);
        assert_eq!(raw_value.kind, sys::SCRIPT_TYPE_STRING);
        assert_eq!(raw_key.string, key.string.as_ref().unwrap().as_ptr());
        assert_eq!(raw_value.string, value.string.as_ref().unwrap().as_ptr());
        // SAFETY: 两个 CString 所有者仍存活，ABI 指针指向其 NUL 结尾的缓冲区。
        unsafe {
            assert_eq!(std::ffi::CStr::from_ptr(raw_key.string).to_bytes(), "键🦀".as_bytes());
            assert_eq!(std::ffi::CStr::from_ptr(raw_value.string).to_bytes(), b"");
        }
    }
}
