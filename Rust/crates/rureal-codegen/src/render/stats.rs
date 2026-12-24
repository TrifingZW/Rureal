//! 渲染统计与隔离布局的 ABI/版本常量。

use std::fmt::Write as _;

use crate::fingerprint::{CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION};
use crate::model::TypedThunkAdapter;
use rureal_ir::{IR_VERSION, SCHEMA_VERSION};

/// 渲染统计。
pub(crate) struct RenderStats {
    pub(crate) structs: usize,
    pub(crate) enums: usize,
    pub(crate) functions: usize,
    pub(crate) typed_thunk_adapters: Vec<TypedThunkAdapter>,
    pub(crate) rpc_exclusions: Vec<String>,
}

#[cfg(test)]
pub(crate) const TEST_ABI_FINGERPRINT: &str =
    "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// 隔离按类型文件布局（仅测试/验证入口）的 ABI 与版本常量。
pub(crate) fn render_abi_constants(output: &mut String, abi_fingerprint: &str, target_type: &str) {
    let _ = writeln!(
        output,
        "/// ABI fingerprint of the complete reflection input set that produced this module.\npub const RUREAL_ABI_FINGERPRINT: &str = {abi_fingerprint:?};"
    );
    let _ = writeln!(
        output,
        "/// UE target type consumed by this module.\npub const RUREAL_TARGET_TYPE: &str = {target_type:?};"
    );
    let _ = writeln!(
        output,
        "/// Version of rureal-codegen that produced this module.\npub const RUREAL_CODEGEN_VERSION: &str = {CODEGEN_VERSION:?};"
    );
    let _ = writeln!(
        output,
        "/// Reflection schema version consumed by this module.\npub const RUREAL_SCHEMA_VERSION: u64 = {SCHEMA_VERSION};"
    );
    let _ = writeln!(
        output,
        "/// Semantic IR version consumed by this module.\npub const RUREAL_IR_VERSION: u64 = {IR_VERSION};"
    );
    let _ = writeln!(
        output,
        "/// Host table ABI version included in the module fingerprint.\npub const RUREAL_HOST_ABI_VERSION: u32 = {HOST_ABI_VERSION};"
    );
    let _ = writeln!(
        output,
        "/// Reflection type descriptor ABI version included in the module fingerprint.\npub const RUREAL_DESCRIPTOR_ABI_VERSION: u32 = {DESCRIPTOR_ABI_VERSION};"
    );
    let _ = writeln!(
        output,
        "static RUREAL_ABI_FINGERPRINT_NUL: &[u8] = concat!({abi_fingerprint:?}, \"\\0\").as_bytes();\n\n/// 返回以 NUL 结尾的静态 ABI 指纹字符串指针。\n#[unsafe(no_mangle)]\npub extern \"C\" fn rureal_generated_abi_fingerprint() -> *const ::core::ffi::c_char {{\n    RUREAL_ABI_FINGERPRINT_NUL.as_ptr().cast::<::core::ffi::c_char>()\n}}\n"
    );
    output.push('\n');
}
