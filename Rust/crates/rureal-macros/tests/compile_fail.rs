//! Compile-fail checks for macro diagnostics.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

fn fixture_command(source: &str) -> (PathBuf, std::process::Output) {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = crate_dir
        .parent()
        .and_then(Path::parent)
        .expect("rureal-macros lives under the Rust workspace");
    let directory: PathBuf = workspace_root
        .join("target")
        .join("rureal-macros-compile-fail")
        .join(format!("{}-{}", std::process::id(), NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)));

    let source_dir = directory.join("src");
    fs::create_dir_all(&source_dir).expect("create fixture source directory");
    fs::write(source_dir.join("lib.rs"), source).expect("write fixture source");

    let manifest = format!(
        "[package]\nname = \"rureal-compile-fail-fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\nrureal = {{ path = {:?} }}\n\n[workspace]\n",
        workspace_root.join("crates/rureal")
    );
    fs::write(directory.join("Cargo.toml"), manifest).expect("write fixture manifest");

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .arg("check")
        .arg("--quiet")
        .arg("--manifest-path")
        .arg(directory.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", directory.join("target"))
        .output()
        .expect("run cargo check");
    (directory, output)
}

fn compile_failure(source: &str) -> String {
    let (directory, output) = fixture_command(source);
    if output.status.success() {
        let _ = fs::remove_dir_all(&directory);
        panic!("fixture unexpectedly compiled");
    }

    let stderr = String::from_utf8_lossy(&output.stderr)
        .replace(&directory.display().to_string(), "<fixture>");
    let _ = fs::remove_dir_all(&directory);
    stderr
}

fn compile_success(source: &str) {
    let (directory, output) = fixture_command(source);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr)
            .replace(&directory.display().to_string(), "<fixture>");
        let _ = fs::remove_dir_all(&directory);
        panic!("fixture failed to compile:\n{stderr}");
    }
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn unmapped_struct_property_requires_script_type_metadata() {
    let stderr = compile_failure(
        r#"
use rureal::prelude::*;

struct UnknownStruct;

#[uclass]
struct UProbe {
    #[uproperty]
    value: UnknownStruct,
}

impl Default for UProbe {
    fn default() -> Self {
        Self { value: UnknownStruct }
    }
}
"#,
    );

    assert!(
        stderr.contains("`UnknownStruct` is not a reflected script type"),
        "unexpected diagnostics:\n{stderr}"
    );
    assert!(stderr.contains("ScriptTypeMeta"), "unexpected diagnostics:\n{stderr}");
    assert!(stderr.contains("#[ustruct]"), "unexpected diagnostics:\n{stderr}");
    assert!(stderr.contains("#[uenum]"), "unexpected diagnostics:\n{stderr}");
}

#[test]
fn unmapped_foreign_parameter_requires_script_type_metadata() {
    let stderr = compile_failure(
        r#"
use rureal::prelude::*;

struct ForeignThing;

#[uclass]
#[derive(Default)]
struct UProbe;

#[ufunction]
impl UProbe {
    fn accept(&self, value: ForeignThing) {
        let _ = value;
    }
}
"#,
    );

    assert!(
        stderr.contains("`ForeignThing` is not a reflected script type"),
        "unexpected diagnostics:\n{stderr}"
    );
    assert!(stderr.contains("ScriptTypeMeta"), "unexpected diagnostics:\n{stderr}");
}

#[test]
fn checked_struct_sync_compiles_for_all_field_kinds() {
    compile_success(
        r#"
use rureal::prelude::*;

#[uenum(path = "/Script/Test.EProbeMode")]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum EProbeMode {
    #[default]
    Idle,
    Active,
}

#[ustruct(path = "/Script/Test.FProbeNested")]
#[derive(Clone, Copy, Default)]
pub struct FProbeNested {
    #[uproperty]
    pub count: i32,
}

#[ustruct(path = "/Script/Test.FProbeFields")]
pub struct FProbeFields {
    #[uproperty]
    pub scalar: i32,
    #[uproperty]
    pub text: String,
    #[uproperty]
    pub name: FName,
    #[uproperty]
    pub rich: FText,
    #[uproperty]
    pub utf8: FUtf8String,
    #[uproperty(blueprint_read_only)]
    pub field_path: FFieldPath,
    #[uproperty]
    pub object: UObj,
    #[uproperty]
    pub weak: WeakObjectPtr,
    #[uproperty]
    pub lazy: LazyObjectPtr,
    #[uproperty]
    pub interface: UInterface,
    #[uproperty]
    pub class: SubclassOf,
    #[uproperty(blueprint_read_only)]
    pub soft: SoftObjectPtr,
    #[uproperty(blueprint_read_only)]
    pub soft_class: SoftClassPtr,
    #[uproperty(name = "Mode")]
    pub mode: EProbeMode,
    #[uproperty]
    pub items: RsArray<FText>,
    #[uproperty]
    pub values: RsMap<String, i32>,
    #[uproperty]
    pub tags: RsSet<FName>,
    #[uproperty]
    pub optional: Option<i32>,
    #[uproperty(struct_path = "/Script/Test.FProbeNested")]
    pub nested: FProbeNested,
    #[uproperty]
    pub metadata: FKey,
}

impl Default for FProbeFields {
    fn default() -> Self {
        Self {
            scalar: 0,
            text: String::new(),
            name: FName::new(""),
            rich: FText::new(""),
            utf8: FUtf8String::new(""),
            field_path: FFieldPath::new(""),
            object: UObj::from_id(0),
            weak: WeakObjectPtr::default(),
            lazy: LazyObjectPtr::default(),
            interface: UInterface::default(),
            class: SubclassOf::default(),
            soft: SoftObjectPtr::default(),
            soft_class: SoftClassPtr::default(),
            mode: EProbeMode::default(),
            items: RsArray::new(),
            values: RsMap::new(),
            tags: RsSet::new(),
            optional: None,
            nested: FProbeNested::default(),
            metadata: FKey::default(),
        }
    }
}
"#,
    );
}

#[test]
fn macro_declared_types_emit_metadata_and_compile_without_explicit_paths() {
    compile_success(
        r#"
use rureal::prelude::*;

#[uenum(path = "/Script/Test.EProbeMode")]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum EProbeMode {
    #[default]
    Idle,
    Active,
}

#[ustruct(path = "/Script/Test.FProbeStats")]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FProbeStats {
    #[uproperty]
    pub count: i32,
}

#[uclass(path = "/Script/Test.UProbe_C")]
#[derive(Default)]
pub struct UProbe {
    #[uproperty]
    mode: EProbeMode,
    #[uproperty]
    stats: FProbeStats,
    #[uproperty]
    tags: GameplayTagContainer,
    #[uproperty]
    key: FKey,
}

#[ufunction(server)]
impl UProbe {
    fn set_mode(&mut self, mode: EProbeMode) {
        self.mode = mode;
    }
}

#[ufunction]
impl UProbe {
    fn get_mode(&self) -> EProbeMode {
        self.mode
    }
}
"#,
    );
}
