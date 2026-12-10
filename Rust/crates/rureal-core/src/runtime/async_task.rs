//! 面向脚本 crate 的 TaskGraph/AsyncTask 调度。

use core::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::binds;

type Task = Box<dyn FnOnce() + Send + 'static>;

/// 任务执行跳板：消费载荷并隔离任务内 panic。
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

/// 任务取消跳板：释放载荷，不进入任务代码。
unsafe extern "C" fn destroy_task(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 宿主在任务被取消时恰好调用一次。
    drop(unsafe { Box::from_raw(payload as *mut Task) });
}

fn schedule(task: impl FnOnce() + Send + 'static, game_thread: bool) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };

    let boxed: Task = Box::new(task);
    let payload = Box::into_raw(Box::new(boxed));

    // SAFETY: payload 是指向已装箱任务的指针，且宿主保证 run_task 与
    // destroy_task 恰好调用其中一个：执行完成消费载荷，取消卸载时销毁载荷。
    let token = crate::module_token();
    let payload_pointer = payload as *mut c_void;
    let accepted = unsafe {
        if game_thread {
            match reflection.schedule_game_thread_for_token {
                Some(schedule) if token != 0 => {
                    schedule(run_task, destroy_task, payload_pointer, token)
                }
                _ => (reflection.schedule_game_thread)(run_task, destroy_task, payload_pointer),
            }
        } else {
            match reflection.schedule_background_for_token {
                Some(schedule) if token != 0 => {
                    schedule(run_task, destroy_task, payload_pointer, token)
                }
                _ => (reflection.schedule_background)(run_task, destroy_task, payload_pointer),
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DropCounter(Arc<AtomicUsize>);

    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn scheduling_without_host_is_rejected() {
        assert!(!super::run_on_game_thread(|| {}));
        assert!(!super::run_on_background(|| {}));
    }

    #[test]
    fn panicking_task_is_contained_and_consumes_its_payload() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let task: Task = Box::new({
            let guard = DropCounter(dropped.clone());
            move || {
                let _keep_alive_until_panic = guard;
                panic!("expected task panic");
            }
        });
        let payload = Box::into_raw(Box::new(task)) as *mut c_void;

        // SAFETY: This is the one owner of the boxed task; run_task consumes it.
        unsafe { run_task(payload) };

        // The panic was contained by the trampoline, and the payload was still
        // destroyed exactly once as the closure unwound.
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn cancelled_task_payload_is_dropped_without_running() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let task: Task = Box::new({
            let guard = DropCounter(dropped.clone());
            move || {
                let _keep_alive = guard;
            }
        });
        let payload = Box::into_raw(Box::new(task)) as *mut c_void;

        // SAFETY: Cancellation owns the payload and must not enter the task body.
        unsafe { destroy_task(payload) };

        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn null_payloads_are_ignored() {
        // SAFETY: Null is explicitly supported by both trampolines.
        unsafe {
            run_task(std::ptr::null_mut());
            destroy_task(std::ptr::null_mut());
        }
    }
}
