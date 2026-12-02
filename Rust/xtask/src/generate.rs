//! 反射生成命令。

use std::env;
use std::path::{Path, PathBuf};

use crate::project::find_project_root;

pub(crate) fn generate(arguments: Vec<String>) -> Result<(), String> {
    let mut project_root: Option<PathBuf> = None;
    let mut index = 0;
    while index < arguments.len() {
        if arguments[index] == "--project" {
            if let Some(value) = arguments.get(index + 1) {
                project_root = Some(PathBuf::from(value));
                index += 1;
            }
        } else {
            eprintln!("warning: ignoring unknown argument '{}'", arguments[index]);
        }
        index += 1;
    }

    let project_root = match project_root {
        Some(root) => root,
        None => find_project_root().ok_or(
            "could not locate a project root containing a *.uproject file (pass --project)",
        )?,
    };

    let reflection_dir = project_root.join("Intermediate").join("Rureal").join("Reflection");

    // 生成结果属于构建产物，不写入 crate 源码树；实际构建由
    // `rureal-engine/build.rs` 生成到 `OUT_DIR`，这里输出一份可检查的镜像。
    let output_file = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("target"))
        .join("rureal")
        .join("generated.rs");

    let report = rureal_codegen::generate(&reflection_dir, &output_file)?;

    for input in &report.inputs {
        println!("input  {input}");
    }
    println!(
        "generated {} class(es), {} struct(s), {} function(s) -> {}",
        report.classes,
        report.structs,
        report.functions,
        output_file.display()
    );
    if report.changed {
        println!("content changed");
    } else {
        println!("content unchanged");
    }

    Ok(())
}
