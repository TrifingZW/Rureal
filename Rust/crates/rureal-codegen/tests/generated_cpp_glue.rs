//! P3-6/P4-1：生成的 C++ 胶水路径、确定性、指纹与转义检查。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rureal_codegen::{
    CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION, IR_VERSION, SCHEMA_VERSION,
    artifact_abi_fingerprint, generate_workspace,
};
use serde_json::{Value, json};

use common::{
    class, enumeration, external_type, interface, property, scalar, snapshot,
    snapshot_with_external, structure, variant,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
    fn new(label: &str) -> Self {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("rureal-codegen-generated-cpp-glue")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&directory).expect("create scratch directory");
        Self(directory)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn with_engine(mut value: Value, target: &str, module: &str) -> Value {
    value["engine"]["target"] = json!(target);
    value["engine"]["module"] = json!(module);
    value
}

fn standard_reflection_dir(root: &Path) -> PathBuf {
    let directory = root.join("Intermediate").join("Rureal").join("Reflection");
    fs::create_dir_all(&directory).expect("create reflection directory");
    directory
}

fn generated_root_from_reflection(reflection: &Path) -> PathBuf {
    reflection.parent().expect("reflection parent").join("Generated")
}

fn module_glue_path(generated_root: &Path, target: &str, module: &str) -> PathBuf {
    generated_root.join(target).join(module).join("RurealGeneratedGlue.inl")
}

fn aggregate_glue_path(generated_root: &Path, target: &str) -> PathBuf {
    generated_root.join(target).join("RurealGeneratedGlue.inl")
}

fn sample_shard(reverse: bool) -> Value {
    let mut properties =
        vec![property("Health", scalar("Double")), property("Label", common::string("FString"))];
    if reverse {
        properties.reverse();
    }
    let mut types = vec![
        class("UAlpha", "/Script/Fixture.UAlpha", properties, Vec::new()),
        structure("FBeta", "/Script/Fixture.FBeta", vec![common::field("Count", scalar("Int32"))]),
        enumeration(
            "EGamma",
            "/Script/Fixture.EGamma",
            "UInt8",
            false,
            vec![variant("EGamma::First", 0), variant("EGamma::Second", 1)],
        ),
        interface("IAlpha", "/Script/Fixture.IAlpha", Vec::new()),
    ];
    if reverse {
        types.reverse();
    }
    let external = vec![external_type("Struct", "/Script/Engine.Vector")];
    with_engine(snapshot_with_external(types, external), "RurealExampleEditor", "Fixture")
}

fn assert_cpp_balanced(source: &str) {
    let mut stack = Vec::new();
    let bytes = source.as_bytes();
    let mut index = 0;
    let mut code = String::new();
    while index < bytes.len() {
        match bytes[index] {
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    index += 1;
                }
                index = (index + 2).min(bytes.len());
            }
            b'"' | b'\'' => {
                let quote = bytes[index];
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' {
                        index += 2;
                    } else if bytes[index] == quote {
                        index += 1;
                        break;
                    } else {
                        index += 1;
                    }
                }
            }
            b'#' => {
                index += 1;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            byte => {
                code.push(byte as char);
                match byte {
                    b'{' | b'[' | b'(' => stack.push(byte),
                    b'}' | b']' | b')' => {
                        let expected = match byte {
                            b'}' => b'{',
                            b']' => b'[',
                            _ => b'(',
                        };
                        assert_eq!(stack.pop(), Some(expected), "unbalanced C++ delimiter");
                    }
                    _ => {}
                }
                index += 1;
            }
        }
    }
    assert!(stack.is_empty(), "unclosed C++ delimiter: {stack:?}");
    for rust_token in ["pub ", "fn ", "impl ", "let mut "] {
        assert!(!code.contains(rust_token), "generated C++ contains Rust construct `{rust_token}`");
    }
}

fn collect_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(collect_files(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

#[test]
fn generates_sorted_module_glue_and_target_aggregate() {
    let scratch = ScratchDirectory::new("layout");
    let reflection = standard_reflection_dir(scratch.path());
    fs::write(reflection.join("Fixture.rureal.json"), sample_shard(false).to_string())
        .expect("write shard");
    common::write_manifest(&reflection);
    let output = scratch.path().join("workspace");

    let report = generate_workspace(&reflection, &output, &[]).expect("generate glue");
    assert!(report.changed);
    let generated_root = generated_root_from_reflection(&reflection);
    let module_file = module_glue_path(&generated_root, "RurealExampleEditor", "Fixture");
    let aggregate_file = aggregate_glue_path(&generated_root, "RurealExampleEditor");
    assert!(module_file.is_file(), "missing {}", module_file.display());
    assert!(aggregate_file.is_file(), "missing {}", aggregate_file.display());

    let mut expected_paths =
        vec![module_file.display().to_string(), aggregate_file.display().to_string()];
    expected_paths.sort();
    assert_eq!(report.generated_cpp_glue, expected_paths);

    let content = fs::read_to_string(&module_file).expect("read module glue");
    assert_cpp_balanced(&content);
    assert!(content.contains("// Auto-generated by rureal-codegen"));
    assert!(content.contains(&format!("abiFingerprint: {}", report.abi_fingerprint)));
    assert!(content.contains("TargetName = \"RurealExampleEditor\";"));
    assert!(content.contains("TargetType = \"Editor\";"));
    assert!(content.contains("ModuleName = \"Fixture\";"));
    assert!(
        content
            .contains(&format!("RurealGeneratedAbiFingerprint = \"{}\";", report.abi_fingerprint))
    );
    assert!(content.contains(&format!(
        "RurealGeneratedModuleAbiFingerprint = \"{}\";",
        report.shard_fingerprints[0].fingerprint
    )));
    assert!(content.contains(&format!("RurealGeneratedCodegenVersion = \"{CODEGEN_VERSION}\";")));
    assert!(content.contains(&format!("RurealGeneratedSchemaVersion = {SCHEMA_VERSION}u;")));
    assert!(content.contains(&format!("RurealGeneratedIrVersion = {IR_VERSION}u;")));
    assert!(content.contains(&format!("RurealGeneratedHostAbiVersion = {HOST_ABI_VERSION}u;")));
    assert!(
        content
            .contains(&format!("RurealGeneratedDescriptorAbiVersion = {DESCRIPTOR_ABI_VERSION}u;"))
    );
    assert!(content.contains(&format!(
        "RurealGeneratedClassAbiVersion = {}u;",
        rureal_sys::SCRIPT_ABI_VERSION
    )));
    assert!(content.contains("ReflectedTypeCount = 4u;"));
    assert!(content.contains("ExternalTypeCount = 1u;"));
    assert!(content.contains("ClassCount = 1u;"));
    assert!(content.contains("StructCount = 1u;"));
    assert!(content.contains("EnumCount = 1u;"));
    assert!(content.contains("InterfaceCount = 1u;"));
    assert!(content.contains("DelegateCount = 0u;"));
    assert!(content.contains("BuiltinCount = 0u;"));
    assert!(content.contains("#if defined(RUREAL_EXPECTED_HOST_ABI_VERSION)"));
    assert!(content.contains("#if defined(RUREAL_EXPECTED_CLASS_ABI_VERSION)"));
    assert!(content.contains("#if defined(RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION)"));
    assert!(content.contains("#if defined(RUREAL_EXPECTED_ABI_FINGERPRINT)"));
    assert!(content.contains("static_assert("));

    let entries = [
        ("/Script/Fixture.EGamma", "Enum"),
        ("/Script/Fixture.FBeta", "Struct"),
        ("/Script/Fixture.IAlpha", "Interface"),
        ("/Script/Fixture.UAlpha", "Class"),
    ];
    let mut previous = 0;
    for (path, kind) in entries {
        let position = content.find(path).expect("type path present");
        assert!(position >= previous, "type entries are not sorted");
        previous = position;
        let record =
            format!("\"{path}\", \"{}\", ENominalKind::{kind},", path.rsplit('.').next().unwrap());
        assert!(content.contains(&record), "missing record {record}");
    }

    let aggregate = fs::read_to_string(&aggregate_file).expect("read aggregate");
    assert_cpp_balanced(&aggregate);
    assert!(aggregate.contains("// Auto-generated by rureal-codegen"));
    assert!(aggregate.contains(&format!("abiFingerprint: {}", report.abi_fingerprint)));
    assert!(aggregate.contains("#include \"Fixture/RurealGeneratedGlue.inl\""));
    assert!(aggregate.contains("namespace Rureal::Generated::ActiveTarget"));
    assert!(aggregate.contains("TargetName = \"RurealExampleEditor\";"));
    assert!(aggregate.contains("TargetType = \"Editor\";"));
    assert!(aggregate.contains("ModuleCount = 1u;"));
    assert!(
        aggregate
            .contains(&format!("RurealGeneratedAbiFingerprint = \"{}\";", report.abi_fingerprint))
    );

    for file in collect_files(&generated_root) {
        assert_eq!(
            file.file_name().and_then(|name| name.to_str()),
            Some("RurealGeneratedGlue.inl"),
            "unexpected generated file {}",
            file.display()
        );
        assert!(
            file.to_string_lossy().ends_with("RurealGeneratedGlue.inl"),
            "unexpected output path {}",
            file.display()
        );
    }
}

#[test]
fn output_is_deterministic_across_input_order_and_repeat_without_rewrites() {
    let first = ScratchDirectory::new("determinism-first");
    let reflection_first = standard_reflection_dir(first.path());
    fs::write(reflection_first.join("Fixture.rureal.json"), sample_shard(false).to_string())
        .expect("write first shard");
    common::write_manifest(&reflection_first);
    let first_report = generate_workspace(&reflection_first, &first.path().join("workspace"), &[])
        .expect("first generation");
    let first_root = generated_root_from_reflection(&reflection_first);
    let first_module = module_glue_path(&first_root, "RurealExampleEditor", "Fixture");
    let first_aggregate = aggregate_glue_path(&first_root, "RurealExampleEditor");
    let first_module_bytes = fs::read(&first_module).expect("first module bytes");
    let first_aggregate_bytes = fs::read(&first_aggregate).expect("first aggregate bytes");

    let second = ScratchDirectory::new("determinism-second");
    let reflection_second = standard_reflection_dir(second.path());
    fs::write(reflection_second.join("Fixture.rureal.json"), sample_shard(true).to_string())
        .expect("write reversed shard");
    common::write_manifest(&reflection_second);
    generate_workspace(&reflection_second, &second.path().join("workspace"), &[])
        .expect("second generation");
    let second_root = generated_root_from_reflection(&reflection_second);
    assert_eq!(
        first_module_bytes,
        fs::read(module_glue_path(&second_root, "RurealExampleEditor", "Fixture"))
            .expect("second module bytes")
    );
    assert_eq!(
        first_aggregate_bytes,
        fs::read(aggregate_glue_path(&second_root, "RurealExampleEditor"))
            .expect("second aggregate bytes")
    );

    std::thread::sleep(Duration::from_millis(25));
    let module_modified =
        fs::metadata(&first_module).expect("module metadata").modified().expect("module mtime");
    let aggregate_modified = fs::metadata(&first_aggregate)
        .expect("aggregate metadata")
        .modified()
        .expect("aggregate mtime");
    let repeat = generate_workspace(&reflection_first, &first.path().join("workspace"), &[])
        .expect("repeat generation");
    assert!(!repeat.changed);
    assert_eq!(first_report.abi_fingerprint, repeat.abi_fingerprint);
    assert_eq!(
        module_modified,
        fs::metadata(&first_module).expect("repeat metadata").modified().unwrap()
    );
    assert_eq!(
        aggregate_modified,
        fs::metadata(&first_aggregate).expect("repeat metadata").modified().unwrap()
    );

    let leftovers: Vec<_> = collect_files(&first_root)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files left behind: {leftovers:?}");

    let mut changed_shard = sample_shard(false);
    changed_shard["types"].as_array_mut().expect("types array").push(class(
        "UDelta",
        "/Script/Fixture.UDelta",
        Vec::new(),
        Vec::new(),
    ));
    fs::write(reflection_first.join("Fixture.rureal.json"), changed_shard.to_string())
        .expect("write changed shard");
    common::write_manifest(&reflection_first);
    let changed = generate_workspace(&reflection_first, &first.path().join("workspace"), &[])
        .expect("regeneration after change");
    assert!(changed.changed);
    assert_ne!(first_report.abi_fingerprint, changed.abi_fingerprint);
    let regenerated = fs::read_to_string(&first_module).expect("read regenerated glue");
    assert!(regenerated.contains("/Script/Fixture.UDelta"));
    assert!(
        regenerated
            .contains(&format!("RurealGeneratedAbiFingerprint = \"{}\";", changed.abi_fingerprint))
    );
}

#[test]
fn input_file_order_does_not_change_glue() {
    let first = ScratchDirectory::new("file-order-first");
    let reflection_first = standard_reflection_dir(first.path());
    let one = with_engine(
        snapshot(vec![class("UOne", "/Script/FixtureA.UOne", Vec::new(), Vec::new())]),
        "RurealExampleEditor",
        "FixtureA",
    );
    let two = with_engine(
        snapshot(vec![class("UTwo", "/Script/FixtureB.UTwo", Vec::new(), Vec::new())]),
        "RurealExampleEditor",
        "FixtureB",
    );
    fs::write(reflection_first.join("A.rureal.json"), one.to_string()).expect("write A");
    fs::write(reflection_first.join("B.rureal.json"), two.to_string()).expect("write B");
    common::write_manifest(&reflection_first);
    generate_workspace(&reflection_first, &first.path().join("workspace"), &[])
        .expect("first order");

    let second = ScratchDirectory::new("file-order-second");
    let reflection_second = standard_reflection_dir(second.path());
    fs::write(reflection_second.join("A.rureal.json"), two.to_string()).expect("write A2");
    fs::write(reflection_second.join("B.rureal.json"), one.to_string()).expect("write B2");
    common::write_manifest(&reflection_second);
    generate_workspace(&reflection_second, &second.path().join("workspace"), &[])
        .expect("second order");

    let first_root = generated_root_from_reflection(&reflection_first);
    let second_root = generated_root_from_reflection(&reflection_second);
    for module in ["FixtureA", "FixtureB"] {
        assert_eq!(
            fs::read(module_glue_path(&first_root, "RurealExampleEditor", module)).unwrap(),
            fs::read(module_glue_path(&second_root, "RurealExampleEditor", module)).unwrap()
        );
    }
    assert_eq!(
        fs::read(aggregate_glue_path(&first_root, "RurealExampleEditor")).unwrap(),
        fs::read(aggregate_glue_path(&second_root, "RurealExampleEditor")).unwrap()
    );
}

#[test]
fn multiple_shards_modules_split_and_merge() {
    let scratch = ScratchDirectory::new("multi");
    let reflection = standard_reflection_dir(scratch.path());
    let core = with_engine(
        snapshot(vec![
            class("UOne", "/Script/CoreUObject.UOne", Vec::new(), Vec::new()),
            class("UTwo", "/Script/CoreUObject.UTwo", Vec::new(), Vec::new()),
        ]),
        "RurealExampleEditor",
        "CoreUObject",
    );
    let engine = with_engine(
        snapshot(vec![structure(
            "FWorld",
            "/Script/Engine.FWorld",
            vec![common::field("Seed", scalar("Int32"))],
        )]),
        "RurealExampleEditor",
        "Engine",
    );
    let other = with_engine(
        snapshot(vec![enumeration(
            "EOther",
            "/Script/OtherModule.EOther",
            "UInt8",
            false,
            vec![variant("EOther::Only", 0)],
        )]),
        "RurealExampleEditor",
        "OtherModule",
    );
    for (name, value) in [
        ("CoreUObject.rureal.json", core),
        ("Engine.rureal.json", engine),
        ("Other.rureal.json", other),
    ] {
        fs::write(reflection.join(name), value.to_string()).expect("write shard");
    }
    common::write_manifest(&reflection);

    let report = generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect("multi-module generation");
    let generated_root = generated_root_from_reflection(&reflection);
    let core_file = module_glue_path(&generated_root, "RurealExampleEditor", "CoreUObject");
    let engine_file = module_glue_path(&generated_root, "RurealExampleEditor", "Engine");
    let other_file = module_glue_path(&generated_root, "RurealExampleEditor", "OtherModule");
    let main_aggregate = aggregate_glue_path(&generated_root, "RurealExampleEditor");
    for path in [&core_file, &engine_file, &other_file, &main_aggregate] {
        assert!(path.is_file(), "missing {}", path.display());
    }
    assert_eq!(report.generated_cpp_glue.len(), 4);

    let core_content = fs::read_to_string(&core_file).expect("read core glue");
    assert_cpp_balanced(&core_content);
    assert!(core_content.contains("ReflectedTypeCount = 2u;"));
    assert!(core_content.contains("/Script/CoreUObject.UOne"));
    assert!(core_content.contains("/Script/CoreUObject.UTwo"));
    assert!(
        core_content.find("/Script/CoreUObject.UOne")
            < core_content.find("/Script/CoreUObject.UTwo")
    );
    let core_fingerprints: Vec<String> = report
        .shard_fingerprints
        .iter()
        .filter(|entry| entry.source.ends_with("CoreUObject.rureal.json"))
        .map(|entry| entry.fingerprint.clone())
        .collect();
    assert_eq!(core_fingerprints.len(), 1);
    let expected_core_fingerprint = artifact_abi_fingerprint(&core_fingerprints);
    assert!(core_content.contains(&format!(
        "RurealGeneratedModuleAbiFingerprint = \"{expected_core_fingerprint}\";"
    )));
    assert!(
        core_content
            .contains(&format!("RurealGeneratedAbiFingerprint = \"{}\";", report.abi_fingerprint))
    );

    let engine_content = fs::read_to_string(&engine_file).expect("read engine glue");
    assert!(engine_content.contains("ReflectedTypeCount = 1u;"));
    assert!(engine_content.contains("/Script/Engine.FWorld"));
    assert!(!engine_content.contains("/Script/CoreUObject.UOne"));
    assert!(
        engine_content
            .contains(&format!("RurealGeneratedAbiFingerprint = \"{}\";", report.abi_fingerprint))
    );

    let aggregate = fs::read_to_string(&main_aggregate).expect("read aggregate");
    assert_cpp_balanced(&aggregate);
    assert!(aggregate.contains("ModuleCount = 3u;"));
    let core_include =
        aggregate.find("#include \"CoreUObject/RurealGeneratedGlue.inl\"").expect("core include");
    let engine_include =
        aggregate.find("#include \"Engine/RurealGeneratedGlue.inl\"").expect("engine include");
    let other_include =
        aggregate.find("#include \"OtherModule/RurealGeneratedGlue.inl\"").expect("other include");
    assert!(core_include < engine_include);
    assert!(engine_include < other_include);
    assert!(aggregate.contains("\"CoreUObject\","));
    assert!(aggregate.contains("\"Engine\","));
    assert!(aggregate.contains("\"OtherModule\","));

    let other_content = fs::read_to_string(&other_file).expect("read other glue");
    assert!(other_content.contains("TargetName = \"RurealExampleEditor\";"));
    assert!(other_content.contains("ModuleName = \"OtherModule\";"));
}

#[test]
fn mixed_target_identity_is_rejected_without_generating_glue() {
    let scratch = ScratchDirectory::new("mixed-identity");
    let reflection = standard_reflection_dir(scratch.path());
    let first = with_engine(
        snapshot(vec![class("UOne", "/Script/CoreUObject.UOne", Vec::new(), Vec::new())]),
        "RurealExampleEditor",
        "CoreUObject",
    );
    let mut second = with_engine(
        snapshot(vec![class("UTwo", "/Script/Engine.UTwo", Vec::new(), Vec::new())]),
        "RurealExampleEditor",
        "Engine",
    );
    second["engine"]["targetType"] = json!("Game");
    fs::write(reflection.join("Core.rureal.json"), first.to_string()).expect("write first");
    fs::write(reflection.join("Engine.rureal.json"), second.to_string()).expect("write second");
    common::write_manifest(&reflection);
    let error = generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect_err("mixed target identity must fail");
    assert!(error.contains("mixed reflection snapshot identity"), "{error}");
    assert!(error.contains("targetType"), "{error}");
    assert!(!generated_root_from_reflection(&reflection).exists());
}

#[test]
fn strict_manifest_rejects_missing_corrupt_and_mismatched_corpus() {
    let scratch = ScratchDirectory::new("strict-missing");
    let reflection = standard_reflection_dir(scratch.path());
    fs::write(reflection.join("Fixture.rureal.json"), sample_shard(false).to_string())
        .expect("write shard");
    let error = generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect_err("missing manifest must fail");
    assert!(error.contains("RurealSchema.json"), "{error}");
    assert!(error.contains("missing reflection snapshot manifest"), "{error}");
    assert!(!generated_root_from_reflection(&reflection).exists());

    common::write_manifest(&reflection);
    let manifest_path = reflection.join(rureal_codegen::SCHEMA_IDENTITY_FILE);
    let mut manifest: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).expect("manifest"))
            .expect("manifest json");
    manifest["shards"][0]["hash"] =
        json!("sha256:0000000000000000000000000000000000000000000000000000000000000000");
    fs::write(&manifest_path, manifest.to_string()).expect("write mismatched manifest");
    let error = generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect_err("manifest hash mismatch must fail");
    assert!(error.contains("manifest hash") || error.contains("hash mismatch"), "{error}");
    assert!(!generated_root_from_reflection(&reflection).exists());

    fs::write(&manifest_path, b"{not json").expect("write corrupt manifest");
    let error = generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect_err("corrupt manifest must fail");
    assert!(error.contains("invalid JSON"), "{error}");
    assert!(!generated_root_from_reflection(&reflection).exists());
}

#[test]
fn legacy_v2_snapshot_is_rejected_without_generating_glue() {
    let scratch = ScratchDirectory::new("legacy-rejected");
    let reflection = standard_reflection_dir(scratch.path());
    let legacy = json!({
        "schemaVersion": 2,
        "irVersion": 1,
        "module": "LegacyModule",
        "classes": [{
            "name": "LegacyFixture",
            "path": "/Script/LegacyModule.LegacyFixture",
            "interfaces": [],
            "properties": [{
                "name": "Health",
                "type": {"kind": "double"},
                "metadata": {"Category": "Fixture"}
            }],
            "functions": []
        }],
        "structs": [],
        "enums": []
    });
    fs::write(reflection.join("Legacy.rureal.json"), legacy.to_string())
        .expect("write legacy shard");
    common::write_manifest(&reflection);

    let error = generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect_err("schema v2 must be rejected");
    assert!(error.contains("Legacy.rureal.json"), "{error}");
    assert!(error.contains("[incompatible_version]"), "{error}");
    assert!(
        error.contains(&format!("expected schemaVersion {SCHEMA_VERSION}, irVersion {IR_VERSION}")),
        "{error}"
    );
    assert!(error.contains("got schemaVersion 2, irVersion 1"), "{error}");
    assert!(error.contains("Rebuild the Unreal target"), "{error}");
    assert!(error.contains("regenerate the bindings"), "{error}");

    let generated_root = generated_root_from_reflection(&reflection);
    let module_file = module_glue_path(&generated_root, "legacy%3ALegacyModule", "LegacyModule");
    let aggregate_file = aggregate_glue_path(&generated_root, "legacy%3ALegacyModule");
    assert!(!module_file.exists(), "unexpected {}", module_file.display());
    assert!(!aggregate_file.exists(), "unexpected {}", aggregate_file.display());
}

#[test]
fn path_and_cpp_escaping_handles_untrusted_engine_identity() {
    let scratch = ScratchDirectory::new("escaping");
    let reflection = standard_reflection_dir(scratch.path());
    let target = "../Evil:Target\n\"q\"";
    let module = "Bad Module\\q";
    let class_path = format!("/Script/{module}.UQuoted");
    let shard = with_engine(
        snapshot(vec![class("UQuoted", &class_path, Vec::new(), Vec::new())]),
        target,
        module,
    );
    fs::write(reflection.join("Escape.rureal.json"), shard.to_string())
        .expect("write escaping shard");
    common::write_manifest(&reflection);

    let report = generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect("untrusted engine identity still generates safely");
    let generated_root = generated_root_from_reflection(&reflection);
    let safe_target = "%2E%2E%2FEvil%3ATarget%0A%22q%22";
    let safe_module = "Bad%20Module%5Cq";
    let module_file = module_glue_path(&generated_root, safe_target, safe_module);
    assert!(module_file.is_file(), "missing {}", module_file.display());
    assert!(module_file.starts_with(&generated_root));
    assert!(aggregate_glue_path(&generated_root, safe_target).is_file());
    assert_eq!(report.generated_cpp_glue.len(), 2);

    let content = fs::read_to_string(&module_file).expect("read escaped glue");
    assert_cpp_balanced(&content);
    assert!(content.contains("TargetName = \"../Evil:Target\\n\\\"q\\\"\";"));
    assert!(content.contains("TargetType = \"Editor\";"));
    assert!(content.contains("ModuleName = \"Bad Module\\\\q\";"));
    for file in collect_files(&generated_root) {
        assert!(file.starts_with(&generated_root));
        assert_eq!(
            file.file_name().and_then(|name| name.to_str()),
            Some("RurealGeneratedGlue.inl")
        );
    }
    assert!(!scratch.path().join("Evil:Target").exists());
}

#[test]
fn fallback_layout_writes_under_reflection_and_invalid_input_writes_nothing() {
    let scratch = ScratchDirectory::new("fallback");
    let reflection = scratch.path().join("CustomReflection");
    fs::create_dir_all(&reflection).expect("create custom reflection");
    fs::write(reflection.join("Fixture.rureal.json"), sample_shard(false).to_string())
        .expect("write shard");
    common::write_manifest(&reflection);
    generate_workspace(&reflection, &scratch.path().join("workspace"), &[])
        .expect("fallback generation");
    let module_file =
        module_glue_path(&reflection.join("Generated"), "RurealExampleEditor", "Fixture");
    assert!(module_file.is_file(), "missing {}", module_file.display());
    assert!(!scratch.path().join("Generated").exists());

    let invalid = ScratchDirectory::new("invalid");
    let invalid_reflection = standard_reflection_dir(invalid.path());
    let invalid_shard = with_engine(
        snapshot(vec![class(
            "UBroken",
            "/Script/Fixture.UBroken",
            vec![property("Missing", common::struct_type("/Script/Fixture.Missing"))],
            Vec::new(),
        )]),
        "RurealExampleEditor",
        "Fixture",
    );
    fs::write(invalid_reflection.join("Broken.rureal.json"), invalid_shard.to_string())
        .expect("write invalid shard");
    common::write_manifest(&invalid_reflection);
    let error = generate_workspace(&invalid_reflection, &invalid.path().join("workspace"), &[])
        .expect_err("invalid snapshot must fail");
    assert!(error.contains("unknown_type_reference"), "{error}");
    let invalid_generated = generated_root_from_reflection(&invalid_reflection);
    assert!(!invalid_generated.exists());

    let empty_engine = ScratchDirectory::new("empty-engine");
    let empty_reflection = standard_reflection_dir(empty_engine.path());
    let mut empty_shard = sample_shard(false);
    empty_shard["engine"]["target"] = json!("   ");
    fs::write(empty_reflection.join("Empty.rureal.json"), empty_shard.to_string())
        .expect("write empty engine shard");
    common::write_manifest(&empty_reflection);
    let empty_error =
        generate_workspace(&empty_reflection, &empty_engine.path().join("workspace"), &[])
            .expect_err("empty engine identity must fail");
    assert!(empty_error.contains("identity"), "{empty_error}");
    assert!(!generated_root_from_reflection(&empty_reflection).exists());
}
