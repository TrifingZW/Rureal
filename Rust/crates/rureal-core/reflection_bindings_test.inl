// Shared by Bind_RurealTest.cpp and rureal-core/build.rs. No include guard.
// Rows: binder, function, published wire key, published argument bytes, return type, parameter types.
RUREAL_PUBLISHED_BINDING(Bind_RurealTest, DestroyObject, "Bind_RurealTest_DestroyObject_v1_u64", 8, Bool, U64)
RUREAL_PUBLISHED_BINDING(Bind_RurealTest, RoundTripFName, "Bind_RurealTest_RoundTripFName_v1_utf8_utf8ptr_i32", 20, I32, Utf8, Utf8Out, I32)
RUREAL_PUBLISHED_BINDING(Bind_RurealTest, RoundTripString, "Bind_RurealTest_RoundTripString_v1_utf8_utf8ptr_i32", 20, I32, Utf8, Utf8Out, I32)
