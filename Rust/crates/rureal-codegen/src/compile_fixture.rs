//! Compiles generated bindings as a real Rust module without an Unreal Editor session.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

/// Compile a complete generated source tree (`src/lib.rs`, module entries and
/// per-type leaf files) against `rureal-core`.
pub fn compile_files(files: &[(String, String)]) -> Result<(), String> {
    compile_files_with_deps(files, &[])
}

/// Compile a source tree with additional path dependencies for hand-written
/// extension modules.
pub fn compile_files_with_deps(
    files: &[(String, String)],
    extra_dependencies: &[(&str, PathBuf)],
) -> Result<(), String> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = crate_dir
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "cannot locate the Rust workspace root".to_string())?;
    let nonce =
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_nanos());
    let sequence = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
    let directory = crate_dir
        .join("target")
        .join("rureal-generated-compile")
        .join(format!("{}-{nonce}-{sequence}", std::process::id()));
    let result = compile_tree_in(root, &directory, files, extra_dependencies);
    let _ = fs::remove_dir_all(&directory);
    result
}

fn compile_tree_in(
    root: &Path,
    directory: &Path,
    files: &[(String, String)],
    extra_dependencies: &[(&str, PathBuf)],
) -> Result<(), String> {
    let src = directory.join("src");
    fs::create_dir_all(&src)
        .map_err(|error| format!("cannot create {}: {error}", src.display()))?;
    for (relative, content) in files {
        let relative_path = Path::new(relative);
        if relative_path.is_absolute()
            || relative_path
                .components()
                .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
        {
            return Err(format!("invalid fixture source path: {relative}"));
        }
        let path = src.join(relative_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        fs::write(&path, content)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    }

    let mut manifest = format!(
        "[package]\nname = \"rureal-generated-compile\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\nrureal-core = {{ path = {:?} }}\n",
        root.join("crates").join("rureal-core")
    );
    for (name, path) in extra_dependencies {
        manifest.push_str(&format!("{name} = {{ path = {:?} }}\n", path));
    }
    manifest.push_str("\n[workspace]\n");
    fs::write(directory.join("Cargo.toml"), manifest)
        .map_err(|error| format!("cannot write fixture manifest: {error}"))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .arg("check")
        .arg("--quiet")
        .arg("--manifest-path")
        .arg(directory.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", directory.join("target"))
        .output()
        .map_err(|error| format!("cannot run cargo check: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "generated bindings do not compile:\n{}",
        diagnostics.replace(&directory.display().to_string(), "<fixture>")
    ))
}
