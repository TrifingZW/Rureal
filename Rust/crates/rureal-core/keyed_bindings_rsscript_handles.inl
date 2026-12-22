// Shared by Bind_RsScript_Handles.cpp and rureal-core/build.rs. No include guard.
RUREAL_KEYED_BINDING(Bind_RsScript, GetHandleRegistryEpoch, "Bind_RsScript_GetHandleRegistryEpoch_v1_u64_c64", U64)
RUREAL_KEYED_BINDING(Bind_RsScript, ResolveTypeHandle, "Bind_RsScript_ResolveTypeHandle_v1_bool_utf8_i32_u32out_u64out_i32out_i32out_c64", Bool, Utf8, I32, U32Out, U64Out, I32Out, I32Out)
RUREAL_KEYED_BINDING(Bind_RsScript, ResolveMemberHandle, "Bind_RsScript_ResolveMemberHandle_v1_bool_u32_u64_utf8_i32_u32out_u64out_i32out_c64", Bool, U32, U64, Utf8, I32, U32Out, U64Out, I32Out)
RUREAL_KEYED_BINDING(Bind_RsScript, ValidateTypeHandle, "Bind_RsScript_ValidateTypeHandle_v1_i32_u32_u64_c64", I32, U32, U64)
RUREAL_KEYED_BINDING(Bind_RsScript, ValidateMemberHandle, "Bind_RsScript_ValidateMemberHandle_v1_i32_u32_u32_u64_c64", I32, U32, U32, U64)
