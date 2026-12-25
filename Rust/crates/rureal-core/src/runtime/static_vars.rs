//! Game 与 World 作用域的脚本静态变量。
//!
//! 这些变量由 Rust 运行时持有，不依赖引擎反射；`GameStaticVar` 在整个进程内
//! 生效，`WorldStaticVar` 按世界对象 id 隔离。世界销毁后应调用 [`clear_world`]
//! 释放条目。

use core::any::Any;
use core::marker::PhantomData;
use std::collections::HashMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard, Once, OnceLock};

use crate::ObjectPtr;
use crate::binding::binds;

macro_rules! lazy_bind {
    ($name:ident, $binding:ident, $function:ident => $ty:ident) => {
        fn $name() -> Option<binds::keyed::$binding::$ty> {
            static BIND: OnceLock<Option<binds::keyed::$binding::$ty>> = OnceLock::new();
            binds::cached_optional(&BIND, || binds::keyed::$binding::$function.resolve_optional())
        }
    };
}

lazy_bind!(register_world_cleanup, Bind_URurealWorldLifecycle, RegisterWorldCleanup => RegisterWorldCleanupFn);

lazy_bind!(unregister_world_cleanup, Bind_URurealWorldLifecycle, UnregisterWorldCleanup => UnregisterWorldCleanupFn);

unsafe extern "C" fn on_world_cleanup(world_id: u64) {
    if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(|| clear_world_id(world_id))) {
        crate::log_error(&format!(
            "world cleanup panicked for world {world_id}: {}",
            crate::panic_payload_message(payload.as_ref())
        ));
    }
}

/// 安装世界清理回调；由模块入口调用一次。
pub(crate) fn install_world_cleanup() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let Some(register) = register_world_cleanup() else {
            return;
        };

        // SAFETY: 回调在本动态库中存活，直至模块生命周期结束。
        unsafe { register(on_world_cleanup) };
    });
}

/// 注销世界清理回调并释放本模块持有的静态变量。
///
/// 必须在动态库卸载前调用；否则宿主持有的回调会指向已释放代码。
pub(crate) fn uninstall_world_cleanup() {
    if let Some(unregister) = unregister_world_cleanup() {
        // SAFETY: 注册时传入的是本模块的同一函数指针。
        unsafe { unregister(on_world_cleanup) };
    }
    clear_all();
}

type Value = Box<dyn Any + Send + Sync + 'static>;

fn game_storage() -> &'static Mutex<HashMap<&'static str, Value>> {
    static STORAGE: OnceLock<Mutex<HashMap<&'static str, Value>>> = OnceLock::new();
    STORAGE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn world_storage() -> &'static Mutex<HashMap<(u64, &'static str), Value>> {
    static STORAGE: OnceLock<Mutex<HashMap<(u64, &'static str), Value>>> = OnceLock::new();
    STORAGE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 进程级静态变量句柄。
pub struct GameStaticVar<T> {
    name: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> GameStaticVar<T> {
    /// 以唯一名称创建变量句柄。
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            marker: PhantomData,
        }
    }

    /// 变量名。
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl<T: Clone + Send + Sync + 'static> GameStaticVar<T> {
    /// 读取变量副本。
    pub fn get(&self) -> Option<T> {
        lock(game_storage()).get(self.name).and_then(|value| value.downcast_ref::<T>()).cloned()
    }

    /// 设置变量。
    pub fn set(&self, value: T) {
        lock(game_storage()).insert(self.name, Box::new(value));
    }

    /// 读取变量；不存在时以 `default` 初始化并返回。
    pub fn get_or_init(&self, default: impl FnOnce() -> T) -> T {
        if let Some(value) = self.get() {
            return value;
        }

        let value = default();
        let mut storage = lock(game_storage());
        if let Some(existing) =
            storage.get(self.name).and_then(|existing| existing.downcast_ref::<T>())
        {
            return existing.clone();
        }
        storage.insert(self.name, Box::new(value.clone()));
        value
    }

    /// 移除变量并返回其值。
    pub fn take(&self) -> Option<T> {
        lock(game_storage())
            .remove(self.name)
            .and_then(|value| value.downcast::<T>().ok())
            .map(|value| *value)
    }

    /// 变量是否已设置。
    pub fn is_set(&self) -> bool {
        lock(game_storage()).contains_key(self.name)
    }

    /// 清除变量。
    pub fn clear(&self) {
        lock(game_storage()).remove(self.name);
    }
}

/// 世界作用域静态变量句柄。
pub struct WorldStaticVar<T> {
    name: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> WorldStaticVar<T> {
    /// 以唯一名称创建变量句柄。
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            marker: PhantomData,
        }
    }

    /// 变量名。
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl<T: Clone + Send + Sync + 'static> WorldStaticVar<T> {
    /// 读取世界变量副本。
    pub fn get(&self, world: ObjectPtr) -> Option<T> {
        self.get_by_id(world.id())
    }

    /// 按世界对象 id 读取变量副本。
    pub fn get_by_id(&self, world_id: u64) -> Option<T> {
        if world_id == 0 {
            return None;
        }

        lock(world_storage())
            .get(&(world_id, self.name))
            .and_then(|value| value.downcast_ref::<T>())
            .cloned()
    }

    /// 设置世界变量。
    pub fn set(&self, world: ObjectPtr, value: T) -> bool {
        self.set_by_id(world.id(), value)
    }

    /// 按世界对象 id 设置变量。
    pub fn set_by_id(&self, world_id: u64, value: T) -> bool {
        if world_id == 0 {
            return false;
        }

        lock(world_storage()).insert((world_id, self.name), Box::new(value));
        true
    }

    /// 读取世界变量；不存在时以 `default` 初始化并返回。
    pub fn get_or_init(&self, world: ObjectPtr, default: impl FnOnce() -> T) -> Option<T> {
        self.get_or_init_by_id(world.id(), default)
    }

    /// 按世界对象 id 读取世界变量；不存在时以 `default` 初始化并返回。
    pub fn get_or_init_by_id(&self, world_id: u64, default: impl FnOnce() -> T) -> Option<T> {
        if world_id == 0 {
            return None;
        }

        if let Some(value) = self.get_by_id(world_id) {
            return Some(value);
        }

        let value = default();
        let mut storage = lock(world_storage());
        if let Some(existing) =
            storage.get(&(world_id, self.name)).and_then(|existing| existing.downcast_ref::<T>())
        {
            return Some(existing.clone());
        }
        storage.insert((world_id, self.name), Box::new(value.clone()));
        Some(value)
    }

    /// 移除世界变量并返回其值。
    pub fn take(&self, world: ObjectPtr) -> Option<T> {
        self.take_by_id(world.id())
    }

    /// 按世界对象 id 移除变量并返回其值。
    pub fn take_by_id(&self, world_id: u64) -> Option<T> {
        if world_id == 0 {
            return None;
        }

        lock(world_storage())
            .remove(&(world_id, self.name))
            .and_then(|value| value.downcast::<T>().ok())
            .map(|value| *value)
    }

    /// 世界变量是否已设置。
    pub fn is_set(&self, world: ObjectPtr) -> bool {
        self.is_set_by_id(world.id())
    }

    /// 按世界对象 id 判断变量是否已设置。
    pub fn is_set_by_id(&self, world_id: u64) -> bool {
        world_id != 0 && lock(world_storage()).contains_key(&(world_id, self.name))
    }

    /// 清除世界变量。
    pub fn clear(&self, world: ObjectPtr) {
        self.clear_by_id(world.id());
    }

    /// 按世界对象 id 清除变量。
    pub fn clear_by_id(&self, world_id: u64) {
        if world_id != 0 {
            lock(world_storage()).remove(&(world_id, self.name));
        }
    }
}

/// 释放某个世界下的全部静态变量；世界销毁时应调用。
pub fn clear_world(world: ObjectPtr) {
    clear_world_id(world.id());
}

/// 按世界对象 id 释放全部静态变量。
pub fn clear_world_id(world_id: u64) {
    if world_id == 0 {
        return;
    }

    lock(world_storage()).retain(|(stored_world, _), _| *stored_world != world_id);
}

/// 释放所有静态变量；主要用于测试与模块关闭。
pub fn clear_all() {
    lock(game_storage()).clear();
    lock(world_storage()).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_variables_round_trip() {
        let counter = GameStaticVar::<i32>::new("tests.counter.round_trip");
        assert!(!counter.is_set());
        counter.set(3);
        assert_eq!(counter.get(), Some(3));
        assert_eq!(counter.get_or_init(|| 9), 3);
        assert_eq!(counter.take(), Some(3));
        assert!(!counter.is_set());
        assert_eq!(counter.get_or_init(|| 9), 9);
        counter.clear();
    }

    #[test]
    fn get_or_init_calls_default_without_holding_storage_lock() {
        let value = GameStaticVar::<u32>::new("tests.game.reentrant_default");
        value.clear();
        let initialized = value.get_or_init(|| {
            GameStaticVar::<u32>::new("tests.game.reentrant_inner").set(7);
            3
        });
        assert_eq!(initialized, 3);
        assert_eq!(value.get(), Some(3));
        assert_eq!(GameStaticVar::<u32>::new("tests.game.reentrant_inner").get(), Some(7));
        GameStaticVar::<u32>::new("tests.game.reentrant_inner").clear();
        value.clear();
    }

    #[test]
    fn world_variables_are_isolated_by_world() {
        let value = WorldStaticVar::<String>::new("tests.world.isolated");
        assert!(value.set_by_id(91, "a".to_string()));
        assert!(value.set_by_id(92, "b".to_string()));
        assert_eq!(value.get_by_id(91).as_deref(), Some("a"));
        assert_eq!(value.get_by_id(92).as_deref(), Some("b"));

        clear_world_id(91);
        assert_eq!(value.get_by_id(91), None);
        assert_eq!(value.get_by_id(92).as_deref(), Some("b"));
        value.clear_by_id(92);
    }

    #[test]
    fn clearing_a_world_releases_only_that_world_and_ignores_zero() {
        let value = WorldStaticVar::<u32>::new("tests.world.clear_only");
        assert!(!value.set_by_id(0, 1));
        assert_eq!(value.get_by_id(0), None);
        assert!(!value.is_set_by_id(0));

        assert!(value.set_by_id(101, 5));
        assert!(value.set_by_id(102, 6));
        assert_eq!(value.take_by_id(101), Some(5));
        assert!(!value.is_set_by_id(101));

        assert!(value.set_by_id(101, 7));
        clear_world_id(0);
        assert_eq!(value.get_by_id(101), Some(7));
        assert_eq!(value.get_by_id(102), Some(6));

        clear_world_id(101);
        assert_eq!(value.get_by_id(101), None);
        assert_eq!(value.get_by_id(102), Some(6));
        // Clearing the same world twice must stay a no-op for other worlds.
        clear_world_id(101);
        assert_eq!(value.get_by_id(102), Some(6));

        value.clear_by_id(102);
        assert_eq!(value.get_by_id(102), None);
    }

    #[test]
    fn get_or_init_by_id_is_scoped_to_the_world() {
        let value = WorldStaticVar::<u32>::new("tests.world.get_or_init_by_id");
        assert_eq!(value.get_or_init_by_id(0, || 9), None);
        assert_eq!(value.get_or_init_by_id(201, || 3), Some(3));
        assert_eq!(value.get_or_init_by_id(201, || 4), Some(3));
        assert_eq!(value.get_or_init_by_id(202, || 4), Some(4));

        clear_world_id(201);
        clear_world_id(202);
        assert_eq!(value.get_by_id(201), None);
        assert_eq!(value.get_by_id(202), None);
    }
}
