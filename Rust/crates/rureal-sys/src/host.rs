//! 宿主表、结果码与日志回调。

use core::{
    ffi::{c_char, c_void},
    mem::size_of,
    ptr,
};

include!(concat!(env!("OUT_DIR"), "/host_abi.rs"));
include!(concat!(env!("OUT_DIR"), "/module_exports.rs"));

// 宿主通过 `Bind_RurealHost.GetCapabilities` 暴露的可选能力。
include!(concat!(env!("OUT_DIR"), "/capabilities.rs"));

/// 结构化错误类别；与宿主日志分类保持一致。
pub const ERROR_CATEGORY_RUNTIME: i32 = 1;
pub const ERROR_CATEGORY_ABI: i32 = 2;
pub const ERROR_CATEGORY_REGISTRATION: i32 = 3;
pub const ERROR_CATEGORY_CALL: i32 = 4;
pub const ERROR_CATEGORY_TASK: i32 = 5;
pub const ERROR_CATEGORY_MODULE: i32 = 6;
pub const ERROR_CATEGORY_PANIC: i32 = 7;

/// 引擎调用布局被宿主拒绝。
pub const ERROR_CODE_LAYOUT_REJECTED: i32 = 100;
/// 引擎调用帧槽位被宿主拒绝。
pub const ERROR_CODE_FRAME_SLOT_REJECTED: i32 = 101;

/// 调用成功时导出函数返回该值。
pub const RESULT_OK: i32 = 0;
/// 缺少必需的指针或取值。
pub const RESULT_INVALID_ARGUMENT: i32 = -1;
/// 宿主与库在 ABI 版本或表大小上不一致。
pub const RESULT_ABI_MISMATCH: i32 = -2;
/// 入口被重复调用或违反了入口契约。
pub const RESULT_ENTRY_FAILED: i32 = -3;
/// 在外部边界处捕获到了 panic。
pub const RESULT_PANIC: i32 = -4;
/// 脚本类型注册失败。
pub const RESULT_REGISTRATION_FAILED: i32 = -5;

/// 传给 [`LogFn`] 的日志级别常量。
pub const LOG_TRACE: u8 = 0;
pub const LOG_DEBUG: u8 = 1;
pub const LOG_INFO: u8 = 2;
pub const LOG_WARNING: u8 = 3;
pub const LOG_ERROR: u8 = 4;

/// 通过 `rureal_self_test` 分派的自检操作。
pub const SELF_TEST_GC_ACQUIRE: u32 = 1;
pub const SELF_TEST_GC_RELEASE: u32 = 2;
pub const SELF_TEST_REENTRANCY: u32 = 3;
pub const SELF_TEST_STRINGS: u32 = 4;
pub const SELF_TEST_ENGINE: u32 = 5;

impl RsHostTable {
    /// Copy an entry-borrowed table after checking its fixed prefix and alignment.
    /// Callback presence is checked separately so entry can report a missing required callback.
    ///
    /// # Safety
    /// Null is accepted. Any non-null pointer must allow reading an initialized
    /// [`RsHostHeader`] (possibly unaligned). If the header matches and the address
    /// is table-aligned, the caller must supply a readable, initialized table.
    /// The borrowed bytes must not change during the read. This does not dereference
    /// metadata pointers or call callbacks, and cannot validate their provenance.
    pub unsafe fn read_for_entry(raw: *const Self) -> Result<Self, i32> {
        if raw.is_null() {
            return Err(RESULT_INVALID_ARGUMENT);
        }
        // SAFETY: The caller provides the prefix even for incompatible tables.
        let header = unsafe { ptr::read_unaligned(raw.cast::<RsHostHeader>()) };
        if header.abi_version != ABI_VERSION || header.size != HOST_TABLE_SIZE {
            return Err(RESULT_ABI_MISMATCH);
        }
        if !raw.is_aligned() {
            return Err(RESULT_INVALID_ARGUMENT);
        }
        // SAFETY: A matching prefix and alignment require a complete table from the caller.
        Ok(unsafe { ptr::read(raw) })
    }
}
