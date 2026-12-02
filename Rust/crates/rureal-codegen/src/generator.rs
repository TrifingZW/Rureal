//! 生成驱动与 rustfmt 规范化。

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::model::{ClassDef, GenerateReport, SCHEMA_VERSION, StructDef};
use crate::parse::{collect_inputs, parse_class, parse_struct};
use crate::render::render;

/// 读取 `reflection_dir` 中所有 `*.rureal.json`，仅在生成内容发生变化时重写 `output_file`。
pub fn generate(reflection_dir: &Path, output_file: &Path) -> Result<GenerateReport, String> {
    let mut files = collect_inputs(reflection_dir)?;
    files.sort();

    if files.is_empty() {
        return Err(format!(
            "no *.rureal.json files under {}; run a UBT build first",
            reflection_dir.display()
        ));
    }

    let mut classes: Vec<ClassDef> = Vec::new();
    let mut structs: Vec<StructDef> = Vec::new();

    for file in &files {
        let text = fs::read_to_string(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| format!("{}: invalid JSON: {error}", file.display()))?;

        let version = value.get("schemaVersion").and_then(Value::as_u64).unwrap_or(0);
        if version != SCHEMA_VERSION {
            return Err(format!(
                "{}: unsupported schema version (expected {}, got {})",
                file.display(),
                SCHEMA_VERSION,
                version
            ));
        }

        let source = file.display().to_string();

        if let Some(items) = value.get("classes").and_then(Value::as_array) {
            for item in items {
                classes.push(parse_class(item, &source)?);
            }
        }

        if let Some(items) = value.get("structs").and_then(Value::as_array) {
            for item in items {
                structs.push(parse_struct(item, &source)?);
            }
        }
    }

    classes.sort_by(|left, right| left.name.cmp(&right.name));
    structs.sort_by(|left, right| left.name.cmp(&right.name));

    let source = format_source(render(&classes, &structs)?);

    let changed = match fs::read_to_string(output_file) {
        Ok(existing) => existing != source,
        Err(_) => true,
    };

    if changed {
        if let Some(parent) = output_file.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        fs::write(output_file, &source)
            .map_err(|error| format!("cannot write {}: {error}", output_file.display()))?;
    }

    Ok(GenerateReport {
        inputs: files.iter().map(|path| path.display().to_string()).collect(),
        classes: classes.len(),
        structs: structs.len(),
        functions: classes.iter().map(|class| class.functions.len()).sum(),
        changed,
    })
}

/// 在 rustfmt 可用时格式化生成代码，使重新生成的结果与 `cargo fmt` 保持一致（幂等）。
pub(crate) fn format_source(source: String) -> String {
    let Ok(mut child) = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return source;
    };

    let Some(mut stdin) = child.stdin.take() else {
        return source;
    };

    if stdin.write_all(source.as_bytes()).is_err() {
        return source;
    }
    drop(stdin);

    let Ok(output) = child.wait_with_output() else {
        return source;
    };
    if !output.status.success() {
        return source;
    }

    String::from_utf8(output.stdout).unwrap_or(source)
}
