//! 反射的软对象与软类引用。
//!
//! 路径文本不提供宿主校验未加载资产类型所需的信息；`ReplacePathValue` 不支持这两种引用。

use core::marker::PhantomData;
use std::ffi::CString;
use std::fmt;

use rureal_sys as sys;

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
                Self::new(access::get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE))
            }

            fn write_property(&self, object_id: u64, path: &Path) {
                let _ = access::set_element_string(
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
    /// 同步加载软对象并返回强引用。
    pub fn load(&self) -> Option<crate::object::UObj<T>> {
        let reflection = crate::binds::reflection()?;
        let path = CString::new(self.path.as_str()).ok()?;

        // SAFETY: 路径以 NUL 结尾，且在加载期间保持有效。
        let object = unsafe { (reflection.resolve_soft_object)(path.as_ptr()) };
        (!object.is_null()).then(|| {
            crate::object::UObj::from_id(unsafe { crate::ObjectPtr::from_raw(object) }.id())
        })
    }

    /// 异步加载软对象；首次轮询时把加载请求排到游戏线程。
    pub fn load_async(&self) -> crate::runtime::async_load::AsyncObject<T> {
        crate::runtime::async_load::load_object_async(self.path.clone())
    }
}

impl<T: ?Sized> SoftClassPtr<T> {
    /// 同步加载软类引用。
    pub fn load(&self) -> Option<crate::script::reflection::UClass<T>> {
        let reflection = crate::binds::reflection()?;
        let path = CString::new(self.path.as_str()).ok()?;

        // SAFETY: 与 `SoftObjectPtr::load` 相同。
        let class = unsafe { (reflection.resolve_soft_class)(path.as_ptr()) };
        (!class.is_null()).then(|| {
            crate::script::reflection::UClass::from_object(unsafe {
                crate::ObjectPtr::from_raw(class)
            })
        })
    }

    /// 异步加载软类引用；首次轮询时把加载请求排到游戏线程。
    pub fn load_async(&self) -> crate::runtime::async_load::AsyncClass<T> {
        crate::runtime::async_load::load_class_async(self.path.clone())
    }
}
