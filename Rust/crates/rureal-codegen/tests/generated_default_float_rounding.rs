//! Checks that `CPP_Default_*` integral tokens are never silently rounded when
//! the destination parameter is floating point.
//!
//! The raw metadata is typed as `DefaultValue::Cpp`, so it used to be parsed
//! directly as `f64` and then cast down to `f32`. An integral token such as
//! `16777217` therefore became the convenience argument `16777216.0_f32`.
//! Integral tokens now enter the integer path and reuse its exactness guard:
//! only exactly representable values produce a convenience entry, while every
//! other token stays an explicit parameter. Non-integral spellings (`1.5`,
//! exponent form) keep their existing behavior, and ambiguous leading-zero
//! digits remain rejected.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use common::{class, ordinary_function_with_metadata, param, scalar, snapshot};

struct ScratchDirectory(PathBuf);

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn defaulted_scalar_function(name: &str, scalar_name: &str, default: &str) -> serde_json::Value {
    ordinary_function_with_metadata(
        name,
        vec![param("Value", scalar(scalar_name), "in")],
        None,
        json!({"CPP_Default_Value": default}),
    )
}

#[test]
fn integral_cpp_defaults_never_round_into_float_parameters() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock").as_nanos();
    let directory =
        std::env::temp_dir().join(format!("rureal-float-defaults-{}-{nonce}", std::process::id()));
    fs::create_dir(&directory).expect("create isolated float defaults fixture directory");
    let directory = ScratchDirectory(directory);

    let shard = snapshot(vec![class(
        "UFloatDefaultFixture",
        "/Script/RurealFixture.FloatDefaultFixture",
        Vec::new(),
        vec![
            // 2^24: the last integer boundary whose neighbours are still
            // exactly representable in f32.
            defaulted_scalar_function("F32Exact", "Float", "16777216"),
            // 2^24 + 1 rounds to 16777216 in f32 and must stay explicit.
            defaulted_scalar_function("F32Rounded", "Float", "16777217"),
            defaulted_scalar_function("F32NegativeRounded", "Float", "-16777217"),
            // The same token is exact in f64, so the destination type, not
            // the token alone, decides whether the value is faithful.
            defaulted_scalar_function("F64Exact", "Double", "16777217"),
            // 2^53 is the last consecutive integer f64 represents exactly.
            defaulted_scalar_function("F64BoundaryExact", "Double", "9007199254740992"),
            defaulted_scalar_function("F64Rounded", "Double", "9007199254740993"),
            // Larger than u64 and not f64-exact either: rejected explicitly
            // instead of being emitted as a rounded literal.
            defaulted_scalar_function("F64HugeUnsigned", "Double", "18446744073709551615"),
            // Non-integral spellings keep their existing interpretation.
            defaulted_scalar_function("DecimalFloat", "Float", "1.5"),
            // Signed zero is exactly representable and must keep its sign.
            defaulted_scalar_function("SignedZero", "Float", "-0"),
            // Ambiguous leading-zero digits stay rejected.
            defaulted_scalar_function("LeadingZero", "Float", "010"),
            // Integer destinations keep their existing behavior.
            defaulted_scalar_function("IntExact", "Int32", "2"),
        ],
    )]);
    fs::write(directory.0.join("FloatDefaults.rureal.json"), shard.to_string())
        .expect("write float defaults shard");
    common::write_manifest(&directory.0);
    let output = directory.0.join("generated");
    let (generated, report) = common::generate_split_tree_with_report(&directory.0, &output)
        .expect("generate float defaults bindings");
    let source = &generated.source;

    // Every member keeps its full, explicit entry regardless of whether the
    // default could be interpreted.
    for signature in [
        "pub fn f32_exact(&self, value: f32) -> Option<()>",
        "pub fn f32_rounded(&self, value: f32) -> Option<()>",
        "pub fn f32_negative_rounded(&self, value: f32) -> Option<()>",
        "pub fn f64_exact(&self, value: f64) -> Option<()>",
        "pub fn f64_boundary_exact(&self, value: f64) -> Option<()>",
        "pub fn f64_rounded(&self, value: f64) -> Option<()>",
        "pub fn f64_huge_unsigned(&self, value: f64) -> Option<()>",
        "pub fn decimal_float(&self, value: f32) -> Option<()>",
        "pub fn signed_zero(&self, value: f32) -> Option<()>",
        "pub fn leading_zero(&self, value: f32) -> Option<()>",
        "pub fn int_exact(&self, value: i32) -> Option<()>",
    ] {
        assert!(source.contains(signature), "missing full entry: {signature}");
    }

    // Exactly representable integral tokens keep their convenience entries.
    assert!(
        source.contains("pub fn f32_exact_with_defaults(&self) -> Option<()>"),
        "exact f32 default lost its convenience entry"
    );
    assert!(source.contains("self.try_f32_exact(16777216.0_f32)"));
    assert!(source.contains("pub fn f64_exact_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_f64_exact(16777217.0_f64)"));
    assert!(source.contains("pub fn f64_boundary_exact_with_defaults(&self) -> Option<()>"));

    // Non-integral and signed-zero spellings are unchanged.
    assert!(source.contains("pub fn decimal_float_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_decimal_float(1.5_f32)"));
    assert!(source.contains("pub fn signed_zero_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_signed_zero(-0.0_f32)"));
    assert!(source.contains("pub fn int_exact_with_defaults(&self) -> Option<()>"));
    assert!(source.contains("self.try_int_exact(2_i32)"));

    // Rounding, overflow and ambiguity produce no convenience entry.
    for wrapper in [
        "f32_rounded_with_defaults",
        "f32_negative_rounded_with_defaults",
        "f64_rounded_with_defaults",
        "f64_huge_unsigned_with_defaults",
        "leading_zero_with_defaults",
    ] {
        assert!(
            !source.contains(wrapper),
            "rounded default produced a convenience entry: {wrapper}"
        );
    }

    // The uninterpreted metadata is still visible in the parameter docs.
    for raw in [
        "/// UHT default for \"Value\": CPP_Default \"16777217\".",
        "/// UHT default for \"Value\": CPP_Default \"-16777217\".",
        "/// UHT default for \"Value\": CPP_Default \"9007199254740993\".",
        "/// UHT default for \"Value\": CPP_Default \"18446744073709551615\".",
        "/// UHT default for \"Value\": CPP_Default \"010\".",
    ] {
        assert!(source.contains(raw), "missing raw metadata for rejected default: {raw}");
    }

    assert_eq!(report.functions, 11);
}
