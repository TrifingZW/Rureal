//! 统一的目标选择、绑定工作区准备与部署前验证。
//!
//! `generate`、`stage`、`artifact`、`watch` 与编辑器热重载都从这里解析目标身份、
//! UHT 语料目录、绑定工作区位置和 ABI 指纹。目标级 Cargo 工作区是唯一受支持
//! 的生成链路；旧单文件 `generated.rs` 入口已在 P6 移除。

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::hash;
use crate::identity::{self, BuildIdentity, SchemaInfo};
use crate::options::StageOptions;
use crate::project::default_target;

/// 生成工作区的索引文件；同时是工作区完成的提交点。
pub const BINDINGS_INDEX_FILE: &str = "RurealBindings.json";
/// 进程环境中的显式隔离工作区根。
pub const BINDINGS_WORKSPACE_ENV: &str = "RUREAL_BINDINGS_WORKSPACE";

/// 一次已校验的目标选择与语料/工作区准备结果。
#[derive(Clone, Debug)]
pub struct PreparedBindings {
    pub identity: BuildIdentity,
    pub reflection_dir: PathBuf,
    pub schema: SchemaInfo,
    pub workspace_dir: Option<PathBuf>,
    pub fingerprint: String,
}

/// 解析构建身份的目标名；缺失时按项目与目标类型使用同一默认规则。
pub fn complete_identity(
    options: &StageOptions,
    project_root: &Path,
    module: &str,
) -> Result<BuildIdentity, String> {
    let mut options = options.clone();
    let mut identity = identity::resolve(&options, module)?;
    if identity.target_name.is_none() {
        let target_type = identity.target_type.as_deref().ok_or("missing UE target type")?;
        options.target_name = Some(default_target(project_root, target_type)?);
        identity = identity::resolve(&options, module)?;
    }
    Ok(identity)
}

/// 解析并校验当前目标的反射语料目录。
pub fn resolve_reflection_dir(
    project_root: &Path,
    identity: &BuildIdentity,
) -> Result<PathBuf, String> {
    if let Some(value) = env::var_os("RUREAL_REFLECTION_DIR").filter(|value| !value.is_empty()) {
        let directory = std::path::absolute(value).map_err(|error| error.to_string())?;
        if !directory.is_dir() {
            return Err(format!(
                "RUREAL_REFLECTION_DIR is set to a missing directory: {}; refusing to fall back to another corpus",
                directory.display()
            ));
        }
        return Ok(directory);
    }

    let directory = project_root.join("Intermediate/Rureal/Reflection");
    let targets = directory.join("Targets");
    // 目标级发布一旦启用，缺当前目标不能退回共享目录。旧 Exporter 仍写共享目录，
    // 只能串行使用；可通过 RUREAL_REFLECTION_DIR 显式绑定外部发布的语料。
    if targets.try_exists().map_err(|error| error.to_string())? {
        let corpus = targets
            .join(&identity.platform)
            .join(&identity.arch)
            .join(identity.target_name.as_deref().ok_or("missing UE target name")?)
            .join(&identity.configuration)
            .join(identity.target_type.as_deref().ok_or("missing UE target type")?);
        if !corpus.join(identity::SCHEMA_IDENTITY_FILE).is_file() {
            return Err(format!("missing target-specific UHT identity under {}", corpus.display()));
        }
        return Ok(corpus);
    }
    if !directory.is_dir() {
        return Err(format!(
            "UHT reflection corpus not found: {}; build the Unreal target first",
            directory.display()
        ));
    }
    Ok(directory)
}

/// 绑定工作区根：显式参数优先，其次环境变量；均未提供时返回 `None`，
/// 由脚本清单中的 `ue` 依赖路径隐式引用默认工作区。
pub fn workspace_dir(
    options: &StageOptions,
    _project_root: &Path,
) -> Result<Option<PathBuf>, String> {
    let explicit = options.bindings_workspace.clone().or_else(|| {
        env::var_os(BINDINGS_WORKSPACE_ENV).filter(|value| !value.is_empty()).map(PathBuf::from)
    });
    match explicit {
        Some(path) => {
            let path = std::path::absolute(&path)
                .map_err(|error| format!("invalid bindings workspace path: {error}"))?;
            if path.as_os_str().is_empty() {
                return Err("bindings workspace path must not be empty".into());
            }
            Ok(Some(path))
        }
        None => Ok(None),
    }
}

/// 默认开发目标工作区；`cargo xtask generate` 未指定 `--output` 时使用。
pub fn default_workspace_dir(project_root: &Path) -> PathBuf {
    project_root.join("Intermediate").join("Rureal").join("Bindings")
}

/// 目标级 Cargo 输出目录；保持旧布局以复用既有增量缓存。
/// 若目录已存在（例如通过 NTFS 目录联接指向更短路径），解析到实际路径再交给
/// Cargo：新工作区长包名在 Windows 上可能使 MSVC link.exe 的输入路径超过 260 字符。
pub fn cargo_target_dir(project_root: &Path, identity: &BuildIdentity) -> Result<PathBuf, String> {
    let target = identity.target_name.as_deref().ok_or("stage requires a UE target name")?;
    let kind = identity.target_type.as_deref().ok_or("stage requires a UE target type")?;
    let configured = project_root
        .join("Intermediate/Rureal/Cargo")
        .join(target)
        .join(kind)
        .join(&identity.configuration);
    if configured.exists() {
        let resolved = fs::canonicalize(&configured).map_err(|error| {
            format!("cannot resolve Cargo target directory {}: {error}", configured.display())
        })?;
        let resolved = strip_windows_verbatim_prefix(resolved);
        let short = shorten_windows_target_dir(resolved.clone());
        if short != resolved || resolved.as_os_str().len() <= 80 {
            return Ok(short);
        }
    }
    if configured.as_os_str().len() > 80 {
        let key = format!(
            "{}|{}|{}|{}|{}|{}",
            target,
            kind,
            identity.configuration,
            identity.platform,
            identity.arch,
            identity.profile
        );
        let digest = crate::hash::digest_hex(key.as_bytes());
        return Ok(project_root
            .join("Intermediate/Rureal/Cargo")
            .join(format!("t-{}", &digest[..12])));
    }
    Ok(configured)
}

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(text) = path.to_str()
            && let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(rest);
        }
    }
    path
}

/// 长工作区包名会追加约 170 字节的 `debug/build/<package>/<hash>/out/libr....rlib`
/// 后缀；当目标目录根偏长时改用 Windows 8.3 短路径，避免 link.exe 超过 MAX_PATH。
fn shorten_windows_target_dir(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if path.as_os_str().len() > 80
            && let Some(short) = windows_short_path(&path)
            && short.as_os_str().len() < path.as_os_str().len()
        {
            return short;
        }
    }
    path
}

#[cfg(windows)]
fn windows_short_path(path: &Path) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    unsafe extern "system" {
        fn GetShortPathNameW(
            long_path: *const u16,
            short_path: *mut u16,
            buffer_length: u32,
        ) -> u32;
    }

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated; size query permits a null output buffer.
    let required = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if required == 0 {
        return None;
    }
    let mut buffer = vec![0u16; required as usize];
    // SAFETY: the buffer length matches the size just returned by the API.
    let written = unsafe { GetShortPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), required) };
    if written == 0 || written >= required {
        return None;
    }
    buffer.truncate(written as usize);
    Some(PathBuf::from(OsString::from_wide(&buffer)))
}

/// 把统一解析出的目标身份写入 `cargo`/构建脚本环境。
pub fn apply_build_env(
    command: &mut std::process::Command,
    identity: &BuildIdentity,
    reflection_dir: &Path,
    project_root: &Path,
) -> Result<(), String> {
    let target = identity.target_name.as_deref().ok_or("stage requires a UE target name")?;
    let kind = identity.target_type.as_deref().ok_or("stage requires a UE target type")?;
    command.env("RUREAL_TARGET_NAME", target);
    command.env("RUREAL_TARGET_TYPE", kind);
    command.env("RUREAL_TARGET_CONFIGURATION", &identity.configuration);
    command.env("RUREAL_TARGET_PLATFORM", &identity.platform);
    command.env("RUREAL_TARGET_ARCH", &identity.arch);
    if let Some(build_id) = &identity.ue_build_id {
        command.env("RUREAL_UE_BUILD_ID", build_id);
    }
    command.env("RUREAL_REFLECTION_DIR", reflection_dir);
    command.env("RUREAL_PROJECT_ROOT", project_root);
    Ok(())
}

/// 解析目标身份、语料、可选的已准备工作区以及（按需）ABI 指纹。
/// 工作区模式在解析脚本 Cargo 图前调用，未准备好的工作区会直接拒绝。
pub fn prepare(options: &StageOptions, project_root: &Path) -> Result<PreparedBindings, String> {
    let identity = complete_identity(options, project_root, "bindings")?;
    let reflection_dir = resolve_reflection_dir(project_root, &identity)?;
    let schema = identity::collect_schema(&reflection_dir)?;
    identity::verify_corpus_identity(&reflection_dir, &identity, &schema)?;
    if let Some(expected) = &options.schema_hash {
        identity::verify_schema_hash(expected, &schema.hash)?;
    }
    let workspace_dir = workspace_dir(options, project_root)?;
    let fingerprint = rureal_codegen::corpus_abi_fingerprint(&reflection_dir)?;
    if let Some(directory) = &workspace_dir {
        verify_workspace_prepared(directory, &identity, &schema, Some(fingerprint.as_str()))?;
    }
    if let Some(expected) = &options.expected_abi_fingerprint {
        verify_expected_fingerprint("running host", expected, &fingerprint)?;
    }
    Ok(PreparedBindings {
        identity,
        reflection_dir,
        schema,
        workspace_dir,
        fingerprint,
    })
}

/// 比较两个 ABI 指纹，拒绝空值、大小写/前缀不一致之外的任何差异。
pub fn verify_expected_fingerprint(
    source: &str,
    expected: &str,
    actual: &str,
) -> Result<(), String> {
    let expected = expected.trim();
    let actual = actual.trim();
    if expected.is_empty() || actual.is_empty() {
        return Err(format!(
            "{source} ABI fingerprint is empty (expected {expected:?}, built {actual:?}); rebuild the UE target and restage"
        ));
    }
    if !expected.eq_ignore_ascii_case(actual) {
        return Err(format!(
            "{source} ABI fingerprint mismatch: expected {expected}, built {actual}. \
             The host and script bindings are stale; rebuild the UE target before restaging or hot reload."
        ));
    }
    Ok(())
}

/// 校验已生成的绑定工作区确实对应当前目标、快照和受管文件。
pub fn verify_workspace_prepared(
    workspace: &Path,
    identity: &BuildIdentity,
    schema: &SchemaInfo,
    expected_fingerprint: Option<&str>,
) -> Result<(), String> {
    if !workspace.is_dir() {
        return Err(format!(
            "bindings workspace not found: {}; run `cargo xtask generate --output {}` after building the UE target",
            workspace.display(),
            workspace.display()
        ));
    }
    for relative in
        ["Cargo.toml", "bindings/Cargo.toml", "bindings/src/abi.rs", BINDINGS_INDEX_FILE]
    {
        let path = workspace.join(relative);
        if !path.is_file() {
            return Err(format!(
                "bindings workspace is not prepared: missing {relative} under {}; run `cargo xtask generate --output {}`",
                workspace.display(),
                workspace.display()
            ));
        }
    }
    let index_path = workspace.join(BINDINGS_INDEX_FILE);
    let text = fs::read_to_string(&index_path)
        .map_err(|error| format!("cannot read {}: {error}", index_path.display()))?;
    let index: Value = serde_json::from_str(&text)
        .map_err(|error| format!("{}: invalid JSON: {error}", index_path.display()))?;
    let source = index_path.display().to_string();

    let snapshot_hash = index
        .get("snapshotHash")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{source}: missing 'snapshotHash'"))?;
    if !snapshot_hash.eq_ignore_ascii_case(&schema.hash) {
        return Err(format!(
            "{source}: snapshotHash {snapshot_hash} does not match the current reflection corpus {}; regenerate the bindings workspace",
            schema.hash
        ));
    }

    let identity_value = index
        .get("identity")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{source}: missing 'identity'"))?;
    let field = |name: &str| -> Result<&str, String> {
        identity_value
            .get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{source}: identity is missing '{name}'"))
    };
    let expected_target = identity.target_name.as_deref().ok_or("missing UE target name")?;
    let expected_type = identity.target_type.as_deref().ok_or("missing UE target type")?;
    let checks = [
        ("target", expected_target, field("target")?),
        ("targetType", expected_type, field("targetType")?),
        ("configuration", identity.configuration.as_str(), field("configuration")?),
        ("platform", identity.platform.as_str(), field("platform")?),
    ];
    for (name, expected, actual) in checks {
        if expected != actual {
            return Err(format!(
                "{source}: bindings workspace target mismatch for {name}: expected '{expected}', workspace has '{actual}'; regenerate for this target"
            ));
        }
    }
    if identity::normalize_arch(field("architecture")?)? != identity.arch.as_str() {
        return Err(format!(
            "{source}: bindings workspace architecture mismatch: expected {}, workspace has '{}'",
            identity.arch,
            field("architecture")?
        ));
    }

    let abi = index
        .get("abiFingerprint")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{source}: missing 'abiFingerprint'"))?;
    if let Some(expected) = expected_fingerprint {
        verify_expected_fingerprint("bindings workspace", expected, abi)?;
    }

    let files = index
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{source}: missing 'files'"))?;
    for (relative, digest_value) in files {
        let digest = digest_value
            .as_str()
            .ok_or_else(|| format!("{source}: file '{relative}' has non-string digest"))?;
        let safe = safe_relative_path(relative)
            .ok_or_else(|| format!("{source}: invalid managed path '{relative}'"))?;
        let path = workspace.join(safe);
        let bytes = fs::read(&path).map_err(|error| {
            format!(
                "{source}: managed file '{relative}' is missing or unreadable ({error}); regenerate the bindings workspace"
            )
        })?;
        let actual = format!("sha256:{}", hash::digest_hex(&bytes));
        if !actual.eq_ignore_ascii_case(digest) {
            return Err(format!(
                "{source}: managed file '{relative}' digest mismatch (expected {digest}, got {actual}); regenerate the bindings workspace"
            ));
        }
    }
    Ok(())
}

/// 拒绝绝对路径、父目录和反斜杠，保证索引清理/校验只触达工作区内文件。
pub fn safe_relative_path(relative: &str) -> Option<PathBuf> {
    if relative.is_empty() || relative.contains('\\') || relative.contains(':') {
        return None;
    }
    let path = Path::new(relative);
    if path.is_absolute() {
        return None;
    }
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => output.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(output)
}
