//! Exercise the generated entry handshake without loading the Unreal host.

#![cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]

use core::ffi::{c_char, c_void};
use core::mem::{align_of, offset_of, size_of};
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use rureal::core::InitContext;
use rureal::sys::{
    ABI_VERSION, HOST_TABLE_SIZE, RESULT_ABI_MISMATCH, RESULT_ENTRY_FAILED,
    RESULT_INVALID_ARGUMENT, RsHostHeader, RsHostTable,
};

static LOG_CALLS: AtomicUsize = AtomicUsize::new(0);
static ERROR_CALLS: AtomicUsize = AtomicUsize::new(0);
static LOOKUP_CALLS: AtomicUsize = AtomicUsize::new(0);
static USER_INIT_CALLED: AtomicBool = AtomicBool::new(false);

// P5 默认 `#[entry]` 解析到 `ue` 门面；此集成测试不依赖生成工作区，
// 仅提供最小 `abi` 静态指纹以满足入口宏的符号契约。
mod ue {
    pub mod abi {
        pub static RUREAL_ABI_FINGERPRINT_NUL: &[u8] = b"sha256:entry-handshake-test\0";
    }
}

#[rureal::entry]
fn on_load(_context: &mut InitContext) {
    USER_INIT_CALLED.store(true, Ordering::Relaxed);
}

unsafe extern "C" fn log(_crate_name: *const c_char, _message: *const c_char, _level: u8) {
    LOG_CALLS.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn report_error(_crate_name: *const c_char, _message: *const c_char, _code: i32) {
    ERROR_CALLS.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn get_bound_function(
    _binder_name: *const c_char,
    _function_name: *const c_char,
    _param_size: i32,
) -> *const c_void {
    LOOKUP_CALLS.fetch_add(1, Ordering::Relaxed);
    ptr::null()
}

// Pin the published ABI independently of the schema that generates these definitions.
const _: extern "C" fn() -> i32 = rureal_abi_version;
const _: unsafe extern "C" fn(*const RsHostTable) -> i32 = rureal_entry;
const _: extern "C" fn() = rureal_shutdown;
const _: extern "C" fn() -> u64 = rureal_module_token;
const _: extern "C" fn() -> i32 = rureal_self_test_panic;
const _: extern "C" fn(u32, u64) -> i32 = rureal_self_test;
const _: extern "C" fn() -> u32 = rureal_active_calls;

#[test]
fn generated_table_matches_published_abi6_layout() {
    assert_eq!(ABI_VERSION, 6);
    assert_eq!(size_of::<RsHostHeader>(), 8);
    let p = size_of::<usize>();
    assert_eq!(align_of::<RsHostTable>(), p);
    assert_eq!(size_of::<RsHostTable>(), 8 + 5 * p);
    assert_eq!(HOST_TABLE_SIZE as usize, size_of::<RsHostTable>());
    assert_eq!(
        [
            offset_of!(RsHostTable, abi_version),
            offset_of!(RsHostTable, size),
            offset_of!(RsHostTable, engine_version),
            offset_of!(RsHostTable, project_dir),
            offset_of!(RsHostTable, log),
            offset_of!(RsHostTable, report_error),
            offset_of!(RsHostTable, get_bound_function),
        ],
        [0, 4, 8, 8 + p, 8 + 2 * p, 8 + 3 * p, 8 + 4 * p],
    );
}

#[test]
fn generated_entry_checks_host_abi6_before_startup() {
    assert_eq!(rureal_abi_version(), ABI_VERSION);
    assert_eq!(rureal::core::registry::collect().len(), 1, "fixture initializer is registered");

    // Keep the tables complete and correctly sized so only the ABI version differs.
    let abi4_host = RsHostTable {
        abi_version: 4,
        size: HOST_TABLE_SIZE,
        engine_version: c"test-engine".as_ptr(),
        project_dir: c"test-project".as_ptr(),
        log: Some(log),
        report_error: Some(report_error),
        get_bound_function: Some(get_bound_function),
    };

    let abi5_host = RsHostTable {
        abi_version: 5,
        ..abi4_host
    };
    // Only the prefix is backed by storage; these paths must not read any payload bytes.
    let short_host = RsHostHeader {
        abi_version: ABI_VERSION,
        size: size_of::<RsHostHeader>() as i32,
    };
    let oversized = RsHostHeader {
        abi_version: ABI_VERSION,
        size: HOST_TABLE_SIZE + 1,
    };
    let negative_size = RsHostHeader {
        abi_version: ABI_VERSION,
        size: -1,
    };
    let mut unaligned = [0_u8; size_of::<RsHostHeader>() + 1];
    let offset = usize::from(unaligned.as_ptr().cast::<RsHostTable>().is_aligned());
    let unaligned = unaligned[offset..].as_mut_ptr().cast::<RsHostHeader>();
    // SAFETY: The buffer has enough space for the prefix even when starting at offset 1.
    unsafe {
        unaligned.write_unaligned(RsHostHeader {
            abi_version: ABI_VERSION,
            size: HOST_TABLE_SIZE,
        })
    };
    assert!(!unaligned.cast::<RsHostTable>().is_aligned());

    for (case, host, expected) in [
        ("ABI 4 table", ptr::from_ref(&abi4_host), RESULT_ABI_MISMATCH),
        ("ABI 5 table", ptr::from_ref(&abi5_host), RESULT_ABI_MISMATCH),
        ("current ABI prefix only", ptr::from_ref(&short_host).cast(), RESULT_ABI_MISMATCH),
        ("oversized prefix", ptr::from_ref(&oversized).cast(), RESULT_ABI_MISMATCH),
        ("negative size", ptr::from_ref(&negative_size).cast(), RESULT_ABI_MISMATCH),
        ("unaligned prefix", unaligned.cast_const().cast(), RESULT_INVALID_ARGUMENT),
        ("null host", ptr::null(), RESULT_INVALID_ARGUMENT),
    ] {
        // SAFETY: Each non-null argument supplies a readable prefix. Full tables
        // are only required when the prefix and alignment both match.
        assert_eq!(unsafe { rureal_entry(host) }, expected, "{case}");
        assert_eq!(LOG_CALLS.load(Ordering::Relaxed), 0, "{case}");
        assert_eq!(ERROR_CALLS.load(Ordering::Relaxed), 0, "{case}");
        assert_eq!(LOOKUP_CALLS.load(Ordering::Relaxed), 0, "{case}");
        assert!(!USER_INIT_CALLED.load(Ordering::Relaxed), "{case}: ran user initialization");
    }

    let missing_lookup = RsHostTable {
        abi_version: ABI_VERSION,
        get_bound_function: None,
        ..abi4_host
    };
    // SAFETY: This is a complete table; its non-null fields have the required lifetimes.
    assert_eq!(unsafe { rureal_entry(&missing_lookup) }, RESULT_ENTRY_FAILED);
    assert_eq!(ERROR_CALLS.load(Ordering::Relaxed), 1, "report missing required callback");
    assert_eq!(LOOKUP_CALLS.load(Ordering::Relaxed), 0);
    assert!(!USER_INIT_CALLED.load(Ordering::Relaxed));

    {
        let mut project_dir = b"borrowed-project\0".to_vec();
        let lookup_only = RsHostTable {
            engine_version: ptr::null(),
            project_dir: project_dir.as_ptr().cast(),
            log: None,
            report_error: None,
            get_bound_function: Some(get_bound_function),
            ..missing_lookup
        };
        assert_eq!(lookup_only.missing_required_callback(), None);
        // SAFETY: The table and strings are readable through entry, and the callback
        // remains callable. The stub returns null for the first required binding.
        assert_eq!(unsafe { rureal_entry(&lookup_only) }, RESULT_ENTRY_FAILED);
        project_dir.fill(0);
        assert_eq!(rureal::core::project_dir(), "borrowed-project", "metadata must be copied");
    }
    assert!(
        LOOKUP_CALLS.load(Ordering::Relaxed) > 0,
        "optional callbacks must not block preflight"
    );
    assert!(!USER_INIT_CALLED.load(Ordering::Relaxed));
}
