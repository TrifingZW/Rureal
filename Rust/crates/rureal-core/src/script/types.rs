//! 脚本边界的静态类型契约。
//!
//! 核心边界 trait（[`ScriptType`]、[`ScriptFfi`]、[`ScriptArg`]、[`ScriptReturn`]）通过私有
//! `sealed` 模块封闭，只由核心库与生成代码实现；值转换 trait（[`ToScript`]、[`FromScript`]）
//! 保持开放，允许在核心或生成代码中按类型实现。
//!
//! 生成代码通过 [`sealed::ShapeProvider`] 提供 `const SHAPE`，[`ScriptType::shape`] 返回由
//! 常量提升得到的 `&'static ScriptShape`，因此静态形状不持有 `String` 也不产生堆分配；只有
//! IR 与动态边界负责拥有字符串描述。
//!
//! 槽位格式是类型契约内部显式定义的字节布局，不模拟 Unreal 容器的内存布局；跨 DLL 边界时
//! 应转换为 `rureal-sys` 的 `#[repr(C)]` 结构，上述 trait 本身不跨越 DLL 边界。

use core::ffi::{c_char, c_void};
use core::marker::PhantomData;
use core::ptr::{self, NonNull};
use std::alloc::{Layout, alloc_zeroed, dealloc};

use rureal_sys as sys;

use crate::error::{RurealResult, ScriptError, ScriptErrorCode, ScriptResult};

mod sealed {
    use super::ScriptShape;

    /// 核心边界 trait 的封闭标记，外部 crate 无法命名或实现。
    pub trait Sealed {}

    /// 为 [`super::ScriptType`] 提供零分配静态形状常量。
    pub trait ShapeProvider {
        /// 该类型的静态形状；通过常量提升以 `&'static ScriptShape` 暴露。
        const SHAPE: ScriptShape;
    }
}

/// 供 `rureal-codegen` 生成类型实现封闭契约的隐藏路径。
///
/// 该模块不是面向用户的扩展点；生成代码通过它实现 [`ScriptType`]/[`ScriptFfi`]
/// 所需的密封标记与形状常量，普通类型应使用生成代码或核心类型。
#[doc(hidden)]
pub mod __generated {
    pub use super::sealed::{Sealed, ShapeProvider};
}

/// 以常量形式取得实现 [`ScriptType`] 类型的静态形状引用。
#[doc(hidden)]
pub const fn shape_of<T: sealed::ShapeProvider>() -> &'static ScriptShape {
    &T::SHAPE
}

/// 生成代码与用户宏共享的开放反射类型元数据。
///
/// 与封闭的 [`ScriptType`] 不同，该 trait 允许 `rureal-codegen` 生成的引擎类型和
/// `#[ustruct]`/`#[uenum]`/`#[uclass]` 等用户宏类型提供规范反射身份。宏在展开阶段
/// 不解析跨项类型，而是让生成的常量静态描述符使用 [`Self::KIND`] 与
/// [`Self::PATH_PTR`]，因此未映射的类型会在编译期以明确的 trait 约束错误失败。
///
/// [`Self::PATH_PTR`] 必须指向与 [`Self::PATH`] 内容相同且以 NUL 结尾的静态字节；
/// 使用 `c"/Script/Module.Type"` 字面量或 `concat!` 构造的字符串即可满足该契约。
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a reflected script type",
    label = "`{Self}` has no reflected script type metadata",
    note = "annotate structs with `#[ustruct]`, enums with `#[uenum]` or classes with `#[uclass]`, or implement `rureal::core::script::types::ScriptTypeMeta` for `{Self}`",
    note = "generated engine types receive this implementation from `rureal-codegen`"
)]
pub trait ScriptTypeMeta: 'static {
    /// 该类型的 `rureal_sys::SCRIPT_TYPE_*` 线格式种类。
    const KIND: u32;

    /// 规范反射路径，例如 `/Script/Module.Type`。
    const PATH: &'static str;

    /// 静态描述符使用的 NUL 结尾路径指针。
    const PATH_PTR: *const c_char;
}

macro_rules! impl_core_script_type_meta {
    ($ty:ty, $kind:expr, $path:literal) => {
        impl ScriptTypeMeta for $ty {
            const KIND: u32 = $kind;
            const PATH: &'static str = $path;
            const PATH_PTR: *const c_char = concat!($path, "\0").as_ptr() as *const c_char;
        }
    };
}

/// `#[uclass]` 未显式指定基类时的默认基类路径指针。
pub const DEFAULT_ACTOR_PATH_PTR: *const c_char = c"/Script/Engine.Actor".as_ptr();

/// 未指定具体类型的对象/接口引用元数据。
pub struct UntypedObject;

impl_core_script_type_meta!(UntypedObject, sys::SCRIPT_TYPE_OBJECT, "/Script/CoreUObject.Object");

impl_core_script_type_meta!(
    crate::script::asset_path::FTopLevelAssetPath,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.TopLevelAssetPath"
);
impl_core_script_type_meta!(
    crate::script::gameplay_tag::GameplayTag,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/GameplayTags.GameplayTag"
);
impl_core_script_type_meta!(
    crate::script::gameplay_tag_container::GameplayTagContainer,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/GameplayTags.GameplayTagContainer"
);
impl_core_script_type_meta!(
    crate::script::guid::FGuid,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.Guid"
);
impl_core_script_type_meta!(
    crate::script::input_event::FInputEvent,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/SlateCore.InputEvent"
);
impl_core_script_type_meta!(
    crate::script::input_event::FKeyEvent,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/SlateCore.KeyEvent"
);
impl_core_script_type_meta!(
    crate::script::input_event::FMargin,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/SlateCore.Margin"
);
impl_core_script_type_meta!(
    crate::script::instanced_struct::FInstancedStruct,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.InstancedStruct"
);
impl_core_script_type_meta!(
    crate::script::int_vector::FIntPoint,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.IntPoint"
);
impl_core_script_type_meta!(
    crate::script::int_vector::FIntVector,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.IntVector"
);
impl_core_script_type_meta!(
    crate::script::key::FKey,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/InputCore.Key"
);
impl_core_script_type_meta!(
    crate::script::matrix::FMatrix,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.Matrix"
);
impl_core_script_type_meta!(
    crate::script::matrix::FMatrix44f,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.Matrix44f"
);
impl_core_script_type_meta!(
    crate::script::primary_asset::FPrimaryAssetId,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.PrimaryAssetId"
);
impl_core_script_type_meta!(
    crate::script::primary_asset::FPrimaryAssetType,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.PrimaryAssetType"
);
impl_core_script_type_meta!(
    crate::script::random_stream::FRandomStream,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.RandomStream"
);
impl_core_script_type_meta!(
    crate::script::soft_object_path::FSoftObjectPath,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.SoftObjectPath"
);
impl_core_script_type_meta!(
    crate::script::vector4::FVector2f,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.Vector2f"
);
impl_core_script_type_meta!(
    crate::script::vector4::FVector3f,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.Vector3f"
);
impl_core_script_type_meta!(
    crate::script::vector4::FVector4f,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.Vector4f"
);
impl_core_script_type_meta!(
    crate::script::vector4::FVector4,
    sys::SCRIPT_TYPE_STRUCT,
    "/Script/CoreUObject.Vector4"
);
impl_core_script_type_meta!(
    crate::EEndPlayReason,
    sys::SCRIPT_TYPE_ENUM,
    "/Script/Engine.EEndPlayReason"
);
impl_core_script_type_meta!(
    crate::EInputEvent,
    sys::SCRIPT_TYPE_ENUM,
    "/Script/Engine.EInputEvent"
);
impl_core_script_type_meta!(
    crate::ETriggerEvent,
    sys::SCRIPT_TYPE_ENUM,
    "/Script/EnhancedInput.ETriggerEvent"
);

/// 生成宏用于在枚举与结构体编解码之间做编译期选择的轻量标记。
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ScriptParamMarker<T>(PhantomData<fn() -> T>);

impl<T> ScriptParamMarker<T> {
    /// 创建选择器标记。
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T> Default for ScriptParamMarker<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// 属性同步标记；优先使用 `StructSync`，否则回退到 `RurealValue`。
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ScriptPropertyMarker<T>(PhantomData<fn() -> T>);

impl<T> ScriptPropertyMarker<T> {
    /// 创建属性同步选择器。
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T> Default for ScriptPropertyMarker<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// 通过 `StructSync` 读写脚本属性。
#[doc(hidden)]
pub trait ScriptStructSyncProperty<T> {
    fn __rureal_read_property(
        self,
        target: &mut T,
        object_id: u64,
        name: &str,
        checked: bool,
    ) -> bool;
    fn __rureal_write_property(self, value: &T, object_id: u64, name: &str, checked: bool) -> bool;
}

impl<T: crate::script::StructSync> ScriptStructSyncProperty<T> for &ScriptPropertyMarker<T> {
    fn __rureal_read_property(
        self,
        target: &mut T,
        object_id: u64,
        name: &str,
        checked: bool,
    ) -> bool {
        if checked {
            target.try_sync_from_host(object_id, name)
        } else {
            target.sync_from_host(object_id, name);
            true
        }
    }

    fn __rureal_write_property(self, value: &T, object_id: u64, name: &str, checked: bool) -> bool {
        if checked {
            value.try_sync_to_host(object_id, name)
        } else {
            value.sync_to_host(object_id, name);
            true
        }
    }
}

/// 通过 `RurealValue` 路径读写脚本属性。
#[doc(hidden)]
pub trait ScriptValueProperty<T> {
    fn __rureal_read_property(
        self,
        target: &mut T,
        object_id: u64,
        name: &str,
        checked: bool,
    ) -> bool;
    fn __rureal_write_property(self, value: &T, object_id: u64, name: &str, checked: bool) -> bool;
}

impl<T: crate::script::value::RurealValue> ScriptValueProperty<T> for ScriptPropertyMarker<T> {
    fn __rureal_read_property(
        self,
        target: &mut T,
        object_id: u64,
        name: &str,
        checked: bool,
    ) -> bool {
        if checked {
            match crate::script::dynamic::try_read_property::<T>(object_id, name) {
                Some(value) => {
                    *target = value;
                    true
                }
                None => false,
            }
        } else {
            *target = crate::script::dynamic::read_property::<T>(object_id, name);
            true
        }
    }

    fn __rureal_write_property(self, value: &T, object_id: u64, name: &str, checked: bool) -> bool {
        if checked {
            crate::script::dynamic::try_write_property::<T>(object_id, name, value)
        } else {
            crate::script::dynamic::write_property::<T>(object_id, name, value);
            true
        }
    }
}

/// 枚举类型的函数参数编解码。
///
/// 宏通过 `&ScriptParamMarker<T>` 上的方法解析选择该实现；结构体实现位于
/// [`ScriptStructParamCodec`]，接收者为 `ScriptParamMarker<T>`，因此在类型只满足
/// 一个约束时自动选择对应分支。
#[doc(hidden)]
pub trait ScriptEnumParamCodec<T> {
    unsafe fn __rureal_read_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> Option<T>;
    unsafe fn __rureal_write_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
        value: &T,
    ) -> bool;
    unsafe fn __rureal_write_return(
        self,
        context: *const sys::RsScriptCallContext,
        value: T,
    ) -> bool;
    unsafe fn __rureal_read_optional(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Option<T>>;
    unsafe fn __rureal_write_optional_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
        value: &Option<T>,
    ) -> bool;
    unsafe fn __rureal_write_optional_return(
        self,
        context: *const sys::RsScriptCallContext,
        value: &Option<T>,
    ) -> bool;
}

impl<T: crate::script::value::ScriptEnum + ScriptTypeMeta> ScriptEnumParamCodec<T>
    for &ScriptParamMarker<T>
{
    unsafe fn __rureal_read_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> Option<T> {
        // SAFETY: 调用方保证 frame 存活且参数槽与描述符一致。
        let raw = unsafe { crate::script::param::read_enum_discriminant(context, index) }?;
        <T as crate::script::value::ScriptEnum>::from_i64(raw)
    }

    unsafe fn __rureal_write_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
        value: &T,
    ) -> bool {
        // SAFETY: 调用方保证 frame 存活且参数槽可写。
        unsafe {
            crate::script::param::write_param_enum(
                context,
                index,
                <T as crate::script::value::ScriptEnum>::as_i64(value),
            )
        }
    }

    unsafe fn __rureal_write_return(
        self,
        context: *const sys::RsScriptCallContext,
        value: T,
    ) -> bool {
        // SAFETY: 调用方保证返回槽属于当前调用。
        unsafe {
            crate::script::param::write_return_enum(
                context,
                <T as crate::script::value::ScriptEnum>::as_i64(&value),
            )
        }
    }

    unsafe fn __rureal_read_optional(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Option<T>> {
        // SAFETY: 调用方保证 frame 存活且参数槽与描述符一致。
        unsafe { crate::script::param::read_optional_enum::<T>(context, index) }
    }

    unsafe fn __rureal_write_optional_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
        value: &Option<T>,
    ) -> bool {
        // SAFETY: 调用方保证 frame 存活且参数槽可写。
        unsafe {
            match value {
                Some(value) => crate::script::param::write_param_optional_number(
                    context,
                    index,
                    <T as ScriptTypeMeta>::KIND,
                    <T as crate::script::value::ScriptEnum>::as_i64(value) as f64,
                ),
                None => crate::script::param::write_param_optional_none(context, index),
            }
        }
    }

    unsafe fn __rureal_write_optional_return(
        self,
        context: *const sys::RsScriptCallContext,
        value: &Option<T>,
    ) -> bool {
        // SAFETY: 调用方保证返回槽属于当前调用。
        unsafe {
            match value {
                Some(value) => crate::script::param::write_return_optional_number(
                    context,
                    <T as ScriptTypeMeta>::KIND,
                    <T as crate::script::value::ScriptEnum>::as_i64(value) as f64,
                ),
                None => crate::script::param::clear_return_optional(context),
            }
        }
    }
}

/// 结构体类型的函数参数编解码。
#[doc(hidden)]
pub trait ScriptStructParamCodec<T> {
    unsafe fn __rureal_read_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> Option<T>;
    unsafe fn __rureal_write_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
        value: &T,
    ) -> bool;
    unsafe fn __rureal_write_return(
        self,
        context: *const sys::RsScriptCallContext,
        value: T,
    ) -> bool;
    unsafe fn __rureal_read_optional(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Option<T>>;
    unsafe fn __rureal_write_optional_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
        value: &Option<T>,
    ) -> bool;
    unsafe fn __rureal_write_optional_return(
        self,
        context: *const sys::RsScriptCallContext,
        value: &Option<T>,
    ) -> bool;
}

impl<T: crate::script::structure::ScriptStructBlittable> ScriptStructParamCodec<T>
    for ScriptParamMarker<T>
{
    unsafe fn __rureal_read_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> Option<T> {
        // SAFETY: 调用方保证 frame 存活且参数槽与描述符一致。
        unsafe { crate::script::param::read_value::<T>(context, index) }
    }

    unsafe fn __rureal_write_param(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
        value: &T,
    ) -> bool {
        // SAFETY: 调用方保证 frame 存活且参数槽可写。
        unsafe { crate::script::param::write_param_value::<T>(context, index, *value) }
    }

    unsafe fn __rureal_write_return(
        self,
        context: *const sys::RsScriptCallContext,
        value: T,
    ) -> bool {
        // SAFETY: 调用方保证返回槽属于当前调用。
        unsafe { crate::script::param::write_return_value::<T>(context, value) }
    }

    unsafe fn __rureal_read_optional(
        self,
        context: *const sys::RsScriptCallContext,
        index: usize,
    ) -> RurealResult<Option<T>> {
        // SAFETY: 调用方保证 frame 存活且参数槽与描述符一致。
        let set = unsafe { crate::script::param::is_param_optional_set_checked(context, index) }?;
        if !set {
            return Ok(None);
        }
        // SAFETY: Optional 已设置且槽位与描述符一致。
        Ok(unsafe { crate::script::param::read_value::<T>(context, index) })
    }

    unsafe fn __rureal_write_optional_param(
        self,
        _context: *const sys::RsScriptCallContext,
        _index: usize,
        _value: &Option<T>,
    ) -> bool {
        false
    }

    unsafe fn __rureal_write_optional_return(
        self,
        _context: *const sys::RsScriptCallContext,
        _value: &Option<T>,
    ) -> bool {
        false
    }
}

/// 标量种类与字节宽度。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScalarKind {
    /// 布尔值，槽位占 1 字节。
    Bool,
    /// 有符号 8 位整数。
    Int8,
    /// 有符号 16 位整数。
    Int16,
    /// 有符号 32 位整数。
    Int32,
    /// 有符号 64 位整数。
    Int64,
    /// 无符号 8 位整数。
    Uint8,
    /// 无符号 16 位整数。
    Uint16,
    /// 无符号 32 位整数。
    Uint32,
    /// 无符号 64 位整数。
    Uint64,
    /// 32 位浮点数。
    Float,
    /// 64 位浮点数。
    Double,
}

impl ScalarKind {
    /// 槽位编码字节数。
    pub const fn size(self) -> usize {
        match self {
            Self::Bool | Self::Int8 | Self::Uint8 => 1,
            Self::Int16 | Self::Uint16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float => 4,
            Self::Int64 | Self::Uint64 | Self::Double => 8,
        }
    }

    /// 槽位对齐要求。
    pub const fn align(self) -> usize {
        self.size()
    }

    /// 是否为整数（不含布尔值）。
    pub const fn is_integer(self) -> bool {
        matches!(
            self,
            Self::Int8
                | Self::Int16
                | Self::Int32
                | Self::Int64
                | Self::Uint8
                | Self::Uint16
                | Self::Uint32
                | Self::Uint64
        )
    }

    /// 是否为浮点数。
    pub const fn is_float(self) -> bool {
        matches!(self, Self::Float | Self::Double)
    }

    /// 稳定的诊断名称。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bool => "Bool",
            Self::Int8 => "Int8",
            Self::Int16 => "Int16",
            Self::Int32 => "Int32",
            Self::Int64 => "Int64",
            Self::Uint8 => "Uint8",
            Self::Uint16 => "Uint16",
            Self::Uint32 => "Uint32",
            Self::Uint64 => "Uint64",
            Self::Float => "Float",
            Self::Double => "Double",
        }
    }
}

/// 字符串在引擎侧的逻辑编码类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StringEncoding {
    /// `FString` 槽位（宿主原生字符串布局）。
    FString,
    /// 普通 UTF-8 字符串。
    Utf8,
    /// `FName` 语义的字符串。
    Name,
    /// `FText` 语义的字符串。
    Text,
    /// 资源路径字符串。
    Path,
}

/// 对象引用的种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectRefKind {
    /// 强引用对象实例。
    Object,
    /// 类引用（`TSubclassOf` 语义）。
    Class,
    /// 接口引用。
    Interface,
    /// 弱引用对象。
    Weak,
    /// 延迟加载引用。
    Lazy,
    /// 软对象引用。
    SoftObject,
    /// 软类引用。
    SoftClass,
}

/// 委托类型种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DelegateKind {
    /// 单播委托。
    Single,
    /// 多播委托。
    Multicast,
    /// 稀疏委托。
    Sparse,
}

/// 容器类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContainerKind {
    /// 动态数组。
    Array,
    /// 集合。
    Set,
    /// 映射。
    Map,
}

/// 生成调用计划的单个参数描述。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypedParamPlan {
    /// 反射参数名称。
    pub name: &'static str,
    /// 生成器方向码：0 输入、1 纯输出、2 引用、3 只读引用。
    pub direction: u8,
    /// 参数静态形状。
    pub shape: &'static ScriptShape,
}

/// 生成函数的静态类型调用计划。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypedCallPlan {
    /// 规范类路径。
    pub class_path: &'static str,
    /// 函数名称。
    pub function_name: &'static str,
    /// 具名参数计划（不含返回槽）。
    pub params: &'static [TypedParamPlan],
    /// 返回值形状；无返回值时为 `None`。
    pub output: Option<&'static ScriptShape>,
}

impl TypedCallPlan {
    /// 校验计划中的方向码与形状均可表示。
    pub fn validate(&self) -> ScriptResult<()> {
        for param in self.params {
            if !matches!(
                param.direction,
                sys::PARAM_DIRECTION_IN
                    | sys::PARAM_DIRECTION_OUT
                    | sys::PARAM_DIRECTION_INOUT
                    | sys::PARAM_DIRECTION_CONST_REF
            ) {
                return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                    .with_context(format!(
                        "call plan for {}::{} has an invalid direction code for parameter '{}'",
                        self.class_path, self.function_name, param.name
                    ))
                    .with_target(self.class_path, param.name));
            }
            if !shape_is_supported(param.shape) {
                return Err(ScriptError::new(ScriptErrorCode::ConversionFailed)
                    .with_context(format!(
                        "call plan for {}::{} has an unsupported shape for parameter '{}'",
                        self.class_path, self.function_name, param.name
                    ))
                    .with_target(self.class_path, param.name));
            }
        }
        if let Some(output) = self.output
            && !shape_is_supported(output)
        {
            return Err(ScriptError::new(ScriptErrorCode::ConversionFailed)
                .with_context(format!(
                    "call plan for {}::{} has an unsupported return shape",
                    self.class_path, self.function_name
                ))
                .with_target(self.class_path, self.function_name));
        }
        Ok(())
    }

    /// 校验计划与生成函数及其布局元数据一致。
    pub fn validate_for(&self, class_path: &str, function_name: &str) -> ScriptResult<()> {
        if self.class_path != class_path || self.function_name != function_name {
            return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
                .with_context(format!(
                    "call plan target {}::{} does not match requested {}::{}",
                    self.class_path, self.function_name, class_path, function_name
                ))
                .with_target(class_path, function_name));
        }
        self.validate()
    }
}

/// 形状是否可在脚本边界表示；递归检查容器与可选值子形状。
pub const fn shape_is_supported(shape: &ScriptShape) -> bool {
    match shape {
        ScriptShape::Unsupported {
            ..
        } => false,
        ScriptShape::Struct {
            path,
            mirrorable,
            ..
        } => *mirrorable && path.len() != 0,
        ScriptShape::Enum {
            path,
            ..
        } => path.len() != 0,
        ScriptShape::Interface {
            path,
        } => path.len() != 0,
        ScriptShape::Array(inner) | ScriptShape::Set(inner) | ScriptShape::Optional(inner) => {
            shape_is_supported(inner)
        }
        ScriptShape::Map {
            key,
            value,
        } => shape_is_supported(key) && shape_is_supported(value),
        ScriptShape::Tuple2(first, second) => {
            shape_is_supported(first) && shape_is_supported(second)
        }
        _ => true,
    }
}

/// 属性、参数或返回值的静态形状描述。
///
/// 形状只引用 `&'static str` 与嵌套静态形状，不持有堆分配；由生成代码或常量构造。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScriptShape {
    /// 标量值。
    Scalar(ScalarKind),
    /// 字符串值。
    String(StringEncoding),
    /// 对象引用。
    Object {
        /// 约束的类路径，未约束时为 `None`。
        class: Option<&'static str>,
        /// 引用种类。
        reference: ObjectRefKind,
    },
    /// 结构体布局。
    Struct {
        /// 规范反射路径。
        path: &'static str,
        /// 结构体字节大小，未知时为 `None`。
        size: Option<usize>,
        /// 结构体对齐，未知时为 `None`。
        align: Option<usize>,
        /// 是否可安全按字节镜像。
        mirrorable: bool,
    },
    /// 枚举类型。
    Enum {
        /// 规范反射路径。
        path: &'static str,
        /// 底层整数类型。
        underlying: ScalarKind,
        /// 是否为位标志（bitflags）语义。
        flags: bool,
    },
    /// 接口类型。
    Interface {
        /// 规范反射路径。
        path: &'static str,
    },
    /// 委托类型。
    Delegate(DelegateKind),
    /// 动态数组。
    Array(&'static ScriptShape),
    /// 集合。
    Set(&'static ScriptShape),
    /// 映射。
    Map {
        /// 键形状。
        key: &'static ScriptShape,
        /// 值形状。
        value: &'static ScriptShape,
    },
    /// 可选值。
    Optional(&'static ScriptShape),
    /// 二元组。
    Tuple2(&'static ScriptShape, &'static ScriptShape),
    /// 运行时无法表示的形状，携带稳定诊断码与原因。
    Unsupported {
        /// 稳定诊断码。
        code: &'static str,
        /// 面向开发者的原因说明。
        reason: &'static str,
    },
}

impl ScriptShape {
    /// 构造标量形状。
    pub const fn scalar(kind: ScalarKind) -> Self {
        Self::Scalar(kind)
    }

    /// 构造字符串形状。
    pub const fn string(encoding: StringEncoding) -> Self {
        Self::String(encoding)
    }

    /// 构造对象引用形状。
    pub const fn object(class: Option<&'static str>, reference: ObjectRefKind) -> Self {
        Self::Object {
            class,
            reference,
        }
    }

    /// 构造结构体形状。
    pub const fn struct_type(
        path: &'static str,
        size: Option<usize>,
        align: Option<usize>,
        mirrorable: bool,
    ) -> Self {
        Self::Struct {
            path,
            size,
            align,
            mirrorable,
        }
    }

    /// 构造枚举形状。
    pub const fn enumeration(path: &'static str, underlying: ScalarKind, flags: bool) -> Self {
        Self::Enum {
            path,
            underlying,
            flags,
        }
    }

    /// 构造接口形状。
    pub const fn interface(path: &'static str) -> Self {
        Self::Interface {
            path,
        }
    }

    /// 构造委托形状。
    pub const fn delegate(kind: DelegateKind) -> Self {
        Self::Delegate(kind)
    }

    /// 构造动态数组形状。
    pub const fn array(element: &'static ScriptShape) -> Self {
        Self::Array(element)
    }

    /// 构造集合形状。
    pub const fn set(element: &'static ScriptShape) -> Self {
        Self::Set(element)
    }

    /// 构造映射形状。
    pub const fn map(key: &'static ScriptShape, value: &'static ScriptShape) -> Self {
        Self::Map {
            key,
            value,
        }
    }

    /// 构造可选值形状。
    pub const fn optional(inner: &'static ScriptShape) -> Self {
        Self::Optional(inner)
    }

    /// 构造二元组形状。
    pub const fn tuple2(first: &'static ScriptShape, second: &'static ScriptShape) -> Self {
        Self::Tuple2(first, second)
    }

    /// 构造不受支持的形状。
    pub const fn unsupported(code: &'static str, reason: &'static str) -> Self {
        Self::Unsupported {
            code,
            reason,
        }
    }

    /// 形状是否受支持。
    pub const fn is_supported(&self) -> bool {
        !matches!(self, Self::Unsupported { .. })
    }
}

/// FFI 槽位的逻辑类型描述。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FfiType {
    /// 零大小单元。
    Unit,
    /// 布尔值。
    Bool,
    /// 数值标量。
    Scalar(ScalarKind),
    /// 字符串。
    String(StringEncoding),
    /// 对象 id。
    ObjectId(ObjectRefKind),
    /// 结构体字节镜像。
    StructBytes {
        /// 规范反射路径。
        path: &'static str,
        /// 结构体字节大小。
        size: usize,
        /// 结构体对齐。
        align: usize,
    },
    /// 容器种类。
    Container(ContainerKind),
    /// 可选值。
    Optional,
    /// 二元组。
    Tuple,
    /// 委托。
    Delegate(DelegateKind),
    /// 不支持的 FFI 表示。
    Unsupported {
        /// 稳定诊断码。
        code: &'static str,
        /// 面向开发者的原因说明。
        reason: &'static str,
    },
}

impl FfiType {
    /// 槽位基地址所需的对齐。
    pub const fn align(self) -> usize {
        match self {
            Self::Unit => 1,
            Self::Bool => 1,
            Self::Scalar(kind) => kind.align(),
            Self::String(_) => 4,
            Self::ObjectId(_) => 8,
            Self::StructBytes {
                align,
                ..
            } => {
                if align == 0 {
                    1
                } else {
                    align
                }
            }
            Self::Container(ContainerKind::Array | ContainerKind::Set | ContainerKind::Map) => 4,
            Self::Optional => 1,
            Self::Tuple => 4,
            Self::Delegate(_) => 8,
            Self::Unsupported {
                ..
            } => 1,
        }
    }

    /// 槽位最小字节数；变长类型返回其头部长度。
    pub const fn min_slot_size(self) -> usize {
        match self {
            Self::Unit => 0,
            Self::Bool => 1,
            Self::Scalar(kind) => kind.size(),
            Self::String(_) => 4,
            Self::ObjectId(_) => 8,
            Self::StructBytes {
                size,
                ..
            } => size,
            Self::Container(_) => 4,
            Self::Optional => 1,
            Self::Tuple => 8,
            Self::Delegate(_) => 8,
            Self::Unsupported {
                ..
            } => 0,
        }
    }

    /// 稳定的诊断名称。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unit => "Unit",
            Self::Bool => "Bool",
            Self::Scalar(kind) => kind.name(),
            Self::String(_) => "String",
            Self::ObjectId(_) => "ObjectId",
            Self::StructBytes {
                path,
                ..
            } => path,
            Self::Container(ContainerKind::Array) => "Array",
            Self::Container(ContainerKind::Set) => "Set",
            Self::Container(ContainerKind::Map) => "Map",
            Self::Optional => "Optional",
            Self::Tuple => "Tuple",
            Self::Delegate(_) => "Delegate",
            Self::Unsupported {
                ..
            } => "Unsupported",
        }
    }
}

/// 槽位读写调用的轻量上下文。
///
/// 默认不携带容量信息；变长类型解码与越界防御要求调用方通过 [`Self::with_slot_size`]
/// 提供槽位容量。可选的期望 FFI 类型用于在类型错配时尽早返回
/// [`ScriptErrorCode::TypeMismatch`]。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallContext {
    slot_size: Option<usize>,
    expected: Option<FfiType>,
}

impl CallContext {
    /// 创建空上下文。
    pub const fn new() -> Self {
        Self {
            slot_size: None,
            expected: None,
        }
    }

    /// 设置槽位可读写字节数。
    pub const fn with_slot_size(mut self, size: usize) -> Self {
        self.slot_size = Some(size);
        self
    }

    /// 设置期望的 FFI 类型。
    pub const fn with_expected(mut self, expected: FfiType) -> Self {
        self.expected = Some(expected);
        self
    }

    /// 槽位容量（若已提供）。
    pub const fn slot_size(&self) -> Option<usize> {
        self.slot_size
    }

    /// 期望的 FFI 类型（若已提供）。
    pub const fn expected(&self) -> Option<FfiType> {
        self.expected
    }

    fn validate_expected(&self, actual: FfiType) -> ScriptResult<()> {
        let Some(expected) = self.expected else {
            return Ok(());
        };
        if expected == actual {
            return Ok(());
        }
        Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
            .with_context("slot context expects a different FFI type")
            .with_types(expected.name(), actual.name()))
    }
}

/// 可出现在脚本反射边界的静态类型。
///
/// 该 trait 为 sealed：外部类型无法手工实现，核心类型与生成代码通过私有 `ShapeProvider`
/// 提供静态形状。生成代码应提供规范反射路径与静态 `SHAPE` 常量。
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used at the script boundary",
    note = "`ScriptType` is sealed and implemented by rureal codegen for script-boundary types"
)]
pub trait ScriptType: 'static + Sized + sealed::Sealed + sealed::ShapeProvider {
    /// 规范反射路径；由生成代码提供 `&'static str`。
    const PATH: &'static str;

    /// 该类型的 FFI 表示。
    type Ffi: ScriptFfi;

    /// 属性、参数与返回值的静态描述。
    fn shape() -> &'static ScriptShape {
        &<Self as sealed::ShapeProvider>::SHAPE
    }
}

/// 一个值如何在引擎内存槽与 Rust 值之间转换。
///
/// # Safety
///
/// 实现者必须保证：
///
/// 1. [`Self::ffi_type`] 与槽位编码一致，[`Self::encoded_size`] 返回的字节数等于写入槽位的
///    精确字节数（含所有帧头）。
/// 2. [`Self::from_ptr`] 只读取 `ctx.slot_size()`（若提供）范围内的字节；指针为空、未对齐或
///    数据损坏时必须返回 [`ScriptError`] 而不是 panic 或默认值。
/// 3. [`Self::into_ptr`] 与 [`Self::clone_to_ptr`] 只写入 `encoded_size()` 字节，并在
///    `ctx.slot_size()` 不足时返回错误。
/// 4. 读写操作不得跨 DLL 边界传递 Rust trait 对象或非 `#[repr(C)]` 布局。
pub unsafe trait ScriptFfi: Sized + sealed::Sealed {
    /// 返回该表示的 FFI 类型描述。
    fn ffi_type() -> FfiType;

    /// 返回该值编码到槽位所需的精确字节数。
    fn encoded_size(&self) -> usize;

    /// 从引擎槽读取值。
    ///
    /// # Safety
    ///
    /// `ptr` 必须指向可读的槽位内存：当 `ctx.slot_size()` 为 `Some(n)` 时至少可读 `n` 字节；
    /// 为 `None` 时调用方保证内存至少覆盖该类型的编码大小。变长类型要求提供 `Some(n)`。
    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self>;

    /// 将拥有值写入引擎槽。
    ///
    /// # Safety
    ///
    /// `ptr` 必须指向可写的槽位内存：当 `ctx.slot_size()` 为 `Some(n)` 时至少可写 `n` 字节；
    /// 为 `None` 时调用方保证内存足够容纳编码结果。
    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()>;

    /// 将值克隆或复制到目标槽，用于 InOut 与容器元素。
    ///
    /// # Safety
    ///
    /// 与 [`Self::into_ptr`] 相同。
    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()>;
}

/// 类型到 FFI 表示的安全转换；对用户与生成代码开放，但 `Self` 必须满足 [`ScriptType`]。
pub trait ToScript: ScriptType {
    /// 转换为槽位表示所需的值。
    fn to_script(&self) -> ScriptResult<Self::Ffi>;
}

/// FFI 表示到类型的安全转换；对用户与生成代码开放，但 `Self` 必须满足 [`ScriptType`]。
pub trait FromScript: ScriptType {
    /// 从槽位表示恢复 Rust 值。
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self>;
}

/// 参数方向契约：允许借用已有值，使用 GAT 表达生命周期。
///
/// 该 trait 为 sealed；参数方向不能伪装成返回值。
pub trait ScriptArg: ScriptType + sealed::Sealed {
    /// 参数表示，通常借用 `self` 的数据。
    type Repr<'a>: ScriptFfi
    where
        Self: 'a;

    /// 构造参数表示。
    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>>;
}

/// 返回值方向契约：要求拥有值并移动到返回槽。
///
/// 该 trait 为 sealed；返回值方向不能借用外部数据。
pub trait ScriptReturn: ScriptType + sealed::Sealed {
    /// 转换为拥有的 FFI 表示。
    fn into_return(self) -> ScriptResult<Self::Ffi>;
}

/// 借用的字符串参数表示。
///
/// 该类型只支持写入槽位（作为参数），不实现从槽位读取；读取拥有字符串应使用 [`String`]
/// 对应的 FFI 表示。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptStr<'a> {
    value: &'a str,
}

impl<'a> ScriptStr<'a> {
    /// 包装一个借用字符串。
    pub const fn new(value: &'a str) -> Self {
        Self {
            value,
        }
    }

    /// 返回借用的字符串内容。
    pub fn as_str(&self) -> &'a str {
        self.value
    }
}

impl sealed::Sealed for ScriptStr<'_> {}

unsafe impl ScriptFfi for ScriptStr<'_> {
    fn ffi_type() -> FfiType {
        FfiType::String(StringEncoding::Utf8)
    }

    fn encoded_size(&self) -> usize {
        self.value.len().saturating_add(4)
    }

    unsafe fn from_ptr(_ptr: *const c_void, _ctx: &CallContext) -> ScriptResult<Self> {
        Err(conversion_error("borrowed string representation cannot be read from a slot"))
    }

    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::into_ptr`] 的槽位契约；本函数只写入拥有的字节。
        unsafe { write_string_slot(self.value.as_bytes(), ptr, ctx) }
    }

    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::clone_to_ptr`] 的槽位契约；本函数只写入拥有的字节。
        unsafe { write_string_slot(self.value.as_bytes(), ptr, ctx) }
    }
}

fn invalid_argument(message: &'static str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::InvalidArgument).with_context(message)
}

fn conversion_error(message: &'static str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::ConversionFailed).with_context(message)
}

macro_rules! define_script_object_id {
    ($name:ident, $kind:expr, $doc:literal) => {
        #[doc = $doc]
        #[repr(transparent)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        impl $name {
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

        impl From<u64> for $name {
            fn from(raw: u64) -> Self {
                Self(raw)
            }
        }

        impl From<$name> for u64 {
            fn from(value: $name) -> u64 {
                value.0
            }
        }

        impl sealed::Sealed for $name {}

        // SAFETY: The representation is an eight-byte little-endian object id.
        // Every byte sequence decodes to a u64; null/invalid ids are checked by
        // the host before any object access.
        unsafe impl ScriptFfi for $name {
            fn ffi_type() -> FfiType {
                FfiType::ObjectId($kind)
            }

            fn encoded_size(&self) -> usize {
                8
            }

            unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
                let actual = Self::ffi_type();
                validate_slot(ptr as *const u8, ctx, 8, actual.align(), actual)?;
                let mut bytes = [0u8; 8];
                // SAFETY: `validate_slot` confirmed non-null aligned storage of at least 8 bytes.
                unsafe { ptr::copy_nonoverlapping(ptr as *const u8, bytes.as_mut_ptr(), 8) };
                Ok(Self(u64::from_le_bytes(bytes)))
            }

            unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
                // SAFETY: Caller satisfies the slot contract for `into_ptr`.
                unsafe { self.clone_to_ptr(ptr, ctx) }
            }

            unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
                let actual = Self::ffi_type();
                validate_slot(ptr as *const u8, ctx, 8, actual.align(), actual)?;
                let bytes = self.0.to_le_bytes();
                // SAFETY: `validate_slot` confirmed writable storage of at least 8 bytes.
                unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, 8) };
                Ok(())
            }
        }
    };
}

define_script_object_id!(ScriptObjectId, ObjectRefKind::Object, "对象 id 的 FFI 表示。");
define_script_object_id!(ScriptClassId, ObjectRefKind::Class, "类引用 id 的 FFI 表示。");
define_script_object_id!(ScriptInterfaceId, ObjectRefKind::Interface, "接口引用 id 的 FFI 表示。");
define_script_object_id!(ScriptWeakObjectId, ObjectRefKind::Weak, "弱对象引用 id 的 FFI 表示。");
define_script_object_id!(ScriptLazyObjectId, ObjectRefKind::Lazy, "懒对象引用 id 的 FFI 表示。");

/// 构造结构体字节槽的 FFI 类型描述。
#[doc(hidden)]
pub const fn struct_ffi_type(path: &'static str, size: usize, align: usize) -> FfiType {
    FfiType::StructBytes {
        path,
        size,
        align,
    }
}

/// 校验结构体字节槽的非空、对齐、类型与容量前置条件。
///
/// # Safety
/// `ptr` 必须指向由宿主提供、至少可读写 `size` 字节且按 `align` 对齐的槽位。
/// 本函数只校验前置条件，不保证 `size` 字节按结构体字段语义已初始化或合法。
#[doc(hidden)]
pub unsafe fn validate_struct_slot(
    ptr: *const c_void,
    ctx: &CallContext,
    path: &'static str,
    size: usize,
    align: usize,
) -> ScriptResult<()> {
    let actual = struct_ffi_type(path, size, align);
    validate_slot(ptr as *const u8, ctx, size, actual.align(), actual)
}

fn validate_slot(
    ptr: *const u8,
    ctx: &CallContext,
    required: usize,
    align: usize,
    actual: FfiType,
) -> ScriptResult<()> {
    ctx.validate_expected(actual)?;
    if ptr.is_null() {
        return Err(invalid_argument("slot pointer is null"));
    }
    let align = align.max(1);
    if align > 1 && (ptr as usize) % align != 0 {
        return Err(invalid_argument("slot pointer is misaligned"));
    }
    if let Some(size) = ctx.slot_size() {
        if size < required {
            return Err(invalid_argument("slot size is smaller than the required layout"));
        }
    }
    Ok(())
}

fn require_slot_size(ctx: &CallContext) -> ScriptResult<usize> {
    ctx.slot_size()
        .ok_or_else(|| invalid_argument("slot size is required for variable-length decoding"))
}

/// # Safety
///
/// 调用方必须保证 `ptr` 非空且在 `len` 字节内可读；本函数只在 `len` 大于零时创建切片，
/// 且切片生命周期不会逃逸出回调。
unsafe fn with_slot_bytes<T>(
    ptr: *const c_void,
    len: usize,
    decode: impl FnOnce(&[u8]) -> ScriptResult<T>,
) -> ScriptResult<T> {
    if len == 0 {
        return decode(&[]);
    }
    // SAFETY: 调用方保证指针非空且 `len` 字节可读；`u8` 对齐要求为 1。
    let bytes = unsafe { core::slice::from_raw_parts(ptr as *const u8, len) };
    decode(bytes)
}

/// # Safety
///
/// 调用方必须保证 `ptr` 非空且在 `bytes.len()` 字节内可写，并且与 `bytes` 不重叠。
unsafe fn write_slot_bytes(ptr: *mut c_void, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    // SAFETY: 调用方保证目标可写且不重叠；源切片在调用期间有效。
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len()) };
}

/// # Safety
///
/// 调用方保证 `ptr` 在 `bytes.len()` 字节内可写且与 `bytes` 不重叠；当 `ctx.slot_size()`
/// 为 `None` 时还须保证槽位容量足够。函数自身校验空指针、对齐、类型与容量下限。
unsafe fn write_encoded_bytes(
    bytes: &[u8],
    ptr: *mut c_void,
    ctx: &CallContext,
    actual: FfiType,
) -> ScriptResult<()> {
    validate_slot(ptr as *const u8, ctx, bytes.len(), actual.align(), actual)?;
    // SAFETY: 槽位契约已校验，调用方保证可写内存范围。
    unsafe { write_slot_bytes(ptr, bytes) };
    Ok(())
}

/// # Safety
///
/// 调用方保证 `ptr` 在 `4 + bytes.len()` 字节内可写；当 `ctx.slot_size()` 为 `None` 时
/// 还须保证槽位容量足够。函数自身校验空指针、对齐、类型与容量下限。
unsafe fn write_string_slot(bytes: &[u8], ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
    let actual = FfiType::String(StringEncoding::Utf8);
    let len = u32::try_from(bytes.len())
        .map_err(|_| conversion_error("string slot length exceeds u32"))?;
    let total = 4usize
        .checked_add(bytes.len())
        .ok_or_else(|| conversion_error("string slot length overflows usize"))?;
    validate_slot(ptr as *const u8, ctx, total, actual.align(), actual)?;
    if bytes.contains(&0) {
        return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context("string slot value contains an embedded NUL"));
    }
    let header = len.to_le_bytes();
    // SAFETY: `validate_slot` 已确认槽位容量；调用方保证 `total` 字节可写，且偏移 4 后仍有
    // `bytes.len()` 字节空间。
    unsafe {
        write_slot_bytes(ptr, &header);
        if !bytes.is_empty() {
            write_slot_bytes((ptr as *mut u8).add(4) as *mut c_void, bytes);
        }
    }
    Ok(())
}

fn decode_string(bytes: &[u8]) -> ScriptResult<String> {
    if bytes.len() < 4 {
        return Err(conversion_error("string slot is truncated"));
    }
    let len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let end = 4usize
        .checked_add(len)
        .ok_or_else(|| conversion_error("string length overflows slot bounds"))?;
    let payload =
        bytes.get(4..end).ok_or_else(|| conversion_error("string length exceeds slot size"))?;
    if payload.contains(&0) {
        return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context("string slot value contains an embedded NUL"));
    }
    let text = core::str::from_utf8(payload).map_err(|_| {
        ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context("string slot value is not valid UTF-8")
    })?;
    Ok(text.to_owned())
}

struct AlignedScratch {
    ptr: NonNull<u8>,
    layout: Layout,
    len: usize,
}

impl AlignedScratch {
    fn new(len: usize, align: usize) -> ScriptResult<Self> {
        let size = len.max(1);
        let align = align.max(1);
        let layout = Layout::from_size_align(size, align)
            .map_err(|_| conversion_error("invalid slot scratch layout"))?;
        // SAFETY: `size` 已保证大于零。
        let raw = unsafe { alloc_zeroed(layout) };
        let ptr =
            NonNull::new(raw).ok_or_else(|| conversion_error("failed to allocate slot scratch"))?;
        Ok(Self {
            ptr,
            layout,
            len,
        })
    }

    fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }

    fn as_mut_ptr(&mut self) -> *mut u8 {
        self.ptr.as_ptr()
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: 分配以零初始化且有效范围不小于 `self.len`。
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: 以独占借用访问同一分配，范围不小于 `self.len`。
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for AlignedScratch {
    fn drop(&mut self) {
        // SAFETY: 指针由 `alloc_zeroed` 以相同 `layout` 分配。
        unsafe { dealloc(self.ptr.as_ptr(), self.layout) };
    }
}

fn encode_value<F: ScriptFfi>(value: &F) -> ScriptResult<Vec<u8>> {
    let total = value.encoded_size();
    let actual = F::ffi_type();
    let mut scratch = AlignedScratch::new(total, actual.align())?;
    let ctx = CallContext::new().with_slot_size(total).with_expected(actual);
    // SAFETY: 临时缓冲按 `actual.align()` 对齐并提供 `total` 字节；实现契约保证写入恰好
    // `encoded_size` 字节且不会越界。
    unsafe { value.clone_to_ptr(scratch.as_mut_ptr().cast::<c_void>(), &ctx)? };
    Ok(scratch.as_slice().to_vec())
}

fn decode_value<F: ScriptFfi>(bytes: &[u8]) -> ScriptResult<F> {
    let actual = F::ffi_type();
    let mut scratch = AlignedScratch::new(bytes.len(), actual.align())?;
    scratch.as_mut_slice().copy_from_slice(bytes);
    let ctx = CallContext::new().with_slot_size(bytes.len()).with_expected(actual);
    // SAFETY: 临时缓冲按 `actual.align()` 对齐并已复制完整槽位字节；上下文容量精确匹配。
    unsafe { F::from_ptr(scratch.as_ptr().cast::<c_void>(), &ctx) }
}

fn encode_frame<F: ScriptFfi>(value: &F) -> ScriptResult<Vec<u8>> {
    let encoded = encode_value(value)?;
    let len = u32::try_from(encoded.len())
        .map_err(|_| conversion_error("framed value exceeds u32 byte length"))?;
    let mut frame = Vec::with_capacity(4usize.saturating_add(encoded.len()));
    frame.extend_from_slice(&len.to_le_bytes());
    frame.extend_from_slice(&encoded);
    Ok(frame)
}

fn take_frame<F: ScriptFfi>(bytes: &[u8], offset: &mut usize) -> ScriptResult<F> {
    let header_start = *offset;
    let header_end = header_start
        .checked_add(4)
        .ok_or_else(|| conversion_error("frame header offset overflow"))?;
    let header = bytes
        .get(header_start..header_end)
        .ok_or_else(|| conversion_error("truncated frame header"))?;
    let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let payload_end =
        header_end.checked_add(len).ok_or_else(|| conversion_error("frame length overflow"))?;
    let payload = bytes
        .get(header_end..payload_end)
        .ok_or_else(|| conversion_error("truncated frame payload"))?;
    *offset = payload_end;
    decode_value::<F>(payload)
}

fn encode_option<F: ScriptFfi>(value: Option<&F>) -> ScriptResult<Vec<u8>> {
    let Some(inner) = value else {
        return Ok(vec![0]);
    };
    let mut bytes = Vec::new();
    bytes.push(1);
    bytes.extend_from_slice(&encode_frame(inner)?);
    Ok(bytes)
}

fn decode_option<F: ScriptFfi>(bytes: &[u8]) -> ScriptResult<Option<F>> {
    let Some(&tag) = bytes.first() else {
        return Err(conversion_error("option slot is empty"));
    };
    match tag {
        0 => Ok(None),
        1 => {
            let mut offset = 1;
            let value = take_frame::<F>(bytes, &mut offset)?;
            Ok(Some(value))
        }
        _ => Err(conversion_error("invalid option tag in slot")),
    }
}

fn encode_vec<F: ScriptFfi>(items: &[F]) -> ScriptResult<Vec<u8>> {
    let count =
        u32::try_from(items.len()).map_err(|_| conversion_error("vector length exceeds u32"))?;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&count.to_le_bytes());
    for item in items {
        bytes.extend_from_slice(&encode_frame(item)?);
    }
    Ok(bytes)
}

fn decode_vec<F: ScriptFfi>(bytes: &[u8]) -> ScriptResult<Vec<F>> {
    if bytes.len() < 4 {
        return Err(conversion_error("vector slot is truncated"));
    }
    let count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let max_frames = bytes.len().saturating_sub(4) / 4;
    if count > max_frames {
        return Err(conversion_error("vector count exceeds slot capacity"));
    }
    let mut offset = 4;
    let mut items = Vec::new();
    items.try_reserve(count).map_err(|_| conversion_error("failed to reserve vector elements"))?;
    for _ in 0..count {
        items.push(take_frame::<F>(bytes, &mut offset)?);
    }
    Ok(items)
}

fn encode_tuple<A: ScriptFfi, B: ScriptFfi>(first: &A, second: &B) -> ScriptResult<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&encode_frame(first)?);
    bytes.extend_from_slice(&encode_frame(second)?);
    Ok(bytes)
}

macro_rules! impl_scalar {
    ($($ty:ty => $kind:ident, $path:literal, $size:expr;)+) => {
        $(
            impl sealed::Sealed for $ty {}

            impl sealed::ShapeProvider for $ty {
                const SHAPE: ScriptShape = ScriptShape::Scalar(ScalarKind::$kind);
            }

            impl ScriptType for $ty {
                const PATH: &'static str = $path;
                type Ffi = $ty;
            }

            unsafe impl ScriptFfi for $ty {
                fn ffi_type() -> FfiType {
                    FfiType::Scalar(ScalarKind::$kind)
                }

                fn encoded_size(&self) -> usize {
                    $size
                }

                unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
                    validate_slot(
                        ptr as *const u8,
                        ctx,
                        $size,
                        $size,
                        FfiType::Scalar(ScalarKind::$kind),
                    )?;
                    let mut bytes = [0u8; $size];
                    // SAFETY: `validate_slot` 已确认指针非空、对齐且槽位至少可容纳 `$size` 字节。
                    unsafe { ptr::copy_nonoverlapping(ptr as *const u8, bytes.as_mut_ptr(), $size) };
                    Ok(<$ty>::from_le_bytes(bytes))
                }

                unsafe fn into_ptr(
                    self,
                    ptr: *mut c_void,
                    ctx: &CallContext,
                ) -> ScriptResult<()> {
                    // SAFETY: 调用方满足 [`ScriptFfi::into_ptr`] 的槽位契约。
                    unsafe { self.clone_to_ptr(ptr, ctx) }
                }

                unsafe fn clone_to_ptr(
                    &self,
                    ptr: *mut c_void,
                    ctx: &CallContext,
                ) -> ScriptResult<()> {
                    validate_slot(
                        ptr as *const u8,
                        ctx,
                        $size,
                        $size,
                        FfiType::Scalar(ScalarKind::$kind),
                    )?;
                    let bytes = self.to_le_bytes();
                    // SAFETY: `validate_slot` 已确认槽位容量；调用方保证目标可写。
                    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, $size) };
                    Ok(())
                }
            }

            impl ToScript for $ty {
                fn to_script(&self) -> ScriptResult<Self> {
                    Ok(*self)
                }
            }

            impl FromScript for $ty {
                fn from_script(ffi: Self) -> ScriptResult<Self> {
                    Ok(ffi)
                }
            }

            impl ScriptArg for $ty {
                type Repr<'a> = Self;

                fn as_arg<'a>(&'a self) -> ScriptResult<Self> {
                    Ok(*self)
                }
            }

            impl ScriptReturn for $ty {
                fn into_return(self) -> ScriptResult<Self> {
                    Ok(self)
                }
            }
        )+
    };
}

impl_scalar! {
    i8 => Int8, "Int8", 1;
    i16 => Int16, "Int16", 2;
    i32 => Int32, "Int32", 4;
    i64 => Int64, "Int64", 8;
    u8 => Uint8, "Uint8", 1;
    u16 => Uint16, "Uint16", 2;
    u32 => Uint32, "Uint32", 4;
    u64 => Uint64, "Uint64", 8;
    f32 => Float, "Float", 4;
    f64 => Double, "Double", 8;
}

impl sealed::Sealed for bool {}

impl sealed::ShapeProvider for bool {
    const SHAPE: ScriptShape = ScriptShape::Scalar(ScalarKind::Bool);
}

impl ScriptType for bool {
    const PATH: &'static str = "Bool";
    type Ffi = bool;
}

unsafe impl ScriptFfi for bool {
    fn ffi_type() -> FfiType {
        FfiType::Bool
    }

    fn encoded_size(&self) -> usize {
        1
    }

    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
        validate_slot(ptr as *const u8, ctx, 1, 1, FfiType::Bool)?;
        let mut byte = [0u8; 1];
        // SAFETY: `validate_slot` 已确认指针非空且槽位至少可读 1 字节。
        unsafe { ptr::copy_nonoverlapping(ptr as *const u8, byte.as_mut_ptr(), 1) };
        match byte[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(conversion_error("invalid bool slot byte")),
        }
    }

    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::into_ptr`] 的槽位契约。
        unsafe { self.clone_to_ptr(ptr, ctx) }
    }

    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        validate_slot(ptr as *const u8, ctx, 1, 1, FfiType::Bool)?;
        let byte = [u8::from(*self)];
        // SAFETY: `validate_slot` 已确认槽位容量；调用方保证目标可写 1 字节。
        unsafe { ptr::copy_nonoverlapping(byte.as_ptr(), ptr as *mut u8, 1) };
        Ok(())
    }
}

impl ToScript for bool {
    fn to_script(&self) -> ScriptResult<bool> {
        Ok(*self)
    }
}

impl FromScript for bool {
    fn from_script(ffi: bool) -> ScriptResult<Self> {
        Ok(ffi)
    }
}

impl ScriptArg for bool {
    type Repr<'a> = bool;

    fn as_arg<'a>(&'a self) -> ScriptResult<bool> {
        Ok(*self)
    }
}

impl ScriptReturn for bool {
    fn into_return(self) -> ScriptResult<bool> {
        Ok(self)
    }
}

impl sealed::Sealed for () {}

impl sealed::ShapeProvider for () {
    const SHAPE: ScriptShape = ScriptShape::Struct {
        path: "Unit",
        size: Some(0),
        align: Some(1),
        mirrorable: true,
    };
}

impl ScriptType for () {
    const PATH: &'static str = "Unit";
    type Ffi = ();
}

unsafe impl ScriptFfi for () {
    fn ffi_type() -> FfiType {
        FfiType::Unit
    }

    fn encoded_size(&self) -> usize {
        0
    }

    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
        validate_slot(ptr as *const u8, ctx, 0, 1, FfiType::Unit)?;
        Ok(())
    }

    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        validate_slot(ptr as *const u8, ctx, 0, 1, FfiType::Unit)?;
        Ok(())
    }

    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        validate_slot(ptr as *const u8, ctx, 0, 1, FfiType::Unit)?;
        Ok(())
    }
}

impl ToScript for () {
    fn to_script(&self) -> ScriptResult<()> {
        Ok(())
    }
}

impl FromScript for () {
    fn from_script(ffi: ()) -> ScriptResult<Self> {
        Ok(ffi)
    }
}

impl ScriptArg for () {
    type Repr<'a> = ();

    fn as_arg<'a>(&'a self) -> ScriptResult<()> {
        Ok(())
    }
}

impl ScriptReturn for () {
    fn into_return(self) -> ScriptResult<()> {
        Ok(())
    }
}

impl sealed::Sealed for String {}

impl sealed::ShapeProvider for String {
    const SHAPE: ScriptShape = ScriptShape::String(StringEncoding::Utf8);
}

impl ScriptType for String {
    const PATH: &'static str = "String";
    type Ffi = String;
}

unsafe impl ScriptFfi for String {
    fn ffi_type() -> FfiType {
        FfiType::String(StringEncoding::Utf8)
    }

    fn encoded_size(&self) -> usize {
        self.len().saturating_add(4)
    }

    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
        let actual = Self::ffi_type();
        validate_slot(ptr as *const u8, ctx, 4, actual.align(), actual)?;
        let size = require_slot_size(ctx)?;
        // SAFETY: `validate_slot` 与 `slot_size` 已确认指针非空、对齐且可读 `size` 字节。
        unsafe { with_slot_bytes(ptr, size, decode_string) }
    }

    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::into_ptr`] 的槽位契约。
        unsafe { write_string_slot(self.as_bytes(), ptr, ctx) }
    }

    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::clone_to_ptr`] 的槽位契约。
        unsafe { write_string_slot(self.as_bytes(), ptr, ctx) }
    }
}

impl ToScript for String {
    fn to_script(&self) -> ScriptResult<String> {
        Ok(self.clone())
    }
}

impl FromScript for String {
    fn from_script(ffi: String) -> ScriptResult<Self> {
        Ok(ffi)
    }
}

impl ScriptArg for String {
    type Repr<'a> = ScriptStr<'a>;

    fn as_arg<'a>(&'a self) -> ScriptResult<ScriptStr<'a>> {
        Ok(ScriptStr::new(self.as_str()))
    }
}

impl ScriptReturn for String {
    fn into_return(self) -> ScriptResult<String> {
        Ok(self)
    }
}

impl<T> sealed::Sealed for Option<T> {}

impl<T: ScriptType> sealed::ShapeProvider for Option<T> {
    const SHAPE: ScriptShape = ScriptShape::Optional(&<T as sealed::ShapeProvider>::SHAPE);
}

impl<T: ScriptType> ScriptType for Option<T> {
    const PATH: &'static str = "Option";
    type Ffi = Option<T::Ffi>;
}

impl<T: ScriptType> sealed::ShapeProvider for crate::RsArray<T> {
    const SHAPE: ScriptShape = ScriptShape::Array(&<T as sealed::ShapeProvider>::SHAPE);
}

impl<T: ScriptType> ScriptType for crate::RsArray<T> {
    const PATH: &'static str = "Array";
    type Ffi = Vec<T::Ffi>;
}

impl<T: ScriptType> sealed::Sealed for crate::RsArray<T> {}

impl<T: ScriptType + crate::script::container::RurealKey> sealed::ShapeProvider
    for crate::RsSet<T>
{
    const SHAPE: ScriptShape = ScriptShape::Set(&<T as sealed::ShapeProvider>::SHAPE);
}

impl<T: ScriptType + crate::script::container::RurealKey> ScriptType for crate::RsSet<T> {
    const PATH: &'static str = "Set";
    type Ffi = Vec<T::Ffi>;
}

impl<T: ScriptType + crate::script::container::RurealKey> sealed::Sealed for crate::RsSet<T> {}

impl<K: ScriptType + crate::script::container::RurealKey, V: ScriptType> sealed::ShapeProvider
    for crate::RsMap<K, V>
{
    const SHAPE: ScriptShape = ScriptShape::Map {
        key: &<K as sealed::ShapeProvider>::SHAPE,
        value: &<V as sealed::ShapeProvider>::SHAPE,
    };
}

impl<K: ScriptType + crate::script::container::RurealKey, V: ScriptType> ScriptType
    for crate::RsMap<K, V>
{
    const PATH: &'static str = "Map";
    type Ffi = Vec<(K::Ffi, V::Ffi)>;
}

impl<K: ScriptType + crate::script::container::RurealKey, V: ScriptType> sealed::Sealed
    for crate::RsMap<K, V>
{
}

unsafe impl<F: ScriptFfi> ScriptFfi for Option<F> {
    fn ffi_type() -> FfiType {
        FfiType::Optional
    }

    fn encoded_size(&self) -> usize {
        match self {
            None => 1,
            Some(value) => 1usize.saturating_add(4).saturating_add(value.encoded_size()),
        }
    }

    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
        validate_slot(ptr as *const u8, ctx, 1, 1, FfiType::Optional)?;
        let size = require_slot_size(ctx)?;
        // SAFETY: `validate_slot` 与 `slot_size` 已确认指针非空且可读 `size` 字节。
        unsafe { with_slot_bytes(ptr, size, decode_option::<F>) }
    }

    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::into_ptr`] 的槽位契约。
        unsafe { self.clone_to_ptr(ptr, ctx) }
    }

    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        let bytes = encode_option(self.as_ref())?;
        // SAFETY: 调用方满足 [`ScriptFfi::clone_to_ptr`] 的槽位契约。
        unsafe { write_encoded_bytes(&bytes, ptr, ctx, FfiType::Optional) }
    }
}

impl<T: ToScript> ToScript for Option<T> {
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        match self {
            None => Ok(None),
            Some(value) => Ok(Some(value.to_script()?)),
        }
    }
}

impl<T: FromScript> FromScript for Option<T> {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        match ffi {
            None => Ok(None),
            Some(value) => Ok(Some(T::from_script(value)?)),
        }
    }
}

impl<T: ScriptArg> ScriptArg for Option<T> {
    type Repr<'a>
        = Option<<T as ScriptArg>::Repr<'a>>
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        match self {
            None => Ok(None),
            Some(value) => Ok(Some(value.as_arg()?)),
        }
    }
}

impl<T: ScriptReturn> ScriptReturn for Option<T> {
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        match self {
            None => Ok(None),
            Some(value) => Ok(Some(value.into_return()?)),
        }
    }
}

impl<T> sealed::Sealed for Vec<T> {}

impl<T: ScriptType> sealed::ShapeProvider for Vec<T> {
    const SHAPE: ScriptShape = ScriptShape::Array(&<T as sealed::ShapeProvider>::SHAPE);
}

impl<T: ScriptType> ScriptType for Vec<T> {
    const PATH: &'static str = "Array";
    type Ffi = Vec<T::Ffi>;
}

unsafe impl<F: ScriptFfi> ScriptFfi for Vec<F> {
    fn ffi_type() -> FfiType {
        FfiType::Container(ContainerKind::Array)
    }

    fn encoded_size(&self) -> usize {
        self.iter()
            .fold(4usize, |total, item| total.saturating_add(4).saturating_add(item.encoded_size()))
    }

    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
        let actual = Self::ffi_type();
        validate_slot(ptr as *const u8, ctx, 4, actual.align(), actual)?;
        let size = require_slot_size(ctx)?;
        // SAFETY: `validate_slot` 与 `slot_size` 已确认指针非空、对齐且可读 `size` 字节。
        unsafe { with_slot_bytes(ptr, size, decode_vec::<F>) }
    }

    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::into_ptr`] 的槽位契约。
        unsafe { self.clone_to_ptr(ptr, ctx) }
    }

    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        let bytes = encode_vec(self)?;
        // SAFETY: 调用方满足 [`ScriptFfi::clone_to_ptr`] 的槽位契约。
        unsafe { write_encoded_bytes(&bytes, ptr, ctx, FfiType::Container(ContainerKind::Array)) }
    }
}

impl<T: ToScript> ToScript for Vec<T> {
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        self.iter().map(ToScript::to_script).collect()
    }
}

impl<T: FromScript> FromScript for Vec<T> {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        ffi.into_iter().map(T::from_script).collect()
    }
}

impl<T: ScriptArg> ScriptArg for Vec<T> {
    type Repr<'a>
        = Vec<<T as ScriptArg>::Repr<'a>>
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        self.iter().map(ScriptArg::as_arg).collect()
    }
}

impl<T: ScriptReturn> ScriptReturn for Vec<T> {
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        self.into_iter().map(ScriptReturn::into_return).collect()
    }
}

impl<A, B> sealed::Sealed for (A, B) {}

impl<A: ScriptType, B: ScriptType> sealed::ShapeProvider for (A, B) {
    const SHAPE: ScriptShape = ScriptShape::Tuple2(
        &<A as sealed::ShapeProvider>::SHAPE,
        &<B as sealed::ShapeProvider>::SHAPE,
    );
}

impl<A: ScriptType, B: ScriptType> ScriptType for (A, B) {
    const PATH: &'static str = "Tuple2";
    type Ffi = (A::Ffi, B::Ffi);
}

unsafe impl<A: ScriptFfi, B: ScriptFfi> ScriptFfi for (A, B) {
    fn ffi_type() -> FfiType {
        FfiType::Tuple
    }

    fn encoded_size(&self) -> usize {
        8usize.saturating_add(self.0.encoded_size()).saturating_add(self.1.encoded_size())
    }

    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
        validate_slot(ptr as *const u8, ctx, 8, 4, FfiType::Tuple)?;
        let size = require_slot_size(ctx)?;
        // SAFETY: `validate_slot` 与 `slot_size` 已确认指针非空、对齐且可读 `size` 字节。
        unsafe {
            with_slot_bytes(ptr, size, |bytes| {
                let mut offset = 0;
                let first = take_frame::<A>(bytes, &mut offset)?;
                let second = take_frame::<B>(bytes, &mut offset)?;
                Ok((first, second))
            })
        }
    }

    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        // SAFETY: 调用方满足 [`ScriptFfi::into_ptr`] 的槽位契约。
        unsafe { self.clone_to_ptr(ptr, ctx) }
    }

    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
        let bytes = encode_tuple(&self.0, &self.1)?;
        // SAFETY: 调用方满足 [`ScriptFfi::clone_to_ptr`] 的槽位契约。
        unsafe { write_encoded_bytes(&bytes, ptr, ctx, FfiType::Tuple) }
    }
}

impl<A: ToScript, B: ToScript> ToScript for (A, B) {
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        Ok((self.0.to_script()?, self.1.to_script()?))
    }
}

impl<A: FromScript, B: FromScript> FromScript for (A, B) {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        Ok((A::from_script(ffi.0)?, B::from_script(ffi.1)?))
    }
}

impl<A: ScriptArg, B: ScriptArg> ScriptArg for (A, B) {
    type Repr<'a>
        = (<A as ScriptArg>::Repr<'a>, <B as ScriptArg>::Repr<'a>)
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        Ok((self.0.as_arg()?, self.1.as_arg()?))
    }
}

impl<A: ScriptReturn, B: ScriptReturn> ScriptReturn for (A, B) {
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        Ok((self.0.into_return()?, self.1.into_return()?))
    }
}

/// 静态形状的诊断名称。
fn shape_name(shape: &ScriptShape) -> &'static str {
    match shape {
        ScriptShape::Scalar(kind) => kind.name(),
        ScriptShape::String(_) => "String",
        ScriptShape::Object {
            ..
        } => "Object",
        ScriptShape::Struct {
            path,
            ..
        } => *path,
        ScriptShape::Enum {
            path,
            ..
        } => *path,
        ScriptShape::Interface {
            path,
        } => *path,
        ScriptShape::Delegate(_) => "Delegate",
        ScriptShape::Array(_) => "Array",
        ScriptShape::Set(_) => "Set",
        ScriptShape::Map {
            ..
        } => "Map",
        ScriptShape::Optional(_) => "Optional",
        ScriptShape::Tuple2(_, _) => "Tuple2",
        ScriptShape::Unsupported {
            code,
            ..
        } => *code,
    }
}

fn shape_mismatch_error(expected: &'static str, shape: &ScriptShape) -> ScriptError {
    ScriptError::new(ScriptErrorCode::TypeMismatch)
        .with_context(format!("call-frame shape {} does not match {expected}", shape_name(shape)))
        .with_types(expected, shape_name(shape))
}

fn unsupported_shape_error(shape: &ScriptShape) -> ScriptError {
    ScriptError::new(ScriptErrorCode::UnsupportedType)
        .with_context(format!("call-frame shape {} is not supported", shape_name(shape)))
        .with_types("supported call-frame shape", shape_name(shape))
}

fn slot_rejected_error(operation: &'static str, expected: &'static str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::Rejected)
        .with_context(operation)
        .with_types(expected, "host rejected or unavailable slot")
}

fn slot_read_error(operation: &'static str, expected: &'static str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::ConversionFailed)
        .with_context(operation)
        .with_types(expected, "host returned no decodable slot value")
}

fn frame_raw_unsupported() -> ScriptError {
    ScriptError::new(ScriptErrorCode::UnsupportedType)
        .with_context("value cannot be marshalled as a raw container element")
}

fn frame_element_unsupported() -> ScriptError {
    ScriptError::new(ScriptErrorCode::UnsupportedType)
        .with_context("container element is not supported by the typed call-frame bridge")
}

fn return_offset_checked(layout: &crate::engine::FunctionLayout) -> ScriptResult<i32> {
    let offset = layout.return_offset();
    if offset < 0 {
        return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
            .with_context("call frame has no return slot")
            .with_target(layout.class_name(), layout.function_name()));
    }
    Ok(offset)
}

/// 返回形状对应的宿主线种类码。
///
/// 该映射决定宿主容器元素与属性值 API 使用的 `SCRIPT_TYPE_*` 标签；
/// 槽位内存布局本身仍由 `CallBuffer` 的宿主布局访问器处理。
pub fn shape_wire_kind(shape: &ScriptShape) -> ScriptResult<u32> {
    Ok(match shape {
        ScriptShape::Scalar(kind) => match kind {
            ScalarKind::Bool => sys::SCRIPT_TYPE_BOOL,
            ScalarKind::Int8 => sys::SCRIPT_TYPE_INT8,
            ScalarKind::Int16 => sys::SCRIPT_TYPE_INT16,
            ScalarKind::Int32 => sys::SCRIPT_TYPE_INT32,
            ScalarKind::Int64 => sys::SCRIPT_TYPE_INT64,
            ScalarKind::Uint8 => sys::SCRIPT_TYPE_UINT8,
            ScalarKind::Uint16 => sys::SCRIPT_TYPE_UINT16,
            ScalarKind::Uint32 => sys::SCRIPT_TYPE_UINT32,
            ScalarKind::Uint64 => sys::SCRIPT_TYPE_UINT64,
            ScalarKind::Float => sys::SCRIPT_TYPE_FLOAT,
            ScalarKind::Double => sys::SCRIPT_TYPE_DOUBLE,
        },
        ScriptShape::String(encoding) => match encoding {
            StringEncoding::FString => sys::SCRIPT_TYPE_STRING,
            StringEncoding::Utf8 => sys::SCRIPT_TYPE_UTF8_STRING,
            StringEncoding::Name => sys::SCRIPT_TYPE_NAME,
            StringEncoding::Text => sys::SCRIPT_TYPE_TEXT,
            StringEncoding::Path => sys::SCRIPT_TYPE_FIELD_PATH,
        },
        ScriptShape::Enum {
            ..
        } => sys::SCRIPT_TYPE_ENUM,
        ScriptShape::Object {
            reference,
            ..
        } => match reference {
            ObjectRefKind::Object => sys::SCRIPT_TYPE_OBJECT,
            ObjectRefKind::Class => sys::SCRIPT_TYPE_CLASS,
            ObjectRefKind::Interface => sys::SCRIPT_TYPE_INTERFACE,
            ObjectRefKind::Weak => sys::SCRIPT_TYPE_WEAK_OBJECT,
            ObjectRefKind::Lazy => sys::SCRIPT_TYPE_LAZY_OBJECT,
            ObjectRefKind::SoftObject => sys::SCRIPT_TYPE_SOFT_OBJECT,
            ObjectRefKind::SoftClass => sys::SCRIPT_TYPE_SOFT_CLASS,
        },
        ScriptShape::Interface {
            ..
        } => sys::SCRIPT_TYPE_INTERFACE,
        ScriptShape::Struct {
            ..
        } => sys::SCRIPT_TYPE_STRUCT,
        ScriptShape::Delegate(_) => sys::SCRIPT_TYPE_DELEGATE,
        ScriptShape::Unsupported {
            ..
        } => return Err(unsupported_shape_error(shape)),
        ScriptShape::Array(_)
        | ScriptShape::Set(_)
        | ScriptShape::Map {
            ..
        }
        | ScriptShape::Optional(_)
        | ScriptShape::Tuple2(_, _) => {
            return Err(ScriptError::new(ScriptErrorCode::UnsupportedType)
                .with_context("container or optional shape has no detachable wire element kind")
                .with_types("detachable frame leaf", shape_name(shape)));
        }
    })
}

/// 从形状推导宿主容器槽预检三元组（kind、key/element、value）。
pub fn container_slot_kinds(shape: &ScriptShape) -> ScriptResult<Option<(u32, u32, u32)>> {
    match shape {
        ScriptShape::Array(inner) => Ok(Some((sys::SCRIPT_TYPE_ARRAY, shape_wire_kind(inner)?, 0))),
        ScriptShape::Set(inner) => Ok(Some((sys::SCRIPT_TYPE_SET, shape_wire_kind(inner)?, 0))),
        ScriptShape::Map {
            key,
            value,
        } => Ok(Some((sys::SCRIPT_TYPE_MAP, shape_wire_kind(key)?, shape_wire_kind(value)?))),
        ScriptShape::Unsupported {
            ..
        } => Err(unsupported_shape_error(shape)),
        _ => Ok(None),
    }
}

fn ffi_shape_compatible(ffi: FfiType, shape: &ScriptShape) -> bool {
    match (ffi, shape) {
        (FfiType::Bool, ScriptShape::Scalar(ScalarKind::Bool)) => true,
        (FfiType::Scalar(left), ScriptShape::Scalar(right)) => left == *right,
        (
            FfiType::Scalar(left),
            ScriptShape::Enum {
                underlying,
                ..
            },
        ) => left == *underlying,
        (FfiType::String(_), ScriptShape::String(_)) => true,
        (
            FfiType::ObjectId(kind),
            ScriptShape::Object {
                reference,
                ..
            },
        ) => kind == *reference,
        (
            FfiType::ObjectId(ObjectRefKind::Interface),
            ScriptShape::Interface {
                ..
            },
        ) => true,
        (
            FfiType::StructBytes {
                path: left_path,
                size: left_size,
                align: left_align,
            },
            ScriptShape::Struct {
                path,
                size,
                align,
                ..
            },
        ) => {
            left_path.eq_ignore_ascii_case(path)
                && size.is_none_or(|size| size == left_size)
                && align.is_none_or(|align| align == left_align)
        }
        (
            FfiType::Container(_),
            ScriptShape::Array(_)
            | ScriptShape::Set(_)
            | ScriptShape::Map {
                ..
            },
        ) => true,
        (FfiType::Optional, ScriptShape::Optional(_)) => true,
        (FfiType::Tuple, ScriptShape::Tuple2(_, _)) => true,
        (FfiType::Delegate(left), ScriptShape::Delegate(right)) => left == *right,
        _ => false,
    }
}

/// 校验 FFI 表示与调用计划形状一致；不把宿主内存当作核心编码槽。
pub fn validate_ffi_shape<F: ScriptFfi>(_value: &F, shape: &ScriptShape) -> ScriptResult<()> {
    let actual = F::ffi_type();
    if ffi_shape_compatible(actual, shape) {
        return Ok(());
    }
    Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
        .with_context("FFI representation does not match the call plan shape")
        .with_types(shape_name(shape), actual.name()))
}

/// 可通过 `ScriptArg`/`ScriptReturn`/`ScriptFfi` 纯 Rust 往返的脚本值编码。
///
/// 该函数使用核心槽位编码，仅用于类型契约测试与构建期校验；宿主调用帧仍通过
/// [`ScriptFrameValue`] 的显式宿主布局辅助函数读写。
pub fn encode_script_arg<T: ScriptArg + ?Sized>(
    value: &T,
    shape: &ScriptShape,
) -> ScriptResult<Vec<u8>> {
    let repr = value.as_arg()?;
    validate_ffi_shape(&repr, shape)?;
    encode_value(&repr)
}

/// 从核心槽位字节解码 `ScriptReturn` 类型并校验其形状。
pub fn decode_script_return<T: FromScript>(bytes: &[u8], shape: &ScriptShape) -> ScriptResult<T> {
    let ffi = decode_value::<T::Ffi>(bytes)?;
    validate_ffi_shape(&ffi, shape)?;
    T::from_script(ffi)
}

/// 容器映射/集合写入使用的类型擦除值，持有临时 C 字符串直到宿主调用返回。
#[doc(hidden)]
pub enum ScriptFrameRawValue {
    Number(u32, f64),
    Bits(u32, u64),
    Text(u32, std::ffi::CString),
    Object(u32, u64),
}

impl ScriptFrameRawValue {
    fn number(kind: u32, value: f64) -> Self {
        Self::Number(kind, value)
    }

    fn bits(kind: u32, bits: u64) -> Self {
        Self::Bits(kind, bits)
    }

    fn text(kind: u32, value: std::ffi::CString) -> Self {
        Self::Text(kind, value)
    }

    fn object(kind: u32, id: u64) -> Self {
        Self::Object(kind, id)
    }

    /// 构造仅在该值存活期间有效的原始宿主值。
    pub fn as_script_value(&self) -> crate::script::ScriptValue {
        match self {
            Self::Number(kind, value) => crate::script::ScriptValue::number(*kind, *value),
            Self::Bits(kind, bits) => crate::script::ScriptValue::number_bits(*kind, *bits),
            Self::Text(kind, value) => crate::script::ScriptValue::string(*kind, value.as_ptr()),
            Self::Object(kind, id) => crate::script::ScriptValue::object_with_kind(*kind, *id),
        }
    }
}

/// 生成枚举的容器映射写入值。
pub fn enum_frame_raw_value(raw: i64, shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
    if !matches!(shape, ScriptShape::Enum { .. }) {
        return Err(shape_mismatch_error("Enum", shape));
    }
    Ok(ScriptFrameRawValue::bits(sys::SCRIPT_TYPE_ENUM, raw as u64))
}

/// 生成对象/类/接口引用的容器映射写入值。
pub fn object_frame_raw_value(id: u64, shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
    if !matches!(shape, ScriptShape::Object { .. } | ScriptShape::Interface { .. }) {
        return Err(shape_mismatch_error("Object", shape));
    }
    Ok(ScriptFrameRawValue::object(shape_wire_kind(shape)?, id))
}

fn write_string_host_slot(
    call: &mut crate::engine::CallBuffer,
    offset: i32,
    value: &str,
    shape: &ScriptShape,
) -> ScriptResult<()> {
    let ScriptShape::String(encoding) = shape else {
        return Err(shape_mismatch_error("String", shape));
    };
    let ok = match encoding {
        StringEncoding::FString => call.set_string(offset, value),
        StringEncoding::Name => call.set_name(offset, value),
        StringEncoding::Utf8 => call.set_utf8_string(offset, value),
        StringEncoding::Text | StringEncoding::Path => return Err(unsupported_shape_error(shape)),
    };
    if !ok || !call.is_current() {
        return Err(slot_rejected_error("host rejected string slot write", "String"));
    }
    Ok(())
}

fn read_string_host_slot(
    call: &crate::engine::CallBuffer,
    offset: i32,
    shape: &ScriptShape,
) -> ScriptResult<String> {
    let ScriptShape::String(encoding) = shape else {
        return Err(shape_mismatch_error("String", shape));
    };
    let value = match encoding {
        StringEncoding::FString => call.read_string(offset),
        StringEncoding::Name => call.read_name(offset),
        StringEncoding::Utf8 => call.read_utf8_string(offset),
        StringEncoding::Text | StringEncoding::Path => return Err(unsupported_shape_error(shape)),
    };
    if !call.is_current() {
        return Err(slot_read_error("host rejected string slot read", "String"));
    }
    value.ok_or_else(|| slot_read_error("host returned no string slot value", "String"))
}

/// 校验生成枚举的形状路径。
pub fn expect_enum_shape<T: ScriptTypeMeta>(shape: &ScriptShape) -> ScriptResult<()> {
    match shape {
        ScriptShape::Enum {
            path,
            ..
        } if path.eq_ignore_ascii_case(T::PATH) => Ok(()),
        _ => Err(shape_mismatch_error(T::PATH, shape)),
    }
}

/// 校验生成结构体的形状路径、大小与对齐。
pub fn expect_struct_shape<T: ScriptTypeMeta>(
    shape: &ScriptShape,
    size: usize,
    align: usize,
) -> ScriptResult<()> {
    match shape {
        ScriptShape::Struct {
            path,
            size: shape_size,
            align: shape_align,
            mirrorable,
        } if *mirrorable
            && path.eq_ignore_ascii_case(T::PATH)
            && *shape_size == Some(size)
            && *shape_align == Some(align) =>
        {
            Ok(())
        }
        _ => Err(shape_mismatch_error(T::PATH, shape)),
    }
}

/// 校验生成对象/接口引用的形状路径与引用种类。
pub fn expect_object_shape<T: ScriptTypeMeta>(
    shape: &ScriptShape,
    reference: ObjectRefKind,
) -> ScriptResult<()> {
    match shape {
        ScriptShape::Object {
            class,
            reference: actual,
        } if *actual == reference => {
            if let Some(path) = class
                && !path.eq_ignore_ascii_case(T::PATH)
            {
                return Err(shape_mismatch_error(T::PATH, shape));
            }
            Ok(())
        }
        ScriptShape::Interface {
            path,
        } if reference == ObjectRefKind::Interface && path.eq_ignore_ascii_case(T::PATH) => Ok(()),
        _ => Err(shape_mismatch_error(T::PATH, shape)),
    }
}

/// 枚举宿主槽位写入；按形状底层标量种类调用宿主布局写入器。
pub fn write_enum_host_slot(
    call: &mut crate::engine::CallBuffer,
    offset: i32,
    raw: i64,
    shape: &ScriptShape,
) -> ScriptResult<()> {
    let ScriptShape::Enum {
        underlying,
        ..
    } = shape
    else {
        return Err(shape_mismatch_error("Enum", shape));
    };
    let ok = match underlying {
        ScalarKind::Int8 => call.write_i8(offset, raw as i8),
        ScalarKind::Uint8 => call.write_u8(offset, raw as u8),
        ScalarKind::Int16 => call.write_i16(offset, raw as i16),
        ScalarKind::Uint16 => call.write_u16(offset, raw as u16),
        ScalarKind::Int32 => call.write_i32(offset, raw as i32),
        ScalarKind::Uint32 => call.write_u32(offset, raw as u32),
        ScalarKind::Int64 => call.write_i64(offset, raw),
        ScalarKind::Uint64 => call.write_u64(offset, raw as u64),
        ScalarKind::Bool | ScalarKind::Float | ScalarKind::Double => {
            return Err(shape_mismatch_error("integer enum", shape));
        }
    };
    if !ok || !call.is_current() {
        return Err(slot_rejected_error("host rejected enum slot write", "Enum"));
    }
    Ok(())
}

/// 枚举宿主槽位读取。
pub fn read_enum_host_slot(
    call: &crate::engine::CallBuffer,
    offset: i32,
    shape: &ScriptShape,
) -> ScriptResult<i64> {
    let ScriptShape::Enum {
        underlying,
        ..
    } = shape
    else {
        return Err(shape_mismatch_error("Enum", shape));
    };
    let raw = match underlying {
        ScalarKind::Int8 => call.read_i8(offset).map(i64::from),
        ScalarKind::Uint8 => call.read_u8(offset).map(i64::from),
        ScalarKind::Int16 => call.read_i16(offset).map(i64::from),
        ScalarKind::Uint16 => call.read_u16(offset).map(i64::from),
        ScalarKind::Int32 => call.read_i32(offset).map(i64::from),
        ScalarKind::Uint32 => call.read_u32(offset).map(i64::from),
        ScalarKind::Int64 => call.read_i64(offset),
        ScalarKind::Uint64 => call.read_u64(offset).map(|value| value as i64),
        ScalarKind::Bool | ScalarKind::Float | ScalarKind::Double => {
            return Err(shape_mismatch_error("integer enum", shape));
        }
    };
    if !call.is_current() {
        return Err(slot_read_error("host rejected enum slot read", "Enum"));
    }
    raw.ok_or_else(|| slot_read_error("host returned no enum slot value", "Enum"))
}

/// 枚举返回槽读取。
pub fn read_enum_return_host_slot(
    call: &crate::engine::CallBuffer,
    layout: &crate::engine::FunctionLayout,
    shape: &ScriptShape,
) -> ScriptResult<i64> {
    let offset = return_offset_checked(layout)?;
    read_enum_host_slot(call, offset, shape)
}

/// 对象/类/接口引用宿主槽位写入。
pub fn write_object_host_slot(
    call: &mut crate::engine::CallBuffer,
    offset: i32,
    id: u64,
    shape: &ScriptShape,
) -> ScriptResult<()> {
    let object = crate::engine::ObjectPtr::from_id(id);
    let ok = match shape {
        ScriptShape::Object {
            class,
            reference: ObjectRefKind::Object,
        } => match class {
            Some(path) => call.write_object_checked(offset, object, path, false),
            None => call.write_object(offset, object),
        },
        ScriptShape::Object {
            class,
            reference: ObjectRefKind::Class,
        } => match class {
            Some(path) => call.write_object_checked(offset, object, path, true),
            None => call.write_object(offset, object),
        },
        ScriptShape::Interface {
            path,
        } => call.write_interface_checked(offset, object, path),
        _ => return Err(shape_mismatch_error("Object", shape)),
    };
    if !ok || !call.is_current() {
        return Err(slot_rejected_error("host rejected object slot write", "Object"));
    }
    Ok(())
}

/// 对象/类/接口引用宿主槽位读取。
pub fn read_object_host_slot(
    call: &crate::engine::CallBuffer,
    offset: i32,
    shape: &ScriptShape,
) -> ScriptResult<u64> {
    let object = match shape {
        ScriptShape::Interface {
            ..
        } => call.read_interface(offset),
        ScriptShape::Object {
            ..
        } => call.read_object(offset),
        _ => return Err(shape_mismatch_error("Object", shape)),
    };
    if !call.is_current() {
        return Err(slot_read_error("host rejected object slot read", "Object"));
    }
    object
        .map(|object| object.id())
        .ok_or_else(|| slot_read_error("host returned no object slot value", "Object"))
}

/// 对象/类/接口引用返回槽读取。
pub fn read_object_return_host_slot(
    call: &crate::engine::CallBuffer,
    layout: &crate::engine::FunctionLayout,
    shape: &ScriptShape,
) -> ScriptResult<u64> {
    let offset = return_offset_checked(layout)?;
    read_object_host_slot(call, offset, shape)
}

/// 结构体镜像宿主槽位写入。
///
/// # Safety
/// 调用方必须保证 `T` 与活反射结构体具有相同的布局、字段偏移与表示，
/// 且槽位支持按字节替换而不破坏宿主不变量。
pub unsafe fn write_struct_host_slot<T: Copy>(
    call: &mut crate::engine::CallBuffer,
    offset: i32,
    shape: &ScriptShape,
    value: &T,
) -> ScriptResult<()> {
    let ScriptShape::Struct {
        path,
        size,
        align,
        mirrorable,
    } = shape
    else {
        return Err(shape_mismatch_error("Struct", shape));
    };
    if !*mirrorable
        || *size != Some(core::mem::size_of::<T>())
        || *align != Some(core::mem::align_of::<T>())
    {
        return Err(shape_mismatch_error("Struct", shape));
    }
    // SAFETY: Caller upholds the mirror and slot replacement contract.
    if !unsafe { call.write_struct_verified(offset, path, value) } || !call.is_current() {
        return Err(slot_rejected_error("host rejected struct slot write", "Struct"));
    }
    Ok(())
}

/// 结构体镜像宿主槽位读取。
///
/// # Safety
/// 调用方必须保证槽位包含能按 `T` 字节布局安全复制的合法值。
pub unsafe fn read_struct_host_slot<T: Copy>(
    call: &crate::engine::CallBuffer,
    offset: i32,
    shape: &ScriptShape,
) -> ScriptResult<T> {
    let ScriptShape::Struct {
        path,
        size,
        align,
        mirrorable,
    } = shape
    else {
        return Err(shape_mismatch_error("Struct", shape));
    };
    if !*mirrorable
        || *size != Some(core::mem::size_of::<T>())
        || *align != Some(core::mem::align_of::<T>())
    {
        return Err(shape_mismatch_error("Struct", shape));
    }
    // SAFETY: Caller upholds the mirror and initialized-slot contract.
    let value = unsafe { call.read_struct_verified::<T>(offset, path) };
    if !call.is_current() {
        return Err(slot_read_error("host rejected struct slot read", "Struct"));
    }
    value.ok_or_else(|| slot_read_error("host returned no struct slot value", "Struct"))
}

/// 结构体镜像返回槽读取。
///
/// # Safety
/// 与 [`read_struct_host_slot`] 相同。
pub unsafe fn read_struct_return_host_slot<T: Copy>(
    call: &crate::engine::CallBuffer,
    layout: &crate::engine::FunctionLayout,
    shape: &ScriptShape,
) -> ScriptResult<T> {
    let offset = return_offset_checked(layout)?;
    // SAFETY: Forwarded from the caller.
    unsafe { read_struct_host_slot(call, offset, shape) }
}

/// 在宿主参数槽与 Rust 值之间按计划形状编组。
///
/// 实现必须使用显式宿主布局读取/写入（`CallBuffer` 的类型化访问器）而不是
/// 把宿主内存当作核心 `ScriptFfi` 编码槽；叶值转换通过 `ScriptArg`/`ScriptReturn`/
/// `ScriptFfi` 与 `FromScript` 完成。
pub trait ScriptFrameValue: Sized {
    /// 校验计划的静态形状与该 Rust 值类型兼容。
    fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()>;

    /// 将输入参数写入宿主槽位。
    fn write_frame_arg(
        &self,
        call: &mut crate::engine::CallBuffer,
        index: usize,
        offset: i32,
        shape: &ScriptShape,
        direction: u8,
    ) -> ScriptResult<()>;

    /// 从宿主输出/引用参数槽位读取值。
    fn read_frame_out(
        call: &crate::engine::CallBuffer,
        index: usize,
        offset: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self>;

    /// 从宿主返回槽读取值。
    fn read_frame_return(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        shape: &ScriptShape,
    ) -> ScriptResult<Self>;

    /// 转换为宿主映射/集合写入使用的原始值。
    fn to_frame_raw_value(&self, _shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
        Err(frame_raw_unsupported())
    }

    /// 写入宿主数组参数元素。
    fn write_array_element(
        &self,
        _call: &mut crate::engine::CallBuffer,
        _index: usize,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<()> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主数组参数元素。
    fn read_array_element(
        _call: &crate::engine::CallBuffer,
        _index: usize,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主映射参数键。
    fn read_map_key_element(
        _call: &crate::engine::CallBuffer,
        _index: usize,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主映射参数值。
    fn read_map_value_element(
        _call: &crate::engine::CallBuffer,
        _index: usize,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主集合参数元素。
    fn read_set_element(
        _call: &crate::engine::CallBuffer,
        _index: usize,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主数组返回值元素。
    fn read_return_array_element(
        _call: &crate::engine::CallBuffer,
        _layout: &crate::engine::FunctionLayout,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主映射返回值键。
    fn read_return_map_key_element(
        _call: &crate::engine::CallBuffer,
        _layout: &crate::engine::FunctionLayout,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主映射返回值。
    fn read_return_map_value_element(
        _call: &crate::engine::CallBuffer,
        _layout: &crate::engine::FunctionLayout,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }

    /// 读取宿主集合返回值元素。
    fn read_return_set_element(
        _call: &crate::engine::CallBuffer,
        _layout: &crate::engine::FunctionLayout,
        _entry: i32,
        _shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Err(frame_element_unsupported())
    }
}

impl ScriptFrameValue for String {
    fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
        if matches!(shape, ScriptShape::String(_)) {
            Ok(())
        } else {
            Err(shape_mismatch_error("String", shape))
        }
    }

    fn write_frame_arg(
        &self,
        call: &mut crate::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &ScriptShape,
        _direction: u8,
    ) -> ScriptResult<()> {
        Self::check_frame_shape(shape)?;
        let repr = <Self as ScriptArg>::as_arg(self)?;
        validate_ffi_shape(&repr, shape)?;
        write_string_host_slot(call, offset, repr.as_str(), shape)
    }

    fn read_frame_out(
        call: &crate::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = read_string_host_slot(call, offset, shape)?;
        <Self as FromScript>::from_script(value)
    }

    fn read_frame_return(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        let offset = return_offset_checked(layout)?;
        Self::read_frame_out(call, 0, offset, shape)
    }

    fn to_frame_raw_value(&self, shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
        Self::check_frame_shape(shape)?;
        let kind = shape_wire_kind(shape)?;
        let value = std::ffi::CString::new(self.as_str()).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("string frame value contains an embedded NUL")
        })?;
        Ok(ScriptFrameRawValue::text(kind, value))
    }

    fn write_array_element(
        &self,
        call: &mut crate::engine::CallBuffer,
        index: usize,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<()> {
        Self::check_frame_shape(shape)?;
        if !call.set_param_array_string(index, entry, self.as_str()) || !call.is_current() {
            return Err(slot_rejected_error("host rejected string array element", "String"));
        }
        Ok(())
    }

    fn read_array_element(
        call: &crate::engine::CallBuffer,
        index: usize,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.param_array_string_checked(index, entry)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string array read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }

    fn read_map_key_element(
        call: &crate::engine::CallBuffer,
        index: usize,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.param_map_key_string_checked(index, entry)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string map key read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }

    fn read_map_value_element(
        call: &crate::engine::CallBuffer,
        index: usize,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.param_map_value_string_checked(index, entry)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string map value read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }

    fn read_set_element(
        call: &crate::engine::CallBuffer,
        index: usize,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.param_set_element_string_checked(index, entry)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string set element read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }

    fn read_return_array_element(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.return_array_string_checked(layout, entry)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string return read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }

    fn read_return_map_key_element(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.return_map_string_checked(layout, entry, true)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string return map key read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }

    fn read_return_map_value_element(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.return_map_string_checked(layout, entry, false)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string return map value read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }

    fn read_return_set_element(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        entry: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let value = call.return_set_element_string_checked(layout, entry)?;
        if !call.is_current() {
            return Err(slot_read_error("host rejected string return set element read", "String"));
        }
        <Self as FromScript>::from_script(value)
    }
}

macro_rules! impl_scalar_frame_bits {
    ($ty:ty, $kind:ident, $write:ident, $read:ident, $to_bits:expr, $from_bits:expr) => {
        impl ScriptFrameValue for $ty {
            fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
                if matches!(shape, ScriptShape::Scalar(ScalarKind::$kind)) {
                    Ok(())
                } else {
                    Err(shape_mismatch_error(stringify!($kind), shape))
                }
            }

            fn write_frame_arg(
                &self,
                call: &mut crate::engine::CallBuffer,
                _index: usize,
                offset: i32,
                shape: &ScriptShape,
                _direction: u8,
            ) -> ScriptResult<()> {
                Self::check_frame_shape(shape)?;
                let repr = <Self as ScriptArg>::as_arg(self)?;
                validate_ffi_shape(&repr, shape)?;
                if !call.$write(offset, repr) || !call.is_current() {
                    return Err(slot_rejected_error(
                        "host rejected scalar slot write",
                        stringify!($kind),
                    ));
                }
                Ok(())
            }

            fn read_frame_out(
                call: &crate::engine::CallBuffer,
                _index: usize,
                offset: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let raw = call.$read(offset).ok_or_else(|| {
                    slot_read_error("host returned no scalar slot value", stringify!($kind))
                })?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar slot read",
                        stringify!($kind),
                    ));
                }
                <Self as FromScript>::from_script(raw)
            }

            fn read_frame_return(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                let offset = return_offset_checked(layout)?;
                Self::read_frame_out(call, 0, offset, shape)
            }

            fn to_frame_raw_value(&self, shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let value = *self;
                Ok(ScriptFrameRawValue::bits(kind, $to_bits(value)))
            }

            fn write_array_element(
                &self,
                call: &mut crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<()> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let value = *self;
                if !call.set_param_array_bits(index, entry, kind, $to_bits(value))
                    || !call.is_current()
                {
                    return Err(slot_rejected_error(
                        "host rejected scalar array element",
                        stringify!($kind),
                    ));
                }
                Ok(())
            }

            fn read_array_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.param_array_bits_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar array element read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_map_key_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.param_map_key_bits_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar map key read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_map_value_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.param_map_value_bits_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar map value read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_set_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.param_set_element_bits_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar set element read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_array_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.return_array_bits_checked(layout, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar return array read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_map_key_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.return_map_bits_checked(layout, entry, kind, true)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar return map key read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_map_value_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.return_map_bits_checked(layout, entry, kind, false)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar return map value read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_set_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let bits = call.return_set_element_bits_checked(layout, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected scalar return set element read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let bits = bits;
                    $from_bits(bits)
                };
                <Self as FromScript>::from_script(raw)
            }
        }
    };
}

impl_scalar_frame_bits!(
    i8,
    Int8,
    write_i8,
    read_i8,
    |value: i8| value as i64 as u64,
    |bits: u64| bits as i8
);
impl_scalar_frame_bits!(
    i16,
    Int16,
    write_i16,
    read_i16,
    |value: i16| value as i64 as u64,
    |bits: u64| bits as i16
);
impl_scalar_frame_bits!(
    i32,
    Int32,
    write_i32,
    read_i32,
    |value: i32| value as i64 as u64,
    |bits: u64| bits as i32
);
impl_scalar_frame_bits!(
    i64,
    Int64,
    write_i64,
    read_i64,
    |value: i64| value as u64,
    |bits: u64| bits as i64
);
impl_scalar_frame_bits!(
    u8,
    Uint8,
    write_u8,
    read_u8,
    |value: u8| u64::from(value),
    |bits: u64| bits as u8
);
impl_scalar_frame_bits!(
    u16,
    Uint16,
    write_u16,
    read_u16,
    |value: u16| u64::from(value),
    |bits: u64| bits as u16
);
impl_scalar_frame_bits!(
    u32,
    Uint32,
    write_u32,
    read_u32,
    |value: u32| u64::from(value),
    |bits: u64| bits as u32
);
impl_scalar_frame_bits!(u64, Uint64, write_u64, read_u64, |value: u64| value, |bits: u64| bits);
impl_scalar_frame_bits!(
    bool,
    Bool,
    write_bool,
    read_bool,
    |value: bool| u64::from(value),
    |bits: u64| bits != 0
);

macro_rules! impl_scalar_frame_float {
    ($ty:ty, $kind:ident, $write:ident, $read:ident, $to_number:expr, $from_number:expr) => {
        impl ScriptFrameValue for $ty {
            fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
                if matches!(shape, ScriptShape::Scalar(ScalarKind::$kind)) {
                    Ok(())
                } else {
                    Err(shape_mismatch_error(stringify!($kind), shape))
                }
            }

            fn write_frame_arg(
                &self,
                call: &mut crate::engine::CallBuffer,
                _index: usize,
                offset: i32,
                shape: &ScriptShape,
                _direction: u8,
            ) -> ScriptResult<()> {
                Self::check_frame_shape(shape)?;
                let repr = <Self as ScriptArg>::as_arg(self)?;
                validate_ffi_shape(&repr, shape)?;
                if !call.$write(offset, repr) || !call.is_current() {
                    return Err(slot_rejected_error(
                        "host rejected float slot write",
                        stringify!($kind),
                    ));
                }
                Ok(())
            }

            fn read_frame_out(
                call: &crate::engine::CallBuffer,
                _index: usize,
                offset: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let raw = call.$read(offset).ok_or_else(|| {
                    slot_read_error("host returned no float slot value", stringify!($kind))
                })?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float slot read",
                        stringify!($kind),
                    ));
                }
                <Self as FromScript>::from_script(raw)
            }

            fn read_frame_return(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                let offset = return_offset_checked(layout)?;
                Self::read_frame_out(call, 0, offset, shape)
            }

            fn to_frame_raw_value(&self, shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let value = *self;
                Ok(ScriptFrameRawValue::number(kind, $to_number(value)))
            }

            fn write_array_element(
                &self,
                call: &mut crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<()> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let value = *self;
                if !call.set_param_array_number(index, entry, kind, $to_number(value))
                    || !call.is_current()
                {
                    return Err(slot_rejected_error(
                        "host rejected float array element",
                        stringify!($kind),
                    ));
                }
                Ok(())
            }

            fn read_array_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.param_array_number_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float array element read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_map_key_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.param_map_key_number_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float map key read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_map_value_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.param_map_value_number_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float map value read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_set_element(
                call: &crate::engine::CallBuffer,
                index: usize,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.param_set_element_number_checked(index, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float set element read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_array_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.return_array_number_checked(layout, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float return array read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_map_key_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.return_map_number_checked(layout, entry, kind, true)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float return map key read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_map_value_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.return_map_number_checked(layout, entry, kind, false)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float return map value read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }

            fn read_return_set_element(
                call: &crate::engine::CallBuffer,
                layout: &crate::engine::FunctionLayout,
                entry: i32,
                shape: &ScriptShape,
            ) -> ScriptResult<Self> {
                Self::check_frame_shape(shape)?;
                let kind = shape_wire_kind(shape)?;
                let number = call.return_set_element_number_checked(layout, entry, kind)?;
                if !call.is_current() {
                    return Err(slot_read_error(
                        "host rejected float return set element read",
                        stringify!($kind),
                    ));
                }
                let raw = {
                    let number = number;
                    $from_number(number)
                };
                <Self as FromScript>::from_script(raw)
            }
        }
    };
}

impl_scalar_frame_float!(f32, Float, write_f32, read_f32, f64::from, |number: f64| number as f32);
impl_scalar_frame_float!(f64, Double, write_f64, read_f64, |value: f64| value, |number: f64| {
    number
});

impl ScriptType for crate::engine::ObjectPtr {
    const PATH: &'static str = "Object";
    type Ffi = ScriptObjectId;
}

impl sealed::Sealed for crate::engine::ObjectPtr {}

impl sealed::ShapeProvider for crate::engine::ObjectPtr {
    const SHAPE: ScriptShape = ScriptShape::object(None, ObjectRefKind::Object);
}

impl ToScript for crate::engine::ObjectPtr {
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        Ok(ScriptObjectId::new(self.id()))
    }
}

impl FromScript for crate::engine::ObjectPtr {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        Ok(Self::from_id(ffi.raw()))
    }
}

impl ScriptArg for crate::engine::ObjectPtr {
    type Repr<'a>
        = ScriptObjectId
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        Ok(ScriptObjectId::new(self.id()))
    }
}

impl ScriptReturn for crate::engine::ObjectPtr {
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        Ok(ScriptObjectId::new(self.id()))
    }
}

impl ScriptFrameValue for crate::engine::ObjectPtr {
    fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
        match shape {
            ScriptShape::Object {
                reference: ObjectRefKind::Object | ObjectRefKind::Class,
                ..
            }
            | ScriptShape::Interface {
                ..
            } => Ok(()),
            _ => Err(shape_mismatch_error("Object", shape)),
        }
    }

    fn write_frame_arg(
        &self,
        call: &mut crate::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &ScriptShape,
        _direction: u8,
    ) -> ScriptResult<()> {
        Self::check_frame_shape(shape)?;
        let repr = <Self as ScriptArg>::as_arg(self)?;
        validate_ffi_shape(&repr, shape)?;
        write_object_host_slot(call, offset, repr.raw(), shape)
    }

    fn read_frame_out(
        call: &crate::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let id = read_object_host_slot(call, offset, shape)?;
        <Self as FromScript>::from_script(ScriptObjectId::new(id))
    }

    fn read_frame_return(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        let offset = return_offset_checked(layout)?;
        Self::read_frame_out(call, 0, offset, shape)
    }

    fn to_frame_raw_value(&self, shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
        Self::check_frame_shape(shape)?;
        object_frame_raw_value(self.id(), shape)
    }
}

impl<T: ?Sized + 'static> sealed::Sealed for crate::script::class_ref::SubclassOf<T> {}

impl<T: ?Sized + 'static> sealed::ShapeProvider for crate::script::class_ref::SubclassOf<T> {
    const SHAPE: ScriptShape = ScriptShape::object(None, ObjectRefKind::Class);
}

impl<T: ?Sized + 'static> ScriptType for crate::script::class_ref::SubclassOf<T> {
    const PATH: &'static str = "Class";
    type Ffi = ScriptClassId;
}

impl<T: ?Sized + 'static> ToScript for crate::script::class_ref::SubclassOf<T> {
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        Ok(ScriptClassId::new(self.id()))
    }
}

impl<T: ?Sized + 'static> FromScript for crate::script::class_ref::SubclassOf<T> {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        Ok(Self::from_id(ffi.raw()))
    }
}

impl<T: ?Sized + 'static> ScriptArg for crate::script::class_ref::SubclassOf<T> {
    type Repr<'a>
        = ScriptClassId
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        Ok(ScriptClassId::new(self.id()))
    }
}

impl<T: ?Sized + 'static> ScriptReturn for crate::script::class_ref::SubclassOf<T> {
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        Ok(ScriptClassId::new(self.id()))
    }
}

impl<T: ?Sized + 'static> ScriptFrameValue for crate::script::class_ref::SubclassOf<T> {
    fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
        if matches!(
            shape,
            ScriptShape::Object {
                reference: ObjectRefKind::Class,
                ..
            }
        ) {
            Ok(())
        } else {
            Err(shape_mismatch_error("Class", shape))
        }
    }

    fn write_frame_arg(
        &self,
        call: &mut crate::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &ScriptShape,
        _direction: u8,
    ) -> ScriptResult<()> {
        Self::check_frame_shape(shape)?;
        let repr = <Self as ScriptArg>::as_arg(self)?;
        validate_ffi_shape(&repr, shape)?;
        write_object_host_slot(call, offset, repr.raw(), shape)
    }

    fn read_frame_out(
        call: &crate::engine::CallBuffer,
        _index: usize,
        offset: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let id = read_object_host_slot(call, offset, shape)?;
        <Self as FromScript>::from_script(ScriptClassId::new(id))
    }

    fn read_frame_return(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        let offset = return_offset_checked(layout)?;
        Self::read_frame_out(call, 0, offset, shape)
    }

    fn to_frame_raw_value(&self, shape: &ScriptShape) -> ScriptResult<ScriptFrameRawValue> {
        Self::check_frame_shape(shape)?;
        object_frame_raw_value(self.id(), shape)
    }
}

impl<T: ScriptType + ToScript> ToScript for crate::RsArray<T> {
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        self.iter().map(ToScript::to_script).collect()
    }
}

impl<T: ScriptType + FromScript> FromScript for crate::RsArray<T> {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        ffi.into_iter().map(T::from_script).collect()
    }
}

impl<T: ScriptType + ScriptArg> ScriptArg for crate::RsArray<T> {
    type Repr<'a>
        = Vec<<T as ScriptArg>::Repr<'a>>
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        self.iter().map(ScriptArg::as_arg).collect()
    }
}

impl<T: ScriptType + ScriptReturn> ScriptReturn for crate::RsArray<T> {
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        self.into_iter().map(ScriptReturn::into_return).collect()
    }
}

impl<T: ScriptType + crate::RurealKey + ToScript> ToScript for crate::RsSet<T> {
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        self.iter().map(ToScript::to_script).collect()
    }
}

impl<T: ScriptType + crate::RurealKey + FromScript> FromScript for crate::RsSet<T> {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        ffi.into_iter().map(T::from_script).collect()
    }
}

impl<T: ScriptType + crate::RurealKey + ScriptArg> ScriptArg for crate::RsSet<T> {
    type Repr<'a>
        = Vec<<T as ScriptArg>::Repr<'a>>
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        self.iter().map(ScriptArg::as_arg).collect()
    }
}

impl<T: ScriptType + crate::RurealKey + ScriptReturn> ScriptReturn for crate::RsSet<T> {
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        self.into_iter().map(ScriptReturn::into_return).collect()
    }
}

impl<K: ScriptType + crate::RurealKey + ToScript, V: ScriptType + ToScript> ToScript
    for crate::RsMap<K, V>
{
    fn to_script(&self) -> ScriptResult<Self::Ffi> {
        self.iter().map(|(key, value)| Ok((key.to_script()?, value.to_script()?))).collect()
    }
}

impl<K: ScriptType + crate::RurealKey + FromScript, V: ScriptType + FromScript> FromScript
    for crate::RsMap<K, V>
{
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
        ffi.into_iter()
            .map(|(key, value)| Ok((K::from_script(key)?, V::from_script(value)?)))
            .collect()
    }
}

impl<K: ScriptType + crate::RurealKey + ScriptArg, V: ScriptType + ScriptArg> ScriptArg
    for crate::RsMap<K, V>
{
    type Repr<'a>
        = Vec<(<K as ScriptArg>::Repr<'a>, <V as ScriptArg>::Repr<'a>)>
    where
        Self: 'a;

    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
        self.iter().map(|(key, value)| Ok((key.as_arg()?, value.as_arg()?))).collect()
    }
}

impl<K: ScriptType + crate::RurealKey + ScriptReturn, V: ScriptType + ScriptReturn> ScriptReturn
    for crate::RsMap<K, V>
{
    fn into_return(self) -> ScriptResult<Self::Ffi> {
        self.into_iter()
            .map(|(key, value)| Ok((key.into_return()?, value.into_return()?)))
            .collect()
    }
}

fn ensure_param_container(
    call: &crate::engine::CallBuffer,
    index: usize,
    shape: &ScriptShape,
) -> ScriptResult<()> {
    let Some(kinds) = container_slot_kinds(shape)? else {
        return Err(shape_mismatch_error("Container", shape));
    };
    let slot = i32::try_from(index).map_err(|_| {
        ScriptError::new(ScriptErrorCode::InvalidArgument)
            .with_context("container parameter index exceeds i32")
    })?;
    if !call.container_matches(slot, kinds) || !call.is_current() {
        return Err(slot_rejected_error("host rejected container parameter slot", "Container"));
    }
    Ok(())
}

fn ensure_return_container(
    call: &crate::engine::CallBuffer,
    layout: &crate::engine::FunctionLayout,
    shape: &ScriptShape,
) -> ScriptResult<()> {
    let Some(kinds) = container_slot_kinds(shape)? else {
        return Err(shape_mismatch_error("Container", shape));
    };
    if !call.return_readable(layout) || !call.container_matches(-1, kinds) || !call.is_current() {
        return Err(slot_rejected_error("host rejected container return slot", "Container"));
    }
    Ok(())
}

impl<T: ScriptFrameValue> ScriptFrameValue for crate::RsArray<T> {
    // RsArray has no key constraint; bounds stay limited to frame value support.
    fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
        let ScriptShape::Array(inner) = shape else {
            return Err(shape_mismatch_error("Array", shape));
        };
        T::check_frame_shape(inner)
    }

    fn write_frame_arg(
        &self,
        call: &mut crate::engine::CallBuffer,
        index: usize,
        _offset: i32,
        shape: &ScriptShape,
        _direction: u8,
    ) -> ScriptResult<()> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Array(inner) = shape else {
            return Err(shape_mismatch_error("Array", shape));
        };
        let length = i32::try_from(self.len()).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("array length exceeds i32")
        })?;
        if !call.resize_param_array(index, length) {
            return Err(slot_rejected_error("host rejected array parameter resize", "Array"));
        }
        for (entry, value) in self.iter().enumerate() {
            let entry = i32::try_from(entry).map_err(|_| {
                ScriptError::new(ScriptErrorCode::InvalidArgument)
                    .with_context("array entry index exceeds i32")
            })?;
            value.write_array_element(call, index, entry, inner)?;
        }
        if !call.is_current() {
            return Err(slot_rejected_error(
                "call frame became stale while writing array",
                "Array",
            ));
        }
        Ok(())
    }

    fn read_frame_out(
        call: &crate::engine::CallBuffer,
        index: usize,
        _offset: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Array(inner) = shape else {
            return Err(shape_mismatch_error("Array", shape));
        };
        ensure_param_container(call, index, shape)?;
        let length = call
            .param_array_length_checked(index)
            .ok_or_else(|| slot_read_error("host failed to read array length", "Array"))?;
        let count = usize::try_from(length)
            .map_err(|_| slot_read_error("host returned a negative array length", "Array"))?;
        let mut values = Self::new();
        for entry in 0..count {
            let entry = i32::try_from(entry)
                .map_err(|_| slot_read_error("array entry index exceeds i32", "Array"))?;
            values.push(T::read_array_element(call, index, entry, inner)?);
        }
        if !call.is_current() {
            return Err(slot_read_error("call frame became stale while reading array", "Array"));
        }
        Ok(values)
    }

    fn read_frame_return(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Array(inner) = shape else {
            return Err(shape_mismatch_error("Array", shape));
        };
        ensure_return_container(call, layout, shape)?;
        let length = call
            .return_array_length_checked(layout)
            .ok_or_else(|| slot_read_error("host failed to read array return length", "Array"))?;
        let count = usize::try_from(length).map_err(|_| {
            slot_read_error("host returned a negative array return length", "Array")
        })?;
        let mut values = Self::new();
        for entry in 0..count {
            let entry = i32::try_from(entry)
                .map_err(|_| slot_read_error("array return entry index exceeds i32", "Array"))?;
            values.push(T::read_return_array_element(call, layout, entry, inner)?);
        }
        if !call.is_current() {
            return Err(slot_read_error(
                "call frame became stale while reading array return",
                "Array",
            ));
        }
        Ok(values)
    }
}

impl<T: ScriptFrameValue + crate::RurealKey> ScriptFrameValue for crate::RsSet<T> {
    fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
        let ScriptShape::Set(inner) = shape else {
            return Err(shape_mismatch_error("Set", shape));
        };
        T::check_frame_shape(inner)
    }

    fn write_frame_arg(
        &self,
        call: &mut crate::engine::CallBuffer,
        index: usize,
        _offset: i32,
        shape: &ScriptShape,
        _direction: u8,
    ) -> ScriptResult<()> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Set(inner) = shape else {
            return Err(shape_mismatch_error("Set", shape));
        };
        if !call.clear_param_set(index) {
            return Err(slot_rejected_error("host rejected set parameter clear", "Set"));
        }
        for value in self.iter() {
            let raw = value.to_frame_raw_value(inner)?;
            let script = raw.as_script_value();
            // SAFETY: `script` borrows `raw`, which stays alive through the host call.
            if !unsafe { call.add_param_set_value(index, &script) } || !call.is_current() {
                return Err(slot_rejected_error("host rejected set element write", "Set"));
            }
        }
        Ok(())
    }

    fn read_frame_out(
        call: &crate::engine::CallBuffer,
        index: usize,
        _offset: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Set(inner) = shape else {
            return Err(shape_mismatch_error("Set", shape));
        };
        ensure_param_container(call, index, shape)?;
        let length = call
            .param_set_length_checked(index)
            .ok_or_else(|| slot_read_error("host failed to read set length", "Set"))?;
        let count = usize::try_from(length)
            .map_err(|_| slot_read_error("host returned a negative set length", "Set"))?;
        let mut values = Self::new();
        for entry in 0..count {
            let entry = i32::try_from(entry)
                .map_err(|_| slot_read_error("set entry index exceeds i32", "Set"))?;
            let _ = values.insert(T::read_set_element(call, index, entry, inner)?);
        }
        if !call.is_current() {
            return Err(slot_read_error("call frame became stale while reading set", "Set"));
        }
        Ok(values)
    }

    fn read_frame_return(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Set(inner) = shape else {
            return Err(shape_mismatch_error("Set", shape));
        };
        ensure_return_container(call, layout, shape)?;
        let length = call
            .return_set_length_checked(layout)
            .ok_or_else(|| slot_read_error("host failed to read set return length", "Set"))?;
        let count = usize::try_from(length)
            .map_err(|_| slot_read_error("host returned a negative set return length", "Set"))?;
        let mut values = Self::new();
        for entry in 0..count {
            let entry = i32::try_from(entry)
                .map_err(|_| slot_read_error("set return entry index exceeds i32", "Set"))?;
            let _ = values.insert(T::read_return_set_element(call, layout, entry, inner)?);
        }
        if !call.is_current() {
            return Err(slot_read_error("call frame became stale while reading set return", "Set"));
        }
        Ok(values)
    }
}

impl<K: ScriptFrameValue + crate::RurealKey, V: ScriptFrameValue> ScriptFrameValue
    for crate::RsMap<K, V>
{
    fn check_frame_shape(shape: &ScriptShape) -> ScriptResult<()> {
        let ScriptShape::Map {
            key,
            value,
        } = shape
        else {
            return Err(shape_mismatch_error("Map", shape));
        };
        K::check_frame_shape(key)?;
        V::check_frame_shape(value)
    }

    fn write_frame_arg(
        &self,
        call: &mut crate::engine::CallBuffer,
        index: usize,
        _offset: i32,
        shape: &ScriptShape,
        _direction: u8,
    ) -> ScriptResult<()> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Map {
            key,
            value,
        } = shape
        else {
            return Err(shape_mismatch_error("Map", shape));
        };
        if !call.clear_param_map(index) {
            return Err(slot_rejected_error("host rejected map parameter clear", "Map"));
        }
        for (key_value, value_value) in self.iter() {
            let key_raw = key_value.to_frame_raw_value(key)?;
            let value_raw = value_value.to_frame_raw_value(value)?;
            let key_script = key_raw.as_script_value();
            let value_script = value_raw.as_script_value();
            // SAFETY: Both script values borrow their raw owners for this host call.
            if !unsafe { call.add_param_map_value(index, &key_script, &value_script) }
                || !call.is_current()
            {
                return Err(slot_rejected_error("host rejected map entry write", "Map"));
            }
        }
        Ok(())
    }

    fn read_frame_out(
        call: &crate::engine::CallBuffer,
        index: usize,
        _offset: i32,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Map {
            key,
            value,
        } = shape
        else {
            return Err(shape_mismatch_error("Map", shape));
        };
        ensure_param_container(call, index, shape)?;
        let length = call
            .param_map_length_checked(index)
            .ok_or_else(|| slot_read_error("host failed to read map length", "Map"))?;
        let count = usize::try_from(length)
            .map_err(|_| slot_read_error("host returned a negative map length", "Map"))?;
        let mut values = Self::new();
        for entry in 0..count {
            let entry = i32::try_from(entry)
                .map_err(|_| slot_read_error("map entry index exceeds i32", "Map"))?;
            let key_value = K::read_map_key_element(call, index, entry, key)?;
            let value_value = V::read_map_value_element(call, index, entry, value)?;
            let _ = values.insert(key_value, value_value);
        }
        if !call.is_current() {
            return Err(slot_read_error("call frame became stale while reading map", "Map"));
        }
        Ok(values)
    }

    fn read_frame_return(
        call: &crate::engine::CallBuffer,
        layout: &crate::engine::FunctionLayout,
        shape: &ScriptShape,
    ) -> ScriptResult<Self> {
        Self::check_frame_shape(shape)?;
        let ScriptShape::Map {
            key,
            value,
        } = shape
        else {
            return Err(shape_mismatch_error("Map", shape));
        };
        ensure_return_container(call, layout, shape)?;
        let length = call
            .return_map_length_checked(layout)
            .ok_or_else(|| slot_read_error("host failed to read map return length", "Map"))?;
        let count = usize::try_from(length)
            .map_err(|_| slot_read_error("host returned a negative map return length", "Map"))?;
        let mut values = Self::new();
        for entry in 0..count {
            let entry = i32::try_from(entry)
                .map_err(|_| slot_read_error("map return entry index exceeds i32", "Map"))?;
            let key_value = K::read_return_map_key_element(call, layout, entry, key)?;
            let value_value = V::read_return_map_value_element(call, layout, entry, value)?;
            let _ = values.insert(key_value, value_value);
        }
        if !call.is_current() {
            return Err(slot_read_error("call frame became stale while reading map return", "Map"));
        }
        Ok(values)
    }
}

fn contextualize_frame_error(
    error: ScriptError,
    plan: &TypedCallPlan,
    member: &'static str,
) -> ScriptError {
    let detail = error.context().map(|context| context.message.clone()).unwrap_or_default();
    let message = if detail.is_empty() {
        format!("call {}::{} member '{member}' failed", plan.class_path, plan.function_name)
    } else {
        format!(
            "call {}::{} member '{member}' failed: {detail}",
            plan.class_path, plan.function_name
        )
    };
    error.with_target(plan.class_path, member).with_context(message)
}

/// 类型化调用帧桥接：校验静态计划、按计划预检容器槽并读写宿主参数与返回槽。
///
/// 宿主槽位仍由 [`crate::engine::CallBuffer`] 的宿主布局访问器读写；本桥不把
/// `FString`/容器等宿主存储重解释为核心 `ScriptFfi` 槽位。
pub struct TypedCallFrame {
    call: crate::engine::CallBuffer,
    layout: crate::engine::FunctionLayout,
    plan: &'static TypedCallPlan,
}

impl TypedCallFrame {
    /// 校验计划、布局契约与容器预检，然后分配宿主参数帧。
    pub fn begin(
        layout: &crate::engine::FunctionLayout,
        plan: &'static TypedCallPlan,
    ) -> ScriptResult<Self> {
        plan.validate()?;
        let target = plan.class_path;
        let member = plan.function_name;
        if layout.class_name() != target || layout.function_name() != member {
            return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
                .with_context(format!(
                    "call plan {}::{} does not match layout {}::{}",
                    target,
                    member,
                    layout.class_name(),
                    layout.function_name()
                ))
                .with_target(target, member));
        }
        if layout.parameter_count() != plan.params.len() {
            return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
                .with_context(format!(
                    "call plan has {} parameters but layout has {}",
                    plan.params.len(),
                    layout.parameter_count()
                ))
                .with_target(target, member));
        }
        if (layout.return_offset() >= 0) != plan.output.is_some() {
            return Err(ScriptError::new(ScriptErrorCode::TypeMismatch)
                .with_context("call plan return presence does not match layout")
                .with_target(target, member));
        }
        let mut checks = Vec::new();
        for (index, param) in plan.params.iter().enumerate() {
            if let Some(kinds) = container_slot_kinds(param.shape)
                .map_err(|error| contextualize_frame_error(error, plan, param.name))?
            {
                let slot = i32::try_from(index).map_err(|_| {
                    ScriptError::new(ScriptErrorCode::InvalidArgument)
                        .with_context("call plan parameter index exceeds i32")
                        .with_target(target, param.name)
                })?;
                checks.push((slot, kinds));
            }
        }
        if let Some(output) = plan.output
            && let Some(kinds) = container_slot_kinds(output)
                .map_err(|error| contextualize_frame_error(error, plan, member))?
        {
            checks.push((-1, kinds));
        }
        let call = if checks.is_empty() {
            crate::engine::CallBuffer::new(layout)
        } else {
            crate::engine::CallBuffer::new_with_containers(layout, &checks)
        };
        let call = call.ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::Rejected)
                .with_context(format!("host rejected typed call frame for {target}::{member}"))
                .with_target(target, member)
        })?;
        Ok(Self {
            call,
            layout: *layout,
            plan,
        })
    }

    /// 静态调用计划。
    pub const fn plan(&self) -> &'static TypedCallPlan {
        self.plan
    }

    /// 已校验的反射布局。
    pub const fn layout(&self) -> &crate::engine::FunctionLayout {
        &self.layout
    }

    /// 底层宿主帧传输的只读视图。
    pub const fn call(&self) -> &crate::engine::CallBuffer {
        &self.call
    }

    /// 底层宿主帧传输的可变视图。
    pub fn call_mut(&mut self) -> &mut crate::engine::CallBuffer {
        &mut self.call
    }

    fn param(&self, index: usize) -> ScriptResult<TypedParamPlan> {
        self.plan.params.get(index).copied().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context(format!(
                    "call plan parameter index {index} is out of range for {}::{}",
                    self.plan.class_path, self.plan.function_name
                ))
                .with_target(self.plan.class_path, self.plan.function_name)
        })
    }

    /// 按计划形状写入一个输入/引用参数。
    pub fn write_arg<T: ScriptFrameValue + ?Sized>(
        &mut self,
        index: usize,
        value: &T,
    ) -> ScriptResult<()> {
        let plan = self.plan;
        let param = self.param(index)?;
        if param.direction == sys::PARAM_DIRECTION_OUT {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context(format!(
                    "parameter '{}' is pure out and cannot be written as an input",
                    param.name
                ))
                .with_target(plan.class_path, param.name));
        }
        T::check_frame_shape(param.shape)
            .map_err(|error| contextualize_frame_error(error, plan, param.name))?;
        let offset = self.layout.offset(index);
        if offset < 0 {
            return Err(contextualize_frame_error(
                ScriptError::new(ScriptErrorCode::InvalidArgument)
                    .with_context("layout has no slot for parameter"),
                plan,
                param.name,
            ));
        }
        T::write_frame_arg(value, &mut self.call, index, offset, param.shape, param.direction)
            .map_err(|error| contextualize_frame_error(error, plan, param.name))
    }

    /// 写入借用的字符串参数。
    pub fn write_str_arg(&mut self, index: usize, value: &str) -> ScriptResult<()> {
        let plan = self.plan;
        let param = self.param(index)?;
        if param.direction == sys::PARAM_DIRECTION_OUT {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context(format!(
                    "parameter '{}' is pure out and cannot be written as an input",
                    param.name
                ))
                .with_target(plan.class_path, param.name));
        }
        if !matches!(param.shape, ScriptShape::String(_)) {
            return Err(contextualize_frame_error(
                shape_mismatch_error("String", param.shape),
                plan,
                param.name,
            ));
        }
        let offset = self.layout.offset(index);
        if offset < 0 {
            return Err(contextualize_frame_error(
                ScriptError::new(ScriptErrorCode::InvalidArgument)
                    .with_context("layout has no slot for parameter"),
                plan,
                param.name,
            ));
        }
        let repr = ScriptStr::new(value);
        validate_ffi_shape(&repr, param.shape)
            .map_err(|error| contextualize_frame_error(error, plan, param.name))?;
        write_string_host_slot(&mut self.call, offset, value, param.shape)
            .map_err(|error| contextualize_frame_error(error, plan, param.name))
    }

    /// 读取一个 Out/InOut 参数槽。
    pub fn read_out<T: ScriptFrameValue>(&self, index: usize) -> ScriptResult<T> {
        let plan = self.plan;
        let param = self.param(index)?;
        if !matches!(param.direction, sys::PARAM_DIRECTION_OUT | sys::PARAM_DIRECTION_INOUT) {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context(format!(
                    "parameter '{}' does not publish an output value",
                    param.name
                ))
                .with_target(plan.class_path, param.name));
        }
        T::check_frame_shape(param.shape)
            .map_err(|error| contextualize_frame_error(error, plan, param.name))?;
        let offset = self.layout.offset(index);
        if offset < 0 {
            return Err(contextualize_frame_error(
                ScriptError::new(ScriptErrorCode::InvalidArgument)
                    .with_context("layout has no slot for output parameter"),
                plan,
                param.name,
            ));
        }
        T::read_frame_out(&self.call, index, offset, param.shape)
            .map_err(|error| contextualize_frame_error(error, plan, param.name))
    }

    /// 读取返回值槽。
    pub fn read_return<T: ScriptFrameValue>(&self) -> ScriptResult<T> {
        let plan = self.plan;
        let shape = plan.output.ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context(format!(
                    "call {}::{} has no typed return shape",
                    plan.class_path, plan.function_name
                ))
                .with_target(plan.class_path, plan.function_name)
        })?;
        T::check_frame_shape(shape)
            .map_err(|error| contextualize_frame_error(error, plan, plan.function_name))?;
        let offset = self.layout.return_offset();
        if offset < 0 {
            return Err(contextualize_frame_error(
                ScriptError::new(ScriptErrorCode::InvalidArgument)
                    .with_context("layout has no return slot"),
                plan,
                plan.function_name,
            ));
        }
        T::read_frame_return(&self.call, &self.layout, shape)
            .map_err(|error| contextualize_frame_error(error, plan, plan.function_name))
    }

    /// 确认返回槽与当前帧仍可发布。
    pub fn ensure_return_readable(&self) -> ScriptResult<()> {
        if self.call.return_readable(&self.layout) && self.call.is_current() {
            return Ok(());
        }
        Err(ScriptError::new(ScriptErrorCode::Rejected)
            .with_context(format!(
                "call {}::{} return slot is unreadable or frame is stale",
                self.plan.class_path, self.plan.function_name
            ))
            .with_target(self.plan.class_path, self.plan.function_name))
    }

    fn finish_invoke(&self, ok: bool) -> ScriptResult<()> {
        if ok && self.call.is_current() {
            return Ok(());
        }
        Err(ScriptError::new(ScriptErrorCode::InvocationFailed)
            .with_context(format!(
                "host rejected call {}::{}",
                self.plan.class_path, self.plan.function_name
            ))
            .with_target(self.plan.class_path, self.plan.function_name))
    }

    /// 以类默认对象为上下文分派静态函数。
    pub fn invoke_static(&mut self) -> ScriptResult<()> {
        let ok = self.call.invoke_static(&self.layout);
        self.finish_invoke(ok)
    }

    /// 在对象实例上分派函数。
    pub fn invoke_instance(&mut self, context: crate::engine::ObjectPtr) -> ScriptResult<()> {
        let ok = self.call.invoke_instance(context, &self.layout);
        self.finish_invoke(ok)
    }

    /// 经事件路由分派函数。
    pub fn invoke_event(&mut self, context: crate::engine::ObjectPtr) -> ScriptResult<()> {
        let ok = self.call.invoke_event(context, &self.layout);
        self.finish_invoke(ok)
    }

    /// 经 RPC 路由分派函数。
    pub fn invoke_rpc(&mut self, context: crate::engine::ObjectPtr) -> ScriptResult<()> {
        let ok = self.call.invoke_rpc(context, &self.layout);
        self.finish_invoke(ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ScriptResult;

    #[repr(align(8))]
    struct Slot {
        bytes: [u8; 256],
    }

    impl Slot {
        fn new() -> Self {
            Self {
                bytes: [0u8; 256],
            }
        }

        fn len(&self) -> usize {
            self.bytes.len()
        }

        fn as_ptr(&self) -> *const c_void {
            self.bytes.as_ptr().cast::<c_void>()
        }

        fn as_mut_ptr(&mut self) -> *mut c_void {
            self.bytes.as_mut_ptr().cast::<c_void>()
        }

        fn bytes(&self) -> &[u8] {
            &self.bytes
        }
    }

    fn ctx_for(size: usize) -> CallContext {
        CallContext::new().with_slot_size(size)
    }

    fn round_trip<T>(value: T) -> T
    where
        T: ToScript + FromScript + PartialEq + core::fmt::Debug,
        T::Ffi: PartialEq + core::fmt::Debug,
    {
        let expected = value.to_script().expect("to_script");
        let size = expected.encoded_size();
        let mut slot = Slot::new();
        let ctx = ctx_for(size);
        // SAFETY: 槽位按 8 字节对齐，`ctx` 精确描述编码容量。
        unsafe { expected.clone_to_ptr(slot.as_mut_ptr(), &ctx).expect("clone_to_ptr") };
        // SAFETY: 槽位内存可读且容量由 `ctx` 描述。
        let decoded =
            unsafe { T::Ffi::from_ptr(slot.as_ptr(), &ctx).expect("from_ptr after clone_to_ptr") };
        assert_eq!(decoded, expected);
        let restored = T::from_script(decoded).expect("from_script");
        assert_eq!(restored, value);

        let owned = value.to_script().expect("to_script");
        let mut owned_slot = Slot::new();
        // SAFETY: 槽位按 8 字节对齐，`ctx` 精确描述编码容量。
        unsafe { owned.into_ptr(owned_slot.as_mut_ptr(), &ctx).expect("into_ptr") };
        // SAFETY: 槽位内存可读且容量由 `ctx` 描述。
        let decoded = unsafe {
            T::Ffi::from_ptr(owned_slot.as_ptr(), &ctx).expect("from_ptr after into_ptr")
        };
        let restored = T::from_script(decoded).expect("from_script");
        assert_eq!(restored, value);
        restored
    }

    #[test]
    fn shapes_report_core_types_without_heap() {
        assert_eq!(<i32 as ScriptType>::shape(), &ScriptShape::scalar(ScalarKind::Int32));
        assert_eq!(
            <Option<i32> as ScriptType>::shape(),
            &ScriptShape::Optional(<i32 as ScriptType>::shape())
        );
        assert_eq!(
            <Vec<String> as ScriptType>::shape(),
            &ScriptShape::Array(<String as ScriptType>::shape())
        );
        assert_eq!(<String as ScriptType>::shape(), &ScriptShape::string(StringEncoding::Utf8));
        assert_eq!(
            <(i32, bool) as ScriptType>::shape(),
            &ScriptShape::Tuple2(<i32 as ScriptType>::shape(), <bool as ScriptType>::shape())
        );
        assert_eq!(<i32 as ScriptType>::PATH, "Int32");
        assert_eq!(<Vec<i32> as ScriptType>::PATH, "Array");
        assert!(!ScriptShape::unsupported("Example.Region", "unsupported").is_supported());
        assert!(<bool as ScriptType>::shape().is_supported());
    }

    #[test]
    fn scalar_shapes_and_slot_layout() {
        assert_eq!(<bool as ScriptType>::shape(), &ScriptShape::Scalar(ScalarKind::Bool));
        assert_eq!(<f64 as ScriptType>::shape(), &ScriptShape::Scalar(ScalarKind::Double));
        assert_eq!(
            <() as ScriptType>::shape(),
            &ScriptShape::struct_type("Unit", Some(0), Some(1), true)
        );

        let mut slot = Slot::new();
        let ctx = ctx_for(slot.len());
        // SAFETY: 槽位可写且容量由 `ctx` 描述。
        unsafe { 0x1234_5678i32.into_ptr(slot.as_mut_ptr(), &ctx).expect("into_ptr") };
        assert_eq!(&slot.bytes()[..4], &[0x78, 0x56, 0x34, 0x12]);
    }

    #[test]
    fn scalar_round_trips() {
        round_trip(false);
        round_trip(true);
        round_trip(i8::MIN);
        round_trip(i16::MAX);
        round_trip(i32::MIN);
        round_trip(i64::MIN);
        round_trip(u8::MAX);
        round_trip(u16::MAX);
        round_trip(u32::MAX);
        round_trip(u64::MAX);
        round_trip(1.5f32);
        round_trip(-2.25f64);
        round_trip(());
    }

    #[test]
    fn string_and_container_round_trips() {
        round_trip(String::new());
        round_trip(String::from("hello"));
        round_trip(String::from("边界文本 🚀"));
        round_trip(Some(42i32));
        round_trip(None::<String>);
        round_trip(Some(String::from("nested")));
        round_trip(Vec::<i32>::new());
        round_trip(vec![1i32, -2, 3]);
        round_trip(vec![String::from("a"), String::from("界")]);
        round_trip((7i32, String::from("tuple")));
    }

    #[test]
    fn borrowed_arg_repr_writes_slot_without_cloning() {
        let text = String::from("borrowed");
        let arg = text.as_arg().expect("as_arg");
        assert_eq!(arg.as_str(), "borrowed");
        assert!(core::ptr::eq(arg.as_str().as_ptr(), text.as_ptr()));

        let mut slot = Slot::new();
        let ctx = ctx_for(slot.len());
        // SAFETY: 槽位可写且容量由 `ctx` 描述。
        unsafe { arg.into_ptr(slot.as_mut_ptr(), &ctx).expect("arg into_ptr") };
        // SAFETY: 槽位可读且容量由 `ctx` 描述。
        let decoded = unsafe { String::from_ptr(slot.as_ptr(), &ctx).expect("decode string") };
        assert_eq!(decoded, text);

        // SAFETY: 借用表示不读取槽位，错误在验证数据前返回。
        let err = unsafe { ScriptStr::<'static>::from_ptr(slot.as_ptr(), &ctx) }
            .expect_err("borrowed string is write-only");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);
    }

    #[test]
    fn arg_and_return_direction_helpers() {
        let value = 12i32;
        assert_eq!(value.as_arg().expect("as_arg"), 12);
        assert_eq!(value.into_return().expect("into_return"), 12);

        let text = String::from("owned");
        let returned = text.into_return().expect("into_return");
        assert_eq!(returned, "owned");

        let optional = Some(5i32);
        let repr = optional.as_arg().expect("option as_arg");
        assert_eq!(repr, Some(5));
        assert_eq!(optional.into_return().expect("option into_return"), Some(5));
    }

    #[test]
    fn slot_contract_errors_are_explicit() {
        let ctx = CallContext::new();
        // SAFETY: 空指针不指向内存，契约校验应直接返回错误。
        let null_err = unsafe { <i32 as ScriptFfi>::from_ptr(ptr::null(), &ctx) }
            .expect_err("null pointer must fail");
        assert_eq!(null_err.code(), ScriptErrorCode::InvalidArgument);
        // SAFETY: 同上。
        let null_err =
            unsafe { 1i32.into_ptr(ptr::null_mut(), &ctx) }.expect_err("null pointer must fail");
        assert_eq!(null_err.code(), ScriptErrorCode::InvalidArgument);

        let mut slot = Slot::new();
        let misaligned = slot.bytes.as_mut_ptr().wrapping_add(1).cast::<c_void>();
        let ctx = ctx_for(slot.len() - 1);
        // SAFETY: 指针在槽位范围内但未按 4 字节对齐，契约校验应拒绝。
        let err = unsafe { <i32 as ScriptFfi>::from_ptr(misaligned.cast_const(), &ctx) }
            .expect_err("misaligned pointer must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);
        // SAFETY: 指针在槽位范围内但未按 4 字节对齐，契约校验应拒绝。
        let err =
            unsafe { 7i32.into_ptr(misaligned, &ctx) }.expect_err("misaligned pointer must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);

        let small_ctx = ctx_for(2);
        // SAFETY: 槽位有效但上下文声明容量不足，写入应被拒绝。
        let err = unsafe { 7i32.into_ptr(slot.as_mut_ptr(), &small_ctx) }
            .expect_err("small slot must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);
        // SAFETY: 同上，读取应被拒绝。
        let err = unsafe { <i32 as ScriptFfi>::from_ptr(slot.as_ptr(), &small_ctx) }
            .expect_err("small slot must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);

        let string_ctx = ctx_for(3);
        // SAFETY: 槽位有效但上下文声明容量不足。
        let err = unsafe { String::from("ab").into_ptr(slot.as_mut_ptr(), &string_ctx) }
            .expect_err("small string slot must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);

        let missing_size = CallContext::new();
        // SAFETY: 槽位可写，调用方按契约提供足够空间。
        unsafe { String::from("hello").into_ptr(slot.as_mut_ptr(), &missing_size).unwrap() };
        // SAFETY: 槽位可读，但缺少容量信息时变长解码应返回错误。
        let err = unsafe { String::from_ptr(slot.as_ptr(), &missing_size) }
            .expect_err("variable decoding requires slot size");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);

        let ctx = CallContext::new().with_slot_size(slot.len()).with_expected(FfiType::Bool);
        // SAFETY: 槽位有效，期望类型不匹配应返回错误。
        let err = unsafe { 1i32.into_ptr(slot.as_mut_ptr(), &ctx) }
            .expect_err("expected type mismatch must fail");
        assert_eq!(err.code(), ScriptErrorCode::TypeMismatch);
    }

    #[test]
    fn malformed_slot_payloads_return_conversion_failures() {
        let mut slot = Slot::new();
        slot.bytes[0] = 2;
        let ctx = ctx_for(1);
        // SAFETY: 槽位可读，字节 2 不是合法布尔编码。
        let err = unsafe { bool::from_ptr(slot.as_ptr(), &ctx) }
            .expect_err("invalid bool byte must fail");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);

        slot.bytes.fill(0);
        slot.bytes[0] = 2;
        // SAFETY: 槽位可读，标签 2 不是合法可选标签。
        let err = unsafe { Option::<i32>::from_ptr(slot.as_ptr(), &ctx) }
            .expect_err("invalid option tag must fail");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);

        let ctx = ctx_for(4);
        slot.bytes[..4].copy_from_slice(&10u32.to_le_bytes());
        // SAFETY: 槽位可读，头部声明长度超过槽位容量。
        let err = unsafe { String::from_ptr(slot.as_ptr(), &ctx) }
            .expect_err("string length beyond slot must fail");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);

        let ctx = ctx_for(6);
        slot.bytes[..4].copy_from_slice(&2u32.to_le_bytes());
        slot.bytes[4] = 0xff;
        slot.bytes[5] = 0xfe;
        // SAFETY: 槽位可读，载荷不是合法 UTF-8。
        let err =
            unsafe { String::from_ptr(slot.as_ptr(), &ctx) }.expect_err("invalid UTF-8 must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidUtf8);

        let mut slot = Slot::new();
        let ctx = ctx_for(slot.len());
        // SAFETY: 槽位可写且容量充足。
        let err = unsafe { String::from("a\0b").into_ptr(slot.as_mut_ptr(), &ctx) }
            .expect_err("embedded NUL must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidUtf8);

        let ctx = ctx_for(4);
        slot.bytes[..4].copy_from_slice(&5u32.to_le_bytes());
        // SAFETY: 槽位可读，数量超过可用帧容量。
        let err = unsafe { Vec::<i32>::from_ptr(slot.as_ptr(), &ctx) }
            .expect_err("vector count beyond slot must fail");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);

        let ctx = ctx_for(8);
        slot.bytes[..4].copy_from_slice(&1u32.to_le_bytes());
        slot.bytes[4..8].copy_from_slice(&4u32.to_le_bytes());
        // SAFETY: 槽位可读，帧载荷被截断。
        let err = unsafe { Vec::<i32>::from_ptr(slot.as_ptr(), &ctx) }
            .expect_err("truncated vector frame must fail");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);
    }

    #[derive(Debug, PartialEq, Eq)]
    struct Health(i32);

    impl sealed::Sealed for Health {}

    impl sealed::ShapeProvider for Health {
        const SHAPE: ScriptShape = ScriptShape::Scalar(ScalarKind::Int32);
    }

    impl ScriptType for Health {
        const PATH: &'static str = "Example.Health";
        type Ffi = i32;
    }

    impl ToScript for Health {
        fn to_script(&self) -> ScriptResult<i32> {
            Ok(self.0)
        }
    }

    impl FromScript for Health {
        fn from_script(ffi: i32) -> ScriptResult<Self> {
            if ffi < 0 {
                return Err(conversion_error("health cannot be negative"));
            }
            Ok(Self(ffi))
        }
    }

    impl ScriptArg for Health {
        type Repr<'a> = i32;

        fn as_arg<'a>(&'a self) -> ScriptResult<i32> {
            Ok(self.0)
        }
    }

    impl ScriptReturn for Health {
        fn into_return(self) -> ScriptResult<i32> {
            Ok(self.0)
        }
    }

    #[test]
    fn open_conversion_traits_support_generated_or_user_types() {
        let health = Health(25);
        assert_eq!(health.to_script().expect("to_script"), 25);
        assert_eq!(Health::from_script(25).expect("from_script"), health);
        assert_eq!(health.as_arg().expect("as_arg"), 25);
        assert_eq!(Health(10).into_return().expect("into_return"), 10);

        let err = Health::from_script(-1).expect_err("negative health must fail");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);
        assert_eq!(Health::shape(), &ScriptShape::scalar(ScalarKind::Int32));
        assert_eq!(Health::PATH, "Example.Health");
    }

    struct ManualMeta;

    impl ScriptTypeMeta for ManualMeta {
        const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;
        const PATH: &'static str = "/Script/Example.ManualMeta";
        const PATH_PTR: *const c_char = c"/Script/Example.ManualMeta".as_ptr();
    }

    static MANUAL_DESCRIPTOR: crate::script::descriptor::TypeDescriptor =
        crate::script::descriptor::TypeDescriptor::new(
            <ManualMeta as ScriptTypeMeta>::KIND,
            <ManualMeta as ScriptTypeMeta>::PATH_PTR,
        );

    #[test]
    fn script_type_meta_constants_work_in_static_descriptors() {
        assert_eq!(<ManualMeta as ScriptTypeMeta>::KIND, sys::SCRIPT_TYPE_STRUCT);
        assert_eq!(<ManualMeta as ScriptTypeMeta>::PATH, "/Script/Example.ManualMeta");
        // SAFETY: PATH_PTR points to a static NUL-terminated literal.
        let path = unsafe { core::ffi::CStr::from_ptr(<ManualMeta as ScriptTypeMeta>::PATH_PTR) };
        assert_eq!(path.to_str().expect("utf-8 path"), "/Script/Example.ManualMeta");
        assert_eq!(MANUAL_DESCRIPTOR.as_raw().kind, sys::SCRIPT_TYPE_STRUCT);
        assert!(!MANUAL_DESCRIPTOR.as_raw().type_path.is_null());

        assert_eq!(<UntypedObject as ScriptTypeMeta>::KIND, sys::SCRIPT_TYPE_OBJECT);
        assert_eq!(
            <crate::GameplayTag as ScriptTypeMeta>::PATH,
            "/Script/GameplayTags.GameplayTag"
        );
        assert_eq!(<crate::EEndPlayReason as ScriptTypeMeta>::KIND, sys::SCRIPT_TYPE_ENUM);
    }

    mod codegen_style {
        use super::super::__generated::{Sealed, ShapeProvider};
        use super::*;

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct CodegenEnum(pub u8);

        impl Sealed for CodegenEnum {}

        impl ShapeProvider for CodegenEnum {
            const SHAPE: ScriptShape =
                ScriptShape::enumeration("/Script/Test.CodegenEnum", ScalarKind::Uint8, false);
        }

        impl ScriptType for CodegenEnum {
            const PATH: &'static str = "/Script/Test.CodegenEnum";
            type Ffi = u8;
        }

        impl ToScript for CodegenEnum {
            fn to_script(&self) -> ScriptResult<u8> {
                Ok(self.0)
            }
        }

        impl FromScript for CodegenEnum {
            fn from_script(ffi: u8) -> ScriptResult<Self> {
                Ok(Self(ffi))
            }
        }
    }

    #[test]
    fn hidden_generated_path_supports_codegen_style_impls() {
        use codegen_style::CodegenEnum;
        let value = CodegenEnum(200);
        assert_eq!(value.to_script().expect("to_script"), 200);
        assert_eq!(CodegenEnum::from_script(200).expect("from_script"), value);
        assert_eq!(CodegenEnum::PATH, "/Script/Test.CodegenEnum");
        assert_eq!(
            CodegenEnum::shape(),
            &ScriptShape::enumeration("/Script/Test.CodegenEnum", ScalarKind::Uint8, false)
        );
        assert_eq!(shape_of::<CodegenEnum>(), CodegenEnum::shape());
    }

    #[test]
    fn object_id_ffi_wrappers_validate_slots_and_round_trip() {
        let mut slot = Slot::new();
        let ctx = ctx_for(slot.len());
        let id = ScriptObjectId::new(0x0102_0304_0506_0708);
        assert_eq!(ScriptObjectId::ffi_type(), FfiType::ObjectId(ObjectRefKind::Object));
        // SAFETY: the slot is aligned and large enough for the 8-byte id.
        unsafe { id.clone_to_ptr(slot.as_mut_ptr(), &ctx).expect("write id") };
        // SAFETY: the slot contains the bytes written above.
        let decoded = unsafe { ScriptObjectId::from_ptr(slot.as_ptr(), &ctx).expect("read id") };
        assert_eq!(decoded, id);
        assert!(!decoded.is_null());
        assert_eq!(ScriptInterfaceId::ffi_type(), FfiType::ObjectId(ObjectRefKind::Interface));
        // SAFETY: a null pointer is rejected before reading.
        let err = unsafe { ScriptInterfaceId::from_ptr(ptr::null(), &ctx) }
            .expect_err("null slot must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);
        let misaligned = slot.as_ptr().wrapping_add(3);
        // SAFETY: pointer is unaligned but still inside the slot; validation rejects it.
        let err = unsafe { ScriptObjectId::from_ptr(misaligned, &ctx) }
            .expect_err("misaligned slot must fail");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);
    }

    #[test]
    fn struct_slot_validation_checks_alignment_and_capacity() {
        #[repr(C, align(8))]
        struct Pair {
            first: u32,
            second: u32,
        }
        let mut slot = Slot::new();
        let size = core::mem::size_of::<Pair>();
        let align = core::mem::align_of::<Pair>();
        let ctx = ctx_for(slot.len());
        // SAFETY: the slot is aligned and large enough.
        unsafe {
            validate_struct_slot(slot.as_mut_ptr(), &ctx, "/Script/Test.Pair", size, align)
                .expect("valid struct slot")
        };
        let misaligned = slot.as_ptr().wrapping_add(1);
        // SAFETY: pointer is inside the slot but misaligned; validation rejects it.
        let err = unsafe {
            validate_struct_slot(misaligned, &ctx, "/Script/Test.Pair", size, align)
                .expect_err("misaligned struct slot")
        };
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);
        let small = ctx_for(size - 1);
        // SAFETY: valid pointer but context capacity is smaller than the struct.
        let err = unsafe {
            validate_struct_slot(slot.as_ptr(), &small, "/Script/Test.Pair", size, align)
                .expect_err("small struct slot")
        };
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);
    }

    #[test]
    fn typed_call_plan_validates_shapes_and_directions() {
        static OK: ScriptShape = ScriptShape::scalar(ScalarKind::Int32);
        static BAD: ScriptShape = ScriptShape::unsupported("unsupported", "fixture");
        static PARAMS: [TypedParamPlan; 1] = [TypedParamPlan {
            name: "Value",
            direction: sys::PARAM_DIRECTION_IN,
            shape: &OK,
        }];
        let plan = TypedCallPlan {
            class_path: "/Script/Test.Probe",
            function_name: "Call",
            params: &PARAMS,
            output: Some(&OK),
        };
        plan.validate().expect("valid plan");
        static INVALID_PARAMS: [TypedParamPlan; 1] = [TypedParamPlan {
            name: "Value",
            direction: 9,
            shape: &OK,
        }];
        let invalid_direction = TypedCallPlan {
            params: &INVALID_PARAMS,
            ..plan
        };
        let err = invalid_direction.validate().expect_err("invalid direction");
        assert_eq!(err.code(), ScriptErrorCode::InvalidArgument);
        let invalid_shape = TypedCallPlan {
            output: Some(&BAD),
            ..plan
        };
        let err = invalid_shape.validate().expect_err("invalid shape");
        assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);
        assert!(!shape_is_supported(&BAD));

        let wrong_class = plan.validate_for("/Script/Test.Other", "Call");
        assert_eq!(wrong_class.expect_err("wrong class").code(), ScriptErrorCode::TypeMismatch);
        let wrong_function = plan.validate_for("/Script/Test.Probe", "Other");
        assert_eq!(
            wrong_function.expect_err("wrong function").code(),
            ScriptErrorCode::TypeMismatch
        );

        static UNRESOLVED_STRUCT: ScriptShape =
            ScriptShape::struct_type("/Script/Test.Unresolved", None, None, false);
        static EMPTY_ENUM: ScriptShape = ScriptShape::enumeration("", ScalarKind::Int32, false);
        static BAD_NESTED: ScriptShape = ScriptShape::array(&BAD);
        for shape in [&UNRESOLVED_STRUCT, &EMPTY_ENUM, &BAD_NESTED] {
            static PARAMS_BAD: [TypedParamPlan; 1] = [TypedParamPlan {
                name: "Bad",
                direction: sys::PARAM_DIRECTION_IN,
                shape: &UNRESOLVED_STRUCT,
            }];
            let plan = TypedCallPlan {
                class_path: "/Script/Test.Probe",
                function_name: "Call",
                params: &PARAMS_BAD,
                output: Some(shape),
            };
            let err = plan.validate().expect_err("unresolved or unsupported shape");
            assert_eq!(err.code(), ScriptErrorCode::ConversionFailed);
            assert!(!shape_is_supported(shape));
        }
    }

    #[test]
    fn container_shapes_map_to_host_wire_kinds() {
        static INT: ScriptShape = ScriptShape::scalar(ScalarKind::Int32);
        static FSTRING: ScriptShape = ScriptShape::string(StringEncoding::FString);
        static NAME: ScriptShape = ScriptShape::string(StringEncoding::Name);
        static UTF8: ScriptShape = ScriptShape::string(StringEncoding::Utf8);
        static ARRAY: ScriptShape = ScriptShape::array(&INT);
        static SET: ScriptShape = ScriptShape::set(&NAME);
        static MAP: ScriptShape = ScriptShape::map(&INT, &FSTRING);

        assert_eq!(
            container_slot_kinds(&ARRAY).expect("array kinds"),
            Some((sys::SCRIPT_TYPE_ARRAY, sys::SCRIPT_TYPE_INT32, 0))
        );
        assert_eq!(
            container_slot_kinds(&SET).expect("set kinds"),
            Some((sys::SCRIPT_TYPE_SET, sys::SCRIPT_TYPE_NAME, 0))
        );
        assert_eq!(
            container_slot_kinds(&MAP).expect("map kinds"),
            Some((sys::SCRIPT_TYPE_MAP, sys::SCRIPT_TYPE_INT32, sys::SCRIPT_TYPE_STRING))
        );
        assert_eq!(container_slot_kinds(&INT).expect("scalar is not a container"), None);
        assert_eq!(shape_wire_kind(&FSTRING).expect("fstring"), sys::SCRIPT_TYPE_STRING);
        assert_eq!(shape_wire_kind(&UTF8).expect("utf8"), sys::SCRIPT_TYPE_UTF8_STRING);
        assert_eq!(shape_wire_kind(&NAME).expect("name"), sys::SCRIPT_TYPE_NAME);
        static NESTED: ScriptShape = ScriptShape::array(&ARRAY);
        let err = container_slot_kinds(&NESTED).expect_err("nested container is unsupported");
        assert_eq!(err.code(), ScriptErrorCode::UnsupportedType);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct TestEnum(u8);

    impl sealed::Sealed for TestEnum {}

    impl sealed::ShapeProvider for TestEnum {
        const SHAPE: ScriptShape =
            ScriptShape::enumeration("/Script/Test.CodegenEnum", ScalarKind::Uint8, false);
    }

    impl ScriptType for TestEnum {
        const PATH: &'static str = "/Script/Test.CodegenEnum";
        type Ffi = Self;
    }

    unsafe impl ScriptFfi for TestEnum {
        fn ffi_type() -> FfiType {
            <u8 as ScriptFfi>::ffi_type()
        }

        fn encoded_size(&self) -> usize {
            self.0.encoded_size()
        }

        unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
            let raw = unsafe { <u8 as ScriptFfi>::from_ptr(ptr, ctx)? };
            Ok(Self(raw))
        }

        unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
            unsafe { self.0.into_ptr(ptr, ctx) }
        }

        unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
            unsafe { self.0.clone_to_ptr(ptr, ctx) }
        }
    }

    impl FromScript for TestEnum {
        fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
            Ok(ffi)
        }
    }

    impl ScriptArg for TestEnum {
        type Repr<'a> = Self;

        fn as_arg<'a>(&'a self) -> ScriptResult<Self> {
            Ok(*self)
        }
    }

    impl ScriptReturn for TestEnum {
        fn into_return(self) -> ScriptResult<Self::Ffi> {
            Ok(self)
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct TestStruct {
        first: u32,
        second: f32,
    }

    impl sealed::Sealed for TestStruct {}

    impl sealed::ShapeProvider for TestStruct {
        const SHAPE: ScriptShape = ScriptShape::struct_type(
            "/Script/Test.Pair",
            Some(core::mem::size_of::<Self>()),
            Some(core::mem::align_of::<Self>()),
            true,
        );
    }

    impl ScriptType for TestStruct {
        const PATH: &'static str = "/Script/Test.Pair";
        type Ffi = Self;
    }

    unsafe impl ScriptFfi for TestStruct {
        fn ffi_type() -> FfiType {
            struct_ffi_type(
                "/Script/Test.Pair",
                core::mem::size_of::<Self>(),
                core::mem::align_of::<Self>(),
            )
        }

        fn encoded_size(&self) -> usize {
            core::mem::size_of::<Self>()
        }

        unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self> {
            unsafe {
                validate_struct_slot(
                    ptr,
                    ctx,
                    "/Script/Test.Pair",
                    core::mem::size_of::<Self>(),
                    core::mem::align_of::<Self>(),
                )?;
            }
            let base = ptr.cast::<u8>();
            Ok(Self {
                first: unsafe {
                    ptr::read_unaligned(base.add(core::mem::offset_of!(Self, first)).cast::<u32>())
                },
                second: unsafe {
                    ptr::read_unaligned(base.add(core::mem::offset_of!(Self, second)).cast::<f32>())
                },
            })
        }

        unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
            unsafe { self.clone_to_ptr(ptr, ctx) }
        }

        unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()> {
            unsafe {
                validate_struct_slot(
                    ptr,
                    ctx,
                    "/Script/Test.Pair",
                    core::mem::size_of::<Self>(),
                    core::mem::align_of::<Self>(),
                )?;
            }
            let base = ptr.cast::<u8>();
            unsafe {
                ptr::write_unaligned(
                    base.add(core::mem::offset_of!(Self, first)).cast::<u32>(),
                    self.first,
                );
                ptr::write_unaligned(
                    base.add(core::mem::offset_of!(Self, second)).cast::<f32>(),
                    self.second,
                );
            }
            Ok(())
        }
    }

    impl FromScript for TestStruct {
        fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
            Ok(ffi)
        }
    }

    impl ScriptArg for TestStruct {
        type Repr<'a> = Self;

        fn as_arg<'a>(&'a self) -> ScriptResult<Self> {
            Ok(*self)
        }
    }

    impl ScriptReturn for TestStruct {
        fn into_return(self) -> ScriptResult<Self::Ffi> {
            Ok(self)
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct TestObject(u64);

    impl sealed::Sealed for TestObject {}

    impl sealed::ShapeProvider for TestObject {
        const SHAPE: ScriptShape =
            ScriptShape::object(Some("/Script/Test.Actor"), ObjectRefKind::Object);
    }

    impl ScriptType for TestObject {
        const PATH: &'static str = "/Script/Test.Actor";
        type Ffi = ScriptObjectId;
    }

    impl FromScript for TestObject {
        fn from_script(ffi: Self::Ffi) -> ScriptResult<Self> {
            Ok(Self(ffi.raw()))
        }
    }

    impl ScriptArg for TestObject {
        type Repr<'a> = ScriptObjectId;

        fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>> {
            Ok(ScriptObjectId::new(self.0))
        }
    }

    impl ScriptReturn for TestObject {
        fn into_return(self) -> ScriptResult<Self::Ffi> {
            Ok(ScriptObjectId::new(self.0))
        }
    }

    #[test]
    fn typed_script_arg_return_round_trip_and_shape_errors() {
        static INT: ScriptShape = ScriptShape::scalar(ScalarKind::Int32);
        static FSTRING: ScriptShape = ScriptShape::string(StringEncoding::FString);
        static ENUM: ScriptShape =
            ScriptShape::enumeration("/Script/Test.CodegenEnum", ScalarKind::Uint8, false);
        static OBJECT: ScriptShape =
            ScriptShape::object(Some("/Script/Test.Actor"), ObjectRefKind::Object);
        static STRUCT: ScriptShape = ScriptShape::struct_type(
            "/Script/Test.Pair",
            Some(core::mem::size_of::<TestStruct>()),
            Some(core::mem::align_of::<TestStruct>()),
            true,
        );
        static ARRAY: ScriptShape = ScriptShape::array(&INT);
        static SET: ScriptShape = ScriptShape::set(&INT);
        static MAP: ScriptShape = ScriptShape::map(&INT, &FSTRING);
        static OPTIONAL: ScriptShape = ScriptShape::optional(&INT);

        macro_rules! round_trip_arg {
            ($value:expr, $ty:ty, $shape:expr) => {{
                let bytes = encode_script_arg(&$value, $shape).expect("encode arg");
                decode_script_return::<$ty>(&bytes, $shape).expect("decode return")
            }};
        }

        assert_eq!(round_trip_arg!(42_i32, i32, &INT), 42);
        assert_eq!(round_trip_arg!(-7_i16, i16, &ScriptShape::scalar(ScalarKind::Int16)), -7);
        assert_eq!(round_trip_arg!(true, bool, &ScriptShape::scalar(ScalarKind::Bool)), true);
        assert_eq!(round_trip_arg!(3.5_f64, f64, &ScriptShape::scalar(ScalarKind::Double)), 3.5);
        assert_eq!(round_trip_arg!(String::from("hello"), String, &FSTRING), "hello");
        assert_eq!(round_trip_arg!(TestEnum(200), TestEnum, &ENUM), TestEnum(200));
        assert_eq!(
            round_trip_arg!(TestObject(0x0102_0304), TestObject, &OBJECT),
            TestObject(0x0102_0304)
        );
        let structure = TestStruct {
            first: 7,
            second: 1.25,
        };
        assert_eq!(round_trip_arg!(structure, TestStruct, &STRUCT), structure);
        assert_eq!(round_trip_arg!(Some(5_i32), Option<i32>, &OPTIONAL), Some(5));
        assert_eq!(round_trip_arg!(None::<i32>, Option<i32>, &OPTIONAL), None);
        assert_eq!(round_trip_arg!(vec![1_i32, 2, 3], Vec<i32>, &ARRAY), vec![1, 2, 3]);
        let array: crate::RsArray<i32> =
            round_trip_arg!(crate::RsArray::from(vec![4, 5]), crate::RsArray<i32>, &ARRAY);
        assert_eq!(array.as_slice(), &[4, 5]);
        let set: crate::RsSet<i32> =
            round_trip_arg!(crate::RsSet::from_iter([6, 7]), crate::RsSet<i32>, &SET);
        assert!(set.contains(&6) && set.contains(&7));
        let mut map = crate::RsMap::new();
        map.insert(9, String::from("nine"));
        let decoded: crate::RsMap<i32, String> =
            round_trip_arg!(map, crate::RsMap<i32, String>, &MAP);
        assert_eq!(decoded.get(&9).map(String::as_str), Some("nine"));

        let err = encode_script_arg(&42_i32, &FSTRING).expect_err("int cannot encode as string");
        assert_eq!(err.code(), ScriptErrorCode::TypeMismatch);
        let bytes = encode_script_arg(&String::from("x"), &FSTRING).expect("string bytes");
        let err = decode_script_return::<i32>(&bytes, &FSTRING)
            .expect_err("int cannot decode from string shape");
        assert_eq!(err.code(), ScriptErrorCode::TypeMismatch);
    }
}
