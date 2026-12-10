// Shared by Bind_RurealHost.cpp and rureal-core/build.rs. No include guard.
// Rows: binder, function, published wire key, published argument bytes, return type, parameter types.
RUREAL_PUBLISHED_BINDING(Bind_RurealHost, GetCapabilities, "Bind_RurealHost_GetCapabilities_v1", 0, U64)
RUREAL_PUBLISHED_BINDING(Bind_RurealHost, ReportErrorV2, "Bind_RurealHost_ReportErrorV2_v1_utf8_i32_i32_utf8_utf8", 32, Void, Utf8, I32, I32, Utf8, Utf8)
