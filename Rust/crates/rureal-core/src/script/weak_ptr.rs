//! 弱对象引用。
//!
//! `WeakObjectPtr` 只保存宿主对象 id，不参与引用池计数；升级会先验证对象存活，
//! 再通过引用池获取强引用。

use core::marker::PhantomData;

use crate::binding::engine::ObjectPtr;
use crate::object::UObj;

/// 不阻止垃圾回收的对象引用。
pub struct WeakObjectPtr<T: ?Sized = ()> {
    id: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> WeakObjectPtr<T> {
    /// 空弱引用。
    pub const fn none() -> Self {
        Self {
            id: 0,
            marker: PhantomData,
        }
    }

    /// 从对象 id 包装弱引用。
    pub const fn from_id(id: u64) -> Self {
        Self {
            id,
            marker: PhantomData,
        }
    }

    /// 宿主对象 id；0 表示空。
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 对象当前是否存活。
    pub fn is_valid(&self) -> bool {
        self.id != 0 && ObjectPtr::from_id(self.id).is_valid()
    }

    /// 尝试升级为强引用；对象已销毁时返回 `None`。
    pub fn upgrade(&self) -> Option<UObj<T>> {
        if !self.is_valid() {
            return None;
        }
        UObj::acquire(self.id)
    }

    /// 非拥有的对象视图。
    pub fn object(&self) -> UObj<T> {
        UObj::from_id(self.id)
    }
}

impl<T: ?Sized> Default for WeakObjectPtr<T> {
    fn default() -> Self {
        Self::none()
    }
}

impl<T: ?Sized> Clone for WeakObjectPtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for WeakObjectPtr<T> {}

impl<T: ?Sized> PartialEq for WeakObjectPtr<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: ?Sized> Eq for WeakObjectPtr<T> {}

impl<T: ?Sized> core::fmt::Debug for WeakObjectPtr<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "WeakObjectPtr({})", self.id)
    }
}

/// 与 [`UObj`] 等价的强引用别名。
pub type StrongObjectPtr<T> = UObj<T>;
