//! 与引擎计时器管理器桥接的游戏线程计时器。
//!
//! 计时器只接受 `Send` 回调，但实际执行始终发生在游戏线程。宿主负责在计时器
//! 结束时销毁载荷，因此无论一次性触发、显式取消还是世界销毁都不会泄漏 Rust
//! 堆内存。

use core::ffi::c_void;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use crate::binding::binds;
use crate::binding::engine::ObjectPtr;

struct TimerPayload {
    callback: Box<dyn FnMut() + Send + 'static>,
}

unsafe extern "C" fn run_timer(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 宿主回传的指针来自 `set_timer` 创建的载荷。
    let timer = unsafe { &mut *(payload as *mut TimerPayload) };
    if catch_unwind(AssertUnwindSafe(|| (timer.callback)())).is_err() {
        crate::log_error("timer callback panicked");
    }
}

unsafe extern "C" fn destroy_timer(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 宿主保证每个载荷恰好调用一次销毁函数。
    drop(unsafe { Box::from_raw(payload as *mut TimerPayload) });
}

/// 一个已调度计时器的句柄。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimerHandle {
    world_id: u64,
    timer_id: u64,
}

impl TimerHandle {
    /// 宿主计时器 id；0 表示无效。
    pub fn id(&self) -> u64 {
        self.timer_id
    }

    /// 所属世界的对象 id。
    pub fn world_id(&self) -> u64 {
        self.world_id
    }

    /// 计时器是否已创建。
    pub fn is_valid(&self) -> bool {
        self.timer_id != 0 && self.world_id != 0
    }

    /// 取消计时器并释放其回调载荷。
    pub fn cancel(&self) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if !self.is_valid() {
            return false;
        }

        // SAFETY: 世界 id 由 `set_timer` 从存活对象取得；失效 id 由宿主拒绝。
        unsafe { (reflection.clear_timer)(ObjectPtr::from_id(self.world_id).raw(), self.timer_id) }
    }
}

fn schedule(
    world: ObjectPtr,
    delay_seconds: f32,
    repeating: bool,
    callback: impl FnMut() + Send + 'static,
) -> Option<TimerHandle> {
    let reflection = binds::reflection()?;
    if world.is_null() {
        return None;
    }

    let payload = Box::into_raw(Box::new(TimerPayload {
        callback: Box::new(callback),
    }));

    // SAFETY: 回调与销毁函数是签名匹配的静态跳板；载荷所有权在调用成功时
    // 转移给宿主，失败时由下方恢复。
    let timer_id = unsafe {
        (reflection.set_timer)(
            world.raw(),
            run_timer as *const c_void,
            destroy_timer as *const c_void,
            payload as *mut c_void,
            delay_seconds.max(0.0),
            repeating,
        )
    };

    if timer_id == 0 {
        // SAFETY: 宿主拒绝了计时器，未取得载荷所有权。
        unsafe { drop(Box::from_raw(payload)) };
        return None;
    }

    Some(TimerHandle {
        world_id: world.id(),
        timer_id,
    })
}

/// 在 `delay_seconds` 后执行一次回调。
pub fn set_timeout(
    world: ObjectPtr,
    delay_seconds: f32,
    callback: impl FnOnce() + Send + 'static,
) -> Option<TimerHandle> {
    let mut callback = Some(callback);
    schedule(world, delay_seconds, false, move || {
        if let Some(callback) = callback.take() {
            callback();
        }
    })
}

/// 每隔 `interval_seconds` 执行一次回调，直到句柄被取消。
pub fn set_interval(
    world: ObjectPtr,
    interval_seconds: f32,
    callback: impl FnMut() + Send + 'static,
) -> Option<TimerHandle> {
    schedule(world, interval_seconds, true, callback)
}

struct DelayState {
    done: bool,
    waker: Option<Waker>,
}

/// 在游戏线程计时器上完成的 Future。
pub struct Delay {
    world_id: u64,
    seconds: f32,
    state: Arc<Mutex<DelayState>>,
    handle: Option<TimerHandle>,
}

impl Future for Delay {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        let mut state = this.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.done {
            return Poll::Ready(());
        }

        if this.handle.is_none() {
            let completed = this.state.clone();
            let handle = set_timeout(ObjectPtr::from_id(this.world_id), this.seconds, move || {
                let mut state = completed.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                state.done = true;
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            });

            if handle.is_none() {
                crate::log_error("timer: failed to schedule delay");
                state.done = true;
                return Poll::Ready(());
            }
            this.handle = handle;
        }

        state.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

impl Drop for Delay {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.cancel();
        }
    }
}

/// 在游戏线程上睡眠 `seconds` 秒。
pub fn sleep(world: ObjectPtr, seconds: f32) -> Delay {
    Delay {
        world_id: world.id(),
        seconds,
        state: Arc::new(Mutex::new(DelayState {
            done: false,
            waker: None,
        })),
        handle: None,
    }
}
