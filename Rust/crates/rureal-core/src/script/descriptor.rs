//! 脚本描述符的强类型构建器与运行时校验。
//!
//! 构建器在 `const` 上下文中组装 `rureal-sys` 的 C ABI 描述符，供宏生成静态表；
//! 校验函数在运行时期检查描述符头部、表计数、名称、类型标签与标志位。

use core::ffi::{CStr, c_char};
use core::mem::size_of;
use core::ptr;
use std::collections::HashSet;

use rureal_sys as sys;

use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};

const PROPERTY_FLAGS_MASK: u32 = sys::SCRIPT_PROPERTY_EDIT
    | sys::SCRIPT_PROPERTY_BLUEPRINT_VISIBLE
    | sys::SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY
    | sys::SCRIPT_PROPERTY_COMPONENT
    | sys::SCRIPT_PROPERTY_BLUEPRINT_ASSIGNABLE
    | sys::SCRIPT_PROPERTY_REPLICATED
    | sys::SCRIPT_PROPERTY_ROOT_COMPONENT
    | sys::SCRIPT_PROPERTY_EDIT_DEFAULTS_ONLY
    | sys::SCRIPT_PROPERTY_EDIT_INSTANCE_ONLY
    | sys::SCRIPT_PROPERTY_ADVANCED_DISPLAY
    | sys::SCRIPT_PROPERTY_EXPOSE_ON_SPAWN
    | sys::SCRIPT_PROPERTY_SAVE_GAME
    | sys::SCRIPT_PROPERTY_TRANSIENT
    | sys::SCRIPT_PROPERTY_DUPLICATE_TRANSIENT
    | sys::SCRIPT_PROPERTY_NO_CLEAR
    | sys::SCRIPT_PROPERTY_FIELD_NOTIFY
    | sys::SCRIPT_PROPERTY_BLUEPRINT_INTERNAL_USE_ONLY
    | sys::SCRIPT_PROPERTY_CONFIG
    | sys::SCRIPT_PROPERTY_INSTANCED
    | sys::SCRIPT_PROPERTY_EXPORT
    | sys::SCRIPT_PROPERTY_EDIT_FIXED_SIZE
    | sys::SCRIPT_PROPERTY_EDIT_CONST
    | sys::SCRIPT_PROPERTY_ASSET_REGISTRY_SEARCHABLE;

const FUNCTION_FLAGS_MASK: u32 = sys::SCRIPT_FUNCTION_CALLABLE
    | sys::SCRIPT_FUNCTION_EVENT
    | sys::SCRIPT_FUNCTION_TICK
    | sys::SCRIPT_FUNCTION_BLUEPRINT_PURE
    | sys::SCRIPT_FUNCTION_BLUEPRINT_EVENT
    | sys::SCRIPT_FUNCTION_SERVER
    | sys::SCRIPT_FUNCTION_CLIENT
    | sys::SCRIPT_FUNCTION_NET_MULTICAST
    | sys::SCRIPT_FUNCTION_RELIABLE
    | sys::SCRIPT_FUNCTION_BLUEPRINT_INTERNAL_USE_ONLY
    | sys::SCRIPT_FUNCTION_EXEC
    | sys::SCRIPT_FUNCTION_BLUEPRINT_AUTHORITY_ONLY
    | sys::SCRIPT_FUNCTION_BLUEPRINT_COSMETIC
    | sys::SCRIPT_FUNCTION_CALL_IN_EDITOR
    | sys::SCRIPT_FUNCTION_WITH_VALIDATION
    | sys::SCRIPT_FUNCTION_STATIC
    | sys::SCRIPT_FUNCTION_BLUEPRINT_IMPLEMENTABLE_EVENT;

const CLASS_FLAGS_MASK: u32 = sys::SCRIPT_CLASS_ABSTRACT
    | sys::SCRIPT_CLASS_DEFAULT_CONFIG
    | sys::SCRIPT_CLASS_CONFIG
    | sys::SCRIPT_CLASS_TRANSIENT
    | sys::SCRIPT_CLASS_OPTIONAL
    | sys::SCRIPT_CLASS_NOT_PLACEABLE
    | sys::SCRIPT_CLASS_PER_OBJECT_CONFIG
    | sys::SCRIPT_CLASS_EDIT_INLINE_NEW
    | sys::SCRIPT_CLASS_COLLAPSE_CATEGORIES
    | sys::SCRIPT_CLASS_CONST
    | sys::SCRIPT_CLASS_DEFAULT_TO_INSTANCED
    | sys::SCRIPT_CLASS_HIDDEN
    | sys::SCRIPT_CLASS_HIDE_DROP_DOWN
    | sys::SCRIPT_CLASS_GLOBAL_USER_CONFIG
    | sys::SCRIPT_CLASS_DEPRECATED
    | sys::SCRIPT_CLASS_MINIMAL_API
    | sys::SCRIPT_CLASS_REQUIRED_API;

const CLASS_FEATURE_FLAGS_MASK: u64 =
    sys::SCRIPT_CLASS_FEATURE_MODULE_INFO | sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE;

const INTERFACE_FLAGS_MASK: u32 = sys::SCRIPT_INTERFACE_CANNOT_IMPLEMENT_IN_BLUEPRINT;

const COMPONENT_FLAGS_MASK: u32 = sys::SCRIPT_COMPONENT_OVERRIDE;

/// 参数方向在描述符中对应的 `SCRIPT_PARAM_*` 标志组合。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamDirection {
    /// 按值输入。
    In,
    /// 可变引用输出参数（Out | Reference）。
    InOut,
    /// 只读引用参数。
    ConstRef,
    /// 独立输出参数（仅 Out）。
    Out,
    /// 返回值。
    Return,
}

impl ParamDirection {
    /// 将方向转换为参数标志。
    pub const fn flags(self) -> ParamFlags {
        match self {
            Self::In => ParamFlags::INPUT,
            Self::InOut => ParamFlags::IN_OUT,
            Self::ConstRef => ParamFlags::CONST,
            Self::Out => ParamFlags::OUT,
            Self::Return => ParamFlags::RETURN,
        }
    }
}

/// 参数描述符的 `SCRIPT_PARAM_*` 标志包装。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParamFlags(u32);

impl ParamFlags {
    /// 无标志的按值输入。
    pub const INPUT: Self = Self(0);
    /// 独立输出参数。
    pub const OUT: Self = Self(sys::SCRIPT_PARAM_OUT);
    /// `OUT | REFERENCE` 的可变引用参数。
    pub const IN_OUT: Self = Self(sys::SCRIPT_PARAM_OUT | sys::SCRIPT_PARAM_REFERENCE);
    /// 只读引用参数。
    pub const CONST: Self = Self(sys::SCRIPT_PARAM_CONST);
    /// 返回值参数。
    pub const RETURN: Self = Self(sys::SCRIPT_PARAM_RETURN);

    /// 包装原始标志位，未知位保留给校验拒绝。
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// 返回原始标志位。
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// 根据方向构造参数标志。
    pub const fn from_direction(direction: ParamDirection) -> Self {
        direction.flags()
    }

    /// 是否为宿主识别的参数方向组合。
    pub const fn is_valid(self) -> bool {
        self.0 == Self::INPUT.0
            || self.0 == Self::OUT.0
            || self.0 == Self::IN_OUT.0
            || self.0 == Self::CONST.0
            || self.0 == Self::RETURN.0
    }

    /// 是否包含 `other` 的全部标志位。
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl From<ParamDirection> for ParamFlags {
    fn from(direction: ParamDirection) -> Self {
        direction.flags()
    }
}

impl From<ParamFlags> for u32 {
    fn from(flags: ParamFlags) -> Self {
        flags.0
    }
}

macro_rules! define_flags {
    ($(#[$meta:meta])* $name:ident ($bits:ty)) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name($bits);

        impl $name {
            /// 包装原始标志位，未知位保留给校验拒绝。
            pub const fn from_bits(bits: $bits) -> Self {
                Self(bits)
            }

            /// 返回原始标志位。
            pub const fn bits(self) -> $bits {
                self.0
            }

            /// 是否包含 `other` 的全部标志位。
            pub const fn contains(self, other: Self) -> bool {
                self.0 & other.0 == other.0
            }
        }

        impl From<$name> for $bits {
            fn from(flags: $name) -> Self {
                flags.0
            }
        }
    };
}

define_flags!(
    /// 函数描述符的 `SCRIPT_FUNCTION_*` 标志包装。
    FunctionFlags(u32)
);
define_flags!(
    /// 类描述符的 `SCRIPT_CLASS_*` 标志包装。
    ClassFlags(u32)
);
define_flags!(
    /// 类描述符的 `SCRIPT_CLASS_FEATURE_*` 标志包装。
    ClassFeatureFlags(u64)
);
define_flags!(
    /// 属性与结构体字段描述符的 `SCRIPT_PROPERTY_*` 标志包装。
    PropertyFlags(u32)
);
define_flags!(
    /// 接口描述符的 `SCRIPT_INTERFACE_*` 标志包装。
    InterfaceFlags(u32)
);
define_flags!(
    /// 组件描述符的 `SCRIPT_COMPONENT_*` 标志包装。
    ComponentFlags(u32)
);

macro_rules! define_descriptor_wrapper {
    ($(#[$meta:meta])* $name:ident => $raw:ty) => {
        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Clone, Copy)]
        pub struct $name($raw);

        impl $name {
            /// 借用底层的 C ABI 描述符。
            pub const fn as_raw(&self) -> &$raw {
                &self.0
            }

            /// 消费包装器并返回 C ABI 描述符。
            pub const fn into_raw(self) -> $raw {
                self.0
            }
        }

        impl From<$name> for $raw {
            fn from(value: $name) -> Self {
                value.into_raw()
            }
        }

        // SAFETY: 描述符只包含标量与借用的静态指针，宿主读取前会校验。
        unsafe impl Send for $name {}
        // SAFETY: 描述符在生成后不可变，仅由宿主在注册或调用阶段读取。
        unsafe impl Sync for $name {}
    };
}

/// 将静态描述符表转换为指针与计数；空表保留切片指针以匹配既有静态表布局。
pub const fn table_parts<T>(table: &'static [T]) -> (*const T, i32) {
    (table.as_ptr(), table.len() as i32)
}

/// 将可选静态表转换为指针与计数；空表使用空指针与零计数。
pub const fn optional_table_parts<T>(table: &'static [T]) -> (*const T, i32) {
    if table.is_empty() {
        (ptr::null(), 0)
    } else {
        (table.as_ptr(), table.len() as i32)
    }
}

define_descriptor_wrapper!(
    /// 元数据键值条目构建器。
    MetadataEntry => sys::RsScriptMetadataEntry
);

impl MetadataEntry {
    /// 构造元数据条目；两个指针必须指向模块生命周期内有效的 NUL 结尾 UTF-8 字符串。
    pub const fn new(key: *const c_char, value: *const c_char) -> Self {
        Self(sys::RsScriptMetadataEntry {
            key,
            value,
        })
    }

    /// 校验元数据条目的键值指针。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_metadata_entry(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 递归类型树节点构建器。
    TypeDescriptor => sys::RsScriptTypeDescriptor
);

impl TypeDescriptor {
    /// 构造类型树节点；`type_path` 可为空，非空时须指向静态 NUL 结尾字符串。
    pub const fn new(kind: u32, type_path: *const c_char) -> Self {
        Self(sys::RsScriptTypeDescriptor {
            kind,
            pad: 0,
            type_path,
            inner: ptr::null(),
            key: ptr::null(),
        })
    }

    /// 设置容器元素或映射值类型节点。
    pub const fn with_inner(mut self, inner: Option<&'static TypeDescriptor>) -> Self {
        self.0.inner = match inner {
            Some(inner) => inner.as_raw() as *const sys::RsScriptTypeDescriptor,
            None => ptr::null(),
        };
        self
    }

    /// 设置映射键类型节点。
    pub const fn with_key(mut self, key: Option<&'static TypeDescriptor>) -> Self {
        self.0.key = match key {
            Some(key) => key.as_raw() as *const sys::RsScriptTypeDescriptor,
            None => ptr::null(),
        };
        self
    }

    /// 校验节点类型与递归子节点。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_type_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 函数参数或返回值描述符构建器。
    ParamDescriptor => sys::RsScriptParamDescriptor
);

impl ParamDescriptor {
    /// 构造参数描述符；`name` 必须指向模块生命周期内有效的 NUL 结尾 UTF-8 字符串。
    pub const fn new(name: *const c_char, kind: u32, direction: ParamDirection) -> Self {
        Self(sys::RsScriptParamDescriptor {
            name,
            kind,
            flags: direction.flags().bits(),
            type_path: ptr::null(),
            type_tree: ptr::null(),
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 使用原始标志位构造参数描述符。
    pub const fn from_flags(name: *const c_char, kind: u32, flags: ParamFlags) -> Self {
        Self(sys::RsScriptParamDescriptor {
            name,
            kind,
            flags: flags.bits(),
            type_path: ptr::null(),
            type_tree: ptr::null(),
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置对象或结构体类型路径。
    pub const fn with_type_path(mut self, type_path: *const c_char) -> Self {
        self.0.type_path = type_path;
        self
    }

    /// 设置递归类型树。
    pub const fn with_type_tree(mut self, type_tree: Option<&'static TypeDescriptor>) -> Self {
        self.0.type_tree = match type_tree {
            Some(type_tree) => type_tree.as_raw() as *const sys::RsScriptTypeDescriptor,
            None => ptr::null(),
        };
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验参数名称、类型、方向与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_param_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 脚本函数描述符构建器。
    FunctionDescriptor => sys::RsScriptFunctionDescriptor
);

impl FunctionDescriptor {
    /// 构造函数描述符；`name` 必须指向模块生命周期内有效的 NUL 结尾 UTF-8 字符串。
    pub const fn new(name: *const c_char, flags: FunctionFlags) -> Self {
        Self(sys::RsScriptFunctionDescriptor {
            name,
            flags: flags.bits(),
            params: ptr::null(),
            param_count: 0,
            invoke: None,
            validate: None,
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置静态参数表，并自动写入计数。
    pub const fn with_params(mut self, params: &'static [ParamDescriptor]) -> Self {
        let (pointer, count) = table_parts(params);
        self.0.params = pointer as *const sys::RsScriptParamDescriptor;
        self.0.param_count = count;
        self
    }

    /// 设置调用与校验回调。
    pub const fn with_callbacks(
        mut self,
        invoke: Option<sys::ScriptInvokeFn>,
        validate: Option<sys::ScriptValidateFn>,
    ) -> Self {
        self.0.invoke = invoke;
        self.0.validate = validate;
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验函数名称、标志、参数表与校验回调配对。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_function_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 脚本属性描述符构建器。
    PropertyDescriptor => sys::RsScriptPropertyDescriptor
);

impl PropertyDescriptor {
    /// 构造属性描述符；`name` 必须指向模块生命周期内有效的 NUL 结尾 UTF-8 字符串。
    pub const fn new(name: *const c_char, kind: u32, flags: PropertyFlags) -> Self {
        Self(sys::RsScriptPropertyDescriptor {
            name,
            kind,
            flags: flags.bits(),
            type_path: ptr::null(),
            default_value: 0.0,
            default_string: ptr::null(),
            pad: 0,
            inner_kind: 0,
            inner_type_path: ptr::null(),
            key_kind: 0,
            key_type_path: ptr::null(),
            value_kind: 0,
            value_type_path: ptr::null(),
            type_tree: ptr::null(),
            rep_notify: ptr::null(),
            getter: ptr::null(),
            setter: ptr::null(),
            lifetime_condition: ptr::null(),
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置对象、结构体或枚举类型路径。
    pub const fn with_type_path(mut self, type_path: *const c_char) -> Self {
        self.0.type_path = type_path;
        self
    }

    /// 设置数值或布尔默认值。
    pub const fn with_default(mut self, default_value: f64) -> Self {
        self.0.default_value = default_value;
        self
    }

    /// 设置字符串默认值。
    pub const fn with_default_string(mut self, default_string: *const c_char) -> Self {
        self.0.default_string = default_string;
        self
    }

    /// 设置数组、集合或可选值的元素类型。
    pub const fn with_inner(mut self, kind: u32, type_path: *const c_char) -> Self {
        self.0.inner_kind = kind;
        self.0.inner_type_path = type_path;
        self
    }

    /// 设置映射键类型。
    pub const fn with_key(mut self, kind: u32, type_path: *const c_char) -> Self {
        self.0.key_kind = kind;
        self.0.key_type_path = type_path;
        self
    }

    /// 设置映射值类型。
    pub const fn with_value(mut self, kind: u32, type_path: *const c_char) -> Self {
        self.0.value_kind = kind;
        self.0.value_type_path = type_path;
        self
    }

    /// 设置递归类型树。
    pub const fn with_type_tree(mut self, type_tree: Option<&'static TypeDescriptor>) -> Self {
        self.0.type_tree = match type_tree {
            Some(type_tree) => type_tree.as_raw() as *const sys::RsScriptTypeDescriptor,
            None => ptr::null(),
        };
        self
    }

    /// 设置 RepNotify 函数名。
    pub const fn with_rep_notify(mut self, rep_notify: *const c_char) -> Self {
        self.0.rep_notify = rep_notify;
        self
    }

    /// 设置蓝图读取访问器函数名。
    pub const fn with_getter(mut self, getter: *const c_char) -> Self {
        self.0.getter = getter;
        self
    }

    /// 设置蓝图写入访问器函数名。
    pub const fn with_setter(mut self, setter: *const c_char) -> Self {
        self.0.setter = setter;
        self
    }

    /// 设置复制生命周期条件。
    pub const fn with_lifetime_condition(mut self, lifetime_condition: *const c_char) -> Self {
        self.0.lifetime_condition = lifetime_condition;
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验属性名称、类型标签、标志位与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_property_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 默认组件描述符构建器。
    ComponentDescriptor => sys::RsScriptComponentDescriptor
);

impl ComponentDescriptor {
    /// 构造组件描述符；名称与类路径必须指向有效的静态 C 字符串。
    pub const fn new(
        name: *const c_char,
        class_path: *const c_char,
        flags: ComponentFlags,
    ) -> Self {
        Self(sys::RsScriptComponentDescriptor {
            name,
            class_path,
            flags: flags.bits(),
            pad: 0,
            attachment_component: ptr::null(),
            attachment_socket: ptr::null(),
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置父组件变量名。
    pub const fn with_attachment_component(mut self, attachment_component: *const c_char) -> Self {
        self.0.attachment_component = attachment_component;
        self
    }

    /// 设置父组件插槽名。
    pub const fn with_attachment_socket(mut self, attachment_socket: *const c_char) -> Self {
        self.0.attachment_socket = attachment_socket;
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验组件名称、类路径、标志位与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_component_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 枚举条目描述符构建器。
    EnumValueDescriptor => sys::RsScriptEnumValueDescriptor
);

impl EnumValueDescriptor {
    /// 构造枚举条目；名称必须指向有效的静态 C 字符串，值须位于蓝图字节范围。
    pub const fn new(name: *const c_char, value: i64) -> Self {
        Self(sys::RsScriptEnumValueDescriptor {
            name,
            value,
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验枚举条目名称、判别值与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_enum_value_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 结构体字段描述符构建器。
    StructFieldDescriptor => sys::RsScriptStructFieldDescriptor
);

impl StructFieldDescriptor {
    /// 构造结构体字段描述符；`name` 须指向有效的静态 C 字符串，`offset` 须非负。
    pub const fn new(name: *const c_char, kind: u32, flags: PropertyFlags, offset: i32) -> Self {
        Self(sys::RsScriptStructFieldDescriptor {
            name,
            kind,
            flags: flags.bits(),
            type_path: ptr::null(),
            offset,
            pad: 0,
            default_value: 0.0,
            default_string: ptr::null(),
            type_tree: ptr::null(),
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置对象、结构体或枚举类型路径。
    pub const fn with_type_path(mut self, type_path: *const c_char) -> Self {
        self.0.type_path = type_path;
        self
    }

    /// 设置数值或布尔默认值。
    pub const fn with_default(mut self, default_value: f64) -> Self {
        self.0.default_value = default_value;
        self
    }

    /// 设置字符串默认值。
    pub const fn with_default_string(mut self, default_string: *const c_char) -> Self {
        self.0.default_string = default_string;
        self
    }

    /// 设置递归类型树。
    pub const fn with_type_tree(mut self, type_tree: Option<&'static TypeDescriptor>) -> Self {
        self.0.type_tree = match type_tree {
            Some(type_tree) => type_tree.as_raw() as *const sys::RsScriptTypeDescriptor,
            None => ptr::null(),
        };
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验字段名称、类型标签、标志位、偏移与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_struct_field_descriptor(self.as_raw())
    }
}

/// 类实现的接口名指针包装；允许在静态表中安全持有 C 字符串指针。
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct InterfaceName(*const c_char);

impl InterfaceName {
    /// 从静态 NUL 结尾字符串指针构造接口名。
    pub const fn new(name: *const c_char) -> Self {
        Self(name)
    }

    /// 从 `CStr` 构造接口名。
    pub const fn from_cstr(name: &'static CStr) -> Self {
        Self(name.as_ptr())
    }

    /// 返回原始 C 字符串指针。
    pub const fn as_ptr(&self) -> *const c_char {
        self.0
    }
}

// SAFETY: 包装器只持有不可变静态 C 字符串指针。
unsafe impl Send for InterfaceName {}
// SAFETY: 包装器只读，字符串在模块生命周期内不可变。
unsafe impl Sync for InterfaceName {}

impl From<InterfaceName> for *const c_char {
    fn from(name: InterfaceName) -> Self {
        name.0
    }
}

define_descriptor_wrapper!(
    /// 脚本类描述符构建器。
    ClassDescriptor => sys::RsScriptClassDescriptor
);

impl ClassDescriptor {
    /// 构造带正确 ABI 版本与结构尺寸的类描述符。
    pub const fn new(class_name: *const c_char, base_class_path: *const c_char) -> Self {
        Self(sys::RsScriptClassDescriptor {
            abi_version: sys::SCRIPT_ABI_VERSION,
            size: size_of::<sys::RsScriptClassDescriptor>() as i32,
            class_name,
            base_class_path,
            functions: ptr::null(),
            function_count: 0,
            properties: ptr::null(),
            property_count: 0,
            components: ptr::null(),
            component_count: 0,
            create_instance: None,
            destroy_instance: None,
            interfaces: ptr::null(),
            interface_count: 0,
            class_flags: 0,
            get_custom_replication_state: None,
            metadata: ptr::null(),
            metadata_count: 0,
            config_name: ptr::null(),
            module_name: ptr::null(),
            module_version: ptr::null(),
            feature_flags: 0,
        })
    }

    /// 设置静态函数表，并自动写入计数。
    pub const fn with_functions(mut self, functions: &'static [FunctionDescriptor]) -> Self {
        let (pointer, count) = table_parts(functions);
        self.0.functions = pointer as *const sys::RsScriptFunctionDescriptor;
        self.0.function_count = count;
        self
    }

    /// 设置静态属性表，并自动写入计数。
    pub const fn with_properties(mut self, properties: &'static [PropertyDescriptor]) -> Self {
        let (pointer, count) = table_parts(properties);
        self.0.properties = pointer as *const sys::RsScriptPropertyDescriptor;
        self.0.property_count = count;
        self
    }

    /// 设置静态组件表，并自动写入计数。
    pub const fn with_components(mut self, components: &'static [ComponentDescriptor]) -> Self {
        let (pointer, count) = table_parts(components);
        self.0.components = pointer as *const sys::RsScriptComponentDescriptor;
        self.0.component_count = count;
        self
    }

    /// 设置静态接口名表，并自动写入计数。
    pub const fn with_interfaces(mut self, interfaces: &'static [InterfaceName]) -> Self {
        let (pointer, count) = table_parts(interfaces);
        self.0.interfaces = pointer as *const *const c_char;
        self.0.interface_count = count;
        self
    }

    /// 设置成对的实例创建与销毁回调。
    pub const fn with_instance_callbacks(
        mut self,
        create_instance: Option<sys::ScriptInstanceFn>,
        destroy_instance: Option<sys::ScriptInstanceFn>,
    ) -> Self {
        self.0.create_instance = create_instance;
        self.0.destroy_instance = destroy_instance;
        self
    }

    /// 设置类标志。
    pub const fn with_class_flags(mut self, flags: ClassFlags) -> Self {
        self.0.class_flags = flags.bits();
        self
    }

    /// 设置自定义复制条件回调。
    pub const fn with_custom_replication(
        mut self,
        get_custom_replication_state: Option<sys::ScriptCustomReplicationFn>,
    ) -> Self {
        self.0.get_custom_replication_state = get_custom_replication_state;
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 设置自定义配置名。
    pub const fn with_config_name(mut self, config_name: *const c_char) -> Self {
        self.0.config_name = config_name;
        self
    }

    /// 设置模块名称与版本指针。
    pub const fn with_module_info(
        mut self,
        module_name: *const c_char,
        module_version: *const c_char,
    ) -> Self {
        self.0.module_name = module_name;
        self.0.module_version = module_version;
        self
    }

    /// 设置类描述符特性位。
    pub const fn with_feature_flags(mut self, feature_flags: ClassFeatureFlags) -> Self {
        self.0.feature_flags = feature_flags.bits();
        self
    }

    /// 校验类头、表计数、名称唯一性与回调配对。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_class_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 脚本结构体描述符构建器。
    StructDescriptor => sys::RsScriptStructDescriptor
);

impl StructDescriptor {
    /// 构造成员尺寸与对齐正确的结构体描述符。
    pub const fn new(
        name: *const c_char,
        path: *const c_char,
        struct_size: i32,
        struct_align: i32,
    ) -> Self {
        Self(sys::RsScriptStructDescriptor {
            abi_version: sys::SCRIPT_TYPE_ABI_VERSION,
            size: size_of::<sys::RsScriptStructDescriptor>() as i32,
            name,
            path,
            struct_size,
            struct_align,
            fields: ptr::null(),
            field_count: 0,
            pad: 0,
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置静态字段表，并自动写入计数。
    pub const fn with_fields(mut self, fields: &'static [StructFieldDescriptor]) -> Self {
        let (pointer, count) = table_parts(fields);
        self.0.fields = pointer as *const sys::RsScriptStructFieldDescriptor;
        self.0.field_count = count;
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验结构体头、布局声明、字段表与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_struct_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 脚本枚举描述符构建器。
    EnumDescriptor => sys::RsScriptEnumDescriptor
);

impl EnumDescriptor {
    /// 构造带正确 ABI 版本与结构尺寸的枚举描述符。
    pub const fn new(name: *const c_char, path: *const c_char) -> Self {
        Self(sys::RsScriptEnumDescriptor {
            abi_version: sys::SCRIPT_TYPE_ABI_VERSION,
            size: size_of::<sys::RsScriptEnumDescriptor>() as i32,
            name,
            path,
            values: ptr::null(),
            value_count: 0,
            pad: 0,
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置静态枚举条目表，并自动写入计数。
    pub const fn with_values(mut self, values: &'static [EnumValueDescriptor]) -> Self {
        let (pointer, count) = table_parts(values);
        self.0.values = pointer as *const sys::RsScriptEnumValueDescriptor;
        self.0.value_count = count;
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验枚举头、条目表、名称与判别值唯一性及元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_enum_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 脚本委派签名描述符构建器。
    DelegateDescriptor => sys::RsScriptDelegateDescriptor
);

impl DelegateDescriptor {
    /// 构造带正确 ABI 版本与结构尺寸的委派描述符。
    pub const fn new(name: *const c_char, path: *const c_char) -> Self {
        Self(sys::RsScriptDelegateDescriptor {
            abi_version: sys::SCRIPT_TYPE_ABI_VERSION,
            size: size_of::<sys::RsScriptDelegateDescriptor>() as i32,
            name,
            path,
            params: ptr::null(),
            param_count: 0,
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置静态参数表，并自动写入计数。
    pub const fn with_params(mut self, params: &'static [ParamDescriptor]) -> Self {
        let (pointer, count) = table_parts(params);
        self.0.params = pointer as *const sys::RsScriptParamDescriptor;
        self.0.param_count = count;
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验委派头、签名参数表与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_delegate_descriptor(self.as_raw())
    }
}

define_descriptor_wrapper!(
    /// 脚本接口描述符构建器。
    InterfaceDescriptor => sys::RsScriptInterfaceDescriptor
);

impl InterfaceDescriptor {
    /// 构造带正确 ABI 版本与结构尺寸的接口描述符。
    pub const fn new(name: *const c_char, path: *const c_char) -> Self {
        Self(sys::RsScriptInterfaceDescriptor {
            abi_version: sys::SCRIPT_TYPE_ABI_VERSION,
            size: size_of::<sys::RsScriptInterfaceDescriptor>() as i32,
            name,
            path,
            functions: ptr::null(),
            function_count: 0,
            flags: 0,
            metadata: ptr::null(),
            metadata_count: 0,
        })
    }

    /// 设置静态函数表，并自动写入计数。
    pub const fn with_functions(mut self, functions: &'static [FunctionDescriptor]) -> Self {
        let (pointer, count) = table_parts(functions);
        self.0.functions = pointer as *const sys::RsScriptFunctionDescriptor;
        self.0.function_count = count;
        self
    }

    /// 设置接口标志。
    pub const fn with_flags(mut self, flags: InterfaceFlags) -> Self {
        self.0.flags = flags.bits();
        self
    }

    /// 设置静态元数据表，并自动写入计数。
    pub const fn with_metadata(mut self, metadata: &'static [MetadataEntry]) -> Self {
        let (pointer, count) = optional_table_parts(metadata);
        self.0.metadata = pointer as *const sys::RsScriptMetadataEntry;
        self.0.metadata_count = count;
        self
    }

    /// 校验接口头、函数表与元数据。
    pub fn validate(&self) -> ScriptResult<()> {
        validate_interface_descriptor(self.as_raw())
    }
}

fn descriptor_error(message: impl Into<String>) -> ScriptError {
    ScriptError::new(ScriptErrorCode::InvalidArgument)
        .with_context(message)
        .with_category(sys::ERROR_CATEGORY_REGISTRATION)
}

fn field_error(context: &str, field: &str, message: impl Into<String>) -> ScriptError {
    descriptor_error(format!("{context}: {}", message.into())).with_target(context, field)
}

fn validate_header(
    abi_version: i32,
    size: i32,
    expected_abi: i32,
    expected_size: usize,
    context: &str,
) -> ScriptResult<()> {
    if abi_version != expected_abi {
        return Err(field_error(
            context,
            "abi_version",
            format!("expected ABI {expected_abi}, got {abi_version}"),
        ));
    }
    let expected_size = expected_size as i32;
    if size != expected_size {
        return Err(field_error(
            context,
            "size",
            format!("expected size {expected_size}, got {size}"),
        ));
    }
    Ok(())
}

fn validate_cstr(
    pointer: *const c_char,
    context: &str,
    field: &str,
    required: bool,
    non_empty: bool,
) -> ScriptResult<()> {
    if pointer.is_null() {
        if required {
            return Err(field_error(context, field, "pointer must not be null"));
        }
        return Ok(());
    }
    // SAFETY: 描述符契约要求非空指针指向可读的 NUL 结尾 C 字符串。
    let bytes = unsafe { CStr::from_ptr(pointer) }.to_bytes();
    if core::str::from_utf8(bytes).is_err() {
        return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context(format!("{context}: {field} is not valid UTF-8"))
            .with_target(context, field)
            .with_category(sys::ERROR_CATEGORY_REGISTRATION));
    }
    if non_empty && bytes.is_empty() {
        return Err(field_error(context, field, "string must not be empty"));
    }
    Ok(())
}

fn validate_required_name(pointer: *const c_char, context: &str, field: &str) -> ScriptResult<()> {
    validate_cstr(pointer, context, field, true, true)
}

fn validate_optional_path(pointer: *const c_char, context: &str, field: &str) -> ScriptResult<()> {
    validate_cstr(pointer, context, field, false, true)
}

fn validate_type_identity_name(
    pointer: *const c_char,
    name: &str,
    context: &str,
    field: &str,
) -> ScriptResult<()> {
    validate_optional_path(pointer, context, field)?;
    if pointer.is_null() {
        return Ok(());
    }
    // SAFETY: `validate_optional_path` verified the pointer is non-null UTF-8.
    let path = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap_or_default();
    let Some((_, suffix)) = path.rsplit_once('.') else {
        return Err(field_error(context, field, "object path must contain a type name"));
    };
    if suffix != name {
        return Err(field_error(
            context,
            field,
            format!("object path type name '{suffix}' does not match '{name}'"),
        ));
    }
    Ok(())
}

fn validated_table<'a, T>(
    pointer: *const T,
    count: i32,
    context: &str,
    field: &str,
) -> ScriptResult<&'a [T]> {
    if count < 0 {
        return Err(field_error(context, field, format!("negative count {count}")));
    }
    if count == 0 {
        return Ok(&[]);
    }
    if pointer.is_null() {
        return Err(field_error(context, field, format!("count {count} with null table")));
    }
    // SAFETY: 描述符契约要求表指针在声明计数内可读。
    Ok(unsafe { core::slice::from_raw_parts(pointer, count as usize) })
}

fn validate_type_kind(kind: u32, context: &str, field: &str) -> ScriptResult<()> {
    if sys::type_rules::TypeKind::from_wire_tag(kind).is_none() {
        return Err(field_error(context, field, format!("unknown wire type tag {kind}")));
    }
    Ok(())
}

fn validate_metadata_table(
    entries: *const sys::RsScriptMetadataEntry,
    count: i32,
    context: &str,
) -> ScriptResult<()> {
    let entries = validated_table(entries, count, context, "metadata")?;
    for entry in entries {
        validate_metadata_entry(entry)?;
    }
    Ok(())
}

/// 校验一个元数据条目的键值指针。
pub fn validate_metadata_entry(entry: &sys::RsScriptMetadataEntry) -> ScriptResult<()> {
    let context = "script metadata entry";
    validate_cstr(entry.key, context, "key", true, true)?;
    validate_cstr(entry.value, context, "value", true, false)
}

const MAX_TYPE_TREE_DEPTH: u32 = 32;

/// 校验递归类型树节点的类型标签、路径与子节点。
pub fn validate_type_descriptor(descriptor: &sys::RsScriptTypeDescriptor) -> ScriptResult<()> {
    validate_type_descriptor_at(descriptor, 0)
}

fn validate_type_descriptor_at(
    descriptor: &sys::RsScriptTypeDescriptor,
    depth: u32,
) -> ScriptResult<()> {
    let context = "script type descriptor";
    if depth > MAX_TYPE_TREE_DEPTH {
        return Err(field_error(context, "kind", "type tree is nested too deeply"));
    }
    validate_type_kind(descriptor.kind, context, "kind")?;
    validate_optional_path(descriptor.type_path, context, "type_path")?;
    if descriptor.type_path.is_null()
        && matches!(
            descriptor.kind,
            sys::SCRIPT_TYPE_OBJECT
                | sys::SCRIPT_TYPE_STRUCT
                | sys::SCRIPT_TYPE_INTERFACE
                | sys::SCRIPT_TYPE_ENUM
                | sys::SCRIPT_TYPE_CLASS
                | sys::SCRIPT_TYPE_SOFT_OBJECT
                | sys::SCRIPT_TYPE_SOFT_CLASS
                | sys::SCRIPT_TYPE_WEAK_OBJECT
                | sys::SCRIPT_TYPE_LAZY_OBJECT
        )
    {
        return Err(field_error(context, "type_path", "named type requires a type path"));
    }
    match descriptor.kind {
        sys::SCRIPT_TYPE_ARRAY | sys::SCRIPT_TYPE_SET | sys::SCRIPT_TYPE_OPTIONAL => {
            if descriptor.inner.is_null() {
                return Err(field_error(context, "inner", "container requires an element type"));
            }
        }
        sys::SCRIPT_TYPE_MAP => {
            if descriptor.inner.is_null() {
                return Err(field_error(context, "inner", "map requires a value type"));
            }
            if descriptor.key.is_null() {
                return Err(field_error(context, "key", "map requires a key type"));
            }
        }
        _ => {}
    }
    for pointer in [descriptor.inner, descriptor.key] {
        if pointer.is_null() {
            continue;
        }
        // SAFETY: 类型树子节点由静态表持有，在描述符借用期间可读。
        let child = unsafe { &*pointer };
        validate_type_descriptor_at(child, depth + 1)?;
    }
    Ok(())
}

/// 校验参数描述符的名称、类型、方向与元数据。
pub fn validate_param_descriptor(descriptor: &sys::RsScriptParamDescriptor) -> ScriptResult<()> {
    let context = "script parameter descriptor";
    validate_required_name(descriptor.name, context, "name")?;
    validate_type_kind(descriptor.kind, context, "kind")?;
    if !ParamFlags::from_bits(descriptor.flags).is_valid() {
        return Err(field_error(
            context,
            "flags",
            format!("invalid parameter direction flags 0x{:x}", descriptor.flags),
        ));
    }
    validate_optional_path(descriptor.type_path, context, "type_path")?;
    if !descriptor.type_tree.is_null() {
        // SAFETY: 类型树由静态表持有。
        validate_type_descriptor(unsafe { &*descriptor.type_tree })?;
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验函数描述符的名称、标志、参数唯一性、回调配对与元数据。
pub fn validate_function_descriptor(
    descriptor: &sys::RsScriptFunctionDescriptor,
) -> ScriptResult<()> {
    let context = "script function descriptor";
    validate_required_name(descriptor.name, context, "name")?;
    if descriptor.flags & !FUNCTION_FLAGS_MASK != 0 {
        return Err(field_error(
            context,
            "flags",
            format!("unknown function flags 0x{:x}", descriptor.flags & !FUNCTION_FLAGS_MASK),
        ));
    }
    let params = validated_table(descriptor.params, descriptor.param_count, context, "params")?;
    let mut names = HashSet::new();
    let mut has_return = false;
    for param in params {
        validate_param_descriptor(param)?;
        // SAFETY: 参数校验确保名称非空且为 NUL 结尾字符串。
        let key = unsafe { CStr::from_ptr(param.name) }.to_bytes();
        if !names.insert(key) {
            return Err(field_error(context, "params", "duplicate parameter name"));
        }
        let flags = ParamFlags::from_bits(param.flags);
        if flags.contains(ParamFlags::RETURN) {
            if has_return {
                return Err(field_error(context, "params", "multiple return value parameters"));
            }
            has_return = true;
        }
    }
    let has_validate_callback = descriptor.validate.is_some();
    let expects_validate = descriptor.flags & sys::SCRIPT_FUNCTION_WITH_VALIDATION != 0;
    if has_validate_callback != expects_validate {
        return Err(field_error(
            context,
            "validate",
            "validation callback must be present exactly when WithValidation is set",
        ));
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验属性描述符的名称、类型标签、标志位、嵌套类型与元数据。
pub fn validate_property_descriptor(
    descriptor: &sys::RsScriptPropertyDescriptor,
) -> ScriptResult<()> {
    let context = "script property descriptor";
    validate_required_name(descriptor.name, context, "name")?;
    validate_type_kind(descriptor.kind, context, "kind")?;
    if descriptor.flags & !PROPERTY_FLAGS_MASK != 0 {
        return Err(field_error(
            context,
            "flags",
            format!("unknown property flags 0x{:x}", descriptor.flags & !PROPERTY_FLAGS_MASK),
        ));
    }
    validate_optional_path(descriptor.type_path, context, "type_path")?;
    validate_cstr(descriptor.default_string, context, "default_string", false, false)?;
    for (field, value) in [
        ("inner_kind", descriptor.inner_kind),
        ("key_kind", descriptor.key_kind),
        ("value_kind", descriptor.value_kind),
    ] {
        if value != 0 {
            validate_type_kind(value, context, field)?;
        }
    }
    if matches!(
        descriptor.kind,
        sys::SCRIPT_TYPE_ARRAY
            | sys::SCRIPT_TYPE_SET
            | sys::SCRIPT_TYPE_MAP
            | sys::SCRIPT_TYPE_OPTIONAL
    ) && descriptor.inner_kind == 0
    {
        return Err(field_error(
            context,
            "inner_kind",
            "container/optional requires an inner kind",
        ));
    }
    if descriptor.kind == sys::SCRIPT_TYPE_MAP
        && (descriptor.key_kind == 0 || descriptor.value_kind == 0)
    {
        return Err(field_error(context, "key_kind", "map requires key and value kinds"));
    }
    validate_optional_path(descriptor.inner_type_path, context, "inner_type_path")?;
    validate_optional_path(descriptor.key_type_path, context, "key_type_path")?;
    validate_optional_path(descriptor.value_type_path, context, "value_type_path")?;
    for (field, pointer) in [
        ("rep_notify", descriptor.rep_notify),
        ("getter", descriptor.getter),
        ("setter", descriptor.setter),
        ("lifetime_condition", descriptor.lifetime_condition),
    ] {
        validate_cstr(pointer, context, field, false, false)?;
    }
    if !descriptor.type_tree.is_null() {
        // SAFETY: 类型树由静态表持有。
        validate_type_descriptor(unsafe { &*descriptor.type_tree })?;
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验默认组件描述符的名称、类路径、标志位与元数据。
pub fn validate_component_descriptor(
    descriptor: &sys::RsScriptComponentDescriptor,
) -> ScriptResult<()> {
    let context = "script component descriptor";
    validate_required_name(descriptor.name, context, "name")?;
    validate_cstr(descriptor.class_path, context, "class_path", true, true)?;
    if descriptor.flags & !COMPONENT_FLAGS_MASK != 0 {
        return Err(field_error(
            context,
            "flags",
            format!("unknown component flags 0x{:x}", descriptor.flags & !COMPONENT_FLAGS_MASK),
        ));
    }
    validate_cstr(descriptor.attachment_component, context, "attachment_component", false, false)?;
    validate_cstr(descriptor.attachment_socket, context, "attachment_socket", false, false)?;
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验枚举条目的名称、蓝图判别值范围与元数据。
pub fn validate_enum_value_descriptor(
    descriptor: &sys::RsScriptEnumValueDescriptor,
) -> ScriptResult<()> {
    let context = "script enum value descriptor";
    validate_required_name(descriptor.name, context, "name")?;
    if !(0..=i64::from(u8::MAX)).contains(&descriptor.value) {
        return Err(field_error(
            context,
            "value",
            format!("discriminant {} is outside 0..=255", descriptor.value),
        ));
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验结构体字段描述符的名称、类型标签、标志位、偏移与元数据。
pub fn validate_struct_field_descriptor(
    descriptor: &sys::RsScriptStructFieldDescriptor,
) -> ScriptResult<()> {
    let context = "script struct field descriptor";
    validate_required_name(descriptor.name, context, "name")?;
    validate_type_kind(descriptor.kind, context, "kind")?;
    if descriptor.flags & !PROPERTY_FLAGS_MASK != 0 {
        return Err(field_error(
            context,
            "flags",
            format!("unknown field flags 0x{:x}", descriptor.flags & !PROPERTY_FLAGS_MASK),
        ));
    }
    if descriptor.offset < 0 {
        return Err(field_error(
            context,
            "offset",
            format!("negative field offset {}", descriptor.offset),
        ));
    }
    validate_optional_path(descriptor.type_path, context, "type_path")?;
    validate_cstr(descriptor.default_string, context, "default_string", false, false)?;
    if !descriptor.type_tree.is_null() {
        // SAFETY: 类型树由静态表持有。
        validate_type_descriptor(unsafe { &*descriptor.type_tree })?;
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验脚本类描述符的头部、表计数、名称唯一性与回调配对。
pub fn validate_class_descriptor(descriptor: &sys::RsScriptClassDescriptor) -> ScriptResult<()> {
    let context = "script class descriptor";
    validate_header(
        descriptor.abi_version,
        descriptor.size,
        sys::SCRIPT_ABI_VERSION,
        size_of::<sys::RsScriptClassDescriptor>(),
        context,
    )?;
    validate_required_name(descriptor.class_name, context, "class_name")?;
    validate_optional_path(descriptor.base_class_path, context, "base_class_path")?;
    validate_optional_path(descriptor.config_name, context, "config_name")?;
    validate_cstr(descriptor.module_name, context, "module_name", false, true)?;
    validate_cstr(descriptor.module_version, context, "module_version", false, false)?;

    if descriptor.class_flags & !CLASS_FLAGS_MASK != 0 {
        return Err(field_error(
            context,
            "class_flags",
            format!("unknown class flags 0x{:x}", descriptor.class_flags & !CLASS_FLAGS_MASK),
        ));
    }
    if descriptor.feature_flags & !CLASS_FEATURE_FLAGS_MASK != 0 {
        return Err(field_error(
            context,
            "feature_flags",
            format!(
                "unknown class feature flags 0x{:x}",
                descriptor.feature_flags & !CLASS_FEATURE_FLAGS_MASK
            ),
        ));
    }
    if descriptor.create_instance.is_some() != descriptor.destroy_instance.is_some() {
        return Err(field_error(
            context,
            "create_instance",
            "create and destroy callbacks must be provided together",
        ));
    }
    if descriptor.feature_flags & sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE != 0
        && (descriptor.create_instance.is_none() || descriptor.destroy_instance.is_none())
    {
        return Err(field_error(
            context,
            "feature_flags",
            "declared instance state requires create and destroy callbacks",
        ));
    }
    if descriptor.feature_flags & sys::SCRIPT_CLASS_FEATURE_MODULE_INFO != 0
        && descriptor.module_name.is_null()
    {
        return Err(field_error(
            context,
            "module_name",
            "module info feature requires a module name",
        ));
    }

    let functions =
        validated_table(descriptor.functions, descriptor.function_count, context, "functions")?;
    let mut function_names = HashSet::new();
    for function in functions {
        validate_function_descriptor(function)?;
        // SAFETY: 函数校验确保名称非空。
        let key = unsafe { CStr::from_ptr(function.name) }.to_bytes();
        if !function_names.insert(key) {
            return Err(field_error(context, "functions", "duplicate function name"));
        }
    }

    let properties =
        validated_table(descriptor.properties, descriptor.property_count, context, "properties")?;
    let mut property_names = HashSet::new();
    for property in properties {
        validate_property_descriptor(property)?;
        // SAFETY: 属性校验确保名称非空。
        let key = unsafe { CStr::from_ptr(property.name) }.to_bytes();
        if !property_names.insert(key) {
            return Err(field_error(context, "properties", "duplicate property name"));
        }
    }

    let components =
        validated_table(descriptor.components, descriptor.component_count, context, "components")?;
    let mut component_names = HashSet::new();
    for component in components {
        validate_component_descriptor(component)?;
        // SAFETY: 组件校验确保名称非空。
        let key = unsafe { CStr::from_ptr(component.name) }.to_bytes();
        if !component_names.insert(key) {
            return Err(field_error(context, "components", "duplicate component name"));
        }
    }

    let interfaces =
        validated_table(descriptor.interfaces, descriptor.interface_count, context, "interfaces")?;
    let mut interface_names = HashSet::new();
    for &interface in interfaces {
        validate_cstr(interface, context, "interfaces", true, true)?;
        // SAFETY: 接口名指针已在上一行校验。
        let key = unsafe { CStr::from_ptr(interface) }.to_bytes();
        if !interface_names.insert(key) {
            return Err(field_error(context, "interfaces", "duplicate interface name"));
        }
    }

    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验脚本结构体描述符的头部、布局声明、字段表与元数据。
pub fn validate_struct_descriptor(descriptor: &sys::RsScriptStructDescriptor) -> ScriptResult<()> {
    let context = "script struct descriptor";
    validate_header(
        descriptor.abi_version,
        descriptor.size,
        sys::SCRIPT_TYPE_ABI_VERSION,
        size_of::<sys::RsScriptStructDescriptor>(),
        context,
    )?;
    validate_required_name(descriptor.name, context, "name")?;
    // SAFETY: 名称已校验；路径可空，非空时为可读 C 字符串。
    let name = unsafe { CStr::from_ptr(descriptor.name) }.to_str().unwrap_or_default();
    validate_type_identity_name(descriptor.path, name, context, "path")?;
    if descriptor.struct_size < 0 || descriptor.struct_align < 0 {
        return Err(field_error(
            context,
            "struct_size",
            format!(
                "invalid Rust layout (size {}, alignment {})",
                descriptor.struct_size, descriptor.struct_align
            ),
        ));
    }
    if descriptor.struct_size > 0 || descriptor.struct_align > 0 {
        if descriptor.struct_align <= 0
            || (descriptor.struct_align & (descriptor.struct_align - 1)) != 0
        {
            return Err(field_error(
                context,
                "struct_align",
                format!("alignment {} is not a positive power of two", descriptor.struct_align),
            ));
        }
        if descriptor.struct_size % descriptor.struct_align != 0 {
            return Err(field_error(
                context,
                "struct_size",
                format!(
                    "size {} is not a multiple of alignment {}",
                    descriptor.struct_size, descriptor.struct_align
                ),
            ));
        }
    }
    let fields = validated_table(descriptor.fields, descriptor.field_count, context, "fields")?;
    let mut field_names = HashSet::new();
    for field in fields {
        validate_struct_field_descriptor(field)?;
        if descriptor.struct_size > 0 && field.offset > descriptor.struct_size {
            return Err(field_error(
                context,
                "fields",
                format!(
                    "field offset {} exceeds struct size {}",
                    field.offset, descriptor.struct_size
                ),
            ));
        }
        // SAFETY: 字段校验确保名称非空。
        let key = unsafe { CStr::from_ptr(field.name) }.to_bytes();
        if !field_names.insert(key) {
            return Err(field_error(context, "fields", "duplicate field name"));
        }
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验脚本枚举描述符的头部、条目表、唯一性与元数据。
pub fn validate_enum_descriptor(descriptor: &sys::RsScriptEnumDescriptor) -> ScriptResult<()> {
    let context = "script enum descriptor";
    validate_header(
        descriptor.abi_version,
        descriptor.size,
        sys::SCRIPT_TYPE_ABI_VERSION,
        size_of::<sys::RsScriptEnumDescriptor>(),
        context,
    )?;
    validate_required_name(descriptor.name, context, "name")?;
    // SAFETY: 名称已校验；路径可空，非空时为可读 C 字符串。
    let name = unsafe { CStr::from_ptr(descriptor.name) }.to_str().unwrap_or_default();
    validate_type_identity_name(descriptor.path, name, context, "path")?;
    if descriptor.value_count <= 0 || descriptor.values.is_null() {
        return Err(field_error(context, "values", "enum requires at least one value"));
    }
    let values = validated_table(descriptor.values, descriptor.value_count, context, "values")?;
    let mut value_names = HashSet::new();
    let mut discriminants = HashSet::new();
    for value in values {
        validate_enum_value_descriptor(value)?;
        // SAFETY: 条目校验确保名称非空。
        let key = unsafe { CStr::from_ptr(value.name) }.to_bytes();
        if !value_names.insert(key) {
            return Err(field_error(context, "values", "duplicate enum value name"));
        }
        if !discriminants.insert(value.value) {
            return Err(field_error(context, "values", "duplicate enum discriminant"));
        }
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验脚本委派描述符的头部、参数表与元数据。
pub fn validate_delegate_descriptor(
    descriptor: &sys::RsScriptDelegateDescriptor,
) -> ScriptResult<()> {
    let context = "script delegate descriptor";
    validate_header(
        descriptor.abi_version,
        descriptor.size,
        sys::SCRIPT_TYPE_ABI_VERSION,
        size_of::<sys::RsScriptDelegateDescriptor>(),
        context,
    )?;
    validate_required_name(descriptor.name, context, "name")?;
    // SAFETY: 名称已校验；路径可空，非空时为可读 C 字符串。
    let name = unsafe { CStr::from_ptr(descriptor.name) }.to_str().unwrap_or_default();
    validate_type_identity_name(descriptor.path, name, context, "path")?;
    if descriptor.param_count > i32::from(u8::MAX) {
        return Err(field_error(
            context,
            "param_count",
            format!("too many parameters ({})", descriptor.param_count),
        ));
    }
    let params = validated_table(descriptor.params, descriptor.param_count, context, "params")?;
    let mut names = HashSet::new();
    let mut has_return = false;
    for param in params {
        validate_param_descriptor(param)?;
        // SAFETY: 参数校验确保名称非空。
        let key = unsafe { CStr::from_ptr(param.name) }.to_bytes();
        if !names.insert(key) {
            return Err(field_error(context, "params", "duplicate parameter name"));
        }
        let flags = ParamFlags::from_bits(param.flags);
        if flags.contains(ParamFlags::RETURN) {
            if has_return {
                return Err(field_error(context, "params", "multiple return value parameters"));
            }
            has_return = true;
        }
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

/// 校验脚本接口描述符的头部、函数表、标志位与元数据。
pub fn validate_interface_descriptor(
    descriptor: &sys::RsScriptInterfaceDescriptor,
) -> ScriptResult<()> {
    let context = "script interface descriptor";
    validate_header(
        descriptor.abi_version,
        descriptor.size,
        sys::SCRIPT_TYPE_ABI_VERSION,
        size_of::<sys::RsScriptInterfaceDescriptor>(),
        context,
    )?;
    validate_required_name(descriptor.name, context, "name")?;
    // SAFETY: 名称已校验；路径可空，非空时为可读 C 字符串。
    let name = unsafe { CStr::from_ptr(descriptor.name) }.to_str().unwrap_or_default();
    validate_type_identity_name(descriptor.path, name, context, "path")?;
    if descriptor.flags & !INTERFACE_FLAGS_MASK != 0 {
        return Err(field_error(
            context,
            "flags",
            format!("unknown interface flags 0x{:x}", descriptor.flags & !INTERFACE_FLAGS_MASK),
        ));
    }
    let functions =
        validated_table(descriptor.functions, descriptor.function_count, context, "functions")?;
    let mut names = HashSet::new();
    for function in functions {
        validate_function_descriptor(function)?;
        // SAFETY: 函数校验确保名称非空。
        let key = unsafe { CStr::from_ptr(function.name) }.to_bytes();
        if !names.insert(key) {
            return Err(field_error(context, "functions", "duplicate function name"));
        }
    }
    validate_metadata_table(descriptor.metadata, descriptor.metadata_count, context)
}

#[cfg(test)]
mod tests {
    use core::mem::{align_of, offset_of, size_of};

    use super::*;

    static META: [MetadataEntry; 1] = [MetadataEntry::new(c"Key".as_ptr(), c"Value".as_ptr())];
    static LEAF: TypeDescriptor =
        TypeDescriptor::new(sys::SCRIPT_TYPE_STRUCT, c"/Script/Test.FLeaf".as_ptr());
    static TREE: TypeDescriptor =
        TypeDescriptor::new(sys::SCRIPT_TYPE_ARRAY, ptr::null()).with_inner(Some(&LEAF));
    static PARAMS: [ParamDescriptor; 2] = [
        ParamDescriptor::new(c"Input".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::In)
            .with_type_tree(Some(&TREE))
            .with_metadata(&META),
        ParamDescriptor::new(
            c"ReturnValue".as_ptr(),
            sys::SCRIPT_TYPE_INT32,
            ParamDirection::Return,
        ),
    ];
    static FUNCTIONS: [FunctionDescriptor; 1] = [FunctionDescriptor::new(
        c"Probe".as_ptr(),
        FunctionFlags::from_bits(sys::SCRIPT_FUNCTION_CALLABLE),
    )
    .with_params(&PARAMS)
    .with_metadata(&META)];
    static PROPERTIES: [PropertyDescriptor; 1] = [PropertyDescriptor::new(
        c"Value".as_ptr(),
        sys::SCRIPT_TYPE_INT32,
        PropertyFlags::from_bits(sys::SCRIPT_PROPERTY_BLUEPRINT_VISIBLE),
    )
    .with_default(1.0)
    .with_type_tree(Some(&LEAF))
    .with_metadata(&META)];
    static COMPONENTS: [ComponentDescriptor; 1] = [ComponentDescriptor::new(
        c"Mesh".as_ptr(),
        c"/Script/Engine.StaticMeshComponent".as_ptr(),
        ComponentFlags::from_bits(sys::SCRIPT_COMPONENT_OVERRIDE),
    )];
    const INTERFACES: [InterfaceName; 1] = [InterfaceName::from_cstr(c"IMyInterface")];
    static FIELDS: [StructFieldDescriptor; 1] = [StructFieldDescriptor::new(
        c"Value".as_ptr(),
        sys::SCRIPT_TYPE_INT32,
        PropertyFlags::from_bits(sys::SCRIPT_PROPERTY_EDIT),
        0,
    )
    .with_type_tree(Some(&LEAF))
    .with_metadata(&META)];
    static VALUES: [EnumValueDescriptor; 2] = [
        EnumValueDescriptor::new(c"Zero".as_ptr(), 0).with_metadata(&META),
        EnumValueDescriptor::new(c"One".as_ptr(), 1),
    ];

    static STRUCT: StructDescriptor =
        StructDescriptor::new(c"FFixture".as_ptr(), c"/Script/Test.FFixture".as_ptr(), 4, 4)
            .with_fields(&FIELDS)
            .with_metadata(&META);
    static ENUM: EnumDescriptor =
        EnumDescriptor::new(c"EFixture".as_ptr(), c"/Script/Test.EFixture".as_ptr())
            .with_values(&VALUES)
            .with_metadata(&META);
    static DELEGATE: DelegateDescriptor = DelegateDescriptor::new(
        c"FFixtureDelegate".as_ptr(),
        c"/Script/Test.FFixtureDelegate".as_ptr(),
    )
    .with_params(&PARAMS)
    .with_metadata(&META);
    static INTERFACE: InterfaceDescriptor =
        InterfaceDescriptor::new(c"IFixture".as_ptr(), c"/Script/Test.IFixture".as_ptr())
            .with_functions(&FUNCTIONS)
            .with_flags(InterfaceFlags::from_bits(
                sys::SCRIPT_INTERFACE_CANNOT_IMPLEMENT_IN_BLUEPRINT,
            ))
            .with_metadata(&META);

    static CLASS: ClassDescriptor =
        ClassDescriptor::new(c"UFixture".as_ptr(), c"/Script/Engine.Actor".as_ptr())
            .with_functions(&FUNCTIONS)
            .with_properties(&PROPERTIES)
            .with_components(&COMPONENTS)
            .with_interfaces(&INTERFACES)
            .with_class_flags(ClassFlags::from_bits(sys::SCRIPT_CLASS_ABSTRACT))
            .with_metadata(&META)
            .with_module_info(c"fixture".as_ptr(), c"1".as_ptr())
            .with_feature_flags(ClassFeatureFlags::from_bits(
                sys::SCRIPT_CLASS_FEATURE_MODULE_INFO,
            ));

    #[test]
    fn wrappers_match_abi_layout_and_header_sizes() {
        macro_rules! check {
            ($wrapper:ty => $raw:ty) => {
                assert_eq!(size_of::<$wrapper>(), size_of::<$raw>());
                assert_eq!(align_of::<$wrapper>(), align_of::<$raw>());
            };
        }
        check!(MetadataEntry => sys::RsScriptMetadataEntry);
        check!(TypeDescriptor => sys::RsScriptTypeDescriptor);
        check!(ParamDescriptor => sys::RsScriptParamDescriptor);
        check!(FunctionDescriptor => sys::RsScriptFunctionDescriptor);
        check!(PropertyDescriptor => sys::RsScriptPropertyDescriptor);
        check!(ComponentDescriptor => sys::RsScriptComponentDescriptor);
        check!(EnumValueDescriptor => sys::RsScriptEnumValueDescriptor);
        check!(StructFieldDescriptor => sys::RsScriptStructFieldDescriptor);
        check!(ClassDescriptor => sys::RsScriptClassDescriptor);
        check!(DelegateDescriptor => sys::RsScriptDelegateDescriptor);
        check!(InterfaceDescriptor => sys::RsScriptInterfaceDescriptor);
        check!(EnumDescriptor => sys::RsScriptEnumDescriptor);
        check!(StructDescriptor => sys::RsScriptStructDescriptor);
        assert_eq!(size_of::<InterfaceName>(), size_of::<*const c_char>());

        assert_eq!(offset_of!(sys::RsScriptClassDescriptor, abi_version), 0);
        assert_eq!(CLASS.into_raw().abi_version, sys::SCRIPT_ABI_VERSION);
        assert_eq!(CLASS.into_raw().size, size_of::<sys::RsScriptClassDescriptor>() as i32);
        assert_eq!(STRUCT.into_raw().abi_version, sys::SCRIPT_TYPE_ABI_VERSION);
        assert_eq!(ENUM.into_raw().abi_version, sys::SCRIPT_TYPE_ABI_VERSION);
        assert_eq!(DELEGATE.into_raw().abi_version, sys::SCRIPT_TYPE_ABI_VERSION);
        assert_eq!(INTERFACE.into_raw().abi_version, sys::SCRIPT_TYPE_ABI_VERSION);
    }

    #[test]
    fn builders_match_previous_macro_defaults() {
        let param =
            ParamDescriptor::new(c"Value".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::In)
                .into_raw();
        assert_eq!(param.name, c"Value".as_ptr());
        assert_eq!(param.kind, sys::SCRIPT_TYPE_INT32);
        assert_eq!(param.flags, 0);
        assert!(param.type_path.is_null());
        assert!(param.type_tree.is_null());
        assert!(param.metadata.is_null());
        assert_eq!(param.metadata_count, 0);

        let property = PropertyDescriptor::new(
            c"Value".as_ptr(),
            sys::SCRIPT_TYPE_INT32,
            PropertyFlags::from_bits(0),
        )
        .into_raw();
        assert_eq!(property.default_value, 0.0);
        assert!(property.default_string.is_null());
        assert_eq!(property.pad, 0);
        assert_eq!(property.inner_kind, 0);
        assert!(property.inner_type_path.is_null());
        assert_eq!(property.key_kind, 0);
        assert!(property.key_type_path.is_null());
        assert_eq!(property.value_kind, 0);
        assert!(property.value_type_path.is_null());
        assert!(property.type_tree.is_null());
        assert!(property.rep_notify.is_null());
        assert!(property.getter.is_null());
        assert!(property.setter.is_null());
        assert!(property.lifetime_condition.is_null());
        assert!(property.metadata.is_null());
        assert_eq!(property.metadata_count, 0);

        let field = StructFieldDescriptor::new(
            c"Value".as_ptr(),
            sys::SCRIPT_TYPE_INT32,
            PropertyFlags::from_bits(0),
            8,
        )
        .into_raw();
        assert_eq!(field.offset, 8);
        assert_eq!(field.pad, 0);
        assert_eq!(field.default_value, 0.0);
        assert!(field.default_string.is_null());
        assert!(field.type_tree.is_null());
        assert!(field.metadata.is_null());
        assert_eq!(field.metadata_count, 0);

        let function = FunctionDescriptor::new(
            c"Probe".as_ptr(),
            FunctionFlags::from_bits(sys::SCRIPT_FUNCTION_CALLABLE),
        )
        .into_raw();
        assert!(function.params.is_null());
        assert_eq!(function.param_count, 0);
        assert!(function.invoke.is_none());
        assert!(function.validate.is_none());
        assert!(function.metadata.is_null());
        assert_eq!(function.metadata_count, 0);

        let component = ComponentDescriptor::new(
            c"Mesh".as_ptr(),
            c"/Script/Engine.StaticMeshComponent".as_ptr(),
            ComponentFlags::from_bits(0),
        )
        .into_raw();
        assert_eq!(component.pad, 0);
        assert!(component.attachment_component.is_null());
        assert!(component.attachment_socket.is_null());
        assert!(component.metadata.is_null());
        assert_eq!(component.metadata_count, 0);

        let class =
            ClassDescriptor::new(c"UFixture".as_ptr(), c"/Script/Engine.Actor".as_ptr()).into_raw();
        assert!(class.functions.is_null());
        assert_eq!(class.function_count, 0);
        assert!(class.properties.is_null());
        assert_eq!(class.property_count, 0);
        assert!(class.components.is_null());
        assert_eq!(class.component_count, 0);
        assert!(class.create_instance.is_none());
        assert!(class.destroy_instance.is_none());
        assert!(class.interfaces.is_null());
        assert_eq!(class.interface_count, 0);
        assert_eq!(class.class_flags, 0);
        assert!(class.get_custom_replication_state.is_none());
        assert!(class.metadata.is_null());
        assert_eq!(class.metadata_count, 0);
        assert!(class.config_name.is_null());
        assert!(class.module_name.is_null());
        assert!(class.module_version.is_null());
        assert_eq!(class.feature_flags, 0);

        let tree = TypeDescriptor::new(sys::SCRIPT_TYPE_INT32, ptr::null()).into_raw();
        assert_eq!(tree.pad, 0);
        assert!(tree.inner.is_null());
        assert!(tree.key.is_null());
    }

    #[test]
    fn empty_tables_keep_macro_pointer_contract() {
        static EMPTY_PARAMS: [ParamDescriptor; 0] = [];
        let (pointer, count) = table_parts(&EMPTY_PARAMS);
        assert_eq!(pointer, EMPTY_PARAMS.as_ptr());
        assert!(!pointer.is_null());
        assert_eq!(count, 0);
        let (pointer, count) = optional_table_parts::<MetadataEntry>(&[]);
        assert!(pointer.is_null());
        assert_eq!(count, 0);
        let descriptor = FunctionDescriptor::new(c"Empty".as_ptr(), FunctionFlags::from_bits(0))
            .with_params(&EMPTY_PARAMS)
            .with_metadata(&[])
            .into_raw();
        assert_eq!(descriptor.params, EMPTY_PARAMS.as_ptr() as *const sys::RsScriptParamDescriptor);
        assert_eq!(descriptor.param_count, 0);
        assert!(descriptor.metadata.is_null());
        assert_eq!(descriptor.metadata_count, 0);
    }

    #[test]
    fn builder_counts_match_slice_lengths() {
        let class = CLASS.as_raw();
        assert_eq!(class.function_count, FUNCTIONS.len() as i32);
        assert_eq!(class.property_count, PROPERTIES.len() as i32);
        assert_eq!(class.component_count, COMPONENTS.len() as i32);
        assert_eq!(class.interface_count, INTERFACES.len() as i32);
        assert_eq!(class.metadata_count, META.len() as i32);
        assert_eq!(FUNCTIONS[0].as_raw().param_count, PARAMS.len() as i32);
        assert_eq!(INTERFACE.as_raw().function_count, FUNCTIONS.len() as i32);
        assert_eq!(STRUCT.as_raw().field_count, FIELDS.len() as i32);
        assert_eq!(ENUM.as_raw().value_count, VALUES.len() as i32);
        assert_eq!(DELEGATE.as_raw().param_count, PARAMS.len() as i32);
        assert_eq!(PARAMS[0].as_raw().metadata_count, META.len() as i32);
    }

    #[test]
    fn param_direction_flags_match_host_values() {
        for (direction, flags) in [
            (ParamDirection::In, 0),
            (ParamDirection::Out, sys::SCRIPT_PARAM_OUT),
            (ParamDirection::InOut, sys::SCRIPT_PARAM_OUT | sys::SCRIPT_PARAM_REFERENCE),
            (ParamDirection::ConstRef, sys::SCRIPT_PARAM_CONST),
            (ParamDirection::Return, sys::SCRIPT_PARAM_RETURN),
        ] {
            assert_eq!(direction.flags().bits(), flags);
            assert!(direction.flags().is_valid());
            assert_eq!(ParamFlags::from_direction(direction).bits(), flags);
        }
        assert!(
            !ParamFlags::from_bits(sys::SCRIPT_PARAM_OUT | sys::SCRIPT_PARAM_RETURN).is_valid()
        );
        assert!(!ParamFlags::from_bits(sys::SCRIPT_PARAM_REFERENCE).is_valid());
    }

    #[test]
    fn valid_descriptors_pass_validation() {
        CLASS.validate().unwrap();
        validate_class_descriptor(&CLASS.into_raw()).unwrap();
        STRUCT.validate().unwrap();
        ENUM.validate().unwrap();
        DELEGATE.validate().unwrap();
        INTERFACE.validate().unwrap();
        validate_function_descriptor(FUNCTIONS[0].as_raw()).unwrap();
        validate_property_descriptor(PROPERTIES[0].as_raw()).unwrap();
        validate_component_descriptor(COMPONENTS[0].as_raw()).unwrap();
        validate_struct_field_descriptor(FIELDS[0].as_raw()).unwrap();
        validate_enum_value_descriptor(VALUES[0].as_raw()).unwrap();
        validate_type_descriptor(TREE.as_raw()).unwrap();
        validate_metadata_entry(META[0].as_raw()).unwrap();
    }

    #[test]
    fn invalid_param_descriptors_are_rejected() {
        let mut raw =
            ParamDescriptor::new(c"Value".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::In)
                .into_raw();
        raw.name = ptr::null();
        assert_eq!(
            validate_param_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.name = c"".as_ptr();
        assert_eq!(
            validate_param_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.name = c"Value".as_ptr();
        raw.kind = 9999;
        assert_eq!(
            validate_param_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.kind = sys::SCRIPT_TYPE_INT32;
        raw.flags = sys::SCRIPT_PARAM_OUT | sys::SCRIPT_PARAM_RETURN;
        assert_eq!(
            validate_param_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.flags = sys::SCRIPT_PARAM_OUT | sys::SCRIPT_PARAM_REFERENCE;
        raw.metadata_count = 1;
        raw.metadata = ptr::null();
        assert_eq!(
            validate_param_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }

    #[test]
    fn invalid_type_descriptors_are_rejected() {
        let mut raw = TypeDescriptor::new(sys::SCRIPT_TYPE_ARRAY, ptr::null()).into_raw();
        assert_eq!(
            validate_type_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.kind = sys::SCRIPT_TYPE_INT32;
        raw.kind = 9999;
        assert_eq!(
            validate_type_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.kind = sys::SCRIPT_TYPE_MAP;
        raw.inner = ptr::null();
        raw.key = ptr::null();
        assert_eq!(
            validate_type_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }

    #[test]
    fn invalid_function_descriptors_are_rejected() {
        let duplicate_params = [
            ParamDescriptor::new(c"Value".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::In),
            ParamDescriptor::new(c"Value".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::In),
        ];
        let mut raw =
            FunctionDescriptor::new(c"Probe".as_ptr(), FunctionFlags::from_bits(0)).into_raw();
        raw.params = duplicate_params.as_ptr() as *const sys::RsScriptParamDescriptor;
        raw.param_count = duplicate_params.len() as i32;
        assert_eq!(
            validate_function_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );

        let two_returns = [
            ParamDescriptor::new(c"A".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::Return),
            ParamDescriptor::new(c"B".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::Return),
        ];
        raw.params = two_returns.as_ptr() as *const sys::RsScriptParamDescriptor;
        raw.param_count = two_returns.len() as i32;
        assert_eq!(
            validate_function_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );

        let mut raw =
            FunctionDescriptor::new(c"Probe".as_ptr(), FunctionFlags::from_bits(0)).into_raw();
        raw.flags = sys::SCRIPT_FUNCTION_WITH_VALIDATION;
        assert_eq!(
            validate_function_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.flags = 1 << 30;
        assert_eq!(
            validate_function_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }

    #[test]
    fn invalid_property_and_field_descriptors_are_rejected() {
        let mut property = PropertyDescriptor::new(
            c"Value".as_ptr(),
            sys::SCRIPT_TYPE_INT32,
            PropertyFlags::from_bits(0),
        )
        .into_raw();
        property.name = ptr::null();
        assert_eq!(
            validate_property_descriptor(&property).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        property.name = c"Value".as_ptr();
        property.flags = 1 << 30;
        assert_eq!(
            validate_property_descriptor(&property).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        property.flags = 0;
        property.kind = sys::SCRIPT_TYPE_MAP;
        property.inner_kind = 0;
        assert_eq!(
            validate_property_descriptor(&property).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );

        let mut field = StructFieldDescriptor::new(
            c"Value".as_ptr(),
            sys::SCRIPT_TYPE_INT32,
            PropertyFlags::from_bits(0),
            0,
        )
        .into_raw();
        field.offset = -1;
        assert_eq!(
            validate_struct_field_descriptor(&field).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        field.offset = 0;
        field.kind = 9999;
        assert_eq!(
            validate_struct_field_descriptor(&field).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }

    #[test]
    fn invalid_components_and_enum_values_are_rejected() {
        let mut component = ComponentDescriptor::new(
            c"Mesh".as_ptr(),
            c"/Script/Engine.StaticMeshComponent".as_ptr(),
            ComponentFlags::from_bits(0),
        )
        .into_raw();
        component.class_path = ptr::null();
        assert_eq!(
            validate_component_descriptor(&component).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        component.class_path = c"/Script/Engine.StaticMeshComponent".as_ptr();
        component.flags = 1 << 30;
        assert_eq!(
            validate_component_descriptor(&component).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );

        let mut value = EnumValueDescriptor::new(c"Zero".as_ptr(), 0).into_raw();
        value.value = 256;
        assert_eq!(
            validate_enum_value_descriptor(&value).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        value.value = -1;
        assert_eq!(
            validate_enum_value_descriptor(&value).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        value.value = 0;
        value.name = ptr::null();
        assert_eq!(
            validate_enum_value_descriptor(&value).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }

    unsafe extern "C" fn noop_instance(_: u64) {}

    #[test]
    fn invalid_class_descriptors_are_rejected() {
        let mut raw = CLASS.into_raw();
        raw.abi_version += 1;
        assert_eq!(
            validate_class_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = CLASS.into_raw();
        raw.size -= 1;
        assert_eq!(
            validate_class_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = CLASS.into_raw();
        raw.class_name = ptr::null();
        assert_eq!(
            validate_class_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = CLASS.into_raw();
        raw.properties = ptr::null();
        assert_eq!(
            validate_class_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = CLASS.into_raw();
        raw.class_flags = 1 << 30;
        assert_eq!(
            validate_class_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = CLASS.into_raw();
        raw.feature_flags |= sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE;
        assert_eq!(
            validate_class_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = CLASS.into_raw();
        raw.create_instance = Some(noop_instance);
        assert_eq!(
            validate_class_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }

    #[test]
    fn invalid_struct_enum_delegate_and_interface_descriptors_are_rejected() {
        let mut raw = STRUCT.into_raw();
        raw.abi_version += 1;
        assert_eq!(
            validate_struct_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = STRUCT.into_raw();
        raw.struct_align = 3;
        assert_eq!(
            validate_struct_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = STRUCT.into_raw();
        raw.path = c"/Script/Test.FOther".as_ptr();
        assert_eq!(
            validate_struct_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );

        let duplicate_values = [
            EnumValueDescriptor::new(c"Zero".as_ptr(), 0),
            EnumValueDescriptor::new(c"Zero".as_ptr(), 1),
        ];
        let mut raw = ENUM.into_raw();
        raw.values = duplicate_values.as_ptr() as *const sys::RsScriptEnumValueDescriptor;
        raw.value_count = duplicate_values.len() as i32;
        assert_eq!(
            validate_enum_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let duplicate_discriminants = [
            EnumValueDescriptor::new(c"Zero".as_ptr(), 0),
            EnumValueDescriptor::new(c"Other".as_ptr(), 0),
        ];
        raw.values = duplicate_discriminants.as_ptr() as *const sys::RsScriptEnumValueDescriptor;
        assert_eq!(
            validate_enum_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = ENUM.into_raw();
        raw.value_count = 0;
        raw.values = ptr::null();
        assert_eq!(
            validate_enum_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );

        let duplicate_params = [
            ParamDescriptor::new(c"Value".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::In),
            ParamDescriptor::new(c"Value".as_ptr(), sys::SCRIPT_TYPE_INT32, ParamDirection::In),
        ];
        let mut raw = DELEGATE.into_raw();
        raw.params = duplicate_params.as_ptr() as *const sys::RsScriptParamDescriptor;
        raw.param_count = duplicate_params.len() as i32;
        assert_eq!(
            validate_delegate_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );

        let mut raw = INTERFACE.into_raw();
        raw.flags = 1 << 30;
        assert_eq!(
            validate_interface_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let mut raw = INTERFACE.into_raw();
        raw.path = c"/Script/Test.IOther".as_ptr();
        assert_eq!(
            validate_interface_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        let duplicate_functions = [
            FunctionDescriptor::new(c"Probe".as_ptr(), FunctionFlags::from_bits(0)),
            FunctionDescriptor::new(c"Probe".as_ptr(), FunctionFlags::from_bits(0)),
        ];
        let mut raw = INTERFACE.into_raw();
        raw.functions = duplicate_functions.as_ptr() as *const sys::RsScriptFunctionDescriptor;
        raw.function_count = duplicate_functions.len() as i32;
        assert_eq!(
            validate_interface_descriptor(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }

    #[test]
    fn invalid_metadata_entries_are_rejected() {
        let mut raw = MetadataEntry::new(c"Key".as_ptr(), c"Value".as_ptr()).into_raw();
        raw.key = ptr::null();
        assert_eq!(
            validate_metadata_entry(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.key = c"".as_ptr();
        assert_eq!(
            validate_metadata_entry(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        raw.key = c"Key".as_ptr();
        raw.value = ptr::null();
        assert_eq!(
            validate_metadata_entry(&raw).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
    }
}
