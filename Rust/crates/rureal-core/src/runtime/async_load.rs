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

use crate::binding::binds;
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

type GetCurrentWorldFn = unsafe extern "C" fn() -> *mut c_void;

fn current_world() -> ObjectPtr {
    static BIND: OnceLock<Option<GetCurrentWorldFn>> = OnceLock::new();
    let get = *BIND.get_or_init(|| {
        binds::resolve_optional("Bind_URurealWorldLifecycle", "GetCurrentWorld", 0)
    });

    let Some(get) = get else {
        return ObjectPtr::null();
    };

    // SAFETY: 宿主返回引擎持有的世界指针，或 null。
    let raw = unsafe { get() };
    if raw.is_null() {
        ObjectPtr::null()
    } else {
        ObjectPtr::from_raw(raw)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

unsafe extern "C" fn complete(payload: *mut c_void, object_id: u64, success: bool) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 宿主回传的是 `Loader::poll` 创建的 `Arc<Mutex<LoadState>>` 指针；
    // 销毁函数在此之前不会被调用。
    let state = unsafe { &*(payload as *const Arc<Mutex<LoadState>>) };
    let mut state = lock(state);
    state.done = true;
    state.result = success.then_some(object_id);
    if let Some(waker) = state.waker.take() {
        waker.wake();
    }
}

unsafe extern "C" fn destroy(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }

    // SAFETY: 每个载荷恰好被销毁一次。
    drop(unsafe { Box::from_raw(payload as *mut Arc<Mutex<LoadState>>) });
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
                        complete as *const c_void,
                        destroy as *const c_void,
                        payload,
                    )
                };

                state = lock(&self.state);
                if handle != 0 {
                    self.handle = Some(handle);
                    state.waker = Some(context.waker().clone());
                    return Poll::Pending;
                }

                state.done = true;
                return Poll::Ready(None);
            }

            let request = self.request.clone();
            let completed = self.state.clone();
            drop(state);
            let scheduled = async_task::run_on_game_thread(move || {
                let result = request.perform();
                let mut state = lock(&completed);
                state.done = true;
                state.result = result;
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            });

            state = lock(&self.state);
            if !scheduled {
                state.done = true;
                state.result = None;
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

    #[test]
    fn requests_are_typed_and_constructible() {
        let _object: AsyncObject<()> = load_object_async("/Game/Test.Test");
        let _class: AsyncClass<()> = load_class_async("/Script/Engine.Actor");
        let id = FPrimaryAssetId::new("Character", "Hero");
        let _asset: AsyncPrimaryAsset<()> = load_primary_asset(id);
    }
}
