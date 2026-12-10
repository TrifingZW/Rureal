// Shared script callback typedefs. No include guard.
// Expanded by RsInterop.h and rureal-sys/build.rs so the Rust alias and the
// native alias cannot disagree on return type, parameter types, order, or
// calling convention. The descriptor wire token is `fn_<RustAlias>`.
// Every callback address is callable for the module's lifetime, is owned by
// the module, must not be freed by the host, and must not unwind across the
// boundary. Nullability is decided per descriptor field, not by the type.
//
//   RUREAL_SCRIPT_CALLBACK(Rust alias, native alias, convention,
//                          return wire type, (typed arguments), doc)
//
// Argument wire types: uint64, HostAbi::ScriptCallContext.
// Return wire types: void, int32, uint32.
RUREAL_SCRIPT_CALLBACK(ScriptInstanceFn, FScriptInstanceFn, C, void, (uint64 ObjectId), "Creates or destroys the Rust side of an object.")
RUREAL_SCRIPT_CALLBACK(ScriptInvokeFn, FScriptInvokeFn, C, int32, (uint64 ObjectId, HostAbi::ScriptCallContext Context), "Calls one script function for an object.")
RUREAL_SCRIPT_CALLBACK(ScriptValidateFn, FScriptValidateFn, C, int32, (uint64 ObjectId, HostAbi::ScriptCallContext Context), "Validates an RPC call before dispatch.")
RUREAL_SCRIPT_CALLBACK(ScriptCustomReplicationFn, FScriptCustomReplicationFn, C, uint32, (uint64 ObjectId), "Returns a custom replication bitmask.")
