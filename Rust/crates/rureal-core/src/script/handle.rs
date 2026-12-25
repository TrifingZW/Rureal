//! 反射类型与成员的会话句柄。
//!
//! 句柄在解析时记录宿主反射世代；蓝图重编译、热重载、reinstance 或模块生命周期
//! 变化会使世代递增，旧句柄随即失效并返回 [`ScriptErrorCode::Rejected`]。
//!
//! 当前宿主 ABI 对类与函数提供按路径查找回调，对属性与结构体字段只提供按名称与
//! 种类访问的回调，没有独立的属性查找或类型标签查询。因此属性与结构体字段句柄
//! 的解析阶段校验绑定、游戏线程、反射世代与类路径；读取/写入阶段校验对象 id 与
//! 对象存活（属性句柄还校验对象类）。成员存在性与种类由宿主在写入（布尔返回）与
//! 受检整数/字符串读取上校验；旧式数值与对象读取无法区分缺失成员与零值，调用方
//! 通过 [`HandleValue::PROPERTY_KIND`] 声明期望类型。

use core::borrow::Borrow;
use core::marker::PhantomData;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::CString;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use rureal_sys as sys;

use crate::UInterface;
use crate::binding::binds;
use crate::binding::engine::{FunctionLayout, ObjectPtr};
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::object::UObj;
use crate::script::access;
use crate::script::class_ref::SubclassOf;
use crate::script::convert::{
    try_read_bits, try_read_number, try_read_object, try_read_string, try_read_struct_field_bits,
    try_read_struct_field_number, try_read_struct_field_object, try_read_struct_field_string,
    try_write_bits, try_write_number, try_write_object, try_write_string,
    try_write_struct_field_bits, try_write_struct_field_number, try_write_struct_field_object,
    try_write_struct_field_string,
};
use crate::script::field_path::FFieldPath;
use crate::script::lazy_ptr::LazyObjectPtr;
use crate::script::name::FName;
use crate::script::reflection::{UClass, UFunction};
use crate::script::soft_ptr::{SoftClassPtr, SoftObjectPtr};
use crate::script::text::FText;
use crate::script::utf8_string::FUtf8String;
use crate::script::value::{
    Path, PropertyValueEncoder, RurealValue, SIDE_VALUE, ToOwnedScriptValue,
};
use crate::script::weak_ptr::WeakObjectPtr;

/// 会话内不透明的类型身份。
///
/// 仅在同一运行时会话内有意义，不跨模块或跨热重载保持；稳定身份仍是规范类路径。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeId(u64);

impl TypeId {
    /// 从原始数值构造类型身份，供宿主互操作与测试使用。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回底层原始数值。
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 宿主反射世代。
///
/// 世代变化表示蓝图重编译、reinstance、热重载或模块卸载导致旧的反射指针与布局
/// 失效；持有旧世代的句柄必须视为过期。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReflectionEpoch(u64);

impl ReflectionEpoch {
    /// 从原始数值构造世代，供宿主互操作与测试使用。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回底层原始数值。
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// 读取当前宿主反射世代；仅当绑定可用且处于游戏线程时返回。
    ///
    /// 优先使用宿主句柄注册表的世代绑定；该键不可用时才回退到旧的
    /// 反射世代回调，以保持旧宿主与测试夹具的兼容路径。
    pub fn current() -> Option<Self> {
        if let Some(get_epoch) = binds::handle_epoch_binding() {
            if crate::shutdown_requested() {
                return None;
            }
            // SAFETY: The keyed binding takes no arguments and returns zero off the
            // game thread or when the host registry is unavailable.
            let raw = unsafe { get_epoch() };
            return (raw != 0).then_some(Self(raw));
        }
        crate::binding::engine::reflection_generation().map(Self)
    }

    /// 当前宿主反射世代是否仍等于该句柄记录的世代。
    pub fn is_current(&self) -> bool {
        Self::current().is_some_and(|current| current == *self)
    }
}

/// 记录反射世代的句柄，可用于世代感知缓存。
pub trait EpochScoped {
    /// 句柄解析时记录的反射世代。
    fn handle_epoch(&self) -> ReflectionEpoch;

    /// 缓存命中前的有效性校验；默认实现仅依赖世代检查。
    fn validate_cached(&self) -> ScriptResult<()> {
        Ok(())
    }
}

/// 已解析的引用类型句柄。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassHandle {
    path: Cow<'static, str>,
    class: UClass<()>,
    type_id: TypeId,
    epoch: ReflectionEpoch,
    host_type_id: Option<u32>,
}

impl ClassHandle {
    /// 解析静态规范类路径。
    pub fn resolve(path: &'static str) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Borrowed(path))
    }

    /// 解析动态规范类路径。
    pub fn resolve_owned(path: impl Into<String>) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Owned(path.into()))
    }

    fn resolve_cow(path: Cow<'static, str>) -> ScriptResult<Self> {
        validate_identifier(&path, "class path", &path, "<class>")?;
        let target = path.as_ref();
        if let Some(bindings) = binds::handle_bindings() {
            let Some(class) = UClass::<()>::from_path(target) else {
                return Err(ScriptError::new(ScriptErrorCode::NotFound)
                    .with_context("engine class not found")
                    .with_target(target, "<class>"));
            };
            let resolved =
                resolve_host_type(&bindings, target, HOST_TYPE_KIND_CLASS, target, "<class>")?;
            if resolved.kind != HOST_TYPE_KIND_CLASS {
                return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
                    .with_context("class handle requires a class type")
                    .with_target(target, "<class>")
                    .with_types("class", host_type_kind_name(resolved.kind)));
            }
            return Ok(Self {
                path,
                class,
                type_id: TypeId::new(u64::from(resolved.type_id)),
                epoch: resolved.epoch,
                host_type_id: Some(resolved.type_id),
            });
        }
        let epoch = current_epoch(target, "<class>")?;
        let class = UClass::<()>::from_path(target);
        if !epoch.is_current() {
            return Err(epoch_changed_error(target, "<class>", epoch));
        }
        let Some(class) = class else {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("engine class not found")
                .with_target(target, "<class>"));
        };
        let type_id = intern_type_id(&path);
        Ok(Self {
            path,
            class,
            type_id,
            epoch,
            host_type_id: None,
        })
    }

    /// 规范类路径。
    pub fn path(&self) -> &str {
        &self.path
    }

    /// 会话内类型身份。
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// 解析时记录的反射世代。
    pub fn epoch(&self) -> ReflectionEpoch {
        self.epoch
    }

    /// 底层类对象的宿主 id；0 表示缺失。
    pub fn object_id(&self) -> u64 {
        self.class.id()
    }

    /// 确认反射世代仍为解析时的世代。
    pub fn ensure_epoch(&self) -> ScriptResult<()> {
        if let Some(host_type_id) = self.host_type_id {
            let Some(bindings) = binds::handle_bindings() else {
                return Err(bindings_unavailable_error(self.path(), "<class>"));
            };
            return validate_host_type(&bindings, host_type_id, self.epoch, self.path(), "<class>");
        }
        ensure_epoch(self.epoch, self.path(), "<class>")
    }

    /// 取得底层 `UClass` 视图；世代过期时返回错误。
    pub fn class(&self) -> ScriptResult<UClass<()>> {
        self.ensure_epoch()?;
        Ok(self.class)
    }

    /// 取得底层类对象指针；世代过期时返回错误。
    pub fn object(&self) -> ScriptResult<ObjectPtr> {
        self.ensure_epoch()?;
        Ok(self.class.object())
    }

    fn resolved(&self) -> UClass<()> {
        self.class
    }
}

// SAFETY: `ClassHandle` only copies an opaque host pointer and static/dynamic names.
// It never dereferences the pointer in Rust; every host access validates the game
// thread and reflection epoch first, and the handle does not extend object lifetime.
unsafe impl Send for ClassHandle {}
// SAFETY: shared access only reads names, ids, and the copied pointer; host calls
// validate epoch and thread before use.
unsafe impl Sync for ClassHandle {}

impl EpochScoped for ClassHandle {
    fn handle_epoch(&self) -> ReflectionEpoch {
        self.epoch
    }

    fn validate_cached(&self) -> ScriptResult<()> {
        self.ensure_epoch()
    }
}

/// 已解析的反射函数句柄。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionHandle {
    class: ClassHandle,
    name: Cow<'static, str>,
    function: UFunction,
    host_member_id: Option<u32>,
}

impl FunctionHandle {
    /// 解析静态类路径上的函数。
    pub fn resolve(class_path: &'static str, function_name: &'static str) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Borrowed(class_path), Cow::Borrowed(function_name))
    }

    /// 解析动态类路径上的函数。
    pub fn resolve_owned(
        class_path: impl Into<String>,
        function_name: impl Into<String>,
    ) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Owned(class_path.into()), Cow::Owned(function_name.into()))
    }

    fn resolve_cow(
        class_path: Cow<'static, str>,
        function_name: Cow<'static, str>,
    ) -> ScriptResult<Self> {
        validate_identifier(&class_path, "class path", &class_path, &function_name)?;
        validate_identifier(&function_name, "function name", &class_path, &function_name)?;
        let class_target = class_path.clone();
        let class = ClassHandle::resolve_cow(class_path)
            .map_err(|error| error.with_target(class_target.as_ref(), function_name.as_ref()))?;
        let epoch = class.epoch();
        let target = class.path();
        let member = function_name.as_ref();
        let mut host_member_id = None;
        if let (Some(bindings), Some(type_id)) = (binds::handle_bindings(), class.host_type_id) {
            let resolved = resolve_host_member(
                &bindings,
                type_id,
                epoch,
                member,
                HOST_MEMBER_KIND_FUNCTION,
                target,
                member,
            )?;
            if resolved.epoch != epoch {
                return Err(epoch_changed_error(target, member, epoch));
            }
            host_member_id = Some(resolved.member_id);
        }
        let function = UFunction::find(class.resolved(), member);
        if !epoch.is_current() {
            return Err(epoch_changed_error(target, member, epoch));
        }
        let Some(function) = function else {
            return Err(ScriptError::new(ScriptErrorCode::MissingMember)
                .with_context("reflection function not found")
                .with_target(target, member));
        };
        Ok(Self {
            class,
            name: function_name,
            function,
            host_member_id,
        })
    }

    /// 声明该函数的类句柄。
    pub fn class(&self) -> &ClassHandle {
        &self.class
    }

    /// 规范类路径。
    pub fn class_path(&self) -> &str {
        self.class.path()
    }

    /// 函数名称。
    pub fn function_name(&self) -> &str {
        &self.name
    }

    /// 会话内类型身份。
    pub fn type_id(&self) -> TypeId {
        self.class.type_id()
    }

    /// 解析时记录的反射世代。
    pub fn epoch(&self) -> ReflectionEpoch {
        self.class.epoch()
    }

    /// 确认反射世代仍为解析时的世代。
    pub fn ensure_epoch(&self) -> ScriptResult<()> {
        if let (Some(host_member_id), Some(type_id)) =
            (self.host_member_id, self.class.host_type_id)
        {
            let Some(bindings) = binds::handle_bindings() else {
                return Err(bindings_unavailable_error(self.class_path(), self.function_name()));
            };
            return validate_host_member(
                &bindings,
                type_id,
                host_member_id,
                self.epoch(),
                self.class_path(),
                self.function_name(),
            );
        }
        ensure_epoch(self.epoch(), self.class_path(), self.function_name())
    }

    /// 取得底层 `UFunction` 视图；世代过期时返回错误。
    pub fn function(&self) -> ScriptResult<UFunction> {
        self.ensure_epoch()?;
        Ok(self.function)
    }

    /// 解析函数布局并核对具名参数偏移。
    ///
    /// 世代过期时返回明确的 `Rejected` 错误，上下文包含期望与实际世代。
    pub fn layout(&self, param_names: &[&str]) -> ScriptResult<FunctionLayout> {
        self.ensure_epoch()?;
        let target = self.class_path();
        let member = self.function_name();
        if param_names.iter().any(|name| name.as_bytes().contains(&0)) {
            return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("parameter name contains NUL")
                .with_target(target, member));
        }
        let layout = self.function.layout(self.class.resolved(), param_names);
        if !self.epoch().is_current() {
            return Err(epoch_changed_error(target, member, self.epoch()));
        }
        layout.ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("function layout rejected")
                .with_target(target, member)
        })
    }

    /// 解析函数布局并校验参数方向；只解析一次 `UFunction` 布局。
    ///
    /// 方向码与生成器一致：0 输入、1 纯输出、2 引用、3 只读引用。
    pub fn layout_with_directions(
        &self,
        param_names: &[&str],
        directions: &[u8],
    ) -> ScriptResult<FunctionLayout> {
        let target = self.class_path();
        let member = self.function_name();
        if directions.len() != param_names.len() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("parameter direction count does not match parameter count")
                .with_target(target, member));
        }
        let layout = self.layout(param_names)?;
        if !layout.validate_parameter_directions(param_names, directions) {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("function parameter direction validation failed")
                .with_target(target, member));
        }
        self.ensure_epoch()?;
        Ok(layout)
    }
}

impl EpochScoped for FunctionHandle {
    fn handle_epoch(&self) -> ReflectionEpoch {
        self.epoch()
    }

    fn validate_cached(&self) -> ScriptResult<()> {
        self.ensure_epoch()
    }
}

// SAFETY: `FunctionHandle` stores copied opaque class/function pointers and names.
// It never dereferences the pointers in Rust; host calls validate game thread and
// reflection epoch first, and the handle does not extend object lifetime.
unsafe impl Send for FunctionHandle {}
// SAFETY: shared access only copies or reads names/ids; host access is validated.
unsafe impl Sync for FunctionHandle {}

/// 支持的反射属性种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropertyKind {
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
    Float,
    Double,
    Bool,
    String,
    Name,
    Text,
    Object,
    Enum,
    Struct,
    Array,
    Set,
    Map,
    Optional,
    Delegate,
    Utf8String,
    FieldPath,
    SoftObject,
    SoftClass,
    WeakObject,
    LazyObject,
    Class,
    Interface,
}

impl PropertyKind {
    /// 对应宿主 `SCRIPT_TYPE_*` 常量。
    pub const fn script_type(self) -> u32 {
        match self {
            Self::Int8 => sys::SCRIPT_TYPE_INT8,
            Self::Int16 => sys::SCRIPT_TYPE_INT16,
            Self::Int32 => sys::SCRIPT_TYPE_INT32,
            Self::Int64 => sys::SCRIPT_TYPE_INT64,
            Self::UInt8 => sys::SCRIPT_TYPE_UINT8,
            Self::UInt16 => sys::SCRIPT_TYPE_UINT16,
            Self::UInt32 => sys::SCRIPT_TYPE_UINT32,
            Self::UInt64 => sys::SCRIPT_TYPE_UINT64,
            Self::Float => sys::SCRIPT_TYPE_FLOAT,
            Self::Double => sys::SCRIPT_TYPE_DOUBLE,
            Self::Bool => sys::SCRIPT_TYPE_BOOL,
            Self::String => sys::SCRIPT_TYPE_STRING,
            Self::Name => sys::SCRIPT_TYPE_NAME,
            Self::Text => sys::SCRIPT_TYPE_TEXT,
            Self::Object => sys::SCRIPT_TYPE_OBJECT,
            Self::Enum => sys::SCRIPT_TYPE_ENUM,
            Self::Struct => sys::SCRIPT_TYPE_STRUCT,
            Self::Array => sys::SCRIPT_TYPE_ARRAY,
            Self::Set => sys::SCRIPT_TYPE_SET,
            Self::Map => sys::SCRIPT_TYPE_MAP,
            Self::Optional => sys::SCRIPT_TYPE_OPTIONAL,
            Self::Delegate => sys::SCRIPT_TYPE_DELEGATE,
            Self::Utf8String => sys::SCRIPT_TYPE_UTF8_STRING,
            Self::FieldPath => sys::SCRIPT_TYPE_FIELD_PATH,
            Self::SoftObject => sys::SCRIPT_TYPE_SOFT_OBJECT,
            Self::SoftClass => sys::SCRIPT_TYPE_SOFT_CLASS,
            Self::WeakObject => sys::SCRIPT_TYPE_WEAK_OBJECT,
            Self::LazyObject => sys::SCRIPT_TYPE_LAZY_OBJECT,
            Self::Class => sys::SCRIPT_TYPE_CLASS,
            Self::Interface => sys::SCRIPT_TYPE_INTERFACE,
        }
    }

    /// 稳定的诊断名称。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Int8 => "int8",
            Self::Int16 => "int16",
            Self::Int32 => "int32",
            Self::Int64 => "int64",
            Self::UInt8 => "uint8",
            Self::UInt16 => "uint16",
            Self::UInt32 => "uint32",
            Self::UInt64 => "uint64",
            Self::Float => "float",
            Self::Double => "double",
            Self::Bool => "bool",
            Self::String => "string",
            Self::Name => "name",
            Self::Text => "text",
            Self::Object => "object",
            Self::Enum => "enum",
            Self::Struct => "struct",
            Self::Array => "array",
            Self::Set => "set",
            Self::Map => "map",
            Self::Optional => "optional",
            Self::Delegate => "delegate",
            Self::Utf8String => "utf8_string",
            Self::FieldPath => "field_path",
            Self::SoftObject => "soft_object",
            Self::SoftClass => "soft_class",
            Self::WeakObject => "weak_object",
            Self::LazyObject => "lazy_object",
            Self::Class => "class",
            Self::Interface => "interface",
        }
    }
}

/// 宿主类型种类对应的稳定诊断名称。
pub const fn script_kind_name(kind: u32) -> &'static str {
    match kind {
        sys::SCRIPT_TYPE_INT32 => "int32",
        sys::SCRIPT_TYPE_FLOAT => "float",
        sys::SCRIPT_TYPE_DOUBLE => "double",
        sys::SCRIPT_TYPE_BOOL => "bool",
        sys::SCRIPT_TYPE_UINT8 => "uint8",
        sys::SCRIPT_TYPE_STRING => "string",
        sys::SCRIPT_TYPE_NAME => "name",
        sys::SCRIPT_TYPE_OBJECT => "object",
        sys::SCRIPT_TYPE_STRUCT => "struct",
        sys::SCRIPT_TYPE_DELEGATE => "delegate",
        sys::SCRIPT_TYPE_ARRAY => "array",
        sys::SCRIPT_TYPE_MAP => "map",
        sys::SCRIPT_TYPE_SET => "set",
        sys::SCRIPT_TYPE_INTERFACE => "interface",
        sys::SCRIPT_TYPE_ENUM => "enum",
        sys::SCRIPT_TYPE_CLASS => "class",
        sys::SCRIPT_TYPE_TEXT => "text",
        sys::SCRIPT_TYPE_SOFT_OBJECT => "soft_object",
        sys::SCRIPT_TYPE_SOFT_CLASS => "soft_class",
        sys::SCRIPT_TYPE_OPTIONAL => "optional",
        sys::SCRIPT_TYPE_INT64 => "int64",
        sys::SCRIPT_TYPE_UINT64 => "uint64",
        sys::SCRIPT_TYPE_INT16 => "int16",
        sys::SCRIPT_TYPE_UINT16 => "uint16",
        sys::SCRIPT_TYPE_INT8 => "int8",
        sys::SCRIPT_TYPE_WEAK_OBJECT => "weak_object",
        sys::SCRIPT_TYPE_UTF8_STRING => "utf8_string",
        sys::SCRIPT_TYPE_LAZY_OBJECT => "lazy_object",
        sys::SCRIPT_TYPE_FIELD_PATH => "field_path",
        sys::SCRIPT_TYPE_UINT32 => "uint32",
        _ => "value",
    }
}

/// 宿主对象 id 的强类型包装，用于对象属性编解码。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(u64);

impl ObjectId {
    /// 从宿主对象 id 构造；0 表示空引用。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回宿主对象 id。
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// 是否为空引用。
    pub const fn is_null(self) -> bool {
        self.0 == 0
    }
}

impl From<u64> for ObjectId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<ObjectId> for u64 {
    fn from(id: ObjectId) -> Self {
        id.0
    }
}

/// 属性与结构体字段句柄支持的值编解码契约。
pub trait HandleValue: Sized {
    /// 该 Rust 类型对应的反射属性种类。
    const PROPERTY_KIND: PropertyKind;

    /// 从对象属性读取值。
    fn read_property(object_id: u64, name: &str) -> ScriptResult<Self>;

    /// 向对象属性写入值。
    fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()>;

    /// 从对象的结构体字段读取值。
    fn read_struct_field(object_id: u64, struct_path: &str, field_name: &str)
    -> ScriptResult<Self>;

    /// 向对象的结构体字段写入值。
    fn write_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
        value: &Self,
    ) -> ScriptResult<()>;
}

macro_rules! impl_bits_handle_value {
    ($ty:ty, $kind:ident, $from_bits:expr, $to_bits:expr) => {
        impl HandleValue for $ty {
            const PROPERTY_KIND: PropertyKind = PropertyKind::$kind;

            fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
                try_read_bits(object_id, name, Self::PROPERTY_KIND.script_type()).map($from_bits)
            }

            fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
                try_write_bits(object_id, name, Self::PROPERTY_KIND.script_type(), $to_bits(*value))
            }

            fn read_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
            ) -> ScriptResult<Self> {
                try_read_struct_field_bits(
                    object_id,
                    struct_path,
                    field_name,
                    Self::PROPERTY_KIND.script_type(),
                )
                .map($from_bits)
            }

            fn write_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
                value: &Self,
            ) -> ScriptResult<()> {
                try_write_struct_field_bits(
                    object_id,
                    struct_path,
                    field_name,
                    Self::PROPERTY_KIND.script_type(),
                    $to_bits(*value),
                )
            }
        }
    };
}

impl_bits_handle_value!(i8, Int8, |bits: u64| bits as i8, |value: i8| value as i64 as u64);
impl_bits_handle_value!(i16, Int16, |bits: u64| bits as i16, |value: i16| value as i64 as u64);
impl_bits_handle_value!(i32, Int32, |bits: u64| bits as i32, |value: i32| value as i64 as u64);
impl_bits_handle_value!(i64, Int64, |bits: u64| bits as i64, |value: i64| value as u64);
impl_bits_handle_value!(u8, UInt8, |bits: u64| bits as u8, |value: u8| u64::from(value));
impl_bits_handle_value!(u16, UInt16, |bits: u64| bits as u16, |value: u16| u64::from(value));
impl_bits_handle_value!(u32, UInt32, |bits: u64| bits as u32, |value: u32| u64::from(value));
impl_bits_handle_value!(u64, UInt64, |bits: u64| bits, |value: u64| value);
impl_bits_handle_value!(bool, Bool, |bits: u64| bits != 0, |value: bool| u64::from(value));

macro_rules! impl_number_handle_value {
    ($ty:ty, $kind:ident, $from_number:expr, $to_number:expr) => {
        impl HandleValue for $ty {
            const PROPERTY_KIND: PropertyKind = PropertyKind::$kind;

            fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
                try_read_number(object_id, name, Self::PROPERTY_KIND.script_type())
                    .map($from_number)
            }

            fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
                try_write_number(
                    object_id,
                    name,
                    Self::PROPERTY_KIND.script_type(),
                    $to_number(*value),
                )
            }

            fn read_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
            ) -> ScriptResult<Self> {
                try_read_struct_field_number(
                    object_id,
                    struct_path,
                    field_name,
                    Self::PROPERTY_KIND.script_type(),
                )
                .map($from_number)
            }

            fn write_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
                value: &Self,
            ) -> ScriptResult<()> {
                try_write_struct_field_number(
                    object_id,
                    struct_path,
                    field_name,
                    Self::PROPERTY_KIND.script_type(),
                    $to_number(*value),
                )
            }
        }
    };
}

impl_number_handle_value!(f32, Float, |value: f64| value as f32, |value: f32| f64::from(value));
impl_number_handle_value!(f64, Double, |value: f64| value, |value: f64| value);

impl HandleValue for String {
    const PROPERTY_KIND: PropertyKind = PropertyKind::String;

    fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
        try_read_string(object_id, name)
    }

    fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
        try_write_string(object_id, name, value)
    }

    fn read_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
    ) -> ScriptResult<Self> {
        try_read_struct_field_string(object_id, struct_path, field_name)
    }

    fn write_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
        value: &Self,
    ) -> ScriptResult<()> {
        try_write_struct_field_string(object_id, struct_path, field_name, value)
    }
}

impl HandleValue for FName {
    const PROPERTY_KIND: PropertyKind = PropertyKind::Name;

    fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
        try_read_string(object_id, name).map(FName::new)
    }

    fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
        try_write_string(object_id, name, value.as_str())
    }

    fn read_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
    ) -> ScriptResult<Self> {
        try_read_struct_field_string(object_id, struct_path, field_name).map(FName::new)
    }

    fn write_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
        value: &Self,
    ) -> ScriptResult<()> {
        try_write_struct_field_string(object_id, struct_path, field_name, value.as_str())
    }
}

fn text_decode_error(object_id: u64, name: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::ConversionFailed)
        .with_context("host returned an invalid FText wire frame")
        .with_target(format!("object {object_id}"), name)
        .with_types("text", "invalid wire frame")
}

fn text_encode_error(object_id: u64, name: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::ConversionFailed)
        .with_context("FText value cannot be encoded for the host")
        .with_target(format!("object {object_id}"), name)
        .with_types("encodable text", "invalid wire frame")
}

impl HandleValue for FText {
    const PROPERTY_KIND: PropertyKind = PropertyKind::Text;

    fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
        let wire = try_read_string(object_id, name)?;
        FText::try_from_wire(&wire).ok_or_else(|| text_decode_error(object_id, name))
    }

    fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
        let wire = value.try_to_wire().ok_or_else(|| text_encode_error(object_id, name))?;
        try_write_string(object_id, name, &wire)
    }

    fn read_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
    ) -> ScriptResult<Self> {
        let wire = try_read_struct_field_string(object_id, struct_path, field_name)?;
        FText::try_from_wire(&wire)
            .ok_or_else(|| text_decode_error(object_id, &format!("{struct_path}.{field_name}")))
    }

    fn write_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
        value: &Self,
    ) -> ScriptResult<()> {
        let wire = value
            .try_to_wire()
            .ok_or_else(|| text_encode_error(object_id, &format!("{struct_path}.{field_name}")))?;
        try_write_struct_field_string(object_id, struct_path, field_name, &wire)
    }
}

impl HandleValue for ObjectId {
    const PROPERTY_KIND: PropertyKind = PropertyKind::Object;

    fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
        try_read_object(object_id, name).map(ObjectId::new)
    }

    fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
        try_write_object(object_id, name, value.raw())
    }

    fn read_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
    ) -> ScriptResult<Self> {
        try_read_struct_field_object(object_id, struct_path, field_name).map(ObjectId::new)
    }

    fn write_struct_field(
        object_id: u64,
        struct_path: &str,
        field_name: &str,
        value: &Self,
    ) -> ScriptResult<()> {
        try_write_struct_field_object(object_id, struct_path, field_name, value.raw())
    }
}

macro_rules! impl_string_handle_value {
    ($ty:ty, $kind:ident, $from:expr) => {
        impl HandleValue for $ty {
            const PROPERTY_KIND: PropertyKind = PropertyKind::$kind;

            fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
                try_read_string(object_id, name).map($from)
            }

            fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
                try_write_string(object_id, name, value.as_str())
            }

            fn read_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
            ) -> ScriptResult<Self> {
                try_read_struct_field_string(object_id, struct_path, field_name).map($from)
            }

            fn write_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
                value: &Self,
            ) -> ScriptResult<()> {
                try_write_struct_field_string(object_id, struct_path, field_name, value.as_str())
            }
        }
    };
}

impl_string_handle_value!(FUtf8String, Utf8String, FUtf8String::new);
impl_string_handle_value!(FFieldPath, FieldPath, FFieldPath::new);

macro_rules! impl_object_handle_value {
    ($ty:ty, $kind:ident, $from:expr, $id:expr) => {
        impl<T: ?Sized> HandleValue for $ty {
            const PROPERTY_KIND: PropertyKind = PropertyKind::$kind;

            fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
                try_read_object(object_id, name).map($from)
            }

            fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
                try_write_object(object_id, name, $id(value))
            }

            fn read_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
            ) -> ScriptResult<Self> {
                try_read_struct_field_object(object_id, struct_path, field_name).map($from)
            }

            fn write_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
                value: &Self,
            ) -> ScriptResult<()> {
                try_write_struct_field_object(object_id, struct_path, field_name, $id(value))
            }
        }
    };
}

impl_object_handle_value!(
    WeakObjectPtr<T>,
    WeakObject,
    WeakObjectPtr::from_id,
    |value: &WeakObjectPtr<T>| value.id()
);
impl_object_handle_value!(
    LazyObjectPtr<T>,
    LazyObject,
    LazyObjectPtr::from_id,
    |value: &LazyObjectPtr<T>| value.id()
);
impl_object_handle_value!(SubclassOf<T>, Class, SubclassOf::from_id, |value: &SubclassOf<T>| value
    .id());
impl_object_handle_value!(UInterface<T>, Interface, UInterface::from_id, |value: &UInterface<
    T,
>| value.id());
impl_object_handle_value!(UObj<T>, Object, UObj::from_id, |value: &UObj<T>| value.id());

macro_rules! impl_soft_handle_value {
    ($ty:ty, $kind:ident) => {
        impl<T: ?Sized> HandleValue for $ty {
            const PROPERTY_KIND: PropertyKind = PropertyKind::$kind;

            fn read_property(object_id: u64, name: &str) -> ScriptResult<Self> {
                try_read_string(object_id, name).map(Self::new)
            }

            fn write_property(object_id: u64, name: &str, value: &Self) -> ScriptResult<()> {
                try_write_string(object_id, name, value.as_str())
            }

            fn read_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
            ) -> ScriptResult<Self> {
                try_read_struct_field_string(object_id, struct_path, field_name).map(Self::new)
            }

            fn write_struct_field(
                object_id: u64,
                struct_path: &str,
                field_name: &str,
                value: &Self,
            ) -> ScriptResult<()> {
                try_write_struct_field_string(object_id, struct_path, field_name, value.as_str())
            }
        }
    };
}

impl_soft_handle_value!(SoftObjectPtr<T>, SoftObject);
impl_soft_handle_value!(SoftClassPtr<T>, SoftClass);

/// 已解析的反射属性句柄。
pub struct PropertyHandle<T: HandleValue> {
    class: ClassHandle,
    property: Cow<'static, str>,
    host_member_id: Option<u32>,
    marker: PhantomData<fn() -> T>,
}

impl<T: HandleValue> PropertyHandle<T> {
    /// 解析静态类路径上的属性。
    pub fn resolve(class_path: &'static str, property_name: &'static str) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Borrowed(class_path), Cow::Borrowed(property_name))
    }

    /// 解析动态类路径上的属性。
    pub fn resolve_owned(
        class_path: impl Into<String>,
        property_name: impl Into<String>,
    ) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Owned(class_path.into()), Cow::Owned(property_name.into()))
    }

    fn resolve_cow(
        class_path: Cow<'static, str>,
        property: Cow<'static, str>,
    ) -> ScriptResult<Self> {
        validate_identifier(&class_path, "class path", &class_path, &property)?;
        validate_identifier(&property, "property name", &class_path, &property)?;
        let class_target = class_path.clone();
        let class = ClassHandle::resolve_cow(class_path)
            .map_err(|error| error.with_target(class_target.as_ref(), property.as_ref()))?;
        let mut host_member_id = None;
        if let (Some(bindings), Some(type_id)) = (binds::handle_bindings(), class.host_type_id) {
            let resolved = resolve_host_member(
                &bindings,
                type_id,
                class.epoch(),
                property.as_ref(),
                HOST_MEMBER_KIND_PROPERTY,
                class.path(),
                property.as_ref(),
            )?;
            if resolved.epoch != class.epoch() {
                return Err(epoch_changed_error(class.path(), property.as_ref(), class.epoch()));
            }
            host_member_id = Some(resolved.member_id);
        }
        Ok(Self {
            class,
            property,
            host_member_id,
            marker: PhantomData,
        })
    }

    /// 声明该属性的类句柄。
    pub fn class(&self) -> &ClassHandle {
        &self.class
    }

    /// 规范类路径。
    pub fn class_path(&self) -> &str {
        self.class.path()
    }

    /// 属性名称。
    pub fn property_name(&self) -> &str {
        &self.property
    }

    /// 会话内类型身份。
    pub fn type_id(&self) -> TypeId {
        self.class.type_id()
    }

    /// 句柄期望的反射属性种类。
    pub fn kind(&self) -> PropertyKind {
        T::PROPERTY_KIND
    }

    /// 解析时记录的反射世代。
    pub fn epoch(&self) -> ReflectionEpoch {
        self.class.epoch()
    }

    /// 确认反射世代仍为解析时的世代。
    pub fn ensure_epoch(&self) -> ScriptResult<()> {
        if let (Some(host_member_id), Some(type_id)) =
            (self.host_member_id, self.class.host_type_id)
        {
            let Some(bindings) = binds::handle_bindings() else {
                return Err(bindings_unavailable_error(self.class_path(), self.property_name()));
            };
            return validate_host_member(
                &bindings,
                type_id,
                host_member_id,
                self.epoch(),
                self.class_path(),
                self.property_name(),
            );
        }
        ensure_epoch(self.epoch(), self.class_path(), self.property_name())
    }

    /// 读取对象属性。
    pub fn get(&self, object_id: u64) -> ScriptResult<T> {
        self.ensure_epoch()?;
        validate_object(
            object_id,
            self.class_path(),
            self.property_name(),
            Some(self.class_path()),
        )
        .map_err(|error| self.contextualize(error))?;
        T::read_property(object_id, self.property_name())
            .map_err(|error| self.contextualize_value(error))
    }

    /// 写入对象属性；值可按值或按引用传入。
    pub fn set(&self, object_id: u64, value: impl Borrow<T>) -> ScriptResult<()> {
        self.ensure_epoch()?;
        validate_object(
            object_id,
            self.class_path(),
            self.property_name(),
            Some(self.class_path()),
        )
        .map_err(|error| self.contextualize(error))?;
        T::write_property(object_id, self.property_name(), value.borrow())
            .map_err(|error| self.contextualize_value(error))
    }

    fn contextualize(&self, error: ScriptError) -> ScriptError {
        error
            .with_target(self.class_path(), self.property_name())
            .with_missing_types(T::PROPERTY_KIND.name(), "host rejected or unavailable value")
    }

    fn contextualize_value(&self, error: ScriptError) -> ScriptError {
        self.contextualize(error).with_expected(T::PROPERTY_KIND.name())
    }
}

impl<T: HandleValue> Clone for PropertyHandle<T> {
    fn clone(&self) -> Self {
        Self {
            class: self.class.clone(),
            property: self.property.clone(),
            host_member_id: self.host_member_id,
            marker: PhantomData,
        }
    }
}

impl<T: HandleValue> PartialEq for PropertyHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.class == other.class
            && self.property == other.property
            && self.host_member_id == other.host_member_id
    }
}

impl<T: HandleValue> Eq for PropertyHandle<T> {}

impl<T: HandleValue> fmt::Debug for PropertyHandle<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PropertyHandle")
            .field("class", &self.class)
            .field("property", &self.property)
            .field("kind", &T::PROPERTY_KIND)
            .finish()
    }
}

impl<T: HandleValue> EpochScoped for PropertyHandle<T> {
    fn handle_epoch(&self) -> ReflectionEpoch {
        self.epoch()
    }

    fn validate_cached(&self) -> ScriptResult<()> {
        self.ensure_epoch()
    }
}

/// 路径属性值的可失败读写契约。
///
/// 核心为所有实现 [`RurealValue`] 的类型提供实现，因此生成的枚举、结构体、
/// 容器与可选值无需手写编解码即可使用 [`PropertyPathHandle`]。
pub trait PathHandleValue: Sized {
    /// 该值的反射类型种类。
    const KIND: u32;

    /// 从路径读取值；失败必须返回显式错误。
    fn read_path(object_id: u64, path: &Path) -> ScriptResult<Self>;

    /// 向路径写入值；失败必须返回显式错误。
    fn write_path(object_id: u64, path: &Path, value: &Self) -> ScriptResult<()>;
}

impl<T: RurealValue> PathHandleValue for T {
    const KIND: u32 = T::KIND;

    fn read_path(object_id: u64, path: &Path) -> ScriptResult<Self> {
        T::try_read_property(object_id, path).ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::ConversionFailed)
                .with_context("host returned a value that could not be decoded")
                .with_types(script_kind_name(Self::KIND), "missing or unavailable")
        })
    }

    fn write_path(object_id: u64, path: &Path, value: &Self) -> ScriptResult<()> {
        if value.try_write_property(object_id, path) {
            return Ok(());
        }
        Err(ScriptError::new(ScriptErrorCode::Rejected)
            .with_context("host rejected or unavailable property value write")
            .with_types(script_kind_name(Self::KIND), "rejected or unavailable"))
    }
}

/// 由核心拥有路径的反射属性句柄。
///
/// 覆盖枚举、结构体、容器、可选值等需要 [`Path`] 的编解码形式；路径在解析时
/// 构造一次并随句柄保存，调用方不构造路径。
pub struct PropertyPathHandle<T: PathHandleValue> {
    class: ClassHandle,
    property: Cow<'static, str>,
    path: Path,
    host_member_id: Option<u32>,
    marker: PhantomData<fn() -> T>,
}

impl<T: PathHandleValue> PropertyPathHandle<T> {
    /// 解析静态类路径上的属性。
    pub fn resolve(class_path: &'static str, property_name: &'static str) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Borrowed(class_path), Cow::Borrowed(property_name))
    }

    /// 解析动态类路径上的属性。
    pub fn resolve_owned(
        class_path: impl Into<String>,
        property_name: impl Into<String>,
    ) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Owned(class_path.into()), Cow::Owned(property_name.into()))
    }

    fn resolve_cow(
        class_path: Cow<'static, str>,
        property: Cow<'static, str>,
    ) -> ScriptResult<Self> {
        validate_identifier(&class_path, "class path", &class_path, &property)?;
        validate_identifier(&property, "property name", &class_path, &property)?;
        let class_target = class_path.clone();
        let class = ClassHandle::resolve_cow(class_path)
            .map_err(|error| error.with_target(class_target.as_ref(), property.as_ref()))?;
        let mut host_member_id = None;
        if let (Some(bindings), Some(type_id)) = (binds::handle_bindings(), class.host_type_id) {
            let resolved = resolve_host_member(
                &bindings,
                type_id,
                class.epoch(),
                property.as_ref(),
                HOST_MEMBER_KIND_PROPERTY,
                class.path(),
                property.as_ref(),
            )?;
            if resolved.epoch != class.epoch() {
                return Err(epoch_changed_error(class.path(), property.as_ref(), class.epoch()));
            }
            host_member_id = Some(resolved.member_id);
        }
        let path = Path::new(property.as_ref());
        Ok(Self {
            class,
            property,
            path,
            host_member_id,
            marker: PhantomData,
        })
    }

    /// 声明该属性的类句柄。
    pub fn class(&self) -> &ClassHandle {
        &self.class
    }

    /// 规范类路径。
    pub fn class_path(&self) -> &str {
        self.class.path()
    }

    /// 属性名称。
    pub fn property_name(&self) -> &str {
        &self.property
    }

    /// 核心拥有的属性路径。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 会话内类型身份。
    pub fn type_id(&self) -> TypeId {
        self.class.type_id()
    }

    /// 该值对应的宿主类型种类。
    pub fn kind(&self) -> u32 {
        T::KIND
    }

    /// 解析时记录的反射世代。
    pub fn epoch(&self) -> ReflectionEpoch {
        self.class.epoch()
    }

    /// 确认反射世代仍为解析时的世代。
    pub fn ensure_epoch(&self) -> ScriptResult<()> {
        if let (Some(host_member_id), Some(type_id)) =
            (self.host_member_id, self.class.host_type_id)
        {
            let Some(bindings) = binds::handle_bindings() else {
                return Err(bindings_unavailable_error(self.class_path(), self.property_name()));
            };
            return validate_host_member(
                &bindings,
                type_id,
                host_member_id,
                self.epoch(),
                self.class_path(),
                self.property_name(),
            );
        }
        ensure_epoch(self.epoch(), self.class_path(), self.property_name())
    }

    /// 读取对象属性；解码或宿主错误返回显式错误。
    pub fn get(&self, object_id: u64) -> ScriptResult<T> {
        self.ensure_epoch()?;
        validate_object(
            object_id,
            self.class_path(),
            self.property_name(),
            Some(self.class_path()),
        )
        .map_err(|error| self.contextualize(error))?;
        T::read_path(object_id, &self.path).map_err(|error| self.contextualize_value(error))
    }

    /// 写入对象属性；值可按值或按引用传入，编码或宿主错误返回显式错误。
    pub fn set(&self, object_id: u64, value: impl Borrow<T>) -> ScriptResult<()> {
        self.ensure_epoch()?;
        validate_object(
            object_id,
            self.class_path(),
            self.property_name(),
            Some(self.class_path()),
        )
        .map_err(|error| self.contextualize(error))?;
        T::write_path(object_id, &self.path, value.borrow())
            .map_err(|error| self.contextualize_value(error))
    }

    fn contextualize(&self, error: ScriptError) -> ScriptError {
        error
            .with_target(self.class_path(), self.property_name())
            .with_missing_types(script_kind_name(T::KIND), "host rejected or unavailable value")
    }

    fn contextualize_value(&self, error: ScriptError) -> ScriptError {
        self.contextualize(error).with_expected(script_kind_name(T::KIND))
    }
}

/// [`PropertyPathHandle`] 的兼容别名。
pub type PathPropertyHandle<T> = PropertyPathHandle<T>;

/// 委托属性的会话句柄。
///
/// 委托值通过专用委托 ABI 绑定、解绑和分派，不走普通属性路径；该句柄提供规范
/// 类路径/属性名与反射世代校验，供需要跟踪委托属性生命周期的调用方使用。
pub struct DelegatePropertyHandle {
    class: ClassHandle,
    property: Cow<'static, str>,
    host_member_id: Option<u32>,
}

impl DelegatePropertyHandle {
    /// 解析静态类路径上的委托属性。
    pub fn resolve(class_path: &'static str, property_name: &'static str) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Borrowed(class_path), Cow::Borrowed(property_name))
    }

    /// 解析动态类路径上的委托属性。
    pub fn resolve_owned(
        class_path: impl Into<String>,
        property_name: impl Into<String>,
    ) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Owned(class_path.into()), Cow::Owned(property_name.into()))
    }

    fn resolve_cow(
        class_path: Cow<'static, str>,
        property: Cow<'static, str>,
    ) -> ScriptResult<Self> {
        validate_identifier(&class_path, "class path", &class_path, &property)?;
        validate_identifier(&property, "property name", &class_path, &property)?;
        let class_target = class_path.clone();
        let class = ClassHandle::resolve_cow(class_path)
            .map_err(|error| error.with_target(class_target.as_ref(), property.as_ref()))?;
        let mut host_member_id = None;
        if let (Some(bindings), Some(type_id)) = (binds::handle_bindings(), class.host_type_id) {
            let resolved = resolve_host_member(
                &bindings,
                type_id,
                class.epoch(),
                property.as_ref(),
                HOST_MEMBER_KIND_PROPERTY,
                class.path(),
                property.as_ref(),
            )?;
            if resolved.epoch != class.epoch() {
                return Err(epoch_changed_error(class.path(), property.as_ref(), class.epoch()));
            }
            host_member_id = Some(resolved.member_id);
        }
        Ok(Self {
            class,
            property,
            host_member_id,
        })
    }

    /// 声明该委托属性的类句柄。
    pub fn class(&self) -> &ClassHandle {
        &self.class
    }

    /// 规范类路径。
    pub fn class_path(&self) -> &str {
        self.class.path()
    }

    /// 委托属性名称。
    pub fn property_name(&self) -> &str {
        &self.property
    }

    /// 该句柄对应的反射属性种类。
    pub fn kind(&self) -> PropertyKind {
        PropertyKind::Delegate
    }

    /// 解析时记录的反射世代。
    pub fn epoch(&self) -> ReflectionEpoch {
        self.class.epoch()
    }

    /// 确认反射世代仍为解析时的世代。
    pub fn ensure_epoch(&self) -> ScriptResult<()> {
        if let (Some(host_member_id), Some(type_id)) =
            (self.host_member_id, self.class.host_type_id)
        {
            let Some(bindings) = binds::handle_bindings() else {
                return Err(bindings_unavailable_error(self.class_path(), self.property_name()));
            };
            return validate_host_member(
                &bindings,
                type_id,
                host_member_id,
                self.epoch(),
                self.class_path(),
                self.property_name(),
            );
        }
        ensure_epoch(self.epoch(), self.class_path(), self.property_name())
    }

    fn validate_delegate_object(&self, object_id: u64) -> ScriptResult<()> {
        self.ensure_epoch()?;
        validate_object(object_id, self.class_path(), self.property_name(), Some(self.class_path()))
    }

    /// 绑定委派函数；句柄过期、对象无效或宿主拒绝时返回显式错误。
    pub fn try_add(&self, object_id: u64, target: ObjectPtr, function: &str) -> ScriptResult<()> {
        self.validate_delegate_object(object_id)?;
        crate::script::delegate::try_add(object_id, self.property_name(), target.id(), function)
    }

    /// 移除委派绑定；句柄过期、对象无效或未命中时返回显式错误。
    pub fn try_remove(
        &self,
        object_id: u64,
        target: ObjectPtr,
        function: &str,
    ) -> ScriptResult<()> {
        self.validate_delegate_object(object_id)?;
        crate::script::delegate::try_remove(object_id, self.property_name(), target.id(), function)
    }

    /// 清除单播委派绑定；句柄过期、对象无效或宿主拒绝时返回显式错误。
    pub fn try_clear(&self, object_id: u64) -> ScriptResult<()> {
        self.validate_delegate_object(object_id)?;
        crate::script::delegate::try_clear(object_id, self.property_name())
    }

    /// 查询委派绑定；句柄过期、对象无效或参数非法时返回显式错误。
    pub fn try_contains(
        &self,
        object_id: u64,
        target: ObjectPtr,
        function: &str,
    ) -> ScriptResult<bool> {
        self.validate_delegate_object(object_id)?;
        crate::script::delegate::try_contains(
            object_id,
            self.property_name(),
            target.id(),
            function,
        )
    }

    /// 校验签名后执行单播委派；失败返回显式错误。
    #[doc(hidden)]
    pub fn try_execute_checked(
        &self,
        object_id: u64,
        signature: &crate::script::delegate::CheckedSignature<'_>,
        values: &[(i32, crate::script::delegate::Value<'_>)],
        write: impl FnOnce(crate::script::delegate::ContainerInputs<'_>) -> ScriptResult<()>,
    ) -> ScriptResult<crate::script::delegate::Frame> {
        self.validate_delegate_object(object_id)?;
        crate::script::delegate::try_execute_checked(
            object_id,
            self.property_name(),
            signature,
            values,
            write,
        )
    }

    /// 校验签名后广播委派；失败返回显式错误。
    #[doc(hidden)]
    pub fn try_broadcast_checked(
        &self,
        object_id: u64,
        signature: &crate::script::delegate::CheckedSignature<'_>,
        values: &[(i32, crate::script::delegate::Value<'_>)],
        write: impl FnOnce(crate::script::delegate::ContainerInputs<'_>) -> ScriptResult<()>,
    ) -> ScriptResult<()> {
        self.validate_delegate_object(object_id)?;
        crate::script::delegate::try_broadcast_checked(
            object_id,
            self.property_name(),
            signature,
            values,
            write,
        )
    }
}

impl Clone for DelegatePropertyHandle {
    fn clone(&self) -> Self {
        Self {
            class: self.class.clone(),
            property: self.property.clone(),
            host_member_id: self.host_member_id,
        }
    }
}

impl PartialEq for DelegatePropertyHandle {
    fn eq(&self, other: &Self) -> bool {
        self.class == other.class
            && self.property == other.property
            && self.host_member_id == other.host_member_id
    }
}

impl Eq for DelegatePropertyHandle {}

impl fmt::Debug for DelegatePropertyHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DelegatePropertyHandle")
            .field("class", &self.class)
            .field("property", &self.property)
            .finish()
    }
}

impl EpochScoped for DelegatePropertyHandle {
    fn handle_epoch(&self) -> ReflectionEpoch {
        self.epoch()
    }

    fn validate_cached(&self) -> ScriptResult<()> {
        self.ensure_epoch()
    }
}

impl<T: PathHandleValue> Clone for PropertyPathHandle<T> {
    fn clone(&self) -> Self {
        Self {
            class: self.class.clone(),
            property: self.property.clone(),
            path: self.path.clone(),
            host_member_id: self.host_member_id,
            marker: PhantomData,
        }
    }
}

impl<T: PathHandleValue> PartialEq for PropertyPathHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.class == other.class
            && self.property == other.property
            && self.host_member_id == other.host_member_id
    }
}

impl<T: PathHandleValue> Eq for PropertyPathHandle<T> {}

impl<T: PathHandleValue> fmt::Debug for PropertyPathHandle<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PropertyPathHandle")
            .field("class", &self.class)
            .field("property", &self.property)
            .field("kind", &T::KIND)
            .finish()
    }
}

impl<T: PathHandleValue> EpochScoped for PropertyPathHandle<T> {
    fn handle_epoch(&self) -> ReflectionEpoch {
        self.epoch()
    }

    fn validate_cached(&self) -> ScriptResult<()> {
        self.ensure_epoch()
    }
}

/// 世代感知的句柄缓存。
///
/// 缓存只在句柄记录的反射世代仍等于 [`ReflectionEpoch::current`] 时命中；
/// 世代变化时旧句柄被丢弃并在下一次访问时重新解析。锁中毒不会导致 panic，
/// 绑定不可用、非游戏线程或解析失败都返回带上下文的显式错误。
pub struct HandleCache<H: EpochScoped> {
    slot: Mutex<Option<H>>,
}

impl<H: EpochScoped> HandleCache<H> {
    /// 创建空缓存。
    pub const fn new() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }

    /// 返回当前世代的已缓存句柄；过期或缺失时重新解析。
    pub fn get_or_resolve(
        &self,
        target: &str,
        member: &str,
        resolve: impl FnOnce() -> ScriptResult<H>,
    ) -> ScriptResult<H>
    where
        H: Clone,
    {
        let Some(current) = ReflectionEpoch::current() else {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context(
                    "reflection epoch unavailable; bindings unavailable or not on game thread",
                )
                .with_target(target, member));
        };
        {
            let mut slot = lock_slot(&self.slot);
            if let Some(handle) = slot.as_ref()
                && handle.handle_epoch() == current
                && handle.validate_cached().is_ok()
            {
                return Ok(handle.clone());
            }
            slot.take();
        }
        let resolved = resolve()?;
        if resolved.handle_epoch() != current {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("reflection epoch changed during handle resolution")
                .with_target(target, member));
        }
        let Some(current_after) = ReflectionEpoch::current() else {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("reflection epoch unavailable after handle resolution")
                .with_target(target, member));
        };
        if current_after != current {
            return Err(epoch_changed_error(target, member, current));
        }
        *lock_slot(&self.slot) = Some(resolved.clone());
        Ok(resolved)
    }
}

impl<H: EpochScoped> Default for HandleCache<H> {
    fn default() -> Self {
        Self::new()
    }
}

fn lock_slot<H: EpochScoped>(slot: &Mutex<Option<H>>) -> MutexGuard<'_, Option<H>> {
    match slot.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// 读取结构体成员值（供生成的 `RurealValue` 实现转发）。
#[doc(hidden)]
pub fn read_field_value<T: RurealValue>(object_id: u64, path: &Path) -> T {
    T::read_property(object_id, path)
}

/// 可失败读取结构体成员值（供生成的 `RurealValue` 实现转发）。
#[doc(hidden)]
pub fn try_read_field_value<T: RurealValue>(object_id: u64, path: &Path) -> Option<T> {
    T::try_read_property(object_id, path)
}

/// 读取枚举/整数路径值（供生成的 `RurealValue` 实现转发）。
#[doc(hidden)]
pub fn get_element_bits_path(object_id: u64, path: &Path, kind: u32) -> u64 {
    access::try_get_element_bits(object_id, path, 0, kind, SIDE_VALUE).unwrap_or_default()
}

/// 受检读取枚举/整数路径值（供生成的 `RurealValue` 实现转发）。
#[doc(hidden)]
pub fn try_get_element_bits_path(object_id: u64, path: &Path, kind: u32) -> Option<u64> {
    access::try_get_element_bits(object_id, path, 0, kind, SIDE_VALUE)
}

/// 写入枚举/整数路径值（供生成的 `RurealValue` 实现转发）。
#[doc(hidden)]
pub fn set_element_bits_path(object_id: u64, path: &Path, kind: u32, value: u64) -> bool {
    access::try_set_element_bits(object_id, path, 0, kind, SIDE_VALUE, value)
}

/// 读取对象/接口路径值（供生成的 `RurealValue` 实现转发）。
#[doc(hidden)]
pub fn get_element_object_path(object_id: u64, path: &Path) -> u64 {
    access::try_get_element_object(object_id, path, 0, SIDE_VALUE).unwrap_or_default()
}

/// 写入对象/接口路径值（供生成的 `RurealValue` 实现转发）。
#[doc(hidden)]
pub fn set_element_object_path(object_id: u64, path: &Path, value: u64) -> bool {
    access::try_set_element_object(object_id, path, 0, SIDE_VALUE, value)
}

/// 编码单个叶节点（供生成的 `RurealValue` 兼容实现转发）。
#[doc(hidden)]
pub fn encode_leaf_value<T: ToOwnedScriptValue>(
    encoder: &mut PropertyValueEncoder,
    value: &T,
) -> bool {
    encoder.leaf(value.to_owned_script_value())
}

/// 已解析的反射结构体字段句柄。
///
/// `struct_path` 是对象到结构体属性的点号路径（与宿主 `FindStructField` 的
/// `PropertyPath` 对应），`field_name` 是结构体内的字段名。
pub struct StructFieldHandle<T: HandleValue> {
    struct_path: Cow<'static, str>,
    field_name: Cow<'static, str>,
    epoch: ReflectionEpoch,
    host_type_id: Option<u32>,
    host_member_id: Option<u32>,
    marker: PhantomData<fn() -> T>,
}

impl<T: HandleValue> StructFieldHandle<T> {
    /// 解析静态结构体路径与字段名。
    pub fn resolve(struct_path: &'static str, field_name: &'static str) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Borrowed(struct_path), Cow::Borrowed(field_name))
    }

    /// 解析动态结构体路径与字段名。
    pub fn resolve_owned(
        struct_path: impl Into<String>,
        field_name: impl Into<String>,
    ) -> ScriptResult<Self> {
        Self::resolve_cow(Cow::Owned(struct_path.into()), Cow::Owned(field_name.into()))
    }

    fn resolve_cow(
        struct_path: Cow<'static, str>,
        field_name: Cow<'static, str>,
    ) -> ScriptResult<Self> {
        validate_identifier(&struct_path, "struct path", &struct_path, &field_name)?;
        validate_identifier(&field_name, "field name", &struct_path, &field_name)?;
        if let Some(bindings) = binds::handle_bindings() {
            let resolved_type = resolve_host_type(
                &bindings,
                &struct_path,
                HOST_TYPE_KIND_STRUCT,
                &struct_path,
                &field_name,
            )?;
            if resolved_type.kind != HOST_TYPE_KIND_STRUCT {
                return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
                    .with_context("struct field handle requires a struct type")
                    .with_target(struct_path.as_ref(), field_name.as_ref())
                    .with_types("struct", host_type_kind_name(resolved_type.kind)));
            }
            let resolved_member = resolve_host_member(
                &bindings,
                resolved_type.type_id,
                resolved_type.epoch,
                &field_name,
                HOST_MEMBER_KIND_FIELD,
                &struct_path,
                &field_name,
            )?;
            if resolved_member.epoch != resolved_type.epoch {
                return Err(epoch_changed_error(&struct_path, &field_name, resolved_type.epoch));
            }
            return Ok(Self {
                struct_path,
                field_name,
                epoch: resolved_member.epoch,
                host_type_id: Some(resolved_type.type_id),
                host_member_id: Some(resolved_member.member_id),
                marker: PhantomData,
            });
        }
        let epoch = current_epoch(&struct_path, &field_name)?;
        Ok(Self {
            struct_path,
            field_name,
            epoch,
            host_type_id: None,
            host_member_id: None,
            marker: PhantomData,
        })
    }

    /// 对象到结构体属性的路径。
    pub fn struct_path(&self) -> &str {
        &self.struct_path
    }

    /// 结构体字段名称。
    pub fn field_name(&self) -> &str {
        &self.field_name
    }

    /// 句柄期望的反射属性种类。
    pub fn kind(&self) -> PropertyKind {
        T::PROPERTY_KIND
    }

    /// 解析时记录的反射世代。
    pub fn epoch(&self) -> ReflectionEpoch {
        self.epoch
    }

    /// 确认反射世代仍为解析时的世代。
    pub fn ensure_epoch(&self) -> ScriptResult<()> {
        if let (Some(host_type_id), Some(host_member_id)) = (self.host_type_id, self.host_member_id)
        {
            let Some(bindings) = binds::handle_bindings() else {
                return Err(bindings_unavailable_error(self.struct_path(), self.field_name()));
            };
            return validate_host_member(
                &bindings,
                host_type_id,
                host_member_id,
                self.epoch,
                self.struct_path(),
                self.field_name(),
            );
        }
        ensure_epoch(self.epoch, self.struct_path(), self.field_name())
    }

    /// 读取对象上的结构体字段。
    pub fn get(&self, object_id: u64) -> ScriptResult<T> {
        self.ensure_epoch()?;
        validate_object(object_id, self.struct_path(), self.field_name(), None)
            .map_err(|error| self.contextualize(error))?;
        T::read_struct_field(object_id, self.struct_path(), self.field_name())
            .map_err(|error| self.contextualize_value(error))
    }

    /// 写入对象上的结构体字段。
    pub fn set(&self, object_id: u64, value: T) -> ScriptResult<()> {
        self.ensure_epoch()?;
        validate_object(object_id, self.struct_path(), self.field_name(), None)
            .map_err(|error| self.contextualize(error))?;
        T::write_struct_field(object_id, self.struct_path(), self.field_name(), &value)
            .map_err(|error| self.contextualize_value(error))
    }

    fn contextualize(&self, error: ScriptError) -> ScriptError {
        error
            .with_target(self.struct_path(), self.field_name())
            .with_missing_types(T::PROPERTY_KIND.name(), "host rejected or unavailable value")
    }

    fn contextualize_value(&self, error: ScriptError) -> ScriptError {
        self.contextualize(error).with_expected(T::PROPERTY_KIND.name())
    }
}

impl<T: HandleValue> Clone for StructFieldHandle<T> {
    fn clone(&self) -> Self {
        Self {
            struct_path: self.struct_path.clone(),
            field_name: self.field_name.clone(),
            epoch: self.epoch,
            host_type_id: self.host_type_id,
            host_member_id: self.host_member_id,
            marker: PhantomData,
        }
    }
}

impl<T: HandleValue> PartialEq for StructFieldHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.struct_path == other.struct_path
            && self.field_name == other.field_name
            && self.epoch == other.epoch
            && self.host_type_id == other.host_type_id
            && self.host_member_id == other.host_member_id
    }
}

impl<T: HandleValue> Eq for StructFieldHandle<T> {}

impl<T: HandleValue> fmt::Debug for StructFieldHandle<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StructFieldHandle")
            .field("struct_path", &self.struct_path)
            .field("field_name", &self.field_name)
            .field("epoch", &self.epoch)
            .field("kind", &T::PROPERTY_KIND)
            .finish()
    }
}

impl<T: HandleValue> EpochScoped for StructFieldHandle<T> {
    fn handle_epoch(&self) -> ReflectionEpoch {
        self.epoch()
    }

    fn validate_cached(&self) -> ScriptResult<()> {
        self.ensure_epoch()
    }
}

const HOST_HANDLE_OK: i32 = 0;
const HOST_HANDLE_NOT_GAME_THREAD: i32 = 1;
const HOST_HANDLE_INVALID_ARGUMENT: i32 = 2;
const HOST_HANDLE_HOST_UNAVAILABLE: i32 = 3;
const HOST_HANDLE_NOT_FOUND: i32 = 4;
const HOST_HANDLE_STALE_EPOCH: i32 = 5;
const HOST_HANDLE_MISSING_HANDLE: i32 = 6;
const HOST_HANDLE_KIND_MISMATCH: i32 = 7;
const HOST_HANDLE_DUPLICATE_CONFLICT: i32 = 8;
const HOST_HANDLE_REGISTRATION_FAILED: i32 = 9;

const HOST_TYPE_KIND_CLASS: i32 = 0;
const HOST_TYPE_KIND_STRUCT: i32 = 1;
const HOST_TYPE_KIND_ENUM: i32 = 2;
const HOST_TYPE_KIND_INTERFACE: i32 = 3;
const HOST_TYPE_KIND_DELEGATE: i32 = 4;

const HOST_MEMBER_KIND_PROPERTY: i32 = 0;
const HOST_MEMBER_KIND_FUNCTION: i32 = 1;
const HOST_MEMBER_KIND_FIELD: i32 = 2;
const HOST_MEMBER_KIND_COMPONENT: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HostTypeResolution {
    type_id: u32,
    epoch: ReflectionEpoch,
    kind: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HostMemberResolution {
    member_id: u32,
    epoch: ReflectionEpoch,
}

const fn host_type_kind_name(kind: i32) -> &'static str {
    match kind {
        HOST_TYPE_KIND_CLASS => "class",
        HOST_TYPE_KIND_STRUCT => "struct",
        HOST_TYPE_KIND_ENUM => "enum",
        HOST_TYPE_KIND_INTERFACE => "interface",
        HOST_TYPE_KIND_DELEGATE => "delegate",
        _ => "any reflection type",
    }
}

const fn host_member_kind_name(kind: i32) -> &'static str {
    match kind {
        HOST_MEMBER_KIND_PROPERTY => "property",
        HOST_MEMBER_KIND_FUNCTION => "function",
        HOST_MEMBER_KIND_FIELD => "field",
        HOST_MEMBER_KIND_COMPONENT => "component",
        _ => "member",
    }
}

fn host_handle_error(
    code: i32,
    target: &str,
    member: &str,
    missing_code: ScriptErrorCode,
    expected_epoch: Option<ReflectionEpoch>,
    expected_kind: Option<&str>,
) -> ScriptError {
    match code {
        HOST_HANDLE_NOT_GAME_THREAD => not_game_thread_error(target, member),
        HOST_HANDLE_INVALID_ARGUMENT => ScriptError::new(ScriptErrorCode::InvalidArgument)
            .with_context("host handle binding rejected invalid argument")
            .with_target(target, member),
        HOST_HANDLE_HOST_UNAVAILABLE => bindings_unavailable_error(target, member),
        HOST_HANDLE_NOT_FOUND => ScriptError::new(missing_code)
            .with_context("host reflection object not found")
            .with_target(target, member),
        HOST_HANDLE_STALE_EPOCH => match expected_epoch {
            Some(expected) => epoch_changed_error(target, member, expected),
            None => ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("reflection epoch changed")
                .with_target(target, member),
        },
        HOST_HANDLE_MISSING_HANDLE => ScriptError::new(missing_code)
            .with_context("handle missing from host registry")
            .with_target(target, member)
            .with_types("registered handle", "missing"),
        HOST_HANDLE_KIND_MISMATCH => ScriptError::new(ScriptErrorCode::TypeMismatch)
            .with_context("handle kind mismatch")
            .with_target(target, member)
            .with_types(expected_kind.unwrap_or("matching member kind"), "different host kind"),
        HOST_HANDLE_DUPLICATE_CONFLICT => ScriptError::new(ScriptErrorCode::Rejected)
            .with_context("duplicate handle registration conflict")
            .with_target(target, member),
        HOST_HANDLE_REGISTRATION_FAILED => ScriptError::new(ScriptErrorCode::Rejected)
            .with_context("handle registration failed")
            .with_target(target, member),
        _ => ScriptError::new(ScriptErrorCode::Rejected)
            .with_context(format!("host handle binding failed with code {code}"))
            .with_target(target, member),
    }
}

fn resolve_host_type(
    bindings: &binds::HandleBindings,
    path: &str,
    kind_hint: i32,
    target: &str,
    member: &str,
) -> ScriptResult<HostTypeResolution> {
    let path = CString::new(path).map_err(|_| {
        ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context("type path contains NUL")
            .with_target(target, member)
    })?;
    let mut type_id = 0_u32;
    let mut epoch = 0_u64;
    let mut kind = -1_i32;
    let mut error_code = HOST_HANDLE_OK;
    // SAFETY: The binding takes a NUL-terminated UTF-8 path and writable scalar
    // out-parameters; all pointers stay valid for the duration of the call.
    let ok = unsafe {
        (bindings.resolve_type)(
            path.as_ptr(),
            kind_hint,
            &mut type_id,
            &mut epoch,
            &mut kind,
            &mut error_code,
        )
    };
    if !ok {
        return Err(host_handle_error(
            error_code,
            target,
            member,
            ScriptErrorCode::NotFound,
            None,
            Some(host_type_kind_name(kind_hint)),
        ));
    }
    if type_id == 0 || epoch == 0 || kind < 0 {
        return Err(ScriptError::new(ScriptErrorCode::Rejected)
            .with_context("host returned an invalid type handle")
            .with_target(target, member));
    }
    Ok(HostTypeResolution {
        type_id,
        epoch: ReflectionEpoch::new(epoch),
        kind,
    })
}

fn resolve_host_member(
    bindings: &binds::HandleBindings,
    type_id: u32,
    epoch: ReflectionEpoch,
    name: &str,
    member_kind: i32,
    target: &str,
    member: &str,
) -> ScriptResult<HostMemberResolution> {
    let name = CString::new(name).map_err(|_| {
        ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context("member name contains NUL")
            .with_target(target, member)
    })?;
    let mut member_id = 0_u32;
    let mut out_epoch = 0_u64;
    let mut error_code = HOST_HANDLE_OK;
    // SAFETY: The binding receives a NUL-terminated UTF-8 name and writable
    // scalar out-parameters; all pointers stay valid during the call.
    let ok = unsafe {
        (bindings.resolve_member)(
            type_id,
            epoch.raw(),
            name.as_ptr(),
            member_kind,
            &mut member_id,
            &mut out_epoch,
            &mut error_code,
        )
    };
    if !ok {
        return Err(host_handle_error(
            error_code,
            target,
            member,
            ScriptErrorCode::MissingMember,
            Some(epoch),
            Some(host_member_kind_name(member_kind)),
        ));
    }
    if member_id == 0 || out_epoch == 0 {
        return Err(ScriptError::new(ScriptErrorCode::Rejected)
            .with_context("host returned an invalid member handle")
            .with_target(target, member));
    }
    Ok(HostMemberResolution {
        member_id,
        epoch: ReflectionEpoch::new(out_epoch),
    })
}

fn validate_host_type(
    bindings: &binds::HandleBindings,
    type_id: u32,
    epoch: ReflectionEpoch,
    target: &str,
    member: &str,
) -> ScriptResult<()> {
    // SAFETY: The binding takes only scalar ids and epoch; no pointer is passed.
    let code = unsafe { (bindings.validate_type)(type_id, epoch.raw()) };
    if code == HOST_HANDLE_OK {
        return Ok(());
    }
    Err(host_handle_error(code, target, member, ScriptErrorCode::NotFound, Some(epoch), None))
}

fn validate_host_member(
    bindings: &binds::HandleBindings,
    type_id: u32,
    member_id: u32,
    epoch: ReflectionEpoch,
    target: &str,
    member: &str,
) -> ScriptResult<()> {
    // SAFETY: The binding takes only scalar ids and epoch; no pointer is passed.
    let code = unsafe { (bindings.validate_member)(type_id, member_id, epoch.raw()) };
    if code == HOST_HANDLE_OK {
        return Ok(());
    }
    Err(host_handle_error(code, target, member, ScriptErrorCode::MissingMember, Some(epoch), None))
}

fn intern_type_id(path: &str) -> TypeId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    static IDS: OnceLock<Mutex<HashMap<String, TypeId>>> = OnceLock::new();
    let mut ids = match IDS.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(id) = ids.get(path) {
        return *id;
    }
    let id = TypeId::new(NEXT.fetch_add(1, Ordering::Relaxed));
    ids.insert(path.to_owned(), id);
    id
}

fn validate_identifier(
    value: &str,
    description: &str,
    target: &str,
    member: &str,
) -> ScriptResult<()> {
    if value.is_empty() {
        return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
            .with_context(format!("{description} is empty"))
            .with_target(target, member));
    }
    if value.as_bytes().contains(&0) {
        return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context(format!("{description} contains NUL"))
            .with_target(target, member));
    }
    Ok(())
}

fn bindings_unavailable_error(target: &str, member: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::BindingsUnavailable)
        .with_context("reflection bindings unavailable")
        .with_target(target, member)
}

fn not_game_thread_error(target: &str, member: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::NotGameThread)
        .with_context("operation requires the game thread")
        .with_target(target, member)
}

fn epoch_changed_error(target: &str, member: &str, expected: ReflectionEpoch) -> ScriptError {
    let actual = ReflectionEpoch::current()
        .map(|epoch| epoch.raw().to_string())
        .unwrap_or_else(|| "unavailable".to_owned());
    ScriptError::new(ScriptErrorCode::Rejected)
        .with_context("reflection epoch changed")
        .with_target(target, member)
        .with_types(format!("epoch {}", expected.raw()), actual)
}

fn current_epoch(target: &str, member: &str) -> ScriptResult<ReflectionEpoch> {
    if binds::reflection().is_none() {
        return Err(bindings_unavailable_error(target, member));
    }
    if !ObjectPtr::is_game_thread() {
        return Err(not_game_thread_error(target, member));
    }
    ReflectionEpoch::current().ok_or_else(|| {
        ScriptError::new(ScriptErrorCode::Rejected)
            .with_context("reflection epoch unavailable")
            .with_target(target, member)
    })
}

fn ensure_epoch(epoch: ReflectionEpoch, target: &str, member: &str) -> ScriptResult<()> {
    if binds::reflection().is_none() {
        return Err(bindings_unavailable_error(target, member));
    }
    if !ObjectPtr::is_game_thread() {
        return Err(not_game_thread_error(target, member));
    }
    if !epoch.is_current() {
        return Err(epoch_changed_error(target, member, epoch));
    }
    Ok(())
}

fn validate_object(
    object_id: u64,
    target: &str,
    member: &str,
    expected_class: Option<&str>,
) -> ScriptResult<()> {
    if object_id == 0 {
        return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
            .with_context("object id is zero")
            .with_target(target, member)
            .with_types("non-zero object id", "0"));
    }
    if binds::reflection().is_none() {
        return Err(bindings_unavailable_error(target, member));
    }
    let object = ObjectPtr::from_id(object_id);
    if object.is_null() || !object.is_valid() {
        return Err(ScriptError::new(ScriptErrorCode::NotFound)
            .with_context("object not found or not alive")
            .with_target(target, member)
            .with_types("live object", format!("object {object_id}")));
    }
    if let Some(expected_class) = expected_class
        && !object.is_a(expected_class)
    {
        let actual = object
            .class()
            .and_then(|class| class.path_name())
            .unwrap_or_else(|| format!("object {object_id}"));
        return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
            .with_context("object class does not match handle class")
            .with_target(target, member)
            .with_types(expected_class.to_owned(), actual));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::ReflectionBinds;
    use crate::binds::delegate_test_support::with_reflection;
    use core::ffi::{c_char, c_void};
    use std::cell::RefCell;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    #[derive(Clone)]
    struct MockState {
        game_thread: bool,
        generation: u64,
        class_found: bool,
        class_ptr: usize,
        class_path: String,
        function_found: bool,
        function_ptr: usize,
        function_name: String,
        object_id: u64,
        object_ptr: usize,
        object_valid: bool,
        object_is_a: bool,
        object_class_ptr: usize,
        object_class_path: String,
        property_name: String,
        property_kind: u32,
        property_number: f64,
        property_bits: u64,
        property_string: Option<String>,
        property_object: u64,
        write_ok: bool,
        struct_path: String,
        field_name: String,
        struct_bits: Option<u64>,
        struct_string: Option<String>,
        last_property_bits: Option<(u64, u32, u64)>,
        last_property_string: Option<(u64, String)>,
        last_struct_bits: Option<(u64, u32, u64)>,
        path_array_length: i32,
        find_class_calls: u32,
        find_function_calls: u32,
    }

    impl Default for MockState {
        fn default() -> Self {
            Self {
                game_thread: true,
                generation: 7,
                class_found: true,
                class_ptr: 0x100,
                class_path: "/Script/Example.Actor".to_owned(),
                function_found: true,
                function_ptr: 0x200,
                function_name: "Heal".to_owned(),
                object_id: 7,
                object_ptr: 0x300,
                object_valid: true,
                object_is_a: true,
                object_class_ptr: 0x100,
                object_class_path: "/Script/Example.Actor".to_owned(),
                property_name: "Health".to_owned(),
                property_kind: sys::SCRIPT_TYPE_INT32,
                property_number: 1.5,
                property_bits: 42,
                property_string: Some("hello".to_owned()),
                property_object: 0,
                write_ok: true,
                struct_path: "Stats".to_owned(),
                field_name: "Count".to_owned(),
                struct_bits: Some(17),
                struct_string: Some("field".to_owned()),
                last_property_bits: None,
                last_property_string: None,
                last_struct_bits: None,
                path_array_length: 2,
                find_class_calls: 0,
                find_function_calls: 0,
            }
        }
    }

    thread_local! {
        static MOCK: RefCell<MockState> = RefCell::new(MockState::default());
    }

    fn c_str(pointer: *const c_char) -> Option<String> {
        if pointer.is_null() {
            return None;
        }
        // SAFETY: 宿主回调保证非空输入是以 NUL 结尾的有效 UTF-8 字符串。
        unsafe { CStr::from_ptr(pointer) }.to_str().ok().map(str::to_owned)
    }

    fn copy_text(text: &str, out: *mut c_char, capacity: i32) -> i32 {
        let len = text.len() as i32;
        if out.is_null() || capacity <= 0 {
            return len;
        }
        if capacity <= len {
            return -1;
        }
        // SAFETY: 调用方提供至少 `capacity` 字节的可写缓冲区。
        unsafe {
            core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), text.len());
            *out.add(text.len()) = 0;
        }
        len
    }

    unsafe extern "C" fn mock_game_thread() -> bool {
        MOCK.with(|mock| mock.borrow().game_thread)
    }

    unsafe extern "C" fn mock_generation() -> u64 {
        MOCK.with(|mock| mock.borrow().generation)
    }

    unsafe extern "C" fn mock_find_class(path: *const c_char) -> *mut c_void {
        MOCK.with(|mock| {
            let mut mock = mock.borrow_mut();
            mock.find_class_calls += 1;
            if mock.class_found && c_str(path).as_deref() == Some(mock.class_path.as_str()) {
                mock.class_ptr as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        })
    }

    unsafe extern "C" fn mock_find_function(
        class: *mut c_void,
        name: *const c_char,
    ) -> *mut c_void {
        MOCK.with(|mock| {
            let mut mock = mock.borrow_mut();
            mock.find_function_calls += 1;
            if mock.function_found
                && class as usize == mock.class_ptr
                && c_str(name).as_deref() == Some(mock.function_name.as_str())
            {
                mock.function_ptr as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        })
    }

    unsafe extern "C" fn mock_get_object_pointer(id: u64) -> *mut c_void {
        MOCK.with(|mock| {
            let mock = mock.borrow();
            if id == mock.object_id {
                mock.object_ptr as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        })
    }

    unsafe extern "C" fn mock_is_valid_object(object: *const c_void) -> bool {
        MOCK.with(|mock| {
            let mock = mock.borrow();
            mock.object_valid && object as usize == mock.object_ptr
        })
    }

    unsafe extern "C" fn mock_is_object_a(
        object: *const c_void,
        class_path: *const c_char,
    ) -> bool {
        MOCK.with(|mock| {
            let mock = mock.borrow();
            object as usize == mock.object_ptr
                && mock.object_is_a
                && c_str(class_path).as_deref() == Some(mock.class_path.as_str())
        })
    }

    unsafe extern "C" fn mock_get_object_class(object: *const c_void) -> *mut c_void {
        MOCK.with(|mock| {
            let mock = mock.borrow();
            if object as usize == mock.object_ptr {
                mock.object_class_ptr as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        })
    }

    unsafe extern "C" fn mock_object_id(_: *const c_void) -> u64 {
        MOCK.with(|mock| mock.borrow().object_id)
    }

    unsafe extern "C" fn mock_copy_object_path_name(
        _: *const c_void,
        out: *mut c_char,
        capacity: i32,
    ) -> i32 {
        MOCK.with(|mock| copy_text(&mock.borrow().object_class_path, out, capacity))
    }

    unsafe extern "C" fn mock_property_read(
        object_id: u64,
        name: *const c_char,
        kind: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() {
            return false;
        }
        if !error.is_null() {
            // SAFETY: The caller supplies a writable error structure.
            unsafe { (*error).clear() };
        }
        // SAFETY: `out` was checked non-null; preserve caller text buffer metadata.
        let (out_text, capacity) = unsafe { ((*out).out_text, (*out).capacity) };
        let mut payload = sys::RsValuePayload {
            out_text,
            capacity,
            text_length: -1,
            ..sys::RsValuePayload::default()
        };
        let ok = MOCK.with(|mock| {
            let mock = mock.borrow();
            let matches = object_id == mock.object_id
                && c_str(name).as_deref() == Some(mock.property_name.as_str());
            if !matches {
                return false;
            }
            match mode {
                k if k == sys::VALUE_MODE_NUMBER as u32 => {
                    if kind == mock.property_kind {
                        payload.number = mock.property_number;
                    }
                    true
                }
                k if k == sys::VALUE_MODE_BITS as u32 => {
                    if kind == mock.property_kind {
                        payload.bits = mock.property_bits;
                    }
                    true
                }
                k if k == sys::VALUE_MODE_TEXT as u32 => match &mock.property_string {
                    Some(text) => {
                        let length = copy_text(text, out_text, capacity);
                        payload.text_length = length;
                        length >= 0
                    }
                    None => false,
                },
                k if k == sys::VALUE_MODE_OBJECT as u32 => {
                    payload.object_id = mock.property_object;
                    true
                }
                _ => false,
            }
        });
        // SAFETY: `out` was checked non-null and writable.
        unsafe { *out = payload };
        ok
    }

    unsafe extern "C" fn mock_property_write(
        object_id: u64,
        name: *const c_char,
        kind: u32,
        mode: u32,
        value: *const sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        if value.is_null() {
            return false;
        }
        if !error.is_null() {
            // SAFETY: The caller supplies a writable error structure.
            unsafe { (*error).clear() };
        }
        // SAFETY: `value` was checked non-null.
        let value = unsafe { *value };
        MOCK.with(|mock| {
            let mut mock = mock.borrow_mut();
            let matches = object_id == mock.object_id
                && c_str(name).as_deref() == Some(mock.property_name.as_str());
            if !matches || !mock.write_ok {
                return false;
            }
            match mode {
                k if k == sys::VALUE_MODE_NUMBER as u32 => {
                    if kind != mock.property_kind {
                        return false;
                    }
                    mock.property_number = value.number;
                    true
                }
                k if k == sys::VALUE_MODE_BITS as u32 => {
                    if kind != mock.property_kind {
                        return false;
                    }
                    mock.last_property_bits = Some((object_id, kind, value.bits));
                    true
                }
                k if k == sys::VALUE_MODE_TEXT as u32 => {
                    let Some(text) = c_str(value.text) else {
                        return false;
                    };
                    mock.last_property_string = Some((object_id, text));
                    true
                }
                k if k == sys::VALUE_MODE_OBJECT as u32 => {
                    mock.property_object = value.object_id;
                    true
                }
                _ => false,
            }
        })
    }

    unsafe extern "C" fn mock_struct_read(
        object_id: u64,
        struct_path: *const c_char,
        field_name: *const c_char,
        kind: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() {
            return false;
        }
        if !error.is_null() {
            // SAFETY: The caller supplies a writable error structure.
            unsafe { (*error).clear() };
        }
        // SAFETY: `out` was checked non-null; preserve caller text buffer metadata.
        let (out_text, capacity) = unsafe { ((*out).out_text, (*out).capacity) };
        let mut payload = sys::RsValuePayload {
            out_text,
            capacity,
            text_length: -1,
            ..sys::RsValuePayload::default()
        };
        let ok = MOCK.with(|mock| {
            let mock = mock.borrow();
            let matches = object_id == mock.object_id
                && c_str(struct_path).as_deref() == Some(mock.struct_path.as_str())
                && c_str(field_name).as_deref() == Some(mock.field_name.as_str());
            if !matches {
                return false;
            }
            match mode {
                k if k == sys::VALUE_MODE_BITS as u32 => {
                    if kind != mock.property_kind {
                        return false;
                    }
                    match mock.struct_bits {
                        Some(bits) => {
                            payload.bits = bits;
                            true
                        }
                        None => false,
                    }
                }
                k if k == sys::VALUE_MODE_TEXT as u32 => match &mock.struct_string {
                    Some(text) => {
                        let length = copy_text(text, out_text, capacity);
                        payload.text_length = length;
                        length >= 0
                    }
                    None => false,
                },
                _ => false,
            }
        });
        // SAFETY: `out` was checked non-null and writable.
        unsafe { *out = payload };
        ok
    }

    unsafe extern "C" fn mock_struct_write(
        object_id: u64,
        struct_path: *const c_char,
        field_name: *const c_char,
        kind: u32,
        mode: u32,
        value: *const sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        if value.is_null() {
            return false;
        }
        if !error.is_null() {
            // SAFETY: The caller supplies a writable error structure.
            unsafe { (*error).clear() };
        }
        // SAFETY: `value` was checked non-null.
        let value = unsafe { *value };
        MOCK.with(|mock| {
            let mut mock = mock.borrow_mut();
            let matches = object_id == mock.object_id
                && c_str(struct_path).as_deref() == Some(mock.struct_path.as_str())
                && c_str(field_name).as_deref() == Some(mock.field_name.as_str());
            if !matches || !mock.write_ok {
                return false;
            }
            match mode {
                k if k == sys::VALUE_MODE_BITS as u32 => {
                    if kind != mock.property_kind {
                        return false;
                    }
                    mock.last_struct_bits = Some((object_id, kind, value.bits));
                    true
                }
                k if k == sys::VALUE_MODE_TEXT as u32 => {
                    let Some(text) = c_str(value.text) else {
                        return false;
                    };
                    mock.last_property_string = Some((object_id, text));
                    true
                }
                _ => false,
            }
        })
    }

    unsafe extern "C" fn mock_path_container_length(
        _: u64,
        _: *const sys::RsScriptAccessPath,
    ) -> i32 {
        MOCK.with(|mock| mock.borrow().path_array_length)
    }

    unsafe extern "C" fn mock_path_container_op(
        id: u64,
        path: *const sys::RsScriptAccessPath,
        op: u32,
        _: i32,
        _: *const sys::RsScriptTypeDescriptor,
        out: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        unsafe {
            if !error.is_null() {
                (*error).clear();
            }
            let count = if op == crate::script::cell::PATH_CONTAINER_OP_LENGTH {
                mock_path_container_length(id, path)
            } else {
                -1
            };
            if !out.is_null() {
                (*out).count = count;
            }
            count >= 0
        }
    }

    unsafe extern "C" fn mock_path_read(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        _: u32,
        _: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        error: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() || path.is_null() {
            return false;
        }
        if !error.is_null() {
            // SAFETY: The caller supplies a writable error structure.
            unsafe { (*error).clear() };
        }
        MOCK.with(|mock| {
            let mock = mock.borrow();
            if object_id != mock.object_id || mode != sys::VALUE_MODE_BITS as u32 {
                return false;
            }
            // SAFETY: The host lends a live path and the callback writes to payload.
            let value = unsafe {
                let path = &*path;
                if path.segment_count == 0 {
                    mock.property_bits
                } else {
                    let segment = &*path.segments.add((path.segment_count - 1) as usize);
                    segment.index as u64 + 10
                }
            };
            // SAFETY: `out` was checked non-null above.
            unsafe {
                (*out).bits = value;
                (*out).is_set = true;
            }
            true
        })
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.is_game_thread = mock_game_thread;
        reflection.get_reflection_generation = mock_generation;
        reflection.find_class = mock_find_class;
        reflection.find_function = mock_find_function;
        reflection.get_object_pointer = mock_get_object_pointer;
        reflection.is_valid_object = mock_is_valid_object;
        reflection.is_object_a = mock_is_object_a;
        reflection.get_object_class = mock_get_object_class;
        reflection.get_object_id = mock_object_id;
        reflection.copy_object_path_name = mock_copy_object_path_name;
        reflection.value_codec_reflection_property_read = mock_property_read;
        reflection.value_codec_reflection_property_write = mock_property_write;
        reflection.value_codec_reflection_struct_read = mock_struct_read;
        reflection.value_codec_reflection_struct_write = mock_struct_write;
        reflection.value_codec_reflection_path_container_op = Some(mock_path_container_op);
        reflection.value_codec_reflection_path_read = mock_path_read;
        reflection
    });

    fn with_mock<T>(state: MockState, test: impl FnOnce() -> T) -> T {
        MOCK.with(|mock| *mock.borrow_mut() = state);
        with_reflection(&REFLECTION, test)
    }

    fn mock_update(update: impl FnOnce(&mut MockState)) {
        MOCK.with(|mock| update(&mut mock.borrow_mut()));
    }

    fn expect_err<T>(result: ScriptResult<T>) -> ScriptError {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(error) => error,
        }
    }

    #[test]
    fn reflection_epoch_reads_current_generation() {
        assert_eq!(ReflectionEpoch::current(), None);
        assert!(!ReflectionEpoch::new(1).is_current());

        let result = with_mock(MockState::default(), || {
            let current = ReflectionEpoch::current().expect("epoch");
            assert_eq!(current, ReflectionEpoch::new(7));
            assert!(current.is_current());
            assert!(!ReflectionEpoch::new(8).is_current());
            current
        });
        assert_eq!(result.raw(), 7);
    }

    #[test]
    fn class_handle_identity_and_constructors() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let handle = ClassHandle::resolve("/Script/Example.Actor").expect("class");
            assert_eq!(handle.path(), state.class_path);
            assert_eq!(handle.epoch(), ReflectionEpoch::new(state.generation));
            assert_eq!(handle.object_id(), state.object_id);
            assert!(handle.ensure_epoch().is_ok());
            assert!(handle.class().is_ok());
            assert!(handle.object().is_ok());

            let same = ClassHandle::resolve("/Script/Example.Actor").expect("class");
            assert_eq!(handle, same);
            assert_eq!(handle.type_id(), same.type_id());

            let owned = ClassHandle::resolve_owned(state.class_path.clone()).expect("class");
            assert_eq!(handle, owned);
        });
    }

    #[test]
    fn class_handle_errors_distinguish_causes() {
        assert_eq!(
            ClassHandle::resolve("/Script/Example.Actor").unwrap_err().code(),
            ScriptErrorCode::BindingsUnavailable
        );
        assert_eq!(ClassHandle::resolve("").unwrap_err().code(), ScriptErrorCode::InvalidArgument);
        assert_eq!(
            ClassHandle::resolve("/Script/Example\0Actor").unwrap_err().code(),
            ScriptErrorCode::InvalidUtf8
        );

        let state = MockState {
            class_found: false,
            ..MockState::default()
        };
        let error = with_mock(state, || ClassHandle::resolve("/Script/Example.Actor").unwrap_err());
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        let context = error.context().expect("context");
        assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
        assert_eq!(context.member.as_deref(), Some("<class>"));

        let off_thread = MockState {
            game_thread: false,
            ..MockState::default()
        };
        let error =
            with_mock(off_thread, || ClassHandle::resolve("/Script/Example.Actor").unwrap_err());
        assert_eq!(error.code(), ScriptErrorCode::NotGameThread);
    }

    #[test]
    fn function_handle_resolves_and_rejects_missing_members() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let handle =
                FunctionHandle::resolve("/Script/Example.Actor", "Heal").expect("function");
            assert_eq!(handle.class_path(), state.class_path);
            assert_eq!(handle.function_name(), state.function_name);
            assert_eq!(handle.epoch(), ReflectionEpoch::new(state.generation));
            assert!(handle.function().is_ok());
            assert_eq!(handle.clone(), handle);

            let mut missing = state.clone();
            missing.function_found = false;
            let error = with_mock(missing, || {
                FunctionHandle::resolve("/Script/Example.Actor", "Heal").unwrap_err()
            });
            assert_eq!(error.code(), ScriptErrorCode::MissingMember);
            let context = error.context().expect("context");
            assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
            assert_eq!(context.member.as_deref(), Some("Heal"));
        });
    }

    #[test]
    fn function_handle_stale_epoch_and_layout_errors() {
        let state = MockState::default();
        with_mock(state, || {
            let handle =
                FunctionHandle::resolve("/Script/Example.Actor", "Heal").expect("function");
            mock_update(|mock| mock.generation += 1);

            let error = handle.ensure_epoch().unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::Rejected);
            let context = error.context().expect("context");
            assert_eq!(context.message, "reflection epoch changed");
            assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
            assert_eq!(context.member.as_deref(), Some("Heal"));
            assert_eq!(context.expected.as_deref(), Some("epoch 7"));
            assert_eq!(context.actual.as_deref(), Some("8"));

            let layout = expect_err(handle.layout(&[]));
            assert_eq!(layout.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                layout.context().and_then(|context| context.member.as_deref()),
                Some("Heal")
            );
        });
    }

    #[test]
    fn function_handle_layout_validation_never_panics() {
        let state = MockState::default();
        with_mock(state, || {
            let handle =
                FunctionHandle::resolve("/Script/Example.Actor", "Heal").expect("function");
            let nuls = expect_err(handle.layout(&["Pa\0ram"]));
            assert_eq!(nuls.code(), ScriptErrorCode::InvalidUtf8);
            let unavailable = expect_err(handle.layout(&[]));
            assert_eq!(unavailable.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                unavailable.context().map(|context| context.message.as_str()),
                Some("function layout rejected")
            );
        });
    }

    #[test]
    fn property_handle_round_trip_and_context() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let handle = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                .expect("property");
            assert_eq!(handle.class_path(), state.class_path);
            assert_eq!(handle.property_name(), state.property_name);
            assert_eq!(handle.kind(), PropertyKind::Int32);
            assert_eq!(handle.kind().script_type(), sys::SCRIPT_TYPE_INT32);
            assert!(handle.ensure_epoch().is_ok());
            assert_eq!(handle.get(state.object_id).expect("read"), 42);
            handle.set(state.object_id, 99).expect("write");
            let written = MOCK.with(|mock| mock.borrow().last_property_bits);
            assert_eq!(written, Some((state.object_id, sys::SCRIPT_TYPE_INT32, 99)));

            let zero = handle.get(0).unwrap_err();
            assert_eq!(zero.code(), ScriptErrorCode::InvalidArgument);
            assert_eq!(
                zero.context().and_then(|context| context.expected.as_deref()),
                Some("non-zero object id")
            );

            let same = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                .expect("property");
            assert_eq!(handle, same);
            assert_eq!(handle.clone(), handle);
        });
    }

    #[test]
    fn property_handle_reports_stale_epoch_and_class_mismatch() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let handle = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                .expect("property");
            mock_update(|mock| {
                mock.object_is_a = false;
                mock.object_class_path = "/Script/Example.Other".to_owned();
            });
            let mismatch = handle.get(state.object_id).unwrap_err();
            assert_eq!(mismatch.code(), ScriptErrorCode::TypeMismatch);
            let context = mismatch.context().expect("context");
            assert_eq!(context.expected.as_deref(), Some("/Script/Example.Actor"));
            assert_eq!(context.actual.as_deref(), Some("/Script/Example.Other"));

            mock_update(|mock| mock.generation += 1);
            let stale = handle.get(state.object_id).unwrap_err();
            assert_eq!(stale.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                stale.context().map(|context| context.message.as_str()),
                Some("reflection epoch changed")
            );
        });
    }

    #[test]
    fn property_handle_string_text_and_rejections() {
        let state = MockState {
            property_name: "Label".to_owned(),
            ..MockState::default()
        };
        with_mock(state.clone(), || {
            let string_handle = PropertyHandle::<String>::resolve("/Script/Example.Actor", "Label")
                .expect("property");
            assert_eq!(string_handle.get(state.object_id).expect("read"), "hello");
            string_handle.set(state.object_id, "world".to_owned()).expect("write");
            assert_eq!(
                MOCK.with(|mock| mock.borrow().last_property_string.clone()),
                Some((state.object_id, "world".to_owned()))
            );

            let text_handle = PropertyHandle::<FText>::resolve("/Script/Example.Actor", "Label")
                .expect("property");
            let converted = text_handle.get(state.object_id).unwrap_err();
            assert_eq!(converted.code(), ScriptErrorCode::ConversionFailed);
            let context = converted.context().expect("context");
            assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
            assert_eq!(context.member.as_deref(), Some("Label"));
            assert_eq!(context.expected.as_deref(), Some("text"));

            mock_update(|mock| mock.property_string = None);
            let missing = string_handle.get(state.object_id).unwrap_err();
            assert_eq!(missing.code(), ScriptErrorCode::MissingMember);
            assert_eq!(
                missing.context().and_then(|context| context.member.as_deref()),
                Some("Label")
            );

            mock_update(|mock| mock.write_ok = false);
            let rejected = string_handle.set(state.object_id, "blocked".to_owned()).unwrap_err();
            assert_eq!(rejected.code(), ScriptErrorCode::Rejected);
        });
    }

    #[test]
    fn property_handle_object_id_round_trip() {
        let state = MockState {
            property_name: "Target".to_owned(),
            property_object: 55,
            ..MockState::default()
        };
        with_mock(state.clone(), || {
            let handle = PropertyHandle::<ObjectId>::resolve("/Script/Example.Actor", "Target")
                .expect("property");
            assert_eq!(handle.kind(), PropertyKind::Object);
            let value = handle.get(state.object_id).expect("read");
            assert_eq!(value, ObjectId::new(55));
            handle.set(state.object_id, ObjectId::new(77)).expect("write");
            assert_eq!(handle.get(state.object_id).expect("read"), ObjectId::new(77));
        });
    }

    #[test]
    fn property_handle_rejects_invalid_names() {
        let state = MockState::default();
        with_mock(state, || {
            let empty = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "").unwrap_err();
            assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
            let nul =
                PropertyHandle::<i32>::resolve("/Script/Example.Actor", "He\0alth").unwrap_err();
            assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
            let context = nul.context().expect("context");
            assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
            assert_eq!(context.member.as_deref(), Some("He\0alth"));
        });
    }

    #[test]
    fn struct_field_handle_round_trip_and_errors() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let handle = StructFieldHandle::<i32>::resolve("Stats", "Count").expect("field");
            assert_eq!(handle.struct_path(), "Stats");
            assert_eq!(handle.field_name(), "Count");
            assert_eq!(handle.kind(), PropertyKind::Int32);
            assert!(handle.ensure_epoch().is_ok());
            assert_eq!(handle.get(state.object_id).expect("read"), 17);
            handle.set(state.object_id, 23).expect("write");
            assert_eq!(
                MOCK.with(|mock| mock.borrow().last_struct_bits),
                Some((state.object_id, sys::SCRIPT_TYPE_INT32, 23))
            );

            let zero = handle.get(0).unwrap_err();
            assert_eq!(zero.code(), ScriptErrorCode::InvalidArgument);
            assert_eq!(zero.context().and_then(|context| context.target.as_deref()), Some("Stats"));

            mock_update(|mock| mock.struct_bits = None);
            let missing = handle.get(state.object_id).unwrap_err();
            assert_eq!(missing.code(), ScriptErrorCode::MissingMember);
            let context = missing.context().expect("context");
            assert_eq!(context.target.as_deref(), Some("Stats"));
            assert_eq!(context.member.as_deref(), Some("Count"));
            assert_eq!(context.expected.as_deref(), Some("int32"));

            mock_update(|mock| mock.generation += 1);
            let stale = handle.ensure_epoch().unwrap_err();
            assert_eq!(stale.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                stale.context().map(|context| context.message.as_str()),
                Some("reflection epoch changed")
            );
        });
    }

    #[test]
    fn struct_field_handle_string_and_name_validation() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let handle = StructFieldHandle::<String>::resolve("Stats", "Count").expect("field");
            assert_eq!(handle.get(state.object_id).expect("read"), "field");
            handle.set(state.object_id, "value".to_owned()).expect("write");
            assert_eq!(
                MOCK.with(|mock| mock.borrow().last_property_string.clone()),
                Some((state.object_id, "value".to_owned()))
            );

            let empty = StructFieldHandle::<i32>::resolve("", "Count").unwrap_err();
            assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
            let nul = StructFieldHandle::<i32>::resolve("Stats", "Co\0unt").unwrap_err();
            assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
        });
    }

    #[test]
    fn handle_values_reject_zero_ids_without_host() {
        let read_error = <i32 as HandleValue>::read_property(0, "Health").unwrap_err();
        assert_eq!(read_error.code(), ScriptErrorCode::InvalidArgument);
        let write_error =
            <String as HandleValue>::write_property(0, "Label", &"x".to_owned()).unwrap_err();
        assert_eq!(write_error.code(), ScriptErrorCode::InvalidArgument);
        let struct_error =
            <ObjectId as HandleValue>::read_struct_field(0, "Stats", "Count").unwrap_err();
        assert_eq!(struct_error.code(), ScriptErrorCode::InvalidArgument);

        let no_bindings = <i32 as HandleValue>::read_property(1, "Health").unwrap_err();
        assert_eq!(no_bindings.code(), ScriptErrorCode::BindingsUnavailable);
        let nul = <i32 as HandleValue>::read_property(1, "He\0alth").unwrap_err();
        assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
    }

    #[test]
    fn type_id_is_copy_ordered_and_hashable() {
        use std::collections::HashSet;

        let one = TypeId::new(1);
        let two = TypeId::new(2);
        assert!(one < two);
        assert_eq!(one.raw(), 1);
        let mut set = HashSet::new();
        set.insert(one);
        assert!(set.contains(&TypeId::new(1)));
    }

    #[test]
    fn object_id_wrapper_is_zero_aware() {
        assert!(ObjectId::default().is_null());
        assert!(!ObjectId::from(5).is_null());
        assert_eq!(u64::from(ObjectId::new(9)), 9);
    }

    #[test]
    fn handle_cache_refreshes_after_epoch_change_and_rejects_stale_handles() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let cache = HandleCache::<PropertyHandle<i32>>::new();
            let first = cache
                .get_or_resolve("/Script/Example.Actor", "Health", || {
                    PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                })
                .expect("initial handle");
            assert_eq!(first.epoch(), ReflectionEpoch::new(7));
            assert_eq!(first.get(state.object_id).expect("read"), 42);

            mock_update(|mock| mock.generation += 1);
            let stale = first.get(state.object_id).unwrap_err();
            assert_eq!(stale.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                stale.context().map(|context| context.message.as_str()),
                Some("reflection epoch changed")
            );

            let refreshed = cache
                .get_or_resolve("/Script/Example.Actor", "Health", || {
                    PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                })
                .expect("refreshed handle");
            assert_eq!(refreshed.epoch(), ReflectionEpoch::new(8));
            assert_eq!(refreshed.get(state.object_id).expect("read"), 42);
            assert!(!first.ensure_epoch().is_ok());
            assert!(refreshed.ensure_epoch().is_ok());
        });
    }

    #[test]
    fn handle_cache_revalidates_when_host_removes_entry_without_epoch_change() {
        with_host_mock(HostMockState::default(), || {
            let cache = HandleCache::<PropertyHandle<i32>>::new();
            let first = cache
                .get_or_resolve("/Script/Example.Actor", "Health", || {
                    PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                })
                .expect("initial handle");
            let first_member = first.host_member_id;
            assert!(first_member.is_some());
            host_mock_update(|mock| {
                mock.members.retain(|_, id| Some(*id) != first_member);
                mock.members_by_id.remove(&first_member.unwrap());
            });
            let refreshed = cache
                .get_or_resolve("/Script/Example.Actor", "Health", || {
                    PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                })
                .expect("revalidated handle");
            assert_ne!(refreshed.host_member_id, first_member);
            refreshed.ensure_epoch().expect("re-resolved handle is valid");
        });
    }

    #[test]
    fn handle_cache_reports_rejected_without_bindings_or_epoch() {
        let cache = HandleCache::<PropertyHandle<i32>>::new();
        let error = cache
            .get_or_resolve("/Script/Example.Actor", "Health", || {
                unreachable!("resolution must not run without an epoch")
            })
            .unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::Rejected);
        let context = error.context().expect("context");
        assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
        assert_eq!(context.member.as_deref(), Some("Health"));
    }

    #[test]
    fn extended_handle_values_cover_remaining_reference_and_string_forms() {
        let state = MockState {
            property_name: "Asset".to_owned(),
            property_string: Some("hello".to_owned()),
            property_object: 55,
            ..MockState::default()
        };
        with_mock(state.clone(), || {
            let utf8 = PropertyHandle::<FUtf8String>::resolve("/Script/Example.Actor", "Asset")
                .expect("utf8 handle");
            assert_eq!(utf8.kind(), PropertyKind::Utf8String);
            assert_eq!(utf8.get(state.object_id).expect("utf8 read").as_str(), "hello");
            utf8.set(state.object_id, FUtf8String::new("updated")).expect("utf8 write");
            assert_eq!(
                MOCK.with(|mock| mock.borrow().last_property_string.clone()),
                Some((state.object_id, "updated".to_owned()))
            );

            let path = PropertyHandle::<FFieldPath>::resolve("/Script/Example.Actor", "Asset")
                .expect("field path handle");
            assert_eq!(path.kind(), PropertyKind::FieldPath);
            assert_eq!(path.get(state.object_id).expect("path read").as_str(), "hello");

            let soft =
                PropertyHandle::<SoftObjectPtr<()>>::resolve("/Script/Example.Actor", "Asset")
                    .expect("soft handle");
            assert_eq!(soft.kind(), PropertyKind::SoftObject);
            assert_eq!(soft.get(state.object_id).expect("soft read").as_str(), "hello");
            let soft_class =
                PropertyHandle::<SoftClassPtr<()>>::resolve("/Script/Example.Actor", "Asset")
                    .expect("soft class handle");
            assert_eq!(soft_class.kind(), PropertyKind::SoftClass);
            assert_eq!(soft_class.get(state.object_id).expect("soft class read").as_str(), "hello");

            let weak =
                PropertyHandle::<WeakObjectPtr<()>>::resolve("/Script/Example.Actor", "Asset")
                    .expect("weak handle");
            assert_eq!(weak.kind(), PropertyKind::WeakObject);
            assert_eq!(weak.get(state.object_id).expect("weak read").id(), 55);
            weak.set(state.object_id, WeakObjectPtr::from_id(77)).expect("weak write");
            assert_eq!(weak.get(state.object_id).expect("weak reread").id(), 77);

            let lazy =
                PropertyHandle::<LazyObjectPtr<()>>::resolve("/Script/Example.Actor", "Asset")
                    .expect("lazy handle");
            assert_eq!(lazy.kind(), PropertyKind::LazyObject);
            assert_eq!(lazy.get(state.object_id).expect("lazy read").id(), 77);

            let class = PropertyHandle::<SubclassOf<()>>::resolve("/Script/Example.Actor", "Asset")
                .expect("class handle");
            assert_eq!(class.kind(), PropertyKind::Class);
            assert_eq!(class.get(state.object_id).expect("class read").id(), 77);

            let interface =
                PropertyHandle::<UInterface<()>>::resolve("/Script/Example.Actor", "Asset")
                    .expect("interface handle");
            assert_eq!(interface.kind(), PropertyKind::Interface);
            assert_eq!(interface.get(state.object_id).expect("interface read").id(), 77);

            let object = PropertyHandle::<UObj<()>>::resolve("/Script/Example.Actor", "Asset")
                .expect("object handle");
            assert_eq!(object.kind(), PropertyKind::Object);
            assert_eq!(object.get(state.object_id).expect("object read").id(), 77);
        });
    }

    #[test]
    fn property_path_handle_owns_path_for_container_and_enum_forms() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct TestEnum(u32);

        impl RurealValue for TestEnum {
            const KIND: u32 = sys::SCRIPT_TYPE_ENUM;

            fn read_property(object_id: u64, path: &Path) -> Self {
                let kind = <Self as RurealValue>::KIND;
                Self(
                    access::try_get_element_bits(object_id, path, 0, kind, SIDE_VALUE)
                        .unwrap_or_default() as u32,
                )
            }

            fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
                let kind = <Self as RurealValue>::KIND;
                access::try_get_element_bits(object_id, path, 0, kind, SIDE_VALUE)
                    .map(|bits| Self(bits as u32))
            }

            fn write_property(&self, object_id: u64, path: &Path) {
                let kind = <Self as RurealValue>::KIND;
                let _ = access::try_set_element_bits(
                    object_id,
                    path,
                    0,
                    kind,
                    SIDE_VALUE,
                    u64::from(self.0),
                );
            }
        }

        let state = MockState {
            property_name: "Array".to_owned(),
            property_bits: 99,
            ..MockState::default()
        };
        with_mock(state.clone(), || {
            let array = PropertyPathHandle::<crate::RsArray<i32>>::resolve(
                "/Script/Example.Actor",
                "Array",
            )
            .expect("array path handle");
            assert_eq!(array.path().name(), "Array");
            assert_eq!(array.kind(), sys::SCRIPT_TYPE_ARRAY);
            assert_eq!(array.get(state.object_id).expect("array read").as_slice(), &[10, 11]);
            assert_eq!(array.epoch(), ReflectionEpoch::new(7));

            let enumeration =
                PropertyPathHandle::<TestEnum>::resolve("/Script/Example.Actor", "Kind")
                    .expect("enum path handle");
            assert_eq!(enumeration.get(state.object_id).expect("enum read"), TestEnum(99));

            mock_update(|mock| mock.generation += 1);
            let stale = array.get(state.object_id).unwrap_err();
            assert_eq!(stale.code(), ScriptErrorCode::Rejected);
            let write = array.set(state.object_id, crate::RsArray::new()).unwrap_err();
            assert_eq!(write.code(), ScriptErrorCode::Rejected);
        });
    }

    #[test]
    fn delegate_property_handle_reports_identity_and_epoch() {
        let state = MockState::default();
        with_mock(state.clone(), || {
            let handle = DelegatePropertyHandle::resolve("/Script/Example.Actor", "OnHeal")
                .expect("delegate handle");
            assert_eq!(handle.class_path(), state.class_path);
            assert_eq!(handle.property_name(), "OnHeal");
            assert_eq!(handle.kind(), PropertyKind::Delegate);
            assert_eq!(handle.epoch(), ReflectionEpoch::new(7));
            assert!(handle.ensure_epoch().is_ok());
            let invalid = handle
                .try_add(0, ObjectPtr::from_id(0), "")
                .expect_err("invalid delegate handle object");
            assert_eq!(invalid.code(), ScriptErrorCode::InvalidArgument);
            mock_update(|mock| mock.generation += 1);
            let stale = handle.ensure_epoch().unwrap_err();
            assert_eq!(stale.code(), ScriptErrorCode::Rejected);
            let stale_clear = handle.try_clear(1).expect_err("stale delegate handle");
            assert_eq!(stale_clear.code(), ScriptErrorCode::Rejected);
            let stale_add = handle
                .try_add(1, ObjectPtr::from_id(2), "OnHeal")
                .expect_err("stale delegate handle add");
            assert_eq!(stale_add.code(), ScriptErrorCode::Rejected);
        });
    }

    #[test]
    fn function_handle_direction_count_mismatch_rejects_without_another_lookup() {
        let state = MockState::default();
        with_mock(state, || {
            let handle =
                FunctionHandle::resolve("/Script/Example.Actor", "Heal").expect("function");
            let before = MOCK.with(|mock| {
                let mock = mock.borrow();
                (mock.find_class_calls, mock.find_function_calls)
            });
            let error = match handle.layout_with_directions(&["Value"], &[]) {
                Ok(_) => panic!("direction count mismatch"),
                Err(error) => error,
            };
            assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);
            assert_eq!(error.context().and_then(|context| context.member.as_deref()), Some("Heal"));
            let layout_error =
                match handle.layout_with_directions(&["Value"], &[sys::PARAM_DIRECTION_IN]) {
                    Ok(_) => panic!("missing layout host"),
                    Err(error) => error,
                };
            assert_eq!(layout_error.code(), ScriptErrorCode::Rejected);
            let after = MOCK.with(|mock| {
                let mock = mock.borrow();
                (mock.find_class_calls, mock.find_function_calls)
            });
            assert_eq!(after, before, "layout validation must not re-resolve the function");
        });
    }

    #[derive(Clone)]
    struct HostMockState {
        game_thread: bool,
        epoch: u64,
        next_type_id: u32,
        next_member_id: u32,
        types_by_path: std::collections::HashMap<String, (u32, i32)>,
        types_by_id: std::collections::HashMap<u32, (String, i32)>,
        members: std::collections::HashMap<(u32, i32, String), u32>,
        members_by_id: std::collections::HashMap<u32, (u32, i32, String)>,
        force_type_error: Option<i32>,
    }

    impl Default for HostMockState {
        fn default() -> Self {
            Self {
                game_thread: true,
                epoch: 11,
                next_type_id: 1,
                next_member_id: 100,
                types_by_path: std::collections::HashMap::new(),
                types_by_id: std::collections::HashMap::new(),
                members: std::collections::HashMap::new(),
                members_by_id: std::collections::HashMap::new(),
                force_type_error: None,
            }
        }
    }

    thread_local! {
        static HOST_MOCK: RefCell<HostMockState> = RefCell::new(HostMockState::default());
    }

    fn host_name(pointer: *const c_char) -> Option<String> {
        c_str(pointer).map(|name| name.to_ascii_lowercase())
    }

    fn known_member_kind(name_lower: &str) -> Option<i32> {
        match name_lower {
            "health" => Some(HOST_MEMBER_KIND_PROPERTY),
            "heal" => Some(HOST_MEMBER_KIND_FUNCTION),
            "count" => Some(HOST_MEMBER_KIND_FIELD),
            _ => None,
        }
    }

    unsafe extern "C" fn host_get_epoch() -> u64 {
        HOST_MOCK.with(|mock| {
            let mock = mock.borrow();
            if mock.game_thread {
                mock.epoch
            } else {
                0
            }
        })
    }

    unsafe extern "C" fn host_resolve_type(
        path: *const c_char,
        kind_hint: i32,
        out_type_id: *mut u32,
        out_epoch: *mut u64,
        out_kind: *mut i32,
        out_code: *mut i32,
    ) -> bool {
        if out_type_id.is_null() || out_epoch.is_null() || out_kind.is_null() || out_code.is_null()
        {
            return false;
        }
        // SAFETY: All output pointers were checked above.
        unsafe {
            *out_type_id = 0;
            *out_epoch = 0;
            *out_kind = -1;
            *out_code = HOST_HANDLE_INVALID_ARGUMENT;
        }
        let Some(path) = host_name(path) else {
            return false;
        };
        let mut mock = HOST_MOCK.with(|mock| mock.borrow().clone());
        if !mock.game_thread {
            // SAFETY: out_code is non-null and writable.
            unsafe { *out_code = HOST_HANDLE_NOT_GAME_THREAD };
            HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
            return false;
        }
        if let Some(code) = mock.force_type_error.take() {
            // SAFETY: out_code is non-null and writable.
            unsafe { *out_code = code };
            HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
            return false;
        }
        let (type_id, kind) =
            if let Some((id, existing_kind)) = mock.types_by_path.get(&path).copied() {
                if kind_hint >= 0 && kind_hint != existing_kind {
                    // SAFETY: out_code is non-null and writable.
                    unsafe { *out_code = HOST_HANDLE_KIND_MISMATCH };
                    HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
                    return false;
                }
                (id, existing_kind)
            } else {
                let id = mock.next_type_id;
                mock.next_type_id += 1;
                let kind = if kind_hint >= 0 {
                    kind_hint
                } else {
                    0
                };
                mock.types_by_path.insert(path.clone(), (id, kind));
                mock.types_by_id.insert(id, (path.clone(), kind));
                (id, kind)
            };
        let epoch = mock.epoch;
        // SAFETY: All output pointers were checked above and remain writable.
        unsafe {
            *out_type_id = type_id;
            *out_epoch = epoch;
            *out_kind = kind;
            *out_code = HOST_HANDLE_OK;
        }
        HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
        true
    }

    unsafe extern "C" fn host_resolve_member(
        type_id: u32,
        epoch: u64,
        name: *const c_char,
        member_kind: i32,
        out_member_id: *mut u32,
        out_epoch: *mut u64,
        out_code: *mut i32,
    ) -> bool {
        if out_member_id.is_null() || out_epoch.is_null() || out_code.is_null() {
            return false;
        }
        // SAFETY: All output pointers were checked above.
        unsafe {
            *out_member_id = 0;
            *out_epoch = 0;
            *out_code = HOST_HANDLE_INVALID_ARGUMENT;
        }
        let Some(name) = host_name(name) else {
            return false;
        };
        let mut mock = HOST_MOCK.with(|mock| mock.borrow().clone());
        if !mock.game_thread {
            // SAFETY: out_code is non-null and writable.
            unsafe { *out_code = HOST_HANDLE_NOT_GAME_THREAD };
            HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
            return false;
        }
        if !mock.types_by_id.contains_key(&type_id) {
            // SAFETY: out_code is non-null and writable.
            unsafe { *out_code = HOST_HANDLE_MISSING_HANDLE };
            HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
            return false;
        }
        if epoch != mock.epoch {
            // SAFETY: out_code is non-null and writable.
            unsafe { *out_code = HOST_HANDLE_STALE_EPOCH };
            HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
            return false;
        }
        let Some(actual_kind) = known_member_kind(&name) else {
            // SAFETY: out_code is non-null and writable.
            unsafe { *out_code = HOST_HANDLE_NOT_FOUND };
            HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
            return false;
        };
        if actual_kind != member_kind {
            // SAFETY: out_code is non-null and writable.
            unsafe { *out_code = HOST_HANDLE_KIND_MISMATCH };
            HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
            return false;
        }
        let key = (type_id, member_kind, name);
        let member_id = if let Some(existing) = mock.members.get(&key).copied() {
            existing
        } else {
            let id = mock.next_member_id;
            mock.next_member_id += 1;
            mock.members.insert(key.clone(), id);
            mock.members_by_id.insert(id, key);
            id
        };
        let out_epoch_value = mock.epoch;
        // SAFETY: All output pointers were checked above and remain writable.
        unsafe {
            *out_member_id = member_id;
            *out_epoch = out_epoch_value;
            *out_code = HOST_HANDLE_OK;
        }
        HOST_MOCK.with(|slot| *slot.borrow_mut() = mock);
        true
    }

    unsafe extern "C" fn host_validate_type(type_id: u32, epoch: u64) -> i32 {
        if type_id == 0 || epoch == 0 {
            return HOST_HANDLE_INVALID_ARGUMENT;
        }
        HOST_MOCK.with(|mock| {
            let mock = mock.borrow();
            if !mock.game_thread {
                return HOST_HANDLE_NOT_GAME_THREAD;
            }
            if !mock.types_by_id.contains_key(&type_id) {
                return HOST_HANDLE_MISSING_HANDLE;
            }
            if epoch != mock.epoch {
                return HOST_HANDLE_STALE_EPOCH;
            }
            HOST_HANDLE_OK
        })
    }

    unsafe extern "C" fn host_validate_member(type_id: u32, member_id: u32, epoch: u64) -> i32 {
        if type_id == 0 || member_id == 0 || epoch == 0 {
            return HOST_HANDLE_INVALID_ARGUMENT;
        }
        HOST_MOCK.with(|mock| {
            let mock = mock.borrow();
            if !mock.game_thread {
                return HOST_HANDLE_NOT_GAME_THREAD;
            }
            if !mock.types_by_id.contains_key(&type_id) {
                return HOST_HANDLE_MISSING_HANDLE;
            }
            let Some((owner_type, _, _)) = mock.members_by_id.get(&member_id) else {
                return HOST_HANDLE_MISSING_HANDLE;
            };
            if *owner_type != type_id {
                return HOST_HANDLE_MISSING_HANDLE;
            }
            if epoch != mock.epoch {
                return HOST_HANDLE_STALE_EPOCH;
            }
            HOST_HANDLE_OK
        })
    }

    static HOST_HANDLE_BINDS: crate::binds::HandleBindings = crate::binds::HandleBindings {
        get_epoch: host_get_epoch,
        resolve_type: host_resolve_type,
        resolve_member: host_resolve_member,
        validate_type: host_validate_type,
        validate_member: host_validate_member,
    };

    fn with_host_mock<T>(state: HostMockState, test: impl FnOnce() -> T) -> T {
        HOST_MOCK.with(|mock| *mock.borrow_mut() = state);
        with_mock(MockState::default(), || {
            crate::binds::bridge_test_support::with_handle_bindings(&HOST_HANDLE_BINDS, test)
        })
    }

    fn host_mock_update(update: impl FnOnce(&mut HostMockState)) {
        HOST_MOCK.with(|mock| update(&mut mock.borrow_mut()));
    }

    fn host_unload_all() {
        host_mock_update(|mock| {
            mock.types_by_path.clear();
            mock.types_by_id.clear();
            mock.members.clear();
            mock.members_by_id.clear();
            mock.epoch += 1;
        });
    }

    #[test]
    fn class_resolution_failure_does_not_register_host_type() {
        with_host_mock(HostMockState::default(), || {
            let error = ClassHandle::resolve("/Script/Other.Actor").unwrap_err();
            assert_eq!(error.code(), ScriptErrorCode::NotFound);
            let types = HOST_MOCK.with(|mock| mock.borrow().types_by_path.len());
            assert_eq!(types, 0);
        });
    }

    #[test]
    fn host_epoch_binding_is_preferred_over_legacy_generation() {
        let legacy = with_mock(MockState::default(), ReflectionEpoch::current);
        assert_eq!(legacy, Some(ReflectionEpoch::new(7)));

        with_host_mock(HostMockState::default(), || {
            assert_eq!(ReflectionEpoch::current(), Some(ReflectionEpoch::new(11)));
            let class = ClassHandle::resolve("/Script/Example.Actor").expect("class");
            assert_eq!(class.epoch(), ReflectionEpoch::new(11));
            assert_eq!(class.type_id().raw(), 1);
            assert_eq!(class.host_type_id, Some(1));
            class.ensure_epoch().expect("current handle");
        });
    }

    #[test]
    fn host_handles_store_assigned_ids_and_validate() {
        with_host_mock(HostMockState::default(), || {
            let class = ClassHandle::resolve("/Script/Example.Actor").expect("class");
            let function =
                FunctionHandle::resolve("/Script/Example.Actor", "Heal").expect("function");
            let property = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                .expect("property");
            let path = PropertyPathHandle::<crate::RsArray<i32>>::resolve(
                "/Script/Example.Actor",
                "Health",
            )
            .expect("path property");
            let delegate = DelegatePropertyHandle::resolve("/Script/Example.Actor", "Health")
                .expect("delegate property");
            let field = StructFieldHandle::<i32>::resolve("/Script/Test.FStats", "Count")
                .expect("struct field");

            assert_eq!(class.type_id().raw(), 1);
            assert_eq!(function.type_id(), class.type_id());
            assert_eq!(property.type_id(), class.type_id());
            assert_eq!(path.type_id(), class.type_id());
            assert_eq!(delegate.epoch(), ReflectionEpoch::new(11));
            assert_eq!(field.epoch(), ReflectionEpoch::new(11));
            assert_eq!(field.host_type_id, Some(2));
            assert_eq!(field.host_member_id, Some(102));
            assert_eq!(function.host_member_id, Some(100));
            assert_eq!(property.host_member_id, Some(101));

            class.ensure_epoch().expect("class epoch");
            function.ensure_epoch().expect("function epoch");
            property.ensure_epoch().expect("property epoch");
            path.ensure_epoch().expect("path epoch");
            delegate.ensure_epoch().expect("delegate epoch");
            field.ensure_epoch().expect("field epoch");
            assert_eq!(function.function_name(), "Heal");
            assert_eq!(property.property_name(), "Health");
            assert_eq!(path.path().name(), "Health");
            assert_eq!(field.field_name(), "Count");
        });
    }

    #[test]
    fn host_epoch_bump_invalidates_old_handles_and_next_resolve_uses_current_epoch() {
        with_host_mock(HostMockState::default(), || {
            let class = ClassHandle::resolve("/Script/Example.Actor").expect("class");
            let function =
                FunctionHandle::resolve("/Script/Example.Actor", "Heal").expect("function");
            let property = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                .expect("property");
            let field =
                StructFieldHandle::<i32>::resolve("/Script/Test.FStats", "Count").expect("field");

            host_mock_update(|mock| mock.epoch += 1);
            assert_eq!(ReflectionEpoch::current(), Some(ReflectionEpoch::new(12)));
            for error in [
                class.ensure_epoch().unwrap_err(),
                function.ensure_epoch().unwrap_err(),
                property.ensure_epoch().unwrap_err(),
                field.ensure_epoch().unwrap_err(),
            ] {
                assert_eq!(error.code(), ScriptErrorCode::Rejected);
                let context = error.context().expect("stale context");
                assert_eq!(context.message, "reflection epoch changed");
                assert!(context.expected.is_some());
                assert_eq!(context.actual.as_deref(), Some("12"));
            }

            let renewed = ClassHandle::resolve("/Script/Example.Actor").expect("re-resolve");
            assert_eq!(renewed.epoch(), ReflectionEpoch::new(12));
            assert_eq!(renewed.type_id(), class.type_id());
            renewed.ensure_epoch().expect("renewed epoch");
        });
    }

    #[test]
    fn host_module_unload_removes_handles_and_reregistration_allocates_new_type_id() {
        with_host_mock(HostMockState::default(), || {
            let class = ClassHandle::resolve("/Script/Example.Actor").expect("class");
            let property = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                .expect("property");
            let old_type_id = class.type_id();
            let old_epoch = class.epoch();

            host_unload_all();
            let class_error = class.ensure_epoch().unwrap_err();
            assert_eq!(class_error.code(), ScriptErrorCode::NotFound);
            assert_eq!(
                class_error.context().map(|context| context.message.as_str()),
                Some("handle missing from host registry")
            );
            let property_error = property.ensure_epoch().unwrap_err();
            assert_eq!(property_error.code(), ScriptErrorCode::MissingMember);
            assert_eq!(
                property_error.context().map(|context| context.message.as_str()),
                Some("handle missing from host registry")
            );

            let reregistered = ClassHandle::resolve("/Script/Example.Actor").expect("re-register");
            assert_eq!(reregistered.epoch(), ReflectionEpoch::new(old_epoch.raw() + 1));
            assert_ne!(reregistered.type_id(), old_type_id);
            assert!(reregistered.type_id().raw() > old_type_id.raw());
            reregistered.ensure_epoch().expect("re-registered epoch");
        });
    }

    #[test]
    fn host_member_errors_distinguish_missing_kind_mismatch_and_duplicate_conflict() {
        with_host_mock(HostMockState::default(), || {
            let missing =
                PropertyHandle::<i32>::resolve("/Script/Example.Actor", "MissingProp").unwrap_err();
            assert_eq!(missing.code(), ScriptErrorCode::MissingMember);
            let context = missing.context().expect("missing context");
            assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
            assert_eq!(context.member.as_deref(), Some("MissingProp"));
            assert_eq!(context.message, "host reflection object not found");

            let mismatch = FunctionHandle::resolve("/Script/Example.Actor", "Health").unwrap_err();
            assert_eq!(mismatch.code(), ScriptErrorCode::TypeMismatch);
            let context = mismatch.context().expect("kind mismatch context");
            assert_eq!(context.expected.as_deref(), Some("function"));
            assert_eq!(context.actual.as_deref(), Some("different host kind"));

            let type_mismatch =
                StructFieldHandle::<i32>::resolve("/Script/Example.Actor", "Count").unwrap_err();
            assert_eq!(type_mismatch.code(), ScriptErrorCode::TypeMismatch);
            let context = type_mismatch.context().expect("type kind mismatch context");
            assert_eq!(context.expected.as_deref(), Some("struct"));
            assert_eq!(context.actual.as_deref(), Some("different host kind"));

            host_mock_update(|mock| mock.force_type_error = Some(HOST_HANDLE_DUPLICATE_CONFLICT));
            let conflict =
                ClassHandle::resolve("/Script/Example.Actor").expect_err("duplicate conflict");
            assert_eq!(conflict.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                conflict.context().map(|context| context.message.as_str()),
                Some("duplicate handle registration conflict")
            );
        });
    }

    #[test]
    fn host_path_absent_keeps_legacy_reflection_fallback() {
        with_mock(MockState::default(), || {
            let class = ClassHandle::resolve("/Script/Example.Actor").expect("legacy class");
            assert_eq!(class.host_type_id, None);
            assert_eq!(class.epoch(), ReflectionEpoch::new(7));
            let property = PropertyHandle::<i32>::resolve("/Script/Example.Actor", "Health")
                .expect("legacy property");
            assert_eq!(property.host_member_id, None);
            assert_eq!(ReflectionEpoch::current(), Some(ReflectionEpoch::new(7)));
        });
    }
}
