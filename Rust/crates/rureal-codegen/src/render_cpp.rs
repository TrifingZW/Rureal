//! 生成描述符表与编译期常量的 C++ 胶水源码。
//!
//! 输出按引擎目标与模块拆分；每个模块文件自包含 `<array>`/`<cstddef>`/
//! `<cstdint>` 依赖，可直接由 `RsGeneratedGlue.cpp` 通过目标级聚合文件包含。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rureal_ir::{
    IR_VERSION, NominalKind, RurealSnapshot, SCHEMA_VERSION, TypeCapabilities, TypeDef, TypeKey,
};
use rureal_sys::SCRIPT_ABI_VERSION;

use crate::fingerprint::{
    CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION, artifact_abi_fingerprint,
};
use crate::output::write_if_changed;

/// 生成的目标级聚合文件与模块胶水文件共用的文件名。
pub(crate) const GENERATED_GLUE_FILE: &str = "RurealGeneratedGlue.inl";

/// 单个反射分片中投影到 C++ 胶水所需的类型信息。
#[derive(Clone, Debug)]
pub(crate) struct GlueType {
    pub(crate) path: String,
    pub(crate) short_name: String,
    pub(crate) kind: NominalKind,
    pub(crate) capabilities: TypeCapabilities,
}

/// 单个快照的 C++ 胶水输入。
#[derive(Clone, Debug)]
pub(crate) struct GlueShard {
    pub(crate) source: String,
    pub(crate) fingerprint: String,
    pub(crate) target: String,
    pub(crate) target_type: String,
    pub(crate) module: String,
    pub(crate) types: Vec<GlueType>,
    pub(crate) external_paths: BTreeSet<String>,
}

/// 单个待写入文件的相对路径与内容。
#[derive(Clone, Debug)]
pub(crate) struct RenderedGlueFile {
    pub(crate) relative_path: PathBuf,
    pub(crate) content: String,
}

/// 标准导出布局 `.../Intermediate/Rureal/Reflection` 的胶水落到同级
/// `.../Intermediate/Rureal/Generated`；其它布局（测试或自定义反射目录）落到
/// `<reflection_dir>/Generated`，避免不同反射输入共享同一输出目录。
pub(crate) fn generated_root(reflection_dir: &Path) -> PathBuf {
    let standard_layout = reflection_dir
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("Reflection"))
        && reflection_dir
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("Rureal"))
        && reflection_dir
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("Intermediate"));
    if standard_layout && let Some(parent) = reflection_dir.parent() {
        return parent.join("Generated");
    }
    reflection_dir.join("Generated")
}

/// 写出目标聚合胶水与模块胶水；返回是否改写以及按路径排序的文件列表。
pub(crate) fn write_outputs(
    reflection_dir: &Path,
    shards: &[GlueShard],
    artifact_fingerprint: &str,
) -> Result<(bool, Vec<String>), String> {
    let glue_outputs = render_outputs(shards, artifact_fingerprint)?;
    let generated_root = generated_root(reflection_dir);
    let mut changed = false;
    let mut generated_cpp_glue = Vec::with_capacity(glue_outputs.len());
    let mut expected: BTreeSet<PathBuf> = BTreeSet::new();
    let mut target_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    for glue in &glue_outputs {
        let path = generated_root.join(&glue.relative_path);
        changed |= write_if_changed(&path, &glue.content)?;
        expected.insert(path);
        if let Some(target) = glue.relative_path.components().next() {
            target_dirs.insert(generated_root.join(target));
        }
        generated_cpp_glue.push(generated_root.join(&glue.relative_path).display().to_string());
    }
    for target_dir in target_dirs {
        if target_dir.is_dir() {
            changed |= cleanup_stale_glue(&target_dir, &expected)?;
        }
    }
    Ok((changed, generated_cpp_glue))
}

fn cleanup_stale_glue(directory: &Path, expected: &BTreeSet<PathBuf>) -> Result<bool, String> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return Ok(false),
    };
    let mut changed = false;
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            changed |= cleanup_stale_glue(&path, expected)?;
            if std::fs::read_dir(&path).is_ok_and(|mut entries| entries.next().is_none())
                && std::fs::remove_dir(&path).is_ok()
            {
                changed = true;
            }
        } else if path.file_name().and_then(|name| name.to_str()) == Some(GENERATED_GLUE_FILE)
            && !expected.contains(&path)
        {
            std::fs::remove_file(&path)
                .map_err(|error| format!("cannot remove stale glue {}: {error}", path.display()))?;
            changed = true;
        }
    }
    Ok(changed)
}

/// 从已验证快照提取 C++ 胶水数据；空引擎身份字段返回带来源的错误。
pub(crate) fn extract_shard(
    source: &str,
    fingerprint: &str,
    snapshot: &RurealSnapshot,
) -> Result<GlueShard, String> {
    validate_engine_component(source, "target", &snapshot.engine.target)?;
    validate_engine_component(source, "targetType", &snapshot.engine.target_type)?;
    validate_engine_component(source, "module", &snapshot.engine.module)?;

    let mut overrides = BTreeMap::new();
    if let Some(capabilities) = &snapshot.capabilities {
        for (path, capabilities) in &capabilities.types {
            overrides.insert(path.to_ascii_lowercase(), *capabilities);
        }
    }

    let mut types = Vec::with_capacity(snapshot.types.len());
    for definition in &snapshot.types {
        let (key, kind) = type_identity(definition);
        let capabilities = overrides
            .get(&key.path.to_ascii_lowercase())
            .copied()
            .unwrap_or_else(|| TypeCapabilities::for_kind(kind));
        types.push(GlueType {
            path: key.path.clone(),
            short_name: key.short_name.clone(),
            kind,
            capabilities,
        });
    }

    let external_paths = snapshot
        .external_types
        .iter()
        .map(|definition| definition.key.path.to_ascii_lowercase())
        .collect();

    Ok(GlueShard {
        source: source.to_owned(),
        fingerprint: fingerprint.to_owned(),
        target: snapshot.engine.target.clone(),
        target_type: snapshot.engine.target_type.clone(),
        module: snapshot.engine.module.clone(),
        types,
        external_paths,
    })
}

/// 按 `(engine.target, engine.module)` 分组并渲染模块胶水与目标聚合文件。
///
/// 返回的文件按相对路径排序，内容与输入文件顺序、JSON 成员顺序无关。
pub(crate) fn render_outputs(
    shards: &[GlueShard],
    artifact_fingerprint: &str,
) -> Result<Vec<RenderedGlueFile>, String> {
    let mut groups: BTreeMap<(String, String), GlueGroup> = BTreeMap::new();
    for shard in shards {
        validate_engine_component(&shard.source, "target", &shard.target)?;
        validate_engine_component(&shard.source, "targetType", &shard.target_type)?;
        validate_engine_component(&shard.source, "module", &shard.module)?;
        let group = groups.entry((shard.target.clone(), shard.module.clone())).or_default();
        group.target_type = shard.target_type.clone();
        group.shard_fingerprints.push(shard.fingerprint.clone());
        group.types.extend(shard.types.iter().cloned());
        group.external_paths.extend(shard.external_paths.iter().cloned());
    }

    if groups.is_empty() {
        return Ok(Vec::new());
    }

    let mut outputs = BTreeMap::<PathBuf, String>::new();
    let mut targets = BTreeMap::<String, Vec<(String, String)>>::new();
    let mut target_types = BTreeMap::<String, String>::new();

    for ((target, module), mut group) in groups {
        target_types.insert(target.clone(), group.target_type.clone());
        group.types.sort_by(|left, right| {
            left.path
                .cmp(&right.path)
                .then_with(|| left.short_name.cmp(&right.short_name))
                .then_with(|| kind_rank(left.kind).cmp(&kind_rank(right.kind)))
        });

        let safe_target = encode_path_component(&target);
        let safe_module = encode_path_component(&module);
        // 单分片沿用自身指纹；同一目标/模块的多个分片按排序后的分片指纹组合，
        // 与输入文件顺序无关；完整输入集指纹另由 artifact_fingerprint 承载。
        let module_fingerprint = artifact_abi_fingerprint(&group.shard_fingerprints);
        let content = render_module_file(
            &target,
            &module,
            &group.target_type,
            artifact_fingerprint,
            &module_fingerprint,
            &group.types,
            group.external_paths.len(),
        );
        outputs.insert(
            PathBuf::from(&safe_target).join(&safe_module).join(GENERATED_GLUE_FILE),
            content,
        );
        targets.entry(target).or_default().push((module, safe_module));
    }

    for (target, mut modules) in targets {
        modules.sort_by(|left, right| left.0.cmp(&right.0));
        let target_type = target_types.get(&target).map(String::as_str).unwrap_or_default();
        let safe_target = encode_path_component(&target);
        let content = render_target_aggregate(&target, target_type, artifact_fingerprint, &modules);
        outputs.insert(PathBuf::from(&safe_target).join(GENERATED_GLUE_FILE), content);
    }

    Ok(outputs
        .into_iter()
        .map(|(relative_path, content)| RenderedGlueFile {
            relative_path,
            content,
        })
        .collect())
}

#[derive(Default)]
struct GlueGroup {
    shard_fingerprints: Vec<String>,
    target_type: String,
    types: Vec<GlueType>,
    external_paths: BTreeSet<String>,
}

fn render_module_file(
    target: &str,
    module: &str,
    target_type: &str,
    artifact_fingerprint: &str,
    module_fingerprint: &str,
    types: &[GlueType],
    external_type_count: usize,
) -> String {
    let target_namespace = format!("RurealTarget{}", encode_cpp_identifier(target));
    let module_namespace = format!("RurealModule{}", encode_cpp_identifier(module));
    let guard = format!(
        "RUREAL_GENERATED_GLUE_{}_{}_INL",
        encode_preprocessor_hex(target),
        encode_preprocessor_hex(module)
    );

    let mut counts = [0usize; 6];
    for ty in types {
        counts[kind_rank(ty.kind)] += 1;
    }

    let mut output = String::new();
    writeln!(output, "// Auto-generated by rureal-codegen from Rureal IR; do not edit.")
        .expect("write to String");
    writeln!(output, "// abiFingerprint: {artifact_fingerprint}").expect("write to String");
    writeln!(output, "// Module ABI fingerprint: {module_fingerprint}").expect("write to String");
    writeln!(output, "#ifndef {guard}").expect("write to String");
    writeln!(output, "#define {guard}").expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "#include <array>").expect("write to String");
    writeln!(output, "#include <cstddef>").expect("write to String");
    writeln!(output, "#include <cstdint>").expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "namespace Rureal::Generated::{target_namespace}::{module_namespace}")
        .expect("write to String");
    writeln!(output, "{{").expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* TargetName = {};",
        cpp_string_literal(target)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* TargetType = {};",
        cpp_string_literal(target_type)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* ModuleName = {};",
        cpp_string_literal(module)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* RurealGeneratedAbiFingerprint = {};",
        cpp_string_literal(artifact_fingerprint)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* RurealGeneratedModuleAbiFingerprint = {};",
        cpp_string_literal(module_fingerprint)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* RurealGeneratedCodegenVersion = {};",
        cpp_string_literal(CODEGEN_VERSION)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::uint64_t RurealGeneratedSchemaVersion = {SCHEMA_VERSION}u;"
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::uint64_t RurealGeneratedIrVersion = {IR_VERSION}u;"
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::uint32_t RurealGeneratedHostAbiVersion = {HOST_ABI_VERSION}u;"
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::uint32_t RurealGeneratedDescriptorAbiVersion = {DESCRIPTOR_ABI_VERSION}u;"
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::uint32_t RurealGeneratedClassAbiVersion = {}u;",
        SCRIPT_ABI_VERSION as u32
    )
    .expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "    inline constexpr std::size_t ReflectedTypeCount = {}u;", types.len())
        .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::size_t ExternalTypeCount = {external_type_count}u;"
    )
    .expect("write to String");
    writeln!(output, "    inline constexpr std::size_t ClassCount = {}u;", counts[0])
        .expect("write to String");
    writeln!(output, "    inline constexpr std::size_t StructCount = {}u;", counts[1])
        .expect("write to String");
    writeln!(output, "    inline constexpr std::size_t EnumCount = {}u;", counts[2])
        .expect("write to String");
    writeln!(output, "    inline constexpr std::size_t InterfaceCount = {}u;", counts[3])
        .expect("write to String");
    writeln!(output, "    inline constexpr std::size_t DelegateCount = {}u;", counts[4])
        .expect("write to String");
    writeln!(output, "    inline constexpr std::size_t BuiltinCount = {}u;", counts[5])
        .expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "    enum class ENominalKind : std::uint8_t").expect("write to String");
    writeln!(output, "    {{").expect("write to String");
    writeln!(output, "        Class = 0,").expect("write to String");
    writeln!(output, "        Struct = 1,").expect("write to String");
    writeln!(output, "        Enum = 2,").expect("write to String");
    writeln!(output, "        Interface = 3,").expect("write to String");
    writeln!(output, "        Delegate = 4,").expect("write to String");
    writeln!(output, "        Builtin = 5,").expect("write to String");
    writeln!(output, "    }};").expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "    inline constexpr std::uint32_t TypeCapabilityHashable = 1u << 0;")
        .expect("write to String");
    writeln!(output, "    inline constexpr std::uint32_t TypeCapabilityValueParam = 1u << 1;")
        .expect("write to String");
    writeln!(output, "    inline constexpr std::uint32_t TypeCapabilityOutParam = 1u << 2;")
        .expect("write to String");
    writeln!(output, "    inline constexpr std::uint32_t TypeCapabilityConstRefParam = 1u << 3;")
        .expect("write to String");
    writeln!(output, "    inline constexpr std::uint32_t TypeCapabilityReturnValue = 1u << 4;")
        .expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "    struct FReflectedType").expect("write to String");
    writeln!(output, "    {{").expect("write to String");
    writeln!(output, "        const char* Path;").expect("write to String");
    writeln!(output, "        const char* ShortName;").expect("write to String");
    writeln!(output, "        ENominalKind Kind;").expect("write to String");
    writeln!(output, "        std::uint32_t CapabilityBits;").expect("write to String");
    writeln!(output, "    }};").expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::array<FReflectedType, {}> ReflectedTypes =",
        types.len()
    )
    .expect("write to String");
    if types.is_empty() {
        writeln!(output, "        {{}};").expect("write to String");
    } else {
        writeln!(output, "        {{{{").expect("write to String");
        for ty in types {
            writeln!(
                output,
                "            {{{}, {}, ENominalKind::{}, 0x{:02X}u}},",
                cpp_string_literal(&ty.path),
                cpp_string_literal(&ty.short_name),
                kind_cpp_name(ty.kind),
                capability_bits(ty.capabilities)
            )
            .expect("write to String");
        }
        writeln!(output, "        }}}};").expect("write to String");
    }
    writeln!(
        output,
        "    inline constexpr std::size_t ReflectedTypeArraySize = ReflectedTypes.size();"
    )
    .expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "    struct FCodecMetadataEntry").expect("write to String");
    writeln!(output, "    {{").expect("write to String");
    writeln!(output, "        const char* TypePath;").expect("write to String");
    writeln!(output, "        std::uint32_t CodecKind;").expect("write to String");
    writeln!(output, "        std::uint32_t Flags;").expect("write to String");
    writeln!(output, "    }};").expect("write to String");
    writeln!(
        output,
        "    // Reserved for future generated value codec metadata; intentionally empty in this pass."
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::array<FCodecMetadataEntry, 0> ValueCodecMetadata = {{}};"
    )
    .expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(
        output,
        "    static_assert(ReflectedTypeArraySize == ReflectedTypeCount, \"generated type table size mismatch\");"
    )
    .expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "#if defined(RUREAL_EXPECTED_HOST_ABI_VERSION)").expect("write to String");
    writeln!(
        output,
        "    static_assert(RurealGeneratedHostAbiVersion == static_cast<std::uint32_t>(RUREAL_EXPECTED_HOST_ABI_VERSION), \"generated glue host ABI version mismatch; regenerate bindings\");"
    )
    .expect("write to String");
    writeln!(output, "#endif").expect("write to String");
    writeln!(output, "#if defined(RUREAL_EXPECTED_CLASS_ABI_VERSION)").expect("write to String");
    writeln!(
        output,
        "    static_assert(RurealGeneratedClassAbiVersion == static_cast<std::uint32_t>(RUREAL_EXPECTED_CLASS_ABI_VERSION), \"generated glue class ABI version mismatch; regenerate bindings\");"
    )
    .expect("write to String");
    writeln!(output, "#endif").expect("write to String");
    writeln!(output, "#if defined(RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION)")
        .expect("write to String");
    writeln!(
        output,
        "    static_assert(RurealGeneratedDescriptorAbiVersion == static_cast<std::uint32_t>(RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION), \"generated glue descriptor ABI version mismatch; regenerate bindings\");"
    )
    .expect("write to String");
    writeln!(output, "#endif").expect("write to String");
    writeln!(output, "#if defined(RUREAL_EXPECTED_ABI_FINGERPRINT)").expect("write to String");
    writeln!(output, "    namespace Detail").expect("write to String");
    writeln!(output, "    {{").expect("write to String");
    writeln!(
        output,
        "        constexpr bool FingerprintEquals(const char* left, const char* right)"
    )
    .expect("write to String");
    writeln!(output, "        {{").expect("write to String");
    writeln!(output, "            while (*left != '\\0' && *right != '\\0')")
        .expect("write to String");
    writeln!(output, "            {{").expect("write to String");
    writeln!(output, "                if (*left != *right)").expect("write to String");
    writeln!(output, "                {{").expect("write to String");
    writeln!(output, "                    return false;").expect("write to String");
    writeln!(output, "                }}").expect("write to String");
    writeln!(output, "                ++left;").expect("write to String");
    writeln!(output, "                ++right;").expect("write to String");
    writeln!(output, "            }}").expect("write to String");
    writeln!(output, "            return *left == *right;").expect("write to String");
    writeln!(output, "        }}").expect("write to String");
    writeln!(output, "    }}").expect("write to String");
    writeln!(
        output,
        "    static_assert(Detail::FingerprintEquals(RurealGeneratedAbiFingerprint, RUREAL_EXPECTED_ABI_FINGERPRINT), \"generated glue ABI fingerprint mismatch; regenerate bindings\");"
    )
    .expect("write to String");
    writeln!(output, "#endif").expect("write to String");
    writeln!(output, "}}").expect("write to String");
    writeln!(output, "#endif").expect("write to String");
    output
}

fn render_target_aggregate(
    target: &str,
    target_type: &str,
    artifact_fingerprint: &str,
    modules: &[(String, String)],
) -> String {
    let guard = format!("RUREAL_GENERATED_GLUE_TARGET_{}_INL", encode_preprocessor_hex(target));
    let mut output = String::new();
    writeln!(output, "// Auto-generated by rureal-codegen from Rureal IR; do not edit.")
        .expect("write to String");
    writeln!(output, "// abiFingerprint: {artifact_fingerprint}").expect("write to String");
    writeln!(output, "#ifndef {guard}").expect("write to String");
    writeln!(output, "#define {guard}").expect("write to String");
    writeln!(output).expect("write to String");
    for (_, safe_module) in modules {
        writeln!(output, "#include \"{safe_module}/{GENERATED_GLUE_FILE}\"")
            .expect("write to String");
    }
    writeln!(output).expect("write to String");
    writeln!(output, "#include <array>").expect("write to String");
    writeln!(output, "#include <cstddef>").expect("write to String");
    writeln!(output).expect("write to String");
    writeln!(output, "namespace Rureal::Generated::ActiveTarget").expect("write to String");
    writeln!(output, "{{").expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* TargetName = {};",
        cpp_string_literal(target)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* TargetType = {};",
        cpp_string_literal(target_type)
    )
    .expect("write to String");
    writeln!(
        output,
        "    inline constexpr const char* RurealGeneratedAbiFingerprint = {};",
        cpp_string_literal(artifact_fingerprint)
    )
    .expect("write to String");
    writeln!(output, "    inline constexpr std::size_t ModuleCount = {}u;", modules.len())
        .expect("write to String");
    writeln!(
        output,
        "    inline constexpr std::array<const char*, {}> ModuleNames = {{{{",
        modules.len()
    )
    .expect("write to String");
    for (module, _) in modules {
        writeln!(output, "        {},", cpp_string_literal(module)).expect("write to String");
    }
    writeln!(output, "    }}}};").expect("write to String");
    writeln!(output, "}}").expect("write to String");
    writeln!(output, "#endif").expect("write to String");
    output
}

fn type_identity(definition: &TypeDef) -> (&TypeKey, NominalKind) {
    match definition {
        TypeDef::Class(class) => (&class.key, NominalKind::Class),
        TypeDef::Struct(structure) => (&structure.key, NominalKind::Struct),
        TypeDef::Enum(enumeration) => (&enumeration.key, NominalKind::Enum),
        TypeDef::Interface(interface) => (&interface.key, NominalKind::Interface),
        TypeDef::Delegate(delegate) => (&delegate.key, NominalKind::Delegate),
        TypeDef::Builtin(builtin) => (&builtin.key, NominalKind::Builtin),
    }
}

fn validate_engine_component(source: &str, field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!(
            "{source}: [invalid_engine_identity] engine.{field} must not be empty"
        ));
    }
    Ok(())
}

fn kind_rank(kind: NominalKind) -> usize {
    match kind {
        NominalKind::Class => 0,
        NominalKind::Struct => 1,
        NominalKind::Enum => 2,
        NominalKind::Interface => 3,
        NominalKind::Delegate => 4,
        NominalKind::Builtin => 5,
    }
}

fn kind_cpp_name(kind: NominalKind) -> &'static str {
    match kind {
        NominalKind::Class => "Class",
        NominalKind::Struct => "Struct",
        NominalKind::Enum => "Enum",
        NominalKind::Interface => "Interface",
        NominalKind::Delegate => "Delegate",
        NominalKind::Builtin => "Builtin",
    }
}

fn capability_bits(capabilities: TypeCapabilities) -> u32 {
    u32::from(capabilities.hashable)
        | (u32::from(capabilities.value_param) << 1)
        | (u32::from(capabilities.out_param) << 2)
        | (u32::from(capabilities.const_ref_param) << 3)
        | (u32::from(capabilities.return_value) << 4)
}

/// 文件系统路径组件编码：保留 ASCII 字母数字、`_`、`-`，其余字节转 `%XX`。
pub(crate) fn encode_path_component(component: &str) -> String {
    let mut encoded = String::with_capacity(component.len());
    for &byte in component.as_bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    if encoded.is_empty() {
        encoded.push_str("%00");
    }
    encoded
}

/// C++ 标识符组件编码：保留 ASCII 字母数字，其余字节转 `_XX`，避免 `__` 与保留标识符。
fn encode_cpp_identifier(component: &str) -> String {
    let mut encoded = String::with_capacity(component.len());
    for &byte in component.as_bytes() {
        if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "_{byte:02X}");
        }
    }
    if encoded.is_empty() {
        encoded.push_str("_00");
    }
    encoded
}

fn encode_preprocessor_hex(component: &str) -> String {
    let mut encoded = String::with_capacity(component.len() * 2);
    for &byte in component.as_bytes() {
        let _ = write!(encoded, "{byte:02X}");
    }
    encoded
}

fn cpp_string_literal(value: &str) -> String {
    let mut literal = String::with_capacity(value.len() + 2);
    literal.push('"');
    for &byte in value.as_bytes() {
        match byte {
            b'\\' => literal.push_str("\\\\"),
            b'"' => literal.push_str("\\\""),
            b'\n' => literal.push_str("\\n"),
            b'\r' => literal.push_str("\\r"),
            b'\t' => literal.push_str("\\t"),
            0x20..=0x7e => literal.push(char::from(byte)),
            _ => {
                let _ = write!(literal, "\\{byte:03o}");
            }
        }
    }
    literal.push('"');
    literal
}

/// 生成双引号包裹的 C++ 字符串字面量，非可打印 ASCII 使用三位八进制转义。
#[cfg(test)]
mod tests {
    use super::encode_path_component;

    #[test]
    fn path_component_encoding_matches_csharp_vectors() {
        for (input, expected) in [
            ("RurealExampleEditor", "RurealExampleEditor"),
            ("My Target", "My%20Target"),
            ("Módulo/名前", "M%C3%B3dulo%2F%E5%90%8D%E5%89%8D"),
            ("a%b", "a%25b"),
            ("", "%00"),
            ("A_B-c9", "A_B-c9"),
            ("x.y", "x%2Ey"),
            ("😀", "%F0%9F%98%80"),
        ] {
            assert_eq!(encode_path_component(input), expected, "{input:?}");
        }
    }
}
