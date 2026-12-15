//! 软引用与主资产加载 Future。
//!
//! 提供世界上下文时通过 `FStreamableManager` 真正异步加载；未提供世界时退化为
//! 游戏线程上的同步 `LoadObject`，避免在非游戏上下文阻塞 I/O 或跨线程访问引擎。

use core::ffi::c_void;
use core::future::Future;
use core::marker::PhantomData;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::ffi::CString;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::binding::binds::{self, keyed::Bind_URurealWorldLifecycle};
use crate::binding::extensions::AssetManager;
use crate::runtime::async_task;
use crate::script::primary_asset::FPrimaryAssetId;
use crate::script::reflection::UClass;
use crate::{ObjectPtr, UObj};

#[derive(Clone)]
enum Request {
    Object(String),
    Class(String),
    PrimaryAsset(FPrimaryAssetId),
}

impl Request {
    fn path(&self) -> Option<String> {
        match self {
            Request::Object(path) | Request::Class(path) => Some(path.clone()),
            Request::PrimaryAsset(id) => {
                AssetManager::primary_asset_path(id).map(|path| path.to_string())
            }
        }
    }

    fn perform(&self) -> Option<u64> {
        match self {
            Request::Object(path) => ObjectPtr::load(path).map(|object| object.id()),
            Request::Class(path) => ObjectPtr::load_class(path).map(|object| object.id()),
            Request::PrimaryAsset(id) => AssetManager::primary_asset_path(id)
                .and_then(|path| path.resolve_object())
                .map(|object| object.id()),
        }
    }
}

struct LoadState {
    done: bool,
    result: Option<u64>,
    waker: Option<Waker>,
}

impl LoadState {
    fn finish(&mut self, result: Option<u64>) -> Option<Waker> {
        if self.done {
            return None;
        }
        self.done = true;
        self.result = result;
        self.waker.take()
    }
}

fn current_world() -> ObjectPtr {
    static BIND: OnceLock<Option<Bind_URurealWorldLifecycle::GetCurrentWorldFn>> = OnceLock::new();
    let get = binds::cached_optional(&BIND, || {
        Bind_URurealWorldLifecycle::GetCurrentWorld.resolve_optional()
    });

    let Some(get) = get else {
        return ObjectPtr::null();
    };

    // SAFETY: 宿主返回引擎持有的世界指针，或 null。
    let raw = unsafe { get() };
    if raw.is_null() {
        ObjectPtr::null()
    } else {
        unsafe { ObjectPtr::from_raw(raw) }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn wake_load(waker: Option<Waker>) {
    if let Some(waker) = waker {
        // A caller-provided Waker may run user code from a native callback.
        let _ = crate::guard_invoke(|| waker.wake());
    }
}

unsafe extern "C" fn complete(payload: *mut c_void, object_id: u64, success: bool) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 宿主回传的是 `Loader::poll` 创建的 `Arc<Mutex<LoadState>>` 指针；
    // 销毁函数在此之前不会被调用。
    let state = unsafe { &*(payload as *const Arc<Mutex<LoadState>>) };
    let waker = lock(state).finish(success.then_some(object_id));
    wake_load(waker);
}

unsafe extern "C" fn destroy(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // A cancellation may destroy the payload without delivering a completion callback.
    // SAFETY: The host transfers the Box back exactly once.
    let state = unsafe { Box::from_raw(payload.cast::<Arc<Mutex<LoadState>>>()) };
    let waker = lock(&state).finish(None);
    wake_load(waker);
}

struct Loader {
    request: Request,
    world: ObjectPtr,
    state: Arc<Mutex<LoadState>>,
    started: bool,
    handle: Option<u64>,
}

impl Loader {
    fn new(request: Request, world: ObjectPtr) -> Self {
        Self {
            request,
            world,
            state: Arc::new(Mutex::new(LoadState {
                done: false,
                result: None,
                waker: None,
            })),
            started: false,
            handle: None,
        }
    }

    fn poll(&mut self, context: &mut Context<'_>) -> Poll<Option<u64>> {
        let mut state = lock(&self.state);
        if state.done {
            return Poll::Ready(state.result.take());
        }

        if !self.started {
            self.started = true;

            if !self.world.is_null()
                && let (Some(binds), Some(path)) = (binds::reflection(), self.request.path())
                && let Ok(path) = CString::new(path)
            {
                let payload = Box::into_raw(Box::new(self.state.clone())) as *mut c_void;
                drop(state);

                // SAFETY: 回调与销毁函数是签名匹配的静态跳板；宿主在失败时会
                // 立即销毁载荷，成功时在完成回调后销毁。
                let handle = unsafe {
                    (binds.request_async_load)(
                        self.world.raw(),
                        path.as_ptr(),
                        complete,
                        destroy,
                        payload,
                    )
                };

                state = lock(&self.state);
                if state.done {
                    return Poll::Ready(state.result.take());
                }
                if handle == 0 {
                    let _ = state.finish(None);
                    return Poll::Ready(None);
                }
                self.handle = Some(handle);
                state.waker = Some(context.waker().clone());
                return Poll::Pending;
            }

            let request = self.request.clone();
            let completed = self.state.clone();
            drop(state);
            let scheduled = async_task::run_on_game_thread(move || {
                let result = request.perform();
                let waker = lock(&completed).finish(result);
                wake_load(waker);
            });

            state = lock(&self.state);
            if state.done {
                return Poll::Ready(state.result.take());
            }
            if !scheduled {
                let _ = state.finish(None);
                return Poll::Ready(None);
            }
        }

        state.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        let Some(binds) = binds::reflection() else {
            return;
        };

        // SAFETY: 句柄由本次请求取得且尚未完成。
        unsafe { (binds.cancel_async_load)(handle) };
    }
}

/// 软对象加载 Future。
pub struct AsyncObject<T: ?Sized> {
    loader: Loader,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> Future for AsyncObject<T> {
    type Output = Option<UObj<T>>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().loader.poll(context).map(|id| id.map(UObj::from_id))
    }
}

/// 软类加载 Future。
pub struct AsyncClass<T: ?Sized> {
    loader: Loader,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> Future for AsyncClass<T> {
    type Output = Option<UClass<T>>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut()
            .loader
            .poll(context)
            .map(|id| id.map(|id| UClass::from_object(ObjectPtr::from_id(id))))
    }
}

/// 主资产加载 Future。
pub struct AsyncPrimaryAsset<T: ?Sized> {
    loader: Loader,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> Future for AsyncPrimaryAsset<T> {
    type Output = Option<UObj<T>>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().loader.poll(context).map(|id| id.map(UObj::from_id))
    }
}

/// 异步加载对象路径；无世界上下文时退化为游戏线程同步加载。
pub fn load_object_async<T: ?Sized>(path: impl Into<String>) -> AsyncObject<T> {
    load_object_async_in_world(current_world(), path)
}

/// 在世界上下文中异步加载对象路径。
pub fn load_object_async_in_world<T: ?Sized>(
    world: ObjectPtr,
    path: impl Into<String>,
) -> AsyncObject<T> {
    AsyncObject {
        loader: Loader::new(Request::Object(path.into()), world),
        marker: PhantomData,
    }
}

/// 异步加载类路径；无世界上下文时退化为游戏线程同步加载。
pub fn load_class_async<T: ?Sized>(path: impl Into<String>) -> AsyncClass<T> {
    load_class_async_in_world(current_world(), path)
}

/// 在世界上下文中异步加载类路径。
pub fn load_class_async_in_world<T: ?Sized>(
    world: ObjectPtr,
    path: impl Into<String>,
) -> AsyncClass<T> {
    AsyncClass {
        loader: Loader::new(Request::Class(path.into()), world),
        marker: PhantomData,
    }
}

/// 异步加载主资产；无世界上下文时退化为游戏线程同步加载。
pub fn load_primary_asset<T: ?Sized>(id: FPrimaryAssetId) -> AsyncPrimaryAsset<T> {
    load_primary_asset_in_world(current_world(), id)
}

/// 在世界上下文中异步加载主资产。
pub fn load_primary_asset_in_world<T: ?Sized>(
    world: ObjectPtr,
    id: FPrimaryAssetId,
) -> AsyncPrimaryAsset<T> {
    AsyncPrimaryAsset {
        loader: Loader::new(Request::PrimaryAsset(id), world),
        marker: PhantomData,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::ReflectionBinds;
    use core::ffi::c_char;
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    struct WakeProbe {
        state: Arc<Mutex<LoadState>>,
        wakes: AtomicUsize,
    }

    impl Wake for WakeProbe {
        fn wake(self: Arc<Self>) {
            // A waker can immediately observe or repoll the load.
            assert!(self.state.try_lock().is_ok());
            self.wakes.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn pending_load() -> (Arc<WakeProbe>, *mut c_void) {
        let state = Arc::new(Mutex::new(LoadState {
            done: false,
            result: None,
            waker: None,
        }));
        let probe = Arc::new(WakeProbe {
            state: state.clone(),
            wakes: AtomicUsize::new(0),
        });
        lock(&state).waker = Some(Waker::from(probe.clone()));
        (probe, Box::into_raw(Box::new(state)).cast())
    }

    #[test]
    fn destroying_pending_load_finishes_and_wakes_without_holding_the_lock() {
        let (probe, payload) = pending_load();
        // SAFETY: This is the one owner of the boxed payload created by the fixture.
        unsafe { destroy(payload) };
        let state = lock(&probe.state);
        assert!(state.done);
        assert_eq!(state.result, None);
        assert_eq!(probe.wakes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn cleanup_preserves_an_already_delivered_completion() {
        let (probe, payload) = pending_load();
        // SAFETY: Completion borrows the boxed payload; cleanup then consumes it.
        unsafe {
            complete(payload, 42, true);
            destroy(payload);
        }
        let state = lock(&probe.state);
        assert!(state.done);
        assert_eq!(state.result, Some(42));
        assert_eq!(probe.wakes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn failed_completion_reports_none_and_wakes_once() {
        let (probe, payload) = pending_load();
        // SAFETY: Completion borrows the boxed payload; cleanup then consumes it.
        unsafe {
            complete(payload, 42, false);
            destroy(payload);
        }
        let state = lock(&probe.state);
        assert!(state.done);
        assert_eq!(state.result, None);
        assert_eq!(probe.wakes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn requests_are_typed_and_constructible() {
        let _object: AsyncObject<()> = load_object_async("/Game/Test.Test");
        let _class: AsyncClass<()> = load_class_async("/Script/Engine.Actor");
        let id = FPrimaryAssetId::new("Character", "Hero");
        let _asset: AsyncPrimaryAsset<()> = load_primary_asset(id);
    }

    thread_local! {
        static PENDING_LOAD: RefCell<Option<(unsafe extern "C" fn(*mut c_void), *mut c_void)>> =
            const { RefCell::new(None) };
        static NEXT_LOAD_ID: Cell<u64> = const { Cell::new(7) };
        static ACCEPT_LOADS: Cell<bool> = const { Cell::new(true) };
        static LOAD_DESTROYS: Cell<u32> = const { Cell::new(0) };
        static LOAD_CANCELS: Cell<u32> = const { Cell::new(0) };
    }

    unsafe extern "C" fn fake_request_async_load(
        _world: *mut c_void,
        _path: *const c_char,
        _complete: unsafe extern "C" fn(*mut c_void, u64, bool),
        destroy: unsafe extern "C" fn(*mut c_void),
        payload: *mut c_void,
    ) -> u64 {
        if !ACCEPT_LOADS.with(|accept| accept.get()) {
            // The production host consumes the payload even when it rejects the request.
            unsafe { destroy(payload) };
            LOAD_DESTROYS.with(|calls| calls.set(calls.get() + 1));
            return 0;
        }

        PENDING_LOAD.with(|slot| *slot.borrow_mut() = Some((destroy, payload)));
        NEXT_LOAD_ID.with(|next| {
            let id = next.get();
            next.set(id + 1);
            id
        })
    }

    unsafe extern "C" fn fake_cancel_async_load(_handle: u64) -> bool {
        let pending = PENDING_LOAD.with(|slot| slot.borrow_mut().take());
        let Some((destroy, payload)) = pending else {
            return false;
        };
        LOAD_CANCELS.with(|calls| calls.set(calls.get() + 1));
        // SAFETY: The host owns the payload until the request completes or is cancelled.
        unsafe { destroy(payload) };
        LOAD_DESTROYS.with(|calls| calls.set(calls.get() + 1));
        true
    }

    unsafe extern "C" fn fake_get_object_pointer(id: u64) -> *mut c_void {
        id as usize as *mut c_void
    }

    unsafe extern "C" fn fake_get_object_id(raw: *const c_void) -> u64 {
        raw as usize as u64
    }

    fn reflection() -> &'static ReflectionBinds {
        static REFLECTION: OnceLock<ReflectionBinds> = OnceLock::new();
        REFLECTION.get_or_init(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.request_async_load = fake_request_async_load;
            reflection.cancel_async_load = fake_cancel_async_load;
            reflection.get_object_pointer = fake_get_object_pointer;
            reflection.get_object_id = fake_get_object_id;
            reflection
        })
    }

    fn poll_loader(loader: &mut Loader) -> Poll<Option<u64>> {
        let mut context = Context::from_waker(Waker::noop());
        loader.poll(&mut context)
    }

    #[test]
    fn rejected_request_completes_with_none_and_consumes_the_payload() {
        ACCEPT_LOADS.with(|accept| accept.set(false));
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), unsafe {
            ObjectPtr::from_raw(std::ptr::dangling_mut::<c_void>())
        });
        let result = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        ACCEPT_LOADS.with(|accept| accept.set(true));

        assert!(matches!(result, Poll::Ready(None)));
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
        drop(loader);
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
    }

    #[test]
    fn dropping_a_pending_loader_cancels_the_started_request() {
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), unsafe {
            ObjectPtr::from_raw(std::ptr::dangling_mut::<c_void>())
        });
        let first = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        assert!(matches!(first, Poll::Pending));

        binds::delegate_test_support::with_reflection(reflection(), || drop(loader));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);
    }
}
