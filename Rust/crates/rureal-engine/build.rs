//! 从 UHT 反射 JSON 生成引擎绑定到 `OUT_DIR`。
//!
//! 生成结果不进入源码树；标准顺序为先由 UBT 写出反射 JSON，再由本脚本生成。

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    println!("cargo:rerun-if-env-changed=RUREAL_REFLECTION_DIR");
    println!("cargo:rerun-if-env-changed=RUREAL_PROJECT_ROOT");
    println!("cargo:rerun-if-env-changed=RUREAL_BUILD_GENERATION_TIMING_FILE");

    let reflection_dir = reflection_directory().unwrap_or_else(|| {
        panic!(
            "Rureal reflection JSON not found. Build the Unreal target first (UBT/UHT), \
             then retry cargo, or set RUREAL_REFLECTION_DIR to a directory containing \
             *.rureal.json."
        )
    });

    if !reflection_dir.is_dir() {
        panic!("Rureal reflection directory does not exist: {}", reflection_dir.display());
    }

    let mut inputs = 0usize;
    let entries = fs::read_dir(&reflection_dir).unwrap_or_else(|error| {
        panic!("cannot read Rureal reflection directory {}: {error}", reflection_dir.display())
    });
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| {
            panic!("cannot read Rureal reflection directory {}: {error}", reflection_dir.display())
        });
        let path = entry.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".rureal.json"))
        {
            inputs += 1;
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    println!("cargo:rerun-if-changed={}", reflection_dir.display());

    if inputs == 0 {
        panic!(
            "no *.rureal.json files under {}; build the Unreal target first",
            reflection_dir.display()
        );
    }

    let output_dir =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must provide OUT_DIR to build scripts"));
    let output = output_dir.join("generated.rs");
    let generation_started = Instant::now();
    let report = rureal_codegen::generate(&reflection_dir, &output).unwrap_or_else(|error| {
        panic!(
            "Rureal binding generation failed ({} -> {}): {error}",
            reflection_dir.display(),
            output.display()
        )
    });
    if let Some(path) = env::var_os("RUREAL_BUILD_GENERATION_TIMING_FILE") {
        let path = PathBuf::from(path);
        fs::write(&path, format!("{}\n", generation_started.elapsed().as_nanos())).unwrap_or_else(
            |error| panic!("cannot write build generation timing {}: {error}", path.display()),
        );
    }

    if report.changed {
        println!(
            "cargo:warning=rureal-engine generated {} class(es), {} struct(s), {} function(s) from {} file(s)",
            report.classes, report.structs, report.functions, inputs
        );
    }
}

fn reflection_directory() -> Option<PathBuf> {
    if let Some(directory) = env::var_os("RUREAL_REFLECTION_DIR") {
        return Some(PathBuf::from(directory));
    }

    let project_root =
        env::var_os("RUREAL_PROJECT_ROOT").map(PathBuf::from).or_else(find_project_root)?;
    Some(project_root.join("Intermediate").join("Rureal").join("Reflection"))
}

fn find_project_root() -> Option<PathBuf> {
    let mut directory = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);

    loop {
        if directory
            .read_dir()
            .ok()?
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "uproject"))
        {
            return Some(directory);
        }

        if !directory.pop() {
            return None;
        }
    }
}
