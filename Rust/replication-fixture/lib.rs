//! The module only registers the probe. The network driver must opt in separately.

#[path = "../crates/rureal/tests/replication_network.rs"]
mod replication_network;

#[rureal::entry]
fn on_load(_context: &mut rureal::core::InitContext) {}
