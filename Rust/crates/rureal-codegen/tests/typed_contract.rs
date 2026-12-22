//! Checks generated ScriptType/ScriptFfi contracts, typed call plans and fingerprint export.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::compile_fixture::compile_module;
use rureal_codegen::generate;
use serde_json::Value;

use common::{
    array_type, class, class_type, enum_type, enumeration, field, interface, interface_type,
    ordinary_function, param, property, scalar, snapshot, static_function, struct_type, structure,
    variant,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("rureal-codegen-typed-contract")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&directory).expect("create scratch directory");
        Self(directory)
    }

    fn render(&self, types: Vec<Value>) -> String {
        let input = self.0.join("Contract.rureal.json");
        fs::write(&input, snapshot(types).to_string()).expect("write snapshot");
        let output = self.0.join("generated.rs");
        generate(&self.0, &output).expect("generate contract fixture");
        fs::read_to_string(output).expect("read generated source")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn contract_types() -> Vec<Value> {
    let actor = "/Script/Engine.Actor";
    let face = "/Script/Test.Face";
    let kind = "/Script/Test.EKind";
    let stats = "/Script/Test.Stats";
    vec![
        class("AActor", actor, Vec::new(), Vec::new()),
        interface("UFace", face, Vec::new()),
        class(
            "UContract",
            "/Script/Test.Contract",
            vec![
                property("Kind", enum_type(kind, "UInt8", false)),
                property("Stats", struct_type(stats)),
                property("Actor", class_type(actor)),
                property("Face", interface_type(face)),
                property("Values", array_type(scalar("Int32"))),
            ],
            vec![
                ordinary_function(
                    "Probe",
                    vec![
                        param("Input", scalar("Int32"), "in"),
                        param("Kind", enum_type(kind, "UInt8", false), "in"),
                        param("Values", array_type(scalar("Int32")), "in"),
                    ],
                    Some(scalar("Bool")),
                ),
                static_function(
                    "ReadStats",
                    vec![param("Index", scalar("Int32"), "in")],
                    Some(struct_type(stats)),
                ),
            ],
        ),
        structure(
            "FStats",
            stats,
            vec![
                field("Count", scalar("Int32")),
                field("Ratio", scalar("Double")),
                field("bValid", scalar("Bool")),
                field("Kind", enum_type(kind, "UInt8", false)),
            ],
        ),
        enumeration("EKind", kind, "UInt8", false, vec![variant("Zero", 0), variant("One", 1)]),
    ]
}

#[test]
fn generated_types_implement_script_type_ffi_and_plan_contracts() {
    let scratch = Scratch::new("contract");
    let source = scratch.render(contract_types());

    for type_name in ["AActor", "UFace", "UContract", "FStats", "EKind"] {
        assert!(
            source.contains(&format!(
                "impl rureal_core::script::types::__generated::Sealed for {type_name} {{}}"
            )),
            "missing seal for {type_name}"
        );
        assert!(
            source.contains(&format!(
                "impl rureal_core::script::types::__generated::ShapeProvider for {type_name} {{"
            )),
            "missing shape provider for {type_name}"
        );
        assert!(
            source.contains(&format!(
                "impl rureal_core::script::types::ScriptType for {type_name} {{"
            )),
            "missing ScriptType for {type_name}"
        );
    }
    assert!(source.contains(
        "impl rureal_core::script::types::ScriptType for AActor {\n    const PATH: &'static str = \"/Script/Engine.Actor\";\n    type Ffi = rureal_core::script::types::ScriptObjectId;"
    ));
    assert!(source.contains(
        "impl rureal_core::script::types::ScriptType for UFace {\n    const PATH: &'static str = \"/Script/Test.Face\";\n    type Ffi = rureal_core::script::types::ScriptInterfaceId;"
    ));
    assert!(source.contains(
        "rureal_core::script::types::ScriptShape::object(Some(\"/Script/Engine.Actor\"), rureal_core::script::types::ObjectRefKind::Object)"
    ));
    assert!(
        source
            .contains("rureal_core::script::types::ScriptShape::interface(\"/Script/Test.Face\")")
    );
    assert!(source.contains(
        "rureal_core::script::types::ScriptShape::enumeration(\"/Script/Test.EKind\", rureal_core::script::types::ScalarKind::Uint8, false)"
    ));
    assert!(source.contains("rureal_core::script::types::ScriptShape::struct_type(\"/Script/Test.Stats\", Some(core::mem::size_of::<Self>()), Some(core::mem::align_of::<Self>()), true)"));
    assert!(source.contains("unsafe impl rureal_core::script::types::ScriptFfi for FStats {"));
    assert!(source.contains("unsafe impl rureal_core::script::types::ScriptFfi for EKind {"));
    assert!(source.contains("rureal_core::script::types::struct_ffi_type("));
    assert!(source.contains("pub unsafe fn __rureal_validate_bytes("));
    assert!(source.contains("rureal_core::handle::encode_leaf_value(encoder, self)"));
    for trait_name in ["ToScript", "FromScript", "ScriptArg", "ScriptReturn"] {
        for type_name in ["AActor", "UFace", "UContract", "FStats", "EKind"] {
            assert!(
                source.contains(&format!(
                    "impl rureal_core::script::types::{trait_name} for {type_name} {{"
                )),
                "missing {trait_name} for {type_name}"
            );
        }
    }
    assert!(source.contains("pub mod __rureal_typed_call_plans {"));
    assert!(source.contains("rureal_core::script::types::TypedCallPlan ="));
    assert!(source.contains("rureal_core::script::types::TypedParamPlan {"));
    assert!(source.contains("pub fn validate_call_plans() -> rureal_core::ScriptResult<()>"));
    let fingerprint_line = source
        .lines()
        .find(|line| line.starts_with("pub const RUREAL_ABI_FINGERPRINT: &str = "))
        .expect("fingerprint constant");
    let start = fingerprint_line.find('"').expect("fingerprint start") + 1;
    let end = fingerprint_line[start..].find('"').expect("fingerprint end") + start;
    let fingerprint = &fingerprint_line[start..end];
    assert!(fingerprint.starts_with("sha256:"));
    assert!(source.contains(&format!(
        "static RUREAL_ABI_FINGERPRINT_NUL: &[u8] = concat!({fingerprint:?}, \"\\0\").as_bytes();"
    )));
    assert!(source.contains("RUREAL_ABI_FINGERPRINT_NUL.as_ptr().cast::<::core::ffi::c_char>()"));
    assert!(source.contains("#[unsafe(no_mangle)]"));
    assert!(source.contains(
        "pub extern \"C\" fn rureal_generated_abi_fingerprint() -> *const ::core::ffi::c_char"
    ));

    let mut checked = source;
    checked.push_str(
        r#"
pub fn __rureal_contract_runtime_checks() {
    let object_shape = <AActor as rureal_core::script::types::ScriptType>::shape();
    assert!(matches!(
        object_shape,
        rureal_core::script::types::ScriptShape::Object {
            reference: rureal_core::script::types::ObjectRefKind::Object,
            ..
        }
    ));
    let interface_shape = <UFace as rureal_core::script::types::ScriptType>::shape();
    assert!(matches!(
        interface_shape,
        rureal_core::script::types::ScriptShape::Interface { .. }
    ));
    let enum_value = EKind::from_raw(200);
    let ffi = <EKind as rureal_core::script::types::ToScript>::to_script(&enum_value)
        .expect("enum to_script");
    assert_eq!(ffi.raw(), 200);
    let restored =
        <EKind as rureal_core::script::types::FromScript>::from_script(ffi).expect("enum from_script");
    assert_eq!(restored, enum_value);
    let stats = FStats::default();
    let stats_ffi = <FStats as rureal_core::script::types::ToScript>::to_script(&stats)
        .expect("struct to_script");
    assert_eq!(stats_ffi, stats);
    let arg = <FStats as rureal_core::script::types::ScriptArg>::as_arg(&stats).expect("struct arg");
    assert_eq!(arg, stats);
    let returned =
        <FStats as rureal_core::script::types::ScriptReturn>::into_return(stats).expect("struct return");
    assert_eq!(returned, stats);
    let actor = <AActor as rureal_core::script::types::FromScript>::from_script(
        rureal_core::script::types::ScriptObjectId::new(0),
    )
    .expect("object from_script");
    let actor_id = <AActor as rureal_core::script::types::ToScript>::to_script(&actor)
        .expect("object to_script");
    assert!(actor_id.is_null());
    validate_call_plans().expect("generated plans validate");
    let _: extern "C" fn() -> *const ::core::ffi::c_char = rureal_generated_abi_fingerprint;
}
"#,
    );
    compile_module(&checked).expect("typed contract fixture compiles");
}
