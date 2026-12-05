//! 面向脚本 crate 的 TaskGraph/AsyncTask 调度。

use core::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

use rureal_sys as sys;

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

unsafe extern "C" fn destroy_task(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 宿主在任务被取消时恰好调用一次。
    drop(unsafe { Box::from_raw(payload as *mut Task) });
}

fn schedule(task: impl FnOnce() + Send + 'static, game_thread: bool) -> bool {
    if !crate::host_has_capability(sys::CAPABILITY_TASK_SCHEDULER_V2) {
        return false;
    }

    let Some(reflection) = binds::reflection() else {
        return false;
    };

    let boxed: Task = Box::new(task);
    let payload = Box::into_raw(Box::new(boxed));

    // SAFETY: payload 是指向已装箱任务的指针，且宿主保证 run_task 与
    // destroy_task 恰好调用其中一个：执行完成消费载荷，取消卸载时销毁载荷。
    let accepted = unsafe {
        let schedule = if game_thread {
            reflection.schedule_game_thread
        } else {
            reflection.schedule_background
        };
        schedule(
            run_task as *const () as *const c_void,
            destroy_task as *const () as *const c_void,
            payload as *mut c_void,
        )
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

#[cfg(test)]
mod tests {
    #[test]
    fn scheduling_without_host_is_rejected() {
        assert!(!super::run_on_game_thread(|| {}));
    }
}
