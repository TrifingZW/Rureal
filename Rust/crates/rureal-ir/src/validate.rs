//! IR validation and canonicalization.

use std::collections::{HashMap, HashSet};

use crate::model::*;
use crate::{IR_VERSION, SCHEMA_VERSION};

/// Maximum nesting depth accepted for type shapes.
pub const MAX_TYPE_DEPTH: usize = 16;

/// Default maximum nested Array/Set/Map depth unless the capability manifest overrides it.
pub const DEFAULT_MAX_CONTAINER_DEPTH: usize = 4;

const FUNC_STATIC: u32 = 0x0000_2000;
const FUNC_EVENT: u32 = 0x0000_0800 | 0x0800_0000;
const FUNC_NET: u32 = 0x0000_0040;
const FUNC_NET_REQUEST: u32 = 0x0000_0100;
const FUNC_NET_RESPONSE: u32 = 0x0000_1000;
const FUNC_NET_MULTICAST: u32 = 0x0000_4000;
const FUNC_NET_SERVER: u32 = 0x0020_0000;
const FUNC_NET_CLIENT: u32 = 0x0100_0000;
const FUNC_NET_VALIDATE: u32 = 0x8000_0000;
const FUNC_NETWORK_MASK: u32 = FUNC_NET_VALIDATE
    | 0x0000_0080
    | FUNC_NET
    | FUNC_NET_REQUEST
    | FUNC_NET_RESPONSE
    | FUNC_NET_MULTICAST
    | FUNC_NET_SERVER
    | FUNC_NET_CLIENT;

/// A validation or parsing diagnostic with optional reflection location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrDiagnostic {
    pub code: String,
    pub message: String,
    pub source: Option<String>,
    pub type_key: Option<Box<TypeKey>>,
    pub member: Option<String>,
}

impl IrDiagnostic {
    /// Construct a diagnostic without location context.
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            source: None,
            type_key: None,
            member: None,
        }
    }

    fn at_type(
        code: impl Into<String>,
        source: &str,
        key: &TypeKey,
        member: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            source: Some(source.to_string()),
            type_key: Some(Box::new(key.clone())),
            member: member.map(str::to_string),
        }
    }
}

#[derive(Clone)]
struct KnownType {
    kind: NominalKind,
    capabilities: TypeCapabilities,
    binding: Option<BindingStatus>,
}

struct ValidationContext<'a> {
    source: &'a str,
    known: HashMap<String, KnownType>,
    structs: HashMap<String, &'a StructDef>,
    max_container_depth: usize,
}

impl ValidationContext<'_> {
    fn capabilities_for_key(&self, key: &TypeKey) -> TypeCapabilities {
        self.known
            .get(&canonical_path(&key.path))
            .map_or_else(TypeCapabilities::all, |known| known.capabilities)
    }
}

/// Validate a snapshot and return all diagnostics found.
///
/// The validator never panics on malformed semantic content. Version checks
/// run first so callers fail with a migration-oriented error when the envelope
/// is incompatible.
pub fn validate_snapshot(snapshot: &RurealSnapshot, source: &str) -> Result<(), Vec<IrDiagnostic>> {
    let mut diagnostics = Vec::new();

    if snapshot.schema_version != SCHEMA_VERSION || snapshot.ir_version != IR_VERSION {
        diagnostics.push(IrDiagnostic {
            source: Some(source.to_string()),
            ..IrDiagnostic::error(
                "incompatible_version",
                format!(
                    "{source}: incompatible reflection snapshot (expected schemaVersion \
                     {SCHEMA_VERSION}, irVersion {IR_VERSION}; got schemaVersion {}, irVersion {}). \
                     Rebuild the Unreal target with the current RurealGlue exporter and regenerate \
                     the bindings.",
                    snapshot.schema_version, snapshot.ir_version
                ),
            )
        });
        return Err(diagnostics);
    }

    validate_engine(&snapshot.engine, source, &mut diagnostics);

    let mut known: HashMap<String, KnownType> = HashMap::new();
    let mut paths: HashMap<String, &'static str> = HashMap::new();
    let mut structs: HashMap<String, &StructDef> = HashMap::new();

    for def in &snapshot.types {
        let (key, kind, kind_label) = type_identity(def);
        if let Some(reason) = invalid_type_path(&key.path) {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_type_path",
                source,
                key,
                None,
                format!("{kind_label} '{}' has invalid path: {reason}", key.path),
            ));
            continue;
        }

        let canonical = canonical_path(&key.path);
        if let Some(previous) = paths.insert(canonical.clone(), kind_label) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_type_path",
                source,
                key,
                None,
                format!(
                    "duplicate reflection type path '{}' (already defined as {previous})",
                    key.path
                ),
            ));
            continue;
        }

        validate_declaration_header(def, source, &mut diagnostics);
        let binding = declaration_binding(def);
        let default_capabilities = if matches!(kind, NominalKind::Struct)
            && binding.status == BindingStatus::MetadataOnly
        {
            TypeCapabilities::none()
        } else {
            TypeCapabilities::for_kind(kind)
        };
        known.insert(
            canonical.clone(),
            KnownType {
                kind,
                capabilities: default_capabilities,
                binding: Some(binding.status),
            },
        );
        if let TypeDef::Struct(structure) = def {
            structs.insert(canonical, structure);
        }
    }

    for external in &snapshot.external_types {
        if let Some(reason) = invalid_type_path(&external.key.path) {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_type_path",
                source,
                &external.key,
                None,
                format!(
                    "external {:?} '{}' has invalid path: {reason}",
                    external.kind, external.key.path
                ),
            ));
            continue;
        }
        if external.reason.trim().is_empty() {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_external_type",
                source,
                &external.key,
                None,
                format!("external type '{}' must declare a reason/source", external.key.path),
            ));
        }
        if let ExternalOrigin::Dynamic = external.origin {
            // Dynamic external types must state their runtime source explicitly;
            // the stable reason code still names the unresolved declaration class.
        }

        let canonical = canonical_path(&external.key.path);
        let label = match external.kind {
            NominalKind::Class => "external class",
            NominalKind::Struct => "external struct",
            NominalKind::Enum => "external enum",
            NominalKind::Interface => "external interface",
            NominalKind::Delegate => "external delegate",
            NominalKind::Builtin => "external builtin",
        };
        if let Some(previous) = paths.insert(canonical.clone(), label) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_external_type",
                source,
                &external.key,
                None,
                format!("external type '{}' conflicts with existing {previous}", external.key.path),
            ));
            continue;
        }
        known.insert(
            canonical,
            KnownType {
                kind: external.kind,
                capabilities: external.capabilities,
                binding: None,
            },
        );
    }

    let mut max_container_depth = DEFAULT_MAX_CONTAINER_DEPTH;
    if let Some(manifest) = &snapshot.capabilities {
        if let Some(depth) = manifest.max_container_depth {
            if depth == 0 {
                diagnostics.push(IrDiagnostic::error(
                    "invalid_capability_limit",
                    format!(
                        "{source}: capability manifest maxContainerDepth must be greater than zero"
                    ),
                ));
            } else {
                max_container_depth = depth as usize;
            }
        }
        let mut capability_paths = std::collections::HashSet::new();
        for (path, capabilities) in &manifest.types {
            if let Some(reason) = invalid_type_path(path) {
                diagnostics.push(IrDiagnostic::error(
                    "invalid_capability_target",
                    format!("{source}: capability override '{}' has invalid path: {reason}", path),
                ));
                continue;
            }
            let canonical = canonical_path(path);
            if !capability_paths.insert(canonical.clone()) {
                diagnostics.push(IrDiagnostic::error(
                    "duplicate_capability_target",
                    format!(
                        "{source}: capability override '{}' duplicates another spelling of the same type path",
                        path
                    ),
                ));
                continue;
            }
            match known.get_mut(&canonical) {
                Some(entry) => entry.capabilities = *capabilities,
                None => diagnostics.push(IrDiagnostic::error(
                    "unknown_capability_target",
                    format!(
                        "{source}: capability override '{}' does not name a defined or external type",
                        path
                    ),
                )),
            }
        }
    }

    let context = ValidationContext {
        source,
        known,
        structs,
        max_container_depth,
    };

    for def in &snapshot.types {
        match def {
            TypeDef::Class(class) => validate_class(class, &context, &mut diagnostics),
            TypeDef::Struct(structure) => validate_struct(structure, &context, &mut diagnostics),
            TypeDef::Enum(definition) => validate_enum(definition, source, &mut diagnostics),
            TypeDef::Interface(interface) => {
                validate_interface(interface, &context, &mut diagnostics);
            }
            TypeDef::Delegate(delegate) => validate_delegate(delegate, &context, &mut diagnostics),
            TypeDef::Builtin(_) => {}
        }
    }

    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

fn declaration_header(def: &TypeDef) -> (&str, &str, &BindingInfo, Option<&str>) {
    match def {
        TypeDef::Class(class) => {
            (&class.module, &class.package, &class.binding, class.source_name.as_deref())
        }
        TypeDef::Struct(structure) => (
            &structure.module,
            &structure.package,
            &structure.binding,
            structure.source_name.as_deref(),
        ),
        TypeDef::Enum(definition) => (
            &definition.module,
            &definition.package,
            &definition.binding,
            definition.source_name.as_deref(),
        ),
        TypeDef::Interface(interface) => (
            &interface.module,
            &interface.package,
            &interface.binding,
            interface.source_name.as_deref(),
        ),
        TypeDef::Delegate(delegate) => (
            &delegate.module,
            &delegate.package,
            &delegate.binding,
            delegate.source_name.as_deref(),
        ),
        TypeDef::Builtin(builtin) => {
            (&builtin.module, &builtin.package, &builtin.binding, builtin.source_name.as_deref())
        }
    }
}

fn declaration_binding(def: &TypeDef) -> &BindingInfo {
    match def {
        TypeDef::Class(class) => &class.binding,
        TypeDef::Struct(structure) => &structure.binding,
        TypeDef::Enum(definition) => &definition.binding,
        TypeDef::Interface(interface) => &interface.binding,
        TypeDef::Delegate(delegate) => &delegate.binding,
        TypeDef::Builtin(builtin) => &builtin.binding,
    }
}

fn validate_declaration_header(def: &TypeDef, source: &str, diagnostics: &mut Vec<IrDiagnostic>) {
    let key = match def {
        TypeDef::Class(class) => &class.key,
        TypeDef::Struct(structure) => &structure.key,
        TypeDef::Enum(definition) => &definition.key,
        TypeDef::Interface(interface) => &interface.key,
        TypeDef::Delegate(delegate) => &delegate.key,
        TypeDef::Builtin(builtin) => &builtin.key,
    };
    let (module, package, binding, source_name) = declaration_header(def);
    let path_module = key
        .path
        .strip_prefix("/Script/")
        .and_then(|rest| rest.split_once('.'))
        .map(|(module, _)| module);
    if module.trim().is_empty() {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_declaration_identity",
            source,
            key,
            None,
            format!("declaration '{}' must record its owning module", key.path),
        ));
    } else if let Some(path_module) = path_module
        && module != path_module
    {
        diagnostics.push(IrDiagnostic::at_type(
            "declaration_module_mismatch",
            source,
            key,
            None,
            format!(
                "declaration '{}' records module '{}' but its path belongs to module '{}'",
                key.path, module, path_module
            ),
        ));
    }
    let Some((path_package, _)) = key.path.rsplit_once('.') else {
        // Invalid paths are already reported; skip redundant package diagnostics.
        return;
    };
    if package.trim().is_empty() {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_declaration_identity",
            source,
            key,
            None,
            format!("declaration '{}' must record its declaring package", key.path),
        ));
    } else if package != path_package {
        diagnostics.push(IrDiagnostic::at_type(
            "declaration_package_mismatch",
            source,
            key,
            None,
            format!(
                "declaration '{}' records package '{}' but its path belongs to '{}'",
                key.path, package, path_package
            ),
        ));
    }
    match binding.status {
        BindingStatus::Generated => {
            if binding.reason_code.is_some() || binding.reason.is_some() {
                diagnostics.push(IrDiagnostic::at_type(
                    "invalid_binding_status",
                    source,
                    key,
                    None,
                    format!(
                        "generated declaration '{}' must not carry an unbound reason",
                        key.path
                    ),
                ));
            }
        }
        BindingStatus::MetadataOnly => {
            let missing =
                |value: &Option<String>| value.as_deref().map(str::trim).unwrap_or("").is_empty();
            if missing(&binding.reason_code) || missing(&binding.reason) {
                diagnostics.push(IrDiagnostic::at_type(
                    "invalid_binding_status",
                    source,
                    key,
                    None,
                    format!(
                        "metadata-only declaration '{}' must record a stable reason code and message",
                        key.path
                    ),
                ));
            }
        }
    }
    if !matches!(def, TypeDef::Builtin(_) | TypeDef::Delegate(_))
        && source_name.is_none_or(|name| name.trim().is_empty())
    {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_declaration_identity",
            source,
            key,
            None,
            format!("declaration '{}' must record its UHT source name", key.path),
        ));
    }
    if let Some(name) = source_name
        && !name.trim().is_empty()
        && let Some(reason) = invalid_identifier(name)
    {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_declaration_identity",
            source,
            key,
            None,
            format!("declaration '{}' source name {name:?} {reason}", key.path),
        ));
    }
    if let Some(reason) = invalid_identifier(&key.short_name) {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_declaration_identity",
            source,
            key,
            None,
            format!("declaration '{}' short name {:?} {reason}", key.path, key.short_name),
        ));
    }
}

fn validate_engine(engine: &EngineIdentity, source: &str, diagnostics: &mut Vec<IrDiagnostic>) {
    for (field, value) in [
        ("version", &engine.version),
        ("target", &engine.target),
        ("targetType", &engine.target_type),
        ("configuration", &engine.configuration),
        ("platform", &engine.platform),
        ("architecture", &engine.architecture),
        ("module", &engine.module),
    ] {
        if value.trim().is_empty() {
            diagnostics.push(IrDiagnostic::error(
                "invalid_engine_identity",
                format!("{source}: engine.{field} must not be empty"),
            ));
        }
    }
}

fn validate_class(
    class: &ClassDef,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if let Some(super_class) = &class.super_class {
        validate_referenced_key(
            super_class,
            &[NominalKind::Class],
            "superclass",
            &class.key,
            None,
            ctx,
            diagnostics,
        );
    }

    let mut interfaces = HashSet::new();
    for interface in &class.interfaces {
        let canonical = canonical_path(&interface.path);
        if !interfaces.insert(canonical) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                &class.key,
                None,
                format!("duplicate interface '{}' on {}", interface.path, class.key.path),
            ));
        }
        validate_referenced_key(
            interface,
            &[NominalKind::Interface],
            "interface",
            &class.key,
            None,
            ctx,
            diagnostics,
        );
    }

    let mut property_names = HashSet::new();
    for property in &class.properties {
        if !property_names.insert(property.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                &class.key,
                Some(&property.name),
                format!("duplicate property '{}' on {}", property.name, class.key.path),
            ));
        }
        validate_property(property, &class.key, ctx, diagnostics);
    }

    let mut function_names = HashSet::new();
    for function in &class.functions {
        if !function_names.insert(function.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                &class.key,
                Some(&function.name),
                format!("duplicate function '{}' on {}", function.name, class.key.path),
            ));
        }
        validate_function(function, &class.key, ctx, diagnostics);
    }
}

fn validate_property(
    property: &PropertyDef,
    owner: &TypeKey,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    check_member_name(&property.name, owner, &property.name, ctx.source, diagnostics, false);
    if property.read_only && property.capabilities.writable {
        diagnostics.push(IrDiagnostic::at_type(
            "property_capability_conflict",
            ctx.source,
            owner,
            Some(&property.name),
            format!("read-only property '{}' must not declare writable capability", property.name),
        ));
    }

    let enforce_hash = property.capabilities.readable
        || property.capabilities.writable
        || property.capabilities.replaceable;
    validate_type_ref(
        &property.ty,
        "property",
        owner,
        Some(&property.name),
        ctx,
        enforce_hash,
        diagnostics,
    );

    if (property.capabilities.readable
        || property.capabilities.writable
        || property.capabilities.replaceable)
        && contains_unsupported(&property.ty)
    {
        diagnostics.push(IrDiagnostic::at_type(
            "unsupported_member_shape",
            ctx.source,
            owner,
            Some(&property.name),
            format!(
                "property '{}' exposes an Unsupported type while readable/writable/replaceable",
                property.name
            ),
        ));
    }

    if (property.capabilities.readable
        || property.capabilities.writable
        || property.capabilities.replaceable)
        && contains_unbindable(&property.ty, ctx)
    {
        diagnostics.push(IrDiagnostic::at_type(
            "unbindable_member_type",
            ctx.source,
            owner,
            Some(&property.name),
            format!(
                "property '{}' exposes a metadata-only or unproven type while readable/writable/replaceable",
                property.name
            ),
        ));
    }

    if property.capabilities.hashable && !supports_hash_position(&property.ty.shape, ctx) {
        diagnostics.push(IrDiagnostic::at_type(
            "unsupported_hash_capability",
            ctx.source,
            owner,
            Some(&property.name),
            format!("property '{}' declares hashable for a non-hashable type", property.name),
        ));
    }

    if let Some(signature) = &property.delegate_signature {
        validate_delegate_signature(
            signature,
            owner,
            &property.name,
            "delegate property",
            ctx,
            enforce_hash,
            diagnostics,
        );
    }
}

fn validate_delegate_signature(
    signature: &DelegateSignatureDef,
    owner: &TypeKey,
    member: &str,
    role: &str,
    ctx: &ValidationContext<'_>,
    enforce_hash: bool,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    let mut names = HashSet::new();
    for param in &signature.params {
        check_member_name(&param.name, owner, member, ctx.source, diagnostics, false);
        if !names.insert(param.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                owner,
                Some(member),
                format!("duplicate {role} parameter '{}'", param.name),
            ));
        }
        validate_type_ref(&param.ty, role, owner, Some(member), ctx, enforce_hash, diagnostics);
        if !contains_unsupported(&param.ty) && !contains_unbindable(&param.ty, ctx) {
            validate_param_direction(param, owner, member, role, ctx, diagnostics);
        }
    }
    if let Some(return_type) = &signature.return_type {
        validate_type_ref(
            return_type,
            &format!("{role} return"),
            owner,
            Some(member),
            ctx,
            enforce_hash,
            diagnostics,
        );
        if !contains_unsupported(return_type) && !contains_unbindable(return_type, ctx) {
            validate_return_capability(return_type, owner, member, role, ctx, diagnostics);
        }
    }
}

fn validate_struct(
    structure: &StructDef,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    match structure.binding.status {
        BindingStatus::Generated => match &structure.layout {
            Some(layout) if layout.mirrorable => {}
            Some(_) => diagnostics.push(IrDiagnostic::at_type(
                "invalid_binding_layout",
                ctx.source,
                &structure.key,
                None,
                format!(
                    "generated struct '{}' must carry a mirrorable layout proof",
                    structure.key.path
                ),
            )),
            None => diagnostics.push(IrDiagnostic::at_type(
                "missing_struct_layout",
                ctx.source,
                &structure.key,
                None,
                format!(
                    "generated struct '{}' requires a layout proof; otherwise export as metadataOnly",
                    structure.key.path
                ),
            )),
        },
        BindingStatus::MetadataOnly => {
            if structure.layout.as_ref().is_some_and(|layout| layout.mirrorable) {
                diagnostics.push(IrDiagnostic::at_type(
                    "invalid_binding_layout",
                    ctx.source,
                    &structure.key,
                    None,
                    format!(
                        "metadata-only struct '{}' must not claim a mirrorable layout proof",
                        structure.key.path
                    ),
                ));
            }
            let capabilities = ctx.capabilities_for_key(&structure.key);
            if capabilities.hashable
                || capabilities.value_param
                || capabilities.out_param
                || capabilities.const_ref_param
                || capabilities.return_value
            {
                diagnostics.push(IrDiagnostic::at_type(
                    "invalid_binding_capability",
                    ctx.source,
                    &structure.key,
                    None,
                    format!(
                        "metadata-only struct '{}' must not declare by-value or hash capabilities",
                        structure.key.path
                    ),
                ));
            }
        }
    }
    if let Some(alignment) = structure.alignment
        && (alignment == 0 || !alignment.is_power_of_two())
    {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_layout",
            ctx.source,
            &structure.key,
            None,
            format!("struct alignment {alignment} must be a positive power of two"),
        ));
    }

    let mut names = HashSet::new();
    for field in &structure.fields {
        check_member_name(&field.name, &structure.key, &field.name, ctx.source, diagnostics, false);
        if !names.insert(field.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                &structure.key,
                Some(&field.name),
                format!("duplicate field '{}' on {}", field.name, structure.key.path),
            ));
        }
        validate_type_ref(
            &field.ty,
            "field",
            &structure.key,
            Some(&field.name),
            ctx,
            structure.binding.status == BindingStatus::Generated,
            diagnostics,
        );
    }

    if let Some(layout) = &structure.layout {
        validate_layout_proof(layout, &structure.fields, &structure.key, ctx, diagnostics);
    }
}

fn validate_layout_proof(
    layout: &LayoutProof,
    fields: &[StructFieldDef],
    owner: &TypeKey,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if !layout.mirrorable {
        return;
    }

    validate_layout_shape(layout, owner, ctx.source, diagnostics);

    let mut all_mirrorable = true;
    for field in fields {
        if !is_mirrorable_shape(&field.ty.shape, ctx) {
            all_mirrorable = false;
            diagnostics.push(IrDiagnostic::at_type(
                "unproven_struct_layout",
                ctx.source,
                owner,
                Some(&field.name),
                format!("field '{}' is not a fixed-layout mirrorable value type", field.name),
            ));
        }
    }

    let field_names: HashSet<&str> = fields.iter().map(|field| field.name.as_str()).collect();
    for offset in &layout.field_offsets {
        if !field_names.contains(offset.name.as_str()) {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_layout",
                ctx.source,
                owner,
                Some(&offset.name),
                format!("layout mentions unknown field '{}'", offset.name),
            ));
        }
    }
    validate_layout_entries(layout, owner, ctx.source, diagnostics);

    if all_mirrorable {
        let mut offsets = HashSet::new();
        for offset in &layout.field_offsets {
            offsets.insert(offset.name.as_str());
        }
        for field in fields {
            if !offsets.contains(field.name.as_str()) {
                diagnostics.push(IrDiagnostic::at_type(
                    "invalid_layout",
                    ctx.source,
                    owner,
                    Some(&field.name),
                    format!(
                        "mirrorable layout proof for '{}' is missing field offset '{}'",
                        owner.path, field.name
                    ),
                ));
            }
        }
    }
}

fn validate_inline_layout(
    layout: &LayoutProof,
    owner: &TypeKey,
    role: &str,
    member: Option<&str>,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if !layout.mirrorable {
        return;
    }
    validate_layout_shape(layout, owner, ctx.source, diagnostics);
    validate_layout_entries(layout, owner, ctx.source, diagnostics);
    if layout.field_offsets.is_empty() {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_layout",
            ctx.source,
            owner,
            member,
            format!("{role} inline mirrorable layout must include field offsets"),
        ));
    }
}

fn validate_layout_shape(
    layout: &LayoutProof,
    owner: &TypeKey,
    source: &str,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if layout.size == 0 {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_layout",
            source,
            owner,
            None,
            format!("mirrorable layout for '{}' must have non-zero size", owner.path),
        ));
    }
    if layout.align == 0 || !layout.align.is_power_of_two() || layout.align > layout.size.max(1) {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_layout",
            source,
            owner,
            None,
            format!(
                "layout align {} must be a power of two and not exceed size {}",
                layout.align, layout.size
            ),
        ));
    }
}

fn validate_layout_entries(
    layout: &LayoutProof,
    owner: &TypeKey,
    source: &str,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    let mut seen = HashSet::new();
    let mut ranges: Vec<(&str, u32, u32)> = Vec::new();
    for offset in &layout.field_offsets {
        if !seen.insert(offset.name.as_str()) {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_layout",
                source,
                owner,
                Some(&offset.name),
                format!("layout repeats field '{}'", offset.name),
            ));
        }
        if offset.size == 0 {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_layout",
                source,
                owner,
                Some(&offset.name),
                format!("layout field '{}' must have non-zero size", offset.name),
            ));
        }
        let Some(end) = offset.offset.checked_add(offset.size) else {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_layout",
                source,
                owner,
                Some(&offset.name),
                format!("layout field '{}' offset overflows", offset.name),
            ));
            continue;
        };
        if end > layout.size {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_layout",
                source,
                owner,
                Some(&offset.name),
                format!(
                    "field '{}' range {}..{} exceeds struct size {}",
                    offset.name, offset.offset, end, layout.size
                ),
            ));
        }
        ranges.push((offset.name.as_str(), offset.offset, end));
    }

    ranges.sort_by_key(|(_, start, _)| *start);
    for pair in ranges.windows(2) {
        let (previous_name, _, previous_end) = pair[0];
        let (name, start, _) = pair[1];
        if start < previous_end {
            diagnostics.push(IrDiagnostic::at_type(
                "invalid_layout",
                source,
                owner,
                Some(name),
                format!("layout field '{}' overlaps field '{previous_name}'", name),
            ));
        }
    }
}

fn validate_enum(definition: &EnumDef, source: &str, diagnostics: &mut Vec<IrDiagnostic>) {
    let mut names = HashSet::new();
    let range = integer_range(definition.underlying);
    for variant in &definition.variants {
        check_member_name(&variant.name, &definition.key, &variant.name, source, diagnostics, true);
        if !names.insert(variant.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                source,
                &definition.key,
                Some(&variant.name),
                format!("duplicate enum variant '{}' on {}", variant.name, definition.key.path),
            ));
        }
        if variant.value < range.0 || variant.value > range.1 {
            diagnostics.push(IrDiagnostic::at_type(
                "enum_value_out_of_range",
                source,
                &definition.key,
                Some(&variant.name),
                format!(
                    "enum variant '{}' value {} does not fit {:?}",
                    variant.name, variant.value, definition.underlying
                ),
            ));
        }
    }
}

fn validate_interface(
    interface: &InterfaceDef,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    let mut function_names = HashSet::new();
    for function in &interface.functions {
        if !function_names.insert(function.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                &interface.key,
                Some(&function.name),
                format!("duplicate function '{}' on {}", function.name, interface.key.path),
            ));
        }
        validate_function(function, &interface.key, ctx, diagnostics);
    }
}

fn validate_delegate(
    delegate: &DelegateDef,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    let mut names = HashSet::new();
    for param in &delegate.params {
        check_member_name(&param.name, &delegate.key, &param.name, ctx.source, diagnostics, false);
        if !names.insert(param.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                &delegate.key,
                Some(&param.name),
                format!("duplicate delegate parameter '{}'", param.name),
            ));
        }
        validate_type_ref(
            &param.ty,
            "parameter",
            &delegate.key,
            Some(&param.name),
            ctx,
            delegate.binding.status == BindingStatus::Generated,
            diagnostics,
        );
        validate_param_direction(param, &delegate.key, &param.name, "delegate", ctx, diagnostics);
    }
    if let Some(return_type) = &delegate.return_type {
        validate_return_param(
            return_type,
            &delegate.key,
            &delegate.key.short_name,
            ctx,
            diagnostics,
        );
    }
}

fn validate_function(
    function: &FunctionDef,
    owner: &TypeKey,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    check_member_name(&function.name, owner, &function.name, ctx.source, diagnostics, false);
    let is_rpc = function.capabilities.rpc || (function.flags & FUNC_NETWORK_MASK) != 0;
    let is_event = function.capabilities.event || (function.flags & FUNC_EVENT) != 0;
    let enforce_signature = function.capabilities.callable
        || function.capabilities.event
        || function.capabilities.rpc
        || is_rpc
        || is_event;

    let mut names = HashSet::new();
    for param in &function.params {
        check_member_name(&param.name, owner, &function.name, ctx.source, diagnostics, false);
        if !names.insert(param.name.to_ascii_lowercase()) {
            diagnostics.push(IrDiagnostic::at_type(
                "duplicate_member",
                ctx.source,
                owner,
                Some(&function.name),
                format!("duplicate parameter '{}' on function '{}'", param.name, function.name),
            ));
        }
        validate_type_ref(
            &param.ty,
            "parameter",
            owner,
            Some(&function.name),
            ctx,
            enforce_signature,
            diagnostics,
        );
        if function.capabilities.callable && contains_unsupported(&param.ty) {
            diagnostics.push(IrDiagnostic::at_type(
                "unsupported_member_shape",
                ctx.source,
                owner,
                Some(&function.name),
                format!(
                    "callable function '{}' parameter '{}' carries an Unsupported type",
                    function.name, param.name
                ),
            ));
        }
        if function.capabilities.callable && contains_unbindable(&param.ty, ctx) {
            diagnostics.push(IrDiagnostic::at_type(
                "unbindable_member_type",
                ctx.source,
                owner,
                Some(&function.name),
                format!(
                    "callable function '{}' parameter '{}' uses a metadata-only or unproven type",
                    function.name, param.name
                ),
            ));
        }
        if enforce_signature {
            validate_param_direction(param, owner, &function.name, "parameter", ctx, diagnostics);
        }
    }

    if let Some(return_type) = &function.return_type {
        validate_type_ref(
            &return_type.ty,
            "return",
            owner,
            Some(&function.name),
            ctx,
            enforce_signature,
            diagnostics,
        );
        if function.capabilities.callable && contains_unsupported(&return_type.ty) {
            diagnostics.push(IrDiagnostic::at_type(
                "unsupported_member_shape",
                ctx.source,
                owner,
                Some(&function.name),
                format!("callable function '{}' returns an Unsupported type", function.name),
            ));
        }
        if function.capabilities.callable && contains_unbindable(&return_type.ty, ctx) {
            diagnostics.push(IrDiagnostic::at_type(
                "unbindable_member_type",
                ctx.source,
                owner,
                Some(&function.name),
                format!(
                    "callable function '{}' returns a metadata-only or unproven type",
                    function.name
                ),
            ));
        }
        if enforce_signature {
            validate_return_param(return_type, owner, &function.name, ctx, diagnostics);
        }
    }

    if (function.flags & FUNC_STATIC) != 0 && (is_rpc || is_event) {
        diagnostics.push(IrDiagnostic::at_type(
            "function_flag_conflict",
            ctx.source,
            owner,
            Some(&function.name),
            format!("static function '{}' conflicts with event/RPC function flags", function.name),
        ));
    }

    if is_rpc {
        if let Some(param) = function
            .params
            .iter()
            .find(|param| matches!(param.direction, ParamDirection::Out | ParamDirection::InOut))
        {
            diagnostics.push(IrDiagnostic::at_type(
                "rpc_parameter_direction_conflict",
                ctx.source,
                owner,
                Some(&function.name),
                format!(
                    "RPC function '{}' parameter '{}' cannot be Out/InOut",
                    function.name, param.name
                ),
            ));
        }
        if function.return_type.is_some() {
            diagnostics.push(IrDiagnostic::at_type(
                "rpc_return_conflict",
                ctx.source,
                owner,
                Some(&function.name),
                format!(
                    "RPC function '{}' cannot declare a synchronous return value",
                    function.name
                ),
            ));
        }
        if matches!(
            function.capabilities.thunk_kind,
            Some(ThunkKind::CustomThunk | ThunkKind::Wildcard)
        ) {
            diagnostics.push(IrDiagnostic::at_type(
                "rpc_thunk_conflict",
                ctx.source,
                owner,
                Some(&function.name),
                format!(
                    "RPC function '{}' cannot use custom/wildcard thunk dispatch",
                    function.name
                ),
            ));
        }
    }
}

fn validate_return_param(
    return_type: &ParamDef,
    owner: &TypeKey,
    member: &str,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if return_type.direction != ParamDirection::Out {
        diagnostics.push(IrDiagnostic::at_type(
            "return_direction_conflict",
            ctx.source,
            owner,
            Some(member),
            format!(
                "return value '{}' must use Out direction, got {:?}",
                return_type.name, return_type.direction
            ),
        ));
    }
    if !contains_unsupported(&return_type.ty) && !contains_unbindable(&return_type.ty, ctx) {
        validate_return_capability(&return_type.ty, owner, member, "return", ctx, diagnostics);
    }
}

fn validate_param_direction(
    param: &ParamDef,
    owner: &TypeKey,
    member: &str,
    role: &str,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if contains_unsupported(&param.ty) || contains_unbindable(&param.ty, ctx) {
        return;
    }
    let capabilities = shape_capabilities(&param.ty.shape, ctx);
    let allowed = match param.direction {
        ParamDirection::In => capabilities.value_param,
        ParamDirection::Out => capabilities.out_param,
        ParamDirection::InOut => capabilities.value_param && capabilities.out_param,
        ParamDirection::ConstRef => capabilities.const_ref_param,
    };
    if !allowed {
        diagnostics.push(IrDiagnostic::at_type(
            "parameter_direction_conflict",
            ctx.source,
            owner,
            Some(member),
            format!(
                "{role} '{}' uses {:?} direction unsupported by its type on {}",
                param.name, param.direction, owner.path
            ),
        ));
    }
}

fn validate_return_capability(
    ty: &TypeRef,
    owner: &TypeKey,
    member: &str,
    role: &str,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if !shape_capabilities(&ty.shape, ctx).return_value {
        diagnostics.push(IrDiagnostic::at_type(
            "parameter_direction_conflict",
            ctx.source,
            owner,
            Some(member),
            format!("{role} value on '{}' is not supported as a return value", owner.path),
        ));
    }
}

fn validate_type_ref(
    ty: &TypeRef,
    role: &str,
    owner: &TypeKey,
    member: Option<&str>,
    ctx: &ValidationContext<'_>,
    enforce_hash: bool,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    validate_shape(&ty.shape, role, owner, member, ctx, enforce_hash, 1, 0, diagnostics);
}

#[allow(clippy::too_many_arguments)]
fn validate_shape(
    shape: &TypeShape,
    role: &str,
    owner: &TypeKey,
    member: Option<&str>,
    ctx: &ValidationContext<'_>,
    enforce_hash: bool,
    depth: usize,
    container_depth: usize,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if depth > MAX_TYPE_DEPTH {
        diagnostics.push(IrDiagnostic::at_type(
            "type_depth_exceeded",
            ctx.source,
            owner,
            member,
            format!("{role} type nesting exceeds maximum depth {MAX_TYPE_DEPTH} on {}", owner.path),
        ));
        return;
    }
    if container_depth > ctx.max_container_depth {
        diagnostics.push(IrDiagnostic::at_type(
            "container_nesting_exceeded",
            ctx.source,
            owner,
            member,
            format!(
                "{role} container nesting exceeds capability limit {} on {}",
                ctx.max_container_depth, owner.path
            ),
        ));
        return;
    }

    match shape {
        TypeShape::Scalar {
            ..
        }
        | TypeShape::String {
            ..
        }
        | TypeShape::FieldPath => {}
        TypeShape::Object {
            class,
            reference,
        } => {
            if let Some(class) = class {
                // UInterface declarations are UClass objects too; object/class
                // references may legitimately point at an engine interface class.
                let _ = reference;
                validate_referenced_key(
                    class,
                    &[NominalKind::Class, NominalKind::Interface],
                    role,
                    owner,
                    member,
                    ctx,
                    diagnostics,
                );
            }
        }
        TypeShape::Struct {
            key,
            layout,
        } => {
            validate_referenced_key(
                key,
                &[NominalKind::Struct],
                role,
                owner,
                member,
                ctx,
                diagnostics,
            );
            if let Some(layout) = layout {
                validate_inline_layout(layout, owner, role, member, ctx, diagnostics);
            }
        }
        TypeShape::Enum {
            key,
            ..
        } => {
            validate_referenced_key(
                key,
                &[NominalKind::Enum],
                role,
                owner,
                member,
                ctx,
                diagnostics,
            );
        }
        TypeShape::Interface {
            key,
        } => {
            validate_referenced_key(
                key,
                &[NominalKind::Interface],
                role,
                owner,
                member,
                ctx,
                diagnostics,
            );
        }
        TypeShape::Delegate {
            key,
            ..
        } => {
            if let Some(key) = key {
                validate_referenced_key(
                    key,
                    &[NominalKind::Delegate],
                    role,
                    owner,
                    member,
                    ctx,
                    diagnostics,
                );
            }
        }
        TypeShape::Array {
            element,
        } => {
            validate_shape(
                &element.shape,
                role,
                owner,
                member,
                ctx,
                enforce_hash,
                depth + 1,
                container_depth + 1,
                diagnostics,
            );
        }
        TypeShape::Set {
            element,
        } => {
            if enforce_hash || !contains_unbindable(element, ctx) {
                validate_hash_position(element, role, owner, member, ctx, diagnostics);
            }
            validate_shape(
                &element.shape,
                role,
                owner,
                member,
                ctx,
                enforce_hash,
                depth + 1,
                container_depth + 1,
                diagnostics,
            );
        }
        TypeShape::Map {
            key,
            value,
        } => {
            if enforce_hash || !contains_unbindable(key, ctx) {
                validate_hash_position(key, role, owner, member, ctx, diagnostics);
            }
            validate_shape(
                &key.shape,
                role,
                owner,
                member,
                ctx,
                enforce_hash,
                depth + 1,
                container_depth + 1,
                diagnostics,
            );
            validate_shape(
                &value.shape,
                role,
                owner,
                member,
                ctx,
                enforce_hash,
                depth + 1,
                container_depth + 1,
                diagnostics,
            );
        }
        TypeShape::Optional {
            inner,
        } => {
            validate_shape(
                &inner.shape,
                role,
                owner,
                member,
                ctx,
                enforce_hash,
                depth + 1,
                container_depth,
                diagnostics,
            );
        }
        TypeShape::Unsupported {
            ..
        } => {}
    }
}

fn validate_hash_position(
    ty: &TypeRef,
    role: &str,
    owner: &TypeKey,
    member: Option<&str>,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if !supports_hash_position(&ty.shape, ctx) {
        diagnostics.push(IrDiagnostic::at_type(
            "unsupported_hash_position",
            ctx.source,
            owner,
            member,
            format!(
                "map key or set element in {role} on {} has no supported hash representation",
                owner.path
            ),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_referenced_key(
    key: &TypeKey,
    expected: &[NominalKind],
    role: &str,
    owner: &TypeKey,
    member: Option<&str>,
    ctx: &ValidationContext<'_>,
    diagnostics: &mut Vec<IrDiagnostic>,
) {
    if let Some(reason) = invalid_type_path(&key.path) {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_type_reference",
            ctx.source,
            owner,
            member,
            format!("{role} references '{}' with an invalid path: {reason}", key.path),
        ));
        return;
    }

    match ctx.known.get(&canonical_path(&key.path)) {
        None => diagnostics.push(IrDiagnostic::at_type(
            "unknown_type_reference",
            ctx.source,
            owner,
            member,
            format!(
                "{role} references '{}' which is neither defined nor declared in externalTypes; \
                 export the type or declare its external/dynamic origin explicitly",
                key.path
            ),
        )),
        Some(known) if !expected.contains(&known.kind) => diagnostics.push(IrDiagnostic::at_type(
            "type_reference_kind_mismatch",
            ctx.source,
            owner,
            member,
            format!(
                "{role} expects {expected:?} type '{}' but the snapshot defines it as {:?}",
                key.path, known.kind
            ),
        )),
        Some(_) => {}
    }
}

fn contains_unbindable(ty: &TypeRef, ctx: &ValidationContext<'_>) -> bool {
    match &ty.shape {
        TypeShape::Struct {
            key,
            layout,
        } => {
            if let Some(layout) = layout {
                return !layout.mirrorable;
            }
            ctx.known.get(&canonical_path(&key.path)).is_some_and(|known| {
                known.binding == Some(BindingStatus::MetadataOnly)
                    || !known.capabilities.value_param
            })
        }
        TypeShape::Array {
            element,
        }
        | TypeShape::Set {
            element,
        }
        | TypeShape::Optional {
            inner: element,
        } => contains_unbindable(element, ctx),
        TypeShape::Map {
            key,
            value,
        } => contains_unbindable(key, ctx) || contains_unbindable(value, ctx),
        _ => false,
    }
}

fn contains_unsupported(ty: &TypeRef) -> bool {
    match &ty.shape {
        TypeShape::Unsupported {
            ..
        } => true,
        TypeShape::Array {
            element,
        }
        | TypeShape::Set {
            element,
        }
        | TypeShape::Optional {
            inner: element,
        } => contains_unsupported(element),
        TypeShape::Map {
            key,
            value,
        } => contains_unsupported(key) || contains_unsupported(value),
        _ => false,
    }
}

fn shape_capabilities(shape: &TypeShape, ctx: &ValidationContext<'_>) -> TypeCapabilities {
    match shape {
        TypeShape::Scalar {
            ..
        }
        | TypeShape::String {
            ..
        }
        | TypeShape::Object {
            ..
        }
        | TypeShape::Array {
            ..
        }
        | TypeShape::Set {
            ..
        }
        | TypeShape::Map {
            ..
        }
        | TypeShape::Optional {
            ..
        } => TypeCapabilities::all(),
        TypeShape::Struct {
            key,
            ..
        }
        | TypeShape::Enum {
            key,
            ..
        }
        | TypeShape::Interface {
            key,
        } => ctx.capabilities_for_key(key),
        TypeShape::Delegate {
            key,
            ..
        } => key.as_ref().map_or_else(
            || TypeCapabilities::for_kind(NominalKind::Delegate),
            |key| ctx.capabilities_for_key(key),
        ),
        TypeShape::FieldPath => TypeCapabilities::none(),
        TypeShape::Unsupported {
            ..
        } => TypeCapabilities::all(),
    }
}

fn supports_hash_position(shape: &TypeShape, ctx: &ValidationContext<'_>) -> bool {
    match shape {
        TypeShape::Scalar {
            ..
        }
        | TypeShape::String {
            ..
        }
        | TypeShape::FieldPath => true,
        TypeShape::Object {
            reference,
            ..
        } => !matches!(reference, ObjectRefKind::Interface),
        TypeShape::Struct {
            key,
            ..
        }
        | TypeShape::Enum {
            key,
            ..
        }
        | TypeShape::Interface {
            key,
        } => ctx.capabilities_for_key(key).hashable,
        TypeShape::Delegate {
            ..
        }
        | TypeShape::Array {
            ..
        }
        | TypeShape::Set {
            ..
        }
        | TypeShape::Map {
            ..
        }
        | TypeShape::Optional {
            ..
        }
        | TypeShape::Unsupported {
            ..
        } => false,
    }
}

fn is_mirrorable_shape(shape: &TypeShape, ctx: &ValidationContext<'_>) -> bool {
    match shape {
        TypeShape::Scalar {
            ..
        }
        | TypeShape::Enum {
            ..
        } => true,
        TypeShape::Struct {
            key,
            layout,
        } => {
            if let Some(layout) = layout {
                return layout.mirrorable && inline_layout_complete(layout);
            }
            ctx.structs.get(&canonical_path(&key.path)).is_some_and(|structure| {
                structure.layout.as_ref().is_some_and(|layout| {
                    layout.mirrorable && layout_covers_fields(layout, &structure.fields)
                })
            })
        }
        TypeShape::String {
            ..
        }
        | TypeShape::Object {
            ..
        }
        | TypeShape::Interface {
            ..
        }
        | TypeShape::Delegate {
            ..
        }
        | TypeShape::FieldPath
        | TypeShape::Array {
            ..
        }
        | TypeShape::Set {
            ..
        }
        | TypeShape::Map {
            ..
        }
        | TypeShape::Optional {
            ..
        }
        | TypeShape::Unsupported {
            ..
        } => false,
    }
}

fn inline_layout_complete(layout: &LayoutProof) -> bool {
    if layout.size == 0
        || layout.align == 0
        || !layout.align.is_power_of_two()
        || layout.align > layout.size
        || layout.field_offsets.is_empty()
    {
        return false;
    }
    layout_entries_in_bounds(layout) && layout_ranges_are_disjoint(layout)
}

fn layout_covers_fields(layout: &LayoutProof, fields: &[StructFieldDef]) -> bool {
    if !inline_layout_complete(layout) && !fields.is_empty() {
        return false;
    }
    let mut names = HashSet::new();
    for offset in &layout.field_offsets {
        names.insert(offset.name.as_str());
    }
    fields.iter().all(|field| names.contains(field.name.as_str()))
}

fn layout_entries_in_bounds(layout: &LayoutProof) -> bool {
    layout.field_offsets.iter().all(|offset| {
        offset.size > 0
            && offset.offset.checked_add(offset.size).is_some_and(|end| end <= layout.size)
    })
}

fn layout_ranges_are_disjoint(layout: &LayoutProof) -> bool {
    let mut ranges: Vec<(u32, u32)> = layout
        .field_offsets
        .iter()
        .filter_map(|offset| offset.offset.checked_add(offset.size).map(|end| (offset.offset, end)))
        .collect();
    ranges.sort_unstable();
    ranges.windows(2).all(|pair| pair[1].0 >= pair[0].1)
}

fn integer_range(width: IntegerWidth) -> (i128, i128) {
    match width {
        IntegerWidth::Int8 => (i128::from(i8::MIN), i128::from(i8::MAX)),
        IntegerWidth::Uint8 => (0, i128::from(u8::MAX)),
        IntegerWidth::Int16 => (i128::from(i16::MIN), i128::from(i16::MAX)),
        IntegerWidth::Uint16 => (0, i128::from(u16::MAX)),
        IntegerWidth::Int32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
        IntegerWidth::Uint32 => (0, i128::from(u32::MAX)),
        IntegerWidth::Int64 => (i128::from(i64::MIN), i128::from(i64::MAX)),
        IntegerWidth::Uint64 => (0, i128::from(u64::MAX)),
    }
}

fn type_identity(def: &TypeDef) -> (&TypeKey, NominalKind, &'static str) {
    match def {
        TypeDef::Class(class) => (&class.key, NominalKind::Class, "class"),
        TypeDef::Struct(structure) => (&structure.key, NominalKind::Struct, "struct"),
        TypeDef::Enum(definition) => (&definition.key, NominalKind::Enum, "enum"),
        TypeDef::Interface(interface) => (&interface.key, NominalKind::Interface, "interface"),
        TypeDef::Delegate(delegate) => (&delegate.key, NominalKind::Delegate, "delegate"),
        TypeDef::Builtin(builtin) => (&builtin.key, NominalKind::Builtin, "builtin"),
    }
}

fn invalid_type_path(path: &str) -> Option<&'static str> {
    let Some(rest) = path.strip_prefix("/Script/") else {
        return Some("path must start with '/Script/'");
    };
    let Some((module, short)) = rest.split_once('.') else {
        return Some("path must be '/Script/Module.Type'");
    };
    if module.is_empty() || short.is_empty() {
        return Some("module and type name must not be empty");
    }
    if module.contains('/') || short.contains('.') {
        return Some("path has an unexpected separator");
    }
    None
}

fn invalid_identifier(name: &str) -> Option<&'static str> {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return Some("must not be empty");
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return Some("must start with an ASCII letter or '_'");
    }
    if !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
        return Some("may contain only ASCII letters, digits or '_'");
    }
    None
}

fn invalid_enum_variant_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("must not be empty");
    }
    let mut segments = name.split("::");
    let first = segments.next().unwrap_or_default();
    if let Some(reason) = invalid_identifier(first) {
        return Some(reason);
    }
    if let Some(second) = segments.next() {
        if let Some(reason) = invalid_identifier(second) {
            return Some(reason);
        }
        if segments.next().is_some() {
            return Some("may contain at most one '::' scope separator");
        }
    }
    None
}

fn check_member_name(
    name: &str,
    owner: &TypeKey,
    member: &str,
    source: &str,
    diagnostics: &mut Vec<IrDiagnostic>,
    allow_scope: bool,
) {
    let invalid = if allow_scope {
        invalid_enum_variant_name(name)
    } else {
        invalid_identifier(name)
    };
    if let Some(reason) = invalid {
        diagnostics.push(IrDiagnostic::at_type(
            "invalid_member_name",
            source,
            owner,
            Some(member),
            format!("member name {name:?} {reason}"),
        ));
    }
}

fn canonical_path(path: &str) -> String {
    path.to_ascii_lowercase()
}

/// Sort types, members, external declarations and diagnostics into a deterministic canonical order.
pub fn canonicalize(snapshot: &mut RurealSnapshot) {
    snapshot.types.sort_by(|left, right| {
        let left_key = type_identity(left).0;
        let right_key = type_identity(right).0;
        left_key
            .path
            .cmp(&right_key.path)
            .then_with(|| left_key.short_name.cmp(&right_key.short_name))
    });
    snapshot.external_types.sort_by(|left, right| {
        left.key
            .path
            .cmp(&right.key.path)
            .then_with(|| left.key.short_name.cmp(&right.key.short_name))
    });

    for def in &mut snapshot.types {
        match def {
            TypeDef::Class(class) => {
                class.interfaces.sort_by(|a, b| a.path.cmp(&b.path));
                class.properties.sort_by(|a, b| a.name.cmp(&b.name));
                class.functions.sort_by(|a, b| a.name.cmp(&b.name));
                for property in &mut class.properties {
                    canonicalize_property(property);
                }
                for function in &mut class.functions {
                    canonicalize_function(function);
                }
            }
            TypeDef::Struct(structure) => {
                if let Some(layout) = &mut structure.layout {
                    layout
                        .field_offsets
                        .sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| a.name.cmp(&b.name)));
                }
            }
            TypeDef::Enum(definition) => {
                definition
                    .variants
                    .sort_by(|a, b| a.value.cmp(&b.value).then_with(|| a.name.cmp(&b.name)));
            }
            TypeDef::Interface(interface) => {
                interface.functions.sort_by(|a, b| a.name.cmp(&b.name));
                for function in &mut interface.functions {
                    canonicalize_function(function);
                }
            }
            TypeDef::Delegate(delegate) => {
                for param in &mut delegate.params {
                    canonicalize_param(param);
                }
                if let Some(return_type) = &mut delegate.return_type {
                    canonicalize_param(return_type);
                }
            }
            TypeDef::Builtin(_) => {}
        }
    }

    if let Some(capabilities) = &mut snapshot.capabilities {
        capabilities.protocol.sort();
    }

    snapshot.diagnostics.sort_by(|a, b| {
        a.code
            .cmp(&b.code)
            .then_with(|| a.message.cmp(&b.message))
            .then_with(|| a.type_key.cmp(&b.type_key))
            .then_with(|| a.member.cmp(&b.member))
    });
}

fn canonicalize_property(property: &mut PropertyDef) {
    canonicalize_type_ref(&mut property.ty);
    if let Some(signature) = &mut property.delegate_signature {
        for param in &mut signature.params {
            canonicalize_param(param);
        }
        if let Some(return_type) = &mut signature.return_type {
            canonicalize_type_ref(return_type);
        }
    }
}

fn canonicalize_function(function: &mut FunctionDef) {
    for param in &mut function.params {
        canonicalize_param(param);
    }
    if let Some(return_type) = &mut function.return_type {
        canonicalize_param(return_type);
    }
}

fn canonicalize_param(param: &mut ParamDef) {
    canonicalize_type_ref(&mut param.ty);
}

fn canonicalize_type_ref(ty: &mut TypeRef) {
    match &mut ty.shape {
        TypeShape::Array {
            element,
        }
        | TypeShape::Set {
            element,
        }
        | TypeShape::Optional {
            inner: element,
        } => {
            canonicalize_type_ref(element);
        }
        TypeShape::Map {
            key,
            value,
        } => {
            canonicalize_type_ref(key);
            canonicalize_type_ref(value);
        }
        _ => {}
    }
}
