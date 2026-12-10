// Shared by Bind_UReflection.cpp and rureal-core/build.rs. No include guard.
// Rows: binder, function, published wire key, published argument bytes, return type, parameter types.
RUREAL_PUBLISHED_BINDING(Bind_UReflection, InvokeEvent, "Bind_UReflection_InvokeEvent_v1_ptr_ptr_u8ptr_u8ptr", 32, Bool, Object, Function, Bytes, Bytes)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, InvokeRpc, "Bind_UReflection_InvokeRpc_v1_ptr_ptr_u8ptr_u8ptr", 32, Bool, Object, Function, Bytes, Bytes)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, GetParamFlags, "Bind_UReflection_GetParamFlags_v1_ptr_utf8", 16, U32, Function, Utf8)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, GetReturnOffset, "Bind_UReflection_GetReturnOffset_v1_ptr", 8, I32, Function)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, ValidateFrameObject, "Bind_UReflection_ValidateFrameObject_v1_u64_ptr_i32_u32_utf8_u64", 40, Bool, U64, Bytes, I32, U32, Utf8, U64)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, ReadFrameBool, "Bind_UReflection_ReadFrameBool_v1_u64_ptr_i32_u32ptr", 28, Bool, U64, Bytes, I32, U32Out)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, WriteFrameBool, "Bind_UReflection_WriteFrameBool_v1_u64_ptr_i32_u32", 24, Bool, U64, Bytes, I32, U32)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, ReadFrameInterface, "Bind_UReflection_ReadFrameInterface_v1_u64_ptr_i32_u64ptr", 28, Bool, U64, Bytes, I32, U64Out)
RUREAL_PUBLISHED_BINDING(Bind_UReflection, WriteFrameInterface, "Bind_UReflection_WriteFrameInterface_v1_u64_ptr_i32_u64_utf8", 36, Bool, U64, Bytes, I32, U64, Utf8)
