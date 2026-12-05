//! 宿主表、结果码与日志回调。

use core::ffi::{c_char, c_void};

/// 握手阶段协商的版本号；不一致时宿主会拒绝加载该库。
pub const ABI_VERSION: i32 = 3;

/// 宿主通过 `Bind_RurealHost.GetCapabilities` 暴露的可选能力。
pub const CAPABILITY_TASK_SCHEDULER_V2: u64 = 1 << 0;
pub const CAPABILITY_MODULE_DEPENDENCIES: u64 = 1 << 1;
pub const CAPABILITY_LOAD_ORDER_FILE: u64 = 1 << 2;
pub const CAPABILITY_UNLOADABLE_MODULES: u64 = 1 << 3;
pub const CAPABILITY_TASK_DIAGNOSTICS: u64 = 1 << 4;
pub const CAPABILITY_REENTRANCY_GUARD: u64 = 1 << 5;
pub const CAPABILITY_HOST_DIAGNOSTICS: u64 = 1 << 6;
pub const CAPABILITY_STRUCTURED_ERRORS: u64 = 1 << 7;
pub const CAPABILITY_CLASS_MODULE_INFO: u64 = 1 << 8;
pub const CAPABILITY_DESCRIPTOR_EXTENSIONS: u64 = 1 << 9;
pub const CAPABILITY_DIRECT_BINDINGS: u64 = 1 << 10;

/// 结构化错误类别；与宿主日志分类保持一致。
pub const ERROR_CATEGORY_RUNTIME: i32 = 1;
pub const ERROR_CATEGORY_ABI: i32 = 2;
pub const ERROR_CATEGORY_REGISTRATION: i32 = 3;
pub const ERROR_CATEGORY_CALL: i32 = 4;
pub const ERROR_CATEGORY_TASK: i32 = 5;
pub const ERROR_CATEGORY_MODULE: i32 = 6;
pub const ERROR_CATEGORY_PANIC: i32 = 7;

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

/// 由宿主实现的 UTF-8 日志回调。
pub type LogFn = unsafe extern "C" fn(crate_name: *const c_char, message: *const c_char, level: u8);

/// 由宿主实现的 UTF-8 错误回调。
pub type ErrorFn =
    unsafe extern "C" fn(crate_name: *const c_char, message: *const c_char, code: i32);

/// 在宿主的扁平 C API 注册表中进行命名查找。
///
/// 绑定缺失或其参数大小与注册时不一致时返回空指针。名称采用 UTF-8 并以 NUL 结尾。
pub type GetBoundFunctionFn = unsafe extern "C" fn(
    binder_name: *const c_char,
    function_name: *const c_char,
    param_size: i32,
) -> *const c_void;

/// 入口调用时交给 Rureal 库的宿主能力集合。
#[repr(C)]
pub struct RsHostTable {
    pub abi_version: i32,
    pub size: i32,
    pub engine_version: *const c_char,
    pub project_dir: *const c_char,
    pub log: Option<LogFn>,
    pub report_error: Option<ErrorFn>,
    pub get_bound_function: Option<GetBoundFunctionFn>,
}

// 4 + 4 + 5 个指针：64 位下为 48 字节，32 位下为 28 字节。与 FRsHostTable 保持一致。
const _: () = {
    let pointer_size = core::mem::size_of::<usize>();
    assert!(core::mem::align_of::<RsHostTable>() == pointer_size);
    assert!(core::mem::size_of::<RsHostTable>() == pointer_size * 5 + 8);
};
