//! Strongly typed Rureal reflection IR domain model.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Free-form exporter metadata associated with a reflection item.
pub type Metadata = BTreeMap<String, String>;

/// Complete normalized reflection snapshot emitted by the UHT exporter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RurealSnapshot {
    /// Structural schema version of the exporter JSON.
    pub schema_version: u64,
    /// Semantic version of this IR model.
    pub ir_version: u64,
    /// Version string reported by the exporter.
    pub exporter_version: String,
    /// Engine and target identity that produced this snapshot.
    pub engine: EngineIdentity,
    /// ABI fingerprint calculated by the generator when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abi_fingerprint: Option<String>,
    /// Typed capability and limit manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<CapabilityManifest>,
    /// Types referenced by this snapshot but intentionally not defined here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_types: Vec<ExternalTypeDef>,
    /// All exported reflection types, keyed by canonical path during validation.
    #[serde(default)]
    pub types: Vec<TypeDef>,
    /// Missing or isolated items reported by the exporter.
    #[serde(default)]
    pub diagnostics: Vec<ExportDiagnostic>,
}

/// Engine and target identity for a snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EngineIdentity {
    pub version: String,
    pub target: String,
    pub target_type: String,
    pub configuration: String,
    pub platform: String,
    pub architecture: String,
    pub module: String,
}

/// Canonical identity for a nominal Unreal reflection type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TypeKey {
    /// Canonical path such as `/Script/Engine.Actor`.
    pub path: String,
    /// Unreal short name; used for Rust identifiers and diagnostics only.
    pub short_name: String,
}

/// Nominal reflection type category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NominalKind {
    Class,
    Struct,
    Enum,
    Interface,
    Delegate,
    Builtin,
}

/// Explicit reason a referenced type is not defined in this snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExternalOrigin {
    /// An engine type exported by another module or shard.
    EngineNotExported,
    /// A runtime-provided dynamic type.
    Dynamic,
}

/// Stable reason why a referenced type is not defined inside this snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExternalReasonCode {
    /// The type is declared by another module that was exported in the same session.
    ExportedInOtherModule,
    /// The referenced UHT declaration was not part of this export session.
    NotInUhtSession,
    /// The referenced UHT type has no engine reflection name to export under.
    UnnamedDeclaration,
}

/// Explicit declaration of a type referenced by this snapshot but not defined inside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalTypeDef {
    pub key: TypeKey,
    pub kind: NominalKind,
    pub origin: ExternalOrigin,
    pub reason_code: ExternalReasonCode,
    pub reason: String,
    pub capabilities: TypeCapabilities,
}

/// Binding outcome assigned by the exporter's safety analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BindingStatus {
    /// The declaration can participate in generated bindings.
    Generated,
    /// The declaration is retained as metadata only and must not be bound by value.
    MetadataOnly,
}

/// Binding status and stable reason for a declaration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BindingInfo {
    pub status: BindingStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl BindingInfo {
    /// Generated declarations carry no unbound reason.
    pub fn generated() -> Self {
        Self {
            status: BindingStatus::Generated,
            reason_code: None,
            reason: None,
        }
    }

    /// Metadata-only declarations must explain why binding is unavailable.
    pub fn metadata_only(code: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            status: BindingStatus::MetadataOnly,
            reason_code: Some(code.into()),
            reason: Some(reason.into()),
        }
    }
}

/// Explicit capabilities of a nominal type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TypeCapabilities {
    pub hashable: bool,
    pub value_param: bool,
    pub out_param: bool,
    pub const_ref_param: bool,
    pub return_value: bool,
}

impl TypeCapabilities {
    /// All capabilities enabled.
    pub const fn all() -> Self {
        Self {
            hashable: true,
            value_param: true,
            out_param: true,
            const_ref_param: true,
            return_value: true,
        }
    }

    /// All capabilities disabled.
    pub const fn none() -> Self {
        Self {
            hashable: false,
            value_param: false,
            out_param: false,
            const_ref_param: false,
            return_value: false,
        }
    }

    /// Default capabilities derived from a nominal type kind when no manifest override exists.
    pub const fn for_kind(kind: NominalKind) -> Self {
        match kind {
            // Explicit layout proof decides struct by-value capability; callers
            // with a metadata-only binding must use `none()` instead.
            NominalKind::Struct => Self {
                hashable: false,
                value_param: true,
                out_param: true,
                const_ref_param: true,
                return_value: true,
            },
            NominalKind::Class => Self::all(),
            NominalKind::Enum => Self::all(),
            NominalKind::Interface => Self {
                hashable: false,
                value_param: true,
                out_param: true,
                const_ref_param: true,
                return_value: true,
            },
            NominalKind::Delegate => Self {
                hashable: false,
                value_param: true,
                out_param: true,
                const_ref_param: true,
                return_value: true,
            },
            NominalKind::Builtin => Self::all(),
        }
    }
}

/// Capability and structural limit manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilityManifest {
    /// Negotiated protocol/capability names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protocol: Vec<String>,
    /// Maximum nested Array/Set/Map wrappers along any type path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_container_depth: Option<u32>,
    /// Per-type capability overrides keyed by canonical type path.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub types: BTreeMap<String, TypeCapabilities>,
}

/// Top-level reflection type definition, tagged by its nominal kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum TypeDef {
    Class(ClassDef),
    Struct(StructDef),
    Enum(EnumDef),
    Interface(InterfaceDef),
    Delegate(DelegateDef),
    Builtin(BuiltinDef),
}

/// Reflected script or engine class.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClassDef {
    pub key: TypeKey,
    /// Owning UHT module short name; must match the snapshot engine module.
    pub module: String,
    /// UHT package source name that declared this type.
    pub package: String,
    /// Export and binding outcome of this declaration.
    pub binding: BindingInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, rename = "super", skip_serializing_if = "Option::is_none")]
    pub super_class: Option<TypeKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<TypeKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertyDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FunctionDef>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flags: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Reflected engine or script struct.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructDef {
    pub key: TypeKey,
    /// Owning UHT module short name; must match the snapshot engine module.
    pub module: String,
    /// UHT package source name that declared this type.
    pub package: String,
    /// Export and binding outcome of this declaration.
    pub binding: BindingInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<StructFieldDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<LayoutProof>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Reflected enum.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnumDef {
    pub key: TypeKey,
    /// Owning UHT module short name; must match the snapshot engine module.
    pub module: String,
    /// UHT package source name that declared this type.
    pub package: String,
    /// Export and binding outcome of this declaration.
    pub binding: BindingInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    pub underlying: IntegerWidth,
    #[serde(default)]
    pub flags: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<EnumVariantDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Reflected interface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InterfaceDef {
    pub key: TypeKey,
    /// Owning UHT module short name; must match the snapshot engine module.
    pub module: String,
    /// UHT package source name that declared this type.
    pub package: String,
    /// Export and binding outcome of this declaration.
    pub binding: BindingInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FunctionDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Reflected delegate signature type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegateDef {
    pub key: TypeKey,
    /// Owning UHT module short name; must match the snapshot engine module.
    pub module: String,
    /// UHT package source name that declared this type.
    pub package: String,
    /// Export and binding outcome of this declaration.
    pub binding: BindingInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(rename = "delegateKind")]
    pub delegate_kind: DelegateKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamDef>,
    #[serde(default, rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_type: Option<ParamDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Builtin type record; its wire rules remain in the shared type tables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BuiltinDef {
    pub key: TypeKey,
    /// Owning UHT module short name; must match the snapshot engine module.
    pub module: String,
    /// UHT package source name that declared this type.
    pub package: String,
    /// Export and binding outcome of this declaration.
    pub binding: BindingInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// A reference to a reflected type, carrying only the shape of the type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TypeRef {
    pub shape: TypeShape,
}

/// Shape of a reflected type or builtin/container instantiation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum TypeShape {
    Scalar {
        scalar: ScalarKind,
    },
    String {
        encoding: StringEncoding,
    },
    Object {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class: Option<TypeKey>,
        reference: ObjectRefKind,
    },
    Struct {
        key: TypeKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<LayoutProof>,
    },
    Enum {
        key: TypeKey,
        underlying: IntegerWidth,
        #[serde(default)]
        flags: bool,
    },
    Interface {
        key: TypeKey,
    },
    Delegate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<TypeKey>,
        #[serde(rename = "delegateKind")]
        delegate_kind: DelegateKind,
    },
    FieldPath,
    Array {
        element: Box<TypeRef>,
    },
    Set {
        element: Box<TypeRef>,
    },
    Map {
        key: Box<TypeRef>,
        value: Box<TypeRef>,
    },
    Optional {
        inner: Box<TypeRef>,
    },
    Unsupported {
        code: String,
        reason: String,
    },
}

/// Scalar categories shared by properties, parameters and containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScalarKind {
    Bool,
    Int8,
    Int16,
    Int32,
    Int64,
    #[serde(rename = "UInt8")]
    Uint8,
    #[serde(rename = "UInt16")]
    Uint16,
    #[serde(rename = "UInt32")]
    Uint32,
    #[serde(rename = "UInt64")]
    Uint64,
    Float,
    Double,
}

/// String-like representation categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StringEncoding {
    FString,
    Utf8,
    Ansi,
    Name,
    Text,
    Utf8String,
}

/// Object reference categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjectRefKind {
    Object,
    Class,
    Interface,
    Weak,
    Lazy,
    SoftObject,
    SoftClass,
}

/// Integer storage width for enums and layout metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IntegerWidth {
    Int8,
    Int16,
    Int32,
    Int64,
    #[serde(rename = "UInt8")]
    Uint8,
    #[serde(rename = "UInt16")]
    Uint16,
    #[serde(rename = "UInt32")]
    Uint32,
    #[serde(rename = "UInt64")]
    Uint64,
}

/// Delegate categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DelegateKind {
    Multicast,
    Single,
    Sparse,
}

/// Reflected property definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PropertyDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    #[serde(default)]
    pub capabilities: PropertyCapabilities,
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub getter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegate_signature: Option<DelegateSignatureDef>,
    #[serde(default, rename = "default", skip_serializing_if = "Option::is_none")]
    pub default_value: Option<DefaultValue>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flags: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Reflected delegate property signature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegateSignatureDef {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamDef>,
    #[serde(default, rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypeRef>,
}

/// Explicit capabilities of a reflected property.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct PropertyCapabilities {
    pub readable: bool,
    pub writable: bool,
    pub replaceable: bool,
    pub hashable: bool,
    pub frame_slot: bool,
    pub container_element: bool,
}

/// Reflected function definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FunctionDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamDef>,
    #[serde(default, rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_type: Option<ParamDef>,
    #[serde(default)]
    pub capabilities: FunctionCapabilities,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flags: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Explicit capabilities of a reflected function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct FunctionCapabilities {
    pub callable: bool,
    pub event: bool,
    pub rpc: bool,
    pub frame_layout_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thunk_kind: Option<ThunkKind>,
}

/// Native thunk category for a reflected function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThunkKind {
    Regular,
    CustomThunk,
    Wildcard,
    TypedAdapter,
}

/// Reflected parameter or return slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParamDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    pub direction: ParamDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<u32>,
    #[serde(default, rename = "default", skip_serializing_if = "Option::is_none")]
    pub default_value: Option<DefaultValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Normalized parameter direction independent of storage flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ParamDirection {
    #[serde(rename = "in")]
    In,
    #[serde(rename = "out")]
    Out,
    #[serde(rename = "inout")]
    InOut,
    #[serde(rename = "const_ref")]
    ConstRef,
}

/// Default value carried by exporter metadata or schema fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "PascalCase", deny_unknown_fields)]
pub enum DefaultValue {
    Null,
    Bool {
        value: bool,
    },
    Integer {
        value: i64,
    },
    Unsigned {
        value: u64,
    },
    Float {
        value: f64,
    },
    String {
        value: String,
    },
    Cpp {
        text: String,
    },
}

/// Reflected struct field definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructFieldDef {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub property_replacement_unsupported: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

/// Reflected enum variant definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnumVariantDef {
    pub name: String,
    #[serde(with = "i128_number")]
    pub value: i128,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: Metadata,
}

mod i128_number {
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &i128, serializer: S) -> Result<S::Ok, S::Error> {
        if let Ok(signed) = i64::try_from(*value) {
            serializer.serialize_i64(signed)
        } else if let Ok(unsigned) = u64::try_from(*value) {
            serializer.serialize_u64(unsigned)
        } else {
            Err(serde::ser::Error::custom("enum value does not fit in a 64-bit integer"))
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i128, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = i128;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a signed or unsigned 64-bit integer")
            }

            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(i128::from(value))
            }

            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(i128::from(value))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// Verified byte layout for a mirrorable struct.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayoutProof {
    pub size: u32,
    pub align: u32,
    pub mirrorable: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_offsets: Vec<FieldOffset>,
}

/// Byte offset and size of one verified struct field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldOffset {
    pub name: String,
    pub offset: u32,
    pub size: u32,
}

/// Structured diagnostic emitted by the exporter or validator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportDiagnostic {
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_key: Option<TypeKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

/// Severity for an IR diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Info,
}

/// UHT module classification, matching EpicGames.Core `UHTModuleType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModuleType {
    Program,
    EngineRuntime,
    EngineUncooked,
    EngineDeveloper,
    EngineEditor,
    EngineThirdParty,
    GameRuntime,
    GameUncooked,
    GameDeveloper,
    GameEditor,
    GameThirdParty,
}

/// Engine and target identity shared by all exports in one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CorpusIdentity {
    pub version: String,
    pub target: String,
    pub target_type: String,
    pub configuration: String,
    pub platform: String,
    pub architecture: String,
}

/// One UHT module recorded in `RurealModules.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModuleDeclaration {
    pub name: String,
    pub module_type: ModuleType,
    pub is_part_of_engine: bool,
    pub packages: Vec<String>,
    pub empty: bool,
    pub shard: String,
    pub hash: String,
}

/// Complete module ownership manifest emitted alongside the schema manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModuleManifest {
    pub schema_version: u64,
    pub ir_version: u64,
    pub exporter_version: String,
    pub identity: CorpusIdentity,
    pub modules: Vec<ModuleDeclaration>,
}

const fn is_zero(value: &u32) -> bool {
    *value == 0
}

const fn is_false(value: &bool) -> bool {
    !*value
}
