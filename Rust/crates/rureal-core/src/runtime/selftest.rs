//! 通过 `rureal_self_test` 导出分派的运行时自检。
//!
//! 宿主控制台命令驱动这些自检，在运行中的引擎内部验证引用池、claim 计数
//! 与 UTF-8 往返。

use core::ffi::{c_char, c_void};
use std::ffi::CString;
use std::sync::Mutex;

use rureal_sys as sys;

use crate::binds;
use crate::object::UObj;
use crate::storage;

static TEST_HANDLE: Mutex<Option<UObj>> = Mutex::new(None);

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
    let Some(handle) = UObj::acquire(object_id) else {
        crate::log_error(&format!("gc self-test: failed to acquire object {object_id}"));
        return 1;
    };

    *TEST_HANDLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
    0
}

fn gc_release() -> i32 {
    let mut slot = TEST_HANDLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    match slot.take() {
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
