//! 反射类引用（`TSubclassOf`）。

use core::marker::PhantomData;

use rureal_sys as sys;

use crate::binding::object::{UObj, UObjView};
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::script::access;
use crate::script::value::{
    OwnedScriptValue, Path, PropertyValueEncoder, RurealValue, SIDE_VALUE, ToOwnedScriptValue,
};

/// 受限于 `T` 类层级的反射类引用。
///
/// `T` 仅作为标记；其值是某个 `UClass` 的宿主对象 id。
pub struct SubclassOf<T: ?Sized = ()> {
    id: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> SubclassOf<T> {
    /// 空类引用。
    pub const fn none() -> Self {
        Self {
            id: 0,
            marker: PhantomData,
        }
    }

    /// 包装一个类对象 id，但不获取强引用。
    pub const fn from_id(id: u64) -> Self {
        Self {
            id,
            marker: PhantomData,
        }
    }

    /// 该类的宿主对象 id；0 表示空。
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 类对象的非拥有借用视图；生命周期绑定到 `&self`。
    pub fn class_object(&self) -> UObjView<'_, T> {
        UObjView::new(self.id)
    }

    /// 类引用是否非空且存活。
    pub fn is_valid(&self) -> bool {
        self.class_object().is_valid()
    }

    /// 引用的类视图。
    pub fn class(&self) -> Option<crate::UClass<T>> {
        self.is_valid().then(|| crate::UClass::from_id(self.id))
    }

    /// 该类的默认对象；类引用缺失或对象解析失败时返回带上下文的错误。
    pub fn default_object(&self) -> ScriptResult<UObj<T>> {
        let class = self.class().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("class reference is not valid")
                .with_target(format!("class {}", self.id), "default_object")
        })?;
        class.default_object()
    }

    /// 引用类是否为 `parent` 或其子类。
    pub fn is_child_of<U: ?Sized>(&self, parent: &crate::UClass<U>) -> bool {
        self.class().is_some_and(|class| class.is_child_of(parent))
    }
}

impl<T: ?Sized> Default for SubclassOf<T> {
    fn default() -> Self {
        Self::none()
    }
}

impl<T: ?Sized> Clone for SubclassOf<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for SubclassOf<T> {}

impl<T: ?Sized> PartialEq for SubclassOf<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: ?Sized> Eq for SubclassOf<T> {}

impl<T: ?Sized> PartialOrd for SubclassOf<T> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T: ?Sized> Ord for SubclassOf<T> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

impl<T: ?Sized> core::fmt::Debug for SubclassOf<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "SubclassOf({})", self.id)
    }
}

impl<T: ?Sized> RurealValue for SubclassOf<T> {
    const KIND: u32 = sys::SCRIPT_TYPE_CLASS;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_id(
            access::try_get_element_object(object_id, path, 0, SIDE_VALUE).unwrap_or_default(),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        access::try_get_element_object(object_id, path, 0, SIDE_VALUE).map(Self::from_id)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        let _ = access::try_set_element_object(object_id, path, 0, SIDE_VALUE, self.id);
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.leaf(self.to_owned_script_value())
    }
}

impl<T: ?Sized> ToOwnedScriptValue for SubclassOf<T> {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::object(sys::SCRIPT_TYPE_CLASS, self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};

    unsafe extern "C" fn path_read(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        _: u32,
        _: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() || path.is_null() || mode != sys::VALUE_MODE_OBJECT as u32 {
            return false;
        }
        // SAFETY: The host lends a live path and writes only into the provided payload.
        unsafe {
            let path = &*path;
            if !path.field.is_null() {
                match CStr::from_ptr(path.field).to_str() {
                    Ok("") => {}
                    _ => return false,
                }
            }
            let id = match object_id {
                1 => 0,
                2 => 42,
                _ => return false,
            };
            (*out).object_id = id;
        }
        true
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = path_read;
        reflection
    });

    #[test]
    fn try_read_property_distinguishes_values_and_failures() {
        with_reflection(&REFLECTION, || {
            let path = Path::new("ClassRef");
            assert_eq!(SubclassOf::<()>::try_read_property(1, &path), Some(SubclassOf::none()));
            assert_eq!(
                SubclassOf::<()>::try_read_property(2, &path),
                Some(SubclassOf::from_id(42))
            );
            assert_eq!(SubclassOf::<()>::try_read_property(3, &path), None);
            assert_eq!(SubclassOf::<()>::read_property(3, &path), SubclassOf::default());
        });
    }
}
