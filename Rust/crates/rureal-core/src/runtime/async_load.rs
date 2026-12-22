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
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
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

fn path_validation_error(
    code: ScriptErrorCode,
    message: &str,
    target: &str,
    member: &str,
) -> ScriptError {
    ScriptError::new(code).with_context(message).with_target(target, member)
}

fn validate_path(path: &str, kind: &str) -> ScriptResult<()> {
    let target = format!("async {kind}");
    if path.is_empty() {
        return Err(path_validation_error(
            ScriptErrorCode::InvalidArgument,
            &format!("async {kind} path is empty"),
            &target,
            "load",
        ));
    }
    if path.as_bytes().contains(&0) {
        return Err(path_validation_error(
            ScriptErrorCode::InvalidUtf8,
            &format!("async {kind} path contains NUL"),
            &target,
            "load",
        ));
    }
    Ok(())
}

fn validate_primary_asset_id(id: &FPrimaryAssetId) -> ScriptResult<()> {
    let target = "async primary asset";
    if !id.is_valid() {
        return Err(path_validation_error(
            ScriptErrorCode::InvalidArgument,
            "async primary asset id is invalid",
            target,
            "load",
        ));
    }
    if id.primary_asset_type().as_str().as_bytes().contains(&0)
        || id.primary_asset_name().as_str().as_bytes().contains(&0)
    {
        return Err(path_validation_error(
            ScriptErrorCode::InvalidUtf8,
            "async primary asset id contains NUL",
            target,
            "load",
        ));
    }
    Ok(())
}

impl Request {
    fn target(&self) -> &'static str {
        match self {
            Request::Object(_) => "async soft object",
            Request::Class(_) => "async soft class",
            Request::PrimaryAsset(_) => "async primary asset",
        }
    }

    fn validate(&self) -> ScriptResult<()> {
        match self {
            Request::Object(path) => validate_path(path, "soft object"),
            Request::Class(path) => validate_path(path, "soft class"),
            Request::PrimaryAsset(id) => validate_primary_asset_id(id),
        }
    }

    fn bindings_unavailable(&self) -> ScriptError {
        ScriptError::new(ScriptErrorCode::BindingsUnavailable)
            .with_context("reflection bindings unavailable")
            .with_target(self.target(), "load")
    }

    fn require_reflection(&self) -> ScriptResult<()> {
        if binds::reflection().is_some() {
            Ok(())
        } else {
            Err(self.bindings_unavailable())
        }
    }

    fn path(&self) -> ScriptResult<String> {
        self.validate()?;
        match self {
            Request::Object(path) | Request::Class(path) => Ok(path.clone()),
            Request::PrimaryAsset(id) => {
                let path = AssetManager::try_primary_asset_path(id)?.to_string();
                if path.is_empty() {
                    return Err(path_validation_error(
                        ScriptErrorCode::NotFound,
                        "primary asset path is empty",
                        self.target(),
                        "load",
                    ));
                }
                if path.as_bytes().contains(&0) {
                    return Err(path_validation_error(
                        ScriptErrorCode::InvalidUtf8,
                        "primary asset path contains NUL",
                        self.target(),
                        "load",
                    ));
                }
                Ok(path)
            }
        }
    }

    fn perform(&self) -> ScriptResult<u64> {
        self.validate()?;
        match self {
            Request::Object(path) => {
                self.require_reflection()?;
                let object = ObjectPtr::load(path).ok_or_else(|| {
                    path_validation_error(
                        ScriptErrorCode::NotFound,
                        "object path could not be resolved",
                        self.target(),
                        "load",
                    )
                })?;
                Ok(object.id())
            }
            Request::Class(path) => {
                self.require_reflection()?;
                let class = ObjectPtr::load_class(path).ok_or_else(|| {
                    path_validation_error(
                        ScriptErrorCode::NotFound,
                        "class path could not be resolved",
                        self.target(),
                        "load",
                    )
                })?;
                Ok(class.id())
            }
            Request::PrimaryAsset(id) => {
                let path = AssetManager::try_primary_asset_path(id)?.to_string();
                self.require_reflection()?;
                let object = ObjectPtr::load(&path).ok_or_else(|| {
                    path_validation_error(
                        ScriptErrorCode::NotFound,
                        "primary asset path could not be resolved",
                        self.target(),
                        "load",
                    )
                })?;
                Ok(object.id())
            }
        }
    }
}

struct LoadState {
    done: bool,
    result: Option<ScriptResult<u64>>,
    waker: Option<Waker>,
}

impl LoadState {
    fn finish(&mut self, result: ScriptResult<u64>) -> Option<Waker> {
        if self.done {
            return None;
        }
        self.done = true;
        self.result = Some(result);
        self.waker.take()
    }
}

fn take_result(state: &mut LoadState) -> ScriptResult<u64> {
    state.result.take().unwrap_or_else(|| Err(ScriptError::new(ScriptErrorCode::NotFound)))
}

fn map_future_error(error: ScriptError, target: &str, message: &str) -> ScriptError {
    if error.context().is_none() {
        error.with_context(message).with_target(target, "load")
    } else {
        error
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
    let result = if success {
        Ok(object_id)
    } else {
        Err(ScriptError::new(ScriptErrorCode::NotFound))
    };
    let waker = lock(state).finish(result);
    wake_load(waker);
}

unsafe extern "C" fn destroy(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // A cancellation may destroy the payload without delivering a completion callback.
    // SAFETY: The host transfers the Box back exactly once.
    let state = unsafe { Box::from_raw(payload.cast::<Arc<Mutex<LoadState>>>()) };
    let waker = lock(&state).finish(Err(ScriptError::new(ScriptErrorCode::NotFound)));
    wake_load(waker);
}

#[derive(Clone, Copy)]
enum WorldContext {
    Absent,
    Id(u64),
    // 构造时绑定尚不可用：只保留到首次 poll，解析出 id 后立即丢弃原始指针。
    Unresolved(ObjectPtr),
}

struct Loader {
    request: Request,
    world: WorldContext,
    state: Arc<Mutex<LoadState>>,
    started: bool,
    handle: Option<u64>,
}

impl Loader {
    fn new(request: Request, world: ObjectPtr) -> Self {
        let world = if world.is_null() {
            WorldContext::Absent
        } else if binds::reflection().is_some() {
            WorldContext::Id(world.id())
        } else {
            WorldContext::Unresolved(world)
        };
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

    fn has_world(&self) -> bool {
        !matches!(self.world, WorldContext::Absent)
    }

    fn world_invalid_error(&self) -> ScriptError {
        path_validation_error(
            ScriptErrorCode::NotFound,
            "async load world context is no longer valid",
            self.request.target(),
            "load",
        )
    }

    fn resolve_world_id(&self, world_id: u64) -> ScriptResult<ObjectPtr> {
        if binds::reflection().is_none() {
            return Err(self.request.bindings_unavailable());
        }
        let world = ObjectPtr::from_id(world_id);
        if world.is_null() || !world.is_valid() {
            return Err(self.world_invalid_error());
        }
        Ok(world)
    }

    fn cancel_started(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        let Some(binds) = binds::reflection() else {
            return;
        };

        // SAFETY: 句柄由本次请求取得且尚未完成。
        unsafe { (binds.cancel_async_load)(handle) };
    }

    fn poll(&mut self, context: &mut Context<'_>) -> Poll<ScriptResult<u64>> {
        let mut state = lock(&self.state);
        if state.done {
            self.handle = None;
            return Poll::Ready(take_result(&mut state));
        }

        if !self.started {
            self.started = true;

            if self.has_world() {
                let path = match self.request.path() {
                    Ok(path) => path,
                    Err(error) => {
                        let _ = state.finish(Err(error.clone()));
                        return Poll::Ready(Err(error));
                    }
                };
                let world = match self.world {
                    WorldContext::Id(world_id) => self.resolve_world_id(world_id),
                    WorldContext::Unresolved(unresolved) => {
                        if binds::reflection().is_none() {
                            Err(self.request.bindings_unavailable())
                        } else {
                            let world_id = unresolved.id();
                            self.world = WorldContext::Id(world_id);
                            self.resolve_world_id(world_id)
                        }
                    }
                    WorldContext::Absent => unreachable!("world context is present"),
                };
                let world = match world {
                    Ok(world) => world,
                    Err(error) => {
                        let _ = state.finish(Err(error.clone()));
                        return Poll::Ready(Err(error));
                    }
                };
                let Some(binds) = binds::reflection() else {
                    let error = self.request.bindings_unavailable();
                    let _ = state.finish(Err(error.clone()));
                    return Poll::Ready(Err(error));
                };
                let path = match CString::new(path) {
                    Ok(path) => path,
                    Err(_) => {
                        let error = path_validation_error(
                            ScriptErrorCode::InvalidUtf8,
                            "async load path contains NUL",
                            self.request.target(),
                            "load",
                        );
                        let _ = state.finish(Err(error.clone()));
                        return Poll::Ready(Err(error));
                    }
                };
                let payload = Box::into_raw(Box::new(self.state.clone())) as *mut c_void;
                drop(state);

                // SAFETY: 回调与销毁函数是签名匹配的静态跳板；宿主在失败时会
                // 立即销毁载荷，成功时在完成回调后销毁。世界指针由宿主按 id 重新解析。
                let handle = unsafe {
                    (binds.request_async_load)(
                        world.raw_ptr(),
                        path.as_ptr(),
                        complete,
                        destroy,
                        payload,
                    )
                };

                state = lock(&self.state);
                if state.done {
                    return Poll::Ready(take_result(&mut state));
                }
                if handle == 0 {
                    let error = ScriptError::new(ScriptErrorCode::NotFound);
                    let _ = state.finish(Err(error.clone()));
                    return Poll::Ready(Err(error));
                }
                self.handle = Some(handle);
                state.waker = Some(context.waker().clone());
                return Poll::Pending;
            }

            if let Err(error) = self.request.validate() {
                let _ = state.finish(Err(error.clone()));
                return Poll::Ready(Err(error));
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
                return Poll::Ready(take_result(&mut state));
            }
            if !scheduled {
                let error = path_validation_error(
                    ScriptErrorCode::BindingsUnavailable,
                    "async load could not be scheduled on the game thread",
                    self.request.target(),
                    "load",
                );
                let _ = state.finish(Err(error.clone()));
                return Poll::Ready(Err(error));
            }
        }

        if self.has_world() {
            let world = match self.world {
                WorldContext::Id(world_id) => self.resolve_world_id(world_id),
                WorldContext::Unresolved(unresolved) => {
                    if binds::reflection().is_none() {
                        Err(self.request.bindings_unavailable())
                    } else {
                        let world_id = unresolved.id();
                        self.world = WorldContext::Id(world_id);
                        self.resolve_world_id(world_id)
                    }
                }
                WorldContext::Absent => unreachable!("world context is present"),
            };
            if let Err(error) = world {
                let _ = state.finish(Err(error.clone()));
                drop(state);
                self.cancel_started();
                return Poll::Ready(Err(error));
            }
        }

        state.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.cancel_started();
    }
}

/// 软对象加载 Future。
pub struct AsyncObject<T: ?Sized> {
    loader: Loader,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> Future for AsyncObject<T> {
    type Output = ScriptResult<UObj<T>>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().loader.poll(context).map(|result| {
            let id = result.map_err(|error| {
                map_future_error(
                    error,
                    "async soft object",
                    "async soft object load failed or was cancelled",
                )
            })?;
            UObj::acquire(id).map_err(|error| error.with_target("async soft object", "load"))
        })
    }
}

/// 软类加载 Future。
///
/// 成功时返回非拥有 [`UClass`] 视图；加载失败或被取消时返回带上下文的
/// [`ScriptError`](crate::error::ScriptError)。
pub struct AsyncClass<T: ?Sized> {
    loader: Loader,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> Future for AsyncClass<T> {
    type Output = ScriptResult<UClass<T>>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().loader.poll(context).map(|result| {
            let id = result.map_err(|error| {
                map_future_error(
                    error,
                    "async soft class",
                    "async soft class load failed or was cancelled",
                )
            })?;
            Ok(UClass::from_object(ObjectPtr::from_id(id)))
        })
    }
}

/// 主资产加载 Future。
pub struct AsyncPrimaryAsset<T: ?Sized> {
    loader: Loader,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> Future for AsyncPrimaryAsset<T> {
    type Output = ScriptResult<UObj<T>>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().loader.poll(context).map(|result| {
            let id = result.map_err(|error| {
                map_future_error(
                    error,
                    "async primary asset",
                    "async primary asset load failed or was cancelled",
                )
            })?;
            UObj::acquire(id).map_err(|error| error.with_target("async primary asset", "load"))
        })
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
    fn destroying_pending_load_finishes_with_not_found_and_wakes_without_holding_the_lock() {
        let (probe, payload) = pending_load();
        // SAFETY: This is the one owner of the boxed payload created by the fixture.
        unsafe { destroy(payload) };
        let state = lock(&probe.state);
        assert!(state.done);
        let error = state.result.as_ref().expect("result").as_ref().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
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
        match state.result.as_ref().expect("result") {
            Ok(id) => assert_eq!(*id, 42),
            Err(error) => core::panic!("unexpected completion error: {error:?}"),
        }
        assert_eq!(probe.wakes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn failed_completion_reports_not_found_and_wakes_once() {
        let (probe, payload) = pending_load();
        // SAFETY: Completion borrows the boxed payload; cleanup then consumes it.
        unsafe {
            complete(payload, 42, false);
            destroy(payload);
        }
        let state = lock(&probe.state);
        assert!(state.done);
        let error = state.result.as_ref().expect("result").as_ref().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        assert_eq!(probe.wakes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn requests_are_typed_and_constructible() {
        let _object: AsyncObject<()> = load_object_async("/Game/Test.Test");
        let _class: AsyncClass<()> = load_class_async("/Script/Engine.Actor");
        let id = FPrimaryAssetId::new("Character", "Hero");
        let _asset: AsyncPrimaryAsset<()> = load_primary_asset(id);
    }

    fn completed_loader(result: ScriptResult<u64>) -> Loader {
        Loader {
            request: Request::Object("/Game/Test.Test".to_string()),
            world: WorldContext::Absent,
            state: Arc::new(Mutex::new(LoadState {
                done: true,
                result: Some(result),
                waker: None,
            })),
            started: true,
            handle: None,
        }
    }

    #[test]
    fn completed_async_loads_report_missing_and_acquire_errors() {
        let mut object = AsyncObject::<()> {
            loader: completed_loader(Err(ScriptError::new(ScriptErrorCode::NotFound))),
            marker: PhantomData,
        };
        let mut context = Context::from_waker(Waker::noop());
        let missing = match Future::poll(Pin::new(&mut object), &mut context) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected a missing async object error"),
        };
        assert_eq!(missing.code(), crate::error::ScriptErrorCode::NotFound);
        let object_context = missing.context().expect("context");
        assert_eq!(object_context.message, "async soft object load failed or was cancelled");
        assert_eq!(object_context.target.as_deref(), Some("async soft object"));
        assert_eq!(object_context.member.as_deref(), Some("load"));

        let mut asset = AsyncPrimaryAsset::<()> {
            loader: completed_loader(Ok(77)),
            marker: PhantomData,
        };
        let acquire = match Future::poll(Pin::new(&mut asset), &mut context) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected an acquire error without host bindings"),
        };
        assert_eq!(acquire.code(), crate::error::ScriptErrorCode::BindingsUnavailable);
        let acquire_context = acquire.context().expect("context");
        assert_eq!(acquire_context.target.as_deref(), Some("async primary asset"));
        assert_eq!(acquire_context.member.as_deref(), Some("load"));

        let mut class = AsyncClass::<()> {
            loader: completed_loader(Err(ScriptError::new(ScriptErrorCode::NotFound))),
            marker: PhantomData,
        };
        let missing = match Future::poll(Pin::new(&mut class), &mut context) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected a missing async class error"),
        };
        assert_eq!(missing.code(), crate::error::ScriptErrorCode::NotFound);
        let class_context = missing.context().expect("context");
        assert_eq!(class_context.message, "async soft class load failed or was cancelled");
        assert_eq!(class_context.target.as_deref(), Some("async soft class"));
        assert_eq!(class_context.member.as_deref(), Some("load"));
    }

    #[test]
    fn completed_async_class_returns_non_owning_class_result() {
        binds::delegate_test_support::with_reflection(reflection(), || {
            let mut class = AsyncClass::<()> {
                loader: completed_loader(Ok(77)),
                marker: PhantomData,
            };
            let mut context = Context::from_waker(Waker::noop());
            let result: ScriptResult<UClass<()>> =
                match Future::poll(Pin::new(&mut class), &mut context) {
                    Poll::Ready(result) => result,
                    Poll::Pending => core::panic!("expected a completed async class"),
                };
            let class = result.expect("class");
            assert!(!class.object().is_null());
            assert_eq!(class.id(), 77);
            assert_eq!(class.object().id(), 77);
        });
    }

    #[test]
    fn async_load_futures_expose_script_result_outputs() {
        fn object_output<F: Future<Output = ScriptResult<UObj<()>>>>(_: F) {}
        fn class_output<F: Future<Output = ScriptResult<UClass<()>>>>(_: F) {}
        fn primary_output<F: Future<Output = ScriptResult<UObj<()>>>>(_: F) {}

        object_output(load_object_async("/Game/Test.Test"));
        object_output(load_object_async_in_world(ObjectPtr::null(), "/Game/Test.Test"));
        class_output(load_class_async("/Script/Engine.Actor"));
        class_output(load_class_async_in_world(ObjectPtr::null(), "/Script/Engine.Actor"));
        primary_output(load_primary_asset(FPrimaryAssetId::new("Character", "Hero")));
        primary_output(load_primary_asset_in_world(
            ObjectPtr::null(),
            FPrimaryAssetId::new("Character", "Hero"),
        ));
    }

    thread_local! {
        static PENDING_LOAD: RefCell<Option<(unsafe extern "C" fn(*mut c_void), *mut c_void)>> =
            const { RefCell::new(None) };
        static NEXT_LOAD_ID: Cell<u64> = const { Cell::new(7) };
        static ACCEPT_LOADS: Cell<bool> = const { Cell::new(true) };
        static LOAD_DESTROYS: Cell<u32> = const { Cell::new(0) };
        static LOAD_CANCELS: Cell<u32> = const { Cell::new(0) };
        static WORLD_RESOLVES: Cell<bool> = const { Cell::new(true) };
        static WORLD_VALID: Cell<bool> = const { Cell::new(true) };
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
        if id == 0 || !WORLD_RESOLVES.with(|resolves| resolves.get()) {
            core::ptr::null_mut()
        } else {
            id as usize as *mut c_void
        }
    }

    unsafe extern "C" fn fake_get_object_id(raw: *const c_void) -> u64 {
        raw as usize as u64
    }

    unsafe extern "C" fn fake_is_valid_object(raw: *const c_void) -> bool {
        !raw.is_null() && WORLD_VALID.with(|valid| valid.get())
    }

    fn reflection() -> &'static ReflectionBinds {
        static REFLECTION: OnceLock<ReflectionBinds> = OnceLock::new();
        REFLECTION.get_or_init(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.request_async_load = fake_request_async_load;
            reflection.cancel_async_load = fake_cancel_async_load;
            reflection.get_object_pointer = fake_get_object_pointer;
            reflection.get_object_id = fake_get_object_id;
            reflection.is_valid_object = fake_is_valid_object;
            reflection
        })
    }

    fn poll_loader(loader: &mut Loader) -> Poll<ScriptResult<u64>> {
        let mut context = Context::from_waker(Waker::noop());
        loader.poll(&mut context)
    }

    fn poll_future<F: Future + Unpin>(future: &mut F) -> Poll<F::Output> {
        let mut context = Context::from_waker(Waker::noop());
        Future::poll(Pin::new(future), &mut context)
    }

    #[test]
    fn rejected_request_completes_with_not_found_and_consumes_the_payload() {
        ACCEPT_LOADS.with(|accept| accept.set(false));
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), unsafe {
            ObjectPtr::from_raw(std::ptr::dangling_mut::<c_void>())
        });
        let result = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        ACCEPT_LOADS.with(|accept| accept.set(true));

        let error = match result {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected a rejected async request"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
        drop(loader);
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
    }

    #[test]
    fn local_validation_preserves_error_codes_without_host_bindings() {
        let mut object = load_object_async::<()>("");
        let error = match poll_future(&mut object) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected local object validation failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);
        assert_eq!(error.context().expect("context").member.as_deref(), Some("load"));

        let mut object = load_object_async::<()>("bad\0path");
        let error = match poll_future(&mut object) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected local object NUL validation failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::InvalidUtf8);

        let mut class = load_class_async::<()>("");
        let error = match poll_future(&mut class) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected local class validation failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);

        let mut class = load_class_async::<()>("bad\0path");
        let error = match poll_future(&mut class) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected local class NUL validation failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::InvalidUtf8);

        let mut asset = load_primary_asset::<()>(FPrimaryAssetId::default());
        let error = match poll_future(&mut asset) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected invalid primary asset id failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);

        let mut asset = load_primary_asset::<()>(FPrimaryAssetId::new("Character", "Bad\0Hero"));
        let error = match poll_future(&mut asset) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected primary asset NUL validation failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::InvalidUtf8);

        let mut object = load_object_async::<()>("/Game/Valid.Valid");
        let error = match poll_future(&mut object) {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected sync scheduling failure without bindings"),
        };
        assert_eq!(error.code(), ScriptErrorCode::BindingsUnavailable);
    }

    #[test]
    fn host_rejection_maps_to_generic_not_found_through_future_output() {
        ACCEPT_LOADS.with(|accept| accept.set(false));
        let mut future = binds::delegate_test_support::with_reflection(reflection(), || {
            load_object_async_in_world::<()>(
                unsafe { ObjectPtr::from_raw(std::ptr::dangling_mut::<c_void>()) },
                "/Game/Test.Test",
            )
        });
        let result = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_future(&mut future)
        });
        ACCEPT_LOADS.with(|accept| accept.set(true));
        let error = match result {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected host rejection error"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        let context = error.context().expect("context");
        assert_eq!(context.message, "async soft object load failed or was cancelled");
        assert_eq!(context.target.as_deref(), Some("async soft object"));
        assert_eq!(context.member.as_deref(), Some("load"));
    }

    #[test]
    fn host_failure_completion_maps_to_generic_not_found_through_future_output() {
        PENDING_LOAD.with(|slot| *slot.borrow_mut() = None);
        let mut future = binds::delegate_test_support::with_reflection(reflection(), || {
            load_class_async_in_world::<()>(
                unsafe { ObjectPtr::from_raw(std::ptr::dangling_mut::<c_void>()) },
                "/Script/Engine.Actor",
            )
        });
        let first = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_future(&mut future)
        });
        assert!(matches!(first, Poll::Pending));
        let pending = PENDING_LOAD.with(|slot| slot.borrow_mut().take());
        let Some((destroy, payload)) = pending else {
            core::panic!("expected a pending host load");
        };
        // SAFETY: The host owns the payload until completion and cleanup.
        unsafe {
            complete(payload, 0, false);
            destroy(payload);
        }
        let result = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_future(&mut future)
        });
        let error = match result {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected host completion failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        let context = error.context().expect("context");
        assert_eq!(context.message, "async soft class load failed or was cancelled");
        assert_eq!(context.target.as_deref(), Some("async soft class"));
        assert_eq!(context.member.as_deref(), Some("load"));
    }

    thread_local! {
        static SYNC_LOAD_OBJECT: Cell<usize> = const { Cell::new(0) };
        static SYNC_LOAD_CLASS: Cell<usize> = const { Cell::new(0) };
        static ACCEPT_SCHEDULE: Cell<bool> = const { Cell::new(true) };
    }

    unsafe extern "C" fn fake_load_object(_: *const c_char) -> *mut c_void {
        SYNC_LOAD_OBJECT.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn fake_load_class(_: *const c_char) -> *mut c_void {
        SYNC_LOAD_CLASS.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn fake_schedule_game_thread(
        run: unsafe extern "C" fn(*mut c_void),
        _destroy: unsafe extern "C" fn(*mut c_void),
        payload: *mut c_void,
    ) -> bool {
        if !ACCEPT_SCHEDULE.with(|accept| accept.get()) {
            return false;
        }
        // SAFETY: Mirrors the host running the scheduled task immediately.
        unsafe { run(payload) };
        true
    }

    fn sync_reflection() -> &'static ReflectionBinds {
        static REFLECTION: OnceLock<ReflectionBinds> = OnceLock::new();
        REFLECTION.get_or_init(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.load_object = fake_load_object;
            reflection.load_class = fake_load_class;
            reflection.get_object_pointer = fake_get_object_pointer;
            reflection.get_object_id = fake_get_object_id;
            reflection.schedule_game_thread = fake_schedule_game_thread;
            reflection
        })
    }

    #[test]
    fn sync_fallback_preserves_not_found_and_returns_non_owning_class() {
        SYNC_LOAD_OBJECT.with(|value| value.set(0));
        SYNC_LOAD_CLASS.with(|value| value.set(0));
        let mut object = binds::delegate_test_support::with_reflection(sync_reflection(), || {
            load_object_async::<()>("/Game/Missing.Missing")
        });
        let result = binds::delegate_test_support::with_reflection(sync_reflection(), || {
            poll_future(&mut object)
        });
        let error = match result {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected sync fallback not found"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        assert_eq!(error.context().expect("context").message, "object path could not be resolved");

        SYNC_LOAD_CLASS.with(|value| value.set(77));
        binds::delegate_test_support::with_reflection(sync_reflection(), || {
            let mut class = load_class_async::<()>("/Script/Engine.Actor");
            let result = poll_future(&mut class);
            SYNC_LOAD_CLASS.with(|value| value.set(0));
            let class = match result {
                Poll::Ready(Ok(class)) => class,
                _ => core::panic!("expected sync fallback class"),
            };
            assert_eq!(class.id(), 77);
            assert_eq!(class.object().id(), 77);
        });
    }

    #[test]
    fn sync_fallback_schedule_failure_reports_bindings_unavailable() {
        ACCEPT_SCHEDULE.with(|accept| accept.set(false));
        let mut future = binds::delegate_test_support::with_reflection(sync_reflection(), || {
            load_class_async::<()>("/Script/Engine.Actor")
        });
        let result = binds::delegate_test_support::with_reflection(sync_reflection(), || {
            poll_future(&mut future)
        });
        ACCEPT_SCHEDULE.with(|accept| accept.set(true));
        let error = match result {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected schedule failure"),
        };
        assert_eq!(error.code(), ScriptErrorCode::BindingsUnavailable);
        assert_eq!(
            error.context().expect("context").message,
            "async load could not be scheduled on the game thread"
        );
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

    fn reset_async_host() {
        PENDING_LOAD.with(|slot| *slot.borrow_mut() = None);
        LOAD_DESTROYS.with(|calls| calls.set(0));
        LOAD_CANCELS.with(|calls| calls.set(0));
        WORLD_RESOLVES.with(|resolves| resolves.set(true));
        WORLD_VALID.with(|valid| valid.set(true));
    }

    fn world_ptr() -> ObjectPtr {
        unsafe { ObjectPtr::from_raw(std::ptr::dangling_mut::<c_void>()) }
    }

    #[test]
    fn async_load_with_live_world_completes_normally() {
        reset_async_host();
        let mut future = binds::delegate_test_support::with_reflection(reflection(), || {
            load_class_async_in_world::<()>(world_ptr(), "/Script/Engine.Actor")
        });
        let first = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_future(&mut future)
        });
        assert!(matches!(first, Poll::Pending));

        let pending = PENDING_LOAD.with(|slot| slot.borrow_mut().take());
        let Some((destroy, payload)) = pending else {
            core::panic!("expected a pending host load");
        };
        // SAFETY: The host owns the payload until completion and cleanup.
        unsafe {
            complete(payload, 77, true);
            destroy(payload);
        }

        binds::delegate_test_support::with_reflection(reflection(), || {
            let result = poll_future(&mut future);
            let class = match result {
                Poll::Ready(Ok(class)) => class,
                _ => core::panic!("expected a completed async class"),
            };
            assert_eq!(class.id(), 77);
            drop(future);
        });
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 0);
    }

    #[test]
    fn invalidated_world_after_first_poll_returns_explicit_error_and_releases_once() {
        reset_async_host();
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), world_ptr());
        let first = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        assert!(matches!(first, Poll::Pending));

        WORLD_VALID.with(|valid| valid.set(false));
        let second = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        let error = match second {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected an invalid world error"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        assert_eq!(
            error.context().expect("context").message,
            "async load world context is no longer valid"
        );
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);

        binds::delegate_test_support::with_reflection(reflection(), || drop(loader));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);
    }

    #[test]
    fn destroyed_world_after_first_poll_returns_explicit_error_and_releases_once() {
        reset_async_host();
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), world_ptr());
        let first = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        assert!(matches!(first, Poll::Pending));

        WORLD_RESOLVES.with(|resolves| resolves.set(false));
        let second = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        let error = match second {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected a destroyed world error"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        assert_eq!(
            error.context().expect("context").message,
            "async load world context is no longer valid"
        );
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);

        binds::delegate_test_support::with_reflection(reflection(), || drop(loader));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);
    }

    #[test]
    fn invalid_world_before_first_poll_fails_without_starting_a_request() {
        reset_async_host();
        WORLD_VALID.with(|valid| valid.set(false));
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), world_ptr());
        let result = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        let error = match result {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected an invalid world error"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        assert!(PENDING_LOAD.with(|slot| slot.borrow().is_none()));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 0);

        binds::delegate_test_support::with_reflection(reflection(), || drop(loader));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 0);
    }

    #[test]
    fn early_destroy_and_cancellation_do_not_release_the_payload_twice() {
        reset_async_host();
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), world_ptr());
        let first = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        assert!(matches!(first, Poll::Pending));

        let pending = PENDING_LOAD.with(|slot| slot.borrow_mut().take());
        let Some((_destroy, payload)) = pending else {
            core::panic!("expected a pending host load");
        };
        // SAFETY: The host destroys the payload early without a completion callback.
        unsafe { destroy(payload) };
        LOAD_DESTROYS.with(|calls| calls.set(calls.get() + 1));

        let second = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        let error = match second {
            Poll::Ready(Err(error)) => error,
            _ => core::panic!("expected an early destruction error"),
        };
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        binds::delegate_test_support::with_reflection(reflection(), || drop(loader));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);

        reset_async_host();
        let mut loader = Loader::new(Request::Object("/Game/Test.Test".to_string()), world_ptr());
        let first = binds::delegate_test_support::with_reflection(reflection(), || {
            poll_loader(&mut loader)
        });
        assert!(matches!(first, Poll::Pending));
        binds::delegate_test_support::with_reflection(reflection(), || drop(loader));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 1);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 1);
    }

    #[test]
    fn null_world_keeps_sync_fallback() {
        reset_async_host();
        WORLD_VALID.with(|valid| valid.set(false));
        SYNC_LOAD_CLASS.with(|value| value.set(77));
        let mut future = binds::delegate_test_support::with_reflection(sync_reflection(), || {
            load_class_async_in_world::<()>(ObjectPtr::null(), "/Script/Engine.Actor")
        });
        binds::delegate_test_support::with_reflection(sync_reflection(), || {
            let result = poll_future(&mut future);
            SYNC_LOAD_CLASS.with(|value| value.set(0));
            let class = match result {
                Poll::Ready(Ok(class)) => class,
                _ => core::panic!("expected sync fallback class"),
            };
            assert_eq!(class.id(), 77);
        });
        assert!(PENDING_LOAD.with(|slot| slot.borrow().is_none()));
        assert_eq!(LOAD_CANCELS.with(|calls| calls.get()), 0);
        assert_eq!(LOAD_DESTROYS.with(|calls| calls.get()), 0);
    }
}
