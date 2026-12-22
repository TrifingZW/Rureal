//! 反射 `TLazyObjectPtr` 包装。

use core::marker::PhantomData;

use crate::error::ScriptResult;
use crate::object::{UObj, UObjView};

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
        self.object().is_valid()
    }

    /// 借用当前懒引用的非拥有对象视图；生命周期绑定到 `&self`。
    pub fn object(&self) -> UObjView<'_, T> {
        UObjView::new(self.id)
    }

    /// 升级为强引用；空 id、绑定缺失或对象失效时返回带上下文的错误。
    pub fn upgrade(&self) -> ScriptResult<UObj<T>> {
        UObjView::<T>::new(self.id).upgrade()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ScriptErrorCode;

    #[test]
    fn invalid_and_unbound_upgrades_report_errors() {
        let zero_ptr = LazyObjectPtr::<()>::none();
        let zero_view = zero_ptr.object();
        assert_eq!(zero_view.id(), 0);
        assert!(zero_view.is_null());
        assert!(zero_view.upgrade().is_err());

        let zero = LazyObjectPtr::<()>::none().upgrade().unwrap_err();
        assert_eq!(zero.code(), ScriptErrorCode::InvalidArgument);
        assert_eq!(zero.context().expect("context").member.as_deref(), Some("upgrade"));

        let unavailable = LazyObjectPtr::<()>::from_id(17).upgrade().unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable.context().expect("context");
        assert_eq!(context.target.as_deref(), Some("object 17"));
        assert_eq!(context.member.as_deref(), Some("upgrade"));
    }
}
