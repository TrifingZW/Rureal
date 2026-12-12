// Shared by Bind_URurealFastPath.cpp and rureal-core/build.rs. No include guard.
// V2 replaces the unchecked pointer keys. Both routes take a serial-bearing object ID,
// expected reflection generation and three distinct, writable, call-scoped doubles.
// 1 = committed, 0 = direct route inapplicable BEFORE dispatch, -1 = terminal failure.
// Never retry a failed call or use the pointer keys as a compatibility fallback.
RUREAL_KEYED_BINDING(Bind_URurealFastPath, GetActorLocation, "Bind_URurealFastPath_GetActorLocation_v2_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)
RUREAL_KEYED_BINDING(Bind_URurealFastPath, GetActorRotation, "Bind_URurealFastPath_GetActorRotation_v2_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)
RUREAL_KEYED_BINDING(Bind_URurealFastPath, GetActorScale3D, "Bind_URurealFastPath_GetActorScale3D_v2_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)
RUREAL_KEYED_BINDING(Bind_URurealFastPath, GetVelocity, "Bind_URurealFastPath_GetVelocity_v2_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)

// Independent optional bindings: forcing reflection must not even resolve a direct key.
RUREAL_KEYED_BINDING(Bind_URurealFastPath, ReflectActorLocation, "Bind_URurealFastPath_ReflectActorLocation_v1_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)
RUREAL_KEYED_BINDING(Bind_URurealFastPath, ReflectActorRotation, "Bind_URurealFastPath_ReflectActorRotation_v1_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)
RUREAL_KEYED_BINDING(Bind_URurealFastPath, ReflectActorScale3D, "Bind_URurealFastPath_ReflectActorScale3D_v1_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)
RUREAL_KEYED_BINDING(Bind_URurealFastPath, ReflectVelocity, "Bind_URurealFastPath_ReflectVelocity_v1_i32_u64_u64_f64out_f64out_f64out_c64", I32, U64, U64, F64Out, F64Out, F64Out)

// Address comparison only, for existing ObjectPtr callers. Zero means no live match.
RUREAL_KEYED_BINDING(Bind_URurealFastPath, ActorIdForAddress, "Bind_URurealFastPath_ActorIdForAddress_v1_u64_constptr_u64_c64", U64, ConstPtr, U64)
