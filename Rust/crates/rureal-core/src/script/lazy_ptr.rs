//! 反射 `TLazyObjectPtr` 包装。

use core::marker::PhantomData;

use crate::binding::engine::ObjectPtr;
use crate::object::UObj;

/// 按需解析的懒对象引用。
pub struct LazyObjectPtr<T: ?Sized = ()> {
    id: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> LazyObjectPtr<T> {
    /// 空引用。
    pub const fn none() -> Self {
        Self {
            id: 0,
            marker: PhantomData,
        }
    }

    /// 从对象 id 包装。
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

    /// 对象是否非空且存活。
    pub fn is_valid(&self) -> bool {
        self.id != 0 && ObjectPtr::from_id(self.id).is_valid()
    }

    /// 解析为对象视图。
    pub fn object(&self) -> UObj<T> {
        UObj::from_id(self.id)
    }

    /// 升级为强引用。
    pub fn upgrade(&self) -> Option<UObj<T>> {
        self.is_valid().then(|| UObj::acquire(self.id)).flatten()
    }
}

impl<T: ?Sized> Default for LazyObjectPtr<T> {
    fn default() -> Self {
        Self::none()
    }
}

impl<T: ?Sized> Clone for LazyObjectPtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for LazyObjectPtr<T> {}

impl<T: ?Sized> PartialEq for LazyObjectPtr<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: ?Sized> Eq for LazyObjectPtr<T> {}

impl<T: ?Sized> core::fmt::Debug for LazyObjectPtr<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "LazyObjectPtr({})", self.id)
    }
}
