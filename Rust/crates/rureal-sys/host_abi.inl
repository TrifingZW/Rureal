// Host ABI schema, expanded by RsHostAbi.h and rureal-sys/build.rs.
// VERSION(version, prefix bytes, payload pointer slots)
// HEADER(native field, Rust field, wire type, native default, byte offset)
// TEXT(native field, Rust field, wire type, pointer slot)
// CALLBACK(native field, Rust field, native alias, Rust alias, convention,
//          return type, (typed arguments), startup presence, pointer slot)
// Slots count from the end of the prefix; fields must stay in wire order.
RUREAL_HOST_VERSION(6, 8, 5)
RUREAL_HOST_HEADER(AbiVersion, abi_version, int32, Rureal::Interop::AbiVersion, 0)
RUREAL_HOST_HEADER(Size, size, int32, 0, 4)
// Nullable, immutable NUL-terminated UTF-8. Current entry copies these strings;
// native hosts still keep them for older ABI6 modules that retain the pointers.
RUREAL_HOST_TEXT(EngineVersion, engine_version, EntryUtf8, 0)
RUREAL_HOST_TEXT(ProjectDir, project_dir, EntryUtf8, 1)
// Callback addresses remain callable for the module's use and must not unwind across
// the boundary. CallUtf8 arguments, if non-null, are call-borrowed NUL-terminated UTF-8.
// BoundAddress is null on lookup failure, otherwise a borrowed callable address.
RUREAL_HOST_CALLBACK(Log, log, FLogFn, LogFn, C, void, (HostAbi::CallUtf8 CrateName, HostAbi::CallUtf8 Message, uint8 Level), Optional, 2)
RUREAL_HOST_CALLBACK(ReportError, report_error, FErrorFn, ErrorFn, C, void, (HostAbi::CallUtf8 CrateName, HostAbi::CallUtf8 Message, int32 Code), Optional, 3)
RUREAL_HOST_CALLBACK(GetBoundFunction, get_bound_function, FGetBoundFunctionFn, GetBoundFunctionFn, C, HostAbi::BoundAddress, (HostAbi::CallUtf8 BinderName, HostAbi::CallUtf8 FunctionName, int32 ParameterSize), Required, 4)
