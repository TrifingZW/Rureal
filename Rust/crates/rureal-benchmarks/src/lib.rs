//! Host-independent microbenchmark harness for Rureal type-safety paths.
//!
//! These benchmarks intentionally avoid the Unreal host: they measure the Rust-side
//! slot codecs, dynamic value conversions, path construction, handle validation error
//! paths and synthetic call-shape packing. Results are lower bounds, not live UE call
//! timings.

use std::ffi::CString;
use std::hint::black_box;
use std::time::Instant;

use rureal_core::error::ScriptResult;
use rureal_core::rureal_sys as sys;
use rureal_core::script::container::RsArray;
use rureal_core::script::handle::{
    ClassHandle, FunctionHandle, HandleValue, PropertyHandle, TypeId,
};
use rureal_core::script::property;
use rureal_core::script::types::{CallContext, ScriptArg, ScriptFfi, ScriptStr};
use rureal_core::script::value::{
    OwnedScriptValue, Path, SIDE_VALUE, ScriptStructRef, ScriptValue, ToOwnedScriptValue,
};

/// Iteration control for the benchmark harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BenchConfig {
    pub iterations: u64,
    pub samples: usize,
    pub warmup: u64,
}

impl BenchConfig {
    pub const fn standard() -> Self {
        Self {
            iterations: 20_000,
            samples: 5,
            warmup: 2_000,
        }
    }

    pub const fn quick() -> Self {
        Self {
            iterations: 2_000,
            samples: 3,
            warmup: 200,
        }
    }

    /// Apply optional environment overrides for CI and local profiling.
    pub fn apply_env(&mut self) {
        self.iterations = env_u64("RUREAL_BENCH_ITERS").unwrap_or(self.iterations).max(1);
        if let Some(samples) = env_u64("RUREAL_BENCH_SAMPLES") {
            self.samples = usize::try_from(samples.max(1)).unwrap_or(self.samples);
        }
        self.warmup = env_u64("RUREAL_BENCH_WARMUP").unwrap_or(self.warmup);
    }
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// One benchmark result row.
#[derive(Clone, Debug)]
pub struct BenchRecord {
    pub group: &'static str,
    pub name: &'static str,
    pub iterations: u64,
    pub samples: usize,
    pub ns_per_op: f64,
    pub min_ns_per_op: f64,
    pub max_ns_per_op: f64,
    pub checksum: u64,
}

impl BenchRecord {
    /// Stable human-readable line with units and iteration counts.
    pub fn line(&self) -> String {
        format!(
            "{:<20} {:<40} {:>10.1} ns/op  iters={} samples={} min={:.1} max={:.1} checksum={:#018x}",
            self.group,
            self.name,
            self.ns_per_op,
            self.iterations,
            self.samples,
            self.min_ns_per_op,
            self.max_ns_per_op,
            self.checksum
        )
    }
}

#[repr(align(8))]
struct Slot {
    bytes: [u8; 1024],
}

impl Slot {
    fn new() -> Self {
        Self {
            bytes: [0u8; 1024],
        }
    }

    fn as_ptr(&self) -> *const core::ffi::c_void {
        self.bytes.as_ptr().cast()
    }

    fn as_mut_ptr(&mut self) -> *mut core::ffi::c_void {
        self.bytes.as_mut_ptr().cast()
    }
}

fn context_for<F: ScriptFfi>(size: usize) -> CallContext {
    CallContext::new().with_slot_size(size).with_expected(F::ffi_type())
}

fn encode_slot<F: ScriptFfi>(
    slot: &mut Slot,
    value: &F,
    context: &CallContext,
) -> ScriptResult<()> {
    // SAFETY: Slot storage is at least as large and aligned as every fixture type;
    // context carries the exact encoded size and expected FFI type.
    unsafe { value.clone_to_ptr(slot.as_mut_ptr(), context) }
}

fn decode_slot<F: ScriptFfi>(slot: &Slot, context: &CallContext) -> ScriptResult<F> {
    // SAFETY: Slot storage was initialized by encode_slot for the same fixture type
    // and context; variable-length decoding receives the slot size.
    unsafe { F::from_ptr(slot.as_ptr(), context) }
}

fn measure(
    group: &'static str,
    name: &'static str,
    config: &BenchConfig,
    mut routine: impl FnMut() -> u64,
) -> BenchRecord {
    for _ in 0..config.warmup {
        black_box(routine());
    }

    let mut samples = Vec::with_capacity(config.samples);
    let mut checksum = 0u64;
    for _ in 0..config.samples {
        let start = Instant::now();
        let mut sample_sum = 0u64;
        for _ in 0..config.iterations {
            sample_sum = sample_sum.wrapping_add(black_box(routine()));
        }
        let elapsed = start.elapsed();
        checksum = checksum.wrapping_add(sample_sum);
        samples.push(elapsed.as_nanos() as f64 / config.iterations as f64);
    }
    samples.sort_by(|left, right| left.total_cmp(right));
    let median = samples[samples.len() / 2];
    let min = samples[0];
    let max = samples[samples.len() - 1];

    BenchRecord {
        group,
        name,
        iterations: config.iterations,
        samples: config.samples,
        ns_per_op: median,
        min_ns_per_op: min,
        max_ns_per_op: max,
        checksum,
    }
}

/// Run all host-independent benchmarks in a deterministic order.
pub fn run_benchmarks(config: &BenchConfig) -> Vec<BenchRecord> {
    let mut records = Vec::new();
    codec_scalar(config, &mut records);
    codec_string(config, &mut records);
    codec_option(config, &mut records);
    codec_vec(config, &mut records);
    codec_struct(config, &mut records);
    container_dynamic(config, &mut records);
    property_legacy(config, &mut records);
    property_handle(config, &mut records);
    call_slot(config, &mut records);
    call_handle(config, &mut records);
    records
}

fn codec_scalar(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "codec.scalar";
    let mut encode_slot_buffer = Slot::new();
    let mut decode_slot_buffer = Slot::new();
    let value = 0x1234_5678i32;
    let encode_ctx = context_for::<i32>(4);
    let decode_ctx = context_for::<i32>(4);
    let _ = encode_slot(&mut decode_slot_buffer, &value, &encode_ctx);

    records.push(measure(GROUP, "scalar_i32_slot_encode", config, || {
        let ok = encode_slot(&mut encode_slot_buffer, &value, &encode_ctx).is_ok();
        u64::from(ok) + u64::from(encode_slot_buffer.bytes[0])
    }));
    records.push(measure(GROUP, "scalar_i32_slot_decode", config, || {
        decode_slot::<i32>(&decode_slot_buffer, &decode_ctx).map_or(0, |decoded| decoded as u64)
    }));
    let mut roundtrip_slot = Slot::new();
    records.push(measure(GROUP, "scalar_i32_slot_roundtrip", config, || {
        let ok = encode_slot(&mut roundtrip_slot, &value, &encode_ctx).is_ok();
        let decoded = decode_slot::<i32>(&roundtrip_slot, &decode_ctx).map_or(0, |v| v as u64);
        u64::from(ok) ^ decoded
    }));

    let owned = OwnedScriptValue::number_bits(sys::SCRIPT_TYPE_INT32, value as i64 as u64);
    records.push(measure(GROUP, "scalar_i32_legacy_owned_decode", config, || {
        ScriptValue::from_owned_script_value(black_box(&owned))
            .map_or(0, |decoded| decoded.as_i32().map_or(0, |v| v as u64))
    }));
    let dynamic = ScriptValue::Int32(value);
    records.push(measure(GROUP, "scalar_i32_legacy_dynamic_extract", config, || {
        dynamic.as_i32().map_or(0, |v| v as u64)
    }));
}

fn codec_string(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "codec.string";
    let text = String::from("player_health_label_0123456789");
    let size = text.encoded_size();
    let context = context_for::<String>(size);
    let mut encode_slot_buffer = Slot::new();
    let mut decode_slot_buffer = Slot::new();
    let _ = encode_slot(&mut decode_slot_buffer, &text, &context);

    records.push(measure(GROUP, "string_slot_encode", config, || {
        let ok = encode_slot(&mut encode_slot_buffer, &text, &context).is_ok();
        u64::from(ok) + u64::from(encode_slot_buffer.bytes[0])
    }));
    records.push(measure(GROUP, "string_slot_decode", config, || {
        decode_slot::<String>(&decode_slot_buffer, &context)
            .map_or(0, |decoded| decoded.len() as u64)
    }));

    let borrowed = ScriptStr::new(text.as_str());
    let borrowed_size = borrowed.encoded_size();
    let borrowed_ctx = context_for::<ScriptStr<'_>>(borrowed_size);
    let mut borrowed_slot = Slot::new();
    records.push(measure(GROUP, "string_borrowed_arg_encode", config, || {
        let arg = text.as_arg();
        match arg {
            Ok(arg) => {
                let ok = encode_slot(&mut borrowed_slot, &arg, &borrowed_ctx).is_ok();
                u64::from(ok) + u64::from(borrowed_slot.bytes[4])
            }
            Err(_) => 0,
        }
    }));

    records.push(measure(GROUP, "string_legacy_owned_encode", config, || {
        let owned = black_box(text.to_owned_script_value());
        black_box(&owned);
        1
    }));

    let owned = OwnedScriptValue::text(
        sys::SCRIPT_TYPE_STRING,
        Some(CString::new(text.as_str()).expect("static string has no NUL")),
    );
    records.push(measure(GROUP, "string_legacy_owned_decode", config, || {
        ScriptValue::from_owned_script_value(black_box(&owned))
            .map_or(0, |decoded| decoded.as_str().map_or(0, |value| value.len() as u64))
    }));
}

fn codec_option(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "codec.option";
    let value = Some(String::from("optional-name"));
    let size = value.encoded_size();
    let context = context_for::<Option<String>>(size);
    let mut encode_slot_buffer = Slot::new();
    let mut decode_slot_buffer = Slot::new();
    let _ = encode_slot(&mut decode_slot_buffer, &value, &context);

    records.push(measure(GROUP, "option_string_slot_encode", config, || {
        let ok = encode_slot(&mut encode_slot_buffer, &value, &context).is_ok();
        u64::from(ok) + u64::from(encode_slot_buffer.bytes[0])
    }));
    records.push(measure(GROUP, "option_string_slot_decode", config, || {
        decode_slot::<Option<String>>(&decode_slot_buffer, &context)
            .map_or(0, |decoded| decoded.map_or(0, |text| text.len() as u64))
    }));

    records.push(measure(GROUP, "option_i32_legacy_dynamic_extract", config, || {
        let dynamic = ScriptValue::Optional(Some(Box::new(ScriptValue::Int32(42))));
        Option::<i32>::try_from(dynamic).map_or(0, |value| value.unwrap_or(0) as u64)
    }));
}

fn codec_vec(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "codec.vec";
    let ints: Vec<i32> = (0..16).map(|index| index * 3 - 7).collect();
    let ints_size = ints.encoded_size();
    let ints_ctx = context_for::<Vec<i32>>(ints_size);
    let mut ints_encode = Slot::new();
    let mut ints_decode = Slot::new();
    let _ = encode_slot(&mut ints_decode, &ints, &ints_ctx);

    records.push(measure(GROUP, "vec_i32_slot_encode", config, || {
        let ok = encode_slot(&mut ints_encode, &ints, &ints_ctx).is_ok();
        u64::from(ok) + u64::from(ints_encode.bytes[0])
    }));
    records.push(measure(GROUP, "vec_i32_slot_decode", config, || {
        decode_slot::<Vec<i32>>(&ints_decode, &ints_ctx).map_or(0, |values| values.len() as u64)
    }));

    let strings: Vec<String> =
        ["alpha", "beta", "gamma", "delta"].into_iter().map(String::from).collect();
    let strings_size = strings.encoded_size();
    let strings_ctx = context_for::<Vec<String>>(strings_size);
    let mut strings_encode = Slot::new();
    let mut strings_decode = Slot::new();
    let _ = encode_slot(&mut strings_decode, &strings, &strings_ctx);

    records.push(measure(GROUP, "vec_string_slot_encode", config, || {
        let ok = encode_slot(&mut strings_encode, &strings, &strings_ctx).is_ok();
        u64::from(ok) + u64::from(strings_encode.bytes[0])
    }));
    records.push(measure(GROUP, "vec_string_slot_decode", config, || {
        decode_slot::<Vec<String>>(&strings_decode, &strings_ctx)
            .map_or(0, |values| values.iter().map(|text| text.len() as u64).sum())
    }));
}

fn codec_struct(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "codec.struct";
    // External crates cannot implement the sealed ScriptType for a custom struct,
    // so a tuple aggregate exercises the same framed, struct-shaped slot codec.
    let aggregate = (17i32, String::from("struct-field"));
    let aggregate_size = aggregate.encoded_size();
    let aggregate_ctx = context_for::<(i32, String)>(aggregate_size);
    let mut aggregate_encode = Slot::new();
    let mut aggregate_decode = Slot::new();
    let _ = encode_slot(&mut aggregate_decode, &aggregate, &aggregate_ctx);

    records.push(measure(GROUP, "tuple_struct_slot_encode", config, || {
        let ok = encode_slot(&mut aggregate_encode, &aggregate, &aggregate_ctx).is_ok();
        u64::from(ok) + u64::from(aggregate_encode.bytes[0])
    }));
    records.push(measure(GROUP, "tuple_struct_slot_decode", config, || {
        decode_slot::<(i32, String)>(&aggregate_decode, &aggregate_ctx)
            .map_or(0, |(number, text)| number as u64 + text.len() as u64)
    }));

    let bytes = 0x0102_0304i32.to_le_bytes();
    let type_id = TypeId::new(7);
    records.push(measure(GROUP, "struct_bytes_typed_decode", config, || {
        ScriptStructRef::new(type_id, &bytes).decode::<i32>().map_or(0, |decoded| decoded as u64)
    }));
    let struct_ref = ScriptStructRef::new(type_id, &bytes);
    records.push(measure(GROUP, "struct_bytes_dynamic_to_owned", config, || {
        let owned = struct_ref.to_owned();
        owned.as_struct_bytes().map_or(0, |value| value.len() as u64)
    }));
}

fn container_dynamic(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "container.dynamic";
    let array: RsArray<i32> = RsArray::from(vec![1i32, -2, 3, 4, 5, 6, 7, 8]);
    records.push(measure(GROUP, "rsarray_i32_to_dynamic", config, || {
        let dynamic = ScriptValue::from(&array);
        dynamic.as_array().map_or(0, |values| values.len() as u64)
    }));

    let dynamic_array =
        ScriptValue::Array((0..16).map(|index| ScriptValue::Int32(index * 5 - 11)).collect());
    records.push(measure(GROUP, "dynamic_to_rsarray_i32", config, || {
        RsArray::<i32>::try_from(dynamic_array.to_ref()).map_or(0, |values| values.len() as u64)
    }));
    records.push(measure(GROUP, "dynamic_vec_to_ref", config, || {
        let view = dynamic_array.to_ref();
        view.as_array().map_or(0, |array| array.len() as u64)
    }));
}

fn property_legacy(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "property.legacy";
    records.push(measure(GROUP, "legacy_get_i32", config, || {
        u64::from(black_box(property::get_i32(black_box(1), black_box("Health"))) != 0)
    }));
    records.push(measure(GROUP, "legacy_set_i32", config, || {
        u64::from(property::set_i32(black_box(1), black_box("Health"), 42))
    }));
    records.push(measure(GROUP, "legacy_get_string", config, || {
        property::get_string(black_box(1), black_box("Label")).len() as u64
    }));
    records.push(measure(GROUP, "legacy_set_string", config, || {
        u64::from(property::set_string(black_box(1), black_box("Label"), "player"))
    }));
    records.push(measure(GROUP, "path_build", config, || {
        let path = Path::new("Inventory")
            .with_segment(sys::SCRIPT_TYPE_ARRAY, 0, SIDE_VALUE)
            .with_field("Count");
        let raw = path.as_raw();
        raw.segment_count as u64 + path.name().len() as u64
    }));
}

fn property_handle(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "property.handle";
    records.push(measure(GROUP, "handle_resolve_error_path", config, || {
        u64::from(PropertyHandle::<i32>::resolve("/Script/Engine.Actor", "Health").is_err())
    }));
    records.push(measure(GROUP, "handle_value_read_error_path", config, || {
        let result = <i32 as HandleValue>::read_property(1, "Health");
        result.map_or(1, |value| value as u64)
    }));
}

fn call_slot(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "call.slot";
    let mut scalar_slots = [Slot::new(), Slot::new(), Slot::new()];
    let int_ctx = context_for::<i32>(4);
    let double_ctx = context_for::<f64>(8);
    let bool_ctx = context_for::<bool>(1);
    records.push(measure(GROUP, "pack_scalar_args", config, || {
        let ok_int = encode_slot(&mut scalar_slots[0], &42i32, &int_ctx).is_ok();
        let ok_double = encode_slot(&mut scalar_slots[1], &2.5f64, &double_ctx).is_ok();
        let ok_bool = encode_slot(&mut scalar_slots[2], &true, &bool_ctx).is_ok();
        u64::from(ok_int)
            + u64::from(ok_double)
            + u64::from(ok_bool)
            + u64::from(scalar_slots[0].bytes[0])
            + u64::from(scalar_slots[1].bytes[0])
            + u64::from(scalar_slots[2].bytes[0])
    }));

    let text = String::from("inventory-item");
    let values: Vec<i32> = (0..8).collect();
    let text_size = text.encoded_size();
    let values_size = values.encoded_size();
    let text_ctx = context_for::<ScriptStr<'_>>(text_size);
    let values_ctx = context_for::<Vec<i32>>(values_size);
    let mut mixed_slots = [Slot::new(), Slot::new(), Slot::new()];
    records.push(measure(GROUP, "pack_mixed_args", config, || {
        let ok_int = encode_slot(&mut mixed_slots[0], &7i32, &int_ctx).is_ok();
        let ok_text = match text.as_arg() {
            Ok(arg) => encode_slot(&mut mixed_slots[1], &arg, &text_ctx).is_ok(),
            Err(_) => false,
        };
        let ok_values = encode_slot(&mut mixed_slots[2], &values, &values_ctx).is_ok();
        u64::from(ok_int)
            + u64::from(ok_text)
            + u64::from(ok_values)
            + u64::from(mixed_slots[0].bytes[0])
            + u64::from(mixed_slots[1].bytes[4])
            + u64::from(mixed_slots[2].bytes[0])
    }));

    let mut return_int = Slot::new();
    let _ = encode_slot(&mut return_int, &99i32, &int_ctx);
    let returned_text = String::from("returned-value");
    let returned_text_ctx = context_for::<String>(returned_text.encoded_size());
    let mut return_text = Slot::new();
    let _ = encode_slot(&mut return_text, &returned_text, &returned_text_ctx);
    records.push(measure(GROUP, "unpack_returns", config, || {
        let int_value = decode_slot::<i32>(&return_int, &int_ctx).map_or(0, |v| v as u64);
        let text_value = decode_slot::<String>(&return_text, &returned_text_ctx)
            .map_or(0, |value| value.len() as u64);
        int_value + text_value
    }));
}

fn call_handle(config: &BenchConfig, records: &mut Vec<BenchRecord>) {
    const GROUP: &str = "call.handle";
    records.push(measure(GROUP, "function_handle_resolve_error_path", config, || {
        u64::from(FunctionHandle::resolve("/Script/Engine.Actor", "K2_GetActorLocation").is_err())
    }));
    records.push(measure(GROUP, "class_handle_resolve_error_path", config, || {
        u64::from(ClassHandle::resolve("/Script/Engine.Actor").is_err())
    }));
    records.push(measure(GROUP, "function_handle_invalid_identifier", config, || {
        u64::from(FunctionHandle::resolve("", "K2_GetActorLocation").is_err())
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harness_runs_quick_with_stable_shapes_and_checksums() {
        let config = BenchConfig {
            iterations: 32,
            samples: 2,
            warmup: 4,
        };
        let first = run_benchmarks(&config);
        let second = run_benchmarks(&config);

        let shape = |records: &[BenchRecord]| {
            records.iter().map(|record| (record.group, record.name)).collect::<Vec<_>>()
        };
        assert!(!first.is_empty());
        assert_eq!(shape(&first), shape(&second));

        for (left, right) in first.iter().zip(&second) {
            assert!(left.ns_per_op.is_finite() && left.ns_per_op >= 0.0);
            assert!(left.min_ns_per_op <= left.ns_per_op);
            assert!(left.ns_per_op <= left.max_ns_per_op);
            assert!(left.min_ns_per_op <= left.max_ns_per_op);
            assert_eq!(left.iterations, config.iterations);
            assert_eq!(left.samples, config.samples);
            assert_eq!(left.checksum, right.checksum, "{}/{}", left.group, left.name);
            assert!(left.line().contains("ns/op"));
        }

        let required_groups = [
            "codec.scalar",
            "codec.string",
            "codec.option",
            "codec.vec",
            "codec.struct",
            "container.dynamic",
            "property.legacy",
            "property.handle",
            "call.slot",
            "call.handle",
        ];
        for group in required_groups {
            assert!(first.iter().any(|record| record.group == group), "missing {group}");
        }

        let mut names = shape(&first);
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), first.len());
    }

    #[test]
    fn quick_config_and_env_override_are_bounded() {
        let quick = BenchConfig::quick();
        assert!(quick.iterations > 0 && quick.samples > 0);
        let mut config = quick;
        config.apply_env();
        assert!(config.iterations >= 1);
        assert!(config.samples >= 1);
    }
}
