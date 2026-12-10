//! Rureal 脚本 crate 的构建编排。
//!
//! 用法：
//!   cargo xtask stage [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--target <name>] [--target-type <type>] [--configuration <config>] [--ue-build-id <id>] [--schema-hash <hash>] [--platform <platform>] [--target-triple <triple>] [--load-order] [--project <path>] [--manifest <path>]
//!   cargo xtask watch [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--target <name>] [--target-type <type>] [--configuration <config>] [--ue-build-id <id>] [--schema-hash <hash>] [--platform <platform>] [--target-triple <triple>] [--load-order] [--project <path>] [--manifest <path>]
//!   cargo xtask generate [--project <path>]
//!   cargo xtask content <primary-assets.tsv> <primary-assets.rs>
//!   cargo xtask content gameplay-tags <gameplay-tags.tsv> <gameplay-tags.rs>
//!   cargo xtask content string-tables <string-tables.tsv> <string-tables.rs>
//!   cargo xtask content collision <collision.tsv> <collision.rs>
//!   cargo xtask new --module <name> [--class <name> --kind actor|component|object|struct|enum|interface|subsystem] [--project <path>]
//!   cargo xtask new --module <name> --list-kinds
//!   cargo xtask new --plugin <name> [--project <path>]
//!   cargo xtask new --game <name> [--destination <path>]
//!
//! `stage` 构建项目脚本 crate，并将动态库及其 `*.RurealLoad.json` 清单投放到
//! `<project>/Binaries/Rust/<Platform>/`。清单 v2 记录 UE target、平台/架构、
//! 配置、feature 与 UHT 分片哈希；清单是整组文件的提交点。
//! `watch` 在源码改动稳定后持续执行投放。

use std::env;

use xtask::check::check;
use xtask::content::{
    COLLISION_USAGE, GAMEPLAY_TAGS_USAGE, PRIMARY_ASSETS_USAGE, STRING_TABLES_USAGE, content,
};
use xtask::generate::generate;
use xtask::options::{DEFAULT_PACKAGE, StageOptions};
use xtask::scaffold::new_module;
use xtask::stage::{stage, watch};

fn main() {
    let mut arguments = env::args().skip(1);
    let command = arguments.next();

    match command.as_deref() {
        Some("stage") => {
            let options = StageOptions::parse(arguments.collect()).unwrap_or_else(|error| {
                eprintln!("error: {error}");
                std::process::exit(1);
            });
            if let Err(error) = stage(&options) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Some("watch") => {
            let options = StageOptions::parse(arguments.collect()).unwrap_or_else(|error| {
                eprintln!("error: {error}");
                std::process::exit(1);
            });
            if let Err(error) = watch(&options) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Some("generate") => {
            if let Err(error) = generate(arguments.collect()) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Some("content") => {
            if let Err(error) = content(arguments.collect()) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Some("new") => {
            if let Err(error) = new_module(arguments.collect()) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Some("check") => {
            if let Err(error) = check(arguments.collect()) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Some("help") | Some("--help") | Some("-h") | None => print_help(),
        Some(unknown) => {
            eprintln!("error: unknown command '{unknown}'");
            print_help();
            std::process::exit(2);
        }
    }
}

fn print_help() {
    println!("Rureal xtask");
    println!();
    println!("Usage:");
    println!(
        "  cargo xtask stage [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--target <name>] [--target-type <type>] [--configuration <config>] [--ue-build-id <id>] [--schema-hash <hash>] [--platform <platform>] [--target-triple <triple>] [--load-order] [--project <path>] [--manifest <path>]"
    );
    println!(
        "  cargo xtask watch [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--target <name>] [--target-type <type>] [--configuration <config>] [--ue-build-id <id>] [--schema-hash <hash>] [--platform <platform>] [--target-triple <triple>] [--load-order] [--project <path>] [--manifest <path>]"
    );
    println!("  cargo xtask generate [--project <path>]");
    println!("  {PRIMARY_ASSETS_USAGE}");
    println!("  {GAMEPLAY_TAGS_USAGE}");
    println!("  {STRING_TABLES_USAGE}");
    println!("  {COLLISION_USAGE}");
    println!(
        "  cargo xtask new --module <name> [--class <name> --kind actor|component|object|struct|enum|interface|subsystem|player_controller|game_mode|widget|save_game|developer_settings|async_action|cheat_manager|primary_data_asset|replicated_object|editor_subsystem] [--project <path>]"
    );
    println!("  cargo xtask new --module <name> --list-kinds");
    println!("  cargo xtask new --plugin <name> [--project <path>]");
    println!("  cargo xtask new --game <name> [--destination <path>]");
    println!("  cargo xtask check [--project <path>]");
    println!();
    println!("Options:");
    println!("  --package <name>  Script crate to build (default: {DEFAULT_PACKAGE})");
    println!("  --release         Build the release profile instead of dev");
    println!("  --offline         Pass --offline to cargo");
    println!("  --versioned       Stage a content-addressed dylib and point the manifest at it");
    println!("  --editor          Build with RUREAL_WITH_EDITOR=1 for editor-only script code");
    println!("  --features <list> Forward a comma-separated cargo feature list");
    println!("  --dependency <name> Declare a script module dependency; repeatable");
    println!("  --not-unloadable  Mark the module as requiring a process restart to reload");
    println!("  --unloadable      Force the module back to unloadable");
    println!("  --target <name>   UE target name recorded in the build identity");
    println!("  --target-type <type>  UE target type (Editor, Game, Client, Server, ...)");
    println!("  --configuration <config>  UE configuration (Development, Shipping, Test, ...)");
    println!("  --ue-build-id <id>  UE build id recorded in the build identity");
    println!("  --schema-hash <hash>  Expected UHT corpus hash; stage fails on mismatch");
    println!("  --platform <platform>  Target platform (Win64, Mac, Linux); defaults to host");
    println!("  --target-triple <triple>  Rust target triple passed to cargo");
    println!("  --load-order      Regenerate RurealLoadOrder.json after committing the manifest");
    println!("  --project <path>  Project root containing a *.uproject file");
    println!("  --manifest <path> Build a standalone plugin crate manifest");
    println!("  --class <name>    Add a script type to a newly created module");
    println!("  --kind <kind>     Script type kind for --class (default: actor)");
    println!("  --destination <path>  Parent directory for --game (default: current directory)");
}
