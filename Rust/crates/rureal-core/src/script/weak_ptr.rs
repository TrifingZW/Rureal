//! 弱对象引用。
//!
//! `WeakObjectPtr` 只保存宿主对象 id，不参与引用池计数，也不实现 `Drop`；
//! 克隆与丢弃不会增减宿主强引用，适合作为值类型结构体中的非拥有对象字段。
//! 升级会先验证对象存活，再通过引用池获取强引用。
//! `RurealValue` 与 `ToOwnedScriptValue` 的实现在 `script::value` 中提供，
//! 读写仅转发对象 id，不涉及引用计数。

use core::marker::PhantomData;

use crate::error::ScriptResult;
use crate::object::{UObj, UObjView};

/// 不阻止垃圾回收的对象引用。
///
/// 字段使用该类型表示反射值中的对象引用时不拥有对象，不得借此保活对象，
/// 也不得在丢弃时释放宿主引用。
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
        self.object().is_valid()
    }

    /// 尝试升级为强引用；空 id、绑定缺失或对象失效时返回带上下文的错误。
    pub fn upgrade(&self) -> ScriptResult<UObj<T>> {
        UObjView::<T>::new(self.id).upgrade()
    }

    /// 借用当前弱引用的非拥有对象视图；生命周期绑定到 `&self`。
    pub fn object(&self) -> UObjView<'_, T> {
        UObjView::new(self.id)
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

#[cfg(test)]
mod tests {
    use rureal_sys as sys;

    use super::*;
    use crate::error::ScriptErrorCode;
    use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

    #[test]
    fn empty_references_are_invalid_and_copyable() {
        let empty = WeakObjectPtr::<()>::default();
        assert_eq!(empty, WeakObjectPtr::none());
        assert_eq!(empty, WeakObjectPtr::from_id(0));
        assert_eq!(empty.id(), 0);
        assert!(!empty.is_valid());
        assert!(empty.upgrade().is_err());

        let copied = empty;
        assert_eq!(copied, empty);
        assert_eq!(empty.id(), 0);
        assert_eq!(copied.id(), 0);
    }

    #[test]
    fn non_empty_references_are_host_free_non_owning_and_invalid_without_bindings() {
        let weak = WeakObjectPtr::<()>::from_id(42);
        assert_eq!(weak.id(), 42);
        assert_eq!(weak.clone(), weak);
        assert!(!weak.is_valid());
        assert!(weak.upgrade().is_err());

        let object = weak.object();
        assert_eq!(object.id(), 42);
        assert!(!object.is_null());
        assert_eq!(object, UObjView::new(42));
        assert!(object.upgrade().is_err());

        let copied = weak;
        assert_eq!(weak.id(), 42);
        assert_eq!(copied.id(), 42);
    }

    #[test]
    fn checked_upgrade_reports_argument_and_binding_errors() {
        let zero = WeakObjectPtr::<()>::none().upgrade().unwrap_err();
        assert_eq!(zero.code(), ScriptErrorCode::InvalidArgument);
        let context = zero.context().expect("context");
        assert_eq!(context.message, "object id is zero");
        assert_eq!(context.target.as_deref(), Some("object 0"));
        assert_eq!(context.member.as_deref(), Some("upgrade"));

        let unavailable = WeakObjectPtr::<()>::from_id(42).upgrade().unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable.context().expect("context");
        assert_eq!(context.target.as_deref(), Some("object 42"));
        assert_eq!(context.member.as_deref(), Some("upgrade"));
    }

    #[test]
    fn value_reads_and_writes_forward_ids_without_bindings() {
        let read = <WeakObjectPtr<()> as RurealValue>::read_property(0, &Path::new("Target"));
        assert_eq!(read.id(), 0);

        let value = WeakObjectPtr::<()>::from_id(99);
        <WeakObjectPtr<()> as RurealValue>::write_property(&value, 0, &Path::new("Target"));
        assert_eq!(value.id(), 99);
    }

    #[test]
    fn owned_conversion_keeps_object_kind_and_raw_id() {
        for id in [0, 0xfedc_ba98_7654_3211] {
            let value = WeakObjectPtr::<()>::from_id(id);
            let mut encoder = PropertyValueEncoder::new();
            assert!(encoder.value(&value));
            let nodes = encoder.nodes(<WeakObjectPtr<()> as RurealValue>::KIND).expect("nodes");
            assert_eq!(nodes.len(), 1);
            assert_eq!(nodes[0].value.kind, sys::SCRIPT_TYPE_WEAK_OBJECT);
            assert_eq!(nodes[0].value.object, id);
        }
    }
}
