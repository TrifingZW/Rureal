//! 反射的软对象与软类引用。
//!
//! 路径文本不提供宿主校验未加载资产类型所需的信息；`ReplacePathValue` 不支持这两种引用。

use core::marker::PhantomData;
use std::ffi::CString;
use std::fmt;

use rureal_sys as sys;

use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::script::access;
use crate::script::value::{OwnedScriptValue, Path, RurealValue, SIDE_VALUE, ToOwnedScriptValue};

macro_rules! soft_ptr {
    ($name:ident, $kind:expr) => {
        /// 以软对象路径存储的反射软引用。
        pub struct $name<T: ?Sized = ()> {
            path: String,
            marker: PhantomData<fn() -> T>,
        }

        impl<T: ?Sized> Clone for $name<T> {
            fn clone(&self) -> Self {
                Self {
                    path: self.path.clone(),
                    marker: PhantomData,
                }
            }
        }

        impl<T: ?Sized> Default for $name<T> {
            fn default() -> Self {
                Self::new(String::new())
            }
        }

        impl<T: ?Sized> PartialEq for $name<T> {
            fn eq(&self, other: &Self) -> bool {
                self.path == other.path
            }
        }

        impl<T: ?Sized> Eq for $name<T> {}

        impl<T: ?Sized> core::hash::Hash for $name<T> {
            fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
                self.path.hash(state);
            }
        }

        impl<T: ?Sized> PartialOrd for $name<T> {
            fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }

        impl<T: ?Sized> Ord for $name<T> {
            fn cmp(&self, other: &Self) -> core::cmp::Ordering {
                self.path.cmp(&other.path)
            }
        }

        impl<T: ?Sized> $name<T> {
            /// 从任意字符串路径创建软引用。
            pub fn new(value: impl Into<String>) -> Self {
                Self {
                    path: value.into(),
                    marker: PhantomData,
                }
            }

            /// 以 UTF-8 借用软路径。
            pub fn as_str(&self) -> &str {
                &self.path
            }

            /// 返回拥有的软路径。
            pub fn into_string(self) -> String {
                self.path
            }

            /// 软引用是否为空。
            pub fn is_null(&self) -> bool {
                self.path.is_empty()
            }
        }

        impl<T: ?Sized> From<&str> for $name<T> {
            fn from(value: &str) -> Self {
                Self::new(value)
            }
        }

        impl<T: ?Sized> From<String> for $name<T> {
            fn from(value: String) -> Self {
                Self::new(value)
            }
        }

        impl<T: ?Sized> From<$name<T>> for String {
            fn from(value: $name<T>) -> Self {
                value.path
            }
        }

        impl<T: ?Sized> fmt::Debug for $name<T> {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.debug_tuple(stringify!($name)).field(&self.path).finish()
            }
        }

        impl<T: ?Sized> AsRef<str> for $name<T> {
            fn as_ref(&self) -> &str {
                &self.path
            }
        }

        impl<T: ?Sized> core::ops::Deref for $name<T> {
            type Target = str;

            fn deref(&self) -> &str {
                &self.path
            }
        }

        impl<T: ?Sized> RurealValue for $name<T> {
            const KIND: u32 = $kind;

            fn read_property(object_id: u64, path: &Path) -> Self {
                Self::new(
                    access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)
                        .unwrap_or_default(),
                )
            }

            fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
                access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)
                    .map(Self::new)
            }

            fn write_property(&self, object_id: u64, path: &Path) {
                let _ = access::try_set_element_string(
                    object_id,
                    path,
                    0,
                    Self::KIND,
                    SIDE_VALUE,
                    &self.path,
                );
            }
        }

        impl<T: ?Sized> ToOwnedScriptValue for $name<T> {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                OwnedScriptValue::text($kind, CString::new(self.path.as_str()).ok())
            }
        }
    };
}

soft_ptr!(SoftObjectPtr, sys::SCRIPT_TYPE_SOFT_OBJECT);
soft_ptr!(SoftClassPtr, sys::SCRIPT_TYPE_SOFT_CLASS);

impl<T: ?Sized> SoftObjectPtr<T> {
    /// 同步加载软对象并返回拥有强引用且非空的句柄。
    ///
    /// 空路径、路径含 NUL、反射绑定不可用、宿主解析返回空指针或强引用获取被拒绝时，
    /// 返回带上下文的 [`ScriptError`]；不再以非拥有的 `UObj::from_id` 冒充强引用。
    pub fn load(&self) -> ScriptResult<crate::object::UObj<T>> {
        let target = format!("soft object '{}'", self.path);
        if self.path.is_empty() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("soft object path is empty")
                .with_target(target, "load"));
        }
        let path = CString::new(self.path.as_str()).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("soft object path contains NUL")
                .with_target(target.clone(), "load")
        })?;
        let reflection = crate::binds::reflection().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable")
                .with_target(target.clone(), "load")
        })?;

        // SAFETY: 路径以 NUL 结尾，且在加载期间保持有效。
        let object = unsafe { (reflection.resolve_soft_object)(path.as_ptr()) };
        if object.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("soft object could not be resolved")
                .with_target(target, "load"));
        }
        // SAFETY: 非空指针由宿主解析并保持存活，直到调用方决定是否取得强引用。
        let id = unsafe { crate::ObjectPtr::from_raw(object) }.id();
        crate::object::UObj::acquire(id).map_err(|error| error.with_target(target, "load"))
    }

    /// 异步加载软对象；首次轮询时把加载请求排到游戏线程。
    pub fn load_async(&self) -> crate::runtime::async_load::AsyncObject<T> {
        crate::runtime::async_load::load_object_async(self.path.clone())
    }
}

impl<T: ?Sized> SoftClassPtr<T> {
    /// 同步加载软类引用并返回非拥有 [`UClass`](crate::script::reflection::UClass) 视图。
    ///
    /// 空路径、路径含 NUL、反射绑定不可用或宿主解析返回空指针时，返回带上下文的
    /// [`ScriptError`]；成功时不取得强引用。
    pub fn load(&self) -> ScriptResult<crate::script::reflection::UClass<T>> {
        let target = format!("soft class '{}'", self.path);
        if self.path.is_empty() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("soft class path is empty")
                .with_target(target, "load"));
        }
        let path = CString::new(self.path.as_str()).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("soft class path contains NUL")
                .with_target(target.clone(), "load")
        })?;
        let reflection = crate::binds::reflection().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable")
                .with_target(target.clone(), "load")
        })?;

        // SAFETY: 路径以 NUL 结尾，且在加载期间保持有效。
        let class = unsafe { (reflection.resolve_soft_class)(path.as_ptr()) };
        if class.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("soft class could not be resolved")
                .with_target(target, "load"));
        }
        // SAFETY: 非空指针由宿主解析；`UClass` 仅保存非拥有视图，不取得强引用。
        Ok(crate::script::reflection::UClass::from_object(unsafe {
            crate::ObjectPtr::from_raw(class)
        }))
    }

    /// 异步加载软类引用；首次轮询时把加载请求排到游戏线程。
    pub fn load_async(&self) -> crate::runtime::async_load::AsyncClass<T> {
        crate::runtime::async_load::load_class_async(self.path.clone())
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::ffi::{c_char, c_void};
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use super::*;
    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};

    thread_local! {
        static RESOLVED_OBJECT: Cell<usize> = const { Cell::new(0) };
        static RESOLVED_CLASS: Cell<usize> = const { Cell::new(0) };
    }

    unsafe extern "C" fn mock_resolve_soft_object(_: *const c_char) -> *mut c_void {
        RESOLVED_OBJECT.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_resolve_soft_class(_: *const c_char) -> *mut c_void {
        RESOLVED_CLASS.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_get_object_id(raw: *const c_void) -> u64 {
        raw as usize as u64
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.resolve_soft_object = mock_resolve_soft_object;
        reflection.resolve_soft_class = mock_resolve_soft_class;
        reflection.get_object_id = mock_get_object_id;
        reflection
    });

    unsafe extern "C" fn path_read(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() || path.is_null() || mode != sys::VALUE_MODE_TEXT as u32 {
            return false;
        }
        let text: &[u8] = match (object_id, kind) {
            (1, sys::SCRIPT_TYPE_SOFT_OBJECT | sys::SCRIPT_TYPE_SOFT_CLASS) => b"",
            (2, sys::SCRIPT_TYPE_SOFT_OBJECT) => b"/Game/Hero.Hero",
            (2, sys::SCRIPT_TYPE_SOFT_CLASS) => b"/Script/Engine.Actor",
            _ => return false,
        };
        // SAFETY: The host lends a live path and writes only into the provided payload.
        unsafe {
            let field = {
                let path = &*path;
                if path.field.is_null() {
                    ""
                } else {
                    match CStr::from_ptr(path.field).to_str() {
                        Ok(field) => field,
                        Err(_) => return false,
                    }
                }
            };
            if !field.is_empty() {
                return false;
            }
            let out = &mut *out;
            if !out.out_text.is_null() {
                if out.capacity <= text.len() as i32 {
                    return false;
                }
                core::ptr::copy_nonoverlapping(
                    text.as_ptr(),
                    out.out_text.cast::<u8>(),
                    text.len(),
                );
            }
            out.text_length = text.len() as i32;
        }
        true
    }

    static PROPERTY_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = path_read;
        reflection
    });

    #[test]
    fn try_read_property_distinguishes_values_and_failures() {
        with_reflection(&PROPERTY_REFLECTION, || {
            let path = Path::new("Reference");
            assert_eq!(
                SoftObjectPtr::<()>::try_read_property(1, &path),
                Some(SoftObjectPtr::new(""))
            );
            assert_eq!(
                SoftObjectPtr::<()>::try_read_property(2, &path),
                Some(SoftObjectPtr::new("/Game/Hero.Hero"))
            );
            assert_eq!(SoftObjectPtr::<()>::try_read_property(3, &path), None);
            assert_eq!(SoftObjectPtr::<()>::read_property(3, &path), SoftObjectPtr::default());
            assert_eq!(
                SoftClassPtr::<()>::try_read_property(1, &path),
                Some(SoftClassPtr::new(""))
            );
            assert_eq!(
                SoftClassPtr::<()>::try_read_property(2, &path),
                Some(SoftClassPtr::new("/Script/Engine.Actor"))
            );
            assert_eq!(SoftClassPtr::<()>::try_read_property(3, &path), None);
            assert_eq!(SoftClassPtr::<()>::read_property(3, &path), SoftClassPtr::default());
        });
    }

    #[test]
    fn load_rejects_empty_and_nul_paths() {
        let empty = SoftObjectPtr::<()>::new("").load().unwrap_err();
        assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
        let context = empty.context().expect("context");
        assert_eq!(context.message, "soft object path is empty");
        assert_eq!(context.member.as_deref(), Some("load"));

        let nul = SoftObjectPtr::<()>::new("bad\0path").load().unwrap_err();
        assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
        let context = nul.context().expect("context");
        assert_eq!(context.message, "soft object path contains NUL");
        assert_eq!(context.member.as_deref(), Some("load"));
    }

    #[test]
    fn load_reports_unavailable_bindings_and_unresolved_objects() {
        let unavailable = SoftObjectPtr::<()>::new("/Game/Test.Test").load().unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        assert_eq!(
            unavailable.context().expect("context").message,
            "reflection bindings unavailable"
        );

        RESOLVED_OBJECT.with(|value| value.set(0));
        let unresolved = with_reflection(&REFLECTION, || {
            SoftObjectPtr::<()>::new("/Game/Missing.Missing").load().unwrap_err()
        });
        assert_eq!(unresolved.code(), ScriptErrorCode::NotFound);
        let context = unresolved.context().expect("context");
        assert_eq!(context.message, "soft object could not be resolved");
        assert_eq!(context.member.as_deref(), Some("load"));
    }

    #[test]
    fn resolved_object_still_requires_canonical_owned_acquire() {
        RESOLVED_OBJECT.with(|value| value.set(42));
        let error = with_reflection(&REFLECTION, || {
            SoftObjectPtr::<()>::new("/Game/Test.Test").load().unwrap_err()
        });
        RESOLVED_OBJECT.with(|value| value.set(0));
        assert_eq!(error.code(), ScriptErrorCode::BindingsUnavailable);
        let context = error.context().expect("context");
        assert_eq!(context.target.as_deref(), Some("soft object '/Game/Test.Test'"));
        assert_eq!(context.member.as_deref(), Some("load"));
    }

    #[test]
    fn soft_class_load_rejects_empty_and_nul_paths() {
        let empty = SoftClassPtr::<()>::new("").load().unwrap_err();
        assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
        let context = empty.context().expect("context");
        assert_eq!(context.message, "soft class path is empty");
        assert_eq!(context.target.as_deref(), Some("soft class ''"));
        assert_eq!(context.member.as_deref(), Some("load"));

        let nul = SoftClassPtr::<()>::new("bad\0path").load().unwrap_err();
        assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
        let context = nul.context().expect("context");
        assert_eq!(context.message, "soft class path contains NUL");
        assert_eq!(context.target.as_deref(), Some("soft class 'bad\0path'"));
        assert_eq!(context.member.as_deref(), Some("load"));
    }

    #[test]
    fn soft_class_load_reports_unavailable_bindings_and_unresolved_classes() {
        let unavailable = SoftClassPtr::<()>::new("/Script/Engine.Actor").load().unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable.context().expect("context");
        assert_eq!(context.message, "reflection bindings unavailable");
        assert_eq!(context.target.as_deref(), Some("soft class '/Script/Engine.Actor'"));
        assert_eq!(context.member.as_deref(), Some("load"));

        RESOLVED_CLASS.with(|value| value.set(0));
        let unresolved = with_reflection(&REFLECTION, || {
            SoftClassPtr::<()>::new("/Script/Engine.DoesNotExist").load().unwrap_err()
        });
        assert_eq!(unresolved.code(), ScriptErrorCode::NotFound);
        let context = unresolved.context().expect("context");
        assert_eq!(context.message, "soft class could not be resolved");
        assert_eq!(context.member.as_deref(), Some("load"));
    }

    #[test]
    fn soft_class_load_success_is_non_owning() {
        RESOLVED_CLASS.with(|value| value.set(42));
        let id = with_reflection(&REFLECTION, || {
            let class = SoftClassPtr::<()>::new("/Script/Engine.Actor").load().expect("class");
            assert!(!class.object().is_null());
            assert_eq!(class.id(), 42);
            assert_eq!(class.object().id(), 42);
            class.id()
        });
        RESOLVED_CLASS.with(|value| value.set(0));
        assert_eq!(id, 42);
    }

    #[test]
    fn soft_class_load_and_async_expose_script_result_outputs() {
        fn assert_class_result(_: ScriptResult<crate::script::reflection::UClass<()>>) {}
        fn assert_async_class_output<
            F: core::future::Future<Output = ScriptResult<crate::script::reflection::UClass<()>>>,
        >(
            _: F,
        ) {
        }

        assert_class_result(SoftClassPtr::<()>::new("").load());
        assert_async_class_output(SoftClassPtr::<()>::new("/Script/Engine.Actor").load_async());
    }
}
