//! 类型化对象句柄与基类视图。
//!
//! `UObj<T>` 在宿主引用池中拥有一个强引用，并在 drop 时释放。`Base<T>` 是同一
//! 对象的非拥有视图，用作脚本结构体的首个字段，以便在不产生引用环的前提下
//! 访问引擎父类。

use core::marker::PhantomData;

use crate::binds;

/// 宿主对象的 RAII 句柄。
///
/// `T` 仅作为类型标记；它并不意味着与引擎类在 Rust 内存布局上等价。
/// 类型化访问请使用生成的引擎绑定。
pub struct UObj<T: ?Sized = ()> {
    id: u64,
    owned: bool,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> UObj<T> {
    /// 获取一个强引用；绑定不可用或宿主拒绝该 id 时返回 `None`。
    pub fn acquire(id: u64) -> Option<Self> {
        let binds = binds::get()?;

        // SAFETY: 该绑定由宿主注册，并接受一个普通 id。
        let accepted = unsafe { (binds.reference_pool_add_strong)(id) };

        accepted.then_some(Self {
            id,
            owned: true,
            marker: PhantomData,
        })
    }

    /// 包装一个对象 id，但不获取强引用。
    ///
    /// 属性同步使用这种形式，因为所属 UObject 已经使被引用对象保持存活。
    pub fn from_id(id: u64) -> Self {
        Self {
            id,
            owned: false,
            marker: PhantomData,
        }
    }

    /// 宿主对象 id（内部对象索引）；0 表示空。
    pub fn id(&self) -> u64 {
        self.id
    }

    /// 用于生成绑定的非拥有引擎视图。
    pub fn object(&self) -> crate::ObjectPtr {
        crate::ObjectPtr::from_id(self.id)
    }

    /// 句柄是否指向非空且存活的对象。
    pub fn is_valid(&self) -> bool {
        if self.id == 0 {
            return false;
        }

        match binds::get() {
            // SAFETY: 与 `acquire` 相同。
            Some(binds) => unsafe { (binds.reference_pool_is_object_alive)(self.id) },
            None => false,
        }
    }

    /// 获取指向同一对象的另一个强引用。
    pub fn try_clone(&self) -> Option<Self> {
        Self::acquire(self.id)
    }

    /// 将句柄转换为拥有的强引用。
    pub fn into_owned(self) -> Option<Self> {
        if self.owned {
            let id = self.id;
            core::mem::forget(self);
            return Some(Self {
                id,
                owned: true,
                marker: PhantomData,
            });
        }
        Self::acquire(self.id)
    }
}

impl<T: ?Sized> Default for UObj<T> {
    fn default() -> Self {
        Self::from_id(0)
    }
}

impl<T: ?Sized> Clone for UObj<T> {
    fn clone(&self) -> Self {
        if self.owned {
            self.try_clone().unwrap_or_else(|| Self {
                id: 0,
                owned: false,
                marker: PhantomData,
            })
        } else {
            Self {
                id: self.id,
                owned: false,
                marker: PhantomData,
            }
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

        if let Some(binds) = binds::get() {
            // SAFETY: 拥有的句柄恰好持有一个强引用。
            unsafe { (binds.reference_pool_release_strong)(self.id) };
        }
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
    pub fn object(&self) -> UObj<T> {
        UObj::from_id(self.id)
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
