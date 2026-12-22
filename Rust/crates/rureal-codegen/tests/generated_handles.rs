//! Audits generated property/function paths for handle migration and legacy call removal.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_module;
use rureal_codegen::generate;
use serde_json::Value;

use common::{
    array_type, class, class_type, enum_type, enumeration, field, field_path_type, interface_type,
    lazy_object_type, map_type, object_type_path, optional_type, ordinary_function, param,
    property, scalar, set_type, snapshot, soft_class_type, soft_object_type, static_function,
    string, struct_type, structure, variant, weak_object_type,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("rureal-codegen-handles")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&directory).expect("create scratch directory");
        Self(directory)
    }

    fn render(&self, types: Vec<Value>) -> String {
        let input = self.0.join("Handles.rureal.json");
        fs::write(&input, snapshot(types).to_string()).expect("write snapshot");
        let output = self.0.join("generated.rs");
        generate(&self.0, &output).expect("generate handles fixture");
        fs::read_to_string(output).expect("read generated source")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rich_types() -> Vec<Value> {
    let actor = "/Script/Engine.Actor";
    let interface = "/Script/Test.MyInterface";
    let kind = "/Script/Test.EKind";
    let point = "/Script/Test.Point";
    vec![
        class("AActor", actor, Vec::new(), Vec::new()),
        common::interface("UMyInterface", interface, Vec::new()),
        class(
            "UProbe",
            "/Script/Test.Probe",
            vec![
                property("Health", scalar("Double")),
                property("Count", scalar("UInt32")),
                property("Label", string("FString")),
                property("Alias", string("Name")),
                property("Title", string("Text")),
                property("Utf8", string("Utf8String")),
                property("Path", field_path_type()),
                property("Owner", object_type_path(Some(actor))),
                property("Klass", class_type(actor)),
                property("Face", interface_type(interface)),
                property("SoftOwner", soft_object_type(actor)),
                property("SoftKlass", soft_class_type(actor)),
                property("WeakOwner", weak_object_type(actor)),
                property("LazyOwner", lazy_object_type(actor)),
                property("Kind", enum_type(kind, "Int32", false)),
                property("Point", struct_type(point)),
                property("Items", array_type(scalar("Int32"))),
                property("Tags", set_type(string("Name"))),
                property("ByKind", map_type(scalar("Int32"), enum_type(kind, "Int32", false))),
                property("Maybe", optional_type(string("FString"))),
            ],
            vec![
                ordinary_function(
                    "Compute",
                    vec![
                        param("Input", scalar("Int32"), "in"),
                        param("Kind", enum_type(kind, "Int32", false), "in"),
                        param("Label", string("FString"), "const_ref"),
                    ],
                    Some(scalar("Int64")),
                ),
                static_function(
                    "ReadPoint",
                    vec![param("Index", scalar("Int32"), "in")],
                    Some(struct_type(point)),
                ),
            ],
        ),
        structure(
            "FPoint",
            point,
            vec![
                field("X", scalar("Double")),
                field("Y", scalar("Double")),
                field("Kind", enum_type(kind, "Int32", false)),
                field("bEnabled", scalar("Bool")),
            ],
        ),
        enumeration("EKind", kind, "Int32", false, vec![variant("Zero", 0), variant("One", 1)]),
    ]
}

#[test]
fn generated_source_has_no_legacy_property_or_function_paths() {
    let scratch = Scratch::new("audit");
    let source = scratch.render(rich_types());
    for forbidden in [
        "Path::new(",
        "script::convert::read_",
        "script::access::",
        "script::legacy::",
        "validate_function_directions",
        "FunctionLayout::resolve_with_directions(",
        "SyncPropertyHandle",
        "RurealValue>::try_read_property(self.raw().id()",
        "RurealValue>::read_property(self.raw().id()",
        "RurealValue>::write_property(&value",
        "RurealValue>::try_write_property(&value",
    ] {
        assert!(!source.contains(forbidden), "legacy generated path: {forbidden}");
    }
    assert!(source.contains("rureal_core::handle::HandleCache<"));
    assert!(source.contains("rureal_core::handle::PropertyPathHandle<"));
    assert!(source.contains("rureal_core::handle::PropertyHandle<"));
    assert!(source.contains("rureal_core::handle::PropertyHandle<rureal_core::FUtf8String>"));
    assert!(source.contains("rureal_core::handle::PropertyHandle<rureal_core::FName>"));
    assert!(source.contains("rureal_core::handle::get_element_bits_path("));
    assert!(source.contains("rureal_core::handle::set_element_bits_path("));
    assert!(source.contains("rureal_core::handle::get_element_object_path("));
    assert!(source.contains("rureal_core::handle::encode_leaf_value(encoder, self)"));
    assert!(source.contains("handle.layout_with_directions("));
    assert!(!source.contains("std::sync::OnceLock"));
    compile_module(&source).expect("migrated handle fixture compiles");
}
