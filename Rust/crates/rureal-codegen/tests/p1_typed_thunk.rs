//! P1 隔离布局下的 typed thunk 覆盖、计划与编译验证。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_files;
use rureal_codegen::generate_split_files;
use serde_json::{Value, json};

use common::{
    FUNC_NATIVE, FUNC_STATIC, array_type, capabilities, class, function_with, map_type, param,
    scalar, set_type, snapshot, string,
};

const NATIVE_STATIC: u32 = FUNC_NATIVE | FUNC_STATIC;
const LIBRARY: &str = "/Script/Rureal.RsTypedThunkLibrary";
const ADD: &str = "/Script/Engine.KismetArrayLibrary::Array_Add";
const UNIQUE: &str = "/Script/Engine.KismetArrayLibrary::Array_AddUnique";
const FIND: &str = "/Script/Engine.KismetArrayLibrary::Array_Find";
const REMOVE: &str = "/Script/Engine.KismetArrayLibrary::Array_RemoveItem";
const MAP_FIND: &str = "/Script/Engine.BlueprintMapLibrary::Map_Find";
const CONTAINS: &str = "/Script/Engine.BlueprintSetLibrary::Set_Contains";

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
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("rureal-codegen-p1-thunk").join(
            format!("{label}-{}-{}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::Relaxed)),
        );
    fs::create_dir_all(&directory).expect("create scratch directory");
    Scratch(directory)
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

fn adapter(name: &str, source: &str, params: Vec<Value>, result: &str) -> Value {
    function_with(
        name,
        NATIVE_STATIC,
        capabilities(true, false, false, "Regular"),
        params,
        Some(scalar(result)),
        json!({"RurealTypedThunk": source}),
    )
}

fn value_type(kind: &str) -> Value {
    if kind == "FString" {
        string("FString")
    } else {
        scalar(kind)
    }
}

fn array_param(kind: &str, read_only: bool) -> Value {
    param(
        "TargetArray",
        array_type(value_type(kind)),
        if read_only {
            "const_ref"
        } else {
            "inout"
        },
    )
}

fn adapters() -> Value {
    let add = |kind: &str| vec![array_param(kind, false), param("NewItem", value_type(kind), "in")];
    let find = param("ItemToFind", scalar("Int32"), "in");
    let map = map_type(scalar("Int32"), string("FString"));
    let set = set_type(scalar("Int32"));
    class(
        "URsTypedThunkLibrary",
        LIBRARY,
        Vec::new(),
        vec![
            adapter("ArrayAddInt", ADD, add("Int32"), "Int32"),
            adapter("ArrayAddUniqueInt", UNIQUE, add("Int32"), "Int32"),
            adapter("ArrayAddUniqueString", UNIQUE, add("FString"), "Int32"),
            adapter("ArrayFindInt", FIND, vec![array_param("Int32", true), find.clone()], "Int32"),
            adapter(
                "ArrayRemoveItemInt",
                REMOVE,
                vec![array_param("Int32", false), param("Item", scalar("Int32"), "in")],
                "Bool",
            ),
            adapter(
                "MapFindIntString",
                MAP_FIND,
                vec![
                    param("TargetMap", map, "const_ref"),
                    param("Key", scalar("Int32"), "in"),
                    param("Value", string("FString"), "out"),
                ],
                "Bool",
            ),
            adapter(
                "SetContainsInt",
                CONTAINS,
                vec![param("TargetSet", set, "const_ref"), find],
                "Bool",
            ),
        ],
    )
}

#[test]
fn split_layout_preserves_typed_thunk_adapters_and_compiles() {
    let directory = scratch("adapters");
    let reflection = directory.join("Reflection");
    fs::create_dir_all(&reflection).expect("reflection dir");
    let shard = snapshot(vec![
        adapters(),
        class(
            "UKismetArrayLibrary",
            "/Script/Engine.KismetArrayLibrary",
            Vec::new(),
            vec![function_with(
                "Array_AddUnique",
                NATIVE_STATIC,
                capabilities(false, false, false, "CustomThunk"),
                vec![
                    param("TargetArray", array_type(scalar("Int32")), "inout"),
                    param("NewItem", scalar("Int32"), "const_ref"),
                ],
                Some(scalar("Int32")),
                json!({"ArrayParm": "TargetArray", "ArrayTypeDependentParams": "NewItem"}),
            )],
        ),
    ]);
    fs::write(reflection.join("Typed.rureal.json"), shard.to_string()).expect("write shard");
    common::write_manifest(&reflection);

    let output = directory.join("generated");
    let report = generate_split_files(&reflection, &output, &[]).expect("split typed thunk");
    assert_eq!(report.typed_thunk_adapters.len(), 7);
    assert_eq!(report.functions, 7);
    let library_file = report
        .type_files
        .iter()
        .find(|entry| entry.rust_name == "URsTypedThunkLibrary")
        .expect("typed thunk library mapped");
    assert_eq!(library_file.file, "rureal/rs_typed_thunk_library.rs");
    let source = fs::read_to_string(output.join(&library_file.file)).expect("read library file");
    assert!(!source.contains("Array_AddUnique"));
    assert_eq!(source.matches("TypedCallFrame::begin(&layout, plan)?;").count(), 7);
    assert_eq!(source.matches("plan.validate()?;").count(), 7);
    assert_eq!(source.matches("frame.invoke_static()?;").count(), 7);
    assert!(source.contains("pub mod __rureal_typed_call_plans"));
    assert!(source.contains("__rureal_warm_up"));

    let mut files = read_tree(&output);
    let lib_index = files.iter().position(|(path, _)| path == "lib.rs").expect("root");
    files[lib_index].1.push_str("\nmod thunk_check;\n");
    files.push((
        "thunk_check.rs".to_string(),
        "use rureal_core::{RsArray, RsMap, RsSet};\nuse crate::URsTypedThunkLibrary;\n\
         const _: fn(&mut RsArray<i32>, i32) -> Option<i32> = URsTypedThunkLibrary::array_add_int;\n\
         const _: fn(&mut RsArray<i32>, i32) -> Option<i32> = URsTypedThunkLibrary::array_add_unique_int;\n\
         const _: fn(&mut RsArray<String>, &str) -> Option<i32> = URsTypedThunkLibrary::array_add_unique_string;\n\
         const _: fn(&RsArray<i32>, i32) -> Option<i32> = URsTypedThunkLibrary::array_find_int;\n\
         const _: fn(&mut RsArray<i32>, i32) -> Option<bool> = URsTypedThunkLibrary::array_remove_item_int;\n\
         const _: fn(&RsMap<i32, String>, i32, &mut String) -> Option<bool> = URsTypedThunkLibrary::map_find_int_string;\n\
         const _: fn(&RsSet<i32>, i32) -> Option<bool> = URsTypedThunkLibrary::set_contains_int;\n"
            .to_string(),
    ));
    compile_files(&files).expect("split typed thunk fixture compiles");

    let repeat = generate_split_files(&reflection, &output, &[]).expect("repeat split");
    assert!(!repeat.changed);
}
