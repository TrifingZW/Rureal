//! 生成驱动与 rustfmt 规范化。

use std::collections::{BTreeMap, btree_map::Entry};
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::model::{ClassDef, EnumDef, GenerateReport, IR_VERSION, SCHEMA_VERSION, StructDef};
use crate::parse::{collect_inputs, parse_class, parse_enum, parse_struct, required_array};
use crate::render::render_with_stats;

/// Reject snapshots from another exporter/IR generation before consuming their contents.
pub fn check_snapshot_version(value: &Value, source: &str) -> Result<(), String> {
    let schema = value.get("schemaVersion");
    let ir = value.get("irVersion");
    if schema.and_then(Value::as_u64) != Some(SCHEMA_VERSION)
        || ir.and_then(Value::as_u64) != Some(IR_VERSION)
    {
        let actual_schema = schema.map_or_else(|| "missing".into(), Value::to_string);
        let actual_ir = ir.map_or_else(|| "missing".into(), Value::to_string);
        return Err(format!(
            "{source}: incompatible reflection snapshot (expected schemaVersion {SCHEMA_VERSION}, \
             irVersion {IR_VERSION}; got schemaVersion {actual_schema}, irVersion {actual_ir}). \
             Rebuild the Unreal target with the current RurealGlue exporter and regenerate the bindings."
        ));
    }
    Ok(())
}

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
    let mut enums: Vec<EnumDef> = Vec::new();
    let mut type_sources = BTreeMap::new();

    for file in &files {
        let text = fs::read_to_string(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| format!("{}: invalid JSON: {error}", file.display()))?;

        let source = file.display().to_string();
        check_snapshot_version(&value, &source)?;

        for item in required_array(&value, "classes", &source)? {
            let class = parse_class(item, &source)?;
            register_type_path(&mut type_sources, &class.path, &source)?;
            classes.push(class);
        }
        for item in required_array(&value, "structs", &source)? {
            let structure = parse_struct(item, &source)?;
            register_type_path(&mut type_sources, &structure.path, &source)?;
            structs.push(structure);
        }
        for item in required_array(&value, "enums", &source)? {
            let enumeration = parse_enum(item, &source)?;
            register_type_path(&mut type_sources, &enumeration.path, &source)?;
            enums.push(enumeration);
        }
    }

    classes
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));
    structs
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));
    enums
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));

    let (source, stats) = render_with_stats(&classes, &structs, &enums)?;
    let source = format_source(source);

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
        structs: stats.structs,
        enums: stats.enums,
        functions: stats.functions,
        typed_thunk_adapters: stats.typed_thunk_adapters,
        rpc_exclusions: stats.rpc_exclusions,
        changed,
    })
}

/// Register an Unreal type identity and report both sources on collision.
fn register_type_path(
    sources: &mut BTreeMap<String, String>,
    path: &str,
    source: &str,
) -> Result<(), String> {
    match sources.entry(path.to_ascii_lowercase()) {
        Entry::Vacant(entry) => {
            entry.insert(source.to_owned());
            Ok(())
        }
        Entry::Occupied(entry) => Err(format!(
            "{source}: duplicate UE type path '{path}' (first declared in {})",
            entry.get()
        )),
    }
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

    let mut stdin = child.stdin.take().expect("rustfmt stdin was configured as piped");
    let (output, input) = std::thread::scope(|scope| {
        // Drain stdout while sending input: a large module can fill either pipe.
        let source = source.as_bytes();
        let writer = scope.spawn(move || stdin.write_all(source));
        (child.wait_with_output(), writer.join())
    });

    if let (Ok(output), Ok(Ok(()))) = (output, input)
        && output.status.success()
    {
        return String::from_utf8(output.stdout).unwrap_or(source);
    }
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A large generated module must not block format output behind its input pipe.
    #[test]
    fn formats_large_generated_modules() {
        if !Command::new("rustfmt").arg("--version").output().is_ok_and(|out| out.status.success())
        {
            return;
        }

        use std::fmt::Write as _;

        let mut source = String::new();
        for index in 0..20_000 {
            writeln!(source, "fn generated_{index}(){{}}").unwrap();
        }
        let formatted = format_source(source);
        let mut lines = formatted.lines();
        for index in 0..20_000 {
            let expected = format!("fn generated_{index}() {{}}");
            assert_eq!(lines.next(), Some(expected.as_str()));
        }
        assert_eq!(lines.next(), None);
    }

    /// Matching short names in separate packages are not duplicate UE identities.
    #[test]
    fn duplicate_type_paths_report_both_sources() {
        let mut sources = BTreeMap::new();
        register_type_path(&mut sources, "/Script/First.Shared", "First.rureal.json").unwrap();
        register_type_path(&mut sources, "/Script/Second.Shared", "Second.rureal.json").unwrap();
        let error = register_type_path(&mut sources, "/script/first.SHARED", "Other.rureal.json")
            .unwrap_err();
        assert!(error.contains("Other.rureal.json"));
        assert!(error.contains("/script/first.SHARED"));
        assert!(error.contains("First.rureal.json"));
    }
}
