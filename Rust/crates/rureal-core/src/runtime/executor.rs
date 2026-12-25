//! 游戏线程上的最小异步执行器。
//!
//! 任务总是在游戏线程被轮询；唤醒可以来自任意线程，唤醒路径只向队列压入任务
//! 并请求宿主调度一次排空。执行器不阻塞游戏线程，也不假定存在专用线程。

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Wake;

use crate::runtime::async_task;

type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

struct QueuedTask {
    future: Mutex<Option<BoxFuture>>,
    queued: AtomicBool,
}

struct QueueState {
    tasks: VecDeque<Arc<QueuedTask>>,
    pending: HashMap<usize, Arc<QueuedTask>>,
    closed: bool,
}

struct Queue {
    state: Mutex<QueueState>,
    draining: AtomicBool,
}

static QUEUE: Mutex<Option<Arc<Queue>>> = Mutex::new(None);
static CLOSED: AtomicBool = AtomicBool::new(false);

fn task_key(task: &Arc<QueuedTask>) -> usize {
    Arc::as_ptr(task) as usize
}

fn queue() -> Option<Arc<Queue>> {
    let mut slot = lock(&QUEUE);
    if CLOSED.load(Ordering::Acquire) {
        return None;
    }
    if let Some(queue) = slot.as_ref() {
        return Some(queue.clone());
    }

    let queue = Arc::new(Queue {
        state: Mutex::new(QueueState {
            tasks: VecDeque::new(),
            pending: HashMap::new(),
            closed: false,
        }),
        draining: AtomicBool::new(false),
    });
    *slot = Some(queue.clone());
    Some(queue)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn drain_closed_queue(queue: &Arc<Queue>) -> Vec<Arc<QueuedTask>> {
    let mut state = lock(&queue.state);
    state.closed = true;
    let mut discarded: Vec<_> = state.tasks.drain(..).collect();
    discarded.extend(state.pending.drain().map(|(_, task)| task));
    discarded
}

fn schedule(queue: &Arc<Queue>, task: Arc<QueuedTask>) {
    let key = task_key(&task);
    {
        let mut state = lock(&queue.state);
        if state.closed {
            return;
        }
        state.pending.remove(&key);
        if !task.queued.swap(true, Ordering::AcqRel) {
            state.tasks.push_back(task);
        }
    }
    if lock(&queue.state).closed {
        return;
    }
    if queue.draining.swap(true, Ordering::AcqRel) {
        return;
    }

    let shared = queue.clone();
    if !async_task::run_on_game_thread(move || {
        drain(shared);
    }) {
        queue.draining.store(false, Ordering::Release);
    }
}

fn drain(queue: Arc<Queue>) -> usize {
    queue.draining.store(false, Ordering::Release);
    let mut polled = 0usize;

    loop {
        let Some(task) = ({
            let mut state = lock(&queue.state);
            if state.closed {
                let discarded: Vec<_> = state.tasks.drain(..).collect();
                let discarded_pending: Vec<_> =
                    state.pending.drain().map(|(_, task)| task).collect();
                drop(state);
                drop(discarded);
                drop(discarded_pending);
                return polled;
            }
            let task = state.tasks.pop_front();
            if let Some(task) = task.as_ref() {
                state.pending.remove(&task_key(task));
            }
            task
        }) else {
            break;
        };

        polled += 1;
        task.queued.store(false, Ordering::Release);
        let Some(mut future) = lock(&task.future).take() else {
            continue;
        };

        if lock(&queue.state).closed {
            drop(future);
            return polled;
        }

        let waker = Waker::from(Arc::new(TaskWaker {
            queue: queue.clone(),
            task: Arc::downgrade(&task),
        }));
        let mut context = Context::from_waker(&waker);

        let poll_result =
            panic::catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(&mut context)));
        match poll_result {
            Ok(Poll::Pending) => {
                *lock(&task.future) = Some(future);

                let mut state = lock(&queue.state);
                if state.closed {
                    let discarded: Vec<_> = state.tasks.drain(..).collect();
                    let discarded_pending: Vec<_> =
                        state.pending.drain().map(|(_, task)| task).collect();
                    drop(state);
                    drop(lock(&task.future).take());
                    drop(discarded);
                    drop(discarded_pending);
                    return polled;
                }
                // 自唤醒已在 poll 期间重新入队时由队列持有；否则由 pending 表持有，
                // 直到下一次唤醒或关闭清理释放 Future。
                if !task.queued.load(Ordering::Acquire) {
                    state.pending.insert(task_key(&task), Arc::clone(&task));
                }
            }
            Ok(Poll::Ready(())) => {}
            Err(payload) => {
                crate::log_error(&format!(
                    "script async task panicked: {}",
                    crate::panic_payload_message(payload.as_ref())
                ));
            }
        }
    }

    polled
}

/// 关闭执行器、丢弃队列与未完成任务并释放其 Future。
///
/// 可重复调用；关闭后不再创建队列，迟到唤醒既不会入队也不会请求宿主调度。
pub(crate) fn cleanup() {
    CLOSED.store(true, Ordering::SeqCst);
    let queue = {
        let mut slot = lock(&QUEUE);
        slot.take()
    };
    if let Some(queue) = queue {
        let discarded = drain_closed_queue(&queue);
        drop(discarded);
    }
}

/// 同步轮询队列中的任务。
///
/// 仅供游戏线程上的测试或需要确定性调度的宿主使用；普通脚本代码应依赖
/// `spawn` 自动调度。
pub fn run_pending() -> usize {
    match queue() {
        Some(queue) => drain(queue),
        None => 0,
    }
}

struct TaskWaker {
    queue: Arc<Queue>,
    task: std::sync::Weak<QueuedTask>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if let Some(task) = self.task.upgrade() {
            schedule(&self.queue, task);
        }
    }
}

struct Outcome<T> {
    value: Option<T>,
    panicked: Option<Box<dyn Any + Send + 'static>>,
    waker: Option<Waker>,
}

/// 可等待的任务结果。
pub struct JoinHandle<T> {
    outcome: Arc<Mutex<Outcome<T>>>,
}

impl<T> Future for JoinHandle<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut outcome = lock(&self.outcome);
        if let Some(payload) = outcome.panicked.take() {
            drop(outcome);
            panic::resume_unwind(payload);
        }
        if let Some(value) = outcome.value.take() {
            return Poll::Ready(value);
        }

        outcome.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

/// 在游戏线程执行器上调度一个 Future，并返回其结果句柄。
pub fn spawn<T: Send + 'static>(future: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
    let outcome = Arc::new(Mutex::new(Outcome {
        value: None,
        panicked: None,
        waker: None,
    }));
    let result = outcome.clone();

    let mut future = Box::pin(future);
    let task = Arc::new(QueuedTask {
        future: Mutex::new(Some(Box::pin(async move {
            let value = std::future::poll_fn(move |context| {
                match panic::catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(context))) {
                    Ok(Poll::Pending) => Poll::Pending,
                    Ok(Poll::Ready(value)) => Poll::Ready(Ok(value)),
                    Err(payload) => Poll::Ready(Err(payload)),
                }
            })
            .await;
            let waker = {
                let mut outcome = lock(&result);
                match value {
                    Ok(value) => outcome.value = Some(value),
                    Err(payload) => outcome.panicked = Some(payload),
                }
                outcome.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        }))),
        queued: AtomicBool::new(false),
    });

    if let Some(queue) = queue() {
        schedule(&queue, task);
    } else {
        crate::log_error("async: game-thread scheduler unavailable");
    }

    JoinHandle {
        outcome,
    }
}

/// 放弃结果句柄的孢子；Future 仍会被执行到完成。
pub fn spawn_detached(future: impl Future<Output = ()> + Send + 'static) {
    drop(spawn(future));
}

/// 让当前任务在下一轮执行器排空时继续。
pub async fn yield_now() {
    struct YieldNow {
        yielded: bool,
    }

    impl Future for YieldNow {
        type Output = ();

        fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
            if self.yielded {
                Poll::Ready(())
            } else {
                self.yielded = true;
                context.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    YieldNow {
        yielded: false,
    }
    .await
}

#[cfg(test)]
fn task_counts_for_test() -> (usize, usize) {
    let Some(queue) = lock(&QUEUE).clone() else {
        return (0, 0);
    };
    let state = lock(&queue.state);
    (state.tasks.len(), state.pending.len())
}

#[cfg(test)]
fn reopen_for_test() {
    CLOSED.store(false, Ordering::SeqCst);
    let previous = {
        let mut slot = lock(&QUEUE);
        slot.take()
    };
    if let Some(queue) = previous {
        let discarded = drain_closed_queue(&queue);
        drop(discarded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::ReflectionBinds;
    use crate::binds::delegate_test_support::with_reflection;
    use std::sync::LazyLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static SCHEDULE_CALLS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn mock_schedule(
        _run: unsafe extern "C" fn(*mut core::ffi::c_void),
        _destroy: unsafe extern "C" fn(*mut core::ffi::c_void),
        _payload: *mut core::ffi::c_void,
    ) -> bool {
        SCHEDULE_CALLS.fetch_add(1, Ordering::SeqCst);
        false
    }

    static SCHED_BINDS: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.schedule_game_thread = mock_schedule;
        reflection
    });

    struct TestSerial {
        _guard: MutexGuard<'static, ()>,
    }

    impl TestSerial {
        fn lock() -> Self {
            let guard = TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            SCHEDULE_CALLS.store(0, Ordering::SeqCst);
            reopen_for_test();
            Self {
                _guard: guard,
            }
        }
    }

    impl Drop for TestSerial {
        fn drop(&mut self) {
            cleanup();
            reopen_for_test();
        }
    }

    struct PendingProbe {
        dropped: Arc<AtomicBool>,
        polls: Arc<AtomicUsize>,
        waker: Arc<Mutex<Option<Waker>>>,
    }

    impl Future for PendingProbe {
        type Output = ();

        fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
            self.polls.fetch_add(1, Ordering::SeqCst);
            *self.waker.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                Some(context.waker().clone());
            Poll::Pending
        }
    }

    impl Drop for PendingProbe {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    struct DropProbe(Arc<AtomicBool>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn cleanup_drops_pending_tasks_and_late_wakers_do_not_schedule() {
        let _serial = TestSerial::lock();
        let dropped = Arc::new(AtomicBool::new(false));
        let polls = Arc::new(AtomicUsize::new(0));
        let waker = Arc::new(Mutex::new(None));

        with_reflection(&SCHED_BINDS, || {
            let _handle = spawn(PendingProbe {
                dropped: dropped.clone(),
                polls: polls.clone(),
                waker: waker.clone(),
            });
        });
        assert_eq!(SCHEDULE_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(run_pending(), 1);
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        assert!(!dropped.load(Ordering::SeqCst));
        assert_eq!(task_counts_for_test(), (0, 1));

        let late_waker = waker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
            .expect("waker captured from poll");

        cleanup();
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(task_counts_for_test(), (0, 0));
        assert_eq!(run_pending(), 0);

        SCHEDULE_CALLS.store(0, Ordering::SeqCst);
        with_reflection(&SCHED_BINDS, || late_waker.wake());
        assert_eq!(SCHEDULE_CALLS.load(Ordering::SeqCst), 0);
        assert_eq!(task_counts_for_test(), (0, 0));
        assert_eq!(run_pending(), 0);
    }

    #[test]
    fn cleanup_is_idempotent_and_spawn_after_cleanup_releases_its_future() {
        let _serial = TestSerial::lock();
        let queued_dropped = Arc::new(AtomicBool::new(false));
        let queued_probe = DropProbe(queued_dropped.clone());

        with_reflection(&SCHED_BINDS, || {
            let _handle = spawn(async move {
                let _probe = queued_probe;
            });
        });
        assert_eq!(task_counts_for_test(), (1, 0));

        cleanup();
        assert!(queued_dropped.load(Ordering::SeqCst));
        assert_eq!(task_counts_for_test(), (0, 0));
        cleanup();
        cleanup();
        assert_eq!(run_pending(), 0);

        SCHEDULE_CALLS.store(0, Ordering::SeqCst);
        let late_dropped = Arc::new(AtomicBool::new(false));
        let late_probe = DropProbe(late_dropped.clone());
        with_reflection(&SCHED_BINDS, || {
            let _handle = spawn(async move {
                let _probe = late_probe;
            });
        });
        assert!(late_dropped.load(Ordering::SeqCst));
        assert_eq!(SCHEDULE_CALLS.load(Ordering::SeqCst), 0);
        assert_eq!(task_counts_for_test(), (0, 0));
        assert_eq!(run_pending(), 0);
    }

    #[test]
    fn closed_queue_rejects_late_schedule_even_with_live_task() {
        let _serial = TestSerial::lock();
        let dropped = Arc::new(AtomicBool::new(false));
        let task_probe = DropProbe(dropped.clone());
        let queue = Arc::new(Queue {
            state: Mutex::new(QueueState {
                tasks: VecDeque::new(),
                pending: HashMap::new(),
                closed: false,
            }),
            draining: AtomicBool::new(false),
        });
        let task = Arc::new(QueuedTask {
            future: Mutex::new(Some(Box::pin(async move {
                let _probe = task_probe;
            }))),
            queued: AtomicBool::new(false),
        });
        let discarded = drain_closed_queue(&queue);
        assert!(discarded.is_empty());
        drop(discarded);

        SCHEDULE_CALLS.store(0, Ordering::SeqCst);
        with_reflection(&SCHED_BINDS, || schedule(&queue, Arc::clone(&task)));
        assert_eq!(SCHEDULE_CALLS.load(Ordering::SeqCst), 0);
        let state = lock(&queue.state);
        assert!(state.tasks.is_empty() && state.pending.is_empty());
        drop(state);
        drop(task);
        assert!(dropped.load(Ordering::SeqCst));
    }

    #[test]
    fn spawn_join_handle_run_pending_and_yield_now_keep_public_semantics() {
        let _serial = TestSerial::lock();
        let handle = with_reflection(&SCHED_BINDS, || {
            spawn(async {
                yield_now().await;
                42
            })
        });
        assert!(run_pending() > 0);
        let mut handle = handle;
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        let Poll::Ready(value) = Pin::new(&mut handle).poll(&mut context) else {
            panic!("join handle should be ready after run_pending");
        };
        assert_eq!(value, 42);
    }
}
