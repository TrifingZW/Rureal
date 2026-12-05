//! 脚本类与类型描述符。

use core::ffi::c_char;

// 脚本类与类型描述符

/// 交给宿主的脚本类描述符版本。
pub const SCRIPT_ABI_VERSION: i32 = 23;
/// 宿主仍接受的最低脚本类描述符版本。
pub const SCRIPT_MIN_ABI_VERSION: i32 = 22;

/// 脚本类描述符可选特性位。
pub const SCRIPT_CLASS_FEATURE_MODULE_INFO: u64 = 1 << 0;

/// 通用描述符扩展作用域。
pub const SCRIPT_EXTENSION_SCOPE_MODULE: u32 = 1;
pub const SCRIPT_EXTENSION_SCOPE_CLASS: u32 = 2;
pub const SCRIPT_EXTENSION_SCOPE_FUNCTION: u32 = 3;
pub const SCRIPT_EXTENSION_SCOPE_PROPERTY: u32 = 4;

/// 已知扩展类型。
pub const SCRIPT_EXTENSION_MODULE_INFO: u32 = 1;

/// 按作用域与所有者路径键控的通用扩展记录。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptExtension {
    pub scope: u32,
    pub kind: u32,
    pub size: i32,
    pub data_size: i32,
    pub owner_path: *const c_char,
    pub data: *const core::ffi::c_void,
}

/// 模块信息扩展载荷。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsModuleInfoExtension {
    pub schema_version: i32,
    pub pad: i32,
    pub module_name: *const c_char,
    pub module_version: *const c_char,
}

const _: () = {
    let pointer = core::mem::size_of::<usize>();
    assert!(core::mem::size_of::<RsScriptExtension>() == pointer * 2 + 16);
    assert!(core::mem::size_of::<RsModuleInfoExtension>() == pointer * 2 + 8);
};

/// 脚本函数描述符使用的函数标志。
pub const SCRIPT_FUNCTION_CALLABLE: u32 = 1;
pub const SCRIPT_FUNCTION_EVENT: u32 = 2;
pub const SCRIPT_FUNCTION_TICK: u32 = 4;
pub const SCRIPT_FUNCTION_BLUEPRINT_PURE: u32 = 8;
pub const SCRIPT_FUNCTION_BLUEPRINT_EVENT: u32 = 16;
pub const SCRIPT_FUNCTION_SERVER: u32 = 32;
pub const SCRIPT_FUNCTION_CLIENT: u32 = 64;
pub const SCRIPT_FUNCTION_NET_MULTICAST: u32 = 128;
pub const SCRIPT_FUNCTION_RELIABLE: u32 = 256;
pub const SCRIPT_FUNCTION_BLUEPRINT_INTERNAL_USE_ONLY: u32 = 512;
pub const SCRIPT_FUNCTION_EXEC: u32 = 1024;
pub const SCRIPT_FUNCTION_BLUEPRINT_AUTHORITY_ONLY: u32 = 2048;
pub const SCRIPT_FUNCTION_BLUEPRINT_COSMETIC: u32 = 4096;
pub const SCRIPT_FUNCTION_CALL_IN_EDITOR: u32 = 8192;
pub const SCRIPT_FUNCTION_WITH_VALIDATION: u32 = 16384;
pub const SCRIPT_FUNCTION_STATIC: u32 = 32768;
pub const SCRIPT_FUNCTION_BLUEPRINT_IMPLEMENTABLE_EVENT: u32 = 65536;

/// 单个元数据键值对；键与值均为 UTF-8。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptMetadataEntry {
    pub key: *const c_char,
    pub value: *const c_char,
}

/// 函数参数、属性与结构体字段共用的类型种类。
pub const SCRIPT_TYPE_INT32: u32 = 1;
pub const SCRIPT_TYPE_FLOAT: u32 = 2;
pub const SCRIPT_TYPE_DOUBLE: u32 = 3;
pub const SCRIPT_TYPE_BOOL: u32 = 4;
pub const SCRIPT_TYPE_UINT8: u32 = 5;
pub const SCRIPT_TYPE_STRING: u32 = 6;
pub const SCRIPT_TYPE_NAME: u32 = 7;
pub const SCRIPT_TYPE_OBJECT: u32 = 8;
pub const SCRIPT_TYPE_STRUCT: u32 = 9;
pub const SCRIPT_TYPE_DELEGATE: u32 = 10;
pub const SCRIPT_TYPE_ARRAY: u32 = 11;
pub const SCRIPT_TYPE_MAP: u32 = 12;
pub const SCRIPT_TYPE_SET: u32 = 13;
pub const SCRIPT_TYPE_INTERFACE: u32 = 14;
pub const SCRIPT_TYPE_ENUM: u32 = 15;
pub const SCRIPT_TYPE_CLASS: u32 = 16;
pub const SCRIPT_TYPE_TEXT: u32 = 17;
pub const SCRIPT_TYPE_SOFT_OBJECT: u32 = 18;
pub const SCRIPT_TYPE_SOFT_CLASS: u32 = 19;
pub const SCRIPT_TYPE_OPTIONAL: u32 = 20;
pub const SCRIPT_TYPE_DELEGATE_SINGLE: u32 = 21;
pub const SCRIPT_TYPE_INT64: u32 = 22;
pub const SCRIPT_TYPE_UINT64: u32 = 23;
pub const SCRIPT_TYPE_INT16: u32 = 24;
pub const SCRIPT_TYPE_UINT16: u32 = 25;
pub const SCRIPT_TYPE_INT8: u32 = 26;
pub const SCRIPT_TYPE_WEAK_OBJECT: u32 = 27;
pub const SCRIPT_TYPE_UTF8_STRING: u32 = 28;
pub const SCRIPT_TYPE_LAZY_OBJECT: u32 = 29;
pub const SCRIPT_TYPE_FIELD_PATH: u32 = 30;

/// 容器元素访问时的选择侧。
pub const SCRIPT_SIDE_VALUE: u32 = 0;
pub const SCRIPT_SIDE_KEY: u32 = 1;

/// 宿主可识别的脚本类标志。
pub const SCRIPT_CLASS_ABSTRACT: u32 = 1 << 0;
pub const SCRIPT_CLASS_DEFAULT_CONFIG: u32 = 1 << 1;
pub const SCRIPT_CLASS_CONFIG: u32 = 1 << 2;
pub const SCRIPT_CLASS_TRANSIENT: u32 = 1 << 3;
pub const SCRIPT_CLASS_OPTIONAL: u32 = 1 << 4;
pub const SCRIPT_CLASS_NOT_PLACEABLE: u32 = 1 << 5;
pub const SCRIPT_CLASS_PER_OBJECT_CONFIG: u32 = 1 << 6;
pub const SCRIPT_CLASS_EDIT_INLINE_NEW: u32 = 1 << 7;
pub const SCRIPT_CLASS_COLLAPSE_CATEGORIES: u32 = 1 << 8;
pub const SCRIPT_CLASS_CONST: u32 = 1 << 9;
pub const SCRIPT_CLASS_DEFAULT_TO_INSTANCED: u32 = 1 << 10;
pub const SCRIPT_CLASS_HIDDEN: u32 = 1 << 11;
pub const SCRIPT_CLASS_HIDE_DROP_DOWN: u32 = 1 << 12;
pub const SCRIPT_CLASS_GLOBAL_USER_CONFIG: u32 = 1 << 13;
pub const SCRIPT_CLASS_DEPRECATED: u32 = 1 << 14;
pub const SCRIPT_CLASS_MINIMAL_API: u32 = 1 << 15;
pub const SCRIPT_CLASS_REQUIRED_API: u32 = 1 << 16;

/// 宿主可识别的属性标志。
pub const SCRIPT_PROPERTY_EDIT: u32 = 1;
pub const SCRIPT_PROPERTY_BLUEPRINT_VISIBLE: u32 = 2;
pub const SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY: u32 = 4;
pub const SCRIPT_PROPERTY_COMPONENT: u32 = 8;
pub const SCRIPT_PROPERTY_BLUEPRINT_ASSIGNABLE: u32 = 16;
pub const SCRIPT_PROPERTY_REPLICATED: u32 = 32;
pub const SCRIPT_PROPERTY_ROOT_COMPONENT: u32 = 64;
pub const SCRIPT_PROPERTY_EDIT_DEFAULTS_ONLY: u32 = 128;
pub const SCRIPT_PROPERTY_EDIT_INSTANCE_ONLY: u32 = 256;
pub const SCRIPT_PROPERTY_ADVANCED_DISPLAY: u32 = 512;
pub const SCRIPT_PROPERTY_EXPOSE_ON_SPAWN: u32 = 1024;
pub const SCRIPT_PROPERTY_SAVE_GAME: u32 = 2048;
pub const SCRIPT_PROPERTY_TRANSIENT: u32 = 4096;
pub const SCRIPT_PROPERTY_DUPLICATE_TRANSIENT: u32 = 8192;
pub const SCRIPT_PROPERTY_NO_CLEAR: u32 = 16384;
pub const SCRIPT_PROPERTY_FIELD_NOTIFY: u32 = 32768;
pub const SCRIPT_PROPERTY_BLUEPRINT_INTERNAL_USE_ONLY: u32 = 65536;
pub const SCRIPT_PROPERTY_CONFIG: u32 = 1 << 17;
pub const SCRIPT_PROPERTY_INSTANCED: u32 = 1 << 18;
pub const SCRIPT_PROPERTY_EXPORT: u32 = 1 << 19;
pub const SCRIPT_PROPERTY_EDIT_FIXED_SIZE: u32 = 1 << 20;
pub const SCRIPT_PROPERTY_EDIT_CONST: u32 = 1 << 21;
pub const SCRIPT_PROPERTY_ASSET_REGISTRY_SEARCHABLE: u32 = 1 << 22;

/// 宿主可识别的参数标志。
pub const SCRIPT_PARAM_OUT: u32 = 1;
pub const SCRIPT_PARAM_RETURN: u32 = 2;
pub const SCRIPT_PARAM_REFERENCE: u32 = 4;
pub const SCRIPT_PARAM_CONST: u32 = 8;

/// 组件描述符标志。
pub const SCRIPT_COMPONENT_OVERRIDE: u32 = 1;

/// 单次脚本函数调用的缓冲区布局。
///
/// `param_offsets` 按描述符顺序为每个非返回值参数提供一个条目。
/// 当调用方不需要返回值时，`return_address` 为 null。
#[repr(C)]
pub struct RsScriptCallContext {
    pub params: *mut u8,
    pub param_offsets: *const i32,
    pub return_address: *mut u8,
    pub reserved: i32,
    /// 当前调用的宿主 `UFunction`；脚本调用之外为 null。
    pub function: *const core::ffi::c_void,
}

/// 为某个对象调用脚本函数；成功时返回 0，panic 时返回非 0。
pub type ScriptInvokeFn =
    unsafe extern "C" fn(object_id: u64, context: *const RsScriptCallContext) -> i32;

/// RPC 校验函数；返回 0 表示通过，非 0 表示拒绝。
pub type ScriptValidateFn =
    unsafe extern "C" fn(object_id: u64, context: *const RsScriptCallContext) -> i32;

/// 自定义复制条件回调；返回位掩码。
pub type ScriptCustomReplicationFn = unsafe extern "C" fn(object_id: u64) -> u32;

/// 创建或销毁脚本对象的 Rust 侧内容。
pub type ScriptInstanceFn = unsafe extern "C" fn(object_id: u64);

/// 一个脚本函数参数或返回值。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptParamDescriptor {
    pub name: *const c_char,
    pub kind: u32,
    pub flags: u32,
    /// 对象类路径、结构体路径，或其他类型的无 NUL 静态字符串。
    pub type_path: *const c_char,
    /// 递归类型树；优先于上述扁平字段。
    pub type_tree: *const RsScriptTypeDescriptor,
    /// 参数级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

/// 一个导出到宿主的脚本函数。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptFunctionDescriptor {
    pub name: *const c_char,
    pub flags: u32,
    pub params: *const RsScriptParamDescriptor,
    pub param_count: i32,
    pub invoke: Option<ScriptInvokeFn>,
    /// RPC 校验跳板；仅 `with_validation` 函数非空。
    pub validate: Option<ScriptValidateFn>,
    /// 函数级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

/// 用于嵌套容器与接口值的递归类型描述。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptTypeDescriptor {
    pub kind: u32,
    pub pad: u32,
    /// 对象/结构体/接口路径；基元类型为 null。
    pub type_path: *const c_char,
    /// 数组/集合元素或映射值类型；叶节点为 null。
    pub inner: *const RsScriptTypeDescriptor,
    /// 映射键类型；其他情况为 null。
    pub key: *const RsScriptTypeDescriptor,
}

/// 访问路径中的一段容器下钻。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptPathSegment {
    /// 容器种类：数组、映射或集合。
    pub kind: u32,
    /// 容器内的元素索引。
    pub index: i32,
    /// 映射的选择侧：值或键。
    pub side: u32,
    pub pad: u32,
}

/// 嵌套容器访问器使用的属性路径。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptAccessPath {
    /// 属性名；点号分隔的名称用于寻址嵌套结构体字段。
    pub property: *const c_char,
    pub segments: *const RsScriptPathSegment,
    pub segment_count: i32,
    pub pad: i32,
    /// 在容器下钻之后应用的点号分隔结构体字段。
    pub field: *const c_char,
}

/// 一个导出到宿主的脚本属性。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptPropertyDescriptor {
    pub name: *const c_char,
    pub kind: u32,
    pub flags: u32,
    /// 对象类路径或结构体路径；基元类型为 null。
    pub type_path: *const c_char,
    pub default_value: f64,
    /// 字符串属性的 UTF-8 默认值；其他情况为 null。
    pub default_string: *const c_char,
    pub pad: u32,
    /// 数组/集合属性的元素种类；标量属性为 0。
    pub inner_kind: u32,
    pub inner_type_path: *const c_char,
    /// 映射属性的键种类；其他情况为 0。
    pub key_kind: u32,
    pub key_type_path: *const c_char,
    /// 映射属性的值种类；其他情况为 0。
    pub value_kind: u32,
    pub value_type_path: *const c_char,
    /// 递归类型树；优先于上述扁平字段。
    pub type_tree: *const RsScriptTypeDescriptor,
    /// RepNotify 函数名；其他情况为 null。
    pub rep_notify: *const c_char,
    /// Blueprint getter 函数名；其他情况为 null。
    pub getter: *const c_char,
    /// Blueprint setter 函数名；其他情况为 null。
    pub setter: *const c_char,
    /// 复制生命周期条件；null 表示无条件。
    pub lifetime_condition: *const c_char,
    /// 属性级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

/// 用于映射/集合写入的类型擦除值。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptValue {
    pub kind: u32,
    pub pad: u32,
    pub number: f64,
    /// UTF-8 字符串指针；仅在宿主调用期间有效。
    pub string: *const c_char,
    pub object: u64,
}

/// 一个导出到宿主的默认组件。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptComponentDescriptor {
    pub name: *const c_char,
    pub class_path: *const c_char,
    pub flags: u32,
    pub pad: u32,
    /// 父组件变量名；null 表示挂在根组件下。
    pub attachment_component: *const c_char,
    /// 父组件上的插槽名；null 表示无插槽。
    pub attachment_socket: *const c_char,
    /// 组件级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

/// 一个导出到宿主的脚本类。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptClassDescriptor {
    pub abi_version: i32,
    pub size: i32,
    pub class_name: *const c_char,
    pub base_class_path: *const c_char,
    pub functions: *const RsScriptFunctionDescriptor,
    pub function_count: i32,
    pub properties: *const RsScriptPropertyDescriptor,
    pub property_count: i32,
    pub components: *const RsScriptComponentDescriptor,
    pub component_count: i32,
    pub create_instance: Option<ScriptInstanceFn>,
    pub destroy_instance: Option<ScriptInstanceFn>,
    /// 本类实现的接口名称列表。
    pub interfaces: *const *const c_char,
    pub interface_count: i32,
    /// 由 [`SCRIPT_CLASS_*`] 位掩码组合的类标志。
    pub class_flags: u32,
    /// 自定义复制条件回调；未声明时为 `None`。
    pub get_custom_replication_state: Option<ScriptCustomReplicationFn>,
    /// 类级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
    /// 自定义配置文件名称；null 表示沿用基类。
    pub config_name: *const c_char,
    /// ABI 23 可选尾部：模块名与版本；旧模块可以省略。
    pub module_name: *const c_char,
    pub module_version: *const c_char,
    pub feature_flags: u64,
}

const _: () = {
    assert!(core::mem::align_of::<RsScriptClassDescriptor>() == core::mem::size_of::<usize>());
};

// SAFETY: 这些描述符仅在游戏线程上读取。
unsafe impl Send for RsScriptParamDescriptor {}
unsafe impl Sync for RsScriptParamDescriptor {}
unsafe impl Send for RsScriptMetadataEntry {}
unsafe impl Sync for RsScriptMetadataEntry {}
unsafe impl Send for RsScriptFunctionDescriptor {}
unsafe impl Sync for RsScriptFunctionDescriptor {}
unsafe impl Send for RsScriptPropertyDescriptor {}
unsafe impl Sync for RsScriptPropertyDescriptor {}
unsafe impl Send for RsScriptTypeDescriptor {}
unsafe impl Sync for RsScriptTypeDescriptor {}
unsafe impl Send for RsScriptPathSegment {}
unsafe impl Sync for RsScriptPathSegment {}
unsafe impl Send for RsScriptAccessPath {}
unsafe impl Sync for RsScriptAccessPath {}

const _: () = {
    let pointer = core::mem::size_of::<usize>();
    assert!(core::mem::size_of::<RsScriptTypeDescriptor>() == pointer * 3 + 8);
    assert!(core::mem::size_of::<RsScriptPathSegment>() == 16);
    assert!(core::mem::size_of::<RsScriptAccessPath>() == pointer * 3 + 8);
};
unsafe impl Send for RsScriptComponentDescriptor {}
unsafe impl Sync for RsScriptComponentDescriptor {}
unsafe impl Send for RsScriptClassDescriptor {}
unsafe impl Sync for RsScriptClassDescriptor {}
