//! P1 §6.2 手写扩展边界与两个手写枚举/旧 API 差异对照。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_files_with_deps;
use rureal_codegen::{HandwrittenExtension, generate_split_files};
use serde_json::Value;

use common::{
    class, field, property, scalar, snapshot, struct_type, structure, structure_with_alignment,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.0.join(path)
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch(label: &str) -> Scratch {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("rureal-codegen-p1-ext").join(
            format!("{label}-{}-{}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::Relaxed)),
        );
    fs::create_dir_all(&directory).expect("create scratch directory");
    Scratch(directory)
}

fn write_reflection(directory: &Path, shard: &Value) {
    let reflection = directory.join("Reflection");
    fs::create_dir_all(&reflection).expect("create reflection directory");
    fs::write(reflection.join("CoreUObject.rureal.json"), shard.to_string())
        .expect("write reflection shard");
    common::write_manifest(&reflection);
}

fn read_tree(root: &Path) -> Vec<(String, String)> {
    fn visit(root: &Path, current: &Path, output: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(current)
            .expect("read generated directory")
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                visit(root, &path, output);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .expect("relative path")
                    .to_string_lossy()
                    .replace('\\', "/");
                output.push((relative, fs::read_to_string(&path).expect("read generated file")));
            }
        }
    }
    let mut files = Vec::new();
    visit(root, root, &mut files);
    files
}

fn engine_source(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("rureal-engine")
        .join("src")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn geometry_snapshot() -> Value {
    snapshot(vec![
        class(
            "UPlaneHolder",
            "/Script/CoreUObject.PlaneHolder",
            vec![property("Plane", struct_type("/Script/CoreUObject.Plane"))],
            Vec::new(),
        ),
        structure_with_alignment(
            "FPlane",
            "/Script/CoreUObject.Plane",
            16,
            vec![
                field("X", scalar("Double")),
                field("Y", scalar("Double")),
                field("Z", scalar("Double")),
                field("W", scalar("Double")),
            ],
        ),
        structure(
            "FVector",
            "/Script/CoreUObject.Vector",
            vec![
                field("X", scalar("Double")),
                field("Y", scalar("Double")),
                field("Z", scalar("Double")),
            ],
        ),
    ])
}

#[test]
fn real_plane_written_extension_composes_with_generated_definition() {
    let directory = scratch("plane");
    write_reflection(&directory, &geometry_snapshot());
    let output = directory.join("generated");
    let extensions = vec![
        HandwrittenExtension {
            module: "CoreUObject".to_string(),
            name: "plane_ext".to_string(),
            path: "extensions/plane.rs".to_string(),
        },
        HandwrittenExtension {
            module: "CoreUObject".to_string(),
            name: "vector_ext".to_string(),
            path: "extensions/plane_support.rs".to_string(),
        },
    ];
    let report = generate_split_files(&directory.join("Reflection"), &output, &extensions)
        .expect("split generation with handwritten extensions");
    assert!(report.type_files.iter().any(|entry| entry.rust_name == "FPlane"));
    let plane_file =
        report.type_files.iter().find(|entry| entry.rust_name == "FPlane").expect("FPlane mapped");
    assert_eq!(plane_file.file, "core_uobject/plane.rs");

    let generated_plane =
        fs::read_to_string(output.join(&plane_file.file)).expect("read generated FPlane");
    assert!(generated_plane.contains("pub struct FPlane"));
    assert!(generated_plane.contains("#[repr(C, align(16))]"));
    // 手写 plane.rs 提供 RurealValue；生成定义不得重复实现。
    assert!(!generated_plane.contains("RurealValue for FPlane"));
    assert!(!generated_plane.contains("StructSync for FPlane"));
    assert!(!generated_plane.contains("ScriptStructInfo for FPlane"));

    let module_source = fs::read_to_string(output.join("core_uobject.rs")).expect("module source");
    assert!(module_source.contains("#[path = \"extensions/plane.rs\"]"));
    assert!(module_source.contains("mod plane_ext;"));
    assert!(module_source.contains("mod plane;"));
    assert!(module_source.contains("pub use plane::FPlane;"));

    let extensions_dir = output.join("extensions");
    fs::create_dir_all(&extensions_dir).expect("create extensions dir");
    fs::write(extensions_dir.join("plane.rs"), engine_source("plane.rs"))
        .expect("copy real handwritten plane.rs");
    fs::write(
        extensions_dir.join("plane_support.rs"),
        "//! Minimal hand-written vector operations used by the real plane extension.\n\
         use crate::FVector;\n\
         impl FVector {\n\
             pub const fn new(x: f64, y: f64, z: f64) -> Self { Self { x, y, z } }\n\
             pub fn dot(self, other: Self) -> f64 { self.x * other.x + self.y * other.y + self.z * other.z }\n\
             pub fn length(self) -> f64 { self.dot(self).sqrt() }\n\
             pub fn normalized(self) -> Self { let l = self.length(); if l > f64::EPSILON { Self::new(self.x / l, self.y / l, self.z / l) } else { Self::new(0.0, 0.0, 0.0) } }\n\
         }\n",
    )
    .expect("write vector support extension");

    let files = read_tree(&output);
    let rureal_sys = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("rureal-sys");
    compile_files_with_deps(&files, &[("rureal-sys", rureal_sys)])
        .expect("generated split layout plus real plane.rs compiles");
}

#[test]
fn handwritten_enum_contracts_and_generated_call_gaps_are_explicit() {
    let input = engine_source("input.rs");
    let hit_result = engine_source("hit_result.rs");

    // EInputActionValueType: handwritten repr(u8) enum, from_i32 with None for unknown values.
    // 显式区分可失败转换：不生成/不提供无检查的 from_raw，生成调用使用 from_i32/raw。
    assert!(input.contains("#[repr(u8)]"));
    assert!(input.contains("pub enum EInputActionValueType"));
    assert!(input.contains("Boolean = 0"));
    assert!(input.contains("Axis1D = 1"));
    assert!(input.contains("Axis2D = 2"));
    assert!(input.contains("Axis3D = 3"));
    assert!(input.contains("pub const fn from_i32(value: i32) -> Option<Self>"));
    assert!(input.contains("pub const fn try_from_raw(raw: u8) -> Option<Self>"));
    assert!(input.contains("pub const fn raw(self) -> u8"));
    assert!(input.contains("_ => None"));
    assert!(!input.contains("pub const fn from_raw"));
    assert!(
        input.contains("impl rureal_core::script::value::RurealValue for EInputActionValueType")
    );
    assert!(
        input.contains("impl rureal_core::script::value::ScriptEnum for EInputActionValueType")
    );
    assert!(input.contains("impl rureal_core::script::types::ScriptArg for EInputActionValueType"));
    assert!(
        input.contains(
            "impl rureal_core::script::types::ScriptFrameValue for EInputActionValueType"
        )
    );

    // ETraceTypeQuery: handwritten i32 newtype with VISIBILITY/CAMERA/new/index and
    // 与生成调用兼容的 from_raw/raw 开放往返。
    assert!(hit_result.contains("pub struct ETraceTypeQuery(pub i32);"));
    assert!(hit_result.contains("pub const VISIBILITY: Self = Self(0);"));
    assert!(hit_result.contains("pub const CAMERA: Self = Self(1);"));
    assert!(hit_result.contains("pub const fn new(index: i32) -> Self"));
    assert!(hit_result.contains("pub const fn index(self) -> i32"));
    assert!(hit_result.contains("pub const fn from_raw(raw: i32) -> Self"));
    assert!(hit_result.contains("pub const fn raw(self) -> i32"));
    assert!(
        hit_result.contains("impl rureal_core::script::value::RurealValue for ETraceTypeQuery")
    );

    // Generated wrapper for an open enum preserves unknown values and offers the
    // raw conversion required by generated calls.
    let directory = scratch("enum-gap");
    let shard = snapshot(vec![
        common::enumeration(
            "EInputActionValueType",
            "/Script/EnhancedInput.EInputActionValueType",
            "UInt8",
            false,
            vec![
                common::variant("EInputActionValueType::Boolean", 0),
                common::variant("EInputActionValueType::Axis1D", 1),
                common::variant("EInputActionValueType::Axis2D", 2),
                common::variant("EInputActionValueType::Axis3D", 3),
            ],
        ),
        common::enumeration(
            "ETraceTypeQuery",
            "/Script/Engine.ETraceTypeQuery",
            "Int32",
            false,
            vec![common::variant("TraceTypeQuery1", 0), common::variant("TraceTypeQuery2", 1)],
        ),
    ]);
    write_reflection(&directory, &shard);
    let output = directory.join("generated");
    let report = generate_split_files(&directory.join("Reflection"), &output, &[])
        .expect("enum split generation");
    let generated_input = report
        .type_files
        .iter()
        .find(|entry| entry.rust_name == "EInputActionValueType")
        .map(|entry| fs::read_to_string(output.join(&entry.file)).expect("read enum file"))
        .expect("EInputActionValueType generated");
    assert!(generated_input.contains("pub struct EInputActionValueType(pub u8);"));
    assert!(generated_input.contains("pub const fn from_raw(raw: u8) -> Self"));
    assert!(generated_input.contains("pub const fn raw(self) -> u8"));
    assert!(generated_input.contains("impl rureal_core::script::value::ScriptEnum"));
    assert!(generated_input.contains("impl rureal_core::script::types::ScriptArg"));
    assert!(generated_input.contains("impl rureal_core::script::types::ScriptFrameValue"));
    assert!(generated_input.contains("is_known"));
    assert!(generated_input.contains("matches!(self.0, 0 | 1 | 2 | 3)"));
    assert!(generated_input.contains("fn from_i64(value: i64) -> Option<Self>"));
    assert!(generated_input.contains("Some(Self::from_raw(value as u8))"));

    let generated_query = report
        .type_files
        .iter()
        .find(|entry| entry.rust_name == "ETraceTypeQuery")
        .map(|entry| fs::read_to_string(output.join(&entry.file)).expect("read enum file"))
        .expect("ETraceTypeQuery generated");
    assert!(generated_query.contains("pub struct ETraceTypeQuery(pub i32);"));
    assert!(generated_query.contains("pub const fn from_raw(raw: i32) -> Self"));
    assert!(generated_query.contains("pub const TraceTypeQuery1: Self = Self(0);"));
    assert!(generated_query.contains("impl rureal_core::script::value::ScriptEnum"));
}

#[test]
fn handwritten_extension_paths_are_relative_and_validated() {
    let directory = scratch("extension-path");
    write_reflection(&directory, &geometry_snapshot());
    let output = directory.join("generated");
    let extensions = vec![HandwrittenExtension {
        module: "CoreUObject".to_string(),
        name: "plane_ext".to_string(),
        path: "extensions/plane.rs".to_string(),
    }];
    generate_split_files(&directory.join("Reflection"), &output, &extensions)
        .expect("split generation");
    let module_source = fs::read_to_string(output.join("core_uobject.rs")).expect("module");
    assert!(module_source.contains("#[path = \"extensions/plane.rs\"]"));
    // 普通生成模块仍然使用常规 mod，只有手写扩展使用受控相对 #[path]。
    assert!(module_source.contains("mod plane;"));
    assert!(!module_source.contains("#[path = \"extensions/plane.rs\"]\nmod plane;"));

    let absolute = vec![HandwrittenExtension {
        module: "CoreUObject".to_string(),
        name: "plane_ext".to_string(),
        path: "C:/absolute/plane.rs".to_string(),
    }];
    let error = generate_split_files(&directory.join("Reflection"), &output, &absolute)
        .expect_err("absolute extension paths must be rejected");
    assert!(error.contains("must be relative"), "{error}");
}
