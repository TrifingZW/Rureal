//! M3-06: only concrete UHT adapters may contribute layouts and coverage.

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::{SplitGenerateReport, generate_split_files};
use serde_json::{Value, json};

use common::{
    FUNC_NATIVE, FUNC_STATIC, array_type, capabilities, class, function_with, interface, map_type,
    param, scalar, set_type, snapshot, string,
};

const NATIVE_STATIC: u32 = FUNC_NATIVE | FUNC_STATIC;
const LIBRARY: &str = "/Script/Rureal.RsTypedThunkLibrary";
const ADD: &str = "/Script/Engine.KismetArrayLibrary::Array_Add";
const UNIQUE: &str = "/Script/Engine.KismetArrayLibrary::Array_AddUnique";
const FIND: &str = "/Script/Engine.KismetArrayLibrary::Array_Find";
const REMOVE: &str = "/Script/Engine.KismetArrayLibrary::Array_RemoveItem";
const MAP_FIND: &str = "/Script/Engine.BlueprintMapLibrary::Map_Find";
const CONTAINS: &str = "/Script/Engine.BlueprintSetLibrary::Set_Contains";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rureal-typed-{}-{nonce}-{id}", std::process::id()));
        fs::create_dir(&path).expect("isolated typed adapter fixture");
        Self(path)
    }

    fn render(&self, classes: Value) -> (SplitGenerateReport, common::GeneratedTree) {
        let types: Vec<Value> =
            classes.as_array().expect("class fixture array").iter().cloned().collect();
        let shard = snapshot(types);
        fs::write(self.0.join("Typed.rureal.json"), shard.to_string()).unwrap();
        common::write_manifest(&self.0);
        let output = self.0.join("generated");
        let (tree, report) = common::generate_split_tree_with_report(&self.0, &output)
            .expect("generate production bindings");
        (report, tree)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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

fn assert_coverage(report: &SplitGenerateReport) {
    let expected = [
        ("ArrayAddInt", "array_add_int", ADD),
        ("ArrayAddUniqueInt", "array_add_unique_int", UNIQUE),
        ("ArrayAddUniqueString", "array_add_unique_string", UNIQUE),
        ("ArrayFindInt", "array_find_int", FIND),
        ("ArrayRemoveItemInt", "array_remove_item_int", REMOVE),
        ("MapFindIntString", "map_find_int_string", MAP_FIND),
        ("SetContainsInt", "set_contains_int", CONTAINS),
    ];
    let entries = &report.typed_thunk_adapters;
    assert_eq!(entries.len(), expected.len());
    for (name, method, target) in expected {
        let adapter = format!("{LIBRARY}::{name}");
        let entry = entries
            .iter()
            .find(|entry| entry.adapter == adapter)
            .unwrap_or_else(|| panic!("missing coverage for {adapter}"));
        assert_eq!(entry.source, target, "wrong target for {adapter}");
        assert_eq!(entry.rust_method, format!("URsTypedThunkLibrary::{method}"));
    }
}

#[test]
fn concrete_adapters_have_callable_signatures_and_no_placeholder_layouts() {
    let scratch = Scratch::new();
    let mut classes = json!([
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
                    param("TargetArray", array_type(scalar("Int32")), "inout",),
                    param("NewItem", scalar("Int32"), "const_ref"),
                ],
                Some(scalar("Int32")),
                json!({"ArrayParm": "TargetArray", "ArrayTypeDependentParams": "NewItem"}),
            )],
        )
    ]);
    let (report, mut source) = scratch.render(classes.clone());
    assert_coverage(&report);
    assert_eq!(report.functions, 7);
    assert!(!source.contains("Array_AddUnique"));
    assert_eq!(source.matches("rureal_core::handle::FunctionHandle::resolve(").count(), 7);
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), 0);
    assert_eq!(source.matches("TypedCallFrame::begin(&layout, plan)?;").count(), 7);
    assert_eq!(source.matches("plan.validate()?;").count(), 7);
    assert_eq!(source.matches("frame.invoke_static()?;").count(), 7);
    assert!(!source.contains("frame.invoke_instance("));
    let map_body = source.split_once("pub fn try_map_find_int_string(").unwrap().1;
    let read_out = map_body.find("let value_out: String = frame.read_out(2)?;").expect("out read");
    let result =
        map_body.find("let call_result: bool = frame.read_return()?;").expect("return read");
    let publish = map_body.find("*value = value_out;").expect("out publish");
    assert!(read_out < result && result < publish, "decode before publishing pure Out");
    assert!(!map_body.contains("frame.write_arg(2,"));
    assert!(!source.contains("frame.write_arg(2, &value)"));

    classes[0]["functions"].as_array_mut().unwrap().reverse();
    classes.as_array_mut().unwrap().reverse();
    let (again, _) = scratch.render(classes);
    assert!(!again.changed);
    assert_eq!(again.typed_thunk_adapters, report.typed_thunk_adapters);

    source.push_str(r#"
use rureal_core::{RsArray, RsMap, RsSet};
const _: fn(&mut RsArray<i32>, i32) -> Option<i32> = URsTypedThunkLibrary::array_add_int;
const _: fn(&mut RsArray<i32>, i32) -> Option<i32> = URsTypedThunkLibrary::array_add_unique_int;
const _: fn(&mut RsArray<String>, &str) -> Option<i32> = URsTypedThunkLibrary::array_add_unique_string;
const _: fn(&RsArray<i32>, i32) -> Option<i32> = URsTypedThunkLibrary::array_find_int;
const _: fn(&mut RsArray<i32>, i32) -> Option<bool> = URsTypedThunkLibrary::array_remove_item_int;
const _: fn(&RsMap<i32, String>, i32, &mut String) -> Option<bool> = URsTypedThunkLibrary::map_find_int_string;
const _: fn(&RsSet<i32>, i32) -> Option<bool> = URsTypedThunkLibrary::set_contains_int;
"#);
    source.compile().expect("type-check the concrete public surface against rureal-core");
}

#[test]
fn neither_metadata_nor_a_known_name_authorizes_a_different_frame() {
    let mut library = adapters();
    let functions = &mut library["functions"];
    let forged = functions[1].clone();
    functions[0]["params"][0]["type"]["shape"]["element"]["shape"]["scalar"] = json!("Float");
    functions[1]["capabilities"]["thunkKind"] = json!("CustomThunk");
    functions[2]["metadata"]["arrayPARM"] = json!("TargetArray");
    functions[3]["metadata"]["RurealTypedThunk"] = json!(UNIQUE);
    functions[4]["return"]["type"] = scalar("Int32");
    functions[5]["params"][2]["direction"] = json!("inout");
    functions[6]["flags"] = json!(FUNC_STATIC);
    let (report, source) = Scratch::new().render(json!([
        library,
        class(
            "URsTypedThunkLibrary",
            "/Script/Impostor.RsTypedThunkLibrary",
            Vec::new(),
            vec![forged],
        ),
        class(
            "UKismetArrayLibrary",
            "/Script/Engine.KismetArrayLibrary",
            Vec::new(),
            vec![
                function_with(
                    "Array_AddUnique",
                    NATIVE_STATIC,
                    capabilities(true, false, false, "Regular"),
                    Vec::new(),
                    None,
                    json!({}),
                ),
                function_with(
                    "Ordinary",
                    NATIVE_STATIC,
                    capabilities(true, false, false, "Regular"),
                    Vec::new(),
                    None,
                    json!({}),
                ),
            ],
        ),
    ]));
    assert_eq!(report.functions, 1);
    assert!(report.typed_thunk_adapters.is_empty());
    assert_eq!(source.matches("rureal_core::handle::FunctionHandle::resolve(").count(), 1);
    assert!(source.contains("handle.layout_with_directions(&[], &[])"));
    assert!(!source.contains("FunctionLayout::resolve_with_directions("));
    assert!(source.contains("pub fn ordinary()"));
    assert!(!source.contains("Array_AddUnique"));
    assert!(!source.contains("ArrayAddUniqueInt"));
}

fn assert_no_frames(library: Value) {
    let (report, source) = Scratch::new().render(json!([library]));
    assert_eq!(report.functions, 0, "unexpected adapters: {:?}", report.typed_thunk_adapters);
    assert!(report.typed_thunk_adapters.is_empty());
    assert!(!source.contains("FunctionLayout::resolve_with_directions("));
    assert!(!source.contains("rureal_core::handle::FunctionHandle::resolve("));
    assert!(!source.contains("call.invoke_"));
}

#[test]
fn only_the_exact_uht_library_can_declare_adapters() {
    for (name, path) in [
        ("URsTypedThunkLibrary", "/Script/rureal.RsTypedThunkLibrary"),
        ("ARsTypedThunkLibrary", LIBRARY),
        ("RsTypedThunkLibrary", LIBRARY),
    ] {
        let mut library = adapters();
        library["key"]["path"] = json!(path);
        library["key"]["shortName"] = json!(path.rsplit('.').next().unwrap_or(path));
        library["module"] = json!(
            path.strip_prefix("/Script/")
                .and_then(|rest| rest.split_once('.'))
                .map(|(module, _)| module)
                .unwrap_or("Rureal")
        );
        library["package"] =
            json!(path.rsplit_once('.').map(|(package, _)| package).unwrap_or(path));
        library["sourceName"] = json!(name);
        assert_no_frames(library);
    }
    let library = adapters().clone();
    let functions = library["functions"].clone();
    assert_no_frames(interface(
        "URsTypedThunkLibrary",
        LIBRARY,
        functions.as_array().unwrap().clone(),
    ));
}

#[test]
fn the_marker_must_be_unique_and_exact_even_on_the_real_library() {
    let mut library = adapters();
    let functions = &mut library["functions"];
    functions[0]["metadata"] = json!({});
    functions[1]["metadata"]["rurealtypedthunk"] = json!(ADD);
    functions[2]["metadata"] = json!({"RurealTypedTHUNK": UNIQUE});
    functions[3]["metadata"]["RurealTypedThunk"] = json!(FIND.to_ascii_lowercase());
    functions[4]["name"] = json!("arrayRemoveItemInt");
    functions[5]["capabilities"]["thunkKind"] = json!("Wildcard");
    functions[6]["metadata"]["WiLdCaRd"] = json!("");
    assert_no_frames(library);
}

#[test]
fn every_adapter_requires_its_declared_slots_in_order() {
    let mut library = adapters();
    let functions = &mut library["functions"];
    functions[0]["params"][1]["name"] = json!("newItem");
    functions[1]["params"].as_array_mut().unwrap().swap(0, 1);
    functions[2]["params"][1]["direction"] = json!("const_ref");
    functions[3]["params"][0]["direction"] = json!("inout");
    functions[4].as_object_mut().unwrap().remove("return");
    functions[5]["params"][0]["type"]["shape"]["value"] = scalar("Int32");
    functions[6]["params"].as_array_mut().unwrap().pop();
    assert_no_frames(library);
}

#[test]
fn bare_ue_placeholders_are_isolated_by_owner_and_name_even_with_concrete_slots() {
    let library = adapters();
    let original = |index: usize, name: &str| {
        let mut function = library["functions"][index].clone();
        function["name"] = json!(name);
        function["metadata"] = json!({});
        function
    };
    let (report, source) = Scratch::new().render(json!([
        class(
            "UKismetArrayLibrary",
            "/Script/Engine.KismetArrayLibrary",
            Vec::new(),
            vec![
                original(0, "Array_Add"),
                original(1, "Array_AddUnique"),
                original(3, "array_find"),
                original(4, "Array_RemoveItem"),
            ],
        ),
        class(
            "UBlueprintMapLibrary",
            "/Script/Engine.BlueprintMapLibrary",
            Vec::new(),
            vec![original(5, "Map_Find")],
        ),
        class(
            "UBlueprintSetLibrary",
            "/Script/Engine.BlueprintSetLibrary",
            Vec::new(),
            vec![original(6, "Set_Contains")],
        ),
        class(
            "UOtherLibrary",
            "/Script/Fixture.OtherLibrary",
            Vec::new(),
            vec![original(0, "Array_Add")],
        ),
    ]));
    assert_eq!(report.functions, 1);
    assert!(report.typed_thunk_adapters.is_empty());
    let mut layouts = source.split("rureal_core::handle::FunctionHandle::resolve(").skip(1);
    let lookup = layouts.next().expect("ordinary same-name function");
    assert!(lookup.trim_start().starts_with("\"/Script/Fixture.OtherLibrary\""));
    assert!(layouts.next().is_none(), "raw UE placeholder acquired a layout");
}

/// Run on a fresh UE target's real UHT shards, without writing into the reflection directory.
#[test]
#[ignore = "requires RUREAL_REFLECTION_DIR from a UE 5.8 target with the Rureal module"]
fn production_uht_typed_adapters_and_player_controller_rpc() {
    let input = PathBuf::from(std::env::var_os("RUREAL_REFLECTION_DIR").expect("UE shards"));
    let scratch = Scratch::new();
    let output = scratch.0.join("generated");
    let report = generate_split_files(&input, &output, &[]).expect("generate from UE 5.8 UHT");
    let engine: Value = serde_json::from_slice(
        &fs::read(input.join("Engine.rureal.json")).expect("real Engine shard"),
    )
    .unwrap();
    assert_coverage(&report);
    let source = common::read_tree(&output)
        .into_iter()
        .map(|(_, content)| content)
        .collect::<Vec<_>>()
        .join("\n");
    let layouts: Vec<_> = source
        .split("rureal_core::handle::FunctionHandle::resolve(")
        .skip(1)
        .map(|args| {
            let args = args.split(')').next().unwrap_or(args);
            let mut fields = args.split(',');
            (fields.next().unwrap().trim(), fields.next().unwrap().trim())
        })
        .collect();
    let has_layout = |path: &str| {
        let (owner, name) = path.split_once("::").unwrap();
        layouts.contains(&(format!("{owner:?}").as_str(), format!("{name:?}").as_str()))
    };
    for entry in &report.typed_thunk_adapters {
        let (owner, name) = entry.source.split_once("::").unwrap();
        let class =
            engine["types"].as_array().unwrap().iter().find(|c| c["key"]["path"] == owner).unwrap();
        let original = class["functions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .expect("original UE node must be exported, not missing");
        assert_eq!(original["capabilities"]["thunkKind"], "CustomThunk");
        assert!(has_layout(&entry.adapter), "missing layout for {}", entry.adapter);
        assert!(!has_layout(&entry.source), "unexpected lookup for {}", entry.source);
    }
    assert!(has_layout("/Script/Engine.PlayerController::ServerRestartPlayer"));
    let rpc =
        source.split_once("pub fn server_restart_player(&self)").expect("APlayerController RPC").1;
    let body = rpc.split_once("\n    }\n").unwrap().0;
    assert!(body.contains("call.invoke_rpc(self.raw(), layout)"));
    assert!(!body.contains("invoke_event(") && !body.contains("invoke_instance("));
}
