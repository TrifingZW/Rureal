//! 游戏线程上的最小异步执行器。
//!
//! 任务总是在游戏线程被轮询；唤醒可以来自任意线程，唤醒路径只向队列压入任务
//! 并请求宿主调度一次排空。执行器不阻塞游戏线程，也不假定存在专用线程。

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Wake;

use crate::runtime::async_task;

type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

struct QueuedTask {
    future: Mutex<Option<BoxFuture>>,
    queued: AtomicBool,
}

struct Queue {
    tasks: Mutex<VecDeque<Arc<QueuedTask>>>,
    draining: AtomicBool,
}

static QUEUE: Mutex<Option<Arc<Queue>>> = Mutex::new(None);

fn queue() -> Option<Arc<Queue>> {
    let mut slot = lock(&QUEUE);
    if let Some(queue) = slot.as_ref() {
        return Some(queue.clone());
    }

    let queue = Arc::new(Queue {
        tasks: Mutex::new(VecDeque::new()),
        draining: AtomicBool::new(false),
    });
    *slot = Some(queue.clone());
    Some(queue)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn schedule(queue: &Arc<Queue>, task: Arc<QueuedTask>) {
    if task.queued.swap(true, Ordering::AcqRel) {
        return;
    }

    lock(&queue.tasks).push_back(task);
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
        let Some(task) = lock(&queue.tasks).pop_front() else {
            break;
        };

        polled += 1;
        task.queued.store(false, Ordering::Release);
        let Some(mut future) = lock(&task.future).take() else {
            continue;
        };

        let waker = Waker::from(Arc::new(TaskWaker {
            queue: queue.clone(),
            task: Arc::downgrade(&task),
        }));
        let mut context = Context::from_waker(&waker);

        if future.as_mut().poll(&mut context).is_pending() {
            *lock(&task.future) = Some(future);
        }
    }

    polled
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
        waker: None,
    }));
    let result = outcome.clone();

    let task = Arc::new(QueuedTask {
        future: Mutex::new(Some(Box::pin(async move {
            let value = future.await;
            let waker = {
                let mut outcome = lock(&result);
                outcome.value = Some(value);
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
