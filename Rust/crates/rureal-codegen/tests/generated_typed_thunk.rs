//! M3-06: only concrete UHT adapters may contribute layouts and coverage.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_codegen::compile_fixture::compile_module;
use rureal_codegen::{GenerateReport, IR_VERSION, SCHEMA_VERSION, generate};
use serde_json::{Value, json};

const NATIVE_STATIC: u32 = 0x0000_0400 | 0x0000_2000;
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

    fn render(&self, classes: Value) -> (GenerateReport, String) {
        let shard = json!({
            "schemaVersion": SCHEMA_VERSION, "irVersion": IR_VERSION,
            "classes": classes, "structs": [], "enums": []
        });
        fs::write(self.0.join("Typed.rureal.json"), shard.to_string()).unwrap();
        let output = self.0.join("generated.rs");
        let report = generate(&self.0, &output).expect("generate production bindings");
        (report, fs::read_to_string(output).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn adapter(name: &str, source: &str, params: Value, result: &str) -> Value {
    json!({
        "name": name, "flags": NATIVE_STATIC, "kind": "static", "static": true, "callspace": "local",
        "params": params, "return": {"kind": result}, "metadata": {"RurealTypedThunk": source}
    })
}

fn adapters() -> Value {
    let array = |kind: &str, read_only: bool| {
        json!({
            "name": "TargetArray", "type": {"kind": "array", "inner": {"kind": kind}},
            "out": true, "ref": true, "const": read_only
        })
    };
    let add = |kind: &str| json!([array(kind, false), {"name": "NewItem", "type": {"kind": kind}}]);
    let find = json!({"name": "ItemToFind", "type": {"kind": "int32"}});
    json!({
        "name": "URsTypedThunkLibrary", "path": LIBRARY, "interfaces": [], "properties": [],
        "functions": [
            adapter("ArrayAddInt", ADD, add("int32"), "int32"),
            adapter("ArrayAddUniqueInt", UNIQUE, add("int32"), "int32"),
            adapter("ArrayAddUniqueString", UNIQUE, add("string"), "int32"),
            adapter("ArrayFindInt", FIND, json!([array("int32", true), find]), "int32"),
            adapter("ArrayRemoveItemInt", REMOVE,
                json!([array("int32", false), {"name": "Item", "type": {"kind": "int32"}}]), "bool"),
            adapter("MapFindIntString", MAP_FIND, json!([
                {"name": "TargetMap", "out": true, "ref": true, "const": true,
                 "type": {"kind": "map", "key": {"kind": "int32"}, "value": {"kind": "string"}}},
                {"name": "Key", "type": {"kind": "int32"}},
                {"name": "Value", "out": true, "type": {"kind": "string"}}
            ]), "bool"),
            adapter("SetContainsInt", CONTAINS, json!([
                {"name": "TargetSet", "out": true, "ref": true, "const": true,
                 "type": {"kind": "set", "inner": {"kind": "int32"}}}, find
            ]), "bool")
        ]
    })
}

fn assert_coverage(report: &GenerateReport) {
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
    let mut classes = json!([adapters(), {
        "name": "UKismetArrayLibrary", "path": "/Script/Engine.KismetArrayLibrary",
        "properties": [], "interfaces": [], "functions": [{
            "name": "Array_AddUnique", "flags": NATIVE_STATIC, "kind": "custom_thunk",
            "customThunk": true, "wildcard": true, "return": {"kind": "int32"},
            "metadata": {"ArrayParm": "TargetArray", "ArrayTypeDependentParams": "NewItem"},
            "params": [
                {"name": "TargetArray", "type": {"kind": "array", "inner": {"kind": "int32"}},
                 "direction": "inout", "out": true, "ref": true},
                {"name": "NewItem", "type": {"kind": "int32"}, "direction": "const_ref",
                 "out": true, "ref": true, "const": true}
            ]
        }]
    }]);
    let (report, mut source) = scratch.render(classes.clone());
    assert_coverage(&report);
    assert_eq!(report.functions, 7);
    assert!(!source.contains("Array_AddUnique"));
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), 7);
    assert_eq!(source.matches("CallBuffer::new_with_containers(").count(), 7);
    assert_eq!(source.matches("call.invoke_static(layout)").count(), 7);
    assert!(!source.contains("call.invoke_instance("));
    assert!(source.contains("call.param_array_string(0, entry)?"));
    let map_body = source.split_once("pub fn map_find_int_string(").unwrap().1;
    let result = map_body.find("call.read_bool(layout.return_offset())?").unwrap();
    let publish = map_body.find("*value = call.read_string(layout.offset(2))?;").unwrap();
    assert!(result < publish, "decode the return before publishing pure Out");
    assert!(!source.contains("call.set_string(layout.offset(2)"));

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
    compile_module(&source).expect("type-check the concrete public surface against rureal-core");
}

#[test]
fn neither_metadata_nor_a_known_name_authorizes_a_different_frame() {
    let mut library = adapters();
    let functions = &mut library["functions"];
    let forged = functions[1].clone();
    functions[0]["params"][0]["type"]["inner"]["kind"] = json!("float");
    functions[1]["customThunk"] = json!(true);
    functions[2]["metadata"]["arrayPARM"] = json!("TargetArray");
    functions[3]["metadata"]["RurealTypedThunk"] = json!(UNIQUE);
    functions[4]["return"]["kind"] = json!("int32");
    functions[5]["params"][2]["ref"] = json!(true);
    functions[6]["flags"] = json!(0x2000);
    let (report, source) = Scratch::new().render(json!([library, {
        "name": "URsTypedThunkLibrary", "path": "/Script/Impostor.RsTypedThunkLibrary",
        "properties": [], "interfaces": [], "functions": [forged]
    }, {
        "name": "UKismetArrayLibrary", "path": "/Script/Engine.KismetArrayLibrary",
        "properties": [], "interfaces": [], "functions": [
            {"name": "Array_AddUnique", "flags": NATIVE_STATIC, "params": []},
            {"name": "Ordinary", "flags": NATIVE_STATIC, "params": []}
        ]
    }]));
    assert_eq!(report.functions, 1);
    assert!(report.typed_thunk_adapters.is_empty());
    assert_eq!(source.matches("FunctionLayout::resolve_with_directions(").count(), 1);
    assert!(source.contains("pub fn ordinary()"));
    assert!(!source.contains("Array_AddUnique"));
    assert!(!source.contains("ArrayAddUniqueInt"));
}

fn assert_no_frames(library: Value) {
    let (report, source) = Scratch::new().render(json!([library]));
    assert_eq!(report.functions, 0, "unexpected adapters: {:?}", report.typed_thunk_adapters);
    assert!(report.typed_thunk_adapters.is_empty());
    assert!(!source.contains("FunctionLayout::resolve_with_directions("));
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
        library["name"] = json!(name);
        library["path"] = json!(path);
        assert_no_frames(library);
    }
    let mut interface = adapters();
    interface["isInterface"] = json!(true);
    assert_no_frames(interface);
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
    functions[5]["wildcard"] = json!(true);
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
    functions[3]["params"][0]["const"] = json!(false);
    functions[4].as_object_mut().unwrap().remove("return");
    functions[5]["params"][0]["type"]["value"]["kind"] = json!("int32");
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
    let (report, source) = Scratch::new().render(json!([{
        "name": "UKismetArrayLibrary", "path": "/Script/Engine.KismetArrayLibrary",
        "properties": [], "interfaces": [], "functions": [
            original(0, "Array_Add"), original(1, "Array_AddUnique"),
            original(3, "array_find"), original(4, "Array_RemoveItem")
        ]
    }, {
        "name": "UBlueprintMapLibrary", "path": "/Script/Engine.BlueprintMapLibrary",
        "properties": [], "interfaces": [], "functions": [original(5, "Map_Find")]
    }, {
        "name": "UBlueprintSetLibrary", "path": "/Script/Engine.BlueprintSetLibrary",
        "properties": [], "interfaces": [], "functions": [original(6, "Set_Contains")]
    }, {
        "name": "UOtherLibrary", "path": "/Script/Fixture.OtherLibrary",
        "properties": [], "interfaces": [], "functions": [original(0, "Array_Add")]
    }]));
    assert_eq!(report.functions, 1);
    assert!(report.typed_thunk_adapters.is_empty());
    let mut layouts = source.split("FunctionLayout::resolve_with_directions(").skip(1);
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
    let output = scratch.0.join("generated.rs");
    let report = generate(&input, &output).expect("generate from UE 5.8 UHT");
    let engine: Value = serde_json::from_slice(
        &fs::read(input.join("Engine.rureal.json")).expect("real Engine shard"),
    )
    .unwrap();
    assert_coverage(&report);
    let source = fs::read_to_string(output).unwrap();
    let layouts: Vec<_> = source
        .split("FunctionLayout::resolve_with_directions(")
        .skip(1)
        .map(|args| {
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
            engine["classes"].as_array().unwrap().iter().find(|c| c["path"] == owner).unwrap();
        let original = class["functions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .expect("original UE node must be exported, not missing");
        assert_eq!(original["customThunk"], true);
        assert_eq!(original["wildcard"], true);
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
