//! 项目与插件脚手架。

use std::fs;
use std::path::{Path, PathBuf};

use crate::project::find_project_root;

/// 类型向导支持的脚本类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScriptKind {
    Actor,
    Component,
    Object,
    Struct,
    Enum,
    Interface,
    Subsystem,
    PlayerController,
    GameMode,
    Widget,
    SaveGame,
    DeveloperSettings,
    AsyncAction,
    CheatManager,
    PrimaryDataAsset,
    ReplicatedObject,
    EditorSubsystem,
}

impl ScriptKind {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "actor" => Ok(Self::Actor),
            "component" => Ok(Self::Component),
            "object" => Ok(Self::Object),
            "struct" => Ok(Self::Struct),
            "enum" => Ok(Self::Enum),
            "interface" => Ok(Self::Interface),
            "subsystem" => Ok(Self::Subsystem),
            "player_controller" => Ok(Self::PlayerController),
            "game_mode" => Ok(Self::GameMode),
            "widget" => Ok(Self::Widget),
            "save_game" => Ok(Self::SaveGame),
            "developer_settings" => Ok(Self::DeveloperSettings),
            "async_action" => Ok(Self::AsyncAction),
            "cheat_manager" => Ok(Self::CheatManager),
            "primary_data_asset" => Ok(Self::PrimaryDataAsset),
            "replicated_object" => Ok(Self::ReplicatedObject),
            "editor_subsystem" => Ok(Self::EditorSubsystem),
            other => Err(format!(
                "unknown script kind '{other}'; expected actor, component, object, struct, enum, interface, subsystem, player_controller, game_mode, widget, save_game, developer_settings, async_action, cheat_manager, primary_data_asset, replicated_object or editor_subsystem"
            )),
        }
    }
}

struct ScaffoldType {
    name: String,
    kind: ScriptKind,
}

fn take_value(arguments: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let value = arguments
        .get(*index + 1)
        .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
        .ok_or_else(|| format!("{flag} requires a value"))?;
    *index += 1;
    Ok(value.clone())
}

pub fn new_module(arguments: Vec<String>) -> Result<(), String> {
    let mut module: Option<String> = None;
    let mut plugin: Option<String> = None;
    let mut project_root: Option<PathBuf> = None;
    let mut class: Option<String> = None;
    let mut kind = ScriptKind::Actor;
    let mut list_kinds = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--module" => {
                module = Some(take_value(&arguments, &mut index, "--module")?);
            }
            "--plugin" => {
                plugin = Some(take_value(&arguments, &mut index, "--plugin")?);
            }
            "--class" => {
                class = Some(take_value(&arguments, &mut index, "--class")?);
            }
            "--kind" => {
                kind = ScriptKind::parse(&take_value(&arguments, &mut index, "--kind")?)?;
            }
            "--project" => {
                project_root =
                    Some(PathBuf::from(take_value(&arguments, &mut index, "--project")?));
            }
            "--list-kinds" => list_kinds = true,
            other => return Err(format!("unknown argument '{other}'")),
        }
        index += 1;
    }

    if list_kinds {
        for kind in [
            "actor",
            "component",
            "object",
            "struct",
            "enum",
            "interface",
            "subsystem",
            "player_controller",
            "game_mode",
            "widget",
            "save_game",
            "developer_settings",
            "async_action",
            "cheat_manager",
            "primary_data_asset",
            "replicated_object",
            "editor_subsystem",
        ] {
            println!("{kind}");
        }
        return Ok(());
    }

    let creations = usize::from(module.is_some()) + usize::from(plugin.is_some());
    if creations != 1 {
        return Err("new requires exactly one of --module <name> or --plugin <name>".to_string());
    }
    if class.is_some() && module.is_none() {
        return Err("--class requires --module <name>".to_string());
    }

    let project_root = match project_root {
        Some(root) => root,
        None => find_project_root().ok_or(
            "could not locate a project root containing a *.uproject file (pass --project)",
        )?,
    };

    if let Some(module) = module {
        let script = class.map(|name| ScaffoldType {
            name,
            kind,
        });
        return new_project_module(&project_root, &module, script.as_ref());
    }

    new_plugin(&project_root, plugin.as_deref().unwrap_or_default())
}

fn new_project_module(
    project_root: &Path,
    module: &str,
    script: Option<&ScaffoldType>,
) -> Result<(), String> {
    validate_identifier(module)?;
    if let Some(script) = script {
        to_pascal(&script.name)?;
    }

    let rust_root = project_root.join("Rust");
    let workspace_file = rust_root.join("Cargo.toml");
    let module_dir = rust_root.join(module);
    let legacy_crates_dir = rust_root.join("crates").join(module);
    let existing_dir = if module_dir.exists() {
        Some(module_dir.clone())
    } else if legacy_crates_dir.exists() {
        Some(legacy_crates_dir)
    } else {
        None
    };
    if let Some(existing_dir) = existing_dir {
        if let Some(script) = script {
            add_script_type(&existing_dir, script)?;
            println!("updated {}", existing_dir.display());
            return Ok(());
        }
        return Err(format!("module already exists: {}", existing_dir.display()));
    }

    let workspace_section = if workspace_file.exists() {
        "\n[workspace]\nresolver = \"3\"\n"
    } else {
        ""
    };
    let crate_toml = format!(
        "[package]\nname = \"{module}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = {{ path = \"{PROJECT_SCRIPT_SDK_PATH}\" }}\nue = {{ package = \"rureal-bindings\", path = \"{PROJECT_SCRIPT_BINDINGS_PATH}\" }}\n\n# Panics are contained at the C ABI boundary.\n[profile.dev]\npanic = \"unwind\"\n\n[profile.release]\npanic = \"unwind\"\n{workspace_section}"
    );
    let lib_rs = format!(
        "//! Rureal script module `{module}`.\n\nuse rureal::prelude::*;\n\n#[entry(bindings = ue)]\nfn on_load(context: &mut InitContext) {{\n    context.log_info(\"{module} online\");\n}}\n"
    );

    write_module_files(&module_dir, &crate_toml, &lib_rs)?;

    if let Some(script) = script {
        add_script_type(&module_dir, script)?;
    }

    println!("created {}", module_dir.display());
    println!("next: cargo xtask stage --module {module} --project {}", project_root.display());
    Ok(())
}

fn add_script_type(module_dir: &Path, script: &ScaffoldType) -> Result<(), String> {
    let name = to_pascal(&script.name)?;
    let module_ident = rureal_codegen::rust_identifier(&snake_case(&name));
    let file_stem = module_ident.strip_prefix("r#").unwrap_or(&module_ident);
    let source = script_source(script.kind, &name);
    let source_path = module_dir.join("src").join(format!("{file_stem}.rs"));
    if source_path.exists() {
        return Err(format!(
            "refusing to overwrite existing script type: {}",
            source_path.display()
        ));
    }

    fs::write(&source_path, source)
        .map_err(|error| format!("failed to write {}: {error}", source_path.display()))?;

    let lib_path = module_dir.join("src/lib.rs");
    let mut lib = fs::read_to_string(&lib_path)
        .map_err(|error| format!("failed to read {}: {error}", lib_path.display()))?;
    let declaration = format!("mod {module_ident};");
    if !lib.lines().any(|line| line.trim() == declaration) {
        lib.push_str(&format!("\n{declaration}\n"));
        fs::write(&lib_path, lib)
            .map_err(|error| format!("failed to update {}: {error}", lib_path.display()))?;
    }

    println!("created {}", source_path.display());
    Ok(())
}

fn script_source(kind: ScriptKind, name: &str) -> String {
    match kind {
        ScriptKind::Actor => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"A{name}\", base = \"/Script/Engine.Actor\")]\npub struct A{name} {{\n    base: Base<marker::AActor>,\n}}\n\nimpl Default for A{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction]\nimpl A{name} {{\n    pub fn ping(&mut self) -> i32 {{\n        0\n    }}\n}}\n\n#[uapi]\nimpl IActor for A{name} {{\n    fn begin_play(&mut self) {{\n        info!(\"A{name} begins play\");\n    }}\n}}\n"
        ),
        ScriptKind::Component => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"U{name}\", base = \"/Script/Engine.ActorComponent\")]\npub struct U{name} {{\n    base: Base<marker::UActorComponent>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction]\nimpl U{name} {{\n    pub fn ping(&mut self) -> i32 {{\n        0\n    }}\n}}\n"
        ),
        ScriptKind::Object => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"U{name}\", base = \"/Script/CoreUObject.Object\")]\npub struct U{name} {{\n    base: Base<marker::UObject>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction]\nimpl U{name} {{\n    pub fn ping(&mut self) -> i32 {{\n        0\n    }}\n}}\n"
        ),
        ScriptKind::Struct => format!(
            "use rureal::prelude::*;\n\n#[ustruct(name = \"F{name}\", path = \"/Script/RurealGenerated.F{name}\")]\n#[repr(C)]\n#[derive(Clone, Copy, Default)]\npub struct F{name} {{\n    #[uproperty(blueprint_read_write)]\n    pub value: f32,\n}}\n"
        ),
        ScriptKind::Enum => format!(
            "use rureal::prelude::*;\n\n#[uenum(name = \"E{name}\", path = \"/Script/RurealGenerated.E{name}\")]\n#[derive(Clone, Copy, Default)]\npub enum E{name} {{\n    #[default]\n    None,\n    One,\n}}\n"
        ),
        ScriptKind::Interface => format!(
            "use rureal::prelude::*;\n\n#[uinterface(name = \"I{name}\", path = \"/Script/RurealGenerated.I{name}\")]\npub trait I{name} {{\n    fn ping(&mut self, value: i32) -> i32;\n}}\n"
        ),
        ScriptKind::Subsystem => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"U{name}Subsystem\", base = \"/Script/Rureal.RurealWorldSubsystem\")]\npub struct U{name}Subsystem {{\n    base: Base<marker::UWorldSubsystem>,\n}}\n\nimpl Default for U{name}Subsystem {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[uapi]\nimpl IWorldSubsystem for U{name}Subsystem {{\n    fn initialize(&mut self) {{\n        info!(\"U{name}Subsystem initialized\");\n    }}\n\n    fn world_begin_play(&mut self) {{\n        info!(\"U{name}Subsystem world begin play\");\n    }}\n}}\n"
        ),
        ScriptKind::PlayerController => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"A{name}\", base = \"/Script/Engine.PlayerController\")]\npub struct A{name} {{\n    base: Base<marker::APlayerController>,\n}}\n\nimpl Default for A{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction]\nimpl A{name} {{\n    pub fn ping(&mut self) -> i32 {{\n        0\n    }}\n}}\n"
        ),
        ScriptKind::GameMode => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"A{name}\", base = \"/Script/Engine.GameModeBase\")]\npub struct A{name} {{\n    base: Base<marker::AActor>,\n}}\n\nimpl Default for A{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction]\nimpl A{name} {{\n    pub fn ping(&mut self) -> i32 {{\n        0\n    }}\n}}\n"
        ),
        ScriptKind::Widget => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"U{name}\", base = \"/Script/UMG.UserWidget\")]\npub struct U{name} {{\n    base: Base<marker::UObject>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction]\nimpl U{name} {{\n    pub fn ping(&mut self) -> i32 {{\n        0\n    }}\n}}\n"
        ),
        ScriptKind::SaveGame => format!(
            "use rureal::prelude::*;\n\n#[uclass(name = \"U{name}\", base = \"/Script/Engine.SaveGame\")]\npub struct U{name} {{\n    base: Base<marker::UObject>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n"
        ),
        ScriptKind::DeveloperSettings => format!(
            "use rureal::prelude::*;\n\n#[uclass(\n    name = \"U{name}\",\n    base = \"/Script/Rureal.RurealDeveloperSettings\",\n    default_config\n)]\npub struct U{name} {{\n    base: Base<marker::UDeveloperSettings>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n"
        ),
        ScriptKind::AsyncAction => format!(
            "use rureal::prelude::*;\n\n#[udelegate(\n    name = \"F{name}Finished\",\n    path = \"/Script/RurealGenerated.F{name}Finished\"\n)]\n#[allow(dead_code)]\npub trait F{name}Finished {{\n    fn on_finished(&mut self, result: i32);\n}}\n\n#[uclass(\n    name = \"U{name}\",\n    base = \"/Script/Rureal.RurealAsyncActionBase\",\n    delegates = {{ on_finished: \"F{name}Finished\" }}\n)]\npub struct U{name} {{\n    base: Base<marker::UBlueprintAsyncActionBase>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction(returns = \"/Script/RurealGenerated.U{name}\", pure)]\nimpl U{name} {{\n    /// 创建异步动作并注册到世界上下文。\n    pub fn create(world_context: UObj<marker::UWorld>) -> UObj<U{name}> {{\n        let Some(class) = UClass::<U{name}>::from_path(\"/Script/RurealGenerated.U{name}\") else {{\n            return UObj::from_id(0);\n        }};\n        let Ok(action) = class.new_object(Some(world_context.object()), None) else {{\n            return UObj::from_id(0);\n        }};\n        if !register_async_action(action.object(), world_context.object()) {{\n            action.object().destroy();\n            return UObj::from_id(0);\n        }}\n        action\n    }}\n}}\n\n#[uapi]\nimpl IAsyncAction for U{name} {{\n    fn activate(&mut self) {{\n        rureal::delegate::broadcast(self.base.id(), \"OnFinished\", &[DelegateValue::I32(0)]);\n        set_async_ready_to_destroy(self.base.object().object());\n    }}\n}}\n"
        ),
        ScriptKind::CheatManager => format!(
            "use rureal::prelude::*;\n\n#[uclass(\n    name = \"U{name}\",\n    base = \"/Script/Rureal.RurealCheatManagerExtension\"\n)]\npub struct U{name} {{\n    base: Base<marker::ACheatManager>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction(exec)]\nimpl U{name} {{\n    /// 控制台命令探针。\n    pub fn ping(&mut self) -> i32 {{\n        1\n    }}\n}}\n"
        ),
        ScriptKind::PrimaryDataAsset => format!(
            "use rureal::prelude::*;\n\n#[uclass(\n    name = \"U{name}\",\n    base = \"/Script/Rureal.RurealPrimaryDataAsset\"\n)]\npub struct U{name} {{\n    base: Base<marker::UPrimaryDataAsset>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n"
        ),
        ScriptKind::ReplicatedObject => format!(
            "use rureal::prelude::*;\n\n#[uclass(\n    name = \"U{name}\",\n    base = \"/Script/Rureal.RurealReplicatedObject\"\n)]\npub struct U{name} {{\n    base: Base<marker::UReplicatedObject>,\n\n    #[uproperty(blueprint_read_write, replicated)]\n    value: i32,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null(), value: 0 }}\n    }}\n}}\n"
        ),
        ScriptKind::EditorSubsystem => format!(
            "use rureal::prelude::*;\n\n#[uclass(\n    name = \"U{name}\",\n    base = \"/Script/RurealEditor.RurealEditorSubsystem\"\n)]\npub struct U{name} {{\n    base: Base<marker::UObject>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[uapi]\nimpl IEditorSubsystem for U{name} {{\n    fn initialize(&mut self) {{\n        info!(\"U{name} initialized\");\n    }}\n\n    fn deinitialize(&mut self) {{\n        info!(\"U{name} deinitialized\");\n    }}\n}}\n"
        ),
    }
}

fn to_pascal(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || !trimmed.chars().all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return Err("class names must contain ASCII letters, digits or underscores".to_string());
    }

    let pascal = pascal_case(trimmed);
    if pascal.is_empty()
        || !pascal.chars().next().is_some_and(|character| character.is_ascii_alphabetic())
    {
        return Err(format!(
            "class names must produce a non-empty PascalCase identifier starting with an ASCII letter: '{value}'"
        ));
    }
    Ok(pascal)
}

fn snake_case(name: &str) -> String {
    let mut output = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                output.push('_');
            }
            output.extend(character.to_lowercase());
        } else {
            output.push(character);
        }
    }
    output
}

/// 项目脚本 crate（`<Project>/Rust/<module>`）到 SDK 与生成绑定工作区的相对路径。
const PROJECT_SCRIPT_SDK_PATH: &str = "../../Plugins/Rureal/Rust/crates/rureal";
const PROJECT_SCRIPT_BINDINGS_PATH: &str = "../../Intermediate/Rureal/Bindings/bindings";
/// 项目插件脚本 crate（`<Project>/Plugins/<Plugin>/Rust/<plugin>`）的相对路径。
const PLUGIN_SCRIPT_SDK_PATH: &str = "../../../Rureal/Rust/crates/rureal";
const PLUGIN_SCRIPT_BINDINGS_PATH: &str = "../../../../Intermediate/Rureal/Bindings/bindings";

pub(crate) fn new_plugin(project_root: &Path, plugin: &str) -> Result<(), String> {
    validate_identifier(plugin)?;

    let plugin_folder = pascal_case(plugin);
    let plugin_root = project_root.join("Plugins").join(&plugin_folder);
    if plugin_root.exists() {
        return Err(format!("plugin already exists: {}", plugin_root.display()));
    }

    let crate_dir = plugin_root.join("Rust").join(plugin);
    let crate_toml = format!(
        "[package]\nname = \"{plugin}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = {{ path = \"{PLUGIN_SCRIPT_SDK_PATH}\" }}\nue = {{ package = \"rureal-bindings\", path = \"{PLUGIN_SCRIPT_BINDINGS_PATH}\" }}\n"
    );
    let lib_rs = format!(
        "//! Rureal script module `{plugin}`.\n\nuse rureal::prelude::*;\n\n#[entry(bindings = ue)]\nfn on_load(context: &mut InitContext) {{\n    context.log_info(\"{plugin} online\");\n}}\n"
    );
    let uplugin = format!(
        "{{\n\t\"FileVersion\": 3,\n\t\"Version\": 1,\n\t\"VersionName\": \"1.0\",\n\t\"FriendlyName\": \"{plugin_folder}\",\n\t\"Description\": \"Rureal script plugin\",\n\t\"Category\": \"Other\",\n\t\"CanContainContent\": true,\n\t\"IsBetaVersion\": true,\n\t\"Modules\": []\n}}\n"
    );

    fs::create_dir_all(&crate_dir)
        .map_err(|error| format!("failed to create {}: {error}", crate_dir.display()))?;
    write_module_files(&crate_dir, &crate_toml, &lib_rs)?;
    fs::write(plugin_root.join(format!("{plugin_folder}.uplugin")), uplugin)
        .map_err(|error| format!("failed to write plugin descriptor: {error}"))?;

    println!("created {}", plugin_root.display());
    println!(
        "next: cargo xtask stage --manifest {} --project {}",
        crate_dir.join("Cargo.toml").display(),
        project_root.display()
    );
    Ok(())
}

pub(crate) fn pascal_case(value: &str) -> String {
    value
        .split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

pub(crate) fn validate_identifier(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name.chars().next().is_some_and(|character| character.is_ascii_lowercase())
        || name.ends_with('-')
        || !name.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '_'
                || character == '-'
        })
    {
        return Err("names must be kebab-case ASCII identifiers starting with a lowercase letter"
            .to_string());
    }
    Ok(())
}

pub(crate) fn write_module_files(
    module_dir: &Path,
    crate_toml: &str,
    lib_rs: &str,
) -> Result<(), String> {
    fs::create_dir_all(module_dir.join("src"))
        .map_err(|error| format!("failed to create module directory: {error}"))?;
    fs::write(module_dir.join("Cargo.toml"), crate_toml)
        .map_err(|error| format!("failed to write Cargo.toml: {error}"))?;
    fs::write(module_dir.join("src/lib.rs"), lib_rs)
        .map_err(|error| format!("failed to write lib.rs: {error}"))?;
    Ok(())
}
