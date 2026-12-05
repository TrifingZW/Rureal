//! Rureal 脚本 crate 的构建编排。
//!
//! 用法：
//!   cargo xtask stage [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--project <path>] [--manifest <path>]
//!   cargo xtask watch [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--project <path>] [--manifest <path>]
//!   cargo xtask generate [--project <path>]
//!   cargo xtask new --module <name> [--class <name> --kind actor|component|object|struct|enum|interface|subsystem] [--project <path>]
//!   cargo xtask new --module <name> --list-kinds
//!   cargo xtask new --plugin <name> [--project <path>]
//!   cargo xtask new --game <name> [--destination <path>]
//!
//! `stage` 构建项目脚本 crate，并将动态库及其 `*.RurealLoad.json` 清单投放到
//! `<project>/Binaries/Rust/<Platform>/`。
//! `watch` 在源码改动稳定后持续执行投放。

mod check;
mod generate;
mod options;
mod project;
mod scaffold;
mod stage;

use std::env;

use check::check;
use generate::generate;
use options::{DEFAULT_PACKAGE, StageOptions};
use scaffold::new_module;
use stage::{stage, watch};

fn main() {
    let mut arguments = env::args().skip(1);
    let command = arguments.next();

    match command.as_deref() {
        Some("stage") => {
            let options = StageOptions::parse(arguments.collect());
            if let Err(error) = stage(&options) {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        }
        Some("watch") => {
            let options = StageOptions::parse(arguments.collect());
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
        "  cargo xtask stage [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--project <path>] [--manifest <path>]"
    );
    println!(
        "  cargo xtask watch [--package <name>] [--release] [--offline] [--versioned] [--editor] [--features <list>] [--dependency <name>] [--not-unloadable] [--unloadable] [--project <path>] [--manifest <path>]"
    );
    println!("  cargo xtask generate [--project <path>]");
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
    println!("  --versioned       Stage a versioned dylib and point the manifest at it");
    println!("  --editor          Build with RUREAL_WITH_EDITOR=1 for editor-only script code");
    println!("  --features <list> Forward a comma-separated cargo feature list");
    println!("  --dependency <name> Declare a script module dependency; repeatable");
    println!("  --not-unloadable  Mark the module as requiring a process restart to reload");
    println!("  --unloadable      Force the module back to unloadable");
    println!("  --project <path>  Project root containing a *.uproject file");
    println!("  --manifest <path> Build a standalone plugin crate manifest");
    println!("  --class <name>    Add a script type to a newly created module");
    println!("  --kind <kind>     Script type kind for --class (default: actor)");
    println!("  --destination <path>  Parent directory for --game (default: current directory)");
}
