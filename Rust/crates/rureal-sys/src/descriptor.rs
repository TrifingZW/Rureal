//! 枚举、结构体、接口与委托描述符。

use core::ffi::c_char;

use crate::script::{
    RsScriptFunctionDescriptor, RsScriptMetadataEntry, RsScriptParamDescriptor,
    RsScriptTypeDescriptor,
};

/// 枚举、结构体与接口描述符的 ABI 版本。
pub const SCRIPT_TYPE_ABI_VERSION: i32 = 8;

/// 接口不能在蓝图中实现。
pub const SCRIPT_INTERFACE_CANNOT_IMPLEMENT_IN_BLUEPRINT: u32 = 1;

/// 以 Blueprint 多播委派签名形式导出的 Rust trait。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptDelegateDescriptor {
    pub abi_version: i32,
    pub size: i32,
    pub name: *const c_char,
    pub path: *const c_char,
    pub params: *const RsScriptParamDescriptor,
    pub param_count: i32,
    /// 委托签名级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

// SAFETY: 委派描述符是由宏生成的不可变静态量。
unsafe impl Send for RsScriptDelegateDescriptor {}
unsafe impl Sync for RsScriptDelegateDescriptor {}

/// 以 Blueprint 接口形式导出的 Rust trait。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptInterfaceDescriptor {
    pub abi_version: i32,
    pub size: i32,
    pub name: *const c_char,
    pub path: *const c_char,
    pub functions: *const RsScriptFunctionDescriptor,
    pub function_count: i32,
    /// 由 [`SCRIPT_INTERFACE_*`] 位掩码组合的接口标志。
    pub flags: u32,
    /// 接口级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

// SAFETY: 接口描述符是由宏生成的不可变静态量。
unsafe impl Send for RsScriptInterfaceDescriptor {}
unsafe impl Sync for RsScriptInterfaceDescriptor {}

/// 单个枚举条目。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptEnumValueDescriptor {
    pub name: *const c_char,
    pub value: i64,
    /// 枚举条目级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

/// 以 UEnum 形式导出的 Rust 枚举。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptEnumDescriptor {
    pub abi_version: i32,
    pub size: i32,
    pub name: *const c_char,
    pub path: *const c_char,
    pub values: *const RsScriptEnumValueDescriptor,
    pub value_count: i32,
    pub pad: i32,
    /// 枚举级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

/// 以 UScriptStruct 形式导出的 Rust 结构体的一个字段。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptStructFieldDescriptor {
    pub name: *const c_char,
    pub kind: u32,
    pub flags: u32,
    pub type_path: *const c_char,
    /// 在 Rust `#[repr(C)]` 结构体内的字节偏移。
    pub offset: i32,
    pub pad: i32,
    /// 数值或布尔类型的默认值。
    pub default_value: f64,
    /// UTF-8 字符串默认值；不存在时为 null。
    pub default_string: *const c_char,
    /// 递归类型树；优先于上述扁平的字段信息。
    pub type_tree: *const RsScriptTypeDescriptor,
    /// 字段级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

/// 以 UScriptStruct 形式导出的 Rust 结构体。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsScriptStructDescriptor {
    pub abi_version: i32,
    pub size: i32,
    pub name: *const c_char,
    pub path: *const c_char,
    pub struct_size: i32,
    pub struct_align: i32,
    pub fields: *const RsScriptStructFieldDescriptor,
    pub field_count: i32,
    pub pad: i32,
    /// 结构体级元数据。
    pub metadata: *const RsScriptMetadataEntry,
    pub metadata_count: i32,
}

// SAFETY: 描述符是由宏生成的不可变静态量，且仅在游戏线程上读取。
unsafe impl Send for RsScriptEnumValueDescriptor {}
unsafe impl Sync for RsScriptEnumValueDescriptor {}
unsafe impl Send for RsScriptEnumDescriptor {}
unsafe impl Sync for RsScriptEnumDescriptor {}
unsafe impl Send for RsScriptStructFieldDescriptor {}
unsafe impl Sync for RsScriptStructFieldDescriptor {}
unsafe impl Send for RsScriptStructDescriptor {}
unsafe impl Sync for RsScriptStructDescriptor {}
