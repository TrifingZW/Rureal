//! Shared by the integration test and the opt-in replication-fixture cdylib.
//! Native code calls the two static drivers, *not* the network implementations.

use rureal::{UObj, uclass, ufunction};

#[uclass(
    name = "ARsReplicationFixture",
    base = "/Script/Rureal.RsReplicationActor",
    custom_replication
)]
#[derive(Default)]
struct NetworkProbe {
    #[uproperty(replicated, lifetime = "InitialOnly")]
    fixture_run: String,
    #[uproperty(replicated)]
    probe_id: i32,
    #[uproperty(replicated, lifetime = "Custom", rep_notify = "CountFirst")]
    first_value: i32,
    // This interleaved ordinary field does not consume a mask bit.
    #[uproperty(replicated)]
    round_number: i32,
    #[uproperty(replicated, lifetime_condition = "COND_Custom", rep_notify = "CountSecond")]
    second_value: i32,
    #[uproperty(replicated, lifetime = "OwnerOnly")]
    owner_value: i32,
    #[uproperty(replicated, lifetime = "OwnerOnly")]
    confirmed_ticket: i32,
    #[uproperty]
    active_bits: i32,
    #[uproperty]
    first_notifies: i32,
    #[uproperty]
    second_notifies: i32,
    #[uproperty]
    client_count: i32,
    #[uproperty]
    client_payload: i32,
    #[uproperty]
    multicast_count: i32,
    #[uproperty]
    multicast_payload: i32,
    #[uproperty]
    receipt_count: i32,
    #[uproperty]
    receipt_payload: i32,
    #[uproperty]
    receipt_detail: String,
}

impl NetworkProbe {
    /// Only the server mutates this unreplicated property, independently on each actor.
    fn custom_replication_state(&self) -> u32 {
        self.active_bits as u32 & 3
    }
}

#[ufunction]
impl NetworkProbe {
    fn count_first(&mut self) {
        self.first_notifies += 1;
    }

    fn count_second(&mut self) {
        self.second_notifies += 1;
    }

    /// A static driver avoids holding an instance borrow across a local multicast.
    fn send_round(target: UObj, code: i32) -> bool {
        let target = UObj::<Self>::from_id(target.id());
        // A failed late string write must discard the earlier scalar and never dispatch.
        !Self::rpc_owner_message(&target, code, "rejected\0label")
            && Self::rpc_owner_message(&target, code, "owner-only")
            && Self::rpc_everyone(&target, code)
    }

    fn send_receipt(target: UObj, code: i32, detail: &str) -> bool {
        Self::rpc_receipt(&UObj::from_id(target.id()), code, detail)
    }
}

#[ufunction(reliable)]
impl NetworkProbe {
    #[ufunction(client, name = "ReceiveOwner")]
    fn owner_message(&mut self, round_code: i32, label: &str) {
        self.client_count += 1;
        self.client_payload = if label == "owner-only" {
            round_code
        } else {
            -1
        };
    }

    #[ufunction(multicast)]
    fn everyone(&mut self, round_code: i32) {
        self.multicast_count += 1;
        self.multicast_payload = round_code;
    }

    #[ufunction(server, with_validation)]
    fn receipt(&mut self, code: i32, detail: &str) {
        self.receipt_count += 1;
        self.receipt_payload = code;
        self.receipt_detail = detail.to_owned();
    }

    /// Odd tickets confirm both actors' property snapshots, even tickets confirm
    /// the owner-only Client RPC and both multicast deliveries for the same round.
    fn validate_receipt(&self, code: i32, detail: &str) -> bool {
        // No subsequent RPC can overwrite the receipt before the server consumes
        // both peers. Only single-line endpoint records may enter the evidence log.
        if !(0..6).contains(&self.receipt_count)
            || self.receipt_count != self.confirmed_ticket
            || self.fixture_run.len() != 32
            || detail.len() > 1024
            || !detail.bytes().all(|b| (32..=126).contains(&b))
        {
            return false;
        }
        let next = self.receipt_count + 1;
        let mut fields = detail.split_ascii_whitespace();
        (1..=2).contains(&self.probe_id)
            && self.round_number == (next + 1) / 2
            && code == self.probe_id * 100 + next
            && fields.next().and_then(|v| v.strip_prefix("run=")) == Some(self.fixture_run.as_str())
            && fields
                .next()
                .and_then(|v| v.strip_prefix("pid="))
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|id| id != 0)
            && fields.next() == Some("role=Client")
            && fields.next().is_some_and(|v| v.starts_with("actor=") && v.len() > 6)
            && fields
                .next()
                .and_then(|v| v.strip_prefix("id="))
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|id| id != 0)
            && fields
                .next()
                .and_then(|v| v.strip_prefix("phase="))
                .and_then(|v| v.parse::<i32>().ok())
                == Some(next - 1)
            && fields.next() == Some("passed=1")
            && fields.last().is_some_and(|v| v.starts_with("delta="))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::CStr;
    use rureal::core::script::ScriptClass;
    use rureal::sys::*;

    #[test]
    fn wrappers_have_typed_targets_but_are_not_reflected_again() {
        let _: fn(&UObj<NetworkProbe>, i32, &str) -> bool = NetworkProbe::rpc_owner_message;
        let _: fn(&UObj<NetworkProbe>, i32) -> bool = NetworkProbe::rpc_everyone;
        let _: fn(&UObj<NetworkProbe>, i32, &str) -> bool = NetworkProbe::rpc_receipt;
        assert_eq!(NetworkProbe::CLASS_PATH, "/Script/RurealGenerated.ARsReplicationFixture_C");
        let shards = rureal::core::registry::functions_for(NetworkProbe::NAME);
        assert_eq!(shards.len(), 7);
        for (name, mode, count) in [
            ("ReceiveOwner", SCRIPT_FUNCTION_CLIENT, 2),
            ("Everyone", SCRIPT_FUNCTION_NET_MULTICAST, 1),
            ("Receipt", SCRIPT_FUNCTION_SERVER, 2),
        ] {
            let descriptor = shards
                .iter()
                .map(|s| s.descriptor)
                .find(|desc| {
                    // SAFETY: The generated descriptor owns a static NUL-terminated name.
                    unsafe { CStr::from_ptr(desc.name) }.to_bytes() == name.as_bytes()
                })
                .unwrap();
            let validated = mode == SCRIPT_FUNCTION_SERVER;
            let validation = if validated {
                SCRIPT_FUNCTION_WITH_VALIDATION
            } else {
                0
            };
            assert_eq!(
                descriptor.flags,
                SCRIPT_FUNCTION_CALLABLE | SCRIPT_FUNCTION_RELIABLE | mode | validation
            );
            // RPCs keep their native receiver entry but are never lowered to events.
            assert_eq!(descriptor.flags & SCRIPT_FUNCTION_EVENT, 0);
            assert!(descriptor.invoke.is_some());
            assert_eq!(descriptor.validate.is_some(), validated);
            assert_eq!(descriptor.param_count, count);
            // SAFETY: The descriptor count covers the static parameter array.
            let params = unsafe { core::slice::from_raw_parts(descriptor.params, count as usize) };
            assert!(params.iter().all(|param| {
                param.flags & (SCRIPT_PARAM_OUT | SCRIPT_PARAM_RETURN | SCRIPT_PARAM_REFERENCE) == 0
            }));
            assert_eq!(params[0].flags, 0);
            if count == 2 {
                assert_eq!(params[1].flags, SCRIPT_PARAM_CONST);
                assert_eq!(params[1].kind, SCRIPT_TYPE_STRING);
            }
        }
        // Generated `rpc_*` call-site helpers are Rust-only and never reflected again.
        for shard in shards {
            // SAFETY: The descriptor owns a static NUL-terminated name.
            let name = unsafe { CStr::from_ptr(shard.descriptor.name) }.to_bytes();
            assert!(!name.starts_with(b"rpc_"));
        }
    }

    #[test]
    fn custom_replication_descriptor_is_instance_scoped_and_intentional() {
        let class = rureal::core::registry::collect_classes()
            .into_iter()
            .map(|class| class.descriptor)
            .find(|descriptor| {
                // SAFETY: The generated descriptor owns a static NUL-terminated name.
                unsafe { CStr::from_ptr(descriptor.class_name) }.to_bytes()
                    == NetworkProbe::NAME.as_bytes()
            })
            .expect("the network probe is registered");
        assert!(class.get_custom_replication_state.is_some());
        assert_eq!(
            class.feature_flags & SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE,
            SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE
        );
        assert!(class.create_instance.is_some());
        assert!(class.destroy_instance.is_some());
    }

    #[test]
    fn missing_host_does_not_fall_back_to_the_implementation() {
        let target = UObj::<NetworkProbe>::from_id(312);
        rureal::instance::insert(target.id(), NetworkProbe::default());
        assert!(!NetworkProbe::rpc_owner_message(&target, 101, "owner-only"));
        assert!(!NetworkProbe::rpc_everyone(&target, 101));
        assert!(!NetworkProbe::rpc_receipt(&target, 101, "unbound"));
        assert!(!NetworkProbe::rpc_everyone(&UObj::from_id(0), 0));
        let counts = rureal::instance::with::<NetworkProbe, _>(target.id(), |actor| {
            (actor.client_count, actor.multicast_count, actor.receipt_count)
        });
        rureal::instance::remove(target.id());
        assert_eq!(counts, Some((0, 0, 0)));
    }

    #[test]
    fn validation_rejects_wrong_actor_duplicate_and_out_of_round_receipts() {
        let run = "0123456789abcdef0123456789abcdef";
        let mut actor = NetworkProbe {
            fixture_run: run.into(),
            probe_id: 1,
            round_number: 1,
            ..Default::default()
        };
        let detail = |phase: i32| {
            format!(
                "run={run} pid=89 role=Client actor=Probe id=123 phase={phase} passed=1 delta=1,1,1,0"
            )
        };
        assert!(!actor.validate_receipt(201, &detail(0)));
        assert!(!actor.validate_receipt(102, &detail(0)));
        assert!(!actor.validate_receipt(101, &detail(1)));
        assert!(!actor.validate_receipt(101, &detail(0).replace(run, "stale")));
        assert!(!actor.validate_receipt(101, &detail(0).replace("Client", "Server")));
        assert!(!actor.validate_receipt(101, &detail(0).replace("passed=1", "passed=0")));
        assert!(!actor.validate_receipt(101, &format!("{}\n", detail(0))));
        assert!(actor.validate_receipt(101, &detail(0)));
        actor.receipt_count = 1;
        assert!(!actor.validate_receipt(101, &detail(0)));
        assert!(!actor.validate_receipt(102, &detail(1)));
        actor.confirmed_ticket = 1;
        assert!(actor.validate_receipt(102, &detail(1)));
        actor.receipt_count = 2;
        actor.confirmed_ticket = 2;
        assert!(!actor.validate_receipt(103, &detail(2)));
    }
}
