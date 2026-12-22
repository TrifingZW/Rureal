//! Exercise the actual ABI callback without requiring a network driver.

#![cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]

use core::ffi::CStr;
use rureal::core::script::{ScriptClass, custom_replication_mask};
use rureal::{Base, FName, RsArray, UObj, instance, uclass, ufunction};

#[uclass(base = "/Script/Rureal.RsReplicationActor", custom_replication)]
#[derive(Default)]
struct AConditionProbe {
    base: Base,
    bits: u32,
    #[uproperty(replicated, lifetime = "Custom")]
    first: i32,
    #[uproperty(replicated, lifetime = "SkipOwner")]
    control: i32,
    #[uproperty(replicated, lifetime_condition = "COND_Custom")]
    second: i32,
}

impl AConditionProbe {
    fn custom_replication_state(&self) -> u32 {
        assert_ne!(self.base.id(), 0);
        assert_ne!(self.bits, u32::MAX, "query panic must not escape the ABI");
        self.bits
    }
}

#[uclass]
#[derive(Default)]
struct APlainProbe {
    implementations: i32,
}

#[ufunction(server)]
impl APlainProbe {
    fn ping(&self) {}

    #[ufunction(with_validation)]
    fn validated(&mut self, amount: i32) {
        self.implementations += amount;
    }

    fn validate_validated(&self, amount: i32) -> bool {
        (1..=8).contains(&amount)
    }

    fn inputs(&self, flag: bool, serial: &u64, name: FName, items: &RsArray<i64>, object: UObj) {
        let _ = (flag, serial, name, items, object);
    }
}

fn descriptor<T: ScriptClass>() -> &'static rureal::sys::RsScriptClassDescriptor {
    rureal::core::registry::collect_classes()
        .into_iter()
        .map(|s| s.descriptor)
        .find(|desc| {
            // SAFETY: Class shards contain static names emitted by #[uclass].
            unsafe { CStr::from_ptr(desc.class_name) }.to_bytes() == T::NAME.as_bytes()
        })
        .unwrap()
}

#[test]
fn generated_custom_callback_is_per_instance_and_fails_closed() {
    let desc = descriptor::<AConditionProbe>();
    let callback = desc.get_custom_replication_state.unwrap();
    // SAFETY: IDs below identify only these test instances, on this thread.
    let mask = |id| unsafe { callback(id) };
    let set = |id, bits| {
        instance::with::<AConditionProbe, _>(id, |probe| {
            assert_eq!(probe.base.id(), id);
            probe.bits = bits;
        })
        .unwrap()
    };
    assert_eq!(mask(0), 0);
    assert_eq!(mask(103), 0);
    // SAFETY: These paired lifecycle callbacks use live static descriptors.
    unsafe {
        desc.create_instance.unwrap()(101);
        desc.create_instance.unwrap()(102);
    }
    set(101, 1);
    set(102, 2);
    assert_eq!((mask(101), mask(102)), (1, 2));
    set(101, 0);
    assert_eq!((mask(102), mask(101)), (2, 0));
    instance::with::<AConditionProbe, _>(102, |_| assert_eq!(mask(102), 0)).unwrap();
    set(101, u32::MAX);
    assert_eq!(mask(101), 0);
    assert_eq!(mask(102), 2);
    // SAFETY: The IDs match the instances created above, once each.
    unsafe {
        desc.destroy_instance.unwrap()(101);
        desc.destroy_instance.unwrap()(102);
    }
    assert_eq!((mask(101), mask(102)), (0, 0));
    assert!(descriptor::<APlainProbe>().get_custom_replication_state.is_none());
}

#[test]
fn failed_sync_suppresses_the_query_and_never_writes_back() {
    use core::cell::Cell;
    #[derive(Default)]
    struct FailedRead {
        queried: Cell<bool>,
        written: Cell<bool>,
    }
    impl ScriptClass for FailedRead {
        const NAME: &'static str = "UFailedRead";
        fn try_sync_from_host(&mut self, _: u64) -> bool {
            false
        }
        fn sync_to_host(&self, _: u64) {
            self.written.set(true);
        }
    }
    instance::insert(204, FailedRead::default());
    let mask = custom_replication_mask::<FailedRead>(204, |probe| {
        probe.queried.set(true);
        u32::MAX
    });
    let effects = instance::with::<FailedRead, _>(204, |p| (p.queried.get(), p.written.get()));
    instance::remove(204);
    assert_eq!(mask, 0);
    assert_eq!(effects, Some((false, false)));
}

#[test]
fn successful_query_reads_the_instance_without_writing_back() {
    use core::cell::Cell;
    #[derive(Default)]
    struct ReadOnly {
        written: Cell<bool>,
    }
    impl ScriptClass for ReadOnly {
        const NAME: &'static str = "UReadOnlyQuery";
        fn sync_to_host(&self, _: u64) {
            self.written.set(true);
        }
    }
    instance::insert(206, ReadOnly::default());
    let mask = custom_replication_mask::<ReadOnly>(206, |_| 3);
    let written = instance::with::<ReadOnly, _>(206, |probe| probe.written.get());
    instance::remove(206);
    assert_eq!(mask, 3);
    assert_eq!(written, Some(false));
}

#[test]
fn generated_server_validation_rejects_bad_values_without_entering_the_receiver() {
    use core::ptr;
    let validate = rureal::core::registry::functions_for(APlainProbe::NAME)
        .into_iter()
        .find_map(|shard| shard.descriptor.validate)
        .expect("the companion is bound to the RPC");
    let check = |mut amount: i32| {
        let offset = 0;
        let context = rureal::sys::RsScriptCallContext {
            params: ptr::from_mut(&mut amount).cast(),
            param_offsets: ptr::from_ref(&offset),
            return_address: ptr::null_mut(),
            reserved: 0,
            function: ptr::null(),
        };
        // SAFETY: This RPC has one initialized i32 input at offset zero and no output.
        unsafe { validate(305, &context) }
    };
    instance::insert(305, APlainProbe::default());
    assert_eq!(check(5), 0);
    assert_ne!(check(-1), 0);
    assert_eq!(instance::with::<APlainProbe, _>(305, |actor| actor.implementations), Some(0));
    instance::remove(305);
    assert_ne!(check(5), 0);
}

#[test]
fn empty_and_mixed_input_wrappers_never_send_without_a_target() {
    let target = UObj::<APlainProbe>::from_id(0);
    assert!(!APlainProbe::rpc_ping(&target));
    assert!(!APlainProbe::rpc_inputs(
        &target,
        true,
        &u64::MAX,
        FName::new("value"),
        &RsArray::from(vec![i64::MIN]),
        UObj::from_id(0),
    ));
}

#[uclass]
#[derive(Default)]
struct ARpcProbe {
    client_inputs: i32,
    multicast_inputs: i32,
    last_code: i32,
    last_label: String,
}

#[ufunction]
impl ARpcProbe {
    fn send_client(target: UObj, code: i32, label: &str) -> bool {
        Self::rpc_client_ping(&UObj::<Self>::from_id(target.id()), code, label)
    }

    fn send_multicast(target: UObj) -> bool {
        Self::rpc_multicast_ping(&UObj::<Self>::from_id(target.id()))
    }

    #[ufunction(client, name = "ReceiveClient")]
    fn client_ping(&mut self, code: i32, label: &str) {
        self.client_inputs += 1;
        self.last_code = code;
        self.last_label = label.to_owned();
    }

    #[ufunction(multicast, name = "ReceiveAll")]
    fn multicast_ping(&mut self) {
        self.multicast_inputs += 1;
    }
}

fn functions<T: ScriptClass>() -> Vec<&'static rureal::sys::RsScriptFunctionDescriptor> {
    rureal::core::registry::functions_for(T::NAME)
        .into_iter()
        .map(|shard| shard.descriptor)
        .collect()
}

#[test]
fn client_and_multicast_wrappers_are_typed_and_fail_closed() {
    let _: fn(&UObj<ARpcProbe>, i32, &str) -> bool = ARpcProbe::rpc_client_ping;
    let _: fn(&UObj<ARpcProbe>) -> bool = ARpcProbe::rpc_multicast_ping;

    let target = UObj::<ARpcProbe>::from_id(411);
    assert_eq!(target.id(), 411);
    instance::insert(target.id(), ARpcProbe::default());
    assert!(!ARpcProbe::rpc_client_ping(&target, 7, "label"));
    assert!(!ARpcProbe::rpc_multicast_ping(&target));
    assert!(!ARpcProbe::rpc_client_ping(&UObj::from_id(0), 7, "label"));
    assert!(!ARpcProbe::rpc_multicast_ping(&UObj::from_id(0)));
    let counts = instance::with::<ARpcProbe, _>(target.id(), |probe| {
        (probe.client_inputs, probe.multicast_inputs, probe.last_code, probe.last_label.clone())
    });
    instance::remove(target.id());
    // A rejected send never degrades into the local receiver body.
    assert_eq!(counts, Some((0, 0, 0, String::new())));
}

#[test]
fn rpc_descriptors_keep_their_direction_and_are_not_events() {
    use rureal::sys::{
        SCRIPT_FUNCTION_CALLABLE, SCRIPT_FUNCTION_CLIENT, SCRIPT_FUNCTION_EVENT,
        SCRIPT_FUNCTION_NET_MULTICAST, SCRIPT_PARAM_CONST, SCRIPT_PARAM_OUT,
        SCRIPT_PARAM_REFERENCE, SCRIPT_PARAM_RETURN,
    };

    let shards = functions::<ARpcProbe>();
    assert_eq!(shards.len(), 4, "wrappers are not reflected as extra functions");
    for (name, mode, count, const_label) in [
        ("ReceiveClient", SCRIPT_FUNCTION_CLIENT, 2, true),
        ("ReceiveAll", SCRIPT_FUNCTION_NET_MULTICAST, 0, false),
    ] {
        let descriptor = shards
            .iter()
            .copied()
            .find(|descriptor| {
                // SAFETY: The generated descriptor owns a static NUL-terminated name.
                unsafe { CStr::from_ptr(descriptor.name) }.to_bytes() == name.as_bytes()
            })
            .unwrap();
        assert_eq!(
            descriptor.flags & (SCRIPT_FUNCTION_CLIENT | SCRIPT_FUNCTION_NET_MULTICAST),
            mode
        );
        assert_ne!(descriptor.flags & SCRIPT_FUNCTION_CALLABLE, 0);
        assert_eq!(descriptor.flags & SCRIPT_FUNCTION_EVENT, 0);
        assert!(descriptor.invoke.is_some());
        assert!(descriptor.validate.is_none());
        assert_eq!(descriptor.param_count, count);
        // SAFETY: The declared count covers the static parameter table.
        let params = unsafe { core::slice::from_raw_parts(descriptor.params, count as usize) };
        for param in params {
            assert_eq!(
                param.flags & (SCRIPT_PARAM_OUT | SCRIPT_PARAM_RETURN | SCRIPT_PARAM_REFERENCE),
                0
            );
        }
        if const_label {
            assert_eq!(params[1].flags, SCRIPT_PARAM_CONST);
        }
    }
    for shard in shards {
        // SAFETY: The descriptor owns a static NUL-terminated name.
        let name = unsafe { CStr::from_ptr(shard.name) }.to_bytes();
        assert!(!name.starts_with(b"rpc_"));
    }
}

#[test]
fn declared_rpc_rejects_non_input_directions_before_lookup() {
    use rureal::sys::{PARAM_DIRECTION_IN, PARAM_DIRECTION_INOUT, PARAM_DIRECTION_OUT};

    let target = UObj::<ARpcProbe>::from_id(412);
    let mut encoded = false;
    for direction in [PARAM_DIRECTION_OUT, PARAM_DIRECTION_INOUT] {
        let dispatched = rureal::core::script::invoke_declared_rpc::<ARpcProbe>(
            &target,
            "ReceiveClient",
            &["Code"],
            &[direction],
            &[],
            |_, _| {
                encoded = true;
                true
            },
        );
        assert!(!dispatched);
    }
    assert!(!encoded, "a rejected direction must not reach the encoder");

    // An input direction still needs a host; the missing host must fail closed.
    let dispatched = rureal::core::script::invoke_declared_rpc::<ARpcProbe>(
        &target,
        "ReceiveClient",
        &["Code"],
        &[PARAM_DIRECTION_IN],
        &[],
        |_, _| {
            encoded = true;
            true
        },
    );
    assert!(!dispatched);
    assert!(!encoded);
}

/// The sender is generated beside the script type: an associated function that takes a
/// typed target and returns the host dispatch result. The receiver stays a separate
/// implementation, so calling it directly can never send.
#[test]
fn declared_rpc_senders_are_generated_typed_associated_functions() {
    type RpcInputsSender = fn(&UObj<APlainProbe>, bool, &u64, FName, &RsArray<i64>, UObj) -> bool;
    let _: fn(&UObj<APlainProbe>) -> bool = APlainProbe::rpc_ping;
    let _: fn(&UObj<APlainProbe>, i32) -> bool = APlainProbe::rpc_validated;
    let _: RpcInputsSender = APlainProbe::rpc_inputs;

    let mut local = APlainProbe::default();
    local.validated(4);
    assert_eq!(local.implementations, 4, "direct calls must only run the Rust body");
}
