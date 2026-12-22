//! 真实宿主指纹门禁夹具：导出格式正确但内容不匹配的 sha256 ABI 指纹。
//!
//! 仅导出最小 ABI 探测、不匹配指纹和入口存根；入口被调用时写出标记文件并输出标记文本，
//! 供真实宿主验证指纹不匹配拒绝发生在入口调用之前。

use std::ffi::{c_char, c_int, c_void};
use std::fs;
use std::path::PathBuf;

const MODULE_NAME: &str = "rureal_fingerprint_mismatch";
static MISMATCH_FINGERPRINT: &[u8] =
    b"sha256:0000000000000000000000000000000000000000000000000000000000000000\0";

#[unsafe(no_mangle)]
pub extern "C" fn rureal_abi_version() -> c_int {
    6
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_generated_abi_fingerprint() -> *const c_char {
    MISMATCH_FINGERPRINT.as_ptr().cast::<c_char>()
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_entry(_host: *const c_void) -> c_int {
    let directory = std::env::var_os("RUREAL_FINGERPRINT_MARKER_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("rureal-fingerprint-gate"));
    let _ = fs::create_dir_all(&directory);
    let _ = fs::write(
        directory.join(format!("{MODULE_NAME}.entry")),
        "rureal_entry invoked\n",
    );
    println!("RUREAL_FINGERPRINT_ENTRY:{MODULE_NAME}");
    0
}
