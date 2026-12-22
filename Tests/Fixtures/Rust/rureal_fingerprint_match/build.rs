// 从当前 UE 目标生成的 C++ 胶水中读取宿主 ABI 指纹，使对照夹具始终对应当前宿主。
// stage 通过 RUREAL_PROJECT_ROOT / RUREAL_TARGET_NAME 传入目标上下文。

use std::env;
use std::fs;
use std::path::PathBuf;

const MARKER: &str = "const char* RurealGeneratedAbiFingerprint = \"";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for variable in [
        "RUREAL_PROJECT_ROOT",
        "RUREAL_TARGET_NAME",
        "RUREAL_TARGET_TYPE",
        "RUREAL_TARGET_CONFIGURATION",
        "RUREAL_TARGET_PLATFORM",
        "RUREAL_TARGET_ARCH",
    ] {
        println!("cargo:rerun-if-env-changed={variable}");
    }

    let project_root = env::var_os("RUREAL_PROJECT_ROOT")
        .map(PathBuf::from)
        .or_else(find_project_root)
        .expect("matching fingerprint fixture requires RUREAL_PROJECT_ROOT or a parent *.uproject");
    let target_name = env::var("RUREAL_TARGET_NAME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .expect("matching fingerprint fixture requires RUREAL_TARGET_NAME (stage sets it)");
    let glue = project_root
        .join("Intermediate")
        .join("Rureal")
        .join("Generated")
        .join(&target_name)
        .join("RurealGeneratedGlue.inl");
    if !glue.is_file() {
        panic!(
            "generated host glue not found: {}; build the Unreal target first",
            glue.display()
        );
    }
    println!("cargo:rerun-if-changed={}", glue.display());

    let text = fs::read_to_string(&glue)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", glue.display()));
    let fingerprint = extract_fingerprint(&text)
        .unwrap_or_else(|| panic!("no host ABI fingerprint in {}", glue.display()));
    assert!(
        fingerprint.starts_with("sha256:") && fingerprint.len() == 71,
        "unexpected host ABI fingerprint format: {fingerprint}"
    );
    println!("cargo:rustc-env=RUREAL_FIXTURE_ABI_FINGERPRINT={fingerprint}");
}

fn extract_fingerprint(text: &str) -> Option<String> {
    let start = text.find(MARKER)? + MARKER.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn find_project_root() -> Option<PathBuf> {
    let mut directory = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);
    loop {
        if directory.read_dir().ok()?.flatten().any(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "uproject")
        }) {
            return Some(directory);
        }
        if !directory.pop() {
            return None;
        }
    }
}
