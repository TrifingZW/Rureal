// Shared by Bind_RsInstanceTable.cpp and rureal-core/build.rs. No include guard.
// Rows: binder, function, published wire key, published argument bytes, return type, parameter types.
RUREAL_PUBLISHED_BINDING(Bind_RsInstanceTable, RegisterDeletionCallback, "Bind_RsInstanceTable_RegisterDeletionCallback_v1_ptr", 8, Void, Ptr)
RUREAL_PUBLISHED_BINDING(Bind_RsInstanceTable, UnregisterDeletionCallback, "Bind_RsInstanceTable_UnregisterDeletionCallback_v1_ptr", 8, Void, Ptr)
RUREAL_PUBLISHED_BINDING(Bind_RsInstanceTable, Attach, "Bind_RsInstanceTable_Attach_v1_u64_ptr", 16, Bool, U64, Ptr)
RUREAL_PUBLISHED_BINDING(Bind_RsInstanceTable, Detach, "Bind_RsInstanceTable_Detach_v1_u64", 8, Ptr, U64)
RUREAL_PUBLISHED_BINDING(Bind_RsInstanceTable, Find, "Bind_RsInstanceTable_Find_v1_u64", 8, Ptr, U64)
