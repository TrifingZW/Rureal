//! 从导出的 JSON 解析得到的反射模型。
//!
//! 输入使用 schema v2，并携带独立的 IR 版本。

use std::collections::BTreeMap;

/// UHT JSON 的模式版本。
pub const SCHEMA_VERSION: u64 = 2;

/// UHT 导出与绑定生成之间的 IR 版本。
pub const IR_VERSION: u64 = 1;

/// 实际发射的具体适配入口。不同具体类型可以覆盖同一个 UE 通配节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedThunkAdapter {
    /// 原通配节点 `/Script/Module.Class::Function`，不是布局查找目标。
    pub source: String,
    /// 有具体 UHT 签名的原生函数 `/Script/Module.Class::Function`。
    pub adapter: String,
    /// 名称分配完成后的 Rust `Type::method`，可直接用于调用点。
    pub rust_method: String,
}

/// 一次生成运行的摘要。
#[derive(Clone, Debug)]
pub struct GenerateReport {
    /// 参与本次生成的输入文件。
    pub inputs: Vec<String>,
    /// 解析到的类数量。
    pub classes: usize,
    /// 解析到的结构体数量。
    pub structs: usize,
    /// 解析到的枚举数量。
    pub enums: usize,
    /// 实际生成的函数数量（含具体适配入口，不含被隔离的原节点）。
    pub functions: usize,
    /// `functions` 中的类型安全适配器子集，按实际入口逐项追踪，不重复累计。
    pub typed_thunk_adapters: Vec<TypedThunkAdapter>,
    /// 被网络语义隔离的函数及原因；包含完整 UE 身份，不计为可调用入口。
    pub rpc_exclusions: Vec<String>,
    /// 本次生成是否改写了输出文件。
    pub changed: bool,
}

/// 反射类型的完整身份：可选 UE 路径与短名。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TypeName {
    /// 形如 `/Script/Module.Type` 的完整路径；只有短名时为空。
    pub(crate) path: Option<String>,
    /// UE 短名，例如 `AActor`、`FVector`、`EKind`。
    pub(crate) name: String,
}

impl TypeName {
    pub(crate) fn from_short(name: impl Into<String>) -> Self {
        Self {
            path: None,
            name: name.into(),
        }
    }

    pub(crate) fn from_path(path: impl Into<String>) -> Self {
        let path = path.into();
        let name = path.rsplit('.').next().unwrap_or_default().to_string();
        Self {
            path: Some(path),
            name,
        }
    }
}

impl From<&str> for TypeName {
    fn from(value: &str) -> Self {
        if value.starts_with('/') {
            Self::from_path(value)
        } else {
            Self::from_short(value)
        }
    }
}

impl From<String> for TypeName {
    fn from(value: String) -> Self {
        if value.starts_with('/') {
            Self::from_path(value)
        } else {
            Self::from_short(value)
        }
    }
}

/// 生成器理解的类型引用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TypeRef {
    Double,
    Float,
    Bool,
    Uint8,
    Int32,
    /// UE 确实存在但当前运行时 ABI 没有对应种类；解析后逐成员隔离。
    Uint32,
    Int64,
    Uint64,
    Int16,
    Uint16,
    Int8,
    String,
    Name,
    Text,
    Utf8String,
    Struct(TypeName),
    Enum(TypeName),
    Object(TypeName),
    Class(TypeName),
    Interface(TypeName),
    SoftObject(TypeName),
    SoftClass(TypeName),
    WeakObject(TypeName),
    LazyObject(TypeName),
    FieldPath,
    Array(Box<TypeRef>),
    Set(Box<TypeRef>),
    Map(Box<TypeRef>, Box<TypeRef>),
    Optional(Box<TypeRef>),
    /// 仅能作为类属性表达的委托；调用帧无法编组。
    Delegate(DelegateKind),
    /// 已知形状但当前生成器不支持的种类；只隔离所在成员。
    Unsupported(String),
}

impl TypeRef {
    pub(crate) fn kind(&self) -> Option<rureal_sys::type_rules::TypeKind> {
        use rureal_sys::type_rules::TypeKind as Kind;

        Some(match self {
            Self::Double => Kind::Double,
            Self::Float => Kind::Float,
            Self::Bool => Kind::Bool,
            Self::Uint8 => Kind::UInt8,
            Self::Int32 => Kind::Int32,
            Self::Uint32 => Kind::UInt32,
            Self::Int64 => Kind::Int64,
            Self::Uint64 => Kind::UInt64,
            Self::Int16 => Kind::Int16,
            Self::Uint16 => Kind::UInt16,
            Self::Int8 => Kind::Int8,
            Self::String => Kind::String,
            Self::Name => Kind::Name,
            Self::Text => Kind::Text,
            Self::Utf8String => Kind::Utf8String,
            Self::Struct(_) => Kind::Struct,
            Self::Enum(_) => Kind::Enum,
            Self::Object(_) => Kind::Object,
            Self::Class(_) => Kind::Class,
            Self::Interface(_) => Kind::Interface,
            Self::SoftObject(_) => Kind::SoftObject,
            Self::SoftClass(_) => Kind::SoftClass,
            Self::WeakObject(_) => Kind::WeakObject,
            Self::LazyObject(_) => Kind::LazyObject,
            Self::FieldPath => Kind::FieldPath,
            Self::Array(_) => Kind::Array,
            Self::Set(_) => Kind::Set,
            Self::Map(_, _) => Kind::Map,
            Self::Optional(_) => Kind::Optional,
            Self::Delegate(_) => Kind::Delegate,
            Self::Unsupported(_) => return None,
        })
    }
}

/// 委托种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DelegateKind {
    Multicast,
    Single,
    Sparse,
}

impl DelegateKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Multicast => "multicast",
            Self::Single => "single",
            Self::Sparse => "sparse",
        }
    }
}

/// 形参方向，由显式 `direction` 或`out`/`ref`/`const` 标志归一化得到。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParamDirection {
    /// 只读按值输入。
    In,
    /// 纯输出：调用前不写入，调用后读取。
    Out,
    /// 输入并输出引用。
    InOut,
    /// 只读引用输入。
    ConstRef,
}

impl ParamDirection {
    pub(crate) fn from_snapshot_name(name: &str) -> Option<Self> {
        match name {
            "value" => Some(Self::In),
            "in_out" | "ref" => Some(Self::InOut),
            "constref" | "const" => Some(Self::ConstRef),
            _ => Self::from_canonical_snapshot_name(name),
        }
    }

    fn from_canonical_snapshot_name(name: &str) -> Option<Self> {
        Some(match name {
            "in" => Self::In,
            "out" => Self::Out,
            "inout" => Self::InOut,
            "const_ref" => Self::ConstRef,
            _ => return None,
        })
    }

    /// Classify a complete set of flags using the same table as the UHT exporter.
    pub(crate) fn from_uht_flags(out: bool, by_ref: bool, is_const: bool) -> Self {
        match rureal_sys::ue_param_direction(out, by_ref, is_const) {
            rureal_sys::PARAM_DIRECTION_IN => Self::In,
            rureal_sys::PARAM_DIRECTION_OUT => Self::Out,
            rureal_sys::PARAM_DIRECTION_INOUT => Self::InOut,
            rureal_sys::PARAM_DIRECTION_CONST_REF => Self::ConstRef,
            _ => unreachable!("invalid UE parameter direction code"),
        }
    }

    /// Partial flags may corroborate an explicit direction without fully determining it.
    pub(crate) fn matches_uht_flags(
        self,
        out: Option<bool>,
        by_ref: Option<bool>,
        is_const: Option<bool>,
    ) -> bool {
        let possibilities = |flag: Option<bool>| flag.map_or([false, true], |bit| [bit; 2]);
        for out in possibilities(out) {
            for by_ref in possibilities(by_ref) {
                for is_const in possibilities(is_const) {
                    if Self::from_uht_flags(out, by_ref, is_const) == self {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(crate) fn reads_output(self) -> bool {
        matches!(self, Self::Out | Self::InOut)
    }
}

/// Defaults carried by schema fields or UHT metadata; rendering checks the destination type.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DefaultValue {
    Null,
    Bool(bool),
    Integer(i64),
    Unsigned(u64),
    Float(f64),
    String(String),
    /// Verbatim CPP_Default_* metadata, not necessarily a Rust literal.
    Cpp(String),
}

pub(crate) struct ParamDef {
    pub(crate) name: String,
    pub(crate) rust_name: Option<String>,
    pub(crate) ty: TypeRef,
    pub(crate) direction: ParamDirection,
    /// `ConstRef` 可由多组标志归一化得到；普通 RPC 仍须单独排除 CPF_OutParm。
    pub(crate) uht_out: bool,
    pub(crate) default: Option<DefaultValue>,
    pub(crate) metadata: BTreeMap<String, String>,
}

impl Clone for ParamDef {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            rust_name: self.rust_name.clone(),
            ty: self.ty.clone(),
            direction: self.direction,
            uht_out: self.uht_out,
            default: self.default.clone(),
            metadata: self.metadata.clone(),
        }
    }
}

impl ParamDef {
    pub(crate) fn metadata_name(&self) -> Option<&str> {
        self.metadata
            .get("ScriptName")
            .map(String::as_str)
            .or(self.rust_name.as_deref())
            .map(str::trim)
    }
}

/// 函数的反射入口类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionKind {
    Normal,
    Static,
    BlueprintEvent,
    BlueprintPure,
    Native,
    Rpc,
    CustomThunk,
    Wildcard,
    /// 在类默认对象（CDO）上调用。
    Cdo,
}

impl FunctionKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Static => "static",
            Self::BlueprintEvent => "blueprint_event",
            Self::BlueprintPure => "blueprint_pure",
            Self::Native => "native",
            Self::Rpc => "rpc",
            Self::CustomThunk => "custom_thunk",
            Self::Wildcard => "wildcard",
            Self::Cdo => "cdo",
        }
    }

    pub(crate) fn is_static_entry(self) -> bool {
        matches!(self, Self::Static | Self::Cdo)
    }
}

/// Declared callspace; `Local` does not guarantee local runtime dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallSpace {
    Local,
    Server,
    Client,
    NetMulticast,
}

impl CallSpace {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Server => "server",
            Self::Client => "client",
            Self::NetMulticast => "net_multicast",
        }
    }
}

// EFunctionFlags from UE 5.8's UObject/Script.h. FUNC_Native by itself does not
// select a different generated entry: ordinary UFUNCTIONs can be native.
pub(crate) const FUNC_STATIC: u32 = 0x0000_2000;
pub(crate) const FUNC_NATIVE: u32 = 0x0000_0400;
pub(crate) const FUNC_EVENT: u32 = 0x0000_0800 | 0x0800_0000;
pub(crate) const FUNC_DELEGATE: u32 = 0x0001_0000 | 0x0010_0000;
pub(crate) const FUNC_NET: u32 = 0x0000_0040;
pub(crate) const FUNC_NET_REQUEST: u32 = 0x0000_0100;
pub(crate) const FUNC_NET_RESPONSE: u32 = 0x0000_1000;
pub(crate) const FUNC_NET_MULTICAST: u32 = 0x0000_4000;
pub(crate) const FUNC_NET_SERVER: u32 = 0x0020_0000;
pub(crate) const FUNC_HAS_OUT_PARMS: u32 = 0x0040_0000;
pub(crate) const FUNC_NET_CLIENT: u32 = 0x0100_0000;
pub(crate) const FUNC_NET_TARGETS: u32 = FUNC_NET_MULTICAST | FUNC_NET_SERVER | FUNC_NET_CLIENT;
/// `WithValidation` 标志。UE 5.8 UHT 把它设在 RPC 发送函数上；配套的 `_Validate`
/// 实现是普通 C++ 虚函数，通常不单独反射。
pub(crate) const FUNC_NET_VALIDATE: u32 = 0x8000_0000;
pub(crate) const FUNC_NETWORK: u32 = FUNC_NET_VALIDATE
    | 0x0000_0080
    | FUNC_NET
    | FUNC_NET_REQUEST
    | FUNC_NET_RESPONSE
    | FUNC_NET_TARGETS;

pub(crate) struct FunctionDef {
    pub(crate) name: String,
    pub(crate) rust_name: Option<String>,
    pub(crate) kind: FunctionKind,
    pub(crate) callspace: CallSpace,
    pub(crate) flags: u32,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) output: Option<TypeRef>,
    pub(crate) metadata: BTreeMap<String, String>,
}

impl Clone for FunctionDef {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            rust_name: self.rust_name.clone(),
            kind: self.kind,
            callspace: self.callspace,
            flags: self.flags,
            params: self.params.clone(),
            output: self.output.clone(),
            metadata: self.metadata.clone(),
        }
    }
}

impl FunctionDef {
    pub(crate) fn is_static(&self) -> bool {
        self.kind.is_static_entry()
    }

    /// 单独反射的 `_Validate` 回调不是可发送入口；发送函数自身携带
    /// `FUNC_NetValidate` 只表示它要求网络层验证。
    pub(crate) fn is_net_validate_callback(&self) -> bool {
        self.flags & FUNC_NET_VALIDATE != 0 && self.name.to_ascii_lowercase().ends_with("_validate")
    }

    pub(crate) fn metadata_name(&self) -> Option<&str> {
        self.metadata
            .get("ScriptName")
            .map(String::as_str)
            .or(self.rust_name.as_deref())
            .map(str::trim)
    }
}

/// The reflected argument order and result of a delegate property, when exported.
#[derive(Clone)]
pub(crate) struct DelegateSignature {
    pub(crate) params: Vec<ParamDef>,
    pub(crate) output: Option<TypeRef>,
}

pub(crate) struct PropertyDef {
    pub(crate) name: String,
    pub(crate) rust_name: Option<String>,
    pub(crate) ty: TypeRef,
    pub(crate) flags: u32,
    pub(crate) read_only: bool,
    /// True when UHT knows the host will reject whole-property replacement.
    pub(crate) property_replacement_unsupported: bool,
    pub(crate) getter: Option<String>,
    pub(crate) setter: Option<String>,
    pub(crate) delegate_signature: Option<DelegateSignature>,
    pub(crate) default: Option<DefaultValue>,
    pub(crate) metadata: BTreeMap<String, String>,
}

impl Clone for PropertyDef {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            rust_name: self.rust_name.clone(),
            ty: self.ty.clone(),
            flags: self.flags,
            read_only: self.read_only,
            property_replacement_unsupported: self.property_replacement_unsupported,
            getter: self.getter.clone(),
            setter: self.setter.clone(),
            delegate_signature: self.delegate_signature.clone(),
            default: self.default.clone(),
            metadata: self.metadata.clone(),
        }
    }
}

impl PropertyDef {
    pub(crate) fn metadata_name(&self) -> Option<&str> {
        self.metadata
            .get("ScriptName")
            .map(String::as_str)
            .or(self.rust_name.as_deref())
            .map(str::trim)
    }

    pub(crate) fn has_named_getter(&self) -> bool {
        self.getter.is_some()
            || self.metadata.keys().any(|key| key.eq_ignore_ascii_case("BlueprintGetter"))
    }

    pub(crate) fn has_named_setter(&self) -> bool {
        self.setter.is_some()
            || self.metadata.keys().any(|key| key.eq_ignore_ascii_case("BlueprintSetter"))
    }

    /// Blueprint 只读标志或显式只读约束。
    pub(crate) fn is_read_only(&self) -> bool {
        self.read_only || self.flags & PROPERTY_BLUEPRINT_READ_ONLY != 0
    }
}

pub(crate) struct ClassDef {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) module: String,
    pub(crate) rust_name: Option<String>,
    pub(crate) super_path: Option<String>,
    pub(crate) interfaces: Vec<String>,
    pub(crate) is_interface: bool,
    pub(crate) functions: Vec<FunctionDef>,
    pub(crate) properties: Vec<PropertyDef>,
    pub(crate) flags: u32,
    pub(crate) metadata: BTreeMap<String, String>,
}

impl Clone for ClassDef {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            path: self.path.clone(),
            module: self.module.clone(),
            rust_name: self.rust_name.clone(),
            super_path: self.super_path.clone(),
            interfaces: self.interfaces.clone(),
            is_interface: self.is_interface,
            functions: self.functions.clone(),
            properties: self.properties.clone(),
            flags: self.flags,
            metadata: self.metadata.clone(),
        }
    }
}

impl ClassDef {
    pub(crate) fn metadata_name(&self) -> Option<&str> {
        self.metadata
            .get("ScriptName")
            .map(String::as_str)
            .or(self.rust_name.as_deref())
            .map(str::trim)
    }
}

pub(crate) struct StructFieldDef {
    pub(crate) name: String,
    pub(crate) ty: TypeRef,
    pub(crate) read_only: bool,
    pub(crate) property_replacement_unsupported: bool,
}

impl Clone for StructFieldDef {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            ty: self.ty.clone(),
            read_only: self.read_only,
            property_replacement_unsupported: self.property_replacement_unsupported,
        }
    }
}

pub(crate) struct StructDef {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) module: String,
    pub(crate) rust_name: Option<String>,
    pub(crate) fields: Vec<StructFieldDef>,
    pub(crate) alignment: Option<u32>,
    pub(crate) metadata: BTreeMap<String, String>,
}

impl Clone for StructDef {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            path: self.path.clone(),
            module: self.module.clone(),
            rust_name: self.rust_name.clone(),
            fields: self.fields.clone(),
            alignment: self.alignment,
            metadata: self.metadata.clone(),
        }
    }
}

impl StructDef {
    pub(crate) fn metadata_name(&self) -> Option<&str> {
        self.metadata
            .get("ScriptName")
            .map(String::as_str)
            .or(self.rust_name.as_deref())
            .map(str::trim)
    }
}

/// 枚举/标志的实际底层整数类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnumUnderlying {
    Int8,
    Uint8,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Int64,
    Uint64,
}

impl EnumUnderlying {
    pub(crate) fn rust_repr(self) -> &'static str {
        match self {
            Self::Int8 => "i8",
            Self::Uint8 => "u8",
            Self::Int16 => "i16",
            Self::Uint16 => "u16",
            Self::Int32 => "i32",
            Self::Uint32 => "u32",
            Self::Int64 => "i64",
            Self::Uint64 => "u64",
        }
    }

    pub(crate) fn range(self) -> (i128, i128) {
        match self {
            Self::Int8 => (i128::from(i8::MIN), i128::from(i8::MAX)),
            Self::Uint8 => (0, i128::from(u8::MAX)),
            Self::Int16 => (i128::from(i16::MIN), i128::from(i16::MAX)),
            Self::Uint16 => (0, i128::from(u16::MAX)),
            Self::Int32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
            Self::Uint32 => (0, i128::from(u32::MAX)),
            Self::Int64 => (i128::from(i64::MIN), i128::from(i64::MAX)),
            Self::Uint64 => (0, i128::from(u64::MAX)),
        }
    }
}

pub(crate) struct EnumVariant {
    pub(crate) name: String,
    pub(crate) value: i128,
}

impl Clone for EnumVariant {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            value: self.value,
        }
    }
}

pub(crate) struct EnumDef {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) module: String,
    pub(crate) rust_name: Option<String>,
    pub(crate) underlying: EnumUnderlying,
    pub(crate) is_flags: bool,
    pub(crate) variants: Vec<EnumVariant>,
    pub(crate) metadata: BTreeMap<String, String>,
}

impl Clone for EnumDef {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            path: self.path.clone(),
            module: self.module.clone(),
            rust_name: self.rust_name.clone(),
            underlying: self.underlying,
            is_flags: self.is_flags,
            variants: self.variants.clone(),
            metadata: self.metadata.clone(),
        }
    }
}

impl EnumDef {
    pub(crate) fn metadata_name(&self) -> Option<&str> {
        self.metadata
            .get("ScriptName")
            .map(String::as_str)
            .or(self.rust_name.as_deref())
            .map(str::trim)
    }
}

/// `UPROPERTY` Blueprint 只读标志（与 `rureal_sys::SCRIPT_PROPERTY_BLUEPRINT_READ_ONLY` 对齐）。
pub(crate) const PROPERTY_BLUEPRINT_READ_ONLY: u32 = 4;
