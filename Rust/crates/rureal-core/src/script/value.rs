//! 脚本属性基于路径的值同步。
//!
//! 脚本属性、结构体字段与容器元素均通过 [`Path`] 寻址。容器、结构体与标量
//! 均实现 [`RurealValue`]，因此嵌套容器与容器内结构体共用同一条编组路径。

use core::marker::PhantomData;
use std::ffi::CString;

use rureal_sys as sys;

use crate::script::{self, ScriptValue};
use crate::{RsArray, RsMap, RsSet, UObj};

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
    string: Option<CString>,
    object: u64,
}

impl OwnedScriptValue {
    /// 指定种类的数值。
    pub fn number(kind: u32, number: f64) -> Self {
        Self {
            kind,
            number,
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

    /// 以 ABI 形式借用该值；结果不得比 `self` 存活更久。
    pub fn as_value(&self) -> ScriptValue {
        if let Some(string) = &self.string {
            return ScriptValue::string(self.kind, string.as_ptr());
        }

        if is_object_kind(self.kind) {
            return ScriptValue::object_with_kind(self.kind, self.object);
        }

        ScriptValue::number(self.kind, self.number)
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

/// 用作 Blueprint 属性的 `#[uenum]` 类型的转换契约。
pub trait ScriptEnum: Sized {
    /// 将反射的数值转换为枚举（若有效）。
    fn from_i64(value: i64) -> Option<Self>;

    /// 将枚举转换为其反射的数值。
    fn as_i64(&self) -> i64;

    /// 无效反射值使用的回退变体；`#[uenum]` 选择数值 0 的变体，否则选择首个变体。
    fn default_value() -> Self;
}

/// 在宿主与 Rust 镜像之间同步单个脚本字段。
pub trait RurealValue: Sized {
    /// 该值的 ABI 类型种类。
    const KIND: u32;

    /// 读取 `path` 所指向的值。
    fn read_property(object_id: u64, path: &Path) -> Self;

    /// 写入 `path` 所指向的值。
    fn write_property(&self, object_id: u64, path: &Path);
}

macro_rules! number_value {
    ($type:ty, $kind:expr) => {
        impl RurealValue for $type {
            const KIND: u32 = $kind;

            fn read_property(object_id: u64, path: &Path) -> Self {
                script::access::get_element_number(object_id, path, 0, Self::KIND, SIDE_VALUE)
                    as Self
            }

            fn write_property(&self, object_id: u64, path: &Path) {
                let _ = script::access::set_element_number(
                    object_id,
                    path,
                    0,
                    Self::KIND,
                    SIDE_VALUE,
                    *self as f64,
                );
            }
        }
    };
}

number_value!(i32, sys::SCRIPT_TYPE_INT32);
number_value!(u32, sys::SCRIPT_TYPE_INT32);
number_value!(f32, sys::SCRIPT_TYPE_FLOAT);
number_value!(f64, sys::SCRIPT_TYPE_DOUBLE);
number_value!(u8, sys::SCRIPT_TYPE_UINT8);
number_value!(i16, sys::SCRIPT_TYPE_INT16);
number_value!(u16, sys::SCRIPT_TYPE_UINT16);
number_value!(i64, sys::SCRIPT_TYPE_INT64);
number_value!(u64, sys::SCRIPT_TYPE_UINT64);
number_value!(i8, sys::SCRIPT_TYPE_INT8);

impl RurealValue for bool {
    const KIND: u32 = sys::SCRIPT_TYPE_BOOL;

    fn read_property(object_id: u64, path: &Path) -> Self {
        script::access::get_element_number(object_id, path, 0, Self::KIND, SIDE_VALUE) != 0.0
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::set_element_number(
            object_id,
            path,
            0,
            Self::KIND,
            SIDE_VALUE,
            u8::from(*self) as f64,
        );
    }
}

impl RurealValue for String {
    const KIND: u32 = sys::SCRIPT_TYPE_STRING;

    fn read_property(object_id: u64, path: &Path) -> Self {
        script::access::get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ =
            script::access::set_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE, self);
    }
}

impl<T: ?Sized> RurealValue for UObj<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_OBJECT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        UObj::from_id(script::access::get_element_object(object_id, path, 0, SIDE_VALUE))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::set_element_object(object_id, path, 0, SIDE_VALUE, self.id());
    }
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
        UObj::<T>::from_id(self.id).is_valid()
    }

    /// 实现该接口的对象的非拥有视图。
    pub fn object(&self) -> UObj<T> {
        UObj::from_id(self.id)
    }

    /// 以类型化参数调用 Blueprint 接口函数。
    ///
    /// 函数先在实现类上解析，再在其实现的接口上解析。字符串返回值尚未提供。
    pub fn call(
        &self,
        function_name: &str,
        args: &[crate::delegate::Value<'_>],
    ) -> Option<InterfaceResult> {
        let reflection = crate::binds::reflection()?;
        let name = CString::new(function_name).ok()?;
        let owned: Vec<OwnedScriptValue> =
            args.iter().map(ToOwnedScriptValue::to_owned_script_value).collect();
        let values: Vec<ScriptValue> = owned.iter().map(OwnedScriptValue::as_value).collect();
        let mut result = ScriptValue::default();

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
                values.len() as i32,
                &mut result,
            )
        };
        if !accepted {
            return None;
        }

        Some(match result.kind {
            sys::SCRIPT_TYPE_INT32 => InterfaceResult::I32(result.number as i32),
            sys::SCRIPT_TYPE_FLOAT => InterfaceResult::F32(result.number as f32),
            sys::SCRIPT_TYPE_DOUBLE => InterfaceResult::F64(result.number),
            sys::SCRIPT_TYPE_BOOL => InterfaceResult::Bool(result.number != 0.0),
            sys::SCRIPT_TYPE_UINT8 => InterfaceResult::U8(result.number as u8),
            sys::SCRIPT_TYPE_INTERFACE => InterfaceResult::Interface(result.object),
            sys::SCRIPT_TYPE_OBJECT => InterfaceResult::Object(result.object),
            _ => InterfaceResult::Void,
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
        Self::from_id(script::access::get_element_object(object_id, path, 0, SIDE_VALUE))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::set_element_object(object_id, path, 0, SIDE_VALUE, self.id);
    }
}

impl<T: RurealValue> RurealValue for RsArray<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_ARRAY;

    fn read_property(object_id: u64, path: &Path) -> Self {
        let mut result = Self::new();
        let length = script::access::container_length(object_id, path);
        for index in 0..length.max(0) {
            let child = path.with_segment(Self::KIND, index, SIDE_VALUE);
            result.push(T::read_property(object_id, &child));
        }
        result
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::resize_array(object_id, path, self.len() as i32);
        for (index, value) in self.iter().enumerate() {
            let child = path.with_segment(Self::KIND, index as i32, SIDE_VALUE);
            value.write_property(object_id, &child);
        }
    }
}

impl<K, V> RurealValue for RsMap<K, V>
where
    K: RurealValue + ToOwnedScriptValue + crate::script::container::RurealKey,
    V: RurealValue + ToOwnedScriptValue,
{
    const KIND: u32 = sys::SCRIPT_TYPE_MAP;

    fn read_property(object_id: u64, path: &Path) -> Self {
        let mut result = Self::new();
        let length = script::access::container_length(object_id, path);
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

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::clear_container(object_id, path);
        for (index, (key, value)) in self.iter().enumerate() {
            let index = index as i32;
            let key = key.to_owned_script_value().as_value();
            let value_path = path.with_segment(Self::KIND, index, SIDE_VALUE);

            if is_complex_kind(V::KIND) {
                let _ = script::access::add_map_container(object_id, path, &key, V::KIND);
                value.write_property(object_id, &value_path);
            } else {
                let value = value.to_owned_script_value().as_value();
                let _ = script::access::add_map_value(object_id, path, &key, &value);
            }
        }
    }
}

impl<T> RurealValue for RsSet<T>
where
    T: RurealValue + ToOwnedScriptValue + crate::script::container::RurealKey,
{
    const KIND: u32 = sys::SCRIPT_TYPE_SET;

    fn read_property(object_id: u64, path: &Path) -> Self {
        let mut result = Self::new();
        let length = script::access::container_length(object_id, path);
        for index in 0..length.max(0) {
            let child = path.with_segment(Self::KIND, index, SIDE_VALUE);
            result.insert(T::read_property(object_id, &child));
        }
        result
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::clear_container(object_id, path);
        for value in self.iter() {
            let value = value.to_owned_script_value().as_value();
            let _ = script::access::add_set_value(object_id, path, &value);
        }
    }
}

macro_rules! number_owned_value {
    ($type:ty, $kind:expr) => {
        impl ToOwnedScriptValue for $type {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                OwnedScriptValue {
                    kind: $kind,
                    number: *self as f64,
                    ..OwnedScriptValue::default()
                }
            }
        }
    };
}

number_owned_value!(i32, sys::SCRIPT_TYPE_INT32);
number_owned_value!(u32, sys::SCRIPT_TYPE_INT32);
number_owned_value!(f32, sys::SCRIPT_TYPE_FLOAT);
number_owned_value!(f64, sys::SCRIPT_TYPE_DOUBLE);
number_owned_value!(u8, sys::SCRIPT_TYPE_UINT8);
number_owned_value!(i16, sys::SCRIPT_TYPE_INT16);
number_owned_value!(u16, sys::SCRIPT_TYPE_UINT16);
number_owned_value!(i64, sys::SCRIPT_TYPE_INT64);
number_owned_value!(u64, sys::SCRIPT_TYPE_UINT64);
number_owned_value!(i8, sys::SCRIPT_TYPE_INT8);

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
        Self::from_id(script::access::get_element_object(object_id, path, 0, SIDE_VALUE))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::set_element_object(object_id, path, 0, SIDE_VALUE, self.id());
    }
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
        Self::from_id(script::access::get_element_object(object_id, path, 0, SIDE_VALUE))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = script::access::set_element_object(object_id, path, 0, SIDE_VALUE, self.id());
    }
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

// 复杂值通过各自的路径写入，而不是作为标量脚本值；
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
                ..OwnedScriptValue::default()
            },
            Value::U8(value) => OwnedScriptValue {
                kind: sys::SCRIPT_TYPE_UINT8,
                number: f64::from(value),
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_owned_values_keep_their_kind() {
        let value = 3i32.to_owned_script_value().as_value();
        assert_eq!(value.kind, sys::SCRIPT_TYPE_INT32);
        assert_eq!(value.number, 3.0);

        let value = true.to_owned_script_value().as_value();
        assert_eq!(value.kind, sys::SCRIPT_TYPE_BOOL);
        assert_eq!(value.number, 1.0);
    }
}
