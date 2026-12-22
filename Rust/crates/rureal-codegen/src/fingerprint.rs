//! Protected ABI fingerprint inputs and artifact fingerprint composition.

use rureal_ir::{AbiFingerprintInputs, IrDiagnostic, RurealSnapshot};

/// Version of this code generator, included in every protected ABI fingerprint.
pub const CODEGEN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Host table ABI version from `rureal-sys` (`host-abi` in the contract table).
pub const HOST_ABI_VERSION: u32 = rureal_sys::ABI_VERSION as u32;

/// Descriptor ABI version for the reflection type descriptors.
///
/// The reflection snapshot emits enum, struct, interface and delegate
/// descriptors, which share `rureal-sys`'s `SCRIPT_TYPE_ABI_VERSION`
/// (`type-abi` in the contract table). Script classes use a separate
/// `class-abi` descriptor checked by the host during class registration.
pub const DESCRIPTOR_ABI_VERSION: u32 = rureal_sys::SCRIPT_TYPE_ABI_VERSION as u32;

const ARTIFACT_FINGERPRINT_DOMAIN: &str = "rureal-artifact-abi-v1";

/// Protected fingerprint inputs for every snapshot consumed by code generation.
pub const fn abi_fingerprint_inputs() -> AbiFingerprintInputs<'static> {
    AbiFingerprintInputs {
        host_abi_version: HOST_ABI_VERSION,
        descriptor_abi_version: DESCRIPTOR_ABI_VERSION,
        codegen_version: CODEGEN_VERSION,
    }
}

/// Compute the protected ABI fingerprint for one validated snapshot.
///
/// The snapshot's own `abi_fingerprint` field is ignored, so callers can use
/// the result to verify a supplied fingerprint or embed a computed one.
pub fn snapshot_abi_fingerprint(snapshot: &RurealSnapshot) -> Result<String, IrDiagnostic> {
    rureal_ir::abi_fingerprint(snapshot, &abi_fingerprint_inputs())
}

/// Compute the deterministic artifact fingerprint for a complete input set.
///
/// A single shard uses its own ABI fingerprint directly. Multiple shards are
/// reduced to a domain-separated SHA-256 over the sorted per-shard fingerprints,
/// so the value is independent of input file names and iteration order while
/// still changing whenever any protected input changes.
pub fn artifact_abi_fingerprint(shard_fingerprints: &[String]) -> String {
    if let [single] = shard_fingerprints {
        return single.clone();
    }

    let mut sorted: Vec<&str> = shard_fingerprints.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let mut document = String::from(ARTIFACT_FINGERPRINT_DOMAIN);
    for fingerprint in sorted {
        document.push('\n');
        document.push_str(fingerprint);
    }
    rureal_ir::bytes_fingerprint(document.as_bytes())
}
