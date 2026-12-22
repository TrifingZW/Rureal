//! Canonical JSON and deterministic SHA-256 fingerprints for IR snapshots.

use serde::Serialize;

use crate::model::*;
use crate::sha256;
use crate::validate::{IrDiagnostic, canonicalize};

/// External inputs that participate in the ABI fingerprint.
///
/// The snapshot itself contributes schema/IR versions, engine identity,
/// canonical types with descriptor layout proofs, external type declarations
/// and the capability manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbiFingerprintInputs<'a> {
    /// Host ABI version of the runtime host table.
    pub host_abi_version: u32,
    /// Descriptor ABI version of the generated reflection descriptors.
    pub descriptor_abi_version: u32,
    /// Version string of the code generator that will consume the IR.
    pub codegen_version: &'a str,
}

/// Produce canonical JSON with a cleared fingerprint field.
pub fn canonical_json(snapshot: &RurealSnapshot) -> Result<String, IrDiagnostic> {
    let mut canonical = snapshot.clone();
    canonical.abi_fingerprint = None;
    canonicalize(&mut canonical);
    serde_json::to_string(&canonical).map_err(|error| {
        IrDiagnostic::error(
            "serialize_failed",
            format!("cannot serialize canonical snapshot: {error}"),
        )
    })
}

/// Compute a `sha256:`-prefixed digest of arbitrary bytes.
///
/// This is the shared hash primitive for derived contracts such as an artifact
/// fingerprint over multiple reflection shards.
pub fn bytes_fingerprint(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256::hex_digest(bytes))
}

/// Compute a deterministic digest over the complete canonical snapshot.
///
/// This is a general content identity; it includes diagnostics and does not
/// prove ABI compatibility. Use [`abi_fingerprint`] for the protected contract.
pub fn content_fingerprint(snapshot: &RurealSnapshot) -> Result<String, IrDiagnostic> {
    let json = canonical_json(snapshot)?;
    Ok(bytes_fingerprint(json.as_bytes()))
}

/// Compute the protected ABI fingerprint for a snapshot and external contract inputs.
///
/// Protected inputs are the schema/IR versions, engine identity, canonical types
/// (including descriptor layout proofs), external type declarations, capability
/// manifest, host ABI version, descriptor ABI version and codegen version.
pub fn abi_fingerprint(
    snapshot: &RurealSnapshot,
    inputs: &AbiFingerprintInputs<'_>,
) -> Result<String, IrDiagnostic> {
    let mut canonical = snapshot.clone();
    canonical.abi_fingerprint = None;
    canonical.capabilities = snapshot.capabilities.clone();
    canonicalize(&mut canonical);

    let document = AbiDocument {
        schema_version: canonical.schema_version,
        ir_version: canonical.ir_version,
        engine: &canonical.engine,
        types: &canonical.types,
        external_types: &canonical.external_types,
        capabilities: canonical.capabilities.as_ref(),
        host_abi_version: inputs.host_abi_version,
        descriptor_abi_version: inputs.descriptor_abi_version,
        codegen_version: inputs.codegen_version,
    };
    let json = serde_json::to_string(&document).map_err(|error| {
        IrDiagnostic::error(
            "serialize_failed",
            format!("cannot serialize ABI fingerprint document: {error}"),
        )
    })?;
    Ok(bytes_fingerprint(json.as_bytes()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AbiDocument<'a> {
    schema_version: u64,
    ir_version: u64,
    engine: &'a EngineIdentity,
    types: &'a [TypeDef],
    external_types: &'a [ExternalTypeDef],
    capabilities: Option<&'a CapabilityManifest>,
    host_abi_version: u32,
    descriptor_abi_version: u32,
    codegen_version: &'a str,
}
