//! Typed reflection IR for Rureal engine bindings.
//!
//! The IR is the single source of truth between the UHT exporter and code
//! generation. Parsing is strict for a given schema version, validation returns
//! structured diagnostics instead of panicking, and canonicalization makes
//! generated output and fingerprints reproducible.

mod fingerprint;
mod model;
mod module_manifest;
mod sha256;
mod validate;

pub use fingerprint::*;
pub use model::*;
pub use module_manifest::*;
pub use validate::*;

/// UHT exporter schema version understood by this crate.
pub const SCHEMA_VERSION: u64 = 5;

/// Semantic IR version carried by every snapshot.
pub const IR_VERSION: u64 = 4;

/// File name of the module ownership manifest emitted by the exporter.
pub const MODULE_MANIFEST_FILE: &str = "RurealModules.json";

/// Parse and validate a snapshot from JSON text.
///
/// The version envelope is checked before typed deserialization so callers get
/// a clear migration error even when the payload shape changed between versions.
pub fn parse_snapshot(source: &str, json: &str) -> Result<RurealSnapshot, Vec<IrDiagnostic>> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|error| {
        vec![IrDiagnostic::error("parse_invalid_json", format!("{source}: {error}"))]
    })?;

    check_version_envelope(&value, source)?;

    let snapshot: RurealSnapshot = serde_json::from_value(value).map_err(|error| {
        vec![IrDiagnostic::error("parse_invalid_snapshot", format!("{source}: {error}"))]
    })?;

    validate_snapshot(&snapshot, source)?;
    Ok(snapshot)
}

/// Check the envelope fields before typed deserialization.
pub fn check_version_envelope(
    value: &serde_json::Value,
    source: &str,
) -> Result<(), Vec<IrDiagnostic>> {
    let schema = value.get("schemaVersion").and_then(serde_json::Value::as_u64);
    let ir = value.get("irVersion").and_then(serde_json::Value::as_u64);
    if schema == Some(SCHEMA_VERSION) && ir == Some(IR_VERSION) {
        return Ok(());
    }

    let actual_schema = schema.map_or_else(|| "missing".to_string(), |value| value.to_string());
    let actual_ir = ir.map_or_else(|| "missing".to_string(), |value| value.to_string());
    Err(vec![IrDiagnostic::error(
        "incompatible_version",
        format!(
            "{source}: incompatible reflection snapshot (expected schemaVersion {SCHEMA_VERSION}, \
             irVersion {IR_VERSION}; got schemaVersion {actual_schema}, irVersion {actual_ir}). \
             Rebuild the Unreal target with the current RurealGlue exporter and regenerate the bindings."
        ),
    )])
}
