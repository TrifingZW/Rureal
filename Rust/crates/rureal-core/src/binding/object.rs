//! 类型化对象句柄与基类视图。
//!
//! `UObj<T>` 在宿主引用池中拥有一个强引用，并在 drop 时释放；规范构造函数
//! [`UObj::acquire`] 失败时返回 `ScriptResult`，不会构造空句柄或隐式降级。
//! `Base<T>` 是同一对象的非拥有视图，用作脚本结构体的首个字段，以便在不产生
//! 引用环的前提下访问引擎父类。`UObjView<'a, T>` 是绑定到调用方作用域的非拥有
//! 借用视图，不参与宿主引用计数，适合在函数边界内传递只读对象引用。
//! `UObj::from_id` 仅保留为生成代码与旧绑定的显式非拥有兼容入口。
//!
//! # 游戏线程约束
//!
//! `UObj<T>` 与 `UObjView<'a, T>` 都显式标记为 `!Send + !Sync`：宿主对象、引用池与
//! 引擎调用只能在其所属的游戏线程上访问，强引用的获取与释放也不能在后台线程发生。
//! 这是有意的公开 API 收紧；任何跨线程传递对象引用的代码都会在编译期被拒绝。
//! 需要跨线程传递对象身份时，只传递可 `Send` 的 [`UObj::id`]（或普通对象 id），
//! 并在游戏线程上用 [`UObj::acquire`] 或 [`UObjView::new`] / [`UObjView::upgrade`]
//! 重新获取。

use core::marker::PhantomData;
use std::rc::Rc;

use crate::binds;
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};

fn zero_id_error(operation: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::InvalidArgument)
        .with_context("object id is zero")
        .with_target("object 0", operation)
}

fn bindings_unavailable_error(id: u64, operation: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::BindingsUnavailable)
        .with_context("object bindings unavailable")
        .with_target(format!("object {id}"), operation)
}

fn object_not_found_error(id: u64, operation: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::NotFound)
        .with_context("object not found or not alive")
        .with_target(format!("object {id}"), operation)
        .with_types("live object", format!("object {id}"))
}

fn strong_reference_rejected_error(id: u64, operation: &str) -> ScriptError {
    ScriptError::new(ScriptErrorCode::Rejected)
        .with_context("host rejected strong reference acquisition")
        .with_target(format!("object {id}"), operation)
}

fn is_object_alive(id: u64) -> bool {
    id != 0 && binds::reference_pool_is_object_alive(id).unwrap_or(false)
}

/// 宿主对象的 RAII 句柄。
///
/// `T` 仅作为类型标记；它并不意味着与引擎类在 Rust 内存布局上等价。
/// 类型化访问请使用生成的引擎绑定。规范构造只通过返回 `ScriptResult` 的
/// [`Self::acquire`] 产生拥有且非空的句柄；本类型不实现 `Default` 或 `Clone`，
/// 以避免失败被静默折叠为空引用。
///
/// ```compile_fail
/// let _ = rureal_core::object::UObj::<()>::default();
/// ```
///
/// ```compile_fail
/// let handle = rureal_core::object::UObj::<()>::from_id(1);
/// let _ = handle.clone();
/// ```
///
/// # 游戏线程约束
///
/// 句柄是 `!Send + !Sync`，不能移入其他线程，也不能跨线程共享引用；这包括
/// [`Self::from_id`] 返回的非拥有句柄和 [`Self::acquire`] 返回的强引用，因为析构
/// 与所有宿主访问都要求处于游戏线程。这是有意的公开 API 收紧。若需把对象传给
/// 后台任务，请传 [`Self::id`]，并在回到游戏线程后重新 [`Self::acquire`]。
///
/// ```compile_fail
/// let handle = rureal_core::object::UObj::<()>::from_id(1);
/// std::thread::spawn(move || {
///     let _moved = handle;
/// });
/// ```
///
/// ```compile_fail
/// let handle = rureal_core::object::UObj::<()>::from_id(1);
/// rureal_core::run_on_background(move || {
///     let _moved = handle;
/// });
/// ```
///
/// ```compile_fail
/// let handle = rureal_core::object::UObj::<()>::from_id(1);
/// std::thread::scope(|scope| {
///     scope.spawn(|| {
///         let _moved = &handle;
///     });
/// });
/// ```
pub struct UObj<T: ?Sized = ()> {
    id: u64,
    owned: bool,
    marker: PhantomData<fn() -> T>,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl<T: ?Sized> UObj<T> {
    /// 获取一个强引用；对非法 id、绑定缺失与宿主拒绝返回带上下文的错误。
    ///
    /// 成功时返回持有强引用的非空句柄。
    pub fn acquire(id: u64) -> ScriptResult<Self> {
        Self::acquire_with(id, "acquire")
    }

    fn acquire_with(id: u64, operation: &str) -> ScriptResult<Self> {
        if id == 0 {
            return Err(zero_id_error(operation));
        }

        let Some(accepted) = binds::reference_pool_add_strong(id) else {
            return Err(bindings_unavailable_error(id, operation));
        };
        if !accepted {
            return Err(strong_reference_rejected_error(id, operation));
        }

        Ok(Self {
            id,
            owned: true,
            marker: PhantomData,
            _not_send_sync: PhantomData,
        })
    }

    /// 包装一个对象 id，但不获取强引用。
    ///
    /// 兼容路径：生成的属性读写与所属 UObject 已保证对象存活时使用。
    /// 新代码应使用 [`UObjView`] 表达非拥有引用。
    pub fn from_id(id: u64) -> Self {
        Self {
            id,
            owned: false,
            marker: PhantomData,
            _not_send_sync: PhantomData,
        }
    }

    /// 宿主对象 id（内部对象索引）；0 表示空。
    pub fn id(&self) -> u64 {
        self.id
    }

    /// 句柄是否持有宿主强引用。
    pub fn is_owned(&self) -> bool {
        self.owned
    }

    /// 用于生成绑定的非拥有引擎视图。
    pub fn object(&self) -> crate::ObjectPtr {
        crate::ObjectPtr::from_id(self.id)
    }

    /// 借用出绑定到 `self` 生命周期的非拥有视图。
    pub fn view(&self) -> UObjView<'_, T> {
        UObjView::new(self.id)
    }

    /// [`Self::view`] 的别名，便于转换写法。
    pub fn as_view(&self) -> UObjView<'_, T> {
        self.view()
    }

    /// 句柄是否指向非空且存活的对象。
    pub fn is_valid(&self) -> bool {
        is_object_alive(self.id)
    }

    /// 获取指向同一对象的另一个强引用；失败返回带上下文的错误。
    pub fn try_clone(&self) -> ScriptResult<Self> {
        Self::acquire_with(self.id, "clone")
    }

    /// 将句柄转换为拥有的强引用；失败返回带上下文的错误。
    pub fn into_owned(self) -> ScriptResult<Self> {
        if self.owned {
            if self.id == 0 {
                return Err(zero_id_error("into_owned"));
            }
            return Ok(self);
        }
        Self::acquire_with(self.id, "into_owned")
    }

    /// 擦除类型标记并保留同一引用计数状态，不额外获取或释放强引用。
    pub(crate) fn erase_type(self) -> UObj<()> {
        let id = self.id;
        let owned = self.owned;
        core::mem::forget(self);
        UObj {
            id,
            owned,
            marker: PhantomData,
            _not_send_sync: PhantomData,
        }
    }
}

impl<T: ?Sized> PartialEq for UObj<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: ?Sized> core::fmt::Debug for UObj<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "UObj({}, owned={})", self.id, self.owned)
    }
}

impl<T: ?Sized> Eq for UObj<T> {}

impl<T: ?Sized> PartialOrd for UObj<T> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T: ?Sized> Ord for UObj<T> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

impl<T: ?Sized> Drop for UObj<T> {
    fn drop(&mut self) {
        if !self.owned || self.id == 0 {
            return;
        }

        // 绑定不可用时无法归还引用；静默跳过，避免在析构路径 panic。
        binds::reference_pool_release_strong(self.id);
    }
}

/// 引擎对象的非拥有借用视图。
///
/// 视图仅保存对象 id，不参与宿主引用计数，也不实现 `Drop`。其有效性受调用方
/// 作用域 `'a` 与宿主对象存活时间共同约束；跨越宿主调用或潜在对象销毁边界时，
/// 应通过 [`Self::upgrade`] 取得强引用，或在使用前调用 [`Self::is_valid`]。
///
/// # 游戏线程约束
///
/// 视图与 [`UObj`] 一样是 `!Send + !Sync`，不能移入其他线程或跨线程共享；读取与
/// 升级都会访问宿主对象状态。这是有意的公开 API 收紧。需要跨线程传递对象身份时，
/// 只传递 [`Self::id`]，并在游戏线程上重新构造视图或调用 [`Self::upgrade`]。
///
/// ```compile_fail
/// let view: rureal_core::object::UObjView<'static, ()> =
///     rureal_core::object::UObjView::new(1);
/// std::thread::spawn(move || {
///     let _moved = view;
/// });
/// ```
///
/// ```compile_fail
/// let view: rureal_core::object::UObjView<'static, ()> =
///     rureal_core::object::UObjView::new(1);
/// rureal_core::run_on_background(move || {
///     let _moved = view;
/// });
/// ```
///
/// ```compile_fail
/// let view: rureal_core::object::UObjView<'static, ()> =
///     rureal_core::object::UObjView::new(1);
/// std::thread::scope(|scope| {
///     scope.spawn(|| {
///         let _moved = &view;
///     });
/// });
/// ```
pub struct UObjView<'a, T: ?Sized = ()> {
    id: u64,
    _lifetime: PhantomData<&'a ()>,
    marker: PhantomData<fn() -> T>,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl<'a, T: ?Sized> UObjView<'a, T> {
    /// 从对象 id 构造视图，不获取强引用；0 表示空视图。
    pub const fn new(id: u64) -> Self {
        Self {
            id,
            _lifetime: PhantomData,
            marker: PhantomData,
            _not_send_sync: PhantomData,
        }
    }

    /// [`Self::new`] 的别名，强调构造过程不做引用获取。
    pub const fn from_id(id: u64) -> Self {
        Self::new(id)
    }

    /// 借用拥有句柄的非拥有视图。
    pub fn from_owned(handle: &'a UObj<T>) -> Self {
        Self::new(handle.id())
    }

    /// 从非拥有引擎指针构造视图；绑定不可用时解析为空视图。
    pub fn from_object_ptr(pointer: crate::ObjectPtr) -> Self {
        Self::new(pointer.id())
    }

    /// 宿主对象 id；0 表示空。
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 是否为空引用。
    pub const fn is_null(&self) -> bool {
        self.id == 0
    }

    /// 视图是否指向非空且存活的对象。
    pub fn is_valid(&self) -> bool {
        is_object_alive(self.id)
    }

    /// 用于生成绑定的非拥有引擎视图。
    pub fn object(&self) -> crate::ObjectPtr {
        crate::ObjectPtr::from_id(self.id)
    }

    /// 尝试获取强引用；非法 id、绑定缺失、对象不存在或宿主拒绝时返回错误。
    pub fn upgrade(&self) -> ScriptResult<UObj<T>> {
        if self.id == 0 {
            return Err(zero_id_error("upgrade"));
        }

        let Some(alive) = binds::reference_pool_is_object_alive(self.id) else {
            return Err(bindings_unavailable_error(self.id, "upgrade"));
        };
        if !alive {
            return Err(object_not_found_error(self.id, "upgrade"));
        }

        let Some(accepted) = binds::reference_pool_add_strong(self.id) else {
            return Err(bindings_unavailable_error(self.id, "upgrade"));
        };
        if !accepted {
            return Err(strong_reference_rejected_error(self.id, "upgrade"));
        }

        Ok(UObj {
            id: self.id,
            owned: true,
            marker: PhantomData,
            _not_send_sync: PhantomData,
        })
    }
}

impl<'a, T: ?Sized> Clone for UObjView<'a, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, T: ?Sized> Copy for UObjView<'a, T> {}

impl<'a, T: ?Sized> PartialEq for UObjView<'a, T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<'a, T: ?Sized> Eq for UObjView<'a, T> {}

impl<'a, T: ?Sized> PartialOrd for UObjView<'a, T> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<'a, T: ?Sized> Ord for UObjView<'a, T> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

impl<'a, T: ?Sized> core::fmt::Debug for UObjView<'a, T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "UObjView({})", self.id)
    }
}

impl<'a, T: ?Sized> From<&'a UObj<T>> for UObjView<'a, T> {
    fn from(handle: &'a UObj<T>) -> Self {
        Self::from_owned(handle)
    }
}

impl<'a, T: ?Sized> From<&'a Base<T>> for UObjView<'a, T> {
    fn from(base: &'a Base<T>) -> Self {
        Self::new(base.id())
    }
}

/// 引擎对象的非拥有视图，通常用作脚本结构体的 `base` 字段。
pub struct Base<T: ?Sized = ()> {
    id: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> Base<T> {
    /// 空基类视图。
    pub const fn null() -> Self {
        Self {
            id: 0,
            marker: PhantomData,
        }
    }

    /// 包装一个对象 id，但不获取强引用。
    pub const fn new(id: u64) -> Self {
        Self {
            id,
            marker: PhantomData,
        }
    }

    /// 宿主对象 id；0 表示空。
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 指向同一对象的非拥有句柄。
    ///
    /// 兼容生成的基类访问代码；`Base` 本身不拥有引用。
    pub fn object(&self) -> UObj<T> {
        UObj::from_id(self.id)
    }

    /// 借用当前基类的非拥有生命周期视图。
    pub fn view(&self) -> UObjView<'_, T> {
        UObjView::new(self.id)
    }

    /// 底层对象是否非空且存活。
    pub fn is_valid(&self) -> bool {
        self.object().is_valid()
    }

    /// 调用脚本事件的原生父类实现。
    pub fn invoke_parent(&self, function_name: &str) -> bool {
        crate::script::invoke_parent(self.id, function_name)
    }
}

impl<T: ?Sized> Default for Base<T> {
    fn default() -> Self {
        Self::null()
    }
}

impl<T: ?Sized> Clone for Base<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for Base<T> {}

impl<T: ?Sized> core::fmt::Debug for Base<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "Base({})", self.id)
    }
}

#[cfg(test)]
mod reference_pool_tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use super::{UObj, UObjView};
    use crate::binds::reference_pool_test_support::{ReferencePoolOverride, with_reference_pool};
    use crate::error::ScriptErrorCode;
    use crate::script::class_ref::SubclassOf;
    use crate::script::lazy_ptr::LazyObjectPtr;
    use crate::script::value::UInterface;
    use crate::script::weak_ptr::WeakObjectPtr;

    #[derive(Default)]
    struct PoolState {
        alive: BTreeSet<u64>,
        strong: BTreeMap<u64, u32>,
        accept_strong: bool,
        add_calls: usize,
        release_calls: usize,
    }

    impl PoolState {
        fn with_alive(ids: &[u64]) -> Self {
            Self {
                alive: ids.iter().copied().collect(),
                accept_strong: true,
                ..Self::default()
            }
        }
    }

    thread_local! {
        static POOL: RefCell<PoolState> = RefCell::new(PoolState::with_alive(&[]));
    }

    fn reset(ids: &[u64]) {
        POOL.with(|pool| *pool.borrow_mut() = PoolState::with_alive(ids));
    }

    fn mock_alive(id: u64) -> bool {
        POOL.with(|pool| pool.borrow().alive.contains(&id))
    }

    fn mock_add_strong(id: u64) -> bool {
        POOL.with(|pool| {
            let mut pool = pool.borrow_mut();
            pool.add_calls += 1;
            if pool.accept_strong && pool.alive.contains(&id) {
                *pool.strong.entry(id).or_insert(0) += 1;
                true
            } else {
                false
            }
        })
    }

    fn mock_release_strong(id: u64) {
        POOL.with(|pool| {
            let mut pool = pool.borrow_mut();
            pool.release_calls += 1;
            if let Some(count) = pool.strong.get_mut(&id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    pool.strong.remove(&id);
                }
            }
        });
    }

    fn callbacks() -> ReferencePoolOverride {
        ReferencePoolOverride {
            add_strong: mock_add_strong,
            release_strong: mock_release_strong,
            is_object_alive: mock_alive,
        }
    }

    fn strong_count(id: u64) -> u32 {
        POOL.with(|pool| pool.borrow().strong.get(&id).copied().unwrap_or(0))
    }

    fn add_calls() -> usize {
        POOL.with(|pool| pool.borrow().add_calls)
    }

    fn release_calls() -> usize {
        POOL.with(|pool| pool.borrow().release_calls)
    }

    fn set_accept_strong(accept: bool) {
        POOL.with(|pool| pool.borrow_mut().accept_strong = accept);
    }

    fn set_alive(id: u64, alive: bool) {
        POOL.with(|pool| {
            if alive {
                pool.borrow_mut().alive.insert(id);
            } else {
                pool.borrow_mut().alive.remove(&id);
            }
        });
    }

    #[test]
    fn acquire_clone_into_owned_and_drop_track_exactly_one_reference() {
        reset(&[7, 8, 9]);
        with_reference_pool(callbacks(), || {
            let handle = match UObj::<()>::acquire(7) {
                Ok(handle) => handle,
                Err(error) => panic!("acquire failed: {error}"),
            };
            assert!(handle.is_owned());
            assert_eq!(handle.id(), 7);
            assert_eq!(strong_count(7), 1);
            assert_eq!(add_calls(), 1);

            let cloned = match handle.try_clone() {
                Ok(cloned) => cloned,
                Err(error) => panic!("clone failed: {error}"),
            };
            assert_eq!(cloned.id(), 7);
            assert_eq!(strong_count(7), 2);
            assert_eq!(add_calls(), 2);

            let owned = match handle.into_owned() {
                Ok(owned) => owned,
                Err(error) => panic!("into_owned failed: {error}"),
            };
            assert!(owned.is_owned());
            assert_eq!(strong_count(7), 2);
            assert_eq!(add_calls(), 2);
            drop(owned);
            assert_eq!(strong_count(7), 1);
            assert_eq!(release_calls(), 1);
            drop(cloned);
            assert_eq!(strong_count(7), 0);
            assert_eq!(release_calls(), 2);

            let legacy = UObj::<()>::from_id(8);
            assert!(!legacy.is_owned());
            let upgraded = match legacy.into_owned() {
                Ok(upgraded) => upgraded,
                Err(error) => panic!("legacy into_owned failed: {error}"),
            };
            assert!(upgraded.is_owned());
            assert_eq!(strong_count(8), 1);
            assert_eq!(add_calls(), 3);
            drop(upgraded);
            assert_eq!(strong_count(8), 0);
            assert_eq!(release_calls(), 3);

            drop(UObj::<()>::from_id(9));
            drop(UObj::<()>::from_id(0));
            assert_eq!(release_calls(), 3);
            assert_eq!(strong_count(9), 0);
        });
    }

    #[test]
    fn rejected_acquire_and_view_upgrade_errors_preserve_counts() {
        reset(&[11]);
        with_reference_pool(callbacks(), || {
            set_accept_strong(false);
            let rejected = match UObj::<()>::acquire(11) {
                Ok(_) => panic!("acquire unexpectedly succeeded"),
                Err(error) => error,
            };
            assert_eq!(rejected.code(), ScriptErrorCode::Rejected);
            let context = rejected.context().expect("context");
            assert_eq!(context.target.as_deref(), Some("object 11"));
            assert_eq!(context.member.as_deref(), Some("acquire"));
            assert_eq!(strong_count(11), 0);
            assert_eq!(release_calls(), 0);

            set_accept_strong(true);
            let upgraded = match UObjView::<()>::new(11).upgrade() {
                Ok(upgraded) => upgraded,
                Err(error) => panic!("view upgrade failed: {error}"),
            };
            assert!(upgraded.is_owned());
            assert_eq!(strong_count(11), 1);
            drop(upgraded);
            assert_eq!(strong_count(11), 0);
            assert_eq!(release_calls(), 1);

            let dead = match UObjView::<()>::new(12).upgrade() {
                Ok(_) => panic!("dead object upgrade unexpectedly succeeded"),
                Err(error) => error,
            };
            assert_eq!(dead.code(), ScriptErrorCode::NotFound);
            let context = dead.context().expect("context");
            assert_eq!(context.target.as_deref(), Some("object 12"));
            assert_eq!(context.member.as_deref(), Some("upgrade"));

            set_alive(12, true);
            set_accept_strong(false);
            let rejected_upgrade = match UObjView::<()>::new(12).upgrade() {
                Ok(_) => panic!("view upgrade unexpectedly succeeded"),
                Err(error) => error,
            };
            assert_eq!(rejected_upgrade.code(), ScriptErrorCode::Rejected);
            assert_eq!(
                rejected_upgrade.context().expect("context").member.as_deref(),
                Some("upgrade")
            );
            assert_eq!(strong_count(12), 0);
        });
    }

    #[test]
    fn borrowed_view_accessors_report_live_state_and_upgrade() {
        reset(&[20]);
        with_reference_pool(callbacks(), || {
            let weak = WeakObjectPtr::<()>::from_id(20);
            assert!(weak.is_valid());
            let weak_view = weak.object();
            assert_eq!(weak_view.id(), 20);
            assert!(weak_view.is_valid());
            let weak_owned = match weak_view.upgrade() {
                Ok(value) => value,
                Err(error) => panic!("weak upgrade failed: {error}"),
            };
            drop(weak_owned);
            assert_eq!(strong_count(20), 0);
            assert_eq!(release_calls(), 1);

            let lazy = LazyObjectPtr::<()>::from_id(20);
            assert!(lazy.is_valid());
            assert!(lazy.object().is_valid());
            let lazy_owned = match lazy.object().upgrade() {
                Ok(value) => value,
                Err(error) => panic!("lazy upgrade failed: {error}"),
            };
            drop(lazy_owned);
            assert_eq!(release_calls(), 2);

            let interface = UInterface::<()>::from_id(20);
            assert!(interface.is_valid());
            assert!(interface.object().is_valid());
            let interface_owned = match interface.object().upgrade() {
                Ok(value) => value,
                Err(error) => panic!("interface upgrade failed: {error}"),
            };
            drop(interface_owned);
            assert_eq!(release_calls(), 3);

            let subclass = SubclassOf::<()>::from_id(20);
            assert!(subclass.is_valid());
            let class_view = subclass.class_object();
            assert_eq!(class_view.id(), 20);
            assert!(class_view.is_valid());
            let class_owned = match class_view.upgrade() {
                Ok(value) => value,
                Err(error) => panic!("class view upgrade failed: {error}"),
            };
            drop(class_owned);
            assert_eq!(release_calls(), 4);
            assert_eq!(strong_count(20), 0);
        });
    }
}
