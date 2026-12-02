//! 从导出的 JSON 解析得到的反射模型。

/// 本生成器所理解的模式版本。
pub const SCHEMA_VERSION: u64 = 1;

/// 一次生成运行的摘要。
pub struct GenerateReport {
    /// 参与本次生成的输入文件。
    pub inputs: Vec<String>,
    /// 生成的类数量。
    pub classes: usize,
    /// 生成的结构体数量。
    pub structs: usize,
    /// 生成的函数数量。
    pub functions: usize,
    /// 本次生成是否改写了输出文件。
    pub changed: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum TypeRef {
    Double,
    Float,
    Bool,
    Uint8,
    Int32,
    Int64,
    Uint64,
    Int16,
    Uint16,
    Int8,
    String,
    Name,
    Text,
    Utf8String,
    Struct(String),
    Object,
    Class,
    Interface,
    SoftObject,
    SoftClass,
    Enum(String),
    Array(Box<TypeRef>),
    Set(Box<TypeRef>),
    Map(Box<TypeRef>, Box<TypeRef>),
}

pub(crate) struct ParamDef {
    pub(crate) name: String,
    pub(crate) ty: TypeRef,
    pub(crate) is_out: bool,
    pub(crate) is_const: bool,
    pub(crate) is_ref: bool,
}

pub(crate) struct FunctionDef {
    pub(crate) name: String,
    pub(crate) is_static: bool,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) output: Option<TypeRef>,
}

pub(crate) struct ClassDef {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) super_path: Option<String>,
    pub(crate) functions: Vec<FunctionDef>,
}

pub(crate) struct StructDef {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) fields: Vec<(String, String)>,
}
