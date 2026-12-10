//! Compiles generated bindings as a real Rust module without an Unreal Editor session.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

/// Compile a source module against the workspace's `rureal-core` crate.
pub fn compile_module(source: &str) -> Result<(), String> {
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
    let result = compile_in(root, &directory, source);
    let _ = fs::remove_dir_all(&directory);
    result
}

fn compile_in(root: &Path, directory: &Path, source: &str) -> Result<(), String> {
    let lib = directory.join("src");
    fs::create_dir_all(&lib)
        .map_err(|error| format!("cannot create {}: {error}", lib.display()))?;
    fs::write(lib.join("generated.rs"), source)
        .map_err(|error| format!("cannot write generated source: {error}"))?;
    fs::write(
        lib.join("lib.rs"),
        "#![deny(unsafe_op_in_unsafe_fn)]\ninclude!(\"generated.rs\");\n",
    )
    .map_err(|error| format!("cannot write fixture entry point: {error}"))?;
    let manifest = format!(
        "[package]\nname = \"rureal-generated-compile\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\nrureal-core = {{ path = {:?} }}\n\n[workspace]\n",
        root.join("crates").join("rureal-core")
    );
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
