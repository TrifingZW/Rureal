// Rust module DLL exports, expanded by RsHostAbi.h and rureal-sys/build.rs.
// EXPORT(native field, native alias, Rust alias, symbol, convention, safety,
//        return type, (typed arguments), loader phase, loader presence)
// #[entry] emits every row; presence describes what the host accepts from an ABI 6 DLL.
// No export may unwind across the boundary. The ABI probe is called before any other
// lookup; a mismatched version does not authorize any of the remaining calls.
RUREAL_MODULE_EXPORT(AbiVersion, FAbiVersionFn, AbiVersionFn, rureal_abi_version, C, Safe, int32, (), Probe, Required)
// HostTableIn is nullable. For a non-null value the prefix must be readable through
// entry; a matching, aligned prefix requires a complete table. See host_abi.inl
// for the table's borrowed data and callback contracts. Entry borrows the table.
RUREAL_MODULE_EXPORT(Entry, FEntryFn, EntryFn, rureal_entry, C, Unsafe, int32, (HostAbi::HostTableIn Host), BeforeEntry, Required)
// No shutdown hook is called when absent; no task token means token-specific rollback is skipped.
RUREAL_MODULE_EXPORT(Shutdown, FShutdownFn, ShutdownFn, rureal_shutdown, C, Safe, void, (), BeforeEntry, Optional)
RUREAL_MODULE_EXPORT(ModuleToken, FModuleTokenFn, ModuleTokenFn, rureal_module_token, C, Safe, uint64, (), BeforeEntry, Optional)
// Missing diagnostics/hooks retain the ABI 6 behavior: skip the self-test or active-call query.
// Exported once by the script entry macro from the generated bindings facade.
// The resolver looks it up after entry; the loader independently checks it before entry.
RUREAL_MODULE_EXPORT(Fingerprint, FGeneratedAbiFingerprintFn, FingerprintFn, rureal_generated_abi_fingerprint, C, Safe, HostAbi::EntryUtf8, (), AfterEntry, Optional)
RUREAL_MODULE_EXPORT(SelfTestPanic, FSelfTestPanicFn, SelfTestPanicFn, rureal_self_test_panic, C, Safe, int32, (), AfterEntry, Optional)
RUREAL_MODULE_EXPORT(SelfTest, FSelfTestFn, SelfTestFn, rureal_self_test, C, Safe, int32, (uint32 Op, uint64 Arg), AfterEntry, Optional)
RUREAL_MODULE_EXPORT(ActiveCalls, FActiveCallsFn, ActiveCallsFn, rureal_active_calls, C, Safe, uint32, (), AfterEntry, Optional)
