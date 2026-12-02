//! 面向脚本 crate 的 TaskGraph/AsyncTask 调度。

use core::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::binds;

type Task = Box<dyn FnOnce() + Send + 'static>;

unsafe extern "C" fn run_task(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 宿主回传的指针正是 `schedule` 创建的指针。
    let task = unsafe { Box::from_raw(payload as *mut Task) };
    if let Err(payload) = catch_unwind(AssertUnwindSafe(task)) {
        crate::log_error(&format!(
            "scheduled task panicked: {}",
            crate::panic_payload_message(payload.as_ref())
        ));
    }
}

fn schedule(task: impl FnOnce() + Send + 'static, game_thread: bool) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    let boxed: Task = Box::new(task);
    let payload = Box::into_raw(Box::new(boxed));

    // SAFETY: payload 是指向已装箱任务的精简指针，且恰好被跳板消费一次；
    // 宿主契约保证要么回调被执行，要么调用返回 false。
    let accepted = unsafe {
        if game_thread {
            (reflection.run_on_game_thread)(
                run_task as *const () as *const c_void,
                payload as *mut c_void,
            )
        } else {
            (reflection.run_on_background_thread)(
                run_task as *const () as *const c_void,
                payload as *mut c_void,
            )
        }
    };

    if !accepted {
        // SAFETY: 宿主未取得 payload 的所有权。
        drop(unsafe { Box::from_raw(payload) });
    }

    accepted
}

/// 在游戏线程上调度 `task`。
pub fn run_on_game_thread(task: impl FnOnce() + Send + 'static) -> bool {
    schedule(task, true)
}

/// 在后台线程上调度 `task`。
pub fn run_on_background(task: impl FnOnce() + Send + 'static) -> bool {
    schedule(task, false)
}
