//! 为生成的绑定渲染 Rust 源码。
//!
//! 渲染层把校验后仍可表达的成员转换为 Rust；不可表达的签名不进调用帧，
//! 但类、结构体或属性中的其余成员仍会生成。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::analysis::log_unsupported;
use crate::model::{
    CallSpace, ClassDef, DefaultValue, DelegateKind, EnumDef, FUNC_DELEGATE, FUNC_EVENT,
    FUNC_HAS_OUT_PARMS, FUNC_NATIVE, FUNC_NET, FUNC_NET_CLIENT, FUNC_NET_MULTICAST,
    FUNC_NET_REQUEST, FUNC_NET_RESPONSE, FUNC_NET_SERVER, FUNC_NET_TARGETS, FUNC_NETWORK,
    FUNC_STATIC, FunctionDef, FunctionKind, ParamDef, ParamDirection, PropertyDef, StructDef,
    TypeName, TypeRef, TypedThunkAdapter,
};
use crate::names::{
    TypeNames, snake_case, strip_bool_prefix, strip_function_prefix, strip_type_prefix,
    unique_ident,
};
use crate::typed_thunk;
pub(crate) const R_UNSUPPORTED_TYPE: &str = "unsupported-type";
pub(crate) const R_OPTIONAL_FRAME: &str = "optional-call-frame";
pub(crate) const R_DELEGATE_FRAME: &str = "delegate-call-frame";
pub(crate) const R_WEAK_FRAME: &str = "weak-object-call-frame";
pub(crate) const R_LAZY_FRAME: &str = "lazy-object-call-frame";
pub(crate) const R_FIELD_PATH_FRAME: &str = "field-path-call-frame";
pub(crate) const R_FLOAT_MAP_KEY: &str = "float-map-key";
pub(crate) const R_FNAME_HASH_FRAME: &str = "fname-hash-call-frame";
pub(crate) const R_NESTED_CONTAINER: &str = "nested-container-call-frame";
pub(crate) const R_OWNED_FRAME_SLOT: &str = "unsupported-owned-frame-slot";
pub(crate) const R_CONTAINER_ELEMENT: &str = "unsupported-container-element";
pub(crate) const R_MISSING_STRUCT: &str = "missing-struct";
pub(crate) const R_MISSING_ENUM: &str = "missing-enum";
pub(crate) const R_NATIVE_FUNCTION: &str = "native-function";
pub(crate) const R_BLUEPRINT_EVENT: &str = "blueprint-event-dispatch";
pub(crate) const R_CUSTOM_THUNK: &str = "custom-thunk";
pub(crate) const R_WILDCARD: &str = "wildcard-signature";
pub(crate) const R_DELEGATE_SIGNATURE: &str = "delegate-signature";
pub(crate) const R_RPC_CALLSPACE: &str = "rpc-callspace";
pub(crate) const R_STRUCT_LAYOUT: &str = "struct-layout";
pub(crate) const R_ENUM_LAYOUT: &str = "enum-layout";
pub(crate) const R_OBJECT_PATH: &str = "object-path";
pub(crate) const R_DELEGATE_ACCESSOR: &str = "property-delegate-accessor";
pub(crate) const R_DELEGATE_RETURN: &str = "delegate-return";
pub(crate) const R_DELEGATE_DIRECTION: &str = "delegate-param-direction";
pub(crate) const R_DELEGATE_PARAM_TYPE: &str = "delegate-param-type";

/// `rureal-engine` supplies hand-written `RurealValue` impls for these mirrors.
/// They have a legacy direct writer, but no whole-value encoder (including as children).
pub(crate) const RUNTIME_VALUE_STRUCTS: &[&str] =
    &["FPlane", "FTransform", "FHitResult", "FInputActionValue"];

// The host and PropertyValueEncoder count the root as level one.
pub(crate) const MAX_REPLACEMENT_DEPTH: usize = 32;

pub(crate) fn runtime_value_struct(def: &StructDef) -> bool {
    RUNTIME_VALUE_STRUCTS.iter().any(|name| def.name.eq_ignore_ascii_case(name))
}

pub(crate) fn validate_struct_def(
    def: &StructDef,
    all_structs: &StructIndex<'_>,
    enums: &EnumIndex<'_>,
    visiting: &mut BTreeSet<String>,
) -> Result<(), String> {
    for field in &def.fields {
        match &field.ty {
            TypeRef::Double
            | TypeRef::Float
            | TypeRef::Bool
            | TypeRef::Uint8
            | TypeRef::Int32
            | TypeRef::Uint32
            | TypeRef::Int64
            | TypeRef::Uint64
            | TypeRef::Int16
            | TypeRef::Uint16
            | TypeRef::Int8 => {}
            TypeRef::Enum(name) if enums.get(name).is_some() => {}
            TypeRef::Enum(name) => {
                return Err(format!(
                    "{R_MISSING_ENUM}: '{}' is referenced but not exported",
                    name.name
                ));
            }
            TypeRef::Struct(name) => {
                let structure = all_structs.get(name).ok_or_else(|| {
                    format!("{R_MISSING_STRUCT}: '{}' is referenced but not exported", name.name)
                })?;
                let key = structure.path.to_ascii_lowercase();
                if !visiting.insert(key.clone()) {
                    return Err(format!(
                        "{R_STRUCT_LAYOUT}: field '{}' creates a recursive struct cycle through '{}'",
                        field.name, name.name
                    ));
                }
                validate_struct_def(structure, all_structs, enums, visiting).map_err(|error| {
                    format!(
                        "{R_STRUCT_LAYOUT}: field '{}' references unsupported struct '{}': {error}",
                        field.name, name.name
                    )
                })?;
                visiting.remove(&key);
            }
            other => {
                return Err(format!(
                    "{R_STRUCT_LAYOUT}: field '{}' has non-blittable type {}",
                    field.name,
                    type_label(other)
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn type_label(ty: &TypeRef) -> &'static str {
    ty.kind().map_or("unsupported", |kind| kind.reflection_name())
}

pub(crate) struct EnumIndex<'a> {
    pub(crate) by_path: BTreeMap<String, &'a EnumDef>,
    pub(crate) by_name: BTreeMap<String, &'a EnumDef>,
}

impl<'a> EnumIndex<'a> {
    pub(crate) fn new(enums: &'a [EnumDef]) -> Self {
        let mut index = Self {
            by_path: BTreeMap::new(),
            by_name: BTreeMap::new(),
        };
        for enumeration in enums {
            index.by_path.insert(enumeration.path.to_ascii_lowercase(), enumeration);
            index.by_name.entry(enumeration.name.to_ascii_lowercase()).or_insert(enumeration);
            index
                .by_name
                .entry(strip_type_prefix(&enumeration.name).to_ascii_lowercase())
                .or_insert(enumeration);
        }
        index
    }

    pub(crate) fn get(&self, name: &TypeName) -> Option<&'a EnumDef> {
        match &name.path {
            Some(path) => self.by_path.get(&path.to_ascii_lowercase()).copied(),
            None => self.by_name.get(&name.name.to_ascii_lowercase()).copied(),
        }
    }
}

pub(crate) struct StructIndex<'a> {
    pub(crate) by_path: BTreeMap<String, &'a StructDef>,
    pub(crate) by_name: BTreeMap<String, &'a StructDef>,
}

impl<'a> StructIndex<'a> {
    pub(crate) fn new(structs: &'a [StructDef]) -> Self {
        let mut index = Self {
            by_path: BTreeMap::new(),
            by_name: BTreeMap::new(),
        };
        let mut ordered: Vec<_> = structs.iter().collect();
        // Match TypeNames' short-name precedence when paths are omitted.
        ordered.sort_by_key(|def| def.path.to_ascii_lowercase());
        for structure in ordered {
            index.by_path.insert(structure.path.to_ascii_lowercase(), structure);
            index.by_name.entry(structure.name.to_ascii_lowercase()).or_insert(structure);
            index
                .by_name
                .entry(strip_type_prefix(&structure.name).to_ascii_lowercase())
                .or_insert(structure);
        }
        index
    }

    pub(crate) fn replacement_target(&self, name: &TypeName) -> Option<&'a StructDef> {
        match &name.path {
            Some(path) => self.by_path.get(&path.to_ascii_lowercase()).copied(),
            None => self.get(name),
        }
    }

    pub(crate) fn get(&self, name: &TypeName) -> Option<&'a StructDef> {
        match &name.path {
            Some(path) => self.by_path.get(&path.to_ascii_lowercase()).copied(),
            None => self.by_name.get(&name.name.to_ascii_lowercase()).copied(),
        }
    }
}

pub(crate) struct ClassIndex<'a> {
    pub(crate) by_path: BTreeMap<String, &'a ClassDef>,
}

impl<'a> ClassIndex<'a> {
    pub(crate) fn new(classes: &'a [ClassDef]) -> Self {
        let mut by_path = BTreeMap::new();
        for class in classes {
            by_path.insert(class.path.to_ascii_lowercase(), class);
        }
        Self {
            by_path,
        }
    }

    pub(crate) fn get(&self, path: &str) -> Option<&'a ClassDef> {
        self.by_path.get(&path.to_ascii_lowercase()).copied()
    }
}

/// 当前渲染类型的模块作用域；`None` 时保持旧单文件/隔离 P1 的全局短名行为。
#[derive(Clone, Debug)]
pub(crate) struct RenderScope {
    pub(crate) type_path: String,
    pub(crate) module: String,
}

pub(crate) struct TypeContext<'a> {
    pub(crate) names: TypeNames,
    pub(crate) enums: EnumIndex<'a>,
    pub(crate) structs: StructIndex<'a>,
    pub(crate) classes: ClassIndex<'a>,
    pub(crate) scope: Option<RenderScope>,
}

impl TypeContext<'_> {
    pub(crate) fn enum_def(&self, name: &TypeName) -> Option<&EnumDef> {
        self.enums.get(name)
    }

    pub(crate) fn struct_def(&self, name: &TypeName) -> Option<&StructDef> {
        self.structs.get(name)
    }

    fn qualify_entry(&self, entry: &crate::names::TypeNameEntry) -> String {
        let Some(scope) = &self.scope else {
            return entry.name.clone();
        };
        if entry.path.eq_ignore_ascii_case(&scope.type_path) {
            return entry.name.clone();
        }
        if entry.module.eq_ignore_ascii_case(&scope.module)
            && let Some(module_ident) = self.names.module_ident(&entry.module)
        {
            return format!("crate::{module_ident}::{}", entry.name);
        }
        // 跨模块引用先写占位符，等待规划阶段决定同包 `crate::` 还是跨包 crate 路径。
        format!("__RUREAL_TYPE_REF_{}__", entry.index)
    }

    pub(crate) fn enum_rust(&self, name: &TypeName) -> Result<String, String> {
        self.names.enum_entry_for(name).map(|entry| self.qualify_entry(entry)).ok_or_else(|| {
            format!("{R_MISSING_ENUM}: '{}' is referenced but not exported", name.name)
        })
    }

    pub(crate) fn struct_rust(&self, name: &TypeName) -> Result<String, String> {
        self.names.struct_entry_for(name).map(|entry| self.qualify_entry(entry)).ok_or_else(|| {
            format!("{R_MISSING_STRUCT}: '{}' is referenced but not exported", name.name)
        })
    }

    pub(crate) fn class_rust(&self, name: &TypeName) -> Option<String> {
        self.names.class_entry_for(name).map(|entry| self.qualify_entry(entry))
    }
}

/// 校验继承与接口依赖；缺失依赖按硬错误报告。
pub(crate) fn validate_hierarchy(
    classes: &[ClassDef],
    ctx: &TypeContext<'_>,
) -> Result<(), String> {
    for class in classes {
        if let Some(super_path) = &class.super_path
            && ctx.classes.get(super_path).is_none()
        {
            return Err(format!(
                "class '{}' references superclass '{super_path}' which is not exported",
                class.path
            ));
        }
        for interface in &class.interfaces {
            if ctx.classes.get(interface).is_none() {
                return Err(format!(
                    "class '{}' references interface '{interface}' which is not exported",
                    class.path
                ));
            }
        }
    }
    Ok(())
}

/// 逐成员隔离：不可表达的函数/属性只记录稳定原因码。
pub(crate) fn retain_supported_functions(
    classes: &[ClassDef],
    ctx: &TypeContext<'_>,
    rpc_exclusions: &mut Vec<String>,
) -> Vec<ClassDef> {
    let mut retained = Vec::with_capacity(classes.len());
    for class in classes {
        let functions = class
            .functions
            .iter()
            .filter(|function| {
                // 适配器检查只会收紧准入，绝不把被拒的原节点转为普通函数。
                let result = validate_function(function, ctx)
                    .and_then(|()| typed_thunk::validate(class, function));
                if let Err(error) = result {
                    let message = format!("{}::{}: {error}", class.path, function.name);
                    log_unsupported(&message);
                    if error.starts_with(R_RPC_CALLSPACE) {
                        rpc_exclusions.push(message);
                    }
                    return false;
                }
                true
            })
            .cloned()
            .collect();

        let properties = class
            .properties
            .iter()
            .filter(|property| match validate_property(property, ctx) {
                Ok(()) => true,
                Err(error) => {
                    log_unsupported(&format!("{}::{}: {error}", class.path, property.name));
                    false
                }
            })
            .cloned()
            .collect();

        retained.push(ClassDef {
            name: class.name.clone(),
            path: class.path.clone(),
            module: class.module.clone(),
            rust_name: class.rust_name.clone(),
            super_path: class.super_path.clone(),
            interfaces: class.interfaces.clone(),
            is_interface: class.is_interface,
            functions,
            properties,
            flags: class.flags,
            metadata: class.metadata.clone(),
        });
    }
    retained
}

pub(crate) fn function_entry(function: &FunctionDef) -> Result<Entry, String> {
    // These metadata keys select pins whose concrete types cannot be inferred
    // from the reflected placeholder properties alone.
    const WILDCARD_KEYS: &[&str] = &[
        "CustomStructureParam",
        "ArrayParm",
        "ArrayTypeDependentParams",
        "MapParam",
        "MapKeyParam",
        "MapValueParam",
        "SetParam",
    ];
    // 先记录网络语义上的拒绝；即使网络条件满足，仍须通过 thunk 和委托检查。
    let network = function.kind == FunctionKind::Rpc
        || function.flags & FUNC_NETWORK != 0
        || function.callspace != CallSpace::Local;
    let rpc = network.then(|| rpc_entry(function)).transpose()?;
    let is_static = function.is_static() || function.flags & FUNC_STATIC != 0;
    let has_metadata =
        |key: &str| function.metadata.keys().any(|name| name.eq_ignore_ascii_case(key));
    let reason = if function.kind == FunctionKind::CustomThunk || has_metadata("CustomThunk") {
        format!("{R_CUSTOM_THUNK}: requires an explicit typed adapter")
    } else if function.kind == FunctionKind::Wildcard
        || WILDCARD_KEYS.iter().any(|key| has_metadata(key))
    {
        format!("{R_WILDCARD}: requires an explicit typed adapter")
    } else if function.flags & FUNC_DELEGATE != 0 {
        format!("{R_DELEGATE_SIGNATURE}: not a callable reflected method")
    } else if let Some(entry) = rpc {
        return Ok(entry);
    } else if function.kind == FunctionKind::BlueprintEvent || function.flags & FUNC_EVENT != 0 {
        if is_static {
            return Err(format!("{R_BLUEPRINT_EVENT}: ProcessEvent requires an instance"));
        }
        if function.output.is_some() {
            return Err(format!(
                "{R_BLUEPRINT_EVENT}: event '{}' declares a return value that ProcessEvent cannot publish",
                function.name
            ));
        }
        return Ok(Entry::Event);
    } else if function.kind == FunctionKind::Native {
        format!("{R_NATIVE_FUNCTION}: the call buffer has no dedicated native entry")
    } else if is_static {
        return Ok(Entry::Static);
    } else {
        return Ok(Entry::Instance);
    };
    Err(reason)
}

/// UE 5.8 的 UhtFunction 与 UhtProperty.ValidateFunctionArgument 分别禁止普通复制函数
/// 的返回值和可写参数。即使当前实例的 callspace 恰好为 Local，也不能承诺同步响应。
/// `WithValidation` 把 `FUNC_NetValidate` 设在发送函数上；只有单独反射的 `_Validate`
/// 回调不是可发送入口，发送函数本身仍按普通 RPC 准入。
pub(crate) fn rpc_entry(function: &FunctionDef) -> Result<Entry, String> {
    let mut reasons = Vec::new();
    if function.is_net_validate_callback() {
        reasons.push(format!(
            "rpc-validate: FUNC_NetValidate callback '{}' is a network validator, not a callable entry",
            function.name
        ));
    }
    let target = match function.callspace {
        CallSpace::Local => 0,
        CallSpace::Server => FUNC_NET_SERVER,
        CallSpace::Client => FUNC_NET_CLIENT,
        CallSpace::NetMulticast => FUNC_NET_MULTICAST,
    };
    if function.flags & (FUNC_NET_REQUEST | FUNC_NET_RESPONSE) != 0 {
        reasons.push("rpc-service: NetRequest/NetResponse require a service protocol".to_owned());
    } else if function.flags & FUNC_NET == 0
        || target == 0
        || function.flags & FUNC_NET_TARGETS != target
    {
        reasons.push("rpc-flags: expected FUNC_Net and one target matching callspace".to_owned());
    }
    if function.is_static() || function.flags & FUNC_STATIC != 0 {
        reasons.push("rpc-static: InvokeRpc requires an instance".to_owned());
    }
    if function.flags & FUNC_NATIVE == 0 {
        reasons.push("rpc-non-native: host InvokeRpc requires FUNC_Native".to_owned());
    }
    if function.output.is_some() {
        reasons.push("rpc-sync-return: no synchronous return value".to_owned());
    }
    for param in &function.params {
        match param.direction {
            ParamDirection::Out => reasons.push(format!("rpc-sync-out: Out '{}'", param.name)),
            ParamDirection::InOut => {
                reasons.push(format!("rpc-sync-inout: InOut '{}'", param.name))
            }
            _ if param.uht_out => {
                reasons.push(format!("rpc-out-flag: CPF_OutParm on '{}'", param.name));
            }
            ParamDirection::In | ParamDirection::ConstRef => {}
        }
    }
    if function.flags & FUNC_HAS_OUT_PARMS != 0 {
        reasons.push("rpc-out-flag: FUNC_HasOutParms is not permitted".to_owned());
    }
    if reasons.is_empty() {
        return Ok(Entry::Rpc);
    }
    Err(format!(
        "{R_RPC_CALLSPACE}: '{}' RPC (flags {:#010x}): {}; use a separate response RPC for results",
        function.callspace.as_str(),
        function.flags,
        reasons.join("; ")
    ))
}

#[derive(Clone, Copy)]
pub(crate) enum Entry {
    Instance,
    Static,
    /// Blueprint/原生事件经 `ProcessEvent` 分派。
    Event,
    /// 原生 RPC 经 `ProcessEvent` 的 callspace 逻辑分派。
    Rpc,
}

impl Entry {
    pub(crate) fn takes_self(self) -> bool {
        !matches!(self, Self::Static)
    }

    pub(crate) fn render_dispatch_doc(self, output: &mut String) {
        match self {
            Self::Static => output.push_str("    /// 入口：类默认对象（CDO）。\n"),
            Self::Event => output.push_str("    /// 通过 `ProcessEvent` 分派事件。\n"),
            Self::Rpc => output
                .push_str("    /// `Some(())` 仅表示宿主接受分派，不保证远端送达、执行或响应。\n"),
            Self::Instance => {}
        }
    }
}

/// 校验一个函数能否进入反射调用帧。
pub(crate) fn validate_function(
    function: &FunctionDef,
    ctx: &TypeContext<'_>,
) -> Result<(), String> {
    function_entry(function)?;
    for param in &function.params {
        validate_forward_frame_type(&param.ty, ctx, &format!("parameter {:?}", param.name))?;
    }
    if let Some(output) = &function.output {
        validate_forward_frame_type(output, ctx, "return value")?;
    }
    Ok(())
}

pub(crate) fn validate_forward_frame_type(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
    position: &str,
) -> Result<(), String> {
    // The forward codec uses String for FName, whose equality does not match UE FName.
    // Properties and delegates have separate key contracts; nested frame containers are rejected.
    let hash_position = match ty {
        TypeRef::Map(key, _) if matches!(**key, TypeRef::Name) => Some("map key"),
        TypeRef::Set(inner) if matches!(**inner, TypeRef::Name) => Some("set element"),
        _ => None,
    };
    if let Some(hash_position) = hash_position {
        return Err(format!(
            "{R_FNAME_HASH_FRAME}: {position} {hash_position}: owned call frames have no lossless FName key codec; distinct strings can compare equal as FNames"
        ));
    }
    validate_frame_type(ty, ctx, position, false)
}

pub(crate) fn validate_frame_type(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
    position: &str,
    element: bool,
) -> Result<(), String> {
    let Some(kind) = ty.kind() else {
        let TypeRef::Unsupported(schema) = ty else {
            unreachable!("only unsupported-schema types lack a reflected kind")
        };
        return Err(format!("{R_UNSUPPORTED_TYPE}: {position}: schema kind '{schema}'"));
    };

    // The shared script_types.inl traits decide which kinds may appear in an owned frame;
    // this switch only handles container shape, diagnostics and reflection metadata.
    if kind.is_forward_frame_container() {
        if element {
            return Err(format!(
                "{R_NESTED_CONTAINER}: {position}: nested {} cannot be marshalled in a call frame",
                type_label(ty)
            ));
        }
        return match ty {
            TypeRef::Array(inner) | TypeRef::Set(inner) => validate_frame_type(
                inner,
                ctx,
                &format!("{position} {} element", type_label(ty)),
                true,
            ),
            TypeRef::Map(key, value) => {
                if matches!(**key, TypeRef::Float | TypeRef::Double) {
                    return Err(format!(
                        "{R_FLOAT_MAP_KEY}: {position} map key must not be floating point"
                    ));
                }
                validate_frame_type(key, ctx, &format!("{position} map key"), true)?;
                validate_frame_type(value, ctx, &format!("{position} map value"), true)
            }
            _ => unreachable!("shared frame container kinds are Array, Map and Set"),
        };
    }
    if element {
        if kind.is_forward_frame_container_element() {
            return Ok(());
        }
        return Err(frame_slot_rejection(ty, position, true));
    }
    if kind.is_detachable_frame_leaf() {
        return Ok(());
    }
    if kind.is_forward_frame_struct() {
        let TypeRef::Struct(name) = ty else {
            unreachable!("shared frame struct kind")
        };
        let Some(path) = &name.path else {
            return Err(format!(
                "{R_STRUCT_LAYOUT}: {position}: struct '{}' requires a full reflection path",
                name.name
            ));
        };
        let Some(def) = ctx.struct_def(name) else {
            return Err(format!(
                "{R_MISSING_STRUCT}: {position}: '{}' is referenced but not exported",
                name.name
            ));
        };
        if !def.path.eq_ignore_ascii_case(path) {
            return Err(format!(
                "{R_STRUCT_LAYOUT}: {position}: struct '{}' does not match exported '{}'",
                name.name, def.path
            ));
        }
        return Ok(());
    }
    if kind.is_forward_frame_enum() {
        let TypeRef::Enum(name) = ty else {
            unreachable!("shared frame enum kind")
        };
        let Some(def) = ctx.enum_def(name) else {
            return Err(format!(
                "{R_MISSING_ENUM}: {position}: '{}' is referenced but not exported",
                name.name
            ));
        };
        if let Some(path) = &name.path
            && !def.path.eq_ignore_ascii_case(path)
        {
            return Err(format!(
                "{R_ENUM_LAYOUT}: {position}: enum '{}' does not match exported '{}'",
                name.name, def.path
            ));
        }
        return Ok(());
    }
    if kind.is_forward_frame_reference() {
        return match ty {
            TypeRef::Object(_) | TypeRef::Class(_) => Ok(()),
            TypeRef::Interface(name) => {
                if name.path.is_none() {
                    Err(format!(
                        "{R_OBJECT_PATH}: {position}: interface reference '{}' requires a full reflection path",
                        name.name
                    ))
                } else {
                    Ok(())
                }
            }
            _ => unreachable!("shared frame reference kinds are object, class and interface"),
        };
    }
    Err(frame_slot_rejection(ty, position, false))
}

pub(crate) fn frame_slot_rejection(ty: &TypeRef, position: &str, element: bool) -> String {
    match ty {
        TypeRef::Text => {
            format!("{R_OWNED_FRAME_SLOT}: {position}: owned call frames do not support FText")
        }
        TypeRef::SoftObject(name) => format!(
            "{R_OWNED_FRAME_SLOT}: {position}: owned call frames do not support soft object reference '{}'",
            name.name
        ),
        TypeRef::SoftClass(name) => format!(
            "{R_OWNED_FRAME_SLOT}: {position}: owned call frames do not support soft class reference '{}'",
            name.name
        ),
        TypeRef::Struct(name) if element => format!(
            "{R_OWNED_FRAME_SLOT}: {position}: owned call frames do not support struct '{}'",
            name.name
        ),
        TypeRef::Enum(name) if element => format!(
            "{R_OWNED_FRAME_SLOT}: {position}: owned call frames do not support container enum '{}'",
            name.name
        ),
        TypeRef::Uint32 if element => format!(
            "{R_CONTAINER_ELEMENT}: {position}: uint32 has no generated forward container marshaller"
        ),
        TypeRef::Optional(_) => format!(
            "{R_OPTIONAL_FRAME}: {position}: TOptional cannot be marshalled in a call frame"
        ),
        TypeRef::Delegate(kind) => format!(
            "{R_DELEGATE_FRAME}: {position}: {} delegate cannot be marshalled in a call frame",
            kind.as_str()
        ),
        TypeRef::WeakObject(_) => format!(
            "{R_WEAK_FRAME}: {position}: weak object references cannot be marshalled in a call frame"
        ),
        TypeRef::LazyObject(_) => format!(
            "{R_LAZY_FRAME}: {position}: lazy object references cannot be marshalled in a call frame"
        ),
        TypeRef::FieldPath => format!(
            "{R_FIELD_PATH_FRAME}: {position}: FFieldPath cannot be marshalled in a call frame"
        ),
        _ => format!(
            "{R_OWNED_FRAME_SLOT}: {position}: owned call frames do not support {}",
            type_label(ty)
        ),
    }
}

pub(crate) fn delegate_can_read(property: &PropertyDef) -> bool {
    !property.has_named_getter()
}

pub(crate) fn delegate_can_write(property: &PropertyDef) -> bool {
    !property.has_named_setter() && !property.is_read_only()
}

/// 属性值需要 `RurealValue`，容器还会追加 `RurealKey`/`ToOwnedScriptValue` 约束。
#[derive(Clone, Copy)]
pub(crate) struct TypeCaps {
    pub(crate) value: bool,
    pub(crate) owned: bool,
    pub(crate) key: bool,
}

pub(crate) fn validate_property(
    property: &PropertyDef,
    ctx: &TypeContext<'_>,
) -> Result<(), String> {
    match &property.ty {
        TypeRef::Delegate(_) if !delegate_can_read(property) && !delegate_can_write(property) => {
            Err(format!("{R_DELEGATE_ACCESSOR}: no directly accessible delegate operations"))
        }
        TypeRef::Delegate(_) => Ok(()),
        ty => property_type_info(ty, ctx).map(|_| ()),
    }
}

/// 计算属性 Rust 类型与容器能力。
pub(crate) fn property_type_info(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
) -> Result<(String, TypeCaps), String> {
    let value = TypeCaps {
        value: true,
        owned: true,
        key: true,
    };
    Ok(match ty {
        TypeRef::Double => ("f64".to_string(), value),
        TypeRef::Float => ("f32".to_string(), value),
        TypeRef::Bool => ("bool".to_string(), value),
        TypeRef::Uint8 => ("u8".to_string(), value),
        TypeRef::Int32 => ("i32".to_string(), value),
        TypeRef::Int64 => ("i64".to_string(), value),
        TypeRef::Uint64 => ("u64".to_string(), value),
        TypeRef::Int16 => ("i16".to_string(), value),
        TypeRef::Uint16 => ("u16".to_string(), value),
        TypeRef::Int8 => ("i8".to_string(), value),
        TypeRef::Uint32 => ("u32".to_string(), value),
        TypeRef::String => ("String".to_string(), value),
        TypeRef::Name => ("rureal_core::FName".to_string(), value),
        TypeRef::Text => ("rureal_core::FText".to_string(), value),
        TypeRef::Utf8String => ("rureal_core::FUtf8String".to_string(), value),
        TypeRef::FieldPath => ("rureal_core::FFieldPath".to_string(), value),
        TypeRef::Enum(name) => (ctx.enum_rust(name)?.to_string(), value),
        TypeRef::Struct(name) => {
            let structure = ctx.struct_def(name);
            (
                ctx.struct_rust(name)?.to_string(),
                TypeCaps {
                    value: true,
                    owned: structure.is_none_or(|structure| !runtime_value_struct(structure)),
                    key: false,
                },
            )
        }
        TypeRef::Object(name) => {
            (ctx.class_rust(name).unwrap_or_else(|| "rureal_core::UObj".to_string()), value)
        }
        TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(rust) => (rust, value),
            None => (
                "rureal_core::UInterface".to_string(),
                TypeCaps {
                    value: true,
                    owned: true,
                    key: false,
                },
            ),
        },
        TypeRef::Class(name) => (
            match ctx.class_rust(name) {
                Some(rust) => format!("rureal_core::SubclassOf<{rust}>"),
                None => "rureal_core::SubclassOf".to_string(),
            },
            value,
        ),
        TypeRef::SoftObject(name) => (
            match ctx.class_rust(name) {
                Some(rust) => format!("rureal_core::SoftObjectPtr<{rust}>"),
                None => "rureal_core::SoftObjectPtr".to_string(),
            },
            TypeCaps {
                value: true,
                owned: true,
                key: false,
            },
        ),
        TypeRef::SoftClass(name) => (
            match ctx.class_rust(name) {
                Some(rust) => format!("rureal_core::SoftClassPtr<{rust}>"),
                None => "rureal_core::SoftClassPtr".to_string(),
            },
            TypeCaps {
                value: true,
                owned: true,
                key: false,
            },
        ),
        TypeRef::WeakObject(name) => (
            match ctx.class_rust(name) {
                Some(rust) => format!("rureal_core::WeakObjectPtr<{rust}>"),
                None => "rureal_core::WeakObjectPtr".to_string(),
            },
            TypeCaps {
                value: true,
                owned: true,
                key: false,
            },
        ),
        TypeRef::LazyObject(name) => (
            match ctx.class_rust(name) {
                Some(rust) => format!("rureal_core::LazyObjectPtr<{rust}>"),
                None => "rureal_core::LazyObjectPtr".to_string(),
            },
            TypeCaps {
                value: true,
                owned: true,
                key: false,
            },
        ),
        TypeRef::Array(inner) => {
            let (inner, caps) = property_type_info(inner, ctx)?;
            if !caps.value {
                return Err(format!(
                    "{R_CONTAINER_ELEMENT}: array element is not a property value"
                ));
            }
            (
                format!("rureal_core::RsArray<{inner}>"),
                TypeCaps {
                    value: true,
                    owned: true,
                    key: false,
                },
            )
        }
        TypeRef::Set(inner) => {
            let (inner, caps) = property_type_info(inner, ctx)?;
            if !(caps.value && caps.owned && caps.key) {
                return Err(format!(
                    "{R_CONTAINER_ELEMENT}: set element does not satisfy the runtime key contract"
                ));
            }
            (
                format!("rureal_core::RsSet<{inner}>"),
                TypeCaps {
                    value: true,
                    owned: true,
                    key: false,
                },
            )
        }
        TypeRef::Map(key, value) => {
            if matches!(**key, TypeRef::Float | TypeRef::Double) {
                return Err(format!("{R_FLOAT_MAP_KEY}: map keys must not be floating point"));
            }
            let (key, key_caps) = property_type_info(key, ctx)?;
            let (value, value_caps) = property_type_info(value, ctx)?;
            if !(key_caps.value && key_caps.owned && key_caps.key) {
                return Err(format!(
                    "{R_CONTAINER_ELEMENT}: map key does not satisfy the runtime key contract"
                ));
            }
            if !(value_caps.value && value_caps.owned) {
                return Err(format!(
                    "{R_CONTAINER_ELEMENT}: map value does not satisfy the runtime value contract"
                ));
            }
            (
                format!("rureal_core::RsMap<{key}, {value}>"),
                TypeCaps {
                    value: true,
                    owned: true,
                    key: false,
                },
            )
        }
        TypeRef::Optional(inner) => {
            let (inner, caps) = property_type_info(inner, ctx)?;
            (format!("Option<{inner}>"), caps)
        }
        TypeRef::Delegate(kind) => {
            return Err(format!(
                "{R_DELEGATE_FRAME}: {} delegate is not a property value",
                kind.as_str()
            ));
        }
        TypeRef::Unsupported(kind) => {
            return Err(format!("{R_UNSUPPORTED_TYPE}: schema kind '{kind}'"));
        }
    })
}

pub(crate) fn order_classes<'a>(
    classes: &'a [ClassDef],
    ctx: &TypeContext<'a>,
) -> Result<Vec<&'a ClassDef>, String> {
    let mut ordered: Vec<(&ClassDef, usize)> = Vec::with_capacity(classes.len());
    for class in classes {
        ordered.push((class, depth_of(class, ctx)?));
    }
    ordered
        .sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.path.cmp(&right.0.path)));
    Ok(ordered.into_iter().map(|(class, _)| class).collect())
}

pub(crate) fn depth_of(class: &ClassDef, ctx: &TypeContext<'_>) -> Result<usize, String> {
    let mut depth = 0usize;
    let mut current = class;
    let mut visited = BTreeSet::new();
    visited.insert(class.path.to_ascii_lowercase());

    while let Some(super_path) = &current.super_path {
        let key = super_path.to_ascii_lowercase();
        if !visited.insert(key.clone()) {
            return Err(format!("inheritance cycle detected near '{}'", class.path));
        }
        current = ctx.classes.get(super_path).ok_or_else(|| {
            format!(
                "class '{}' references superclass '{super_path}' which is not exported",
                class.path
            )
        })?;
        depth += 1;
        if depth > ctx.classes.by_path.len() {
            return Err(format!("inheritance cycle detected near '{}'", class.path));
        }
    }

    Ok(depth)
}

pub(crate) const ENCODE_PROPERTY_VALUE_SIGNATURE: &str = "    fn encode_property_value(&self, encoder: &mut rureal_core::script::value::PropertyValueEncoder) -> bool {\n";

pub(crate) fn render_leaf_encoder(output: &mut String) {
    output.push_str(ENCODE_PROPERTY_VALUE_SIGNATURE);
    output.push_str("        rureal_core::handle::encode_leaf_value(encoder, self)\n    }\n");
}

pub(crate) fn enum_scalar_kind(underlying: crate::model::EnumUnderlying) -> &'static str {
    use crate::model::EnumUnderlying;
    match underlying {
        EnumUnderlying::Int8 => "Int8",
        EnumUnderlying::Uint8 => "Uint8",
        EnumUnderlying::Int16 => "Int16",
        EnumUnderlying::Uint16 => "Uint16",
        EnumUnderlying::Int32 => "Int32",
        EnumUnderlying::Uint32 => "Uint32",
        EnumUnderlying::Int64 => "Int64",
        EnumUnderlying::Uint64 => "Uint64",
    }
}

pub(crate) fn render_script_type_meta(output: &mut String, name: &str, kind: &str, path: &str) {
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptTypeMeta for {name} {{");
    let _ = writeln!(output, "    const KIND: u32 = {kind};");
    let _ = writeln!(output, "    const PATH: &'static str = {path:?};");
    let _ = writeln!(
        output,
        "    const PATH_PTR: *const core::ffi::c_char = concat!({path:?}, \"\\0\").as_ptr() as *const core::ffi::c_char;"
    );
    output.push_str("}\n\n");
}

pub(crate) fn render_enum(
    output: &mut String,
    def: &EnumDef,
    ctx: &TypeContext<'_>,
) -> Result<(), String> {
    let name = ctx.names.enumeration(def);
    let repr = def.underlying.rust_repr();
    let kind = "rureal_core::rureal_sys::SCRIPT_TYPE_ENUM";

    output.push_str("#[repr(transparent)]\n");
    output
        .push_str("#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]\n");
    let _ = writeln!(output, "pub struct {name}(pub {repr});\n");

    let mut constants = BTreeSet::new();
    for reserved in ["from_raw", "raw", "is_known"] {
        constants.insert(reserved.to_string());
    }
    if def.is_flags {
        for reserved in ["contains", "is_empty"] {
            constants.insert(reserved.to_string());
        }
    }
    // UE enum value names keep their original spelling in generated constants.
    let _ = writeln!(output, "#[allow(non_upper_case_globals)]\nimpl {name} {{");
    output.push_str("    /// 从底层整数构造；未知值保持不变。\n");
    let _ = writeln!(output, "    pub const fn from_raw(raw: {repr}) -> Self {{ Self(raw) }}");
    let _ =
        writeln!(output, "    /// 底层整数值。\n    pub const fn raw(self) -> {repr} {{ self.0 }}");

    if def.variants.is_empty() {
        output.push_str(
            "    /// 该枚举没有导出常量。\n    pub const fn is_known(self) -> bool { false }\n",
        );
    } else {
        let patterns = def
            .variants
            .iter()
            .map(|variant| variant.value)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(" | ");
        let _ = writeln!(
            output,
            "    /// 是否为已导出的枚举值。\n    pub const fn is_known(self) -> bool {{ matches!(self.0, {patterns}) }}"
        );
    }

    for variant in &def.variants {
        let const_name = unique_ident(&variant.name, &mut constants);
        let _ = writeln!(output, "    pub const {const_name}: Self = Self({});", variant.value);
    }

    if def.is_flags {
        output.push_str("    /// 是否包含全部 `other` 标志位。\n");
        let _ = writeln!(
            output,
            "    pub const fn contains(self, other: Self) -> bool {{ self.0 & other.0 == other.0 }}"
        );
        output.push_str("    /// 是否为空标志集。\n");
        let _ = writeln!(output, "    pub const fn is_empty(self) -> bool {{ self.0 == 0 }}");
    }
    output.push_str("}\n\n");

    render_script_type_meta(output, name, kind, &def.path);

    let scalar_kind = enum_scalar_kind(def.underlying);
    let _ =
        writeln!(output, "impl rureal_core::script::types::__generated::Sealed for {name} {{}}");
    let _ = writeln!(
        output,
        "impl rureal_core::script::types::__generated::ShapeProvider for {name} {{"
    );
    let _ = writeln!(
        output,
        "    const SHAPE: rureal_core::script::types::ScriptShape = rureal_core::script::types::ScriptShape::enumeration({:?}, rureal_core::script::types::ScalarKind::{scalar_kind}, {});",
        def.path, def.is_flags
    );
    output.push_str("}\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptType for {name} {{");
    let _ = writeln!(output, "    const PATH: &'static str = {:?};", def.path);
    let _ = writeln!(output, "    type Ffi = {name};");
    output.push_str("}\n");
    let _ = writeln!(
        output,
        "// SAFETY: `#[repr(transparent)]` wrapper over `{repr}` delegates raw slot validation to the scalar codec."
    );
    let _ = writeln!(output, "unsafe impl rureal_core::script::types::ScriptFfi for {name} {{");
    let _ = writeln!(output, "    fn ffi_type() -> rureal_core::script::types::FfiType {{");
    let _ =
        writeln!(output, "        <{repr} as rureal_core::script::types::ScriptFfi>::ffi_type()");
    output.push_str("    }\n");
    let _ = writeln!(output, "    fn encoded_size(&self) -> usize {{");
    let _ = writeln!(
        output,
        "        <{repr} as rureal_core::script::types::ScriptFfi>::encoded_size(&self.0)"
    );
    output.push_str("    }\n");
    output.push_str("    unsafe fn from_ptr(ptr: *const core::ffi::c_void, ctx: &rureal_core::script::types::CallContext) -> rureal_core::ScriptResult<Self> {\n");
    let _ = writeln!(
        output,
        "        let raw = unsafe {{ <{repr} as rureal_core::script::types::ScriptFfi>::from_ptr(ptr, ctx)? }};"
    );
    output.push_str("        Ok(Self::from_raw(raw))\n    }\n");
    output.push_str("    unsafe fn into_ptr(self, ptr: *mut core::ffi::c_void, ctx: &rureal_core::script::types::CallContext) -> rureal_core::ScriptResult<()> {\n");
    let _ = writeln!(
        output,
        "        unsafe {{ <{repr} as rureal_core::script::types::ScriptFfi>::into_ptr(self.0, ptr, ctx) }}"
    );
    output.push_str("    }\n");
    output.push_str("    unsafe fn clone_to_ptr(&self, ptr: *mut core::ffi::c_void, ctx: &rureal_core::script::types::CallContext) -> rureal_core::ScriptResult<()> {\n");
    let _ = writeln!(
        output,
        "        unsafe {{ <{repr} as rureal_core::script::types::ScriptFfi>::clone_to_ptr(&self.0, ptr, ctx) }}"
    );
    output.push_str("    }\n}\n\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ToScript for {name} {{");
    output.push_str(
        "    fn to_script(&self) -> rureal_core::ScriptResult<Self::Ffi> { Ok(*self) }\n}\n\n",
    );
    let _ = writeln!(output, "impl rureal_core::script::types::FromScript for {name} {{");
    output.push_str(
        "    fn from_script(ffi: Self::Ffi) -> rureal_core::ScriptResult<Self> { Ok(ffi) }\n}\n\n",
    );
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptArg for {name} {{");
    let _ = writeln!(output, "    type Repr<'a> = {name} where Self: 'a;");
    output.push_str("    fn as_arg<'a>(&'a self) -> rureal_core::ScriptResult<Self::Repr<'a>> { Ok(*self) }\n}\n\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptReturn for {name} {{");
    output.push_str(
        "    fn into_return(self) -> rureal_core::ScriptResult<Self::Ffi> { Ok(self) }\n}\n\n",
    );
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptFrameValue for {name} {{");
    output.push_str("    fn check_frame_shape(shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<()> {\n");
    let _ =
        writeln!(output, "        rureal_core::script::types::expect_enum_shape::<Self>(shape)");
    output.push_str("    }\n");
    output.push_str("    fn write_frame_arg(&self, call: &mut rureal_core::engine::CallBuffer, _index: usize, offset: i32, shape: &rureal_core::script::types::ScriptShape, _direction: u8) -> rureal_core::ScriptResult<()> {\n");
    output.push_str(
        "        let ffi = <Self as rureal_core::script::types::ScriptArg>::as_arg(self)?;\n",
    );
    output.push_str("        rureal_core::script::types::validate_ffi_shape(&ffi, shape)?;\n");
    output.push_str("        rureal_core::script::types::write_enum_host_slot(call, offset, ffi.raw() as i64, shape)\n");
    output.push_str("    }\n");
    output.push_str("    fn read_frame_out(call: &rureal_core::engine::CallBuffer, _index: usize, offset: i32, shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<Self> {\n");
    output.push_str("        let raw = rureal_core::script::types::read_enum_host_slot(call, offset, shape)?;\n");
    let _ = writeln!(
        output,
        "        <Self as rureal_core::script::types::FromScript>::from_script(Self::from_raw(raw as {repr}))"
    );
    output.push_str("    }\n");
    output.push_str("    fn read_frame_return(call: &rureal_core::engine::CallBuffer, layout: &rureal_core::engine::FunctionLayout, shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<Self> {\n");
    output.push_str("        let raw = rureal_core::script::types::read_enum_return_host_slot(call, layout, shape)?;\n");
    let _ = writeln!(
        output,
        "        <Self as rureal_core::script::types::FromScript>::from_script(Self::from_raw(raw as {repr}))"
    );
    output.push_str("    }\n");
    output.push_str("    fn to_frame_raw_value(&self, shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<rureal_core::script::types::ScriptFrameRawValue> {\n");
    output.push_str(
        "        rureal_core::script::types::enum_frame_raw_value(self.raw() as i64, shape)\n",
    );
    output.push_str("    }\n");
    output.push_str("}\n\n");

    // 生成枚举包装保留未知原始值，因此 ScriptEnum 转换始终成功。
    let _ = writeln!(output, "impl rureal_core::script::value::ScriptEnum for {name} {{");
    output.push_str("    fn from_i64(value: i64) -> Option<Self> {\n");
    let _ = writeln!(output, "        Some(Self::from_raw(value as {repr}))");
    output.push_str("    }\n");
    output.push_str("    fn as_i64(&self) -> i64 {\n");
    output.push_str("        self.0 as i64\n");
    output.push_str("    }\n");
    output.push_str("    fn default_value() -> Self {\n");
    output.push_str("        Self::from_raw(0)\n");
    output.push_str("    }\n}\n\n");

    // 未知枚举值必须能通过属性路径与容器往返，而不构造非法 Rust 枚举。
    let _ = writeln!(output, "impl rureal_core::script::value::RurealValue for {name} {{");
    let _ = writeln!(output, "    const KIND: u32 = {kind};");
    let _ = writeln!(
        output,
        "    fn read_property(object_id: u64, path: &rureal_core::script::value::Path) -> Self {{"
    );
    let _ = writeln!(
        output,
        "        let bits = rureal_core::handle::get_element_bits_path(object_id, path, Self::KIND);"
    );
    let _ = writeln!(output, "        Self::from_raw(bits as {repr})");
    output.push_str("    }\n");
    // 引擎枚举的值域是开放的：任何原始值都可无损表示，只有宿主读取失败才拒绝。
    // 生成 getter 使用此可失败通道，未知值不会被误判为失败或回退到默认变体。
    output.push_str("    /// 读取该枚举；宿主读取失败时返回 `None`，未知原始值仍保留。\n");
    let _ = writeln!(
        output,
        "    fn try_read_property(object_id: u64, path: &rureal_core::script::value::Path) -> Option<Self> {{"
    );
    let _ = writeln!(
        output,
        "        let bits = rureal_core::handle::try_get_element_bits_path(object_id, path, Self::KIND)?;"
    );
    let _ = writeln!(output, "        Some(Self::from_raw(bits as {repr}))");
    output.push_str("    }\n");
    let _ = writeln!(
        output,
        "    fn write_property(&self, object_id: u64, path: &rureal_core::script::value::Path) {{"
    );
    let _ = writeln!(
        output,
        "        let _ = rureal_core::handle::set_element_bits_path(object_id, path, Self::KIND, self.0 as i64 as u64);"
    );
    output.push_str("    }\n");
    render_leaf_encoder(output);
    output.push_str("}\n\n");

    output.push_str("// Compatibility bridge required by legacy dynamic container/property bounds\n// (`RurealValue` for `RsMap`/`RsSet` and `PropertyValueEncoder`); generated\n// static call frames use `ScriptFrameValue`/`ScriptArg` and never invoke it.\n");
    let _ = writeln!(output, "impl rureal_core::script::value::ToOwnedScriptValue for {name} {{");
    let _ = writeln!(
        output,
        "    fn to_owned_script_value(&self) -> rureal_core::script::value::OwnedScriptValue {{"
    );
    let _ = writeln!(
        output,
        "        rureal_core::script::value::OwnedScriptValue::number_bits({kind}, self.0 as i64 as u64)"
    );
    output.push_str("    }\n}\n\n");

    Ok(())
}

/// Deterministic Rust field identifiers for a mirrored struct.
pub(crate) fn struct_field_idents(def: &StructDef) -> Vec<String> {
    let mut used = BTreeSet::new();
    def.fields.iter().map(|field| unique_ident(&snake_case(&field.name), &mut used)).collect()
}

pub(crate) fn render_struct(
    output: &mut String,
    def: &StructDef,
    ctx: &TypeContext<'_>,
) -> Result<(), String> {
    let name = ctx.names.structure(def);
    let mut fields = Vec::new();
    for (field, rust_name) in def.fields.iter().zip(struct_field_idents(def)) {
        let rust_type = struct_field_type(&field.ty, ctx)?;
        fields.push((field, rust_name, rust_type));
    }

    match def.alignment {
        Some(alignment) => {
            let _ = writeln!(output, "#[repr(C, align({alignment}))]");
        }
        None => output.push_str("#[repr(C)]\n"),
    }
    output.push_str("#[derive(Clone, Copy, Debug, Default, PartialEq)]\n");
    let _ = writeln!(output, "pub struct {name} {{");
    for (_, rust_name, rust_type) in &fields {
        let _ = writeln!(output, "    pub {rust_name}: {rust_type},");
    }
    output.push_str("}\n\n");

    render_script_type_meta(output, name, "rureal_core::rureal_sys::SCRIPT_TYPE_STRUCT", &def.path);

    let _ = writeln!(output, "impl {name} {{");
    output.push_str("    #[doc(hidden)]\n    #[allow(unused_variables, unused_mut)]\n");
    output.push_str("    pub unsafe fn __rureal_validate_bytes(ptr: *const u8) -> bool {\n");
    if fields.is_empty() {
        output.push_str("        let _ = ptr;\n        true\n");
    } else {
        output.push_str("        let mut ok = true;\n");
        for (field, rust_name, _) in &fields {
            let offset = format!("core::mem::offset_of!(Self, {rust_name})");
            match &field.ty {
                TypeRef::Bool => {
                    let _ = writeln!(output, "        ok &= unsafe {{ *ptr.add({offset}) }} <= 1;");
                }
                TypeRef::Struct(inner) => {
                    let nested = ctx.struct_rust(inner)?;
                    let _ = writeln!(
                        output,
                        "        ok &= unsafe {{ {nested}::__rureal_validate_bytes(ptr.add({offset})) }};"
                    );
                }
                _ => {}
            }
        }
        output.push_str("        ok\n");
    }
    output.push_str("    }\n}\n\n");

    let _ =
        writeln!(output, "impl rureal_core::script::types::__generated::Sealed for {name} {{}}");
    let _ = writeln!(
        output,
        "impl rureal_core::script::types::__generated::ShapeProvider for {name} {{"
    );
    let _ = writeln!(
        output,
        "    const SHAPE: rureal_core::script::types::ScriptShape = rureal_core::script::types::ScriptShape::struct_type({:?}, Some(core::mem::size_of::<Self>()), Some(core::mem::align_of::<Self>()), true);",
        def.path
    );
    output.push_str("}\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptType for {name} {{");
    let _ = writeln!(output, "    const PATH: &'static str = {:?};", def.path);
    let _ = writeln!(output, "    type Ffi = {name};");
    output.push_str("}\n");
    let _ = writeln!(
        output,
        "// SAFETY: `#[repr(C)] Copy` mirror field codec validates slot alignment, capacity, and bool/nested field bytes."
    );
    let _ = writeln!(output, "unsafe impl rureal_core::script::types::ScriptFfi for {name} {{");
    output.push_str("    fn ffi_type() -> rureal_core::script::types::FfiType {\n");
    let _ = writeln!(
        output,
        "        rureal_core::script::types::struct_ffi_type({:?}, core::mem::size_of::<Self>(), core::mem::align_of::<Self>())",
        def.path
    );
    output.push_str("    }\n");
    output.push_str("    fn encoded_size(&self) -> usize { core::mem::size_of::<Self>() }\n");
    output.push_str("    unsafe fn from_ptr(ptr: *const core::ffi::c_void, ctx: &rureal_core::script::types::CallContext) -> rureal_core::ScriptResult<Self> {\n");
    let _ = writeln!(
        output,
        "        unsafe {{ rureal_core::script::types::validate_struct_slot(ptr, ctx, {:?}, core::mem::size_of::<Self>(), core::mem::align_of::<Self>())?; }}",
        def.path
    );
    let _ = writeln!(
        output,
        "        if !unsafe {{ Self::__rureal_validate_bytes(ptr.cast::<u8>()) }} {{\n            return Err(rureal_core::ScriptError::new(rureal_core::ScriptErrorCode::ConversionFailed).with_context(\"struct slot contains an invalid field representation\"));\n        }}"
    );
    if fields.is_empty() {
        output.push_str("        Ok(Self {})\n");
    } else {
        output.push_str("        let base = ptr.cast::<u8>();\n");
        output.push_str("        Ok(Self {\n");
        for (_, rust_name, rust_type) in &fields {
            let _ = writeln!(
                output,
                "            {rust_name}: unsafe {{ core::ptr::read_unaligned(base.add(core::mem::offset_of!(Self, {rust_name})).cast::<{rust_type}>()) }},"
            );
        }
        output.push_str("        })\n");
    }
    output.push_str("    }\n");
    output.push_str("    unsafe fn into_ptr(self, ptr: *mut core::ffi::c_void, ctx: &rureal_core::script::types::CallContext) -> rureal_core::ScriptResult<()> {\n");
    output.push_str("        unsafe { self.clone_to_ptr(ptr, ctx) }\n    }\n");
    output.push_str("    unsafe fn clone_to_ptr(&self, ptr: *mut core::ffi::c_void, ctx: &rureal_core::script::types::CallContext) -> rureal_core::ScriptResult<()> {\n");
    let _ = writeln!(
        output,
        "        unsafe {{ rureal_core::script::types::validate_struct_slot(ptr, ctx, {:?}, core::mem::size_of::<Self>(), core::mem::align_of::<Self>())?; }}",
        def.path
    );
    if fields.is_empty() {
        output.push_str("        let _ = ptr;\n");
    } else {
        output.push_str("        let base = ptr.cast::<u8>();\n");
        for (_, rust_name, rust_type) in &fields {
            let _ = writeln!(
                output,
                "        unsafe {{ core::ptr::write_unaligned(base.add(core::mem::offset_of!(Self, {rust_name})).cast::<{rust_type}>(), self.{rust_name}) }};"
            );
        }
    }
    output.push_str("        Ok(())\n    }\n}\n\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ToScript for {name} {{");
    output.push_str(
        "    fn to_script(&self) -> rureal_core::ScriptResult<Self::Ffi> { Ok(*self) }\n}\n\n",
    );
    let _ = writeln!(output, "impl rureal_core::script::types::FromScript for {name} {{");
    output.push_str(
        "    fn from_script(ffi: Self::Ffi) -> rureal_core::ScriptResult<Self> { Ok(ffi) }\n}\n\n",
    );
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptArg for {name} {{");
    let _ = writeln!(output, "    type Repr<'a> = {name} where Self: 'a;");
    output.push_str("    fn as_arg<'a>(&'a self) -> rureal_core::ScriptResult<Self::Repr<'a>> { Ok(*self) }\n}\n\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptReturn for {name} {{");
    output.push_str(
        "    fn into_return(self) -> rureal_core::ScriptResult<Self::Ffi> { Ok(self) }\n}\n\n",
    );
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptFrameValue for {name} {{");
    output.push_str("    fn check_frame_shape(shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<()> {\n");
    output.push_str("        rureal_core::script::types::expect_struct_shape::<Self>(shape, core::mem::size_of::<Self>(), core::mem::align_of::<Self>())\n");
    output.push_str("    }\n");
    output.push_str("    fn write_frame_arg(&self, call: &mut rureal_core::engine::CallBuffer, _index: usize, offset: i32, shape: &rureal_core::script::types::ScriptShape, _direction: u8) -> rureal_core::ScriptResult<()> {\n");
    output.push_str("        Self::check_frame_shape(shape)?;\n");
    output.push_str(
        "        let ffi = <Self as rureal_core::script::types::ScriptArg>::as_arg(self)?;\n",
    );
    output.push_str("        rureal_core::script::types::validate_ffi_shape(&ffi, shape)?;\n");
    output.push_str(
        "        // SAFETY: The generated call method carries the struct mirror layout contract.\n",
    );
    output.push_str("        unsafe { rureal_core::script::types::write_struct_host_slot(call, offset, shape, &ffi) }\n");
    output.push_str("    }\n");
    output.push_str("    fn read_frame_out(call: &rureal_core::engine::CallBuffer, _index: usize, offset: i32, shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<Self> {\n");
    output.push_str("        Self::check_frame_shape(shape)?;\n");
    output.push_str(
        "        // SAFETY: The generated call method carries the struct mirror layout contract.\n",
    );
    output.push_str("        let raw = unsafe { rureal_core::script::types::read_struct_host_slot::<Self>(call, offset, shape) }?;\n");
    output.push_str("        <Self as rureal_core::script::types::FromScript>::from_script(raw)\n");
    output.push_str("    }\n");
    output.push_str("    fn read_frame_return(call: &rureal_core::engine::CallBuffer, layout: &rureal_core::engine::FunctionLayout, shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<Self> {\n");
    output.push_str("        Self::check_frame_shape(shape)?;\n");
    output.push_str(
        "        // SAFETY: The generated call method carries the struct mirror layout contract.\n",
    );
    output.push_str("        let raw = unsafe { rureal_core::script::types::read_struct_return_host_slot::<Self>(call, layout, shape) }?;\n");
    output.push_str("        <Self as rureal_core::script::types::FromScript>::from_script(raw)\n");
    output.push_str("    }\n");
    output.push_str("}\n\n");

    if !runtime_value_struct(def) {
        // 值结构体按字段路径与属性/容器共享编组路径。
        let _ = writeln!(output, "impl rureal_core::script::value::RurealValue for {name} {{");
        output.push_str("    const KIND: u32 = rureal_core::rureal_sys::SCRIPT_TYPE_STRUCT;\n");
        output.push_str(
            "    fn read_property(object_id: u64, path: &rureal_core::script::value::Path) -> Self {\n",
        );
        output.push_str("        Self {\n");
        for (field, rust_name, rust_type) in &fields {
            let ue_name = &field.name;
            let _ = writeln!(
                output,
                "            {rust_name}: rureal_core::handle::read_field_value::<{rust_type}>(object_id, &path.with_field({ue_name:?})),"
            );
        }
        output.push_str("        }\n    }\n");
        // 镜像结构体的字段读取沿用同一可失败通道；字段枚举是开放值域，
        // 但宿主读取失败必须传给调用方，不能静默替换为默认字段。
        output.push_str(
            "    fn try_read_property(object_id: u64, path: &rureal_core::script::value::Path) -> Option<Self> {\n",
        );
        output.push_str("        Some(Self {\n");
        for (field, rust_name, rust_type) in &fields {
            let ue_name = &field.name;
            let _ = writeln!(
                output,
                "            {rust_name}: rureal_core::handle::try_read_field_value::<{rust_type}>(object_id, &path.with_field({ue_name:?}))?,"
            );
        }
        output.push_str("        })\n    }\n");
        output.push_str(
            "    fn write_property(&self, object_id: u64, path: &rureal_core::script::value::Path) {\n",
        );
        output.push_str("        if !Self::try_write_property(self, object_id, path) {\n");
        let _ = writeln!(
            output,
            "            rureal_core::log_warn(&format!(\"ReplacePathValue failed for {name} on object {{object_id}}, property {{:?}}; no incremental write attempted\", path.name()));"
        );
        output.push_str("        }\n    }\n");
        // The encoder emits a sparse payload; it cannot know where the value will
        // be used. Generated setters check that context separately. The host still
        // authorizes and validates writes, including manual RurealValue calls.
        if let Err(reason) = struct_replacement_support(def, ctx, 1, ReplacementMode::Preserve) {
            let _ = writeln!(
                output,
                "    fn encode_property_value(&self, _encoder: &mut rureal_core::script::value::PropertyValueEncoder) -> bool {{"
            );
            let _ = writeln!(output, "        false // {reason}");
        } else {
            output.push_str(ENCODE_PROPERTY_VALUE_SIGNATURE);
            output.push_str("        encoder.node(Self::KIND, |encoder| {\n");
            for (index, (field, rust_name, _)) in
                fields.iter().filter(|(field, _, _)| !field.read_only).enumerate()
            {
                let ue_name = &field.name;
                let prefix = if index == 0 {
                    "   "
                } else {
                    "&& "
                };
                let _ = writeln!(
                    output,
                    "            {prefix}encoder.field({ue_name:?}, |encoder| encoder.value(&self.{rust_name}))"
                );
            }
            output.push_str("        })\n");
        }
        output.push_str("    }\n}\n\n");

        output.push_str("// Compatibility bridge required by legacy dynamic container/property bounds\n// (`RurealValue` for `RsMap`/`RsSet` and `PropertyValueEncoder`); generated\n// static call frames use `ScriptFrameValue`/`ScriptArg` and never invoke it.\n");
        let _ =
            writeln!(output, "impl rureal_core::script::value::ToOwnedScriptValue for {name} {{");
        let _ = writeln!(
            output,
            "    fn to_owned_script_value(&self) -> rureal_core::script::value::OwnedScriptValue {{"
        );
        let _ = writeln!(
            output,
            "        rureal_core::script::value::OwnedScriptValue::number_bits(rureal_core::rureal_sys::SCRIPT_TYPE_STRUCT, 0)"
        );
        output.push_str("    }\n}\n\n");
    }

    Ok(())
}

pub(crate) fn struct_field_type(ty: &TypeRef, ctx: &TypeContext<'_>) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Double => "f64".to_string(),
        TypeRef::Float => "f32".to_string(),
        TypeRef::Bool => "bool".to_string(),
        TypeRef::Uint8 => "u8".to_string(),
        TypeRef::Int32 => "i32".to_string(),
        TypeRef::Int64 => "i64".to_string(),
        TypeRef::Uint64 => "u64".to_string(),
        TypeRef::Int16 => "i16".to_string(),
        TypeRef::Uint16 => "u16".to_string(),
        TypeRef::Int8 => "i8".to_string(),
        TypeRef::Uint32 => "u32".to_string(),
        TypeRef::Enum(name) => ctx.enum_rust(name)?.to_string(),
        TypeRef::Struct(name) => ctx.struct_rust(name)?.to_string(),
        other => {
            return Err(format!(
                "{R_STRUCT_LAYOUT}: field type {} is not blittable",
                type_label(other)
            ));
        }
    })
}

// Renders one complete class from independent output/context slices; bundling them
// into a wrapper struct would only move the argument list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_class(
    output: &mut String,
    def: &ClassDef,
    ctx: &TypeContext<'_>,
    plan_names: &BTreeMap<(String, String), String>,
    layout_functions: &mut Vec<String>,
    layout_names: &mut BTreeSet<String>,
    property_handle_names: &mut BTreeSet<String>,
    typed_thunk_adapters: &mut Vec<TypedThunkAdapter>,
) -> Result<(), String> {
    let name = ctx.names.class(def);
    let super_name = match &def.super_path {
        Some(super_path) => Some(
            ctx.class_rust(&TypeName::from_path(super_path.clone()))
                .ok_or_else(|| format!("unknown superclass '{super_path}'"))?,
        ),
        None => None,
    };

    output.push_str("#[derive(Clone, Copy)]\n");
    let _ = writeln!(output, "pub struct {name} {{");
    match &super_name {
        Some(super_name) => {
            let _ = writeln!(output, "    base: {super_name},");
        }
        None => output.push_str("    object: ObjectPtr,\n"),
    }
    output.push_str("}\n\n");

    let kind = if def.is_interface {
        "rureal_core::rureal_sys::SCRIPT_TYPE_INTERFACE"
    } else {
        "rureal_core::rureal_sys::SCRIPT_TYPE_OBJECT"
    };
    render_script_type_meta(output, name, kind, &def.path);
    render_class_script_type(output, def, name);

    let _ = writeln!(output, "impl {name} {{");
    output.push_str("    /// 将引擎对象指针包装为该类的视图。\n");
    output.push_str("    pub const fn from_object(object: ObjectPtr) -> Self {\n");
    match &super_name {
        Some(super_name) => {
            let _ = writeln!(output, "        Self {{ base: {super_name}::from_object(object) }}");
        }
        None => output.push_str("        Self { object }\n"),
    }
    output.push_str("    }\n\n");
    output.push_str("    /// 原始引擎对象指针。\n");
    output.push_str("    pub fn raw(&self) -> ObjectPtr {\n");
    match &super_name {
        Some(_) => output.push_str("        self.base.raw()\n"),
        None => output.push_str("        self.object\n"),
    }
    output.push_str("    }\n");
    let _ = writeln!(output, "}}\n");

    if let Some(super_name) = &super_name {
        let _ = writeln!(output, "impl core::ops::Deref for {name} {{");
        let _ = writeln!(output, "    type Target = {super_name};");
        output.push_str("    fn deref(&self) -> &Self::Target {\n        &self.base\n    }\n}\n\n");
    }

    render_class_traits(output, def, name)?;

    let mut method_names = BTreeSet::from([String::from("raw"), String::from("from_object")]);

    // 接口包装：接口声明来自反射，用非拥有视图转换。
    for interface in &def.interfaces {
        let interface_local = ctx
            .names
            .class_by_path(interface)
            .ok_or_else(|| format!("unknown interface '{interface}'"))?;
        let interface_rust = ctx
            .class_rust(&TypeName::from_path(interface.clone()))
            .ok_or_else(|| format!("unknown interface '{interface}'"))?;
        let base = snake_case(strip_type_prefix(interface_local));
        let method = unique_ident(&format!("as_{base}"), &mut method_names);
        let _ = writeln!(output, "impl {name} {{");
        let _ = writeln!(output, "    /// 以反射声明的接口视图借用该对象（接口实现由 UE 保证）。");
        let _ = writeln!(
            output,
            "    pub fn {method}(&self) -> {interface_rust} {{ {interface_rust}::from_object(self.raw()) }}"
        );
        output.push_str("}\n\n");
    }

    let mut atomic_setters = Vec::new();
    for property in &def.properties {
        match &property.ty {
            TypeRef::Delegate(kind) => {
                render_delegate_property(
                    output,
                    def,
                    property,
                    *kind,
                    ctx,
                    &mut method_names,
                    property_handle_names,
                );
            }
            _ => {
                if let Some(setter) = render_property(
                    output,
                    def,
                    property,
                    ctx,
                    &mut method_names,
                    property_handle_names,
                )? {
                    atomic_setters.push(setter);
                }
            }
        }
    }

    let mut entries = Vec::new();
    for function in &def.functions {
        let base =
            snake_case(strip_function_prefix(function.metadata_name().unwrap_or(&function.name)));
        let method = unique_ident(&base, &mut method_names);
        let try_method =
            unique_ident(&format!("try_{}", method.trim_start_matches("r#")), &mut method_names);
        let layout_name = unique_ident(
            &format!(
                "layout_{}_{}",
                snake_case(strip_type_prefix(name)),
                method.trim_start_matches("r#")
            ),
            layout_names,
        );
        render_layout_function(output, def, function, &layout_name)?;
        layout_functions.push(layout_name.clone());
        entries.push((method, try_method, layout_name));
    }

    if !entries.is_empty() || !atomic_setters.is_empty() {
        let _ = writeln!(output, "impl {name} {{");
        for (function, (method, try_method, layout_name)) in def.functions.iter().zip(entries) {
            let plan_name =
                plan_names.get(&(def.path.clone(), function.name.clone())).ok_or_else(|| {
                    format!("missing call plan name for {}::{}", def.path, function.name)
                })?;
            render_function(
                output,
                def,
                function,
                &method,
                &try_method,
                &layout_name,
                plan_name,
                ctx,
                &mut method_names,
            )?;
            if let Some(source) = typed_thunk::source(function) {
                typed_thunk_adapters.push(TypedThunkAdapter {
                    source: source.to_owned(),
                    adapter: format!("{}::{}", def.path, function.name),
                    rust_method: format!("{name}::{method}"),
                });
            }
        }
        // Additive helpers must not rename existing accessors, functions, or default wrappers.
        for setter in atomic_setters {
            setter.render(output, def, &mut method_names);
        }
        output.push_str("}\n\n");
    }

    Ok(())
}

pub(crate) fn emit_plan_shape(
    output: &mut String,
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
    counter: &mut usize,
) -> Result<String, String> {
    let init = match ty {
        TypeRef::Double => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Double)".to_string(),
        TypeRef::Float => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Float)".to_string(),
        TypeRef::Bool => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Bool)".to_string(),
        TypeRef::Uint8 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Uint8)".to_string(),
        TypeRef::Int32 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Int32)".to_string(),
        TypeRef::Uint32 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Uint32)".to_string(),
        TypeRef::Int64 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Int64)".to_string(),
        TypeRef::Uint64 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Uint64)".to_string(),
        TypeRef::Int16 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Int16)".to_string(),
        TypeRef::Uint16 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Uint16)".to_string(),
        TypeRef::Int8 => "rureal_core::script::types::ScriptShape::Scalar(rureal_core::script::types::ScalarKind::Int8)".to_string(),
        TypeRef::String => "rureal_core::script::types::ScriptShape::string(rureal_core::script::types::StringEncoding::FString)".to_string(),
        TypeRef::Name => "rureal_core::script::types::ScriptShape::string(rureal_core::script::types::StringEncoding::Name)".to_string(),
        TypeRef::Text => "rureal_core::script::types::ScriptShape::string(rureal_core::script::types::StringEncoding::Text)".to_string(),
        TypeRef::Utf8String => "rureal_core::script::types::ScriptShape::string(rureal_core::script::types::StringEncoding::Utf8)".to_string(),
        TypeRef::FieldPath => "rureal_core::script::types::ScriptShape::string(rureal_core::script::types::StringEncoding::Path)".to_string(),
        TypeRef::Enum(name) => {
            let rust = ctx.enum_rust(name)?;
            format!("<{rust} as rureal_core::script::types::__generated::ShapeProvider>::SHAPE")
        }
        TypeRef::Struct(name) => {
            let rust = ctx.struct_rust(name)?;
            format!("<{rust} as rureal_core::script::types::__generated::ShapeProvider>::SHAPE")
        }
        TypeRef::Object(name) => format!(
            "rureal_core::script::types::ScriptShape::object({:?}, rureal_core::script::types::ObjectRefKind::Object)",
            name.path.as_deref()
        ),
        TypeRef::Interface(name) => match name.path.as_deref() {
            Some(path) => format!(
                "rureal_core::script::types::ScriptShape::interface({path:?})"
            ),
            None => "rureal_core::script::types::ScriptShape::object(None, rureal_core::script::types::ObjectRefKind::Interface)".to_string(),
        },
        TypeRef::Class(name) => format!(
            "rureal_core::script::types::ScriptShape::object({:?}, rureal_core::script::types::ObjectRefKind::Class)",
            name.path.as_deref()
        ),
        TypeRef::SoftObject(name) => format!(
            "rureal_core::script::types::ScriptShape::object({:?}, rureal_core::script::types::ObjectRefKind::SoftObject)",
            name.path.as_deref()
        ),
        TypeRef::SoftClass(name) => format!(
            "rureal_core::script::types::ScriptShape::object({:?}, rureal_core::script::types::ObjectRefKind::SoftClass)",
            name.path.as_deref()
        ),
        TypeRef::WeakObject(name) => format!(
            "rureal_core::script::types::ScriptShape::object({:?}, rureal_core::script::types::ObjectRefKind::Weak)",
            name.path.as_deref()
        ),
        TypeRef::LazyObject(name) => format!(
            "rureal_core::script::types::ScriptShape::object({:?}, rureal_core::script::types::ObjectRefKind::Lazy)",
            name.path.as_deref()
        ),
        TypeRef::Array(inner) => {
            let child = emit_plan_shape(output, inner, ctx, counter)?;
            format!("rureal_core::script::types::ScriptShape::array(&{child})")
        }
        TypeRef::Set(inner) => {
            let child = emit_plan_shape(output, inner, ctx, counter)?;
            format!("rureal_core::script::types::ScriptShape::set(&{child})")
        }
        TypeRef::Optional(inner) => {
            let child = emit_plan_shape(output, inner, ctx, counter)?;
            format!("rureal_core::script::types::ScriptShape::optional(&{child})")
        }
        TypeRef::Map(key, value) => {
            let key = emit_plan_shape(output, key, ctx, counter)?;
            let value = emit_plan_shape(output, value, ctx, counter)?;
            format!("rureal_core::script::types::ScriptShape::map(&{key}, &{value})")
        }
        TypeRef::Delegate(kind) => {
            let kind = match kind {
                DelegateKind::Single => "Single",
                DelegateKind::Multicast => "Multicast",
                DelegateKind::Sparse => "Sparse",
            };
            format!("rureal_core::script::types::ScriptShape::delegate(rureal_core::script::types::DelegateKind::{kind})")
        }
        TypeRef::Unsupported(_) => {
            "rureal_core::script::types::ScriptShape::unsupported(\"unsupported\", \"unsupported\")".to_string()
        }
    };
    let name = format!("__RUREAL_PLAN_SHAPE_{}", *counter);
    *counter += 1;
    let _ = writeln!(
        output,
        "#[allow(dead_code)]\nstatic {name}: rureal_core::script::types::ScriptShape = {init};\n"
    );
    Ok(name)
}

pub(crate) fn render_typed_call_plans(
    output: &mut String,
    classes: &[&ClassDef],
    ctx: &TypeContext<'_>,
    plan_names: &BTreeMap<(String, String), String>,
) -> Result<(), String> {
    let mut body = String::new();
    let mut counter = 0usize;
    let mut emitted_plans = Vec::new();
    for class in classes {
        for function in &class.functions {
            let plan_name = plan_names
                .get(&(class.path.clone(), function.name.clone()))
                .ok_or_else(|| {
                    format!("missing call plan name for {}::{}", class.path, function.name)
                })?
                .clone();
            let mut params = Vec::new();
            for param in &function.params {
                let shape = emit_plan_shape(&mut body, &param.ty, ctx, &mut counter)?;
                params.push(format!(
                    "rureal_core::script::types::TypedParamPlan {{ name: {:?}, direction: {}, shape: &{} }}",
                    param.name,
                    direction_code(param.direction),
                    shape
                ));
            }
            let params_name = format!("{plan_name}_PARAMS");
            let _ = writeln!(
                body,
                "#[allow(dead_code)]\nstatic {params_name}: &[rureal_core::script::types::TypedParamPlan] = &[\n            {}\n        ];\n",
                params.join(",\n            ")
            );
            let output_shape = match &function.output {
                Some(ty) => {
                    let shape = emit_plan_shape(&mut body, ty, ctx, &mut counter)?;
                    format!("Some(&{shape})")
                }
                None => "None".to_string(),
            };
            let _ = writeln!(
                body,
                "#[allow(dead_code)]\npub static {plan_name}: rureal_core::script::types::TypedCallPlan = rureal_core::script::types::TypedCallPlan {{\n            class_path: {:?},\n            function_name: {:?},\n            params: {params_name},\n            output: {output_shape},\n        }};\n",
                class.path, function.name
            );
            emitted_plans.push(plan_name);
        }
    }
    if !body.is_empty() {
        output.push_str("/// 生成函数的静态类型调用计划。\npub mod __rureal_typed_call_plans {\n");
        if ctx.scope.is_none() {
            // Isolated split layout keeps short type names in parent scope; child modules need
            // the parent's imports to resolve the static plan shapes.
            output.push_str("    #[allow(unused_imports)]\n    use super::*;\n");
        }
        output.push_str(&body);
        output.push_str("}\n\n");
        output.push_str("/// 校验所有生成的静态类型调用计划；错误显式返回 `ScriptResult`。\npub fn validate_call_plans() -> rureal_core::ScriptResult<()> {\n");
        for plan in &emitted_plans {
            let _ = writeln!(output, "    __rureal_typed_call_plans::{plan}.validate()?;");
        }
        output.push_str("    Ok(())\n}\n\n");
    }
    Ok(())
}

pub(crate) fn render_class_script_type(output: &mut String, def: &ClassDef, name: &str) {
    let (shape, ffi) = if def.is_interface {
        (
            format!("rureal_core::script::types::ScriptShape::interface({:?})", def.path),
            "rureal_core::script::types::ScriptInterfaceId",
        )
    } else {
        (
            format!(
                "rureal_core::script::types::ScriptShape::object(Some({:?}), rureal_core::script::types::ObjectRefKind::Object)",
                def.path
            ),
            "rureal_core::script::types::ScriptObjectId",
        )
    };
    let _ =
        writeln!(output, "impl rureal_core::script::types::__generated::Sealed for {name} {{}}");
    let _ = writeln!(
        output,
        "impl rureal_core::script::types::__generated::ShapeProvider for {name} {{"
    );
    let _ = writeln!(output, "    const SHAPE: rureal_core::script::types::ScriptShape = {shape};");
    output.push_str("}\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptType for {name} {{");
    let _ = writeln!(output, "    const PATH: &'static str = {:?};", def.path);
    let _ = writeln!(output, "    type Ffi = {ffi};");
    output.push_str("}\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ToScript for {name} {{");
    let _ = writeln!(
        output,
        "    fn to_script(&self) -> rureal_core::ScriptResult<Self::Ffi> {{ Ok({ffi}::new(self.raw().id())) }}"
    );
    output.push_str("}\n\n");
    let _ = writeln!(output, "impl rureal_core::script::types::FromScript for {name} {{");
    let _ = writeln!(
        output,
        "    fn from_script(ffi: Self::Ffi) -> rureal_core::ScriptResult<Self> {{ Ok(Self::from_object(ObjectPtr::from_id(ffi.raw()))) }}"
    );
    output.push_str("}\n\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptArg for {name} {{");
    let _ = writeln!(output, "    type Repr<'a> = {ffi} where Self: 'a;");
    let _ = writeln!(
        output,
        "    fn as_arg<'a>(&'a self) -> rureal_core::ScriptResult<Self::Repr<'a>> {{ Ok({ffi}::new(self.raw().id())) }}"
    );
    output.push_str("}\n\n");
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptReturn for {name} {{");
    let _ = writeln!(
        output,
        "    fn into_return(self) -> rureal_core::ScriptResult<Self::Ffi> {{ Ok({ffi}::new(self.raw().id())) }}"
    );
    output.push_str("}\n\n");
    let reference = if def.is_interface {
        "rureal_core::script::types::ObjectRefKind::Interface"
    } else {
        "rureal_core::script::types::ObjectRefKind::Object"
    };
    let _ = writeln!(output, "impl rureal_core::script::types::ScriptFrameValue for {name} {{");
    output.push_str("    fn check_frame_shape(shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<()> {\n");
    let _ = writeln!(
        output,
        "        rureal_core::script::types::expect_object_shape::<Self>(shape, {reference})"
    );
    output.push_str("    }\n");
    output.push_str("    fn write_frame_arg(&self, call: &mut rureal_core::engine::CallBuffer, _index: usize, offset: i32, shape: &rureal_core::script::types::ScriptShape, _direction: u8) -> rureal_core::ScriptResult<()> {\n");
    output.push_str("        Self::check_frame_shape(shape)?;\n");
    output.push_str(
        "        let ffi = <Self as rureal_core::script::types::ScriptArg>::as_arg(self)?;\n",
    );
    output.push_str("        rureal_core::script::types::validate_ffi_shape(&ffi, shape)?;\n");
    output.push_str("        rureal_core::script::types::write_object_host_slot(call, offset, ffi.raw(), shape)\n");
    output.push_str("    }\n");
    output.push_str("    fn read_frame_out(call: &rureal_core::engine::CallBuffer, _index: usize, offset: i32, shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<Self> {\n");
    output.push_str("        Self::check_frame_shape(shape)?;\n");
    output.push_str("        let id = rureal_core::script::types::read_object_host_slot(call, offset, shape)?;\n");
    let _ = writeln!(
        output,
        "        <Self as rureal_core::script::types::FromScript>::from_script({ffi}::new(id))"
    );
    output.push_str("    }\n");
    output.push_str("    fn read_frame_return(call: &rureal_core::engine::CallBuffer, layout: &rureal_core::engine::FunctionLayout, shape: &rureal_core::script::types::ScriptShape) -> rureal_core::ScriptResult<Self> {\n");
    output.push_str("        Self::check_frame_shape(shape)?;\n");
    output.push_str("        let id = rureal_core::script::types::read_object_return_host_slot(call, layout, shape)?;\n");
    let _ = writeln!(
        output,
        "        <Self as rureal_core::script::types::FromScript>::from_script({ffi}::new(id))"
    );
    output.push_str("    }\n");
    output.push_str("}\n\n");
}

pub(crate) fn render_class_traits(
    output: &mut String,
    def: &ClassDef,
    name: &str,
) -> Result<(), String> {
    let kind = if def.is_interface {
        "rureal_core::rureal_sys::SCRIPT_TYPE_INTERFACE"
    } else {
        "rureal_core::rureal_sys::SCRIPT_TYPE_OBJECT"
    };

    let _ = writeln!(output, "impl rureal_core::script::value::RurealValue for {name} {{");
    let _ = writeln!(output, "    const KIND: u32 = {kind};");
    output.push_str(
        "    fn read_property(object_id: u64, path: &rureal_core::script::value::Path) -> Self {\n",
    );
    output.push_str(
        "        Self::from_object(ObjectPtr::from_id(rureal_core::handle::get_element_object_path(object_id, path)))\n",
    );
    output.push_str("    }\n");
    output.push_str(
        "    fn write_property(&self, object_id: u64, path: &rureal_core::script::value::Path) {\n",
    );
    output.push_str(
        "        let _ = rureal_core::handle::set_element_object_path(object_id, path, self.raw().id());\n",
    );
    output.push_str("    }\n");
    render_leaf_encoder(output);
    output.push_str("}\n\n");

    output.push_str("// Compatibility bridge required by legacy dynamic container/property bounds\n// (`RurealValue` for `RsMap`/`RsSet` and `PropertyValueEncoder`); generated\n// static call frames use `ScriptFrameValue`/`ScriptArg` and never invoke it.\n");
    let _ = writeln!(output, "impl rureal_core::script::value::ToOwnedScriptValue for {name} {{");
    let _ = writeln!(
        output,
        "    fn to_owned_script_value(&self) -> rureal_core::script::value::OwnedScriptValue {{"
    );
    let _ = writeln!(
        output,
        "        rureal_core::script::value::OwnedScriptValue::object({kind}, self.raw().id())"
    );
    output.push_str("    }\n}\n\n");

    let _ = writeln!(output, "impl rureal_core::script::container::RurealKey for {name} {{");
    output.push_str(
        "    fn key_eq(&self, other: &Self) -> bool { self.raw().id() == other.raw().id() }\n",
    );
    output.push_str(
        "    fn key_hash<H: core::hash::Hasher>(&self, state: &mut H) { core::hash::Hash::hash(&self.raw().id(), state); }\n",
    );
    output.push_str("}\n\n");

    Ok(())
}

pub(crate) struct AtomicPropertySetter<'a> {
    property_name: &'a str,
    setter_name: String,
    rust_type: String,
    handle_fn: String,
    write_expr: String,
}

impl AtomicPropertySetter<'_> {
    pub(crate) fn render(
        self,
        output: &mut String,
        class: &ClassDef,
        method_names: &mut BTreeSet<String>,
    ) {
        let Self {
            property_name,
            setter_name,
            rust_type,
            handle_fn,
            write_expr,
        } = self;
        let try_setter = unique_ident(&format!("try_{setter_name}"), method_names);
        let _ = writeln!(
            output,
            "    /// 原子写入属性 `{property_name}`；失败时返回 `false`，不修改属性。"
        );
        let _ = writeln!(output, "    pub fn {try_setter}(&self, value: {rust_type}) -> bool {{");
        let _ = writeln!(output, "        let handle = match {handle_fn}() {{");
        output.push_str("            Ok(handle) => handle,\n");
        output.push_str("            Err(error) => {\n");
        let _ = writeln!(
            output,
            "                rureal_core::log_warn(&format!(\"property handle resolve failed for {{}}::{{}}: {{}}\", {:?}, {property_name:?}, error));",
            class.path
        );
        output.push_str("                return false;\n            }\n        };\n");
        let _ = writeln!(output, "        match handle.set(self.raw().id(), {write_expr}) {{");
        output.push_str("            Ok(()) => true,\n");
        output.push_str("            Err(error) => {\n");
        let _ = writeln!(
            output,
            "                rureal_core::log_warn(&format!(\"property handle write failed for {{}}::{{}}: {{}}\", {:?}, {property_name:?}, error));",
            class.path
        );
        output.push_str("                false\n            }\n        }\n    }\n\n");

        let _ = writeln!(output, "    /// 写入属性 `{property_name}`，失败时记录警告。");
        let _ = writeln!(output, "    pub fn {setter_name}(&self, value: {rust_type}) {{");
        let _ = writeln!(output, "        if !self.{try_setter}(value) {{");
        let _ = writeln!(
            output,
            "            rureal_core::log_warn(&format!(\"ReplacePathValue failed for {{}}::{{}} (object {{}}); no incremental write attempted\", {:?}, {property_name:?}, self.raw().id()));",
            class.path
        );
        output.push_str("        }\n    }\n\n");
    }
}

/// 属性 getter 是否必须走可失败读取通道。
///
/// 枚举叶值保留开放原始值语义（未知原始值仍可读取），但宿主读取失败不能
/// 被替换成默认值；包含这类叶值的容器与镜像结构体把失败继续向上传递。
pub(crate) fn property_read_can_fail(ty: &TypeRef, ctx: &TypeContext<'_>) -> bool {
    read_can_fail(ty, ctx, &mut BTreeSet::new())
}

pub(crate) fn read_can_fail(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
    visiting: &mut BTreeSet<String>,
) -> bool {
    match ty {
        TypeRef::Enum(_) => true,
        TypeRef::Array(inner) | TypeRef::Set(inner) | TypeRef::Optional(inner) => {
            read_can_fail(inner, ctx, visiting)
        }
        TypeRef::Map(key, value) => {
            read_can_fail(key, ctx, visiting) || read_can_fail(value, ctx, visiting)
        }
        TypeRef::Struct(name) => {
            let Some(structure) = ctx.struct_def(name) else {
                return false;
            };
            if runtime_value_struct(structure) {
                return false;
            }
            let key = name.path.clone().unwrap_or_else(|| name.name.clone());
            if !visiting.insert(key.clone()) {
                return false;
            }
            let fallible =
                structure.fields.iter().any(|field| read_can_fail(&field.ty, ctx, visiting));
            visiting.remove(&key);
            fallible
        }
        _ => false,
    }
}

/// 属性句柄种类。
pub(crate) enum PropertyHandleKind {
    Value(String),
    Path(String),
}

impl PropertyHandleKind {
    pub(crate) fn handle_type(&self) -> &str {
        match self {
            Self::Value(ty) | Self::Path(ty) => ty,
        }
    }

    pub(crate) fn constructor(&self) -> &'static str {
        match self {
            Self::Value(_) => "rureal_core::handle::PropertyHandle",
            Self::Path(_) => "rureal_core::handle::PropertyPathHandle",
        }
    }

    pub(crate) fn is_path(&self) -> bool {
        matches!(self, Self::Path(_))
    }
}

/// 计算属性句柄种类与对应的 Rust 类型。
pub(crate) fn property_handle_kind(ty: &TypeRef, rust_type: &str) -> PropertyHandleKind {
    match ty {
        TypeRef::Enum(_)
        | TypeRef::Struct(_)
        | TypeRef::Array(_)
        | TypeRef::Set(_)
        | TypeRef::Map(_, _)
        | TypeRef::Optional(_) => PropertyHandleKind::Path(rust_type.to_string()),
        TypeRef::Object(_) | TypeRef::Interface(_) | TypeRef::Class(_) => {
            PropertyHandleKind::Value("rureal_core::handle::ObjectId".to_string())
        }
        _ => PropertyHandleKind::Value(rust_type.to_string()),
    }
}

/// 将句柄值转换为既有属性 getter 的返回类型。
pub(crate) fn property_handle_read_expr(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
    value: &str,
    path_handle: bool,
) -> String {
    if path_handle {
        return value.to_string();
    }
    match ty {
        TypeRef::Object(name) => match ctx.class_rust(name) {
            Some(rust) => {
                format!("{rust}::from_object(rureal_core::ObjectPtr::from_id(({value}).raw()))")
            }
            None => format!("rureal_core::UObj::from_id(({value}).raw())"),
        },
        TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(rust) => {
                format!("{rust}::from_object(rureal_core::ObjectPtr::from_id(({value}).raw()))")
            }
            None => format!("rureal_core::UInterface::from_id(({value}).raw())"),
        },
        TypeRef::Class(name) => match ctx.class_rust(name) {
            Some(rust) => {
                format!("rureal_core::SubclassOf::<{rust}>::from_id(({value}).raw())")
            }
            None => format!("rureal_core::SubclassOf::<()>::from_id(({value}).raw())"),
        },
        _ => value.to_string(),
    }
}

/// 将既有属性 setter 的值转换为句柄可写入的对象 id。
pub(crate) fn property_handle_write_expr(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
    value: &str,
    path_handle: bool,
) -> String {
    if path_handle {
        return value.to_string();
    }
    match ty {
        TypeRef::Object(name) | TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(_) => format!("rureal_core::handle::ObjectId::new(({value}).raw().id())"),
            None => format!("rureal_core::handle::ObjectId::new(({value}).id())"),
        },
        TypeRef::Class(_) => format!("rureal_core::handle::ObjectId::new(({value}).id())"),
        _ => value.to_string(),
    }
}

/// 句柄读取失败时保持既有非可失败 getter 的默认返回值。
pub(crate) fn property_handle_fallback_expr(ty: &TypeRef, ctx: &TypeContext<'_>) -> String {
    match ty {
        TypeRef::Object(name) => match ctx.class_rust(name) {
            Some(rust) => {
                format!("{rust}::from_object(rureal_core::ObjectPtr::from_id(0))")
            }
            None => "rureal_core::UObj::from_id(0)".to_string(),
        },
        TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(rust) => {
                format!("{rust}::from_object(rureal_core::ObjectPtr::from_id(0))")
            }
            None => "rureal_core::UInterface::from_id(0)".to_string(),
        },
        TypeRef::Class(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::SubclassOf::<{rust}>::from_id(0)"),
            None => "rureal_core::SubclassOf::<()>::from_id(0)".to_string(),
        },
        TypeRef::Array(_) => "rureal_core::RsArray::new()".to_string(),
        TypeRef::Set(_) => "rureal_core::RsSet::new()".to_string(),
        TypeRef::Map(_, _) => "rureal_core::RsMap::new()".to_string(),
        TypeRef::Optional(_) => "None".to_string(),
        _ => "Default::default()".to_string(),
    }
}

pub(crate) fn render_property_handle_function(
    output: &mut String,
    class: &ClassDef,
    def: &PropertyDef,
    kind: &PropertyHandleKind,
    handle_fn: &str,
) {
    let handle_type = kind.handle_type();
    let constructor = kind.constructor();
    let _ = writeln!(
        output,
        "fn {handle_fn}() -> rureal_core::ScriptResult<{constructor}<{handle_type}>> {{"
    );
    let _ = writeln!(
        output,
        "    static HANDLE: rureal_core::handle::HandleCache<{constructor}<{handle_type}>> = rureal_core::handle::HandleCache::new();"
    );
    let _ = writeln!(
        output,
        "    HANDLE.get_or_resolve({:?}, {:?}, || {constructor}::<{handle_type}>::resolve({:?}, {:?}))",
        class.path, def.name, class.path, def.name
    );
    output.push_str("}\n\n");
}

pub(crate) fn render_property<'a>(
    output: &mut String,
    class: &ClassDef,
    def: &'a PropertyDef,
    ctx: &TypeContext<'_>,
    method_names: &mut BTreeSet<String>,
    handle_names: &mut BTreeSet<String>,
) -> Result<Option<AtomicPropertySetter<'a>>, String> {
    let (rust_type, _) = property_type_info(&def.ty, ctx)?;
    let fallible_read = property_read_can_fail(&def.ty, ctx);
    let script_name = def.metadata_name().unwrap_or(&def.name);
    let base = if matches!(def.ty, TypeRef::Bool) {
        strip_bool_prefix(script_name)
    } else {
        script_name
    };
    let base = snake_case(base);
    let readable = !def.has_named_getter();
    let atomic = match &def.ty {
        TypeRef::Array(_) | TypeRef::Map(_, _) | TypeRef::Set(_) | TypeRef::Optional(_) => true,
        // Hand-written mirrors retain their existing setter until they have a whole-value encoder.
        TypeRef::Struct(name) => ctx.struct_def(name).is_some_and(|def| !runtime_value_struct(def)),
        _ => false,
    };
    if !readable {
        log_unsupported(&format!("{}::{}: property-named-getter", class.path, def.name));
    }
    let writable = if def.is_read_only() {
        false
    } else if let Some(reason) = property_write_rejection(def, atomic, ctx) {
        log_unsupported(&format!("{}::{}: {reason}", class.path, def.name));
        false
    } else {
        true
    };
    let getter = readable.then(|| unique_ident(&base, method_names));
    let setter = writable.then(|| {
        let stem = getter.as_deref().unwrap_or(&base).trim_start_matches("r#");
        unique_ident(&format!("set_{stem}"), method_names)
    });
    let handle_kind = property_handle_kind(&def.ty, &rust_type);
    let path_handle = handle_kind.is_path();
    let handle_stem = getter.as_deref().unwrap_or(&base).trim_start_matches("r#");
    let try_get = readable.then(|| unique_ident(&format!("try_get_{handle_stem}"), method_names));
    let try_set = (writable && !atomic)
        .then(|| unique_ident(&format!("try_set_{handle_stem}"), method_names));
    let legacy_setter = setter.as_deref().filter(|_| !atomic);
    let class_name = ctx.names.class(class);
    let handle_fn = if getter.is_some() || setter.is_some() {
        let handle_fn = unique_ident(
            &format!(
                "property_handle_{}_{}",
                snake_case(strip_type_prefix(class_name)),
                snake_case(&def.name)
            ),
            handle_names,
        );
        render_property_handle_function(output, class, def, &handle_kind, &handle_fn);
        Some(handle_fn)
    } else {
        None
    };
    if getter.is_some() || legacy_setter.is_some() {
        let _ = writeln!(output, "impl {class_name} {{");
        if let Some(getter) = &getter {
            if fallible_read {
                let _ = writeln!(
                    output,
                    "    /// 读取属性 `{}`；宿主读取失败时返回 `None`，不回退默认值。",
                    def.name
                );
            } else {
                let _ = writeln!(output, "    /// 读取属性 `{}`。", def.name);
            }
            if let Some(default) = &def.default {
                let _ = writeln!(output, "    /// UHT 默认值：{}。", default_label(default));
            }
            let try_get_name = try_get.as_deref().expect("getter has checked accessor");
            if fallible_read {
                let _ = writeln!(output, "    pub fn {getter}(&self) -> Option<{rust_type}> {{");
                let _ = writeln!(output, "        match self.{try_get_name}() {{");
                output.push_str("            Ok(value) => Some(value),\n");
                output.push_str("            Err(error) => {\n");
                let _ = writeln!(
                    output,
                    "                rureal_core::log_warn(&format!(\"property handle read failed for {{}}::{{}}: {{}}\", {:?}, {:?}, error));",
                    class.path, def.name
                );
                output.push_str("                None\n            }\n        }\n    }\n");
            } else {
                let _ = writeln!(output, "    pub fn {getter}(&self) -> {rust_type} {{");
                let _ = writeln!(output, "        match self.{try_get_name}() {{");
                output.push_str("            Ok(value) => value,\n");
                output.push_str("            Err(error) => {\n");
                let _ = writeln!(
                    output,
                    "                rureal_core::log_warn(&format!(\"property handle read failed for {{}}::{{}}: {{}}\", {:?}, {:?}, error));",
                    class.path, def.name
                );
                let _ = writeln!(
                    output,
                    "                {}",
                    property_handle_fallback_expr(&def.ty, ctx)
                );
                output.push_str("            }\n        }\n    }\n");
            }
        }

        if let (Some(setter_name), Some(try_set)) = (legacy_setter, try_set.as_deref()) {
            let _ = writeln!(output, "\n    /// 写入属性 `{}`。", def.name);
            let _ = writeln!(output, "    pub fn {setter_name}(&self, value: {rust_type}) {{");
            let _ = writeln!(output, "        if let Err(error) = self.{try_set}(value) {{");
            let _ = writeln!(
                output,
                "            rureal_core::log_warn(&format!(\"property handle write failed for {{}}::{{}}: {{}}\", {:?}, {:?}, error));",
                class.path, def.name
            );
            output.push_str("        }\n    }\n");
        }

        if let (Some(try_get), Some(handle_fn)) = (try_get.as_deref(), handle_fn.as_deref()) {
            let _ = writeln!(output, "\n    /// 通过属性句柄读取属性 `{}`。", def.name);
            let _ = writeln!(
                output,
                "    pub fn {try_get}(&self) -> rureal_core::ScriptResult<{rust_type}> {{"
            );
            let _ = writeln!(output, "        let value = {handle_fn}()?.get(self.raw().id())?;");
            let _ = writeln!(
                output,
                "        Ok({})",
                property_handle_read_expr(&def.ty, ctx, "value", path_handle)
            );
            output.push_str("    }\n");
        }
        if let (Some(try_set), Some(handle_fn)) = (try_set.as_deref(), handle_fn.as_deref()) {
            let _ = writeln!(output, "\n    /// 通过属性句柄写入属性 `{}`。", def.name);
            let _ = writeln!(
                output,
                "    pub fn {try_set}(&self, value: {rust_type}) -> rureal_core::ScriptResult<()> {{"
            );
            let _ = writeln!(
                output,
                "        {handle_fn}()?.set(self.raw().id(), {})",
                property_handle_write_expr(&def.ty, ctx, "value", path_handle)
            );
            output.push_str("    }\n");
        }
        output.push_str("}\n\n");
    }

    let write_expr = property_handle_write_expr(&def.ty, ctx, "value", path_handle);
    Ok(setter.filter(|_| atomic).map(|setter_name| AtomicPropertySetter {
        property_name: &def.name,
        setter_name,
        rust_type,
        handle_fn: handle_fn.expect("atomic setter has handle"),
        write_expr,
    }))
}

pub(crate) fn property_write_rejection(
    def: &PropertyDef,
    atomic: bool,
    ctx: &TypeContext<'_>,
) -> Option<&'static str> {
    if def.has_named_setter() {
        return Some("property-named-setter");
    }
    if atomic {
        if def.property_replacement_unsupported {
            return Some("property-replacement-unsupported");
        }
        return (!property_replacement_supported(&def.ty, false, ctx))
            .then_some("property-replacement-type");
    }
    if !atomic
        && let TypeRef::Struct(name) = &def.ty
        && let Some(structure) = ctx.struct_def(name)
        && runtime_value_struct(structure)
    {
        // The legacy writer cannot omit fields or provide atomic replacement.
        // Keep it only for the historical direct form with no known write restriction.
        if def.property_replacement_unsupported
            || structure
                .fields
                .iter()
                .any(|field| field.read_only || field.property_replacement_unsupported)
        {
            return Some("property-replacement-unsupported");
        }
        if structure.fields.is_empty() {
            return Some("property-replacement-type");
        }
    }
    // The path-string ABI cannot validate unresolved assets or field types.
    matches!(def.ty, TypeRef::SoftObject(_) | TypeRef::SoftClass(_) | TypeRef::FieldPath)
        .then_some("property-constrained-write")
}

#[derive(Clone, Copy)]
pub(crate) enum ReplacementMode {
    Preserve,
    Rebuild,
}

pub(crate) fn property_replacement_supported(
    ty: &TypeRef,
    needs_hash: bool,
    ctx: &TypeContext<'_>,
) -> bool {
    replacement_type_supported(ty, needs_hash, ctx, 1, ReplacementMode::Preserve)
}

pub(crate) fn replacement_type_supported(
    ty: &TypeRef,
    needs_hash: bool,
    ctx: &TypeContext<'_>,
    depth: usize,
    mode: ReplacementMode,
) -> bool {
    if depth > MAX_REPLACEMENT_DEPTH {
        return false;
    }
    let Some(kind) = ty.kind() else {
        return false;
    };
    if !kind.supports_property_replacement()
        || (needs_hash && !kind.supports_property_replacement_hash())
    {
        return false;
    }

    let child_depth = depth + 1;
    // Container elements are initialized anew; an Optional can also be unset.
    // Once a subtree is rebuilt, no descendant can rely on an old field value.
    let rebuild = ReplacementMode::Rebuild;
    match ty {
        TypeRef::Array(inner) => {
            replacement_type_supported(inner, false, ctx, child_depth, rebuild)
        }
        TypeRef::Set(inner) => replacement_type_supported(inner, true, ctx, child_depth, rebuild),
        TypeRef::Optional(inner) => {
            replacement_type_supported(inner, needs_hash, ctx, child_depth, rebuild)
        }
        TypeRef::Map(key, value) => {
            replacement_type_supported(key, true, ctx, child_depth, rebuild)
                && replacement_type_supported(value, false, ctx, child_depth, rebuild)
        }
        TypeRef::Struct(name) => ctx
            .structs
            .replacement_target(name)
            .is_some_and(|def| struct_replacement_support(def, ctx, depth, mode).is_ok()),
        _ => true,
    }
}

pub(crate) fn struct_replacement_support(
    def: &StructDef,
    ctx: &TypeContext<'_>,
    depth: usize,
    mode: ReplacementMode,
) -> Result<(), &'static str> {
    if runtime_value_struct(def) {
        return Err("hand-written mirror has no whole-value encoder");
    }
    if depth > MAX_REPLACEMENT_DEPTH {
        return Err("property replacement depth exceeded");
    }
    let mut has_writable_field = false;
    for field in &def.fields {
        if field.read_only {
            if matches!(mode, ReplacementMode::Rebuild) {
                return Err("rebuilding a struct requires all fields to be writable");
            }
            continue;
        }
        if field.property_replacement_unsupported {
            return Err("a non-read-only field does not support property replacement");
        }
        if !replacement_type_supported(&field.ty, false, ctx, depth + 1, mode) {
            return Err("a non-read-only field has an unsupported replacement type");
        }
        has_writable_field = true;
    }
    if !has_writable_field {
        return Err("no writable fields");
    }
    Ok(())
}

pub(crate) fn render_delegate_property(
    output: &mut String,
    class: &ClassDef,
    def: &PropertyDef,
    kind: DelegateKind,
    ctx: &TypeContext<'_>,
    method_names: &mut BTreeSet<String>,
    handle_names: &mut BTreeSet<String>,
) {
    let invoke_verb = match kind {
        DelegateKind::Single => "execute",
        // Sparse storage uses the same multicast operations; the host resolves the
        // shared delegate from `FSparseDelegateStorage` by property name.
        DelegateKind::Multicast | DelegateKind::Sparse => "broadcast",
    };
    let base = snake_case(def.metadata_name().unwrap_or(&def.name));
    let class_name = ctx.names.class(class);
    let can_read = delegate_can_read(def);
    let can_write = delegate_can_write(def);
    let handle_fn = if can_read || can_write {
        let handle_fn = unique_ident(
            &format!(
                "delegate_handle_{}_{}",
                snake_case(strip_type_prefix(class_name)),
                snake_case(&def.name)
            ),
            handle_names,
        );
        let _ = writeln!(
            output,
            "fn {handle_fn}() -> rureal_core::ScriptResult<rureal_core::handle::DelegatePropertyHandle> {{"
        );
        output.push_str("    static HANDLE: rureal_core::handle::HandleCache<rureal_core::handle::DelegatePropertyHandle> = rureal_core::handle::HandleCache::new();\n");
        let _ = writeln!(
            output,
            "    HANDLE.get_or_resolve({:?}, {:?}, || rureal_core::handle::DelegatePropertyHandle::resolve({:?}, {:?}))",
            class.path, def.name, class.path, def.name
        );
        output.push_str("}\n\n");
        Some(handle_fn)
    } else {
        None
    };
    let _ = writeln!(output, "impl {class_name} {{");
    if can_write && let Some(handle_fn) = handle_fn.as_deref() {
        let bind = unique_ident(&format!("bind_{base}"), method_names);
        let try_bind =
            unique_ident(&format!("try_{}", bind.trim_start_matches("r#")), method_names);
        let unbind = unique_ident(&format!("unbind_{base}"), method_names);
        let try_unbind =
            unique_ident(&format!("try_{}", unbind.trim_start_matches("r#")), method_names);
        let _ = writeln!(
            output,
            "    /// Bind a reflected function with a matching delegate signature."
        );
        if kind == DelegateKind::Single {
            output.push_str("    /// Replaces the current binding.\n");
        }
        let _ = writeln!(
            output,
            "    pub fn {try_bind}(&self, target: ObjectPtr, function: &str) -> rureal_core::ScriptResult<()> {{"
        );
        let _ = writeln!(output, "        let handle = {handle_fn}()?;");
        output.push_str("        handle.try_add(self.raw().id(), target, function)\n    }\n\n");
        let _ = writeln!(
            output,
            "    pub fn {bind}(&self, target: ObjectPtr, function: &str) -> bool {{"
        );
        let _ = writeln!(output, "        match self.{try_bind}(target, function) {{");
        output.push_str("            Ok(()) => true,\n");
        output.push_str("            Err(error) => {\n");
        let _ = writeln!(
            output,
            "                rureal_core::log_warn(&format!(\"delegate bind {}::{} failed: {{}}\", error));",
            class.path, def.name
        );
        output.push_str("                false\n            }\n        }\n    }\n\n");

        if kind == DelegateKind::Single {
            let _ = writeln!(output, "    /// Clear the current single-cast binding.");
            let _ = writeln!(
                output,
                "    pub fn {try_unbind}(&self) -> rureal_core::ScriptResult<()> {{"
            );
            let _ = writeln!(output, "        let handle = {handle_fn}()?;");
            output.push_str("        handle.try_clear(self.raw().id())\n    }\n\n");
            let _ = writeln!(output, "    pub fn {unbind}(&self) -> bool {{");
            let _ = writeln!(output, "        match self.{try_unbind}() {{");
            output.push_str("            Ok(()) => true,\n");
            output.push_str("            Err(error) => {\n");
            let _ = writeln!(
                output,
                "                rureal_core::log_warn(&format!(\"delegate unbind {}::{} failed: {{}}\", error));",
                class.path, def.name
            );
            output.push_str("                false\n            }\n        }\n    }\n\n");
        } else {
            let _ = writeln!(output, "    /// Remove the specified multicast binding.");
            let _ = writeln!(
                output,
                "    pub fn {try_unbind}(&self, target: ObjectPtr, function: &str) -> rureal_core::ScriptResult<()> {{"
            );
            let _ = writeln!(output, "        let handle = {handle_fn}()?;");
            output.push_str(
                "        handle.try_remove(self.raw().id(), target, function)\n    }\n\n",
            );
            let _ = writeln!(
                output,
                "    pub fn {unbind}(&self, target: ObjectPtr, function: &str) -> bool {{"
            );
            let _ = writeln!(output, "        match self.{try_unbind}(target, function) {{");
            output.push_str("            Ok(()) => true,\n");
            output.push_str("            Err(error) => {\n");
            let _ = writeln!(
                output,
                "                rureal_core::log_warn(&format!(\"delegate unbind {}::{} failed: {{}}\", error));",
                class.path, def.name
            );
            output.push_str("                false\n            }\n        }\n    }\n\n");
        }
    }

    if can_read && let Some(handle_fn) = handle_fn.as_deref() {
        let contains = unique_ident(&format!("is_{base}_bound"), method_names);
        let try_contains =
            unique_ident(&format!("try_{}", contains.trim_start_matches("r#")), method_names);
        let _ = writeln!(output, "    /// Check for the specified binding.");
        let _ = writeln!(
            output,
            "    pub fn {try_contains}(&self, target: ObjectPtr, function: &str) -> rureal_core::ScriptResult<bool> {{"
        );
        let _ = writeln!(output, "        let handle = {handle_fn}()?;");
        output
            .push_str("        handle.try_contains(self.raw().id(), target, function)\n    }\n\n");
        let _ = writeln!(
            output,
            "    pub fn {contains}(&self, target: ObjectPtr, function: &str) -> bool {{"
        );
        let _ = writeln!(output, "        match self.{try_contains}(target, function) {{");
        output.push_str("            Ok(found) => found,\n");
        output.push_str("            Err(error) => {\n");
        let _ = writeln!(
            output,
            "                rureal_core::log_warn(&format!(\"delegate contains {}::{} failed: {{}}\", error));",
            class.path, def.name
        );
        output.push_str("                false\n            }\n        }\n    }\n\n");

        let signature_output =
            def.delegate_signature.as_ref().and_then(|signature| signature.output.as_ref());
        let return_info = match signature_output {
            Some(ty) if kind == DelegateKind::Single => match delegate_return_info(ty, ctx) {
                Ok(info) => Some(info),
                Err(error) => {
                    log_unsupported(&format!("{}::{} execute: {error}", class.path, def.name));
                    None
                }
            },
            Some(_) => {
                log_unsupported(&format!(
                    "{}::{} {invoke_verb}: {R_DELEGATE_RETURN}: only single-cast delegates can publish a return value",
                    class.path, def.name
                ));
                None
            }
            None => None,
        };
        let delegate_params = match delegate_params(def, ctx) {
            Ok(params)
                if params.iter().any(|param| param.output.is_some())
                    && kind != DelegateKind::Single =>
            {
                log_unsupported(&format!(
                    "{}::{} {invoke_verb}: {R_DELEGATE_DIRECTION}: only single-cast delegates can publish out parameters",
                    class.path, def.name
                ));
                None
            }
            Ok(params) => Some(params),
            Err(error) => {
                log_unsupported(&format!("{}::{} {invoke_verb}: {error}", class.path, def.name));
                None
            }
        };
        let unsupported_return = signature_output.is_some() && return_info.is_none();

        if let Some(delegate_params) = delegate_params
            && !unsupported_return
        {
            let invoke = unique_ident(&format!("{invoke_verb}_{base}"), method_names);
            let try_invoke =
                unique_ident(&format!("try_{}", invoke.trim_start_matches("r#")), method_names);
            let mut used = BTreeSet::from([String::from("self"), String::from("call")]);
            let mut signature = String::from("&self");
            let mut param_idents = Vec::new();
            let mut directions = Vec::new();
            let mut names = Vec::new();
            let mut slots = Vec::new();
            let mut values = Vec::new();
            let mut output_args = Vec::new();
            let mut writers = Vec::new();
            for entry in delegate_params {
                names.push(format!("{:?}", entry.param.name));
                directions.push(direction_code(entry.param.direction).to_string());
                slots.push(delegate_slot_expr(entry.slot.as_deref()));
                let name = unique_ident(
                    &snake_case(entry.param.metadata_name().unwrap_or(&entry.param.name)),
                    &mut used,
                );
                param_idents.push(name.clone());
                let _ = write!(signature, ", {name}: {}", entry.rust_type);
                if let Some(writer) = entry.container_writer {
                    // Bind a fixed codec-local name instead of rewriting generated Rust.
                    let body = writer
                        .strip_prefix('{')
                        .and_then(|w| w.strip_suffix('}'))
                        .unwrap_or(&writer);
                    writers.push(format!("{{ let delegate_input = &{name}; {body} }}"));
                } else if entry.param.direction != ParamDirection::Out
                    && let Some(path) = entry.path
                {
                    let id = object_id_expr(&entry.param.ty, &name, ctx)
                        .expect("validated delegate reference parameter");
                    let value = if entry.is_interface {
                        format!(
                            "rureal_core::script::delegate::Value::InterfaceChecked({id}, {path:?})"
                        )
                    } else {
                        format!(
                            "rureal_core::script::delegate::Value::ObjectChecked({id}, {path:?}, {})",
                            entry.is_class
                        )
                    };
                    values.push((entry.index, value));
                } else if let Some(variant) = entry.variant {
                    let value = input_expr(entry.param, &name);
                    values.push((
                        entry.index,
                        format!("rureal_core::script::delegate::Value::{variant}({value})"),
                    ));
                }
                if let Some(output) = entry.output {
                    output_args.push((name, entry.index, output, entry.slot));
                }
            }

            let indexed_values = values
                .iter()
                .map(|(index, value)| format!("({index} as i32, {value})"))
                .collect::<Vec<_>>()
                .join(", ");
            let names = names.join(", ");
            let directions = directions.join(", ");
            let slots = slots.join(", ");
            let expected_return =
                delegate_slot_expr(return_info.as_ref().map(|info| info.slot.as_str()));
            let signature_expr = format!(
                "&rureal_core::script::delegate::CheckedSignature::new(&[{}], &[{}], &[{}], {})",
                names, directions, slots, expected_return
            );
            let values_expr = format!("&[{}]", indexed_values);
            let writer_closure = if writers.is_empty() {
                "|_| Ok::<(), rureal_core::ScriptError>(())".to_string()
            } else {
                let mut closure = String::from("|mut call| -> rureal_core::ScriptResult<()> {\n");
                for writer in writers {
                    let _ = writeln!(
                        closure,
                        "            let writer_result: rureal_core::ScriptResult<()> = {writer};\n            writer_result?;"
                    );
                }
                closure.push_str("            Ok(())\n        }");
                closure
            };
            let args = param_idents.join(", ");
            let is_single = kind == DelegateKind::Single;

            if return_info.is_some() || !output_args.is_empty() {
                let return_type = return_info
                    .as_ref()
                    .map_or_else(|| "()".to_string(), |info| info.rust_type.clone());
                let mut locals = used.clone();
                let handle_var = unique_ident("handle", &mut locals);
                // Reserve every argument before introducing locals, including `frame`.
                let frame = unique_ident("frame", &mut locals);
                let mutability =
                    if return_info.as_ref().is_some_and(|info| info.container.is_some()) {
                        "mut "
                    } else {
                        ""
                    };
                let _ = writeln!(
                    output,
                    "    pub fn {try_invoke}({signature}) -> rureal_core::ScriptResult<{return_type}> {{"
                );
                let _ = writeln!(output, "        let {handle_var} = {handle_fn}()?;");
                let dispatch = format!(
                    "{handle_var}.try_execute_checked(self.raw().id(), {signature_expr}, {values_expr}, {writer_closure})?"
                );
                let _ = writeln!(output, "        let {mutability}{frame} = {dispatch};");
                let mut assignments = Vec::new();
                for (name, index, read, slot) in output_args {
                    let staged = unique_ident("delegate_out", &mut locals);
                    let expression = read.expression_try(index, &frame, slot.as_deref());
                    let _ = writeln!(output, "        let {staged} = {expression};");
                    assignments.push((name, staged));
                }
                let result = if let Some(info) = return_info {
                    let result = unique_ident("delegate_result", &mut locals);
                    let expression = info.expression_try(&frame);
                    let _ = writeln!(output, "        let {result} = {expression};");
                    result
                } else {
                    "()".to_string()
                };
                for (name, staged) in assignments {
                    let _ = writeln!(output, "        *{name} = {staged};");
                }
                let _ = writeln!(output, "        Ok({result})");
                output.push_str("    }\n\n");

                let _ = writeln!(
                    output,
                    "    pub fn {invoke}({signature}) -> Option<{return_type}> {{"
                );
                let _ = writeln!(output, "        match self.{try_invoke}({args}) {{");
                output.push_str("            Ok(value) => Some(value),\n");
                output.push_str("            Err(error) => {\n");
                let _ = writeln!(
                    output,
                    "                rureal_core::log_warn(&format!(\"delegate {invoke_verb} {}::{} failed: {{}}\", error));",
                    class.path, def.name
                );
                output.push_str("                None\n            }\n        }\n    }\n\n");
            } else {
                let mut locals = used.clone();
                let handle_var = unique_ident("handle", &mut locals);
                let _ = writeln!(
                    output,
                    "    pub fn {try_invoke}({signature}) -> rureal_core::ScriptResult<()> {{"
                );
                let _ = writeln!(output, "        let {handle_var} = {handle_fn}()?;");
                if is_single {
                    let _ = writeln!(
                        output,
                        "        let _frame = {handle_var}.try_execute_checked(self.raw().id(), {signature_expr}, {values_expr}, {writer_closure})?;"
                    );
                    output.push_str("        Ok(())\n");
                } else {
                    let _ = writeln!(
                        output,
                        "        {handle_var}.try_broadcast_checked(self.raw().id(), {signature_expr}, {values_expr}, {writer_closure})"
                    );
                }
                output.push_str("    }\n\n");
                let _ = writeln!(output, "    pub fn {invoke}({signature}) -> bool {{");
                let _ = writeln!(output, "        match self.{try_invoke}({args}) {{");
                output.push_str("            Ok(()) => true,\n");
                output.push_str("            Err(error) => {\n");
                let _ = writeln!(
                    output,
                    "                rureal_core::log_warn(&format!(\"delegate {invoke_verb} {}::{} failed: {{}}\", error));",
                    class.path, def.name
                );
                output.push_str("                false\n            }\n        }\n    }\n\n");
            }
        }
    }
    output.push_str("}\n\n");
}

pub(crate) fn delegate_slot_expr(slot: Option<&str>) -> String {
    match slot {
        Some(slot) => format!("Some(rureal_core::script::delegate::SlotType::{slot})"),
        None => "None".into(),
    }
}

pub(crate) fn delegate_scalar_slot(ty: &TypeRef) -> Option<&'static str> {
    match ty {
        TypeRef::Int32 => Some("I32"),
        TypeRef::Float => Some("F32"),
        TypeRef::Double => Some("F64"),
        TypeRef::Bool => Some("Bool"),
        TypeRef::Uint8 => Some("U8"),
        TypeRef::String => Some("String"),
        _ => None,
    }
}

pub(crate) struct DelegateReturn {
    pub(crate) rust_type: String,
    pub(crate) read: String,
    pub(crate) slot: String,
    pub(crate) container: Option<String>,
}

impl DelegateReturn {
    pub(crate) fn expression_try(&self, frame: &str) -> String {
        if let Some(kinds) = &self.container {
            let read = &self.read;
            format!("{frame}.try_read_return_container({kinds}, |call| Some({read}))?")
        } else {
            let read = self.read.replacen("return_", "try_return_", 1);
            format!("{frame}.{read}()?")
        }
    }
}

pub(crate) fn delegate_return_info(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
) -> Result<DelegateReturn, String> {
    if is_frame_container(ty) {
        validate_delegate_container(ty, ctx, "return value")
            .map_err(|error| format!("{R_DELEGATE_RETURN}: {error}"))?;
        let kinds = frame_container_kinds(ty)?;
        return Ok(DelegateReturn {
            rust_type: frame_value_type(ty, ctx)?,
            read: match ty {
                TypeRef::Array(inner) => return_array_block(inner, ctx, "")?,
                TypeRef::Map(key, value) => return_map_block(key, value, ctx, "")?,
                TypeRef::Set(inner) => return_set_block(inner, ctx, "")?,
                _ => unreachable!(),
            },
            slot: format!("Container({kinds})"),
            container: Some(kinds),
        });
    }
    let (read, rust_type) = match ty {
        TypeRef::Int32 => ("return_i32", "i32"),
        TypeRef::Float => ("return_f32", "f32"),
        TypeRef::Double => ("return_f64", "f64"),
        TypeRef::Bool => ("return_bool", "bool"),
        TypeRef::Uint8 => ("return_u8", "u8"),
        TypeRef::String => ("return_string", "String"),
        _ => {
            return Err(format!("{R_DELEGATE_RETURN}: unsupported return type {}", type_label(ty)));
        }
    };
    let slot = delegate_scalar_slot(ty).expect("supported delegate scalar");
    Ok(DelegateReturn {
        rust_type: rust_type.into(),
        read: read.into(),
        slot: slot.into(),
        container: None,
    })
}

pub(crate) fn validate_delegate_container(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
    position: &str,
) -> Result<(), String> {
    validate_frame_type(ty, ctx, position, false)?;
    let leaf = |ty: &TypeRef, hashed: bool| {
        // validate_frame_type already requires detachable leaves; delegate hash
        // positions further require Rust and UE to agree without normalization.
        if !hashed
            || matches!(
                ty,
                TypeRef::Int8
                    | TypeRef::Int16
                    | TypeRef::Int32
                    | TypeRef::Int64
                    | TypeRef::Uint8
                    | TypeRef::Uint16
                    | TypeRef::Uint64
            )
        {
            Ok(())
        } else {
            Err(format!(
                "{R_CONTAINER_ELEMENT}: {position}: unsupported delegate container element {}",
                type_label(ty)
            ))
        }
    };
    match ty {
        TypeRef::Array(inner) => leaf(inner, false),
        TypeRef::Map(key, value) => {
            leaf(key, true)?;
            leaf(value, false)
        }
        TypeRef::Set(inner) => leaf(inner, true),
        _ => unreachable!(),
    }
}

pub(crate) fn frame_container_kinds(ty: &TypeRef) -> Result<String, String> {
    let (kind, first, second) = match ty {
        TypeRef::Array(inner) => ("ARRAY", kind_expr(inner)?, "0".to_owned()),
        TypeRef::Set(inner) => ("SET", kind_expr(inner)?, "0".to_owned()),
        TypeRef::Map(key, value) => ("MAP", kind_expr(key)?, kind_expr(value)?),
        _ => unreachable!("validated frame container"),
    };
    Ok(format!("(rureal_core::rureal_sys::SCRIPT_TYPE_{kind}, {first}, {second})"))
}

#[derive(Clone)]
pub(crate) enum DelegateOutput {
    I32,
    F32,
    F64,
    Bool,
    U8,
    String,
    Object(Option<String>),
    Class(Option<String>),
    Interface(Option<String>),
    Container {
        kinds: String,
        block: String,
    },
}

impl DelegateOutput {
    pub(crate) fn expression_try(&self, index: usize, frame: &str, slot: Option<&str>) -> String {
        let reference = || {
            let slot = slot.expect("reference output has a declared slot");
            format!(
                "{frame}.try_out_reference({index} as i32, rureal_core::script::delegate::SlotType::{slot})?"
            )
        };
        match self {
            Self::I32 => format!("{frame}.try_out_i32({index} as i32)?"),
            Self::F32 => format!("{frame}.try_out_f32({index} as i32)?"),
            Self::F64 => format!("{frame}.try_out_f64({index} as i32)?"),
            Self::Bool => format!("{frame}.try_out_bool({index} as i32)?"),
            Self::U8 => format!("{frame}.try_out_u8({index} as i32)?"),
            Self::String => format!("{frame}.try_out_string({index} as i32)?"),
            Self::Object(Some(rust)) | Self::Interface(Some(rust)) => {
                format!("{rust}::from_object({})", reference())
            }
            Self::Object(None) => reference(),
            Self::Class(Some(rust)) => {
                format!("rureal_core::SubclassOf::<{rust}>::from_id({}.id())", reference())
            }
            Self::Class(None) => {
                format!("rureal_core::SubclassOf::from_id({}.id())", reference())
            }
            Self::Interface(None) => {
                format!("rureal_core::UInterface::from_id({}.id())", reference())
            }
            Self::Container {
                kinds,
                block,
            } => format!(
                "{frame}.try_read_out_container({index} as i32, {kinds}, |call| Some({block}))?"
            ),
        }
    }
}

pub(crate) struct DelegateParam<'a> {
    index: usize,
    param: &'a ParamDef,
    rust_type: String,
    slot: Option<String>,
    variant: Option<&'static str>,
    path: Option<&'a str>,
    is_class: bool,
    is_interface: bool,
    output: Option<DelegateOutput>,
    container_writer: Option<String>,
}

pub(crate) fn delegate_params<'a>(
    def: &'a PropertyDef,
    ctx: &TypeContext<'_>,
) -> Result<Vec<DelegateParam<'a>>, String> {
    let signature = def
        .delegate_signature
        .as_ref()
        .ok_or_else(|| format!("{R_DELEGATE_SIGNATURE}: missing reflected delegateSignature"))?;
    signature
        .params
        .iter()
        .enumerate()
        .map(|(index, param)| {
            if is_frame_container(&param.ty) {
                validate_delegate_container(&param.ty, ctx, &format!("parameter {:?}", param.name))
                    .map_err(|error| format!("{R_DELEGATE_PARAM_TYPE}: {error}"))?;
                let kinds = frame_container_kinds(&param.ty)?;
                return Ok(DelegateParam {
                    index,
                    param,
                    rust_type: param_type(&param.ty, param.direction, ctx)?,
                    slot: Some(format!("Container({kinds})")),
                    variant: None,
                    path: None,
                    is_class: false,
                    is_interface: false,
                    output: if param.direction.reads_output() {
                        Some(DelegateOutput::Container {
                            kinds,
                            block: container_read_block(&param.ty, index, ctx)?,
                        })
                    } else {
                        None
                    },
                    container_writer: if param.direction != ParamDirection::Out {
                        Some(container_write_block(&param.ty, index, "delegate_input", ctx)?)
                    } else {
                        None
                    },
                });
            }
            let (rust_type, variant, path, is_class, output) =
                match (&param.ty, param.direction) {
                    (TypeRef::Int32, _)
                    | (TypeRef::Float, _)
                    | (TypeRef::Double, _)
                    | (TypeRef::Bool, _)
                    | (TypeRef::Uint8, _)
                    | (TypeRef::String, _) => {
                        let (variant, output) = match &param.ty {
                            TypeRef::Int32 => ("I32", DelegateOutput::I32),
                            TypeRef::Float => ("F32", DelegateOutput::F32),
                            TypeRef::Double => ("F64", DelegateOutput::F64),
                            TypeRef::Bool => ("Bool", DelegateOutput::Bool),
                            TypeRef::Uint8 => ("U8", DelegateOutput::U8),
                            TypeRef::String => ("Str", DelegateOutput::String),
                            _ => unreachable!(),
                        };
                        (
                            param_type(&param.ty, param.direction, ctx)?,
                            (param.direction != ParamDirection::Out).then_some(variant),
                            None,
                            false,
                            param.direction.reads_output().then_some(output),
                        )
                    }
                    (TypeRef::Object(name), direction) => {
                        let path = name.path.as_deref().ok_or_else(|| {
                            format!(
                                "{R_DELEGATE_PARAM_TYPE}: object parameter '{}' requires a full reflection path",
                                param.name
                            )
                        })?;
                        let rust = ctx.class_rust(name);
                        let base = rust.clone().unwrap_or_else(|| "ObjectPtr".to_string());
                        match direction {
                            ParamDirection::In | ParamDirection::ConstRef => {
                                (base, None, Some(path), false, None)
                            }
                            ParamDirection::Out => (
                                format!("&mut {base}"),
                                None,
                                Some(path),
                                false,
                                Some(DelegateOutput::Object(rust)),
                            ),
                            ParamDirection::InOut => (
                                format!("&mut {base}"),
                                None,
                                Some(path),
                                false,
                                Some(DelegateOutput::Object(rust)),
                            ),
                        }
                    }
                    (TypeRef::Class(name), direction) => {
                        let path = name.path.as_deref().ok_or_else(|| {
                            format!(
                                "{R_DELEGATE_PARAM_TYPE}: class parameter '{}' requires a full reflection path",
                                param.name
                            )
                        })?;
                        let rust = ctx.class_rust(name);
                        let base = rust.clone().map_or_else(
                            || "rureal_core::SubclassOf".to_string(),
                            |rust| format!("rureal_core::SubclassOf<{rust}>"),
                        );
                        match direction {
                            ParamDirection::In | ParamDirection::ConstRef => {
                                (base, None, Some(path), true, None)
                            }
                            ParamDirection::Out | ParamDirection::InOut => (
                                format!("&mut {base}"),
                                None,
                                Some(path),
                                true,
                                Some(DelegateOutput::Class(rust)),
                            ),
                        }
                    }
                    (TypeRef::Interface(name), direction) => {
                        let path = name.path.as_deref().ok_or_else(|| {
                            format!(
                                "{R_DELEGATE_PARAM_TYPE}: interface parameter '{}' requires a full reflection path",
                                param.name
                            )
                        })?;
                        let rust = ctx.class_rust(name);
                        let base = rust
                            .clone()
                            .unwrap_or_else(|| "rureal_core::UInterface".to_string());
                        match direction {
                            ParamDirection::In | ParamDirection::ConstRef => {
                                (base, None, Some(path), false, None)
                            }
                            ParamDirection::Out | ParamDirection::InOut => (
                                format!("&mut {base}"),
                                None,
                                Some(path),
                                false,
                                Some(DelegateOutput::Interface(rust)),
                            ),
                        }
                    }
                    (ty, _) => {
                        return Err(format!(
                            "{R_DELEGATE_PARAM_TYPE}: parameter '{}' has unsupported type {}",
                            param.name,
                            type_label(ty)
                        ));
                    }
                };
            Ok(DelegateParam {
                index,
                param,
                rust_type,
                slot: if let Some(path) = path {
                    let kind = match &param.ty {
                        TypeRef::Object(_) => "Object",
                        TypeRef::Class(_) => "Class",
                        TypeRef::Interface(_) => "Interface",
                        _ => unreachable!("only delegate reference parameters carry a path"),
                    };
                    Some(format!("{kind}({path:?})"))
                } else {
                    delegate_scalar_slot(&param.ty).map(str::to_string)
                },
                variant,
                path,
                is_class,
                is_interface: matches!(&param.ty, TypeRef::Interface(_)),
                output,
                container_writer: None,
            })
        })
        .collect()
}

pub(crate) fn render_layout_function(
    output: &mut String,
    class: &ClassDef,
    function: &FunctionDef,
    layout_name: &str,
) -> Result<(), String> {
    let names = function
        .params
        .iter()
        .map(|param| format!("{:?}", param.name))
        .collect::<Vec<_>>()
        .join(", ");
    let directions = function
        .params
        .iter()
        .map(|param| direction_code(param.direction).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        output,
        "fn {layout_name}() -> rureal_core::ScriptResult<rureal_core::engine::FunctionLayout> {{"
    );
    let _ = writeln!(
        output,
        "    let handle = rureal_core::handle::FunctionHandle::resolve({:?}, {:?})?;",
        class.path, function.name
    );
    let _ = writeln!(output, "    handle.layout_with_directions(&[{names}], &[{directions}])");
    output.push_str("}\n\n");
    Ok(())
}

pub(crate) fn direction_code(direction: ParamDirection) -> u8 {
    match direction {
        ParamDirection::In => rureal_sys::PARAM_DIRECTION_IN,
        ParamDirection::Out => rureal_sys::PARAM_DIRECTION_OUT,
        ParamDirection::InOut => rureal_sys::PARAM_DIRECTION_INOUT,
        ParamDirection::ConstRef => rureal_sys::PARAM_DIRECTION_CONST_REF,
    }
}

// Only top-level struct types use raw copies. Frame validation rejects nested structs.
pub(crate) fn render_struct_call_safety(
    output: &mut String,
    function: &FunctionDef,
    ctx: &TypeContext<'_>,
) -> Result<&'static str, String> {
    let mut slots = function
        .params
        .iter()
        .filter_map(|param| match &param.ty {
            TypeRef::Struct(name) => Some((param.name.as_str(), name, Some(param.direction))),
            _ => None,
        })
        .chain(function.output.iter().filter_map(|ty| match ty {
            TypeRef::Struct(name) => Some(("return value", name, None)),
            _ => None,
        }))
        .peekable();
    if slots.peek().is_none() {
        return Ok("");
    }

    output.push_str(concat!(
        "    ///\n",
        "    /// # Safety\n",
        "    /// Each Rust mirror below must match the live reflected struct's byte layout,\n",
        "    /// including field offsets and representations. Slot path/size checks, `Copy`,\n",
        "    /// and `assert_layouts` do not establish this contract.\n",
        "    ///\n",
    ));
    let mut reads = false;
    let mut writes = false;
    for (slot, name, direction) in slots {
        let rust = ctx.struct_rust(name)?;
        let path = struct_engine_path(ctx, name)?;
        let _ = writeln!(output, "    /// - `{slot}`: `{rust}` ↔ `{path}`.");
        reads |= direction.is_none_or(ParamDirection::reads_output);
        writes |= direction.is_some_and(|direction| direction != ParamDirection::Out);
    }
    if writes {
        output.push_str(concat!(
            "    ///\n",
            "    /// Struct inputs must not overlap their slots and must contain valid, initialized\n",
            "    /// bytes wherever the host may read them. The slots must allow bytewise\n",
            "    /// replacement without violating host invariants or ownership.\n",
        ));
    }
    if reads {
        output.push_str(concat!(
            "    ///\n",
            "    /// Struct outputs must contain initialized bytes wherever Rust requires them,\n",
            "    /// forming valid values that can be copied out without borrowing or taking\n",
            "    /// ownership of host state.\n",
        ));
    }
    Ok("unsafe ")
}

// Renders one function and its checked companion; method names and context are
// independent inputs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_function(
    output: &mut String,
    class: &ClassDef,
    function: &FunctionDef,
    method: &str,
    try_method: &str,
    layout_name: &str,
    plan_name: &str,
    ctx: &TypeContext<'_>,
    method_names: &mut BTreeSet<String>,
) -> Result<(), String> {
    let entry = function_entry(function)?;
    let typed_adapter = typed_thunk::source(function).is_some();
    let mut params = Vec::new();
    if entry.takes_self() {
        params.push("&self".to_string());
    }
    let mut used = BTreeSet::from([
        String::from("layout"),
        String::from("call"),
        String::from("ok"),
        String::from("plan"),
        String::from("frame"),
    ]);
    let param_names: Vec<_> = function
        .params
        .iter()
        .map(|param| {
            let name = snake_case(param.metadata_name().unwrap_or(&param.name));
            unique_ident(&name, &mut used)
        })
        .collect();
    for (param, name) in function.params.iter().zip(&param_names) {
        params.push(format!("{name}: {}", param_type(&param.ty, param.direction, ctx)?));
    }

    let output_type = match &function.output {
        Some(ty) => return_type(ty, ctx)?,
        None => "()".to_string(),
    };
    let option_type = format!("Option<{output_type}>");
    let result_type = format!("rureal_core::ScriptResult<{output_type}>");

    // Typed fallible entry point.
    let safety = render_struct_call_safety(output, function, ctx)?;
    let _ =
        writeln!(output, "    /// 调用 `{}::{}()` 的类型化可失败入口。", class.name, function.name);
    entry.render_dispatch_doc(output);
    if typed_adapter {
        output.push_str(
            "    /// 具体类型适配器；只调用本库的静态原生入口，不解析通配节点的占位帧。\n",
        );
    }
    for param in &function.params {
        if let Some(default) = &param.default {
            let name = format!("{:?}", param.name);
            let _ = writeln!(output, "    /// UHT default for {name}: {}.", default_label(default));
        }
    }
    let _ = writeln!(
        output,
        "    pub {safety}fn {try_method}({}) -> {result_type} {{",
        params.join(", ")
    );
    let _ = writeln!(output, "        let plan = &__rureal_typed_call_plans::{plan_name};");
    output.push_str("        plan.validate()?;\n");
    let _ = writeln!(output, "        let layout = {layout_name}()?;");
    output.push_str(
        "        let mut frame = rureal_core::script::types::TypedCallFrame::begin(&layout, plan)?;\n",
    );

    for (index, (param, name)) in function.params.iter().zip(&param_names).enumerate() {
        if param.direction == ParamDirection::Out {
            continue;
        }
        let value_expr = if is_textual(&param.ty) {
            match param.direction {
                ParamDirection::In | ParamDirection::ConstRef => name.clone(),
                ParamDirection::InOut => format!("{name}.as_str()"),
                ParamDirection::Out => unreachable!(),
            }
        } else {
            match param.direction {
                ParamDirection::In => format!("&{name}"),
                ParamDirection::ConstRef => name.clone(),
                ParamDirection::InOut => format!("&*{name}"),
                ParamDirection::Out => unreachable!(),
            }
        };
        if is_textual(&param.ty) {
            let _ = writeln!(output, "        frame.write_str_arg({index}, {value_expr})?;");
        } else {
            let _ = writeln!(output, "        frame.write_arg({index}, {value_expr})?;");
        }
    }

    match entry {
        Entry::Static => output.push_str("        frame.invoke_static()?;\n"),
        Entry::Instance => output.push_str("        frame.invoke_instance(self.raw())?;\n"),
        Entry::Event => output.push_str("        frame.invoke_event(self.raw())?;\n"),
        Entry::Rpc => output.push_str("        frame.invoke_rpc(self.raw())?;\n"),
    }
    if !matches!(entry, Entry::Rpc) {
        output.push_str("        frame.ensure_return_readable()?;\n");
    }

    let mut staged_outputs = Vec::new();
    for (index, (param, name)) in function.params.iter().zip(&param_names).enumerate() {
        if !param.direction.reads_output() {
            continue;
        }
        let staged = unique_ident(&format!("{name}_out"), &mut used);
        let rust_type = frame_value_type(&param.ty, ctx)?;
        let _ = writeln!(output, "        let {staged}: {rust_type} = frame.read_out({index})?;");
        staged_outputs.push((name.clone(), staged));
    }
    let return_name = if let Some(ty) = &function.output {
        let name = unique_ident("call_result", &mut used);
        let rust_type = return_type(ty, ctx)?;
        let _ = writeln!(output, "        let {name}: {rust_type} = frame.read_return()?;");
        Some(name)
    } else {
        None
    };
    for (name, staged) in staged_outputs {
        let _ = writeln!(output, "        *{name} = {staged};");
    }
    if let Some(return_name) = return_name {
        let _ = writeln!(output, "        Ok({return_name})");
    } else {
        output.push_str("        Ok(())\n");
    }
    output.push_str("    }\n\n");

    // Compatibility Option wrapper over the typed fallible path.
    let safety = render_struct_call_safety(output, function, ctx)?;
    output.push_str("    /// 兼容包装器：调用类型化可失败入口，失败记录警告并返回 `None`。\n");
    entry.render_dispatch_doc(output);
    if typed_adapter {
        output.push_str(
            "    /// 具体类型适配器；只调用本库的静态原生入口，不解析通配节点的占位帧。\n",
        );
    }
    let _ =
        writeln!(output, "    pub {safety}fn {method}({}) -> {option_type} {{", params.join(", "));
    let arguments = param_names.join(", ");
    let receiver = if entry.takes_self() {
        format!("self.{try_method}({arguments})")
    } else {
        format!("Self::{try_method}({arguments})")
    };
    let call = if safety.is_empty() {
        receiver
    } else {
        format!("unsafe {{ {receiver} }}")
    };
    let _ = writeln!(output, "        match {call} {{");
    output.push_str("            Ok(value) => Some(value),\n");
    output.push_str("            Err(error) => {\n");
    let _ = writeln!(
        output,
        "                rureal_core::log_warn(&format!(\"call {}::{} failed: {{}}\", error));",
        class.path, function.name
    );
    output.push_str("                None\n            }\n        }\n    }\n\n");

    render_default_wrapper(
        output,
        class,
        function,
        method,
        try_method,
        entry,
        &param_names,
        ctx,
        method_names,
    )?;

    Ok(())
}

// Emits the generated default-argument wrapper beside the primary function.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_default_wrapper(
    output: &mut String,
    class: &ClassDef,
    function: &FunctionDef,
    method: &str,
    try_method: &str,
    entry: Entry,
    param_names: &[String],
    ctx: &TypeContext<'_>,
    method_names: &mut BTreeSet<String>,
) -> Result<(), String> {
    // Only omit a trailing run of inputs we can render faithfully. An earlier
    // opaque default (or a required parameter) stays explicit in this helper.
    let mut defaults = Vec::new();
    for param in function.params.iter().rev() {
        if param.direction.reads_output() {
            break;
        }
        let Some(default) = param.default.as_ref() else {
            break;
        };
        // UE 的元数据键不区分大小写；不能按 JSON 键的字典序任选一个默认值。
        if let DefaultValue::Cpp(text) = default {
            let key = format!("CPP_Default_{}", param.name);
            if function
                .metadata
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case(&key) && value != text)
            {
                break;
            }
        }
        let Some(expression) = default_expr(&param.ty, default, ctx) else {
            break;
        };
        if param.direction == ParamDirection::ConstRef && !is_textual(&param.ty) {
            defaults.push(format!("&{expression}"));
        } else {
            defaults.push(expression);
        }
    }
    if defaults.is_empty() {
        return Ok(());
    }
    let first = function.params.len() - defaults.len();
    defaults.reverse();

    let stem = method.trim_start_matches("r#");
    let wrapper = unique_ident(&format!("{stem}_with_defaults"), method_names);
    let try_wrapper =
        unique_ident(&format!("try_{}", wrapper.trim_start_matches("r#")), method_names);

    let mut params = Vec::new();
    if entry.takes_self() {
        params.push("&self".to_string());
    }
    for (param, name) in function.params[..first].iter().zip(&param_names[..first]) {
        params.push(format!("{name}: {}", param_type(&param.ty, param.direction, ctx)?));
    }

    let output_type = match &function.output {
        Some(ty) => return_type(ty, ctx)?,
        None => "()".to_string(),
    };
    let result_type = format!("rureal_core::ScriptResult<{output_type}>");
    let option_type = format!("Option<{output_type}>");

    let mut arguments: Vec<_> = param_names[..first].to_vec();
    arguments.extend(defaults);
    let arguments = arguments.join(", ");

    // Fallible default wrapper.
    let safety = render_struct_call_safety(output, function, ctx)?;
    let _ =
        writeln!(output, "    /// 使用 UHT 默认值调用 `{}()` 的类型化可失败入口。", function.name);
    entry.render_dispatch_doc(output);
    let _ = writeln!(
        output,
        "    pub {safety}fn {try_wrapper}({}) -> {result_type} {{",
        params.join(", ")
    );
    let receiver = if entry.takes_self() {
        format!("self.{try_method}")
    } else {
        format!("Self::{try_method}")
    };
    if safety.is_empty() {
        let _ = writeln!(output, "        {receiver}({arguments})");
    } else {
        output.push_str(
            "        // SAFETY: This wrapper has the same struct-copy contract as the callee.\n",
        );
        let _ = writeln!(output, "        unsafe {{ {receiver}({arguments}) }}");
    }
    output.push_str("    }\n\n");

    // Compatibility Option default wrapper.
    let safety = render_struct_call_safety(output, function, ctx)?;
    let _ = writeln!(output, "    /// 使用 UHT 默认值调用 `{}()`。", function.name);
    entry.render_dispatch_doc(output);
    let _ =
        writeln!(output, "    pub {safety}fn {wrapper}({}) -> {option_type} {{", params.join(", "));
    let wrapper_receiver = if entry.takes_self() {
        format!("self.{try_wrapper}")
    } else {
        format!("Self::{try_wrapper}")
    };
    let explicit = param_names[..first].join(", ");
    let call = if safety.is_empty() {
        format!("{wrapper_receiver}({explicit})")
    } else {
        format!("unsafe {{ {wrapper_receiver}({explicit}) }}")
    };
    let _ = writeln!(output, "        match {call} {{");
    output.push_str("            Ok(value) => Some(value),\n");
    output.push_str("            Err(error) => {\n");
    let _ = writeln!(
        output,
        "                rureal_core::log_warn(&format!(\"call {}::{} failed: {{}}\", error));",
        class.path, function.name
    );
    output.push_str("                None\n            }\n        }\n    }\n\n");
    Ok(())
}

pub(crate) fn default_label(value: &DefaultValue) -> String {
    match value {
        DefaultValue::Null => "null".to_string(),
        DefaultValue::Bool(value) => value.to_string(),
        DefaultValue::Integer(value) => value.to_string(),
        DefaultValue::Unsigned(value) => value.to_string(),
        DefaultValue::Float(value) => value.to_string(),
        DefaultValue::String(value) => format!("{value:?}"),
        DefaultValue::Cpp(value) => format!("CPP_Default {value:?}"),
    }
}

/// 比较已解析的十进制字面量与其回写值，忽略补零和科学计数法的差异。
pub(crate) fn decimal_key(text: &str) -> Option<(String, i64)> {
    let magnitude = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match magnitude.split_once(['e', 'E']) {
        Some((digits, exp)) => (digits, exp.parse::<i32>().ok()?),
        None => (magnitude, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some((String::new(), 0));
    }
    let point = i64::from(exponent) + i64::try_from(digits.len()).ok()?
        - i64::try_from(fraction.len()).ok()?;
    Some((digits.trim_end_matches('0').to_owned(), point))
}

pub(crate) fn default_expr(
    ty: &TypeRef,
    value: &DefaultValue,
    ctx: &TypeContext<'_>,
) -> Option<String> {
    if let DefaultValue::Cpp(text) = value {
        // Only interpret plain scalar spellings. Arbitrary C++ expressions,
        // import text and localized defaults must stay explicit.
        let text = text.trim();
        let magnitude = text.strip_prefix(['+', '-']).unwrap_or(text);
        // A digit-only token such as 010 can be octal C++ or padded decimal
        // import text, even when the destination is a floating-point parameter.
        if magnitude.len() > 1
            && magnitude.starts_with('0')
            && magnitude.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        // Route an integral spelling through the integer path so the float
        // conversion below reuses its exactness guard. Parsing it directly as
        // `f64` silently rounded tokens such as `16777217` when the destination
        // was `f32`; an integral token the destination cannot represent exactly
        // must stay an explicit parameter instead of becoming a rounded
        // convenience entry. Signed zero keeps its sign bit.
        let integral = !magnitude.is_empty()
            && magnitude.bytes().all(|byte| byte.is_ascii_digit())
            && !(magnitude == "0" && text.starts_with('-'));
        let scalar = match ty {
            TypeRef::Bool if text.eq_ignore_ascii_case("true") => DefaultValue::Bool(true),
            TypeRef::Bool if text.eq_ignore_ascii_case("false") => DefaultValue::Bool(false),
            TypeRef::Float | TypeRef::Double if integral => {
                if let Ok(value) = text.parse::<i64>() {
                    DefaultValue::Integer(value)
                } else {
                    DefaultValue::Unsigned(text.parse().ok()?)
                }
            }
            TypeRef::Float | TypeRef::Double => {
                let number = text.parse::<f64>().ok()?;
                // 在丢弃原文前识别下溢及带小数点或指数的舍入，例如 9007199254740993.0。
                if !number.is_finite() || decimal_key(text)? != decimal_key(&number.to_string())? {
                    return None;
                }
                DefaultValue::Float(number)
            }
            TypeRef::Int8
            | TypeRef::Int16
            | TypeRef::Int32
            | TypeRef::Int64
            | TypeRef::Uint8
            | TypeRef::Uint16
            | TypeRef::Uint32
            | TypeRef::Uint64 => {
                if let Ok(value) = text.parse::<i64>() {
                    DefaultValue::Integer(value)
                } else {
                    DefaultValue::Unsigned(text.parse().ok()?)
                }
            }
            // UHT emits an enum default as either the bare value name or its
            // numeric value; the qualified identity is resolved below.
            TypeRef::Enum(_) => {
                if let Ok(value) = text.parse::<i64>() {
                    DefaultValue::Integer(value)
                } else if let Ok(value) = text.parse::<u64>() {
                    DefaultValue::Unsigned(value)
                } else {
                    DefaultValue::String(text.to_string())
                }
            }
            _ => return None,
        };
        return default_expr(ty, &scalar, ctx);
    }
    let integer = || match value {
        DefaultValue::Integer(value) => Some(i128::from(*value)),
        DefaultValue::Unsigned(value) => Some(i128::from(*value)),
        _ => None,
    };

    Some(match ty {
        TypeRef::Double => {
            let number = match value {
                DefaultValue::Integer(value) => *value as f64,
                DefaultValue::Unsigned(value) => *value as f64,
                DefaultValue::Float(value) => *value,
                _ => return None,
            };
            if !number.is_finite() || integer().is_some_and(|exact| number as i128 != exact) {
                return None;
            }
            format!("{number:?}_f64")
        }
        TypeRef::Float => {
            let number = match value {
                DefaultValue::Integer(value) => *value as f32,
                DefaultValue::Unsigned(value) => *value as f32,
                DefaultValue::Float(value) => *value as f32,
                _ => return None,
            };
            if !number.is_finite() || integer().is_some_and(|exact| number as i128 != exact) {
                return None;
            }
            // 保留能精确窄化或按同一十进制默认值往返的数（例如 0.1）。
            if let DefaultValue::Float(original) = value
                && f64::from(number) != *original
                && number.to_string() != original.to_string()
            {
                return None;
            }
            format!("{number:?}_f32")
        }
        TypeRef::Bool => match value {
            DefaultValue::Bool(flag) => flag.to_string(),
            _ => return None,
        },
        TypeRef::Uint8 => format!("{}_u8", u8::try_from(integer()?).ok()?),
        TypeRef::Int8 => format!("{}_i8", i8::try_from(integer()?).ok()?),
        TypeRef::Int16 => format!("{}_i16", i16::try_from(integer()?).ok()?),
        TypeRef::Uint16 => format!("{}_u16", u16::try_from(integer()?).ok()?),
        TypeRef::Int32 => format!("{}_i32", i32::try_from(integer()?).ok()?),
        TypeRef::Uint32 => format!("{}_u32", u32::try_from(integer()?).ok()?),
        TypeRef::Int64 => format!("{}_i64", i64::try_from(integer()?).ok()?),
        TypeRef::Uint64 => format!("{}_u64", u64::try_from(integer()?).ok()?),
        TypeRef::String | TypeRef::Name | TypeRef::Utf8String => match value {
            DefaultValue::String(text) if !text.contains('\0') => format!("{text:?}"),
            _ => return None,
        },
        TypeRef::SoftObject(_) => match value {
            DefaultValue::String(text) if !text.contains('\0') => {
                format!("rureal_core::SoftObjectPtr::new({text:?})")
            }
            DefaultValue::Null => "rureal_core::SoftObjectPtr::new(\"\")".to_string(),
            _ => return None,
        },
        TypeRef::SoftClass(_) => match value {
            DefaultValue::String(text) if !text.contains('\0') => {
                format!("rureal_core::SoftClassPtr::new({text:?})")
            }
            DefaultValue::Null => "rureal_core::SoftClassPtr::new(\"\")".to_string(),
            _ => return None,
        },
        TypeRef::Enum(name) => {
            let rust = ctx.enum_rust(name).ok()?;
            let def = ctx.enum_def(name)?;
            let repr = def.underlying.rust_repr();
            let (minimum, maximum) = def.underlying.range();
            let constants: Vec<String> = {
                let mut used = BTreeSet::new();
                def.variants.iter().map(|variant| unique_ident(&variant.name, &mut used)).collect()
            };
            match value {
                DefaultValue::Integer(_) | DefaultValue::Unsigned(_) => {
                    let value = integer()?;
                    if !(minimum..=maximum).contains(&value) {
                        return None;
                    }
                    format!("{rust}::from_raw({value}_{repr})")
                }
                DefaultValue::String(text) => {
                    let index = enum_variant_index(def, text)?;
                    format!("{rust}::{}", constants[index])
                }
                _ => return None,
            }
        }
        TypeRef::Class(_) => match value {
            DefaultValue::Null => "rureal_core::SubclassOf::none()".to_string(),
            _ => return None,
        },
        TypeRef::Object(name) | TypeRef::Interface(name) => match value {
            DefaultValue::Null => match ctx.class_rust(name) {
                Some(rust) => format!("{rust}::from_object(ObjectPtr::null())"),
                None => "ObjectPtr::null()".to_string(),
            },
            _ => return None,
        },
        TypeRef::Optional(_) => match value {
            DefaultValue::Null => "None".to_string(),
            _ => return None,
        },
        _ => return None,
    })
}

/// Resolve a default value name against an exported enum.
///
/// UHT derives `CPP_Default_*` from the bare value name (`Highest`) while the
/// reflection export keeps the full identity (`ACLVisualFidelity::Highest`).
/// Accept either spelling, but only when it selects exactly one variant so an
/// ambiguous default stays explicit.
pub(crate) fn enum_variant_index(def: &EnumDef, text: &str) -> Option<usize> {
    let text = text.trim();
    let qualified = text.contains("::");
    let mut matches = def.variants.iter().enumerate().filter(|(_, variant)| {
        variant.name.eq_ignore_ascii_case(text)
            || (!qualified && enum_value_short_name(&variant.name).eq_ignore_ascii_case(text))
    });
    let (index, _) = matches.next()?;
    matches.next().is_none().then_some(index)
}

pub(crate) fn enum_value_short_name(name: &str) -> &str {
    name.rsplit_once("::").map_or(name, |(_, value)| value)
}

pub(crate) fn is_frame_container(ty: &TypeRef) -> bool {
    matches!(ty, TypeRef::Array(_) | TypeRef::Set(_) | TypeRef::Map(_, _))
}

pub(crate) fn is_textual(ty: &TypeRef) -> bool {
    matches!(ty, TypeRef::String | TypeRef::Name | TypeRef::Text | TypeRef::Utf8String)
}

pub(crate) fn is_soft(ty: &TypeRef) -> bool {
    matches!(ty, TypeRef::SoftObject(_) | TypeRef::SoftClass(_))
}

pub(crate) fn kind_expr(ty: &TypeRef) -> Result<String, String> {
    if let TypeRef::Unsupported(kind) = ty {
        return Err(format!("{R_UNSUPPORTED_TYPE}: schema kind '{kind}'"));
    }
    let kind = ty.kind().expect("known reflection type");
    if !kind.has_generated_element_tag() {
        return Err(format!("{R_CONTAINER_ELEMENT}: not an element kind"));
    }
    Ok(format!("rureal_core::rureal_sys::{}", kind.wire_constant()))
}

pub(crate) fn number_value(ty: &TypeRef, expr: &str) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Double => expr.to_string(),
        TypeRef::Float => format!("{expr} as f32"),
        _ => return Err("not a floating element".to_string()),
    })
}

/// 将精确整数载荷转换为目标 Rust 类型。
pub(crate) fn integer_value(ty: &TypeRef, expr: &str) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Bool => format!("{expr} != 0"),
        TypeRef::Uint8 => format!("{expr} as u8"),
        TypeRef::Int32 => format!("{expr} as i32"),
        TypeRef::Uint32 => format!("{expr} as u32"),
        TypeRef::Int64 => format!("{expr} as i64"),
        TypeRef::Uint64 => expr.to_string(),
        TypeRef::Int16 => format!("{expr} as i16"),
        TypeRef::Uint16 => format!("{expr} as u16"),
        TypeRef::Int8 => format!("{expr} as i8"),
        _ => return Err("not an integer element".to_string()),
    })
}

/// 将目标 Rust 类型转换为精确整数载荷。
pub(crate) fn bits_value(ty: &TypeRef, expr: &str) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Bool => format!("u64::from(*{expr})"),
        TypeRef::Uint8 | TypeRef::Uint16 | TypeRef::Uint32 => format!("u64::from(*{expr})"),
        TypeRef::Uint64 => format!("*{expr}"),
        TypeRef::Int32 | TypeRef::Int16 | TypeRef::Int8 => format!("*{expr} as i64 as u64"),
        TypeRef::Int64 => format!("*{expr} as u64"),
        TypeRef::Enum(_) => format!("(*{expr}).raw() as i64 as u64"),
        _ => return Err("not an integer element".to_string()),
    })
}

pub(crate) fn write_value(ty: &TypeRef, value: &str) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Double => format!("*{value} as f64"),
        TypeRef::Float => format!("*{value} as f64"),
        TypeRef::Int32
        | TypeRef::Uint32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8 => format!("*{value} as f64"),
        TypeRef::Uint8 => format!("f64::from(*{value})"),
        TypeRef::Bool => format!("if *{value} {{ 1.0 }} else {{ 0.0 }}"),
        _ => return Err("not a floating element".to_string()),
    })
}

pub(crate) fn enum_rust_and_repr(
    ty: &TypeRef,
    ctx: &TypeContext<'_>,
) -> Result<(String, &'static str), String> {
    let TypeRef::Enum(name) = ty else {
        return Err("not an enum".to_string());
    };
    let rust = ctx.enum_rust(name)?;
    let def = ctx.enum_def(name).ok_or_else(|| {
        format!("{R_MISSING_ENUM}: '{}' is referenced but not exported", name.name)
    })?;
    Ok((rust, def.underlying.rust_repr()))
}

pub(crate) fn enum_from_bits(
    ty: &TypeRef,
    bits: &str,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    let (rust, repr) = enum_rust_and_repr(ty, ctx)?;
    Ok(format!("{rust}::from_raw({bits} as {repr})"))
}

pub(crate) fn union_rust_name(ty: &TypeRef, ctx: &TypeContext<'_>) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Object(name) | TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(rust) => rust.to_string(),
            None => "ObjectPtr".to_string(),
        },
        TypeRef::Class(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::SubclassOf<{rust}>"),
            None => "rureal_core::SubclassOf".to_string(),
        },
        TypeRef::SoftObject(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::SoftObjectPtr<{rust}>"),
            None => "rureal_core::SoftObjectPtr".to_string(),
        },
        TypeRef::SoftClass(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::SoftClassPtr<{rust}>"),
            None => "rureal_core::SoftClassPtr".to_string(),
        },
        TypeRef::WeakObject(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::WeakObjectPtr<{rust}>"),
            None => "rureal_core::WeakObjectPtr".to_string(),
        },
        TypeRef::LazyObject(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::LazyObjectPtr<{rust}>"),
            None => "rureal_core::LazyObjectPtr".to_string(),
        },
        _ => return Err("not an object-like type".to_string()),
    })
}

/// 函数调用帧中的值类型。
pub(crate) fn frame_value_type(ty: &TypeRef, ctx: &TypeContext<'_>) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Double => "f64".to_string(),
        TypeRef::Float => "f32".to_string(),
        TypeRef::Bool => "bool".to_string(),
        TypeRef::Uint8 => "u8".to_string(),
        TypeRef::Int32 => "i32".to_string(),
        TypeRef::Uint32 => "u32".to_string(),
        TypeRef::Int64 => "i64".to_string(),
        TypeRef::Uint64 => "u64".to_string(),
        TypeRef::Int16 => "i16".to_string(),
        TypeRef::Uint16 => "u16".to_string(),
        TypeRef::Int8 => "i8".to_string(),
        TypeRef::String | TypeRef::Name | TypeRef::Text | TypeRef::Utf8String => {
            "String".to_string()
        }
        TypeRef::Enum(name) => ctx.enum_rust(name)?.to_string(),
        TypeRef::Struct(name) => ctx.struct_rust(name)?.to_string(),
        TypeRef::Object(name) | TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(rust) => rust.to_string(),
            None => "ObjectPtr".to_string(),
        },
        TypeRef::Class(_)
        | TypeRef::SoftObject(_)
        | TypeRef::SoftClass(_)
        | TypeRef::WeakObject(_)
        | TypeRef::LazyObject(_) => union_rust_name(ty, ctx)?,
        TypeRef::Array(inner) => format!("rureal_core::RsArray<{}>", frame_value_type(inner, ctx)?),
        TypeRef::Set(inner) => format!("rureal_core::RsSet<{}>", frame_value_type(inner, ctx)?),
        TypeRef::Map(key, value) => format!(
            "rureal_core::RsMap<{}, {}>",
            frame_value_type(key, ctx)?,
            frame_value_type(value, ctx)?
        ),
        TypeRef::FieldPath => return Err(format!("{R_FIELD_PATH_FRAME}: FFieldPath")),
        TypeRef::Optional(_) => return Err(format!("{R_OPTIONAL_FRAME}: TOptional")),
        TypeRef::Delegate(_) => return Err(format!("{R_DELEGATE_FRAME}: delegate")),
        TypeRef::Unsupported(kind) => {
            return Err(format!("{R_UNSUPPORTED_TYPE}: schema kind '{kind}'"));
        }
    })
}

pub(crate) fn param_type(
    ty: &TypeRef,
    direction: ParamDirection,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    if is_textual(ty) {
        return Ok(match direction {
            ParamDirection::In | ParamDirection::ConstRef => "&str".to_string(),
            ParamDirection::Out | ParamDirection::InOut => "&mut String".to_string(),
        });
    }

    let base = frame_value_type(ty, ctx)?;
    Ok(match direction {
        ParamDirection::In => base,
        ParamDirection::ConstRef => format!("&{base}"),
        ParamDirection::Out | ParamDirection::InOut => format!("&mut {base}"),
    })
}

pub(crate) fn return_type(ty: &TypeRef, ctx: &TypeContext<'_>) -> Result<String, String> {
    frame_value_type(ty, ctx)
}

pub(crate) fn input_expr(param: &ParamDef, name: &str) -> String {
    match param.direction {
        ParamDirection::In => {
            if matches!(param.ty, TypeRef::Struct(_)) {
                format!("&{name}")
            } else {
                name.to_string()
            }
        }
        ParamDirection::ConstRef => {
            if is_textual(&param.ty) || is_soft(&param.ty) || matches!(param.ty, TypeRef::Struct(_))
            {
                name.to_string()
            } else {
                format!("*{name}")
            }
        }
        ParamDirection::InOut => {
            if is_textual(&param.ty) {
                format!("{name}.as_str()")
            } else if is_soft(&param.ty) || matches!(param.ty, TypeRef::Struct(_)) {
                name.to_string()
            } else {
                format!("*{name}")
            }
        }
        ParamDirection::Out => name.to_string(),
    }
}

pub(crate) fn object_id_expr(
    ty: &TypeRef,
    value: &str,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Object(name) | TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(_) => format!("({value}).raw().id()"),
            None => format!("({value}).id()"),
        },
        TypeRef::Class(_) | TypeRef::WeakObject(_) | TypeRef::LazyObject(_) => {
            format!("({value}).id()")
        }
        _ => return Err("not an object-like type".to_string()),
    })
}

pub(crate) fn wrap_object_id(
    ty: &TypeRef,
    id: &str,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Object(name) | TypeRef::Interface(name) => match ctx.class_rust(name) {
            Some(rust) => format!("{rust}::from_object(ObjectPtr::from_id({id}))"),
            None => format!("ObjectPtr::from_id({id})"),
        },
        TypeRef::Class(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::SubclassOf::<{rust}>::from_id({id})"),
            None => format!("rureal_core::SubclassOf::from_id({id})"),
        },
        TypeRef::WeakObject(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::WeakObjectPtr::<{rust}>::from_id({id})"),
            None => format!("rureal_core::WeakObjectPtr::from_id({id})"),
        },
        TypeRef::LazyObject(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::LazyObjectPtr::<{rust}>::from_id({id})"),
            None => format!("rureal_core::LazyObjectPtr::from_id({id})"),
        },
        _ => return Err("not an object-like type".to_string()),
    })
}

pub(crate) fn wrap_soft(
    ty: &TypeRef,
    value: &str,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    Ok(match ty {
        TypeRef::SoftObject(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::SoftObjectPtr::<{rust}>::new({value})"),
            None => format!("rureal_core::SoftObjectPtr::new({value})"),
        },
        TypeRef::SoftClass(name) => match ctx.class_rust(name) {
            Some(rust) => format!("rureal_core::SoftClassPtr::<{rust}>::new({value})"),
            None => format!("rureal_core::SoftClassPtr::new({value})"),
        },
        _ => return Err("not a soft reference".to_string()),
    })
}

pub(crate) fn script_value(
    ty: &TypeRef,
    value: &str,
    cstring: &str,
    ctx: &TypeContext<'_>,
) -> Result<(String, String), String> {
    let kind = kind_expr(ty)?;
    Ok(match ty {
        TypeRef::Double | TypeRef::Float => (
            String::new(),
            format!(
                "rureal_core::script::ScriptValue::number({kind}, {})",
                write_value(ty, value)?
            ),
        ),
        TypeRef::Bool
        | TypeRef::Uint8
        | TypeRef::Int32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8
        | TypeRef::Enum(_) => (
            String::new(),
            format!(
                "rureal_core::script::ScriptValue::number_bits({kind}, {})",
                bits_value(ty, value)?
            ),
        ),
        TypeRef::String
        | TypeRef::Name
        | TypeRef::Text
        | TypeRef::Utf8String
        | TypeRef::SoftObject(_)
        | TypeRef::SoftClass(_) => (
            format!(
                "let {cstring} = match std::ffi::CString::new(({value}).as_str()) {{ Ok(value) => value, Err(_) => return Err(rureal_core::ScriptError::new(rureal_core::ScriptErrorCode::InvalidArgument).with_context(\"container string contains NUL\")) }};"
            ),
            format!("rureal_core::script::ScriptValue::string({kind}, {cstring}.as_ptr())"),
        ),
        TypeRef::Object(_) | TypeRef::Class(_) | TypeRef::Interface(_) => (
            String::new(),
            format!(
                "rureal_core::script::ScriptValue::object_with_kind({kind}, {})",
                object_id_expr(ty, value, ctx)?
            ),
        ),
        _ => return Err(format!("{R_CONTAINER_ELEMENT}: unsupported script value kind")),
    })
}

/// Reflection path used to verify a struct slot at run time.
///
/// Byte-compatible mirrors cannot be trusted from a short name alone; a missing
/// export must isolate the member instead of emitting an unverifiable access.
pub(crate) fn struct_engine_path(ctx: &TypeContext<'_>, name: &TypeName) -> Result<String, String> {
    ctx.struct_def(name).map(|def| def.path.clone()).ok_or_else(|| {
        format!("{R_STRUCT_LAYOUT}: struct '{}' is referenced but not exported", name.name)
    })
}

pub(crate) fn array_element_read(
    ty: &TypeRef,
    index: usize,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    let kind = kind_expr(ty)?;
    Ok(match ty {
        TypeRef::Double | TypeRef::Float => {
            number_value(ty, &format!("call.param_array_number({index}, entry, {kind})"))?
        }
        TypeRef::Enum(_) => {
            enum_from_bits(ty, &format!("call.param_array_bits({index}, entry, {kind})"), ctx)?
        }
        TypeRef::Bool
        | TypeRef::Uint8
        | TypeRef::Int32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8 => {
            integer_value(ty, &format!("call.param_array_bits({index}, entry, {kind})"))?
        }
        TypeRef::String | TypeRef::Name | TypeRef::Text | TypeRef::Utf8String => {
            format!("call.param_array_string({index}, entry)?")
        }
        TypeRef::SoftObject(_) | TypeRef::SoftClass(_) => {
            wrap_soft(ty, &format!("call.param_array_string({index}, entry)?"), ctx)?
        }
        TypeRef::Object(_) | TypeRef::Class(_) | TypeRef::Interface(_) => {
            wrap_object_id(ty, &format!("call.param_array_object({index}, entry)"), ctx)?
        }
        _ => return Err(format!("{R_CONTAINER_ELEMENT}: unsupported array element")),
    })
}

pub(crate) fn map_key_read(
    ty: &TypeRef,
    index: usize,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    let kind = kind_expr(ty)?;
    Ok(match ty {
        TypeRef::Double | TypeRef::Float => {
            number_value(ty, &format!("call.param_map_key_number({index}, entry, {kind})"))?
        }
        TypeRef::Enum(_) => {
            enum_from_bits(ty, &format!("call.param_map_key_bits({index}, entry, {kind})"), ctx)?
        }
        TypeRef::Bool
        | TypeRef::Uint8
        | TypeRef::Int32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8 => {
            integer_value(ty, &format!("call.param_map_key_bits({index}, entry, {kind})"))?
        }
        TypeRef::String | TypeRef::Name | TypeRef::Text | TypeRef::Utf8String => {
            format!("call.param_map_key_string({index}, entry)?")
        }
        TypeRef::SoftObject(_) | TypeRef::SoftClass(_) => {
            wrap_soft(ty, &format!("call.param_map_key_string({index}, entry)?"), ctx)?
        }
        TypeRef::Object(_) | TypeRef::Class(_) | TypeRef::Interface(_) => {
            wrap_object_id(ty, &format!("call.param_map_key_object({index}, entry)"), ctx)?
        }
        _ => return Err(format!("{R_CONTAINER_ELEMENT}: unsupported map key")),
    })
}

pub(crate) fn map_value_read(
    ty: &TypeRef,
    index: usize,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    let kind = kind_expr(ty)?;
    Ok(match ty {
        TypeRef::Double | TypeRef::Float => {
            number_value(ty, &format!("call.param_map_value_number({index}, entry, {kind})"))?
        }
        TypeRef::Enum(_) => {
            enum_from_bits(ty, &format!("call.param_map_value_bits({index}, entry, {kind})"), ctx)?
        }
        TypeRef::Bool
        | TypeRef::Uint8
        | TypeRef::Int32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8 => {
            integer_value(ty, &format!("call.param_map_value_bits({index}, entry, {kind})"))?
        }
        TypeRef::String | TypeRef::Name | TypeRef::Text | TypeRef::Utf8String => {
            format!("call.param_map_value_string({index}, entry)?")
        }
        TypeRef::SoftObject(_) | TypeRef::SoftClass(_) => {
            wrap_soft(ty, &format!("call.param_map_value_string({index}, entry)?"), ctx)?
        }
        TypeRef::Object(_) | TypeRef::Class(_) | TypeRef::Interface(_) => {
            wrap_object_id(ty, &format!("call.param_map_value_object({index}, entry)"), ctx)?
        }
        _ => return Err(format!("{R_CONTAINER_ELEMENT}: unsupported map value")),
    })
}

pub(crate) fn set_element_read(
    ty: &TypeRef,
    index: usize,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    let kind = kind_expr(ty)?;
    Ok(match ty {
        TypeRef::Double | TypeRef::Float => {
            number_value(ty, &format!("call.param_set_element_number({index}, entry, {kind})"))?
        }
        TypeRef::Enum(_) => enum_from_bits(
            ty,
            &format!("call.param_set_element_bits({index}, entry, {kind})"),
            ctx,
        )?,
        TypeRef::Bool
        | TypeRef::Uint8
        | TypeRef::Int32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8 => {
            integer_value(ty, &format!("call.param_set_element_bits({index}, entry, {kind})"))?
        }
        TypeRef::String | TypeRef::Name | TypeRef::Text | TypeRef::Utf8String => {
            format!("call.param_set_element_string({index}, entry)?")
        }
        TypeRef::SoftObject(_) | TypeRef::SoftClass(_) => {
            wrap_soft(ty, &format!("call.param_set_element_string({index}, entry)?"), ctx)?
        }
        TypeRef::Object(_) | TypeRef::Class(_) | TypeRef::Interface(_) => {
            wrap_object_id(ty, &format!("call.param_set_element_object({index}, entry)"), ctx)?
        }
        _ => return Err(format!("{R_CONTAINER_ELEMENT}: unsupported set element")),
    })
}

pub(crate) fn array_element_write(
    ty: &TypeRef,
    index: usize,
    value: &str,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    let kind = kind_expr(ty)?;
    Ok(match ty {
        TypeRef::Double | TypeRef::Float => format!(
            "call.set_param_array_number({index}, entry as i32, {kind}, {})",
            number_write_value(ty, value)?
        ),
        TypeRef::Bool
        | TypeRef::Uint8
        | TypeRef::Int32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8
        | TypeRef::Enum(_) => format!(
            "call.set_param_array_bits({index}, entry as i32, {kind}, {})",
            bits_value(ty, value)?
        ),
        TypeRef::String
        | TypeRef::Name
        | TypeRef::Text
        | TypeRef::Utf8String
        | TypeRef::SoftObject(_)
        | TypeRef::SoftClass(_) => {
            format!("call.set_param_array_string({index}, entry as i32, ({value}).as_str())")
        }
        TypeRef::Object(_) | TypeRef::Class(_) | TypeRef::Interface(_) => {
            format!(
                "call.set_param_array_object({index}, entry as i32, {})",
                object_id_expr(ty, value, ctx)?
            )
        }
        _ => return Err(format!("{R_CONTAINER_ELEMENT}: unsupported array element")),
    })
}

pub(crate) fn number_write_value(ty: &TypeRef, value: &str) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Double => format!("*{value} as f64"),
        TypeRef::Float => format!("*{value} as f64"),
        _ => return Err("not a float element".to_string()),
    })
}

pub(crate) fn container_write_block(
    ty: &TypeRef,
    index: usize,
    name: &str,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    // `script_value` derives any pointer payload from a loop-local CString, not caller pointers.
    let safety =
        "// SAFETY: Any string payload borrows a local UTF-8 CString until the host returns.";
    let rejected = |context: &str| {
        format!(
            "return Err(rureal_core::ScriptError::new(rureal_core::ScriptErrorCode::Rejected).with_context({context:?}))"
        )
    };
    Ok(match ty {
        TypeRef::Array(inner) => {
            let write = array_element_write(inner, index, "value", ctx)?;
            let len_err = rejected("host rejected array parameter resize");
            let write_err = rejected("host rejected array element write");
            format!(
                concat!(
                    "{{ let count = match i32::try_from({name}.len()) ",
                    "{{ Ok(count) => count, Err(_) => {{ return Err(rureal_core::ScriptError::new(rureal_core::ScriptErrorCode::InvalidArgument).with_context(\"array parameter length exceeds i32\")); }} }}; ",
                    "if !call.resize_param_array({index}, count) {{ {len_err}; }} ",
                    "for (entry, value) in {name}.iter().enumerate() ",
                    "{{ let entry = match i32::try_from(entry) ",
                    "{{ Ok(entry) => entry, Err(_) => {{ return Err(rureal_core::ScriptError::new(rureal_core::ScriptErrorCode::InvalidArgument).with_context(\"array entry index exceeds i32\")); }} }}; ",
                    "if !{write} {{ {write_err}; }} }} Ok(()) }}"
                ),
                name = name,
                index = index,
                len_err = len_err,
                write_err = write_err,
                write = write,
            )
        }
        TypeRef::Set(inner) => {
            let (prelude, value) = script_value(inner, "value", "value_c", ctx)?;
            let clear_err = rejected("host rejected set parameter clear");
            let write_err = rejected("host rejected set element write");
            format!(
                "{{ if !call.clear_param_set({index}) {{ {clear_err}; }} for value in {name}.iter() {{ {prelude}\n{safety}\nif !unsafe {{ call.add_param_set_value({index}, &{value}) }} {{ {write_err}; }} }} Ok(()) }}"
            )
        }
        TypeRef::Map(key, value) => {
            let (key_prelude, key_expr) = script_value(key, "key", "key_c", ctx)?;
            let (value_prelude, value_expr) = script_value(value, "value", "value_c", ctx)?;
            let clear_err = rejected("host rejected map parameter clear");
            let write_err = rejected("host rejected map entry write");
            format!(
                "{{ if !call.clear_param_map({index}) {{ {clear_err}; }} for (key, value) in {name}.iter() {{ {key_prelude} {value_prelude}\n{safety}\nif !unsafe {{ call.add_param_map_value({index}, &{key_expr}, &{value_expr}) }} {{ {write_err}; }} }} Ok(()) }}"
            )
        }
        _ => return Err("not a container".to_string()),
    })
}

pub(crate) fn container_read_block(
    ty: &TypeRef,
    index: usize,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Array(inner) => {
            let read = array_element_read(inner, index, ctx)?;
            format!(
                "{{ let length = call.param_array_length({index}); let mut values = rureal_core::RsArray::new(); for entry in 0..length {{ values.push({read}); }} values }}"
            )
        }
        TypeRef::Set(inner) => {
            let read = set_element_read(inner, index, ctx)?;
            format!(
                "{{ let length = call.param_set_length({index}); let mut values = rureal_core::RsSet::new(); for entry in 0..length {{ values.insert({read}); }} values }}"
            )
        }
        TypeRef::Map(key, value) => {
            let key_read = map_key_read(key, index, ctx)?;
            let value_read = map_value_read(value, index, ctx)?;
            format!(
                "{{ let length = call.param_map_length({index}); let mut values = rureal_core::RsMap::new(); for entry in 0..length {{ let key = {key_read}; let value = {value_read}; values.insert(key, value); }} values }}"
            )
        }
        _ => return Err("not a container".to_string()),
    })
}

pub(crate) fn return_array_block(
    inner: &TypeRef,
    ctx: &TypeContext<'_>,
    layout: &str,
) -> Result<String, String> {
    let read = return_container_element(inner, "array", layout, "", ctx)?;
    Ok(format!(
        "{{ let length = call.return_array_length({layout}); let mut values = rureal_core::RsArray::new(); for entry in 0..length {{ values.push({read}); }} values }}"
    ))
}

pub(crate) fn return_map_block(
    key: &TypeRef,
    value: &TypeRef,
    ctx: &TypeContext<'_>,
    layout: &str,
) -> Result<String, String> {
    let key_read = return_container_element(key, "map", layout, ", true", ctx)?;
    let value_read = return_container_element(value, "map", layout, ", false", ctx)?;
    Ok(format!(
        "{{ let length = call.return_map_length({layout}); let mut values = rureal_core::RsMap::new(); for entry in 0..length {{ let key = {key_read}; let value = {value_read}; values.insert(key, value); }} values }}"
    ))
}

pub(crate) fn return_set_block(
    inner: &TypeRef,
    ctx: &TypeContext<'_>,
    layout: &str,
) -> Result<String, String> {
    let read = return_container_element(inner, "set_element", layout, "", ctx)?;
    Ok(format!(
        "{{ let length = call.return_set_length({layout}); let mut values = rureal_core::RsSet::new(); for entry in 0..length {{ values.insert({read}); }} values }}"
    ))
}

pub(crate) fn return_container_element(
    ty: &TypeRef,
    reader: &str,
    layout: &str,
    side: &str,
    ctx: &TypeContext<'_>,
) -> Result<String, String> {
    let kind = kind_expr(ty)?;
    let entry = if layout.is_empty() {
        "entry".to_string()
    } else {
        format!("{layout}, entry")
    };
    let read = |codec, args: &str| format!("call.return_{reader}_{codec}({entry}{args}{side})");
    let numeric_args = format!(", {kind}");
    match ty {
        TypeRef::Double | TypeRef::Float => number_value(ty, &read("number", &numeric_args)),
        TypeRef::Enum(_) => enum_from_bits(ty, &read("bits", &numeric_args), ctx),
        TypeRef::Bool
        | TypeRef::Uint8
        | TypeRef::Int32
        | TypeRef::Int64
        | TypeRef::Uint64
        | TypeRef::Int16
        | TypeRef::Uint16
        | TypeRef::Int8 => integer_value(ty, &read("bits", &numeric_args)),
        TypeRef::String | TypeRef::Name | TypeRef::Text | TypeRef::Utf8String => {
            Ok(format!("{}?", read("string", "")))
        }
        TypeRef::SoftObject(_) | TypeRef::SoftClass(_) => {
            wrap_soft(ty, &format!("{}?", read("string", "")), ctx)
        }
        TypeRef::Object(_) | TypeRef::Class(_) | TypeRef::Interface(_) => {
            wrap_object_id(ty, &read("object", ""), ctx)
        }
        _ => Err(format!("{R_CONTAINER_ELEMENT}: unsupported {reader} return element")),
    }
}
