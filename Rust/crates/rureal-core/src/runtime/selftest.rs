//! 通过 `rureal_self_test` 导出分派的运行时自检。
//!
//! 宿主控制台命令驱动这些自检，在运行中的引擎内部验证引用池、claim 计数
//! 与 UTF-8 往返。

use core::ffi::{c_char, c_void};
use std::cell::RefCell;
use std::ffi::CString;

use rureal_sys as sys;

use crate::binds;
use crate::object::UObj;
use crate::storage;

thread_local! {
    static TEST_HANDLE: RefCell<Option<UObj>> = const { RefCell::new(None) };
}

/// 清空并释放自检持有的强引用句柄。
///
/// 可重复调用。调用前提：宿主在游戏线程执行模块关闭；`TEST_HANDLE` 是
/// 线程局部槽位，此路径只释放当前线程上的句柄。
pub(crate) fn cleanup() {
    let handle = TEST_HANDLE.with(|slot| slot.borrow_mut().take());
    drop(handle);
}

pub(crate) fn dispatch(op: u32, arg: u64) -> i32 {
    match op {
        sys::SELF_TEST_GC_ACQUIRE => gc_acquire(arg),
        sys::SELF_TEST_GC_RELEASE => gc_release(),
        sys::SELF_TEST_REENTRANCY => reentrancy(arg),
        sys::SELF_TEST_STRINGS => strings_round_trip(),
        sys::SELF_TEST_ENGINE => crate::run_engine_self_test(),
        other => {
            crate::log_error(&format!("unknown self-test op {other}"));
            100
        }
    }
}

fn gc_acquire(object_id: u64) -> i32 {
    let handle = match UObj::acquire(object_id) {
        Ok(handle) => handle,
        Err(error) => {
            crate::log_error(&format!(
                "gc self-test: failed to acquire object {object_id}: {error}"
            ));
            return 1;
        }
    };

    TEST_HANDLE.with(|slot| *slot.borrow_mut() = Some(handle));
    0
}

fn gc_release() -> i32 {
    let handle = TEST_HANDLE.with(|slot| slot.borrow_mut().take());

    match handle {
        Some(handle) => {
            drop(handle);
            0
        }
        None => {
            crate::log_error("gc self-test: no handle to release");
            2
        }
    }
}

fn reentrancy(object_id: u64) -> i32 {
    let Some(binds) = binds::get() else {
        crate::log_error("reentrancy self-test: bindings unavailable");
        return 100;
    };

    let entry = Box::new(storage::Entry::new("reentrancy-probe"));
    let storage_pointer = Box::into_raw(entry) as *mut c_void;

    // SAFETY: 在最后一个 claim 释放前，该指针始终有效。
    if !unsafe { (binds.instance_table_attach)(object_id, storage_pointer) } {
        drop(unsafe { Box::from_raw(storage_pointer as *mut storage::Entry) });
        crate::log_error("reentrancy self-test: failed to attach storage");
        return 1;
    }

    let mut nested_detected = false;
    let outer = storage::with_storage(object_id, |payload| {
        payload.touches += 1;
        if payload.label != "reentrancy-probe" {
            return false;
        }

        // 模拟计时器或延迟回调在当前调用在途时销毁对象的场景。
        if !unsafe { (binds.test_destroy_object)(object_id) } {
            return false;
        }

        nested_detected = storage::with_storage(object_id, |payload| {
            payload.touches += 1;
        })
        .is_err();

        true
    });

    let result = match outer {
        Ok(true) if nested_detected => 0,
        Ok(true) => {
            crate::log_error("reentrancy self-test: stale access was not detected");
            2
        }
        Ok(false) => {
            crate::log_error("reentrancy self-test: destruction callback failed");
            3
        }
        Err(error) => {
            crate::log_error(&format!(
                "reentrancy self-test: outer access rejected unexpectedly ({})",
                error.as_str()
            ));
            4
        }
    };

    // 宿主会在其删除监听器中移除映射；此处分离是一次防御性探测，
    // 用于确认映射确实已不存在。
    let leftover = unsafe { (binds.instance_table_detach)(object_id) };
    if !leftover.is_null() {
        crate::log_warn("reentrancy self-test: storage mapping survived destruction");
        return 5;
    }

    result
}

fn strings_round_trip() -> i32 {
    let Some(binds) = binds::get() else {
        crate::log_error("string self-test: bindings unavailable");
        return 100;
    };

    const SAMPLES: [&str; 3] = ["Rureal", "界面的世界", "emoji 🚀🔥"];

    let mut failures = 0;
    for sample in SAMPLES {
        if !round_trip(binds.test_fname_round_trip, sample) {
            crate::log_error(&format!("string self-test: FName round trip failed for {sample:?}"));
            failures += 1;
        }
        if !round_trip(binds.test_string_round_trip, sample) {
            crate::log_error(&format!(
                "string self-test: FString round trip failed for {sample:?}"
            ));
            failures += 1;
        }
    }

    failures
}

fn round_trip(
    binding: unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    sample: &str,
) -> bool {
    let Ok(input) = CString::new(sample) else {
        return false;
    };

    let mut buffer = [0u8; 128];

    // SAFETY: 两个缓冲区在整个调用期间保持有效；绑定只会写入不超过
    // 所提供容量的字节。
    let written =
        unsafe { binding(input.as_ptr(), buffer.as_mut_ptr() as *mut c_char, buffer.len() as i32) };
    if written < 0 {
        return false;
    }

    &buffer[..written as usize] == sample.as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::reference_pool_test_support::{ReferencePoolOverride, with_reference_pool};
    use std::cell::Cell;

    thread_local! {
        static RELEASES: Cell<u32> = const { Cell::new(0) };
    }

    fn add_strong(_id: u64) -> bool {
        true
    }

    fn release_strong(_id: u64) {
        RELEASES.with(|releases| releases.set(releases.get() + 1));
    }

    fn is_object_alive(_id: u64) -> bool {
        true
    }

    fn test_pool() -> ReferencePoolOverride {
        ReferencePoolOverride {
            add_strong,
            release_strong,
            is_object_alive,
        }
    }

    #[test]
    fn cleanup_releases_test_handle_and_is_idempotent() {
        RELEASES.with(|releases| releases.set(0));
        with_reference_pool(test_pool(), || {
            assert_eq!(gc_acquire(41), 0);
            assert!(TEST_HANDLE.with(|slot| slot.borrow().is_some()));

            cleanup();
            assert!(TEST_HANDLE.with(|slot| slot.borrow().is_none()));
            assert_eq!(RELEASES.with(Cell::get), 1);

            cleanup();
            assert!(TEST_HANDLE.with(|slot| slot.borrow().is_none()));
            assert_eq!(RELEASES.with(Cell::get), 1);
        });
    }
}
