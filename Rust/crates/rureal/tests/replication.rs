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
    let target = UObj::<APlainProbe>::default();
    assert!(!APlainProbe::rpc_ping(&target));
    assert!(!APlainProbe::rpc_inputs(
        &target,
        true,
        &u64::MAX,
        FName::new("value"),
        &RsArray::from(vec![i64::MIN]),
        UObj::default(),
    ));
}
