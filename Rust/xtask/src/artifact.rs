//! Cargo `compiler-artifact` 解析与产物选择。
//!
//! `stage` 不再按 profile 目录猜文件名，而是读取 `cargo build
//! --message-format=json` 的 `compiler-artifact` 消息，验证包名、目标类型、
//! profile、feature 与 target triple 后取实际产物。

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::Value;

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
    if let Some(triple) = expectation.target_triple {
        command.arg("--target").arg(triple);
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
    // 让构建脚本与本次发布哈希使用同一份 UHT 语料。
    command.env("RUREAL_REFLECTION_DIR", reflection_dir);
    command.env("RUREAL_PROJECT_ROOT", project_root);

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
    let debug_assertions = profile
        .and_then(|profile| profile.get("debug_assertions"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_test =
        profile.and_then(|profile| profile.get("test")).and_then(Value::as_bool).unwrap_or(false);
    if is_test || debug_assertions != !expectation.release {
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

    if let Some(triple) = expectation.target_triple
        && !paths.iter().any(|path| path_contains_component(path, triple))
    {
        return Ok(None);
    }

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

fn path_contains_component(path: &Path, component: &str) -> bool {
    path.components().any(|part| part.as_os_str().to_str() == Some(component))
}

fn features_contain(resolved: &[String], requested: &[String]) -> bool {
    requested.iter().all(|feature| {
        let leaf = feature.rsplit('/').next().unwrap_or(feature);
        resolved.iter().any(|candidate| candidate == feature || candidate == leaf)
    })
}
