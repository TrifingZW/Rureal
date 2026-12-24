//! Cargo `compiler-artifact` 解析与产物选择。
//!
//! `stage` 不再按 profile 目录猜文件名，而是读取 `cargo build
//! --message-format=json` 的 `compiler-artifact` 消息，验证包名、目标类型、
//! profile、feature 与 target triple 后取实际产物。

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::Value;

use crate::bindings;
use crate::identity::{self, BuildIdentity};
use crate::options::StageOptions;

/// 选择产物时需要的期望值。
pub struct ArtifactExpectation<'a> {
    pub package: &'a str,
    pub preferred_file_name: Option<&'a str>,
    pub features: &'a [String],
    pub release: bool,
    pub target_triple: Option<&'a str>,
}

/// 已通过校验的 Cargo 产物。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltArtifact {
    pub library_path: PathBuf,
    pub file_name: String,
    pub features: Vec<String>,
    pub fresh: bool,
}

/// 运行 Cargo 构建、流式转发诊断并返回选中的动态库。
pub fn build(
    options: &StageOptions,
    project_root: &Path,
    reflection_dir: &Path,
    identity: &BuildIdentity,
    expectation: &ArtifactExpectation<'_>,
) -> Result<BuiltArtifact, String> {
    let mut command = Command::new("cargo");
    command.arg("build").arg("--message-format=json");

    match &options.manifest {
        Some(manifest) => {
            if !manifest.is_file() {
                return Err(format!("crate manifest not found: {}", manifest.display()));
            }
            command.arg("--manifest-path").arg(manifest);
        }
        None => {
            let rust_workspace = project_root.join("Rust").join("Cargo.toml");
            if !rust_workspace.is_file() {
                return Err(format!("Rust workspace not found: {}", rust_workspace.display()));
            }
            command.arg("--manifest-path").arg(&rust_workspace);
        }
    }

    command.arg("--package").arg(expectation.package);
    if options.release() {
        command.arg("--release");
    }
    if options.offline {
        command.arg("--offline");
    }
    let triple = expectation.target_triple.ok_or("stage requires a resolved target triple")?;
    let output = bindings::cargo_target_dir(project_root, identity)?;
    command.arg("--target").arg(triple).arg("--target-dir").arg(output);
    bindings::apply_build_env(&mut command, identity, reflection_dir, project_root)?;
    if let Some(workspace) = bindings::workspace_dir(options, project_root)? {
        command.env(bindings::BINDINGS_WORKSPACE_ENV, workspace);
    }
    if let Some(features) = &options.features {
        command.arg("--features").arg(features);
    }

    // 脚本 crate 通过该环境变量分支处理仅编辑器行为，
    // 与 Unreal 目标中的 WITH_EDITOR 宏定义保持一致。
    command.env(
        "RUREAL_WITH_EDITOR",
        if options.editor() {
            "1"
        } else {
            "0"
        },
    );

    run_and_select(command, expectation)
}

fn run_and_select(
    mut command: Command,
    expectation: &ArtifactExpectation<'_>,
) -> Result<BuiltArtifact, String> {
    command.stdout(Stdio::piped()).stderr(Stdio::inherit());
    let mut child = command.spawn().map_err(|error| format!("failed to run cargo: {error}"))?;

    let artifacts = match read_messages(&mut child) {
        Ok(artifacts) => artifacts,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };

    let status = child.wait().map_err(|error| format!("failed to wait for cargo: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build failed with status {status}"));
    }

    select(&artifacts, expectation)
}

fn read_messages(child: &mut Child) -> Result<Vec<Value>, String> {
    let stdout = child.stdout.take().ok_or_else(|| "cargo stdout was not captured".to_string())?;
    let reader = BufReader::new(stdout);
    let mut artifacts = Vec::new();

    for line in reader.lines() {
        let line = line.map_err(|error| format!("cannot read cargo output: {error}"))?;
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(&line) {
            Ok(message) => match message.get("reason").and_then(Value::as_str) {
                Some("compiler-artifact") => artifacts.push(message),
                Some("compiler-message") => {
                    if let Some(rendered) = message
                        .get("message")
                        .and_then(|inner| inner.get("rendered"))
                        .and_then(Value::as_str)
                    {
                        eprint!("{rendered}");
                    }
                }
                _ => {}
            },
            Err(_) => println!("{line}"),
        }
    }

    Ok(artifacts)
}

/// 从 `compiler-artifact` 消息中选择匹配期望的动态库。
pub fn select(
    artifacts: &[Value],
    expectation: &ArtifactExpectation<'_>,
) -> Result<BuiltArtifact, String> {
    let target_name = expectation.package.replace('-', "_");
    let mut matches = Vec::new();
    let mut observed = Vec::new();

    for artifact in artifacts {
        if artifact.get("reason").and_then(Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        let target = artifact.get("target");
        let name = target
            .and_then(|target| target.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("<unknown>");
        let is_cdylib = target
            .and_then(|target| target.get("kind"))
            .and_then(Value::as_array)
            .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("cdylib")));
        observed.push(format!(
            "{name}{}",
            if is_cdylib {
                " (cdylib)"
            } else {
                ""
            }
        ));
        if is_cdylib && name == target_name {
            matches.push(artifact);
        }
    }

    if matches.is_empty() {
        let observed = if observed.is_empty() {
            "<none>".to_string()
        } else {
            observed.join(", ")
        };
        return Err(format!(
            "cargo did not report a cdylib artifact for '{}'; observed: {observed}. Refusing to guess a library path.",
            expectation.package
        ));
    }

    let mut selected: Option<(BuiltArtifact, bool)> = None;
    for artifact in matches {
        let Some(built) = artifact_matches(artifact, expectation)? else {
            continue;
        };
        let preferred = expectation.preferred_file_name.is_some_and(|name| {
            built.library_path.file_name().and_then(|value| value.to_str()) == Some(name)
        });
        let replace =
            selected.as_ref().is_none_or(|(_, best_preferred)| preferred && !best_preferred);
        if replace {
            selected = Some((built, preferred));
        }
    }

    selected.map(|(built, _)| built).ok_or_else(|| {
        format!(
            "cargo artifact for '{}' did not match profile (release={}), features {:?}, target triple {:?}, or expose a dynamic library",
            expectation.package,
            expectation.release,
            expectation.features,
            expectation.target_triple
        )
    })
}

fn artifact_matches(
    artifact: &Value,
    expectation: &ArtifactExpectation<'_>,
) -> Result<Option<BuiltArtifact>, String> {
    let profile = artifact.get("profile");
    let debug_assertions = profile.and_then(|p| p.get("debug_assertions")).and_then(Value::as_bool);
    let is_test = profile.and_then(|p| p.get("test")).and_then(Value::as_bool);
    if is_test != Some(false) || debug_assertions != Some(!expectation.release) {
        return Ok(None);
    }

    let features = artifact
        .get("features")
        .and_then(Value::as_array)
        .map(|values| {
            values.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !features_contain(&features, expectation.features) {
        return Ok(None);
    }

    let Some(paths) = artifact.get("filenames").and_then(Value::as_array) else {
        return Ok(None);
    };
    let paths = paths.iter().filter_map(Value::as_str).map(PathBuf::from).collect::<Vec<_>>();

    // 只看动态库自己的直接父目录。不能用同一消息里 PDB/import library 的路径证明 triple。
    let Some(library_path) = select_library_path(&paths, expectation.preferred_file_name) else {
        return Ok(None);
    };
    if !library_path.is_file() {
        return Ok(None);
    }

    let file_name = library_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid library file name: {}", library_path.display()))?
        .to_string();

    if let Some(triple) = expectation.target_triple {
        let platform = identity::platform_from_triple(triple)
            .ok_or_else(|| format!("unsupported target triple: {triple}"))?;
        let profile = if expectation.release {
            "release"
        } else {
            "debug"
        };
        if file_name != crate::stage::library_file_name_for(&platform, expectation.package)
            || !library_path.ends_with(Path::new(triple).join(profile).join(&file_name))
        {
            return Ok(None);
        }
    }

    Ok(Some(BuiltArtifact {
        library_path,
        file_name,
        features,
        fresh: artifact.get("fresh").and_then(Value::as_bool).unwrap_or(false),
    }))
}

fn select_library_path(paths: &[PathBuf], preferred: Option<&str>) -> Option<PathBuf> {
    if let Some(name) = preferred
        && let Some(path) = paths
            .iter()
            .find(|path| path.file_name().and_then(|value| value.to_str()) == Some(name))
        && is_dynamic_library(path)
    {
        return Some(path.clone());
    }
    paths.iter().find(|path| is_dynamic_library(path)).cloned()
}

fn is_dynamic_library(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension, "dll" | "dylib" | "so"))
}

/// 在投放前确认构建产物确实包含当前反射语料的 ABI 指纹（NUL 结尾）。
pub fn verify_embedded_fingerprint(bytes: &[u8], expected_fingerprint: &str) -> Result<(), String> {
    let expected = expected_fingerprint.trim();
    if expected.is_empty() {
        return Err("expected ABI fingerprint must not be empty".into());
    }
    let mut needle = expected.as_bytes().to_vec();
    needle.push(0);
    if bytes.windows(needle.len()).any(|window| window == needle.as_slice()) {
        Ok(())
    } else {
        Err(format!(
            "built dynamic library does not embed ABI fingerprint {expected}; refusing to deploy a stale or mismatched bindings artifact"
        ))
    }
}

/// 检查即将哈希、投放的同一份字节，而非仅相信扩展名或 Cargo 输出目录。
/// 仅支持小端 64 位单架构动态库；不把 universal Mach-O 或 ARM64EC 当成 ARM64。
pub fn verify_library(bytes: &[u8], identity: &BuildIdentity) -> Result<(), String> {
    fn word(bytes: &[u8], offset: usize) -> Option<u16> {
        Some(u16::from_le_bytes(bytes.get(offset..offset + 2)?.try_into().ok()?))
    }
    fn dword(bytes: &[u8], offset: usize) -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?))
    }
    let (pe, elf, macho) = match identity.arch.as_str() {
        "x86_64" => (0x8664, 62, 0x0100_0007),
        "arm64" => (0xaa64, 183, 0x0100_000c),
        other => return Err(format!("unsupported library architecture: {other}")),
    };
    let matches = match identity.platform.as_str() {
        "Win64" => {
            bytes.starts_with(b"MZ")
                && dword(bytes, 0x3c).and_then(|offset| bytes.get(offset as usize..)).is_some_and(
                    |header| {
                        header.starts_with(b"PE\0\0")
                            && word(header, 4) == Some(pe)
                            && word(header, 22).is_some_and(|flags| flags & 0x2000 != 0)
                            && word(header, 24) == Some(0x20b)
                    },
                )
        }
        "Linux" | "LinuxArm64" => {
            bytes.starts_with(b"\x7fELF\x02\x01")
                && word(bytes, 16) == Some(3)
                && word(bytes, 18) == Some(elf)
        }
        "Mac" => {
            dword(bytes, 0) == Some(0xfeed_facf)
                && dword(bytes, 4) == Some(macho)
                && dword(bytes, 12) == Some(6)
        }
        _ => false,
    };
    if !matches {
        return Err(format!(
            "dynamic library header does not match {}/{}",
            identity.platform, identity.arch
        ));
    }
    Ok(())
}

fn features_contain(resolved: &[String], requested: &[String]) -> bool {
    requested.iter().all(|feature| {
        let leaf = feature.rsplit('/').next().unwrap_or(feature);
        resolved.iter().any(|candidate| candidate == feature || candidate == leaf)
    })
}
