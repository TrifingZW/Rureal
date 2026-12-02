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

pub(crate) fn new_module(arguments: Vec<String>) -> Result<(), String> {
    let mut module: Option<String> = None;
    let mut plugin: Option<String> = None;
    let mut game: Option<String> = None;
    let mut destination: Option<PathBuf> = None;
    let mut project_root: Option<PathBuf> = None;
    let mut class: Option<String> = None;
    let mut kind = ScriptKind::Actor;
    let mut list_kinds = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--module" => {
                if let Some(value) = arguments.get(index + 1) {
                    module = Some(value.clone());
                    index += 1;
                }
            }
            "--plugin" => {
                if let Some(value) = arguments.get(index + 1) {
                    plugin = Some(value.clone());
                    index += 1;
                }
            }
            "--game" => {
                if let Some(value) = arguments.get(index + 1) {
                    game = Some(value.clone());
                    index += 1;
                }
            }
            "--destination" => {
                if let Some(value) = arguments.get(index + 1) {
                    destination = Some(PathBuf::from(value));
                    index += 1;
                }
            }
            "--class" => {
                if let Some(value) = arguments.get(index + 1) {
                    class = Some(value.clone());
                    index += 1;
                }
            }
            "--kind" => {
                if let Some(value) = arguments.get(index + 1) {
                    kind = ScriptKind::parse(value)?;
                    index += 1;
                }
            }
            "--project" => {
                if let Some(value) = arguments.get(index + 1) {
                    project_root = Some(PathBuf::from(value));
                    index += 1;
                }
            }
            "--list-kinds" => list_kinds = true,
            other => eprintln!("warning: ignoring unknown argument '{other}'"),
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

    let creations =
        usize::from(module.is_some()) + usize::from(plugin.is_some()) + usize::from(game.is_some());
    if creations != 1 {
        return Err(
            "new requires exactly one of --module <name>, --plugin <name> or --game <name>"
                .to_string(),
        );
    }
    if class.is_some() && module.is_none() {
        return Err("--class requires --module <name>".to_string());
    }

    if let Some(game) = game {
        let destination = destination.unwrap_or_else(|| PathBuf::from("."));
        return new_game(&destination, &game);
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

    let rust_root = project_root.join("Rust");
    let workspace_file = rust_root.join("Cargo.toml");
    let module_dir = rust_root.join(module);
    if module_dir.exists() {
        if let Some(script) = script {
            add_script_type(&module_dir, script)?;
            println!("updated {}", module_dir.display());
            return Ok(());
        }
        return Err(format!("module already exists: {}", module_dir.display()));
    }

    let crate_toml = format!(
        "[package]\nname = \"{module}\"\nversion.workspace = true\nedition.workspace = true\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = {{ path = \"../../Plugins/Rureal/Rust/crates/rureal\" }}\nrureal-engine = {{ path = \"../../Plugins/Rureal/Rust/crates/rureal-engine\" }}\n"
    );
    let lib_rs = format!(
        "//! Rureal script module `{module}`.\n\nuse rureal::prelude::*;\n\n#[entry]\nfn on_load(context: &mut InitContext) {{\n    context.log_info(\"{module} online\");\n}}\n"
    );

    write_module_files(&module_dir, &crate_toml, &lib_rs)?;
    add_workspace_member(&workspace_file, module)?;

    if let Some(script) = script {
        add_script_type(&module_dir, script)?;
    }

    println!("created {}", module_dir.display());
    println!("next: cargo xtask stage --package {module} --project {}", project_root.display());
    Ok(())
}

fn add_script_type(module_dir: &Path, script: &ScaffoldType) -> Result<(), String> {
    let name = to_pascal(&script.name)?;
    let file_stem = snake_case(&name);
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
    let declaration = format!("mod {file_stem};");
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
            "use rureal::prelude::*;\n\n#[udelegate(\n    name = \"F{name}Finished\",\n    path = \"/Script/RurealGenerated.F{name}Finished\"\n)]\n#[allow(dead_code)]\npub trait F{name}Finished {{\n    fn on_finished(&mut self, result: i32);\n}}\n\n#[uclass(\n    name = \"U{name}\",\n    base = \"/Script/Rureal.RurealAsyncActionBase\",\n    delegates = {{ on_finished: \"F{name}Finished\" }}\n)]\npub struct U{name} {{\n    base: Base<marker::UBlueprintAsyncActionBase>,\n}}\n\nimpl Default for U{name} {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction(returns = \"/Script/RurealGenerated.U{name}\", pure)]\nimpl U{name} {{\n    /// 创建异步动作并注册到世界上下文。\n    pub fn create(world_context: UObj<marker::UWorld>) -> UObj<U{name}> {{\n        let Some(class) = UClass::<U{name}>::from_path(\"/Script/RurealGenerated.U{name}\") else {{\n            return UObj::from_id(0);\n        }};\n        let Some(action) = class.new_object(Some(world_context.object()), None) else {{\n            return UObj::from_id(0);\n        }};\n        if !register_async_action(action.object(), world_context.object()) {{\n            action.object().destroy();\n            return UObj::from_id(0);\n        }}\n        action\n    }}\n}}\n\n#[uapi]\nimpl IAsyncAction for U{name} {{\n    fn activate(&mut self) {{\n        rureal::delegate::broadcast(self.base.id(), \"OnFinished\", &[DelegateValue::I32(0)]);\n        set_async_ready_to_destroy(self.base.object().object());\n    }}\n}}\n"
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

    Ok(pascal_case(trimmed))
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

pub(crate) fn new_plugin(project_root: &Path, plugin: &str) -> Result<(), String> {
    validate_identifier(plugin)?;

    let plugin_folder = pascal_case(plugin);
    let plugin_root = project_root.join("Plugins").join(&plugin_folder);
    if plugin_root.exists() {
        return Err(format!("plugin already exists: {}", plugin_root.display()));
    }

    let crate_dir = plugin_root.join("Rust").join(plugin);
    let crate_toml = format!(
        "[package]\nname = \"{plugin}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = {{ path = \"../../../Rureal/Rust/crates/rureal\" }}\n"
    );
    let lib_rs = format!(
        "//! Rureal script module `{plugin}`.\n\nuse rureal::prelude::*;\n\n#[entry]\nfn on_load(context: &mut InitContext) {{\n    context.log_info(\"{plugin} online\");\n}}\n"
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
        "next: cargo xtask stage --package {plugin} --manifest {} --project {}",
        crate_dir.join("Cargo.toml").display(),
        project_root.display()
    );
    Ok(())
}

pub(crate) fn new_game(destination: &Path, game: &str) -> Result<(), String> {
    validate_game_name(game)?;

    let game_folder = pascal_case(game);
    let module = snake_case(&game_folder);
    let root = destination.join(&game_folder);
    if root.exists() {
        return Err(format!("project already exists: {}", root.display()));
    }

    let source_dir = root.join("Source").join(&game_folder);
    let rust_dir = root.join("Rust").join(&module);
    fs::create_dir_all(source_dir.join("src"))
        .map_err(|error| format!("failed to create source directory: {error}"))?;
    fs::create_dir_all(rust_dir.join("src"))
        .map_err(|error| format!("failed to create Rust directory: {error}"))?;
    fs::create_dir_all(root.join("Config"))
        .map_err(|error| format!("failed to create Config directory: {error}"))?;

    let uproject = format!(
        "{{\n\t\"FileVersion\": 3,\n\t\"EngineAssociation\": \"5.8\",\n\t\"Category\": \"\",\n\t\"Description\": \"\",\n\t\"Modules\": [\n\t\t{{\n\t\t\t\"Name\": \"{game_folder}\",\n\t\t\t\"Type\": \"Runtime\",\n\t\t\t\"LoadingPhase\": \"Default\"\n\t\t}}\n\t],\n\t\"Plugins\": [\n\t\t{{\n\t\t\t\"Name\": \"Rureal\",\n\t\t\t\"Enabled\": true\n\t\t}}\n\t]\n}}\n"
    );
    write_file(&root.join(format!("{game_folder}.uproject")), &uproject)?;

    let game_target = format!(
        "using UnrealBuildTool;\n\npublic class {game_folder}Target : TargetRules\n{{\n\tpublic {game_folder}Target(TargetInfo target) : base(target)\n\t{{\n\t\tType = TargetType.Game;\n\t\tDefaultBuildSettings = BuildSettingsVersion.V7;\n\t\tIncludeOrderVersion = EngineIncludeOrderVersion.Unreal5_8;\n\t\tExtraModuleNames.Add(\"{game_folder}\");\n\t}}\n}}\n"
    );
    write_file(&root.join("Source").join(format!("{game_folder}.Target.cs")), &game_target)?;

    let editor_target = format!(
        "using UnrealBuildTool;\n\npublic class {game_folder}EditorTarget : TargetRules\n{{\n\tpublic {game_folder}EditorTarget(TargetInfo target) : base(target)\n\t{{\n\t\tType = TargetType.Editor;\n\t\tDefaultBuildSettings = BuildSettingsVersion.V7;\n\t\tIncludeOrderVersion = EngineIncludeOrderVersion.Unreal5_8;\n\t\tExtraModuleNames.Add(\"{game_folder}\");\n\t}}\n}}\n"
    );
    write_file(
        &root.join("Source").join(format!("{game_folder}Editor.Target.cs")),
        &editor_target,
    )?;

    let build_rules = format!(
        "using UnrealBuildTool;\n\npublic class {game_folder} : ModuleRules\n{{\n\tpublic {game_folder}(ReadOnlyTargetRules target) : base(target)\n\t{{\n\t\tPCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;\n\n\t\tPublicDependencyModuleNames.AddRange(\n\t\t\t[\n\t\t\t\t\"Core\",\n\t\t\t\t\"CoreUObject\",\n\t\t\t\t\"Engine\",\n\t\t\t\t\"InputCore\"\n\t\t\t]\n\t\t);\n\t}}\n}}\n"
    );
    write_file(&source_dir.join(format!("{game_folder}.Build.cs")), &build_rules)?;

    let module_header = "#pragma once\n\n#include \"CoreMinimal.h\"\n".to_string();
    write_file(&source_dir.join(format!("{game_folder}.h")), &module_header)?;

    let module_source = format!(
        "#include \"{game_folder}.h\"\n\n#include \"Modules/ModuleManager.h\"\n\nIMPLEMENT_PRIMARY_GAME_MODULE(FDefaultGameModuleImpl, {game_folder}, \"{game_folder}\");\n"
    );
    write_file(&source_dir.join(format!("{game_folder}.cpp")), &module_source)?;

    let workspace = format!(
        "[workspace]\nresolver = \"2\"\nmembers = [\"{module}\"]\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2024\"\n\n# Panics are contained at the C ABI boundary.\n[profile.dev]\npanic = \"unwind\"\n\n[profile.release]\npanic = \"unwind\"\n"
    );
    write_file(&root.join("Rust").join("Cargo.toml"), &workspace)?;

    let crate_manifest = format!(
        "[package]\nname = \"{module}\"\nversion.workspace = true\nedition.workspace = true\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nrureal = {{ path = \"../../Plugins/Rureal/Rust/crates/rureal\" }}\n"
    );
    write_file(&rust_dir.join("Cargo.toml"), &crate_manifest)?;

    let script = format!(
        "//! {game_folder} 的 Rureal 脚本模块。\n\nuse rureal::prelude::*;\n\n#[entry]\nfn on_load(context: &mut InitContext) {{\n    context.log_info(\"{game_folder} online\");\n}}\n\n#[uclass(name = \"A{game_folder}Actor\", base = \"/Script/Engine.Actor\")]\npub struct A{game_folder}Actor {{\n    base: Base<marker::AActor>,\n}}\n\nimpl Default for A{game_folder}Actor {{\n    fn default() -> Self {{\n        Self {{ base: Base::null() }}\n    }}\n}}\n\n#[ufunction]\nimpl A{game_folder}Actor {{\n    /// 返回 Actor 的固定探针值。\n    pub fn ping(&mut self) -> i32 {{\n        1\n    }}\n}}\n\n#[uapi]\nimpl IActor for A{game_folder}Actor {{\n    fn begin_play(&mut self) {{\n        info!(\"A{game_folder}Actor begins play\");\n    }}\n}}\n"
    );
    write_file(&rust_dir.join("src").join("lib.rs"), &script)?;
    write_file(&root.join("Rust").join(".gitignore"), "target/\n")?;

    write_file(
        &root.join("Config").join("DefaultEngine.ini"),
        "[/Script/EngineSettings.GameMapsSettings]\nGameDefaultMap=/Engine/Maps/Templates/OpenWorld\n",
    )?;
    write_file(
        &root.join("Config").join("DefaultGame.ini"),
        &format!("[/Script/EngineSettings.GeneralProjectSettings]\nProjectName={game_folder}\n"),
    )?;
    write_file(&root.join("Config").join("DefaultEditor.ini"), "")?;

    let readme = format!(
        "# {game_folder}\n\n由 Rureal `cargo xtask new --game` 生成的 Unreal Engine 5 + Rust 项目。\n\n## 首次构建\n\n1. 将 Rureal 插件放入 `Plugins/Rureal`（或从引擎安装）。\n2. 在 `Plugins/Rureal/Rust` 下执行：\n\n   ```\n   cargo xtask stage --package {module} --project {root}\n   ```\n\n3. 右键 `{game_folder}.uproject` 并选择 \"Generate Visual Studio project files\"。\n4. 构建 `{game_folder}Editor` 目标并打开编辑器。\n\n## 热重载\n\n编辑器中的 \"Tools > Rureal > Compile and Reload Rust\" 会重建并重载脚本模块。\n",
        root = root.display()
    );
    write_file(&root.join("README.md"), &readme)?;

    println!("created {}", root.display());
    println!(
        "next: cd {} && cargo xtask stage --package {module} --project {}",
        root.join("Plugins").join("Rureal").join("Rust").display(),
        root.display()
    );
    Ok(())
}

fn write_file(path: &Path, contents: &str) -> Result<(), String> {
    fs::write(path, contents)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))
}

fn validate_game_name(name: &str) -> Result<(), String> {
    if name.is_empty() || !name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return Err("project names must start with an ASCII letter".to_string());
    }
    if !name.chars().all(|character| character.is_ascii_alphanumeric() || character == '_') {
        return Err("project names must contain ASCII letters, digits or underscores".to_string());
    }
    Ok(())
}

pub(crate) fn pascal_case(value: &str) -> String {
    value
        .split('_')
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
        || !name.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
    {
        return Err("names must be snake_case ASCII identifiers".to_string());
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

pub(crate) fn add_workspace_member(workspace_file: &Path, member: &str) -> Result<(), String> {
    let workspace = fs::read_to_string(workspace_file)
        .map_err(|error| format!("failed to read {}: {error}", workspace_file.display()))?;
    if workspace.contains(&format!("\"{member}\"")) {
        return Ok(());
    }

    let start =
        workspace.find("members = [").ok_or("Rust/Cargo.toml has no workspace members list")?;
    let content_start = start + "members = [".len();
    let end = workspace[content_start..]
        .find(']')
        .map(|offset| content_start + offset)
        .ok_or("malformed members list in Rust/Cargo.toml")?;
    let separator = if workspace[content_start..end].trim().is_empty() {
        ""
    } else {
        ","
    };
    let mut updated = workspace;
    updated.insert_str(end, &format!("{separator}\n    \"{member}\""));
    fs::write(workspace_file, updated)
        .map_err(|error| format!("failed to update {}: {error}", workspace_file.display()))
}
