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
        unsafe {
            (reflection.clear_timer)(ObjectPtr::from_id(self.world_id).raw_ptr(), self.timer_id)
        }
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
            world.raw_ptr(),
            run_timer,
            destroy_timer,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::{self, ReflectionBinds};
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The host is replaced with these thread-local doubles. Every Rust test runs on
    /// its own thread, so the doubles never race with parallel tests.
    struct FakeTimer {
        id: u64,
        callback: unsafe extern "C" fn(*mut c_void),
        destroy: unsafe extern "C" fn(*mut c_void),
        payload: *mut c_void,
    }

    thread_local! {
        static LAST_TIMER: RefCell<Option<FakeTimer>> = const { RefCell::new(None) };
        static NEXT_TIMER_ID: Cell<u64> = const { Cell::new(7) };
        static ACCEPT_TIMERS: Cell<bool> = const { Cell::new(true) };
        static CLEAR_CALLS: Cell<u32> = const { Cell::new(0) };
    }

    unsafe extern "C" fn fake_get_object_pointer(id: u64) -> *mut c_void {
        id as usize as *mut c_void
    }

    unsafe extern "C" fn fake_get_object_id(raw: *const c_void) -> u64 {
        raw as usize as u64
    }

    unsafe extern "C" fn fake_set_timer(
        world: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void),
        destroy: unsafe extern "C" fn(*mut c_void),
        payload: *mut c_void,
        _delay: f32,
        _repeating: bool,
    ) -> u64 {
        if world.is_null() || !ACCEPT_TIMERS.with(|accept| accept.get()) {
            return 0;
        }

        let id = NEXT_TIMER_ID.with(|next| {
            let id = next.get();
            next.set(id + 1);
            id
        });
        LAST_TIMER.with(|slot| {
            *slot.borrow_mut() = Some(FakeTimer {
                id,
                callback,
                destroy,
                payload,
            });
        });
        id
    }

    unsafe extern "C" fn fake_clear_timer(world: *mut c_void, timer_id: u64) -> bool {
        if world.is_null() {
            return false;
        }

        let timer = LAST_TIMER.with(|slot| {
            let matches = slot.borrow().as_ref().is_some_and(|timer| timer.id == timer_id);
            matches.then(|| slot.borrow_mut().take()).flatten()
        });

        let Some(timer) = timer else {
            return false;
        };
        CLEAR_CALLS.with(|calls| calls.set(calls.get() + 1));
        // SAFETY: The host owns the payload until it is either fired or cancelled.
        unsafe { (timer.destroy)(timer.payload) };
        true
    }

    fn reflection() -> &'static ReflectionBinds {
        static REFLECTION: OnceLock<ReflectionBinds> = OnceLock::new();
        REFLECTION.get_or_init(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.set_timer = fake_set_timer;
            reflection.clear_timer = fake_clear_timer;
            reflection.get_object_pointer = fake_get_object_pointer;
            reflection.get_object_id = fake_get_object_id;
            reflection
        })
    }

    fn world() -> ObjectPtr {
        unsafe { ObjectPtr::from_raw(std::ptr::dangling_mut::<c_void>()) }
    }

    fn fire_stored() {
        let parts = LAST_TIMER
            .with(|slot| slot.borrow().as_ref().map(|timer| (timer.callback, timer.payload)));
        if let Some((callback, payload)) = parts {
            // SAFETY: The fake host invoked the stored callback while the timer is alive.
            unsafe { callback(payload) };
        }
    }

    /// Simulates the host removing a finished one-shot timer and destroying it.
    fn destroy_stored() {
        let timer = LAST_TIMER.with(|slot| slot.borrow_mut().take());
        if let Some(timer) = timer {
            // SAFETY: The fake host owns the payload and destroys it exactly once.
            unsafe { (timer.destroy)(timer.payload) };
        }
    }

    fn clear_calls() -> u32 {
        CLEAR_CALLS.with(|calls| calls.get())
    }

    fn poll_once<F: Future + Unpin>(future: &mut F) -> Poll<F::Output> {
        let mut context = Context::from_waker(Waker::noop());
        Pin::new(future).poll(&mut context)
    }

    struct DropCounter(Arc<AtomicUsize>);

    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn one_shot_fires_once_and_ignores_a_duplicate_host_fire() {
        let fired = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let handle = {
            let fired = fired.clone();
            let dropped = dropped.clone();
            binds::delegate_test_support::with_reflection(reflection(), || {
                set_timeout(world(), 0.5, move || {
                    let _guard = DropCounter(dropped);
                    fired.fetch_add(1, Ordering::Relaxed);
                })
            })
        }
        .expect("timeout schedules");
        assert!(handle.is_valid());
        assert_eq!(handle.id(), 7);
        assert_eq!(handle.world_id(), 1);

        fire_stored();
        assert_eq!(fired.load(Ordering::Relaxed), 1);
        assert_eq!(dropped.load(Ordering::Relaxed), 1);

        // A one-shot wrapper must not run the same FnOnce twice even if a host fires
        // the same payload again before destroying it.
        fire_stored();
        assert_eq!(fired.load(Ordering::Relaxed), 1);
        assert_eq!(dropped.load(Ordering::Relaxed), 1);

        destroy_stored();
        binds::delegate_test_support::with_reflection(reflection(), || {
            assert!(!handle.cancel());
        });
        assert_eq!(clear_calls(), 0);
    }

    #[test]
    fn interval_repeats_until_explicit_cancel_releases_the_payload_once() {
        let fired = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let handle = {
            let fired = fired.clone();
            let alive = DropCounter(dropped.clone());
            binds::delegate_test_support::with_reflection(reflection(), || {
                set_interval(world(), 0.25, move || {
                    let _keep_alive = &alive;
                    fired.fetch_add(1, Ordering::Relaxed);
                })
            })
        }
        .expect("interval schedules");

        fire_stored();
        fire_stored();
        assert_eq!(fired.load(Ordering::Relaxed), 2);
        assert_eq!(dropped.load(Ordering::Relaxed), 0);

        binds::delegate_test_support::with_reflection(reflection(), || {
            assert!(handle.cancel());
            assert!(!handle.cancel());
        });
        assert_eq!(clear_calls(), 1);
        assert_eq!(fired.load(Ordering::Relaxed), 2);
        // Cancelling the host payload drops the captured callback state once.
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn rejected_schedule_returns_none_and_releases_the_callback() {
        let dropped = Arc::new(AtomicUsize::new(0));

        let missing_world = {
            let alive = DropCounter(dropped.clone());
            binds::delegate_test_support::with_reflection(reflection(), || {
                set_timeout(ObjectPtr::null(), 0.5, move || {
                    let _keep_alive = &alive;
                })
            })
        };
        assert!(missing_world.is_none());
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
        assert_eq!(clear_calls(), 0);

        ACCEPT_TIMERS.with(|accept| accept.set(false));
        let rejected = {
            let alive = DropCounter(dropped.clone());
            binds::delegate_test_support::with_reflection(reflection(), || {
                set_timeout(world(), 0.5, move || {
                    let _keep_alive = &alive;
                })
            })
        };
        ACCEPT_TIMERS.with(|accept| accept.set(true));
        assert!(rejected.is_none());
        // The host rejected the request without taking ownership, so Rust releases it.
        assert_eq!(dropped.load(Ordering::Relaxed), 2);
        assert_eq!(clear_calls(), 0);
    }

    #[test]
    fn invalid_handles_are_rejected_without_calling_the_host() {
        let invalid_world = TimerHandle {
            world_id: 0,
            timer_id: 7,
        };
        let invalid_timer = TimerHandle {
            world_id: 9,
            timer_id: 0,
        };
        binds::delegate_test_support::with_reflection(reflection(), || {
            assert!(!invalid_world.is_valid());
            assert!(!invalid_timer.is_valid());
            assert!(!invalid_world.cancel());
            assert!(!invalid_timer.cancel());
        });
        assert_eq!(clear_calls(), 0);
    }

    #[test]
    fn delay_completes_after_the_timer_fires() {
        binds::delegate_test_support::with_reflection(reflection(), || {
            let mut delay = Box::pin(sleep(world(), 1.0));
            assert!(poll_once(&mut delay).is_pending());

            fire_stored();
            assert!(poll_once(&mut delay).is_ready());

            // The one-shot timer is already gone on the host side; the stale Rust
            // handle must not release a second payload.
            destroy_stored();
            drop(delay);
        });
        assert_eq!(clear_calls(), 0);
    }

    #[test]
    fn delay_without_world_completes_immediately() {
        binds::delegate_test_support::with_reflection(reflection(), || {
            let mut delay = Box::pin(sleep(ObjectPtr::null(), 1.0));
            assert!(poll_once(&mut delay).is_ready());
            drop(delay);
        });
        assert_eq!(clear_calls(), 0);
    }
}
