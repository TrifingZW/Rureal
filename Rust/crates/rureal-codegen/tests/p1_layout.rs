//! P1 隔离按类型文件布局：布局、汇总、确定性与编译验证。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_files;
use rureal_codegen::{HandwrittenExtension, generate_split_files};
use serde_json::{Value, json};

use common::{
    array_type, class, class_with_super, delegate_property, enum_type, enumeration, field,
    function_with, interface, ordinary_function, param, property, scalar, snapshot,
    structure_with_alignment, variant,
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
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("rureal-codegen-p1").join(
            format!("{label}-{}-{}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::Relaxed)),
        );
    fs::create_dir_all(&directory).expect("create scratch directory");
    Scratch(directory)
}

fn write_reflection(directory: &Path, shard: &Value) {
    let reflection = directory.join("Reflection");
    fs::create_dir_all(&reflection).expect("create reflection directory");
    fs::write(reflection.join("Fixture.rureal.json"), shard.to_string())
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

fn representative_types() -> Vec<Value> {
    let mut fixture = class(
        "UModeFixture",
        "/Script/Test.ModeFixture",
        vec![
            property("Count", scalar("Int32")),
            property("Stats", common::struct_type("/Script/Test.FStats")),
            property("Mode", enum_type("/Script/Test.EMode", "UInt8", false)),
            property("Grid", array_type(scalar("Double"))),
            delegate_property("OnSignal", "Multicast", Vec::new(), None),
        ],
        vec![
            ordinary_function(
                "Echo",
                vec![param("Value", scalar("Int32"), "in")],
                Some(scalar("Int32")),
            ),
            function_with(
                "ServerCall",
                common::FUNC_NATIVE | common::FUNC_NET | common::FUNC_NET_SERVER,
                common::capabilities(true, false, true, "Regular"),
                vec![param("Value", scalar("Int32"), "in")],
                None,
                json!({}),
            ),
        ],
    );
    fixture["interfaces"] = json!([common::type_key("/Script/Test.IProbe")]);

    vec![
        fixture,
        class("UOther", "/Script/Other.Other", Vec::new(), Vec::new()),
        class_with_super(
            class("UChild", "/Script/Test.Child", Vec::new(), Vec::new()),
            "/Script/Test.ModeFixture",
        ),
        interface(
            "IProbe",
            "/Script/Test.IProbe",
            vec![ordinary_function(
                "Ping",
                vec![param("Value", scalar("Int32"), "in")],
                Some(scalar("Bool")),
            )],
        ),
        structure_with_alignment(
            "FStats",
            "/Script/Test.FStats",
            8,
            vec![field("Count", scalar("Int32")), field("Weight", scalar("Double"))],
        ),
        enumeration(
            "EMode",
            "/Script/Test.EMode",
            "UInt8",
            false,
            vec![variant("EMode::Idle", 0), variant("EMode::Run", 1)],
        ),
    ]
}

#[test]
fn split_layout_writes_one_file_per_type_and_compiles() {
    let directory = scratch("layout");
    let reflection = directory.join("Reflection");
    write_reflection(&directory, &snapshot(representative_types()));
    let output = directory.join("generated");
    let report = generate_split_files(&reflection, &output, &[]).expect("split generation");
    assert!(report.changed);

    let files = read_tree(&output);
    let names: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
    assert!(names.contains(&"lib.rs"), "{names:?}");
    assert!(names.contains(&"test.rs"), "{names:?}");
    assert!(names.contains(&"test/mode_fixture.rs"), "{names:?}");
    assert!(names.contains(&"test/child.rs"), "{names:?}");
    assert!(names.contains(&"test/stats.rs"), "{names:?}");
    assert!(names.contains(&"test/mode.rs"), "{names:?}");
    assert!(names.contains(&"test/iprobe.rs"), "{names:?}");
    assert!(names.iter().all(|name| !name.ends_with("mod.rs")), "{names:?}");

    let lib = &files.iter().find(|(path, _)| path == "lib.rs").unwrap().1;
    assert!(lib.contains("pub mod test;"));
    assert!(lib.contains("pub mod other;"));
    assert!(lib.contains("pub fn assert_layouts() -> bool"));
    assert!(lib.contains("pub fn warm_up() -> usize"));
    assert!(lib.contains("pub fn validate_call_plans() -> rureal_core::ScriptResult<()>"));
    assert!(lib.contains("pub mod __rureal_typed_call_plans"));
    assert!(lib.contains("RUREAL_ABI_FINGERPRINT"));
    assert!(lib.contains("RUREAL_TARGET_TYPE"));
    assert!(lib.contains("RUREAL_SCHEMA_VERSION"));
    assert!(lib.contains("RUREAL_IR_VERSION"));
    assert!(lib.contains("RUREAL_HOST_ABI_VERSION"));
    assert!(lib.contains("RUREAL_DESCRIPTOR_ABI_VERSION"));
    assert!(lib.contains("pub extern \"C\" fn rureal_generated_abi_fingerprint"));
    assert_eq!(report.registered_types, 6);
    assert!(report.modules.contains(&"test".to_string()));
    assert!(report.modules.contains(&"other".to_string()));
    assert!(!lib.contains("pub struct UModeFixture"), "root must not aggregate type definitions");

    let module = &files.iter().find(|(path, _)| path == "test.rs").unwrap().1;
    assert!(module.contains("mod mode_fixture;"));
    assert!(module.contains("pub use mode_fixture::UModeFixture;"));
    assert!(module.contains("pub fn assert_layouts() -> bool"));
    assert!(module.contains("pub fn warm_up() -> usize"));
    assert!(!module.contains("pub struct UModeFixture"), "module entry only organizes/re-exports");

    let class_file = &files.iter().find(|(path, _)| path == "test/mode_fixture.rs").unwrap().1;
    assert!(class_file.contains("pub struct UModeFixture"));
    assert!(class_file.contains("__RUREAL_CALL_PLAN_"));
    assert!(class_file.contains("pub mod __rureal_typed_call_plans"));
    assert!(class_file.contains("__rureal_warm_up"));
    assert!(class_file.contains("PropertyHandle"));
    assert!(
        class_file.contains("impl rureal_core::script::types::ScriptTypeMeta for UModeFixture")
    );
    assert!(class_file.contains("impl rureal_core::script::value::RurealValue for UModeFixture"));
    assert!(class_file.contains("impl rureal_core::script::container::RurealKey for UModeFixture"));
    assert!(class_file.contains("impl rureal_core::script::types::ScriptArg for UModeFixture"));
    assert!(
        class_file.contains("impl rureal_core::script::types::ScriptFrameValue for UModeFixture")
    );
    assert!(class_file.contains("IProbe::from_object"));
    assert!(class_file.contains("bind_on_signal"));
    assert!(class_file.contains("broadcast_on_signal"));
    assert!(class_file.contains("try_server_call"));
    assert!(class_file.contains("frame.invoke_rpc(self.raw())?;"));
    assert!(class_file.contains("frame.invoke_instance(self.raw())?;"));

    let stats_file = &files.iter().find(|(path, _)| path == "test/stats.rs").unwrap().1;
    assert!(stats_file.contains("pub struct FStats"));
    assert!(stats_file.contains("pub(crate) fn __rureal_assert_layout() -> bool"));
    assert!(stats_file.contains("assert_struct_size"));
    assert!(stats_file.contains("assert_struct_alignment"));
    assert!(stats_file.contains("impl rureal_core::script::types::ScriptFfi for FStats"));
    assert!(stats_file.contains("impl rureal_core::script::types::ScriptFrameValue for FStats"));

    let enum_file = &files.iter().find(|(path, _)| path == "test/mode.rs").unwrap().1;
    assert!(enum_file.contains("pub struct EMode(pub u8);"));
    assert!(enum_file.contains("ScriptTypeMeta"));
    assert!(enum_file.contains("impl rureal_core::script::value::ScriptEnum for EMode"));
    assert!(enum_file.contains("impl rureal_core::script::value::RurealValue for EMode"));
    let interface_file = &files.iter().find(|(path, _)| path == "test/iprobe.rs").unwrap().1;
    assert!(interface_file.contains("pub struct IProbe"));
    assert!(interface_file.contains("SCRIPT_TYPE_INTERFACE"));

    compile_files(&files).expect("split layout compiles");

    let repeat = generate_split_files(&reflection, &output, &[]).expect("repeat split generation");
    assert!(!repeat.changed, "second split generation must not rewrite files");
}

#[test]
fn split_generation_is_order_independent() {
    let first = scratch("order-first");
    let mut types = representative_types();
    write_reflection(&first, &snapshot(types.clone()));
    let first_output = first.join("generated");
    generate_split_files(&first.join("Reflection"), &first_output, &[]).expect("first split");
    let first_files = read_tree(&first_output);

    types.reverse();
    let second = scratch("order-second");
    write_reflection(&second, &snapshot(types));
    let second_output = second.join("generated");
    generate_split_files(&second.join("Reflection"), &second_output, &[]).expect("second split");
    let second_files = read_tree(&second_output);

    assert_eq!(first_files, second_files);
}

#[test]
fn single_file_generate_entry_is_removed_and_split_stays_isolated() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(!manifest_dir.join("src/generator.rs").exists());
    assert!(!manifest_dir.join("src/render/summary.rs").exists());
    assert!(!manifest_dir.join("../../rureal-engine/build.rs").exists());
    let library = include_str!("../src/lib.rs");
    assert!(!library.contains("mod generator"));
    assert!(!library.contains("pub use generator"));
    let render = include_str!("../src/render.rs");
    assert!(!render.contains("mod summary"));
    assert!(!render.contains("render_with_stats"));
    let xtask = include_str!("../../../xtask/src/generate.rs");
    assert!(xtask.contains("generate_workspace"));
    assert!(!xtask.contains("generate_split_files"));
    assert!(!xtask.contains("legacy_mode"));
    assert!(xtask.contains("removed in P6"));
    let exporter = include_str!("../../../../Source/RurealGlue/Exporter/ReflectionExporter.cs");
    assert!(!exporter.contains("generate_split_files"));
    let extensions: &[HandwrittenExtension] = &[];
    let _ = extensions;
}

#[test]
fn split_cross_module_same_name_types_keep_separate_files() {
    let directory = scratch("same-name");
    let shard = snapshot(vec![
        class("UThing", "/Script/First.Thing", Vec::new(), Vec::new()),
        class("UThing", "/Script/Second.Thing", Vec::new(), Vec::new()),
    ]);
    write_reflection(&directory, &shard);
    let output = directory.join("generated");
    let report = generate_split_files(&directory.join("Reflection"), &output, &[])
        .expect("same-name split generation");
    let files = read_tree(&output);
    let names: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
    assert!(names.contains(&"first/thing.rs"), "{names:?}");
    assert!(names.contains(&"second/thing.rs"), "{names:?}");
    assert_eq!(report.type_files.len(), 2);
    let first = &files.iter().find(|(path, _)| path == "first/thing.rs").unwrap().1;
    let second = &files.iter().find(|(path, _)| path == "second/thing.rs").unwrap().1;
    assert!(first.contains("pub struct "));
    assert!(second.contains("pub struct "));
    let lib = &files.iter().find(|(path, _)| path == "lib.rs").unwrap().1;
    // 同名跨模块类型不进入根级无歧义重导出。
    assert!(!lib.contains("pub use first::UThing;") || !lib.contains("pub use second::UThing;"));
    compile_files(&files).expect("cross-module same-name split layout compiles");
}

#[test]
fn split_layout_escapes_keyword_type_module_identifiers() {
    let directory = scratch("keyword-identifiers");
    let shard = snapshot(vec![
        class("UEnum", "/Script/Test.Enum", Vec::new(), Vec::new()),
        class("UStruct", "/Script/Test.Struct", Vec::new(), Vec::new()),
    ]);
    write_reflection(&directory, &shard);
    let output = directory.join("generated");
    let report = generate_split_files(&directory.join("Reflection"), &output, &[])
        .expect("keyword identifier split generation");
    let files = read_tree(&output);
    let names: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
    assert!(names.contains(&"test/enum.rs"), "{names:?}");
    assert!(names.contains(&"test/struct.rs"), "{names:?}");
    let module = &files.iter().find(|(path, _)| path == "test.rs").unwrap().1;
    assert!(module.contains("mod r#enum;"), "{module}");
    assert!(module.contains("mod r#struct;"), "{module}");
    assert!(module.contains("pub use r#enum::UEnum;"), "{module}");
    assert!(module.contains("pub use r#struct::UStruct;"), "{module}");
    assert!(module.contains("resolved += r#enum::__rureal_warm_up();"), "{module}");
    assert!(module.contains("resolved += r#struct::__rureal_warm_up();"), "{module}");
    assert_eq!(report.type_files.len(), 2);
    compile_files(&files).expect("keyword type module identifiers compile");
}
