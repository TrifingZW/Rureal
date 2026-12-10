// Shared by Bind_URurealExtensions.cpp and rureal-core/build.rs. No include guard.
RUREAL_KEYED_BINDING(Bind_URurealInstancedStruct, GetSize, "Bind_URurealInstancedStruct_GetSize_v1_i32_u64_utf8_c64", I32, U64, Utf8)
RUREAL_KEYED_BINDING(Bind_URurealInstancedStruct, GetStructPath, "Bind_URurealInstancedStruct_GetStructPath_v1_i32_u64_utf8_utf8out_i32_c64", I32, U64, Utf8, Utf8Out, I32)
RUREAL_KEYED_BINDING(Bind_URurealInstancedStruct, ReadBytes, "Bind_URurealInstancedStruct_ReadBytes_v1_i32_u64_utf8_bytes_i32_c64", I32, U64, Utf8, Bytes, I32)
RUREAL_KEYED_BINDING(Bind_URurealInstancedStruct, WriteBytes, "Bind_URurealInstancedStruct_WriteBytes_v1_bool_u64_utf8_utf8_constbytes_i32_c64", Bool, U64, Utf8, Utf8, ConstBytes, I32)
RUREAL_KEYED_BINDING(Bind_URurealInstancedStruct, Reset, "Bind_URurealInstancedStruct_Reset_v1_bool_u64_utf8_c64", Bool, U64, Utf8)
