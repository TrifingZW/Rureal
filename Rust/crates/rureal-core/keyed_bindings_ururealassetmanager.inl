// Shared by Bind_URurealExtensions.cpp and rureal-core/build.rs. No include guard.
RUREAL_KEYED_BINDING(Bind_URurealAssetManager, GetAssetManager, "Bind_URurealAssetManager_GetAssetManager_v1_object_c64", Object)
RUREAL_KEYED_BINDING(Bind_URurealAssetManager, GetPrimaryAssetIdList, "Bind_URurealAssetManager_GetPrimaryAssetIdList_v1_i32_utf8_utf8out_i32_c64", I32, Utf8, Utf8Out, I32)
RUREAL_KEYED_BINDING(Bind_URurealAssetManager, GetPrimaryAssetPath, "Bind_URurealAssetManager_GetPrimaryAssetPath_v1_i32_utf8_utf8_utf8out_i32_c64", I32, Utf8, Utf8, Utf8Out, I32)
RUREAL_KEYED_BINDING(Bind_URurealAssetManager, DoesPrimaryAssetExist, "Bind_URurealAssetManager_DoesPrimaryAssetExist_v1_bool_utf8_utf8_c64", Bool, Utf8, Utf8)
