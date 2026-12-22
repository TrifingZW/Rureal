//! Shared capability and ABI contract pins for `rureal-sys`.

use rureal_sys::*;

const EXPECTED_CAPABILITIES: &[(&str, u32, u64)] = &[
    ("TaskSchedulerV2", 0, CAPABILITY_TASK_SCHEDULER_V2),
    ("ModuleDependencies", 1, CAPABILITY_MODULE_DEPENDENCIES),
    ("LoadOrderFile", 2, CAPABILITY_LOAD_ORDER_FILE),
    ("UnloadableModules", 3, CAPABILITY_UNLOADABLE_MODULES),
    ("TaskDiagnostics", 4, CAPABILITY_TASK_DIAGNOSTICS),
    ("ReentrancyGuard", 5, CAPABILITY_REENTRANCY_GUARD),
    ("HostDiagnostics", 6, CAPABILITY_HOST_DIAGNOSTICS),
    ("StructuredErrors", 7, CAPABILITY_STRUCTURED_ERRORS),
    ("ClassModuleInfo", 8, CAPABILITY_CLASS_MODULE_INFO),
    ("DescriptorExtensions", 9, CAPABILITY_DESCRIPTOR_EXTENSIONS),
    ("DirectBindings", 10, CAPABILITY_DIRECT_BINDINGS),
    ("TypedHandles", 11, CAPABILITY_TYPED_HANDLES),
    ("DataCodecV2", 12, CAPABILITY_DATA_CODEC_V2),
    ("ReflectionEpoch", 13, CAPABILITY_REFLECTION_EPOCH),
    ("GeneratedAbiFingerprint", 14, CAPABILITY_GENERATED_ABI_FINGERPRINT),
];

#[test]
fn capability_bits_are_unique_and_match_the_manifest() {
    let manifest = include_str!("../capabilities.inl");
    let mut bits = std::collections::BTreeMap::new();
    for line in manifest.lines().map(str::trim) {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let fields: Vec<_> = line
            .strip_prefix("RUREAL_CAPABILITY(")
            .and_then(|row| row.strip_suffix(')'))
            .expect("capability row")
            .split(',')
            .map(str::trim)
            .collect();
        let [name, bit, _label] = fields.as_slice() else {
            panic!("invalid capability row: {line}");
        };
        let bit = bit.parse::<u32>().expect("capability bit");
        assert!(bit < 64, "capability bit must fit in u64: {line}");
        assert!(
            bits.insert(bit, (*name).to_string()).is_none(),
            "duplicate capability bit {bit} for {name}"
        );
    }
    assert_eq!(bits.len(), EXPECTED_CAPABILITIES.len());
    for (name, bit, value) in EXPECTED_CAPABILITIES {
        assert_eq!(bits.get(bit).map(String::as_str), Some(*name));
        assert_eq!(*value, 1u64 << *bit, "generated capability constant for {name}");
    }
}

#[test]
fn abi_versions_are_pinned_without_layout_changes() {
    assert_eq!(ABI_VERSION, 6);
    assert_eq!(HOST_TABLE_SIZE, 48);
    assert_eq!(SCRIPT_ABI_VERSION, 24);
    assert_eq!(SCRIPT_TYPE_ABI_VERSION, 9);
    assert_eq!(SCRIPT_CLASS_FEATURE_MODULE_INFO, 1 << 0);
    assert_eq!(SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE, 1 << 1);
}
