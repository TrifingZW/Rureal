//! Exercise generated function descriptors without loading the Unreal host.

#![cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]

use core::{ffi::CStr, ptr};
use rureal::core::script::ScriptClass;
use rureal::sys::{RESULT_INVALID_ARGUMENT, RESULT_OK, RESULT_PANIC, RsScriptCallContext};
use rureal::{RsArray, RsMap, RsSet, RurealKey};

/// Script instance used by the generated callback fixture.
#[derive(Default)]
struct UThunkFixture;

impl ScriptClass for UThunkFixture {
    const NAME: &'static str = "UThunkFixture";
}

#[rureal::uenum(name = "EThunkMode", path = "/Script/RurealGenerated.EThunkMode")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum EThunkMode {
    Off = 0,
    On = 1,
}

impl RurealKey for EThunkMode {
    fn key_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn key_hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::hash::Hash::hash(self, state);
    }
}

#[rureal::ufunction]
impl UThunkFixture {
    fn read_mode(value: EThunkMode) -> i32 {
        match value {
            EThunkMode::Off => 10,
            EThunkMode::On => 20,
        }
    }

    fn read_optional_mode(value: Option<EThunkMode>) -> i32 {
        value.map_or(0, Self::read_mode)
    }

    fn read_modes(values: RsArray<Option<EThunkMode>>) -> i32 {
        values.len() as i32
    }

    fn read_mode_map(values: RsMap<EThunkMode, Option<EThunkMode>>) -> i32 {
        values.len() as i32
    }

    fn read_mode_set(values: RsSet<EThunkMode>) -> i32 {
        values.len() as i32
    }

    /// Return a value through the normal static invocation path.
    fn answer() -> i32 {
        42
    }

    /// Panic before any output is written.
    fn static_panic() -> i32 {
        panic!("static fixture panic")
    }

    /// Return a value only when an instance was borrowed successfully.
    fn instance_answer(&self) -> i32 {
        7
    }

    /// Panic inside the borrowed instance path.
    fn instance_panic(&self) -> i32 {
        panic!("instance fixture panic")
    }

    /// Publish a container through a pure out parameter.
    fn fill(#[out] values: &mut rureal::RsArray<i32>) {
        values.push(1);
    }

    /// Publish a string through a pure out parameter.
    fn fill_text(#[out] value: &mut String) {
        value.push_str("ready");
    }
}

/// Invoke the callback from the same static descriptor a host would consume.
fn invoke(name: &str, object_id: u64, result: &mut i32) -> i32 {
    invoke_with_value(name, object_id, result, None)
}

fn invoke_with_value(name: &str, object_id: u64, result: &mut i32, mut value: Option<i32>) -> i32 {
    let shard = rureal::core::registry::functions_for(UThunkFixture::NAME)
        .into_iter()
        .find(|shard| {
            // SAFETY: The macro emits a static NUL-terminated function name.
            unsafe { CStr::from_ptr(shard.descriptor.name) }.to_bytes() == name.as_bytes()
        })
        .expect("function descriptor is registered");
    let offset = 0;
    let (params, param_offsets) = match value.as_mut() {
        Some(value) => (ptr::from_mut(value).cast(), ptr::from_ref(&offset)),
        None => (ptr::null_mut(), ptr::null()),
    };
    let context = RsScriptCallContext {
        params,
        param_offsets,
        return_address: ptr::from_mut(result).cast(),
        reserved: 0,
        function: ptr::null(),
    };
    // SAFETY: The fixture uses either no input or one i32 enum slot at offset 0.
    unsafe {
        shard.descriptor.invoke.expect("function has an invoke callback")(object_id, &context)
    }
}

/// Failure must not publish a return value or be reported as a successful call.
#[test]
fn generated_thunks_preserve_invocation_status() {
    let mut result = -1;
    assert_eq!(invoke("Answer", 0, &mut result), RESULT_OK);
    assert_eq!(result, 42);
    assert_eq!(invoke("StaticPanic", 0, &mut result), RESULT_PANIC);
    assert_eq!(result, 42);

    const OBJECT_ID: u64 = 42;
    assert_eq!(invoke("InstanceAnswer", OBJECT_ID, &mut result), RESULT_INVALID_ARGUMENT);
    assert_eq!(result, 42);
    rureal::instance::insert(OBJECT_ID, UThunkFixture);
    assert_eq!(invoke("InstanceAnswer", OBJECT_ID, &mut result), RESULT_OK);
    assert_eq!(result, 7);
    assert_eq!(invoke("InstancePanic", OBJECT_ID, &mut result), RESULT_PANIC);
    assert_eq!(result, 7);
    rureal::instance::with::<UThunkFixture, _>(OBJECT_ID, |_| {
        assert_eq!(invoke("InstanceAnswer", OBJECT_ID, &mut result), RESULT_INVALID_ARGUMENT);
        assert_eq!(result, 7);
    })
    .expect("fixture instance exists");
    rureal::instance::remove(OBJECT_ID);
}

/// Invoke a returning function with no return slot at all.
fn invoke_without_return_slot(name: &str) -> i32 {
    let shard = rureal::core::registry::functions_for(UThunkFixture::NAME)
        .into_iter()
        .find(|shard| {
            // SAFETY: The macro emits a static NUL-terminated function name.
            unsafe { CStr::from_ptr(shard.descriptor.name) }.to_bytes() == name.as_bytes()
        })
        .expect("function descriptor is registered");
    let context = RsScriptCallContext {
        params: ptr::null_mut(),
        param_offsets: ptr::null(),
        return_address: ptr::null_mut(),
        reserved: 0,
        function: ptr::null(),
    };
    // SAFETY: Zero-argument callback with an explicitly absent return slot.
    unsafe { shard.descriptor.invoke.expect("function has an invoke callback")(0, &context) }
}

#[test]
fn missing_return_slot_is_a_failure() {
    assert_eq!(invoke_without_return_slot("Answer"), RESULT_INVALID_ARGUMENT);
}

#[test]
fn out_container_without_a_host_frame_fails_instead_of_succeeding() {
    // Resizing the host container requires a live reflection frame. Without one
    // the thunk must report a marshalling failure, not a silent success.
    let mut result = -1;
    assert_eq!(invoke("Fill", 0, &mut result), RESULT_INVALID_ARGUMENT);
}

#[test]
fn string_out_without_a_host_frame_fails_instead_of_succeeding() {
    let mut result = -1;
    assert_eq!(invoke("FillText", 0, &mut result), RESULT_INVALID_ARGUMENT);
}

#[test]
fn direct_enum_argument_rejects_unknown_discriminants() {
    let mut result = -1;
    assert_eq!(invoke_with_value("ReadMode", 0, &mut result, Some(1)), RESULT_OK);
    assert_eq!(result, 20);
    assert_eq!(invoke_with_value("ReadMode", 0, &mut result, Some(37)), RESULT_INVALID_ARGUMENT,);
    assert_eq!(result, 20);
    assert_eq!(invoke("ReadMode", 0, &mut result), RESULT_INVALID_ARGUMENT);
    assert_eq!(result, 20);
}

#[test]
fn reflection_backed_enum_arguments_require_a_host_frame() {
    // A missing frame is an error, not an unset optional or empty container.
    for name in ["ReadOptionalMode", "ReadModes", "ReadModeMap", "ReadModeSet"] {
        let mut result = -1;
        assert_eq!(invoke(name, 0, &mut result), RESULT_INVALID_ARGUMENT, "{name}");
        assert_eq!(result, -1, "{name} must not publish a return value");
    }
}
