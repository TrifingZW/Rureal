//! 反射快照的加载、版本检查、摘要校验与诊断输出。
//!
//! 该模块只负责单个分片的内容；清单、分片哈希与跨分片身份由
//! [`crate::corpus`] 在读取前完成验证。

use rureal_ir::{IR_VERSION, IrDiagnostic, RurealSnapshot, SCHEMA_VERSION};
use serde_json::Value;

use crate::fingerprint::snapshot_abi_fingerprint;

/// Reject snapshots from another exporter/IR generation before consuming their contents.
pub fn check_snapshot_version(value: &Value, source: &str) -> Result<(), String> {
    let schema = value.get("schemaVersion").and_then(Value::as_u64);
    let ir = value.get("irVersion").and_then(Value::as_u64);
    if schema == Some(SCHEMA_VERSION) && ir == Some(IR_VERSION) {
        return Ok(());
    }

    let actual_schema =
        value.get("schemaVersion").map_or_else(|| "missing".to_string(), Value::to_string);
    let actual_ir = value.get("irVersion").map_or_else(|| "missing".to_string(), Value::to_string);
    Err(format!(
        "{source}: [incompatible_version] incompatible reflection snapshot (expected schemaVersion \
         {SCHEMA_VERSION}, irVersion {IR_VERSION}; got schemaVersion {actual_schema}, irVersion \
         {actual_ir}). Rebuild the Unreal target with the current RurealGlue exporter and regenerate \
         the bindings."
    ))
}

pub(crate) fn load_snapshot(source: &str, json: &str) -> Result<RurealSnapshot, String> {
    rureal_ir::parse_snapshot(source, json)
        .map_err(|diagnostics| format_diagnostics(source, &diagnostics))
}

pub(crate) fn validate_snapshot_fingerprint(
    source: &str,
    snapshot: &RurealSnapshot,
) -> Result<String, String> {
    let computed = snapshot_abi_fingerprint(snapshot)
        .map_err(|diagnostic| format_diagnostics(source, std::slice::from_ref(&diagnostic)))?;
    if let Some(expected) = snapshot.abi_fingerprint.as_deref()
        && expected != computed
    {
        return Err(format!(
            "{source}: [abi_fingerprint_mismatch] reflection snapshot fingerprint mismatch: expected \
             {expected}, computed {computed}. Rebuild the Unreal target with the current \
             RurealGlue exporter and re-export the snapshot, then regenerate the bindings."
        ));
    }
    Ok(computed)
}

pub(crate) fn format_diagnostics(source: &str, diagnostics: &[IrDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let mut line = format!("{source}: [{}]", diagnostic.code);
            if let Some(key) = &diagnostic.type_key {
                line.push(' ');
                line.push_str(&key.path);
            }
            if let Some(member) = &diagnostic.member {
                line.push_str("::");
                line.push_str(member);
            }
            line.push_str(": ");
            line.push_str(&diagnostic.message);
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn log_snapshot_diagnostics(source: &str, snapshot: &RurealSnapshot) {
    for diagnostic in &snapshot.diagnostics {
        let mut context = format!("{source}");
        if let Some(key) = &diagnostic.type_key {
            context.push(' ');
            context.push_str(&key.path);
        }
        if let Some(member) = &diagnostic.member {
            context.push_str("::");
            context.push_str(member);
        }
        eprintln!(
            "cargo:warning=rureal-codegen: {context}: [{}] {}",
            diagnostic.code, diagnostic.message
        );
    }
}
