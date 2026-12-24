//! P3 隔离工作区：模块依赖/SCC/包图、手写扩展、跨模块继承与确定性。
//!
//! 使用完全合成的 UHT 快照；测试内创建独立临时输出目录并在结束时清理。

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use rureal_codegen::{
    WorkspaceExtension, WorkspaceGenerateReport, generate_workspace, validate_corpus,
};
use serde_json::{Value, json};

use common::{
    array_type, class, class_with_super, object_type, ordinary_function, property, scalar,
    snapshot, struct_type, structure, structure_with_alignment,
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
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("rureal-codegen-p3").join(
            format!("{label}-{}-{}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::Relaxed)),
        );
    fs::create_dir_all(&directory).expect("create scratch directory");
    Scratch(directory)
}

fn shard(module: &str, types: Vec<Value>) -> Value {
    let mut value = snapshot(types);
    value["engine"]["module"] = json!(module);
    value
}

fn external_ref(kind: &str, path: &str) -> Value {
    let mut value = common::external_type(kind, path);
    value["reasonCode"] = json!("ExportedInOtherModule");
    value["reason"] = json!("defined in another UHT module shard in this session");
    value
}

fn with_externals(mut value: Value, externals: Vec<Value>) -> Value {
    value["externalTypes"] = Value::Array(externals);
    value
}

fn fixture_shards(include_temp: bool) -> Vec<(String, Value)> {
    let mut shards = vec![
        (
            "CoreUObject".to_string(),
            shard(
                "CoreUObject",
                vec![
                    structure_with_alignment(
                        "FPlane",
                        "/Script/CoreUObject.Plane",
                        16,
                        vec![
                            common::field("X", scalar("Double")),
                            common::field("Y", scalar("Double")),
                            common::field("Z", scalar("Double")),
                            common::field("W", scalar("Double")),
                        ],
                    ),
                    structure(
                        "FVector",
                        "/Script/CoreUObject.Vector",
                        vec![
                            common::field("X", scalar("Double")),
                            common::field("Y", scalar("Double")),
                            common::field("Z", scalar("Double")),
                        ],
                    ),
                ],
            ),
        ),
        (
            "Engine".to_string(),
            with_externals(
                shard(
                    "Engine",
                    vec![
                        class(
                            "AActor",
                            "/Script/Engine.Actor",
                            vec![property("Location", struct_type("/Script/CoreUObject.Vector"))],
                            vec![ordinary_function(
                                "GetLocation",
                                Vec::new(),
                                Some(struct_type("/Script/CoreUObject.Vector")),
                            )],
                        ),
                        class(
                            "UContainerHolder",
                            "/Script/Engine.ContainerHolder",
                            vec![property(
                                "Items",
                                array_type(struct_type("/Script/CoreUObject.Vector")),
                            )],
                            Vec::new(),
                        ),
                        class(
                            "UEngineCycle",
                            "/Script/Engine.EngineCycle",
                            vec![property(
                                "Echo",
                                object_type("Object", Some("/Script/PluginEcho.Echo")),
                            )],
                            Vec::new(),
                        ),
                    ],
                ),
                vec![
                    external_ref("Struct", "/Script/CoreUObject.Vector"),
                    external_ref("Class", "/Script/PluginEcho.Echo"),
                ],
            ),
        ),
        (
            "PluginEcho".to_string(),
            with_externals(
                shard(
                    "PluginEcho",
                    vec![class(
                        "UEcho",
                        "/Script/PluginEcho.Echo",
                        vec![property(
                            "Anchor",
                            object_type("Object", Some("/Script/Engine.Actor")),
                        )],
                        Vec::new(),
                    )],
                ),
                vec![external_ref("Class", "/Script/Engine.Actor")],
            ),
        ),
        (
            "Alpha".to_string(),
            with_externals(
                shard(
                    "Alpha",
                    vec![class_with_super(
                        class(
                            "UAlphaActor",
                            "/Script/Alpha.AlphaActor",
                            vec![
                                property(
                                    "Points",
                                    array_type(struct_type("/Script/CoreUObject.Vector")),
                                ),
                                property("Beta", object_type("Object", Some("/Script/Beta.Beta"))),
                            ],
                            Vec::new(),
                        ),
                        "/Script/Engine.Actor",
                    )],
                ),
                vec![
                    external_ref("Class", "/Script/Engine.Actor"),
                    external_ref("Struct", "/Script/CoreUObject.Vector"),
                    external_ref("Class", "/Script/Beta.Beta"),
                ],
            ),
        ),
        (
            "Beta".to_string(),
            with_externals(
                shard(
                    "Beta",
                    vec![class(
                        "UBeta",
                        "/Script/Beta.Beta",
                        vec![property("Gamma", object_type("Object", Some("/Script/Gamma.Gamma")))],
                        Vec::new(),
                    )],
                ),
                vec![external_ref("Class", "/Script/Gamma.Gamma")],
            ),
        ),
        (
            "Gamma".to_string(),
            with_externals(
                shard(
                    "Gamma",
                    vec![class(
                        "UGamma",
                        "/Script/Gamma.Gamma",
                        vec![property(
                            "Alpha",
                            object_type("Object", Some("/Script/Alpha.AlphaActor")),
                        )],
                        Vec::new(),
                    )],
                ),
                vec![external_ref("Class", "/Script/Alpha.AlphaActor")],
            ),
        ),
        (
            "Delta".to_string(),
            with_externals(
                shard(
                    "Delta",
                    vec![class_with_super(
                        class(
                            "UDelta",
                            "/Script/Delta.Delta",
                            vec![property(
                                "Vectors",
                                array_type(struct_type("/Script/CoreUObject.Vector")),
                            )],
                            Vec::new(),
                        ),
                        "/Script/Alpha.AlphaActor",
                    )],
                ),
                vec![
                    external_ref("Class", "/Script/Alpha.AlphaActor"),
                    external_ref("Struct", "/Script/CoreUObject.Vector"),
                ],
            ),
        ),
        (
            "First".to_string(),
            shard("First", vec![class("UThing", "/Script/First.Thing", Vec::new(), Vec::new())]),
        ),
        (
            "Second".to_string(),
            shard("Second", vec![class("UThing", "/Script/Second.Thing", Vec::new(), Vec::new())]),
        ),
        (
            "Keywords".to_string(),
            shard(
                "Keywords",
                vec![
                    class("UEnum", "/Script/Keywords.Enum", Vec::new(), Vec::new()),
                    class("UCon", "/Script/Keywords.Con", Vec::new(), Vec::new()),
                    class("UType", "/Script/Keywords.Type", Vec::new(), Vec::new()),
                ],
            ),
        ),
        (
            "Custom".to_string(),
            shard(
                "Custom",
                vec![class("UCustomType", "/Script/Custom.CustomType", Vec::new(), Vec::new())],
            ),
        ),
        ("EmptyModule".to_string(), shard("EmptyModule", Vec::new())),
    ];
    if include_temp {
        shards.push((
            "PluginTemp".to_string(),
            shard(
                "PluginTemp",
                vec![class("UTemp", "/Script/PluginTemp.Temp", Vec::new(), Vec::new())],
            ),
        ));
    }
    shards
}

fn write_reflection(directory: &Path, include_temp: bool, shuffle_manifest_order: bool) {
    write_reflection_identity(directory, include_temp, shuffle_manifest_order, false);
}

fn write_reflection_identity(
    directory: &Path,
    include_temp: bool,
    shuffle_manifest_order: bool,
    game: bool,
) {
    fs::create_dir_all(directory).expect("create reflection directory");
    let mut shards = fixture_shards(include_temp);
    if game {
        for (_, value) in &mut shards {
            value["engine"]["target"] = json!("RurealExample");
            value["engine"]["targetType"] = json!("Game");
        }
    }
    if shuffle_manifest_order {
        shards.reverse();
    }
    for (module, value) in &shards {
        fs::write(directory.join(format!("{module}.rureal.json")), value.to_string())
            .expect("write shard");
    }
    common::write_manifest(directory);
    if shuffle_manifest_order {
        reverse_manifest_orders(directory);
    }
    validate_corpus(directory).expect("fixture corpus validates");
}

fn reverse_manifest_orders(directory: &Path) {
    for (file, key) in [("RurealSchema.json", "shards"), ("RurealModules.json", "modules")] {
        let path = directory.join(file);
        let text = fs::read_to_string(&path).expect("read manifest");
        let mut value: Value = serde_json::from_str(&text).expect("parse manifest");
        value[key].as_array_mut().expect("manifest array").reverse();
        fs::write(&path, serde_json::to_string_pretty(&value).expect("render manifest"))
            .expect("write manifest");
    }
}

fn relative_from(from_dir: &Path, to: &Path) -> String {
    let from = absolute(from_dir);
    let to = absolute(to);
    let from_components: Vec<Component<'_>> = from.components().collect();
    let to_components: Vec<Component<'_>> = to.components().collect();
    let mut common = 0usize;
    while common < from_components.len()
        && common < to_components.len()
        && component_eq(&from_components[common], &to_components[common])
    {
        common += 1;
    }
    let mut parts = Vec::new();
    for _ in common..from_components.len() {
        parts.push("..".to_string());
    }
    for component in &to_components[common..] {
        parts.push(component.as_os_str().to_string_lossy().to_string());
    }
    parts.join("/")
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().expect("current dir").join(path)
    }
}

fn component_eq(left: &Component<'_>, right: &Component<'_>) -> bool {
    match (left, right) {
        (Component::Prefix(a), Component::Prefix(b)) => {
            format!("{a:?}").eq_ignore_ascii_case(&format!("{b:?}"))
        }
        (Component::RootDir, Component::RootDir) => true,
        (Component::CurDir, Component::CurDir) => true,
        (Component::ParentDir, Component::ParentDir) => true,
        (Component::Normal(a), Component::Normal(b)) => {
            if cfg!(windows) {
                a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
            } else {
                a == b
            }
        }
        _ => false,
    }
}

fn sdk_plane_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("rureal-engine")
        .join("src")
        .join("plane.rs")
}

fn workspace_extensions(workspace: &Path) -> Vec<WorkspaceExtension> {
    let plane_relative = relative_from(&workspace.join("engine").join("src"), &sdk_plane_path());
    vec![
        WorkspaceExtension::new("CoreUObject", "plane_ext", plane_relative)
            .provides("/Script/CoreUObject.Plane", "inherent:new")
            .provides("/Script/CoreUObject.Plane", "inherent:normal")
            .provides("/Script/CoreUObject.Plane", "trait:StructSync")
            .provides("/Script/CoreUObject.Plane", "trait:RurealValue")
            .provides("/Script/CoreUObject.Plane", "trait:ScriptStructInfo"),
        WorkspaceExtension::new("CoreUObject", "vector_ext", "extensions/vector_ext.rs")
            .depends_on("/Script/CoreUObject.Vector")
            .provides("/Script/CoreUObject.Vector", "inherent:new")
            .provides("/Script/CoreUObject.Vector", "inherent:dot"),
        WorkspaceExtension::new("Delta", "delta_ext", "extensions/delta_ext.rs")
            .depends_on("/Script/Delta.Delta")
            .provides("/Script/Delta.Delta", "inherent:custom_ping"),
        WorkspaceExtension::new("Custom", "custom_ext", "extensions/custom_ext.rs")
            .owns("/Script/Custom.CustomType")
            .provides("/Script/Custom.CustomType", "inherent:marker"),
    ]
}

fn write_extension_sources(workspace: &Path) {
    let vector_dir = workspace.join("engine").join("src").join("extensions");
    fs::create_dir_all(&vector_dir).expect("create vector extension dir");
    fs::write(
        vector_dir.join("vector_ext.rs"),
        r#"use crate::core_uobject::FVector;

impl FVector {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };
    pub const UP: Self = Self { x: 0.0, y: 0.0, z: 1.0 };

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn normalized(self) -> Self {
        let length = self.length();
        if length > f64::EPSILON {
            Self::new(self.x / length, self.y / length, self.z / length)
        } else {
            Self::new(0.0, 0.0, 0.0)
        }
    }
}
"#,
    )
    .expect("write vector extension");

    let delta_dir = workspace.join("modules").join("delta").join("src").join("extensions");
    fs::create_dir_all(&delta_dir).expect("create delta extension dir");
    fs::write(
        delta_dir.join("delta_ext.rs"),
        r#"use crate::delta::UDelta;

impl UDelta {
    pub fn custom_ping(&self) -> bool {
        true
    }
}
"#,
    )
    .expect("write delta extension");

    let custom_dir = workspace.join("modules").join("custom").join("src").join("extensions");
    fs::create_dir_all(&custom_dir).expect("create custom extension dir");
    fs::write(
        custom_dir.join("custom_ext.rs"),
        r#"#[derive(Clone, Copy, Debug, Default)]
pub struct UCustomType {
    value: u32,
}

impl UCustomType {
    pub fn marker(&self) -> u32 {
        self.value
    }
}
"#,
    )
    .expect("write custom extension");
}

fn read_tree(root: &Path) -> BTreeMap<String, String> {
    fn visit(root: &Path, current: &Path, output: &mut BTreeMap<String, String>) {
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
                output.insert(relative, fs::read_to_string(&path).expect("read generated file"));
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files);
    files
}

fn run_cargo(arguments: &[&str], manifest: &Path, target_dir: &Path) -> Result<String, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(arguments)
        .arg("--offline")
        .arg("--manifest-path")
        .arg(manifest)
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_INCREMENTAL", "0")
        .output()
        .map_err(|error| format!("cannot run cargo {arguments:?}: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err(format!(
            "cargo {arguments:?} failed with {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn node_dep_names(metadata: &Value) -> BTreeMap<String, BTreeSet<String>> {
    let package_names: BTreeMap<String, String> = metadata["packages"]
        .as_array()
        .expect("metadata packages")
        .iter()
        .map(|package| {
            (
                package["id"].as_str().expect("package id").to_string(),
                package["name"].as_str().expect("package name").to_string(),
            )
        })
        .collect();
    let mut result: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for node in metadata["resolve"]["nodes"].as_array().expect("resolve nodes") {
        let id = node["id"].as_str().expect("node id");
        let name = package_names.get(id).cloned().unwrap_or_else(|| id.to_string());
        let deps: BTreeSet<String> = node["deps"]
            .as_array()
            .expect("node deps")
            .iter()
            .map(|dep| {
                let dep_id = dep["pkg"].as_str().expect("dep id");
                package_names.get(dep_id).cloned().unwrap_or_else(|| dep_id.to_string())
            })
            .collect();
        result.insert(name, deps);
    }
    result
}

fn assert_acyclic(graph: &BTreeMap<String, BTreeSet<String>>) {
    fn visit(
        node: &str,
        graph: &BTreeMap<String, BTreeSet<String>>,
        visiting: &mut BTreeSet<String>,
        done: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        if done.contains(node) {
            return Ok(());
        }
        if !visiting.insert(node.to_string()) {
            return Err(format!("cycle through {node}"));
        }
        if let Some(edges) = graph.get(node) {
            for target in edges {
                if graph.contains_key(target) {
                    visit(target, graph, visiting, done)?;
                }
            }
        }
        visiting.remove(node);
        done.insert(node.to_string());
        Ok(())
    }
    let mut visiting = BTreeSet::new();
    let mut done = BTreeSet::new();
    for node in graph.keys() {
        visit(node, graph, &mut visiting, &mut done)
            .expect("generated dependency graph is acyclic");
    }
}

fn assert_metadata_contract(
    metadata: &Value,
    workspace: &Path,
    report: &WorkspaceGenerateReport,
    expected_sdk: &Path,
) {
    let packages = metadata["packages"].as_array().expect("metadata packages");
    let graph = node_dep_names(metadata);
    assert_acyclic(&graph);

    let package_by_name: BTreeMap<&str, &Value> =
        packages.iter().map(|package| (package["name"].as_str().expect("name"), package)).collect();
    assert_eq!(
        package_by_name
            .keys()
            .filter(|name| name.starts_with("rureal-")
                && !name.starts_with("rureal-core")
                && !name.starts_with("rureal-sys")
                && **name != "rureal-engine"
                && !name.starts_with("rureal-bindings"))
            .count(),
        0,
        "unexpected SDK/package entries: {:?}",
        package_by_name.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        package_by_name.keys().filter(|name| **name == "rureal-core").count(),
        1,
        "exactly one rureal-core runtime source"
    );
    let core = package_by_name["rureal-core"];
    let core_manifest = Path::new(core["manifest_path"].as_str().expect("core manifest path"));
    assert!(
        core_manifest.starts_with(expected_sdk),
        "rureal-core must come from the SDK: {}",
        core_manifest.display()
    );
    let engine = package_by_name["rureal-engine"];
    let engine_manifest =
        Path::new(engine["manifest_path"].as_str().expect("engine manifest path"));
    assert!(
        engine_manifest.starts_with(workspace),
        "generated engine must live in the workspace: {}",
        engine_manifest.display()
    );
    if let Some(sys) = package_by_name.get("rureal-sys") {
        let sys_manifest = Path::new(sys["manifest_path"].as_str().expect("sys manifest path"));
        assert!(sys_manifest.starts_with(expected_sdk), "rureal-sys must come from the SDK");
    }

    let group = report
        .packages
        .iter()
        .find(|package| package.kind == "group")
        .expect("project cycle merged into one group package");
    assert_eq!(group.modules, vec!["Alpha", "Beta", "Gamma"]);
    assert_eq!(group.dependencies, vec!["rureal-engine".to_string()]);

    let engine_package = report
        .packages
        .iter()
        .find(|package| package.name == "rureal-engine")
        .expect("engine package");
    assert_eq!(engine_package.modules, vec!["CoreUObject", "Engine", "PluginEcho"]);

    let delta = report
        .packages
        .iter()
        .find(|package| package.name == "rureal-bindings-delta")
        .expect("delta package");
    assert_eq!(delta.dependencies, vec![group.name.clone(), "rureal-engine".to_string()]);

    for package in &report.packages {
        let manifest = Path::new(
            package_by_name[package.name.as_str()]["manifest_path"]
                .as_str()
                .expect("manifest path"),
        );
        assert!(manifest.starts_with(workspace), "{} outside workspace", manifest.display());
        let mut expected: BTreeSet<String> = BTreeSet::new();
        expected.insert("rureal-core".to_string());
        if package.name == "rureal-engine" {
            expected.insert("rureal-sys".to_string());
        }
        expected.extend(package.dependencies.iter().cloned());
        let actual = graph.get(&package.name).cloned().unwrap_or_default();
        assert_eq!(actual, expected, "direct dependencies for {}", package.name);
    }
    let facade_expected: BTreeSet<String> = std::iter::once("rureal-core".to_string())
        .chain(report.packages.iter().map(|package| package.name.clone()))
        .collect();
    assert_eq!(graph.get("rureal-bindings").cloned().unwrap_or_default(), facade_expected);
    for package in &report.packages {
        assert!(
            !graph.get(&package.name).is_some_and(|deps| deps.contains("rureal-bindings")),
            "{} must not depend on the facade",
            package.name
        );
    }
}

fn write_consumer(directory: &Path, workspace: &Path) {
    fs::create_dir_all(directory.join("src")).expect("create consumer src");
    let bindings = relative_from(directory, &workspace.join("bindings"));
    let manifest = format!(
        "[package]\nname = \"p3-consumer\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\n\
         ue = {{ package = \"rureal-bindings\", path = {bindings:?} }}\n\n\
         [workspace]\n"
    );
    fs::write(directory.join("Cargo.toml"), manifest).expect("write consumer manifest");
    fs::write(
        directory.join("src").join("lib.rs"),
        r#"#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_variables)]

use ue::core_uobject::{FPlane, FVector};

pub fn alpha_identity(actor: &ue::alpha::UAlphaActor) -> &ue::engine::AActor {
    actor
}

pub fn delta_deref(actor: &ue::delta::UDelta) -> &ue::alpha::UAlphaActor {
    actor
}

pub fn containers(holder: ue::engine::UContainerHolder, delta: &ue::delta::UDelta) {
    let _items = holder.items();
    let _vectors = delta.vectors();
}

pub fn plane_methods() -> f64 {
    let plane = FPlane::new(0.0, 0.0, 1.0, 0.0);
    let point = FVector::new(0.0, 0.0, 2.0);
    plane.normal().dot(point) + plane.plane_dot(point)
}

pub fn delta_extension(actor: &ue::delta::UDelta) -> bool {
    actor.custom_ping()
}

pub fn same_name(
    first: ue::first::UThing,
    second: ue::second::UThing,
) -> (ue::first::UThing, ue::second::UThing) {
    (first, second)
}

pub fn keyword_types(
    _: ue::keywords::UEnum,
    _: ue::keywords::UCon,
    _: ue::keywords::UType,
) {
}

pub fn handwritten_type() -> u32 {
    ue::custom::UCustomType::default().marker()
}

pub fn engine_cycle(_: ue::plugin_echo::UEcho, _: ue::engine::UEngineCycle) {}
"#,
    )
    .expect("write consumer lib");
}

#[test]
fn synthetic_workspace_generates_compiles_and_matches_contract() {
    let scratch = scratch("full");
    let workspace = scratch.join("workspace");
    let reflection = scratch.join("Reflection");
    write_reflection(&reflection, true, false);
    let extensions = workspace_extensions(&workspace);
    let first = generate_workspace(&reflection, &workspace, &extensions)
        .expect("generate isolated workspace");
    assert!(first.changed);
    assert_eq!(
        first
            .engine_merged_cycles
            .iter()
            .filter(|line| line.contains("PluginEcho -> Engine"))
            .count(),
        1,
        "{:?}",
        first.engine_merged_cycles
    );
    assert!(first.engine_merged_cycles.iter().any(|line| line.contains("Engine -> PluginEcho")));

    let files = read_tree(&workspace);
    assert!(files.contains_key("Cargo.toml"));
    assert!(files.contains_key("RurealBindings.json"));
    assert!(files.contains_key("engine/Cargo.toml"));
    assert!(files.contains_key("engine/src/lib.rs"));
    assert!(files.contains_key("engine/src/core_uobject.rs"));
    assert!(files.contains_key("engine/src/core_uobject/plane.rs"));
    assert!(files.contains_key("engine/src/core_uobject/vector.rs"));
    assert!(files.contains_key("engine/src/plugin_echo/echo.rs"));
    assert!(files.contains_key("bindings/src/lib.rs"));
    assert!(files.contains_key("bindings/src/abi.rs"));
    assert!(files.keys().all(|path| !path.ends_with("mod.rs")), "{:?}", files.keys());
    assert!(files.contains_key("modules/keywords/src/keywords/con_.rs"));
    assert!(files.contains_key("modules/keywords/src/keywords/enum.rs"));
    assert!(files.contains_key("modules/keywords/src/keywords/type.rs"));
    let keywords_module = &files["modules/keywords/src/keywords.rs"];
    assert!(keywords_module.contains("mod con_;"), "{keywords_module}");
    assert!(keywords_module.contains("mod r#enum;"), "{keywords_module}");
    assert!(keywords_module.contains("mod r#type;"), "{keywords_module}");

    assert!(first.modules.iter().any(|module| {
        module.name == "EmptyModule"
            && module.empty
            && module.package.is_none()
            && !module.has_bindings
    }));
    assert!(first.modules.iter().any(|module| {
        module.name == "PluginEcho" && module.package.as_deref() == Some("rureal-engine")
    }));
    let custom_type = first
        .types
        .iter()
        .find(|item| item.type_path == "/Script/Custom.CustomType")
        .expect("owned custom type");
    assert_eq!(custom_type.owner, "handwritten:Custom:custom_ext");
    assert!(custom_type.file.is_none());
    let first_thing = first
        .types
        .iter()
        .find(|item| item.type_path == "/Script/First.Thing")
        .expect("first thing");
    let second_thing = first
        .types
        .iter()
        .find(|item| item.type_path == "/Script/Second.Thing")
        .expect("second thing");
    assert_eq!(first_thing.rust_name, "UThing");
    assert_eq!(second_thing.rust_name, "UThing");
    assert_ne!(first_thing.package, second_thing.package);

    let delta_source = &files["modules/delta/src/delta/delta.rs"];
    assert!(
        delta_source.contains("rureal_core::RsArray<rureal_engine::core_uobject::FVector>"),
        "{delta_source}"
    );
    assert!(delta_source.contains("rureal_bindings_group_"), "{delta_source}");
    let alpha_source = &files[&format!(
        "{}/src/alpha/alpha_actor.rs",
        first
            .packages
            .iter()
            .find(|package| package.kind == "group")
            .expect("group package")
            .directory
    )];
    assert!(
        alpha_source.contains("rureal_core::RsArray<rureal_engine::core_uobject::FVector>"),
        "{alpha_source}"
    );
    assert!(alpha_source.contains("rureal_engine::engine::AActor"), "{alpha_source}");
    let group_module = &files[&format!(
        "{}/src/alpha.rs",
        first
            .packages
            .iter()
            .find(|package| package.kind == "group")
            .expect("group package")
            .directory
    )];
    assert!(group_module.contains("pub use alpha_actor::UAlphaActor;"), "{group_module}");

    let index: Value =
        serde_json::from_str(&files["RurealBindings.json"]).expect("parse bindings index");
    assert!(index["files"].as_object().expect("index files").contains_key("engine/src/lib.rs"));
    assert_eq!(index["modules"].as_array().expect("index modules").len(), first.modules.len());
    assert!(index["engineMergedCycles"].as_array().expect("cycles").len() >= 2);

    let repeat = generate_workspace(&reflection, &workspace, &extensions).expect("repeat generate");
    assert!(!repeat.changed, "second generation with identical input must not rewrite files");

    write_extension_sources(&workspace);
    let target_dir = scratch.join("target");
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates")
        .parent()
        .expect("sdk root")
        .to_path_buf();
    let metadata_text = run_cargo(
        &["metadata", "--format-version", "1"],
        &workspace.join("Cargo.toml"),
        &target_dir,
    )
    .expect("cargo metadata");
    let metadata: Value = serde_json::from_str(&metadata_text).expect("parse cargo metadata");
    assert_metadata_contract(&metadata, &workspace, &first, &sdk);

    run_cargo(&["check", "--quiet"], &workspace.join("Cargo.toml"), &target_dir)
        .expect("generated workspace cargo check");

    let consumer = scratch.join("consumer");
    write_consumer(&consumer, &workspace);
    run_cargo(&["check", "--quiet"], &consumer.join("Cargo.toml"), &target_dir)
        .expect("consumer crate cargo check");

    // Delete the plugin module and regenerate into the same workspace.
    fs::remove_file(reflection.join("PluginTemp.rureal.json")).expect("remove PluginTemp shard");
    common::write_manifest(&reflection);
    let after_delete = generate_workspace(&reflection, &workspace, &extensions)
        .expect("generate after deleting plugin module");
    assert!(after_delete.changed);
    assert!(
        after_delete
            .packages
            .iter()
            .all(|package| package.modules.iter().all(|module| module != "PluginTemp"))
    );
    assert!(after_delete.modules.iter().all(|module| module.name != "PluginTemp"));
    assert!(!workspace.join("modules").join("plugin_temp").exists());
    let stale = read_tree(&workspace);
    assert!(stale.keys().all(|path| !path.contains("plugin_temp")), "{:?}", stale.keys());
    assert!(!stale["Cargo.toml"].contains("plugin_temp"));
    assert!(!stale["RurealBindings.json"].contains("PluginTemp"));
    let metadata_text = run_cargo(
        &["metadata", "--format-version", "1"],
        &workspace.join("Cargo.toml"),
        &target_dir,
    )
    .expect("cargo metadata after delete");
    let metadata: Value =
        serde_json::from_str(&metadata_text).expect("parse metadata after delete");
    let graph = node_dep_names(&metadata);
    assert_acyclic(&graph);
    assert!(!graph.contains_key("rureal-bindings-plugin-temp"));
    assert!(graph.values().all(|deps| !deps.contains("rureal-bindings-plugin-temp")));
}

#[test]
fn independent_game_target_cargo_graph_checks() {
    let scratch = scratch("game-target");
    let reflection = scratch.join("Reflection");
    write_reflection_identity(&reflection, false, false, true);
    let workspace = scratch.join("workspace");
    let report = generate_workspace(&reflection, &workspace, &[]).expect("generate Game workspace");
    let index: Value = serde_json::from_str(
        &fs::read_to_string(workspace.join("RurealBindings.json")).expect("read Game index"),
    )
    .expect("parse Game index");
    assert_eq!(index["identity"]["target"], json!("RurealExample"));
    assert_eq!(index["identity"]["targetType"], json!("Game"));
    assert!(report.packages.iter().any(|package| package.name == "rureal-engine"));
    let target_dir = scratch.join("target");
    let metadata_text = run_cargo(
        &["metadata", "--format-version", "1"],
        &workspace.join("Cargo.toml"),
        &target_dir,
    )
    .expect("Game cargo metadata");
    let metadata: Value = serde_json::from_str(&metadata_text).expect("parse Game metadata");
    assert_acyclic(&node_dep_names(&metadata));
    run_cargo(&["check", "--quiet"], &workspace.join("Cargo.toml"), &target_dir)
        .expect("Game workspace cargo check");
}

#[test]
fn shuffled_shard_order_produces_identical_workspace() {
    let scratch = scratch("determinism");
    let reflection_a = scratch.join("reflection-a");
    let reflection_b = scratch.join("reflection-b");
    write_reflection(&reflection_a, true, false);
    write_reflection(&reflection_b, true, true);
    let workspace_a = scratch.join("a").join("workspace");
    let workspace_b = scratch.join("b").join("workspace");
    let extensions_a = workspace_extensions(&workspace_a);
    let extensions_b = workspace_extensions(&workspace_b);
    generate_workspace(&reflection_a, &workspace_a, &extensions_a).expect("generate a");
    generate_workspace(&reflection_b, &workspace_b, &extensions_b).expect("generate b");
    let files_a = read_tree(&workspace_a);
    let files_b = read_tree(&workspace_b);
    assert_eq!(files_a, files_b, "shuffled shard order must produce identical output");
    assert_eq!(
        extensions_a.iter().map(|extension| extension.path.clone()).collect::<Vec<_>>(),
        extensions_b.iter().map(|extension| extension.path.clone()).collect::<Vec<_>>()
    );
}

#[test]
fn workspace_generation_is_the_only_supported_generation_chain() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(!manifest_dir.join("src/generator.rs").exists());
    assert!(!manifest_dir.join("src/render/summary.rs").exists());
    assert!(!manifest_dir.join("../../rureal-engine/build.rs").exists());
    let xtask_generate = include_str!("../../../xtask/src/generate.rs");
    // P6：默认生成并校验工作区；旧单文件 `generated.rs` 镜像入口已移除。
    assert!(xtask_generate.contains("--workspace"));
    assert!(xtask_generate.contains("generate_workspace"));
    assert!(!xtask_generate.contains("legacy_mode"));
    assert!(xtask_generate.contains("removed in P6"));
    // 手写扩展按 UHT 模块清单接入，并显式抑制拥有类型的生成定义。
    for needle in ["hit_result.rs", "input.rs", "transform.rs", "test_support.rs"] {
        assert!(xtask_generate.contains(needle), "missing handwritten extension '{needle}'");
    }
    assert!(xtask_generate.contains(".owns("));
    assert!(xtask_generate.contains(".provides("));
    assert!(xtask_generate.contains(".depends_on("));
    assert!(xtask_generate.contains(".test_only()"));
    assert!(xtask_generate.contains(".crate_root()"));
    let workspace = include_str!("../src/workspace.rs");
    assert!(workspace.contains("render_cpp::write_outputs"));
    assert!(workspace.contains("validate_owned_enum_contracts"));
    assert!(workspace.contains("handwritten_enum_conversion_missing"));
    let exporter = include_str!("../../../../Source/RurealGlue/Exporter/ReflectionExporter.cs");
    assert!(!exporter.contains("generate_workspace"));
}

#[test]
fn duplicate_type_ownership_and_provider_slots_are_rejected() {
    for (label, duplicate_kind) in [("owner", "owner"), ("slot", "slot")] {
        let scratch = scratch(label);
        let reflection = scratch.join("Reflection");
        fs::create_dir_all(&reflection).expect("create reflection");
        let shard =
            shard("Mod", vec![class("UThing", "/Script/Mod.Thing", Vec::new(), Vec::new())]);
        fs::write(reflection.join("Mod.rureal.json"), shard.to_string()).expect("write shard");
        common::write_manifest(&reflection);
        let extensions = if duplicate_kind == "owner" {
            vec![
                WorkspaceExtension::new("Mod", "ext_a", "a.rs").owns("/Script/Mod.Thing"),
                WorkspaceExtension::new("Mod", "ext_b", "b.rs").owns("/Script/Mod.Thing"),
            ]
        } else {
            vec![
                WorkspaceExtension::new("Mod", "ext_a", "a.rs")
                    .provides("/Script/Mod.Thing", "inherent:custom"),
                WorkspaceExtension::new("Mod", "ext_b", "b.rs")
                    .provides("/Script/Mod.Thing", "inherent:custom"),
            ]
        };
        let error = generate_workspace(&reflection, &scratch.join("workspace"), &extensions)
            .expect_err("duplicate provider must fail");
        assert!(error.contains("duplicate_provider"), "{error}");
        assert!(error.contains("Mod.Thing"), "{error}");
    }
}
